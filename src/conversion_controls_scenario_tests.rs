use super::*;

fn frame(
    ctx: &egui::Context, controls: &mut LinkedControls, format: OutputFormat,
    backend: Option<GpuBrand>, time: f64, events: Vec<egui::Event>,
) -> ((bool, [egui::Rect; 3]), egui::FullOutput) {
    let mut result = None;
    let output = ctx.run(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(376.0, 440.0))),
        time: Some(time), events, ..Default::default()
    }, |ctx| {
        crate::ui_style::apply_text_size_floor(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_max_width(360.0);
            result = Some(panel_for_format(ui, controls, backend, format));
        });
    });
    (result.unwrap(), output)
}

fn collect(
    shape: &egui::epaint::Shape, circles: &mut Vec<(egui::Pos2, f32)>,
    shafts: &mut Vec<[egui::Pos2; 2]>,
) {
    match shape {
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes { collect(shape, circles, shafts); }
        }
        egui::epaint::Shape::Circle(circle) if (circle.radius - 4.5).abs() < 0.001 => {
            circles.push((circle.center, circle.radius));
        }
        egui::epaint::Shape::LineSegment { points, stroke }
            if (points[1].x - points[0].x - 20.0).abs() < 0.01
                && (points[1].y - points[0].y).abs() < 0.01
                && (stroke.width - 1.5).abs() < 0.01 =>
        {
            shafts.push(*points);
        }
        _ => {}
    }
}

fn shapes(output: &egui::FullOutput) -> (Vec<(egui::Pos2, f32)>, Vec<[egui::Pos2; 2]>) {
    let mut circles = Vec::new();
    let mut shafts = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut circles, &mut shafts);
    }
    (circles, shafts)
}

fn pointer(position: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(position), egui::Event::PointerButton {
        pos: position, button: egui::PointerButton::Primary, pressed,
        modifiers: egui::Modifiers::NONE,
    }]
}

#[test]
fn all_codec_backend_default_arrows_match_explicit_quality_speed_and_derived_size_positions() {
    for (format, minimum, maximum, quality_default, gpu_size, cpu_size) in [
        (OutputFormat::H264, 20, 30, 23, 39, 9),
        (OutputFormat::Hevc, 22, 35, 28, 44, 14),
        (OutputFormat::Av1, 28, 45, 32, 37, 14),
    ] {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(format, backend);
            let ((_, rectangles), output) = frame(&ctx, &mut controls, format, backend, 1.0, Vec::new());
            let positions = speed_presets_for(format, backend).len() as u8;
            let default_index = if backend.is_some() { 0 } else if format == OutputFormat::Av1 { 3 } else { 4 };
            let values = [
                maximum - quality_default,
                positions - 1 - default_index,
                if backend.is_some() { gpu_size } else { cpu_size },
            ];
            let maxima = [maximum - minimum, positions - 1, 60];
            let (circles, shafts) = shapes(&output);
            assert_eq!(circles.len(), 3);
            assert_eq!(shafts.len(), 3, "{format:?} {backend:?}");
            for index in 0..3 {
                assert_eq!(rectangles[index].width(), 36.0, "The practical hit region must not shrink with the knob");
                assert_eq!(rectangles[index].height(), 160.0);
                let expected_y = rail_y(rectangles[index], values[index], maxima[index]);
                let x = rectangles[index].center().x;
                assert!(shafts.iter().any(|points| {
                    (points[0].x - (x - 28.0)).abs() < 0.1
                        && (points[1].x - (x - 8.0)).abs() < 0.1
                        && (points[0].y - expected_y).abs() < 0.1
                }), "Wrong default marker for {format:?} {backend:?} column {index}");
                assert!(circles.iter().any(|(center, radius)| {
                    (center.x - x).abs() < 0.1 && (center.y - expected_y).abs() < 0.1
                        && (*radius * 2.0 - 9.0).abs() < 0.01
                }));
            }
            controls.set_size_level(0);
            let accepted = controls.clone();
            let ((changed, _), moved_output) = frame(&ctx, &mut controls, format, backend, 2.0, Vec::new());
            assert!(!changed, "An unchanged scenario must not continuously reset manual values");
            assert_eq!(controls, accepted);
            let (moved, same_shafts) = shapes(&moved_output);
            assert_eq!(same_shafts, shafts, "Arrows identify defaults, never the current knobs");
            assert!(moved.iter().any(|(position, _)| {
                circles.iter().all(|(old, _)| old.distance(*position) > 0.1)
            }), "A real manual change must move a knob while default arrows stay fixed");
        }
    }
}

#[test]
fn codec_and_processing_unit_changes_reset_visible_values_once_not_on_ordinary_rendering() {
    let ctx = egui::Context::default();
    let mut controls = LinkedControls::for_scenario(OutputFormat::H264, Some(GpuBrand::Nvidia));
    controls.set_quality_crf(30);
    frame(&ctx, &mut controls, OutputFormat::H264, Some(GpuBrand::Nvidia), 1.0, Vec::new());
    let ((changed, _), _) = frame(&ctx, &mut controls, OutputFormat::Hevc, None, 2.0, Vec::new());
    assert!(changed);
    assert_eq!(controls.quality_crf(), 28);
    assert_eq!(controls.cpu_speed(), crate::settings::conversion_controls::CpuSpeed::Fast);
    assert_eq!(controls.size_level(), 14);
    assert_eq!(controls.latest_manual_control(), None);
    controls.set_quality_crf(35);
    let manual = controls.clone();
    let ((changed, _), _) = frame(&ctx, &mut controls, OutputFormat::Hevc, None, 3.0, Vec::new());
    assert!(!changed);
    assert_eq!(controls, manual);
    let ((changed, _), _) = frame(&ctx, &mut controls, OutputFormat::Hevc, Some(GpuBrand::Amd), 4.0, Vec::new());
    assert!(changed);
    assert_eq!(controls.quality_crf(), 28);
    assert_eq!(controls.speed_index(3), 0);
    assert_eq!(controls.size_level_for(3), 44);
}

#[test]
fn each_codec_uses_whole_quality_steps_and_the_full_hit_region_despite_half_size_knobs() {
    for (format, minimum, maximum) in [
        (OutputFormat::H264, 20, 30), (OutputFormat::Hevc, 22, 35), (OutputFormat::Av1, 28, 45),
    ] {
        let ctx = egui::Context::default();
        let mut controls = LinkedControls::for_scenario(format, None);
        let ((_, rectangles), _) = frame(&ctx, &mut controls, format, None, 1.0, Vec::new());
        let rect = rectangles[0];
        // Fifteen pixels from the center is outside the small painted knob but
        // inside the original 36-pixel-wide practical mouse target.
        let top = egui::pos2(rect.center().x + 15.0, rect.top() + 1.0);
        frame(&ctx, &mut controls, format, None, 2.0, pointer(top, true));
        frame(&ctx, &mut controls, format, None, 3.0, pointer(top, false));
        assert_eq!(controls.quality_crf(), minimum);
        let bottom = egui::pos2(rect.center().x + 15.0, rect.bottom() - 1.0);
        frame(&ctx, &mut controls, format, None, 4.0, pointer(bottom, true));
        frame(&ctx, &mut controls, format, None, 5.0, pointer(bottom, false));
        assert_eq!(controls.quality_crf(), maximum);
        frame(&ctx, &mut controls, format, None, 6.0, vec![egui::Event::Key {
            key: egui::Key::ArrowUp, physical_key: None, pressed: true,
            repeat: false, modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(controls.quality_crf(), maximum - 1);
    }
}

#[test]
fn default_marker_shafts_are_visible_inside_their_parent_clip_rectangles() {
    let ctx = egui::Context::default();
    let mut controls = LinkedControls::for_scenario(OutputFormat::Av1, None);
    let (_, output) = frame(&ctx, &mut controls, OutputFormat::Av1, None, 1.0, Vec::new());
    let mut found = 0;
    for clipped in &output.shapes {
        let mut circles = Vec::new();
        let mut shafts = Vec::new();
        collect(&clipped.shape, &mut circles, &mut shafts);
        for points in shafts {
            assert!(clipped.clip_rect.contains(points[0]));
            assert!(clipped.clip_rect.contains(points[1]));
            found += 1;
        }
    }
    assert_eq!(found, 3);
}

#[test]
fn parenthesized_native_captions_are_painted_for_every_codec_backend_quality_and_speed() {
    for format in OutputFormat::ALL {
        for backend in [None, Some(GpuBrand::Nvidia), Some(GpuBrand::Amd), Some(GpuBrand::Intel)] {
            let ctx = egui::Context::default();
            let mut controls = LinkedControls::for_scenario(format, backend);
            let (minimum, maximum) = controls.quality_limits();
            let presets = speed_presets_for(format, backend);
            for quality in minimum..=maximum {
                controls.set_quality_crf(quality);
                for index in 0..presets.len() {
                    controls.set_speed_index(index as u8, presets.len() as u8);
                    let before = controls.clone();
                    let ((changed, _), output) = frame(
                        &ctx, &mut controls, format, backend,
                        f64::from(quality) + index as f64 / 100.0, Vec::new(),
                    );
                    assert!(!changed);
                    assert_eq!(controls, before);
                    for expected in [
                        format!("({}{quality})", quality_parameter(backend)),
                        format!("({})", presets[index]),
                    ] {
                        assert!(output.shapes.iter().any(|shape| {
                            matches!(&shape.shape, egui::epaint::Shape::Text(text)
                                if text.galley.job.text == expected && text.galley.rows.len() == 1)
                        }), "Missing unwrapped caption {expected}: {format:?} {backend:?}");
                    }
                }
            }
        }
    }
}