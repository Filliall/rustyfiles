//! Real audio output on Linux: a cpal stream (ALSA, which PipeWire and PulseAudio both serve through
//! their ALSA plugins) fed from a small ring buffer. The stream lives on a thread of its own because
//! cpal streams are not `Send`; the sink is a handle to the shared state.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

pub struct CpalSink {
    inner: Arc<Inner>,
    rate: u32,
    channels: u16,
    /// Samples (not frames) the ring holds at most: 200 ms.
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

pub fn open() -> anyhow::Result<Box<dyn AudioSink>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_cpal_sink_reports_valid_stream() {
        match open() {
            Ok(mut sink) => {
                let rate = sink.sample_rate();
                let ch = sink.channels();
                eprintln!("cpal opened: rate={rate} Hz, channels={ch}");
                assert!(rate >= 8000);
                assert!(ch >= 1);
                sink.pause(false);
                let silence = vec![0.0f32; (rate as usize / 10) * ch as usize];
                let written = sink.write(&silence);
                assert!(written > 0);
                std::thread::sleep(Duration::from_millis(120));
                let played = sink.played_frames();
                eprintln!("cpal played_frames after 120ms: {played}");
                assert!(played > 0, "expected audio callback to consume frames");
            }
            Err(e) => {
                eprintln!("cpal unavailable in this environment (expected in headless sandbox): {e:#}");
            }
        }
    }
}
