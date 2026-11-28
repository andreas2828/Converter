use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::ffmpeg::VerifiedFfmpeg;
use crate::process::{run_bounded_cancellable, ProcessOutput};

const SAMPLE_FRAMES: u32 = 180;
const MAX_COUNT: u32 = SAMPLE_FRAMES + 2;
const SAMPLE_TIMEOUT: Duration = Duration::from_secs(30);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldOrder {
    TopFirst,
    BottomFirst,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceKind {
    Progressive,
    Interlaced(FieldOrder),
    Mixed,
    TelecineSuspected,
    Inconclusive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameCounts {
    pub top: u32,
    pub bottom: u32,
    pub progressive: u32,
    pub undetermined: u32,
}

impl FrameCounts {
    fn total(self) -> u32 {
        self.top + self.bottom + self.progressive + self.undetermined
    }

    fn confident(self) -> Option<SourceKind> {
        let total = self.total();
        let determined = total - self.undetermined;
        if total < 8 || determined * 5 < total * 4 {
            return None;
        }
        [
            (self.top, SourceKind::Interlaced(FieldOrder::TopFirst)),
            (self.bottom, SourceKind::Interlaced(FieldOrder::BottomFirst)),
            (self.progressive, SourceKind::Progressive),
        ].into_iter()
            .find(|(count, _)| *count * 100 >= determined * 95)
            .map(|(_, kind)| kind)
    }

    fn has_mixed_evidence(self) -> bool {
        let total = self.total();
        [self.top, self.bottom, self.progressive].into_iter()
            .filter(|count| *count >= 3 && *count * 100 >= total * 5)
            .count() > 1
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sample {
    pub offset: Duration,
    pub single: FrameCounts,
    pub multiple: FrameCounts,
    pub repeated: [u32; 3],
}

impl Sample {
    pub fn classify(&self) -> SourceKind {
        let repeated = self.repeated;
        let repeat_total: u32 = repeated.iter().sum();
        // This is a conservative suspicion, not a cadence/IVTC diagnosis.
        if repeated[1] >= 2 && repeated[2] >= 2
            && (repeated[1] + repeated[2]) * 100 >= repeat_total * 10
            && repeated[0] * 100 >= repeat_total * 20
        {
            return SourceKind::TelecineSuspected;
        }
        match (self.single.confident(), self.multiple.confident()) {
            (Some(a), Some(b)) if a == b => a,
            (Some(_), Some(_)) => SourceKind::Mixed,
            _ if self.single.has_mixed_evidence() || self.multiple.has_mixed_evidence() =>
                SourceKind::Mixed,
            _ => SourceKind::Inconclusive,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Inspection {
    pub kind: SourceKind,
    pub samples: Vec<Sample>,
}

impl Inspection {
    pub fn from_samples(samples: Vec<Sample>) -> Self {
        let mut kinds = samples.iter().map(Sample::classify);
        let first = kinds.next().unwrap_or(SourceKind::Inconclusive);
        let kind = kinds.fold(first, |a, b| {
            if a == SourceKind::TelecineSuspected || b == SourceKind::TelecineSuspected {
                SourceKind::TelecineSuspected
            } else if a == SourceKind::Mixed || b == SourceKind::Mixed {
                SourceKind::Mixed
            } else if a == SourceKind::Inconclusive || b == SourceKind::Inconclusive {
                SourceKind::Inconclusive
            } else if a != b {
                SourceKind::Mixed
            } else {
                a
            }
        });
        Self { kind, samples }
    }

    pub fn description(&self) -> String {
        let label = match self.kind {
            SourceKind::Progressive => "progressive",
            SourceKind::Interlaced(FieldOrder::TopFirst) => "interlaced, top field first",
            SourceKind::Interlaced(FieldOrder::BottomFirst) => "interlaced, bottom field first",
            SourceKind::Mixed => "mixed or conflicting field/progressive evidence",
            SourceKind::TelecineSuspected => "possible telecine/repeated-field cadence",
            SourceKind::Inconclusive => "inconclusive",
        };
        let mut description = format!(
            "Bounded source inspection: {label}; {} sampled window(s). Sampling cannot prove the classification of every frame.",
            self.samples.len(),
        );
        for (index, sample) in self.samples.iter().enumerate() {
            description.push_str(&format!(
                "\nWindow {} at {:.3}s: single TFF={} BFF={} progressive={} undetermined={}; multi TFF={} BFF={} progressive={} undetermined={}; repeated neither={} top={} bottom={}; classification={:?}",
                index + 1, sample.offset.as_secs_f64(),
                sample.single.top, sample.single.bottom,
                sample.single.progressive, sample.single.undetermined,
                sample.multiple.top, sample.multiple.bottom,
                sample.multiple.progressive, sample.multiple.undetermined,
                sample.repeated[0], sample.repeated[1], sample.repeated[2],
                sample.classify(),
            ));
        }
        description
    }
}

fn counts<const N: usize>(text: &str, labels: [&str; N]) -> Result<[u32; N], String> {
    let normalized = text.replace(':', " ");
    let tokens: Vec<_> = normalized.split_whitespace().collect();
    if tokens.len() != N * 2 {
        return Err("Source inspection returned malformed idet counters".to_owned());
    }
    let mut result = [0; N];
    for (index, label) in labels.iter().enumerate() {
        if tokens[index * 2] != *label {
            return Err("Source inspection returned unexpected idet counter labels".to_owned());
        }
        let token = tokens[index * 2 + 1];
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Source inspection returned a non-integer idet counter".to_owned());
        }
        result[index] = token.parse::<u32>()
            .map_err(|_| "Source inspection idet counter overflow".to_owned())?;
        if result[index] > MAX_COUNT {
            return Err("Source inspection exceeded its bounded frame count".to_owned());
        }
    }
    if result.iter().sum::<u32>() > MAX_COUNT {
        return Err("Source inspection exceeded its bounded total frame count".to_owned());
    }
    Ok(result)
}

pub fn parse_sample(text: &str, offset: Duration) -> Result<Sample, String> {
    let mut single = None;
    let mut repeated = None;
    let mut context = None;
    let mut nonempty = None;
    let mut empty = None;
    let mut groups = 0;
    let frame_counts = |values: [u32; 4]| FrameCounts {
        top: values[0], bottom: values[1],
        progressive: values[2], undetermined: values[3],
    };
    for line in text.lines() {
        let Some((prefix, body)) = line.split_once("] ") else { continue; };
        if !(prefix.starts_with("[Parsed_idet_") || prefix.starts_with("[idet @")) {
            continue;
        }
        let body = body.trim_start();
        if let Some(value) = body.strip_prefix("Repeated Fields:") {
            if context.is_some() {
                return Err("Incomplete or duplicate source-inspection context summary".to_owned());
            }
            context = Some(prefix);
            repeated = Some(counts(value, ["Neither", "Top", "Bottom"])?);
        } else if let Some(value) = body.strip_prefix("Single frame detection:") {
            if context != Some(prefix) || single.is_some() {
                return Err("Mismatched or duplicate source-inspection single-frame summary".to_owned());
            }
            single = Some(counts(value, ["TFF", "BFF", "Progressive", "Undetermined"])?);
        } else if let Some(value) = body.strip_prefix("Multi frame detection:") {
            if context != Some(prefix) {
                return Err("Mismatched source-inspection multi-frame context".to_owned());
            }
            let single = frame_counts(single.take().ok_or("Missing idet single-frame summary")?);
            let multiple = frame_counts(counts(value, ["TFF", "BFF", "Progressive", "Undetermined"])?);
            let repeated: [u32; 3] = repeated.take().ok_or("Missing idet repeated-field summary")?;
            context = None;
            if single.total() != multiple.total() || single.total() != repeated.iter().sum::<u32>() {
                return Err("Source inspection returned inconsistent idet sample totals".to_owned());
            }
            groups += 1;
            if groups > 4 {
                return Err("Too many source-inspection context summaries".to_owned());
            }
            let sample = Sample { offset, single, multiple, repeated };
            // A complete zero-frame context supplies no classification evidence.
            // Permit it beside one real context, never merge or overwrite two
            // nonempty contexts, and still validate every counter and triplet.
            if sample.single.total() == 0 {
                empty = Some(sample);
            } else if nonempty.replace(sample).is_some() {
                return Err("Duplicate nonempty source-inspection context summary".to_owned());
            }
        }
    }
    if context.is_some() || single.is_some() || repeated.is_some() {
        return Err("Incomplete source-inspection context summary".to_owned());
    }
    nonempty.or(empty).ok_or_else(|| "Missing complete idet context summary".to_owned())
}

fn checked_sample(output: ProcessOutput, offset: Duration) -> Result<(Sample, Option<Duration>), String> {
    if !output.status.success() {
        return Err(format!(
            "Source inspection failed: {}",
            output.stderr.text.chars().rev().take(2048).collect::<String>()
                .chars().rev().collect::<String>(),
        ));
    }
    if output.stdout.truncated || output.stderr.truncated {
        return Err("Source inspection diagnostics were truncated; no field-order proof established".to_owned());
    }
    let duration = output.stderr.text.lines()
        .find_map(crate::conversion::duration_from_diagnostic);
    let sample = parse_sample(&output.stderr.text, offset).map_err(|error| {
        let summaries = output.stderr.text.lines()
            .filter(|line| line.contains("idet"))
            .collect::<Vec<_>>().join(" | ");
        format!("{error}; bounded idet evidence: {}", summaries.chars().take(4096).collect::<String>())
    })?;
    Ok((sample, duration))
}

/// Called only on a background worker. The selected executable and input are
/// explicit absolute paths. No companion ffprobe, download, or physical capture.
pub fn inspect(
    executable: &VerifiedFfmpeg,
    input: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<Inspection, String> {
    if !executable.path.is_absolute() || !input.is_absolute() {
        return Err("Source inspection requires absolute executable and input paths".to_owned());
    }
    let deadline = Instant::now() + TOTAL_TIMEOUT;
    let sample_at = |offset: Duration| -> Result<(Sample, Option<Duration>), String> {
        let mut arguments: Vec<OsString> = [
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
            "-filter_threads", "1",
        ].into_iter().map(OsString::from).collect();
        if !offset.is_zero() {
            arguments.extend([OsString::from("-ss"), OsString::from(format!("{:.6}", offset.as_secs_f64()))]);
        }
        arguments.extend(["-threads", "1"].into_iter().map(OsString::from));
        arguments.push(OsString::from("-i"));
        arguments.push(input.as_os_str().to_owned());
        arguments.extend([
            "-map", "0:V:0", "-an", "-sn", "-dn", "-vf", "idet",
            "-frames:v", "180", "-fps_mode", "passthrough", "-f", "null", "-",
        ].into_iter().map(OsString::from));
        let timeout = deadline.saturating_duration_since(Instant::now()).min(SAMPLE_TIMEOUT);
        let output = run_bounded_cancellable(
            executable.conversion_command(&arguments), timeout, &cancelled,
        ).map_err(|error| format!("Source inspection: {error}"))?;
        checked_sample(output, offset)
    };
    let (first, duration) = sample_at(Duration::ZERO)?;
    let mut samples = vec![first];
    // Long sources get independent middle/end windows rather than extrapolating
    // their opening alone. Short/unknown-duration sources retain the first sample.
    if let Some(duration) = duration.filter(|duration| duration.as_secs_f64() > 30.0) {
        for seconds in [duration.as_secs_f64() / 2.0, duration.as_secs_f64() - 10.0] {
            let (sample, _) = sample_at(Duration::from_secs_f64(seconds))?;
            samples.push(sample);
        }
    }
    if cancelled() {
        return Err("Source inspection cancelled".to_owned());
    }
    Ok(Inspection::from_samples(samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(single: [u32; 4], multiple: [u32; 4], repeated: [u32; 3]) -> String {
        format!(
            "[Parsed_idet_0 @ 0123] Repeated Fields: Neither:{} Top:{} Bottom:{}\n\
             [Parsed_idet_0 @ 0123] Single frame detection: TFF:{} BFF:{} Progressive:{} Undetermined:{}\n\
             [Parsed_idet_0 @ 0123] Multi frame detection: TFF:{} BFF:{} Progressive:{} Undetermined:{}\n",
            repeated[0], repeated[1], repeated[2],
            single[0], single[1], single[2], single[3],
            multiple[0], multiple[1], multiple[2], multiple[3],
        )
    }

    fn sample(values: [u32; 4]) -> Sample {
        parse_sample(&summary(values, values, [values.iter().sum(), 0, 0]), Duration::ZERO).unwrap()
    }

    #[test]
    fn agrees_on_progressive_and_both_field_orders_without_using_metadata_flags() {
        for (counts, expected) in [
            ([0, 0, 100, 0], SourceKind::Progressive),
            ([98, 0, 0, 2], SourceKind::Interlaced(FieldOrder::TopFirst)),
            ([0, 98, 0, 2], SourceKind::Interlaced(FieldOrder::BottomFirst)),
        ] {
            assert_eq!(sample(counts).classify(), expected);
        }
        assert!(parse_sample("field_order=tt", Duration::ZERO).is_err());
    }

    #[test]
    fn reported_mts_progressive_majority_does_not_establish_an_interlaced_field_order() {
        // Exact counters from the reported 156-frame MTS. Decoder TFF flags
        // must not turn zero TFF content detections into an authorized TFF
        // NNEDI conversion. Nor do these few BFF detections prove BFF order.
        let text = summary([0, 2, 146, 8], [0, 8, 147, 1], [156, 0, 0]);
        let evidence = parse_sample(&text, Duration::ZERO).unwrap();
        assert_eq!(evidence.single.total(), 156);
        assert_eq!(evidence.multiple.total(), 156);
        assert_eq!(evidence.single.confident(), Some(SourceKind::Progressive));
        assert_eq!(evidence.multiple.confident(), None);
        assert_eq!(evidence.classify(), SourceKind::Mixed);
        let inspection = Inspection::from_samples(vec![evidence]);
        assert_eq!(inspection.kind, SourceKind::Mixed);
        assert!(!matches!(inspection.kind, SourceKind::Interlaced(_)));
        assert!(inspection.description().contains("single TFF=0 BFF=2 progressive=146 undetermined=8"));
        assert!(inspection.description().contains("multi TFF=0 BFF=8 progressive=147 undetermined=1"));
    }

    #[test]
    fn rejects_conflicting_single_multi_and_mixed_field_order_evidence() {
        let text = summary([100, 0, 0, 0], [0, 100, 0, 0], [100, 0, 0]);
        assert_eq!(parse_sample(&text, Duration::ZERO).unwrap().classify(), SourceKind::Mixed);
        assert_eq!(sample([50, 50, 0, 0]).classify(), SourceKind::Mixed);
        assert_eq!(sample([50, 0, 50, 0]).classify(), SourceKind::Mixed);
    }

    #[test]
    fn short_static_or_undetermined_samples_do_not_authorize_deinterlacing() {
        for counts in [[0, 0, 0, 100], [7, 0, 0, 0], [50, 0, 0, 50], [0, 0, 0, 0]] {
            assert_eq!(sample(counts).classify(), SourceKind::Inconclusive);
        }
        assert_eq!(Inspection::from_samples(Vec::new()).kind, SourceKind::Inconclusive);
    }

    #[test]
    fn repeated_fields_are_suspicion_not_an_automatic_nnedi_or_ivtc_choice() {
        let text = summary([100, 0, 0, 0], [100, 0, 0, 0], [60, 20, 20]);
        assert_eq!(parse_sample(&text, Duration::ZERO).unwrap().classify(), SourceKind::TelecineSuspected);
    }

    #[test]
    fn independent_windows_cannot_hide_a_later_conflict_or_inconclusive_result() {
        let top = sample([100, 0, 0, 0]);
        let bottom = sample([0, 100, 0, 0]);
        let progressive = sample([0, 0, 100, 0]);
        let unknown = sample([0, 0, 0, 100]);
        let mixed = Inspection::from_samples(vec![top.clone(), bottom]);
        assert_eq!(mixed.kind, SourceKind::Mixed);
        let description = mixed.description();
        assert!(description.contains("mixed or conflicting"));
        assert!(description.contains("Window 1 at 0.000s"));
        assert!(description.contains("Window 2 at 0.000s"));
        assert!(description.contains("single TFF=100 BFF=0 progressive=0 undetermined=0"));
        assert!(description.contains("multi TFF=0 BFF=100 progressive=0 undetermined=0"));
        assert!(description.contains("repeated neither="));
        assert!(description.contains("classification=Interlaced(TopFirst)"));
        assert!(description.contains("classification=Interlaced(BottomFirst)"));
        assert_eq!(Inspection::from_samples(vec![top.clone(), progressive]).kind, SourceKind::Mixed);
        assert_eq!(Inspection::from_samples(vec![top.clone(), unknown]).kind, SourceKind::Inconclusive);
        assert_eq!(Inspection::from_samples(vec![top.clone(), top]).kind,
            SourceKind::Interlaced(FieldOrder::TopFirst));
    }

    #[test]
    fn malformed_duplicate_overflow_missing_and_inconsistent_summaries_fail_closed() {
        let valid = summary([100, 0, 0, 0], [100, 0, 0, 0], [100, 0, 0]);
        for text in [
            valid.replace("TFF:100", "TFF:-1"),
            valid.replace("TFF:100", "TFF:1.0"),
            valid.replace("TFF:100", "TFF:4294967296"),
            valid.replace("TFF:100", "TFF:183"),
            valid.replace("Neither:100", "Neither:99"),
            valid.replace(" BFF:0", ""),
            valid.replace("Multi frame detection:", "Other:"),
            format!("{valid}{valid}"),
            "filename contains Single frame detection: TFF:100".to_owned(),
        ] {
            assert!(parse_sample(&text, Duration::ZERO).is_err(), "{text}");
        }
    }

    #[test]
    fn complete_zero_frame_contexts_do_not_replace_real_evidence_or_hide_malformed_groups() {
        let zero = summary([0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0]);
        let top = summary([100, 0, 0, 0], [100, 0, 0, 0], [100, 0, 0]);
        for text in [format!("{zero}{top}"), format!("{top}{zero}")] {
            assert_eq!(parse_sample(&text, Duration::ZERO).unwrap().classify(),
                SourceKind::Interlaced(FieldOrder::TopFirst));
        }
        assert!(parse_sample(&format!("{top}{top}"), Duration::ZERO).is_err());
        assert!(parse_sample(&format!("{zero}{zero}{zero}{zero}{top}"), Duration::ZERO).is_err());
        let mismatched = top.replacen(
            "[Parsed_idet_0 @ 0123] Single",
            "[Parsed_idet_0 @ 9999] Single", 1,
        );
        assert!(parse_sample(&mismatched, Duration::ZERO).is_err());
        let missing = top.lines().take(2).collect::<Vec<_>>().join(" ");
        assert!(parse_sample(&missing, Duration::ZERO).is_err());
    }

    #[test]
    fn bounded_probe_cancellation_prevents_spawn() {
        let command = std::process::Command::new("converter-nonexistent-probe-must-not-start");
        assert!(matches!(
            run_bounded_cancellable(command, Duration::from_secs(1), || true),
            Err(crate::process::RunError::Cancelled),
        ));
    }

    #[test]
    fn sleeping_probe_fixture() {
        if std::env::var_os("CONVERTER_SOURCE_INSPECTION_SLEEP").is_none() {
            return;
        }
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn active_probe_cancellation_closes_process_and_readers_without_waiting_for_timeout() {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "source_inspection::tests::sleeping_probe_fixture", "--nocapture"])
            .env("CONVERTER_SOURCE_INSPECTION_SLEEP", "1");
        let started = Instant::now();
        let result = run_bounded_cancellable(command, Duration::from_secs(20), || {
            started.elapsed() >= Duration::from_millis(100)
        });
        assert!(matches!(result, Err(crate::process::RunError::Cancelled)), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[cfg(all(test, windows))]
#[path = "source_inspection_media_tests.rs"]
mod media_tests;