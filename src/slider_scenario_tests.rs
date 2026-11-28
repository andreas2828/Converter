use super::*;
use crate::settings::conversion_controls::{CpuSpeed, LinkedControls};

#[test]
fn application_scenario_refresh_initializes_cpu_fast_and_resets_codec_and_gpu_brand_only_once() {
    let mut app = ConverterApp::default();

    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 23);
    assert_eq!(app.conversion.controls.cpu_speed(), CpuSpeed::Fast);
    assert_eq!(app.conversion.controls.size_level(), 9);
    app.conversion.controls.set_quality_crf(30);
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 30);

    app.conversion.output_format = OutputFormat::Av1;
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 32);
    assert_eq!(app.conversion.controls.speed_index(5), 3);
    assert_eq!(app.conversion.controls.size_level(), 14);

    // Controlled resolved-control scenarios only: no GPU is probed or authorized
    // and no conversion is started by assigning this presentation state.
    app.controls_backend = Some(GpuBrand::Nvidia);
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 32);
    assert_eq!(app.conversion.controls.speed_index(7), 0);
    assert_eq!(app.conversion.controls.size_level_for(7), 37);
    app.conversion.controls.set_quality_crf(45);
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 45);
    app.controls_backend = Some(GpuBrand::Amd);
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.quality_crf(), 32);
    assert_eq!(app.conversion.controls.speed_index(3), 0);
    app.controls_backend = None;
    app.refresh_controls_backend();
    assert_eq!(app.conversion.controls.speed_index(5), 3);

}

#[test]
fn admitted_queue_controls_remain_snapshotted_after_visible_codec_and_backend_default_resets() {
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("Owned slider-snapshot fixture cleanup failed");
        }
    }
    let root = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "converter-slider-snapshot-{}-{id}", std::process::id(),
        ));
        match fs::create_dir(&root) {
            Ok(()) => break root.canonicalize().unwrap(),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("Cannot reserve owned slider-snapshot fixture: {error}"),
        }
    };
    let fixture = Fixture(root);
    let input = fixture.0.join("input.mov");
    fs::write(&input, b"preserved input").unwrap();
    let captured = Arc::new(Mutex::new(None));
    let observed = Arc::clone(&captured);
    let queue = ConversionQueue::test_with_factory(move |_, plan, _| {
        *observed.lock().unwrap() = Some(plan.settings.clone());
        Err("Controlled slider snapshot; no encoder started".to_owned())
    }).unwrap();
    let mut settings = ConversionSettings::default();
    settings.output_format = OutputFormat::Hevc;
    settings.controls = LinkedControls::for_scenario(OutputFormat::Hevc, Some(GpuBrand::Nvidia));
    settings.controls.set_quality_crf(35);
    let path = std::env::current_exe().unwrap();
    let version = "controlled slider snapshot".to_owned();
    let executable = VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode };
    queue.enqueue_with_backend(vec![input.clone()], &settings, &executable, Some(GpuBrand::Nvidia)).unwrap();
    settings.output_format = OutputFormat::Av1;
    settings.controls.synchronize_scenario(OutputFormat::Av1, None);
    assert_eq!(settings.controls.quality_crf(), 32);
    let deadline = Instant::now() + Duration::from_secs(40);
    while queue.is_busy() {
        assert!(Instant::now() < deadline, "Controlled slider snapshot queue did not finish");
        thread::sleep(Duration::from_millis(5));
    }
    let snapshot = captured.lock().unwrap().clone().unwrap();
    assert_eq!(snapshot.output_format, OutputFormat::Hevc);
    assert_eq!(snapshot.controls.quality_crf(), 35);
    assert_eq!(snapshot.controls.speed_index(7), 0);
    assert_eq!(snapshot.controls.output_format(), OutputFormat::Hevc);
    assert_eq!(fs::read(input).unwrap(), b"preserved input");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    drop(queue);
}