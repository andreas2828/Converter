# Converter

## Purpose and current state

Converter is a compact Windows desktop application for local video conversion using external FFmpeg, primarily for Andreas's own use. Recording has moved to his separate application and is removed from Converter.

Current version 0.1.89 passed its deployable build and all 414 tests without errors/warnings. The compiled application retains safe sequential conversion, media-stream audio preparation, codec/backend-specific controls, automatic frame-selective BWDIF, three-filter Repair and two-pass vid.stab, watchfolders, stage-aware progress, Copy/Clear log, FFmpeg Download, and portable preparation. NNEDI and its weights are not build/runtime requirements. Recording/capture/device-input modules and recording-only dependencies are removed. Historical dated sections below describe earlier implementations; the latest T27 checkpoint and current README/ACCEPTANCE supersede them. The final backlog ownership clarification supersedes the old persistence precaution.

Opening and minimum size both remain 600x640 logical pixels, with conversion always visible. The orange drop-files hint is centered across the window; both Convert and Record navigation buttons are removed. The window may be enlarged. Do not redesign unrelated conversion controls or restore recording without an explicit request.

## External FFmpeg

- Look for ffmpeg.exe beside the running Converter executable first, independently of the process working directory. Debug builds also try the compile-time project root afterward, allowing the user's root-level ffmpeg.exe to work during development. Release builds do not use that development fallback or search arbitrary PATH/current-directory locations.
- Show "FFmpeg found" when available.
- Show "FFmpeg NOT found" in red when unavailable.
- Place a Browse button to the right of the status so the user can select an external executable.
- The user has placed ffmpeg.exe in the project root. Development and packaging must account for the difference between the project root and the running executable's directory.
- Do not bundle FFmpeg, automatically download/update prerequisites, or install FFmpeg/graphics drivers without separate approval. Andreas authorized the explicit runtime Download button on November 8, 2026; its approved asset, safety boundaries, and revalidation behavior are defined in the current download section below. Portable packaging still does not bundle or download FFmpeg.
- Validate that the selected executable works before enabling conversion.
- A manually selected executable is validated and retained for the current session. Persistent settings are not implemented yet; decide their location and scope before adding disk persistence.

## Convert tab

Navigation starts with Convert / Record at the top, followed by a horizontal divider. The centered orange drop headline occupies its own Convert-only section, with another divider beneath it; neither the headline nor its recording-active drop warning appears on Record. Shared FFmpeg status remains visible on both tabs. This presentation change does not alter existing file-drop admission or recording/conversion safety. The November 7, 2026 checkpoint built successfully and passed all 287 tests without warnings; native appearance acceptance remains pending.

### Layout and workflow

Place a drop area at the upper left labeled "Drop files to convert here".

To its right, place an "Output resolution" dropdown with:
- No change, selected by default.
- 720p.
- 1080p.

Below the resolution control, provide:
- A folder picker.
- A folder-processing control labeled "Do all in folder except already converted".
- An "Include subfolders" checkbox, unchecked by default.
- A Start button for folder processing.

Also provide a GPU-use checkbox, a "Remove sound" checkbox, progress, a file-status list, and Cancel. Remove sound is unchecked by default.

Dropping supported video files starts conversion automatically. Process one file at a time; additional dropped files join the queue. Folder processing starts only when Start is pressed.

### Output and safety

- Produce MP4 output beside each original.
- Preserve the original filename stem and append "-Converted" before ".mp4"; for example, Holiday.mov becomes Holiday-Converted.mp4.
- Never modify or overwrite the original.
- Skip an input when its matching converted output already exists.
- Exclude generated "-Converted" files from folder processing, including recursive processing.
- Preserve image proportions.
- Resolution selections only shrink larger videos; never enlarge smaller videos or stretch the image.
- Keep the UI responsive and show completed, skipped, failed, and cancelled work distinctly.
- Prevent conflicting jobs from writing to the same destination.
- Ensure failed or cancelled outputs are not subsequently mistaken for successful conversions. Temporary-output naming and finalization details must be settled during implementation.

### Encoding intent

CPU conversion uses:
- Video: libx264 with snapshotted discrete conversion quality/preset controls; startup defaults are CRF 28 and preset veryslow under T09.
- Audio when enabled: libopus at 64 kb/s.
- MP4: +faststart.
- Remove sound: omit audio using -an instead of audio encoding options.

NVIDIA conversion starts from the user's Packafilm_GPU1080.bat.txt reference. Preserve its intended fast-conversion/good-quality balance, but validate options against the selected FFmpeg and hardware rather than copying blindly.

Remove the reference's Blu-ray compatibility option. Use +faststart for GPU-produced MP4 files too. The resolution dropdown, not a script filename or fixed reference filter, controls resizing.

Do not apply NVIDIA-specific options to AMD or Intel encoders. Other hardware encoders require their own validated settings.


## Folder processing under T04

src/folders.rs scans in the background using opt-in recursion and the existing conversion planner. It excludes nested symbolic links/reparse entries, unsupported/generated/internal inputs, and occupied converted destinations. Enumeration keeps a 16-candidate channel, at most 64 directory iterators, a 1,000,000-entry safety limit, and eight bounded diagnostics. Limits and inaccessible entries are reported as incomplete/error-bearing scans rather than exhaustive success. Root selection is explicit; nested candidates must resolve inside that root.

Folder Browse is asynchronous and does not start conversion. Start snapshots the folder, recursion checkbox, conversion settings, and verified executable. The GUI admits at most 32 candidates per polling batch and waits for queue capacity rather than dropping discovered files. Shared Cancel stops admission/scanning and active/waiting conversions. Filesystem cancellation is cooperative: an OS call on an offline or slow filesystem may return later. T04.1 is complete; native folder interaction and junction acceptance remain in T04.2 To test.

## GPU detection and fallback

Support NVIDIA, AMD, and Intel when the supplied FFmpeg build, installed drivers, and hardware actually provide a usable encoder. Do not require the user to compile a custom FFmpeg build.

Discover candidate encoders and run a bounded encoding test before treating a backend as usable. An encoder name in a capability list alone is not sufficient proof.

Display only the GPU brand actually selected:
- Using GPU - NVIDIA.
- Using GPU - AMD.
- Using GPU - Intel.

Use CPU fallback when GPU encoding is unavailable. Distinguish no detected GPU from a detected GPU with unavailable or failing encoding. Show "GPU not found" only when appropriate; otherwise explain that GPU encoding is unavailable and CPU is being used.

Do not silently claim GPU use after a fallback. Backend preference when multiple brands are usable remains an implementation decision to document.

## First-version scope and acceptance

The first version is successful when:
1. The application starts with the compact conversion-only interface and accurately reports FFmpeg availability.
2. Dropping a supported video starts conversion and produces a playable correctly named MP4 beside the untouched original.
3. No change, 720p, and 1080p behave correctly for larger, smaller, portrait, and non-16:9 inputs without stretching or upscaling.
4. Folder processing skips generated and existing converted outputs, with subfolders included only when requested.
5. Queued files, cancellation, and errors remain understandable and do not leave misleading completed outputs.
6. Sound is retained using the prepared conversion-audio policy unless Remove sound is checked.
7. Available GPU backends are validated, the active brand is reported accurately, and CPU fallback works.


Editing, trimming, streaming, advanced encoding controls, non-Windows support, automatic driver installation, and special custom FFmpeg compilation are outside the first version.

## Conversion planning under T03

src/conversion.rs snapshots settings, preserves original paths and filename stems, excludes generated/internal files, and refuses an occupied destination. src/output.rs reserves temporary outputs and finalizes without replacement. src/jobs.rs implements the single-active-job CPU queue, bounded independent progress/diagnostic readers, cancellation, shutdown, and a maximum of 256 retained jobs. Finished history is evicted before pending work and may be cleared. src/platform.rs contains Windows child process trees in kill-on-close jobs before their suspended initial thread is resumed. src/app.rs connects Convert-tab local file drops to the queue; filesystem planning and encoding run on the worker. T03.2 is complete. T03.3 implementation and automated validation are complete, with native/visual acceptance pending in its To test context.

The initial format allowlist covers MP4/M4V, MKV, MOV, AVI, WMV, WebM, MPEG/MPG, MTS/M2TS/TS, FLV, VOB, OGV, and 3GP/3G2. Actual decoding still depends on the supplied FFmpeg. Audio-only conversion and AviSynth-specific workflows are not enabled in this initial video workflow.

CPU arguments use the agreed libx264 slow/CRF 23 profile, optional first audio stream encoded as Opus at 64 kb/s, and MP4 faststart. Select the first non-attached-picture video stream; subtitles, attachments, additional video/audio streams, and data streams are not copied in this initial profile. Originals remain untouched.

The initial resolution policy uses orientation-aware boxes: 1280x720 or 1920x1080 for landscape, transposed for portrait. Both requested scale dimensions are capped at the input dimensions. Preserve aspect ratio and existing sample-aspect behavior. Odd pixel dimensions receive at most a one-pixel black right/bottom border to make an even output canvas without enlarging the picture. Review portrait behavior and odd-dimension handling in the consolidated test round.

Only an application-reserved temporary sibling MP4 may receive the overwrite flag. Exclusive reservation and normal guard cleanup protect unfinished outputs. The worker requires successful encoder exit, cleaned-up process/pipe ownership, and a cancellation check before finalization. Basic top-level MP4 checks and flushing precede a Windows sibling move without replacement, so another writer's destination is never replaced. Container checks are not full decode/playback validation. The supplied-FFmpeg smoke test separately decodes short generated outputs; native visual/playback acceptance remains pending.

Progress parsing is separate from process success. A progress=end record must never mark a task complete without a successful process exit and safe output finalization.


## Validated encoder integration under T05

src/gpu.rs inventories session display adapters and parses the selected FFmpeg's encoder list. Every listed NVIDIA/AMD/Intel candidate must pass an actual short encode using its full conversion profile, with successful exit, at least one encoded frame, and final progress. Missing/failed encoders are not selected. An inconclusive session inventory never proves that a physical GPU is absent. Each probe command requests an eight-second timeout; at most four commands are attempted per pass. OS process creation and driver calls are not a promise of an interruptible hard wall-clock deadline.

src/gpu_service.rs runs at most one background probe worker and binds every report to its executable path/version snapshot. Changed selections discard stale results. Recheck is explicit after a completed pass. Preference among usable profiles is NVIDIA, AMD, then Intel. src/encoding.rs preserves the agreed stream/audio/resolution/output safety arguments while replacing only the video encoder profile.

The designated NVIDIA reference is supplied and preserved in docs/ENCODING_REFERENCE.md: p7, QP 30, and its reference encoder controls, without bluray-compat. Current linked controls override QP and preset with the snapshotted selections. NVIDIA 720p/1080p resizing now uses scale_cuda with interp_algo=lanczos and the existing orientation-aware, aspect-preserving, shrink-only bounds. Decoding remains software-based: frames are converted to NV12 and uploaded for CUDA resizing, then downloaded for the unchanged even-canvas padding before NVENC encoding. This is not an end-to-end GPU-resident decode/filter pipeline. No change retains the existing padding-only filter without resampling or CUDA transfers. Startup baseline and explicit profile probes exercise generated 1080p frames through the same CUDA filter at 720p; unsupported CUDA filtering fails validation rather than silently substituting software resizing. CPU fallback retains its independent software filter. AMD, Intel, and recording paths are unchanged. This change does not establish that scaling caused the reported script-versus-Converter file-size difference or promise identical output bytes. AMD starts with CQP 23 and balanced quality; Intel starts with global quality 23, medium preset, and disabled lookahead. These are backend-specific defaults, not equivalent-quality claims.

Backend, settings, and executable are snapshotted for dropped inputs and at folder Start. The worker labels GPU startup separately until frame progress exists. Failed GPU attempts may retry CPU once with a fresh temporary, retaining a bounded cause. Cancellation and occupied destinations do not trigger CPU retries. All original successful-exit, container, flushing, no-replace, and temporary-cleanup requirements remain in force. Short Windows probes now use the same process-tree containment as long-running workers.

T05.1-T05.3 are complete; T05 To test owns consolidated physical-device and native quality/performance acceptance.

## Architecture and validation boundaries

Use Rust/Cargo with eframe/egui 0.31.1. Keep conversion UI state, scheduling, FFmpeg argument construction, process management, hardware probing, audio preparation, and output safety separate. Retain Cargo.lock.

Launch processes with explicit argument arrays, never interpolated shell commands. Paths and diagnostics are data. Media processing stays local. Recording/capture/device-input discovery belongs to the separate application, not this project.

Windows media tests require trusted project-root ffmpeg.exe and fail explicitly when absent. They use generated samples, complete video/audio decoding, and exclusively owned temporary fixtures. Portable smoke requires the current ThinLTO executable first and redirects test packaging into its owned temporary root.

Automated evidence is not universal physical-GPU, player, subjective-quality, or performance acceptance. Existing native reports remain scoped to the tested setup; do not manufacture new mandatory review gates or restore intentionally removed tasks. Settings persistence, editing/trimming, streaming, non-Windows support, and automatic prerequisite/driver installation remain outside scope.

## Documentation and working conventions

- docs/README.md is human-facing setup and usage guidance.
- docs/PROJECT.md owns current project scope, architecture, warnings, and settled technical decisions.
- docs/BACKLOG.md owns prioritized tasks and their Design, Decisions, To decide, and To test context.
- docs/HISTORY.md owns append-only chronological implementation outcomes and validation.
- Follow the user-provided MiniGit workflow for payloads, backlog operations, current-state checks, and validation.
- The user approved preparing a sectioned task list. Create it using MiniGit backlog operations, preserving MiniGit-assigned IDs.
- The user approved T01-T08 and full autonomous implementation before a consolidated user test round. Do not request the same approval again. Park task-owned unresolved decisions/tests and continue eligible independent work.
- Work through approved tasks sequentially internally, validate each, keep the project buildable, and do not silently expand scope.
- Defer compatible subjective decisions and unavoidable physical-device tests to a consolidated review checkpoint when safe.
- Complete tasks only after implementation and required validation.
- Follow the active full-automation session limits rather than a patch-count heuristic. Before an authorized rollover or final stop, append durable outcomes to HISTORY and save the authoritative Session handoff as the final project mutation.

## Portable release under T08

src/portable.rs stages only the built Converter executable, docs/README.md, docs/ACCEPTANCE.md, and MANIFEST.txt into an exclusively created dist/Converter-v<version> folder. Occupied names receive suffixes. Copies are compared byte-for-byte; the manifest contains build identity and file sizes, not a signature or cryptographic checksum. Failure cleanup removes only files created by that attempt and never recursively deletes unowned contents. The output parent must be an ordinary directory, not a symlink/reparse entry. PE-signature checks are sanity checks, not native loader acceptance.

FFmpeg remains external: preparation does not copy, bundle, download, install, replace, or execute it. The user can Browse to a separately supplied trusted executable or provide an adjacent copy. Bundling still requires separate approval. Settings persistence and automatic prerequisite installation are not introduced.

Cargo.lock was generated but incorrectly ignored; .gitignore now retains it and excludes generated dist output. Direct developer commands use --locked. Cargo defines a fat-LTO release profile and a thin-release profile inheriting release with ThinLTO. MiniGit v2.3.14 in this workspace actually uses its native Rust route, including automatic version bumps and cargo build --profile thin-release; it did not execute the attempted project-level command overrides. .minigit/project.toml therefore remains type = "rust" without misleading overrides.

The final Windows suite additionally requires a previously built thin-release/converter.exe under Cargo's effective target directory, which may be shared outside the project. It derives that location from the running test executable, invokes only --prepare-portable in a contained process, and verifies application/document copies, manifest version, and absence of bundled FFmpeg. The smoke supplies CONVERTER_PORTABLE_TEST_OUTPUT only to its child process, targeting an exclusively created converter-package-* fixture directly under the canonical system temporary directory. The override requires an absolute existing ordinary directory and rejects unconfined, nested, relative, file, and reparse targets. The fixture is cleaned by its guard, and the successful smoke asserts that its temporary directory is gone. No persistent dist package is created by this test. Without the test override, explicit portable preparation retains the existing project-root dist behavior. Existing releases are not deleted. Rebuild ThinLTO after production or version changes before this smoke; do not rebuild or rerun tests merely to refresh documentation.

Verified deliverable: dist/Converter-v0.1.3 contains Converter.exe (5,638,230 bytes), README.md (10,192 bytes), ACCEPTANCE.md (5,964 bytes), and MANIFEST.txt. No GUI or capture session was launched by the smoke. Relocated-folder GUI startup, external FFmpeg discovery on the intended machine, and physical workflows remain T08 native acceptance.

## Known project layout


- src/portable.rs: no-overwrite local portable staging, owned-file-only cleanup, fixture tests, and actual built-release packaging smoke.
- docs/ACCEPTANCE.md: automated evidence boundaries and the consolidated native acceptance overview.
- src/source_inspection.rs, src/source_preparation.rs, src/deinterlace.rs, and src/frame_deinterlace.rs: bounded evidence and automatic frame-selective BWDIF.
- src/conversion_audio.rs and src/conversion_audio_policy.rs: media-stream selection/readiness and immutable copy-or-Opus output policy.
- src/encoding.rs, src/gpu.rs, and src/gpu_service.rs: backend-specific conversion arguments and executable-scoped GPU validation.
- docs/ENCODING_REFERENCE.md: the supplied NVIDIA reference and its application interpretation.

- docs/PROJECT.md: this project definition.
- docs/BACKLOG.md: current work queue, task-owned context, counters, and canonical project Session handoff; preserve intentional user edits/removals.
- ffmpeg.exe: reported by the user as present in the project root.
- Cargo.toml: Rust package, pinned GUI/dialog dependencies, and conversion-required Windows APIs. src/main.rs: native entry point. src/lib.rs: compiled modules and window-size constants. src/app.rs: converter-only GUI, FFmpeg status, and queue integration. src/settings.rs: conversion settings. src/ffmpeg.rs: executable discovery/validation. src/process.rs: bounded probes. src/conversion.rs: planning/arguments/progress. src/output.rs: temporary reservation and safe finalization. src/jobs.rs: sequential conversion service. src/platform.rs: contained Windows encoder lifecycle.

## Current conversion controls and presentation under T09

This section supersedes earlier fixed conversion-quality/preset defaults and any historical slider-lock or per-slider GPU-validation descriptions. Recording profiles remain unchanged.

src/conversion_controls.rs stores discrete quality and speed plus manual history; relative size is derived, never an independent conserved budget. Shared conversion quality spans integer 20-40, with 20 best and 40 worst. MIN_QUALITY and MAX_QUALITY are shared with the UI to align endpoints, gestures, captions, and encoder arguments. Startup quality remains 28, not the midpoint of the extended range. Speed uses native codec/backend choices under T10: slowest CPU is veryslow for H.264/HEVC and cpu-used 0 for AV1; NVIDIA starts at p7, AMD quality, and Intel veryslow. No native parameter or relative-size position establishes equivalent quality across encoders.

For normalized quality Q = 3 * (40 - quality) and native speed S in 0-60, Small-file travel is 60 - ceil((Q + S)/2). Best/slowest and worst/fastest produce the midpoint; best/fastest produces Big file and worst/slowest produces Small file. With unchanged startup quality 28 and slowest speed, initial derived size is now 42/60 toward Small file. This is a relative preference model, not a measured or predicted file size or cross-encoder quality equivalence.

Changing quality or speed preserves the other encoder choice and recalculates relative size. Changing size chooses actual discrete settings along a monotonic path from a UI-owned gesture origin. Recent manual adjustments are soft preferences, not hard locks. Automatic movements do not update manual recency; a genuine moved-and-returned gesture does. Queued settings exclude gesture state.

src/conversion_controls_ui.rs renders equal-sized frames titled Quality, Speed, and Size. Established widths are preserved after shortening the titles. End labels remain Best but big / Worst but small, Slow but small / Fast but big, and Small file / Big file. Shared caption minimum height is reduced from 34 to 17 pixels, text padding from 4 to 2, and inter-row spacing from 4 to 2; natural wrapped text height and font-size floors remain authoritative. The input rails remain 160 pixels high. Live backend-specific quality appears beneath Worst but small, such as QP40 or CRF28; the current native codec/backend preset appears beneath Fast but big, such as p7 or AV1 CPU cpu-used 0. Captions and handles are painted after input resolution from the same accepted model. Frames reserve equal caption rows, including a blank size row. Thin neutral rails, symmetric ticks, light handles, and subtle shadows remain. There are no locks, blue reachability bars, hover help, preset-position fractions, or Relative only captions.

Conversion GPU discovery is executable-and-codec-scoped under T10, not slider-scoped. Startup checks the default H.264 selection; changing Output format or verified FFmpeg starts a fresh matching pass and clears old availability. The backend row shows pending checking. Slider movements do not restart recognition. A late result cannot replace a held gesture's backend scale; gestures are also invalidated when their codec changes. Explicit profile-scoped probe APIs remain separate, and baseline availability does not prove every possible settings/resolution combination. Runtime failures retain safe same-codec fallback/error handling. Recording discovery/profiles remain independent.

The Convert-tab snapshot explanation and FFmpeg path indicator are removed. FFmpeg shows green FOUND, red NOT FOUND, or CHECKING while validation is pending. The centered window-wide drop headline is dark orange, RGB 255/140/0. Output resolution (downscale only) is left-aligned with the checkbox/frame edge and has a compact measured-width dropdown with a nearby arrow. Output format follows directly below, then No sound. The main vertical scrollbar reserves space rather than overlaying controls; the right column has a 12-pixel inset. Batch convert is centered inside the folder frame above Pick folder / Browse, selected-path wrapping, Include subfolders, START, and scan status. START is centered and text-sized with normal padding, bright red RGB 210/45/45 and white text, including while unavailable; its actual readiness/click gate remains authoritative. Removed explanation text does not change shrink-only behavior, generated-input exclusion, or occupied-output skipping. External FFmpeg approval and local-media safety boundaries are unchanged. The user ended the script-versus-Converter file-size investigation; do not resume it unless requested.

Latest complete automated checkpoint, November 7, 2026: a separate deployable build passed with zero errors and warnings, and the final complete suite passed 287 tests with zero failures, ignored tests, measured tests, filtered-out tests, or warnings. The latest test log identifies package 0.1.24. Test-only popup/layout settling corrections followed the production build; no production code changed after that build. Coverage includes actual headless H.264-to-HEVC-to-AV1 dropdown interaction, same-frame AV1 CPU captions, codec-specific encoder arguments/probes, stale-proof rejection, no slider-triggered rediscovery, snapshotted queued settings, and controlled same-codec GPU-to-CPU retry with fresh temporary outputs. Native appearance, available-machine codec compatibility, and playback acceptance remain in T09.2/T10 To test. No further script/file-size investigation is requested. GUI-framework alternatives were discussed, but no migration was approved.

## Codec selection under T10

Output format is directly beneath Output resolution. Choices are H.264 (default), HEVC, and AV1; output remains MP4. The choices honor selected CPU/GPU backend rather than forcing libx264 for H.264. ConversionSettings snapshots output_format at dropped-file admission and folder Start. Later visible settings do not change queued or active jobs.

CPU implementations are libx264, libx265, and libaom-av1. H.264/HEVC use their native named CPU presets and CRF; AV1 uses cpu-used 0/2/4/6/8, CRF, zero target bitrate, and row multithreading. Current quality remains 20-40 without a cross-codec quality-equivalence claim. HEVC MP4 output is tagged hvc1. Missing or unusable CPU encoders fail explicitly; no codec library, executable, or driver is automatically installed or substituted.

GPU encoder names are codec-specific: h264/hevc/av1_nvenc, h264/hevc/av1_amf, and h264/hevc/av1_qsv. The H.264 reference profile remains intact. HEVC/AV1 use separate minimal native preset/quality controls rather than H.264-only flags. The probe checks the exact requested encoder token in FFmpeg's listing and then requires a successful generated-frame encode; H.264 availability cannot authorize HEVC or AV1.

GpuService keys discovery by verified executable path/version and codec, with revision/active-worker identity guards. Changing codec or executable invalidates old proof and requests a new asynchronous pass. Unchanged selections and slider movements do not restart discovery. Only one worker runs; rapid A-to-B-to-A selection cannot revive an old result. GPU buttons, admission readiness, and backend snapshots use matching codec-scoped proof. Explicit CPU selection can bypass waiting for GPU discovery without claiming GPU availability.

The worker retains the same immutable plan through GPU attempts and CPU fallback. Fallback never silently changes HEVC/AV1 to H.264. NVIDIA resizing retains CUDA Lanczos; CPU fallback has independent software filtering. Audio, faststart, cancellation, original protection, no-overwrite finalization, and recording profiles remain unchanged. Generic Using CPU replaces the misleading hardcoded libx264 activity label; current top-of-window settings are not proof of a running job's snapshotted codec.

T10.1 and T10.2 implementation and automated validation are complete. Parent T10 remains open for native compatibility/playback acceptance. Controlled HEVC/AV1 worker fixtures do not establish real new-codec output decoding or physical GPU compatibility. Andreas withdrew the apparent AV1/HEVC active-job mismatch as a likely settings change; exact GPU model and current FFmpeg version were not established, and no further hardware investigation is authorized by that observation alone.

## Accepted presentation and compact-width refinement, November 7, 2026

Andreas accepted the conversion controls/presentation and authorized closing T09.2 and parent T09; the backlog state operation succeeded. This supersedes earlier references to pending T09 native acceptance. Other tasks retain their independent native/physical acceptance requirements.

Subsequent requested refinements preserve the established unwrapped slider-frame widths using font measurements rather than shrinking them with equal half-window columns. The right-hand options column is compact, Batch convert aligns its right border to the actual resolution-dropdown response, and Output format uses measured selected-text width with its arrow nearby. Settings still render before sliders so accepted codec changes update native captions in the same frame. The minimum window is now 600x480 logical pixels rather than 640x480; initial size remains 800x600.

Ordinary application text now matches the enabled, unhovered No sound checkbox text in each theme. Explicit status, warning, headline, START, and available-vendor colors remain. Unavailable conversion GPU buttons retain normal text brightness without becoming selectable or claiming available hardware. Font-size floors and media safety remain unchanged.

The compact-width/text-brightness checkpoint passed a separate deployable build with zero errors/warnings and all 287 then-existing tests. Coverage includes unwrapped slider labels and stable slider positions at initial/minimum sizes, batch/dropdown edge alignment, ordinary-text brightness, readable unavailable GPU labels, and unchanged unavailable-choice rejection. Authoritative source rereads verified the changes. Exact displayed pixel widths depend on font and display scaling; automated checks do not replace subjective visual feedback on these refinements.

## Application icon integration, November 7, 2026

MiniGit generated assets/icon.png and assets/icon.ico from Andreas's chosen yellow circular arrow/red recording-dot artwork. Converter now explicitly consumes both: build.rs uses pinned winresource 0.1.31 to compile the Windows ICO resource, and src/main.rs decodes compile-time-included PNG bytes into the native viewport icon. These source assets are required to build, not separate runtime files. Existing window dimensions and the non-GUI portable-preparation path are preserved.

This is currently project-specific integration. Andreas expected MiniGit's Generate icon/build workflow to provide it centrally. MiniGit's implementation has not been inspected, so missing functionality, a regression, or an additional configuration step remain possibilities rather than established facts. Do not claim the MiniGit workflow is fixed, automatically revert the Converter integration, or add a second competing resource setup without checking authoritative current source and user intent.

Compile check and deployable build passed without errors/warnings. The icon checkpoint passed 289 tests, zero failures, ignored, measured, filtered-out tests, or warnings; package 0.1.29 was identified in the preceding test log. The first suite attempt timed out in an existing controlled four-attempt GPU fallback test with a shared ten-second wait. An unchanged rerun passed, including the two new binary icon tests; no conversion production code or timeout was altered. New tests validate PNG decoding/native viewport assignment and ICO directory bounds, not the finished executable's resource table or Windows shell-cache behavior. Visual acceptance of Explorer, window, and taskbar icons remains pending.

## Accepted conversion workflows and framed controls, November 8, 2026

Andreas explicitly reported that T03.3/T03 drag-and-drop conversion, T04.2/T04 folder conversion, T10 codec selection, and T05 GPU conversion work. The corresponding parent/subtree state operations succeeded, and their completed To test protocols were cleared. This is user acceptance, not independently observed testing of every codec/backend combination or unavailable GPU brand. T06/T07 recording and T08 portable-release acceptance remain separate.

Both window-size constants now equal 600x640 logical pixels and are checked by regression assertions. The intermediate default-only change was superseded by Andreas's clarification that this must also be the minimum.

Conversion history is labeled Log and its button is Clear log. Clearing still removes only terminal job history, not active or queued work. The Log scroll viewport keeps its available horizontal width so the vertical scrollbar sits at the right edge rather than beside short filenames; its existing 220-pixel maximum height and vertical scrolling remain.

Convert and Record use transparent rounded frames, with padding/minimum height increased to make them two logical pixels wider and taller than the preceding version. Selection is indicated by frame contrast, not blue fill. An active conversion/folder workflow or recording adds a separate one-pixel red outline on the corresponding tab, extending one logical pixel beyond its ordinary frame. Activity indication is independent of the viewed tab; there is no red background fill.

Conversion GPU/CPU buttons also use transparent rounded frames and frame-only selection. Their minimum size is reduced from 72x26 to 64x24 logical pixels. Available-vendor text colors and readable unavailable labels remain; unavailable choices stay disabled and cannot authorize hardware use. Startup selection, explicit CPU preference, matching-codec validation, and fallback behavior are unchanged.

The final deployable build passed with zero errors/warnings. The complete suite passed 290 tests, zero failed, ignored, measured, filtered out, or warnings. Authoritative rereads verified the production and test edits. Regressions cover transparent control fills, frame-only selection, separate active-tab outline bounds, inactive-tab absence of red outlines, compact backend controls, Log labels, and full-width scrolling with thirty short-name rows. Subsequent native cosmetic feedback does not automatically reopen the accepted conversion tasks.

## Explicit FFmpeg download and resolved NVIDIA conversion, November 8, 2026

This section supersedes earlier descriptions of the unresolved NVIDIA conversion investigation and the absence of a download feature. Andreas explicitly authorized Download between Browse and Recheck, fetching ffmpeg-master-latest-win64-gpl.zip from the FFmpeg-Builds latest GitHub release. This approval is for that user-triggered runtime feature, not automatic updates, FFmpeg bundling, driver installation, or unrelated prerequisites.

src/ffmpeg_download.rs uses pinned reqwest with Windows-native TLS trust, fixed HTTPS release locations and bounded redirects, the publisher's exact-asset SHA-256 entry, and bounded streamed transfers. Limits are 512 MiB each for archive and extracted executable, 128 KiB for the checksum manifest, 4 MiB for the ZIP directory, and 4096 entries. Unsafe, encrypted, ambiguous, or unsupported ZIP contents are rejected. Only the expected Windows x86_64 bin/ffmpeg.exe is extracted and flattened; ffprobe and unrelated archive files are not installed. The publisher checksum is an integrity check from the same release authority, not an independent signature.

Staging is exclusively reserved beside the running Converter executable, never relative to the working directory. Windows installation uses replacement with a temporary previous-ffmpeg.exe rollback backup, or a no-replace first installation. The candidate must pass PE checks and background -version validation before installation and must pass a second validation afterward. The backup is retained through installed validation, then removed with this attempt's owned download files after success. Recovery files remain available on uncertain commit/rollback outcomes. A download or cleanup error clears executable proof and requires Recheck or Browse; cached proof is not restored after a potentially failed recovery. The T14 section below defines bounded sharing-conflict retries and cleanup-failure handling.

FfmpegService owns the asynchronous operation and progress text. Download is gated while media work, pending recording admission, or relevant GPU/audio discovery is active. Successful installation invalidates conversion GPU, recording GPU, and audio discovery even if path/version text is unchanged. Browse remains a session-only external selection; Recheck rediscovers standard locations and explicitly invalidates conversion GPU proof.

Executable version validation now has a 60-second limit. Active codec-aware conversion GPU commands have a 30-second limit. These remain bounded, contained background operations; OS process creation/driver calls are not a promise of an interruptible hard wall-clock deadline. H.264 no longer takes the legacy probe_executable shortcut: GUI discovery uses probe_codec for H.264, HEVC, and AV1, while explicit profile requests retain probe_profile_for. The legacy GPU API remains separate and must not be mistaken for the current GUI dispatch.

src/ffmpeg_compat.rs detects timestamp-option support from bounded -h long output during executable validation, with a 60-second query limit. It prefers advertised fps_mode support and otherwise selects advertised legacy vsync support; failed, truncated, or uninformative help does not establish capability. VerifiedFfmpeg stores the typed VideoSyncMode alongside path/version, so identity checks and immutable queued snapshots include it. Its shared conversion_command constructor normalizes only an existing passthrough pair to -fps_mode passthrough or -vsync 0. Both the common GPU-probe path and actual conversion queue use that constructor. Encoder, quality, audio, resizing, output, and non-passthrough timing settings are not changed. Recording profiles remain independent. Diagnostics shows the selected mode and each brand's actual bounded outcome. A failed AMD probe is not evidence of NVIDIA failure. This supersedes the earlier absence of legacy-option handling; it is not a blanket promise of compatibility with every old encoder/filter build.

The timestamp-compatibility/packaging checkpoint passed its deployable build without errors/warnings and its complete 321-test suite with zero failed, ignored, measured, filtered out, or warnings. A test-only correction gives the controlled four-subprocess GPU fallback chain a 40-second total wait instead of the common ten-second wait; all ordering, completion, fallback, original-preservation, and cleanup assertions remain, and production timeouts are unchanged. Andreas accepted Download/install/revalidation and NVIDIA conversion before the legacy-compatibility extension. His complete 2021 FFmpeg NVIDIA/CUDA command also passed with -vsync 0; final in-application old/new selection and conversion review remains T12 native verification. Temporary portable-test output and cleanup are verified under T13. Recording/capture acceptance and portable relocation remain separate T06/T07/T08 work. No further driver changes are justified by the controlled fixture timeout.

## FFmpeg sharing conflicts, successful-install cleanup, and active version under T14

src/ffmpeg_download.rs now preserves native io::Error values through a bounded retry helper. Only raw Windows sharing error 32 is retried, with at most twenty 100 ms pauses per commit operation. Native filesystem-call duration is additional; this is not a hard two-second wall-clock guarantee. Other errors, including partial-replacement errors, return immediately. The same commit wrapper serves installation and rollback. First installation still refuses a racing occupied destination. No process is killed to release a lock.

Candidate download/checksum/extraction/prevalidation and installed revalidation retain their existing ordering. Only after installed validation succeeds does Stage::cleanup_installed remove this attempt's archive, its previous-executable backup when replacing, and the now-empty owned staging directory. Directory removal is non-recursive. Unexpected contents and older download/recovery folders are not deleted. Failed commit or installed validation retains recovery material; successful rollback also retains its recovery folder. Cleanup errors explicitly report that installation and recheck succeeded but cleanup is incomplete, identify the remaining directory, and require Recheck to restore executable proof. Cleanup does not silently report complete success.

Andreas subsequently withdrew the inline-version heading: src/app.rs now displays plain FFmpeg beside FOUND/NOT FOUND/CHECKING/DOWNLOADING. The verified version remains in Conversion GPU diagnostics. Neither a shortened build number nor a creation date is shown in the header. Download progress appears only while downloading; the completed installation sentence no longer remains below the controls. Actual download, installation, permission, and invalid-executable failures remain visible.

src/ffmpeg.rs classifies canonicalization NotFound using std::io::ErrorKind rather than matching localized OS text. When every automatic candidate is genuinely missing, the service retains its unavailable state without exposing the redundant missing-path/Browse detail as a second error label. Mixed missing/invalid candidates and other failures retain their details; absence never establishes executable proof or enables media work.

The conversion checkbox is now Remove sound, retaining the same conversion.no_sound binding and audio-removal behavior. Recording's No sound audio choice is unchanged. These presentation choices supersede earlier inline-version and conversion-checkbox captions. The Download tooltip continues to describe bounded sharing-conflict retries and post-validation cleanup.

The FFmpeg presentation checkpoint passed its deployable build and complete 330-test suite without errors/warnings. Andreas subsequently accepted all four consolidated native review groups: compact presentation, relocated release launch/discovery, old/new FFmpeg conversion compatibility, and recording/audio workflows. This supersedes earlier pending T06/T07/T08/T12/T14 acceptance descriptions; the review is scoped to his tested machine, available devices, and representative cases.

## Accepted native review and resize-stop acknowledgement, November 8, 2026

Andreas reported checks 1, 2, 3, and 4 all OK. Completed To test protocols were cleared and T06, T07, T08, T12, and T14 were marked complete through backlog operations. Previously accepted conversion/control tasks remain closed. The report does not establish every GPU brand, monitor arrangement, FFmpeg build, device-disconnect scenario, or unreported compositor edge case.

Andreas additionally requested an OK popup for recording stops caused by window resizing. T06.4 implements this in src/recording_resize_notice.rs, observed/rendered from the application-level frame update independently of the selected tab. After a completed resize stop with saved output, it displays exactly Recording stopped due to window resizing and an OK button. Acknowledgement does not reopen the same completed recording; a later recording can generate a new notice.

src/capture.rs exposes WINDOW_RESIZED_STOP_REASON, preserving the existing resize validation text. The notice and controlled recording-worker regression share that constant rather than searching arbitrary diagnostics. Manual stops, cancellation, other target changes, failed/incomplete recordings, and missing output do not produce this completed-resize notification. Existing errors, graceful finalization, saved partial output, and capture/encoder behavior remain unchanged.

The popup deployable build passed without errors/warnings. The final complete suite passed 334 tests, zero failed, ignored, measured, filtered out, or warnings. Four new headless tests cover cause/phase/output gating, one-time acknowledgement, later recordings including reused names after a new active recording, exact modal text, and an actual simulated OK click. The existing controlled worker test verifies the shared resize reason, saved output, and temporary cleanup. Authoritative rereads verified the module, application hook, shared constant, and worker-test changes. The new popup's native appearance was not separately observed; automated tests do not capture physical desktops, windows, or audio.

T15 Repair remains queued planning work, with compact shared controls/filter-chain plumbing and Deflicker, Deblock, Denoise, and Deshake children. No repair filter implementation or quality claim is established yet. No MiniGit files, drivers, security controls, or pre-existing release/recovery folders were changed by this work.

## Session-only watchfolder under T16, November 8, 2026

src/watch_folder.rs reuses FolderScan's planner, output exclusions, traversal bounds, and nested-link policy in a background polling worker. Polling and minimum size/modification-time settling each use two seconds. Empty files are not admitted. Settling is heuristic rather than proof that a writer has finished. Sixteen ready paths plus the existing bounded scan channel provide backpressure; a 10,000-path observation map stops explicitly at capacity rather than silently forgetting failed attempts. Incomplete/error-bearing scans stop monitoring with an error. Cancellation remains cooperative around native filesystem calls.

src/watch_ui.rs owns the opt-in checkbox before Pick folder, the requested explanation and red/white Yes start converting confirmation, and current-setting admission. Existing eligible videos are processed too. Every admitted path gets current conversion settings, verified executable, and available backend candidates; later visible changes cannot alter queued snapshots. Unchanged files are attempted once per watch session, including failures. Existing conversion planning, occupied-output skipping, original preservation, safe finalization, and same-codec fallback remain authoritative.

Unchecking stops discovery but leaves queued jobs intact. Cancel stops discovery and cancels conversion. Changing folder/scope stops rather than silently retargeting. Application exit cancels monitoring; there is no persistence or automatic restart. Recording admission and Download are gated while watching; temporary executable/codec validation holds candidate admission without discarding the bounded ready channel.

The deployable build passed without errors/warnings. The final complete suite passed 348 tests with zero failed, ignored, measured, filtered out, or warnings after updating the obsolete Pick folder alignment expectation for its new leading checkbox. Controlled coverage includes actual Yes/Cancel clicks, full-queue retention, current per-admission codec/resolution/audio/executable snapshots, unchanged-failure suppression, recursion/exclusions, safety limits, cancellation, recording admission, and owned temporary cleanup. T16.1/T16.2 are complete; T16 retains only grouped native interaction/playback review. T17, T19, T15, and T18 remain unimplemented at this checkpoint.

## Processing unit and resize-popup presentation under T17/T19, November 8, 2026

src/backend_selection.rs now renders Processing unit as a measured-width dropdown directly beneath Output format, replacing the GPU/CPU button group. Only current validated GPUs and CPU are offered; automatic priority remains NVIDIA, AMD, Intel, then CPU. Existing explicit preference and lower-priority fallback semantics remain. Pending discovery shows Checking unless CPU is explicitly selected and offers CPU without authorizing stale GPU proof. Selection is processed before sliders for same-frame native captions. Available-vendor colors remain; CPU uses normal theme text. This supersedes historical button-group presentation, not validation or encoding policy.

src/recording_resize_notice.rs now reserves 420 pixels of content width and at least 90 pixels of content height, adds spacing, and centers OK horizontally. The exact message, completed/saved-resize gating, one-time acknowledgement, and selected-tab-independent application hook remain unchanged.

The deployable build and complete 350-test suite passed without failures or warnings. Actual dropdown click regressions cover usable-choice listing, CPU/GPU preference changes, pending discovery, unchanged priority/fallback/snapshots, and minimum-width row order. Existing resize tests additionally verify modal dimensions and centered OK before simulated dismissal. T17/T19 implementation is verified and their subjective native review is grouped with T16 in task-owned To test contexts. T15 and T18 remain eligible and unimplemented.

## Optional Repair filters under T15, November 8, 2026

src/repair.rs owns typed repair settings and one shared filter-chain constructor. src/repair_ui.rs renders the optional section immediately below Batch convert. All four filters start off. Deflicker has a 2-30-frame averaging window/default 10; weak Deblock fixes block size at 8 and maps strength 1-10/default 3 to alpha = 0.02 times strength and beta/gamma/delta = 0.01 times strength. Denoise uses hqdn3d strength 1-6/default 2, with spatial chroma = 0.75, temporal luma = 1.5, and temporal chroma = 1.125 times strength. Deshake offers equal rx/ry values 16, 32, 48, or 64/default 16, with mirrored edges.

When any repair is enabled, software yuv420p conversion and enabled Deflicker/Deblock/Denoise/Deshake filters precede the unchanged shrink-only CPU or NVIDIA CUDA resize and even-canvas padding. This is the initial deterministic order, not a universal optimality or GPU-acceleration claim. The all-disabled chain is exactly the old string, including the padding-only No change path. Other vendors use the same software repair prefix with their existing conversion profiles. Recording filters/profiles are not changed.

ConversionSettings includes RepairSettings, so existing admission/queue copies freeze the selected repair parameters. Enabled bounds are checked before argument construction. Runtime failures keep diagnostic text and identify enabled filter names; no fallback removes a requested filter or silently changes the codec. Selected FFmpeg builds must supply the requested filters/options. No plugin, driver, prerequisite, or two-pass stabilization installation is introduced.

The deployable build passed without errors/warnings and the corrected complete suite passed 364 tests without failures/warnings. Generated-media tests show reduced brightness variation, block-boundary energy, and flat-patch noise with coarse-edge retention. Deshake tests validate all four search ranges, preserved geometry/frame count, and nonblank detail, not subjective stabilization. Combined all-filter real queue conversion fully decodes; induced filter failure retains original/unrelated files, explicit diagnostics, and owned temporary cleanup. Pure/headless coverage checks every combination and codec/backend argument contract, snapshots, bounds, checkbox interaction, and actual scrolling to Log at minimum size. T15.1-T15.5 are complete; T15's subjective quality/performance/other-executable review is parked with T16/T17/T19/T18.

## Inline navigation drop hint under T18 and current review checkpoint, November 8, 2026

src/app.rs now renders the orange Drop files anywhere to convert hint in the Convert/Record navigation row, twelve additional logical pixels to the right of Record. The heading font is one logical point smaller, bounded below by the ordinary Body font floor. The fuller Drop files anywhere in the program window to convert wording remains in the tooltip. The obsolete separate headline row and its additional divider are removed; one divider remains below navigation before FFmpeg.

The hint remains Convert-only. The recording-active drop warning and all existing admission/activity behavior remain unchanged. The final deployable build and complete 364-test suite passed without errors/warnings. Headless coverage verifies spacing, vertical alignment, one-line fit at the 600x640 minimum, exact font/color, divider placement, and tab visibility transitions.

The previously implemented work remains verified, with T15.1-T15.5 and T16.1-T16.2 complete. T15/T16/T17/T18/T19 retain their task-owned review contexts; routine appearance feedback must not automatically become an additional mandatory acceptance gate. T20 is newly queued in P2 for half-size slider knobs, default-position arrows, and codec-specific Quality ranges/defaults: H.264 20-30/default 23, HEVC 22-35/default 28, and AV1 28-45/default 32. T20 is not implemented and is independent of the earlier review contexts. HISTORY.md owns detailed implementation outcomes; BACKLOG.md owns the current queue and T20 specification.

## Bounded source inspection under T21.1, November 9, 2026

T21 is the selected implementation task. T21.1 is complete: src/source_inspection.rs provides bounded content-based progressive/interlaced field-order, mixed, possible-telecine, and inconclusive classifications using agreeing idet single-/multi-frame evidence. It samples up to 180 frames in at most three beginning/middle/end windows, with 30-second per-window and 90-second aggregate process budgets. Decoder/filter work uses one thread; diagnostic retention is bounded. Sampling is evidence, not proof of every frame or cadence in an entire source.

src/process.rs now exposes cancellable bounded probes. Cancellation and timeout terminate the owned process tree and collect both pipe-reader results. Native process creation and filesystem calls remain cooperatively bounded. Generated-media fixtures verify both field orders despite false progressive flags, positively detected smooth progressive motion despite false TFF flags, ambiguous progressive patterns, featureless frames, multiple windows, failures, input preservation, and owned cleanup.

An observed T16 watchfolder race was also corrected: src/folders.rs excludes generated file entries before querying path metadata, avoiding an incomplete-scan error when a Converter temporary is renamed/removed during finalization. Actual similarly named directories remain traversable. Directory-name and concurrent temporary-churn regressions cover the correction.

The detector-only checkpoint passed its deployable build and complete 382-test suite without errors/warnings. The following current checkpoint supersedes its earlier unimplemented T20/runtime-integration status.

## Current T20/T21 checkpoint, November 9, 2026

T20 and T20.1/T20.2 are complete. Quality ranges/defaults are H.264 20-30/23, HEVC 22-35/28, AV1 28-45/32, superseding earlier shared 20-40/quality-28 descriptions. GPU Speed defaults are NVIDIA p7, AMD quality, Intel veryslow. Explicit CPU uses fast for H.264/HEVC and the application's libaom-av1 cpu-used 6 choice for AV1. Native values do not establish equivalent quality/performance across encoders.

LinkedControls owns codec/backend identity. Actual scenario changes reset Quality/Speed once and derive Size; unchanged rendering preserves manual values. Normalize quality over the codec interval to 0-60 using integer nearest rounding, then Size = 60 - ceil((quality travel + speed travel)/2). Default Size positions are H.264 GPU 39/CPU 9, HEVC GPU 44/CPU 14, AV1 GPU 37/CPU 14. Admitted settings remain immutable; same-codec automatic CPU fallback retains them. Obsolete gestures cannot restore another scenario.

Visible knob radius is 4.5 instead of nine logical pixels, with smaller shadows/halo. Practical 36x160 input regions, whole-value keyboard steps, readable font floors, and frame widths remain. Arrows mark independent scenario defaults, remain fixed during manual movement, and update on scenario changes. Optional appearance feedback is not a mandatory completion gate.

src/nnedi.rs prepares each conversion once on the background queue before encoder output reservation/backend attempts. Confirmed interlaced sources require explicit weights and successful selected-FFmpeg validation of nsize=s32x4, nns=n64, qual=slow, etype=abs, pscrn=new, with field=tf/bf from content evidence. CPU NNEDI precedes Repair and CPU/CUDA resizing/padding, retains selected encoders and queued controls, and uses passthrough timing without an original-rate override. Recording remains independent. Progressive inputs are unchanged; mixed/possible-telecine/inconclusive evidence produces explicit undeinterlaced status. Sampling is not proof of every frame/cadence.

Weights are embedded from the explicitly supplied root build asset and extracted only when needed into exclusively owned runtime temporary storage. Validate the ordinary readable 13,574,928-byte copy, finite/nonempty coefficients, and embedded-to-extracted SHA-256 equality; retain a Windows read handle denying writes/deletion throughout the job. Children use the owned weights directory and fixed filter basename. Runtime no longer looks for an adjacent or development-root weights file. These checks do not authenticate training data/publisher; no download or substitute algorithm is introduced.

The previous missing-weights blocker is resolved by the user-supplied embedded build asset. T21.2/T21.3/T21.4 are complete, with the operational readiness test retained and passing. Both doubled frame rates, field orders, generated video/audio decoding, bounded timing, geometry, Repair composition, and owned extraction cleanup are verified. Parent T21 retains only the user's offered representative quality/performance review.

Current code checkpoint: Converter 0.1.61 deployable build passed without errors/warnings. Final complete suite passed 415 tests, zero failed, ignored, measured, filtered out, or warnings. Subsequent fixes were test-only, with no production code change after the build. Actual generated-media NNEDI operation is verified; representative native quality/performance review is ready. Do not rebuild or rerun unchanged tests for documentation-only updates.

## Session 3 review reconciliation, November 9, 2026

T17 Processing unit, T18 inline navigation hint, and T19 enlarged/centered resize acknowledgement are complete. Authoritative inspection confirmed their requested production behavior and existing headless interaction/layout/cause-gating regressions. Their implementation checkpoints already passed deployable builds and complete suites; no code changed or tests were repeated for this reassessment. The backlog operations cleared their redundant review-only protocols, recorded verification, and moved all three tasks to Done. This supersedes earlier descriptions of mandatory pending native appearance review, not the historical validation evidence.

Andreas reported T16 checked OK on November 9, 2026. Its native watchfolder review is accepted, its completed To test body is cleared, and T16 is complete through the backlog operation. This is user acceptance on his tested setup, not exhaustive independently observed filesystem coverage. Only parents T15 and T21 remain open for representative native quality/performance review; all their implementation children are complete. Optional cosmetic feedback is not a blocker and accepted conversion/recording/watchfolder workflows are not reopened.

Andreas subsequently approved embedding/extraction for his personal single-EXE build and supplied nnedi3_weights.bin at the project root. T21.2's acquisition decision is resolved without a download or plugin installation. T21.2/T21.3/T21.4 are complete after successful build and operational verification. T21's offered representative performance/quality review is now ready; it remains separate from T15 Repair acceptance. This supersedes the earlier missing-weights and not-ready descriptions.

## Embedded NNEDI weights and operational readiness, November 9, 2026

src/nnedi_embedded.rs includes the user-supplied root nnedi3_weights.bin directly in Converter with an exact 13,574,928-byte compile-time gate. build.rs tracks the asset. Keep it as a required build input; deployed Converter does not look beside itself, in the development root, PATH, or the working directory for runtime weights. FFmpeg remains external. No VapourSynth/plugin installation, automatic acquisition, or alternative deinterlacer is introduced. The user approved this personal packaging; structural/fingerprint checks are not publisher authentication or a redistribution-license determination.

Only confirmed interlaced conversion preparation extracts the embedded bytes, on the existing background worker. Reserve a fresh uniquely named directory atomically beneath the canonical system temporary directory, create its fixed filename exclusively, write in cancellable 64-KiB chunks, close the writer, validate structure, and compare SHA-256 against the embedded bytes. Hold the Windows read handle denying write/deletion through all encoder/fallback attempts. Separate concurrent extractions never share paths.

Preparation failures and queue completion/failure/cancellation explicitly release handles and remove only the owned weights file and empty directory. Guards additionally cover unwinding. Unexpected contents are preserved and cleanup failures identify the retained directory; a safely saved conversion is not falsely reported as an entirely clean success. Cancellation retains preparation/cleanup diagnostics. Crash/power-loss cleanup is not guaranteed. Existing user weights, unrelated temporary files, releases, and recovery folders are never adopted or recursively deleted.

Converter 0.1.61 deployable build passed without errors/warnings. Final complete suite: 415 passed, zero failed, ignored, measured, filtered out, or warnings, including later binary targets and owned temporary portable staging. New extraction tests cover exact bytes/fingerprint, external-file preservation, concurrent lifetimes, collisions, pre/mid-write cancellation, induced write/structural/hash failures, non-recursive cleanup errors, unwind cleanup, and Windows locking.

Actual FFmpeg support probes and all four real queue fixtures pass for both field orders, 25-to-50 and 29.97-to-59.94 progressive output, exact doubled source/output counts, full video/audio decoding, bounded duration/A/V differences, progressive geometry, Repair composition, original/unrelated-file preservation, and runtime cleanup before completion. Pure/controlled tests preserve every codec/backend's selected encoder, snapshots, timing, failure/fallback, and recording isolation. This establishes generated-media operation, not representative full-resolution physical-GPU performance or subjective quality.

Two final corrections were test-only: trim before showinfo so exactly three inspected frames reach that observer, and generate finite fractional-rate video/audio without shortest-stream truncation using passthrough timing. Assert the full source frame count before requiring exact doubled output; no output-count assertion was weakened. No production code changed after the 0.1.61 build, so no additional deployable build or unchanged test rerun is needed. T21 and T15 now retain only their compatible task-owned native review protocols; T16 is accepted and must not be reopened.

## Copy log and current presentation queue, November 9, 2026

T22.1 is complete in Converter 0.1.62. src/conversion_log.rs formats all retained job/status/path/progress/duration/fallback/encoder-diagnostic data plus current conversion/worker errors, including collapsed sections, for an explicit local clipboard command. Copy log replaces the Log heading; the only Clear log button is immediately to its right and removed from beside Cancel. Copying has no queue-mutation authority and performs no transmission. Clear still delegates to the existing terminal-history-only operation; active/queued jobs, Cancel, and progress/count behavior remain unchanged. Empty Copy is disabled unless an error is available to copy.

The deployable 0.1.62 build passed and was copied/launched. An initially reported test-only unused import was corrected with cfg(test); final complete suite passed 421 tests, zero failed, ignored, measured, filtered out, or warnings. Six added headless tests verify full ordered Unicode/multiline formatting for all job phases, actual Copy clicks producing one exact clipboard command, no mutation/clear side effect, error-only/empty behavior, Clear readiness, and unique button order/removal of the old heading at minimum/enlarged sizes. Existing media, NNEDI, packaging, clear-history, and cancellation regressions pass. No new native clipboard-read test is claimed; source rereads verified integration.

The presentation queue is now implemented and verified. T24 parenthesizes the actual accepted native Quality/Speed captions, including AV1 CPU numeric presets, with matching measured caption heights. Repair occupies the left column directly beneath the complete three-slider group: Deflicker/Deblock, then Denoise/Deshake. Each retains its checkbox, bounded numeric/dropdown control, and wrapping explanation. Slider widths, font floors, same-frame scenario updates, defaults/arrows/gestures, snapshots, filter composition, NNEDI, fallback, outputs, and recording behavior are unchanged.

T22.2 captures finite CentralPanel height before the outer ScrollArea and subtracts header/control height measured relative to the content origin. The Log fills the bounded remainder with an eight-logical-pixel bottom margin and an eighty-pixel minimum when controls require outer scrolling. Empty/short logs fill too. Content-relative sizing prevents outer-scroll feedback; the inner full-width Log scroll retains expanded diagnostics and all rows. The bottom status panel stays separate and visible. T23 moves the existing watchfolder checkbox below Include subfolders and labels it Monitor folder, without changing readiness, confirmation, monitoring, or cancellation.

Converter 0.1.64 deployable build passed without errors/warnings. Final complete suite passed 427 tests, zero failed, ignored, measured, filtered out, or warnings. New coverage verifies every painted codec/backend/quality/preset caption, two-column Repair checkbox/numeric/dropdown interaction, minimum/enlarged/resized application geometry, stable repeated-frame/outer-scroll sizing, footer margin, growth beyond 220 pixels, expanded diagnostics, last-row reachability, and Monitor folder confirmation/disabled/uncheck behavior. Existing generated-media, NNEDI/audio/Repair, snapshot/fallback, output safety, recording, clipboard/Clear/Cancel, and portable regressions pass. Native subjective appearance was not independently observed and is not an additional mandatory gate.

T25 is test-only. Two freshly linked suites exposed the same eight existing process/recording fixture timing failures, with an intervening warm pass. Inspection confirmed native launch occurs before Recording is published; the specific OS delay cause was not established. The probe still requires TimedOut under its unchanged 250-ms budget, but no longer asserts an unsupported ten-second total-native-launch bound. Recording fixtures allow forty seconds only during initial Preparing and retain ten-second waits afterward. Production deadlines, process containment, recording assertions, and security settings are unchanged. Recording fixture directories now reserve exclusively, retain ownership before canonicalization, and surface cleanup errors; collision, successful cleanup, induced assertion-unwind cleanup, and unrelated-file preservation pass. No production code changed after the 0.1.64 build; no additional build or unchanged suite repetition is needed for documentation.

## MiniGit backlog persistence warning, November 9, 2026

During Session 4, successful remote backlog mutations were followed by loss of the pre-existing Done records T16/T17/T18/T19/T20 and newly completed T24. A later T24 context update returned item not found; an authoritative complete BACKLOG read confirmed those records were absent while later T22/T23/T25 remained. No removal was authorized. Restored the five original completed subtrees/contexts from the session-start authoritative pack and reconstructed T24's verified completed context using its existing ID, through a SHA-gated structural repair. Preserved counters, open T15/T21 contexts, and later completed records. The engine's precise stale-state/serialization cause is not established.

The bounded report_bug attempt targeting MiniGit was rejected by its unowned-cross-project gate despite the documented reporting exception; no MiniGit bug ID was assigned and no MiniGit source was changed. Investigation/reporting remains blocked on the MiniGit owning workspace and its route. Preserve this evidence for that workspace. Avoid further backlog UI serialization until the persistence issue is resolved or freshly verified; narrowly SHA-gated structural/context repair is the safe recovery path used here. The final Session handoff must likewise preserve the repaired Done records rather than use the affected backlog mutation route.

## Compact three-filter Repair follow-up, November 9, 2026

Andreas approved removing Deblock after reporting insufficient improvement on his representative MPEG artifacts. It is removed from RepairSettings, defaults, enabled names, validation, filter construction, UI, and composition fixtures rather than merely hidden. Its obsolete feature-specific generated-media test and block-only helpers were removed. This is a user-withdrawn feature, not a claim that every deblocking algorithm is ineffective or that representative restoration acceptance passed. Historical implementation evidence remains historical.

Repair keeps the established slider-aligned width but now consists of its heading and two compact rows: Deflicker/Denoise, then Deshake on the left. Each row is checkbox/name, numeric value, left arrow, right arrow. Both adjacent arrow buttons use square minima of 1.5 times the checkbox icon width. Visible explanation paragraphs, Strength prefixes, and unit suffixes are removed; hover text retains units/ranges. Direct numeric entry and bounded dragging remain. Deflicker stays 2-30/default 10 with unit steps; Denoise stays 1-6/default 2 with unit steps; Deshake stays 16/32/48/64/default 16 with sixteen-pixel steps and typed-value normalization. Disabled and endpoint gates remain authoritative.

Converter 0.1.65 deployable build passed without errors/warnings; final complete suite passed 426 tests with zero failures, ignored/measured/filtered-out tests, or warnings. One obsolete Deblock media test was removed, explaining the one-test reduction. New UI coverage verifies stable widths, panel height below 100 logical pixels, no visible explanations/Deblock, font floors, inline geometry and arrow size, actual checkbox/decrement/increment/endpoint/disabled interaction, independent values, and direct numeric entry. Application alignment/Log geometry, every remaining repair combination and encoder contract, snapshots/fallback, actual remaining-filter and NNEDI/audio composition, decoding, output safety, and owned cleanup pass.

The initial suite passed 423 library tests and failed only a synthetic Deshake arrow sequence: a click made the opposite arrow available, but the next synthetic press preceded its next-frame hit-state refresh. A test-only settling frame corrected that sequence; no assertion was weakened and no production code changed after the build. No physical capture, prerequisite acquisition, security change, or full-automation restart occurred. T15/T21 retain only substantive representative review.

The fresh backlog at the start of this follow-up had an empty Done section despite the previously verified recovery. The intervening change was not observed, so its cause is not attributed anew and previously completed IDs are not recreated speculatively. This refinement updates only existing T15/T21 context through SHA-gated patches, preserving the supplied current structure/counters and avoiding the affected remote backlog mutation route.

## Current stabilization and explicit NNEDI checkpoint, November 9, 2026

This section supersedes the older v0.1.65 continuation snapshot. The previous chat's changes had been handed over only in chat, not persisted here: single-resize Deshake/SAR handling preceded explicit NNEDI field-order selection. Current authoritative Cargo identifies Converter 0.1.72. Its deployable build passed without errors/warnings, and the final complete suite passed 456 tests with zero failed, ignored, measured, filtered-out tests, or warnings. No source change followed that build/test checkpoint. Do not rebuild or repeat unchanged tests for these documentation updates.

Auto / TFF / BFF is implemented through the snapshotted RepairSettings.deinterlace_override. Auto retains the conservative existing inspection and skips NNEDI for mixed, possible-telecine, or inconclusive evidence. The user-reported Canon clip still returns Mixed in Auto according to the supplied handoff; that clip was not independently tested here. TFF/BFF are explicit user overrides, not detector verdicts. They bypass classification only: embedded weights, selected-FFmpeg support validation, the approved CPU NNEDI profile, doubled timing, and selected encoder safeguards remain. Neither automatic deinterlacing nor representative Canon quality/performance is claimed fixed.

src/stabilization.rs now prefers vidstabdetect followed by vidstabtransform with zoom=0:optzoom=1 when the Deshake checkbox is enabled. The motion-analysis pass runs once per admitted job after NNEDI preparation and before encoder output reservation/backend attempts. Analysis and encoding use the same upstream CPU NNEDI, Deflicker, and Denoise composition; encoding repeats that upstream filtering. The transform is followed by one final resolution resize, using the existing CPU or NVIDIA CUDA path as applicable, and no explicit crop or padding filter. Codec, selected encoder controls, audio, immutable settings, safe outputs, cancellation, and recording isolation remain.

Only a successful, complete filter listing that lacks a required vid.stab filter selects the explicitly logged existing Deshake fallback. Failed, truncated, or inconclusive listings and actual motion-analysis failures are errors, not permission to substitute another algorithm silently. Capability parsing accepts the two- and three-character filter flag formats while requiring exact video-filter names. The existing Deshake 16/32/48/64-pixel value now applies to that fallback only; it is not a vid.stab strength or smoothing control. Deblock remains removed, and the later phrase deblock stab is awaiting clarification rather than authorizing restoration.

Motion files use exclusively reserved temporary directories, safe generated relative filter filenames, cooperative cancellation, a 256-MiB motion-data cap, and a 24-hour analysis process budget. Native process/filesystem calls are not an interruptible hard wall-clock guarantee. With NNEDI, the motion workspace is a fresh child of its owned weights directory so both passes can use fixed relative names without Windows filter-path escaping. A retained Windows read handle denies motion-file writes/deletion during encoder attempts. Cleanup closes handles and removes only the owned motion file and empty directory before releasing NNEDI storage; failures are reported and unexpected contents preserved. No FFmpeg, weights, plugin, driver, or other prerequisite was downloaded or installed.

src/jobs.rs pins the final filter argument, source/override/weights evidence, and stabilization route in a UTF-8-safe preparation header capped at 8 KiB and 32 actual lines. Encoder diagnostics retain the existing overall 16-KiB/64-line limits, with explicit preparation truncation notices when necessary. This prevents verbose vid.stab output from evicting the NNEDI evidence used by Copy log and operational tests.

Controlled tests cover capability formats, missing-filter fallback, query/analysis failures, cancellation, empty evidence, encoder-argument retention, motion reuse, environment/directory identity, collisions, locks, unwind cleanup, and preservation of unexpected contents. Actual generated queue conversions on the supplied FFmpeg exercise vid.stab with both automatic field orders and explicit TFF/BFF, double-rate frame counts, complete video/audio decoding, duration/synchronization bounds, anamorphic SAR 16/15, one final resize/no padding, original preservation, and removal of owned runtime storage before completion. Generated-media operation and argument contracts do not establish representative stabilization quality, invisible edge fill, or physical-GPU performance.

Three process completion-smoke tests now allow sixty seconds instead of fifteen for native fixture startup/completion, retaining their output bounds, exit-code, and literal-argument assertions. Production process deadlines and the dedicated 250-ms timeout test are unchanged. The related NNEDI fixture now retains directory ownership before fallible canonicalization. These scoped test changes do not diagnose an OS/security cause or justify changing security settings.

Only T15/T21 representative native restoration/stabilization and NNEDI quality/performance reviews remain open. Keep the same trusted FFmpeg for the immediate review; switching executables is not required to fix the parser defect. Inspect visible edges, zoom/detail, motion, duration, audio, actual selected encoder, and elapsed time. No claim that stabilization or automatic deinterlacing is fixed follows from the automated checkpoint. Preserve the existing MiniGit persistence/report-route warning and supplied empty Done section; no engine fix or reconstruction of historical task IDs is claimed.

## Stage-aware conversion progress, November 9, 2026

Current checkpoint: Converter 0.1.73 deployable build passed without errors/warnings. Final complete suite passed 467 tests with zero failed, ignored, measured, filtered-out tests, or warnings. No source changed after the successful build/test checkpoint. These documentation updates require no rebuild or unchanged test rerun.

Andreas supplied a native v0.1.72 Job 9 log showing explicit TFF CPU NNEDI with retained h264_nvenc, log-reported progressive 50-fps output, 312 frames over 6.24 seconds, 1440x1080 geometry/SAR 4:3, and enabled Denoise/vid.stab. This confirms the submitted job used the intended override and retained NVIDIA encoding; it does not independently establish playback quality, synchronization, acceptable performance, or an automatic detector fix. Its reported 0.353x/17.65 seconds describes the encoder pass, not the preceding preparation and motion-analysis time. Earlier Auto jobs on that clip remained Mixed/25 fps.

The conversion bar now presents source/NNEDI preparation, stabilization-support checking, live motion analysis, encoding, and output finalization/temporary cleanup. src/job_work.rs keeps bounded job-ID-scoped work state separately from raw JobView encoder telemetry. src/job_progress_ui.rs renders stage labels and stage-specific Analysis speed or Encoder speed without displaying stale encoder speed during preparation. The existing Log/Copy log progress remains the actual encoder frame/time/speed evidence, not a synthetic combined timestamp.

For actual two-pass stabilization, analysis and encoding each receive half the work bar: Pass 1/2 analyzes stabilization, and Pass 2/2 encodes. This is work progress, not an elapsed-time estimate or ETA; the hover explanation states that distinction. Preparation and unavailable durations are indeterminate. Disabled stabilization or missing-filter fallback uses a single encoding pass rather than reserving a fictional analysis half. Retry labels are explicit, and retained work fractions do not rewind on encoder retries. Running work/finalization is capped at 99%; safe finalization and owned cleanup still govern completion.

src/probe_progress.rs observes bounded stdout progress records and stderr duration evidence while continuing to drain both pipes past their retained-output limits. Its fixed-size line accumulator and latest-snapshot state do not accumulate an unbounded progress queue. src/process.rs delivers callbacks during its existing polling loop and after successful reader collection, outside reader-state locks. The ordinary unobserved runner, process containment, cancellation, pipe cleanup, and timeout budgets remain unchanged. Stabilization analysis now requests informational diagnostics so input duration can be observed while it runs.

New tests verify live observation before child exit with cancellation, continued telemetry beyond capture retention, oversized/partial/unterminated lines, phase weighting, indeterminate durations, retries, raw encoder-telemetry isolation, job-ID/stale-update guards, completion/failure boundaries, and actual headless rendering of stage/percentage/speed labels. Existing generated NNEDI/vid.stab/audio/SAR/cleanup, output safety, recording, clipboard, layout, and portable tests remain passing. No encoder/filter-quality/profile change, prerequisite acquisition, physical capture, or security change was introduced.

T15/T21 substantive native quality/performance reviews remain open. The same representative TFF/Deshake clip can be used to observe the new live stages without switching FFmpeg or changing encoding settings. Optional progress-presentation feedback is not an additional mandatory cosmetic gate. Deblock remains removed pending clarification; Auto detection remains unchanged, and stabilization/representative Canon quality is not claimed fixed.

## Forced deinterlacer comparisons, November 9, 2026

Current checkpoint is Converter 0.1.75: build completed without errors/warnings, and the final complete suite passed 473 tests with zero failed, ignored, measured, filtered out, or warnings. The final mutable-queue correction was test-only; no production code changed after the build.

src/deinterlace.rs adds CPU bwdif, NVIDIA bwdif_cuda, and Intel deinterlace_qsv as explicit double-rate TFF comparisons. The Repair dropdown labels are BWDIF TFF, BWDIF CUDA TFF, and QSV TFF. Existing Auto remains conservative detection followed by CPU NNEDI only for confirmed interlacing; existing TFF/BFF still force CPU NNEDI. No detection fix or alternate algorithm in Auto is introduced.

RepairSettings.forced_deinterlacer is snapshotted with the field override. Alternative methods require explicit TFF, validate the selected executable by processing four generated frames into eight before conversion, and retain their method through encoder fallback. CUDA uses send_field/tff/deint=all; QSV uses explicit TFF frame flags before hardware upload and advanced deinterlacing. The initial QSV rate option was rejected by Andreas's FFmpeg and removed; double-rate readiness still requires actual eight-frame probe output. No successful physical QSV retry has yet been reported.

GPU deinterlacing is independent of the selected encoder. Frames return to system memory before existing Repair, motion analysis, and CPU/CUDA resizing; this is not an end-to-end GPU-resident pipeline. Analysis and encoding receive the same selected-deinterlacer prefix. Alternatives do not extract NNEDI weights, install prerequisites, or silently change algorithms when hardware/filter support fails.

Automated validation includes actual selection of all dropdown choices, pure composition/snapshot/cancellation/error contracts, and generated CPU BWDIF queues at both doubled-rate examples with audio, progressive geometry/SAR, Repair/vid.stab, safe outputs, and owned cleanup. Hardware-specific CUDA/QSV execution and subjective quality/performance remain native review, not automated claims.

Andreas reported that recent tests seemed to work, then requested these comparisons. Do not interpret that general feedback as exhaustive T15/T21 acceptance. He also reported weak stabilization of slight vibrations. At this checkpoint smoothing and fixed/adaptive automatic zoom were discussed but not changed; the following section supersedes that tuning status. Preserve removed Deblock, existing safety boundaries, and the MiniGit persistence/report-route warning.

## Current smoothing and GPU comparison checkpoint, November 10, 2026

The latest build completed without errors/warnings and the final complete suite passed 474 tests with zero failed, ignored, measured, filtered out, or warnings. This supersedes the earlier 473-test checkpoint and the statement that smoothing was not implemented.

The visible Deshake value now controls vid.stab smoothing, default 25, integer range 0-100, step one. RepairSettings.deshake_smoothing is immutable per admitted job and retained by PreparedStabilization through encoder attempts. The transform explicitly uses smoothing=<snapshot>:zoom=0:optzoom=1, followed by one final resize/no padding. The existing internal legacy search/crop range is no longer exposed by this control. Missing-filter fallback explicitly states that it cannot apply the selected vid.stab smoothing; no unrelated fallback/crop change is implied.

The Deinterlace dropdown additionally offers Intel VK TFF and AMD VK TFF. Both use bwdif_vulkan=mode=send_field:parity=tff:deint=all with yuv420p upload/download. Fixed Vulkan device-name substrings select Intel or AMD rather than defaulting to another vendor's device. Actual selected-FFmpeg four-to-eight-frame support validation remains mandatory before conversion. Missing support fails explicitly without silently switching vendor or algorithm; selected encoding remains independent.

The QSV upload pool is reduced from 64 to 16 extra frames following Andreas's v0.1.76 hardware-frame texture-allocation failure. This is a targeted correction attempt, not proof of a driver cause or successful physical QSV operation. QSV uses its separate Intel advanced algorithm, not BWDIF. Native retry of QSV and Intel Vulkan remains outstanding. Andreas cannot currently test AMD, so AMD hardware readiness and representative quality/performance are explicitly unverified.

Pure/interaction tests cover both new methods and device selection, snapshots, double-rate filter contracts, cancellation/errors, encoder/audio/path preservation, smoothing defaults/bounds/direct entry/arrows, and fallback notices. Existing generated CPU BWDIF/NNEDI/vid.stab/audio/SAR, safe outputs, recording, and owned cleanup remain passing. No driver/prerequisite installation or security workaround was performed.

Automatic Mixed-to-TFF handling and automatic BWDIF vendor priority were discussed but remain unimplemented at this earlier checkpoint; the following current section supersedes that status. Preserve T15/T21 native review and the MiniGit persistence/report-route warning.

## Current conversion compatibility checkpoint, November 10, 2026

Current authoritative Cargo version is 0.1.80. Build completed without errors/warnings and the final complete suite passed 490 tests with zero failed, ignored, measured, filtered out, or warnings. No production change followed the successful build/test checkpoint. Documentation-only updates do not require another unchanged build/test run.

Auto BWDIF and BWDIF Auto TFF are explicit additional dropdown choices; existing Auto still uses conservative inspection with CPU NNEDI for confirmed interlacing. Auto BWDIF retains detected field order and applies the user-approved Mixed-to-TFF assumption with explicit evidence that this is not detected TFF. Progressive, possible-telecine, and inconclusive results remain unchanged. BWDIF Auto TFF forces TFF without classification.

Automatic BWDIF probes NVIDIA Vulkan, AMD Vulkan, Intel Vulkan, then CPU BWDIF in that order, stopping at the first successful four-to-eight-frame processing test. Failed candidates are bounded and logged; cancellation never advances to another route. All candidates use BWDIF, not QSV or NNEDI. Hardware devices are selected by vendor-name substring rather than arbitrary device zero. Output returns to software before existing Repair/stabilization/resizing; codec/encoder selection is independent. A selected route is retained through encoder attempts. This is readiness-probe fallback, not automatic deinterlacer switching after a later full-clip processing failure.

Andreas's Intel Vulkan run on 0.1.77 lost its device during hardware-frame allocation; the underlying driver/FFmpeg cause is unestablished. QSV remains a distinct Intel algorithm, with its earlier extra upload-frame reduction from 64 to 16 not yet confirmed to fix native operation. AMD cannot currently be tested on Andreas's hardware. Do not claim these routes operational merely from pure/controlled tests.

src/conversion_audio.rs replaces the runtime assumption that the first listed audio stream is decodable. On the background worker, before source/filter preparation and encoder output reservation, it discovers a complete bounded input listing and validates up to sixteen audio candidates by decoding up to eight frames. The first candidate producing nonempty audio is pinned to the admitted input and verified executable, then mapped by mandatory absolute stream index for every encoder attempt. Short valid tracks are accepted. Remove sound bypasses preparation; a confirmed absence of audio remains video-only, but detected audio with no decodable candidate is an explicit error, not permission to drop sound. Budgets are thirty seconds per process and ninety seconds aggregate; native-call limitations remain. No ffprobe installation or file output is used.

This addresses the stream-selection defect demonstrated by Andreas's v0.1.78 MPEG log: all three encoders mapped undecodable DTS stream #0:0 while MP1 mono stream #0:2 was also listed. The video samples were progressive. Controlled regression coverage models that stream layout and failed-first/successful-later decoding, but successful native conversion and synchronization of the original MPEG clip are not yet confirmed. A bounded readiness decode does not prove an entire track is undamaged.

H.264 CPU and active NVIDIA/AMD/Intel conversion/probe profiles now explicitly request -profile:v high. No codec level is forced. Keep all existing CRF/QP/quality ranges, speed presets, audio codec/bitrate, resolution and frame-rate policy unchanged. Existing MP4 +faststart and HEVC-only -tag:v hvc1 were already implemented; they remain unchanged. High Profile is not applied to HEVC/AV1 or recording. GPU readiness probes use the same H.264 profile options as conversion.

The 490-test suite includes automatic BWDIF priority/field-order/cancellation/failure coverage, actual dropdown interaction, generated automatic and CPU BWDIF/NNEDI/vid.stab/audio/SAR and owned cleanup, audio stream discovery/decode-selection contracts and command identity, and H.264-only profile/container regressions. The following checkpoint supersedes its pending MPEG retry and Mixed policy. Lightweight motion-continuity or compressed-size field-order scoring was discussed but not implemented. Preserve smoothing default 25, removed Deblock, external FFmpeg, embedded NNEDI weights, safe outputs, and the MiniGit persistence/report-route warning.

## Current conservative Mixed policy and audio blocker, November 10, 2026

The latest Mixed-policy build compiled without errors/warnings and the final complete suite passed 491 tests, zero failed, ignored, measured, filtered out, or warnings. No build/test remains pending and no production code changed after that validated checkpoint. Do not repeat unchanged builds/tests for documentation updates.

Andreas explicitly withdrew automatic TFF forcing for Mixed after inspecting the Canon material, which appeared mixed but more like 25p. Auto BWDIF now deinterlaces only confirmed interlaced sources using detected field order. Mixed, progressive, possible-telecine, and inconclusive results remain unchanged without deinterlacer probes. Existing Auto remains conservative NNEDI; explicit TFF/BFF and BWDIF Auto TFF remain intentional user overrides. The detector itself and BWDIF backend priority are unchanged. Updated tests cover conservative Mixed pass-through, both detected field orders, and explicit Mixed overrides.

Andreas reported successful native conversion of the old MPEG on v0.1.80. Its completion log shows the bad zero-channel DTS stream rejected and MP1 #0:2 selected, with NVIDIA H.264 High, mono Opus 48 kHz/64 kb/s, faststart, 1608 frames, and progressive pass-through. Do not keep requesting that same conversion retry as an unresolved blocker. Independent detailed synchronization/playback measurements are not established beyond his reported success and log.

A new Letterman-sample v0.1.80 failure is still unresolved. Its AC-3 5.1(side) input decodes and is correctly selected, but libopus rejects the channel layout during output-encoder initialization. All video backends fail for the same audio reason. Audio preparation currently proves bounded decoding only, not compatibility with the chosen output encoder. No layout remap, mapping-family change, stereo downmix, codec/bitrate change, or surround encoding-readiness fix has been applied. The next scoped implementation must verify an explicit compatible six-channel mapping and actual Opus encoding, preserving sound rather than silently discarding or downmixing it.

The Letterman video inspection is separately Inconclusive overall: two TFF windows plus an inconclusive third window. Do not infer a detector fix, force TFF, or change frame rate from this audio failure. QSV/Intel Vulkan issues, unavailable AMD testing, representative quality/performance review, and the existing MiniGit persistence/report-route warning remain separate. The fresh backlog has T21 but no T15 row; preserve the supplied state and do not speculate about the intervening removal or recreate historical IDs.

## Current six-channel Opus compatibility checkpoint, November 10, 2026

This supersedes the preceding unimplemented surround-audio blocker. Compile check and the separate deployable build passed without errors/warnings. The final complete suite passed 494 tests, zero failed, ignored, measured, filtered out, or warnings. No production change followed that checkpoint; documentation updates do not require unchanged build/test repetition.

src/conversion_audio.rs now requires actual bounded libopus encoding at the existing 64k bitrate after candidate decoding. Selection, encoding readiness, and rejection evidence remain on the background worker before video/filter preparation and output reservation. The existing thirty-second per-process/ninety-second aggregate budgets, cancellation, bounded diagnostics, executable/input identity, and immutable reuse across video-encoder attempts remain. No-audio discovery and Remove sound behavior are unchanged.

Consistent decoded six-channel 5.1(side) evidence selects an explicit pure pan mapping to 5.1: FL/FR/FC/LFE are unchanged and SL/SR map to BL/BR. Explicit six-channel output and Opus mapping family 1 accompany the same mapping in readiness and conversion. No channels are mixed or discarded; conflicting audio output options fail rather than overriding the validated plan. Other layouts receive encoding validation without this remap. Codec/bitrate, video profiles, detection/frame-rate policy, recording, originals, safe outputs, and prerequisite boundaries remain unchanged.

Three added tests cover decoded evidence, exact mapping/option contracts across video encoders and conflict rejection, and generated AC-3 5.1(side) through actual preparation, Opus encoding, full six-channel decoding, source/unrelated-file preservation, and owned cleanup, including short tracks. Generated-media success does not establish original Letterman playback/channel/synchronization acceptance. That native retry is now ready, not blocked on implementation. The old MPEG retry remains accepted; do not repeat it as an unresolved blocker. Keep T21 open for native review and preserve its separate hardware/quality caveats and the MiniGit persistence/report-route warning.

## Current automatic frame-selective BWDIF checkpoint, November 10, 2026

Current authoritative Cargo version is 0.1.85. The deployable build and final complete 484-test suite passed without errors/warnings. No production change followed that checkpoint. Andreas accepted the reported Letterman surround conversion before these deinterlacing changes; independent detailed channel/synchronization measurements are not inferred.

This section supersedes earlier current-runtime descriptions of NNEDI, embedded/extracted weights, visible deinterlacing choices, and all-or-nothing handling of partially interlaced evidence. Andreas approved removing NNEDI because it was too slow. src/lib.rs now compiles src/source_preparation.rs instead of src/nnedi.rs; the embedding/extraction module is unreachable from the build, and build.rs no longer tracks the weights asset. The user's original root weights and retired source files remain untouched. NNEDI is not required to build or run the current application. Historical completed NNEDI task contexts must not be used to restore it.

The Deinterlace dropdown and label are removed from Repair. Automatic BWDIF is the normal path, using NVIDIA Vulkan, AMD Vulkan, Intel Vulkan, then CPU readiness-probe priority, independently of the encoding backend. Internal fixed-route types/fixtures remain for regressions, not as visible user choices. Readiness validates actual selective processing with generated tags for both field orders; later full-clip failures still do not silently switch the deinterlacer.

Bounded sample inspection remains conservative and unchanged. When interlaced content evidence exists, an overall Mixed or Inconclusive result no longer necessarily skips every frame. The conversion graph runs idet per frame and retains deinterlaced output only for agreeing single/multiple TFF or BFF decisions without a repeated-field indication. Progressive, undetermined, conflicting, and repeated-field frames pass through this deinterlacing stage with their original pixels/timestamps. Subsequent selected Repair/resizing still applies. Potential telecine and sources without interlaced evidence retain conservative pass-through.

src/frame_deinterlace.rs partitions all detector combinations into exactly one output route. Both parity candidates are computed; six lanes emit before interleaving, with selection afterward so empty selected categories do not stall until EOF. Candidate processing has a cost even for frames eventually bypassed. Selected frames contribute two fields, other frames one original, so output may have variable intervals rather than a uniform doubled frame rate. The same graph is retained through encoder retries and motion-analysis/encoding passes. No NNEDI weights, new prerequisites, physical capture, or security changes are introduced.

Automated evidence includes all 48 routing combinations, exact native CPU timestamps and unchanged-frame checksums, live pre-EOF output/cancellation, controlled Letterman evidence, generated queue operation for both field orders/rates with audio/Repair/vid.stab/SAR and owned cleanup, and existing safety/recording/portable regressions. Expected queue counts use complete independent per-frame detection evidence. The 484-test total reflects retirement of NNEDI-only tests and addition of the current BWDIF coverage.

Long effective-filter diagnostics preserve head and tail within the existing 4096-byte line limit and mark an omitted middle. This keeps selected deinterlacing and final stabilization/resizing evidence visible without increasing diagnostic budgets.

## Native acceptance and T21 completion, November 10, 2026

Andreas reported that all tested samples seem to work and supplied completed 0.1.85 logs for Letterman, the mostly progressive Canon MTS, a progressive AVI, and the older progressive MPEG. T21 is complete after this representative native acceptance. Its completed To test protocol is cleared and its entire existing subtree is under Done. The Session handoff is empty because no selected implementation or review remains in flight. Preserve the MiniGit persistence/report-route warning; completion used a narrow SHA-gated structural/context update rather than the affected backlog serialization route.

Letterman retained NVIDIA Vulkan BWDIF and NVIDIA HEVC/hvc1, six-channel Opus at the unchanged bitrate, and 1920x1080 geometry. Its 1780 decoded input frames include 1515 qualifying TFF frames and 265 retained originals, producing exactly 3295 output frames. The Canon MTS produced 157 frames from 156 inspected inputs rather than doubling the entire mostly progressive clip, while preserving 1440x1080/SAR 4:3 and stereo audio. The AVI retained 34 progressive frames and MPEG retained 1608 progressive frames without deinterlacing. MPEG still rejects the broken DTS candidate and selects MP1 #0:2. The user-reported working results are acceptance on this setup, not independently measured exhaustive playback, synchronization, channel-placement, or hardware coverage.

The current deployable build and all 484 tests passed without errors/warnings; no production code changed after that checkpoint. Do not rebuild or repeat unchanged tests for these documentation/acceptance updates. NNEDI remains disconnected from compilation and its original assets remain untouched. Do not reintroduce old NNEDI requirements from historical completed child context or reopen unrelated accepted workflows.

Remaining boundaries are compatibility caveats, not unfinished T21 implementation: other hardware/codec combinations are not universally established, and successful NVIDIA HEVC does not resolve the earlier generated CPU libx264 MB-rate/automatic-level warning. The Letterman log also retains its previously observed source decoding warning. No uniform frame-rate override, prerequisite/driver installation, security change, source repair, or all-frames quality guarantee follows from this acceptance. Investigate a new concrete failure or further user request without manufacturing another mandatory review gate.

## Multichannel copy-or-Opus policy under T26, November 10, 2026

Current authoritative Cargo version is 0.1.87. Its deployable build passed without errors/warnings. The final complete suite passed 493 tests, zero failed, ignored, measured, filtered out, or warnings. The final correction was test-only packet-hash parsing; no production code changed after the successful deployable build. Documentation-only completion does not require another unchanged build/test run.

src/conversion_audio.rs retains bounded decoding and immutable audio selection, but now pins one of three output modes before video/filter preparation and encoder-output reservation: unchanged mono/stereo Opus 64k, multichannel stream copy, or multichannel Opus VBR. src/conversion_audio_policy.rs owns consistent decoded channel/layout evidence, selected-stream bitrate interpretation, inclusive threshold decisions, and exact mode-specific audio arguments.

Andreas confirmed copying selected multichannel audio unchanged when its source bitrate is at or below 500000 bit/s and it can be copied into MP4. Higher-bitrate or copy-incompatible audio converts to multichannel Opus. He also approved conversion when source bitrate is unknown, if possible. Opus explicitly uses VBR and a whole-track target of 64000 times the actual decoded channel count: six channels target 384000 bit/s and eight target 512000 bit/s. The source-copy threshold is not an encoded-target clamp. These are aggregate VBR targets, not fixed per-channel allocations or instantaneous ceilings.

Bitrate evidence is scoped to the selected input stream, never the container total or a decoded PCM output. Integer kb/s display is handled conservatively as an interval; a consistent exact stream-local BPS value can resolve it. An unresolved displayed 500 kb/s value is not sufficient to prove <=500000 bit/s and therefore converts. Unknown, invalid, or conflicting bitrate evidence never authorizes passthrough.

Copy readiness uses the selected executable and mandatory stream index to mux up to eight audio packets into a bounded fragmented MP4 pipe. delay_moov permits AC-3 configuration to be established from packets before writing metadata. The probe creates no files; fragmentation is probe-only, while normal conversion retains its existing MP4/faststart arguments and output-safety path. A failed copy-readiness check can select Opus within the existing budgets; cancellation cannot. Subsequent video-encoder attempts reuse the chosen mode without reselecting audio.

Opus readiness uses the same explicit VBR target, channel count, layout, mapping family, and any required pure 5.1(side)-to-5.1 mapping as conversion. Six-channel SL/SR relabel to BL/BR without mixing or discarding channels. Eight-channel 7.1 remains eight-channel. Incompatible layouts or failed encoding readiness fail explicitly, without stereo downmix, codec substitution, or silent sound removal. Copy mode emits no Opus bitrate, VBR, channel-remap, or audio-filter options. Conflicting audio arguments are rejected rather than overriding the prepared plan.

Generated-media tests passed actual 448k six-channel AC-3 passthrough into MP4, exact compressed packet-payload SHA-256 preservation, full decoding and layout checks, short tracks, occupied-output refusal, unknown-bitrate eight-channel Opus at the 512000-bit/s target, copy-incompatible WavPack conversion without downmixing, and higher-bitrate six-channel Opus mapping. Pure tests cover the inclusive 500000 boundary, unknown/zero/above-threshold cases, rounded-display ambiguity, stream-local metadata, consistent decoded layouts, channel-scaled VBR options, conflicts, pre-cancellation/budget exhaustion, and immutable reuse across all twelve CPU/GPU codec encoders. Existing queue/fallback, original/occupied-output, cancellation, deinterlacing/Repair/stabilization, recording, and owned-cleanup/portable regressions passed.

The initial passthrough test exposed the probe's premature MP4 metadata; the deferred-metadata correction was built successfully. The next failure was test-only: FFmpeg framehash may append container-dependent packet-side-data hashes after its payload column. The corrected test compares column six, retaining exact compressed-payload equality and packet counts rather than weakening preservation assertions. The final suite passed after that correction. Generated fixtures do not independently establish representative speaker placement, subjective quality, synchronization, or universal player compatibility. No new mandatory native-review gate is inferred.

## Backlog ownership clarification, November 10, 2026

Andreas explicitly clarified that he can directly edit the backlog and remove tasks he considers complete, and instructed this session to treat the previously missing entries as his intentional edits. This supersedes the earlier precaution against ordinary backlog mutation routes. Do not restore removed historical tasks or infer an engine defect merely from their absence. The historical observations and rejected report remain history, not proof of a current persistence bug or a claim that an engine fix was implemented. Use normal supported backlog operations and preserve the supplied current IDs/counters and task structure.

## Converter-only scope under T27, November 10, 2026

Andreas moved recording into a separate application and requested its removal from Converter. Current authoritative Cargo version is 0.1.88. Compile check and the deployable build passed without errors/warnings; the complete suite passed 414 tests, zero failed, ignored, measured, filtered out, or warnings. Documentation-only updates do not require another unchanged build/test run.

src/app.rs now renders conversion directly, without AppTab, Record controls, recording state, capture/audio/recording-GPU polling, area picker, or resize notification. Convert retains its activity outline and inline drop hint. Folder/drop/watch admission and Download no longer depend on recording state; their existing conversion readiness and safety gates remain. Window dimensions remain 600x640 minimum/default.

Deleted recording-only source files: audio.rs, audio_service.rs, audio_tests.rs, audio_windows.rs, capture.rs, capture_windows.rs, record_ui.rs, recording.rs, recording_gpu.rs, recording_names.rs, recording_resize_notice.rs, and recording_tests.rs. These names are relative to src. Settings no longer contain recording/capture/tab types. Shared output.rs retains conversion reservation/finalization but removes recording-only unique-name helpers and their tests. The direct windows dependency for capture endpoint COM/audio is removed; windows-sys retains conversion GPU inventory, filesystem safety, and contained-process requirements while dropping recording-only features. Cargo updated its lock state during the successful build.

Conversion audio remains in conversion_audio.rs and conversion_audio_policy.rs; do not confuse media-stream audio processing with the removed device-input discovery. Codec/backend controls, multichannel copy-or-Opus policy, automatic frame-selective BWDIF, Repair/vid.stab, snapshots, cancellation, original/no-overwrite protections, portable preparation, FFmpeg Download, and local log controls remain.

The full suite retains conversion/queue/filter/audio/generated-media/safety/watchfolder/layout/portable regressions. New header tests assert the absence of recording controls. A final source grep finds recording only in the two negative UI-regression names. Retired recording/two-tab tests were removed or adapted, not ignored.

README.md and ACCEPTANCE.md now describe the converter-only application and current evidence instead of obsolete recording/NNEDI requirements. Earlier dated milestones in this file remain historical and cannot authorize restoring recording or NNEDI. No separate recording application, existing user recordings/media, source weights, icon artwork, previous release packages, FFmpeg recovery directories, or MiniGit source was changed. Future explicit packages use the new executable; previous packages are not rewritten or deleted.

## Centered conversion hint, November 10, 2026

Andreas requested removing the remaining Convert button and centering the drop-files text. src/app.rs now renders only the horizontally centered orange Drop files anywhere to convert hint above FFmpeg. The redundant Convert button and its activity frame are removed. Existing progress/status, drop admission, font/color/tooltip, divider, window dimensions, and conversion behavior remain.

Converter 0.1.89 passed its deployable build without errors/warnings. The final complete suite passed 414 tests, zero failed, ignored, measured, filtered out, or warnings. Header regressions verify absent navigation buttons/activity frames, horizontal centering, one-line fit, font/color, and the divider above FFmpeg. The first suite exposed an obsolete portable-document check for recording-era No sound and pending review wording; test-only assertions now check Remove sound and the explicit evidence Boundary. No production code changed after the successful build.

README and ACCEPTANCE reflect the centered hint. HISTORY records the outcome. No build/test remains pending; documentation-only updates do not require repetition. The requested new icon images were drawn in chat only: no generated image has been installed into the project or its executable.