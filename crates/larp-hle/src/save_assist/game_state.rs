//! What the title's state allows (a save now, or why not), and the title
//! asked to save. The runner calls none of the title's script natives
//! itself: a provider tells what it knows.
//!
//! - [`Unknown`], the stub: knows nothing and cannot ask. The save assist
//!   then goes by the runner's own signals only, and the chord answers
//!   "unavailable".
//! - [`Bridge`]: a page of memory shared with a companion plugin
//!   (`tools/save-bridge`) that runs on ViceHook (0x000NULL/vicehook, MIT):
//!   ViceHook binds the natives by their ids and runs the plugin as a script
//!   on the title's script thread, each native call guarded. The plugin
//!   writes what the natives say (a few times a second) and, when asked,
//!   checks the state again and calls the title's own autosave request. The
//!   page's layout is [`Block`] (ABI 1), named [`page_name`]; the plugin
//!   finds it by that name, and without the page it does nothing.
//!
//! Native names and meanings are the community's reading of the decompiled
//! game (ScriptHook VI's NativeDB, CC BY 4.0; rage.tools' vi-natives): none
//! is confirmed by the title's makers, and several are low confidence
//! (`docs/sauvegardes.md` lists them and the checks still to make).

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Why a save is not asked for or not made: the contract's `reason` words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    /// No native is known to say "on a mission" yet: never given for now.
    #[allow(dead_code)]
    Mission,
    Wanted,
    Combat,
    Dead,
    Cutscene,
    Loading,
    InProgress,
    Menu,
    Unavailable,
    Unknown,
}

impl Reason {
    /// The word of the events file (`save_request`'s `reason`).
    pub(super) fn word(self) -> &'static str {
        match self {
            Reason::Mission => "mission",
            Reason::Wanted => "wanted",
            Reason::Combat => "combat",
            Reason::Dead => "dead",
            Reason::Cutscene => "cutscene",
            Reason::Loading => "loading",
            Reason::InProgress => "in_progress",
            Reason::Menu => "menu",
            Reason::Unavailable => "unavailable",
            Reason::Unknown => "unknown",
        }
    }

    /// Its text's key in `locales/`.
    pub(super) fn text_key(self) -> &'static str {
        match self {
            Reason::Mission => "save.reason.mission",
            Reason::Wanted => "save.reason.wanted",
            Reason::Combat => "save.reason.combat",
            Reason::Dead => "save.reason.dead",
            Reason::Cutscene => "save.reason.cutscene",
            Reason::Loading => "save.reason.loading",
            Reason::InProgress => "save.reason.in_progress",
            Reason::Menu => "save.reason.menu",
            Reason::Unavailable => "save.reason.unavailable",
            Reason::Unknown => "save.reason.unknown",
        }
    }
}

/// Whether a provider is there to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    /// Nothing tells: the stub, or a page no plugin has written to yet.
    None,
    /// The plugin writes.
    Live,
    /// The plugin wrote, then stopped for [`STALLED_AFTER`]: the title is
    /// not running its scripts (a pause menu, a load, the window away).
    Stalled,
}

/// What a provider tells now.
pub(super) struct View {
    pub(super) link: Link,
    /// Why no save now, as far as it can tell; `None` when nothing it reads
    /// is against one, or when it reads nothing.
    pub(super) against: Option<Reason>,
    /// Whether the player is in the world (`None`: it does not know).
    pub(super) playing: Option<bool>,
}

/// The answer to a request.
pub(super) enum Answer {
    /// The title queued its save.
    Queued,
    Refused(Reason),
}

/// A provider of the title's state; one request at a time.
pub(super) trait GameState: Send {
    /// What it tells now; called on every tick of the save assist.
    fn view(&mut self, now: Instant) -> View;
    /// Asks the title to save; `Err` when it cannot ask, and why.
    fn ask(&mut self, now: Instant) -> Result<(), Reason>;
    /// The answer to the request asked, once there is one.
    fn answer(&mut self) -> Option<Answer>;
    /// For `LARP_SAVE_DEBUG`: a line describing what it reads, when that
    /// changed since the last call.
    fn changes(&mut self) -> Option<String>;
    /// For the log at the start.
    fn describe(&self) -> String;
}

/// The stub: nothing is known, nothing can be asked.
pub(super) struct Unknown;

impl GameState for Unknown {
    fn view(&mut self, _: Instant) -> View {
        View { link: Link::None, against: None, playing: None }
    }

    fn ask(&mut self, _: Instant) -> Result<(), Reason> {
        Err(Reason::Unavailable)
    }

    fn answer(&mut self) -> Option<Answer> {
        None
    }

    fn changes(&mut self) -> Option<String> {
        None
    }

    fn describe(&self) -> String {
        "no provider of the title's state (the runner's own signals only)".to_owned()
    }
}

/// The bits of [`Block::known`] and [`Block::value`]: one per native the
/// plugin calls. A bit is known when the native is bound in the running game
/// (and, for those that take the player's ped, when there is one).
pub(super) mod bit {
    /// `IS_PLAYER_PLAYING(GET_PLAYER_INDEX())`, 0x93551A734004CA67.
    pub const PLAYING: u32 = 1 << 0;
    /// `IS_PLAYER_DEAD(GET_PLAYER_INDEX())`, 0x98670C68D163C034.
    pub const DEAD: u32 = 1 << 1;
    /// `IS_PLAYER_BEING_ARRESTED(PLAYER_PED_ID(), false)`, 0x9C3A7C8B37E7C516.
    pub const ARRESTED: u32 = 1 << 2;
    /// `IS_PED_IN_COMBAT(PLAYER_PED_ID(), no ped)`, 0x9959D871B7A60E03.
    pub const COMBAT: u32 = 1 << 3;
    /// `GET_PLAYER_WANTED_LEVEL(PLAYER_PED_ID()) > 0`, 0xF6740262543ACD06.
    pub const WANTED: u32 = 1 << 4;
    /// `IS_PLAYER_SWITCH_IN_PROGRESS()`, 0xAD6886E212DF34E0.
    pub const SWITCHING: u32 = 1 << 5;
    /// `IS_SCREEN_FADED_IN()`, 0x0430B50DC8065BD9.
    pub const FADED_IN: u32 = 1 << 6;
    /// `IS_PLAYER_CONTROL_ON(GET_PLAYER_INDEX())`, 0xBF3072E0CFFAE89E.
    pub const CONTROL: u32 = 1 << 7;
    /// `_IS_CUTSCENE_PLAYING()`, 0x5729033625EDA6F2 (an estimate's name).
    pub const CUTSCENE: u32 = 1 << 8;
    /// `GET_IS_LOADING_SCREEN_ACTIVE()`, 0x6F9A64F38E2B40A7.
    pub const LOADING_SCREEN: u32 = 1 << 9;
    /// `_IS_SAVE_IN_PROGRESS()`, 0xF5B05E48C919637E.
    pub const SAVING: u32 = 1 << 10;
    /// `_IS_AUTO_SAVE_PENDING()`, 0xCAF5A18E7A234107.
    pub const AUTOSAVE_PENDING: u32 = 1 << 11;
    /// `_SAVEGAME_IS_LOAD_PENDING()`, 0x91C7DC428878E14F (low confidence; the
    /// flag the request itself refuses on).
    pub const LOAD_PENDING: u32 = 1 << 12;
    /// `_SAVEGAME_IS_AUTOSAVE_ENABLED()`, 0x3CFB9100DA269303: logged only.
    pub const AUTOSAVE_ENABLED: u32 = 1 << 13;
    /// 0x0F62045B14D3B3B1: `_IS_AUTOSAVE_QUEUED` to vi-natives,
    /// `IPL_GROUP_SWAP_IS_ACTIVE` to the NativeDB: logged only.
    pub const AUTOSAVE_QUEUED: u32 = 1 << 14;
    /// `_UI_IS_MISSION_HUD_ITEM_VISIBLE()`, 0x2500C6A2BC6DF401: logged only,
    /// a candidate sign of a mission.
    pub const MISSION_HUD: u32 = 1 << 15;
    /// `PLAYER_PED_ID()` is a ped (not all zero), 0x6471F11FF69D8A77.
    pub const PED: u32 = 1 << 16;

    /// Names for the log.
    pub const NAMES: [(u32, &str); 17] = [
        (PLAYING, "playing"),
        (DEAD, "dead"),
        (ARRESTED, "arrested"),
        (COMBAT, "combat"),
        (WANTED, "wanted"),
        (SWITCHING, "switching"),
        (FADED_IN, "faded_in"),
        (CONTROL, "control"),
        (CUTSCENE, "cutscene"),
        (LOADING_SCREEN, "loading_screen"),
        (SAVING, "saving"),
        (AUTOSAVE_PENDING, "autosave_pending"),
        (LOAD_PENDING, "load_pending"),
        (AUTOSAVE_ENABLED, "autosave_enabled"),
        (AUTOSAVE_QUEUED, "0x0F62_autosave_queued"),
        (MISSION_HUD, "mission_hud"),
        (PED, "ped"),
    ];
}

/// Bits that must be off for a save (when known).
pub(super) const MUST_CLEAR: u32 = bit::DEAD
    | bit::ARRESTED
    | bit::COMBAT
    | bit::WANTED
    | bit::SWITCHING
    | bit::CUTSCENE
    | bit::LOADING_SCREEN
    | bit::SAVING
    | bit::AUTOSAVE_PENDING
    | bit::LOAD_PENDING;
/// Bits that must be on for a save (when known).
// Not `CONTROL`: in game, free and able to move, `IS_PLAYER_CONTROL_ON` read 0 every time
// (checked in game on 1.0.2.1), so it would refuse every save; it stays logged only.
pub(super) const MUST_SET: u32 = bit::PLAYING | bit::FADED_IN | bit::PED;

/// The bits of a state that are against a save: a known bit that must be
/// off and is on, or one that must be on and is off. A bit the plugin could
/// not read counts for neither.
pub(super) fn failing(known: u32, value: u32) -> u32 {
    known & ((value & MUST_CLEAR) | (!value & MUST_SET))
}

/// What failing bits mean for the player, the first that applies.
pub(super) fn reason(failed: u32) -> Reason {
    use bit::*;
    if failed & (LOADING_SCREEN | FADED_IN | LOAD_PENDING | PLAYING | PED) != 0 {
        Reason::Loading
    } else if failed & (SAVING | AUTOSAVE_PENDING) != 0 {
        Reason::InProgress
    } else if failed & (DEAD | ARRESTED) != 0 {
        Reason::Dead
    } else if failed & (CUTSCENE | SWITCHING | CONTROL) != 0 {
        Reason::Cutscene
    } else if failed & WANTED != 0 {
        Reason::Wanted
    } else if failed & COMBAT != 0 {
        Reason::Combat
    } else {
        Reason::Unknown
    }
}

/// The page's name, for this process (the plugin runs in it too).
pub(super) fn page_name(pid: u32) -> String {
    format!("Local\\LarpSaveAssist-{pid}")
}

/// "LSB1" in [`Block::magic`], written last when the page is ready.
const MAGIC: u32 = 0x3142_534C;
const ABI: u32 = 1;
/// [`Block::mode`]: the plugin probes but never asks the title to save.
const MODE_OBSERVE: u32 = 1;
/// [`Block::mode`]: the plugin may ask.
const MODE_REQUESTS: u32 = 2;
/// [`Block::result`]: the title queued its save (the native returned true).
const RESULT_QUEUED: u32 = 1;
/// The state was against it when the plugin looked again ([`Block::failed`]).
const RESULT_STATE: u32 = 2;
/// The native returned false.
const RESULT_REFUSED: u32 = 3;
/// The request native is not bound in the running game.
const RESULT_MISSING: u32 = 4;
/// The page says observe only.
const RESULT_OBSERVING: u32 = 5;
/// Without a heartbeat for this long, the plugin counts as stopped.
const STALLED_AFTER: Duration = Duration::from_millis(1500);
/// The page's size.
const PAGE: usize = 4096;

/// The shared page, ABI 1: u32 fields, little-endian, in this order. "Runner"
/// fields are written by the runner, "plugin" fields by the plugin instance
/// that owns the page. The plugin writes its state as a seqlock: `seq` odd
/// while it writes, even when done.
#[repr(C)]
pub(super) struct Block {
    /// 0x00, runner: [`MAGIC`] once the rest is set.
    magic: AtomicU32,
    /// 0x04, runner: [`ABI`].
    abi: AtomicU32,
    /// 0x08, runner: the process id.
    pid: AtomicU32,
    /// 0x0C, plugin: the instance that answers (a plugin loaded twice: one
    /// answers; another takes over when its heartbeat stops for 3 s).
    owner: AtomicU32,
    /// 0x10, plugin: one more at each of its ticks (a game frame).
    heartbeat: AtomicU32,
    /// 0x14, plugin: the state's seqlock.
    seq: AtomicU32,
    /// 0x18, plugin: [`bit`]s it could read.
    known: AtomicU32,
    /// 0x1C, plugin: their values.
    value: AtomicU32,
    /// 0x20, plugin: the wanted level, -1 unknown.
    wanted: AtomicI32,
    /// 0x24, plugin: `GET_FRAME_COUNT()`'s low 32 bits.
    frame: AtomicU32,
    /// 0x28, plugin: ViceHook's `getGameVersion()` (1794606036: 1.0.2.1).
    game_version: AtomicU32,
    /// 0x2C, plugin: ViceHook's `getHookVersion()`.
    hook_version: AtomicU32,
    /// 0x30, runner: the request's number, one more per request (never 0).
    request: AtomicU32,
    /// 0x34, runner: the bits that must be off for that request.
    must_clear: AtomicU32,
    /// 0x38, runner: the bits that must be on.
    must_set: AtomicU32,
    /// 0x3C, plugin: the number of the last request answered (written last).
    answered: AtomicU32,
    /// 0x40, plugin: its result (`RESULT_*`).
    result: AtomicU32,
    /// 0x44, plugin: the bits that failed, for [`RESULT_STATE`].
    failed: AtomicU32,
    /// 0x48, runner: [`MODE_OBSERVE`] or [`MODE_REQUESTS`].
    mode: AtomicU32,
    /// 0x4C, runner: 1 when the plugin logs what it reads (`LARP_SAVE_DEBUG`).
    debug: AtomicU32,
}

const _: () = assert!(size_of::<Block>() == 0x50);
const _: () = assert!(std::mem::offset_of!(Block, request) == 0x30);
const _: () = assert!(std::mem::offset_of!(Block, mode) == 0x48);

/// The bridge to the companion plugin.
pub(super) struct Bridge {
    block: &'static Block,
    /// The heartbeat last seen, and when it last moved (`None`: never).
    beat: u32,
    moved: Option<Instant>,
    /// The request asked and not answered yet.
    asked: Option<u32>,
    /// What [`GameState::changes`] last told: link, known, value, wanted.
    told: Option<(Link, u32, u32, i32)>,
}

impl Bridge {
    /// Makes the page (`requests`: the plugin may ask the title to save;
    /// `debug`: it logs what it reads); `None` when the host refuses.
    pub(super) fn open(requests: bool, debug: bool) -> Option<Bridge> {
        let block = map(&page_name(std::process::id()))?;
        block.pid.store(std::process::id(), Ordering::Relaxed);
        block.mode.store(if requests { MODE_REQUESTS } else { MODE_OBSERVE }, Ordering::Relaxed);
        block.debug.store(u32::from(debug), Ordering::Relaxed);
        block.abi.store(ABI, Ordering::Relaxed);
        block.magic.store(MAGIC, Ordering::Release);
        Some(Bridge { block, beat: 0, moved: None, asked: None, told: None })
    }

    fn link(&mut self, now: Instant) -> Link {
        let beat = self.block.heartbeat.load(Ordering::Acquire);
        if beat != self.beat {
            self.beat = beat;
            self.moved = Some(now);
        }
        match self.moved {
            None => Link::None,
            Some(at) if now.saturating_duration_since(at) > STALLED_AFTER => Link::Stalled,
            Some(_) => Link::Live,
        }
    }

    /// The plugin's last state, read whole: known, value, wanted level.
    fn state(&self) -> Option<(u32, u32, i32)> {
        let b = self.block;
        for _ in 0..8 {
            let before = b.seq.load(Ordering::Acquire);
            if before & 1 == 0 {
                let known = b.known.load(Ordering::Acquire);
                let value = b.value.load(Ordering::Acquire);
                let wanted = b.wanted.load(Ordering::Acquire);
                if b.seq.load(Ordering::Acquire) == before {
                    return Some((known, value, wanted));
                }
            }
            std::hint::spin_loop();
        }
        None
    }
}

impl GameState for Bridge {
    fn view(&mut self, now: Instant) -> View {
        let link = self.link(now);
        let state = if link == Link::Live { self.state() } else { None };
        let against = state.and_then(|(known, value, _)| {
            let failed = failing(known, value);
            (failed != 0).then(|| reason(failed))
        });
        const IN_WORLD: u32 = bit::PLAYING | bit::PED;
        let playing = state
            .filter(|&(known, _, _)| known & IN_WORLD == IN_WORLD)
            .map(|(_, value, _)| value & IN_WORLD == IN_WORLD);
        View { link, against, playing }
    }

    fn ask(&mut self, now: Instant) -> Result<(), Reason> {
        match self.link(now) {
            Link::None => return Err(Reason::Unavailable),
            Link::Stalled => return Err(Reason::Menu),
            Link::Live => {}
        }
        if let Some((known, value, _)) = self.state() {
            let failed = failing(known, value);
            if failed != 0 {
                return Err(reason(failed));
            }
        }
        let b = self.block;
        b.must_clear.store(MUST_CLEAR, Ordering::Relaxed);
        b.must_set.store(MUST_SET, Ordering::Relaxed);
        let mut number = b.request.load(Ordering::Relaxed).wrapping_add(1);
        if number == 0 {
            number = 1;
        }
        b.request.store(number, Ordering::Release);
        self.asked = Some(number);
        Ok(())
    }

    fn answer(&mut self) -> Option<Answer> {
        let number = self.asked?;
        if self.block.answered.load(Ordering::Acquire) != number {
            return None;
        }
        self.asked = None;
        let failed = self.block.failed.load(Ordering::Relaxed);
        Some(match self.block.result.load(Ordering::Relaxed) {
            RESULT_QUEUED => Answer::Queued,
            RESULT_STATE => Answer::Refused(reason(failed)),
            RESULT_MISSING | RESULT_OBSERVING => Answer::Refused(Reason::Unavailable),
            // The title said no (a load pending, a save already queued, or something else).
            RESULT_REFUSED => Answer::Refused(Reason::Unknown),
            // A result of a newer plugin.
            _ => Answer::Refused(Reason::Unknown),
        })
    }

    fn changes(&mut self) -> Option<String> {
        let link = self.link(Instant::now());
        let (known, value, wanted) = self.state().unwrap_or((0, 0, -1));
        let now = (link, known, value, wanted);
        if self.told == Some(now) {
            return None;
        }
        self.told = Some(now);
        let b = self.block;
        Some(format!(
            "bridge {link:?}: {}; wanted level {wanted}; frame {}; game {}, ViceHook {:#08x}, plugin instance {:#x}",
            describe_bits(known, value),
            b.frame.load(Ordering::Relaxed),
            b.game_version.load(Ordering::Relaxed),
            b.hook_version.load(Ordering::Relaxed),
            b.owner.load(Ordering::Relaxed),
        ))
    }

    fn describe(&self) -> String {
        format!(
            "bridge page {} (ABI {ABI}), for the save-bridge plugin on ViceHook",
            page_name(std::process::id())
        )
    }
}

/// "playing=1 dead=0 … (unread: cutscene)" for the log.
pub(super) fn describe_bits(known: u32, value: u32) -> String {
    let mut read = Vec::new();
    let mut unread = Vec::new();
    for (b, name) in bit::NAMES {
        if known & b != 0 {
            read.push(format!("{name}={}", u8::from(value & b != 0)));
        } else {
            unread.push(name);
        }
    }
    if unread.is_empty() {
        read.join(" ")
    } else {
        format!("{} (unread: {})", read.join(" "), unread.join(", "))
    }
}

/// A zeroed page of the paging file named `name`, mapped for the process's
/// life (its handle and view are never closed).
#[cfg(windows)]
fn map(name: &str) -> Option<&'static Block> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE,
    };
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a terminated name; a section of the paging file, one page.
    let section = unsafe {
        CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, PAGE as u32, wide.as_ptr())
    };
    if section.is_null() {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "save assist: the bridge page was not made; the title's state stays unknown"
        );
        return None;
    }
    // SAFETY: the section just made, mapped whole.
    let view = unsafe { MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, PAGE) };
    if view.Value.is_null() {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "save assist: the bridge page was not mapped; the title's state stays unknown"
        );
        return None;
    }
    // SAFETY: a page of ours, zeroed by the host, mapped for the process's
    // life, page aligned; only atomics live there.
    Some(unsafe { &*view.Value.cast::<Block>() })
}

#[cfg(not(windows))]
fn map(_: &str) -> Option<&'static Block> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_bits_count_neither_for_nor_against_a_save() {
        assert_eq!(failing(0, u32::MAX), 0);
        assert_eq!(failing(0, 0), 0);
        let fine = bit::PLAYING | bit::FADED_IN | bit::CONTROL | bit::PED;
        assert_eq!(failing(u32::MAX, fine), 0);
        // Logged-only bits never stop a save.
        let logged = bit::AUTOSAVE_ENABLED | bit::AUTOSAVE_QUEUED | bit::MISSION_HUD;
        assert_eq!(failing(u32::MAX, fine | logged), 0);
        assert_eq!(failing(u32::MAX, fine & !logged), 0);
    }

    #[test]
    fn a_failing_bit_gives_the_players_reason_first_loading_then_saving() {
        let fine = bit::PLAYING | bit::FADED_IN | bit::CONTROL | bit::PED;
        let all = u32::MAX;
        assert_eq!(reason(failing(all, fine | bit::WANTED)), Reason::Wanted);
        assert_eq!(reason(failing(all, fine | bit::COMBAT)), Reason::Combat);
        assert_eq!(reason(failing(all, fine | bit::DEAD)), Reason::Dead);
        assert_eq!(reason(failing(all, fine | bit::ARRESTED)), Reason::Dead);
        assert_eq!(reason(failing(all, fine | bit::CUTSCENE)), Reason::Cutscene);
        // The control bit is logged only: off, it stops nothing.
        assert_eq!(failing(all, fine & !bit::CONTROL), 0);
        assert_eq!(reason(failing(all, fine | bit::SAVING | bit::WANTED)), Reason::InProgress);
        assert_eq!(reason(failing(all, (fine & !bit::FADED_IN) | bit::SAVING)), Reason::Loading);
        assert_eq!(reason(0), Reason::Unknown);
    }

    #[test]
    fn the_page_is_named_for_the_process_and_described_with_unread_bits() {
        assert_eq!(page_name(42), "Local\\LarpSaveAssist-42");
        let text = describe_bits(bit::PLAYING | bit::DEAD, bit::PLAYING);
        assert!(text.starts_with("playing=1 dead=0 (unread: arrested"), "{text}");
    }
}
