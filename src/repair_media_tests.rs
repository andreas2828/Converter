use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::jobs::{ConversionQueue, JobPhase};
use crate::process::{run_bounded, ProcessOutput};
use crate::repair::{filter_chain, RepairSettings};
use crate::settings::{ConversionSettings, OutputResolution};

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const FRAMES: usize = 24;
const FRAME_BYTES: usize = WIDTH * HEIGHT * 3 / 2;
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "converter-repair-{}-{id}", std::process::id(),
            ));
            match fs::create_dir(&root) {
                Ok(()) => return Self(root.canonicalize().unwrap()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot reserve owned repair fixture: {error}"),
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Owned repair fixture cleanup failed");
    }
}

fn executable() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
        .expect("Repair media tests require the trusted project-root ffmpeg.exe")
}

fn run(command: Command) -> ProcessOutput {
    run_bounded(command, Duration::from_secs(60)).expect("Bounded repair fixture process failed")
}

fn success(command: Command) {
    let output = run(command);
    assert!(output.status.success(), "Repair fixture failed: {}", output.stderr.text);
    assert!(!output.stderr.truncated, "Repair fixture diagnostics were truncated");
}

#[derive(Clone, Copy)]
enum Pattern { Flicker, Noise, Moving }

fn generated(pattern: Pattern) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_BYTES * FRAMES);
    let mut random = 0x1234_5678_u32;
    for frame in 0..FRAMES {
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let base = if x < WIDTH / 2 { 64_i32 } else { 192_i32 };
                let value = match pattern {
                    Pattern::Flicker => base + if frame % 2 == 0 { -20 } else { 20 },

                    Pattern::Noise => {
                        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        base + i32::from((random >> 24) as u8 % 7) - 3
                    }
                    Pattern::Moving => {
                        let shift = frame % 3;
                        if ((x + shift) / 20 + (y + shift) / 20) % 2 == 0 { 40 } else { 210 }
                    }
                };
                bytes.push(u8::try_from(value).unwrap());
            }
        }
        bytes.resize(bytes.len() + WIDTH * HEIGHT / 2, 128);
    }
    bytes
}

fn raw_filter(fixture: &Fixture, source: &[u8], repair: RepairSettings, name: &str) -> Vec<u8> {
    let input = fixture.0.join(format!("{name}-input.yuv"));
    let output = fixture.0.join(format!("{name}-output.yuv"));
    fs::write(&input, source).unwrap();
    let mut command = Command::new(executable());
    command.args([
        "-hide_banner", "-nostdin", "-loglevel", "error", "-n",
        "-f", "rawvideo", "-pixel_format", "yuv420p", "-video_size", "320x240",
        "-framerate", "24", "-i",
    ]).arg(&input).arg("-vf")
        .arg(filter_chain(&repair, OutputResolution::P720, false).unwrap())
        .args(["-an", "-c:v", "rawvideo", "-pix_fmt", "yuv420p", "-threads", "1", "-f", "rawvideo"])
        .arg(&output);
    success(command);
    let result = fs::read(&output).unwrap();
    assert_eq!(result.len(), FRAME_BYTES * FRAMES, "Repair must preserve frame count and shrink-only geometry");
    assert_eq!(fs::read(input).unwrap(), source, "Repair fixture input changed");
    result
}

fn frame_means(bytes: &[u8]) -> Vec<f64> {
    bytes.chunks_exact(FRAME_BYTES).map(|frame| {
        frame[..WIDTH * HEIGHT].iter().map(|&pixel| f64::from(pixel)).sum::<f64>()
            / (WIDTH * HEIGHT) as f64
    }).collect()
}

fn deviation(values: &[f64]) -> f64 {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (values.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
}

fn edge_contrast(bytes: &[u8]) -> f64 {
    let mut total = 0.0;
    let mut count = 0;
    for frame in bytes.chunks_exact(FRAME_BYTES) {
        for y in 32..HEIGHT - 32 {
            total += f64::from(frame[y * WIDTH + 240]) - f64::from(frame[y * WIDTH + 80]);
            count += 1;
        }
    }
    total / f64::from(count)
}



fn flat_noise(bytes: &[u8]) -> f64 {
    let mut total = 0.0;
    let mut count = 0;
    for frame in bytes.chunks_exact(FRAME_BYTES) {
        for y in 32..HEIGHT - 32 {
            for x in 32..128 {
                total += (f64::from(frame[y * WIDTH + x]) - 64.0).abs();
                count += 1;
            }
        }
    }
    total / f64::from(count)
}

#[test]
fn supplied_ffmpeg_deflicker_reduces_generated_brightness_variation_without_geometry_change() {
    let fixture = Fixture::new();
    let source = generated(Pattern::Flicker);
    let repair = RepairSettings { deflicker: true, ..Default::default() };
    let output = raw_filter(&fixture, &source, repair, "deflicker");
    let before = deviation(&frame_means(&source));
    let after = deviation(&frame_means(&output));
    assert!(after < before * 0.75, "Brightness variation before={before}, after={after}");
    assert!(edge_contrast(&output) > 100.0, "Useful large-scale contrast must remain");
}



#[test]
fn supplied_ffmpeg_hqdn3d_reduces_generated_noise_without_erasing_useful_edge() {
    let fixture = Fixture::new();
    let source = generated(Pattern::Noise);
    let repair = RepairSettings { denoise: true, ..Default::default() };
    let output = raw_filter(&fixture, &source, repair, "denoise");
    let before = flat_noise(&source);
    let after = flat_noise(&output);
    assert!(after < before * 0.98, "Flat-patch absolute noise before={before}, after={after}");
    assert!(edge_contrast(&output) > 110.0, "Useful edge must survive denoising");
}

#[test]
fn supplied_ffmpeg_deshake_accepts_each_bounded_range_and_preserves_geometry_and_nonblank_detail() {
    let fixture = Fixture::new();
    let source = generated(Pattern::Moving);
    for range in [16, 32, 48, 64] {
        let repair = RepairSettings { deshake: true, deshake_range: range, ..Default::default() };
        let output = raw_filter(&fixture, &source, repair, &format!("deshake-{range}"));
        let frame = &output[FRAME_BYTES * (FRAMES - 1)..];
        let luma = &frame[..WIDTH * HEIGHT];
        let minimum = *luma.iter().min().unwrap();
        let maximum = *luma.iter().max().unwrap();
        assert!(maximum - minimum > 100, "Deshake must not erase nonblank generated detail");

        // A neutral-chroma moving picture must not acquire zero-filled U/V
        // samples at an exposed edge. Inspect every frame, not just its luma.
        for frame in output.chunks_exact(FRAME_BYTES) {
            assert!(frame[WIDTH * HEIGHT..].iter().all(|&pixel| pixel.abs_diff(128) <= 2),
                "Deshake {range} introduced a colored edge in neutral-chroma input");
        }
        let mut panning = source.clone();
        for (index, frame) in panning.chunks_exact_mut(FRAME_BYTES).enumerate() {
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let sx = (x + index * 8) % WIDTH;
                    let sy = (y + index * 4) % HEIGHT;
                    let detail = (sx * 13 ^ sy * 7 ^ (sx * sy / 16)) % 160;
                    frame[y * WIDTH + x] = 40 + u8::try_from(detail).unwrap();
                }
            }
            frame[WIDTH * HEIGHT..].fill(128);
        }
        let panned = raw_filter(&fixture, &panning, repair, &format!("pan-{range}"));
        for frame in panned.chunks_exact(FRAME_BYTES) {
            assert!(frame[WIDTH * HEIGHT..].iter().all(|&pixel| pixel.abs_diff(128) <= 2),
                "Deshake {range} introduced zero-chroma edge pixels during sustained motion");
        }

        // A static bright border of exactly the selected width must disappear,
        // not be mirrored, retained, or replaced by a black output border.
        let margin = usize::from(range);
        let mut bordered = source.clone();
        for frame in bordered.chunks_exact_mut(FRAME_BYTES) {
            frame[WIDTH * HEIGHT..].fill(128);
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    frame[y * WIDTH + x] = if x < margin || x >= WIDTH - margin
                        || y < margin || y >= HEIGHT - margin { 230 } else { 80 };
                }
            }
        }
        let cropped = raw_filter(&fixture, &bordered, repair, &format!("crop-{range}"));
        for frame in cropped.chunks_exact(FRAME_BYTES) {
            assert!(frame[..WIDTH * HEIGHT].iter().all(|&pixel| pixel.abs_diff(80) <= 2),
                "The complete {range}-pixel border must be cropped before Lanczos restoration");
        }
    }
}

fn assert_deshake_geometry(
    source: &str, repair: &RepairSettings, resolution: OutputResolution, expected: &str,
) {
    let chain = filter_chain(repair, resolution, false).unwrap();
    assert_eq!(chain.matches("scale=").count(), 1);
    assert!(!chain.contains("pad="));
    let mut command = Command::new(executable());
    command.args([
        "-hide_banner", "-nostdin", "-loglevel", "info", "-filter_threads", "1",
        "-f", "lavfi", "-i",
    ]).arg(source)
        .arg("-vf").arg(format!("{chain},showinfo"))
        .args(["-frames:v", "1", "-an", "-f", "null", "-"]);
    let output = run(command);
    assert!(output.status.success(), "{chain}: {}", output.stderr.text);
    assert!(!output.stderr.truncated);
    assert!(output.stderr.text.lines().any(|line|
        line.contains("showinfo") && line.contains(expected)),
        "Expected final frame geometry {expected}; chain {chain}: {}",
        output.stderr.text);
}

#[test]
fn supplied_ffmpeg_single_resize_preserves_anamorphic_sar_and_rejects_too_small_frames() {
    let source = "testsrc2=size=1440x1080:rate=25:duration=0.04,setsar=4/3";
    for range in [16, 32, 48, 64] {
        let repair = RepairSettings { deshake: true, deshake_range: range, ..Default::default() };
        for (resolution, expected) in [
            (OutputResolution::NoChange, "sar:4/3 s:1440x1080"),
            (OutputResolution::P720, "sar:4/3 s:960x720"),
            (OutputResolution::P1080, "sar:4/3 s:1440x1080"),
        ] {
            assert_deshake_geometry(source, &repair, resolution, expected);
        }
    }
    let repair = RepairSettings { deshake: true, ..Default::default() };
    for (source, targets) in [
        (
            "testsrc2=size=1920x1080:rate=25:duration=0.04,setsar=1/1",
            ["sar:1/1 s:1920x1080", "sar:1/1 s:1280x720", "sar:1/1 s:1920x1080"],
        ),
        (
            "testsrc2=size=1080x1920:rate=25:duration=0.04,setsar=1/1",
            ["sar:1/1 s:1080x1920", "sar:1/1 s:720x1280", "sar:1/1 s:1080x1920"],
        ),
        (
            "testsrc2=size=320x240:rate=25:duration=0.04,setsar=1/1",
            ["sar:1/1 s:320x240", "sar:1/1 s:320x240", "sar:1/1 s:320x240"],
        ),
    ] {
        for (resolution, expected) in [
            OutputResolution::NoChange, OutputResolution::P720, OutputResolution::P1080,
        ].into_iter().zip(targets) {
            assert_deshake_geometry(source, &repair, resolution, expected);
        }
    }
    let mut command = Command::new(executable());
    command.args([
        "-hide_banner", "-nostdin", "-loglevel", "error", "-filter_threads", "1",
        "-f", "lavfi", "-i", "testsrc2=size=32x32:rate=25:duration=0.04",
        "-vf",
    ]).arg(filter_chain(&repair, OutputResolution::NoChange, false).unwrap())
        .args(["-frames:v", "1", "-an", "-f", "null", "-"]);
    let output = run(command);
    assert!(!output.status.success(), "An impossible crop must not silently shrink its margin");
    assert!(!output.stderr.truncated);
    assert!(output.stderr.text.to_ascii_lowercase().contains("crop"), "{}", output.stderr.text);
}

fn video_source(fixture: &Fixture) -> PathBuf {
    let raw = fixture.0.join("source.yuv");
    fs::write(&raw, generated(Pattern::Noise)).unwrap();
    let source = fixture.0.join("source.mkv");
    let mut command = Command::new(executable());
    command.args([
        "-hide_banner", "-nostdin", "-loglevel", "error", "-n",
        "-f", "rawvideo", "-pixel_format", "yuv420p", "-video_size", "320x240",
        "-framerate", "24", "-i",
    ]).arg(&raw).args(["-an", "-c:v", "ffv1"]).arg(&source);
    success(command);
    source
}

fn wait(queue: &ConversionQueue) -> crate::jobs::JobView {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(job) = queue.snapshot().into_iter().find(|job| job.phase.is_terminal()) {
            return job;
        }
        assert!(Instant::now() < deadline, "Repair queue did not finish");
        thread::sleep(Duration::from_millis(5));
    }
}

fn assert_no_temporary(fixture: &Fixture) {
    assert!(fs::read_dir(&fixture.0).unwrap().all(|entry| {
        !entry.unwrap().file_name().to_string_lossy().starts_with(crate::conversion::TEMPORARY_PREFIX)
    }), "Repair conversion retained an unfinished application temporary");
}

#[test]
fn supplied_ffmpeg_combined_repair_converts_and_fully_decodes_through_the_real_queue() {
    let fixture = Fixture::new();
    let source = video_source(&fixture);
    let original = fs::read(&source).unwrap();
    let ffmpeg = crate::ffmpeg::validate_executable(&executable()).unwrap();
    let mut settings = ConversionSettings::default();
    settings.repair = super::all();
    settings.use_gpu = false;
    settings.no_sound = true;
    settings.resolution = OutputResolution::P720;
    let mut queue = ConversionQueue::new().unwrap();
    queue.enqueue(vec![source.clone()], &settings, &ffmpeg).unwrap();
    settings.repair = RepairSettings::default();
    let job = wait(&queue);
    assert_eq!(job.phase, JobPhase::Completed, "{}: {}", job.detail, job.diagnostics);
    let output = job.output.unwrap();
    let decoded = fixture.0.join("decoded.yuv");
    let mut command = Command::new(&ffmpeg.path);
    command.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-n", "-i"])
        .arg(&output)
        .args(["-map", "0:v:0", "-an", "-c:v", "rawvideo", "-pix_fmt", "yuv420p", "-threads", "1", "-f", "rawvideo"])
        .arg(&decoded);
    success(command);
    let decoded = fs::read(decoded).unwrap();
    assert_eq!(decoded.len(), FRAME_BYTES * FRAMES);
    assert!(edge_contrast(&decoded) > 90.0, "Combined repair must retain useful coarse detail");
    assert_eq!(fs::read(&source).unwrap(), original);
    queue.shutdown();
    assert_no_temporary(&fixture);
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists());
}

#[test]
fn unsupported_filter_failure_keeps_repair_snapshot_diagnostics_originals_and_owned_cleanup() {
    let fixture = Fixture::new();
    let source = video_source(&fixture);
    let original = fs::read(&source).unwrap();
    let sentinel = fixture.0.join("unrelated.txt");
    fs::write(&sentinel, b"keep").unwrap();
    let ffmpeg = crate::ffmpeg::validate_executable(&executable()).unwrap();
    let mut settings = ConversionSettings::default();
    settings.repair = super::all();
    settings.use_gpu = false;
    settings.no_sound = true;
    let expected = settings.repair;
    let mut queue = ConversionQueue::test_with_factory(move |ffmpeg, plan, temporary| {
        assert_eq!(plan.settings.repair, expected, "Repair settings must be an immutable queue snapshot");
        let mut args = crate::encoding::conversion_arguments(plan, temporary, None)?;
        let filter = args.windows(2).position(|pair| pair[0] == "-vf").unwrap() + 1;
        let mut chain = args[filter].to_string_lossy().into_owned();
        chain.push_str(",converter_test_missing_repair_filter");
        args[filter] = chain.into();
        Ok(ffmpeg.conversion_command(&args))
    }).unwrap();
    queue.enqueue(vec![source.clone()], &settings, &ffmpeg).unwrap();
    settings.repair = RepairSettings::default();
    let job = wait(&queue);
    assert_eq!(job.phase, JobPhase::Failed);
    assert!(job.detail.contains("deflicker, hqdn3d, deshake"), "{}", job.detail);
    assert!(job.diagnostics.contains("converter_test_missing_repair_filter"), "{}", job.diagnostics);
    // JobView may retain its planned destination after failure; only phase and
    // actual no-final-output evidence establish that nothing was completed.
    if let Some(output) = &job.output { assert!(!output.exists()); }
    assert!(!fixture.0.join("source-Converted.mp4").exists());
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read(sentinel).unwrap(), b"keep");
    queue.shutdown();
    assert_no_temporary(&fixture);
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists());
}