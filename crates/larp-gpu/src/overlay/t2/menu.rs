//! The settings menu (F10) in T2's Daddy's look: a panel against the right edge of the output, the
//! game visible beside it, sliding in and out (`super::super::show_side`). From the top: the
//! runner's name, version and the frame rate; the tabs; the rows of the tab shown; what the row
//! under the cursor does (or the values to choose from); the buttons, named for the device last
//! used. What the rows are and do is `larp_hle::settings`'; this file only draws a [`MenuView`].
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
}

fn tone_colour(tone: Tone) -> Rgb {
    match tone {
        Tone::Plain => T1,
        Tone::Ok => OK,
        Tone::Wait => WAIT,
        Tone::Err => ERR,
    }
}

/// The panel's width for an output `w` x `h` at the text scale `scale`.
pub(crate) fn panel_width(w: u32, h: u32, scale: f32) -> u32 {
    let u = h as f32 / 1080.0 * scale;
    ((560.0 * u).round() as u32).min(w * 62 / 100).max(64)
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

/// The panel for an output `w` x `h`: its size and pixels, straight alpha.
pub fn paint(v: &MenuView, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 320 || h < 240 || !text::ready() {
        return None;
    }
    let u = h as f32 / 1080.0 * v.text_scale.clamp(0.8, 1.6);
    let pw = panel_width(w, h, v.text_scale.clamp(0.8, 1.6));
    let (fw, fh) = (pw as f32, h as f32);
    let mut c = Canvas::new(pw, h);
    let hair = u.round().max(1.0);
    let pad = SP5 * u;
    let right = fw - pad;
    c.fill(BG, (1.0 - f32::from(v.see.min(80)) / 100.0).max(0.2));
    // The edge against the game.
    c.rect(0.0, 0.0, hair, fh, WHITE, LINE2);

    // The head: name and version on the left, the frame rate on the right.
    let head_h = 64.0 * u;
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

    // The tabs, the one shown in the main colour over a line of the accent; the strip slides so
    // that it is in sight, with a mark at an end that hides more.
    let tabs_top = head_h + hair;
    let tabs_h = 44.0 * u;
    let tabs_mid = tabs_top + tabs_h / 2.0;
    let tab_style = BODY_STRONG.at(u);
    let tab_base = tabs_mid + text::cap_height(tab_style.size) / 2.0;
    // The keys that turn the tabs as one pair at the left, the strip after them.
    let lw = draw_key(&mut c, pad, tabs_mid, Key::Tabs, v.device, &v.keys, u);
    let strip0 = pad + lw + SP4 * u;
    let strip1 = right;
    let gap = 20.0 * u;
    let widths: Vec<f32> = v.tabs.iter().map(|t| text::width(t, tab_style)).collect();
    let mut starts = Vec::with_capacity(widths.len());
    let mut x = 0.0;
    for wd in &widths {
        starts.push(x);
        x += wd + gap;
    }
    let total = (x - gap).max(0.0);
    let room = strip1 - strip0;
    let tab = v.tab.min(v.tabs.len().saturating_sub(1));
    let mut shift = 0.0f32;
    if !widths.is_empty() {
        let end = starts[tab] + widths[tab];
        if end > room {
            shift = end - room;
        }
        if starts[tab] < shift {
            shift = starts[tab];
        }
        shift = shift.clamp(0.0, (total - room).max(0.0));
    }
    let mark = 10.0 * u;
    let (hidden_l, hidden_r) = (shift > 0.5, total - shift > room + 0.5);
    let (in0, in1) = (strip0 + if hidden_l { mark } else { 0.0 }, strip1 - if hidden_r { mark } else { 0.0 });
    for (i, name) in v.tabs.iter().enumerate() {
        let x0 = strip0 + starts[i] - shift;
        let x1 = x0 + widths[i];
        if x0 < in0 - 0.5 || x1 > in1 + 0.5 {
            continue;
        }
        let shown = i == tab;
        c.text(x0, tab_base, name, tab_style, if shown { T1 } else { T2 }, 1.0);
        if shown {
            c.rect(x0, tabs_top + tabs_h - 2.0 * u, x1, tabs_top + tabs_h, ACCENT, 1.0);
        }
    }
    if hidden_l {
        c.chevron(strip0 + 3.0 * u, tabs_mid, 8.0 * u, false, 1.5 * u, T3, 1.0);
    }
    if hidden_r {
        c.chevron(strip1 - 3.0 * u, tabs_mid, 8.0 * u, true, 1.5 * u, T3, 1.0);
    }
    let list_top = tabs_top + tabs_h;
    c.rect(0.0, list_top, fw, list_top + hair, WHITE, LINE);

    // The foot: the buttons, named for the device last used.
    let foot_h = 52.0 * u;
    let foot_top = fh - foot_h;
    c.rect(0.0, foot_top, fw, foot_top + hair, WHITE, LINE);
    {
        let mid = foot_top + foot_h / 2.0;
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

    // The help (or the values to choose from) over the foot.
    let row_h = 40.0 * u;
    let help_h = match &v.choosing {
        Some(ch) => (76.0 * u + ch.options.len() as f32 * 32.0 * u).clamp(216.0 * u, fh * 0.55),
        None => 216.0 * u,
    };
    let help_top = foot_top - help_h;
    c.rect(0.0, help_top, fw, help_top + hair, WHITE, LINE);

    // The list: section titles and rows; it scrolls to keep the row under the cursor (and its
    // section's title) in sight.
    let (top, bottom) = (list_top + SP2 * u, help_top - SP2 * u);
    let mut ys: Vec<(f32, f32)> = Vec::with_capacity(v.lines.len());
    let mut y = top;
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
    let mut scroll = 0.0f32;
    if let Some(&(_, end)) = ys.get(v.picked) {
        let first = if v.picked > 0 && matches!(v.lines[v.picked - 1], Line::Section(_)) { v.picked - 1 } else { v.picked };
        if end > bottom {
            scroll = end - bottom;
        }
        if ys[first].0 - scroll < top {
            scroll = ys[first].0 - top;
        }
    }
    scroll = scroll.clamp(0.0, (content_end - bottom).max(0.0));
    let label_style = BODY.at(u);
    let value_style = BODY.at(u);
    for (i, (line, &(y0, y1))) in v.lines.iter().zip(&ys).enumerate() {
        let (y0, y1) = (y0 - scroll, y1 - scroll);
        if y0 < top - 0.5 || y1 > bottom + 0.5 {
            continue;
        }
        match line {
            Line::Section(title) => {
                // Not left at the foot without its first row.
                if ys.get(i + 1).is_some_and(|&(_, next)| next - scroll > bottom + 0.5) {
                    continue;
                }
                let style = CAPTION.at(u).tracked(0.08);
                c.text(pad, y1 - 10.0 * u, &title.to_uppercase(), style, T3, 1.0);
            }
            Line::Row(row) => draw_row(&mut c, row, i == v.picked, y0, y1, pad, right, u, label_style, value_style),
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
    let text_room = right - pad;
    let help_bottom = foot_top - SP3 * u;
    let note_h = if v.note.is_some() { 22.0 * u } else { 0.0 };
    match &v.choosing {
        Some(ch) => {
            let cap = CAPTION.at(u).tracked(0.08);
            c.text(pad, hy + 12.0 * u, &ch.caption.to_uppercase(), cap, T3, 1.0);
            hy += 20.0 * u;
            let t = fit(&ch.title, TITLE.at(u), text_room);
            c.text(pad, hy + 16.0 * u, &t, TITLE.at(u), T1, 1.0);
            hy += 30.0 * u;
            let each = 32.0 * u;
            let fits = (((help_bottom - note_h) - hy) / each).floor().max(1.0) as usize;
            let first = ch.cursor.saturating_sub(fits / 2).min(ch.options.len().saturating_sub(fits));
            for (n, (name, current)) in ch.options.iter().enumerate().skip(first).take(fits) {
                let (y0, y1) = (hy, hy + each);
                let mid = (y0 + y1) / 2.0;
                if n == ch.cursor {
                    c.rounded(8.0 * u, y0 + 1.0 * u, fw - 8.0 * u, y1 - 1.0 * u, R1 * u, WHITE, HOVER);
                    c.rounded(8.0 * u, y0 + 8.0 * u, 11.0 * u, y1 - 8.0 * u, 1.5 * u, ACCENT, 1.0);
                }
                c.ring(pad + 7.0 * u, mid, 6.0 * u, (1.5 * u).max(1.0), if *current { T1 } else { T3 }, 1.0);
                if *current {
                    c.disc(pad + 7.0 * u, mid, 3.0 * u, T1, 1.0);
                }
                let style = if n == ch.cursor { Style::new(13.0, Weight::Medium).at(u) } else { SMALL.at(u) };
                let shown = fit(name, style, text_room - 24.0 * u);
                c.text(pad + 24.0 * u, mid + text::cap_height(style.size) / 2.0, &shown, style, if n == ch.cursor || *current { T1 } else { T2 }, 1.0);
                hy += each;
            }
        }
        None => {
            let title = fit(&v.help.title, TITLE.at(u), text_room);
            c.text(pad, hy + 14.0 * u, &title, TITLE.at(u), T1, 1.0);
            hy += 26.0 * u;
            let step = 19.0 * u;
            let lines = wrap(&v.help.text, SMALL.at(u), text_room);
            let most = 4usize;
            for (n, l) in lines.iter().enumerate().take(most) {
                let l = if n + 1 == most && lines.len() > most { fit(&format!("{l} …"), SMALL.at(u), text_room) } else { l.clone() };
                c.text(pad, hy + 13.0 * u, &l, SMALL.at(u), T2, 1.0);
                hy += step;
            }
            if !v.help.badges.is_empty() {
                hy += SP2 * u;
                let style = CAPTION.at(u);
                let bh = 22.0 * u;
                let mut x = pad;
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
                    c.text(pad, hy + 12.0 * u, &l, note_style, T3, 1.0);
                    hy += 17.0 * u;
                }
            }
        }
    }
    if let Some((note, tone)) = &v.note {
        let style = SMALL.at(u);
        let shown = fit(note, style, text_room);
        c.text(pad, help_bottom, &shown, style, if *tone == Tone::Plain { T1 } else { tone_colour(*tone) }, 1.0);
    }

    // A question over everything.
    if let Some(q) = &v.confirm {
        c.rect(0.0, 0.0, fw, fh, BG, 0.72);
        let inner = fw - 2.0 * pad - 2.0 * SP5 * u;
        let text_lines = wrap(&q.text, SMALL.at(u), inner);
        let card_h = SP5 * u + 22.0 * u + SP2 * u + text_lines.len() as f32 * 19.0 * u + SP5 * u + 28.0 * u + SP5 * u;
        let (x0, x1) = (pad, fw - pad);
        let y0 = (fh - card_h) / 2.0;
        c.rounded(x0, y0, x1, y0 + card_h, R3 * u, S1, 1.0);
        c.rounded_line(x0, y0, x1, y0 + card_h, R3 * u, hair, WHITE, LINE2);
        let mut y = y0 + SP5 * u;
        let t = fit(&q.title, TITLE.at(u), inner);
        c.text(x0 + SP5 * u, y + 15.0 * u, &t, TITLE.at(u), T1, 1.0);
        y += 22.0 * u + SP2 * u;
        for l in &text_lines {
            c.text(x0 + SP5 * u, y + 13.0 * u, l, SMALL.at(u), T2, 1.0);
            y += 19.0 * u;
        }
        y += SP5 * u;
        let mid = y + 14.0 * u;
        let mut x = x0 + SP5 * u;
        for (key, label) in [(Key::Confirm, &q.yes), (Key::Back, &q.no)] {
            x += draw_key(&mut c, x, mid, key, v.device, &v.keys, u) + SP2 * u;
            x += c.text(x, mid + text::cap_height(13.0 * u) / 2.0, label, Style::new(13.0, Weight::Medium).at(u), T1, 1.0) + SP5 * u;
        }
    }
    Some((pw, h, c.finish()))
}

#[allow(clippy::too_many_arguments)]
fn draw_row(c: &mut Canvas, row: &Row, picked: bool, y0: f32, y1: f32, pad: f32, right: f32, u: f32, label_style: Style, value_style: Style) {
    let fw = c.w as f32;
    let mid = (y0 + y1) / 2.0;
    let base = mid + text::cap_height(label_style.size) / 2.0;
    if picked {
        c.rounded(8.0 * u, y0 + 2.0 * u, fw - 8.0 * u, y1 - 2.0 * u, R1 * u, WHITE, HOVER);
        c.rounded(8.0 * u, y0 + 11.0 * u, 11.0 * u, y1 - 11.0 * u, 1.5 * u, ACCENT, 1.0);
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

/// Another look takes the menu's place: nothing painted here shows from now on.
pub fn forget_menu() {
    let mut a = asked();
    a.wanted = false;
    a.fresh = false;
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
