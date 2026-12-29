use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for d in devices {
            if let Ok(name) = d.name() {
                if !names.iter().any(|n| n == &name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

pub struct Capture {
    _stream: cpal::Stream,
    pub rx: Receiver<Vec<f32>>,
    pub sample_rate: u32,
    pub channels: u16,
}

pub fn start(device_name: &str) -> Result<Capture, String> {
    let host = cpal::default_host();
    let device = if device_name.trim().is_empty() {
        host.default_input_device()
    } else {
        host.input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().ok().as_deref() == Some(device_name))
            .or_else(|| host.default_input_device())
    }
    .ok_or_else(|| "no microphone".to_string())?;

    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels();
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let err_tx = tx.clone();
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&device, &config.into(), tx, |s| s)?,
        cpal::SampleFormat::I16 => build::<i16>(&device, &config.into(), tx, |s| s as f32 / 32768.0)?,
        cpal::SampleFormat::U16 => build::<u16>(&device, &config.into(), tx, |s| (s as f32 - 32768.0) / 32768.0)?,
        other => return Err(format!("unsupported sample format {other:?}")),
    };
    stream.play().map_err(|e| e.to_string())?;
    let _ = err_tx;
    Ok(Capture {
        _stream: stream,
        rx,
        sample_rate,
        channels,
    })
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: Sender<Vec<f32>>,
    convert: fn(T) -> f32,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + Send + 'static,
{
    let channels = config.channels as usize;
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let mut mono = Vec::with_capacity(data.len() / channels.max(1));
                if channels <= 1 {
                    mono.extend(data.iter().copied().map(convert));
                } else {
                    for frame in data.chunks(channels) {
                        let sum: f32 = frame.iter().copied().map(convert).sum();
                        mono.push(sum / channels as f32);
                    }
                }
                let _ = tx.send(mono);
            },
            move |err| {
                crate::log::write(&format!("audio error: {err}"));
            },
            None,
        )
        .map_err(|e| e.to_string())
}

pub fn resample_to_16k(input: &[f32], from_hz: u32) -> Vec<f32> {
    if from_hz == 16_000 || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from_hz as f64 / 16_000.0;
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * ratio;
        let i0 = src.floor() as usize;
        let i1 = (i0 + 1).min(input.len() - 1);
        let frac = (src - i0 as f64) as f32;
        out.push(input[i0] * (1.0 - frac) + input[i1] * frac);
    }
    out
}

pub fn read_wav_16k(path: &std::path::Path) -> Result<Vec<f32>, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .map(|s| s.map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max).map_err(|e| e.to_string()))
                .collect::<Result<_, _>>()?
        }
    };
    let mut mono = Vec::with_capacity(samples.len() / channels);
    if channels == 1 {
        mono = samples;
    } else {
        for frame in samples.chunks(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
    }
    Ok(resample_to_16k(&mono, spec.sample_rate))
}

/// Drop near-silent head and tail. TinyASR's own VAD still runs inside recognition.
pub fn trim_silence(pcm: &[f32]) -> Vec<f32> {
    if pcm.len() < 1600 {
        return pcm.to_vec();
    }
    let win = 320; // 20 ms
    let thresh = 0.008;
    let voiced = |chunk: &[f32]| {
        let e = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
        e.sqrt() > thresh
    };
    let mut start = 0;
    while start + win < pcm.len() && !voiced(&pcm[start..start + win]) {
        start += win;
    }
    let mut end = pcm.len();
    while end > start + win && !voiced(&pcm[end - win..end]) {
        end -= win;
    }
    let pad = 1600; // 100 ms
    let start = start.saturating_sub(pad);
    let end = (end + pad).min(pcm.len());
    if end <= start {
        pcm.to_vec()
    } else {
        pcm[start..end].to_vec()
    }
}

pub fn rms(pcm: &[f32]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len() as f32).sqrt()
}

// Keep the capture alive across threads.
unsafe impl Send for Capture {}

#[allow(dead_code)]
fn _keep() {
    let _ = Arc::new(Mutex::new(()));
}
