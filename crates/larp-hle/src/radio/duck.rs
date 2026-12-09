//! The music's ducking and the engine's state, from the mixer's groups. Pure: it is given the
//! levels of each tick (50 ms).
//!
//! The ducking works like a side-chain compressor: the sidechain is the sound of the game outside
//! the radio (voices, passers-by, road noise: every group but the master, the radio's, the
//! engine's and the pad's haptics), its usual level in the vehicle is learned (the 10th percentile
//! of the last 30 s: a voice or a passing car is not the usual level, a steady road noise is), and
//! the music goes down by
//! up to [`DEPTH_DB`] when the sidechain is [`MARGIN_DB`] above it and above [`ABS_MIN_DB`]. The
//! attack and the release are the volume thread's smoothing (`fader::Smoother`, 150 ms and 1.2 s).

use std::time::{Duration, Instant};

use super::presence::{GROUPS, Window};

/// The deepest duck by default, in dB (the floor is -12; `LARP_RADIO_DUCK_DB`).
pub(crate) const DEPTH_DB: f32 = 10.0;
/// The sidechain must be this far above its usual level to duck (the wobble of the ambience is not
/// a duck).
const MARGIN_DB: f32 = 8.0;
/// And above this level (about a voice at a low level) whatever the usual level is.
const ABS_MIN_DB: f32 = -36.0;
/// From the threshold, the duck deepens over this many dB (a smooth step: no corner).
const SPAN_DB: f32 = 12.0;
/// The usual level: this percentile of the sidechain's loudest of each 250 ms, over the last 30 s,
/// before anything is known the ring holds [`QUIET_DB`].
const RING: usize = 120;
const SLOT_TICKS: u32 = 5;
const PERCENTILE: usize = RING / 10;
const QUIET_DB: f32 = -50.0;
/// A duck that lasts this long (s) is taken as the way things are: the usual level is set to the
/// sidechain's and the music comes back.
const MAX_DUCK_S: f32 = 20.0;
/// A group counts in the sidechain from this peak (about -60 dB).
const GROUP_MIN: f32 = 0.001;
/// Ticks of 50 ms the sidechain is held (the loudest of 300 ms: a crackle is not a duck, a voice
/// is).
const HOLD: usize = 6;

/// The groups that are not the sidechain: the master (0 and 2 carry the same mix), the radio's,
/// the engine's, and the pad's haptics (62 and 63).
pub(crate) fn sidechain_mask(radio: usize, engine: Option<usize>) -> u64 {
    let mut mask = !0u64;
    for g in [0, 2, radio, 62, 63] {
        mask &= !(1u64 << g.min(63));
    }
    if let Some(e) = engine {
        mask &= !(1u64 << e.min(63));
    }
    mask
}

/// The sidechain's level in dB: the power of the groups of `mask` that sound this tick.
pub(crate) fn level_db(window: &Window, mask: u64) -> f32 {
    let mut power = 0.0f32;
    for i in 0..GROUPS {
        if mask >> i & 1 != 0 && window.frames[i] >= 2 && window.peak[i] > GROUP_MIN && window.peak[i].is_finite() {
            power += window.peak[i] * window.peak[i];
        }
    }
    10.0 * power.max(1e-9).log10()
}

/// The share of the music's volume the sidechain leaves (1: untouched), with its memory.
#[derive(Debug)]
pub(crate) struct Duck {
    recent: [f32; HOLD],
    at: usize,
    ring: [f32; RING],
    ring_at: usize,
    slot_max: f32,
    slot_ticks: u32,
    usual: f32,
    ducked_s: f32,
    /// The deepest duck (dB), 0 to 12.
    depth_db: f32,
}

impl Default for Duck {
    fn default() -> Self {
        Duck::with_depth(DEPTH_DB)
    }
}

impl Duck {
    pub(crate) fn with_depth(depth_db: f32) -> Self {
        Duck {
            recent: [-90.0; HOLD],
            at: 0,
            ring: [QUIET_DB; RING],
            ring_at: 0,
            slot_max: -90.0,
            slot_ticks: 0,
            usual: QUIET_DB,
            ducked_s: 0.0,
            depth_db: depth_db.clamp(0.0, 12.0),
        }
    }

    /// Out of a vehicle, engine off, music off: everything is forgotten and the share is 1.
    pub(crate) fn reset(&mut self) {
        *self = Duck::with_depth(self.depth_db);
    }

    /// The usual level learned (dB), for the probe.
    pub(crate) fn usual_db(&self) -> Option<f32> {
        Some(self.usual)
    }

    /// One tick of `dt` seconds with the sidechain's level (dB); the duck now in dB (0 to
    /// [`DEPTH_DB`]).
    pub(crate) fn step(&mut self, dt: f32, level_db: f32) -> f32 {
        self.recent[self.at] = level_db.clamp(-90.0, 20.0);
        self.at = (self.at + 1) % HOLD;
        let held = self.recent.iter().copied().fold(-90.0, f32::max);
        self.slot_max = self.slot_max.max(held);
        self.slot_ticks += 1;
        if self.slot_ticks >= SLOT_TICKS {
            self.ring[self.ring_at] = self.slot_max;
            self.ring_at = (self.ring_at + 1) % RING;
            self.slot_max = -90.0;
            self.slot_ticks = 0;
            let mut sorted = self.ring;
            sorted.sort_unstable_by(f32::total_cmp);
            self.usual = sorted[PERCENTILE];
        }
        let threshold = (self.usual + MARGIN_DB).max(ABS_MIN_DB);
        let x = ((held - threshold) / SPAN_DB).clamp(0.0, 1.0);
        let depth = self.depth_db * x * x * (3.0 - 2.0 * x);
        if depth > 0.5 {
            self.ducked_s += dt;
            if self.ducked_s > MAX_DUCK_S {
                // Too long to be an event: it is the ambience now.
                self.ring = [held; RING];
                self.usual = held;
                self.ducked_s = 0.0;
                return 0.0;
            }
        } else {
            self.ducked_s = 0.0;
        }
        depth
    }
}

/// The linear share of a duck in dB.
pub(crate) fn share(duck_db: f32) -> f32 {
    10f32.powf(-duck_db.clamp(0.0, 12.0) / 20.0)
}

/// A level from this (about -50 dB) is the engine's group sounding.
const ENGINE_LEVEL: f32 = 0.0032;
/// It must sound this long, steadily, to be an engine that runs (the start takes a few seconds
/// after the player sits down in the logs).
const ENGINE_ON_AFTER: Duration = Duration::from_millis(800);
/// And be silent this long to be an engine that stopped.
const ENGINE_OFF_AFTER: Duration = Duration::from_millis(3000);

/// Whether the vehicle's engine runs, from the engine's mixer group (12 in the logs: it starts to
/// sound 2 to 4 s after the player sits down and sounds all the way at -17 to -33 dB).
#[derive(Debug, Default)]
pub(crate) struct Engine {
    on: bool,
    loud_since: Option<Instant>,
    quiet_since: Option<Instant>,
}

impl Engine {
    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// Out of the vehicle: off at once.
    pub(crate) fn reset(&mut self) {
        *self = Engine::default();
    }

    /// One tick with the engine group's loudest sample and the frames it sounded in; `Some(state)`
    /// when the state flips.
    pub(crate) fn step(&mut self, now: Instant, peak: f32, frames: u16) -> Option<bool> {
        if frames >= 2 && peak >= ENGINE_LEVEL {
            self.quiet_since = None;
            let since = *self.loud_since.get_or_insert(now);
            if !self.on && now.saturating_duration_since(since) >= ENGINE_ON_AFTER {
                self.on = true;
                return Some(true);
            }
        } else {
            self.loud_since = None;
            let since = *self.quiet_since.get_or_insert(now);
            if self.on && now.saturating_duration_since(since) >= ENGINE_OFF_AFTER {
                self.on = false;
                return Some(false);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.05;

    fn run(d: &mut Duck, seconds: f32, db: f32) -> Vec<f32> {
        (0..(seconds / DT) as usize).map(|_| d.step(DT, db)).collect()
    }

    #[test]
    fn the_sidechain_leaves_out_the_master_the_radio_the_engine_and_the_haptics() {
        let mask = sidechain_mask(1, Some(12));
        for g in [0, 1, 2, 12, 62, 63] {
            assert_eq!(mask >> g & 1, 0, "g{g}");
        }
        for g in [3, 9, 11, 15] {
            assert_eq!(mask >> g & 1, 1, "g{g}");
        }
        let mut w = Window::default();
        w.peak[12] = 0.5;
        w.frames[12] = 9;
        w.peak[1] = 0.5;
        w.frames[1] = 9;
        assert!(level_db(&w, mask) < -80.0, "the engine and the radio are not the sidechain");
        w.peak[3] = 0.1;
        w.frames[3] = 9;
        assert!((level_db(&w, mask) - -20.0).abs() < 0.1);
    }

    #[test]
    fn a_constant_ambience_and_small_noises_do_not_duck() {
        let mut d = Duck::default();
        // The road at -48 dB for a minute, with wobbles of 5 dB.
        for i in 0..1200 {
            let db = -48.0 + if i % 7 < 3 { 5.0 } else { 0.0 };
            assert_eq!(d.step(DT, db), 0.0, "tick {i}");
        }
        // A noise to -38 dB (under the absolute threshold).
        assert!(run(&mut d, 2.0, -38.0).iter().all(|x| *x == 0.0));
        // A loud constant ambience ducks for a while (it is new), then is the usual level.
        let mut d = Duck::default();
        let loud = run(&mut d, 60.0, -20.0);
        assert!(loud[..100].iter().any(|x| *x > 5.0));
        assert!(loud[loud.len() - 600..].iter().all(|x| *x == 0.0), "the last 30 s are not ducked");
    }

    #[test]
    fn a_voice_ducks_by_up_to_ten_db_and_the_music_comes_back() {
        let mut d = Duck::default();
        run(&mut d, 20.0, -50.0);
        let voice = run(&mut d, 5.0, -22.0);
        let deepest = voice.iter().copied().fold(0.0, f32::max);
        assert!(deepest > 9.0 && deepest <= DEPTH_DB, "{deepest}");
        // It is over: the duck is gone within 300 ms of holding, and stays gone.
        let after = run(&mut d, 3.0, -50.0);
        assert!(after[8..].iter().all(|x| *x == 0.0), "back to the base volume");
        assert!(share(deepest) >= super::super::fader::FOLLOW_FLOOR, "never under -12 dB");
    }

    #[test]
    fn a_long_noise_is_given_up_and_the_volume_comes_back() {
        let mut d = Duck::default();
        run(&mut d, 20.0, -50.0);
        let noise = run(&mut d, 40.0, -25.0);
        assert!(noise[..100].iter().any(|x| *x > 5.0), "ducked at first");
        assert_eq!(*noise.last().unwrap(), 0.0, "and back at the base volume well before 40 s");
        // And a quiet moment afterwards is not read as an event.
        assert!(run(&mut d, 10.0, -50.0).iter().all(|x| *x == 0.0));
    }

    #[test]
    fn a_reset_forgets_everything() {
        let mut d = Duck::default();
        run(&mut d, 5.0, -50.0);
        run(&mut d, 1.0, -20.0);
        d.reset();
        assert_eq!(d.step(DT, -50.0), 0.0);
        assert_eq!(share(0.0), 1.0);
    }

    fn engine_run(e: &mut Engine, t0: Instant, from_ms: u64, to_ms: u64, peak: f32) -> Vec<(u64, bool)> {
        let mut flips = Vec::new();
        let mut t = from_ms;
        while t < to_ms {
            if let Some(s) = e.step(t0 + Duration::from_millis(t), peak, 9) {
                flips.push((t, s));
            }
            t += 50;
        }
        flips
    }

    #[test]
    fn the_engine_runs_when_its_group_sounds_and_stops_when_it_is_silent() {
        let (mut e, t0) = (Engine::default(), Instant::now());
        // Seated at 0, nothing for 3 s (the logs' 19:25:08 to 11), then the engine.
        assert!(engine_run(&mut e, t0, 0, 3000, 0.0).is_empty());
        assert!(!e.on());
        assert_eq!(engine_run(&mut e, t0, 3000, 5000, 0.04), vec![(3800, true)]);
        // Idle at -33 dB is an engine; a gap of a second is not a stop.
        assert!(engine_run(&mut e, t0, 5000, 6000, 0.022).is_empty());
        assert!(engine_run(&mut e, t0, 6000, 7000, 0.0).is_empty());
        assert!(e.on());
        assert!(engine_run(&mut e, t0, 7000, 8000, 0.04).is_empty());
        // Silent for good: off after 3 s.
        assert_eq!(engine_run(&mut e, t0, 8000, 13_000, 0.0), vec![(11_000, false)]);
        e.reset();
        assert!(!e.on());
    }

    /// Replays a probe log: `LARP_REPLAY_LOG=<play.log> cargo test -p larp-hle --release --lib
    /// replay_a_probe_log -- --ignored --nocapture`. Prints, per second in a vehicle, the
    /// sidechain, the usual level, the duck and the engine.
    #[test]
    #[ignore = "needs a probe log"]
    fn replay_a_probe_log() {
        let path = std::env::var("LARP_REPLAY_LOG").expect("LARP_REPLAY_LOG");
        let raw = std::fs::read_to_string(path).unwrap();
        let mask = sidechain_mask(1, Some(12));
        let mut car = false;
        let mut duck = Duck::default();
        let t0 = Instant::now();
        let mut engine = Engine::default();
        let mut clock = 0u64;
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
            if let Some(rest) = msg.strip_prefix("seat ") {
                car = !rest.trim_end().ends_with("None");
                duck.reset();
                engine.reset();
            }
            let Some(body) = msg.strip_prefix("mixer (").and_then(|r| r.split_once(") ")).map(|x| x.1) else { continue };
            if !car {
                continue;
            }
            let mut w = Window::default();
            if body != "all silent" {
                for g in body.split(", ") {
                    let mut it = g.split([' ', '(']).filter(|x| !x.is_empty());
                    let index: usize = it.next().unwrap()[1..].parse().unwrap();
                    let db: f32 = it.next().unwrap().parse().unwrap();
                    w.peak[index] = 10f32.powf(db / 20.0);
                    w.frames[index] = 9;
                }
            }
            clock += 1000;
            let now = t0 + Duration::from_millis(clock);
            // A second of the log is 20 ticks of the same window.
            let level = level_db(&w, mask);
            let mut depth = 0.0;
            for k in 0..20 {
                engine.step(now + Duration::from_millis(k * 50), w.peak[12], w.frames[12]);
                depth = duck.step(DT, level);
            }
            println!("{time} engine {} sidechain {level:.0} dB usual {:.0} dB duck {depth:.1} dB", if engine.on() { "on " } else { "off" }, duck.usual_db().unwrap_or(0.0));
        }
    }
}
