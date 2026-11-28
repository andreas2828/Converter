use super::*;
use crate::ffmpeg_compat::VideoSyncMode;
use crate::process::CapturedOutput;
use crate::settings::ConversionSettings;

fn executable() -> VerifiedFfmpeg {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ffmpeg.exe");
    VerifiedFfmpeg {
        path,
        version: "controlled stabilization fixture".to_owned(),
        video_sync: VideoSyncMode::FpsMode,
    }
}

fn plan() -> ConversionPlan {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut settings = ConversionSettings::default();
    settings.repair.deshake = true;
    ConversionPlan {
        input: root.join("not-opened ' literal input.mkv"),
        output: root.join("not-created-Converted.mp4"),
        settings,
    }
}

fn output(success: bool, stdout: &str, stderr: &str) -> ProcessOutput {
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(if success { 0 } else { 1 })
    };
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(if success { 0 } else { 256 })
    };
    ProcessOutput {
        status,
        stdout: CapturedOutput { text: stdout.to_owned(), truncated: false },
        stderr: CapturedOutput { text: stderr.to_owned(), truncated: false },
    }
}

fn listing() -> ProcessOutput {
    output(
        true,
        "Filters:\n ... vidstabdetect V->V Detect motion\n ... vidstabtransform V->V Transform\n",
        "",
    )
}

fn is_query(command: &Command) -> bool {
    command.get_args().any(|argument| argument == OsStr::new("-filters"))
}

fn motion_path(command: &Command) -> PathBuf {
    let arguments: Vec<_> = command.get_args().map(OsString::from).collect();
    let graph = arguments[filter_index(&arguments).unwrap()].to_str().unwrap();
    let relative = graph.rsplit_once("vidstabdetect=result=").unwrap().1;
    assert!(relative.starts_with("converter-stab-"));
    assert!(relative.ends_with("/motions.trf"));
    command.get_current_dir().unwrap().join(relative)
}

fn analyze_fixture(command: &Command) -> (PathBuf, ProcessOutput) {
    let motion = motion_path(command);
    let root = motion.parent().unwrap().to_owned();
    fs::write(motion, b"controlled motion bytes, not real libvidstab output").unwrap();
    (root, output(true, "frame=8\nprogress=end\n", ""))
}

#[test]
fn disabled_stabilization_never_queries_or_creates_motion_resources() {
    let mut plan = plan();
    plan.settings.repair.deshake = false;
    let prepared = prepare_with(
        &executable(), &plan, &PreparedSource::default(), &|| false,
        |_, _, _| panic!("Disabled stabilization must not run a process"),
    ).unwrap();
    assert!(prepared.workspace.is_none());
    assert!(prepared.details().is_empty());
    prepared.cleanup().unwrap();
}

#[test]
fn complete_listing_with_missing_filters_logs_fallback_and_preserves_original_arguments() {
    for filters in [
        "Filters:\n ... deshake V->V Deshake\n",
        "Filters:\n ... vidstabdetect V->V Detect\n",
        "Filters:\n ... vidstabtransform V->V Transform\n",
    ] {
        let plan = plan();
        let executable = executable();
        let mut calls = 0;
        let prepared = prepare_with(
            &executable, &plan, &PreparedSource::default(), &|| false,
            |command, timeout, _| {
                calls += 1;
                assert!(is_query(&command));
                assert_eq!(timeout, QUERY_TIMEOUT);
                Ok(output(true, filters, ""))
            },
        ).unwrap();
        assert_eq!(calls, 1);
        assert!(prepared.workspace.is_none());
        assert!(prepared.details().contains("Stabilization fallback:"));
        assert!(prepared.details().contains("Using legacy Deshake"));
        assert!(prepared.details().contains("The selected vid.stab smoothing value cannot be applied by this fallback"));
        assert!(prepared.details().contains("Visible edge fill remains unresolved"));
        let graph = crate::repair::filter_chain(
            &plan.settings.repair, plan.settings.resolution, false,
        ).unwrap();
        let mut command = Command::new(&executable.path);
        command.args(["-vf", &graph, "-c:v", "libx264", "output.mp4"]);
        let expected: Vec<_> = command.get_args().map(OsString::from).collect();
        let adapted = prepared.apply(command, false).unwrap();
        assert_eq!(adapted.get_args().map(OsString::from).collect::<Vec<_>>(), expected);
        prepared.cleanup().unwrap();
    }
}

#[test]
fn failed_truncated_and_uninformative_queries_do_not_infer_missing_filter_fallback() {
    for mode in 0..4 {
        let plan = plan();
        let mut response = match mode {
            0 => output(false, "", "fixture listing failure"),
            1 => output(true, "not a filter listing", ""),
            _ => listing(),
        };
        response.stdout.truncated = mode == 2;
        response.stderr.truncated = mode == 3;
        let mut response = Some(response);
        let result = prepare_with(
            &executable(), &plan, &PreparedSource::default(), &|| false,
            |command, _, _| {
                assert!(is_query(&command));
                Ok(response.take().expect("Only the query may run"))
            },
        );
        assert!(result.is_err());
        assert!(response.is_none());
    }
}

#[test]
fn preparation_runs_one_software_analysis_and_reuses_its_motion_data_for_all_encoder_attempts() {
    let mut plan = plan();
    plan.settings.repair.deflicker = true;
    plan.settings.repair.denoise = true;
    let executable = executable();
    let mut calls = 0;
    let mut root = None;
    let prepared = prepare_with(
        &executable, &plan, &PreparedSource::default(), &|| false,
        |command, timeout, _| {
            calls += 1;
            assert_eq!(command.get_program(), executable.path.as_os_str());
            if is_query(&command) { return Ok(listing()); }
            assert_eq!(timeout, ANALYSIS_TIMEOUT);
            let arguments: Vec<_> = command.get_args().map(OsString::from).collect();
            let graph = arguments[filter_index(&arguments).unwrap()].to_str().unwrap();
            assert!(graph.contains("deflicker="));
            assert!(graph.contains("hqdn3d="));
            assert!(graph.contains("vidstabdetect="));
            for forbidden in ["nnedi=", "deshake=", "crop=", "scale=", "scale_cuda=", "pad="] {
                assert!(!graph.contains(forbidden), "{graph}");
            }
            assert!(!arguments.iter().any(|value| value == "-r" || value == "-c:v"));
            assert!(arguments.windows(2).any(|pair| {
                pair[0] == "-i" && pair[1] == plan.input.as_os_str()
            }));
            let (directory, response) = analyze_fixture(&command);
            root = Some(directory);
            Ok(response)
        },
    ).unwrap();
    assert_eq!(calls, 2);
    let root = root.unwrap();
    assert!(root.is_dir());
    for encoder in [
        "libx264", "libx265", "libaom-av1",
        "h264_nvenc", "hevc_nvenc", "av1_nvenc",
        "h264_amf", "hevc_amf", "av1_amf",
        "h264_qsv", "hevc_qsv", "av1_qsv",
    ] {
        let cuda = encoder.ends_with("_nvenc");
        let graph = crate::repair::filter_chain(
            &plan.settings.repair, plan.settings.resolution, cuda,
        ).unwrap();
        let mut command = executable.conversion_command(
            &["-i"].into_iter().map(OsString::from)
                .chain(std::iter::once(plan.input.as_os_str().to_owned()))
                .chain([
                    "-vf", &graph, "-c:v", encoder, "-preset", "selected-preset",
                    "-c:a", "libopus", "-b:a", "64k", "-fps_mode", "passthrough",
                    "not-created.mp4",
                ].into_iter().map(OsString::from)).collect::<Vec<_>>(),
        );
        command.env("CONVERTER_STAB_TEST", "preserved");
        command.env_remove("CONVERTER_STAB_REMOVED");
        let mut expected: Vec<_> = command.get_args().map(OsString::from).collect();
        let index = filter_index(&expected).unwrap();
        let adapted = prepared.apply(command, cuda).unwrap();
        let actual: Vec<_> = adapted.get_args().map(OsString::from).collect();
        let adapted_graph = actual[index].to_str().unwrap();
        assert!(adapted_graph.contains("vidstabtransform="));
        assert_eq!(adapted_graph.contains("hwupload_cuda"), cuda);
        expected[index] = actual[index].clone();
        assert_eq!(actual, expected);
        assert_eq!(adapted.get_current_dir(), Some(root.parent().unwrap()));
        assert!(adapted.get_envs().any(|(key, value)| {
            key == OsStr::new("CONVERTER_STAB_TEST") && value == Some(OsStr::new("preserved"))
        }));
        assert!(adapted.get_envs().any(|(key, value)| {
            key == OsStr::new("CONVERTER_STAB_REMOVED") && value.is_none()
        }));
        assert!(root.join(MOTION_FILE).is_file());
    }
    assert_eq!(calls, 2);
    prepared.cleanup().unwrap();
    assert!(!root.exists());
}

#[test]
fn motion_analysis_failure_cleans_partial_files_and_never_substitutes_deshake() {
    for process_error in [false, true] {
        let mut root = None;
        let mut calls = 0;
        let result = prepare_with(
            &executable(), &plan(), &PreparedSource::default(), &|| false,
            |command, _, _| {
                calls += 1;
                if is_query(&command) { return Ok(listing()); }
                let (directory, _) = analyze_fixture(&command);
                root = Some(directory);
                if process_error { Err("induced subprocess failure".to_owned()) }
                else { Ok(output(false, "frame=1\n", "induced filter failure")) }
            },
        );
        assert!(result.is_err());
        assert_eq!(calls, 2);
        assert!(!root.unwrap().exists());
    }
}

#[test]
fn successful_exit_without_frames_or_motion_bytes_is_not_accepted() {
    for omit_frames in [false, true] {
        let mut root = None;
        let result = prepare_with(
            &executable(), &plan(), &PreparedSource::default(), &|| false,
            |command, _, _| {
                if is_query(&command) { return Ok(listing()); }
                let motion = motion_path(&command);
                root = Some(motion.parent().unwrap().to_owned());
                if omit_frames {
                    fs::write(motion, b"controlled motion bytes").unwrap();
                    Ok(output(true, "progress=end\n", ""))
                } else {
                    Ok(output(true, "frame=8\nprogress=end\n", ""))
                }
            },
        );
        assert!(result.is_err());
        assert!(!root.unwrap().exists());
    }
}

#[test]
fn cancellation_before_query_starts_no_process() {
    let result = prepare_with(
        &executable(), &plan(), &PreparedSource::default(), &|| true,
        |_, _, _| panic!("Cancelled preparation must not start a process"),
    );
    assert!(result.is_err());
}

#[test]
fn cancellation_during_or_after_analysis_cleans_the_owned_motion_workspace() {
    for process_reports_cancel in [false, true] {
        let cancelled = Cell::new(false);
        let mut root = None;
        let result = prepare_with(
            &executable(), &plan(), &PreparedSource::default(), &|| cancelled.get(),
            |command, _, poll| {
                if is_query(&command) { return Ok(listing()); }
                let (directory, response) = analyze_fixture(&command);
                root = Some(directory);
                cancelled.set(true);
                assert!(poll());
                if process_reports_cancel { Err("fixture cancelled".to_owned()) }
                else { Ok(response) }
            },
        );
        assert!(result.is_err());
        assert!(!root.unwrap().exists());
    }
}

#[test]
fn command_identity_and_working_directory_mismatches_fail_without_losing_cleanup() {
    let executable = executable();
    let plan = plan();
    let prepared = prepare_with(
        &executable, &plan, &PreparedSource::default(), &|| false,
        |command, _, _| {
            if is_query(&command) { Ok(listing()) }
            else { Ok(analyze_fixture(&command).1) }
        },
    ).unwrap();
    let root = prepared.workspace.as_ref().unwrap().root.as_ref().unwrap().clone();
    assert!(prepared.apply(Command::new("different.exe"), false).is_err());
    let graph = crate::repair::filter_chain(
        &plan.settings.repair, plan.settings.resolution, false,
    ).unwrap();
    let mut command = Command::new(&executable.path);
    command.args(["-vf", &graph, "output.mp4"]);
    command.current_dir(&root);
    assert!(prepared.apply(command, false).is_err());
    prepared.cleanup().unwrap();
    assert!(!root.exists());
}

struct OwnedExtra(PathBuf);

impl OwnedExtra {
    fn create(path: PathBuf) -> Self {
        let file = OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
        drop(file);
        Self(path)
    }
}

impl Drop for OwnedExtra {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("Controlled fixture cleanup failed at {}: {error}", self.0.display());
            }
        }
    }
}

#[test]
fn cleanup_preserves_unexpected_contents_and_reports_incomplete_removal() {
    let mut workspace = Workspace::reserve(&std::env::temp_dir()).unwrap();
    let root = workspace.root.as_ref().unwrap().clone();
    let extra = OwnedExtra::create(root.join("unrelated-owned-test-marker"));
    let error = workspace.cleanup_inner().unwrap_err();
    assert!(error.contains("unexpected contents were preserved"));
    assert!(extra.0.is_file());
    assert!(root.is_dir());
    assert!(!root.join(MOTION_FILE).exists());
    drop(extra);
    workspace.cleanup().unwrap();
    assert!(!root.exists());
}