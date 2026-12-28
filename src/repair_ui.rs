use eframe::egui;

use crate::repair::RepairSettings;
use crate::settings::VideoRotation;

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
            let checkbox = ui.checkbox(enabled, label);
            let controls = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(*enabled, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                    ui.spacing_mut().interact_size.x = 26.0;
                    let increase = ui.add_enabled(
                        *value < maximum,
                        egui::Button::new("+").min_size(egui::vec2(arrow_edge, arrow_edge)),
                    ).on_hover_text(format!("Increase {label}"));
                    let decrease = ui.add_enabled(
                        *value > minimum,
                        egui::Button::new("-").min_size(egui::vec2(arrow_edge, arrow_edge)),
                    ).on_hover_text(format!("Decrease {label}"));
                    let numeric = ui.add_sized(
                        egui::vec2(28.0, arrow_edge),
                        egui::DragValue::new(value).range(bounds).speed(f64::from(step)),
                    ).on_hover_text(help);
                    if numeric.changed() {
                        // Normalize typed values to this control's integer step.
                        let offset = value.saturating_sub(minimum);
                        let index = (offset + step / 2) / step;
                        *value = minimum.saturating_add(index.saturating_mul(step)).min(maximum);
                    }
                    if decrease.clicked() {
                        *value = value.saturating_sub(step).max(minimum);
                    }
                    if increase.clicked() {
                        *value = value.saturating_add(step).min(maximum);
                    }
                    [numeric.rect, decrease.rect, increase.rect]
                }).inner
            }).inner;
            [checkbox.rect, controls[0], controls[1], controls[2]]
        }).inner
    }).inner
}

fn rotation_row(ui: &mut egui::Ui, rotation: &mut VideoRotation) -> [egui::Rect; 3] {
    let arrow_edge = 1.5 * ui.spacing().icon_width;
    ui.push_id("Rotation", |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Rotation").color(crate::ui_style::midnight::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding = egui::Vec2::ZERO;

                let cw = ui
                    .add(egui::Button::new("").min_size(egui::vec2(arrow_edge, arrow_edge)))
                    .on_hover_text("Rotate 90° right");
                let cw_color = if cw.hovered() {
                    egui::Color32::WHITE
                } else {
                    crate::ui_style::midnight::TEXT_PRIMARY
                };
                crate::ui_style::midnight::draw_rotate_icon(
                    ui.painter(),
                    cw.rect.center(),
                    true,
                    cw_color,
                );
                if cw.clicked() {
                    *rotation = rotation.rotate_cw();
                }

                let ccw = ui
                    .add(egui::Button::new("").min_size(egui::vec2(arrow_edge, arrow_edge)))
                    .on_hover_text("Rotate 90° left");
                let ccw_color = if ccw.hovered() {
                    egui::Color32::WHITE
                } else {
                    crate::ui_style::midnight::TEXT_PRIMARY
                };
                crate::ui_style::midnight::draw_rotate_icon(
                    ui.painter(),
                    ccw.rect.center(),
                    false,
                    ccw_color,
                );
                if ccw.clicked() {
                    *rotation = rotation.rotate_ccw();
                }

                let active = *rotation != VideoRotation::Auto;
                let angle_text = egui::RichText::new(rotation.label()).color(if active {
                    crate::ui_style::midnight::ACCENT_CYAN
                } else {
                    crate::ui_style::midnight::TEXT_MUTED
                });
                let mut angle_btn =
                    egui::Button::new(angle_text).min_size(egui::vec2(28.0, arrow_edge));
                if active {
                    angle_btn = angle_btn
                        .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::ACCENT_CYAN));
                }
                let angle = ui
                    .add(angle_btn)
                    .on_hover_text("Click to reset rotation to 0°");
                if angle.clicked() {
                    *rotation = VideoRotation::Auto;
                }

                [angle.rect, ccw.rect, cw.rect]
            })
            .inner
        })
        .inner
    })
    .inner
}

pub(super) fn show(
    ui: &mut egui::Ui,
    repair: &mut RepairSettings,
    rotation: &mut VideoRotation,
) -> ([[egui::Rect; 4]; 3], [egui::Rect; 3], egui::Rect) {
    let inner_w = (ui.available_width() - 18.0).max(160.0);
    let mut rows = [[egui::Rect::NOTHING; 4]; 3];
    let mut rot_rects = [egui::Rect::NOTHING; 3];
    let panel = crate::ui_style::midnight::card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(egui::RichText::new("Repair").strong());
        rows[0] = repair_row(
            ui, &mut repair.deflicker, "Deflicker",
            &mut repair.deflicker_frames, 2..=30, 1,
            "Averaging window in frames: 2-30. Default 10.",
        );
        rows[1] = repair_row(
            ui, &mut repair.deshake, "Deshake",
            &mut repair.deshake_smoothing, 0..=100, 1,
            "vid.stab smoothing: 0-100 frames. Default 25; higher values smooth over a wider time window. Automatic edge-hiding zoom remains enabled. This is not a pixel crop or search range. Legacy Deshake fallback cannot apply this smoothing setting.",
        );
        rows[2] = repair_row(
            ui, &mut repair.denoise, "Denoise",
            &mut repair.denoise_strength, 1..=6, 1,
            "Denoise strength: 1-6. Default 2. May soften detail.",
        );
        rot_rects = rotation_row(ui, rotation);
    });
    (rows, rot_rects, panel.response.rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(
        ctx: &egui::Context, repair: &mut RepairSettings, width: f32, events: Vec<egui::Event>,
    ) -> (egui::FullOutput, [[egui::Rect; 4]; 3], egui::Rect) {
        let mut rotation = VideoRotation::Auto;
        let (output, rows, _, panel) = draw_with_rotation(ctx, repair, &mut rotation, width, events);
        (output, rows, panel)
    }

    fn draw_with_rotation(
        ctx: &egui::Context,
        repair: &mut RepairSettings,
        rotation: &mut VideoRotation,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, [[egui::Rect; 4]; 3], [egui::Rect; 3], egui::Rect) {
        let mut geometry = None;
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(width + 16.0, 400.0),
            )),
            events, ..Default::default()
        }, |ctx| {
            crate::ui_style::apply_text_size_floor(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                geometry = Some(show(ui, repair, rotation));
            });
        });
        let (rows, rot_rects, panel) = geometry.unwrap();
        (output, rows, rot_rects, panel)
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
            1 => repair.deshake_smoothing,
            _ => repair.denoise_strength,
        }
    }

    #[test]
    fn inline_repair_keeps_width_and_fonts_but_removes_explanation_height_and_deblock() {
        for width in [215.0, 340.0] {
            let ctx = egui::Context::default();
            let mut repair = RepairSettings::default();
            let before = repair;
            for _ in 0..3 { let _ = draw(&ctx, &mut repair, width, Vec::new()); }
            let (output, rows, panel) = draw(&ctx, &mut repair, width, Vec::new());
            assert_eq!(repair, before);
            assert!(repair.enabled_names().is_empty());
            assert!(panel.width() >= width - 1.0 && panel.width() <= width + 1.0,
                "Repair must retain its column width: {panel:?}, width={width}");
            assert!(panel.height() < 160.0, "Only a heading, three stacked repair rows, and rotation: {panel:?}");
            let edge = 1.5 * ctx.style().spacing.icon_width;
            for row in rows {
                assert!(row[0].right() <= row[1].left());
                assert!(row[1].right() <= row[2].left());
                assert!(row[2].right() <= row[3].left(), "Value must precede the adjacent stepper pair");
                for button in &row[2..] {
                    assert!((button.width() - edge).abs() <= 1.0, "{button:?}, edge={edge}");
                    assert!((button.height() - edge).abs() <= 1.0);
                    assert!((button.center().y - row[1].center().y).abs() <= 1.0);
                    assert!(panel.contains_rect(*button), "No control may spill out of the frame");
                }
            }
            assert!(rows[1][0].top() > rows[0][0].bottom(), "Deshake stacks below Deflicker");
            assert!(rows[2][0].top() > rows[1][0].bottom(), "Denoise stacks below Deshake");
            assert!((rows[1][0].left() - rows[0][0].left()).abs() <= 1.0);
            assert!((rows[2][0].left() - rows[0][0].left()).abs() <= 1.0);
            assert!((rows[1][1].left() - rows[0][1].left()).abs() <= 1.0, "Numeric fields align vertically");
            assert!((rows[2][1].left() - rows[0][1].left()).abs() <= 1.0, "Numeric fields align vertically");
            let texts: Vec<_> = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape { Some(text) } else { None }
            }).collect();
            for label in ["Repair", "Deflicker", "Deshake", "Denoise"] {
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
        for width in [215.0, 340.0] {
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
                (0, 2, 30, 1, 10), (1, 0, 100, 1, 25), (2, 1, 6, 1, 2),
            ] {
                let (_, rows, _) = draw(&ctx, &mut repair, width, Vec::new());
                let unchanged = [repair.deflicker_frames, repair.deshake_smoothing, repair.denoise_strength];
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
        for _ in 0..3 { let _ = draw(&ctx, &mut repair, 240.0, Vec::new()); }
        for (index, input, expected) in [(0, "14", 14), (1, "37", 37), (2, "5", 5)] {
            let (_, rows, _) = draw(&ctx, &mut repair, 240.0, Vec::new());
            click(&ctx, &mut repair, 240.0, rows[index][1].center());
            let _ = draw(&ctx, &mut repair, 240.0, vec![
                egui::Event::Key {
                    key: egui::Key::A, physical_key: None, pressed: true, repeat: false,
                    modifiers: egui::Modifiers { ctrl: true, command: true, ..Default::default() },
                },
                egui::Event::Text(input.to_owned()),
            ]);
            let _ = draw(&ctx, &mut repair, 240.0, vec![egui::Event::Key {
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

    #[test]
    fn rotation_icon_buttons_cycle_and_reset_without_cw_ccw_text() {
        let ctx = egui::Context::default();
        let mut repair = RepairSettings::default();
        let mut rotation = VideoRotation::Auto;
        for _ in 0..2 {
            let _ = draw_with_rotation(&ctx, &mut repair, &mut rotation, 220.0, Vec::new());
        }
        let (output, rows, rot, _) =
            draw_with_rotation(&ctx, &mut repair, &mut rotation, 220.0, Vec::new());
        assert!(rot[0].top() > rows[2][0].bottom(), "Rotation sits under Denoise");
        assert!((rot[0].left() - rows[0][1].left()).abs() <= 1.0, "Rotation angle aligns with Repair values");
        for shape in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                let caption = text.galley.job.text.as_str();
                assert!(!caption.contains("CW") && !caption.contains("CCW"));
            }
        }
        let mut click_rot = |rot_val: &mut VideoRotation, pos: egui::Pos2| {
            for pressed in [true, false] {
                let _ = draw_with_rotation(&ctx, &mut repair, rot_val, 220.0, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos, button: egui::PointerButton::Primary, pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        };
        // Click CW icon (rot[2]): 0 -> 90 -> 180
        click_rot(&mut rotation, rot[2].center());
        assert_eq!(rotation, VideoRotation::Cw90);
        click_rot(&mut rotation, rot[2].center());
        assert_eq!(rotation, VideoRotation::Rotate180);
        // Click CCW icon (rot[1]): 180 -> 90
        click_rot(&mut rotation, rot[1].center());
        assert_eq!(rotation, VideoRotation::Cw90);
        // Click angle pill (rot[0]): resets to Auto (0°)
        click_rot(&mut rotation, rot[0].center());
        assert_eq!(rotation, VideoRotation::Auto);
    }
}