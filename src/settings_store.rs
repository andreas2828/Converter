use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::settings::{
    BitDepth, ChromaSubsampling, ColorSettings, CoreResolution, HdrMode, OutputFormat,
    OutputPreset, OutputResolution, PresetCodec, ResolutionPreset, VisibleFormats,
    VisibleResolutions,
};

pub const SETTINGS_FILENAME: &str = "converter-settings.json";
const SETTINGS_VERSION: u64 = 1;
const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistedSettings {
    pub visible_formats: VisibleFormats,
    pub output_format: OutputFormat,
    pub active_preset: Option<String>,
    pub visible_resolutions: VisibleResolutions,
    pub resolution: OutputResolution,
    pub active_resolution_preset: Option<String>,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            visible_formats: VisibleFormats::default(),
            output_format: OutputFormat::H264,
            active_preset: None,
            visible_resolutions: VisibleResolutions::default(),
            resolution: OutputResolution::NoChange,
            active_resolution_preset: None,
        }
    }
}

/// Resolves `converter-settings.json` in the same folder as the running executable.
pub fn default_settings_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join(SETTINGS_FILENAME))
}

/// Loads persisted settings from `path`. Returns `Ok(None)` when the file does not exist yet.
pub fn load_from_path(path: &Path) -> Result<Option<PersistedSettings>, String> {
    let metadata = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    if metadata.len() > MAX_SETTINGS_BYTES {
        return Err(format!(
            "{} is larger than 1 MB and was ignored",
            path.display()
        ));
    }
    let text = fs::read_to_string(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let parsed = parse_json_settings(&text)
        .map_err(|error| format!("Could not parse {}: {error}", path.display()))?;
    Ok(Some(parsed))
}

/// Writes `settings` as pretty-printed JSON atomically to `path`.
pub fn save_to_path(path: &Path, settings: &PersistedSettings) -> Result<(), String> {
    let payload = serialize_json_settings(settings);
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid settings path: {}", path.display()))?;
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    let temp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(SETTINGS_FILENAME),
        std::process::id(),
    );
    let temp_path = parent.join(temp_name);
    let write_result = (|| -> io::Result<()> {
        let mut file = File::create(&temp_path)?;
        file.write_all(payload.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Could not save {}: {error}", path.display()));
    }
    Ok(())
}

pub fn serialize_json_settings(settings: &PersistedSettings) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"version\": {SETTINGS_VERSION},\n"));

    out.push_str("  \"visible_core\": [");
    let visible = settings.visible_formats.visible();
    for (idx, format) in visible.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        push_json_string(&mut out, format_to_key(*format));
    }
    out.push_str("],\n");

    out.push_str("  \"selected_core\": ");
    push_json_string(&mut out, format_to_key(settings.output_format));
    out.push_str(",\n");

    out.push_str("  \"active_preset\": ");
    match &settings.active_preset {
        Some(name) => push_json_string(&mut out, name),
        None => out.push_str("null"),
    }
    out.push_str(",\n");

    let presets = settings.visible_formats.presets();
    if presets.is_empty() {
        out.push_str("  \"presets\": [],\n");
    } else {
        out.push_str("  \"presets\": [\n");
        for (idx, preset) in presets.iter().enumerate() {
            out.push_str("    {\n");
            out.push_str("      \"name\": ");
            push_json_string(&mut out, &preset.name);
            out.push_str(",\n");
            out.push_str("      \"codec\": ");
            push_json_string(&mut out, &codec_to_key(&preset.codec));
            out.push_str(",\n");
            out.push_str("      \"hdr\": ");
            push_json_string(&mut out, hdr_to_key(preset.color.hdr));
            out.push_str(",\n");
            out.push_str("      \"bit_depth\": ");
            push_json_string(&mut out, bit_depth_to_key(preset.color.effective_bit_depth()));
            out.push_str(",\n");
            out.push_str("      \"chroma\": ");
            push_json_string(&mut out, chroma_to_key(preset.color.chroma));
            out.push_str(",\n");
            out.push_str(&format!("      \"enabled\": {}\n", preset.enabled));
            out.push_str("    }");
            if idx + 1 < presets.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ],\n");
    }

    out.push_str("  \"visible_core_resolutions\": [");
    let visible_res = settings.visible_resolutions.visible();
    for (idx, core) in visible_res.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        push_json_string(&mut out, core_resolution_to_key(*core));
    }
    out.push_str("],\n");

    out.push_str("  \"selected_resolution\": ");
    push_json_string(&mut out, &output_resolution_to_key(settings.resolution));
    out.push_str(",\n");

    out.push_str("  \"active_resolution_preset\": ");
    match &settings.active_resolution_preset {
        Some(name) => push_json_string(&mut out, name),
        None => out.push_str("null"),
    }
    out.push_str(",\n");

    let res_presets = settings.visible_resolutions.presets();
    if res_presets.is_empty() {
        out.push_str("  \"resolution_presets\": []\n");
    } else {
        out.push_str("  \"resolution_presets\": [\n");
        for (idx, preset) in res_presets.iter().enumerate() {
            out.push_str("    {\n");
            out.push_str("      \"name\": ");
            push_json_string(&mut out, &preset.name);
            out.push_str(",\n");
            out.push_str(&format!("      \"width\": {},\n", preset.width));
            out.push_str(&format!("      \"height\": {},\n", preset.height));
            out.push_str(&format!("      \"enabled\": {}\n", preset.enabled));
            out.push_str("    }");
            if idx + 1 < res_presets.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n");
    }
    out.push_str("}\n");
    out
}

pub fn parse_json_settings(input: &str) -> Result<PersistedSettings, String> {
    let trimmed = input.trim_start_matches('\u{feff}');
    let mut parser = JsonParser::new(trimmed);
    let root = parser.parse_value()?;
    parser.skip_ws();
    if !parser.is_eof() {
        return Err("Unexpected trailing data after JSON object".to_owned());
    }
    let obj = root
        .as_object()
        .ok_or_else(|| "Top-level JSON value must be an object".to_owned())?;

    let mut visible_formats = VisibleFormats::default();

    // Apply desired core visibility first so presets can use all 9 slots if core formats are disabled.
    if let Some(core_val) = obj_get(obj, "visible_core") {
        let items = core_val
            .as_array()
            .ok_or_else(|| "\"visible_core\" must be an array".to_owned())?;
        let mut desired = [false; 3];
        for item in items {
            if let Some(fmt) = item.as_str().and_then(format_from_key) {
                desired[fmt.index()] = true;
            }
        }
        for fmt in OutputFormat::ALL {
            if desired[fmt.index()] {
                let _ = visible_formats.set_enabled(fmt, true);
            }
        }
        for fmt in OutputFormat::ALL {
            if !desired[fmt.index()] {
                let _ = visible_formats.set_enabled(fmt, false);
            }
        }
        if let Some(presets_val) = obj_get(obj, "presets") {
            let preset_items = presets_val
                .as_array()
                .ok_or_else(|| "\"presets\" must be an array".to_owned())?;
            for item in preset_items {
                if let Some(preset) = parse_format_preset(item) {
                    let _ = visible_formats.add_preset(preset);
                }
            }
        }
        // Finish disabling any remaining unchecked core formats now that presets are loaded.
        for fmt in OutputFormat::ALL {
            if !desired[fmt.index()] {
                let _ = visible_formats.set_enabled(fmt, false);
            }
        }
    } else if let Some(presets_val) = obj_get(obj, "presets") {
        let items = presets_val
            .as_array()
            .ok_or_else(|| "\"presets\" must be an array".to_owned())?;
        for item in items {
            if let Some(preset) = parse_format_preset(item) {
                let _ = visible_formats.add_preset(preset);
            }
        }
    }

    let mut output_format = obj_get(obj, "selected_core")
        .and_then(JsonValue::as_str)
        .and_then(format_from_key)
        .unwrap_or(OutputFormat::H264);

    let active_preset = obj_get(obj, "active_preset")
        .and_then(JsonValue::as_str)
        .and_then(|name| {
            visible_formats
                .presets()
                .iter()
                .find(|p| p.enabled && p.name.eq_ignore_ascii_case(name))
                .map(|p| p.name.clone())
        });

    if active_preset.is_none() && !visible_formats.is_enabled(output_format) {
        if let Some(first_core) = visible_formats.visible().into_iter().next() {
            output_format = first_core;
        }
    }

    let mut visible_resolutions = VisibleResolutions::default();
    if let Some(core_res_val) = obj_get(obj, "visible_core_resolutions") {
        let items = core_res_val
            .as_array()
            .ok_or_else(|| "\"visible_core_resolutions\" must be an array".to_owned())?;
        let mut desired = [false; 5];
        for item in items {
            if let Some(core) = item.as_str().and_then(core_resolution_from_key) {
                desired[core.index()] = true;
            }
        }
        for core in CoreResolution::ALL {
            if desired[core.index()] {
                let _ = visible_resolutions.set_enabled(core, true);
            }
        }
        // Only disable unwanted core resolutions after adding presets if all 3 are disabled,
        // so first disable ones we can disable, then add presets, then finish disabling if needed.
        for core in CoreResolution::ALL {
            if !desired[core.index()] {
                let _ = visible_resolutions.set_enabled(core, false);
            }
        }
        if let Some(res_presets_val) = obj_get(obj, "resolution_presets") {
            let res_items = res_presets_val
                .as_array()
                .ok_or_else(|| "\"resolution_presets\" must be an array".to_owned())?;
            for item in res_items {
                if let Some(preset) = parse_resolution_preset(item) {
                    let _ = visible_resolutions.add_preset(preset);
                }
            }
        }
        for core in CoreResolution::ALL {
            if !desired[core.index()] {
                let _ = visible_resolutions.set_enabled(core, false);
            }
        }
    } else if let Some(res_presets_val) = obj_get(obj, "resolution_presets") {
        let res_items = res_presets_val
            .as_array()
            .ok_or_else(|| "\"resolution_presets\" must be an array".to_owned())?;
        for item in res_items {
            if let Some(preset) = parse_resolution_preset(item) {
                let _ = visible_resolutions.add_preset(preset);
            }
        }
    }

    let mut resolution = obj_get(obj, "selected_resolution")
        .and_then(JsonValue::as_str)
        .and_then(output_resolution_from_key)
        .unwrap_or(OutputResolution::NoChange);

    let active_resolution_preset = obj_get(obj, "active_resolution_preset")
        .and_then(JsonValue::as_str)
        .and_then(|name| {
            visible_resolutions
                .presets()
                .iter()
                .find(|p| p.enabled && p.name.eq_ignore_ascii_case(name))
                .cloned()
        });
    let active_resolution_preset_name = if let Some(preset) = active_resolution_preset {
        resolution = preset.to_output_resolution();
        Some(preset.name)
    } else {
        if let Some(core) = CoreResolution::from_output_resolution(resolution) {
            if !visible_resolutions.is_enabled(core) {
                if let Some(first_core) = visible_resolutions.visible().into_iter().next() {
                    resolution = first_core.to_output_resolution();
                } else if let Some(first_preset) = visible_resolutions.presets().first() {
                    resolution = first_preset.to_output_resolution();
                }
            }
        }
        None
    };

    Ok(PersistedSettings {
        visible_formats,
        output_format,
        active_preset,
        visible_resolutions,
        resolution,
        active_resolution_preset: active_resolution_preset_name,
    })
}

fn parse_format_preset(item: &JsonValue) -> Option<OutputPreset> {
    let preset_obj = item.as_object()?;
    let codec_str = obj_get(preset_obj, "codec").and_then(JsonValue::as_str)?;
    let codec = codec_from_key(codec_str)?;
    let hdr = obj_get(preset_obj, "hdr")
        .and_then(JsonValue::as_str)
        .and_then(hdr_from_key)
        .unwrap_or(HdrMode::Sdr);
    let mut bit_depth = obj_get(preset_obj, "bit_depth")
        .and_then(JsonValue::as_str)
        .and_then(bit_depth_from_key)
        .unwrap_or(BitDepth::Bit8);
    if hdr.requires_10bit() {
        bit_depth = BitDepth::Bit10;
    }
    let chroma = obj_get(preset_obj, "chroma")
        .and_then(JsonValue::as_str)
        .and_then(chroma_from_key)
        .unwrap_or(ChromaSubsampling::Yuv420);
    let color = ColorSettings {
        chroma,
        bit_depth,
        hdr,
    };
    let mut preset = OutputPreset::from_parts(codec, color);
    if let Some(name) = obj_get(preset_obj, "name").and_then(JsonValue::as_str) {
        let clean = name.trim();
        if !clean.is_empty() && clean.len() <= 96 {
            preset.name = clean.to_owned();
        }
    }
    if let Some(enabled) = obj_get(preset_obj, "enabled").and_then(JsonValue::as_bool) {
        preset.enabled = enabled;
    }
    Some(preset)
}

fn parse_resolution_preset(item: &JsonValue) -> Option<ResolutionPreset> {
    let obj = item.as_object()?;
    let width = obj_get(obj, "width").and_then(JsonValue::as_u32)?;
    let height = obj_get(obj, "height").and_then(JsonValue::as_u32)?;
    let name = obj_get(obj, "name").and_then(JsonValue::as_str);
    let mut preset = ResolutionPreset::from_dimensions(name, width, height);
    if let Some(enabled) = obj_get(obj, "enabled").and_then(JsonValue::as_bool) {
        preset.enabled = enabled;
    }
    Some(preset)
}

fn core_resolution_to_key(core: CoreResolution) -> &'static str {
    match core {
        CoreResolution::SameAsOriginal => "original",
        CoreResolution::P720 => "720p",
        CoreResolution::P1080 => "1080p",
        CoreResolution::P1440 => "1440p",
        CoreResolution::P2160 => "4k",
    }
}

fn core_resolution_from_key(key: &str) -> Option<CoreResolution> {
    match key.to_ascii_lowercase().as_str() {
        "original" | "same_as_original" | "no_change" => Some(CoreResolution::SameAsOriginal),
        "720p" => Some(CoreResolution::P720),
        "1080p" => Some(CoreResolution::P1080),
        "1440p" => Some(CoreResolution::P1440),
        "4k" | "2160p" => Some(CoreResolution::P2160),
        _ => None,
    }
}

fn output_resolution_to_key(res: OutputResolution) -> String {
    match res {
        OutputResolution::NoChange => "original".to_owned(),
        OutputResolution::P720 => "720p".to_owned(),
        OutputResolution::P1080 => "1080p".to_owned(),
        OutputResolution::P1440 => "1440p".to_owned(),
        OutputResolution::P2160 => "4k".to_owned(),
        OutputResolution::Custom { width, height } => format!("custom:{width}x{height}"),
    }
}

fn output_resolution_from_key(key: &str) -> Option<OutputResolution> {
    if let Some(core) = core_resolution_from_key(key) {
        return Some(core.to_output_resolution());
    }
    let rest = key.strip_prefix("custom:")?;
    let (w, h) = rest.split_once('x').or_else(|| rest.split_once('X'))?;
    let width = w.trim().parse::<u32>().ok()?;
    let height = h.trim().parse::<u32>().ok()?;
    Some(OutputResolution::custom(width, height))
}

fn format_to_key(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::H264 => "h264",
        OutputFormat::Hevc => "hevc",
        OutputFormat::Av1 => "av1",
    }
}

fn format_from_key(key: &str) -> Option<OutputFormat> {
    match key.to_ascii_lowercase().as_str() {
        "h264" | "h.264" => Some(OutputFormat::H264),
        "hevc" | "h265" | "h.265" => Some(OutputFormat::Hevc),
        "av1" => Some(OutputFormat::Av1),
        _ => None,
    }
}

fn codec_to_key(codec: &PresetCodec) -> String {
    match codec {
        PresetCodec::Core(fmt) => format!("core:{}", format_to_key(*fmt)),
        PresetCodec::Custom(name) => format!("custom:{name}"),
    }
}

fn codec_from_key(key: &str) -> Option<PresetCodec> {
    if let Some(core) = key.strip_prefix("core:") {
        return format_from_key(core).map(PresetCodec::Core);
    }
    if let Some(custom) = key.strip_prefix("custom:") {
        let trimmed = custom.trim();
        if crate::settings::is_valid_encoder_name(trimmed) {
            return Some(PresetCodec::Custom(trimmed.to_owned()));
        }
    }
    None
}

fn hdr_to_key(hdr: HdrMode) -> &'static str {
    match hdr {
        HdrMode::Sdr => "sdr",
        HdrMode::Preserve => "preserve",
        HdrMode::Hdr10 => "hdr10",
        HdrMode::Hlg => "hlg",
    }
}

fn hdr_from_key(key: &str) -> Option<HdrMode> {
    match key.to_ascii_lowercase().as_str() {
        "sdr" => Some(HdrMode::Sdr),
        "preserve" | "src" => Some(HdrMode::Preserve),
        "hdr10" => Some(HdrMode::Hdr10),
        "hlg" => Some(HdrMode::Hlg),
        _ => None,
    }
}

fn bit_depth_to_key(depth: BitDepth) -> &'static str {
    match depth {
        BitDepth::Bit8 => "8",
        BitDepth::Bit10 => "10",
    }
}

fn bit_depth_from_key(key: &str) -> Option<BitDepth> {
    match key.to_ascii_lowercase().as_str() {
        "8" | "8bit" | "8-bit" => Some(BitDepth::Bit8),
        "10" | "10bit" | "10-bit" => Some(BitDepth::Bit10),
        _ => None,
    }
}

fn chroma_to_key(chroma: ChromaSubsampling) -> &'static str {
    chroma.short_label()
}

fn chroma_from_key(key: &str) -> Option<ChromaSubsampling> {
    match key.to_ascii_lowercase().as_str() {
        "4:2:0" | "420" | "yuv420" => Some(ChromaSubsampling::Yuv420),
        "4:2:2" | "422" | "yuv422" => Some(ChromaSubsampling::Yuv422),
        "4:4:4" | "444" | "yuv444" => Some(ChromaSubsampling::Yuv444),
        _ => None,
    }
}

fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// --- Minimal zero-dependency strict JSON parser ---

enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_u32(&self) -> Option<u32> {
        match self {
            Self::Number(raw) => raw.parse::<u32>().ok(),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            Self::Object(entries) => Some(entries.as_slice()),
            _ => None,
        }
    }
}

fn obj_get<'a>(entries: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        if self.depth > 32 {
            return Err("JSON nesting depth exceeded".to_owned());
        }
        self.skip_ws();
        let b = self.peek().ok_or_else(|| "Unexpected end of JSON".to_owned())?;
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.expect_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.expect_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.expect_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("Unexpected token at byte {}", self.pos)),
        }
    }

    fn expect_literal(&mut self, lit: &[u8], val: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("Invalid literal at byte {}", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(format!("Invalid number at byte {start}"));
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(format!("Invalid number fraction at byte {start}"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(format!("Invalid number exponent at byte {start}"));
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| format!("Invalid number at byte {start}"))?;
        Ok(JsonValue::Number(raw.to_owned()))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("Expected '\"' at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "Unterminated escape sequence".to_owned())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if let Some(ch) = char::from_u32(u32::from(code)) {
                            out.push(ch);
                        }
                    }
                    _ => return Err(format!("Invalid escape at byte {}", self.pos)),
                }
            } else if b < 0x20 {
                return Err(format!("Unescaped control character at byte {}", self.pos));
            } else {
                let rest = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| "Invalid UTF-8 in JSON string".to_owned())?;
                let ch = rest.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("Unterminated JSON string".to_owned())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("Incomplete \\u escape".to_owned());
        }
        let slice = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| "Invalid \\u escape".to_owned())?;
        self.pos += 4;
        u16::from_str_radix(slice, 16).map_err(|_| "Invalid hex in \\u escape".to_owned())
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        self.depth += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(format!("Expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        self.depth += 1;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("Expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(format!("Expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_presets_visible_core_and_active_selection() {
        let mut visible = VisibleFormats::default();
        assert!(visible.add_preset(OutputPreset::from_parts(
            PresetCodec::Custom("libaom-av2".to_owned()),
            ColorSettings::default(),
        )));
        assert!(visible.add_preset(OutputPreset::from_parts(
            PresetCodec::Core(OutputFormat::Hevc),
            ColorSettings {
                chroma: ChromaSubsampling::Yuv444,
                bit_depth: BitDepth::Bit10,
                hdr: HdrMode::Hdr10,
            },
        )));
        assert!(visible.set_enabled(OutputFormat::H264, false));

        let mut visible_resolutions = VisibleResolutions::default();
        assert!(visible_resolutions.add_preset(ResolutionPreset::from_dimensions(
            Some("1440p"),
            2560,
            1440,
        )));
        assert!(visible_resolutions.set_enabled(CoreResolution::P720, false));

        let original = PersistedSettings {
            visible_formats: visible,
            output_format: OutputFormat::Hevc,
            active_preset: Some("AV2-SDR-8BIT-4:2:0".to_owned()),
            visible_resolutions,
            resolution: OutputResolution::custom(2560, 1440),
            active_resolution_preset: Some("1440p".to_owned()),
        };

        let json = serialize_json_settings(&original);
        assert!(json.contains("\"AV2-SDR-8BIT-4:2:0\""));
        assert!(json.contains("\"custom:libaom-av2\""));
        assert!(json.contains("\"HEVC-HDR10-10BIT-4:4:4\""));
        assert!(json.contains("\"core:hevc\""));
        assert!(json.contains("\"1440p\""));
        assert!(json.contains("\"width\": 2560"));

        let parsed = parse_json_settings(&json).expect("serialized JSON must parse cleanly");
        assert_eq!(parsed, original);
    }

    #[test]
    fn file_save_and_load_work_atomically_and_ignore_missing_file() {
        let dir = std::env::temp_dir().join(format!(
            "converter-settings-store-{}",
            std::process::id(),
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SETTINGS_FILENAME);

        assert_eq!(load_from_path(&path).unwrap(), None);

        let mut settings = PersistedSettings::default();
        settings.visible_formats.add_preset(OutputPreset::from_parts(
            PresetCodec::Custom("libsvtav1".to_owned()),
            ColorSettings {
                chroma: ChromaSubsampling::Yuv420,
                bit_depth: BitDepth::Bit10,
                hdr: HdrMode::Hlg,
            },
        ));
        settings.active_preset = Some("SVT-AV1-HLG-10BIT-4:2:0".to_owned());

        save_to_path(&path, &settings).unwrap();
        let loaded = load_from_path(&path).unwrap().expect("saved file must load");
        assert_eq!(loaded, settings);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parser_enforces_invariants_and_rejects_invalid_encoders() {
        let raw = r#"{
            "version": 1,
            "visible_core": [],
            "selected_core": "av1",
            "active_preset": "MISSING",
            "presets": [
                { "name": "BAD", "codec": "custom:bad;rm -rf", "hdr": "sdr", "bit_depth": "8", "chroma": "4:2:0" },
                { "name": "AV2-HDR10-10BIT-4:2:0", "codec": "custom:libaom-av2", "hdr": "hdr10", "bit_depth": "8", "chroma": "4:2:0" }
            ]
        }"#;
        let parsed = parse_json_settings(raw).unwrap();
        assert_eq!(parsed.visible_formats.visible(), Vec::<OutputFormat>::new());
        assert_eq!(parsed.visible_formats.presets().len(), 1);
        assert_eq!(
            parsed.visible_formats.presets()[0].color.effective_bit_depth(),
            BitDepth::Bit10
        );
        assert_eq!(parsed.active_preset, None);

        // If no presets AND empty visible_core, at least one built-in format stays enabled.
        let empty = r#"{ "visible_core": [], "presets": [] }"#;
        let parsed_empty = parse_json_settings(empty).unwrap();
        assert!(parsed_empty.visible_formats.enabled_count() >= 1);
    }
}
