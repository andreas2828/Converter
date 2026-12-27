use eframe::egui;


#[path = "backend_selection.rs"]
mod backend_selection;

#[path = "conversion_controls_ui.rs"]
mod conversion_controls_ui;

#[path = "repair_ui.rs"]
mod repair_ui;

#[path = "watch_ui.rs"]
mod watch_ui;

#[path = "conversion_log.rs"]
mod conversion_log;

#[path = "job_progress_ui.rs"]
mod job_progress_ui;

use std::path::PathBuf;
use crate::ffmpeg::{FfmpegService, VerifiedFfmpeg};
use crate::folders::{FolderPicker, FolderScan};
use crate::gpu::GpuBrand;
use crate::gpu_service::GpuService;
use std::sync::mpsc::TryRecvError;
use crate::jobs::{ConversionQueue, JobPhase, JobView, MAX_RETAINED_JOBS};

use crate::settings::{
    BitDepth, ChromaSubsampling, ColorSettings, ConversionSettings, HdrMode, OutputFormat,
    OutputPreset, OutputResolution, PresetCodec, VisibleFormats,
};

pub struct ConverterApp {

    conversion: ConversionSettings,
    visible_formats: VisibleFormats,
    active_preset: Option<String>,
    draft_codec: PresetCodec,
    draft_color: ColorSettings,
    settings_open: bool,
    settings_path: Option<PathBuf>,
    settings_notice: Option<String>,
    window_icon: Option<egui::TextureHandle>,
    os_window_op_active: bool,
    last_screen_size: Option<egui::Vec2>,
    ffmpeg_encoders: crate::ffmpeg_encoders::FfmpegEncoderService,
    encoder_filter: String,

    ffmpeg: FfmpegService,
    jobs: Option < ConversionQueue >,
    conversion_error: Option < String >,
    folder_picker: FolderPicker,
    folder_scan: Option < FolderRun >,
    folder_status: String,
    watch: Option<crate::watch_folder::WatchFolder>,
    watch_confirmation: Option<(PathBuf, bool)>,
    gpu: GpuService,
    backend_selection: backend_selection::BackendSelection,
    controls_backend: Option<GpuBrand>,

}

impl Default for ConverterApp {
    fn default() -> Self {
        Self {
            conversion: ConversionSettings::default(),
            visible_formats: VisibleFormats::default(),
            active_preset: None,
            draft_codec: PresetCodec::Core(OutputFormat::Hevc),
            draft_color: ColorSettings::default(),
            settings_open: false,
            settings_path: None,
            settings_notice: None,
            window_icon: None,
            os_window_op_active: false,
            last_screen_size: None,
            ffmpeg_encoders: crate::ffmpeg_encoders::FfmpegEncoderService::default(),
            encoder_filter: String::new(),
            ffmpeg: FfmpegService::default(),
            jobs: None,
            conversion_error: None,
            folder_picker: FolderPicker::default(),
            folder_scan: None,
            folder_status: String::new(),
            watch: None,
            watch_confirmation: None,
            gpu: GpuService::default(),
            backend_selection: backend_selection::BackendSelection::default(),
            controls_backend: None,
        }
    }
}

struct FolderRun {
    scan: FolderScan,
    settings: ConversionSettings,
    ffmpeg: VerifiedFfmpeg,
    pending: Vec<PathBuf>,
    submitted: usize,
    drained: bool,
    backends: Vec<GpuBrand>,
}

impl ConverterApp {
    pub fn new() -> Self {
        let mut app = if let Some(path) = crate::settings_store::default_settings_path() {
            Self::with_settings_path(path)
        } else {
            Self::default()
        };
        app.ffmpeg.discover();
        app
    }

    pub fn with_settings_path(path: PathBuf) -> Self {
        let mut app = Self::default();
        match crate::settings_store::load_from_path(&path) {
            Ok(Some(persisted)) => app.apply_persisted_settings(persisted),
            Ok(None) => {}
            Err(error) => app.settings_notice = Some(error),
        }
        app.settings_path = Some(path);
        app
    }

    fn apply_persisted_settings(&mut self, persisted: crate::settings_store::PersistedSettings) {
        self.visible_formats = persisted.visible_formats;
        self.conversion.output_format = persisted.output_format;
        self.active_preset = persisted.active_preset;
        self.conversion.custom_encoder = None;
        self.conversion.color = ColorSettings::default();
        self.ensure_valid_selected_format();
        self.refresh_controls_backend();
    }

    fn save_persisted_settings(&mut self) {
        let Some(path) = self.settings_path.as_deref() else {
            return;
        };
        let snapshot = crate::settings_store::PersistedSettings {
            visible_formats: self.visible_formats.clone(),
            output_format: self.conversion.output_format,
            active_preset: self.active_preset.clone(),
        };
        match crate::settings_store::save_to_path(path, &snapshot) {
            Ok(()) => self.settings_notice = None,
            Err(error) => self.settings_notice = Some(error),
        }
    }

    fn show(&mut self, ctx: &egui::Context) {
        crate::ui_style::midnight::apply_theme(ctx);

        let screen_size = ctx.screen_rect().size();
        let resized_this_frame = self
            .last_screen_size
            .is_some_and(|prev| (prev - screen_size).length_sq() > 0.25);
        self.last_screen_size = Some(screen_size);

        if self.os_window_op_active {
            let egui_down = ctx.input(|input| input.pointer.primary_down());
            if egui_down && crate::ui_style::midnight::os_primary_mouse_down() == Some(false) {
                // Windows' modal resize/move loop swallowed WM_LBUTTONUP; clear stuck drag state.
                crate::ui_style::midnight::clear_stuck_pointer_after_window_op(ctx);
                self.os_window_op_active = false;
            } else if !egui_down && !resized_this_frame {
                self.os_window_op_active = false;
            }
        }
        if resized_this_frame {
            // Never let sliders or in-app drags react to active window resizing.
            ctx.stop_dragging();
        }

        let resize_state = crate::ui_style::midnight::handle_borderless_resize(ctx);
        if resize_state.began_resize {
            self.os_window_op_active = true;
        }
        if self.settings_open && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.settings_open = false;
        }
        self.ensure_valid_selected_format();
        self.ffmpeg.poll();
        if self.ffmpeg.take_downloaded() {
            // File replacement invalidates proof even if path/version text is unchanged.
            self.gpu = GpuService::default();
            self.ffmpeg_encoders = crate::ffmpeg_encoders::FfmpegEncoderService::default();
        }
        self.ffmpeg_encoders.select(self.ffmpeg.verified().cloned());
        self.ffmpeg_encoders.poll();
        // Discovery is scoped to executable and codec, never slider positions.
        // Re-selecting the same executable/codec pair does not restart checks.
        self.gpu.select_format(
            self.ffmpeg.verified().cloned(), self.conversion.output_format,
        );
        self.gpu.poll();
        let available = self.ffmpeg.verified()
            .map(|ffmpeg| self.gpu.backends_for_format(
                ffmpeg, self.conversion.output_format,
            )).unwrap_or_default();
        self.conversion.use_gpu = self.conversion.custom_encoder.is_none()
            && self.backend_selection.selected(&available).brand().is_some();
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.refresh_controls_backend();
        }

        self.poll_folder();
        self.poll_watch();
        let dropped = ctx.input(|input| {
            input.raw.dropped_files.iter().map(|file| file.path.clone()).collect()
        });
        self.handle_dropped_paths(dropped);

        self.show_title_bar(ctx, resize_state.on_edge);

        if !self.settings_open {
            egui::TopBottomPanel::top("navigation")
                .frame(
                    egui::Frame::new()
                        .fill(crate::ui_style::midnight::PANEL_BG)
                        .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::CARD_BORDER))
                        .inner_margin(egui::Margin::symmetric(10, 4)),
                )
                .show(ctx, |ui| {
                    self.show_ffmpeg(ui);
                    ui.add_space(4.0);
                    self.show_conversion_header(ui);
                });
        }

        if self.ffmpeg.is_busy() || self.jobs.as_ref().is_some_and(ConversionQueue::is_busy)
            || self.folder_picker.is_busy() || self.folder_scan.is_some() || self.gpu.is_busy()
            || self.ffmpeg_encoders.is_busy() || self.watch.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        egui::TopBottomPanel::bottom("application_status")
            .frame(
                egui::Frame::new()
                    .fill(crate::ui_style::midnight::PANEL_BG)
                    .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::CARD_BORDER))
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(if self.jobs.as_ref().is_some_and(ConversionQueue::is_busy) {
                        "Conversion active; see the active file for its actual backend."
                    } else {
                        "Local video conversion; media work requires a validated FFmpeg."
                    })
                    .color(crate::ui_style::midnight::TEXT_MUTED),
                );
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::ui_style::midnight::CANVAS)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ctx, |ui| {
                // Keep outer scrollbars floating so crossing a height threshold never
                // shifts inner column widths during window resize.
                ui.spacing_mut().scroll.floating = true;
                ui.spacing_mut().scroll.bar_width = 6.0;
                let viewport_width = ui.available_width();
                let viewport_height = ui.available_height();
                if self.settings_open {
                    egui::ScrollArea::vertical()
                        .id_salt("settings_scroll")
                        .max_width(viewport_width)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.show_settings_page(ui, viewport_width));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("main_scroll")
                        .max_width(viewport_width)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.show_convert(ui, viewport_width, viewport_height));
                }
            });

        self.show_watch_confirmation(ctx);
    }

    fn ensure_window_icon(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.window_icon.is_none() {
            if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                self.window_icon = Some(ctx.load_texture(
                    "converter_title_icon",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        self.window_icon.as_ref().map(|texture| texture.id())
    }

    fn show_title_bar(&mut self, ctx: &egui::Context, on_resize_edge: bool) {
        let icon_id = self.ensure_window_icon(ctx);
        let is_maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        egui::TopBottomPanel::top("title_bar")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(crate::ui_style::midnight::title_bar_bg())
                    .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::CARD_BORDER))
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let drag_rect = if is_maximized {
                    bar_rect
                } else {
                    egui::Rect::from_min_max(
                        egui::pos2(
                            bar_rect.left() + crate::ui_style::midnight::RESIZE_BORDER,
                            bar_rect.top() + crate::ui_style::midnight::TOP_RESIZE_BORDER,
                        ),
                        egui::pos2(
                            bar_rect.right() - crate::ui_style::midnight::RESIZE_BORDER,
                            bar_rect.bottom(),
                        ),
                    )
                };
                let drag_resp = ui.interact(
                    drag_rect,
                    ui.id().with("title_bar_drag"),
                    egui::Sense::click_and_drag(),
                );

                let mut any_button_interacted = false;
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some(id) = icon_id {
                        ui.image(egui::load::SizedTexture::new(id, egui::vec2(16.0, 16.0)));
                    }
                    ui.label(
                        egui::RichText::new(concat!("Converter v", env!("CARGO_PKG_VERSION")))
                            .strong()
                            .color(crate::ui_style::midnight::TEXT_PRIMARY),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;

                        // Close button
                        let (close_rect, close_resp) =
                            ui.allocate_exact_size(egui::vec2(30.0, 22.0), egui::Sense::click());
                        any_button_interacted |= close_resp.hovered() || close_resp.clicked();
                        if close_resp.hovered() {
                            ui.painter().rect_filled(
                                close_rect,
                                5.0,
                                egui::Color32::from_rgb(196, 48, 52),
                            );
                        }
                        crate::ui_style::midnight::draw_window_control_icon(
                            ui.painter(),
                            close_rect.center(),
                            crate::ui_style::midnight::WindowControlKind::Close,
                            if close_resp.hovered() {
                                egui::Color32::WHITE
                            } else {
                                crate::ui_style::midnight::TEXT_MUTED
                            },
                        );
                        if close_resp.on_hover_text("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        // Maximize / Restore button
                        let (max_rect, max_resp) =
                            ui.allocate_exact_size(egui::vec2(30.0, 22.0), egui::Sense::click());
                        any_button_interacted |= max_resp.hovered() || max_resp.clicked();
                        if max_resp.hovered() {
                            ui.painter().rect_filled(
                                max_rect,
                                5.0,
                                crate::ui_style::midnight::CONTROL_HOVER,
                            );
                        }
                        crate::ui_style::midnight::draw_window_control_icon(
                            ui.painter(),
                            max_rect.center(),
                            crate::ui_style::midnight::WindowControlKind::Maximize(is_maximized),
                            if max_resp.hovered() {
                                egui::Color32::WHITE
                            } else {
                                crate::ui_style::midnight::TEXT_MUTED
                            },
                        );
                        if max_resp
                            .on_hover_text(if is_maximized { "Restore" } else { "Maximize" })
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                        }

                        // Minimize button
                        let (min_rect, min_resp) =
                            ui.allocate_exact_size(egui::vec2(30.0, 22.0), egui::Sense::click());
                        any_button_interacted |= min_resp.hovered() || min_resp.clicked();
                        if min_resp.hovered() {
                            ui.painter().rect_filled(
                                min_rect,
                                5.0,
                                crate::ui_style::midnight::CONTROL_HOVER,
                            );
                        }
                        crate::ui_style::midnight::draw_window_control_icon(
                            ui.painter(),
                            min_rect.center(),
                            crate::ui_style::midnight::WindowControlKind::Minimize,
                            if min_resp.hovered() {
                                egui::Color32::WHITE
                            } else {
                                crate::ui_style::midnight::TEXT_MUTED
                            },
                        );
                        if min_resp.on_hover_text("Minimize").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }

                        // Subtle divider between Settings cog and window controls
                        let (sep_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [
                                egui::pos2(sep_rect.center().x, sep_rect.top()),
                                egui::pos2(sep_rect.center().x, sep_rect.bottom()),
                            ],
                            egui::Stroke::new(1.0, crate::ui_style::midnight::CARD_BORDER),
                        );

                        // Settings cog button
                        let (cog_rect, cog_resp) =
                            ui.allocate_exact_size(egui::vec2(28.0, 22.0), egui::Sense::click());
                        any_button_interacted |= cog_resp.hovered() || cog_resp.clicked();
                        let cog_fill = if self.settings_open {
                            crate::ui_style::midnight::ACCENT_CYAN_FILL
                        } else if cog_resp.hovered() {
                            crate::ui_style::midnight::CONTROL_HOVER
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let cog_border = if self.settings_open || cog_resp.hovered() {
                            egui::Stroke::new(1.0, crate::ui_style::midnight::ACCENT_CYAN)
                        } else {
                            egui::Stroke::NONE
                        };
                        ui.painter().rect(
                            cog_rect,
                            5.0,
                            cog_fill,
                            cog_border,
                            egui::StrokeKind::Inside,
                        );
                        crate::ui_style::midnight::draw_cog_icon(
                            ui.painter(),
                            cog_rect.center(),
                            if self.settings_open || cog_resp.hovered() {
                                egui::Color32::WHITE
                            } else {
                                crate::ui_style::midnight::TEXT_MUTED
                            },
                        );
                        if cog_resp.on_hover_text("Settings").clicked() {
                            self.settings_open = !self.settings_open;
                        }
                    });
                });

                if !on_resize_edge && !any_button_interacted {
                    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                        crate::ui_style::midnight::clear_stuck_pointer_after_window_op(ctx);
                        self.os_window_op_active = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                    }
                }
            });
    }

    fn ensure_valid_selected_format(&mut self) {
        if let Some(active_name) = self.active_preset.clone() {
            if let Some(preset) = self
                .visible_formats
                .presets()
                .iter()
                .find(|p| p.name == active_name)
                .cloned()
            {
                preset.apply_to(&mut self.conversion);
                return;
            }
            self.active_preset = None;
            self.conversion.custom_encoder = None;
            self.conversion.color = ColorSettings::default();
        }
        if !self.visible_formats.is_enabled(self.conversion.output_format) {
            if let Some(first_core) = self.visible_formats.visible().into_iter().next() {
                self.conversion.output_format = first_core;
                self.conversion.custom_encoder = None;
                self.conversion.color = ColorSettings::default();
            } else if let Some(first_preset) = self.visible_formats.presets().first().cloned() {
                self.active_preset = Some(first_preset.name.clone());
                first_preset.apply_to(&mut self.conversion);
            }
        }
    }

    fn codec_display_label(&self, codec: &PresetCodec) -> String {
        match codec {
            PresetCodec::Core(format) => format!("{} (GPU + CPU)", format.label()),
            PresetCodec::Custom(name) => self
                .ffmpeg_encoders
                .encoders()
                .and_then(|list| list.iter().find(|item| item.name == *name))
                .map(|item| item.display_name.clone())
                .unwrap_or_else(|| name.clone()),
        }
    }

    fn show_settings_page(&mut self, ui: &mut egui::Ui, viewport_width: f32) {
        let card_inner_w = (viewport_width - 18.0).max(1.0);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let heading_font = egui::TextStyle::Heading.resolve(ui.style());
            ui.label(
                egui::RichText::new("Settings")
                    .font(heading_font)
                    .strong()
                    .color(crate::ui_style::midnight::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let back_btn = egui::Button::new(
                    egui::RichText::new("Back to Converter").color(egui::Color32::WHITE),
                )
                .fill(crate::ui_style::midnight::ACCENT_CYAN_FILL)
                .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::ACCENT_CYAN));
                if ui.add(back_btn).clicked() {
                    self.settings_open = false;
                }
                if ui.button("Reset defaults").clicked() {
                    self.visible_formats = VisibleFormats::default();
                    self.active_preset = None;
                    self.conversion.custom_encoder = None;
                    self.conversion.color = ColorSettings::default();
                    self.draft_codec = PresetCodec::Core(OutputFormat::Hevc);
                    self.draft_color = ColorSettings::default();
                    self.encoder_filter.clear();
                    self.ensure_valid_selected_format();
                    self.save_persisted_settings();
                }
            });
        });

        if let Some(notice) = &self.settings_notice {
            ui.add_space(4.0);
            ui.colored_label(crate::ui_style::midnight::STATUS_RED, notice);
        }

        ui.add_space(8.0);
        // Card 1: Output Preset Builder (Codec from FFmpeg + HDR + Bit Depth + Chroma)
        crate::ui_style::midnight::card_frame().show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.set_max_width(card_inner_w);
            ui.label(egui::RichText::new("Create output preset").strong());
            ui.label(
                egui::RichText::new("Build presets from FFmpeg video encoders, HDR mode, bit depth, and chroma subsampling to add to the front-page selector.")
                    .color(crate::ui_style::midnight::TEXT_MUTED),
            );
            ui.add_space(6.0);

            // Encoder filter + selector
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Output format / encoder").color(crate::ui_style::midnight::TEXT_MUTED));
                if self.ffmpeg_encoders.is_busy() {
                    ui.spinner();
                    ui.label(egui::RichText::new("Scanning FFmpeg...").color(crate::ui_style::midnight::TEXT_MUTED));
                } else if let Some(list) = self.ffmpeg_encoders.encoders() {
                    ui.label(
                        egui::RichText::new(format!("({} FFmpeg encoders found)", list.len()))
                            .color(crate::ui_style::midnight::TEXT_MUTED),
                    );
                } else if self.ffmpeg.verified().is_none() {
                    ui.label(
                        egui::RichText::new("(Validate FFmpeg to load full encoder list)")
                            .color(crate::ui_style::midnight::TEXT_MUTED),
                    );
                }
            });
            ui.add_space(3.0);
            let gap = ui.spacing().item_spacing.x;
            let filter_w = (card_inner_w * 0.42).clamp(110.0, 220.0);
            let combo_w = (card_inner_w - filter_w - gap).max(120.0);
            let query = self.encoder_filter.trim().to_ascii_lowercase();
            let discovered: Vec<_> = self
                .ffmpeg_encoders
                .encoders()
                .map(|list| {
                    list.iter()
                        .filter(|item| {
                            query.is_empty()
                                || item.name.to_ascii_lowercase().contains(&query)
                                || item.display_name.to_ascii_lowercase().contains(&query)
                                || item.description.to_ascii_lowercase().contains(&query)
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let draft_codec_label = self.codec_display_label(&self.draft_codec);
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("settings_preset_codec")
                    .width(combo_w)
                    .selected_text(draft_codec_label)
                    .show_ui(ui, |ui| {
                        for format in OutputFormat::ALL {
                            let label = format!("{} (GPU + CPU)", format.label());
                            if query.is_empty() || label.to_ascii_lowercase().contains(&query) {
                                let candidate = PresetCodec::Core(format);
                                ui.selectable_value(&mut self.draft_codec, candidate, label);
                            }
                        }
                        if !discovered.is_empty() {
                            ui.separator();
                            for item in &discovered {
                                let candidate = PresetCodec::Custom(item.name.clone());
                                let label = if item.description.is_empty() {
                                    item.display_name.clone()
                                } else {
                                    format!("{} — {}", item.display_name, item.description)
                                };
                                ui.selectable_value(&mut self.draft_codec, candidate, label);
                            }
                        }
                    });
                ui.add_sized(
                    egui::vec2(filter_w, 22.0),
                    egui::TextEdit::singleline(&mut self.encoder_filter)
                        .hint_text("Filter (av2, svtav1, vp9...)"),
                );
            });
            if let Some(error) = self.ffmpeg_encoders.error() {
                ui.colored_label(crate::ui_style::midnight::STATUS_RED, error);
            }

            ui.add_space(6.0);
            let col_w = ((card_inner_w - 2.0 * gap) / 3.0).max(100.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(egui::RichText::new("Color / HDR").color(crate::ui_style::midnight::TEXT_MUTED));
                    egui::ComboBox::from_id_salt("settings_hdr_mode")
                        .width(col_w)
                        .selected_text(self.draft_color.hdr.label())
                        .show_ui(ui, |ui| {
                            for mode in HdrMode::ALL {
                                if ui
                                    .selectable_value(&mut self.draft_color.hdr, mode, mode.label())
                                    .changed()
                                    && mode.requires_10bit()
                                {
                                    self.draft_color.bit_depth = BitDepth::Bit10;
                                }
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(egui::RichText::new("Bit depth").color(crate::ui_style::midnight::TEXT_MUTED));
                    let forced_10bit = self.draft_color.hdr.requires_10bit();
                    let effective = self.draft_color.effective_bit_depth();
                    ui.add_enabled_ui(!forced_10bit, |ui| {
                        egui::ComboBox::from_id_salt("settings_bit_depth")
                            .width(col_w)
                            .selected_text(effective.label())
                            .show_ui(ui, |ui| {
                                for depth in BitDepth::ALL {
                                    ui.selectable_value(
                                        &mut self.draft_color.bit_depth,
                                        depth,
                                        depth.label(),
                                    );
                                }
                            });
                    });
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(egui::RichText::new("Chroma").color(crate::ui_style::midnight::TEXT_MUTED));
                    egui::ComboBox::from_id_salt("settings_chroma")
                        .width(col_w)
                        .selected_text(self.draft_color.chroma.label())
                        .show_ui(ui, |ui| {
                            for chroma in ChromaSubsampling::ALL {
                                ui.selectable_value(
                                    &mut self.draft_color.chroma,
                                    chroma,
                                    chroma.label(),
                                );
                            }
                        });
                });
            });

            ui.add_space(6.0);
            let draft_preset = OutputPreset::from_parts(self.draft_codec.clone(), self.draft_color);
            let already_added = self.visible_formats.has_preset_name(&draft_preset.name);
            let well_w = (card_inner_w - 14.0).max(1.0);
            let add_btn_w = 104.0;
            let info_w = (well_w - add_btn_w - gap).max(120.0);
            crate::ui_style::midnight::well_frame().show(ui, |ui| {
                ui.set_width(well_w);
                ui.set_max_width(well_w);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(info_w);
                        ui.set_max_width(info_w);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&draft_preset.name)
                                    .strong()
                                    .color(crate::ui_style::midnight::ACCENT_CYAN),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(draft_preset.summary())
                                    .color(crate::ui_style::midnight::TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let add_label = if already_added { "Added" } else { "+ Add preset" };
                        let btn = if already_added {
                            egui::Button::new(add_label)
                        } else {
                            egui::Button::new(egui::RichText::new(add_label).color(egui::Color32::WHITE))
                                .fill(crate::ui_style::midnight::ACCENT_CYAN_FILL)
                                .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::ACCENT_CYAN))
                        };
                        if ui.add_enabled(!already_added, btn).clicked() {
                            if self.visible_formats.add_preset(draft_preset) {
                                self.save_persisted_settings();
                            }
                            ui.ctx().request_repaint();
                        }
                    });
                });
            });
        });

        ui.add_space(8.0);
        // Card 2: Front-page Output Format Selector contents
        crate::ui_style::midnight::card_frame().show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.set_max_width(card_inner_w);
            ui.label(egui::RichText::new("Output formats shown on front page").strong());
            ui.add_space(4.0);

            let enabled_count = self.visible_formats.enabled_count();
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Built-in:").color(crate::ui_style::midnight::TEXT_MUTED));
                for format in OutputFormat::ALL {
                    let mut checked = self.visible_formats.is_enabled(format);
                    let is_last = checked && enabled_count <= 1;
                    if ui
                        .add_enabled(!is_last, egui::Checkbox::new(&mut checked, format.label()))
                        .on_hover_text(format.description())
                        .changed()
                        && self.visible_formats.set_enabled(format, checked)
                    {
                        self.ensure_valid_selected_format();
                        self.save_persisted_settings();
                        if self.conversion.custom_encoder.is_none() {
                            self.gpu.select_format(
                                self.ffmpeg.verified().cloned(),
                                self.conversion.output_format,
                            );
                        }
                        ui.ctx().request_repaint();
                    }
                }
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new("Custom presets").color(crate::ui_style::midnight::TEXT_MUTED));
            let well_w = (card_inner_w - 14.0).max(1.0);
            let mut remove_idx = None;
            let mut select_preset: Option<OutputPreset> = None;
            let presets: Vec<OutputPreset> = self.visible_formats.presets().to_vec();
            let total_enabled = self.visible_formats.enabled_count();
            crate::ui_style::midnight::well_frame().show(ui, |ui| {
                ui.set_width(well_w);
                ui.set_max_width(well_w);
                if presets.is_empty() {
                    ui.label(
                        egui::RichText::new("No custom presets yet. Build one above (e.g. AV2-SDR-8BIT-4:2:0 or HEVC-HDR10-10BIT-4:2:0) and click + Add preset.")
                            .color(crate::ui_style::midnight::TEXT_MUTED),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("settings_custom_presets_list")
                        .auto_shrink([false, true])
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (idx, preset) in presets.iter().enumerate() {
                                let is_active =
                                    self.active_preset.as_deref() == Some(preset.name.as_str());
                                ui.horizontal(|ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add_enabled(total_enabled > 1, egui::Button::new("Remove"))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(
                                                !is_active,
                                                egui::Button::new(if is_active { "Active" } else { "Use" }),
                                            )
                                            .clicked()
                                        {
                                            select_preset = Some(preset.clone());
                                        }
                                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                            ui.label(
                                                egui::RichText::new(&preset.name)
                                                    .strong()
                                                    .color(if is_active {
                                                        crate::ui_style::midnight::ACCENT_CYAN
                                                    } else {
                                                        crate::ui_style::midnight::TEXT_PRIMARY
                                                    }),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(preset.summary())
                                                        .color(crate::ui_style::midnight::TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    });
                                });
                            }
                        });
                }
            });
            if let Some(preset) = select_preset {
                self.active_preset = Some(preset.name.clone());
                preset.apply_to(&mut self.conversion);
                self.save_persisted_settings();
                if self.conversion.custom_encoder.is_none() {
                    self.gpu.select_format(
                        self.ffmpeg.verified().cloned(),
                        self.conversion.output_format,
                    );
                }
                ui.ctx().request_repaint();
            }
            if let Some(idx) = remove_idx {
                if self.visible_formats.remove_preset(idx) {
                    self.ensure_valid_selected_format();
                    self.save_persisted_settings();
                    if self.conversion.custom_encoder.is_none() {
                        self.gpu.select_format(
                            self.ffmpeg.verified().cloned(),
                            self.conversion.output_format,
                        );
                    }
                    ui.ctx().request_repaint();
                }
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Saved automatically to {} beside Converter.exe.",
                    crate::settings_store::SETTINGS_FILENAME
                ))
                .color(crate::ui_style::midnight::TEXT_MUTED),
            );
        });

        ui.add_space(8.0);
        // Card 3: Read-only FFmpeg & Hardware diagnostics
        crate::ui_style::midnight::card_frame().show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.set_max_width(card_inner_w);
            ui.label(egui::RichText::new("Hardware & FFmpeg Diagnostics").strong());
            ui.add_space(4.0);
            let well_w = (card_inner_w - 14.0).max(1.0);
            crate::ui_style::midnight::well_frame().show(ui, |ui| {
                ui.set_width(well_w);
                ui.set_max_width(well_w);
                self.show_gpu_diagnostics_body(ui);
            });
        });
        ui.add_space(8.0);
    }

    fn start_folder(&mut self) {

        if self.folder_scan.is_some() || self.watch.is_some() || self.watch_confirmation.is_some() {
            self.conversion_error = Some("Folder processing is already active".to_owned());
            return;
        }
        let Some(root) = self.conversion.folder.clone() else {
            self.conversion_error = Some("Choose a folder before pressing Start".to_owned());
            return;
        };
        let Some(ffmpeg) = self.ffmpeg.verified().cloned() else {
            self.conversion_error = Some("Validate FFmpeg before starting folder processing".to_owned());
            return;
        };
        if !self.conversion_profile_ready(&ffmpeg) {
            self.conversion_error = Some(
                "GPU settings are being validated. Wait for Processing unit choices to become available, then press Start again, or select CPU."
                    .to_owned(),
            );
            return;
        }
        self.start_folder_verified(root, ffmpeg);
    }

    fn start_folder_verified(&mut self, root: PathBuf, ffmpeg: VerifiedFfmpeg) {
        if self.jobs.is_none() {
            match ConversionQueue::new() {
                Ok(queue) => self.jobs = Some(queue),
                Err(error) => {
                    self.conversion_error = Some(error);
                    return;
                }
            }
        }
        match FolderScan::start(root, self.conversion.include_subfolders) {
            Ok(scan) => {
                self.folder_scan = Some(FolderRun {
                    scan,
                    settings: self.conversion.clone(),
                    backends: self.conversion_backends(&ffmpeg),
                    ffmpeg,
                    pending: Vec::new(),
                    submitted: 0,
                    drained: false,
                });
                self.folder_status = "Scanning selected folder...".to_owned();
                self.conversion_error = None;
            }
            Err(error) => self.conversion_error = Some(error),
        }
    }

    fn poll_folder(&mut self) {
        match self.folder_picker.poll() {
            Ok(Some(folder)) => {
                self.stop_watch("Watchfolder stopped because the selected folder changed.");
                self.conversion.folder = Some(folder);
            }
            Ok(None) => {}
            Err(error) => self.conversion_error = Some(error),
        }
        let Some(run) = &mut self.folder_scan else { return };
        let Some(queue) = &self.jobs else { return };
        let slots = queue.remaining_capacity();
        if run.pending.is_empty() && !run.drained {
            for _ in 0..slots.min(32) {
                match run.scan.try_next() {
                    Ok(input) => run.pending.push(input),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        run.drained = true;
                        break;
                    }
                }
            }
        }
        if !run.pending.is_empty() && run.pending.len() <= slots {
            match queue.enqueue_with_backends(run.pending.clone(), &run.settings, &run.ffmpeg, &run.backends) {
                Ok(accepted) => {
                    run.submitted += accepted;
                    run.pending.clear();
                }
                Err(error) => {
                    run.scan.cancel();
                    self.conversion_error = Some(format!(
                        "Folder admission stopped: {error}. {} discovered files remain unqueued; Cancel and rerun after resolving the queue error.",
                        run.pending.len(),
                    ));
                }
            }
        }
        let progress = run.scan.progress();
        self.folder_status = format!(
            "{}: {} entries inspected; {} queued; {} excluded; {} errors{}",
            if run.drained { "Folder enumeration finished" } else { "Folder processing" },
            progress.visited, run.submitted, progress.skipped, progress.errors,
            if progress.limit_reached { "; safety limit reached, scan incomplete" } else { "" },
        );
        if !progress.diagnostics.is_empty() {
            self.folder_status.push_str(" - ");
            self.folder_status.push_str(&progress.diagnostics.join(" | "));
        }
        if run.drained && run.pending.is_empty() {
            self.folder_scan = None;
        }
    }

    fn cancel_conversion(&mut self) {
        self.stop_watch("Watchfolder stopped; use the checkbox to restart monitoring.");
        if let Some(run) = self.folder_scan.take() {
            run.scan.cancel();
            self.folder_status = format!(
                "Folder processing cancelled after {} queued files; remaining candidates were not submitted.",
                run.submitted,
            );
        }
        if let Some(queue) = &self.jobs {
            queue.cancel_all();
        }
    }

    fn handle_dropped_paths(&mut self, paths: Vec<Option<PathBuf>>) {
        if paths.is_empty() {
            return;
        }


        if paths.len() > MAX_RETAINED_JOBS {
            self.conversion_error = Some(format!("Drop at most {MAX_RETAINED_JOBS} files at a time."));
            return;
        }
        if paths.iter().any(Option::is_none) {
            self.conversion_error = Some(
                "Only local files can be converted; this drop contains an item without a local path."
                    .to_owned(),
            );
            return;
        }

        self.enqueue_inputs(paths.into_iter().flatten().collect());
    }

    fn conversion_backends(&self, ffmpeg: &VerifiedFfmpeg) -> Vec<GpuBrand> {
        if self.conversion.custom_encoder.is_some() {
            return Vec::new();
        }
        self.backend_selection.candidates(&self.gpu.backends_for_format(
            ffmpeg, self.conversion.output_format,
        ))
    }

    fn conversion_profile_ready(&self, ffmpeg: &VerifiedFfmpeg) -> bool {
        self.conversion.custom_encoder.is_some()
            || self.backend_selection.cpu_pinned()
            || self.gpu.is_settled_for_format(
                ffmpeg, self.conversion.output_format, &self.conversion.controls,
            )
    }

    fn enqueue_inputs(&mut self, inputs: Vec<PathBuf>) {
        let Some(ffmpeg) = self.ffmpeg.verified().cloned() else {
            self.conversion_error = Some(
                "Validate FFmpeg with Browse or Recheck, then drop the files again.".to_owned(),
            );
            return;
        };
        if !self.conversion_profile_ready(&ffmpeg) {
            self.conversion_error = Some(
                "GPU checks for the selected output format are still running. Wait for them to finish, then drop the files again, or select CPU."
                    .to_owned(),
            );
            return;
        }
        if self.jobs.is_none() {
            match ConversionQueue::new() {
                Ok(queue) => self.jobs = Some(queue),
                Err(error) => {
                    self.conversion_error = Some(error);
                    return;
                }
            }
        }
        if let Some(queue) = &self.jobs {
            let backends = self.conversion_backends(&ffmpeg);
            self.conversion_error = queue.enqueue_with_backends(inputs, &self.conversion, &ffmpeg, &backends).err();
        }
    }

    fn show_conversion_header(&mut self, ui: &mut egui::Ui) {
        let inner_w = (ui.available_width() - 24.0).max(1.0);
        let banner = egui::Frame::new()
            .fill(crate::ui_style::midnight::DROP_BG)
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 3))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.vertical_centered(|ui| {
                    let mut font = egui::TextStyle::Heading.resolve(ui.style());
                    font.size = (font.size - 1.0).max(egui::TextStyle::Body.resolve(ui.style()).size);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Drop files anywhere to convert")
                                .font(font)
                                .color(crate::ui_style::midnight::ACCENT_AMBER_TEXT),
                        )
                        .wrap(),
                    )
                    .on_hover_text("Drop files anywhere in the program window to convert");
                });
            });
        crate::ui_style::midnight::draw_dashed_rect(
            ui.painter(),
            banner.response.rect.shrink(0.5),
            egui::Stroke::new(1.0, crate::ui_style::midnight::DROP_BORDER),
            6.0,
            4.0,
        );
    }

    fn show_queue(
        &mut self,
        ui: &mut egui::Ui,
        viewport_width: f32,
        viewport_height: f32,
        content_top: f32,
    ) {
        ui.set_max_width(viewport_width);
        let jobs = self.jobs.as_ref().map(ConversionQueue::snapshot).unwrap_or_default();
        if let Some(job) = jobs.iter().find(|job| job.phase == JobPhase::Running) {
            let work = self.jobs.as_ref().and_then(ConversionQueue::work_progress);
            job_progress_ui::show(ui, job, work.as_ref());
        } else {
            let waiting = jobs.iter().filter(|job| job.phase == JobPhase::Queued).count();
            let text = if waiting == 0 { "Idle".to_owned() } else { format!("{waiting} files waiting") };
            crate::ui_style::midnight::draw_progress_bar(ui, 0.0, &text, false);
        }
        let busy = self.watch.is_some() || self.watch_confirmation.is_some()
            || self.folder_scan.is_some() || jobs.iter().any(|job| !job.phase.is_terminal());
        let worker_error = self.jobs.as_ref().and_then(ConversionQueue::worker_error);
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!(
                "{} completed · {} skipped · {} failed · {} cancelled",
                jobs.iter().filter(|job| job.phase == JobPhase::Completed).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Skipped).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Failed).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Cancelled).count(),
            ))
            .color(crate::ui_style::midnight::TEXT_MUTED),
        );
        ui.add_space(2.0);
        let clear_clicked = ui.horizontal(|ui| {
            let cancel_btn = if busy {
                egui::Button::new(
                    egui::RichText::new("Cancel").color(crate::ui_style::midnight::STATUS_RED),
                )
                .fill(crate::ui_style::midnight::STATUS_RED_BG)
                .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::STATUS_RED_BORDER))
            } else {
                egui::Button::new("Cancel")
            };
            if ui.add_enabled(busy, cancel_btn).clicked() {
                self.cancel_conversion();
            }
            conversion_log::show_buttons(
                ui, &jobs, self.conversion_error.as_deref(), worker_error.as_deref(),
            )
        }).inner;
        if clear_clicked {
            if let Some(queue) = &self.jobs {
                queue.clear_finished();
            }
            ui.ctx().request_repaint();
        }
        if let Some(error) = &self.conversion_error {
            ui.colored_label(crate::ui_style::midnight::STATUS_RED, error);
        }
        if let Some(error) = &worker_error {
            ui.colored_label(crate::ui_style::midnight::STATUS_RED, error);
        }
        ui.add_space(2.0);
        // Content-relative measurements cancel the outer scroll offset. Never use
        // the unbounded scrolling UI's available height or its shifted screen y.
        // Subtract well_frame top/bottom margin+stroke (14px) + bottom breathing room
        // so the log box fills the viewport cleanly without activating outer scroll.
        let used_height = ui.next_widget_position().y - content_top;
        let log_height = (viewport_height - used_height - 26.0).max(76.0);
        let well_inner_w = (viewport_width - 14.0).max(1.0);
        crate::ui_style::midnight::well_frame().show(ui, |ui| {
            ui.set_width(well_inner_w);
            ui.set_max_width(well_inner_w);
            Self::show_job_rows(ui, &jobs, log_height);
        });
    }

    fn show_job_rows(ui: &mut egui::Ui, jobs: &[JobView], max_height: f32) -> egui::Rect {
        ui.spacing_mut().scroll.floating = false;
        egui::ScrollArea::vertical()
            .id_salt("conversion_files")
            .auto_shrink([false, false])
            .max_height(max_height)
            .show(ui, |ui| {
            if jobs.is_empty() {
                ui.label("No files queued.");
            }
            for job in jobs {
                let name = job.input.file_name().unwrap_or(job.input.as_os_str()).to_string_lossy();
                egui::CollapsingHeader::new(format!("{} - {name}", job.phase.label()))
                    .id_salt(job.id)
                    .show(ui, |ui| {
                        ui.label(job.input.display().to_string());
                        if job.phase == JobPhase::Failed {
                            ui.colored_label(egui::Color32::RED, &job.detail);
                        } else {
                            ui.label(&job.detail);
                        }
                        if let Some(reason) = &job.fallback_reason {
                            ui.small(format!("GPU fallback: {reason}"));
                        }
                        if let Some(output) = &job.output {
                            ui.small(format!("Output destination: {}", output.display()));
                        }
                        if !job.diagnostics.is_empty() {
                            ui.collapsing("Encoder diagnostics", |ui| {
                                ui.monospace(&job.diagnostics);
                            });
                        }
                    });
            }
        }).inner_rect
    }

    fn show_ffmpeg_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.ffmpeg.is_busy() {
                let status = if self.ffmpeg.is_downloading() { "DOWNLOADING" } else { "CHECKING" };
                crate::ui_style::midnight::draw_status_pill(
                    ui,
                    crate::ui_style::midnight::ACCENT_AMBER,
                    crate::ui_style::midnight::ACCENT_AMBER_TEXT,
                    crate::ui_style::midnight::STATUS_AMBER_BG,
                    crate::ui_style::midnight::STATUS_AMBER_BORDER,
                    "FFmpeg",
                    status,
                    true,
                );
            } else if self.ffmpeg.verified().is_some() {
                crate::ui_style::midnight::draw_status_pill(
                    ui,
                    crate::ui_style::midnight::STATUS_GREEN,
                    crate::ui_style::midnight::STATUS_GREEN,
                    crate::ui_style::midnight::STATUS_GREEN_BG,
                    crate::ui_style::midnight::STATUS_GREEN_BORDER,
                    "FFmpeg",
                    "FOUND",
                    false,
                );
            } else {
                crate::ui_style::midnight::draw_status_pill(
                    ui,
                    crate::ui_style::midnight::STATUS_RED,
                    crate::ui_style::midnight::STATUS_RED,
                    crate::ui_style::midnight::STATUS_RED_BG,
                    crate::ui_style::midnight::STATUS_RED_BORDER,
                    "FFmpeg",
                    "NOT FOUND",
                    false,
                );
            }

            let busy = self.ffmpeg.is_busy();
            let can_download = !busy && cfg!(all(windows, target_arch = "x86_64"))
                && self.folder_scan.is_none() && self.watch.is_none()
                && self.watch_confirmation.is_none()
                && !self.jobs.as_ref().is_some_and(ConversionQueue::is_busy)
                && !self.gpu.is_busy();

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new("Recheck")).clicked() {
                    self.ffmpeg.discover();
                    self.gpu.recheck();
                    self.ffmpeg_encoders = crate::ffmpeg_encoders::FfmpegEncoderService::default();
                }
                let download_btn = if can_download && self.ffmpeg.verified().is_none() {
                    egui::Button::new(egui::RichText::new("Download").color(egui::Color32::WHITE))
                        .fill(crate::ui_style::midnight::ACCENT_CYAN_FILL)
                        .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::ACCENT_CYAN))
                } else {
                    egui::Button::new("Download")
                };
                if ui.add_enabled(can_download, download_btn)
                    .on_hover_text("Download the latest Windows x86_64 GPL FFmpeg from FFmpeg-Builds. Validate before and after installation beside Converter. Retry temporary sharing conflicts briefly, then remove this install's temporary files after successful recheck. Retain recovery files on installation or rollback failure. Available when media work and discovery are idle.")
                    .clicked()
                {
                    self.ffmpeg.download();
                }
                if ui.add_enabled(!busy, egui::Button::new("Browse")).clicked() {
                    self.ffmpeg.browse();
                }
            });
        });

        if let Some(status) = self.ffmpeg.download_status().filter(|_| self.ffmpeg.is_downloading()) {
            ui.add(egui::Label::new(status).wrap());
        }
        if let Some(error) = self.ffmpeg.error() {
            ui.add(
                egui::Label::new(egui::RichText::new(error).color(crate::ui_style::midnight::STATUS_RED))
                    .wrap(),
            );
        }
    }

    fn show_gpu_diagnostics_body(&self, ui: &mut egui::Ui) {
        if self.ffmpeg.verified().is_none() {
            ui.label(
                egui::RichText::new("No validated FFmpeg yet. Use Browse or Download to configure FFmpeg.")
                    .color(crate::ui_style::midnight::TEXT_MUTED),
            );
        } else if self.gpu.is_busy() {
            ui.label("Checking conversion GPUs...");
        } else if let Some(error) = self.gpu.error() {
            ui.add(egui::Label::new(error).wrap().selectable(true));
        } else if let Some(report) = self.gpu.report().filter(|report| {
            self.ffmpeg.verified() == Some(&report.executable)
        }) {
            ui.add(egui::Label::new(format!(
                "FFmpeg: {}", report.executable.path.display(),
            )).wrap().selectable(true));
            ui.add(egui::Label::new(&report.executable.version)
                .wrap().selectable(true));
            let (timing_option, timing_value) = report.executable.video_sync.arguments();
            ui.label(format!("Timestamp mode: {timing_option} {timing_value}"));
            for probe in &report.encoders {
                let detail = match &probe.result {
                    crate::gpu::ProbeResult::Usable => "Validated".to_owned(),
                    crate::gpu::ProbeResult::NotIncluded => {
                        "Encoder not included in this FFmpeg build".to_owned()
                    }
                    crate::gpu::ProbeResult::Failed(reason) => reason.clone(),
                };
                ui.add(egui::Label::new(format!(
                    "{}: {detail}", probe.brand.label(),
                )).wrap().selectable(true));
            }
        } else {
            ui.label("No current conversion GPU result. Use Recheck to retry.");
        }
    }

    fn show_ffmpeg(&mut self, ui: &mut egui::Ui) {
        self.show_ffmpeg_row(ui);
        if self.ffmpeg.verified().is_some() {
            ui.collapsing("Conversion GPU diagnostics", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("conversion_gpu_diagnostics")
                    .max_height(160.0)
                    .show(ui, |ui| self.show_gpu_diagnostics_body(ui));
            });
        }
    }

    fn refresh_controls_backend(&mut self) {
        if self.conversion.custom_encoder.is_some() {
            self.controls_backend = None;
        } else if self.backend_selection.cpu_pinned()
            || self.gpu.report().is_some()
            || self.gpu.error().is_some()
        {
            let available = self.ffmpeg.verified()
                .map(|ffmpeg| self.gpu.backends_for_format(
                    ffmpeg, self.conversion.output_format,
                )).unwrap_or_default();
            self.controls_backend = self.backend_selection.selected(&available).brand();
        }
        self.conversion.controls.synchronize_scenario(
            self.conversion.output_format, self.controls_backend,
        );
    }

    fn show_convert(&mut self, ui: &mut egui::Ui, viewport_width: f32, viewport_height: f32) {
        ui.set_max_width(viewport_width);
        let content_top = ui.next_widget_position().y;
        // A late startup probe must not replace a held slider's preset scale.
        if !ui.input(|input| input.pointer.primary_down()) {
            self.refresh_controls_backend();
        }

        ui.add_space(2.0);
        ui.scope(|parent_ui| {
            let ui = &mut *parent_ui;
            // Reserve fixed widths for BOTH columns from the minimum window width so
            // sliders, Repair, Output settings, and Batch convert never stretch, shift,
            // or react visually when resizing the window.
            let font = ui.style().override_font_id.clone()
                .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
            let presets = crate::conversion_profiles::speed_presets_for(
                self.conversion.output_format, self.controls_backend,
            );
            let widest = [
                "Quality", "Speed", "Size", "Best but big", "Slow but small",
                "Small file", "Worst but small", "Fast but big", "Big file",
                "(CRF40)", "(QP40)",
            ].into_iter().chain(presets.iter().copied()).map(|text| {
                ui.painter().layout(
                    text.to_owned(), font.clone(), ui.visuals().text_color(), f32::INFINITY,
                ).size().x.ceil() + 4.0
            }).fold(24.0_f32, f32::max);
            let gap = ui.spacing().item_spacing.x;
            let left_width = 3.0 * (widest + 14.0) + 2.0 * gap + 1.0;
            let bounds = ui.available_rect_before_wrap();
            let right_left = bounds.left() + left_width + gap;
            let fixed_right_width =
                (crate::MINIMUM_WINDOW_SIZE[0] - 16.0 - left_width - gap - 2.0).max(160.0);
            let right_width = fixed_right_width.min((viewport_width - left_width - gap - 2.0).max(160.0));
            let card_inner_w = (right_width - 18.0).max(1.0);
            let res_label_height = ui
                .painter()
                .layout(
                    "Output resolution (downscale only)".to_owned(),
                    font.clone(),
                    crate::ui_style::midnight::TEXT_MUTED,
                    card_inner_w,
                )
                .size()
                .y
                .ceil();
            let mut columns = [
                ui.new_child(egui::UiBuilder::new()
                    .id_salt("conversion_sliders")
                    .max_rect(egui::Rect::from_min_max(
                        bounds.min, egui::pos2(bounds.left() + left_width, bounds.bottom()),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Min))),
                ui.new_child(egui::UiBuilder::new()
                    .id_salt("conversion_options")
                    .max_rect(egui::Rect::from_min_max(
                        egui::pos2(right_left, bounds.top()),
                        egui::pos2(right_left + right_width, bounds.bottom()),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Min))),
            ];
            let ui = &mut columns[1];
            ui.set_width(right_width);
            ui.set_max_width(right_width);
            crate::ui_style::midnight::card_frame().show(ui, |ui| {
                ui.set_width(card_inner_w);
                ui.set_max_width(card_inner_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(egui::RichText::new("Output settings").strong());
                ui.allocate_ui_with_layout(
                    egui::vec2(card_inner_w, res_label_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Output resolution (downscale only)")
                                    .color(crate::ui_style::midnight::TEXT_MUTED),
                            )
                            .wrap(),
                        );
                    },
                );
                let selected_res = self.conversion.resolution.label();
                let custom_choice = OutputResolution::custom(
                    self.conversion.custom_width,
                    self.conversion.custom_height,
                );
                egui::ComboBox::from_id_salt("conversion_resolution")
                    .width(card_inner_w)
                    .selected_text(selected_res)
                    .show_ui(ui, |ui| {
                        for choice in [
                            OutputResolution::NoChange,
                            OutputResolution::P720,
                            OutputResolution::P1080,
                            custom_choice,
                        ] {
                            let is_selected = match (self.conversion.resolution, choice) {
                                (OutputResolution::Custom { .. }, OutputResolution::Custom { .. }) => true,
                                (a, b) => a == b,
                            };
                            if ui.selectable_label(is_selected, choice.label()).clicked() {
                                self.conversion.resolution = choice;
                            }
                        }
                    });
                if self.conversion.resolution.is_custom() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(egui::RichText::new("W").color(crate::ui_style::midnight::TEXT_MUTED));
                        let w_changed = ui.add_sized(
                            egui::vec2(58.0, 22.0),
                            egui::DragValue::new(&mut self.conversion.custom_width)
                                .range(crate::settings::CUSTOM_RESOLUTION_MIN..=crate::settings::CUSTOM_RESOLUTION_MAX)
                                .speed(2.0),
                        ).changed();
                        ui.label(egui::RichText::new("x").color(crate::ui_style::midnight::TEXT_MUTED));
                        ui.label(egui::RichText::new("H").color(crate::ui_style::midnight::TEXT_MUTED));
                        let h_changed = ui.add_sized(
                            egui::vec2(58.0, 22.0),
                            egui::DragValue::new(&mut self.conversion.custom_height)
                                .range(crate::settings::CUSTOM_RESOLUTION_MIN..=crate::settings::CUSTOM_RESOLUTION_MAX)
                                .speed(2.0),
                        ).changed();
                        if w_changed || h_changed {
                            self.conversion.resolution = OutputResolution::custom(
                                self.conversion.custom_width,
                                self.conversion.custom_height,
                            );
                        }
                    });
                }

                let previous_format = self.conversion.output_format;
                let previous_custom = self.conversion.custom_encoder.clone();
                let previous_preset = self.active_preset.clone();
                ui.label(
                    egui::RichText::new("Output format")
                        .color(crate::ui_style::midnight::TEXT_MUTED),
                );
                let visible_formats = self.visible_formats.visible();
                let presets: Vec<OutputPreset> = self.visible_formats.presets().to_vec();
                let selected_format_label = self
                    .active_preset
                    .as_deref()
                    .unwrap_or_else(|| self.conversion.output_format.label());
                egui::ComboBox::from_id_salt("conversion_output_format")
                    .width(card_inner_w)
                    .selected_text(selected_format_label)
                    .show_ui(ui, |ui| {
                        for format in visible_formats {
                            let is_selected = self.active_preset.is_none()
                                && self.conversion.output_format == format;
                            if ui.selectable_label(is_selected, format.label()).clicked() {
                                self.active_preset = None;
                                self.conversion.output_format = format;
                                self.conversion.custom_encoder = None;
                                self.conversion.color = ColorSettings::default();
                            }
                        }
                        if !presets.is_empty() {
                            ui.separator();
                            for preset in presets {
                                let is_selected =
                                    self.active_preset.as_deref() == Some(preset.name.as_str());
                                if ui.selectable_label(is_selected, &preset.name).clicked() {
                                    self.active_preset = Some(preset.name.clone());
                                    preset.apply_to(&mut self.conversion);
                                }
                            }
                        }
                    });
                if self.conversion.output_format != previous_format
                    || self.conversion.custom_encoder != previous_custom
                    || self.active_preset != previous_preset
                {
                    self.save_persisted_settings();
                    if self.conversion.custom_encoder.is_none() {
                        self.gpu.select_format(
                            self.ffmpeg.verified().cloned(), self.conversion.output_format,
                        );
                    }
                    ui.ctx().request_repaint();
                }

                self.show_processing_unit(ui);
                ui.add_space(2.0);
                ui.checkbox(&mut self.conversion.no_sound, "Remove sound");
            });

            ui.add_space(6.0);
            crate::ui_style::midnight::card_frame().show(ui, |ui| {
                ui.set_width(card_inner_w);
                ui.set_max_width(card_inner_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(egui::RichText::new("Batch convert").strong());
                ui.horizontal(|ui| {
                    let browse_w = 60.0;
                    let path_outer_w = (card_inner_w - browse_w - ui.spacing().item_spacing.x).max(40.0);
                    let path_inner_w = (path_outer_w - 10.0).max(20.0);
                    egui::Frame::new()
                        .fill(crate::ui_style::midnight::WELL_BG)
                        .stroke(egui::Stroke::new(1.0, crate::ui_style::midnight::CARD_BORDER))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(5, 4))
                        .show(ui, |ui| {
                            ui.set_width(path_inner_w);
                            ui.set_max_width(path_inner_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        self.conversion.folder.as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "No folder selected".to_owned()),
                                    )
                                    .color(crate::ui_style::midnight::TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        });
                    if ui.add_enabled(
                        !self.folder_picker.is_busy(),
                        egui::Button::new("Browse").min_size(egui::vec2(browse_w, 24.0)),
                    ).clicked() {
                        if let Err(error) = self.folder_picker.browse() {
                            self.conversion_error = Some(error);
                        }
                    }
                });
                if ui.checkbox(&mut self.conversion.include_subfolders, "Include subfolders").changed() {
                    self.stop_watch("Watchfolder stopped because its subfolder scope changed.");
                }
                self.show_watch_checkbox(ui);
                ui.add_space(2.0);
                let can_start = self.watch.is_none() && self.watch_confirmation.is_none()
                    && self.folder_scan.is_none() && !self.folder_picker.is_busy()
                    && self.conversion.folder.is_some()
                    && self.ffmpeg.verified().is_some_and(|ffmpeg| self.conversion_profile_ready(ffmpeg));
                let start_clicked = {
                    let font = ui.style().override_font_id.clone()
                        .unwrap_or_else(|| egui::TextStyle::Button.resolve(ui.style()));
                    let text_color = if can_start {
                        egui::Color32::WHITE
                    } else {
                        crate::ui_style::midnight::TEXT_MUTED
                    };
                    let galley = ui.painter().layout(
                        "Start".to_owned(), font.clone(), text_color, f32::INFINITY,
                    );
                    let response = ui.add_enabled(
                        can_start,
                        egui::Button::new(
                            egui::RichText::new("Start").font(font).color(egui::Color32::TRANSPARENT),
                        )
                        .min_size(egui::vec2(card_inner_w, 26.0)),
                    );
                    let fill = if can_start && response.is_pointer_button_down_on() {
                        crate::ui_style::midnight::ACCENT_CYAN_DOWN
                    } else if can_start && (response.hovered() || response.has_focus()) {
                        crate::ui_style::midnight::ACCENT_CYAN_HOVER
                    } else if can_start {
                        crate::ui_style::midnight::ACCENT_CYAN_FILL
                    } else {
                        crate::ui_style::midnight::CONTROL_BG
                    };
                    ui.painter().rect_filled(response.rect, 6.0, fill);
                    let border = if response.has_focus() {
                        egui::Color32::WHITE
                    } else if can_start {
                        crate::ui_style::midnight::ACCENT_CYAN
                    } else {
                        crate::ui_style::midnight::CONTROL_BORDER
                    };
                    ui.painter().rect_stroke(
                        response.rect, 6.0,
                        egui::Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().galley(
                        response.rect.center() - galley.size() / 2.0,
                        galley, text_color,
                    );
                    response.clicked()
                };
                if start_clicked {
                    self.start_folder();
                }
                if !self.folder_status.is_empty() {
                    ui.small(&self.folder_status);
                }
            });

            let changed = conversion_controls_ui::show(
                &mut columns[0], &mut self.conversion.controls, self.controls_backend,
                self.conversion.output_format,
            );
            if changed {
                columns[0].ctx().request_repaint();
            }
            repair_ui::show(&mut columns[0], &mut self.conversion.repair);
            parent_ui.advance_cursor_after_rect(columns[0].min_rect().union(columns[1].min_rect()));
        });


        ui.add_space(6.0);
        self.show_queue(ui, viewport_width, viewport_height, content_top);
    }


}

#[cfg(test)]
#[path = "slider_scenario_tests.rs"]
mod slider_scenario_tests;

#[cfg(test)]
#[path = "log_viewport_tests.rs"]
mod log_viewport_tests;

impl eframe::App for ConverterApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        crate::ui_style::midnight::CANVAS.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.show(ctx);

    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_header_has_no_navigation_buttons_or_activity_frames() {
        let mut app = ConverterApp::default();
        let ctx = egui::Context::default();
        crate::ui_style::apply_text_size_floor(&ctx);
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.show_conversion_header(ui);
            });
        });
        let texts = output.shapes.iter().filter_map(|clipped| {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                Some(text.galley.job.text.as_str())
            } else { None }
        }).collect::<Vec<_>>();
        assert!(texts.contains(&"Drop files anywhere to convert"));
        assert!(!texts.contains(&"Convert"));
        assert!(!texts.contains(&"Record"));
        let red = egui::Color32::from_rgb(210, 45, 45);
        assert!(!output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::epaint::Shape::Rect(rect)
                if rect.stroke.color == red)
        }));
    }

    #[test]
    fn conversion_hint_is_centered_without_navigation_buttons() {
        for size in [crate::INITIAL_WINDOW_SIZE, crate::MINIMUM_WINDOW_SIZE] {
            let mut app = ConverterApp::default();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(size[0], size[1]),
                )),
                ..Default::default()
            };
            for _ in 0..2 {
                let _ = ctx.run(input.clone(), |ctx| app.show(ctx));
            }
            let output = ctx.run(input, |ctx| app.show(ctx));
            let texts = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape {
                    Some(text)
                } else { None }
            }).collect::<Vec<_>>();
            for forbidden in ["Record", "Stop", "Set record area", "Show mouse pointer"] {
                assert!(!texts.iter().any(|text| text.galley.job.text == forbidden));
            }
            assert!(!texts.iter().any(|text| text.galley.job.text == "Convert"));
            let headline = texts.iter().find(|text| {
                text.galley.job.text == "Drop files anywhere to convert"
            }).expect("Conversion hint is always visible");
            let headline_center = headline.pos + headline.galley.rect.center().to_vec2();

            assert!((headline_center.x - size[0] / 2.0).abs() <= 1.0,
                "The drop hint must be horizontally centered");
            assert!(headline.pos.x + headline.galley.rect.right() <= size[0] - 8.0);
            assert_eq!(headline.galley.rows.len(), 1);
            let expected_font = (egui::TextStyle::Heading.resolve(&ctx.style()).size - 1.0)
                .max(egui::TextStyle::Body.resolve(&ctx.style()).size);
            assert!((headline.galley.job.sections[0].format.font_id.size - expected_font).abs() < 0.01);
            assert_eq!(headline.galley.job.sections[0].format.color,
                crate::ui_style::midnight::ACCENT_AMBER_TEXT);
            let ffmpeg = texts.iter().find(|text| text.galley.job.text == "FFmpeg").unwrap();
            assert!(ffmpeg.pos.y < headline.pos.y, "FFmpeg status pill sits above the drop banner");
        }
    }

    fn render_converter(size: [f32; 2]) {
        let mut app = ConverterApp::default();
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| app.show(ctx));
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn convert_tab_renders_without_a_native_window() {
        let mut previous_slider_centers: Option<[f32; 3]> = None;
        for size in [crate::MINIMUM_WINDOW_SIZE, [900.0, 900.0]] {
            let mut app = ConverterApp::default();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(size[0], size[1]),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| app.show(ctx));
            let texts: Vec<_> = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape {
                    Some(text)
                } else {
                    None
                }
            }).collect();
            let find = |label: &str| {
                texts.iter().copied().rfind(|text| text.galley.job.text == label)
                    .unwrap_or_else(|| panic!("Missing Convert label: {label}"))
            };
            let resolution = find("Output resolution (downscale only)");
            let choice = find("No change");
            let format = find("Output format");
            let selected_format = find("H.264");
            assert!(format.pos.y > resolution.pos.y);
            let processing = find("Processing unit");
            assert!(processing.pos.y > format.pos.y);
            assert!(processing.pos.y < find("Remove sound").pos.y);
            assert!(selected_format.pos.y > format.pos.y);
            assert_eq!(app.conversion.output_format, OutputFormat::H264);
            assert!(choice.pos.y > resolution.pos.y);
            let folder_label = find("No folder selected");
            assert!(texts.iter().any(|text| {
                text.galley.job.text == "Browse" && text.pos.x > folder_label.pos.x
                    && (text.pos.y - folder_label.pos.y).abs() <= 8.0
            }));
            let start = find("Start");
            let batch = find("Batch convert");
            assert!(batch.pos.y < folder_label.pos.y);
            assert!(start.pos.y > folder_label.pos.y);
            assert!(choice.pos.x + choice.galley.rect.max.x <= size[0] - 12.0);

            for label in [
                "Best but big", "Slow but small", "Small file",
                "Worst but small", "Fast but big", "Big file",
            ] {
                assert_eq!(find(label).galley.rows.len(), 1, "Slider label wrapped: {label}");
            }
            let slider_centers = ["Quality", "Speed", "Size"].map(|label| {
                let text = find(label);
                text.pos.x + text.galley.rect.center().x
            });
            if let Some(previous) = previous_slider_centers {
                for index in 0..3 {
                    assert!((slider_centers[index] - previous[index]).abs() <= 1.0,
                        "Resizing must not compress or spread slider frames");
                }
            }
            previous_slider_centers = Some(slider_centers);
            let include = find("Include subfolders");
            let monitor = find("Monitor folder");
            assert!(monitor.pos.y > include.pos.y);
            assert!(start.pos.y > monitor.pos.y);
            assert!((monitor.pos.x - include.pos.x).abs() <= 1.0);
            find("No folder selected");

            assert!(!texts.iter().any(|text| {
                matches!(text.galley.job.text.as_str(), "Files" | "Clear finished")
            }));
            assert!(!texts.iter().any(|text| {
                let label = text.galley.job.text.as_str();
                label == "Only shrink; preserve picture proportions."
                    || label == "Do all in folder except already converted"
                    || label.contains("Will not convert files with -Converted")
            }));
            assert!(app.folder_scan.is_none());
            assert!(app.jobs.is_none());
            let repair_heading = find("Repair");
            assert!(repair_heading.pos.x < resolution.pos.x, "Repair belongs under the sliders, not in options");
            for label in ["Worst but small", "Fast but big", "Big file", "(CRF23)", "(fast)"] {
                let caption = find(label);
                assert!(repair_heading.pos.y > caption.pos.y + caption.galley.size().y);
            }
            let deflicker = find("Deflicker");
            let denoise = find("Denoise");
            let deshake = find("Deshake");
            assert!((deflicker.pos.y - denoise.pos.y).abs() <= 1.0);
            assert!(deshake.pos.y > deflicker.pos.y);
            assert!(denoise.pos.x > deflicker.pos.x);
            assert!((deshake.pos.x - deflicker.pos.x).abs() <= 1.0);
            for text in [repair_heading, deflicker, denoise, deshake] {
                assert!(text.pos.x + text.galley.size().x < resolution.pos.x);
            }
            assert!(!texts.iter().any(|text| {
                matches!(text.galley.job.text.as_str(),
                    "Deblock" | "Reduce brightness fluctuations" |
                    "Soften compression block edges" | "Reduce noise; may soften detail" |
                    "Reduce camera shake; check borders")
            }));
            let mut log_reachable = false;
            for frame in 1..=8 {
                let scrolled = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO, egui::vec2(size[0], size[1]),
                    )),
                    time: Some(f64::from(frame) / 10.0),
                    events: vec![
                        egui::Event::PointerMoved(egui::pos2(size[0] - 40.0, size[1] - 140.0)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -1000.0),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                }, |ctx| app.show(ctx));
                log_reachable = ["Copy log", "Clear log"].into_iter().all(|label| {
                    scrolled.shapes.iter().any(|shape| {
                        matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.galley.job.text == label)
                    })
                });
                if log_reachable { break; }
            }
            assert!(log_reachable, "Log controls must remain reachable by scrolling at minimum size");
        }
    }

    #[test]
    fn format_dropdown_selects_hevc_then_av1_and_updates_cpu_caption_in_the_same_frame() {
        let mut app = ConverterApp::default();
        let ctx = egui::Context::default();
        let render = |app: &mut ConverterApp, events: Vec<egui::Event>| {
            ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(crate::INITIAL_WINDOW_SIZE[0], crate::INITIAL_WINDOW_SIZE[1]),
                )),
                events,
                ..Default::default()
            }, |ctx| app.show(ctx))
        };
        let text_center = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape {
                    if text.galley.job.text == label {
                        return Some(text.pos + text.galley.rect.center().to_vec2());
                    }
                }
                None
            }).unwrap_or_else(|| panic!("Missing dropdown/caption text: {label}"))
        };
        let pointer = |position: egui::Pos2, pressed: bool| {
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position, button: egui::PointerButton::Primary,
                    pressed, modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        render(&mut app, Vec::new());
        let mut output = render(&mut app, Vec::new());
        for (current, target, expected) in [
            ("H.264", "HEVC", OutputFormat::Hevc),
            ("HEVC", "AV1", OutputFormat::Av1),
        ] {
            let position = text_center(&output, current);
            render(&mut app, pointer(position, true));
            render(&mut app, pointer(position, false));
            output = render(&mut app, Vec::new());
            let position = text_center(&output, target);
            render(&mut app, pointer(position, true));
            output = render(&mut app, pointer(position, false));
            assert_eq!(app.conversion.output_format, expected);
            if expected == OutputFormat::Hevc {
                // Close and settle the first popup before locating the next button.
                output = render(&mut app, Vec::new());
            }
        }
        text_center(&output, "(6)");
        assert_eq!(app.conversion.controls.quality_crf(), 32);
        assert_eq!(app.conversion.controls.speed_index(5), 3);
        assert!(app.folder_scan.is_none());
        assert!(app.jobs.is_none());
    }

    #[test]
    fn custom_resolution_renders_dimension_inputs_and_builds_downscale_only_filters() {
        let mut app = ConverterApp::default();
        app.conversion.custom_width = 1600;
        app.conversion.custom_height = 900;
        app.conversion.resolution = OutputResolution::custom(1600, 900);
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(crate::INITIAL_WINDOW_SIZE[0], crate::INITIAL_WINDOW_SIZE[1]),
            )),
            ..Default::default()
        }, |ctx| app.show(ctx));
        let labels: Vec<_> = output.shapes.iter().filter_map(|clipped| {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                Some(text.galley.job.text.as_str())
            } else { None }
        }).collect();
        assert!(labels.contains(&"Custom"));
        assert!(labels.contains(&"W"));
        assert!(labels.contains(&"H"));
        assert!(labels.contains(&"1600"));
        assert!(labels.contains(&"900"));
        let cpu = crate::conversion::resolution_filter(app.conversion.resolution);
        assert!(cpu.contains("scale=w='min(iw,1600)':h='min(ih,900)':force_original_aspect_ratio=decrease:flags=lanczos"));
        let cuda = crate::conversion::cuda_resolution_filter(app.conversion.resolution);
        assert!(cuda.contains("scale_cuda=w='min(iw,1600)':h='min(ih,900)':force_original_aspect_ratio=decrease:interp_algo=lanczos"));
    }

    #[test]
    fn settings_page_renders_all_sections_and_filters_output_format_selector() {
        let mut app = ConverterApp::default();
        app.ffmpeg_encoders.set_test_encoders(crate::ffmpeg_encoders::parse_video_encoders(
            " V....D libaom-av2 libaom AV2 experimental encoder\n V....D libsvtav1 SVT-AV1 encoder\n",
        ));
        app.draft_codec = PresetCodec::Custom("libaom-av2".to_owned());
        app.draft_color = ColorSettings::default();
        app.settings_open = true;
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(crate::INITIAL_WINDOW_SIZE[0], crate::INITIAL_WINDOW_SIZE[1]),
            )),
            ..Default::default()
        }, |ctx| app.show(ctx));
        let labels: Vec<_> = output.shapes.iter().filter_map(|clipped| {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                Some(text.galley.job.text.as_str())
            } else { None }
        }).collect();
        assert!(labels.contains(&concat!("Converter v", env!("CARGO_PKG_VERSION"))));
        assert!(labels.contains(&"Settings"));
        assert!(labels.contains(&"Back to Converter"));
        assert!(labels.contains(&"Create output preset"));
        assert!(labels.contains(&"AV2-SDR-8BIT-4:2:0"));
        assert!(labels.contains(&"+ Add preset"));
        assert!(labels.contains(&"Output formats shown on front page"));
        assert!(labels.contains(&"Hardware & FFmpeg Diagnostics"));
        // Front-page controls should not be duplicated inside Settings.
        assert!(!labels.contains(&"Custom resolution"));
        assert!(!labels.contains(&"Remove sound from output videos"));
        assert!(!labels.contains(&"Include subfolders during batch convert"));

        // Creating & applying an AV2 HDR10 4:4:4 preset builds exact FFmpeg arguments.
        let preset = OutputPreset::from_parts(
            PresetCodec::Custom("libaom-av2".to_owned()),
            ColorSettings {
                chroma: ChromaSubsampling::Yuv444,
                bit_depth: BitDepth::Bit10,
                hdr: HdrMode::Hdr10,
            },
        );
        assert_eq!(preset.name, "AV2-HDR10-10BIT-4:4:4");
        assert!(app.visible_formats.add_preset(preset.clone()));
        app.active_preset = Some(preset.name.clone());
        preset.apply_to(&mut app.conversion);

        // Verify the added preset row and its Active/Remove buttons stay inside the viewport.
        let list_output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(crate::INITIAL_WINDOW_SIZE[0], crate::INITIAL_WINDOW_SIZE[1]),
            )),
            ..Default::default()
        }, |ctx| app.show(ctx));
        let mut saw_active = false;
        let mut saw_remove = false;
        for clipped in &list_output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                let right = text.pos.x + text.galley.rect.right();
                if text.galley.job.text == "Active" {
                    assert!(right <= crate::INITIAL_WINDOW_SIZE[0], "Active button clipped: {right}");
                    saw_active = true;
                }
                if text.galley.job.text == "Remove" {
                    assert!(right <= crate::INITIAL_WINDOW_SIZE[0], "Remove button clipped: {right}");
                    saw_remove = true;
                }
            }
        }
        assert!(saw_active && saw_remove, "Preset row action buttons must render visibly");

        let directory = std::env::temp_dir().canonicalize().unwrap();
        let plan = crate::conversion::ConversionPlan {
            input: directory.join("clip.mov"),
            output: directory.join("clip-Converted.mp4"),
            settings: app.conversion.clone(),
        };
        let temp = directory.join(".converter-hdr-test.partial.mp4");
        let args = crate::encoding::conversion_arguments(&plan, &temp, Some(GpuBrand::Nvidia)).unwrap();
        assert!(args.windows(2).any(|p| p == ["-c:v", "libaom-av2"]));
        assert!(args.windows(2).any(|p| p == ["-pix_fmt", "yuv444p10le"]));
        assert!(args.windows(2).any(|p| p == ["-color_primaries", "bt2020"]));
        assert!(args.windows(2).any(|p| p == ["-color_trc", "smpte2084"]));
        assert!(args.windows(2).any(|p| p == ["-colorspace", "bt2020nc"]));

        // Switching back to built-in H.264 clears active_preset and resets color to SDR 8-bit 4:2:0.
        app.active_preset = None;
        app.conversion.custom_encoder = None;
        app.conversion.color = ColorSettings::default();
        assert!(app.visible_formats.set_enabled(OutputFormat::H264, false));
        app.settings_open = false;
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(crate::INITIAL_WINDOW_SIZE[0], crate::INITIAL_WINDOW_SIZE[1]),
            )),
            ..Default::default()
        }, |ctx| app.show(ctx));
        assert_eq!(app.conversion.output_format, OutputFormat::Hevc);
    }

    #[test]
    fn resizing_across_widths_and_heights_never_causes_controls_to_jump() {
        let mut app = ConverterApp::default();
        let ctx = egui::Context::default();
        let sizes = [
            [600.0, 640.0],
            [615.0, 645.0],
            [630.0, 665.0],
            [680.0, 720.0],
            [820.0, 840.0],
            [900.0, 900.0],
            [640.0, 650.0],
            [600.0, 640.0],
        ];
        let tracked_all = [
            "Output settings",
            "Output resolution (downscale only)",
            "No change",
            "Output format",
            "H.264",
            "Processing unit",
            "Remove sound",
            "Batch convert",
            "Start",
            "Quality",
            "Speed",
            "Size",
            "Repair",
            "Idle",
            "Copy log",
            "Clear log",
        ];
        let mut baseline_pos: Option<Vec<(&str, egui::Pos2)>> = None;

        for size in sizes {
            // Two frames per resize step so any 1-frame layout oscillation is caught.
            let mut prev_positions: Option<Vec<egui::Pos2>> = None;
            for pass in 0..2 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(size[0], size[1]),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.show(ctx),
                );
                let find_pos = |label: &str| {
                    output
                        .shapes
                        .iter()
                        .rev()
                        .find_map(|clipped| {
                            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                                if text.galley.job.text == label {
                                    return Some(text.pos);
                                }
                            }
                            None
                        })
                        .unwrap_or_else(|| panic!("Missing {label} at {size:?} pass {pass}"))
                };
                let current_positions: Vec<_> = tracked_all.iter().map(|l| find_pos(l)).collect();
                if let Some(before) = &prev_positions {
                    for (idx, label) in tracked_all.iter().enumerate() {
                        assert!(
                            (current_positions[idx].x - before[idx].x).abs() <= 0.5
                                && (current_positions[idx].y - before[idx].y).abs() <= 0.5,
                            "Layout bounced between passes at {size:?} for {label}: {:?} -> {:?}",
                            before[idx],
                            current_positions[idx],
                        );
                    }
                }
                prev_positions = Some(current_positions.clone());

                if pass == 1 {
                    let positions: Vec<_> = tracked_all
                        .iter()
                        .copied()
                        .zip(current_positions.into_iter())
                        .collect();
                    if let Some(ref base) = baseline_pos {
                        for ((label, pos), (_, bpos)) in positions.iter().zip(base.iter()) {
                            assert!(
                                (pos.x - bpos.x).abs() <= 1.0 && (pos.y - bpos.y).abs() <= 1.0,
                                "Control moved on resize to {size:?} for {label}: {bpos:?} -> {pos:?}"
                            );
                        }
                    } else {
                        baseline_pos = Some(positions);
                    }
                }
            }
        }
    }

    #[test]
    fn converter_renders_at_initial_and_minimum_size() {
        render_converter(crate::INITIAL_WINDOW_SIZE);
        render_converter(crate::MINIMUM_WINDOW_SIZE);
    }

    #[test]
    fn unverified_ffmpeg_cannot_start_dropped_files() {
        let mut app = ConverterApp::default();
        app.handle_dropped_paths(vec![Some(PathBuf::from("unverified.mov"))]);
        assert!(app.jobs.is_none());
        assert!(app.conversion_error.as_ref().unwrap().contains("Validate FFmpeg"));
    }

    #[test]
    fn empty_drops_do_not_start_work() {
        let mut app = ConverterApp::default();
        app.handle_dropped_paths(Vec::new());
        assert!(app.jobs.is_none());
        assert!(app.conversion_error.is_none());
    }

    #[test]
    fn pathless_drops_are_rejected_without_starting_partial_work() {
        let mut app = ConverterApp::default();
        app.handle_dropped_paths(vec![Some(PathBuf::from("local.mov")), None]);
        assert!(app.jobs.is_none());
        assert!(app.conversion_error.as_ref().unwrap().contains("without a local path"));
    }

    #[test]
    fn oversized_drop_batches_are_rejected_before_worker_creation() {
        let mut app = ConverterApp::default();
        app.handle_dropped_paths(vec![Some(PathBuf::from("input.mov")); MAX_RETAINED_JOBS + 1]);
        assert!(app.jobs.is_none());
        assert!(app.conversion_error.as_ref().unwrap().contains("at most"));
    }

    #[test]
    fn all_job_status_rows_render_in_a_compact_headless_window() {
        let phases = [
            JobPhase::Queued, JobPhase::Running, JobPhase::Completed,
            JobPhase::Skipped, JobPhase::Failed, JobPhase::Cancelled,
        ];
        let jobs: Vec<JobView> = phases.into_iter().cycle().take(30).enumerate().map(|(index, phase)| JobView {
            id: index as u64,
            input: PathBuf::from(format!("sample {index}.mov")),
            output: None,
            phase,
            detail: phase.label().to_owned(),
            progress: Default::default(),
            duration: None,
            diagnostics: String::new(),
            backend: None,
            fallback_reason: None,
        }).collect();
        let ctx = egui::Context::default();
        crate::ui_style::apply_text_size_floor(&ctx);
        let mut expected_right = 0.0_f32;
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(crate::MINIMUM_WINDOW_SIZE[0], crate::MINIMUM_WINDOW_SIZE[1]),
                )),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().scroll.floating = false;
                    expected_right = ui.available_rect_before_wrap().right();
                    ConverterApp::show_job_rows(ui, &jobs, ui.available_height() - 8.0);
                });
            }));
        }
        let output = output.expect("Log rendering");
        assert!(!output.shapes.is_empty());
        let row_clip_right = output.shapes.iter().filter_map(|clipped| {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                if text.galley.job.text.contains("sample ") {
                    return Some(clipped.clip_rect.right());
                }
            }
            None
        }).max_by(f32::total_cmp).expect("Visible log rows");
        assert!(row_clip_right >= expected_right - 32.0 && row_clip_right <= expected_right,
            "Log viewport must extend to the right-side scrollbar: rows={row_clip_right}, edge={expected_right}");
    }
    #[test]
    fn selecting_a_folder_does_not_start_processing() {
        let mut app = ConverterApp::default();
        app.conversion.folder = Some(PathBuf::from("selected folder"));
        app.poll_folder();
        assert!(app.folder_scan.is_none());
        assert!(app.jobs.is_none());
    }

    #[test]
    fn folder_start_requires_a_selection_and_verified_ffmpeg() {
        let mut app = ConverterApp::default();
        app.start_folder();
        assert!(app.conversion_error.as_ref().unwrap().contains("Choose a folder"));
        app.conversion.folder = Some(PathBuf::from("selected folder"));
        app.start_folder();
        assert!(app.conversion_error.as_ref().unwrap().contains("Validate FFmpeg"));
        assert!(app.folder_scan.is_none());
        assert!(app.jobs.is_none());
    }

    #[test]
    fn folder_admission_waits_for_capacity_and_keeps_start_time_snapshots() {
        use std::fs;
        use std::sync::{Arc, Mutex};
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::thread;
        use std::time::{Duration, Instant};

        static NEXT: AtomicU64 = AtomicU64::new(0);
        struct Directory(PathBuf);
        impl Drop for Directory {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }
        struct Release(Arc<AtomicBool>);
        impl Drop for Release {
            fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
        }

        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "converter-folder-admission-{}-{sequence}", std::process::id(),
        ));
        fs::create_dir_all(root.join("selected")).unwrap();
        fs::create_dir_all(root.join("blockers")).unwrap();
        let directory = Directory(root.canonicalize().unwrap());
        let selected_root = directory.0.join("selected");
        let mut blockers = Vec::new();
        for index in 0..MAX_RETAINED_JOBS {
            let input = directory.0.join("blockers").join(format!("{index}.mov"));
            fs::write(&input, b"input fixture").unwrap();
            blockers.push(input);
        }
        for index in 0..40 {
            fs::write(selected_root.join(format!("{index}.mov")), b"input fixture").unwrap();
        }

        let released = Arc::new(AtomicBool::new(false));
        let gate = Arc::clone(&released);
        let observed = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&observed);
        let expected_root = selected_root.clone();
        let path = std::env::current_exe().unwrap();
        let version = "controlled admission fixture".to_owned();
        let selected = VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode };
        let expected_executable = selected.path.clone();
        let queue = ConversionQueue::test_with_factory(move |ffmpeg, plan, _| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !gate.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            if plan.input.starts_with(&expected_root) {
                assert!(plan.settings.no_sound);
                assert_eq!(plan.settings.resolution, OutputResolution::P720);
                assert_eq!(ffmpeg.path, expected_executable);
                captured.lock().unwrap().push(plan.input.clone());
            }
            Err("controlled admission fixture; no encoder started".to_owned())
        }).unwrap();
        queue.enqueue(blockers, &ConversionSettings::default(), &selected).unwrap();
        let mut app = ConverterApp { jobs: Some(queue), ..Default::default() };
        // This guard releases the blocked fixture before app cleanup on assertion failure.
        let release = Release(released);
        app.conversion.no_sound = true;
        app.conversion.resolution = OutputResolution::P720;
        app.start_folder_verified(selected_root, selected);
        app.conversion.no_sound = false;
        app.conversion.resolution = OutputResolution::NoChange;
        app.conversion.include_subfolders = true;
        app.conversion.folder = Some(PathBuf::from("changed after Start"));
        for _ in 0..10 {
            app.poll_folder();
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.jobs.as_ref().unwrap().remaining_capacity(), 0);
        assert_eq!(app.folder_scan.as_ref().unwrap().submitted, 0);
        assert!(app.folder_scan.as_ref().unwrap().pending.is_empty());
        release.0.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.poll_folder();
            if app.folder_scan.is_none() && !app.jobs.as_ref().unwrap().is_busy() {
                break;
            }
            assert!(Instant::now() < deadline, "Folder admission did not finish: {}", app.folder_status);
            thread::sleep(Duration::from_millis(5));
        }
        let observed = observed.lock().unwrap();
        assert_eq!(observed.len(), 40);
        let unique: std::collections::HashSet<_> = observed.iter().collect();
        assert_eq!(unique.len(), 40);
        assert!(app.folder_status.contains("40 queued"), "{}", app.folder_status);
        assert!(app.conversion_error.is_none());
        drop(observed);
        app.jobs.as_mut().unwrap().shutdown();
    }

    #[test]
    fn shared_cancel_stops_an_active_folder_scan() {
        let mut app = ConverterApp::default();
        let path = std::env::current_exe().unwrap();
        let version = "controlled cancellation fixture".to_owned();
        let selected = VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode };
        app.start_folder_verified(
            std::env::temp_dir().join("converter-missing-folder-cancel-fixture"),
            selected,
        );
        assert!(app.folder_scan.is_some());
        app.cancel_conversion();
        assert!(app.folder_scan.is_none());
        assert!(app.folder_status.contains("cancelled"));
        assert!(!app.jobs.as_ref().unwrap().is_busy());
    }

    #[test]
    fn converter_persists_custom_presets_and_visible_formats_across_restarts() {
        let dir = std::env::temp_dir().join(format!(
            "converter-app-persist-{}",
            std::process::id(),
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(crate::settings_store::SETTINGS_FILENAME);

        let mut app = ConverterApp::with_settings_path(path.clone());
        let preset = OutputPreset::from_parts(
            PresetCodec::Custom("libaom-av2".to_owned()),
            ColorSettings {
                chroma: ChromaSubsampling::Yuv420,
                bit_depth: BitDepth::Bit8,
                hdr: HdrMode::Sdr,
            },
        );
        assert_eq!(preset.name, "AV2-SDR-8BIT-4:2:0");
        assert!(app.visible_formats.add_preset(preset.clone()));
        assert!(app.visible_formats.set_enabled(OutputFormat::H264, false));
        app.active_preset = Some(preset.name.clone());
        preset.apply_to(&mut app.conversion);
        app.save_persisted_settings();
        assert_eq!(app.settings_notice, None);
        assert!(path.exists());

        let reloaded = ConverterApp::with_settings_path(path.clone());
        assert_eq!(reloaded.settings_notice, None);
        assert!(!reloaded.visible_formats.is_enabled(OutputFormat::H264));
        assert!(reloaded.visible_formats.is_enabled(OutputFormat::Hevc));
        assert_eq!(reloaded.visible_formats.presets(), &[preset]);
        assert_eq!(reloaded.active_preset.as_deref(), Some("AV2-SDR-8BIT-4:2:0"));
        assert_eq!(reloaded.conversion.custom_encoder.as_deref(), Some("libaom-av2"));

        let _ = std::fs::remove_dir_all(&dir);
    }

}