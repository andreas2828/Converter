use std::ffi::OsString;
use std::process::Command;
use std::time::Duration;

use crate::conversion::ProgressSnapshot;
use crate::ffmpeg::VerifiedFfmpeg;
use crate::process::{run_bounded, ProcessOutput};

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuBrand {
    Nvidia,
    Amd,
    Intel,
}

impl GpuBrand {
    pub const ALL: [Self; 3] = [Self::Nvidia, Self::Amd, Self::Intel];

    pub fn label(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
        }
    }

    pub fn encoder(self) -> &'static str {
        match self {
            Self::Nvidia => "h264_nvenc",
            Self::Amd => "h264_amf",
            Self::Intel => "h264_qsv",
        }
    }

    pub fn conversion_options(self) -> Option<&'static [&'static str]> {
        match self {
            // Designated Packafilm_GPU1080 reference; no Blu-ray compatibility flag.
            Self::Nvidia => Some(&[
                "-preset", "p7", "-tune", "1", "-rc", "0",
                "-rc-lookahead", "36", "-surfaces", "48", "-no-scenecut", "0",
                "-qp", "30", "-b_adapt", "0", "-qmin", "0", "-qmax", "51",
                "-maxrate:v", "40000k", "-b:v", "25000k", "-bufsize:v", "30000k",
                "-spatial-aq", "1", "-temporal-aq", "1", "-nonref_p", "0",
                "-aq-strength", "3", "-strict_gop", "1", "-coder:v", "cabac",
                "-dpb_size", "0", "-fps_mode", "passthrough",
            ]),
            Self::Amd => Some(&[
                "-usage", "transcoding", "-quality", "balanced", "-rc", "cqp",
                "-qp_i", "23", "-qp_p", "23", "-qp_b", "23",
            ]),
            Self::Intel => Some(&[
                "-preset", "medium", "-global_quality", "23", "-look_ahead", "0",
            ]),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AdapterInventory {
    pub vendors: Vec<GpuBrand>,
    pub adapter_count: usize,
    pub uncertain: bool,
}

fn brand_from_identifier(identifier: &str, name: &str) -> Option<GpuBrand> {
    let identifier = identifier.to_ascii_uppercase();
    if identifier.contains("VEN_10DE") {
        return Some(GpuBrand::Nvidia);
    }
    if identifier.contains("VEN_1002") {
        return Some(GpuBrand::Amd);
    }
    if identifier.contains("VEN_8086") {
        return Some(GpuBrand::Intel);
    }
    let name = name.to_ascii_uppercase();
    if name.contains("NVIDIA") {
        Some(GpuBrand::Nvidia)
    } else if name.contains("AMD") || name.contains("ATI ") {
        Some(GpuBrand::Amd)
    } else if name.contains("INTEL") {
        Some(GpuBrand::Intel)
    } else {
        None
    }
}

#[cfg(windows)]
pub fn adapter_inventory() -> AdapterInventory {
    use std::mem::{size_of, zeroed};
    use std::ptr::null;
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_MIRRORING_DRIVER,
    };

    fn text(wide: &[u16]) -> String {
        let end = wide.iter().position(|unit| *unit == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end])
    }

    let mut inventory = AdapterInventory::default();
    for index in 0..128 {
        let mut device: DISPLAY_DEVICEW = unsafe { zeroed() };
        device.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(null(), index, &mut device, 0) } == 0 {
            // Session display enumeration cannot prove that no physical GPU
            // exists in a remote, headless, or offline configuration.
            if inventory.adapter_count == 0 {
                inventory.uncertain = true;
            }
            return inventory;
        }
        if device.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }
        inventory.adapter_count += 1;
        match brand_from_identifier(&text(&device.DeviceID), &text(&device.DeviceString)) {
            Some(brand) => {
                if !inventory.vendors.contains(&brand) {
                    inventory.vendors.push(brand);
                }
            }
            None => inventory.uncertain = true,
        }
    }
    inventory.uncertain = true;
    inventory
}

#[cfg(not(windows))]
pub fn adapter_inventory() -> AdapterInventory {
    AdapterInventory { uncertain: true, ..AdapterInventory::default() }
}

#[derive(Clone, Debug)]
pub enum ProbeResult {
    NotIncluded,
    Usable,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct EncoderProbe {
    pub brand: GpuBrand,
    pub result: ProbeResult,
}

#[derive(Clone, Debug)]
pub struct GpuReport {
    pub executable: VerifiedFfmpeg,
    pub inventory: AdapterInventory,
    pub encoders: Vec<EncoderProbe>,
}

impl GpuReport {
    pub fn usable(&self, brand: GpuBrand) -> bool {
        self.encoders.iter().any(|probe| {
            probe.brand == brand && matches!(probe.result, ProbeResult::Usable)
        })
    }

    pub fn conversion_backend(&self) -> Option<GpuBrand> {
        self.conversion_backends().into_iter().next()
    }

    pub fn conversion_backends(&self) -> Vec<GpuBrand> {
        GpuBrand::ALL.into_iter().filter(|brand| {
            brand.conversion_options().is_some() && self.usable(*brand)
        }).collect()
    }

    pub fn summary(&self) -> String {
        if let Some(brand) = self.conversion_backend() {
            return format!("Validated GPU available - {}", brand.label());
        }

        if !self.inventory.vendors.is_empty() {
            "GPU detected, but encoding is unavailable - using CPU".to_owned()
        } else if self.inventory.uncertain {
            "GPU detection inconclusive; encoding unavailable - using CPU".to_owned()
        } else {
            "No supported GPU adapter identified in this session - using CPU".to_owned()
        }
    }
}

fn encoder_in_listing(listing: &str, encoder: &str) -> bool {
    listing.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let flags = fields.next().unwrap_or_default();
        flags.starts_with('V') && fields.next() == Some(encoder)
    })
}

pub fn probe_arguments(brand: GpuBrand) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-progress", "pipe:1", "-f", "lavfi", "-i",
        "color=c=black:s=1920x1080:r=30:d=0.1", "-frames:v", "3",
        "-an", "-c:v",
    ].into_iter().map(OsString::from).collect();
    arguments.push(OsString::from(brand.encoder()));
    if let Some(options) = brand.conversion_options() {
        arguments.extend(options.iter().map(OsString::from));
    }
    if brand == GpuBrand::Nvidia {
        arguments.extend([
            OsString::from("-vf"),
            OsString::from(crate::conversion::cuda_resolution_filter(
                crate::settings::OutputResolution::P720,
            )),
        ]);
    }
    arguments.extend(["-pix_fmt", "nv12", "-f", "null", "-"].into_iter().map(OsString::from));
    arguments
}

fn bounded_reason(reason: impl AsRef<str>) -> String {
    reason.as_ref().chars().take(2048).collect()
}

fn evaluate_probe(output: Result<ProcessOutput, String>) -> ProbeResult {
    let output = match output {
        Ok(output) => output,
        Err(error) => return ProbeResult::Failed(bounded_reason(error)),
    };
    if !output.status.success() {
        return ProbeResult::Failed(bounded_reason(format!(
            "Encoder test failed ({}): {}", output.status, output.stderr.text,
        )));
    }
    if output.stdout.truncated {
        return ProbeResult::Failed("Encoder progress exceeded its bounded capture".to_owned());
    }
    let mut progress = ProgressSnapshot::default();
    for line in output.stdout.text.lines() {
        progress.apply_line(line);
    }
    if !progress.stream_finished || progress.frame.unwrap_or(0) < 1 {
        return ProbeResult::Failed(
            "Encoder exited without evidence of an encoded frame and final progress".to_owned(),
        );
    }
    ProbeResult::Usable
}

fn probe_with(
    executable: &VerifiedFfmpeg,
    inventory: AdapterInventory,
    run: impl FnMut(Command) -> Result<ProcessOutput, String>,
) -> Result<GpuReport, String> {
    probe_with_arguments(executable, inventory, run, probe_arguments)
}

pub(crate) fn probe_with_arguments(
    executable: &VerifiedFfmpeg,
    inventory: AdapterInventory,
    mut run: impl FnMut(Command) -> Result<ProcessOutput, String>,
    arguments: impl Fn(GpuBrand) -> Vec<OsString>,
) -> Result<GpuReport, String> {
    if !executable.path.is_absolute() {
        return Err("GPU probing requires a verified absolute FFmpeg path".to_owned());
    }
    let mut command = Command::new(&executable.path);
    command.args(["-hide_banner", "-encoders"]);
    let listing = run(command)?;
    if !listing.status.success() {
        return Err(bounded_reason(format!("Cannot list FFmpeg encoders: {}", listing.stderr.text)));
    }
    if listing.stdout.truncated {
        return Err("FFmpeg encoder list exceeded its bounded capture; availability is unverified".to_owned());
    }
    let mut encoders = Vec::new();
    for brand in GpuBrand::ALL {
        let arguments = arguments(brand);
        let encoder = arguments.windows(2).find(|pair| pair[0] == "-c:v")
            .and_then(|pair| pair[1].to_str());
        let result = match encoder {
            Some(encoder) if encoder_in_listing(&listing.stdout.text, encoder) => {
                let command = executable.conversion_command(&arguments);
                evaluate_probe(run(command))
            }
            Some(_) => ProbeResult::NotIncluded,
            None => ProbeResult::Failed("GPU probe has no explicit encoder".to_owned()),
        };
        encoders.push(EncoderProbe { brand, result });
    }
    Ok(GpuReport { executable: executable.clone(), inventory, encoders })
}

pub fn probe_executable(executable: &VerifiedFfmpeg) -> Result<GpuReport, String> {
    probe_with(executable, adapter_inventory(), |command| {
        run_bounded(command, PROBE_TIMEOUT).map_err(|error| bounded_reason(error.to_string()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_candidates_are_ordered_and_exclude_failed_profiles() {
        let mut report = GpuReport {
            executable: verified(),
            inventory: AdapterInventory::default(),
            encoders: GpuBrand::ALL.into_iter().rev().map(|brand| EncoderProbe {
                brand, result: ProbeResult::Usable,
            }).collect(),
        };
        assert_eq!(report.conversion_backends(), GpuBrand::ALL.to_vec());
        report.encoders.iter_mut().find(|probe| probe.brand == GpuBrand::Amd)
            .unwrap().result = ProbeResult::Failed("controlled failure".to_owned());
        assert_eq!(report.conversion_backends(), vec![GpuBrand::Nvidia, GpuBrand::Intel]);
        report.encoders.clear();
        assert!(report.conversion_backends().is_empty());
    }

    #[test]
    fn conversion_probes_use_full_hd_generated_frames_for_every_brand() {
        for brand in GpuBrand::ALL {
            let args = probe_arguments(brand);
            assert!(args.contains(&OsString::from("color=c=black:s=1920x1080:r=30:d=0.1")));
            assert!(args.windows(2).any(|pair| pair == ["-frames:v", "3"]));
            assert!(!args.iter().any(|arg| arg == "gdigrab" || arg == "dshow"));
        }
    }

    #[test]
    fn h264_listing_does_not_authorize_hevc_or_av1_encoding() {
        use crate::conversion_profiles::ConversionProfileKey;
        use crate::settings::{conversion_controls::LinkedControls, OutputFormat};
        let profile = ConversionProfileKey::from_controls(&LinkedControls::default());
        for format in [OutputFormat::Hevc, OutputFormat::Av1] {
            let mut calls = 0;
            let report = probe_with_arguments(
                &verified(), AdapterInventory::default(),
                |_| {
                    calls += 1;
                    Ok(output(true, " V..... h264_nvenc NVIDIA\n", ""))
                },
                |brand| profile.probe_arguments_for(format, brand).unwrap(),
            ).unwrap();
            assert_eq!(calls, 1);
            assert!(!report.usable(GpuBrand::Nvidia));
            assert!(report.conversion_backends().is_empty());
        }
    }

    #[test]
    fn selected_codec_is_probed_even_when_h264_encoder_is_not_listed() {
        use crate::conversion_profiles::{gpu_encoder, ConversionProfileKey};
        use crate::settings::{conversion_controls::LinkedControls, OutputFormat};
        let profile = ConversionProfileKey::from_controls(&LinkedControls::default());
        for format in [OutputFormat::Hevc, OutputFormat::Av1] {
            let encoder = gpu_encoder(format, GpuBrand::Nvidia);
            let mut calls = 0;
            let report = probe_with_arguments(
                &verified(), AdapterInventory::default(),
                |command| {
                    calls += 1;
                    let args: Vec<_> = command.get_args()
                        .map(|arg| arg.to_string_lossy().into_owned()).collect();
                    if args.iter().any(|arg| arg == "-encoders") {
                        return Ok(output(true, &format!(" V..... {encoder} NVIDIA\n"), ""));
                    }
                    assert!(args.windows(2).any(|pair| pair[0] == "-c:v" && pair[1] == encoder));
                    Ok(output(true, "frame=3\nprogress=end\n", ""))
                },
                |brand| profile.probe_arguments_for(format, brand).unwrap(),
            ).unwrap();
            assert_eq!(calls, 2);
            assert!(report.usable(GpuBrand::Nvidia));
        }
    }

    #[test]
    fn listing_a_codec_is_not_proof_that_its_hardware_encode_works() {
        use crate::conversion_profiles::ConversionProfileKey;
        use crate::settings::{conversion_controls::LinkedControls, OutputFormat};
        let profile = ConversionProfileKey::from_controls(&LinkedControls::default());
        let report = probe_with_arguments(
            &verified(), AdapterInventory::default(),
            |command| {
                if command.get_args().any(|arg| arg == "-encoders") {
                    Ok(output(true, " V..... av1_nvenc NVIDIA\n", ""))
                } else {
                    Ok(output(false, "", "AV1 unsupported by this hardware"))
                }
            },
            |brand| profile.probe_arguments_for(OutputFormat::Av1, brand).unwrap(),
        ).unwrap();
        assert!(!report.usable(GpuBrand::Nvidia));
    }

    #[test]
    fn nvidia_reference_probe_uses_passthrough_without_legacy_vsync() {
        let mut calls = 0;
        let report = probe_with(&verified(), AdapterInventory::default(), |command| {
            calls += 1;
            let args: Vec<_> = command.get_args()
                .map(|arg| arg.to_string_lossy().into_owned()).collect();
            if args.iter().any(|arg| arg == "-encoders") {
                return Ok(output(true, " V..... h264_nvenc NVIDIA\n", ""));
            }
            assert!(!args.iter().any(|arg| arg == "-vsync"));
            assert!(args.windows(2).any(|pair| pair == ["-fps_mode", "passthrough"]));
            assert!(args.windows(2).any(|pair| pair == ["-preset", "p7"]));
            assert!(args.windows(2).any(|pair| pair == ["-qp", "30"]));
            Ok(output(true, "frame=3\nprogress=end\n", ""))
        }).unwrap();
        assert_eq!(calls, 2);
        assert!(report.usable(GpuBrand::Nvidia));
        assert_eq!(report.conversion_backend(), Some(GpuBrand::Nvidia));
    }
    use crate::process::CapturedOutput;
    use std::path::PathBuf;
    use std::process::ExitStatus;

    fn verified() -> VerifiedFfmpeg {
        let path = std::env::current_exe().unwrap();
        let version = "controlled GPU fixture".to_owned();
        VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode }
    }

    fn output(success: bool, stdout: &str, stderr: &str) -> ProcessOutput {
        #[cfg(windows)]
        let status = {
            use std::os::windows::process::ExitStatusExt;
            ExitStatus::from_raw(if success { 0 } else { 7 })
        };
        #[cfg(not(windows))]
        let status = {
            use std::os::unix::process::ExitStatusExt;
            ExitStatus::from_raw(if success { 0 } else { 7 << 8 })
        };
        ProcessOutput {
            status,
            stdout: CapturedOutput { text: stdout.to_owned(), truncated: false },
            stderr: CapturedOutput { text: stderr.to_owned(), truncated: false },
        }
    }

    #[test]
    fn adapter_identifiers_take_precedence_over_friendly_names() {
        assert_eq!(brand_from_identifier("PCI VEN_10DE", "Intel"), Some(GpuBrand::Nvidia));
        assert_eq!(brand_from_identifier("PCI VEN_1002", "generic"), Some(GpuBrand::Amd));
        assert_eq!(brand_from_identifier("PCI VEN_8086", "generic"), Some(GpuBrand::Intel));
        assert_eq!(brand_from_identifier("", "Microsoft Basic Display Adapter"), None);
    }

    #[test]
    fn listing_requires_exact_video_encoder_tokens() {
        assert!(encoder_in_listing(" V....D h264_nvenc NVIDIA H264", "h264_nvenc"));
        assert!(!encoder_in_listing(" V....D fake_h264_nvenc description", "h264_nvenc"));
        assert!(!encoder_in_listing(" A..... audio description h264_nvenc", "h264_nvenc"));
    }

    #[test]
    fn successful_exit_and_progress_end_without_a_frame_are_not_usable() {
        assert!(matches!(evaluate_probe(Ok(output(true, "progress=end\n", ""))), ProbeResult::Failed(_)));
        assert!(matches!(
            evaluate_probe(Ok(output(false, "frame=3\nprogress=end\n", "driver failed"))),
            ProbeResult::Failed(_),
        ));
        assert!(matches!(
            evaluate_probe(Ok(output(true, "frame=3\nprogress=end\n", ""))),
            ProbeResult::Usable,
        ));
    }

    #[test]
    fn listed_encoders_are_actually_tested_and_failed_devices_are_excluded() {
        let mut calls = 0;
        let report = probe_with(&verified(), AdapterInventory::default(), |command| {
            calls += 1;
            let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
            if calls == 1 {
                assert!(args.contains(&"-encoders".to_owned()));
                return Ok(output(true, " V..... h264_nvenc NVIDIA\n V..... h264_amf AMD\n", ""));
            }
            assert!(args.windows(2).any(|pair| pair == ["-frames:v", "3"]));
            assert!(args.windows(2).any(|pair| pair == ["-f", "null"]));
            if args.contains(&"h264_nvenc".to_owned()) {
                Ok(output(false, "", "no usable device"))
            } else {
                Ok(output(true, "frame=3\nprogress=end\n", ""))
            }
        }).unwrap();
        assert_eq!(calls, 3);
        assert!(!report.usable(GpuBrand::Nvidia));
        assert!(report.usable(GpuBrand::Amd));
        assert!(!report.usable(GpuBrand::Intel));
        assert_eq!(report.conversion_backend(), Some(GpuBrand::Amd));
    }

    #[test]
    fn truncated_lists_and_progress_fail_closed() {
        assert!(probe_with(&verified(), AdapterInventory::default(), |_| {
            let mut listing = output(true, " V..... h264_nvenc NVIDIA", "");
            listing.stdout.truncated = true;
            Ok(listing)
        }).is_err());
        let mut progress = output(true, "frame=3\nprogress=end\n", "");
        progress.stdout.truncated = true;
        assert!(matches!(evaluate_probe(Ok(progress)), ProbeResult::Failed(_)));
    }

    #[test]
    fn preference_is_nvidia_then_amd_then_intel_only_when_usable() {
        let mut report = GpuReport {
            executable: verified(),
            inventory: AdapterInventory::default(),
            encoders: GpuBrand::ALL.into_iter().map(|brand| EncoderProbe {
                brand, result: ProbeResult::Usable,
            }).collect(),
        };
        assert_eq!(report.conversion_backend(), Some(GpuBrand::Nvidia));
        report.encoders.remove(0);
        assert_eq!(report.conversion_backend(), Some(GpuBrand::Amd));
        report.encoders.remove(0);
        assert_eq!(report.conversion_backend(), Some(GpuBrand::Intel));
        report.encoders.clear();
        assert_eq!(report.conversion_backend(), None);
    }

    #[test]
    fn recovered_nvidia_profile_preserves_qp30_and_excludes_bluray_and_fixed_scaling() {
        let args = probe_arguments(GpuBrand::Nvidia);
        let strings: Vec<_> = args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
        assert!(strings.windows(2).any(|pair| pair == ["-preset", "p7"]));
        assert!(strings.windows(2).any(|pair| pair == ["-qp", "30"]));
        assert!(strings.windows(2).any(|pair| pair == ["-fps_mode", "passthrough"]));
        assert!(!strings.iter().any(|arg| arg == "-vsync"));
        assert!(strings.windows(2).any(|pair| pair == ["-rc-lookahead", "36"]));
        assert!(strings.windows(2).any(|pair| pair == ["-spatial-aq", "1"]));
        assert!(!strings.iter().any(|arg| arg.contains("bluray") || arg.contains("iw*.5")));
        let filter = crate::conversion::cuda_resolution_filter(crate::settings::OutputResolution::P720);
        assert!(strings.windows(2).any(|pair| pair[0] == "-vf" && pair[1] == filter));
        assert!(!strings.iter().any(|arg| arg == "p4"));
        let amd = probe_arguments(GpuBrand::Amd);
        let intel = probe_arguments(GpuBrand::Intel);
        assert!(amd.contains(&OsString::from("-qp_i")));
        assert!(!intel.contains(&OsString::from("-qp_i")));
        assert!(intel.contains(&OsString::from("-global_quality")));
        assert!(!amd.contains(&OsString::from("-global_quality")));
    }

    #[test]
    fn probe_commands_use_the_verified_executables_timestamp_mode() {
        use crate::ffmpeg_compat::VideoSyncMode;
        for mode in [VideoSyncMode::FpsMode, VideoSyncMode::Vsync] {
            let mut executable = verified();
            executable.video_sync = mode;
            let report = probe_with(&executable, AdapterInventory::default(), |command| {
                let args: Vec<_> = command.get_args()
                    .map(|argument| argument.to_string_lossy().into_owned()).collect();
                if args.iter().any(|argument| argument == "-encoders") {
                    return Ok(output(true, " V..... h264_nvenc NVIDIA\n", ""));
                }
                let (option, value) = mode.arguments();
                assert!(args.windows(2).any(|pair| pair[0] == option && pair[1] == value));
                let other = if mode == VideoSyncMode::FpsMode { "-vsync" } else { "-fps_mode" };
                assert!(!args.iter().any(|argument| argument == other));
                Ok(output(true, "frame=3\nprogress=end\n", ""))
            }).unwrap();
            assert!(report.usable(GpuBrand::Nvidia));
            assert_eq!(report.executable.video_sync, mode);
        }
    }

    #[test]
    fn unknown_inventory_does_not_claim_a_missing_gpu() {
        let report = GpuReport {
            executable: verified(),
            inventory: AdapterInventory { uncertain: true, ..Default::default() },
            encoders: Vec::new(),
        };
        assert!(report.summary().contains("inconclusive"));
        assert!(!report.summary().contains("GPU not found"));
    }

    #[test]
    fn relative_executables_are_rejected_before_running_any_command() {
        let path = PathBuf::from("relative.exe");
        let version = "fixture".to_owned();
        let executable = VerifiedFfmpeg { path, version, video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode };
        assert!(probe_with(&executable, AdapterInventory::default(), |_| {
            panic!("Relative executable must never run");
        }).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn supplied_ffmpeg_gpu_probes_report_bounded_explicit_outcomes() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize().unwrap();
        let mut command = Command::new(&path);
        command.arg("-version");
        // Executable validation uses sixty seconds; the legacy GPU probe
        // budget is unrelated to this preliminary version query.
        let output = run_bounded(command, std::time::Duration::from_secs(60)).unwrap();
        assert!(output.status.success());
        assert!(output.stdout.text.to_ascii_lowercase().contains("ffmpeg version"));
        let version = output.stdout.text.lines().next().unwrap().to_owned();
        let video_sync = crate::ffmpeg_compat::detect_video_sync(&path).unwrap();
        let executable = VerifiedFfmpeg { path, version, video_sync };
        // Exercise the same codec-aware route as current GUI discovery, rather
        // than the separate legacy API's eight-second command budget.
        let report = crate::conversion_profiles::probe_codec(
            &executable, crate::settings::OutputFormat::H264,
        ).unwrap();
        assert_eq!(report.encoders.len(), 3);
        for probe in report.encoders {
            if let ProbeResult::Failed(error) = probe.result {
                assert!(error.chars().count() <= 2048);
            }
        }
        // No assertion that this machine has any particular hardware encoder.
    }
}