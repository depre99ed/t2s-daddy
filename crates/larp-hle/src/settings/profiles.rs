//! One-click profiles (Quality, Balanced, Performance): the launcher writes them to the JSON file
//! `LARP_PROFILES_FILE` names (`outils-dev\contrat-menu.md`):
//! `{"version": 1, "profils": [{"id": …, "nom": …, "reglages": {"<settings.ini key>": "<value>"}}]}`.
//! The menu applies a profile's keys at once, as if each were changed by hand (each takes effect
//! when its own row's would); a key the menu does not know, or a value it does not take, is left
//! out. Without the variable (or with a file that cannot be read) there is no profile row.

use std::sync::Mutex;

use super::State;

pub(super) struct Profile {
    pub name: String,
    pub settings: Vec<(String, String)>,
}

/// The file's profiles, read the first time they are asked for.
static PROFILES: Mutex<Option<Vec<Profile>>> = Mutex::new(None);

/// Runs `f` on the profiles (none without the file).
pub(super) fn with<R>(f: impl FnOnce(&[Profile]) -> R) -> R {
    let mut held = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
    let list = held.get_or_insert_with(read);
    f(list)
}

fn read() -> Vec<Profile> {
    let Some(path) = std::env::var_os("LARP_PROFILES_FILE").filter(|p| !p.is_empty()) else {
        return Vec::new();
    };
    let path = std::path::PathBuf::from(path);
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes)).into_owned(),
        Err(e) => {
            tracing::warn!(path = %path.display(), %e, "settings menu: the profiles file is not read");
            return Vec::new();
        }
    };
    match parse(&text) {
        Some(list) => {
            println!("settings       menu: {} profiles from {}", list.len(), path.display());
            list
        }
        None => {
            tracing::warn!(path = %path.display(), "settings menu: the profiles file is not the contract's JSON, no profile");
            Vec::new()
        }
    }
}

/// The profiles of the contract's JSON.
fn parse(text: &str) -> Option<Vec<Profile>> {
    let Json::Object(top) = json::parse(text)? else { return None };
    let Json::Array(list) = get(&top, "profils")? else { return None };
    let mut out = Vec::new();
    for p in list {
        let Json::Object(p) = p else { continue };
        let name = match (get(p, "nom"), get(p, "id")) {
            (Some(Json::String(n)), _) | (None, Some(Json::String(n))) => n.clone(),
            _ => continue,
        };
        let settings = match get(p, "reglages") {
            Some(Json::Object(r)) => r.iter().filter_map(|(k, v)| Some((k.clone(), v.as_text()?))).collect(),
            _ => Vec::new(),
        };
        out.push(Profile { name, settings });
    }
    Some(out)
}

fn get<'a>(object: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    object.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// The options a profile sets as the menu knows them: each option's index and its value.
fn known(s: &State, p: &Profile) -> Vec<(usize, super::Pick)> {
    p.settings
        .iter()
        .filter_map(|(key, value)| {
            let o = s.opts.iter().position(|o| o.def.key == key)?;
            Some((o, super::parse(s.opts[o].def, value)?))
        })
        .collect()
}

/// Whether every option the profile sets has its value now (and it sets one at least).
pub(super) fn active(s: &State, p: &Profile) -> bool {
    let k = known(s, p);
    !k.is_empty() && k.iter().all(|&(o, pick)| s.opts[o].wanted == pick || s.opts[o].env.is_some())
}

/// What a profile sets, for the help: "label: value" each.
pub(super) fn summary(s: &State, p: &Profile) -> Vec<String> {
    known(s, p)
        .into_iter()
        .map(|(o, pick)| format!("{} : {}", super::menu::setting_label(s.opts[o].def), s.opts[o].display_text(pick)))
        .collect()
}

/// Applies profile `i`; what to tell the player.
pub(super) fn apply(s: &mut State, i: usize) -> String {
    let Some((name, wanted)) = with(|list| list.get(i).map(|p| (p.name.clone(), known(s, p)))) else {
        return String::new();
    };
    let mut changed = 0;
    for (o, pick) in wanted {
        if s.opts[o].env.is_some() || s.opts[o].wanted == pick {
            continue;
        }
        super::menu::change(s, o, pick);
        changed += 1;
    }
    println!("settings       menu: profile {name} applied, {changed} options changed");
    if changed == 0 {
        larp_core::i18n::format("t2.profile.already", &[&name])
    } else {
        larp_core::i18n::format("t2.profile.applied", &[&name, &changed])
    }
}

/// A JSON value, as much of JSON as the profiles file needs (all of it, numbers kept as text).
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// A setting's value as `settings.ini` writes it.
    fn as_text(&self) -> Option<String> {
        match self {
            Json::String(s) => Some(s.clone()),
            Json::Number(n) => Some(n.clone()),
            Json::Bool(b) => Some(if *b { "on" } else { "off" }.to_owned()),
            _ => None,
        }
    }
}

mod json {
    use super::Json;

    pub(super) fn parse(text: &str) -> Option<Json> {
        let mut p = Parser { s: text.as_bytes(), at: 0 };
        let v = p.value(0)?;
        p.ws();
        (p.at == p.s.len()).then_some(v)
    }

    struct Parser<'a> {
        s: &'a [u8],
        at: usize,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while self.s.get(self.at).is_some_and(|b| b.is_ascii_whitespace()) {
                self.at += 1;
            }
        }

        fn eat(&mut self, b: u8) -> bool {
            self.ws();
            if self.s.get(self.at) == Some(&b) {
                self.at += 1;
                true
            } else {
                false
            }
        }

        fn value(&mut self, depth: u32) -> Option<Json> {
            if depth > 32 {
                return None;
            }
            self.ws();
            match *self.s.get(self.at)? {
                b'{' => {
                    self.at += 1;
                    let mut items = Vec::new();
                    if self.eat(b'}') {
                        return Some(Json::Object(items));
                    }
                    loop {
                        self.ws();
                        let k = self.string()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        items.push((k, self.value(depth + 1)?));
                        if self.eat(b',') {
                            continue;
                        }
                        return self.eat(b'}').then_some(Json::Object(items));
                    }
                }
                b'[' => {
                    self.at += 1;
                    let mut items = Vec::new();
                    if self.eat(b']') {
                        return Some(Json::Array(items));
                    }
                    loop {
                        items.push(self.value(depth + 1)?);
                        if self.eat(b',') {
                            continue;
                        }
                        return self.eat(b']').then_some(Json::Array(items));
                    }
                }
                b'"' => self.string().map(Json::String),
                b't' => self.word("true", Json::Bool(true)),
                b'f' => self.word("false", Json::Bool(false)),
                b'n' => self.word("null", Json::Null),
                _ => {
                    let start = self.at;
                    while self.s.get(self.at).is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
                        self.at += 1;
                    }
                    let n = std::str::from_utf8(&self.s[start..self.at]).ok()?;
                    n.parse::<f64>().ok()?;
                    Some(Json::Number(n.to_owned()))
                }
            }
        }

        fn word(&mut self, w: &str, v: Json) -> Option<Json> {
            if self.s[self.at..].starts_with(w.as_bytes()) {
                self.at += w.len();
                Some(v)
            } else {
                None
            }
        }

        fn string(&mut self) -> Option<String> {
            if self.s.get(self.at) != Some(&b'"') {
                return None;
            }
            self.at += 1;
            let mut out: Vec<u8> = Vec::new();
            loop {
                let b = *self.s.get(self.at)?;
                self.at += 1;
                match b {
                    b'"' => return String::from_utf8(out).ok(),
                    b'\\' => {
                        let e = *self.s.get(self.at)?;
                        self.at += 1;
                        match e {
                            b'"' | b'\\' | b'/' => out.push(e),
                            b'b' => out.push(8),
                            b'f' => out.push(12),
                            b'n' => out.push(b'\n'),
                            b'r' => out.push(b'\r'),
                            b't' => out.push(b'\t'),
                            b'u' => {
                                let mut unit = self.hex4()?;
                                if (0xD800..0xDC00).contains(&unit) && self.s[self.at..].starts_with(b"\\u") {
                                    self.at += 2;
                                    let low = self.hex4()?;
                                    unit = 0x10000 + ((unit - 0xD800) << 10) + (low.wrapping_sub(0xDC00) & 0x3FF);
                                }
                                let c = char::from_u32(unit).unwrap_or('\u{FFFD}');
                                let mut buf = [0u8; 4];
                                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            }
                            _ => return None,
                        }
                    }
                    _ => out.push(b),
                }
            }
        }

        fn hex4(&mut self) -> Option<u32> {
            let h = std::str::from_utf8(self.s.get(self.at..self.at + 4)?).ok()?;
            self.at += 4;
            u32::from_str_radix(h, 16).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contracts_file_is_read() {
        let text = r#"{
          "version": 1,
          "profils": [
            {"id": "performance", "nom": "Performance", "reglages": {"upscaler_mode": "performance", "frame_generation": 2, "xé": true}},
            {"id": "equilibre",   "nom": "Équilibré",   "reglages": {}},
            {"id": "qualite",     "reglages": {}}
          ]
        }"#;
        let list = parse(text).expect("read");
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "Performance");
        assert_eq!(
            list[0].settings,
            vec![
                ("upscaler_mode".to_owned(), "performance".to_owned()),
                ("frame_generation".to_owned(), "2".to_owned()),
                ("xé".to_owned(), "on".to_owned())
            ]
        );
        assert_eq!(list[1].name, "Équilibré");
        assert_eq!(list[2].name, "qualite");
    }

    #[test]
    fn a_file_that_is_not_json_gives_no_profile() {
        assert!(parse("{\"profils\": [").is_none());
        assert!(parse("[]").is_none());
        assert!(parse("{\"profils\": []} trailing").is_none());
    }
}
