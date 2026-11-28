use super::{validate_weights, Weights, WEIGHTS_BYTES, WEIGHTS_FILENAME};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

// A missing or incorrectly sized build asset is a compile error, not a runtime download.
pub(super) const EMBEDDED_WEIGHTS: &[u8; WEIGHTS_BYTES as usize] =
    include_bytes!("../nnedi3_weights.bin");
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub(super) struct Extraction {
    root: PathBuf,
    file_created: bool,
    active: bool,
}

impl Extraction {
    fn reserve_at(root: PathBuf) -> std::io::Result<Self> {
        // Never adopt, empty, or clean up a pre-existing directory.
        fs::create_dir(&root)?;
        Ok(Self { root, file_created: false, active: true })
    }

    fn reserve_in(parent: &Path) -> Result<Self, String> {
        if !parent.is_absolute() {
            return Err("NNEDI runtime storage requires an absolute temporary directory".to_owned());
        }
        let metadata = fs::symlink_metadata(parent)
            .map_err(|error| format!("Cannot inspect NNEDI temporary directory: {error}"))?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("NNEDI temporary parent is not an ordinary directory".to_owned());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("NNEDI temporary parent must not be a reparse point".to_owned());
            }
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)
            .map_err(|error| format!("Cannot identify NNEDI runtime extraction: {error}"))?
            .as_nanos();
        for _ in 0..128 {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!(
                "converter-nnedi-runtime-{}-{stamp}-{id}", std::process::id(),
            ));
            match Self::reserve_at(root) {
                Ok(owned) => return Ok(owned),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("Cannot reserve NNEDI runtime storage: {error}")),
            }
        }
        Err("Cannot reserve unique NNEDI runtime storage after 128 collisions".to_owned())
    }

    pub(super) fn cleanup(&mut self) -> Result<(), String> {
        if !self.active {
            return Ok(());
        }
        // On an explicitly reported failure, retain remaining material for inspection.
        self.active = false;
        if self.file_created {
            match fs::remove_file(self.root.join(WEIGHTS_FILENAME)) {
                Ok(()) => self.file_created = false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.file_created = false;
                }
                Err(error) => return Err(format!(
                    "NNEDI runtime weights cleanup failed at {}: {error}", self.root.display(),
                )),
            }
        }
        match fs::remove_dir(&self.root) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!(
                "NNEDI runtime directory cleanup incomplete at {}: {error}. Unexpected contents were not deleted.",
                self.root.display(),
            )),
        }
    }
}

impl Drop for Extraction {
    fn drop(&mut self) {
        if self.active {
            if let Err(error) = self.cleanup() {
                eprintln!("{error}");
            }
        }
    }
}

fn write_payload(
    file: &mut File, bytes: &[u8], cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    for chunk in bytes.chunks(64 * 1024) {
        if cancelled() {
            return Err("NNEDI weights extraction cancelled".to_owned());
        }
        file.write_all(chunk)
            .map_err(|error| format!("Cannot write embedded NNEDI weights: {error}"))?;
    }
    file.flush().map_err(|error| format!("Cannot flush embedded NNEDI weights: {error}"))
}

fn extract_with(
    bytes: &[u8],
    parent: &Path,
    cancelled: &dyn Fn() -> bool,
    write: impl FnOnce(&mut File, &[u8], &dyn Fn() -> bool) -> Result<(), String>,
) -> Result<Weights, String> {
    if cancelled() {
        return Err("NNEDI weights extraction cancelled".to_owned());
    }
    if bytes.len() as u64 != WEIGHTS_BYTES {
        return Err("Embedded NNEDI weights have an invalid length".to_owned());
    }
    let mut owned = Extraction::reserve_in(parent)?;
    let result = (|| {
        let path = owned.root.join(WEIGHTS_FILENAME);
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)
            .map_err(|error| format!("Cannot exclusively create runtime NNEDI weights: {error}"))?;
        owned.file_created = true;
        write(&mut file, bytes, cancelled)?;
        drop(file);
        let weights = validate_weights(&path, cancelled)?;
        let expected = format!("{:x}", Sha256::digest(bytes));
        if weights.sha256 != expected {
            return Err("Extracted NNEDI weights do not match the embedded payload".to_owned());
        }
        if cancelled() {
            return Err("NNEDI weights extraction cancelled".to_owned());
        }
        Ok(weights)
    })();
    match result {
        Ok(mut weights) => {
            weights._owned = Some(owned);
            Ok(weights)
        }
        Err(error) => match owned.cleanup() {
            Ok(()) => Err(error),
            Err(cleanup) => Err(format!("{error}; {cleanup}")),
        },
    }
}

pub(super) fn extract(cancelled: &dyn Fn() -> bool) -> Result<Weights, String> {
    if cancelled() {
        return Err("NNEDI weights extraction cancelled".to_owned());
    }
    let parent = std::env::temp_dir().canonicalize()
        .map_err(|error| format!("Cannot resolve NNEDI temporary directory: {error}"))?;
    extract_with(EMBEDDED_WEIGHTS, &parent, cancelled, write_payload)
}

#[cfg(test)]
#[path = "nnedi_embedded_tests.rs"]
mod tests;