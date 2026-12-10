//! What the settings menu shows and how its rows change: which tab and section a row is in, its
//! value and its values, what a press does to it, and what the row picked says. It is shown in
//! T2's Daddy's look ([`t2view`]): a panel on the right (`larp_gpu::overlay::t2::menu`), the tabs
//! down a column at its left, with the runner's additions: one-click profiles
//! (`super::profiles`), the saves (`crate::save_assist`), the runner's options
//! (`super::runner`) and the keys of the mouse and keyboard (`controls.ini`, through `mouse`).
//! The rows, their values and what changing them does are the menu's (`super::menu`).

mod search;
mod t2view;

use larp_game::settings::{Page, When};

use crate::modules::gameinput::mouse;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, SEARCH, UP};
use super::position::{self, Axis};
use super::strip::{self, Colour};

/// Where the cursor is in the menu.
#[derive(Default)]
pub(super) struct Place {
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Asking whether to reset the tab's options to their defaults.
    pub(super) ask_reset: bool,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
    /// That pad is a PlayStation one.
    pub(super) playstation: bool,
    /// The list's scroll the mouse wheel set (pixels of a 1080-line output); `None`: it follows
    /// the row picked.
    pub(super) scroll: Option<f32>,
    /// On the row picked: the value chosen with left and right and not applied yet (A applies it,
    /// B gives it up). In a run of profiles the cursor is on the profile chosen, and this says
    /// that it is not the one in place.
    pub(super) pending: Option<usize>,
    /// The search, while it is open.
    pub(super) search: Option<Search>,
}

/// The search over every tab's rows ([`search`]): what was typed, and where the cursor is.
#[derive(Default)]
pub(super) struct Search {
    pub(super) query: String,
    /// The cursor is in the field or on a quick filter (not among the rows).
    pub(super) in_field: bool,
    /// The quick filter the query was taken from.
    pub(super) chip: Option<usize>,
    /// The row picked among what was found.
    row: usize,
}

/// The quick filters under the search's field (a pad has no letters to type): the message of the
/// word each one looks for.
const CHIPS: [&str; 8] = [
    "t2.search.chip.fps",
    "t2.search.chip.dlss",
    "t2.search.chip.shadows",
    "t2.search.chip.sharpness",
    "t2.search.chip.display",
    "t2.search.chip.pad",
    "t2.search.chip.music",
    "t2.search.chip.saves",
];

/// How many rows the search shows at most (the best found).
const MOST_FOUND: usize = 60;

/// How long what is typed into the search can be.
const QUERY_MOST: usize = 40;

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

/// The tab of the untested options' section "Advanced graphics": the message of its name.
const TAB_ADVANCED: &str = "t2.tab.advanced";

/// The music's tab, between the saves and the runner's: the radio mode's options.
const TAB_MUSIC: &str = "t2.tab.music";

/// The options' places: tab, then its sections and their keys, in the order shown (the most used
/// first). A key that is not an option is passed over; `*name` is one of the menu's own rows
/// (`*binds`: every key of the mouse and keyboard; `*profiles`: every profile; `*untestedN`: the
/// untested options of [`untested_tab`]'s section N), `+name` one of the start options
/// (`super::extra`), `@LARP_X` one of the runner's (`@LARP_X*`: every one whose variable starts so;
/// `@cat:performance`, `@cat:stability`, `@cat:saves`: a category; `@rest`: those no place names).
/// Every option is in one place only: the first that names it.
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    (
        "t2.tab.graphics",
        &[
            ("t2.section.profiles", &["*profiles"]),
            (
                "t2.section.display",
                &["+display_mode", "resolution", "frame_rate", "sync_interval", "@LARP_NO_TEARING", "+stretch", "*console"],
            ),
            (
                "t2.section.dlss",
                &["upscaler", "scaling_mode", "upscaler_mode", "upscaler_sharpening", "@LARP_SHARPENING", "@LARP_DLSS_PRESET"],
            ),
            ("look.section.generation", &["frame_generation", "frame_generator", "+fg_backend", "+mfg_unlocker", "reflex"]),
            (
                "t2.section.quality",
                &[
                    "+graphics_preset",
                    "texture_detail",
                    "taa",
                    "motion_blur",
                    "motion_blur_limit",
                    "motion_blur_scale",
                    "depth_of_field",
                    "vignette",
                    "aim_vignette",
                    "dark_edges",
                    "heat_haze",
                ],
            ),
            ("t2.section.brightness", &["gamma", "exposure"]),
            (
                "t2.section.grade",
                &[
                    "color_grade",
                    "grade_mix",
                    "grade_exposure",
                    "grade_contrast",
                    "grade_saturation",
                    "grade_vibrance",
                    "grade_blues",
                    "grade_temperature",
                    "grade_tint",
                    "grade_shadows",
                    "grade_midtones",
                    "grade_highlights",
                    "grade_shadow_tone",
                    "grade_highlight_tone",
                ],
            ),
            ("t2.section.dlss5", &["@LARP_DLSS_NR*"]),
        ],
    ),
    (
        TAB_ADVANCED,
        &[
            ("t2.section.shadows", &["*untested0"]),
            ("t2.section.textures", &["*untested1"]),
            ("t2.section.water", &["*untested2"]),
            ("look.section.other", &["*untested3"]),
        ],
    ),
    (
        "look.tab.controls",
        &[
            ("look.section.pad", &["+controls", "+prompts", "+ds_triggers"]),
            ("t2.section.mnk", &["*mnk_enabled", "+sensitivity", "+invert_y", "+wheel_invert"]),
            ("look.section.keys", &["*controls_profile", "*binds", "*controls_reset", "*controls_fps"]),
            ("t2.section.camera_vehicle", &["first_person", "+vehicle_auto_center", "*keyboard_driving"]),
        ],
    ),
    (
        "t2.tab.interface",
        &[
            ("look.section.panels", &["+panel_shown", "+perf_overlay"]),
            ("look.section.panel_place", &["+panel_corner", "*panel_x", "*panel_y", "+panel_scale", "*panel_reset"]),
            ("look.section.strip", &["*strip_bg", "*strip_bg_opacity", "*strip_text", "*strip_items"]),
            ("look.section.indicators", &["+advisor", "@LARP_PIPELINE_PROGRESS"]),
            ("t2.section.game_hud", &["hud_placement", "hud_scale"]),
            ("look.section.language", &["language"]),
            ("look.section.menu", &["*see", "*text", "*export", "*import", "*restart"]),
        ],
    ),
    (
        "t2.tab.saves",
        &[("t2.section.now", &["*save_now", "*save_last"]), ("t2.section.saves", &["@cat:saves"])],
    ),
    (
        TAB_MUSIC,
        &[
            (
                "t2.section.music_source",
                &["@LARP_RADIO_MUSIC", "@LARP_RADIO_SOURCE", "@LARP_RADIO_VOLUME", "@LARP_RADIO_SHUFFLE", "@LARP_RADIO_TITLE", "@LARP_RADIO_CABIN"],
            ),
            ("t2.section.music_spotify", &["@LARP_SPOTIFY_SOURCE"]),
            ("t2.section.music_folder", &["@LARP_MUSIC_DIR"]),
            (
                "t2.section.music_keys",
                &[
                    "@LARP_RADIO_MODE_KEY",
                    "@LARP_RADIO_NEXT_KEY",
                    "@LARP_RADIO_PREV_KEY",
                    "@LARP_RADIO_PAD_MODE",
                    "@LARP_RADIO_PAD_NEXT",
                    "@LARP_RADIO_PAD_PREV",
                ],
            ),
        ],
    ),
    (
        "t2.tab.runner",
        &[
            (
                "t2.section.perf_memory",
                &["+stream_budget", "+card_budget", "*heap", "nvapi_cvv", "@cat:performance", "@cat:stability"],
            ),
            // (The radio's own advanced options, its start, its mixer group and its follow, fall here.)
            ("t2.section.advanced", &["@rest"]),
        ],
    ),
];

/// The untested options' sections, 0 to 3: shadows, textures and distance, water, the others.
fn untested_tab(key: &str) -> usize {
    if key.contains("shadow") || key.starts_with("rt_") {
        0
    } else if key.starts_with("tex_")
        || key.contains("lod")
        || key.contains("texture")
        || key.contains("mip")
        || key.contains("cull")
        || key.contains("decoration")
    {
        1
    } else if key.starts_with("water") || key.starts_with("volumetrics") {
        2
    } else {
        3
    }
}

/// What the layout has placed so far, and what decides whether a row is there.
struct Placing<'a> {
    s: &'a State,
    /// Per option of the state.
    placed: Vec<bool>,
    /// Per runner option.
    runner_placed: Vec<bool>,
    /// The launcher's file is there: the runner's options are.
    runner: bool,
    /// The saves' rows are there (the assist observes, or the runner is).
    saves: bool,
    profiles: usize,
}

impl Placing<'_> {
    /// The rows of one key of the layout; none for a key that is nothing here.
    fn items(&mut self, k: &str) -> Vec<Item> {
        let one = |item: Item| vec![item];
        match k {
            "*profiles" => (0..self.profiles).map(Item::Profile).collect(),
            "*save_now" if self.saves => one(Item::SaveNow),
            "*save_last" if self.saves => one(Item::SaveLast),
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
            _ if k.starts_with("*untested") => {
                let n: usize = k["*untested".len()..].parse().unwrap_or(usize::MAX);
                let mut out = Vec::new();
                for (o, opt) in self.s.opts.iter().enumerate() {
                    if opt.def.page == Page::Untested && !self.placed[o] && untested_tab(opt.def.key) == n {
                        self.placed[o] = true;
                        out.push(Item::Opt(o));
                    }
                }
                out
            }
            _ if k.starts_with('*') => Vec::new(),
            _ => {
                if let Some(key) = k.strip_prefix('+') {
                    return super::extra::start(key).map(Item::Start).into_iter().collect();
                }
                if let Some(spec) = k.strip_prefix('@') {
                    return self.runner_items(spec);
                }
                let Some(o) = self.s.opts.iter().position(|o| o.def.key == k) else { return Vec::new() };
                if self.s.opts[o].def.page != Page::Picture || self.placed[o] {
                    return Vec::new();
                }
                self.placed[o] = true;
                one(Item::Opt(o))
            }
        }
    }

    /// The runner's options a spec names, those not placed yet.
    fn runner_items(&mut self, spec: &str) -> Vec<Item> {
        use super::runner::{Category, OPTIONS};
        if !self.runner {
            return Vec::new();
        }
        let wanted = |i: usize| -> bool {
            let o = &OPTIONS[i];
            if spec == "rest" {
                true
            } else if let Some(c) = spec.strip_prefix("cat:") {
                let c = match c {
                    "performance" => Category::Performance,
                    "stability" => Category::Stability,
                    "saves" => Category::Saves,
                    _ => return false,
                };
                o.category == c
            } else if let Some(prefix) = spec.strip_suffix('*') {
                o.key.starts_with(prefix)
            } else {
                o.key == spec
            }
        };
        let mut out = Vec::new();
        for i in 0..OPTIONS.len() {
            if !self.runner_placed[i] && wanted(i) {
                self.runner_placed[i] = true;
                out.push(Item::Runner(i));
            }
        }
        out
    }
}

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let profiles = super::profiles::with(|list| list.len());
    tabs_with(s, super::runner::available(), crate::save_assist::observing(), profiles)
}

/// [`tabs`] given whether the launcher's file is there, whether the save assist observes, and how
/// many profiles there are.
fn tabs_with(s: &State, runner: bool, observing: bool, profiles: usize) -> Vec<Tab> {
    let mut at = Placing {
        s,
        placed: vec![false; s.opts.len()],
        runner_placed: vec![false; super::runner::OPTIONS.len()],
        runner,
        saves: observing || runner,
        profiles,
    };
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section { title, items: keys.iter().flat_map(|&k| at.items(k)).collect() })
                .collect(),
        })
        .collect();
    // Tested options this layout does not name: under "Other" in the first tab, before its last
    // section (the experimental one).
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !at.placed[o] && s.opts[o].def.page == Page::Picture)
        .map(Item::Opt)
        .collect();
    let last = tabs[0].sections.len().saturating_sub(1);
    tabs[0].sections.insert(last, Section { title: "look.section.other", items: other });
    for t in &mut tabs {
        t.sections.retain(|s| !s.items.is_empty());
    }
    tabs.retain(|t| !t.sections.is_empty());
    tabs
}

/// The list the menu shows: the tabs, the one picked, and what the search found when that is
/// what is listed instead (one section a tab, named for it).
struct Shown {
    tabs: Vec<Tab>,
    tab: usize,
    found: Option<Tab>,
}

impl Shown {
    /// The rows listed: what was found, or the tab picked.
    fn page(&self) -> &Tab {
        self.found.as_ref().unwrap_or(&self.tabs[self.tab])
    }
}

fn shown(s: &State) -> Shown {
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let found = s.menu.look.search.as_ref().and_then(|se| find(s, &tabs, &se.query));
    Shown { tabs, tab, found }
}

/// The names a row has besides the one shown: its key in the files, its name in English.
fn other_names(s: &State, item: Item) -> String {
    match item {
        Item::Opt(o) => format!("{} {}", s.opts[o].def.key, s.opts[o].def.label),
        Item::Runner(i) => super::runner::OPTIONS[i].key.to_owned(),
        Item::Start(i) => super::extra::STARTS[i].key.to_owned(),
        Item::Bind(i) => format!("{} key bind", mouse::CONTROLS[i].key),
        Item::Heap => "nvidia shader heap memory".to_owned(),
        Item::Text => "text size font".to_owned(),
        Item::See => "menu opacity transparency".to_owned(),
        Item::Console => "console xbox series".to_owned(),
        Item::Export => "export share settings".to_owned(),
        Item::Import => "import share settings".to_owned(),
        Item::Restart => "restart".to_owned(),
        Item::Profile(_) => "profile preset".to_owned(),
        Item::SaveNow | Item::SaveLast => "save".to_owned(),
        Item::Offset(_) | Item::PlaceReset | Item::StripItem(_) | Item::StripColour(_) | Item::StripOpacity => "overlay f9 strip panel".to_owned(),
        Item::MouseKeyboard | Item::ControlsProfile | Item::ControlsReset | Item::StandardFps | Item::KeyboardDriving => "keyboard mouse controls keys".to_owned(),
    }
}

/// What the search finds for `query` across `tabs`: the rows as one tab, a section for each tab
/// that has some (the tab with the best found first, and in each the best first); `None` while
/// nothing is typed.
fn find(s: &State, tabs: &[Tab], query: &str) -> Option<Tab> {
    let query = search::Query::new(query);
    if query.is_empty() {
        return None;
    }
    let mut hits: Vec<(u32, usize, usize, Item)> = Vec::new();
    for (place, tab) in tabs.iter().enumerate() {
        let mut order = 0;
        for section in &tab.sections {
            for &item in &section.items {
                let (name, about, _, _) = help_of(s, Some(&item));
                let names = format!("{} {}", other_names(s, item), t(section.title));
                if let Some(rank) = query.rank(&search::Entry::new(&name, &names, &about)) {
                    hits.push((rank, place, order, item));
                }
                order += 1;
            }
        }
    }
    hits.sort_by_key(|&(rank, place, order, _)| (rank, place, order));
    hits.truncate(MOST_FOUND);
    let mut sections: Vec<Section> = Vec::new();
    for &(_, place, _, item) in &hits {
        let title = tabs[place].name;
        match sections.iter_mut().find(|sec| sec.title == title) {
            Some(sec) => sec.items.push(item),
            None => sections.push(Section { title, items: vec![item] }),
        }
    }
    Some(Tab { name: "t2.search.results", sections })
}

/// The row picked in the list shown (`found`: what the search found; else the tab `tab`).
fn cursor(s: &State, found: bool, tab: usize) -> usize {
    match &s.menu.look.search {
        Some(se) if found => se.row,
        _ => s.menu.look.row.get(tab).copied().unwrap_or(0),
    }
}

fn set_cursor(s: &mut State, found: bool, tab: usize, to: usize) {
    match &mut s.menu.look.search {
        Some(se) if found => se.row = to,
        _ => {
            if let Some(row) = s.menu.look.row.get_mut(tab) {
                *row = to;
            }
        }
    }
}

/// A row whose change is dear: it sets many things at once (the keys' layout), asks Windows for
/// the Administrator's rights (the shader heap), or has the title make its renderer's resources
/// again (a list of values that takes effect by the frame reset). Left and right only choose a
/// value there; A, Enter or a click applies it. (The profiles side by side are such a row too:
/// see [`profile_runs`].)
fn confirmed(s: &State, item: Item) -> bool {
    match item {
        Item::Heap | Item::ControlsProfile => true,
        Item::Opt(o) => {
            let opt = &s.opts[o];
            opt.env.is_none() && matches!(opt.when(s.live), When::Reset) && !opt.def.choices.iter().map(|c| c.text).eq(["off", "on"])
        }
        _ => false,
    }
}

/// The value a row has in place, as [`values_of`] counts; `None` when it is none of them (the
/// shader heap at the driver's own size).
fn in_place(s: &State, item: Item) -> Option<usize> {
    match item {
        Item::Heap => {
            let now = super::extra::asked().or(super::extra::heap().flatten());
            super::extra::HEAPS.iter().position(|&mb| Some(mb) == now)
        }
        _ => values_of(s, &item).map(|(_, now)| now),
    }
}

/// Gives the row its value `to` ([`set_to`]); the shader heap is asked of Windows at most once
/// every few seconds.
fn apply_value(s: &mut State, item: Item, to: usize) {
    if item == Item::Heap {
        if !heap_ask_allowed() {
            return;
        }
        let mb = super::extra::HEAPS[to.min(super::extra::HEAPS.len() - 1)];
        let now = super::extra::asked().or(super::extra::heap().flatten());
        if Some(mb) != now {
            let done = super::extra::set_heap(mb);
            heap_asked_now();
            if !done {
                s.menu.note = Some(t("look.heap.refused").to_owned());
            }
        }
        return;
    }
    set_to(s, item, to);
}

/// Whether the row's value is the player's own, not its default (it shows marked).
fn changed(s: &State, item: Item) -> bool {
    match item {
        Item::Opt(o) => s.opts[o].env.is_none() && s.opts[o].wanted.is_some(),
        Item::Runner(i) => super::runner::wanted(i) != Ok(0),
        Item::Start(i) => {
            let o = &super::extra::STARTS[i];
            !matches!(o.key, "graphics_preset" | "panel_shown") && !super::extra::fixed(i) && super::extra::current(s, i) != super::extra::default_of(o)
        }
        Item::Text => text_size(s).0 != TEXTS[0].0,
        Item::See => menu::see(s) != menu::SEE_DEFAULT,
        Item::Console => !menu::console_fixed() && menu::series_s(s),
        Item::KeyboardDriving => mouse::keyboard_driving_wanted(),
        Item::ControlsProfile => profile_index() != 0,
        Item::StripOpacity => strip::opacity() != larp_gpu::overlay::panels::DEFAULT_BG_OPACITY,
        Item::Offset(axis) => !position::fixed(axis) && position::kept(s, axis) != 0,
        _ => false,
    }
}

/// The profile in place among those of a run (`count` rows from `first`), the first without one.
fn active_in(s: &State, list: &[Item], first: usize, count: usize) -> usize {
    (first..first + count)
        .find(|&r| matches!(list[r], Item::Profile(i) if super::profiles::with(|all| all.get(i).is_some_and(|p| super::profiles::active(s, p)))))
        .unwrap_or(first)
}

/// The value chosen and not applied is given up: the row shows the one in place again (in a run
/// of profiles, the cursor goes back to the profile in place).
fn drop_pending(s: &mut State, found: bool, tab: usize, list: &[Item]) {
    if s.menu.look.pending.take().is_none() {
        return;
    }
    let at = cursor(s, found, tab).min(list.len().saturating_sub(1));
    if let Some((first, count)) = profile_runs(list).into_iter().find(|&(a, n)| (a..a + n).contains(&at)) {
        let home = active_in(s, list, first, count);
        set_cursor(s, found, tab, home);
    }
}

/// The menu closes: nothing chosen stays waiting, and the search is emptied.
pub(super) fn leave(s: &mut State) {
    if s.opts.is_empty() {
        s.menu.look.pending = None;
        s.menu.look.search = None;
        return;
    }
    let shown = shown(s);
    let list = rows(shown.page());
    drop_pending(s, shown.found.is_some(), shown.tab, &list);
    s.menu.look.search = None;
}

/// A key typed into the search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Typed {
    Letter(char),
    /// The last letter taken back.
    Back,
    /// Everything taken back.
    Clear,
}

/// The key `vk` as the search takes it: a letter, a digit, a space, Backspace or Delete.
pub(super) fn typed_key(vk: u8) -> Option<Typed> {
    match vk {
        0x41..=0x5A => Some(Typed::Letter((vk + 0x20) as char)),
        0x30..=0x39 => Some(Typed::Letter(vk as char)),
        0x60..=0x69 => Some(Typed::Letter((vk - 0x30) as char)),
        0x20 => Some(Typed::Letter(' ')),
        0x08 => Some(Typed::Back),
        0x2E => Some(Typed::Clear),
        _ => None,
    }
}

/// What a key typed does to the search: it opens if it was not (a letter), the cursor is in its
/// field, and the rows found are looked for again, the best first.
pub(super) fn search_typed(s: &mut State, typed: Typed) {
    if s.opts.is_empty() || (s.menu.look.search.is_none() && !matches!(typed, Typed::Letter(c) if c != ' ')) {
        return;
    }
    let shown = shown(s);
    let list = rows(shown.page());
    drop_pending(s, shown.found.is_some(), shown.tab, &list);
    s.menu.look.choosing = None;
    s.menu.look.scroll = None;
    s.menu.note = None;
    let se = s.menu.look.search.get_or_insert_with(Search::default);
    match typed {
        Typed::Letter(c) => {
            if se.chip.take().is_some() {
                se.query.clear();
            }
            let starts = se.query.is_empty() || se.query.ends_with(' ');
            if se.query.chars().count() < QUERY_MOST && !(c == ' ' && starts) {
                se.query.push(c);
            }
        }
        Typed::Back => {
            if se.chip.take().is_some() {
                se.query.clear();
            } else {
                se.query.pop();
            }
        }
        Typed::Clear => {
            se.chip = None;
            se.query.clear();
        }
    }
    se.in_field = true;
    se.row = 0;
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

/// The directions of a press made one: up and down together, or left and right together, cancel;
/// a vertical and a horizontal one together (a stick aslant) are none, so that a press meant to
/// move between rows never changes a value, nor the other way round.
fn one_direction(act: u32) -> u32 {
    let vertical = (act & UP != 0) != (act & DOWN != 0);
    let horizontal = (act & LEFT != 0) != (act & RIGHT != 0);
    let keep = if vertical && horizontal { 0 } else { (if vertical { act & (UP | DOWN) } else { 0 }) | (if horizontal { act & (LEFT | RIGHT) } else { 0 }) };
    (act & !(UP | DOWN | LEFT | RIGHT)) | keep
}

/// The runs of profiles drawn as one segmented control (2 to 5 side by side with short names):
/// the first row of each and how many rows it has.
fn profile_runs(list: &[Item]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < list.len() {
        if matches!(list[i], Item::Profile(_)) {
            let mut j = i;
            while j < list.len() && matches!(list[j], Item::Profile(_)) {
                j += 1;
            }
            let names: Vec<String> = super::profiles::with(|all| {
                list[i..j].iter().filter_map(|it| if let Item::Profile(k) = it { all.get(*k).map(|p| p.label()) } else { None }).collect()
            });
            if names.len() == j - i && t2view::short_values(&names) {
                runs.push((i, j - i));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    runs
}

/// Per row of the tab picked: whether it is greyed out (up and down pass over it).
fn disabled_rows(s: &State, count: usize) -> Vec<bool> {
    let mut out: Vec<bool> = view(s)
        .lines
        .iter()
        .filter_map(|l| match l {
            Line::Row { dim, .. } => Some(*dim),
            Line::Heading => None,
        })
        .collect();
    out.resize(count, false);
    out
}

/// The row up or down from `at` in a list of `len` rows, round the ends: the rows of a run (see
/// [`profile_runs`]) count as one, entered on the row `landing(first, count)` says; the rows
/// `skip` marks are passed over unless they all are. Left alone when nothing else can be picked.
fn step_row(len: usize, at: usize, down: bool, runs: &[(usize, usize)], skip: &[bool], landing: &dyn Fn(usize, usize) -> usize) -> usize {
    if len == 0 {
        return 0;
    }
    let run_of = |r: usize| runs.iter().copied().find(|&(a, n)| (a..a + n).contains(&r));
    let skipping = skip.iter().take(len).any(|&d| !d);
    let next = |r: usize| if down { (run_of(r).map_or(r, |(a, n)| a + n - 1) + 1) % len } else { (run_of(r).map_or(r, |(a, _)| a) + len - 1) % len };
    let mut r = at;
    for _ in 0..len {
        r = next(r);
        if !(skipping && skip.get(r).copied().unwrap_or(false)) {
            return run_of(r).map_or(r, |(a, n)| landing(a, n));
        }
    }
    at
}

/// When the shader heap was last asked of Windows (it asks for the Administrator's rights).
static HEAP_ASKED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// A new ask of the heap is allowed (a key held down or a refusal must not ask again and again).
fn heap_ask_allowed() -> bool {
    HEAP_ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|at| at.elapsed() > std::time::Duration::from_secs(3))
}

fn heap_asked_now() {
    *HEAP_ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
pub(super) fn act_on(s: &mut State, act: u32) {
    let act = one_direction(act);
    // A press of the keys or the pad: the list follows the row picked again.
    s.menu.look.scroll = None;
    let shown = shown(s);
    let n = shown.tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = shown.tab;
    let tab = shown.tab;
    let found = shown.found.is_some();
    let list = rows(shown.page());
    // Leaving the row (another row, another tab, the search, the question) gives up a value
    // chosen and not applied.
    if act & (UP | DOWN | PREV_PAGE | NEXT_PAGE | RESET_ALL | SEARCH) != 0 {
        drop_pending(s, found, tab, &list);
    }
    let at = cursor(s, found, tab).min(list.len().saturating_sub(1));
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
        // (A click opens this list on a row whose value is chosen then applied; the keys and the
        // pad do not. The directions and the wheel only move its cursor: nothing changes until a
        // value is taken.)
        if act & (LEFT | UP) != 0 {
            s.menu.look.choosing = Some((k + n - 1) % n);
        } else if act & (RIGHT | DOWN) != 0 {
            s.menu.look.choosing = Some((k + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            apply_value(s, list[at], k.min(n - 1));
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    // The search's key: the cursor goes to its field (the search opens if it was not).
    if act & SEARCH != 0 {
        let se = s.menu.look.search.get_or_insert_with(Search::default);
        se.in_field = true;
        return;
    }
    // Back with a value chosen and not applied: the choice is given up, nothing else.
    if act & BACK != 0 && s.menu.look.pending.is_some() {
        drop_pending(s, found, tab, &list);
        return;
    }
    if s.menu.look.search.is_some() {
        if act & BACK != 0 {
            // Back empties the search: the tab shows again, its cursor where it was.
            s.menu.look.search = None;
            return;
        }
        if act & RESET_ALL != 0 {
            // (What was found is no tab: there is nothing to reset as one.)
            return;
        }
        if act & (PREV_PAGE | NEXT_PAGE) != 0 {
            // The tabs' keys leave the search for the tab before or after (taken below).
            s.menu.look.search = None;
        } else if s.menu.look.search.as_ref().is_some_and(|se| se.in_field) {
            if act & (LEFT | RIGHT) != 0 {
                // The quick filters, round: each one's word is looked for at once.
                let count = CHIPS.len();
                if let Some(se) = s.menu.look.search.as_mut() {
                    let k = match se.chip {
                        None if act & RIGHT != 0 => 0,
                        None => count - 1,
                        Some(k) if act & RIGHT != 0 => (k + 1) % count,
                        Some(k) => (k + count - 1) % count,
                    };
                    se.chip = Some(k);
                    se.query = t(CHIPS[k]).to_owned();
                    se.row = 0;
                }
            } else if act & (DOWN | CONFIRM) != 0 && !list.is_empty() {
                // Into the rows: the first that is not greyed out of what was found (the tab's
                // own cursor while nothing is typed).
                let first = disabled_rows(s, list.len()).iter().position(|d| !d).unwrap_or(0);
                if let Some(se) = s.menu.look.search.as_mut() {
                    se.in_field = false;
                    if found {
                        se.row = first;
                    }
                }
            }
            return;
        }
    }
    if act & (UP | DOWN) != 0 {
        let runs = profile_runs(&list);
        let disabled = disabled_rows(s, list.len());
        let active = |first: usize, count: usize| active_in(s, &list, first, count);
        let to = step_row(list.len(), at, act & DOWN != 0, &runs, &disabled, &active);
        let round = if act & DOWN != 0 { to <= at } else { to >= at };
        if s.menu.look.search.is_some() && round {
            // While the search is open the list does not go round: up from its first row is the
            // search's field, down from its last stays there.
            if act & UP != 0
                && let Some(se) = s.menu.look.search.as_mut()
            {
                se.in_field = true;
            }
        } else {
            set_cursor(s, found, tab, to);
        }
    } else if act & (LEFT | RIGHT) != 0 && let Some(run) = profile_runs(&list).into_iter().find(|&(a, n)| (a..a + n).contains(&at)) {
        // The profiles side by side are one control: left and right go to the one before or after
        // (no wrap, so a direction held stops at the end) and only choose it. Nothing is applied
        // until A, Enter or a click; B, or leaving the row, goes back to the one in place.
        let to = if act & LEFT != 0 { at.max(run.0 + 1) - 1 } else { (at + 1).min(run.0 + run.1 - 1) };
        if to != at
            && let Item::Profile(i) = list[to]
        {
            set_cursor(s, found, tab, to);
            let active = super::profiles::with(|all| all.get(i).is_some_and(|p| super::profiles::active(s, p)));
            s.menu.look.pending = (!active).then_some(to - run.0);
        }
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
    } else if act & (LEFT | RIGHT | CONFIRM | RESET) != 0
        && let Some(&item) = list.get(at)
        && confirmed(s, item)
        && let Some((n, _)) = values_of(s, &item)
    {
        // A row whose change is dear ([`confirmed`]): left and right choose a value (round, like
        // any row of values), the default key chooses the default, and only A or Enter applies
        // what is chosen. A direction held never applies anything.
        let now = in_place(s, item);
        if act & (LEFT | RIGHT) != 0 {
            let to = match s.menu.look.pending.or(now) {
                Some(k) if act & LEFT != 0 => (k + n - 1) % n,
                Some(k) => (k + 1) % n,
                None if act & LEFT != 0 => n - 1,
                None => 0,
            };
            s.menu.look.pending = (Some(to) != now).then_some(to);
        } else if act & RESET != 0 {
            // (The shader heap has no default to go back to from here.)
            if item != Item::Heap {
                s.menu.look.pending = (now != Some(0)).then_some(0);
            }
        } else if let Some(to) = s.menu.look.pending.take() {
            apply_value(s, item, to.min(n - 1));
        }
    } else if act & CONFIRM != 0
        && act & (LEFT | RIGHT | RESET) == 0
        && let Some(item) = list.get(at)
        && let Some((n, _)) = values_of(s, item)
        && n > 2
        && !matches!(*item, Item::Start(i) if super::extra::STARTS[i].key == "graphics_preset")
    {
        // A row of several values is changed with left and right: A leaves it as it is (it is
        // for the switches and the buttons).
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
            // (Chosen, then applied: taken above.)
            Some(Item::ControlsProfile | Item::Heap) => {}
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
                // A button: only A (or Enter, or a click) applies it; left and right are the
                // segmented control's own, taken above.
                if act & CONFIRM != 0 {
                    s.menu.look.pending = None;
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
            Some(&Item::Start(i)) if super::extra::STARTS[i].key == "graphics_preset" => {
                // It sets several options at once: only A, Enter or a click applies it (or puts
                // back what it replaced); left, right and the default key change nothing.
                if act & CONFIRM != 0 {
                    super::extra::toggle_performance_preset(s);
                } else {
                    s.menu.note = Some(t("look.preset.performance.confirm").to_owned());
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
            Some(&Item::Start(i)) if super::extra::STARTS[i].key == "panel_shown" && act & CONFIRM == 0 => {
                // The one row that hides the whole panel: only Enter, A or a click on it does.
                // Left, right (a stick pushed aslant included) and the default key leave it as it
                // is, so that a stray press on the first row of the tab cannot hide the panel.
                s.menu.note = Some(t("look.panel_shown.confirm").to_owned());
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

/// What a click on the row `item` presses (the menu's own presses, as [`act_on`] takes them): the
/// left button goes to the next value (a switch flips), the right button to the one before; a
/// button, a profile or a key is pressed as Enter does; a figure of the F9 strip is switched; a
/// row that shows a figure only does nothing.
pub(super) fn press_act(item: Item, button: super::pointer::Button) -> u32 {
    use super::pointer::Button;
    match item {
        Item::Export
        | Item::Import
        | Item::Restart
        | Item::SaveNow
        | Item::PlaceReset
        | Item::ControlsReset
        | Item::StandardFps
        | Item::Profile(_)
        | Item::Bind(_)
        | Item::StripItem(_) => CONFIRM,
        // The row that shows or hides the whole strip: a left click does, nothing else (a right
        // click on a switch would flip it just the same, and hide it as well).
        Item::Start(i) if matches!(super::extra::STARTS[i].key, "panel_shown" | "graphics_preset") => match button {
            Button::Left => CONFIRM,
            Button::Right => 0,
        },
        Item::SaveLast => 0,
        _ => match button {
            Button::Left => RIGHT,
            Button::Right => LEFT,
        },
    }
}

/// One step of a click of the mouse (`super::pointer`): the tab opened, the row picked, the row
/// pressed, a value taken, or a press of the menu's own. The list's own scroll stays through a
/// click on a row (the row is in sight).
pub(super) fn pointer_step(s: &mut State, step: super::pointer::Step) {
    use super::pointer::{Button, Step};
    let shown = shown(s);
    let n = shown.tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = shown.tab;
    let tab = shown.tab;
    let found = shown.found.is_some();
    let list = rows(shown.page());
    let at = cursor(s, found, tab).min(list.len().saturating_sub(1));
    match step {
        Step::OpenTab(i) if i < n => {
            // (A tab opened leaves the search, and gives up a value chosen and not applied.)
            drop_pending(s, found, tab, &list);
            s.menu.look.search = None;
            s.menu.look.tab = i;
            s.menu.look.scroll = None;
            s.menu.note = None;
        }
        Step::OpenTab(_) => {}
        Step::PickRow(r) => {
            if r < list.len() {
                drop_pending(s, found, tab, &list);
                set_cursor(s, found, tab, r);
                if let Some(se) = s.menu.look.search.as_mut() {
                    se.in_field = false;
                }
            }
        }
        Step::Search => {
            drop_pending(s, found, tab, &list);
            let se = s.menu.look.search.get_or_insert_with(Search::default);
            se.in_field = true;
            se.chip = None;
            s.menu.look.scroll = None;
        }
        Step::Chip(k) => {
            if k < CHIPS.len() {
                drop_pending(s, found, tab, &list);
                let se = s.menu.look.search.get_or_insert_with(Search::default);
                se.in_field = true;
                se.chip = Some(k);
                se.query = t(CHIPS[k]).to_owned();
                se.row = 0;
                s.menu.look.scroll = None;
            }
        }
        Step::Press(button) => {
            if let Some(&item) = list.get(at).filter(|i| confirmed(s, **i)) {
                // A row whose value is chosen then applied, shown as a value between arrows: a
                // left click opens its list, where a click on a value applies it (one gesture,
                // like a click on a value of a segmented control). The right button does nothing.
                if button == Button::Left {
                    s.menu.look.choosing = Some(in_place(s, item).unwrap_or(0));
                }
            } else if let Some(&item) = list.get(at) {
                let act = press_act(item, button);
                if act != 0 {
                    let kept = s.menu.look.scroll;
                    act_on(s, act);
                    s.menu.look.scroll = kept;
                }
            }
        }
        Step::Segment(k, button) => {
            let Some(&item) = list.get(at) else { return };
            let kept = s.menu.look.scroll;
            if let Item::Profile(_) = item {
                // The profiles are one control, one value each: the value is the profile's row.
                // A click on a profile chooses it and applies it at once (the click is the
                // confirmation: it names the value, where left and right only pass over it).
                if button == Button::Left && matches!(list.get(at + k), Some(Item::Profile(_))) {
                    set_cursor(s, found, tab, at + k);
                    act_on(s, CONFIRM);
                }
            } else if button == Button::Left {
                if let Some((n, _)) = values_of(s, &item)
                    && k < n
                {
                    s.menu.note = None;
                    apply_value(s, item, k);
                }
            } else if confirmed(s, item) {
                // (The right button steps back on a plain row; here nothing is stepped through.)
            } else {
                let act = press_act(item, button);
                if act != 0 {
                    act_on(s, act);
                }
            }
            s.menu.look.scroll = kept;
        }
        Step::ChooseOption(i) => {
            if s.menu.look.choosing.is_some() {
                s.menu.look.choosing = Some(i);
                act_on(s, CONFIRM);
            }
        }
        Step::Act(bits) => act_on(s, bits),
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

/// What the row `item` is and does, for its help and for the search: its name, what its help
/// says, its values (each with whether it is the one in place) and the notes under them.
fn help_of(s: &State, item: Option<&Item>) -> (String, String, Vec<(String, bool)>, Vec<String>) {
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    match item {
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
            let (name, about) = super::profiles::with(|list| list.get(i).map(|p| (p.label(), p.about())).unwrap_or_default());
            (name, about, Vec::new(), lines)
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
    }
}

fn view(s: &State) -> View {
    let shown = shown(s);
    let page = shown.page();
    let list = rows(page);
    let at = cursor(s, shown.found.is_some(), shown.tab).min(list.len().saturating_sub(1));
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    for section in &page.sections {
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
                        list.get(i).map(|p| (p.label(), super::profiles::active(s, p))).unwrap_or_default()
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
    let (_, help_text, options, mut notes) = help_of(s, list.get(at));
    if page.name == TAB_ADVANCED {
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
        if s.menu.look.search.as_ref().is_some_and(|se| se.in_field) {
            return None;
        }
        let shown = shown(s);
        let list = rows(shown.page());
        let at = cursor(s, shown.found.is_some(), shown.tab).min(list.len().checked_sub(1)?);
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
        assert_eq!(untested_tab("shadow_soft_shadows"), 0);
        assert_eq!(untested_tab("rt_local_shadows"), 0);
        assert_eq!(untested_tab("water_quality"), 2);
        assert_eq!(untested_tab("tex_lod_scale_hd"), 1);
        assert_eq!(untested_tab("lighting_quality"), 3);
    }

    /// A state with every option the menu knows, none set.
    fn full_state() -> State {
        State {
            path: std::path::PathBuf::new(),
            file: super::super::file::File::parse(""),
            opts: larp_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: super::super::menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        }
    }

    /// The seven tabs and their sections, in order, as the player sees them.
    #[test]
    fn the_menu_has_seven_tabs_with_their_sections() {
        let s = full_state();
        let all = tabs_with(&s, true, true, 3);
        let names: Vec<_> = all.iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            ["t2.tab.graphics", "t2.tab.advanced", "look.tab.controls", "t2.tab.interface", "t2.tab.saves", "t2.tab.music", "t2.tab.runner"]
        );
        let sections = |n: usize| -> Vec<&str> { all[n].sections.iter().map(|s| s.title).collect() };
        assert_eq!(
            sections(0),
            [
                "t2.section.profiles",
                "t2.section.display",
                "t2.section.dlss",
                "look.section.generation",
                "t2.section.quality",
                "t2.section.brightness",
                "t2.section.grade",
                "t2.section.dlss5"
            ]
        );
        assert_eq!(sections(1), ["t2.section.shadows", "t2.section.textures", "t2.section.water", "look.section.other"]);
        assert_eq!(sections(2), ["look.section.pad", "t2.section.mnk", "look.section.keys", "t2.section.camera_vehicle"]);
        assert_eq!(
            sections(3),
            [
                "look.section.panels",
                "look.section.panel_place",
                "look.section.strip",
                "look.section.indicators",
                "t2.section.game_hud",
                "look.section.language",
                "look.section.menu"
            ]
        );
        assert_eq!(sections(4), ["t2.section.now", "t2.section.saves"]);
        assert_eq!(sections(5), ["t2.section.music_source", "t2.section.music_spotify", "t2.section.music_folder", "t2.section.music_keys"]);
        assert_eq!(sections(6), ["t2.section.perf_memory", "t2.section.advanced"]);
    }

    /// Every option, every row of the menu's own and every runner option is in exactly one row of
    /// one tab: none is lost by the layout, none is shown twice.
    #[test]
    fn every_option_is_in_one_row_of_one_tab() {
        use super::super::{extra, runner};
        let s = full_state();
        let all = tabs_with(&s, true, true, 3);
        let items: Vec<Item> = all.iter().flat_map(rows).collect();
        for (i, item) in items.iter().enumerate() {
            assert!(!items[..i].contains(item), "{item:?} is shown twice");
        }
        let mut expected: Vec<Item> = (0..s.opts.len()).map(Item::Opt).collect();
        expected.extend((0..extra::STARTS.len()).map(Item::Start));
        expected.extend((0..runner::OPTIONS.len()).map(Item::Runner));
        expected.extend((0..3).map(Item::Profile));
        expected.extend((0..mouse::CONTROLS.len()).map(Item::Bind));
        expected.extend(strip::rows().into_iter().map(Item::StripItem));
        expected.extend([
            Item::Console,
            Item::See,
            Item::Text,
            Item::Heap,
            Item::Export,
            Item::Import,
            Item::Restart,
            Item::KeyboardDriving,
            Item::SaveNow,
            Item::SaveLast,
            Item::Offset(Axis::X),
            Item::Offset(Axis::Y),
            Item::PlaceReset,
            Item::MouseKeyboard,
            Item::ControlsProfile,
            Item::ControlsReset,
            Item::StandardFps,
            Item::StripColour(Colour::Bg),
            Item::StripColour(Colour::Text),
            Item::StripOpacity,
        ]);
        for item in &expected {
            assert!(items.contains(item), "{item:?} is in no tab");
        }
        assert_eq!(items.len(), expected.len(), "a row nobody expects");
    }

    /// Without the launcher's file there are no runner rows and no profile row, and the other
    /// options all stay.
    #[test]
    fn without_the_runner_only_its_rows_go() {
        let s = full_state();
        let all = tabs_with(&s, false, false, 0);
        let items: Vec<Item> = all.iter().flat_map(rows).collect();
        assert!(items.iter().all(|i| !matches!(i, Item::Runner(_) | Item::Profile(_) | Item::SaveNow | Item::SaveLast)));
        assert!((0..s.opts.len()).all(|o| items.contains(&Item::Opt(o))));
        assert!(all.iter().all(|t| t.name != "t2.tab.saves"));
    }

    /// The runner's options go where the player looks for them: the model and the sharpening with
    /// DLSS, the neural rendering last of the picture, the radio on its own, the saves in theirs.
    #[test]
    fn the_runner_options_sit_by_what_they_do() {
        use super::super::runner::OPTIONS;
        let s = full_state();
        let all = tabs_with(&s, true, true, 1);
        let section_of = |key: &str| -> (&str, &str) {
            let i = OPTIONS.iter().position(|o| o.key == key).expect(key);
            all.iter()
                .flat_map(|t| t.sections.iter().map(move |s| (t.name, s)))
                .find(|(_, s)| s.items.contains(&Item::Runner(i)))
                .map(|(t, s)| (t, s.title))
                .expect("placed")
        };
        assert_eq!(section_of("LARP_DLSS_PRESET"), ("t2.tab.graphics", "t2.section.dlss"));
        assert_eq!(section_of("LARP_SHARPENING"), ("t2.tab.graphics", "t2.section.dlss"));
        assert_eq!(section_of("LARP_NO_TEARING"), ("t2.tab.graphics", "t2.section.display"));
        assert_eq!(section_of("LARP_DLSS_NR_SKIN"), ("t2.tab.graphics", "t2.section.dlss5"));
        for key in ["LARP_RADIO_MUSIC", "LARP_RADIO_SOURCE", "LARP_RADIO_VOLUME", "LARP_RADIO_SHUFFLE", "LARP_RADIO_TITLE", "LARP_RADIO_CABIN"] {
            assert_eq!(section_of(key), ("t2.tab.music", "t2.section.music_source"), "{key}");
        }
        assert_eq!(section_of("LARP_SPOTIFY_SOURCE"), ("t2.tab.music", "t2.section.music_spotify"));
        assert_eq!(section_of("LARP_MUSIC_DIR"), ("t2.tab.music", "t2.section.music_folder"));
        for key in [
            "LARP_RADIO_MODE_KEY",
            "LARP_RADIO_NEXT_KEY",
            "LARP_RADIO_PREV_KEY",
            "LARP_RADIO_PAD_MODE",
            "LARP_RADIO_PAD_NEXT",
            "LARP_RADIO_PAD_PREV",
        ] {
            assert_eq!(section_of(key), ("t2.tab.music", "t2.section.music_keys"), "{key}");
        }
        // The radio's advanced options stay in the runner's advanced section.
        for key in ["LARP_RADIO_START", "LARP_RADIO_GROUP", "LARP_RADIO_FOLLOW"] {
            assert_eq!(section_of(key), ("t2.tab.runner", "t2.section.advanced"), "{key}");
        }
        assert_eq!(section_of("LARP_PIPELINE_PROGRESS"), ("t2.tab.interface", "look.section.indicators"));
        assert_eq!(section_of("LARP_RECORD_PRIORITY"), ("t2.tab.runner", "t2.section.perf_memory"));
        assert_eq!(section_of("LARP_ALLOCATOR_LIFE"), ("t2.tab.runner", "t2.section.perf_memory"));
        assert_eq!(section_of("LARP_SAVE_KEY"), ("t2.tab.saves", "t2.section.saves"));
        assert_eq!(section_of("LARP_CARD_TIMES"), ("t2.tab.runner", "t2.section.advanced"));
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
        let hud = LAYOUT.iter().find(|(tab, _)| *tab == "t2.tab.interface").expect("the interface tab");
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
        let tab = all.iter().position(|t| t.name == "t2.tab.interface").expect("the interface tab");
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

    /// A click on a row presses it as the keys do: the left button goes on, the right one back,
    /// a button does what Enter does.
    #[test]
    fn a_click_presses_a_row_as_the_keys_do() {
        use super::super::pointer::Button::{Left, Right};
        for item in [Item::Heap, Item::Text, Item::See, Item::Console, Item::KeyboardDriving, Item::MouseKeyboard, Item::ControlsProfile, Item::Opt(0), Item::Runner(0), Item::Start(0), Item::StripOpacity, Item::Offset(Axis::X)] {
            assert_eq!(press_act(item, Left), RIGHT, "{item:?}");
            assert_eq!(press_act(item, Right), LEFT, "{item:?}");
        }
        for item in [
            Item::Export,
            Item::Import,
            Item::Restart,
            Item::SaveNow,
            Item::PlaceReset,
            Item::ControlsReset,
            Item::StandardFps,
            Item::Profile(1),
            Item::Bind(0),
            Item::StripItem(strip::rows()[0]),
        ] {
            assert_eq!(press_act(item, Left), CONFIRM, "{item:?}");
            assert_eq!(press_act(item, Right), CONFIRM, "{item:?}");
        }
        assert_eq!(press_act(Item::SaveLast, Left), 0, "a figure shown does nothing");
    }

    /// The mouse's steps on a state: a tab opens (its first row is kept as it was), a row is
    /// picked and pressed with the left and right buttons (the offset steps up and down and is
    /// kept), the wheel's scroll goes with a tab and stays through a click on a row.
    #[test]
    fn the_mouses_steps_open_tabs_and_press_rows() {
        use super::super::pointer::{Button, Step};
        if position::fixed(Axis::X) {
            return; // LARP_PANEL_X set where the tests run: the row is fixed
        }
        let dir = std::env::temp_dir().join(format!("larp-look-pointer-{}", std::process::id()));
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
        let tab = all.iter().position(|t| t.name == "t2.tab.interface").expect("the interface tab");
        let row = rows(&all[tab]).iter().position(|&i| i == Item::Offset(Axis::X)).expect("the offset's row");
        // A tab opens, and the list's scroll is forgotten.
        s.menu.look.scroll = Some(120.0);
        pointer_step(&mut s, Step::OpenTab(tab));
        assert_eq!((s.menu.look.tab, s.menu.look.scroll), (tab, None));
        pointer_step(&mut s, Step::OpenTab(99));
        assert_eq!(s.menu.look.tab, tab, "a tab that is not there is passed over");
        // A row picked and pressed: left is one step on, right one step back.
        s.menu.look.scroll = Some(80.0);
        pointer_step(&mut s, Step::PickRow(row));
        pointer_step(&mut s, Step::Press(Button::Left));
        let up = position::kept(&s, Axis::X);
        pointer_step(&mut s, Step::Press(Button::Left));
        let up_twice = position::kept(&s, Axis::X);
        pointer_step(&mut s, Step::Press(Button::Right));
        let back = position::kept(&s, Axis::X);
        assert_eq!((up, up_twice, back), (1, 2, 1));
        assert_eq!(s.menu.look.row[tab], row);
        assert_eq!(s.menu.look.scroll, Some(80.0), "the list stays where the wheel put it");
        // The keys take the list back to the row picked.
        act_on(&mut s, DOWN);
        assert_eq!(s.menu.look.scroll, None);
        // A row that is not there, and a press with no row picked, do nothing.
        pointer_step(&mut s, Step::PickRow(10_000));
        assert_ne!(s.menu.look.row[tab], 10_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A value of a segmented control clicked is taken as it is (not the next one), the cursor
    /// goes to its row, and the list's scroll stays; the right button steps back.
    #[test]
    fn a_segment_clicked_takes_its_value() {
        use super::super::pointer::{Button, Step};
        let dir = std::env::temp_dir().join(format!("larp-look-segment-{}", std::process::id()));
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
        let tab = all.iter().position(|t| t.name == "t2.tab.interface").expect("the interface tab");
        let row = rows(&all[tab]).iter().position(|&i| i == Item::Text).expect("the text size's row");
        pointer_step(&mut s, Step::OpenTab(tab));
        s.menu.look.scroll = Some(40.0);
        pointer_step(&mut s, Step::PickRow(row));
        pointer_step(&mut s, Step::Segment(2, Button::Left));
        assert_eq!(text_name(&s), "large");
        assert_eq!(s.menu.look.row[tab], row);
        assert_eq!(s.menu.look.scroll, Some(40.0));
        pointer_step(&mut s, Step::Segment(0, Button::Left));
        assert_eq!(text_name(&s), "small");
        // A value that is not there is passed over.
        pointer_step(&mut s, Step::Segment(9, Button::Left));
        assert_eq!(text_name(&s), "small");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A state with nothing set, its file in a scratch folder.
    fn scratch_state(name: &str) -> (State, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("larp-look-{name}-{}", std::process::id()));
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

    /// The tests that read or set the strip's shown state take turns (it is one for the process).
    static STRIP: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The rows of the F9 strip that place it, size it, colour it or choose its figures (all but
    /// the one that shows it): whatever is pressed on them, the strip stays shown. Only these rows
    /// are pressed (never the ones that start a program, open a dialog or write the export).
    #[test]
    fn changing_a_figure_a_colour_a_place_or_a_size_never_hides_the_strip() {
        use super::super::pointer::{Button, Step};
        use larp_gpu::overlay::perf::{Size, set_size, size};
        let _turn = STRIP.lock().unwrap_or_else(|e| e.into_inner());
        let (mut s, dir) = scratch_state("keeps");
        let all = tabs(&s);
        let tab = all.iter().position(|t| t.name == "t2.tab.interface").expect("the interface tab");
        let list = rows(&all[tab]);
        let start = |key: &str| Item::Start(super::super::extra::start(key).unwrap());
        let mut panel: Vec<Item> = vec![
            start("panel_corner"),
            start("panel_scale"),
            Item::Offset(Axis::X),
            Item::Offset(Axis::Y),
            Item::PlaceReset,
            Item::StripColour(Colour::Bg),
            Item::StripColour(Colour::Text),
            Item::StripOpacity,
        ];
        panel.extend(larp_gpu::overlay::panels::ITEMS.iter().map(|(i, _)| Item::StripItem(*i)));
        let mut pressed = 0;
        pointer_step(&mut s, Step::OpenTab(tab));
        for item in panel {
            let Some(r) = list.iter().position(|&i| i == item) else { continue };
            for (act, coarse) in [(LEFT, false), (RIGHT, false), (CONFIRM, false), (RESET, false), (LEFT, true), (RIGHT, true)] {
                set_size(Size::Small);
                s.menu.coarse = coarse;
                s.menu.look.row[tab] = r;
                act_on(&mut s, act);
                s.menu.look.choosing = None;
                s.menu.look.ask_reset = false;
                s.menu.typing = None;
                assert_eq!(size(), Size::Small, "act {act} on {item:?} hid the strip");
                pressed += 1;
            }
            for button in [Button::Left, Button::Right] {
                set_size(Size::Small);
                pointer_step(&mut s, Step::PickRow(r));
                pointer_step(&mut s, Step::Press(button));
                s.menu.look.choosing = None;
                assert_eq!(size(), Size::Small, "a click ({button:?}) on {item:?} hid the strip");
                for k in 0..3 {
                    set_size(Size::Small);
                    pointer_step(&mut s, Step::PickRow(r));
                    pointer_step(&mut s, Step::Segment(k, button));
                    s.menu.look.choosing = None;
                    assert_eq!(size(), Size::Small, "segment {k} ({button:?}) of {item:?} hid the strip");
                }
            }
        }
        s.menu.coarse = false;
        assert!(pressed > 100, "the rows of the strip were found ({pressed})");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every figure taken away one by one leaves the last one, and the strip stays shown.
    #[test]
    fn the_last_figure_cannot_be_taken_away() {
        use larp_gpu::overlay::perf::{Size, set_size, size};
        let _turn = STRIP.lock().unwrap_or_else(|e| e.into_inner());
        let (mut s, dir) = scratch_state("last");
        set_size(Size::Small);
        for (item, _) in larp_gpu::overlay::panels::ITEMS {
            let _ = strip::toggle(&mut s, item);
        }
        assert!(!strip::items().is_empty(), "a strip with no figure");
        assert_eq!(size(), Size::Small);
        strip::reset_items(&mut s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Left, right and the default key on the "panel shown" row leave the panel as it is (a stray
    /// press on the tab's first row must not hide it); Enter and a click flip it, and nothing
    /// else on the tab ever changes it.
    #[test]
    fn a_stray_press_on_the_shown_row_does_not_hide_the_strip() {
        use larp_gpu::overlay::perf::{Size, set_size, size};
        let _turn = STRIP.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("larp-look-shown-{}", std::process::id()));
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
        let tab = all.iter().position(|t| t.name == "t2.tab.interface").expect("the interface tab");
        let shown = Item::Start(super::super::extra::start("panel_shown").unwrap());
        let row = rows(&all[tab]).iter().position(|&i| i == shown).expect("the shown row");
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; all.len()];
        s.menu.look.row[tab] = row;
        set_size(Size::Small);
        for act in [LEFT, RIGHT, RESET, DOWN | RIGHT] {
            set_size(Size::Small);
            s.menu.look.row[tab] = row;
            act_on(&mut s, act);
            if act & DOWN == 0 {
                assert_eq!(size(), Size::Small, "act {act}");
            }
        }
        s.menu.look.row[tab] = row;
        act_on(&mut s, CONFIRM);
        assert_eq!(size(), Size::Off, "Enter hides it");
        act_on(&mut s, CONFIRM);
        assert_eq!(size(), Size::Small, "and shows it again");
        assert_eq!(press_act(shown, super::super::pointer::Button::Left), CONFIRM);
        assert_eq!(press_act(shown, super::super::pointer::Button::Right), 0, "a right click leaves it");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Which direction a press is: never a vertical and a horizontal one at once.
    #[test]
    fn a_press_has_one_direction() {
        assert_eq!(one_direction(UP), UP);
        assert_eq!(one_direction(LEFT | CONFIRM), LEFT | CONFIRM);
        assert_eq!(one_direction(UP | LEFT), 0, "a stick aslant is none");
        assert_eq!(one_direction(DOWN | RIGHT | NEXT_PAGE), NEXT_PAGE);
        assert_eq!(one_direction(UP | DOWN), 0);
        assert_eq!(one_direction(LEFT | RIGHT), 0);
    }

    /// Up and down go round the rows, a run of profiles counts as one row (entered on the one
    /// `landing` says), and the greyed out rows are passed over unless all are.
    #[test]
    fn up_and_down_step_over_runs_and_greyed_rows() {
        let landing = |first: usize, _count: usize| first + 1;
        // Rows: 0, 1 and 2 (a run), 3 (greyed), 4.
        let runs = [(0, 3)];
        let skip = [false, false, false, true, false];
        assert_eq!(step_row(5, 4, true, &runs, &skip, &landing), 1, "down from the last: round to the run");
        assert_eq!(step_row(5, 1, true, &runs, &skip, &landing), 4, "down from the run: past the greyed row");
        assert_eq!(step_row(5, 2, false, &runs, &skip, &landing), 4, "up from the run: round, past nothing");
        assert_eq!(step_row(5, 4, false, &runs, &skip, &landing), 1, "up from the last: past the greyed row, into the run");
        let all = [true; 5];
        assert_eq!(step_row(5, 4, true, &[], &all, &landing), 0, "all greyed: they are all reachable");
        assert_eq!(step_row(1, 0, true, &[], &[false], &landing), 0);
    }

    /// Up and down only move the cursor, on every kind of row of every tab: no value changes, and
    /// each tab keeps its own row. Left, right and A are never pressed on the rows that start a
    /// program, open a dialog or write a file.
    #[test]
    fn up_and_down_never_change_a_value() {
        let (mut s, dir) = scratch_state("updown");
        let n = tabs(&s).len();
        for tab in 0..n {
            s.menu.look.tab = tab;
            s.menu.look.row = vec![0; n];
            let list = rows(&tabs(&s)[tab]);
            let before: Vec<_> = list.iter().map(|i| values_of(&s, i)).collect();
            for act in [DOWN, UP] {
                for _ in 0..list.len() * 2 {
                    act_on(&mut s, act);
                    assert!(s.menu.look.row[tab] < list.len());
                }
            }
            let after: Vec<_> = list.iter().map(|i| values_of(&s, i)).collect();
            assert_eq!(before, after, "tab {tab}: a value changed with up or down");
            assert!(s.menu.look.choosing.is_none(), "up or down opened a list");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Down visits every row of a tab once, round, and up goes back; the cursor stays on its row
    /// when another tab is opened and the first one again (LB and RB go round the tabs).
    #[test]
    fn the_cursor_visits_each_row_and_each_tab_keeps_its_row() {
        let (mut s, dir) = scratch_state("visit");
        let n = tabs(&s).len();
        s.menu.look.tab = 0;
        s.menu.look.row = vec![0; n];
        let list = rows(&tabs(&s)[0]);
        let skip = disabled_rows(&s, list.len());
        let reachable = skip.iter().filter(|&&d| !d).count().max(1);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..list.len() {
            act_on(&mut s, DOWN);
            seen.insert(s.menu.look.row[0]);
        }
        assert!(seen.len() >= reachable.min(list.len()).saturating_sub(1), "down skipped rows: {seen:?}");
        act_on(&mut s, DOWN);
        let kept = s.menu.look.row[0];
        act_on(&mut s, NEXT_PAGE);
        assert_eq!(s.menu.look.tab, 1);
        act_on(&mut s, DOWN);
        act_on(&mut s, PREV_PAGE);
        assert_eq!(s.menu.look.tab, 0);
        assert_eq!(s.menu.look.row[0], kept, "the first tab kept its row");
        act_on(&mut s, PREV_PAGE);
        assert_eq!(s.menu.look.tab, n - 1, "the tabs go round");
        act_on(&mut s, NEXT_PAGE);
        assert_eq!(s.menu.look.tab, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A row of several values (the text size): left and right change it, one step each, round
    /// the ends; A (which used to open a list moved with up and down) and a stick aslant do not.
    #[test]
    fn left_and_right_change_a_row_of_values_and_a_does_not() {
        let (mut s, dir) = scratch_state("values");
        let all = tabs(&s);
        let (tab, row) = all
            .iter()
            .enumerate()
            .find_map(|(t, tab)| rows(tab).iter().position(|&i| i == Item::Text).map(|r| (t, r)))
            .expect("the text size row");
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; all.len()];
        let now = |s: &State| values_of(s, &Item::Text).map(|v| v.1);
        let place = |s: &mut State| s.menu.look.row[tab] = row;
        place(&mut s);
        assert_eq!(now(&s), Some(0));
        act_on(&mut s, RIGHT);
        assert_eq!(now(&s), Some(1));
        act_on(&mut s, RIGHT);
        assert_eq!(now(&s), Some(2));
        act_on(&mut s, LEFT);
        assert_eq!(now(&s), Some(1));
        act_on(&mut s, CONFIRM);
        assert_eq!(now(&s), Some(1), "A leaves a row of several values");
        assert!(s.menu.look.choosing.is_none(), "A opens no list");
        act_on(&mut s, UP | RIGHT);
        act_on(&mut s, DOWN | LEFT);
        assert_eq!(now(&s), Some(1), "a stick aslant changes nothing");
        assert_eq!(s.menu.look.row[tab], row, "and moves nothing");
        act_on(&mut s, LEFT);
        act_on(&mut s, LEFT);
        assert_eq!(now(&s), Some(TEXTS.len() - 1), "left goes round");
        act_on(&mut s, DOWN);
        assert_eq!(now(&s), Some(TEXTS.len() - 1), "down moves the cursor only");
        assert_ne!(s.menu.look.row[tab], row);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A state with every option of the settings file at its default, the title running (a
    /// change takes effect now, or by its frame reset), and no hook to give it to.
    fn live_state(name: &str) -> (State, std::path::PathBuf) {
        let (mut s, dir) = scratch_state(name);
        s.opts = larp_game::settings::SETTINGS
            .iter()
            .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
            .collect();
        s.live = true;
        s.applied = true;
        s.menu.open = true;
        (s, dir)
    }

    /// Where the row `item` is: its tab and its place among the tab's rows.
    fn place_of(s: &State, item: impl Fn(&Item) -> bool) -> (usize, usize) {
        tabs(s).iter().enumerate().find_map(|(t, tab)| rows(tab).iter().position(&item).map(|r| (t, r))).expect("the row")
    }

    fn opt_named(s: &State, key: &str) -> usize {
        s.opts.iter().position(|o| o.def.key == key).expect("the option")
    }

    /// Three profiles side by side, each setting one option the title keeps in its block.
    const THREE_PROFILES: &str = r#"{"version": 1, "profils": [
        {"id": "performance", "nom": "Performance", "reglages": {"taa": "0"}},
        {"id": "equilibre", "nom": "Équilibré", "reglages": {"taa": "1"}},
        {"id": "qualite", "nom": "Qualité", "reglages": {"taa": "2"}}
    ]}"#;

    /// The player's complaint: going left and right across the profiles applied each one passed
    /// over. Now they only choose: nothing changes until A; B, another row or another tab gives
    /// the choice up; a direction held applies nothing; a click on a profile applies it.
    #[test]
    fn left_and_right_only_choose_a_profile_and_a_applies_it() {
        use super::super::pointer::{Button, Step};
        super::super::profiles::set_for_test(THREE_PROFILES);
        let (mut s, dir) = live_state("profiles");
        let taa = opt_named(&s, "taa");
        let (tab, first) = place_of(&s, |i| matches!(i, Item::Profile(0)));
        let count = tabs(&s).len();
        assert_eq!(profile_runs(&rows(&tabs(&s)[tab])), [(first, 3)], "the three are one control");
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; count];
        s.menu.look.row[tab] = first;
        // Right, and right held to the end and past it: the cursor moves, nothing is applied.
        act_on(&mut s, RIGHT);
        assert_eq!((s.menu.look.row[tab], s.menu.look.pending), (first + 1, Some(1)));
        for _ in 0..8 {
            act_on(&mut s, RIGHT);
        }
        assert_eq!((s.menu.look.row[tab], s.menu.look.pending), (first + 2, Some(2)), "it stops at the end");
        assert_eq!(s.opts[taa].wanted, None, "passing over the profiles applied one");
        // B gives the choice up and leaves the menu open.
        act_on(&mut s, BACK);
        assert_eq!((s.menu.look.row[tab], s.menu.look.pending), (first, None));
        assert!(s.menu.open, "B closed the menu instead of giving the choice up");
        assert_eq!(s.opts[taa].wanted, None);
        // A applies the one chosen.
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[taa].wanted, Some(2), "A applies the profile under the cursor");
        assert_eq!(s.menu.look.pending, None);
        // Another row gives a choice up: back on the run, the cursor is on the profile in place.
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.look.pending, Some(1));
        act_on(&mut s, DOWN);
        assert_eq!(s.menu.look.pending, None);
        act_on(&mut s, UP);
        assert_eq!(s.menu.look.row[tab], first + 2, "the cursor comes back on the profile in place");
        // Another tab too.
        act_on(&mut s, LEFT);
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.look.pending, Some(0));
        act_on(&mut s, NEXT_PAGE);
        assert_eq!(s.menu.look.pending, None);
        act_on(&mut s, PREV_PAGE);
        assert_eq!((s.menu.look.tab, s.menu.look.row[tab]), (tab, first + 2));
        assert_eq!(s.opts[taa].wanted, Some(2), "nothing but A applied a profile");
        // A stick aslant neither moves the choice nor drops it.
        act_on(&mut s, LEFT);
        act_on(&mut s, UP | LEFT);
        assert_eq!(s.menu.look.pending, Some(1));
        act_on(&mut s, BACK);
        // A click on a profile is the choice and its confirmation.
        pointer_step(&mut s, Step::PickRow(first));
        pointer_step(&mut s, Step::Segment(0, Button::Left));
        assert_eq!(s.opts[taa].wanted, Some(0), "a click on a profile applies it");
        assert_eq!(s.menu.look.pending, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A row whose change is dear (a list that takes effect by the title's frame reset): left and
    /// right choose, round; A applies; B gives up; the default key chooses the default. A plain
    /// row still changes at once.
    #[test]
    fn a_dear_row_is_chosen_then_applied() {
        use super::super::pointer::{Button, Step};
        let (mut s, dir) = live_state("dear");
        let sync = opt_named(&s, "sync_interval");
        let (tab, row) = place_of(&s, |i| *i == Item::Opt(sync));
        assert!(confirmed(&s, Item::Opt(sync)), "it takes effect by the frame reset: chosen, then applied");
        let count = tabs(&s).len();
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; count];
        s.menu.look.row[tab] = row;
        let n = values_of(&s, &Item::Opt(sync)).unwrap().0;
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        assert_eq!((s.menu.look.pending, s.opts[sync].wanted), (Some(2), None), "right applied a value");
        act_on(&mut s, LEFT);
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.look.pending, None, "back on the value in place, nothing waits");
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.look.pending, Some(n - 1), "round the end");
        act_on(&mut s, BACK);
        assert_eq!((s.menu.look.pending, s.opts[sync].wanted), (None, None));
        assert!(s.menu.open);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[sync].wanted, None, "A with nothing chosen does nothing");
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.look.pending, s.opts[sync].wanted), (None, Some(0)), "A applies the value chosen");
        act_on(&mut s, RESET);
        assert_eq!((s.menu.look.pending, s.opts[sync].wanted), (Some(0), Some(0)), "the default is chosen, not applied");
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[sync].wanted, None);
        // The mouse: a click on a value applies it; the right button steps through nothing.
        pointer_step(&mut s, Step::PickRow(row));
        pointer_step(&mut s, Step::Segment(3, Button::Left));
        assert_eq!(s.opts[sync].wanted, Some(2));
        pointer_step(&mut s, Step::Segment(1, Button::Right));
        assert_eq!((s.menu.look.pending, s.opts[sync].wanted), (None, Some(2)));
        // Shown as a value between arrows, a click opens its list: a click there applies.
        pointer_step(&mut s, Step::Press(Button::Left));
        assert_eq!(s.menu.look.choosing, Some(3));
        act_on(&mut s, DOWN);
        assert_eq!((s.menu.look.choosing, s.opts[sync].wanted), (Some(4), Some(2)), "the wheel only moves the list's cursor");
        pointer_step(&mut s, Step::ChooseOption(1));
        assert_eq!((s.menu.look.choosing, s.opts[sync].wanted), (None, Some(0)));
        // A plain row of values (the frame rate limit) changes at once, as before.
        let rate = opt_named(&s, "frame_rate");
        assert!(!confirmed(&s, Item::Opt(rate)));
        let (tab, row) = place_of(&s, |i| *i == Item::Opt(rate));
        s.menu.look.tab = tab;
        s.menu.look.row[tab] = row;
        act_on(&mut s, RIGHT);
        assert_eq!((s.menu.look.pending, s.opts[rate].wanted), (None, Some(0)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The keys' layout replaces every key at once: left and right only choose it. (A is never
    /// pressed here: it would write the keys' file.)
    #[test]
    fn the_keys_layout_is_chosen_not_applied() {
        let (mut s, dir) = live_state("layout");
        let (tab, row) = place_of(&s, |i| *i == Item::ControlsProfile);
        let count = tabs(&s).len();
        s.menu.look.tab = tab;
        s.menu.look.row = vec![0; count];
        s.menu.look.row[tab] = row;
        let before = profile_index();
        for _ in 0..4 {
            act_on(&mut s, RIGHT);
            assert_eq!(profile_index(), before, "right applied a layout");
        }
        assert!(s.menu.look.pending.is_some());
        act_on(&mut s, BACK);
        assert_eq!((s.menu.look.pending, profile_index()), (None, before));
        assert!(confirmed(&s, Item::Heap) && confirmed(&s, Item::ControlsProfile));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The search: letters open it and are looked for across every tab, whatever the accents, the
    /// case or a slip; down goes into what was found, up from its first row back to the field;
    /// Escape empties it and the tab shows again, its cursor where it was.
    #[test]
    fn the_search_finds_rows_across_the_tabs() {
        let (mut s, dir) = live_state("search");
        let count = tabs(&s).len();
        s.menu.look.tab = 1.min(count - 1);
        s.menu.look.row = vec![2; count];
        let type_in = |s: &mut State, word: &str| {
            for c in word.chars() {
                search_typed(s, Typed::Letter(c));
            }
        };
        let found = |s: &State| shown(s).found.map(|tab| (tab.sections.len(), rows(&tab)));
        assert_eq!(found(&s), None);
        type_in(&mut s, "shadow");
        let (sections, by_name) = found(&s).expect("what was found");
        assert!(sections >= 1 && !by_name.is_empty(), "shadows are found");
        assert!(by_name.iter().any(|i| matches!(i, Item::Opt(o) if s.opts[*o].def.key.contains("shadow"))));
        assert!(s.menu.look.search.as_ref().is_some_and(|se| se.in_field));
        // The French word, with its accent or not, in capitals, or with a slip: the same rows.
        for word in ["ombres", "OMBRES", "ombers"] {
            search_typed(&mut s, Typed::Clear);
            type_in(&mut s, word);
            assert_eq!(found(&s).map(|f| f.1), Some(by_name.clone()), "{word}");
        }
        // A row is found by its key in the files, and by another word for it.
        for (word, key) in [("fps", "frame_rate"), ("netteté", "upscaler_sharpening"), ("dlss", "upscaler")] {
            search_typed(&mut s, Typed::Clear);
            type_in(&mut s, word);
            let rows = found(&s).expect("found").1;
            assert!(rows.iter().any(|i| matches!(i, Item::Opt(o) if s.opts[*o].def.key == key)), "{word} finds {key}");
        }
        // Down into the rows, down again, up twice: the field again. Nothing goes round.
        act_on(&mut s, DOWN);
        assert!(!s.menu.look.search.as_ref().unwrap().in_field);
        let first = cursor(&s, true, 0);
        act_on(&mut s, DOWN);
        act_on(&mut s, UP);
        assert_eq!(cursor(&s, true, 0), first);
        act_on(&mut s, UP);
        assert!(s.menu.look.search.as_ref().unwrap().in_field, "up from the first row is the field");
        // Backspace takes a letter back; nothing found is an empty list, not the tab.
        search_typed(&mut s, Typed::Clear);
        type_in(&mut s, "zzzzqq");
        assert_eq!(found(&s).map(|f| f.1.len()), Some(0));
        act_on(&mut s, DOWN);
        assert!(s.menu.look.search.as_ref().unwrap().in_field, "there is no row to go down to");
        search_typed(&mut s, Typed::Back);
        assert_eq!(s.menu.look.search.as_ref().unwrap().query, "zzzzq");
        // Escape empties the search: the tab and its cursor as they were, the menu still open.
        act_on(&mut s, BACK);
        assert!(s.menu.look.search.is_none() && s.menu.open);
        assert_eq!((s.menu.look.tab, s.menu.look.row[s.menu.look.tab]), (1.min(count - 1), 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pad has no letters: the search's key puts the cursor in the field, left and right go
    /// through the quick filters (each looked for at once), down goes to what was found, where
    /// left and right change a value as anywhere; B empties the search.
    #[test]
    fn a_pad_searches_with_the_quick_filters() {
        use super::super::pointer::Step;
        let (mut s, dir) = live_state("chips");
        let count = tabs(&s).len();
        s.menu.look.row = vec![0; count];
        act_on(&mut s, SEARCH);
        let se = s.menu.look.search.as_ref().expect("open");
        assert!(se.in_field && se.query.is_empty() && se.chip.is_none());
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.look.search.as_ref().unwrap().chip, Some(0));
        assert!(shown(&s).found.is_some_and(|tab| !rows(&tab).is_empty()), "the first filter finds rows");
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.look.search.as_ref().unwrap().chip, Some(CHIPS.len() - 1), "round");
        // Every filter finds something, here where the launcher's file is not (fewer rows).
        for k in 0..CHIPS.len() {
            pointer_step(&mut s, Step::Chip(k));
            assert_eq!(s.menu.look.search.as_ref().unwrap().chip, Some(k));
        }
        pointer_step(&mut s, Step::Chip(0));
        act_on(&mut s, DOWN);
        assert!(!s.menu.look.search.as_ref().unwrap().in_field);
        // The tab's reset is not offered on what was found, and the tabs' keys leave the search.
        act_on(&mut s, RESET_ALL);
        assert!(!s.menu.look.ask_reset);
        act_on(&mut s, NEXT_PAGE);
        assert!(s.menu.look.search.is_none());
        assert_eq!(s.menu.look.tab, 1.min(count - 1));
        // A letter typed after a filter starts a new word.
        pointer_step(&mut s, Step::Chip(1));
        search_typed(&mut s, Typed::Letter('g'));
        assert_eq!(s.menu.look.search.as_ref().unwrap().query, "g");
        act_on(&mut s, BACK);
        assert!(s.menu.look.search.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The keys the search takes as letters.
    #[test]
    fn the_search_reads_the_keys_as_letters() {
        assert_eq!(typed_key(0x41), Some(Typed::Letter('a')));
        assert_eq!(typed_key(0x5A), Some(Typed::Letter('z')));
        assert_eq!(typed_key(0x35), Some(Typed::Letter('5')));
        assert_eq!(typed_key(0x62), Some(Typed::Letter('2')), "the keypad");
        assert_eq!(typed_key(0x20), Some(Typed::Letter(' ')));
        assert_eq!(typed_key(0x08), Some(Typed::Back));
        assert_eq!(typed_key(0x2E), Some(Typed::Clear));
        assert_eq!(typed_key(0x0D), None, "Enter is no letter");
        assert_eq!(typed_key(0x26), None);
    }
}
