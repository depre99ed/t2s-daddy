//! Whether the game's radio plays, as the mixer shows it: the radio's group (1 by default, see
//! `radio-analyse.md`) sounds steadily in a vehicle while the radio plays, and falls silent when
//! the radio is turned off for good. Pure: it is given the group's level of
//! each tick.

use std::time::{Duration, Instant};

pub(crate) const GROUPS: usize = 64;

/// A level from this (about -45 dB) up is a radio that plays.
const ON_LEVEL: f32 = 0.0056;
/// A level below this (about -52 dB) is a silent radio.
const OFF_LEVEL: f32 = 0.0025;
/// The radio must have played this long, steadily, to count as on (a click is not a radio).
const ON_AFTER: Duration = Duration::from_millis(300);
/// And be silent this long to count as off. A dialogue, a call or the station list lowers the
/// radio for several seconds (7 to 9 s in the logs) and the music only follows it down (`fader.rs`):
/// only a longer silence is the radio turned off, and pauses the music.
const OFF_AFTER: Duration = Duration::from_millis(10_000);
/// A group sounds in a tick when at least this many of its frames did (nine make a tick).
const MIN_FRAMES: u16 = 2;

/// What the mixer carried during one tick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// The loudest sample of each group (linear, before our own silence).
    pub peak: [f32; GROUPS],
    /// The frames each group sounded in.
    pub frames: [u16; GROUPS],
}

impl Default for Window {
    fn default() -> Self {
        Window { peak: [0.0; GROUPS], frames: [0; GROUPS] }
    }
}

/// The radio's state with the delays that keep a click or a short silence from flipping it.
#[derive(Debug, Default)]
pub(crate) struct Presence {
    on: bool,
    loud_since: Option<Instant>,
    quiet_since: Option<Instant>,
}

impl Presence {
    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// The radio is not heard (out of the vehicle, paused): off at once.
    pub(crate) fn reset(&mut self) {
        *self = Presence::default();
    }

    /// One tick with the radio group's loudest sample and the frames it sounded in; `Some(state)`
    /// when the state flips.
    pub(crate) fn step(&mut self, now: Instant, peak: f32, frames: u16) -> Option<bool> {
        let level = if frames >= MIN_FRAMES { peak } else { 0.0 };
        if level >= ON_LEVEL {
            self.quiet_since = None;
            let since = *self.loud_since.get_or_insert(now);
            if !self.on && now.saturating_duration_since(since) >= ON_AFTER {
                self.on = true;
                return Some(true);
            }
        } else if level < OFF_LEVEL {
            self.loud_since = None;
            let since = *self.quiet_since.get_or_insert(now);
            if self.on && now.saturating_duration_since(since) >= OFF_AFTER {
                self.on = false;
                return Some(false);
            }
        } else {
            // Between the two: neither starts nor ends anything.
            self.loud_since = None;
            self.quiet_since = None;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &mut Presence, t0: Instant, from_ms: u64, to_ms: u64, peak: f32) -> Vec<(u64, bool)> {
        let mut flips = Vec::new();
        let mut t = from_ms;
        while t < to_ms {
            if let Some(s) = p.step(t0 + Duration::from_millis(t), peak, 9) {
                flips.push((t, s));
            }
            t += 50;
        }
        flips
    }

    #[test]
    fn the_radio_is_on_after_a_third_of_a_second_of_music() {
        let (mut p, t0) = (Presence::default(), Instant::now());
        assert_eq!(run(&mut p, t0, 0, 1000, 0.1), vec![(300, true)]);
        assert!(p.on());
    }

    #[test]
    fn a_click_is_not_a_radio_and_a_quiet_radio_is_one() {
        let (mut p, t0) = (Presence::default(), Instant::now());
        assert!(run(&mut p, t0, 0, 250, 0.1).is_empty());
        assert!(run(&mut p, t0, 250, 1000, 0.0).is_empty());
        // -41 dB: the radio before the list, low (the log's 17:34:42).
        assert_eq!(run(&mut p, t0, 1000, 1500, 0.009).len(), 1);
    }

    #[test]
    fn the_lists_silence_is_short_and_the_radio_off_is_not() {
        let (mut p, t0) = (Presence::default(), Instant::now());
        run(&mut p, t0, 0, 1000, 0.1);
        // The log's list: -65 dB for 2.7 s (17:34:50.5 to 53.2), then the radio again.
        assert!(run(&mut p, t0, 1000, 3700, 0.0006).is_empty());
        assert!(run(&mut p, t0, 3700, 4300, 0.1).is_empty());
        assert!(p.on());
        // A dialogue's fall of 9 s (the log's 18:09:10 to 19) does not end it either.
        assert!(run(&mut p, t0, 4300, 13_000, 0.0006).is_empty());
        assert!(run(&mut p, t0, 13_000, 13_300, 0.1).is_empty());
        // Silent for good: off after 10 s.
        assert_eq!(run(&mut p, t0, 13_300, 25_000, 0.0006), vec![(23_300, false)]);
    }

    #[test]
    fn in_between_levels_change_nothing_and_a_reset_is_off_at_once() {
        let (mut p, t0) = (Presence::default(), Instant::now());
        run(&mut p, t0, 0, 1000, 0.1);
        assert!(run(&mut p, t0, 1000, 5000, 0.004).is_empty());
        assert!(p.on());
        p.reset();
        assert!(!p.on());
        // A group that sounded in one frame only is not sounding.
        assert_eq!(p.step(t0 + Duration::from_secs(9), 0.5, 1), None);
    }

    /// Replays a probe log and prints when the radio would be heard on, and the group's level
    /// there: `LARP_REPLAY_LOG=<play.log> LARP_RADIO_GROUP=1 cargo test -p larp-hle replay_a_probe_log
    /// -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a probe log"]
    fn replay_a_probe_log() {
        let path = std::env::var("LARP_REPLAY_LOG").expect("LARP_REPLAY_LOG");
        let group: usize = std::env::var("LARP_RADIO_GROUP").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        let raw = std::fs::read_to_string(path).unwrap();
        // (time of day in ms, message) of the `radio probe:` lines, colour codes removed.
        let mut lines: Vec<(u64, String)> = Vec::new();
        for l in raw.lines() {
            let mut clean = String::new();
            let mut skip = false;
            for c in l.chars() {
                match (skip, c) {
                    (false, '\u{1b}') => skip = true,
                    (true, 'm') => skip = false,
                    (false, c) => clean.push(c),
                    _ => {}
                }
            }
            let Some((head, msg)) = clean.split_once("radio probe: ") else { continue };
            let time = head.split('T').nth(1).unwrap_or("").split('Z').next().unwrap_or("");
            let p: Vec<&str> = time.split([':', '.']).collect();
            if p.len() < 4 {
                continue;
            }
            let n = |i: usize| p[i].parse::<u64>().unwrap_or(0);
            let millis: u64 = p[3].chars().take(3).collect::<String>().parse().unwrap_or(0);
            lines.push((((n(0) * 60 + n(1)) * 60 + n(2)) * 1000 + millis, msg.to_owned()));
        }
        let (start, end) = (lines.first().unwrap().0, lines.last().unwrap().0);
        // (time, level of the group): the lines that do not name it are silence.
        let mut mixer: Vec<(u64, f32)> = Vec::new();
        for (t, m) in &lines {
            if let Some(rest) = m.strip_prefix("mixer (") {
                let body = rest.split_once(") ").unwrap().1;
                let mut level = 0.0f32;
                if body != "all silent" {
                    for g in body.split(", ") {
                        let mut it = g.split([' ', '(']).filter(|x| !x.is_empty());
                        let index: usize = it.next().unwrap()[1..].parse().unwrap();
                        let db: f32 = it.next().unwrap().parse().unwrap();
                        if index == group {
                            level = 10f32.powf(db / 20.0);
                        }
                    }
                }
                mixer.push((*t, level));
            }
        }
        let t0 = Instant::now();
        let mut presence = Presence::default();
        let (mut vehicle, mut e) = (false, 0);
        let (mut playing_ms, mut vehicle_ms) = (0u64, 0u64);
        let mut was = false;
        let mut normal = crate::radio::fader::Normal::default();
        let mut t = start;
        while t <= end {
            while e < lines.len() && lines[e].0 <= t {
                if let Some(rest) = lines[e].1.strip_prefix("seat ") {
                    vehicle = !rest.trim_end().ends_with("None");
                }
                e += 1;
            }
            let level = mixer.iter().find(|(mt, _)| *mt >= t && *mt - t < 1100).map_or(0.0, |(_, l)| *l);
            let now = t0 + Duration::from_millis(t - start);
            if !vehicle {
                presence.reset();
            } else if let Some(state) = presence.step(now, level, 9) {
                let s = (t / 1000) % 86400;
                println!("{:02}:{:02}:{:02}.{:03} radio {}", s / 3600, s / 60 % 60, s % 60, t % 1000, if state { "ON" } else { "OFF" });
            }
            let play = vehicle;
            // The music's share of its volume, as the follow gives it, once a second: the normal
            // level is learned from the log's seconds in a vehicle with the radio on.
            if vehicle && t % 1000 < 50 {
                for _ in 0..20 {
                    normal.step(level, presence.on());
                }
                if play {
                    let reference = normal.db() - crate::radio::fader::KNEE_DB;
                    let target = crate::radio::follow_share(presence.on(), level, reference);
                    let s = (t / 1000) % 86400;
                    println!("{:02}:{:02}:{:02}   g1 {:.0} dB ({}), normal {:.0} dB -> music at {:.0} dB", s / 3600, s / 60 % 60, s % 60, 20.0 * level.max(1e-6).log10(), if presence.on() { "followed" } else { "ignored" }, normal.db(), 20.0 * target.max(1e-6).log10());
                }
            }
            if play != was {
                let s = (t / 1000) % 86400;
                println!("{:02}:{:02}:{:02}.{:03}   music {}", s / 3600, s / 60 % 60, s % 60, t % 1000, if play { "plays" } else { "pauses" });
                was = play;
            }
            if play {
                playing_ms += 50;
            }
            if vehicle {
                vehicle_ms += 50;
            }
            t += 50;
        }
        println!("music would play {:.0} s of {:.0} s in a vehicle", playing_ms as f32 / 1000.0, vehicle_ms as f32 / 1000.0);
    }
}
