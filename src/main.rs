#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod capture;
mod ffmpeg;
mod settings;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use capture::{RecordOptions, Session, Target};
use settings::{Codec, EncoderKind, ResolutionOpt, Settings};
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }

    if args.iter().any(|a| a == "--quit") {
        request_quit();
        return ExitCode::SUCCESS;
    }

    if args.iter().any(|a| a == "--list") {
        list_targets();
        return ExitCode::SUCCESS;
    }

    if args.iter().any(|a| a == "--record") {
        return match run_cli(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        };
    }

    let guard = match single_instance::SingleInstance::new("alive-screen-recorder") {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("failed to start: {error}");
            return ExitCode::FAILURE;
        }
    };

    if !guard.is_single() {
        message_box(
            "Alive is already running.\n\nLook for the tray icon near the clock.",
            "Alive",
        );
        return ExitCode::SUCCESS;
    }

    if ffmpeg::find_ffmpeg().is_none() {
        message_box(
            "FFmpeg was not found.\n\nInstall it with: winget install Gyan.FFmpeg\nor reinstall Alive.",
            "Alive",
        );
    }

    match app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            message_box(&format!("Could not open Alive:\n{error}"), "Alive");
            ExitCode::FAILURE
        }
    }
}

fn quit_event_name() -> Vec<u16> {
    "Local\\AliveQuitEvent\0".encode_utf16().collect()
}

fn request_quit() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};

    let name = quit_event_name();
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !handle.is_null() {
            let _ = SetEvent(handle);
            let _ = CloseHandle(handle);
        }
    }
}

fn print_help() {
    println!(
        "Alive — screen recorder\n\n\
Usage:\n  alive                          open the interface\n\
  alive --list                   list displays and windows\n\
  alive --record --monitor 1     record the full screen\n\
  alive --record --window Chrome record a window\n\n\
Recording options:\n\
  --duration 10       seconds (0 = until Ctrl+C)\n\
  --fps 60            24, 30, 60, 120 or 144\n\
  --bitrate 40        Mbps\n\
  --resolution native | 4k | 1440 | 1080 | 720\n\
  --codec h264 | hevc\n\
  --encoder auto | gpu | cpu\n\
  --cursor            include the cursor\n\
  --no-audio          record video only\n\
  --out path.mp4      output file"
    );
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let get = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };

    let fps = get("--fps")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(60);
    let bitrate = get("--bitrate")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(40);
    let duration = get("--duration")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(10);
    let resolution = match get("--resolution").as_deref() {
        Some("4k") | Some("2160") => ResolutionOpt::P2160,
        Some("1440") => ResolutionOpt::P1440,
        Some("1080") => ResolutionOpt::P1080,
        Some("720") => ResolutionOpt::P720,
        _ => ResolutionOpt::Native,
    };
    let codec = match get("--codec").as_deref() {
        Some("hevc") | Some("h265") => Codec::Hevc,
        _ => Codec::H264,
    };
    let encoder = match get("--encoder").as_deref() {
        Some("gpu") => EncoderKind::Gpu,
        Some("cpu") => EncoderKind::Cpu,
        _ => EncoderKind::Auto,
    };

    let (target, width, height, label) = if let Some(name) = get("--window") {
        let window = Window::from_contains_name(&name)
            .map_err(|_| format!("no window containing \"{name}\" was found"))?;
        let rect = window.rect().map_err(|e| e.to_string())?;
        let width = (rect.right - rect.left).max(2) as u32;
        let height = (rect.bottom - rect.top).max(2) as u32;
        let title = window.title().unwrap_or_else(|_| name.clone());
        (Target::Window(window), width, height, title)
    } else {
        let index = get("--monitor")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1);
        let monitor = Monitor::from_index(index).map_err(|e| e.to_string())?;
        let width = monitor.width().map_err(|e| e.to_string())?;
        let height = monitor.height().map_err(|e| e.to_string())?;
        let name = monitor.name().unwrap_or_else(|_| format!("Monitor {index}"));
        (Target::Monitor(monitor), width, height, name)
    };

    let settings = Settings::default();
    let output = get("--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| settings.output_path());

    println!("Alive — recording \"{label}\" ({width}x{height}, {fps} fps, {bitrate} Mbps)");
    println!("Output: {}", output.display());

    let mut session = Session::start(RecordOptions {
        target,
        width,
        height,
        fps,
        bitrate_mbps: bitrate,
        resolution,
        codec,
        encoder,
        capture_cursor: args.iter().any(|a| a == "--cursor"),
        system_audio: !args.iter().any(|a| a == "--no-audio"),
        output: output.clone(),
    })?;

    let start = std::time::Instant::now();
    let mut last_report = 0u64;
    loop {
        thread::sleep(Duration::from_millis(200));
        let elapsed = start.elapsed().as_secs();
        if elapsed != last_report {
            last_report = elapsed;
            println!(
                "  {}s  frames: {}  capture fps: ~{}",
                elapsed,
                session.stats().frames_written.load(std::sync::atomic::Ordering::Relaxed),
                session.stats().frames_captured.load(std::sync::atomic::Ordering::Relaxed) / elapsed.max(1)
            );
        }
        if duration > 0 && start.elapsed() >= Duration::from_secs(duration) {
            break;
        }
        if session.source_closed() {
            println!("  window closed, finishing...");
            break;
        }
    }

    let result = session.stop()?;
    println!(
        "Done: {} ({:.1}s, {} frames, {:.1} MB, {}x{}, {})",
        result.path.display(),
        result.duration_secs,
        result.frames,
        result.size_bytes as f64 / 1_000_000.0,
        result.width,
        result.height,
        result.encoder.label()
    );
    Ok(())
}

fn list_targets() {
    if let Ok(monitors) = Monitor::enumerate() {
        println!("Displays:");
        for (i, monitor) in monitors.iter().enumerate() {
            let w = monitor.width().unwrap_or(0);
            let h = monitor.height().unwrap_or(0);
            let hz = monitor.refresh_rate().unwrap_or(0);
            let name = monitor.name().unwrap_or_else(|_| "Monitor".into());
            println!("  {}. {} — {}x{} @ {} Hz", i + 1, name, w, h, hz);
        }
    }
    if let Ok(windows) = Window::enumerate() {
        println!("\nWindows:");
        for window in windows {
            if !window.is_valid() {
                continue;
            }
            let Ok(title) = window.title() else { continue };
            if title.trim().is_empty() {
                continue;
            }
            let process = window.process_name().unwrap_or_default();
            let w = window.width().unwrap_or(0);
            let h = window.height().unwrap_or(0);
            println!("  [{process}] {title} — {w}x{h}");
        }
    }
}

fn message_box(text: &str, title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(text);
    let title = wide(title);
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}
