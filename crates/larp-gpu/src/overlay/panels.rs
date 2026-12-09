//! How the F9 strip looks, from the settings menu (live) or the start (`LARP_PANEL_*`, set by
//! `T2sDaddy run` from the menu's file, `menu_style.ini`): where it sits (one of nine anchors, and
//! an offset from it), how large it is, which figures it shows and in which order
//! (`panel_items`), its background (`panel_bg`, `panel_bg_opacity`) and its text's colour
//! (`panel_text`). The keys and values are the launcher's too (its `contrat-menu.md`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// A figure the strip can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The title's frame rate.
    Fps,
    /// The rate shown with frame generation (only while it runs).
    Fg,
    /// The frame time.
    Ms,
    /// The 1 % low.
    Low1,
    /// How busy the card is.
    Gpu,
    /// The card's draw.
    Watts,
    /// The card's memory in use and its budget.
    Vram,
    /// The card's temperature.
    GpuTemp,
    /// The game process's share of the processor.
    Cpu,
    /// The game process's memory (its working set).
    Ram,
    /// The local time.
    Clock,
    /// The time played since the player got in the world.
    Session,
}

/// Every figure by its name in the menu's file, in the menu's order.
pub const ITEMS: [(Item, &str); 12] = [
    (Item::Fps, "fps"),
    (Item::Fg, "fg"),
    (Item::Ms, "ms"),
    (Item::Low1, "low1"),
    (Item::Gpu, "gpu"),
    (Item::Watts, "watts"),
    (Item::Vram, "vram"),
    (Item::GpuTemp, "gpu_temp"),
    (Item::Cpu, "cpu"),
    (Item::Ram, "ram"),
    (Item::Clock, "clock"),
    (Item::Session, "session"),
];

/// The figures shown when the file names none: the strip as it always was.
pub const DEFAULT_ITEMS: [Item; 7] = [Item::Fps, Item::Fg, Item::Ms, Item::Low1, Item::Gpu, Item::Watts, Item::Vram];

impl Item {
    /// Its name in the menu's file.
    pub fn name(self) -> &'static str {
        ITEMS.iter().find(|(i, _)| *i == self).map_or("", |(_, n)| n)
    }

    /// The figure a name in the menu's file stands for.
    pub fn of(name: &str) -> Option<Item> {
        let n = name.trim().to_ascii_lowercase();
        ITEMS.iter().find(|(_, k)| *k == n).map(|(i, _)| *i)
    }
}

/// The figures a value of `panel_items` names, in its order, each once; [`DEFAULT_ITEMS`] when it
/// names none (unknown names are passed over).
pub fn items_of(value: &str) -> Vec<Item> {
    let mut out = Vec::new();
    for item in value.split(',').filter_map(Item::of) {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    if out.is_empty() { DEFAULT_ITEMS.to_vec() } else { out }
}

/// `items` as `panel_items` keeps them.
pub fn items_text(items: &[Item]) -> String {
    items.iter().map(|i| i.name()).collect::<Vec<_>>().join(",")
}

/// The figures shown, in their order (`None`: not read yet).
static ITEMS_SHOWN: Mutex<Option<Vec<Item>>> = Mutex::new(None);

/// The figures the strip shows, in their order.
pub fn items() -> Vec<Item> {
    let mut held = ITEMS_SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(|| var("panel_items").map_or_else(|| DEFAULT_ITEMS.to_vec(), |v| items_of(&v))).clone()
}

/// A colour as the menu's file has it (`#RRGGBB`, the `#` and the case optional).
pub fn colour_of(value: &str) -> Option<[u8; 3]> {
    let v = value.trim();
    let v = v.strip_prefix('#').unwrap_or(v);
    if v.len() != 6 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// A colour as the menu's file keeps it: `#rrggbb`.
pub fn colour_text(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// The palette the menu and the launcher offer, by the message key of each name.
pub const PALETTE: [(&str, [u8; 3]); 12] = [
    ("look.palette.white", [0xf2, 0xf3, 0xf5]),
    ("look.palette.grey", [0x9a, 0xa0, 0xa6]),
    ("look.palette.black", [0x0b, 0x0b, 0x0c]),
    ("look.palette.dark_grey", [0x16, 0x18, 0x1d]),
    ("look.palette.pink", [0xff, 0x3d, 0x8b]),
    ("look.palette.red", [0xf0, 0x5d, 0x5e]),
    ("look.palette.orange", [0xff, 0x8a, 0x3d]),
    ("look.palette.yellow", [0xe8, 0xb5, 0x4a]),
    ("look.palette.green", [0x4c, 0xc3, 0x8a]),
    ("look.palette.cyan", [0x3d, 0xd6, 0xe8]),
    ("look.palette.blue", [0x4c, 0x8d, 0xff]),
    ("look.palette.violet", [0xa9, 0x70, 0xff]),
];

/// The background's colour by default (`#16181d`), its strength (85 %) and the text's (`#f2f3f5`).
pub const DEFAULT_BG: [u8; 3] = [0x16, 0x18, 0x1d];
pub const DEFAULT_BG_OPACITY: u8 = 85;
pub const DEFAULT_TEXT: [u8; 3] = [0xf2, 0xf3, 0xf5];

/// A colour kept in an atomic: `0x00RRGGBB`, [`NO_BG`] for no background, [`UNREAD`] until read.
const NO_BG: u32 = 0x0100_0000;
const UNREAD: u32 = u32::MAX;
static BG: AtomicU32 = AtomicU32::new(UNREAD);
static TEXT: AtomicU32 = AtomicU32::new(UNREAD);
/// The background's strength in percent (`u8::MAX` unread).
static BG_OPACITY: AtomicU8 = AtomicU8::new(u8::MAX);

fn packed(rgb: [u8; 3]) -> u32 {
    u32::from(rgb[0]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[2])
}

fn unpacked(v: u32) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// A value of `panel_bg`: `none` (no background) or a colour; the default for anything else.
pub fn bg_of(value: &str) -> Option<[u8; 3]> {
    if value.trim().eq_ignore_ascii_case("none") { None } else { Some(colour_of(value).unwrap_or(DEFAULT_BG)) }
}

/// A value of `panel_bg_opacity`: 0 to 100 (a `%` after it read too); the default for anything else.
pub fn bg_opacity_of(value: &str) -> u8 {
    let v = value.trim();
    v.strip_suffix('%').unwrap_or(v).trim().parse::<u32>().map_or(DEFAULT_BG_OPACITY, |p| p.min(100) as u8)
}

/// The strip's background: its colour, or none.
pub fn bg() -> Option<[u8; 3]> {
    let mut v = BG.load(Ordering::Relaxed);
    if v == UNREAD {
        v = match var("panel_bg").map_or(Some(DEFAULT_BG), |s| bg_of(&s)) {
            Some(rgb) => packed(rgb),
            None => NO_BG,
        };
        BG.store(v, Ordering::Relaxed);
    }
    (v != NO_BG).then(|| unpacked(v))
}

/// How solid the strip's background is, 0 to 100.
pub fn bg_opacity() -> u8 {
    let mut p = BG_OPACITY.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var("panel_bg_opacity").map_or(DEFAULT_BG_OPACITY, |v| bg_opacity_of(&v));
        BG_OPACITY.store(p, Ordering::Relaxed);
    }
    p
}

/// The strip's text colour.
pub fn text() -> [u8; 3] {
    let mut v = TEXT.load(Ordering::Relaxed);
    if v == UNREAD {
        v = packed(var("panel_text").and_then(|s| colour_of(&s)).unwrap_or(DEFAULT_TEXT));
        TEXT.store(v, Ordering::Relaxed);
    }
    unpacked(v)
}

/// The figures, background and text of the strip as the menu's file keeps them, a value each,
/// written the one way (`#rrggbb`, figures by their names): none for a value that is not one of
/// the key's, or a key that is not one of these.
pub fn clean(key: &str, value: &str) -> Option<String> {
    match key {
        "panel_items" => {
            let names: Vec<&str> = value.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
            names.iter().all(|n| Item::of(n).is_some()).then(|| items_text(&items_of(value))).filter(|_| !names.is_empty())
        }
        "panel_bg" if value.trim().eq_ignore_ascii_case("none") => Some("none".to_owned()),
        "panel_bg" | "panel_text" => colour_of(value).map(colour_text),
        "panel_bg_opacity" => {
            let v = value.trim();
            v.strip_suffix('%').unwrap_or(v).trim().parse::<u32>().ok().filter(|p| *p <= 100).map(|p| p.to_string())
        }
        _ => None,
    }
}

fn var(key: &str) -> Option<String> {
    std::env::var(format!("LARP_{}", key.to_ascii_uppercase())).ok().filter(|v| !v.trim().is_empty())
}

/// The places the panels can sit at, by their values in the menu's file (`panel_corner`), in the
/// menu's order: the screen read line by line. The index of each is its row (top, middle, bottom)
/// times three plus its column (left, centre, right). The first is the default.
pub const ANCHORS: [&str; 9] = [
    "top-left",
    "top-center",
    "top-right",
    "middle-left",
    "center",
    "middle-right",
    "bottom-left",
    "bottom-center",
    "bottom-right",
];

/// The anchor a value names, as an index into [`ANCHORS`]: one of them in any case, with `_` for
/// `-` or "centre" for "center", or an older spelling (`right`, the top right corner as the
/// corner's row once had it); none for anything else.
pub fn anchor_of(value: &str) -> Option<usize> {
    let v = value.trim().to_ascii_lowercase().replace('_', "-").replace("centre", "center");
    if let Some(i) = ANCHORS.iter().position(|a| *a == v) {
        return Some(i);
    }
    Some(match v.as_str() {
        "left" => 0,
        "top" => 1,
        "right" => 2,
        "center-left" => 3,
        "middle" | "middle-center" | "center-center" => 4,
        "center-right" => 5,
        "bottom" => 7,
        _ => return None,
    })
}

/// The anchor, an index into [`ANCHORS`] (`u8::MAX` unread).
static CORNER: AtomicU8 = AtomicU8::new(u8::MAX);

/// The anchor: its column (0 left, 1 centre, 2 right) and its row (0 top, 1 middle, 2 bottom).
pub fn anchor() -> (u8, u8) {
    let mut c = CORNER.load(Ordering::Relaxed);
    if c == u8::MAX {
        c = var("panel_corner").and_then(|v| anchor_of(&v)).unwrap_or(0) as u8;
        CORNER.store(c, Ordering::Relaxed);
    }
    (c % 3, c / 3)
}

/// The offsets' keys in the menu's file, across then down.
pub const OFFSET_KEYS: [&str; 2] = ["panel_x", "panel_y"];
/// The furthest an offset goes from its anchor, in pixels of a 1080-row output: more than any
/// output's width asks; [`place`] keeps the panel on the output whatever the offset.
pub const OFFSET_MOST: i32 = 4000;
const NO_OFFSET_READ: i32 = i32::MIN;
/// The offsets from the anchor, across (to the right) and down, in pixels of a 1080-row output
/// ([`NO_OFFSET_READ`] unread).
static OFFSETS: [AtomicI32; 2] = [const { AtomicI32::new(NO_OFFSET_READ) }; 2];

/// An offset as the menu's file or the environment has it (`-24`, `+8`, `12px`), within
/// [`OFFSET_MOST`]; 0 for anything else.
pub fn offset_of(value: &str) -> i32 {
    let v = value.trim();
    let v = v.strip_suffix("px").unwrap_or(v).trim();
    let v = v.strip_prefix('+').unwrap_or(v);
    v.parse::<i64>().map_or(0, |n| n.clamp(-i64::from(OFFSET_MOST), i64::from(OFFSET_MOST)) as i32)
}

/// The offset from the anchor: across (to the right) and down, in pixels of a 1080-row output.
pub fn offset() -> (i32, i32) {
    let read = |i: usize| {
        let o = OFFSETS[i].load(Ordering::Relaxed);
        if o != NO_OFFSET_READ {
            return o;
        }
        let o = var(OFFSET_KEYS[i]).map_or(0, |v| offset_of(&v));
        OFFSETS[i].store(o, Ordering::Relaxed);
        o
    };
    (read(0), read(1))
}

/// The panels' size and their letters' size, in percent (`u8::MAX` unread).
static SCALE: AtomicU8 = AtomicU8::new(u8::MAX);

/// The sizes the small panel takes, in percent: [`SCALE_LEAST`] to [`SCALE_MOST`], every
/// [`SCALE_STEP`].
pub const SCALE_LEAST: u32 = 50;
pub const SCALE_MOST: u32 = 200;
pub const SCALE_STEP: u32 = 10;

/// A size as the menu's file or the environment has it (`150`, `150%`), within the sizes taken and
/// on their steps (the nearest); 100 for anything else.
pub fn scale_of(value: &str) -> u32 {
    let v = value.trim();
    let v = v.strip_suffix('%').unwrap_or(v).trim();
    v.parse::<u32>().map_or(100, |p| {
        let p = p.clamp(SCALE_LEAST, SCALE_MOST);
        (p + SCALE_STEP / 2) / SCALE_STEP * SCALE_STEP
    })
}

/// How much larger (or smaller) the panels are drawn than their own size.
pub fn scale() -> f32 {
    let mut p = SCALE.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var("panel_scale").map_or(100, |v| scale_of(&v)) as u8;
        SCALE.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
}

/// Sets an option of the panels by its key in the menu's file, at once.
/// False if the key is not one of theirs.
pub fn set(key: &str, value: &str) -> bool {
    match key {
        "panel_corner" => CORNER.store(anchor_of(value).unwrap_or(0) as u8, Ordering::Relaxed),
        "panel_x" => OFFSETS[0].store(offset_of(value), Ordering::Relaxed),
        "panel_y" => OFFSETS[1].store(offset_of(value), Ordering::Relaxed),
        "panel_scale" => SCALE.store(scale_of(value) as u8, Ordering::Relaxed),
        "panel_items" => *ITEMS_SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(items_of(value)),
        "panel_bg" => BG.store(bg_of(value).map_or(NO_BG, packed), Ordering::Relaxed),
        "panel_bg_opacity" => BG_OPACITY.store(bg_opacity_of(value), Ordering::Relaxed),
        "panel_text" => TEXT.store(packed(colour_of(value).unwrap_or(DEFAULT_TEXT)), Ordering::Relaxed),
        _ => return false,
    }
    true
}

/// The value `T2sDaddy run` puts in the environment (`LARP_` and the key in capitals) for a value
/// of the strip's place, size, figures or colours in the menu's file, as the strip reads it back:
/// none for the default, or for a key that is not one of these.
pub fn start_value(key: &str, value: &str) -> Option<String> {
    match key {
        "panel_corner" => anchor_of(value).filter(|&i| i != 0).map(|i| ANCHORS[i].to_owned()),
        "panel_x" | "panel_y" => Some(offset_of(value)).filter(|&o| o != 0).map(|o| o.to_string()),
        "panel_scale" => Some(scale_of(value)).filter(|&p| p != 100).map(|p| p.to_string()),
        "panel_items" => Some(items_of(value)).filter(|i| i[..] != DEFAULT_ITEMS[..]).map(|i| items_text(&i)),
        "panel_bg" => match bg_of(value) {
            None => Some("none".to_owned()),
            Some(rgb) => (rgb != DEFAULT_BG).then(|| colour_text(rgb)),
        },
        "panel_bg_opacity" => Some(bg_opacity_of(value)).filter(|&p| p != DEFAULT_BG_OPACITY).map(|p| p.to_string()),
        "panel_text" => colour_of(value).filter(|&c| c != DEFAULT_TEXT).map(colour_text),
        _ => None,
    }
}

/// Between a painted panel and the output's edges it is against: 14 rows of a 941-row output.
pub(crate) fn margin(height: u32) -> u32 {
    (14 * height).div_ceil(941)
}

/// The last box placed, its output (16 bits each: `w`, `h`, `width`, `height`, high to low) and
/// its margin, for the offsets the menu offers ([`offset_limits`]); 0 before any.
static PLACED: AtomicU64 = AtomicU64::new(0);
static PLACED_MARGIN: AtomicU32 = AtomicU32::new(0);

/// Where a box `(w, h)` goes in an output `(width, height)`: at the anchor, `margin` from the
/// edges it is against (none for a centred side), moved by the offset, which is in pixels of a
/// 1080-row output and so scaled to the output's rows, and kept wholly on the output (at its top
/// left if it is larger).
pub(crate) fn place(size: (u32, u32), output: (u32, u32), margin: u32) -> (u32, u32) {
    let sixteen = |v: u32| u64::from(v.min(u32::from(u16::MAX)));
    PLACED.store(sixteen(size.0) << 48 | sixteen(size.1) << 32 | sixteen(output.0) << 16 | sixteen(output.1), Ordering::Relaxed);
    PLACED_MARGIN.store(margin, Ordering::Relaxed);
    position(anchor(), offset(), size, output, margin)
}

/// Pixels of an output `height` rows high for one of a 1080-row output.
fn unit(height: u32) -> f64 {
    f64::from(height) / 1080.0
}

/// Where the anchor puts a side `size` long on an output side `length` long, before the offset:
/// `at` 0 against its start, 1 in its middle, 2 against its end; and the room there is (the
/// side's length less the box's).
fn base(at: u8, size: u32, length: u32, margin: u32) -> (i64, i64) {
    let room = length.saturating_sub(size);
    let base = match at {
        0 => margin.min(room),
        1 => room / 2,
        _ => room.saturating_sub(margin),
    };
    (i64::from(base), i64::from(room))
}

/// [`place`] for the anchor `(column, row)` and the offset `(dx, dy)`.
pub fn position((column, row): (u8, u8), (dx, dy): (i32, i32), (w, h): (u32, u32), (width, height): (u32, u32), margin: u32) -> (u32, u32) {
    let k = unit(height);
    let along = |at: u8, d: i32, size: u32, length: u32| {
        let (base, room) = base(at, size, length, margin);
        (base + (f64::from(d) * k).round() as i64).clamp(0, room) as u32
    };
    (along(column, dx, w, width), along(row, dy, h, height))
}

/// The offsets that keep a box `(w, h)` wholly on an output `(width, height)` from the anchor
/// `(column, row)`: across, then down, each its least and its most, in pixels of a 1080-row output.
pub fn limits((column, row): (u8, u8), (w, h): (u32, u32), (width, height): (u32, u32), margin: u32) -> [(i32, i32); 2] {
    let k = unit(height.max(1));
    let along = |at: u8, size: u32, length: u32| {
        let (base, room) = base(at, size, length, margin);
        // [`position`] rounds the offset's pixels (a half away from zero): the furthest offsets
        // whose rounded pixels stay within `-base` and `room - base`.
        let least = ((-(base as f64) - 0.5) / k).floor() as i64 + 1;
        let most = (((room - base) as f64 + 0.5) / k).ceil() as i64 - 1;
        let most_of = i64::from(OFFSET_MOST);
        (least.clamp(-most_of, most_of) as i32, most.clamp(-most_of, most_of) as i32)
    };
    [along(column, w, width), along(row, h, height)]
}

/// [`limits`] for the panel placed last, on its output, from the anchor in place now; none
/// before a panel was placed.
pub fn offset_limits() -> Option<[(i32, i32); 2]> {
    let placed = PLACED.load(Ordering::Relaxed);
    if placed == 0 {
        return None;
    }
    let part = |shift: u32| ((placed >> shift) & 0xFFFF) as u32;
    let (size, output) = ((part(48), part(32)), (part(16), part(0)));
    (output.1 > 0).then(|| limits(anchor(), size, output, PLACED_MARGIN.load(Ordering::Relaxed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every anchor by its own name and the spellings the corner's row had or that are likely.
    #[test]
    fn anchors_are_read_by_their_names_and_the_older_ones() {
        for (i, a) in ANCHORS.iter().enumerate() {
            assert_eq!(anchor_of(a), Some(i), "{a}");
            assert_eq!(anchor_of(&a.to_uppercase()), Some(i), "{a}");
        }
        assert_eq!(anchor_of(" top-right "), Some(2));
        assert_eq!(anchor_of("right"), Some(2), "the corner row's older spelling");
        assert_eq!(anchor_of("top_centre"), Some(1));
        assert_eq!(anchor_of("bottom-centre"), Some(7));
        assert_eq!(anchor_of("centre"), Some(4));
        assert_eq!(anchor_of("middle"), Some(4));
        assert_eq!(anchor_of("sideways"), None);
        assert_eq!(anchor_of(""), None);
    }

    #[test]
    fn offsets_are_read_with_a_sign_or_a_unit_and_kept_within_reach() {
        assert_eq!(offset_of("-24"), -24);
        assert_eq!(offset_of("+8"), 8);
        assert_eq!(offset_of(" 12px "), 12);
        assert_eq!(offset_of("12 px"), 12);
        assert_eq!(offset_of("0"), 0);
        assert_eq!(offset_of("nine"), 0);
        assert_eq!(offset_of("1.5"), 0);
        assert_eq!(offset_of("99999"), OFFSET_MOST);
        assert_eq!(offset_of("-99999999999"), -OFFSET_MOST);
    }

    #[test]
    fn sizes_go_from_half_to_twice_in_steps_of_a_tenth() {
        assert_eq!(scale_of("150"), 150);
        assert_eq!(scale_of("150%"), 150);
        assert_eq!(scale_of("200"), 200);
        assert_eq!(scale_of("250"), 200);
        assert_eq!(scale_of("10"), 50);
        assert_eq!(scale_of("124"), 120);
        assert_eq!(scale_of("125"), 130);
        assert_eq!(scale_of("big"), 100);
    }

    #[test]
    fn the_start_values_are_what_the_panels_read_back() {
        for (i, a) in ANCHORS.iter().enumerate() {
            let put = start_value("panel_corner", a);
            assert_eq!(put.is_none(), i == 0, "{a}: the default is not put");
            assert_eq!(anchor_of(put.as_deref().unwrap_or("top-left")), Some(i));
        }
        assert_eq!(start_value("panel_corner", "right").as_deref(), Some("top-right"));
        assert_eq!(start_value("panel_corner", "nowhere"), None);
        assert_eq!(start_value("panel_x", "-120").as_deref(), Some("-120"));
        assert_eq!(start_value("panel_y", "+0"), None);
        assert_eq!(start_value("panel_scale", "150").as_deref(), Some("150"));
        assert_eq!(start_value("panel_scale", "100"), None);
        assert_eq!(start_value("panel_scale", "500").as_deref(), Some("200"));
        assert_eq!(start_value("panel_opacity", "25"), None, "not one of the strip's");
    }

    /// The four corners stand where the corner's row put them; the middles are centred; an offset
    /// moves the box by its pixels scaled to the output's rows.
    #[test]
    fn a_box_goes_to_its_anchor_then_by_its_offset() {
        let (size, out, m) = ((300, 40), (1920, 1080), 16);
        let at = |i: usize, off: (i32, i32)| position(((i % 3) as u8, (i / 3) as u8), off, size, out, m);
        assert_eq!(at(0, (0, 0)), (16, 16));
        assert_eq!(at(1, (0, 0)), (810, 16));
        assert_eq!(at(2, (0, 0)), (1920 - 300 - 16, 16));
        assert_eq!(at(3, (0, 0)), (16, 520));
        assert_eq!(at(4, (0, 0)), (810, 520));
        assert_eq!(at(5, (0, 0)), (1604, 520));
        assert_eq!(at(6, (0, 0)), (16, 1080 - 40 - 16));
        assert_eq!(at(7, (0, 0)), (810, 1024));
        assert_eq!(at(8, (0, 0)), (1604, 1024));
        assert_eq!(at(1, (100, 40)), (910, 56));
        assert_eq!(at(8, (-200, -24)), (1404, 1000));
        // At 4K an offset is twice the pixels.
        let big = position((1, 0), (100, 40), (600, 80), (3840, 2160), 32);
        assert_eq!(big, ((3840 - 600) / 2 + 200, 32 + 80));
    }

    /// However far the offset goes, the box stays wholly on the output.
    #[test]
    fn a_box_is_kept_on_the_output() {
        let (size, out, m) = ((300, 40), (1920, 1080), 16);
        for i in 0..9u8 {
            for off in [(OFFSET_MOST, OFFSET_MOST), (-OFFSET_MOST, -OFFSET_MOST), (OFFSET_MOST, -OFFSET_MOST), (-5000, 5000)] {
                let (x, y) = position((i % 3, i / 3), off, size, out, m);
                assert!(x + 300 <= 1920 && y + 40 <= 1080, "{i} {off:?}: {x}, {y}");
            }
        }
        assert_eq!(position((2, 2), (OFFSET_MOST, OFFSET_MOST), size, out, m), (1620, 1040));
        assert_eq!(position((0, 0), (-OFFSET_MOST, -OFFSET_MOST), size, out, m), (0, 0));
        // A box larger than the output: at its top left.
        assert_eq!(position((2, 2), (50, 50), (2000, 1200), out, m), (0, 0));
    }

    /// The limits are the offsets that reach the output's edges: one more pixel would be clamped.
    #[test]
    fn the_limits_reach_the_edges_and_no_further() {
        let (size, out, m) = ((300, 40), (2560, 1440), 21);
        for i in 0..9u8 {
            let anchor = (i % 3, i / 3);
            let [(x0, x1), (y0, y1)] = limits(anchor, size, out, m);
            assert!(x0 <= 0 && 0 <= x1 && y0 <= 0 && 0 <= y1, "{i}: the anchor itself is within");
            let free = |x: i32, y: i32| {
                let k = 1440.0 / 1080.0;
                let (bx, by) = position(anchor, (0, 0), size, out, m);
                (i64::from(bx) + (f64::from(x) * k).round() as i64, i64::from(by) + (f64::from(y) * k).round() as i64)
            };
            // At the limits the box is still where the offset asks, wholly on the output.
            let (lx, ty) = free(x0, y0);
            let (rx, by) = free(x1, y1);
            assert!(lx >= 0 && ty >= 0 && rx + 300 <= 2560 && by + 40 <= 1440, "{i}");
            // A step past them would go off it.
            let (lx, ty) = free(x0 - 1, y0 - 1);
            let (rx, by) = free(x1 + 1, y1 + 1);
            assert!(lx < 0 && ty < 0 && rx + 300 > 2560 && by + 40 > 1440, "{i}");
        }
        // From the top left at 1080p the box goes 16 pixels left and up, and to the far edges.
        assert_eq!(limits((0, 0), (300, 40), (1920, 1080), 16), [(-16, 1604), (-16, 1024)]);
    }

    /// The figures are read by their names, in their order, each once; none known: the default.
    #[test]
    fn the_figures_are_read_in_their_order() {
        assert_eq!(items_of("fps,cpu, RAM ,clock,fps,bogus"), [Item::Fps, Item::Cpu, Item::Ram, Item::Clock]);
        assert_eq!(items_of(""), DEFAULT_ITEMS);
        assert_eq!(items_of("nothing"), DEFAULT_ITEMS);
        assert_eq!(items_text(&DEFAULT_ITEMS), "fps,fg,ms,low1,gpu,watts,vram");
        for (item, name) in ITEMS {
            assert_eq!(Item::of(name), Some(item));
            assert_eq!(item.name(), name);
        }
        assert_eq!(start_value("panel_items", "fps,fg,ms,low1,gpu,watts,vram"), None, "the default is not put");
        assert_eq!(start_value("panel_items", "session,fps").as_deref(), Some("session,fps"));
    }

    /// The colours are `#RRGGBB` (the `#` and the case optional), the background may be `none`,
    /// its strength 0 to 100; anything else is the default.
    #[test]
    fn the_colours_and_the_strength_are_read_as_the_contract_says() {
        assert_eq!(colour_of("#FF3D8B"), Some([0xff, 0x3d, 0x8b]));
        assert_eq!(colour_of("ff3d8b"), Some([0xff, 0x3d, 0x8b]));
        assert_eq!(colour_of("#ff3d8"), None);
        assert_eq!(colour_of("pink"), None);
        assert_eq!(colour_text([0xff, 0x3d, 0x8b]), "#ff3d8b");
        assert_eq!(bg_of("none"), None);
        assert_eq!(bg_of(" NONE "), None);
        assert_eq!(bg_of("#000000"), Some([0, 0, 0]));
        assert_eq!(bg_of("purple"), Some(DEFAULT_BG));
        assert_eq!(bg_opacity_of("40"), 40);
        assert_eq!(bg_opacity_of("40 %"), 40);
        assert_eq!(bg_opacity_of("150"), 100);
        assert_eq!(bg_opacity_of("half"), DEFAULT_BG_OPACITY);
        assert_eq!(start_value("panel_bg", "#16181D"), None);
        assert_eq!(start_value("panel_bg", "none").as_deref(), Some("none"));
        assert_eq!(start_value("panel_bg_opacity", "85"), None);
        assert_eq!(start_value("panel_bg_opacity", "0").as_deref(), Some("0"));
        assert_eq!(start_value("panel_text", "#F2F3F5"), None);
        assert_eq!(start_value("panel_text", "#FF3D8B").as_deref(), Some("#ff3d8b"));
        assert_eq!(clean("panel_items", "fps, cpu"), Some("fps,cpu".to_owned()));
        assert_eq!(clean("panel_items", "fps,bogus"), None);
        assert_eq!(clean("panel_bg", "None"), Some("none".to_owned()));
        assert_eq!(clean("panel_text", "none"), None);
        assert_eq!(clean("panel_bg_opacity", "101"), None);
        // The palette's colours are the contract's, each once.
        let mut seen: Vec<[u8; 3]> = PALETTE.iter().map(|p| p.1).collect();
        seen.dedup();
        assert_eq!(seen.len(), 12);
        assert!(seen.contains(&DEFAULT_BG) && seen.contains(&DEFAULT_TEXT));
    }

    /// A list with no figure (empty, blanks, unknown names) still shows the rate.
    #[test]
    fn an_empty_list_of_figures_keeps_the_rate() {
        for value in ["", " , ", "nothing", ",,"] {
            assert!(items_of(value).contains(&Item::Fps), "{value:?}");
        }
    }
}
