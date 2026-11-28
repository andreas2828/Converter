use std::path::PathBuf;

#[path = "conversion_controls.rs"]
pub mod conversion_controls;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputResolution {
    #[default]
    NoChange,
    P720,
    P1080,
}

impl OutputResolution {
    pub const ALL: [Self; 3] = [Self::NoChange, Self::P720, Self::P1080];

    pub fn label(self) -> &'static str {
        match self {
            Self::NoChange => "No change",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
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
}

#[derive(Clone, Debug)]
pub struct ConversionSettings {
    pub controls: conversion_controls::LinkedControls,
    pub repair: crate::repair::RepairSettings,
    pub resolution: OutputResolution,
    pub output_format: OutputFormat,
    pub use_gpu: bool,
    pub no_sound: bool,
    pub include_subfolders: bool,
    pub folder: Option<PathBuf>,
}

impl Default for ConversionSettings {
    fn default() -> Self {
        Self {
            resolution: OutputResolution::NoChange,
            output_format: OutputFormat::H264,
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
        assert_eq!(settings.output_format, OutputFormat::H264);
        assert_eq!(OutputFormat::ALL.map(OutputFormat::label), ["H.264", "HEVC", "AV1"]);
        assert!(!settings.no_sound);
        assert!(!settings.include_subfolders);
        assert!(settings.use_gpu);
        assert!(settings.folder.is_none());
    }

    #[test]
    fn resolution_choices_are_the_requested_three() {
        assert_eq!(
            OutputResolution::ALL.map(OutputResolution::label),
            ["No change", "720p", "1080p"]
        );
    }
}