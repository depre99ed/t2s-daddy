//! The menu as T2's Daddy's panel shows it (`larp_gpu::overlay::t2::menu`): the tabs, rows and
//! values `super::view` reads, with what each row's change does as a badge (now, next launch,
//! fixed elsewhere), the action rows as buttons, and the buttons of the device last used at the
//! foot.

use larp_game::settings::When;
use larp_gpu::overlay::t2::Icon;
use larp_gpu::overlay::t2::menu::{Choosing, Confirm, Control as T2Control, Device, Help, Key, KeyNames, Line as T2Line, MenuView, Row, SearchView, Tone};

use super::super::{State, menu};
use super::{CHIPS, Control, Item, Line, changed, confirmed, cursor, in_place, rows, shown, t, values_of};

/// Shows the menu as it stands in T2's look; false if it cannot be painted.
pub(super) fn show(s: &State) -> bool {
    if !larp_gpu::overlay::t2::text::ready() {
        return false;
    }
    larp_gpu::overlay::t2::menu::show_menu(menu_view(s));
    true
}

/// What changing the row `item` does, as badges.
fn badges(s: &State, item: Item) -> Vec<(String, Tone)> {
    let now = || (t("t2.badge.now").to_owned(), Tone::Ok);
    let next = || (t("t2.badge.next").to_owned(), Tone::Wait);
    let fixed = |by: &str| (larp_core::i18n::format("t2.badge.fixed", &[&by]), Tone::Wait);
    match item {
        Item::Opt(o) => {
            let opt = &s.opts[o];
            match (&opt.env, opt.def.env) {
                (Some(_), Some(var)) => vec![fixed(var)],
                _ => match opt.when(s.live) {
                    When::Now | When::Reset => vec![now()],
                    When::Start(_) => vec![next()],
                },
            }
        }
        Item::Start(i) => {
            let o = &super::super::extra::STARTS[i];
            if super::super::extra::fixed(i) {
                vec![fixed(o.first.unwrap_or(""))]
            } else if matches!(o.key, "display_mode" | "graphics_preset") || o.key.starts_with("panel_") {
                vec![now()]
            } else {
                vec![next()]
            }
        }
        Item::Console if menu::console_fixed() => vec![fixed("--console")],
        Item::Console | Item::Heap | Item::KeyboardDriving => vec![next()],
        Item::See | Item::Text | Item::ControlsProfile | Item::Bind(_) => vec![now()],
        Item::MouseKeyboard if crate::modules::gameinput::mouse::controls_mode() == crate::modules::gameinput::mouse::ControlsMode::Pad => {
            vec![fixed("LARP_CONTROLS")]
        }
        Item::MouseKeyboard => vec![now()],
        Item::StripItem(_) if super::super::strip::fixed(super::super::strip::ITEMS_VAR) => vec![fixed(super::super::strip::ITEMS_VAR)],
        Item::StripColour(c) if super::super::strip::fixed(c.var()) => vec![fixed(c.var())],
        Item::StripOpacity if super::super::strip::fixed(super::super::strip::OPACITY_VAR) => vec![fixed(super::super::strip::OPACITY_VAR)],
        Item::StripItem(_) | Item::StripColour(_) | Item::StripOpacity => vec![now()],
        Item::Runner(i) => {
            let mut b = vec![next()];
            if super::super::runner::OPTIONS[i].experimental {
                b.push((t("t2.badge.experimental").to_owned(), Tone::Plain));
            }
            b
        }
        Item::Offset(axis) if super::super::position::fixed(axis) => vec![fixed(axis.var())],
        Item::Offset(_) => vec![now()],
        Item::Export
        | Item::Import
        | Item::Restart
        | Item::Profile(_)
        | Item::SaveNow
        | Item::SaveLast
        | Item::PlaceReset
        | Item::ControlsReset
        | Item::StandardFps => Vec::new(),
    }
}

/// A tab's icon, by the message that names it.
fn icon_of(name: &str) -> Icon {
    match name {
        "t2.tab.graphics" => Icon::Graphics,
        "t2.tab.advanced" => Icon::Advanced,
        "look.tab.controls" => Icon::Controls,
        "t2.tab.interface" => Icon::Interface,
        "t2.tab.saves" => Icon::Saves,
        "t2.tab.music" => Icon::Music,
        _ => Icon::Runner,
    }
}

/// The values of a row are short enough to sit side by side as a segmented control.
pub(super) fn short_values(values: &[String]) -> bool {
    (2..=5).contains(&values.len()) && values.iter().all(|v| !v.is_empty() && v.chars().count() <= 13)
}

/// The help's notes without what a badge already says.
fn notes(s: &State, item: Item, all: &[String]) -> Vec<String> {
    let said: Vec<String> = match item {
        Item::Opt(o) => vec![super::super::file::when_localized(s.opts[o].when(s.live))],
        Item::Runner(_) => vec![t("t2.badge.next").to_owned()],
        _ => vec![t("look.console.next").to_owned()],
    };
    let mut out = Vec::new();
    for note in all {
        let (first, second) = note.split_once('\t').unwrap_or((note.as_str(), ""));
        for part in [first, second] {
            let part = part.trim();
            if !part.is_empty() && !said.iter().any(|w| w == part) {
                out.push(part.to_owned());
            }
        }
    }
    out
}

fn menu_view(s: &State) -> MenuView {
    let view = super::view(s);
    let listed = shown(s);
    let (all, tab, page) = (&listed.tabs, listed.tab, listed.page());
    let found = listed.found.is_some();
    let list = rows(page);
    let at = cursor(s, found, tab).min(list.len().saturating_sub(1));
    // The search: open or not, the cursor in its field or among the rows.
    let search = s.menu.look.search.as_ref();
    let in_field = search.is_some_and(|se| se.in_field);
    // The value chosen on the row picked and not applied yet.
    let waiting = s.menu.look.pending.filter(|_| !in_field);
    // The view's lines are this tab's sections, each a heading then its rows, in order.
    let mut lines = Vec::with_capacity(view.lines.len());
    let mut items = list.iter();
    let mut sections = page.sections.iter();
    let mut picked_label = String::new();
    // Profiles side by side (2 to 5 with short names) are one segmented control standing for
    // their rows: the first of each such run says how many follow.
    let view_rows: Vec<(&String, &String)> = view
        .lines
        .iter()
        .filter_map(|l| match l {
            Line::Row { label, value, .. } => Some((label, value)),
            Line::Heading => None,
        })
        .collect();
    let mut group_len = vec![0usize; list.len()];
    let mut i = 0;
    while i < list.len() {
        if matches!(list[i], Item::Profile(_)) {
            let mut j = i;
            while j < list.len() && matches!(list[j], Item::Profile(_)) {
                j += 1;
            }
            let names: Vec<String> = view_rows[i..j.min(view_rows.len())].iter().map(|r| r.0.clone()).collect();
            if names.len() == j - i && short_values(&names) {
                group_len[i] = j - i;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // The row number of the line picked (among the rows, not the headings).
    let picked_row = view.lines.iter().take(view.picked + 1).filter(|l| matches!(l, Line::Row { .. })).count().saturating_sub(1);
    let mut row_no = 0usize;
    // The group being skipped over: its first row's number and its length.
    let mut group: Option<(usize, usize)> = None;
    let mut picked_line = 0usize;
    for (n, line) in view.lines.iter().enumerate() {
        if n == view.picked && matches!(line, Line::Heading) {
            picked_line = lines.len();
        }
        match line {
            Line::Heading => {
                let title = sections.next().map_or("", |sec| t(sec.title));
                lines.push(T2Line::Section(title.to_owned()));
            }
            Line::Row { label, value, values, control, dim, pending } => {
                let item = items.next().copied();
                let this_row = row_no;
                row_no += 1;
                if this_row == picked_row {
                    picked_label = label.clone();
                    picked_line = lines.len();
                }
                if let Some((first, len)) = group {
                    if this_row < first + len {
                        // A member of the group drawn above: the cursor is on its value.
                        if this_row == picked_row {
                            picked_line = lines.len() - 1;
                        }
                        continue;
                    }
                    group = None;
                }
                if group_len[this_row] > 1 {
                    let len = group_len[this_row];
                    let options: Vec<String> = view_rows[this_row..this_row + len].iter().map(|r| r.0.clone()).collect();
                    let at = view_rows[this_row..this_row + len].iter().position(|r| *r.1 == t("t2.profile.active"));
                    // (The ring is on the profile A applies: the one the cursor is on, when it is
                    // not the one in place.)
                    let cursor = (this_row..this_row + len).contains(&picked_row).then(|| picked_row - this_row).filter(|_| !in_field);
                    group = Some((this_row, len));
                    lines.push(T2Line::Row(Row {
                        label: t("t2.profile.group").to_owned(),
                        value: at.map(|k| options[k].clone()).unwrap_or_default(),
                        control: T2Control::Segmented { options, at, cursor, span: len },
                        dim: false,
                        dot: None,
                        changed: false,
                    }));
                    continue;
                }
                // A few short values (display mode, DLSS mode...) sit side by side.
                let segmented = match item {
                    Some(it) if matches!(control, Control::Choice) && !*dim && short_values(values) => values_of(s, &it)
                        .filter(|&(n, _)| n == values.len())
                        .map(|_| T2Control::Segmented { options: values.clone(), at: in_place(s, it), cursor: waiting.filter(|_| this_row == picked_row), span: 1 }),
                    _ => None,
                };
                // A value chosen and not applied shows in the row, where it is no segment.
                let chosen = waiting.filter(|_| this_row == picked_row && item.is_some_and(|it| confirmed(s, it))).and_then(|k| values.get(k));
                let value = chosen.unwrap_or(value);
                let (control, value, dot) = match (item, control) {
                    (Some(Item::Profile(_)), _) if value == t("t2.profile.active") => (T2Control::Info, value.clone(), Some(Tone::Ok)),
                    // The preset is applied (or put back) as a whole: a button.
                    (Some(Item::Start(k)), _) if super::super::extra::STARTS[k].key == "graphics_preset" && !*dim => (T2Control::Action, value.clone(), None),
                    (
                        Some(
                            Item::Profile(_)
                            | Item::SaveNow
                            | Item::Export
                            | Item::Import
                            | Item::Restart
                            | Item::PlaceReset
                            | Item::ControlsReset
                            | Item::StandardFps,
                        ),
                        _,
                    ) => (T2Control::Action, value.clone(), None),
                    // A key: its name, Enter to change it.
                    (Some(Item::Bind(_)), _) => (T2Control::Choice { many: false }, value.clone(), None),
                    // Stepped by left and right: its arrows, unless the environment fixes it.
                    (Some(Item::Offset(_)), _) => (T2Control::Choice { many: !*dim }, value.clone(), None),
                    (Some(Item::SaveLast), _) => (T2Control::Info, value.clone(), None),
                    // Stepped by left and right like the offsets.
                    (Some(Item::StripOpacity), _) => (T2Control::Choice { many: !*dim }, value.clone(), None),
                    (_, Control::Choice) if segmented.is_some() => (segmented.clone().unwrap_or(T2Control::Info), value.clone(), None),
                    (_, Control::Swatch(colour)) => (T2Control::Swatch { colour: *colour }, value.clone(), None),
                    (_, Control::Switch(on)) => (T2Control::Switch(*on), value.clone(), None),
                    (_, Control::Choice) => (T2Control::Choice { many: values.len() > 1 && !*dim }, value.clone(), None),
                };
                let dot = dot.or(pending.then_some(Tone::Wait));
                let changed = !*dim && item.is_some_and(|it| changed(s, it));
                lines.push(T2Line::Row(Row { label: label.clone(), value, control, dim: *dim, dot, changed }));
            }
        }
    }
    let item = list.get(at).copied();
    let choosing = view.choosing.map(|cursor| Choosing {
        title: picked_label.clone(),
        caption: t("t2.choose.caption").to_owned(),
        options: view.options.clone(),
        cursor,
    });
    let help = if in_field {
        // The cursor is in the search: what it looks for, in place of a row's help.
        Help { title: t("t2.search.help.title").to_owned(), text: t("t2.search.help.text").to_owned(), badges: Vec::new(), notes: Vec::new() }
    } else {
        Help {
            title: picked_label,
            text: view.help_text.clone(),
            badges: item.map(|i| badges(s, i)).unwrap_or_default(),
            notes: item.map(|i| notes(s, i, &view.notes)).unwrap_or_default(),
        }
    };
    // What is chosen and waits for A, by its name.
    let in_run = item.is_some_and(|i| matches!(i, Item::Profile(_))) && super::profile_runs(&list).iter().any(|&(a, n)| (a..a + n).contains(&at));
    let waiting_name = waiting.and_then(|k| match item {
        Some(Item::Profile(_)) => Some(help.title.clone()),
        _ => view.options.get(k).map(|o| o.0.clone()),
    });
    let note = match (&s.menu.note, waiting_name) {
        (Some(n), _) => Some((n.clone(), Tone::Plain)),
        (None, Some(name)) => Some((larp_core::i18n::format("t2.pending.note", &[&name]), Tone::Wait)),
        (None, None) => view.foot_note.clone().map(|n| (n, Tone::Wait)),
    };
    // The foot: what the keys do on the row under the cursor, and nothing they do not do.
    let hint = |key: Key, message: &str| (key, t(message).to_owned());
    let back = if search.is_some() { hint(Key::Back, "t2.hint.clear") } else { hint(Key::Back, "t2.hint.close") };
    let reset = hint(Key::Reset, "t2.hint.default");
    let editing = s.menu.rebind.is_some() || s.menu.typing.is_some() || choosing.is_some();
    let mut hints = if s.menu.rebind.is_some() {
        // Waiting for the new key: Escape (or B) cancels; the note says Delete unbinds.
        vec![hint(Key::Back, "t2.hint.cancel")]
    } else if s.menu.typing.is_some() {
        // A colour's code being typed: Enter takes it, Escape gives up.
        vec![hint(Key::Confirm, "t2.hint.confirm"), hint(Key::Back, "t2.hint.cancel")]
    } else if choosing.is_some() {
        vec![hint(Key::Move, "t2.hint.browse"), hint(Key::Confirm, "t2.hint.apply"), hint(Key::Back, "t2.hint.cancel")]
    } else if in_field {
        // In the search: left and right go through the quick filters, down goes to the rows.
        vec![hint(Key::Sides, "t2.hint.filters"), hint(Key::Move, "t2.hint.results"), back]
    } else if waiting.is_some() {
        // A value chosen and not applied: A applies it, B gives it up.
        vec![hint(Key::Sides, "t2.hint.select"), hint(Key::Confirm, "t2.hint.apply"), hint(Key::Back, "t2.hint.cancel")]
    } else {
        match item {
            // A figure: Enter or left/right shows or hides it; with Shift or a trigger it moves.
            Some(Item::StripItem(_)) => vec![hint(Key::Confirm, "t2.hint.show_hide"), hint(Key::Step, "t2.hint.move"), back, reset],
            // (A pad changes the colour with left and right; the keyboard types its code too.)
            Some(Item::StripColour(_)) if s.menu.look.pad => vec![hint(Key::Sides, "t2.hint.change"), back, reset],
            Some(Item::StripColour(_)) => vec![hint(Key::Sides, "t2.hint.change"), hint(Key::Confirm, "t2.hint.type_code"), back, reset],
            // A stepped row: Shift or a trigger takes ten steps at a time.
            Some(Item::Offset(_) | Item::StripOpacity) => vec![hint(Key::Sides, "t2.hint.change"), hint(Key::Step, "t2.hint.coarse"), back, reset],
            Some(Item::Bind(_)) => vec![hint(Key::Confirm, "t2.hint.rebind"), back, reset],
            // The profiles side by side, and the rows whose change is dear: left and right
            // choose, A applies.
            Some(Item::Profile(_)) if in_run => vec![hint(Key::Sides, "t2.hint.select"), hint(Key::Confirm, "t2.hint.apply"), back],
            Some(i) if confirmed(s, i) => {
                let mut h = vec![hint(Key::Sides, "t2.hint.select"), hint(Key::Confirm, "t2.hint.apply"), back];
                if i != Item::Heap {
                    h.push(reset);
                }
                h
            }
            Some(Item::Profile(_)) => vec![hint(Key::Confirm, "t2.hint.apply"), back],
            Some(Item::Start(k)) if super::super::extra::STARTS[k].key == "graphics_preset" => vec![hint(Key::Confirm, "t2.hint.apply"), back],
            Some(Item::Start(k)) if super::super::extra::STARTS[k].key == "panel_shown" => vec![hint(Key::Confirm, "t2.hint.show_hide"), back],
            Some(Item::Export | Item::Import | Item::Restart | Item::SaveNow | Item::PlaceReset | Item::ControlsReset | Item::StandardFps) => {
                vec![hint(Key::Confirm, "t2.hint.confirm"), back]
            }
            Some(Item::SaveLast) | None => vec![back],
            // A switch: A, left or right flips it.
            Some(_) if matches!(lines.get(picked_line), Some(T2Line::Row(Row { control: T2Control::Switch(_), .. }))) => {
                vec![hint(Key::Confirm, "t2.hint.toggle"), back, reset]
            }
            // A row of values: left and right change it at once.
            Some(_) => vec![hint(Key::Sides, "t2.hint.change"), back, reset],
        }
    };
    // (While the search is open the keyboard's Space is a letter: only a pad has a default key.)
    if search.is_some() && !s.menu.look.pad {
        hints.retain(|(key, _)| *key != Key::Reset);
    }
    // The tabs' keys and the tab's reset, once nothing is being edited (and no search is open:
    // what it found is no tab).
    if !editing && search.is_none() {
        hints.push((Key::Tabs, t("t2.hint.tabs").to_owned()));
        if waiting.is_none() {
            hints.push((Key::ResetAll, t("look.foot.reset_all").to_owned()));
        }
    }
    let search_view = SearchView {
        query: search.map(|se| se.query.clone()).unwrap_or_default(),
        placeholder: t("t2.search.placeholder").to_owned(),
        open: search.is_some(),
        focus: in_field,
        results: found,
        count: if found { larp_core::i18n::format("t2.search.count", &[&list.len()]) } else { String::new() },
        chips: if search.is_some() { CHIPS.iter().map(|k| t(k).to_owned()).collect() } else { Vec::new() },
        chip: search.and_then(|se| se.chip),
        empty: (found && list.is_empty()).then(|| {
            (larp_core::i18n::format("t2.search.empty", &[&search.map(|se| se.query.trim()).unwrap_or_default()]), t("t2.search.empty_hint").to_owned())
        }),
    };
    MenuView {
        name: larp_gpu::overlay::t2::runner_name(),
        version: larp_gpu::overlay::t2::runner_version(),
        fps: larp_gpu::overlay::perf::recent_fps(1).map(|f| f as f32),
        paused: crate::modules::lifecycle::menu_pauses().then(|| t("t2.paused").to_owned()),
        tabs: all.iter().map(|tb| t(tb.name).to_owned()).collect(),
        tab_icons: all.iter().map(|tb| icon_of(tb.name)).collect(),
        tab,
        lines,
        picked: picked_line,
        help,
        choosing,
        hints,
        device: match (s.menu.look.pad, s.menu.look.playstation) {
            (false, _) => Device::Keyboard,
            (true, false) => Device::Xbox,
            (true, true) => Device::PlayStation,
        },
        keys: KeyNames {
            enter: t("t2.key.enter").to_owned(),
            escape: t("t2.key.escape").to_owned(),
            space: t("t2.key.space").to_owned(),
            shift: t("t2.key.shift").to_owned(),
        },
        note,
        confirm: view.ask_reset.then(|| Confirm {
            title: t("look.reset.title").to_owned(),
            text: t("look.reset.text").to_owned(),
            yes: t("look.reset.yes").to_owned(),
            no: t("look.reset.no").to_owned(),
        }),
        see: view.see,
        text_scale: view.text,
        hover: s.menu.pointer.hover,
        scroll: s.menu.look.scroll,
        pending: t("t2.badge.next").to_owned(),
        search: search_view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tabs;

    /// The real tabs and rows (every option of the settings file at its default), painted as a
    /// 1920 x 1080 output shows them, in French: one picture a tab, into
    /// `LARP_MENU_PREVIEW_DIR` (by default `apercus-menu` beside the source folder).
    #[test]
    #[ignore = "writes pictures; run with -- --ignored"]
    fn render_real_menu_preview() {
        larp_core::i18n::set_language(Some("fr"));
        let dir = match std::env::var_os("LARP_MENU_PREVIEW_DIR") {
            Some(d) => std::path::PathBuf::from(d),
            None => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("apercus-menu"),
        };
        std::fs::create_dir_all(&dir).expect("the folder");
        let scratch = std::env::temp_dir().join(format!("larp-t2-preview-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let mut s = State {
            path: scratch.join("settings.ini"),
            file: super::super::super::file::File::parse(""),
            opts: larp_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: super::super::super::menu::Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        // Three profiles side by side (each sets options the title keeps in its block, so that
        // applying one here reaches nothing but this state), the second in place.
        super::super::super::profiles::set_for_test(
            r#"{"version": 1, "profils": [
                {"id": "performance", "nom": "Performance", "reglages": {"taa": "0", "motion_blur": "off"}},
                {"id": "equilibre", "nom": "Équilibré", "reglages": {"taa": "1", "motion_blur": "off"}},
                {"id": "qualite", "nom": "Qualité", "reglages": {"taa": "2", "motion_blur": "on"}}
            ]}"#,
        );
        let _ = super::super::super::profiles::apply(&mut s, 1);
        let (w, h) = (1920, 1080);
        let save = |name: &str, rgb: Vec<[u8; 3]>| larp_gpu::overlay::t2::write_png(&dir.join(name), w, h, &rgb).unwrap();
        let paint = |v: &MenuView| larp_gpu::overlay::t2::menu_preview(v, w, h, 1.0).expect("painted");
        let count = tabs(&s).len();
        for tab in 0..count {
            s.menu.look.tab = tab;
            s.menu.look.row = vec![4; count];
            s.menu.look.pad = tab % 3 != 0;
            s.menu.look.playstation = tab % 3 == 2;
            let v = menu_view(&s);
            let name = v.tabs[tab].to_lowercase().replace([' ', '’', '\''], "-");
            save(&format!("onglet-{:02}-{name}.png", tab + 1), paint(&v));
        }
        use super::super::super::menu::{DOWN, RIGHT, SEARCH};
        // A profile chosen with right and not applied (an Xbox pad): the one in place keeps its
        // white pill, the one chosen has the accent's; then the same half way there.
        s.menu.look.tab = 0;
        s.menu.look.row = vec![0; count];
        s.menu.look.row[0] = 1;
        s.menu.look.pad = true;
        s.menu.look.playstation = false;
        let before = menu_view(&s);
        save("attente-0-profil-actif.png", paint(&before));
        super::super::act_on(&mut s, RIGHT);
        let waiting = menu_view(&s);
        save("attente-1-profil-choisi-non-applique.png", paint(&waiting));
        save("mouvement-pastille-a-mi-course.png", larp_gpu::overlay::t2::menu_preview_between(&before, &waiting, w, h, 0.35).expect("painted"));
        super::super::act_on(&mut s, DOWN);
        let below = menu_view(&s);
        save("mouvement-curseur-a-mi-course.png", larp_gpu::overlay::t2::menu_preview_between(&waiting, &below, w, h, 0.35).expect("painted"));
        // A dear row (the sync interval: the title's frame reset), a value chosen and not applied.
        let sync = s.opts.iter().position(|o| o.def.key == "sync_interval").expect("the option");
        s.menu.look.row[0] = rows(&tabs(&s)[0]).iter().position(|i| *i == Item::Opt(sync)).expect("its row");
        super::super::act_on(&mut s, RIGHT);
        super::super::act_on(&mut s, RIGHT);
        save("attente-2-valeur-choisie-non-appliquee.png", paint(&menu_view(&s)));
        super::super::leave(&mut s);
        // The search: typed on the keyboard, with what it found; nothing found; and on a pad,
        // the quick filters.
        s.menu.look.pad = false;
        let tab_view = menu_view(&s);
        for c in "ombres".chars() {
            super::super::search_typed(&mut s, super::super::Typed::Letter(c));
        }
        let found = menu_view(&s);
        save("recherche-1-resultats.png", paint(&found));
        save("mouvement-fondu-vers-recherche.png", larp_gpu::overlay::t2::menu_preview_between(&tab_view, &found, w, h, 0.35).expect("painted"));
        super::super::act_on(&mut s, DOWN);
        super::super::act_on(&mut s, DOWN);
        save("recherche-2-resultat-choisi.png", paint(&menu_view(&s)));
        super::super::search_typed(&mut s, super::super::Typed::Clear);
        for c in "zzzqq".chars() {
            super::super::search_typed(&mut s, super::super::Typed::Letter(c));
        }
        save("recherche-3-aucun-resultat.png", paint(&menu_view(&s)));
        super::super::leave(&mut s);
        s.menu.look.pad = true;
        super::super::act_on(&mut s, SEARCH);
        save("recherche-4-manette-ouverte.png", paint(&menu_view(&s)));
        super::super::act_on(&mut s, RIGHT);
        super::super::act_on(&mut s, RIGHT);
        save("recherche-5-manette-filtre-rapide.png", paint(&menu_view(&s)));
        super::super::leave(&mut s);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// What the pointer finds along a tab's list is the rows in their order, none twice and none
    /// skipped, so that a click lands on the row drawn under it.
    #[test]
    fn the_pointer_finds_the_rows_in_order() {
        use larp_gpu::overlay::t2::menu::{Hit, locate};
        larp_core::i18n::set_language(Some("en"));
        let scratch = std::env::temp_dir().join(format!("larp-t2-hits-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let s = State {
            path: scratch.join("settings.ini"),
            file: super::super::super::file::File::parse(""),
            opts: larp_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: super::super::super::menu::Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let count = tabs(&s).len();
        for tab in 0..count {
            let mut s2 = State {
                path: s.path.clone(),
                file: super::super::super::file::File::parse(""),
                opts: s.opts.iter().map(|o| super::super::super::Opt { def: o.def, wanted: None, running: None, queued: None, title: None, env: None }).collect(),
                menu: super::super::super::menu::Menu::default(),
                manager: None,
                live: true,
                applied: true,
            };
            s2.menu.look.tab = tab;
            let last = rows(&tabs(&s2)[tab]).len() - 1;
            for cursor in [0, last / 2, last] {
            s2.menu.look.row = vec![cursor; count];
            let v = menu_view(&s2);
            let rows_drawn = v.lines.iter().filter(|l| matches!(l, T2Line::Row(_))).count();
            let mut seen: Vec<usize> = Vec::new();
            for y in 0..1080 {
                // A point in the list's column, then over a segmented control's right end.
                for x in (0..40).map(|k| 100.0 + k as f32 * 40.0) {
                    if let Some(p) = locate(&v, 1920, 1080, x, y as f32)
                        && let Some(Hit::Row(n) | Hit::Segment(n, _)) = p.hit
                        && seen.last() != Some(&n)
                    {
                        seen.push(n);
                    }
                }
            }
            assert!(seen.windows(2).all(|w| w[0] < w[1]), "tab {tab}: rows found out of order {seen:?}");
            assert!(seen.len() <= rows_drawn, "tab {tab}: {seen:?}");
            println!("tab {tab} cursor {cursor}: lines {} rows {rows_drawn} found {seen:?}", v.lines.len());
            }
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// The search and what moves, as the panel paints them from the real rows: the pointer finds
    /// the field and its quick filters where they are drawn, the foot says what the keys do on
    /// the row under the cursor, and a move ends on the very picture of the view it goes to.
    #[test]
    fn the_search_and_the_moves_are_painted_from_the_real_rows() {
        use larp_gpu::overlay::t2::menu::{Hit, locate, paint, paint_between};
        use super::super::super::menu::{DOWN, RIGHT, SEARCH};
        if !larp_gpu::overlay::t2::text::ready() {
            return;
        }
        let scratch = std::env::temp_dir().join(format!("larp-t2-search-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let mut s = State {
            path: scratch.join("settings.ini"),
            file: super::super::super::file::File::parse(""),
            opts: larp_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: super::super::super::menu::Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let count = tabs(&s).len();
        s.menu.look.row = vec![0; count];
        let (w, h) = (1920, 1080);
        let hits = |v: &MenuView| -> Vec<Hit> {
            let mut seen = Vec::new();
            for y in (80..170).step_by(3) {
                for x in (100..800).step_by(6) {
                    if let Some(hit) = locate(v, w, h, x as f32, y as f32).and_then(|p| p.hit)
                        && !seen.contains(&hit)
                    {
                        seen.push(hit);
                    }
                }
            }
            seen
        };
        // Closed: the field is there to click, no filter is; a plain row's foot has no "apply".
        let closed = menu_view(&s);
        assert!(!closed.search.open && closed.search.chips.is_empty());
        assert!(hits(&closed).contains(&Hit::Search));
        assert!(!hits(&closed).iter().any(|h| matches!(h, Hit::Chip(_))));
        // Open on a pad: every filter is found, the cursor is in the field, no row is lit.
        s.menu.look.pad = true;
        super::super::act_on(&mut s, SEARCH);
        let open = menu_view(&s);
        assert!(open.search.open && open.search.focus && !open.search.results);
        let seen = hits(&open);
        assert!(seen.contains(&Hit::Search) && seen.contains(&Hit::Chip(0)), "{seen:?}");
        assert!(open.hints.iter().any(|(k, _)| *k == Key::Sides) && open.hints.iter().all(|(k, _)| *k != Key::Tabs && *k != Key::ResetAll));
        // A filter: what was found, every row with the tab it is from as its section.
        super::super::act_on(&mut s, RIGHT);
        let found = menu_view(&s);
        assert!(found.search.results && found.search.empty.is_none() && found.search.chip == Some(0));
        assert!(matches!(found.lines.first(), Some(T2Line::Section(_))));
        assert!(found.lines.iter().any(|l| matches!(l, T2Line::Row(_))));
        // Into the rows: the move from the field to the first row ends on that view's picture.
        super::super::act_on(&mut s, DOWN);
        let first = menu_view(&s);
        assert!(!first.search.focus);
        super::super::act_on(&mut s, DOWN);
        let second = menu_view(&s);
        assert_ne!(first.picked, second.picked);
        let whole = paint(&second, w, h).expect("painted");
        assert_eq!(paint_between(&first, &second, w, h, 1.0).expect("painted").2, whole.2, "the move ends on the view");
        assert_ne!(paint_between(&first, &second, w, h, 0.3).expect("painted").2, whole.2, "half way, the cursor is between the rows");
        assert_ne!(paint_between(&open, &found, w, h, 0.3).expect("painted").2, paint(&found, w, h).expect("painted").2, "one list fades into the other");
        // Nothing found: said in the list's place.
        for c in "zzzqq".chars() {
            super::super::search_typed(&mut s, super::super::Typed::Letter(c));
        }
        let none = menu_view(&s);
        assert!(none.search.empty.is_some() && none.lines.is_empty());
        assert!(paint(&none, w, h).is_some());
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// The foot says what the keys do on the row under the cursor: "apply" and "cancel" while a
    /// profile is chosen and not applied, and the ring is on the profile chosen.
    #[test]
    fn the_foot_and_the_ring_say_what_a_applies() {
        use super::super::super::menu::{BACK, RIGHT};
        super::super::super::profiles::set_for_test(
            r#"{"version": 1, "profils": [
                {"id": "a", "nom": "Fast", "reglages": {"taa": "0"}},
                {"id": "b", "nom": "Even", "reglages": {"taa": "1"}},
                {"id": "c", "nom": "Fine", "reglages": {"taa": "2"}}
            ]}"#,
        );
        let scratch = std::env::temp_dir().join(format!("larp-t2-foot-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let mut s = State {
            path: scratch.join("settings.ini"),
            file: super::super::super::file::File::parse(""),
            opts: larp_game::settings::SETTINGS
                .iter()
                .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: super::super::super::menu::Menu::default(),
            manager: None,
            live: true,
            applied: true,
        };
        let _ = super::super::super::profiles::apply(&mut s, 0);
        let count = tabs(&s).len();
        s.menu.look.tab = 0;
        s.menu.look.row = vec![0; count];
        let group = |v: &MenuView| match &v.lines[v.picked] {
            T2Line::Row(Row { control: T2Control::Segmented { at, cursor, .. }, .. }) => (*at, *cursor),
            other => panic!("the profiles are one control: {other:?}"),
        };
        let keys = |v: &MenuView| v.hints.iter().map(|(k, _)| *k).collect::<Vec<_>>();
        let v = menu_view(&s);
        assert_eq!(group(&v), (Some(0), Some(0)), "the cursor is on the profile in place");
        assert_eq!(keys(&v)[..3], [Key::Sides, Key::Confirm, Key::Back]);
        assert!(v.note.is_none());
        super::super::act_on(&mut s, RIGHT);
        let v = menu_view(&s);
        assert_eq!(group(&v), (Some(0), Some(1)), "the one in place keeps its pill, the one chosen has the ring");
        assert_eq!(keys(&v), [Key::Sides, Key::Confirm, Key::Back, Key::Tabs], "apply or cancel; the tabs still turn (and give the choice up)");
        assert!(v.note.as_ref().is_some_and(|(text, tone)| text.contains("Even") && *tone == Tone::Wait), "{:?}", v.note);
        super::super::act_on(&mut s, BACK);
        let v = menu_view(&s);
        assert_eq!(group(&v), (Some(0), Some(0)));
        assert!(v.note.is_none());
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
