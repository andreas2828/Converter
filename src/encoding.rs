use std::ffi::{OsStr, OsString};
use std::path::Path;

use crate::conversion::{cpu_arguments, ConversionPlan};
use crate::gpu::GpuBrand;

pub fn conversion_arguments(
    plan: &ConversionPlan,
    temporary: &Path,
    backend: Option<GpuBrand>,
) -> Result<Vec<OsString>, String> {
    let mut arguments = cpu_arguments(plan, temporary)?;
    if plan.settings.custom_encoder.is_some() {
        return Ok(arguments);
    }
    let Some(brand) = backend.filter(|_| plan.settings.use_gpu) else {
        return Ok(arguments);
    };
    let mut options = crate::conversion_profiles::ConversionProfileKey::from_controls(
        &plan.settings.controls,
    ).options_for(plan.settings.output_format, brand)?;
    if plan.settings.output_format == crate::settings::OutputFormat::H264
        && !plan.settings.color.uses_default_8bit_420()
    {
        // Let the hardware encoder choose its matching 10-bit / 4:4:4 H.264 profile.
        if let Some(pos) = options.windows(2).position(|pair| pair == ["-profile:v", "high"]) {
            options.drain(pos..pos + 2);
        }
    }
    let codec = arguments.windows(2).position(|pair| {
        pair[0] == OsStr::new("-c:v") && pair[1] == OsStr::new(
            crate::conversion_profiles::cpu_encoder(plan.settings.output_format),
        )
    }).ok_or_else(|| "CPU argument contract has no expected video encoder".to_owned())?;
    let filter = arguments.iter().enumerate().skip(codec + 2)
        .find(|(_, argument)| argument.as_os_str() == OsStr::new("-vf"))
        .map(|(index, _)| index)
        .ok_or_else(|| "CPU argument contract has no expected resolution filter".to_owned())?;
    let mut video: Vec<OsString> = [
        "-c:v", crate::conversion_profiles::gpu_encoder(plan.settings.output_format, brand),
    ]
        .into_iter().map(OsString::from).collect();
    video.extend(options);
    let pix_fmt = plan.settings.color.gpu_pix_fmt(brand);
    video.extend(["-pix_fmt", pix_fmt].into_iter().map(OsString::from));
    if brand == GpuBrand::Nvidia {
        arguments[filter + 1] = OsString::from(
            crate::repair::filter_chain_with_options(
                &plan.settings.repair,
                plan.settings.resolution,
                true,
                plan.settings.color,
                plan.settings.rotation,
            )?,
        );
    }
    arguments.splice(codec..filter, video);
    Ok(arguments)
}

#[cfg(test)]
mod tests {
    #[test]
    fn high_profile_is_h264_only_and_container_flags_remain_once_per_conversion() {
        use crate::settings::OutputFormat;
        for format in OutputFormat::ALL {
            for backend in std::iter::once(None).chain(GpuBrand::ALL.into_iter().map(Some)) {
                let (mut plan, temporary) = plan();
                plan.settings.output_format = format;
                plan.settings.controls =
                    crate::settings::conversion_controls::LinkedControls::for_scenario(format, backend);
                let arguments = conversion_arguments(&plan, &temporary, backend).unwrap();
                let profile_count = arguments.iter().filter(|arg| *arg == "-profile:v").count();
                assert_eq!(profile_count, usize::from(format == OutputFormat::H264));
                if format == OutputFormat::H264 {
                    assert!(arguments.windows(2).any(|pair| pair == ["-profile:v", "high"]));
                }
                assert!(!arguments.iter().any(|arg| arg == "-level:v" || arg == "-level"));
                assert_eq!(arguments.windows(2).filter(|pair| {
                    pair[0] == "-movflags" && pair[1] == "+faststart"
                }).count(), 1);
                assert_eq!(arguments.windows(2).filter(|pair| {
                    pair[0] == "-tag:v" && pair[1] == "hvc1"
                }).count(), usize::from(format == OutputFormat::Hevc));
                assert!(arguments.windows(2).any(|pair| pair == ["-c:a", "libopus"]));
                assert!(arguments.windows(2).any(|pair| pair == ["-b:a", "64k"]));
                assert!(!arguments.iter().any(|arg| arg == "-r"));
                assert_eq!(arguments.last().unwrap(), temporary.as_os_str());
            }
        }
    }
    use super::*;

    #[test]
    fn actual_gpu_arguments_use_the_selected_profile_and_match_its_validation_options() {
        use crate::conversion_profiles::{ConversionProfileKey, speed_presets};
        for brand in GpuBrand::ALL {
            let presets = speed_presets(Some(brand));
            for index in 0..presets.len() {
                let (mut plan, temporary) = plan();
                plan.settings.controls.set_speed_index(index as u8, presets.len() as u8);
                let key = ConversionProfileKey::from_controls(&plan.settings.controls);
                let options = key.options(brand).unwrap();
                let args = conversion_arguments(&plan, &temporary, Some(brand)).unwrap();
                assert!(args.windows(options.len()).any(|part| part == options.as_slice()));
                assert!(!args.contains(&OsString::from("-crf")));
                assert!(args.contains(&OsString::from("libopus")));
                assert!(args.contains(&OsString::from("+faststart")));
                assert_eq!(args.last().unwrap(), temporary.as_os_str());
            }
        }
    }

    #[test]
    fn nvidia_conversion_uses_the_same_reference_timestamp_option_as_its_probe() {
        let (plan, temporary) = plan();
        let args = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
        let probe = crate::gpu::probe_arguments(GpuBrand::Nvidia);
        for arguments in [&args, &probe] {
            assert!(arguments.windows(2).any(|pair| pair == ["-fps_mode", "passthrough"]));
            assert!(!arguments.iter().any(|argument| argument == "-vsync"));
        }
        assert!(args.contains(&OsString::from("h264_nvenc")));
        assert!(args.contains(&OsString::from("+faststart")));
        assert!(args.contains(&OsString::from("libopus")));
        assert_eq!(args.last().unwrap(), temporary.as_os_str());
    }
    use crate::settings::{ConversionSettings, OutputResolution};

    fn plan() -> (ConversionPlan, std::path::PathBuf) {
        let directory = std::env::temp_dir().canonicalize().unwrap();
        let input = directory.join("input sample.mov");
        let output = directory.join("input sample-Converted.mp4");
        let temporary = directory.join(".converter-profile.partial.mp4");
        let settings = ConversionSettings::default();
        (ConversionPlan { input, output, settings }, temporary)
    }

    #[test]
    fn verified_commands_match_probe_and_conversion_timing_without_other_changes() {
        use crate::ffmpeg_compat::VideoSyncMode;
        use crate::settings::OutputFormat;
        for mode in [VideoSyncMode::FpsMode, VideoSyncMode::Vsync] {
            for format in [OutputFormat::H264, OutputFormat::Hevc, OutputFormat::Av1] {
                let (mut plan, temporary) = plan();
                plan.settings.output_format = format;
                plan.settings.use_gpu = true;
                let path = std::env::temp_dir().join("controlled-compatibility-ffmpeg.exe");
                let version = "controlled compatibility fixture".to_owned();
                let executable = crate::ffmpeg::VerifiedFfmpeg { path, version, video_sync: mode };
                let snapshot = executable.clone();
                let mut later_selection = executable.clone();
                later_selection.video_sync = if mode == VideoSyncMode::FpsMode {
                    VideoSyncMode::Vsync
                } else {
                    VideoSyncMode::FpsMode
                };
                assert_ne!(snapshot, later_selection);

                let conversion = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
                let profile = crate::conversion_profiles::ConversionProfileKey::from_controls(
                    &plan.settings.controls,
                );
                let probe = profile.probe_arguments_for(format, GpuBrand::Nvidia).unwrap();
                for arguments in [&conversion, &probe] {
                    let command = snapshot.conversion_command(arguments);
                    assert_eq!(command.get_program(), snapshot.path.as_os_str());
                    let actual: Vec<OsString> = command.get_args().map(OsString::from).collect();
                    let mut expected = arguments.to_vec();
                    mode.apply_to(&mut expected);
                    assert_eq!(actual, expected);
                    let (option, value) = mode.arguments();
                    assert_eq!(actual.iter().filter(|argument| *argument == option).count(), 1);
                    assert!(actual.windows(2).any(|pair| pair[0] == option && pair[1] == value));
                    let other = if mode == VideoSyncMode::FpsMode { "-vsync" } else { "-fps_mode" };
                    assert!(!actual.iter().any(|argument| argument == other));
                    assert!(actual.windows(2).any(|pair| {
                        pair[0] == "-c:v" && pair[1] == crate::conversion_profiles::gpu_encoder(
                            format, GpuBrand::Nvidia,
                        )
                    }));
                }

                let cpu = conversion_arguments(&plan, &temporary, None).unwrap();
                let command = snapshot.conversion_command(&cpu);
                let actual: Vec<OsString> = command.get_args().map(OsString::from).collect();
                assert_eq!(actual, cpu);
            }
        }
    }

    #[test]
    fn gpu_profiles_replace_only_video_encoding_and_preserve_safe_output_audio_and_filtering() {
        for brand in GpuBrand::ALL {
            let (mut plan, temporary) = plan();
            plan.settings.resolution = OutputResolution::P720;
            let arguments = conversion_arguments(&plan, &temporary, Some(brand)).unwrap();
            assert!(arguments.contains(&OsString::from(brand.encoder())));
            assert!(!arguments.contains(&OsString::from("libx264")));
            assert!(!arguments.contains(&OsString::from("-crf")));
            assert!(arguments.contains(&OsString::from("libopus")));
            assert!(arguments.contains(&OsString::from("+faststart")));
            assert_eq!(arguments.last().unwrap(), temporary.as_os_str());
            assert!(arguments.iter().any(|arg| arg.to_string_lossy().contains("force_original_aspect_ratio")));
            if brand == GpuBrand::Nvidia {
                assert!(arguments.iter().any(|arg| {
                    let filter = arg.to_string_lossy();
                    filter.contains("scale_cuda=") && filter.contains("interp_algo=lanczos")
                }));
            } else {
                assert!(!arguments.iter().any(|arg| {
                    let filter = arg.to_string_lossy();
                    filter.contains("scale_cuda") || filter.contains("hwupload_cuda")
                }));
            }
        }
    }

    #[test]
    fn cpu_arguments_follow_every_integer_quality_and_discrete_speed_position() {
        use crate::settings::conversion_controls::CpuSpeed;
        for crf in 20..=30 {
            let (mut plan, temporary) = plan();
            plan.settings.controls.set_quality_crf(crf);
            let args = conversion_arguments(&plan, &temporary, None).unwrap();
            let quality = crf.to_string();
            assert!(args.windows(2).any(|pair| {
                pair[0] == "-crf" && pair[1] == OsStr::new(&quality)
            }));
            assert_eq!(args.iter().filter(|arg| *arg == "-crf").count(), 1);
            assert!(args.contains(&OsString::from("libx264")));
            assert!(args.contains(&OsString::from("libopus")));
            assert!(args.contains(&OsString::from("+faststart")));
            assert_eq!(args.last().unwrap(), temporary.as_os_str());
        }
        for speed in CpuSpeed::ALL {
            let (mut plan, temporary) = plan();
            plan.settings.controls.set_cpu_speed(speed);
            let args = conversion_arguments(&plan, &temporary, None).unwrap();
            assert!(args.windows(2).any(|pair| {
                pair[0] == "-preset" && pair[1] == OsStr::new(speed.preset())
            }));
            assert_eq!(args.iter().filter(|arg| *arg == "-preset").count(), 1);
        }
    }

    #[test]
    fn cpu_fallback_uses_the_snapshotted_controls_not_later_ui_changes() {
        use crate::settings::conversion_controls::CpuSpeed;
        let (mut plan, temporary) = plan();
        plan.settings.controls.set_size_level(60);
        plan.settings.controls.set_quality_crf(20);
        let snapshot = plan.clone();
        let original_crf = snapshot.settings.controls.quality_crf().to_string();
        let original_preset = snapshot.settings.controls.cpu_speed().preset();
        plan.settings.controls.set_cpu_speed(CpuSpeed::Fast);
        plan.settings.controls.set_quality_crf(35);
        let args = conversion_arguments(&snapshot, &temporary, None).unwrap();
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-crf" && pair[1] == OsStr::new(&original_crf)
        }));
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-preset" && pair[1] == OsStr::new(original_preset)
        }));
        assert_ne!(
            snapshot.settings.controls.quality_crf(),
            plan.settings.controls.quality_crf(),
        );
    }

    #[test]
    fn disabling_gpu_overrides_a_supplied_backend() {
        let (mut plan, temporary) = plan();
        plan.settings.use_gpu = false;
        assert_eq!(
            conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap(),
            cpu_arguments(&plan, &temporary).unwrap(),
        );
    }

    #[test]
    fn no_sound_is_preserved_for_every_gpu_profile() {
        for brand in GpuBrand::ALL {
            let (mut plan, temporary) = plan();
            plan.settings.no_sound = true;
            let arguments = conversion_arguments(&plan, &temporary, Some(brand)).unwrap();
            assert!(arguments.contains(&OsString::from("-an")));
            assert!(!arguments.contains(&OsString::from("libopus")));
        }
    }
    #[test]
    fn nvidia_worst_quality_and_slowest_speed_reach_qp30_p7_and_cuda_lanczos() {
        let (mut plan, temporary) = plan();
        plan.settings.controls.set_quality_crf(30);
        plan.settings.controls.set_speed_index(0, 7);
        plan.settings.resolution = OutputResolution::P1080;
        let args = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
        assert!(args.windows(2).any(|pair| pair == ["-c:v", "h264_nvenc"]));
        assert!(args.windows(2).any(|pair| pair == ["-qp", "30"]));
        assert!(args.windows(2).any(|pair| pair == ["-preset", "p7"]));
        let expected = crate::conversion::cuda_resolution_filter(OutputResolution::P1080);
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-vf" && pair[1] == OsStr::new(&expected)
        }));
        assert_eq!(args.iter().filter(|arg| *arg == "-vf").count(), 1);
        assert!(!args.iter().any(|arg| arg.to_string_lossy().contains("bluray")));
        assert!(args.contains(&OsString::from("+faststart")));
    }

    #[test]
    fn cuda_resizing_keeps_shared_bounds_and_padding_without_forcing_half_size() {
        for resolution in [OutputResolution::P720, OutputResolution::P1080] {
            let software = crate::conversion::resolution_filter(resolution);
            let expected = format!(
                "format=nv12,hwupload_cuda,{}",
                software.replacen("scale=", "scale_cuda=", 1).replace(
                    ":flags=lanczos,",
                    ":interp_algo=lanczos,hwdownload,format=nv12,",
                ),
            );
            let cuda = crate::conversion::cuda_resolution_filter(resolution);
            assert_eq!(cuda, expected);
            assert!(cuda.contains("force_original_aspect_ratio=decrease"));
            assert!(cuda.ends_with("pad=width=ceil(iw/2)*2:height=ceil(ih/2)*2:x=0:y=0:color=black"));
            assert!(!cuda.contains("iw*.5"));
            assert!(!cuda.contains("ih*.5"));
        }
        assert!(crate::conversion::cuda_resolution_filter(OutputResolution::P720)
            .contains("1280"));
        assert!(crate::conversion::cuda_resolution_filter(OutputResolution::P1080)
            .contains("1920"));
    }

    #[test]
    fn nvidia_no_change_does_not_resample_or_change_the_existing_padding_policy() {
        let (mut plan, temporary) = plan();
        plan.settings.resolution = OutputResolution::NoChange;
        let args = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
        let expected = crate::conversion::resolution_filter(OutputResolution::NoChange);
        assert!(args.windows(2).any(|pair| {
            pair[0] == "-vf" && pair[1] == OsStr::new(&expected)
        }));
        assert!(!args.iter().any(|arg| arg.to_string_lossy().contains("scale_cuda")));
        assert!(!args.iter().any(|arg| arg.to_string_lossy().contains("hwupload_cuda")));
    }

    #[test]
    fn cpu_fallback_does_not_inherit_cuda_filters_from_selected_nvidia_settings() {
        let (mut plan, temporary) = plan();
        plan.settings.controls.set_quality_crf(30);
        plan.settings.controls.set_speed_index(0, 7);
        plan.settings.resolution = OutputResolution::P1080;
        let gpu = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
        assert!(gpu.iter().any(|arg| arg.to_string_lossy().contains("scale_cuda")));
        let cpu = conversion_arguments(&plan, &temporary, None).unwrap();
        assert_eq!(cpu, cpu_arguments(&plan, &temporary).unwrap());
        assert!(cpu.windows(2).any(|pair| pair == ["-c:v", "libx264"]));
        assert!(cpu.windows(2).any(|pair| pair == ["-crf", "30"]));
        assert!(!cpu.iter().any(|arg| {
            let text = arg.to_string_lossy();
            text.contains("scale_cuda") || text.contains("hwupload_cuda")
                || text.contains("hwdownload")
        }));
    }
    #[test]
    fn all_formats_reach_the_requested_cpu_or_gpu_encoder_without_changing_container() {
        use crate::conversion_profiles::{cpu_encoder, gpu_encoder};
        use crate::settings::OutputFormat;
        for format in OutputFormat::ALL {
            let (mut plan, temporary) = plan();
            plan.settings.output_format = format;
            plan.settings.resolution = OutputResolution::P1080;
            for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
                let args = conversion_arguments(&plan, &temporary, backend).unwrap();
                let expected = backend.map(|brand| gpu_encoder(format, brand))
                    .unwrap_or_else(|| cpu_encoder(format));
                assert!(args.windows(2).any(|pair| pair[0] == "-c:v" && pair[1] == expected));
                assert_eq!(args.iter().filter(|arg| *arg == "-c:v").count(), 1);
                assert!(args.windows(2).any(|pair| pair == ["-f", "mp4"]));
                assert!(args.contains(&OsString::from("+faststart")));
                assert!(args.contains(&OsString::from("libopus")));
                assert_eq!(args.last().unwrap(), temporary.as_os_str());
                if format == OutputFormat::Hevc {
                    assert!(args.windows(2).any(|pair| pair == ["-tag:v", "hvc1"]));
                } else {
                    assert!(!args.iter().any(|arg| arg == "-tag:v"));
                }
                if backend.is_some() {
                    assert!(!args.iter().any(|arg| arg == "-crf" || arg == "-cpu-used"));
                }
            }
        }
    }

    #[test]
    fn hevc_and_av1_cpu_fallback_keep_the_selected_codec_and_quality() {
        use crate::conversion_profiles::cpu_encoder;
        use crate::settings::OutputFormat;
        for format in [OutputFormat::Hevc, OutputFormat::Av1] {
            let (mut plan, temporary) = plan();
            plan.settings.output_format = format;
            plan.settings.controls = crate::settings::conversion_controls::LinkedControls::for_scenario(format, Some(GpuBrand::Nvidia));
            let quality = crate::settings::conversion_controls::quality_range(format).maximum;
            plan.settings.controls.set_quality_crf(quality);
            let expected_quality = quality.to_string();
            let gpu = conversion_arguments(&plan, &temporary, Some(GpuBrand::Nvidia)).unwrap();
            let cpu = conversion_arguments(&plan, &temporary, None).unwrap();
            assert!(gpu.windows(2).any(|pair| pair[0] == "-qp" && pair[1] == OsStr::new(&expected_quality)));
            assert!(cpu.windows(2).any(|pair| pair[0] == "-c:v" && pair[1] == cpu_encoder(format)));
            assert!(cpu.windows(2).any(|pair| pair[0] == "-crf" && pair[1] == OsStr::new(&expected_quality)));
            assert!(!cpu.iter().any(|arg| arg == "libx264"));
            assert!(!cpu.iter().any(|arg| arg.to_string_lossy().contains("scale_cuda")));
        }
    }

    #[test]
    fn codec_snapshot_is_not_changed_by_later_format_selection() {
        use crate::settings::OutputFormat;
        let (mut plan, temporary) = plan();
        plan.settings.output_format = OutputFormat::Hevc;
        let snapshot = plan.clone();
        plan.settings.output_format = OutputFormat::Av1;
        let args = conversion_arguments(&snapshot, &temporary, Some(GpuBrand::Nvidia)).unwrap();
        assert!(args.contains(&OsString::from("hevc_nvenc")));
        assert!(!args.contains(&OsString::from("av1_nvenc")));
        assert!(args.windows(2).any(|pair| pair == ["-tag:v", "hvc1"]));
    }
}