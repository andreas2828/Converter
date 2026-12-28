use super::*;

#[test]
fn disabled_repair_is_exactly_the_existing_cpu_and_cuda_filter_for_every_resolution() {
    let repair = RepairSettings::default();
    for resolution in OutputResolution::ALL {
        assert_eq!(filter_chain(&repair, resolution, false).unwrap(),
            crate::conversion::resolution_filter(resolution));
        assert_eq!(filter_chain(&repair, resolution, true).unwrap(),
            crate::conversion::cuda_resolution_filter(resolution));
    }
}

fn assert_single_deshake_resize(chain: &str, cuda: bool) {
    let stabilization = chain.find("deshake=").unwrap();
    let crop = chain.find("crop=").unwrap();
    let aspect_before = chain.find(ASPECT_SYNC_FILTER).unwrap();
    let resize = chain.find(if cuda { "scale_cuda=" } else { "scale=" }).unwrap();
    let aspect_after = chain.rfind(ASPECT_SYNC_FILTER).unwrap();
    assert!(stabilization < crop && crop < aspect_before);
    assert!(aspect_before < resize && resize < aspect_after);
    assert_eq!(chain.matches("crop=").count(), 1);
    assert_eq!(chain.matches("scale=").count() + chain.matches("scale_cuda=").count(), 1);
    assert_eq!(chain.matches(ASPECT_SYNC_FILTER).count(), 2);
    assert!(chain.ends_with(ASPECT_SYNC_FILTER));
    for forbidden in ["pad=", "edge=blank", "edge=mirror", "edge=clamp", "fps=", "setpts="] {
        assert!(!chain.contains(forbidden), "{forbidden}: {chain}");
    }
    assert!(chain.contains("edge=original"));
    if cuda {
        let upload = chain.find("hwupload_cuda").unwrap();
        let download = chain.find("hwdownload").unwrap();
        assert!(aspect_before < upload && upload < resize);
        assert!(resize < download && download < aspect_after);
    } else {
        assert!(!chain.contains("hwupload"));
        assert!(!chain.contains("hwdownload"));
    }
}

#[test]
fn every_enabled_filter_validates_bounds_without_affecting_disabled_settings() {
    for frames in [0, 1, 31, 255] {
        let mut repair = RepairSettings { deflicker_frames: frames, ..Default::default() };
        assert!(repair.validate().is_ok());
        repair.deflicker = true;
        assert!(repair.validate().unwrap_err().contains("Deflicker"));
    }
    for strength in [0, 7, 255] {
        let repair = RepairSettings { denoise: true, denoise_strength: strength, ..Default::default() };
        assert!(repair.validate().unwrap_err().contains("Denoise"));
    }
    for range in [0, 1, 15, 17, 65, 255] {
        let repair = RepairSettings { deshake: true, deshake_range: range, ..Default::default() };
        assert!(repair.validate().unwrap_err().contains("Deshake"));
    }
    for range in [16, 32, 48, 64] {
        let repair = RepairSettings { deshake: true, deshake_range: range, ..Default::default() };
        assert!(repair.validate().is_ok());
        let removed = u16::from(range) * 2;
        for resolution in OutputResolution::ALL {
            for cuda in [false, true] {
                let chain = filter_chain(&repair, resolution, cuda).unwrap();
                let expected = format!(
                    "deshake=rx={range}:ry={range}:edge=original,crop=w=iw-{removed}:h=ih-{removed}:x={range}:y={range}:keep_aspect=1:exact=1"
                );
                assert!(chain.contains(&expected), "{chain}");
                assert_single_deshake_resize(&chain, cuda);
            }
        }
    }
}

fn all() -> RepairSettings {
    RepairSettings { deflicker: true, denoise: true, deshake: true, ..Default::default() }
}

#[test]
fn every_combination_has_one_ordered_software_prefix_before_resize_and_cuda_upload() {
    for mask in 0..8 {
        let repair = RepairSettings {
            deflicker: mask & 1 != 0,
            denoise: mask & 2 != 0, deshake: mask & 4 != 0,
            ..Default::default()
        };
        for resolution in OutputResolution::ALL {
            for cuda in [false, true] {
                let chain = filter_chain(&repair, resolution, cuda).unwrap();
                assert!(!chain.contains("deblock"), "No remaining combination may enable Deblock");
                let mut previous = None;
                for name in repair.enabled_names() {
                    let index = chain.find(&format!("{name}=")).unwrap();
                    if let Some(previous) = previous { assert!(index > previous); }
                    previous = Some(index);
                }
                if mask != 0 { assert!(chain.starts_with("format=yuv420p,")); }
                if repair.deshake {
                    assert_single_deshake_resize(&chain, cuda);
                } else {
                    assert!(!chain.contains("crop="));
                    assert!(!chain.contains(ASPECT_SYNC_FILTER));
                    let resize = if cuda {
                        crate::conversion::cuda_resolution_filter(resolution)
                    } else {
                        crate::conversion::resolution_filter(resolution)
                    };
                    assert!(chain.ends_with(&resize));
                }
                if let (Some(repair_end), Some(upload)) = (previous, chain.find("hwupload_cuda")) {
                    assert!(repair_end < upload);
                }
            }
        }
    }
}

#[test]
fn deshake_final_targets_use_precrop_dimensions_and_even_rounding_without_padding() {
    for removed in [32, 64, 96, 128] {
        for cuda in [false, true] {
            for resolution in OutputResolution::ALL {
                let chain = deshake_resize_filter(resolution, cuda, removed);
                assert!(chain.contains(&format!("iw+{removed}")));
                assert!(chain.contains(&format!("ih+{removed}")));
                assert!(chain.contains("trunc("));
                assert!(!chain.contains("pad="));
                assert!(!chain.contains("force_original_aspect_ratio"));
                assert_eq!(chain.matches("scale=").count() + chain.matches("scale_cuda=").count(), 1);
                match resolution {
                    OutputResolution::NoChange => {
                        assert!(!chain.contains("min(1,min("));
                    }
                    OutputResolution::P720 => {
                        assert!(chain.contains(&format!("1280/max(iw+{removed},ih+{removed})")));
                        assert!(chain.contains(&format!("720/min(iw+{removed},ih+{removed})")));
                        assert!(chain.contains("min(1,min("));
                    }
                    OutputResolution::P1080 => {
                        assert!(chain.contains(&format!("1920/max(iw+{removed},ih+{removed})")));
                        assert!(chain.contains(&format!("1080/min(iw+{removed},ih+{removed})")));
                        assert!(chain.contains("min(1,min("));
                    }
                    OutputResolution::P1440 => {
                        assert!(chain.contains(&format!("2560/max(iw+{removed},ih+{removed})")));
                        assert!(chain.contains(&format!("1440/min(iw+{removed},ih+{removed})")));
                        assert!(chain.contains("min(1,min("));
                    }
                    OutputResolution::P2160 => {
                        assert!(chain.contains(&format!("3840/max(iw+{removed},ih+{removed})")));
                        assert!(chain.contains(&format!("2160/min(iw+{removed},ih+{removed})")));
                        assert!(chain.contains("min(1,min("));
                    }
                    OutputResolution::Custom { width, height } => {
                        assert!(chain.contains(&format!("{width}/(iw+{removed})")));
                        assert!(chain.contains(&format!("{height}/(ih+{removed})")));
                        assert!(chain.contains("min(1,min("));
                    }
                }
            }
        }
    }
}

#[test]
fn exact_options_are_bounded_and_failure_context_never_claims_a_missing_filter_was_removed() {
    let repair = all();
    let chain = filter_chain(&repair, OutputResolution::NoChange, false).unwrap();
    assert!(chain.contains("deflicker=size=10:mode=am"));
    assert!(!chain.contains("deblock"), "The retired filter must not reach FFmpeg");
    assert!(chain.contains("hqdn3d=2.000:1.500:3.000:2.250"));
    assert!(chain.contains("deshake=rx=16:ry=16:edge=original"));
    assert!(chain.contains("crop=w=iw-32:h=ih-32:x=16:y=16:keep_aspect=1:exact=1"));
    assert_single_deshake_resize(&chain, false);
    let error = repair.describe_failure("No such filter: hqdn3d");
    assert!(error.contains("deflicker, hqdn3d, deshake"));
    assert!(error.contains("No such filter: hqdn3d"));
    assert_eq!(RepairSettings::default().describe_failure("encoder failure"), "encoder failure");
}

#[test]
fn repair_settings_are_copied_with_conversion_snapshots() {
    let mut settings = crate::settings::ConversionSettings::default();
    settings.repair = all();
    let snapshot = settings.clone();
    settings.repair = RepairSettings::default();
    assert_eq!(snapshot.repair, all());
    assert_ne!(snapshot.repair, settings.repair);
}

#[test]
fn every_codec_and_backend_keeps_enabled_repair_audio_and_safe_output_contracts() {
    use crate::conversion::ConversionPlan;
    use crate::conversion_profiles::{cpu_encoder, gpu_encoder};
    use crate::gpu::GpuBrand;
    use crate::settings::{ConversionSettings, OutputFormat};
    let root = std::env::temp_dir();
    let input = root.join("repair-contract.mov");
    let output = root.join("repair-contract-Converted.mp4");
    let temporary = root.join(".converter-repair-contract.mp4");
    for format in OutputFormat::ALL {
        for resolution in OutputResolution::ALL {
            let mut settings = ConversionSettings::default();
            settings.output_format = format;
            settings.resolution = resolution;
            settings.repair = all();
            let plan = ConversionPlan { input: input.clone(), output: output.clone(), settings };
            for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
                let args = crate::encoding::conversion_arguments(&plan, &temporary, backend).unwrap();
                let filter = args.windows(2).find(|pair| pair[0] == "-vf").unwrap();
                let cuda = backend == Some(GpuBrand::Nvidia);
                let chain = filter_chain(&all(), resolution, cuda).unwrap();
                assert_eq!(filter[1], chain.as_str());
                assert_single_deshake_resize(&chain, cuda);
                assert_eq!(args.iter().filter(|arg| *arg == "-vf").count(), 1);
                let encoder = backend.map(|brand| gpu_encoder(format, brand)).unwrap_or_else(|| cpu_encoder(format));
                assert!(args.windows(2).any(|pair| pair[0] == "-c:v" && pair[1] == encoder));
                assert!(args.iter().any(|arg| arg == "libopus"));
                assert!(args.iter().any(|arg| arg == "+faststart"));
                assert_eq!(args.last().unwrap(), temporary.as_os_str());
            }
        }
    }
}

#[cfg(windows)]
#[path = "repair_media_tests.rs"]
mod media;