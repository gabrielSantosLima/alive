use std::env;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionOpt {
    Native,
    P2160,
    P1440,
    P1080,
    P720,
}

impl Default for ResolutionOpt {
    fn default() -> Self {
        Self::Native
    }
}

impl ResolutionOpt {
    pub const ALL: [Self; 5] = [Self::Native, Self::P2160, Self::P1440, Self::P1080, Self::P720];

    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native",
            Self::P2160 => "4K",
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
        }
    }

    pub fn target_height(self) -> Option<u32> {
        match self {
            Self::Native => None,
            Self::P2160 => Some(2160),
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    Hevc,
}

impl Default for Codec {
    fn default() -> Self {
        Self::H264
    }
}

impl Codec {
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "H.265 / HEVC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderKind {
    Auto,
    Gpu,
    Cpu,
}

impl Default for EncoderKind {
    fn default() -> Self {
        Self::Auto
    }
}

impl EncoderKind {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Gpu, Self::Cpu];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Gpu => "GPU (NVENC)",
            Self::Cpu => "CPU (x264)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Monitor,
    Window,
}

impl Default for SourceKind {
    fn default() -> Self {
        Self::Monitor
    }
}

fn default_fps() -> u32 {
    60
}
fn default_bitrate() -> u32 {
    40
}
fn default_countdown() -> u32 {
    3
}
fn default_true() -> bool {
    true
}
fn default_system_audio() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub source_kind: SourceKind,
    pub monitor_index: usize,
    pub window_title: String,
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub resolution: ResolutionOpt,
    pub codec: Codec,
    pub encoder: EncoderKind,
    pub capture_cursor: bool,
    pub system_audio: bool,
    pub countdown: u32,
    pub minimize_to_tray: bool,
    pub hide_on_record: bool,
    pub output_dir: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source_kind: SourceKind::Monitor,
            monitor_index: 1,
            window_title: String::new(),
            fps: default_fps(),
            bitrate_mbps: default_bitrate(),
            resolution: ResolutionOpt::Native,
            codec: Codec::H264,
            encoder: EncoderKind::Auto,
            capture_cursor: default_true(),
            system_audio: default_system_audio(),
            countdown: default_countdown(),
            minimize_to_tray: default_true(),
            hide_on_record: default_true(),
            output_dir: default_output_dir().display().to_string(),
        }
    }
}

pub fn appdata_dir() -> PathBuf {
    let base = env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Roaming")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Alive")
}

pub fn default_output_dir() -> PathBuf {
    let videos = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|p| p.join("Videos"))
        .unwrap_or_else(|| PathBuf::from("."));
    videos.join("Alive")
}

impl Settings {
    pub fn path() -> PathBuf {
        appdata_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let Ok(raw) = fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let dir = appdata_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = fs::write(dir.join("settings.json"), raw);
        }
    }

    pub fn output_path(&self) -> PathBuf {
        let mut dir = PathBuf::from(&self.output_dir);
        if dir.as_os_str().is_empty() {
            dir = default_output_dir();
        }
        let _ = fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
        let mut path = dir.join(format!("Alive_{stamp}.mp4"));
        let mut n = 1;
        while path.exists() {
            path = dir.join(format!("Alive_{stamp}_{n}.mp4"));
            n += 1;
        }
        path
    }
}

/// Calculates the output size for a source frame, keeping the aspect ratio and
/// never upscaling. Dimensions are rounded to even numbers for H.264/H.265.
pub fn output_size(src_w: u32, src_h: u32, opt: ResolutionOpt) -> (u32, u32) {
    let Some(target_h) = opt.target_height() else {
        return (even(src_w), even(src_h));
    };
    if src_h <= target_h {
        return (even(src_w), even(src_h));
    }
    let scale = target_h as f64 / src_h as f64;
    let width = (src_w as f64 * scale).round().max(2.0) as u32;
    (even(width), even(target_h))
}

fn even(v: u32) -> u32 {
    let v = v.max(2);
    if v % 2 == 0 { v } else { v - 1 }
}
