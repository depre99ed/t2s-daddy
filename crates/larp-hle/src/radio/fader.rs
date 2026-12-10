//! The arithmetic of the music's volume: the equal-power fade, the follow of the game's radio
//! level and its smoothing. Pure: no clock, no Windows.

use std::time::Duration;

/// The music fades in over this long: a car radio that comes on, not a slow swell.
pub(crate) const FADE_IN: Duration = Duration::from_millis(600);
/// And out over this long, then the app is paused.
pub(crate) const FADE_OUT: Duration = Duration::from_millis(500);

/// The gain of an equal-power fade at `x` (0 to 1): a quarter of a sine, so that the power of a
/// fade out and of the fade in that meets it add up to one.
pub(crate) fn equal_power(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin()
}

/// The gain of a fade at `x` (0 to 1) as the music's volume moves: a raised cosine, which starts
/// and ends gently (no audible step when the radio comes on or goes off), unlike the
/// equal-power quarter sine that leaps at the start.
pub(crate) fn smooth(x: f32) -> f32 {
    0.5 - 0.5 * (x.clamp(0.0, 1.0) * std::f32::consts::PI).cos()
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

/// Whether a new follow target is far enough from the one last handed over to be worth a wake-up
/// of the volume thread (about 0.15 dB of the music's own wobble is not).
pub(crate) fn worth_sending(sent: f32, target: f32) -> bool {
    (target - sent).abs() > 0.015 + 0.05 * sent || (target >= 1.0) != (sent >= 1.0) || (target <= 0.0) != (sent <= 0.0)
}

/// The ducking's smoothing: it falls with a time constant of 150 ms (attack) and rises with 1.2 s (release), so that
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
const TAU_DOWN: f32 = 0.15;
const TAU_UP: f32 = 1.2;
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
        assert!((49..=51).contains(&steps), "0.6 s at 12 ms: {steps}");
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
            assert!(g <= last && last - g < 0.045, "{last} -> {g}");
            last = g;
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn a_fade_can_turn_back_half_way() {
        let mut f = Fader::default();
        f.set(1.0);
        for _ in 0..21 {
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
    fn the_wobble_of_the_music_is_not_sent_and_a_real_move_is() {
        assert!(!worth_sending(0.8, 0.82));
        assert!(worth_sending(0.8, 0.6));
        assert!(worth_sending(0.97, 1.0), "the cap is reached");
        assert!(worth_sending(0.01, 0.0), "silence is reached");
        assert!(!worth_sending(1.0, 1.0));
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

    #[test]
    fn the_smooth_fade_starts_and_ends_gently() {
        assert_eq!(smooth(0.0), 0.0);
        assert!((smooth(1.0) - 1.0).abs() < 1e-6);
        assert!((smooth(0.5) - 0.5).abs() < 1e-6);
        // The first and last tenth move little; the quarter sine leaps at the start.
        assert!(smooth(0.1) < 0.03 && equal_power(0.1) > 0.15);
        assert!(smooth(0.9) > 0.97);
    }
}
