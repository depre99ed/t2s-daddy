//! What the settings menu shows and how its rows change: which tab and section a row is in, its
//! value and its values, what a press does to it, and what the row picked says. It is shown in
//! T2's Daddy's look ([`t2view`]): a panel on the right (`larp_gpu::overlay::t2::menu`), the tabs
//! down a column at its left, with the runner's additions: one-click profiles
//! (`super::profiles`), the saves (`crate::save_assist`), the runner's options
//! (`super::runner`) and the keys of the mouse and keyboard (`controls.ini`, through `mouse`).
//! The rows, their values and what changing them does are the menu's (`super::menu`).

mod t2view;

use larp_game::settings::{Page, When};

use crate::modules::gameinput::mouse;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, UP};
use super::position::{self, Axis};
use super::strip::{self, Colour};

/// Where the cursor is in the menu.
#[derive(Default)]
pub(super) struct Place {
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Asking whether to reset the tab's options to their defaults.
    ask_reset: bool,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
    /// That pad is a PlayStation one.
    pub(super) playstation: bool,
}

/// A row of a tab: an option (an index into the state's) or one of the menu's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Opt(usize),
    Console,
    See,
    /// The size of the new look's text.
    Text,
    /// NVIDIA's shader heap.
    Heap,
    /// One of `super::extra::STARTS`.
    Start(usize),
    /// Writes every F10 setting to a shareable `.ini` (`super::share`).
    Export,
    /// Reads such a file, chosen in a dialog, and applies it.
    Import,
    /// Starts the game again (two presses).
    Restart,
    /// Keyboard driving (takes effect after a restart).
    KeyboardDriving,
    /// One of the launcher's profiles (`super::profiles`), applied in one press.
    Profile(usize),
    /// Asks the title to save once the menu is closed (`crate::save_assist`).
    SaveNow,
    /// The time since the last save seen.
    SaveLast,
    /// One of the runner's options (`super::runner::OPTIONS`), for the next launch.
    Runner(usize),
    /// The performance panel's offset from its anchor, across or down (`super::position`).
    Offset(Axis),
    /// The performance panel back at its default place.
    PlaceReset,
    /// The mouse and keyboard taken as a pad or not (`controls.ini`'s `enabled`, at once).
    MouseKeyboard,
    /// The keys' layout: Modern PC, Classic PC or Custom.
    ControlsProfile,
    /// One of the keys (`mouse::CONTROLS`, by its place): Enter, then the new key.
    Bind(usize),
    /// Every key back to the Modern PC layout (two presses).
    ControlsReset,
    /// The Standard FPS preset: crouch on Shift, sprint on Ctrl (two presses).
    StandardFps,
    /// One of the F9 strip's figures, shown or not (`super::strip`).
    StripItem(larp_gpu::overlay::panels::Item),
    /// The F9 strip's background or text colour.
    StripColour(Colour),
    /// How solid the F9 strip's background is.
    StripOpacity,
}

struct Section {
    title: &'static str,
    items: Vec<Item>,
}

struct Tab {
    name: &'static str,
    sections: Vec<Section>,
}

/// The tested options' places: tab, then its sections and their keys. A
/// key that is not an option is passed over; `*name` is one of the menu's own rows (`*binds`:
/// every key of the mouse and keyboard), `+name` one of the start options (`super::extra`).
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    (
        "look.tab.display",
        &[
            ("look.section.output", &["*console", "+display_mode", "resolution", "frame_rate", "sync_interval"]),
            ("look.section.image", &["gamma", "exposure"]),
            ("look.section.language", &["language"]),
            ("look.section.output", &["+stretch"]),
            ("look.section.menu", &["*see", "*text", "*export", "*import", "*restart"]),
        ],
    ),
    (
        "look.tab.controls",
        &[
            ("look.section.mouse", &["*mnk_enabled", "+sensitivity", "+invert_y", "+wheel_invert"]),
            ("look.section.camera", &["first_person", "+vehicle_auto_center"]),
            ("look.section.vehicle", &["*keyboard_driving"]),
            ("look.section.pad", &["+controls", "+prompts", "+ds_triggers"]),
            ("look.section.keys", &["*controls_profile", "*binds", "*controls_reset", "*controls_fps"]),
        ],
    ),
    (
        "look.tab.hud",
        &[
            ("look.section.indicators", &["+advisor"]),
            ("look.section.panels", &["+panel_shown", "+perf_overlay"]),
            ("look.section.panel_place", &["+panel_corner", "*panel_x", "*panel_y", "+panel_scale", "*panel_reset"]),
            ("look.section.strip", &["*strip_bg", "*strip_bg_opacity", "*strip_text", "*strip_items"]),
        ],
    ),
    (
        "look.tab.memory",
        &[("look.section.memory", &["+stream_budget", "+card_budget", "*heap", "nvapi_cvv"])],
    ),
    (
        "look.tab.upscaling",
        &[
            ("look.section.upscaler", &["upscaler", "scaling_mode", "upscaler_mode", "upscaler_sharpening"]),
            ("look.section.detail", &["taa", "texture_detail", "+graphics_preset"]),
        ],
    ),
    (
        "look.tab.frames",
        &[
            ("look.section.generation", &["frame_generation", "frame_generator", "+fg_backend"]),
            ("look.section.compat", &["+mfg_unlocker"]),
            ("look.section.latency", &["reflex"]),
            ("look.section.blur", &["motion_blur", "motion_blur_limit", "motion_blur_scale"]),
        ],
    ),
];

/// The untested options' tabs, by their keys.
const UNTESTED_TABS: [&str; 4] = ["look.tab.quality", "look.tab.shadows", "look.tab.textures", "look.tab.water"];

fn untested_tab(key: &str) -> usize {
    if key.contains("shadow") || key.starts_with("rt_") {
        1
    } else if key.starts_with("water") || key.starts_with("volumetrics") {
        3
    } else if key.starts_with("tex_")
        || key.contains("lod")
        || key.contains("texture")
        || key.contains("mip")
        || key.contains("cull")
        || key.contains("decoration")
    {
        2
    } else {
        0
    }
}

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key);
    let mut placed = vec![false; s.opts.len()];
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section {
                    title,
                    items: keys
                        .iter()
                        .flat_map(|&k| -> Vec<Item> {
                            let one = |item: Item| vec![item];
                            match k {
                                "*see" => one(Item::See),
                                "*text" => one(Item::Text),
                                "*heap" => one(Item::Heap),
                                "*restart" => one(Item::Restart),
                                "*export" => one(Item::Export),
                                "*import" => one(Item::Import),
                                "*keyboard_driving" => one(Item::KeyboardDriving),
                                "*panel_x" => one(Item::Offset(Axis::X)),
                                "*panel_y" => one(Item::Offset(Axis::Y)),
                                "*panel_reset" => one(Item::PlaceReset),
                                "*console" => one(Item::Console),
                                "*mnk_enabled" => one(Item::MouseKeyboard),
                                "*controls_profile" => one(Item::ControlsProfile),
                                "*binds" => (0..mouse::CONTROLS.len()).map(Item::Bind).collect(),
                                "*controls_reset" => one(Item::ControlsReset),
                                "*controls_fps" => one(Item::StandardFps),
                                "*strip_bg" => one(Item::StripColour(Colour::Bg)),
                                "*strip_text" => one(Item::StripColour(Colour::Text)),
                                "*strip_bg_opacity" => one(Item::StripOpacity),
                                "*strip_items" => strip::rows().into_iter().map(Item::StripItem).collect(),
                                _ => {
                                    if let Some(key) = k.strip_prefix('+') {
                                        return super::extra::start(key).map(Item::Start).into_iter().collect();
                                    }
                                    let Some(o) = find(k).filter(|&o| s.opts[o].def.page == Page::Picture) else { return Vec::new() };
                                    placed[o] = true;
                                    one(Item::Opt(o))
                                }
                            }
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    // Tested options this layout does not name: under "Other" in the first tab.
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !placed[o] && s.opts[o].def.page == Page::Picture)
        .map(Item::Opt)
        .collect();
    tabs[0].sections.push(Section { title: "look.section.other", items: other });
    // The runner's own tabs: the saves (with the save assist, or the launcher's file to turn it
    // on), its options (with the launcher's file), before the untested ones; the profiles first.
    let runner = super::runner::available();
    let of = |c: super::runner::Category| -> Vec<Item> {
        if !runner {
            return Vec::new();
        }
        (0..super::runner::OPTIONS.len()).filter(|&i| super::runner::OPTIONS[i].category == c).map(Item::Runner).collect()
    };
    if crate::save_assist::observing() || runner {
        use super::runner::Category;
        tabs.push(Tab {
            name: "t2.tab.saves",
            sections: vec![
                Section { title: "t2.section.now", items: vec![Item::SaveNow, Item::SaveLast] },
                Section { title: Category::Saves.title(), items: of(Category::Saves) },
            ],
        });
    }
    if runner {
        use super::runner::Category;
        tabs.push(Tab {
            name: "t2.tab.runner",
            sections: [Category::Image, Category::Performance, Category::Stability, Category::Advanced]
                .into_iter()
                .map(|c| Section { title: c.title(), items: of(c) })
                .collect(),
        });
    }
    let profiles = super::profiles::with(|list| list.len());
    if profiles > 0 {
        tabs.insert(
            0,
            Tab { name: "t2.tab.profiles", sections: vec![Section { title: "t2.section.profiles", items: (0..profiles).map(Item::Profile).collect() }] },
        );
    }
    let mut untested: Vec<Vec<Item>> = vec![Vec::new(); UNTESTED_TABS.len()];
    for (o, opt) in s.opts.iter().enumerate() {
        if opt.def.page == Page::Untested {
            untested[untested_tab(opt.def.key)].push(Item::Opt(o));
        }
    }
    for (name, items) in UNTESTED_TABS.iter().zip(untested) {
        tabs.push(Tab { name, sections: vec![Section { title: "look.section.untested", items }] });
    }
    for t in &mut tabs {
        t.sections.retain(|s| !s.items.is_empty());
    }
    tabs.retain(|t| !t.sections.is_empty());
    tabs
}

fn rows(tab: &Tab) -> Vec<Item> {
    tab.sections.iter().flat_map(|s| s.items.iter().copied()).collect()
}

fn t(key: &str) -> &str {
    larp_core::i18n::text(key)
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
/// How many values a row has and the index of the one it has, in the order
/// the help lists them; none for a row whose value is not chosen here.
fn values_of(s: &State, item: &Item) -> Option<(usize, usize)> {
    match *item {
        Item::Opt(o) if s.opts[o].env.is_none() => Some((s.opts[o].def.choices.len() + 1, menu::index(s.opts[o].wanted))),
        Item::ControlsProfile => Some((mouse::Profile::ALL.len(), profile_index())),
        Item::StripColour(c) if !strip::fixed(c.var()) => {
            let choices = c.choices();
            Some((choices.len(), choices.iter().position(|&x| x == strip::colour(c)).unwrap_or(0)))
        }
        Item::Runner(i) => Some((super::runner::OPTIONS[i].values.len(), super::runner::wanted(i).unwrap_or(0))),
        Item::Text => Some((TEXTS.len(), TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0))),
        Item::Heap => {
            let now = super::extra::asked().or(super::extra::heap().flatten());
            Some((super::extra::HEAPS.len(), super::extra::HEAPS.iter().position(|&mb| Some(mb) == now).unwrap_or(0)))
        }
        Item::Start(i) if !super::extra::fixed(i) => Some((super::extra::STARTS[i].values.len(), super::extra::current(s, i))),
        Item::See => Some((menu::SEES.len(), menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(0))),
        Item::Console if !menu::console_fixed() => Some((2, usize::from(menu::series_s(s)))),
        Item::KeyboardDriving => Some((2, usize::from(mouse::keyboard_driving_wanted()))),
        _ => None,
    }
}

/// The row given its value `to`, an index as [`values_of`] counts.
fn set_to(s: &mut State, item: Item, to: usize) {
    match item {
        Item::Opt(o) => {
            if menu::index(s.opts[o].wanted) != to {
                menu::change(s, o, menu::pick(to));
            }
        }
        Item::ControlsProfile => {
            let p = mouse::Profile::ALL[to.min(mouse::Profile::ALL.len() - 1)];
            menu::apply_control_edit(s, menu::ControlEdit::Profile(p));
        }
        Item::Runner(i) => {
            if super::runner::wanted(i) != Ok(to) {
                s.menu.note = Some(super::runner::set(i, to));
            }
        }
        Item::Text => menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0)),
        Item::Heap => {
            let mb = super::extra::HEAPS[to];
            let now = super::extra::asked().or(super::extra::heap().flatten());
            if Some(mb) != now && !super::extra::set_heap(mb) {
                s.menu.note = Some(t("look.heap.refused").to_owned());
            }
        }
        Item::Start(i) => {
            if super::extra::current(s, i) != to {
                super::extra::set(s, i, to);
            }
        }
        Item::See => menu::set_see(s, menu::SEES[to]),
        Item::Console => {
            if (to == 1) != menu::series_s(s) {
                menu::switch_console(s);
            }
        }
        Item::KeyboardDriving => menu::set_keyboard_driving(s, to != 0),
        Item::Restart | Item::Export | Item::Import | Item::Profile(_) | Item::SaveNow | Item::SaveLast => {}
        Item::StripColour(c) => {
            let choices = c.choices();
            strip::set_colour(s, c, choices[to.min(choices.len() - 1)]);
        }
        // (Switched, pressed, bound or stepped, not chosen from a list.)
        Item::MouseKeyboard | Item::Bind(_) | Item::ControlsReset | Item::StandardFps | Item::StripItem(_) | Item::StripOpacity => {}
        // (Stepped, not chosen from a list.)
        Item::Offset(_) | Item::PlaceReset => {}
    }
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
pub(super) fn act_on(s: &mut State, act: u32) {
    let tabs = tabs(s);
    let n = tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = s.menu.look.tab.min(n - 1);
    let tab = s.menu.look.tab;
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row[tab].min(list.len().saturating_sub(1));
    let armed = s.menu.note.as_deref() == Some(t("look.restart.again"));
    let armed_keys = s.menu.note.as_deref() == Some(t("controls.reset.again"));
    s.menu.note = None;
    // Reset the tab? Yes or no, nothing else.
    if s.menu.look.ask_reset {
        if act & CONFIRM != 0 {
            for item in &list {
                if let Item::Opt(o) = *item
                    && s.opts[o].env.is_none()
                {
                    menu::change(s, o, None);
                }
                if let Item::Runner(i) = *item
                    && super::runner::wanted(i) != Ok(0)
                {
                    s.menu.note = Some(super::runner::set(i, 0));
                }
            }
            // The F9 strip's figures and colours too, where the tab has them.
            if list.iter().any(|i| matches!(i, Item::StripItem(_))) && !strip::fixed(strip::ITEMS_VAR) {
                strip::reset_items(s);
            }
            for c in [Colour::Bg, Colour::Text] {
                if list.contains(&Item::StripColour(c)) && !strip::fixed(c.var()) {
                    strip::set_colour(s, c, Some(if c == Colour::Bg { larp_gpu::overlay::panels::DEFAULT_BG } else { larp_gpu::overlay::panels::DEFAULT_TEXT }));
                }
            }
            if list.contains(&Item::StripOpacity) && !strip::fixed(strip::OPACITY_VAR) {
                strip::set_opacity(s, larp_gpu::overlay::panels::DEFAULT_BG_OPACITY);
            }
            s.menu.look.ask_reset = false;
        } else if act & BACK != 0 {
            s.menu.look.ask_reset = false;
        }
        return;
    }
    // Choosing from the row's list: up and down move, Enter takes, back leaves.
    if let Some(k) = s.menu.look.choosing {
        let Some((n, _)) = list.get(at).and_then(|i| values_of(s, i)) else {
            s.menu.look.choosing = None;
            return;
        };
        if act & UP != 0 {
            s.menu.look.choosing = Some((k + n - 1) % n);
        } else if act & DOWN != 0 {
            s.menu.look.choosing = Some((k + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            set_to(s, list[at], k);
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.look.row[tab] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.look.row[tab] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.look.tab = (tab + n - 1) % n;
    } else if act & NEXT_PAGE != 0 {
        s.menu.look.tab = (tab + 1) % n;
    } else if act & RESET_ALL != 0 {
        s.menu.look.ask_reset = true;
    } else if act & CONFIRM != 0
        && !s.menu.look.pad
        && let Some(&Item::StripColour(c)) = list.get(at)
        && !strip::fixed(c.var())
    {
        // On the keyboard, a colour's code is typed (a pad chooses from the palette's list).
        s.menu.typing = Some(strip::Typing { colour: Some(c), digits: String::new() });
        s.menu.note = Some(t("look.strip.typing").to_owned());
    } else if act & CONFIRM != 0
        && let Some((n, now)) = list.get(at).and_then(|i| values_of(s, i))
        && n > 2
    {
        s.menu.look.choosing = Some(now);
    } else if act & (LEFT | RIGHT | CONFIRM | RESET) != 0 {
        let back = act & LEFT != 0;
        match list.get(at) {
            Some(Item::Export) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::export(s));
                }
            }
            Some(Item::Import) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::start_import(s));
                }
            }
            Some(Item::Restart) => {
                if act & CONFIRM != 0 {
                    if !armed {
                        s.menu.note = Some(t("look.restart.again").to_owned());
                    } else if !super::extra::restart() {
                        s.menu.note = Some(t("look.restart.failed").to_owned());
                    }
                }
            }
            Some(Item::MouseKeyboard) if mouse::controls_mode() == mouse::ControlsMode::Pad => {
                s.menu.note = Some(larp_core::i18n::format("look.start.fixed_by", &[&"LARP_CONTROLS"]));
            }
            Some(Item::MouseKeyboard) => {
                let on = mouse::live_enabled();
                let to = if act & RESET != 0 { true } else { !on };
                if to != on {
                    menu::apply_control_edit(s, menu::ControlEdit::Enabled(to));
                }
            }
            Some(Item::ControlsProfile) => {
                let n = mouse::Profile::ALL.len();
                let now = profile_index();
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                menu::apply_control_edit(s, menu::ControlEdit::Profile(mouse::Profile::ALL[to]));
            }
            Some(&Item::Bind(i)) => {
                if act & CONFIRM != 0 {
                    menu::start_rebind(s, i);
                } else if act & RESET != 0 {
                    s.menu.note = Some(bind_default(i));
                }
            }
            Some(&Item::StripItem(_)) if strip::fixed(strip::ITEMS_VAR) => {
                s.menu.note = Some(larp_core::i18n::format("look.start.fixed_by", &[&strip::ITEMS_VAR]));
            }
            Some(&Item::StripItem(item)) => {
                if s.menu.coarse && act & (LEFT | RIGHT) != 0 {
                    // Shift or a trigger with left or right: the figure a place earlier or later.
                    if !strip::shift(s, item, if back { -1 } else { 1 }) {
                        s.menu.note = Some(t("look.strip.items.end").to_owned());
                    }
                } else if act & RESET != 0 {
                    let default = larp_gpu::overlay::panels::DEFAULT_ITEMS.contains(&item);
                    if strip::items().contains(&item) != default && !strip::toggle(s, item) {
                        s.menu.note = Some(t("look.strip.items.last").to_owned());
                    }
                } else if !strip::toggle(s, item) {
                    s.menu.note = Some(t("look.strip.items.last").to_owned());
                }
            }
            Some(&Item::StripColour(c)) if strip::fixed(c.var()) => {
                s.menu.note = Some(larp_core::i18n::format("look.start.fixed_by", &[&c.var()]));
            }
            Some(&Item::StripColour(c)) => {
                if act & RESET != 0 {
                    let default = if c == Colour::Bg { larp_gpu::overlay::panels::DEFAULT_BG } else { larp_gpu::overlay::panels::DEFAULT_TEXT };
                    strip::set_colour(s, c, Some(default));
                } else if act & (LEFT | RIGHT) != 0 {
                    strip::cycle(s, c, if back { -1 } else { 1 });
                }
            }
            Some(Item::StripOpacity) if strip::fixed(strip::OPACITY_VAR) => {
                s.menu.note = Some(larp_core::i18n::format("look.start.fixed_by", &[&strip::OPACITY_VAR]));
            }
            Some(Item::StripOpacity) => {
                if act & RESET != 0 {
                    strip::set_opacity(s, larp_gpu::overlay::panels::DEFAULT_BG_OPACITY);
                } else if act & (LEFT | RIGHT) != 0 {
                    let by = if s.menu.coarse { strip::OPACITY_LARGE_STEP } else { strip::OPACITY_STEP };
                    strip::step_opacity(s, if back { -by } else { by });
                }
            }
            Some(&item @ (Item::ControlsReset | Item::StandardFps)) => {
                if act & CONFIRM != 0 {
                    if !armed_keys {
                        s.menu.note = Some(t("controls.reset.again").to_owned());
                    } else {
                        let edit = if item == Item::ControlsReset { menu::ControlEdit::ResetDefaults } else { menu::ControlEdit::StandardFps };
                        menu::apply_control_edit(s, edit);
                    }
                }
            }
            Some(&Item::Profile(i)) => {
                if act & (CONFIRM | RIGHT) != 0 {
                    s.menu.note = Some(super::profiles::apply(s, i));
                }
            }
            Some(Item::SaveNow) => {
                if act & CONFIRM != 0 {
                    if crate::save_assist::takes_input() {
                        // Asked once the menu is closed and the title runs again.
                        crate::save_assist::request_after_menu();
                        menu::close(s);
                    } else {
                        s.menu.note = Some(t("t2.save.now.off").to_owned());
                    }
                }
            }
            Some(Item::SaveLast) => {}
            Some(&Item::Runner(i)) => {
                let n = super::runner::OPTIONS[i].values.len();
                let now = super::runner::wanted(i).unwrap_or(0);
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                if to != now || super::runner::wanted(i).is_err() {
                    s.menu.note = Some(super::runner::set(i, to));
                }
            }
            Some(Item::Text) => {
                let now = TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0);
                let n = TEXTS.len();
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0));
            }
            Some(Item::Heap) => {
                if act & RESET == 0 {
                    let now = super::extra::asked().or(super::extra::heap().flatten());
                    let to = match now {
                        Some(1024) if !back => 2048,
                        Some(2048) if back => 1024,
                        Some(mb @ (1024 | 2048)) => mb,
                        _ => if back { 2048 } else { 1024 },
                    };
                    if Some(to) != now && !super::extra::set_heap(to) {
                        s.menu.note = Some(t("look.heap.refused").to_owned());
                    }
                }
            }
            Some(&Item::Start(i)) if super::extra::STARTS[i].key == "graphics_preset" => {
                if act & CONFIRM != 0 {
                    super::extra::toggle_performance_preset(s);
                } else if act & RIGHT != 0 {
                    super::extra::apply_performance_preset(s);
                } else if act & (RESET | LEFT) != 0 {
                    super::extra::restore_performance_preset(s);
                }
            }
            Some(&Item::Start(i)) if super::extra::fixed(i) => {
                s.menu.note = Some(t("look.start.fixed").to_owned());
            }
            Some(&Item::Offset(axis)) if position::fixed(axis) => {
                s.menu.note = Some(t("look.start.fixed").to_owned());
            }
            Some(&Item::Offset(axis)) => {
                if act & RESET != 0 {
                    if position::kept(s, axis) != 0 {
                        position::set(s, axis, 0);
                    }
                } else if act & (LEFT | RIGHT) != 0 {
                    let by = if s.menu.coarse { position::LARGE_STEP } else { position::STEP };
                    position::step(s, axis, if back { -by } else { by });
                }
            }
            Some(Item::PlaceReset) => {
                if act & CONFIRM != 0 {
                    position::reset(s);
                    s.menu.note = Some(t("look.place.reset.done").to_owned());
                }
            }
            Some(&Item::Start(i)) => {
                let n = super::extra::STARTS[i].values.len();
                let now = super::extra::current(s, i);
                // (The default is not always the first: the panels' size has 100 % in the middle.)
                let default = super::extra::default_of(&super::extra::STARTS[i]);
                let to = if act & RESET != 0 { default } else if back { (now + n - 1) % n } else { (now + 1) % n };
                super::extra::set(s, i, to);
            }
            Some(Item::See) => {
                let now = menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(2);
                let count = menu::SEES.len();
                let to = if act & RESET != 0 {
                    menu::SEE_DEFAULT
                } else {
                    menu::SEES[if back { (now + count - 1) % count } else { (now + 1) % count }]
                };
                menu::set_see(s, to);
            }
            Some(Item::Console) if menu::console_fixed() => {
                s.menu.note = Some(t("look.console.cli").to_owned());
            }
            Some(Item::Console) => {
                if act & RESET == 0 || menu::series_s(s) {
                    menu::switch_console(s);
                }
            }
            Some(Item::KeyboardDriving) => {
                let now = usize::from(mouse::keyboard_driving_wanted());
                let to = if act & RESET != 0 { 0 } else { 1 - now };
                if to != now {
                    menu::set_keyboard_driving(s, to != 0);
                }
            }
            Some(&Item::Opt(o)) => match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
                Some(var) => s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var])),
                None if act & RESET != 0 => menu::change(s, o, None),
                None => {
                    let count = s.opts[o].def.choices.len() + 1;
                    let now = menu::index(s.opts[o].wanted);
                    let next = if back { (now + count - 1) % count } else { (now + 1) % count };
                    menu::change(s, o, menu::pick(next));
                }
            },
            None => {}
        }
    } else if act & BACK != 0 {
        menu::close(s);
    }
}

/// A row's control at the right of the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    /// Off or on, as a switch.
    Switch(bool),
    /// One of a list: the value, its place ("2 / 5") and both arrows.
    Choice,
    /// A colour: its name and a square of it (none: no colour).
    Swatch(Option<[u8; 3]>),
}

/// A line of the list as it is laid out.
#[derive(Clone)]
enum Line {
    Heading,
    Row { label: String, value: String, values: Vec<String>, control: Control, dim: bool, pending: bool },
}

/// What the menu shows, read from the state under its lock, so that the painting (on the
/// panel's own thread) needs nothing of it.
#[derive(Clone)]
struct View {
    lines: Vec<Line>,
    picked: usize,
    help_text: String,
    options: Vec<(String, bool)>,
    /// The option the cursor is on while a value is chosen from the list.
    pub(super) choosing: Option<usize>,
    notes: Vec<String>,
    foot_note: Option<String>,
    ask_reset: bool,
    see: u8,
    /// The text's own scale (letters and button prompts, not the layout).
    text: f32,
}

/// The sizes of the menu's text: kept value, message key, scale.
const TEXTS: [(&str, &str, f32); 4] =
    [("small", "look.text.small", 1.0), ("medium", "look.text.medium", 1.12), ("large", "look.text.large", 1.25), ("xlarge", "look.text.xlarge", 1.4)];

fn text_size(s: &State) -> (&'static str, &'static str, f32) {
    let kept = menu::value(s, "text");
    TEXTS.iter().copied().find(|t| Some(t.0) == kept.as_deref()).unwrap_or(TEXTS[0])
}

/// The text size kept in the menu's file, by its name (`small` when none).
pub(super) fn text_name(s: &State) -> &'static str {
    text_size(s).0
}

/// The names of the text sizes, the default first.
pub(super) fn text_names() -> Vec<&'static str> {
    TEXTS.iter().map(|t| t.0).collect()
}

fn heap_name(mb: Option<u32>) -> String {
    match mb {
        Some(mb) => format!("{mb} MiB"),
        None => format!("512 MiB ({})", t("look.heap.driver_default")),
    }
}

fn console_name(series_s: bool) -> &'static str {
    if series_s { "Xbox Series S" } else { "Xbox Series X" }
}

fn view(s: &State) -> View {
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    for section in &tabs[tab].sections {
        lines.push(Line::Heading);
        for item in &section.items {
            if n == at {
                picked = lines.len();
            }
            n += 1;
            lines.push(match *item {
                Item::MouseKeyboard => {
                    let on = mouse::live_enabled();
                    Line::Row {
                        label: t("controls.enabled.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: mouse::controls_mode() == mouse::ControlsMode::Pad,
                        pending: false,
                    }
                }
                Item::ControlsProfile => {
                    let values: Vec<String> = mouse::Profile::ALL.iter().map(|&p| profile_name(p)).collect();
                    Line::Row {
                        label: t("controls.profile.label").to_owned(),
                        value: values[profile_index()].clone(),
                        values,
                        control: Control::Choice,
                        dim: false,
                        pending: false,
                    }
                }
                Item::Bind(i) => {
                    let value = if s.menu.rebind.is_some_and(|r| r.control_idx == i) {
                        t("controls.rebind.press").to_owned()
                    } else {
                        binding_name(i)
                    };
                    Line::Row { label: control_label(i), values: vec![value.clone()], value, control: Control::Choice, dim: false, pending: false }
                }
                Item::StripItem(it) => Line::Row {
                    label: t(&format!("look.strip.item.{}", it.name())).to_owned(),
                    value: String::new(),
                    values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                    control: Control::Switch(strip::items().contains(&it)),
                    dim: strip::fixed(strip::ITEMS_VAR),
                    pending: false,
                },
                Item::StripColour(c) => {
                    let typing = s.menu.typing.as_ref().filter(|ty| ty.colour == Some(c));
                    let now = strip::colour(c);
                    let (value, shown) = match typing {
                        Some(ty) => (ty.shown(), larp_gpu::overlay::panels::colour_of(&ty.digits).or(now)),
                        None => (strip::colour_name(now), now),
                    };
                    Line::Row {
                        label: t(c.label()).to_owned(),
                        value,
                        values: c.choices().into_iter().map(strip::colour_name).collect(),
                        control: Control::Swatch(shown),
                        dim: strip::fixed(c.var()),
                        pending: false,
                    }
                }
                Item::StripOpacity => {
                    let value = format!("{} %", strip::opacity());
                    Line::Row {
                        label: t("look.strip.opacity.label").to_owned(),
                        values: vec![value.clone(), String::new()],
                        value,
                        control: Control::Choice,
                        dim: strip::fixed(strip::OPACITY_VAR),
                        pending: false,
                    }
                }
                Item::ControlsReset | Item::StandardFps => {
                    let (label, value) = if *item == Item::ControlsReset {
                        ("controls.reset.label", "controls.reset.value")
                    } else {
                        ("controls.fps.label", "controls.fps.value")
                    };
                    Line::Row {
                        label: t(label).to_owned(),
                        value: t(value).to_owned(),
                        values: vec![t(value).to_owned()],
                        control: Control::Choice,
                        dim: false,
                        pending: false,
                    }
                }
                Item::Profile(i) => {
                    let (name, on) = super::profiles::with(|list| {
                        list.get(i).map(|p| (p.name.clone(), super::profiles::active(s, p))).unwrap_or_default()
                    });
                    let value = t(if on { "t2.profile.active" } else { "t2.profile.apply" }).to_owned();
                    Line::Row { label: name, values: vec![value.clone()], value, control: Control::Choice, dim: false, pending: false }
                }
                Item::SaveNow => Line::Row {
                    label: t("t2.save.now.label").to_owned(),
                    value: t("t2.save.now.value").to_owned(),
                    values: vec![t("t2.save.now.value").to_owned()],
                    control: Control::Choice,
                    dim: !crate::save_assist::takes_input(),
                    pending: false,
                },
                Item::SaveLast => {
                    let value = last_save_text();
                    Line::Row { label: t("t2.save.last.label").to_owned(), values: vec![value.clone()], value, control: Control::Choice, dim: false, pending: false }
                }
                Item::Runner(i) => {
                    let o = &super::runner::OPTIONS[i];
                    let values: Vec<String> = (0..o.values.len()).map(|j| o.value_name(j).to_owned()).collect();
                    let wanted = super::runner::wanted(i);
                    let pending = wanted != super::runner::running(i);
                    pending_any |= pending;
                    Line::Row {
                        label: o.label().to_owned(),
                        value: match &wanted {
                            Ok(j) => values[*j].clone(),
                            Err(raw) => raw.clone(),
                        },
                        values,
                        control: Control::Choice,
                        dim: false,
                        pending,
                    }
                }
                Item::Export => Line::Row {
                    label: t("look.share.export.label").to_owned(),
                    value: t("look.share.export.value").to_owned(),
                    values: vec![t("look.share.export.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Import => Line::Row {
                    label: t("look.share.import.label").to_owned(),
                    value: t("look.share.import.value").to_owned(),
                    values: vec![t("look.share.import.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Restart => Line::Row {
                    label: t("look.restart.label").to_owned(),
                    value: t("look.restart.value").to_owned(),
                    values: vec![t("look.restart.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::KeyboardDriving => {
                    let on = mouse::keyboard_driving_wanted();
                    let pending = on != crate::vehicle::keyboard_driving();
                    pending_any |= pending;
                    Line::Row {
                        label: t("controls.keyboard_driving.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: false,
                        pending,
                    }
                }
                Item::Text => Line::Row {
                    label: t("look.text.label").to_owned(),
                    value: t(text_size(s).1).to_owned(),
                    values: TEXTS.iter().map(|x| t(x.1).to_owned()).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Heap => {
                    let read = super::extra::heap();
                    let pending = super::extra::asked().is_some_and(|a| Some(Some(a)) != read);
                    pending_any |= pending;
                    let shown = super::extra::asked().map(Some).or(read);
                    Line::Row {
                        label: t("look.heap.label").to_owned(),
                        value: shown.map_or_else(|| t("look.heap.unknown").to_owned(), heap_name),
                        values: super::extra::HEAPS.iter().map(|&mb| heap_name(Some(mb))).collect(),
                        control: Control::Choice,
                        dim: read.is_none(),
                        pending,
                    }
                }
                Item::Start(i) => {
                    let o = &super::extra::STARTS[i];
                    let at = super::extra::current(s, i);
                    let fixed = super::extra::fixed(i);
                    let values: Vec<String> = o.values.iter().map(|v| super::extra::name(v.1).to_owned()).collect();
                    let off_on = o.values.len() == 2 && o.values.iter().all(|v| v.1.starts_with("menu.choice.o"));
                    Line::Row {
                        label: t(&format!("look.start.{}.label", o.key)).to_owned(),
                        value: values[at].clone(),
                        control: if off_on { Control::Switch(o.values[at].1 == "menu.choice.on") } else { Control::Choice },
                        values,
                        dim: fixed,
                        pending: false,
                    }
                }
                Item::Offset(axis) => {
                    let value = position::text(position::shown(s, axis));
                    Line::Row {
                        label: t(axis.label()).to_owned(),
                        values: vec![value.clone()],
                        value,
                        control: Control::Choice,
                        dim: position::fixed(axis),
                        pending: false,
                    }
                }
                Item::PlaceReset => Line::Row {
                    label: t("look.place.reset.label").to_owned(),
                    value: t("look.place.reset.value").to_owned(),
                    values: vec![t("look.place.reset.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::See => Line::Row {
                    label: t("look.see.label").to_owned(),
                    value: format!("{} %", menu::see(s)),
                    values: menu::SEES.iter().map(|v| format!("{v} %")).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Console => {
                    let chosen = menu::series_s(s);
                    let running = crate::console::current() == crate::console::Console::SeriesS;
                    let pending = !menu::console_fixed() && chosen != running;
                    pending_any |= pending;
                    Line::Row {
                        label: t("look.console.label").to_owned(),
                        value: console_words[usize::from(chosen)].clone(),
                        values: console_words.to_vec(),
                        control: Control::Choice,
                        dim: menu::console_fixed(),
                        pending,
                    }
                }
                Item::Opt(o) => {
                    let opt = &s.opts[o];
                    let label = menu::setting_label(opt.def).to_owned();
                    match &opt.env {
                        Some((text, _)) => Line::Row {
                            label,
                            value: text.clone(),
                            values: vec![text.clone()],
                            control: Control::Choice,
                            dim: true,
                            pending: false,
                        },
                        None => {
                            let values: Vec<String> = std::iter::once(opt.display_text(None))
                                .chain((0..opt.def.choices.len()).map(|i| opt.display_text(Some(i))))
                                .collect();
                            let texts: Vec<&str> = opt.def.choices.iter().map(|c| c.text).collect();
                            let control = match opt.wanted {
                                Some(i) if texts == ["off", "on"] => Control::Switch(i == 1),
                                _ => Control::Choice,
                            };
                            let pending = opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_));
                            pending_any |= pending;
                            let values: Vec<String> = values.into_iter().enumerate().map(|(j, v)| with_size(s, opt, j.checked_sub(1), v)).collect();
                            let value = with_size(s, opt, opt.wanted, opt.display_text(opt.wanted));
                            Line::Row { label, value, values, control, dim: unused(s, opt), pending }
                        }
                    }
                }
            });
        }
    }
    // (The row's own name heads its help: [`t2view`] takes it from the row.)
    let (_, help_text, options, mut notes) = match list.get(at) {
        Some(Item::MouseKeyboard) => {
            let mut notes = Vec::new();
            if mouse::controls_mode() == mouse::ControlsMode::Pad {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&"LARP_CONTROLS"]));
            }
            (
                t("controls.enabled.label").to_owned(),
                t("controls.enabled.about").to_owned(),
                vec![(t("menu.choice.off").to_owned(), !mouse::live_enabled()), (t("menu.choice.on").to_owned(), mouse::live_enabled())],
                notes,
            )
        }
        Some(Item::ControlsProfile) => (
            t("controls.profile.label").to_owned(),
            t("controls.profile.about").to_owned(),
            mouse::Profile::ALL.iter().map(|&p| (profile_name(p), p == mouse::profile())).collect(),
            vec![larp_core::i18n::format("controls.file", &[&mouse::controls_path().display()])],
        ),
        Some(&Item::Bind(i)) => {
            let meta = &mouse::CONTROLS[i];
            let default = if meta.default_text == "none" { t("controls.unbound").to_owned() } else { meta.default_text.to_owned() };
            let notes = vec![
                larp_core::i18n::format("controls.bind.default", &[&default]),
                larp_core::i18n::format("controls.file", &[&mouse::controls_path().display()]),
            ];
            (control_label(i), control_about(i), Vec::new(), notes)
        }
        Some(&Item::StripItem(it)) => {
            let names: Vec<String> = strip::items().iter().map(|i| t(&format!("look.strip.short.{}", i.name())).to_owned()).collect();
            let mut notes = vec![larp_core::i18n::format("look.strip.items.order", &[&names.join(" · ")])];
            if strip::fixed(strip::ITEMS_VAR) {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&strip::ITEMS_VAR]));
            }
            let about = format!("{} {}", t(&format!("look.strip.item.{}.about", it.name())), t("look.strip.items.about"));
            (t(&format!("look.strip.item.{}", it.name())).to_owned(), about, Vec::new(), notes)
        }
        Some(&Item::StripColour(c)) => {
            let now = strip::colour(c);
            let options = c.choices().into_iter().map(|x| (strip::colour_name(x), x == now)).collect();
            let mut notes = vec![larp_core::i18n::format(
                "look.strip.code",
                &[&now.map_or_else(|| t("look.strip.none").to_owned(), larp_gpu::overlay::panels::colour_text)],
            )];
            if strip::fixed(c.var()) {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&c.var()]));
            }
            (t(c.label()).to_owned(), t(c.about()).to_owned(), options, notes)
        }
        Some(Item::StripOpacity) => {
            let mut notes = Vec::new();
            if strip::fixed(strip::OPACITY_VAR) {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&strip::OPACITY_VAR]));
            }
            (t("look.strip.opacity.label").to_owned(), t("look.strip.opacity.about").to_owned(), Vec::new(), notes)
        }
        Some(&item @ (Item::ControlsReset | Item::StandardFps)) => {
            let (label, about) = if item == Item::ControlsReset {
                ("controls.reset.label", "controls.reset.about")
            } else {
                ("controls.fps.label", "controls.fps.about")
            };
            (t(label).to_owned(), t(about).to_owned(), Vec::new(), Vec::new())
        }
        Some(&Item::Profile(i)) => {
            let notes = super::profiles::with(|list| list.get(i).map(|p| super::profiles::summary(s, p)).unwrap_or_default());
            let mut lines = vec![t("t2.profile.sets").to_owned()];
            lines.extend(notes.into_iter().map(|n| format!("\t{n}")));
            let name = super::profiles::with(|list| list.get(i).map(|p| p.name.clone()).unwrap_or_default());
            (name, t("t2.profile.about").to_owned(), Vec::new(), lines)
        }
        Some(Item::SaveNow) => {
            let notes = if crate::save_assist::takes_input() { Vec::new() } else { vec![t("t2.save.now.off").to_owned()] };
            (t("t2.save.now.label").to_owned(), t("t2.save.now.about").to_owned(), Vec::new(), notes)
        }
        Some(Item::SaveLast) => (t("t2.save.last.label").to_owned(), t("t2.save.last.about").to_owned(), Vec::new(), Vec::new()),
        Some(&Item::Runner(i)) => {
            let o = &super::runner::OPTIONS[i];
            let wanted = super::runner::wanted(i);
            let options = (0..o.values.len()).map(|j| (o.value_name(j).to_owned(), wanted == Ok(j))).collect();
            let running = match super::runner::running(i) {
                Ok(j) => o.value_name(j).to_owned(),
                Err(raw) => raw,
            };
            let notes = vec![
                format!("{}\t{}", t("t2.badge.next"), larp_core::i18n::format("menu.status.this_run", &[&running])),
                format!("\t{}", larp_core::i18n::format("t2.runner.file", &[&o.key])),
            ];
            (o.label().to_owned(), o.help().to_owned(), options, notes)
        }
        Some(Item::Export) => (
            t("look.share.export.label").to_owned(),
            larp_core::i18n::format("look.share.export.about", &[&super::share::FILE_NAME]),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Import) => (
            t("look.share.import.label").to_owned(),
            t("look.share.import.about").to_owned(),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Restart) => (
            t("look.restart.label").to_owned(),
            t("look.restart.about").to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(Item::KeyboardDriving) => (
            t("controls.keyboard_driving.label").to_owned(),
            t("controls.about.keyboard_driving").to_owned(),
            vec![
                (t("menu.choice.off").to_owned(), !mouse::keyboard_driving_wanted()),
                (t("menu.choice.on").to_owned(), mouse::keyboard_driving_wanted()),
            ],
            Vec::new(),
        ),
        Some(Item::Text) => (
            t("look.text.label").to_owned(),
            t("look.text.about").to_owned(),
            TEXTS.iter().map(|x| (t(x.1).to_owned(), x.0 == text_size(s).0)).collect(),
            Vec::new(),
        ),
        Some(Item::Heap) => {
            let read = super::extra::heap();
            let mut notes = vec![t("look.heap.admin").to_owned()];
            if read.is_none() {
                notes.push(t("look.heap.unknown").to_owned());
            }
            if let Some(a) = super::extra::asked() {
                notes.push(format!("\t{}", larp_core::i18n::format("look.heap.asked", &[&heap_name(Some(a))])));
            }
            (
                t("look.heap.label").to_owned(),
                t("look.heap.about").to_owned(),
                super::extra::HEAPS.iter().map(|&mb| (heap_name(Some(mb)), read == Some(Some(mb)))).collect(),
                notes,
            )
        }
        Some(&Item::Start(i)) => {
            let o = &super::extra::STARTS[i];
            let at = super::extra::current(s, i);
            let mut notes = if matches!(o.key, "display_mode" | "graphics_preset") || o.key.starts_with("panel_") {
                Vec::new()
            } else {
                vec![t("look.console.next").to_owned()]
            };
            if super::extra::fixed(i) {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&o.first.unwrap_or("")]));
            }
            (
                t(&format!("look.start.{}.label", o.key)).to_owned(),
                t(&format!("look.start.{}.about", o.key)).to_owned(),
                o.values.iter().enumerate().map(|(j, v)| (super::extra::name(v.1).to_owned(), j == at)).collect(),
                notes,
            )
        }
        Some(&Item::Offset(axis)) => {
            // How far it goes on this output, once the panel was placed on it.
            let mut notes: Vec<String> = position::reach_seen(axis)
                .map(|(least, most)| larp_core::i18n::format("look.offset.range", &[&position::text(least), &position::text(most)]))
                .into_iter()
                .collect();
            if position::fixed(axis) {
                notes.push(larp_core::i18n::format("look.start.fixed_by", &[&axis.var()]));
            }
            (t(axis.label()).to_owned(), t(axis.about()).to_owned(), Vec::new(), notes)
        }
        Some(Item::PlaceReset) => (t("look.place.reset.label").to_owned(), t("look.place.reset.about").to_owned(), Vec::new(), Vec::new()),
        Some(Item::See) => (
            t("look.see.label").to_owned(),
            t("look.see.about").to_owned(),
            menu::SEES.iter().map(|&v| (format!("{v} %"), v == menu::see(s))).collect(),
            Vec::new(),
        ),
        Some(Item::Console) => {
            let chosen = menu::series_s(s);
            let running = crate::console::current() == crate::console::Console::SeriesS;
            let mut notes = vec![t("look.console.next").to_owned()];
            if menu::console_fixed() {
                notes.push(t("look.console.cli").to_owned());
            }
            notes.push(format!("\t{}", larp_core::i18n::format("menu.status.this_run", &[&console_name(running)])));
            (
                t("look.console.label").to_owned(),
                t("look.console.about").to_owned(),
                vec![(console_words[0].clone(), !chosen), (console_words[1].clone(), chosen)],
                notes,
            )
        }
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            // The default named for whose it is: the game's or the layer's.
            let layer = opt.def.target.layer_default().is_some();
            let short = larp_core::i18n::text(if layer { "menu.value.default" } else { "menu.value.title" });
            let shown = opt.display_text(None);
            let whose = t(if layer { "look.default.layer_name" } else { "look.default.title_name" });
            // "Default (Larp): DLSS ...", the value known after a colon.
            let detail = shown.strip_prefix(short).map(str::trim).and_then(|d| d.strip_prefix('(')).and_then(|d| d.strip_suffix(')'));
            let default_text = match detail {
                Some(d) if !d.is_empty() => format!("{whose}: {d}"),
                _ => whose.to_owned(),
            };
            let mut options = vec![(with_size(s, opt, None, default_text), opt.wanted.is_none())];
            options.extend((0..opt.def.choices.len()).map(|i| (with_size(s, opt, Some(i), opt.display_text(Some(i))), opt.wanted == Some(i))));
            let mut notes = Vec::new();
            if matches!(opt.def.key, "scaling_mode" | "upscaler_mode") {
                let (w, h) = output_size(s);
                notes.push(larp_core::i18n::format("look.res.output", &[&format!("{w} × {h}")]));
                if unused(s, opt) {
                    notes.push(t(if opt.def.key == "scaling_mode" { "look.res.unused_upscaler" } else { "look.res.needs_upscaler" }).to_owned());
                }
            }
            match (&opt.env, opt.def.env) {
                (Some((text, _)), Some(var)) => notes.push(larp_core::i18n::format("menu.effect.env", &[&var, text])),
                _ => {
                    let when = opt.when(s.live);
                    let soon = matches!(when, When::Now | When::Reset);
                    let running = if opt.wanted != opt.running && !soon {
                        larp_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    // A line after a tab: plain help under the pink note, in white.
                    notes.push(format!("{}\t{running}", super::file::when_localized(when)));
                }
            }
            if opt.env.is_none() {
                // What the first value, the default, is.
                let key = if opt.def.target.layer_default().is_some() { "look.default.layer" } else { "look.default.title" };
                notes.push(format!("	{}", t(key)));
            }
            if s.manager.is_none() && opt.def.target.in_block() {
                notes.push(t("menu.status.no_hooks").to_owned());
            }
            (menu::setting_label(opt.def).to_owned(), menu::setting_about(opt.def).to_owned(), options, notes)
        }
        None => (String::new(), String::new(), Vec::new(), Vec::new()),
    };
    if tabs[tab].sections.iter().any(|s| s.title == "look.section.untested") {
        notes.push(format!("\t{}", t("menu.page_about.untested")));
    }
    let foot_note = match &s.menu.note {
        Some(note) => Some(note.clone()),
        None if pending_any => Some(t("look.pending_restart").to_owned()),
        None => None,
    };
    View {
        lines,
        picked,
        help_text,
        options,
        choosing: s.menu.look.choosing,
        notes,
        foot_note,
        ask_reset: s.menu.look.ask_reset,
        see: menu::see(s),
        text: text_size(s).2,
    }
}

/// The place of the keys' layout now in `mouse::Profile::ALL`.
fn profile_index() -> usize {
    mouse::Profile::ALL.iter().position(|&p| p == mouse::profile()).unwrap_or(0)
}

/// A keys' layout by its name as shown.
pub(super) fn profile_name(p: mouse::Profile) -> String {
    let key = format!("controls.profile.{}", p.as_str());
    larp_core::i18n::lookup(&key).map_or_else(|| p.label().to_owned(), str::to_owned)
}

/// The name of one of the keys (`mouse::CONTROLS`, by its place) as shown.
pub(super) fn control_label(i: usize) -> String {
    let meta = &mouse::CONTROLS[i];
    larp_core::i18n::lookup(&format!("controls.bind.{}.label", meta.key)).unwrap_or(meta.label).to_owned()
}

/// What one of the keys does, as its help says.
fn control_about(i: usize) -> String {
    let meta = &mouse::CONTROLS[i];
    larp_core::i18n::lookup(&format!("controls.bind.{}.about", meta.key)).unwrap_or(meta.about).to_owned()
}

/// The keys bound to one of the controls, as its row shows them ("None" for none).
fn binding_name(i: usize) -> String {
    let shown = mouse::format_binding(mouse::CONTROLS[i].key);
    if shown == "(unbound)" { t("controls.unbound").to_owned() } else { shown }
}

/// One of the keys back to the Modern PC layout's key for it (none for a key that layout leaves
/// unbound); what was done, as the menu's note.
fn bind_default(i: usize) -> String {
    let meta = &mouse::CONTROLS[i];
    let label = control_label(i);
    let done = match mouse::parse_vk(meta.default_text) {
        Some(vk) if meta.default_text != "none" => mouse::rebind_control(meta.key, vk).map(|(name, _)| name),
        _ => mouse::clear_control(meta.key).map(|_| t("controls.unbound").to_owned()),
    };
    match done {
        Ok(name) => larp_core::i18n::format("controls.rebind.default", &[&label, &name]),
        Err(e) => larp_core::i18n::format("controls.rebind.not_saved", &[&label, &e]),
    }
}

fn opt_of<'a>(s: &'a State, key: &str) -> Option<&'a super::Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

/// The value an option has in the file (the environment's first), if any.
fn value_of(opt: &super::Opt) -> Option<f64> {
    match &opt.env {
        Some((_, v)) => Some(*v),
        None => opt.wanted.map(|i| opt.def.choices[i].value),
    }
}

/// The output size chosen (at the next start), else the console's default.
fn output_size(s: &State) -> (u32, u32) {
    match opt_of(s, "resolution").and_then(value_of) {
        Some(v) => larp_game::settings::size_of(v),
        None if crate::console::current() == crate::console::Console::SeriesS => (1920, 1080),
        None => (3840, 2160),
    }
}

/// Whether DLSS or FSR upscales (the default is the layer's DLSS or FSR).
fn upscaler_on(s: &State) -> bool {
    opt_of(s, "upscaler").and_then(value_of).is_none_or(|v| v != 0.0)
}

/// Whether the option does nothing as the others stand.
fn unused(s: &State, opt: &super::Opt) -> bool {
    match opt.def.key {
        "scaling_mode" => upscaler_on(s),
        "upscaler_mode" => !upscaler_on(s),
        _ => false,
    }
}

/// The render size of a value of the render scale or of the upscaler's mode,
/// after its name: "2/3 · 1280 × 720".
fn with_size(s: &State, opt: &super::Opt, pick: Option<usize>, text: String) -> String {
    let (w, h) = output_size(s);
    let size = match opt.def.key {
        "scaling_mode" => {
            let i = match pick {
                Some(i) => Some(i),
                None => opt.title.map(|v| v as usize),
            };
            i.and_then(|i| opt.def.choices.get(i)).and_then(|c| {
                let (a, b) = c.text.split_once('/')?;
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                Some(((w as f64 * a / b).round() as u32, (h as f64 * a / b).round() as u32))
            })
        }
        "upscaler_mode" => {
            let r = match &opt.env {
                Some((_, v)) => *v,
                None => pick.map_or(0.5, |i| opt.def.choices[i].value),
            };
            let side = |x: u32| (((x as f64 * r) / 16.0).round() as u32 * 16).max(16);
            Some((side(w), side(h)))
        }
        _ => None,
    };
    match size {
        Some((a, b)) => format!("{text} · {a} × {b}"),
        None => text,
    }
}

/// Shows the menu as it stands, from the next present on (T2's look, [`t2view`]). False if it
/// cannot be (no options read yet, or no picture).
pub(super) fn show(s: &State) -> bool {
    !s.opts.is_empty() && t2view::show(s)
}

/// The menu closes: its panel slides out.
pub(super) fn hide() {
    larp_gpu::overlay::t2::menu::hide_menu();
}

/// Whether the row `item` places, sizes or colours the F9 strip, or picks its figures: while it is
/// picked, the strip shows where it goes and as it will look.
fn places_panel(item: Item) -> bool {
    match item {
        Item::Offset(_) | Item::PlaceReset | Item::StripItem(_) | Item::StripColour(_) | Item::StripOpacity => true,
        Item::Start(i) => matches!(super::extra::STARTS[i].key, "panel_corner" | "panel_scale"),
        _ => false,
    }
}

/// The strip's preview as the menu stands (`larp_gpu::overlay::perf::preview`): shown, and
/// painted again, while one of the rows that place or size it is picked in the open menu; taken
/// away otherwise.
pub(super) fn sync_preview(s: &State) {
    let picked = || -> Option<Item> {
        let tabs = tabs(s);
        let tab = s.menu.look.tab.min(tabs.len().checked_sub(1)?);
        let list = rows(&tabs[tab]);
        let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().checked_sub(1)?);
        list.get(at).copied()
    };
    let wanted = super::menu_open() && !s.opts.is_empty() && picked().is_some_and(places_panel);
    larp_gpu::overlay::perf::preview(wanted);
}

/// The time since the last save the save assist saw, as the saves' row says it.
fn last_save_text() -> String {
    match crate::save_assist::last_save_ago() {
        None => t("t2.save.last.unknown").to_owned(),
        Some(None) => t("t2.save.last.none").to_owned(),
        Some(Some(ago)) if ago.as_secs() < 60 => t("t2.save.last.now").to_owned(),
        Some(Some(ago)) => larp_core::i18n::format("t2.save.last.ago", &[&(ago.as_secs() / 60)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untested_tabs() {
        assert_eq!(untested_tab("shadow_soft_shadows"), 1);
        assert_eq!(untested_tab("rt_local_shadows"), 1);
        assert_eq!(untested_tab("water_quality"), 3);
        assert_eq!(untested_tab("tex_lod_scale_hd"), 2);
        assert_eq!(untested_tab("lighting_quality"), 0);
    }

    #[test]
    fn controls_tab_includes_keyboard_driving_toggle() {
        let controls = LAYOUT
            .iter()
            .find(|(tab, _)| *tab == "look.tab.controls")
            .expect("controls tab");
        assert!(
            controls
                .1
                .iter()
                .any(|(_, items)| items.contains(&"*keyboard_driving"))
        );
    }

    /// The rows that place and size the performance panel sit together in the HUD tab, and each
    /// shows the strip while it is picked.
    #[test]
    fn the_panels_place_and_size_rows_sit_together_and_show_the_strip() {
        let hud = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.hud").expect("the HUD tab");
        let place = hud.1.iter().find(|(title, _)| *title == "look.section.panel_place").expect("its section");
        assert_eq!(place.1, ["+panel_corner", "*panel_x", "*panel_y", "+panel_scale", "*panel_reset"]);
        let start = |key: &str| Item::Start(super::super::extra::start(key).expect(key));
        for item in [start("panel_corner"), Item::Offset(Axis::X), Item::Offset(Axis::Y), start("panel_scale"), Item::PlaceReset] {
            assert!(places_panel(item), "{item:?}");
        }
        for item in [start("panel_shown"), Item::See, Item::Bind(0)] {
            assert!(!places_panel(item), "{item:?}");
        }
    }

    /// Left and right step the offset's row a pixel, ten with Shift or a trigger held, no
    /// further than the panels take; X (Space, a pad's X) puts it back at 0; each step is kept.
    #[test]
    fn the_offset_rows_step_by_one_or_ten_and_are_kept() {
        if position::fixed(Axis::X) {
            return; // LARP_PANEL_X set where the tests run: the row is fixed
        }
        let dir = std::env::temp_dir().join(format!("larp-look-offset-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let mut s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(""),
            opts: Vec::new(),
            menu: super::super::menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let all = tabs(&s);
        let tab = all.iter().position(|t| t.name == "look.tab.hud").expect("the HUD tab");
        let row = rows(&all[tab]).iter().position(|&i| i == Item::Offset(Axis::X)).expect("the offset's row");
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; all.len()];
        s.menu.look.row[tab] = row;
        let mut seen = Vec::new();
        act_on(&mut s, RIGHT);
        seen.push(position::kept(&s, Axis::X));
        s.menu.coarse = true;
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        seen.push(position::kept(&s, Axis::X));
        s.menu.coarse = false;
        act_on(&mut s, LEFT);
        seen.push(position::kept(&s, Axis::X));
        let file = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        act_on(&mut s, RESET);
        seen.push(position::kept(&s, Axis::X));
        let after = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(seen, [1, 21, 20, 0]);
        assert!(file.lines().any(|l| l == "panel_x = 20"), "{file:?}");
        assert!(!after.contains("panel_x"), "{after:?}");
    }
}
