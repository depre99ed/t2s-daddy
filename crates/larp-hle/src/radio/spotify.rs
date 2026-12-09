//! The thread that plays the radio's music: the desktop Spotify app as a remote (no web API, no
//! account, no overlay: Windows' own media controls, SMTC, find the app's session by its app id
//! and send it play, pause, next, previous and shuffle; the media keys are the fallback when no
//! session is found), or the player's own music folder (`folder.rs`). Which one: `LARP_RADIO_SOURCE`
//! (`auto`: Spotify when it runs, else the folder).
//!
//! Everything blocking (WinRT calls, waiting for the app to start) runs on one thread of ours,
//! fed by a channel: [`send`] never waits and is safe to call from any thread of the title's.
//! The same thread turns the volume (Spotify's in Windows' mixer, `volume.rs`; the folder
//! player's own gain): it fades in when the music starts, fades out and only then pauses when it
//! ends, follows a duck, and puts Spotify's volume back when the game ends ([`stop`]).
//!
//! What is checked and what is not (see `docs/environment-variables.md`):
//! - the URI conversion, the commands' plan and the fades are unit-tested;
//! - the SMTC calls are the documented API; that Spotify's session answers shuffle requests, and
//!   that the `:play` form of a URI starts the playback of a playlist (forum reports say it does
//!   for albums and tracks and not always for playlists), are NOT verified. After opening the
//!   URI the thread therefore checks the session's playback state and sends play when it is not
//!   playing.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::fader::{Fader, Smoother, volume};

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

/// Where the music comes from (`LARP_RADIO_SOURCE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceKind {
    /// Spotify when it runs, else the folder (Spotify, started by the radio, when there is no music in it).
    Auto,
    Spotify,
    Folder,
}

impl SourceKind {
    /// `auto`, `spotify`, `dossier` (also `folder`, `music`, `local`); `None` for anything else.
    pub(crate) fn parse(raw: &str) -> Option<SourceKind> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(SourceKind::Auto),
            "spotify" => Some(SourceKind::Spotify),
            "dossier" | "folder" | "music" | "musique" | "local" => Some(SourceKind::Folder),
            _ => None,
        }
    }
}

/// What the thread is started with.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// The music's volume, 0 to 1.
    pub volume: f32,
    pub kind: SourceKind,
    pub music_dir: PathBuf,
    /// Shuffle for the folder (Spotify's comes with the play command).
    pub shuffle: bool,
}

/// What the radio asks of the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// The radio's station was entered: resume, or (the first time) open `source` and play it.
    Play { source: Source, shuffle: bool },
    /// The station was left.
    Pause,
    Next,
    Previous,
    /// The game ends: pause, put the volume back, end the thread.
    Shutdown,
}

static SENDER: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();
static DONE: Mutex<Option<Receiver<()>>> = Mutex::new(None);
/// The duck the radio asks for, as f32 bits (1: none).
static DUCK: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Asks for the app's volume to be lowered to `gain` (0 to 1; 1 is none): a character speaks,
/// the phone rings. Smoothed by the thread.
pub(crate) fn set_duck(gain: f32) {
    DUCK.store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

fn duck() -> f32 {
    f32::from_bits(DUCK.load(Ordering::Relaxed))
}

/// Starts the controller's thread (once). Without it [`send`] does nothing.
pub(crate) fn start(settings: Settings) {
    SENDER.get_or_init(|| {
        let (tx, rx) = channel();
        let (done_tx, done_rx) = channel();
        *DONE.lock().unwrap_or_else(PoisonError::into_inner) = Some(done_rx);
        let spawned = std::thread::Builder::new().name("spotify radio".to_owned()).spawn(move || {
            larp_tracy::thread_name("spotify radio");
            crate::modules::placement::background_thread();
            run(rx, settings);
            let _ = done_tx.send(());
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "spotify radio: its thread did not start");
        }
        Mutex::new(tx)
    });
}

/// The game ends: the app is paused if the station played, its volume is put back; waits for
/// that (half a second at most). Safe to call more than once.
pub(crate) fn stop() {
    if SENDER.get().is_none() {
        return;
    }
    send(Command::Shutdown);
    if let Some(done) = DONE.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = done.recv_timeout(Duration::from_millis(700));
    }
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
        Command::Pause | Command::Shutdown => Step::Pause,
        Command::Next => Step::Next,
        Command::Previous => Step::Previous,
    }
}

/// What the volume does as time passes, apart from the app and the clock: the fade, the duck,
/// and when the app is paused (once it is quiet).
#[derive(Debug)]
pub(crate) struct Control {
    base: f32,
    /// The station is wanted now (fading in, or in).
    want: bool,
    /// The app plays because of the station, until it has faded out and been paused.
    active: bool,
    fader: Fader,
    duck: Smoother,
    last: Option<f32>,
}

/// What [`Control`] asks of the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act {
    Volume(f32),
    /// It is quiet: pause the app, then put its volume back.
    PauseApp,
}

/// A step longer than this (the thread waited for the app to start) is taken as this long: the
/// fade starts from where it is, it does not jump.
const LONGEST_STEP: Duration = Duration::from_millis(100);

impl Control {
    pub(crate) fn new(base: f32) -> Self {
        Control { base: base.clamp(0.0, 1.0), want: false, active: false, fader: Fader::default(), duck: Smoother::default(), last: None }
    }

    pub(crate) fn active(&self) -> bool {
        self.active
    }

    /// The station starts (`on`) or ends. Starting from silence the volume is set to 0 first,
    /// before the app is told to play.
    pub(crate) fn want(&mut self, on: bool) -> Option<Act> {
        self.want = on;
        if on && !self.active {
            self.active = true;
            self.fader.set(0.0);
            self.duck = Smoother::default();
            self.last = Some(0.0);
            return Some(Act::Volume(0.0));
        }
        None
    }

    /// Time passes by `dt`; `duck` is the gain asked for (1: none).
    pub(crate) fn tick(&mut self, dt: Duration, duck: f32) -> Vec<Act> {
        if !self.active {
            return Vec::new();
        }
        let dt = dt.min(LONGEST_STEP);
        let level = self.fader.step(dt, self.want);
        let gain = self.duck.step(dt, if self.want { duck } else { 1.0 });
        let v = volume(self.base, level, gain);
        let mut acts = Vec::new();
        if self.last.is_none_or(|l| (l - v).abs() >= 0.004 || (v == 0.0 && l != 0.0)) {
            self.last = Some(v);
            acts.push(Act::Volume(v));
        }
        if !self.want && level <= 0.0 {
            self.active = false;
            self.last = None;
            acts.push(Act::PauseApp);
        }
        acts
    }
}

fn run(rx: Receiver<Command>, settings: Settings) {
    let mut memory = Session::default();
    let mut control = Control::new(settings.volume);
    #[cfg(windows)]
    let mut be = backends::Backends::new(settings);
    #[cfg(not(windows))]
    let _ = settings;
    let mut last = Instant::now();
    loop {
        let wait = if control.active() { Duration::from_millis(40) } else { Duration::from_millis(1000) };
        let command = match rx.recv_timeout(wait) {
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
        };
        if let Some(command) = command {
            // The pause waits for the fade; the others are done now, a play after the volume
            // is at 0.
            let step = match &command {
                Command::Pause => {
                    control.want(false);
                    None
                }
                Command::Play { .. } => {
                    #[cfg(windows)]
                    if !control.active() {
                        be.choose();
                    }
                    #[cfg(windows)]
                    if let Some(Act::Volume(v)) = control.want(true) {
                        be.set_volume(v);
                    }
                    #[cfg(not(windows))]
                    control.want(true);
                    Some(plan(&mut memory, command))
                }
                // The music is not playing (the list is open, the radio is off): the skip is for
                // when it is back. Spotify may start to play on a skip: at 0 volume, and paused again.
                Command::Next | Command::Previous if !control.active() => {
                    #[cfg(windows)]
                    be.skip_quietly(matches!(command, Command::Next));
                    None
                }
                _ => Some(plan(&mut memory, command)),
            };
            #[cfg(windows)]
            if let Some(step) = step {
                be.apply(&step);
            }
            #[cfg(not(windows))]
            let _ = step;
        }
        let now = Instant::now();
        let dt = now.saturating_duration_since(last);
        last = now;
        for act in control.tick(dt, duck()) {
            match act {
                #[cfg(windows)]
                Act::Volume(v) => be.set_volume(v),
                #[cfg(windows)]
                Act::PauseApp => be.pause_and_restore(),
                #[cfg(not(windows))]
                _ => {}
            }
        }
    }
    #[cfg(windows)]
    be.stop(control.active());
}

/// The two ways of playing, behind one set of calls.
#[cfg(windows)]
mod backends {
    use super::{Settings, SourceKind, Step, os};
    use crate::radio::folder;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Active {
        Spotify,
        Folder,
    }

    pub(super) struct Backends {
        app: os::App,
        folder: Option<folder::Player>,
        settings: Settings,
        active: Active,
        folder_tried: bool,
    }

    impl Backends {
        pub(super) fn new(settings: Settings) -> Self {
            Backends { app: os::App::new(), folder: None, settings, active: Active::Spotify, folder_tried: false }
        }

        /// The folder's player, started on first use; `None` when the folder has no music.
        fn folder(&mut self) -> Option<&folder::Player> {
            if self.folder.is_none() && !self.folder_tried {
                self.folder_tried = true;
                let files = folder::scan(&self.settings.music_dir);
                if files.is_empty() {
                    tracing::warn!(dir = %self.settings.music_dir.display(), "music radio: no music files in the folder (mp3, flac, ogg, wav, m4a)");
                } else {
                    tracing::info!(dir = %self.settings.music_dir.display(), files = files.len(), "music radio: folder read");
                    self.folder = Some(folder::Player::start(files, self.settings.shuffle));
                }
            }
            self.folder.as_ref()
        }

        /// Picks where the music comes from, as the music starts.
        pub(super) fn choose(&mut self) {
            self.active = match self.settings.kind {
                SourceKind::Spotify => Active::Spotify,
                SourceKind::Folder => Active::Folder,
                SourceKind::Auto => {
                    if self.app.available() {
                        Active::Spotify
                    } else if self.folder().is_some() {
                        Active::Folder
                    } else {
                        Active::Spotify
                    }
                }
            };
            tracing::info!(source = if self.active == Active::Spotify { "spotify" } else { "folder" }, "radio music: playing from");
        }

        pub(super) fn set_volume(&mut self, volume: f32) {
            match self.active {
                Active::Spotify => self.app.set_volume(volume),
                Active::Folder => {
                    if let Some(p) = self.folder() {
                        p.set_gain(volume);
                    }
                }
            }
        }

        pub(super) fn apply(&mut self, step: &Step) {
            match self.active {
                Active::Spotify => self.app.apply(step),
                Active::Folder => {
                    if let Some(p) = self.folder() {
                        match step {
                            Step::Open { .. } | Step::Resume => p.play(),
                            Step::Pause => p.pause(),
                            Step::Next => p.next(),
                            Step::Previous => p.previous(),
                        }
                    }
                }
            }
        }

        /// The fade is over: pause (and give Spotify's volume back).
        pub(super) fn pause_and_restore(&mut self) {
            match self.active {
                Active::Spotify => self.app.pause_and_restore(),
                Active::Folder => {
                    if let Some(p) = self.folder() {
                        p.pause();
                    }
                }
            }
        }

        pub(super) fn skip_quietly(&mut self, next: bool) {
            match self.active {
                Active::Spotify => self.app.skip_quietly(next),
                Active::Folder => {
                    if let Some(p) = self.folder() {
                        if next { p.next() } else { p.previous() }
                    }
                }
            }
        }

        /// The game ends.
        pub(super) fn stop(&mut self, playing: bool) {
            self.app.stop(playing && self.active == Active::Spotify);
            if let Some(p) = &self.folder {
                p.stop();
            }
        }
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

    /// Whether a process is called `Spotify.exe`.
    fn spotify_process_running() -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
        // SAFETY: a snapshot of the processes, read entry by entry and closed.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot.is_null() || snapshot as isize == -1 {
                return false;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut found = false;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case("spotify.exe") {
                    found = true;
                    break;
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            found
        }
    }

    pub(super) struct App {
        mixer: crate::radio::volume::Mixer,
        manager: Option<Manager>,
        /// Whether a pause was asked while the app played, to resume only what we paused.
        we_paused_with_keys: bool,
        playing_by_keys: bool,
    }

    impl App {
        pub(super) fn new() -> Self {
            // SAFETY: a thread of ours, once.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self { mixer: crate::radio::volume::Mixer::new(), manager: None, we_paused_with_keys: false, playing_by_keys: false }
        }

        /// Whether the desktop app runs: it shows a media session, or a process of its name.
        pub(super) fn available(&mut self) -> bool {
            self.session().is_some() || spotify_process_running()
        }

        /// The app's volume in Windows' mixer (nothing before it has an audio session).
        pub(super) fn set_volume(&mut self, volume: f32) {
            self.mixer.set(volume);
        }

        /// The fade is over: pause the app, then give its volume back (it is silent now).
        pub(super) fn pause_and_restore(&mut self) {
            self.pause();
            self.mixer.restore();
        }

        /// A track skip while the app is paused: its volume held at 0 while it skips, paused again
        /// if the skip made it play, the volume put back.
        pub(super) fn skip_quietly(&mut self, next: bool) {
            self.mixer.set(0.0);
            self.skip(next);
            std::thread::sleep(Duration::from_millis(200));
            if self.session().is_some_and(|s| Self::status(&s) == Some(Status::Playing)) {
                self.pause();
            }
            self.mixer.restore();
        }

        /// The game ends: pause if the station played, put the volume back.
        pub(super) fn stop(&mut self, playing: bool) {
            if playing {
                self.pause();
            }
            self.mixer.restore();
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
                // The app's audio session shows when it starts to sound: keep it at 0 from
                // then on, the fade brings it up.
                self.mixer.set(0.0);
                if let Some(s) = self.session() {
                    break Some(s);
                }
                if Instant::now() >= until {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            let Some(session) = session else {
                tracing::warn!("spotify radio: no Spotify media session after opening the link; the media keys will do");
                self.keys(VK_MEDIA_PLAY_PAUSE, true);
                return;
            };
            // The `:play` verb may have started it; if it did not, play.
            let settle = Instant::now() + PLAY_WAIT;
            while Instant::now() < settle && Self::status(&session) != Some(Status::Playing) {
                self.mixer.set(0.0);
                std::thread::sleep(Duration::from_millis(100));
            }
            self.mixer.set(0.0);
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

    const TICK: Duration = Duration::from_millis(40);

    fn volumes(acts: &[Act]) -> Vec<f32> {
        acts.iter().filter_map(|a| if let Act::Volume(v) = a { Some(*v) } else { None }).collect()
    }

    #[test]
    fn the_station_starts_quiet_fades_in_to_the_volume_asked_for_and_stays() {
        let mut c = Control::new(0.8);
        assert!(c.tick(TICK, 1.0).is_empty(), "nothing before the station");
        assert_eq!(c.want(true), Some(Act::Volume(0.0)), "the app is set to 0 before it plays");
        let mut seen = Vec::new();
        for _ in 0..40 {
            seen.extend(volumes(&c.tick(TICK, 1.0)));
        }
        assert!(seen.windows(2).all(|w| w[1] >= w[0]), "it only rises: {seen:?}");
        assert!(seen[0] < 0.1 && (seen.last().unwrap() - 0.8).abs() < 1e-6, "{seen:?}");
        // Steady: no more orders.
        assert!(c.tick(TICK, 1.0).is_empty());
        assert!(c.want(true).is_none(), "already in");
    }

    #[test]
    fn the_station_fades_out_then_pauses_once_and_hands_the_volume_back() {
        let mut c = Control::new(0.8);
        c.want(true);
        for _ in 0..40 {
            c.tick(TICK, 1.0);
        }
        assert_eq!(c.want(false), None);
        let mut all = Vec::new();
        for _ in 0..30 {
            all.extend(c.tick(TICK, 1.0));
        }
        let pauses = all.iter().filter(|a| **a == Act::PauseApp).count();
        assert_eq!(pauses, 1);
        assert_eq!(all.last(), Some(&Act::PauseApp), "the pause comes with the volume at 0");
        assert_eq!(volumes(&all).last().copied(), Some(0.0));
        assert!(!c.active());
        assert!(c.tick(TICK, 1.0).is_empty());
        // A new start begins at 0 again.
        assert_eq!(c.want(true), Some(Act::Volume(0.0)));
    }

    #[test]
    fn leaving_and_coming_back_during_the_fade_turns_from_where_it_is() {
        let mut c = Control::new(1.0);
        c.want(true);
        for _ in 0..40 {
            c.tick(TICK, 1.0);
        }
        c.want(false);
        let mid = volumes(&c.tick(TICK, 1.0).iter().chain(c.tick(TICK, 1.0).iter()).copied().collect::<Vec<_>>());
        assert!(mid.last().unwrap() < &1.0);
        assert_eq!(c.want(true), None, "the app is still playing: no new start");
        let up = volumes(&c.tick(TICK, 1.0));
        assert!(up[0] > *mid.last().unwrap());
        assert!(c.active());
    }

    #[test]
    fn a_duck_lowers_the_volume_and_a_long_wait_does_not_jump_the_fade() {
        let mut c = Control::new(1.0);
        c.want(true);
        // The thread waited 20 s for the app to start: the fade starts, it does not jump.
        let first = volumes(&c.tick(Duration::from_secs(20), 1.0));
        assert!(first[0] < 0.2, "{first:?}");
        for _ in 0..40 {
            c.tick(TICK, 1.0);
        }
        let mut last = 1.0;
        for _ in 0..20 {
            if let Some(v) = volumes(&c.tick(TICK, 0.25)).last() {
                last = *v;
            }
        }
        assert!((last - 0.25).abs() < 0.01, "{last}");
    }
}
