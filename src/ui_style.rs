use eframe::egui;

pub mod midnight {
    use eframe::egui;

    pub const CANVAS: egui::Color32 = egui::Color32::from_rgb(15, 20, 27);
    pub const PANEL_BG: egui::Color32 = egui::Color32::from_rgb(17, 23, 31);
    pub const CARD_BG: egui::Color32 = egui::Color32::from_rgb(21, 28, 38);
    pub const WELL_BG: egui::Color32 = egui::Color32::from_rgb(15, 20, 28);
    pub const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(40, 52, 68);
    pub const CONTROL_BG: egui::Color32 = egui::Color32::from_rgb(26, 35, 48);
    pub const CONTROL_HOVER: egui::Color32 = egui::Color32::from_rgb(35, 47, 64);
    pub const CONTROL_ACTIVE: egui::Color32 = egui::Color32::from_rgb(30, 42, 58);
    pub const CONTROL_BORDER: egui::Color32 = egui::Color32::from_rgb(53, 68, 88);
    pub const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(232, 238, 246);
    pub const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(138, 154, 174);
    pub const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(96, 165, 230);
    pub const ACCENT_CYAN_FILL: egui::Color32 = egui::Color32::from_rgb(45, 96, 148);
    pub const ACCENT_CYAN_HOVER: egui::Color32 = egui::Color32::from_rgb(58, 116, 174);
    pub const ACCENT_CYAN_DOWN: egui::Color32 = egui::Color32::from_rgb(36, 78, 122);
    pub const ACCENT_AMBER: egui::Color32 = egui::Color32::from_rgb(235, 162, 52);
    pub const ACCENT_AMBER_TEXT: egui::Color32 = egui::Color32::from_rgb(242, 182, 82);
    pub const DROP_BG: egui::Color32 = egui::Color32::from_rgb(21, 28, 38);
    pub const DROP_TOP_BORDER: egui::Color32 = egui::Color32::from_rgb(92, 136, 178);
    pub const DROP_BORDER: egui::Color32 = egui::Color32::from_rgb(210, 148, 56);
    pub const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
    pub const STATUS_GREEN_BG: egui::Color32 = egui::Color32::from_rgb(16, 37, 30);
    pub const STATUS_GREEN_BORDER: egui::Color32 = egui::Color32::from_rgb(35, 92, 69);
    pub const STATUS_RED: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
    pub const STATUS_RED_BG: egui::Color32 = egui::Color32::from_rgb(44, 20, 24);
    pub const STATUS_RED_BORDER: egui::Color32 = egui::Color32::from_rgb(120, 44, 48);
    pub const STATUS_AMBER_BG: egui::Color32 = egui::Color32::from_rgb(42, 31, 16);
    pub const STATUS_AMBER_BORDER: egui::Color32 = egui::Color32::from_rgb(122, 84, 24);
    pub const RAIL_BG: egui::Color32 = egui::Color32::from_rgb(42, 55, 72);
    pub const RAIL_FILL: egui::Color32 = egui::Color32::from_rgb(104, 146, 190);
    pub const RAIL_TICK: egui::Color32 = egui::Color32::from_rgb(58, 74, 96);
    pub const PILL_BG: egui::Color32 = egui::Color32::from_rgb(27, 36, 49);
    pub const PILL_BORDER: egui::Color32 = egui::Color32::from_rgb(48, 62, 82);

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
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(8))
    }

    pub fn slider_card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0, CARD_BORDER))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(6, 8))
    }

    pub fn title_bar_bg() -> egui::Color32 {
        egui::Color32::from_rgb(12, 16, 22)
    }

    fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
        (f32::from(a) + (f32::from(b) - f32::from(a)) * t.clamp(0.0, 1.0)).round() as u8
    }

    fn lerp_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
        egui::Color32::from_rgb(
            lerp_u8(a.r(), b.r(), t),
            lerp_u8(a.g(), b.g(), t),
            lerp_u8(a.b(), b.b(), t),
        )
    }

    /// Three-stop horizontal blue -> steel -> warm-orange gradient matching the mockup.
    fn horizontal_accent_gradient(t: f32, bright_bar: bool) -> egui::Color32 {
        let t = t.clamp(0.0, 1.0);
        let (left, mid, right) = if bright_bar {
            (
                egui::Color32::from_rgb(42, 134, 214),
                egui::Color32::from_rgb(98, 152, 184),
                egui::Color32::from_rgb(228, 144, 44),
            )
        } else {
            (
                egui::Color32::from_rgb(64, 162, 224),
                egui::Color32::from_rgb(134, 152, 156),
                egui::Color32::from_rgb(220, 148, 54),
            )
        };
        if t < 0.5 {
            lerp_color(left, mid, t * 2.0)
        } else {
            lerp_color(mid, right, (t - 0.5) * 2.0)
        }
    }

    /// Paints the Nordic Studio drop-banner frame transitioning horizontally from blue on the
    /// left edge to warm orange-amber on the right edge.
    pub fn draw_nordic_drop_banner_border(painter: &egui::Painter, rect: egui::Rect) {
        let r = 8.0_f32.min(rect.height() * 0.45).min(rect.width() * 0.45);
        let width = rect.width().max(1.0);
        let color_at_x = |x: f32| {
            let t = ((x - rect.left()) / width).clamp(0.0, 1.0);
            horizontal_accent_gradient(t, false)
        };

        let mut pts = Vec::with_capacity(96);
        let push_arc = |pts: &mut Vec<egui::Pos2>, center: egui::Pos2, a0: f32, a1: f32, steps: usize| {
            for i in 0..=steps {
                let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
                pts.push(center + egui::vec2(a.cos() * r, a.sin() * r));
            }
        };
        // Top-left corner -> top edge -> top-right corner
        push_arc(&mut pts, egui::pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI, 1.5 * std::f32::consts::PI, 6);
        let h_steps = 28;
        for i in 1..h_steps {
            let x = rect.left() + r + (rect.width() - 2.0 * r) * (i as f32 / h_steps as f32);
            pts.push(egui::pos2(x, rect.top()));
        }
        push_arc(&mut pts, egui::pos2(rect.right() - r, rect.top() + r), 1.5 * std::f32::consts::PI, std::f32::consts::TAU, 6);
        // Right edge -> bottom-right corner -> bottom edge -> bottom-left corner
        push_arc(&mut pts, egui::pos2(rect.right() - r, rect.bottom() - r), 0.0, 0.5 * std::f32::consts::PI, 6);
        for i in 1..h_steps {
            let x = rect.right() - r - (rect.width() - 2.0 * r) * (i as f32 / h_steps as f32);
            pts.push(egui::pos2(x, rect.bottom()));
        }
        push_arc(&mut pts, egui::pos2(rect.left() + r, rect.bottom() - r), 0.5 * std::f32::consts::PI, std::f32::consts::PI, 6);
        if let Some(&first) = pts.first() {
            pts.push(first);
        }

        for pair in pts.windows(2) {
            let mid_x = (pair[0].x + pair[1].x) * 0.5;
            painter.line_segment(
                [pair[0], pair[1]],
                egui::Stroke::new(1.15, color_at_x(mid_x)),
            );
        }
    }

    /// Paints a GPU-interpolated rounded rectangle filled with a horizontal blue -> orange gradient.
    fn paint_gradient_rounded_rect(
        painter: &egui::Painter,
        rect: egui::Rect,
        radius: f32,
        gradient_left: f32,
        gradient_width: f32,
    ) {
        if rect.width() <= 0.5 || rect.height() <= 0.5 {
            return;
        }
        let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
        let span = gradient_width.max(1.0);
        let color_at = |x: f32| horizontal_accent_gradient((x - gradient_left) / span, true);

        let mut ring = Vec::with_capacity(48);
        let push_arc = |ring: &mut Vec<egui::Pos2>, center: egui::Pos2, a0: f32, a1: f32, steps: usize| {
            for i in 0..=steps {
                let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
                ring.push(center + egui::vec2(a.cos() * r, a.sin() * r));
            }
        };
        push_arc(&mut ring, egui::pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI, 1.5 * std::f32::consts::PI, 5);
        for i in 1..8 {
            let x = rect.left() + r + (rect.width() - 2.0 * r).max(0.0) * (i as f32 / 8.0);
            ring.push(egui::pos2(x, rect.top()));
        }
        push_arc(&mut ring, egui::pos2(rect.right() - r, rect.top() + r), 1.5 * std::f32::consts::PI, std::f32::consts::TAU, 5);
        push_arc(&mut ring, egui::pos2(rect.right() - r, rect.bottom() - r), 0.0, 0.5 * std::f32::consts::PI, 5);
        for i in 1..8 {
            let x = rect.right() - r - (rect.width() - 2.0 * r).max(0.0) * (i as f32 / 8.0);
            ring.push(egui::pos2(x, rect.bottom()));
        }
        push_arc(&mut ring, egui::pos2(rect.left() + r, rect.bottom() - r), 0.5 * std::f32::consts::PI, std::f32::consts::PI, 5);

        let mut mesh = egui::epaint::Mesh::default();
        let center = rect.center();
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center,
            uv: egui::epaint::WHITE_UV,
            color: color_at(center.x),
        });
        for pos in &ring {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: *pos,
                uv: egui::epaint::WHITE_UV,
                color: color_at(pos.x),
            });
        }
        let n = ring.len() as u32;
        for i in 0..n {
            let next = if i + 1 < n { i + 1 } else { 0 };
            mesh.indices.extend_from_slice(&[0, 1 + i, 1 + next]);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    /// Subtle corner-bracket viewfinder drop icon matching the Nordic Studio mockup.
    pub fn draw_drop_target_icon(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
        let half = 5.0;
        let arm = 2.6;
        let stroke = egui::Stroke::new(1.2, color);
        let l = center.x - half;
        let r = center.x + half;
        let t = center.y - half;
        let b = center.y + half;
        // Four corner brackets
        painter.line_segment([egui::pos2(l, t + arm), egui::pos2(l, t)], stroke);
        painter.line_segment([egui::pos2(l, t), egui::pos2(l + arm, t)], stroke);
        painter.line_segment([egui::pos2(r - arm, t), egui::pos2(r, t)], stroke);
        painter.line_segment([egui::pos2(r, t), egui::pos2(r, t + arm)], stroke);
        painter.line_segment([egui::pos2(l, b - arm), egui::pos2(l, b)], stroke);
        painter.line_segment([egui::pos2(l, b), egui::pos2(l + arm, b)], stroke);
        painter.line_segment([egui::pos2(r - arm, b), egui::pos2(r, b)], stroke);
        painter.line_segment([egui::pos2(r, b), egui::pos2(r, b - arm)], stroke);
        // Tiny downward drop arrow inside
        painter.line_segment([egui::pos2(center.x, center.y - 2.0), egui::pos2(center.x, center.y + 1.8)], stroke);
        painter.line_segment([egui::pos2(center.x - 1.8, center.y + 0.2), egui::pos2(center.x, center.y + 2.0)], stroke);
        painter.line_segment([egui::pos2(center.x + 1.8, center.y + 0.2), egui::pos2(center.x, center.y + 2.0)], stroke);
    }

    /// Draws a crisp circular arrow icon for 90-degree counter-clockwise (`clockwise == false`)
    /// or 90-degree clockwise (`clockwise == true`) rotation.
    pub fn draw_rotate_icon(
        painter: &egui::Painter,
        center: egui::Pos2,
        clockwise: bool,
        color: egui::Color32,
    ) {
        let radius = 4.5;
        let stroke = egui::Stroke::new(1.35, color);
        let (start_angle, end_angle) = if clockwise {
            (
                std::f32::consts::FRAC_PI_2 + 0.55,
                std::f32::consts::TAU - 0.45,
            )
        } else {
            (
                std::f32::consts::FRAC_PI_2 - 0.55,
                -std::f32::consts::PI + 0.45,
            )
        };
        let segments = 14;
        let mut pts = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let t = i as f32 / segments as f32;
            let a = start_angle + (end_angle - start_angle) * t;
            pts.push(center + egui::vec2(a.cos() * radius, a.sin() * radius));
        }
        painter.add(egui::Shape::line(pts, stroke));

        let tip = center + egui::vec2(end_angle.cos() * radius, end_angle.sin() * radius);
        let dir = if clockwise { 1.0_f32 } else { -1.0_f32 };
        let tangent = egui::vec2(-end_angle.sin() * dir, end_angle.cos() * dir);
        let radial = egui::vec2(end_angle.cos(), end_angle.sin());
        let p1 = tip + tangent * 1.4;
        let p2 = tip - tangent * 2.4 + radial * 2.3;
        let p3 = tip - tangent * 2.4 - radial * 2.3;
        painter.add(egui::Shape::convex_polygon(
            vec![p1, p2, p3],
            color,
            egui::Stroke::NONE,
        ));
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

    /// Applies Windows 11 native DWM rounded corners (`DWMWCP_ROUND`) and a matching Nordic
    /// border color directly to the given window `HWND` (matching Podcontrol's `skin.rs`).
    /// Keeps client frame margins at `0` so DWM never paints ghost native caption buttons.
    pub fn apply_windows_rounded_corners_hwnd(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        #[cfg(windows)]
        {
            use std::ffi::c_void;

            #[repr(C)]
            struct Margins {
                cx_left_width: i32,
                cx_right_width: i32,
                cy_top_height: i32,
                cy_bottom_height: i32,
            }

            #[link(name = "dwmapi")]
            extern "system" {
                fn DwmSetWindowAttribute(
                    hwnd: isize,
                    dw_attribute: u32,
                    pv_attribute: *const c_void,
                    cb_attribute: u32,
                ) -> i32;
                fn DwmExtendFrameIntoClientArea(
                    hwnd: isize,
                    p_mar_inset: *const Margins,
                ) -> i32;
            }

            const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
            const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
            const DWMWA_BORDER_COLOR: u32 = 34;
            const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
            const DWMWCP_ROUND: i32 = 2;
            const DWMSBT_AUTO: i32 = 0;

            let dark_mode: i32 = 1;
            let corner_pref: i32 = DWMWCP_ROUND;
            let auto_backdrop: i32 = DWMSBT_AUTO;
            // COLORREF is 0x00BBGGRR matching CONTROL_BORDER (#354458).
            let border_colorref: u32 = u32::from(CONTROL_BORDER.r())
                | (u32::from(CONTROL_BORDER.g()) << 8)
                | (u32::from(CONTROL_BORDER.b()) << 16);
            let zero_margins = Margins {
                cx_left_width: 0,
                cx_right_width: 0,
                cy_top_height: 0,
                cy_bottom_height: 0,
            };

            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&dark_mode as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
                let hr = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&corner_pref as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    (&border_colorref as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&auto_backdrop as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
                let _ = DwmExtendFrameIntoClientArea(hwnd, &zero_margins);
                hr == 0
            }
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Paints the subtle frameless window border (when native DWM rounding isn't active)
    /// and handles 8-way edge resizing.
    pub fn handle_borderless_resize(ctx: &egui::Context, native_rounded: bool) -> ResizeEdgeState {
        let is_maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        if is_maximized {
            return ResizeEdgeState::default();
        }
        let rect = ctx.screen_rect();
        if !native_rounded {
            // Fallback border on platforms without Windows 11 native DWM rounded corners.
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("midnight_window_border"),
            ))
            .rect_stroke(
                rect,
                8.0,
                egui::Stroke::new(1.0, CARD_BORDER),
                egui::StrokeKind::Inside,
            );
        }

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
            let fill_width = (rect.width() * clamped).max(10.0).min(rect.width());
            let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_width, rect.height()))
                .shrink(0.5);
            let span = fill_rect.width().max(rect.width() * 0.35);
            paint_gradient_rounded_rect(painter, fill_rect, 6.0, fill_rect.left(), span);
        } else if animate {
            let time = ui.input(|input| input.time) as f32;
            let bar_w = (rect.width() * 0.32).max(28.0);
            let travel = (rect.width() - bar_w).max(1.0);
            let phase = (time * 0.65).sin() * 0.5 + 0.5;
            let fill_rect = egui::Rect::from_min_size(
                egui::pos2(rect.left() + travel * phase, rect.top()),
                egui::vec2(bar_w, rect.height()),
            )
            .shrink(0.5);
            paint_gradient_rounded_rect(painter, fill_rect, 6.0, fill_rect.left(), fill_rect.width());
            ui.ctx().request_repaint();
        }

        let font = ui
            .style()
            .override_font_id
            .clone()
            .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
        let active = clamped > 0.001 || animate;
        let text_color = if active {
            egui::Color32::WHITE
        } else {
            TEXT_MUTED
        };
        let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), text_color);
        let text_pos = egui::pos2(
            rect.left() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        );
        if active {
            let shadow = painter.layout_no_wrap(
                text.to_owned(),
                font,
                egui::Color32::from_black_alpha(110),
            );
            painter.galley(text_pos + egui::vec2(0.0, 1.0), shadow, egui::Color32::from_black_alpha(110));
        }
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