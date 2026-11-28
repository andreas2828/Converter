use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::ffmpeg::VerifiedFfmpeg;
use crate::process::run_bounded_cancellable;
use crate::source_inspection::{FieldOrder, Inspection, SourceKind};

#[path = "nnedi_embedded.rs"]
mod embedded;

#[cfg(test)]
#[path = "nnedi_tests.rs"]
mod extended_tests;

pub const WEIGHTS_FILENAME: &str = "nnedi3_weights.bin";
pub const WEIGHTS_BYTES: u64 = 13_574_928;
const SUPPORT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub struct Weights {
    pub path: PathBuf,
    pub sha256: String,
    // On Windows this read handle denies writes/deletion for the entire job.
    _file: Option<File>,
    // Declaration order closes the read handle before the owned extraction guard.
    _owned: Option<embedded::Extraction>,
}

fn ordinary(metadata: &fs::Metadata) -> bool {
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
}

/// Validate structure/readability and fingerprint the explicitly supplied file.
/// This is not a publisher signature or proof of neural-network provenance.
pub fn validate_weights(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Weights, String> {
    if cancelled() {
        return Err("NNEDI weights validation cancelled".to_owned());
    }
    if !path.is_absolute() || path.file_name() != Some(OsStr::new(WEIGHTS_FILENAME)) {
        return Err("NNEDI requires an absolute path to nnedi3_weights.bin".to_owned());
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("NNEDI weights unavailable at {}: {error}", path.display()))?;
    if !ordinary(&metadata) || metadata.len() != WEIGHTS_BYTES {
        return Err(format!(
            "NNEDI weights must be an ordinary {WEIGHTS_BYTES}-byte file: {}", path.display(),
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut file = options.open(path)
        .map_err(|error| format!("Cannot lock/read NNEDI weights {}: {error}", path.display()))?;
    let opened = file.metadata().map_err(|error| format!("Cannot inspect opened NNEDI weights: {error}"))?;
    if !ordinary(&opened) || opened.len() != WEIGHTS_BYTES {
        return Err("NNEDI weights changed while opening".to_owned());
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut remaining = WEIGHTS_BYTES;
    let mut nonzero = false;
    while remaining != 0 {
        if cancelled() {
            return Err("NNEDI weights validation cancelled".to_owned());
        }
        let count = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..count])
            .map_err(|error| format!("Cannot read complete NNEDI weights: {error}"))?;
        hasher.update(&buffer[..count]);
        for bytes in buffer[..count].chunks_exact(4) {
            let coefficient = f32::from_le_bytes(bytes.try_into().unwrap());
            if !coefficient.is_finite() {
                return Err("NNEDI weights contain non-finite coefficients".to_owned());
            }
            nonzero |= coefficient != 0.0;
        }
        remaining -= count as u64;
    }
    let mut extra = [0_u8; 1];
    if !nonzero || file.read(&mut extra).map_err(|error| error.to_string())? != 0 {
        return Err("NNEDI weights are empty-valued or changed during validation".to_owned());
    }
    let path = path.canonicalize()
        .map_err(|error| format!("Cannot resolve NNEDI weights: {error}"))?;
    Ok(Weights {
        path, sha256: format!("{:x}", hasher.finalize()), _file: Some(file), _owned: None,
    })
}

impl Weights {
    fn cleanup(mut self) -> Result<(), String> {
        // Close the Windows deny-write/delete handle before removing our own file.
        drop(self._file.take());
        match self._owned.as_mut() {
            Some(owned) => owned.cleanup(),
            None => Ok(()),
        }
    }
}

fn release_weights(weights: Arc<Weights>) -> Result<(), String> {
    match Arc::try_unwrap(weights) {
        Ok(weights) => weights.cleanup(),
        Err(_) => Err("NNEDI runtime weights are still in use; cleanup deferred to their last owner".to_owned()),
    }
}

fn supplied_weights(cancelled: &dyn Fn() -> bool) -> Result<Arc<Weights>, String> {
    embedded::extract(cancelled).map(Arc::new)
}

pub fn filter(field: FieldOrder) -> String {
    let field = match field {
        FieldOrder::TopFirst => "tf",
        FieldOrder::BottomFirst => "bf",
    };
    format!(
        "format=yuv420p,nnedi=weights={WEIGHTS_FILENAME}:field={field}:deint=all:planes=7:nsize=s32x4:nns=n64:qual=slow:etype=abs:pscrn=new,setfield=mode=prog"
    )
}

#[derive(Clone, Debug)]
struct NnediProof {
    executable: VerifiedFfmpeg,
    weights: Arc<Weights>,
    field: FieldOrder,
}

/// Prepare once, retain the same evidence/weights through all backend attempts,
/// and release the Windows file lock only after the job has finished.
#[derive(Clone, Debug, Default)]
pub struct PreparedSource {
    summary: String,
    details: String,
    nnedi: Option<NnediProof>,
    alternative: Option<crate::deinterlace::Proof>,
}

impl PreparedSource {
    pub(crate) fn alternative(
        summary: String, details: String, proof: crate::deinterlace::Proof,
    ) -> Self {
        Self { summary, details, nnedi: None, alternative: Some(proof) }
    }
    /// Called only after all encoder attempts and their process/pipe handles finish.
    pub fn cleanup(mut self) -> Result<(), String> {
        match self.nnedi.take() {
            Some(proof) => release_weights(proof.weights),
            None => Ok(()),
        }
    }

    pub(crate) fn working_directory(&self) -> Option<&Path> {
        self.nnedi.as_ref().and_then(|proof| proof.weights.path.parent())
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
            SourceKind::Interlaced(_) => "Interlaced source requires validated NNEDI",
        };
        Self {
            summary: summary.to_owned(),
            details: inspection.description(),
            nnedi: None,
            alternative: None,
        }
    }

    pub fn arguments(&self, original: &[OsString]) -> Result<Vec<OsString>, String> {
        if let Some(proof) = &self.alternative {
            return proof.arguments(original);
        }
        let Some(proof) = &self.nnedi else {
            return Ok(original.to_vec());
        };
        if original.iter().any(|argument| argument == "-r") {
            return Err("NNEDI refuses an output/input frame-rate override that could discard doubled frames".to_owned());
        }
        let filters: Vec<_> = original.iter().enumerate()
            .filter(|(_, argument)| *argument == OsStr::new("-vf"))
            .map(|(index, _)| index).collect();
        if filters.len() != 1 {
            return Err("NNEDI requires exactly one existing conversion filter chain".to_owned());
        }
        let index = filters[0] + 1;
        let previous = original.get(index).and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .ok_or("NNEDI conversion filter chain is missing or not valid UTF-8")?;
        if previous.contains("nnedi=") {
            return Err("NNEDI was already composed; refusing a second deinterlace pass".to_owned());
        }
        let mut arguments = original.to_vec();
        arguments[index] = OsString::from(format!("{},{previous}", filter(proof.field)));
        let timing: Vec<_> = original.windows(2).filter(|pair| {
            pair[0] == OsStr::new("-fps_mode") || pair[0] == OsStr::new("-vsync")
        }).collect();
        if timing.len() > 1 || timing.iter().any(|pair| {
            !((pair[0] == "-fps_mode" && pair[1] == "passthrough")
                || (pair[0] == "-vsync" && pair[1] == "0"))
        }) {
            return Err("NNEDI requires passthrough output timing, not a forced original frame rate".to_owned());
        }
        if timing.is_empty() {
            if arguments.is_empty() {
                return Err("NNEDI output path is missing".to_owned());
            }
            let position = arguments.len() - 1;
            arguments.splice(position..position,
                ["-fps_mode", "passthrough"].into_iter().map(OsString::from));
        }
        Ok(arguments)
    }

    pub fn apply(&self, command: Command) -> Result<Command, String> {
        if let Some(proof) = &self.alternative {
            return proof.apply(command);
        }
        let Some(proof) = &self.nnedi else {
            return Ok(command);
        };
        if command.get_program() != proof.executable.path.as_os_str() {
            return Err("NNEDI executable proof does not match the conversion command".to_owned());
        }
        let original: Vec<_> = command.get_args().map(OsString::from).collect();
        let arguments = self.arguments(&original)?;
        let mut adapted = proof.executable.conversion_command(&arguments);
        // A fixed basename avoids placing arbitrary Windows paths inside FFmpeg's
        // filter grammar. Input, output, and executable paths are already absolute.
        adapted.current_dir(proof.weights.path.parent().ok_or("NNEDI weights have no directory")?);
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                adapted.env(key, value);
            } else {
                adapted.env_remove(key);
            }
        }
        Ok(adapted)
    }
}

fn verify_support(
    executable: &VerifiedFfmpeg,
    weights: &Weights,
    field: FieldOrder,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let arguments: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-filter_threads", "1", "-progress", "pipe:1",
        "-f", "lavfi", "-i", "testsrc2=size=32x32:rate=25:duration=0.16",
        "-an", "-sn", "-dn", "-vf", &filter(field),
        "-frames:v", "8", "-fps_mode", "passthrough", "-f", "null", "-",
    ].into_iter().map(OsString::from).collect();
    let mut command = executable.conversion_command(&arguments);
    command.current_dir(weights.path.parent().ok_or("NNEDI weights have no directory")?);
    let output = run_bounded_cancellable(command, SUPPORT_TIMEOUT, cancelled)
        .map_err(|error| format!("NNEDI support validation: {error}"))?;
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
        return Err(format!(
            "The selected FFmpeg could not validate the exact approved NNEDI profile and supplied weights. No substitute was used. {}",
            output.stderr.text.chars().take(3072).collect::<String>(),
        ));
    }
    let mut progress = crate::conversion::ProgressSnapshot::default();
    for line in output.stdout.text.lines() {
        progress.apply_line(line);
    }
    if !progress.stream_finished || progress.frame != Some(8) {
        return Err("NNEDI support probe did not produce both fields as eight progressive frames from four inputs".to_owned());
    }
    Ok(())
}

pub fn prepare(
    executable: &VerifiedFfmpeg,
    input: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    let inspection = crate::source_inspection::inspect(executable, input, cancelled)?;
    let SourceKind::Interlaced(field) = inspection.kind else {
        return Ok(PreparedSource::unchanged(&inspection));
    };
    prepare_interlaced(executable, field, inspection.description(), false, cancelled)
}

/// An explicit queued user choice bypasses classification, not NNEDI support,
/// weights verification, double-rate timing, or encoder selection safeguards.
pub fn prepare_forced(
    executable: &VerifiedFfmpeg,
    field: FieldOrder,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    let order = match field {
        FieldOrder::TopFirst => "top field first",
        FieldOrder::BottomFirst => "bottom field first",
    };
    prepare_interlaced(
        executable,
        field,
        format!(
            "User-selected deinterlacing override: {order}. Automatic classification was bypassed; this is not a detector verdict."
        ),
        true,
        cancelled,
    )
}

fn prepare_interlaced(
    executable: &VerifiedFfmpeg,
    field: FieldOrder,
    evidence: String,
    forced: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    let weights = supplied_weights(cancelled)?;
    if let Err(error) = verify_support(executable, &weights, field, cancelled) {
        return Err(match release_weights(weights) {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; {cleanup}"),
        });
    }
    if cancelled() {
        let error = "NNEDI preparation cancelled";
        return Err(match release_weights(weights) {
            Ok(()) => error.to_owned(),
            Err(cleanup) => format!("{error}; {cleanup}"),
        });
    }
    let order = match field {
        FieldOrder::TopFirst => "top-first",
        FieldOrder::BottomFirst => "bottom-first",
    };
    let prefix = if forced { "Forced " } else { "" };
    Ok(PreparedSource {
        summary: format!("{prefix}CPU NNEDI double-rate {order}; selected encoder retained"),
        details: format!(
            "{evidence} CPU NNEDI before Repair/resizing; nsize=s32x4, nns=n64, qual=slow, etype=abs, pscrn=new.\nRuntime NNEDI weights: {}\nEmbedded payload SHA-256 fingerprint {}. Fingerprinting/structural validation is not publisher authentication.",
            weights.path.display(), weights.sha256,
        ),
        nnedi: Some(NnediProof { executable: executable.clone(), weights, field }),
        alternative: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_profile_is_fixed_and_both_field_orders_are_explicit() {
        for (field, token) in [(FieldOrder::TopFirst, "field=tf"), (FieldOrder::BottomFirst, "field=bf")] {
            let value = filter(field);
            for required in [
                "format=yuv420p,nnedi=", token, "deint=all", "planes=7",
                "nsize=s32x4", "nns=n64", "qual=slow", "etype=abs", "pscrn=new",
                "setfield=mode=prog",
            ] {
                assert!(value.contains(required), "{value}");
            }
            assert!(!value.contains("field=af"));
            assert!(!value.contains("yadif") && !value.contains("bwdif"));
        }
    }

    #[test]
    fn embedded_weights_are_an_exact_length_build_asset_not_a_runtime_external_lookup() {
        assert_eq!(embedded::EMBEDDED_WEIGHTS.len() as u64, WEIGHTS_BYTES);
        assert_eq!(WEIGHTS_FILENAME, "nnedi3_weights.bin");
    }

    #[test]
    fn unconfirmed_and_progressive_sources_preserve_the_exact_existing_argument_array() {
        let original: Vec<OsString> = ["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "output.mp4"]
            .into_iter().map(OsString::from).collect();
        for kind in [SourceKind::Progressive, SourceKind::Mixed, SourceKind::TelecineSuspected, SourceKind::Inconclusive] {
            let inspection = Inspection { kind, samples: Vec::new() };
            let prepared = PreparedSource::unchanged(&inspection);
            assert_eq!(prepared.arguments(&original).unwrap(), original);
            assert!(prepared.nnedi.is_none());
            if kind != SourceKind::Progressive {
                assert!(prepared.summary().contains("Not deinterlaced"));
            }
        }
    }

    #[test]
    fn cancelled_weights_validation_does_not_read_or_create_a_file() {
        let error = validate_weights(Path::new("not-an-absolute-file"), &|| true).unwrap_err();
        assert!(error.contains("cancelled"));
    }
}