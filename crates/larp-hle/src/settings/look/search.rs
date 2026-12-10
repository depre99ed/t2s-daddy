//! The menu's search: what a row is found by (its name, the words that stand for it, what its
//! help says), whatever the case, the accents or a small slip of the fingers, and how well it is
//! found (by its name before its help). Nothing of the menu's state: text in, a rank out.

/// The text as it is compared: lower case, without accents, every run of anything that is not a
/// letter or a digit made one space ("Netteté (DLSS)" and "nettete dlss" are the same).
pub(super) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain: &str = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' | 'ą' => "a",
            'ç' | 'ć' => "c",
            'é' | 'è' | 'ê' | 'ë' | 'ę' => "e",
            'î' | 'ï' | 'í' | 'ì' | 'ı' => "i",
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => "o",
            'ù' | 'û' | 'ü' | 'ú' => "u",
            'ÿ' => "y",
            'ñ' | 'ń' => "n",
            'ł' => "l",
            'ś' | 'ş' => "s",
            'ź' | 'ż' => "z",
            'ğ' => "g",
            'œ' => "oe",
            'æ' => "ae",
            'ß' => "ss",
            _ => "",
        };
        if !plain.is_empty() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push_str(plain);
        } else if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

/// Words that stand for one another, as [`fold`] leaves them: a row found by one is found by the
/// others (French and English, and the quick filters' words in the other languages).
const SAME: &[&[&str]] = &[
    &["fps", "ips", "images par seconde", "frame rate", "framerate", "frequence d images", "cadence", "bildrate", "klatki", "кадры", "帧率", "kare hizi"],
    &["ombres", "ombre", "shadows", "shadow", "schatten", "sombras", "cienie", "тени", "golgeler", "阴影"],
    &["nettete", "net", "sharpness", "sharpening", "sharpen", "scharfe", "nitidez", "ostrosc", "резкость", "keskinlik", "锐化"],
    &["dlss", "upscaler", "upscaling", "mise a l echelle", "fsr", "xess", "dlaa", "super resolution"],
    &["radio", "musique", "music", "spotify", "son", "audio", "sound", "musik", "musica", "muzyka", "музыка", "muzik", "音乐"],
    &["manette", "pad", "controller", "gamepad", "dualsense", "mando", "controle", "kontroler", "геймпад", "kumanda", "手柄"],
    &["souris", "mouse", "maus", "raton"],
    &["clavier", "keyboard", "touches", "keys", "tastatur", "teclado"],
    &["sauvegardes", "sauvegarde", "save", "saves", "speicherstande", "partidas", "saves", "zapisy", "сохранения", "kayitlar", "存档"],
    &["affichage", "display", "ecran", "screen", "anzeige", "pantalla", "tela", "ekran", "экран", "显示"],
    &["resolution", "definition", "auflosung"],
    &["vsync", "synchro", "sync", "synchronisation verticale", "tearing", "dechirement"],
    &["flou", "blur", "motion blur"],
    &["luminosite", "brightness", "gamma", "exposition", "exposure"],
    &["langue", "language", "sprache", "idioma"],
    &["hud", "interface", "ath"],
    &["texte", "text", "police", "font", "taille du texte"],
    &["couleur", "couleurs", "color", "colour", "farbe", "color grade", "colour grade", "etalonnage", "etalonnage des couleurs", "saturation", "vibrance", "vibrance", "contraste", "contrast", "temperature", "teinte", "tint", "preset couleurs", "naturel", "cinema", "grading"],
    &["performance", "performances", "perf", "rapide", "fast", "leistung"],
    &["memoire", "memory", "vram", "ram", "budget"],
    &["plein ecran", "fullscreen", "borderless", "sans bordure", "fenetre", "window", "windowed"],
    &["reflets", "reflet", "reflections", "reflection", "miroir", "mirror"],
    &["eau", "water"],
    &["textures", "texture"],
    &["anticrenelage", "antialiasing", "anti aliasing", "taa", "aa", "crenelage"],
    &["generation d images", "frame generation", "fg", "mfg", "images generees"],
    &["latence", "latency", "reflex", "lag", "input lag"],
    &["redemarrer", "restart", "relancer", "reboot"],
    &["exporter", "export", "importer", "import", "partager", "share"],
    &["camera", "vue", "view", "first person", "premiere personne", "fpv"],
    &["vehicule", "voiture", "car", "vehicle", "conduite", "driving"],
    &["plantage", "crash", "stabilite", "stability"],
    &["lumiere", "lighting", "light", "eclairage", "illumination"],
    &["distance", "lod", "detail", "details"],
    &["qualite", "quality"],
    &["profil", "profile", "preset", "prereglage"],
    &["compteur", "overlay", "f9", "bandeau", "strip", "panneau", "panel"],
    &["sensibilite", "sensitivity"],
    &["raytracing", "ray tracing", "rt", "lancer de rayons"],
];

/// How many slips of the fingers a word of this many letters is forgiven.
fn slips(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// How many letters must be put in, taken out or changed to make `a` into `b` (two neighbours
/// swapped count once), given up past `most`.
fn distance(a: &[char], b: &[char], most: usize) -> usize {
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// A word of `text` starts with `word` (both as [`fold`] leaves them).
fn starts_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| i == 0 || text.as_bytes()[i - 1] == b' ')
}

/// A word of `text` is `word` but for a slip or two, or begins so.
fn nearly(text: &str, word: &str) -> bool {
    let most = slips(word.chars().count());
    if most == 0 {
        return false;
    }
    let want: Vec<char> = word.chars().collect();
    text.split(' ').any(|w| {
        let have: Vec<char> = w.chars().collect();
        if have.len() + most < want.len() {
            return false;
        }
        // The whole word, or as much of its start as was typed (a letter more or less).
        let cuts = [have.len(), want.len(), want.len() + 1, want.len().saturating_sub(1)];
        cuts.iter().any(|&n| n > 0 && n <= have.len() && distance(&want, &have[..n], most) <= most)
    })
}

/// One word of what was typed, and the words that stand for it.
struct Word {
    typed: String,
    same: Vec<&'static str>,
}

/// What was typed, ready to be looked for.
pub(super) struct Query {
    words: Vec<Word>,
}

/// What a row is found by, each as [`fold`] leaves it: its name, the names it has elsewhere (its
/// key in the settings file, its name in English), and what its help says.
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) keys: String,
    pub(super) about: String,
}

impl Entry {
    pub(super) fn new(name: &str, keys: &str, about: &str) -> Entry {
        Entry { name: fold(name), keys: fold(keys), about: fold(about) }
    }
}

impl Query {
    pub(super) fn new(text: &str) -> Query {
        let folded = fold(text);
        let words = folded
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let n = w.chars().count();
                let mut same: Vec<&'static str> = Vec::new();
                for group in SAME {
                    // The word itself, its start (three letters at least), or it but for a slip.
                    let named = group.iter().any(|term| {
                        *term == w || (n >= 3 && starts_a_word(term, w)) || (n >= 5 && nearly(term, w))
                    });
                    if named {
                        same.extend(group.iter().copied().filter(|term| *term != w));
                    }
                }
                Word { typed: w.to_owned(), same }
            })
            .collect();
        Query { words }
    }

    /// Nothing to look for.
    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// How well `entry` is found: the smaller the better, `None` when a word typed finds nothing
    /// of it. By its name first (a word that starts so, then anywhere in it), then by the words
    /// that stand for it, then its name but for a slip, then what its help says.
    pub(super) fn rank(&self, entry: &Entry) -> Option<u32> {
        if self.words.is_empty() {
            return None;
        }
        let mut total = 0;
        for word in &self.words {
            let w = word.typed.as_str();
            let long = w.chars().count() >= 3;
            let same_in = |text: &str| word.same.iter().any(|term| starts_a_word(text, term));
            let rank = if starts_a_word(&entry.name, w) {
                0
            } else if long && entry.name.contains(w) {
                1
            } else if starts_a_word(&entry.keys, w) || same_in(&entry.name) {
                2
            } else if same_in(&entry.keys) {
                3
            } else if nearly(&entry.name, w) || nearly(&entry.keys, w) {
                4
            } else if long && starts_a_word(&entry.about, w) {
                6
            } else if same_in(&entry.about) {
                7
            } else {
                return None;
            };
            total += rank;
        }
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str, name: &str, keys: &str, about: &str) -> Option<u32> {
        Query::new(query).rank(&Entry::new(name, keys, about))
    }

    #[test]
    fn the_text_is_compared_without_case_accents_or_signs() {
        assert_eq!(fold("Netteté (DLSS)"), "nettete dlss");
        assert_eq!(fold("  L’échelle_du-HUD "), "l echelle du hud");
        assert_eq!(fold("Œil"), "oeil");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn a_row_is_found_by_its_name_whatever_the_case_and_the_accents() {
        assert_eq!(found("nettete", "Netteté", "", ""), Some(0));
        assert_eq!(found("NETTETÉ", "Netteté", "", ""), Some(0));
        assert_eq!(found("net", "Netteté de l’image", "", ""), Some(0));
        assert_eq!(found("image", "Netteté de l’image", "", ""), Some(0));
        assert_eq!(found("tet", "Netteté", "", ""), Some(1), "inside the name");
        assert_eq!(found("zzz", "Netteté", "sharpening", "Rend l’image plus nette."), None);
        assert_eq!(found("", "Netteté", "", ""), None, "nothing typed finds nothing");
    }

    #[test]
    fn the_name_comes_before_the_help() {
        let by_name = found("ombres", "Qualité des ombres", "", "").unwrap();
        let by_help = found("ombres", "Occlusion ambiante", "", "Assombrit les coins et les ombres de contact.").unwrap();
        assert!(by_name < by_help, "{by_name} {by_help}");
    }

    #[test]
    fn words_that_stand_for_one_another_find_the_same_rows() {
        // French typed, an English name and key; and the other way round.
        assert!(found("ombres", "Sun shadow quality", "directional_shadow_quality", "").is_some());
        assert!(found("shadows", "Qualité des ombres du soleil", "", "").is_some());
        assert!(found("fps", "Limite d’images par seconde", "frame_rate", "").is_some());
        assert!(found("netteté", "DLSS sharpening", "upscaler_sharpening", "").is_some());
        assert!(found("radio", "Musique du dossier", "LARP_RADIO_MUSIC", "").is_some());
        assert!(found("dlss", "Mise à l’échelle", "upscaler", "").is_some());
        // The start of such a word is enough.
        assert!(found("ombr", "Sun shadow quality", "", "").is_some());
        // The name itself still comes first.
        assert!(found("ombres", "Ombres", "", "").unwrap() < found("ombres", "Shadows", "", "").unwrap());
    }

    #[test]
    fn a_small_slip_is_forgiven() {
        assert!(found("resolutin", "Résolution", "", "").is_some(), "a letter missing");
        assert!(found("resolutoin", "Résolution", "", "").is_some(), "two letters swapped");
        assert!(found("nettette", "Netteté", "", "").is_some(), "a letter too many");
        assert!(found("shadws", "Shadow quality", "", "").is_some());
        assert!(found("ombers", "Sun shadow quality", "", "").is_some(), "a slip in a word that stands for another");
        assert_eq!(found("gama", "Gamma", "", ""), Some(4));
        assert_eq!(found("xyz", "Gamma", "", ""), None, "three letters are not forgiven");
        assert!(found("resolution", "Gamma", "", "").is_none());
    }

    #[test]
    fn every_word_typed_must_find_something() {
        assert!(found("qualite ombres", "Qualité des ombres", "", "").is_some());
        assert!(found("qualite eau", "Qualité des ombres", "", "").is_none());
        assert!(found("dlss mode", "Mode DLSS", "upscaler_mode", "").is_some());
    }

    #[test]
    fn the_distance_counts_slips() {
        let d = |a: &str, b: &str| distance(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>(), 3);
        assert_eq!(d("gamma", "gamma"), 0);
        assert_eq!(d("gama", "gamma"), 1);
        assert_eq!(d("gmama", "gamma"), 1, "a swap is one slip");
        assert_eq!(d("gamma", "blur"), 5);
    }
}
