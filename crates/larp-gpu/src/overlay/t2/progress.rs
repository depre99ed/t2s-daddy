//! The pipelines' progress (`crate::pipeline`) in the look: a card at the middle of the top of the
//! output, what is being done on the left ("Compiling pipelines", "Loading the pipeline cache"),
//! the count on the right, and a bar under them. Painted at the present that first shows a count
//! (a few hundred pixels), as the notices are.

use std::sync::Arc;

use super::canvas::{Canvas, fit};
use super::text::{self, Style, Weight};
use super::tokens::*;

/// The card for `made` of `of` pipelines under `title`, for an output `w` x `h`.
pub(crate) fn paint(title: &str, made: u64, of: u64, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 64 || !text::ready() {
        return None;
    }
    let u = h as f32 / 1080.0;
    let label = Style::new(14.0, Weight::Medium).at(u);
    let figure = SMALL.at(u).tabular();
    let pad = SP4 * u;
    let count = format!("{made} / {of}");
    let count_w = text::width(&count, figure);
    let wanted = 2.0 * pad + text::width(title, label) + SP5 * u + count_w;
    let bw = (420.0 * u).max(wanted).min(w as f32 * 0.8).ceil();
    let bh = (62.0 * u).round();
    let mut c = Canvas::new(bw as u32, bh as u32);
    c.rounded(0.0, 0.0, bw, bh, R3 * u, S1, 0.94);
    c.rounded_line(0.0, 0.0, bw, bh, R3 * u, u.round().max(1.0), WHITE, LINE2);
    let base = 26.0 * u;
    let shown = fit(title, label, bw - 2.0 * pad - count_w - SP4 * u);
    c.text(pad, base, &shown, label, T1, 1.0);
    c.text_right(bw - pad, base, &count, figure, T2, 1.0);
    // The bar: a dim track, the part done in the main text colour (a state, not the cursor: no
    // accent).
    let (x0, x1) = (pad, bw - pad);
    let (y0, y1) = (40.0 * u, 44.0 * u);
    c.rounded(x0, y0, x1, y1, (y1 - y0) / 2.0, WHITE, 0.10);
    let done = if of == 0 { 1.0 } else { (made as f32 / of as f32).clamp(0.0, 1.0) };
    if done > 0.0 {
        c.rounded(x0, y0, x0 + (x1 - x0) * done, y1, (y1 - y0) / 2.0, T1, 0.9);
    }
    Some((c.w, c.h, c.finish()))
}

/// Shows `made` of `of` pipelines under `title` at the middle of the top from the next present
/// on, in place of the count shown there.
pub(crate) fn show(title: &str, made: u64, of: u64) {
    let title = title.to_owned();
    super::super::show_at_top_painted(Arc::new(move |w, h| paint(&title, made, of, w, h)));
}

/// The discreet indicator for `percent` done under `title`, for an output `w` x `h`: one small
/// pill, a dot in the waiting colour (something is being made) and the words, no bar.
pub(crate) fn paint_discreet(title: &str, percent: u32, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 64 || h < 64 || !text::ready() {
        return None;
    }
    let u = h as f32 / 1080.0;
    let style = SMALL.at(u);
    let pad = SP3 * u;
    let dot = 6.0 * u;
    let words = format!("{title} · {} %", percent.min(100));
    let shown = fit(&words, style, w as f32 * 0.4);
    let bw = (2.0 * pad + dot + SP2 * u + text::width(&shown, style)).ceil();
    let bh = (30.0 * u).round();
    let mut c = Canvas::new(bw as u32, bh as u32);
    c.rounded(0.0, 0.0, bw, bh, bh / 2.0, S1, 0.86);
    c.rounded_line(0.0, 0.0, bw, bh, bh / 2.0, u.round().max(1.0), WHITE, LINE);
    let mid = bh / 2.0;
    c.disc(pad + dot / 2.0, mid, dot / 2.0, WAIT, 1.0);
    c.text(pad + dot + SP2 * u, mid + text::cap_height(style.size) / 2.0, &shown, style, T2, 1.0);
    Some((c.w, c.h, c.finish()))
}

/// Shows the discreet indicator in the bottom right corner from the next present on.
pub(crate) fn show_discreet(title: &str, percent: u32) {
    let title = title.to_owned();
    super::super::show_indicator_painted(Arc::new(move |w, h| paint_discreet(&title, percent, w, h)));
}

#[cfg(test)]
#[test]
fn the_discreet_indicator_is_small_and_has_no_bar() {
    let (w, h, px) = paint_discreet("Compilation des pipelines", 54, 1920, 1080).expect("painted");
    assert_eq!(px.len(), (w * h) as usize);
    assert!(w < 420 && h <= 32, "{w}x{h}: smaller than the card");
    assert!(px.iter().any(|p| p[3] > 200));
    assert!(paint_discreet("x", 400, 1280, 720).is_some(), "a count past 100 is held at 100");
}

#[cfg(test)]
#[test]
fn the_progress_card_paints_and_fits_a_long_title() {
    let (w, h, px) = paint("Carregando cache de pipelines", 46_016, 84_251, 1920, 1080).expect("painted");
    assert_eq!(px.len(), (w * h) as usize);
    assert!(w <= 1920 * 8 / 10 && h < 100);
    assert!(px.iter().any(|p| p[3] == 255));
    // Nothing to make: a full bar, no division by zero.
    assert!(paint("Compiling pipelines", 0, 0, 1280, 720).is_some());
}
