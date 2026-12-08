use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::audio::AudioInput;
use crate::settings::{Codec, EncoderKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveEncoder {
    NvencH264,
    NvencHevc,
    X264,
    X265,
}

impl ActiveEncoder {
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::NvencH264 => "h264_nvenc",
            Self::NvencHevc => "hevc_nvenc",
            Self::X264 => "libx264",
            Self::X265 => "libx265",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NvencH264 | Self::NvencHevc => "NVENC (GPU)",
            Self::X264 | Self::X265 => "x264/x265 (CPU)",
        }
    }
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let bundled = dir.join("ffmpeg.exe");
        if bundled.is_file() {
            return Some(bundled);
        }
    }

    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join("ffmpeg.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Common winget location, in case PATH was not refreshed in the explorer shell.
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let packages = PathBuf::from(local).join("Microsoft").join("WinGet").join("Packages");
        if let Ok(entries) = fs::read_dir(packages) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.contains("ffmpeg") {
                    if let Ok(bins) = fs::read_dir(entry.path()) {
                        for bin in bins.flatten() {
                            let candidate = bin.path().join("bin").join("ffmpeg.exe");
                            if candidate.is_file() {
                                return Some(candidate);
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

fn encoder_works(ffmpeg: &Path, encoder: &str) -> bool {
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=256x144:r=1",
            "-frames:v",
            "1",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    matches!(command.status(), Ok(status) if status.success())
}

fn cpu_encoder_works(ffmpeg: &Path, encoder: &str) -> bool {
    // libx265 can take a moment to spin up; a tiny frame is still fast.
    encoder_works(ffmpeg, encoder)
}

/// Picks a working encoder for the requested codec. Falls back from GPU to CPU
/// when the preference is "Auto".
pub fn resolve_encoder(
    ffmpeg: &Path,
    codec: Codec,
    kind: EncoderKind,
) -> Result<ActiveEncoder, String> {
    let gpu = match codec {
        Codec::H264 => ActiveEncoder::NvencH264,
        Codec::Hevc => ActiveEncoder::NvencHevc,
    };
    let cpu = match codec {
        Codec::H264 => ActiveEncoder::X264,
        Codec::Hevc => ActiveEncoder::X265,
    };

    match kind {
        EncoderKind::Gpu => {
            if encoder_works(ffmpeg, gpu.ffmpeg_name()) {
                Ok(gpu)
            } else {
                Err("NVENC is not available on this system. Select Auto or CPU.".into())
            }
        }
        EncoderKind::Cpu => {
            if cpu_encoder_works(ffmpeg, cpu.ffmpeg_name()) {
                Ok(cpu)
            } else {
                Err("The CPU encoder is not available in this FFmpeg build.".into())
            }
        }
        EncoderKind::Auto => {
            if encoder_works(ffmpeg, gpu.ffmpeg_name()) {
                Ok(gpu)
            } else if cpu_encoder_works(ffmpeg, cpu.ffmpeg_name()) {
                Ok(cpu)
            } else {
                Err("No H.264/H.265 encoder is available in the FFmpeg found.".into())
            }
        }
    }
}

pub fn encoder_args(
    encoder: ActiveEncoder,
    fps: u32,
    bitrate_mbps: u32,
) -> Vec<String> {
    let bitrate = bitrate_mbps.max(1);
    let maxrate = (bitrate * 3 / 2).max(bitrate + 1);
    let bufsize = bitrate * 2;
    let gop = fps.max(1) * 2;

    let mut args: Vec<String> = vec!["-c:v".into(), encoder.ffmpeg_name().into()];

    match encoder {
        ActiveEncoder::NvencH264 | ActiveEncoder::NvencHevc => {
            args.extend(
                [
                    "-preset",
                    "p7",
                    "-tune",
                    "hq",
                    "-rc",
                    "vbr",
                    "-b:v",
                    &format!("{bitrate}M"),
                    "-maxrate",
                    &format!("{maxrate}M"),
                    "-bufsize",
                    &format!("{bufsize}M"),
                    "-spatial-aq",
                    "1",
                    "-temporal-aq",
                    "1",
                    "-rc-lookahead",
                    "32",
                    "-multipass",
                    "fullres",
                    "-bf",
                    "3",
                    "-b_ref_mode",
                    "middle",
                    "-g",
                    &gop.to_string(),
                ]
                .map(str::to_string)
                .to_vec(),
            );
            if matches!(encoder, ActiveEncoder::NvencH264) {
                args.extend(["-profile:v", "high"].map(str::to_string));
            } else {
                args.extend(["-profile:v", "main", "-tag:v", "hvc1"].map(str::to_string));
            }
        }
        ActiveEncoder::X264 => {
            args.extend(
                [
                    "-preset",
                    "veryfast",
                    "-b:v",
                    &format!("{bitrate}M"),
                    "-maxrate",
                    &format!("{maxrate}M"),
                    "-bufsize",
                    &format!("{bufsize}M"),
                    "-g",
                    &gop.to_string(),
                    "-profile:v",
                    "high",
                    "-pix_fmt",
                    "yuv420p",
                ]
                .map(str::to_string)
                .to_vec(),
            );
        }
        ActiveEncoder::X265 => {
            args.extend(
                [
                    "-preset",
                    "fast",
                    "-b:v",
                    &format!("{bitrate}M"),
                    "-maxrate",
                    &format!("{maxrate}M"),
                    "-bufsize",
                    &format!("{bufsize}M"),
                    "-g",
                    &gop.to_string(),
                    "-pix_fmt",
                    "yuv420p",
                    "-tag:v",
                    "hvc1",
                ]
                .map(str::to_string)
                .to_vec(),
            );
        }
    }

    args.extend(
        [
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
        ]
        .map(str::to_string)
        .to_vec(),
    );

    args
}

/// Input arguments that read the loopback PCM stream over the local socket.
pub fn audio_input_args(audio: &AudioInput) -> Vec<String> {
    vec![
        "-f".into(),
        audio.sample_format.to_string(),
        "-ar".into(),
        audio.sample_rate.to_string(),
        "-ac".into(),
        audio.channels.to_string(),
        "-i".into(),
        format!("tcp://127.0.0.1:{}", audio.port),
    ]
}

/// Encodes the selected audio input into AAC.
pub fn audio_encode_args(map: &str) -> Vec<String> {
    vec![
        "-map".into(),
        map.to_string(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
    ]
}

pub fn build_args(
    encoder: ActiveEncoder,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_mbps: u32,
    audio: Option<&AudioInput>,
    output: &Path,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "warning".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "bgra".into(),
        "-video_size".into(),
        format!("{width}x{height}"),
        "-framerate".into(),
        fps.to_string(),
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-i".into(),
        "pipe:0".into(),
    ];

    if let Some(audio) = audio {
        args.extend(audio_input_args(audio));
    }

    args.extend(["-vf", "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"].map(str::to_string));
    args.extend(encoder_args(encoder, fps, bitrate_mbps));
    if audio.is_some() {
        args.extend(["-map", "0:v:0"].map(str::to_string));
        args.extend(audio_encode_args("1:a:0"));
    }
    if matches!(encoder, ActiveEncoder::NvencH264 | ActiveEncoder::NvencHevc) {
        args.extend(["-pix_fmt", "yuv420p"].map(str::to_string));
    }
    args.extend(["-movflags", "+faststart"].map(str::to_string));
    args.push(output.to_string_lossy().to_string());
    args
}

pub struct EncoderWorker {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<Result<(), String>>>,
}

impl EncoderWorker {
    pub fn spawn(
        ffmpeg: &Path,
        args: &[String],
        rx: Receiver<Vec<u8>>,
        output: PathBuf,
        frames_written: Arc<AtomicU64>,
        fps: u32,
    ) -> Result<Self, String> {
        let mut command = Command::new(ffmpeg);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }

        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start FFmpeg: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "FFmpeg did not open the video input.".to_string())?;
        let stderr = child.stderr.take();

        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        if let Some(stderr) = stderr {
            let log = log.clone();
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let mut log = log.lock().unwrap();
                    if log.len() >= 60 {
                        log.remove(0);
                    }
                    log.push(line);
                }
            });
        }

        let stop = Arc::new(AtomicBool::new(false));
        let join = {
            let stop = stop.clone();
            let log = log.clone();
            let frames_written = frames_written.clone();
            thread::spawn(move || {
                encode_loop(child, stdin, rx, stop, frames_written, log, output, fps)
            })
        };

        Ok(Self { stop, join: Some(join) })
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            match join.join() {
                Ok(result) => result,
                Err(_) => Err("The encoding thread ended unexpectedly.".into()),
            }
        } else {
            Ok(())
        }
    }
}

impl Drop for EncoderWorker {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn encode_loop(
    mut child: Child,
    mut stdin: ChildStdin,
    rx: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
    log: Arc<Mutex<Vec<String>>>,
    output: PathBuf,
    fps: u32,
) -> Result<(), String> {
    let period = Duration::from_secs_f64(1.0 / fps.max(1) as f64);

    let mut current: Option<Vec<u8>> = None;
    let mut next_tick = Instant::now();
    let mut write_error: Option<String> = None;

    loop {
        if stop.load(Ordering::SeqCst) {
            while let Ok(frame) = rx.try_recv() {
                current = Some(frame);
            }
            if let Some(frame) = current.as_ref() {
                let _ = stdin.write_all(frame);
                frames_written.fetch_add(1, Ordering::Relaxed);
            }
            break;
        }

        let mut got_new = false;
        loop {
            match rx.try_recv() {
                Ok(frame) => {
                    current = Some(frame);
                    got_new = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
        let _ = got_new;

        if let Some(frame) = current.as_ref() {
            if let Err(error) = stdin.write_all(frame) {
                write_error = Some(format!("Failed to send frame to FFmpeg: {error}"));
                break;
            }
            frames_written.fetch_add(1, Ordering::Relaxed);

            // Fixed cadence. If we fall behind we catch up, but never more than
            // half a second at once.
            next_tick += period;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else if now.duration_since(next_tick) > Duration::from_millis(500) {
                next_tick = now;
            }
        } else {
            thread::sleep(Duration::from_millis(8));
        }
    }

    let _ = stdin.flush();
    drop(stdin);

    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => return Err(format!("Failed to finalize FFmpeg: {error}")),
    };

    if let Some(error) = write_error {
        return Err(error);
    }

    if !status.success() {
        let tail = log.lock().map(|l| l.join("\n")).unwrap_or_default();
        let _ = fs::remove_file(&output);
        return Err(format!(
            "FFmpeg exited with an error ({}).\n{}",
            status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            tail.trim()
        ));
    }

    Ok(())
}

