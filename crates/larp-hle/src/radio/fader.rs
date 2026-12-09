//! The arithmetic of the Spotify station's volume: fades in and out, the smoothing of a duck, and
//! the guess that finds a duck in the radio group's own level. Pure: no clock, no Windows.

use std::time::Duration;

/// A station fades in over this long (the game's own radio does not start with a bang).
pub(crate) const FADE_IN: Duration = Duration::from_millis(900);
/// And out over this long, then the app is paused.
pub(crate) const FADE_OUT: Duration = Duration::from_millis(600);
/// The deepest a duck goes (-12 dB).
pub(crate) const DUCK_FLOOR: f32 = 0.25;

/// A level from 0 (silent) to 1 (the volume asked for) that moves at a fixed speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fader {
    level: f32,
}

impl Fader {
    #[cfg(test)]
    pub(crate) fn level(&self) -> f32 {
        self.level
    }

    pub(crate) fn set(&mut self, level: f32) {
        self.level = level.clamp(0.0, 1.0);
    }

    /// Moves towards 1 (`up`) or 0 over `dt`; the new level.
    pub(crate) fn step(&mut self, dt: Duration, up: bool) -> f32 {
        let span = if up { FADE_IN } else { FADE_OUT };
        let delta = dt.as_secs_f32() / span.as_secs_f32();
        self.level = if up { (self.level + delta).min(1.0) } else { (self.level - delta).max(0.0) };
        self.level
    }

    /// Whether the level has still to move towards `up`'s end.
    #[cfg(test)]
    pub(crate) fn moving(&self, up: bool) -> bool {
        if up { self.level < 1.0 } else { self.level > 0.0 }
    }
}

/// What the app's volume is set to: the base volume, the fade (squared: the ear hears a fade on
/// a straight line as slow at the start and sudden at the end) and the duck.
pub(crate) fn volume(base: f32, fade: f32, duck: f32) -> f32 {
    (base * fade * fade * duck).clamp(0.0, 1.0)
}

/// A gain that falls quickly and rises slowly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Smoother {
    gain: f32,
}

impl Default for Smoother {
    fn default() -> Self {
        Smoother { gain: 1.0 }
    }
}

const ATTACK: Duration = Duration::from_millis(150);
const RELEASE: Duration = Duration::from_millis(900);

impl Smoother {
    #[cfg(test)]
    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    /// Moves towards `target` (0 to 1) over `dt`.
    pub(crate) fn step(&mut self, dt: Duration, target: f32) -> f32 {
        let target = target.clamp(0.0, 1.0);
        let span = if target < self.gain { ATTACK } else { RELEASE };
        let delta = dt.as_secs_f32() / span.as_secs_f32();
        self.gain = if target < self.gain { (self.gain - delta).max(target) } else { (self.gain + delta).min(target) };
        self.gain
    }
}

/// How many ticks of the radio group's level the duck guess remembers (1.5 s at 50 ms).
const MEMORY: usize = 30;
/// A drop this large (a factor, -6 dB) in the station's level, in no more than the memory, is a
/// duck and not the music's own dynamics.
const DROP: f32 = 0.5;
/// The duck ends when the level is back above this share of what it was.
const BACK: f32 = 0.7;
/// A duck lasts 20 s at most (a long quiet passage is not one).
const LONGEST: usize = 400;

/// A guess, not verified against the title: the game lowers the radio when a character speaks or
/// the phone rings, and the radio group's level (read before our own silence) shows it. A fast
/// fall of 6 dB or more is taken for a duck, which the Spotify volume then follows (down to
/// [`DUCK_FLOOR`]) until the level is back.
#[derive(Clone, Debug)]
pub(crate) struct DuckGuess {
    recent: [f32; MEMORY],
    at: usize,
    ducked: Option<(f32, usize)>,
}

impl Default for DuckGuess {
    fn default() -> Self {
        DuckGuess { recent: [0.0; MEMORY], at: 0, ducked: None }
    }
}

impl DuckGuess {
    /// One tick with the station's loudest sample (linear); the gain the app should have (1: no
    /// duck).
    pub(crate) fn step(&mut self, peak: f32) -> f32 {
        let before = self.recent.iter().copied().fold(0.0, f32::max);
        self.recent[self.at] = peak;
        self.at = (self.at + 1) % MEMORY;
        match &mut self.ducked {
            None => {
                if before > 0.0 && peak > 0.0 && peak < before * DROP {
                    self.ducked = Some((before, 0));
                    return (peak / before).clamp(DUCK_FLOOR, 1.0);
                }
                1.0
            }
            Some((reference, ticks)) => {
                *ticks += 1;
                if peak >= *reference * BACK || *ticks > LONGEST || peak <= 0.0 {
                    self.ducked = None;
                    // The memory holds the ducked level: forget it, or the next tick sees a rise
                    // and no fall, which is right, but a second duck would be judged against it.
                    self.recent = [peak; MEMORY];
                    return 1.0;
                }
                (peak / *reference).clamp(DUCK_FLOOR, 1.0)
            }
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = DuckGuess::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(50);

    #[test]
    fn a_fade_in_takes_its_time_and_stops_at_one() {
        let mut f = Fader::default();
        let mut ticks = 0;
        while f.moving(true) {
            f.step(TICK, true);
            ticks += 1;
            assert!(ticks < 100);
        }
        assert_eq!(ticks, 18, "0.9 s at 50 ms");
        assert_eq!(f.level(), 1.0);
        assert!(!f.moving(true) && f.moving(false));
    }

    #[test]
    fn a_fade_out_is_quicker_and_can_turn_back_half_way() {
        let mut f = Fader::default();
        f.set(1.0);
        for _ in 0..6 {
            f.step(TICK, false);
        }
        assert!((f.level() - 0.5).abs() < 1e-5, "{}", f.level());
        // The player is back on the station: it rises from where it was, not from zero.
        let up = f.step(TICK, true);
        assert!(up > 0.5 && up < 0.6);
        for _ in 0..30 {
            f.step(TICK, false);
        }
        assert_eq!(f.level(), 0.0);
    }

    #[test]
    fn the_volume_is_the_base_times_a_squared_fade_times_the_duck() {
        assert_eq!(volume(0.8, 0.0, 1.0), 0.0);
        assert!((volume(0.8, 1.0, 1.0) - 0.8).abs() < 1e-6);
        assert!((volume(0.8, 0.5, 0.5) - 0.1).abs() < 1e-6);
        assert_eq!(volume(2.0, 1.0, 1.0), 1.0, "never past full");
    }

    #[test]
    fn a_duck_falls_fast_and_rises_slowly() {
        let mut s = Smoother::default();
        let down = s.step(TICK, DUCK_FLOOR);
        assert!(down < 0.7, "{down}");
        for _ in 0..10 {
            s.step(TICK, DUCK_FLOOR);
        }
        assert_eq!(s.gain(), DUCK_FLOOR);
        let up = s.step(TICK, 1.0);
        assert!(up < 0.35, "{up}");
        for _ in 0..40 {
            s.step(TICK, 1.0);
        }
        assert_eq!(s.gain(), 1.0);
    }

    #[test]
    fn a_fast_fall_of_the_station_is_a_duck_and_a_slow_one_is_the_music() {
        // A steady radio, then a fall of 9 dB in one tick, held, then back.
        let mut d = DuckGuess::default();
        for _ in 0..40 {
            assert_eq!(d.step(0.2), 1.0);
        }
        let g = d.step(0.07);
        assert!(g < 0.4 && g >= DUCK_FLOOR, "{g}");
        for _ in 0..20 {
            assert!(d.step(0.07) < 0.4);
        }
        assert_eq!(d.step(0.19), 1.0, "back: the duck is over");
        assert_eq!(d.step(0.2), 1.0);
        // A quiet passage coming in slowly (-0.17 dB a tick, -4 dB in 1.25 s) is not one.
        let mut d = DuckGuess::default();
        let mut level = 0.2f32;
        for _ in 0..40 {
            d.step(level);
        }
        for _ in 0..25 {
            level *= 0.98;
            assert_eq!(d.step(level), 1.0);
        }
    }

    #[test]
    fn a_silent_radio_is_not_a_duck() {
        let mut d = DuckGuess::default();
        for _ in 0..40 {
            d.step(0.2);
        }
        assert_eq!(d.step(0.0), 1.0);
    }
}
