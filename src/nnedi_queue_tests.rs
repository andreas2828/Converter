use super::*;
use std::fs;
use std::sync::atomic::AtomicUsize;

static NEXT: AtomicU64 = AtomicU64::new(0);
const MODE: &str = "CONVERTER_NNEDI_QUEUE_FIXTURE_MODE";
const OUTPUT: &str = "CONVERTER_NNEDI_QUEUE_FIXTURE_OUTPUT";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "converter-nnedi-queue-{}-{id}", std::process::id(),
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path.canonicalize().unwrap()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot reserve owned NNEDI queue fixture: {error}"),
            }
        }
    }

    fn input(&self) -> PathBuf {
        let path = self.0.join("input.mov");
        fs::write(&path, b"original input").unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Owned NNEDI queue fixture cleanup failed");
    }
}

fn executable() -> VerifiedFfmpeg {
    let path = std::env::current_exe().unwrap();
    VerifiedFfmpeg {
        path,
        version: "controlled NNEDI queue preparation fixture".to_owned(),
        video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode,
    }
}

fn finished(queue: &ConversionQueue) -> JobView {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let jobs = queue.snapshot();
        if let Some(job) = jobs.first().filter(|job| job.phase.is_terminal()) {
            return job.clone();
        }
        assert!(Instant::now() < deadline, "NNEDI queue fixture timed out: {jobs:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn encoder(temporary: &Path, fail: bool) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "jobs::nnedi_queue_tests::encoder_fixture", "--nocapture"])
        .env(MODE, if fail { "fail" } else { "success" })
        .env(OUTPUT, temporary);
    command
}

#[test]
fn encoder_fixture() {
    let Some(mode) = std::env::var_os(MODE) else { return; };
    if mode == "fail" {
        eprintln!("Controlled encoder failure after once-only preparation");
        std::process::exit(7);
    }
    let path = PathBuf::from(std::env::var_os(OUTPUT).unwrap());
    let mut bytes = Vec::new();
    for (kind, payload) in [
        (b"ftyp", b"isom0000".as_slice()),
        (b"moov", b"x".as_slice()),
        (b"mdat", b"x".as_slice()),
    ] {
        bytes.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(payload);
    }
    fs::write(path, bytes).unwrap();
    println!("frame=1\nprogress=end");
}

#[test]
fn source_preparation_occurs_once_before_gpu_chain_and_cpu_fallback_with_immutable_settings() {
    let fixture = Fixture::new();
    let input = fixture.input();
    let calls = Arc::new(AtomicUsize::new(0));
    let preparation_calls = Arc::clone(&calls);
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&attempts);
    let queue = ConversionQueue::start_with_preparer(
        Arc::new(move |_, plan, temporary, backend| {
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            lock(&observed).push((backend, plan.settings.output_format, plan.settings.repair.denoise));
            Ok(encoder(temporary, backend.is_some()))
        }),
        Arc::new(move |_, _, cancelled| {
            assert!(!cancelled());
            preparation_calls.fetch_add(1, Ordering::SeqCst);
            Ok(crate::source_preparation::PreparedSource::default())
        }),
    ).unwrap();
    let mut settings = ConversionSettings::default();
    settings.output_format = crate::settings::OutputFormat::Hevc;
    settings.repair.denoise = true;
    queue.enqueue_with_backends(vec![input.clone()], &settings, &executable(), &GpuBrand::ALL).unwrap();
    settings.output_format = crate::settings::OutputFormat::Av1;
    settings.repair.denoise = false;
    let job = finished(&queue);
    assert_eq!(job.phase, JobPhase::Completed, "{job:?}");
    assert!(job.fallback_reason.is_some());
    assert_eq!(*lock(&attempts), vec![
        (Some(GpuBrand::Nvidia), crate::settings::OutputFormat::Hevc, true),
        (Some(GpuBrand::Amd), crate::settings::OutputFormat::Hevc, true),
        (Some(GpuBrand::Intel), crate::settings::OutputFormat::Hevc, true),
        (None, crate::settings::OutputFormat::Hevc, true),
    ]);
    assert_eq!(fs::read(input).unwrap(), b"original input");
    assert!(fs::read_dir(&fixture.0).unwrap().all(|entry| {
        !crate::conversion::is_internal_temporary(&entry.unwrap().path())
    }));
    drop(queue);
}

#[test]
fn prerequisite_failure_does_not_spawn_any_backend_or_create_a_temporary_output() {
    let fixture = Fixture::new();
    let input = fixture.input();
    let spawned = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&spawned);
    let queue = ConversionQueue::start_with_preparer(
        Arc::new(move |_, _, temporary, _| {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok(encoder(temporary, false))
        }),
        Arc::new(|_, _, _| Err("Controlled fixture: required NNEDI weights unavailable".to_owned())),
    ).unwrap();
    queue.enqueue_with_backends(
        vec![input.clone()], &ConversionSettings::default(), &executable(), &GpuBrand::ALL,
    ).unwrap();
    let job = finished(&queue);
    assert_eq!(job.phase, JobPhase::Failed);
    assert!(job.detail.contains("required NNEDI weights unavailable"));
    assert_eq!(spawned.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read(input).unwrap(), b"original input");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    drop(queue);
}

#[test]
fn cancellation_during_source_preparation_stops_before_any_encoder_or_output_reservation() {
    let fixture = Fixture::new();
    let input = fixture.input();
    let started = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&started);
    let spawned = Arc::new(AtomicUsize::new(0));
    let encoder_calls = Arc::clone(&spawned);
    let queue = ConversionQueue::start_with_preparer(
        Arc::new(move |_, _, temporary, _| {
            encoder_calls.fetch_add(1, Ordering::SeqCst);
            Ok(encoder(temporary, false))
        }),
        Arc::new(move |_, _, cancelled| {
            observed.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(40);
            while !cancelled() {
                if Instant::now() >= deadline {
                    return Err("Controlled source preparation cancellation timed out".to_owned());
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err("Controlled source preparation cancelled".to_owned())
        }),
    ).unwrap();
    queue.enqueue(vec![input.clone()], &ConversionSettings::default(), &executable()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !started.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    queue.cancel_all();
    let job = finished(&queue);
    assert_eq!(job.phase, JobPhase::Cancelled);
    assert_eq!(spawned.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read(input).unwrap(), b"original input");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    drop(queue);
}