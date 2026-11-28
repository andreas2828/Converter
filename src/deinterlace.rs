use std::ffi::{OsStr, OsString};
use std::process::Command;
use std::time::Duration;

use crate::ffmpeg::VerifiedFfmpeg;
use crate::source_preparation::PreparedSource;
use crate::source_inspection::{FieldOrder, Inspection, SourceKind};
use std::path::Path;
use crate::process::run_bounded_cancellable;

/// Automatic conversion uses conservative detection and validated BWDIF routes.
/// Fixed-route variants remain available to internal processing/contract tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Method {
    BwdifCuda,
    #[default]
    AutoBwdif,
    VulkanNvidia,
    Qsv,
    VulkanIntel,
    VulkanAmd,
    Bwdif,
}

const AUTO_METHODS: [Method; 4] = [
    Method::VulkanNvidia, Method::VulkanAmd, Method::VulkanIntel, Method::Bwdif,
];

impl Method {
    fn name(self) -> &'static str {
        match self {
            Self::AutoBwdif => "Automatic BWDIF",
            Self::VulkanNvidia => "NVIDIA bwdif_vulkan",
            Self::BwdifCuda => "NVIDIA bwdif_cuda",
            Self::Qsv => "Intel deinterlace_qsv",
            Self::VulkanIntel => "Intel bwdif_vulkan",
            Self::VulkanAmd => "AMD bwdif_vulkan",
            Self::Bwdif => "CPU bwdif",
        }
    }

    fn device(self) -> Option<&'static str> {
        match self {
            Self::Qsv => Some("qsv=converter_deinterlace"),
            // FFmpeg selects a physical Vulkan device by its name substring.
            // Do not default to device zero, which could select another vendor.
            Self::VulkanNvidia => Some("vulkan=converter_deinterlace:NVIDIA"),
            Self::VulkanIntel => Some("vulkan=converter_deinterlace:Intel"),
            Self::VulkanAmd => Some("vulkan=converter_deinterlace:AMD"),
            _ => None,
        }
    }

    fn graph(self) -> Result<&'static str, String> {
        match self {
            Self::Bwdif => Ok(
                "format=yuv420p,bwdif=mode=send_field:parity=tff:deint=all,setfield=mode=prog",
            ),
            Self::BwdifCuda => Ok(
                "format=nv12,hwupload_cuda,bwdif_cuda=mode=send_field:parity=tff:deint=all,hwdownload,format=nv12,setfield=mode=prog",
            ),
            // QSV consumes the frame's field flags rather than a parity option.
            // Explicitly mark TFF before uploading; do not trust input metadata.
            Self::Qsv => Ok(
                "format=nv12,setfield=mode=tff,hwupload=extra_hw_frames=16,deinterlace_qsv=mode=advanced,hwdownload,format=nv12,setfield=mode=prog",
            ),
            Self::VulkanNvidia | Self::VulkanIntel | Self::VulkanAmd => Ok(
                "format=yuv420p,hwupload,bwdif_vulkan=mode=send_field:parity=tff:deint=all,hwdownload,format=yuv420p,setfield=mode=prog",
            ),
            Self::AutoBwdif => Err("Automatic BWDIF requires backend selection before filter composition".to_owned()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Proof {
    executable: VerifiedFfmpeg,
    method: Method,
    field: FieldOrder,
    frame_selective: bool,
}

pub(crate) fn prepare(
    executable: &VerifiedFfmpeg, method: Method, cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    let proof = verify_support(executable, method, FieldOrder::TopFirst, cancelled)?;
    prepared(
        proof, "Forced ",
        "User-selected TFF comparison; automatic classification was bypassed, not a detector verdict.",
    )
}

fn prepared(proof: Proof, prefix: &str, evidence: &str) -> Result<PreparedSource, String> {
    let order = match proof.field {
        FieldOrder::TopFirst => "top-first",
        FieldOrder::BottomFirst => "bottom-first",
    };
    Ok(PreparedSource::alternative(
        format!("{prefix}{} double-rate {order}; selected encoder retained", proof.method.name()),
        format!(
            "{evidence}\nFour-to-eight-frame selected-executable support probe passed. Filter: {}. Deinterlacing precedes Repair/resizing; GPU frames are downloaded for the existing software pipeline. Encoder selection is independent; encoder fallback retains this deinterlacer. No NNEDI weights or installation required.",
            proof.graph()?,
        ),
        proof,
    ))
}

fn bounded_failure(error: &str) -> String {
    let mut characters = error.chars().map(|ch| if ch.is_control() { ' ' } else { ch });
    let mut text: String = characters.by_ref().take(512).collect();
    if characters.next().is_some() { text.push_str(" [truncated]"); }
    text
}

fn automatic_with<F>(
    inspection: &Inspection, forced: Option<FieldOrder>, cancelled: &dyn Fn() -> bool,
    mut attempt: F,
) -> Result<PreparedSource, String>
where
    F: FnMut(Method, FieldOrder) -> Result<Proof, String>,
{
    if cancelled() { return Err("Automatic BWDIF preparation cancelled".to_owned()); }
    let (field, evidence) = match forced {
        Some(field) => (field, "Explicit user field-order override; automatic classification bypassed, not a detector verdict.".to_owned()),
        None => match inspection.kind {
            SourceKind::Interlaced(field) => (field, inspection.description()),
            // Mixed evidence does not establish interlacing or a field order.
            // Only an explicit user override may force processing in that case.
            _ => return Ok(PreparedSource::unchanged(inspection)),
        },
    };
    let mut route = String::new();
    for method in AUTO_METHODS {
        if cancelled() { return Err("Automatic BWDIF preparation cancelled".to_owned()); }
        match attempt(method, field) {
            Ok(proof) => {
                if cancelled() { return Err("Automatic BWDIF preparation cancelled".to_owned()); }
                if proof.method != method || proof.field != field {
                    return Err("Automatic BWDIF probe returned mismatched method/field-order evidence".to_owned());
                }
                route.push_str(&format!("Selected {} after successful double-rate processing validation.", method.name()));
                return prepared(proof, "Automatic BWDIF: ", &format!("{evidence}\n{route}"));
            }
            Err(error) => {
                if cancelled() { return Err("Automatic BWDIF preparation cancelled".to_owned()); }
                route.push_str(&format!("{} unavailable: {}\n", method.name(), bounded_failure(&error)));
            }
        }
    }
    Err(format!("Automatic BWDIF exhausted NVIDIA Vulkan, AMD Vulkan, Intel Vulkan, and CPU without a usable double-rate route.\n{route}"))
}

pub(crate) fn prepare_automatic(
    executable: &VerifiedFfmpeg, input: &Path, forced: Option<FieldOrder>,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    if cancelled() { return Err("Automatic BWDIF preparation cancelled".to_owned()); }
    let inspection = if forced.is_some() {
        Inspection { kind: SourceKind::Inconclusive, samples: Vec::new() }
    } else {
        crate::source_inspection::inspect(executable, input, cancelled)?
    };
    automatic_with(&inspection, forced, cancelled, |method, field| {
        verify_support(executable, method, field, cancelled)
    })
}

fn selective_with<F>(
    inspection: &Inspection, cancelled: &dyn Fn() -> bool, mut attempt: F,
) -> Result<PreparedSource, String>
where
    F: FnMut(Method) -> Result<Proof, String>,
{
    if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
    let interlaced_evidence = matches!(inspection.kind, SourceKind::Interlaced(_))
        || inspection.samples.iter().any(|sample| {
            (sample.single.top > 0 && sample.multiple.top > 0)
                || (sample.single.bottom > 0 && sample.multiple.bottom > 0)
        });
    if inspection.kind == SourceKind::TelecineSuspected || !interlaced_evidence {
        return Ok(PreparedSource::unchanged(inspection));
    }
    let mut route = String::new();
    for method in AUTO_METHODS {
        if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
        match attempt(method) {
            Ok(proof) => {
                if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
                if proof.method != method || !proof.frame_selective {
                    return Err("Frame-selective BWDIF returned mismatched processing proof".to_owned());
                }
                route.push_str(&format!(
                    "Selected {} after successful frame-selective processing validation.", method.name(),
                ));
                let order = match inspection.kind {
                    SourceKind::Interlaced(FieldOrder::TopFirst) => "top-first sample evidence",
                    SourceKind::Interlaced(FieldOrder::BottomFirst) => "bottom-first sample evidence",
                    _ => "partial or conflicting sample evidence",
                };
                return Ok(PreparedSource::alternative(
                    format!(
                        "Automatic BWDIF (frame-selective): {}; {order}; confirmed frames doubled, other frames retained; selected encoder retained",
                        method.name(),
                    ),
                    format!(
                        "{}\n{route}\nFrame-selective processing runs content-based idet on every decoded frame. Only agreeing single/multiple TFF or BFF evidence without a repeated-field indication selects the corresponding BWDIF output. Progressive, undetermined, conflicting, and repeated-field frames retain their original pixels and timestamps. An undetermined frame never inherits permission from a previous interlaced verdict. The output can have variable frame intervals; no uniform doubled rate is claimed. Potential telecine remains conservatively unchanged. The same graph is retained through encoder attempts and stabilization passes. No NNEDI weights or installation required.",
                        inspection.description(),
                    ),
                    proof,
                ));
            }
            Err(error) => {
                if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
                route.push_str(&format!("{} unavailable: {}\n", method.name(), bounded_failure(&error)));
            }
        }
    }
    Err(format!(
        "Frame-selective BWDIF exhausted NVIDIA Vulkan, AMD Vulkan, Intel Vulkan, and CPU without a usable route.\n{route}"
    ))
}

pub(crate) fn prepare_frame_selective(
    executable: &VerifiedFfmpeg, input: &Path, cancelled: &dyn Fn() -> bool,
) -> Result<PreparedSource, String> {
    if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
    let inspection = crate::source_inspection::inspect(executable, input, cancelled)?;
    selective_with(&inspection, cancelled, |method| {
        verify_frame_support(executable, method, cancelled)
    })
}

fn verify_frame_support(
    executable: &VerifiedFfmpeg, method: Method, cancelled: &dyn Fn() -> bool,
) -> Result<Proof, String> {
    if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
    let proof = Proof {
        executable: executable.clone(), method, field: FieldOrder::TopFirst,
        frame_selective: true,
    };
    let original: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-filter_threads", "1", "-threads", "1", "-progress", "pipe:1",
        "-f", "lavfi", "-i", "testsrc2=size=128x128:rate=25:duration=0.16",
        "-an", "-sn", "-dn", "-vf", "null",
        "-fps_mode", "passthrough", "-f", "null", "-",
    ].into_iter().map(OsString::from).collect();
    let mut arguments = proof.arguments(&original)?;
    let index = arguments.iter().position(|arg| arg == "-vf").unwrap() + 1;
    let top = method.graph()?;
    let bottom = top.replace("parity=tff", "parity=bff")
        .replace("setfield=mode=tff", "setfield=mode=bff");
    arguments[index] = OsString::from(format!(
        "{},null",
        crate::source_preparation::frame_selective::graph(
            top, &bottom,
            &crate::source_preparation::frame_selective::readiness_detector(),
        ),
    ));
    let output = run_bounded_cancellable(
        executable.conversion_command(&arguments), Duration::from_secs(30), cancelled,
    ).map_err(|error| format!("{} frame-selective readiness: {error}", method.name()))?;
    if cancelled() { return Err("Frame-selective BWDIF preparation cancelled".to_owned()); }
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
        return Err(format!(
            "{} frame-selective processing failed: {}",
            method.name(), output.stderr.text.chars().take(3072).collect::<String>(),
        ));
    }
    let mut progress = crate::conversion::ProgressSnapshot::default();
    for line in output.stdout.text.lines() { progress.apply_line(line); }
    if !progress.stream_finished || progress.frame != Some(8) {
        return Err(format!(
            "{} frame-selective readiness did not produce eight frames from four tagged input frames covering both field orders",
            method.name(),
        ));
    }
    Ok(proof)
}

impl Proof {
    fn graph(&self) -> Result<String, String> {
        let graph = self.method.graph()?;
        if self.frame_selective {
            let bottom = graph.replace("parity=tff", "parity=bff")
                .replace("setfield=mode=tff", "setfield=mode=bff");
            return Ok(crate::source_preparation::frame_selective::graph(
                graph, &bottom, "idet",
            ));
        }
        Ok(match self.field {
            FieldOrder::TopFirst => graph.to_owned(),
            FieldOrder::BottomFirst => graph
                .replace("parity=tff", "parity=bff")
                .replace("setfield=mode=tff", "setfield=mode=bff"),
        })
    }
    pub(crate) fn arguments(&self, original: &[OsString]) -> Result<Vec<OsString>, String> {
        let graph = self.graph()?;
        if original.iter().any(|arg| arg == "-r") {
            return Err("Double-rate deinterlacing refuses a frame-rate override".to_owned());
        }
        if original.iter().any(|arg| {
            arg == "-init_hw_device" || arg == "-filter_hw_device"
                || arg == "-hwaccel" || arg == "-hwaccel_output_format"
        }) {
            return Err("Comparison deinterlacing refuses conflicting hardware-device configuration".to_owned());
        }
        let indices: Vec<_> = original.iter().enumerate()
            .filter(|(_, arg)| *arg == OsStr::new("-vf"))
            .map(|(index, _)| index).collect();
        if indices.len() != 1 {
            return Err("Comparison deinterlacing requires exactly one conversion filter chain".to_owned());
        }
        let index = indices[0] + 1;
        let previous = original.get(index).and_then(|arg| arg.to_str())
            .filter(|value| !value.is_empty())
            .ok_or("Comparison deinterlacing filter chain is missing or not UTF-8")?;
        if ["nnedi=", "bwdif=", "bwdif_cuda=", "bwdif_vulkan=", "deinterlace_qsv=", "yadif="]
            .iter().any(|filter| previous.contains(filter))
        {
            return Err("Refusing a second deinterlace pass".to_owned());
        }
        let timing: Vec<_> = original.windows(2).filter(|pair| {
            pair[0] == "-fps_mode" || pair[0] == "-vsync"
        }).collect();
        if timing.len() > 1 || timing.iter().any(|pair| {
            !((pair[0] == "-fps_mode" && pair[1] == "passthrough")
                || (pair[0] == "-vsync" && pair[1] == "0"))
        }) {
            return Err("Double-rate deinterlacing requires passthrough timing".to_owned());
        }
        let mut arguments = original.to_vec();
        arguments[index] = OsString::from(format!("{graph},{previous}"));
        if timing.is_empty() {
            let position = arguments.len().checked_sub(1)
                .ok_or("Comparison deinterlacing output path is missing")?;
            arguments.splice(position..position,
                ["-fps_mode", "passthrough"].into_iter().map(OsString::from));
        }
        if let Some(device) = self.method.device() {
            arguments.splice(0..0, [
                "-init_hw_device", device,
                "-filter_hw_device", "converter_deinterlace",
            ].into_iter().map(OsString::from));
        }
        Ok(arguments)
    }

    pub(crate) fn apply(&self, command: Command) -> Result<Command, String> {
        if command.get_program() != self.executable.path.as_os_str() {
            return Err("Deinterlacer support proof does not match the selected executable".to_owned());
        }
        let original: Vec<_> = command.get_args().map(OsString::from).collect();
        let arguments = self.arguments(&original)?;
        let mut adapted = self.executable.conversion_command(&arguments);
        if let Some(directory) = command.get_current_dir() {
            adapted.current_dir(directory);
        }
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                adapted.env(key, value);
            } else {
                adapted.env_remove(key);
            }
        }
        Ok(adapted)
    }
}

fn verify_support(
    executable: &VerifiedFfmpeg, method: Method, field: FieldOrder,
    cancelled: &dyn Fn() -> bool,
) -> Result<Proof, String> {
    if cancelled() { return Err("Deinterlacer preparation cancelled".to_owned()); }
    let proof = Proof { executable: executable.clone(), method, field, frame_selective: false };
    // Four generated input frames must become eight output frames. This tests
    // actual processing/device initialization, not merely a listed filter name.
    // No media files, NNEDI weights, downloads, or persistent resources are used.
    let original: Vec<OsString> = [
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
        "-filter_threads", "1", "-progress", "pipe:1",
        "-f", "lavfi", "-i", "testsrc2=size=128x128:rate=25:duration=0.16",
        "-an", "-sn", "-dn", "-vf", "null",
        "-fps_mode", "passthrough", "-f", "null", "-",
    ].into_iter().map(OsString::from).collect();
    let command = proof.apply(executable.conversion_command(&original))?;
    let output = run_bounded_cancellable(command, Duration::from_secs(30), cancelled)
        .map_err(|error| format!("{} support validation: {error}", method.name()))?;
    if cancelled() { return Err("Deinterlacer preparation cancelled".to_owned()); }
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
        return Err(format!(
            "{} TFF support validation failed. Matching hardware, driver, and selected FFmpeg support are required for GPU filters. No other deinterlacer was substituted. {}",
            method.name(), output.stderr.text.chars().take(3072).collect::<String>(),
        ));
    }
    let mut progress = crate::conversion::ProgressSnapshot::default();
    for line in output.stdout.text.lines() { progress.apply_line(line); }
    if !progress.stream_finished || progress.frame != Some(8) {
        return Err(format!(
            "{} TFF support probe did not produce eight frames from four inputs; no substitute was used",
            method.name(),
        ));
    }
    Ok(proof)
}

#[cfg(test)]
mod tests {
    #[test]
    fn partial_letterman_evidence_selects_frame_processing_instead_of_skipping_the_clip() {
        use crate::source_inspection::{FrameCounts, Sample};
        let counts = |top, undetermined| FrameCounts {
            top, bottom: 0, progressive: 0, undetermined,
        };
        let inspection = Inspection::from_samples(vec![
            Sample {
                offset: Duration::ZERO, single: counts(169, 12),
                multiple: counts(181, 0), repeated: [181, 0, 0],
            },
            Sample {
                offset: Duration::from_millis(29695), single: counts(161, 20),
                multiple: counts(181, 0), repeated: [181, 0, 0],
            },
            Sample {
                offset: Duration::from_millis(49390), single: counts(144, 37),
                multiple: counts(146, 35), repeated: [181, 0, 0],
            },
        ]);
        assert_eq!(inspection.kind, SourceKind::Inconclusive);
        let mut calls = Vec::new();
        let source = selective_with(&inspection, &|| false, |method| {
            calls.push(method);
            if method != Method::Bwdif { return Err("controlled unavailable GPU".to_owned()); }
            let mut proof = proof(method);
            proof.frame_selective = true;
            Ok(proof)
        }).unwrap();
        assert_eq!(calls, AUTO_METHODS);
        assert!(source.summary().contains("frame-selective"));
        let arguments = source.arguments(&original()).unwrap();
        let filter = arguments.iter().position(|arg| arg == "-vf").unwrap() + 1;
        let graph = arguments[filter].to_str().unwrap();
        assert!(graph.contains("idet,split=6"));
        assert!(graph.contains("parity=tff") && graph.contains("parity=bff"));
        assert!(arguments.iter().any(|arg| arg == "h264_nvenc"));
        assert!(arguments.iter().any(|arg| arg == "libopus"));
        assert!(!arguments.iter().any(|arg| arg == "-r"));
    }

    #[test]
    fn selective_mode_preserves_telecine_and_sources_without_interlaced_content_evidence() {
        for kind in [
            SourceKind::Progressive, SourceKind::Mixed,
            SourceKind::Inconclusive, SourceKind::TelecineSuspected,
        ] {
            let source = selective_with(&inspection(kind), &|| false, |_| {
                panic!("No interlaced content evidence must not start processing probes")
            }).unwrap();
            assert_eq!(source.arguments(&original()).unwrap(), original());
        }
    }

    #[test]
    fn selective_cancellation_stops_the_candidate_chain_and_rejects_wrong_proofs() {
        let cancelled = std::cell::Cell::new(false);
        let mut calls = 0;
        let input = inspection(SourceKind::Interlaced(FieldOrder::TopFirst));
        let error = selective_with(&input, &|| cancelled.get(), |_| {
            calls += 1;
            cancelled.set(true);
            Err("controlled GPU failure".to_owned())
        }).unwrap_err();
        assert!(error.contains("cancelled"));
        assert_eq!(calls, 1);
        let error = selective_with(&input, &|| false, |method| {
            Ok(proof(method))
        }).unwrap_err();
        assert!(error.contains("mismatched"));
    }

    #[test]
    fn mixed_sources_still_honor_an_explicit_tff_override_without_reclassification() {
        let source = automatic_with(
            &inspection(SourceKind::Mixed), Some(FieldOrder::TopFirst), &|| false,
            |method, field| {
                assert_eq!(method, Method::VulkanNvidia);
                assert_eq!(field, FieldOrder::TopFirst);
                Ok(proof(method))
            },
        ).unwrap();
        let arguments = source.arguments(&original()).unwrap();
        assert!(arguments.iter().any(|arg| arg.to_str().is_some_and(|text| {
            text.contains("bwdif_vulkan=mode=send_field:parity=tff:deint=all")
        })));
        assert!(source.details().contains("Explicit user field-order override"));
        assert!(!source.details().contains("assuming TFF"));
        source.cleanup().unwrap();
    }
    fn inspection(kind: SourceKind) -> Inspection {
        Inspection { kind, samples: Vec::new() }
    }

    #[test]
    fn automatic_priority_is_all_bwdif_and_stops_at_the_first_validated_route() {
        assert_eq!(AUTO_METHODS, [
            Method::VulkanNvidia, Method::VulkanAmd, Method::VulkanIntel, Method::Bwdif,
        ]);
        for successful_index in 0..AUTO_METHODS.len() {
            let mut attempts = Vec::new();
            let source = automatic_with(
                &inspection(SourceKind::Interlaced(FieldOrder::TopFirst)), None, &|| false,
                |method, field| {
                    attempts.push((method, field));
                    if method == AUTO_METHODS[successful_index] { Ok(proof(method)) }
                    else { Err("controlled unavailable route".to_owned()) }
                },
            ).unwrap();
            assert_eq!(attempts.len(), successful_index + 1);
            for (index, (method, field)) in attempts.iter().enumerate() {
                assert_eq!(*method, AUTO_METHODS[index]);
                assert_eq!(*field, FieldOrder::TopFirst);
            }
            assert!(source.summary().contains(AUTO_METHODS[successful_index].name()));
            assert!(source.summary().contains("Automatic BWDIF"));
            for method in AUTO_METHODS.iter().take(successful_index) {
                assert!(source.details().contains(&format!("{} unavailable:", method.name())));
            }
            let arguments = source.arguments(&original()).unwrap();
            assert!(arguments.iter().any(|arg| arg == "h264_nvenc"));
            assert!(arguments.iter().any(|arg| arg == "libopus"));
            source.cleanup().unwrap();
        }
    }

    #[test]
    fn detected_top_and_bottom_field_orders_are_preserved_through_gpu_fallback() {
        for (kind, expected_field) in [
            (SourceKind::Interlaced(FieldOrder::TopFirst), FieldOrder::TopFirst),
            (SourceKind::Interlaced(FieldOrder::BottomFirst), FieldOrder::BottomFirst),
        ] {
            let source = automatic_with(&inspection(kind), None, &|| false, |method, field| {
                assert_eq!(field, expected_field);
                if method != Method::Bwdif { return Err("controlled GPU failure".to_owned()); }
                let mut proof = proof(method);
                proof.field = field;
                Ok(proof)
            }).unwrap();
            let arguments = source.arguments(&original()).unwrap();
            let position = arguments.iter().position(|arg| arg == "-vf").unwrap() + 1;
            let graph = arguments[position].to_str().unwrap();
            assert!(graph.contains(if expected_field == FieldOrder::TopFirst {
                "parity=tff"
            } else { "parity=bff" }));
            assert!(!source.details().contains("assuming TFF"));
            assert!(!source.details().contains("nnedi="));
        }
    }

    #[test]
    fn progressive_mixed_telecine_and_inconclusive_never_probe_or_double_in_automatic_mode() {
        for kind in [SourceKind::Progressive, SourceKind::Mixed, SourceKind::TelecineSuspected, SourceKind::Inconclusive] {
            let source = automatic_with(&inspection(kind), None, &|| false, |_, _| {
                panic!("Unchanged material must not start a deinterlacer probe")
            }).unwrap();
            assert_eq!(source.arguments(&original()).unwrap(), original());
            if kind == SourceKind::Mixed {
                assert!(source.summary().contains("Not deinterlaced"));
                assert!(source.summary().contains("mixed/conflicting"));
                assert!(!source.details().contains("assuming TFF"));
            }
            source.cleanup().unwrap();
        }
    }

    #[test]
    fn cancellation_after_a_failed_gpu_never_starts_the_next_candidate() {
        let cancelled = std::cell::Cell::new(false);
        let mut attempts = 0;
        let result = automatic_with(
            &inspection(SourceKind::Interlaced(FieldOrder::TopFirst)), None, &|| cancelled.get(), |_, _| {
                attempts += 1;
                cancelled.set(true);
                Err("controlled device loss".to_owned())
            },
        );
        assert!(result.unwrap_err().contains("cancelled"));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn all_candidate_failures_are_bounded_and_cpu_failure_is_not_hidden() {
        let mut attempts = Vec::new();
        let result = automatic_with(&inspection(SourceKind::Interlaced(FieldOrder::TopFirst)), None, &|| false, |method, _| {
            attempts.push(method);
            Err("device failure\n".repeat(1000))
        });
        let error = result.unwrap_err();
        assert_eq!(attempts, AUTO_METHODS);
        for method in AUTO_METHODS {
            assert!(error.contains(&format!("{} unavailable:", method.name())));
        }
        assert!(error.contains("[truncated]"));
        assert!(error.len() < 4096);
    }

    #[test]
    fn automatic_forced_field_order_and_vulkan_bff_arguments_are_preserved() {
        let source = automatic_with(
            &inspection(SourceKind::Inconclusive), Some(FieldOrder::BottomFirst), &|| false,
            |method, field| {
                assert_eq!(method, Method::VulkanNvidia);
                let mut proof = proof(method);
                proof.field = field;
                Ok(proof)
            },
        ).unwrap();
        let arguments = source.arguments(&original()).unwrap();
        assert_eq!(arguments[1], "vulkan=converter_deinterlace:NVIDIA");
        assert!(arguments.iter().any(|arg| arg.to_str().is_some_and(|text| {
            text.contains("bwdif_vulkan=mode=send_field:parity=bff:deint=all")
        })));
        assert!(source.details().contains("Explicit user field-order override"));
        assert!(!source.details().contains("Mixed detection"));
    }
    use super::*;
    use crate::ffmpeg_compat::VideoSyncMode;

    const COMPARISONS: [Method; 6] = [
        Method::VulkanNvidia,
        Method::Bwdif, Method::BwdifCuda, Method::Qsv,
        Method::VulkanIntel, Method::VulkanAmd,
    ];

    fn proof(method: Method) -> Proof {
        let path = std::env::current_exe().unwrap();
        Proof {
            executable: VerifiedFfmpeg {
                path,
                version: "argument contract only, not operational GPU proof".to_owned(),
                video_sync: VideoSyncMode::FpsMode,
            },
            method,
            field: FieldOrder::TopFirst,
            frame_selective: false,
        }
    }

    fn original() -> Vec<OsString> {
        [
            "-i", "source.mov", "-map", "0:V:0", "-vf",
            "hqdn3d=2,scale=128:128", "-c:v", "h264_nvenc",
            "-c:a", "libopus", "-fps_mode", "passthrough", "output.mp4",
        ].into_iter().map(OsString::from).collect()
    }

    #[test]
    fn forced_comparisons_are_double_rate_tff_and_return_software_frames() {
        let cpu = Method::Bwdif.graph().unwrap();
        assert!(cpu.contains("bwdif=mode=send_field:parity=tff:deint=all"));
        let cuda = Method::BwdifCuda.graph().unwrap();
        assert!(cuda.contains("bwdif_cuda=mode=send_field:parity=tff:deint=all"));
        assert!(cuda.contains("hwupload_cuda"));
        assert!(cuda.contains("hwdownload,format=nv12"));
        let qsv = Method::Qsv.graph().unwrap();
        assert!(qsv.contains("setfield=mode=tff,hwupload="));
        assert!(qsv.contains("deinterlace_qsv=mode=advanced,hwdownload"));
        assert!(qsv.contains("hwdownload,format=nv12"));
        assert!(qsv.contains("hwupload=extra_hw_frames=16,"));
        assert!(!qsv.contains("extra_hw_frames=64"));
        for method in [Method::VulkanIntel, Method::VulkanAmd] {
            let graph = method.graph().unwrap();
            assert!(graph.contains("bwdif_vulkan=mode=send_field:parity=tff:deint=all"));
            assert!(graph.starts_with("format=yuv420p,hwupload,"));
            assert!(graph.contains("hwdownload,format=yuv420p,"));
        }
        assert_eq!(Method::VulkanIntel.device(), Some("vulkan=converter_deinterlace:Intel"));
        assert_eq!(Method::VulkanAmd.device(), Some("vulkan=converter_deinterlace:AMD"));
        for method in COMPARISONS {
            assert!(method.graph().unwrap().ends_with("setfield=mode=prog"));
        }
        assert!(Method::AutoBwdif.graph().is_err());
    }

    #[test]
    fn composition_preserves_encoder_audio_paths_and_upstream_filter_order() {
        for method in COMPARISONS {
            let proof = proof(method);
            let input = original();
            let result = proof.arguments(&input).unwrap();
            let position = result.iter().position(|arg| arg == "-vf").unwrap();
            let graph = result[position + 1].to_str().unwrap();
            assert_eq!(graph, format!("{},hqdn3d=2,scale=128:128", method.graph().unwrap()));
            for token in ["source.mov", "h264_nvenc", "libopus", "output.mp4"] {
                assert_eq!(result.iter().filter(|arg| *arg == token).count(), 1);
            }
            assert_eq!(result.last(), input.last());
            assert_eq!(result.iter().filter(|arg| *arg == "-fps_mode").count(), 1);
            if let Some(device) = method.device() {
                assert_eq!(result[0], "-init_hw_device");
                assert_eq!(result[1], device);
                assert_eq!(result[2], "-filter_hw_device");
                assert_eq!(result[3], "converter_deinterlace");
            } else {
                assert!(!result.iter().any(|arg| arg == "-init_hw_device"));
            }
        }
    }

    #[test]
    fn conflicts_duplicate_deinterlacing_and_non_passthrough_timing_are_errors() {
        for method in COMPARISONS {
            let proof = proof(method);
            for extra in ["-r", "-init_hw_device", "-filter_hw_device", "-hwaccel"] {
                let mut input = original();
                input.insert(0, OsString::from(extra));
                assert!(proof.arguments(&input).is_err());
            }
            let mut input = original();
            let index = input.iter().position(|arg| arg == "-vf").unwrap() + 1;
            input[index] = OsString::from("bwdif=parity=tff");
            assert!(proof.arguments(&input).is_err());
            input[index] = OsString::from("null");
            let index = input.iter().position(|arg| arg == "-fps_mode").unwrap() + 1;
            input[index] = OsString::from("cfr");
            assert!(proof.arguments(&input).is_err());
            assert!(proof.apply(Command::new("wrong-executable")).is_err());
        }
    }

    #[test]
    fn cancelled_preparation_does_not_start_a_probe_or_extract_weights() {
        for method in COMPARISONS {
            let proof = proof(method);
            assert!(prepare(&proof.executable, method, &|| true)
                .unwrap_err().contains("cancelled"));
        }
    }

    #[test]
    fn selections_are_snapshotted_and_alternatives_require_forced_tff() {
        use crate::source_inspection::FieldOrder;
        let mut settings = crate::settings::ConversionSettings::default();
        assert_eq!(settings.repair.forced_deinterlacer, Method::AutoBwdif);
        for method in COMPARISONS {
            settings.repair.forced_deinterlacer = method;
            settings.repair.deinterlace_override = Some(FieldOrder::TopFirst);
            assert!(settings.repair.validate().is_ok());
            let snapshot = settings.clone();
            settings.repair.forced_deinterlacer = Method::AutoBwdif;
            settings.repair.deinterlace_override = None;
            assert_eq!(snapshot.repair.forced_deinterlacer, method);
            assert_eq!(snapshot.repair.deinterlace_override, Some(FieldOrder::TopFirst));
            let mut invalid = snapshot.repair;
            invalid.deinterlace_override = None;
            assert!(invalid.validate().is_err());
            invalid.deinterlace_override = Some(FieldOrder::BottomFirst);
            assert!(invalid.validate().is_err());
        }
    }
}