//! The radio mode: the game's radio replaced by the player's own music.
//!
//! Off unless asked: without `LARP_RADIO_MUSIC=1` (or the older `LARP_SPOTIFY=1`) and without
//! `LARP_RADIO_PROBE=1` nothing here runs, no thread starts, and the poll, the mixer and the
//! vehicle code are as before.
//!
//! - **The mode** (`LARP_RADIO_START`, on by default): in a vehicle, the key `LARP_RADIO_MODE_KEY`
//!   (F3) or the pad gesture `LARP_RADIO_PAD_MODE` (a double short press of the d-pad's down) turns
//!   it on and off (a short notice says which). On, the game's radio is faded out in its mixer
//!   group (`LARP_RADIO_GROUP`, 1: the music of the radio sounds there, see `radio-analyse.md`)
//!   and the player's music plays instead. The keys `LARP_RADIO_PREV_KEY` (F1) and
//!   `LARP_RADIO_NEXT_KEY` (F2), or the pad gestures `LARP_RADIO_PAD_PREV` (a double short press
//!   of R3) and `LARP_RADIO_PAD_NEXT` (a short press of R3), skip to the previous / next track.
//!   No bumper is ever used: in a vehicle they are the weapon wheel and the shot. The defaults
//!   come from third-party guides of the controls and are to be confirmed in play. A gesture is
//!   `<button>-<single|double|long>` or `none`; the title still gets every button as it is.
//! - **The car's acoustics** (`LARP_RADIO_CABIN`, on by default, folder source only): the music, on
//!   an output of its own, sounds as from the car's speakers in the cabin, then from outside the car
//!   (a door open, then closed, then walking away) for a few seconds once the player gets out
//!   (`cabin.rs`). A pause, the map or a cut scene still stop it at once.
//! - **The folder's music plays inside the game** (`LARP_RADIO_MUSIC_INGAME=1`, off by default: the
//!   group it is added to does not reach the output, as the probe showed; folder
//!   source only): the player's thread decodes and resamples to the mixer's rate into a lock-free
//!   ring (`ingame.rs`) and the mixer's hook adds one frame of it to the radio's group, after the
//!   game's radio has been cut there, so the sound goes through the rest of the game's chain
//!   (sends, master, final rendering). `0`: the music plays on an output of its own, as before.
//!   Spotify's sound is never captured: it stays in its app, driven as before.
//! - **The folder's music as the game's own station** (`LARP_RADIO_MUSIC_XMA=1`, off by default: the
//!   stations are not among the XMA streams the runner decodes, as the probe showed; folder
//!   source only; it takes the place of the mixer mix above): the runner decodes the game's
//!   compressed streams itself (`modules/audio.rs`), so while the mode is on and the player is in a
//!   vehicle the blocks of the context recognised as the radio's station are overwritten with the
//!   player's music, resampled to that context's rate and channels (`xma.rs`). The game then
//!   treats it as its station: cabin, muffling, spatialisation. Its radio group is no longer cut.
//!   The context is a guess (stereo, long, started with a station change);
//!   `LARP_RADIO_XMA_CONTEXTS=<ids>` names it by hand. The probe lists the contexts.
//! - **The volume is constant in a vehicle** (base volume times the fades of 1.2 s in and 0.5 s
//!   out). `LARP_RADIO_FOLLOW=1` (off by default) ducks the music under the game's own sounds
//!   (`duck.rs`). The game's radio (mixer group 1) is cut whenever the mode is on.
//! - **Where the music comes from** (`LARP_RADIO_SOURCE`): the desktop Spotify app (`spotify.rs`:
//!   Windows' media controls, no web API, no capture, no overlay; its sound stays in the app and
//!   we turn its volume in Windows' mixer, `volume.rs`, on the volume thread, `drive.rs`), or the
//!   audio files in `LARP_MUSIC_DIR` (`folder.rs`, our own player). `auto`: Spotify when it runs,
//!   else the folder. Nothing is ever downloaded.
//! - **When it plays**: in a vehicle, in play, with the game's radio on (its group sounds, not
//!   silent for 10 s): leaving the vehicle, a pause, the menu, the map, a cut scene or the radio
//!   turned off for good end it with a fade out and a pause; it comes back with the reason's end.
//! - Off without `LARP_RADIO_MUSIC=1`, and while `LARP_INPUT_SCRIPT` is set (the launcher's
//!   automatic test): nothing runs, no thread starts.
//! - `LARP_RADIO_PROBE=1` writes to the log (info, prefix `radio probe:`): the seat, every pad
//!   button, stick direction and key press with its duration, every second the mixer groups that
//!   carry sound, the radio group's level with the music's volume, when a group of the radio-like
//!   kind (13 to 61) starts and stops, and the words of a new group's header.

mod cabin;
mod carpos;
mod drive;
mod duck;
mod fader;
mod folder;
mod ingame;
mod presence;
mod reconcile;
mod spotify;
mod title;
mod volume;
mod xma;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use presence::{GROUPS, Presence, Window};
use spotify::{Command, Settings, Source, SourceKind};

pub(crate) use xma::{Shape as XmaShape, Swap as XmaSwap};

use crate::modules::gameinput::mouse::parse_vk;

/// How long the vehicle state must stay the same before it is believed (the seat flickers when
/// getting in and out).
const SETTLE: Duration = Duration::from_millis(250);
/// The tick's pace.
const TICK: Duration = Duration::from_millis(50);
/// Once the player gets out with the folder's music playing, it is heard from outside the car
/// this long (`cabin.rs`), then fades out and pauses; a door is open for [`DOOR`] of it, and the
/// player is taken to walk away from [`AWAY_FROM`] on.
const LINGER: Duration = Duration::from_millis(7_000);
/// The last of it the music dies away over (`cabin.rs`), so that it has gone when it stops.
const END_FADE: Duration = Duration::from_millis(2_500);
/// Once out, the car is placed from the camera this long after (the camera has settled on the
/// player at the door): this far ahead of it. Then the music is heard from it, as far as the
/// camera goes, [`NEAR_M`] being next to it and [`FAR_M`] walked away.
const PLACE_CAR_AFTER: Duration = Duration::from_millis(350);
const CAR_AHEAD_M: f32 = 2.5;
const DOOR: Duration = Duration::from_millis(1_300);
const AWAY_FROM: Duration = Duration::from_millis(1_500);
/// How long the mode's notice shows.
const NOTICE: Duration = Duration::from_millis(2500);
/// A short press is at most this long (a longer one is a hold: the game's own action), and the
/// second press of a pair comes at most [`TAP_GAP`] after the first is let go. A single press is
/// told once that wait is over.
const TAP_MAX: Duration = Duration::from_millis(250);
const TAP_GAP: Duration = Duration::from_millis(300);
/// A long press is told once it has lasted this long.
const LONG_PRESS: Duration = Duration::from_millis(600);

/// LB and RB: in a vehicle they change the game's radio station (the player's word; the weapon
/// wheel and the shot are not read here).
const BUMPERS: u32 = 0x400 | 0x800;

/// The pad's buttons by position (the same bits as the title's input reading; SDL's and
/// XInput's pads alike, L1 / R1 on a PlayStation pad), with the names the probe prints.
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
#[cfg(test)]
const UP: u32 = 0x40;
#[cfg(test)]
const DOWN: u32 = 0x80;
#[cfg(test)]
const LEFT: u32 = 0x100;

/// A button named in a setting: `R3`, `dpad_down`, `a`...; `None` for anything else.
pub(crate) fn button_bit(name: &str) -> Option<u32> {
    let name = name.trim().to_ascii_uppercase();
    let name = match name.as_str() {
        "L1" => "LB",
        "R1" => "RB",
        "L3" | "LS" | "LEFT_STICK" => "L3",
        "R3" | "RS" | "RIGHT_STICK" => "R3",
        "DPAD_UP" | "DUP" => "UP",
        "DPAD_DOWN" | "DDOWN" => "DOWN",
        "DPAD_LEFT" | "DLEFT" => "LEFT",
        "DPAD_RIGHT" | "DRIGHT" => "RIGHT",
        "BACK" => "VIEW",
        "START" => "MENU",
        other => other,
    };
    BUTTONS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit)
}

/// What a pad press does, as the title does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gesture {
    /// One short press (told after the wait for a second one).
    Single,
    /// Two short presses in a row.
    Double,
    /// A press held for 0.6 s (told while it is still held).
    Long,
}

/// A pad gesture of a setting: `<button>-<single|double|long>`, such as `ddown-double`,
/// `r3-single`, `dup-long`. Buttons: `dleft`, `dright`, `dup`, `ddown`, `a`, `b`, `x`, `y`, `l3`,
/// `r3`, `view`, `menu`. The bumpers are refused (the weapon wheel and the shot, in a vehicle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub bit: u32,
    pub gesture: Gesture,
}

impl Binding {
    /// `Ok(None)` for `none`; `Err` says why a value is refused.
    pub(crate) fn parse(raw: &str) -> Result<Option<Binding>, &'static str> {
        let raw = raw.trim().to_ascii_lowercase();
        if raw == "none" {
            return Ok(None);
        }
        let (button, gesture) = raw.rsplit_once(['-', '+']).ok_or("not <button>-<single|double|long>")?;
        let gesture = match gesture.trim() {
            "single" | "tap" | "short" | "simple" => Gesture::Single,
            "double" | "dbl" => Gesture::Double,
            "long" | "hold" => Gesture::Long,
            _ => return Err("the gesture is single, double or long"),
        };
        let button = button.trim();
        if matches!(button, "lb" | "rb" | "l1" | "r1") {
            return Err("the bumpers are the weapon wheel and the shot in a vehicle");
        }
        let bit = button_bit(button).ok_or("unknown button")?;
        Ok(Some(Binding { bit, gesture }))
    }
}

/// Recognises the short presses and the long press of one button (only watched: the title still
/// gets every press).
#[derive(Debug, Default)]
pub(crate) struct Presses {
    down_at: Option<Instant>,
    long_told: bool,
    first_up: Option<Instant>,
    second: bool,
}

impl Presses {
    /// One poll: `down`, the button is held; `Some(gesture)` when one is complete. Out of a
    /// vehicle or with the mode off (`enabled` false) it forgets what it saw.
    pub(crate) fn step(&mut self, now: Instant, down: bool, enabled: bool) -> Option<Gesture> {
        if !enabled {
            *self = Presses::default();
            return None;
        }
        match (self.down_at, down) {
            (None, true) => {
                self.second = self.first_up.is_some_and(|t| now.saturating_duration_since(t) <= TAP_GAP);
                self.down_at = Some(now);
                self.long_told = false;
                None
            }
            (Some(t), true) => {
                if !self.long_told && now.saturating_duration_since(t) >= LONG_PRESS {
                    self.long_told = true;
                    self.first_up = None;
                    self.second = false;
                    return Some(Gesture::Long);
                }
                None
            }
            (Some(t), false) => {
                self.down_at = None;
                if self.long_told || now.saturating_duration_since(t) > TAP_MAX {
                    // A hold, not a press: the game's own action.
                    self.first_up = None;
                    self.second = false;
                    return None;
                }
                if std::mem::take(&mut self.second) {
                    self.first_up = None;
                    return Some(Gesture::Double);
                }
                self.first_up = Some(now);
                None
            }
            (None, false) => {
                if self.first_up.is_some_and(|t| now.saturating_duration_since(t) > TAP_GAP) {
                    self.first_up = None;
                    return Some(Gesture::Single);
                }
                None
            }
        }
    }
}

/// The settings, as the environment gives them (the launcher writes them to `launcher.ini`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Config {
    /// `LARP_RADIO_MUSIC=1` (or `LARP_SPOTIFY=1`).
    pub enabled: bool,
    /// `LARP_RADIO_START`: the mode is on when the game starts (on by default).
    pub start_on: bool,
    /// `LARP_RADIO_TITLE`: the track's name shows for 3 seconds when it changes (on by default,
    /// `0` turns it off).
    pub title: bool,
    /// `LARP_RADIO_SOURCE`: `auto`, `spotify` or `dossier`.
    pub kind: SourceKind,
    /// `LARP_SPOTIFY_SOURCE`: empty, the liked songs; else a playlist.
    pub source: Source,
    /// `LARP_MUSIC_DIR`: the music folder (`musique` in the runner's folder, the parent of `bin\`).
    pub music_dir: PathBuf,
    /// `LARP_RADIO_SHUFFLE=1` (or `LARP_SPOTIFY_SHUFFLE=1`).
    pub shuffle: bool,
    /// `LARP_RADIO_VOLUME` (or `LARP_SPOTIFY_VOLUME`): 0 to 100, the music's volume (70), as a fraction.
    pub volume: f32,
    /// `LARP_RADIO_FOLLOW=1` turns the ducking of the music under the game's sounds on (off by
    /// default: the volume in a vehicle is constant; the old name is kept).
    pub follow: bool,
    /// `LARP_RADIO_REFERENCE_DB`: no longer used (the music does not follow the radio's level any more).
    #[allow(dead_code)]
    pub reference_db: Option<f32>,
    /// `LARP_RADIO_DUCK_DB`: the deepest duck of the music under the game's sounds, 0 to 12 dB (10).
    pub duck_db: f32,
    /// `LARP_RADIO_ENGINE_GROUP`: the mixer group that sounds while the engine runs (12); `None`
    /// (`none`): the engine is taken as running whenever the player sits in a vehicle.
    pub engine_group: Option<usize>,
    /// `LARP_RADIO_GROUP`: the mixer group of the game's radio (1).
    pub group: usize,
    /// `LARP_RADIO_CABIN`: the folder's music sounds as from the car's speakers, then from outside
    /// the car once the player gets out (`cabin.rs`; on by default, `0` turns it off).
    pub cabin: bool,
    /// `LARP_RADIO_CAR_FINDER=1`: the car's position is looked for in its entity while driving
    /// (`carpos.rs`) and used once out. Off by default: in play the triple it found was not the
    /// car (the music came from the wrong side, far and muffled); the place the camera gives once
    /// out sounded right.
    pub car_finder: bool,
    /// `LARP_RADIO_MUSIC_INGAME=1`: the folder's music is mixed into the game's radio group (off by
    /// default: that group does not reach the output, the probe showed it; kept for the probe).
    pub ingame: bool,
    /// `LARP_RADIO_MUSIC_XMA=1`: the folder's music replaces the decoded blocks of the game's radio
    /// station (off by default: the stations are not XMA streams, the probe showed it; folder
    /// source only, in effect once the folder's player runs).
    pub xma: bool,
    /// `LARP_RADIO_XMA_CONTEXTS=<ids>`: the contexts that are the station, by hand (empty: guessed).
    pub xma_contexts: Vec<u32>,
    /// `LARP_RADIO_PROBE=1`.
    pub probe: bool,
    /// `LARP_RADIO_PROBE_AB=1` (with the probe): the music is added for 2 s, then left out for 2 s,
    /// and the levels of every group are told for each phase (does the addition reach the
    /// parents?).
    pub probe_ab: bool,
    /// `LARP_RADIO_MODE_KEY` (F3), `LARP_RADIO_NEXT_KEY` (F2), `LARP_RADIO_PREV_KEY` (F1):
    /// virtual keys; `None` for `none`.
    pub mode_key: Option<u8>,
    pub next_key: Option<u8>,
    pub prev_key: Option<u8>,
    /// `LARP_RADIO_PAD_MODE` (`ddown-double`), `LARP_RADIO_PAD_NEXT` (`r3-single`),
    /// `LARP_RADIO_PAD_PREV` (`r3-double`); `None` for `none`.
    pub pad_mode: Option<Binding>,
    pub pad_next: Option<Binding>,
    pub pad_prev: Option<Binding>,
}

/// F5 to F12 are the runner's own (the capture, the recorder, the performance panel, the menu,
/// the save).
fn key_taken(vk: u8) -> bool {
    (0x74..=0x7b).contains(&vk)
}

fn flag(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("yes"))
}

const DEFAULT_VOLUME: f32 = 0.7;
/// The mixer group the engine sounds in (the probe's logs: it starts 2 to 4 s after the player sits
/// down, and sounds at -17 to -33 dB while the vehicle is in use).
const DEFAULT_ENGINE_GROUP: usize = 12;
const DEFAULT_GROUP: usize = 1;

/// `musique` in the runner's folder: the parent of `bin\` when the executable is in one, else
/// the executable's own folder.
fn music_dir_for(exe: &std::path::Path) -> PathBuf {
    let Some(dir) = exe.parent() else { return PathBuf::from("musique") };
    let root = match dir.file_name().and_then(|n| n.to_str()) {
        Some(name) if name.eq_ignore_ascii_case("bin") => dir.parent().unwrap_or(dir),
        _ => dir,
    };
    root.join("musique")
}

fn default_music_dir() -> PathBuf {
    std::env::current_exe().ok().map_or_else(|| PathBuf::from("musique"), |p| music_dir_for(&p))
}

#[cfg(test)]
mod music_dir_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_default_music_folder_is_the_runners_not_bins() {
        assert_eq!(music_dir_for(Path::new(r"D:\Games\Larp-tk2\bin\T2sDaddy.exe")), Path::new(r"D:\Games\Larp-tk2").join("musique"));
        assert_eq!(music_dir_for(Path::new(r"D:\Games\Larp-tk2\BIN\larp.exe")), Path::new(r"D:\Games\Larp-tk2").join("musique"));
        assert_eq!(music_dir_for(Path::new(r"D:\Games\Larp-tk2\T2sDaddy.exe")), Path::new(r"D:\Games\Larp-tk2").join("musique"));
    }
}

impl Config {
    /// Reads the settings through `get` (the environment's lookup, or a test's).
    pub(crate) fn read(get: impl Fn(&str) -> Option<String>) -> Config {
        let text = |name: &str| get(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        // A key of ours, else the older name it had when Spotify was all there was.
        let either = |new: &str, old: &str| text(new).or_else(|| text(old));
        let source = match get("LARP_SPOTIFY_SOURCE") {
            None => Source::Liked,
            Some(raw) => spotify::parse_source_or_id(&raw).unwrap_or_else(|| {
                tracing::warn!(value = %raw.trim(), "radio music: LARP_SPOTIFY_SOURCE is not a playlist link; the liked songs play instead");
                Source::Liked
            }),
        };
        let kind = match text("LARP_RADIO_SOURCE") {
            None => SourceKind::Auto,
            Some(v) => SourceKind::parse(&v).unwrap_or_else(|| {
                tracing::warn!(value = %v, "radio music: LARP_RADIO_SOURCE is not auto, spotify or dossier; auto is used");
                SourceKind::Auto
            }),
        };
        let volume = match either("LARP_RADIO_VOLUME", "LARP_SPOTIFY_VOLUME") {
            None => DEFAULT_VOLUME,
            Some(v) => match v.parse::<f32>() {
                Ok(n) if n.is_finite() => (n / 100.0).clamp(0.0, 1.0),
                _ => {
                    tracing::warn!(value = %v, "radio music: the volume is not a number from 0 to 100; 70 is used");
                    DEFAULT_VOLUME
                }
            },
        };
        let group = match text("LARP_RADIO_GROUP") {
            None => DEFAULT_GROUP,
            Some(v) => match v.parse::<usize>() {
                Ok(n) if n < GROUPS => n,
                _ => {
                    tracing::warn!(value = %v, "radio music: LARP_RADIO_GROUP is not a mixer group from 0 to 63; 1 is used");
                    DEFAULT_GROUP
                }
            },
        };
        let key = |name: &str, default: &str| -> Option<u8> {
            match text(name).as_deref() {
                None => parse_vk(default),
                Some(v) if v.eq_ignore_ascii_case("none") => None,
                Some(v) => match parse_vk(v) {
                    Some(vk) if !key_taken(vk) => Some(vk),
                    _ => {
                        tracing::warn!(name, value = v, default, "radio music: not a key that is free (F5 to F12 are the runner's), the default stays");
                        parse_vk(default)
                    }
                },
            }
        };
        let pad = |name: &str, default: &str| -> Option<Binding> {
            let parse_default = || Binding::parse(default).ok().flatten();
            match text(name) {
                None => parse_default(),
                Some(v) => match Binding::parse(&v) {
                    Ok(binding) => binding,
                    Err(why) => {
                        tracing::warn!(name, value = %v, default, why, "radio music: not a pad gesture (<button>-<single|double|long>, or none), the default stays");
                        parse_default()
                    }
                },
            }
        };
        let engine_group = match text("LARP_RADIO_ENGINE_GROUP") {
            None => Some(DEFAULT_ENGINE_GROUP),
            Some(v) if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("off") => None,
            Some(v) => match v.parse::<usize>() {
                Ok(n) if n < GROUPS => Some(n),
                _ => {
                    tracing::warn!(value = %v, "radio music: LARP_RADIO_ENGINE_GROUP is not a group from 0 to 63 or none; 12 is used");
                    Some(DEFAULT_ENGINE_GROUP)
                }
            },
        };
        let duck_db = match text("LARP_RADIO_DUCK_DB").map(|v| v.parse::<f32>()) {
            None => duck::DEPTH_DB,
            Some(Ok(n)) if n.is_finite() => n.clamp(0.0, 12.0),
            Some(_) => {
                tracing::warn!("radio music: LARP_RADIO_DUCK_DB is not a number of dB from 0 to 12; 10 is used");
                duck::DEPTH_DB
            }
        };
        let reference_db = match text("LARP_RADIO_REFERENCE_DB").map(|v| v.parse::<f32>()) {
            None => None,
            Some(Ok(n)) if n.is_finite() && (-40.0..=0.0).contains(&n) => Some(n),
            Some(_) => {
                tracing::warn!("radio music: LARP_RADIO_REFERENCE_DB is not a level from -40 to 0 dB; the level is learned instead");
                None
            }
        };
        // The launcher's automatic test (a scripted input) must not start the music.
        let scripted = text("LARP_INPUT_SCRIPT").is_some();
        Config {
            enabled: !scripted && (flag(get("LARP_RADIO_MUSIC").as_deref()) || flag(get("LARP_SPOTIFY").as_deref())),
            start_on: !text("LARP_RADIO_START").is_some_and(|v| !flag(Some(&v))),
            title: !text("LARP_RADIO_TITLE").is_some_and(|v| !flag(Some(&v))),
            kind,
            source,
            music_dir: text("LARP_MUSIC_DIR").map_or_else(default_music_dir, PathBuf::from),
            shuffle: flag(either("LARP_RADIO_SHUFFLE", "LARP_SPOTIFY_SHUFFLE").as_deref()),
            volume,
            follow: flag(get("LARP_RADIO_FOLLOW").as_deref()),
            reference_db,
            engine_group,
            duck_db,
            group,
            cabin: !text("LARP_RADIO_CABIN").is_some_and(|v| !flag(Some(&v))),
            car_finder: text("LARP_RADIO_CAR_FINDER").is_some_and(|v| flag(Some(&v))),
            ingame: text("LARP_RADIO_MUSIC_INGAME").is_some_and(|v| flag(Some(&v))),
            xma: text("LARP_RADIO_MUSIC_XMA").is_some_and(|v| flag(Some(&v))),
            xma_contexts: text("LARP_RADIO_XMA_CONTEXTS").map(|v| xma::parse_contexts(&v)).unwrap_or_default(),
            probe: flag(get("LARP_RADIO_PROBE").as_deref()),
            probe_ab: flag(get("LARP_RADIO_PROBE_AB").as_deref()),
            mode_key: key("LARP_RADIO_MODE_KEY", "F3"),
            next_key: key("LARP_RADIO_NEXT_KEY", "F2"),
            prev_key: key("LARP_RADIO_PREV_KEY", "F1"),
            pad_mode: pad("LARP_RADIO_PAD_MODE", "ddown-double"),
            pad_next: pad("LARP_RADIO_PAD_NEXT", "r3-single"),
            pad_prev: pad("LARP_RADIO_PAD_PREV", "r3-double"),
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

/// Whether the radio mode is on in the settings.
pub(crate) fn spotify_on() -> bool {
    CONFIG.get().is_some_and(|c| c.enabled)
}

/// Whether the folder's music is mixed into group `index` (the radio's) by the mixer's hook (not
/// when it plays as the game's station, `LARP_RADIO_MUSIC_XMA`).
pub(crate) fn mixes_music(index: usize) -> bool {
    CONFIG.get().is_some_and(|c| mixes_into(c, index, ADDING.load(Ordering::Relaxed)))
}

fn mixes_into(c: &Config, index: usize, adding: bool) -> bool {
    c.enabled && c.ingame && !c.xma && index == c.group && (!(c.probe && c.probe_ab) || adding)
}

// The probe's view of the mixer's step: the level of each group when the step is entered and
// when it returns, in two phases (the music added, or left out) with `LARP_RADIO_PROBE_AB=1`.

/// 375 frames are about 2 s.
const AB_FRAMES: u32 = 375;
static G1_FRAMES: AtomicU32 = AtomicU32::new(0);
static ADDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static AB_PRE: [[AtomicU32; GROUPS]; 2] = [const { [const { AtomicU32::new(0) }; GROUPS] }; 2];
static AB_POST: [[AtomicU32; GROUPS]; 2] = [const { [const { AtomicU32::new(0) }; GROUPS] }; 2];
static AB_FRAMES_SEEN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The order the groups are stepped in (the first calls).
const ORDER_LEN: usize = 140;
static ORDER: [AtomicU32; ORDER_LEN] = [const { AtomicU32::new(u32::MAX) }; ORDER_LEN];
static ORDER_N: AtomicUsize = AtomicUsize::new(0);
static ORDER_TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The calls of the radio's group, for the layout dumps.
static RADIO_CALLS: AtomicU32 = AtomicU32::new(0);

fn phase() -> usize {
    usize::from(!ADDING.load(Ordering::Relaxed))
}

/// The radio's group index when the probe is on.
pub(crate) fn probe_radio_group() -> Option<usize> {
    CONFIG.get().filter(|c| c.probe).map(|c| c.group)
}

/// A group's step is entered: its level (before anything of ours).
pub(crate) fn probe_pre(index: usize, peak: f32) {
    let Some(c) = CONFIG.get().filter(|c| c.probe) else { return };
    if index >= GROUPS {
        return;
    }
    let n = ORDER_N.fetch_add(1, Ordering::Relaxed);
    if n < ORDER_LEN {
        ORDER[n].store(index as u32, Ordering::Relaxed);
    }
    if index == c.group {
        let frames = G1_FRAMES.fetch_add(1, Ordering::Relaxed);
        if c.probe_ab {
            ADDING.store((frames / AB_FRAMES) % 2 == 0, Ordering::Relaxed);
        }
        AB_FRAMES_SEEN[phase()].fetch_add(1, Ordering::Relaxed);
    }
    if peak.is_finite() {
        AB_PRE[phase()][index].fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}

/// A group's step has returned: its level now.
pub(crate) fn probe_post(index: usize, peak: f32) {
    if index < GROUPS && peak.is_finite() {
        AB_POST[phase()][index].fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}

/// Whether the radio group's layout is to be dumped on this call (the 1st, 2nd and 3000th).
pub(crate) fn probe_layout_due() -> bool {
    matches!(RADIO_CALLS.fetch_add(1, Ordering::Relaxed) + 1, 1 | 2 | 3000)
}

/// A line of the probe from the hook.
pub(crate) fn probe_text(text: &str) {
    tracing::info!("radio probe: {text}");
}

fn probe_ab_lines() {
    let db = |x: f32| 20.0 * x.max(1e-6).log10();
    for (ph, label) in [(0usize, "music added"), (1, "music left out")] {
        let frames = AB_FRAMES_SEEN[ph].swap(0, Ordering::Relaxed);
        if frames == 0 {
            continue;
        }
        let mut parts = Vec::new();
        for i in 0..GROUPS {
            let pre = f32::from_bits(AB_PRE[ph][i].swap(0, Ordering::Relaxed));
            let post = f32::from_bits(AB_POST[ph][i].swap(0, Ordering::Relaxed));
            if pre > SOUND || post > SOUND {
                parts.push(format!("g{i} {:.0}/{:.0}", db(pre), db(post)));
            }
        }
        tracing::info!("radio probe: step in/out dB, {label} ({frames} radio frames): {}", if parts.is_empty() { "all silent".to_owned() } else { parts.join(", ") });
    }
    let n = ORDER_N.load(Ordering::Relaxed);
    if n >= ORDER_LEN && !ORDER_TOLD.swap(true, Ordering::Relaxed) {
        let order: Vec<String> = ORDER.iter().map(|g| g.load(Ordering::Relaxed).to_string()).collect();
        tracing::info!("radio probe: the groups are stepped in this order: {}", order.join(" "));
    }
}

/// From the mixer's output step, in the radio's group once the game's radio has been faded: adds
/// a frame of the folder's music to its first two channels. Nothing when the folder's player is
/// not running in the game. Takes no lock, allocates nothing.
///
/// # Safety
/// `buffers` points at `channels` channel pointers of a mixer group, each null or holding `frame`
/// floats, valid during the group's output step.
pub(crate) unsafe fn mix_music(buffers: *const *mut f32, channels: usize, frame: usize) {
    // SAFETY: the caller's.
    unsafe { ingame::mix_into_group(buffers, channels, frame, probing()) }
}

/// Whether the mixer's hook has anything to do (it measures every group, and fades the radio's).
pub(crate) fn mixer_wanted() -> bool {
    CONFIG.get().is_some_and(|c| c.enabled || c.probe)
}

// ---------------------------------------------------------------------------------------------
// The game's station (`xma.rs`), as `modules/audio.rs` calls it.

/// Whether the XMA decoder has to tell this module about its contexts (the music replaces the
/// station, or the probe is on).
pub(crate) fn xma_tracking() -> bool {
    CONFIG.get().is_some_and(|c| (c.enabled && c.xma) || c.probe)
}

/// A context was enabled.
pub(crate) fn xma_started(shape: XmaShape) {
    xma::started(shape, probing());
}

/// A context was disabled, with the audio it made (milliseconds) and its loudest sample.
pub(crate) fn xma_stopped(id: u32, decoded_ms: u64, peak: i16) {
    xma::stopped(id, decoded_ms, peak, probing());
}

/// From the decoder thread: a full block just decoded for context `index` (`rate`, `channels`);
/// it is rewritten with the player's music when the context is the station and the mode is on.
/// `true` when it was changed. No lock, no allocation.
pub(crate) fn xma_swap(index: u32, rate: u32, channels: usize, swap: &mut XmaSwap, block: &mut [i16]) -> bool {
    xma::swap_block(index, rate, channels, swap, block)
}

/// From the decoder thread, with the probe on: the loudest sample of a context's block.
pub(crate) fn xma_level(index: u32, peak: i16) {
    if probing() {
        xma::note_level(index, peak);
    }
}

// ---------------------------------------------------------------------------------------------
// The mixer's side: what each group carried, and the silence in the radio's group. These run
// on the title's mixer thread, once per group and frame, and take no lock.

/// The loudest sample of each group since the last tick, as f32 bits (a positive float's bits
/// order as the float does).
static PEAK: [AtomicU32; GROUPS] = [const { AtomicU32::new(0) }; GROUPS];
/// The frames each group carried sound in since the last tick.
static FRAMES: [AtomicU32; GROUPS] = [const { AtomicU32::new(0) }; GROUPS];
/// The position of the fade of the game's music, per group, as f32 bits (1: untouched, 0: out).
static GAIN: [AtomicU32; GROUPS] = [const { AtomicU32::new(0x3f80_0000) }; GROUPS];
/// The groups the game's music is faded out in (a bit each).
static MUTE: AtomicU64 = AtomicU64::new(0);
/// The groups that carried sound in the frame before (to see one start).
static SOUNDED: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// How many headers of new groups the probe has written (it stops at a few dozen).
static DUMPS: AtomicU32 = AtomicU32::new(0);
const MAX_DUMPS: u32 = 120;
/// The game's radio is cut fast (about 0.16 s at 187 frames a second: it must not be heard with the
/// music) and comes back slowly (1.2 s, along a curve that starts slowly, once the music has gone).
const RAMP_DOWN: f32 = 1.0 / 30.0;
const RAMP_UP: f32 = 1.0 / 225.0;

/// The bits of the groups to silence: the radio's, whenever the mode is on (whether the music
/// plays, is paused for a passing reason or is about to start).
fn mute_bits(mode: bool, group: usize) -> u64 {
    if mode { 1u64 << group.min(63) } else { 0 }
}

/// The bits of the groups to silence, as the tick sets them: the old cut of the radio's group,
/// except when the music plays as the game's own station (`LARP_RADIO_MUSIC_XMA` and the folder's
/// player runs in the game): then the radio's group carries our music and must not be cut.
fn mute_for(mode: bool, group: usize, swapping: bool) -> u64 {
    if swapping { 0 } else { mute_bits(mode, group) }
}

/// One frame of a group's fade: the new position (1 in, 0 out) and the gain it stands for.
fn fade_step(position: f32, muted: bool) -> (f32, f32) {
    let next = if muted { (position - RAMP_DOWN).max(0.0) } else { (position + RAMP_UP).min(1.0) };
    (next, next * next)
}
/// A group sounds above this (about -55 dB).
const SOUND: f32 = 0.0018;

/// Whether the mixer's hook needs to read group `index` at all: the radio's group, or every group
/// with the probe on (reading the others costs a pass over their buffers).
pub(crate) fn group_wanted(index: usize) -> bool {
    CONFIG.get().is_some_and(|c| {
        c.probe
            || (c.enabled
                && (index == c.group
                    || c.engine_group == Some(index)
                    // The sidechain of the ducking: only while the mode is on.
                    || (c.follow && MODE_ON.load(Ordering::Relaxed) && duck::sidechain_mask(c.group, c.engine_group) >> index & 1 != 0)))
    })
}

/// The radio mode is on (the mixer reads the sidechain's groups only then).
static MODE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One group's frame, from the mixer's output step: `index` of `count`, and the loudest sample of
/// its channels (before anything of ours). Returns the gain the group is to be heard at now
/// (1: leave it): the game's radio fades out while the music plays, and back in after.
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
    let (next, out) = fade_step(gain, muted);
    if next != gain {
        GAIN[index].store(next.to_bits(), Ordering::Relaxed);
    }
    // The position is on a straight line, the gain is a curve of it.
    out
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
// The pad's gestures.

/// Which way a track skip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skip {
    Previous,
    Next,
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
    /// The radio mode: the player's music instead of the game's radio.
    mode: bool,
    presence: Presence,
    vehicle: Gate,
    /// The ducking's memory and the share last handed over to the volume thread.
    duck: duck::Duck,
    follow_sent: f32,
    /// The sidechain's level and the duck of the last tick (dB), for the probe.
    sidechain_db: f32,
    duck_db: f32,
    /// Whether the vehicle's engine runs (its mixer group sounds).
    engine: duck::Engine,
    /// The music plays (the last order sent).
    playing: bool,
    /// When the player got out with the folder's music playing (it is heard from outside the car
    /// for [`LINGER`]), and when the player last got in (a door is open for [`DOOR`]).
    out_at: Option<Instant>,
    in_at: Option<Instant>,
    /// The car's acoustics last set (for the probe's line).
    scene_last: Option<cabin::Scene>,
    /// Where the car was left, in the world: read in the vehicle while in it (`carpos.rs`), or
    /// guessed from the camera once out.
    car: Option<[f32; 3]>,
    /// The search of where the vehicle's entity keeps its position, and the last one read.
    finder: carpos::Finder,
    car_seen: Option<[f32; 3]>,
    /// When the search last said how it goes (it says so now and then until it finds).
    finder_said: Option<Instant>,
    /// The seat emptied and the music is heard from outside, but the vehicle state has not
    /// settled yet (a flicker back into the seat undoes it).
    out_pending: bool,
    last_tick: Option<Instant>,
    /// The pad gestures: mode, next, previous.
    pads: [Presses; 3],
    keys_down: [bool; 3],
    /// LB or RB was down at the last tick (a station change in a vehicle).
    bumpers_down: bool,
    notice: Option<(u64, Instant)>,
    /// Why the music last did not play (the reason a start tells when it comes back).
    last_block: &'static str,
    watch: Watch,
}

struct Watch {
    /// The radio-like groups sounding at the last tick, and since when.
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
        mode: config().start_on,
        presence: Presence::default(),
        vehicle: Gate::default(),
        duck: duck::Duck::with_depth(config().duck_db),
        follow_sent: 1.0,
        sidechain_db: -90.0,
        duck_db: 0.0,
        engine: duck::Engine::default(),
        playing: false,
        out_at: None,
        in_at: None,
        scene_last: None,
        car: None,
        finder: carpos::Finder::default(),
        car_seen: None,
        finder_said: None,
        out_pending: false,
        last_tick: None,
        pads: Default::default(),
        keys_down: [false; 3],
        bumpers_down: false,
        notice: None,
        last_block: "mode off",
        watch: Watch { sounding: 0, since: [None; GROUPS], second: vec![(0.0, 0); GROUPS], second_since: None, last_line: String::new() },
    });
    f(core)
}

/// The buttons down on the pads at the last poll (for the tick's probe).
static HELD: AtomicU32 = AtomicU32::new(0);

/// Whether the player is in a vehicle in play: no pause, menu, map or cut scene.
fn in_vehicle() -> bool {
    vehicle_block().is_none()
}

/// Why the music cannot play right now, as the probe words it (`None`: in a vehicle in play).
fn vehicle_block() -> Option<&'static str> {
    if crate::vehicle::seat() == crate::vehicle::Seat::None {
        // On foot only when the title is in play: a pause, the map or the front end read as no seat.
        Some(if crate::vehicle::in_play_now() { "out of vehicle" } else { "paused" })
    } else if crate::vehicle::is_cinematic_camera_active() {
        Some("cutscene")
    } else if crate::settings::is_open() {
        Some("menu")
    } else if !game_focused() {
        Some("game in background")
    } else {
        None
    }
}

/// The foreground window is one of this process's.
#[cfg(windows)]
fn game_focused() -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0;
    // SAFETY: plain queries; no foreground window gives process 0.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
        process == GetCurrentProcessId()
    }
}

#[cfg(not(windows))]
fn game_focused() -> bool {
    true
}

/// What the probe says about the music: it plays, or why it does not. The game's radio never
/// pauses it (the mode replaces that radio).
fn music_status(mode: bool, in_car: bool, block: Option<&'static str>) -> String {
    if !mode {
        "paused: mode off".to_owned()
    } else if in_car {
        "playing".to_owned()
    } else {
        format!("paused: {}", block.unwrap_or("waiting for the vehicle to settle"))
    }
}

/// The poll's share while the F10 menu is open: the buttons are the menu's.
pub(crate) fn idle() {
    with_core(|c| {
        c.pads = Default::default();
        c.keys_down = [false; 3];
    });
}

/// The poll's share (called with the buttons down on all pads, once per poll): the pad gestures
/// of `LARP_RADIO_PAD_MODE` (in a vehicle) and `LARP_RADIO_PAD_NEXT` / `_PREV` (in a vehicle with
/// the mode on). The pads are not changed: the title gets every button as it is.
pub(crate) fn filter(held: u32) {
    if !spotify_on() {
        return;
    }
    let c = config();
    if c.pad_mode.is_none() && c.pad_next.is_none() && c.pad_prev.is_none() {
        return;
    }
    let now = Instant::now();
    let vehicle = in_vehicle();
    let fired = with_core(|core| {
        let active = core.mode && vehicle;
        let mut fired = [false; 3];
        for (i, (binding, enabled)) in [(c.pad_mode, vehicle), (c.pad_next, active), (c.pad_prev, active)].into_iter().enumerate() {
            let Some(b) = binding else {
                core.pads[i] = Presses::default();
                continue;
            };
            fired[i] = core.pads[i].step(now, held & b.bit != 0, enabled) == Some(b.gesture);
        }
        fired
    });
    if fired[0] {
        toggle_mode(now);
    }
    if fired[1] {
        skip_track(Skip::Next);
    } else if fired[2] {
        skip_track(Skip::Previous);
    }
}

fn skip_track(which: Skip) {
    tracing::info!(?which, "radio music: track skip");
    spotify::send(match which {
        Skip::Previous => Command::Previous,
        Skip::Next => Command::Next,
    });
}

/// The poll's keys (every key down, virtual keys): the mode key turns the mode on or off in a
/// vehicle, the next / previous keys skip a track while it is on. Returns the keys the title is
/// not given.
pub(crate) fn keys(down: &[u8]) -> Vec<u8> {
    let c = config();
    let wanted = [c.mode_key, c.next_key, c.prev_key];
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
        let active = core.mode && vehicle;
        [edges[0] && vehicle, edges[1] && active, edges[2] && active]
    });
    if edges[0] {
        toggle_mode(now);
    }
    if edges[1] {
        skip_track(Skip::Next);
    }
    if edges[2] {
        skip_track(Skip::Previous);
    }
    hide
}

/// A new track: its name shows for [`title::SHOWN`] in the notice's place (`LARP_RADIO_TITLE`).
pub(crate) fn announce_title(text: &str) {
    let number = larp_gpu::overlay::t2::notice::show(text, larp_gpu::overlay::t2::menu::Tone::Plain);
    with_core(|c| c.notice = Some((number, Instant::now() + title::SHOWN)));
}

/// The mode goes on or off, with a short notice.
fn toggle_mode(now: Instant) {
    let on = with_core(|c| {
        c.mode = !c.mode;
        c.mode
    });
    if !on {
        // The app's volume is put back once the music has faded out.
        spotify::send(Command::Release);
    }
    let french = larp_core::i18n::language() == "fr";
    tracing::info!(on, "radio music: the mode is {}", if on { "on: the game's radio is replaced by your music" } else { "off: the game's radio" });
    let text = match (on, french) {
        (true, true) => "Radio : ta musique",
        (true, false) => "Radio: your music",
        (false, true) => "Radio du jeu",
        (false, false) => "Game radio",
    };
    let number = larp_gpu::overlay::t2::notice::show(text, larp_gpu::overlay::t2::menu::Tone::Ok);
    with_core(|c| c.notice = Some((number, now + NOTICE)));
}

/// What the pads and the keyboard hold this poll, as the host gave it: the buttons down (OR of
/// all pads), the triggers past half (bit 0 left, bit 1 right), the keys down (virtual keys) and
/// the sticks (left x, y, right x, y, the largest of the pads). With the probe on, presses and
/// releases go to the log with how long they lasted.
pub(crate) fn observe(buttons: u32, triggers: u8, keys: &[u8], sticks: [f32; 4]) {
    HELD.store(buttons, Ordering::Relaxed);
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

fn probe_tick(core: &mut Core, now: Instant, window: &Window, status: &str, c: &Config) {
    let group = c.group;
    let w = &mut core.watch;
    // The radio-like groups that start and stop sounding.
    let mut sounding = 0u64;
    for i in 13..=61usize {
        let sounds = window.peak[i] > SOUND && window.frames[i] >= 2;
        if sounds {
            sounding |= 1u64 << i;
        }
        let was = w.sounding >> i & 1 != 0;
        if sounds && !was {
            w.since[i] = Some(now);
            tracing::info!("radio probe: group g{i} starts ({:.0} dB)", 20.0 * window.peak[i].log10());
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
        let level = w.second[group].0;
        let engine_peak = c.engine_group.map_or(0.0, |g| w.second[g].0);
        w.second = vec![(0.0, 0); GROUPS];
        w.second_since = Some(now);
        let text = line.unwrap_or_else(|| "all silent".to_owned());
        // A silence is told once, not every second.
        if !(text == "all silent" && w.last_line == text) {
            tracing::info!("radio probe: mixer ({} groups) {text}", COUNT.load(Ordering::Relaxed));
            tracing::info!(
                "radio probe: radio group g{group} {:.0} dB (game radio gain {:.2}), game radio {}, mode {}, music {status}, volume {:.0} %",
                20.0 * level.max(1e-6).log10(),
                f32::from_bits(GAIN[group].load(Ordering::Relaxed)).powi(2),
                if core.presence.on() { "active (followed)" } else { "silent (ignored)" },
                if core.mode { "on" } else { "off" },
                100.0 * drive::current()
            );
            let engine = 20.0 * engine_peak.max(1e-6).log10();
            if let Some(line) = ingame::probe_line() {
                tracing::info!("{line}");
            }
            probe_ab_lines();
            xma::probe_second();
            tracing::info!(
                "radio probe: engine {} (g{} {:.0} dB), sidechain {:.0} dB, usual {:.0} dB, duck {:.1} dB, music volume {:.0} % (base {:.0} %)",
                if c.engine_group.is_none() { "assumed on (no group)" } else if core.engine.on() { "on" } else { "off" },
                c.engine_group.unwrap_or(0),
                engine,
                core.sidechain_db,
                core.duck.usual_db().unwrap_or(-90.0),
                core.duck_db,
                100.0 * drive::current(),
                100.0 * c.volume
            );
        }
        core.watch.last_line = text;
    }
}

// ---------------------------------------------------------------------------------------------
// The poll and the install.

/// Once per input poll (any thread that polls, never the title's): the probe's seat line, the
/// radio's presence and what the music should do. Paced to [`TICK`]; reads the mixer's counters.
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
    let block = vehicle_block();
    let vehicle = block.is_none();
    let window = take_window();
    let (want, order, flip, follow, why, engine_flip, bumper) = with_core(|core| {
        if let Some((number, _)) = core.notice.filter(|(_, until)| now >= *until) {
            larp_gpu::overlay::t2::notice::hide(number);
            core.notice = None;
        }
        let moved = core.vehicle.step(now, vehicle);
        let in_car = core.vehicle.state();
        // Getting out on foot with the folder's music playing: it is heard from outside the car
        // for a while (`cabin.rs`). A pause, the map, a cut scene or the game in the background
        // stop it at once, as before.
        // The music turns to the outside as soon as the seat empties (not once the state settles,
        // a quarter of a second later); a flicker back into the seat undoes it.
        let stepping_out = !vehicle && block == Some("out of vehicle");
        let lingers = core.playing && c.cabin && cabin::applies();
        if stepping_out && in_car && core.out_at.is_none() && lingers {
            core.out_at = Some(now);
            core.out_pending = true;
            // Where the car was when the player was last in it; else the camera places it.
            core.car = if c.car_finder { core.car_seen } else { None };
        }
        if core.out_pending && vehicle {
            core.out_at = None;
            core.out_pending = false;
        }
        match moved {
            Some(false) if block == Some("out of vehicle") && (core.out_at.is_some() || lingers) => {
                if core.out_at.is_none() {
                    core.out_at = Some(now);
                    core.car = if c.car_finder { core.car_seen } else { None };
                }
                core.out_pending = false;
            }
            Some(false) => {
                core.out_at = None;
                core.out_pending = false;
            }
            Some(true) => core.in_at = Some(now),
            None => {}
        }
        if matches!(block, Some(b) if b != "out of vehicle") && !in_car {
            core.out_at = None;
        }
        let bumpers = HELD.load(Ordering::Relaxed) & BUMPERS != 0;
        let bumper = in_car && bumpers && !core.bumpers_down;
        core.bumpers_down = bumpers;
        let flip = if in_car {
            core.presence.step(now, window.peak[c.group], window.frames[c.group])
        } else {
            core.presence.reset();
            None
        };
        // The engine: its mixer group sounds. Without a group, a seat is enough.
        let engine_flip = match c.engine_group {
            Some(g) if in_car => core.engine.step(now, window.peak[g], window.frames[g]),
            Some(_) => {
                core.engine.reset();
                None
            }
            None => None,
        };
        let engine_on = c.engine_group.is_none() || core.engine.on();
        MODE_ON.store(core.mode, Ordering::Relaxed);
        // The game's radio is faded out in its group while the mode is on, in or out of a vehicle.
        MUTE.store(mute_for(core.mode, c.group, c.xma && ingame::ring().is_some()), Ordering::Relaxed);
        // The mode replaces the game's radio: the music plays in a vehicle in play whether that
        // radio is on or off.
        // Outside the car the music lingers, and it carries on when the player gets back in
        // before the end (until the engine is heard again).
        let lingering = core.out_at.is_some_and(|t| now.saturating_duration_since(t) < LINGER);
        if !lingering || (in_car && vehicle && engine_on && !core.out_pending) {
            core.out_at = None;
            core.out_pending = false;
        }
        let want = core.mode && ((in_car && engine_on) || lingering);
        let listener = crate::dlssfg::listener().filter(|(_, age)| *age < Duration::from_secs(1)).map(|(l, _)| l);
        // In the car, where it is: once the place of its position in the entity is known (found
        // while driving), read at each tick.
        if c.cabin && c.car_finder && in_car {
            let entity = crate::vehicle::vehicle_entity();
            let floats = entity.and_then(|v| crate::vehicle::vehicle_floats(v, carpos::FLOATS));
            if let (Some(v), Some(floats)) = (entity, floats) {
                // The entity, then the objects its first words point at (read only where the
                // memory is committed and readable).
                let linked = if core.finder.needs_links() { crate::vehicle::vehicle_linked_floats(v, carpos::LINKS, carpos::FLOATS) } else { Vec::new() };
                let mut sources: Vec<Option<&[f32]>> = Vec::with_capacity(carpos::SOURCES);
                sources.push(Some(&floats));
                sources.extend(linked.iter().map(|o| o.as_deref()));
                if let Some(l) = listener
                    && core.finder.look(&sources, l.position)
                {
                    tracing::info!(
                        "radio music: the car's position found ({}); the music is heard from it once out",
                        core.finder.found_name().unwrap_or_default()
                    );
                }
                core.car_seen = core.finder.position(&sources);
                if !core.finder.found() && core.finder_said.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(15)) {
                    core.finder_said = Some(now);
                    tracing::info!("radio music: the car's position not found yet ({}; camera {})", core.finder.report(), if listener.is_some() { "read" } else { "not read" });
                }
            } else if core.finder_said.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(15)) {
                core.finder_said = Some(now);
                tracing::info!("radio music: the car's entity is not read (no vehicle found for the seat)");
            }
        }
        if let (Some(out), None, Some(l)) = (core.out_at, core.car, listener)
            && now.saturating_duration_since(out) >= PLACE_CAR_AFTER
        {
            core.car = Some([0, 1, 2].map(|i| l.position[i] + l.forward[i] * CAR_AHEAD_M));
        }
        // A pause in the car keeps the cabin (the music comes back as it was); stepping out does not.
        let inside = in_car && !core.out_pending;
        let place = acoustics(now, inside, core.in_at, core.out_at, core.car.zip(listener));
        cabin::set_place(place);
        cabin::set_car(if core.out_at.is_some() { core.car } else { None });
        if c.probe && core.scene_last != Some(place.scene) {
            tracing::info!(
                "radio probe: car acoustics {:?} (distance {:.2}, pan {:.2}, behind {:.2}, car {}, effects {})",
                place.scene,
                place.distance,
                place.pan,
                place.behind,
                if core.car.is_some() { "placed" } else { "not placed" },
                if cabin::applies() { "on" } else { "off" }
            );
        }
        core.scene_last = Some(place.scene);
        let block = block.or(if in_car && !engine_on { Some("engine off") } else { None });
        if !core.mode {
            core.last_block = "mode off";
        } else if !want && let Some(b) = block {
            core.last_block = b;
        }
        if c.probe {
            probe_tick(core, now, &window, &music_status(core.mode, in_car && engine_on, block), c);
        }
        let order = (want != core.playing).then_some(want);
        core.playing = want;
        // The ducking: the music goes down under the game's own sounds (voices, road noise: the
        // sidechain, `duck.rs`), by up to 10 dB, and is at its base volume when the music does
        // not play, nothing is heard, or the sidechain is back to its usual level.
        let follow = if c.follow {
            let level = duck::level_db(&window, duck::sidechain_mask(c.group, c.engine_group));
            core.sidechain_db = level;
            core.duck_db = if want { core.duck.step(TICK.as_secs_f32(), level) } else {
                core.duck.reset();
                0.0
            };
            let target = duck::share(core.duck_db);
            fader::worth_sending(core.follow_sent, target).then(|| {
                core.follow_sent = target;
                target
            })
        } else {
            None
        };
        let why = match core.last_block {
            "game in background" => "resume after focus",
            "mode off" => "mode on",
            _ => "enter vehicle",
        };
        (want, order, flip, follow, why, engine_flip, bumper)
    });
    if c.xma {
        // The game's station, when the folder's music takes its place (`xma.rs`).
        xma::set_active(want);
        if bumper {
            xma::event("a bumper was pressed");
        }
        if flip == Some(true) {
            xma::event("the radio group rose");
        }
        xma::refresh();
    }
    if let Some(target) = follow {
        drive::set_follow(target);
    }
    if let Some(on) = engine_flip {
        tracing::info!("radio music: the engine {} (mixer group {:?})", if on { "runs" } else { "is off" }, c.engine_group);
    }
    if let Some(on) = flip {
        tracing::info!("radio music: the game's radio is {} (mixer group {})", if on { "on" } else { "off" }, c.group);
    }
    if c.enabled && let Some(play) = order {
        tracing::info!(play, want, why, "radio music: {} ({why})", if play { "plays" } else { "fades out and pauses" });
        if play {
            spotify::send(Command::Play { source: c.source.clone(), shuffle: c.shuffle, why });
        } else {
            spotify::send(Command::Pause);
        }
    }
}

/// Where the music is heard from: in the car (a door open for [`DOOR`] after getting in), or
/// outside after getting out (a door open, then closed), from where the car was left when the
/// camera placed it (`car`, with the camera now), else walking away from [`AWAY_FROM`] on. On foot
/// with no music lingering, outside and far: the fade out that ends the music stays quiet.
fn acoustics(
    now: Instant,
    in_car: bool,
    in_at: Option<Instant>,
    out_at: Option<Instant>,
    car: Option<([f32; 3], crate::dlssfg::Listener)>,
) -> cabin::Place {
    use cabin::{Place, Scene};
    let since = |t: Instant| now.saturating_duration_since(t);
    if in_car {
        let door = in_at.is_some_and(|t| since(t) < DOOR);
        return Place::at(if door { Scene::DoorOpen } else { Scene::Cabin }, 0.0);
    }
    let Some(t) = out_at else { return Place { gone: 1.0, ..Place::at(Scene::Outside, 1.0) } };
    let scene = if since(t) < DOOR { Scene::DoorOpen } else { Scene::Outside };
    let gone = ((since(t).as_secs_f32() - (LINGER - END_FADE).as_secs_f32()) / END_FADE.as_secs_f32()).clamp(0.0, 1.0);
    match car {
        Some((at, l)) => {
            let (distance, pan, behind) = cabin::heard_from(at, &l);
            Place { scene, distance, pan, behind, gone }
        }
        None => {
            let away = (since(t).as_secs_f32() - AWAY_FROM.as_secs_f32()) / (LINGER - AWAY_FROM).as_secs_f32();
            Place { gone, ..Place::at(scene, away.clamp(0.0, 1.0)) }
        }
    }
}

/// Reads the settings and starts what they ask for (nothing without `LARP_RADIO_MUSIC=1`,
/// `LARP_SPOTIFY=1` or `LARP_RADIO_PROBE=1`). Before the title runs.
pub fn install() {
    let c = config();
    if !c.enabled && !c.probe {
        return;
    }
    cabin::set_enabled(c.cabin);
    if c.enabled && c.cabin {
        // Where the camera is, for the music heard from the car once out (`cabin.rs`).
        crate::dlssfg::want_listener();
    }
    if c.enabled {
        // The folder's player keeps a ring for either way into the game: the mixer's hook or the station.
        spotify::start(Settings { volume: c.volume, kind: c.kind, music_dir: c.music_dir.clone(), shuffle: c.shuffle, title: c.title, ingame: c.ingame || c.xma });
        tracing::info!(
            source = ?c.kind,
            playlist = %c.source.uri(),
            music_dir = %c.music_dir.display(),
            shuffle = c.shuffle,
            cabin = c.cabin,
            ingame = c.ingame,
            xma = c.xma,
            xma_contexts = ?c.xma_contexts,
            volume = c.volume,
            group = c.group,
            follow = c.follow,
            reference_db = c.reference_db,
            start_on = c.start_on,
            mode_key = ?c.mode_key.map(crate::modules::gameinput::mouse::vk_name),
            next_key = ?c.next_key.map(crate::modules::gameinput::mouse::vk_name),
            prev_key = ?c.prev_key.map(crate::modules::gameinput::mouse::vk_name),
            pad_mode = ?c.pad_mode,
            pad_next = ?c.pad_next,
            pad_prev = ?c.pad_prev,
            "radio music: on. In a vehicle, F3 (or two short presses of d-pad down) turns the game's radio into your music and back; F1 / F2 (or R3 pressed twice / once) skip a track"
        );
    }
    if c.xma && (c.enabled || c.probe) {
        xma::configure(c.xma_contexts.clone());
    }
    if c.probe {
        tracing::info!("radio probe: on (the XMA contexts that start and stop and those running each second, the seat, every pad, stick and key press with its duration, the mixer's groups once a second, groups that start and stop)");
    }
}

/// The game ends (every exit path): the music is paused and Spotify's volume is put back as it was.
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
        assert!(!c.enabled && !c.probe && !c.shuffle);
        assert!(c.start_on, "the mode is on when the game starts, once the radio mode is asked for");
        assert!(!c.follow, "the volume is constant by default");
        assert!(!c.ingame && !c.xma, "neither way into the game reaches the output: both off by default");
        assert!(c.xma_contexts.is_empty());
        assert!(c.cabin, "the car's acoustics are on by default");
        assert!(!Config::read(env(&[("LARP_RADIO_CABIN", "0")])).cabin);
        assert!(!c.probe_ab, "the probe's A/B phases are never on by themselves");
        assert_eq!((c.kind, c.source.clone()), (SourceKind::Auto, Source::Liked));
        assert_eq!((c.group, c.volume, c.reference_db), (1, 0.7, None));
        assert!(c.music_dir.ends_with("musique"));
        assert_eq!((c.mode_key, c.next_key, c.prev_key), (Some(0x72), Some(0x71), Some(0x70)), "F3, F2, F1");
        let b = |name, gesture| Some(Binding { bit: button_bit(name).unwrap(), gesture });
        assert_eq!(c.pad_mode, b("DOWN", Gesture::Double));
        assert_eq!(c.pad_next, b("R3", Gesture::Single));
        assert_eq!(c.pad_prev, b("R3", Gesture::Double));
    }

    #[test]
    fn the_launchers_keys_are_read() {
        let c = Config::read(env(&[
            ("LARP_RADIO_MUSIC", "1"),
            ("LARP_RADIO_SOURCE", "Dossier"),
            ("LARP_MUSIC_DIR", "D:\\Musique perso"),
            ("LARP_SPOTIFY_SOURCE", "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"),
            ("LARP_RADIO_SHUFFLE", "1"),
            ("LARP_RADIO_VOLUME", "65"),
            ("LARP_RADIO_FOLLOW", "0"),
            ("LARP_RADIO_MUSIC_INGAME", "0"),
            ("LARP_RADIO_REFERENCE_DB", "-22.5"),
            ("LARP_RADIO_GROUP", "7"),
            ("LARP_RADIO_START", "0"),
            ("LARP_RADIO_PROBE", "1"),
            ("LARP_RADIO_MODE_KEY", "f4"),
            ("LARP_RADIO_NEXT_KEY", "none"),
            ("LARP_RADIO_PAD_MODE", "dup-long"),
            ("LARP_RADIO_PAD_NEXT", "DRIGHT-double"),
            ("LARP_RADIO_PAD_PREV", "none"),
        ]));
        assert!(c.enabled && c.shuffle && c.probe && !c.follow && !c.start_on && !c.ingame);
        assert_eq!(c.kind, SourceKind::Folder);
        assert_eq!(c.music_dir, PathBuf::from("D:\\Musique perso"));
        assert_eq!(c.source, Source::Context("playlist:37i9dQZF1DXcBWIGoYBM5M".into()));
        assert_eq!((c.volume, c.group, c.reference_db), (0.65, 7, Some(-22.5)));
        assert_eq!((c.mode_key, c.next_key, c.prev_key), (Some(0x73), None, Some(0x70)));
        assert_eq!(c.pad_mode, Some(Binding { bit: 0x40, gesture: Gesture::Long }));
        assert_eq!(c.pad_next, Some(Binding { bit: 0x200, gesture: Gesture::Double }));
        assert_eq!(c.pad_prev, None);
    }

    #[test]
    fn the_older_spotify_names_still_work_and_the_new_ones_win() {
        let c = Config::read(env(&[("LARP_SPOTIFY", "1"), ("LARP_SPOTIFY_VOLUME", "50"), ("LARP_SPOTIFY_SHUFFLE", "1")]));
        assert!(c.enabled && c.shuffle);
        assert_eq!(c.volume, 0.5);
        let c = Config::read(env(&[("LARP_SPOTIFY_VOLUME", "50"), ("LARP_RADIO_VOLUME", "20")]));
        assert_eq!(c.volume, 0.2);
        assert!(!c.enabled);
    }

    #[test]
    fn a_scripted_input_never_starts_the_music() {
        let c = Config::read(env(&[("LARP_RADIO_MUSIC", "1"), ("LARP_INPUT_SCRIPT", "D:\\test\\script.txt")]));
        assert!(!c.enabled);
        // An empty value is not a script.
        assert!(Config::read(env(&[("LARP_RADIO_MUSIC", "1"), ("LARP_INPUT_SCRIPT", "")])).enabled);
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let c = Config::read(env(&[
            ("LARP_RADIO_MUSIC", "0"),
            ("LARP_SPOTIFY_SOURCE", "javascript:alert(1)"),
            ("LARP_RADIO_SOURCE", "youtube"),
            ("LARP_RADIO_GROUP", "64"),
            ("LARP_RADIO_VOLUME", "loud"),
            ("LARP_RADIO_REFERENCE_DB", "12"),
            ("LARP_RADIO_MODE_KEY", "F10"),
            ("LARP_RADIO_NEXT_KEY", ""),
            ("LARP_RADIO_PREV_KEY", "banana"),
            ("LARP_RADIO_PAD_MODE", "lb-double"),
            ("LARP_RADIO_PAD_NEXT", "banana"),
            ("LARP_RADIO_PAD_PREV", "r3-triple"),
        ]));
        assert!(!c.enabled);
        assert_eq!((c.kind, c.source.clone()), (SourceKind::Auto, Source::Liked));
        assert_eq!((c.group, c.volume, c.reference_db), (1, 0.7, None));
        assert_eq!((c.mode_key, c.next_key, c.prev_key), (Some(0x72), Some(0x71), Some(0x70)), "the runner's F10 and a non-key fall back");
        let d = Config::read(env(&[]));
        assert_eq!((c.pad_mode, c.pad_next, c.pad_prev), (d.pad_mode, d.pad_next, d.pad_prev), "a bumper, junk and an unknown gesture: the defaults");
        // Past the ends, the volume stops at them.
        assert_eq!(Config::read(env(&[("LARP_RADIO_VOLUME", "250")])).volume, 1.0);
        assert_eq!(Config::read(env(&[("LARP_RADIO_VOLUME", "-5")])).volume, 0.0);
    }

    #[test]
    fn pad_gestures_are_a_button_and_a_gesture_and_the_bumpers_are_refused() {
        let ok = |t: &str| Binding::parse(t).unwrap().unwrap();
        assert_eq!(ok("ddown-double"), Binding { bit: DOWN, gesture: Gesture::Double });
        assert_eq!(ok(" R3-Single "), Binding { bit: 0x2000, gesture: Gesture::Single });
        assert_eq!(ok("dleft-long"), Binding { bit: LEFT, gesture: Gesture::Long });
        assert_eq!(ok("dpad_up-tap"), Binding { bit: UP, gesture: Gesture::Single });
        assert_eq!(Binding::parse("none"), Ok(None));
        for bad in ["lb-single", "RB-double", "l1-long", "r3", "r3-", "-double", "r3-twice", "nope-single"] {
            assert!(Binding::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_sources_have_their_names() {
        for (text, kind) in [("", SourceKind::Auto), ("AUTO", SourceKind::Auto), ("spotify", SourceKind::Spotify), ("dossier", SourceKind::Folder), ("folder", SourceKind::Folder)] {
            assert_eq!(SourceKind::parse(text), Some(kind), "{text}");
        }
        assert_eq!(SourceKind::parse("soundcloud"), None);
    }

    #[test]
    fn button_names_come_to_the_titles_bits() {
        assert_eq!(button_bit("lb"), Some(0x400));
        assert_eq!(button_bit(" Right "), Some(0x200));
        assert_eq!(button_bit("nope"), None);
        assert_eq!(button_bit("dpad_left"), Some(LEFT));
        assert_eq!(button_bit("R1"), Some(0x800));
        assert_eq!((UP, DOWN), (button_bit("UP").unwrap(), button_bit("DOWN").unwrap()));
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// Feeds a press and a release at the given times; the gestures told, with when.
    fn play(p: &mut Presses, t0: Instant, presses: &[(u64, u64)], until: u64) -> Vec<(u64, Gesture)> {
        let mut told = Vec::new();
        let mut t = 0;
        while t <= until {
            let down = presses.iter().any(|(from, to)| t >= *from && t < *to);
            if let Some(g) = p.step(at(t0, t), down, true) {
                told.push((t, g));
            }
            t += 10;
        }
        told
    }

    #[test]
    fn a_short_press_is_told_once_the_wait_for_a_second_one_is_over() {
        let t0 = Instant::now();
        let mut p = Presses::default();
        // 170 ms down (the log's taps): single, 300 ms after it is let go.
        let told = play(&mut p, t0, &[(0, 170)], 1000);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].1, Gesture::Single);
        assert!((470..=490).contains(&told[0].0), "{told:?}");
    }

    #[test]
    fn two_short_presses_in_a_row_are_one_double_and_no_single() {
        let t0 = Instant::now();
        let mut p = Presses::default();
        // The log's pair: 110 ms down, 90 ms apart.
        let told = play(&mut p, t0, &[(0, 110), (200, 320)], 1500);
        assert_eq!(told.iter().map(|t| t.1).collect::<Vec<_>>(), vec![Gesture::Double]);
        assert_eq!(told[0].0, 320, "on the second let go");
        // A third press is the first of the next pair, and a slow pair is two singles.
        let mut p = Presses::default();
        let told = play(&mut p, t0, &[(0, 100), (700, 800)], 1500);
        assert_eq!(told.iter().map(|t| t.1).collect::<Vec<_>>(), vec![Gesture::Single, Gesture::Single]);
    }

    #[test]
    fn a_press_past_250_ms_is_a_hold_and_tells_nothing_but_a_long() {
        let t0 = Instant::now();
        let mut p = Presses::default();
        // 400 ms: the game's own action (R3 held: look behind).
        assert!(play(&mut p, t0, &[(0, 400)], 1500).is_empty());
        // A short press right after a hold is a single of its own.
        let mut p = Presses::default();
        let told = play(&mut p, t0, &[(0, 900), (1000, 1100)], 2500);
        assert_eq!(told.iter().map(|t| t.1).collect::<Vec<_>>(), vec![Gesture::Long, Gesture::Single]);
        assert!((600..=620).contains(&told[0].0), "a long is told while it is held: {told:?}");
        // A short press and a hold in a row: neither is a double.
        let mut p = Presses::default();
        let told = play(&mut p, t0, &[(0, 100), (200, 900)], 2000);
        assert_eq!(told.iter().map(|t| t.1).collect::<Vec<_>>(), vec![Gesture::Long]);
    }

    #[test]
    fn out_of_a_vehicle_or_with_the_mode_off_it_forgets() {
        let t0 = Instant::now();
        let mut p = Presses::default();
        assert_eq!(p.step(at(t0, 0), true, true), None);
        assert_eq!(p.step(at(t0, 100), false, true), None);
        assert_eq!(p.step(at(t0, 150), true, false), None);
        assert_eq!(p.step(at(t0, 250), false, true), None, "the first press was forgotten: nothing is told");
        assert_eq!(p.step(at(t0, 900), false, true), None);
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
    fn the_games_radio_is_cut_fast_and_comes_back_slowly() {
        // Group 40 is ours alone in this test (the statics are shared).
        let g = 40usize;
        MUTE.store(0, Ordering::Relaxed);
        assert_eq!(note_group(g, 64, 0.1), 1.0);
        MUTE.fetch_or(1 << g, Ordering::Relaxed);
        let mut frames = 0;
        let mut last = 1.0;
        loop {
            let gain = note_group(g, 64, 0.1);
            assert!(gain <= last && last - gain < 0.08, "{last} -> {gain}: no jump");
            last = gain;
            frames += 1;
            if gain == 0.0 {
                break;
            }
            assert!(frames < 400);
        }
        assert!((29..=31).contains(&frames), "{frames} frames: under 0.2 s");
        assert_eq!(note_group(g, 64, 0.1), 0.0, "stays silent");
        MUTE.fetch_and(!(1 << g), Ordering::Relaxed);
        assert!(note_group(g, 64, 0.1) < 0.01);
        for _ in 0..100 {
            note_group(g, 64, 0.1);
        }
        assert!(note_group(g, 64, 0.1) < 0.25, "not back before half a second");
        for _ in 0..140 {
            note_group(g, 64, 0.1);
        }
        assert_eq!(note_group(g, 64, 0.1), 1.0);
        // The peak is counted before the gain, and a group out of range is left alone.
        let w = take_window();
        assert!(w.peak[g] >= 0.1 && w.frames[g] > 200);
        assert_eq!(note_group(99, 64, 0.5), 1.0);
    }

    #[test]
    fn the_games_radio_is_cut_whenever_the_mode_is_on_whatever_the_music_does() {
        // The cut depends on the mode alone: playing, paused for a passing reason, starting.
        assert_eq!(mute_bits(true, 1), 1 << 1);
        assert_eq!(mute_bits(true, 7), 1 << 7);
        assert_eq!(mute_bits(false, 1), 0, "mode off: the game's radio is back");
        // And the fade really reaches silence from any position within 0.2 s.
        for start in [1.0f32, 0.6, 0.1] {
            let (mut x, mut gain, mut frames) = (start, 1.0, 0);
            while gain > 0.0 {
                (x, gain) = fade_step(x, true);
                frames += 1;
            }
            assert!(frames <= 30, "{frames}");
        }
    }

    #[test]
    fn the_station_setting_and_the_named_contexts_are_read() {
        assert!(!Config::read(env(&[("LARP_RADIO_MUSIC_XMA", "0")])).xma);
        assert!(Config::read(env(&[("LARP_RADIO_MUSIC_XMA", "1")])).xma);
        let c = Config::read(env(&[("LARP_RADIO_XMA_CONTEXTS", " 4, 9;x ")]));
        assert_eq!(c.xma_contexts, vec![4, 9]);
        assert!(Config::read(env(&[("LARP_RADIO_XMA_CONTEXTS", "")])).xma_contexts.is_empty());
    }

    #[test]
    fn the_radio_group_is_not_cut_when_the_music_plays_as_the_games_station() {
        assert_eq!(mute_for(true, 1, true), 0, "the group carries our music: no cut");
        assert_eq!(mute_for(true, 1, false), 1 << 1, "Spotify, or no ring yet: the old cut");
        assert_eq!(mute_for(false, 1, false), 0);
    }

    #[test]
    fn the_mixers_mix_gives_way_to_the_station() {
        let mut c = Config::read(env(&[("LARP_RADIO_MUSIC", "1"), ("LARP_RADIO_MUSIC_INGAME", "1"), ("LARP_RADIO_MUSIC_XMA", "1")]));
        assert!(c.ingame && c.xma, "both asked for");
        assert!(!mixes_into(&c, 1, true), "the station wins: the mixer's hook adds nothing");
        c.xma = false;
        assert!(mixes_into(&c, 1, true) && !mixes_into(&c, 2, true), "the mixer's mix, in the radio's group only");
    }

    #[test]
    fn the_bumpers_are_lb_and_rb() {
        assert_eq!(BUMPERS, button_bit("LB").unwrap() | button_bit("RB").unwrap());
    }

    #[test]
    fn the_volume_in_a_vehicle_is_constant_by_default() {
        // No ducking unless asked: the config says so, and the volume is the base times the fade.
        assert!(!Config::read(env(&[])).follow);
        assert!(Config::read(env(&[("LARP_RADIO_FOLLOW", "1")])).follow);
        let base = fader::base_from_setting(0.7);
        for noise_db in [-50.0f32, -30.0, -10.0] {
            let _ = noise_db; // a noise or a voice changes nothing: nothing reads it without the option
            assert_eq!(fader::volume(base, 1.0, 1.0), base);
        }
    }

    #[test]
    fn the_music_waits_for_the_engine_and_plays_with_the_game_radio_off() {
        // In a vehicle in play, the engine not running: paused, and the probe says why.
        assert_eq!(music_status(true, false, Some("engine off")), "paused: engine off");
        // The engine runs, whatever the game's radio does (its group is not asked).
        assert_eq!(music_status(true, true, None), "playing");
        assert_eq!(music_status(false, true, None), "paused: mode off");
        assert_eq!(music_status(true, false, Some("menu")), "paused: menu");
        assert_eq!(music_status(true, false, Some("game in background")), "paused: game in background");
    }

    #[test]
    fn the_engine_group_is_read_by_default_and_can_be_left_out() {
        assert_eq!(Config::read(env(&[])).engine_group, Some(12));
        assert_eq!(Config::read(env(&[("LARP_RADIO_ENGINE_GROUP", "none")])).engine_group, None);
        assert_eq!(Config::read(env(&[("LARP_RADIO_ENGINE_GROUP", "9")])).engine_group, Some(9));
        assert_eq!(Config::read(env(&[("LARP_RADIO_ENGINE_GROUP", "99")])).engine_group, Some(12));
    }

    #[test]
    fn the_volume_under_a_voice_is_the_base_minus_ten_db_and_never_under_minus_twelve() {
        let base = fader::base_from_setting(0.7);
        // The game's radio off, the ambience steady: the volume is the base.
        let mut d = duck::Duck::default();
        for _ in 0..400 {
            assert_eq!(d.step(0.05, -50.0), 0.0);
        }
        assert_eq!(fader::volume(base, 1.0, duck::share(0.0)), base);
        // A voice: down by 10 dB, above the -12 dB floor.
        let deepest = (0..100).map(|_| d.step(0.05, -20.0)).fold(0.0, f32::max);
        let v = fader::volume(base, 1.0, duck::share(deepest));
        assert!(v >= base * fader::FOLLOW_FLOOR && (v / base - 0.316).abs() < 0.02, "{v}");
        // It is over: the base volume again.
        let after = (0..40).map(|_| d.step(0.05, -50.0)).last().unwrap();
        assert_eq!(fader::volume(base, 1.0, duck::share(after)), base);
    }

    #[test]
    fn the_music_heard_from_outside_ends_quiet_and_comes_from_the_car() {
        use cabin::Scene;
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // On foot with nothing lingering (the linger is over, the music fades out): outside and
        // far, never the cabin's full sound (the spike before the music stopped).
        let p = acoustics(at(9_000), false, None, None, None);
        assert_eq!((p.scene, p.distance, p.gone), (Scene::Outside, 1.0, 1.0));
        // The last 2.5 s of the 7 die away, and it has gone when it stops.
        assert_eq!(acoustics(at(4_000), false, None, Some(t0), None).gone, 0.0);
        assert!(acoustics(at(5_750), false, None, Some(t0), None).gone > 0.45);
        assert_eq!(acoustics(at(7_000), false, None, Some(t0), None).gone, 1.0);
        // Just out: a door open, then closed.
        assert_eq!(acoustics(at(500), false, None, Some(t0), None).scene, Scene::DoorOpen);
        assert_eq!(acoustics(at(2_000), false, None, Some(t0), None).scene, Scene::Outside);
        // Without the camera: walking away with the time.
        let early = acoustics(at(2_000), false, None, Some(t0), None).distance;
        let late = acoustics(at(6_500), false, None, Some(t0), None).distance;
        assert!(late > early + 0.5, "{early} -> {late}");
        // With it: the car 4 m to the camera's right is heard on the right, near.
        let l = crate::dlssfg::Listener { position: [0.0, 0.0, 0.0], right: [1.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0] };
        let p = acoustics(at(2_000), false, None, Some(t0), Some(([4.0, 0.0, 0.0], l)));
        assert!(p.pan > 0.95 && p.behind == 0.0 && p.distance < 0.2, "{p:?}");
        // 30 m behind: far, from behind, in the middle.
        let p = acoustics(at(2_000), false, None, Some(t0), Some(([0.0, -30.0, 0.0], l)));
        assert!(p.distance == 1.0 && p.behind > 0.95 && p.pan.abs() < 0.05, "{p:?}");
        // In the car: the door, then the cabin, never panned.
        assert_eq!(acoustics(at(300), true, Some(t0), None, None).scene, Scene::DoorOpen);
        let p = acoustics(at(2_000), true, Some(t0), None, Some(([4.0, 0.0, 0.0], l)));
        assert_eq!((p.scene, p.pan), (Scene::Cabin, 0.0));
    }
}
