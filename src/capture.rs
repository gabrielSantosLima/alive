use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

use crate::audio::{AudioInput, SystemAudio};
use crate::ffmpeg::{self, ActiveEncoder, EncoderWorker};
use crate::settings::{Codec, EncoderKind, ResolutionOpt};

type HandlerError = Box<dyn Error + Send + Sync>;

#[derive(Default)]
pub struct Stats {
    pub frames_captured: AtomicU64,
    pub frames_written: Arc<AtomicU64>,
    pub dropped: AtomicU64,
}

pub enum Target {
    Monitor(Monitor),
    Window(Window),
}

pub struct RecordOptions {
    pub target: Target,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub resolution: ResolutionOpt,
    pub codec: Codec,
    pub encoder: EncoderKind,
    pub capture_cursor: bool,
    pub system_audio: bool,
    pub output: PathBuf,
}

pub struct RecordResult {
    pub path: PathBuf,
    pub duration_secs: f64,
    pub frames: u64,
    pub size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub encoder: ActiveEncoder,
}

pub enum Session {
    Direct(DirectSession),
    Wgc(WgcSession),
}

impl Session {
    pub fn start(options: RecordOptions) -> Result<Self, String> {
        let ffmpeg_path = ffmpeg::find_ffmpeg().ok_or_else(|| {
            "FFmpeg was not found. Install FFmpeg or reinstall Alive to include the component."
                .to_string()
        })?;

        if let Some(parent) = options.output.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the recordings folder: {e}"))?;
        }

        let encoder = ffmpeg::resolve_encoder(&ffmpeg_path, options.codec, options.encoder)?;

        let single_monitor = Monitor::enumerate().map(|m| m.len() <= 1).unwrap_or(false);
        let direct_candidate = single_monitor && matches!(options.target, Target::Monitor(_));

        let mut audio_warning = None;
        let audio = if options.system_audio {
            match SystemAudio::start(!direct_candidate) {
                Ok(audio) => Some(audio),
                Err(error) => {
                    eprintln!("Alive: system audio is unavailable ({error}); recording without it.");
                    audio_warning = Some(error);
                    None
                }
            }
        } else {
            None
        };
        let audio_input = audio.as_ref().map(|audio| audio.input().clone());

        if direct_candidate {
            match DirectSession::start(&ffmpeg_path, encoder, &options, audio_input.as_ref()) {
                Ok(mut session) => {
                    if let Some(audio) = audio {
                        session.audio = Some(audio);
                    }
                    session.audio_warning = audio_warning;
                    return Ok(Self::Direct(session));
                }
                Err(error) => {
                    // The desktop duplication path is not available on every driver /
                    // configuration. Fall back to Windows Graphics Capture transparently.
                    eprintln!("Alive: direct path unavailable ({error}); using WGC.");
                    let _ = std::fs::remove_file(&options.output);
                }
            }
        }

        let mut session = WgcSession::start(&ffmpeg_path, encoder, options, audio)?;
        session.audio_warning = audio_warning;
        Ok(Self::Wgc(session))
    }

    pub fn stats(&self) -> &Stats {
        match self {
            Self::Direct(session) => &session.stats,
            Self::Wgc(session) => &session.stats,
        }
    }

    pub fn elapsed(&self) -> Duration {
        match self {
            Self::Direct(session) => session.elapsed(),
            Self::Wgc(session) => session.elapsed(),
        }
    }

    pub fn output(&self) -> &PathBuf {
        match self {
            Self::Direct(session) => &session.output,
            Self::Wgc(session) => &session.output,
        }
    }

    pub fn encoder_label(&self) -> &'static str {
        match self {
            Self::Direct(session) => session.encoder.label(),
            Self::Wgc(session) => session.encoder.label(),
        }
    }

    pub fn audio_warning(&self) -> Option<&str> {
        match self {
            Self::Direct(session) => session.audio_warning.as_deref(),
            Self::Wgc(session) => session.audio_warning.as_deref(),
        }
    }

    pub fn source_closed(&self) -> bool {
        match self {
            Self::Direct(_) => false,
            Self::Wgc(session) => session.source_closed.load(Ordering::Relaxed),
        }
    }

    pub fn is_finished(&mut self) -> bool {
        match self {
            Self::Direct(session) => session.is_finished(),
            Self::Wgc(session) => session.control.as_ref().is_some_and(|c| c.is_finished()),
        }
    }

    pub fn refresh_stats(&self) {
        match self {
            Self::Direct(session) => {
                let frames = (session.elapsed().as_secs_f64() * session.fps as f64) as u64;
                session.stats.frames_written.store(frames, Ordering::Relaxed);
                session.stats.frames_captured.store(frames, Ordering::Relaxed);
            }
            Self::Wgc(_) => {}
        }
    }

    pub fn stop(&mut self) -> Result<RecordResult, String> {
        match self {
            Self::Direct(session) => session.stop(),
            Self::Wgc(session) => session.stop(),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Self::Wgc(session) = self
            && !session.finished
        {
            let _ = session.stop();
        }
    }
}

// ---------------------------------------------------------------------------
// Zero-copy desktop duplication path (monitors with NVENC)
// ---------------------------------------------------------------------------

pub struct DirectSession {
    output: PathBuf,
    fps: u32,
    width: u32,
    height: u32,
    encoder: ActiveEncoder,
    stats: Arc<Stats>,
    child: Option<Child>,
    log: Arc<Mutex<Vec<String>>>,
    audio: Option<SystemAudio>,
    audio_warning: Option<String>,
    started: Instant,
    finished: bool,
}

impl DirectSession {
    fn start(
        ffmpeg_path: &std::path::Path,
        encoder: ActiveEncoder,
        options: &RecordOptions,
        audio: Option<&AudioInput>,
    ) -> Result<Self, String> {
        if !matches!(
            encoder,
            ActiveEncoder::NvencH264 | ActiveEncoder::NvencHevc
        ) {
            return Err("the direct path requires NVENC".into());
        }
        let Target::Monitor(monitor) = &options.target else {
            return Err("direct path is only available for displays".into());
        };

        let output_index = monitor.index().unwrap_or(1).saturating_sub(1);
        let (out_w, out_h) = crate::settings::output_size(options.width, options.height, options.resolution);
        let mouse = if options.capture_cursor { 1 } else { 0 };

        let filter = if out_w == options.width && out_h == options.height {
            format!(
                "ddagrab=output_idx={output_index}:framerate={}:draw_mouse={mouse},setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv[out]",
                options.fps
            )
        } else {
            format!(
                "ddagrab=output_idx={output_index}:framerate={}:draw_mouse={mouse},hwdownload,format=bgra,format=yuv420p,hwupload_cuda,scale_cuda=w={out_w}:h={out_h}:format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv[out]",
                options.fps
            )
        };

        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-y".into(),
            "-nostats".into(),
        ];
        if let Some(audio) = audio {
            args.extend(ffmpeg::audio_input_args(audio));
        }
        args.extend([
            "-init_hw_device".into(),
            "d3d11va=d3d".into(),
            "-filter_complex".into(),
            filter,
            "-map".into(),
            "[out]".into(),
        ]);
        if audio.is_some() {
            args.extend(ffmpeg::audio_encode_args("0:a:0"));
        }
        args.extend(["-r", &options.fps.to_string()].map(str::to_string));
        args.extend(ffmpeg::encoder_args(encoder, options.fps, options.bitrate_mbps));
        args.extend(["-movflags", "+faststart"].map(str::to_string));
        args.push(options.output.to_string_lossy().to_string());

        let mut command = Command::new(ffmpeg_path);
        command
            .args(&args)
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
        let stderr = child.stderr.take();
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        if let Some(stderr) = stderr {
            let log = log.clone();
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let mut log = log.lock().unwrap();
                    if log.len() >= 40 {
                        log.remove(0);
                    }
                    log.push(line);
                }
            });
        }

        std::thread::sleep(Duration::from_millis(600));
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let tail = log.lock().map(|l| l.join("\n")).unwrap_or_default();
            return Err(format!(
                "FFmpeg exited during startup ({}): {}",
                status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                tail.trim()
            ));
        }

        Ok(Self {
            output: options.output.clone(),
            fps: options.fps,
            width: out_w,
            height: out_h,
            encoder,
            stats: Arc::new(Stats::default()),
            child: Some(child),
            log,
            audio: None,
            audio_warning: None,
            started: Instant::now(),
            finished: false,
        })
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn is_finished(&mut self) -> bool {
        match &mut self.child {
            Some(child) => !matches!(child.try_wait(), Ok(None)),
            None => true,
        }
    }

    fn stop(&mut self) -> Result<RecordResult, String> {
        if self.finished {
            return Err("Recording is already finished.".into());
        }
        self.finished = true;
        let elapsed = self.elapsed();
        let Some(mut child) = self.child.take() else {
            return Err("Recording process is unavailable.".into());
        };

        if let Some(mut audio) = self.audio.take() {
            audio.stop()?;
        }

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
            let _ = stdin.flush();
        }

        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Ok(None) => {
                    let _ = child.kill();
                    break child.wait().ok();
                }
                Err(_) => {
                    let _ = child.kill();
                    break None;
                }
            }
        };

        let size = std::fs::metadata(&self.output).map(|m| m.len()).unwrap_or(0);
        if let Some(status) = &status
            && !status.success()
        {
            let tail = self.log.lock().map(|l| l.join("\n")).unwrap_or_default();
            let _ = std::fs::remove_file(&self.output);
            return Err(format!(
                "FFmpeg exited with an error ({}).\n{}",
                status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                tail.trim()
            ));
        }
        if size == 0 {
            return Err("No data was recorded.".into());
        }

        let duration = elapsed.as_secs_f64();
        let frames = (duration * self.fps as f64) as u64;
        Ok(RecordResult {
            path: self.output.clone(),
            duration_secs: duration,
            frames,
            size_bytes: size,
            width: self.width,
            height: self.height,
            encoder: self.encoder,
        })
    }
}

impl Drop for DirectSession {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.stop();
        }
    }
}

// ---------------------------------------------------------------------------
// Windows Graphics Capture path (windows and fallback for monitors)
// ---------------------------------------------------------------------------

struct HandlerFlags {
    out_w: u32,
    out_h: u32,
    sink: SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    stats: Arc<Stats>,
    source_closed: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
    video_clock: Arc<Mutex<Option<Instant>>>,
}

struct Handler {
    resizer: Resizer,
    dst: Image<'static>,
    out_w: u32,
    out_h: u32,
    sink: SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    stats: Arc<Stats>,
    source_closed: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
    video_clock: Arc<Mutex<Option<Instant>>>,
    disconnected: bool,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = HandlerFlags;
    type Error = HandlerError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let dst = Image::new(ctx.flags.out_w, ctx.flags.out_h, PixelType::U8x4);
        Ok(Self {
            resizer: Resizer::new(),
            dst,
            out_w: ctx.flags.out_w,
            out_h: ctx.flags.out_h,
            sink: ctx.flags.sink,
            stop: ctx.flags.stop,
            stats: ctx.flags.stats,
            source_closed: ctx.flags.source_closed,
            capture_error: ctx.flags.capture_error,
            video_clock: ctx.flags.video_clock,
            disconnected: false,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.stop.load(Ordering::Relaxed) {
            capture_control.stop();
            return Ok(());
        }

        if self.stats.frames_captured.load(Ordering::Relaxed) == 0
            && let Ok(mut clock) = self.video_clock.lock()
            && clock.is_none()
        {
            *clock = Some(Instant::now());
        }

        self.stats.frames_captured.fetch_add(1, Ordering::Relaxed);

        if self.disconnected {
            return Ok(());
        }

        let data = match prepare_frame(frame, &mut self.resizer, &mut self.dst, self.out_w, self.out_h)
        {
            Ok(data) => data,
            Err(error) => {
                *self.capture_error.lock().unwrap() = Some(error.to_string());
                return Err(error);
            }
        };

        match self.sink.try_send(data) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {
                self.disconnected = true;
                self.stop.store(true, Ordering::Relaxed);
                capture_control.stop();
            }
        }

        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.source_closed.store(true, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
        Ok(())
    }
}

fn prepare_frame(
    frame: &mut Frame,
    resizer: &mut Resizer,
    dst: &mut Image<'static>,
    out_w: u32,
    out_h: u32,
) -> Result<Vec<u8>, HandlerError> {
    let mut buffer = frame.buffer()?;
    let width = buffer.width();
    let height = buffer.height();
    let row_pitch = buffer.row_pitch() as usize;
    let row_bytes = width as usize * 4;
    let raw = buffer.as_raw_buffer();

    if width == 0 || height == 0 {
        return Err("Empty frame received from capture.".into());
    }

    if width == out_w && height == out_h && row_pitch == row_bytes {
        return Ok(raw.to_vec());
    }

    let mut source = Vec::with_capacity(row_bytes * height as usize);
    for row in raw.chunks_exact(row_pitch).take(height as usize) {
        source.extend_from_slice(&row[..row_bytes]);
    }

    if width == out_w && height == out_h {
        return Ok(source);
    }

    let src_image = Image::from_vec_u8(width, height, source, PixelType::U8x4)?;
    if dst.width() != out_w || dst.height() != out_h {
        *dst = Image::new(out_w, out_h, PixelType::U8x4);
    }
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    resizer.resize(&src_image, dst, Some(&options))?;

    Ok(dst.buffer().to_vec())
}

fn start_capture<T>(
    item: T,
    flags: HandlerFlags,
    fps: u32,
    capture_cursor: bool,
) -> Result<CaptureControl<Handler, HandlerError>, windows_capture::capture::GraphicsCaptureApiError<HandlerError>>
where
    T: TryInto<GraphicsCaptureItemType> + Copy + Send + 'static,
{
    let build = |interval: MinimumUpdateIntervalSettings| {
        let settings = Settings::new(
            item,
            if capture_cursor {
                CursorCaptureSettings::WithCursor
            } else {
                CursorCaptureSettings::WithoutCursor
            },
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            interval,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            HandlerFlags {
                out_w: flags.out_w,
                out_h: flags.out_h,
                sink: flags.sink.clone(),
                stop: flags.stop.clone(),
                stats: flags.stats.clone(),
                source_closed: flags.source_closed.clone(),
                capture_error: flags.capture_error.clone(),
                video_clock: flags.video_clock.clone(),
            },
        );
        Handler::start_free_threaded(settings)
    };

    let interval = MinimumUpdateIntervalSettings::Custom(Duration::from_millis(
        (1000 / fps.max(1)).max(1) as u64,
    ));

    match build(interval) {
        Ok(control) => Ok(control),
        Err(first_error) => {
            let text = first_error.to_string();
            if text.to_lowercase().contains("update interval") {
                build(MinimumUpdateIntervalSettings::Default)
            } else {
                Err(first_error)
            }
        }
    }
}

pub struct WgcSession {
    output: PathBuf,
    fps: u32,
    width: u32,
    height: u32,
    encoder: ActiveEncoder,
    stats: Arc<Stats>,
    stop: Arc<AtomicBool>,
    source_closed: Arc<AtomicBool>,
    capture_error: Arc<Mutex<Option<String>>>,
    control: Option<CaptureControl<Handler, HandlerError>>,
    worker: Option<EncoderWorker>,
    audio: Option<SystemAudio>,
    audio_warning: Option<String>,
    started: Instant,
    finished: bool,
}

impl WgcSession {
    fn start(
        ffmpeg_path: &std::path::Path,
        encoder_kind: ActiveEncoder,
        options: RecordOptions,
        audio: Option<SystemAudio>,
    ) -> Result<Self, String> {
        let (out_w, out_h) = crate::settings::output_size(
            options.width,
            options.height,
            options.resolution,
        );

        let args = ffmpeg::build_args(
            encoder_kind,
            out_w,
            out_h,
            options.fps,
            options.bitrate_mbps,
            audio.as_ref().map(|audio| audio.input()),
            &options.output,
        );

        let stats = Arc::new(Stats::default());
        let (sink, receiver) = sync_channel::<Vec<u8>>(3);
        let worker = EncoderWorker::spawn(
            ffmpeg_path,
            &args,
            receiver,
            options.output.clone(),
            stats.frames_written.clone(),
            options.fps,
        )?;

        let stop = Arc::new(AtomicBool::new(false));
        let source_closed = Arc::new(AtomicBool::new(false));
        let capture_error = Arc::new(Mutex::new(None));
        let video_clock = audio
            .as_ref()
            .map(|audio| audio.video_clock())
            .unwrap_or_else(|| Arc::new(Mutex::new(None)));

        let flags = HandlerFlags {
            out_w,
            out_h,
            sink,
            stop: stop.clone(),
            stats: stats.clone(),
            source_closed: source_closed.clone(),
            capture_error: capture_error.clone(),
            video_clock,
        };

        let control = match options.target {
            Target::Monitor(monitor) => {
                start_capture(monitor, flags, options.fps, options.capture_cursor)
            }
            Target::Window(window) => {
                start_capture(window, flags, options.fps, options.capture_cursor)
            }
        };

        let control = match control {
            Ok(control) => control,
            Err(error) => {
                let mut worker = worker;
                let _ = worker.stop();
                let _ = std::fs::remove_file(&options.output);
                return Err(format!("Failed to start capture: {error}"));
            }
        };

        Ok(Self {
            output: options.output,
            fps: options.fps,
            width: out_w,
            height: out_h,
            encoder: encoder_kind,
            stats,
            stop,
            source_closed,
            capture_error,
            control: Some(control),
            worker: Some(worker),
            audio,
            audio_warning: None,
            started: Instant::now(),
            finished: false,
        })
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn stop(&mut self) -> Result<RecordResult, String> {
        if self.finished {
            return Err("Recording is already finished.".into());
        }
        self.finished = true;
        self.stop.store(true, Ordering::SeqCst);

        let mut capture_error_text = None;
        if let Some(control) = self.control.take()
            && let Err(error) = control.stop()
        {
            capture_error_text = Some(error.to_string());
        }

        if let Some(mut audio) = self.audio.take()
            && let Err(error) = audio.stop()
        {
            capture_error_text.get_or_insert(error);
        }

        let worker_result = if let Some(mut worker) = self.worker.take() {
            worker.stop()
        } else {
            Ok(())
        };

        let frames = self.stats.frames_written.load(Ordering::Relaxed);
        let duration = if self.fps > 0 { frames as f64 / self.fps as f64 } else { 0.0 };
        let size = std::fs::metadata(&self.output).map(|m| m.len()).unwrap_or(0);

        if let Err(error) = worker_result {
            return Err(error);
        }

        if let Some(error) = capture_error_text {
            let handler_error = self.capture_error.lock().unwrap().take();
            let detail = handler_error.unwrap_or(error);
            if size == 0 {
                let _ = std::fs::remove_file(&self.output);
                return Err(format!("Capture was interrupted: {detail}"));
            }
        }

        if frames == 0 || size == 0 {
            let _ = std::fs::remove_file(&self.output);
            return Err("No frames were recorded.".into());
        }

        Ok(RecordResult {
            path: self.output.clone(),
            duration_secs: duration,
            frames,
            size_bytes: size,
            width: self.width,
            height: self.height,
            encoder: self.encoder,
        })
    }
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.stop();
        }
    }
}
