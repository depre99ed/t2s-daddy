//! Where the performance panels sit, past their anchor (`panel_corner`, one of
//! `super::extra::STARTS`): an offset from it across and down, in pixels of a
//! 1080-row output (`panel_x` and `panel_y` in the menu's file, as the anchor
//! is; `LARP_PANEL_X` / `LARP_PANEL_Y` at the start, which `larp run` sets
//! from the file), stepped in the menu by left and right, a pixel at a time
//! or ten with Shift or a trigger held. The panels take a change at once
//! (`larp_gpu::overlay::panels`), and keep themselves wholly on the output
//! whatever the offset.

use larp_gpu::overlay::panels;

use super::State;
use super::menu;

/// One of the offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    /// Across, to the right.
    X = 0,
    /// Down.
    Y = 1,
}

impl Axis {
    /// Its key in the menu's file.
    pub(super) fn key(self) -> &'static str {
        panels::OFFSET_KEYS[self as usize]
    }

    /// The variable that gives it at the start.
    pub(super) fn var(self) -> &'static str {
        match self {
            Axis::X => "LARP_PANEL_X",
            Axis::Y => "LARP_PANEL_Y",
        }
    }

    /// The row's words: its label's message key, and its help's.
    pub(super) fn label(self) -> &'static str {
        match self {
            Axis::X => "look.offset.x.label",
            Axis::Y => "look.offset.y.label",
        }
    }

    pub(super) fn about(self) -> &'static str {
        match self {
            Axis::X => "look.offset.x.about",
            Axis::Y => "look.offset.y.about",
        }
    }
}

/// A step of left or right, and the step with Shift or a trigger held.
pub(super) const STEP: i32 = 1;
pub(super) const LARGE_STEP: i32 = 10;

/// Whether the environment (not `larp run` from the menu's file) gives the offset.
pub(super) fn fixed(axis: Axis) -> bool {
    super::extra::fixed_by(axis.var())
}

/// The offset kept in the menu's file (0 when none), or the environment's when it gives it.
pub(super) fn kept(s: &State, axis: Axis) -> i32 {
    if fixed(axis) {
        return std::env::var(axis.var()).map_or(0, |v| panels::offset_of(&v));
    }
    menu::value(s, axis.key()).map_or(0, |v| panels::offset_of(&v))
}

/// The offsets that keep the panel on the output from the anchor in place, for `axis`: those of
/// the panel last placed (none placed yet: all the panels take).
pub(super) fn reach(axis: Axis) -> (i32, i32) {
    reach_seen(axis).unwrap_or((-panels::OFFSET_MOST, panels::OFFSET_MOST))
}

/// [`reach`] once a panel was placed on the output (none before).
pub(super) fn reach_seen(axis: Axis) -> Option<(i32, i32)> {
    panels::offset_limits().map(|l| l[axis as usize])
}

/// The offset as it shows: the one kept, brought within [`reach`] (where the panel stands).
pub(super) fn shown(s: &State, axis: Axis) -> i32 {
    let (least, most) = reach(axis);
    kept(s, axis).clamp(least, most)
}

/// An offset as the row shows it: "+24 px", "0 px", "-8 px".
pub(super) fn text(px: i32) -> String {
    if px > 0 { format!("+{px} px") } else { format!("{px} px") }
}

/// The offset `to` (within the panels' bounds), kept in the menu's file (taken out at 0) and given
/// to the panels at once.
pub(super) fn set(s: &mut State, axis: Axis, to: i32) {
    let to = to.clamp(-panels::OFFSET_MOST, panels::OFFSET_MOST);
    let value = to.to_string();
    menu::set_value(s, axis.key(), (to != 0).then_some(value.as_str()));
    panels::set(axis.key(), &value);
    println!("settings       menu: {} -> {}", axis.key(), text(to));
}

/// The offset moved by `by` from where the panel stands (an offset kept past its reach starts
/// from the edge it is held at), no further than its reach.
pub(super) fn step(s: &mut State, axis: Axis, by: i32) {
    let (least, most) = reach(axis);
    let from = shown(s, axis);
    let to = (from + by).clamp(least, most);
    if to != kept(s, axis) {
        set(s, axis, to);
    }
}

/// The panel back at its default place: the top left corner, no offset (what the environment
/// gives stays as it is). Its size stays.
pub(super) fn reset(s: &mut State) {
    if let Some(i) = super::extra::start("panel_corner")
        && !super::extra::fixed(i)
        && super::extra::current(s, i) != 0
    {
        super::extra::set(s, i, 0);
    }
    for axis in [Axis::X, Axis::Y] {
        if !fixed(axis) && kept(s, axis) != 0 {
            set(s, axis, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (std::path::PathBuf, State) {
        let dir = std::env::temp_dir().join(format!("larp-position-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(""),
            opts: Vec::new(),
            menu: super::super::menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        };
        (dir, s)
    }

    #[test]
    fn an_offset_shows_with_its_sign_and_unit() {
        assert_eq!(text(24), "+24 px");
        assert_eq!(text(0), "0 px");
        assert_eq!(text(-8), "-8 px");
    }

    /// The panel's place and size chosen in the menu are written to the menu's file, read back
    /// as they were by a new menu (the next game), and put in the environment by `larp run` as
    /// the panels read them; the defaults are taken out of the file.
    #[test]
    fn the_place_and_the_size_are_kept_for_the_next_start() {
        let fixed_here = ["LARP_PANEL_CORNER", "LARP_PANEL_SCALE", "LARP_PANEL_X", "LARP_PANEL_Y"].iter().any(|v| std::env::var_os(v).is_some());
        if fixed_here {
            return; // set where the tests run: the rows are fixed
        }
        let (dir, mut s) = scratch("kept");
        let corner = super::super::extra::start("panel_corner").expect("the anchor's row");
        let size = super::super::extra::start("panel_scale").expect("the size's row");
        let bottom_center = super::super::extra::STARTS[corner].values.iter().position(|v| v.0 == "bottom-center").unwrap();
        let big = super::super::extra::STARTS[size].values.iter().position(|v| v.0 == "150").unwrap();
        super::super::extra::set(&mut s, corner, bottom_center);
        super::super::extra::set(&mut s, size, big);
        set(&mut s, Axis::X, -120);
        step(&mut s, Axis::Y, -LARGE_STEP);
        step(&mut s, Axis::Y, -STEP);
        let file = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        // A new menu reads the file: the next game.
        let (_, mut again) = scratch("kept");
        again.path = s.path.clone();
        let rows = (super::super::extra::current(&again, corner), super::super::extra::current(&again, size));
        let offsets = (kept(&again, Axis::X), kept(&again, Axis::Y));
        // `larp run` puts each in the environment as the panels read it.
        let started: Vec<Option<String>> = ["panel_corner", "panel_scale", "panel_x", "panel_y"]
            .iter()
            .map(|k| super::super::menu_value(&s.path, k).and_then(|v| panels::start_value(k, &v)))
            .collect();
        // Back to the defaults: taken out of the file.
        reset(&mut again);
        super::super::extra::set(&mut again, size, super::super::extra::STARTS[size].values.iter().position(|v| v.0 == "100").unwrap());
        let after_reset = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        for line in ["panel_corner = bottom-center", "panel_scale = 150", "panel_x = -120", "panel_y = -11"] {
            assert!(file.lines().any(|l| l == line), "{line} in {file:?}");
        }
        assert_eq!(rows, (bottom_center, big));
        assert_eq!(offsets, (-120, -11));
        assert_eq!(started, [Some("bottom-center".to_owned()), Some("150".to_owned()), Some("-120".to_owned()), Some("-11".to_owned())]);
        assert_eq!(panels::anchor_of(started[0].as_deref().unwrap()), Some(7));
        assert_eq!(panels::offset_of(started[2].as_deref().unwrap()), -120);
        assert_eq!(panels::scale_of(started[1].as_deref().unwrap()), 150);
        for key in ["panel_corner", "panel_scale", "panel_x", "panel_y"] {
            assert!(!after_reset.contains(key), "{key} in {after_reset:?}");
        }
    }

    /// A file of the corner's row as it was (its four corners, `right` for the top right) shows
    /// and places as it did.
    #[test]
    fn a_corner_kept_before_the_anchors_reads_as_it_was() {
        let (dir, s) = scratch("older");
        std::fs::write(dir.join("menu_style.ini"), "panel_corner = right\npanel_scale = 125\n").unwrap();
        let corner = super::super::extra::start("panel_corner").unwrap();
        let size = super::super::extra::start("panel_scale").unwrap();
        let rows = (super::super::extra::current(&s, corner), super::super::extra::current(&s, size));
        let started = super::super::menu_value(&s.path, "panel_corner").and_then(|v| panels::start_value("panel_corner", &v));
        let _ = std::fs::remove_dir_all(&dir);
        if super::super::extra::fixed(corner) || super::super::extra::fixed(size) {
            return;
        }
        let values = &super::super::extra::STARTS;
        assert_eq!(values[corner].values[rows.0].0, "top-right");
        assert_eq!(values[size].values[rows.1].0, "130");
        assert_eq!(started.as_deref(), Some("top-right"));
    }
}
