use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions,
    ViewportCommand, pos2, vec2,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

use crate::capture::{RecordOptions, Session, Target};
use crate::ffmpeg;
use crate::settings::{self, EncoderKind, Settings, SourceKind};

const BG: Color32 = Color32::from_rgb(10, 10, 14);
const SIDEBAR: Color32 = Color32::from_rgb(14, 14, 19);
const CARD: Color32 = Color32::from_rgb(21, 21, 28);
const INPUT: Color32 = Color32::from_rgb(36, 36, 47);
const HOVER: Color32 = Color32::from_rgb(40, 40, 51);
const BORDER: Color32 = Color32::from_rgb(43, 43, 55);
const TEXT: Color32 = Color32::from_rgb(241, 241, 246);
const MUTED: Color32 = Color32::from_rgb(178, 178, 194);
const ACCENT: Color32 = Color32::from_rgb(255, 71, 87);
const ACCENT_HOVER: Color32 = Color32::from_rgb(255, 96, 110);
const GREEN: Color32 = Color32::from_rgb(61, 220, 151);

#[derive(Debug, Clone, Copy)]
enum AppEvent {
    Show,
    ToggleRecording,
    OpenFolder,
    Quit,
}

#[derive(Clone)]
struct MonitorRow {
    monitor: Monitor,
    label: String,
    width: u32,
    height: u32,
}

#[derive(Clone)]
struct WindowRow {
    window: Window,
    title: String,
    process: String,
    width: u32,
    height: u32,
}

enum Phase {
    Idle,
    Countdown {
        until: Instant,
        options: RecordOptions,
    },
    Arming {
        at: Instant,
        options: RecordOptions,
    },
    Recording,
}

struct Toast {
    title: String,
    detail: String,
    until: Instant,
    error: bool,
    path: Option<PathBuf>,
}

struct TrayHandle {
    icon: TrayIcon,
    toggle_item: MenuItem,
    recording: bool,
    last_tooltip: String,
}

struct CpuMeter {
    last: Option<(Instant, u64)>,
    percent: f32,
}

impl CpuMeter {
    fn new() -> Self {
        Self { last: None, percent: 0.0 }
    }

    fn sample(&mut self) -> f32 {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        let mut creation = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut exit = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return self.percent;
        }
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        let total = ticks(kernel) + ticks(user);
        let now = Instant::now();
        if let Some((last_at, last_total)) = self.last {
            let dt = now.duration_since(last_at).as_secs_f64();
            if dt > 0.05 {
                let dc = total.saturating_sub(last_total) as f64 / 10_000_000.0;
                let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
                self.percent = (dc / dt / cores * 100.0) as f32;
            }
        }
        self.last = Some((now, total));
        self.percent
    }
}

pub struct AliveApp {
    settings: Settings,
    monitors: Vec<MonitorRow>,
    windows: Vec<WindowRow>,
    selected_monitor: usize,
    selected_window: usize,
    phase: Phase,
    session: Option<Session>,
    hidden: bool,
    quitting: bool,
    error: Option<String>,
    toast: Option<Toast>,
    events_tx: Sender<AppEvent>,
    events_rx: Receiver<AppEvent>,
    tray: Option<TrayHandle>,
    #[allow(dead_code)]
    hotkey_manager: Option<GlobalHotKeyManager>,
    #[allow(dead_code)]
    hotkey_toggle: Option<HotKey>,
    #[allow(dead_code)]
    hotkey_show: Option<HotKey>,
    logo: Option<TextureHandle>,
    hwnd: Option<isize>,
    ffmpeg_path: Option<PathBuf>,
    recent: Vec<PathBuf>,
    last_stats_at: Instant,
    last_written: u64,
    last_captured: u64,
    fps_written: f32,
    fps_captured: f32,
    file_size: u64,
    cpu: CpuMeter,
    last_title_update: Instant,
    last_save: Instant,
    ignore_minimized_until: Option<Instant>,
    external_quit: Arc<AtomicBool>,
}

pub fn run() -> eframe::Result {
    let settings = Settings::load();
    let logo = load_logo();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Alive — Screen Recorder")
            .with_app_id("alive.recorder")
            .with_inner_size([1020.0, 1000.0])
            .with_min_inner_size([920.0, 700.0])
            .with_icon(logo.clone()),
        ..Default::default()
    };

    eframe::run_native(
        "Alive",
        options,
        Box::new(move |cc| Ok(Box::new(AliveApp::new(cc, settings)))),
    )
}

fn load_logo() -> Arc<egui::IconData> {
    match image::load_from_memory(include_bytes!("../assets/logo.png")) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            Arc::new(egui::IconData { rgba: rgba.into_raw(), width, height })
        }
        Err(_) => Arc::new(egui::IconData { rgba: vec![255; 4], width: 1, height: 1 }),
    }
}

fn tray_icon_bytes(recording: bool) -> Option<tray_icon::Icon> {
    let bytes: &[u8] = if recording {
        include_bytes!("../assets/logo-rec.png")
    } else {
        include_bytes!("../assets/logo.png")
    };
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let image = image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Lanczos3);
    tray_icon::Icon::from_rgba(image.into_raw(), 32, 32).ok()
}

impl AliveApp {
    fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        configure_style(&cc.egui_ctx);
        load_fonts(&cc.egui_ctx);

        let logo_handle = {
            let image = image::load_from_memory(include_bytes!("../assets/logo.png"))
                .expect("logo embutido");
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            cc.egui_ctx.load_texture(
                "alive-logo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [width as usize, height as usize],
                    &rgba.into_raw(),
                ),
                TextureOptions::LINEAR,
            )
        };

        let (events_tx, events_rx) = channel();
        let ctx = cc.egui_ctx.clone();

        let hotkey_manager = GlobalHotKeyManager::new().ok();
        let mut hotkey_toggle = None;
        let mut hotkey_show = None;
        if let Some(manager) = &hotkey_manager {
            let toggle = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyR);
            let show = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyA);
            if manager.register(toggle).is_ok() {
                hotkey_toggle = Some(toggle);
            }
            if manager.register(show).is_ok() {
                hotkey_show = Some(show);
            }
        }

        let toggle_id = hotkey_toggle.map(|h| h.id());
        let show_id = hotkey_show.map(|h| h.id());
        let tx_hotkey = events_tx.clone();
        let ctx_hotkey = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() != HotKeyState::Pressed {
                return;
            }
            let action = if Some(event.id()) == toggle_id {
                Some(AppEvent::ToggleRecording)
            } else if Some(event.id()) == show_id {
                Some(AppEvent::Show)
            } else {
                None
            };
            if let Some(action) = action {
                let _ = tx_hotkey.send(action);
                ctx_hotkey.request_repaint();
            }
        }));

        let mut app = Self {
            monitors: enumerate_monitors(),
            windows: enumerate_windows(),
            selected_monitor: 0,
            selected_window: 0,
            phase: Phase::Idle,
            session: None,
            hidden: false,
            quitting: false,
            error: None,
            toast: None,
            events_tx,
            events_rx,
            tray: None,
            hotkey_manager,
            hotkey_toggle,
            hotkey_show,
            logo: Some(logo_handle),
            hwnd: None,
            ffmpeg_path: ffmpeg::find_ffmpeg(),
            recent: Vec::new(),
            last_stats_at: Instant::now(),
            last_written: 0,
            last_captured: 0,
            fps_written: 0.0,
            fps_captured: 0.0,
            file_size: 0,
            cpu: CpuMeter::new(),
            last_title_update: Instant::now(),
            last_save: Instant::now(),
            ignore_minimized_until: None,
            external_quit: start_quit_listener(ctx.clone()),
            settings,
        };

        app.restore_selection();
        app.refresh_recent();
        app.setup_tray(&ctx);
        app
    }

    fn refresh_recent(&mut self) {
        let dir = PathBuf::from(&self.settings.output_dir);
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        if path.extension().and_then(|e| e.to_str()) != Some("mp4") {
                            return None;
                        }
                        let modified = entry.metadata().ok()?.modified().ok()?;
                        Some((modified, path))
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        self.recent = files.into_iter().take(5).map(|(_, p)| p).collect();
    }

    fn restore_selection(&mut self) {
        let wanted = self.settings.monitor_index.max(1);
        self.selected_monitor = self
            .monitors
            .iter()
            .position(|m| m.monitor.index().ok() == Some(wanted))
            .unwrap_or(0);

        if !self.settings.window_title.is_empty() {
            if let Some(index) = self
                .windows
                .iter()
                .position(|w| w.title.contains(&self.settings.window_title))
            {
                self.selected_window = index;
            }
        }
    }

    fn setup_tray(&mut self, ctx: &egui::Context) {
        let menu = Menu::new();
        let open_item = MenuItem::new("Open Alive", true, None);
        let toggle_item = MenuItem::new("Start recording", true, None);
        let folder_item = MenuItem::new("Open recordings folder", true, None);
        let quit_item = MenuItem::new("Quit", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();

        let _ = menu.append_items(&[
            &open_item,
            &toggle_item,
            &sep1,
            &folder_item,
            &sep2,
            &quit_item,
        ]);

        let icon = match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Alive — Screen Recorder")
            .with_icon(tray_icon_bytes(false).unwrap())
            .build()
        {
            Ok(icon) => icon,
            Err(error) => {
                self.error = Some(format!("Could not create the tray icon: {error}"));
                return;
            }
        };

        let open_id = open_item.id().clone();
        let toggle_id = toggle_item.id().clone();
        let folder_id = folder_item.id().clone();
        let quit_id = quit_item.id().clone();
        let tx_menu = self.events_tx.clone();
        let ctx_menu = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let action = if event.id == open_id {
                Some(AppEvent::Show)
            } else if event.id == toggle_id {
                Some(AppEvent::ToggleRecording)
            } else if event.id == folder_id {
                Some(AppEvent::OpenFolder)
            } else if event.id == quit_id {
                Some(AppEvent::Quit)
            } else {
                None
            };
            if let Some(action) = action {
                let _ = tx_menu.send(action);
                ctx_menu.request_repaint();
            }
        })));

        let tx_click = self.events_tx.clone();
        let ctx_click = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx_click.send(AppEvent::Show);
                ctx_click.request_repaint();
            }
        }));

        self.tray = Some(TrayHandle {
            icon,
            toggle_item,
            recording: false,
            last_tooltip: "Alive — Screen Recorder".into(),
        });
    }

    fn monitor(&self) -> Option<&MonitorRow> {
        self.monitors.get(self.selected_monitor)
    }

    fn window_row(&self) -> Option<&WindowRow> {
        self.windows.get(self.selected_window)
    }

    fn source_size(&self) -> (u32, u32) {
        if self.settings.source_kind == SourceKind::Monitor {
            self.monitor().map(|m| (m.width, m.height)).unwrap_or((1920, 1080))
        } else {
            self.window_row().map(|w| (w.width, w.height)).unwrap_or((1920, 1080))
        }
    }

    fn output_size(&self) -> (u32, u32) {
        let (w, h) = self.source_size();
        settings::output_size(w, h, self.settings.resolution)
    }

    fn enumerate_targets(&mut self, ctx: &egui::Context) {
        self.monitors = enumerate_monitors();
        let previous = self.window_row().map(|w| w.window.as_raw_hwnd());
        self.windows = enumerate_windows();
        if let Some(hwnd) = previous {
            if let Some(pos) = self.windows.iter().position(|w| w.window.as_raw_hwnd() == hwnd) {
                self.selected_window = pos;
            }
        }
        let wanted = self.settings.monitor_index.max(1);
        self.selected_monitor = self
            .monitors
            .iter()
            .position(|m| m.monitor.index().ok() == Some(wanted))
            .unwrap_or(0);
        self.selected_window = self.selected_window.min(self.windows.len().saturating_sub(1));
        self.toast("Sources refreshed", "Display and window list reloaded.", false, None);
        ctx.request_repaint();
    }

    fn build_options(&self) -> Result<RecordOptions, String> {
        let (target, width, height, _) = match self.settings.source_kind {
            SourceKind::Monitor => {
                let row = self
                    .monitor()
                    .ok_or_else(|| "No display available to record.".to_string())?;
                (Target::Monitor(row.monitor), row.width, row.height, row.label.clone())
            }
            SourceKind::Window => {
                let row = self.window_row().ok_or_else(|| {
                    "No window selected. Open the target app and click refresh.".to_string()
                })?;
                if !row.window.is_valid() {
                    return Err("The selected window was closed. Choose another one.".into());
                }
                (Target::Window(row.window), row.width, row.height, row.title.clone())
            }
        };

        Ok(RecordOptions {
            target,
            width,
            height,
            fps: self.settings.fps,
            bitrate_mbps: self.settings.bitrate_mbps,
            resolution: self.settings.resolution,
            codec: self.settings.codec,
            encoder: self.settings.encoder,
            capture_cursor: self.settings.capture_cursor,
            system_audio: self.settings.system_audio,
            output: self.settings.output_path(),
        })
    }

    fn request_start(&mut self, ctx: &egui::Context) {
        if !matches!(self.phase, Phase::Idle) {
            return;
        }
        if self.ffmpeg_path.is_none() {
            self.ffmpeg_path = ffmpeg::find_ffmpeg();
        }
        if self.ffmpeg_path.is_none() {
            self.error = Some(
                "FFmpeg was not found. Install it with \"winget install Gyan.FFmpeg\" and reopen Alive."
                    .into(),
            );
            self.toast("FFmpeg missing", "The encoding component was not found.", true, None);
            return;
        }

        let options = match self.build_options() {
            Ok(options) => options,
            Err(error) => {
                self.error = Some(error.clone());
                self.toast("Could not start recording", &error, true, None);
                return;
            }
        };

        if let Some(row) = self.window_row()
            && self.settings.source_kind == SourceKind::Window
        {
            self.settings.window_title = row.title.clone();
        }
        if let Some(row) = self.monitor() {
            self.settings.monitor_index = row.monitor.index().unwrap_or(1);
        }
        self.settings.save();

        if self.hidden || self.settings.countdown == 0 {
            self.arm_start(ctx, options);
        } else {
            let until = Instant::now() + Duration::from_secs(self.settings.countdown as u64);
            self.phase = Phase::Countdown { until, options };
            self.error = None;
            self.toast = None;
            ctx.request_repaint();
        }
    }

    fn arm_start(&mut self, ctx: &egui::Context, options: RecordOptions) {
        if self.settings.hide_on_record && !self.hidden {
            self.hide_to_tray(ctx);
            self.phase = Phase::Arming { at: Instant::now() + Duration::from_millis(200), options };
            ctx.request_repaint_after(Duration::from_millis(240));
        } else {
            self.start_now(ctx, options);
        }
    }

    fn start_now(&mut self, ctx: &egui::Context, options: RecordOptions) {
        self.phase = Phase::Recording;
        match Session::start(options) {
            Ok(session) => {
                let audio_warning = session.audio_warning().map(str::to_string);
                self.session = Some(session);
                self.error = None;
                self.last_stats_at = Instant::now();
                self.last_written = 0;
                self.last_captured = 0;
                self.fps_written = 0.0;
                self.fps_captured = 0.0;
                self.file_size = 0;
                self.cpu = CpuMeter::new();
                self.set_tray_recording(true);
                if let Some(warning) = audio_warning {
                    self.toast(
                        "Recording without audio",
                        &format!("System audio could not be captured: {warning}"),
                        true,
                        None,
                    );
                } else {
                    self.toast(
                        "Recording",
                        "The window moved to the tray. Ctrl+Shift+R stops the recording.",
                        false,
                        None,
                    );
                }
            }
            Err(error) => {
                self.phase = Phase::Idle;
                self.session = None;
                self.error = Some(error.clone());
                self.toast("Failed to start", &error, true, None);
                self.show_window(ctx);
            }
        }
        ctx.request_repaint();
    }

    fn cancel_pending(&mut self, ctx: &egui::Context) {
        match self.phase {
            Phase::Countdown { .. } | Phase::Arming { .. } => {
                self.phase = Phase::Idle;
                self.toast("Cancelled", "Recording was not started.", false, None);
                self.show_window(ctx);
                ctx.request_repaint();
            }
            _ => {}
        }
    }

    fn finish_recording(&mut self, ctx: &egui::Context, automatic: bool) {
        let Some(mut session) = self.session.take() else {
            self.phase = Phase::Idle;
            return;
        };
        let result = session.stop();
        self.phase = Phase::Idle;
        self.set_tray_recording(false);
        self.session = None;
        self.show_window(ctx);

        match result {
            Ok(result) => {
                let detail = format!(
                    "{} · {:.1}s · {:.1} MB · {}x{} · {}",
                    result.path.file_name().and_then(|n| n.to_str()).unwrap_or("recording.mp4"),
                    result.duration_secs,
                    result.size_bytes as f64 / 1_000_000.0,
                    result.width,
                    result.height,
                    result.encoder.label()
                );
                self.refresh_recent();
                self.toast("Recording saved", &detail, false, Some(result.path.clone()));
                if automatic {
                    self.toast(
                        "Recording ended",
                        "The captured window was closed. The file was saved.",
                        false,
                        Some(result.path),
                    );
                }
            }
            Err(error) => {
                self.error = Some(error.clone());
                self.toast("Error while finishing", &error, true, None);
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Title("Alive — Screen Recorder".into()));
        ctx.request_repaint();
    }

    fn toggle_recording(&mut self, ctx: &egui::Context) {
        match self.phase {
            Phase::Idle => self.request_start(ctx),
            Phase::Countdown { .. } | Phase::Arming { .. } => self.cancel_pending(ctx),
            Phase::Recording { .. } => self.finish_recording(ctx, false),
        }
    }

    fn set_tray_recording(&mut self, recording: bool) {
        if let Some(tray) = &mut self.tray {
            tray.recording = recording;
            tray.toggle_item.set_text(if recording { "Stop recording" } else { "Start recording" });
            if let Some(icon) = tray_icon_bytes(recording) {
                let _ = tray.icon.set_icon(Some(icon));
            }
            let tooltip = if recording { "Alive — recording..." } else { "Alive — Screen Recorder" };
            let _ = tray.icon.set_tooltip(Some(tooltip));
            tray.last_tooltip = tooltip.into();
        }
    }

    fn update_tray_tooltip(&mut self, text: String) {
        if let Some(tray) = &mut self.tray
            && tray.last_tooltip != text
        {
            let _ = tray.icon.set_tooltip(Some(&text));
            tray.last_tooltip = text;
        }
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        if let Some(hwnd) = self.hwnd {
            unsafe {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd as _, 0);
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.request_repaint();
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        self.ignore_minimized_until = Some(Instant::now() + Duration::from_millis(1200));
        if let Some(hwnd) = self.hwnd {
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SW_RESTORE, SetForegroundWindow, ShowWindow,
                };
                let _ = ShowWindow(hwnd as _, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd as _);
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn toast(&mut self, title: &str, detail: &str, error: bool, path: Option<PathBuf>) {
        self.toast = Some(Toast {
            title: title.into(),
            detail: detail.into(),
            until: Instant::now() + Duration::from_secs(if error { 10 } else { 7 }),
            error,
            path,
        });
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                AppEvent::Show => self.show_window(ctx),
                AppEvent::ToggleRecording => self.toggle_recording(ctx),
                AppEvent::OpenFolder => {
                    let dir = PathBuf::from(&self.settings.output_dir);
                    let _ = std::fs::create_dir_all(&dir);
                    open_path(&dir);
                }
                AppEvent::Quit => {
                    self.quitting = true;
                    if self.session.is_some() {
                        self.finish_recording(ctx, false);
                    }
                    self.phase = Phase::Idle;
                    self.settings.save();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();

        if let Phase::Countdown { until, .. } = &self.phase
            && now >= *until
        {
            let Phase::Countdown { options, .. } =
                std::mem::replace(&mut self.phase, Phase::Idle)
            else {
                unreachable!()
            };
            self.arm_start(ctx, options);
        }

        if let Phase::Arming { at, .. } = &self.phase
            && now >= *at
        {
            let Phase::Arming { options, .. } = std::mem::replace(&mut self.phase, Phase::Idle)
            else {
                unreachable!()
            };
            self.start_now(ctx, options);
        }

        if let Phase::Recording { .. } = self.phase {
            self.cpu.sample();
            let elapsed = self.last_stats_at.elapsed();
            if elapsed >= Duration::from_millis(250)
                && let Some(session) = &self.session
            {
                session.refresh_stats();
                let written = session.stats().frames_written.load(std::sync::atomic::Ordering::Relaxed);
                let captured = session.stats().frames_captured.load(std::sync::atomic::Ordering::Relaxed);
                let dt = elapsed.as_secs_f32().max(0.001);
                self.fps_written = (written.saturating_sub(self.last_written)) as f32 / dt;
                self.fps_captured = (captured.saturating_sub(self.last_captured)) as f32 / dt;
                self.last_written = written;
                self.last_captured = captured;
                self.file_size = std::fs::metadata(session.output()).map(|m| m.len()).unwrap_or(0);
                self.last_stats_at = now;
            }

            let finished = self
                .session
                .as_mut()
                .is_some_and(|session| session.source_closed() || session.is_finished());
            if finished {
                self.finish_recording(ctx, true);
                return;
            }

            if self.last_title_update.elapsed() >= Duration::from_secs(1)
                && let Some(session) = &self.session
            {
                let secs = session.elapsed().as_secs();
                let stamp = format_duration(secs as f64);
                let title = format!("Alive — Recording {stamp}");
                ctx.send_viewport_cmd(ViewportCommand::Title(title));
                self.update_tray_tooltip(format!("Alive — recording {stamp}"));
                self.last_title_update = now;
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        if self.toast.as_ref().is_some_and(|t| now >= t.until) {
            self.toast = None;
        }

        if now.duration_since(self.last_save) >= Duration::from_secs(2) && !self.hidden {
            self.settings.save();
            self.last_save = now;
        }

        if self.phase_is_countdown() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        let ignore_minimized = self
            .ignore_minimized_until
            .is_some_and(|until| now < until);
        if minimized && !ignore_minimized && self.settings.minimize_to_tray && !self.hidden {
            self.hide_to_tray(ctx);
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.settings.minimize_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
            } else if self.session.is_some() || self.phase_is_pending() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.error = Some("Stop the recording before closing Alive.".into());
                self.show_window(ctx);
            }
        }
    }

    fn phase_is_countdown(&self) -> bool {
        matches!(self.phase, Phase::Countdown { .. })
    }

    fn phase_is_pending(&self) -> bool {
        matches!(self.phase, Phase::Countdown { .. } | Phase::Arming { .. })
    }

    // ------------------------------------------------------------------
    // UI
    // ------------------------------------------------------------------

    fn draw(&mut self, ui: &mut egui::Ui) {
        let screen = ui.ctx().content_rect();
        ui.set_min_size(screen.size());
        ui.painter().rect_filled(screen, 0.0, BG);
        let height = screen.height().max(1.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                vec2(240.0, height),
                Layout::top_down(Align::Min),
                |ui| {
                    let rect = ui.max_rect();
                    ui.painter().rect_filled(rect, 0.0, SIDEBAR);
                    Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(20, 22)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.set_width(200.0);
                        ui.set_min_height((height - 44.0).max(0.0));
                        self.draw_sidebar(ui);
                    });
                    let edge = egui::Rect::from_min_max(
                        egui::pos2(rect.right() - 1.0, rect.top()),
                        rect.right_bottom(),
                    );
                    ui.painter().rect_filled(edge, 0.0, Color32::from_rgb(24, 24, 31));
                },
            );

            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), height),
                Layout::top_down(Align::Min),
                |ui| {
                    Frame::new().fill(BG).inner_margin(Margin::symmetric(30, 24)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.set_width(ui.available_width());
                        let reserve = if matches!(self.phase, Phase::Idle) { 92.0 } else { 0.0 };
                        let scroll_h = (height - 48.0 - reserve).max(200.0);
                        egui::ScrollArea::vertical()
                            .max_height(scroll_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                self.draw_main(ui);
                            });
                        if matches!(self.phase, Phase::Idle) {
                            let remaining = ui.available_height();
                            if remaining > 76.0 {
                                ui.add_space(remaining - 76.0);
                            }
                            self.draw_record_bar(ui);
                        }
                    });
                },
            );
        });

        self.draw_toast(ui.ctx());
    }

    fn draw_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(13u8)
                    .inner_margin(3)
                    .show(ui, |ui| {
                        ui.add(egui::Image::new((logo.id(), vec2(40.0, 40.0))).corner_radius(10));
                    });
            }
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(2.0);
                ui.label(RichText::new("Alive").size(22.0).color(TEXT).strong());
                ui.label(RichText::new("SCREEN RECORDER").size(9.5).color(MUTED).extra_letter_spacing(1.4));
            });
        });

        ui.add_space(28.0);

        section_label(ui, "STATUS");
        ui.add_space(8.0);
        Frame::new().fill(CARD).corner_radius(12u8).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (label, color) = match self.phase {
                    Phase::Idle => ("Ready to record", GREEN),
                    Phase::Countdown { .. } => ("Countdown", ACCENT),
                    Phase::Arming { .. } => ("Starting...", ACCENT),
                    Phase::Recording { .. } => ("Recording", ACCENT),
                };
                let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, color);
                ui.label(RichText::new(label).size(12.5).color(TEXT));
            });
            ui.add_space(6.0);
            let (w, h) = self.output_size();
            let source = match self.settings.source_kind {
                SourceKind::Monitor => self
                    .monitor()
                    .map(|m| {
                        format!(
                            "Display {} · {} Hz",
                            m.monitor.index().unwrap_or(1),
                            m.monitor.refresh_rate().unwrap_or(0)
                        )
                    })
                    .unwrap_or_default(),
                SourceKind::Window => self
                    .window_row()
                    .map(|w| ellipsize(&w.title, 27))
                    .unwrap_or_default(),
            };
            ui.add(
                egui::Label::new(RichText::new(source).size(11.0).color(MUTED)).truncate(),
            );
            ui.label(
                RichText::new(format!("Output {w}×{h} · {} fps", self.settings.fps))
                    .size(11.0)
                    .color(MUTED),
            );
        });

        ui.add_space(22.0);
        section_label(ui, "GLOBAL HOTKEYS");
        ui.add_space(8.0);
        hotkey_row(ui, "Start / stop", "Ctrl", "Shift", "R");
        ui.add_space(7.0);
        hotkey_row(ui, "Show / hide", "Ctrl", "Shift", "A");

        ui.add_space(22.0);
        section_label(ui, "OUTPUT");
        ui.add_space(8.0);
        let dir = self.settings.output_dir.clone();
        ui.label(RichText::new(ellipsize(&dir, 30)).size(11.0).color(MUTED));
        ui.add_space(8.0);
        if small_button(ui, "Open folder").clicked() {
            let path = PathBuf::from(&self.settings.output_dir);
            let _ = std::fs::create_dir_all(&path);
            open_path(&path);
        }

        ui.add_space(24.0);
        section_label(ui, "RECENT");
        ui.add_space(6.0);
        if self.recent.is_empty() {
            ui.label(RichText::new("No recordings yet").size(11.0).color(MUTED));
        } else {
            for path in self.recent.clone() {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("recording.mp4");
                let label = name.strip_prefix("Alive_").unwrap_or(name);
                let response = ui.add(
                    egui::Label::new(
                        RichText::new(ellipsize(label, 29)).size(11.0).color(MUTED),
                    )
                    .sense(Sense::click()),
                );
                if response.clicked() {
                    open_path(&path);
                }
                ui.add_space(3.0);
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(
                RichText::new(format!("v{} · built for Windows", env!("CARGO_PKG_VERSION")))
                    .size(10.5)
                    .color(MUTED),
            );
            ui.add_space(6.0);
            match &self.ffmpeg_path {
                Some(_) => {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, GREEN);
                        ui.label(RichText::new("FFmpeg ready").size(11.0).color(MUTED));
                    });
                }
                None => {
                    ui.label(RichText::new("FFmpeg not found").size(11.0).color(ACCENT));
                    if small_button(ui, "How to install").clicked() {
                        open_url("https://www.gyan.dev/ffmpeg/builds/");
                    }
                }
            }
            ui.add_space(12.0);
            ui.label(
                RichText::new("Tip: Ctrl+Shift+R starts recording without opening the window.")
                    .size(10.5)
                    .color(MUTED),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Ctrl+Shift+A brings the window back.")
                    .size(10.5)
                    .color(MUTED),
            );
        });
    }

    fn draw_main(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(match self.phase {
                        Phase::Idle => "New recording",
                        Phase::Countdown { .. } => "Ready?",
                        Phase::Arming { .. } => "Starting capture",
                        Phase::Recording { .. } => "Recording agora",
                    })
                    .size(27.0)
                    .color(TEXT)
                    .strong(),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(match self.phase {
                        Phase::Idle => "Capture the full screen or just the app that matters.",
                        Phase::Countdown { .. } => "Recording starts in a moment.",
                        Phase::Arming { .. } => "Preparing the video encoder.",
                        Phase::Recording { .. } => "You can keep working normally.",
                    })
                    .size(12.5)
                    .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if matches!(self.phase, Phase::Idle) {
                    if small_button(ui, "Refresh sources").clicked() {
                        self.enumerate_targets(ui.ctx());
                    }
                }
            });
        });

        ui.add_space(10.0);

        if let Some(error) = self.error.clone() {
            let mut dismiss = false;
            Frame::new()
                .fill(Color32::from_rgb(46, 18, 24))
                .stroke(Stroke::new(1.0, Color32::from_rgb(120, 40, 52)))
                .corner_radius(12u8)
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(error).size(12.0).color(Color32::from_rgb(255, 175, 185)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("close").clicked() {
                                dismiss = true;
                            }
                        });
                    });
                });
            if dismiss {
                self.error = None;
            }
            ui.add_space(14.0);
        }

        match self.phase {
            Phase::Idle => self.draw_idle(ui),
            Phase::Countdown { .. } => self.draw_countdown(ui),
            Phase::Arming { .. } => self.draw_starting(ui),
            Phase::Recording { .. } => self.draw_recording(ui),
        }
    }

    fn draw_idle(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(14u8).inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_title(ui, "Source", "What will be recorded");
            ui.add_space(12.0);
            segmented_source(ui, &mut self.settings.source_kind, &mut changed);
            ui.add_space(14.0);

            if self.settings.source_kind == SourceKind::Monitor {
                field_label(ui, "DISPLAY");
                ui.add_space(4.0);
                let selected = self
                    .monitor()
                    .map(|m| m.label.clone())
                    .unwrap_or_else(|| "No display found".into());
                egui::ComboBox::from_id_salt("monitor-select")
                    .width(ui.available_width())
                    .selected_text(RichText::new(selected).size(13.0))
                    .show_ui(ui, |ui| {
                        for (index, row) in self.monitors.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    index == self.selected_monitor,
                                    RichText::new(&row.label).size(13.0),
                                )
                                .clicked()
                            {
                                self.selected_monitor = index;
                                changed = true;
                            }
                        }
                    });
            } else {
                ui.horizontal(|ui| {
                    field_label(ui, "APP WINDOW");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Refresh").size(11.0))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0, BORDER))
                                    .corner_radius(7u8),
                            )
                            .clicked()
                        {
                            self.enumerate_targets(ui.ctx());
                        }
                    });
                });
                ui.add_space(4.0);
                let selected = self
                    .window_row()
                    .map(|w| format!("{} — {}", w.process, w.title))
                    .unwrap_or_else(|| "No window found".into());
                let selected_hover = selected.clone();
                let response = egui::ComboBox::from_id_salt("window-select")
                    .width(ui.available_width())
                    .selected_text(RichText::new(ellipsize(&selected, 62)).size(13.0))
                    .show_ui(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            for (index, row) in self.windows.iter().enumerate() {
                                let label = format!("{}  ·  {}", row.process, row.title);
                                if ui
                                    .selectable_label(
                                        index == self.selected_window,
                                        RichText::new(ellipsize(&label, 70)).size(12.5),
                                    )
                                    .on_hover_text(&row.title)
                                    .clicked()
                                {
                                    self.selected_window = index;
                                    changed = true;
                                }
                            }
                        });
                    });
                response.response.on_hover_text(selected_hover);
            }

            ui.add_space(10.0);
            let (sw, sh) = self.source_size();
            let (ow, oh) = self.output_size();
            ui.label(
                RichText::new(format!(
                    "Source {}×{}  →  output {}×{}",
                    sw, sh, ow, oh
                ))
                .size(11.0)
                .color(MUTED),
            );
        });

        ui.add_space(10.0);

        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(14u8).inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_title(ui, "Quality", "Fine control over image and performance");
            ui.add_space(12.0);
            ui.columns(2, |columns| {
                field_label(&mut columns[0], "RESOLUTION");
                columns[0].add_space(4.0);
                egui::ComboBox::from_id_salt("resolution")
                    .width(columns[0].available_width())
                    .selected_text(RichText::new(self.settings.resolution.label()).size(13.0))
                    .show_ui(&mut columns[0], |ui| {
                        for option in settings::ResolutionOpt::ALL {
                            if ui
                                .selectable_label(
                                    option == self.settings.resolution,
                                    RichText::new(option.label()).size(13.0),
                                )
                                .clicked()
                            {
                                self.settings.resolution = option;
                                changed = true;
                            }
                        }
                    });

                field_label(&mut columns[1], "FPS");
                columns[1].add_space(4.0);
                egui::ComboBox::from_id_salt("fps")
                    .width(columns[1].available_width())
                    .selected_text(RichText::new(format!("{} fps", self.settings.fps)).size(13.0))
                    .show_ui(&mut columns[1], |ui| {
                        for fps in [30u32, 60, 120, 144] {
                            if ui
                                .selectable_label(
                                    fps == self.settings.fps,
                                    RichText::new(format!("{fps} fps")).size(13.0),
                                )
                                .clicked()
                            {
                                self.settings.fps = fps;
                                changed = true;
                            }
                        }
                    });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                field_label(ui, "BITRATE");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} Mbps", self.settings.bitrate_mbps))
                            .size(12.0)
                            .color(TEXT),
                    );
                });
            });
            ui.spacing_mut().slider_width = ui.available_width();
            if ui
                .add(
                    egui::Slider::new(&mut self.settings.bitrate_mbps, 5..=200)
                        .show_value(false)
                        .trailing_fill(true),
                )
                .changed()
            {
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("5 Mbps").size(10.0).color(MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("200 Mbps").size(10.0).color(MUTED));
                });
            });
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                field_label(&mut columns[0], "CODEC");
                columns[0].add_space(4.0);
                egui::ComboBox::from_id_salt("codec")
                    .width(columns[0].available_width())
                    .selected_text(RichText::new(self.settings.codec.label()).size(13.0))
                    .show_ui(&mut columns[0], |ui| {
                        for codec in [settings::Codec::H264, settings::Codec::Hevc] {
                            if ui
                                .selectable_label(
                                    codec == self.settings.codec,
                                    RichText::new(codec.label()).size(13.0),
                                )
                                .clicked()
                            {
                                self.settings.codec = codec;
                                changed = true;
                            }
                        }
                    });

                field_label(&mut columns[1], "ENCODER");
                columns[1].add_space(4.0);
                egui::ComboBox::from_id_salt("encoder")
                    .width(columns[1].available_width())
                    .selected_text(RichText::new(self.settings.encoder.label()).size(13.0))
                    .show_ui(&mut columns[1], |ui| {
                        for kind in EncoderKind::ALL {
                            if ui
                                .selectable_label(
                                    kind == self.settings.encoder,
                                    RichText::new(kind.label()).size(13.0),
                                )
                                .clicked()
                            {
                                self.settings.encoder = kind;
                                changed = true;
                            }
                        }
                    });
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "Auto uses NVENC (GPU) and falls back to x264/x265 when needed. Recording always uses a constant frame rate.",
                )
                .size(11.0)
                .color(MUTED),
            );
        });

        ui.add_space(12.0);

        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(14u8).inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            card_title(ui, "Options", "Small details that matter");
            ui.add_space(4.0);
            let mut cursor = self.settings.capture_cursor;
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut cursor, RichText::new("Cursor").size(12.0))
                    .changed()
                {
                    self.settings.capture_cursor = cursor;
                    changed = true;
                }
                ui.add_space(12.0);
                ui.checkbox(
                    &mut self.settings.system_audio,
                    RichText::new("System audio").size(12.0),
                );
                ui.add_space(14.0);
                ui.checkbox(
                    &mut self.settings.minimize_to_tray,
                    RichText::new("Tray").size(12.0),
                );
                ui.add_space(14.0);
                ui.checkbox(
                    &mut self.settings.hide_on_record,
                    RichText::new("Hide on record").size(12.0),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for seconds in [5u32, 3, 0] {
                        let selected = self.settings.countdown == seconds;
                        let text = if seconds == 0 { "Off".to_string() } else { format!("{seconds}s") };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(text).size(11.0).color(if selected { TEXT } else { MUTED }))
                                    .fill(if selected { INPUT } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::new(1.0, if selected { BORDER } else { Color32::TRANSPARENT }))
                                    .corner_radius(7u8),
                            )
                            .clicked()
                        {
                            self.settings.countdown = seconds;
                            changed = true;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Countdown").size(11.0).color(MUTED));
                });
            });
        });

        if changed {
            self.settings.save();
        }
    }

    fn draw_record_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        let can_record = self.ffmpeg_path.is_some();
        if record_button(ui, "Start recording", "Ctrl  Shift  R", can_record).clicked() && can_record {
            self.request_start(ui.ctx());
        }
        ui.add_space(8.0);
    }

    fn draw_countdown(&mut self, ui: &mut egui::Ui) {
        let remaining = if let Phase::Countdown { until, .. } = &self.phase {
            until.saturating_duration_since(Instant::now()).as_secs_f32().ceil().max(1.0)
        } else {
            0.0
        };
        let (sw, sh) = self.source_size();
        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(16u8).inner_margin(30).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(28.0);
                ui.label(RichText::new(format!("{remaining:.0}")).size(96.0).color(ACCENT).strong());
                ui.add_space(6.0);
                ui.label(RichText::new("Recording starts in a moment").size(15.0).color(TEXT));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{}×{} · {} fps · {} Mbps · {}",
                        sw,
                        sh,
                        self.settings.fps,
                        self.settings.bitrate_mbps,
                        self.settings.codec.label()
                    ))
                    .size(11.5)
                    .color(MUTED),
                );
                ui.add_space(28.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("Cancelar").size(12.0))
                            .fill(INPUT)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(9u8)
                            .min_size(vec2(120.0, 34.0)),
                    )
                    .clicked()
                {
                    self.cancel_pending(ui.ctx());
                }
                ui.add_space(28.0);
            });
        });
    }

    fn draw_starting(&mut self, ui: &mut egui::Ui) {
        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(16u8).inner_margin(30).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(50.0);
                ui.spinner();
                ui.add_space(16.0);
                ui.label(RichText::new("Starting the encoder…").size(15.0).color(TEXT));
                ui.add_space(6.0);
                ui.label(RichText::new("This takes less than a second.").size(11.5).color(MUTED));
                ui.add_space(50.0);
            });
        });
    }

    fn draw_recording(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let pulse = 0.5 + 0.5 * (now * 3.2).sin() as f32;

        let (elapsed, stats_dropped, output, encoder) = if let Some(session) = &self.session {
            (
                session.elapsed().as_secs_f64(),
                session.stats().dropped.load(std::sync::atomic::Ordering::Relaxed),
                session.output().clone(),
                session.encoder_label(),
            )
        } else {
            (0.0, 0, PathBuf::new(), "")
        };

        Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(16u8).inner_margin(24).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                let radius = 5.0 + 3.0 * pulse;
                ui.painter().circle_filled(rect.center(), radius + 5.0, ACCENT.gamma_multiply(0.18));
                ui.painter().circle_filled(rect.center(), radius, ACCENT);
                ui.add_space(4.0);
                ui.label(RichText::new("RECORDING").size(11.0).color(ACCENT).extra_letter_spacing(1.6));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(encoder).size(10.5).color(MUTED));
                });
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(format_duration(elapsed))
                    .size(52.0)
                    .color(TEXT)
                    .family(FontFamily::Monospace)
                    .strong(),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(ellipsize(&output.display().to_string(), 70))
                    .size(10.5)
                    .color(MUTED),
            );

            ui.add_space(18.0);
            ui.columns(4, |columns| {
                stat_block(&mut columns[0], "FPS WRITTEN", &format!("{:.0}", self.fps_written));
                stat_block(&mut columns[1], "CAPTURE FPS", &format!("{:.0}", self.fps_captured));
                stat_block(
                    &mut columns[2],
                    "SIZE",
                    &format!("{:.1} MB", self.file_size as f64 / 1_000_000.0),
                );
                stat_block(&mut columns[3], "CPU", &format!("{:.0}%", self.cpu.percent));
            });

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let (w, h) = self.output_size();
                ui.label(
                    RichText::new(format!(
                        "{w}×{h} · {} Mbps · {} dropped frames",
                        self.settings.bitrate_mbps, stats_dropped
                    ))
                    .size(10.5)
                    .color(MUTED),
                );
            });

            ui.add_space(18.0);
            if stop_button(ui, "Stop recording", "Ctrl  Shift  R").clicked() {
                self.finish_recording(ui.ctx(), false);
            }
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("The window can stay in the tray — capture keeps running.")
                        .size(10.5)
                        .color(MUTED),
                );
            });
        });
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else {
            return;
        };
        let mut close = false;
        let mut open = false;
        egui::Area::new(Id::unique("alive-toast"))
            .anchor(Align2::RIGHT_BOTTOM, [-22.0, -22.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgb(26, 26, 34))
                    .stroke(Stroke::new(
                        1.0,
                        if toast.error { Color32::from_rgb(110, 42, 52) } else { BORDER },
                    ))
                    .corner_radius(12u8)
                    .inner_margin(16)
                    .show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            ui.painter().circle_filled(
                                rect.center(),
                                5.0,
                                if toast.error { ACCENT } else { GREEN },
                            );
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&toast.title).size(12.5).color(TEXT).strong());
                                ui.add_space(2.0);
                                ui.label(RichText::new(&toast.detail).size(10.5).color(MUTED));
                            });
                        });
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if toast.path.is_some() {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Open file").size(10.5))
                                            .fill(INPUT)
                                            .corner_radius(7u8),
                                    )
                                    .clicked()
                                {
                                    open = true;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Show in folder").size(10.5))
                                            .fill(Color32::TRANSPARENT)
                                            .corner_radius(7u8),
                                    )
                                    .clicked()
                                {
                                    if let Some(path) = &toast.path {
                                        reveal_path(path);
                                    }
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Close").size(10.5))
                                            .fill(Color32::TRANSPARENT)
                                            .corner_radius(7u8),
                                    )
                                    .clicked()
                                {
                                    close = true;
                                }
                            });
                        });
                    });
            });
        if open && let Some(path) = self.toast.as_ref().and_then(|t| t.path.clone()) {
            open_path(&path);
            close = true;
        }
        if close {
            self.toast = None;
        }
    }
}

impl eframe::App for AliveApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.external_quit.swap(false, Ordering::SeqCst) {
            self.quitting = true;
            if self.session.is_some() {
                self.finish_recording(ctx, false);
            }
            self.phase = Phase::Idle;
            self.settings.save();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.handle_events(ctx);
        self.tick(ctx);
        if self.toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.hwnd.is_none()
            && let Some(window) = frame.winit_window()
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                self.hwnd = Some(win32.hwnd.get() as isize);
            }
        }
        self.draw(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

impl Drop for AliveApp {
    fn drop(&mut self) {
        self.settings.save();
        if let Some(mut session) = self.session.take() {
            let _ = session.stop();
        }
    }
}

fn start_quit_listener(ctx: egui::Context) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let thread_flag = flag.clone();
    std::thread::spawn(move || {
        use windows_sys::Win32::System::Threading::{
            CreateEventW, INFINITE, ResetEvent, WaitForSingleObject,
        };
        let name: Vec<u16> = "Local\\AliveQuitEvent\0".encode_utf16().collect();
        unsafe {
            let handle = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
            if handle.is_null() {
                return;
            }
            loop {
                WaitForSingleObject(handle, INFINITE);
                let _ = ResetEvent(handle);
                thread_flag.store(true, Ordering::SeqCst);
                ctx.request_repaint();
            }
        }
    });
    flag
}

fn configure_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = CARD;
    style.visuals.window_stroke = Stroke::new(1.0, BORDER);
    style.visuals.extreme_bg_color = INPUT;
    style.visuals.faint_bg_color = CARD;
    style.visuals.selection.bg_fill = Color32::from_rgb(232, 64, 79);
    style.visuals.selection.stroke = Stroke::new(1.0, TEXT);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    style.visuals.widgets.inactive.bg_fill = INPUT;
    style.visuals.widgets.inactive.weak_bg_fill = INPUT;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    style.visuals.widgets.hovered.bg_fill = HOVER;
    style.visuals.widgets.hovered.weak_bg_fill = HOVER;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 70, 86));
    style.visuals.widgets.active.bg_fill = HOVER;
    style.visuals.widgets.active.weak_bg_fill = HOVER;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    style.visuals.widgets.open.bg_fill = INPUT;
    style.visuals.widgets.open.weak_bg_fill = INPUT;
    style.visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    style.spacing.item_spacing = vec2(10.0, 9.0);
    style.spacing.button_padding = vec2(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.slider_width = 240.0;
    style.spacing.menu_margin = Margin::same(8);
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(12.5, FontFamily::Proportional),
    );
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/segoeui.ttf") {
        fonts
            .font_data
            .insert("segui".into(), FontData::from_owned(bytes).into());
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segui".into());
        }
    }
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/consola.ttf") {
        fonts
            .font_data
            .insert("consola".into(), FontData::from_owned(bytes).into());
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "consola".into());
        }
    }
    ctx.set_fonts(fonts);
}

fn enumerate_monitors() -> Vec<MonitorRow> {
    let primary = Monitor::primary().ok();
    Monitor::enumerate()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| {
            let width = monitor.width().unwrap_or(0);
            let height = monitor.height().unwrap_or(0);
            let hz = monitor.refresh_rate().unwrap_or(0);
            let name = monitor.name().unwrap_or_default();
            let is_primary = primary.is_some_and(|p| p.as_raw_hmonitor() == monitor.as_raw_hmonitor());
            let _ = is_primary;
            let label = format!("Display {} · {}×{} · {} Hz", index + 1, width, height, hz);
            let _ = name;
            MonitorRow { monitor, label, width, height }
        })
        .collect()
}

fn enumerate_windows() -> Vec<WindowRow> {
    let own_pid = std::process::id();
    let mut rows: Vec<WindowRow> = Window::enumerate()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|window| {
            if !window.is_valid() {
                return None;
            }
            if window.process_id().ok() == Some(own_pid) {
                return None;
            }
            let title = window.title().ok()?;
            if title.trim().is_empty() || title == "Program Manager" {
                return None;
            }
            let process = window.process_name().unwrap_or_else(|_| "app".into());
            let width = window.width().ok()? as u32;
            let height = window.height().ok()? as u32;
            if width < 160 || height < 120 {
                return None;
            }
            Some(WindowRow { window, title, process, width, height })
        })
        .collect();
    rows.sort_by(|a, b| {
        a.process
            .to_lowercase()
            .cmp(&b.process.to_lowercase())
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    rows
}

fn card_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(15.0).color(TEXT).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(subtitle).size(10.5).color(MUTED));
        });
    });
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.5).color(MUTED).extra_letter_spacing(1.1));
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.5).color(MUTED).extra_letter_spacing(0.8));
}

fn segmented_source(ui: &mut egui::Ui, value: &mut SourceKind, changed: &mut bool) {
    let height = 38.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), INPUT);

    let options = [(SourceKind::Monitor, "Full screen"), (SourceKind::Window, "App window")];
    let seg_w = rect.width() / options.len() as f32;
    for (index, (kind, label)) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            pos2(rect.left() + seg_w * index as f32, rect.top()),
            vec2(seg_w, height),
        )
        .shrink(3.0);
        let response = ui.interact(seg, ui.make_persistent_id(("source-seg", index)), Sense::click());
        if response.clicked() && *value != *kind {
            *value = *kind;
            *changed = true;
        }
        if *value == *kind {
            ui.painter().rect_filled(seg, CornerRadius::same(8), Color32::from_rgb(62, 62, 82));
            ui.painter().rect_stroke(seg, CornerRadius::same(8), Stroke::new(1.0, Color32::from_rgb(96, 96, 120)), egui::StrokeKind::Inside);
        } else if response.hovered() {
            ui.painter().rect_filled(seg, CornerRadius::same(8), Color32::from_rgb(38, 38, 49));
        }
        ui.painter().text(
            seg.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.5),
            if *value == *kind { TEXT } else { Color32::from_rgb(192, 192, 208) },
        );
    }
}

fn hotkey_row(ui: &mut egui::Ui, label: &str, a: &str, b: &str, c: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.0).color(MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (i, key) in [c, b, a].into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(3.0);
                }
                let (rect, _) = ui.allocate_exact_size(vec2(24.0, 20.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(5), INPUT);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(5),
                    Stroke::new(1.0, BORDER),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    key,
                    FontId::proportional(9.5),
                    MUTED,
                );
            }
        });
    });
}

fn stat_block(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).size(8.5).color(MUTED).extra_letter_spacing(1.0));
    ui.add_space(3.0);
    ui.label(RichText::new(value).size(18.0).color(TEXT).strong());
}

fn record_button(ui: &mut egui::Ui, label: &str, hotkey: &str, enabled: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    let hovered = response.hovered() && enabled;
    let fill = if !enabled {
        Color32::from_rgb(60, 34, 40)
    } else if hovered {
        ACCENT_HOVER
    } else {
        ACCENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
    let center_y = rect.center().y;
    ui.painter()
        .circle_filled(pos2(rect.left() + 32.0, center_y), 7.0, Color32::WHITE);
    ui.painter().text(
        pos2(rect.left() + 50.0, center_y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.5),
        Color32::WHITE,
    );
    let hint = Rect::from_center_size(
        pos2(rect.right() - 62.0, center_y),
        vec2(96.0, 22.0),
    );
    ui.painter().rect_filled(hint, CornerRadius::same(6), Color32::from_black_alpha(80));
    ui.painter().text(
        hint.center(),
        Align2::CENTER_CENTER,
        hotkey,
        FontId::proportional(10.0),
        Color32::WHITE,
    );
    response
}

fn stop_button(ui: &mut egui::Ui, label: &str, hotkey: &str) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let hovered = response.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(13),
        if hovered { Color32::from_rgb(66, 28, 36) } else { Color32::from_rgb(51, 23, 30) },
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, Color32::from_rgb(120, 45, 58)),
        egui::StrokeKind::Inside,
    );
    let center_y = rect.center().y;
    let square = Rect::from_center_size(pos2(rect.left() + 32.0, center_y), vec2(11.0, 11.0));
    ui.painter().rect_filled(square, CornerRadius::same(2), ACCENT);
    ui.painter().text(
        pos2(rect.left() + 50.0, center_y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.5),
        TEXT,
    );
    ui.painter().text(
        pos2(rect.right() - 20.0, center_y),
        Align2::RIGHT_CENTER,
        hotkey,
        FontId::proportional(10.5),
        MUTED,
    );
    response
}

fn small_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(11.0))
            .fill(INPUT)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(8u8),
    )
}

fn ellipsize(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let mut result: String = text.chars().take(keep).collect();
    result.push('…');
    result
}

fn format_duration(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

fn open_path(path: &Path) {
    let mut command = Command::new("explorer");
    command.arg(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let _ = command.spawn();
}

fn reveal_path(path: &Path) {
    let mut command = Command::new("explorer");
    command.arg(format!("/select,{}", path.display()));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let _ = command.spawn();
}

fn open_url(url: &str) {
    let mut command = Command::new("cmd");
    command.args(["/C", "start", "", url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let _ = command.spawn();
}
