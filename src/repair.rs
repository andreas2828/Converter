use crate::settings::OutputResolution;

// Publish crop's link SAR on each frame before scaling/upload and again after
// download, without the small rational bound imposed by setsar's default max.
const ASPECT_SYNC_FILTER: &str = "setsar=sar:max=2147483647";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepairSettings {
    pub deflicker: bool,
    pub deflicker_frames: u8,
    pub denoise: bool,
    pub denoise_strength: u8,
    pub deshake: bool,
    // Internal legacy fallback search/crop; no longer exposed as the UI value.
    pub deshake_range: u8,
    pub deshake_smoothing: u8,
    // None retains conservative automatic detection. Some is an explicit
    // user choice, not a metadata-derived reclassification of the source.
    pub deinterlace_override: Option<crate::source_inspection::FieldOrder>,
    pub forced_deinterlacer: crate::deinterlace::Method,
}

impl Default for RepairSettings {
    fn default() -> Self {
        Self {
            deflicker: false, deflicker_frames: 10,
            denoise: false, denoise_strength: 2,
            deshake: false, deshake_range: 16, deshake_smoothing: 25,
            deinterlace_override: None,
            forced_deinterlacer: crate::deinterlace::Method::AutoBwdif,
        }
    }
}

impl RepairSettings {
    pub fn enabled_names(&self) -> Vec<&'static str> {
        [
            (self.deflicker, "deflicker"),
            (self.denoise, "hqdn3d"),
            (self.deshake, "deshake"),
        ].into_iter().filter_map(|(enabled, name)| enabled.then_some(name)).collect()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.forced_deinterlacer != crate::deinterlace::Method::AutoBwdif
            && self.deinterlace_override != Some(crate::source_inspection::FieldOrder::TopFirst)
        {
            return Err("Comparison deinterlacers require an explicit TFF selection".to_owned());
        }
        if self.deflicker && !(2..=30).contains(&self.deflicker_frames) {
            return Err("Repair Deflicker window must be 2-30 frames".to_owned());
        }
        if self.denoise && !(1..=6).contains(&self.denoise_strength) {
            return Err("Repair Denoise strength must be 1-6".to_owned());
        }
        if self.deshake && self.deshake_smoothing > 100 {
            return Err("Repair Deshake smoothing must be 0-100 frames".to_owned());
        }
        if self.deshake && ![16, 32, 48, 64].contains(&self.deshake_range) {
            return Err("Repair Deshake range must be 16, 32, 48, or 64 pixels".to_owned());
        }
        Ok(())
    }

    pub fn describe_failure(&self, error: &str) -> String {
        let names = self.enabled_names();
        if names.is_empty() { return error.to_owned(); }
        format!(
            "Conversion failed with Repair enabled [{}]. The selected FFmpeg must support these filters/options. {error}",
            names.join(", "),
        )
    }
}

/// The fixed crop removed `removed` pixels from each dimension. Reconstruct the
/// pre-crop canvas arithmetically, then resize directly to the final target.
/// Resolution limits remain shrink-only relative to that original canvas, not
/// the smaller cropped picture. Both target dimensions are even; no pad follows.
fn deshake_resize_filter(
    resolution: OutputResolution, cuda: bool, removed: u16,
) -> String {
    let original_width = format!("iw+{removed}");
    let original_height = format!("ih+{removed}");
    let factor = match resolution {
        OutputResolution::NoChange => "1".to_owned(),
        OutputResolution::P720 => format!(
            "min(1,min(1280/max({original_width},{original_height}),720/min({original_width},{original_height})))"
        ),
        OutputResolution::P1080 => format!(
            "min(1,min(1920/max({original_width},{original_height}),1080/min({original_width},{original_height})))"
        ),
        OutputResolution::P1440 => format!(
            "min(1,min(2560/max({original_width},{original_height}),1440/min({original_width},{original_height})))"
        ),
        OutputResolution::P2160 => format!(
            "min(1,min(3840/max({original_width},{original_height}),2160/min({original_width},{original_height})))"
        ),
        OutputResolution::Custom { width, height } => {
            let width = width.clamp(
                crate::settings::CUSTOM_RESOLUTION_MIN,
                crate::settings::CUSTOM_RESOLUTION_MAX,
            );
            let height = height.clamp(
                crate::settings::CUSTOM_RESOLUTION_MIN,
                crate::settings::CUSTOM_RESOLUTION_MAX,
            );
            format!(
                "min(1,min({width}/({original_width}),{height}/({original_height})))"
            )
        }
    };
    let width = format!("max(2,trunc(({original_width})*({factor})/2)*2)");
    let height = format!("max(2,trunc(({original_height})*({factor})/2)*2)");
    if cuda {
        format!(
            "format=nv12,hwupload_cuda,scale_cuda=w='{width}':h='{height}':interp_algo=lanczos,hwdownload,format=nv12"
        )
    } else {
        format!("scale=w='{width}':h='{height}':flags=lanczos")
    }
}

/// Software repair precedes resizing. Without Deshake, retain the established
/// resize/padding chain exactly. Deshake instead owns one fixed crop and one
/// final resize, with no restoration resize followed by another resize or pad.
pub fn filter_chain(
    repair: &RepairSettings, resolution: OutputResolution, cuda: bool,
) -> Result<String, String> {
    filter_chain_with_color(repair, resolution, cuda, crate::settings::ColorSettings::default())
}

pub fn filter_chain_with_color(
    repair: &RepairSettings,
    resolution: OutputResolution,
    cuda: bool,
    color: crate::settings::ColorSettings,
) -> Result<String, String> {
    filter_chain_with_options(
        repair,
        resolution,
        cuda,
        color,
        crate::settings::VideoRotation::Auto,
    )
}

pub fn filter_chain_with_options(
    repair: &RepairSettings,
    resolution: OutputResolution,
    cuda: bool,
    color: crate::settings::ColorSettings,
    rotation: crate::settings::VideoRotation,
) -> Result<String, String> {
    repair.validate()?;
    // Preserve full 10-bit / 4:2:2 / 4:4:4 fidelity by avoiding 8-bit nv12 CUDA upload.
    let use_cuda = cuda && color.uses_default_8bit_420();
    let mut filters = Vec::new();
    if !repair.enabled_names().is_empty() {
        filters.push(format!("format={}", color.cpu_pix_fmt()));
    }
    if repair.deflicker {
        filters.push(format!("deflicker=size={}:mode=am", repair.deflicker_frames));
    }
    if repair.denoise {
        let strength = f64::from(repair.denoise_strength);
        filters.push(format!(
            "hqdn3d={strength:.3}:{:.3}:{:.3}:{:.3}",
            strength * 0.75, strength * 1.5, strength * 1.125,
        ));
    }
    if let Some(rot) = rotation.vf_filter() {
        filters.push(rot.to_owned());
    }
    if repair.deshake {
        let margin = repair.deshake_range;
        let removed = u16::from(margin) * 2;
        // The crop is fixed for the clip. Original-image fallback is only a
        // safeguard for exposed samples: no zero-chroma fill, mirror, or clamp.
        // It is not a guarantee that this fixed margin covers every transform.
        filters.push(format!(
            "deshake=rx={margin}:ry={margin}:edge=original"
        ));
        // Impossible crops fail explicitly; never reduce the requested margin.
        filters.push(format!(
            "crop=w=iw-{removed}:h=ih-{removed}:x={margin}:y={margin}:keep_aspect=1:exact=1"
        ));
        filters.push(ASPECT_SYNC_FILTER.to_owned());
        filters.push(deshake_resize_filter(resolution, use_cuda, removed));
        filters.push(ASPECT_SYNC_FILTER.to_owned());
    } else {
        filters.push(if use_cuda {
            crate::conversion::cuda_resolution_filter(resolution)
        } else {
            crate::conversion::resolution_filter(resolution)
        });
    }
    Ok(filters.join(","))
}

/// Motion compensation owns zoom; follow it with one final resize and no pad.
/// The caller supplies only an application-generated relative motion filename.
pub(crate) fn vidstab_tail(
    resolution: OutputResolution, cuda: bool, motion_file: &str, smoothing: u8,
) -> String {
    format!(
        "vidstabtransform=input={motion_file}:smoothing={smoothing}:zoom=0:optzoom=1,{ASPECT_SYNC_FILTER},{},{ASPECT_SYNC_FILTER}",
        deshake_resize_filter(resolution, cuda, 0),
    )
}

#[cfg(test)]
#[path = "repair_tests.rs"]
mod tests;

#[cfg(test)]
mod deinterlace_override_tests {
    #[test]
    fn smoothing_defaults_to_25_is_snapshotted_and_does_not_control_fallback_crop() {
        let mut settings = crate::settings::ConversionSettings::default();
        assert_eq!(settings.repair.deshake_smoothing, 25);
        settings.repair.deshake = true;
        let original = filter_chain(&settings.repair, OutputResolution::NoChange, false).unwrap();
        for smoothing in [0, 1, 25, 37, 60, 100] {
            settings.repair.deshake_smoothing = smoothing;
            assert!(settings.repair.validate().is_ok());
            let snapshot = settings.clone();
            settings.repair.deshake_smoothing = 25;
            assert_eq!(snapshot.repair.deshake_smoothing, smoothing);
            assert_eq!(
                filter_chain(&snapshot.repair, OutputResolution::NoChange, false).unwrap(),
                original,
            );
            for cuda in [false, true] {
                let tail = vidstab_tail(OutputResolution::NoChange, cuda, "motions.trf", smoothing);
                assert!(tail.contains(&format!(":smoothing={smoothing}:zoom=0:optzoom=1,")));
                assert!(!tail.contains("crop=") && !tail.contains("pad="));
            }
        }
        settings.repair.deshake_smoothing = 101;
        assert!(settings.repair.validate().is_err());
        settings.repair.deshake = false;
        assert!(settings.repair.validate().is_ok());
    }
    use super::*;
    use crate::source_inspection::FieldOrder;

    #[test]
    fn automatic_deinterlacing_remains_the_default_and_overrides_are_snapshotted() {
        let mut settings = crate::settings::ConversionSettings::default();
        assert_eq!(settings.repair.deinterlace_override, None);
        for order in [FieldOrder::TopFirst, FieldOrder::BottomFirst] {
            settings.repair.deinterlace_override = Some(order);
            let snapshot = settings.clone();
            settings.repair.deinterlace_override = None;
            assert_eq!(snapshot.repair.deinterlace_override, Some(order));
            assert_eq!(settings.repair.deinterlace_override, None);
        }
    }

    #[test]
    fn field_order_override_does_not_change_the_repair_or_resize_filter_itself() {
        let automatic = RepairSettings::default();
        for order in [FieldOrder::TopFirst, FieldOrder::BottomFirst] {
            let forced = RepairSettings {
                deinterlace_override: Some(order),
                ..automatic
            };
            for resolution in OutputResolution::ALL {
                for cuda in [false, true] {
                    assert_eq!(
                        filter_chain(&forced, resolution, cuda).unwrap(),
                        filter_chain(&automatic, resolution, cuda).unwrap(),
                    );
                }
            }
        }
    }
}