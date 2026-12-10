//! Pictures of the look without the game, to judge it before a run:
//! `cargo test -p larp-gpu render_menu_preview -- --ignored` writes PNG files of the menu (French,
//! sample rows, its tabs down the left, keyboard, Xbox and PlayStation buttons), its F9 strip
//! section, the strip (by default, and with every figure on no background in pink), a notice and
//! the pipelines' progress, as a 1920 x 1080 output shows them, into `LARP_MENU_PREVIEW_DIR` (by
//! default `apercus-menu` beside the source folder).

use super::Icon;
use super::menu::{Choosing, Confirm, Control, Device, Help, Hit, Key, KeyNames, Line, MenuView, Row, SearchView, Tone};

fn row(label: &str, value: &str, control: Control) -> Line {
    Line::Row(Row { label: label.into(), value: value.into(), control, dim: false, dot: None, changed: false })
}

fn french_keys() -> KeyNames {
    KeyNames { enter: "Entrée".into(), escape: "Échap".into(), space: "Espace".into(), shift: "Maj".into() }
}

fn hints() -> Vec<(Key, String)> {
    vec![
        (Key::Confirm, "Choisir".into()),
        (Key::Back, "Fermer".into()),
        (Key::Reset, "Défaut".into()),
        (Key::ResetAll, "Tout réinitialiser".into()),
    ]
}

fn tabs() -> Vec<String> {
    [
        "Graphismes",
        "Graphismes avancés (non testés)",
        "Commandes",
        "Interface",
        "Sauvegardes",
        "Musique",
        "Runner",
    ]
    .map(String::from)
    .to_vec()
}

fn base(tab: usize, lines: Vec<Line>, picked: usize, help: Help, device: Device) -> MenuView {
    MenuView {
        name: "T2's Daddy".into(),
        version: larp_core::PRODUCT_VERSION.into(),
        fps: Some(41.0),
        paused: Some("En pause".into()),
        tabs: tabs(),
        tab_icons: vec![Icon::Graphics, Icon::Advanced, Icon::Controls, Icon::Interface, Icon::Saves, Icon::Music, Icon::Runner],
        tab,
        lines,
        picked,
        help,
        choosing: None,
        hints: hints(),
        device,
        keys: french_keys(),
        note: None,
        confirm: None,
        see: 20,
        text_scale: 1.0,
        hover: None,
        scroll: None,
        pending: "Au prochain lancement".into(),
        search: SearchView::default(),
    }
}

fn display(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Profils".into()),
        row("Qualité", "Appliquer", Control::Action),
        Line::Row(Row { label: "Équilibré".into(), value: "Actif".into(), control: Control::Info, dim: false, dot: Some(Tone::Ok), changed: false }),
        row("Performance", "Appliquer", Control::Action),
        row("Beau", "Appliquer", Control::Action),
        Line::Section("Affichage".into()),
        row("Mode d’affichage", "Fenêtré sans bordure", Control::Choice { many: true }),
        Line::Row(Row {
            label: "Résolution de sortie".into(),
            value: "2560x1440".into(),
            control: Control::Choice { many: true },
            dim: false,
            dot: Some(Tone::Wait),
            changed: false,
        }),
        row("Limite d’images", "60", Control::Choice { many: true }),
        row("Synchronisation verticale", "", Control::Switch(true)),
        row("Console", "Xbox Series X", Control::Choice { many: true }),
        Line::Section("DLSS".into()),
        row("Mise à l’échelle", "DLSS", Control::Choice { many: true }),
        row("Mode de mise à l’échelle", "qualité", Control::Choice { many: true }),
        Line::Section("Luminosité".into()),
        row("Gamma", "défaut (T2's Daddy)", Control::Choice { many: true }),
        row("Exposition", "0", Control::Choice { many: true }),
    ];
    let help = Help {
        title: "Mode d’affichage".into(),
        text: "Fenêtré ou fenêtre sans bordure qui couvre l’écran. Alt+Entrée bascule aussi entre les deux pendant le jeu."
            .into(),
        badges: vec![("En direct".into(), Tone::Ok)],
        notes: vec!["Cette session : fenêtre sans bordure.".into()],
    };
    base(0, lines, 6, help, device)
}

fn runner(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Performance et mémoire".into()),
        Line::Row(Row {
            label: "Barrières de la carte graphique".into(),
            value: "Doublons seulement".into(),
            control: Control::Choice { many: true },
            dim: false,
            dot: Some(Tone::Wait),
            changed: false,
        }),
        row("Priorité des fils de préparation", "Par défaut (non)", Control::Choice { many: true }),
        row("Attente Reflex avant chaque image", "Par défaut (oui)", Control::Choice { many: true }),
        row("Recyclage de la mémoire des commandes", "Oui (256)", Control::Choice { many: true }),
        Line::Section("Radio musique".into()),
        row("Radio du jeu", "Spotify", Control::Choice { many: true }),
        row("Volume de base", "40", Control::Choice { many: true }),
        Line::Section("Avancé".into()),
        row("Shaders : barrières à 32 fils", "Par défaut (celui du runner)", Control::Choice { many: true }),
    ];
    let help = Help {
        title: "Barrières de la carte graphique".into(),
        text: "Retire des attentes inutiles entre étapes de la carte, pour gagner des images par seconde. Non validé : si l’image se corrompt ou que le jeu plante, remets sur Non.".into(),
        badges: vec![("Au prochain lancement".into(), Tone::Wait), ("Expérimental".into(), Tone::Plain)],
        notes: vec!["Cette session : Par défaut (non). Écrit dans launcher.ini (LARP_BARRIERS).".into()],
    };
    let mut v = base(5, lines, 1, help, device);
    v.note = Some(("LARP_BARRIERS = dedup écrit dans launcher.ini (prochain lancement).".into(), Tone::Plain));
    v
}

fn saves(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Maintenant".into()),
        row("Sauvegarder maintenant", "Sauvegarder", Control::Action),
        row("Dernière sauvegarde", "Il y a 12 min", Control::Info),
        Line::Section("Sauvegardes".into()),
        row("Assistant de sauvegarde", "Activé", Control::Choice { many: true }),
        row("Proposition de sauvegarde", "Par défaut (15 min)", Control::Choice { many: true }),
        row("Touche de sauvegarde", "Par défaut (F11)", Control::Choice { many: true }),
    ];
    let help = Help {
        title: "Sauvegarder maintenant".into(),
        text: "Ferme le menu et demande une sauvegarde au jeu, comme le combo LB + RB + bas. Le jeu peut refuser pendant une mission, un combat ou une poursuite.".into(),
        badges: Vec::new(),
        notes: Vec::new(),
    };
    base(4, lines, 1, help, device)
}

fn profiles(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Profils".into()),
        row("Qualité", "Appliquer", Control::Action),
        Line::Row(Row { label: "Équilibré".into(), value: "Actif".into(), control: Control::Info, dim: false, dot: Some(Tone::Ok), changed: false }),
        row("Performance", "Appliquer", Control::Action),
    ];
    let help = Help {
        title: "Performance".into(),
        text: "Applique d’un coup les réglages de ce profil, comme si vous les changiez un par un.".into(),
        badges: Vec::new(),
        notes: vec![
            "Ce profil règle :".into(),
            "Mode de mise à l’échelle : performance · Génération d’images : 2x · Détail des textures : 1 niveau en moins".into(),
        ],
    };
    base(0, lines, 3, help, device)
}

/// The interface tab with the strip's place and size, the vertical offset picked (the strip shows
/// meanwhile where it goes).
fn hud(device: Device, range: String) -> MenuView {
    let lines = vec![
        Line::Section("Indicateurs".into()),
        row("Conseiller au démarrage", "", Control::Switch(true)),
        Line::Section("Panneau de performances".into()),
        row("Panneau affiché", "", Control::Switch(true)),
        row("Panneau de performances au démarrage (F9)", "", Control::Switch(true)),
        Line::Section("Position et taille".into()),
        row("Position du panneau", "En haut au centre", Control::Choice { many: true }),
        row("Décalage horizontal", "0 px", Control::Choice { many: true }),
        row("Décalage vertical", "+24 px", Control::Choice { many: true }),
        row("Taille des panneaux", "150%", Control::Choice { many: true }),
        row("Réinitialiser la position", "Réinitialiser", Control::Action),
    ];
    let help = Help {
        title: "Décalage vertical".into(),
        text: "Déplace le panneau vers le haut (-) ou le bas (+), en pixels d’un écran 1080p (mis à l’échelle du vôtre). Gauche/droite : 1 px ; avec Maj ou une gâchette : 10 px. Il reste toujours entier à l’écran.".into(),
        badges: vec![("En direct".into(), Tone::Ok)],
        notes: vec![range],
    };
    let mut v = base(3, lines, 8, help, device);
    v.hints = vec![
        (Key::Step, "Pas ×10".into()),
        (Key::Back, "Fermer".into()),
        (Key::Reset, "Défaut".into()),
        (Key::ResetAll, "Tout réinitialiser".into()),
    ];
    v
}

/// The F9 strip as the previews show it (sample figures), at the panels' size `scale`.
fn strip(h: u32, scale: f32) -> (u32, u32, Vec<[u8; 4]>) {
    super::stats_preview(41.0, 33.0, 97.0, 182.0, (9_900_000_000, 11_800_000_000), Some((2, 82.0)), h, scale, None)
}

/// Every figure, in the menu's order, on no background, in the palette's pink.
const ALL_PINK: (&str, &str, u8, &str) = ("fps,fg,ms,low1,gpu,watts,vram,gpu_temp,cpu,ram,clock,session", "none", 85, "#ff3d8b");

/// The strip as [`ALL_PINK`] has it.
fn strip_all_pink(h: u32) -> (u32, u32, Vec<[u8; 4]>) {
    super::stats_preview(41.0, 33.0, 97.0, 182.0, (9_900_000_000, 11_800_000_000), Some((2, 82.0)), h, 1.0, Some(ALL_PINK))
}

/// The interface tab scrolled to its "Panneau F9" section: no background, the text pink, then the
/// figures shown in their order and the others; the text colour picked.
fn strip_section(device: Device) -> MenuView {
    let on = |label: &str| row(label, "", Control::Switch(true));
    let off = |label: &str| row(label, "", Control::Switch(false));
    let lines = vec![
        Line::Section("Position et taille".into()),
        row("Position du panneau", "En haut à gauche", Control::Choice { many: true }),
        row("Décalage horizontal", "0 px", Control::Choice { many: true }),
        row("Décalage vertical", "0 px", Control::Choice { many: true }),
        row("Taille des panneaux", "100%", Control::Choice { many: true }),
        row("Réinitialiser la position", "Réinitialiser", Control::Action),
        Line::Section("Panneau F9".into()),
        row("Fond", "Aucun", Control::Swatch { colour: None }),
        row("Opacité du fond", "85 %", Control::Choice { many: true }),
        row("Couleur du texte", "Rose", Control::Swatch { colour: Some([0xff, 0x3d, 0x8b]) }),
        on("Images par seconde (fps)"),
        on("Génération d’images (FG)"),
        on("Temps par image (ms)"),
        on("1 % le plus lent (1% low)"),
        on("Charge de la carte graphique (GPU %)"),
        on("Puissance de la carte graphique (W)"),
        on("Mémoire vidéo (VRAM)"),
        on("Température de la carte graphique (°C)"),
        on("Processeur (CPU %)"),
        on("Mémoire vive (RAM)"),
        on("Heure"),
        off("Temps de jeu"),
    ];
    let keyboard = device == Device::Keyboard;
    let help = Help {
        title: "Couleur du texte".into(),
        text: "La couleur des chiffres (leurs noms et unités un peu plus pâles) : une couleur de la palette, ou n’importe laquelle : au clavier, Entrée, puis ses six chiffres hexadécimaux, puis Entrée.".into(),
        badges: vec![("En direct".into(), Tone::Ok)],
        notes: vec!["Code : #ff3d8b".into()],
    };
    let mut v = base(3, lines, 9, help, device);
    v.hints = vec![
        (Key::Confirm, if keyboard { "Taper un code" } else { "Choisir" }.into()),
        (Key::Back, "Fermer".into()),
        (Key::Reset, "Défaut".into()),
    ];
    v
}

/// The Graphismes tab as the validated mock-up shows it (the F10 redesign): segmented values,
/// a switch, a value between arrows, a change for the next launch.
fn mockup() -> MenuView {
    let seg = |options: &[&str], at: usize, span: usize| Control::Segmented { options: options.iter().map(|s| s.to_string()).collect(), at: Some(at), cursor: None, span };
    let lines = vec![
        Line::Section("Profils".into()),
        row("Profil", "Équilibré", seg(&["Performance", "Équilibré", "Qualité", "Beau"], 1, 4)),
        Line::Section("Affichage".into()),
        row("Mode d’affichage", "Sans bordure", seg(&["Fenêtre", "Sans bordure", "Plein écran"], 1, 1)),
        row("Résolution", "1920 × 1080", Control::Choice { many: true }),
        row("Limite d’images par seconde", "60", Control::Choice { many: false }),
        row("Étirer à la fenêtre", "Non", Control::Switch(false)),
        Line::Section("DLSS".into()),
        row("Mode", "Qualité", seg(&["Natif", "Qualité", "Équilibré", "Perf."], 1, 1)),
        Line::Row(Row { label: "Modèle DLSS".into(), value: "K".into(), control: Control::Choice { many: true }, dim: false, dot: Some(Tone::Wait), changed: false }),
        row("Netteté", "0,4", Control::Choice { many: true }),
        Line::Section("Génération d’images".into()),
        row("Génération d’images", "×2", seg(&["Non", "×2", "×3", "×4"], 1, 1)),
        row("NVIDIA Reflex", "Oui", Control::Switch(true)),
    ];
    let help = Help {
        title: "Résolution".into(),
        text: "Taille de l’image du jeu. En plein écran sans bordure, la résolution de ton écran donne l’image la plus nette.".into(),
        badges: vec![("Au prochain lancement".into(), Tone::Wait)],
        notes: vec![],
    };
    let mut v = base(0, lines, 4, help, Device::Keyboard);
    v.hints = vec![
        (Key::Confirm, "Choisir".into()),
        (Key::Back, "Fermer".into()),
        (Key::Reset, "Défaut".into()),
        (Key::Tabs, "Onglets".into()),
    ];
    v.hover = Some(Hit::Row(8));
    v
}

fn out_dir() -> std::path::PathBuf {
    match std::env::var_os("LARP_MENU_PREVIEW_DIR") {
        Some(d) => d.into(),
        None => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("apercus-menu"),
    }
}

#[test]
fn the_menu_paints_at_every_usual_output() {
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440)] {
        let (pw, ph, px) = super::menu::paint(&display(Device::Keyboard), w, h).expect("painted");
        assert_eq!(ph, h);
        assert!(pw < w * 2 / 3, "the game stays visible on the left");
        assert_eq!(px.len(), (pw * ph) as usize);
        // The ground lets a fifth of the game through.
        assert!(px.iter().any(|p| p[3] == 204));
    }
}

#[test]
#[ignore = "writes pictures; run with -- --ignored"]
fn render_menu_preview() {
    larp_core::i18n::set_language(Some("fr"));
    let dir = out_dir();
    std::fs::create_dir_all(&dir).expect("the folder");
    let (w, h) = (1920, 1080);
    let save = |name: &str, rgb: Vec<[u8; 3]>| {
        super::write_png(&dir.join(name), w, h, &rgb).expect("written");
    };
    save("0-maquette-graphismes.png", super::menu_preview(&mockup(), w, h, 1.0).unwrap());
    save("1-menu-affichage-clavier.png", super::menu_preview(&display(Device::Keyboard), w, h, 1.0).unwrap());
    let mut choosing = display(Device::Xbox);
    choosing.choosing = Some(Choosing {
        title: "Résolution de sortie".into(),
        caption: "Choisir une valeur".into(),
        options: ["défaut (titre)", "1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160"]
            .iter()
            .enumerate()
            .map(|(i, v)| ((*v).to_owned(), i == 4))
            .collect(),
        cursor: 3,
    });
    choosing.hints = vec![(Key::Move, "Parcourir".into()), (Key::Confirm, "Valider".into()), (Key::Back, "Annuler".into())];
    save("2-menu-choix-manette-xbox.png", super::menu_preview(&choosing, w, h, 1.0).unwrap());
    save("1b-menu-affichage-xbox.png", super::menu_preview(&display(Device::Xbox), w, h, 1.0).unwrap());
    save("3-menu-options-runner-playstation.png", super::menu_preview(&runner(Device::PlayStation), w, h, 1.0).unwrap());
    save("4-menu-sauvegardes-xbox.png", super::menu_preview(&saves(Device::Xbox), w, h, 1.0).unwrap());
    save("5-menu-profils-clavier.png", super::menu_preview(&profiles(Device::Keyboard), w, h, 1.0).unwrap());
    let mut confirm = display(Device::Keyboard);
    confirm.confirm = Some(Confirm {
        title: "Rétablir les paramètres par défaut ?".into(),
        text: "Les paramètres de cet onglet reprendront leurs valeurs par défaut.".into(),
        yes: "Oui".into(),
        no: "Non".into(),
    });
    save("6-menu-reinitialiser.png", super::menu_preview(&confirm, w, h, 1.0).unwrap());
    save("7-menu-glissement-a-mi-course.png", super::menu_preview(&display(Device::Keyboard), w, h, 0.5).unwrap());
    // The F9 strip in its corner (top left, the default) and two notices, over the game.
    let mut out = super::backdrop(w, h);
    let (sw, sh, picture) = strip(h, 1.0);
    let (x, y) = super::strip_place(0, (0, 0), (sw, sh), (w, h));
    assert_eq!((x, y), ((14 * h).div_ceil(941), (14 * h).div_ceil(941)), "the default corner as before");
    super::lay_over(&mut out, w, &picture, sw, sh, x, y);
    let inset = (16 * h).div_ceil(1080);
    let (nw, nh, notice) = super::notice_preview("Effet des réglages : 38 → 41 fps", Tone::Ok, w, h).unwrap();
    super::lay_over(&mut out, w, &notice, nw, nh, (w - nw) / 2, inset + h / 12);
    let (nw2, nh2, notice2) = super::notice_preview("Impossible maintenant : mission en cours", Tone::Wait, w, h).unwrap();
    super::lay_over(&mut out, w, &notice2, nw2, nh2, (w - nw2) / 2, inset + h / 12 + nh + 24);
    save("8-f9-et-notices.png", out);
    // The strip at the top's middle, its own size.
    let mut out = super::backdrop(w, h);
    let (x, y) = super::strip_place(1, (0, 0), (sw, sh), (w, h));
    super::lay_over(&mut out, w, &picture, sw, sh, x, y);
    save("9-f9-haut-centre.png", out);
    // Placed freely at 150 %: from the left edge's middle, 60 pixels right and 220 up (at 1080p).
    // Its letters are drawn at that size (Inter rasterised larger), not stretched.
    let mut out = super::backdrop(w, h);
    let (bw, bh, big) = strip(h, 1.5);
    assert!(bh as f32 >= sh as f32 * 1.45 && bw as f32 >= sw as f32 * 1.4, "{sw}x{sh} -> {bw}x{bh}");
    let (x, y) = super::strip_place(3, (60, -220), (bw, bh), (w, h));
    assert_eq!((x, y), (super::super::panels::margin(h) + 60, (h - bh) / 2 - 220));
    super::lay_over(&mut out, w, &big, bw, bh, x, y);
    save("10-f9-position-libre-150.png", out);
    // The menu with the vertical offset picked: the strip (150 %, top middle, 24 down) shows
    // meanwhile where it goes, over the menu where they meet, as the overlay draws them.
    let [_, (least, most)] = super::super::panels::limits((1, 0), (bw, bh), (w, h), super::super::panels::margin(h));
    let range = format!("Sur cet écran : de {least} px à +{most} px.");
    let mut out = super::menu_preview(&hud(Device::Keyboard, range.clone()), w, h, 1.0).unwrap();
    let (x, y) = super::strip_place(1, (0, 24), (bw, bh), (w, h));
    super::lay_over(&mut out, w, &big, bw, bh, x, y);
    save("11-menu-position-apercu-clavier.png", out);
    let mut out = super::menu_preview(&hud(Device::Xbox, range), w, h, 1.0).unwrap();
    super::lay_over(&mut out, w, &big, bw, bh, x, y);
    save("12-menu-position-apercu-xbox.png", out);
    // The "Panneau F9" section, the text colour picked: the strip (every figure, no background,
    // pink) shows meanwhile at its place, over the game.
    let (pw, ph, pink) = strip_all_pink(h);
    let (px, py) = super::strip_place(0, (0, 0), (pw, ph), (w, h));
    for (device, name) in [(Device::Keyboard, "13-menu-panneau-f9-clavier.png"), (Device::Xbox, "14-menu-panneau-f9-xbox.png")] {
        let mut out = super::menu_preview(&strip_section(device), w, h, 1.0).unwrap();
        super::lay_over(&mut out, w, &pink, pw, ph, px, py);
        save(name, out);
    }
    // The strip alone: every figure on no background in pink, and as it is by default.
    let mut out = super::backdrop(w, h);
    super::lay_over(&mut out, w, &pink, pw, ph, px, py);
    save("15-f9-tous-elements-rose-sans-fond.png", out);
    let mut out = super::backdrop(w, h);
    super::lay_over(&mut out, w, &picture, sw, sh, (14 * h).div_ceil(941), (14 * h).div_ceil(941));
    save("16-f9-par-defaut.png", out);
    // The pipelines' progress at the start, and a notice under it.
    let mut out = super::backdrop(w, h);
    let (gw, gh, card) = super::progress::paint("Compilation des pipelines", 46_016, 84_251, w, h).unwrap();
    super::lay_over(&mut out, w, &card, gw, gh, (w - gw) / 2, inset);
    save("17-progression-des-pipelines.png", out);
    // The discreet indicator, bottom right (what the pipelines' progress is by default in play).
    let mut out = super::backdrop(w, h);
    let (iw, ih, pill) = super::progress::paint_discreet("Compilation des pipelines", 54, w, h).unwrap();
    super::lay_over(&mut out, w, &pill, iw, ih, w - iw - super::super::panels::margin(h), h - ih - super::super::panels::margin(h));
    save("18-progression-discrete.png", out);
    // The mouse over a row and over a tab.
    let mut hovered = display(Device::Keyboard);
    hovered.hover = Some(Hit::Row(3));
    save("19-menu-survol-ligne.png", super::menu_preview(&hovered, w, h, 1.0).unwrap());
    hovered.hover = Some(Hit::Tab(4));
    save("20-menu-survol-onglet.png", super::menu_preview(&hovered, w, h, 1.0).unwrap());
}

/// Every tab is in the column at 1080p, the panel wider than the old 560 pixels but leaving the
/// game most of the output.
#[test]
fn the_tabs_column_holds_every_tab_at_1080p() {
    let v = display(Device::Keyboard);
    assert_eq!(v.tabs.len(), 7);
    let (pw, _, _) = super::menu::paint(&v, 1920, 1080).expect("painted");
    assert_eq!(pw, 800);
    // 7 tabs of 62 pixels (a 4 pixel gap) fit between the head and the foot (75 + 59 high).
    assert!(6 + 7 * 66 <= 1080 - 75 - 59 - 8);
}

/// The strip at 4K and at 720p lands where the anchor and the offset say, scaled to the output's
/// rows, and stays on the output however far the offset goes.
#[test]
fn the_strip_lands_at_its_anchor_and_offset_at_every_output() {
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440)] {
        let (sw, sh, _) = strip(h, 1.5);
        let k = h as f32 / 1080.0;
        let m = super::super::panels::margin(h);
        let (x, y) = super::strip_place(8, (-100, -50), (sw, sh), (w, h));
        assert_eq!(x, w - sw - m - (100.0 * k).round() as u32, "{w}x{h}");
        assert_eq!(y, h - sh - m - (50.0 * k).round() as u32, "{w}x{h}");
        for anchor in 0..9 {
            for offset in [(4000, 4000), (-4000, -4000), (4000, -4000)] {
                let (x, y) = super::strip_place(anchor, offset, (sw, sh), (w, h));
                assert!(x + sw <= w && y + sh <= h, "{w}x{h} {anchor} {offset:?}");
            }
        }
    }
}