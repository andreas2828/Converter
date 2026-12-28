use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::settings::{ConversionSettings, OutputFormat, OutputResolution};

pub const TEMPORARY_PREFIX: &str = ".converter-";

pub const SUPPORTED_VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "mov", "avi", "wmv", "webm", "mpeg", "mpg", "mts",
    "m2ts", "ts", "flv", "vob", "ogv", "3gp", "3g2",
];

const EVEN_CANVAS_FILTER: &str =
    "pad=width=ceil(iw/2)*2:height=ceil(ih/2)*2:x=0:y=0:color=black";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkipReason {
    AlreadyConverted,
    OutputExists,
    InternalTemporary,
    UnsupportedType,
}

impl SkipReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::AlreadyConverted => "Already converted",
            Self::OutputExists => "Converted output already exists",
            Self::InternalTemporary => "Converter temporary file",
            Self::UnsupportedType => "Unsupported input file type",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConversionPlan {
    pub input: PathBuf,
    pub output: PathBuf,
    pub settings: ConversionSettings,
}

#[derive(Clone, Debug)]
pub enum PlanOutcome {
    Ready(ConversionPlan),
    Skipped {
        input: PathBuf,
        reason: SkipReason,
    },
}

pub fn is_supported_video(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            SUPPORTED_VIDEO_EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

pub fn is_converted_input(path: &Path) -> bool {
    path.file_stem().is_some_and(|stem| {
        stem.to_string_lossy()
            .to_ascii_lowercase()
            .ends_with("-converted")
    })
}

pub fn is_internal_temporary(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .starts_with(TEMPORARY_PREFIX)
    })
}

pub fn converted_output_path(input: &Path) -> Result<PathBuf, String> {
    let stem = input
        .file_stem()
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| "Input has no usable filename".to_owned())?;

    let mut filename = OsString::from(stem);
    filename.push("-Converted.mp4");
    Ok(input.with_file_name(filename))
}

/// Check for any existing directory entry, including a directory or dangling link.
pub fn destination_exists(output: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(output) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "Cannot inspect output destination {}: {error}",
            output.display()
        )),
    }
}

/// Snapshot the settings so later UI changes cannot mutate an already queued job.
pub fn plan_conversion(
    input: &Path,
    settings: &ConversionSettings,
) -> Result<PlanOutcome, String> {
    let input = input
        .canonicalize()
        .map_err(|error| format!("Cannot access input {}: {error}", input.display()))?;

    if !input.is_file() {
        return Err("Drop a video file; use the folder controls for a directory".to_owned());
    }

    let reason = if is_internal_temporary(&input) {
        Some(SkipReason::InternalTemporary)
    } else if is_converted_input(&input) {
        Some(SkipReason::AlreadyConverted)
    } else if !is_supported_video(&input) {
        Some(SkipReason::UnsupportedType)
    } else {
        None
    };

    if let Some(reason) = reason {
        return Ok(PlanOutcome::Skipped { input, reason });
    }

    let output = converted_output_path(&input)?;
    if destination_exists(&output)? {
        return Ok(PlanOutcome::Skipped {
            input,
            reason: SkipReason::OutputExists,
        });
    }

    let mut settings = settings.clone();
    settings.controls = settings.controls.effective_for_format(settings.output_format);
    Ok(PlanOutcome::Ready(ConversionPlan {
        input,
        output,
        settings,
    }))
}

/// Orientation-aware bounds: landscape 1280x720/1920x1080, portrait transposed.
/// Each requested scale dimension is capped at the corresponding input dimension.
pub fn resolution_filter(resolution: OutputResolution) -> String {
    resolution_filter_for_backend(resolution, false)
}

pub fn cuda_resolution_filter(resolution: OutputResolution) -> String {
    resolution_filter_for_backend(resolution, true)
}

fn resolution_filter_for_backend(resolution: OutputResolution, cuda: bool) -> String {
    let (scaler, interpolation) = if cuda {
        ("scale_cuda", "interp_algo=lanczos")
    } else {
        ("scale", "flags=lanczos")
    };
    let picture = match resolution {
        OutputResolution::NoChange => return EVEN_CANVAS_FILTER.to_owned(),
        OutputResolution::P720 => format!(
            "{scaler}=w='min(iw,if(gte(iw,ih),1280,720))':h='min(ih,if(gte(iw,ih),720,1280))':force_original_aspect_ratio=decrease:{interpolation}"
        ),
        OutputResolution::P1080 => format!(
            "{scaler}=w='min(iw,if(gte(iw,ih),1920,1080))':h='min(ih,if(gte(iw,ih),1080,1920))':force_original_aspect_ratio=decrease:{interpolation}"
        ),
        OutputResolution::P1440 => format!(
            "{scaler}=w='min(iw,if(gte(iw,ih),2560,1440))':h='min(ih,if(gte(iw,ih),1440,2560))':force_original_aspect_ratio=decrease:{interpolation}"
        ),
        OutputResolution::P2160 => format!(
            "{scaler}=w='min(iw,if(gte(iw,ih),3840,2160))':h='min(ih,if(gte(iw,ih),2160,3840))':force_original_aspect_ratio=decrease:{interpolation}"
        ),
        OutputResolution::Custom { width, height } => {
            let width = width.clamp(
                crate::settings::CUSTOM_RESOLUTION_MIN,
                crate::settings::CUSTOM_RESOLUTION_MAX,
            );
            let height = height.clamp(
                crate::settings::CUSTOM_RESOLUTION_MIN,
                crate::settings::CUSTOM_RESOLUTION_MAX,
            );
            format!(
                "{scaler}=w='min(iw,{width})':h='min(ih,{height})':force_original_aspect_ratio=decrease:{interpolation}"
            )
        }
    };
    if cuda {
        // Decode remains independent of CUDA decoder support. Only resizing moves
        // to CUDA; download before the unchanged software even-canvas padding.
        format!("format=nv12,hwupload_cuda,{picture},hwdownload,format=nv12,{EVEN_CANVAS_FILTER}")
    } else {
        format!("{picture},{EVEN_CANVAS_FILTER}")
    }
}

/// Build argument arrays only. The worker must reserve and own temporary_output
/// before using -y, and must finalize it without overwriting an existing output.
pub fn cpu_arguments(
    plan: &ConversionPlan,
    temporary_output: &Path,
) -> Result<Vec<OsString>, String> {
    if temporary_output == plan.input
        || temporary_output == plan.output
        || temporary_output.parent() != plan.output.parent()
        || !is_internal_temporary(temporary_output)
        || !temporary_output
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
    {
        return Err(
            "Conversion requires a separately reserved Converter temporary MP4 beside the output"
                .to_owned(),
        );
    }


    let mut arguments: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-loglevel",
        "info",
        "-progress",
        "pipe:1",
        "-y",
        "-i",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();

    arguments.push(plan.input.as_os_str().to_owned());
    arguments.extend(
        ["-map", "0:V:0", "-sn", "-dn"].into_iter().map(OsString::from),
    );
    let pix_fmt = if let Some(custom_encoder) = plan.settings.custom_encoder.as_deref() {
        arguments.extend(crate::conversion_profiles::custom_encoder_video_options(
            custom_encoder,
            &plan.settings.controls,
        )?);
        if custom_encoder.eq_ignore_ascii_case("libx264rgb") {
            "rgb24"
        } else {
            plan.settings.color.cpu_pix_fmt()
        }
    } else {
        arguments.extend(crate::conversion_profiles::cpu_video_options_with_color(
            plan.settings.output_format,
            &plan.settings.controls,
            plan.settings.color,
        ));
        plan.settings.color.cpu_pix_fmt()
    };
    arguments.extend(["-pix_fmt", pix_fmt, "-vf"].into_iter().map(OsString::from));
    arguments.push(OsString::from(crate::repair::filter_chain_with_options(
        &plan.settings.repair,
        plan.settings.resolution,
        false,
        plan.settings.color,
        plan.settings.rotation,
    )?));
    arguments.extend(
        plan.settings
            .color
            .hdr_arguments()
            .iter()
            .copied()
            .map(OsString::from),
    );
    if plan.settings.custom_encoder.is_none() && plan.settings.output_format == OutputFormat::Hevc {
        arguments.extend(["-tag:v", "hvc1"].into_iter().map(OsString::from));
    }

    if plan.settings.no_sound {
        arguments.push(OsString::from("-an"));
    } else {
        arguments.extend(
            ["-map", "0:a:0?", "-c:a", "libopus", "-b:a", "64k"]
                .into_iter()
                .map(OsString::from),
        );
    }

    arguments.extend(
        ["-movflags", "+faststart", "-f", "mp4"]
            .into_iter()
            .map(OsString::from),
    );
    arguments.push(temporary_output.as_os_str().to_owned());
    Ok(arguments)
}

#[derive(Clone, Debug, Default)]
pub struct ProgressSnapshot {
    pub frame: Option<u64>,
    pub output_time: Option<Duration>,
    pub speed: Option<f64>,
    pub stream_finished: bool,
}

impl ProgressSnapshot {
    /// Progress end is not job success: exit status and output finalization still matter.
    pub fn apply_line(&mut self, line: &str) -> bool {
        let Some((key, value)) = line.trim().split_once('=') else {
            return false;
        };

        match key {
            "frame" => {
                if let Ok(frame) = value.trim().parse::<u64>() {
                    self.frame = Some(frame);
                    return true;
                }
            }
            "out_time_us" => {
                if let Ok(microseconds) = value.trim().parse::<u64>() {
                    self.output_time = Some(Duration::from_micros(microseconds));
                    return true;
                }
            }
            "out_time" => {
                if let Some(time) = parse_media_time(value) {
                    self.output_time = Some(time);
                    return true;
                }
            }
            "speed" => {
                if let Some(speed) = value
                    .trim()
                    .trim_end_matches('x')
                    .parse::<f64>()
                    .ok()
                    .filter(|speed| speed.is_finite() && *speed >= 0.0)
                {
                    self.speed = Some(speed);
                    return true;
                }
            }
            "progress" => match value.trim() {
                "end" => {
                    self.stream_finished = true;
                    return true;
                }
                "continue" => {
                    self.stream_finished = false;
                    return true;
                }
                _ => {}
            },
            _ => {}
        }

        false
    }
}

pub fn parse_media_time(value: &str) -> Option<Duration> {
    let mut parts = value.trim().split(':');
    let hours = parts.next()?.parse::<u64>().ok()?;
    let minutes = parts.next()?.parse::<u64>().ok()?;
    let seconds = parts.next()?.parse::<f64>().ok()?;

    if parts.next().is_some()
        || minutes >= 60
        || !seconds.is_finite()
        || !(0.0..60.0).contains(&seconds)
    {
        return None;
    }

    Duration::try_from_secs_f64(hours as f64 * 3600.0 + minutes as f64 * 60.0 + seconds)
        .ok()
}

pub fn duration_from_diagnostic(line: &str) -> Option<Duration> {
    let (_, remainder) = line.split_once("Duration:")?;
    parse_media_time(remainder.split(',').next()?.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory {
        root: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            for _ in 0..100 {
                let number = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
                let root = std::env::temp_dir().join(format!(
                    "converter-plan-tests-{}-{number}",
                    std::process::id()
                ));
                match fs::create_dir(&root) {
                    Ok(()) => return Self { root },
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("Cannot create test directory: {error}"),
                }
            }
            panic!("Cannot reserve a unique test directory");
        }

        fn input(&self, filename: &str) -> PathBuf {
            let input = self.root.join(filename);
            fs::write(&input, b"planning fixture; not a real video").unwrap();
            input
        }

        fn ready_plan(&self, filename: &str) -> ConversionPlan {
            match plan_conversion(&self.input(filename), &ConversionSettings::default()).unwrap() {
                PlanOutcome::Ready(plan) => plan,
                PlanOutcome::Skipped { reason, .. } => {
                    panic!("Unexpected skip: {}", reason.label());
                }
            }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn strings(arguments: &[OsString]) -> Vec<String> {
        arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    fn has_pair(arguments: &[String], key: &str, value: &str) -> bool {
        arguments
            .windows(2)
            .any(|pair| pair[0] == key && pair[1] == value)
    }

    #[test]
    fn supported_video_extensions_are_case_insensitive() {
        assert!(is_supported_video(Path::new("clip.MP4")));
        assert!(is_supported_video(Path::new("clip.Mov")));
        assert!(is_supported_video(Path::new("clip.mkv")));
        assert!(!is_supported_video(Path::new("notes.txt")));
        assert!(!is_supported_video(Path::new("sound.mp3")));
    }

    #[test]
    fn output_name_changes_only_the_final_extension_and_adds_the_suffix() {
        assert_eq!(
            converted_output_path(Path::new("holiday.part.one.MOV")).unwrap(),
            PathBuf::from("holiday.part.one-Converted.mp4")
        );
    }

    #[test]
    fn unicode_and_spaces_are_preserved_in_paths_and_arguments() {
        let directory = TestDirectory::new();
        let plan = directory.ready_plan("Åland & friends clip.mov");
        assert_eq!(
            plan.output.file_name().unwrap(),
            OsStr::new("Åland & friends clip-Converted.mp4")
        );

        let temporary = plan.output.with_file_name(".converter-test.partial.mp4");
        let arguments = cpu_arguments(&plan, &temporary).unwrap();
        assert!(arguments
            .iter()
            .any(|argument| argument.as_os_str() == plan.input.as_os_str()));
        assert_eq!(
            arguments.last().unwrap().as_os_str(),
            temporary.as_os_str()
        );
    }

    #[test]
    fn generated_converted_inputs_are_skipped_case_insensitively() {
        let directory = TestDirectory::new();
        let result = plan_conversion(
            &directory.input("holiday-CONVERTED.MP4"),
            &ConversionSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            result,
            PlanOutcome::Skipped {
                reason: SkipReason::AlreadyConverted,
                ..
            }
        ));
    }

    #[test]
    fn internal_temporary_inputs_are_skipped() {
        let directory = TestDirectory::new();
        let result = plan_conversion(
            &directory.input(".converter-abandoned.partial.mp4"),
            &ConversionSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            result,
            PlanOutcome::Skipped {
                reason: SkipReason::InternalTemporary,
                ..
            }
        ));
    }

    #[test]
    fn a_missing_input_is_rejected() {
        let directory = TestDirectory::new();
        assert!(plan_conversion(
            &directory.root.join("missing.mp4"),
            &ConversionSettings::default()
        )
        .is_err());
    }

    #[test]
    fn a_directory_is_not_treated_as_a_video_file() {
        let directory = TestDirectory::new();
        assert!(plan_conversion(&directory.root, &ConversionSettings::default()).is_err());
    }

    #[test]
    fn unsupported_files_are_explicitly_skipped() {
        let directory = TestDirectory::new();
        let result = plan_conversion(
            &directory.input("notes.txt"),
            &ConversionSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            result,
            PlanOutcome::Skipped {
                reason: SkipReason::UnsupportedType,
                ..
            }
        ));
    }

    #[test]
    fn existing_output_is_skipped_without_touching_either_file() {
        let directory = TestDirectory::new();
        let input = directory.input("holiday.mov").canonicalize().unwrap();
        let output = converted_output_path(&input).unwrap();
        fs::write(&output, b"existing converted output").unwrap();
        let original = fs::read(&input).unwrap();

        let result = plan_conversion(&input, &ConversionSettings::default()).unwrap();
        assert!(matches!(
            result,
            PlanOutcome::Skipped {
                reason: SkipReason::OutputExists,
                ..
            }
        ));
        assert_eq!(fs::read(&input).unwrap(), original);
        assert_eq!(fs::read(&output).unwrap(), b"existing converted output");
    }

    #[test]
    fn an_existing_directory_also_blocks_the_output_destination() {
        let directory = TestDirectory::new();
        let input = directory.input("holiday.mov").canonicalize().unwrap();
        fs::create_dir(converted_output_path(&input).unwrap()).unwrap();
        assert!(matches!(
            plan_conversion(&input, &ConversionSettings::default()).unwrap(),
            PlanOutcome::Skipped {
                reason: SkipReason::OutputExists,
                ..
            }
        ));
    }

    #[test]
    fn queued_settings_are_a_snapshot_not_a_reference_to_the_ui() {
        let directory = TestDirectory::new();
        let mut settings = ConversionSettings::default();
        settings.output_format = OutputFormat::Hevc;
        let PlanOutcome::Ready(plan) =
            plan_conversion(&directory.input("holiday.mov"), &settings).unwrap()
        else {
            panic!("Expected a ready plan");
        };

        settings.no_sound = true;
        settings.resolution = OutputResolution::P720;
        settings.output_format = OutputFormat::Av1;
        settings.controls.set_quality_crf(20);
        settings.controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        assert!(!plan.settings.no_sound);
        assert_eq!(plan.settings.resolution, OutputResolution::NoChange);
        assert_eq!(plan.settings.output_format, OutputFormat::Hevc);
        assert_eq!(plan.settings.controls.quality_crf(), 28);
        assert_eq!(
            plan.settings.controls.cpu_speed(),
            crate::settings::conversion_controls::CpuSpeed::VerySlow,
        );
        assert!(!plan.settings.controls.manually_adjusted(
            crate::settings::conversion_controls::ConversionControl::Quality,
        ));
    }

    #[test]
    fn cpu_profile_uses_the_requested_video_audio_and_container_settings() {
        let directory = TestDirectory::new();
        let plan = directory.ready_plan("holiday.mov");
        let temporary = plan.output.with_file_name(".converter-test.partial.mp4");
        let arguments = strings(&cpu_arguments(&plan, &temporary).unwrap());

        for (key, value) in [
            ("-c:v", "libx264"),
            ("-preset", "veryslow"),
            ("-crf", "23"),
            ("-pix_fmt", "yuv420p"),
            ("-c:a", "libopus"),
            ("-b:a", "64k"),
            ("-movflags", "+faststart"),
            ("-progress", "pipe:1"),
            ("-map", "0:V:0"),
            ("-map", "0:a:0?"),
            ("-f", "mp4"),
        ] {
            assert!(has_pair(&arguments, key, value), "Missing {key} {value}");
        }
        assert!(!arguments.iter().any(|argument| argument == "-an"));
    }

    #[test]
    fn no_sound_omits_audio_mapping_and_encoding_options() {
        let directory = TestDirectory::new();
        let mut plan = directory.ready_plan("holiday.mov");
        plan.settings.no_sound = true;
        let temporary = plan.output.with_file_name(".converter-test.partial.mp4");
        let arguments = strings(&cpu_arguments(&plan, &temporary).unwrap());

        assert!(arguments.iter().any(|argument| argument == "-an"));
        assert!(!arguments.iter().any(|argument| argument == "-c:a"));
        assert!(!arguments.iter().any(|argument| argument == "-b:a"));
        assert!(!arguments.iter().any(|argument| argument == "0:a:0?"));
    }

    #[test]
    fn final_or_original_paths_cannot_be_used_as_temporary_output() {
        let directory = TestDirectory::new();
        let plan = directory.ready_plan("holiday.mp4");
        assert!(cpu_arguments(&plan, &plan.input).is_err());
        assert!(cpu_arguments(&plan, &plan.output).is_err());
    }

    #[test]
    fn temporary_output_must_have_the_reserved_prefix_and_be_a_sibling_mp4() {
        let directory = TestDirectory::new();
        let plan = directory.ready_plan("holiday.mov");
        assert!(cpu_arguments(&plan, &plan.output.with_file_name("unreserved.mp4")).is_err());
        assert!(cpu_arguments(
            &plan,
            &plan.output.with_file_name(".converter-unexpected.txt")
        )
        .is_err());
        assert!(cpu_arguments(
            &plan,
            &directory.root.join("elsewhere").join(".converter-test.mp4")
        )
        .is_err());
    }

    #[test]
    fn arguments_target_only_the_temporary_file_not_the_final_output() {
        let directory = TestDirectory::new();
        let plan = directory.ready_plan("holiday.mov");
        let temporary = plan.output.with_file_name(".converter-test.partial.mp4");
        let arguments = cpu_arguments(&plan, &temporary).unwrap();
        assert!(!arguments
            .iter()
            .any(|argument| argument.as_os_str() == plan.output.as_os_str()));
    }

    #[test]
    fn no_change_does_not_scale_the_picture_or_reset_its_sample_aspect_ratio() {
        let filter = resolution_filter(OutputResolution::NoChange);
        assert_eq!(filter, EVEN_CANVAS_FILTER);
        assert!(!filter.contains("scale"));
        assert!(!filter.contains("setsar"));
    }

    #[test]
    fn resolution_filters_cap_both_dimensions_and_preserve_orientation() {
        let filter = resolution_filter(OutputResolution::P720);
        assert!(filter.contains("min(iw,if(gte(iw,ih),1280,720))"));
        assert!(filter.contains("min(ih,if(gte(iw,ih),720,1280))"));
        assert!(filter.contains("force_original_aspect_ratio=decrease"));
        assert!(filter.ends_with(EVEN_CANVAS_FILTER));

        let filter = resolution_filter(OutputResolution::P1080);
        assert!(filter.contains("min(iw,if(gte(iw,ih),1920,1080))"));
        assert!(filter.contains("min(ih,if(gte(iw,ih),1080,1920))"));
    }

    #[test]
    fn media_time_parser_accepts_fractional_seconds_and_rejects_invalid_values() {
        assert_eq!(
            parse_media_time("00:01:23.250").unwrap().as_micros(),
            83_250_000
        );
        for invalid in ["N/A", "-00:00:01", "00:60:00", "00:00:60", "00:00:NaN", "1:2:3:4"] {
            assert!(parse_media_time(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn progress_parser_uses_microseconds_and_does_not_claim_job_success() {
        let mut progress = ProgressSnapshot::default();
        assert!(progress.apply_line("frame=42"));
        assert!(progress.apply_line("out_time_us=1500000"));
        assert!(progress.apply_line("speed=2.5x"));
        assert!(progress.apply_line("progress=end"));
        assert_eq!(progress.frame, Some(42));
        assert_eq!(progress.output_time, Some(Duration::from_millis(1500)));
        assert_eq!(progress.speed, Some(2.5));
        assert!(progress.stream_finished);
    }

    #[test]
    fn progress_parser_ignores_invalid_or_non_finite_values() {
        let mut progress = ProgressSnapshot::default();
        assert!(!progress.apply_line("speed=NaNx"));
        assert!(!progress.apply_line("speed=infx"));
        assert!(!progress.apply_line("out_time_us=-1"));
        assert!(!progress.apply_line("out_time_ms=1500000"));
        assert!(!progress.apply_line("unrelated diagnostic"));
        assert_eq!(progress.speed, None);
        assert_eq!(progress.output_time, None);
    }

    #[test]
    fn duration_parser_handles_known_and_unknown_input_durations() {
        assert_eq!(
            duration_from_diagnostic("  Duration: 00:02:03.500, start: 0.0"),
            Some(Duration::from_millis(123_500))
        );
        assert!(duration_from_diagnostic("Duration: N/A, start: 0.0").is_none());
        assert!(duration_from_diagnostic("unrelated diagnostic").is_none());
    }
}