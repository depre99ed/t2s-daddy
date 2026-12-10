//! The settings menu over the game: toggled with F10 or a pad's LB + RB +
//! d-pad up held 0.4 s, driven by a pad's d-pad or left stick, A and B and
//! the shoulders, or by the keyboard's arrows, Enter, Escape, Q/E and the
//! page keys (`crate::modules::gameinput` gives the buttons held at each of
//! its polls). While it is open, and a moment after it closes, the title is
//! given no pad or keyboard input. What it shows and how its rows change is
//! `super::look`'s; it is drawn in T2's Daddy's look by `larp_gpu::overlay`.

use std::time::{Duration, Instant};

use larp_game::settings::{Target, When};

use crate::modules::gameinput::mouse;

use super::{Pick, QUEUED, State, save, share, state, strip};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
/// The row picked back to its default (X on a pad, Space).
pub const RESET: u32 = 0x400;
/// Every option of the tab back to its default, asked first (Y on a pad, F).
pub const RESET_ALL: u32 = 0x800;
/// Held, left and right take a stepped row (the performance panel's offsets) ten steps at a time
/// (Shift, or either trigger of a pad); nothing of its own.
pub const COARSE: u32 = 0x1000;
/// The search over every tab's rows: its field takes the cursor (F3 or the pad's menu button;
/// Ctrl+F, `/` and any letter that is no key of the menu's are read from the keys themselves).
pub const SEARCH: u32 = 0x2000;

/// Whether the last press came from a pad (the menu shows its buttons).
pub fn from_pad(pad: bool) {
    if let Some(s) = state().as_mut() {
        s.menu.look.pad = pad;
    }
}

/// The device of the last press: a pad (a PlayStation one or not) or the keyboard. The menu's foot
/// names that device's buttons, and is shown again when it changes.
pub fn from_device(pad: bool, playstation: bool) {
    if let Some(s) = state().as_mut() {
        let changed = s.menu.look.pad != pad || (pad && s.menu.look.playstation != playstation);
        s.menu.look.pad = pad;
        if pad {
            s.menu.look.playstation = playstation;
        }
        if changed && s.menu.open {
            show(s);
        }
    }
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

/// Waiting for a key to bind to one of the Controls tab's keys (`mouse::CONTROLS`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Rebind {
    /// The key's place in `mouse::CONTROLS`.
    pub(super) control_idx: usize,
    /// Wait for the Enter/A press that started rebinding to be released first.
    wait_release: bool,
}

#[derive(Default)]
pub(super) struct Menu {
    pub(super) open: bool,
    /// While waiting for the user to press a key to rebind.
    pub(super) rebind: Option<Rebind>,
    /// Ignore navigation keys until all keys are released after a rebind (or a colour's code)
    /// finishes.
    rebind_swallow: bool,
    /// A colour of the F9 strip being typed as a hex code (the keyboard's way to give any colour).
    pub(super) typing: Option<strip::Typing>,
    /// The keyboard's keys held at the last poll (a key typed counts once, at its press).
    vks: Vec<u8>,
    /// After the import's file dialog closed: the menu and the title get no
    /// input until every key has been up this long (the dialog's Enter / Esc
    /// may still be down, or its focus not yet back).
    dialog_release: Option<Instant>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until all is let go.
    swallow: bool,
    /// The latest moment `swallow` holds (it was endless: a stick held, a drifting stick or a
    /// resting trigger past a quarter kept the title from ever hearing the pad again).
    swallow_until: Option<Instant>,
    /// A line for the next panel (a confirmation or refused change).
    pub(super) note: Option<String>,
    /// The menu's own file (console, see-through, text size, the strip's
    /// options and the start options), as key and value; `None` until read.
    values: Option<std::collections::BTreeMap<String, String>>,
    /// Where the cursor is in the menu.
    pub(super) look: super::look::Place,
    /// The title's frame rate over the seconds before the menu opened, and whether a change made
    /// while it was open took effect at once: after it closes, the rate is measured again and the
    /// difference shown ([`super::effect`]).
    fps_before: Option<f64>,
    fps_changed: bool,
    /// The frame line's second the panel was last shown for (its frame rate is drawn again each).
    shown_second: u64,
    /// [`COARSE`] held at the last poll: a stepped row's large step.
    pub(super) coarse: bool,
    /// The mouse pointer: what it lights (`super::pointer`).
    pub(super) pointer: super::pointer::Pointer,
}

/// The menu's own file as it stands: read once, then as changed.
fn values(s: &State) -> std::collections::BTreeMap<String, String> {
    s.menu.values.clone().unwrap_or_else(|| super::menu_values(&s.path))
}

/// A value of the menu's own file.
pub(super) fn value(s: &State, key: &str) -> Option<String> {
    match &s.menu.values {
        Some(v) => v.get(key).cloned(),
        None => super::menu_values(&s.path).remove(key),
    }
}

/// A value of the menu's own file set (`None`: taken out) and the file written.
pub(super) fn set_value(s: &mut State, key: &str, to: Option<&str>) {
    let mut v = values(s);
    match to {
        Some(to) => v.insert(key.to_owned(), to.to_owned()),
        None => v.remove(key),
    };
    let text: String = v.iter().map(|(k, x)| format!("{k} = {x}\n")).collect();
    s.menu.values = Some(v);
    if let Err(e) = save(&super::menu_path(&s.path), &text) {
        println!("settings       menu: menu file not written ({e})");
    }
}

/// The console chosen for the next start (true: Series S).
pub(super) fn series_s(s: &State) -> bool {
    match value(s, "console").as_deref() {
        Some("series-s") => true,
        Some("series-x") => false,
        _ => crate::console::current() == crate::console::Console::SeriesS,
    }
}

/// Whether the command line fixed the console.
pub(super) fn console_fixed() -> bool {
    super::CONSOLE_FROM_COMMAND_LINE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The see-through choices of the menu's background, in percent.
pub(super) const SEES: [u8; 9] = [0, 10, 20, 30, 40, 50, 60, 70, 80];
/// Darner's: a fifth of the game shows through.
pub(super) const SEE_DEFAULT: u8 = 20;

/// How much of the game shows through the menu, in percent.
pub(super) fn see(s: &State) -> u8 {
    value(s, "see").and_then(|v| v.parse().ok()).filter(|v| SEES.contains(v)).unwrap_or(SEE_DEFAULT)
}

/// The see-through set to `to` and kept in the menu's file.
pub(super) fn set_see(s: &mut State, to: u8) {
    set_value(s, "see", Some(&to.to_string()));
}

/// The other console for the next start.
pub(super) fn switch_console(s: &mut State) {
    let to = !series_s(s);
    set_value(s, "console", Some(if to { "series-s" } else { "series-x" }));
    println!("settings       menu: console at the next start -> {}", if to { "Series S" } else { "Series X" });
}

/// Where `pick` stands in an option's picks: the default first.
pub(super) fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

pub(super) fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu is shown (the map's mouse stays out of the way while it is).
pub fn is_open() -> bool {
    super::menu_open()
}

/// How long every key must be up after the import's file dialog closed.
const DIALOG_RELEASE: Duration = Duration::from_millis(300);

/// One poll while the menu waits for the keys to come up after the file
/// dialog: the deadline to keep waiting for, or `None` when it is over. A key
/// down (the dialog's Enter, Esc, a click) puts the deadline off again.
fn release_step(until: Instant, now: Instant, anything: bool) -> Option<Instant> {
    if anything {
        Some(now + DIALOG_RELEASE)
    } else if now >= until {
        None
    } else {
        Some(until)
    }
}

/// Legacy signature kept for callers/tests without raw key list.
#[allow(dead_code)]
pub fn input(held: u32, anything: bool) -> bool {
    input_with_keys(held, anything, &[])
}

/// The menu's share of a poll of the input: `held` actions, `anything` pressed,
/// and `raw_vks` (currently held keyboard virtual keys for live key rebinding).
/// Returns true if the title is to get no input from this poll.
pub fn input_with_keys(held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let vks_before = std::mem::replace(&mut s.menu.vks, raw_vks.to_vec());
    // A panel size chosen by F9 (on another thread) or the menu: kept for the next start.
    if let Some(size) = larp_gpu::overlay::perf::take_chosen() {
        super::extra::keep_panel(s, size);
    }
    // The settings import's file dialog ran on a thread of its own: take its
    // result, and give the title and the menu nothing while it is open.
    if let Some(result) = share::take_picked() {
        let note = share::finish_pick(s, result);
        s.menu.note = Some(note);
        s.menu.held = held;
        s.menu.dialog_release = Some(Instant::now() + DIALOG_RELEASE);
        if s.menu.open {
            show(s);
        }
        return true;
    }
    if share::picking() {
        s.menu.held = held;
        return true;
    }
    if let Some(until) = s.menu.dialog_release {
        s.menu.dialog_release = release_step(until, Instant::now(), anything);
        // Whatever was down at the end counts as released: nothing fires from it.
        s.menu.held = if s.menu.dialog_release.is_some() { held } else { 0 };
        return true;
    }
    // While listening for a keybind press, capture the next keyboard key.
    if s.menu.open
        && let Some(mut rb) = s.menu.rebind
    {
        if rb.wait_release {
            let _ = mouse::take_rebind_mouse_vk();
            if (held & CONFIRM) == 0 && raw_vks.is_empty() {
                rb.wait_release = false;
                s.menu.rebind = Some(rb);
            }
            s.menu.held = held;
            return true;
        }
        // B on a pad cancels (the keyboard's Escape is the key pressed, taken below).
        if held & BACK != 0 && s.menu.held & BACK == 0 && raw_vks.is_empty() {
            s.menu.rebind = None;
            mouse::set_capturing_rebind(false);
            s.menu.rebind_swallow = true;
            s.menu.held = held;
            s.menu.note = Some(larp_core::i18n::text("controls.rebind.cancelled").to_owned());
            show(s);
            return true;
        }
        s.menu.held = held;
        // Prefer a side/middle mouse button click or non-modifier keyboard key
        // if multiple keys are held at once, while still allowing standalone
        // Shift / Ctrl / Alt bindings.
        let is_modifier = |vk: u8| matches!(vk, 0x10..=0x12 | 0xA0..=0xA5);
        let key_vk = mouse::take_rebind_mouse_vk()
            .or_else(|| {
                raw_vks
                    .iter()
                    .copied()
                    .find(|&vk| vk != 0x79 && !is_modifier(vk))
            })
            .or_else(|| raw_vks.iter().copied().find(|&vk| vk != 0x79));
        if let Some(vk) = key_vk {
            s.menu.rebind = None;
            mouse::set_capturing_rebind(false);
            s.menu.rebind_swallow = true;
            s.menu.held = held;
            let meta = mouse::CONTROLS[rb.control_idx];
            let label = super::look::control_label(rb.control_idx);
            if vk == 0x1B {
                s.menu.note = Some(larp_core::i18n::text("controls.rebind.cancelled").to_owned());
            } else if vk == 0x2E {
                s.menu.note = Some(match mouse::clear_control(meta.key) {
                    Ok(path) => larp_core::i18n::format("controls.rebind.cleared", &[&label, &file_name(&path)]),
                    Err(e) => larp_core::i18n::format("controls.rebind.not_saved", &[&label, &e]),
                });
            } else {
                s.menu.note = Some(match mouse::rebind_control(meta.key, vk) {
                    Ok((name, path)) => {
                        println!("controls       rebound {} -> {} (written to {})", meta.key, name, path.display());
                        larp_core::i18n::format("controls.rebind.bound", &[&label, &name, &file_name(&path)])
                    }
                    Err(e) => larp_core::i18n::format("controls.rebind.not_saved", &[&label, &e]),
                });
            }
            show(s);
        }
        return true;
    }

    // A colour's code being typed: every key goes to it; Enter takes it, Escape (or B) gives up.
    if s.menu.open
        && let Some(mut typing) = s.menu.typing.take()
    {
        let pad_back = held & BACK != 0 && s.menu.held & BACK == 0 && raw_vks.is_empty();
        s.menu.held = held;
        let fresh: Vec<u8> = raw_vks.iter().copied().filter(|vk| !vks_before.contains(vk)).collect();
        let mut ended = pad_back;
        let mut changed = pad_back;
        if pad_back {
            s.menu.note = Some(larp_core::i18n::text("look.strip.typing_cancelled").to_owned());
        }
        for vk in fresh {
            if ended {
                break;
            }
            match strip::type_key(&mut typing, vk) {
                strip::Typed::Edited => changed = true,
                strip::Typed::Nothing => {}
                strip::Typed::Cancelled => {
                    s.menu.note = Some(larp_core::i18n::text("look.strip.typing_cancelled").to_owned());
                    (ended, changed) = (true, true);
                }
                strip::Typed::Done(rgb) => {
                    if let Some(c) = typing.colour {
                        strip::set_colour(s, c, Some(rgb));
                    }
                    let code = larp_gpu::overlay::panels::colour_text(rgb);
                    s.menu.note = Some(larp_core::i18n::format("look.strip.typed", &[&code]));
                    (ended, changed) = (true, true);
                }
            }
        }
        if ended {
            // (The Enter or Escape that ended it does nothing more once let go.)
            s.menu.rebind_swallow = true;
        } else {
            s.menu.typing = Some(typing);
        }
        if changed {
            show(s);
        }
        return true;
    }

    if s.menu.open && s.menu.rebind_swallow {
        if !anything {
            s.menu.rebind_swallow = false;
            s.menu.held = 0;
        } else {
            s.menu.held = held;
        }
        return true;
    }

    // The keyboard and the search. While it is open every key typed goes to it (letters, digits,
    // the space, Backspace, Delete), and only the arrows, Enter, Escape, Tab and the page keys
    // still act: Q, E, F, Space and Shift are letters again. While it is closed, Ctrl+F, `/` or
    // any letter that is no key of the menu's opens it. The title is given none of it.
    let mut held = held;
    let mut typed_any = false;
    if s.menu.open && !raw_vks.is_empty() {
        let down = |vk: u8| raw_vks.contains(&vk);
        let fresh: Vec<u8> = raw_vks.iter().copied().filter(|vk| !vks_before.contains(vk)).collect();
        let chord = [0x11u8, 0x12, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C].iter().any(|&vk| down(vk));
        let ctrl = [0x11u8, 0xA2, 0xA3].iter().any(|&vk| down(vk));
        let busy = s.menu.look.ask_reset || s.menu.look.choosing.is_some();
        if s.menu.look.search.is_some() {
            const STILL: [(u8, u32); 11] = [
                (0x79, TOGGLE),
                (0x76, FIRST_PERSON),
                (0x26, UP),
                (0x28, DOWN),
                (0x25, LEFT),
                (0x27, RIGHT),
                (0x0D, CONFIRM),
                (0x1B, BACK),
                (0x09, NEXT_PAGE),
                (0x21, PREV_PAGE),
                (0x22, NEXT_PAGE),
            ];
            held = STILL.iter().filter(|(vk, _)| down(*vk)).fold(0, |all, (_, bit)| all | bit);
            if !chord && !busy {
                for typed in fresh.iter().filter_map(|&vk| super::look::typed_key(vk)) {
                    super::look::search_typed(s, typed);
                    typed_any = true;
                }
            }
        } else if !busy {
            // (Ctrl+F is not F, the tab's reset.)
            if ctrl && down(0x46) {
                held &= !RESET_ALL;
            }
            let asks = (ctrl && fresh.contains(&0x46)) || (!chord && fresh.iter().any(|vk| matches!(vk, 0xBF | 0x6F)));
            if asks {
                held |= SEARCH;
            } else if !chord {
                // Q and E are the tabs' keys, F the tab's reset: every other letter starts a search.
                for typed in fresh.iter().filter(|vk| matches!(vk, 0x41..=0x5A) && !matches!(vk, 0x51 | 0x45 | 0x46)).filter_map(|&vk| super::look::typed_key(vk)) {
                    super::look::search_typed(s, typed);
                    typed_any = true;
                }
            }
        }
    }
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if typed_any {
        s.menu.pointer.hover = None;
        show(s);
    }
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        // Its choices are off, on.
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            // The rate before the menu (and the pause) is what a change made in it is weighed against.
            super::effect::cancel();
            s.menu.fps_before = larp_gpu::overlay::perf::recent_fps(3);
            s.menu.fps_changed = false;
            s.menu.open = true;
            super::set_menu_open(true);
            s.menu.swallow = false;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        // What closed the menu (B, Escape, F10, the chord) is not given to the title, but
        // only for a moment: a stick or trigger still held must not cut the pad off.
        let holding = s.menu.swallow_until.is_some_and(|until| Instant::now() < until);
        if s.menu.swallow && anything && holding {
            return true;
        }
        s.menu.swallow = false;
        s.menu.swallow_until = None;
        return false;
    }
    let now = Instant::now();
    // (Shift or a trigger only changes what left and right do.)
    s.menu.coarse = held & COARSE != 0;
    let mut act = pressed & !COARSE;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        // (What the pointer lit may no longer be under it: it lights again at its next move.)
        s.menu.pointer.hover = None;
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    } else if larp_gpu::overlay::perf::seconds_counted() != s.menu.shown_second {
        // T2's head shows the frame rate: drawn again each second (on the panel's own thread).
        s.menu.shown_second = larp_gpu::overlay::perf::seconds_counted();
        show(s);
    }
    true
}

pub(super) fn close(s: &mut State) {
    // (Nothing chosen stays waiting for the next time, and the search is emptied.)
    super::look::leave(s);
    s.menu.open = false;
    s.menu.look.choosing = None;
    super::set_menu_open(false);
    s.menu.rebind = None;
    s.menu.rebind_swallow = false;
    s.menu.typing = None;
    s.menu.dialog_release = None;
    mouse::set_capturing_rebind(false);
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = true;
    s.menu.swallow_until = Some(Instant::now() + SWALLOW_AT_MOST);
    s.menu.coarse = false;
    s.menu.pointer = super::pointer::Pointer::default();
    s.menu.look.scroll = None;
    super::look::hide();
    // (The strip's preview goes with the menu; F9's own strip stays as it was.)
    super::look::sync_preview(s);
    // A change that took effect at once: its frame rate, a few seconds after the game runs again.
    if s.menu.fps_changed
        && let Some(before) = s.menu.fps_before
    {
        super::effect::schedule(before);
    }
    s.menu.fps_changed = false;
}

/// How long, at most, the title gets nothing after the menu closed ([`Menu::swallow`]).
const SWALLOW_AT_MOST: Duration = Duration::from_millis(350);

fn act_on(s: &mut State, act: u32) {
    super::look::act_on(s, act);
}

/// What the mouse means to the menu now.
fn pointer_mode(s: &State) -> super::pointer::Mode {
    use super::pointer::Mode;
    if s.menu.rebind.is_some() || s.menu.typing.is_some() || s.menu.rebind_swallow || s.menu.dialog_release.is_some() || share::picking() {
        Mode::Busy
    } else if s.menu.look.ask_reset {
        Mode::Asking
    } else if s.menu.look.choosing.is_some() {
        Mode::Choosing
    } else {
        Mode::Browsing
    }
}

/// What the pointer is over, from the panel's own measures (`larp_gpu::overlay::t2::menu`).
fn pointed(at: (f32, f32)) -> Option<larp_gpu::overlay::t2::menu::Pointed> {
    larp_gpu::overlay::t2::menu::pointed(at.0, at.1)
}

/// The pointer lights what it is over (the panel is painted again only when that changes).
fn light(s: &mut State, at: (f32, f32)) {
    let lit = super::pointer::hover(pointer_mode(s), pointed(at).and_then(|p| p.hit));
    if lit != s.menu.pointer.hover {
        s.menu.pointer.hover = lit;
        show(s);
    }
}

/// The mouse over the open menu: a move lights what is under it, a click acts on it, the wheel
/// scrolls the list (`super::pointer`). The title is given none of it.
pub(super) fn pointer_event(event: super::pointer::Event) {
    use super::pointer::{Event, Wheel};
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    if !s.menu.open {
        return;
    }
    match event {
        Event::Moved(across, down) => {
            s.menu.pointer.at = Some((across, down));
            light(s, (across, down));
        }
        Event::Pressed(button, across, down) => {
            s.menu.pointer.at = Some((across, down));
            let mode = pointer_mode(s);
            let steps = super::pointer::click(mode, pointed((across, down)).and_then(|p| p.hit), button);
            if steps.is_empty() {
                return;
            }
            // The buttons shown are the keyboard's (the mouse is no pad).
            s.menu.look.pad = false;
            for step in steps {
                super::look::pointer_step(s, step);
            }
            s.menu.pointer.hover = None;
            if s.menu.open {
                show(s);
                light(s, (across, down));
            }
        }
        Event::Wheeled(notches, across, down) => {
            s.menu.pointer.at = Some((across, down));
            let Some(now) = pointed((across, down)).filter(|p| p.hit.is_some()) else { return };
            match super::pointer::wheel(pointer_mode(s), notches, now.scroll, now.max_scroll) {
                Wheel::Nothing => {}
                Wheel::Act(bits) => {
                    s.menu.pointer.hover = None;
                    act_on(s, bits);
                    show(s);
                    light(s, (across, down));
                }
                Wheel::Scroll(to) => {
                    s.menu.look.scroll = Some(to);
                    s.menu.pointer.hover = None;
                    show(s);
                    // The rows moved under the pointer.
                    light(s, (across, down));
                }
            }
        }
    }
}

/// The name of a file a note gives, without its folder.
fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A change of the Controls tab's own (`controls.ini`, through `mouse`), made at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlEdit {
    /// One of the layouts (Modern PC, Classic PC, Custom): every binding replaced but for Custom.
    Profile(mouse::Profile),
    /// The mouse and keyboard taken as a pad or not.
    Enabled(bool),
    /// W/S drive the throttle and brake (read at the title's start).
    KeyboardDriving(bool),
    /// Every key back to the Modern PC layout's.
    ResetDefaults,
    /// The Standard FPS preset (crouch on Shift, sprint on Ctrl).
    StandardFps,
}

/// `edit` made and kept in `controls.ini`; what was done, or why not, as the menu's note.
pub(super) fn apply_control_edit(s: &mut State, edit: ControlEdit) {
    let t = larp_core::i18n::text;
    let on_off = |on: bool| t(if on { "menu.choice.on" } else { "menu.choice.off" });
    let res = match edit {
        ControlEdit::Profile(p) => {
            if p == mouse::profile() {
                return;
            }
            mouse::set_profile(p).map(|path| {
                let what = t(if p == mouse::Profile::Custom { "controls.profile.kept" } else { "controls.profile.replaced" });
                larp_core::i18n::format("controls.profile.set", &[&super::look::profile_name(p), &file_name(&path), &what])
            })
        }
        ControlEdit::Enabled(on) => mouse::set_live_enabled(on)
            .map(|path| larp_core::i18n::format("controls.enabled.set", &[&on_off(on), &file_name(&path)])),
        ControlEdit::KeyboardDriving(on) => mouse::set_keyboard_driving(on)
            .map(|path| larp_core::i18n::format("controls.saved.keyboard_driving", &[&on_off(on), &file_name(&path)])),
        ControlEdit::ResetDefaults => {
            mouse::reset_defaults().map(|path| larp_core::i18n::format("controls.reset.done", &[&file_name(&path)]))
        }
        ControlEdit::StandardFps => {
            mouse::reset_standard_fps().map(|path| larp_core::i18n::format("controls.fps.done", &[&file_name(&path)]))
        }
    };
    match res {
        Ok(msg) => {
            println!("controls       menu: {msg}");
            s.menu.note = Some(msg);
        }
        Err(e) => s.menu.note = Some(larp_core::i18n::format("controls.not_saved", &[&e])),
    }
}

/// Changes keyboard driving. The hook reads this preference at title startup, so the row is
/// marked as restart-required.
pub(super) fn set_keyboard_driving(s: &mut State, on: bool) {
    apply_control_edit(s, ControlEdit::KeyboardDriving(on));
}

/// Waits for the next key (or Mouse3/4/5) to bind to `mouse::CONTROLS[control_idx]`: taken by
/// [`input_with_keys`] once the press that asked is let go; Escape cancels, Delete unbinds.
pub(super) fn start_rebind(s: &mut State, control_idx: usize) {
    mouse::set_capturing_rebind(true);
    s.menu.rebind = Some(Rebind { control_idx, wait_release: true });
    s.menu.note = Some(larp_core::i18n::text("controls.rebind.listening").to_owned());
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    if matches!(s.opts[o].when(s.live), When::Now | When::Reset) {
        s.menu.fps_changed = true;
    }
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now {
                "at once, by the layer"
            } else {
                "at the title's frame reset, which the layer asks for"
            }
            .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now {
                "at once"
            } else {
                "at once, by the title's frame reset"
            }
            .to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
    // The colour grade's options follow one another: a preset fills the sliders, a slider makes it custom.
    if matches!(def.target, larp_game::settings::Target::Grade(_)) && super::grade_sync(&mut s.opts, &mut s.file) {
        if let Err(e) = save(&s.path, &s.file.text()) {
            tracing::warn!("settings: the colour grade's values not written to {} ({e})", s.path.display());
        }
    }
}

pub(super) fn setting_label(def: &larp_game::settings::Setting) -> &str {
    let key = format!("setting.{}.label", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.label)
}

pub(super) fn setting_about(def: &larp_game::settings::Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.about)
}

/// The menu as it stands, shown from the next present. Should T2's look not paint (its fonts
/// are built in: never seen), the menu closes rather than take the input with nothing shown.
fn show(s: &mut State) {
    // The performance strip shows where it goes while a row that places or sizes it is picked.
    super::look::sync_preview(s);
    if !super::look::show(s) {
        tracing::warn!("settings menu: T2's look did not paint, the menu closes");
        close(s);
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn keys_still_down_after_the_dialog_keep_the_menu_waiting() {
        let t0 = Instant::now();
        let until = t0 + DIALOG_RELEASE;
        // Enter still down: the wait starts over from now.
        let later = t0 + DIALOG_RELEASE * 2;
        assert_eq!(release_step(until, later, true), Some(later + DIALOG_RELEASE));
        // Nothing down but the time is not up (focus may not be back yet).
        assert_eq!(release_step(until, t0 + Duration::from_millis(10), false), Some(until));
        // Up for the whole time: over.
        assert_eq!(release_step(until, until, false), None);
    }
}
