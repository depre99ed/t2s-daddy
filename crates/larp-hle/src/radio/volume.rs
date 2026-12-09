//! The desktop Spotify app's volume in Windows' mixer (its audio session, `ISimpleAudioVolume`):
//! the one knob the music turns to sound like the game's radio (fades, the follow of the game's
//! radio level, the volume asked for), from the volume thread (`drive.rs`). Nothing of Spotify's sound passes through us.
//!
//! The volume is put back as it was when the game ends, by the runner itself and, should it die
//! without a word (a crash, a kill), by a helper process: the runner starts itself again with
//! `--radio-restore <pid> <volume>`, which waits for the runner to end and sets the volume. The
//! helper is the same executable and touches nothing else.

use std::time::Duration;

/// The command line of the helper: `--radio-restore <runner's pid> <volume as f32 bits>`.
pub(crate) const HELPER_ARG: &str = "--radio-restore";

/// `(pid, volume)` from a helper's command line (`args[0]` is the program).
pub(crate) fn parse_helper(args: &[String]) -> Option<(u32, f32)> {
    if args.get(1).map(String::as_str) != Some(HELPER_ARG) || args.len() != 4 {
        return None;
    }
    let pid = args[2].parse().ok()?;
    let volume = f32::from_bits(args[3].parse().ok()?);
    (volume.is_finite() && (0.0..=1.0).contains(&volume)).then_some((pid, volume))
}

/// The helper's arguments for `volume`.
fn helper_args(pid: u32, volume: f32) -> [String; 3] {
    [HELPER_ARG.to_owned(), pid.to_string(), volume.to_bits().to_string()]
}

/// How often the app's sessions are listed again (the app may have been restarted).
const REFIND: Duration = Duration::from_secs(3);

#[cfg(windows)]
pub(crate) use os::{Mixer, run_helper};

#[cfg(not(windows))]
pub(crate) struct Mixer;
#[cfg(not(windows))]
impl Mixer {
    pub(crate) fn new() -> Self {
        Mixer
    }
    pub(crate) fn set(&mut self, _volume: f32) -> bool {
        true
    }
    pub(crate) fn refresh(&mut self) {}
    pub(crate) fn restore(&mut self) {}
}
#[cfg(not(windows))]
pub(crate) fn run_helper(_pid: u32, _volume: f32) {}

#[cfg(windows)]
mod os {
    use std::os::windows::process::CommandExt;
    use std::time::Instant;

    use windows::Win32::Media::Audio::{
        IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::core::Interface;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{INFINITE, OpenProcess, WaitForSingleObject};

    use super::{REFIND, helper_args};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    /// Whether a session identifier (it holds the path of the program) is the desktop app's.
    pub(super) fn is_spotify(identifier: &str) -> bool {
        identifier.to_ascii_lowercase().contains("spotify.exe")
    }

    /// Every audio session of the default output that belongs to the Spotify app.
    fn sessions() -> Option<Vec<ISimpleAudioVolume>> {
        // SAFETY: plain COM calls on interfaces we hold; the identifier is freed once read.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
            let list = manager.GetSessionEnumerator().ok()?;
            let count = list.GetCount().ok()?;
            let mut found = Vec::new();
            for i in 0..count {
                let Ok(control) = list.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                let Ok(id) = control2.GetSessionIdentifier() else { continue };
                let text = id.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id.0 as *const _));
                if is_spotify(&text)
                    && let Ok(volume) = control.cast::<ISimpleAudioVolume>()
                {
                    found.push(volume);
                }
            }
            Some(found)
        }
    }

    /// The Spotify app's session volume, on one thread (COM, multithreaded).
    pub(crate) struct Mixer {
        volumes: Vec<ISimpleAudioVolume>,
        found_at: Option<Instant>,
        /// The volume the app had when we first touched it.
        original: Option<f32>,
        helper_started: bool,
    }

    impl Mixer {
        pub(crate) fn new() -> Self {
            // SAFETY: a thread of ours, once.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Mixer { volumes: Vec::new(), found_at: None, original: None, helper_started: false }
        }

        /// Lists the sessions again, at most every 100 ms while none is known (the app makes its
        /// audio session when it starts to play). Never while one is known: that is
        /// [`Mixer::refresh`]'s, off the fade.
        fn find(&mut self) {
            if !self.volumes.is_empty() || self.found_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(100)) {
                return;
            }
            self.list();
        }

        fn list(&mut self) {
            self.found_at = Some(Instant::now());
            if let Some(found) = sessions() {
                self.volumes = found;
            }
        }

        /// Lists the sessions again (the app may have made more since), when the last look is
        /// old enough. For a quiet moment, not for the middle of a fade: listing takes a few
        /// milliseconds.
        pub(crate) fn refresh(&mut self) {
            if self.found_at.is_none_or(|t| t.elapsed() >= REFIND) {
                self.list();
            }
        }

        /// Sets the app's volume (0 to 1). The first time, the volume it had is kept and the
        /// helper that puts it back should we die is started. `false` while the app has no
        /// audio session (it makes one when it starts to play): nothing was set.
        pub(crate) fn set(&mut self, volume: f32) -> bool {
            self.find();
            if self.volumes.is_empty() {
                return false;
            }
            if self.original.is_none() {
                // SAFETY: a live session's volume.
                self.original = unsafe { self.volumes[0].GetMasterVolume().ok() };
                if let Some(original) = self.original {
                    tracing::info!(original, "spotify radio: the app's volume is {:.0} %, kept to be put back", original * 100.0);
                    self.start_helper(original);
                }
            }
            let mut broken = false;
            for v in &self.volumes {
                // SAFETY: a live session's volume; no event context.
                if unsafe { v.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null()) }.is_err() {
                    broken = true;
                }
            }
            if broken {
                // The session is gone (the app was restarted): list again next time.
                self.volumes.clear();
                self.found_at = None;
                return false;
            }
            true
        }

        /// Puts the volume back as it was (when we touched it at all).
        pub(crate) fn restore(&mut self) {
            if let Some(original) = self.original.take() {
                self.list();
                self.set_raw(original);
            }
        }

        fn set_raw(&mut self, volume: f32) {
            for v in &self.volumes {
                // SAFETY: a live session's volume; no event context.
                let _ = unsafe { v.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null()) };
            }
        }

        fn start_helper(&mut self, original: f32) {
            if self.helper_started {
                return;
            }
            self.helper_started = true;
            if crate::no_shell() {
                return;
            }
            let Ok(exe) = std::env::current_exe() else { return };
            let args = helper_args(std::process::id(), original);
            // Outside the runner's job when it may (a launcher that ends the whole tree would end
            // the helper too), else as it is.
            for flags in [CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW] {
                match std::process::Command::new(&exe)
                    .args(&args)
                    .creation_flags(flags)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    Ok(_) => {
                        tracing::info!("spotify radio: the volume helper is watching this process");
                        return;
                    }
                    Err(e) => tracing::debug!(flags, %e, "spotify radio: the volume helper did not start"),
                }
            }
            tracing::warn!("spotify radio: no volume helper: after a crash the app's volume stays where it was (Windows' mixer puts it back)");
        }
    }

    /// The helper: waits for the runner `pid` to end, then sets the app's volume to `volume`.
    pub(crate) fn run_helper(pid: u32, volume: f32) {
        // SAFETY: a process handle for waiting, closed after.
        unsafe {
            let handle = OpenProcess(SYNCHRONIZE, 0, pid);
            if !handle.is_null() {
                WaitForSingleObject(handle, INFINITE);
                CloseHandle(handle);
            }
        }
        let mut mixer = Mixer::new();
        // The app may have been closed and opened again meanwhile: look until the session shows
        // or a few seconds have passed.
        let until = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            mixer.list();
            if !mixer.volumes.is_empty() {
                mixer.set_raw(volume);
                return;
            }
            if Instant::now() >= until {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }

    /// Every audio session of the default output, as its identifier says, and whether it is the
    /// app's; `None` when the audio chain itself failed. For a person to look at (see the
    /// ignored test).
    #[cfg(test)]
    pub(super) fn describe() -> Option<Vec<(String, bool)>> {
        // SAFETY: as `sessions`.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
            let list = manager.GetSessionEnumerator().ok()?;
            let mut all = Vec::new();
            for i in 0..list.GetCount().ok()? {
                let control = list.GetSession(i).ok()?;
                let id = control.cast::<IAudioSessionControl2>().ok()?.GetSessionIdentifier().ok()?;
                let text = id.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id.0 as *const _));
                let volume = control.cast::<ISimpleAudioVolume>().ok().and_then(|v| v.GetMasterVolume().ok());
                all.push((format!("{text} (volume {volume:?})"), is_spotify(&text)));
            }
            Some(all)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_helpers_command_line_round_trips() {
        let a = helper_args(4242, 0.8);
        let line = args(&["T2sDaddy.exe", &a[0], &a[1], &a[2]]);
        let (pid, volume) = parse_helper(&line).unwrap();
        assert_eq!(pid, 4242);
        assert_eq!(volume, 0.8);
    }

    #[test]
    fn anything_else_is_not_the_helper() {
        assert_eq!(parse_helper(&args(&["T2sDaddy.exe", "run", "game.exe"])), None);
        assert_eq!(parse_helper(&args(&["T2sDaddy.exe", HELPER_ARG, "1"])), None);
        assert_eq!(parse_helper(&args(&["T2sDaddy.exe", HELPER_ARG, "x", "1"])), None);
        // A volume past full, or not a number, is refused.
        assert_eq!(parse_helper(&args(&["T2sDaddy.exe", HELPER_ARG, "1", &2.0f32.to_bits().to_string()])), None);
        assert_eq!(parse_helper(&args(&["T2sDaddy.exe", HELPER_ARG, "1", &f32::NAN.to_bits().to_string()])), None);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_desktop_apps_sessions_are_taken() {
        use super::os::is_spotify;
        assert!(is_spotify(r"{0.0.0.00000000}.{1b3f}|\Device\HarddiskVolume3\Users\me\AppData\Roaming\Spotify\Spotify.exe%b{00000000-0000-0000-0000-000000000000}"));
        assert!(is_spotify(r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.0\Spotify.exe"));
        assert!(!is_spotify(r"\Device\HarddiskVolume3\Windows\System32\svchost.exe%b{0}"));
        assert!(!is_spotify(r"\Device\HarddiskVolume3\Games\spotify-fan\game.exe"));
    }

    /// Looks at this PC's real audio sessions, without changing anything: the audio chain must
    /// work (the list may be empty); with Spotify open and sounding, it must be in it. Run by
    /// hand: `cargo test -p larp-hle audio_sessions -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs an audio device (and the desktop Spotify app, to find it)"]
    fn audio_sessions() {
        let all = super::os::describe().expect("the audio session chain failed");
        for (id, spotify) in &all {
            println!("{} {id}", if *spotify { "SPOTIFY" } else { "       " });
        }
        println!("{} sessions", all.len());
    }
}
