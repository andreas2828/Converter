use eframe::egui;

pub mod midnight {
    use eframe::egui;

    pub const CANVAS: egui::Color32 = egui::Color32::from_rgb(13, 17, 23);
    pub const PANEL_BG: egui::Color32 = egui::Color32::from_rgb(15, 20, 28);
    pub const CARD_BG: egui::Color32 = egui::Color32::from_rgb(18, 25, 36);
    pub const WELL_BG: egui::Color32 = egui::Color32::from_rgb(11, 15, 21);
    pub const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(36, 48, 64);
    pub const CONTROL_BG: egui::Color32 = egui::Color32::from_rgb(22, 31, 44);
    pub const CONTROL_HOVER: egui::Color32 = egui::Color32::from_rgb(31, 44, 62);
    pub const CONTROL_ACTIVE: egui::Color32 = egui::Color32::from_rgb(26, 37, 53);
    pub const CONTROL_BORDER: egui::Color32 = egui::Color32::from_rgb(48, 64, 86);
    pub const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(228, 235, 244);
    pub const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(142, 158, 178);
    pub const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
    pub const ACCENT_CYAN_FILL: egui::Color32 = egui::Color32::from_rgb(36, 146, 214);
    pub const ACCENT_CYAN_HOVER: egui::Color32 = egui::Color32::from_rgb(56, 172, 238);
    pub const ACCENT_CYAN_DOWN: egui::Color32 = egui::Color32::from_rgb(28, 122, 184);
    pub const ACCENT_AMBER: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);
    pub const ACCENT_AMBER_TEXT: egui::Color32 = egui::Color32::from_rgb(255, 168, 38);
    pub const DROP_BG: egui::Color32 = egui::Color32::from_rgb(38, 29, 17);
    pub const DROP_BORDER: egui::Color32 = egui::Color32::from_rgb(138, 92, 26);
    pub const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
    pub const STATUS_GREEN_BG: egui::Color32 = egui::Color32::from_rgb(16, 37, 30);
    pub const STATUS_GREEN_BORDER: egui::Color32 = egui::Color32::from_rgb(35, 92, 69);
    pub const STATUS_RED: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
    pub const STATUS_RED_BG: egui::Color32 = egui::Color32::from_rgb(44, 20, 24);
    pub const STATUS_RED_BORDER: egui::Color32 = egui::Color32::from_rgb(120, 44, 48);
    pub const STATUS_AMBER_BG: egui::Color32 = egui::Color32::from_rgb(42, 31, 16);
    pub const STATUS_AMBER_BORDER: egui::Color32 = egui::Color32::from_rgb(122, 84, 24);
    pub const RAIL_BG: egui::Color32 = egui::Color32::from_rgb(38, 51, 68);
    pub const RAIL_TICK: egui::Color32 = egui::Color32::from_rgb(54, 71, 94);

    pub fn apply_theme(ctx: &egui::Context) {
        let already_applied =
            ctx.style_of(egui::Theme::Dark).visuals.panel_fill == CANVAS
                && ctx.theme() == egui::Theme::Dark;
        if !already_applied {
            ctx.set_theme(egui::Theme::Dark);
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = CANVAS;
            visuals.window_fill = CARD_BG;
            visuals.extreme_bg_color = WELL_BG;
            visuals.faint_bg_color = CARD_BG;
            visuals.code_bg_color = WELL_BG;
            visuals.override_text_color = Some(TEXT_PRIMARY);
            visuals.window_corner_radius = egui::CornerRadius::same(8);
            visuals.menu_corner_radius = egui::CornerRadius::same(6);
            visuals.window_stroke = egui::Stroke::new(1.0, CARD_BORDER);
            visuals.selection.bg_fill = ACCENT_CYAN_FILL;
            visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

            visuals.widgets.noninteractive.bg_fill = CARD_BG;
            visuals.widgets.noninteractive.weak_bg_fill = CARD_BG;
            visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, CARD_BORDER);
            visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
            visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);

            visuals.widgets.inactive.bg_fill = CONTROL_BG;
            visuals.widgets.inactive.weak_bg_fill = CONTROL_BG;
            visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, CONTROL_BORDER);
            visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
            visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);

            visuals.widgets.hovered.bg_fill = CONTROL_HOVER;
            visuals.widgets.hovered.weak_bg_fill = CONTROL_HOVER;
            visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT_CYAN);
            visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
            visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);

            visuals.widgets.active.bg_fill = CONTROL_ACTIVE;
            visuals.widgets.active.weak_bg_fill = CONTROL_ACTIVE;
            visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_CYAN);
            visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
            visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);

            visuals.widgets.open.bg_fill = CONTROL_HOVER;
            visuals.widgets.open.weak_bg_fill = CONTROL_HOVER;
            visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, ACCENT_CYAN);
            visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
            visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);

            ctx.set_visuals_of(egui::Theme::Dark, visuals);
            ctx.style_mut_of(egui::Theme::Dark, |style| {
                style.spacing.button_padding = egui::vec2(8.0, 4.0);
            });
        }
        super::apply_text_size_floor(ctx);
    }

    pub fn card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0, CARD_BORDER))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(8))
    }

    pub fn slider_card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0, CARD_BORDER))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(6, 8))
    }

    pub fn title_bar_bg() -> egui::Color32 {
        egui::Color32::from_rgb(10, 14, 20)
    }

    pub fn draw_cog_icon(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
        let outer = 6.2;
        let inner = 4.3;
        let hole = 2.0;
        let teeth = 8;
        for index in 0..teeth {
            let angle = (index as f32) * std::f32::consts::TAU / (teeth as f32);
            let dir = egui::vec2(angle.cos(), angle.sin());
            painter.line_segment(
                [center + dir * (inner - 0.3), center + dir * outer],
                egui::Stroke::new(2.0, color),
            );
        }
        painter.circle_stroke(center, inner, egui::Stroke::new(1.7, color));
        painter.circle_stroke(center, hole, egui::Stroke::new(1.2, color));
    }

    pub fn draw_window_control_icon(
        painter: &egui::Painter,
        center: egui::Pos2,
        kind: WindowControlKind,
        color: egui::Color32,
    ) {
        let stroke = egui::Stroke::new(1.3, color);
        match kind {
            WindowControlKind::Minimize => {
                painter.line_segment(
                    [center + egui::vec2(-5.0, 0.5), center + egui::vec2(5.0, 0.5)],
                    stroke,
                );
            }
            WindowControlKind::Maximize(false) => {
                let rect = egui::Rect::from_center_size(center, egui::vec2(9.0, 9.0));
                painter.rect_stroke(rect, 1.0, stroke, egui::StrokeKind::Inside);
            }
            WindowControlKind::Maximize(true) => {
                let front = egui::Rect::from_center_size(
                    center + egui::vec2(-1.2, 1.2),
                    egui::vec2(7.5, 7.5),
                );
                painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
                let back_top_left = front.left_top() + egui::vec2(2.2, -2.2);
                let back_top_right = front.right_top() + egui::vec2(2.2, -2.2);
                let back_bottom_right = front.right_bottom() + egui::vec2(2.2, -2.2);
                painter.line_segment([back_top_left, back_top_right], stroke);
                painter.line_segment([back_top_right, back_bottom_right], stroke);
            }
            WindowControlKind::Close => {
                painter.line_segment(
                    [center + egui::vec2(-4.5, -4.5), center + egui::vec2(4.5, 4.5)],
                    stroke,
                );
                painter.line_segment(
                    [center + egui::vec2(4.5, -4.5), center + egui::vec2(-4.5, 4.5)],
                    stroke,
                );
            }
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum WindowControlKind {
        Minimize,
        Maximize(bool),
        Close,
    }

    pub const RESIZE_BORDER: f32 = 6.0;
    pub const TOP_RESIZE_BORDER: f32 = 4.0;

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct ResizeEdgeState {
        pub on_edge: bool,
        pub began_resize: bool,
    }

    /// Clears egui's pointer button and drag state. Windows' native `WM_NCLBUTTONDOWN`
    /// move/resize loop swallows `WM_LBUTTONUP`, leaving egui thinking the left mouse
    /// button is still held down unless cleared explicitly.
    pub fn clear_stuck_pointer_after_window_op(ctx: &egui::Context) {
        ctx.stop_dragging();
        ctx.input_mut(|input| {
            input.pointer = egui::PointerState::default();
        });
    }

    /// Ground-truth physical primary mouse button check on Windows.
    pub fn os_primary_mouse_down() -> Option<bool> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
            // High bit indicates the button is currently pressed.
            let pressed = unsafe { (GetAsyncKeyState(i32::from(VK_LBUTTON)) as u16) & 0x8000 != 0 };
            Some(pressed)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Paints the subtle frameless window border and handles 8-way edge resizing.
    pub fn handle_borderless_resize(ctx: &egui::Context) -> ResizeEdgeState {
        let is_maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        if is_maximized {
            return ResizeEdgeState::default();
        }
        let rect = ctx.screen_rect();
        // Paint a subtle 1px Midnight frame border around the frameless window.
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("midnight_window_border"),
        ))
        .rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, CARD_BORDER),
            egui::StrokeKind::Inside,
        );

        // Do not hijack drags owned by an in-app widget (such as sliders or DragValues).
        if ctx.dragged_id().is_some() {
            return ResizeEdgeState::default();
        }

        let Some(pos) = ctx.input(|input| input.pointer.hover_pos()) else {
            return ResizeEdgeState::default();
        };
        let left = pos.x - rect.left() <= RESIZE_BORDER;
        let right = rect.right() - pos.x <= RESIZE_BORDER;
        let top = pos.y - rect.top() <= TOP_RESIZE_BORDER;
        let bottom = rect.bottom() - pos.y <= RESIZE_BORDER;
        let direction = match (left, right, top, bottom) {
            (true, _, true, _) => Some(egui::ResizeDirection::NorthWest),
            (_, true, true, _) => Some(egui::ResizeDirection::NorthEast),
            (true, _, _, true) => Some(egui::ResizeDirection::SouthWest),
            (_, true, _, true) => Some(egui::ResizeDirection::SouthEast),
            (true, _, _, _) => Some(egui::ResizeDirection::West),
            (_, true, _, _) => Some(egui::ResizeDirection::East),
            (_, _, true, _) => Some(egui::ResizeDirection::North),
            (_, _, _, true) => Some(egui::ResizeDirection::South),
            _ => None,
        };
        if let Some(dir) = direction {
            let icon = match dir {
                egui::ResizeDirection::North | egui::ResizeDirection::South => {
                    egui::CursorIcon::ResizeVertical
                }
                egui::ResizeDirection::East | egui::ResizeDirection::West => {
                    egui::CursorIcon::ResizeHorizontal
                }
                egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
                    egui::CursorIcon::ResizeNwSe
                }
                egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
                    egui::CursorIcon::ResizeNeSw
                }
            };
            ctx.set_cursor_icon(icon);
            if ctx.input(|input| input.pointer.primary_pressed()) {
                clear_stuck_pointer_after_window_op(ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
                return ResizeEdgeState {
                    on_edge: true,
                    began_resize: true,
                };
            }
            return ResizeEdgeState {
                on_edge: true,
                began_resize: false,
            };
        }
        ResizeEdgeState::default()
    }

    pub fn well_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(WELL_BG)
            .stroke(egui::Stroke::new(1.0, CARD_BORDER))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(6))
    }

    pub fn draw_dashed_rect(
        painter: &egui::Painter,
        rect: egui::Rect,
        stroke: egui::Stroke,
        dash: f32,
        gap: f32,
    ) {
        let edges = [
            (rect.left_top(), rect.right_top()),
            (rect.right_top(), rect.right_bottom()),
            (rect.right_bottom(), rect.left_bottom()),
            (rect.left_bottom(), rect.left_top()),
        ];
        for (start, end) in edges {
            let delta = end - start;
            let len = delta.length();
            if len <= 0.0 {
                continue;
            }
            let dir = delta / len;
            let mut offset = 0.0;
            while offset < len {
                let seg_end = (offset + dash).min(len);
                painter.line_segment([start + dir * offset, start + dir * seg_end], stroke);
                offset += dash + gap;
            }
        }
    }

    pub fn draw_status_pill(
        ui: &mut egui::Ui,
        dot_color: egui::Color32,
        text_color: egui::Color32,
        bg_color: egui::Color32,
        border_color: egui::Color32,
        label: &str,
        status: &str,
        spinning: bool,
    ) {
        egui::Frame::new()
            .fill(bg_color)
            .stroke(egui::Stroke::new(1.0, border_color))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if spinning {
                        ui.spinner();
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.5, dot_color);
                    }
                    ui.label(egui::RichText::new(label).color(TEXT_PRIMARY));
                    ui.label(egui::RichText::new(status).color(text_color));
                });
            });
    }

    pub fn draw_progress_bar(
        ui: &mut egui::Ui,
        fraction: f32,
        text: &str,
        animate: bool,
    ) -> egui::Response {
        let desired = egui::vec2(ui.available_width().max(60.0), 22.0);
        let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::hover());
        let painter = ui.painter();
        let rounding = egui::CornerRadius::same(6);
        painter.rect(rect, rounding, WELL_BG, egui::Stroke::new(1.0, CARD_BORDER), egui::StrokeKind::Inside);

        let clamped = fraction.clamp(0.0, 1.0);
        if clamped > 0.001 {
            let fill_width = (rect.width() * clamped).max(6.0).min(rect.width());
            let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_width, rect.height()));
            painter.rect_filled(fill_rect, rounding, ACCENT_CYAN_FILL);
        } else if animate {
            let time = ui.input(|input| input.time) as f32;
            let bar_w = (rect.width() * 0.28).max(24.0);
            let travel = (rect.width() - bar_w).max(1.0);
            let phase = (time * 0.65).sin() * 0.5 + 0.5;
            let fill_rect = egui::Rect::from_min_size(
                egui::pos2(rect.left() + travel * phase, rect.top()),
                egui::vec2(bar_w, rect.height()),
            );
            painter.rect_filled(fill_rect, rounding, ACCENT_CYAN_FILL);
            ui.ctx().request_repaint();
        }

        let font = ui
            .style()
            .override_font_id
            .clone()
            .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
        let text_color = if clamped > 0.001 || animate {
            egui::Color32::WHITE
        } else {
            TEXT_MUTED
        };
        let galley = painter.layout_no_wrap(text.to_owned(), font, text_color);
        let text_pos = egui::pos2(
            rect.left() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, text_color);
        response
    }
}

/// Body remains the readability baseline beneath the window-wide drop headline.
/// No text may be smaller, including explanations, paths, diagnostics and tooltips.
pub fn apply_text_size_floor(ctx: &egui::Context) {
    let themes = [egui::Theme::Dark, egui::Theme::Light];
    let default_body = egui::TextStyle::Body.resolve(&egui::Style::default()).size;
    let minimum = themes.iter().map(|theme| {
        egui::TextStyle::Body.resolve(&ctx.style_of(*theme)).size
    }).filter(|size| size.is_finite() && *size > 0.0)
        .fold(default_body, f32::max);
    let too_small = |font: &egui::FontId| !font.size.is_finite() || font.size < minimum;
    let needs_update = themes.iter().any(|theme| {
        let style = ctx.style_of(*theme);
        style.text_styles.values().any(too_small)
            || style.override_font_id.as_ref().is_some_and(too_small)
            || style.visuals.override_text_color
                != Some(style.visuals.widgets.inactive.fg_stroke.color)
    });
    if needs_update {
        ctx.all_styles_mut(|style| {
            // Match ordinary text to an enabled, unhovered checkbox.
            // Explicit warning, status, and vendor colors remain authoritative.
            style.visuals.override_text_color = Some(style.visuals.widgets.inactive.fg_stroke.color);
            for font in style.text_styles.values_mut() {
                if too_small(font) {
                    font.size = minimum;
                }
            }
            if let Some(font) = &mut style.override_font_id {
                if too_small(font) {
                    font.size = minimum;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_in_both_themes_is_at_least_as_large_as_body() {
        let ctx = egui::Context::default();
        let original = ctx.style_of(egui::Theme::Dark);
        let baseline = egui::TextStyle::Body.resolve(&original).size;
        let heading = egui::TextStyle::Heading.resolve(&original);
        let monospace_family = egui::TextStyle::Monospace.resolve(&original).family;
        apply_text_size_floor(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            for font in style.text_styles.values() {
                assert!(font.size >= baseline);
            }
            assert_eq!(egui::TextStyle::Small.resolve(&style).size, baseline);
            assert_eq!(egui::TextStyle::Body.resolve(&style).size, baseline);
            assert_eq!(egui::TextStyle::Monospace.resolve(&style).family, monospace_family);
        }
        assert_eq!(egui::TextStyle::Heading.resolve(&ctx.style_of(egui::Theme::Dark)), heading);
    }

    #[test]
    fn custom_styles_and_overrides_respect_the_larger_body_size_without_losing_families() {
        let ctx = egui::Context::default();
        ctx.style_mut_of(egui::Theme::Light, |style| {
            style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(16.0));
        });
        let custom = egui::TextStyle::Name("diagnostics".into());
        ctx.all_styles_mut(|style| {
            style.text_styles.insert(custom.clone(), egui::FontId::monospace(7.0));
            style.override_font_id = Some(egui::FontId::proportional(8.0));
        });
        apply_text_size_floor(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert!(style.text_styles.values().all(|font| font.size >= 16.0));
            assert_eq!(custom.resolve(&style), egui::FontId::monospace(16.0));
            assert_eq!(style.override_font_id.as_ref().unwrap().size, 16.0);
        }
    }

    #[test]
    fn repeated_application_does_not_keep_growing_text() {
        let ctx = egui::Context::default();
        apply_text_size_floor(&ctx);
        let first = ctx.style_of(egui::Theme::Dark).text_styles.clone();
        for _ in 0..10 {
            apply_text_size_floor(&ctx);
        }
        assert_eq!(ctx.style_of(egui::Theme::Dark).text_styles, first);
    }

    #[test]
    fn rendered_explanations_and_diagnostics_respect_the_body_floor() {
        let ctx = egui::Context::default();
        apply_text_size_floor(&ctx);
        let minimum = egui::TextStyle::Body.resolve(&ctx.style()).size;
        let normal_text = ctx.style().visuals.widgets.inactive.fg_stroke.color;
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Drop files anywhere in the program window to convert");
                ui.small("Explanation and executable path");
                ui.monospace("Encoder diagnostics");
                ui.label("Status");
                ui.checkbox(&mut false, "No sound");
            });
        });
        let mut text_shapes = 0;
        for clipped in output.shapes {
            if let egui::epaint::Shape::Text(text) = clipped.shape {
                text_shapes += 1;
                for section in &text.galley.job.sections {
                    assert!(section.format.font_id.size >= minimum);
                    assert_eq!(section.format.color, normal_text);
                }
            }
        }
        assert!(text_shapes >= 4);
    }
}