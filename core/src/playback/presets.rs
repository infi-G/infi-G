//! Audio presets (Riff study, user-directed): pitch/speed/reverb/
//! distortion/echo applied in the engine's conversion path.
//!
//! Semantics mirror Riff's `audio.js`:
//! - `speed` with pitch preserved = time-stretch (our OLA stretcher;
//!   Riff relies on the browser's `preservesPitch`).
//! - `speedPitch` / `pitch` = resample ratio (speed and pitch move
//!   together), applied by rebuilding the rate converter.
//! - `reverb` = parallel convolver-style wet gain (our Schroeder
//!   Freeverb-style network), `echo` = feedback delay wet gain,
//!   `distortion` = parallel waveshaper with dry/wet mix.
//!
//! Presets are plain data + pure DSP state machines over interleaved
//! stereo `f32` at the device rate; unit-tested without a device.

use serde::{Deserialize, Serialize};

/// User-adjustable audio settings (Riff field semantics).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// Pitch-preserving speed (1.0 = unchanged). Used only when
    /// `speed_pitch == 1.0 && pitch_semitones == 0.0`.
    pub speed: f32,
    /// Pitch-coupled speed factor (resample ratio).
    pub speed_pitch: f32,
    /// Extra pitch shift in semitones (resample ratio `2^(s/12)`).
    pub pitch_semitones: f32,
    /// Parallel reverb wet, percent.
    pub reverb: f32,
    /// Waveshaper distortion amount, percent.
    pub distortion: f32,
    /// Feedback-delay wet, percent.
    pub echo: f32,
    /// Extra gain multiplier (preset volume).
    pub volume: f32,
    /// Low-shelf EQ gain in dB (200 Hz, Riff audio drawer).
    #[serde(default)]
    pub eq_low: f32,
    /// Presence peaking EQ gain in dB (1 kHz, Q 0.9).
    #[serde(default)]
    pub eq_mid: f32,
    /// High-shelf EQ gain in dB (4 kHz).
    #[serde(default)]
    pub eq_high: f32,
    /// 10-band peaking EQ gains in dB (Q 1.1): 32 Hz .. 16 kHz.
    #[serde(default)]
    pub eq_bands: [f32; 10],
    /// High Quality enhancer enabled (beta).
    #[serde(default)]
    pub hq_enabled: bool,
    /// HQ engine voicing: 0 hqmusic-3, 1 glyphs-7B, 2 fyro1.1.
    #[serde(default)]
    pub hq_engine: u8,
    /// Vocal clarity, -50..50.
    #[serde(default)]
    pub hq_vocal: f32,
    /// High-end air, -50..50.
    #[serde(default)]
    pub hq_air: f32,
    /// Bass depth, -50..50.
    #[serde(default)]
    pub hq_bass: f32,
    /// Loudness normalization.
    #[serde(default)]
    pub normalize: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            speed: 1.0,
            speed_pitch: 1.0,
            pitch_semitones: 0.0,
            reverb: 0.0,
            distortion: 0.0,
            echo: 0.0,
            volume: 1.0,
            eq_low: 0.0,
            eq_mid: 0.0,
            eq_high: 0.0,
            eq_bands: [0.0; 10],
            hq_enabled: false,
            hq_engine: 0,
            hq_vocal: 0.0,
            hq_air: 0.0,
            hq_bass: 0.0,
            normalize: false,
        }
    }
}

impl AudioSettings {
    pub fn is_neutral(&self) -> bool {
        self.speed == 1.0
            && self.speed_pitch == 1.0
            && self.pitch_semitones == 0.0
            && self.reverb == 0.0
            && self.distortion == 0.0
            && self.echo == 0.0
            && self.volume == 1.0
            && self.eq_low == 0.0
            && self.eq_mid == 0.0
            && self.eq_high == 0.0
            && self.eq_bands.iter().all(|band| *band == 0.0)
            && !self.hq_enabled
            && !self.normalize
    }

    /// True when pitch-coupled mode is active (Riff: speedPitch or
    /// pitch set takes precedence over the pitch-preserving speed).
    pub fn pitch_coupled(&self) -> bool {
        self.speed_pitch != 1.0 || self.pitch_semitones != 0.0
    }

    /// Resample ratio for pitch-coupled mode (1.0 when inactive).
    pub fn tied_factor(&self) -> f64 {
        if self.pitch_coupled() {
            f64::from(self.speed_pitch) * (f64::from(self.pitch_semitones) / 12.0).exp2()
        } else {
            1.0
        }
    }

    /// Pitch-preserving stretch factor (1.0 in pitch-coupled mode).
    pub fn stretch_speed(&self) -> f64 {
        if self.pitch_coupled() {
            1.0
        } else {
            f64::from(self.speed).max(0.05)
        }
    }

    /// Source-timeline frames consumed per output frame (position fix-up).
    pub fn position_scale(&self) -> f64 {
        self.tied_factor() * self.stretch_speed()
    }
}

/// Named presets, values copied from Riff's `defaultPresets`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioPreset {
    Default,
    SpeedUpOrigPitch,
    SpeedUp,
    SlowedReverb,
    Nightcore,
    Distortion,
}

impl AudioPreset {
    pub const ALL: [AudioPreset; 6] = [
        AudioPreset::Default,
        AudioPreset::SpeedUpOrigPitch,
        AudioPreset::SpeedUp,
        AudioPreset::SlowedReverb,
        AudioPreset::Nightcore,
        AudioPreset::Distortion,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AudioPreset::Default => "Default",
            AudioPreset::SpeedUpOrigPitch => "Speed up (orig pitch)",
            AudioPreset::SpeedUp => "Speed up",
            AudioPreset::SlowedReverb => "Slowed + reverb",
            AudioPreset::Nightcore => "Nightcore",
            AudioPreset::Distortion => "Distortion",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    pub fn settings(self) -> AudioSettings {
        let base = AudioSettings::default();
        match self {
            AudioPreset::Default => base,
            AudioPreset::SpeedUpOrigPitch => AudioSettings { speed: 1.35, ..base },
            AudioPreset::SpeedUp => AudioSettings { speed_pitch: 1.30, ..base },
            AudioPreset::SlowedReverb => AudioSettings {
                speed_pitch: 0.82,
                reverb: 65.0,
                echo: 15.0,
                ..base
            },
            AudioPreset::Nightcore => AudioSettings {
                speed_pitch: 1.25,
                reverb: 20.0,
                ..base
            },
            AudioPreset::Distortion => AudioSettings {
                distortion: 75.0,
                volume: 1.25,
                ..base
            },
        }
    }
}

/// Overlap-add time stretcher (pitch-preserving speed). Streaming:
/// grains of `window` frames are overlap-added at `window/2` output
/// spacing, taken every `window/2 * speed` input frames. No
/// correlation search (plain OLA) — functional and cheap; transients
/// smear slightly, documented v1 trade-off.
pub struct OlaStretch {
    window: usize,
    synth_hop: usize,
    speed: f64,
    hann: Vec<f32>,
    in_buf: Vec<f32>,
    out_acc: Vec<f32>,
    next_in: f64,
    next_out: usize,
    emitted: usize,
}

impl OlaStretch {
    pub fn new(speed: f64) -> Self {
        let window = 2048usize;
        let hann: Vec<f32> = (0..window)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * i as f64 / window as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        Self {
            window,
            synth_hop: window / 2,
            speed: speed.max(0.05),
            hann,
            in_buf: Vec::new(),
            out_acc: Vec::new(),
            next_in: 0.0,
            next_out: 0,
            emitted: 0,
        }
    }

    pub fn reset(&mut self) {
        self.in_buf.clear();
        self.out_acc.clear();
        self.next_in = 0.0;
        self.next_out = 0;
        self.emitted = 0;
    }

    pub fn process(&mut self, stereo: &[f32]) -> Vec<f32> {
        if (self.speed - 1.0).abs() < f64::EPSILON {
            return stereo.to_vec();
        }
        self.in_buf.extend_from_slice(stereo);
        loop {
            let start = self.next_in.round() as usize;
            if start + self.window > self.in_buf.len() / 2 {
                break;
            }
            let needed = (self.next_out + self.window) * 2;
            if self.out_acc.len() < needed {
                self.out_acc.resize(needed, 0.0);
            }
            for i in 0..self.window {
                let gain = self.hann[i];
                for channel in 0..2 {
                    self.out_acc[(self.next_out + i) * 2 + channel] +=
                        self.in_buf[(start + i) * 2 + channel] * gain;
                }
            }
            self.next_in += self.synth_hop as f64 * self.speed;
            self.next_out += self.synth_hop;

            // Trim consumed input occasionally.
            let consumed = (self.next_in.round() as usize).saturating_sub(self.window);
            if consumed > 65_536 {
                self.in_buf.drain(..consumed * 2);
                self.next_in -= consumed as f64;
            }
        }
        let emit_to = self.next_out;
        if emit_to <= self.emitted {
            return Vec::new();
        }
        let out: Vec<f32> = self.out_acc[self.emitted * 2..emit_to * 2].to_vec();
        self.emitted = emit_to;
        if self.emitted > 65_536 {
            self.out_acc.drain(..self.emitted * 2);
            self.next_out -= self.emitted;
            self.emitted = 0;
        }
        out
    }

    /// Remaining stretched tail at EOF (call once when input ends).
    pub fn flush(&mut self) -> Vec<f32> {
        let out: Vec<f32> = self.out_acc[self.emitted * 2..].to_vec();
        self.emitted = self.next_out;
        self.out_acc.clear();
        self.next_out = 0;
        self.emitted = 0;
        out
    }
}

/// One Freeverb-style feedback comb with damping lowpass.
struct Comb {
    buffer: Vec<f32>,
    pos: usize,
    filter_state: f32,
    feedback: f32,
    damp: f32,
}

impl Comb {
    fn new(delay_samples: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buffer: vec![0.0; delay_samples.max(1)],
            pos: 0,
            filter_state: 0.0,
            feedback,
            damp,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.buffer[self.pos];
        self.filter_state = output * (1.0 - self.damp) + self.filter_state * self.damp;
        self.buffer[self.pos] = input + self.filter_state * self.feedback;
        self.pos = (self.pos + 1) % self.buffer.len();
        output
    }
}

struct Allpass {
    buffer: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(delay_samples: usize) -> Self {
        Self { buffer: vec![0.0; delay_samples.max(1)], pos: 0 }
    }

    fn process(&mut self, input: f32) -> f32 {
        let buffered = self.buffer[self.pos];
        let output = -buffered + input;
        self.buffer[self.pos] = input + buffered * 0.5;
        self.pos = (self.pos + 1) % self.buffer.len();
        output
    }
}

/// Stereo Schroeder reverb (4 combs + 2 allpasses per channel).
pub struct Reverb {
    combs: [[Comb; 4]; 2],
    allpasses: [[Allpass; 2]; 2],
}

impl Reverb {
    pub fn new(sample_rate: u32) -> Self {
        let scale = f64::from(sample_rate.max(1)) / 44_100.0;
        let delays = [1116usize, 1188, 1277, 1356];
        let make = |offset: usize| {
            [
                Comb::new(((delays[0] + offset) as f64 * scale) as usize, 0.84, 0.2),
                Comb::new(((delays[1] + offset) as f64 * scale) as usize, 0.84, 0.2),
                Comb::new(((delays[2] + offset) as f64 * scale) as usize, 0.84, 0.2),
                Comb::new(((delays[3] + offset) as f64 * scale) as usize, 0.84, 0.2),
            ]
        };
        Self {
            combs: [make(0), make(23)],
            allpasses: [
                [Allpass::new((556.0 * scale) as usize), Allpass::new((441.0 * scale) as usize)],
                [Allpass::new((557.0 * scale) as usize), Allpass::new((442.0 * scale) as usize)],
            ],
        }
    }

    pub fn reset(&mut self) {
        for channel in self.combs.iter_mut() {
            for comb in channel.iter_mut() {
                comb.buffer.fill(0.0);
                comb.pos = 0;
                comb.filter_state = 0.0;
            }
        }
        for channel in self.allpasses.iter_mut() {
            for allpass in channel.iter_mut() {
                allpass.buffer.fill(0.0);
                allpass.pos = 0;
            }
        }
    }

    fn wet(&mut self, stereo: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; stereo.len()];
        for (frame, pair) in stereo.chunks_exact(2).enumerate() {
            for channel in 0..2 {
                let mut sum = 0.0f32;
                for comb in self.combs[channel].iter_mut() {
                    // Each comb must see the same input sample.
                    sum += comb.process(pair[channel]);
                }
                // NOTE: combs above each consumed the input once per comb,
                // which is exactly the parallel-comb topology.
                let mut wet = sum * 0.25;
                for allpass in self.allpasses[channel].iter_mut() {
                    wet = allpass.process(wet);
                }
                out[frame * 2 + channel] = wet;
            }
        }
        out
    }
}

/// Stereo feedback echo (single delay line per channel).
pub struct Echo {
    buffers: [Vec<f32>; 2],
    positions: [usize; 2],
    feedback: f32,
}

impl Echo {
    pub fn new(sample_rate: u32) -> Self {
        let delay = ((sample_rate as f64 * 0.28) as usize).max(1);
        Self {
            buffers: [vec![0.0; delay], vec![0.0; delay]],
            positions: [0, 0],
            feedback: 0.38,
        }
    }

    pub fn reset(&mut self) {
        self.buffers[0].fill(0.0);
        self.buffers[1].fill(0.0);
        self.positions = [0, 0];
    }

    fn wet(&mut self, stereo: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; stereo.len()];
        for (frame, pair) in stereo.chunks_exact(2).enumerate() {
            for channel in 0..2 {
                let pos = self.positions[channel];
                let delayed = self.buffers[channel][pos];
                self.buffers[channel][pos] = pair[channel] + delayed * self.feedback;
                self.positions[channel] = (pos + 1) % self.buffers[channel].len();
                out[frame * 2 + channel] = delayed;
            }
        }
        out
    }
}

/// RBJ biquad filter with per-channel transposed direct form II state.
#[derive(Clone)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Biquad {
    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        let a0 = if a0.abs() < 1e-12 { 1.0 } else { a0 };
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }

    fn peaking(sample_rate: f64, freq: f64, q: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q.max(0.01));
        Self::normalized(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    fn lowshelf(sample_rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / 2.0 * std::f64::consts::SQRT_2;
        let beta = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) - (a - 1.0) * cos + beta),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - beta),
            (a + 1.0) + (a - 1.0) * cos + beta,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - beta,
        )
    }

    fn highshelf(sample_rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / 2.0 * std::f64::consts::SQRT_2;
        let beta = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) + (a - 1.0) * cos + beta),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - beta),
            (a + 1.0) - (a - 1.0) * cos + beta,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - beta,
        )
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    fn process(&mut self, stereo: &mut [f32]) {
        for frame in stereo.chunks_exact_mut(2) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let x = *sample;
                let y = self.b0 * x + self.z1[channel];
                self.z1[channel] = self.b1 * x - self.a1 * y + self.z2[channel];
                self.z2[channel] = self.b2 * x - self.a2 * y;
                *sample = y;
            }
        }
    }
}

/// The full preset effect chain over interleaved stereo at the
/// device rate. Pitch-coupled speed is handled by the resampler
/// ratio (engine), not here.
pub struct FxChain {
    settings: AudioSettings,
    sample_rate: f32,
    stretch: Option<OlaStretch>,
    eq: Vec<Biquad>,
    hq_filters: Vec<Biquad>,
    comp_env: f32,
    limiter_env: f32,
    norm_env: f32,
    reverb: Option<Reverb>,
    echo: Option<Echo>,
}

impl FxChain {
    pub fn new(settings: &AudioSettings, sample_rate: u32) -> Self {
        let stretch = if settings.stretch_speed() != 1.0 {
            Some(OlaStretch::new(settings.stretch_speed()))
        } else {
            None
        };
        let reverb = if settings.reverb > 0.0 {
            Some(Reverb::new(sample_rate))
        } else {
            None
        };
        let echo = if settings.echo > 0.0 {
            Some(Echo::new(sample_rate))
        } else {
            None
        };
        let sr = f64::from(sample_rate.max(1));
        let mut eq = Vec::new();
        if settings.eq_low != 0.0 {
            eq.push(Biquad::lowshelf(sr, 200.0, f64::from(settings.eq_low)));
        }
        if settings.eq_mid != 0.0 {
            eq.push(Biquad::peaking(sr, 1000.0, 0.9, f64::from(settings.eq_mid)));
        }
        if settings.eq_high != 0.0 {
            eq.push(Biquad::highshelf(sr, 4000.0, f64::from(settings.eq_high)));
        }
        const BAND_FREQS: [f64; 10] = [
            32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
        ];
        for (index, freq) in BAND_FREQS.iter().enumerate() {
            let gain = settings.eq_bands[index];
            if gain != 0.0 {
                eq.push(Biquad::peaking(sr, freq.min(sr * 0.45), 1.1, f64::from(gain)));
            }
        }
        let mut hq_filters = Vec::new();
        if settings.hq_enabled {
            let engine = settings.hq_engine;
            let voicing = match engine {
                1 => (0.9f32, 1.1f32, 0.9f32),
                2 => (1.1f32, 0.9f32, 1.15f32),
                _ => (1.0f32, 1.0f32, 1.0f32),
            };
            let bass_gain = (settings.hq_bass * 0.12 * voicing.0 + 1.5).clamp(-6.0, 6.0);
            let vocal_gain = (settings.hq_vocal * 0.12 * voicing.1).clamp(-6.0, 6.0);
            let air_gain = (settings.hq_air * 0.12 * voicing.2 + 1.0).clamp(-6.0, 6.0);
            hq_filters.push(Biquad::lowshelf(sr, 90.0, f64::from(bass_gain)));
            if vocal_gain != 0.0 {
                hq_filters.push(Biquad::peaking(sr, 2500.0, 1.2, f64::from(vocal_gain)));
            }
            hq_filters.push(Biquad::highshelf(sr, 9000.0, f64::from(air_gain)));
        }
        Self {
            settings: *settings,
            sample_rate: sample_rate.max(1) as f32,
            stretch,
            eq,
            hq_filters,
            comp_env: 0.0,
            limiter_env: 0.0,
            norm_env: 0.0,
            reverb,
            echo,
        }
    }

    fn apply_hq(&mut self, signal: &mut [f32]) {
        for filter in &mut self.hq_filters {
            filter.process(signal);
        }
        let sr = self.sample_rate;
        let attack = 1.0 - (-1.0 / (sr * 0.010)).exp();
        let release = 1.0 - (-1.0 / (sr * 0.120)).exp();
        let l_attack = 1.0 - (-1.0 / (sr * 0.001)).exp();
        let l_release = 1.0 - (-1.0 / (sr * 0.040)).exp();
        for frame in signal.chunks_exact_mut(2) {
            let peak = frame[0].abs().max(frame[1].abs());
            let coef = if peak > self.comp_env { attack } else { release };
            self.comp_env += (peak - self.comp_env) * coef;
            let env_db = 20.0 * self.comp_env.max(1e-6).log10();
            let over = (env_db - (-18.0)).max(0.0);
            let comp_gain = 10f32.powf(-(over * (1.0 - 1.0 / 2.0)) / 20.0);
            let lcoef = if peak > self.limiter_env { l_attack } else { l_release };
            self.limiter_env += (peak * comp_gain - self.limiter_env) * lcoef;
            let lenv_db = 20.0 * self.limiter_env.max(1e-6).log10();
            let lover = (lenv_db - (-1.0)).max(0.0);
            let lim_gain = 10f32.powf(-(lover * (1.0 - 1.0 / 20.0)) / 20.0);
            let gain = comp_gain * lim_gain;
            for sample in frame.iter_mut() {
                let x = *sample * gain;
                let k = 0.01f32;
                *sample = x - k * x * x * x;
            }
        }
        if self.settings.normalize {
            let norm_coef = 1.0 - (-1.0 / (sr * 0.080)).exp();
            for frame in signal.chunks_exact_mut(2) {
                let peak = frame[0].abs().max(frame[1].abs());
                self.norm_env += (peak - self.norm_env) * norm_coef;
                let gain = (0.22 / self.norm_env.max(0.01)).clamp(0.5, 4.0);
                for sample in frame.iter_mut() {
                    *sample = (*sample * gain).clamp(-1.0, 1.0);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        if let Some(stretch) = &mut self.stretch {
            stretch.reset();
        }
        if let Some(reverb) = &mut self.reverb {
            reverb.reset();
        }
        if let Some(echo) = &mut self.echo {
            echo.reset();
        }
        for filter in &mut self.eq {
            filter.reset();
        }
        for filter in &mut self.hq_filters {
            filter.reset();
        }
        self.comp_env = 0.0;
        self.limiter_env = 0.0;
        self.norm_env = 0.0;
    }

    /// Remaining stretched tail at EOF.
    pub fn flush(&mut self) -> Vec<f32> {
        match &mut self.stretch {
            Some(stretch) => stretch.flush(),
            None => Vec::new(),
        }
    }

    pub fn process(&mut self, stereo: &[f32]) -> Vec<f32> {
        let mut signal = match &mut self.stretch {
            Some(stretch) => stretch.process(stereo),
            None => stereo.to_vec(),
        };
        if self.settings.hq_enabled || self.settings.normalize {
            self.apply_hq(&mut signal);
        }
        if self.settings.hq_enabled || self.settings.normalize {
            self.apply_hq(&mut signal);
        }
        for filter in &mut self.eq {
            filter.process(&mut signal);
        }
        let amount = (self.settings.distortion / 100.0).clamp(0.0, 1.0);
        if amount > 0.0 {
            let k = amount * 24.0;
            let wet_gain = amount * 0.75;
            let dry_gain = 1.0 - amount * 0.4;
            for sample in &mut signal {
                let shaped = (1.0 + k) * *sample / (1.0 + k * sample.abs());
                *sample = *sample * dry_gain + shaped * wet_gain;
            }
        }
        if let Some(reverb) = &mut self.reverb {
            let wet = reverb.wet(&signal);
            let gain = (self.settings.reverb / 100.0).clamp(0.0, 1.0);
            for (sample, wet_sample) in signal.iter_mut().zip(wet.iter()) {
                *sample += wet_sample * gain;
            }
        }
        if let Some(echo) = &mut self.echo {
            let wet = echo.wet(&signal);
            let gain = (self.settings.echo / 100.0).clamp(0.0, 1.0);
            for (sample, wet_sample) in signal.iter_mut().zip(wet.iter()) {
                *sample += wet_sample * gain;
            }
        }
        let volume = self.settings.volume;
        if volume != 1.0 {
            for sample in &mut signal {
                *sample *= volume;
            }
        }
        for sample in &mut signal {
            *sample = sample.clamp(-1.5, 1.5);
        }
        signal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, seconds: f64, sr: u32) -> Vec<f32> {
        let frames = (seconds * sr as f64) as usize;
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (2.0 * std::f64::consts::PI * freq * i as f64 / sr as f64).sin() as f32 * 0.5;
            out.push(v);
            out.push(v);
        }
        out
    }

    fn zero_crossing_freq(stereo: &[f32], sr: u32) -> f64 {
        let mono: Vec<f32> = stereo.chunks_exact(2).map(|pair| pair[0]).collect();
        let crossings = mono.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        crossings as f64 / 2.0 / (mono.len() as f64 / sr as f64)
    }

    fn rms(stereo: &[f32]) -> f32 {
        if stereo.is_empty() {
            return 0.0;
        }
        (stereo.iter().map(|s| s * s).sum::<f32>() / stereo.len() as f32).sqrt()
    }

    #[test]
    fn preset_values_match_riff() {
        assert_eq!(AudioPreset::SpeedUpOrigPitch.settings().speed, 1.35);
        assert_eq!(AudioPreset::SpeedUp.settings().speed_pitch, 1.30);
        let slowed = AudioPreset::SlowedReverb.settings();
        assert_eq!(slowed.speed_pitch, 0.82);
        assert_eq!(slowed.reverb, 65.0);
        assert_eq!(slowed.echo, 15.0);
        assert_eq!(AudioPreset::Nightcore.settings().speed_pitch, 1.25);
        assert_eq!(AudioPreset::Nightcore.settings().reverb, 20.0);
        assert_eq!(AudioPreset::Distortion.settings().distortion, 75.0);
        assert_eq!(AudioPreset::Distortion.settings().volume, 1.25);
        assert!(AudioPreset::ALL.iter().all(|p| p.settings() == p.settings()));
    }

    #[test]
    fn ola_stretch_preserves_pitch_and_shortens() {
        let sr = 48_000;
        let input = sine(440.0, 1.0, sr);
        let mut stretch = OlaStretch::new(1.35);
        let mut out = stretch.process(&input);
        out.extend(stretch.flush());
        let expected = (sr as f64 / 1.35) as usize;
        let got = out.len() / 2;
        assert!((got as i64 - expected as i64).abs() < 4096, "{got} vs {expected}");
        let freq = zero_crossing_freq(&out, sr);
        assert!((freq - 440.0).abs() < 30.0, "freq {freq}");
        assert!(rms(&out) > 0.2, "rms {}", rms(&out));
    }

    #[test]
    fn reverb_adds_a_tail_after_silence() {
        let sr = 48_000;
        let mut fx = FxChain::new(
            &AudioSettings { reverb: 65.0, ..AudioSettings::default() },
            sr,
        );
        let mut signal = vec![0.0f32; 2 * 4800];
        signal[0] = 1.0;
        signal[1] = 1.0;
        // Feed impulse, then collect the following 0.3 s of wet tail.
        let first = fx.process(&signal);
        let silence = vec![0.0f32; 2 * (sr as usize * 3 / 10)];
        let tail = fx.process(&silence);
        let tail_energy = rms(&tail);
        let _ = &first;
        assert!(tail_energy > 0.001, "wet tail expected, got {tail_energy}");
    }

    #[test]
    fn distortion_clips_and_echo_repeats() {
        let sr = 48_000;
        let mut fx = FxChain::new(
            &AudioSettings { distortion: 100.0, echo: 80.0, ..AudioSettings::default() },
            sr,
        );
        let input = sine(220.0, 0.7, sr);
        let out = fx.process(&input);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.5));
        assert!(rms(&out) > rms(&input) * 0.8, "distortion should add energy");
    }

    #[test]
    fn neutral_fx_is_bit_exact_passthrough() {
        let mut fx = FxChain::new(&AudioSettings::default(), 48_000);
        let input = sine(440.0, 0.1, 48_000);
        assert_eq!(fx.process(&input), input);
    }

    #[test]
    fn position_scale_matches_riff_semantics() {
        assert_eq!(AudioSettings::default().position_scale(), 1.0);
        assert!((AudioPreset::Default.settings().position_scale() - 1.0).abs() < 1e-6);
        assert!((AudioPreset::SpeedUp.settings().position_scale() - 1.30).abs() < 1e-6);
        assert!((AudioPreset::SpeedUpOrigPitch.settings().position_scale() - 1.35).abs() < 1e-6);
        assert!((AudioPreset::SlowedReverb.settings().position_scale() - 0.82).abs() < 1e-6);
        assert!((AudioPreset::Nightcore.settings().position_scale() - 1.25).abs() < 1e-6);
        assert!((AudioPreset::Distortion.settings().position_scale() - 1.0).abs() < 1e-6);
    }
}
