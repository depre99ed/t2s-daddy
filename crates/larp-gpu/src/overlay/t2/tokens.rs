//! The look's system, the launcher's own (`ui/app.css` of Leonida Launcher): neutrals, one accent,
//! the state colours, one typeface in three weights, fixed scales. Sizes are pixels of a 1080-line
//! output; the painters multiply them by the output's scale.
//!
//! What each colour says, and nothing else:
//! - accent (pink): where the cursor is (the row's bar, the tab shown, the value being chosen) and
//!   the action under it;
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
/// A row under the cursor: white at this strength over the page.
pub(crate) const HOVER: f32 = 0.05;
pub(crate) const WHITE: Rgb = [0xff, 0xff, 0xff];

/// Text: main, secondary, faint.
pub(crate) const T1: Rgb = [0xf4, 0xf4, 0xf5];
pub(crate) const T2: Rgb = [0xa3, 0xa3, 0xab];
pub(crate) const T3: Rgb = [0x6c, 0x6c, 0x75];

pub(crate) const ACCENT: Rgb = [0xff, 0x3d, 0x8b];
pub(crate) const OK: Rgb = [0x4c, 0xc3, 0x8a];
pub(crate) const WAIT: Rgb = [0xe8, 0xb5, 0x4a];
pub(crate) const ERR: Rgb = [0xf0, 0x5d, 0x5e];

/// Type scale: 12 (section titles, badges, keys), 13 (help, values beside), 14 (rows), 15 (help
/// title), 18 (the runner's name).
pub(crate) const CAPTION: Style = Style::new(12.0, Weight::Medium);
pub(crate) const SMALL: Style = Style::new(13.0, Weight::Regular);
pub(crate) const BODY: Style = Style::new(14.0, Weight::Regular);
pub(crate) const BODY_STRONG: Style = Style::new(14.0, Weight::Medium);
pub(crate) const TITLE: Style = Style::new(15.0, Weight::SemiBold);
pub(crate) const HEAD: Style = Style::new(18.0, Weight::SemiBold);
pub(crate) const KEY: Style = Style::new(11.0, Weight::SemiBold);

/// Spacing scale.
pub(crate) const SP1: f32 = 4.0;
pub(crate) const SP2: f32 = 8.0;
pub(crate) const SP3: f32 = 12.0;
pub(crate) const SP4: f32 = 16.0;
pub(crate) const SP5: f32 = 24.0;

/// Radii: small (chips, rows), medium (cards), pill.
pub(crate) const R1: f32 = 6.0;
pub(crate) const R3: f32 = 12.0;

/// Durations: the panel slides in in D2 and out in D1 (ease-out in, ease-in out).
pub(crate) const D1_MS: u64 = 150;
pub(crate) const D2_MS: u64 = 200;
