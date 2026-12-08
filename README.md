<div align="center">

<img src="assets/logo.png" alt="Alive" width="200" />

# Alive

A high-performance Windows screen recorder for capturing the full display or a single app window, with zero-copy NVENC encoding, up to 4K at 144 fps and 200 Mbps, tray controls and global hotkeys.

[![CI](https://github.com/gabrielSantosLima/alive/actions/workflows/ci.yml/badge.svg)](https://github.com/gabrielSantosLima/alive/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/gabrielSantosLima/alive?label=release)](https://github.com/gabrielSantosLima/alive/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

</div>

Alive focuses on one job: recording screen video with excellent image quality
and the lowest possible CPU cost. It captures the whole monitor or a specific
application window, encodes with NVIDIA NVENC when available, and falls back to
x264/x265 on the CPU. The window can stay in the system tray while recording,
and global hotkeys let you start or stop without leaving the app you are using.

## Key features

- **Full screen or app window** — captures a monitor or a single window through
  Windows Graphics Capture.
- **High-quality output** — 30/60/120/144 fps, native/4K/1440p/1080p/720p
  resolution, and 5–200 Mbps bitrate.
- **System audio** — records what plays on the default playback device through
  WASAPI loopback, with AAC audio in the MP4.
- **H.264 or H.265/HEVC** — NVENC on the GPU, with automatic fallback to
  x264/x265 on the CPU.
- **Zero-copy full-screen capture** — `ddagrab` feeds NVENC directly, avoiding a
  GPU-to-CPU round trip.
- **Constant frame rate** — real CFR output, even when the desktop stops
  changing.
- **High-quality Lanczos scaling** — records windows at a lower resolution
  without losing sharpness.
- **Tray workflow** — minimizing or closing the window keeps the recording
  running.
- **Global hotkeys** — control recording from any app.
- **Ready-to-edit MP4 files** — saved to `Videos\Alive` with `+faststart`.
- **System installation** — Start Menu shortcut, Apps & Features entry, and a
  working uninstaller.

## Requirements

- Windows 10 1903+ or Windows 11.
- The official installer handles FFmpeg: the online installer downloads a pinned
  build, and the offline installer includes it. Running from source requires
  FFmpeg 6+ on `PATH` or next to `alive.exe`.
- An up-to-date NVIDIA driver for NVENC. Without a GPU, Alive uses x264/x265.
- Rust 1.95+ only when building from source.

## Getting started

Download the latest installer from
[Releases](https://github.com/gabrielSantosLima/alive/releases):

- **`AliveSetup-X.Y.Z.exe`** — recommended. Installs Alive and downloads a
  pinned FFmpeg build with SHA-256 verification.
- **`AliveSetup-X.Y.Z-offline.exe`** — fallback for offline machines; includes
  FFmpeg in the installer.
- **`SHA256SUMS.txt`** — checksums for both installers.

Verify a download before running it:

```powershell
Get-FileHash .\AliveSetup-0.1.0.exe -Algorithm SHA256
```

The installer defaults to a per-user installation in
`%LOCALAPPDATA%\Programs\Alive` (no UAC). The wizard also allows installing
for all users. It creates Start Menu and optional desktop shortcuts, registers
Alive in **Settings → Apps**, and launches the app.

To remove it, use **Settings → Apps → Alive → Uninstall**. Settings and
recordings are preserved.

### Build the installers locally

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File installeruild-installer.ps1 -Version 0.1.0
```

The script produces `dist/AliveSetup-0.1.0.exe`,
`dist/AliveSetup-0.1.0-offline.exe`, and `dist/SHA256SUMS.txt`. It requires
Inno Setup 6.7+ and downloads/validates the pinned FFmpeg build for the offline
installer.

## Usage

1. Choose **Full screen** or **App window**.
2. Select the monitor or window, then adjust resolution, FPS, bitrate, codec,
   and encoder.
3. Click **Start recording** or press `Ctrl+Shift+R`.
4. Alive moves to the tray. Stop with the same hotkey or from the tray menu.
5. Recordings appear in `Videos\Alive` and in the **Recent** list in the
   sidebar.

| Action | Hotkey |
| --- | --- |
| Start / stop recording | `Ctrl + Shift + R` |
| Show / hide the window | `Ctrl + Shift + A` |

### Command line

Useful for automation and testing:

```powershell
alive --list
alive --record --monitor 1 --duration 15 --fps 60 --bitrate 40 --resolution native --out test.mp4
alive --record --window "Visual Studio Code" --fps 60 --bitrate 40 --resolution 1080 --cursor
alive --record --monitor 1 --duration 15 --no-audio --out silent.mp4
```

## Configuration

| Setting | Options |
| --- | --- |
| Source | Full screen or a specific app window |
| Resolution | Native, 4K, 1440p, 1080p, 720p |
| FPS | 30, 60, 120, 144 |
| Bitrate | 5–200 Mbps |
| Codec | H.264, H.265/HEVC |
| Encoder | Auto, GPU (NVENC), CPU (x264/x265) |
| Cursor | Capture or hide the mouse cursor |
| System audio | Record the default playback device or keep the video silent |
| Countdown | Off, 3 s, 5 s |
| Tray | Keep running when minimized, hide the window while recording |

Settings are stored in `%APPDATA%\Alive\settings.json`.

## Performance

Measured on an AMD Ryzen 7 5700X3D, 32 GB RAM, NVIDIA RTX 4060 Ti, Windows 11
25H2, 2560×1440 @ 144 Hz display. OBS Studio 32.2.1 with NVENC, 1440p60,
40 Mbps CBR, preset p7. Alive with NVENC p7, VBR 40 Mbps, lookahead 32,
full-resolution multipass, temporal AQ, and CFR.

| Full screen, 1440p60, ~40 Mbps | OBS | Alive |
| --- | --- | --- |
| Encoder CPU time (8 s average) | 0.78–0.95 s | **0.23–0.41 s** |
| Average CPU usage (share of one core) | ~10–12% | **~3–5%** |
| Frame rate | 60 fps | **60 fps CFR** |
| Delivered bitrate | 40.0 Mbps | 39.8–40.3 Mbps |
| VMAF (same clip, 40 Mbps) | 94.63 | 94.51 |
| Default quality profile | 3 Mbps / Small preset | **40 Mbps / p7 / AQ** |

### Benchmark hardware

| Component | Specification |
| --- | --- |
| CPU | AMD Ryzen 7 5700X3D — 8 cores / 16 threads, 3.0 GHz base |
| GPU | NVIDIA GeForce RTX 4060 Ti, driver 610.88 |
| Memory | 32 GB |
| OS | Windows 11 25H2 (build 26200) |
| Display | Samsung Odyssey G5 — 2560×1440, 144 Hz, 100% scaling |
| Benchmark date | December 2026 |
| OBS | 32.2.1, NVENC H.264, WGC monitor capture, 1440p60, CBR 40 Mbps, preset p7, lookahead 28, multipass qres, 2 B-frames |
| Alive | NVENC H.264, 1440p60, VBR 40 Mbps, preset p7, lookahead 32, full-resolution multipass, temporal AQ, 3 B-frames, CFR |

### Benchmark results

![Encoder CPU time and average CPU usage](assets/benchmarks/cpu.png)

![VMAF quality at 40 Mbps](assets/benchmarks/vmaf.png)

### Methodology

- The scene is a 1440p60 synthetic test pattern with high-entropy noise, captured
  full screen on the same machine for both tools.
- CPU usage is the encoder process time over an 8-second sample: `obs64.exe` for
  OBS, and the FFmpeg process for Alive. The bars show the average and the error
  bars show the observed range across runs.
- VMAF is measured by encoding the same 10-second source clip at 40 Mbps with
  each encoder configuration and comparing the result against the reference.
- Bitrate is read from the output files with `ffprobe`.
- Results are specific to this machine, Windows version, driver, and scene.
  Different hardware and content will produce different absolute numbers.
- The charts are generated by `assets/benchmarks/make_charts.py`.

**Why Alive is faster:** full-screen capture uses `ddagrab` plus NVENC without
copying frames to the CPU (zero-copy). OBS composites a scene and moves frames
through the CPU/GPU pipeline in several cases. The result is roughly 2–3× less
CPU for the same quality.

**Quality:** at the same bitrate the two encoders are technically tied
(VMAF 94.5 vs 94.6; the difference is noise). Alive's advantage is its defaults:
it records at 40 Mbps with preset p7, while the tested OBS profile was set to
3 Mbps. Raise OBS to 40 Mbps and quality becomes equivalent, but Alive still
uses about half the CPU. The bitrate slider goes up to 200 Mbps for
near-lossless files.

**Where OBS is still better:** microphone audio, scenes with multiple
sources, overlays, transitions, and live streaming. Alive captures system audio
through WASAPI loopback and is deliberately focused on screen and window
recording.

## Development

```powershell
cargo check --locked --all-targets
cargo test --locked --all-targets
cargo build --release --locked
```

Formatting and Clippy cleanup is pending; CI does not enforce them yet.

### How it works

- **Full screen** — FFmpeg `ddagrab` (DXGI Desktop Duplication) feeds NVENC
  directly with no CPU copy. Smaller resolutions use GPU scaling; if the driver
  does not support the direct path, Alive falls back to Windows Graphics
  Capture. On multi-monitor setups Alive uses WGC so the selected monitor is
  always captured correctly.
- **Window** — Windows Graphics Capture through `windows-capture`; frames are
  converted to BGRA and sent to FFmpeg/NVENC. A dedicated encoder keeps a
  constant cadence and duplicates the last frame when needed.
- **Fallback** — if NVENC is unavailable, Alive uses `libx264`/`libx265` on the
  CPU automatically.
- **UI** — egui/eframe, with tray support (`tray-icon`) and global hotkeys
  (`global-hotkey`).

## Releasing

Releases are created through the **Release** GitHub Actions workflow
(`workflow_dispatch`). It runs the CI quality gate, creates the tag and GitHub
release, and builds the Windows binary:

```bash
gh workflow run release.yml -f bump=minor -f summary="Initial release"
```

The first release is `v0.1.0`. Release notes are generated from Conventional
Commits using `docs/RELEASE_TEMPLATE.md`.

The release workflow also builds and attaches both installers and
`SHA256SUMS.txt`. FFmpeg is distributed under GPL-3.0; see
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and `licenses/`.

## License

This project is licensed under the MIT License. See the [LICENSE](LICENSE) file
for details.
