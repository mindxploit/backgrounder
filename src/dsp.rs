//! Procedural rain, brown noise and binaural oscillators.
//!
//! Everything here is allocation-free: the audio callback owns the generators
//! and simply calls `next_stereo` / `next` for each frame.

use std::f32::consts::TAU;

/// Both ears are centred here; the binaural beat is the difference between
/// the left and right oscillator frequencies.
pub const CARRIER_HZ: f32 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    DeepRain,
    LightRain,
    Brown,
    DeepBrown,
}

impl NoiseKind {
    pub const ALL: [Self; 4] = [
        Self::DeepRain,
        Self::LightRain,
        Self::Brown,
        Self::DeepBrown,
    ];

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(DEFAULT_NOISE)
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DeepRain => "deep rain",
            Self::LightRain => "light rain",
            Self::Brown => "brown noise",
            Self::DeepBrown => "deep brown",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::DeepRain => "heavy, low",
            Self::LightRain => "bright, sparse",
            Self::Brown => "smooth, even",
            Self::DeepBrown => "deeper, wide",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DeepRain => "Deep rain",
            Self::LightRain => "Light rain",
            Self::Brown => "Brown noise",
            Self::DeepBrown => "Deep brown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Delta,
    Theta,
    Alpha,
    Beta,
    Gamma,
}

pub const DEFAULT_NOISE: NoiseKind = NoiseKind::DeepBrown;
pub const DEFAULT_BAND: Band = Band::Alpha;

impl Band {
    pub const ALL: [Self; 5] = [
        Self::Delta,
        Self::Theta,
        Self::Alpha,
        Self::Beta,
        Self::Gamma,
    ];

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(DEFAULT_BAND)
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Delta => "delta",
            Self::Theta => "theta",
            Self::Alpha => "alpha",
            Self::Beta => "beta",
            Self::Gamma => "gamma",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|band| band.name().eq_ignore_ascii_case(name))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Delta => "Delta",
            Self::Theta => "Theta",
            Self::Alpha => "Alpha",
            Self::Beta => "Beta",
            Self::Gamma => "Gamma",
        }
    }

    pub fn purpose(self) -> &'static str {
        match self {
            Self::Delta => "deep sleep",
            Self::Theta => "meditation",
            Self::Alpha => "relaxed focus",
            Self::Beta => "focused work",
            Self::Gamma => "hyperfocus",
        }
    }

    pub fn beat_hz(self) -> f32 {
        match self {
            Self::Delta => 2.5,
            Self::Theta => 6.0,
            Self::Alpha => 10.0,
            Self::Beta => 18.0,
            Self::Gamma => 40.0,
        }
    }
}

/// Map a 0..100 UI value to an amplitude with a slightly perceptual curve.
pub fn percent_to_gain(percent: u8) -> f32 {
    let x = percent.min(100) as f32 / 100.0;
    x.powf(1.5) * 0.9
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    x.tanh()
}

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 32) as u32
    }

    #[inline]
    fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    #[inline]
    fn bipolar(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    #[inline]
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

#[derive(Clone, Copy, Default)]
struct OnePole {
    a: f32,
    z: f32,
}

impl OnePole {
    fn lowpass(fc: f32, sr: f32) -> Self {
        Self {
            a: 1.0 - (-TAU * fc / sr).exp(),
            z: 0.0,
        }
    }

    #[inline]
    fn lp(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
}

/// One-pole DC blocker (~8 Hz at common rates).
#[derive(Clone, Copy, Default)]
struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.999 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Clone, Copy, Default)]
struct Drop {
    active: bool,
    phase: f32,
    inc: f32,
    amp: f32,
    decay: f32,
    gain_l: f32,
    gain_r: f32,
}

impl Drop {
    #[inline]
    fn next(&mut self) -> (f32, f32) {
        if !self.active {
            return (0.0, 0.0);
        }
        let s = self.phase.sin() * self.amp;
        self.phase += self.inc;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        self.amp *= self.decay;
        if self.amp < 1.0e-5 {
            self.active = false;
        }
        (s * self.gain_l, s * self.gain_r)
    }
}

/// Stereo procedural noise. Rain is filtered noise plus random droplets;
/// brown noise is a leaky-integrated white noise with DC removed.
pub struct NoiseGenerator {
    kind: NoiseKind,
    sr: f32,
    rng: Rng,
    lp1_l: OnePole,
    lp1_r: OnePole,
    lp2_l: OnePole,
    lp2_r: OnePole,
    lp3_l: OnePole,
    lp3_r: OnePole,
    dc_l: DcBlock,
    dc_r: DcBlock,
    deep_l: OnePole,
    deep_r: OnePole,
    brown_l: f32,
    brown_r: f32,
    drops: [Drop; 32],
    drop_cursor: usize,
    drop_rate: f32,
}

impl NoiseGenerator {
    pub fn new(kind: NoiseKind, sr: f32, seed: u64) -> Self {
        let (lp1_fc, lp2_fc, lp3_fc, drop_rate) = match kind {
            NoiseKind::DeepRain => (1_700.0, 260.0, 150.0, 140.0),
            NoiseKind::LightRain => (7_500.0, 1_700.0, 5_000.0, 280.0),
            NoiseKind::Brown => (1_000.0, 500.0, 100.0, 0.0),
            NoiseKind::DeepBrown => (1_000.0, 500.0, 100.0, 0.0),
        };

        Self {
            kind,
            sr,
            rng: Rng::new(seed),
            lp1_l: OnePole::lowpass(lp1_fc, sr),
            lp1_r: OnePole::lowpass(lp1_fc, sr),
            lp2_l: OnePole::lowpass(lp2_fc, sr),
            lp2_r: OnePole::lowpass(lp2_fc, sr),
            lp3_l: OnePole::lowpass(lp3_fc, sr),
            lp3_r: OnePole::lowpass(lp3_fc, sr),
            dc_l: DcBlock::default(),
            dc_r: DcBlock::default(),
            deep_l: OnePole::lowpass(420.0, sr),
            deep_r: OnePole::lowpass(420.0, sr),
            brown_l: 0.0,
            brown_r: 0.0,
            drops: [Drop::default(); 32],
            drop_cursor: 0,
            drop_rate,
        }
    }

    #[inline]
    pub fn next_stereo(&mut self) -> (f32, f32) {
        match self.kind {
            NoiseKind::Brown => self.brown(false),
            NoiseKind::DeepBrown => self.brown(true),
            NoiseKind::DeepRain | NoiseKind::LightRain => self.rain(),
        }
    }

    #[inline]
    fn brown(&mut self, deep: bool) -> (f32, f32) {
        let wl = self.rng.bipolar();
        let wr = self.rng.bipolar();

        self.brown_l = (self.brown_l + wl * 0.02) / 1.02;
        self.brown_r = (self.brown_r + wr * 0.02) / 1.02;

        let mut l = self.brown_l * 3.4;
        let mut r = self.brown_r * 3.4;

        if deep {
            // Extra-low-passed for weight, then mid/side widened.
            l = self.deep_l.lp(l) * 0.85;
            r = self.deep_r.lp(r) * 0.85;
            let mid = (l + r) * 0.5;
            let side = (l - r) * 0.5 * 1.35;
            l = mid + side;
            r = mid - side;
        }

        let l = self.dc_l.process(l);
        let r = self.dc_r.process(r);
        (l, r)
    }

    #[inline]
    fn rain(&mut self) -> (f32, f32) {
        let (wl, wr) = (self.rng.bipolar(), self.rng.bipolar());
        let (wl2, wr2) = (self.rng.bipolar(), self.rng.bipolar());

        let (mut l, mut r) = match self.kind {
            NoiseKind::DeepRain => {
                let band_l = self.lp1_l.lp(wl) - self.lp2_l.lp(wl);
                let band_r = self.lp1_r.lp(wr) - self.lp2_r.lp(wr);
                let rumble_l = self.lp3_l.lp(wl2);
                let rumble_r = self.lp3_r.lp(wr2);
                (
                    band_l * 0.85 + rumble_l * 0.65,
                    band_r * 0.85 + rumble_r * 0.65,
                )
            }
            NoiseKind::LightRain => {
                let band_l = self.lp1_l.lp(wl) - self.lp2_l.lp(wl);
                let band_r = self.lp1_r.lp(wr) - self.lp2_r.lp(wr);
                let air_l = wl2 - self.lp3_l.lp(wl2);
                let air_r = wr2 - self.lp3_r.lp(wr2);
                (band_l * 0.55 + air_l * 0.12, band_r * 0.55 + air_r * 0.12)
            }
            NoiseKind::Brown | NoiseKind::DeepBrown => unreachable!(),
        };

        if self.rng.unit() < self.drop_rate / self.sr {
            self.spawn_drop();
        }
        for drop in &mut self.drops {
            let (dl, dr) = drop.next();
            l += dl;
            r += dr;
        }

        (self.dc_l.process(l), self.dc_r.process(r))
    }

    fn spawn_drop(&mut self) {
        let (freq_lo, freq_hi, tau_lo, tau_hi, amp_lo, amp_hi) = match self.kind {
            NoiseKind::DeepRain => (380.0, 2_300.0, 0.018, 0.065, 0.035, 0.14),
            NoiseKind::LightRain => (2_000.0, 7_200.0, 0.002, 0.012, 0.012, 0.055),
            NoiseKind::Brown | NoiseKind::DeepBrown => return,
        };

        let Some(slot) = self.free_drop_slot() else {
            return;
        };

        let freq = self.rng.range(freq_lo, freq_hi);
        let tau = self.rng.range(tau_lo, tau_hi);
        let amp = self.rng.range(amp_lo, amp_hi);
        let pan = self.rng.range(-0.85, 0.85);
        let gain_l = ((1.0 - pan) * 0.5).sqrt() * amp;
        let gain_r = ((1.0 + pan) * 0.5).sqrt() * amp;

        self.drops[slot] = Drop {
            active: true,
            phase: 0.0,
            inc: TAU * freq / self.sr,
            amp,
            decay: (-1.0 / (tau * self.sr)).exp(),
            gain_l,
            gain_r,
        };
    }

    fn free_drop_slot(&mut self) -> Option<usize> {
        for offset in 0..self.drops.len() {
            let i = (self.drop_cursor + offset) % self.drops.len();
            if !self.drops[i].active {
                self.drop_cursor = (i + 1) % self.drops.len();
                return Some(i);
            }
        }
        None
    }
}

/// Two sine oscillators, one per ear. The difference between their
/// frequencies is the binaural beat.
pub struct Binaural {
    sr: f32,
    phase_l: f32,
    phase_r: f32,
    freq_l: f32,
    freq_r: f32,
    target_l: f32,
    target_r: f32,
    smooth: f32,
}

impl Binaural {
    pub fn new(sr: f32, band: Band) -> Self {
        let (freq_l, freq_r) = carrier_freqs(band);
        Self {
            sr,
            phase_l: 0.0,
            phase_r: 0.0,
            freq_l,
            freq_r,
            target_l: freq_l,
            target_r: freq_r,
            smooth: 1.0 - (-1.0 / (0.03 * sr)).exp(),
        }
    }

    pub fn set_band(&mut self, band: Band) {
        let (l, r) = carrier_freqs(band);
        self.target_l = l;
        self.target_r = r;
    }

    /// Current target frequencies, exposed for tests.
    #[cfg(test)]
    pub fn target_freqs(&self) -> (f32, f32) {
        (self.target_l, self.target_r)
    }

    #[inline]
    pub fn next(&mut self) -> (f32, f32) {
        self.freq_l += (self.target_l - self.freq_l) * self.smooth;
        self.freq_r += (self.target_r - self.freq_r) * self.smooth;

        self.phase_l += TAU * self.freq_l / self.sr;
        self.phase_r += TAU * self.freq_r / self.sr;
        if self.phase_l >= TAU {
            self.phase_l -= TAU;
        }
        if self.phase_r >= TAU {
            self.phase_r -= TAU;
        }

        (self.phase_l.sin(), self.phase_r.sin())
    }
}

fn carrier_freqs(band: Band) -> (f32, f32) {
    let half = band.beat_hz() / 2.0;
    (CARRIER_HZ - half, CARRIER_HZ + half)
}

/// Apply the soft limiter at the very end of the chain.
#[inline]
pub fn limit(x: f32) -> f32 {
    soft_clip(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_have_expected_beats() {
        assert_eq!(Band::Delta.beat_hz(), 2.5);
        assert_eq!(Band::Theta.beat_hz(), 6.0);
        assert_eq!(Band::Alpha.beat_hz(), 10.0);
        assert_eq!(Band::Beta.beat_hz(), 18.0);
        assert_eq!(Band::Gamma.beat_hz(), 40.0);
    }

    #[test]
    fn band_names_parse() {
        for band in Band::ALL {
            assert_eq!(Band::from_name(band.name()), Some(band));
            assert_eq!(Band::from_name(&band.name().to_uppercase()), Some(band));
        }
        assert_eq!(Band::from_name("nope"), None);
    }

    #[test]
    fn binaural_difference_matches_band() {
        for band in Band::ALL {
            let mut b = Binaural::new(48_000.0, band);
            let _ = b.next();
            let (l, r) = b.target_freqs();
            assert!((l - r).abs() - band.beat_hz() < 0.001);
        }
    }

    #[test]
    fn noise_is_finite_and_sane() {
        let sr = 48_000.0;
        let n = sr as usize;

        for kind in NoiseKind::ALL {
            let mut noise = NoiseGenerator::new(kind, sr, 0xDEAD_BEEF);
            let (mut sum_sq, mut sum, mut peak) = (0.0f64, 0.0f64, 0.0f32);

            for _ in 0..n {
                let (l, r) = noise.next_stereo();
                assert!(l.is_finite(), "{kind:?} produced a non-finite sample");
                assert!(r.is_finite(), "{kind:?} produced a non-finite sample");
                peak = peak.max(l.abs()).max(r.abs());
                sum_sq += (l as f64 * l as f64) + (r as f64 * r as f64);
                sum += (l + r) as f64;
            }

            let rms = (sum_sq / (2.0 * n as f64)).sqrt();
            let dc = sum / (2.0 * n as f64);
            println!("{kind:?}: rms={rms:.3} peak={peak:.3} dc={dc:.4}");
            assert!(peak < 1.5, "{kind:?} peak {peak}");
            assert!(rms > 0.01, "{kind:?} too quiet, rms {rms}");
            assert!(dc.abs() < 0.05, "{kind:?} dc offset {dc}");
        }
    }
}
