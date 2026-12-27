use std::path::PathBuf;

#[path = "conversion_controls.rs"]
pub mod conversion_controls;

pub const CUSTOM_RESOLUTION_MIN: u32 = 64;
pub const CUSTOM_RESOLUTION_MAX: u32 = 7680;
pub const DEFAULT_CUSTOM_WIDTH: u32 = 1280;
pub const DEFAULT_CUSTOM_HEIGHT: u32 = 720;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputResolution {
    #[default]
    NoChange,
    P720,
    P1080,
    Custom {
        width: u32,
        height: u32,
    },
}

impl OutputResolution {
    pub const ALL: [Self; 4] = [
        Self::NoChange,
        Self::P720,
        Self::P1080,
        Self::Custom {
            width: DEFAULT_CUSTOM_WIDTH,
            height: DEFAULT_CUSTOM_HEIGHT,
        },
    ];

    pub fn custom(width: u32, height: u32) -> Self {
        Self::Custom {
            width: width.clamp(CUSTOM_RESOLUTION_MIN, CUSTOM_RESOLUTION_MAX),
            height: height.clamp(CUSTOM_RESOLUTION_MIN, CUSTOM_RESOLUTION_MAX),
        }
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::Custom { .. })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NoChange => "No change",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::Custom { .. } => "Custom",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputFormat {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl OutputFormat {
    pub const ALL: [Self; 3] = [Self::H264, Self::Hevc, Self::Av1];

    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::H264 => "MP4 · Broadest playback compatibility (libx264 / NVENC / AMF / QSV)",
            Self::Hevc => "MP4 (hvc1) · Better compression at matching quality (libx265 / GPU)",
            Self::Av1 => "MP4 · Smallest files for modern players (libaom-av1 / GPU)",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::H264 => 0,
            Self::Hevc => 1,
            Self::Av1 => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ChromaSubsampling {
    #[default]
    Yuv420,
    Yuv422,
    Yuv444,
}

impl ChromaSubsampling {
    pub const ALL: [Self; 3] = [Self::Yuv420, Self::Yuv422, Self::Yuv444];

    pub fn label(self) -> &'static str {
        match self {
            Self::Yuv420 => "4:2:0 (Standard)",
            Self::Yuv422 => "4:2:2",
            Self::Yuv444 => "4:4:4 (Full chroma)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Yuv420 => "4:2:0",
            Self::Yuv422 => "4:2:2",
            Self::Yuv444 => "4:4:4",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BitDepth {
    #[default]
    Bit8,
    Bit10,
}

impl BitDepth {
    pub const ALL: [Self; 2] = [Self::Bit8, Self::Bit10];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bit8 => "8-bit",
            Self::Bit10 => "10-bit",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HdrMode {
    #[default]
    Sdr,
    Preserve,
    Hdr10,
    Hlg,
}

impl HdrMode {
    pub const ALL: [Self; 4] = [Self::Sdr, Self::Preserve, Self::Hdr10, Self::Hlg];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sdr => "SDR (Standard)",
            Self::Preserve => "Preserve source color / HDR",
            Self::Hdr10 => "HDR10 (PQ · BT.2020)",
            Self::Hlg => "HLG (BT.2020)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Sdr => "SDR",
            Self::Preserve => "Source HDR",
            Self::Hdr10 => "HDR10",
            Self::Hlg => "HLG",
        }
    }

    pub fn preset_tag(self) -> &'static str {
        match self {
            Self::Sdr => "SDR",
            Self::Preserve => "SRC",
            Self::Hdr10 => "HDR10",
            Self::Hlg => "HLG",
        }
    }

    pub fn requires_10bit(self) -> bool {
        matches!(self, Self::Hdr10 | Self::Hlg)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColorSettings {
    pub chroma: ChromaSubsampling,
    pub bit_depth: BitDepth,
    pub hdr: HdrMode,
}

impl ColorSettings {
    pub fn effective_bit_depth(self) -> BitDepth {
        if self.hdr.requires_10bit() {
            BitDepth::Bit10
        } else {
            self.bit_depth
        }
    }

    pub fn uses_default_8bit_420(self) -> bool {
        self.chroma == ChromaSubsampling::Yuv420 && self.effective_bit_depth() == BitDepth::Bit8
    }

    pub fn is_default(self) -> bool {
        self == Self::default()
    }

    pub fn cpu_pix_fmt(self) -> &'static str {
        match (self.chroma, self.effective_bit_depth()) {
            (ChromaSubsampling::Yuv420, BitDepth::Bit8) => "yuv420p",
            (ChromaSubsampling::Yuv420, BitDepth::Bit10) => "yuv420p10le",
            (ChromaSubsampling::Yuv422, BitDepth::Bit8) => "yuv422p",
            (ChromaSubsampling::Yuv422, BitDepth::Bit10) => "yuv422p10le",
            (ChromaSubsampling::Yuv444, BitDepth::Bit8) => "yuv444p",
            (ChromaSubsampling::Yuv444, BitDepth::Bit10) => "yuv444p10le",
        }
    }

    pub fn gpu_pix_fmt(self, brand: crate::gpu::GpuBrand) -> &'static str {
        match (self.chroma, self.effective_bit_depth(), brand) {
            (ChromaSubsampling::Yuv420, BitDepth::Bit8, _) => "nv12",
            (ChromaSubsampling::Yuv420, BitDepth::Bit10, _) => "p010le",
            (ChromaSubsampling::Yuv444, BitDepth::Bit8, crate::gpu::GpuBrand::Nvidia) => "yuv444p",
            (ChromaSubsampling::Yuv444, BitDepth::Bit10, crate::gpu::GpuBrand::Nvidia) => "yuv444p16le",
            _ => self.cpu_pix_fmt(),
        }
    }

    pub fn h264_profile(self) -> &'static str {
        match (self.chroma, self.effective_bit_depth()) {
            (ChromaSubsampling::Yuv420, BitDepth::Bit8) => "high",
            (ChromaSubsampling::Yuv420, BitDepth::Bit10) => "high10",
            (ChromaSubsampling::Yuv422, _) => "high422",
            (ChromaSubsampling::Yuv444, _) => "high444",
        }
    }

    pub fn hdr_arguments(self) -> &'static [&'static str] {
        match self.hdr {
            HdrMode::Sdr | HdrMode::Preserve => &[],
            HdrMode::Hdr10 => &[
                "-color_primaries", "bt2020",
                "-color_trc", "smpte2084",
                "-colorspace", "bt2020nc",
            ],
            HdrMode::Hlg => &[
                "-color_primaries", "bt2020",
                "-color_trc", "arib-std-b67",
                "-colorspace", "bt2020nc",
            ],
        }
    }

    pub fn short_summary(self) -> Option<String> {
        if self.is_default() {
            return None;
        }
        let mut parts = Vec::new();
        if self.effective_bit_depth() == BitDepth::Bit10 {
            parts.push("10-bit");
        }
        if self.chroma != ChromaSubsampling::Yuv420 {
            parts.push(self.chroma.short_label());
        }
        if self.hdr != HdrMode::Sdr {
            parts.push(self.hdr.short_label());
        }
        Some(parts.join(" · "))
    }
}

pub fn is_valid_encoder_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PresetCodec {
    Core(OutputFormat),
    Custom(String),
}

impl PresetCodec {
    pub fn short_name(&self) -> String {
        match self {
            Self::Core(format) => format.label().to_owned(),
            Self::Custom(name) => {
                let lower = name.to_ascii_lowercase();
                if lower.contains("av2") {
                    "AV2".to_owned()
                } else {
                    match name.as_str() {
                        "libsvtav1" => "SVT-AV1".to_owned(),
                        "librav1e" => "RAV1E".to_owned(),
                        "libvpx-vp9" => "VP9".to_owned(),
                        "libvpx" => "VP8".to_owned(),
                        "libvvenc" => "VVC".to_owned(),
                        "libx264rgb" => "H.264-RGB".to_owned(),
                        "prores_ks" | "prores" | "prores_aw" => "ProRes".to_owned(),
                        "dnxhd" => "DNxHD".to_owned(),
                        "ffv1" => "FFV1".to_owned(),
                        "mpeg4" => "MPEG4".to_owned(),
                        "mpeg2video" => "MPEG2".to_owned(),
                        "libxvid" => "XVID".to_owned(),
                        "libtheora" => "THEORA".to_owned(),
                        _ if lower.contains("vvc") => "VVC".to_owned(),
                        _ => name.to_ascii_uppercase(),
                    }
                }
            }
        }
    }

    pub fn encoder_label(&self) -> &str {
        match self {
            Self::Core(format) => format.label(),
            Self::Custom(name) => name.as_str(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputPreset {
    pub name: String,
    pub codec: PresetCodec,
    pub color: ColorSettings,
}

impl OutputPreset {
    pub fn from_parts(codec: PresetCodec, color: ColorSettings) -> Self {
        let name = Self::default_name(&codec, color);
        Self { name, codec, color }
    }

    pub fn default_name(codec: &PresetCodec, color: ColorSettings) -> String {
        let bits = match color.effective_bit_depth() {
            BitDepth::Bit8 => "8BIT",
            BitDepth::Bit10 => "10BIT",
        };
        format!(
            "{}-{}-{}-{}",
            codec.short_name(),
            color.hdr.preset_tag(),
            bits,
            color.chroma.short_label(),
        )
    }

    pub fn apply_to(&self, settings: &mut ConversionSettings) {
        settings.color = self.color;
        match &self.codec {
            PresetCodec::Core(format) => {
                settings.output_format = *format;
                settings.custom_encoder = None;
            }
            PresetCodec::Custom(encoder) => {
                settings.custom_encoder = Some(encoder.clone());
            }
        }
    }

    pub fn summary(&self) -> String {
        let pix = match &self.codec {
            PresetCodec::Custom(enc) if enc.eq_ignore_ascii_case("libx264rgb") => "rgb24",
            _ => self.color.cpu_pix_fmt(),
        };
        format!("{} · {} · {}", self.codec.encoder_label(), pix, self.color.hdr.short_label())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VisibleFormats {
    enabled: [bool; 3],
    presets: Vec<OutputPreset>,
}

impl Default for VisibleFormats {
    fn default() -> Self {
        Self {
            enabled: [true, true, true],
            presets: Vec::new(),
        }
    }
}

impl VisibleFormats {
    pub fn is_enabled(&self, format: OutputFormat) -> bool {
        self.enabled[format.index()]
    }

    pub fn presets(&self) -> &[OutputPreset] {
        &self.presets
    }

    pub fn has_preset_name(&self, name: &str) -> bool {
        self.presets.iter().any(|preset| preset.name.eq_ignore_ascii_case(name))
    }

    pub fn enabled_count(&self) -> usize {
        self.enabled.into_iter().filter(|on| *on).count() + self.presets.len()
    }

    /// Toggles visibility of a core `format`. At least one format overall remains visible.
    pub fn set_enabled(&mut self, format: OutputFormat, visible: bool) -> bool {
        if !visible && self.enabled[format.index()] && self.enabled_count() <= 1 {
            return false;
        }
        self.enabled[format.index()] = visible;
        true
    }

    /// Adds a custom output preset to the front-page selector. Returns false if invalid or duplicate.
    pub fn add_preset(&mut self, preset: OutputPreset) -> bool {
        if preset.name.trim().is_empty() {
            return false;
        }
        if let PresetCodec::Custom(ref name) = preset.codec {
            if !is_valid_encoder_name(name) {
                return false;
            }
        }
        if self.has_preset_name(&preset.name) {
            return false;
        }
        self.presets.push(preset);
        true
    }

    /// Removes a custom preset by index unless it is the last visible format overall.
    pub fn remove_preset(&mut self, index: usize) -> bool {
        if index >= self.presets.len() || self.enabled_count() <= 1 {
            return false;
        }
        self.presets.remove(index);
        true
    }

    pub fn visible(&self) -> Vec<OutputFormat> {
        OutputFormat::ALL
            .into_iter()
            .filter(|format| self.is_enabled(*format))
            .collect()
    }

    pub fn first_visible(&self) -> OutputFormat {
        self.visible().into_iter().next().unwrap_or(OutputFormat::H264)
    }
}

#[derive(Clone, Debug)]
pub struct ConversionSettings {
    pub controls: conversion_controls::LinkedControls,
    pub repair: crate::repair::RepairSettings,
    pub resolution: OutputResolution,
    pub custom_width: u32,
    pub custom_height: u32,
    pub output_format: OutputFormat,
    /// Optional explicit FFmpeg video encoder enabled from the live FFmpeg encoder list
    /// (e.g. `libaom-av2`, `libsvtav1`, `libvpx-vp9`, `libvvenc`). When `None`, `output_format`
    /// selects the built-in H.264/HEVC/AV1 CPU or GPU encoder.
    pub custom_encoder: Option<String>,
    pub color: ColorSettings,
    pub use_gpu: bool,
    pub no_sound: bool,
    pub include_subfolders: bool,
    pub folder: Option<PathBuf>,
}

impl Default for ConversionSettings {
    fn default() -> Self {
        Self {
            resolution: OutputResolution::NoChange,
            custom_width: DEFAULT_CUSTOM_WIDTH,
            custom_height: DEFAULT_CUSTOM_HEIGHT,
            output_format: OutputFormat::H264,
            custom_encoder: None,
            color: ColorSettings::default(),
            controls: conversion_controls::LinkedControls::default(),
            repair: crate::repair::RepairSettings::default(),
            use_gpu: true,
            no_sound: false,
            include_subfolders: false,
            folder: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_defaults_preserve_size_and_sound() {
        let settings = ConversionSettings::default();
        assert_eq!(settings.resolution, OutputResolution::NoChange);
        assert_eq!(settings.custom_width, DEFAULT_CUSTOM_WIDTH);
        assert_eq!(settings.custom_height, DEFAULT_CUSTOM_HEIGHT);
        assert_eq!(settings.output_format, OutputFormat::H264);
        assert_eq!(settings.custom_encoder, None);
        assert_eq!(settings.color, ColorSettings::default());
        assert_eq!(OutputFormat::ALL.map(OutputFormat::label), ["H.264", "HEVC", "AV1"]);
        assert!(!settings.no_sound);
        assert!(!settings.include_subfolders);
        assert!(settings.use_gpu);
        assert!(settings.folder.is_none());
    }

    #[test]
    fn resolution_choices_include_presets_and_custom() {
        assert_eq!(
            OutputResolution::ALL.map(OutputResolution::label),
            ["No change", "720p", "1080p", "Custom"]
        );
        assert_eq!(
            OutputResolution::custom(10, 99999),
            OutputResolution::Custom {
                width: CUSTOM_RESOLUTION_MIN,
                height: CUSTOM_RESOLUTION_MAX,
            }
        );
    }

    #[test]
    fn visible_formats_keeps_at_least_one_format_enabled() {
        let mut visible = VisibleFormats::default();
        assert_eq!(visible.visible(), vec![OutputFormat::H264, OutputFormat::Hevc, OutputFormat::Av1]);
        assert!(visible.set_enabled(OutputFormat::Av1, false));
        assert!(visible.set_enabled(OutputFormat::H264, false));
        assert_eq!(visible.visible(), vec![OutputFormat::Hevc]);
        assert_eq!(visible.first_visible(), OutputFormat::Hevc);
        assert!(!visible.set_enabled(OutputFormat::Hevc, false));

        let av2_preset = OutputPreset::from_parts(
            PresetCodec::Custom("libaom-av2".to_owned()),
            ColorSettings::default(),
        );
        assert_eq!(av2_preset.name, "AV2-SDR-8BIT-4:2:0");
        assert!(visible.add_preset(av2_preset.clone()));
        assert!(!visible.add_preset(av2_preset));
        assert!(visible.set_enabled(OutputFormat::Hevc, false));
        assert!(!visible.remove_preset(0));
        assert_eq!(visible.presets().len(), 1);

        let hdr_preset = OutputPreset::from_parts(
            PresetCodec::Core(OutputFormat::Hevc),
            ColorSettings {
                chroma: ChromaSubsampling::Yuv444,
                bit_depth: BitDepth::Bit10,
                hdr: HdrMode::Hdr10,
            },
        );
        assert_eq!(hdr_preset.name, "HEVC-HDR10-10BIT-4:4:4");
    }

    #[test]
    fn color_settings_map_pixel_formats_profiles_and_hdr_flags() {
        let default = ColorSettings::default();
        assert_eq!(default.cpu_pix_fmt(), "yuv420p");
        assert_eq!(default.h264_profile(), "high");
        assert!(default.hdr_arguments().is_empty());
        assert_eq!(default.short_summary(), None);

        let hdr444 = ColorSettings {
            chroma: ChromaSubsampling::Yuv444,
            bit_depth: BitDepth::Bit8,
            hdr: HdrMode::Hdr10,
        };
        assert_eq!(hdr444.effective_bit_depth(), BitDepth::Bit10);
        assert_eq!(hdr444.cpu_pix_fmt(), "yuv444p10le");
        assert_eq!(hdr444.h264_profile(), "high444");
        assert_eq!(hdr444.hdr_arguments(), [
            "-color_primaries", "bt2020",
            "-color_trc", "smpte2084",
            "-colorspace", "bt2020nc",
        ]);
        assert_eq!(hdr444.short_summary().as_deref(), Some("10-bit · 4:4:4 · HDR10"));
    }
}