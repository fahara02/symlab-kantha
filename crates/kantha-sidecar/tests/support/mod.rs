//! Synthesized voices and dialogues with known turns. No recording is ever used: a voice is a
//! pulse train at its own pitch (with a slow vibrato) through three formant resonators whose
//! frequencies move between vowels, scaled by the voice's vocal-tract length, under a syllable
//! envelope, over a faint noise floor. A seeded generator makes every clip the same each run.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    dead_code,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use std::f64::consts::PI;

use kantha_core::{Label, Segment};

pub const RATE: f64 = 16_000.0;

/// Five vowels' first three formants, in hertz, for a vocal tract of scale 1.
const VOWELS: [[f64; 3]; 5] = [
    [730.0, 1090.0, 2440.0],
    [270.0, 2290.0, 3010.0],
    [300.0, 870.0, 2240.0],
    [530.0, 1840.0, 2480.0],
    [570.0, 840.0, 2410.0],
];

/// A synthetic voice.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    /// Its pitch.
    pub pitch_hz: f64,
    /// Its formants are the vowels' times this.
    pub tract_scale: f64,
    /// How loud, as a peak sample.
    pub loudness: f64,
}

/// Three voices well apart: low, high, and in between with a shorter tract.
pub const VOICES: [Voice; 3] = [
    Voice {
        pitch_hz: 105.0,
        tract_scale: 0.92,
        loudness: 9000.0,
    },
    Voice {
        pitch_hz: 215.0,
        tract_scale: 1.18,
        loudness: 7000.0,
    },
    Voice {
        pitch_hz: 150.0,
        tract_scale: 1.05,
        loudness: 8000.0,
    },
];

/// A small seeded generator (xorshift64*).
pub struct Seeded(u64);

impl Seeded {
    pub fn new(seed: u64) -> Seeded {
        Seeded(seed.max(1))
    }

    /// A number in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d);
        (value >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// A number in `[-1, 1)`.
    pub fn signed(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }
}

/// A two-pole resonator.
struct Resonator {
    a: f64,
    b: f64,
    c: f64,
    y1: f64,
    y2: f64,
}

impl Resonator {
    fn new() -> Resonator {
        Resonator {
            a: 0.0,
            b: 0.0,
            c: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn tune(&mut self, frequency: f64, bandwidth: f64, rate: f64) {
        let radius = (-PI * bandwidth / rate).exp();
        self.c = -radius * radius;
        self.b = 2.0 * radius * (2.0 * PI * frequency / rate).cos();
        self.a = 1.0 - self.b - self.c;
    }

    fn step(&mut self, input: f64) -> f64 {
        let output = self.a * input + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = output;
        output
    }
}

/// `samples` of `voice` speaking, at 16 kHz.
pub fn speak(voice: Voice, samples: usize, random: &mut Seeded) -> Vec<f64> {
    speak_at(voice, samples, RATE, random)
}

/// `samples` of `voice` speaking, at `rate`.
pub fn speak_at(voice: Voice, samples: usize, rate: f64, random: &mut Seeded) -> Vec<f64> {
    let mut resonators = [Resonator::new(), Resonator::new(), Resonator::new()];
    let bandwidths = [80.0, 110.0, 160.0];
    let vowel_samples = (rate * 0.16) as usize;
    let syllable_samples = rate * 0.21;
    let mut phase = 0.0;
    let mut raw = Vec::with_capacity(samples);
    for n in 0..samples {
        if n % vowel_samples == 0 {
            let vowel = VOWELS[(random.unit() * VOWELS.len() as f64) as usize % VOWELS.len()];
            for ((resonator, formant), bandwidth) in
                resonators.iter_mut().zip(vowel).zip(bandwidths)
            {
                resonator.tune(formant * voice.tract_scale, bandwidth, rate);
            }
        }
        let time = n as f64 / rate;
        let pitch = voice.pitch_hz * (1.0 + 0.02 * (2.0 * PI * 5.0 * time).sin());
        phase += pitch / rate;
        let pulse = if phase >= 1.0 {
            phase -= 1.0;
            1.0
        } else {
            0.0
        };
        let mut sound = pulse + 0.02 * random.signed();
        for resonator in &mut resonators {
            sound = resonator.step(sound);
        }
        let envelope = 0.65 + 0.35 * (PI * (n as f64 % syllable_samples) / syllable_samples).sin();
        raw.push(sound * envelope);
    }
    let peak = raw
        .iter()
        .fold(0.0_f64, |most, value| most.max(value.abs()))
        .max(1e-9);
    raw.iter()
        .map(|value| value / peak * voice.loudness)
        .collect()
}

/// One turn of a script: who speaks, for how many seconds, and the silence after it.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub voice: usize,
    pub seconds: f64,
    pub pause: f64,
}

/// A dialogue at 16 kHz: its samples and its reference turns (speakers named `v0`, `v1`, …).
pub fn dialogue(lines: &[Line], seed: u64) -> (Vec<i16>, Vec<Segment>) {
    dialogue_at(lines, seed, RATE)
}

/// A dialogue at `rate`, its reference turns in samples at that rate.
pub fn dialogue_at(lines: &[Line], seed: u64, rate: f64) -> (Vec<i16>, Vec<Segment>) {
    let mut random = Seeded::new(seed);
    let mut sound: Vec<f64> = Vec::new();
    let mut reference = Vec::new();
    let lead = (rate * 0.3) as usize;
    sound.extend(std::iter::repeat_n(0.0, lead));
    for line in lines {
        let start = sound.len();
        let length = (line.seconds * rate) as usize;
        sound.extend(speak_at(VOICES[line.voice], length, rate, &mut random));
        reference.push(Segment {
            start: start as u64,
            end: (start + length) as u64,
            speaker: Label::new(&format!("v{}", line.voice)).unwrap(),
        });
        sound.extend(std::iter::repeat_n(0.0, (line.pause * rate) as usize));
    }
    sound.extend(std::iter::repeat_n(0.0, lead));
    let pcm = sound
        .iter()
        .map(|value| (value + 20.0 * random.signed()).clamp(-32768.0, 32767.0) as i16)
        .collect();
    (pcm, reference)
}

/// A two-speaker interview of about 28 seconds: some turns with a pause between, some that
/// follow at once.
pub fn interview() -> Vec<Line> {
    let plan = [
        (0, 2.4, 0.4),
        (1, 3.1, 0.0),
        (0, 1.8, 0.6),
        (1, 2.6, 0.3),
        (0, 3.4, 0.0),
        (1, 1.6, 0.5),
        (0, 2.2, 0.0),
        (1, 3.0, 0.4),
        (0, 1.9, 0.3),
        (1, 2.5, 0.0),
    ];
    lines(&plan)
}

/// A three-speaker meeting of about 27 seconds.
pub fn meeting() -> Vec<Line> {
    let plan = [
        (0, 2.5, 0.4),
        (1, 2.2, 0.0),
        (2, 2.8, 0.5),
        (0, 1.7, 0.3),
        (2, 2.4, 0.0),
        (1, 3.0, 0.4),
        (0, 2.1, 0.0),
        (2, 1.9, 0.5),
        (1, 2.6, 0.3),
        (0, 2.3, 0.0),
    ];
    lines(&plan)
}

fn lines(plan: &[(usize, f64, f64)]) -> Vec<Line> {
    plan.iter()
        .map(|&(voice, seconds, pause)| Line {
            voice,
            seconds,
            pause,
        })
        .collect()
}

/// `pcm` at 16 kHz converted to `rate` in floating point, the slow and careful way (a windowed
/// sinc of 32 samples each side, cut a little under the lower rate's half): what another
/// recorder at that rate would have made of the same sound, to test the backend's own
/// whole-number resampler against.
pub fn converted(pcm: &[i16], rate: f64) -> Vec<i16> {
    let ratio = rate / RATE;
    let cutoff = 0.5 * ratio.min(1.0) * 0.95;
    let half = 32.0 / ratio.min(1.0);
    let samples = (pcm.len() as f64 * ratio) as usize;
    (0..samples)
        .map(|output| {
            let at = output as f64 / ratio;
            let first = (at - half).ceil().max(0.0) as usize;
            let last = ((at + half).floor() as usize).min(pcm.len() - 1);
            let mut sum = 0.0;
            for (input, sample) in pcm.iter().enumerate().take(last + 1).skip(first) {
                let distance = at - input as f64;
                let x = 2.0 * cutoff * distance;
                let sinc = if x == 0.0 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                let window = 0.5 + 0.5 * (PI * distance / half).cos();
                sum += f64::from(*sample) * 2.0 * cutoff * sinc * window;
            }
            sum.round().clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}
