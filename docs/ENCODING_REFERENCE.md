# Supplied encoding references

## Designated NVIDIA conversion reference

Andreas supplied these scripts on November 6, 2026. The designated reference is `Packafilm_GPU1080.bat.txt`. Its original content is retained below as data only; do not execute this batch script as the application conversion workflow.

    dir/b/s "*.mp4" >filelist.txt
    for /F "delims=;" %%F in (filelist.txt) do ffmpeg -y -vsync 0 -hwaccel cuda -hwaccel_output_format cuda -i "%%F" -vf scale_cuda=iw*.5:ih*.5:interp_algo=lanczos -c:v h264_nvenc -preset p7 -tune 1 -rc 0 -rc-lookahead 36 -surfaces 48 -no-scenecut 0 -qp 30 -b_adapt 0 -qmin 0 -qmax 51 -maxrate:v 40000k -b:v 25000k -bufsize:v 30000k -spatial-aq 1 -temporal-aq 1 -nonref_p 0 -aq-strength 3 -bluray-compat 1 -strict_gop 1 -coder:v cabac -dpb_size 0 -c:a libopus -b:a 64k "%%~dF%%~pF%%~nF"-repack.mp4
    del filelist.txt

## Application interpretation

Preserve the designated encoder controls only when the selected FFmpeg/hardware passes the actual full-profile probe. Use p7 and QP 30, not the alternate QP 36 profile. Numeric tune and rate-control values remain as supplied and are validated by executable probes rather than assumed from a different FFmpeg version.

Remove `-bluray-compat 1`. Retain MP4 faststart, Opus 64 kb/s unless No sound is selected, safe stream mapping, and the application's output naming. Keep the No change/720p/1080p shrink-only, aspect-preserving resolution policy instead of forcing the script's half-size dimensions. NVIDIA 720p/1080p conversions now use `scale_cuda` with `interp_algo=lanczos`. The pipeline deliberately retains software decoding, converts to NV12, uploads for CUDA resizing, and downloads before the existing software even-canvas padding and NVENC encode. No change remains padding-only without resampling or CUDA transfers. This is not the script's full GPU-resident decode/filter pipeline and does not promise identical frames, bytes, or speed. Both startup and explicit profile probes exercise the shared CUDA resizing path with generated frames; unavailable CUDA filters are not silently replaced with software scaling. Existing safe CPU fallback remains separate. Current linked controls override the reference QP/preset; the extended quality range is 20-40, so lowest quality and slowest NVIDIA speed now map to QP 40/p7, while the script uses QP 30/p7. Live captions expose the actual current quality value and native preset. Retain the designated script's `-vsync 0` timestamp pass-through control in both the full-profile probe and actual conversion. The native November 7 acceptance screenshot showed that the user's selected FFmpeg rejects the substituted `-fps_mode` option before NVIDIA encoding starts; do not require that substitution or treat its argument-parser failure as proof that NVIDIA hardware is unavailable. Actual executable/profile validation remains mandatory. The reported file-size difference is not yet causally attributed to scaling.

Never inherit the script's unconditional overwriting, wildcard enumeration, intermediate file list, or naming. Only an exclusively reserved application temporary can receive overwrite permission; finalization must not replace another writer's destination.

## Other supplied scripts

`Packafilm_GPU_1080drop.bat.txt` is an alternate NVIDIA profile using QP 36 and a fixed 1080 CUDA filter. It is not the designated conversion baseline.

`Packafilm.bat.txt` demonstrates half-size libx265, slow, 10-bit, CRF 24, and copied audio. `Packafilm_1080_quality.bat.txt` demonstrates libx264 veryslow, animation tuning, and CRF 28 with Opus audio. These are contextual references, not replacements for the approved CPU conversion profile of libx264 slow/CRF 23, Opus 64 kb/s, and MP4 faststart.

Recording remains a separate profile: NVIDIA p4/CQ 20 is the agreed recording baseline. Do not substitute it for NVIDIA conversion.