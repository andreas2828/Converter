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
    ConversionSettings, OutputFormat, OutputResolution,
};

#[derive(Default)]
pub struct ConverterApp {

    conversion: ConversionSettings,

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
        let mut app = Self::default();
        app.ffmpeg.discover();
        app
    }

    fn show(&mut self, ctx: &egui::Context) {
        crate::ui_style::apply_text_size_floor(ctx);
        self.ffmpeg.poll();
        if self.ffmpeg.take_downloaded() {
            // File replacement invalidates proof even if path/version text is unchanged.
            self.gpu = GpuService::default();

        }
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
        self.conversion.use_gpu = self.backend_selection.selected(&available).brand().is_some();
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.refresh_controls_backend();
        }

        self.poll_folder();
        self.poll_watch();
        let dropped = ctx.input(|input| {
            input.raw.dropped_files.iter().map(|file| file.path.clone()).collect()
        });
        self.handle_dropped_paths(dropped);
        egui::TopBottomPanel::top("navigation").show(ctx, |ui| {
            ui.add_space(4.0);
            self.show_conversion_header(ui);
            ui.add_space(4.0);
            ui.separator();

            self.show_ffmpeg(ui);
            ui.add_space(4.0);
        });

        if self.ffmpeg.is_busy() || self.jobs.as_ref().is_some_and(ConversionQueue::is_busy)
            || self.folder_picker.is_busy() || self.folder_scan.is_some() || self.gpu.is_busy()
            || self.watch.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        egui::TopBottomPanel::bottom("application_status").show(ctx, |ui| {
            ui.small(if self.jobs.as_ref().is_some_and(ConversionQueue::is_busy) {
                "Conversion active; see the active file for its actual backend."
            } else {
                "Local video conversion; media work requires a validated FFmpeg."
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().scroll.floating = false;
            let viewport_height = ui.available_height();
            egui::ScrollArea::vertical()
                .id_salt("main_scroll")
                .show(ui, |ui| self.show_convert(ui, viewport_height));
        });

        self.show_watch_confirmation(ctx);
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
        self.backend_selection.candidates(&self.gpu.backends_for_format(
            ffmpeg, self.conversion.output_format,
        ))
    }

    fn conversion_profile_ready(&self, ffmpeg: &VerifiedFfmpeg) -> bool {
        self.backend_selection.cpu_pinned()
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
        ui.vertical_centered(|ui| {
            let mut font = egui::TextStyle::Heading.resolve(ui.style());
            font.size = (font.size - 1.0).max(egui::TextStyle::Body.resolve(ui.style()).size);
            ui.add(egui::Label::new(
                egui::RichText::new("Drop files anywhere to convert").font(font)
                    .color(egui::Color32::from_rgb(255, 140, 0)),
            ).wrap()).on_hover_text("Drop files anywhere in the program window to convert");
        });
    }

    fn show_queue(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let jobs = self.jobs.as_ref().map(ConversionQueue::snapshot).unwrap_or_default();
        if let Some(job) = jobs.iter().find(|job| job.phase == JobPhase::Running) {
            let work = self.jobs.as_ref().and_then(ConversionQueue::work_progress);
            job_progress_ui::show(ui, job, work.as_ref());
        } else {
            let waiting = jobs.iter().filter(|job| job.phase == JobPhase::Queued).count();
            let text = if waiting == 0 { "Idle".to_owned() } else { format!("{waiting} files waiting") };
            ui.add(egui::ProgressBar::new(0.0).text(text));
        }
        let busy = self.watch.is_some() || self.watch_confirmation.is_some()
            || self.folder_scan.is_some() || jobs.iter().any(|job| !job.phase.is_terminal());
        let worker_error = self.jobs.as_ref().and_then(ConversionQueue::worker_error);
        ui.horizontal(|ui| {
            if ui.add_enabled(busy, egui::Button::new("Cancel")).clicked() {
                self.cancel_conversion();
            }
            ui.small(format!(
                "{} completed; {} skipped; {} failed; {} cancelled",
                jobs.iter().filter(|job| job.phase == JobPhase::Completed).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Skipped).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Failed).count(),
                jobs.iter().filter(|job| job.phase == JobPhase::Cancelled).count(),
            ));
        });
        if let Some(error) = &self.conversion_error {
            ui.colored_label(egui::Color32::RED, error);
        }
        if let Some(error) = &worker_error {
            ui.colored_label(egui::Color32::RED, error);
        }
        ui.separator();
        if conversion_log::show_buttons(
            ui, &jobs, self.conversion_error.as_deref(), worker_error.as_deref(),
        ) {
            if let Some(queue) = &self.jobs {
                queue.clear_finished();
            }
            ui.ctx().request_repaint();
        }
        // Content-relative measurements cancel the outer scroll offset. Never use
        // the unbounded scrolling UI's available height or its shifted screen y.
        let used_height = ui.next_widget_position().y - content_top;
        let log_height = (viewport_height - used_height - 8.0).max(80.0);
        Self::show_job_rows(ui, &jobs, log_height);
        ui.add_space(8.0);
    }

    fn show_job_rows(ui: &mut egui::Ui, jobs: &[JobView], max_height: f32) -> egui::Rect {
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

    fn show_ffmpeg(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("FFmpeg");
            if self.ffmpeg.is_busy() {
                ui.label(if self.ffmpeg.is_downloading() { "DOWNLOADING" } else { "CHECKING" });
                ui.spinner();
            } else if self.ffmpeg.verified().is_some() {
                ui.colored_label(egui::Color32::GREEN, "FOUND");
            } else {
                ui.colored_label(egui::Color32::RED, "NOT FOUND");
            }

            let busy = self.ffmpeg.is_busy();
            if ui
                .add_enabled(!busy, egui::Button::new("Browse"))

                .clicked()
            {
                self.ffmpeg.browse();
            }
            let can_download = !busy && cfg!(all(windows, target_arch = "x86_64"))
                && self.folder_scan.is_none() && self.watch.is_none()
                && self.watch_confirmation.is_none()
                && !self.jobs.as_ref().is_some_and(ConversionQueue::is_busy)
                && !self.gpu.is_busy();
            if ui.add_enabled(can_download, egui::Button::new("Download"))
                .on_hover_text("Download the latest Windows x86_64 GPL FFmpeg from FFmpeg-Builds. Validate before and after installation beside Converter. Retry temporary sharing conflicts briefly, then remove this install's temporary files after successful recheck. Retain recovery files on installation or rollback failure. Available when media work and discovery are idle.")
                .clicked()
            {
                self.ffmpeg.download();
            }
            if ui.add_enabled(!busy, egui::Button::new("Recheck")).clicked() {
                self.ffmpeg.discover();
                self.gpu.recheck();
            }
        });


        if let Some(status) = self.ffmpeg.download_status().filter(|_| self.ffmpeg.is_downloading()) {
            ui.add(egui::Label::new(status).wrap());
        }
        if let Some(error) = self.ffmpeg.error() {
            ui.add(
                egui::Label::new(egui::RichText::new(error).color(egui::Color32::RED))
                    .wrap(),
            );
        }
        if self.ffmpeg.verified().is_some() {
            ui.collapsing("Conversion GPU diagnostics", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("conversion_gpu_diagnostics")
                    .max_height(160.0)
                    .show(ui, |ui| {
                        if self.gpu.is_busy() {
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
                    });
            });
        }
    }

    fn refresh_controls_backend(&mut self) {
        if self.backend_selection.cpu_pinned()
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

    fn show_convert(&mut self, ui: &mut egui::Ui, viewport_height: f32) {
        let content_top = ui.next_widget_position().y;
        // A late startup probe must not replace a held slider's preset scale.
        if !ui.input(|input| input.pointer.primary_down()) {
            self.refresh_controls_backend();
        }

        ui.add_space(8.0);
        ui.scope(|parent_ui| {
            let ui = &mut *parent_ui;
            // Reserve unwrapped slider widths; render settings first so captions
            // reflect accepted codec/backend settings in the same frame.
            let font = ui.style().override_font_id.clone()
                .unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()));
            let presets = crate::conversion_profiles::speed_presets_for(
                self.conversion.output_format, self.controls_backend,
            );
            let widest = [
                "Quality", "Speed", "Size", "Best but big", "Slow but small",
                "Small file", "Worst but small", "Fast but big", "Big file",
                "Relative file size", "CRF40", "QP40",
            ].into_iter().chain(presets.iter().copied()).map(|text| {
                ui.painter().layout(
                    text.to_owned(), font.clone(), ui.visuals().text_color(), f32::INFINITY,
                ).size().x.ceil() + 4.0
            }).fold(24.0_f32, f32::max);
            let gap = ui.spacing().item_spacing.x;
            let left_width = 3.0 * (widest + 18.0) + 2.0 * gap + 1.0;
            let bounds = ui.available_rect_before_wrap();
            let right_left = bounds.left() + left_width + gap;
            let right_width = (bounds.right() - right_left - 12.0).clamp(1.0, 240.0);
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
            let resolution_right = ui.horizontal(|ui| {
                ui.spacing_mut().icon_width = 12.0;
                ui.spacing_mut().icon_spacing = 2.0;
                let font = ui.style().override_font_id.clone()
                    .unwrap_or_else(|| egui::TextStyle::Button.resolve(ui.style()));
                let selected = self.conversion.resolution.label();
                let text_width = ui.painter().layout(
                    selected.to_owned(), font.clone(), ui.visuals().text_color(), f32::INFINITY,
                ).size().x;
                let combo_width = text_width + ui.spacing().icon_width
                    + ui.spacing().icon_spacing + 2.0 * ui.spacing().button_padding.x;
                let label_width = (ui.available_width() - combo_width
                    - ui.spacing().item_spacing.x).max(1.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(label_width, ui.spacing().interact_size.y),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(egui::Label::new("Output resolution (downscale only)").wrap());
                    },
                );
                egui::ComboBox::from_id_salt("conversion_resolution")
                    .width(combo_width)
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selected_text(egui::RichText::new(selected).font(font))
                    .show_ui(ui, |ui| {
                        for choice in OutputResolution::ALL {
                            ui.selectable_value(
                                &mut self.conversion.resolution,
                                choice,
                                choice.label(),
                            );
                        }
                    })
            }).inner.response.rect.right();
            let previous_format = self.conversion.output_format;
            ui.horizontal(|ui| {
                ui.label("Output format");
                ui.spacing_mut().icon_width = 12.0;
                ui.spacing_mut().icon_spacing = 2.0;
                let font = ui.style().override_font_id.clone()
                    .unwrap_or_else(|| egui::TextStyle::Button.resolve(ui.style()));
                let selected = self.conversion.output_format.label();
                let text_width = ui.painter().layout(
                    selected.to_owned(), font.clone(), ui.visuals().text_color(), f32::INFINITY,
                ).size().x;
                let combo_width = text_width + ui.spacing().icon_width
                    + ui.spacing().icon_spacing + 2.0 * ui.spacing().button_padding.x;
                egui::ComboBox::from_id_salt("conversion_output_format")
                    .width(combo_width)
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selected_text(egui::RichText::new(selected).font(font))
                    .show_ui(ui, |ui| {
                        for format in OutputFormat::ALL {
                            ui.selectable_value(
                                &mut self.conversion.output_format, format, format.label(),
                            );
                        }
                    });
            });
            if self.conversion.output_format != previous_format {
                self.gpu.select_format(
                    self.ffmpeg.verified().cloned(), self.conversion.output_format,
                );
                ui.ctx().request_repaint();
            }
            self.show_processing_unit(ui);
            ui.checkbox(&mut self.conversion.no_sound, "Remove sound");

            ui.add_space(8.0);
            let batch_width = resolution_right - ui.next_widget_position().x;
            egui::Frame::group(ui.style()).inner_margin(8.0).show(ui, |ui| {
                ui.set_width((batch_width - 18.0).max(1.0));
                ui.with_layout(
                    egui::Layout::top_down(egui::Align::Center).with_cross_justify(false),
                    |ui| { ui.label("Batch convert"); },
                );
                ui.horizontal(|ui| {

                    ui.label("Pick folder");
                    if ui.add_enabled(
                        !self.folder_picker.is_busy(), egui::Button::new("Browse"),
                    ).clicked() {
                        if let Err(error) = self.folder_picker.browse() {
                            self.conversion_error = Some(error);
                        }
                    }
                });
                ui.add(egui::Label::new(
                    self.conversion.folder.as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| "No folder selected".to_owned()),
                ).wrap());
                if ui.checkbox(&mut self.conversion.include_subfolders, "Include subfolders").changed() {
                    self.stop_watch("Watchfolder stopped because its subfolder scope changed.");
                }
                self.show_watch_checkbox(ui);
                let can_start = self.watch.is_none() && self.watch_confirmation.is_none()
                    && self.folder_scan.is_none() && !self.folder_picker.is_busy()
                    && self.conversion.folder.is_some()
                    && self.ffmpeg.verified().is_some_and(|ffmpeg| self.conversion_profile_ready(ffmpeg));
                let start_clicked = ui.with_layout(
                    egui::Layout::top_down(egui::Align::Center).with_cross_justify(false),
                    |ui| {
                        let font = ui.style().override_font_id.clone()
                            .unwrap_or_else(|| egui::TextStyle::Button.resolve(ui.style()));
                        let galley = ui.painter().layout(
                            "START".to_owned(), font.clone(), egui::Color32::WHITE, f32::INFINITY,
                        );
                        let response = ui.add_enabled(can_start, egui::Button::new(
                            egui::RichText::new("START").font(font).color(egui::Color32::TRANSPARENT),
                        ));
                        let fill = if can_start && response.is_pointer_button_down_on() {
                            egui::Color32::from_rgb(180, 30, 30)
                        } else if can_start && (response.hovered() || response.has_focus()) {
                            egui::Color32::from_rgb(235, 65, 65)
                        } else {
                            egui::Color32::from_rgb(210, 45, 45)
                        };
                        // Paint outside the button's disabled scope so its requested
                        // white text and red fill stay bright without enabling clicks.
                        ui.painter().rect_filled(response.rect, 4.0, fill);
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                response.rect, 4.0,
                                egui::Stroke::new(1.0, egui::Color32::WHITE),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.painter().galley(
                            response.rect.center() - galley.size() / 2.0,
                            galley, egui::Color32::WHITE,
                        );
                        response.clicked()
                    },
                ).inner;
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


        ui.add_space(12.0);
        ui.separator();
        self.show_queue(ui, viewport_height, content_top);
    }


}

#[cfg(test)]
#[path = "slider_scenario_tests.rs"]
mod slider_scenario_tests;

#[cfg(test)]
#[path = "log_viewport_tests.rs"]
mod log_viewport_tests;

impl eframe::App for ConverterApp {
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
                egui::Color32::from_rgb(255, 140, 0));
            let row_bottom = headline.pos.y + headline.galley.rect.bottom();
            let ffmpeg = texts.iter().find(|text| text.galley.job.text == "FFmpeg").unwrap();
            assert!(output.shapes.iter().any(|clipped| {
                if let egui::epaint::Shape::LineSegment { points, .. } = &clipped.shape {
                    (points[0].y - points[1].y).abs() < 0.1
                        && points[0].y > row_bottom && points[0].y < ffmpeg.pos.y
                } else { false }
            }));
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
            assert!(selected_format.pos.x > format.pos.x);
            assert_eq!(app.conversion.output_format, OutputFormat::H264);
            assert!(choice.pos.x > resolution.pos.x);
            let pick = find("Pick folder");
            assert!(texts.iter().any(|text| {
                text.galley.job.text == "Browse" && text.pos.x > pick.pos.x
                    && (text.pos.y - pick.pos.y).abs() <= 2.0
            }));
            let start = find("START");
            let batch = find("Batch convert");
            assert!(batch.pos.y < pick.pos.y);
            assert!(start.pos.y > pick.pos.y);
            assert_eq!(start.galley.job.sections[0].format.color, egui::Color32::WHITE);
            let start_center = start.pos + start.galley.rect.center().to_vec2();
            let batch_center = batch.pos.x + batch.galley.rect.center().x;
            assert!((start_center.x - batch_center).abs() <= 2.0);
            let start_background = output.shapes.iter().find_map(|clipped| {
                if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
                    if rect.fill == egui::Color32::from_rgb(210, 45, 45)
                        && rect.rect.contains(start_center)
                    {
                        return Some(rect.rect);
                    }
                }
                None
            }).expect("START must retain its bright red background while unavailable");
            assert!(start_background.width() <= start.galley.size().x + 24.0);
            assert!((start_background.center().x - batch_center).abs() <= 2.0);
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
            let choice_center = choice.pos + choice.galley.rect.center().to_vec2();
            let resolution_button = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
                    if rect.rect.contains(choice_center) {
                        return Some(rect.rect);
                    }
                }
                None
            }).min_by(|a, b| a.width().total_cmp(&b.width()))
                .expect("Resolution dropdown background");
            let batch_frame = output.shapes.iter().filter_map(|clipped| {
                if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
                    if rect.rect.contains(start_center)
                        && rect.rect.contains(batch.pos + batch.galley.rect.center().to_vec2())
                    {
                        return Some(rect.rect);
                    }
                }
                None
            }).min_by(|a, b| a.width().total_cmp(&b.width()))
                .expect("Batch controls frame");
            assert!((batch_frame.right() - resolution_button.right()).abs() <= 2.0,
                "Batch right={}, resolution right={}, window width={}",
                batch_frame.right(), resolution_button.right(), size[0]);
            assert!((resolution.pos.x - batch_frame.left()).abs() <= 3.0);
            let include = find("Include subfolders");
            let monitor = find("Monitor folder");
            assert!(monitor.pos.y > include.pos.y);
            assert!(start.pos.y > monitor.pos.y);
            assert!((monitor.pos.x - include.pos.x).abs() <= 1.0);
            assert!((pick.pos.x - (batch_frame.left() + 9.0)).abs() <= 3.0);
            let watch_center_y = monitor.pos.y + monitor.galley.rect.center().y;
            let watch_box = output.shapes.iter().find_map(|clipped| {
                if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
                    if rect.rect.width() <= 20.0 && rect.rect.height() <= 20.0
                        && (rect.rect.left() - (batch_frame.left() + 9.0)).abs() <= 3.0
                        && (rect.rect.center().y - watch_center_y).abs() <= 3.0
                    {
                        return Some(rect.rect);
                    }
                }
                None
            }).expect("Monitor folder must retain its checkbox below Include subfolders");
            assert!(monitor.pos.x > watch_box.right());
            find("No folder selected");

            assert!(!texts.iter().any(|text| {
                matches!(text.galley.job.text.as_str(), "Files" | "Clear finished")
            }));
            assert!(!texts.iter().any(|text| {
                let label = text.galley.job.text.as_str();
                label == "Only shrink; preserve picture proportions."
                    || label == "Do all in folder except already converted"
                    || label.contains("Will not convert files with -Converted")
                    || label == "Start"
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

}