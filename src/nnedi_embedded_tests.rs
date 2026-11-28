use super::*;
use std::cell::Cell;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let mut owned = Extraction::reserve_in(&parent).unwrap();
        let root = owned.root.clone();
        owned.active = false; // Ownership transfers to this test fixture.
        Self(root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("Exclusive embedded-NNEDI test fixture cleanup failed");
    }
}

fn entries(parent: &Path) -> usize {
    fs::read_dir(parent).unwrap().count()
}

#[test]
fn exact_embedded_bytes_are_extracted_without_using_or_modifying_external_weights() {
    let fixture = Fixture::new();
    let external = fixture.0.join(WEIGHTS_FILENAME);
    fs::write(&external, b"unrelated external weights must not be used or overwritten").unwrap();
    let weights = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, write_payload).unwrap();
    let root = weights.path.parent().unwrap().to_path_buf();
    assert_ne!(weights.path, external);
    assert_eq!(fs::read(&weights.path).unwrap().as_slice(), EMBEDDED_WEIGHTS.as_slice());
    assert_eq!(weights.sha256, format!("{:x}", Sha256::digest(EMBEDDED_WEIGHTS)));
    assert_eq!(fs::metadata(&weights.path).unwrap().len(), WEIGHTS_BYTES);
    assert_eq!(root.parent(), Some(fixture.0.as_path()));
    weights.cleanup().unwrap();
    assert!(!root.exists());
    assert_eq!(fs::read(external).unwrap(),
        b"unrelated external weights must not be used or overwritten");
    assert_eq!(entries(&fixture.0), 1);
    let parent = fixture.0.clone();
    drop(fixture);
    assert!(!parent.exists());
}

#[test]
fn concurrent_extractions_have_separate_owned_paths_and_independent_lifetimes() {
    let fixture = Fixture::new();
    let threads: Vec<_> = (0..2).map(|_| {
        let parent = fixture.0.clone();
        std::thread::spawn(move || {
            extract_with(EMBEDDED_WEIGHTS, &parent, &|| false, write_payload).unwrap()
        })
    }).collect();
    let mut weights: Vec<_> = threads.into_iter().map(|thread| thread.join().unwrap()).collect();
    let second = weights.pop().unwrap();
    let first = weights.pop().unwrap();
    let first_root = first.path.parent().unwrap().to_path_buf();
    let second_root = second.path.parent().unwrap().to_path_buf();
    assert_ne!(first_root, second_root);
    first.cleanup().unwrap();
    assert!(!first_root.exists());
    assert!(second.path.exists());
    assert_eq!(fs::metadata(&second.path).unwrap().len(), WEIGHTS_BYTES);
    second.cleanup().unwrap();
    assert!(!second_root.exists());
    assert_eq!(entries(&fixture.0), 0);
}

#[test]
fn cancellation_before_and_during_extraction_removes_only_owned_partial_resources() {
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    assert!(extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| true, write_payload)
        .unwrap_err().contains("cancelled"));
    assert_eq!(entries(&fixture.0), 1);
    let calls = Cell::new(0);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    assert!(extract_with(EMBEDDED_WEIGHTS, &fixture.0, &cancelled, write_payload)
        .unwrap_err().contains("cancelled"));
    assert_eq!(calls.get(), 3);
    assert_eq!(entries(&fixture.0), 1);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn induced_partial_write_failure_cleans_the_owned_directory_and_preserves_unrelated_files() {
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    let error = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, |file, bytes, _| {
        file.write_all(&bytes[..1024]).unwrap();
        Err("Controlled runtime-weights write failure after 1024 bytes".to_owned())
    }).unwrap_err();
    assert!(error.contains("write failure"));
    assert_eq!(entries(&fixture.0), 1);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn structural_validation_and_fingerprint_mismatch_both_clean_failed_extractions() {
    let fixture = Fixture::new();
    let mut invalid = EMBEDDED_WEIGHTS.to_vec();
    invalid[..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(extract_with(&invalid, &fixture.0, &|| false, write_payload)
        .unwrap_err().contains("non-finite"));
    assert_eq!(entries(&fixture.0), 0);
    let error = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, |file, bytes, _| {
        let mut changed = bytes.to_vec();
        changed[0] ^= 1; // Change a mantissa bit, retaining finite structural data.
        file.write_all(&changed).map_err(|error| error.to_string())?;
        Ok(())
    }).unwrap_err();
    assert!(error.contains("do not match the embedded payload"), "{error}");
    assert_eq!(entries(&fixture.0), 0);
    assert!(extract_with(b"wrong size", &fixture.0, &|| false, write_payload)
        .unwrap_err().contains("length"));
    assert_eq!(entries(&fixture.0), 0);
}

#[test]
fn preexisting_directory_and_file_collisions_are_not_adopted_or_deleted() {
    let fixture = Fixture::new();
    let occupied = fixture.0.join("occupied");
    fs::create_dir(&occupied).unwrap();
    let unrelated = occupied.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    let error = Extraction::reserve_at(occupied.clone()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
    let file = fixture.0.join("occupied-file");
    fs::write(&file, b"keep this file").unwrap();
    assert!(Extraction::reserve_at(file.clone()).is_err());
    assert!(extract_with(EMBEDDED_WEIGHTS, &file, &|| false, write_payload).is_err());
    assert_eq!(fs::read(file).unwrap(), b"keep this file");
    assert_eq!(entries(&fixture.0), 2);
}

#[test]
fn unexpected_contents_produce_a_cleanup_error_without_recursive_deletion() {
    let fixture = Fixture::new();
    let weights = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, write_payload).unwrap();
    let path = weights.path.clone();
    let root = path.parent().unwrap().to_path_buf();
    let unrelated = root.join("unexpected-keep.txt");
    fs::write(&unrelated, b"preserve unexpected contents").unwrap();
    let error = weights.cleanup().unwrap_err();
    assert!(error.contains("cleanup incomplete") && error.contains("Unexpected contents"), "{error}");
    assert!(error.contains(root.to_str().unwrap()));
    assert!(!path.exists(), "Only the extraction's owned weights file is removed");
    assert_eq!(fs::read(&unrelated).unwrap(), b"preserve unexpected contents");
    assert!(root.exists());
    // This test owns this injected file; production deliberately leaves it alone.
    fs::remove_file(unrelated).unwrap();
    fs::remove_dir(&root).unwrap();
    assert!(!root.exists());
}

#[test]
fn unwinding_during_extraction_closes_the_writer_and_cleans_its_owned_resources() {
    let fixture = Fixture::new();
    let unrelated = fixture.0.join("keep.txt");
    fs::write(&unrelated, b"keep").unwrap();
    let result = std::panic::catch_unwind(|| {
        let _ = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, |file, bytes, _| {
            file.write_all(&bytes[..1024]).unwrap();
            panic!("Controlled assertion failure during runtime weights extraction");
        });
    });
    assert!(result.is_err());
    assert_eq!(entries(&fixture.0), 1);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}

#[test]
fn shared_weights_keep_the_file_until_the_last_owner_and_scope_cleanup_closes_read_handles() {
    let fixture = Fixture::new();
    let weights = std::sync::Arc::new(
        extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, write_payload).unwrap(),
    );
    let path = weights.path.clone();
    let root = path.parent().unwrap().to_path_buf();
    let other = std::sync::Arc::clone(&weights);
    drop(weights);
    assert!(path.exists());
    drop(other);
    assert!(!root.exists());
    assert_eq!(entries(&fixture.0), 0);
}

#[cfg(windows)]
#[test]
fn extracted_weights_deny_write_and_delete_until_the_owned_read_handle_is_released() {
    let fixture = Fixture::new();
    let weights = extract_with(EMBEDDED_WEIGHTS, &fixture.0, &|| false, write_payload).unwrap();
    let root = weights.path.parent().unwrap().to_path_buf();
    assert!(OpenOptions::new().write(true).open(&weights.path).is_err());
    assert!(fs::remove_file(&weights.path).is_err());
    weights.cleanup().unwrap();
    assert!(!root.exists(), "Cleanup must close the Windows read lock before deletion");
}