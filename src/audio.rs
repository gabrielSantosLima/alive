use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wasapi::{
    AudioCaptureClient, AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
    initialize_mta,
};

/// PCM layout that FFmpeg receives from the loopback stream.
#[derive(Debug, Clone)]
pub struct AudioInput {
    pub sample_format: &'static str,
    pub sample_rate: u32,
    pub channels: u16,
    pub port: u16,
}

/// Captures the default playback device through WASAPI loopback and streams raw
/// PCM to FFmpeg over a local TCP connection.
pub struct SystemAudio {
    input: AudioInput,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    video_clock: Arc<Mutex<Option<Instant>>>,
}

impl SystemAudio {
    /// `align_to_video` should be set when the video pipeline starts later than
    /// the audio stream (the Windows Graphics Capture path). The capture code
    /// then reports its first frame through [`SystemAudio::video_clock`].
    pub fn start(align_to_video: bool) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| format!("Could not open the audio stream: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Could not configure the audio stream: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Could not read the audio port: {e}"))?
            .port();

        let stop = Arc::new(AtomicBool::new(false));
        let video_clock = Arc::new(Mutex::new(None::<Instant>));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<AudioInput, String>>();

        let thread_stop = stop.clone();
        let thread_clock = video_clock.clone();
        let join = thread::Builder::new()
            .name("alive-audio".into())
            .spawn(move || {
                capture_loop(
                    listener,
                    port,
                    thread_stop,
                    thread_clock,
                    align_to_video,
                    ready_tx,
                )
            })
            .map_err(|e| format!("Could not start the audio thread: {e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(input)) => {
                let input = AudioInput { port, ..input };
                Ok(Self { input, stop, join: Some(join), video_clock })
            }
            Ok(Err(error)) => {
                stop.store(true, Ordering::SeqCst);
                let _ = join.join();
                Err(error)
            }
            Err(RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::SeqCst);
                let _ = join.join();
                Err("The system audio device did not respond.".into())
            }
            Err(RecvTimeoutError::Disconnected) => Err("The audio thread stopped unexpectedly.".into()),
        }
    }

    pub fn input(&self) -> &AudioInput {
        &self.input
    }

    /// Shared timestamp of the first video frame, set by the capture pipeline.
    pub fn video_clock(&self) -> Arc<Mutex<Option<Instant>>> {
        self.video_clock.clone()
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            join.join()
                .map_err(|_| "The audio thread ended unexpectedly.".to_string())?;
        }
        Ok(())
    }
}

impl Drop for SystemAudio {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn open_capture() -> Result<(AudioClient, AudioCaptureClient, wasapi::Handle, usize, AudioInput), String> {
    initialize_mta()
        .ok()
        .map_err(|e| format!("Could not initialize COM for audio: {e}"))?;

    let enumerator =
        DeviceEnumerator::new().map_err(|e| format!("Could not enumerate audio devices: {e}"))?;
    let device = enumerator
        .get_default_device(Direction::Render)
        .map_err(|e| format!("No playback device is available for capture: {e}"))?;
    let mut client = device
        .get_iaudioclient()
        .map_err(|e| format!("Could not open the playback device: {e}"))?;

    let mix = client
        .get_mixformat()
        .map_err(|e| format!("Could not read the playback format: {e}"))?;

    let (format, sample_format) = match (mix.get_subformat(), mix.get_bitspersample()) {
        (Ok(SampleType::Float), 32) => (mix.clone(), "f32le"),
        (Ok(SampleType::Int), 16) => (mix.clone(), "s16le"),
        _ => (
            WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None),
            "f32le",
        ),
    };

    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 };
    client
        .initialize_client(&format, Direction::Capture, mode, None)
        .map_err(|e| format!("Could not start system audio capture: {e}"))?;

    let event = client
        .set_get_eventhandle()
        .map_err(|e| format!("Could not start system audio capture: {e}"))?;
    let capture = client
        .get_audiocaptureclient()
        .map_err(|e| format!("Could not read from the playback device: {e}"))?;

    let block_align = format.get_blockalign() as usize;
    let audio = AudioInput {
        sample_format,
        sample_rate: format.get_samplespersec(),
        channels: format.get_nchannels(),
        port: 0,
    };
    Ok((client, capture, event, block_align, audio))
}

fn capture_loop(
    listener: TcpListener,
    port: u16,
    stop: Arc<AtomicBool>,
    video_clock: Arc<Mutex<Option<Instant>>>,
    align_to_video: bool,
    ready: mpsc::Sender<Result<AudioInput, String>>,
) {
    let (client, capture, event, block_align, mut input) = match open_capture() {
        Ok(value) => value,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    input.port = port;
    if ready.send(Ok(input.clone())).is_err() {
        return;
    }

    let mut stream = match accept(&listener, &stop) {
        Some(stream) => stream,
        None => return,
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let accepted_at = Instant::now();

    if client.start_stream().is_err() {
        return;
    }

    let mut pending: std::collections::VecDeque<u8> = std::collections::VecDeque::new();
    let mut buffer = vec![0u8; 0];
    let mut origin: Option<Instant> = None;
    let mut aligned = !align_to_video;
    let mut trim = 0usize;
    while !stop.load(Ordering::SeqCst) {
        loop {
            let next = match capture.get_next_packet_size() {
                Ok(Some(0)) | Ok(None) => break,
                Ok(Some(frames)) => frames,
                Err(_) => {
                    let _ = client.stop_stream();
                    return;
                }
            };
            let needed = next as usize * block_align;
            if buffer.len() < needed {
                buffer.resize(needed, 0);
            }
            match capture.read_from_device(&mut buffer) {
                Ok((frames, _)) => {
                    let len = frames as usize * block_align;
                    pending.extend(&buffer[..len]);
                }
                Err(_) => {
                    let _ = client.stop_stream();
                    return;
                }
            }
        }

        // WASAPI delivers its first loopback packet only after the engine has
        // buffered some audio. Work out the real time of the first buffered
        // sample so the track can be aligned with the first captured frame.
        if origin.is_none() && !pending.is_empty() {
            let frames = pending.len() / block_align;
            let buffered = Duration::from_secs_f64(frames as f64 / input.sample_rate.max(1) as f64);
            origin = Instant::now().checked_sub(buffered);
        }

        if !aligned {
            let ready_at = *video_clock.lock().unwrap();
            if ready_at.is_none() && Instant::now().duration_since(accepted_at) < Duration::from_secs(2)
            {
                // Keep buffering until the first frame arrives.
            } else {
                let origin = origin.unwrap_or(accepted_at);
                let video_at = ready_at.unwrap_or(origin);
                if video_at >= origin {
                    let drop_for = (video_at - origin).min(Duration::from_secs(2));
                    trim = (drop_for.as_secs_f64() * input.sample_rate.max(1) as f64) as usize
                        * block_align;
                } else {
                    let pad_for = (origin - video_at).min(Duration::from_secs(1));
                    let silence = (pad_for.as_secs_f64() * input.sample_rate.max(1) as f64) as usize
                        * block_align;
                    for _ in 0..silence {
                        pending.push_front(0);
                    }
                }
                aligned = true;
            }
        }

        if trim > 0 {
            let dropped = trim.min(pending.len());
            pending.drain(..dropped);
            trim -= dropped;
        }

        // FFmpeg reads the audio input only after it finishes opening the video
        // pipeline, so keep the samples buffered instead of blocking the device.
        if aligned {
            while !pending.is_empty() {
                let front = pending.as_slices().0;
                if front.is_empty() {
                    break;
                }
                match stream.write(front) {
                    Ok(0) => break,
                    Ok(written) => {
                        pending.drain(..written);
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        break;
                    }
                    Err(_) => {
                        let _ = client.stop_stream();
                        return;
                    }
                }
            }
        }

        if event.wait_for_event(20).is_err() && stop.load(Ordering::SeqCst) {
            break;
        }
    }

    let _ = client.stop_stream();
}

fn accept(listener: &TcpListener, stop: &AtomicBool) -> Option<TcpStream> {
    loop {
        match listener.accept() {
            Ok((stream, _)) => return Some(stream),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if stop.load(Ordering::SeqCst) {
                    return None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => return None,
        }
    }
}
