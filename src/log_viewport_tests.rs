use super::*;

fn text_rect(output: &egui::FullOutput, label: &str) -> (egui::Rect, egui::Rect) {
    output.shapes.iter().find_map(|clipped| {
        if let egui::epaint::Shape::Text(text) = &clipped.shape {
            if text.galley.job.text == label {
                return Some((
                    egui::Rect::from_min_size(text.pos, text.galley.size()), clipped.clip_rect,
                ));
            }
        }
        None
    }).unwrap_or_else(|| panic!("Missing viewport text: {label}"))
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
    }]
}

fn wheel(pos: egui::Pos2) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(pos), egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -1000.0),
        modifiers: egui::Modifiers::NONE,
    }]
}

#[test]
fn application_empty_log_reaches_status_with_a_small_stable_margin_after_scroll_and_resize() {
    let mut app = ConverterApp::default();
    let ctx = egui::Context::default();
    let mut previous_large_height = 0.0;
    for size in [crate::MINIMUM_WINDOW_SIZE, [900.0, 1100.0], crate::MINIMUM_WINDOW_SIZE] {
        let draw = |app: &mut ConverterApp, events| ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(size[0], size[1]),
            )),
            events, ..Default::default()
        }, |ctx| app.show(ctx));
        // Before any scrolling, the info window must already sit cleanly above the status bar.
        let initial = draw(&mut app, Vec::new());
        let (empty_init, clip_init) = text_rect(&initial, "No files queued.");
        let (footer_init, _) = text_rect(&initial,
            "Local video conversion; media work requires a validated FFmpeg.");
        assert!(empty_init.intersects(clip_init));
        let initial_margin = footer_init.top() - clip_init.bottom();
        assert!(
            (6.0..=20.0).contains(&initial_margin),
            "Info box bottom should sit tightly above status bar (got margin {initial_margin} at {size:?})"
        );
        assert!(
            clip_init.height() >= 95.0,
            "Default minimum height should show multiple info rows (got {} at {size:?})",
            clip_init.height()
        );
        for _ in 0..8 {
            let _ = draw(&mut app, wheel(egui::pos2(size[0] - 30.0, 180.0)));
        }
        let mut last = None;
        for _ in 0..6 {
            let output = draw(&mut app, Vec::new());
            let (empty, clip) = text_rect(&output, "No files queued.");
            let (footer, _) = text_rect(&output,
                "Local video conversion; media work requires a validated FFmpeg.");
            assert!(empty.intersects(clip), "Empty log must be reachable");
            let margin = footer.top() - clip.bottom();
            assert!((6.0..=20.0).contains(&margin), "Unexpected footer margin {margin}, {size:?}");
            if let Some(before) = last {
                let before: egui::Rect = before;
                assert!((clip.top() - before.top()).abs() <= 1.0);
                assert!((clip.bottom() - before.bottom()).abs() <= 1.0,
                    "Outer scrolling must not grow the log or chase its own offset");
            }
            last = Some(clip);
        }
        let height = last.unwrap().height();
        if size[1] > 1000.0 {
            assert!(height > 220.0, "Enlarged Log must grow beyond its former cap");
            previous_large_height = height;
        } else {
            assert!(height >= 70.0);
            if previous_large_height > 0.0 { assert!(height < previous_large_height); }
        }
        assert!(app.jobs.is_none());
    }
}

#[test]
fn short_and_long_logs_fill_the_viewport_and_expanded_diagnostics_remain_scrollable() {
    for count in [1, 30] {
        let jobs: Vec<_> = (0..count).map(|index| JobView {
            id: index as u64,
            input: PathBuf::from(format!("viewport sample {index}.mov")),
            output: None,
            phase: JobPhase::Failed,
            detail: "Controlled retained log row".to_owned(),
            progress: Default::default(), duration: None,
            diagnostics: "Retained encoder diagnostic line\n".repeat(100),
            backend: None, fallback_reason: None,
        }).collect();
        let ctx = egui::Context::default();
        let mut viewport = egui::Rect::NOTHING;
        let mut draw = |events| {
            let output = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(600.0, 900.0),
                )),
                events, ..Default::default()
            }, |ctx| {
                crate::ui_style::apply_text_size_floor(ctx);
                egui::TopBottomPanel::bottom("fixture_footer").show(ctx, |ui| {
                    ui.label("Viewport footer");
                });
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().scroll.floating = false;
                    let height = ui.available_height();
                    egui::ScrollArea::vertical().id_salt("fixture_outer").show(ui, |ui| {
                        let origin = ui.next_widget_position().y;
                        ui.allocate_space(egui::vec2(1.0, 260.0));
                        let used = ui.next_widget_position().y - origin;
                        viewport = ConverterApp::show_job_rows(ui, &jobs, (height - used - 8.0).max(80.0));
                        ui.add_space(8.0);
                    });
                });
            });
            (output, viewport)
        };
        let mut output = draw(Vec::new()).0;
        for _ in 0..3 { output = draw(Vec::new()).0; }
        let label = format!("{} - viewport sample 0.mov", JobPhase::Failed.label());
        let pos = text_rect(&output, &label).0.center();
        let _ = draw(pointer(pos, true));
        let _ = draw(pointer(pos, false));
        for _ in 0..4 { output = draw(Vec::new()).0; }
        let pos = text_rect(&output, "Encoder diagnostics").0.center();
        let _ = draw(pointer(pos, true));
        let _ = draw(pointer(pos, false));
        for _ in 0..4 { output = draw(Vec::new()).0; }
        assert!(output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::epaint::Shape::Text(text)
                if text.galley.job.text.contains("Retained encoder diagnostic line"))
        }));
        let (_, initial_viewport) = draw(Vec::new());
        assert!(initial_viewport.height() > 220.0, "Short logs must fill too");
        for _ in 0..8 { let _ = draw(wheel(initial_viewport.center())); }
        for _ in 0..5 {
            let (output, current_viewport) = draw(Vec::new());
            assert!((current_viewport.height() - initial_viewport.height()).abs() < 1.0);
            let (footer, _) = text_rect(&output, "Viewport footer");
            assert!((8.0..=28.0).contains(&(footer.top() - current_viewport.bottom())));
            if count == 30 {
                let last = format!("{} - viewport sample 29.mov", JobPhase::Failed.label());
                let (row, clip) = text_rect(&output, &last);
                assert!(row.intersects(clip), "Last retained row must be reachable");
            }
        }
    }
}