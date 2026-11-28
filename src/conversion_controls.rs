use crate::gpu::GpuBrand;
use super::OutputFormat;

/// Preference travel, not a prediction of bytes, speed, or equal encoder quality.
const FULL_TRAVEL: u16 = 60;
/// H.264 compatibility constants. Codec-aware code uses quality_range instead.
pub const MIN_QUALITY: u8 = 20;
pub const MAX_QUALITY: u8 = 30;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QualityRange {
    pub minimum: u8,
    pub maximum: u8,
    pub default: u8,
}

pub fn quality_range(format: OutputFormat) -> QualityRange {
    match format {
        OutputFormat::H264 => QualityRange { minimum: 20, maximum: 30, default: 23 },
        OutputFormat::Hevc => QualityRange { minimum: 22, maximum: 35, default: 28 },
        OutputFormat::Av1 => QualityRange { minimum: 28, maximum: 45, default: 32 },
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConversionControl { Quality, Speed, Size }

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CpuSpeed {
    VerySlow,
    Slower,
    #[default]
    Slow,
    Medium,
    Fast,
}

impl CpuSpeed {
    pub const ALL: [Self; 5] = [
        Self::VerySlow, Self::Slower, Self::Slow, Self::Medium, Self::Fast,
    ];

    pub fn index(self) -> u8 {
        match self {
            Self::VerySlow => 0, Self::Slower => 1, Self::Slow => 2,
            Self::Medium => 3, Self::Fast => 4,
        }
    }

    pub fn preset(self) -> &'static str {
        match self {
            Self::VerySlow => "veryslow", Self::Slower => "slower", Self::Slow => "slow",
            Self::Medium => "medium", Self::Fast => "fast",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkedControls {
    format: OutputFormat,
    backend: Option<GpuBrand>,
    quality: u8,
    speed_ticks: u16,
    manual_order: Vec<ConversionControl>,
}

impl Default for LinkedControls {
    fn default() -> Self {
        // ConversionSettings requests a GPU by default. The application resolves
        // availability and synchronizes to the actual CPU/GPU scenario before use.
        Self::for_scenario(OutputFormat::H264, Some(GpuBrand::Nvidia))
    }
}

#[derive(Clone, Debug)]
pub struct ManualAdjustment {
    origin: LinkedControls,
    control: ConversionControl,
    touched: bool,
}

impl ManualAdjustment {
    pub fn control(&self) -> ConversionControl { self.control }

    pub fn value(&self, controls: &LinkedControls, speed_positions: u8) -> u8 {
        match self.control {
            ConversionControl::Quality => controls.quality_crf(),
            ConversionControl::Speed => controls.speed_index(speed_positions),
            ConversionControl::Size => controls.size_level_for(speed_positions),
        }
    }

    pub fn limits(&self, speed_positions: u8) -> (u8, u8) {
        match self.control {
            ConversionControl::Quality => self.origin.quality_limits(),
            ConversionControl::Speed => (0, speed_positions.clamp(2, 61) - 1),
            ConversionControl::Size => (0, 60),
        }
    }

    pub fn update(
        &mut self, controls: &mut LinkedControls, value: u8, speed_positions: u8,
    ) -> bool {
        if controls.format != self.origin.format || controls.backend != self.origin.backend {
            return false;
        }
        let positions = speed_positions.clamp(2, 61);
        let (minimum, maximum) = self.origin.quality_limits();
        let value = match self.control {
            ConversionControl::Quality => value.clamp(minimum, maximum),
            ConversionControl::Speed => value.min(positions - 1),
            ConversionControl::Size => value.min(60),
        };
        let mut next = self.origin.clone();
        if self.value(&self.origin, positions) != value {
            match self.control {
                ConversionControl::Quality => next.quality = value,
                ConversionControl::Speed => next.speed_ticks = LinkedControls::speed_tick(value, positions),
                ConversionControl::Size => next.choose_size(value, positions),
            }
        }
        self.touched |= next.quality != self.origin.quality || next.speed_ticks != self.origin.speed_ticks;
        if self.touched { next.record_manual(self.control); }
        if *controls == next { false } else { *controls = next; true }
    }
}

impl LinkedControls {
    pub fn for_scenario(format: OutputFormat, backend: Option<GpuBrand>) -> Self {
        let positions = crate::conversion_profiles::speed_presets_for(format, backend).len() as u8;
        // Native AV1 CPU fast is the application's cpu-used 6 choice, not a
        // claim of equivalence to a named x264/x265 or GPU preset.
        let index = if backend.is_some() { 0 } else if format == OutputFormat::Av1 { 3 } else { 4 };
        Self {
            format, backend, quality: quality_range(format).default,
            speed_ticks: Self::speed_tick(index, positions),
            manual_order: Vec::new(),
        }
    }

    pub fn output_format(&self) -> OutputFormat { self.format }

    pub fn scenario_backend(&self) -> Option<GpuBrand> { self.backend }

    pub fn quality_limits(&self) -> (u8, u8) {
        let range = quality_range(self.format);
        (range.minimum, range.maximum)
    }

    pub fn synchronize_scenario(&mut self, format: OutputFormat, backend: Option<GpuBrand>) -> bool {
        if self.format == format && self.backend == backend {
            return false;
        }
        *self = Self::for_scenario(format, backend);
        true
    }

    /// A caller that changed only Output format receives the new codec defaults,
    /// never an out-of-range value inherited from a different codec. A same-codec
    /// CPU fallback does not reset the selected scenario's immutable controls.
    pub fn effective_for_format(&self, format: OutputFormat) -> Self {
        if self.format == format { self.clone() } else { Self::for_scenario(format, self.backend) }
    }

    pub fn latest_manual_control(&self) -> Option<ConversionControl> {
        self.manual_order.last().copied()
    }

    pub fn manually_adjusted(&self, control: ConversionControl) -> bool {
        self.manual_order.contains(&control)
    }

    pub fn begin_adjustment(&self, control: ConversionControl) -> ManualAdjustment {
        ManualAdjustment { origin: self.clone(), control, touched: false }
    }

    pub fn quality_crf(&self) -> u8 { self.quality }

    pub fn cpu_speed(&self) -> CpuSpeed {
        CpuSpeed::ALL[self.speed_index(5) as usize]
    }

    pub fn speed_index(&self, positions: u8) -> u8 {
        let intervals = u16::from(positions.clamp(2, 61) - 1);
        ((self.speed_ticks * intervals + FULL_TRAVEL / 2) / FULL_TRAVEL) as u8
    }

    pub fn size_level(&self) -> u8 {
        self.balanced_size(self.quality, self.speed_ticks)
    }

    pub fn size_level_for(&self, positions: u8) -> u8 {
        self.balanced_size(self.quality, Self::speed_tick(self.speed_index(positions), positions))
    }

    pub fn set_quality_crf(&mut self, quality: u8) -> bool {
        let (minimum, maximum) = self.quality_limits();
        let quality = quality.clamp(minimum, maximum);
        if quality == self.quality { return false; }
        self.quality = quality;
        self.record_manual(ConversionControl::Quality);
        true
    }

    pub fn set_cpu_speed(&mut self, speed: CpuSpeed) -> bool {
        self.set_speed_index(speed.index(), 5)
    }

    pub fn set_speed_index(&mut self, index: u8, positions: u8) -> bool {
        let positions = positions.clamp(2, 61);
        let index = index.min(positions - 1);
        if self.speed_index(positions) == index { return false; }
        self.speed_ticks = Self::speed_tick(index, positions);
        self.record_manual(ConversionControl::Speed);
        true
    }

    pub fn set_size_level(&mut self, level: u8) -> bool {
        if level.min(60) == self.size_level_for(5) { return false; }
        let before = (self.quality, self.speed_ticks);
        self.choose_size(level.min(60), 5);
        if before == (self.quality, self.speed_ticks) { return false; }
        self.record_manual(ConversionControl::Size);
        true
    }

    fn speed_tick(index: u8, positions: u8) -> u16 {
        let intervals = u16::from(positions.clamp(2, 61) - 1);
        (u16::from(index).min(intervals) * FULL_TRAVEL + intervals / 2) / intervals
    }

    fn quality_ticks(&self, quality: u8) -> u16 {
        let range = quality_range(self.format);
        let span = u16::from(range.maximum - range.minimum);
        (u16::from(range.maximum - quality.clamp(range.minimum, range.maximum)) * FULL_TRAVEL
            + span / 2) / span
    }

    fn balanced_size(&self, quality: u8, speed: u16) -> u8 {
        (FULL_TRAVEL - (self.quality_ticks(quality) + speed).div_ceil(2)) as u8
    }

    fn record_manual(&mut self, control: ConversionControl) {
        self.manual_order.retain(|previous| *previous != control);
        self.manual_order.push(control);
    }

    fn choose_size(&mut self, requested: u8, positions: u8) {
        let positions = positions.clamp(2, 61);
        let (minimum, maximum) = self.quality_limits();
        let origin_quality = self.quality_ticks(self.quality);
        let origin_index = self.speed_index(positions);
        let origin_speed = Self::speed_tick(origin_index, positions);
        let current_size = self.balanced_size(self.quality, origin_speed);
        if requested == current_size { return; }
        let protected = self.manual_order.iter().rev().copied().find(|control| {
            matches!(control, ConversionControl::Quality | ConversionControl::Speed)
        });
        let smaller = requested > current_size;
        let movement = |quality: u8, index: u8| {
            let quality_delta = self.quality_ticks(quality).abs_diff(origin_quality);
            let speed_delta = Self::speed_tick(index, positions).abs_diff(origin_speed);
            let preference_cost = match protected {
                Some(ConversionControl::Quality) => quality_delta,
                Some(ConversionControl::Speed) => speed_delta,
                _ => 0,
            };
            (
                preference_cost,
                u32::from(quality_delta).pow(2) + u32::from(speed_delta).pow(2),
                quality_delta, index,
            )
        };
        // Use one ordered path from the gesture origin; never independently
        // optimize adjacent requests into reversing quality/speed movements.
        let mut quality = self.quality;
        let mut index = origin_index;
        let mut best = (quality, index);
        let mut best_score = (current_size.abs_diff(requested), movement(quality, index));
        loop {
            let next_quality = if smaller {
                (quality < maximum).then(|| (quality + 1, index))
            } else {
                (quality > minimum).then(|| (quality - 1, index))
            };
            let next_speed = if smaller {
                (index > 0).then(|| (quality, index - 1))
            } else {
                (index + 1 < positions).then(|| (quality, index + 1))
            };
            let Some((next_quality, next_index)) = next_quality.into_iter().chain(next_speed)
                .min_by_key(|(quality, index)| movement(*quality, *index))
            else { break; };
            quality = next_quality;
            index = next_index;
            let size = self.balanced_size(quality, Self::speed_tick(index, positions));
            let score = (size.abs_diff(requested), movement(quality, index));
            if score < best_score { best = (quality, index); best_score = score; }
        }
        self.quality = best.0;
        self.speed_ticks = Self::speed_tick(best.1, positions);
    }
}

#[cfg(test)]
#[path = "conversion_controls_tests.rs"]
mod tests;