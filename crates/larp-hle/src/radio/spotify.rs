//! The thread that plays the radio's music: the desktop Spotify app as a remote (no web API, no
//! account, no overlay: Windows' own media controls, SMTC, find the app's session by its app id
//! and send it play, pause, next, previous and shuffle; the media keys are the fallback when no
//! session is found), or the player's own music folder (`folder.rs`). Which one: `LARP_RADIO_SOURCE`
//! (`auto`: Spotify when it runs, else the folder).
//!
//! Everything blocking (WinRT calls, waiting for the app to start) runs on one thread of ours,
//! fed by a channel: [`send`] never waits and is safe to call from any thread of the title's.
//! That thread never turns the volume: the fades, the follow of the game's radio and the app's
//! volume in Windows' mixer are the volume thread's (`drive.rs`), which tells this one when a
//! fade out is over so that the app is paused only then. The app already open is driven through
//! the media controls only, never with a link (it would come to the front); not open, it is
//! started with its link and the game's window gets the focus back.
//!
//! What is checked and what is not (see `docs/environment-variables.md`):
//! - the URI conversion, the commands' plan and the fades are unit-tested;
//! - the SMTC calls are the documented API; that Spotify's session answers shuffle requests, and
//!   that the `:play` form of a URI starts the playback of a playlist (forum reports say it does
//!   for albums and tracks and not always for playlists), are NOT verified. After opening the
//!   URI the thread therefore checks the session's playback state and sends play when it is not
//!   playing.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::path::PathBuf;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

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
    /// `LARP_RADIO_TITLE`: the track's name is shown when it changes.
    pub title: bool,
    /// `LARP_RADIO_MUSIC_INGAME`: the folder's music is mixed into the game's radio group.
    pub ingame: bool,
}

/// What the radio asks of the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// The radio's station was entered: resume, or (the first time) open `source` and play it.
    /// `why` is the reason the probe tells ("enter vehicle", "resume after focus"...).
    Play { source: Source, shuffle: bool, why: &'static str },
    /// The station was left: fade out, then pause.
    Pause,
    /// The mode is off: fade out and pause if it plays, then put the app's volume back.
    Release,
    Next,
    Previous,
    /// From the volume thread: the fade out is over.
    FadedOut,
    /// The game ends: pause, put the volume back, end the thread.
    Shutdown,
}

static SENDER: OnceLock<Mutex<Sender<Command>>> = OnceLock::new();
static DONE: Mutex<Option<Receiver<()>>> = Mutex::new(None);

/// Starts the controller's thread and the volume thread (once). Without it [`send`] does nothing.
pub(crate) fn start(settings: Settings) {
    SENDER.get_or_init(|| {
        let (tx, rx) = channel();
        let (done_tx, done_rx) = channel();
        *DONE.lock().unwrap_or_else(PoisonError::into_inner) = Some(done_rx);
        let faded = tx.clone();
        super::drive::start(settings.volume, move || {
            let _ = faded.send(Command::FadedOut);
        });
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
/// that (a second at most). Safe to call more than once.
pub(crate) fn stop() {
    if SENDER.get().is_none() {
        return;
    }
    send(Command::Shutdown);
    if let Some(done) = DONE.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = done.recv_timeout(Duration::from_millis(1000));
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
    /// Open this URI in the app (when it is not open yet), then make sure it plays and set the shuffle.
    Open { uri: String, shuffle: bool },
    /// Resume what the app has.
    Resume,
    Pause,
    Next,
    Previous,
}

fn plan(memory: &mut Session, command: Command) -> Step {
    match command {
        Command::Play { source, shuffle, .. } => {
            if memory.opened.as_ref() == Some(&source) {
                Step::Resume
            } else {
                let uri = source.play_uri();
                memory.opened = Some(source);
                Step::Open { uri, shuffle }
            }
        }
        Command::Pause | Command::Release | Command::FadedOut | Command::Shutdown => Step::Pause,
        Command::Next => Step::Next,
        Command::Previous => Step::Previous,
    }
}

/// The controller's thread: the media controls, the app's start, the pauses. It blocks on its
/// channel (no timer: nothing runs while nothing is asked) and may wait for the app as long as it
/// needs: the volume is the other thread's (`drive.rs`).
fn run(rx: Receiver<Command>, settings: Settings) {
    let mut memory = Session::default();
    let mut rec = super::reconcile::Reconciler::new(std::time::Instant::now());
    // The track's name shown when it changes (`LARP_RADIO_TITLE`).
    let title_wanted = settings.title;
    let mut announcer = super::title::Announcer::default();
    // The mode is off: put the app's volume back once the music has faded out.
    let mut release = false;
    #[cfg(windows)]
    let mut be = backends::Backends::new(settings);
    #[cfg(not(windows))]
    let _ = settings;
    loop {
        // Nothing to watch: wait for a command. Else wake up for the next look at the player.
        // While the music is wanted the track is looked at every so often, whatever the
        // reconciliation has to watch.
        let watching = title_wanted && super::drive::wanted();
        let received = match (rec.due(std::time::Instant::now()), watching) {
            (None, false) => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            (None, true) => rx.recv_timeout(super::title::EVERY),
            (Some(wait), true) => rx.recv_timeout(wait.min(super::title::EVERY)),
            (Some(wait), false) => rx.recv_timeout(wait),
        };
        let command = match received {
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // The reconciliation: ask again what the player did not do (a lost play, a skip
                // that left the app paused), on this thread, never on the title's.
                #[cfg(windows)]
                {
                    let now = std::time::Instant::now();
                    match rec.step(now, be.is_playing()) {
                        Some(super::reconcile::Action::Play(why)) => {
                            tracing::info!(why, "radio music: the player does not play, asking it to ({why})");
                            be.apply(&Step::Resume);
                        }
                        Some(super::reconcile::Action::Pause(why)) => {
                            tracing::info!(why, "radio music: the player plays, asking it to pause ({why})");
                            be.pause();
                        }
                        None => {}
                    }
                }
                #[cfg(not(windows))]
                let _ = rec.step(std::time::Instant::now(), None);
                #[cfg(windows)]
                if watching && let Some(text) = announcer.step(be.title()) {
                    tracing::info!(title = %text, "radio music: a new track");
                    super::announce_title(&text);
                }
                continue;
            }
            Ok(command) => command,
        };
        let now = std::time::Instant::now();
        match &command {
            Command::Play { why, .. } => rec.set(now, super::reconcile::Want::Play, why),
            Command::Pause | Command::Release => rec.set(now, super::reconcile::Want::Fading, "fading out"),
            Command::FadedOut if !super::drive::wanted() => rec.set(now, super::reconcile::Want::Pause, "paused"),
            _ => {}
        }
        match command {
            Command::Play { .. } => {
                release = false;
                if super::drive::active() {
                    // Back on the station during a fade out: it rises from where it is.
                    super::drive::want(true);
                } else {
                    #[cfg(windows)]
                    be.choose();
                    // The volume is 0 before the app is told to play.
                    super::drive::begin();
                }
                let step = plan(&mut memory, command);
                #[cfg(windows)]
                be.apply(&step);
                #[cfg(not(windows))]
                let _ = step;
            }
            Command::Pause => super::drive::end(),
            Command::Release => {
                if super::drive::active() {
                    release = true;
                    super::drive::end();
                } else {
                    super::drive::restore();
                }
            }
            Command::FadedOut => {
                // Stale when the music was wanted again meanwhile.
                if !super::drive::wanted() {
                    #[cfg(windows)]
                    be.pause();
                    if release {
                        release = false;
                        super::drive::restore();
                    }
                }
            }
            Command::Next | Command::Previous if !super::drive::active() => {
                // The music is not playing (the list is open, the radio is off): the skip is for
                // when it is back. The app may start to play on a skip: at 0 volume, then the
                // fade-out message that follows pauses it again.
                super::drive::silence();
                #[cfg(windows)]
                be.skip_quietly(matches!(command, Command::Next));
            }
            Command::Next | Command::Previous => {
                let step = plan(&mut memory, command);
                #[cfg(windows)]
                be.apply(&step);
                #[cfg(not(windows))]
                let _ = step;
                rec.skipped(std::time::Instant::now());
            }
            Command::Shutdown => break,
        }
    }
    #[cfg(windows)]
    be.stop();
    #[cfg(not(windows))]
    super::drive::shutdown();
}

/// The two ways of playing, behind one set of calls.
#[cfg(windows)]
mod backends {
    use super::{Settings, SourceKind, Step, os};
    use crate::radio::{drive, folder};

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
                    self.folder = Some(folder::Player::start(files, self.settings.shuffle, self.settings.ingame));
                }
            }
            self.folder.as_ref()
        }

        /// Picks where the music comes from, as the music starts, and tells the volume thread.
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
            let gain = if self.active == Active::Folder { self.folder().map(folder::Player::gain_handle) } else { None };
            drive::set_sink(gain);
            crate::radio::cabin::set_folder_active(self.active == Active::Folder);
            tracing::info!(source = if self.active == Active::Spotify { "spotify" } else { "folder" }, "radio music: playing from");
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

        /// What the player really does, for the reconciliation: Spotify's media session, or the
        /// folder player's own state; `None` when it cannot be read (no session).
        pub(super) fn is_playing(&mut self) -> Option<bool> {
            match self.active {
                Active::Spotify => self.app.is_playing(),
                Active::Folder => self.folder().map(folder::Player::is_playing),
            }
        }

        /// The fade is over: pause.
        pub(super) fn pause(&mut self) {
            match self.active {
                Active::Spotify => self.app.pause(),
                Active::Folder => {
                    if let Some(p) = self.folder() {
                        p.pause();
                    }
                }
            }
        }

        /// What is playing: "Artist — Title" from Spotify's media session, or the folder player's
        /// track (its tags, else its file's name); `None` when it cannot be read.
        pub(super) fn title(&mut self) -> Option<String> {
            match self.active {
                Active::Spotify => self.app.title(),
                Active::Folder => self.folder.as_ref().and_then(folder::Player::now_playing),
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

        /// The game ends: the volume goes to 0, the app is paused, then its volume is put back.
        pub(super) fn stop(&mut self) {
            if drive::active() && self.active == Active::Spotify {
                drive::silence();
                self.app.pause();
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            drive::shutdown();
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
    use windows_sys::Win32::Foundation::{CloseHandle, HWND};
    use windows_sys::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MEDIA_NEXT_TRACK,
        VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SW_SHOWMINNOACTIVE, SetForegroundWindow, ShowWindow};

    /// How long after starting the app it gets to show its session (a cold start of the desktop
    /// app takes several seconds).
    const SESSION_WAIT: Duration = Duration::from_secs(20);
    /// How long after the session shows the app gets to start the playback by itself.
    const PLAY_WAIT: Duration = Duration::from_millis(2500);
    /// How long after its session shows the app may still raise its window.
    const FOCUS_WATCH: Duration = Duration::from_millis(3000);

    /// Whether a process is called `Spotify.exe`.
    fn spotify_process_running() -> bool {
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

    /// Whether the program a process runs is `Spotify.exe`.
    fn is_spotify_process(pid: u32) -> bool {
        // SAFETY: a process handle opened for its name only, closed after.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut buf = [0u16; 520];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) != 0;
            CloseHandle(handle);
            ok && String::from_utf16_lossy(&buf[..(size as usize).min(buf.len())]).to_ascii_lowercase().ends_with("spotify.exe")
        }
    }

    /// The window in front, when it is one of ours (the game's): the one to give the focus back to.
    fn our_foreground() -> Option<HWND> {
        // SAFETY: plain window queries.
        unsafe {
            let front = GetForegroundWindow();
            if front.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(front, &mut pid);
            (pid == GetCurrentProcessId()).then_some(front)
        }
    }

    /// The app raised its window above the game's: it is minimised without being activated, and
    /// the game's window is put back in front. Only when the window in front is Spotify's: if the
    /// player went to something else, that is left alone.
    fn give_focus_back(game: HWND) {
        // SAFETY: plain window calls on handles read just now; the input of the two threads is
        // joined for the one call and separated again.
        unsafe {
            let front = GetForegroundWindow();
            if front.is_null() || front == game || IsWindow(game) == 0 {
                return;
            }
            let mut pid = 0u32;
            let front_thread = GetWindowThreadProcessId(front, &mut pid);
            if !is_spotify_process(pid) {
                return;
            }
            ShowWindow(front, SW_SHOWMINNOACTIVE);
            let me = GetCurrentThreadId();
            let attached = front_thread != 0 && front_thread != me && AttachThreadInput(me, front_thread, 1) != 0;
            let back = SetForegroundWindow(game) != 0;
            if attached {
                AttachThreadInput(me, front_thread, 0);
            }
            tracing::info!(back, "spotify radio: the app raised its window; it is minimised and the game's window is put back in front");
        }
    }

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

        /// Whether the desktop app runs: it shows a media session, or a process of its name.
        pub(super) fn available(&mut self) -> bool {
            self.session().is_some() || spotify_process_running()
        }

        /// A track skip while the app is paused (its volume is 0, see `drive::silence`): paused
        /// again if the skip made it play.
        pub(super) fn skip_quietly(&mut self, next: bool) {
            self.skip(next);
            std::thread::sleep(Duration::from_millis(200));
            if self.session().is_some_and(|s| Self::status(&s) == Some(Status::Playing)) {
                self.pause();
            }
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

        /// Whether the app's media session says it plays (`None`: no session).
        pub(super) fn is_playing(&mut self) -> Option<bool> {
            self.session().and_then(|s| Self::status(&s)).map(|st| st == Status::Playing)
        }

        /// The track the app's session says it plays: "Artist — Title".
        pub(super) fn title(&mut self) -> Option<String> {
            let session = self.session()?;
            let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let (artist, title) = (props.Artist().ok()?.to_string(), props.Title().ok()?.to_string());
            crate::radio::title::display(Some(&artist), Some(&title), None)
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

        /// The first start of the music this run. The app already open is driven through the
        /// media controls only: no link is ever opened then, so it does not come to the front.
        /// Not open, it is started with its link (minimised, not activated) and the game's window
        /// is given the focus back should the app raise its own.
        fn open(&mut self, uri: &str, shuffle: bool) {
            let game = our_foreground();
            let mut session = self.session();
            let mut launched = false;
            if session.is_none() && spotify_process_running() {
                // Open but with no media session yet (it has not played): the play key, no link.
                tracing::info!("spotify radio: the app is open and has no media session yet: the play key starts it");
                self.keys(VK_MEDIA_PLAY_PAUSE, true);
            } else if session.is_none() {
                if crate::no_shell() {
                    tracing::info!(uri, "spotify radio: the link is not opened (no external program allowed here)");
                    return;
                }
                // SAFETY: plain strings; the shell opens the `spotify:` link with the app, shown
                // minimised and not activated (the app may raise its own window anyway: handled below).
                let r = unsafe {
                    ShellExecuteW(None, w!("open"), &HSTRING::from(uri), None, None, windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(7))
                };
                if (r.0 as isize) <= 32 {
                    tracing::warn!(uri, code = r.0 as isize, "spotify radio: the link did not open (is Spotify installed?)");
                    return;
                }
                tracing::info!(uri, "spotify radio: the app was not open: started with its link");
                launched = true;
            } else {
                tracing::info!("spotify radio: the app is open: driven through the media controls only");
            }
            let until = Instant::now() + SESSION_WAIT;
            while session.is_none() {
                if let Some(g) = game {
                    give_focus_back(g);
                }
                session = self.session();
                if session.is_some() {
                    break;
                }
                if Instant::now() >= until {
                    tracing::warn!("spotify radio: no Spotify media session; the media keys will do");
                    self.keys(VK_MEDIA_PLAY_PAUSE, true);
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let Some(session) = session else { return };
            // After a start with the link, its `:play` verb may have started the playback: it is
            // given a moment; if it did not, play. The app already open is asked at once.
            let settle = Instant::now() + if launched { PLAY_WAIT } else { Duration::ZERO };
            while Instant::now() < settle && Self::status(&session) != Some(Status::Playing) {
                std::thread::sleep(Duration::from_millis(100));
            }
            if Self::status(&session) != Some(Status::Playing) {
                tracing::info!("spotify radio: the app did not start the playback, asking to play");
                let _ = session.TryPlayAsync().and_then(|op| op.join());
            }
            if let Some(g) = game {
                // The window may come up a moment after the session.
                let watch = Instant::now() + FOCUS_WATCH;
                while Instant::now() < watch {
                    give_focus_back(g);
                    std::thread::sleep(Duration::from_millis(150));
                }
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

        pub(super) fn pause(&mut self) {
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
            // (No key is sent to the system from a test.)
            if crate::no_shell() {
                return;
            }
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
        let play = |source: &Source| Command::Play { source: source.clone(), shuffle: true, why: "test" };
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
