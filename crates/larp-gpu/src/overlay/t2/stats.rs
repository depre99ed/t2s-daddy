//! The F9 strip in the look: one line in a corner, its figures in the order the menu set
//! (`super::super::panels::items`): the frame rate large, then any of the frame-generated rate, the
//! frame time, the 1 % low, how busy the card is, its draw, its memory and temperature, the game's
//! share of the processor and its memory, the local time and the time played. Each is a figure in
//! the text's colour between its name and unit in a fainter one, on the background the menu chose
//! (or none). Only what the layer already counts and cheap queries, all taken off the present.

use super::canvas::Canvas;
use super::text::{self, Style, Weight};
use super::tokens::*;
use crate::overlay::panels::{self, Item};

/// The figures of one painting; a figure that is not known (or not asked for) is left out.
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
    /// The card's temperature, °C.
    pub gpu_temp: Option<f32>,
    /// The game's share of the processor, percent.
    pub cpu: Option<f32>,
    /// The game's memory in the PC's RAM, bytes.
    pub ram: Option<u64>,
    /// The local time, `HH:MM`.
    pub clock: Option<String>,
    /// The time played, as shown (`12 min`, `1 h 05`).
    pub session: Option<String>,
}

/// How the strip is drawn: its figures in their order, its background (colour and strength 0 to
/// 1, or none) and its text's colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    pub items: Vec<Item>,
    pub bg: Option<(Rgb, f32)>,
    pub text: Rgb,
}

impl Look {
    /// As the menu (or the start) set it now.
    pub(crate) fn now() -> Look {
        Look {
            items: panels::items(),
            bg: panels::bg().map(|c| (c, f32::from(panels::bg_opacity()) / 100.0)),
            text: panels::text(),
        }
    }
}

impl Default for Look {
    fn default() -> Look {
        Look {
            items: panels::DEFAULT_ITEMS.to_vec(),
            bg: Some((panels::DEFAULT_BG, f32::from(panels::DEFAULT_BG_OPACITY) / 100.0)),
            text: panels::DEFAULT_TEXT,
        }
    }
}

/// One figure: its name before it, itself, its unit after it.
struct Group {
    name: &'static str,
    value: String,
    unit: &'static str,
    big: bool,
    /// The frame-generated rate: in the fainter text colour.
    soft: bool,
}

fn group(name: &'static str, value: String, unit: &'static str) -> Group {
    Group { name, value, unit, big: false, soft: false }
}

/// The groups `f` gives for the items of `look`, in their order.
fn groups(f: &Figures, look: &Look) -> Vec<Group> {
    let gb = |b: u64| b as f64 / f64::from(1u32 << 30);
    let mut out = Vec::new();
    for item in &look.items {
        let g = match item {
            Item::Fps => Some(Group { name: "", value: format!("{:.0}", f.fps), unit: "fps", big: true, soft: false }),
            Item::Fg => f.generated.map(|(_, shown)| Group { soft: true, ..group("FG", format!("{shown:.0}"), "") }),
            Item::Ms => Some(group("", format!("{:.1}", f.frame_ms), "ms")),
            Item::Low1 => f.low1.map(|low| group("1% low", format!("{low:.0}"), "")),
            Item::Gpu => f.busy.map(|busy| group("GPU", format!("{busy:.0}"), "%")),
            Item::Watts => f.watts.map(|w| group("", format!("{w:.0}"), "W")),
            Item::Vram => f.vram.map(|(used, budget)| group("VRAM", format!("{:.1}/{:.1}", gb(used), gb(budget)), "GB")),
            Item::GpuTemp => f.gpu_temp.map(|t| group("", format!("{t:.0}"), "°C")),
            Item::Cpu => f.cpu.map(|c| group("CPU", format!("{c:.0}"), "%")),
            Item::Ram => f.ram.map(|b| group("RAM", format!("{:.1}", gb(b)), "GB")),
            Item::Clock => f.clock.clone().map(|c| group("", c, "")),
            Item::Session => f.session.clone().map(|s| group("Session", s, "")),
        };
        out.extend(g);
    }
    out
}

/// `a` of the way from `b` to `c`, a channel each.
fn mix(b: Rgb, c: Rgb, a: f32) -> Rgb {
    [0, 1, 2].map(|i| (f32::from(b[i]) + (f32::from(c[i]) - f32::from(b[i])) * a).round() as u8)
}

/// The strip for an output `height` rows high, at the panels' scale `scale`, as `look` has it.
pub(crate) fn paint(f: &Figures, look: &Look, height: u32, scale: f32) -> (u32, u32, Vec<[u8; 4]>) {
    let u = (height as f32 / 1080.0).max(0.5) * scale.clamp(0.5, 2.0);
    let figure = Style::new(13.0, Weight::SemiBold).tabular().at(u);
    let big = Style::new(16.0, Weight::SemiBold).tabular().at(u);
    let label = Style::new(11.0, Weight::Medium).at(u);
    let mut groups = groups(f, look);
    if groups.is_empty() {
        // (Every figure asked for is unknown now: the rate, rather than an empty strip.)
        groups.push(Group { name: "", value: format!("{:.0}", f.fps), unit: "fps", big: true, soft: false });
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
    // The text's colour for the figures; their names, units and the rules between them fainter,
    // towards the background (or towards black, with none).
    let ink = look.text;
    let under = look.bg.map_or([0, 0, 0], |(bg, _)| bg);
    let faint = mix(ink, under, 0.45);
    let soft = mix(ink, under, 0.25);
    // Over the game itself (no background, or a thin one), a dark edge under the letters keeps
    // them readable on a bright sky.
    let shadowed = look.bg.is_none_or(|(_, a)| a < 0.35);
    if let Some((bg, a)) = look.bg
        && a > 0.0
    {
        c.rounded(0.0, 0.0, w, h, 8.0 * u, bg, a);
        c.rounded_line(0.0, 0.0, w, h, 8.0 * u, u.round().max(1.0), WHITE, LINE * a.max(0.4));
    }
    let base = h / 2.0 + text::cap_height(13.0 * u) / 2.0;
    let write = |c: &mut Canvas, x: f32, t: &str, style: Style, colour: Rgb| -> f32 {
        if shadowed {
            let d = u.round().max(1.0);
            c.text(x + d, base + d, t, style, [0, 0, 0], 0.55);
        }
        c.text(x, base, t, style, colour, 1.0)
    };
    let mut x = pad;
    for (i, (g, width)) in groups.iter().zip(&widths).enumerate() {
        if i > 0 {
            c.rect(x - gap, h * 0.3, x - gap + u.round().max(1.0), h * 0.7, faint, 0.5);
        }
        let mut at = x;
        if !g.name.is_empty() {
            at += write(&mut c, at, g.name, label, faint) + inner;
        }
        at += write(&mut c, at, &g.value, if g.big { big } else { figure }, if g.soft { soft } else { ink });
        if !g.unit.is_empty() {
            write(&mut c, at + inner, g.unit, label, faint);
        }
        x += width + 2.0 * gap;
    }
    (c.w, c.h, c.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Figures {
        Figures {
            fps: 41.0,
            frame_ms: 24.4,
            low1: Some(33.0),
            generated: Some((2, 82.0)),
            busy: Some(97.0),
            watts: Some(182.0),
            vram: Some((9_900_000_000, 11_800_000_000)),
            gpu_temp: Some(64.0),
            cpu: Some(23.0),
            ram: Some(11_200_000_000),
            clock: Some("21:37".into()),
            session: Some("1 h 05".into()),
        }
    }

    /// Each item asked for makes a group, in the order asked; an unknown figure is left out.
    #[test]
    fn the_groups_follow_the_items_order() {
        let look = Look { items: vec![Item::Clock, Item::Fps, Item::Session, Item::Cpu], ..Look::default() };
        let names: Vec<String> = groups(&all(), &look).iter().map(|g| g.value.clone()).collect();
        assert_eq!(names, ["21:37", "41", "1 h 05", "23"]);
        let none = Figures { cpu: None, ..all() };
        assert_eq!(groups(&none, &look).len(), 3);
        // The default strip is the one it always was.
        assert_eq!(groups(&all(), &Look::default()).len(), 7);
    }

    /// No background: the strip's pixels outside the letters are see-through; a solid one covers
    /// it all; more items, a wider strip.
    #[test]
    fn the_background_and_the_items_show_in_the_picture() {
        let every = Look { items: panels::ITEMS.iter().map(|i| i.0).collect(), bg: None, text: [0xff, 0x3d, 0x8b] };
        let (w, h, px) = paint(&all(), &every, 1080, 1.0);
        assert!(px.iter().any(|p| p[3] == 0), "see-through between the letters");
        assert!(px.iter().any(|p| p[3] > 200 && p[0] > 200 && p[1] < 120), "pink letters");
        let (w7, _, solid) = paint(&all(), &Look::default(), 1080, 1.0);
        assert!(w > w7, "more figures, wider: {w} against {w7}");
        let middle = solid[(17 * w7 + 2) as usize];
        assert!(middle[3] >= 200, "the default background is 85 % solid: {middle:?}");
        assert_eq!(h, 34);
    }
}
