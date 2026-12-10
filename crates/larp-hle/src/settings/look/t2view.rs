//! The menu as T2's Daddy's panel shows it (`larp_gpu::overlay::t2::menu`): the tabs, rows and
//! values `super::view` reads, with what each row's change does as a badge (now, next launch,
//! fixed elsewhere), the action rows as buttons, and the buttons of the device last used at the
//! foot.

use larp_game::settings::When;
use larp_gpu::overlay::t2::Icon;
use larp_gpu::overlay::t2::menu::{Choosing, Confirm, Control as T2Control, Device, Help, Key, KeyNames, Line as T2Line, MenuView, Row, Tone};

use super::super::{State, menu};
use super::{Control, Item, Line, rows, t, tabs, values_of};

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
    let all = tabs(s);
    let tab = s.menu.look.tab.min(all.len() - 1);
    let list = rows(&all[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    // The view's lines are this tab's sections, each a heading then its rows, in order.
    let mut lines = Vec::with_capacity(view.lines.len());
    let mut items = list.iter();
    let mut sections = all[tab].sections.iter();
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
    let picked_row = view.lines[..=view.picked.min(view.lines.len().saturating_sub(1))].iter().filter(|l| matches!(l, Line::Row { .. })).count().saturating_sub(1);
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
                    let cursor = (this_row..this_row + len).contains(&picked_row).then(|| picked_row - this_row);
                    group = Some((this_row, len));
                    lines.push(T2Line::Row(Row {
                        label: t("t2.profile.group").to_owned(),
                        value: at.map(|k| options[k].clone()).unwrap_or_default(),
                        control: T2Control::Segmented { options, at, cursor, span: len },
                        dim: false,
                        dot: None,
                    }));
                    continue;
                }
                // A few short values (display mode, DLSS mode...) sit side by side.
                let segmented = match item {
                    Some(it) if matches!(control, Control::Choice) && !*dim && short_values(values) => values_of(s, &it)
                        .filter(|&(n, _)| n == values.len())
                        .map(|(_, now)| T2Control::Segmented { options: values.clone(), at: Some(now), cursor: None, span: 1 }),
                    _ => None,
                };
                let (control, value, dot) = match (item, control) {
                    (Some(Item::Profile(_)), _) if value == t("t2.profile.active") => (T2Control::Info, value.clone(), Some(Tone::Ok)),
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
                lines.push(T2Line::Row(Row { label: label.clone(), value, control, dim: *dim, dot }));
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
    let help = Help {
        title: picked_label,
        text: view.help_text.clone(),
        badges: item.map(|i| badges(s, i)).unwrap_or_default(),
        notes: item.map(|i| notes(s, i, &view.notes)).unwrap_or_default(),
    };
    let note = match &s.menu.note {
        Some(n) => Some((n.clone(), Tone::Plain)),
        None => view.foot_note.clone().map(|n| (n, Tone::Wait)),
    };
    let hints = if s.menu.rebind.is_some() {
        // Waiting for the new key: Escape (or B) cancels; the note says Delete unbinds.
        vec![(Key::Back, t("t2.hint.cancel").to_owned())]
    } else if s.menu.typing.is_some() {
        // A colour's code being typed: Enter takes it, Escape gives up.
        vec![(Key::Confirm, t("t2.hint.confirm").to_owned()), (Key::Back, t("t2.hint.cancel").to_owned())]
    } else if matches!(item, Some(Item::StripItem(_))) && choosing.is_none() {
        // A figure: Enter or left/right shows or hides it; with Shift or a trigger it moves.
        vec![
            (Key::Confirm, t("t2.hint.show_hide").to_owned()),
            (Key::Step, t("t2.hint.move").to_owned()),
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
        ]
    } else if matches!(item, Some(Item::StripColour(_))) && s.menu.look.pad && choosing.is_none() {
        // (A pad changes the colour with left and right; A does nothing here.)
        vec![
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
        ]
    } else if matches!(item, Some(Item::StripColour(_))) && choosing.is_none() {
        vec![
            (Key::Confirm, t("t2.hint.type_code").to_owned()),
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
        ]
    } else if choosing.is_some() {
        vec![(Key::Move, t("t2.hint.browse").to_owned()), (Key::Confirm, t("t2.hint.confirm").to_owned()), (Key::Back, t("t2.hint.cancel").to_owned())]
    } else if matches!(item, Some(Item::Offset(_) | Item::StripOpacity)) {
        // A stepped row: Enter does nothing there; Shift or a trigger takes ten steps at a time.
        vec![
            (Key::Step, t("t2.hint.coarse").to_owned()),
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
            (Key::ResetAll, t("look.foot.reset_all").to_owned()),
        ]
    } else if matches!(item, Some(Item::Bind(_))) {
        vec![
            (Key::Confirm, t("t2.hint.rebind").to_owned()),
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
            (Key::ResetAll, t("look.foot.reset_all").to_owned()),
        ]
    } else if item.is_some_and(|i| {
        values_of(s, &i).is_some_and(|(n, _)| n > 2) && !matches!(i, Item::Start(k) if super::super::extra::STARTS[k].key == "graphics_preset")
    }) {
        // A row of several values: left and right change it, A does nothing there.
        vec![
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
            (Key::ResetAll, t("look.foot.reset_all").to_owned()),
        ]
    } else {
        vec![
            (Key::Confirm, t("t2.hint.select").to_owned()),
            (Key::Back, t("t2.hint.close").to_owned()),
            (Key::Reset, t("t2.hint.default").to_owned()),
            (Key::ResetAll, t("look.foot.reset_all").to_owned()),
        ]
    };
    // The tabs' keys, once the tab is not being edited.
    let mut hints = hints;
    if s.menu.rebind.is_none() && s.menu.typing.is_none() && choosing.is_none() {
        hints.push((Key::Tabs, t("t2.hint.tabs").to_owned()));
    }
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let count = tabs(&s).len();
        for tab in 0..count {
            s.menu.look.tab = tab;
            s.menu.look.row = vec![1; count];
            s.menu.look.pad = tab % 3 != 0;
            s.menu.look.playstation = tab % 3 == 2;
            let v = menu_view(&s);
            let name = v.tabs[tab].to_lowercase().replace([' ', '’', '\''], "-");
            let rgb = larp_gpu::overlay::t2::menu_preview(&v, 1920, 1080, 1.0).expect("painted");
            larp_gpu::overlay::t2::write_png(&dir.join(format!("onglet-{:02}-{name}.png", tab + 1)), 1920, 1080, &rgb).unwrap();
        }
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
}
