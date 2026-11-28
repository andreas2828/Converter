use super::{lock, Control, JobPhase, JobView};
use crate::conversion::ProgressSnapshot;
use crate::process::ProbeProgress;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    PreparingSource,
    PreparingStabilization,
    Analysis,
    Encoding,
    Finalizing,
}

pub(super) struct WorkState {
    job_id: u64,
    stage: Stage,
    forced_deinterlacer: bool,
    two_pass: bool,
    analysis: ProbeProgress,
    analysis_fraction: Option<f32>,
    encoding_fraction: Option<f32>,
    encoding_speed: Option<f64>,
    attempts: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct WorkProgressView {
    pub job_id: u64,
    pub label: String,
    pub fraction: Option<f32>,
    pub speed: Option<f64>,
    pub speed_label: &'static str,
}

fn fraction(progress: &ProgressSnapshot, duration: Option<Duration>) -> Option<f32> {
    let duration = duration?.as_secs_f64();
    if duration <= 0.0 || !duration.is_finite() { return None; }
    Some((progress.output_time?.as_secs_f64() / duration).clamp(0.0, 0.99) as f32)
}

fn retain_peak(previous: Option<f32>, next: Option<f32>) -> Option<f32> {
    match (previous, next) {
        (Some(previous), Some(next)) => Some(previous.max(next)),
        (previous, next) => previous.or(next),
    }
}

impl WorkState {
    pub(super) fn new(job_id: u64, forced_deinterlacer: bool) -> Self {
        Self {
            job_id, stage: Stage::PreparingSource, forced_deinterlacer,
            two_pass: false, analysis: ProbeProgress::default(),
            analysis_fraction: None, encoding_fraction: None,
            encoding_speed: None, attempts: 0,
        }
    }

    fn start_encoding(&mut self) {
        self.stage = Stage::Encoding;
        self.attempts = self.attempts.saturating_add(1);
        self.encoding_speed = None;
    }

    fn observe_analysis(&mut self, update: ProbeProgress) {
        self.stage = Stage::Analysis;
        self.two_pass = true;
        self.analysis_fraction = retain_peak(
            self.analysis_fraction, fraction(&update.progress, update.duration),
        );
        self.analysis = update;
    }

    fn observe_encoding(&mut self, progress: &ProgressSnapshot, duration: Option<Duration>) {
        if self.stage != Stage::Encoding { return; }
        self.encoding_fraction = retain_peak(self.encoding_fraction, fraction(progress, duration));
        self.encoding_speed = progress.speed;
    }

    fn view(&self, job: &JobView) -> WorkProgressView {
        let (label, overall, speed, speed_label) = match self.stage {
            Stage::PreparingSource => (
                if self.forced_deinterlacer { "Preparing deinterlacing" } else { "Inspecting source / preparing filters" }.to_owned(),
                None, None, "Preparation speed",
            ),
            Stage::PreparingStabilization => (
                "Checking stabilization support".to_owned(), None, None, "Preparation speed",
            ),
            Stage::Analysis => (
                "Pass 1/2 - Analyzing stabilization".to_owned(),
                self.analysis_fraction.map(|value| value * 0.5),
                self.analysis.progress.speed, "Analysis speed",
            ),
            Stage::Encoding => {
                let prefix = if self.two_pass { "Pass 2/2 - Encoding" } else { "Encoding" };
                let retry = if self.attempts > 1 {
                    format!(" (retry {})", self.attempts)
                } else { String::new() };
                let overall = if self.two_pass {
                    Some((0.5 + self.encoding_fraction.unwrap_or(0.0) * 0.5).min(0.99))
                } else { self.encoding_fraction };
                (
                    format!("{prefix}{retry} - {}", job.activity()),
                    overall, self.encoding_speed, "Encoder speed",
                )
            }
            Stage::Finalizing => (
                "Finalizing output and cleaning temporary files".to_owned(),
                Some(0.99), None, "Finalization speed",
            ),
        };
        WorkProgressView {
            job_id: self.job_id, label, fraction: overall,
            speed: speed.filter(|value| value.is_finite() && *value >= 0.0),
            speed_label,
        }
    }
}

fn change(control: &Control, id: u64, update: impl FnOnce(&mut WorkState)) {
    let mut state = lock(&control.state);
    if let Some(work) = state.work.as_mut() {
        if work.job_id == id { update(work); }
    }
}

pub(super) fn snapshot(control: &Control) -> Option<WorkProgressView> {
    let state = lock(&control.state);
    let work = state.work.as_ref()?;
    let job = state.jobs.iter()
        .find(|job| job.id == work.job_id && job.phase == JobPhase::Running)?;
    Some(work.view(job))
}

pub(super) fn preparing_stabilization(control: &Control, id: u64) {
    change(control, id, |work| work.stage = Stage::PreparingStabilization);
}

pub(super) fn analysis_progress(control: &Control, id: u64, update: ProbeProgress) {
    change(control, id, |work| work.observe_analysis(update));
}

pub(super) fn encoding_started(control: &Control, id: u64) {
    change(control, id, WorkState::start_encoding);
}

pub(super) fn encoding_progress(
    control: &Control, id: u64, progress: &ProgressSnapshot, duration: Option<Duration>,
) {
    change(control, id, |work| work.observe_encoding(progress, duration));
}

pub(super) fn finalizing(control: &Control, id: u64) {
    change(control, id, |work| work.stage = Stage::Finalizing);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> JobView {
        JobView {
            id: 1, input: "fixture.mkv".into(), output: None,
            phase: JobPhase::Running, detail: String::new(),
            progress: ProgressSnapshot::default(), duration: None,
            diagnostics: String::new(), backend: Some(crate::gpu::GpuBrand::Nvidia),
            fallback_reason: None,
        }
    }

    fn progress(seconds: u64, duration: u64) -> ProbeProgress {
        let mut progress = ProgressSnapshot::default();
        progress.output_time = Some(Duration::from_secs(seconds));
        progress.speed = Some(0.5);
        ProbeProgress { progress, duration: Some(Duration::from_secs(duration)) }
    }

    #[test]
    fn analysis_and_encoding_share_one_work_bar_without_claiming_elapsed_time_accuracy() {
        let mut work = WorkState::new(1, true);
        let job = job();
        assert_eq!(work.view(&job).label, "Preparing deinterlacing");
        assert!(work.view(&job).fraction.is_none());
        work.observe_analysis(progress(1, 2));
        let analysis = work.view(&job);
        assert_eq!(analysis.fraction, Some(0.25));
        assert!(analysis.label.contains("Pass 1/2"));
        assert_eq!(analysis.speed_label, "Analysis speed");
        work.start_encoding();
        assert_eq!(work.view(&job).fraction, Some(0.5));
        assert!(work.view(&job).speed.is_none());
        let update = progress(1, 2);
        work.observe_encoding(&update.progress, update.duration);
        assert_eq!(work.view(&job).fraction, Some(0.75));
        assert!(work.view(&job).label.contains("Pass 2/2"));
        assert_eq!(work.view(&job).speed_label, "Encoder speed");
        work.stage = Stage::Finalizing;
        assert_eq!(work.view(&job).fraction, Some(0.99));
        assert!(work.view(&job).speed.is_none());
    }

    #[test]
    fn missing_filter_fallback_and_disabled_stabilization_keep_one_encoding_pass() {
        for stabilization_was_checked in [false, true] {
            let mut work = WorkState::new(1, false);
            if stabilization_was_checked { work.stage = Stage::PreparingStabilization; }
            assert!(work.view(&job()).fraction.is_none());
            work.start_encoding();
            let update = progress(1, 2);
            work.observe_encoding(&update.progress, update.duration);
            assert_eq!(work.view(&job()).fraction, Some(0.5));
            assert!(!work.view(&job()).label.contains("Pass 2/2"));
        }
    }

    #[test]
    fn unknown_duration_is_indeterminate_and_retries_do_not_rewind_overall_work() {
        let mut work = WorkState::new(1, false);
        work.observe_analysis(ProbeProgress::default());
        assert!(work.view(&job()).fraction.is_none());
        work.observe_analysis(progress(1, 2));
        work.observe_analysis(progress(0, 2));
        assert_eq!(work.view(&job()).fraction, Some(0.25));
        work.start_encoding();
        let update = progress(1, 2);
        work.observe_encoding(&update.progress, update.duration);
        work.start_encoding();
        work.observe_encoding(&ProgressSnapshot::default(), None);
        assert_eq!(work.view(&job()).fraction, Some(0.75));
        assert!(work.view(&job()).label.contains("retry 2"));
        assert!(work.view(&job()).speed.is_none());
    }

    #[test]
    fn queue_snapshots_follow_live_stages_without_overwriting_encoder_telemetry() {
        let control = Control {
            state: std::sync::Mutex::new(super::super::QueueState::default()),
            wake: std::sync::Condvar::new(),
            epoch: std::sync::atomic::AtomicU64::new(0),
            shutdown: std::sync::atomic::AtomicBool::new(false),
            alive: std::sync::atomic::AtomicBool::new(true),
        };
        {
            let mut state = lock(&control.state);
            state.jobs.push_back(job());
            state.work = Some(WorkState::new(1, true));
        }
        assert_eq!(snapshot(&control).unwrap().label, "Preparing deinterlacing");
        preparing_stabilization(&control, 1);
        assert!(snapshot(&control).unwrap().label.contains("Checking stabilization"));
        analysis_progress(&control, 1, progress(1, 2));
        assert_eq!(snapshot(&control).unwrap().fraction, Some(0.25));
        assert!(lock(&control.state).jobs[0].progress.output_time.is_none());
        analysis_progress(&control, 99, progress(2, 2));
        assert_eq!(snapshot(&control).unwrap().fraction, Some(0.25));
        encoding_started(&control, 1);
        let update = progress(1, 2);
        encoding_progress(&control, 1, &update.progress, update.duration);
        assert_eq!(snapshot(&control).unwrap().fraction, Some(0.75));
        finalizing(&control, 1);
        assert_eq!(snapshot(&control).unwrap().fraction, Some(0.99));
        {
            let mut state = lock(&control.state);
            state.jobs[0].phase = JobPhase::Completed;
            assert_eq!(state.jobs[0].fraction(), Some(1.0));
        }
        assert!(snapshot(&control).is_none());
        {
            let mut state = lock(&control.state);
            state.jobs[0].phase = JobPhase::Failed;
            assert!(state.jobs[0].fraction().is_none());
        }
        assert!(snapshot(&control).is_none());
    }

    #[test]
    fn a_late_update_cannot_change_the_next_jobs_preparation_or_pass_count() {
        let control = Control {
            state: std::sync::Mutex::new(super::super::QueueState::default()),
            wake: std::sync::Condvar::new(),
            epoch: std::sync::atomic::AtomicU64::new(0),
            shutdown: std::sync::atomic::AtomicBool::new(false),
            alive: std::sync::atomic::AtomicBool::new(true),
        };
        {
            let mut state = lock(&control.state);
            let mut next = job();
            next.id = 2;
            state.jobs.push_back(next);
            state.work = Some(WorkState::new(2, false));
        }
        analysis_progress(&control, 1, progress(1, 2));
        encoding_started(&control, 1);
        finalizing(&control, 1);
        let view = snapshot(&control).unwrap();
        assert_eq!(view.job_id, 2);
        assert_eq!(view.label, "Inspecting source / preparing filters");
        assert!(view.fraction.is_none());
        encoding_started(&control, 2);
        let update = progress(1, 2);
        encoding_progress(&control, 2, &update.progress, update.duration);
        let view = snapshot(&control).unwrap();
        assert_eq!(view.fraction, Some(0.5));
        assert!(!view.label.contains("Pass 2/2"));
    }

    #[test]
    fn progress_end_does_not_complete_a_job_and_invalid_duration_does_not_divide() {
        let mut work = WorkState::new(1, false);
        work.start_encoding();
        let mut update = progress(2, 2);
        update.progress.stream_finished = true;
        work.observe_encoding(&update.progress, update.duration);
        assert_eq!(work.view(&job()).fraction, Some(0.99));
        assert!(fraction(&update.progress, Some(Duration::ZERO)).is_none());
        assert!(fraction(&ProgressSnapshot::default(), Some(Duration::from_secs(2))).is_none());
    }
}