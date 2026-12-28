use std::ffi::OsString;
use std::time::Duration;

use crate::ffmpeg::VerifiedFfmpeg;
use crate::gpu::{adapter_inventory, probe_with_arguments, GpuBrand, GpuReport};
use crate::process::run_bounded;
use crate::settings::{conversion_controls::LinkedControls, OutputFormat};

/// Native preset positions, slowest first. No cross-encoder performance equivalence.
pub fn speed_presets(backend: Option<GpuBrand>) -> &'static [&'static str] {
    match backend {
        None => &["veryslow", "slower", "slow", "medium", "fast"],
        Some(GpuBrand::Nvidia) => &["p7", "p6", "p5", "p4", "p3", "p2", "p1"],
        Some(GpuBrand::Amd) => &["quality", "balanced", "speed"],
        Some(GpuBrand::Intel) => &[
            "veryslow", "slower", "slow", "medium", "fast", "faster", "veryfast",
        ],
    }
}

pub fn quality_parameter(backend: Option<GpuBrand>) -> &'static str {
    match backend {
        None => "CRF",
        Some(GpuBrand::Nvidia) => "QP",
        Some(GpuBrand::Amd) => "CQP",
        Some(GpuBrand::Intel) => "Global quality",
    }
}

fn brand_index(brand: GpuBrand) -> usize {
    match brand {
        GpuBrand::Nvidia => 0,
        GpuBrand::Amd => 1,
        GpuBrand::Intel => 2,
    }
}

pub fn speed_presets_for(format: OutputFormat, backend: Option<GpuBrand>) -> &'static [&'static str] {
    if format == OutputFormat::Av1 && backend.is_none() {
        &["0", "2", "4", "6", "8"]
    } else {
        speed_presets(backend)
    }
}

pub fn cpu_encoder(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::H264 => "libx264",
        OutputFormat::Hevc => "libx265",
        OutputFormat::Av1 => "libaom-av1",
    }
}

pub fn gpu_encoder(format: OutputFormat, brand: GpuBrand) -> &'static str {
    match (format, brand) {
        (OutputFormat::H264, GpuBrand::Nvidia) => "h264_nvenc",
        (OutputFormat::H264, GpuBrand::Amd) => "h264_amf",
        (OutputFormat::H264, GpuBrand::Intel) => "h264_qsv",
        (OutputFormat::Hevc, GpuBrand::Nvidia) => "hevc_nvenc",
        (OutputFormat::Hevc, GpuBrand::Amd) => "hevc_amf",
        (OutputFormat::Hevc, GpuBrand::Intel) => "hevc_qsv",
        (OutputFormat::Av1, GpuBrand::Nvidia) => "av1_nvenc",
        (OutputFormat::Av1, GpuBrand::Amd) => "av1_amf",
        (OutputFormat::Av1, GpuBrand::Intel) => "av1_qsv",
    }
}

pub fn cpu_video_options(format: OutputFormat, controls: &LinkedControls) -> Vec<OsString> {
    cpu_video_options_with_color(format, controls, crate::settings::ColorSettings::default())
}

pub fn cpu_video_options_with_color(
    format: OutputFormat,
    controls: &LinkedControls,
    color: crate::settings::ColorSettings,
) -> Vec<OsString> {
    let controls = controls.effective_for_format(format);
    let quality = controls.quality_crf().to_string();
    let presets = speed_presets_for(format, None);
    let preset = presets[controls.speed_index(presets.len() as u8) as usize];
    let mut arguments: Vec<OsString> = ["-c:v", cpu_encoder(format)]
        .into_iter().map(OsString::from).collect();
    if format == OutputFormat::Av1 {
        arguments.extend(
            ["-cpu-used", preset, "-crf", quality.as_str(), "-b:v", "0", "-row-mt", "1"]
                .into_iter().map(OsString::from),
        );
    } else {
        arguments.extend(
            ["-preset", preset, "-crf", quality.as_str()].into_iter().map(OsString::from),
        );
    }
    if format == OutputFormat::H264 {
        arguments.extend(["-profile:v", color.h264_profile()].into_iter().map(OsString::from));
    }
    arguments
}

pub fn custom_encoder_video_options(
    encoder: &str,
    controls: &LinkedControls,
) -> Result<Vec<OsString>, String> {
    if !crate::settings::is_valid_encoder_name(encoder) {
        return Err(format!("Unsupported FFmpeg encoder name: {encoder}"));
    }
    let quality = controls.quality_crf().to_string();
    let mut arguments: Vec<OsString> = ["-c:v", encoder].into_iter().map(OsString::from).collect();
    let lower = encoder.to_ascii_lowercase();
    if lower == "libsvtav1" {
        let presets = ["2", "4", "6", "8", "10"];
        let preset = presets[controls.speed_index(presets.len() as u8) as usize];
        arguments.extend(["-preset", preset, "-crf", quality.as_str()].into_iter().map(OsString::from));
    } else if lower == "libvpx-vp9" {
        arguments.extend(["-crf", quality.as_str(), "-b:v", "0", "-row-mt", "1"].into_iter().map(OsString::from));
    } else if lower == "libvvenc" {
        arguments.extend(["-qp", quality.as_str()].into_iter().map(OsString::from));
    } else if lower == "libx264rgb" {
        let presets = speed_presets(None);
        let preset = presets[controls.speed_index(presets.len() as u8) as usize];
        arguments.extend(["-preset", preset, "-crf", quality.as_str()].into_iter().map(OsString::from));
    } else if lower.contains("av2") {
        arguments.extend(["-crf", quality.as_str(), "-b:v", "0"].into_iter().map(OsString::from));
    }
    Ok(arguments)
}

fn codec_gpu_options(format: OutputFormat, brand: GpuBrand) -> Option<&'static [&'static str]> {
    match (format, brand) {
        (OutputFormat::H264, _) => brand.conversion_options(),
        (_, GpuBrand::Nvidia) => Some(&[
            "-preset", "p7", "-rc", "constqp", "-qp", "28", "-fps_mode", "passthrough",
        ]),
        (_, GpuBrand::Amd) => Some(&[
            "-quality", "quality", "-rc", "cqp", "-qp_i", "28", "-qp_p", "28",
        ]),
        (_, GpuBrand::Intel) => Some(&[
            "-preset", "veryslow", "-global_quality", "28",
        ]),
    }
}

/// Validation keys contain actual integer encoder choices, not manual history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConversionProfileKey {
    format: OutputFormat,
    quality: u8,
    speeds: [u8; 3],
}

impl ConversionProfileKey {
    pub fn from_controls(controls: &LinkedControls) -> Self {
        Self {
            format: controls.output_format(),
            quality: controls.quality_crf(),
            speeds: GpuBrand::ALL.map(|brand| {
                controls.speed_index(speed_presets(Some(brand)).len() as u8)
            }),
        }
    }

    pub fn quality(self) -> u8 {
        self.quality
    }

    pub fn preset(self, brand: GpuBrand) -> &'static str {
        speed_presets(Some(brand))[self.speeds[brand_index(brand)] as usize]
    }

    pub fn options(self, brand: GpuBrand) -> Result<Vec<OsString>, String> {
        self.options_for(OutputFormat::H264, brand)
    }

    pub fn options_for(
        self, format: OutputFormat, brand: GpuBrand,
    ) -> Result<Vec<OsString>, String> {
        if self.format != format {
            let defaults = LinkedControls::for_scenario(format, Some(brand));
            return Self::from_controls(&defaults).options_for(format, brand);
        }
        let baseline = codec_gpu_options(format, brand)
            .ok_or_else(|| "Selected GPU conversion profile is not settled".to_owned())?;
        if baseline.len() % 2 != 0 {
            return Err("GPU conversion profile contains an incomplete option pair".to_owned());
        }
        let quality = self.quality.to_string();
        let mut arguments = Vec::with_capacity(baseline.len());
        let mut replaced_quality = false;
        let mut replaced_speed = false;
        for pair in baseline.chunks_exact(2) {
            let value = match (brand, pair[0]) {
                (GpuBrand::Nvidia, "-preset") | (GpuBrand::Intel, "-preset")
                | (GpuBrand::Amd, "-quality") => {
                    replaced_speed = true;
                    self.preset(brand)
                }
                (GpuBrand::Nvidia, "-qp") | (GpuBrand::Intel, "-global_quality")
                | (GpuBrand::Amd, "-qp_i") | (GpuBrand::Amd, "-qp_p")
                | (GpuBrand::Amd, "-qp_b") => {
                    replaced_quality = true;
                    quality.as_str()
                }
                _ => pair[1],
            };
            arguments.push(OsString::from(pair[0]));
            arguments.push(OsString::from(value));
        }
        if !replaced_quality || !replaced_speed {
            return Err("GPU profile has no expected quality or speed option".to_owned());
        }
        if format == OutputFormat::H264 {
            arguments.extend(["-profile:v", "high"].into_iter().map(OsString::from));
        }
        Ok(arguments)
    }

    pub fn probe_arguments(self, brand: GpuBrand) -> Result<Vec<OsString>, String> {
        self.probe_arguments_for(OutputFormat::H264, brand)
    }

    pub fn probe_arguments_for(
        self, format: OutputFormat, brand: GpuBrand,
    ) -> Result<Vec<OsString>, String> {
        self.probe_arguments_for_color(format, brand, crate::settings::ColorSettings::default())
    }

    pub fn probe_arguments_for_color(
        self,
        format: OutputFormat,
        brand: GpuBrand,
        color: crate::settings::ColorSettings,
    ) -> Result<Vec<OsString>, String> {
        let mut arguments: Vec<OsString> = [
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
            "-progress", "pipe:1", "-f", "lavfi", "-i",
            "color=c=black:s=1920x1080:r=30:d=0.1", "-frames:v", "3",
            "-an", "-c:v", gpu_encoder(format, brand),
        ].into_iter().map(OsString::from).collect();
        let mut options = self.options_for(format, brand)?;
        if format == OutputFormat::H264 && !color.uses_default_8bit_420() {
            if let Some(pos) = options.windows(2).position(|pair| pair == ["-profile:v", "high"]) {
                options.drain(pos..pos + 2);
            }
        }
        arguments.extend(options);
        if brand == GpuBrand::Nvidia && color.uses_default_8bit_420() {
            arguments.extend([
                OsString::from("-vf"),
                OsString::from(crate::conversion::cuda_resolution_filter(
                    crate::settings::OutputResolution::P720,
                )),
            ]);
        }
        let pix_fmt = color.gpu_pix_fmt(brand);
        arguments.extend(["-pix_fmt", pix_fmt].into_iter().map(OsString::from));
        arguments.extend(color.hdr_arguments().iter().copied().map(OsString::from));
        arguments.extend(["-f", "null", "-"].into_iter().map(OsString::from));
        Ok(arguments)
    }
}

pub fn probe_profile(
    executable: &VerifiedFfmpeg,
    profile: ConversionProfileKey,
) -> Result<GpuReport, String> {
    probe_profile_for(executable, OutputFormat::H264, profile)
}

pub fn probe_codec(
    executable: &VerifiedFfmpeg,
    format: OutputFormat,
) -> Result<GpuReport, String> {
    probe_codec_with_color(executable, format, crate::settings::ColorSettings::default())
}

pub fn probe_codec_with_color(
    executable: &VerifiedFfmpeg,
    format: OutputFormat,
    color: crate::settings::ColorSettings,
) -> Result<GpuReport, String> {
    probe_profile_for_color(
        executable,
        format,
        ConversionProfileKey::from_controls(&LinkedControls::default()),
        color,
    )
}

pub fn probe_profile_for(
    executable: &VerifiedFfmpeg,
    format: OutputFormat,
    profile: ConversionProfileKey,
) -> Result<GpuReport, String> {
    probe_profile_for_color(
        executable,
        format,
        profile,
        crate::settings::ColorSettings::default(),
    )
}

pub fn probe_profile_for_color(
    executable: &VerifiedFfmpeg,
    format: OutputFormat,
    profile: ConversionProfileKey,
    color: crate::settings::ColorSettings,
) -> Result<GpuReport, String> {
    let nvidia = profile.probe_arguments_for_color(format, GpuBrand::Nvidia, color)?;
    let amd = profile.probe_arguments_for_color(format, GpuBrand::Amd, color)?;
    let intel = profile.probe_arguments_for_color(format, GpuBrand::Intel, color)?;
    probe_with_arguments(
        executable,
        adapter_inventory(),
        |command| run_bounded(command, Duration::from_secs(30))
            .map_err(|error| format!("FFmpeg GPU probe (30-second limit): {error}")),
        |brand| match brand {
            GpuBrand::Nvidia => nvidia.clone(),
            GpuBrand::Amd => amd.clone(),
            GpuBrand::Intel => intel.clone(),
        },
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn high_profile_is_identical_in_h264_gpu_probe_and_conversion_options() {
        for format in OutputFormat::ALL {
            for brand in GpuBrand::ALL {
                let controls = LinkedControls::for_scenario(format, Some(brand));
                let key = ConversionProfileKey::from_controls(&controls);
                let options = key.options_for(format, brand).unwrap();
                let probe = key.probe_arguments_for(format, brand).unwrap();
                for arguments in [&options, &probe] {
                    assert_eq!(
                        arguments.iter().filter(|arg| *arg == "-profile:v").count(),
                        usize::from(format == OutputFormat::H264),
                    );
                    if format == OutputFormat::H264 {
                        assert!(arguments.windows(2).any(|pair| pair == ["-profile:v", "high"]));
                    }
                    assert!(!arguments.iter().any(|arg| arg == "-level:v" || arg == "-level"));
                }
                assert!(probe.windows(options.len()).any(|part| part == options.as_slice()));
            }
        }
    }

    #[test]
    fn color_aware_gpu_probe_matches_bit_depth_chroma_and_hdr_settings() {
        use crate::settings::{BitDepth, ChromaSubsampling, ColorSettings, HdrMode};
        let key = ConversionProfileKey::from_controls(&LinkedControls::default());
        let hevc_422 = ColorSettings {
            chroma: ChromaSubsampling::Yuv422,
            bit_depth: BitDepth::Bit10,
            hdr: HdrMode::Preserve,
        };
        let nv = key
            .probe_arguments_for_color(OutputFormat::Hevc, GpuBrand::Nvidia, hevc_422)
            .unwrap();
        assert!(nv.windows(2).any(|p| p == ["-pix_fmt", "p210le"]));
        assert!(!nv.iter().any(|a| a.to_string_lossy().contains("scale_cuda")));

        let hdr10 = ColorSettings {
            chroma: ChromaSubsampling::Yuv420,
            bit_depth: BitDepth::Bit10,
            hdr: HdrMode::Hdr10,
        };
        let nv_hdr = key
            .probe_arguments_for_color(OutputFormat::Hevc, GpuBrand::Nvidia, hdr10)
            .unwrap();
        assert!(nv_hdr.windows(2).any(|p| p == ["-pix_fmt", "p010le"]));
        assert!(nv_hdr.windows(2).any(|p| p == ["-color_primaries", "bt2020"]));
        assert!(nv_hdr.windows(2).any(|p| p == ["-color_trc", "smpte2084"]));

        let h264_444 = ColorSettings {
            chroma: ChromaSubsampling::Yuv444,
            bit_depth: BitDepth::Bit8,
            hdr: HdrMode::Sdr,
        };
        let nv_h264 = key
            .probe_arguments_for_color(OutputFormat::H264, GpuBrand::Nvidia, h264_444)
            .unwrap();
        assert!(nv_h264.windows(2).any(|p| p == ["-pix_fmt", "yuv444p"]));
        assert!(!nv_h264.windows(2).any(|p| p == ["-profile:v", "high"]));
    }
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn native_speed_step_counts_and_directions_are_explicit() {
        assert_eq!(speed_presets(None), ["veryslow", "slower", "slow", "medium", "fast"]);
        assert_eq!(speed_presets(Some(GpuBrand::Nvidia)), ["p7", "p6", "p5", "p4", "p3", "p2", "p1"]);
        assert_eq!(speed_presets(Some(GpuBrand::Amd)), ["quality", "balanced", "speed"]);
        assert_eq!(speed_presets(Some(GpuBrand::Intel)).len(), 7);
        assert_eq!(speed_presets(Some(GpuBrand::Intel)).first(), Some(&"veryslow"));
        assert_eq!(speed_presets(Some(GpuBrand::Intel)).last(), Some(&"veryfast"));
    }

    #[test]
    fn every_quality_and_speed_position_reaches_the_native_profile_without_duplicates() {
        for brand in GpuBrand::ALL {
            for quality in 20..=30 {
                let mut controls = LinkedControls::default();
                controls.set_quality_crf(quality);
                let key = ConversionProfileKey::from_controls(&controls);
                let options = key.options(brand).unwrap();
                let option = match brand {
                    GpuBrand::Nvidia => "-qp",
                    GpuBrand::Amd => "-qp_i",
                    GpuBrand::Intel => "-global_quality",
                };
                let value = quality.to_string();
                assert!(options.windows(2).any(|pair| {
                    pair[0] == option && pair[1] == OsStr::new(&value)
                }));
                assert_eq!(options.iter().filter(|arg| *arg == option).count(), 1);
                assert!(!options.iter().any(|arg| arg == "-crf"));
            }
            let presets = speed_presets(Some(brand));
            for (index, preset) in presets.iter().enumerate() {
                let mut controls = LinkedControls::default();
                controls.set_speed_index(index as u8, presets.len() as u8);
                let key = ConversionProfileKey::from_controls(&controls);
                assert_eq!(key.preset(brand), *preset);
                let options = key.options(brand).unwrap();
                let option = if brand == GpuBrand::Amd { "-quality" } else { "-preset" };
                assert!(options.windows(2).any(|pair| {
                    pair[0] == option && pair[1] == OsStr::new(*preset)
                }));
                assert_eq!(options.iter().filter(|arg| *arg == option).count(), 1);
            }
        }
    }

    #[test]
    fn probes_use_the_identical_options_and_full_hd_generated_frames() {
        let profile = ConversionProfileKey::from_controls(&LinkedControls::default());
        for format in [OutputFormat::H264, OutputFormat::Hevc, OutputFormat::Av1] {
            let arguments = profile.probe_arguments_for(format, GpuBrand::Nvidia).unwrap();
            assert!(arguments.windows(2).any(|pair| pair == ["-fps_mode", "passthrough"]));
            assert!(!arguments.iter().any(|argument| argument == "-vsync"));
        }
        for brand in GpuBrand::ALL {
            let arguments = profile.probe_arguments(brand).unwrap();
            let options = profile.options(brand).unwrap();
            assert!(arguments.windows(options.len()).any(|part| part == options.as_slice()));
            assert!(arguments.contains(&OsString::from("color=c=black:s=1920x1080:r=30:d=0.1")));
            assert!(!arguments.iter().any(|arg| arg == "gdigrab" || arg == "dshow"));
            let filter = arguments.windows(2).find(|pair| pair[0] == "-vf");
            if brand == GpuBrand::Nvidia {
                let expected = crate::conversion::cuda_resolution_filter(
                    crate::settings::OutputResolution::P720,
                );
                let pair = filter.expect("NVIDIA probe must exercise CUDA resizing");
                assert_eq!(pair[1], OsStr::new(&expected));
            } else {
                assert!(filter.is_none());
                assert!(!arguments.iter().any(|arg| {
                    arg.to_string_lossy().contains("hwupload_cuda")
                }));
            }
        }
    }

    #[test]
    fn repeated_relative_size_request_keeps_identical_encoder_options() {
        let mut controls = LinkedControls::default();
        let before = ConversionProfileKey::from_controls(&controls);
        controls.set_size_level(controls.size_level());
        assert_eq!(ConversionProfileKey::from_controls(&controls), before);
    }
    #[test]
    fn every_format_uses_its_own_gpu_encoder_name() {
        assert_eq!(
            OutputFormat::ALL.map(|format| GpuBrand::ALL.map(|brand| gpu_encoder(format, brand))),
            [
                ["h264_nvenc", "h264_amf", "h264_qsv"],
                ["hevc_nvenc", "hevc_amf", "hevc_qsv"],
                ["av1_nvenc", "av1_amf", "av1_qsv"],
            ],
        );
    }

    #[test]
    fn all_codec_profiles_preserve_selected_quality_without_h264_only_flags() {
        for format in OutputFormat::ALL {
            for brand in GpuBrand::ALL {
                let range = crate::settings::conversion_controls::quality_range(format);
                for quality in range.minimum..=range.maximum {
                    let mut controls = LinkedControls::for_scenario(format, Some(brand));
                    controls.set_quality_crf(quality);
                    let key = ConversionProfileKey::from_controls(&controls);
                    let options = key.options_for(format, brand).unwrap();
                    let arguments = key.probe_arguments_for(format, brand).unwrap();
                    assert!(arguments.windows(2).any(|pair| {
                        pair[0] == "-c:v" && pair[1] == gpu_encoder(format, brand)
                    }));
                    assert!(arguments.windows(options.len()).any(|part| part == options.as_slice()));
                    let quality_option = match brand {
                        GpuBrand::Nvidia => "-qp",
                        GpuBrand::Amd => "-qp_i",
                        GpuBrand::Intel => "-global_quality",
                    };
                    let expected = quality.to_string();
                    assert!(options.windows(2).any(|pair| {
                        pair[0] == quality_option && pair[1] == OsStr::new(&expected)
                    }));
                    if format != OutputFormat::H264 {
                        assert!(!options.iter().any(|arg| {
                            arg == "-coder:v" || arg == "-b_adapt" || arg == "-strict_gop"
                                || arg == "-bluray-compat"
                        }));
                    }
                    if brand == GpuBrand::Nvidia {
                        assert!(arguments.iter().any(|arg| {
                            arg.to_string_lossy().contains("scale_cuda=")
                        }));
                    }
                }
            }
        }
    }

    #[test]
    fn cpu_codecs_use_native_controls_and_av1_constant_quality_not_target_bitrate() {
        for format in OutputFormat::ALL {
            for index in 0..5 {
                let mut controls = LinkedControls::for_scenario(format, None);
                let quality = crate::settings::conversion_controls::quality_range(format).maximum;
                controls.set_quality_crf(quality);
                let quality = quality.to_string();
                controls.set_speed_index(index, 5);
                let args = cpu_video_options(format, &controls);
                assert!(args.windows(2).any(|pair| {
                    pair[0] == "-c:v" && pair[1] == cpu_encoder(format)
                }));
                assert!(args.windows(2).any(|pair| pair[0] == "-crf" && pair[1] == OsStr::new(&quality)));
                let presets = speed_presets_for(format, None);
                let option = if format == OutputFormat::Av1 { "-cpu-used" } else { "-preset" };
                assert!(args.windows(2).any(|pair| {
                    pair[0] == option && pair[1] == presets[index as usize]
                }));
                if format == OutputFormat::Av1 {
                    assert!(args.windows(2).any(|pair| pair == ["-b:v", "0"]));
                    assert!(args.windows(2).any(|pair| pair == ["-row-mt", "1"]));
                    assert!(!args.iter().any(|arg| arg == "-preset"));
                }
            }
        }
        assert_eq!(cpu_encoder(OutputFormat::H264), "libx264");
        assert_eq!(cpu_encoder(OutputFormat::Hevc), "libx265");
        assert_eq!(cpu_encoder(OutputFormat::Av1), "libaom-av1");
    }
}