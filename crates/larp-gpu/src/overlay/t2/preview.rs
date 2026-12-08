//! Pictures of the look without the game, to judge it before a run:
//! `cargo test -p larp-gpu render_menu_preview -- --ignored` writes PNG files of the menu (French,
//! sample rows, keyboard, Xbox and PlayStation buttons), the F9 strip and a notice, as a
//! 1920 x 1080 output shows them, into `LARP_MENU_PREVIEW_DIR` (by default `apercus-menu` beside
//! the source folder).

use super::menu::{Choosing, Confirm, Control, Device, Help, Key, KeyNames, Line, MenuView, Row, Tone};

fn row(label: &str, value: &str, control: Control) -> Line {
    Line::Row(Row { label: label.into(), value: value.into(), control, dim: false, dot: None })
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
    ["Profils", "Affichage", "Commandes", "HUD et stats", "Mémoire", "Mise à l’échelle", "Images", "Sauvegardes", "Options du runner", "Qualité"]
        .map(String::from)
        .to_vec()
}

fn base(tab: usize, lines: Vec<Line>, picked: usize, help: Help, device: Device) -> MenuView {
    MenuView {
        name: "T2's Daddy".into(),
        version: "tk2 · LARP 1.2.3".into(),
        fps: Some(41.0),
        paused: Some("En pause".into()),
        tabs: tabs(),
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
    }
}

fn display(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Sortie".into()),
        row("Console", "Xbox Series X", Control::Choice { many: true }),
        row("Mode d’affichage", "Fenêtré sans bordure", Control::Choice { many: true }),
        Line::Row(Row {
            label: "Résolution de sortie".into(),
            value: "2560x1440".into(),
            control: Control::Choice { many: true },
            dim: false,
            dot: Some(Tone::Wait),
        }),
        row("Limite d’images", "60", Control::Choice { many: true }),
        row("Synchronisation verticale", "", Control::Switch(true)),
        Line::Section("Image".into()),
        row("Gamma", "défaut (Larp)", Control::Choice { many: true }),
        row("Exposition", "0", Control::Choice { many: true }),
        Line::Section("Langue".into()),
        row("Langue", "Français", Control::Choice { many: true }),
        Line::Section("Menu".into()),
        row("Style du menu", "T2's Daddy", Control::Choice { many: true }),
        row("Transparence", "20 %", Control::Choice { many: true }),
        row("Taille du texte", "Petite", Control::Choice { many: true }),
        row("Exporter les réglages", "Exporter", Control::Action),
        row("Importer des réglages", "Importer", Control::Action),
        row("Redémarrer le jeu", "Redémarrer", Control::Action),
    ];
    let help = Help {
        title: "Mode d’affichage".into(),
        text: "Fenêtré ou fenêtre sans bordure qui couvre l’écran. Alt+Entrée bascule aussi entre les deux pendant le jeu."
            .into(),
        badges: vec![("En direct".into(), Tone::Ok)],
        notes: vec!["Cette session : fenêtre sans bordure.".into()],
    };
    base(1, lines, 3, help, device)
}

fn runner(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Image".into()),
        row("Modèle DLSS", "Par défaut (M)", Control::Choice { many: true }),
        row("Netteté de l’image agrandie", "Par défaut (aucune)", Control::Choice { many: true }),
        row("Anti-pulsation de l’image", "Par défaut (non)", Control::Choice { many: true }),
        row("Vecteurs de mouvement (génération d’images DLSS)", "Par défaut (pixels)", Control::Choice { many: true }),
        Line::Section("Performance".into()),
        Line::Row(Row {
            label: "Barrières de la carte graphique".into(),
            value: "Doublons seulement".into(),
            control: Control::Choice { many: true },
            dim: false,
            dot: Some(Tone::Wait),
        }),
        row("Priorité des fils de préparation", "Par défaut (non)", Control::Choice { many: true }),
        row("Attente Reflex avant chaque image", "Par défaut (oui)", Control::Choice { many: true }),
        row("Shaders : barrières à 32 fils", "Par défaut (celui du runner)", Control::Choice { many: true }),
        Line::Section("Stabilité".into()),
        row("Recyclage de la mémoire des commandes", "Oui (256)", Control::Choice { many: true }),
    ];
    let help = Help {
        title: "Barrières de la carte graphique".into(),
        text: "Retire des attentes inutiles entre étapes de la carte, pour gagner des images par seconde. Non validé : si l’image se corrompt ou que le jeu plante, remets sur Non.".into(),
        badges: vec![("Au prochain lancement".into(), Tone::Wait), ("Expérimental".into(), Tone::Plain)],
        notes: vec!["Cette session : Par défaut (non). Écrit dans launcher.ini (LARP_BARRIERS).".into()],
    };
    let mut v = base(8, lines, 6, help, device);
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
    base(7, lines, 1, help, device)
}

fn profiles(device: Device) -> MenuView {
    let lines = vec![
        Line::Section("Profils en un clic".into()),
        row("Qualité", "Appliquer", Control::Action),
        Line::Row(Row { label: "Équilibré".into(), value: "Actif".into(), control: Control::Info, dim: false, dot: Some(Tone::Ok) }),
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
    let (sw, sh, strip) = super::stats_preview(41.0, 33.0, 97.0, 182.0, (9_900_000_000, 11_800_000_000), Some((2, 82.0)), h);
    super::lay_over(&mut out, w, &strip, sw, sh, (14 * h).div_ceil(941), (14 * h).div_ceil(941));
    let inset = (16 * h).div_ceil(1080);
    let (nw, nh, notice) = super::notice_preview("Effet des réglages : 38 → 41 fps", Tone::Ok, w, h).unwrap();
    super::lay_over(&mut out, w, &notice, nw, nh, (w - nw) / 2, inset + h / 12);
    let (nw2, nh2, notice2) = super::notice_preview("Impossible maintenant : mission en cours", Tone::Wait, w, h).unwrap();
    super::lay_over(&mut out, w, &notice2, nw2, nh2, (w - nw2) / 2, inset + h / 12 + nh + 24);
    save("8-f9-et-notices.png", out);
}
