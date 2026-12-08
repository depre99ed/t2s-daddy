//! The save assist, for the launcher's save vault (`docs/sauvegardes.md`).
//! Off unless `LARP_SAVE_ASSIST=1` (or `observe`): without it nothing here
//! runs, no thread starts, and the poll, the rumble and the saves are as
//! before.
//!
//! - Every save the title commits, or fails to commit, is told to the
//!   launcher (`LARP_EVENTS_FILE`, JSON Lines, [`events`]): container,
//!   version, the title of its header, and whether it follows a request of
//!   the runner's (`combo`, `prompt`) or the title saved by itself (`game`).
//! - LB + RB + d-pad down held a second (L1 + R1 + down on a PlayStation
//!   pad; `modules::gameinput::save_keys`), or the save key
//!   (`LARP_SAVE_KEY`, [`key`]), asks the title to save.
//! - After `LARP_SAVE_PROMPT_MIN` minutes (15 by default; 0 never) without a
//!   save of a slot (`SARC*`), a notice at the top proposes one, when
//!   nothing is against it; it shows 8 s, and comes back no sooner than 5
//!   minutes later. Toasts say what became of a request.
//!
//! The title saves through its own routine only: the runner never writes a
//! save. Asking it to, and knowing when it may (no mission, combat, wanted
//! level, cutscene, load), takes the title's script natives, which the
//! runner does not call: a provider of the title's state
//! ([`game_state::GameState`]) tells what it can. The default, when no
//! companion plugin answers on the bridge's page, knows nothing
//! ([`game_state::Unknown`] or a silent [`game_state::Bridge`]): the runner
//! goes by its own signals (the F10 menu, the world map, the window's focus,
//! the title's pause flags and local player on build 1.0.2.1, the pipelines'
//! hold, saves in progress, the time since the last save), the proposal is a
//! reminder to save from the title's menu, and the chord answers
//! "unavailable".
//!
//! `LARP_SAVE_ASSIST=observe`: the events and the log only (no chord, no
//! proposal, no request; the bridge's plugin probes and never asks).
//! `LARP_SAVE_DEBUG=1`: every change of what is read, every proposal and
//! request, in the log at info.

mod events;
mod game_state;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use events::Field;
use game_state::{Answer, GameState, Link, Reason, View};

/// A line of the log: at info with `LARP_SAVE_DEBUG=1`, else at debug.
macro_rules! note {
    ($($arg:tt)*) => {
        if CONFIG.debug {
            tracing::info!("save assist: {}", format_args!($($arg)*));
        } else {
            tracing::debug!("save assist: {}", format_args!($($arg)*));
        }
    };
}

/// How long the chord is held before it asks.
pub(crate) const CHORD_HOLD: Duration = Duration::from_secs(1);
/// After the chord broke, how long at most its buttons are still held back
/// from the title (less once each is up).
const CHORD_RELEASE: Duration = Duration::from_millis(350);
/// How often the state is looked at.
const TICK: Duration = Duration::from_millis(100);
/// How long a proposal shows.
const PROMPT_SHOWS: Duration = Duration::from_secs(8);
/// After a proposal went (answered or not), the next comes no sooner.
const PROMPT_AGAIN: Duration = Duration::from_secs(5 * 60);
/// The provider answers a request within this, or it counts as unavailable.
const ANSWER_WITHIN: Duration = Duration::from_secs(3);
/// A slot the title commits within this after it queued a request is that
/// request's save.
const COMMIT_WITHIN: Duration = Duration::from_secs(120);
/// A save update opened this recently and not closed is a save under way.
const UPDATE_LASTS: Duration = Duration::from_secs(30);
/// After a slot's commit, this long counts as a save under way.
const AFTER_COMMIT: Duration = Duration::from_secs(10);
/// How long a toast shows; "save asked for" shows until its outcome, this at most.
const TOAST_SHOWS: Duration = Duration::from_secs(4);
const REQUESTED_SHOWS: Duration = Duration::from_secs(20);
/// The pads' shake when the title queued a save asked for from a pad.
const PULSE: Duration = Duration::from_millis(120);
/// How often the kind of pad is looked for again, for the proposal's text.
const PADS_EVERY: Duration = Duration::from_secs(60);
/// The save key when `LARP_SAVE_KEY` is not set (the contract's: F8), and the
/// one taken instead when the key asked for is the runner's own (F11).
const DEFAULT_KEY: u8 = 0x77;
const FREE_KEY: u8 = 0x7A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    /// Events and log only.
    Observe,
    On,
}

struct Config {
    mode: Mode,
    /// `LARP_SAVE_PROMPT_MIN`; `None`: no proposal.
    prompt_after: Option<Duration>,
    /// `LARP_EVENTS_FILE`.
    events: Option<PathBuf>,
    /// `LARP_SAVE_DEBUG`.
    debug: bool,
}

/// Read once; with the assist off nothing but `LARP_SAVE_ASSIST` is read.
static CONFIG: LazyLock<Config> = LazyLock::new(|| {
    let mode = mode(std::env::var("LARP_SAVE_ASSIST").ok().as_deref());
    if mode == Mode::Off {
        return Config { mode, prompt_after: None, events: None, debug: false };
    }
    Config {
        mode,
        prompt_after: prompt_after(std::env::var("LARP_SAVE_PROMPT_MIN").ok().as_deref()),
        events: std::env::var_os("LARP_EVENTS_FILE").filter(|p| !p.is_empty()).map(PathBuf::from),
        debug: larp_core::switch::on("LARP_SAVE_DEBUG"),
    }
});

/// `LARP_SAVE_ASSIST`: `1` (or on, true, yes) on, `observe`, anything else off.
fn mode(value: Option<&str>) -> Mode {
    let Some(value) = value else { return Mode::Off };
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Mode::On,
        "observe" => Mode::Observe,
        "" | "0" | "off" | "false" | "no" => Mode::Off,
        other => {
            tracing::warn!("LARP_SAVE_ASSIST: {other:?} is not 1, 0 or observe: the save assist stays off");
            Mode::Off
        }
    }
}

/// `LARP_SAVE_PROMPT_MIN`: whole minutes, 15 when unset, `None` for 0.
fn prompt_after(value: Option<&str>) -> Option<Duration> {
    let minutes = match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => 15,
        Some(v) => match v.parse::<u64>() {
            Ok(minutes) => minutes.min(24 * 60),
            Err(_) => {
                tracing::warn!("LARP_SAVE_PROMPT_MIN: {v:?} is not a whole number of minutes: 15");
                15
            }
        },
    };
    (minutes > 0).then(|| Duration::from_secs(minutes * 60))
}

fn events_path() -> Option<PathBuf> {
    CONFIG.events.clone()
}

/// Whether the assist runs (`LARP_SAVE_ASSIST=1` or `observe`): the title's
/// saves are watched.
pub(crate) fn observing() -> bool {
    CONFIG.mode != Mode::Off
}

/// Whether it takes the chord and the key, proposes and asks (`=1`).
pub(crate) fn takes_input() -> bool {
    CONFIG.mode == Mode::On
}

/// The title's image when it is build 1.0.2.1, whose pause flags and local
/// player are read ([`Runner`]); 0 otherwise.
static TITLE: AtomicUsize = AtomicUsize::new(0);
/// The keyboard drives the title (the proposal names the key, not the chord).
static KEYBOARD: AtomicBool = AtomicBool::new(false);
/// A PlayStation pad is connected (the proposal names L1 + R1).
static PLAYSTATION: AtomicBool = AtomicBool::new(false);

/// Starts the save assist when `LARP_SAVE_ASSIST` asks for it; does nothing
/// otherwise. Called once, after the title's image is mapped and the
/// runner's own keys are known (`crate::vehicle::install`), before the title
/// runs.
///
/// # Safety
/// `base` is the mapped title image, and `blake3_hex` the hex of its BLAKE3
/// hash (or its first digits).
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !observing() {
        return;
    }
    if blake3_hex.to_ascii_lowercase().starts_with(crate::vehicle::BUILD_1_0_2_1) {
        TITLE.store(base, Ordering::Release);
    }
    let provider: Box<dyn GameState> = match game_state::Bridge::open(takes_input(), CONFIG.debug) {
        Some(bridge) => Box::new(bridge),
        None => Box::new(game_state::Unknown),
    };
    let what = provider.describe();
    *state() = Some(Assist::new(provider));
    events::emit("session", &[("state", Field::Text("start"))]);
    let save_key = if takes_input() {
        key().map_or_else(|| "none".to_owned(), crate::modules::gameinput::mouse::vk_name)
    } else {
        "-".to_owned()
    };
    let events_file = CONFIG.events.as_deref().map_or_else(|| "none".to_owned(), |p| p.display().to_string());
    tracing::info!(
        mode = ?CONFIG.mode,
        prompt_after_min = CONFIG.prompt_after.map_or(0, |d| d.as_secs() / 60),
        key = %save_key,
        events = %events_file,
        title_flags = TITLE.load(Ordering::Relaxed) != 0,
        "save assist: on; {what}"
    );
    let spawned = std::thread::Builder::new().name("save assist".to_owned()).spawn(|| {
        larp_tracy::thread_name("save assist");
        crate::modules::placement::background_thread();
        let mut pads_seen: Option<Instant> = None;
        loop {
            std::thread::sleep(TICK);
            if takes_input()
                && CONFIG.prompt_after.is_some()
                && pads_seen.is_none_or(|at| at.elapsed() >= PADS_EVERY)
            {
                PLAYSTATION.store(crate::modules::gameinput::playstation_pad_present(), Ordering::Relaxed);
                pads_seen = Some(Instant::now());
            }
            let runner = Runner::now();
            let now = Instant::now();
            if due_from_menu(now) {
                request(false);
            }
            if let Some(s) = state().as_mut() {
                s.tick(now, &runner);
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "save assist: no thread of its own: no proposal, and no toast after a request");
    }
}

/// The process ends (`modules::gameinput::shutdown`, from every exit path):
/// the last event, on disk before the process goes (300 ms at most).
pub(crate) fn exiting() {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !observing() || ONCE.swap(true, Ordering::AcqRel) {
        return;
    }
    events::emit_and_wait("session", &[("state", Field::Text("exit"))], Duration::from_millis(300));
}

/// A slot of the title's: manual `SARC0000`-`SARC0014`, auto `SARC0015`
/// (not `Player` or the settings).
fn is_slot(container: &str) -> bool {
    container.starts_with("SARC")
}

/// The title committed version `version` of `container` (`xgamesave`); `title`
/// is its header's. Never waits on the disk.
pub(crate) fn committed(container: &str, version: u64, title: &str) {
    if !observing() {
        return;
    }
    let now = Instant::now();
    let source = match state().as_mut() {
        Some(s) => s.committed(now, is_slot(container)),
        None => "game",
    };
    note!("{container} v{version} committed ({source}): {title:?}");
    events::emit(
        "save_committed",
        &[
            ("container", Field::Text(container)),
            ("version", Field::Number(version)),
            ("source", Field::Text(source)),
            ("title", Field::Text(title)),
        ],
    );
}

/// An update of `container` failed with `hresult`: nothing was committed.
pub(crate) fn failed(container: &str, hresult: i32) {
    if !observing() {
        return;
    }
    let now = Instant::now();
    if let Some(s) = state().as_mut() {
        s.failed(now, is_slot(container), hresult);
    }
    let hresult = format!("0x{:08X}", hresult as u32);
    note!("{container}: the update failed ({hresult})");
    events::emit("save_failed", &[("container", Field::Text(container)), ("hresult", Field::Text(&hresult))]);
}

/// The title read `container`'s game data: a save is being loaded.
pub(crate) fn loaded(container: &str) {
    if !observing() || !is_slot(container) {
        return;
    }
    note!("{container} read: a save is loaded");
    if let Some(s) = state().as_mut() {
        s.saw_save = true;
    }
}

/// The title opened an update of `container` (a save under way until closed).
pub(crate) fn update_opened(container: &str) {
    if !observing() || !is_slot(container) {
        return;
    }
    if let Some(s) = state().as_mut() {
        s.open_updates = s.open_updates.saturating_add(1);
        s.update_at = Some(Instant::now());
    }
}

/// The title closed an update of `container`.
pub(crate) fn update_closed(container: &str) {
    if !observing() || !is_slot(container) {
        return;
    }
    if let Some(s) = state().as_mut() {
        s.open_updates = s.open_updates.saturating_sub(1);
    }
}

/// The save key: `LARP_SAVE_KEY` (a key name as in `controls.ini`; `none`
/// for no key), F8 when unset. A key the runner already takes (F5 to F10:
/// F8 is the vehicle camera's auto-center switch once its hook is in, and
/// the pass recorder's in a diagnostics build) gives F11 instead, said once
/// in the log. Read the first time it is asked for, after the hooks are in.
pub(crate) fn key() -> Option<u8> {
    static KEY: OnceLock<Option<u8>> = OnceLock::new();
    *KEY.get_or_init(|| {
        use crate::modules::gameinput::mouse::{parse_vk, vk_name};
        let asked = std::env::var("LARP_SAVE_KEY").ok();
        let asked = asked.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let wanted = match asked {
            None => DEFAULT_KEY,
            Some(name) if name.eq_ignore_ascii_case("none") || name.eq_ignore_ascii_case("off") => return None,
            // Mouse buttons (below 0x08) are not keys the poll reads.
            Some(name) => match parse_vk(name).filter(|&vk| vk >= 0x08) {
                Some(vk) => vk,
                None => {
                    tracing::warn!("LARP_SAVE_KEY: {name:?} is no key name of controls.ini: {}", vk_name(DEFAULT_KEY));
                    DEFAULT_KEY
                }
            },
        };
        match taken_by(wanted) {
            None => Some(wanted),
            Some(what) => {
                tracing::warn!(
                    "save assist: {} is {what}: the save key is {} instead (LARP_SAVE_KEY picks another)",
                    vk_name(wanted),
                    vk_name(FREE_KEY)
                );
                Some(FREE_KEY)
            }
        }
    })
}

/// The pass recorder (F8) exists only in diagnostics builds.
#[cfg(feature = "diagnostics")]
fn pass_recorder_on() -> bool {
    larp_gpu::passrec::on()
}
#[cfg(not(feature = "diagnostics"))]
fn pass_recorder_on() -> bool {
    false
}

/// What of the runner's own takes the key `vk`, if anything does.
fn taken_by(vk: u8) -> Option<&'static str> {
    match vk {
        0x74 => Some("the force on-foot switch"),
        0x75 => Some("the mouse capture switch"),
        0x76 => Some("the first person switch"),
        0x77 if crate::vehicle::auto_center_hook_active() => Some("the vehicle camera's auto-center switch"),
        0x77 if pass_recorder_on() => Some("the pass recorder's switch"),
        0x78 => Some("the performance panel's key"),
        0x79 => Some("the settings menu's key"),
        _ => None,
    }
}

/// The chord's state across polls.
struct Held {
    /// Since when the chord is whole.
    since: Option<Instant>,
    /// It asked already; again once all its buttons were let go.
    asked: bool,
    /// Its buttons are held back from the title until then.
    hide_until: Option<Instant>,
    /// The key was down at the last poll.
    key: bool,
}

impl Held {
    /// One poll: `whole`, the chord is held on a pad; `part`, one of its
    /// buttons is; `key`, the save key is down. Returns whether the chord's
    /// buttons are held back from the title, and whether to ask the title to
    /// save (`Some(true)` from the pad, `Some(false)` from the key).
    fn step(&mut self, now: Instant, whole: bool, part: bool, key: bool) -> (bool, Option<bool>) {
        let mut ask = None;
        if key && !self.key {
            ask = Some(false);
        }
        self.key = key;
        if whole {
            let since = *self.since.get_or_insert(now);
            self.hide_until = Some(now + CHORD_RELEASE);
            if !self.asked && now.saturating_duration_since(since) >= CHORD_HOLD {
                self.asked = true;
                ask = Some(true);
            }
        } else {
            self.since = None;
            if !part {
                self.asked = false;
                self.hide_until = None;
            }
        }
        (self.hide_until.is_some_and(|until| now < until), ask)
    }
}

static HELD: Mutex<Held> = Mutex::new(Held { since: None, asked: false, hide_until: None, key: false });

/// One poll of the pads and the keyboard (`modules::gameinput::save_keys`,
/// with `LARP_SAVE_ASSIST=1` only): see [`Held::step`]; `keyboard`, the
/// keyboard drives the title. Returns whether the chord's buttons are held
/// back from the title.
pub(crate) fn input(whole: bool, part: bool, key: bool, keyboard: bool) -> bool {
    KEYBOARD.store(keyboard, Ordering::Relaxed);
    let (hide, ask) = HELD.lock().unwrap_or_else(PoisonError::into_inner).step(Instant::now(), whole, part, key);
    if let Some(via_pad) = ask {
        request(via_pad);
    }
    hide
}

/// After "Save now" in the settings menu, how long the title runs again before it is asked (the
/// menu's pause is let go first), and how long the ask waits at most for the menu to be closed.
const AFTER_MENU: Duration = Duration::from_millis(900);
const MENU_ASK_LASTS: Duration = Duration::from_secs(10);

/// When "Save now" was chosen in the menu, until it is asked.
static MENU_ASKED: Mutex<Option<Instant>> = Mutex::new(None);

/// "Save now" in the settings menu (which closes): the same request as the chord's, sent by the
/// assist's thread once the menu is closed and the title has run a moment.
pub(crate) fn request_after_menu() {
    if takes_input() {
        *MENU_ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }
}

/// Whether the menu's request is due now (false while it waits, or when there is none).
fn due_from_menu(now: Instant) -> bool {
    let mut held = MENU_ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(at) = *held else { return false };
    let waited = now.saturating_duration_since(at);
    if waited >= MENU_ASK_LASTS {
        *held = None;
        return false;
    }
    if waited < AFTER_MENU || crate::settings::is_open() {
        return false;
    }
    *held = None;
    true
}

/// The time since the last save of a slot seen this run: `None` with the assist off, `Some(None)`
/// before any.
pub(crate) fn last_save_ago() -> Option<Option<Duration>> {
    if !observing() {
        return None;
    }
    Some(state().as_ref().and_then(|s| s.last_save).map(|at| at.elapsed()))
}

/// The player asks for a save (the chord or the key; it accepts the
/// proposal when one shows).
fn request(via_pad: bool) {
    if !takes_input() {
        return;
    }
    let runner = Runner::now();
    let now = Instant::now();
    if let Some(s) = state().as_mut() {
        s.ask(now, &runner, via_pad);
    }
}

/// What the runner knows by itself; read outside the state's lock.
struct Runner {
    /// The F10 menu or the world map is open, the window is in the
    /// background, or (build 1.0.2.1) the title is paused or in a front-end
    /// menu.
    menu: bool,
    /// The title is held at its start while its pipelines are made, or
    /// (build 1.0.2.1) has no local player.
    loading: bool,
    /// Whether the title has a local player (build 1.0.2.1; `None` otherwise).
    player: Option<bool>,
}

impl Runner {
    fn now() -> Runner {
        let base = TITLE.load(Ordering::Acquire);
        // SAFETY: `TITLE` is build 1.0.2.1's mapped image, or 0 ([`install`]).
        let title = (base != 0).then(|| unsafe { crate::mousehook::paused_and_player_at(base) });
        let menu = crate::settings::is_open()
            || crate::mapmouse::is_map_active()
            || !focused()
            || title.is_some_and(|(paused, _)| paused);
        let loading = larp_gpu::pipeline::holding_input() || title.is_some_and(|(_, player)| !player);
        Runner { menu, loading, player: title.map(|(_, player)| player) }
    }
}

/// The foreground window is one of this process's.
#[cfg(windows)]
fn focused() -> bool {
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
fn focused() -> bool {
    true
}

/// Who asked for a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Combo,
    Prompt,
}

impl Origin {
    fn word(self) -> &'static str {
        match self {
            Origin::Combo => "combo",
            Origin::Prompt => "prompt",
        }
    }
}

/// A request under way.
#[derive(Clone, Copy)]
struct Request {
    origin: Origin,
    /// Asked from a pad (it gets the pulse).
    via_pad: bool,
    /// When it was sent; once queued, when the title queued it.
    at: Instant,
    /// The title queued its save; the next slot it commits is this one's.
    queued: bool,
}

struct Toast {
    text: String,
    tone: Tone,
    until: Instant,
}

struct Assist {
    provider: Box<dyn GameState>,
    /// The provider's link at the last look.
    link: Link,
    /// Since when the player is in the world (`None`: not yet this run).
    in_game: Option<Instant>,
    /// A slot was read or committed this run: the world is there (the last
    /// guess, without the bridge or build 1.0.2.1's flags).
    saw_save: bool,
    /// The title's last commit of a slot.
    last_save: Option<Instant>,
    /// Slot updates opened and not closed, and the last opened.
    open_updates: u32,
    update_at: Option<Instant>,
    /// The proposal showing: since when, its text.
    prompt: Option<(Instant, String)>,
    prompt_not_before: Option<Instant>,
    request: Option<Request>,
    toast: Option<Toast>,
    /// What the notice shows.
    shown: Option<(String, Tone)>,
    /// The runner's signals last logged (`LARP_SAVE_DEBUG`).
    told: Option<String>,
}

static STATE: Mutex<Option<Assist>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<Assist>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Assist {
    fn new(provider: Box<dyn GameState>) -> Assist {
        Assist {
            provider,
            link: Link::None,
            in_game: None,
            saw_save: false,
            last_save: None,
            open_updates: 0,
            update_at: None,
            prompt: None,
            prompt_not_before: None,
            request: None,
            toast: None,
            shown: None,
            told: None,
        }
    }

    fn tick(&mut self, now: Instant, runner: &Runner) {
        let view = self.provider.view(now);
        self.link = view.link;
        if CONFIG.debug {
            if let Some(line) = self.provider.changes() {
                tracing::info!("save assist: {line}");
            }
            let told = format!(
                "runner: menu {} loading {} local player {:?}; title state {:?}, against a save: {:?}",
                runner.menu, runner.loading, runner.player, view.link, view.against
            );
            if self.told.as_deref() != Some(told.as_str()) {
                tracing::info!("save assist: {told}");
                self.told = Some(told);
            }
        }
        if self.in_game.is_none() && !runner.loading && view.playing.or(runner.player).unwrap_or(self.saw_save) {
            self.in_game = Some(now);
            note!("in game");
            events::emit("session", &[("state", Field::Text("in_game"))]);
        }
        self.follow_request(now);
        self.follow_prompt(now, runner, &view);
        self.refresh_notice(now);
    }

    /// Why not propose or ask now, as far as anything tells.
    fn against(&self, now: Instant, runner: &Runner, view: &View) -> Option<Reason> {
        if runner.menu {
            return Some(Reason::Menu);
        }
        if runner.loading || self.in_game.is_none() {
            return Some(Reason::Loading);
        }
        if self.saving(now) {
            return Some(Reason::InProgress);
        }
        if view.link == Link::Stalled {
            return Some(Reason::Menu);
        }
        view.against
    }

    /// A slot's update is open, or a slot was committed a moment ago.
    fn saving(&self, now: Instant) -> bool {
        let open = self.open_updates > 0
            && self.update_at.is_some_and(|at| now.saturating_duration_since(at) < UPDATE_LASTS);
        open || self.last_save.is_some_and(|at| now.saturating_duration_since(at) < AFTER_COMMIT)
    }

    /// The player asked (chord or key).
    fn ask(&mut self, now: Instant, runner: &Runner, via_pad: bool) {
        self.send(now, runner, via_pad);
        self.refresh_notice(now);
    }

    fn send(&mut self, now: Instant, runner: &Runner, via_pad: bool) {
        let origin = match self.prompt.take() {
            Some(_) => {
                note!("proposal accepted");
                self.prompt_not_before = Some(now + PROMPT_AGAIN);
                events::emit("save_prompt", &[("state", Field::Text("accepted"))]);
                Origin::Prompt
            }
            None => Origin::Combo,
        };
        if self.request.is_some() {
            return self.refused(now, origin, Reason::InProgress);
        }
        let view = self.provider.view(now);
        self.link = view.link;
        let against = if view.link == Link::None { Some(Reason::Unavailable) } else { self.against(now, runner, &view) };
        if let Some(reason) = against {
            return self.refused(now, origin, reason);
        }
        if let Err(reason) = self.provider.ask(now) {
            return self.refused(now, origin, reason);
        }
        note!("request ({}) sent to the title", origin.word());
        self.request = Some(Request { origin, via_pad, at: now, queued: false });
        self.toast = Some(Toast {
            text: larp_core::i18n::text("save.requested").to_owned(),
            tone: Tone::Text,
            until: now + REQUESTED_SHOWS,
        });
    }

    /// A request refused: told to the launcher and the player.
    fn refused(&mut self, now: Instant, origin: Origin, reason: Reason) {
        note!("request ({}) refused: {}", origin.word(), reason.word());
        events::emit(
            "save_request",
            &[
                ("source", Field::Text(origin.word())),
                ("result", Field::Text("refused")),
                ("reason", Field::Text(reason.word())),
            ],
        );
        self.request = None;
        let why = larp_core::i18n::text(reason.text_key());
        self.toast(now, larp_core::i18n::format("save.refused", &[&why]), Tone::Fixed);
    }

    fn toast(&mut self, now: Instant, text: String, tone: Tone) {
        self.toast = Some(Toast { text, tone, until: now + TOAST_SHOWS });
    }

    /// The provider's answer to a request sent, or its time up; a request
    /// queued that no save followed in time ends.
    fn follow_request(&mut self, now: Instant) {
        let Some(request) = self.request else { return };
        if request.queued {
            if now.saturating_duration_since(request.at) > COMMIT_WITHIN {
                note!("no slot was committed within {} s of the request queued", COMMIT_WITHIN.as_secs());
                self.request = None;
                self.toast = None;
            }
            return;
        }
        match self.provider.answer() {
            Some(Answer::Queued) => {
                note!("the title queued its save ({})", request.origin.word());
                events::emit(
                    "save_request",
                    &[("source", Field::Text(request.origin.word())), ("result", Field::Text("queued"))],
                );
                if request.via_pad {
                    crate::modules::gameinput::pulse(PULSE);
                }
                self.request = Some(Request { at: now, queued: true, ..request });
            }
            Some(Answer::Refused(reason)) => self.refused(now, request.origin, reason),
            None if now.saturating_duration_since(request.at) > ANSWER_WITHIN => {
                self.refused(now, request.origin, Reason::Unavailable);
            }
            None => {}
        }
    }

    /// Shows the proposal when it is due and nothing is against it; takes it
    /// away when its time is up or something is.
    fn follow_prompt(&mut self, now: Instant, runner: &Runner, view: &View) {
        if !takes_input() {
            return;
        }
        let Some(after) = CONFIG.prompt_after else { return };
        let against = self.against(now, runner, view);
        if let Some(since) = self.prompt.as_ref().map(|(at, _)| *at) {
            if now.saturating_duration_since(since) >= PROMPT_SHOWS || against.is_some() {
                note!("proposal expired (against it now: {against:?})");
                self.prompt = None;
                self.prompt_not_before = Some(now + PROMPT_AGAIN);
                events::emit("save_prompt", &[("state", Field::Text("expired"))]);
            }
            return;
        }
        let Some(start) = self.in_game else { return };
        let last = self.last_save.map_or(start, |saved| saved.max(start));
        let without = now.saturating_duration_since(last);
        let due = without >= after && self.prompt_not_before.is_none_or(|not_before| now >= not_before);
        if due && against.is_none() && self.request.is_none() {
            let text = self.prompt_text(without);
            note!("proposal shown: {text}");
            self.prompt = Some((now, text));
            events::emit("save_prompt", &[("state", Field::Text("shown"))]);
        }
    }

    /// The proposal's text: the chord (or the key, when the keyboard drives
    /// the title); a reminder when nothing can ask the title.
    fn prompt_text(&self, without: Duration) -> String {
        if self.link != Link::Live {
            return larp_core::i18n::format("save.reminder", &[&(without.as_secs() / 60)]);
        }
        if KEYBOARD.load(Ordering::Relaxed)
            && let Some(vk) = key()
        {
            let name = crate::modules::gameinput::mouse::vk_name(vk);
            return larp_core::i18n::format("save.prompt_key", &[&name]);
        }
        let chord = if PLAYSTATION.load(Ordering::Relaxed) { "L1 + R1 + ↓" } else { "LB + RB + ↓" };
        larp_core::i18n::format("save.prompt", &[&chord])
    }

    /// A slot (`slot`) or another container committed; the request's origin
    /// when it is the save a queued request asked for, else `game`.
    fn committed(&mut self, now: Instant, slot: bool) -> &'static str {
        if !slot {
            return "game";
        }
        self.follow_request(now);
        self.saw_save = true;
        self.last_save = Some(now);
        let Some(request) = self.request.filter(|request| request.queued) else { return "game" };
        self.request = None;
        self.toast(now, larp_core::i18n::text("save.saved").to_owned(), Tone::Now);
        self.refresh_notice(now);
        request.origin.word()
    }

    /// An update failed; the player is told when it is the save asked for.
    fn failed(&mut self, now: Instant, slot: bool, hresult: i32) {
        if !slot {
            return;
        }
        self.follow_request(now);
        if self.request.is_some_and(|request| request.queued) {
            self.request = None;
            let code = format!("0x{:08X}", hresult as u32);
            self.toast(now, larp_core::i18n::format("save.failed", &[&code]), Tone::Fixed);
            self.refresh_notice(now);
        }
    }

    /// The notice: the toast, else the proposal, else none; drawn again only
    /// when its text changes.
    fn refresh_notice(&mut self, now: Instant) {
        if self.toast.as_ref().is_some_and(|toast| now >= toast.until) {
            self.toast = None;
        }
        let wanted = match (&self.toast, &self.prompt) {
            (Some(toast), _) => Some((toast.text.clone(), toast.tone)),
            (None, Some((_, text))) => Some((text.clone(), Tone::Text)),
            (None, None) => None,
        };
        if wanted != self.shown {
            match &wanted {
                // T2's Daddy's notice (Inter, the launcher's palette); the text panel without its fonts.
                Some((text, tone)) if larp_gpu::overlay::t2::text::ready() => {
                    let tone = match tone {
                        Tone::Now => larp_gpu::overlay::t2::menu::Tone::Ok,
                        Tone::Fixed | Tone::Later => larp_gpu::overlay::t2::menu::Tone::Wait,
                        _ => larp_gpu::overlay::t2::menu::Tone::Plain,
                    };
                    larp_gpu::overlay::t2::notice::show(text, tone);
                }
                Some((text, tone)) => overlay::show_notice(notice(text, *tone)),
                None => overlay::hide_notice(),
            }
            self.shown = wanted;
        }
    }
}

/// The notice's panel: one line.
fn notice(text: &str, tone: Tone) -> Panel {
    let columns = larp_core::i18n::display_width(text).clamp(1, 120) as u16;
    Panel {
        columns,
        rows: vec![Row { band: Band::Plain, spans: vec![Span { column: 0, text: text.to_owned(), tone }] }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_or_observe_turns_the_assist_on() {
        assert_eq!(mode(None), Mode::Off);
        assert_eq!(mode(Some("")), Mode::Off);
        assert_eq!(mode(Some("0 ")), Mode::Off);
        assert_eq!(mode(Some("1 ")), Mode::On);
        assert_eq!(mode(Some("Observe")), Mode::Observe);
        assert_eq!(mode(Some("maybe")), Mode::Off);
    }

    #[test]
    fn the_proposal_comes_after_fifteen_minutes_unless_told_otherwise() {
        assert_eq!(prompt_after(None), Some(Duration::from_secs(15 * 60)));
        assert_eq!(prompt_after(Some(" ")), Some(Duration::from_secs(15 * 60)));
        assert_eq!(prompt_after(Some("0")), None);
        assert_eq!(prompt_after(Some("30")), Some(Duration::from_secs(30 * 60)));
        assert_eq!(prompt_after(Some("soon")), Some(Duration::from_secs(15 * 60)));
    }

    #[test]
    fn the_chord_asks_once_per_hold_of_a_second_and_the_key_on_its_press() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut held = Held { since: None, asked: false, hide_until: None, key: false };
        // Bumpers first: nothing held back, nothing asked.
        assert_eq!(held.step(at(0), false, true, false), (false, None));
        // The chord whole: held back at once, asked after a second, once.
        assert_eq!(held.step(at(100), true, true, false), (true, None));
        assert_eq!(held.step(at(1099), true, true, false), (true, None));
        assert_eq!(held.step(at(1100), true, true, false), (true, Some(true)));
        assert_eq!(held.step(at(2500), true, true, false), (true, None));
        // Down let go, bumpers still held: held back a moment, no new ask.
        assert_eq!(held.step(at(2600), false, true, false), (true, None));
        assert_eq!(held.step(at(2900), false, true, false), (false, None));
        assert_eq!(held.step(at(3000), true, true, false), (true, None));
        assert_eq!(held.step(at(4100), true, true, false), (true, None));
        // All let go: the next hold asks again.
        assert_eq!(held.step(at(4200), false, false, false), (false, None));
        assert_eq!(held.step(at(4300), true, true, false), (true, None));
        assert_eq!(held.step(at(5300), true, true, false), (true, Some(true)));
        // The key asks on its press only.
        assert_eq!(held.step(at(6000), false, false, true), (false, Some(false)));
        assert_eq!(held.step(at(6100), false, false, true), (false, None));
        assert_eq!(held.step(at(6200), false, false, false), (false, None));
    }

    #[test]
    fn the_runners_own_keys_are_not_taken_for_saving() {
        for vk in [0x74, 0x75, 0x76, 0x78, 0x79] {
            assert!(taken_by(vk).is_some(), "{vk:#x}");
        }
        assert_eq!(taken_by(FREE_KEY), None);
        assert!(is_slot("SARC0015") && is_slot("SARC0000") && !is_slot("Player") && !is_slot("SettingsProfileSettings"));
    }
}
