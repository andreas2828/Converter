use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::*;
use crate::process::run_bounded;

static NEXT: AtomicU64 = AtomicU64::new(0);
static MEDIA_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn inspect(
    executable: &VerifiedFfmpeg,
    input: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<Inspection, String> {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    super::inspect(executable, input, cancelled)
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "converter-source-inspection-{}-{id}", std::process::id(),
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path.canonicalize().unwrap()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot reserve owned source-inspection fixture: {error}"),
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Owned source-inspection fixture cleanup failed");
    }
}

fn executable() -> VerifiedFfmpeg {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
        .expect("Source-inspection tests require the trusted project-root ffmpeg.exe");
    crate::ffmpeg::validate_executable(&path).expect("Trusted fixture FFmpeg validation failed")
}

fn generate(executable: &VerifiedFfmpeg, path: &Path, source: &str, filter: Option<&str>) {
    let _serial = MEDIA_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-n",
        "-filter_threads", "1",
        "-f", "lavfi", "-i", source,
    ]);
    if let Some(filter) = filter {
        command.args(["-vf", filter]);
    }
    command.args(["-an", "-c:v", "ffv1", "-threads", "1", "-pix_fmt", "yuv420p"]).arg(path);
    let output = run_bounded(command, Duration::from_secs(60))
        .expect("Bounded source-fixture generation failed");
    assert!(output.status.success(), "{}", output.stderr.text);
    assert!(!output.stdout.truncated && !output.stderr.truncated);
}

#[test]
fn generated_unflagged_interlaced_sources_resolve_both_field_orders_and_preserve_inputs() {
    let executable = executable();
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("unrelated.txt");
    fs::write(&unrelated, b"preserve unrelated fixture data").unwrap();
    for (name, filter, expected) in [
        ("top", "interlace=scan=tff,setfield=mode=prog", FieldOrder::TopFirst),
        ("bottom", "interlace=scan=bff,setfield=mode=prog", FieldOrder::BottomFirst),
    ] {
        let path = fixture.0.join(format!("{name}.mkv"));
        generate(&executable, &path, "testsrc2=size=320x240:rate=50:duration=4", Some(filter));
        let original = fs::read(&path).unwrap();
        let result = inspect(&executable, &path, || false).unwrap();
        assert_eq!(result.kind, SourceKind::Interlaced(expected), "{result:?}");
        assert_eq!(result.samples.len(), 1);
        assert!(result.samples[0].single.total() >= 90);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!crate::conversion::converted_output_path(&path).unwrap().exists());
    }
    assert_eq!(fs::read(unrelated).unwrap(), b"preserve unrelated fixture data");
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists(), "Owned fixture root must be removed after success");
}

#[test]
fn progressive_motion_is_not_authorized_for_frame_rate_doubling_by_false_interlace_flags() {
    let executable = executable();
    let fixture = Fixture::new();
    let path = fixture.0.join("progressive.mkv");
    generate(
        &executable, &path, "testsrc2=size=320x240:rate=25:duration=4",
        Some("setfield=mode=tff"),
    );
    let result = inspect(&executable, &path, || false).unwrap();
    // This deliberately jagged synthetic progressive pattern produces conflicting
    // content evidence. False TFF metadata must not authorize deinterlacing.
    assert_eq!(result.kind, SourceKind::Mixed, "{result:?}");
    assert!(!matches!(result.kind, SourceKind::Interlaced(_)));
    assert_eq!(result.samples.len(), 1);
    assert!(!result.description().contains("top field first"));
}

#[test]
fn smooth_progressive_motion_has_positive_progressive_content_evidence() {
    let executable = executable();
    let fixture = Fixture::new();
    let path = fixture.0.join("smooth-progressive.mkv");
    generate(
        &executable, &path, "testsrc2=size=320x240:rate=25:duration=4",
        Some("gblur=sigma=2,setfield=mode=tff"),
    );
    let original = fs::read(&path).unwrap();
    let result = inspect(&executable, &path, || false).unwrap();
    assert_eq!(result.kind, SourceKind::Progressive, "{result:?}");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn featureless_frames_are_explicitly_inconclusive_not_assumed_interlaced() {
    let executable = executable();
    let fixture = Fixture::new();
    let path = fixture.0.join("static.mkv");
    generate(&executable, &path, "color=black:size=160x120:rate=25:duration=1", None);
    let result = inspect(&executable, &path, || false).unwrap();
    assert_eq!(result.kind, SourceKind::Inconclusive, "{result:?}");
    assert!(result.description().contains("inconclusive"));
}

#[test]
fn long_sources_receive_three_bounded_independent_windows() {
    let executable = executable();
    let fixture = Fixture::new();
    let path = fixture.0.join("long.mkv");
    generate(&executable, &path, "testsrc2=size=160x120:rate=25:duration=40", None);
    let result = inspect(&executable, &path, || false).unwrap();
    assert_eq!(result.samples.len(), 3, "{result:?}");
    assert_eq!(result.samples[0].offset, Duration::ZERO);
    assert_eq!(result.samples[1].offset, Duration::from_secs(20));
    assert_eq!(result.samples[2].offset, Duration::from_secs(30));
    assert!(result.samples.iter().all(|sample| {
        sample.single.total() >= SAMPLE_FRAMES && sample.single.total() <= MAX_COUNT
    }));
}

#[test]
fn failed_decode_and_pre_cancel_leave_originals_unrelated_files_and_no_outputs() {
    let executable = executable();
    let fixture = Fixture::new();
    let path = fixture.0.join("invalid.mkv");
    fs::write(&path, b"intentionally invalid media").unwrap();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    let error = inspect(&executable, &path, || false).unwrap_err();
    assert!(error.contains("Source inspection failed"), "{error}");
    let cancelled = inspect(&executable, &path, || true).unwrap_err();
    assert!(cancelled.contains("cancelled"), "{cancelled}");
    assert_eq!(fs::read(&path).unwrap(), b"intentionally invalid media");
    assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists(), "Owned fixture root must be removed after induced failure");
}