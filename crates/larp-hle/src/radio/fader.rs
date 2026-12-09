//! The arithmetic of the music's volume: the equal-power fade, the follow of the game's radio
//! level and its smoothing. Pure: no clock, no Windows.

use std::time::Duration;

/// The music fades in over this long (the game's own radio does not start with a bang).
pub(crate) const FADE_IN: Duration = Duration::from_millis(1200);
/// And out over this long, then the app is paused.
pub(crate) const FADE_OUT: Duration = Duration::from_millis(1000);

/// The level of the game's radio group at full radio (peak, dB) before anything is learned: about
/// -19 dB in the probe's logs of four sessions.
pub(crate) const REFERENCE_DB: f32 = -19.0;
/// What is learned stays between these (a radio turned low in the game still moves the music;
/// no level above a real radio's).
const REFERENCE_FLOOR_DB: f32 = -26.0;
const REFERENCE_CEIL_DB: f32 = -12.0;
/// The music starts to fall only this far under the normal level of the radio (the wobble of the
/// music's own dynamics is not a fall), then falls dB for dB.
pub(crate) const KNEE_DB: f32 = 4.0;
/// A level from this up (dB) is the radio heard, and counts as a sample of its normal level.
const SAMPLE_ON_DB: f32 = -42.0;
/// Samples are the loudest of half a second; the window keeps 120 of them (a minute of radio
/// heard in a vehicle), the normal level is their 85th percentile, once there are 20 (10 s).
const SAMPLES: usize = 120;
const MIN_SAMPLES: usize = 20;
const PERCENTILE: f32 = 0.85;
/// Ticks of 50 ms in a sample.
const SAMPLE_TICKS: u8 = 10;

/// The radio's normal level, learned: a high percentile of the levels of its group measured in a
/// vehicle with the radio on over the last minute, so that a dialogue, a call or the list (the
/// low levels) are falls from it and not the new normal, and a radio turned low in the game is
/// followed. Fixed memory, no allocation.
#[derive(Clone, Debug)]
pub(crate) struct Normal {
    ring: [f32; SAMPLES],
    len: usize,
    at: usize,
    peak: f32,
    ticks: u8,
    db: f32,
}

impl Default for Normal {
    fn default() -> Self {
        Normal { ring: [0.0; SAMPLES], len: 0, at: 0, peak: 0.0, ticks: 0, db: REFERENCE_DB }
    }
}

impl Normal {
    /// The normal level now (dB).
    pub(crate) fn db(&self) -> f32 {
        self.db
    }

    /// One tick (50 ms) with the radio group's peak (linear); `listening`: in a vehicle with the
    /// radio on. The normal level now (dB).
    pub(crate) fn step(&mut self, peak: f32, listening: bool) -> f32 {
        self.peak = self.peak.max(peak);
        self.ticks += 1;
        if self.ticks < SAMPLE_TICKS {
            return self.db;
        }
        let loudest = std::mem::take(&mut self.peak);
        self.ticks = 0;
        let db = 20.0 * loudest.max(1e-6).log10();
        if listening && db >= SAMPLE_ON_DB {
            self.ring[self.at] = db;
            self.at = (self.at + 1) % SAMPLES;
            self.len = (self.len + 1).min(SAMPLES);
            if self.len >= MIN_SAMPLES {
                let mut sorted = [0.0f32; SAMPLES];
                sorted[..self.len].copy_from_slice(&self.ring[..self.len]);
                sorted[..self.len].sort_unstable_by(f32::total_cmp);
                let rank = ((self.len as f32 * PERCENTILE) as usize).min(self.len - 1);
                self.db = sorted[rank].clamp(REFERENCE_FLOOR_DB, REFERENCE_CEIL_DB);
            }
        }
        self.db
    }
}

/// The gain of an equal-power fade at `x` (0 to 1): a quarter of a sine, so that the power of a
/// fade out and of the fade in that meets it add up to one.
pub(crate) fn equal_power(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin()
}

/// A position from 0 (silent) to 1 (in) that moves at a fixed speed; [`Fader::gain`] is the
/// equal-power gain of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fader {
    x: f32,
}

impl Fader {
    pub(crate) fn position(&self) -> f32 {
        self.x
    }

    pub(crate) fn set(&mut self, x: f32) {
        self.x = x.clamp(0.0, 1.0);
    }

    pub(crate) fn gain(&self) -> f32 {
        equal_power(self.x)
    }

    /// Moves towards 1 (`up`) or 0 over `dt`; the new position.
    pub(crate) fn step(&mut self, dt: Duration, up: bool) -> f32 {
        let span = if up { FADE_IN } else { FADE_OUT };
        let delta = dt.as_secs_f32() / span.as_secs_f32();
        self.x = if up { (self.x + delta).min(1.0) } else { (self.x - delta).max(0.0) };
        self.x
    }

    /// Whether the position is at the end `up` goes to.
    pub(crate) fn arrived(&self, up: bool) -> bool {
        if up { self.x >= 1.0 } else { self.x <= 0.0 }
    }
}

/// What the music's volume is set to: the base volume, the equal-power fade and the follow of
/// the game's radio.
pub(crate) fn volume(base: f32, fade_gain: f32, follow: f32) -> f32 {
    (base * fade_gain * follow).clamp(0.0, 1.0)
}

/// The base volume of a setting from 0 to 100 (as a fraction): linear (70 is a gain of 0.7).
pub(crate) fn base_from_setting(setting: f32) -> f32 {
    setting.clamp(0.0, 1.0)
}

/// The follow never lowers the music more than this under its base volume (-12 dB), so that it
/// is heard through a dialogue or a call.
pub(crate) const FOLLOW_FLOOR: f32 = 0.251_188_64;

/// The share of the music's volume the game's radio asks for: its group's peak over the
/// reference, at most 1 (the game's radio is as loud as it gets: the music is at its volume).
pub(crate) fn follow_target(peak: f32, reference_db: f32) -> f32 {
    let reference = 10f32.powf(reference_db / 20.0);
    if !(peak > 0.0) || !peak.is_finite() { 0.0 } else { (peak / reference).clamp(0.0, 1.0) }
}

/// Whether a new follow target is far enough from the one last handed over to be worth a wake-up
/// of the volume thread (about 0.15 dB of the music's own wobble is not).
pub(crate) fn worth_sending(sent: f32, target: f32) -> bool {
    (target - sent).abs() > 0.015 + 0.05 * sent || (target >= 1.0) != (sent >= 1.0) || (target <= 0.0) != (sent <= 0.0)
}

/// The loudest of the last few ticks of the radio group's level (300 ms at 50 ms): the music's
/// own beat is not a duck, a dialogue's fall lasts longer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hold {
    recent: [f32; 6],
    at: usize,
}

impl Hold {
    pub(crate) fn step(&mut self, peak: f32) -> f32 {
        self.recent[self.at] = peak;
        self.at = (self.at + 1) % self.recent.len();
        self.recent.iter().copied().fold(0.0, f32::max)
    }
}

/// The follow's smoothing: it falls over a fraction of a second and rises over a second, so that
/// a step of the radio's level is a slide of the music's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Smoother {
    gain: f32,
}

impl Default for Smoother {
    fn default() -> Self {
        Smoother { gain: 1.0 }
    }
}

/// Time constants of the one-pole smoothing.
const TAU_DOWN: f32 = 0.18;
const TAU_UP: f32 = 0.60;
/// Closer than this to the target is arrived.
const CLOSE: f32 = 0.0015;

impl Smoother {
    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    pub(crate) fn set(&mut self, gain: f32) {
        self.gain = gain.clamp(0.0, 1.0);
    }

    /// Moves towards `target` (0 to 1) over `dt`.
    pub(crate) fn step(&mut self, dt: Duration, target: f32) -> f32 {
        let target = target.clamp(0.0, 1.0);
        let tau = if target < self.gain { TAU_DOWN } else { TAU_UP };
        let k = 1.0 - (-dt.as_secs_f32() / tau).exp();
        self.gain += (target - self.gain) * k;
        if (target - self.gain).abs() < CLOSE {
            self.gain = target;
        }
        self.gain
    }

    pub(crate) fn arrived(&self, target: f32) -> bool {
        (target.clamp(0.0, 1.0) - self.gain).abs() < f32::EPSILON
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_millis(12);

    #[test]
    fn a_fade_in_takes_its_time_and_stops_at_one() {
        let mut f = Fader::default();
        let mut steps = 0;
        while !f.arrived(true) {
            f.step(STEP, true);
            steps += 1;
            assert!(steps < 1000);
        }
        assert!((99..=101).contains(&steps), "1.2 s at 12 ms: {steps}");
        assert_eq!(f.gain(), 1.0);
    }

    #[test]
    fn the_fade_is_equal_power_and_never_jumps() {
        // A fade out and the fade in that meets it: their powers add up to one.
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            let (a, b) = (equal_power(x), equal_power(1.0 - x));
            assert!((a * a + b * b - 1.0).abs() < 1e-5, "{x}");
        }
        // Over a whole fade out the volume moves by a small step each time, never a jump.
        let mut f = Fader::default();
        f.set(1.0);
        let mut last = f.gain();
        while !f.arrived(false) {
            f.step(STEP, false);
            let g = f.gain();
            assert!(g <= last && last - g < 0.03, "{last} -> {g}");
            last = g;
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn a_fade_can_turn_back_half_way() {
        let mut f = Fader::default();
        f.set(1.0);
        for _ in 0..42 {
            f.step(STEP, false);
        }
        let mid = f.position();
        assert!(mid > 0.4 && mid < 0.6, "{mid}");
        assert!(f.step(STEP, true) > mid, "it rises from where it was, not from zero");
    }

    #[test]
    fn the_volume_is_the_base_times_the_fade_times_the_follow() {
        assert_eq!(volume(0.4, 0.0, 1.0), 0.0);
        assert!((volume(0.4, 1.0, 1.0) - 0.4).abs() < 1e-6);
        assert!((volume(0.4, 0.5, 0.5) - 0.1).abs() < 1e-6);
        assert_eq!(volume(2.0, 1.0, 1.0), 1.0, "never past full");
        assert_eq!(base_from_setting(1.0), 1.0);
        assert!((base_from_setting(0.7) - 0.7).abs() < 1e-6, "linear");
        assert_eq!(base_from_setting(5.0), 1.0);
    }

    #[test]
    fn the_follow_is_the_radio_groups_level_over_the_reference() {
        let db = |d: f32| 10f32.powf(d / 20.0);
        assert_eq!(follow_target(db(-16.0), REFERENCE_DB), 1.0, "louder than the reference: full");
        assert_eq!(follow_target(db(-19.0), REFERENCE_DB), 1.0);
        assert!((follow_target(db(-25.0), REFERENCE_DB) - db(-6.0)).abs() < 1e-3, "6 dB below: 6 dB lower");
        assert!(follow_target(db(-65.0), REFERENCE_DB) < 0.006, "a dialogue's silence");
        assert_eq!(follow_target(0.0, REFERENCE_DB), 0.0);
        assert_eq!(follow_target(f32::NAN, REFERENCE_DB), 0.0);
    }

    fn feed(n: &mut Normal, seconds: u32, db: f32, listening: bool) {
        let peak = 10f32.powf(db / 20.0);
        for _ in 0..seconds * 20 {
            n.step(peak, listening);
        }
    }

    #[test]
    fn the_normal_level_starts_at_the_default_and_learns_a_steady_radio() {
        let mut n = Normal::default();
        assert_eq!(n.db(), REFERENCE_DB);
        feed(&mut n, 8, -16.0, true);
        assert_eq!(n.db(), REFERENCE_DB, "not before 10 s of radio");
        feed(&mut n, 10, -16.0, true);
        assert!((n.db() - -16.0).abs() < 0.01, "{}", n.db());
    }

    #[test]
    fn falls_are_not_the_new_normal_and_a_quiet_radio_is() {
        let mut n = Normal::default();
        // A minute of drive: radio at -18, with 20 s of dialogue at -60 (not heard: no sample)
        // and 10 s of the list at -38 (a sample, but a low one).
        feed(&mut n, 25, -18.0, true);
        feed(&mut n, 20, -60.0, true);
        feed(&mut n, 10, -38.0, true);
        feed(&mut n, 15, -18.0, true);
        assert!((n.db() - -18.0).abs() < 0.01, "{}", n.db());
        // Out of a vehicle nothing is learned.
        feed(&mut n, 120, -45.0, false);
        feed(&mut n, 120, -30.0, false);
        assert!((n.db() - -18.0).abs() < 0.01);
        // The radio turned low in the game: after a minute it is the normal, within the floor.
        feed(&mut n, 70, -23.0, true);
        assert!((n.db() - -23.0).abs() < 0.01, "{}", n.db());
        feed(&mut n, 70, -40.0, true);
        assert_eq!(n.db(), REFERENCE_FLOOR_DB);
        feed(&mut n, 70, -3.0, true);
        assert_eq!(n.db(), REFERENCE_CEIL_DB);
    }

    #[test]
    fn the_wobble_of_the_music_is_not_sent_and_a_real_move_is() {
        assert!(!worth_sending(0.8, 0.82));
        assert!(worth_sending(0.8, 0.6));
        assert!(worth_sending(0.97, 1.0), "the cap is reached");
        assert!(worth_sending(0.01, 0.0), "silence is reached");
        assert!(!worth_sending(1.0, 1.0));
    }

    #[test]
    fn the_hold_keeps_a_beat_for_300_ms_and_lets_a_real_fall_through() {
        let mut h = Hold::default();
        for _ in 0..6 {
            h.step(0.1);
        }
        assert_eq!(h.step(0.02), 0.1, "one low tick is held");
        for _ in 0..4 {
            h.step(0.02);
        }
        assert_eq!(h.step(0.02), 0.02, "six low ticks are the new level");
    }

    #[test]
    fn the_follow_slides_down_and_up_without_a_step() {
        let mut s = Smoother::default();
        let mut last = 1.0;
        let mut t = 0.0;
        // The radio's level falls to -40 dB under the reference (0.01) and stays.
        while !s.arrived(0.01) {
            let g = s.step(STEP, 0.01);
            assert!(g <= last && last - g < 0.1, "{last} -> {g}");
            last = g;
            t += 0.012;
            assert!(t < 5.0);
        }
        assert!(t > 0.5 && t < 2.0, "{t} s: a slide, not a cut");
        // And back: slower.
        let mut t_up = 0.0;
        while !s.arrived(1.0) {
            let before = s.gain();
            let g = s.step(STEP, 1.0);
            assert!(g >= before && g - before < 0.1);
            t_up += 0.012;
            assert!(t_up < 10.0);
        }
        assert!(t_up > t, "{t_up} s up, {t} s down");
    }
}
