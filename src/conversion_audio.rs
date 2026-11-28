use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::ffmpeg::VerifiedFfmpeg;
use crate::process::run_bounded_cancellable;

#[path = "conversion_audio_policy.rs"]
mod policy;
use policy::Mode;
#[cfg(test)]
use policy::AudioShape;

const MAX_AUDIO_STREAMS: usize = 16;
const TOTAL_BUDGET: Duration = Duration::from_secs(90);
const PROBE_BUDGET: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
struct Selection {
    executable: VerifiedFfmpeg,
    input: PathBuf,
    index: u32,
    mode: Mode,
}

/// Selection is made once per admitted job and reused by all encoder attempts.
/// No files or persistent resources are created by audio preparation.
#[derive(Clone, Debug, Default)]
pub(crate) struct PreparedAudio {
    selection: Option<Selection>,
    details: String,
}

impl PreparedAudio {
    pub(crate) fn details(&self) -> &str {
        &self.details
    }

    pub(crate) fn apply(&self, command: Command) -> Result<Command, String> {
        let Some(selection) = &self.selection else { return Ok(command); };
        if command.get_program() != selection.executable.path.as_os_str() {
            return Err("Audio selection executable does not match the conversion".to_owned());
        }
        let original: Vec<OsString> = command.get_args().map(OsString::from).collect();
        let arguments = self.arguments(&original)?;
        let mut adapted = selection.executable.conversion_command(&arguments);
        if let Some(directory) = command.get_current_dir() {
            adapted.current_dir(directory);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => { adapted.env(key, value); }
                None => { adapted.env_remove(key); }
            }
        }
        Ok(adapted)
    }

    fn arguments(&self, original: &[OsString]) -> Result<Vec<OsString>, String> {
        let Some(selection) = &self.selection else { return Ok(original.to_vec()); };
        let inputs: Vec<_> = original.windows(2).filter(|pair| pair[0] == "-i").collect();
        if inputs.len() != 1 || inputs[0][1] != selection.input.as_os_str() {
            return Err("Audio selection input does not match the immutable conversion input".to_owned());
        }
        if original.iter().any(|arg| arg == "-an") {
            return Err("Validated audio cannot override Remove sound".to_owned());
        }
        let maps: Vec<_> = original.windows(2).enumerate()
            .filter(|(_, pair)| pair[0] == "-map" && pair[1] == "0:a:0?")
            .map(|(index, _)| index + 1).collect();
        if maps.len() != 1 {
            return Err("Audio selection requires exactly one original optional audio map".to_owned());
        }
        let mut arguments = original.to_vec();
        // Mandatory: a selected track must not silently disappear on conversion.
        arguments[maps[0]] = OsString::from(format!("0:{}", selection.index));
        if selection.mode != Mode::Legacy {
            let codec: Vec<_> = original.windows(2).filter(|pair| pair[0] == "-c:a").collect();
            let bitrate: Vec<_> = original.windows(2).filter(|pair| pair[0] == "-b:a").collect();
            if codec.len() != 1 || codec[0][1] != "libopus"
                || bitrate.len() != 1 || bitrate[0][1] != "64k"
            {
                return Err("Validated multichannel audio requires the original libopus/64k argument profile".to_owned());
            }
            if original.iter().any(|arg| {
                let text = arg.to_string_lossy();
                ["-af", "-filter:a", "-ac", "-channel_layout", "-ch_layout",
                    "-mapping_family", "-vbr", "-ar", "-acodec", "-codec:a",
                    "-aq", "-q:a", "-atag", "-tag:a", "-bsf:a"].iter()
                    .any(|option| text == *option || text.starts_with(&format!("{option}:")))
                    || text.starts_with("-c:a:") || text.starts_with("-b:a:")
            }) {
                return Err("Validated multichannel audio conflicts with existing audio output options".to_owned());
            }
            let mut adapted = Vec::with_capacity(arguments.len() + 12);
            let mut position = 0;
            while position < arguments.len() {
                if arguments[position] == "-c:a" || arguments[position] == "-b:a" {
                    position += 2;
                } else {
                    adapted.push(arguments[position].clone());
                    position += 1;
                }
            }
            let output = adapted.pop()
                .ok_or_else(|| "Audio mapping requires a conversion output".to_owned())?;
            adapted.extend(selection.mode.options(false));
            adapted.push(output);
            arguments = adapted;
        }
        Ok(arguments)
    }
}

fn short_error(error: &str) -> String {
    let mut characters = error.chars().map(|ch| if ch.is_control() { ' ' } else { ch });
    let mut text: String = characters.by_ref().take(96).collect();
    if characters.next().is_some() { text.push_str(" [truncated]"); }
    text
}

/// FFmpeg's no-output input inspection must reach its complete input listing.
/// A partial/failed listing must never be interpreted as "no sound".
fn audio_indices(text: &str) -> Result<Vec<u32>, String> {
    if !text.lines().any(|line| line.trim_start().starts_with("Input #0,"))
        || !text.contains("At least one output file must be specified")
    {
        return Err("Audio stream discovery did not produce a complete input listing".to_owned());
    }
    let mut indices = Vec::new();
    let mut in_input = false;
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("Input #0,") {
            if in_input { return Err("Audio input listing was repeated".to_owned()); }
            in_input = true;
            continue;
        }
        if !in_input { continue; }
        if line.starts_with("Input #") || line.starts_with("Output #") {
            return Err("Audio discovery unexpectedly listed another input/output".to_owned());
        }
        let Some(stream) = line.strip_prefix("Stream #0:") else { continue; };
        if !stream.contains(": Audio:") { continue; }
        let digits: String = stream.chars().take_while(char::is_ascii_digit).collect();
        let index: u32 = digits.parse()
            .map_err(|_| "Audio input listing contains an invalid stream index")?;
        if index > 65535 || indices.contains(&index) {
            return Err("Audio input listing contains an excessive or repeated stream index".to_owned());
        }
        indices.push(index);
        if indices.len() > MAX_AUDIO_STREAMS {
            return Err("Audio input exceeds the bounded 16-stream selection limit".to_owned());
        }
    }
    indices.sort_unstable();
    Ok(indices)
}

fn choose_with<F>(
    indices: &[u32], cancelled: &dyn Fn() -> bool, mut decode: F,
) -> Result<(Option<u32>, String), String>
where
    F: FnMut(u32) -> Result<(), String>,
{
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    if indices.is_empty() {
        return Ok((None, "Audio selection: complete input inspection found no audio streams.".to_owned()));
    }
    let mut rejected = String::new();
    for &index in indices {
        if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
        match decode(index) {
            Ok(()) => {
                if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
                return Ok((Some(index), format!(
                    "Audio selection: selected input stream #0:{index} after bounded decoding and successful output readiness; retained for all encoders. {rejected}This bounded check does not prove the entire track is undamaged.",
                )));
            }
            Err(error) => {
                if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
                rejected.push_str(&format!("Rejected #0:{index}: {}; ", short_error(&error)));
            }
        }
    }
    Err(format!(
        "Input contains audio but no candidate passed bounded decoding and output readiness. Sound was not silently discarded. {rejected}",
    ))
}

fn remaining(start: Instant) -> Result<Duration, String> {
    TOTAL_BUDGET.checked_sub(start.elapsed()).filter(|duration| !duration.is_zero())
        .map(|duration| duration.min(PROBE_BUDGET))
        .ok_or_else(|| "Audio preparation exhausted its aggregate 90-second process budget".to_owned())
}

fn audio_frames(text: &str) -> usize {
    text.lines().filter(|line| {
        line.contains("Parsed_ashowinfo") && line.split_once("nb_samples:")
            .and_then(|(_, value)| value.split_whitespace().next())
            .and_then(|value| value.parse::<u32>().ok())
            .is_some_and(|samples| samples > 0)
    }).count()
}

// Pure channel mapping: preserve each signal, relabel only the surround pair
// into the six-channel layout accepted by libopus mapping family 1.
const SIDE_PAN: &str = "pan=5.1|FL=FL|FR=FR|FC=FC|LFE=LFE|BL=SL|BR=SR";

#[cfg(test)]
fn side_surround(text: &str) -> Result<bool, String> {
    let mut side = None;
    for line in text.lines().filter(|line| {
        line.contains("Parsed_ashowinfo") && audio_frames(line) > 0
    }) {
        let is_side = line.split_whitespace().any(|token| token == "chlayout:5.1(side)");
        if is_side && !line.split_whitespace().any(|token| token == "channels:6") {
            return Err("Decoded 5.1(side) evidence did not establish six channels".to_owned());
        }
        if side.is_some_and(|previous| previous != is_side) {
            return Err("Audio layout changed during bounded decoding; no surround mapping was assumed".to_owned());
        }
        side = Some(is_side);
    }
    Ok(side.unwrap_or(false))
}

fn validate_mp4_copy(
    executable: &VerifiedFfmpeg, input: &Path, index: u32,
    start: Instant, cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
        "-threads", "1", "-i",
    ]).arg(input).args([
        "-map", &format!("0:{index}"), "-vn", "-sn", "-dn",
        "-frames:a", "8", "-c:a", "copy", "-f", "mp4",
        "-movflags", "+frag_keyframe+empty_moov+delay_moov", "pipe:1",
    ]);
    // A bounded fragmented MP4 tests the actual selected muxer without a file.
    // Fragmentation is only for this non-seekable probe, not conversion output.
    let output = run_bounded_cancellable(command, remaining(start)?, cancelled)
        .map_err(|error| format!("Audio MP4 copy readiness: {error}"))?;
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated
        || !output.stdout.text.contains("mdat")
    {
        let tail: String = output.stderr.text.chars().rev().take(1024)
            .collect::<String>().chars().rev().collect();
        return Err(format!("Audio MP4 copy readiness failed: {tail}"));
    }
    Ok(())
}

fn validate_opus(
    executable: &VerifiedFfmpeg, input: &Path, index: u32, mode: &Mode,
    start: Instant, cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    let mut command = Command::new(&executable.path);
    command.args([
        "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
        "-threads", "1", "-i",
    ]).arg(input).args([
        "-map", &format!("0:{index}"), "-vn", "-sn", "-dn", "-frames:a", "8",
        "-filter_threads", "1",
    ]);
    command.args(mode.options(true));
    command.args(["-f", "null", "-"]);
    let output = run_bounded_cancellable(command, remaining(start)?, cancelled)
        .map_err(|error| format!("Audio Opus encode readiness: {error}"))?;
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
        let tail: String = output.stderr.text.chars().rev().take(1024)
            .collect::<String>().chars().rev().collect();
        return Err(format!("Audio Opus encode readiness failed: {tail}"));
    }
    if audio_frames(&output.stderr.text) == 0 {
        return Err("Audio Opus encode readiness produced no nonempty audio frames".to_owned());
    }
    if let Mode::Opus(shape) = mode {
        let observed = policy::decoded_shape(&output.stderr.text)?;
        if observed.channels != shape.channels || observed.layout != shape.output_layout() {
            return Err("Opus readiness did not confirm the preserved channel count and validated layout".to_owned());
        }
    }
    Ok(())
}

pub(crate) fn prepare(
    executable: &VerifiedFfmpeg, input: &Path, remove_sound: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedAudio, String> {
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    if remove_sound {
        return Ok(PreparedAudio::default());
    }
    if !executable.path.is_absolute() || !input.is_absolute() {
        return Err("Audio preparation requires the verified executable and absolute input path".to_owned());
    }
    let start = Instant::now();
    let mut listing = Command::new(&executable.path);
    listing.args(["-hide_banner", "-nostdin", "-loglevel", "info", "-i"]).arg(input);
    let output = run_bounded_cancellable(listing, remaining(start)?, cancelled)
        .map_err(|error| format!("Audio stream discovery: {error}"))?;
    if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
    if output.stdout.truncated || output.stderr.truncated || output.status.code() != Some(1) {
        return Err("Audio input inspection failed or exceeded its retained-output bounds; no audio absence was inferred".to_owned());
    }
    let indices = audio_indices(&output.stderr.text)?;
    let source_listing = output.stderr.text;
    let mut selected_mode = Mode::Legacy;
    let mut policy_details = String::new();
    let (index, details) = choose_with(&indices, cancelled, |index| {
        let mut command = Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
            "-threads", "1", "-i",
        ]).arg(input).args([
            "-map", &format!("0:{index}"), "-vn", "-sn", "-dn",
            "-frames:a", "8", "-af", "ashowinfo", "-f", "null", "-",
        ]);
        let output = run_bounded_cancellable(command, remaining(start)?, cancelled)
            .map_err(|error| format!("Audio decode probe: {error}"))?;
        if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
            let tail: String = output.stderr.text.chars().rev().take(1024)
                .collect::<String>().chars().rev().collect();
            return Err(format!("Audio decoder/probe failed: {tail}"));
        }
        if audio_frames(&output.stderr.text) == 0 {
            return Err("Audio probe did not decode any nonempty audio frames".to_owned());
        }
        let shape = policy::decoded_shape(&output.stderr.text)?;
        let mut mode = if shape.channels > 2 { Mode::Opus(shape) } else { Mode::Legacy };
        let mut evidence = String::new();
        // Use the complete source listing, never the decoded PCM output bitrate.
        if let Mode::Opus(_) = &mode {
            let bitrate = policy::source_bitrate_bound(&source_listing, index);
            evidence = match bitrate {
                Some(bits) => format!("Selected source bitrate upper bound {bits} bit/s. "),
                None => "Selected source bitrate unknown or boundary-ambiguous; conversion required. ".to_owned(),
            };
            if policy::copy_eligible(bitrate) {
                match validate_mp4_copy(executable, input, index, start, cancelled) {
                    Ok(()) => {
                        mode = Mode::Copy;
                        evidence.push_str("Bounded MP4 stream-copy readiness passed; selected multichannel packets copied unchanged without audio filtering or re-encoding. ");
                    }
                    Err(error) => {
                        if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
                        remaining(start)?;
                        let cause: String = error.chars().rev().take(512)
                            .collect::<String>().chars().rev()
                            .map(|ch| if ch.is_control() { ' ' } else { ch }).collect();
                        evidence.push_str(&format!("Copy unavailable: {cause}; converting to Opus. "));
                    }
                }
            } else if bitrate.is_some() {
                evidence.push_str("Source is not confirmed at or below the 500000 bit/s copy threshold; conversion required. ");
            }
        }
        if mode != Mode::Copy {
            validate_opus(executable, input, index, &mode, start, cancelled)?;
            match &mode {
                Mode::Opus(shape) => {
                    evidence.push_str(&format!(
                        "Opus encode readiness passed: explicit VBR, {} bit/s aggregate target (64000 per channel), {} channels, layout {}. ",
                        shape.channels * 64000, shape.channels, shape.output_layout(),
                    ));
                    if shape.layout == "5.1(side)" {
                        evidence.push_str("FL/FR/FC/LFE unchanged, SL->BL, SR->BR; no channels mixed or discarded. ");
                    }
                }
                Mode::Legacy => evidence.push_str("Existing mono/stereo Opus 64k profile retained. "),
                Mode::Copy => unreachable!(),
            }
        }
        if cancelled() { return Err("Audio preparation cancelled".to_owned()); }
        selected_mode = mode;
        policy_details = evidence;
        Ok(())
    })?;
    let selection = index.map(|index| Selection {
        executable: executable.clone(), input: input.to_owned(), index, mode: selected_mode,
    });
    let details = format!("{details} {policy_details}");
    Ok(PreparedAudio { selection, details })
}

#[cfg(test)]
mod tests {
    #[test]
    fn remove_sound_and_pre_cancel_do_not_launch_audio_inspection() {
        let prepared = selected();
        let selection = prepared.selection.as_ref().unwrap();
        let silent = prepare(
            &selection.executable, &selection.input, true, &|| false,
        ).unwrap();
        assert!(silent.selection.is_none());
        assert!(prepare(
            &selection.executable, &selection.input, false, &|| true,
        ).unwrap_err().contains("cancelled"));
    }
    use super::*;

    #[test]
    fn immutable_audio_modes_are_reused_across_all_video_encoder_attempts() {
        for mode in [
            Mode::Legacy,
            Mode::Copy,
            Mode::Opus(AudioShape { channels: 6, layout: "5.1(side)".to_owned() }),
            Mode::Opus(AudioShape { channels: 8, layout: "7.1".to_owned() }),
        ] {
            let mut prepared = selected();
            prepared.selection.as_mut().unwrap().mode = mode.clone();
            let selection = prepared.selection.as_ref().unwrap();
            for encoder in [
                "libx264", "libx265", "libaom-av1",
                "h264_nvenc", "hevc_nvenc", "av1_nvenc",
                "h264_amf", "hevc_amf", "av1_amf",
                "h264_qsv", "hevc_qsv", "av1_qsv",
            ] {
                let mut original = vec![
                    OsString::from("-i"), selection.input.clone().into_os_string(),
                ];
                original.extend([
                    "-map", "0:V:0", "-map", "0:a:0?", "-c:v", encoder,
                    "-vf", "null", "-c:a", "libopus", "-b:a", "64k",
                    "-movflags", "+faststart", "-f", "mp4", "output.mp4",
                ].into_iter().map(OsString::from));
                let actual = prepared.arguments(&original).unwrap();
                assert_eq!(actual, prepared.arguments(&original).unwrap());
                assert_eq!(selection.mode, mode);
                assert_eq!(actual.last(), original.last());
                for (key, value) in [
                    ("-map", "0:V:0"), ("-map", "0:2"), ("-c:v", encoder),
                    ("-vf", "null"), ("-movflags", "+faststart"), ("-f", "mp4"),
                ] {
                    assert_eq!(actual.windows(2).filter(|pair| {
                        pair[0] == key && pair[1] == value
                    }).count(), 1, "{mode:?}: {actual:?}");
                }
                match &mode {
                    Mode::Copy => {
                        assert_eq!(actual.windows(2).filter(|pair| {
                            pair[0] == "-c:a" && pair[1] == "copy"
                        }).count(), 1);
                        for forbidden in ["-b:a", "-vbr", "-af", "-ac", "-mapping_family"] {
                            assert!(!actual.iter().any(|arg| arg == forbidden));
                        }
                    }
                    Mode::Opus(shape) => {
                        assert!(actual.windows(2).any(|pair| {
                            pair[0] == "-b:a"
                                && pair[1] == (shape.channels * 64000).to_string().as_str()
                        }));
                        assert!(actual.windows(2).any(|pair| pair[0] == "-vbr" && pair[1] == "on"));
                        assert!(actual.windows(2).any(|pair| {
                            pair[0] == "-ac" && pair[1] == shape.channels.to_string().as_str()
                        }));
                        assert!(actual.windows(2).any(|pair| {
                            pair[0] == "-channel_layout" && pair[1] == shape.output_layout()
                        }));
                    }
                    Mode::Legacy => {
                        assert!(actual.windows(2).any(|pair| pair[0] == "-b:a" && pair[1] == "64k"));
                        assert!(!actual.iter().any(|arg| arg == "-vbr" || arg == "-ac"));
                    }
                }
                if mode != Mode::Legacy {
                    for option in ["-c:a", "-b:a", "-vbr", "-af", "-ac", "-ar", "-bsf:a"] {
                        let mut conflicting = original.clone();
                        let end = conflicting.len() - 1;
                        conflicting.splice(end..end, [option.into(), "conflict".into()]);
                        assert!(prepared.arguments(&conflicting).is_err(), "{option}");
                    }
                }
            }
        }
    }

    #[test]
    fn readiness_cancellation_does_not_launch_copy_or_opus_processes() {
        let prepared = selected();
        let selection = prepared.selection.unwrap();
        assert!(validate_mp4_copy(
            &selection.executable, &selection.input, selection.index,
            Instant::now(), &|| true,
        ).unwrap_err().contains("cancelled"));
        for mode in [
            Mode::Legacy,
            Mode::Opus(AudioShape { channels: 8, layout: "7.1".to_owned() }),
        ] {
            assert!(validate_opus(
                &selection.executable, &selection.input, selection.index, &mode,
                Instant::now(), &|| true,
            ).unwrap_err().contains("cancelled"));
        }
        assert!(remaining(Instant::now() - TOTAL_BUDGET - Duration::from_secs(1)).is_err());
    }

    #[cfg(windows)]
    fn multichannel_fixture_executable() -> VerifiedFfmpeg {
        crate::ffmpeg::validate_executable(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
                .expect("Multichannel verification requires the trusted project-root ffmpeg.exe"),
        ).unwrap()
    }

    #[cfg(windows)]
    fn packet_hashes(executable: &VerifiedFfmpeg, input: &Path) -> Vec<String> {
        let mut command = Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-i",
        ]).arg(input).args([
            "-map", "0:a:0", "-c:a", "copy", "-f", "framehash", "-hash", "sha256", "-",
        ]);
        let output = run_surround_fixture(command);
        let hashes: Vec<_> = output.stdout.text.lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            // Column six is the packet payload hash. Later columns, when present,
            // describe container-dependent packet side data, not audio bytes.
            .map(|line| line.split(',').nth(5)
                .expect("Missing packet payload hash").trim().to_owned()).collect();
        assert!(!hashes.is_empty(), "No compressed audio packet hashes");
        assert!(hashes.iter().all(|hash| {
            hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit())
        }));
        hashes
    }

    #[cfg(windows)]
    fn encode_fixture_mp4(
        executable: &VerifiedFfmpeg, input: &Path, destination: &Path,
        prepared: &PreparedAudio,
    ) {
        let mut command = Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-n", "-i",
        ]).arg(input).args([
            "-map", "0:a:0?", "-c:a", "libopus", "-b:a", "64k",
            "-movflags", "+faststart", "-f", "mp4",
        ]).arg(destination);
        run_surround_fixture(prepared.apply(command).unwrap());
    }

    #[cfg(windows)]
    fn decode_fixture_shape(executable: &VerifiedFfmpeg, input: &Path) -> AudioShape {
        let mut command = Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-i",
        ]).arg(input).args(["-map", "0:a:0", "-af", "ashowinfo", "-f", "null", "-"]);
        policy::decoded_shape(&run_surround_fixture(command).stderr.text).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn generated_mp4_passthrough_preserves_every_ac3_packet_and_occupied_output() {
        let executable = multichannel_fixture_executable();
        for duration in ["0.04", "0.4"] {
            let fixture = SurroundFixture::new();
            let root = fixture.0.clone();
            let input = root.join("source.mka");
            // The explicit MP4 muxer is authoritative, not this fixture suffix.
            let destination = root.join("output.opus");
            std::fs::write(root.join("unrelated.txt"), b"preserve").unwrap();
            let mut generate = Command::new(&executable.path);
            generate.args([
                "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-n",
                "-filter_threads", "1", "-f", "lavfi", "-i",
            ]).arg(format!("anullsrc=r=48000:cl=5.1(side):d={duration}"))
                .args(["-c:a", "ac3", "-b:a", "448k"]).arg(&input);
            run_surround_fixture(generate);
            let original = std::fs::read(&input).unwrap();
            let hashes = packet_hashes(&executable, &input);
            validate_mp4_copy(&executable, &input, 0, Instant::now(), &|| false)
                .unwrap_or_else(|error| panic!("Generated AC-3 MP4 readiness: {error}"));
            let prepared = prepare(&executable, &input, false, &|| false).unwrap();
            assert_eq!(prepared.selection.as_ref().unwrap().mode, Mode::Copy, "{}", prepared.details());
            assert!(prepared.details().contains("MP4 stream-copy readiness passed"));
            encode_fixture_mp4(&executable, &input, &destination, &prepared);
            assert_eq!(packet_hashes(&executable, &destination), hashes);
            assert_eq!(decode_fixture_shape(&executable, &destination),
                AudioShape { channels: 6, layout: "5.1(side)".to_owned() });
            let saved = std::fs::read(&destination).unwrap();
            let mut occupied = Command::new(&executable.path);
            occupied.args([
                "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
                "-n", "-i",
            ]).arg(&input).args([
                "-map", "0:a:0?", "-c:a", "libopus", "-b:a", "64k", "-f", "mp4",
            ]).arg(&destination);
            let rejected = run_bounded_cancellable(
                prepared.apply(occupied).unwrap(), Duration::from_secs(60), &|| false,
            ).unwrap();
            assert!(!rejected.status.success());
            assert_eq!(std::fs::read(&destination).unwrap(), saved);
            assert_eq!(std::fs::read(&input).unwrap(), original);
            assert_eq!(std::fs::read(root.join("unrelated.txt")).unwrap(), b"preserve");
            drop(fixture);
            assert!(!root.exists());
        }
    }

    #[cfg(windows)]
    #[test]
    fn generated_unknown_bitrate_eight_channel_track_becomes_512k_target_opus_vbr() {
        let executable = multichannel_fixture_executable();
        let fixture = SurroundFixture::new();
        let root = fixture.0.clone();
        let input = root.join("source.mka");
        let destination = root.join("output.opus");
        std::fs::write(root.join("unrelated.txt"), b"preserve").unwrap();
        let mut generate = Command::new(&executable.path);
        generate.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-n",
            "-filter_threads", "1", "-f", "lavfi", "-i",
            "anullsrc=r=48000:cl=7.1:d=0.2",
            "-c:a", "libopus", "-b:a", "512000", "-vbr", "on", "-mapping_family", "1",
        ]).arg(&input);
        run_surround_fixture(generate);
        let original = std::fs::read(&input).unwrap();
        let prepared = prepare(&executable, &input, false, &|| false).unwrap();
        assert_eq!(prepared.selection.as_ref().unwrap().mode,
            Mode::Opus(AudioShape { channels: 8, layout: "7.1".to_owned() }));
        assert!(prepared.details().contains("bitrate unknown"), "{}", prepared.details());
        assert!(prepared.details().contains("512000 bit/s"), "{}", prepared.details());
        encode_fixture_mp4(&executable, &input, &destination, &prepared);
        assert_eq!(decode_fixture_shape(&executable, &destination),
            AudioShape { channels: 8, layout: "7.1".to_owned() });
        assert_eq!(std::fs::read(&input).unwrap(), original);
        assert_eq!(std::fs::read(root.join("unrelated.txt")).unwrap(), b"preserve");
        drop(fixture);
        assert!(!root.exists());
    }

    #[cfg(windows)]
    #[test]
    fn generated_copy_incompatible_multichannel_track_uses_opus_without_downmixing() {
        let executable = multichannel_fixture_executable();
        let fixture = SurroundFixture::new();
        let root = fixture.0.clone();
        let input = root.join("source.mka");
        let destination = root.join("output.opus");
        std::fs::write(root.join("unrelated.txt"), b"preserve").unwrap();
        let mut generate = Command::new(&executable.path);
        generate.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-n",
            "-filter_threads", "1", "-f", "lavfi", "-i",
            "anullsrc=r=48000:cl=5.1:d=0.2", "-c:a", "wavpack",
            "-metadata:s:a:0", "BPS=128000",
        ]).arg(&input);
        run_surround_fixture(generate);
        let original = std::fs::read(&input).unwrap();
        let prepared = prepare(&executable, &input, false, &|| false).unwrap();
        assert!(prepared.details().contains("Copy unavailable"), "{}", prepared.details());
        assert_eq!(prepared.selection.as_ref().unwrap().mode,
            Mode::Opus(AudioShape { channels: 6, layout: "5.1".to_owned() }));
        encode_fixture_mp4(&executable, &input, &destination, &prepared);
        assert_eq!(decode_fixture_shape(&executable, &destination),
            AudioShape { channels: 6, layout: "5.1".to_owned() });
        assert_eq!(std::fs::read(&input).unwrap(), original);
        assert_eq!(std::fs::read(root.join("unrelated.txt")).unwrap(), b"preserve");
        drop(fixture);
        assert!(!root.exists());
    }

    fn listing(streams: &str) -> String {
        format!("Input #0, mpeg, from 'fixture.mpg':\n{streams}\nAt least one output file must be specified\n")
    }

    #[test]
    fn mpeg_candidates_include_broken_first_dts_and_later_mp1_without_trusting_metadata() {
        let indices = audio_indices(&listing(
            "  Stream #0:0[0x8b]: Audio: dts, 0 channels\n  Stream #0:1[0x1e0]: Video: mpeg1video\n  Stream #0:2[0x1c0]: Audio: mp1, 44100 Hz, mono, s16p, 96 kb/s",
        )).unwrap();
        assert_eq!(indices, [0, 2]);
        let mut calls = Vec::new();
        let (index, details) = choose_with(&indices, &|| false, |index| {
            calls.push(index);
            if index == 0 { Err("Not a valid DCA frame".to_owned()) } else { Ok(()) }
        }).unwrap();
        assert_eq!(calls, [0, 2]);
        assert_eq!(index, Some(2));
        assert!(details.contains("Rejected #0:0"));
        assert!(details.contains("selected input stream #0:2"));
    }

    #[test]
    fn first_decodable_track_wins_and_no_audio_requires_complete_listing() {
        let indices = audio_indices(&listing(
            " Stream #0:1(eng): Audio: aac, 48000 Hz, stereo\n Stream #0:2(swe): Audio: aac, 48000 Hz, stereo",
        )).unwrap();
        let mut calls = 0;
        let (index, _) = choose_with(&indices, &|| false, |_| {
            calls += 1;
            Ok(())
        }).unwrap();
        assert_eq!(index, Some(1));
        assert_eq!(calls, 1);
        assert!(audio_indices("Input #0, mpeg\nStream #0:0: Video: mpeg1video").is_err());
        let indices = audio_indices(&listing("Stream #0:0: Video: mpeg1video")).unwrap();
        assert!(indices.is_empty());
        assert_eq!(choose_with(&indices, &|| false, |_| panic!("No audio")).unwrap().0, None);
    }

    #[test]
    fn malformed_repeated_and_excessive_stream_indices_fail_closed() {
        for streams in [
            "Stream #0:x: Audio: aac",
            "Stream #0:65536: Audio: aac",
            "Stream #0:1: Audio: aac\nStream #0:1: Audio: aac",
        ] {
            assert!(audio_indices(&listing(streams)).is_err());
        }
        let streams = (0..17).map(|index| format!("Stream #0:{index}: Audio: aac"))
            .collect::<Vec<_>>().join("\n");
        assert!(audio_indices(&listing(&streams)).is_err());
    }

    #[test]
    fn all_failed_audio_is_an_error_not_an_automatic_no_sound_conversion() {
        let error = choose_with(&[0, 2], &|| false, |_| {
            Err("bad packet\n".repeat(1000))
        }).unwrap_err();
        assert!(error.contains("Sound was not silently discarded"));
        assert!(error.contains("Rejected #0:0") && error.contains("Rejected #0:2"));
        assert!(error.contains("[truncated]"));
        assert!(error.len() < 1024);
    }

    #[test]
    fn cancellation_never_advances_to_another_audio_candidate() {
        let cancelled = std::cell::Cell::new(false);
        let mut calls = 0;
        let result = choose_with(&[0, 2], &|| cancelled.get(), |_| {
            calls += 1;
            cancelled.set(true);
            Err("controlled failed decoder".to_owned())
        });
        assert!(result.unwrap_err().contains("cancelled"));
        assert_eq!(calls, 1);
    }

    fn selected() -> PreparedAudio {
        let path = std::env::current_exe().unwrap();
        let executable = VerifiedFfmpeg {
            path, version: "controlled argument proof, not FFmpeg".to_owned(),
            video_sync: crate::ffmpeg_compat::VideoSyncMode::FpsMode,
        };
        let input = std::env::temp_dir().join("conversion-audio-fixture.mpg");
        PreparedAudio {
            selection: Some(Selection { executable, input, index: 2, mode: Mode::Legacy }),
            details: "controlled audio selection".to_owned(),
        }
    }

    #[test]
    fn mapping_changes_only_audio_and_retains_input_encoder_video_filters_and_output() {
        let prepared = selected();
        let selection = prepared.selection.as_ref().unwrap();
        let mut original: Vec<OsString> = ["-i"].into_iter().map(OsString::from).collect();
        original.push(selection.input.as_os_str().to_owned());
        original.extend([
            "-map", "0:V:0", "-map", "0:a:0?", "-c:v", "h264_nvenc",
            "-c:a", "libopus", "-vf", "null", "output.mp4",
        ].into_iter().map(OsString::from));
        let actual = prepared.arguments(&original).unwrap();
        assert_eq!(actual.len(), original.len());
        for (before, after) in original.iter().zip(&actual) {
            if before == "0:a:0?" { assert_eq!(after, "0:2"); }
            else { assert_eq!(before, after); }
        }
        let mut command = selection.executable.conversion_command(&original);
        command.current_dir(std::env::temp_dir()).env("CONVERTER_AUDIO_TEST", "keep");
        let adapted = prepared.apply(command).unwrap();
        assert_eq!(adapted.get_current_dir(), Some(std::env::temp_dir().as_path()));
        assert!(adapted.get_envs().any(|(key, value)| {
            key == "CONVERTER_AUDIO_TEST" && value == Some(std::ffi::OsStr::new("keep"))
        }));
        assert!(prepared.apply(Command::new("wrong-executable")).is_err());
        let mut silent = original.clone();
        silent.push(OsString::from("-an"));
        assert!(prepared.arguments(&silent).is_err());
        let mut wrong_input = original;
        wrong_input[1] = OsString::from("different.mpg");
        assert!(prepared.arguments(&wrong_input).is_err());
    }

    #[test]
    fn only_nonempty_decoded_audio_frames_count_as_readiness() {
        assert_eq!(audio_frames(
            "[Parsed_ashowinfo_0 @ x] n:0 nb_samples:1152 checksum:123\n[Parsed_ashowinfo_0 @ x] n:1 nb_samples:0\nStream #0:0: Audio: mp1",
        ), 1);
    }
    #[test]
    fn side_surround_requires_consistent_decoded_six_channel_evidence() {
        let frame = "[Parsed_ashowinfo_0 @ x] channels:6 chlayout:5.1(side) nb_samples:1536";
        assert!(side_surround(frame).unwrap());
        assert!(!side_surround(
            "[Parsed_ashowinfo_0 @ x] channels:2 chlayout:stereo nb_samples:1024"
        ).unwrap());
        assert!(side_surround(&format!(
            "{frame}\n[Parsed_ashowinfo_0 @ x] channels:6 chlayout:5.1 nb_samples:1536"
        )).is_err());
        assert!(side_surround(
            "[Parsed_ashowinfo_0 @ x] channels:2 chlayout:5.1(side) nb_samples:1536"
        ).is_err());
    }

    #[test]
    fn surround_mapping_is_explicit_one_to_one_and_retained_for_every_video_encoder() {
        let mut prepared = selected();
        prepared.selection.as_mut().unwrap().mode = Mode::Opus(AudioShape {
            channels: 6, layout: "5.1(side)".to_owned(),
        });
        let selection = prepared.selection.as_ref().unwrap();
        assert_eq!(SIDE_PAN, "pan=5.1|FL=FL|FR=FR|FC=FC|LFE=LFE|BL=SL|BR=SR");
        for encoder in ["libx264", "h264_nvenc", "h264_amf", "h264_qsv"] {
            let mut original = vec![OsString::from("-i"), selection.input.clone().into_os_string()];
            original.extend([
                "-map", "0:V:0", "-map", "0:a:0?", "-c:v", encoder,
                "-vf", "null", "-c:a", "libopus", "-b:a", "64k",
                "-movflags", "+faststart", "output.mp4",
            ].into_iter().map(OsString::from));
            let actual = prepared.arguments(&original).unwrap();
            assert_eq!(actual.last(), original.last());
            assert!(actual.windows(2).any(|pair| pair[0] == "-map" && pair[1] == "0:2"));
            for (option, value) in [
                ("-c:v", encoder), ("-vf", "null"), ("-c:a", "libopus"),
                ("-b:a", "384000"), ("-vbr", "on"), ("-movflags", "+faststart"),
                ("-af", SIDE_PAN), ("-ac", "6"),
                ("-channel_layout", "5.1"), ("-mapping_family", "1"),
            ] {
                assert_eq!(actual.windows(2).filter(|pair| {
                    pair[0] == option && pair[1] == value
                }).count(), 1, "{actual:?}");
            }
            for option in ["-af", "-filter:a", "-ac", "-channel_layout", "-mapping_family"] {
                let mut conflicting = original.clone();
                conflicting.insert(conflicting.len() - 1, option.into());
                conflicting.insert(conflicting.len() - 1, "conflicting".into());
                assert!(prepared.arguments(&conflicting).is_err(), "{option}");
            }
            let mut wrong_codec = original.clone();
            let position = wrong_codec.iter().position(|arg| arg == "libopus").unwrap();
            wrong_codec[position] = "aac".into();
            assert!(prepared.arguments(&wrong_codec).is_err());
        }
    }

    #[cfg(windows)]
    struct SurroundFixture(PathBuf);

    #[cfg(windows)]
    impl SurroundFixture {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir().canonicalize().unwrap();
            for _ in 0..100 {
                let path = parent.join(format!(
                    "converter-surround-{}-{}", std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed),
                ));
                match std::fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("Cannot reserve surround fixture: {error}"),
                }
            }
            panic!("Could not exclusively reserve surround fixture");
        }
    }

    #[cfg(windows)]
    impl Drop for SurroundFixture {
        fn drop(&mut self) {
            let mut errors = Vec::new();
            for name in ["source.mka", "output.opus", "unrelated.txt"] {
                if let Err(error) = std::fs::remove_file(self.0.join(name)) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        errors.push(error.to_string());
                    }
                }
            }
            if let Err(error) = std::fs::remove_dir(&self.0) {
                errors.push(error.to_string());
            }
            if !errors.is_empty() {
                let message = format!("Surround fixture cleanup failed at {}: {errors:?}", self.0.display());
                if std::thread::panicking() {
                    eprintln!("{message}");
                } else {
                    panic!("{message}");
                }
            }
        }
    }

    #[cfg(windows)]
    fn run_surround_fixture(command: Command) -> crate::process::ProcessOutput {
        let output = run_bounded_cancellable(command, Duration::from_secs(60), &|| false)
            .expect("Bounded surround fixture process failed");
        assert!(output.status.success(), "{}", output.stderr.text);
        assert!(!output.stdout.truncated && !output.stderr.truncated);
        output
    }

    #[cfg(windows)]
    #[test]
    fn generated_ac3_side_surround_prepares_encodes_and_fully_decodes_six_channel_opus() {
        let executable = crate::ffmpeg::validate_executable(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe").canonicalize()
                .expect("Surround verification requires the trusted project-root ffmpeg.exe"),
        ).unwrap();
        for duration in ["0.04", "0.4"] {
            let fixture = SurroundFixture::new();
            let root = fixture.0.clone();
            let input = root.join("source.mka");
            let destination = root.join("output.opus");
            std::fs::write(root.join("unrelated.txt"), b"preserve").unwrap();
            let source = format!(
                "aevalsrc=0.1*sin(2*PI*330*t)|0.1*sin(2*PI*440*t)|0.1*sin(2*PI*550*t)|0.1*sin(2*PI*60*t)|0.1*sin(2*PI*660*t)|0.1*sin(2*PI*770*t):s=48000:d={duration}:c=5.1(side)"
            );
            let mut generate = Command::new(&executable.path);
            generate.args([
                "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
                "-n", "-filter_threads", "1", "-f", "lavfi", "-i",
            ]).arg(source).args(["-c:a", "ac3", "-b:a", "640k"]).arg(&input);
            run_surround_fixture(generate);
            let original = std::fs::read(&input).unwrap();
            let prepared = prepare(&executable, &input, false, &|| false).unwrap();
            assert!(matches!(&prepared.selection.as_ref().unwrap().mode, Mode::Opus(shape) if shape.channels == 6 && shape.layout == "5.1(side)"));
            assert!(prepared.details().contains("Opus encode"));
            assert!(prepared.details().contains("SL->BL, SR->BR"));

            let mut command = Command::new(&executable.path);
            command.args([
                "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
                "-n", "-i",
            ]).arg(&input).args([
                "-map", "0:a:0?", "-c:a", "libopus", "-b:a", "64k", "-f", "opus",
            ]).arg(&destination);
            run_surround_fixture(prepared.apply(command).unwrap());

            let mut decode = Command::new(&executable.path);
            decode.args([
                "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-i",
            ]).arg(&destination).args([
                "-map", "0:a:0", "-af", "ashowinfo", "-f", "null", "-",
            ]);
            let decoded = run_surround_fixture(decode);
            assert!(audio_frames(&decoded.stderr.text) > 0);
            let frames: Vec<_> = decoded.stderr.text.lines()
                .filter(|line| line.contains("Parsed_ashowinfo") && line.contains("nb_samples:"))
                .collect();
            assert!(!frames.is_empty());
            assert!(frames.iter().all(|line| {
                line.split_whitespace().any(|token| token == "channels:6")
                    && line.split_whitespace().any(|token| token == "chlayout:5.1")
            }), "{}", decoded.stderr.text);
            assert_eq!(std::fs::read(&input).unwrap(), original);
            assert_eq!(std::fs::read(root.join("unrelated.txt")).unwrap(), b"preserve");
            drop(fixture);
            assert!(!root.exists());
        }
    }
}