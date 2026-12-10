//! The runner's own switches (`LARP_*`, read at the start only) in the menu, as the launcher shows
//! them: one table ([`OPTIONS`], the copy of the launcher's `fiches\t2.json`: same keys, values and
//! texts, French and English), each read from the environment this run had and from the launcher's
//! `launcher.ini` (`LARP_LAUNCHER_INI`), and written back there for the next launch, as the
//! launcher's contract (`outils-dev\contrat-menu.md`) says: the key's line replaced, or added at
//! the end; the default removes it; every other line kept; written beside then put in place; no
//! byte order mark added.
//!
//! Without `LARP_LAUNCHER_INI` the menu has none of these rows (the contract's "as before").

use std::path::{Path, PathBuf};

/// Where an option comes from in the launcher's sheet (`super::look`'s layout says where the menu
/// shows it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Category {
    Image,
    Performance,
    Stability,
    Saves,
    Advanced,
}

/// One switch: its variable, where it shows, its name and what it does (French, English), and
/// its values as written (`""`, the first, is the default: no line) with their names.
pub(super) struct RunnerOption {
    pub key: &'static str,
    pub category: Category,
    pub experimental: bool,
    pub name: (&'static str, &'static str),
    pub about: (&'static str, &'static str),
    pub values: &'static [(&'static str, &'static str, &'static str)],
}

const NO_YES: &[(&str, &str, &str)] = &[("", "Par défaut (non)", "Default (no)"), ("1", "Oui", "Yes")];
/// Every switch, in the launcher's order (`fiches\t2.json`).
pub(super) const OPTIONS: &[RunnerOption] = &[
    RunnerOption {
        key: "LARP_DLSS_PRESET",
        category: Category::Image,
        experimental: false,
        name: ("Modèle DLSS", "DLSS model"),
        about: (
            "Modèle d'IA qui agrandit l'image (DLSS, NVIDIA). M par défaut (DLSS 4.5, meilleure reconstruction du feuillage) ; K est un peu plus rapide au banc ; J est plus léger ; L vise Ultra performance. Sans effet sans DLSS.",
            "AI model that upscales the image (DLSS, NVIDIA). M by default (DLSS 4.5, foliage is rebuilt better); K is a little faster on the bench; J is lighter; L aims at Ultra Performance. No effect without DLSS.",
        ),
        values: &[("", "Par défaut (M)", "Default (M)"), ("J", "J", "J"), ("K", "K", "K"), ("L", "L", "L"), ("M", "M", "M")],
    },
    RunnerOption {
        key: "LARP_SHARPENING",
        category: Category::Image,
        experimental: false,
        name: ("Netteté de l'image agrandie", "Sharpening of the upscaled image"),
        about: (
            "Accentue l'image après l'agrandissement (FSR ou DLSS). Trop fort, il crée des halos sur les contours. Sans effet avec l'upscaler du jeu.",
            "Sharpens the picture after upscaling (FSR or DLSS). Too strong and edges get halos. No effect with the game's own upscaler.",
        ),
        values: &[
            ("", "Par défaut (aucune)", "Default (none)"),
            ("0.25", "Légère (0,25)", "Light (0.25)"),
            ("0.5", "Moyenne (0,5)", "Medium (0.5)"),
            ("0.75", "Forte (0,75)", "Strong (0.75)"),
            ("1", "Maximale (1)", "Maximum (1)"),
        ],
    },
    RunnerOption {
        key: "LARP_NO_TEARING",
        category: Category::Image,
        experimental: false,
        name: ("Anti-pulsation de l'image", "Anti-pulse picture"),
        about: (
            "Corrige une pulsation de luminosité vue sur certains écrans. Coût : plus de FreeSync ou G-SYNC, et jusqu'à une image de délai en plus.",
            "Fixes a brightness pulse seen on some screens. Cost: no more FreeSync or G-SYNC, and up to one more frame of delay.",
        ),
        values: NO_YES,
    },
    RunnerOption {
        key: "LARP_DLSS_NR",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR (rendu neuronal)", "DLSS-NR (neural rendering)"),
        about: (
            "IA de NVIDIA qui retouche l'éclairage, la peau et les matières après le DLSS. Préréglage léger : réseau B, look C, intensité 0,35. Demande le DLSS ou le DLAA et nvngx_dlssnr.dll ; coûte des images par seconde.",
            "NVIDIA AI that reworks lighting, skin and materials after DLSS. Light preset: network B, look C, intensity 0.35. Needs DLSS or DLAA and nvngx_dlssnr.dll; costs frames per second.",
        ),
        values: &[("", "Par défaut (non)", "Default (off)"), ("1", "Oui", "On")],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_INTENSITY",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : intensité", "DLSS-NR: intensity"),
        about: (
            "Part de l'image retouchée par l'IA dans l'image finale. Sans effet si DLSS-NR est désactivé.",
            "How much of the AI's picture shows in the final image. No effect if DLSS-NR is off.",
        ),
        values: &[
            ("", "Par défaut (0,35)", "Default (0.35)"),
            ("0.2", "0,2", "0.2"),
            ("0.5", "0,5", "0.5"),
            ("0.75", "0,75", "0.75"),
            ("1", "1", "1"),
        ],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_STRUCTURE",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : détail des surfaces", "DLSS-NR: surface detail"),
        about: (
            "Détail que l'IA ajoute aux surfaces. Sans effet si DLSS-NR est désactivé.",
            "Surface detail the AI adds. No effect if DLSS-NR is off.",
        ),
        values: &[
            ("", "Par défaut (0,5)", "Default (0.5)"),
            ("0", "0", "0"),
            ("0.3", "0,3", "0.3"),
            ("0.7", "0,7", "0.7"),
            ("1", "1", "1"),
        ],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_TONE",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : éclairage", "DLSS-NR: lighting"),
        about: (
            "À quel point l'IA change l'éclairage. Sans effet si DLSS-NR est désactivé.",
            "How much the AI changes the lighting. No effect if DLSS-NR is off.",
        ),
        values: &[
            ("", "Par défaut (0,3)", "Default (0.3)"),
            ("0", "0", "0"),
            ("0.1", "0,1", "0.1"),
            ("0.5", "0,5", "0.5"),
            ("0.7", "0,7", "0.7"),
        ],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_SKIN",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : personnages", "DLSS-NR: characters"),
        about: (
            "Détail ajouté sur les personnages (peau). Sans effet si DLSS-NR ou le masque automatique est désactivé.",
            "Detail added on characters (skin). No effect if DLSS-NR or the auto mask is off.",
        ),
        values: &[
            ("", "Par défaut (0,5)", "Default (0.5)"),
            ("0", "0", "0"),
            ("0.3", "0,3", "0.3"),
            ("0.7", "0,7", "0.7"),
            ("1", "1", "1"),
        ],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_MODEL",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : look", "DLSS-NR: look"),
        about: (
            "Un des trois looks de NVIDIA (A, B ou C). Sans effet si DLSS-NR est désactivé.",
            "One of NVIDIA's three looks (A, B or C). No effect if DLSS-NR is off.",
        ),
        values: &[("", "Par défaut (C)", "Default (C)"), ("a", "A", "A"), ("b", "B", "B")],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_NETWORK",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : réseau", "DLSS-NR: network"),
        about: (
            "B est le réseau léger (moins coûteux pour la carte), A le réseau complet. Sans effet si DLSS-NR est désactivé.",
            "B is the light network (cheaper for the card), A the full one. No effect if DLSS-NR is off.",
        ),
        values: &[("", "Par défaut (B, léger)", "Default (B, light)"), ("a", "A (complet)", "A (full)")],
    },
    RunnerOption {
        key: "LARP_DLSS_NR_AUTOMASK",
        category: Category::Image,
        experimental: true,
        name: ("DLSS-NR : masque automatique", "DLSS-NR: auto mask"),
        about: (
            "L'IA repère elle-même les personnages. Sans effet si DLSS-NR est désactivé.",
            "The AI finds characters by itself. No effect if DLSS-NR is off.",
        ),
        values: &[("", "Par défaut (oui)", "Default (on)"), ("0", "Non", "Off")],
    },
    RunnerOption {
        key: "LARP_RECORD_PRIORITY",
        category: Category::Performance,
        experimental: false,
        name: ("Priorité des fils de préparation", "Priority of the preparation threads"),
        about: (
            "Monte la priorité des fils qui préparent les commandes graphiques. Utile seulement quand le processeur limite les images par seconde ; peut gêner le reste du PC.",
            "Raises the priority of the threads that prepare graphics commands. Only useful when the processor limits the frame rate; can slow the rest of the PC.",
        ),
        values: &[("", "Par défaut (haute)", "Default (high)"), ("above", "Au-dessus de la normale", "Above normal"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_REFLEX_SLEEP",
        category: Category::Performance,
        experimental: false,
        name: ("Attente Reflex avant chaque image", "Reflex wait before each frame"),
        about: (
            "Oui par défaut : réduit le délai manette-écran. Non peut donner un peu plus de débit, mais jusqu'à une image de délai en plus. Non testé sous Windows.",
            "Yes by default: cuts controller-to-screen delay. No can give a little more throughput, but up to one more frame of delay. Untested on Windows.",
        ),
        values: &[("", "Par défaut (oui)", "Default (yes)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_ALLOCATOR_LIFE",
        category: Category::Stability,
        experimental: false,
        name: ("Recyclage de la mémoire des commandes", "Recycling of command memory"),
        about: (
            "Stoppe la mémoire graphique qui gonfle au fil d'une longue partie (+0,8 Go par 15 min sans, stable avec). Effet mesuré sur AMD sous Linux seulement.",
            "Stops graphics memory from creeping up over a long session (+0.8 GB per 15 min without, flat with). Measured on AMD under Linux only.",
        ),
        values: &[("", "Par défaut (oui, 256)", "Default (yes, 256)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_SAVE_ASSIST",
        category: Category::Saves,
        experimental: false,
        name: ("Assistant de sauvegarde", "Save assistant"),
        about: (
            "Un combo manette (LB + RB + croix bas, 1 s) ou une touche demande une sauvegarde au jeu, qui t'en propose une si tu n'en as pas fait depuis un moment.",
            "A controller chord (LB + RB + D-pad down, 1 s) or a key asks the game to save, and it offers one if you haven't saved in a while.",
        ),
        values: &[("", "Par défaut (non)", "Default (no)"), ("1", "Activé", "On"), ("observe", "Observer seulement", "Observe only")],
    },
    RunnerOption {
        key: "LARP_SAVE_PROMPT_MIN",
        category: Category::Saves,
        experimental: false,
        name: ("Proposition de sauvegarde", "Save proposal"),
        about: (
            "Minutes sans sauvegarde avant que le jeu en propose une. Sans effet si l'assistant est désactivé.",
            "Minutes without a save before the game offers one. No effect if the assistant is off.",
        ),
        values: &[
            ("", "Par défaut (15 min)", "Default (15 min)"),
            ("0", "Jamais", "Never"),
            ("5", "5 min", "5 min"),
            ("10", "10 min", "10 min"),
            ("20", "20 min", "20 min"),
            ("30", "30 min", "30 min"),
            ("60", "60 min", "60 min"),
        ],
    },
    RunnerOption {
        key: "LARP_SAVE_KEY",
        category: Category::Saves,
        experimental: false,
        name: ("Touche de sauvegarde", "Save key"),
        about: (
            "Équivalent clavier du combo manette. F5 à F10 sont déjà pris par le jeu : le runner retombe alors sur F11.",
            "Keyboard equivalent of the controller chord. F5 to F10 are already used by the game: the runner then falls back to F11.",
        ),
        values: &[("", "Par défaut (F11)", "Default (F11)"), ("F12", "F12", "F12"), ("none", "Aucune", "None")],
    },
    RunnerOption {
        key: "LARP_CARD_TIMES",
        category: Category::Advanced,
        experimental: false,
        name: ("Temps de chaque passe graphique", "Time of each graphics pass"),
        about: (
            "Écrit dans le journal le temps de la carte pour chaque passe graphique. Pour diagnostiquer un ralentissement ; peut coûter un peu de performance.",
            "Writes the card's time for each graphics pass to the log. For diagnosing a slowdown; may cost a little performance.",
        ),
        values: NO_YES,
    },
    RunnerOption {
        key: "LARP_RADIO_MUSIC",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : ta musique", "Radio: your music"),
        about: (
            "Remplace la radio du jeu par ta musique (Spotify, ou les fichiers de ton dossier de musique). En voiture, F3 (ou deux appuis courts sur la croix bas) active / coupe le mode ; F1 / F2 (ou R3 deux fois / une fois) : titre précédent / suivant. La musique suit le volume de la radio du jeu (elle baisse avec lui pendant les dialogues) et se met en pause en descendant de voiture, en pause, dans les menus et la carte, en cinématique, et quand la radio est éteinte dans le jeu.",
            "Replaces the game's radio with your music (Spotify, or the files of your music folder). In a vehicle, F3 (or two short presses of d-pad down) turns the mode on and off; F1 / F2 (or R3 twice / once): previous / next track. The music follows the volume of the game's radio (it falls with it during dialogues) and pauses when you get out, in pause, menus and the map, in cut scenes, and when the radio is turned off in the game.",
        ),
        values: NO_YES,
    },
    RunnerOption {
        key: "LARP_RADIO_SOURCE",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : source de la musique", "Radio: music source"),
        about: (
            "D'où vient la musique. Auto : Spotify s'il tourne, sinon le dossier de musique. Spotify : l'appli de bureau, installée et connectée. Dossier : tes fichiers MP3, FLAC, OGG, WAV, M4A du dossier `musique` dans le dossier du runner (le parent de `bin\\`) (ou LARP_MUSIC_DIR). Rien n'est téléchargé.",
            "Where the music comes from. Auto: Spotify if it runs, else the music folder. Spotify: the desktop app, installed and signed in. Folder: your MP3, FLAC, OGG, WAV, M4A files in the `musique` folder beside the runner (or LARP_MUSIC_DIR). Nothing is downloaded.",
        ),
        values: &[("", "Auto", "Auto"), ("spotify", "Spotify", "Spotify"), ("dossier", "Dossier de musique", "Music folder")],
    },
    RunnerOption {
        key: "LARP_MUSIC_DIR",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : dossier de musique", "Radio: music folder"),
        about: (
            "Le dossier des fichiers audio (sous-dossiers compris). Vide : `musique` dans le dossier du runner (le parent de `bin\\`). Se règle dans le launcher ; ici, la valeur n'est qu'affichée.",
            "The folder of the audio files (sub-folders too). Empty: `musique` in the runner's folder (the parent of `bin\\`). Set in the launcher; here the value is only shown.",
        ),
        values: &[("", "musique (dossier du runner)", "musique (runner's folder)")],
    },
    RunnerOption {
        key: "LARP_SPOTIFY_SOURCE",
        category: Category::Advanced,
        experimental: true,
        name: ("Spotify : titres ou playlist", "Spotify: songs or playlist"),
        about: (
            "Ce que joue Spotify. Vide : tes titres likés. Une playlist se règle dans le launcher (lien ou spotify:playlist:ID) ; ici, la valeur n'est qu'affichée.",
            "What Spotify plays. Empty: your liked songs. A playlist is set in the launcher (link or spotify:playlist:ID); here the value is only shown.",
        ),
        values: &[("", "Titres likés", "Liked songs")],
    },
    RunnerOption {
        key: "LARP_RADIO_SHUFFLE",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : lecture aléatoire", "Radio: shuffle"),
        about: (
            "Lecture aléatoire (Spotify : demandée à l'appli ; dossier : chaque fichier joué une fois par tour). Sans effet sans le mode radio.",
            "Shuffle (Spotify: asked of the app; folder: every file once per round). No effect without the radio mode.",
        ),
        values: NO_YES,
    },
    RunnerOption {
        key: "LARP_RADIO_VOLUME",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : volume de la musique", "Radio: music volume"),
        about: (
            "Volume de base de la musique, de 0 à 100 (Spotify : dans le mélangeur de Windows, jamais le volume général, remis comme avant en quittant le jeu). S'ajoute au suivi du volume de la radio du jeu. Sans effet sans le mode radio.",
            "Base volume of the music, from 0 to 100 (Spotify: in Windows' mixer, never the general volume, put back as it was when the game ends). Applied on top of the follow of the game's radio. No effect without the radio mode.",
        ),
        values: &[("", "Par défaut (70)", "Default (70)"), ("100", "100", "100"), ("90", "90", "90"), ("80", "80", "80"), ("60", "60", "60"), ("50", "50", "50"), ("40", "40", "40"), ("30", "30", "30"), ("20", "20", "20")],
    },
    RunnerOption {
        key: "LARP_RADIO_START",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : mode actif au démarrage", "Radio: mode on at start"),
        about: (
            "Le mode « ta musique » est actif dès le début de la partie (F3 le coupe). Non : la radio du jeu au début, F3 active le mode.",
            "The \"your music\" mode is on from the start of the game (F3 turns it off). No: the game's radio at first, F3 turns the mode on.",
        ),
        values: &[("", "Par défaut (oui)", "Default (yes)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_RADIO_GROUP",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : groupe audio du jeu", "Radio: the game's audio group"),
        about: (
            "Le groupe du mélangeur du jeu où passe la radio (1 d'après les journaux de la sonde). À changer seulement si la radio du jeu reste audible. Se règle dans le launcher ; ici, la valeur n'est qu'affichée.",
            "The game's mixer group the radio sounds in (1 according to the probe's logs). Change it only if the game's radio stays audible. Set in the launcher; here the value is only shown.",
        ),
        values: &[("", "1", "1")],
    },
    RunnerOption {
        key: "LARP_RADIO_FOLLOW",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : suivre le volume de la radio du jeu", "Radio: follow the game's radio volume"),
        about: (
            "La musique suit le niveau de la radio du jeu : elle baisse quand le jeu baisse sa radio (dialogue, téléphone, cinématique, sortie de voiture) et remonte avec elle, et le réglage de volume radio du jeu est suivi aussi. Un silence court est une baisse, pas une pause. Non : la musique reste à son volume de base. Sans effet sans le mode radio.",
            "The music follows the level of the game's radio: it falls when the game lowers its radio (dialogue, phone, cut scene, getting out) and rises with it, and the game's own radio volume setting is followed too. A short silence is a fall, not a pause. No: the music stays at its base volume. No effect without the radio mode.",
        ),
        values: &[("", "Par défaut (oui)", "Default (yes)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_RADIO_PAD_MODE",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : geste manette pour le mode", "Radio: pad gesture for the mode"),
        about: (
            "Geste manette qui active / coupe le mode « ta musique » en voiture. Les gestes viennent de guides tiers et sont à confirmer en jeu : en voiture, aucun bouton n'est libre, LB / RB (roue des armes, tir) sont exclus. Un appui bref dure moins de 0,25 s. Se règle aussi dans le launcher (bouton-geste, par exemple dleft-long).",
            "Pad gesture that turns the \"your music\" mode on and off in a vehicle. The gestures come from third-party guides and are to be confirmed in play: no button is free in a vehicle, LB / RB (weapon wheel, shot) are excluded. A short press is under 0.25 s. Also set in the launcher (button-gesture, for example dleft-long).",
        ),
        values: &[("", "Croix bas, double appui", "D-pad down, double press"), ("r3-double", "R3, double appui", "R3, double press"), ("none", "Aucun", "None")],
    },
    RunnerOption {
        key: "LARP_RADIO_PAD_NEXT",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : geste manette titre suivant", "Radio: pad gesture for next track"),
        about: (
            "Geste manette pour le titre suivant (mode actif, en voiture). Par défaut R3, un appui bref (décidé 0,3 s après, pour laisser place au double appui). À confirmer en jeu.",
            "Pad gesture for the next track (mode on, in a vehicle). By default R3, one short press (told 0.3 s later, to leave room for a double press). To be confirmed in play.",
        ),
        values: &[("", "R3, un appui bref", "R3, one short press"), ("none", "Aucun", "None")],
    },
    RunnerOption {
        key: "LARP_RADIO_PAD_PREV",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : geste manette titre précédent", "Radio: pad gesture for previous track"),
        about: (
            "Geste manette pour le titre précédent (mode actif, en voiture). Par défaut R3, deux appuis brefs. À confirmer en jeu.",
            "Pad gesture for the previous track (mode on, in a vehicle). By default R3, two short presses. To be confirmed in play.",
        ),
        values: &[("", "R3, double appui", "R3, double press"), ("none", "Aucun", "None")],
    },
    RunnerOption {
        key: "LARP_RADIO_TITLE",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : afficher le titre", "Radio: show the track title"),
        about: (
            "Quand le morceau change, un petit message « Artiste — Titre » s'affiche 3 secondes (Spotify : lu par les contrôles média de Windows ; dossier : les métadonnées du fichier, sinon son nom). Sans effet sans le mode radio.",
            "When the track changes, a small \"Artist — Title\" message shows for 3 seconds (Spotify: read from Windows' media controls; folder: the file's tags, else its name). No effect without the radio mode.",
        ),
        values: &[("", "Par défaut (oui)", "Default (yes)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_RADIO_MUSIC_INGAME",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : musique dans le son du jeu", "Radio: music inside the game's sound"),
        about: (
            "Source dossier seulement : ta musique est mélangée dans le canal de la radio du jeu, à la place de la radio coupée, et passe par la suite de la chaîne audio du jeu comme elle. Non : elle joue sur une sortie audio à part, à côté du jeu (comme avant). Spotify n'est pas concerné : son son reste dans l'appli, jamais capté. Sans effet sans le mode radio, ni quand « ta musique comme station du jeu » est actif (il l'emporte) ; pris en compte au lancement du jeu.",
            "Folder source only: your music is mixed into the game's radio channel, in place of the radio that is cut, and goes through the rest of the game's audio chain as the radio does. No: it plays on an audio output of its own, beside the game (as before). Spotify is not affected: its sound stays in its app, never captured. No effect without the radio mode, nor while \"your music as the game's station\" is on (it wins); read when the game starts.",
        ),
        values: &[("", "Par défaut (non)", "Default (no)"), ("1", "Oui", "Yes")],
    },
    RunnerOption {
        key: "LARP_RADIO_CABIN",
        category: Category::Advanced,
        experimental: false,
        name: ("Radio : son de voiture", "Radio: car sound"),
        about: (
            "Source dossier seulement : ta musique sonne comme sortie des haut-parleurs de la voiture (graves de l'habitacle, aigus un peu adoucis, quelques échos très courts), sans effet « radio » forcé. Quand tu descends, tu l'entends de dehors quelques secondes : portière ouverte, puis fermée (étouffée), puis de plus en plus loin, avant qu'elle s'arrête. Une pause, la carte ou une cinématique l'arrêtent tout de suite. Non : le son brut d'avant. Pris en compte au lancement du jeu.",
            "Folder source only: your music sounds as it comes out of the car's speakers (the cabin's bass, slightly softer treble, a few very short reflections), with no forced \"radio\" effect. When you get out you hear it from outside for a few seconds: door open, then closed (muffled), then further away, before it stops. A pause, the map or a cut scene stop it at once. No: the plain sound as before. Read when the game starts.",
        ),
        values: &[("", "Par défaut (oui)", "Default (yes)"), ("0", "Non", "No")],
    },
    RunnerOption {
        key: "LARP_RADIO_MUSIC_XMA",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : ta musique comme station du jeu", "Radio: your music as the game's station"),
        about: (
            "Source dossier seulement : le runner décode lui-même les flux de la radio du jeu ; en voiture, mode actif, ta musique prend la place du son décodé de la station, et le jeu la traite comme sa propre radio (habitacle, étouffement portière ouverte ou dehors, spatialisation). La station est devinée (flux stéréo long qui démarre avec un changement de station) ; si besoin, LARP_RADIO_XMA_CONTEXTS=<numéros> la désigne dans le launcher. Il l'emporte sur « musique dans le son du jeu ». Non : l'autre réglage s'applique. Sans effet sans le mode radio ; pris en compte au lancement du jeu.",
            "Folder source only: the runner decodes the game's radio streams itself; in a vehicle with the mode on, your music takes the place of the station's decoded sound, and the game treats it as its own radio (cabin, muffling with a door open or outside, spatialisation). The station is a guess (a long stereo stream that starts with a station change); if needed, LARP_RADIO_XMA_CONTEXTS=<numbers> names it in the launcher. It wins over \"music inside the game's sound\". No: that other setting applies. No effect without the radio mode; read when the game starts.",
        ),
        values: &[("", "Par défaut (non)", "Default (no)"), ("1", "Oui", "Yes")],
    },
    RunnerOption {
        key: "LARP_RADIO_MODE_KEY",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : touche du mode", "Radio: mode key"),
        about: (
            "Touche qui active / coupe le mode « ta musique » en voiture. Le jeu ne la reçoit pas. F5 à F12 sont au runner. Une autre touche s'écrit dans le launcher.",
            "Key that turns the \"your music\" mode on and off in a vehicle. The game does not get it. F5 to F12 are the runner's. Another key is set in the launcher.",
        ),
        values: &[("", "Par défaut (F3)", "Default (F3)"), ("F1", "F1", "F1"), ("F2", "F2", "F2"), ("F4", "F4", "F4"), ("none", "Aucune", "None")],
    },
    RunnerOption {
        key: "LARP_RADIO_NEXT_KEY",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : touche titre suivant", "Radio: next track key"),
        about: (
            "Touche du titre suivant (mode actif, en voiture). Le jeu ne la reçoit pas. F5 à F12 sont au runner. Une autre touche s'écrit dans le launcher.",
            "Key for the next track (mode on, in a vehicle). The game does not get it. F5 to F12 are the runner's. Another key is set in the launcher.",
        ),
        values: &[("", "Par défaut (F2)", "Default (F2)"), ("F1", "F1", "F1"), ("F3", "F3", "F3"), ("F4", "F4", "F4"), ("none", "Aucune", "None")],
    },
    RunnerOption {
        key: "LARP_RADIO_PREV_KEY",
        category: Category::Advanced,
        experimental: true,
        name: ("Radio : touche titre précédent", "Radio: previous track key"),
        about: (
            "Touche du titre précédent (mode actif, en voiture). Le jeu ne la reçoit pas. F5 à F12 sont au runner. Une autre touche s'écrit dans le launcher.",
            "Key for the previous track (mode on, in a vehicle). The game does not get it. F5 to F12 are the runner's. Another key is set in the launcher.",
        ),
        values: &[("", "Par défaut (F1)", "Default (F1)"), ("F2", "F2", "F2"), ("F3", "F3", "F3"), ("F4", "F4", "F4"), ("none", "Aucune", "None")],
    },
    RunnerOption {
        key: "LARP_PIPELINE_PROGRESS",
        category: Category::Advanced,
        experimental: false,
        name: ("Compilation des pipelines en jeu", "Pipeline compilation in play"),
        about: (
            "Ce que le jeu montre quand tu découvres une zone et qu'il compile des pipelines. Discret : un petit indicateur en bas à droite, sans barre. Affiché : la carte avec sa barre, en haut. Caché : rien. L'écran de préparation du tout premier lancement reste toujours affiché.",
            "What the game shows when you discover an area and it compiles pipelines. Discreet: a small indicator at the bottom right, no bar. Shown: the card with its bar, at the top. Hidden: nothing. The preparation screen of the very first launch always stays.",
        ),
        values: &[("", "Par défaut (discret)", "Default (discreet)"), ("full", "Affiché", "Shown"), ("off", "Caché", "Hidden")],
    },
];

/// Whether the menu shows French texts (the launcher's two languages: French, else English).
fn french() -> bool {
    larp_core::i18n::language() == "fr"
}

impl RunnerOption {
    pub(super) fn label(&self) -> &'static str {
        if french() { self.name.0 } else { self.name.1 }
    }

    pub(super) fn help(&self) -> &'static str {
        if french() { self.about.0 } else { self.about.1 }
    }

    pub(super) fn value_name(&self, i: usize) -> &'static str {
        let v = &self.values[i.min(self.values.len() - 1)];
        if french() { v.1 } else { v.2 }
    }

    /// The index of `text` among the values (any case; an absent or empty one is the default).
    fn index_of(&self, text: Option<&str>) -> Option<usize> {
        let text = text.map(str::trim).unwrap_or("");
        self.values.iter().position(|v| v.0.eq_ignore_ascii_case(text))
    }
}

/// The launcher's file, when the launcher gave it.
pub(super) fn ini_path() -> Option<PathBuf> {
    std::env::var_os("LARP_LAUNCHER_INI").filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// Whether the runner's options show (`LARP_LAUNCHER_INI` given).
pub(super) fn available() -> bool {
    ini_path().is_some()
}

/// An option's value this run (the environment's): its index, or its text when it is none of
/// the values.
pub(super) fn running(i: usize) -> Result<usize, String> {
    let o = &OPTIONS[i];
    let v = std::env::var(o.key).ok();
    o.index_of(v.as_deref()).ok_or_else(|| v.unwrap_or_default())
}

/// An option's value for the next launch (the file's), as [`running`] gives it.
pub(super) fn wanted(i: usize) -> Result<usize, String> {
    let o = &OPTIONS[i];
    let v = ini_path().and_then(|p| read_value(&p, o.key));
    o.index_of(v.as_deref()).ok_or_else(|| v.unwrap_or_default())
}

/// The text of a file read as the launcher reads it: UTF-8, its byte order mark set aside.
fn read_text(path: &Path) -> std::io::Result<(String, bool)> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((String::new(), false)),
        Err(e) => return Err(e),
    };
    let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let body = if bom { &bytes[3..] } else { &bytes[..] };
    Ok((String::from_utf8_lossy(body).into_owned(), bom))
}

/// The key a `key = value` line sets (none for a comment, a section or another line).
fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with([';', '#', '[']) {
        return None;
    }
    let (k, _) = t.split_once('=')?;
    let k = k.trim();
    (!k.is_empty()).then_some(k)
}

/// The value of `key` in the file at `path` as the launcher reads it: the first line that sets
/// it (any case), up to a `;` or `#`.
pub(super) fn read_value(path: &Path, key: &str) -> Option<String> {
    let (text, _) = read_text(path).ok()?;
    value_in(&text, key)
}

fn value_in(text: &str, key: &str) -> Option<String> {
    text.lines().find(|l| key_of(l).is_some_and(|k| k.eq_ignore_ascii_case(key))).map(|l| {
        let v = l.split_once('=').map_or("", |(_, v)| v);
        v.split([';', '#']).next().unwrap_or("").trim().to_owned()
    })
}

/// `text` with `key` set to `value` (`""`: its lines removed), as the launcher writes it: the
/// first line's value replaced after its `key =`, or a line added at the end in the file's own
/// spacing; its line ends kept.
fn with_value(text: &str, key: &str, value: &str) -> String {
    let end = if text.contains("\r\n") || !text.contains('\n') { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.replace("\r\n", "\n").split('\n').map(str::to_owned).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let sets = |l: &str| key_of(l).is_some_and(|k| k.eq_ignore_ascii_case(key));
    if value.is_empty() {
        lines.retain(|l| !sets(l));
    } else if let Some(at) = lines.iter().position(|l| sets(l)) {
        let line = &lines[at];
        let eq = line.find('=').unwrap_or(line.len());
        let after = &line[eq + 1..];
        let spaces = after.len() - after.trim_start().len();
        lines[at] = format!("{}{}", &line[..eq + 1 + spaces], value);
    } else {
        let tight = lines.iter().any(|l| key_of(l).is_some() && !l.contains(" = ") && l.contains('='))
            && !lines.iter().any(|l| key_of(l).is_some() && l.contains(" = "));
        lines.push(if tight { format!("{key}={value}") } else { format!("{key} = {value}") });
    }
    if lines.is_empty() { String::new() } else { lines.join(end) + end }
}

/// Sets `key` to `value` in the file at `path` (`""`: removed), atomically.
pub(super) fn write_value(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    let (text, bom) = read_text(path)?;
    let mut out = Vec::new();
    if bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    out.extend_from_slice(with_value(&text, key, value).as_bytes());
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp-larp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, &out)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Option `i` given its value `to` for the next launch; what to tell the player.
pub(super) fn set(i: usize, to: usize) -> String {
    let o = &OPTIONS[i];
    let Some(path) = ini_path() else {
        return larp_core::i18n::format("t2.runner.failed", &[&"LARP_LAUNCHER_INI"]);
    };
    let value = o.values[to.min(o.values.len() - 1)].0;
    match write_value(&path, o.key, value) {
        Ok(()) => {
            println!("settings       menu: {} = {} in {} (next launch)", o.key, if value.is_empty() { "(default)" } else { value }, path.display());
            if value.is_empty() {
                larp_core::i18n::format("t2.runner.removed", &[&o.key])
            } else {
                larp_core::i18n::format("t2.runner.written", &[&o.key, &value])
            }
        }
        Err(e) => {
            tracing::warn!(path = %path.display(), %e, "settings menu: launcher.ini not written");
            larp_core::i18n::format("t2.runner.failed", &[&e])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_replaces_the_keys_line_and_keeps_the_rest() {
        let text = "; mine\r\nlarp_barriers = dedup ; test\r\n[x]\r\ncompile_threads = 8\r\n";
        assert_eq!(
            with_value(text, "LARP_BARRIERS", "all"),
            "; mine\r\nlarp_barriers = all\r\n[x]\r\ncompile_threads = 8\r\n"
        );
    }

    #[test]
    fn a_new_key_goes_at_the_end_in_the_files_spacing() {
        assert_eq!(with_value("a = 1\n", "LARP_NO_TEARING", "1"), "a = 1\nLARP_NO_TEARING = 1\n");
        assert_eq!(with_value("a=1\r\n", "LARP_NO_TEARING", "1"), "a=1\r\nLARP_NO_TEARING=1\r\n");
        assert_eq!(with_value("", "LARP_NO_TEARING", "1"), "LARP_NO_TEARING = 1\r\n");
    }

    #[test]
    fn the_default_removes_every_line_of_the_key() {
        let text = "LARP_SAVE_KEY = F12\nother = 2\nlarp_save_key=none\n";
        assert_eq!(with_value(text, "LARP_SAVE_KEY", ""), "other = 2\n");
        // A commented line is not the key's.
        assert_eq!(with_value("; LARP_SAVE_KEY = F12\n", "LARP_SAVE_KEY", ""), "; LARP_SAVE_KEY = F12\n");
    }

    #[test]
    fn the_first_line_is_read_without_its_comment() {
        let text = "# LARP_DLSS_PRESET = J\nlarp_dlss_preset = K # lighter\nLARP_DLSS_PRESET = L\n";
        assert_eq!(value_in(text, "LARP_DLSS_PRESET").as_deref(), Some("K"));
        assert_eq!(value_in(text, "LARP_BARRIERS"), None);
    }

    #[test]
    fn writing_is_atomic_and_keeps_a_byte_order_mark_without_adding_one() {
        let dir = std::env::temp_dir().join(format!("larp-runner-ini-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with_bom = dir.join("bom.ini");
        std::fs::write(&with_bom, b"\xEF\xBB\xBFa = 1\r\n").unwrap();
        write_value(&with_bom, "LARP_ALLOCATOR_LIFE", "256").unwrap();
        let plain = dir.join("plain.ini");
        write_value(&plain, "LARP_ALLOCATOR_LIFE", "256").unwrap();
        let (a, b) = (std::fs::read(&with_bom).unwrap(), std::fs::read(&plain).unwrap());
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(a, b"\xEF\xBB\xBFa = 1\r\nLARP_ALLOCATOR_LIFE = 256\r\n");
        assert_eq!(b, b"LARP_ALLOCATOR_LIFE = 256\r\n");
        assert_eq!(leftovers, 2, "no temporary file left");
    }

    #[test]
    fn every_option_has_the_default_first_and_distinct_values() {
        for o in OPTIONS {
            assert_eq!(o.values[0].0, "", "{}", o.key);
            assert!(o.key.starts_with("LARP_"));
            for (n, v) in o.values.iter().enumerate() {
                assert!(o.values[..n].iter().all(|w| !w.0.eq_ignore_ascii_case(v.0)), "{}: {} twice", o.key, v.0);
            }
        }
        let keys: Vec<&str> = OPTIONS.iter().map(|o| o.key).collect();
        for (n, k) in keys.iter().enumerate() {
            assert!(!keys[..n].contains(k), "{k} twice");
        }
    }
}
