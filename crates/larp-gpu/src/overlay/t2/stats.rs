//! The F9 strip (the performance panel's small size) in the look: one line in a corner, the frame
//! rate large, then the 1 % low, how busy the card is, its draw in watts and its memory, each a
//! figure in the main colour between its name and unit in the faint one. Only what the layer
//! already counts: the frame times (`super::super::painted`), the frame line's busy share, DXGI's
//! memory figures and NVIDIA's power reading ([`super::power`]), all taken off the present.

use super::canvas::Canvas;
use super::text::{self, Style, Weight};
use super::tokens::*;

/// The figures of one painting.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Figures {
    pub fps: f64,
    pub frame_ms: f64,
    /// The 1 % low's rate, once enough frames count.
    pub low1: Option<f64>,
    /// With frame generation: frames shown for each of the title's, and the rate shown.
    pub generated: Option<(u32, f64)>,
    /// The card's busy share in percent.
    pub busy: Option<f32>,
    pub watts: Option<f32>,
    /// The card's own memory in use and its budget, in bytes.
    pub vram: Option<(u64, u64)>,
    /// The frame time, the low, the card's figures (the strip's detail, on by default).
    pub detail: bool,
}

/// The strip's ground: the panel colour chosen in the menu (the look's surface for the default,
/// black), at the strength chosen.
fn ground() -> (Rgb, f32) {
    let colours = super::super::panels::background();
    let strength = (0.35 + 0.6 * super::super::panels::opacity()).clamp(0.0, 0.95);
    if colours[1] == [22.0, 22.0, 26.0] {
        return (S1, strength);
    }
    let mean = |i: usize| ((colours[0][i] + colours[1][i] + colours[2][i] + colours[3][i]) / 4.0).round() as u8;
    ([mean(0), mean(1), mean(2)], strength)
}

/// One figure: its name before it, itself, its unit after it.
struct Group {
    name: &'static str,
    value: String,
    unit: &'static str,
    big: bool,
}

fn group(name: &'static str, value: String, unit: &'static str) -> Group {
    Group { name, value, unit, big: false }
}

/// The strip for an output `height` rows high, at the panels' scale `scale`.
pub(crate) fn paint(f: &Figures, height: u32, scale: f32) -> (u32, u32, Vec<[u8; 4]>) {
    let u = (height as f32 / 1080.0).max(0.5) * scale.clamp(0.5, 2.0);
    let figure = Style::new(13.0, Weight::SemiBold).tabular().at(u);
    let big = Style::new(16.0, Weight::SemiBold).tabular().at(u);
    let label = Style::new(11.0, Weight::Medium).at(u);
    let mut groups = vec![Group { name: "", value: format!("{:.0}", f.fps), unit: "fps", big: true }];
    if let Some((_, shown)) = f.generated {
        groups.push(group("FG", format!("{shown:.0}"), ""));
    }
    if f.detail {
        groups.push(group("", format!("{:.1}", f.frame_ms), "ms"));
        if let Some(low) = f.low1 {
            groups.push(group("1% low", format!("{low:.0}"), ""));
        }
        if let Some(busy) = f.busy {
            groups.push(group("GPU", format!("{busy:.0}"), "%"));
        }
        if let Some(w) = f.watts {
            groups.push(group("", format!("{w:.0}"), "W"));
        }
        if let Some((used, budget)) = f.vram {
            let gb = |b: u64| b as f64 / f64::from(1u32 << 30);
            groups.push(group("VRAM", format!("{:.1}/{:.1}", gb(used), gb(budget)), "GB"));
        }
    }
    let pad = SP3 * u;
    let gap = SP3 * u;
    let inner = SP1 * u;
    let part = |t: &str, s: Style| if t.is_empty() { 0.0 } else { text::width(t, s) + inner };
    let widths: Vec<f32> = groups
        .iter()
        .map(|g| part(g.name, label) + text::width(&g.value, if g.big { big } else { figure }) + part(g.unit, label))
        .collect();
    let h = (34.0 * u).round();
    let w = (2.0 * pad + widths.iter().sum::<f32>() + gap * 2.0 * (groups.len().saturating_sub(1)) as f32 + 1.0).ceil();
    let mut c = Canvas::new(w as u32, h as u32);
    let (colour, strength) = ground();
    c.rounded(0.0, 0.0, w, h, 8.0 * u, colour, strength);
    c.rounded_line(0.0, 0.0, w, h, 8.0 * u, u.round().max(1.0), WHITE, LINE);
    let base = h / 2.0 + text::cap_height(13.0 * u) / 2.0;
    let mut x = pad;
    for (i, (g, width)) in groups.iter().zip(&widths).enumerate() {
        if i > 0 {
            c.rect(x - gap, h * 0.3, x - gap + u.round().max(1.0), h * 0.7, WHITE, LINE2);
        }
        let mut at = x;
        if !g.name.is_empty() {
            at += c.text(at, base, g.name, label, T3, 1.0) + inner;
        }
        let ink = if g.name == "FG" { T2 } else { T1 };
        at += c.text(at, base, &g.value, if g.big { big } else { figure }, ink, 1.0);
        if !g.unit.is_empty() {
            c.text(at + inner, base, g.unit, label, T3, 1.0);
        }
        x += width + 2.0 * gap;
    }
    (c.w, c.h, c.finish())
}
