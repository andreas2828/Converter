# Converter acceptance and evidence

## Current checkpoint: November 10, 2026

Converter 0.1.89 is conversion-only at Andreas's request: screen recording now belongs to his separate application. The recording tab, settings, capture/device-discovery services, recording encoder profiles, resize-stop popup, recording-only source/tests, and collision-suffixed recording-output helpers are removed, not merely hidden. The remaining Convert button is also removed, and the orange drop-files hint is centered.

Compile check and the deployable build passed without errors/warnings. The final complete suite passed 414 tests, with zero failed, ignored, measured, filtered out, or warnings. The previous 493-test suite included recording and obsolete two-tab coverage; the smaller suite does not represent silently skipped recording tests.

Historical implementation and acceptance outcomes remain in docs/HISTORY.md. This document describes the current product rather than requirements for retired recording features.

## Automated evidence

| Area | Evidence | Boundary |
| --- | --- | --- |
| Conversion-only UI | Centered persistent drop hint, absent Convert/Record navigation buttons and recording controls, initial/minimum-size rendering, existing layout/Log interaction | Not independently observed native appearance |
| Conversion and queue | Planning, naming/skipping, immutable settings, bounded queue, cancellation, truthful errors/fallback, generated conversions and decoding | Not every source file or native player |
| Safe output | Original preservation, occupied/racing destination refusal, exclusively reserved temporary files, validation and no-replace finalization | Basic container checks alone are not full playback validation |
| Video and sizing | H.264/HEVC/AV1 contracts, native quality/speed scenarios, shrink-only/aspect/SAR behavior, generated decoding | Not equal quality across encoders or universal hardware compatibility |
| Audio | Bounded stream selection/readiness, Remove sound, channel-preserving Opus VBR, compatible multichannel copy, exact generated compressed-payload preservation | Not exhaustive speaker placement, subjective quality, synchronization, or player support |
| Deinterlacing | Per-frame routing, both field orders, original-frame retention, timestamps/counts, live output/cancellation, generated queue composition | Sampling is not exhaustive cadence classification; GPU probes are not universal hardware acceptance |
| Repair and stabilization | Bounds/snapshots, filter composition, generated-media operation, explicit failures, two-pass integration and owned cleanup | Not guaranteed stabilization, fine-detail preservation, or invisible edge fill |
| Folders/watchfolder | Scope/exclusions, bounded traversal/backpressure, confirmation, readiness, current-admission snapshots, cancellation and owned cleanup | Settling does not prove a writer has finished; not every filesystem/copy pattern |
| Conversion GPU | Codec/executable-scoped generated probes, independent vendor options, preference/fallback and snapshot regressions | An unavailable result is not proof that a brand is installed or operational |
| Portable preparation | Actual built-executable packaging mode, byte/manifest checks, external-FFmpeg policy, owned temporary fixture cleanup | Not native loading on every Windows host or a software signature |

No automated test captures a physical desktop, window, microphone, or playback device. Converter no longer exposes those recording capabilities. Tests use controlled fixtures/generated media; no driver installation or security workaround is used to manufacture success.

## Existing native acceptance

Andreas previously accepted conversion/folder/GPU/control workflows, relocated portable launch and FFmpeg discovery, old/new timestamp-option compatibility, and watchfolder interaction on his tested setup.

On November 10 he accepted representative frame-selective conversion using Letterman, mostly progressive Canon MTS, progressive AVI, and the older MPEG. Those results supported T21 completion on that machine. Later multichannel-copy/Opus policy has generated-media evidence recorded under T26. Neither that history nor this removal claims exhaustive hardware, cadence, synchronization, speaker-placement, or player coverage.

Recording acceptance belongs to the retired implementation and is not a requirement to restore recording in Converter. No changes to the separate recording application are claimed.

## Regression guidance

After a concrete failure or material environment change, use disposable content to check the affected conversion workflow: drop/folder/watch admission, codec/backend identity, audio preservation/removal, requested filtering, geometry/timestamps, playable output, cancellation, and untouched originals/occupied outputs.

For portable use, test a fresh current executable from a relocated path and different working directory, with trusted external FFmpeg discovery. Existing versioned release folders are historical artifacts, not automatically rewritten by this source change.

Known compatibility caveats remain scoped: successful NVIDIA HEVC does not resolve the earlier generated CPU libx264 MB-rate/automatic-level warning; prior QSV/Intel Vulkan failures do not establish their underlying cause; unavailable AMD hardware is not tested by CPU fixtures.

Optional appearance feedback is not a new mandatory acceptance gate. Do not recreate removed historical backlog IDs, reinstall prerequisites, capture physical devices automatically, or weaken security. Keep durable outcomes in HISTORY.md and only genuinely unfinished continuation work in the Session handoff.