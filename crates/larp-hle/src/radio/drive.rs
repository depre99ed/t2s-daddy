//! The music's volume, on a thread of its own that does nothing else.
//!
//! The volume is `base x smooth fade x follow of the game's radio` (`fader.rs`). The thread
//! moves it in steps of about 12 ms while it moves, and sleeps while it does not (a condition
//! variable, no timer): a steady music costs nothing. It makes no call that waits for anything
//! but the audio session's volume (Spotify's, in Windows' mixer) or an atomic (the folder
//! player's gain); the media controls, the app's start and the pauses are the control thread's
//! (`spotify.rs`), which this thread tells when a fade out is over.
//!
//! The poll's tick only hands over the follow target ([`set_follow`]), when it has moved enough
//! to matter, and takes one short lock to do it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::fader::{Fader, Smoother, smooth as fade_curve, volume, worth_sending};
use super::volume::Mixer;

/// How often the volume moves while it moves.
const STEP: Duration = Duration::from_millis(12);
/// A step is never taken as longer than this (the thread was held up: the volume does not jump).
const LONGEST_STEP: Duration = Duration::from_millis(60);
/// While the app has no audio session yet, how often the thread looks again, and after how long
/// it only looks now and then.
const SESSION_POLL: Duration = Duration::from_millis(20);
const SESSION_GIVE_UP: Duration = Duration::from_secs(20);
const SESSION_SLOW: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Inbox {
    /// The music is wanted (fading in, or in).
    want: bool,
    /// The follow target the poll hands over, 0 to 1.
    level: f32,
    /// The base volume (the setting, linear).
    base: f32,
    /// The folder player's gain, when it is the music's source; else the app's session.
    folder: Option<Arc<AtomicU32>>,
    /// Counters: a start is asked, and done.
    start_asked: u32,
    start_done: u32,
    restore: bool,
    shutdown: bool,
    finished: bool,
}

struct Shared {
    inbox: Mutex<Inbox>,
    /// The thread waits on this.
    work: Condvar,
    /// A control thread waits on this for its start or for the end.
    ack: Condvar,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
/// The music is audible or fading (set by the thread).
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The volume last set, as f32 bits (the probe reads it).
static CURRENT: AtomicU32 = AtomicU32::new(0);

fn shared() -> Option<&'static Shared> {
    SHARED.get()
}

fn lock(shared: &Shared) -> MutexGuard<'_, Inbox> {
    shared.inbox.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts the thread (once), with the base volume (0 to 1, as the setting gives it) and what to
/// do when a fade out is over (`on_faded`: it must not wait).
pub(crate) fn start(setting: f32, on_faded: impl Fn() + Send + 'static) {
    let s = SHARED.get_or_init(|| Shared {
        inbox: Mutex::new(Inbox { base: super::fader::base_from_setting(setting), level: 1.0, ..Inbox::default() }),
        work: Condvar::new(),
        ack: Condvar::new(),
    });
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("radio volume".to_owned()).spawn(move || {
        larp_tracy::thread_name("radio volume");
        crate::modules::placement::background_thread();
        run(s, on_faded);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "radio music: the volume thread did not start");
    }
}

/// The music is audible or fading.
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The volume now (0 to 1), for the probe.
pub(crate) fn current() -> f32 {
    f32::from_bits(CURRENT.load(Ordering::Relaxed))
}

/// The follow target from the poll's tick (0 to 1). Does nothing when it has not moved enough
/// or when no music plays (it is read again when one starts).
pub(crate) fn set_follow(target: f32) {
    let Some(s) = shared() else { return };
    let mut inbox = lock(s);
    if !worth_sending(inbox.level, target) {
        return;
    }
    inbox.level = target;
    let wake = ACTIVE.load(Ordering::Relaxed);
    drop(inbox);
    if wake {
        s.work.notify_one();
    }
}

/// The source of the sound: the folder player's gain, or `None` for the app's session.
pub(crate) fn set_sink(folder: Option<Arc<AtomicU32>>) {
    if let Some(s) = shared() {
        lock(s).folder = folder;
    }
}

/// Whether the music is wanted now.
pub(crate) fn wanted() -> bool {
    shared().is_some_and(|s| lock(s).want)
}

/// Waits (250 ms at most) until the thread has set the volume to 0 for a start.
fn start_at_zero(want: bool) {
    let Some(s) = shared() else { return };
    let mut inbox = lock(s);
    inbox.want = want;
    inbox.start_asked = inbox.start_asked.wrapping_add(1);
    let asked = inbox.start_asked;
    s.work.notify_one();
    let until = Instant::now() + Duration::from_millis(250);
    while inbox.start_done != asked {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            tracing::warn!("radio music: the volume thread did not answer in time");
            break;
        }
        inbox = s.ack.wait_timeout(inbox, left).unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// The music starts: the volume is set to 0 (waits for it), then it fades in.
pub(crate) fn begin() {
    start_at_zero(true);
}

/// The volume is set to 0 and the music is not wanted: for a track skip while it is quiet (the
/// app may start to play on it).
pub(crate) fn silence() {
    start_at_zero(false);
}

/// The music is wanted again, or no more (a fade, from where the volume is).
pub(crate) fn want(on: bool) {
    let Some(s) = shared() else { return };
    lock(s).want = on;
    s.work.notify_one();
}

/// The music fades out (the control thread is told when it is over, `on_faded`).
pub(crate) fn end() {
    want(false);
}

/// The app's volume is put back as it was (when we touched it).
pub(crate) fn restore() {
    let Some(s) = shared() else { return };
    lock(s).restore = true;
    s.work.notify_one();
}

/// The game ends: the app's volume is put back, the thread ends (waits 300 ms for it).
pub(crate) fn shutdown() {
    let Some(s) = shared() else { return };
    let mut inbox = lock(s);
    inbox.shutdown = true;
    inbox.want = false;
    s.work.notify_one();
    let until = Instant::now() + Duration::from_millis(300);
    while !inbox.finished {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        inbox = s.ack.wait_timeout(inbox, left).unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// Puts `v` where the sound is: the folder's gain, or the app's session. `false`: the app has no
/// audio session yet.
fn apply(v: f32, folder: &Option<Arc<AtomicU32>>, mixer: &mut Mixer) -> bool {
    CURRENT.store(v.to_bits(), Ordering::Relaxed);
    match folder {
        Some(gain) => {
            gain.store(v.to_bits(), Ordering::Relaxed);
            true
        }
        None => mixer.set(v),
    }
}

fn run(shared: &'static Shared, on_faded: impl Fn()) {
    let mut mixer = Mixer::new();
    let mut fade = Fader::default();
    let mut smooth = Smoother::default();
    let mut active = false;
    // The volume last set (`None`: nothing set since the music started, or the app had no session).
    let mut last_set: Option<f32> = None;
    let mut waiting_since: Option<Instant> = None;
    let mut restore_pending = false;
    let mut last = Instant::now();
    let mut inbox = lock(shared);
    loop {
        if inbox.shutdown {
            drop(inbox);
            mixer.restore();
            let mut inbox = lock(shared);
            inbox.finished = true;
            shared.ack.notify_all();
            ACTIVE.store(false, Ordering::Relaxed);
            return;
        }
        let (want, level, base, folder) = (inbox.want, inbox.level, inbox.base, inbox.folder.clone());
        let start = (inbox.start_done != inbox.start_asked).then_some(inbox.start_asked);
        restore_pending |= std::mem::take(&mut inbox.restore);
        drop(inbox);

        let now = Instant::now();
        let mut dt = now.saturating_duration_since(last).min(LONGEST_STEP);
        last = now;
        // The app's volume is put back when the music is not playing (never in the middle of a fade).
        if restore_pending && !active {
            restore_pending = false;
            mixer.restore();
        }
        if let Some(asked) = start {
            // The music starts from silence: the volume is 0 before anything plays.
            fade.set(0.0);
            smooth.set(level);
            active = true;
            ACTIVE.store(true, Ordering::Relaxed);
            waiting_since = None;
            if folder.is_none() {
                mixer.refresh();
            }
            last_set = apply(0.0, &folder, &mut mixer).then_some(0.0);
            dt = Duration::ZERO;
            let mut g = lock(shared);
            g.start_done = asked;
            drop(g);
            shared.ack.notify_all();
        }
        let mut sleep = None;
        if active {
            if !want && fade.arrived(false) {
                // Faded out (or started to be quiet): the control thread pauses the app.
                active = false;
                ACTIVE.store(false, Ordering::Relaxed);
                last_set = None;
                on_faded();
            } else {
                // The fade waits for the app's audio session: it does not run unseen.
                let blocked = last_set.is_none();
                let (position, follow) = if blocked { (fade.position(), smooth.gain()) } else { (fade.step(dt, want), smooth.step(dt, level)) };
                let v = volume(base, fade_curve(position), follow);
                let moved = last_set.is_none_or(|l| (l - v).abs() >= 0.0004 || (v == 0.0 && l != 0.0));
                if moved {
                    if apply(v, &folder, &mut mixer) {
                        last_set = Some(v);
                        waiting_since = None;
                    } else {
                        last_set = None;
                        let since = *waiting_since.get_or_insert(now);
                        sleep = Some(if now.saturating_duration_since(since) < SESSION_GIVE_UP { SESSION_POLL } else { SESSION_SLOW });
                    }
                }
                if sleep.is_none() {
                    if !want && fade.arrived(false) {
                        // The volume is 0 and set: one more look to end.
                        sleep = Some(Duration::from_millis(1));
                    } else if fade.arrived(want) && smooth.arrived(level) {
                        // Steady: the sessions are listed again in this quiet moment, and
                        // nothing wakes the thread until something changes.
                        if folder.is_none() {
                            mixer.refresh();
                        }
                    } else {
                        sleep = Some(STEP);
                    }
                }
            }
        }
        if restore_pending && !active {
            sleep = Some(Duration::from_millis(1));
        }
        inbox = lock(shared);
        // Anything that came in meanwhile is looked at before sleeping.
        let pending = inbox.shutdown
            || inbox.restore
            || inbox.start_done != inbox.start_asked
            || inbox.want != want
            || inbox.level != level
            || inbox.folder.as_ref().map(Arc::as_ptr) != folder.as_ref().map(Arc::as_ptr);
        if pending {
            continue;
        }
        inbox = match sleep {
            Some(d) => shared.work.wait_timeout(inbox, d).unwrap_or_else(PoisonError::into_inner).0,
            None => shared.work.wait(inbox).unwrap_or_else(PoisonError::into_inner),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_before_the_thread_starts_and_nothing_breaks() {
        // The statics are shared with no other test: without `start` every call does nothing.
        set_follow(0.5);
        want(true);
        restore();
        shutdown();
        assert!(!active());
        assert!(!wanted());
        assert_eq!(current(), 0.0);
    }
}
