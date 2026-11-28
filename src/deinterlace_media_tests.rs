use crate::ffmpeg::VerifiedFfmpeg;
use crate::jobs::{ConversionQueue, JobPhase, JobView};
use crate::process::{run_bounded, ProcessOutput};
use crate::settings::{ConversionSettings, OutputResolution};
use crate::source_inspection::FieldOrder;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static MEDIA_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        for _ in 0..100 {
            let candidate = parent.join(format!(
                "converter-bwdif-media-{}-{}", std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    let mut fixture = Self(candidate);
                    fixture.0 = fixture.0.canonicalize().unwrap();
                    return fixture;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot exclusively reserve BWDIF media fixture: {error}"),
            }
        }
        panic!("Cannot exclusively reserve BWDIF media fixture after bounded collisions");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Exclusively owned BWDIF fixture cleanup failed");
    }
}

fn executable() -> VerifiedFfmpeg {
    let trusted = Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
        .expect("BWDIF media verification requires the trusted project-root ffmpeg.exe");
    crate::ffmpeg::validate_executable(&trusted).expect("Trusted fixture FFmpeg validation failed")
}

fn run(command: Command) -> ProcessOutput {
    let output = run_bounded(command, Duration::from_secs(60))
        .expect("Bounded BWDIF media command failed");
    assert!(output.status.success(), "{}", output.stderr.text);
    assert!(!output.stdout.truncated && !output.stderr.truncated,
        "BWDIF fixture evidence was truncated");
    output
}

fn generate(executable: &VerifiedFfmpeg, input: &Path, rate: &str, filter: &str, audio: bool) {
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
    let (option, value) = executable.video_sync.arguments();
    command.args([option, value]);
    if audio {
        command.args(["-c:a", "pcm_s16le"]);
    } else {
        command.arg("-an");
    }
    command.arg(input);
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
        assert!(Instant::now() < deadline, "BWDIF queue fixture timed out: {jobs:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn decode(executable: &VerifiedFfmpeg, input: &Path, map: &str) -> crate::conversion::ProgressSnapshot {
    let mut arguments: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-progress", "pipe:1", "-threads", "1", "-i",
    ].into_iter().map(OsString::from).collect();
    arguments.push(input.as_os_str().to_owned());
    arguments.extend(["-map", map].into_iter().map(OsString::from));
    if map == "0:V:0" {
        arguments.extend(["-an", "-fps_mode", "passthrough"].into_iter().map(OsString::from));
    } else {
        arguments.push(OsString::from("-vn"));
    }
    arguments.extend(["-f", "null", "-"].into_iter().map(OsString::from));
    let output = run(executable.conversion_command(&arguments));
    let mut progress = crate::conversion::ProgressSnapshot::default();
    for line in output.stdout.text.lines() {
        progress.apply_line(line);
    }
    assert!(progress.stream_finished);
    progress
}

fn progressive_geometry(executable: &VerifiedFfmpeg, input: &Path, anamorphic: bool) {
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
        "-threads", "1", "-i",
    ]).arg(input).args([
        "-map", "0:V:0", "-an", "-vf", "trim=end_frame=3,showinfo",
        "-frames:v", "3", "-f", "null", "-",
    ]);
    let output = run(command);
    let frames: Vec<_> = output.stderr.text.lines()
        .filter(|line| line.contains("showinfo") && line.contains(" i:"))
        .collect();
    assert_eq!(frames.len(), 3, "{}", output.stderr.text);
    assert!(frames.iter().all(|line| line.contains(" i:P ") && line.contains(" s:320x240 ")),
        "{frames:?}");
    if anamorphic {
        assert!(frames.iter().all(|line| line.contains("sar:16/15")), "{frames:?}");
    }
}

fn vidstab_available(executable: &VerifiedFfmpeg) -> bool {
    let mut command = Command::new(&executable.path);
    command.args(["-hide_banner", "-filters"]);
    let output = run(command);
    let listing = format!("{}\n{}", output.stdout.text, output.stderr.text);
    assert!(listing.lines().any(|line| line.trim() == "Filters:"));
    ["vidstabdetect", "vidstabtransform"].into_iter().all(|required| {
        listing.lines().any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            fields.get(1).copied() == Some(required)
                && fields.get(2).copied() == Some("V->V")
        })
    })
}

fn assert_stabilization_route(job: &JobView, available: bool) {
    if available {
        assert!(job.diagnostics.contains("vidstabtransform=input=converter-stab-"), "{job:?}");
        assert!(job.diagnostics.contains(":smoothing=25:zoom=0:optzoom=1,"), "{job:?}");
        assert!(job.diagnostics.contains("vidstabdetect completed once"), "{job:?}");
        assert_eq!(job.diagnostics.matches("scale=").count()
            + job.diagnostics.matches("scale_cuda=").count(), 1, "{job:?}");
        for forbidden in [",deshake=", "crop=", "pad="] {
            assert!(!job.diagnostics.contains(forbidden), "{job:?}");
        }
    } else {
        assert!(job.diagnostics.contains("Stabilization fallback:"), "{job:?}");
        assert!(job.diagnostics.contains("Using Deshake"), "{job:?}");
    }
}

fn expected_selective_frames(executable: &VerifiedFfmpeg, input: &Path, source_frames: u64) -> u64 {
    let keys = [
        "lavfi.idet.single.current_frame",
        "lavfi.idet.multiple.current_frame",
        "lavfi.idet.repeated.current_frame",
    ];
    let mut filters = vec!["format=yuv420p".to_owned(), "idet".to_owned()];
    for key in keys {
        filters.push(format!("metadata=mode=print:key={key}:file=-:direct=1"));
    }
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-filter_threads", "1", "-threads", "1", "-i",
    ]).arg(input).args(["-an", "-vf"]).arg(filters.join(","))
        .args(["-fps_mode", "passthrough", "-f", "null", "-"]);
    let output = run(command);
    let values: Vec<Vec<_>> = keys.iter().map(|key| {
        let prefix = format!("{key}=");
        output.stdout.text.lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .collect()
    }).collect();
    for frames in &values {
        assert_eq!(frames.len() as u64, source_frames,
            "Complete per-frame reference evidence is required: {}", output.stdout.text);
    }
    let confirmed = (0..values[0].len()).filter(|&index| {
        let single = values[0][index];
        let multiple = values[1][index];
        let repeated = values[2][index];
        single == multiple && matches!(single, "tff" | "bff") && repeated == "neither"
    }).count() as u64;
    source_frames + confirmed
}

#[test]
fn default_automatic_bwdif_detects_both_orders_and_doubles_both_rates_with_audio_and_repairs() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let available = vidstab_available(&executable);
    let fixture = Fixture::new();
    let root = fixture.0.clone();
    let unrelated = root.join("unrelated.txt");
    fs::write(&unrelated, b"preserve unrelated").unwrap();
    for (name, rate, scan, source_frames, order) in [
        ("top-25", "50", "tff", 50, "top-first"),
        ("bottom-25", "50", "bff", 50, "bottom-first"),
        ("top-2997", "60000/1001", "tff", 60, "top-first"),
        ("bottom-2997", "60000/1001", "bff", 60, "bottom-first"),
    ] {
        let input = root.join(format!("{name}.mkv"));
        generate(&executable, &input, rate,
            &format!("interlace=scan={scan},setfield=mode=prog,setsar=16/15"), true);
        let original = fs::read(&input).unwrap();
        let source = decode(&executable, &input, "0:V:0");
        assert_eq!(source.frame, Some(source_frames), "{source:?}");
        let expected_frames = expected_selective_frames(&executable, &input, source_frames);
        assert!(expected_frames > source_frames, "Generated interlacing must actually be detected");
        let mut settings = ConversionSettings::default();
        assert_eq!(settings.repair.forced_deinterlacer, crate::deinterlace::Method::AutoBwdif);
        assert_eq!(settings.repair.deinterlace_override, None);
        settings.use_gpu = false;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        settings.resolution = OutputResolution::P720;
        settings.repair.deflicker = true;
        settings.repair.denoise = true;
        settings.repair.deshake = true;
        let mut queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        settings.repair.denoise = false;
        let job = completed(&queue);
        assert!(job.backend.is_none(), "{job:?}");
        assert!(job.detail.contains("Automatic BWDIF") && job.detail.contains(order), "{job:?}");
        assert!(!job.diagnostics.contains("Explicit user field-order override"), "{job:?}");
        assert!(!job.diagnostics.contains("Runtime NNEDI weights:"), "{job:?}");
        assert_stabilization_route(&job, available);
        let output = job.output.as_ref().unwrap();
        let video = decode(&executable, output, "0:V:0");
        let audio = decode(&executable, output, "0:a:0");
        assert_eq!(video.frame, Some(expected_frames), "{video:?}");
        let video_seconds = video.output_time.unwrap().as_secs_f64();
        let audio_seconds = audio.output_time.unwrap().as_secs_f64();
        assert!((video_seconds - 2.0).abs() < 0.10, "{video:?}");
        assert!((audio_seconds - 2.0).abs() < 0.10, "{audio:?}");
        assert!((video_seconds - audio_seconds).abs() < 0.10, "{video:?}; {audio:?}");
        progressive_geometry(&executable, output, true);
        assert_eq!(fs::read(&input).unwrap(), original);
        assert_eq!(fs::read(&unrelated).unwrap(), b"preserve unrelated");
        let occupied = fs::read(output).unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        queue.shutdown();
        assert_eq!(fs::read(output).unwrap(), occupied);
        assert!(fs::read_dir(&root).unwrap().all(|entry| {
            !crate::conversion::is_internal_temporary(&entry.unwrap().path())
        }));
    }
    drop(fixture);
    assert!(!root.exists());
}

#[test]
fn cpu_bwdif_queue_preserves_double_rate_audio_and_geometry_without_runtime_weights() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let fixture = Fixture::new();
    for (name, rate, source_frames) in [("cpu-25", "50", 50), ("cpu-2997", "60000/1001", 60)] {
        let input = fixture.0.join(format!("{name}.mkv"));
        generate(&executable, &input, rate, "interlace=scan=tff,setfield=mode=prog,setsar=16/15", true);
        let original = fs::read(&input).unwrap();
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        settings.repair.forced_deinterlacer = crate::deinterlace::Method::Bwdif;
        settings.repair.deinterlace_override = Some(FieldOrder::TopFirst);
        let queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        let job = completed(&queue);
        assert!(job.detail.contains("Forced CPU bwdif double-rate top-first"), "{job:?}");
        let output = job.output.as_ref().unwrap();
        let video = decode(&executable, output, "0:V:0");
        let audio = decode(&executable, output, "0:a:0");
        assert_eq!(video.frame, Some(source_frames * 2), "{video:?}");
        assert!((video.output_time.unwrap().as_secs_f64() - 2.0).abs() < 0.10);
        assert!((video.output_time.unwrap().as_secs_f64()
            - audio.output_time.unwrap().as_secs_f64()).abs() < 0.15);
        progressive_geometry(&executable, output, true);
        assert_eq!(fs::read(&input).unwrap(), original);
        drop(queue);
    }
}

#[test]
fn default_queue_leaves_progressive_and_ambiguous_sources_at_original_frame_count() {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let executable = executable();
    let fixture = Fixture::new();
    for (name, filter) in [
        ("smooth", "gblur=sigma=2,setfield=mode=tff"),
        ("ambiguous", "setfield=mode=tff"),
    ] {
        let input = fixture.0.join(format!("{name}.mkv"));
        generate(&executable, &input, "25", filter, false);
        let original = fs::read(&input).unwrap();
        let mut settings = ConversionSettings::default();
        settings.use_gpu = false;
        settings.no_sound = true;
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        let queue = ConversionQueue::new().unwrap();
        queue.enqueue(vec![input.clone()], &settings, &executable).unwrap();
        let job = completed(&queue);
        assert!(!job.diagnostics.contains("Runtime NNEDI weights:"), "{job:?}");
        let expected_frames = expected_selective_frames(&executable, &input, 50);
        if name == "smooth" {
            assert_eq!(expected_frames, 50, "Known progressive frames must stay unchanged");
        } else {
            assert!(expected_frames < 100, "Unknown frames must not be blanket-doubled");
        }
        let video = decode(&executable, job.output.as_ref().unwrap(), "0:V:0");
        assert_eq!(video.frame, Some(expected_frames), "{video:?}");
        assert!((video.output_time.unwrap().as_secs_f64() - 2.0).abs() < 0.10);
        assert_eq!(fs::read(&input).unwrap(), original);
        drop(queue);
    }
}

#[test]
fn exclusively_owned_fixture_cleanup_covers_success_and_induced_unwind() {
    let unrelated = Fixture::new();
    let keep = unrelated.0.join("keep.txt");
    fs::write(&keep, b"preserve").unwrap();
    let root = {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("owned.txt"), b"owned").unwrap();
        fixture.0.clone()
    };
    assert!(!root.exists());
    let failed_root = std::sync::Mutex::new(None);
    let failure = std::panic::catch_unwind(|| {
        let fixture = Fixture::new();
        *failed_root.lock().unwrap() = Some(fixture.0.clone());
        fs::write(fixture.0.join("owned.txt"), b"owned").unwrap();
        panic!("Induced fixture assertion failure");
    });
    assert!(failure.is_err());
    assert!(!failed_root.lock().unwrap().as_ref().unwrap().exists());
    assert_eq!(fs::read(keep).unwrap(), b"preserve");
}