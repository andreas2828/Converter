use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::folders::FolderScan;

const BUFFER: usize = 16;
const MAX_TRACKED: usize = 10_000;
const PERIOD: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct WatchProgress {
    pub running: bool,
    pub discovered: usize,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Fingerprint {
    length: u64,
    modified: SystemTime,
}

struct Observation {
    fingerprint: Fingerprint,
    since: Instant,
    emitted: bool,
}

#[derive(Default)]
struct Tracker {
    files: HashMap<PathBuf, Observation>,
}

impl Tracker {
    fn observe(
        &mut self, path: &Path, fingerprint: Fingerprint, now: Instant, settle: Duration,
    ) -> Result<bool, String> {
        if !self.files.contains_key(path) {
            if self.files.len() >= MAX_TRACKED {
                return Err(format!(
                    "Watchfolder stopped at its {MAX_TRACKED} tracked-file safety limit; restart monitoring after reviewing the folder."
                ));
            }
            self.files.insert(path.to_owned(), Observation {
                fingerprint, since: now, emitted: false,
            });
            return Ok(false);
        }
        let previous = self.files.get_mut(path).unwrap();
        if previous.fingerprint != fingerprint {
            *previous = Observation { fingerprint, since: now, emitted: false };
            return Ok(false);
        }
        if fingerprint.length == 0 || previous.emitted || now.duration_since(previous.since) < settle {
            return Ok(false);
        }
        previous.emitted = true;
        Ok(true)
    }
}

pub struct WatchFolder {
    root: PathBuf,
    recursive: bool,
    receiver: Receiver<PathBuf>,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<WatchProgress>>,
}

impl WatchFolder {
    pub fn start(root: PathBuf, recursive: bool) -> Result<Self, String> {
        Self::start_with_timing(root, recursive, PERIOD, SETTLE)
    }

    pub(crate) fn start_with_timing(
        root: PathBuf, recursive: bool, period: Duration, settle: Duration,
    ) -> Result<Self, String> {
        let (sender, receiver) = mpsc::sync_channel(BUFFER);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(WatchProgress {
            running: true, discovered: 0, error: None,
        }));
        let worker_cancel = Arc::clone(&cancel);
        let worker_progress = Arc::clone(&progress);
        let selected = root.clone();
        thread::Builder::new().name("watchfolder".to_owned()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                monitor(&selected, recursive, period, settle, &sender, &worker_cancel, &worker_progress)
            }));
            let error = match result {
                Ok(result) => result.err(),
                Err(_) => Some("Watchfolder worker stopped unexpectedly".to_owned()),
            };
            let mut state = worker_progress.lock().unwrap_or_else(|e| e.into_inner());
            state.error = error;
            state.running = false;
        }).map_err(|error| format!("Cannot start watchfolder: {error}"))?;
        Ok(Self { root, recursive, receiver, cancel, progress })
    }

    pub fn matches(&self, root: Option<&Path>, recursive: bool) -> bool {
        root == Some(self.root.as_path()) && recursive == self.recursive
    }

    pub fn try_next(&self) -> Result<PathBuf, TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn progress(&self) -> WatchProgress {
        self.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for WatchFolder {
    fn drop(&mut self) {
        // Filesystem calls are cooperatively cancelled, never awaited by the GUI.
        self.cancel();
    }
}

fn pause(cancel: &AtomicBool, duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    while !cancel.load(Ordering::SeqCst) {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { return true };
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
    false
}

fn send(sender: &SyncSender<PathBuf>, mut path: PathBuf, cancel: &AtomicBool) -> bool {
    while !cancel.load(Ordering::SeqCst) {
        match sender.try_send(path) {
            Ok(()) => return true,
            Err(TrySendError::Full(returned)) => {
                path = returned;
                if !pause(cancel, Duration::from_millis(10)) { return false; }
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
    false
}

fn ordinary(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() { return false; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 { return false; }
    }
    true
}

fn monitor(
    selected: &Path, recursive: bool, period: Duration, settle: Duration,
    sender: &SyncSender<PathBuf>, cancel: &AtomicBool, progress: &Mutex<WatchProgress>,
) -> Result<(), String> {
    let root = selected.canonicalize()
        .map_err(|error| format!("Cannot access watchfolder {}: {error}", selected.display()))?;
    let mut tracker = Tracker::default();
    while !cancel.load(Ordering::SeqCst) {
        let metadata = fs::symlink_metadata(selected)
            .map_err(|error| format!("Watchfolder is unavailable: {error}"))?;
        if !ordinary(&metadata) || !metadata.is_dir()
            || selected.canonicalize().map_err(|error| error.to_string())? != root
        {
            return Err("Watchfolder root changed or is no longer an ordinary directory; monitoring stopped.".to_owned());
        }
        let scan = FolderScan::start(root.clone(), recursive)?;
        let result = (|| {
            loop {
                if cancel.load(Ordering::SeqCst) { return Ok(false); }
                match scan.try_next() {
                    Ok(path) => {
                        let metadata = fs::symlink_metadata(&path)
                            .map_err(|error| format!("Cannot inspect watched input {}: {error}", path.display()))?;
                        if !ordinary(&metadata) || !metadata.is_file() { continue; }
                        let fingerprint = Fingerprint {
                            length: metadata.len(),
                            modified: metadata.modified().map_err(|error| format!(
                                "Cannot read watched input modification time {}: {error}", path.display(),
                            ))?,
                        };
                        if tracker.observe(&path, fingerprint, Instant::now(), settle)? {
                            if !send(sender, path, cancel) { return Ok(false); }
                            progress.lock().unwrap_or_else(|e| e.into_inner()).discovered += 1;
                        }
                    }
                    Err(TryRecvError::Empty) => {
                        if !pause(cancel, Duration::from_millis(10)) { return Ok(false); }
                    }
                    Err(TryRecvError::Disconnected) => {
                        let state = scan.progress();
                        if state.errors != 0 || state.limit_reached {
                            return Err(format!(
                                "Watchfolder scan incomplete; monitoring stopped: {}",
                                state.diagnostics.join(" | "),
                            ));
                        }
                        return Ok(true);
                    }
                }
            }
        })();
        // Drain ownership of the nested scanner before reporting terminal state.
        // No UI thread waits here, even if the OS delays cancellation.
        scan.cancel();
        while scan.progress().running { thread::sleep(Duration::from_millis(10)); }
        if !result? || !pause(cancel, period) { break; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "converter-watch-{}-{id}", std::process::id(),
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path.canonicalize().unwrap()),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Cannot create owned watch fixture: {error}"),
                }
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("Owned watch fixture cleanup failed");
        }
    }

    struct Running(WatchFolder);
    impl Drop for Running {
        fn drop(&mut self) {
            self.0.cancel();
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.0.progress().running {
                assert!(Instant::now() < deadline, "Watch fixture did not stop");
                thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn watch(root: &Path, recursive: bool) -> Running {
        Running(WatchFolder::start_with_timing(
            root.to_owned(), recursive, Duration::from_millis(10), Duration::from_millis(20),
        ).unwrap())
    }

    fn receive(watch: &WatchFolder) -> PathBuf {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(path) = watch.try_next() { return path; }
            assert!(watch.progress().error.is_none(), "{:?}", watch.progress());
            assert!(Instant::now() < deadline, "No stable watched input");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn tracker_requires_settling_and_suppresses_unchanged_failed_attempts() {
        let mut tracker = Tracker::default();
        let path = Path::new("input.mov");
        let now = Instant::now();
        let first = Fingerprint { length: 3, modified: SystemTime::UNIX_EPOCH };
        assert!(!tracker.observe(path, first, now, SETTLE).unwrap());
        assert!(!tracker.observe(path, first, now + Duration::from_secs(1), SETTLE).unwrap());
        let changed = Fingerprint { length: 4, ..first };
        assert!(!tracker.observe(path, changed, now + SETTLE, SETTLE).unwrap());
        assert!(tracker.observe(path, changed, now + SETTLE * 2, SETTLE).unwrap());
        assert!(!tracker.observe(path, changed, now + SETTLE * 3, SETTLE).unwrap());
        assert!(!tracker.observe(path, first, now + SETTLE * 4, SETTLE).unwrap());
        assert!(tracker.observe(path, first, now + SETTLE * 5, SETTLE).unwrap());
    }

    #[test]
    fn zero_length_and_tracking_limit_never_create_silent_admission() {
        let now = Instant::now();
        let fingerprint = Fingerprint { length: 0, modified: SystemTime::UNIX_EPOCH };
        let mut tracker = Tracker::default();
        assert!(!tracker.observe(Path::new("empty.mov"), fingerprint, now, SETTLE).unwrap());
        assert!(!tracker.observe(Path::new("empty.mov"), fingerprint, now + SETTLE, SETTLE).unwrap());
        for index in 1..MAX_TRACKED {
            tracker.observe(Path::new(&format!("{index}.mov")), fingerprint, now, SETTLE).unwrap();
        }
        assert!(tracker.observe(Path::new("overflow.mov"), fingerprint, now, SETTLE)
            .unwrap_err().contains("safety limit"));
        assert_eq!(tracker.files.len(), MAX_TRACKED);
    }

    #[test]
    fn discovers_existing_and_later_files_once_and_excludes_outputs_and_subfolders() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("nested")).unwrap();
        fs::write(fixture.0.join("nested/hidden.mov"), b"fixture").unwrap();
        fs::write(fixture.0.join("done.mov"), b"fixture").unwrap();
        fs::write(fixture.0.join("done-Converted.mp4"), b"existing output").unwrap();
        fs::write(fixture.0.join("generated-Converted.mp4"), b"output").unwrap();
        fs::write(fixture.0.join("notes.txt"), b"unrelated").unwrap();
        let existing = fixture.0.join("existing.mov");
        fs::write(&existing, b"fixture").unwrap();
        let running = watch(&fixture.0, false);
        assert_eq!(receive(&running.0), existing);
        let later = fixture.0.join("later.mov");
        fs::write(&later, b"fixture").unwrap();
        assert_eq!(receive(&running.0), later);
        thread::sleep(Duration::from_millis(100));
        assert!(matches!(running.0.try_next(), Err(TryRecvError::Empty)));
        assert_eq!(fs::read(fixture.0.join("done-Converted.mp4")).unwrap(), b"existing output");
        assert_eq!(fs::read(fixture.0.join("notes.txt")).unwrap(), b"unrelated");
        drop(running);
        let root = fixture.0.clone();
        drop(fixture);
        assert!(!root.exists());
    }

    #[test]
    fn recursive_scope_and_selection_identity_are_explicit() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("nested")).unwrap();
        let input = fixture.0.join("nested/input.mov");
        fs::write(&input, b"fixture").unwrap();
        let running = watch(&fixture.0, true);
        assert!(running.0.matches(Some(&fixture.0), true));
        assert!(!running.0.matches(Some(&fixture.0), false));
        assert!(!running.0.matches(None, true));
        assert_eq!(receive(&running.0), input);
    }

    #[test]
    fn full_candidate_channel_can_be_cancelled_without_a_consumer() {
        let fixture = Fixture::new();
        for index in 0..40 {
            fs::write(fixture.0.join(format!("{index}.mov")), b"fixture").unwrap();
        }
        let running = watch(&fixture.0, false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while running.0.progress().discovered < BUFFER {
            assert!(Instant::now() < deadline, "Candidate channel did not fill");
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(running.0.progress().discovered, BUFFER);
        drop(running);
    }

    #[test]
    fn unavailable_root_reports_failure_and_owned_cleanup_preserves_other_files() {
        let fixture = Fixture::new();
        let sentinel = fixture.0.join("unrelated.txt");
        fs::write(&sentinel, b"keep").unwrap();
        let running = watch(&fixture.0.join("missing"), false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while running.0.progress().running {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(running.0.progress().error.unwrap().contains("Cannot access"));
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
        drop(running);
        let root = fixture.0.clone();
        drop(fixture);
        assert!(!root.exists());
    }
}