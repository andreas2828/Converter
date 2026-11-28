use super::*;

#[cfg(windows)]
#[path = "nnedi_media_tests.rs"]
mod media;
use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::conversion::ConversionPlan;
use crate::gpu::GpuBrand;
use crate::settings::{ConversionSettings, OutputFormat, OutputResolution};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "converter-nnedi weights ' [owned]-{}-{id}", std::process::id(),
            ));
            match fs::create_dir(&path) {
                Ok(()) => {
                    let mut fixture = Self(path);
                    fixture.0 = fixture.0.canonicalize()
                        .expect("Cannot canonicalize owned NNEDI fixture");
                    return fixture;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot reserve owned NNEDI fixture: {error}"),
            }
        }
    }

    fn synthetic_weights(&self) -> Arc<Weights> {
        let path = self.0.join(WEIGHTS_FILENAME);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
        // Synthetic data proves structural validation and argument contracts,
        // never real NNEDI quality or operational readiness.
        let block = 1.0_f32.to_le_bytes().repeat(16 * 1024);
        let mut remaining = WEIGHTS_BYTES;
        while remaining != 0 {
            let count = remaining.min(block.len() as u64) as usize;
            file.write_all(&block[..count]).unwrap();
            remaining -= count as u64;
        }
        drop(file);
        Arc::new(validate_weights(&path, &|| false).unwrap())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Owned NNEDI fixture cleanup failed");
    }
}

fn verified(mode: crate::ffmpeg_compat::VideoSyncMode) -> VerifiedFfmpeg {
    let path = std::env::current_exe().unwrap();
    VerifiedFfmpeg {
        path,
        version: "controlled argument-contract fixture, not FFmpeg".to_owned(),
        video_sync: mode,
    }
}

fn prepared(
    weights: &Arc<Weights>, field: FieldOrder, mode: crate::ffmpeg_compat::VideoSyncMode,
) -> PreparedSource {
    PreparedSource {
        summary: "controlled NNEDI argument contract".to_owned(),
        alternative: None,
        details: "synthetic weights; no operational or quality claim".to_owned(),
        nnedi: Some(NnediProof {
            executable: verified(mode), weights: Arc::clone(weights), field,
        }),
    }
}

#[test]
fn weights_are_bounded_readable_fingerprinted_and_do_not_authenticate_synthetic_training_data() {
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep unrelated data").unwrap();
    let weights = fixture.synthetic_weights();
    assert_eq!(weights.path, fixture.0.join(WEIGHTS_FILENAME));
    assert_eq!(weights.sha256.len(), 64);
    assert!(weights.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(fs::metadata(&weights.path).unwrap().len(), WEIGHTS_BYTES);
    assert_eq!(fs::read(&unrelated).unwrap(), b"keep unrelated data");
    drop(weights);
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists());
}

#[test]
fn missing_wrong_sized_directory_zero_and_nonfinite_weights_fail_without_touching_other_data() {
    let fixture = Fixture::new();
    let path = fixture.0.join(WEIGHTS_FILENAME);
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    assert!(validate_weights(&path, &|| false).unwrap_err().contains("unavailable"));
    fs::create_dir(&path).unwrap();
    assert!(validate_weights(&path, &|| false).unwrap_err().contains("ordinary"));
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"wrong size").unwrap();
    assert!(validate_weights(&path, &|| false).unwrap_err().contains("13574928"));
    let file = OpenOptions::new().write(true).truncate(true).open(&path).unwrap();
    file.set_len(WEIGHTS_BYTES).unwrap();
    drop(file);
    assert!(validate_weights(&path, &|| false).unwrap_err().contains("empty-valued"));
    let mut file = OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(&f32::NAN.to_le_bytes()).unwrap();
    drop(file);
    assert!(validate_weights(&path, &|| false).unwrap_err().contains("non-finite"));
    assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
    let root = fixture.0.clone();
    drop(fixture);
    assert!(!root.exists());
}

#[test]
fn weights_validation_observes_cancellation_while_reading() {
    let fixture = Fixture::new();
    let weights = fixture.synthetic_weights();
    let path = weights.path.clone();
    drop(weights);
    let calls = std::cell::Cell::new(0);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    assert!(validate_weights(&path, &cancelled).unwrap_err().contains("cancelled"));
    assert_eq!(fs::metadata(path).unwrap().len(), WEIGHTS_BYTES);
}

#[cfg(windows)]
#[test]
fn retained_windows_weights_handle_prevents_write_delete_and_replacement_until_job_release() {
    let fixture = Fixture::new();
    let weights = fixture.synthetic_weights();
    assert!(OpenOptions::new().write(true).open(&weights.path).is_err());
    assert!(fs::remove_file(&weights.path).is_err());
    let path = weights.path.clone();
    drop(weights);
    assert!(OpenOptions::new().write(true).open(path).is_ok());
}

#[test]
fn every_codec_backend_resolution_and_repair_choice_keeps_nnedi_before_the_existing_filter_chain() {
    use crate::ffmpeg_compat::VideoSyncMode;
    let fixture = Fixture::new();
    let weights = fixture.synthetic_weights();
    for field in [FieldOrder::TopFirst, FieldOrder::BottomFirst] {
        let source = prepared(&weights, field, VideoSyncMode::FpsMode);
        for format in OutputFormat::ALL {
            for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
                for resolution in OutputResolution::ALL {
                    for repair in [false, true] {
                        let mut settings = ConversionSettings::default();
                        settings.output_format = format;
                        settings.resolution = resolution;
                        settings.repair.denoise = repair;
                        let plan = ConversionPlan {
                            input: fixture.0.join("input.mov"),
                            output: fixture.0.join("input-Converted.mp4"),
                            settings,
                        };
                        let temporary = fixture.0.join(".converter-owned.partial.mp4");
                        let original = crate::encoding::conversion_arguments(&plan, &temporary, backend).unwrap();
                        let actual = source.arguments(&original).unwrap();
                        let index = original.iter().position(|argument| argument == "-vf").unwrap() + 1;
                        let previous = original[index].to_str().unwrap();
                        assert_eq!(actual[index], OsString::from(format!("{},{previous}", filter(field))));
                        let encoder = backend.map_or_else(
                            || crate::conversion_profiles::cpu_encoder(format),
                            |brand| crate::conversion_profiles::gpu_encoder(format, brand),
                        );
                        assert!(actual.windows(2).any(|pair| pair[0] == "-c:v" && pair[1] == encoder));
                        assert!(actual.contains(&OsString::from("libopus")));
                        assert_eq!(actual.last(), Some(&temporary.as_os_str().to_owned()));
                        assert!(!actual.iter().any(|argument| argument == "-r"));
                        assert_eq!(actual.iter().filter(|argument| *argument == "-vf").count(), 1);
                        assert!(actual.windows(2).any(|pair| pair[0] == "-fps_mode" && pair[1] == "passthrough"));
                        let mut without_filter = actual.clone();
                        without_filter[index] = original[index].clone();
                        if !original.iter().any(|argument| argument == "-fps_mode") {
                            let timing = without_filter.iter().position(|argument| argument == "-fps_mode").unwrap();
                            without_filter.drain(timing..timing + 2);
                        }
                        assert_eq!(without_filter, original, "Only the filter and necessary passthrough timing may change");
                    }
                }
            }
        }
    }
}

#[test]
fn per_child_weights_directory_avoids_filter_path_escaping_and_preserves_env_audio_snapshot_and_output() {
    use crate::ffmpeg_compat::VideoSyncMode;
    let fixture = Fixture::new();
    let weights = fixture.synthetic_weights();
    for mode in [VideoSyncMode::FpsMode, VideoSyncMode::Vsync] {
        let source = prepared(&weights, FieldOrder::TopFirst, mode);
        let mut settings = ConversionSettings::default();
        settings.no_sound = true;
        let plan = ConversionPlan {
            input: fixture.0.join("source.mov"), output: fixture.0.join("source-Converted.mp4"), settings,
        };
        let temporary = fixture.0.join(".converter-fixed.partial.mp4");
        let original = crate::encoding::conversion_arguments(&plan, &temporary, None).unwrap();
        let executable = verified(mode);
        let mut command = executable.conversion_command(&original);
        command.env("CONVERTER_CONTROLLED_ENV", "preserved");
        let adapted = source.apply(command).unwrap();
        assert_eq!(adapted.get_program(), executable.path.as_os_str());
        assert_eq!(adapted.get_current_dir(), Some(fixture.0.as_path()));
        assert!(adapted.get_envs().any(|(key, value)| key == "CONVERTER_CONTROLLED_ENV" && value == Some(OsStr::new("preserved"))));
        let actual: Vec<_> = adapted.get_args().map(OsString::from).collect();
        let (option, value) = mode.arguments();
        assert!(actual.windows(2).any(|pair| pair[0] == option && pair[1] == value));
        assert!(actual.contains(&OsString::from("-an")));
        assert!(!actual.contains(&OsString::from("libopus")));
        assert_eq!(actual.last().unwrap(), temporary.as_os_str());
        let filter = actual[actual.iter().position(|argument| argument == "-vf").unwrap() + 1].to_str().unwrap();
        assert!(filter.contains("weights=nnedi3_weights.bin"));
        assert!(!filter.contains(fixture.0.to_str().unwrap()));
    }
}

#[test]
fn malformed_chains_duplicate_passes_forced_rates_and_mismatched_executables_fail_before_spawn() {
    use crate::ffmpeg_compat::VideoSyncMode;
    let fixture = Fixture::new();
    let weights = fixture.synthetic_weights();
    let source = prepared(&weights, FieldOrder::TopFirst, VideoSyncMode::FpsMode);
    let arrays = [
        vec!["out.mp4"],
        vec!["-vf", "pad=1:1", "-vf", "pad=1:1", "out.mp4"],
        vec!["-vf", "nnedi=field=tf", "out.mp4"],
        vec!["-vf", "pad=1:1", "-r", "25", "out.mp4"],
        vec!["-vf", "pad=1:1", "-fps_mode", "cfr", "out.mp4"],
        vec!["-vf", "pad=1:1", "-fps_mode", "passthrough", "-vsync", "0", "out.mp4"],
    ];
    for arguments in arrays {
        let arguments: Vec<_> = arguments.into_iter().map(OsString::from).collect();
        assert!(source.arguments(&arguments).is_err(), "{arguments:?}");
    }
    assert!(source.apply(Command::new("wrong-executable")).is_err());
}