# Installer

Alive ships two Inno Setup 6 installers:

| Artifact | FFmpeg | Use |
| --- | --- | --- |
| `AliveSetup-<version>.exe` | downloaded during install | default, smaller |
| `AliveSetup-<version>-offline.exe` | bundled | offline machines / download failure |

Both are built from `inno/alive.iss`, attached to the GitHub release, and
published with `SHA256SUMS.txt`.

## Build locally

Requirements: Rust, Inno Setup 6.7+, and network access for the offline build
(the FFmpeg archive is ~119 MB).

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1 -Version 0.1.0
```

Outputs go to `dist/`:

```text
AliveSetup-0.1.0.exe
AliveSetup-0.1.0-offline.exe
SHA256SUMS.txt
```

Pass `-Mode online` or `-Mode offline` to build only one. Pass `-FfmpegZip` to
reuse a downloaded archive.

## FFmpeg pin

`ffmpeg.lock.json` is the only source of truth:

- version, URL, SHA-256 of the archive;
- SHA-256 of the extracted `ffmpeg.exe`;
- size and license.

The build script downloads the archive, verifies both hashes, and checks that
the binary provides `ddagrab`, `h264_nvenc`, `libx264`, and `libx265`.

To update FFmpeg:

1. Choose a new pinned Gyan `essentials_build` release.
2. Update `url`, `version`, `size_bytes`, `sha256`, and `ffmpeg_exe_sha256`.
3. Run the build script for both modes and test one recording.
4. Commit the lock change.

Never use a moving `latest` URL.

## Installer behavior

- Per-user by default (`%LOCALAPPDATA%\Programs\Alive`) with an all-users option
  in the wizard.
- Stops Alive gracefully through `alive.exe --quit`; falls back to
  `taskkill` only if needed.
- Preserves `%APPDATA%\Alive\settings.json` and `Videos\Alive`.
- Registers Apps & Features and App Paths, creates shortcuts, and ships an
  uninstaller.
- Removes the legacy PowerShell installation entry when upgrading.

## Signing

The build is unsigned today. Signing support is already wired:

- `build-installer.ps1 -PfxPath <file> -PfxPassword <password>` signs
  `alive.exe` and both installers with SHA-256 and a timestamp server.
- The release workflow reads `WINDOWS_CERTIFICATE_BASE64` and
  `WINDOWS_CERTIFICATE_PASSWORD`, imports the PFX into the runner, and passes it
  to the build. Without those secrets the step is skipped.

Never commit a PFX file or password. The Inno Setup uninstaller is not signed by
this hook; use Inno's `SignTool` directive if that is required.

## Licenses

FFmpeg is GPL-3.0. The installer and the installed app include
`THIRD_PARTY_NOTICES.md`, `licenses/GPL-3.0.txt`, and
`licenses/FFMPEG-SOURCE.txt`.
