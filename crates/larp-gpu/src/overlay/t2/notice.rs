//! A notice at the top of the output in the look (the save assist's toasts, the frame rate a
//! change of settings made): one line on the look's surface, a dot of its state's colour first when
//! it has one. Painted once per notice, at the present that first shows it (a few hundred pixels).

use std::sync::Arc;

use super::canvas::{Canvas, fit};
use super::menu::Tone;
use super::text::{self, Style, Weight};
use super::tokens::*;

/// The notice's picture for an output `w` x `h`.
pub(crate) fn paint(message: &str, tone: Tone, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 64 || !text::ready() {
        return None;
    }
    let u = h as f32 / 1080.0;
    let style = Style::new(14.0, Weight::Medium).at(u);
    let pad = SP4 * u;
    let dot = if tone == Tone::Plain { 0.0 } else { 6.0 * u + SP2 * u };
    let shown = fit(message, style, w as f32 * 0.6);
    let bw = (2.0 * pad + dot + text::width(&shown, style)).ceil();
    let bh = (38.0 * u).round();
    let mut c = Canvas::new(bw as u32, bh as u32);
    c.rounded(0.0, 0.0, bw, bh, bh / 2.0, S1, 0.94);
    c.rounded_line(0.0, 0.0, bw, bh, bh / 2.0, u.round().max(1.0), WHITE, LINE2);
    let mid = bh / 2.0;
    if dot > 0.0 {
        let colour = match tone {
            Tone::Ok => OK,
            Tone::Wait => WAIT,
            Tone::Err => ERR,
            Tone::Plain => T2,
        };
        c.disc(pad + 3.0 * u, mid, 3.0 * u, colour, 1.0);
    }
    c.text(pad + dot, mid + text::cap_height(style.size) / 2.0, &shown, style, T1, 1.0);
    Some((c.w, c.h, c.finish()))
}

/// Shows `message` as the notice from the next present on; the number to take it away by
/// ([`hide`]), so that a later notice is not taken away with it.
pub fn show(message: &str, tone: Tone) -> u64 {
    let message = message.to_owned();
    super::super::show_notice_painted(Arc::new(move |w, h| paint(&message, tone, w, h)))
}

/// Takes the notice numbered `number` away, if it still shows.
pub fn hide(number: u64) {
    super::super::hide_notice_if(number);
}
