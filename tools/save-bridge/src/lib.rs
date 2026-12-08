//! larp's save bridge: the half of larp's save assist (`LARP_SAVE_ASSIST=1`,
//! `docs/sauvegardes.md`) that runs inside the title, as a plugin of ViceHook
//! (github.com/0x000NULL/vicehook, MIT). ViceHook binds the title's script
//! natives by their ids and runs this plugin's script as a fiber on the
//! title's script thread, every native call guarded (a fault returns zeros).
//!
//! larp makes a page named `Local\LarpSaveAssist-<pid>` (layout: [`Block`],
//! ABI 1; `crates/larp-hle/src/save_assist/game_state.rs` is the other side).
//! Without the page (larp without `LARP_SAVE_ASSIST`, another runner) this
//! plugin calls no native and does nothing. With it, a few times a second, it
//! reads what the natives say of the player and the title's saves and writes
//! it there; when larp asks for a save, it reads again, checks the bits larp
//! names, and calls the title's own autosave request (`_REQUEST_AUTO_SAVE`),
//! which queues an autosave into the title's autosave slot (`SARC0015`). It
//! never writes a save, and with the page in observe mode never asks.
//!
//! Loaded twice (larp's mods loader and ViceHook both load the `.asi` files
//! beside ViceHook.dll, larp issue #2740), one copy answers: the first to
//! claim the page; another takes over when its heartbeat stops for 3 s.
//!
//! The ViceHook functions are looked up at load (no import of ViceHook.lib):
//! loaded before ViceHook.dll, this plugin stays idle, and ViceHook's own copy
//! runs. Native ids and their meanings come from the title's NativeDB
//! (ScriptHook VI, CC BY 4.0, via ViceHook's `data/`) and rage.tools'
//! vi-natives; none is confirmed by the game's makers.
//!
//! Build: `cargo build --release --manifest-path tools/save-bridge/Cargo.toml`,
//! then copy `target/release/larp_save_bridge.dll` as `LarpSaveBridge.asi`
//! beside `ViceHook.dll`.
#![allow(non_snake_case)]

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(section: *mut c_void, access: u32, offset_high: u32, offset_low: u32, bytes: usize) -> *mut c_void;
    fn UnmapViewOfFile(view: *const c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn DisableThreadLibraryCalls(module: *mut c_void) -> i32;
}

const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
const PAGE: usize = 4096;

// ---- The page (ABI 1): the same layout as larp's `game_state::Block` ----

const MAGIC: u32 = 0x3142_534C; // "LSB1"
const ABI: u32 = 1;
const MODE_REQUESTS: u32 = 2;
const RESULT_QUEUED: u32 = 1;
const RESULT_STATE: u32 = 2;
const RESULT_REFUSED: u32 = 3;
const RESULT_MISSING: u32 = 4;
const RESULT_OBSERVING: u32 = 5;

/// The layout is the ABI: every field stays, read here or not.
#[repr(C)]
#[allow(dead_code)]
struct Block {
    magic: AtomicU32,
    abi: AtomicU32,
    pid: AtomicU32,
    owner: AtomicU32,
    heartbeat: AtomicU32,
    seq: AtomicU32,
    known: AtomicU32,
    value: AtomicU32,
    wanted: AtomicI32,
    frame: AtomicU32,
    game_version: AtomicU32,
    hook_version: AtomicU32,
    request: AtomicU32,
    must_clear: AtomicU32,
    must_set: AtomicU32,
    answered: AtomicU32,
    result: AtomicU32,
    failed: AtomicU32,
    mode: AtomicU32,
    debug: AtomicU32,
}

const _: () = assert!(size_of::<Block>() == 0x50);
const _: () = assert!(std::mem::offset_of!(Block, request) == 0x30);
const _: () = assert!(std::mem::offset_of!(Block, mode) == 0x48);

// The bits of `known` and `value` (larp's `game_state::bit`).
const PLAYING: u32 = 1 << 0;
const DEAD: u32 = 1 << 1;
const ARRESTED: u32 = 1 << 2;
const COMBAT: u32 = 1 << 3;
const WANTED: u32 = 1 << 4;
const SWITCHING: u32 = 1 << 5;
const FADED_IN: u32 = 1 << 6;
const CONTROL: u32 = 1 << 7;
const CUTSCENE: u32 = 1 << 8;
const LOADING_SCREEN: u32 = 1 << 9;
const SAVING: u32 = 1 << 10;
const AUTOSAVE_PENDING: u32 = 1 << 11;
const LOAD_PENDING: u32 = 1 << 12;
const AUTOSAVE_ENABLED: u32 = 1 << 13;
const AUTOSAVE_QUEUED: u32 = 1 << 14;
const MISSION_HUD: u32 = 1 << 15;
const PED: u32 = 1 << 16;

// ---- The natives, by id (Xbox Series build 1.0.2.1) ----

const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const GET_PLAYER_INDEX: u64 = 0x26A8_372B_B81C_7A4F;
const GET_FRAME_COUNT: u64 = 0x030E_FF3E_8820_56A7;
const IS_PLAYER_PLAYING: u64 = 0x9355_1A73_4004_CA67;
const IS_PLAYER_DEAD: u64 = 0x9867_0C68_D163_C034;
const IS_PLAYER_CONTROL_ON: u64 = 0xBF30_72E0_CFFA_E89E;
const IS_PLAYER_BEING_ARRESTED: u64 = 0x9C3A_7C8B_37E7_C516;
const IS_PED_IN_COMBAT: u64 = 0x9959_D871_B7A6_0E03;
const GET_PLAYER_WANTED_LEVEL: u64 = 0xF674_0262_543A_CD06;
/// `_REQUEST_AUTO_SAVE` (vi-natives; unnamed in the NativeDB): no argument,
/// returns whether an autosave was queued; refuses while a load is pending or
/// a save is queued.
const REQUEST_AUTO_SAVE: u64 = 0x8476_0FFB_BA83_E5AF;

/// Natives of no argument that return a bool, and their bit.
const NO_ARGUMENT: [(u32, u64); 10] = [
    (SWITCHING, 0xAD68_86E2_12DF_34E0),        // IS_PLAYER_SWITCH_IN_PROGRESS
    (FADED_IN, 0x0430_B50D_C806_5BD9),         // IS_SCREEN_FADED_IN
    (CUTSCENE, 0x5729_0336_25ED_A6F2),         // _IS_CUTSCENE_PLAYING (an estimate's name)
    (LOADING_SCREEN, 0x6F9A_64F3_8E2B_40A7),   // GET_IS_LOADING_SCREEN_ACTIVE
    (SAVING, 0xF5B0_5E48_C919_637E),           // _IS_SAVE_IN_PROGRESS
    (AUTOSAVE_PENDING, 0xCAF5_A18E_7A23_4107), // _IS_AUTO_SAVE_PENDING
    (LOAD_PENDING, 0x91C7_DC42_8878_E14F),     // _SAVEGAME_IS_LOAD_PENDING (low confidence)
    (AUTOSAVE_ENABLED, 0x3CFB_9100_DA26_9303), // _SAVEGAME_IS_AUTOSAVE_ENABLED
    (AUTOSAVE_QUEUED, 0x0F62_045B_14D3_B3B1),  // _IS_AUTOSAVE_QUEUED or IPL_GROUP_SWAP_IS_ACTIVE: two readings
    (MISSION_HUD, 0x2500_C6A2_BC6D_F401),      // _UI_IS_MISSION_HUD_ITEM_VISIBLE
];

/// Every native called, for `nativeExists` once linked.
const USED: [u64; 20] = [
    PLAYER_PED_ID,
    GET_PLAYER_INDEX,
    GET_FRAME_COUNT,
    IS_PLAYER_PLAYING,
    IS_PLAYER_DEAD,
    IS_PLAYER_CONTROL_ON,
    IS_PLAYER_BEING_ARRESTED,
    IS_PED_IN_COMBAT,
    GET_PLAYER_WANTED_LEVEL,
    REQUEST_AUTO_SAVE,
    NO_ARGUMENT[0].1,
    NO_ARGUMENT[1].1,
    NO_ARGUMENT[2].1,
    NO_ARGUMENT[3].1,
    NO_ARGUMENT[4].1,
    NO_ARGUMENT[5].1,
    NO_ARGUMENT[6].1,
    NO_ARGUMENT[7].1,
    NO_ARGUMENT[8].1,
    NO_ARGUMENT[9].1,
];

/// The state is read this often.
const PROBE_EVERY: Duration = Duration::from_millis(250);
/// The page is looked for this often until found.
const OPEN_EVERY: Duration = Duration::from_secs(2);
/// Another copy's heartbeat stopped this long: this one answers.
const TAKE_OVER: Duration = Duration::from_secs(3);

// ---- ViceHook's exports (its sdk/inc/main.h) ----

type ScriptMain = extern "C" fn();

#[derive(Clone, Copy)]
struct Api {
    script_register: unsafe extern "C" fn(*mut c_void, ScriptMain),
    script_unregister: unsafe extern "C" fn(*mut c_void),
    script_wait: unsafe extern "C" fn(u32),
    native_init: unsafe extern "C" fn(u64),
    native_push64: unsafe extern "C" fn(u64),
    native_call: unsafe extern "C" fn() -> *mut u64,
    native_exists: unsafe extern "C" fn(u64) -> i32,
    log_line: unsafe extern "C" fn(*const c_char),
    game_version: unsafe extern "C" fn() -> u32,
    hook_version: unsafe extern "C" fn() -> u32,
}

/// The export `name` of `module` as the function pointer type `T`; `None`
/// when it is not there.
///
/// # Safety
/// `module` is loaded, and `T` is the export's function pointer type.
unsafe fn export<T: Copy>(module: *mut c_void, name: &CStr) -> Option<T> {
    if size_of::<T>() != size_of::<*mut c_void>() {
        return None;
    }
    // SAFETY: the caller's module; a terminated name.
    let address = unsafe { GetProcAddress(module, name.as_ptr()) };
    if address.is_null() {
        return None;
    }
    // SAFETY: the caller's: `T` is that function's pointer type, pointer-sized (checked).
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&address) })
}

impl Api {
    /// ViceHook's functions, when ViceHook.dll is loaded.
    fn find() -> Option<Api> {
        let name: Vec<u16> = "ViceHook.dll".encode_utf16().chain([0]).collect();
        // SAFETY: a terminated name.
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: ViceHook is loaded; each type is its export's (`extern "C"`,
        // sdk/inc/main.h).
        unsafe {
            Some(Api {
                script_register: export(module, c"scriptRegister")?,
                script_unregister: export(module, c"scriptUnregister")?,
                script_wait: export(module, c"scriptWait")?,
                native_init: export(module, c"nativeInit")?,
                native_push64: export(module, c"nativePush64")?,
                native_call: export(module, c"nativeCall")?,
                native_exists: export(module, c"nativeExists")?,
                log_line: export(module, c"logLine")?,
                game_version: export(module, c"getGameVersion")?,
                hook_version: export(module, c"getHookVersion")?,
            })
        }
    }

    fn log(&self, text: &str) {
        let mut line: Vec<u8> = b"LarpSaveBridge: ".to_vec();
        line.extend(text.bytes().filter(|&b| b != 0));
        line.push(0);
        // SAFETY: ViceHook's logger, a terminated UTF-8 line.
        unsafe { (self.log_line)(line.as_ptr().cast::<c_char>()) };
    }

    /// Calls the native `id` with `cells`; its result cells (none: null).
    fn call(&self, id: u64, cells: &[u64]) -> *mut u64 {
        // SAFETY: ViceHook's native caller, on the script fiber it runs this on.
        unsafe {
            (self.native_init)(id);
            for &cell in cells {
                (self.native_push64)(cell);
            }
            (self.native_call)()
        }
    }

    fn call_bool(&self, id: u64, cells: &[u64]) -> bool {
        let result = self.call(id, cells);
        // SAFETY: ViceHook's result cells (at least one), or null.
        !result.is_null() && unsafe { result.read() } & 0xFF != 0
    }

    fn call_int(&self, id: u64, cells: &[u64]) -> i32 {
        let result = self.call(id, cells);
        // SAFETY: as above; an int is the low half of its cell.
        if result.is_null() { 0 } else { (unsafe { result.read() }) as u32 as i32 }
    }

    /// A native that returns an entity (two cells).
    fn call_entity(&self, id: u64) -> [u64; 2] {
        let result = self.call(id, &[]);
        // SAFETY: ViceHook's result cells (up to 16), or null.
        if result.is_null() { [0, 0] } else { unsafe { [result.read(), result.add(1).read()] } }
    }
}

static API: OnceLock<Api> = OnceLock::new();
/// This copy's module, for its claim on the page.
static MODULE: AtomicUsize = AtomicUsize::new(0);
static REGISTERED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
    const PROCESS_DETACH: u32 = 0;
    const PROCESS_ATTACH: u32 = 1;
    match reason {
        PROCESS_ATTACH => {
            // SAFETY: this module.
            unsafe { DisableThreadLibraryCalls(module) };
            if let Some(api) = Api::find() {
                MODULE.store(module as usize, Ordering::Relaxed);
                let _ = API.set(api);
                // SAFETY: ViceHook's export, given this module and its script.
                unsafe { (api.script_register)(module, script_main) };
                REGISTERED.store(true, Ordering::Relaxed);
            }
        }
        // Unloaded by ViceHook's hot reload (not at the process's end).
        PROCESS_DETACH if reserved.is_null() && REGISTERED.load(Ordering::Relaxed) => {
            if let Some(api) = API.get() {
                // SAFETY: as above.
                unsafe { (api.script_unregister)(module) };
            }
        }
        _ => {}
    }
    1
}

/// The script ViceHook runs, on the title's script thread.
extern "C" fn script_main() {
    let Some(&api) = API.get() else { return };
    if std::panic::catch_unwind(move || run(api)).is_err() {
        api.log("stopped after an error of its own; the title goes on");
    }
}

/// What the natives said, as the page's bits.
#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    known: u32,
    value: u32,
    wanted: i32,
}

impl State {
    fn set(&mut self, bit: u32, on: bool) {
        self.known |= bit;
        if on {
            self.value |= bit;
        }
    }
}

fn run(api: Api) {
    // Module bases are 64 KiB apart: two copies get two tags.
    let tag = ((MODULE.load(Ordering::Relaxed) >> 16) as u32) | 1;
    let mut page: Option<&'static Block> = None;
    let mut bound = [false; USED.len()];
    let mut next_open = Instant::now();
    let mut next_probe = Instant::now();
    let mut seen = (0u32, Instant::now());
    let mut logged: Option<State> = None;
    loop {
        let now = Instant::now();
        if page.is_none() && now >= next_open {
            next_open = now + OPEN_EVERY;
            page = open_page();
            if let Some(b) = page {
                for (i, &id) in USED.iter().enumerate() {
                    // SAFETY: ViceHook's export.
                    bound[i] = unsafe { (api.native_exists)(id) } != 0;
                }
                // SAFETY: ViceHook's exports.
                let (game, hook) = unsafe { ((api.game_version)(), (api.hook_version)()) };
                b.game_version.store(game, Ordering::Relaxed);
                b.hook_version.store(hook, Ordering::Relaxed);
                let missing: Vec<String> =
                    USED.iter().zip(bound).filter(|&(_, b)| !b).map(|(id, _)| format!("{id:#018X}")).collect();
                api.log(&format!(
                    "linked to larp's save assist (game {game}, ViceHook {hook:#08x}, tag {tag:#x}); natives not bound: {}",
                    if missing.is_empty() { "none".to_owned() } else { missing.join(", ") }
                ));
            }
        }
        if let Some(b) = page
            && owns(b, tag, now, &mut seen)
        {
            b.heartbeat.fetch_add(1, Ordering::Release);
            let request = b.request.load(Ordering::Acquire);
            if request != b.answered.load(Ordering::Acquire) {
                let state = probe(&api, &bound, b);
                answer(&api, &bound, b, request, state);
                next_probe = now + PROBE_EVERY;
            } else if now >= next_probe {
                let state = probe(&api, &bound, b);
                if b.debug.load(Ordering::Relaxed) == 1 && logged != Some(state) {
                    api.log(&format!(
                        "state: known {:#07x}, on {:#07x}, wanted level {}",
                        state.known, state.value, state.wanted
                    ));
                    logged = Some(state);
                }
                next_probe = now + PROBE_EVERY;
            }
        }
        // SAFETY: ViceHook's export, from its script fiber: the next frame.
        unsafe { (api.script_wait)(0) };
    }
}

/// larp's page for this process, when larp made it and it is ABI 1.
fn open_page() -> Option<&'static Block> {
    let name: Vec<u16> =
        format!("Local\\LarpSaveAssist-{}", std::process::id()).encode_utf16().chain([0]).collect();
    // SAFETY: a terminated name.
    let section = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, name.as_ptr()) };
    if section.is_null() {
        return None;
    }
    // SAFETY: the section, mapped whole; the view keeps it alive once its handle is closed.
    let view = unsafe { MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, PAGE) };
    // SAFETY: our handle.
    unsafe { CloseHandle(section) };
    if view.is_null() {
        return None;
    }
    // SAFETY: larp's page, a page long and aligned; only atomics live there.
    let block = unsafe { &*view.cast::<Block>() };
    if block.magic.load(Ordering::Acquire) == MAGIC && block.abi.load(Ordering::Relaxed) == ABI {
        return Some(block);
    }
    // SAFETY: the view just mapped, never used again.
    unsafe { UnmapViewOfFile(view) };
    None
}

/// Whether this copy answers on the page: it claimed it, or the copy that
/// had stopped beating for [`TAKE_OVER`].
fn owns(b: &Block, tag: u32, now: Instant, seen: &mut (u32, Instant)) -> bool {
    let owner = b.owner.load(Ordering::Acquire);
    if owner == tag {
        return true;
    }
    if owner == 0 {
        return b.owner.compare_exchange(0, tag, Ordering::AcqRel, Ordering::Acquire).is_ok();
    }
    let beat = b.heartbeat.load(Ordering::Acquire);
    if beat != seen.0 {
        *seen = (beat, now);
        return false;
    }
    now.duration_since(seen.1) >= TAKE_OVER
        && b.owner.compare_exchange(owner, tag, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

fn has(bound: &[bool; USED.len()], id: u64) -> bool {
    USED.iter().position(|&used| used == id).is_some_and(|i| bound[i])
}

/// Reads the state and writes it on the page (a seqlock: odd while written).
fn probe(api: &Api, bound: &[bool; USED.len()], b: &Block) -> State {
    let mut s = State { wanted: -1, ..State::default() };
    let ped = if has(bound, PLAYER_PED_ID) { api.call_entity(PLAYER_PED_ID) } else { [0, 0] };
    let is_ped = ped != [0, 0];
    if has(bound, PLAYER_PED_ID) {
        s.set(PED, is_ped);
    }
    let player = if has(bound, GET_PLAYER_INDEX) { api.call_int(GET_PLAYER_INDEX, &[]) } else { -1 };
    if player >= 0 {
        let cell = u64::from(player as u32);
        for (bit, id) in [(PLAYING, IS_PLAYER_PLAYING), (DEAD, IS_PLAYER_DEAD), (CONTROL, IS_PLAYER_CONTROL_ON)] {
            if has(bound, id) {
                s.set(bit, api.call_bool(id, &[cell]));
            }
        }
    }
    if is_ped {
        if has(bound, IS_PLAYER_BEING_ARRESTED) {
            s.set(ARRESTED, api.call_bool(IS_PLAYER_BEING_ARRESTED, &[ped[0], ped[1], 0]));
        }
        if has(bound, IS_PED_IN_COMBAT) {
            // No target: any (the previous game's reading).
            s.set(COMBAT, api.call_bool(IS_PED_IN_COMBAT, &[ped[0], ped[1], 0, 0]));
        }
        if has(bound, GET_PLAYER_WANTED_LEVEL) {
            s.wanted = api.call_int(GET_PLAYER_WANTED_LEVEL, &ped);
            s.set(WANTED, s.wanted > 0);
        }
    }
    for (bit, id) in NO_ARGUMENT {
        if has(bound, id) {
            s.set(bit, api.call_bool(id, &[]));
        }
    }
    let frame = if has(bound, GET_FRAME_COUNT) { api.call_int(GET_FRAME_COUNT, &[]) as u32 } else { 0 };
    b.seq.fetch_add(1, Ordering::AcqRel);
    b.known.store(s.known, Ordering::Release);
    b.value.store(s.value, Ordering::Release);
    b.wanted.store(s.wanted, Ordering::Release);
    b.frame.store(frame, Ordering::Release);
    b.seq.fetch_add(1, Ordering::Release);
    s
}

/// Answers request `request`: the bits larp names checked on `s`, read just
/// now, then the title asked to autosave.
fn answer(api: &Api, bound: &[bool; USED.len()], b: &Block, request: u32, s: State) {
    let must_clear = b.must_clear.load(Ordering::Acquire);
    let must_set = b.must_set.load(Ordering::Acquire);
    let failed = s.known & ((s.value & must_clear) | (!s.value & must_set));
    let result = if b.mode.load(Ordering::Acquire) != MODE_REQUESTS {
        RESULT_OBSERVING
    } else if failed != 0 {
        RESULT_STATE
    } else if !has(bound, REQUEST_AUTO_SAVE) {
        RESULT_MISSING
    } else if api.call_bool(REQUEST_AUTO_SAVE, &[]) {
        RESULT_QUEUED
    } else {
        RESULT_REFUSED
    };
    b.failed.store(failed, Ordering::Relaxed);
    b.result.store(result, Ordering::Relaxed);
    b.answered.store(request, Ordering::Release);
    api.log(&format!(
        "request {request}: result {result} (1 queued, 2 state against it, 3 the title said no, 4 no such native, \
         5 observe only); failed bits {failed:#x}; state known {:#07x}, on {:#07x}, wanted level {}",
        s.known, s.value, s.wanted
    ));
}
