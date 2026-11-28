use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::conversion::ConversionPlan;
use crate::ffmpeg::VerifiedFfmpeg;
use crate::source_preparation::PreparedSource;
use crate::process::{run_bounded_cancellable, ProcessOutput};
use crate::settings::OutputResolution;

const QUERY_TIMEOUT: Duration = Duration::from_secs(60);
const ANALYSIS_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_MOTION_BYTES: u64 = 256 * 1024 * 1024;
const MOTION_FILE: &str = "motions.trf";
static NEXT_WORKSPACE: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub(crate) struct PreparedStabilization {
    workspace: Option<Workspace>,
    executable: Option<VerifiedFfmpeg>,
    resolution: Option<OutputResolution>,
    smoothing: u8,
    details: String,
}

impl PreparedStabilization {
    pub(crate) fn details(&self) -> &str {
        &self.details
    }

    pub(crate) fn cleanup(mut self) -> Result<(), String> {
        match self.workspace.take() {
            Some(workspace) => workspace.cleanup(),
            None => Ok(()),
        }
    }

    pub(crate) fn apply(&self, command: Command, cuda: bool) -> Result<Command, String> {
        let Some(workspace) = &self.workspace else { return Ok(command); };
        let executable = self.executable.as_ref().ok_or("Stabilization executable proof is missing")?;
        if command.get_program() != executable.path.as_os_str() {
            return Err("Stabilization executable does not match its motion analysis".to_owned());
        }
        if let Some(directory) = command.get_current_dir() {
            if directory != workspace.base {
                return Err("Stabilization working directory differs from prepared NNEDI".to_owned());
            }
        }
        let mut arguments: Vec<_> = command.get_args().map(OsString::from).collect();
        let index = filter_index(&arguments)?;
        let graph = arguments[index].to_str().ok_or("Stabilization filter is not valid UTF-8")?;
        arguments[index] = OsString::from(adapt_graph(
            graph, self.resolution.ok_or("Stabilization resolution is missing")?,
            cuda, &workspace.relative_motion(), self.smoothing,
        )?);
        let mut adapted = executable.conversion_command(&arguments);
        adapted.current_dir(&workspace.base);
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => { adapted.env(key, value); }
                None => { adapted.env_remove(key); }
            }
        }
        Ok(adapted)
    }
}

fn filter_index(arguments: &[OsString]) -> Result<usize, String> {
    let indices: Vec<_> = arguments.iter().enumerate()
        .filter(|(_, value)| value.as_os_str() == OsStr::new("-vf"))
        .map(|(index, _)| index + 1).collect();
    if indices.len() != 1 || indices[0] >= arguments.len() {
        return Err("Stabilization requires exactly one complete video filter chain".to_owned());
    }
    Ok(indices[0])
}

fn before_deshake(graph: &str) -> Result<&str, String> {
    if graph.matches(",deshake=").count() != 1 || graph.contains("vidstab") {
        return Err("Stabilization requires one original Deshake chain, not a repeated transform".to_owned());
    }
    graph.split_once(",deshake=").map(|(prefix, _)| prefix)
        .filter(|prefix| !prefix.is_empty())
        .ok_or_else(|| "Stabilization software prefix is missing".to_owned())
}

fn adapt_graph(
    graph: &str, resolution: OutputResolution, cuda: bool, motion_file: &str, smoothing: u8,
) -> Result<String, String> {
    if smoothing > 100 {
        return Err("Stabilization smoothing must be 0-100 frames".to_owned());
    }
    // These components come only from our generated ASCII directory/file names.
    // No OS path, drive letter, input name, or user string enters filter syntax.
    if motion_file.split('/').any(|part| part.is_empty() || part == "." || part == "..")
        || !motion_file.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-./".contains(&byte))
    {
        return Err("Stabilization motion filename is not an owned relative name".to_owned());
    }
    Ok(format!(
        "{},{}", before_deshake(graph)?,
        crate::repair::vidstab_tail(resolution, cuda, motion_file, smoothing),
    ))
}

fn missing_filters(listing: &str) -> Vec<&'static str> {
    ["vidstabdetect", "vidstabtransform"].into_iter().filter(|required| {
        !listing.lines().any(|line| {
            let mut fields = line.split_whitespace();
            let flags = fields.next().unwrap_or("");
            (flags.len() == 2 || flags.len() == 3)
                && flags.bytes().all(|byte| b".TSC".contains(&byte))
                && fields.next() == Some(*required)
                && fields.next() == Some("V->V")
        })
    }).collect()
}

pub(crate) fn prepare(
    executable: &VerifiedFfmpeg,
    plan: &ConversionPlan,
    source: &PreparedSource,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(crate::process::ProbeProgress),
) -> Result<PreparedStabilization, String> {
    prepare_observed(
        executable, plan, source, cancelled,
        &|| progress(crate::process::ProbeProgress::default()),
        |command, timeout, cancelled| {
            if command.get_args().any(|argument| argument == OsStr::new("-progress")) {
                crate::process::run_bounded_cancellable_observed(
                    command, timeout, cancelled, progress,
                ).map_err(|error| error.to_string())
            } else {
                run_bounded_cancellable(command, timeout, cancelled)
                    .map_err(|error| error.to_string())
            }
        },
    )
}

#[cfg(test)]
fn prepare_with(
    executable: &VerifiedFfmpeg,
    plan: &ConversionPlan,
    source: &PreparedSource,
    cancelled: &dyn Fn() -> bool,
    runner: impl FnMut(Command, Duration, &dyn Fn() -> bool) -> Result<ProcessOutput, String>,
) -> Result<PreparedStabilization, String> {
    prepare_observed(executable, plan, source, cancelled, &|| {}, runner)
}

fn prepare_observed(
    executable: &VerifiedFfmpeg,
    plan: &ConversionPlan,
    source: &PreparedSource,
    cancelled: &dyn Fn() -> bool,
    started: &dyn Fn(),
    mut runner: impl FnMut(Command, Duration, &dyn Fn() -> bool) -> Result<ProcessOutput, String>,
) -> Result<PreparedStabilization, String> {
    if !plan.settings.repair.deshake {
        return Ok(PreparedStabilization::default());
    }
    plan.settings.repair.validate()?;
    if cancelled() { return Err("Stabilization preparation cancelled".to_owned()); }
    if !executable.path.is_absolute() || !plan.input.is_absolute() {
        return Err("Stabilization requires absolute verified executable and input paths".to_owned());
    }

    let mut query = Command::new(&executable.path);
    query.args(["-hide_banner", "-filters"]);
    let output = runner(query, QUERY_TIMEOUT, cancelled)
        .map_err(|error| format!("Cannot query stabilization filters: {error}"))?;
    if !output.status.success() || output.stdout.truncated || output.stderr.truncated {
        return Err(format!(
            "Stabilization filter listing failed or was truncated: {}",
            output.stderr.text.chars().take(2048).collect::<String>(),
        ));
    }
    let listing = format!("{}\n{}", output.stdout.text, output.stderr.text);
    if !listing.lines().any(|line| line.trim() == "Filters:") {
        return Err("Stabilization filter listing is inconclusive; no fallback was inferred".to_owned());
    }
    let missing = missing_filters(&listing);
    if !missing.is_empty() {
        return Ok(PreparedStabilization {
            details: format!(
                "Stabilization fallback: selected FFmpeg is missing {}. Using legacy Deshake with the internal {}-pixel range and existing fixed crop/single resize. The selected vid.stab smoothing value cannot be applied by this fallback. Visible edge fill remains unresolved; no stabilization-quality acceptance is claimed.",
                missing.join(", "), plan.settings.repair.deshake_range,
            ),
            ..Default::default()
        });
    }

    let base = match source.working_directory() {
        Some(directory) => directory.to_owned(),
        None => std::env::temp_dir(),
    };
    let mut workspace = Workspace::reserve(&base)?;
    let analysis = (|| -> Result<(), String> {
        if cancelled() { return Err("Stabilization analysis cancelled".to_owned()); }
        let original = crate::repair::filter_chain(
            &plan.settings.repair, plan.settings.resolution, false,
        )?;
        let graph = format!(
            "{},vidstabdetect=result={}",
            before_deshake(&original)?, workspace.relative_motion(),
        );
        let mut arguments: Vec<OsString> = [
            "-hide_banner", "-nostdin", "-nostats", "-loglevel", "info",
            "-filter_threads", "1", "-threads", "1", "-i",
        ].into_iter().map(OsString::from).collect();
        arguments.push(plan.input.as_os_str().to_owned());
        arguments.extend(
            ["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"]
                .into_iter().map(OsString::from),
        );
        arguments.push(OsString::from(graph));
        arguments.extend(
            ["-fps_mode", "passthrough", "-progress", "pipe:1", "-f", "null", "-"]
                .into_iter().map(OsString::from),
        );
        // This composes the same NNEDI prefix/timing as the final conversion.
        // It also keeps the extracted weights directory and its read lock alive.
        let mut command = source.apply(executable.conversion_command(&arguments))?;
        command.current_dir(&workspace.base);
        let motion = workspace.motion_path();
        let oversized = Cell::new(false);
        let poll = || {
            if cancelled() { return true; }
            if fs::symlink_metadata(&motion).is_ok_and(|metadata| metadata.len() > MAX_MOTION_BYTES) {
                oversized.set(true);
                return true;
            }
            false
        };
        started();
        let outcome = runner(command, ANALYSIS_TIMEOUT, &poll);
        if oversized.get() {
            return Err("Stabilization analysis exceeded its 256-MiB motion-file limit".to_owned());
        }
        let output = outcome.map_err(|error| {
            format!("Stabilization motion analysis failed (24-hour process limit): {error}")
        })?;
        if !output.status.success() {
            return Err(format!(
                "Stabilization motion analysis failed; Deshake was not silently substituted: {}",
                output.stderr.text.chars().take(2048).collect::<String>(),
            ));
        }
        let saw_frame = output.stdout.text.lines().any(|line| {
            line.strip_prefix("frame=").and_then(|value| value.trim().parse::<u64>().ok())
                .is_some_and(|frames| frames > 0)
        });
        if !saw_frame {
            return Err("Stabilization motion analysis reported no processed video frames".to_owned());
        }
        if cancelled() { return Err("Stabilization analysis cancelled".to_owned()); }
        workspace.validate_and_lock()
    })();
    if let Err(error) = analysis {
        return Err(match workspace.cleanup() {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; {cleanup}"),
        });
    }
    Ok(PreparedStabilization {
        workspace: Some(workspace),
        executable: Some(executable.clone()),
        resolution: Some(plan.settings.resolution),
        smoothing: plan.settings.repair.deshake_smoothing,
        details: format!(
            "Stabilization: vidstabdetect completed once before encoder attempts; vidstabtransform uses smoothing={}:zoom=0:optzoom=1, then one final resolution resize and no padding. Analysis and encoding use the same upstream selected-deinterlacer/Deflicker/Denoise chain; encoding repeats that filtering. Selected encoder/codec/quality/speed/audio remain unchanged. The internal {}-pixel Deshake range is retained for missing-filter fallback only, which cannot apply vid.stab smoothing. Motion data is capped at 256 MiB; analysis has a 24-hour process limit and cooperative cancellation. Representative edge-fill/stabilization quality remains unverified.",
            plan.settings.repair.deshake_smoothing, plan.settings.repair.deshake_range,
        ),
    })
}

struct Workspace {
    base: PathBuf,
    root: Option<PathBuf>,
    name: String,
    owns_motion: bool,
    lock: Option<File>,
}

impl Workspace {
    fn reserve(base: &Path) -> Result<Self, String> {
        let base = fs::canonicalize(base)
            .map_err(|error| format!("Cannot resolve stabilization temporary parent: {error}"))?;
        for _ in 0..100 {
            let number = NEXT_WORKSPACE.fetch_add(1, Ordering::Relaxed);
            let name = format!("converter-stab-{}-{number}", std::process::id());
            match Self::create_at(&base, &name) {
                Ok(workspace) => return Ok(workspace),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("Cannot reserve stabilization workspace: {error}")),
            }
        }
        Err("Cannot reserve a fresh stabilization workspace after 100 collisions".to_owned())
    }

    fn create_at(base: &Path, name: &str) -> std::io::Result<Self> {
        let root = base.join(name);
        fs::create_dir(&root)?;
        let mut workspace = Self {
            base: base.to_owned(), root: Some(root), name: name.to_owned(),
            owns_motion: false, lock: None,
        };
        match OpenOptions::new().write(true).create_new(true).open(workspace.motion_path()) {
            Ok(file) => {
                workspace.owns_motion = true;
                drop(file);
                Ok(workspace)
            }
            Err(error) => {
                if let Err(cleanup) = workspace.cleanup_inner() {
                    return Err(std::io::Error::new(
                        error.kind(), format!("{error}; {cleanup}"),
                    ));
                }
                Err(error)
            }
        }
    }

    fn motion_path(&self) -> PathBuf {
        self.root.as_ref().expect("live stabilization workspace").join(MOTION_FILE)
    }

    fn relative_motion(&self) -> String {
        format!("{}/{MOTION_FILE}", self.name)
    }

    fn validate_and_lock(&mut self) -> Result<(), String> {
        let path = self.motion_path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("Cannot inspect stabilization motion data: {error}"))?;
        if !metadata.is_file() || metadata.file_type().is_symlink()
            || metadata.len() == 0 || metadata.len() > MAX_MOTION_BYTES
        {
            return Err("Stabilization motion data is empty, oversized, or not an ordinary file".to_owned());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("Stabilization motion data is a reparse entry".to_owned());
            }
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        self.lock = Some(options.open(&path)
            .map_err(|error| format!("Cannot retain stabilization motion data: {error}"))?);
        Ok(())
    }

    fn cleanup_inner(&mut self) -> Result<(), String> {
        drop(self.lock.take());
        let Some(root) = &self.root else { return Ok(()); };
        if self.owns_motion {
            match fs::remove_file(root.join(MOTION_FILE)) {
                Ok(()) => self.owns_motion = false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.owns_motion = false;
                }
                Err(error) => return Err(format!(
                    "Stabilization cleanup incomplete at {}: {error}", root.display(),
                )),
            }
        }
        match fs::remove_dir(root) {
            Ok(()) => { self.root = None; Ok(()) }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.root = None;
                Ok(())
            }
            Err(error) => Err(format!(
                "Stabilization cleanup incomplete at {}: {error}; unexpected contents were preserved",
                root.display(),
            )),
        }
    }

    fn cleanup(mut self) -> Result<(), String> {
        self.cleanup_inner()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup_inner() {
            eprintln!("{error}");
        }
    }
}

#[cfg(test)]
#[path = "stabilization_operation_tests.rs"]
mod operation_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repair::RepairSettings;

    #[test]
    fn filter_listing_requires_exact_video_filter_names() {
        for flags in ["..", "T.", ".S", "TS", "...", "T..", ".S.", "..C", "TSC"] {
            let listing = format!(
                "Filters:\n {flags} vidstabdetect V->V Detect\n {flags} vidstabtransform V->V Transform\n"
            );
            assert!(missing_filters(&listing).is_empty(), "{listing}");
        }
        assert_eq!(
            missing_filters("Filters:\n BAD vidstabdetect V->V Invalid\n BAD vidstabtransform V->V Invalid\n"),
            vec!["vidstabdetect", "vidstabtransform"],
        );
        assert!(missing_filters(
            "Filters:\n ... vidstabdetect V->V Detect\n ... vidstabtransform V->V Transform\n"
        ).is_empty());
        assert_eq!(missing_filters(
            "Filters:\n ... notvidstabdetect V->V wrong\n ... vidstabtransform_extra V->V wrong\n"
        ), vec!["vidstabdetect", "vidstabtransform"]);
        assert_eq!(missing_filters(
            "Filters:\n ... vidstabdetect V->V Detect\n"
        ), vec!["vidstabtransform"]);
    }

    #[test]
    fn transform_replaces_only_stabilization_crop_resize_and_padding() {
        let repair = RepairSettings {
            deflicker: true, denoise: true, deshake: true, ..Default::default()
        };
        for resolution in OutputResolution::ALL {
            for cuda in [false, true] {
                let original = crate::repair::filter_chain(&repair, resolution, cuda).unwrap();
                let graph = format!(
                    "format=yuv420p,bwdif=mode=send_field:parity=tff:deint=all,setfield=mode=prog,{original}"
                );
                let adapted = adapt_graph(&graph, resolution, cuda, "converter-stab-1-2/motions.trf", 25).unwrap();
                assert!(adapted.contains(":smoothing=25:zoom=0:optzoom=1,"));
                assert!(adapted.starts_with(before_deshake(&graph).unwrap()));
                assert_eq!(adapted.matches("bwdif=").count(), 1);
                assert_eq!(adapted.matches("vidstabtransform=").count(), 1);
                assert!(adapted.contains(":zoom=0:optzoom=1,"));
                assert_eq!(adapted.matches(if cuda { "scale_cuda=" } else { "scale=" }).count(), 1);
                assert!(!adapted.contains("crop="));
                assert!(!adapted.contains("pad="));
                assert!(!adapted.contains("deshake="));
                assert_eq!(adapted.contains("hwupload_cuda"), cuda);
                assert!(adapted.ends_with("setsar=sar:max=2147483647"));
            }
        }
    }

    #[test]
    fn malformed_duplicate_and_unowned_filter_paths_are_rejected() {
        let repair = RepairSettings { deshake: true, ..Default::default() };
        let graph = crate::repair::filter_chain(&repair, OutputResolution::NoChange, false).unwrap();
        for path in ["../motions.trf", "/motions.trf", "C:/motions.trf", "a'b.trf", "a:b.trf"] {
            assert!(adapt_graph(&graph, OutputResolution::NoChange, false, path, 25).is_err());
        }
        assert!(before_deshake("format=yuv420p").is_err());
        assert!(before_deshake("format=yuv420p,deshake=rx=16,deshake=rx=16").is_err());
        assert!(before_deshake("vidstabdetect,deshake=rx=16").is_err());
        assert!(filter_index(&[OsString::from("-vf")]).is_err());
    }

    #[test]
    fn disabled_preparation_preserves_arguments_environment_and_working_directory() {
        let mut command = Command::new("fixture.exe");
        command.args(["-vf", "original", "-c:v", "chosen", "output.mp4"]);
        command.current_dir(std::env::temp_dir());
        command.env("CONVERTER_STAB_TEST", "unchanged");
        let expected: Vec<_> = command.get_args().map(OsString::from).collect();
        let directory = command.get_current_dir().unwrap().to_owned();
        let adapted = PreparedStabilization::default().apply(command, true).unwrap();
        assert_eq!(adapted.get_args().map(OsString::from).collect::<Vec<_>>(), expected);
        assert_eq!(adapted.get_current_dir(), Some(directory.as_path()));
        assert!(adapted.get_envs().any(|(key, value)| {
            key == OsStr::new("CONVERTER_STAB_TEST") && value == Some(OsStr::new("unchanged"))
        }));
    }

    #[test]
    fn workspaces_are_exclusive_and_collision_does_not_adopt_or_delete_existing_data() {
        let first = Workspace::reserve(&std::env::temp_dir()).unwrap();
        let first_root = first.root.as_ref().unwrap().clone();
        fs::write(first.motion_path(), b"existing owned fixture").unwrap();
        assert!(Workspace::create_at(&first.base, &first.name).is_err());
        assert_eq!(fs::read(first.motion_path()).unwrap(), b"existing owned fixture");
        let second = Workspace::reserve(&std::env::temp_dir()).unwrap();
        let second_root = second.root.as_ref().unwrap().clone();
        assert_ne!(first_root, second_root);
        first.cleanup().unwrap();
        assert!(!first_root.exists());
        assert!(second_root.exists());
        second.cleanup().unwrap();
        assert!(!second_root.exists());
    }

    #[test]
    fn owned_workspace_is_cleaned_after_an_induced_unwind() {
        let workspace = Workspace::reserve(&std::env::temp_dir()).unwrap();
        let root = workspace.root.as_ref().unwrap().clone();
        let failure = std::panic::catch_unwind(move || {
            let _owned = workspace;
            panic!("induced stabilization fixture failure");
        });
        assert!(failure.is_err());
        assert!(!root.exists());
    }

    #[test]
    fn empty_motion_data_fails_validation_and_cleanup_removes_its_owned_resources() {
        let mut workspace = Workspace::reserve(&std::env::temp_dir()).unwrap();
        let root = workspace.root.as_ref().unwrap().clone();
        assert!(workspace.validate_and_lock().is_err());
        fs::write(workspace.motion_path(), b"generated motion data").unwrap();
        workspace.validate_and_lock().unwrap();
        workspace.cleanup().unwrap();
        assert!(!root.exists());
    }

    #[cfg(windows)]
    #[test]
    fn motion_read_lock_denies_mutation_and_is_closed_before_cleanup() {
        let mut workspace = Workspace::reserve(&std::env::temp_dir()).unwrap();
        let root = workspace.root.as_ref().unwrap().clone();
        fs::write(workspace.motion_path(), b"generated motion data").unwrap();
        workspace.validate_and_lock().unwrap();
        assert!(OpenOptions::new().write(true).open(workspace.motion_path()).is_err());
        assert!(fs::remove_file(workspace.motion_path()).is_err());
        workspace.cleanup().unwrap();
        assert!(!root.exists());
    }
}