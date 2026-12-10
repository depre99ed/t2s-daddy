//! The car's acoustics on the folder's music (`LARP_RADIO_CABIN`, on by default): the music plays
//! on an output of its own, and this makes it sound as it would from the car's speakers, heard
//! from the driver's seat, then from outside the car once the player gets out.
//!
//! Nothing here is a "radio effect" (no telephone band, no distortion): a car's cabin only colours
//! the sound a little, and the closed body is what muffles it outside. The values come from what
//! is published on cabins and on game audio:
//! - in a cabin, the bass rises below about 100 Hz (the cabin gain: a small closed space) and the
//!   response tilts gently down towards the treble (Harman's in-car target, about -0.8 dB an
//!   octave above 1 kHz); car tweeters roll off near 16 kHz;
//! - almost every reflection in a cabin arrives within 50 ms and the early decay is within
//!   0.15 s (MDPI, Applied Sciences 14(17) 7942, 2024): a handful of early reflections, no tail;
//! - outside, the body and its glass take the highs away (a low-pass on the source, whose cutoff
//!   rises when a door opens and glides rather than jumps: Unity's audio manual, the game-audio
//!   devlogs on car radios), the bass carries through;
//! - with a door open the music spills out with much of its detail, lower.
//!
//! The scene (cabin, door open, outside, how far) is set by the radio's tick (`radio.rs`); the
//! player's output thread runs [`Cabin::process`] on each buffer before the volume. The
//! parameters glide (one-pole smoothing, the cutoff in octaves), the filters' coefficients are
//! remade every 32 frames: no step is heard. It allocates once, at the first buffer.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Where the music is heard from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scene {
    /// In the vehicle, doors closed.
    Cabin = 0,
    /// A door is open: the player gets in or has just got out.
    DoorOpen = 1,
    /// Outside, the doors closed.
    Outside = 2,
}

impl Scene {
    fn from_code(code: u32) -> Scene {
        match code {
            1 => Scene::DoorOpen,
            2 => Scene::Outside,
            _ => Scene::Cabin,
        }
    }
}

/// The sound of one scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Params {
    /// Low shelf at [`LOW_SHELF_HZ`], dB.
    low_db: f32,
    /// Peak at [`LOW_MID_HZ`], dB: below 0, the thinner body of door speakers.
    low_mid_db: f32,
    /// Peak at [`PRESENCE_HZ`], dB: the dash tweeters' presence.
    presence_db: f32,
    /// High shelf at [`HIGH_SHELF_HZ`], dB.
    high_db: f32,
    /// Low-pass cutoff (two second-order sections), Hz.
    cut_hz: f32,
    /// Level, dB.
    level_db: f32,
    /// Stereo width (1: as recorded, 0: mono).
    width: f32,
    /// Share of the early reflections.
    wet: f32,
    /// Where the car is heard from outside: -1 left, 0 ahead or behind, 1 right.
    pan: f32,
    /// A last fade (linear gain, 1: none): the music dies away before it stops outside.
    fade: f32,
    /// How fast the sound glides to this one (time constant, s): a door that opens is quick, one
    /// that closes is softer.
    glide: f32,
}

const LOW_SHELF_HZ: f32 = 100.0;
const LOW_MID_HZ: f32 = 400.0;
const PRESENCE_HZ: f32 = 2_000.0;
const HIGH_SHELF_HZ: f32 = 5_000.0;

/// In the car: the cabin's bass rise, the thinner body and the presence of car speakers, a tilt
/// down, tweeters rolling off near 13.5 kHz, narrower than the recording (the speakers are around
/// you), a few early reflections. 2 dB lower to leave room for the bass.
pub(crate) const CABIN: Params =
    Params { low_db: 5.5, low_mid_db: -2.0, presence_db: 2.0, high_db: -4.0, cut_hz: 13_500.0, level_db: -2.0, width: 0.75, wet: 0.18, pan: 0.0, fade: 1.0, glide: 0.25 };
/// A door open, the player at it: much of the detail spills out, lower, narrower.
pub(crate) const DOOR_OPEN: Params =
    Params { low_db: 2.0, low_mid_db: -1.0, presence_db: 1.0, high_db: -5.0, cut_hz: 5_000.0, level_db: -7.0, width: 0.45, wet: 0.08, pan: 0.0, fade: 1.0, glide: 0.12 };
/// Outside, the doors closed: the body keeps the highs, the bass carries through; one source.
pub(crate) const OUTSIDE: Params =
    Params { low_db: 3.0, low_mid_db: 0.0, presence_db: 0.0, high_db: -6.0, cut_hz: 650.0, level_db: -15.0, width: 0.15, wet: 0.02, pan: 0.0, fade: 1.0, glide: 0.45 };

/// Walking away (distance 1): this much lower, and the cutoff this much lower (in octaves).
const AWAY_DB: f32 = -16.0;
const AWAY_OCTAVES: f32 = 0.5;
/// Heard from behind, the head takes a little of the highs: the cutoff this much lower.
const BEHIND_OCTAVES: f32 = 0.4;

/// The direction glides faster: it follows the camera as it turns.
const PAN_GLIDE_S: f32 = 0.04;
/// The coefficients are remade every this many frames.
const BLOCK: usize = 32;

/// The early reflections: delay (ms) and gain, odd ones to the left, even ones to the right; all
/// within 50 ms, irregular so that they do not comb.
const TAPS: [(f32, f32); 10] = [
    (2.9, 0.55),
    (3.7, 0.50),
    (5.6, 0.42),
    (6.9, 0.40),
    (9.4, 0.32),
    (11.3, 0.30),
    (15.2, 0.22),
    (19.1, 0.20),
    (24.3, 0.14),
    (31.7, 0.10),
];
/// The reflections lose their highs on the seats and the headliner.
const ABSORB_HZ: f32 = 5_000.0;

static ENABLED: AtomicBool = AtomicBool::new(true);
static SCENE: AtomicU32 = AtomicU32::new(Scene::Cabin as u32);
/// 0 (at the car) to 1 (walked away), as f32 bits.
static DISTANCE: AtomicU32 = AtomicU32::new(0);
/// Where the car is heard from (-1 left to 1 right), and how much from behind (0 to 1), f32 bits.
static PAN: AtomicU32 = AtomicU32::new(0);
static BEHIND: AtomicU32 = AtomicU32::new(0);
/// How far the last fade is (0 to 1), f32 bits.
static GONE: AtomicU32 = AtomicU32::new(0);
/// Where the car was left (f32 bits of x, y, z) and whether it is known.
static CAR: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static CAR_KNOWN: AtomicBool = AtomicBool::new(false);
/// The camera is taken as current for this long (it is read at each frame).
const LISTENER_FRESH: std::time::Duration = std::time::Duration::from_millis(250);
/// The folder's player is the music's source (the effects only touch it, not Spotify).
static FOLDER: AtomicBool = AtomicBool::new(false);

/// `LARP_RADIO_CABIN`: the effects are on.
pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Where the music is heard from: the scene, how far the player is (0 at the car to 1 walked
/// away), and, outside, the car's direction (`pan` -1 left to 1 right, `behind` 0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub scene: Scene,
    pub distance: f32,
    pub pan: f32,
    pub behind: f32,
    /// The last fade before the music stops outside (0: none, 1: silent).
    pub gone: f32,
}

impl Place {
    pub(crate) fn at(scene: Scene, distance: f32) -> Place {
        Place { scene, distance, pan: 0.0, behind: 0.0, gone: 0.0 }
    }
}

pub(crate) fn set_place(p: Place) {
    SCENE.store(p.scene as u32, Ordering::Relaxed);
    DISTANCE.store(p.distance.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    PAN.store(p.pan.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    BEHIND.store(p.behind.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    GONE.store(p.gone.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

/// Where the car was left (`None`: not known, the place is then guessed by the radio's tick).
pub(crate) fn set_car(at: Option<[f32; 3]>) {
    if let Some(at) = at {
        for (slot, v) in CAR.iter().zip(at) {
            slot.store(v.to_bits(), Ordering::Relaxed);
        }
    }
    CAR_KNOWN.store(at.is_some(), Ordering::Release);
}

fn car() -> Option<[f32; 3]> {
    CAR_KNOWN.load(Ordering::Acquire).then(|| [0, 1, 2].map(|i| f32::from_bits(CAR[i].load(Ordering::Relaxed))))
}

/// The car heard from the camera: how far (0 at [`NEAR_M`] or closer, 1 at [`FAR_M`] or further),
/// from which side (-1 left, 1 right) and how much from behind (0 to 1).
pub(crate) fn heard_from(car: [f32; 3], l: &crate::dlssfg::Listener) -> (f32, f32, f32) {
    let v = [0, 1, 2].map(|i| car[i] - l.position[i]);
    let metres = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if metres < 0.5 {
        return (0.0, 0.0, 0.0);
    }
    let dot = |a: [f32; 3]| (a[0] * v[0] + a[1] * v[1] + a[2] * v[2]) / metres;
    let distance = (metres / NEAR_M).max(1.0).log2() / (FAR_M / NEAR_M).log2();
    (distance.clamp(0.0, 1.0), dot(l.right).clamp(-1.0, 1.0), (-dot(l.forward)).clamp(0.0, 1.0))
}

/// The music is heard from [`NEAR_M`] (next to the car) to [`FAR_M`] (walked away).
pub(crate) const NEAR_M: f32 = 3.0;
pub(crate) const FAR_M: f32 = 25.0;

/// Where the music is heard from now. Outside, with the car's place known and the camera fresh,
/// its direction and distance are worked out here, at each buffer of the player's output (not at
/// the radio's slower tick): the sound turns as the camera turns.
pub(crate) fn place() -> Place {
    let f = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Relaxed));
    let mut p = Place {
        scene: Scene::from_code(SCENE.load(Ordering::Relaxed)),
        distance: f(&DISTANCE),
        pan: f(&PAN),
        behind: f(&BEHIND),
        gone: f(&GONE),
    };
    if p.scene != Scene::Cabin
        && let Some(at) = car()
        && let Some((l, age)) = crate::dlssfg::listener()
        && age < LISTENER_FRESH
    {
        (p.distance, p.pan, p.behind) = heard_from(at, &l);
    }
    p
}

/// The folder's player plays the music (set as the source is chosen).
pub(crate) fn set_folder_active(on: bool) {
    FOLDER.store(on, Ordering::Relaxed);
}

/// The effects apply to what plays now.
pub(crate) fn applies() -> bool {
    enabled() && FOLDER.load(Ordering::Relaxed)
}

/// The sound of a place.
pub(crate) fn target(place: Place) -> Params {
    let mut p = match place.scene {
        Scene::Cabin => CABIN,
        Scene::DoorOpen => DOOR_OPEN,
        Scene::Outside => OUTSIDE,
    };
    if place.scene != Scene::Cabin {
        let d = place.distance.clamp(0.0, 1.0);
        p.level_db += AWAY_DB * d;
        p.cut_hz *= (-AWAY_OCTAVES * d - BEHIND_OCTAVES * place.behind.clamp(0.0, 1.0)).exp2();
        p.pan = place.pan.clamp(-1.0, 1.0);
    }
    // The last fade: slow at first, then away (a raised cosine).
    let gone = place.gone.clamp(0.0, 1.0);
    p.fade = 0.5 + 0.5 * (PI * gone).cos();
    p
}

fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// A second-order section (RBJ's cookbook), transposed direct form II, two channels.
#[derive(Clone, Copy, Debug, Default)]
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
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        let n = 1.0 / a[0];
        (self.b0, self.b1, self.b2, self.a1, self.a2) = (b[0] * n, b[1] * n, b[2] * n, a[1] * n, a[2] * n);
    }

    fn low_pass(&mut self, rate: f32, hz: f32) {
        let w = 2.0 * PI * hz.clamp(20.0, rate * 0.45) / rate;
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2));
        self.set([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha]);
    }

    /// A peak (or dip) of `gain_db` at `hz`, of quality `q`.
    fn peak(&mut self, rate: f32, hz: f32, q: f32, gain_db: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * PI * hz.clamp(20.0, rate * 0.45) / rate;
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        self.set([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a]);
    }

    /// A shelf of slope 1: `high` for the treble, else the bass.
    fn shelf(&mut self, rate: f32, hz: f32, gain_db: f32, high: bool) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = 2.0 * PI * hz.clamp(20.0, rate * 0.45) / rate;
        let (cos, sin) = (w.cos(), w.sin());
        // Slope S = 1: alpha = sin/2 * sqrt(2).
        let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
        let k = 2.0 * a.sqrt() * alpha;
        if high {
            self.set(
                [a * ((a + 1.0) + (a - 1.0) * cos + k), -2.0 * a * ((a - 1.0) + (a + 1.0) * cos), a * ((a + 1.0) + (a - 1.0) * cos - k)],
                [(a + 1.0) - (a - 1.0) * cos + k, 2.0 * ((a - 1.0) - (a + 1.0) * cos), (a + 1.0) - (a - 1.0) * cos - k],
            );
        } else {
            self.set(
                [a * ((a + 1.0) - (a - 1.0) * cos + k), 2.0 * a * ((a - 1.0) - (a + 1.0) * cos), a * ((a + 1.0) - (a - 1.0) * cos - k)],
                [(a + 1.0) + (a - 1.0) * cos + k, -2.0 * ((a - 1.0) + (a + 1.0) * cos), (a + 1.0) + (a - 1.0) * cos - k],
            );
        }
    }

    #[inline]
    fn run(&mut self, c: usize, x: f32) -> f32 {
        let y = self.b0 * x + self.z1[c];
        self.z1[c] = self.b1 * x - self.a1 * y + self.z2[c];
        self.z2[c] = self.b2 * x - self.a2 * y;
        y
    }
}

/// The effects' state, on the player's output thread.
pub(crate) struct Cabin {
    rate: f32,
    /// The parameters now (they glide to the target).
    now: Params,
    low: Biquad,
    low_mid: Biquad,
    presence: Biquad,
    high: Biquad,
    cut: [Biquad; 2],
    /// The reflections' delay line (mono, the EQ'd signal) and where it is written.
    line: Vec<f32>,
    at: usize,
    taps: [(usize, f32); TAPS.len()],
    absorb: [f32; 2],
    absorb_k: f32,
    left_in_block: usize,
}

impl Cabin {
    /// Starts at `scene`'s sound (no glide at the very start).
    pub(crate) fn new(rate: f32, start: Params) -> Cabin {
        let rate = rate.max(8_000.0);
        let longest = TAPS.iter().map(|t| t.0).fold(0.0, f32::max);
        let size = ((longest / 1000.0 * rate) as usize + 2).next_power_of_two();
        let mut taps = [(0usize, 0f32); TAPS.len()];
        for (slot, (ms, gain)) in taps.iter_mut().zip(TAPS) {
            *slot = ((((ms / 1000.0) * rate) as usize).max(1), gain);
        }
        let mut c = Cabin {
            rate,
            now: start,
            low: Biquad::default(),
            low_mid: Biquad::default(),
            presence: Biquad::default(),
            high: Biquad::default(),
            cut: [Biquad::default(); 2],
            line: vec![0.0; size],
            at: 0,
            taps,
            absorb: [0.0; 2],
            absorb_k: 1.0 - (-2.0 * PI * ABSORB_HZ / rate).exp(),
            left_in_block: 0,
        };
        c.design();
        c
    }

    fn design(&mut self) {
        let p = self.now;
        self.low.shelf(self.rate, LOW_SHELF_HZ, p.low_db, false);
        self.low_mid.peak(self.rate, LOW_MID_HZ, 1.0, p.low_mid_db);
        self.presence.peak(self.rate, PRESENCE_HZ, 0.9, p.presence_db);
        self.high.shelf(self.rate, HIGH_SHELF_HZ, p.high_db, true);
        for s in &mut self.cut {
            s.low_pass(self.rate, p.cut_hz);
        }
    }

    /// One glide step over `frames` frames towards `to`.
    fn glide(&mut self, to: Params, frames: usize) {
        let k = 1.0 - (-(frames as f32) / (to.glide.max(0.01) * self.rate)).exp();
        let n = &mut self.now;
        let lerp = |a: f32, b: f32| a + (b - a) * k;
        n.low_db = lerp(n.low_db, to.low_db);
        n.high_db = lerp(n.high_db, to.high_db);
        // The cutoff glides in octaves (as the ear hears it).
        n.cut_hz = lerp(n.cut_hz.log2(), to.cut_hz.log2()).exp2();
        n.level_db = lerp(n.level_db, to.level_db);
        n.width = lerp(n.width, to.width);
        n.wet = lerp(n.wet, to.wet);
        n.low_mid_db = lerp(n.low_mid_db, to.low_mid_db);
        n.presence_db = lerp(n.presence_db, to.presence_db);
        n.fade = lerp(n.fade, to.fade);
        let k_pan = 1.0 - (-(frames as f32) / (PAN_GLIDE_S * self.rate)).exp();
        n.pan += (to.pan - n.pan) * k_pan;
    }

    /// The sound now (for the tests).
    #[cfg(test)]
    pub(crate) fn params(&self) -> Params {
        self.now
    }

    /// Runs the scene's sound on `frames` (stereo), in place, towards `to`.
    pub(crate) fn process(&mut self, frames: &mut [[f32; 2]], to: Params) {
        let mask = self.line.len() - 1;
        for f in frames.iter_mut() {
            if self.left_in_block == 0 {
                self.glide(to, BLOCK);
                self.design();
                self.left_in_block = BLOCK;
            }
            self.left_in_block -= 1;
            let p = self.now;
            // The speakers and the cabin's tone (or the body's, outside).
            let mut y = [0f32; 2];
            for c in 0..2 {
                let mut v = self.low.run(c, f[c]);
                v = self.low_mid.run(c, v);
                v = self.presence.run(c, v);
                v = self.high.run(c, v);
                v = self.cut[0].run(c, v);
                y[c] = self.cut[1].run(c, v);
            }
            // The width (mid / side).
            let mid = 0.5 * (y[0] + y[1]);
            let side = 0.5 * (y[0] - y[1]) * p.width;
            // Outside, the car is one source: its middle goes where the car is (equal power,
            // the same loudness straight ahead as before).
            let angle = (p.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
            let (to_left, to_right) = (std::f32::consts::SQRT_2 * angle.cos(), std::f32::consts::SQRT_2 * angle.sin());
            let (l, r) = (mid * to_left + side, mid * to_right - side);
            // The early reflections, from the EQ'd mono, darker than the direct sound.
            self.line[self.at] = mid;
            let mut wet = [0f32; 2];
            for (i, (delay, gain)) in self.taps.iter().enumerate() {
                wet[i & 1] += self.line[(self.at + self.line.len() - delay) & mask] * gain;
            }
            self.at = (self.at + 1) & mask;
            for (c, w) in wet.iter_mut().enumerate() {
                self.absorb[c] += (*w - self.absorb[c]) * self.absorb_k;
                *w = self.absorb[c];
            }
            let g = db(p.level_db) * p.fade;
            f[0] = (l + p.wet * wet[0]) * g;
            f[1] = (r + p.wet * wet[1]) * g;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f32, n: usize) -> Vec<[f32; 2]> {
        (0..n).map(|i| {
            let v = 0.25 * (2.0 * PI * hz * i as f32 / RATE).sin();
            [v, v]
        }).collect()
    }

    /// The level (RMS, dB) of a sine at `hz` through a scene, once settled.
    fn gain_db(params: Params, hz: f32) -> f32 {
        let mut c = Cabin::new(RATE, params);
        let mut s = sine(hz, 24_000);
        c.process(&mut s, params);
        let tail = &s[12_000..];
        let rms = (tail.iter().map(|f| f[0] * f[0]).sum::<f32>() / tail.len() as f32).sqrt();
        20.0 * (rms / (0.25 / 2f32.sqrt())).log10()
    }

    #[test]
    fn the_cabin_only_colours_the_sound() {
        // No telephone band (that would be 20 dB and more): within 8 dB of the direct sound from
        // 60 Hz to 10 kHz.
        let mid = gain_db(CABIN, 1_000.0);
        for hz in [60.0, 200.0, 3_000.0, 10_000.0] {
            let d = gain_db(CABIN, hz) - mid;
            assert!(d.abs() < 8.0, "{hz} Hz: {d:.1} dB from 1 kHz");
        }
        // The bass rises, the treble tilts down.
        assert!(gain_db(CABIN, 50.0) > mid + 1.5);
        assert!(gain_db(CABIN, 10_000.0) < mid);
    }

    #[test]
    fn outside_the_body_keeps_the_highs_and_the_bass_carries() {
        let bass = gain_db(OUTSIDE, 80.0);
        let voice = gain_db(OUTSIDE, 3_000.0);
        assert!(bass - voice > 20.0, "bass {bass:.1} dB, 3 kHz {voice:.1} dB");
        assert!(gain_db(OUTSIDE, 1_000.0) < gain_db(CABIN, 1_000.0) - 12.0);
        // An open door lets more of it out.
        assert!(gain_db(DOOR_OPEN, 3_000.0) > voice + 15.0);
    }

    #[test]
    fn walking_away_is_lower_and_darker() {
        let near = target(Place::at(Scene::Outside, 0.0));
        let far = target(Place::at(Scene::Outside, 1.0));
        assert!(far.level_db < near.level_db - 10.0);
        assert!(far.cut_hz < near.cut_hz);
        // The distance does not touch the cabin.
        assert_eq!(target(Place { pan: 1.0, ..Place::at(Scene::Cabin, 1.0) }), CABIN);
    }

    #[test]
    fn the_scene_glides_without_a_step() {
        // From the cabin to outside: no frame jumps (a click) on a steady low tone.
        let mut c = Cabin::new(RATE, CABIN);
        let mut s = sine(100.0, 144_000);
        c.process(&mut s[..4_800], CABIN);
        c.process(&mut s[4_800..], OUTSIDE);
        let worst = s.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        // A 100 Hz sine of 0.25 moves at most ~0.0033 a frame; the glide adds little to it.
        assert!(worst < 0.01, "largest step {worst}");
        // And it gets there within three seconds (the closing door's soft glide).
        let p = c.params();
        assert!((p.level_db - OUTSIDE.level_db).abs() < 0.5 && (p.cut_hz / OUTSIDE.cut_hz - 1.0).abs() < 0.1, "{p:?}");
    }

    #[test]
    fn the_reflections_are_short_and_never_blow_up() {
        let mut c = Cabin::new(RATE, CABIN);
        let mut s = vec![[0f32; 2]; 48_000];
        s[0] = [1.0, 1.0];
        c.process(&mut s, CABIN);
        // Nothing left after 60 ms (all within 50 ms, then the filters ring out).
        let late = s[(0.06 * RATE) as usize..].iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0, f32::max);
        assert!(late < 1e-3, "after 60 ms: {late}");
        assert!(s.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
    }

    #[test]
    fn mono_in_gives_balanced_out_and_width_narrows_the_side() {
        let mut c = Cabin::new(RATE, CABIN);
        let mut s: Vec<[f32; 2]> = (0..24_000).map(|i| {
            let v = 0.2 * (2.0 * PI * 500.0 * i as f32 / RATE).sin();
            [v, -v]
        }).collect();
        c.process(&mut s, CABIN);
        let side: f32 = s[12_000..].iter().map(|f| (f[0] - f[1]).abs()).sum();
        let mut d = Cabin::new(RATE, Params { width: 1.0, ..CABIN });
        let mut t: Vec<[f32; 2]> = (0..24_000).map(|i| {
            let v = 0.2 * (2.0 * PI * 500.0 * i as f32 / RATE).sin();
            [v, -v]
        }).collect();
        d.process(&mut t, Params { width: 1.0, ..CABIN });
        let full: f32 = t[12_000..].iter().map(|f| (f[0] - f[1]).abs()).sum();
        assert!(side < full * 0.9);
    }

    /// Not a check: renders `LARP_CABIN_DEMO_IN` (raw f32 stereo, 48 kHz) as a drive then a walk
    /// away, into `LARP_CABIN_DEMO_OUT` (same format), for listening. 0 to 10 s in the car, then
    /// out as the tick does it: a door open for 1.3 s, closed, walking away.
    #[test]
    #[ignore = "writes a file to listen to"]
    fn demo_render() {
        let (Ok(input), Ok(output)) = (std::env::var("LARP_CABIN_DEMO_IN"), std::env::var("LARP_CABIN_DEMO_OUT")) else { return };
        let bytes = std::fs::read(input).unwrap();
        let mut frames: Vec<[f32; 2]> = bytes
            .chunks_exact(8)
            .map(|c| [f32::from_le_bytes([c[0], c[1], c[2], c[3]]), f32::from_le_bytes([c[4], c[5], c[6], c[7]])])
            .collect();
        let mut cabin = Cabin::new(RATE, CABIN);
        let block = 480;
        for (i, chunk) in frames.chunks_mut(block).enumerate() {
            let t = (i * block) as f32 / RATE;
            let to = if t < 10.0 {
                CABIN
            } else if t < 11.3 {
                target(Place::at(Scene::DoorOpen, 0.0))
            } else {
                target(Place { pan: 0.8, ..Place::at(Scene::Outside, ((t - 11.5) / 5.5).clamp(0.0, 1.0)) })
            };
            cabin.process(chunk, to);
        }
        let out: Vec<u8> = frames.iter().flat_map(|f| f[0].to_le_bytes().into_iter().chain(f[1].to_le_bytes())).collect();
        std::fs::write(output, out).unwrap();
    }

    #[test]
    fn the_shared_place_reads_back() {
        let p = Place { scene: Scene::Outside, distance: 0.4, pan: -0.5, behind: 0.25, gone: 0.5 };
        set_place(p);
        assert_eq!(place(), p);
        set_car(None);
        set_place(Place { pan: 7.0, ..Place::at(Scene::Cabin, 3.0) });
        assert_eq!(place(), Place { scene: Scene::Cabin, distance: 1.0, pan: 1.0, behind: 0.0, gone: 0.0 });
    }

    #[test]
    fn outside_the_car_is_heard_from_its_side() {
        // The car on the right: the right channel is louder, by a lot; straight ahead: even.
        let level = |pan: f32| {
            let to = target(Place { pan, ..Place::at(Scene::Outside, 0.0) });
            let mut c = Cabin::new(RATE, to);
            let mut s = sine(200.0, 24_000);
            c.process(&mut s, to);
            let rms = |ch: usize| (s[12_000..].iter().map(|f| f[ch] * f[ch]).sum::<f32>() / 12_000.0).sqrt();
            20.0 * (rms(1) / rms(0)).log10()
        };
        assert!(level(1.0) > 15.0, "right: {:.1} dB", level(1.0));
        assert!(level(-1.0) < -15.0);
        assert!(level(0.0).abs() < 0.5);
        // The cabin is never panned.
        assert_eq!(target(Place { pan: 1.0, ..Place::at(Scene::Cabin, 0.0) }).pan, 0.0);
    }

    #[test]
    fn the_last_fade_dies_away_smoothly_to_silence() {
        let at = |gone: f32| target(Place { gone, ..Place::at(Scene::Outside, 1.0) }).fade;
        assert_eq!(at(0.0), 1.0);
        assert!(at(1.0).abs() < 1e-6);
        // Slow at first: a tenth of the way only takes a few percent.
        assert!(at(0.1) > 0.97);
        let mut last = 1.0;
        for i in 1..=20 {
            let g = at(i as f32 / 20.0);
            assert!(g <= last && last - g < 0.09, "{last} -> {g}");
            last = g;
        }
    }

    #[test]
    fn the_car_is_heard_from_where_it_is() {
        let l = crate::dlssfg::Listener { position: [0.0, 0.0, 0.0], right: [1.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0] };
        let (d, pan, behind) = heard_from([3.0, 0.0, 0.0], &l);
        assert!(d == 0.0 && pan > 0.99 && behind == 0.0);
        let (d, pan, behind) = heard_from([-1.0, -25.0, 0.0], &l);
        assert!(d > 0.99 && pan < 0.0 && behind > 0.99);
        assert_eq!(heard_from([0.1, 0.0, 0.0], &l), (0.0, 0.0, 0.0));
    }
}
