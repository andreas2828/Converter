use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use crate::ffmpeg::VerifiedFfmpeg;
use crate::process::run_bounded;

const QUERY_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredEncoder {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub priority: u8,
}

#[derive(Clone, Debug, Default)]
enum DiscoveryState {
    #[default]
    Idle,
    Probing,
    Ready(Vec<DiscoveredEncoder>),
    Failed(String),
}

type DiscoveryReply = (u64, VerifiedFfmpeg, Result<Vec<DiscoveredEncoder>, String>);

#[derive(Default)]
pub struct FfmpegEncoderService {
    executable: Option<VerifiedFfmpeg>,
    revision: u64,
    state: DiscoveryState,
    pending: Option<Receiver<DiscoveryReply>>,
}

impl FfmpegEncoderService {
    pub fn select(&mut self, executable: Option<VerifiedFfmpeg>) {
        if self.executable == executable {
            return;
        }
        self.executable = executable.clone();
        self.revision = self.revision.wrapping_add(1);
        self.pending = None;

        let Some(ffmpeg) = executable else {
            self.state = DiscoveryState::Idle;
            return;
        };

        self.state = DiscoveryState::Probing;
        let revision = self.revision;
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(receiver);
        thread::spawn(move || {
            let result = query_video_encoders(&ffmpeg);
            let _ = sender.send((revision, ffmpeg, result));
        });
    }

    pub fn poll(&mut self) {
        let Some(receiver) = &self.pending else {
            return;
        };
        match receiver.try_recv() {
            Ok((revision, ffmpeg, result)) => {
                self.pending = None;
                if revision == self.revision && self.executable.as_ref() == Some(&ffmpeg) {
                    self.state = match result {
                        Ok(encoders) => DiscoveryState::Ready(encoders),
                        Err(error) => DiscoveryState::Failed(error),
                    };
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.state = DiscoveryState::Failed("FFmpeg encoder discovery stopped unexpectedly".to_owned());
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.state, DiscoveryState::Probing)
    }

    pub fn encoders(&self) -> Option<&[DiscoveredEncoder]> {
        match &self.state {
            DiscoveryState::Ready(list) => Some(list.as_slice()),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match &self.state {
            DiscoveryState::Failed(message) => Some(message.as_str()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_encoders(&mut self, encoders: Vec<DiscoveredEncoder>) {
        self.state = DiscoveryState::Ready(encoders);
    }
}

fn query_video_encoders(ffmpeg: &VerifiedFfmpeg) -> Result<Vec<DiscoveredEncoder>, String> {
    let mut command = Command::new(&ffmpeg.path);
    command.args(["-hide_banner", "-encoders"]);
    let output = run_bounded(command, QUERY_TIMEOUT)
        .map_err(|error| format!("FFmpeg encoder list ({}-second limit): {error}", QUERY_TIMEOUT.as_secs()))?;
    if !output.status.success() {
        return Err(format!(
            "FFmpeg returned an error while listing encoders: {}",
            output.stderr.text.trim()
        ));
    }
    Ok(parse_video_encoders(&output.stdout.text))
}

const CORE_ENCODERS: &[&str] = &[
    "libx264",
    "h264_nvenc",
    "h264_amf",
    "h264_qsv",
    "libx265",
    "hevc_nvenc",
    "hevc_amf",
    "hevc_qsv",
    "libaom-av1",
    "av1_nvenc",
    "av1_amf",
    "av1_qsv",
];

const EXCLUDED_NON_VIDEO_OR_RAW: &[&str] = &[
    "a64multi", "a64multi5", "alias_pix", "amv", "apng", "asv1", "asv2", "avrp", "avui", "ayuv",
    "bitpacked", "bmp", "cljr", "dpx", "dxv", "exr", "fits", "flashsv", "flashsv2", "gif", "hdr",
    "jpegls", "jpeg2000", "libopenjpeg", "libwebp", "libwebp_anim", "ljpeg", "pam", "pbm", "pcx",
    "pfm", "pgm", "pgmyuv", "phm", "png", "ppm", "qoi", "r10k", "r210", "rawvideo", "roqvideo",
    "sgi", "smc", "sunrast", "targa", "tiff", "v210", "v308", "v408", "v410", "vbn", "vnull",
    "wbmp", "wrapped_avframe", "xbm", "xface", "xwd", "y41p", "yuv4", "zlib", "zmbv",
];

fn friendly_metadata(name: &str) -> (String, u8) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("av2") {
        return (format!("AV2 ({name})"), 0);
    }
    match name {
        "libvvenc" => ("VVC / H.266 (libvvenc)".to_owned(), 1),
        "libsvtav1" => ("AV1 · SVT-AV1 (libsvtav1)".to_owned(), 2),
        "librav1e" => ("AV1 · rav1e (librav1e)".to_owned(), 3),
        "libvpx-vp9" => ("VP9 (libvpx-vp9)".to_owned(), 4),
        "libx264rgb" => ("H.264 RGB (libx264rgb)".to_owned(), 5),
        "prores_ks" | "prores" | "prores_aw" => (format!("ProRes ({name})"), 6),
        "dnxhd" => ("DNxHD / DNxHR (dnxhd)".to_owned(), 7),
        "ffv1" => ("FFV1 Lossless (ffv1)".to_owned(), 8),
        "mpeg4" => ("MPEG-4 (mpeg4)".to_owned(), 9),
        "libxvid" => ("Xvid MPEG-4 (libxvid)".to_owned(), 10),
        "mpeg2video" => ("MPEG-2 (mpeg2video)".to_owned(), 11),
        "libvpx" => ("VP8 (libvpx)".to_owned(), 12),
        "libtheora" => ("Theora (libtheora)".to_owned(), 13),
        _ if lower.contains("vvc") => (format!("VVC ({name})"), 1),
        _ => (name.to_owned(), 50),
    }
}

pub fn parse_video_encoders(listing: &str) -> Vec<DiscoveredEncoder> {
    let mut results = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for line in listing.lines() {
        let trimmed = line.trim_start();
        let mut parts = trimmed.split_whitespace();
        let Some(flags) = parts.next() else { continue };
        if flags.len() != 6 || !flags.starts_with('V') {
            continue;
        }
        if !flags.bytes().all(|b| b.is_ascii_alphabetic() || b == b'.') {
            continue;
        }
        let Some(name) = parts.next() else { continue };
        if name.is_empty()
            || name.len() > 64
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            continue;
        }
        if CORE_ENCODERS.contains(&name) || EXCLUDED_NON_VIDEO_OR_RAW.contains(&name) {
            continue;
        }
        if !seen.insert(name.to_owned()) {
            continue;
        }
        let description = parts.collect::<Vec<_>>().join(" ");
        let (display_name, priority) = friendly_metadata(name);
        results.push(DiscoveredEncoder {
            name: name.to_owned(),
            display_name,
            description,
            priority,
        });
    }

    results.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.name.cmp(&b.name)));
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_video_encoders_filters_core_and_prioritizes_av2_vvc_svtav1_vp9() {
        let sample = "\
Encoders:
 V..... = Video
 A..... = Audio
 ------
 V....D libx264              libx264 H.264 / AVC
 V....D libx265              libx265 H.265 / HEVC
 V....D libaom-av1           libaom AV1
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder
 V....D libsvtav1            SVT-AV1(Scalable Video Technology for AV1) encoder
 V....D libaom-av2           libaom AV2 experimental encoder
 V....D libvvenc             H.266 / VVC
 V....D libvpx-vp9           libvpx VP9
 V....D prores_ks            Apple ProRes (iCodec Pro)
 V....D png                  PNG (Portable Network Graphics) image
 A....D libopus              libopus Opus
 V....D mpeg4                MPEG-4 part 2
";
        let list = parse_video_encoders(sample);
        let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["libaom-av2", "libvvenc", "libsvtav1", "libvpx-vp9", "prores_ks", "mpeg4"]);
        assert_eq!(list[0].display_name, "AV2 (libaom-av2)");
        assert_eq!(list[1].display_name, "VVC / H.266 (libvvenc)");
        assert_eq!(list[2].display_name, "AV1 · SVT-AV1 (libsvtav1)");
        assert!(!names.contains(&"libx264"));
        assert!(!names.contains(&"png"));
        assert!(!names.contains(&"libopus"));
    }
}
