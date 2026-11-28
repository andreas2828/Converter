#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Top,
    Bottom,
    Unchanged,
}

struct Route {
    single: &'static [&'static str],
    multiple: &'static [&'static str],
    repeated: &'static [&'static str],
    action: Action,
}

const TYPES: &[&str] = &["tff", "bff", "progressive", "undetermined"];
const REPEATS: &[&str] = &["neither", "top", "bottom"];
const SINGLE: &str = "lavfi.idet.single.current_frame";
const MULTIPLE: &str = "lavfi.idet.multiple.current_frame";
const REPEATED: &str = "lavfi.idet.repeated.current_frame";

const ROUTES: [Route; 6] = [
    Route {
        single: &["tff"], multiple: &["tff"], repeated: &["neither"],
        action: Action::Top,
    },
    Route {
        single: &["bff"], multiple: &["bff"], repeated: &["neither"],
        action: Action::Bottom,
    },
    Route {
        single: &["tff"], multiple: &["bff", "progressive", "undetermined"],
        repeated: &["neither"], action: Action::Unchanged,
    },
    Route {
        single: &["bff"], multiple: &["tff", "progressive", "undetermined"],
        repeated: &["neither"], action: Action::Unchanged,
    },
    Route {
        single: &["progressive", "undetermined"], multiple: TYPES,
        repeated: REPEATS, action: Action::Unchanged,
    },
    Route {
        single: &["tff", "bff"], multiple: TYPES,
        repeated: &["top", "bottom"], action: Action::Unchanged,
    },
];

/// All lanes keep producing frames until after timestamp interleaving.
/// Early frame selection could otherwise make a sparse lane wait until EOF.
pub(crate) fn graph(top: &str, bottom: &str, detector: &str) -> String {
    let mut inputs = String::new();
    let mut outputs = String::new();
    let mut lanes = Vec::new();
    for (index, route) in ROUTES.iter().enumerate() {
        inputs.push_str(&format!("[converter_fs_in_{index}]"));
        outputs.push_str(&format!("[converter_fs_out_{index}]"));
        let processing = match route.action {
            Action::Top => top,
            Action::Bottom => bottom,
            Action::Unchanged => "null",
        };
        let mut filters = vec![processing.to_owned()];
        for (key, possible, accepted) in [
            (SINGLE, TYPES, route.single),
            (MULTIPLE, TYPES, route.multiple),
            (REPEATED, REPEATS, route.repeated),
        ] {
            for value in possible {
                if !accepted.contains(value) {
                    filters.push(format!(
                        "metadata=mode=delete:key={key}:value={value}:function=same_str"
                    ));
                }
            }
        }
        let action = match route.action {
            Action::Top => "tff",
            Action::Bottom => "bff",
            Action::Unchanged => "unchanged",
        };
        filters.push(format!("metadata=mode=add:key=converter.frame_action:value={action}"));
        filters.push("settb=expr=AVTB".to_owned());
        lanes.push(format!(
            "[converter_fs_in_{index}]{}[converter_fs_out_{index}]",
            filters.join(","),
        ));
    }
    format!(
        "format=yuv420p,{detector},split=6{inputs};{};{outputs}interleave=nb_inputs=6:duration=longest,metadata=mode=select:key={SINGLE},metadata=mode=select:key={MULTIPLE},metadata=mode=select:key={REPEATED},setfield=mode=prog",
        lanes.join(";"),
    )
}

/// Generated readiness input deliberately exercises both field orders.
/// These fixture tags never classify or override the admitted media input.
pub(crate) fn readiness_detector() -> String {
    format!(
        "idet,metadata=mode=modify:key={SINGLE}:value=tff,metadata=mode=modify:key={MULTIPLE}:value=tff,metadata=mode=modify:key={REPEATED}:value=neither,metadata=mode=modify:key={SINGLE}:value=bff:enable='gte(n,2)',metadata=mode=modify:key={MULTIPLE}:value=bff:enable='gte(n,2)'"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str = "bwdif=mode=send_field:parity=tff:deint=all";
    const BOTTOM: &str = "bwdif=mode=send_field:parity=bff:deint=all";

    #[test]
    fn every_detector_combination_has_exactly_one_route_and_unknown_is_unchanged() {
        for single in TYPES {
            for multiple in TYPES {
                for repeated in REPEATS {
                    let routes: Vec<_> = ROUTES.iter().filter(|route| {
                        route.single.contains(single)
                            && route.multiple.contains(multiple)
                            && route.repeated.contains(repeated)
                    }).collect();
                    assert_eq!(routes.len(), 1, "{single}/{multiple}/{repeated}");
                    let expected = match (*single, *multiple, *repeated) {
                        ("tff", "tff", "neither") => Action::Top,
                        ("bff", "bff", "neither") => Action::Bottom,
                        _ => Action::Unchanged,
                    };
                    assert_eq!(routes[0].action, expected);
                }
            }
        }
    }

    #[test]
    fn graph_selects_only_after_interleaving_and_preserves_a_lane_for_unknown_frames() {
        let graph = graph(TOP, BOTTOM, "idet");
        let merge = graph.find("interleave=nb_inputs=6").unwrap();
        assert!(!graph[..merge].contains("metadata=mode=select"));
        assert_eq!(graph[merge..].matches("metadata=mode=select").count(), 3);
        assert_eq!(graph.matches("bwdif=").count(), 2);
        assert_eq!(graph.matches("settb=expr=AVTB").count(), 6);
        assert!(graph.starts_with("format=yuv420p,idet,split=6"));
        assert!(!graph.contains("nnedi="));
    }

    #[cfg(windows)]
    fn marked_frames() -> String {
        let mut filters = vec![
            format!("metadata=mode=add:key={SINGLE}:value=undetermined"),
            format!("metadata=mode=add:key={MULTIPLE}:value=undetermined"),
            format!("metadata=mode=add:key={REPEATED}:value=neither"),
        ];
        for (key, value, expression) in [
            (SINGLE, "tff", "eq(n,1)+eq(n,2)+eq(n,5)+eq(n,6)"),
            (SINGLE, "bff", "eq(n,3)"),
            (SINGLE, "progressive", "eq(n,4)"),
            (MULTIPLE, "tff", "eq(n,1)+eq(n,6)+eq(n,7)"),
            (MULTIPLE, "bff", "eq(n,3)+eq(n,5)"),
            (MULTIPLE, "progressive", "eq(n,4)"),
            (REPEATED, "top", "eq(n,6)"),
        ] {
            filters.push(format!(
                "metadata=mode=modify:key={key}:value={value}:enable='{expression}'"
            ));
        }
        filters.join(",")
    }

    #[cfg(windows)]
    fn trusted_ffmpeg() -> crate::ffmpeg::VerifiedFfmpeg {
        let executable = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("ffmpeg.exe").canonicalize()
            .expect("Frame-selective verification requires trusted project-root FFmpeg");
        crate::ffmpeg::validate_executable(&executable).unwrap()
    }

    #[cfg(windows)]
    fn inspect(filter: &str) -> std::collections::BTreeMap<i64, String> {
        let executable = trusted_ffmpeg();
        let mut command = std::process::Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
            "-filter_threads", "1", "-threads", "1", "-f", "lavfi", "-i",
            "testsrc2=size=64x48:rate=25:duration=0.32",
            "-an", "-vf",
        ]).arg(format!("{filter},showinfo")).args([
            "-fps_mode", "passthrough", "-f", "null", "-",
        ]);
        let output = crate::process::run_bounded_cancellable(
            command, std::time::Duration::from_secs(60), &|| false,
        ).expect("Bounded frame-selective verification failed");
        assert!(output.status.success(), "{}", output.stderr.text);
        assert!(!output.stderr.truncated && !output.stdout.truncated);
        let mut frames = std::collections::BTreeMap::new();
        for line in output.stderr.text.lines().filter(|line| {
            line.contains("showinfo") && line.contains(" pts_time:")
        }) {
            let time = line.split_whitespace()
                .find_map(|token| token.strip_prefix("pts_time:"))
                .unwrap().parse::<f64>().unwrap();
            let checksum = line.split_whitespace()
                .find_map(|token| token.strip_prefix("checksum:"))
                .unwrap().to_owned();
            let timestamp = (time * 1_000_000.0).round() as i64;
            assert!(frames.insert(timestamp, checksum).is_none(),
                "Duplicate output timestamp: {line}");
        }
        frames
    }

    #[cfg(windows)]
    #[test]
    fn actual_selective_cpu_filter_preserves_unknown_progressive_conflicting_and_repeated_frames() {
        let original = inspect("format=yuv420p");
        assert_eq!(original.len(), 8);
        let output = inspect(&graph(TOP, BOTTOM, &marked_frames()));
        assert_eq!(output.len(), 10, "Eight originals plus one extra field for each of two confirmed frames");
        let times: Vec<_> = output.keys().copied().collect();
        assert_eq!(times, [
            0, 40_000, 60_000, 80_000, 120_000, 140_000,
            160_000, 200_000, 240_000, 280_000,
        ]);
        // Unknown, disagreement, progressive, repeated-field, and sticky-multi
        // cases must keep the original pixels at their original timestamps.
        for timestamp in [0, 80_000, 160_000, 200_000, 240_000, 280_000] {
            assert_eq!(output.get(&timestamp), original.get(&timestamp),
                "Passthrough frame changed at {timestamp}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn selective_filter_emits_live_output_before_end_of_input_and_remains_cancellable() {
        let executable = trusted_ffmpeg();
        let observed = std::cell::Cell::new(false);
        let mut command = std::process::Command::new(&executable.path);
        command.args([
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "error",
            "-filter_threads", "1", "-threads", "1", "-progress", "pipe:1",
            "-f", "lavfi", "-i",
            "testsrc2=size=64x48:rate=25:duration=600,realtime",
            "-an", "-vf",
        ]).arg(graph(TOP, BOTTOM, "idet")).args([
            "-fps_mode", "passthrough", "-f", "null", "-",
        ]);
        let result = crate::process::run_bounded_cancellable_observed(
            command, std::time::Duration::from_secs(30),
            &|| observed.get(),
            &|update: crate::process::ProbeProgress| {
                if update.progress.frame.is_some_and(|frame| frame > 0)
                    && !update.progress.stream_finished
                {
                    observed.set(true);
                }
            },
        );
        assert!(observed.get(), "No live output arrived before cancellation: {result:?}");
        assert!(result.is_err(), "Cancellation must stop the owned process before normal completion");
    }
}