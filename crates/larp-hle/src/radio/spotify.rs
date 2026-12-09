//! The desktop Spotify app as a remote: no web API, no account, no overlay. Windows' own media
//! controls (SMTC, `GlobalSystemMediaTransportControlsSessionManager`) find the app's session by
//! its app id and send it play, pause, next, previous and shuffle; the media keys are the
//! fallback when no session is found.
//!
//! Everything blocking (WinRT calls, waiting for the app to start) runs on one thread of ours,
//! fed by a channel: [`send`] never waits and is safe to call from any thread of the title's.
//!
//! What is checked and what is not (see `docs/environment-variables.md`, `LARP_SPOTIFY`):
//! - the URI conversion and the commands' plan are unit-tested;
//! - the SMTC calls are the documented API, but nothing here has been run against a real Spotify
//!   yet: that Spotify's session answers shuffle requests, and that the `:play` form of a URI
//!   starts the playback of a playlist (forum reports say it does for albums and tracks and not
//!   always for playlists), are NOT verified. After opening the URI the thread therefore checks
//!   the session's playback state and sends play when it is not playing.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// What the radio wants played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The player's liked songs (`spotify:collection:tracks`).
    Liked,
    /// A playlist, album or artist, as `kind:id` (`playlist:37i9dQZF1DXcBWIGoYBM5M`).
    Context(String),
}

impl Source {
    /// The URI the app opens (what `LARP_SPOTIFY_SOURCE` stands for).
    pub(crate) fn uri(&self) -> String {
        match self {
            Source::Liked => "spotify:collection:tracks".to_owned(),
            Source::Context(c) => format!("spotify:{c}"),
        }
    }

    /// The same URI with the app's `:play` verb: it opens the context and asks it to play.
    pub(crate) fn play_uri(&self) -> String {
        format!("{}:play", self.uri())
    }
}

const KINDS: [&str; 3] = ["playlist", "album", "artist"];

fn id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `LARP_SPOTIFY_SOURCE` as the radio plays it. Empty (or the liked songs' own URI) is the liked
/// songs. Accepted: `spotify:playlist:ID`, `spotify:user:NAME:playlist:ID`, the same with
/// `album` / `artist`, `https://open.spotify.com/playlist/ID?si=...` (with or without a locale
/// segment like `intl-fr`), and a bare playlist id. `None`: not a link we understand (the radio
/// then falls back to the liked songs and says so in the log).
pub(crate) fn parse_source(raw: &str) -> Option<Source> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Some(Source::Liked);
    }
    let lower = raw.to_ascii_lowercase();
    if lower == "spotify:collection:tracks" || (lower.starts_with("spotify:user:") && lower.ends_with(":collection")) {
        return Some(Source::Liked);
    }
    if lower == "https://open.spotify.com/collection/tracks" {
        return Some(Source::Liked);
    }
    let context = |kind: &str, id: &str| {
        let kind = KINDS.iter().find(|k| k.eq_ignore_ascii_case(kind))?;
        id_ok(id).then(|| Source::Context(format!("{kind}:{id}")))
    };
    if let Some(rest) = raw.strip_prefix("spotify:").or_else(|| raw.strip_prefix("SPOTIFY:")) {
        let mut parts: Vec<&str> = rest.split(':').collect();
        // `user:NAME:playlist:ID` is the old form of `playlist:ID`.
        if parts.first().is_some_and(|p| p.eq_ignore_ascii_case("user")) && parts.len() >= 4 {
            parts.drain(..2);
        }
        // A trailing verb (`:play`) is ours to add, not the player's.
        return match parts.as_slice() {
            [kind, id] | [kind, id, _] => context(kind, id),
            _ => None,
        };
    }
    let url = raw
        .strip_prefix("https://open.spotify.com/")
        .or_else(|| raw.strip_prefix("http://open.spotify.com/"))?;
    let path = url.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty()).peekable();
    // `intl-fr/`, `embed/` and the like.
    if parts.peek().is_some_and(|p| p.starts_with("intl-") || *p == "embed") {
        parts.next();
    }
    let kind = parts.next()?;
    let id = parts.next()?;
    context(kind, id)
}

/// [`parse_source`], also taking a bare id (the whole value 22 base-62 characters) for a playlist.
pub(crate) fn parse_source_or_id(raw: &str) -> Option<Source> {
    parse_source(raw).or_else(|| {
        let raw = raw.trim();
        (raw.len() == 22 && id_ok(raw)).then(|| Source::Context(format!("playlist:{raw}")))
    })
}

/// What the radio asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// The radio's station was entered: resume, or (the first time) open `source` and play it.
    Play { source: Source, shuffle: bool },
    /// The station was left.
    Pause,
    Next,
    Previous,
}

static SENDER: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();

/// Starts the controller's thread (once). Without it [`send`] does nothing.
pub(crate) fn start() {
    SENDER.get_or_init(|| {
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new().name("spotify radio".to_owned()).spawn(move || {
            larp_tracy::thread_name("spotify radio");
            crate::modules::placement::background_thread();
            run(rx);
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "spotify radio: its thread did not start");
        }
        Mutex::new(tx)
    });
}

/// Hands a command to the controller's thread; never waits.
pub(crate) fn send(command: Command) {
    if let Some(tx) = SENDER.get() {
        let _ = tx.lock().unwrap_or_else(PoisonError::into_inner).send(command);
    }
}

/// How the thread follows the app: what it opened and whether it started playing it.
#[derive(Default)]
struct Session {
    /// The context opened this run: asked again only after a different source.
    opened: Option<Source>,
}

/// What a command comes to, given the thread's memory (tested without the app).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Open this URI in the app, then make sure it plays and set the shuffle.
    Open { uri: String, shuffle: bool },
    /// Resume what the app has.
    Resume,
    Pause,
    Next,
    Previous,
}

fn plan(memory: &mut Session, command: Command) -> Step {
    match command {
        Command::Play { source, shuffle } => {
            if memory.opened.as_ref() == Some(&source) {
                Step::Resume
            } else {
                let uri = source.play_uri();
                memory.opened = Some(source);
                Step::Open { uri, shuffle }
            }
        }
        Command::Pause => Step::Pause,
        Command::Next => Step::Next,
        Command::Previous => Step::Previous,
    }
}

fn run(rx: Receiver<Command>) {
    let mut memory = Session::default();
    #[cfg(windows)]
    let mut app = os::App::new();
    while let Ok(command) = rx.recv() {
        // Only the latest of a burst of pauses/plays matters, the track skips each count.
        let step = plan(&mut memory, command);
        #[cfg(windows)]
        app.apply(&step);
        #[cfg(not(windows))]
        let _ = step;
    }
}

#[cfg(windows)]
mod os {
    use super::{Duration, Instant, Step};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::core::{HSTRING, w};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MEDIA_NEXT_TRACK,
        VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    };

    /// How long after opening the URI the app gets to show its session (a cold start of the
    /// desktop app takes several seconds).
    const SESSION_WAIT: Duration = Duration::from_secs(20);
    /// How long after the session shows the app gets to start the playback by itself.
    const PLAY_WAIT: Duration = Duration::from_millis(2500);

    pub(super) struct App {
        manager: Option<Manager>,
        /// Whether a pause was asked while the app played, to resume only what we paused.
        we_paused_with_keys: bool,
        playing_by_keys: bool,
    }

    impl App {
        pub(super) fn new() -> Self {
            // SAFETY: a thread of ours, once.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self { manager: None, we_paused_with_keys: false, playing_by_keys: false }
        }

        fn manager(&mut self) -> Option<&Manager> {
            if self.manager.is_none() {
                self.manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            self.manager.as_ref()
        }

        /// The app's session: the one whose app id names Spotify (`Spotify.exe`, or the store
        /// version's `SpotifyAB.SpotifyMusic_...!Spotify`).
        fn session(&mut self) -> Option<Session> {
            let manager = self.manager()?;
            let sessions = manager.GetSessions().ok()?;
            sessions.into_iter().find(|s| {
                s.SourceAppUserModelId().is_ok_and(|id| id.to_string().to_ascii_lowercase().contains("spotify"))
            })
        }

        fn status(session: &Session) -> Option<Status> {
            session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()
        }

        pub(super) fn apply(&mut self, step: &Step) {
            match step {
                Step::Open { uri, shuffle } => self.open(uri, *shuffle),
                Step::Resume => self.play(),
                Step::Pause => self.pause(),
                Step::Next => self.skip(true),
                Step::Previous => self.skip(false),
            }
        }

        fn open(&mut self, uri: &str, shuffle: bool) {
            // SAFETY: plain strings; the shell opens the `spotify:` link with the app. Shown
            // minimised without activation so the game keeps the focus (not verified on a
            // cold start: the app may still raise its own window).
            let r = unsafe {
                ShellExecuteW(None, w!("open"), &HSTRING::from(uri), None, None, windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(7))
            };
            if (r.0 as isize) <= 32 {
                tracing::warn!(uri, code = r.0 as isize, "spotify radio: the link did not open (is Spotify installed?)");
                return;
            }
            tracing::info!(uri, "spotify radio: link opened");
            let until = Instant::now() + SESSION_WAIT;
            let session = loop {
                if let Some(s) = self.session() {
                    break Some(s);
                }
                if Instant::now() >= until {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(500));
            };
            let Some(session) = session else {
                tracing::warn!("spotify radio: no Spotify media session after opening the link; the media keys will do");
                self.keys(VK_MEDIA_PLAY_PAUSE, true);
                return;
            };
            // The `:play` verb may have started it; if it did not, play.
            let settle = Instant::now() + PLAY_WAIT;
            while Instant::now() < settle && Self::status(&session) != Some(Status::Playing) {
                std::thread::sleep(Duration::from_millis(250));
            }
            if Self::status(&session) != Some(Status::Playing) {
                tracing::info!("spotify radio: the link did not start the playback, asking to play");
                let _ = session.TryPlayAsync().and_then(|op| op.join());
            }
            if shuffle {
                // Not verified: whether the app's session honours a shuffle request.
                match session.TryChangeShuffleActiveAsync(true).and_then(|op| op.join()) {
                    Ok(true) => tracing::info!("spotify radio: shuffle on"),
                    other => tracing::warn!(?other, "spotify radio: shuffle request not honoured"),
                }
            }
        }

        fn play(&mut self) {
            match self.session() {
                Some(s) => {
                    if Self::status(&s) != Some(Status::Playing) {
                        let ok = s.TryPlayAsync().and_then(|op| op.join()).unwrap_or(false);
                        tracing::debug!(ok, "spotify radio: play");
                    }
                }
                None => {
                    if self.we_paused_with_keys || !self.playing_by_keys {
                        self.keys(VK_MEDIA_PLAY_PAUSE, true);
                    }
                }
            }
        }

        fn pause(&mut self) {
            match self.session() {
                Some(s) => {
                    if Self::status(&s) == Some(Status::Playing) {
                        let ok = s.TryPauseAsync().and_then(|op| op.join()).unwrap_or(false);
                        tracing::debug!(ok, "spotify radio: pause");
                    }
                }
                None => {
                    // The key is a toggle: only when we know we started it.
                    if self.playing_by_keys {
                        self.keys(VK_MEDIA_PLAY_PAUSE, false);
                        self.we_paused_with_keys = true;
                    }
                }
            }
        }

        fn skip(&mut self, next: bool) {
            match self.session() {
                Some(s) => {
                    let op = if next { s.TrySkipNextAsync() } else { s.TrySkipPreviousAsync() };
                    let ok = op.and_then(|op| op.join()).unwrap_or(false);
                    tracing::debug!(next, ok, "spotify radio: skip");
                }
                None => self.keys(if next { VK_MEDIA_NEXT_TRACK } else { VK_MEDIA_PREV_TRACK }, false),
            }
        }

        /// The media keys, for when no session is found: they go to whichever app Windows
        /// gives the media focus, which may not be Spotify.
        fn keys(&mut self, vk: u16, play: bool) {
            let key = |flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
            };
            let inputs = [key(0), key(KEYEVENTF_KEYUP)];
            // SAFETY: two well-formed input records.
            unsafe { SendInput(2, inputs.as_ptr(), size_of::<INPUT>() as i32) };
            if vk == VK_MEDIA_PLAY_PAUSE {
                self.playing_by_keys = play;
                if play {
                    self.we_paused_with_keys = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "37i9dQZF1DXcBWIGoYBM5M";

    fn playlist() -> Source {
        Source::Context(format!("playlist:{ID}"))
    }

    #[test]
    fn empty_source_is_the_liked_songs() {
        assert_eq!(parse_source(""), Some(Source::Liked));
        assert_eq!(parse_source("  "), Some(Source::Liked));
        assert_eq!(parse_source("spotify:collection:tracks"), Some(Source::Liked));
        assert_eq!(parse_source("spotify:user:someone:collection"), Some(Source::Liked));
        assert_eq!(Source::Liked.uri(), "spotify:collection:tracks");
        assert_eq!(Source::Liked.play_uri(), "spotify:collection:tracks:play");
    }

    #[test]
    fn playlist_links_in_every_form_come_to_one_uri() {
        let want = Some(playlist());
        assert_eq!(parse_source(&format!("spotify:playlist:{ID}")), want);
        assert_eq!(parse_source(&format!("spotify:user:abc:playlist:{ID}")), want);
        assert_eq!(parse_source(&format!("spotify:playlist:{ID}:play")), want);
        assert_eq!(parse_source(&format!("https://open.spotify.com/playlist/{ID}")), want);
        assert_eq!(parse_source(&format!("https://open.spotify.com/playlist/{ID}?si=abcdef&x=1")), want);
        assert_eq!(parse_source(&format!("https://open.spotify.com/intl-fr/playlist/{ID}?si=z")), want);
        assert_eq!(parse_source_or_id(ID), want);
        assert_eq!(playlist().uri(), format!("spotify:playlist:{ID}"));
        assert_eq!(playlist().play_uri(), format!("spotify:playlist:{ID}:play"));
    }

    #[test]
    fn albums_and_artists_are_kept_and_junk_is_refused() {
        assert_eq!(parse_source("spotify:album:abc123"), Some(Source::Context("album:abc123".into())));
        assert_eq!(parse_source("spotify:artist:abc123"), Some(Source::Context("artist:abc123".into())));
        for bad in ["spotify:track:abc", "spotify:playlist:", "spotify:playlist:a b", "https://example.com/playlist/abc", "javascript:alert(1)", "spotify:playlist:abc&calc", "not a link"] {
            assert_eq!(parse_source_or_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_first_play_opens_the_source_and_later_ones_only_resume() {
        let mut memory = Session::default();
        let play = |source: &Source| Command::Play { source: source.clone(), shuffle: true };
        let liked = Source::Liked;
        assert_eq!(
            plan(&mut memory, play(&liked)),
            Step::Open { uri: "spotify:collection:tracks:play".into(), shuffle: true }
        );
        assert_eq!(plan(&mut memory, Command::Pause), Step::Pause);
        assert_eq!(plan(&mut memory, play(&liked)), Step::Resume);
        assert_eq!(plan(&mut memory, Command::Next), Step::Next);
        assert_eq!(plan(&mut memory, Command::Previous), Step::Previous);
        // Another source (the launcher changed it, the game was restarted: not this run) opens it.
        assert!(matches!(plan(&mut memory, play(&playlist())), Step::Open { .. }));
    }
}
