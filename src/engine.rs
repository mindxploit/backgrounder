//! Audio output and the lock-free control surface shared with the UI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    SupportedBufferSize,
};

use crate::dsp::{
    Band, Binaural, DEFAULT_BAND, DEFAULT_NOISE, NoiseGenerator, NoiseKind, limit, percent_to_gain,
};

/// Values written by the UI thread and read by the audio callback.
/// Atomics only: no locks, no allocation on the real-time path.
pub struct Controls {
    noise: AtomicU8,
    band: AtomicU8,
    noise_volume: AtomicU8,
    beat_volume: AtomicU8,
    master_volume: AtomicU8,
    playing: AtomicBool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            noise: AtomicU8::new(DEFAULT_NOISE as u8),
            band: AtomicU8::new(DEFAULT_BAND as u8),
            noise_volume: AtomicU8::new(65),
            beat_volume: AtomicU8::new(30),
            master_volume: AtomicU8::new(100),
            playing: AtomicBool::new(false),
        }
    }
}

impl Controls {
    pub fn set_noise(&self, kind: NoiseKind) {
        self.noise.store(kind as u8, Ordering::Relaxed);
    }

    pub fn noise(&self) -> NoiseKind {
        NoiseKind::from_index(self.noise.load(Ordering::Relaxed) as usize)
    }

    pub fn set_band(&self, band: Band) {
        self.band.store(band as u8, Ordering::Relaxed);
    }

    pub fn band(&self) -> Band {
        Band::from_index(self.band.load(Ordering::Relaxed) as usize)
    }

    pub fn set_noise_volume(&self, percent: u8) {
        self.noise_volume.store(percent.min(100), Ordering::Relaxed);
    }

    pub fn noise_volume(&self) -> u8 {
        self.noise_volume.load(Ordering::Relaxed)
    }

    pub fn set_beat_volume(&self, percent: u8) {
        self.beat_volume.store(percent.min(100), Ordering::Relaxed);
    }

    pub fn beat_volume(&self) -> u8 {
        self.beat_volume.load(Ordering::Relaxed)
    }

    pub fn set_master_volume(&self, percent: u8) {
        self.master_volume
            .store(percent.min(100), Ordering::Relaxed);
    }

    pub fn master_volume(&self) -> u8 {
        self.master_volume.load(Ordering::Relaxed)
    }

    pub fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Relaxed);
    }

    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
}

/// Owns the cpal stream. Dropping it stops audio and closes the device.
pub struct Audio {
    controls: Arc<Controls>,
    _stream: Stream,
}

impl Audio {
    pub fn start() -> Result<Self> {
        let controls = Arc::new(Controls::default());
        let stream = build_stream(controls.clone())?;
        stream.play().context("could not start the audio stream")?;
        Ok(Self {
            controls,
            _stream: stream,
        })
    }

    pub fn set_noise(&self, kind: NoiseKind) {
        self.controls.set_noise(kind);
    }

    pub fn set_band(&self, band: Band) {
        self.controls.set_band(band);
    }

    pub fn set_noise_volume(&self, percent: u8) {
        self.controls.set_noise_volume(percent);
    }

    pub fn set_beat_volume(&self, percent: u8) {
        self.controls.set_beat_volume(percent);
    }

    pub fn set_master_volume(&self, percent: u8) {
        self.controls.set_master_volume(percent);
    }

    pub fn set_playing(&self, playing: bool) {
        self.controls.set_playing(playing);
    }

    /// Shared control surface for the background daemon/menu bar.
    pub fn controls(&self) -> Arc<Controls> {
        self.controls.clone()
    }
}

fn build_stream(controls: Arc<Controls>) -> Result<Stream> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| anyhow!("no default output device"))?;
    let supported = device
        .default_output_config()
        .context("could not query the default output config")?;
    let format = supported.sample_format();
    let buffer_size = *supported.buffer_size();
    let mut config: StreamConfig = supported.into();
    // Ambient playback does not need low latency; a larger block keeps the
    // callback comfortably ahead of the device clock.
    if let SupportedBufferSize::Range { min, max } = buffer_size {
        config.buffer_size = BufferSize::Fixed(1024.clamp(min, max));
    }

    match format {
        SampleFormat::F32 => build::<f32>(&device, config, controls),
        SampleFormat::I16 => build::<i16>(&device, config, controls),
        SampleFormat::U16 => build::<u16>(&device, config, controls),
        other => Err(anyhow!("unsupported output sample format: {other}")),
    }
}

fn build<T>(device: &Device, config: StreamConfig, controls: Arc<Controls>) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let sample_rate = config.sample_rate as f32;
    let channels = config.channels as usize;
    let mut engine = DspEngine::new(
        sample_rate,
        controls.noise(),
        controls.band(),
        controls.noise_volume(),
        controls.beat_volume(),
        controls.master_volume(),
    );

    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [T], _info| {
                engine.update(&controls);
                for frame in data.chunks_mut(channels) {
                    let (l, r) = engine.next_frame();
                    frame[0] = T::from_sample(l);
                    if channels > 1 {
                        frame[1] = T::from_sample(r);
                    }
                    // Any extra channels get a mono fold-down.
                    for sample in frame[channels.min(2)..].iter_mut() {
                        *sample = T::from_sample((l + r) * 0.5);
                    }
                }
            },
            // Stream errors (usually transient xruns) must not write over
            // the TUI. Startup failures are surfaced by `Audio::start`.
            |_err| {},
            None,
        )
        .context("could not build the output stream")?;

    Ok(stream)
}

/// The real-time part. All state is plain data owned by the callback.
struct DspEngine {
    sr: f32,
    noise: NoiseGenerator,
    prev_noise: Option<NoiseGenerator>,
    xfade: f32,
    xfade_step: f32,
    noise_kind: NoiseKind,
    switch_count: u64,

    binaural: Binaural,
    band: Band,

    noise_gain: f32,
    beat_gain: f32,
    target_noise_gain: f32,
    target_beat_gain: f32,

    master_gain: f32,
    target_master_gain: f32,

    amp: f32,
    target_amp: f32,

    gain_coef: f32,
    amp_coef: f32,
}

impl DspEngine {
    fn new(
        sr: f32,
        noise: NoiseKind,
        band: Band,
        noise_volume: u8,
        beat_volume: u8,
        master_volume: u8,
    ) -> Self {
        let noise_gain = percent_to_gain(noise_volume);
        let beat_gain = percent_to_gain(beat_volume);
        let master_gain = master_to_gain(master_volume);
        Self {
            sr,
            noise: NoiseGenerator::new(noise, sr, 0x1234_5678_9ABC_DEF1),
            prev_noise: None,
            xfade: 1.0,
            xfade_step: 1.0 / (0.25 * sr),
            noise_kind: noise,
            switch_count: 0,
            binaural: Binaural::new(sr, band),
            band,
            noise_gain,
            beat_gain,
            target_noise_gain: noise_gain,
            target_beat_gain: beat_gain,
            master_gain,
            target_master_gain: master_gain,
            amp: 0.0,
            target_amp: 0.0,
            gain_coef: 1.0 - (-1.0 / (0.02 * sr)).exp(),
            amp_coef: 1.0 - (-1.0 / (0.03 * sr)).exp(),
        }
    }

    /// Read the atomic controls once per audio block, and prepare any
    /// generator swaps/fades that the block needs.
    fn update(&mut self, controls: &Controls) {
        let noise = controls.noise();
        if noise != self.noise_kind {
            self.switch_count = self.switch_count.wrapping_add(1);
            let seed = 0x9E37_79B9_7F4A_7C15 ^ self.switch_count;
            let new_gen = NoiseGenerator::new(noise, self.sr, seed);
            if controls.playing() || self.amp > 0.0 {
                // Crossfade only when there is something audible to fade from.
                self.prev_noise = Some(std::mem::replace(&mut self.noise, new_gen));
                self.xfade = 0.0;
            } else {
                self.noise = new_gen;
                self.prev_noise = None;
                self.xfade = 1.0;
            }
            self.noise_kind = noise;
        }

        let band = controls.band();
        if band != self.band {
            self.binaural.set_band(band);
            self.band = band;
        }

        self.target_noise_gain = percent_to_gain(controls.noise_volume());
        self.target_beat_gain = percent_to_gain(controls.beat_volume());
        self.target_master_gain = master_to_gain(controls.master_volume());
        self.target_amp = if controls.playing() { 1.0 } else { 0.0 };
    }

    #[inline]
    fn next_frame(&mut self) -> (f32, f32) {
        // Fully stopped: don't spend any cycles generating.
        if self.target_amp == 0.0 && self.amp < 1.0e-4 {
            self.amp = 0.0;
            return (0.0, 0.0);
        }

        self.noise_gain += (self.target_noise_gain - self.noise_gain) * self.gain_coef;
        self.beat_gain += (self.target_beat_gain - self.beat_gain) * self.gain_coef;
        self.master_gain += (self.target_master_gain - self.master_gain) * self.gain_coef;
        self.amp += (self.target_amp - self.amp) * self.amp_coef;

        let (mut nl, mut nr) = self.noise.next_stereo();
        if let Some(prev) = self.prev_noise.as_mut() {
            let (pl, pr) = prev.next_stereo();
            let t = self.xfade;
            nl = nl * t + pl * (1.0 - t);
            nr = nr * t + pr * (1.0 - t);
            self.xfade = (self.xfade + self.xfade_step).min(1.0);
            if self.xfade >= 1.0 {
                self.prev_noise = None;
            }
        }

        let (bl, br) = self.binaural.next();

        let l = limit(
            (nl * self.noise_gain + bl * self.beat_gain * 0.45) * self.amp * self.master_gain,
        );
        let r = limit(
            (nr * self.noise_gain + br * self.beat_gain * 0.45) * self.amp * self.master_gain,
        );
        (l, r)
    }
}

#[inline]
fn master_to_gain(percent: u8) -> f32 {
    percent.min(100) as f32 / 100.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioState {
    pub playing: bool,
    pub noise: NoiseKind,
    pub band: Band,
    pub noise_volume: u8,
    pub beat_volume: u8,
    pub master_volume: u8,
}

impl AudioState {
    pub fn from_controls(controls: &Controls) -> Self {
        Self {
            playing: controls.playing(),
            noise: controls.noise(),
            band: controls.band(),
            noise_volume: controls.noise_volume(),
            beat_volume: controls.beat_volume(),
            master_volume: controls.master_volume(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_wide_brown_and_alpha() {
        let controls = Controls::default();
        assert_eq!(controls.noise(), NoiseKind::DeepBrown);
        assert_eq!(controls.band(), Band::Alpha);
    }
}
