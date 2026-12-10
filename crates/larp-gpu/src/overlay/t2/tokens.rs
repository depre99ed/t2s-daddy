//! The look's system, the launcher's own (`ui/app.css` of Leonida Launcher): neutrals, one accent,
//! the state colours, one typeface in three weights, fixed scales. Sizes are pixels of a 1080-line
//! output; the painters multiply them by the output's scale.
//!
//! What each colour says, and nothing else:
//! - accent (pink): where the cursor is (the ring round the row, the tab shown, the search's field
//!   while it is typed into), the value chosen and not applied yet, the action under the cursor, a
//!   switch that is on, and the small mark of a value changed from its default;
//! - ok (green): takes effect now, a profile in place, frames gained;
//! - waiting (amber): takes effect at the next launch, fixed elsewhere, a change waiting;
//! - error (red): something failed or was refused.
//!
//! Everything else is a neutral; depth is a lighter surface and a thin line, never a glow.

use super::text::{Style, Weight};

pub(crate) type Rgb = [u8; 3];

/// The page, and the surfaces a step lighter each.
pub(crate) const BG: Rgb = [0x0b, 0x0b, 0x0c];
pub(crate) const S1: Rgb = [0x12, 0x12, 0x14];
pub(crate) const S3: Rgb = [0x22, 0x22, 0x26];
pub(crate) const S4: Rgb = [0x2d, 0x2d, 0x32];
/// Thin lines: white at these strengths.
pub(crate) const LINE: f32 = 0.07;
pub(crate) const LINE2: f32 = 0.12;
/// A row or tab under the pointer: white at this strength over the page; the row under the cursor
/// and a key's face a step more.
pub(crate) const HOVER: f32 = 0.07;
pub(crate) const PICKED: f32 = 0.11;
/// The panel's own colour (a little lighter than the page) and the dark of the controls' tracks.
pub(crate) const PANEL: Rgb = [0x10, 0x10, 0x13];
pub(crate) const BLACK: Rgb = [0, 0, 0];
/// The segmented control's chosen value: a light chip with dark text.
pub(crate) const CHIP: Rgb = [0xf4, 0xf4, 0xf5];
pub(crate) const CHIP_INK: Rgb = [0x0b, 0x0b, 0x0c];
pub(crate) const WHITE: Rgb = [0xff, 0xff, 0xff];

/// Text: main, secondary, faint.
pub(crate) const T1: Rgb = [0xf4, 0xf4, 0xf5];
pub(crate) const T2: Rgb = [0xa3, 0xa3, 0xab];
pub(crate) const T3: Rgb = [0x6c, 0x6c, 0x75];

pub(crate) const ACCENT: Rgb = [0xff, 0x3d, 0x8b];
pub(crate) const OK: Rgb = [0x4c, 0xc3, 0x8a];
pub(crate) const WAIT: Rgb = [0xe8, 0xb5, 0x4a];
pub(crate) const ERR: Rgb = [0xf0, 0x5d, 0x5e];

/// Type scale: 11 (rail), 12 (section titles, tags), 13 (segments, notes), 13.5 (help), 15 (rows,
/// help title), 20 (the tab's name), 22 (the runner's name).
pub(crate) const CAPTION: Style = Style::new(12.0, Weight::Medium);
pub(crate) const SMALL: Style = Style::new(13.0, Weight::Regular);
/// A row's label and value, the help's title.
pub(crate) const ROW: Style = Style::new(15.0, Weight::Regular);
/// The label of the row under the cursor.
pub(crate) const ROW_ON: Style = Style::new(15.0, Weight::Medium);
pub(crate) const SECTION: Style = Style::new(12.0, Weight::SemiBold);
pub(crate) const SEGMENT: Style = Style::new(13.0, Weight::Medium);
pub(crate) const SEGMENT_ON: Style = Style::new(13.0, Weight::SemiBold);
pub(crate) const RAIL: Style = Style::new(11.0, Weight::Medium);
pub(crate) const PAGE_TITLE: Style = Style::new(20.0, Weight::SemiBold);
pub(crate) const DESC: Style = Style::new(13.5, Weight::Regular);
pub(crate) const TITLE: Style = Style::new(15.0, Weight::SemiBold);
pub(crate) const HEAD: Style = Style::new(22.0, Weight::SemiBold);
pub(crate) const KEY: Style = Style::new(11.5, Weight::Medium);

/// Spacing scale.
pub(crate) const SP1: f32 = 4.0;
pub(crate) const SP2: f32 = 8.0;
pub(crate) const SP3: f32 = 12.0;
pub(crate) const SP4: f32 = 16.0;
pub(crate) const SP5: f32 = 24.0;

/// Radii: a card (the help, a question); the controls are pills (half their height).
pub(crate) const R3: f32 = 12.0;
/// A row's surface (the cursor, the pointer's hover) and the search's field.
pub(crate) const R_ROW: f32 = 10.0;

/// Durations: the panel slides in in D2 and out in D1 (ease-out in, ease-in out).
pub(crate) const D1_MS: u64 = 150;
pub(crate) const D2_MS: u64 = 200;
