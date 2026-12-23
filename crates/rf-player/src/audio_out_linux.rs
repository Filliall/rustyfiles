//! Real audio output on Linux:
//! 1) Native PipeWire (`pw-cat`) or PulseAudio (`paplay`) raw f32 PCM stream — works out of the box
//!    on PipeWire/PulseAudio desktops even when ALSA's `default` PCM is owned by PipeWire.
//! 2) Fallback to `cpal` (ALSA) for pure-ALSA systems without PipeWire/PulseAudio.

use std::collections::VecDeque;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::audio_out::AudioSink;

struct Inner {
    buf: Mutex<VecDeque<f32>>,
    played: AtomicU64,
    paused: AtomicBool,
    volume: AtomicU32,
    stop: AtomicBool,
}

// ---------------------------------------------------------------------------
// 1. PipeWire / PulseAudio raw PCM sink (pw-cat / paplay)
// ---------------------------------------------------------------------------

struct PipeSink {
    inner: Arc<Inner>,
    rate: u32,
    channels: u16,
    capacity: usize,
}

fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
}

fn spawn_pcm_player(rate: u32, channels: u16) -> Option<std::process::Child> {
    let rate_s = rate.to_string();
    let ch_s = channels.to_string();
    let candidates: [(&str, Vec<String>); 2] = [
        (
            "pw-cat",
            vec![
                "--playback".into(),
                "--raw".into(),
                "--rate".into(),
                rate_s.clone(),
                "--channels".into(),
                ch_s.clone(),
                "--format".into(),
                "f32".into(),
                "--latency".into(),
                "40ms".into(),
                "-".into(),
            ],
        ),
        (
            "paplay",
            vec![
                "--raw".into(),
                format!("--rate={rate}"),
                format!("--channels={channels}"),
                "--format=float32le".into(),
                "--latency-msec=40".into(),
                "--client-name=OrionFiles".into(),
                "--stream-name=Preview".into(),
            ],
        ),
    ];

    for (prog, args) in candidates {
        if !on_path(prog) {
            continue;
        }
        if let Ok(mut child) = Command::new(prog)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            std::thread::sleep(Duration::from_millis(25));
            if let Ok(None) = child.try_wait() {
                return Some(child);
            }
            let _ = child.wait();
        }
    }
    None
}

impl PipeSink {
    fn open() -> anyhow::Result<Box<dyn AudioSink>> {
        let rate: u32 = 48_000;
        let channels: u16 = 2;
        let mut child = spawn_pcm_player(rate, channels)
            .ok_or_else(|| anyhow::anyhow!("neither pw-cat nor paplay available"))?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("failed to acquire audio pipe stdin"))?;

        let inner = Arc::new(Inner {
            buf: Mutex::new(VecDeque::new()),
            played: AtomicU64::new(0),
            paused: AtomicBool::new(true),
            volume: AtomicU32::new(1.0f32.to_bits()),
            stop: AtomicBool::new(false),
        });

        let thread_inner = inner.clone();
        let ch = channels as usize;
        // 10 ms chunks: 480 frames * 2 channels = 960 f32 samples = 3840 bytes
        let chunk_frames = (rate as usize / 100).max(1);
        let chunk_samples = chunk_frames * ch;

        std::thread::Builder::new()
            .name("player-audio-pipe".into())
            .spawn(move || {
                let mut pcm_bytes = Vec::<u8>::with_capacity(chunk_samples * 4);
                let mut next_tick = Instant::now();
                let tick = Duration::from_millis(10);

                while !thread_inner.stop.load(Ordering::Relaxed) {
                    if thread_inner.paused.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(10));
                        next_tick = Instant::now();
                        continue;
                    }

                    let vol = f32::from_bits(thread_inner.volume.load(Ordering::Relaxed));
                    pcm_bytes.clear();
                    let mut taken_samples = 0usize;
                    {
                        let mut q = thread_inner.buf.lock().unwrap_or_else(|e| e.into_inner());
                        let avail = (q.len() / ch) * ch;
                        let n = avail.min(chunk_samples);
                        for _ in 0..n {
                            if let Some(s) = q.pop_front() {
                                let scaled = (s * vol).clamp(-1.0, 1.0);
                                pcm_bytes.extend_from_slice(&scaled.to_le_bytes());
                                taken_samples += 1;
                            }
                        }
                    }

                    if taken_samples == 0 {
                        // Pad with brief silence so the stream stays warm without busy-looping.
                        pcm_bytes.resize(chunk_samples * 4, 0);
                        if stdin.write_all(&pcm_bytes).is_err() {
                            break;
                        }
                    } else {
                        if stdin.write_all(&pcm_bytes).is_err() {
                            break;
                        }
                        let frames = (taken_samples / ch) as u64;
                        thread_inner.played.fetch_add(frames, Ordering::Relaxed);
                    }

                    next_tick += tick;
                    let now = Instant::now();
                    if next_tick > now {
                        std::thread::sleep(next_tick - now);
                    } else if now.duration_since(next_tick) > Duration::from_millis(80) {
                        next_tick = now;
                    }
                }

                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
            })
            .map_err(|e| anyhow::anyhow!("audio pipe thread: {e}"))?;

        let capacity = (rate as usize / 5) * channels as usize;
        Ok(Box::new(PipeSink { inner, rate, channels, capacity }))
    }
}

impl AudioSink for PipeSink {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn write(&mut self, interleaved: &[f32]) -> usize {
        let ch = self.channels.max(1) as usize;
        let mut q = self.inner.buf.lock().unwrap_or_else(|e| e.into_inner());
        let room = self.capacity.saturating_sub(q.len());
        let n = (interleaved.len().min(room) / ch) * ch;
        q.extend(interleaved[..n].iter().copied());
        n / ch
    }
    fn played_frames(&self) -> u64 {
        self.inner.played.load(Ordering::Relaxed)
    }
    fn pause(&mut self, on: bool) {
        self.inner.paused.store(on, Ordering::Relaxed);
    }
    fn set_volume(&mut self, v: f32) {
        self.inner.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    fn flush(&mut self) {
        self.inner.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Drop for PipeSink {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// 2. ALSA / cpal fallback sink
// ---------------------------------------------------------------------------

pub struct CpalSink {
    inner: Arc<Inner>,
    rate: u32,
    channels: u16,
    capacity: usize,
}

fn fill<T: SizedSample + FromSample<f32>>(inner: &Inner, out: &mut [T], channels: usize) {
    if inner.paused.load(Ordering::Relaxed) {
        out.fill(T::from_sample(0.0f32));
        return;
    }
    let vol = f32::from_bits(inner.volume.load(Ordering::Relaxed));
    let mut taken = 0usize;
    {
        let mut q = inner.buf.lock().unwrap_or_else(|e| e.into_inner());
        for slot in out.iter_mut() {
            match q.pop_front() {
                Some(v) => {
                    *slot = T::from_sample((v * vol).clamp(-1.0, 1.0));
                    taken += 1;
                }
                None => *slot = T::from_sample(0.0f32),
            }
        }
    }
    inner.played.fetch_add((taken / channels.max(1)) as u64, Ordering::Relaxed);
}

fn build<T: SizedSample + FromSample<f32> + Send + 'static>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    inner: Arc<Inner>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels as usize;
    device.build_output_stream(config, move |data: &mut [T], _| fill(&inner, data, channels), |_e: cpal::Error| {}, None)
}

fn open_cpal() -> anyhow::Result<Box<dyn AudioSink>> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| anyhow::anyhow!("no audio output device"))?;
    let supported = device.default_output_config().map_err(|e| anyhow::anyhow!("audio config: {e}"))?;
    let (rate, channels, format) = (supported.sample_rate(), supported.channels(), supported.sample_format());
    let config = supported.config();
    let inner = Arc::new(Inner {
        buf: Mutex::new(VecDeque::new()),
        played: AtomicU64::new(0),
        paused: AtomicBool::new(true),
        volume: AtomicU32::new(1.0f32.to_bits()),
        stop: AtomicBool::new(false),
    });
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let thread_inner = inner.clone();
    std::thread::Builder::new()
        .name("player-audio".into())
        .spawn(move || {
            let built = match format {
                SampleFormat::F32 => build::<f32>(&device, config, thread_inner.clone()),
                SampleFormat::I16 => build::<i16>(&device, config, thread_inner.clone()),
                SampleFormat::U16 => build::<u16>(&device, config, thread_inner.clone()),
                SampleFormat::I32 => build::<i32>(&device, config, thread_inner.clone()),
                other => {
                    let _ = tx.send(Err(format!("unsupported sample format {other}")));
                    return;
                }
            };
            let stream = match built {
                Ok(s) => s,
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
            let _ = tx.send(Ok(()));
            while !thread_inner.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            }
            drop(stream);
        })
        .map_err(|e| anyhow::anyhow!("audio thread: {e}"))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| anyhow::anyhow!("audio device did not answer"))?
        .map_err(|e| anyhow::anyhow!("audio output: {e}"))?;
    let capacity = (rate as usize / 5) * channels.max(1) as usize;
    Ok(Box::new(CpalSink { inner, rate, channels, capacity }))
}

impl AudioSink for CpalSink {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn write(&mut self, interleaved: &[f32]) -> usize {
        let ch = self.channels.max(1) as usize;
        let mut q = self.inner.buf.lock().unwrap_or_else(|e| e.into_inner());
        let room = self.capacity.saturating_sub(q.len());
        let n = (interleaved.len().min(room) / ch) * ch;
        q.extend(interleaved[..n].iter().copied());
        n / ch
    }
    fn played_frames(&self) -> u64 {
        self.inner.played.load(Ordering::Relaxed)
    }
    fn pause(&mut self, on: bool) {
        self.inner.paused.store(on, Ordering::Relaxed);
    }
    fn set_volume(&mut self, v: f32) {
        self.inner.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    fn flush(&mut self) {
        self.inner.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Drop for CpalSink {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
    }
}

pub fn open() -> anyhow::Result<Box<dyn AudioSink>> {
    if let Ok(sink) = PipeSink::open() {
        return Ok(sink);
    }
    open_cpal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_cpal_sink_reports_valid_stream() {
        match open() {
            Ok(mut sink) => {
                let rate = sink.sample_rate();
                let ch = sink.channels();
                eprintln!("linux audio opened: rate={rate} Hz, channels={ch}");
                assert!(rate >= 8000);
                assert!(ch >= 1);
                sink.pause(false);
                let silence = vec![0.0f32; (rate as usize / 10) * ch as usize];
                let written = sink.write(&silence);
                assert!(written > 0);
                std::thread::sleep(Duration::from_millis(120));
                let played = sink.played_frames();
                eprintln!("linux audio played_frames after 120ms: {played}");
                assert!(played > 0, "expected audio callback to consume frames");
            }
            Err(e) => {
                eprintln!("audio unavailable in this environment: {e:#}");
            }
        }
    }
}
