use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;

use eframe::egui;

use super::ConverterApp;
use crate::jobs::ConversionQueue;
use crate::watch_folder::WatchFolder;

const EXPLANATION: &str = "This folder, and subfolder if that option is checked, will now be monitored, as soon as a new videofile is seen, it well be converted with current options";

impl ConverterApp {
    fn can_start_watch(&self) -> bool {
        self.watch.is_none() && self.folder_scan.is_none()
            && !self.folder_picker.is_busy() && !self.ffmpeg.is_busy()
            && self.conversion.folder.is_some()
            && self.ffmpeg.verified().is_some_and(|ffmpeg| self.conversion_profile_ready(ffmpeg))
    }

    pub(super) fn stop_watch(&mut self, message: &str) {
        let had_watch = self.watch.take().is_some() || self.watch_confirmation.is_some();
        self.watch_confirmation = None;
        if had_watch { self.folder_status = message.to_owned(); }
    }

    pub(super) fn show_watch_checkbox(&mut self, ui: &mut egui::Ui) {
        let mut checked = self.watch.is_some() || self.watch_confirmation.is_some();
        let enabled = checked || self.can_start_watch();
        if ui.add_enabled(enabled, egui::Checkbox::new(&mut checked, "Monitor folder"))
            .on_hover_text("Watch this folder for new videos").changed()
        {
            if checked {
                self.watch_confirmation = self.conversion.folder.clone()
                    .map(|root| (root, self.conversion.include_subfolders));
            } else {
                self.stop_watch("Watchfolder stopped; already queued conversions continue.");
            }
        }
    }

    fn confirm_watch(&mut self) {
        let Some((root, recursive)) = self.watch_confirmation.take() else { return };
        if !self.can_start_watch() || self.conversion.folder.as_ref() != Some(&root)
            || self.conversion.include_subfolders != recursive
        {
            self.conversion_error = Some("Watchfolder was not started because its selection or readiness changed.".to_owned());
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
        match WatchFolder::start(root, recursive) {
            Ok(watch) => {
                self.watch = Some(watch);
                self.conversion_error = None;
                self.folder_status = "Watchfolder active; waiting for stable videos. Uncheck to stop monitoring; Cancel also cancels queued work.".to_owned();
            }
            Err(error) => self.conversion_error = Some(error),
        }
    }

    pub(super) fn show_watch_confirmation(&mut self, ctx: &egui::Context) {
        if self.watch_confirmation.is_none() { return; }
        let action = egui::Modal::new(egui::Id::new("confirm_watchfolder")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Watchfolder");
            ui.add(egui::Label::new(EXPLANATION).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(self.can_start_watch(), egui::Button::new(
                    egui::RichText::new("Yes start converting").color(egui::Color32::WHITE),
                ).fill(egui::Color32::from_rgb(210, 45, 45))).clicked() { return 1; }
                if ui.button("Cancel").clicked() { return 2; }
                0
            }).inner
        }).inner;
        if action == 1 {
            self.confirm_watch();
        } else if action == 2 || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.stop_watch("Watchfolder activation cancelled; no monitoring started.");
        }
    }

    pub(super) fn poll_watch(&mut self) {
        let Some(watch) = &self.watch else { return };
        if !watch.matches(self.conversion.folder.as_deref(), self.conversion.include_subfolders) {
            self.stop_watch("Watchfolder stopped because its folder or subfolder scope changed.");
            return;
        }
        let progress = watch.progress();
        if let Some(error) = progress.error {
            self.stop_watch("Watchfolder stopped after a discovery error; queued work is unchanged.");
            self.conversion_error = Some(error);
            return;
        }
        if !progress.running {
            self.stop_watch("Watchfolder stopped.");
            return;
        }

        let Some(ffmpeg) = self.ffmpeg.verified().cloned() else {
            self.folder_status = "Watchfolder waiting for validated FFmpeg; no new files admitted.".to_owned();
            return;
        };
        if !self.conversion_profile_ready(&ffmpeg) {
            self.folder_status = "Watchfolder waiting for encoder validation; discovered files are retained.".to_owned();
            return;
        }
        let Some(queue) = &self.jobs else {
            self.stop_watch("Watchfolder stopped because its conversion queue is unavailable.");
            return;
        };
        if let Some(error) = queue.worker_error() {
            self.conversion_error = Some(error);
            self.stop_watch("Watchfolder stopped because the conversion worker failed.");
            return;
        }
        let backends = self.conversion_backends(&ffmpeg);
        let mut inputs: Vec<PathBuf> = Vec::new();
        for _ in 0..queue.remaining_capacity().min(32) {
            match self.watch.as_ref().unwrap().try_next() {
                Ok(path) => inputs.push(path),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if !inputs.is_empty() {
            if let Err(error) = queue.enqueue_with_backends(inputs, &self.conversion, &ffmpeg, &backends) {
                self.stop_watch("Watchfolder admission failed; restart monitoring after resolving the queue error.");
                self.conversion_error = Some(error);
                return;
            }
        }
        self.folder_status = format!(
            "Watchfolder active; {} stable videos discovered; {} queue slots free. Uncheck to stop monitoring.",
            progress.discovered, queue.remaining_capacity(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::backend_selection::EncoderChoice;
    use crate::ffmpeg::{FfmpegService, VerifiedFfmpeg};

    fn ready() -> ConverterApp {
        let mut app = ConverterApp::default();
        let path = std::env::current_exe().unwrap();
        let version = "controlled watch UI fixture".to_owned();
        let video_sync = crate::ffmpeg_compat::VideoSyncMode::FpsMode;
        app.ffmpeg = FfmpegService::with_verified(VerifiedFfmpeg { path, version, video_sync });
        app.backend_selection.choose(EncoderChoice::Cpu, &[]);
        app.conversion.use_gpu = false;
        app.conversion.folder = Some(std::env::temp_dir());
        app
    }

    #[test]
    fn selection_and_confirmation_alone_never_start_a_watch_or_queue() {
        let mut app = ready();
        assert!(app.can_start_watch());
        app.watch_confirmation = Some((app.conversion.folder.clone().unwrap(), false));
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.show_watch_confirmation(ctx));
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());
        app.stop_watch("cancelled");
        assert!(app.watch_confirmation.is_none());
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());
    }

    #[test]
    fn monitor_folder_checkbox_preserves_confirmation_uncheck_and_disabled_gates() {
        for enabled in [false, true] {
            let mut app = if enabled { ready() } else { ConverterApp::default() };
            let ctx = egui::Context::default();
            let folder = app.conversion.folder.clone();
            let draw = |app: &mut ConverterApp, events| ctx.run(egui::RawInput {
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.show_watch_checkbox(ui));
            });
            let mut output = draw(&mut app, Vec::new());
            for _ in 0..3 { output = draw(&mut app, Vec::new()); }
            let pos = output.shapes.iter().find_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    if text.galley.job.text == "Monitor folder" {
                        return Some(text.pos + text.galley.rect.center().to_vec2());
                    }
                }
                None
            }).expect("The checkbox must have its requested visible caption");
            for expected in [enabled, false] {
                for pressed in [true, false] {
                    let _ = draw(&mut app, vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos, button: egui::PointerButton::Primary, pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                }
                assert_eq!(app.watch_confirmation.is_some(), expected);
                assert!(app.watch.is_none(), "Checking never bypasses explicit confirmation");
                assert!(app.jobs.is_none());
                assert_eq!(app.conversion.folder, folder);
                assert!(!app.conversion.include_subfolders);
            }
        }
    }

    #[test]
    fn confirmation_rechecks_root_and_scope_before_starting() {
        let mut app = ready();
        app.watch_confirmation = Some((PathBuf::from("obsolete selection"), false));
        app.confirm_watch();
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());
        app.watch_confirmation = Some((app.conversion.folder.clone().unwrap(), true));
        app.confirm_watch();
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());

    }

    #[test]
    fn missing_executable_blocks_watch_admission() {
        let mut app = ConverterApp::default();
        app.conversion.folder = Some(std::env::temp_dir());
        assert!(!app.can_start_watch());
        app.watch_confirmation = Some((std::env::temp_dir(), false));
        app.confirm_watch();
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());
    }

    #[test]
    fn confirmation_cancel_button_dismisses_without_activation() {
        let mut app = ready();
        app.watch_confirmation = Some((app.conversion.folder.clone().unwrap(), false));
        let ctx = egui::Context::default();
        let mut output = None;
        for frame in 0..4 {
            output = Some(ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 640.0))),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            }, |ctx| app.show_watch_confirmation(ctx)));
        }
        let output = output.unwrap();
        let find = |label: &str| output.shapes.iter().find_map(|shape| {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                if text.galley.job.text == label {
                    return Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
            None
        });
        assert!(find(EXPLANATION).is_some());
        let yes = find("Yes start converting").unwrap();
        let cancel = find("Cancel").unwrap();
        assert!(yes.x < cancel.x);
        for (frame, pressed) in [(4, true), (5, false)] {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 640.0))),
                time: Some(f64::from(frame) / 60.0),
                events: vec![
                    egui::Event::PointerMoved(cancel),
                    egui::Event::PointerButton {
                        pos: cancel, button: egui::PointerButton::Primary,
                        pressed, modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            }, |ctx| app.show_watch_confirmation(ctx));
        }
        assert!(app.watch_confirmation.is_none());
        assert!(app.watch.is_none());
        assert!(app.jobs.is_none());
    }
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};
    use crate::settings::{OutputFormat, OutputResolution};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        app: ConverterApp,
        root: PathBuf,
        release: Arc<AtomicBool>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let candidate = std::env::temp_dir().join(format!(
                    "converter-watch-ui-{}-{id}", std::process::id(),
                ));
                match fs::create_dir(&candidate) {
                    Ok(()) => break candidate.canonicalize().unwrap(),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Cannot create owned watch UI fixture: {error}"),
                }
            };
            let mut app = ready();
            app.conversion.folder = Some(root.clone());
            Self { app, root, release: Arc::new(AtomicBool::new(false)) }
        }

        fn stop_worker(&self) {
            if let Some(watch) = &self.app.watch {
                watch.cancel();
                let deadline = Instant::now() + Duration::from_secs(5);
                while watch.progress().running {
                    assert!(Instant::now() < deadline, "Owned watch worker did not stop");
                    thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.release.store(true, Ordering::SeqCst);
            self.stop_worker();
            self.app.watch = None;
            if let Some(queue) = &mut self.app.jobs { queue.shutdown(); }
            fs::remove_dir_all(&self.root).expect("Owned watch UI fixture cleanup failed");
        }
    }

    fn poll_until(app: &mut ConverterApp, condition: impl Fn(&ConverterApp) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.poll_watch();
            if condition(app) { return; }
            assert!(app.conversion_error.is_none(), "{:?}", app.conversion_error);
            assert!(Instant::now() < deadline, "Watch UI did not settle: {}", app.folder_status);
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn confirmed_watch_respects_capacity_and_uses_each_admissions_current_settings() {
        let mut fixture = Fixture::new();
        fs::create_dir(fixture.root.join("watched")).unwrap();
        fs::create_dir(fixture.root.join("blockers")).unwrap();
        let watched = fixture.root.join("watched");
        let first = watched.join("first.mov");
        fs::write(&first, b"original one").unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&captured);
        let gate = Arc::clone(&fixture.release);
        let expected_root = watched.clone();
        let queue = ConversionQueue::test_with_factory(move |ffmpeg, plan, _| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !gate.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline, "Controlled queue gate was not released");
                thread::sleep(Duration::from_millis(2));
            }
            if plan.input.starts_with(&expected_root) {
                observed.lock().unwrap().push((
                    plan.input.clone(), plan.settings.no_sound, plan.settings.resolution,
                    plan.settings.output_format, ffmpeg.version.clone(),
                ));
            }
            Err("controlled watch fixture; no encoder executed".to_owned())
        }).unwrap();
        let mut blockers = Vec::new();
        for index in 0..crate::jobs::MAX_RETAINED_JOBS {
            let input = fixture.root.join("blockers").join(format!("{index}.mov"));
            fs::write(&input, b"fixture").unwrap();
            blockers.push(input);
        }
        let executable = fixture.app.ffmpeg.verified().unwrap().clone();
        queue.enqueue(blockers, &fixture.app.conversion, &executable).unwrap();
        fixture.app.jobs = Some(queue);
        fixture.app.conversion.folder = Some(watched.clone());
        fixture.app.watch = Some(WatchFolder::start_with_timing(
            watched.clone(), false, Duration::from_millis(10), Duration::from_millis(20),
        ).unwrap());
        poll_until(&mut fixture.app, |app| app.watch.as_ref().unwrap().progress().discovered == 1);
        assert_eq!(fixture.app.jobs.as_ref().unwrap().remaining_capacity(), 0);
        assert!(captured.lock().unwrap().is_empty());
        fixture.app.conversion.no_sound = true;
        fixture.app.conversion.resolution = OutputResolution::P720;
        fixture.app.conversion.output_format = OutputFormat::Hevc;
        let mut executable = executable;
        executable.version = "second admission executable".to_owned();
        fixture.app.ffmpeg = FfmpegService::with_verified(executable.clone());
        fixture.release.store(true, Ordering::SeqCst);
        poll_until(&mut fixture.app, |_| captured.lock().unwrap().len() == 1);
        fixture.app.conversion.no_sound = false;
        fixture.app.conversion.resolution = OutputResolution::P1080;
        fixture.app.conversion.output_format = OutputFormat::H264;
        executable.version = "third admission executable".to_owned();
        fixture.app.ffmpeg = FfmpegService::with_verified(executable);
        let second = watched.join("second.mov");
        fs::write(&second, b"original two").unwrap();
        poll_until(&mut fixture.app, |_| captured.lock().unwrap().len() == 2);
        for _ in 0..30 {
            fixture.app.poll_watch();
            thread::sleep(Duration::from_millis(5));
        }
        let observed = captured.lock().unwrap();
        assert_eq!(observed.len(), 2, "Unchanged failures must not be retried");
        assert_eq!(observed[0], (
            first.clone(), true, OutputResolution::P720, OutputFormat::Hevc,
            "second admission executable".to_owned(),
        ));
        assert_eq!(observed[1], (
            second.clone(), false, OutputResolution::P1080, OutputFormat::H264,
            "third admission executable".to_owned(),
        ));
        assert_eq!(fs::read(first).unwrap(), b"original one");
        assert_eq!(fs::read(second).unwrap(), b"original two");
        assert!(!watched.join("first-Converted.mp4").exists());
        drop(observed);
        fixture.stop_worker();
        fixture.app.cancel_conversion();
        assert!(fixture.app.watch.is_none());
        assert!(fixture.app.watch_confirmation.is_none());
        let root = fixture.root.clone();
        drop(fixture);
        assert!(!root.exists());
    }

    #[test]
    fn scope_change_stops_monitoring_instead_of_silently_switching_folders() {
        let mut fixture = Fixture::new();
        fixture.app.watch_confirmation = Some((fixture.root.clone(), false));
        fixture.app.confirm_watch();
        assert!(fixture.app.watch.is_some());
        fixture.stop_worker();
        fixture.app.conversion.include_subfolders = true;
        fixture.app.poll_watch();
        assert!(fixture.app.watch.is_none());
        assert!(fixture.app.folder_status.contains("scope changed"));
    }

    #[test]
    fn yes_button_is_required_and_actually_starts_the_watch() {
        let mut fixture = Fixture::new();
        fixture.app.watch_confirmation = Some((fixture.root.clone(), false));
        let ctx = egui::Context::default();
        let mut output = None;
        for frame in 0..4 {
            output = Some(ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 640.0))),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            }, |ctx| fixture.app.show_watch_confirmation(ctx)));
        }
        assert!(fixture.app.watch.is_none());
        assert!(fixture.app.jobs.is_none());
        let pos = output.unwrap().shapes.iter().find_map(|shape| {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                if text.galley.job.text == "Yes start converting" {
                    assert_eq!(text.galley.job.sections[0].format.color, egui::Color32::WHITE);
                    return Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
            None
        }).unwrap();
        for (frame, pressed) in [(4, true), (5, false)] {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 640.0))),
                time: Some(f64::from(frame) / 60.0),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos, button: egui::PointerButton::Primary,
                        pressed, modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            }, |ctx| fixture.app.show_watch_confirmation(ctx));
        }
        assert!(fixture.app.watch_confirmation.is_none());
        assert!(fixture.app.watch.is_some());
        assert!(fixture.app.jobs.is_some());
    }
}