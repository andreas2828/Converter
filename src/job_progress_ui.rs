use eframe::egui;
use crate::jobs::{JobView, WorkProgressView};

const EXPLANATION: &str =
    "Overall work progress, not an elapsed-time estimate. When stabilization analysis is needed, analysis and encoding each count as one pass (50% each). Preparation is indeterminate. Output finalization and cleanup must succeed before the job is complete.";

pub(super) fn show(ui: &mut egui::Ui, job: &JobView, work: Option<&WorkProgressView>) {
    let work = work.filter(|work| work.job_id == job.id);
    let (label, fraction, speed, speed_label) = match work {
        Some(work) => (
            work.label.clone(), work.fraction, work.speed, work.speed_label,
        ),
        None => (
            job.activity(), job.fraction(), job.progress.speed, "Encoder speed",
        ),
    };
    let response = if let Some(fraction) = fraction {
        let text = if work.is_some() {
            format!("{label} - {:.0}% overall", fraction * 100.0)
        } else {
            format!("{label} - {:.0}%", fraction * 100.0)
        };
        crate::ui_style::midnight::draw_progress_bar(ui, fraction, &text, false)
    } else {
        let text = if work.is_some() {
            label
        } else {
            format!("{label} - duration not yet available")
        };
        crate::ui_style::midnight::draw_progress_bar(ui, 0.0, &text, true)
    };
    response.on_hover_text(EXPLANATION);
    if let Some(speed) = speed {
        ui.small(format!("{speed_label}: {speed:.2}x"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversion::ProgressSnapshot;
    use crate::jobs::JobPhase;
    use std::time::Duration;

    fn job() -> JobView {
        let mut progress = ProgressSnapshot::default();
        progress.frame = Some(25);
        progress.output_time = Some(Duration::from_secs(1));
        progress.speed = Some(9.0);
        JobView {
            id: 1, input: "fixture.mkv".into(), output: None,
            phase: JobPhase::Running, detail: String::new(),
            progress, duration: Some(Duration::from_secs(2)),
            diagnostics: String::new(), backend: Some(crate::gpu::GpuBrand::Nvidia),
            fallback_reason: None,
        }
    }

    fn collect(shape: &egui::epaint::Shape, text: &mut String) {
        match shape {
            egui::epaint::Shape::Text(shape) => {
                text.push_str(&shape.galley.job.text);
                text.push('\n');
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes { collect(shape, text); }
            }
            _ => {}
        }
    }

    fn painted(work: &WorkProgressView) -> String {
        let context = egui::Context::default();
        let job = job();
        let output = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                show(ui, &job, Some(work));
            });
        });
        let mut text = String::new();
        for shape in &output.shapes { collect(&shape.shape, &mut text); }
        text
    }

    #[test]
    fn analysis_renders_combined_work_and_analysis_speed_not_stale_encoder_speed() {
        let work = WorkProgressView {
            job_id: 1, label: "Pass 1/2 - Analyzing stabilization".to_owned(),
            fraction: Some(0.25), speed: Some(0.5), speed_label: "Analysis speed",
        };
        let text = painted(&work);
        assert!(text.contains("Pass 1/2 - Analyzing stabilization - 25% overall"), "{text}");
        assert!(text.contains("Analysis speed: 0.50x"), "{text}");
        assert!(!text.contains("Encoder speed"), "{text}");
    }

    #[test]
    fn preparation_and_finalization_have_explicit_labels_without_stale_speed() {
        for (label, fraction) in [
            ("Preparing NNEDI", None),
            ("Finalizing output and cleaning temporary files", Some(0.99)),
        ] {
            let work = WorkProgressView {
                job_id: 1, label: label.to_owned(), fraction,
                speed: None, speed_label: "Preparation speed",
            };
            let text = painted(&work);
            assert!(text.contains(label), "{text}");
            assert!(!text.contains("Encoder speed"), "{text}");
            assert!(!text.contains("duration not yet available"), "{text}");
            assert!(!text.contains("100%"), "{text}");
        }
    }
}