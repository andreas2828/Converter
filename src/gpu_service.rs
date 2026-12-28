use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use crate::conversion_profiles::{
    probe_codec_with_color, probe_profile_for_color, ConversionProfileKey,
};
use crate::ffmpeg::VerifiedFfmpeg;
use crate::gpu::{GpuBrand, GpuReport};
use crate::settings::{conversion_controls::LinkedControls, ColorSettings, HdrMode, OutputFormat};

type ProbeReply = Result<GpuReport, String>;

fn normalize_probe_color(color: ColorSettings) -> ColorSettings {
    ColorSettings {
        chroma: color.chroma,
        bit_depth: color.effective_bit_depth(),
        hdr: match color.hdr {
            // Preserve emits no explicit HDR signaling flags, matching SDR for encoder probing.
            HdrMode::Preserve => HdrMode::Sdr,
            other => other,
        },
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProbeKey {
    executable: VerifiedFfmpeg,
    format: OutputFormat,
    color: ColorSettings,
    profile: Option<ConversionProfileKey>,
}

struct ActiveProbe {
    key: ProbeKey,
    revision: u64,
    receiver: Receiver<ProbeReply>,
}

#[derive(Default)]
pub struct GpuService {
    requested: Option<ProbeKey>,
    revision: u64,
    active: Option<ActiveProbe>,
    report: Option<GpuReport>,
    error: Option<String>,
    cache: Vec<(ProbeKey, GpuReport)>,
}

impl GpuService {
    pub fn select(&mut self, executable: Option<VerifiedFfmpeg>) {
        self.select_format(executable, OutputFormat::H264);
    }

    pub fn select_format(&mut self, executable: Option<VerifiedFfmpeg>, format: OutputFormat) {
        self.select_format_with_color(executable, format, ColorSettings::default());
    }

    pub fn select_format_with_color(
        &mut self,
        executable: Option<VerifiedFfmpeg>,
        format: OutputFormat,
        color: ColorSettings,
    ) {
        self.select_key(executable.map(|executable| ProbeKey {
            executable,
            format,
            color: normalize_probe_color(color),
            profile: None,
        }));
    }

    pub fn select_profile(
        &mut self,
        executable: Option<VerifiedFfmpeg>,
        controls: &LinkedControls,
    ) {
        let profile = ConversionProfileKey::from_controls(controls);
        self.select_key(executable.map(|executable| ProbeKey {
            executable,
            format: OutputFormat::H264,
            color: ColorSettings::default(),
            profile: Some(profile),
        }));
    }

    fn select_key(&mut self, requested: Option<ProbeKey>) {
        if self.requested != requested {
            let exe_changed = self.requested.as_ref().map(|k| &k.executable)
                != requested.as_ref().map(|k| &k.executable);
            if exe_changed {
                self.cache.clear();
            }
            self.requested = requested;
            self.invalidate();
            if let Some(key) = &self.requested {
                if let Some((_, cached)) = self.cache.iter().find(|(k, _)| k == key) {
                    self.report = Some(cached.clone());
                }
            }
        }
    }

    fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.report = None;
        self.error = None;
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn report(&self) -> Option<&GpuReport> {
        self.report.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn backends_for_format(
        &self, executable: &VerifiedFfmpeg, format: OutputFormat,
    ) -> Vec<GpuBrand> {
        self.backends_for_format_and_color(executable, format, ColorSettings::default())
    }

    pub fn backends_for_format_and_color(
        &self,
        executable: &VerifiedFfmpeg,
        format: OutputFormat,
        color: ColorSettings,
    ) -> Vec<GpuBrand> {
        let normalized = normalize_probe_color(color);
        if self
            .requested
            .as_ref()
            .is_some_and(|key| key.format == format && key.color == normalized)
        {
            self.backends_for(executable)
        } else {
            Vec::new()
        }
    }

    pub fn is_settled_for_format(
        &self, executable: &VerifiedFfmpeg, format: OutputFormat, controls: &LinkedControls,
    ) -> bool {
        self.is_settled_for_format_and_color(
            executable,
            format,
            ColorSettings::default(),
            controls,
        )
    }

    pub fn is_settled_for_format_and_color(
        &self,
        executable: &VerifiedFfmpeg,
        format: OutputFormat,
        color: ColorSettings,
        controls: &LinkedControls,
    ) -> bool {
        let normalized = normalize_probe_color(color);
        self.requested
            .as_ref()
            .is_some_and(|key| key.format == format && key.color == normalized)
            && self.is_settled_for(executable, controls)
    }

    pub fn backend_for(&self, executable: &VerifiedFfmpeg) -> Option<GpuBrand> {
        self.backends_for(executable).into_iter().next()
    }

    pub fn backends_for(&self, executable: &VerifiedFfmpeg) -> Vec<GpuBrand> {
        if self.requested.as_ref().map(|key| &key.executable) != Some(executable) {
            return Vec::new();
        }
        self.report.as_ref().filter(|report| report.executable == *executable)
            .map(GpuReport::conversion_backends).unwrap_or_default()
    }

    pub fn is_settled_for(
        &self,
        executable: &VerifiedFfmpeg,
        controls: &LinkedControls,
    ) -> bool {
        // Session discovery proves encoder availability, not every combination
        // of slider settings. Explicit profile probes remain configuration-scoped.
        // Real conversion failures retain the existing safe fallback/error handling.
        let expected = ProbeKey {
            executable: executable.clone(),
            format: self.requested.as_ref().map(|key| key.format).unwrap_or_default(),
            color: self.requested.as_ref().map(|key| key.color).unwrap_or_default(),
            profile: self.requested.as_ref().and_then(|key| key.profile)
                .map(|_| ConversionProfileKey::from_controls(controls)),
        };
        self.requested.as_ref() == Some(&expected)
            && self.active.is_none()
            && (self.report.is_some() || self.error.is_some())
    }

    pub fn recheck(&mut self) {
        self.cache.clear();
        self.invalidate();
    }

    fn collect(&mut self) {
        let Some(active) = &self.active else { return };
        let result = match active.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("GPU probe worker disconnected".to_owned()),
        };
        let key = active.key.clone();
        let revision = active.revision;
        self.active = None;
        if self.requested.as_ref() != Some(&key) || self.revision != revision {
            return;
        }
        match result {
            Ok(report) if report.executable == key.executable => {
                if let Some(slot) = self.cache.iter_mut().find(|(k, _)| *k == key) {
                    slot.1 = report.clone();
                } else {
                    if self.cache.len() >= 32 {
                        self.cache.remove(0);
                    }
                    self.cache.push((key, report.clone()));
                }
                self.report = Some(report);
            }
            Ok(_) => self.error = Some("GPU probe returned a mismatched executable".to_owned()),
            Err(error) => self.error = Some(error.chars().take(2048).collect()),
        }
    }

    pub fn poll(&mut self) {
        self.collect();
        if self.active.is_some() || self.report.is_some() || self.error.is_some() {
            return;
        }
        let Some(key) = self.requested.clone() else { return };
        let worker_key = key.clone();
        let revision = self.revision;
        let (sender, receiver) = mpsc::sync_channel(1);
        match thread::Builder::new().name("gpu-encoder-probes".to_owned()).spawn(move || {
            let result = std::panic::catch_unwind(|| {
                if let Some(profile) = worker_key.profile {
                    probe_profile_for_color(
                        &worker_key.executable,
                        worker_key.format,
                        profile,
                        worker_key.color,
                    )
                } else {
                    probe_codec_with_color(
                        &worker_key.executable,
                        worker_key.format,
                        worker_key.color,
                    )
                }
            }).unwrap_or_else(|_| Err("GPU probe worker stopped unexpectedly".to_owned()));
            let _ = sender.send(result);
        }) {
            Ok(_) => self.active = Some(ActiveProbe { key, revision, receiver }),
            Err(error) => self.error = Some(format!("Cannot start GPU validation: {error}")),
        }
    }

    pub fn summary(&self) -> String {
        if self.requested.is_none() {
            return "Using CPU - GPU validation is not requested or FFmpeg is unverified".to_owned();
        }
        if self.is_busy() {
            return "Checking GPU encoders in the background - GPU settings are not yet validated".to_owned();
        }
        if let Some(error) = &self.error {
            return format!("GPU validation unavailable - using CPU: {error}");
        }
        self.report.as_ref().map(GpuReport::summary)
            .unwrap_or_else(|| "GPU not yet validated - using CPU".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{AdapterInventory, EncoderProbe, ProbeResult};

    fn verified(name: &str) -> VerifiedFfmpeg {
        let path = std::env::current_exe().unwrap().with_file_name(name);
        let version = "controlled service fixture".to_owned();
        VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode }
    }

    fn report(executable: VerifiedFfmpeg) -> GpuReport {
        GpuReport {
            executable,
            inventory: AdapterInventory::default(),
            encoders: vec![EncoderProbe { brand: GpuBrand::Nvidia, result: ProbeResult::Usable }],
        }
    }

    fn begin(service: &mut GpuService) -> mpsc::SyncSender<ProbeReply> {
        assert!(service.active.is_none());
        let (sender, receiver) = mpsc::sync_channel(1);
        service.active = Some(ActiveProbe {
            key: service.requested.clone().unwrap(),
            revision: service.revision,
            receiver,
        });
        sender
    }

    #[test]
    fn changing_format_invalidates_gpu_proof_for_the_same_executable() {
        let executable = verified("formats.exe");
        let controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_format(Some(executable.clone()), OutputFormat::H264);
        begin(&mut service).send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(!service.backends_for_format(&executable, OutputFormat::H264).is_empty());
        service.select_format(Some(executable.clone()), OutputFormat::Hevc);
        assert!(service.report().is_none());
        assert!(service.backends_for_format(&executable, OutputFormat::H264).is_empty());
        assert!(service.backends_for_format(&executable, OutputFormat::Hevc).is_empty());
        assert!(!service.is_settled_for_format(&executable, OutputFormat::Hevc, &controls));
        begin(&mut service).send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(service.is_settled_for_format(&executable, OutputFormat::Hevc, &controls));
        assert!(!service.is_settled_for_format(&executable, OutputFormat::H264, &controls));
        assert!(!service.backends_for_format(&executable, OutputFormat::Hevc).is_empty());
    }

    #[test]
    fn format_changes_discard_stale_workers_even_after_returning_to_the_same_format() {
        let executable = verified("format-race.exe");
        let mut service = GpuService::default();
        service.select_format(Some(executable.clone()), OutputFormat::Hevc);
        let sender = begin(&mut service);
        service.select_format(Some(executable.clone()), OutputFormat::Av1);
        assert!(service.is_busy());
        service.select_format(Some(executable.clone()), OutputFormat::Hevc);
        sender.send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(!service.is_busy());
        assert!(service.report().is_none());
        assert!(service.backends_for_format(&executable, OutputFormat::Hevc).is_empty());
        assert_eq!(service.requested.as_ref().unwrap().format, OutputFormat::Hevc);
    }

    #[test]
    fn slider_changes_do_not_restart_hevc_or_av1_discovery() {
        let executable = verified("format-sliders.exe");
        for format in [OutputFormat::Hevc, OutputFormat::Av1] {
            let mut service = GpuService::default();
            let mut controls = LinkedControls::default();
            service.select_format(Some(executable.clone()), format);
            begin(&mut service).send(Ok(report(executable.clone()))).unwrap();
            service.collect();
            let revision = service.revision;
            for quality in 20..=40 {
                controls.set_quality_crf(quality);
                for speed in 0..7 {
                    controls.set_speed_index(speed, 7);
                    service.select_format(Some(executable.clone()), format);
                    assert_eq!(service.revision, revision);
                    assert!(!service.is_busy());
                    assert!(service.is_settled_for_format(&executable, format, &controls));
                }
            }
        }
    }

    #[test]
    fn stale_results_are_not_published_for_a_new_executable() {
        let first = verified("first.exe");
        let second = verified("second.exe");
        let mut service = GpuService::default();
        service.select(Some(first.clone()));
        let sender = begin(&mut service);
        service.select(Some(second.clone()));
        sender.send(Ok(report(first))).unwrap();
        service.collect();
        assert!(service.report().is_none());
        assert!(service.backend_for(&second).is_none());
        assert!(service.error.is_none());
        assert!(!service.is_busy());
    }

    #[test]
    fn candidate_chain_is_executable_scoped_and_ordered() {
        let first = verified("first.exe");
        let second = verified("second.exe");
        let mut service = GpuService::default();
        service.select(Some(first.clone()));
        let mut available = report(first.clone());
        available.encoders = GpuBrand::ALL.into_iter().rev().map(|brand| EncoderProbe {
            brand, result: ProbeResult::Usable,
        }).collect();
        service.report = Some(available);
        assert_eq!(service.backends_for(&first), GpuBrand::ALL.to_vec());
        assert!(service.backends_for(&second).is_empty());
        service.select(None);
        assert!(service.backends_for(&first).is_empty());
    }

    #[test]
    fn a_validated_backend_is_scoped_to_its_executable_snapshot() {
        let first = verified("first.exe");
        let second = verified("second.exe");
        let mut service = GpuService::default();
        service.select(Some(first.clone()));
        service.report = Some(report(first.clone()));
        assert_eq!(service.backend_for(&first), Some(GpuBrand::Nvidia));
        assert_eq!(service.backend_for(&second), None);
        service.select(None);
        assert!(service.report().is_none());
        assert!(service.summary().contains("unverified"));
    }

    #[test]
    fn mismatched_worker_identity_fails_closed_and_does_not_autoretry() {
        let first = verified("first.exe");
        let mut service = GpuService::default();
        service.select(Some(first));
        let sender = begin(&mut service);
        sender.send(Ok(report(verified("other.exe")))).unwrap();
        service.collect();
        assert!(service.report().is_none());
        assert!(service.summary().contains("mismatched"));
        service.poll();
        assert!(!service.is_busy());
    }

    #[test]
    fn changed_profile_invalidates_proof_and_discards_an_inflight_result() {
        let executable = verified("profile.exe");
        let mut controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &controls);
        let sender = begin(&mut service);
        controls.set_quality_crf(20);
        service.select_profile(Some(executable.clone()), &controls);
        sender.send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(service.report().is_none());
        assert!(!service.is_settled_for(&executable, &controls));
        assert!(!service.is_busy());
    }

    #[test]
    fn startup_inventory_survives_all_slider_changes_without_another_probe() {
        let executable = verified("startup.exe");
        let mut controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select(Some(executable.clone()));
        let revision = service.revision;
        let sender = begin(&mut service);
        controls.set_quality_crf(20);
        controls.set_cpu_speed(crate::settings::conversion_controls::CpuSpeed::Fast);
        controls.set_size_level(43);
        service.select(Some(executable.clone()));
        assert_eq!(service.revision, revision);
        sender.send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(service.is_settled_for(&executable, &controls));
        let available = service.backends_for(&executable);
        for quality in 20..=40 {
            controls.set_quality_crf(quality);
            for speed in crate::settings::conversion_controls::CpuSpeed::ALL {
                controls.set_cpu_speed(speed);
                service.select(Some(executable.clone()));
                assert_eq!(service.revision, revision);
                assert!(!service.is_busy());
                assert!(service.is_settled_for(&executable, &controls));
                assert_eq!(service.backends_for(&executable), available);
            }
        }
        service.select(Some(verified("different.exe")));
        assert_ne!(service.revision, revision);
        assert!(service.report().is_none());
        assert!(!service.is_settled_for(&executable, &controls));
    }

    #[test]
    fn profile_a_to_b_to_a_cannot_revive_an_old_result() {
        let executable = verified("profile.exe");
        let first = LinkedControls::default();
        let mut second = first.clone();
        second.set_quality_crf(35);
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &first);
        let sender = begin(&mut service);
        service.select_profile(Some(executable.clone()), &second);
        service.select_profile(Some(executable.clone()), &first);
        sender.send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(service.report().is_none());
        assert!(!service.is_settled_for(&executable, &first));
    }

    #[test]
    fn unchanged_native_options_keep_proof_after_no_op_size_and_history_changes() {
        let executable = verified("profile.exe");
        let mut controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &controls);
        service.report = Some(report(executable.clone()));
        let revision = service.revision;

        assert!(!controls.set_size_level(controls.size_level()));
        service.select_profile(Some(executable.clone()), &controls);
        assert_eq!(service.revision, revision);
        assert!(service.is_settled_for(&executable, &controls));

        let initial_quality = controls.quality_crf();
        let mut gesture = controls.begin_adjustment(
            crate::settings::conversion_controls::ConversionControl::Quality,
        );
        gesture.update(&mut controls, 24, 5);
        gesture.update(&mut controls, initial_quality, 5);
        assert!(controls.manually_adjusted(
            crate::settings::conversion_controls::ConversionControl::Quality,
        ));
        service.select_profile(Some(executable.clone()), &controls);
        assert_eq!(service.revision, revision);
        assert!(service.is_settled_for(&executable, &controls));
        assert_eq!(service.backend_for(&executable), Some(GpuBrand::Nvidia));
    }

    #[test]
    fn relative_size_changes_that_change_encoder_settings_invalidate_gpu_proof() {
        let executable = verified("profile.exe");
        let mut controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &controls);
        service.report = Some(report(executable.clone()));
        let revision = service.revision;

        assert!(controls.set_size_level(43));
        service.select_profile(Some(executable.clone()), &controls);
        assert_ne!(service.revision, revision);
        assert!(service.report().is_none());
        assert!(!service.is_settled_for(&executable, &controls));
    }

    #[test]
    fn recheck_during_a_probe_discards_it_without_starting_overlapping_workers() {
        let executable = verified("profile.exe");
        let controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &controls);
        let sender = begin(&mut service);
        service.recheck();
        service.poll();
        assert!(service.is_busy());
        sender.send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert!(service.report().is_none());
        assert!(!service.is_settled_for(&executable, &controls));
    }

    #[test]
    fn failures_are_bounded_settled_and_do_not_retry_without_invalidation() {
        let executable = verified("profile.exe");
        let controls = LinkedControls::default();
        let mut service = GpuService::default();
        service.select_profile(Some(executable.clone()), &controls);
        let sender = begin(&mut service);
        sender.send(Err("failure ".repeat(1000))).unwrap();
        service.collect();
        assert!(service.error().unwrap().chars().count() <= 2048);
        assert!(service.is_settled_for(&executable, &controls));
        service.poll();
        assert!(!service.is_busy());
    }

    #[test]
    fn changing_color_settings_reprobes_gpu_and_caches_completed_results() {
        use crate::settings::{BitDepth, ChromaSubsampling};
        let executable = verified("color-probe.exe");
        let controls = LinkedControls::default();
        let mut service = GpuService::default();

        // Standard 8-bit 4:2:0 HEVC succeeds on NVIDIA.
        let sdr = ColorSettings::default();
        service.select_format_with_color(Some(executable.clone()), OutputFormat::Hevc, sdr);
        begin(&mut service).send(Ok(report(executable.clone()))).unwrap();
        service.collect();
        assert_eq!(
            service.backends_for_format_and_color(&executable, OutputFormat::Hevc, sdr),
            vec![GpuBrand::Nvidia]
        );

        // Switching to 10-bit 4:2:2 invalidates proof and probes separately.
        let hevc_422 = ColorSettings {
            chroma: ChromaSubsampling::Yuv422,
            bit_depth: BitDepth::Bit10,
            hdr: HdrMode::Preserve,
        };
        service.select_format_with_color(Some(executable.clone()), OutputFormat::Hevc, hevc_422);
        assert!(service.report().is_none());
        assert!(!service.is_settled_for_format_and_color(&executable, OutputFormat::Hevc, hevc_422, &controls));
        let failed_422 = GpuReport {
            executable: executable.clone(),
            inventory: AdapterInventory::default(),
            encoders: vec![EncoderProbe {
                brand: GpuBrand::Nvidia,
                result: ProbeResult::Failed("4:2:2 unsupported".to_owned()),
            }],
        };
        begin(&mut service).send(Ok(failed_422)).unwrap();
        service.collect();
        assert!(service.is_settled_for_format_and_color(&executable, OutputFormat::Hevc, hevc_422, &controls));
        assert!(service.backends_for_format_and_color(&executable, OutputFormat::Hevc, hevc_422).is_empty());

        // Switching back to 8-bit 4:2:0 HEVC hits the session cache immediately.
        service.select_format_with_color(Some(executable.clone()), OutputFormat::Hevc, sdr);
        assert!(service.is_settled_for_format_and_color(&executable, OutputFormat::Hevc, sdr, &controls));
        assert_eq!(
            service.backends_for_format_and_color(&executable, OutputFormat::Hevc, sdr),
            vec![GpuBrand::Nvidia]
        );

        // Recheck clears the cache so everything is re-probed fresh.
        service.recheck();
        assert!(service.report().is_none());
    }
}