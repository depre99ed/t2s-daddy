//! The F9 strip's figures and colours, as the menu's "F9 strip" section changes them: which
//! figures it shows and in which order (`panel_items`), its background (`panel_bg`: `none` or
//! `#RRGGBB`; `panel_bg_opacity`: 0 to 100) and its text's colour (`panel_text`), kept in the menu's
//! file (`menu_style.ini`, the launcher's too: a key at its default is taken out) and given to the
//! strip at once (`larp_gpu::overlay::panels`). `LARP_PANEL_*` at the start, which `T2sDaddy run`
//! sets from the file, or that the environment gives (then the row is fixed).
//!
//! A colour is chosen from the palette (left and right, or a pad's list), and on the keyboard also
//! typed: Enter on the row, then the six hex digits, Enter again (Escape gives up).

use larp_gpu::overlay::panels::{self, Item, PALETTE};

use super::State;
use super::menu;

/// One of the strip's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Colour {
    /// The background (`none` one of its values).
    Bg,
    /// The text.
    Text,
}

impl Colour {
    pub(super) fn key(self) -> &'static str {
        match self {
            Colour::Bg => "panel_bg",
            Colour::Text => "panel_text",
        }
    }

    pub(super) fn var(self) -> &'static str {
        match self {
            Colour::Bg => "LARP_PANEL_BG",
            Colour::Text => "LARP_PANEL_TEXT",
        }
    }

    /// Its row's label and help, as message keys.
    pub(super) fn label(self) -> &'static str {
        match self {
            Colour::Bg => "look.strip.bg.label",
            Colour::Text => "look.strip.text.label",
        }
    }

    pub(super) fn about(self) -> &'static str {
        match self {
            Colour::Bg => "look.strip.bg.about",
            Colour::Text => "look.strip.text.about",
        }
    }

    /// What it is by default.
    fn default(self) -> Option<[u8; 3]> {
        match self {
            Colour::Bg => Some(panels::DEFAULT_BG),
            Colour::Text => Some(panels::DEFAULT_TEXT),
        }
    }

    /// Its choices, the order left and right go through: for the background "none" first, then
    /// the palette.
    pub(super) fn choices(self) -> Vec<Option<[u8; 3]>> {
        let none = (self == Colour::Bg).then_some(None);
        none.into_iter().chain(PALETTE.iter().map(|p| Some(p.1))).collect()
    }
}

pub(super) const ITEMS_VAR: &str = "LARP_PANEL_ITEMS";
pub(super) const OPACITY_VAR: &str = "LARP_PANEL_BG_OPACITY";

/// The step of left and right on the background's strength, and with Shift or a trigger held.
pub(super) const OPACITY_STEP: i32 = 5;
pub(super) const OPACITY_LARGE_STEP: i32 = 25;

/// Whether the environment (not `T2sDaddy run` from the menu's file) gives `var`.
pub(super) fn fixed(var: &str) -> bool {
    super::extra::fixed_by(var)
}

/// The figures shown, in their order (as the strip has them: from the start, then the menu).
pub(super) fn items() -> Vec<Item> {
    panels::items()
}

/// The figures as the menu's rows list them: always in the same order (a row does not move when
/// its figure is shown, hidden or moved; the strip itself and the help show the order).
pub(super) fn rows() -> Vec<Item> {
    panels::ITEMS.iter().map(|i| i.0).collect()
}

/// The figures `to`, kept (taken out at the default) and shown at once.
fn set_items(s: &mut State, to: &[Item]) {
    let value = panels::items_text(to);
    let default = to[..] == panels::DEFAULT_ITEMS[..];
    menu::set_value(s, "panel_items", (!default).then_some(value.as_str()));
    panels::set("panel_items", &value);
    println!("settings       menu: panel_items -> {value}");
}

/// `item` shown or hidden. False, and nothing changed, when it is the last one shown.
pub(super) fn toggle(s: &mut State, item: Item) -> bool {
    let mut now = items();
    if let Some(at) = now.iter().position(|&i| i == item) {
        if now.len() == 1 {
            return false;
        }
        now.remove(at);
    } else {
        // Back where the menu lists it among the others shown: after the last shown one that
        // comes before it in the menu's order.
        let order = |i: Item| panels::ITEMS.iter().position(|x| x.0 == i).unwrap_or(0);
        let at = now.iter().rposition(|&i| order(i) < order(item)).map_or(0, |p| p + 1);
        now.insert(at, item);
    }
    set_items(s, &now);
    true
}

/// `item`, shown, moved a place earlier (`by` -1) or later (+1) on the strip. False when it is not
/// shown or already at that end.
pub(super) fn shift(s: &mut State, item: Item, by: i32) -> bool {
    let mut now = items();
    let Some(at) = now.iter().position(|&i| i == item) else { return false };
    let to = at as i64 + i64::from(by);
    if to < 0 || to >= now.len() as i64 {
        return false;
    }
    now.swap(at, to as usize);
    set_items(s, &now);
    true
}

/// Every figure back to the strip's default.
pub(super) fn reset_items(s: &mut State) {
    set_items(s, &panels::DEFAULT_ITEMS);
}

/// The colour now (none: no background).
pub(super) fn colour(c: Colour) -> Option<[u8; 3]> {
    match c {
        Colour::Bg => panels::bg(),
        Colour::Text => Some(panels::text()),
    }
}

/// The colour `to` (none: no background), kept and shown at once.
pub(super) fn set_colour(s: &mut State, c: Colour, to: Option<[u8; 3]>) {
    let value = to.map_or_else(|| "none".to_owned(), panels::colour_text);
    menu::set_value(s, c.key(), (to != c.default()).then_some(value.as_str()));
    panels::set(c.key(), &value);
    println!("settings       menu: {} -> {value}", c.key());
}

/// The colour moved through its choices by `by` (a custom one starts from the first).
pub(super) fn cycle(s: &mut State, c: Colour, by: i32) {
    let choices = c.choices();
    let n = choices.len() as i32;
    let at = choices.iter().position(|&x| x == colour(c)).map_or(if by > 0 { -1 } else { 0 }, |i| i as i32);
    set_colour(s, c, choices[(at + by).rem_euclid(n) as usize]);
}

/// A colour's name as the row shows it: the palette's name, "None", or its code.
pub(super) fn colour_name(rgb: Option<[u8; 3]>) -> String {
    match rgb {
        None => larp_core::i18n::text("look.strip.none").to_owned(),
        Some(rgb) => match PALETTE.iter().find(|p| p.1 == rgb) {
            Some(p) => larp_core::i18n::text(p.0).to_owned(),
            None => panels::colour_text(rgb),
        },
    }
}

/// The background's strength now, 0 to 100.
pub(super) fn opacity() -> u8 {
    panels::bg_opacity()
}

/// The background's strength `to` (0 to 100), kept and shown at once.
pub(super) fn set_opacity(s: &mut State, to: u8) {
    let to = to.min(100);
    let value = to.to_string();
    menu::set_value(s, "panel_bg_opacity", (to != panels::DEFAULT_BG_OPACITY).then_some(value.as_str()));
    panels::set("panel_bg_opacity", &value);
    println!("settings       menu: panel_bg_opacity -> {to} %");
}

/// The background's strength moved by `by` points, within 0 and 100.
pub(super) fn step_opacity(s: &mut State, by: i32) {
    let to = (i32::from(opacity()) + by).clamp(0, 100) as u8;
    if to != opacity() {
        set_opacity(s, to);
    }
}

/// The strip's keys in the menu's file.
pub(super) const KEYS: [&str; 4] = ["panel_items", "panel_bg", "panel_bg_opacity", "panel_text"];

/// The strip's figures and colours as it shows them, each as the menu's file writes it: the
/// settings export.
pub(super) fn kept() -> Vec<(&'static str, String)> {
    vec![
        ("panel_items", panels::items_text(&items())),
        ("panel_bg", colour(Colour::Bg).map_or_else(|| "none".to_owned(), panels::colour_text)),
        ("panel_bg_opacity", opacity().to_string()),
        ("panel_text", colour(Colour::Text).map_or_else(String::new, panels::colour_text)),
    ]
}

/// A value of one of [`KEYS`] (as `panels::clean` writes it), kept (taken out at its default)
/// and shown at once: the settings import.
pub(super) fn set_kept(s: &mut State, key: &str, value: &str) {
    let default = panels::start_value(key, value).is_none();
    menu::set_value(s, key, (!default).then_some(value));
    panels::set(key, value);
}

/// A colour being typed on the keyboard: for which row, and the hex digits so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Typing {
    pub(super) colour: Option<Colour>,
    pub(super) digits: String,
}

impl Typing {
    /// The code as the row shows it while it is typed: `#ff3d_`.
    pub(super) fn shown(&self) -> String {
        format!("#{}{}", self.digits, "_".repeat(6usize.saturating_sub(self.digits.len()).min(1)))
    }
}

/// What a key pressed does to a code being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Typed {
    /// A digit or a letter taken (or the last one taken back).
    Edited,
    /// Enter with six digits: the colour.
    Done([u8; 3]),
    /// Escape: given up.
    Cancelled,
    /// Nothing (a key that is not one of these, or Enter too soon).
    Nothing,
}

/// The hex digit a virtual key types: 0-9 (the row and the keypad), A-F.
fn hex_digit(vk: u8) -> Option<char> {
    match vk {
        0x30..=0x39 => Some(char::from(vk)),
        0x60..=0x69 => Some(char::from(b'0' + vk - 0x60)),
        0x41..=0x46 => Some(char::from(vk).to_ascii_lowercase()),
        _ => None,
    }
}

/// The key `vk` pressed while `t` is typed.
pub(super) fn type_key(t: &mut Typing, vk: u8) -> Typed {
    match vk {
        0x1B => Typed::Cancelled,
        0x0D if t.digits.len() == 6 => panels::colour_of(&t.digits).map_or(Typed::Nothing, Typed::Done),
        0x08 => {
            t.digits.pop();
            Typed::Edited
        }
        _ => match hex_digit(vk) {
            Some(d) if t.digits.len() < 6 => {
                t.digits.push(d);
                Typed::Edited
            }
            _ => Typed::Nothing,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (State, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("larp-strip-{name}-{}", std::process::id()));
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
        (s, dir)
    }

    /// A hex code is typed digit by digit (the keypad's and A-F too), taken back with Backspace,
    /// and given with Enter only once whole.
    #[test]
    fn a_colour_is_typed_in_hex() {
        let mut t = Typing { colour: Some(Colour::Text), digits: String::new() };
        for vk in [b'F', b'F', 0x33, b'D', 0x68, 0x62] {
            assert_eq!(type_key(&mut t, vk), Typed::Edited);
        }
        assert_eq!(t.digits, "ff3d82");
        assert_eq!(type_key(&mut t, b'7'), Typed::Nothing, "six digits at most");
        assert_eq!(type_key(&mut t, 0x08), Typed::Edited);
        assert_eq!(t.shown(), "#ff3d8_");
        assert_eq!(type_key(&mut t, 0x0D), Typed::Nothing, "Enter waits for six");
        assert_eq!(type_key(&mut t, b'B'), Typed::Edited);
        assert_eq!(type_key(&mut t, 0x0D), Typed::Done([0xff, 0x3d, 0x8b]));
        assert_eq!(type_key(&mut t, b'G'), Typed::Nothing);
        assert_eq!(type_key(&mut t, 0x1B), Typed::Cancelled);
    }

    /// The figures shown and their order are kept in the menu's file as the contract has them; the
    /// last one cannot be hidden; the default takes the key out.
    #[test]
    fn the_figures_are_kept_in_their_order() {
        if fixed(ITEMS_VAR) {
            return; // LARP_PANEL_ITEMS set where the tests run: the rows are fixed
        }
        let (mut s, dir) = scratch("items");
        reset_items(&mut s);
        assert!(toggle(&mut s, Item::Clock));
        assert!(toggle(&mut s, Item::Fg));
        assert!(shift(&mut s, Item::Clock, -1));
        let kept = menu::value(&s, "panel_items");
        assert_eq!(kept.as_deref(), Some("fps,ms,low1,gpu,watts,clock,vram"));
        assert!(!shift(&mut s, Item::Fps, -1), "already first");
        assert!(!shift(&mut s, Item::Session, 1), "not shown");
        // Shown again, FG goes back after the frame rate.
        assert!(toggle(&mut s, Item::Fg));
        assert_eq!(items()[..2], [Item::Fps, Item::Fg]);
        assert_eq!(rows().len(), 12);
        assert_eq!(rows()[10], Item::Clock, "a row stays where it is");
        for item in items() {
            if items().len() > 1 {
                assert!(toggle(&mut s, item));
            } else {
                assert!(!toggle(&mut s, item), "the last one stays");
            }
        }
        reset_items(&mut s);
        let file = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!file.contains("panel_items"), "{file:?}");
    }

    /// The colours go through "none" (the background only) and the palette, and are kept as the
    /// contract writes them; the strength steps within 0 and 100.
    #[test]
    fn the_colours_and_the_strength_are_kept() {
        if fixed(Colour::Bg.var()) || fixed(Colour::Text.var()) || fixed(OPACITY_VAR) {
            return;
        }
        let (mut s, dir) = scratch("colours");
        set_colour(&mut s, Colour::Bg, Some(panels::DEFAULT_BG));
        cycle(&mut s, Colour::Bg, 1);
        let after_default = colour(Colour::Bg);
        set_colour(&mut s, Colour::Bg, None);
        cycle(&mut s, Colour::Bg, -1);
        let wrapped = colour(Colour::Bg);
        set_colour(&mut s, Colour::Bg, None);
        set_colour(&mut s, Colour::Text, Some([0xff, 0x3d, 0x8b]));
        set_opacity(&mut s, 85);
        step_opacity(&mut s, -90);
        let low = opacity();
        step_opacity(&mut s, 30);
        let file = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        assert_eq!(after_default, Some(PALETTE[4].1), "after dark grey, pink");
        assert_eq!(wrapped, Some(PALETTE[11].1), "before none, the palette's last");
        assert_eq!(low, 0);
        assert!(file.lines().any(|l| l == "panel_bg = none"), "{file:?}");
        assert!(file.lines().any(|l| l == "panel_text = #ff3d8b"), "{file:?}");
        assert!(file.lines().any(|l| l == "panel_bg_opacity = 30"), "{file:?}");
        assert_eq!(colour_name(Some([0x12, 0x34, 0x56])), "#123456");
        set_colour(&mut s, Colour::Bg, Some(panels::DEFAULT_BG));
        set_colour(&mut s, Colour::Text, Some(panels::DEFAULT_TEXT));
        set_opacity(&mut s, panels::DEFAULT_BG_OPACITY);
        let back = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!back.contains("panel_bg") && !back.contains("panel_text"), "{back:?}");
    }
}
