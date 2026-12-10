//! The folder's music as the game's own radio (`LARP_RADIO_MUSIC_XMA`, on by default, folder
//! source only).
//!
//! The title decodes its compressed streams through XMA contexts that the runner emulates
//! (`modules/audio.rs`, `step`): the decoded 16-bit blocks are written into the context's output
//! ring, and the title mixes them like any voice (cabin, muffling with a door open or outside,
//! spatialisation). When a context is the game's radio station and the mode is on, `step` hands
//! each full block it has just decoded to [`swap_block`], which writes our own samples over it:
//! the game then treats them as its station. Nothing is added to the mixer's groups.
//!
//! What this file holds:
//!
//! - the **recognition** ([`Detector`], pure): which running context is the radio. The title does
//!   not say, so it is a guess from the stream's shape and from when it started, see
//!   [`is_station`] and [`Detector::choose`]. `LARP_RADIO_XMA_CONTEXTS=<ids>` names the contexts
//!   by hand and turns the guess off;
//! - the **replacement** ([`Swap`], pure): reads the player's ring (48 kHz stereo,
//!   `ingame.rs`), resamples it to the context's rate and channel count, fades the game's own
//!   block out and ours in, and gives the block back. It takes no lock and allocates nothing: it
//!   runs on the XMA decoder thread, once per 256-byte block;
//! - the **probe** (`LARP_RADIO_PROBE=1`): a line when a context starts and stops, and one a
//!   second for those running.
//!
//! Whatever is not sure falls back on the game's own sound: no context chosen, the mode off, the
//! player's ring too short for a block: the block is left as the game decoded it.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::ingame::{self, MIXER_RATE, Ring, soft_limit};

/// Samples (all channels) in one output block of a context: 256 bytes of 16-bit PCM.
#[cfg(test)]
pub(crate) const BLOCK_SAMPLES: usize = 128;
/// No context.
const NONE: u32 = u32::MAX;
/// Contexts whose level the probe keeps (the title has fewer).
const LEVELS_LEN: usize = 512;

/// A stream is "long" from this many milliseconds (a station is one, a sound effect is not).
const LONG_MS: u64 = 15_000;
/// A stream that began up to this long before a station event is taken as the event's.
const BEFORE_MS: u64 = 1_500;
/// A stream that begins up to this long after a station event is taken as the event's.
const AFTER_MS: u64 = 2_500;

/// The game's own block fades out in this long as ours comes in (the cut is fast, as the game's
/// radio group's was) and back in this long once the music is over (the way the old cut came back).
const SHARE_UP_S: f32 = 0.15;
const SHARE_DOWN_S: f32 = 1.2;

// ---------------------------------------------------------------------------------------------
// The recognition.

/// What the title writes in a context when it enables it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub id: u32,
    pub rate: u32,
    pub channels: usize,
    /// The length of the input buffers, in packets of 2 KiB.
    pub packets: [u32; 2],
    /// Which inputs hold data (bit 0, bit 1).
    pub valid: u32,
    /// 255: forever.
    pub loops: u32,
    pub loop_end: bool,
    /// The context's output ring, in blocks.
    pub blocks: u32,
    /// The input buffers' device addresses.
    pub address: [u32; 2],
    /// What the packet headers count in the valid inputs, in milliseconds.
    pub est_ms: u64,
}

/// Whether a stream looks like a radio station: stereo, and long (the valid inputs hold at least
/// 15 s, or it loops for ever, or the title fills both of its buffers at once, as a stream that
/// is refilled does). A guess: ambient beds and music of the score look the same.
pub(crate) fn is_station(s: &Shape) -> bool {
    s.channels == 2 && (s.est_ms >= LONG_MS || s.loops == 255 || s.valid == 3)
}

#[derive(Clone, Copy, Debug)]
struct Run {
    shape: Shape,
    start_ms: u64,
}

/// Which running context is the game's radio.
#[derive(Debug, Default)]
pub(crate) struct Detector {
    running: Vec<Run>,
    /// The last thing that changes the station (a bumper press, the radio group rising), and when.
    event: Option<(u64, &'static str)>,
    picked: Option<u32>,
    forced: Vec<u32>,
    why: &'static str,
}

impl Detector {
    pub(crate) const fn new() -> Self {
        Detector { running: Vec::new(), event: None, picked: None, forced: Vec::new(), why: "" }
    }

    /// `LARP_RADIO_XMA_CONTEXTS`: these contexts are the radio, whatever they look like.
    pub(crate) fn force(&mut self, ids: Vec<u32>) {
        self.forced = ids;
    }

    pub(crate) fn started(&mut self, now_ms: u64, shape: Shape) {
        self.running.retain(|r| r.shape.id != shape.id);
        self.running.push(Run { shape, start_ms: now_ms });
    }

    /// The context's life so far in milliseconds, when it was running.
    pub(crate) fn stopped(&mut self, now_ms: u64, id: u32) -> Option<u64> {
        let at = self.running.iter().position(|r| r.shape.id == id)?;
        let run = self.running.swap_remove(at);
        if self.picked == Some(id) {
            self.picked = None;
        }
        Some(now_ms.saturating_sub(run.start_ms))
    }

    /// Something that changes the station happened (the player pressed LB or RB in a vehicle, the
    /// game's radio group rose from silence).
    pub(crate) fn event(&mut self, now_ms: u64, what: &'static str) {
        self.event = Some((now_ms, what));
    }

    /// The context to replace, if any, and why ([`Detector::why`]).
    ///
    /// 1. Named by hand: the first of them that runs.
    /// 2. A station-like stream that started within [`BEFORE_MS`] before or [`AFTER_MS`] after the
    ///    last station event: the latest such (a new station replaces the one before it).
    /// 3. Else the context chosen before, while it runs.
    /// 4. Else the only station-like stream running (the mode turned on while a station plays).
    pub(crate) fn choose(&mut self) -> Option<u32> {
        if !self.forced.is_empty() {
            self.picked = self.forced.iter().copied().find(|id| self.running.iter().any(|r| r.shape.id == *id));
            self.why = "named by LARP_RADIO_XMA_CONTEXTS";
            return self.picked;
        }
        if let Some((ev, what)) = self.event {
            let lo = ev.saturating_sub(BEFORE_MS);
            let hi = ev + AFTER_MS;
            let found = self.running.iter().filter(|r| is_station(&r.shape) && (lo..=hi).contains(&r.start_ms)).max_by_key(|r| r.start_ms).map(|r| r.shape.id);
            if let Some(id) = found {
                if self.picked != Some(id) {
                    self.picked = Some(id);
                    self.why = what;
                }
                return self.picked;
            }
        }
        if self.picked.is_some() {
            return self.picked;
        }
        let mut only = self.running.iter().filter(|r| is_station(&r.shape));
        if let (Some(r), None) = (only.next(), only.next()) {
            self.picked = Some(r.shape.id);
            self.why = "the only station-like stream";
        }
        self.picked
    }

    pub(crate) fn why(&self) -> &'static str {
        self.why
    }

    fn contexts(&self) -> impl Iterator<Item = &Run> {
        self.running.iter()
    }
}

/// `3, 7;12` into ids (anything that is not a number is left out, at most 64).
pub(crate) fn parse_contexts(raw: &str) -> Vec<u32> {
    raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter_map(|t| t.trim().parse::<u32>().ok()).filter(|&id| id != NONE).take(64).collect()
}

// ---------------------------------------------------------------------------------------------
// The replacement.

/// Where [`Swap`] reads our frames from (48 kHz stereo).
pub(crate) trait Source {
    /// Frames ready to be read.
    fn queued(&self) -> usize;
    /// The next frame (silence when there is none).
    fn pop(&mut self) -> [f32; 2];
    /// The gain the music is to be heard at (0 to 1): the volume and the fades.
    fn target(&self) -> f32;
}

/// What became of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swapped {
    /// Not touched (mode off, nothing to say).
    Left,
    /// Our frames were mixed in.
    Ours,
    /// The ring was short: the game's block was only turned down (or left, when not yet cut).
    Short,
}

/// One context's replacement state: the two source frames being interpolated, the position
/// between them, the gain reached and how far the game's own block is faded out.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Swap {
    prev: [f32; 2],
    next: [f32; 2],
    frac: f32,
    primed: bool,
    level: f32,
    /// 0: the game's block as it is, 1: ours only.
    share: f32,
}

impl Swap {
    #[cfg(test)]
    pub(crate) fn share(&self) -> f32 {
        self.share
    }

    /// Rewrites `block` (interleaved 16-bit samples of a context of `channels` and `rate`, as the
    /// game decoded them) with our music. `active`: the mode is on and the player is in a vehicle.
    ///
    /// Our frames are resampled from 48 kHz to `rate` (linear), mixed down to mono or kept as
    /// stereo, played at the gain the volume thread writes (a ramp across the block). The game's
    /// own samples count for `1 - share`. With fewer frames in the source than the block takes the
    /// block is left as it is while `share` is 0, and only turned down once the music has begun:
    /// a gap, never a burst of the station.
    pub(crate) fn process(&mut self, src: &mut impl Source, rate: u32, channels: usize, active: bool, block: &mut [i16]) -> Swapped {
        if !(1..=2).contains(&channels) || rate == 0 || block.len() < channels {
            return Swapped::Left;
        }
        let frames = block.len() / channels;
        if !active && self.share <= 0.0 {
            self.primed = false;
            self.level = 0.0;
            return Swapped::Left;
        }
        let step = MIXER_RATE / rate as f32;
        let target = src.target().clamp(0.0, 1.0);
        let silent = target <= 0.0 && self.level <= 0.0;
        // What the block takes: the frames it spans, one to interpolate with, and two to prime.
        let needed = (frames as f32 * step).ceil() as usize + 4;
        let up = 1.0 / (SHARE_UP_S * rate as f32);
        let down = 1.0 / (SHARE_DOWN_S * rate as f32);
        if !silent && src.queued() < needed {
            // Short: no frame is read. Before the music has begun the game's block stays whole.
            if self.share > 0.0 {
                for f in 0..frames {
                    self.share = if active { self.share } else { (self.share - down).max(0.0) };
                    let k = 1.0 - self.share;
                    for c in 0..channels {
                        block[f * channels + c] = (f32::from(block[f * channels + c]) * k) as i16;
                    }
                }
            }
            return Swapped::Short;
        }
        if !self.primed && !silent {
            self.prev = src.pop();
            self.next = src.pop();
            self.frac = 0.0;
            self.primed = true;
        }
        let from = self.level;
        for f in 0..frames {
            let ours = if silent {
                [0.0, 0.0]
            } else {
                let o = [self.prev[0] + (self.next[0] - self.prev[0]) * self.frac, self.prev[1] + (self.next[1] - self.prev[1]) * self.frac];
                self.frac += step;
                while self.frac >= 1.0 {
                    self.frac -= 1.0;
                    self.prev = self.next;
                    self.next = src.pop();
                }
                o
            };
            let g = from + (target - from) * (f + 1) as f32 / frames as f32;
            self.share = if active { (self.share + up).min(1.0) } else { (self.share - down).max(0.0) };
            let (own, game_k) = (self.share, 1.0 - self.share);
            let ours = [ours[0] * g * own, ours[1] * g * own];
            let at = f * channels;
            if channels == 2 {
                block[at] = to_i16(f32::from(block[at]) / 32768.0 * game_k + ours[0]);
                block[at + 1] = to_i16(f32::from(block[at + 1]) / 32768.0 * game_k + ours[1]);
            } else {
                block[at] = to_i16(f32::from(block[at]) / 32768.0 * game_k + 0.5 * (ours[0] + ours[1]));
            }
        }
        if !silent {
            self.level = target;
        }
        Swapped::Ours
    }
}

fn to_i16(x: f32) -> i16 {
    (soft_limit(x) * 32767.0).round().clamp(-32768.0, 32767.0) as i16
}

/// The player's ring as a [`Source`].
struct RingSource<'a>(&'a Ring);

impl Source for RingSource<'_> {
    fn queued(&self) -> usize {
        self.0.queued()
    }
    fn pop(&mut self) -> [f32; 2] {
        self.0.pop().unwrap_or([0.0, 0.0])
    }
    fn target(&self) -> f32 {
        self.0.gain_target()
    }
}

// ---------------------------------------------------------------------------------------------
// The state the decoder thread and the poll share.

static DETECTOR: Mutex<Detector> = Mutex::new(Detector::new());
/// The context to replace (`NONE`: none): what the decoder thread reads, once per block.
static CHOSEN: AtomicU32 = AtomicU32::new(NONE);
/// The mode is on and the player is in a vehicle.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static START: OnceLock<Instant> = OnceLock::new();
/// The loudest sample of each context's blocks since the probe's last line.
static LEVELS: [AtomicU32; LEVELS_LEN] = [const { AtomicU32::new(0) }; LEVELS_LEN];
static SWAPPED: AtomicU64 = AtomicU64::new(0);
static SHORT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn detector() -> std::sync::MutexGuard<'static, Detector> {
    DETECTOR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The settings: contexts named by hand.
pub(crate) fn configure(forced: Vec<u32>) {
    START.get_or_init(Instant::now);
    detector().force(forced);
}

/// The mode is on and the player is in a vehicle (set by the tick).
pub(crate) fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
}

/// A station event (a bumper press in a vehicle, the radio group rising).
pub(crate) fn event(what: &'static str) {
    let now = now_ms();
    let chosen = {
        let mut d = detector();
        d.event(now, what);
        d.choose()
    };
    publish(chosen);
}

/// Re-reads the choice (the tick).
pub(crate) fn refresh() {
    let chosen = detector().choose();
    publish(chosen);
}

fn publish(chosen: Option<u32>) {
    let new = chosen.unwrap_or(NONE);
    let old = CHOSEN.swap(new, Ordering::Relaxed);
    if old != new {
        let why = detector().why();
        match chosen {
            Some(id) => tracing::info!("radio music: XMA context {id} is taken for the game's radio ({why})"),
            None => tracing::info!("radio music: no XMA context is taken for the game's radio any more"),
        }
    }
}

/// A context was enabled: remembered, and the probe tells it.
pub(crate) fn started(shape: Shape, probe: bool) {
    let now = now_ms();
    let (chosen, since_event) = {
        let mut d = detector();
        d.started(now, shape);
        (d.choose(), d.event.map(|(t, what)| (now as i64 - t as i64, what)))
    };
    publish(chosen);
    if probe {
        tracing::info!(
            "radio probe: xma start ctx {}: {} Hz, {} ch, input0 {} packets, input1 {} packets, valid {:02b}, ~{:.1} s in the headers, loops {}{}, out ring {} blocks, data at {:#x} / {:#x}; {}; {}",
            shape.id,
            shape.rate,
            shape.channels,
            shape.packets[0],
            shape.packets[1],
            shape.valid,
            shape.est_ms as f32 / 1000.0,
            if shape.loops == 255 { "forever".to_owned() } else { shape.loops.to_string() },
            if shape.loop_end { " (loop end set)" } else { "" },
            shape.blocks,
            shape.address[0],
            shape.address[1],
            if is_station(&shape) { "looks like a station" } else { "does not look like a station" },
            match since_event {
                Some((ms, what)) => format!("{ms:+} ms from the last station event ({what})"),
                None => "no station event yet".to_owned(),
            }
        );
    }
}

/// A context was disabled; `decoded_ms` is the audio it made, `peak` its loudest sample.
pub(crate) fn stopped(id: u32, decoded_ms: u64, peak: i16, probe: bool) {
    let now = now_ms();
    let (lived, chosen) = {
        let mut d = detector();
        let lived = d.stopped(now, id);
        (lived, d.choose())
    };
    publish(chosen);
    if probe && let Some(lived) = lived {
        tracing::info!(
            "radio probe: xma stop ctx {id} after {:.1} s, {:.1} s decoded, loudest sample {:.0} dB{}",
            lived as f32 / 1000.0,
            decoded_ms as f32 / 1000.0,
            20.0 * (f32::from(peak.saturating_abs()).max(1.0) / 32768.0).log10(),
            if CHOSEN.load(Ordering::Relaxed) == id { " (the one taken)" } else { "" }
        );
    }
}

/// The decoder tells a context's loudest sample of a block (the probe's levels).
pub(crate) fn note_level(index: u32, peak: i16) {
    if let Some(slot) = LEVELS.get(index as usize) {
        slot.fetch_max(u32::from(peak.unsigned_abs()), Ordering::Relaxed);
    }
}

/// From the decoder thread, for a context's full block just decoded: replaces it with our music
/// when this context is the one taken and the mode is on. `true` when the block was changed.
/// Takes no lock, allocates nothing.
pub(crate) fn swap_block(index: u32, rate: u32, channels: usize, swap: &mut Swap, block: &mut [i16]) -> bool {
    if CHOSEN.load(Ordering::Relaxed) != index {
        return false;
    }
    let Some(ring) = ingame::ring() else { return false };
    match swap.process(&mut RingSource(ring), rate, channels, ACTIVE.load(Ordering::Relaxed), block) {
        Swapped::Left => false,
        Swapped::Ours => {
            SWAPPED.fetch_add(1, Ordering::Relaxed);
            true
        }
        Swapped::Short => {
            SHORT.fetch_add(1, Ordering::Relaxed);
            true
        }
    }
}

/// The probe's second: the contexts that run with their level, the one taken, and the blocks
/// swapped since the last line.
pub(crate) fn probe_second() {
    let swapped = SWAPPED.swap(0, Ordering::Relaxed);
    let short = SHORT.swap(0, Ordering::Relaxed);
    let chosen = CHOSEN.load(Ordering::Relaxed);
    let now = now_ms();
    let mut parts = Vec::new();
    for r in detector().contexts() {
        let id = r.shape.id;
        let peak = LEVELS.get(id as usize).map_or(0, |l| l.swap(0, Ordering::Relaxed));
        if parts.len() < 12 {
            parts.push(format!(
                "ctx {id}{} {}ch {} Hz {:.0} s up {:.0} dB{}",
                if id == chosen { "*" } else { "" },
                r.shape.channels,
                r.shape.rate,
                now.saturating_sub(r.start_ms) as f32 / 1000.0,
                20.0 * (peak.max(1) as f32 / 32768.0).log10(),
                if is_station(&r.shape) { " station-like" } else { "" }
            ));
        }
    }
    if parts.is_empty() && swapped == 0 && short == 0 {
        return;
    }
    tracing::info!(
        "radio probe: xma contexts running ({} shown, * is taken): {}; blocks swapped {swapped}, short {short} in the last second, taken {}, mode {}",
        parts.len(),
        if parts.is_empty() { "none".to_owned() } else { parts.join(", ") },
        if chosen == NONE { "none".to_owned() } else { chosen.to_string() },
        if ACTIVE.load(Ordering::Relaxed) { "on, in a vehicle" } else { "off or out of the vehicle" }
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn shape(id: u32) -> Shape {
        Shape { id, rate: 48_000, channels: 2, packets: [400, 0], valid: 1, loops: 0, loop_end: false, blocks: 8, address: [0x1000 * id, 0], est_ms: 60_000 }
    }

    // The recognition.

    #[test]
    fn a_station_is_stereo_and_long() {
        assert!(is_station(&shape(1)));
        assert!(!is_station(&Shape { channels: 1, ..shape(1) }), "voices and effects are mono");
        assert!(!is_station(&Shape { est_ms: 3_000, ..shape(1) }), "a short stereo sound is not a station");
        assert!(is_station(&Shape { est_ms: 3_000, loops: 255, ..shape(1) }), "forever is long");
        assert!(is_station(&Shape { est_ms: 500, valid: 3, ..shape(1) }), "a stream refilled from two buffers is long");
        assert!(!is_station(&Shape { est_ms: 14_999, ..shape(1) }));
    }

    #[test]
    fn the_stream_that_starts_with_a_station_event_is_the_radio_and_the_ambient_bed_is_not() {
        let mut d = Detector::new();
        d.started(1_000, shape(3)); // an ambient bed, long before
        d.started(30_000, shape(8));
        d.event(29_500, "bumper");
        assert_eq!(d.choose(), Some(8));
        assert_eq!(d.why(), "bumper");
    }

    #[test]
    fn the_event_may_come_after_the_stream_within_a_second_and_a_half() {
        let mut d = Detector::new();
        d.started(10_000, shape(5));
        d.started(10_500, Shape { channels: 1, ..shape(6) });
        d.event(11_400, "game radio on");
        assert_eq!(d.choose(), Some(5));
        let mut late = Detector::new();
        late.started(10_000, shape(5));
        late.started(40_000, shape(9)); // another station-like stream, far from the event
        late.event(11_400, "game radio on");
        assert_eq!(late.choose(), Some(5), "9 is 28 s away");
        let mut far = Detector::new();
        far.started(10_000, shape(5));
        far.started(40_000, shape(9));
        far.event(12_000, "bumper");
        far.event(20_000, "bumper");
        assert_eq!(far.choose(), None, "two stations-like streams and none near the event: no guess");
    }

    #[test]
    fn a_stream_that_starts_up_to_two_and_a_half_seconds_after_the_press_counts() {
        let mut d = Detector::new();
        d.event(5_000, "bumper");
        d.started(7_400, shape(2));
        assert_eq!(d.choose(), Some(2));
        let mut d = Detector::new();
        d.event(5_000, "bumper");
        d.started(7_600, shape(2));
        d.started(60_000, shape(3));
        assert_eq!(d.choose(), None);
    }

    #[test]
    fn a_new_station_replaces_the_one_before_and_the_old_stream_ending_changes_nothing() {
        let mut d = Detector::new();
        d.event(1_000, "bumper");
        d.started(1_200, shape(4));
        assert_eq!(d.choose(), Some(4));
        d.event(9_000, "bumper");
        d.started(9_300, shape(5));
        assert_eq!(d.choose(), Some(5));
        assert_eq!(d.stopped(9_900, 4), Some(8_700));
        assert_eq!(d.choose(), Some(5));
        assert_eq!(d.stopped(20_000, 5), Some(10_700));
        assert_eq!(d.choose(), None, "nothing runs");
    }

    #[test]
    fn the_only_station_like_stream_is_taken_when_the_mode_comes_on_late() {
        let mut d = Detector::new();
        d.started(0, shape(7));
        d.started(10, Shape { channels: 1, ..shape(8) });
        assert_eq!(d.choose(), Some(7));
        assert_eq!(d.why(), "the only station-like stream");
        let mut two = Detector::new();
        two.started(0, shape(7));
        two.started(10, shape(8));
        assert_eq!(two.choose(), None, "two candidates, no event: no guess");
    }

    #[test]
    fn contexts_named_by_hand_are_taken_whatever_they_look_like_and_nothing_else() {
        let mut d = Detector::new();
        d.force(parse_contexts("12, 3;9"));
        d.started(0, shape(7));
        assert_eq!(d.choose(), None);
        d.started(5, Shape { channels: 1, est_ms: 200, ..shape(9) });
        assert_eq!(d.choose(), Some(9), "a short mono stream, but named");
        d.started(6, shape(3));
        assert_eq!(d.choose(), Some(3), "the first of the list that runs");
        d.event(5, "bumper");
        assert_eq!(d.choose(), Some(3), "the guess is off");
    }

    #[test]
    fn the_list_of_contexts_is_read_leniently() {
        assert_eq!(parse_contexts("1,2 3;4"), vec![1, 2, 3, 4]);
        assert_eq!(parse_contexts("x, 5, -1, 4294967295"), vec![5]);
        assert!(parse_contexts("").is_empty());
        assert_eq!(parse_contexts(&"1 ".repeat(100)).len(), 64);
    }

    // The replacement.

    struct Frames {
        queue: VecDeque<[f32; 2]>,
        gain: f32,
        popped: usize,
    }

    impl Frames {
        fn constant(n: usize, v: [f32; 2], gain: f32) -> Self {
            Frames { queue: vec![v; n].into(), gain, popped: 0 }
        }
    }

    impl Source for Frames {
        fn queued(&self) -> usize {
            self.queue.len()
        }
        fn pop(&mut self) -> [f32; 2] {
            self.popped += 1;
            self.queue.pop_front().unwrap_or([0.0, 0.0])
        }
        fn target(&self) -> f32 {
            self.gain
        }
    }

    /// Blocks until the game's share is fully faded (it takes 0.15 s).
    fn settle(swap: &mut Swap, src: &mut Frames, rate: u32, channels: usize) {
        let mut game = [0i16; BLOCK_SAMPLES];
        for _ in 0..200 {
            game.fill(0);
            swap.process(src, rate, channels, true, &mut game);
        }
    }

    #[test]
    fn a_block_of_a_stereo_context_is_replaced_by_our_frames() {
        let mut src = Frames::constant(100_000, [0.5, -0.25], 1.0);
        let mut swap = Swap::default();
        settle(&mut swap, &mut src, 48_000, 2);
        assert_eq!(swap.share(), 1.0);
        let mut block = [1234i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, true, &mut block), Swapped::Ours);
        for pair in block.chunks_exact(2) {
            assert!((i32::from(pair[0]) - 16384).abs() <= 2 && (i32::from(pair[1]) + 8192).abs() <= 2, "{pair:?}");
        }
    }

    #[test]
    fn a_rate_of_44100_takes_48000_over_44100_source_frames_per_output_frame() {
        let mut src = Frames::constant(100_000, [0.5, 0.5], 1.0);
        let mut swap = Swap::default();
        let mut block = [0i16; BLOCK_SAMPLES];
        let blocks = 689; // 689 blocks of 64 frames are 44,096 frames: one second at 44.1 kHz
        for _ in 0..blocks {
            swap.process(&mut src, 44_100, 2, true, &mut block);
        }
        let expected = 64.0 * blocks as f32 * 48_000.0 / 44_100.0;
        assert!((src.popped as f32 - expected).abs() < 6.0, "{} popped for {expected}", src.popped);
    }

    #[test]
    fn a_rate_of_24000_takes_two_source_frames_per_output_frame_and_mono_takes_the_two_sides_mixed() {
        let mut src = Frames::constant(100_000, [0.4, 0.2], 1.0);
        let mut swap = Swap::default();
        let mut block = [0i16; BLOCK_SAMPLES];
        for _ in 0..100 {
            swap.process(&mut src, 24_000, 1, true, &mut block);
        }
        // A mono block has 128 frames: 100 blocks, 12,800 frames, 25,600 source frames (+ priming).
        assert!((src.popped as i64 - 25_600).abs() <= 4, "{}", src.popped);
        assert!(block.iter().all(|&s| (i32::from(s) - (0.3 * 32767.0) as i32).abs() <= 2), "{:?}", &block[..4]);
    }

    #[test]
    fn a_ramp_stays_a_ramp_after_resampling() {
        // A source that rises by 0.0001 a frame, played at 44.1 kHz: still rising, never jumping.
        let ramp: VecDeque<[f32; 2]> = (0..20_000).map(|i| [i as f32 * 0.00001; 2]).collect();
        let mut src = Frames { queue: ramp, gain: 1.0, popped: 0 };
        let mut swap = Swap { share: 1.0, level: 1.0, ..Swap::default() };
        let mut out = Vec::new();
        for _ in 0..40 {
            let mut block = [0i16; BLOCK_SAMPLES];
            swap.process(&mut src, 44_100, 2, true, &mut block);
            out.extend(block.chunks_exact(2).map(|p| p[0]));
        }
        assert!(out.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 16), "no jump");
        assert!(out[2559] > out[0] + 500, "and it does rise");
    }

    #[test]
    fn a_short_source_leaves_the_game_block_whole_before_the_music_begins() {
        let mut src = Frames::constant(10, [0.5, 0.5], 1.0);
        let mut swap = Swap::default();
        let mut block = [777i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, true, &mut block), Swapped::Short);
        assert!(block.iter().all(|&s| s == 777), "the game's sound, intact");
        assert_eq!(src.popped, 0, "nothing is read");
        assert_eq!(swap.share(), 0.0);
    }

    #[test]
    fn a_short_source_in_the_middle_of_the_music_is_a_gap_not_the_stations_burst() {
        let mut src = Frames::constant(100_000, [0.5, 0.5], 1.0);
        let mut swap = Swap::default();
        settle(&mut swap, &mut src, 48_000, 2);
        src.queue.clear();
        let mut block = [9000i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, true, &mut block), Swapped::Short);
        assert!(block.iter().all(|&s| s == 0), "{:?}", &block[..4]);
    }

    #[test]
    fn the_game_comes_back_slowly_when_the_mode_ends_and_a_context_out_of_the_mode_is_left_alone() {
        let mut src = Frames::constant(1_000_000, [0.5, 0.5], 1.0);
        let mut swap = Swap::default();
        let mut idle = [4321i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, false, &mut idle), Swapped::Left);
        assert!(idle.iter().all(|&s| s == 4321), "mode off: the game's block is untouched");
        settle(&mut swap, &mut src, 48_000, 2);
        src.gain = 0.0;
        let mut shares = Vec::new();
        for _ in 0..1000 {
            let mut game = [8000i16; BLOCK_SAMPLES];
            swap.process(&mut src, 48_000, 2, false, &mut game);
            shares.push(swap.share());
        }
        assert!(shares.windows(2).all(|w| w[1] <= w[0]), "a fall");
        assert!(shares[300] > 0.3, "slow: {}", shares[300]);
        // 1.2 s at 48 kHz is 900 blocks of 64 frames.
        assert_eq!(*shares.last().unwrap(), 0.0);
        let mut game = [8000i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, false, &mut game), Swapped::Left);
        assert!(game.iter().all(|&s| s == 8000));
    }

    #[test]
    fn the_game_goes_out_fast_as_ours_comes_in() {
        let mut src = Frames::constant(1_000_000, [0.0, 0.0], 1.0);
        let mut swap = Swap::default();
        let mut shares = Vec::new();
        for _ in 0..200 {
            let mut game = [10_000i16; BLOCK_SAMPLES];
            swap.process(&mut src, 48_000, 2, true, &mut game);
            shares.push(swap.share());
        }
        assert!(shares.windows(2).all(|w| w[1] >= w[0]));
        assert!(shares[60] > 0.3 && shares[130] == 1.0, "0.15 s is 112 blocks: {} {}", shares[60], shares[130]);
    }

    #[test]
    fn at_gain_zero_the_music_waits_in_the_source() {
        let mut src = Frames::constant(10_000, [0.5, 0.5], 0.0);
        let mut swap = Swap::default();
        let mut block = [0i16; BLOCK_SAMPLES];
        assert_eq!(swap.process(&mut src, 48_000, 2, true, &mut block), Swapped::Ours);
        assert_eq!(src.popped, 0, "nothing is consumed while it is not heard");
        assert!(block.iter().all(|&s| s == 0));
        src.gain = 1.0;
        swap.process(&mut src, 48_000, 2, true, &mut block);
        assert!(src.popped > 0);
    }

    #[test]
    fn the_fade_is_a_ramp_across_the_block() {
        let mut src = Frames::constant(100_000, [0.5, 0.5], 1.0);
        let mut swap = Swap { share: 1.0, ..Swap::default() };
        let mut block = [0i16; BLOCK_SAMPLES];
        swap.process(&mut src, 48_000, 2, true, &mut block);
        let left: Vec<i16> = block.chunks_exact(2).map(|p| p[0]).collect();
        assert!(left.windows(2).all(|w| w[1] >= w[0]) && left[0] < left[63] / 10 && (i32::from(left[63]) - 16384).abs() <= 2, "{left:?}");
    }

    #[test]
    fn the_sum_with_the_game_is_rounded_off_not_clipped() {
        let mut src = Frames::constant(100_000, [0.9, 0.9], 1.0);
        let mut swap = Swap { share: 0.5, level: 1.0, ..Swap::default() };
        let mut block = [32_000i16; BLOCK_SAMPLES];
        for _ in 0..4 {
            swap.process(&mut src, 48_000, 2, false, &mut block);
        }
        assert!(block.iter().all(|&s| s < 32_767), "{:?}", &block[..4]);
    }

    #[test]
    fn the_player_ring_is_a_source_and_a_flush_empties_it() {
        let gain = std::sync::Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let ring = Ring::new(gain);
        ring.push(&vec![[0.25, 0.5]; 500]);
        let mut src = RingSource(&ring);
        assert_eq!((src.queued(), src.target()), (500, 1.0));
        assert_eq!(src.pop(), [0.25, 0.5]);
        ring.flush();
        assert_eq!(src.queued(), 0);
        assert_eq!(src.pop(), [0.0, 0.0]);
        ring.push(&[[0.1, 0.1]; 3]);
        assert_eq!(src.pop(), [0.1, 0.1]);
    }
}
