//! The game's window as the desktop shows it, set by whoever starts `larp` (a launcher). Nothing
//! changes without these variables:
//! - `LARP_WINDOW_TITLE`: its name, in place of the title's own ("Americas"); the layer still
//!   adds its rates after it;
//! - `LARP_WINDOW_ICON`: an `.ico` file, its icon in the taskbar and Alt+Tab;
//! - `LARP_APP_ID`: the AppUserModelID the taskbar groups the process by: the launcher's own, so
//!   that the game and its launcher share one taskbar button;
//! - `LARP_BACKGROUND`: what happens while another program's window is in front, any of `pause`
//!   (the title is constrained, as by a console's guide: it pauses), `mute` (the process's sound
//!   sessions muted) and `slow` (its frames spaced to 20 a second); `1` or `all` for the three.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Gives a window the title just made its name, icon and taskbar group, if it is a top-level
/// window with a frame or a pop-up one (not a message-only or child window). On its thread,
/// before the window is shown.
pub(crate) fn dress(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: plain queries of a window this thread just made.
    let (parent, style) = unsafe {
        (wm::GetParent(hwnd), wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32)
    };
    if !parent.is_null() || style & (wm::WS_CAPTION | wm::WS_POPUP) == 0 {
        return;
    }
    // The process's group first: before any of its windows is shown, the taskbar takes it.
    static GROUPED: AtomicBool = AtomicBool::new(false);
    if let Some(id) = var("LARP_APP_ID")
        && !GROUPED.swap(true, Ordering::SeqCst)
    {
        let id = wide(&id);
        // SAFETY: a NUL-terminated string.
        let r = unsafe {
            windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::PCWSTR(id.as_ptr()))
        };
        match r {
            Ok(()) => tracing::info!("game window: taskbar group set (LARP_APP_ID)"),
            Err(e) => tracing::warn!(%e, "game window: taskbar group not set (LARP_APP_ID)"),
        }
    }
    if let Some(name) = var("LARP_WINDOW_TITLE") {
        let name = wide(&name);
        // SAFETY: our window, a NUL-terminated string.
        unsafe { wm::SetWindowTextW(hwnd, name.as_ptr()) };
    }
    if let Some(path) = var("LARP_WINDOW_ICON") {
        let path = wide(&path);
        let load = |metric_x: i32, metric_y: i32| {
            // SAFETY: a NUL-terminated path; the icon is loaded from that file.
            unsafe {
                wm::LoadImageW(
                    std::ptr::null_mut(),
                    path.as_ptr(),
                    wm::IMAGE_ICON,
                    wm::GetSystemMetrics(metric_x),
                    wm::GetSystemMetrics(metric_y),
                    wm::LR_LOADFROMFILE,
                )
            }
        };
        let big = load(wm::SM_CXICON, wm::SM_CYICON);
        let small = load(wm::SM_CXSMICON, wm::SM_CYSMICON);
        if big.is_null() {
            tracing::warn!("game window: icon not read (LARP_WINDOW_ICON)");
        } else {
            // SAFETY: our window; icons it keeps for its life (never freed, as a class icon).
            unsafe {
                wm::SendMessageW(hwnd, wm::WM_SETICON, wm::ICON_BIG as usize, big as isize);
                let small = if small.is_null() { big } else { small };
                wm::SendMessageW(hwnd, wm::WM_SETICON, wm::ICON_SMALL as usize, small as isize);
            }
        }
    }
}

/// What `LARP_BACKGROUND` asks for.
#[derive(Clone, Copy, Default)]
struct Background {
    pause: bool,
    mute: bool,
    slow: bool,
}

fn background() -> Background {
    static READ: std::sync::OnceLock<Background> = std::sync::OnceLock::new();
    *READ.get_or_init(|| {
        let mut b = Background::default();
        for word in var("LARP_BACKGROUND").unwrap_or_default().to_ascii_lowercase().split([',', ' ', ';', '+']) {
            match word.trim() {
                "1" | "all" | "on" => b = Background { pause: true, mute: true, slow: true },
                "pause" => b.pause = true,
                "mute" => b.mute = true,
                "slow" => b.slow = true,
                _ => {}
            }
        }
        b
    })
}

/// The worker that carries out the changes, one after the other, off the window's thread.
fn worker() -> &'static Mutex<mpsc::Sender<bool>> {
    static WORKER: std::sync::OnceLock<Mutex<mpsc::Sender<bool>>> = std::sync::OnceLock::new();
    WORKER.get_or_init(|| {
        let (send, receive) = mpsc::channel::<bool>();
        let _ = std::thread::Builder::new().name("larp: window background".into()).spawn(move || {
            let mut behind = false;
            while let Ok(mut active) = receive.recv() {
                // Only the newest of changes that came together counts.
                while let Ok(newer) = receive.try_recv() {
                    active = newer;
                }
                let b = background();
                if behind == !active {
                    // Still the same: nothing to do (but a first "back" unmutes, below).
                    if active && b.mute {
                        let _ = set_muted(false);
                    }
                    continue;
                }
                behind = !active;
                if b.slow {
                    larp_gpu::set_background_slow(behind);
                }
                if b.mute
                    && let Err(e) = set_muted(behind)
                {
                    tracing::warn!(%e, "game window: sound not muted or unmuted");
                }
                if b.pause {
                    // Through the holder: the open settings menu holds the title too.
                    super::lifecycle::hold(super::lifecycle::BEHIND, behind);
                }
            }
        });
        Mutex::new(send)
    })
}

/// The game's window became the active one (`active`) or another program's did. On the window's
/// thread: the work is handed over to [`worker`].
pub(crate) fn activation(_hwnd: HWND, active: bool) {
    let b = background();
    if !(b.pause || b.mute || b.slow) {
        return;
    }
    let _ = worker().lock().unwrap_or_else(|e| e.into_inner()).send(active);
}

/// The process's sound sessions unmuted (at the end: Windows keeps an application's mute for
/// its next start).
pub(crate) fn unmute() {
    if background().mute {
        let _ = set_muted(false);
    }
}

/// Mutes or unmutes every sound session of this process, on every active output.
fn set_muted(mute: bool) -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    use windows::core::Interface;
    let me = std::process::id();
    // SAFETY: COM calls on this thread, which joins the multithreaded apartment first.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut done = 0;
        for d in 0..outputs.GetCount()? {
            let Ok(device) = outputs.Item(d) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for i in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(control) = sessions.GetSession(i) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                if control2.GetProcessId().ok() != Some(me) {
                    continue;
                }
                if let Ok(volume) = control.cast::<ISimpleAudioVolume>()
                    && volume.SetMute(mute, std::ptr::null()).is_ok()
                {
                    done += 1;
                }
            }
        }
        tracing::info!(mute, sessions = done, "game window: sound sessions muted or unmuted");
    }
    Ok(())
}
