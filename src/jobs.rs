use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::conversion::{
    destination_exists, duration_from_diagnostic, plan_conversion, ConversionPlan, PlanOutcome,
    ProgressSnapshot,
};
use crate::ffmpeg::VerifiedFfmpeg;
use crate::encoding::conversion_arguments;
use crate::gpu::GpuBrand;
use crate::output::TemporaryOutput;
use crate::platform::ContainedChild;
use crate::settings::ConversionSettings;

#[path = "job_work.rs"]
mod work;
pub(crate) use work::WorkProgressView;

#[cfg(all(test, windows))]
#[path = "nnedi_queue_tests.rs"]
mod nnedi_queue_tests;

pub const MAX_RETAINED_JOBS: usize = 256;
const MAX_LINE_BYTES: usize = 4096;
const MAX_LOG_BYTES: usize = 16 * 1024;
const MAX_LOG_LINES: usize = 64;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobPhase {
    Queued,
    Running,
    Completed,
    Skipped,
    Failed,
    Cancelled,
}

impl JobPhase {
    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Converting",
            Self::Completed => "Completed",
            Self::Skipped => "Skipped",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Clone, Debug)]
pub struct JobView {
    pub id: u64,
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub phase: JobPhase,
    pub detail: String,
    pub progress: ProgressSnapshot,
    pub duration: Option<Duration>,
    pub diagnostics: String,
    pub backend: Option < GpuBrand >,
    pub fallback_reason: Option < String >,
}

impl JobView {
    pub fn activity(&self) -> String {
        match self.backend {
            Some(brand) if self.phase == JobPhase::Running
                && self.progress.frame.unwrap_or(0) == 0 => {
                    format!("Starting GPU - {}", brand.label())
                }
            Some(brand) => format!("Using GPU - {}", brand.label()),
            None => "Using CPU".to_owned(),
        }
    }

    /// Only a safely finalized output is 100 percent complete.
    pub fn fraction(&self) -> Option<f32> {
        if self.phase == JobPhase::Completed {
            return Some(1.0);
        }
        if self.phase != JobPhase::Running {
            return None;
        }
        let duration = self.duration?.as_secs_f64();
        if duration <= 0.0 {
            return None;
        }
        Some((self.progress.output_time?.as_secs_f64() / duration).clamp(0.0, 0.99) as f32)
    }
}

struct Request {
    id: u64,
    input: PathBuf,
    settings: ConversionSettings,
    ffmpeg: VerifiedFfmpeg,
    epoch: u64,
    backends: Vec<GpuBrand>,
}

#[derive(Default)]
struct QueueState {
    next_id: u64,
    pending: VecDeque<Request>,
    jobs: VecDeque<JobView>,
    worker_error: Option<String>,
    work: Option<work::WorkState>,
}

struct Control {
    state: Mutex < QueueState >,
    wake: Condvar,
    epoch: AtomicU64,
    shutdown: AtomicBool,
    alive: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

type CommandFactory =
    Arc < dyn Fn(&VerifiedFfmpeg, &ConversionPlan, &Path, Option < GpuBrand >) -> Result<Command, String> + Send + Sync >;

type AudioPreparer = Arc<
    dyn Fn(&VerifiedFfmpeg, &Path, bool, &dyn Fn() -> bool)
        -> Result<crate::conversion_audio::PreparedAudio, String> + Send + Sync
>;

type SourcePreparer = Arc<
    dyn Fn(&VerifiedFfmpeg, &Path, &dyn Fn() -> bool)
        -> Result<crate::source_preparation::PreparedSource, String> + Send + Sync
>;

type StabilizationPreparer = Arc<
    dyn Fn(&VerifiedFfmpeg, &ConversionPlan, &crate::source_preparation::PreparedSource, &dyn Fn() -> bool, &dyn Fn(crate::process::ProbeProgress))
        -> Result<crate::stabilization::PreparedStabilization, String> + Send + Sync
>;

pub struct ConversionQueue {
    control: Arc<Control>,
    worker: Option<JoinHandle<()>>,
}

impl ConversionQueue {
    pub(crate) fn work_progress(&self) -> Option<WorkProgressView> {
        work::snapshot(&self.control)
    }

    pub fn new() -> Result<Self, String> {
        Self::start_with_services(Arc::new(|ffmpeg, plan, temporary, backend| {
            if !ffmpeg.path.is_absolute() {
                return Err("A verified absolute FFmpeg path is required".to_owned());
            }
            let command = ffmpeg.conversion_command(&conversion_arguments(plan, temporary, backend)?);
            Ok(command)
        }), Arc::new(crate::source_preparation::prepare), Arc::new(crate::stabilization::prepare),
            Arc::new(crate::conversion_audio::prepare))
    }

    #[cfg(test)]
    pub(crate) fn test_with_factory(
        factory: impl Fn(&VerifiedFfmpeg, &ConversionPlan, &Path) -> Result<Command, String>
            + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::start(Arc::new(move |ffmpeg, plan, temporary, _| factory(ffmpeg, plan, temporary)))
    }

    #[cfg(test)]
    fn start(factory: CommandFactory) -> Result<Self, String> {
        Self::start_with_preparer(factory, Arc::new(|_, _, _| {
            Ok(crate::source_preparation::PreparedSource::default())
        }))
    }

    #[cfg(test)]
    fn start_with_preparer(factory: CommandFactory, preparer: SourcePreparer) -> Result<Self, String> {
        Self::start_with_stabilizer(
            factory, preparer,
            Arc::new(|_, _, _, _, _| Ok(crate::stabilization::PreparedStabilization::default())),
        )
    }

    #[cfg(test)]
    fn start_with_stabilizer(
        factory: CommandFactory, preparer: SourcePreparer, stabilizer: StabilizationPreparer,
    ) -> Result<Self, String> {
        Self::start_with_services(factory, preparer, stabilizer,
            Arc::new(|_, _, _, _| Ok(crate::conversion_audio::PreparedAudio::default())))
    }

    fn start_with_services(
        factory: CommandFactory, preparer: SourcePreparer, stabilizer: StabilizationPreparer,
        audio_preparer: AudioPreparer,
    ) -> Result<Self, String> {
        let control = Arc::new(Control {
            state: Mutex::new(QueueState::default()),
            wake: Condvar::new(),
            epoch: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
            alive: AtomicBool::new(true),
        });
        let background = Arc::clone(&control);
        let worker = thread::Builder::new()
            .name("conversion-queue".to_owned())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    worker_loop(&background, &factory, &preparer, &stabilizer, &audio_preparer);
                }));
                background.alive.store(false, Ordering::SeqCst);
                if outcome.is_err() {
                    let mut state = lock(&background.state);
                    state.pending.clear();
                    state.worker_error = Some("Conversion worker stopped unexpectedly".to_owned());
                    for job in &mut state.jobs {
                        if !job.phase.is_terminal() {
                            job.phase = JobPhase::Failed;
                            job.detail = "Conversion worker stopped unexpectedly".to_owned();
                        }
                    }
                }
            })
            .map_err(|error| format!("Cannot start conversion worker: {error}"))?;
        Ok(Self { control, worker: Some(worker) })
    }

    /// Admission performs no filesystem or subprocess work. Settings and the
    /// verified executable are copied separately for every accepted input.
    pub fn enqueue(
        &self,
        inputs: Vec<PathBuf>,
        settings: &ConversionSettings,
        ffmpeg: &VerifiedFfmpeg,
    ) -> Result<usize, String> {
        self.enqueue_with_backend(inputs, settings, ffmpeg, None)
    }

    pub fn enqueue_with_backend(
        &self,
        inputs: Vec<PathBuf>,
        settings: &ConversionSettings,
        ffmpeg: &VerifiedFfmpeg,
        backend: Option<GpuBrand>,
    ) -> Result<usize, String> {
        let backends: Vec<_> = backend.into_iter().collect();
        self.enqueue_with_backends(inputs, settings, ffmpeg, &backends)
    }

    pub fn enqueue_with_backends(
        &self,
        inputs: Vec<PathBuf>,
        settings: &ConversionSettings,
        ffmpeg: &VerifiedFfmpeg,
        backends: &[GpuBrand],
    ) -> Result<usize, String> {
        // Snapshot only supplied validated candidates; normalize priority and duplicates.
        let backends: Vec<_> = GpuBrand::ALL.into_iter()
            .filter(|brand| settings.use_gpu && backends.contains(brand)).collect();
        if inputs.is_empty() {
            return Ok(0);
        }
        if inputs.len() > MAX_RETAINED_JOBS {
            return Err(format!("Add at most {MAX_RETAINED_JOBS} files at a time"));
        }
        let mut state = lock(&self.control.state);
        if self.control.shutdown.load(Ordering::SeqCst)
            || !self.control.alive.load(Ordering::SeqCst)
        {
            return Err("Conversion worker is not available".to_owned());
        }
        let live = state.jobs.iter().filter(|job| !job.phase.is_terminal()).count();
        if live + inputs.len() > MAX_RETAINED_JOBS {
            return Err("Conversion queue is full; wait for jobs to finish".to_owned());
        }
        while state.jobs.len() + inputs.len() > MAX_RETAINED_JOBS {
            let index = state.jobs.iter().position(|job| job.phase.is_terminal()).unwrap();
            state.jobs.remove(index);
        }
        let epoch = self.control.epoch.load(Ordering::SeqCst);
        let mut accepted = 0;
        for input in inputs {
            state.next_id = state.next_id.checked_add(1)
                .ok_or_else(|| "Conversion job identifiers exhausted".to_owned())?;
            let id = state.next_id;
            let duplicate = state.jobs.iter().any(|job| {
                job.input == input && !job.phase.is_terminal()
            });
            state.jobs.push_back(JobView {
                id,
                input: input.clone(),
                output: None,
                phase: if duplicate { JobPhase::Skipped } else { JobPhase::Queued },
                detail: if duplicate {
                    "Input is already queued or converting".to_owned()
                } else {
                    "Waiting; settings and FFmpeg selection are snapshotted".to_owned()
                },
                progress: ProgressSnapshot::default(),
                duration: None,
                diagnostics: String::new(),
                backend: None,
                fallback_reason: None,
            });
            if !duplicate {
                state.pending.push_back(Request {
                    id,
                    input,
                    settings: settings.clone(),
                    ffmpeg: ffmpeg.clone(),
                    epoch,
                    backends: backends.clone(),
                });
                accepted += 1;
            }
        }
        drop(state);
        self.control.wake.notify_one();
        Ok(accepted)
    }

    pub fn snapshot(&self) -> Vec<JobView> {
        lock(&self.control.state).jobs.iter().cloned().collect()
    }

    pub fn worker_error(&self) -> Option<String> {
        lock(&self.control.state).worker_error.clone()
    }

    pub fn remaining_capacity(&self) -> usize {
        let state = lock(&self.control.state);
        let live = state.jobs.iter().filter(|job| !job.phase.is_terminal()).count();
        MAX_RETAINED_JOBS.saturating_sub(live)
    }

    pub fn is_busy(&self) -> bool {
        lock(&self.control.state).jobs.iter().any(|job| !job.phase.is_terminal())
    }

    pub fn clear_finished(&self) {
        lock(&self.control.state).jobs.retain(|job| !job.phase.is_terminal());
    }

    /// Waiting work is cancelled immediately. The active process is stopped by
    /// the worker at its next polling checkpoint, before any output commit.
    pub fn cancel_all(&self) {
        self.control.epoch.fetch_add(1, Ordering::SeqCst);
        let mut state = lock(&self.control.state);
        state.pending.clear();
        for job in &mut state.jobs {
            if job.phase == JobPhase::Queued {
                job.phase = JobPhase::Cancelled;
                job.detail = "Cancelled before starting".to_owned();
            }
        }
        drop(state);
        self.control.wake.notify_all();
    }

    /// On application close, wait for owned process-tree cleanup and temporary
    /// output cleanup rather than leaving a detached encoder behind.
    pub fn shutdown(&mut self) {
        self.control.shutdown.store(true, Ordering::SeqCst);
        self.cancel_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for ConversionQueue {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn cancelled(control: &Control, request: &Request) -> bool {
    control.shutdown.load(Ordering::SeqCst)
        || control.epoch.load(Ordering::SeqCst) != request.epoch
}

fn update_job(control: &Control, id: u64, update: impl FnOnce(&mut JobView)) {
    if let Some(job) = lock(&control.state).jobs.iter_mut().find(|job| job.id == id) {
        update(job);
    }
}

enum Finish {
    Completed(PathBuf, String),
    Skipped(String),
    Cancelled,
}

fn worker_loop(
    control: &Control, factory: &CommandFactory, preparer: &SourcePreparer,
    stabilizer: &StabilizationPreparer, audio_preparer: &AudioPreparer,
) {
    loop {
        let request = {
            let mut state = lock(&control.state);
            while state.pending.is_empty() && !control.shutdown.load(Ordering::SeqCst) {
                state = control.wake.wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            if control.shutdown.load(Ordering::SeqCst) {
                return;
            }
            let request = state.pending.pop_front().unwrap();
            state.work = Some(work::WorkState::new(request.id, false));
            if let Some(job) = state.jobs.iter_mut().find(|job| job.id == request.id) {
                job.phase = JobPhase::Running;
                job.detail = "Preparing conversion".to_owned();
            }
            request
        };
        let result = run_job(control, &request, factory, preparer, stabilizer, audio_preparer);
        update_job(control, request.id, |job| {
            match result {
                Ok(Finish::Completed(output, source)) => {
                    job.phase = JobPhase::Completed;
                    job.output = Some(output);
                    job.detail = format!("Completed - {}{}", job.activity(),
                        if job.fallback_reason.is_some() { " after GPU fallback" } else { "" });
                    if !source.is_empty() {
                        job.detail.push_str("; ");
                        job.detail.push_str(&source);
                    }
                }
                Ok(Finish::Skipped(reason)) => {
                    job.phase = JobPhase::Skipped;
                    job.detail = reason;
                }
                Ok(Finish::Cancelled) => {
                    job.phase = JobPhase::Cancelled;
                    job.detail = "Cancelled; unfinished output removed".to_owned();
                }
                Err(error) => {
                    job.phase = JobPhase::Failed;
                    job.detail = request.settings.repair.describe_failure(&error)
                        .chars().take(4096).collect();
                }
            }
        });
    }
}

#[derive(Default)]
pub(crate) struct Capture {
    progress: ProgressSnapshot,
    duration: Option<Duration>,
    lines: VecDeque<String>,
    bytes: usize,
    filter_diagnostic: String,
}

impl Capture {
    pub(crate) fn snapshot(&self) -> (ProgressSnapshot, String) {
        let mut diagnostics = String::with_capacity(self.filter_diagnostic.len() + self.bytes);
        diagnostics.push_str(&self.filter_diagnostic);
        for line in &self.lines {
            diagnostics.push_str(line);
        }
        (self.progress.clone(), diagnostics)
    }

    fn line(&mut self, bytes: &[u8], truncated: bool, diagnostic: bool) {
        let text = String::from_utf8_lossy(bytes);
        if !diagnostic {
            if !truncated {
                self.progress.apply_line(&text);
            }
            return;
        }
        if let Some(duration) = duration_from_diagnostic(&text) {
            self.duration = Some(duration);
        }
        let mut text = text.into_owned();
        if truncated {
            text.push_str(" [line truncated]");
        }
        text.push('\n');
        self.bytes += text.len();
        self.lines.push_back(text);
        while self.bytes + self.filter_diagnostic.len() > MAX_LOG_BYTES
            || self.lines.len() + self.filter_diagnostic.lines().count() > MAX_LOG_LINES
        {
            if let Some(line) = self.lines.pop_front() {
                self.bytes -= line.len();
            }
        }
    }
}

/// Fixed-size reads and bounded line accumulation keep even newline-free output
/// bounded. Both streams continue draining after all retention limits are hit.
fn drain_lines(
    mut reader: impl Read,
    capture: &Mutex<Capture>,
    diagnostic: bool,
) -> Result<(), String> {
    let mut buffer = [0_u8; 4096];
    let mut line = Vec::with_capacity(MAX_LINE_BYTES);
    let mut truncated = false;
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("Cannot read encoder output: {error}")),
        };
        for byte in &buffer[..count] {
            if *byte == b'\n' {
                lock(capture).line(&line, truncated, diagnostic);
                line.clear();
                truncated = false;
            } else if line.len() < MAX_LINE_BYTES {
                line.push(*byte);
            } else {
                truncated = true;
            }
        }
    }
    if !line.is_empty() || truncated {
        lock(capture).line(&line, truncated, diagnostic);
    }
    Ok(())
}

pub(crate) fn start_reader(
    reader: impl Read + Send + 'static,
    capture: Arc<Mutex<Capture>>,
    diagnostic: bool,
) -> Result<Receiver<Result<(), String>>, String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name(if diagnostic { "encoder-diagnostics" } else { "encoder-progress" }.to_owned())
        .spawn(move || {
            let _ = sender.send(drain_lines(reader, &capture, diagnostic));
        })
        .map_err(|error| format!("Cannot start encoder pipe reader: {error}"))?;
    Ok(receiver)
}

fn publish_capture(control: &Control, id: u64, capture: &Mutex<Capture>) {
    let capture = lock(capture);
    let (progress, diagnostics) = capture.snapshot();
    let duration = capture.duration;
    drop(capture);
    work::encoding_progress(control, id, &progress, duration);
    update_job(control, id, |job| {
        job.progress = progress;
        job.duration = duration;
        job.diagnostics = diagnostics;
        job.detail = job.activity();
    });
}

pub(crate) fn finish_reader(
    receiver: Receiver<Result<(), String>>,
    deadline: Instant,
) -> Result<(), String> {
    receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|error| format!("Encoder pipe did not close cleanly: {error}"))?
}

/// Read the final command after source/deinterlacing composition, not a reconstruction
/// from settings. Current conversion commands use one video-filter argument.
/// Retain the last matching spelling, bound its UTF-8 bytes, escape controls,
/// and never include unrelated command arguments or execute anything here.
fn video_filter_diagnostic(command: &Command) -> String {
    let mut selected = None;
    let mut arguments = command.get_args();
    while let Some(flag) = arguments.next() {
        if flag == "-vf" || flag == "-filter:v" || flag == "-filter:v:0" {
            if let Some(value) = arguments.next() {
                selected = Some((flag, value));
            }
        }
    }
    let Some((flag, value)) = selected else {
        return String::new();
    };
    const TRUNCATION: &str = " [filter truncated]\n";
    const MIDDLE: &str = " [middle of filter omitted] ";
    let prefix = format!("Video filter argument ({}): ", flag.to_string_lossy());
    let full_limit = MAX_LINE_BYTES.saturating_sub(prefix.len() + 1);
    let excerpt_limit = MAX_LINE_BYTES.saturating_sub(prefix.len() + MIDDLE.len() + TRUNCATION.len());
    let head_limit = excerpt_limit / 2;
    let tail_limit = excerpt_limit - head_limit;
    let mut full = String::new();
    let mut head = String::new();
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut tail_bytes = 0;
    let mut truncated = false;
    let mut head_complete = false;
    let value = value.to_string_lossy();
    for character in value.chars() {
        let piece = if character.is_control() {
            character.escape_default().to_string()
        } else {
            character.to_string()
        };
        if !truncated {
            if full.len() + piece.len() <= full_limit {
                full.push_str(&piece);
            } else {
                truncated = true;
            }
        }
        if !head_complete {
            if head.len() + piece.len() <= head_limit {
                head.push_str(&piece);
            } else {
                head_complete = true;
            }
        }
        tail_bytes += piece.len();
        tail.push_back(piece);
        while tail_bytes > tail_limit {
            if let Some(removed) = tail.pop_front() {
                tail_bytes -= removed.len();
            } else {
                break;
            }
        }
    }
    let mut diagnostic = prefix;
    if truncated {
        diagnostic.push_str(&head);
        diagnostic.push_str(MIDDLE);
        for piece in tail {
            diagnostic.push_str(&piece);
        }
        diagnostic.push_str(TRUNCATION);
    } else {
        diagnostic.push_str(&full);
        diagnostic.push('\n');
    }
    diagnostic
}

fn gpu_failure_reason(brand: GpuBrand, error: &str, diagnostics: &str) -> String {
    // Preserve the terminal error, not just FFmpeg's input-metadata preamble.
    let tail: String = diagnostics.chars().rev().take(3072).collect();
    let tail: String = tail.chars().rev().collect();
    let error: String = error.chars().take(768).collect();
    format!("{} attempt failed: {error}\nDiagnostic tail:\n{tail}", brand.label())
}

fn retained_preparation_diagnostic(filter: &str, source: &str, stabilization: &str) -> String {
    const NOTICE: &str = "[preparation diagnostics truncated]\n";
    let byte_limit = MAX_LOG_BYTES / 2;
    let line_limit = MAX_LOG_LINES / 2;
    let mut retained = String::new();
    let mut lines = 0;
    for section in [filter, source, stabilization] {
        for line in section.lines() {
            if lines >= line_limit - 1 {
                retained.push_str(NOTICE);
                return retained;
            }
            if retained.len() + line.len() + 1 + NOTICE.len() > byte_limit {
                for character in line.chars() {
                    if retained.len() + character.len_utf8() + 1 + NOTICE.len() > byte_limit {
                        break;
                    }
                    retained.push(character);
                }
                retained.push('\n');
                retained.push_str(NOTICE);
                return retained;
            }
            retained.push_str(line);
            retained.push('\n');
            lines += 1;
        }
    }
    retained
}

fn run_job(
    control: &Control,
    request: &Request,
    factory: &CommandFactory,
    preparer: &SourcePreparer,
    stabilizer: &StabilizationPreparer, audio_preparer: &AudioPreparer,
) -> Result<Finish, String> {
    if cancelled(control, request) {
        return Ok(Finish::Cancelled);
    }
    let plan = match plan_conversion(&request.input, &request.settings)? {
        PlanOutcome::Ready(plan) => plan,
        PlanOutcome::Skipped { reason, .. } => {
            return Ok(Finish::Skipped(reason.label().to_owned()));
        }
    };
    if cancelled(control, request) {
        return Ok(Finish::Cancelled);
    }
    update_job(control, request.id, |job| {
        job.input = plan.input.clone();
        job.output = Some(plan.output.clone());
        job.detail = if plan.settings.repair.deinterlace_override.is_some() {
            "Validating selected forced deinterlacer"
        } else {
            "Inspecting source for progressive/interlaced field order"
        }.to_owned();
    });
    update_job(control, request.id, |job| {
        job.detail = "Inspecting and validating input audio streams".to_owned();
    });
    let audio = match audio_preparer(
        &request.ffmpeg, &plan.input, plan.settings.no_sound, &|| cancelled(control, request),
    ) {
        Ok(audio) => audio,
        Err(error) if cancelled(control, request) => {
            update_job(control, request.id, |job| {
                job.diagnostics = error.chars().take(4096).collect();
            });
            return Ok(Finish::Cancelled);
        }
        Err(error) => return Err(error),
    };
    update_job(control, request.id, |job| {
        job.detail = "Preparing source and conversion filters".to_owned();
    });
    let preparation = match plan.settings.repair.deinterlace_override {
        Some(field) if plan.settings.repair.forced_deinterlacer == crate::deinterlace::Method::AutoBwdif =>
            crate::deinterlace::prepare_automatic(
                &request.ffmpeg, &plan.input, Some(field), &|| cancelled(control, request),
            ),
        Some(crate::source_inspection::FieldOrder::TopFirst) => crate::deinterlace::prepare(
            &request.ffmpeg, plan.settings.repair.forced_deinterlacer,
            &|| cancelled(control, request),
        ),
        Some(_) => Err("Comparison deinterlacers support forced TFF only".to_owned()),
        None => preparer(
            &request.ffmpeg, &plan.input, &|| cancelled(control, request),
        ),
    };
    let source = match preparation {
        Ok(source) => source,
        Err(error) if cancelled(control, request) => {
            // Retain preparation/cleanup failures even when cancellation wins the phase.
            update_job(control, request.id, |job| {
                job.diagnostics = error.chars().take(4096).collect();
            });
            return Ok(Finish::Cancelled);
        }
        Err(error) => return Err(error),
    };
    let mut stabilization = crate::stabilization::PreparedStabilization::default();
    let result = (|| {
        if cancelled(control, request) {
            return Ok(Finish::Cancelled);
        }
        if plan.settings.repair.deshake {
            work::preparing_stabilization(control, request.id);
            update_job(control, request.id, |job| {
                job.detail = "Preparing stabilization; checking vid.stab and analyzing motion".to_owned();
            });
        }
        stabilization = match stabilizer(
            &request.ffmpeg, &plan, &source, &|| cancelled(control, request),
            &|update| work::analysis_progress(control, request.id, update),
        ) {
            Ok(prepared) => prepared,
            Err(error) if cancelled(control, request) => {
                update_job(control, request.id, |job| {
                    job.diagnostics = error.chars().take(4096).collect();
                });
                return Ok(Finish::Cancelled);
            }
            Err(error) => return Err(error),
        };
        let mut failures = Vec::new();
        for brand in request.backends.iter().copied() {
            match run_attempt(control, request, &plan, factory, Some(brand), &source, &stabilization, &audio) {
                Ok(result) => return Ok(result),
                Err(error) => {
                    if cancelled(control, request) {
                        return Ok(Finish::Cancelled);
                    }
                    let diagnostics = {
                        let state = lock(&control.state);
                        state.jobs.iter().find(|job| job.id == request.id)
                            .map(|job| job.diagnostics.clone()).unwrap_or_default()
                    };
                    failures.push(gpu_failure_reason(brand, &error, &diagnostics));
                    update_job(control, request.id, |job| {
                        job.fallback_reason = Some(failures.join("\n\n"));
                    });
                    if destination_exists(&plan.output)? {
                        return Err(format!(
                            "{error}; destination is occupied, so another GPU or CPU retry was not attempted",
                        ));
                    }
                }
            }
        }
        if cancelled(control, request) {
            return Ok(Finish::Cancelled);
        }
        run_attempt(control, request, &plan, factory, None, &source, &stabilization, &audio)
    })();
    // Motion files must close and disappear before the NNEDI directory is released.
    // Evaluate both cleanups even if the first one fails.
    let cleanup = [stabilization.cleanup(), source.cleanup()]
        .into_iter().filter_map(Result::err).collect::<Vec<_>>().join("; ");
    if !cleanup.is_empty() {
        return Err(match result {
            Ok(Finish::Completed(output, _)) => format!(
                "Conversion saved successfully to {} but {cleanup}", output.display(),
            ),
            Ok(Finish::Cancelled) => format!("Conversion cancelled; {cleanup}"),
            Ok(_) => cleanup,
            Err(error) => format!("{error}; {cleanup}"),
        });
    }
    result
}

fn run_attempt(
    control: &Control,
    request: &Request,
    plan: &ConversionPlan,
    factory: &CommandFactory,
    backend: Option<GpuBrand>,
    source: &crate::source_preparation::PreparedSource,
    stabilization: &crate::stabilization::PreparedStabilization,
    audio: &crate::conversion_audio::PreparedAudio,
) -> Result<Finish, String> {
    if cancelled(control, request) {
        return Ok(Finish::Cancelled);
    }
    update_job(control, request.id, |job| {
        job.backend = backend;
        job.progress = ProgressSnapshot::default();
        job.duration = None;
        job.diagnostics.clear();
        job.detail = job.activity();
    });
    work::encoding_started(control, request.id);
    let temporary = TemporaryOutput::reserve(&plan.output)?;
    let command = factory(&request.ffmpeg, plan, temporary.temporary_path(), backend)?;
    let command = audio.apply(command)?;
    let command = source.apply(command)?;
    let mut command = stabilization.apply(
        command, backend == Some(GpuBrand::Nvidia) && plan.settings.use_gpu,
    )?;
    let source_details = [audio.details(), source.details()].into_iter()
        .filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
    let filter_diagnostic = retained_preparation_diagnostic(
        &video_filter_diagnostic(&command), &source_details, stabilization.details(),
    );
    if !filter_diagnostic.is_empty() {
        update_job(control, request.id, |job| {
            job.diagnostics = filter_diagnostic.clone();
        });
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if cancelled(control, request) {
        return Ok(Finish::Cancelled);
    }
    let mut process = ContainedChild::spawn(command)
        .map_err(|error| format!("Cannot start contained encoder: {error}"))?;
    let stdout = process.child.stdout.take().ok_or("Encoder stdout pipe is missing")?;
    let stderr = process.child.stderr.take().ok_or("Encoder stderr pipe is missing")?;
    let capture = Arc::new(Mutex::new(Capture {
        filter_diagnostic,
        ..Capture::default()
    }));
    // Source evidence is already retained in the bounded preparation header.
    let stdout = start_reader(stdout, Arc::clone(&capture), false)?;
    let stderr = start_reader(stderr, Arc::clone(&capture), true)?;
    let status = loop {
        if cancelled(control, request) {
            break None;
        }
        if let Some(status) = process.child.try_wait()
            .map_err(|error| format!("Cannot monitor encoder: {error}"))?
        {
            break Some(status);
        }
        publish_capture(control, request.id, &capture);
        thread::sleep(POLL_INTERVAL);
    };
    // Kill descendants before waiting for EOF, including on a successful exit.
    process.stop_tree().map_err(|error| format!("Cannot clean up encoder: {error}"))?;
    drop(process);
    let deadline = Instant::now() + Duration::from_secs(3);
    let stdout_result = finish_reader(stdout, deadline);
    let stderr_result = finish_reader(stderr, deadline);
    publish_capture(control, request.id, &capture);
    if cancelled(control, request) || status.is_none() {
        return Ok(Finish::Cancelled);
    }
    stdout_result?;
    stderr_result?;
    let status = status.unwrap();
    if !status.success() {
        return Err(format!("Encoder failed ({status}); see bounded diagnostics"));
    }
    // progress=end is deliberately irrelevant to the success decision.
    if cancelled(control, request) {
        return Ok(Finish::Cancelled);
    }
    work::finalizing(control, request.id);
    temporary.finalize().map(|output| Finish::Completed(output, source.summary().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn final_video_filter_argument_is_logged_without_unrelated_command_arguments() {
        let repair = crate::repair::RepairSettings {
            deshake: true,
            ..Default::default()
        };
        let chain = crate::repair::filter_chain(
            &repair, crate::settings::OutputResolution::P720, true,
        ).unwrap();
        let filter = format!("nnedi=field=tf,{chain}");
        let mut command = Command::new("converter-filter-log-fixture-do-not-start");
        assert!(video_filter_diagnostic(&command).is_empty());
        command.args([
            "-i", "private-input.MTS", "-vf", "superseded-chain", "-filter:v:0",
        ]).arg(&filter).args([
            "-c:v", "h264_nvenc", "private-output.mp4",
        ]);
        let diagnostic = video_filter_diagnostic(&command);
        assert_eq!(diagnostic, format!("Video filter argument (-filter:v:0): {filter}\n"));
        assert!(diagnostic.contains("nnedi=field=tf"));
        assert!(diagnostic.contains("deshake=rx=16:ry=16"));
        assert!(diagnostic.contains("crop="));
        assert!(diagnostic.contains("scale_cuda="));
        for unrelated in [
            "private-input.MTS", "private-output.mp4", "h264_nvenc", "superseded-chain",
        ] {
            assert!(!diagnostic.contains(unrelated), "{unrelated}: {diagnostic}");
        }
    }

    #[test]
    fn long_filter_diagnostics_keep_deinterlacing_and_final_stabilization_resize_evidence() {
        let mut command = Command::new("converter-filter-log-fixture-do-not-start");
        command.arg("-vf").arg(format!(
            "format=yuv420p,idet,split=6;{},vidstabtransform=input=converter-stab-owned/motions.trf:smoothing=25:zoom=0:optzoom=1,scale=320:240",
            "metadata=mode=delete:key=bounded-fixture:value=undetermined,".repeat(200),
        ));
        let diagnostic = video_filter_diagnostic(&command);
        assert!(diagnostic.len() <= MAX_LINE_BYTES);
        assert!(diagnostic.contains("format=yuv420p,idet,split=6"));
        assert!(diagnostic.contains("vidstabtransform=input=converter-stab-owned/motions.trf"));
        assert!(diagnostic.contains(":smoothing=25:zoom=0:optzoom=1,"));
        assert!(diagnostic.contains("scale=320:240"));
        assert!(diagnostic.contains("[middle of filter omitted]"));
        assert!(diagnostic.ends_with(" [filter truncated]\n"));
        assert_eq!(diagnostic.lines().count(), 1);
    }

    #[test]
    fn video_filter_diagnostic_escapes_controls_and_bounds_unicode() {
        let mut command = Command::new("converter-filter-log-fixture-do-not-start");
        command.arg("-vf").arg(format!(
            "scale=320:240\n\r\t{}", "å".repeat(MAX_LINE_BYTES),
        ));
        let diagnostic = video_filter_diagnostic(&command);
        assert!(diagnostic.len() <= MAX_LINE_BYTES);
        assert_eq!(diagnostic.lines().count(), 1);
        assert!(diagnostic.contains("\\n\\r\\t"));
        assert!(!diagnostic.contains('\r'));
        assert!(!diagnostic.contains('\t'));
        assert!(diagnostic.ends_with(" [filter truncated]\n"));
        assert!(std::str::from_utf8(diagnostic.as_bytes()).is_ok());
    }

    #[test]
    fn pinned_preparation_evidence_survives_encoder_diagnostic_flood() {
        let header = retained_preparation_diagnostic(
            "Video filter argument (-vf): nnedi=weights=nnedi3_weights.bin,vidstabtransform=input=owned/motions.trf\n",
            "User-selected deinterlacing override: top field first.\nRuntime NNEDI weights: owned-runtime/nnedi3_weights.bin\nEmbedded payload SHA-256 fingerprint fixture\n",
            "Stabilization: vidstabdetect completed once\n",
        );
        let capture = Mutex::new(Capture {
            filter_diagnostic: header.clone(), ..Default::default()
        });
        let mut data = Vec::new();
        for index in 0..1000 {
            data.extend_from_slice(format!("ordinary encoder line {index}: {}\n", "x".repeat(200)).as_bytes());
        }
        data.extend_from_slice(b"ENCODER TERMINAL DIAGNOSTIC\n");
        drain_lines(Cursor::new(data), &capture, true).unwrap();
        let capture = lock(&capture);
        let (_, diagnostics) = capture.snapshot();
        assert!(diagnostics.starts_with(&header));
        assert!(diagnostics.contains("User-selected deinterlacing override:"));
        assert!(diagnostics.contains("\nRuntime NNEDI weights: owned-runtime/nnedi3_weights.bin\n"));
        assert!(diagnostics.contains("vidstabdetect completed once"));
        assert!(diagnostics.ends_with("ENCODER TERMINAL DIAGNOSTIC\n"));
        assert!(diagnostics.len() <= MAX_LOG_BYTES);
        assert!(diagnostics.lines().count() <= MAX_LOG_LINES);
        assert_eq!(capture.bytes + header.len(), diagnostics.len());
    }

    #[test]
    fn preparation_header_bounds_utf8_bytes_and_actual_lines_before_capture_retention() {
        for source in ["å".repeat(MAX_LOG_BYTES * 2), "source evidence\n".repeat(MAX_LOG_LINES * 4)] {
            let header = retained_preparation_diagnostic(
                "Video filter argument (-vf): original\n", &source, "stabilization evidence\n",
            );
            assert!(header.len() <= MAX_LOG_BYTES / 2);
            assert!(header.lines().count() <= MAX_LOG_LINES / 2);
            assert!(header.contains("[preparation diagnostics truncated]"));
            let capture = Mutex::new(Capture {
                filter_diagnostic: header.clone(), ..Default::default()
            });
            drain_lines(Cursor::new(b"terminal diagnostic\n".repeat(100)), &capture, true).unwrap();
            let capture = lock(&capture);
            let (_, diagnostics) = capture.snapshot();
            assert!(diagnostics.starts_with(&header));
            assert!(diagnostics.ends_with("terminal diagnostic\n"));
            assert!(diagnostics.len() <= MAX_LOG_BYTES);
            assert!(diagnostics.lines().count() <= MAX_LOG_LINES);
        }
    }

    #[test]
    fn pinned_video_filter_survives_diagnostic_flood_with_existing_total_bounds() {
        let repair = crate::repair::RepairSettings {
            deshake: true,
            ..Default::default()
        };
        let chain = crate::repair::filter_chain(
            &repair, crate::settings::OutputResolution::P720, true,
        ).unwrap();
        let mut command = Command::new("converter-filter-log-fixture-do-not-start");
        command.arg("-vf").arg(&chain);
        let filter_diagnostic = video_filter_diagnostic(&command);
        let capture = Mutex::new(Capture {
            filter_diagnostic: filter_diagnostic.clone(),
            ..Capture::default()
        });
        let mut data = Vec::new();
        for index in 0..1000 {
            data.extend_from_slice(format!(
                "ordinary diagnostic line {index}: {}\n", "x".repeat(200),
            ).as_bytes());
        }
        data.extend_from_slice(b"Duration: 00:00:10.00, start: 0\n");
        data.extend_from_slice(b"ENCODER TERMINAL DIAGNOSTIC\n");
        drain_lines(Cursor::new(data), &capture, true).unwrap();
        let capture = lock(&capture);
        let (_, diagnostics) = capture.snapshot();
        assert!(diagnostics.starts_with(&filter_diagnostic));
        assert!(diagnostics.ends_with("ENCODER TERMINAL DIAGNOSTIC\n"));
        assert!(diagnostics.len() <= MAX_LOG_BYTES);
        assert!(diagnostics.lines().count() <= MAX_LOG_LINES);
        assert_eq!(capture.duration, Some(Duration::from_secs(10)));
        assert_eq!(capture.bytes + filter_diagnostic.len(), diagnostics.len());
    }

    #[test]
    fn gpu_failure_summary_keeps_terminal_unicode_errors_and_is_bounded() {
        let diagnostics = format!("{}INTEL TERMINAL ERROR: device unavailable åäö", "input metadata ".repeat(2000));
        let reason = gpu_failure_reason(GpuBrand::Intel, "Encoder failed", &diagnostics);
        assert!(reason.starts_with("Intel attempt failed: Encoder failed"));
        assert!(reason.ends_with("INTEL TERMINAL ERROR: device unavailable åäö"));
        assert!(reason.chars().count() < 4096);
    }
    fn view(phase: JobPhase) -> JobView {
        JobView {
            id: 1,
            input: PathBuf::from("input.mov"),
            output: None,
            phase,
            detail: String::new(),
            progress: ProgressSnapshot {
                output_time: Some(Duration::from_secs(20)),
                stream_finished: true,
                ..ProgressSnapshot::default()
            },
            duration: Some(Duration::from_secs(10)),
            diagnostics: String::new(),
            backend: None,
            fallback_reason: None,
        }
    }

    #[test]
    fn progress_never_means_success_before_finalization() {
        assert_eq!(view(JobPhase::Running).fraction(), Some(0.99));
        assert_eq!(view(JobPhase::Completed).fraction(), Some(1.0));
        assert_eq!(view(JobPhase::Failed).fraction(), None);
        assert_eq!(view(JobPhase::Cancelled).fraction(), None);
        let mut unknown = view(JobPhase::Running);
        unknown.duration = None;
        assert_eq!(unknown.fraction(), None);
    }

    #[test]
    fn oversized_diagnostics_and_newline_free_output_are_bounded() {
        let capture = Mutex::new(Capture::default());
        let mut data = vec![b'x'; 500_000];
        data.push(b'\n');
        for _ in 0..1000 {
            data.extend_from_slice(b"ordinary diagnostic line\n");
        }
        data.extend_from_slice(b"Duration: 00:00:10.00, start: 0\n");
        drain_lines(Cursor::new(data), &capture, true).unwrap();
        let capture = lock(&capture);
        assert!(capture.bytes <= MAX_LOG_BYTES);
        assert!(capture.lines.len() <= MAX_LOG_LINES);
        assert_eq!(capture.duration, Some(Duration::from_secs(10)));
    }

    #[test]
    fn oversized_progress_lines_do_not_poison_later_records() {
        let capture = Mutex::new(Capture::default());
        let mut data = vec![b'x'; 500_000];
        data.extend_from_slice(b"\nframe=42\nout_time_us=2000000\nprogress=end\n");
        drain_lines(Cursor::new(data), &capture, false).unwrap();
        let capture = lock(&capture);
        assert_eq!(capture.progress.frame, Some(42));
        assert_eq!(capture.progress.output_time, Some(Duration::from_secs(2)));
        assert!(capture.progress.stream_finished);
        assert!(capture.lines.is_empty());
    }

    #[cfg(windows)]
    mod windows {
        use super::*;
        use std::fs::{self, OpenOptions};
        use std::io::Write;
        use std::sync::atomic::AtomicU64;

        const MODE: &str = "CONVERTER_ENCODER_FIXTURE";
        const TEMPORARY: &str = "CONVERTER_ENCODER_TEMPORARY";
        const DESTINATION: &str = "CONVERTER_ENCODER_DESTINATION";
        static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

        struct TestDirectory(PathBuf);

        impl TestDirectory {
            fn new() -> Self {
                let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
                let directory = std::env::temp_dir().join(format!(
                    "converter-jobs-{}-{sequence}", std::process::id(),
                ));
                fs::create_dir_all(&directory).unwrap();
                Self(directory.canonicalize().unwrap())
            }

            fn input(&self, name: &str) -> PathBuf {
                let input = self.0.join(format!("{name}.mov"));
                fs::write(&input, b"untouched original").unwrap();
                input
            }

            fn assert_no_temporaries(&self) {
                assert!(fs::read_dir(&self.0).unwrap().all(|entry| {
                    !crate::conversion::is_internal_temporary(&entry.unwrap().path())
                }));
            }
        }

        impl Drop for TestDirectory {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        fn verified() -> VerifiedFfmpeg {
            let path = std::env::current_exe().unwrap();
            let version = "controlled fixture, not FFmpeg".to_owned();
            VerifiedFfmpeg {
                path,
                version,
                video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode,
            }
        }

        fn queue() -> ConversionQueue {
            ConversionQueue::start(Arc::new(|_, plan, temporary, _| {
                let mut command = Command::new(std::env::current_exe().unwrap());
                command
                    .args(["--exact", "jobs::tests::windows::encoder_fixture", "--nocapture"])
                    .env(MODE, plan.input.file_stem().unwrap())
                    .env(TEMPORARY, temporary)
                    .env(DESTINATION, &plan.output);
                Ok(command)
            })).unwrap()
        }

        fn wait_for(queue: &ConversionQueue, predicate: impl Fn(&[JobView]) -> bool) -> Vec<JobView> {
            // This is a completion bound, not a performance assertion. Concurrent
            // generated-media tests also compete for subprocess startup time.
            let deadline = Instant::now() + Duration::from_secs(40);
            loop {
                let jobs = queue.snapshot();
                if predicate(&jobs) {
                    return jobs;
                }
                assert!(Instant::now() < deadline, "Worker timed out: {jobs:?}");
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn finished(queue: &ConversionQueue, count: usize) -> Vec<JobView> {
            wait_for(queue, |jobs| {
                jobs.len() == count && jobs.iter().all(|job| job.phase.is_terminal())
            })
        }

        fn structural_fixture() -> Vec<u8> {
            let mut bytes = Vec::new();
            for (kind, payload) in [
                (b"ftyp", b"isom0000".as_slice()),
                (b"moov", b"x".as_slice()),
                (b"mdat", b"x".as_slice()),
            ] {
                bytes.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
                bytes.extend_from_slice(kind);
                bytes.extend_from_slice(payload);
            }
            bytes
        }

        #[test]
        fn encoder_fixture() {
            let Ok(mode) = std::env::var(MODE) else { return };
            let temporary = PathBuf::from(std::env::var_os(TEMPORARY).unwrap());
            let destination = PathBuf::from(std::env::var_os(DESTINATION).unwrap());
            if mode == "large" {
                std::io::stderr().write_all(&vec![b'E'; 300_000]).unwrap();
                eprintln!();
                for _ in 0..1000 {
                    eprintln!("fixture diagnostic line");
                }
                std::io::stdout().write_all(&vec![b'P'; 300_000]).unwrap();
                println!();
            }
            fs::write(&temporary, structural_fixture()).unwrap();
            eprintln!("Duration: 00:00:10.00, start: 0");
            println!("frame=1");
            println!("out_time_us=5000000");
            std::io::stdout().flush().unwrap();
            if mode == "hang" {
                thread::sleep(Duration::from_secs(30));
                return;
            }
            // An exclusive marker detects overlapping fixture encoders.
            let active = temporary.parent().unwrap().join("fixture-active");
            let marker = OpenOptions::new().write(true).create_new(true).open(&active).unwrap();
            thread::sleep(Duration::from_millis(60));
            drop(marker);
            fs::remove_file(active).unwrap();
            if mode == "race" {
                fs::write(destination, b"another writer wins").unwrap();
            }
            if mode == "invalid" {
                fs::write(&temporary, b"not an MP4").unwrap();
            }
            println!("out_time_us=10000000");
            println!("progress=end");
            std::io::stdout().flush().unwrap();
            if mode == "failure" {
                eprintln!("intentional failure after progress=end");
                std::process::exit(7);
            }
        }

        #[test]
        fn jobs_run_sequentially_and_preserve_originals() {
            let directory = TestDirectory::new();
            let first = directory.input("first");
            let second = directory.input("second");
            let queue = queue();
            assert_eq!(queue.enqueue(
                vec![first.clone(), second.clone()], &ConversionSettings::default(), &verified(),
            ).unwrap(), 2);
            let jobs = finished(&queue, 2);
            assert!(jobs.iter().all(|job| job.phase == JobPhase::Completed), "{jobs:?}");
            assert_eq!(jobs[0].input, first);
            assert_eq!(jobs[1].input, second);
            for job in &jobs {
                assert_eq!(fs::read(&job.input).unwrap(), b"untouched original");
                assert!(job.output.as_ref().unwrap().is_file());
                assert_eq!(job.fraction(), Some(1.0));
            }
            directory.assert_no_temporaries();
        }

        #[test]
        fn unsuccessful_exit_after_progress_end_cannot_finalize_output() {
            let directory = TestDirectory::new();
            let input = directory.input("failure");
            let queue = queue();
            queue.enqueue(vec![input.clone()], &ConversionSettings::default(), &verified()).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Failed);
            assert!(jobs[0].progress.stream_finished);
            assert!(jobs[0].diagnostics.contains("intentional failure"));
            assert!(!crate::conversion::converted_output_path(&input).unwrap().exists());
            directory.assert_no_temporaries();
        }

        #[test]
        fn successful_exit_with_invalid_output_still_fails() {
            let directory = TestDirectory::new();
            let input = directory.input("invalid");
            let queue = queue();
            queue.enqueue(vec![input], &ConversionSettings::default(), &verified()).unwrap();
            assert_eq!(finished(&queue, 1)[0].phase, JobPhase::Failed);
            directory.assert_no_temporaries();
        }

        #[test]
        fn cancelling_stops_active_and_waiting_jobs_without_finalizing() {
            let directory = TestDirectory::new();
            let queue = queue();
            queue.enqueue(
                vec![directory.input("hang"), directory.input("waiting")],
                &ConversionSettings::default(), &verified(),
            ).unwrap();
            wait_for(&queue, |jobs| jobs[0].progress.frame == Some(1));
            queue.cancel_all();
            let jobs = finished(&queue, 2);
            assert!(jobs.iter().all(|job| job.phase == JobPhase::Cancelled));
            assert!(jobs.iter().all(|job| job.output.as_ref().is_none_or(|path| !path.exists())));
            directory.assert_no_temporaries();
            queue.enqueue(
                vec![directory.input("after-cancel")], &ConversionSettings::default(), &verified(),
            ).unwrap();
            assert_eq!(finished(&queue, 3)[2].phase, JobPhase::Completed);
        }

        #[test]
        fn shutdown_cleans_active_output_and_rejects_new_work() {
            let directory = TestDirectory::new();
            let mut queue = queue();
            let input = directory.input("hang");
            queue.enqueue(vec![input.clone()], &ConversionSettings::default(), &verified()).unwrap();
            wait_for(&queue, |jobs| jobs[0].progress.frame == Some(1));
            queue.shutdown();
            assert_eq!(queue.snapshot()[0].phase, JobPhase::Cancelled);
            assert!(queue.enqueue(vec![input], &ConversionSettings::default(), &verified()).is_err());
            directory.assert_no_temporaries();
        }

        #[test]
        fn diagnostic_flood_does_not_block_progress_or_success() {
            let directory = TestDirectory::new();
            let queue = queue();
            queue.enqueue(
                vec![directory.input("large")], &ConversionSettings::default(), &verified(),
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Completed, "{jobs:?}");
            assert!(jobs[0].diagnostics.len() <= MAX_LOG_BYTES);
            assert_eq!(jobs[0].progress.frame, Some(1));
            assert_eq!(jobs[0].duration, Some(Duration::from_secs(10)));
        }

        #[test]
        fn duplicate_pending_inputs_do_not_launch_twice() {
            let directory = TestDirectory::new();
            let input = directory.input("success");
            let queue = queue();
            assert_eq!(queue.enqueue(
                vec![input.clone(), input], &ConversionSettings::default(), &verified(),
            ).unwrap(), 1);
            let jobs = finished(&queue, 2);
            assert_eq!(jobs[0].phase, JobPhase::Completed);
            assert_eq!(jobs[1].phase, JobPhase::Skipped);
        }

        #[test]
        fn existing_outputs_are_skipped_and_racing_outputs_are_not_replaced() {
            let directory = TestDirectory::new();
            let input = directory.input("exists");
            let output = crate::conversion::converted_output_path(&input).unwrap();
            fs::write(&output, b"existing output").unwrap();
            let queue = queue();
            queue.enqueue(
                vec![input, directory.input("race")], &ConversionSettings::default(), &verified(),
            ).unwrap();
            let jobs = finished(&queue, 2);
            assert_eq!(jobs[0].phase, JobPhase::Skipped);
            assert_eq!(jobs[1].phase, JobPhase::Failed);
            assert_eq!(fs::read(output).unwrap(), b"existing output");
            assert_eq!(
                fs::read(jobs[1].output.as_ref().unwrap()).unwrap(), b"another writer wins",
            );
            directory.assert_no_temporaries();
        }

        #[test]
        fn admission_is_bounded_and_clearing_history_preserves_pending_work() {
            let directory = TestDirectory::new();
            let queue = queue();
            assert!(queue.enqueue(
                vec![PathBuf::from("unused.mov"); MAX_RETAINED_JOBS + 1],
                &ConversionSettings::default(), &verified(),
            ).is_err());
            assert!(queue.snapshot().is_empty());
            queue.enqueue(
                vec![directory.input("success")], &ConversionSettings::default(), &verified(),
            ).unwrap();
            finished(&queue, 1);
            queue.enqueue(
                vec![directory.input("hang"), directory.input("waiting")],
                &ConversionSettings::default(), &verified(),
            ).unwrap();
            wait_for(&queue, |jobs| jobs[1].progress.frame == Some(1));
            queue.clear_finished();
            let jobs = queue.snapshot();
            assert_eq!(jobs.len(), 2);
            assert_eq!(jobs[0].phase, JobPhase::Running);
            assert_eq!(jobs[1].phase, JobPhase::Queued);
            queue.cancel_all();
            finished(&queue, 2);
        }

        #[test]
        fn settings_and_executable_are_snapshotted_for_waiting_work() {
            let directory = TestDirectory::new();
            let selected = verified();
            let expected_path = selected.path.clone();
            let queue = ConversionQueue::start(Arc::new(move |ffmpeg, plan, _, _| {
                assert_eq!(ffmpeg.path, expected_path);
                assert!(plan.settings.no_sound);
                assert_eq!(plan.settings.output_format, crate::settings::OutputFormat::Hevc);
                Err("snapshot fixture reached".to_owned())
            })).unwrap();
            let mut settings = ConversionSettings::default();
            settings.no_sound = true;
            settings.output_format = crate::settings::OutputFormat::Hevc;
            let mut selected = selected;
            queue.enqueue(vec![directory.input("snapshot")], &settings, &selected).unwrap();
            settings.no_sound = false;
            settings.output_format = crate::settings::OutputFormat::Av1;
            selected.path = PathBuf::from("changed-after-enqueue.exe");
            assert!(!settings.no_sound);
            assert_ne!(selected.path, verified().path);
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].detail, "snapshot fixture reached");
        }

        type AttemptLog = Arc < Mutex < Vec < (Option < GpuBrand >, PathBuf) > > >;

        fn backend_queue(gpu_mode: &'static str, cpu_mode: &'static str) -> (ConversionQueue, AttemptLog) {
            let attempts: AttemptLog = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&attempts);
            let queue = ConversionQueue::start(Arc::new(move |_, plan, temporary, backend| {
                lock(&captured).push((backend, temporary.to_owned()));
                let mode = if backend.is_some() { gpu_mode } else { cpu_mode };
                let mut command = Command::new(std::env::current_exe().unwrap());
                command
                    .args(["--exact", "jobs::tests::windows::encoder_fixture", "--nocapture"])
                    .env(MODE, mode)
                    .env(TEMPORARY, temporary)
                    .env(DESTINATION, &plan.output);
                Ok(command)
            })).unwrap();
            (queue, attempts)
        }

        fn chain_queue(success: Option<GpuBrand>, hang: bool) -> (ConversionQueue, AttemptLog) {
            let attempts: AttemptLog = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&attempts);
            let queue = ConversionQueue::start(Arc::new(move |_, plan, temporary, backend| {
                lock(&captured).push((backend, temporary.to_owned()));
                let mode = if hang && backend.is_some() {
                    "hang"
                } else if backend.is_none() || backend == success {
                    "success"
                } else {
                    "failure"
                };
                let mut command = Command::new(std::env::current_exe().unwrap());
                command
                    .args(["--exact", "jobs::tests::windows::encoder_fixture", "--nocapture"])
                    .env(MODE, mode)
                    .env(TEMPORARY, temporary)
                    .env(DESTINATION, &plan.output);
                Ok(command)
            })).unwrap();
            (queue, attempts)
        }

        #[test]
        fn all_validated_gpus_are_tried_in_priority_order_before_cpu() {
            let directory = TestDirectory::new();
            let input = directory.input("chain-cpu");
            let (queue, attempts) = chain_queue(None, false);
            queue.enqueue_with_backends(
                vec![input.clone()], &ConversionSettings::default(), &verified(),
                &[GpuBrand::Intel, GpuBrand::Nvidia, GpuBrand::Amd, GpuBrand::Nvidia],
            ).unwrap();
            // Four fixture subprocesses run sequentially while the suite runs in parallel.
            let deadline = Instant::now() + Duration::from_secs(40);
            let jobs = loop {
                let snapshot = queue.snapshot();
                if snapshot.len() == 1 && snapshot.iter().all(|job| job.phase.is_terminal()) {
                    break snapshot;
                }
                assert!(Instant::now() < deadline, "Four-attempt worker timed out: {snapshot:?}");
                thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(jobs[0].phase, JobPhase::Completed, "{jobs:?}");
            assert_eq!(jobs[0].backend, None);
            let reason = jobs[0].fallback_reason.as_ref().unwrap();
            for brand in GpuBrand::ALL {
                assert!(reason.contains(brand.label()), "{reason}");
            }
            let attempts = lock(&attempts);
            let actual: Vec<_> = attempts.iter().map(|attempt| attempt.0).collect();
            assert_eq!(actual, vec![
                Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel), None,
            ]);
            for (index, (_, temporary)) in attempts.iter().enumerate() {
                assert!(!temporary.exists());
                assert!(attempts[..index].iter().all(|previous| previous.1 != *temporary));
            }
            assert_eq!(fs::read(input).unwrap(), b"untouched original");
            directory.assert_no_temporaries();
        }

        #[test]
        fn successful_gpu_stops_the_chain_without_starting_lower_priority_backends() {
            for success in GpuBrand::ALL {
                let directory = TestDirectory::new();
                let (queue, attempts) = chain_queue(Some(success), false);
                queue.enqueue_with_backends(
                    vec![directory.input("chain-gpu")], &ConversionSettings::default(),
                    &verified(), &GpuBrand::ALL,
                ).unwrap();
                let jobs = finished(&queue, 1);
                assert_eq!(jobs[0].phase, JobPhase::Completed, "{jobs:?}");
                assert_eq!(jobs[0].backend, Some(success));
                let actual: Vec<_> = lock(&attempts).iter().map(|attempt| attempt.0).collect();
                let expected: Vec<_> = GpuBrand::ALL.into_iter()
                    .take_while(|brand| *brand != success)
                    .chain(std::iter::once(success)).map(Some).collect();
                assert_eq!(actual, expected);
                directory.assert_no_temporaries();
            }
        }

        #[test]
        fn unavailable_candidates_are_not_invented_and_gpu_off_forces_cpu() {
            for enabled in [true, false] {
                let directory = TestDirectory::new();
                let (queue, attempts) = chain_queue(Some(GpuBrand::Intel), false);
                let mut settings = ConversionSettings::default();
                settings.use_gpu = enabled;
                let mut candidates = vec![GpuBrand::Intel];
                queue.enqueue_with_backends(
                    vec![directory.input("chain-subset")], &settings, &verified(), &candidates,
                ).unwrap();
                candidates.clear();
                settings.use_gpu = !enabled;
                let jobs = finished(&queue, 1);
                assert_eq!(jobs[0].phase, JobPhase::Completed, "{jobs:?}");
                let expected = if enabled { Some(GpuBrand::Intel) } else { None };
                assert_eq!(jobs[0].backend, expected);
                let actual: Vec<_> = lock(&attempts).iter().map(|attempt| attempt.0).collect();
                assert_eq!(actual, vec![expected]);
            }
        }

        #[test]
        fn cancellation_does_not_advance_to_another_gpu_or_cpu() {
            let directory = TestDirectory::new();
            let (queue, attempts) = chain_queue(None, true);
            queue.enqueue_with_backends(
                vec![directory.input("chain-cancel")], &ConversionSettings::default(),
                &verified(), &GpuBrand::ALL,
            ).unwrap();
            wait_for(&queue, |jobs| jobs[0].progress.frame == Some(1));
            queue.cancel_all();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Cancelled);
            assert_eq!(lock(&attempts).len(), 1);
            directory.assert_no_temporaries();
        }

        #[test]
        fn occupied_destination_does_not_advance_the_gpu_chain() {
            let directory = TestDirectory::new();
            let attempts: AttemptLog = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&attempts);
            let queue = ConversionQueue::start(Arc::new(move |_, plan, temporary, backend| {
                lock(&captured).push((backend, temporary.to_owned()));
                let mut command = Command::new(std::env::current_exe().unwrap());
                command
                    .args(["--exact", "jobs::tests::windows::encoder_fixture", "--nocapture"])
                    .env(MODE, "race")
                    .env(TEMPORARY, temporary)
                    .env(DESTINATION, &plan.output);
                Ok(command)
            })).unwrap();
            queue.enqueue_with_backends(
                vec![directory.input("chain-race")], &ConversionSettings::default(),
                &verified(), &GpuBrand::ALL,
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Failed);
            assert_eq!(lock(&attempts).len(), 1);
            assert_eq!(fs::read(jobs[0].output.as_ref().unwrap()).unwrap(), b"another writer wins");
            directory.assert_no_temporaries();
        }

        #[test]
        fn failed_gpu_attempt_retries_cpu_once_with_a_new_temporary_and_truthful_status() {
            let directory = TestDirectory::new();
            let input = directory.input("fallback");
            let (queue, attempts) = backend_queue("failure", "success");
            queue.enqueue_with_backend(
                vec![input.clone()], &ConversionSettings::default(), &verified(), Some(GpuBrand::Nvidia),
            ).unwrap();
            let jobs = finished(&queue, 1);
            let job = &jobs[0];
            assert_eq!(job.phase, JobPhase::Completed, "{jobs:?}");
            assert_eq!(job.backend, None);
            assert!(job.detail.contains("Using CPU"));
            assert!(!job.detail.contains("Using GPU"));
            let reason = job.fallback_reason.as_ref().unwrap();
            assert!(reason.contains("NVIDIA"));
            assert!(reason.contains("intentional failure"));
            let attempts = lock(&attempts);
            assert_eq!(attempts.len(), 2);
            assert_eq!(attempts[0].0, Some(GpuBrand::Nvidia));
            assert_eq!(attempts[1].0, None);
            assert_ne!(attempts[0].1, attempts[1].1);
            assert!(attempts.iter().all(|(_, temporary)| !temporary.exists()));
            assert_eq!(fs::read(input).unwrap(), b"untouched original");
            directory.assert_no_temporaries();
        }

        #[test]
        fn codec_snapshot_survives_gpu_failure_and_cpu_retry_with_fresh_output() {
            use crate::conversion_profiles::{cpu_encoder, gpu_encoder};
            use crate::settings::OutputFormat;
            for format in [OutputFormat::Hevc, OutputFormat::Av1] {
                let directory = TestDirectory::new();
                let input = directory.input("codec-fallback");
                let attempts = Arc::new(Mutex::new(Vec::new()));
                let captured = Arc::clone(&attempts);
                let queue = ConversionQueue::start(Arc::new(move |_, plan, temporary, backend| {
                    let arguments = conversion_arguments(plan, temporary, backend)?;
                    let expected = backend.map(|brand| gpu_encoder(format, brand))
                        .unwrap_or_else(|| cpu_encoder(format));
                    assert_eq!(plan.settings.output_format, format);
                    assert!(arguments.windows(2).any(|pair| {
                        pair[0] == "-c:v" && pair[1] == expected
                    }));
                    assert!(arguments.windows(2).any(|pair| {
                        pair[0] == if backend.is_some() { "-qp" } else { "-crf" }
                            && pair[1] == crate::settings::conversion_controls::quality_range(format).maximum.to_string().as_str()
                    }));
                    lock(&captured).push((plan.settings.output_format, backend, temporary.to_owned()));
                    let mut command = Command::new(std::env::current_exe().unwrap());
                    command.args(["--exact", "jobs::tests::windows::encoder_fixture", "--nocapture"])
                        .env(MODE, if backend.is_some() { "failure" } else { "success" })
                        .env(TEMPORARY, temporary)
                        .env(DESTINATION, &plan.output);
                    Ok(command)
                })).unwrap();
                let mut settings = ConversionSettings::default();
                settings.output_format = format;
                settings.controls = crate::settings::conversion_controls::LinkedControls::for_scenario(format, Some(GpuBrand::Nvidia));
                settings.controls.set_quality_crf(crate::settings::conversion_controls::quality_range(format).maximum);
                queue.enqueue_with_backend(
                    vec![input.clone()], &settings, &verified(), Some(GpuBrand::Nvidia),
                ).unwrap();
                settings.output_format = OutputFormat::H264;
                settings.controls.synchronize_scenario(OutputFormat::H264, Some(GpuBrand::Nvidia));
                settings.controls.set_quality_crf(20);
                let jobs = finished(&queue, 1);
                assert_eq!(jobs[0].phase, JobPhase::Completed, "{jobs:?}");
                assert_eq!(jobs[0].backend, None);
                assert!(jobs[0].detail.contains("Using CPU"));
                assert_eq!(jobs[0].activity(), "Using CPU");
                assert!(jobs[0].fallback_reason.as_ref().unwrap().contains("NVIDIA"));
                let attempts = lock(&attempts);
                assert_eq!(attempts.len(), 2);
                assert_eq!(attempts[0].0, format);
                assert_eq!(attempts[1].0, format);
                assert_eq!(attempts[0].1, Some(GpuBrand::Nvidia));
                assert_eq!(attempts[1].1, None);
                assert_ne!(attempts[0].2, attempts[1].2);
                assert!(attempts.iter().all(|(_, _, path)| !path.exists()));
                assert_eq!(fs::read(input).unwrap(), b"untouched original");
                directory.assert_no_temporaries();
            }
        }

        #[test]
        fn successful_gpu_fixture_reports_only_its_actual_selected_brand() {
            let directory = TestDirectory::new();
            let (queue, attempts) = backend_queue("success", "failure");
            queue.enqueue_with_backend(
                vec![directory.input("gpu-success")], &ConversionSettings::default(),
                &verified(), Some(GpuBrand::Amd),
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Completed);
            assert_eq!(jobs[0].backend, Some(GpuBrand::Amd));
            assert!(jobs[0].detail.contains("Using GPU - AMD"));
            assert!(!jobs[0].detail.contains("NVIDIA"));
            assert!(jobs[0].fallback_reason.is_none());
            assert_eq!(lock(&attempts).len(), 1);
        }

        #[test]
        fn disabling_gpu_prevents_a_snapshotted_gpu_attempt() {
            let directory = TestDirectory::new();
            let (queue, attempts) = backend_queue("failure", "success");
            let mut settings = ConversionSettings::default();
            settings.use_gpu = false;
            queue.enqueue_with_backend(
                vec![directory.input("cpu-only")], &settings, &verified(), Some(GpuBrand::Intel),
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Completed);
            assert_eq!(jobs[0].backend, None);
            assert!(jobs[0].fallback_reason.is_none());
            assert_eq!(lock(&attempts).len(), 1);
            assert_eq!(lock(&attempts)[0].0, None);
        }

        #[test]
        fn cancelling_a_gpu_attempt_never_starts_cpu_fallback() {
            let directory = TestDirectory::new();
            let (queue, attempts) = backend_queue("hang", "success");
            queue.enqueue_with_backend(
                vec![directory.input("gpu-cancel")], &ConversionSettings::default(),
                &verified(), Some(GpuBrand::Nvidia),
            ).unwrap();
            wait_for(&queue, |jobs| jobs[0].progress.frame == Some(1));
            queue.cancel_all();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Cancelled);
            assert_eq!(lock(&attempts).len(), 1);
            assert!(jobs[0].fallback_reason.is_none());
            directory.assert_no_temporaries();
        }

        #[test]
        fn a_racing_output_blocks_gpu_finalization_without_triggering_cpu_overwrite_retry() {
            let directory = TestDirectory::new();
            let (queue, attempts) = backend_queue("race", "success");
            queue.enqueue_with_backend(
                vec![directory.input("gpu-race")], &ConversionSettings::default(),
                &verified(), Some(GpuBrand::Intel),
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Failed);
            assert!(jobs[0].detail.contains("CPU retry was not attempted"));
            assert_eq!(lock(&attempts).len(), 1);
            assert_eq!(
                fs::read(jobs[0].output.as_ref().unwrap()).unwrap(), b"another writer wins",
            );
            directory.assert_no_temporaries();
        }

        #[test]
        fn failing_both_gpu_and_cpu_attempts_retains_the_gpu_cause_without_a_completed_output() {
            let directory = TestDirectory::new();
            let input = directory.input("both-fail");
            let (queue, attempts) = backend_queue("failure", "failure");
            queue.enqueue_with_backend(
                vec![input.clone()], &ConversionSettings::default(),
                &verified(), Some(GpuBrand::Nvidia),
            ).unwrap();
            let jobs = finished(&queue, 1);
            assert_eq!(jobs[0].phase, JobPhase::Failed);
            assert_eq!(jobs[0].backend, None);
            assert!(jobs[0].fallback_reason.as_ref().unwrap().contains("NVIDIA"));
            assert_eq!(lock(&attempts).len(), 2);
            assert!(!crate::conversion::converted_output_path(&input).unwrap().exists());
            directory.assert_no_temporaries();
        }

        /// This Windows project explicitly expects the user's supplied root-level
        /// FFmpeg. Do not skip silently: success must prove actual media decoding.
        #[test]
        fn supplied_ffmpeg_cpu_conversion_and_decode_smoke() {
            use crate::process::run_bounded;

            let directory = TestDirectory::new();
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe");
            assert!(path.is_file(), "Place the supplied ffmpeg.exe in the project root for the media smoke test");
            let path = path.canonicalize().unwrap();
            let mut version_command = Command::new(&path);
            version_command.arg("-version");
            let version_output = run_bounded(version_command, Duration::from_secs(10)).unwrap();
            assert!(version_output.status.success());
            assert!(version_output.stdout.text.to_ascii_lowercase().contains("ffmpeg version"));
            let version = version_output.stdout.text.lines().next().unwrap().to_owned();
            let video_sync = crate::ffmpeg_compat::detect_video_sync(&path).unwrap();
            let selected = VerifiedFfmpeg { path, version, video_sync };

            let input = directory.0.join("real sample with sound.mkv");
            let mut generate = Command::new(&selected.path);
            generate.args([
                "-hide_banner", "-nostdin", "-v", "error",
                "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=12:duration=0.5",
                "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=0.5",
                "-map", "0:v:0", "-map", "1:a:0", "-t", "0.5",
                "-c:v", "ffv1", "-c:a", "pcm_s16le", "-f", "matroska", "-n",
            ]).arg(&input);
            let generated = run_bounded(generate, Duration::from_secs(20)).unwrap();
            assert!(generated.status.success(), "{}", generated.stderr.text);
            let original = fs::read(&input).unwrap();
            let silent_input = directory.0.join("real sample without sound.mkv");
            fs::copy(&input, &silent_input).unwrap();

            let queue = ConversionQueue::new().unwrap();
            let mut settings = ConversionSettings::default();
            settings.use_gpu = false;
            queue.enqueue(vec![input.clone()], &settings, &selected).unwrap();
            settings.no_sound = true;
            settings.resolution = crate::settings::OutputResolution::P720;
            queue.enqueue(vec![silent_input.clone()], &settings, &selected).unwrap();
            let jobs = finished(&queue, 2);
            assert!(jobs.iter().all(|job| job.phase == JobPhase::Completed), "{jobs:?}");
            assert_eq!(fs::read(&input).unwrap(), original);
            assert_eq!(fs::read(&silent_input).unwrap(), original);

            for (index, job) in jobs.iter().enumerate() {
                let output = job.output.as_ref().unwrap();
                let mut decode = Command::new(&selected.path);
                decode.args(["-hide_banner", "-nostdin", "-v", "error", "-xerror", "-i"])
                    .arg(output).args(["-map", "0:v:0"]);
                if index == 0 {
                    // Required audio mapping fails if retained sound is missing.
                    decode.args(["-map", "0:a:0"]);
                }
                decode.args(["-f", "null", "-"]);
                let decoded = run_bounded(decode, Duration::from_secs(20)).unwrap();
                assert!(decoded.status.success(), "{}", decoded.stderr.text);
            }
            let mut audio_check = Command::new(&selected.path);
            audio_check.args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
                .arg(jobs[1].output.as_ref().unwrap())
                .args(["-map", "0:a:0", "-f", "null", "-"]);
            let absent_audio = run_bounded(audio_check, Duration::from_secs(10)).unwrap();
            assert!(!absent_audio.status.success(), "No sound output unexpectedly retained audio");
            assert!(absent_audio.stderr.text.contains("matches no streams"));
            directory.assert_no_temporaries();
        }
    }
}