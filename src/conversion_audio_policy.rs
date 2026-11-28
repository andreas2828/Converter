use std::ffi::OsString;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AudioShape {
    pub(super) channels: u32,
    pub(super) layout: String,
}

impl AudioShape {
    pub(super) fn output_layout(&self) -> &str {
        if self.layout == "5.1(side)" { "5.1" } else { &self.layout }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Legacy,
    Copy,
    Opus(AudioShape),
}

impl Mode {
    pub(super) fn options(&self, observe: bool) -> Vec<OsString> {
        let mut options: Vec<OsString> = match self {
            Self::Copy => ["-c:a", "copy"].into_iter().map(OsString::from).collect(),
            Self::Legacy => ["-c:a", "libopus", "-b:a", "64k"]
                .into_iter().map(OsString::from).collect(),
            Self::Opus(shape) => {
                let bitrate = (shape.channels * 64000).to_string();
                let channels = shape.channels.to_string();
                let mut arguments: Vec<OsString> = [
                    "-c:a", "libopus", "-b:a", &bitrate, "-vbr", "on",
                    "-ac", &channels, "-channel_layout", shape.output_layout(),
                    "-mapping_family", "1",
                ].into_iter().map(OsString::from).collect();
                if shape.layout == "5.1(side)" {
                    let filter = if observe {
                        format!("{},ashowinfo", super::SIDE_PAN)
                    } else {
                        super::SIDE_PAN.to_owned()
                    };
                    arguments.extend([OsString::from("-af"), filter.into()]);
                }
                arguments
            }
        };
        if observe && *self != Self::Copy
            && !matches!(self, Self::Opus(shape) if shape.layout == "5.1(side)")
        {
            options.extend(["-af", "ashowinfo"].into_iter().map(OsString::from));
        }
        options
    }
}

/// Require consistent decoded evidence, never container channel guesses.
pub(super) fn decoded_shape(text: &str) -> Result<AudioShape, String> {
    let mut shape = None;
    for line in text.lines().filter(|line| super::audio_frames(line) > 0) {
        let value = |prefix: &str| line.split_whitespace()
            .find_map(|token| token.strip_prefix(prefix));
        let channels = value("channels:").and_then(|value| value.parse::<u32>().ok())
            .filter(|channels| (1..=255).contains(channels))
            .ok_or_else(|| "Decoded audio did not establish a bounded channel count".to_owned())?;
        let layout = value("chlayout:")
            .filter(|layout| !layout.is_empty() && layout.len() <= 80)
            .ok_or_else(|| "Decoded audio did not establish its channel layout".to_owned())?;
        let current = AudioShape { channels, layout: layout.to_owned() };
        if shape.as_ref().is_some_and(|previous| previous != &current) {
            return Err("Audio channel count or layout changed during bounded decoding".to_owned());
        }
        shape = Some(current);
    }
    shape.ok_or_else(|| "No decoded audio channel evidence".to_owned())
}

pub(super) fn copy_eligible(bitrate_upper_bound: Option<u64>) -> bool {
    bitrate_upper_bound.is_some_and(|bits| bits > 0 && bits <= 500000)
}

/// FFmpeg displays stream kb/s with integer truncation. Treat that display as
/// an interval rather than claiming that a displayed 500 proves <=500000.
/// An exact stream-local BPS tag can resolve the boundary when consistent.
/// Never use the input's aggregate/container bitrate or another stream's tag.
pub(super) fn source_bitrate_bound(text: &str, index: u32) -> Option<u64> {
    let mut selected = false;
    let mut found = false;
    let mut interval = None;
    let mut exact = None;
    let mut invalid = false;
    for line in text.lines().map(str::trim_start) {
        if let Some(stream) = line.strip_prefix("Stream #0:") {
            let digits: String = stream.chars().take_while(char::is_ascii_digit).collect();
            selected = digits.parse::<u32>().ok() == Some(index) && stream.contains(": Audio:");
            if !selected { continue; }
            if found { return None; }
            found = true;
            for field in stream.split(',').map(str::trim) {
                if let Some(bits) = field.strip_suffix(" kb/s") {
                    if interval.is_some() { invalid = true; }
                    interval = bits.parse::<u64>().ok().filter(|bits| *bits > 0)
                        .and_then(|bits| bits.checked_mul(1000))
                        .and_then(|low| low.checked_add(999).map(|high| (low, high)));
                    if interval.is_none() { invalid = true; }
                }
            }
        } else if selected {
            if line.starts_with("Input #") || line.starts_with("Output #")
                || line.starts_with("At least one output")
            {
                selected = false;
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                if key.trim() == "BPS" {
                    let parsed = value.trim().parse::<u64>().ok().filter(|bits| *bits > 0);
                    if exact.is_some() || parsed.is_none() { invalid = true; }
                    exact = parsed;
                }
            }
        }
    }
    if !found || invalid { return None; }
    match (interval, exact) {
        (Some((low, high)), Some(bits)) if (low..=high).contains(&bits) => Some(bits),
        (Some(_), Some(_)) => None,
        (Some((_, high)), None) => Some(high),
        (None, Some(bits)) => Some(bits),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_is_inclusive_and_unknown_or_zero_requires_conversion() {
        for bits in [1, 499999, 500000] { assert!(copy_eligible(Some(bits))); }
        for bits in [0, 500001, 512000, u64::MAX] {
            assert!(!copy_eligible(Some(bits)));
        }
        assert!(!copy_eligible(None));
    }

    #[test]
    fn bitrate_is_stream_local_and_does_not_round_down_the_boundary() {
        let listing = concat!(
            "Input #0, fixture, bitrate: 300 kb/s\n",
            " Stream #0:0: Video: h264, 100 kb/s\n",
            " Stream #0:1: Audio: ac3, 48000 Hz, 5.1(side), fltp, 448 kb/s\n",
            " Stream #0:2: Audio: aac, 48000 Hz, 7.1, fltp, 500 kb/s\n",
            "  Metadata:\n    BPS : 500000\n",
            " Stream #0:3: Audio: aac, 48000 Hz, stereo\n",
            "At least one output file must be specified\n",
        );
        assert_eq!(source_bitrate_bound(listing, 1), Some(448999));
        assert_eq!(source_bitrate_bound(listing, 2), Some(500000));
        assert!(copy_eligible(source_bitrate_bound(listing, 2)));
        assert_eq!(source_bitrate_bound(listing, 3), None);
        assert_eq!(source_bitrate_bound(listing, 4), None);
        let rounded = "Stream #0:2: Audio: aac, 48000 Hz, 7.1, fltp, 500 kb/s";
        assert_eq!(source_bitrate_bound(rounded, 2), Some(500999));
        assert!(!copy_eligible(source_bitrate_bound(rounded, 2)));
        assert_eq!(source_bitrate_bound(
            &format!("{rounded}\n BPS : 500001"), 2,
        ), Some(500001));
        assert_eq!(source_bitrate_bound(
            &format!("{rounded}\n BPS : 499000"), 2,
        ), None);
    }

    #[test]
    fn vbr_targets_scale_by_channels_without_a_500k_clamp() {
        for (channels, layout, target) in [
            (3, "2.1", "192000"), (6, "5.1", "384000"), (8, "7.1", "512000"),
        ] {
            let mode = Mode::Opus(AudioShape { channels, layout: layout.to_owned() });
            let options = mode.options(false);
            for (key, value) in [
                ("-c:a", "libopus"), ("-b:a", target), ("-vbr", "on"),
                ("-channel_layout", layout), ("-mapping_family", "1"),
            ] {
                assert_eq!(options.windows(2).filter(|pair| {
                    pair[0] == key && pair[1] == value
                }).count(), 1);
            }
            assert!(options.windows(2).any(|pair| {
                pair[0] == "-ac" && pair[1] == channels.to_string().as_str()
            }));
        }
        assert_eq!(Mode::Copy.options(false),
            ["-c:a", "copy"].into_iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(Mode::Legacy.options(false),
            ["-c:a", "libopus", "-b:a", "64k"]
                .into_iter().map(OsString::from).collect::<Vec<_>>());
    }

    #[test]
    fn decoded_count_and_layout_must_be_consistent_including_eight_channels() {
        let frame = "[Parsed_ashowinfo_0 @ x] channels:8 chlayout:7.1 nb_samples:1024";
        assert_eq!(decoded_shape(frame).unwrap(),
            AudioShape { channels: 8, layout: "7.1".to_owned() });
        assert!(decoded_shape(&format!(
            "{frame}\n[Parsed_ashowinfo_0 @ x] channels:6 chlayout:5.1 nb_samples:1024"
        )).is_err());
        assert!(decoded_shape(
            "[Parsed_ashowinfo_0 @ x] channels:0 chlayout:unknown nb_samples:1024",
        ).is_err());
        assert!(decoded_shape(
            "[Parsed_ashowinfo_0 @ x] nb_samples:1024",
        ).is_err());
        assert!(decoded_shape(
            "[Parsed_ashowinfo_0 @ x] channels:8 chlayout:7.1 nb_samples:0",
        ).is_err());
    }
}