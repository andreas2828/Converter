use eframe::egui;

use crate::conversion_profiles::{quality_parameter, speed_presets_for};
#[cfg(test)]
use crate::conversion_profiles::speed_presets;
use crate::settings::OutputFormat;
use crate::gpu::GpuBrand;
use crate::settings::conversion_controls::{
    ConversionControl, LinkedControls, ManualAdjustment,
};
#[cfg(test)]
use crate::settings::conversion_controls::{MIN_QUALITY, MAX_QUALITY};

const HANDLE_RADIUS: f32 = 4.5;
const CONTROLS: [ConversionControl; 3] = [
    ConversionControl::Quality, ConversionControl::Speed, ConversionControl::Size,
];

fn measured_row_height(ui: &egui::Ui, labels: &[&str], width: f32) -> f32 {
    let font = ui.style().override_font_id.clone()
        .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
    labels.iter().map(|text| {
        ui.painter().layout(
            (*text).to_owned(), font.clone(), ui.visuals().text_color(),
            (width - 4.0).max(1.0),
        ).size().y.ceil() + 2.0
    }).fold(17.0_f32, f32::max)
}

fn caption(ui: &mut egui::Ui, text: &str, height: f32, strong: bool, muted: bool) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.set_min_height(height);
            let mut rich = egui::RichText::new(text);
            if strong {
                rich = rich.strong().color(crate::ui_style::midnight::TEXT_PRIMARY);
            } else if muted {
                rich = rich.color(crate::ui_style::midnight::TEXT_MUTED);
            }
            ui.add(egui::Label::new(rich).wrap());
        },
    );
}

#[cfg(test)]
fn native_captions(controls: &LinkedControls, backend: Option<GpuBrand>) -> [String; 2] {
    native_captions_for(controls, backend, OutputFormat::H264)
}

fn native_captions_for(
    controls: &LinkedControls, backend: Option<GpuBrand>, format: OutputFormat,
) -> [String; 2] {
    let controls = controls.effective_for_format(format);
    let presets = speed_presets_for(format, backend);
    [
        format!("({}{})", quality_parameter(backend), controls.quality_crf()),
        format!("({})", presets[controls.speed_index(presets.len() as u8) as usize]),
    ]
}

struct SliderSlot {
    response: egui::Response,
    painter: egui::Painter,
    value_rect: egui::Rect,
}

#[derive(Clone)]
struct InputGesture {
    index: usize,
    backend: Option<GpuBrand>,
    format: OutputFormat,
    pointer: bool,
    active: bool,
    started: f64,
    applied_at: f64,
    request: u8,
    adjustment: ManualAdjustment,
}

impl InputGesture {
    fn new(
        index: usize,
        backend: Option<GpuBrand>,
        format: OutputFormat,
        pointer: bool,
        time: f64,
        controls: &LinkedControls,
    ) -> Self {
        Self {
            index, backend, format, pointer, active: true, started: time,
            applied_at: f64::NEG_INFINITY, request: 0,
            adjustment: controls.begin_adjustment(CONTROLS[index]),
        }
    }

    fn accepts(
        &self,
        index: usize,
        backend: Option<GpuBrand>,
        format: OutputFormat,
        pointer: bool,
        pressed: bool,
        time: f64,
    ) -> bool {
        self.index == index && self.backend == backend && self.format == format && self.pointer == pointer
            && (self.active || self.applied_at == time)
            && (!pointer || !pressed || self.started == time)
    }

    fn apply(
        &mut self,
        controls: &mut LinkedControls,
        value: u8,
        speed_positions: u8,
        time: f64,
    ) {
        self.request = value;
        self.applied_at = time;
        let native = match CONTROLS[self.index] {
            ConversionControl::Quality => controls.quality_limits().1 - value,
            ConversionControl::Speed => speed_positions - 1 - value,
            ConversionControl::Size => value,
        };
        self.adjustment.update(controls, native, speed_positions);
    }
}

fn slider_column(
    ui: &mut egui::Ui,
    content_width: f32,
    heights: [f32; 4],
    title: &str,
    top: &str,
    bottom: &str,
) -> SliderSlot {
    crate::ui_style::midnight::slider_card_frame().show(ui, |ui| {
        ui.set_width(content_width);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            caption(ui, title, heights[0], true, false);
            caption(ui, top, heights[1], false, true);
            // Collect input now and paint handles only after resolving all input.
            let (_, response) = ui.allocate_exact_size(
                egui::vec2(36.0, 160.0), egui::Sense::click_and_drag(),
            );
            caption(ui, bottom, heights[2], false, true);
            let (value_rect, _) = ui.allocate_exact_size(
                egui::vec2(content_width, heights[3]), egui::Sense::hover(),
            );
            SliderSlot { response, painter: ui.painter().clone(), value_rect }
        }).inner
    }).inner
}

fn rail_y(rect: egui::Rect, value: u8, maximum: u8) -> f32 {
    let top = rect.top() + HANDLE_RADIUS;
    let bottom = rect.bottom() - HANDLE_RADIUS;
    bottom - (bottom - top) * f32::from(value) / f32::from(maximum)
}

fn pointer_value(rect: egui::Rect, y: f32, maximum: u8) -> u8 {
    let top = rect.top() + HANDLE_RADIUS;
    let bottom = rect.bottom() - HANDLE_RADIUS;
    (((bottom - y) / (bottom - top)).clamp(0.0, 1.0) * f32::from(maximum))
        .round() as u8
}

fn ui_values(controls: &LinkedControls, speed_positions: u8) -> [u8; 3] {
    [
        controls.quality_limits().1 - controls.quality_crf(),
        speed_positions - 1 - controls.speed_index(speed_positions),
        controls.size_level_for(speed_positions),
    ]
}





#[cfg(test)]
fn panel(
    ui: &mut egui::Ui, controls: &mut LinkedControls, backend: Option<GpuBrand>,
) -> (bool, [egui::Rect; 3]) {
    panel_for_format(ui, controls, backend, OutputFormat::H264)
}

fn panel_for_format(
    ui: &mut egui::Ui,
    controls: &mut LinkedControls,
    backend: Option<GpuBrand>,
    format: OutputFormat,
) -> (bool, [egui::Rect; 3]) {
    let before = controls.clone();
    controls.synchronize_scenario(format, backend);
    let mut rectangles = [egui::Rect::NOTHING; 3];
    let presets = speed_presets_for(format, backend);
    let speed_positions = presets.len() as u8;
    let (minimum_quality, maximum_quality) = controls.quality_limits();
    let maxima = [maximum_quality - minimum_quality, speed_positions - 1, 60];
    let titles = ["Quality", "Speed", "Size"];
    let tops = ["Best but big", "Slow but small", "Small file"];
    let bottoms = ["Worst but small", "Fast but big", "Big file"];
    let column_width = ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).max(1.0);
    let font = ui.style().override_font_id.clone()
        .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
    let largest_quality = format!("({}{})", quality_parameter(backend), maximum_quality);
    let preset_labels: Vec<_> = presets.iter().map(|preset| format!("({preset})")).collect();
    let mut value_labels = vec![largest_quality.as_str()];
    value_labels.extend(preset_labels.iter().map(String::as_str));
    let widest_text = titles.iter().chain(tops.iter()).chain(bottoms.iter())
        .chain(value_labels.iter())
        .map(|text| ui.painter().layout(
            (*text).to_owned(), font.clone(), ui.visuals().text_color(), f32::INFINITY,
        ).size().x.ceil() + 4.0)
        .fold(24.0_f32, f32::max);
    // All three frames use the widest label, with identical padding and row
    // heights. When space is tight, wrap at one common width without shrinking text.
    let content_width = widest_text.min((column_width - 14.0).max(24.0));
    let heights = [
        measured_row_height(ui, &titles, content_width),
        measured_row_height(ui, &tops, content_width),
        measured_row_height(ui, &bottoms, content_width),
        measured_row_height(ui, &value_labels, content_width) + 4.0,
    ];


    ui.push_id("linked_conversion_controls", |ui| {
        let mut slots = Vec::with_capacity(3);
        ui.columns(3, |columns| {
            for index in 0..3 {
                let slot = slider_column(
                    &mut columns[index], content_width, heights,
                    titles[index], tops[index], bottoms[index],
                );
                rectangles[index] = slot.response.rect;
                slots.push(slot);
            }
        });

        let id = ui.id().with("input_gesture");
        let mut gesture = ui.data_mut(|data| data.get_temp::<InputGesture>(id));
        let (time, focused, pointer_down, pressed, keys_down, up, down) = ui.input(|input| (
            input.time,
            input.focused,
            input.pointer.primary_down(),
            input.pointer.primary_pressed(),
            input.key_down(egui::Key::ArrowUp) || input.key_down(egui::Key::ArrowDown),
            input.num_presses(egui::Key::ArrowUp),
            input.num_presses(egui::Key::ArrowDown),
        ));
        if !ui.is_enabled() || !focused
            || gesture.as_ref().map_or(false, |state| state.backend != backend || state.format != format)
        {
            gesture = None;
        }

        let pointer_owner = slots.iter().position(|slot| {
            slot.response.enabled() && focused && (
                (pointer_down && slot.response.is_pointer_button_down_on())
                || slot.response.drag_stopped_by(egui::PointerButton::Primary)
                || slot.response.clicked_by(egui::PointerButton::Primary)
            )
        });

        if let Some(index) = pointer_owner {
            slots[index].response.request_focus();
            let reuse = gesture.as_ref().map_or(false, |state| {
                state.accepts(index, backend, format, true, pressed, time)
            });
            if !reuse {
                gesture = Some(InputGesture::new(index, backend, format, true, time, controls));
            }
            if let Some(position) = slots[index].response.interact_pointer_pos()
                .or_else(|| ui.input(|input| input.pointer.interact_pos()))
            {
                let value = pointer_value(rectangles[index], position.y, maxima[index]);
                if let Some(state) = &mut gesture {
                    state.apply(controls, value, speed_positions, time);
                }
            }
        } else if !pointer_down && ui.is_enabled() && focused && (up != 0 || down != 0) {
            if let Some(index) = slots.iter().position(|slot| slot.response.has_focus()) {
                let reuse = gesture.as_ref().map_or(false, |state| {
                    state.accepts(index, backend, format, false, false, time)
                });
                if !reuse {
                    gesture = Some(InputGesture::new(index, backend, format, false, time, controls));
                }
                let current = ui_values(controls, speed_positions)[index];
                if let Some(state) = &mut gesture {
                    // A repeated egui layout pass must not apply a key twice.
                    let value = if state.applied_at == time {
                        state.request
                    } else {
                        (i32::from(current) + up as i32 - down as i32)
                            .clamp(0, i32::from(maxima[index])) as u8
                    };
                    state.apply(controls, value, speed_positions, time);
                }
            }
        }

        if let Some(state) = &mut gesture {
            state.active = if state.pointer {
                pointer_down && focused && ui.is_enabled()
            } else {
                keys_down && slots[state.index].response.has_focus() && ui.is_enabled()
            };
        }

        // All handles and native captions below are derived from ONE accepted
        // model after input resolution.
        let values = ui_values(controls, speed_positions);
        let defaults = LinkedControls::for_scenario(format, backend);
        let default_values = ui_values(&defaults, speed_positions);
        let native = native_captions_for(controls, backend, format);

        for index in 0..3 {
            let slot = &mut slots[index];
            let rect = rectangles[index];
            let x = rect.center().x;
            let enabled = slot.response.enabled();
            let top_y = rail_y(rect, maxima[index], maxima[index]);
            let bottom_y = rail_y(rect, 0, maxima[index]);
            let handle_y = rail_y(rect, values[index], maxima[index]);

            let rail_bg = if enabled {
                crate::ui_style::midnight::RAIL_BG
            } else {
                egui::Color32::from_gray(55)
            };
            let tick_color = if enabled {
                crate::ui_style::midnight::RAIL_TICK
            } else {
                egui::Color32::from_gray(50)
            };
            let active_fill = if enabled {
                crate::ui_style::midnight::RAIL_FILL
            } else {
                egui::Color32::from_gray(95)
            };
            let focus_ring = if enabled {
                crate::ui_style::midnight::ACCENT_CYAN
            } else {
                egui::Color32::from_gray(95)
            };

            // Full track background (rounded 3.5px studio rail).
            slot.painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x - 1.75, top_y),
                    egui::pos2(x + 1.75, bottom_y),
                ),
                egui::CornerRadius::same(2),
                rail_bg,
            );
            // Active Nordic steel-blue fill from bottom up to the current handle.
            if bottom_y > handle_y {
                slot.painter.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x - 1.75, handle_y),
                        egui::pos2(x + 1.75, bottom_y),
                    ),
                    egui::CornerRadius::same(2),
                    active_fill,
                );
            }

            let marks = if maxima[index] <= 20 { maxima[index] } else { 8 };
            for step in 0..=marks {
                let y = rail_y(rect, step, marks);
                for direction in [-1.0_f32, 1.0] {
                    slot.painter.line_segment([
                        egui::pos2(x + direction * 7.0, y),
                        egui::pos2(x + direction * 11.5, y),
                    ], egui::Stroke::new(1.0, tick_color));
                }
            }

            // Warm gold triangle marker on the left of the rail indicating the scenario default.
            let default_y = rail_y(rect, default_values[index], maxima[index]);
            let marker_color = if enabled {
                crate::ui_style::midnight::ACCENT_AMBER
            } else {
                egui::Color32::from_gray(120)
            };
            slot.painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(x - 15.0, default_y - 4.0),
                    egui::pos2(x - 15.0, default_y + 4.0),
                    egui::pos2(x - 8.5, default_y),
                ],
                marker_color,
                egui::Stroke::NONE,
            ));

            let center = egui::pos2(x, handle_y);
            slot.painter.circle_filled(
                center + egui::vec2(0.0, 0.8),
                HANDLE_RADIUS + 2.5,
                egui::Color32::from_black_alpha(38),
            );
            if slot.response.hovered() || slot.response.has_focus() {
                slot.painter.circle_stroke(
                    center, HANDLE_RADIUS + 3.0,
                    egui::Stroke::new(1.5, focus_ring),
                );
            }
            slot.painter.circle(
                center,
                HANDLE_RADIUS,
                if enabled { egui::Color32::from_rgb(242, 246, 252) } else { egui::Color32::from_gray(145) },
                egui::Stroke::new(1.25, active_fill),
            );
            let pill_text = if let Some(text) = native.get(index) {
                text.clone()
            } else {
                match values[2] {
                    42..=60 => "Smaller".to_owned(),
                    18..=41 => "Balanced".to_owned(),
                    _ => "Larger".to_owned(),
                }
            };
            let color = if enabled {
                crate::ui_style::midnight::TEXT_PRIMARY
            } else {
                ui.visuals().text_color()
            };
            let galley = slot.painter.layout(
                pill_text, font.clone(), color, slot.value_rect.width(),
            );
            let pill_w = (galley.size().x + 12.0).clamp(46.0, slot.value_rect.width() + 8.0);
            let pill_h = (galley.size().y + 4.0).min(slot.value_rect.height());
            let pill_rect = egui::Rect::from_center_size(
                slot.value_rect.center(),
                egui::vec2(pill_w, pill_h),
            );
            slot.painter.rect(
                pill_rect,
                egui::CornerRadius::same(9),
                crate::ui_style::midnight::PILL_BG,
                egui::Stroke::new(1.0, crate::ui_style::midnight::PILL_BORDER),
                egui::StrokeKind::Inside,
            );
            let origin = pill_rect.center() - galley.size() / 2.0;
            slot.painter.galley(origin, galley, color);
            if *controls != before {
                slot.response.mark_changed();
            }
            let accessible_value = match index {
                0 => controls.quality_crf(),
                1 => controls.speed_index(speed_positions),
                _ => controls.size_level_for(speed_positions),
            };
            slot.response.widget_info(|| egui::WidgetInfo::slider(
                slot.response.enabled(), f64::from(accessible_value),
                format!("{}; arrow marks the scenario default", titles[index]),
            ));
        }

        ui.data_mut(|data| {
            if let Some(state) = gesture {
                // Keep the completed transaction for repeated layout passes
                // in this same frame; a new press starts a new transaction.
                data.insert_temp(id, state);
            } else {
                data.remove::<InputGesture>(id);
            }
        });
    });
    let changed = *controls != before;
    if changed {
        ui.ctx().request_repaint();
    }
    (changed, rectangles)
}

#[cfg(test)]
#[path = "conversion_controls_scenario_tests.rs"]
mod scenario_tests;

pub(super) fn show(
    ui: &mut egui::Ui,
    controls: &mut LinkedControls,
    backend: Option<GpuBrand>,
    format: OutputFormat,
) -> bool {
    panel_for_format(ui, controls, backend, format).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::conversion_controls::ConversionControl;

    fn frame(
        ctx: &egui::Context,
        controls: &mut LinkedControls,
        backend: Option<GpuBrand>,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (bool, [egui::Rect; 3]) {
        let mut result = None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(width + 16.0, 480.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            crate::ui_style::apply_text_size_floor(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(width);
                result = Some(panel(ui, controls, backend));
            });
        });
        result.unwrap()
    }

    fn click(
        ctx: &egui::Context,
        controls: &mut LinkedControls,
        backend: Option<GpuBrand>,
        position: egui::Pos2,
    ) {
        frame(ctx, controls, backend, 330.0, vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        frame(ctx, controls, backend, 330.0, vec![
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }

    #[test]
    fn all_backend_panels_render_without_changing_controls_or_manual_history() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            for width in [300.0, 380.0] {
                let ctx = egui::Context::default();
                let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
                let before = controls.clone();
                let (changed, rectangles) = frame(&ctx, &mut controls, backend, width, Vec::new());
                assert!(!changed);
                assert_eq!(controls, before);
                for rect in rectangles {
                    assert!(rect.height() > rect.width());
                    assert!(rect.left() >= 0.0);
                    assert!(rect.right() <= width + 16.0);
                }
                assert!(rectangles[0].center().x < rectangles[1].center().x);
                assert!(rectangles[1].center().x < rectangles[2].center().x);
                assert!((rectangles[0].top() - rectangles[1].top()).abs() <= 1.0);
                assert!((rectangles[1].top() - rectangles[2].top()).abs() <= 1.0);
            }
        }
    }

    #[test]
    fn enlarged_fonts_keep_all_slider_rails_aligned_without_shrinking_text() {
        for font_size in [16.0, 20.0, 24.0] {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| {
                style.text_styles.insert(
                    egui::TextStyle::Body, egui::FontId::proportional(font_size),
                );
            });
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
            let before = controls.clone();
            let (changed, rectangles) = frame(&ctx, &mut controls, None, 300.0, Vec::new());
            assert!(!changed);
            assert_eq!(controls, before);
            assert!((rectangles[0].top() - rectangles[1].top()).abs() <= 1.0);
            assert!((rectangles[1].top() - rectangles[2].top()).abs() <= 1.0);
            assert!(egui::TextStyle::Body.resolve(&ctx.style()).size >= font_size);
        }
    }

    #[test]
    fn pointer_quality_endpoints_are_integer20_at_top_and30_at_bottom() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
        let (_, rectangles) = frame(&ctx, &mut controls, None, 330.0, Vec::new());
        let quality = rectangles[0];
        click(&ctx, &mut controls, None, egui::pos2(quality.center().x, quality.top() + 1.0));
        assert_eq!(controls.quality_crf(), 20);
        click(&ctx, &mut controls, None, egui::pos2(quality.center().x, quality.bottom() - 1.0));
        assert_eq!(controls.quality_crf(), MAX_QUALITY);
    }

    #[test]
    fn pointer_speed_endpoints_follow_each_backend_step_count() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
            let (_, rectangles) = frame(&ctx, &mut controls, backend, 330.0, Vec::new());
            let speed = rectangles[1];
            let positions = speed_presets(backend).len() as u8;
            click(&ctx, &mut controls, backend, egui::pos2(speed.center().x, speed.top() + 1.0));
            assert_eq!(controls.speed_index(positions), 0);
            click(&ctx, &mut controls, backend, egui::pos2(speed.center().x, speed.bottom() - 1.0));
            assert_eq!(controls.speed_index(positions), positions - 1);
        }
    }

    #[test]
    fn pointer_size_then_best_quality_recomputes_size_instead_of_preserving_it() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
        let (_, rectangles) = frame(&ctx, &mut controls, None, 330.0, Vec::new());
        let size = rectangles[2];
        click(&ctx, &mut controls, None, egui::pos2(size.center().x, size.top() + 1.0));
        assert_eq!(controls.size_level(), 60);
        assert!(controls.manually_adjusted(ConversionControl::Size));
        assert!(!controls.manually_adjusted(ConversionControl::Quality));
        assert!(!controls.manually_adjusted(ConversionControl::Speed));
        let quality = rectangles[0];
        click(&ctx, &mut controls, None, egui::pos2(quality.center().x, quality.top() + 1.0));
        assert_eq!(controls.quality_crf(), 20);
        assert_eq!(controls.speed_index(5), 0);
        assert_eq!(controls.size_level(), 30);
        assert!(!controls.manually_adjusted(ConversionControl::Speed));
    }

    #[test]
    fn screenshot_best_quality_and_slowest_speed_paint_size_at_the_midpoint() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
            let positions = speed_presets(backend).len() as u8;
            controls.set_quality_crf(20);
            controls.set_speed_index(positions - 1, positions);
            let ((_, rectangles), _) = painted_frame(&ctx, &mut controls, backend, Vec::new());
            let top = egui::pos2(rectangles[1].center().x, rectangles[1].top() + 1.0);
            let ((_, rectangles), output) =
                painted_frame(&ctx, &mut controls, backend, pointer(top, true));
            assert_eq!(controls.quality_crf(), 20);
            assert_eq!(controls.speed_index(positions), 0);
            assert_eq!(controls.size_level_for(positions), 30);
            assert_painted_state(&output, rectangles, &controls, backend);
            let accepted = controls.clone();
            let ((_, rectangles), output) =
                painted_frame(&ctx, &mut controls, backend, pointer(top, false));
            assert_eq!(controls, accepted);
            assert_painted_state(&output, rectangles, &controls, backend);
        }
    }

    #[test]
    fn keyboard_up_moves_toward_better_quality_in_whole_steps() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
        let (_, rectangles) = frame(&ctx, &mut controls, None, 330.0, Vec::new());
        click(&ctx, &mut controls, None, rectangles[0].center());
        let before = controls.quality_crf();
        assert!(before > 20);
        frame(&ctx, &mut controls, None, 330.0, vec![
            egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(controls.quality_crf(), before - 1);
        frame(&ctx, &mut controls, None, 330.0, vec![
            egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(controls.quality_crf(), before);
    }

    #[test]
    fn pointer_drag_pushes_the_previously_adjusted_size_slider_when_needed() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
        let (_, rectangles) = frame(&ctx, &mut controls, None, 330.0, Vec::new());
        click(&ctx, &mut controls, None, rectangles[2].center());
        let previous_size = controls.size_level();
        assert!(previous_size < 60);

        let quality = rectangles[0];
        click(&ctx, &mut controls, None,
            egui::pos2(quality.center().x, quality.bottom() - 1.0));
        assert!(controls.size_level() >= previous_size);
        assert_eq!(controls.quality_crf(), MAX_QUALITY);

        let before = controls.clone();
        frame(&ctx, &mut controls, None, 330.0, Vec::new());
        assert_eq!(controls, before);
    }

    fn painted_frame(
        ctx: &egui::Context,
        controls: &mut LinkedControls,
        backend: Option<GpuBrand>,
        events: Vec<egui::Event>,
    ) -> ((bool, [egui::Rect; 3]), egui::FullOutput) {
        let mut result = None;
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(346.0, 480.0),
            )),
            events,
            ..Default::default()
        }, |ctx| {
            crate::ui_style::apply_text_size_floor(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(330.0);
                result = Some(panel(ui, controls, backend));
            });
        });
        (result.unwrap(), output)
    }

    fn pointer(position: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    fn assert_painted_state(
        output: &egui::FullOutput,
        rectangles: [egui::Rect; 3],
        controls: &LinkedControls,
        backend: Option<GpuBrand>,
    ) {
        fn inspect(
            shape: &egui::epaint::Shape,
            circles: &mut Vec<egui::Pos2>,
            texts: &mut Vec<String>,
        ) {
            match shape {
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        inspect(shape, circles, texts);
                    }
                }
                egui::epaint::Shape::Circle(circle)
                    if (circle.radius - HANDLE_RADIUS).abs() < 0.01 =>
                {
                    circles.push(circle.center);
                }
                egui::epaint::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                _ => {}
            }
        }
        let mut circles = Vec::new();
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            inspect(&clipped.shape, &mut circles, &mut texts);
        }
        assert_eq!(circles.len(), 3);
        let presets = speed_presets(backend);
        let maximum = presets.len() as u8 - 1;
        let index = controls.speed_index(presets.len() as u8);
        let values = [MAX_QUALITY - controls.quality_crf(), maximum - index, controls.size_level_for(presets.len() as u8)];
        let maxima = [MAX_QUALITY - MIN_QUALITY, maximum, 60];
        for column in 0..3 {
            let rect = rectangles[column];
            let top = rect.top() + HANDLE_RADIUS;
            let bottom = rect.bottom() - HANDLE_RADIUS;
            let expected_y = bottom - (bottom - top)
                * f32::from(values[column]) / f32::from(maxima[column]);
            assert!(circles.iter().any(|center| {
                (center.x - rect.center().x).abs() < 0.1
                    && (center.y - expected_y).abs() < 0.1
            }), "painted handle disagrees with accepted column {column}");
        }
        for expected in native_captions(controls, backend) {
            assert!(texts.iter().any(|text| text == &expected),
                "missing current native caption: {expected}");
        }
        for expected in [
            "Quality", "Speed", "Size",
            "Best but big", "Slow but small", "Small file",
            "Worst but small", "Fast but big", "Big file",
        ] {
            assert!(texts.iter().any(|text| text == expected), "missing label: {expected}");
        }
        assert!(!texts.iter().any(|text| {
            text.contains("Relative only") || text.contains("(/")
                || text.contains("(1/") || text.contains("(2/")
                || text.contains("(3/") || text.contains("(4/")
                || text.contains("(5/") || text.contains("(6/")
                || text.contains("(7/") || text.starts_with("QP ")
                || text.starts_with("CRF ")
        }));

        fn collect_frames(shape: &egui::epaint::Shape, frames: &mut Vec<egui::Rect>) {
            match shape {
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect_frames(shape, frames);
                    }
                }
                egui::epaint::Shape::Rect(shape) if shape.stroke.width > 0.0 => {
                    frames.push(shape.rect);
                }
                _ => {}
            }
        }
        let mut frames = Vec::new();
        for clipped in &output.shapes {
            collect_frames(&clipped.shape, &mut frames);
        }
        let frames: Vec<_> = frames.into_iter().filter(|frame| {
            rectangles.iter().filter(|rail| frame.contains_rect(**rail)).count() == 1
        }).collect();
        assert_eq!(frames.len(), 3, "each slider must have its own visible frame");
        for frame in &frames[1..] {
            assert!((frame.width() - frames[0].width()).abs() <= 1.0);
            assert!((frame.height() - frames[0].height()).abs() <= 1.0);
            assert!((frame.top() - frames[0].top()).abs() <= 1.0);
        }
    }

    #[test]
    fn later_column_changes_are_painted_in_all_columns_in_the_same_frame() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
            let ((_, rectangles), _) = painted_frame(&ctx, &mut controls, backend, Vec::new());
            let position = egui::pos2(rectangles[2].center().x, rectangles[2].top() + 1.0);
            let ((changed, rectangles), output) =
                painted_frame(&ctx, &mut controls, backend, pointer(position, true));
            assert!(changed);
            assert_eq!(controls.size_level(), 60);
            assert_painted_state(&output, rectangles, &controls, backend);
        }
    }

    #[test]
    fn held_endpoint_release_and_regrab_do_not_freeze_or_paint_rejected_values() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
        controls.set_size_level(43);
        let ((_, rectangles), _) = painted_frame(&ctx, &mut controls, None, Vec::new());
        let bottom = egui::pos2(rectangles[0].center().x, rectangles[0].bottom() - 1.0);
        let ((_, rectangles), output) =
            painted_frame(&ctx, &mut controls, None, pointer(bottom, true));
        assert_eq!(controls.quality_crf(), MAX_QUALITY);
        assert_painted_state(&output, rectangles, &controls, None);
        let accepted = controls.clone();

        let outside = bottom + egui::vec2(0.0, 45.0);
        for _ in 0..3 {
            let ((_, rectangles), output) = painted_frame(
                &ctx, &mut controls, None, vec![egui::Event::PointerMoved(outside)],
            );
            assert_eq!(controls, accepted);
            assert_painted_state(&output, rectangles, &controls, None);
        }
        let ((_, rectangles), output) =
            painted_frame(&ctx, &mut controls, None, pointer(outside, false));
        assert_eq!(controls, accepted);
        assert_painted_state(&output, rectangles, &controls, None);

        let ((changed, rectangles), output) =
            painted_frame(&ctx, &mut controls, None, pointer(bottom, true));
        assert!(!changed);
        assert_eq!(controls.quality_crf(), MAX_QUALITY);
        assert_painted_state(&output, rectangles, &controls, None);
        let accepted = controls.clone();
        let ((_, rectangles), output) =
            painted_frame(&ctx, &mut controls, None, pointer(bottom, false));
        assert_eq!(controls, accepted);
        assert_painted_state(&output, rectangles, &controls, None);
    }

    #[test]
    fn speed_handle_and_native_caption_agree_during_held_input_for_every_backend() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
            controls.set_size_level(43);
            let initial_size = controls.size_level_for(speed_presets(backend).len() as u8);
            let ((_, rectangles), _) = painted_frame(&ctx, &mut controls, backend, Vec::new());
            let top = egui::pos2(rectangles[1].center().x, rectangles[1].top() + 1.0);
            let ((_, rectangles), output) =
                painted_frame(&ctx, &mut controls, backend, pointer(top, true));
            assert!(controls.size_level_for(speed_presets(backend).len() as u8) >= initial_size);
            assert_painted_state(&output, rectangles, &controls, backend);
            let accepted = controls.clone();
            let ((_, rectangles), output) =
                painted_frame(&ctx, &mut controls, backend, pointer(top, false));
            assert_eq!(controls, accepted);
            assert_painted_state(&output, rectangles, &controls, backend);
        }
    }
    #[test]
    fn native_value_captions_follow_every_quality_and_backend_preset() {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let mut controls = LinkedControls::for_scenario(OutputFormat::H264, backend);
            let presets = speed_presets(backend);
            for quality in MIN_QUALITY..=MAX_QUALITY {
                controls.set_quality_crf(quality);
                let captions = native_captions(&controls, backend);
                assert_eq!(captions[0], format!("({}{})", quality_parameter(backend), quality));
                assert_eq!(captions[1], format!("({})", presets[controls.speed_index(presets.len() as u8) as usize]));
            }
            for (index, preset) in presets.iter().enumerate() {
                controls.set_speed_index(index as u8, presets.len() as u8);
                let captions = native_captions(&controls, backend);
                assert_eq!(captions[1], format!("({preset})"));
                assert_eq!(controls.quality_crf(), MAX_QUALITY);
            }
        }
    }

    #[test]
    fn nvidia_qp30_and_p7_are_painted_from_the_accepted_controls() {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(OutputFormat::H264, Some(GpuBrand::Nvidia));
        controls.set_quality_crf(MAX_QUALITY);
        controls.set_speed_index(0, 7);
        let ((_, rectangles), output) =
            painted_frame(&ctx, &mut controls, Some(GpuBrand::Nvidia), Vec::new());
        assert_eq!(native_captions(&controls, Some(GpuBrand::Nvidia)), ["(QP30)", "(p7)"]);
        assert_painted_state(&output, rectangles, &controls, Some(GpuBrand::Nvidia));
    }
    #[test]
    fn compact_caption_rows_remove_spare_height_without_shrinking_fonts() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let font = egui::TextStyle::Body.resolve(ui.style());
                let glyph_height = ui.painter().layout(
                    "QP40".to_owned(), font.clone(), ui.visuals().text_color(), 96.0,
                ).size().y;
                let height = measured_row_height(ui, &["QP40"], 100.0);
                assert!(height >= glyph_height);
                assert!(height < 34.0);
                assert_eq!(egui::TextStyle::Body.resolve(ui.style()), font);
            });
        });
    }
    #[test]
    fn cpu_av1_caption_uses_cpu_used_steps_instead_of_x264_preset_names() {
        let mut controls = LinkedControls::for_scenario(OutputFormat::Av1, None);
        for (index, expected) in ["0", "2", "4", "6", "8"].into_iter().enumerate() {
            controls.set_speed_index(index as u8, 5);
            let captions = native_captions_for(&controls, None, OutputFormat::Av1);
            assert_eq!(captions[0], "(CRF32)");
            assert_eq!(captions[1], format!("({expected})"));
        }
        assert_eq!(
            native_captions_for(&LinkedControls::for_scenario(OutputFormat::Av1, Some(GpuBrand::Nvidia)), Some(GpuBrand::Nvidia), OutputFormat::Av1),
            ["(QP32)", "(p7)"],
        );
    }

    #[test]
    fn a_gesture_from_another_codec_cannot_be_reused() {
        let controls = LinkedControls::default();
        let gesture = InputGesture::new(0, None, OutputFormat::H264, true, 1.0, &controls);
        assert!(gesture.accepts(0, None, OutputFormat::H264, true, false, 1.0));
        assert!(!gesture.accepts(0, None, OutputFormat::Av1, true, false, 1.0));
    }
}