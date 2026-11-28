# Converter

Converter is a compact Windows desktop application for local video conversion using external FFmpeg. Screen recording has moved to a separate application and is no longer included. Converter does not capture screens, windows, microphones, or device audio. Media processing stays local.

## Portable setup

The prepared portable folder contains Converter.exe, README.md, ACCEPTANCE.md, and MANIFEST.txt. FFmpeg is not bundled. Packaging never downloads, installs, replaces, or runs FFmpeg.

Launch Converter.exe and supply a trusted ffmpeg.exe beside it, select one with Browse, or explicitly click Download. The header shows FFmpeg with FOUND, NOT FOUND, CHECKING, or DOWNLOADING. Conversion GPU diagnostics retains the verified path/version and backend results. A missing executable does not enable conversion.

Release builds look beside the running executable, independently of the working directory; they do not search arbitrary PATH/current-directory locations or use a development-root fallback. Debug builds additionally try the project-root FFmpeg. Browse retains its validated selection for this session only. Recheck rediscovers standard locations and retries conversion GPU validation.

The application opens at 600x640 logical pixels and cannot be made smaller, but can be enlarged. The conversion view is always visible. The orange Drop files anywhere to convert hint is centered across the window; there are no Convert or Record navigation buttons.

### Explicit FFmpeg download

Download fetches ffmpeg-master-latest-win64-gpl.zip and its publisher SHA-256 checksum from the approved FFmpeg-Builds latest GitHub release. Only the expected Windows x86_64 bin/ffmpeg.exe is extracted into exclusively owned staging beside Converter. It is validated before installation and rechecked afterward. No automatic updater, FFmpeg bundling, driver installation, or prerequisite installation is introduced.

An existing adjacent FFmpeg is retained as previous-ffmpeg.exe inside this attempt's staging folder until installed validation succeeds. Temporary Windows sharing conflicts receive at most twenty 100 ms retry pauses; unrelated or partial-replacement errors stop immediately. Converter does not kill programs to release locks. Successful cleanup removes only this attempt's archive, temporary backup, and empty directory.

Installation/recovery failures retain reported recovery material. A cleanup failure explicitly identifies the remaining folder and requires Recheck or Browse before further work. Do not delete recovery folders by name. Transfer/archive/retry limits do not guarantee that native filesystem/process calls return within an exact wall-clock time.

HTTPS certificate validation remains enabled. The publisher checksum verifies integrity against that release authority, not an independent software signature. A successful installation invalidates conversion GPU proof even if path/version text is unchanged. Download remains unavailable during conversion, folder work, monitoring/confirmation, or relevant discovery.

Portability is not a guarantee that every Windows host already has all graphics/runtime/driver components. Do not weaken Windows security or install drivers to bypass failures.

## Convert videos

Drop supported local video files anywhere in the program window to start automatically. Work is sequential; later drops join the bounded queue. The conversion view shows waiting, active, completed, skipped, failed, and cancelled jobs. Folder conversion requires START.

Each input produces OriginalStem-Converted.mp4 beside the original. Originals are not modified or overwritten. Existing matching outputs are skipped; a racing writer's destination is never replaced. Unfinished output uses an exclusively reserved temporary file and requires successful encoder exit, cancellation checks, container validation, flushing, and no-replace finalization. Container validation is not a full playback guarantee.

Output resolution defaults to No change. 720p and 1080p shrink larger pictures without stretching or upscaling. Landscape boxes are 1280x720 and 1920x1080, transposed for portrait. The ordinary conversion path may add a one-pixel right/bottom border for odd dimensions; stabilization retains its separately validated final sizing policy.

Output format selects H.264, HEVC, or AV1 in MP4. CPU encoders are libx264, libx265, and libaom-av1. H.264 conversion explicitly requests High Profile without a forced level; HEVC uses hvc1. MP4 retains faststart. Extra audio/video streams, subtitles, attachments, and data streams are not retained by this workflow.

### Quality, Speed, and Size

Quality ranges/defaults are H.264 20-30/23, HEVC 22-35/28, and AV1 28-45/32. GPU Speed defaults are NVIDIA p7, AMD quality, and Intel veryslow. Explicit CPU uses fast for H.264/HEVC and the application's libaom-av1 cpu-used 6 choice for AV1. Native values do not imply equal quality or performance across encoders.

Changing Output format or Processing unit resets the three linked controls once for the new scenario. Subsequent manual adjustments persist until another scenario change. Default arrows remain independent of current values. Size is a relative preference, not a measured or predicted file size.

Drop admission, folder START, and each watchfolder admission freeze the selected settings, executable, and backend candidates. Later visible changes do not alter admitted jobs.

### Sound

Unless Remove sound is checked, Converter selects the first audio candidate passing bounded decoding and output readiness, then reuses that immutable plan across video-encoder attempts. Confirmed absence of audio produces video-only output. Detected audio that cannot be prepared fails explicitly instead of silently dropping sound.

Mono/stereo retains Opus at 64 kb/s. Selected multichannel audio is copied unchanged when its stream-local bitrate is confirmed at or below 500000 bit/s and a bounded MP4 copy test succeeds. Higher-bitrate, unknown-bitrate, or copy-incompatible multichannel audio converts to Opus with explicit VBR at a whole-track target of 64000 bit/s times the decoded channel count: 384000 for six channels and 512000 for eight.

The copy threshold is not an encoded-target clamp. Rounded 500 kb/s evidence alone cannot prove eligibility. VBR targets are aggregate averages, not fixed per-channel allocations or instantaneous ceilings. Channels are preserved without stereo downmix. When required for Opus, six-channel 5.1(side) relabels SL/SR to BL/BR without mixing or discarding signals. Copy mode adds no audio filter.

Readiness is bounded sampling, not proof that an entire track is undamaged or that every player supports its codec.

### Batch conversion and Monitor folder

Browse selects a folder without starting work. START runs one scan; Include subfolders is initially off. Generated outputs, occupied destinations, unsupported inputs, and nested symbolic links/junctions/reparse entries are excluded. Bounded scans report access failures or limits as incomplete, not exhaustive success. Cancellation is cooperative around native filesystem calls.

Monitor folder is directly below Include subfolders. Checking opens an explicit confirmation; Yes start converting admits existing eligible files and later arrivals. Cancel leaves monitoring off.

Polling waits for nonempty files with unchanged size/modification time for at least two seconds. This is a settling heuristic, not proof that writing has finished. Copying under a non-video temporary name and renaming after completion is safer. Full queues apply backpressure; unchanged failed inputs are not retried automatically. Incomplete scans or the 10,000-tracked-path limit stop monitoring explicitly.

Unchecking stops discovery but leaves queued jobs intact. Cancel stops monitoring and cancels conversions. Changing folder/scope stops monitoring rather than silently retargeting. Stop monitoring before Download. Monitoring is session-only and does not restart after reopening Converter.

### Automatic deinterlacing and Repair

Automatic frame-selective BWDIF is the normal path. There is no visible deinterlacer selector and no NNEDI build/runtime weights requirement. Bounded sampling looks for interlaced evidence; potential telecine and sources without interlaced evidence retain conservative pass-through.

When applicable, per-frame idet decisions select BWDIF only for agreeing single/multiple TFF or BFF results without repeated-field indications. Other frames retain their original pixels/timestamps through this stage. Qualifying frames contribute two fields while bypassed frames contribute one original, so intervals may vary rather than uniformly doubling the clip.

Readiness probes NVIDIA Vulkan, AMD Vulkan, Intel Vulkan, then CPU, independently of the encoding backend. The chosen route remains fixed through encoder retries and stabilization passes; later full-clip failures do not silently change deinterlacers. Probe success does not establish every physical device or driver combination.

Repair sits beneath the sliders. Deflicker and Denoise occupy the first row; Deshake is on the second. All three are initially off. Deblock is removed. Each checkbox/name has an inline value and bounded decrement/increment arrows; direct numeric entry remains.

Deflicker uses 2-30 averaging frames, default 10. Denoise uses hqdn3d strength 1-6, default 2. Deshake uses vid.stab smoothing 0-100, default 25, with motion analysis then transform and final sizing. Only confirmed missing vid.stab filters select the explicitly logged legacy Deshake fallback; it cannot apply the selected vid.stab smoothing. Filter/query/analysis failures do not silently remove requested processing.

These repairs can increase processing cost or affect detail/borders. Their goals are not universal restoration guarantees. Requested repair, audio policy, selected codec, originals, cancellation, and safe-output protections remain intact through encoder fallback.

### Processing unit

The dropdown beneath Output format offers CPU and currently validated GPUs. Automatic priority is NVIDIA, AMD, Intel, then CPU. Checking indicates pending discovery; CPU can still be selected explicitly. Slider movement does not restart recognition.

GPU availability requires a successful generated-frame encode for the selected executable and codec, not just an encoder name. NVIDIA downscaling retains CUDA Lanczos; other backends keep independent profiles. Failed encoding attempts may try remaining snapshotted validated backends and CPU with fresh temporaries, without changing codec or omitting requested filters/audio. Cancellation and occupied destinations do not trigger fallback.

Executable validation chooses advertised -fps_mode passthrough, or advertised legacy -vsync 0, and freezes that choice for probes and jobs. Compatibility is not guessed from version dates. Support for one tested old FFmpeg build does not establish universal old-build compatibility.

## Progress and logs

Progress distinguishes preparation, stabilization analysis, encoding, and finalization/cleanup. Two-pass stabilization assigns half the work bar to each pass; this is not an ETA. Unavailable durations remain indeterminate, retries are explicit, and completion still requires safe finalization.

Copy log copies all retained entries and diagnostics, including collapsed content and current conversion/worker errors, to the local clipboard. It does not transmit data or mutate jobs. Review local paths and diagnostics before sharing. Previously evicted diagnostic text cannot be recovered.

Clear log, immediately to its right, removes terminal history only. Active/queued work remains. Cancel stops active and waiting conversion. The Log fills remaining height, with main-panel scrolling at compact sizes and separate scrolling for retained entries.

## Build and portable preparation

Keep Cargo.lock. Build with an existing suitable Windows Rust toolchain and native linker/runtime; no installer runs automatically.

- cargo check --locked performs an inexpensive source check.
- cargo build --profile thin-release --locked prepares the ThinLTO executable.
- cargo test --locked runs the complete suite. Windows media tests require the trusted project-root ffmpeg.exe and a previously built current thin-release/converter.exe under Cargo's effective target directory.
- cargo run --profile thin-release --locked -- --prepare-portable explicitly prepares a portable ThinLTO folder.
- cargo run --release --locked -- --prepare-portable uses the fat-LTO profile.

NNEDI weights are not required. Tests use generated media, not physical capture. The portable smoke invokes only --prepare-portable and redirects packaging into an exclusively owned system-temporary fixture, cleaned afterward. Missing prerequisites fail explicitly rather than silently skipping.

Explicit packaging creates dist/Converter-v<version>, using a new suffix if occupied. It copies the executable and documents without replacement, verifies copied bytes, and records sizes/build identity in MANIFEST.txt. The manifest is not a signature or cryptographic checksum. Failure cleanup covers only files created by that attempt.

Existing release packages, user media, recordings, and FFmpeg recovery folders are not deleted. FFmpeg remains external; resolve applicable redistribution requirements separately before distributing it.

The converter-only 0.1.89 build passed without errors/warnings, and all 414 remaining tests passed without failures, ignored tests, or warnings. ACCEPTANCE.md explains evidence limits. Settings persistence, editing/trimming, streaming, non-Windows support, and automatic prerequisite/driver installation remain outside scope.