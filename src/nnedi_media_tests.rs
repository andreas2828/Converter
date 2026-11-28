use super::*;
use crate::jobs::{ConversionQueue, JobPhase, JobView};
use crate::process::{run_bounded, ProcessOutput};
use std::thread;
use std::time::Instant;

static MEDIA_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn executable() -> VerifiedFfmpeg {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
        .expect("NNEDI media verification requires the trusted project-root ffmpeg.exe");
    crate::ffmpeg::validate_executable(&path).expect("Trusted NNEDI fixture FFmpeg validation failed")
}

fn run(command: Command) -> ProcessOutput {
    let result = run_bounded(command, Duration::from_secs(60))
        .expect("Bounded NNEDI media fixture command failed");
    assert!(result.status.success(), "{}", result.stderr.text);
    assert!(!result.stdout.truncated && !result.stderr.truncated,
        "NNEDI fixture evidence was truncated");
    result
}

fn generate(executable: &VerifiedFfmpeg, path: &Path, rate: &str, filter: &str, audio: bool) {
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-n",
        "-filter_threads", "1", "-f", "lavfi", "-i",
    ]).arg(format!("testsrc2=size=320x240:rate={rate}:duration=2"));
    if audio {
        command.args([
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=2",
        ]);
    }
    command.args(["-vf", filter, "-c:v", "ffv1", "-threads", "1"]);
    let (timing_option, timing_value) = executable.video_sync.arguments();
    command.args([timing_option, timing_value]);
    if audio {
        // Both sources are finite. Do not truncate a 2.002-second video to 2-second audio.
        command.args(["-c:a", "pcm_s16le"]);
    } else {
        command.arg("-an");
    }
    command.arg(path);
    run(command);
}

fn completed(queue: &ConversionQueue) -> JobView {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let jobs = queue.snapshot();
        if let Some(job) = jobs.first().filter(|job| job.phase.is_terminal()) {
            assert_eq!(job.phase, JobPhase::Completed, "{job:?}");
            return job.clone();
        }
        assert!(Instant::now() < deadline, "Bounded NNEDI queue fixture timed out: {jobs:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn cpu_and_automatic_bwdif_queues_double_both_rates_preserve_audio_and_compose_repairs() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let has_vidstab = vidstab_available(&executable);
    let fixture = Fixture::new();
    let root = fixture.0.clone();
    let unrelated = root.join("preserve-bwdif-unrelated.txt");
    fs::write(&unrelated, b"unrelated").unwrap();
    for (name, rate, source_frames, repairs, automatic) in [
        ("bwdif-25", "50", 50, false, false),
        ("bwdif-2997", "60000/1001", 60, true, false),
        ("automatic-bwdif-25", "50", 50, false, true),
        ("automatic-bwdif-2997", "60000/1001", 60, true, true),
    ] {
        let input = root.join(format!("{name}.mkv"));
        generate(
            &executable, &input, rate,
            "interlace=scan=tff,setfield=mode=prog,setsar=16/15", true,
        );
        let original = fs::read(&input).unwrap();
        let input_video = decode(&executable, &input, "0:V:0");
        assert_eq!(input_video.frame, Some(source_frames), "{input_video:?}");
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        settings.resolution = OutputResolution::NoChange;
        settings.repair.deinterlace_override = Some(FieldOrder::TopFirst);
        settings.repair.forced_deinterlacer = if automatic {
            crate::deinterlace::Method::AutoBwdif
        } else {
            crate::deinterlace::Method::Bwdif
        };
        settings.repair.deflicker = repairs;
        settings.repair.denoise = repairs;
        settings.repair.deshake = repairs;
        let mut queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        settings.repair.forced_deinterlacer = crate::deinterlace::Method::Nnedi;
        settings.repair.deinterlace_override = None;
        let job = completed(&queue);
        assert!(job.backend.is_none(), "{job:?}");
        if automatic {
            assert!(job.detail.contains("Automatic BWDIF:"), "{job:?}");
            assert!(job.diagnostics.contains("Selected ") && job.diagnostics.contains("double-rate processing validation"), "{job:?}");
            assert!(job.diagnostics.contains("parity=tff:deint=all"), "{job:?}");
        } else {
            assert!(job.detail.contains("Forced CPU bwdif double-rate top-first"), "{job:?}");
            assert!(job.diagnostics.contains("bwdif=mode=send_field:parity=tff:deint=all"), "{job:?}");
        }
        assert!(!job.diagnostics.contains("Runtime NNEDI weights:"), "{job:?}");
        if repairs { assert_stabilization_route(&job, has_vidstab); }
        let output = job.output.as_ref().unwrap();
        let video = decode(&executable, output, "0:V:0");
        let audio = decode(&executable, output, "0:a:0");
        assert_eq!(video.frame, Some(source_frames * 2), "{video:?}");
        let video_seconds = video.output_time.unwrap().as_secs_f64();
        let audio_seconds = audio.output_time.unwrap().as_secs_f64();
        assert!((video_seconds - 2.0).abs() < 0.10, "{video:?}");
        assert!((video_seconds - audio_seconds).abs() < 0.15, "{video:?} {audio:?}");
        progressive_geometry(&executable, output);
        assert_eq!(fs::read(&input).unwrap(), original);
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated");
        let occupied = fs::read(output).unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        queue.shutdown();
        assert_eq!(fs::read(output).unwrap(), occupied);
        assert_eq!(fs::read(&input).unwrap(), original);
    }
    drop(fixture);
    assert!(!root.exists(), "Owned BWDIF media fixture cleanup must complete");
}

fn decode(executable: &VerifiedFfmpeg, path: &Path, map: &str) -> crate::conversion::ProgressSnapshot {
    let mut arguments: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-progress", "pipe:1", "-threads", "1", "-i",
    ].into_iter().map(OsString::from).collect();
    arguments.push(path.as_os_str().to_owned());
    arguments.extend(["-map", map].into_iter().map(OsString::from));
    if map == "0:V:0" {
        arguments.extend(["-an", "-fps_mode", "passthrough"].into_iter().map(OsString::from));
    } else {
        arguments.push(OsString::from("-vn"));
    }
    arguments.extend(["-f", "null", "-"].into_iter().map(OsString::from));
    let result = run(executable.conversion_command(&arguments));
    let mut progress = crate::conversion::ProgressSnapshot::default();
    for line in result.stdout.text.lines() {
        progress.apply_line(line);
    }
    assert!(progress.stream_finished);
    progress
}

fn progressive_geometry(executable: &VerifiedFfmpeg, path: &Path) {
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
        "-threads", "1", "-i",
    ]).arg(path).args([
        "-map", "0:V:0", "-an", "-vf", "trim=end_frame=3,showinfo",
        "-frames:v", "3", "-f", "null", "-",
    ]);
    let result = run(command);
    let frames: Vec<_> = result.stderr.text.lines()
        .filter(|line| line.contains("showinfo") && line.contains(" i:"))
        .collect();
    assert_eq!(frames.len(), 3, "{}", result.stderr.text);
    assert!(frames.iter().all(|line| line.contains(" i:P ") && line.contains(" s:320x240 ")),
        "{frames:?}");
}

fn vidstab_available(executable: &VerifiedFfmpeg) -> bool {
    let mut command = Command::new(&executable.path);
    command.args(["-hide_banner", "-filters"]);
    let result = run(command);
    let listing = format!("{}\n{}", result.stdout.text, result.stderr.text);
    assert!(listing.lines().any(|line| line.trim() == "Filters:"));
    ["vidstabdetect", "vidstabtransform"].into_iter().all(|required| {
        listing.lines().any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            fields.get(1).copied() == Some(required)
                && fields.get(2).copied() == Some("V->V")
        })
    })
}

fn assert_stabilization_route(job: &JobView, has_vidstab: bool) {
    if has_vidstab {
        assert!(job.diagnostics.contains("vidstabtransform=input=converter-stab-"), "{job:?}");
        assert!(job.diagnostics.contains(":zoom=0:optzoom=1,"), "{job:?}");
        assert!(job.diagnostics.contains("vidstabdetect completed once"), "{job:?}");
        assert_eq!(
            job.diagnostics.matches("scale=").count()
                + job.diagnostics.matches("scale_cuda=").count(),
            1, "{job:?}",
        );
        for forbidden in [",deshake=", "crop=", "pad="] {
            assert!(!job.diagnostics.contains(forbidden), "{job:?}");
        }
    } else {
        assert!(job.diagnostics.contains("Stabilization fallback:"), "{job:?}");
        assert!(job.diagnostics.contains("Using Deshake"), "{job:?}");
        assert!(job.diagnostics.contains(",deshake="), "{job:?}");
    }
}

#[test]
fn explicit_field_orders_with_stabilization_preserve_double_rate_audio_sar_and_owned_cleanup() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let has_vidstab = vidstab_available(&executable);
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("preserve-unrelated-fixture.txt");
    fs::write(&unrelated, b"unrelated fixture data").unwrap();
    for (name, scan, field, order) in [
        ("forced-top", "tff", FieldOrder::TopFirst, "top-first"),
        ("forced-bottom", "bff", FieldOrder::BottomFirst, "bottom-first"),
    ] {
        let input = fixture.0.join(format!("{name}.mkv"));
        generate(
            &executable, &input, "50",
            &format!("interlace=scan={scan},setfield=mode=prog,setsar=16/15"), true,
        );
        let original = fs::read(&input).unwrap();
        let input_video = decode(&executable, &input, "0:V:0");
        assert_eq!(input_video.frame, Some(50), "{input_video:?}");
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        settings.resolution = OutputResolution::NoChange;
        settings.repair.deflicker = true;
        settings.repair.denoise = true;
        settings.repair.deshake = true;
        settings.repair.deinterlace_override = Some(field);
        let queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        settings.repair.deinterlace_override = None;
        let job = completed(&queue);
        assert!(job.backend.is_none(), "{job:?}");
        assert!(job.detail.contains(&format!("Forced CPU NNEDI double-rate {order}")), "{job:?}");
        assert!(job.diagnostics.contains("Automatic classification was bypassed"), "{job:?}");
        assert!(job.diagnostics.contains("this is not a detector verdict"), "{job:?}");
        assert_stabilization_route(&job, has_vidstab);
        let output = job.output.as_ref().unwrap();
        let video = decode(&executable, output, "0:V:0");
        let audio = decode(&executable, output, "0:a:0");
        assert_eq!(video.frame, Some(100), "{video:?}");
        assert_eq!(video.frame, input_video.frame.map(|frames| frames * 2));
        let video_seconds = video.output_time.unwrap().as_secs_f64();
        let audio_seconds = audio.output_time.unwrap().as_secs_f64();
        assert!((video_seconds - 2.0).abs() < 0.10, "{video:?}");
        assert!((audio_seconds - 2.0).abs() < 0.10, "{audio:?}");
        assert!((video_seconds - audio_seconds).abs() < 0.10, "{video:?}; {audio:?}");
        progressive_geometry(&executable, output);
        let mut inspect = Command::new(&executable.path);
        inspect.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
            "-threads", "1", "-i",
        ]).arg(output).args([
            "-map", "0:V:0", "-an", "-vf", "trim=end_frame=3,showinfo",
            "-frames:v", "3", "-f", "null", "-",
        ]);
        let evidence = run(inspect);
        let frames: Vec<_> = evidence.stderr.text.lines()
            .filter(|line| line.contains("showinfo") && line.contains(" i:"))
            .collect();
        assert_eq!(frames.len(), 3, "{}", evidence.stderr.text);
        assert!(frames.iter().all(|line| line.contains("sar:16/15")), "{frames:?}");
        let runtime = job.diagnostics.lines()
            .find_map(|line| line.strip_prefix("Runtime NNEDI weights: "))
            .expect("Forced NNEDI must report its owned embedded weights");
        let runtime = Path::new(runtime);
        assert!(!runtime.exists());
        assert!(!runtime.parent().unwrap().exists());
        assert_eq!(fs::read(&input).unwrap(), original);
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated fixture data");
        assert!(fs::read_dir(&fixture.0).unwrap().all(|entry| {
            !crate::conversion::is_internal_temporary(&entry.unwrap().path())
        }));
        drop(queue);
    }
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists());
}

#[test]
fn embedded_nnedi_weights_and_exact_profile_are_required_for_operational_double_rate_readiness() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let has_vidstab = vidstab_available(&executable);
    let weights = supplied_weights(&|| false).unwrap_or_else(|error| {
        panic!("NNEDI NOT READY: {error}")
    });
    let support_directory = weights.path.parent().unwrap().to_path_buf();
    for field in [FieldOrder::TopFirst, FieldOrder::BottomFirst] {
        verify_support(&executable, &weights, field, &|| false)
            .unwrap_or_else(|error| panic!("NNEDI NOT READY: {error}"));
    }
    release_weights(weights).expect("Support-probe runtime weights cleanup must succeed");
    assert!(!support_directory.exists());
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"preserve unrelated data").unwrap();
    for (name, rate, scan, expected_frames, order) in [
        ("top-25", "50", "tff", 100, "top-first"),
        ("bottom-25", "50", "bff", 100, "bottom-first"),
        ("top-2997", "60000/1001", "tff", 120, "top-first"),
        ("bottom-2997", "60000/1001", "bff", 120, "bottom-first"),
    ] {
        let path = fixture.0.join(format!("{name}.mkv"));
        generate(&executable, &path, rate,
            &format!("interlace=scan={scan},setfield=mode=prog"), true);
        let input_video = decode(&executable, &path, "0:V:0");
        assert_eq!(input_video.frame, Some(expected_frames / 2),
            "Generated interlaced fixture must contain the full intended source frame count: {name}; {input_video:?}");
        let original = fs::read(&path).unwrap();
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        settings.repair.deflicker = true;

        settings.repair.denoise = true;
        settings.repair.deshake = true;
        settings.resolution = OutputResolution::P720;
        let queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![path.clone()], &settings, &executable).unwrap();
        let job = completed(&queue);
        assert!(job.detail.contains("CPU NNEDI double-rate") && job.detail.contains(order), "{job:?}");
        assert!(job.diagnostics.contains("nsize=s32x4"));
        assert_stabilization_route(&job, has_vidstab);
        let runtime = job.diagnostics.lines()
            .find_map(|line| line.strip_prefix("Runtime NNEDI weights: "))
            .expect("Operational queue must report its embedded runtime weights");
        let runtime_path = Path::new(runtime);
        assert!(!runtime_path.exists(), "Runtime weights must be removed before completion");
        assert!(!runtime_path.parent().unwrap().exists(), "Owned extraction directory must be removed");
        let output = job.output.as_ref().unwrap();
        let video = decode(&executable, output, "0:V:0");
        let audio = decode(&executable, output, "0:a:0");
        assert_eq!(video.frame, Some(expected_frames), "{video:?}");
        assert_eq!(video.frame, input_video.frame.map(|frames| frames * 2),
            "NNEDI must preserve both fields of every verified source frame");
        let video_seconds = video.output_time.unwrap().as_secs_f64();
        let audio_seconds = audio.output_time.unwrap().as_secs_f64();
        assert!((video_seconds - 2.0).abs() < 0.10, "{video:?}");
        assert!((audio_seconds - 2.0).abs() < 0.10, "{audio:?}");
        assert!((video_seconds - audio_seconds).abs() < 0.10, "{video:?}; {audio:?}");
        progressive_geometry(&executable, output);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read(&unrelated).unwrap(), b"preserve unrelated data");
        assert!(fs::read_dir(&fixture.0).unwrap().all(|entry| {
            !crate::conversion::is_internal_temporary(&entry.unwrap().path())
        }));
        drop(queue);
    }
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists(), "Owned NNEDI media fixture cleanup must complete");
}

#[test]
fn real_queue_progressive_and_ambiguous_sources_pass_without_weights_or_frame_doubling() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let fixture = Fixture::new();
    for (name, filter) in [
        ("smooth", "gblur=sigma=2,setfield=mode=tff"),
        ("ambiguous", "setfield=mode=tff"),
    ] {
        let path = fixture.0.join(format!("{name}.mkv"));
        generate(&executable, &path, "25", filter, false);
        let original = fs::read(&path).unwrap();
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.no_sound = true;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        let queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![path.clone()], &settings, &executable).unwrap();
        let job = completed(&queue);
        assert!(!job.detail.contains("CPU NNEDI double-rate"), "{job:?}");
        if name == "ambiguous" {
            assert!(job.detail.contains("Not deinterlaced"), "{job:?}");
        } else {
            assert!(job.detail.contains("Progressive"), "{job:?}");
        }
        let video = decode(&executable, job.output.as_ref().unwrap(), "0:V:0");
        assert_eq!(video.frame, Some(50), "{video:?}");
        assert!((video.output_time.unwrap().as_secs_f64() - 2.0).abs() < 0.10);
        assert_eq!(fs::read(path).unwrap(), original);
        drop(queue);
    }
}