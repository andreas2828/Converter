use super::*;

fn assert_valid(controls: &LinkedControls) {
    let range = quality_range(controls.output_format());
    assert!((range.minimum..=range.maximum).contains(&controls.quality_crf()));
    assert!(controls.speed_ticks <= FULL_TRAVEL);
    assert!(controls.size_level() <= 60);
    assert_eq!(controls.size_level(),
        60 - (controls.quality_ticks(controls.quality) + controls.speed_ticks).div_ceil(2) as u8);
    assert!(controls.manual_order.len() <= 3);
    for (index, control) in controls.manual_order.iter().enumerate() {
        assert!(!controls.manual_order[..index].contains(control));
    }
}

#[test]
fn codec_ranges_and_default_quality_match_the_explicit_request() {
    assert_eq!(quality_range(OutputFormat::H264), QualityRange { minimum: 20, maximum: 30, default: 23 });
    assert_eq!(quality_range(OutputFormat::Hevc), QualityRange { minimum: 22, maximum: 35, default: 28 });
    assert_eq!(quality_range(OutputFormat::Av1), QualityRange { minimum: 28, maximum: 45, default: 32 });
}

#[test]
fn defaults_use_codec_quality_gpu_slowest_cpu_fast_and_derived_size_without_manual_history() {
    for format in OutputFormat::ALL {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let controls = LinkedControls::for_scenario(format, backend);
            let presets = crate::conversion_profiles::speed_presets_for(format, backend);
            let expected_index = if backend.is_some() { 0 } else if format == OutputFormat::Av1 { 3 } else { 4 };
            assert_eq!(controls.quality_crf(), quality_range(format).default);
            assert_eq!(controls.speed_index(presets.len() as u8), expected_index);
            if backend.is_none() {
                assert_eq!(presets[expected_index as usize],
                    if format == OutputFormat::Av1 { "6" } else { "fast" });
            }
            assert!(controls.manual_order.is_empty());
            assert_valid(&controls);
            assert_eq!(controls.size_level_for(presets.len() as u8), controls.size_level());
        }
    }
    assert_eq!(LinkedControls::default().quality_crf(), 23);
    assert_eq!(LinkedControls::default().size_level(), 39);
}

#[test]
fn actual_codec_backend_and_gpu_brand_changes_reset_once_and_unchanged_scenarios_preserve_manual_values() {
    let mut controls = LinkedControls::default();
    for format in OutputFormat::ALL {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let changed = controls.output_format() != format || controls.scenario_backend() != backend;
            assert_eq!(controls.synchronize_scenario(format, backend), changed);
            let defaults = LinkedControls::for_scenario(format, backend);
            assert_eq!(controls, defaults);
            controls.set_quality_crf(quality_range(format).maximum);
            controls.set_speed_index(1, 5);
            let manual = controls.clone();
            assert!(!controls.synchronize_scenario(format, backend));
            assert_eq!(controls, manual);
            // Restore only this test's origin for the next distinct transition.
            controls = defaults;
        }
    }
}

#[test]
fn changing_only_a_caller_format_uses_that_codecs_defaults_without_mutating_the_original() {
    let mut controls = LinkedControls::for_scenario(OutputFormat::H264, None);
    controls.set_quality_crf(30);
    let snapshot = controls.clone();
    let av1 = controls.effective_for_format(OutputFormat::Av1);
    assert_eq!(av1.quality_crf(), 32);
    assert_eq!(av1.speed_index(5), 3);
    assert_eq!(controls, snapshot);
    assert_eq!(snapshot.quality_crf(), 30);
}

#[test]
fn four_corners_match_the_described_balance_for_every_codec_and_backend_step_count() {
    for format in OutputFormat::ALL {
        let range = quality_range(format);
        for positions in [3, 5, 7] {
            for (quality, speed, expected) in [
                (range.minimum, 0, 30), (range.minimum, positions - 1, 0),
                (range.maximum, 0, 60), (range.maximum, positions - 1, 30),
            ] {
                let mut controls = LinkedControls::for_scenario(format, None);
                controls.set_quality_crf(quality);
                controls.set_speed_index(speed, positions);
                assert_eq!(controls.quality_crf(), quality);
                assert_eq!(controls.speed_index(positions), speed);
                assert_eq!(controls.size_level_for(positions), expected);
                assert_valid(&controls);
            }
        }
    }
}

#[test]
fn integer_quality_clamps_to_each_codec_and_preserves_the_other_native_choice() {
    for format in OutputFormat::ALL {
        let range = quality_range(format);
        let mut controls = LinkedControls::for_scenario(format, None);
        let speed = controls.speed_ticks;
        for quality in range.minimum..=range.maximum {
            controls.set_quality_crf(quality);
            assert_eq!(controls.quality_crf(), quality);
            assert_eq!(controls.speed_ticks, speed);
            assert_valid(&controls);
        }
        controls.set_quality_crf(0);
        assert_eq!(controls.quality_crf(), range.minimum);
        controls.set_quality_crf(u8::MAX);
        assert_eq!(controls.quality_crf(), range.maximum);
    }
}

#[test]
fn speed_steps_are_native_and_do_not_change_codec_quality() {
    for format in OutputFormat::ALL {
        for positions in [3, 5, 7] {
            let mut controls = LinkedControls::for_scenario(format, None);
            for index in 0..positions {
                controls.set_speed_index(index, positions);
                assert_eq!(controls.speed_index(positions), index);
                assert_eq!(controls.quality_crf(), quality_range(format).default);
                assert_valid(&controls);
            }
        }
    }
    assert_eq!(CpuSpeed::ALL.map(CpuSpeed::preset), ["veryslow", "slower", "slow", "medium", "fast"]);
}

#[test]
fn quality_and_speed_movements_recompute_relative_size_monotonically() {
    for format in OutputFormat::ALL {
        let range = quality_range(format);
        for positions in [3, 5, 7] {
            let mut controls = LinkedControls::for_scenario(format, None);
            controls.set_quality_crf(range.minimum);
            controls.set_speed_index(positions - 1, positions);
            let mut previous = 0;
            for quality in range.minimum..=range.maximum {
                controls.set_quality_crf(quality);
                assert!(controls.size_level_for(positions) >= previous);
                previous = controls.size_level_for(positions);
            }
            for speed in (0..positions).rev() {
                controls.set_speed_index(speed, positions);
                assert!(controls.size_level_for(positions) >= previous);
                previous = controls.size_level_for(positions);
            }
            assert_eq!(previous, 60);
        }
    }
}

#[test]
fn inverse_size_soft_preferences_never_lock_out_an_endpoint() {
    for format in OutputFormat::ALL {
        let range = quality_range(format);
        for recent in [ConversionControl::Quality, ConversionControl::Speed] {
            let mut controls = LinkedControls::for_scenario(format, None);
            controls.set_quality_crf(range.minimum);
            controls.record_manual(recent);
            controls.set_size_level(60);
            assert_eq!(controls.quality_crf(), range.maximum);
            assert_eq!(controls.speed_index(5), 0);
            controls.set_size_level(0);
            assert_eq!(controls.quality_crf(), range.minimum);
            assert_eq!(controls.speed_index(5), 4);
        }
    }
}

#[test]
fn held_size_sweeps_do_not_reverse_or_create_out_of_range_codec_values() {
    for format in OutputFormat::ALL {
        let range = quality_range(format);
        for positions in [3, 5, 7] {
            for quality in range.minimum..=range.maximum {
                for speed in 0..positions {
                    for recent in [None, Some(ConversionControl::Quality), Some(ConversionControl::Speed)] {
                        let mut origin = LinkedControls::for_scenario(format, None);
                        origin.quality = quality;
                        origin.speed_ticks = LinkedControls::speed_tick(speed, positions);
                        if let Some(recent) = recent { origin.record_manual(recent); }
                        let current = origin.size_level_for(positions);
                        for smaller in [false, true] {
                            let requests: Vec<u8> = if smaller { (current..=60).collect() } else { (0..=current).rev().collect() };
                            let mut controls = origin.clone();
                            let mut drag = origin.begin_adjustment(ConversionControl::Size);
                            let mut previous = (quality, speed, current);
                            for requested in requests {
                                drag.update(&mut controls, requested, positions);
                                assert_valid(&controls);
                                let actual = (controls.quality_crf(), controls.speed_index(positions), controls.size_level_for(positions));
                                if smaller {
                                    assert!(actual.0 >= previous.0 && actual.1 <= previous.1 && actual.2 >= previous.2);
                                } else {
                                    assert!(actual.0 <= previous.0 && actual.1 >= previous.1 && actual.2 <= previous.2);
                                }
                                let accepted = controls.clone();
                                assert!(!drag.update(&mut controls, requested, positions));
                                assert_eq!(controls, accepted);
                                previous = actual;
                            }
                            assert_eq!(previous.2, if smaller { 60 } else { 0 });
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn completed_and_untouched_gestures_do_not_invent_manual_history_or_reapply_no_op_requests() {
    for format in OutputFormat::ALL {
        let mut controls = LinkedControls::for_scenario(format, None);
        let snapshot = controls.clone();
        let mut gesture = controls.begin_adjustment(ConversionControl::Quality);
        assert!(!gesture.update(&mut controls, snapshot.quality_crf(), 5));
        assert_eq!(controls, snapshot);
        let range = quality_range(format);
        gesture.update(&mut controls, range.maximum, 5);
        gesture.update(&mut controls, snapshot.quality_crf(), 5);
        assert_eq!(controls.latest_manual_control(), Some(ConversionControl::Quality));
        let accepted = controls.clone();
        assert!(!gesture.update(&mut controls, snapshot.quality_crf(), 5));
        assert_eq!(controls, accepted);
    }
}

#[test]
fn a_gesture_cannot_restore_an_obsolete_codec_or_processing_unit_scenario() {
    let mut controls = LinkedControls::default();
    let mut gesture = controls.begin_adjustment(ConversionControl::Quality);
    controls.synchronize_scenario(OutputFormat::Av1, None);
    let accepted = controls.clone();
    assert!(!gesture.update(&mut controls, 20, 5));
    assert_eq!(controls, accepted);
    let mut gesture = controls.begin_adjustment(ConversionControl::Size);
    controls.synchronize_scenario(OutputFormat::Av1, Some(GpuBrand::Amd));
    let accepted = controls.clone();
    assert!(!gesture.update(&mut controls, 60, 3));
    assert_eq!(controls, accepted);
}

#[test]
fn queued_control_copies_do_not_follow_visible_scenario_resets() {
    let mut visible = LinkedControls::for_scenario(OutputFormat::Hevc, Some(GpuBrand::Nvidia));
    visible.set_quality_crf(35);
    let queued = visible.clone();
    visible.synchronize_scenario(OutputFormat::Av1, None);
    assert_eq!(queued.quality_crf(), 35);
    assert_eq!(queued.output_format(), OutputFormat::Hevc);
    assert_eq!(queued.speed_index(7), 0);
    assert_eq!(visible.quality_crf(), 32);
    assert_eq!(visible.speed_index(5), 3);
}

#[test]
fn mixed_manual_sequences_remain_bounded_for_each_codec() {
    for format in OutputFormat::ALL {
        let mut controls = LinkedControls::for_scenario(format, None);
        let range = quality_range(format);
        let mut value = 17_u32;
        for index in 0..5000 {
            value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let before = controls.clone();
            let (source, changed) = match index % 3 {
                0 => (ConversionControl::Quality,
                    controls.set_quality_crf(range.minimum + (value % u32::from(range.maximum - range.minimum + 1)) as u8)),
                1 => (ConversionControl::Speed, controls.set_speed_index((value % 7) as u8, [3, 5, 7][(value % 3) as usize])),
                _ => (ConversionControl::Size, controls.set_size_level((value % 61) as u8)),
            };
            assert_valid(&controls);
            if changed { assert_eq!(controls.latest_manual_control(), Some(source)); }
            else { assert_eq!(controls, before); }
        }
    }
}