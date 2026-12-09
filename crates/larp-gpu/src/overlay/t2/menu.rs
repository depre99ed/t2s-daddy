//! The settings menu (F10) in T2's Daddy's look: a panel against the right edge of the output, the
//! game visible beside it, sliding in and out (`super::super::show_side`). From the top: the
//! runner's name, version and the frame rate; then every tab listed down a column at the left,
//! beside it the rows of the tab shown and what the row under the cursor does (or the values to
//! choose from); the buttons, named for the device last used, at the foot. What the rows are and
//! do is `larp_hle::settings`'; this file only draws a [`MenuView`].
//!
//! The panel is painted by a thread of its own whenever the view changes, never on the present.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Once};

use super::canvas::{Canvas, fit, wrap};
use super::text::{self, Style, Weight};
use super::tokens::*;

/// What a row's value says, and how much it stands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Ok,
    Wait,
    Err,
}

/// The device the buttons are named for: the last one used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Keyboard,
    Xbox,
    PlayStation,
}

/// A button of the menu's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Confirm,
    Back,
    Reset,
    ResetAll,
    Tabs,
    Move,
    /// Held with left or right, a stepped row's large step (Shift, or a trigger on a pad).
    Step,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// Off or on.
    Switch(bool),
    /// One value of a list; `many` when left and right go through it.
    Choice { many: bool },
    /// Something done when confirmed (apply a profile, save, export).
    Action,
    /// A figure, read only.
    Info,
    /// A colour: its name and a square of it (none: an empty square); left and right go through
    /// its choices.
    Swatch { colour: Option<[u8; 3]> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub control: Control,
    /// Without effect as things stand, or fixed elsewhere.
    pub dim: bool,
    /// A dot after the label: a change waiting (amber) or in place (green).
    pub dot: Option<Tone>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Section(String),
    Row(Row),
}

/// What the row under the cursor does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Help {
    pub title: String,
    pub text: String,
    /// "Takes effect now", "Next launch", "Fixed by …".
    pub badges: Vec<(String, Tone)>,
    /// Lines in the faint colour under them.
    pub notes: Vec<String>,
}

/// The values of a row being chosen from.
#[derive(Clone, Debug, PartialEq)]
pub struct Choosing {
    pub title: String,
    pub caption: String,
    /// Each value, and whether it is the one in place.
    pub options: Vec<(String, bool)>,
    pub cursor: usize,
}

/// A question over the panel (reset the tab?).
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub title: String,
    pub text: String,
    pub yes: String,
    pub no: String,
}

/// The keyboard's keys by name in the language shown.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyNames {
    pub enter: String,
    pub escape: String,
    pub space: String,
    pub shift: String,
}

impl Default for KeyNames {
    fn default() -> Self {
        KeyNames { enter: "Enter".into(), escape: "Esc".into(), space: "Space".into(), shift: "Shift".into() }
    }
}

/// Everything the panel shows, taken from the menu's state under its lock.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    pub name: String,
    pub version: String,
    /// The title's frames a second over the last second.
    pub fps: Option<f32>,
    /// "Game paused", when it is.
    pub paused: Option<String>,
    pub tabs: Vec<String>,
    pub tab: usize,
    pub lines: Vec<Line>,
    /// The index in `lines` of the row under the cursor.
    pub picked: usize,
    pub help: Help,
    pub choosing: Option<Choosing>,
    pub hints: Vec<(Key, String)>,
    pub device: Device,
    pub keys: KeyNames,
    /// The last thing done, said under the help.
    pub note: Option<(String, Tone)>,
    pub confirm: Option<Confirm>,
    /// How much of the game shows through, in percent.
    pub see: u8,
    /// The text's own scale (the menu's text size).
    pub text_scale: f32,
    /// What the mouse pointer is over (it shows lit like the row under the cursor, without the
    /// accent's bar).
    pub hover: Option<Hit>,
    /// The list's scroll set by the mouse wheel, in pixels of a 1080-line output at the text's
    /// size 1; `None`: it follows the row under the cursor.
    pub scroll: Option<f32>,
}

/// What a point of the panel is over: the places the pointer can act on. The numbers are those of
/// the view: the tab's place, the row's among the rows (the sections' titles do not count), the
/// value's among the values being chosen from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Over the panel, on nothing that acts.
    Panel,
    Tab(usize),
    Row(usize),
    Option(usize),
    /// The "yes" and the "no" of the question over the panel.
    Yes,
    No,
}

/// Where a point is, and how far the list scrolls (pixels of a 1080-line output at the text's
/// size 1, like [`MenuView::scroll`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointed {
    /// `None`: not over the panel.
    pub hit: Option<Hit>,
    /// The list's scroll now, and the furthest it goes.
    pub scroll: f32,
    pub max_scroll: f32,
}

/// A rectangle in the panel's own pixels (as [`paint`] draws them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

fn tone_colour(tone: Tone) -> Rgb {
    match tone {
        Tone::Plain => T1,
        Tone::Ok => OK,
        Tone::Wait => WAIT,
        Tone::Err => ERR,
    }
}

/// The tabs' column at the panel's left, and the rows' and help's beside it, in pixels of a
/// 1080-line output: every tab in sight at once, however many there are.
const TABS_W: f32 = 200.0;
const CONTENT_W: f32 = 560.0;

/// The panel's width for an output `w` x `h` at the text scale `scale`: the tabs' column and the
/// content's, at most 62 % of the output's width (the game stays in sight on the left).
pub(crate) fn panel_width(w: u32, h: u32, scale: f32) -> u32 {
    let u = h as f32 / 1080.0 * scale;
    (((TABS_W + CONTENT_W) * u).round() as u32).min(w * 62 / 100).max(64)
}

/// A button's mark at `x` (its left), its middle at `mid`; its width.
fn draw_key(c: &mut Canvas, x: f32, mid: f32, key: Key, device: Device, names: &KeyNames, u: f32) -> f32 {
    let face = 20.0 * u;
    let stroke = (1.5 * u).max(1.0);
    let round_key = |c: &mut Canvas, x: f32, label: &str| -> f32 {
        let style = KEY.at(u);
        let w = (text::width(label, style) + 12.0 * u).max(face);
        c.rounded(x, mid - face / 2.0, x + w, mid + face / 2.0, 5.0 * u, S3, 1.0);
        let tw = text::width(label, style);
        c.text(x + (w - tw) / 2.0, mid + text::cap_height(style.size) / 2.0, label, style, T1, 1.0);
        w
    };
    let circle_letter = |c: &mut Canvas, x: f32, letter: &str| -> f32 {
        c.disc(x + face / 2.0, mid, face / 2.0, S3, 1.0);
        let style = KEY.at(u);
        let tw = text::width(letter, style);
        c.text(x + (face - tw) / 2.0, mid + text::cap_height(style.size) / 2.0, letter, style, T1, 1.0);
        face
    };
    let ps = |c: &mut Canvas, x: f32, shape: u8| -> f32 {
        let (cx, r) = (x + face / 2.0, face / 2.0);
        c.disc(cx, mid, r, S3, 1.0);
        let s = 4.5 * u;
        match shape {
            0 => {
                c.line((cx - s, mid - s), (cx + s, mid + s), stroke, T1, 1.0);
                c.line((cx - s, mid + s), (cx + s, mid - s), stroke, T1, 1.0);
            }
            1 => c.ring(cx, mid, s, stroke, T1, 1.0),
            2 => c.rounded_line(cx - s, mid - s, cx + s, mid + s, 1.0 * u, stroke, T1, 1.0),
            _ => {
                let (top, left, right) = ((cx, mid - s * 1.05), (cx - s * 1.1, mid + s * 0.8), (cx + s * 1.1, mid + s * 0.8));
                c.line(top, left, stroke, T1, 1.0);
                c.line(left, right, stroke, T1, 1.0);
                c.line(right, top, stroke, T1, 1.0);
            }
        }
        face
    };
    let gap = 4.0 * u;
    match (key, device) {
        (Key::Confirm, Device::Xbox) => circle_letter(c, x, "A"),
        (Key::Back, Device::Xbox) => circle_letter(c, x, "B"),
        (Key::Reset, Device::Xbox) => circle_letter(c, x, "X"),
        (Key::ResetAll, Device::Xbox) => circle_letter(c, x, "Y"),
        (Key::Confirm, Device::PlayStation) => ps(c, x, 0),
        (Key::Back, Device::PlayStation) => ps(c, x, 1),
        (Key::Reset, Device::PlayStation) => ps(c, x, 2),
        (Key::ResetAll, Device::PlayStation) => ps(c, x, 3),
        (Key::Confirm, Device::Keyboard) => round_key(c, x, &names.enter),
        (Key::Back, Device::Keyboard) => round_key(c, x, &names.escape),
        (Key::Reset, Device::Keyboard) => round_key(c, x, &names.space),
        (Key::ResetAll, Device::Keyboard) => round_key(c, x, "F"),
        (Key::Tabs, d) => {
            let (l, r) = match d {
                Device::Xbox => ("LB", "RB"),
                Device::PlayStation => ("L1", "R1"),
                Device::Keyboard => ("Q", "E"),
            };
            let a = round_key(c, x, l);
            a + gap + round_key(c, x + a + gap, r)
        }
        (Key::Step, Device::Keyboard) => round_key(c, x, &names.shift),
        (Key::Step, d) => {
            let (l, r) = if d == Device::PlayStation { ("L2", "R2") } else { ("LT", "RT") };
            let a = round_key(c, x, l);
            a + gap + round_key(c, x + a + gap, r)
        }
        (Key::Move, _) => round_key(c, x, "↑↓"),
    }
}

/// The width [`draw_key`] takes.
fn key_width(key: Key, device: Device, names: &KeyNames, u: f32) -> f32 {
    let mut scratch = Canvas::new(1, 1);
    draw_key(&mut scratch, -10_000.0, -10_000.0, key, device, names, u)
}

/// The panel's measures for an output `w` x `h`: where everything is, drawn by [`paint`] and read
/// by the pointer ([`locate`]) from the same numbers, so that what is under it is what is shown.
struct Frame {
    u: f32,
    pw: u32,
    fw: f32,
    fh: f32,
    hair: f32,
    pad: f32,
    right: f32,
    head_h: f32,
    body_top: f32,
    foot_top: f32,
    tabs_w: f32,
    x0: f32,
    tab_pad: f32,
    /// The tabs' column: a tab's height, the column's top and bottom, how far it scrolls, the
    /// height of every tab together, and the tab shown.
    tab_each: f32,
    tab_top: f32,
    tab_bottom: f32,
    tab_scroll: f32,
    tab_total: f32,
    tab: usize,
    cpad: f32,
    text_room: f32,
    help_top: f32,
    help_bottom: f32,
    /// The list's place and its lines' (before it scrolls), how far it ends and scrolls.
    list_top: f32,
    list_bottom: f32,
    ys: Vec<(f32, f32)>,
    content_end: f32,
    scroll: f32,
    max_scroll: f32,
}

/// What the row picked or the values chosen from would be at the help's foot.
const OPTION_EACH: f32 = 32.0;

impl Frame {
    /// `None` for an output too small to paint.
    fn new(v: &MenuView, w: u32, h: u32) -> Option<Frame> {
        if w < 320 || h < 240 {
            return None;
        }
        let scale = v.text_scale.clamp(0.8, 1.6);
        let u = h as f32 / 1080.0 * scale;
        let pw = panel_width(w, h, scale);
        let (fw, fh) = (pw as f32, h as f32);
        let hair = u.round().max(1.0);
        let pad = SP5 * u;
        let right = fw - pad;
        let head_h = 64.0 * u;
        let body_top = head_h + hair;
        let foot_h = 52.0 * u;
        let foot_top = fh - foot_h;
        // The tabs' column: the keys that turn them at its top, then every tab, one under the
        // other; more tabs than room: it scrolls to keep the one shown in sight.
        let tabs_w = (TABS_W * u).min(fw * 0.32).round();
        let x0 = tabs_w + hair;
        let tab_pad = (SP4 + SP1) * u;
        let tab_each = 36.0 * u;
        let (tab_top, tab_bottom) = (body_top + 52.0 * u, foot_top - SP2 * u);
        let room = (tab_bottom - tab_top).max(tab_each);
        let tab_total = v.tabs.len() as f32 * tab_each;
        let tab = v.tab.min(v.tabs.len().saturating_sub(1));
        let mut tab_scroll = 0.0f32;
        if tab_total > room {
            // The tab shown in the middle of the column where it can be.
            tab_scroll = (tab as f32 * tab_each + tab_each / 2.0 - room / 2.0).clamp(0.0, tab_total - room);
        }
        // The content beside the column: the rows, then the help (or the values to choose from)
        // over the foot.
        let cpad = x0 + pad;
        let text_room = right - cpad;
        let row_h = 40.0 * u;
        let help_h = match &v.choosing {
            Some(ch) => (76.0 * u + ch.options.len() as f32 * OPTION_EACH * u).clamp(216.0 * u, fh * 0.55),
            None => 216.0 * u,
        };
        let help_top = foot_top - help_h;
        // The list: section titles and rows.
        let (list_top, list_bottom) = (body_top + SP2 * u, help_top - SP2 * u);
        let mut ys: Vec<(f32, f32)> = Vec::with_capacity(v.lines.len());
        let mut y = list_top;
        for (i, l) in v.lines.iter().enumerate() {
            let hgt = match l {
                Line::Section(_) => {
                    if i > 0 {
                        y += SP3 * u;
                    }
                    32.0 * u
                }
                Line::Row(_) => row_h,
            };
            ys.push((y, y + hgt));
            y += hgt;
        }
        let content_end = y;
        // It scrolls to keep the row under the cursor (and its section's title) in sight, unless
        // the wheel set it.
        let mut scroll = 0.0f32;
        if let Some(&(_, end)) = ys.get(v.picked) {
            let first = if v.picked > 0 && matches!(v.lines[v.picked - 1], Line::Section(_)) { v.picked - 1 } else { v.picked };
            if end > list_bottom {
                scroll = end - list_bottom;
            }
            if ys[first].0 - scroll < list_top {
                scroll = ys[first].0 - list_top;
            }
        }
        let max_scroll = (content_end - list_bottom).max(0.0);
        if let Some(wheel) = v.scroll {
            scroll = wheel * u;
        }
        scroll = scroll.clamp(0.0, max_scroll);
        Some(Frame {
            u,
            pw,
            fw,
            fh,
            hair,
            pad,
            right,
            head_h,
            body_top,
            foot_top,
            tabs_w,
            x0,
            tab_pad,
            tab_each,
            tab_top,
            tab_bottom,
            tab_scroll,
            tab_total,
            tab,
            cpad,
            text_room,
            help_top,
            help_bottom: foot_top - SP3 * u,
            list_top,
            list_bottom,
            ys,
            content_end,
            scroll,
            max_scroll,
        })
    }

    /// Tab `i`'s place in the column (its top and bottom), `None` while it is scrolled out.
    fn tab_span(&self, i: usize) -> Option<(f32, f32)> {
        let y0 = self.tab_top + i as f32 * self.tab_each - self.tab_scroll;
        let y1 = y0 + self.tab_each;
        (y0 >= self.tab_top - 0.5 && y1 <= self.tab_bottom + 0.5).then_some((y0, y1))
    }

    /// Line `i`'s place in the list as it is scrolled (top and bottom), `None` while it is not
    /// wholly in sight.
    fn line_span(&self, i: usize) -> Option<(f32, f32)> {
        let &(y0, y1) = self.ys.get(i)?;
        let (y0, y1) = (y0 - self.scroll, y1 - self.scroll);
        (y0 >= self.list_top - 0.5 && y1 <= self.list_bottom + 0.5).then_some((y0, y1))
    }

    /// The values being chosen from: the first shown, how many fit, and where the first is.
    fn option_window(&self, v: &MenuView, ch: &Choosing) -> (usize, usize, f32) {
        let note_h = if v.note.is_some() { 22.0 * self.u } else { 0.0 };
        let start = self.help_top + self.hair + SP4 * self.u + 20.0 * self.u + 30.0 * self.u;
        let each = OPTION_EACH * self.u;
        let fits = (((self.help_bottom - note_h) - start) / each).floor().max(1.0) as usize;
        let first = ch.cursor.saturating_sub(fits / 2).min(ch.options.len().saturating_sub(fits));
        (first, fits, start)
    }

    /// The question's card and its two buttons (the "yes" key and word, then the "no"), as they
    /// are drawn: the card, the buttons' places and the line they sit on. `None` without a
    /// question or without the letters.
    fn question(&self, v: &MenuView) -> Option<Question> {
        let q = v.confirm.as_ref()?;
        if !text::ready() {
            return None;
        }
        let u = self.u;
        let side = self.pad.max((self.fw - (CONTENT_W - 48.0) * u) / 2.0);
        let (x0, x1) = (side, self.fw - side);
        let inner = x1 - x0 - 2.0 * SP5 * u;
        let lines = wrap(&q.text, SMALL.at(u), inner);
        let card_h = SP5 * u + 22.0 * u + SP2 * u + lines.len() as f32 * 19.0 * u + SP5 * u + 28.0 * u + SP5 * u;
        let y0 = (self.fh - card_h) / 2.0;
        let mid = y0 + SP5 * u + 22.0 * u + SP2 * u + lines.len() as f32 * 19.0 * u + SP5 * u + 14.0 * u;
        let mut x = x0 + SP5 * u;
        let mut buttons = [Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 }; 2];
        for (n, (key, label)) in [(Key::Confirm, &q.yes), (Key::Back, &q.no)].into_iter().enumerate() {
            let start = x;
            x += key_width(key, v.device, &v.keys, u) + SP2 * u;
            x += text::width(label, Style::new(13.0, Weight::Medium).at(u));
            buttons[n] = Rect { x0: start, y0: mid - 14.0 * u, x1: x, y1: mid + 14.0 * u };
            x += SP5 * u;
        }
        Some(Question { card: Rect { x0, y0, x1, y1: y0 + card_h }, lines, buttons, mid, inner })
    }
}

/// The question over the panel, laid out.
struct Question {
    card: Rect,
    lines: Vec<String>,
    /// "Yes", then "no": the key, its word and the room around them.
    buttons: [Rect; 2],
    mid: f32,
    inner: f32,
}

/// What is under the point `(x, y)` of the panel's own pixels for an output `w` x `h`, and how
/// the list scrolls. `None` for an output too small to paint. Read from the same measures as
/// [`paint`], so what is under the pointer is what it shows.
pub fn locate(v: &MenuView, w: u32, h: u32, x: f32, y: f32) -> Option<Pointed> {
    let f = Frame::new(v, w, h)?;
    let units = |px: f32| px / f.u;
    let mut pointed = Pointed { hit: None, scroll: units(f.scroll), max_scroll: units(f.max_scroll) };
    if x < 0.0 || y < 0.0 || x >= f.fw || y >= f.fh {
        return Some(pointed);
    }
    pointed.hit = Some(hit_in(v, &f, x, y));
    Some(pointed)
}

fn hit_in(v: &MenuView, f: &Frame, x: f32, y: f32) -> Hit {
    // A question over the panel takes everything: its two buttons, else nothing.
    if v.confirm.is_some() {
        if let Some(q) = f.question(v) {
            if q.buttons[0].has(x, y) {
                return Hit::Yes;
            }
            if q.buttons[1].has(x, y) {
                return Hit::No;
            }
        }
        return Hit::Panel;
    }
    if x < f.tabs_w {
        for i in 0..v.tabs.len() {
            if let Some((y0, y1)) = f.tab_span(i)
                && y >= y0
                && y < y1
            {
                return Hit::Tab(i);
            }
        }
        return Hit::Panel;
    }
    if let Some(ch) = &v.choosing
        && y >= f.help_top
    {
        let (first, fits, start) = f.option_window(v, ch);
        let each = OPTION_EACH * f.u;
        for n in first..(first + fits).min(ch.options.len()) {
            let y0 = start + (n - first) as f32 * each;
            if x >= f.x0 && y >= y0 && y < y0 + each {
                return Hit::Option(n);
            }
        }
        return Hit::Panel;
    }
    if x >= f.x0 && y >= f.list_top && y < f.list_bottom {
        let mut row = 0;
        for (i, line) in v.lines.iter().enumerate() {
            if matches!(line, Line::Row(_)) {
                if let Some((y0, y1)) = f.line_span(i)
                    && y >= y0
                    && y < y1
                {
                    return Hit::Row(row);
                }
                row += 1;
            }
        }
    }
    Hit::Panel
}

/// What the pointer is over, given where it is in the window as a fraction of its width and
/// height (0 to 1 each), for the menu as last shown. The picture is laid on the output as the
/// overlay lays it: against the right edge, in the middle of the height, squeezed as the window
/// stretches the output. `None` when no menu is shown.
pub fn pointed(across: f32, down: f32) -> Option<Pointed> {
    let view = asked().view.clone()?;
    let (w, h) = super::super::last_output();
    let (fx, fy) = super::super::squeeze_of(w, h);
    let (fx, fy) = (fx as f32 / 4096.0, fy as f32 / 4096.0);
    let pw = panel_width(w, h, view.text_scale.clamp(0.8, 1.6));
    // The picture as it is drawn: `squeeze` rounds both its sides.
    let (dw, dh) = (((pw as f32 * fx).round() as u32).clamp(1, pw), ((h as f32 * fy).round() as u32).clamp(1, h));
    let (left, top) = ((w - dw.min(w)) as f32, (h.saturating_sub(dh) / 2) as f32);
    let (bx, by) = (across * w as f32, down * h as f32);
    locate(&view, w, h, (bx - left) / fx, (by - top) / fy)
}

/// The panel for an output `w` x `h`: its size and pixels, straight alpha.
///
/// The head (the runner's name, version, frame rate) and the foot (the buttons) span the panel;
/// between them the tabs are listed down a column at the left, the one shown marked as the row
/// under the cursor is, and the tab's rows with the help under them fill the rest.
pub fn paint(v: &MenuView, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if !text::ready() {
        return None;
    }
    let frame = Frame::new(v, w, h)?;
    let Frame { u, pw, fw, fh, hair, pad, right, head_h, body_top, foot_top, tabs_w, x0, tab_pad, cpad, text_room, help_top, help_bottom, .. } = frame;
    let (top, bottom, content_end, scroll) = (frame.list_top, frame.list_bottom, frame.content_end, frame.scroll);
    let mut c = Canvas::new(pw, h);
    c.fill(BG, (1.0 - f32::from(v.see.min(80)) / 100.0).max(0.2));
    // The edge against the game.
    c.rect(0.0, 0.0, hair, fh, WHITE, LINE2);

    // The head: name and version on the left, the frame rate on the right.
    let base = 40.0 * u;
    let name_w = c.text(pad, base, &v.name, HEAD.at(u).tracked(-0.01), T1, 1.0);
    let mut room_end = right;
    if let Some(fps) = v.fps {
        let unit = CAPTION.at(u);
        let x = c.text_right(right, base, "fps", unit, T3, 1.0);
        let fig = TITLE.at(u).tabular();
        room_end = c.text_right(x - SP1 * u, base, &format!("{fps:.0}"), fig, T1, 1.0);
    }
    if let Some(word) = &v.paused {
        let style = CAPTION.at(u).tracked(0.08);
        let word = word.to_uppercase();
        room_end = c.text_right(room_end - SP3 * u, base, &word, style, T3, 1.0);
    }
    let version_room = room_end - (pad + name_w + SP2 * u) - SP3 * u;
    if version_room > 0.0 {
        let shown = fit(&v.version, SMALL.at(u), version_room);
        c.text(pad + name_w + SP2 * u, base, &shown, SMALL.at(u), T3, 1.0);
    }
    c.rect(0.0, head_h, fw, head_h + hair, WHITE, LINE);

    // The foot: the buttons, named for the device last used.
    c.rect(0.0, foot_top, fw, foot_top + hair, WHITE, LINE);
    {
        let mid = foot_top + (fh - foot_top) / 2.0;
        let style = SMALL.at(u);
        let mut x = pad;
        for (key, label) in &v.hints {
            let need = key_width(*key, v.device, &v.keys, u) + SP2 * u + text::width(label, style);
            if x + need > right {
                break;
            }
            x += draw_key(&mut c, x, mid, *key, v.device, &v.keys, u) + SP2 * u;
            x += c.text(x, mid + text::cap_height(style.size) / 2.0, label, style, T2, 1.0) + SP4 * u + SP1 * u;
        }
    }

    // The tabs' column: the keys that turn them at its top, then every tab, one under the other;
    // the one shown on the lighter band with the accent's bar. More tabs than room: the column
    // scrolls to keep the one shown in sight, a thin bar at its right saying how far.
    c.rect(hair, body_top, tabs_w, foot_top, WHITE, 0.025);
    c.rect(tabs_w, body_top, x0, foot_top, WHITE, LINE);
    {
        let keys_mid = body_top + 26.0 * u;
        draw_key(&mut c, tab_pad, keys_mid, Key::Tabs, v.device, &v.keys, u);
        let (tab_top, tab_bottom, total, scroll, tab) = (frame.tab_top, frame.tab_bottom, frame.tab_total, frame.tab_scroll, frame.tab);
        let room = (tab_bottom - tab_top).max(frame.tab_each);
        for (i, name) in v.tabs.iter().enumerate() {
            let Some((y0, y1)) = frame.tab_span(i) else { continue };
            let shown = i == tab;
            let mid = (y0 + y1) / 2.0;
            if shown {
                c.rounded(8.0 * u, y0 + 2.0 * u, tabs_w - 8.0 * u, y1 - 2.0 * u, R1 * u, WHITE, HOVER);
                c.rounded(8.0 * u, y0 + 10.0 * u, 11.0 * u, y1 - 10.0 * u, 1.5 * u, ACCENT, 1.0);
            } else if v.hover == Some(Hit::Tab(i)) {
                c.rounded(8.0 * u, y0 + 2.0 * u, tabs_w - 8.0 * u, y1 - 2.0 * u, R1 * u, WHITE, HOVER);
            }
            let style = if shown { BODY_STRONG.at(u) } else { BODY.at(u) };
            let label = fit(name, style, tabs_w - tab_pad - SP3 * u);
            c.text(tab_pad, mid + text::cap_height(style.size) / 2.0, &label, style, if shown { T1 } else { T2 }, 1.0);
        }
        if total > room {
            let t0 = tab_top + room * (scroll / total);
            let t1 = (t0 + room * room / total).min(tab_bottom);
            c.rounded(tabs_w - 5.0 * u, t0, tabs_w - 3.0 * u, t1, 1.0 * u, WHITE, 0.16);
        }
    }

    // The content beside the column: the rows, then the help (or the values to choose from) over
    // the foot.
    c.rect(x0, help_top, fw, help_top + hair, WHITE, LINE);

    // The list: section titles and rows.
    let label_style = BODY.at(u);
    let value_style = BODY.at(u);
    let mut row_no = 0usize;
    for (i, line) in v.lines.iter().enumerate() {
        let this_row = row_no;
        if matches!(line, Line::Row(_)) {
            row_no += 1;
        }
        let Some((y0, y1)) = frame.line_span(i) else { continue };
        match line {
            Line::Section(title) => {
                // Not left at the foot without its first row.
                if frame.ys.get(i + 1).is_some_and(|&(_, next)| next - scroll > bottom + 0.5) {
                    continue;
                }
                let style = CAPTION.at(u).tracked(0.08);
                c.text(cpad, y1 - 10.0 * u, &title.to_uppercase(), style, T3, 1.0);
            }
            Line::Row(row) => {
                let hovered = v.hover == Some(Hit::Row(this_row));
                draw_row(&mut c, row, i == v.picked, hovered, (y0, y1), (x0, cpad, right), u, label_style, value_style)
            }
        }
    }
    // More above or below: a thin bar at the right as long as the part shown.
    if content_end - top > bottom - top + 0.5 {
        let span = bottom - top;
        let total = content_end - top;
        let t0 = top + span * (scroll / total);
        let t1 = (t0 + span * span / total).min(bottom);
        c.rounded(fw - 6.0 * u, t0, fw - 4.0 * u, t1, 1.0 * u, WHITE, 0.16);
    }

    // The help, or the values.
    let mut hy = help_top + hair + SP4 * u;
    let note_h = if v.note.is_some() { 22.0 * u } else { 0.0 };
    match &v.choosing {
        Some(ch) => {
            let cap = CAPTION.at(u).tracked(0.08);
            c.text(cpad, hy + 12.0 * u, &ch.caption.to_uppercase(), cap, T3, 1.0);
            hy += 20.0 * u;
            let t = fit(&ch.title, TITLE.at(u), text_room);
            c.text(cpad, hy + 16.0 * u, &t, TITLE.at(u), T1, 1.0);
            hy += 30.0 * u;
            let each = OPTION_EACH * u;
            let (first, fits, _) = frame.option_window(v, ch);
            for (n, (name, current)) in ch.options.iter().enumerate().skip(first).take(fits) {
                let (y0, y1) = (hy, hy + each);
                let mid = (y0 + y1) / 2.0;
                if n == ch.cursor {
                    c.rounded(x0 + 8.0 * u, y0 + 1.0 * u, fw - 8.0 * u, y1 - 1.0 * u, R1 * u, WHITE, HOVER);
                    c.rounded(x0 + 8.0 * u, y0 + 8.0 * u, x0 + 11.0 * u, y1 - 8.0 * u, 1.5 * u, ACCENT, 1.0);
                } else if v.hover == Some(Hit::Option(n)) {
                    c.rounded(x0 + 8.0 * u, y0 + 1.0 * u, fw - 8.0 * u, y1 - 1.0 * u, R1 * u, WHITE, HOVER);
                }
                c.ring(cpad + 7.0 * u, mid, 6.0 * u, (1.5 * u).max(1.0), if *current { T1 } else { T3 }, 1.0);
                if *current {
                    c.disc(cpad + 7.0 * u, mid, 3.0 * u, T1, 1.0);
                }
                let style = if n == ch.cursor { Style::new(13.0, Weight::Medium).at(u) } else { SMALL.at(u) };
                let shown = fit(name, style, text_room - 24.0 * u);
                c.text(cpad + 24.0 * u, mid + text::cap_height(style.size) / 2.0, &shown, style, if n == ch.cursor || *current { T1 } else { T2 }, 1.0);
                hy += each;
            }
        }
        None => {
            let title = fit(&v.help.title, TITLE.at(u), text_room);
            c.text(cpad, hy + 14.0 * u, &title, TITLE.at(u), T1, 1.0);
            hy += 26.0 * u;
            let step = 19.0 * u;
            let lines = wrap(&v.help.text, SMALL.at(u), text_room);
            let most = 4usize;
            for (n, l) in lines.iter().enumerate().take(most) {
                let l = if n + 1 == most && lines.len() > most { fit(&format!("{l} …"), SMALL.at(u), text_room) } else { l.clone() };
                c.text(cpad, hy + 13.0 * u, &l, SMALL.at(u), T2, 1.0);
                hy += step;
            }
            if !v.help.badges.is_empty() {
                hy += SP2 * u;
                let style = CAPTION.at(u);
                let bh = 22.0 * u;
                let mut x = cpad;
                for (word, tone) in &v.help.badges {
                    let tw = text::width(word, style);
                    let bw = tw + 2.0 * SP2 * u + 10.0 * u;
                    if x + bw > right {
                        break;
                    }
                    let colour = tone_colour(*tone);
                    let colour = if *tone == Tone::Plain { T2 } else { colour };
                    c.rounded(x, hy, x + bw, hy + bh, bh / 2.0, colour, 0.14);
                    c.disc(x + SP2 * u + 3.0 * u, hy + bh / 2.0, 3.0 * u, colour, 1.0);
                    c.text(x + SP2 * u + 10.0 * u, hy + bh / 2.0 + text::cap_height(style.size) / 2.0, word, style, colour, 1.0);
                    x += bw + SP2 * u;
                }
                hy += bh + SP2 * u;
            }
            let note_style = Style::new(12.0, Weight::Regular).at(u);
            for note in &v.help.notes {
                for l in wrap(note, note_style, text_room) {
                    if hy + 17.0 * u > help_bottom - note_h {
                        break;
                    }
                    c.text(cpad, hy + 12.0 * u, &l, note_style, T3, 1.0);
                    hy += 17.0 * u;
                }
            }
        }
    }
    if let Some((note, tone)) = &v.note {
        let style = SMALL.at(u);
        let shown = fit(note, style, text_room);
        c.text(cpad, help_bottom, &shown, style, if *tone == Tone::Plain { T1 } else { tone_colour(*tone) }, 1.0);
    }

    // A question over everything.
    if let (Some(q), Some(ask)) = (&v.confirm, frame.question(v)) {
        c.rect(0.0, 0.0, fw, fh, BG, 0.72);
        let Rect { x0, y0, x1, y1 } = ask.card;
        c.rounded(x0, y0, x1, y1, R3 * u, S1, 1.0);
        c.rounded_line(x0, y0, x1, y1, R3 * u, hair, WHITE, LINE2);
        let mut y = y0 + SP5 * u;
        let t = fit(&q.title, TITLE.at(u), ask.inner);
        c.text(x0 + SP5 * u, y + 15.0 * u, &t, TITLE.at(u), T1, 1.0);
        y += 22.0 * u + SP2 * u;
        for l in &ask.lines {
            c.text(x0 + SP5 * u, y + 13.0 * u, l, SMALL.at(u), T2, 1.0);
            y += 19.0 * u;
        }
        let mid = ask.mid;
        for (n, (key, label)) in [(Key::Confirm, &q.yes), (Key::Back, &q.no)].into_iter().enumerate() {
            let mut x = ask.buttons[n].x0;
            x += draw_key(&mut c, x, mid, key, v.device, &v.keys, u) + SP2 * u;
            c.text(x, mid + text::cap_height(13.0 * u) / 2.0, label, Style::new(13.0, Weight::Medium).at(u), T1, 1.0);
        }
    }
    Some((pw, h, c.finish()))
}

/// A row of the list between `y0` and `y1`; `x` is where the content's column starts, where its
/// text starts and where it ends.
#[allow(clippy::too_many_arguments)]
fn draw_row(c: &mut Canvas, row: &Row, picked: bool, hovered: bool, (y0, y1): (f32, f32), (column, pad, right): (f32, f32, f32), u: f32, label_style: Style, value_style: Style) {
    let fw = c.w as f32;
    let mid = (y0 + y1) / 2.0;
    let base = mid + text::cap_height(label_style.size) / 2.0;
    if picked {
        c.rounded(column + 8.0 * u, y0 + 2.0 * u, fw - 8.0 * u, y1 - 2.0 * u, R1 * u, WHITE, HOVER);
        c.rounded(column + 8.0 * u, y0 + 11.0 * u, column + 11.0 * u, y1 - 11.0 * u, 1.5 * u, ACCENT, 1.0);
    } else if hovered {
        c.rounded(column + 8.0 * u, y0 + 2.0 * u, fw - 8.0 * u, y1 - 2.0 * u, R1 * u, WHITE, HOVER);
    }
    let label_colour = if row.dim { T3 } else { T1 };
    let value_colour = if row.dim { T3 } else if picked { T1 } else { T2 };
    // The control first, from the right: where the label must end.
    let value_left = match &row.control {
        Control::Switch(on) => {
            let (tw, th) = (32.0 * u, 18.0 * u);
            let x0 = right - tw;
            let (track, knob) = if *on { (if row.dim { T3 } else { T1 }, BG) } else { (S4, T3) };
            c.rounded(x0, mid - th / 2.0, right, mid + th / 2.0, th / 2.0, track, 1.0);
            let kx = if *on { right - th / 2.0 } else { x0 + th / 2.0 };
            c.disc(kx, mid, th / 2.0 - 3.0 * u, knob, 1.0);
            x0
        }
        Control::Choice { many } => {
            let arrows = picked && *many && !row.dim;
            let end = if arrows { right - 14.0 * u } else { right };
            let room = (end - pad) * 0.55;
            let shown = fit(&row.value, value_style, room);
            let x0 = c.text_right(end, base, &shown, value_style, value_colour, 1.0);
            if arrows {
                c.chevron(right - 4.0 * u, mid, 9.0 * u, true, (1.5 * u).max(1.0), T3, 1.0);
                c.chevron(x0 - 10.0 * u, mid, 9.0 * u, false, (1.5 * u).max(1.0), T3, 1.0);
                x0 - 14.0 * u
            } else {
                x0
            }
        }
        Control::Swatch { colour } => {
            // The value's name, and the colour itself in a small square before it ("none": a ring).
            let side = 14.0 * u;
            let end = if picked && !row.dim { right - 14.0 * u } else { right };
            let shown = fit(&row.value, value_style, (end - pad) * 0.45);
            let tx = c.text_right(end, base, &shown, value_style, value_colour, 1.0);
            let sx1 = tx - SP2 * u;
            let sx0 = sx1 - side;
            match colour {
                Some(rgb) => {
                    c.rounded(sx0, mid - side / 2.0, sx1, mid + side / 2.0, 3.0 * u, *rgb, 1.0);
                    c.rounded_line(sx0, mid - side / 2.0, sx1, mid + side / 2.0, 3.0 * u, u.round().max(1.0), WHITE, LINE2);
                }
                None => c.rounded_line(sx0, mid - side / 2.0, sx1, mid + side / 2.0, 3.0 * u, (1.5 * u).max(1.0), T3, 1.0),
            }
            if picked && !row.dim {
                c.chevron(right - 4.0 * u, mid, 9.0 * u, true, (1.5 * u).max(1.0), T3, 1.0);
                c.chevron(sx0 - 10.0 * u, mid, 9.0 * u, false, (1.5 * u).max(1.0), T3, 1.0);
                sx0 - 14.0 * u
            } else {
                sx0
            }
        }
        Control::Action => {
            let style = Style::new(13.0, Weight::Medium).at(u);
            let tw = text::width(&row.value, style);
            let (bw, bh) = (tw + 2.0 * SP3 * u, 26.0 * u);
            let x0 = right - bw;
            let (fill, ink) = if row.dim {
                (S3, T3)
            } else if picked {
                (ACCENT, WHITE)
            } else {
                (S3, T1)
            };
            c.rounded(x0, mid - bh / 2.0, right, mid + bh / 2.0, R1 * u, fill, 1.0);
            c.text(x0 + SP3 * u, mid + text::cap_height(style.size) / 2.0, &row.value, style, ink, 1.0);
            x0
        }
        Control::Info => {
            let shown = fit(&row.value, value_style, (right - pad) * 0.55);
            c.text_right(right, base, &shown, value_style, if row.dim { T3 } else { T2 }, 1.0)
        }
    };
    let dot = if row.dot.is_some() { 14.0 * u } else { 0.0 };
    let room = (value_left - SP4 * u - pad - dot).max(0.0);
    let style = if picked { BODY_STRONG.at(u) } else { label_style };
    let label = fit(&row.label, style, room);
    let lw = c.text(pad, base, &label, style, label_colour, 1.0);
    if let Some(tone) = row.dot {
        c.disc(pad + lw + SP2 * u + 3.0 * u, mid, 3.0 * u, tone_colour(tone), 1.0);
    }
}

// ------------------------------------------------------------- the painting thread

/// What the painting thread is asked for: whether the menu is to show, the newest view, the
/// output it is for.
struct Asked {
    wanted: bool,
    view: Option<Arc<MenuView>>,
    fresh: bool,
    output: (u32, u32),
}

static ASKED: Mutex<Asked> = Mutex::new(Asked { wanted: false, view: None, fresh: false, output: (0, 0) });
static WAKE: Condvar = Condvar::new();
/// The output size a picture is wanted for, as `w << 32 | h`, so that the present asks once.
static WANTED_FOR: AtomicU64 = AtomicU64::new(0);

fn asked() -> std::sync::MutexGuard<'static, Asked> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shows the menu as `view` has it, from the next picture painted (on a thread of its own); the
/// panel slides in if it was not showing.
pub fn show_menu(view: MenuView) {
    static START: Once = Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("larp-t2-menu".into()).spawn(paint_loop);
    });
    let mut a = asked();
    a.wanted = true;
    a.view = Some(Arc::new(view));
    a.fresh = true;
    WAKE.notify_all();
}

/// The menu closes: the panel slides out, and nothing painted after shows.
pub fn hide_menu() {
    let mut a = asked();
    a.wanted = false;
    a.fresh = false;
    super::super::hide_side();
}

fn paint_loop() {
    loop {
        let (view, output) = {
            let mut a = asked();
            while !(a.fresh && a.wanted) {
                a = WAKE.wait(a).unwrap_or_else(|e| e.into_inner());
            }
            a.fresh = false;
            let output = if a.output.0 == 0 { super::super::last_output() } else { a.output };
            (a.view.clone(), output)
        };
        let Some(view) = view else { continue };
        let picture = paint(&view, output.0, output.1).map(Arc::new);
        let a = asked();
        if !a.wanted {
            continue;
        }
        match picture {
            Some(picture) => {
                WANTED_FOR.store(0, Ordering::Relaxed);
                super::super::show_side(Arc::new(move |w, h| {
                    if (w, h) == output {
                        return Some((picture.0, picture.1, picture.2.clone()));
                    }
                    ask_for(w, h);
                    None
                }));
            }
            None => tracing::debug!("t2 menu: no picture for an output {}x{}", output.0, output.1),
        }
        drop(a);
    }
}

/// The present asks for the menu painted for its output `w` x `h` (once per size).
fn ask_for(w: u32, h: u32) {
    let key = (u64::from(w) << 32) | u64::from(h);
    if WANTED_FOR.swap(key, Ordering::Relaxed) == key {
        return;
    }
    let mut a = asked();
    a.output = (w, h);
    if a.wanted && a.view.is_some() {
        a.fresh = true;
        WAKE.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str) -> Line {
        Line::Row(Row { label: label.into(), value: "v".into(), control: Control::Choice { many: true }, dim: false, dot: None })
    }

    /// Seven tabs, two sections of `n` rows each; the cursor on the first row.
    fn view(n: usize) -> MenuView {
        let mut lines = vec![Line::Section("A".into())];
        lines.extend((0..n).map(|i| row(&format!("a{i}"))));
        lines.push(Line::Section("B".into()));
        lines.extend((0..n).map(|i| row(&format!("b{i}"))));
        MenuView {
            name: "T2".into(),
            version: "1".into(),
            fps: None,
            paused: None,
            tabs: (0..7).map(|i| format!("Onglet {i}")).collect(),
            tab: 0,
            lines,
            picked: 1,
            help: Help::default(),
            choosing: None,
            hints: vec![],
            device: Device::Keyboard,
            keys: KeyNames::default(),
            note: None,
            confirm: None,
            see: 20,
            text_scale: 1.0,
            hover: None,
            scroll: None,
        }
    }

    const OUT: (u32, u32) = (1920, 1080);

    /// Every point of the panel, as a grid, and what is under it.
    fn scan(v: &MenuView, w: u32, h: u32) -> Vec<(f32, f32, Option<Hit>)> {
        let f = Frame::new(v, w, h).expect("a frame");
        let mut out = Vec::new();
        let mut y = 0.0;
        while y < f.fh {
            let mut x = 0.0;
            while x < f.fw {
                out.push((x, y, locate(v, w, h, x, y).expect("located").hit));
                x += 4.0;
            }
            y += 4.0;
        }
        out
    }

    /// The pointer finds the tab, the row and the choice where they are drawn: every tab's band,
    /// every visible row's, nothing on a section's title, the head or the foot.
    #[test]
    fn the_pointer_finds_the_tabs_and_rows_where_they_are_laid_out() {
        let v = view(3);
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        for i in 0..7 {
            let (y0, y1) = f.tab_span(i).expect("every tab is in sight");
            assert_eq!(locate(&v, OUT.0, OUT.1, 40.0, (y0 + y1) / 2.0).unwrap().hit, Some(Hit::Tab(i)));
            assert_eq!(locate(&v, OUT.0, OUT.1, 40.0, y0 + 1.0).unwrap().hit, Some(Hit::Tab(i)));
            assert_eq!(locate(&v, OUT.0, OUT.1, 40.0, y1 - 1.0).unwrap().hit, Some(Hit::Tab(i)));
        }
        // Rows count without the sections' titles: a0..a2 are 0..2, b0..b2 are 3..5.
        let mut row = 0;
        for (i, line) in v.lines.iter().enumerate() {
            let (y0, y1) = f.line_span(i).expect("all of it is in sight");
            let at = locate(&v, OUT.0, OUT.1, f.x0 + 200.0, (y0 + y1) / 2.0).unwrap().hit;
            match line {
                Line::Row(_) => {
                    assert_eq!(at, Some(Hit::Row(row)), "line {i}");
                    row += 1;
                }
                Line::Section(_) => assert_eq!(at, Some(Hit::Panel), "a section's title is not a row"),
            }
        }
        assert_eq!(row, 6);
        // The head, the foot and outside the panel.
        assert_eq!(locate(&v, OUT.0, OUT.1, 300.0, 10.0).unwrap().hit, Some(Hit::Panel));
        assert_eq!(locate(&v, OUT.0, OUT.1, 300.0, f.fh - 5.0).unwrap().hit, Some(Hit::Panel));
        assert_eq!(locate(&v, OUT.0, OUT.1, -3.0, 300.0).unwrap().hit, None);
        assert_eq!(locate(&v, OUT.0, OUT.1, f.fw + 3.0, 300.0).unwrap().hit, None);
        assert!(locate(&v, 200, 100, 10.0, 10.0).is_none(), "too small to paint");
    }

    /// The rectangles are the drawing's own: the row lit by the pointer is the row the pointer
    /// finds there, and no other pixel of the panel changes.
    #[test]
    fn the_lit_row_is_the_one_the_pointer_finds() {
        if !text::ready() {
            return;
        }
        let mut v = view(3);
        v.picked = 1;
        let plain = paint(&v, OUT.0, OUT.1).expect("painted");
        v.hover = Some(Hit::Row(4));
        let lit = paint(&v, OUT.0, OUT.1).expect("painted");
        assert_eq!(plain.0, lit.0);
        let pw = plain.0 as usize;
        let mut rows_with_change = std::collections::BTreeSet::new();
        for (n, (a, b)) in plain.2.iter().zip(&lit.2).enumerate() {
            if a != b {
                rows_with_change.insert(n / pw);
            }
        }
        assert!(!rows_with_change.is_empty(), "the hover is drawn");
        // Every changed pixel row is inside the band the pointer calls row 4, and every point of
        // that band's middle column is row 4.
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        let (mut top, mut bottom) = (f32::MAX, f32::MIN);
        for (x, y, hit) in scan(&v, OUT.0, OUT.1) {
            if hit == Some(Hit::Row(4)) {
                assert!(x >= f.x0);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
        assert!(top < bottom, "the row is found");
        for y in &rows_with_change {
            assert!((*y as f32) >= top - 4.0 && (*y as f32) <= bottom + 4.0, "pixel row {y} is outside {top}..{bottom}");
        }
        // And a tab: lit where the pointer finds it.
        v.hover = Some(Hit::Tab(3));
        let tab = paint(&v, OUT.0, OUT.1).expect("painted");
        let (y0, y1) = f.tab_span(3).unwrap();
        let changed: Vec<usize> = plain.2.iter().zip(&tab.2).enumerate().filter(|(_, (a, b))| a != b).map(|(n, _)| n / pw).collect();
        assert!(!changed.is_empty());
        assert!(changed.iter().all(|&y| (y as f32) >= y0 && (y as f32) <= y1), "{changed:?} vs {y0}..{y1}");
    }

    /// The wheel's scroll is the list's: it moves the rows the pointer finds, never past the ends,
    /// and the picked row's own scroll gives way to it.
    #[test]
    fn the_wheel_scrolls_the_list_and_the_pointer_follows() {
        let mut v = view(12);
        let before = locate(&v, OUT.0, OUT.1, 400.0, 200.0).unwrap();
        assert!(before.max_scroll > 0.0, "twelve rows and a section do not fit");
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        // The row at the pointer before.
        let first = locate(&v, OUT.0, OUT.1, f.x0 + 100.0, f.list_top + 50.0).unwrap().hit;
        v.scroll = Some(100.0);
        let after = locate(&v, OUT.0, OUT.1, 400.0, 200.0).unwrap();
        assert!((after.scroll - 100.0).abs() < 0.01, "{after:?}");
        let moved = locate(&v, OUT.0, OUT.1, f.x0 + 100.0, f.list_top + 50.0).unwrap().hit;
        assert_ne!(first, moved, "other rows are under the pointer");
        v.scroll = Some(100_000.0);
        assert_eq!(locate(&v, OUT.0, OUT.1, 400.0, 200.0).unwrap().scroll, before.max_scroll);
        v.scroll = Some(-50.0);
        assert_eq!(locate(&v, OUT.0, OUT.1, 400.0, 200.0).unwrap().scroll, 0.0);
        // A row only half in sight is not there for the pointer, as it is not drawn.
        v.scroll = Some(10.0);
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        let (shown, hidden): (Vec<_>, Vec<_>) = (0..v.lines.len()).partition(|&i| f.line_span(i).is_some());
        assert!(!hidden.is_empty() && !shown.is_empty());
    }

    /// The values being chosen from are found where they are drawn, the window following the
    /// cursor.
    #[test]
    fn the_pointer_finds_the_values_being_chosen() {
        let mut v = view(3);
        v.choosing = Some(Choosing {
            title: "t".into(),
            caption: "c".into(),
            options: (0..6).map(|i| (format!("v{i}"), i == 1)).collect(),
            cursor: 2,
        });
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        let (first, fits, start) = f.option_window(&v, v.choosing.as_ref().unwrap());
        assert_eq!((first, fits > 0), (0, true));
        for n in first..(first + fits).min(6) {
            let y = start + (n - first) as f32 * OPTION_EACH * f.u + 5.0;
            assert_eq!(locate(&v, OUT.0, OUT.1, f.x0 + 120.0, y).unwrap().hit, Some(Hit::Option(n)), "value {n}");
        }
        // The rows over the help are not reachable as rows while choosing... they stay rows (a click
        // there cancels the choice), but the help's area gives values only.
        assert_eq!(locate(&v, OUT.0, OUT.1, f.x0 + 120.0, f.help_top + 6.0).unwrap().hit, Some(Hit::Panel));
    }

    /// The question's two buttons are found where they are drawn, and nothing else is.
    #[test]
    fn the_pointer_finds_the_questions_buttons_and_nothing_under_it() {
        if !text::ready() {
            return;
        }
        let mut v = view(3);
        v.confirm = Some(Confirm { title: "Reset?".into(), text: "All the tab goes back to its defaults.".into(), yes: "Yes".into(), no: "No".into() });
        let f = Frame::new(&v, OUT.0, OUT.1).unwrap();
        let q = f.question(&v).expect("a question");
        let mid = |r: Rect| ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
        let (x, y) = mid(q.buttons[0]);
        assert_eq!(locate(&v, OUT.0, OUT.1, x, y).unwrap().hit, Some(Hit::Yes));
        let (x, y) = mid(q.buttons[1]);
        assert_eq!(locate(&v, OUT.0, OUT.1, x, y).unwrap().hit, Some(Hit::No));
        assert!(q.buttons[0].x1 <= q.buttons[1].x0, "the buttons do not overlap");
        assert!(q.card.x0 <= q.buttons[0].x0 && q.buttons[1].x1 <= q.card.x1 && q.card.y0 <= q.buttons[0].y0 && q.buttons[0].y1 <= q.card.y1);
        // The tabs and rows are out of reach while it is asked.
        assert_eq!(locate(&v, OUT.0, OUT.1, 40.0, f.tab_span(2).unwrap().0 + 4.0).unwrap().hit, Some(Hit::Panel));
        assert_eq!(locate(&v, OUT.0, OUT.1, f.x0 + 200.0, f.list_top + 50.0).unwrap().hit, Some(Hit::Panel));
    }

    /// The same at every usual output and text size: the tab bands are the ones drawn.
    #[test]
    fn the_layout_follows_the_output_and_the_text_size() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)] {
            for scale in [1.0, 1.4] {
                let mut v = view(3);
                v.text_scale = scale;
                let f = Frame::new(&v, w, h).unwrap();
                assert!(f.pw as f32 <= w as f32 * 0.62 + 1.0);
                for i in 0..v.tabs.len() {
                    if let Some((y0, y1)) = f.tab_span(i) {
                        assert_eq!(locate(&v, w, h, 30.0, (y0 + y1) / 2.0).unwrap().hit, Some(Hit::Tab(i)), "{w}x{h} x{scale}");
                    }
                }
            }
        }
    }
}

