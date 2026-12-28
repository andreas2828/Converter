use eframe::egui;

use crate::gpu::GpuBrand;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EncoderChoice {
    Nvidia,
    Amd,
    Intel,
    Cpu,
}

impl EncoderChoice {
    const ALL: [Self; 4] = [Self::Nvidia, Self::Amd, Self::Intel, Self::Cpu];

    pub(super) fn brand(self) -> Option<GpuBrand> {
        match self {
            Self::Nvidia => Some(GpuBrand::Nvidia),
            Self::Amd => Some(GpuBrand::Amd),
            Self::Intel => Some(GpuBrand::Intel),
            Self::Cpu => None,
        }
    }

    fn from_brand(brand: GpuBrand) -> Self {
        match brand {
            GpuBrand::Nvidia => Self::Nvidia,
            GpuBrand::Amd => Self::Amd,
            GpuBrand::Intel => Self::Intel,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
            Self::Cpu => "CPU",
        }
    }

    fn available(self, available: &[GpuBrand]) -> bool {
        self.brand().map_or(true, |brand| available.contains(&brand))
    }

    fn text_color(self, available: &[GpuBrand], normal: egui::Color32) -> egui::Color32 {
        if !self.available(available) { return normal; }
        match self {
            Self::Nvidia => egui::Color32::from_rgb(118, 185, 0),
            Self::Amd => egui::Color32::RED,
            Self::Intel => egui::Color32::from_rgb(41, 190, 253),
            Self::Cpu => normal,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct BackendSelection {
    // None follows validated startup priority; choosing an option pins a preference.
    preference: Option<EncoderChoice>,
}

impl BackendSelection {
    pub(super) fn selected(&self, available: &[GpuBrand]) -> EncoderChoice {
        self.preference.filter(|choice| choice.available(available))
            .unwrap_or_else(|| {
                GpuBrand::ALL.into_iter().find(|brand| available.contains(brand))
                    .map(EncoderChoice::from_brand).unwrap_or(EncoderChoice::Cpu)
            })
    }

    pub(super) fn choose(&mut self, choice: EncoderChoice, available: &[GpuBrand]) -> bool {
        if !choice.available(available) || self.preference == Some(choice) { return false; }
        self.preference = Some(choice);
        true
    }

    pub(super) fn cpu_pinned(&self) -> bool {
        self.preference == Some(EncoderChoice::Cpu)
    }

    pub(super) fn candidates(&self, available: &[GpuBrand]) -> Vec<GpuBrand> {
        let Some(selected) = self.selected(available).brand() else { return Vec::new() };
        GpuBrand::ALL.into_iter()
            .skip_while(|brand| *brand != selected)
            .filter(|brand| available.contains(brand)).collect()
    }

    fn choices(available: &[GpuBrand], checking: bool) -> Vec<EncoderChoice> {
        EncoderChoice::ALL.into_iter()
            .filter(|choice| choice.available(available) && (!checking || *choice == EncoderChoice::Cpu))
            .collect()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, available: &[GpuBrand], checking: bool) -> bool {
        let selected = self.selected(available);
        let pending = checking && !self.cpu_pinned();
        let label = if pending { "Checking..." } else { selected.label() };
        let normal = ui.visuals().text_color();
        let color = if pending {
            crate::ui_style::midnight::TEXT_MUTED
        } else {
            selected.text_color(available, normal)
        };
        let mut clicked = None;

        ui.label(
            egui::RichText::new("Processing unit")
                .color(crate::ui_style::midnight::TEXT_MUTED),
        );
        let width = ui.available_width().max(80.0);
        egui::ComboBox::from_id_salt("conversion_processing_unit")
            .width(width)
            .selected_text(egui::RichText::new(label).color(color))
            .show_ui(ui, |ui| {
                for choice in Self::choices(available, checking) {
                    if ui
                        .selectable_label(
                            !pending && choice == selected,
                            egui::RichText::new(choice.label())
                                .color(choice.text_color(available, normal)),
                        )
                        .clicked()
                    {
                        clicked = Some(choice);
                    }
                }
            });
        let changed = clicked.is_some_and(|choice| self.choose(choice, available));
        if changed {
            ui.ctx().request_repaint();
        }
        changed
    }
}

impl super::ConverterApp {
    pub(super) fn show_processing_unit(&mut self, ui: &mut egui::Ui) {
        let (available, checking) = if self.conversion.custom_encoder.is_some() {
            (Vec::new(), false)
        } else {
            let available = self.ffmpeg.verified().map(|ffmpeg| {
                self.gpu.backends_for_format_and_color(
                    ffmpeg,
                    self.conversion.output_format,
                    self.conversion.color,
                )
            }).unwrap_or_default();
            let checking = self.ffmpeg.is_busy() || self.gpu.is_busy()
                || self.ffmpeg.verified().is_some_and(|ffmpeg| {
                    !self.gpu.is_settled_for_format_and_color(
                        ffmpeg,
                        self.conversion.output_format,
                        self.conversion.color,
                        &self.conversion.controls,
                    )
                });
            (available, checking)
        };
        let changed = self.backend_selection.show(ui, &available, checking);
        self.conversion.use_gpu = self.backend_selection.selected(&available).brand().is_some();
        if changed || !ui.input(|input| input.pointer.primary_down()) {
            self.refresh_controls_backend();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_selects_nvidia_then_amd_then_intel_then_cpu_for_every_inventory() {
        for mask in 0..8 {
            let available: Vec<_> = GpuBrand::ALL.into_iter().enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, brand)| brand).rev().collect();
            let selection = BackendSelection::default();
            let expected = GpuBrand::ALL.into_iter().find(|brand| available.contains(brand))
                .map(EncoderChoice::from_brand).unwrap_or(EncoderChoice::Cpu);
            assert_eq!(selection.selected(&available), expected);
            assert_eq!(BackendSelection::choices(&available, false).last(), Some(&EncoderChoice::Cpu));
        }
    }

    #[test]
    fn unavailable_gpu_choices_cannot_be_chosen() {
        let mut selection = BackendSelection::default();
        let available = [GpuBrand::Intel];
        assert!(!selection.choose(EncoderChoice::Nvidia, &available));
        assert!(!selection.choose(EncoderChoice::Amd, &available));
        assert_eq!(selection.selected(&available), EncoderChoice::Intel);
        assert!(selection.choose(EncoderChoice::Cpu, &available));
        assert!(!selection.choose(EncoderChoice::Nvidia, &available));
        assert_eq!(selection.selected(&available), EncoderChoice::Cpu);
        assert_eq!(BackendSelection::choices(&available, false), vec![EncoderChoice::Intel, EncoderChoice::Cpu]);
        assert_eq!(BackendSelection::choices(&GpuBrand::ALL, true), vec![EncoderChoice::Cpu]);
    }

    #[test]
    fn selection_is_exclusive_and_cannot_toggle_off() {
        let mut selection = BackendSelection::default();
        for choice in EncoderChoice::ALL {
            selection.choose(choice, &GpuBrand::ALL);
            assert_eq!(selection.selected(&GpuBrand::ALL), choice);
            assert!(!selection.choose(choice, &GpuBrand::ALL));
        }
    }

    #[test]
    fn explicit_cpu_selection_survives_new_gpu_availability() {
        let mut selection = BackendSelection::default();
        assert!(selection.choose(EncoderChoice::Cpu, &[]));
        assert_eq!(selection.selected(&GpuBrand::ALL), EncoderChoice::Cpu);
        assert!(selection.candidates(&GpuBrand::ALL).is_empty());
    }

    #[test]
    fn manual_gpu_selection_keeps_only_lower_priority_fallbacks() {
        let mut selection = BackendSelection::default();
        selection.choose(EncoderChoice::Amd, &GpuBrand::ALL);
        assert_eq!(selection.candidates(&GpuBrand::ALL), vec![GpuBrand::Amd, GpuBrand::Intel]);
        selection.choose(EncoderChoice::Intel, &GpuBrand::ALL);
        assert_eq!(selection.candidates(&GpuBrand::ALL), vec![GpuBrand::Intel]);
        selection.choose(EncoderChoice::Nvidia, &GpuBrand::ALL);
        assert_eq!(selection.candidates(&GpuBrand::ALL), GpuBrand::ALL.to_vec());
    }

    #[test]
    fn unavailable_preference_never_remains_selected() {
        let mut selection = BackendSelection::default();
        selection.choose(EncoderChoice::Nvidia, &GpuBrand::ALL);
        assert_eq!(selection.selected(&[GpuBrand::Intel]), EncoderChoice::Intel);
        assert_eq!(selection.selected(&[]), EncoderChoice::Cpu);
        assert_eq!(selection.candidates(&[GpuBrand::Intel]), vec![GpuBrand::Intel]);
    }

    #[test]
    fn candidate_snapshots_do_not_change_when_later_choices_change() {
        let mut selection = BackendSelection::default();
        let snapshot = selection.candidates(&GpuBrand::ALL);
        selection.choose(EncoderChoice::Cpu, &GpuBrand::ALL);
        assert_eq!(snapshot, GpuBrand::ALL.to_vec());
        assert!(selection.candidates(&GpuBrand::ALL).is_empty());
    }

    #[test]
    fn vendor_colors_and_theme_native_cpu_text_remain_readable() {
        let normal = egui::Color32::from_gray(80);
        let available = [GpuBrand::Nvidia, GpuBrand::Intel];
        assert_eq!(EncoderChoice::Nvidia.text_color(&available, normal), egui::Color32::from_rgb(118, 185, 0));
        assert_eq!(EncoderChoice::Amd.text_color(&available, normal), normal);
        assert_eq!(EncoderChoice::Amd.text_color(&GpuBrand::ALL, normal), egui::Color32::RED);
        assert_eq!(EncoderChoice::Intel.text_color(&available, normal), egui::Color32::from_rgb(41, 190, 253));
        assert_eq!(EncoderChoice::Cpu.text_color(&[], normal), normal);
    }

    fn draw(
        ctx: &egui::Context, selection: &mut BackendSelection, available: &[GpuBrand],
        checking: bool, frame: u32, events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 640.0))),
            time: Some(f64::from(frame) / 60.0), events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                selection.show(ui, available, checking);
            });
        })
    }

    fn text_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output.shapes.iter().rev().find_map(|shape| {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                if text.galley.job.text == label {
                    return Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
            None
        })
    }

    fn click(
        ctx: &egui::Context, selection: &mut BackendSelection, available: &[GpuBrand],
        checking: bool, frame: &mut u32, pos: egui::Pos2,
    ) -> egui::FullOutput {
        for pressed in [true, false] {
            let _ = draw(ctx, selection, available, checking, *frame, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary,
                    pressed, modifiers: egui::Modifiers::NONE,
                },
            ]);
            *frame += 1;
        }
        for _ in 0..2 {
            let _ = draw(ctx, selection, available, checking, *frame, Vec::new());
            *frame += 1;
        }
        let result = draw(ctx, selection, available, checking, *frame, Vec::new());
        *frame += 1;
        result
    }

    #[test]
    fn dropdown_renders_pending_and_settled_without_changing_preference() {
        for available in [Vec::new(), vec![GpuBrand::Intel], GpuBrand::ALL.to_vec()] {
            for checking in [true, false] {
                let ctx = egui::Context::default();
                let mut selection = BackendSelection::default();
                let expected = selection.selected(&available);
                let output = draw(&ctx, &mut selection, &available, checking, 0, Vec::new());
                assert!(text_center(&output, "Processing unit").is_some());
                assert!(text_center(&output, if checking { "Checking..." } else { expected.label() }).is_some());
                assert_eq!(selection.selected(&available), expected);
                assert_eq!(selection.preference, None);
            }
        }
    }

    #[test]
    fn open_dropdown_lists_only_usable_options_and_actual_clicks_pin_cpu_then_gpu() {
        let ctx = egui::Context::default();
        let mut selection = BackendSelection::default();
        let available = [GpuBrand::Intel];
        let mut frame = 0;
        let mut output = draw(&ctx, &mut selection, &available, false, frame, Vec::new());
        for _ in 0..3 {
            frame += 1;
            output = draw(&ctx, &mut selection, &available, false, frame, Vec::new());
        }
        frame += 1;
        let pos = text_center(&output, "Intel").unwrap();
        output = click(&ctx, &mut selection, &available, false, &mut frame, pos);
        assert!(text_center(&output, "NVIDIA").is_none());
        assert!(text_center(&output, "AMD").is_none());
        let cpu = text_center(&output, "CPU").expect("CPU is always available");
        let snapshot = selection.candidates(&available);
        output = click(&ctx, &mut selection, &available, false, &mut frame, cpu);
        assert!(selection.cpu_pinned());
        assert_eq!(snapshot, vec![GpuBrand::Intel]);
        let cpu = text_center(&output, "CPU").unwrap();
        output = click(&ctx, &mut selection, &available, false, &mut frame, cpu);
        let intel = text_center(&output, "Intel").unwrap();
        let _ = click(&ctx, &mut selection, &available, false, &mut frame, intel);
        assert_eq!(selection.selected(&available), EncoderChoice::Intel);
        assert!(!selection.cpu_pinned());
    }

    #[test]
    fn pending_discovery_does_not_claim_old_gpu_proof_and_allows_cpu_click() {
        let ctx = egui::Context::default();
        let mut selection = BackendSelection::default();
        let mut frame = 0;
        let mut output = draw(&ctx, &mut selection, &GpuBrand::ALL, true, frame, Vec::new());
        for _ in 0..3 {
            frame += 1;
            output = draw(&ctx, &mut selection, &GpuBrand::ALL, true, frame, Vec::new());
        }
        frame += 1;
        let pos = text_center(&output, "Checking...").unwrap();
        output = click(&ctx, &mut selection, &GpuBrand::ALL, true, &mut frame, pos);
        for brand in ["NVIDIA", "AMD", "Intel"] { assert!(text_center(&output, brand).is_none()); }
        let cpu = text_center(&output, "CPU").unwrap();
        output = click(&ctx, &mut selection, &GpuBrand::ALL, true, &mut frame, cpu);
        assert!(selection.cpu_pinned());
        assert!(text_center(&output, "CPU").is_some());
        assert!(text_center(&output, "Checking...").is_none());
    }
}