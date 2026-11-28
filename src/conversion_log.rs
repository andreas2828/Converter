use eframe::egui;
use std::fmt::Write as _;

use crate::jobs::JobView;
#[cfg(test)]
use crate::jobs::JobPhase;

fn has_text(jobs: &[JobView], error: Option<&str>, worker_error: Option<&str>) -> bool {
    !jobs.is_empty() || error.is_some_and(|text| !text.is_empty())
        || worker_error.is_some_and(|text| !text.is_empty())
}

fn log_text(jobs: &[JobView], error: Option<&str>, worker_error: Option<&str>) -> String {
    let mut text = format!("Converter v{} - conversion log\n", env!("CARGO_PKG_VERSION"));
    if let Some(error) = error.filter(|text| !text.is_empty()) {
        let _ = writeln!(text, "\nConversion error:\n{error}");
    }
    if let Some(error) = worker_error.filter(|text| !text.is_empty()) {
        let _ = writeln!(text, "\nWorker error:\n{error}");
    }
    if jobs.is_empty() {
        text.push_str("\nNo files queued.\n");
    }
    for job in jobs {
        let _ = writeln!(text, "\nJob {} - {}", job.id, job.phase.label());
        let _ = writeln!(text, "Input: {}", job.input.display());
        let _ = writeln!(text, "Status: {}", job.detail);
        if let Some(output) = &job.output {
            let _ = writeln!(text, "Output destination: {}", output.display());
        }
        if let Some(backend) = job.backend {
            let _ = writeln!(text, "GPU backend recorded: {}", backend.label());
        }
        let _ = writeln!(text, "Progress: {:?}", job.progress);
        if let Some(duration) = job.duration {
            let _ = writeln!(text, "Input duration: {:.3} seconds", duration.as_secs_f64());
        }
        if let Some(reason) = &job.fallback_reason {
            let _ = writeln!(text, "GPU fallback:\n{reason}");
        }
        if !job.diagnostics.is_empty() {
            let _ = writeln!(text, "Encoder diagnostics (retained):\n{}", job.diagnostics);
        }
    }
    text
}

/// Returns only the explicit clear request. Copying has no queue mutation authority.
pub(super) fn show_buttons(
    ui: &mut egui::Ui,
    jobs: &[JobView],
    error: Option<&str>,
    worker_error: Option<&str>,
) -> bool {
    ui.horizontal(|ui| {
        if ui.add_enabled(
            has_text(jobs, error, worker_error), egui::Button::new("Copy log"),
        ).on_hover_text("Copy all retained log entries and encoder diagnostics, including collapsed sections, to the local clipboard.")
            .clicked()
        {
            ui.ctx().copy_text(log_text(jobs, error, worker_error));
        }
        ui.add_enabled(
            jobs.iter().any(|job| job.phase.is_terminal()),
            egui::Button::new("Clear log"),
        ).on_hover_text("Remove completed, skipped, failed, and cancelled history only. Active and queued conversions are preserved.")
            .clicked()
    }).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn job(id: u64, phase: JobPhase) -> JobView {
        JobView {
            id, input: PathBuf::from(format!("clip {id} å日本.mov")),
            output: Some(PathBuf::from(format!("clip {id} å日本-Converted.mp4"))),
            phase, detail: format!("job {id} detail\nsecond status line"),
            progress: Default::default(), duration: Some(std::time::Duration::from_secs(2)),
            diagnostics: format!("job {id} encoder\nall retained lines\nlast diagnostic line"),
            backend: Some(crate::gpu::GpuBrand::Nvidia),
            fallback_reason: Some(format!("job {id} previous backend failure")),
        }
    }

    fn draw(
        ctx: &egui::Context, jobs: &[JobView], error: Option<&str>, worker_error: Option<&str>,
        frame: u32, events: Vec<egui::Event>,
    ) -> (egui::FullOutput, bool) {
        let mut clear = false;
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(600.0, 640.0),
            )),
            time: Some(f64::from(frame) / 60.0), events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                clear = show_buttons(ui, jobs, error, worker_error);
            });
        });
        (output, clear)
    }

    fn text_center(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output.shapes.iter().find_map(|shape| {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                if text.galley.job.text == label {
                    return Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
            None
        }).unwrap_or_else(|| panic!("Missing log control: {label}"))
    }

    fn click(
        ctx: &egui::Context, jobs: &[JobView], error: Option<&str>, worker_error: Option<&str>,
        label: &str,
    ) -> (Vec<egui::OutputCommand>, bool) {
        let mut output = draw(ctx, jobs, error, worker_error, 0, Vec::new()).0;
        for frame in 1..3 {
            output = draw(ctx, jobs, error, worker_error, frame, Vec::new()).0;
        }
        let position = text_center(&output, label);
        let mut commands = Vec::new();
        let mut clear = false;
        for (frame, pressed) in [(3, true), (4, false)] {
            let (output, requested) = draw(ctx, jobs, error, worker_error, frame, vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position, button: egui::PointerButton::Primary,
                    pressed, modifiers: egui::Modifiers::NONE,
                },
            ]);
            commands.extend(output.platform_output.commands);
            clear |= requested;
        }
        (commands, clear)
    }

    #[test]
    fn copied_text_contains_every_retained_job_and_diagnostic_without_visual_expansion() {
        let jobs: Vec<_> = [
            JobPhase::Queued, JobPhase::Running, JobPhase::Completed,
            JobPhase::Skipped, JobPhase::Failed, JobPhase::Cancelled,
        ].into_iter().enumerate().map(|(id, phase)| job(id as u64, phase)).collect();
        let original = format!("{jobs:?}");
        let text = log_text(&jobs, Some("input admission error"), Some("worker stopped"));
        assert!(text.starts_with(&format!("Converter v{}", env!("CARGO_PKG_VERSION"))));
        assert!(text.contains("input admission error") && text.contains("worker stopped"));
        let mut previous = 0;
        for job in &jobs {
            let heading = format!("Job {} - {}", job.id, job.phase.label());
            let position = text.find(&heading).unwrap();
            assert!(position >= previous);
            previous = position;
            assert!(text.contains(&job.input.display().to_string()));
            assert!(text.contains(&job.output.as_ref().unwrap().display().to_string()));
            assert!(text.contains(&job.detail));
            assert!(text.contains(&job.diagnostics));
            assert!(text.contains(job.fallback_reason.as_ref().unwrap()));
        }
        assert!(text.contains("å日本") && text.contains("GPU backend recorded: NVIDIA"));
        assert_eq!(format!("{jobs:?}"), original, "Formatting must not change any job");
    }

    #[test]
    fn copy_button_emits_exactly_one_clipboard_command_without_clearing_or_mutating_jobs() {
        let ctx = egui::Context::default();
        let jobs = vec![job(1, JobPhase::Running), job(2, JobPhase::Completed)];
        let original = format!("{jobs:?}");
        let expected = log_text(&jobs, Some("conversion error"), Some("worker error"));
        let (commands, clear) = click(
            &ctx, &jobs, Some("conversion error"), Some("worker error"), "Copy log",
        );
        assert_eq!(commands, vec![egui::OutputCommand::CopyText(expected)]);
        assert!(!clear);
        assert_eq!(format!("{jobs:?}"), original);
    }

    #[test]
    fn error_only_log_can_be_copied_without_enabling_clear() {
        let ctx = egui::Context::default();
        let (commands, clear) = click(&ctx, &[], Some("No input admitted"), None, "Copy log");
        assert_eq!(commands, vec![egui::OutputCommand::CopyText(
            log_text(&[], Some("No input admitted"), None),
        )]);
        assert!(!clear);
        let ctx = egui::Context::default();
        let (commands, clear) = click(&ctx, &[], Some("No input admitted"), None, "Clear log");
        assert!(commands.is_empty() && !clear);
    }

    #[test]
    fn empty_log_buttons_are_disabled_and_rendering_alone_never_copies() {
        let ctx = egui::Context::default();
        let (output, clear) = draw(
            &ctx, &[job(1, JobPhase::Completed)], None, None, 0, Vec::new(),
        );
        assert!(output.platform_output.commands.is_empty() && !clear);
        for label in ["Copy log", "Clear log"] {
            let ctx = egui::Context::default();
            let (commands, clear) = click(&ctx, &[], None, None, label);
            assert!(commands.is_empty() && !clear);
        }
        assert!(!has_text(&[], Some(""), Some("")));
        assert!(has_text(&[], None, Some("worker error")));
    }

    #[test]
    fn clear_requires_terminal_history_and_never_emits_a_clipboard_command() {
        for phase in [
            JobPhase::Queued, JobPhase::Running, JobPhase::Completed,
            JobPhase::Skipped, JobPhase::Failed, JobPhase::Cancelled,
        ] {
            let ctx = egui::Context::default();
            let jobs = vec![job(1, phase)];
            let original = format!("{jobs:?}");
            let (commands, clear) = click(&ctx, &jobs, None, None, "Clear log");
            assert!(commands.is_empty());
            assert_eq!(clear, phase.is_terminal());
            assert_eq!(format!("{jobs:?}"), original);
        }
    }

    #[test]
    fn buttons_replace_the_log_heading_and_clear_is_immediately_right_of_copy() {
        for size in [egui::vec2(600.0, 640.0), egui::vec2(900.0, 1000.0)] {
            let ctx = egui::Context::default();
            let mut app = super::super::ConverterApp::default();
            let mut output = None;
            for frame in 0..3 {
                output = Some(ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    time: Some(f64::from(frame) / 60.0),
                    events: if frame > 0 {
                        vec![
                            egui::Event::PointerMoved(egui::pos2(size.x - 40.0, size.y - 100.0)),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, -1000.0), modifiers: egui::Modifiers::NONE,
                            },
                        ]
                    } else { Vec::new() },
                    ..Default::default()
                }, |ctx| app.show(ctx)));
            }
            let output = output.unwrap();
            let copy = text_center(&output, "Copy log");
            let clear = text_center(&output, "Clear log");
            assert!(clear.x > copy.x && (clear.y - copy.y).abs() <= 2.0);
            let labels: Vec<_> = output.shapes.iter().filter_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    Some(text.galley.job.text.as_str())
                } else { None }
            }).collect();
            assert!(!labels.contains(&"Log"));
            assert_eq!(labels.iter().filter(|label| **label == "Copy log").count(), 1);
            assert_eq!(labels.iter().filter(|label| **label == "Clear log").count(), 1);
            assert!(labels.contains(&"Cancel"), "Cancel must remain independently available");
            assert!(app.jobs.is_none(), "Rendering must not create a media worker");
        }
    }
}