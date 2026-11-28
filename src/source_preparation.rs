use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use crate::ffmpeg::VerifiedFfmpeg;
use crate::source_inspection::{Inspection, SourceKind};

/// Immutable source evidence and validated processing, shared by encoder attempts.
/// Automatic BWDIF needs no embedded weights or per-job extracted assets.
#[derive(Clone, Debug, Default)]
pub struct PreparedSource {
    summary: String,
    details: String,
    proof: Option<crate::deinterlace::Proof>,
}

impl PreparedSource {
    pub(crate) fn alternative(
        summary: String, details: String, proof: crate::deinterlace::Proof,
    ) -> Self {
        Self { summary, details, proof: Some(proof) }
    }

    pub fn cleanup(self) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn working_directory(&self) -> Option<&Path> {
        None
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn details(&self) -> &str {
        &self.details
    }

    pub(crate) fn unchanged(inspection: &Inspection) -> Self {
        let summary = match inspection.kind {
            SourceKind::Progressive => "Progressive; no deinterlacing",
            SourceKind::Mixed => "Not deinterlaced: mixed/conflicting evidence; review source",
            SourceKind::TelecineSuspected => "Not deinterlaced: possible telecine; review source",
            SourceKind::Inconclusive => "Not deinterlaced: inconclusive evidence; review source",
            SourceKind::Interlaced(_) => "Interlaced source requires validated BWDIF",
        };
        Self {
            summary: summary.to_owned(),
            details: inspection.description(),
            proof: None,
        }
    }

    pub fn arguments(&self, original: &[OsString]) -> Result<Vec<OsString>, String> {
        match &self.proof {
            Some(proof) => proof.arguments(original),
            None => Ok(original.to_vec()),
        }
    }

    pub fn apply(&self, command: Command) -> Result<Command, String> {
        match &self.proof {
            Some(proof) => proof.apply(command),
            None => Ok(command),
        }
    }
}

pub fn prepare(
    executable: &VerifiedFfmpeg, input: &Path, cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    crate::deinterlace::prepare_frame_selective(executable, input, cancelled)
}

#[cfg(all(test, windows))]
#[path = "deinterlace_media_tests.rs"]
mod media;

#[path = "frame_deinterlace.rs"]
pub(crate) mod frame_selective;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_material_preserves_arguments_and_has_no_runtime_assets() {
        for kind in [
            SourceKind::Progressive, SourceKind::Mixed,
            SourceKind::TelecineSuspected, SourceKind::Inconclusive,
        ] {
            let source = PreparedSource::unchanged(&Inspection { kind, samples: Vec::new() });
            let original: Vec<OsString> = [
                "-i", "source.mov", "-vf", "null", "-c:v", "h264_nvenc",
                "-c:a", "libopus", "output.mp4",
            ].into_iter().map(OsString::from).collect();
            assert_eq!(source.arguments(&original).unwrap(), original);
            assert!(source.working_directory().is_none());
            source.cleanup().unwrap();
        }
    }

    #[test]
    fn normal_preparation_honors_pre_cancellation_without_launching_ffmpeg() {
        let executable = VerifiedFfmpeg { path: std::env::current_exe().unwrap(),
            version: "cancelled fixture, not FFmpeg".to_owned(),
            video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode,
        };
        assert!(prepare(&executable, Path::new("unused.mov"), &|| true)
            .unwrap_err().contains("cancelled"));
    }

    #[test]
    fn build_graph_no_longer_includes_nnedi_or_tracks_its_weights() {
        let modules = include_str!("lib.rs");
        assert!(!modules.lines().any(|line| line.trim() == "pub mod nnedi;"));
        assert!(modules.lines().any(|line| line.trim() == "pub mod source_preparation;"));
        assert!(!include_str!("../build.rs").contains("nnedi3_weights.bin"));
        assert_eq!(crate::repair::RepairSettings::default().forced_deinterlacer,
            crate::deinterlace::Method::AutoBwdif);
    }
}