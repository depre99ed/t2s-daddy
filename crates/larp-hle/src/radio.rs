//! Spotify as one of the game's radio stations, and the probe that finds out how the radio sounds.
//!
//! Off unless asked: without `LARP_SPOTIFY=1` and without `LARP_RADIO_PROBE=1` nothing here runs,
//! no thread starts, and the poll, the mixer and the vehicle code are as before.
//!
//! - The desktop Spotify app does the playing (`spotify.rs`: Windows' media controls, no web API,
//!   no capture, no overlay) and its sound stays in the app. We only turn its volume in Windows'
//!   mixer (`volume.rs`, `fader.rs`): a fade in on the station, a fade out and a pause on leaving
//!   it, a duck, the volume asked for (`LARP_SPOTIFY_VOLUME`), and the volume put back as it was
//!   when the game ends or dies.
//! - Which station the player is on is read from the game's mixer (`tracker.rs`): the radio's
//!   music sounds in mixer groups of its own. The station that becomes Spotify is learned: the
//!   keyboard key `LARP_SPOTIFY_LEARN_KEY` (F3) makes the station that played in the last
//!   seconds the Spotify station (written to `launcher.ini` as `LARP_SPOTIFY_STATION`). (The
//!   pad cannot do it: LB and RB change station at once in a vehicle, and the radio goes quiet
//!   while they are held.) The game's own music is faded out in those groups while Spotify plays
//!   (the hook in `haptics.rs`).
//! - Track skips: the keys `LARP_SPOTIFY_NEXT_KEY` (F2) and `LARP_SPOTIFY_PREV_KEY` (F1), and
//!   on the pad two short presses of the d-pad's left on the Spotify station (the title still
//!   gets both: the logs show that short presses of the d-pad's left do not change station).
//!   No pad button is held back or changed: LB and RB are the title's.
//! - `LARP_RADIO_PROBE=1` writes to the log (info, prefix `radio probe:`): the seat, every pad
//!   button, stick direction and key press with its duration, every second the mixer groups that
//!   carry sound, when a station-like group starts and stops, the station the tracker follows,
//!   and the words of a new group's header (to tell the stations apart later).

mod fader;
mod spotify;
mod tracker;
mod volume;

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use fader::DuckGuess;
use spotify::{Command, Source};

use crate::modules::gameinput::mouse::parse_vk;
use tracker::{Context, Decision, Event, GROUPS, Inputs, Left, Tracker, Window};

/// How long the vehicle state must stay the same before it is believed (the seat flickers when
/// getting in and out).
const SETTLE: Duration = Duration::from_millis(250);
/// The tracker's pace.
const TICK: Duration = Duration::from_millis(50);
/// How long the learning's notice shows.
const NOTICE: Duration = Duration::from_millis(3500);
/// A tap of the d-pad's left is at most this long, and the second comes at most this long after.
const TAP_MAX: Duration = Duration::from_millis(350);
const TAP_GAP: Duration = Duration::from_millis(450);

/// The pad's buttons by position (the same bits as the title's input reading; SDL's and
/// XInput's pads alike, L1 / R1 on a PlayStation pad), with the names the settings take.
const BUTTONS: &[(&str, u32)] = &[
    ("MENU", 0x1),
    ("VIEW", 0x2),
    ("A", 0x4),
    ("B", 0x8),
    ("X", 0x10),
    ("Y", 0x20),
    ("UP", 0x40),
    ("DOWN", 0x80),
    ("LEFT", 0x100),
    ("RIGHT", 0x200),
    ("LB", 0x400),
    ("RB", 0x800),
    ("L3", 0x1000),
    ("R3", 0x2000),
];
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LB: u32 = 0x400;
const RB: u32 = 0x800;

/// A button named in a setting: `LB`, `rb`, `dpad_left`, `L1`...; `None` for anything else.
#[cfg(test)]
pub(crate) fn button_bit(name: &str) -> Option<u32> {
    let name = name.trim().to_ascii_uppercase();
    let name = match name.as_str() {
        "L1" => "LB",
        "R1" => "RB",
        "L3" | "LS" | "LEFT_STICK" => "L3",
        "R3" | "RS" | "RIGHT_STICK" => "R3",
        "DPAD_UP" => "UP",
        "DPAD_DOWN" => "DOWN",
        "DPAD_LEFT" => "LEFT",
        "DPAD_RIGHT" => "RIGHT",
        other => other,
    };
    BUTTONS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit)
}

/// The settings, as the environment gives them (the launcher writes them to `launcher.ini`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Config {
    /// `LARP_SPOTIFY=1`.
    pub enabled: bool,
    /// `LARP_SPOTIFY_SOURCE`: empty, the liked songs; else a playlist.
    pub source: Source,
    /// `LARP_SPOTIFY_SHUFFLE=1`.
    pub shuffle: bool,
    /// `LARP_SPOTIFY_STATION`: the mixer groups of the station that becomes Spotify (a mask,
    /// `24` or `16,17,18`); `0`: not chosen yet.
    pub stations: u64,
    /// `LARP_SPOTIFY_VOLUME`: 0 to 100, the app's volume while the station plays (80).
    pub volume: f32,
    /// `LARP_SPOTIFY_DUCK=1`: lower Spotify when the game lowers its radio (a guess, off by default).
    pub duck: bool,
    /// `LARP_RADIO_PROBE=1`.
    pub probe: bool,
    /// `LARP_SPOTIFY_LEARN_KEY` (F3), `LARP_SPOTIFY_NEXT_KEY` (F2), `LARP_SPOTIFY_PREV_KEY` (F1):
    /// virtual keys; `None` for `none`.
    pub learn_key: Option<u8>,
    pub next_key: Option<u8>,
    pub prev_key: Option<u8>,
}

/// F5 to F12 are the runner's own (the capture, the recorder, the performance panel, the menu,
/// the save).
fn key_taken(vk: u8) -> bool {
    (0x74..=0x7b).contains(&vk)
}

fn flag(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("yes"))
}

const DEFAULT_VOLUME: f32 = 0.8;

impl Config {
    /// Reads the settings through `get` (the environment's lookup, or a test's).
    pub(crate) fn read(get: impl Fn(&str) -> Option<String>) -> Config {
        let source = match get("LARP_SPOTIFY_SOURCE") {
            None => Source::Liked,
            Some(raw) => spotify::parse_source_or_id(&raw).unwrap_or_else(|| {
                tracing::warn!(value = %raw.trim(), "spotify radio: LARP_SPOTIFY_SOURCE is not a playlist link; the liked songs play instead");
                Source::Liked
            }),
        };
        let stations = match get("LARP_SPOTIFY_STATION") {
            None => 0,
            Some(v) if v.trim().is_empty() => 0,
            Some(v) => tracker::parse_mask(&v).unwrap_or_else(|| {
                tracing::warn!(value = %v.trim(), "spotify radio: LARP_SPOTIFY_STATION is not a list of mixer groups (15 to 61); not chosen");
                0
            }),
        };
        let volume = match get("LARP_SPOTIFY_VOLUME").map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            None => DEFAULT_VOLUME,
            Some(v) => match v.parse::<f32>() {
                Ok(n) if n.is_finite() => (n / 100.0).clamp(0.0, 1.0),
                _ => {
                    tracing::warn!(value = %v, "spotify radio: LARP_SPOTIFY_VOLUME is not a number from 0 to 100; 80 is used");
                    DEFAULT_VOLUME
                }
            },
        };
        let key = |name: &str, default: &str| -> Option<u8> {
            let raw = get(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            match raw.as_deref() {
                None => parse_vk(default),
                Some(v) if v.eq_ignore_ascii_case("none") => None,
                Some(v) => match parse_vk(v) {
                    Some(vk) if !key_taken(vk) => Some(vk),
                    _ => {
                        tracing::warn!(name, value = v, default, "spotify radio: not a key that is free (F5 to F12 are the runner's), the default stays");
                        parse_vk(default)
                    }
                },
            }
        };
        Config {
            enabled: flag(get("LARP_SPOTIFY").as_deref()),
            source,
            shuffle: flag(get("LARP_SPOTIFY_SHUFFLE").as_deref()),
            stations,
            volume,
            duck: flag(get("LARP_SPOTIFY_DUCK").as_deref()),
            probe: flag(get("LARP_RADIO_PROBE").as_deref()),
            learn_key: key("LARP_SPOTIFY_LEARN_KEY", "F3"),
            next_key: key("LARP_SPOTIFY_NEXT_KEY", "F2"),
            prev_key: key("LARP_SPOTIFY_PREV_KEY", "F1"),
        }
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

fn config() -> &'static Config {
    CONFIG.get_or_init(|| Config::read(|k| std::env::var(k).ok()))
}

/// Whether the probe is on.
pub(crate) fn probing() -> bool {
    CONFIG.get().is_some_and(|c| c.probe)
}

/// Whether the vehicle seat has to be readable (`vehicle::install` keeps its base for it).
pub(crate) fn wants_vehicle_state() -> bool {
    let c = config();
    c.enabled || c.probe
}

/// Whether the long press and the station watch are on.
pub(crate) fn spotify_on() -> bool {
    CONFIG.get().is_some_and(|c| c.enabled)
}

/// Whether the mixer's hook has anything to do (it measures every group, and fades the station's).
pub(crate) fn mixer_wanted() -> bool {
    CONFIG.get().is_some_and(|c| c.enabled || c.probe)
}

// ---------------------------------------------------------------------------------------------
// The mixer's side: what each group carried, and the silence in the station's groups. These run
// on the title's mixer thread, once per group and frame, and take no lock.

/// The loudest sample of each group since the last tick, as f32 bits (a positive float's bits
/// order as the float does).
static PEAK: [AtomicU32; GROUPS] = [const { AtomicU32::new(0) }; GROUPS];
/// The frames each group carried sound in since the last tick.
static FRAMES: [AtomicU32; GROUPS] = [const { AtomicU32::new(0) }; GROUPS];
/// The gain the game's music is heard at, per group, as f32 bits (1: untouched).
static GAIN: [AtomicU32; GROUPS] = [const { AtomicU32::new(0x3f80_0000) }; GROUPS];
/// The groups the game's music is faded out in (a bit each).
static MUTE: AtomicU64 = AtomicU64::new(0);
/// The groups that carried sound in the frame before (to see one start).
static SOUNDED: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// How many headers of new groups the probe has written (it stops at a few dozen).
static DUMPS: AtomicU32 = AtomicU32::new(0);
const MAX_DUMPS: u32 = 120;
/// The gain moves this much a frame (about 300 ms from end to end at 187 frames a second).
const RAMP: f32 = 1.0 / 56.0;
/// A group sounds above this (about -55 dB).
const SOUND: f32 = 0.0018;

/// One group's frame, from the mixer's output step: `index` of `count`, and the loudest sample of
/// its channels (before anything of ours). Returns the gain the group is to be heard at now
/// (1: leave it): the station's own music fades out while Spotify plays, and back in after.
pub(crate) fn note_group(index: usize, count: usize, peak: f32) -> f32 {
    if index >= GROUPS {
        return 1.0;
    }
    COUNT.store(count.min(GROUPS), Ordering::Relaxed);
    if peak > 0.0 && peak.is_finite() {
        PEAK[index].fetch_max(peak.to_bits(), Ordering::Relaxed);
        if peak > SOUND {
            FRAMES[index].fetch_add(1, Ordering::Relaxed);
        }
    }
    let muted = MUTE.load(Ordering::Relaxed) >> index & 1 != 0;
    let gain = f32::from_bits(GAIN[index].load(Ordering::Relaxed));
    let next = if muted { (gain - RAMP).max(0.0) } else { (gain + RAMP).min(1.0) };
    if next != gain {
        GAIN[index].store(next.to_bits(), Ordering::Relaxed);
    }
    next
}

/// Whether group `index` started to sound with this frame (the probe writes its header then).
pub(crate) fn started(index: usize, peak: f32) -> bool {
    if index >= GROUPS || !probing() {
        return false;
    }
    let bit = 1u64 << index;
    let now = peak > SOUND;
    let before = if now { SOUNDED.fetch_or(bit, Ordering::Relaxed) } else { SOUNDED.fetch_and(!bit, Ordering::Relaxed) };
    now && before & bit == 0 && (13..=61).contains(&index) && DUMPS.load(Ordering::Relaxed) < MAX_DUMPS
}

/// The window of the mixer since the last call, for the tracker.
fn take_window() -> Window {
    let mut w = Window::default();
    for i in 0..GROUPS {
        w.peak[i] = f32::from_bits(PEAK[i].swap(0, Ordering::Relaxed));
        w.frames[i] = FRAMES[i].swap(0, Ordering::Relaxed).min(u32::from(u16::MAX)) as u16;
    }
    w
}

// ---------------------------------------------------------------------------------------------
// The long press, the double tap and the learning chord.

/// Which way a track skip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skip {
    Previous,
    Next,
}

/// Two short presses of one button in a row: only watched, the title still gets both.
#[derive(Debug, Default)]
pub(crate) struct DoubleTap {
    down_at: Option<Instant>,
    first_up: Option<Instant>,
    second: bool,
}

impl DoubleTap {
    /// One poll; `true` when the second short press has just been let go (once per pair).
    pub(crate) fn step(&mut self, now: Instant, down: bool, enabled: bool) -> bool {
        if !enabled {
            *self = DoubleTap::default();
            return false;
        }
        match (self.down_at, down) {
            (None, true) => {
                self.second = self.first_up.is_some_and(|t| now.saturating_duration_since(t) <= TAP_GAP);
                self.down_at = Some(now);
                false
            }
            (Some(t), false) => {
                self.down_at = None;
                if now.saturating_duration_since(t) > TAP_MAX {
                    self.first_up = None;
                    return false;
                }
                if self.second {
                    self.first_up = None;
                    self.second = false;
                    return true;
                }
                self.first_up = Some(now);
                false
            }
            (None, false) => {
                if self.first_up.is_some_and(|t| now.saturating_duration_since(t) > TAP_GAP) {
                    self.first_up = None;
                }
                false
            }
            (Some(_), true) => false,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The state the poll and the tick share.

/// A flag that follows a wanted state once it has been steady for [`SETTLE`].
#[derive(Debug, Default)]
pub(crate) struct Gate {
    current: bool,
    pending: Option<(bool, Instant)>,
}

impl Gate {
    /// One look at the wanted state; `Some(now_state)` when the gate flips.
    pub(crate) fn step(&mut self, now: Instant, wanted: bool) -> Option<bool> {
        if wanted == self.current {
            self.pending = None;
            return None;
        }
        let since = match self.pending {
            Some((w, t)) if w == wanted => t,
            _ => {
                self.pending = Some((wanted, now));
                now
            }
        };
        if now.saturating_duration_since(since) >= SETTLE {
            self.current = wanted;
            self.pending = None;
            Some(wanted)
        } else {
            None
        }
    }

    pub(crate) fn state(&self) -> bool {
        self.current
    }
}

struct Core {
    tracker: Tracker,
    inputs: Inputs,
    vehicle: Gate,
    duck: DuckGuess,
    /// The buttons down on the pads at the last poll.
    held: u32,
    list_hold: bool,
    last_tick: Option<Instant>,
    /// Spotify plays (the last order sent).
    playing: bool,
    tap: DoubleTap,
    keys_down: [bool; 3],
    notice: Option<(u64, Instant)>,
    /// What the probe knows between ticks.
    watch: Watch,
}

struct Watch {
    /// The station-like groups sounding at the last tick, and since when.
    sounding: u64,
    since: [Option<Instant>; GROUPS],
    /// The probe's second of mixer.
    second: Vec<(f32, u32)>,
    second_since: Option<Instant>,
    last_line: String,
}

static CORE: Mutex<Option<Core>> = Mutex::new(None);

fn with_core<R>(f: impl FnOnce(&mut Core) -> R) -> R {
    let mut guard = CORE.lock().unwrap_or_else(PoisonError::into_inner);
    let core = guard.get_or_insert_with(|| Core {
        tracker: Tracker::new(config().stations),
        inputs: Inputs::default(),
        vehicle: Gate::default(),
        duck: DuckGuess::default(),
        held: 0,
        list_hold: false,
        last_tick: None,
        playing: false,
        tap: DoubleTap::default(),
        keys_down: [false; 3],
        notice: None,
        watch: Watch { sounding: 0, since: [None; GROUPS], second: vec![(0.0, 0); GROUPS], second_since: None, last_line: String::new() },
    });
    f(core)
}

/// Whether the player is in a vehicle in play: no pause, menu, map or cut scene.
fn in_vehicle() -> bool {
    crate::vehicle::seat() != crate::vehicle::Seat::None && !crate::vehicle::is_cinematic_camera_active() && !crate::settings::is_open()
}

/// The poll's share while the F10 menu is open: the buttons are the menu's.
pub(crate) fn idle() {
    with_core(|c| {
        c.tap = DoubleTap::default();
        c.keys_down = [false; 3];
    });
}

/// The poll's share (called with the buttons down on all pads, once per poll): two short presses
/// of the d-pad's left on the Spotify station skip to the next track (sent to Spotify). The pads
/// are not changed.
pub(crate) fn filter(held: u32) {
    if !spotify_on() {
        return;
    }
    let now = Instant::now();
    let vehicle = in_vehicle();
    let fire = with_core(|core| core.tap.step(now, held & LEFT != 0, core.tracker.playing() && vehicle));
    if fire {
        skip(Skip::Next);
    }
}

fn skip(which: Skip) {
    tracing::info!(?which, "spotify radio: track skip");
    spotify::send(match which {
        Skip::Previous => Command::Previous,
        Skip::Next => Command::Next,
    });
}

/// The poll's keys (every key down, virtual keys): the learning key makes the station that played
/// in the last seconds the Spotify station, the next / previous keys skip a track on the Spotify
/// station. Returns the keys the title is not given.
pub(crate) fn keys(down: &[u8]) -> Vec<u8> {
    let c = config();
    let wanted = [c.learn_key, c.next_key, c.prev_key];
    let now = Instant::now();
    let vehicle = in_vehicle();
    let mut hide = Vec::new();
    let edges = with_core(|core| {
        let mut pressed = [false; 3];
        let mut edges = [false; 3];
        for (i, key) in wanted.iter().enumerate() {
            let Some(vk) = key else { continue };
            pressed[i] = down.contains(vk);
            edges[i] = pressed[i] && !core.keys_down[i];
            if pressed[i] {
                hide.push(*vk);
            }
        }
        core.keys_down = pressed;
        let on_station = core.tracker.selected() && vehicle;
        [edges[0], edges[1] && on_station, edges[2] && on_station]
    });
    if edges[0] {
        learn_station(now);
    }
    if edges[1] {
        skip(Skip::Next);
    }
    if edges[2] {
        skip(Skip::Previous);
    }
    hide
}

/// The learning key was pressed: the station that played in the last seconds becomes the Spotify station.
fn learn_station(now: Instant) {
    let french = larp_core::i18n::language() == "fr";
    let learned = with_core(|c| c.tracker.learn(now));
    let text = match learned {
        Some(mask) => {
            let list = tracker::mask_text(mask);
            tracing::info!(groups = %list, "spotify radio: this station is now the Spotify station");
            match crate::settings::write_runner_key("LARP_SPOTIFY_STATION", &list) {
                Ok(()) => tracing::info!(groups = %list, "spotify radio: LARP_SPOTIFY_STATION written to launcher.ini"),
                Err(e) => tracing::warn!(%e, "spotify radio: LARP_SPOTIFY_STATION not written (it holds for this run only)"),
            }
            if french { "Station Spotify enregistrée" } else { "Spotify station saved" }
        }
        None => {
            tracing::info!("spotify radio: no station to learn (no radio group sounded steadily in the last 3 seconds)");
            if french { "Aucune station à enregistrer : la radio doit jouer depuis une seconde" } else { "No station to save: the radio must have played for a second" }
        }
    };
    let tone = if learned.is_some() { larp_gpu::overlay::t2::menu::Tone::Ok } else { larp_gpu::overlay::t2::menu::Tone::Wait };
    let number = larp_gpu::overlay::t2::notice::show(text, tone);
    with_core(|c| c.notice = Some((number, now + NOTICE)));
}

// ---------------------------------------------------------------------------------------------
// The probe.

#[derive(Default)]
struct Probe {
    buttons: u32,
    triggers: u8,
    sticks: u8,
    keys: Vec<u8>,
    down_at: Vec<(String, Instant)>,
    seat: Option<crate::vehicle::Seat>,
    wheel: bool,
}

static PROBE: Mutex<Option<Probe>> = Mutex::new(None);

fn probe_down(p: &mut Probe, now: Instant, what: &str, name: String, seat: Option<crate::vehicle::Seat>) {
    tracing::info!("radio probe: {what} {name} down (seat {seat:?})");
    p.down_at.push((format!("{what} {name}"), now));
}

fn probe_up(p: &mut Probe, now: Instant, what: &str, name: &str) {
    let key = format!("{what} {name}");
    let held = p.down_at.iter().position(|(k, _)| *k == key).map(|i| p.down_at.swap_remove(i).1);
    match held {
        Some(t) => tracing::info!("radio probe: {key} up after {} ms", now.saturating_duration_since(t).as_millis()),
        None => tracing::info!("radio probe: {key} up"),
    }
}

/// The sticks' eight directions (a bit each, left stick then right stick: left, right, up, down),
/// with a margin so that a stick resting near the edge does not flicker.
fn stick_bits(old: u8, sticks: [f32; 4]) -> u8 {
    let mut bits = 0u8;
    for (n, (v, positive)) in [(sticks[0], false), (sticks[0], true), (sticks[1], true), (sticks[1], false), (sticks[2], false), (sticks[2], true), (sticks[3], true), (sticks[3], false)]
        .into_iter()
        .enumerate()
    {
        let signed = if positive { v } else { -v };
        let was = old >> n & 1 != 0;
        if signed > if was { 0.35 } else { 0.6 } {
            bits |= 1 << n;
        }
    }
    bits
}

const STICK_NAMES: [&str; 8] = ["LS left", "LS right", "LS up", "LS down", "RS left", "RS right", "RS up", "RS down"];

/// What the pads and the keyboard hold this poll, as the host gave it: the buttons down (OR of
/// all pads), the triggers past half (bit 0 left, bit 1 right), the keys down (virtual keys) and
/// the sticks (left x, y, right x, y, the largest of the pads). Remembered for the tick; with the
/// probe on, presses and releases go to the log with how long they lasted.
pub(crate) fn observe(buttons: u32, triggers: u8, keys: &[u8], sticks: [f32; 4]) {
    with_core(|c| c.held = buttons);
    if !probing() {
        return;
    }
    let now = Instant::now();
    let mut guard = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    let p = guard.get_or_insert_with(Probe::default);
    let seat = p.seat;
    let (old_buttons, old_triggers) = (p.buttons, p.triggers);
    for (name, bit) in BUTTONS {
        match (old_buttons & bit != 0, buttons & bit != 0) {
            (false, true) => probe_down(p, now, "pad", (*name).to_owned(), seat),
            (true, false) => probe_up(p, now, "pad", name),
            _ => {}
        }
    }
    for (name, bit) in [("LT", 1u8), ("RT", 2u8)] {
        match (old_triggers & bit != 0, triggers & bit != 0) {
            (false, true) => probe_down(p, now, "pad", name.to_owned(), seat),
            (true, false) => probe_up(p, now, "pad", name),
            _ => {}
        }
    }
    let bits = stick_bits(p.sticks, sticks);
    for (n, name) in STICK_NAMES.iter().enumerate() {
        match (p.sticks >> n & 1 != 0, bits >> n & 1 != 0) {
            (false, true) => probe_down(p, now, "pad", (*name).to_owned(), seat),
            (true, false) => probe_up(p, now, "pad", name),
            _ => {}
        }
    }
    p.sticks = bits;
    let old_keys = std::mem::take(&mut p.keys);
    for &vk in &keys[..keys.len().min(16)] {
        if !old_keys.contains(&vk) {
            probe_down(p, now, "key", crate::modules::gameinput::mouse::vk_name(vk), seat);
        }
    }
    for &vk in &old_keys {
        if !keys.contains(&vk) {
            probe_up(p, now, "key", &crate::modules::gameinput::mouse::vk_name(vk));
        }
    }
    p.keys = keys[..keys.len().min(16)].to_vec();
    p.buttons = buttons;
    p.triggers = triggers;
}

/// The `mixer` line: the groups that carried sound, with the loudest sample and the frames they
/// were heard in. `None` when no group did.
fn mixer_line(groups: &[(f32, u32)], count: usize) -> Option<String> {
    let heard: Vec<String> = groups
        .iter()
        .take(count)
        .enumerate()
        .filter(|(_, (peak, _))| *peak > 0.0005)
        .map(|(i, (peak, frames))| format!("g{i} {:.0} dB ({frames} fr)", 20.0 * peak.log10()))
        .collect();
    (!heard.is_empty()).then(|| heard.join(", "))
}

/// The mixer's description, once: its group count and the title's id of the haptics group with
/// the 16-bit values around it. The haptics group's id is only set once the pad's audio runs: it
/// reads `65535` (none) on this build, where the group is the last one, by its level.
pub(crate) fn probe_describe(count: usize, haptics_id: u16, around: &[u16]) {
    tracing::info!("radio probe: mixer has {count} groups; PadHaptics id {haptics_id} (65535: none, the last group is it by its level); 16-bit values around its id: {around:?}");
}

/// A group that has just started to sound: the words of its header and of the fields that name
/// its sends, to tell what the groups of the stations have in common and apart.
pub(crate) fn probe_started(index: usize, peak: f32, words: &[u32]) {
    DUMPS.fetch_add(1, Ordering::Relaxed);
    let hex: Vec<String> = words.iter().map(|w| format!("{w:08x}")).collect();
    tracing::info!("radio probe: group g{index} starts at {:.0} dB; words {}", 20.0 * peak.max(1e-6).log10(), hex.join(" "));
}

fn probe_tick(core: &mut Core, now: Instant, window: &Window, decision: &Decision, ctx: &Context) {
    let chain = core.tracker.chain();
    let w = &mut core.watch;
    // The station-like groups that start and stop sounding.
    let mut sounding = 0u64;
    for i in 13..=61usize {
        let sounds = window.peak[i] > SOUND && window.frames[i] >= 2;
        if sounds {
            sounding |= 1u64 << i;
        }
        let was = w.sounding >> i & 1 != 0;
        if sounds && !was {
            w.since[i] = Some(now);
            let age = ctx.input_age.map_or_else(|| "no station input yet".to_owned(), |a| format!("last station input {} ms ago", a.as_millis()));
            tracing::info!("radio probe: group g{i} starts ({:.0} dB), {age}{}", 20.0 * window.peak[i].log10(), if ctx.list_hold { ", list held" } else { "" });
        } else if !sounds && was {
            let lasted = w.since[i].take().map_or(0, |t| now.saturating_duration_since(t).as_millis());
            tracing::info!("radio probe: group g{i} stops after {lasted} ms");
        }
    }
    w.sounding = sounding;
    // A second of the mixer.
    for i in 0..GROUPS {
        w.second[i].0 = w.second[i].0.max(window.peak[i]);
        w.second[i].1 += u32::from(window.frames[i]);
    }
    let since = *w.second_since.get_or_insert(now);
    if now.saturating_duration_since(since) >= Duration::from_secs(1) {
        let line = mixer_line(&w.second, COUNT.load(Ordering::Relaxed));
        w.second = vec![(0.0, 0); GROUPS];
        w.second_since = Some(now);
        let text = line.unwrap_or_else(|| "all silent".to_owned());
        // A silence is told once, not every second.
        if !(text == "all silent" && w.last_line == text) {
            tracing::info!("radio probe: mixer ({} groups) {text}", COUNT.load(Ordering::Relaxed));
            if decision.spotify && chain != 0 {
                tracing::info!("radio probe: station {} follows, peak {:.0} dB", tracker::mask_text(chain), 20.0 * decision.peak.max(1e-6).log10());
            }
        }
        w.last_line = text;
    }
}

// ---------------------------------------------------------------------------------------------
// The poll and the install.

/// Once per input poll (any thread that polls, never the title's): the probe's seat line, the
/// tracker and what it decides. Paced to [`TICK`]; reads the mixer's counters and the pads' state.
pub(crate) fn tick() {
    let Some(c) = CONFIG.get() else { return };
    if !c.enabled && !c.probe {
        return;
    }
    let now = Instant::now();
    let proceed = with_core(|core| {
        if core.last_tick.is_some_and(|t| now.saturating_duration_since(t) < TICK) {
            false
        } else {
            core.last_tick = Some(now);
            true
        }
    });
    if !proceed {
        return;
    }
    let seat = crate::vehicle::seat();
    if c.probe {
        let wheel = crate::mousehook::is_radial_wheel_active();
        let mut guard = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
        let p = guard.get_or_insert_with(Probe::default);
        if p.seat != Some(seat) {
            tracing::info!("radio probe: seat {:?} -> {seat:?}", p.seat);
            p.seat = Some(seat);
        }
        if p.wheel != wheel {
            tracing::info!("radio probe: wheel {} (only read with LARP_MOUSE_CAMERA=direct)", if wheel { "open" } else { "closed" });
            p.wheel = wheel;
        }
    }
    let vehicle = in_vehicle();
    let window = take_window();
    let (decision, ctx, orders) = with_core(|core| {
        if let Some((number, _)) = core.notice.filter(|(_, until)| now >= *until) {
            larp_gpu::overlay::t2::notice::hide(number);
            core.notice = None;
        }
        core.vehicle.step(now, vehicle);
        let watched = LEFT | RIGHT | LB | RB;
        let list_hold = core.inputs.step(now, core.held, watched, LEFT);
        core.list_hold = list_hold;
        let ctx = Context { vehicle: core.vehicle.state(), list_hold, input_age: core.inputs.age(now) };
        let decision = core.tracker.step(now, &window, ctx);
        MUTE.store(decision.mute, Ordering::Relaxed);
        if c.probe {
            probe_tick(core, now, &window, &decision, &ctx);
        }
        let mut orders = Vec::new();
        if decision.spotify != core.playing {
            core.playing = decision.spotify;
            orders.push(decision.spotify);
        }
        if c.duck && core.playing {
            spotify::set_duck(core.duck.step(decision.peak));
        } else {
            core.duck.reset();
            spotify::set_duck(1.0);
        }
        (decision, ctx, orders)
    });
    if c.enabled {
        if let Some(event) = decision.event {
            log_event(event, &ctx);
        }
        for play in orders {
            if play {
                spotify::send(Command::Play { source: c.source.clone(), shuffle: c.shuffle });
            } else {
                spotify::send(Command::Pause);
            }
        }
    }
}

fn log_event(event: Event, ctx: &Context) {
    match event {
        Event::Entered => tracing::info!("spotify radio: on the Spotify station, playing"),
        Event::Adopted(mask) => tracing::info!(groups = %tracker::mask_text(mask), "spotify radio: the station handed over to a new mixer group, followed"),
        Event::Suspended => tracing::info!(list = ctx.list_hold, "spotify radio: the station is silent (the list is open), Spotify fades out"),
        Event::Resumed => tracing::info!("spotify radio: the station is back, Spotify fades in"),
        Event::Left(Left::Vehicle) => tracing::info!("spotify radio: out of the vehicle or paused, Spotify fades out"),
        Event::Left(Left::Foreign) => tracing::info!("spotify radio: another station, Spotify fades out"),
        Event::Left(Left::Gone) => tracing::info!("spotify radio: the radio is silent, Spotify fades out"),
    }
}

/// Reads the settings and starts what they ask for (nothing without `LARP_SPOTIFY=1` or
/// `LARP_RADIO_PROBE=1`). Before the title runs.
pub fn install() {
    let c = config();
    if !c.enabled && !c.probe {
        return;
    }
    if c.enabled {
        spotify::start(c.volume);
        tracing::info!(
            source = %c.source.uri(),
            shuffle = c.shuffle,
            stations = %tracker::mask_text(c.stations),
            volume = c.volume,
            duck = c.duck,
            learn_key = ?c.learn_key.map(crate::modules::gameinput::mouse::vk_name),
            next_key = ?c.next_key.map(crate::modules::gameinput::mouse::vk_name),
            prev_key = ?c.prev_key.map(crate::modules::gameinput::mouse::vk_name),
            "spotify radio: on. Listen to the station you want, then press the learning key (F3 by default) to save it as the Spotify station; next / previous track: F2 / F1, or two short presses of d-pad left{}",
            if c.stations == 0 { " (no station chosen yet)" } else { "" }
        );
    }
    if c.probe {
        tracing::info!("radio probe: on (seat, pad, stick and key presses with their durations, the mixer's groups once a second, groups that start and stop)");
    }
}

/// The game ends (every exit path): Spotify is paused if the station played and its volume is
/// put back as it was.
pub fn shutdown() {
    if spotify_on() {
        spotify::stop();
    }
}

/// The runner started as the volume helper (`--radio-restore <pid> <volume>`): it waits for that
/// process to end and sets Spotify's volume back. `true` when it was one (the caller returns).
pub fn restore_helper(args: &[String]) -> bool {
    match volume::parse_helper(args) {
        Some((pid, volume)) => {
            volume::run_helper(pid, volume);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn nothing_set_means_everything_off() {
        let c = Config::read(env(&[]));
        assert!(!c.enabled && !c.probe && !c.shuffle && !c.duck);
        assert_eq!(c.source, Source::Liked);
        assert_eq!(c.stations, 0);
        assert_eq!(c.volume, 0.8);
        assert_eq!((c.learn_key, c.next_key, c.prev_key), (Some(0x72), Some(0x71), Some(0x70)), "F3, F2, F1");
    }

    #[test]
    fn the_launchers_keys_are_read() {
        let c = Config::read(env(&[
            ("LARP_SPOTIFY", "1"),
            ("LARP_SPOTIFY_SOURCE", "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"),
            ("LARP_SPOTIFY_SHUFFLE", "1"),
            ("LARP_SPOTIFY_STATION", " 16, 17,18 "),
            ("LARP_SPOTIFY_LEARN_KEY", "f4"),
            ("LARP_SPOTIFY_NEXT_KEY", "none"),
            ("LARP_SPOTIFY_VOLUME", "65"),
            ("LARP_SPOTIFY_DUCK", "1"),
            ("LARP_RADIO_PROBE", "1"),
        ]));
        assert!(c.enabled && c.shuffle && c.probe && c.duck);
        assert_eq!(c.source, Source::Context("playlist:37i9dQZF1DXcBWIGoYBM5M".into()));
        assert_eq!(tracker::mask_text(c.stations), "16,17,18");
        assert_eq!(c.volume, 0.65);
        assert_eq!((c.learn_key, c.next_key, c.prev_key), (Some(0x73), None, Some(0x70)));
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let c = Config::read(env(&[
            ("LARP_SPOTIFY", "0"),
            ("LARP_SPOTIFY_SOURCE", "javascript:alert(1)"),
            ("LARP_SPOTIFY_STATION", "x"),
            ("LARP_SPOTIFY_VOLUME", "loud"),
            ("LARP_SPOTIFY_LEARN_KEY", "F10"),
            ("LARP_SPOTIFY_NEXT_KEY", ""),
            ("LARP_SPOTIFY_PREV_KEY", "banana"),
        ]));
        assert!(!c.enabled);
        assert_eq!(c.source, Source::Liked);
        assert_eq!(c.stations, 0);
        assert_eq!(c.volume, 0.8);
        assert_eq!((c.learn_key, c.next_key, c.prev_key), (Some(0x72), Some(0x71), Some(0x70)), "the runner's F10 and a non-key fall back");
        // Past the ends, the volume stops at them; a group that is not a station's is refused.
        let c = Config::read(env(&[("LARP_SPOTIFY_VOLUME", "250"), ("LARP_SPOTIFY_STATION", "63")]));
        assert_eq!((c.volume, c.stations), (1.0, 0));
        assert_eq!(Config::read(env(&[("LARP_SPOTIFY_VOLUME", "-5")])).volume, 0.0);
    }

    #[test]
    fn button_names_come_to_the_titles_bits() {
        assert_eq!(button_bit("lb"), Some(LB));
        assert_eq!(button_bit(" Right "), Some(0x200));
        assert_eq!(button_bit("nope"), None);
        assert_eq!(button_bit("dpad_left"), Some(LEFT));
        assert_eq!(RB, button_bit("R1").unwrap());
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn two_short_presses_in_a_row_skip_once_and_a_hold_or_a_slow_pair_does_not() {
        let t0 = Instant::now();
        let mut d = DoubleTap::default();
        let fired = |d: &mut DoubleTap, ms: u64, down: bool| d.step(at(t0, ms), down, true);
        // The log's pair: 110 ms down, 90 ms apart.
        assert!(!fired(&mut d, 0, true));
        assert!(!fired(&mut d, 110, false));
        assert!(!fired(&mut d, 200, true));
        assert!(fired(&mut d, 320, false), "on the second let go");
        // A third press is the first of the next pair.
        assert!(!fired(&mut d, 400, true));
        assert!(!fired(&mut d, 500, false));
        // Too slow between the two.
        let mut d = DoubleTap::default();
        assert!(!fired(&mut d, 0, true));
        assert!(!fired(&mut d, 100, false));
        assert!(!fired(&mut d, 700, true));
        assert!(!fired(&mut d, 800, false));
        // A hold is not a tap (the list), nor is a tap after one.
        let mut d = DoubleTap::default();
        assert!(!fired(&mut d, 0, true));
        assert!(!fired(&mut d, 900, false));
        assert!(!fired(&mut d, 1000, true));
        assert!(!fired(&mut d, 1100, false));
        // Out of context it forgets.
        let mut d = DoubleTap::default();
        assert!(!d.step(at(t0, 0), true, true));
        assert!(!d.step(at(t0, 100), false, true));
        assert!(!d.step(at(t0, 150), true, false));
        assert!(!d.step(at(t0, 250), false, true), "the first press was forgotten");
    }

    #[test]
    fn the_gate_waits_for_a_steady_state() {
        let t0 = Instant::now();
        let mut g = Gate::default();
        assert_eq!(g.step(at(t0, 0), true), None);
        // A flicker: wanted again false before the settle time.
        assert_eq!(g.step(at(t0, 100), false), None);
        assert_eq!(g.step(at(t0, 200), true), None);
        assert_eq!(g.step(at(t0, 449), true), None);
        assert!(!g.state());
        assert_eq!(g.step(at(t0, 450), true), Some(true));
        assert!(g.state());
        assert_eq!(g.step(at(t0, 500), true), None);
        assert_eq!(g.step(at(t0, 600), false), None);
        assert_eq!(g.step(at(t0, 850), false), Some(false));
    }

    #[test]
    fn the_mixer_line_lists_only_the_groups_that_carry_sound() {
        let mut groups = vec![(0.0f32, 0u32); GROUPS];
        assert_eq!(mixer_line(&groups, 5), None);
        groups[2] = (0.1, 187);
        groups[3] = (0.0001, 187);
        groups[4] = (1.0, 10);
        assert_eq!(mixer_line(&groups, 5).as_deref(), Some("g2 -20 dB (187 fr), g4 0 dB (10 fr)"));
        // A group past the count is not told.
        assert_eq!(mixer_line(&groups, 3).as_deref(), Some("g2 -20 dB (187 fr)"));
    }

    #[test]
    fn the_sticks_are_four_directions_each_with_a_margin() {
        assert_eq!(stick_bits(0, [0.0; 4]), 0);
        assert_eq!(stick_bits(0, [0.0, 0.0, 0.7, 0.0]), 1 << 5, "right stick right");
        assert_eq!(stick_bits(0, [0.0, 0.0, -0.7, 0.0]), 1 << 4, "right stick left");
        assert_eq!(stick_bits(0, [0.0, 0.7, 0.0, 0.0]), 1 << 2, "left stick up");
        assert_eq!(stick_bits(0, [0.0, 0.0, 0.0, -0.9]), 1 << 7, "right stick down");
        // Past the edge only once it is well out, and until it is well back.
        assert_eq!(stick_bits(0, [0.0, 0.0, 0.5, 0.0]), 0);
        assert_eq!(stick_bits(1 << 5, [0.0, 0.0, 0.5, 0.0]), 1 << 5);
        assert_eq!(stick_bits(1 << 5, [0.0, 0.0, 0.3, 0.0]), 0);
    }

    #[test]
    fn the_stations_music_fades_out_and_back_a_third_of_a_second_either_way() {
        // Group 40 is ours alone in this test (the statics are shared).
        let g = 40usize;
        MUTE.store(0, Ordering::Relaxed);
        assert_eq!(note_group(g, 64, 0.1), 1.0);
        MUTE.fetch_or(1 << g, Ordering::Relaxed);
        let mut frames = 0;
        let mut last = 1.0;
        loop {
            let gain = note_group(g, 64, 0.1);
            assert!(gain <= last);
            last = gain;
            frames += 1;
            if gain == 0.0 {
                break;
            }
            assert!(frames < 200);
        }
        assert!((55..=57).contains(&frames), "{frames} frames");
        assert_eq!(note_group(g, 64, 0.1), 0.0, "stays silent");
        MUTE.fetch_and(!(1 << g), Ordering::Relaxed);
        assert!(note_group(g, 64, 0.1) > 0.0 && note_group(g, 64, 0.1) < 0.1);
        for _ in 0..60 {
            note_group(g, 64, 0.1);
        }
        assert_eq!(note_group(g, 64, 0.1), 1.0);
        // The peak is counted before the gain, and a group out of range is left alone.
        let w = take_window();
        assert!(w.peak[g] >= 0.1 && w.frames[g] > 100);
        assert_eq!(note_group(99, 64, 0.5), 1.0);
    }
}
