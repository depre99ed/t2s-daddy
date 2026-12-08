//! How the performance panels look, from the settings menu (live) or the
//! start (`LARP_PANEL_*`, set by `larp run` from the menu's file): where the
//! small and medium panels sit (one of nine anchors, and an offset from it),
//! how large the small one is, how dark the shade behind the panels is, and
//! which of their parts show.

use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// A part of the panels that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The frame time and the 1 % low after the rate (small).
    SmallDetail = 0,
}

/// Each part's start variable and key in the menu's file.
pub const PARTS: [(Part, &str); 1] = [(Part::SmallDetail, "panel_small_detail")];

const UNREAD: u32 = u32::MAX;
/// The hidden parts, a bit each ([`UNREAD`] until the start was read).
static HIDDEN: AtomicU32 = AtomicU32::new(UNREAD);
/// The anchor, an index into [`ANCHORS`] (`u8::MAX` unread).
static CORNER: AtomicU8 = AtomicU8::new(u8::MAX);
/// The shade's strength in percent (`u8::MAX` unread).
static OPACITY: AtomicU8 = AtomicU8::new(u8::MAX);
/// The background's colour, an index into [`COLOURS`] (`u8::MAX` unread).
static COLOUR: AtomicU8 = AtomicU8::new(u8::MAX);

/// The background's colours by their keys in the menu's file, black first (the default); each at
/// its corners (top left, top right, bottom left, bottom right): a little lighter at the top right.
pub const COLOURS: [(&str, [[f32; 3]; 4]); 10] = [
    ("black", [[0.0, 0.0, 0.0], [22.0, 22.0, 26.0], [0.0, 0.0, 0.0], [8.0, 8.0, 10.0]]),
    ("plum", [[90.0, 46.0, 99.0], [146.0, 77.0, 138.0], [69.0, 36.0, 86.0], [91.0, 37.0, 101.0]]),
    ("graphite", [[38.0, 40.0, 44.0], [62.0, 65.0, 70.0], [30.0, 32.0, 35.0], [44.0, 46.0, 50.0]]),
    ("navy", [[14.0, 24.0, 58.0], [32.0, 52.0, 104.0], [10.0, 18.0, 44.0], [18.0, 30.0, 70.0]]),
    ("petrol", [[8.0, 50.0, 60.0], [18.0, 88.0, 100.0], [6.0, 38.0, 46.0], [10.0, 58.0, 68.0]]),
    ("forest", [[16.0, 52.0, 30.0], [34.0, 90.0, 52.0], [12.0, 40.0, 22.0], [20.0, 58.0, 34.0]]),
    ("wine", [[76.0, 14.0, 30.0], [124.0, 30.0, 52.0], [58.0, 10.0, 22.0], [86.0, 18.0, 34.0]]),
    ("violet", [[52.0, 26.0, 96.0], [90.0, 52.0, 150.0], [40.0, 18.0, 76.0], [60.0, 30.0, 106.0]]),
    ("brown", [[64.0, 40.0, 22.0], [104.0, 70.0, 42.0], [50.0, 30.0, 16.0], [72.0, 46.0, 26.0]]),
    ("midnight", [[10.0, 12.0, 30.0], [26.0, 30.0, 64.0], [6.0, 8.0, 22.0], [14.0, 16.0, 38.0]]),
];

/// The background's colour at its corners.
pub fn background() -> [[f32; 3]; 4] {
    let mut i = COLOUR.load(Ordering::Relaxed);
    if i == u8::MAX {
        let wanted = var("panel_color").unwrap_or_default();
        i = COLOURS.iter().position(|c| c.0 == wanted.trim()).unwrap_or(0) as u8;
        COLOUR.store(i, Ordering::Relaxed);
    }
    COLOURS[usize::from(i).min(COLOURS.len() - 1)].1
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

fn opacity_of(value: &str) -> u8 {
    value.trim().parse::<u32>().map_or(50, |p| p.min(100) as u8)
}

fn off(value: &str) -> bool {
    matches!(value.trim(), "0" | "off" | "false")
}

fn hidden() -> u32 {
    let h = HIDDEN.load(Ordering::Acquire);
    if h != UNREAD {
        return h;
    }
    let read = PARTS.iter().fold(0, |acc, (part, key)| match var(key) {
        Some(v) if off(&v) => acc | 1 << *part as u32,
        _ => acc,
    });
    let _ = HIDDEN.compare_exchange(UNREAD, read, Ordering::AcqRel, Ordering::Acquire);
    HIDDEN.load(Ordering::Acquire)
}

/// Whether `part` shows.
pub fn shows(part: Part) -> bool {
    hidden() & 1 << part as u32 == 0
}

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

/// The shade's strength behind the panels, 0 to 1.
pub fn opacity() -> f32 {
    let mut p = OPACITY.load(Ordering::Relaxed);
    if p == u8::MAX {
        p = var("panel_opacity").map_or(50, |v| opacity_of(&v));
        OPACITY.store(p, Ordering::Relaxed);
    }
    f32::from(p) / 100.0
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
        "panel_opacity" => OPACITY.store(opacity_of(value), Ordering::Relaxed),
        "panel_scale" => SCALE.store(scale_of(value) as u8, Ordering::Relaxed),
        "panel_color" => COLOUR.store(COLOURS.iter().position(|c| c.0 == value.trim()).unwrap_or(0) as u8, Ordering::Relaxed),
        _ => {
            let Some(&(part, _)) = PARTS.iter().find(|(_, k)| *k == key) else { return false };
            let bit = 1 << part as u32;
            let now = hidden();
            let _ = HIDDEN.compare_exchange(now, if off(value) { now | bit } else { now & !bit }, Ordering::AcqRel, Ordering::Acquire);
        }
    }
    true
}

/// The value `larp run` puts in the environment (`LARP_` and the key in capitals) for a value of
/// the panels' place or size in the menu's file, as the panels read it back: none for the
/// default, or for a key that is not one of these.
pub fn start_value(key: &str, value: &str) -> Option<String> {
    match key {
        "panel_corner" => anchor_of(value).filter(|&i| i != 0).map(|i| ANCHORS[i].to_owned()),
        "panel_x" | "panel_y" => Some(offset_of(value)).filter(|&o| o != 0).map(|o| o.to_string()),
        "panel_scale" => Some(scale_of(value)).filter(|&p| p != 100).map(|p| p.to_string()),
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
        assert_eq!(start_value("panel_opacity", "25"), None, "not one of the place's or size's");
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
}
