use eframe::egui;

use crate::repair::RepairSettings;

// Geometry is also returned to the headless interaction/layout regressions.
fn repair_row(
    ui: &mut egui::Ui, enabled: &mut bool, label: &str, value: &mut u8,
    bounds: std::ops::RangeInclusive<u8>, step: u8, help: &str,
) -> [egui::Rect; 4] {
    let minimum = *bounds.start();
    let maximum = *bounds.end();
    let arrow_edge = 1.5 * ui.spacing().icon_width;
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let checkbox = ui.checkbox(enabled, label);
            let controls = ui.add_enabled_ui(*enabled, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                ui.spacing_mut().interact_size.x = 24.0;
                let numeric = ui.add_sized(
                    egui::vec2(24.0, arrow_edge),
                    egui::DragValue::new(value).range(bounds).speed(f64::from(step)),
                ).on_hover_text(help);
                if numeric.changed() {
                    // Normalize typed values to this control's integer step.
                    let offset = value.saturating_sub(minimum);
                    let index = (offset + step / 2) / step;
                    *value = minimum.saturating_add(index.saturating_mul(step)).min(maximum);
                }
                let decrease = ui.add_enabled(
                    *value > minimum,
                    egui::Button::new("<").min_size(egui::vec2(arrow_edge, arrow_edge)),
                ).on_hover_text(format!("Decrease {label}"));
                let increase = ui.add_enabled(
                    *value < maximum,
                    egui::Button::new(">").min_size(egui::vec2(arrow_edge, arrow_edge)),
                ).on_hover_text(format!("Increase {label}"));
                if decrease.clicked() {
                    *value = value.saturating_sub(step).max(minimum);
                }
                if increase.clicked() {
                    *value = value.saturating_add(step).min(maximum);
                }
                [numeric.rect, decrease.rect, increase.rect]
            }).inner;
            [checkbox.rect, controls[0], controls[1], controls[2]]
        }).inner
    }).inner
}

pub(super) fn show(ui: &mut egui::Ui, repair: &mut RepairSettings)
    -> ([[egui::Rect; 4]; 3], egui::Rect)
{
    ui.add_space(8.0);
    let mut rows = [[egui::Rect::NOTHING; 4]; 3];
    let panel = egui::Frame::group(ui.style()).inner_margin(8.0).show(ui, |ui| {
        ui.label("Repair");
        ui.columns(2, |columns| {
            rows[0] = repair_row(
                &mut columns[0], &mut repair.deflicker, "Deflicker",
                &mut repair.deflicker_frames, 2..=30, 1,
                "Averaging window in frames: 2-30. Default 10.",
            );
            rows[1] = repair_row(
                &mut columns[1], &mut repair.denoise, "Denoise",
                &mut repair.denoise_strength, 1..=6, 1,
                "Denoise strength: 1-6. Default 2. May soften detail.",
            );
        });
        ui.columns(2, |columns| {
            rows[2] = repair_row(
                &mut columns[0], &mut repair.deshake, "Deshake",
                &mut repair.deshake_smoothing, 0..=100, 1,
                "vid.stab smoothing: 0-100 frames. Default 25; higher values smooth over a wider time window. Automatic edge-hiding zoom remains enabled. This is not a pixel crop or search range. Legacy Deshake fallback cannot apply this smoothing setting.",
            );
        });
    });
    (rows, panel.response.rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(
        ctx: &egui::Context, repair: &mut RepairSettings, width: f32, events: Vec<egui::Event>,
    ) -> (egui::FullOutput, [[egui::Rect; 4]; 3], egui::Rect) {
        let mut geometry = None;
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(width + 16.0, 400.0),
            )),
            events, ..Default::default()
        }, |ctx| {
            crate::ui_style::apply_text_size_floor(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                geometry = Some(show(ui, repair));
            });
        });
        let (rows, panel) = geometry.unwrap();
        (output, rows, panel)
    }

    fn click(ctx: &egui::Context, repair: &mut RepairSettings, width: f32, pos: egui::Pos2) {
        for pressed in [true, false] {
            let _ = draw(ctx, repair, width, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        // A click can enable the previously disabled opposite arrow. Render its
        // updated hit state before the next synthetic press, as a native frame does.
        let _ = draw(ctx, repair, width, Vec::new());
    }

    fn current(repair: &RepairSettings, index: usize) -> u8 {
        match index {
            0 => repair.deflicker_frames,
            1 => repair.denoise_strength,
            _ => repair.deshake_smoothing,
        }
    }

    #[test]
    fn inline_repair_keeps_width_and_fonts_but_removes_explanation_height_and_deblock() {
        for width in [340.0, 560.0] {
            let ctx = egui::Context::default();
            let mut repair = RepairSettings::default();
            let before = repair;
            for _ in 0..3 { let _ = draw(&ctx, &mut repair, width, Vec::new()); }
            let (output, rows, panel) = draw(&ctx, &mut repair, width, Vec::new());
            assert_eq!(repair, before);
            assert!(repair.enabled_names().is_empty());
            assert!(panel.width() >= width - 1.0 && panel.width() <= width + 1.0,
                "Repair must retain its slider-aligned width: {panel:?}, width={width}");
            assert!(panel.height() < 100.0, "Only a heading and two compact rows: {panel:?}");
            let edge = 1.5 * ctx.style().spacing.icon_width;
            for row in rows {
                assert!(row[0].right() <= row[1].left());
                assert!(row[1].right() <= row[2].left());
                assert!(row[2].right() <= row[3].left(), "Value must precede the adjacent arrow pair");
                for button in &row[2..] {
                    assert!((button.width() - edge).abs() <= 1.0, "{button:?}, edge={edge}");
                    assert!((button.height() - edge).abs() <= 1.0);
                    assert!((button.center().y - row[1].center().y).abs() <= 1.0);
                    assert!(panel.contains_rect(*button), "No control may spill out of the frame");
                }
            }
            assert!((rows[0][0].top() - rows[1][0].top()).abs() <= 1.0);
            assert!(rows[2][0].top() > rows[0][0].bottom());
            assert!((rows[2][0].left() - rows[0][0].left()).abs() <= 1.0);
            assert!(rows[0][3].right() < rows[1][0].left(), "Columns must not overlap");
            let texts: Vec<_> = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape { Some(text) } else { None }
            }).collect();
            for label in ["Repair", "Deflicker", "Denoise", "Deshake"] {
                assert!(texts.iter().any(|text| text.galley.job.text == label));
            }
            assert!(!texts.iter().any(|text| {
                let label = &text.galley.job.text;
                label.contains("Deblock") || label.contains("Strength")
                    || label.contains("Reduce ") || label.contains("Soften ")
                    || label.contains(" frames") || label.contains(" px")
            }));
            let body = egui::TextStyle::Body.resolve(&ctx.style()).size;
            assert!(texts.iter().all(|text| text.galley.job.sections.iter()
                .all(|section| section.format.font_id.size >= body)));
        }
    }

    #[test]
    fn checkboxes_gate_adjacent_arrows_and_all_three_ranges_clamp_without_changing_other_values() {
        for width in [340.0, 560.0] {
            let ctx = egui::Context::default();
            let mut repair = RepairSettings::default();
            for _ in 0..3 { let _ = draw(&ctx, &mut repair, width, Vec::new()); }
            let (_, rows, _) = draw(&ctx, &mut repair, width, Vec::new());
            let disabled = repair;
            for row in rows {
                click(&ctx, &mut repair, width, row[2].center());
                click(&ctx, &mut repair, width, row[3].center());
            }
            assert_eq!(repair, disabled);
            for (index, minimum, maximum, step, default) in [
                (0, 2, 30, 1, 10), (1, 1, 6, 1, 2), (2, 0, 100, 1, 25),
            ] {
                let (_, rows, _) = draw(&ctx, &mut repair, width, Vec::new());
                let unchanged = [repair.deflicker_frames, repair.denoise_strength, repair.deshake_smoothing];
                click(&ctx, &mut repair, width, rows[index][0].center());
                click(&ctx, &mut repair, width, rows[index][3].center());
                assert_eq!(current(&repair, index), default + step);
                click(&ctx, &mut repair, width, rows[index][2].center());
                assert_eq!(current(&repair, index), default);
                for _ in 0..128 { click(&ctx, &mut repair, width, rows[index][3].center()); }
                assert_eq!(current(&repair, index), maximum);
                for _ in 0..128 { click(&ctx, &mut repair, width, rows[index][2].center()); }
                assert_eq!(current(&repair, index), minimum);
                for other in 0..3 {
                    if other != index { assert_eq!(current(&repair, other), unchanged[other]); }
                }
                click(&ctx, &mut repair, width, rows[index][0].center());
                click(&ctx, &mut repair, width, rows[index][3].center());
                assert_eq!(current(&repair, index), minimum, "Unchecked arrows must not alter values");
                assert!(repair.validate().is_ok());
            }
            assert!(repair.enabled_names().is_empty());
        }
    }

    #[test]
    fn inline_numeric_fields_accept_direct_entry_including_integer_smoothing() {
        let ctx = egui::Context::default();
        let mut repair = RepairSettings {
            deflicker: true, denoise: true, deshake: true, ..Default::default()
        };
        for _ in 0..3 { let _ = draw(&ctx, &mut repair, 340.0, Vec::new()); }
        for (index, input, expected) in [(0, "14", 14), (1, "5", 5), (2, "37", 37)] {
            let (_, rows, _) = draw(&ctx, &mut repair, 340.0, Vec::new());
            click(&ctx, &mut repair, 340.0, rows[index][1].center());
            let _ = draw(&ctx, &mut repair, 340.0, vec![
                egui::Event::Key {
                    key: egui::Key::A, physical_key: None, pressed: true, repeat: false,
                    modifiers: egui::Modifiers { ctrl: true, command: true, ..Default::default() },
                },
                egui::Event::Text(input.to_owned()),
            ]);
            let _ = draw(&ctx, &mut repair, 340.0, vec![egui::Event::Key {
                key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(current(&repair, index), expected);
            assert!(repair.validate().is_ok());
        }
    }
    #[test]
    fn repair_has_no_deinterlace_label_or_selector_and_keeps_automatic_defaults() {
        for width in [340.0, 560.0] {
            let ctx = egui::Context::default();
            let mut repair = RepairSettings::default();
            for _ in 0..3 {
                let (output, _, _) = draw(&ctx, &mut repair, width, Vec::new());
                for shape in &output.shapes {
                    if let egui::epaint::Shape::Text(text) = &shape.shape {
                        let caption = text.galley.job.text.as_str();
                        assert!(!caption.contains("Deinterlace"));
                        assert!(!["Auto", "Auto BWDIF", "TFF", "BFF"].contains(&caption));
                    }
                }
            }
            assert_eq!(repair.forced_deinterlacer, crate::deinterlace::Method::AutoBwdif);
            assert_eq!(repair.deinterlace_override, None);
            assert!(repair.validate().is_ok());
        }
    }
}