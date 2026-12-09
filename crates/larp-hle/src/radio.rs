//! Spotify as one of the game's radio stations, and the probe that finds which one.
//!
//! Off unless asked: without `LARP_SPOTIFY=1` and without `LARP_RADIO_PROBE=1` nothing here runs,
//! no thread starts, and the poll, the mixer and the vehicle code are as before.
//!
//! - The desktop Spotify app does the playing (`spotify.rs`: Windows' media controls, no web API,
//!   no overlay). While the player sits in a vehicle on the chosen station
//!   (`LARP_SPOTIFY_STATION`), the app plays and the station's own music is silenced; leaving
//!   the station, the vehicle, pausing or opening the F10 menu pauses the app.
//! - Holding the previous / next station button [`LONG_PRESS`] skips to the previous / next track
//!   without changing station. A short press is never swallowed: the button is held back from the
//!   title while it may become a long press, and given back as a short tap when it is let go
//!   in time ([`HoldTap`]). Only on the Spotify station, in a vehicle, outside pause, wheel and menus.
//! - `LARP_RADIO_PROBE=1` writes to the log (info, prefix `radio probe:`): the seat, every pad
//!   button and key press with its duration, and every second the mixer groups that carry sound.
//!   It is how the current station and the radio's mixer group get found, as neither is known yet:
//!   [`current_station`] and [`radio_group`] answer `None` until then, and everything that
//!   depends on them stays inert (no Spotify start, no silencing, no long press).

mod spotify;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use spotify::{Command, Source};

/// How long a station button is held before it skips a track instead of changing station.
pub(crate) const LONG_PRESS: Duration = Duration::from_millis(500);
/// How long a short press, held back meanwhile, is given back to the title (a few of its frames).
const TAP_REPLAY: Duration = Duration::from_millis(70);
/// How long the state wanted must stay the same before Spotify is told (the seat flickers when
/// getting in and out).
const SETTLE: Duration = Duration::from_millis(250);
/// The probe's and the station watch's pace.
const TICK: Duration = Duration::from_millis(50);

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
const LB: u32 = 0x400;
const RB: u32 = 0x800;

/// A button named in a setting: `LB`, `rb`, `dpad_left`, `L1`...; `None` for anything else.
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

/// The names of the buttons in `mask`, as the probe prints them (`LB+A`).
fn button_names(mask: u32) -> String {
    let names: Vec<&str> = BUTTONS.iter().filter(|(_, bit)| mask & bit != 0).map(|(n, _)| *n).collect();
    names.join("+")
}

/// The settings, as the environment gives them (the launcher writes them to `launcher.ini`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Config {
    /// `LARP_SPOTIFY=1`.
    pub enabled: bool,
    /// `LARP_SPOTIFY_SOURCE`: empty, the liked songs; else a playlist.
    pub source: Source,
    /// `LARP_SPOTIFY_SHUFFLE=1`.
    pub shuffle: bool,
    /// `LARP_SPOTIFY_STATION`: the station that becomes Spotify; `None`: not chosen yet.
    pub station: Option<u32>,
    /// `LARP_RADIO_PROBE=1`.
    pub probe: bool,
    /// `LARP_RADIO_PREV_BUTTON` (default LB) and `LARP_RADIO_NEXT_BUTTON` (default RB): the
    /// previous / next station buttons, as bits. The defaults are a guess to confirm with the
    /// probe.
    pub prev: u32,
    pub next: u32,
}

fn flag(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("yes"))
}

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
        let station = get("LARP_SPOTIFY_STATION").and_then(|v| v.trim().parse::<u32>().ok());
        let button = |key: &str, default: u32| match get(key) {
            None => default,
            Some(v) if v.trim().is_empty() => default,
            Some(v) => button_bit(&v).unwrap_or_else(|| {
                tracing::warn!(key, value = %v.trim(), "spotify radio: not a button name, the default stays");
                default
            }),
        };
        Config {
            enabled: flag(get("LARP_SPOTIFY").as_deref()),
            source,
            shuffle: flag(get("LARP_SPOTIFY_SHUFFLE").as_deref()),
            station,
            probe: flag(get("LARP_RADIO_PROBE").as_deref()),
            prev: button("LARP_RADIO_PREV_BUTTON", LB),
            next: button("LARP_RADIO_NEXT_BUTTON", RB),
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

// ---------------------------------------------------------------------------------------------
// What is not known yet: the current station and the radio's mixer group.

/// The station the title plays now, as its index on the radio wheel, when it is known.
///
/// NOT KNOWN YET: where the title keeps it is what the probe is for. Until it is wired, this
/// answers `None` and the Spotify station never starts. When found, read it here (or call
/// [`set_current_station`] from a hook).
pub(crate) fn current_station() -> Option<u32> {
    match STATION.load(Ordering::Relaxed) {
        NO_STATION => None,
        n => Some(n),
    }
}

const NO_STATION: u32 = u32::MAX;
static STATION: AtomicU32 = AtomicU32::new(NO_STATION);

/// Tells the radio which station plays (`None`: the radio is off, or not known).
#[allow(dead_code)] // wired once the probe has found where the title keeps the station
pub(crate) fn set_current_station(station: Option<u32>) {
    STATION.store(station.unwrap_or(NO_STATION), Ordering::Relaxed);
}

/// The mixer group that carries the radio's sound (its index in the mix group manager), when it
/// is known.
///
/// NOT KNOWN YET: the probe's `mixer` lines show which group follows the radio (it falls silent
/// with the radio off and changes with the station). Put its index here, then [`set_muted`]
/// silences it; while this is `None` muting does nothing.
pub(crate) fn radio_group() -> Option<u16> {
    None
}

static MUTED: AtomicBool = AtomicBool::new(false);

/// Silences the radio's mixer group (the station's own music), or lets it be heard again. Without
/// a known [`radio_group`] this has no effect.
pub(crate) fn set_muted(muted: bool) {
    MUTED.store(muted, Ordering::Relaxed);
}

/// Whether the mixer hook has to silence the radio group this frame.
pub(crate) fn muted() -> bool {
    MUTED.load(Ordering::Relaxed) && radio_group().is_some()
}

// ---------------------------------------------------------------------------------------------
// The long press.

/// What a button's [`HoldTap`] does in one poll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Press {
    /// The title is not given the button this poll.
    pub hide: bool,
    /// The title is given the button although it is up (a short press, given back).
    pub inject: bool,
    /// The press became long: once per press.
    pub fire: bool,
}

/// One station button: held back while it may become a long press, then either a long press
/// (the title never sees it) or, when let go early, a short tap given back to the title.
#[derive(Debug, Default)]
pub(crate) struct HoldTap {
    since: Option<Instant>,
    fired: bool,
    replay_until: Option<Instant>,
}

impl HoldTap {
    /// One poll: `down`, the button is held; `enabled`, the context lets a long press count
    /// (when it does not, the button goes to the title as it is, at once).
    pub(crate) fn step(&mut self, now: Instant, down: bool, enabled: bool) -> Press {
        if !enabled {
            *self = HoldTap::default();
            return Press::default();
        }
        if down {
            self.replay_until = None;
            let since = *self.since.get_or_insert(now);
            if !self.fired && now.saturating_duration_since(since) >= LONG_PRESS {
                self.fired = true;
                return Press { hide: true, inject: false, fire: true };
            }
            return Press { hide: true, ..Press::default() };
        }
        if self.since.take().is_some() {
            if !std::mem::take(&mut self.fired) {
                self.replay_until = Some(now + TAP_REPLAY);
            }
        }
        match self.replay_until {
            Some(until) if now < until => Press { inject: true, ..Press::default() },
            _ => {
                self.replay_until = None;
                Press::default()
            }
        }
    }

    /// Whether the button is being held back or given back (the context has to be read).
    pub(crate) fn busy(&self) -> bool {
        self.since.is_some() || self.replay_until.is_some()
    }
}

/// Which way a long press skips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skip {
    Previous,
    Next,
}

/// The two station buttons' trackers, and what they ask of the poll.
#[derive(Debug, Default)]
pub(crate) struct Buttons {
    prev: HoldTap,
    next: HoldTap,
}

/// What the poll does with the pads after [`Buttons::step`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filter {
    pub hide: u32,
    pub inject: u32,
    pub skip: Option<Skip>,
}

impl Buttons {
    /// One poll with `held`, the buttons down on the pads, and `in_context`, a way to ask whether
    /// a long press counts now (only called when a station button is involved).
    pub(crate) fn step(&mut self, now: Instant, held: u32, prev: u32, next: u32, in_context: impl FnOnce() -> bool) -> Filter {
        let involved = held & (prev | next) != 0 || self.prev.busy() || self.next.busy();
        if prev == next || !involved {
            *self = Buttons::default();
            return Filter::default();
        }
        // Both together (a chord's bumpers, say) is not a station change.
        let both = held & prev != 0 && held & next != 0;
        let enabled = !both && in_context();
        let p = self.prev.step(now, held & prev != 0, enabled);
        let n = self.next.step(now, held & next != 0, enabled);
        Filter {
            hide: if p.hide { prev } else { 0 } | if n.hide { next } else { 0 },
            inject: if p.inject { prev } else { 0 } | if n.inject { next } else { 0 },
            skip: if p.fire {
                Some(Skip::Previous)
            } else if n.fire {
                Some(Skip::Next)
            } else {
                None
            },
        }
    }
}

static BUTTONS_STATE: Mutex<Option<Buttons>> = Mutex::new(None);

/// The poll's share while the F10 menu is open: the buttons are the menu's, nothing is held back
/// or given back afterwards.
pub(crate) fn idle() {
    *BUTTONS_STATE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Whether a long press on a station button counts now: the Spotify station plays, in a vehicle,
/// outside pause, wheel and menus.
fn long_press_context() -> bool {
    let c = config();
    c.station.is_some()
        && current_station() == c.station
        && crate::vehicle::seat() != crate::vehicle::Seat::None
        && !crate::mousehook::is_radial_wheel_active()
        && !crate::settings::is_open()
}

/// The poll's share (called with the buttons down on all pads, once per poll): which buttons the
/// title is not given, which it is given though up, and a track skip, already sent to Spotify.
pub(crate) fn filter(held: u32) -> (u32, u32) {
    if !spotify_on() {
        return (0, 0);
    }
    let c = config();
    let now = Instant::now();
    let f = BUTTONS_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(Buttons::default)
        .step(now, held, c.prev, c.next, long_press_context);
    if let Some(skip) = f.skip {
        tracing::info!(?skip, "spotify radio: long press, track skip");
        spotify::send(match skip {
            Skip::Previous => Command::Previous,
            Skip::Next => Command::Next,
        });
    }
    (f.hide, f.inject)
}

// ---------------------------------------------------------------------------------------------
// The station watch: Spotify plays while the player is on its station in a vehicle.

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
}

struct Watch {
    gate: Gate,
    last: Option<Instant>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { gate: Gate { current: false, pending: None }, last: None });

/// What the Spotify station wants: the player is on it, in a vehicle, and nothing pauses it.
fn wanted(station: Option<u32>, target: Option<u32>, in_vehicle: bool, menu_open: bool) -> bool {
    target.is_some() && station == target && in_vehicle && !menu_open
}

// ---------------------------------------------------------------------------------------------
// The probe.

#[derive(Default)]
struct Probe {
    buttons: u32,
    triggers: u8,
    keys: Vec<u8>,
    down_at: Vec<(String, Instant)>,
    seat: Option<crate::vehicle::Seat>,
    wheel: bool,
    last_mixer_line: String,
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

/// What the pads and the keyboard hold this poll, for the probe: the buttons down (OR of all
/// pads), the triggers past half (bit 0 left, bit 1 right) and the keys down (virtual keys).
/// Presses and releases go to the log with how long they lasted.
pub(crate) fn probe_input(buttons: u32, triggers: u8, keys: &[u8]) {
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

/// What a group of the mixer carried in one frame.
#[derive(Clone, Copy, Debug, Default)]
struct GroupFrame {
    frames: u32,
    peak: f32,
}

const MAX_GROUPS: usize = 64;
/// Below this peak (about -66 dB) a group counts as silent.
const AUDIBLE: f32 = 0.0005;

struct Mixer {
    groups: [GroupFrame; MAX_GROUPS],
    count: usize,
    since: Option<Instant>,
}

static MIXER: Mutex<Mixer> = Mutex::new(Mixer { groups: [GroupFrame { frames: 0, peak: 0.0 }; MAX_GROUPS], count: 0, since: None });

/// The `mixer` line: the groups that carried sound, with the loudest sample and the frames they
/// were heard in. `None` when no group did.
fn mixer_line(groups: &[GroupFrame], count: usize) -> Option<String> {
    let heard: Vec<String> = groups
        .iter()
        .take(count)
        .enumerate()
        .filter(|(_, g)| g.peak > AUDIBLE)
        .map(|(i, g)| format!("g{i} {:.0} dB ({} fr)", 20.0 * g.peak.log10(), g.frames))
        .collect();
    (!heard.is_empty()).then(|| heard.join(", "))
}

/// One group's frame, from the mixer's output step (on its thread): `index` of `count`, and the
/// loudest sample of its channels. A line goes to the log once a second at most.
pub(crate) fn note_group(index: usize, count: usize, peak: f32) {
    if index >= MAX_GROUPS {
        return;
    }
    let now = Instant::now();
    let Ok(mut m) = MIXER.try_lock() else { return };
    m.count = count.min(MAX_GROUPS);
    let g = &mut m.groups[index];
    g.frames += 1;
    g.peak = g.peak.max(peak);
    let since = *m.since.get_or_insert(now);
    if now.saturating_duration_since(since) < Duration::from_secs(1) {
        return;
    }
    let line = mixer_line(&m.groups, m.count);
    m.groups = [GroupFrame::default(); MAX_GROUPS];
    m.since = Some(now);
    let count = m.count;
    drop(m);
    let mut guard = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    let p = guard.get_or_insert_with(Probe::default);
    let text = line.unwrap_or_else(|| "all silent".to_owned());
    // A silence is told once, not every second.
    if text == "all silent" && p.last_mixer_line == text {
        return;
    }
    p.last_mixer_line.clone_from(&text);
    tracing::info!("radio probe: mixer ({count} groups) {text}");
}

/// The mixer's description, once: its group count and the title's id of the haptics group with
/// the 16-bit values around it (the other groups' ids may sit beside it).
pub(crate) fn probe_describe(count: usize, haptics_id: u16, around: &[u16]) {
    tracing::info!("radio probe: mixer has {count} groups; PadHaptics is group {haptics_id}; 16-bit values around its id: {around:?}");
}

// ---------------------------------------------------------------------------------------------
// The poll and the install.

/// Once per input poll (any thread that polls, never the title's): the probe's seat line and the
/// station watch. Paced to [`TICK`]; reads only.
pub(crate) fn tick() {
    let Some(c) = CONFIG.get() else { return };
    if !c.enabled && !c.probe {
        return;
    }
    let now = Instant::now();
    {
        let mut w = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
        if w.last.is_some_and(|t| now.saturating_duration_since(t) < TICK) {
            return;
        }
        w.last = Some(now);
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
    if !c.enabled {
        return;
    }
    let want = wanted(current_station(), c.station, seat != crate::vehicle::Seat::None, crate::settings::is_open());
    let flipped = WATCH.lock().unwrap_or_else(PoisonError::into_inner).gate.step(now, want);
    match flipped {
        Some(true) => {
            tracing::info!("spotify radio: on the Spotify station, playing");
            set_muted(true);
            spotify::send(Command::Play { source: c.source.clone(), shuffle: c.shuffle });
        }
        Some(false) => {
            tracing::info!("spotify radio: left the Spotify station, pausing");
            set_muted(false);
            spotify::send(Command::Pause);
        }
        None => {}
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
        spotify::start();
        tracing::info!(
            source = %c.source.uri(),
            shuffle = c.shuffle,
            station = ?c.station,
            prev = %button_names(c.prev),
            next = %button_names(c.next),
            "spotify radio: on (the current station and the radio's mixer group are not known yet: nothing starts until they are wired; LARP_RADIO_PROBE=1 finds them)"
        );
    }
    if c.probe {
        tracing::info!("radio probe: on (seat, pad and key presses with their durations, the mixer's groups once a second)");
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
        assert!(!c.enabled && !c.probe && !c.shuffle);
        assert_eq!(c.source, Source::Liked);
        assert_eq!(c.station, None);
        assert_eq!((c.prev, c.next), (LB, RB));
    }

    #[test]
    fn the_launchers_keys_are_read() {
        let c = Config::read(env(&[
            ("LARP_SPOTIFY", "1"),
            ("LARP_SPOTIFY_SOURCE", "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"),
            ("LARP_SPOTIFY_SHUFFLE", "1"),
            ("LARP_SPOTIFY_STATION", " 4 "),
            ("LARP_RADIO_PROBE", "1"),
            ("LARP_RADIO_PREV_BUTTON", "dpad_left"),
            ("LARP_RADIO_NEXT_BUTTON", "R1"),
        ]));
        assert!(c.enabled && c.shuffle && c.probe);
        assert_eq!(c.source, Source::Context("playlist:37i9dQZF1DXcBWIGoYBM5M".into()));
        assert_eq!(c.station, Some(4));
        assert_eq!((c.prev, c.next), (0x100, RB));
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let c = Config::read(env(&[
            ("LARP_SPOTIFY", "0"),
            ("LARP_SPOTIFY_SOURCE", "javascript:alert(1)"),
            ("LARP_SPOTIFY_STATION", "x"),
            ("LARP_RADIO_PREV_BUTTON", "banana"),
            ("LARP_RADIO_NEXT_BUTTON", ""),
        ]));
        assert!(!c.enabled);
        assert_eq!(c.source, Source::Liked);
        assert_eq!(c.station, None);
        assert_eq!((c.prev, c.next), (LB, RB));
    }

    #[test]
    fn button_names_come_to_the_titles_bits() {
        assert_eq!(button_bit("lb"), Some(LB));
        assert_eq!(button_bit(" Right "), Some(0x200));
        assert_eq!(button_bit("nope"), None);
        assert_eq!(button_names(LB | 0x4), "A+LB");
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn a_short_press_is_held_back_then_given_back_whole() {
        let t0 = Instant::now();
        let mut b = HoldTap::default();
        assert_eq!(b.step(at(t0, 0), true, true), Press { hide: true, ..Press::default() });
        assert_eq!(b.step(at(t0, 200), true, true), Press { hide: true, ..Press::default() });
        // Let go at 250 ms: the title gets a tap, for a few frames, never a skip.
        assert_eq!(b.step(at(t0, 250), false, true), Press { inject: true, ..Press::default() });
        assert_eq!(b.step(at(t0, 300), false, true), Press { inject: true, ..Press::default() });
        assert_eq!(b.step(at(t0, 330), false, true), Press::default());
        assert!(!b.busy());
    }

    #[test]
    fn a_long_press_fires_once_and_is_never_given_to_the_title() {
        let t0 = Instant::now();
        let mut b = HoldTap::default();
        assert!(!b.step(at(t0, 0), true, true).fire);
        assert!(!b.step(at(t0, 499), true, true).fire);
        let fired = b.step(at(t0, 500), true, true);
        assert_eq!(fired, Press { hide: true, inject: false, fire: true });
        assert_eq!(b.step(at(t0, 900), true, true), Press { hide: true, ..Press::default() });
        // Let go: nothing is given back.
        assert_eq!(b.step(at(t0, 950), false, true), Press::default());
        assert!(!b.busy());
        // A new press starts afresh.
        assert!(!b.step(at(t0, 1000), true, true).fire);
        assert!(b.step(at(t0, 1500), true, true).fire);
    }

    #[test]
    fn out_of_context_the_button_goes_straight_to_the_title() {
        let t0 = Instant::now();
        let mut b = HoldTap::default();
        assert_eq!(b.step(at(t0, 0), true, false), Press::default());
        assert_eq!(b.step(at(t0, 900), true, false), Press::default());
        // Context lost in the middle of a hold: given at once, no skip, nothing left over.
        assert!(b.step(at(t0, 1000), true, true).hide);
        assert_eq!(b.step(at(t0, 1100), true, false), Press::default());
        assert_eq!(b.step(at(t0, 1200), false, false), Press::default());
        assert!(!b.busy());
    }

    #[test]
    fn the_two_buttons_together_are_a_chord_not_a_station_change() {
        let t0 = Instant::now();
        let mut b = Buttons::default();
        let ctx = || true;
        let f = b.step(at(t0, 0), LB, LB, RB, ctx);
        assert_eq!(f.hide, LB);
        // RB joins: both go through, no skip, even after the hold time.
        let f = b.step(at(t0, 100), LB | RB, LB, RB, ctx);
        assert_eq!((f.hide, f.skip), (0, None));
        let f = b.step(at(t0, 900), LB | RB, LB, RB, ctx);
        assert_eq!((f.hide, f.skip), (0, None));
    }

    #[test]
    fn next_and_previous_skip_their_own_way_and_idle_costs_no_context_read() {
        let t0 = Instant::now();
        let mut b = Buttons::default();
        let never = || -> bool { panic!("the context is read only when a station button is involved") };
        assert_eq!(b.step(at(t0, 0), 0x4, LB, RB, never), Filter::default());
        b.step(at(t0, 10), RB, LB, RB, || true);
        let f = b.step(at(t0, 600), RB, LB, RB, || true);
        assert_eq!((f.hide, f.skip), (RB, Some(Skip::Next)));
        b.step(at(t0, 700), 0, LB, RB, || true);
        b.step(at(t0, 710), LB, LB, RB, || true);
        let f = b.step(at(t0, 1300), LB, LB, RB, || true);
        assert_eq!(f.skip, Some(Skip::Previous));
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
        assert_eq!(g.step(at(t0, 450), true), Some(true));
        assert_eq!(g.step(at(t0, 500), true), None);
        assert_eq!(g.step(at(t0, 600), false), None);
        assert_eq!(g.step(at(t0, 850), false), Some(false));
    }

    #[test]
    fn the_station_wants_spotify_only_when_everything_agrees() {
        assert!(wanted(Some(3), Some(3), true, false));
        assert!(!wanted(Some(3), Some(3), false, false), "on foot");
        assert!(!wanted(Some(3), Some(3), true, true), "menu open");
        assert!(!wanted(Some(2), Some(3), true, false), "other station");
        assert!(!wanted(None, Some(3), true, false), "radio off or not known");
        assert!(!wanted(None, None, true, false), "no station chosen");
    }

    #[test]
    fn nothing_is_known_about_the_radio_yet() {
        assert_eq!(radio_group(), None);
        set_muted(true);
        assert!(!muted(), "no group known: muting is without effect");
        set_muted(false);
    }

    #[test]
    fn the_mixer_line_lists_only_the_groups_that_carry_sound() {
        let mut groups = [GroupFrame::default(); MAX_GROUPS];
        assert_eq!(mixer_line(&groups, 5), None);
        groups[2] = GroupFrame { frames: 187, peak: 0.1 };
        groups[3] = GroupFrame { frames: 187, peak: 0.0001 };
        groups[4] = GroupFrame { frames: 10, peak: 1.0 };
        assert_eq!(mixer_line(&groups, 5).as_deref(), Some("g2 -20 dB (187 fr), g4 0 dB (10 fr)"));
        // A group past the count is not told.
        assert_eq!(mixer_line(&groups, 3).as_deref(), Some("g2 -20 dB (187 fr)"));
    }
}
