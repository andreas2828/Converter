use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use crate::conversion::{plan_conversion, PlanOutcome};
use crate::settings::ConversionSettings;

const CANDIDATE_BUFFER: usize = 16;
const MAX_DIAGNOSTICS: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct ScanProgress {
    pub running: bool,
    pub cancelled: bool,
    pub visited: u64,
    pub candidates: u64,
    pub skipped: u64,
    pub errors: u64,
    pub limit_reached: bool,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Copy)]
struct Limits {
    entries: u64,
    depth: usize,
}

const DEFAULT_LIMITS: Limits = Limits { entries: 1_000_000, depth: 64 };

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct FolderScan {
    receiver: Receiver<PathBuf>,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<ScanProgress>>,
}

impl FolderScan {
    pub fn start(root: PathBuf, recursive: bool) -> Result<Self, String> {
        Self::start_with_limits(root, recursive, DEFAULT_LIMITS)
    }

    fn start_with_limits(root: PathBuf, recursive: bool, limits: Limits) -> Result<Self, String> {
        let (sender, receiver) = mpsc::sync_channel(CANDIDATE_BUFFER);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(ScanProgress {
            running: true,
            ..ScanProgress::default()
        }));
        let worker_cancel = Arc::clone(&cancel);
        let worker_progress = Arc::clone(&progress);
        thread::Builder::new().name("folder-scan".to_owned()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                enumerate(&root, recursive, limits, &sender, &worker_cancel, &worker_progress)
            }));
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => report_error(&worker_progress, error),
                Err(_) => report_error(&worker_progress, "Folder scanner stopped unexpectedly".to_owned()),
            }
            let mut progress = lock(&worker_progress);
            progress.cancelled = worker_cancel.load(Ordering::SeqCst);
            progress.running = false;
        }).map_err(|error| format!("Cannot start folder scanner: {error}"))?;
        Ok(Self { receiver, cancel, progress })
    }

    pub fn try_next(&self) -> Result<PathBuf, TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn progress(&self) -> ScanProgress {
        lock(&self.progress).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for FolderScan {
    fn drop(&mut self) {
        // Directory I/O is cooperatively cancelled. Do not block the UI waiting
        // for an OS call on a slow/offline filesystem to return.
        self.cancel();
    }
}

fn report_error(progress: &Mutex<ScanProgress>, error: String) {
    let mut progress = lock(progress);
    progress.errors += 1;
    if progress.diagnostics.len() == MAX_DIAGNOSTICS {
        progress.diagnostics.remove(0);
    }
    progress.diagnostics.push(error.chars().take(512).collect());
}

#[cfg(windows)]
fn is_reparse_attributes(attributes: u32) -> bool {
    attributes & 0x400 != 0
}

fn is_link(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_reparse_attributes(metadata.file_attributes()) {
            return true;
        }
    }
    false
}

fn send_candidate(
    sender: &SyncSender<PathBuf>,
    mut candidate: PathBuf,
    cancel: &AtomicBool,
) -> bool {
    while !cancel.load(Ordering::SeqCst) {
        match sender.try_send(candidate) {
            Ok(()) => return true,
            Err(TrySendError::Full(returned)) => {
                candidate = returned;
                thread::sleep(Duration::from_millis(10));
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
    false
}

fn enumerate(
    root: &Path,
    recursive: bool,
    limits: Limits,
    sender: &SyncSender<PathBuf>,
    cancel: &AtomicBool,
    progress: &Mutex<ScanProgress>,
) -> Result<(), String> {
    let root = root.canonicalize()
        .map_err(|error| format!("Cannot access selected folder {}: {error}", root.display()))?;
    let directory = fs::read_dir(&root)
        .map_err(|error| format!("Cannot read selected folder {}: {error}", root.display()))?;
    let mut stack = vec![directory];
    while !stack.is_empty() && !cancel.load(Ordering::SeqCst) {
        let next = stack.last_mut().unwrap().next();
        let Some(entry) = next else {
            stack.pop();
            continue;
        };
        {
            let mut state = lock(progress);
            if state.visited >= limits.entries {
                state.limit_reached = true;
                drop(state);
                report_error(progress, format!(
                    "Stopped at the {} entry safety limit; this scan is incomplete", limits.entries,
                ));
                return Ok(());
            }
            state.visited += 1;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                report_error(progress, format!("Cannot read a folder entry: {error}"));
                continue;
            }
        };
        let candidate = entry.path();
        // Generated files are never candidates. Exclude them using the directory
        // entry's type before querying path metadata: an active conversion may
        // rename/remove its temporary output immediately after enumeration.
        // Keep traversing actual directories even when their names share a suffix.
        let generated = crate::conversion::is_internal_temporary(&candidate)
            || crate::conversion::is_converted_input(&candidate);
        if generated && entry.file_type().is_ok_and(|kind| !kind.is_dir()) {
            lock(progress).skipped += 1;
            continue;
        }
        let metadata = match fs::symlink_metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(error) => {
                report_error(progress, format!("Cannot inspect {}: {error}", candidate.display()));
                continue;
            }
        };
        if is_link(&metadata) {
            lock(progress).skipped += 1;
            continue;
        }
        if metadata.is_dir() {
            if !recursive {
                lock(progress).skipped += 1;
                continue;
            }
            if stack.len() >= limits.depth {
                lock(progress).limit_reached = true;
                report_error(progress, format!(
                    "Skipped {} at the {} directory-depth safety limit", candidate.display(), limits.depth,
                ));
                continue;
            }
            let canonical = match candidate.canonicalize() {
                Ok(canonical) if canonical.starts_with(&root) => canonical,
                Ok(_) => {
                    report_error(progress, format!("Skipped a directory outside the selected root: {}", candidate.display()));
                    continue;
                }
                Err(error) => {
                    report_error(progress, format!("Cannot resolve {}: {error}", candidate.display()));
                    continue;
                }
            };
            match fs::read_dir(&canonical) {
                Ok(directory) => stack.push(directory),
                Err(error) => report_error(progress, format!("Cannot read {}: {error}", canonical.display())),
            }
            continue;
        }
        if !metadata.is_file() {
            lock(progress).skipped += 1;
            continue;
        }
        match plan_conversion(&candidate, &ConversionSettings::default()) {
            Ok(PlanOutcome::Ready(plan)) => {
                if !plan.input.starts_with(&root) {
                    report_error(progress, format!("Skipped a file outside the selected root: {}", candidate.display()));
                    continue;
                }
                if !send_candidate(sender, plan.input, cancel) {
                    return Ok(());
                }
                lock(progress).candidates += 1;
            }
            Ok(PlanOutcome::Skipped { .. }) => lock(progress).skipped += 1,
            Err(error) => report_error(progress, error),
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct FolderPicker {
    pending: Option < Receiver < Option < PathBuf > > >,
}

impl FolderPicker {
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn browse(&mut self) -> Result<(), String> {
        if self.is_busy() {
            return Err("Folder selection is already open".to_owned());
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new().name("folder-picker".to_owned()).spawn(move || {
            let selected = rfd::FileDialog::new().set_title("Select videos folder").pick_folder();
            let _ = sender.send(selected);
        }).map_err(|error| format!("Cannot open folder selection: {error}"))?;
        self.pending = Some(receiver);
        Ok(())
    }

    /// Cancellation returns None and leaves the preceding selection unchanged.
    pub fn poll(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(receiver) = &self.pending else { return Ok(None) };
        match receiver.try_recv() {
            Ok(selected) => {
                self.pending = None;
                Ok(selected)
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                Err("Folder selection closed without a result".to_owned())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "converter-folders-{}-{sequence}", std::process::id(),
            ));
            fs::create_dir_all(&directory).unwrap();
            Self(directory.canonicalize().unwrap())
        }

        fn file(&self, name: &str) -> PathBuf {
            let file = self.0.join(name);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&file, b"input fixture").unwrap();
            file
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn collect(scan: &FolderScan) -> (Vec<PathBuf>, ScanProgress) {
        let mut inputs = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match scan.try_next() {
                Ok(input) => inputs.push(input),
                Err(TryRecvError::Disconnected) => return (inputs, scan.progress()),
                Err(TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "Scanner did not finish");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    #[test]
    fn flat_scan_excludes_generated_internal_unsupported_and_existing_outputs() {
        let directory = TestDirectory::new();
        let first = directory.file("First.MOV");
        directory.file("old-Converted.mp4");
        directory.file(".converter-leftover.partial.mp4");
        directory.file("notes.txt");
        directory.file("existing.mkv");
        directory.file("existing-Converted.mp4");
        directory.file("child/nested.mov");
        let scan = FolderScan::start(directory.0.clone(), false).unwrap();
        let (inputs, progress) = collect(&scan);
        assert_eq!(inputs, vec![first]);
        assert_eq!(progress.candidates, 1);
        assert_eq!(progress.errors, 0);
        assert!(!progress.running);
        assert!(!progress.cancelled);
        assert!(progress.skipped >= 6);
    }

    #[test]
    fn generated_directory_names_do_not_hide_ordinary_nested_inputs() {
        let directory = TestDirectory::new();
        let first = directory.file(".converter-folder/nested.mov");
        let second = directory.file("archive-Converted/nested.mkv");
        directory.file(".converter-owned.partial.mp4");
        directory.file("output-Converted.mp4");
        let scan = FolderScan::start(directory.0.clone(), true).unwrap();
        let (mut inputs, progress) = collect(&scan);
        let mut expected = vec![first, second];
        inputs.sort();
        expected.sort();
        assert_eq!(inputs, expected);
        assert_eq!(progress.errors, 0);
    }

    #[test]
    fn temporary_output_churn_is_excluded_without_incomplete_scan_errors() {
        let directory = TestDirectory::new();
        let input = directory.file("ordinary.mov");
        let root = directory.0.clone();
        let writer = thread::spawn(move || {
            for index in 0..2000 {
                let temporary = root.join(format!(".converter-churn-{index}.partial.mp4"));
                fs::write(&temporary, b"owned temporary output").unwrap();
                fs::remove_file(&temporary).unwrap();
            }
        });
        let results: Vec<_> = (0..20).map(|_| {
            let scan = FolderScan::start(directory.0.clone(), false).unwrap();
            collect(&scan)
        }).collect();
        writer.join().expect("Owned temporary-output churn worker failed");
        for (inputs, progress) in results {
            assert_eq!(inputs, vec![input.clone()]);
            assert_eq!(progress.errors, 0, "{progress:?}");
            assert!(!progress.limit_reached);
        }
        assert_eq!(fs::read(input).unwrap(), b"input fixture");
    }

    #[test]
    fn recursion_is_opt_in_and_uses_the_same_exclusions() {
        let directory = TestDirectory::new();
        let first = directory.file("first.mov");
        let second = directory.file("child/second.mkv");
        directory.file("child/second-Converted.mp4");
        let third = directory.file("child/deep/third.webm");
        directory.file("child/deep/generated-Converted.mp4");
        let scan = FolderScan::start(directory.0.clone(), true).unwrap();
        let (mut inputs, progress) = collect(&scan);
        inputs.sort();
        let mut expected = vec![first, third];
        expected.sort();
        assert_eq!(inputs, expected);
        assert!(!inputs.contains(&second));
        assert_eq!(progress.errors, 0);
    }

    #[test]
    fn a_missing_root_reports_an_error_without_candidates() {
        let directory = TestDirectory::new();
        let scan = FolderScan::start(directory.0.join("missing"), true).unwrap();
        let (inputs, progress) = collect(&scan);
        assert!(inputs.is_empty());
        assert_eq!(progress.errors, 1);
        assert!(!progress.running);
    }

    #[test]
    fn an_existing_directory_blocks_a_converted_destination() {
        let directory = TestDirectory::new();
        directory.file("movie.mov");
        fs::create_dir(directory.0.join("movie-Converted.mp4")).unwrap();
        let scan = FolderScan::start(directory.0.clone(), false).unwrap();
        let (inputs, progress) = collect(&scan);
        assert!(inputs.is_empty());
        assert_eq!(progress.errors, 0);
    }

    #[test]
    fn cancellation_unblocks_a_full_candidate_channel() {
        let directory = TestDirectory::new();
        for index in 0..100 {
            directory.file(&format!("sample-{index}.mov"));
        }
        let scan = FolderScan::start(directory.0.clone(), false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while scan.progress().candidates < CANDIDATE_BUFFER as u64 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        scan.cancel();
        let (inputs, progress) = collect(&scan);
        assert!(inputs.len() <= CANDIDATE_BUFFER + 1);
        assert!(progress.cancelled);
        assert!(!progress.running);
        assert_eq!(progress.errors, 0);
    }

    #[test]
    fn entry_and_depth_limits_report_incomplete_scans() {
        let directory = TestDirectory::new();
        for index in 0..10 {
            directory.file(&format!("sample-{index}.mov"));
        }
        let scan = FolderScan::start_with_limits(
            directory.0.clone(), false, Limits { entries: 3, depth: 64 },
        ).unwrap();
        let (inputs, progress) = collect(&scan);
        assert_eq!(inputs.len(), 3);
        assert_eq!(progress.visited, 3);
        assert!(progress.limit_reached);
        assert_eq!(progress.errors, 1);

        let deep = TestDirectory::new();
        deep.file("a/b/hidden.mov");
        let scan = FolderScan::start_with_limits(
            deep.0.clone(), true, Limits { entries: 100, depth: 2 },
        ).unwrap();
        let (inputs, progress) = collect(&scan);
        assert!(inputs.is_empty());
        assert!(progress.limit_reached);
        assert_eq!(progress.errors, 1);
    }

    #[test]
    fn diagnostics_are_bounded_in_count_and_length() {
        let progress = Mutex::new(ScanProgress::default());
        for _ in 0..100 {
            report_error(&progress, "long diagnostic".repeat(1000));
        }
        let progress = lock(&progress);
        assert_eq!(progress.errors, 100);
        assert_eq!(progress.diagnostics.len(), MAX_DIAGNOSTICS);
        assert!(progress.diagnostics.iter().all(|message| message.chars().count() <= 512));
    }

    #[cfg(windows)]
    #[test]
    fn windows_reparse_attribute_is_excluded_even_for_directory_entries() {
        assert!(is_reparse_attributes(0x400));
        assert!(is_reparse_attributes(0x410));
        assert!(!is_reparse_attributes(0x10));
        assert!(!is_reparse_attributes(0x80));
    }

    #[test]
    fn picker_poll_is_nonblocking_and_cancellation_preserves_no_new_selection() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut picker = FolderPicker { pending: Some(receiver) };
        assert!(picker.poll().unwrap().is_none());
        assert!(picker.is_busy());
        sender.send(None).unwrap();
        assert!(picker.poll().unwrap().is_none());
        assert!(!picker.is_busy());
    }

    #[test]
    fn picker_returns_selected_folder_without_starting_a_scan() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut picker = FolderPicker { pending: Some(receiver) };
        let selected = PathBuf::from("selected folder");
        sender.send(Some(selected.clone())).unwrap();
        assert_eq!(picker.poll().unwrap(), Some(selected));
        assert!(!picker.is_busy());
    }
}