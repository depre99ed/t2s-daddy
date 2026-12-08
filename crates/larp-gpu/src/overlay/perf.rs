//! The performance strip (F9), in a corner of the output or wherever the menu put it
//! (`super::panels`: nine anchors and an offset from them): one line in T2's Daddy's look
//! (`super::t2::stats`), painted twice a second by [`super::painted`] from the frame times it
//! notes at each present. F9 (`larp_hle`'s gameinput) shows or hides it; shown from the start
//! with `LARP_PERF_OVERLAY` (`mini`, or any other value but `0`, `off` or blank). The settings
//! menu, against the right edge, shows beside it.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown,
//! each of the title's frames at the host's present notes its time ([`frame`]); the figures come
//! from counts kept elsewhere (atomics, the frame line's per-second figures, [`second`]) and are
//! read on the strip's own thread; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The strip's state: off, or shown (`Small`, its one size: the name the menu's file and the
/// launcher know it by is `mini`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
}

impl Size {
    pub fn of(n: u32) -> Size {
        if n % 2 == 1 { Size::Small } else { Size::Off }
    }
}

/// Presses of F9 so far (the state is this modulo 2, [`Size::of`]), with the environment's start
/// state; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// Whether `LARP_PERF_OVERLAY`'s value shows the strip from the start: anything but `0`, `off`
/// or blank (`mini`, `small`, and `1` or `medium`, the size it once had, alike).
pub fn shown_at_start(value: &str) -> bool {
    !matches!(value.trim().to_ascii_lowercase().as_str(), "" | "0" | "off")
}

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = if shown_at_start(&std::env::var("LARP_PERF_OVERLAY").unwrap_or_default()) { Size::Small } else { Size::Off };
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// Whether the strip shows now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not (by the title's input or by [`poll_key`]): a press shows or hides the strip.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// What F9 or the menu chose, to be kept for the next start (`u32::MAX`: nothing new).
/// Read and cleared by the settings menu at its next poll ([`take_chosen`]), which writes it to
/// its file: done there, not here, since a press is seen on the present or input thread.
static CHOSEN: AtomicU32 = AtomicU32::new(u32::MAX);

/// What F9 or the menu chose since the last call, if anything.
pub fn take_chosen() -> Option<Size> {
    let c = CHOSEN.swap(u32::MAX, Ordering::AcqRel);
    (c != u32::MAX).then(|| Size::of(c))
}

/// The strip shown if it was hidden, hidden if it was shown.
pub fn toggle() {
    toggles();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    CHOSEN.store(now as u32, Ordering::Release);
    super::painted::sized(now);
}

/// Shows or hides the strip from now on (the settings menu): as F9 would.
pub fn set_size(size: Size) {
    let t = toggles();
    if Size::of(t) == size {
        return;
    }
    TOGGLES.store(t + 1, Ordering::Release);
    CHOSEN.store(size as u32, Ordering::Release);
    super::painted::sized(size);
}

/// The settings menu's rows of the strip's place, size, figures or colours are picked (`on`),
/// or no longer: the strip shows meanwhile where it goes and as it will look, even with F9 off,
/// painted again at each call so that a change shows at once.
pub fn preview(on: bool) {
    super::painted::preview(on);
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, whether it is
/// AMD's (one added to each), and whether Streamline presents the generated frames (our presents
/// then count only the title's).
pub(super) fn generation() -> (u32, &'static str, bool, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", false, true) } else { (0, "", false, true) };
    }
    match crate::dlssfg::running() {
        Some(g) => (
            crate::dlssfg::generated_each() + 1,
            g.name(),
            matches!(g, crate::dlssfg::Generator::Fsr | crate::dlssfg::Generator::Ditto),
            false,
        ),
        None => (0, "", false, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The card's busy share in percent over the frame line's last second, as f32 bits (NaN before
/// the first, and while it is not known).
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: Option<f64>) {
    BUSY.store((busy_percent.unwrap_or(f64::NAN) as f32).to_bits(), Ordering::Relaxed);
    rate_of_second();
}

/// The title's frames a second of the frame line's last seconds, as f64 bits, the newest at
/// `SECONDS - 1` (modulo the ring); filled by the present thread alone.
static RATES: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static SECONDS: AtomicU64 = AtomicU64::new(0);
/// The title's frames that reached the present so far ([`frame`]), and the count and
/// time at the frame line's last second ([`second`]).
static FRAMES: AtomicU64 = AtomicU64::new(0);
static LAST_SECOND: std::sync::Mutex<Option<(std::time::Instant, u64)>> = std::sync::Mutex::new(None);

/// A second of the frame line ended: the title's rate over it, kept with the last ones.
fn rate_of_second() {
    let (now, frames) = (std::time::Instant::now(), FRAMES.load(Ordering::Relaxed));
    let before = LAST_SECOND.lock().unwrap_or_else(|e| e.into_inner()).replace((now, frames));
    let Some((at, counted)) = before else { return };
    let secs = now.duration_since(at).as_secs_f64();
    if secs < 0.05 {
        return;
    }
    let fps = frames.saturating_sub(counted) as f64 / secs;
    let n = SECONDS.load(Ordering::Relaxed);
    RATES[(n % RATES.len() as u64) as usize].store(fps.to_bits(), Ordering::Relaxed);
    SECONDS.store(n + 1, Ordering::Release);
}

/// Seconds the frame line counted so far: a measure waits for new ones by it.
pub fn seconds_counted() -> u64 {
    SECONDS.load(Ordering::Acquire)
}

/// The mean of the title's rates over the last `seconds` counted (at most 16), if that many were.
pub fn recent_fps(seconds: usize) -> Option<f64> {
    let n = SECONDS.load(Ordering::Acquire);
    let k = seconds.clamp(1, RATES.len()) as u64;
    if n < k {
        return None;
    }
    let sum: f64 = (n - k..n).map(|i| f64::from_bits(RATES[(i % RATES.len() as u64) as usize].load(Ordering::Relaxed))).sum();
    Some(sum / k as f64)
}

/// The card's busy share of the last second, in percent, when the frame line knows it.
pub(crate) fn busy() -> Option<f32> {
    let v = f32::from_bits(BUSY.load(Ordering::Relaxed));
    (!v.is_nan()).then_some(v)
}

/// When the player got in the world this run, as `larp_hle`'s save assist sees it ([`in_game`]).
static IN_GAME_AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
/// When the title's first frame reached the present: the session's start when nothing says when
/// the player got in the world (the save assist off).
static FIRST_FRAME: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The player is in the world (the first time this run): the strip's session time counts from now.
pub fn in_game() {
    let _ = IN_GAME_AT.set(std::time::Instant::now());
}

/// The time played this run: since the player got in the world, else since the title's first
/// frame; none before that.
pub(crate) fn played() -> Option<std::time::Duration> {
    IN_GAME_AT.get().or(FIRST_FRAME.get()).map(std::time::Instant::elapsed)
}

/// One of the title's frames reached the host's present (on either path): counted, F9 read now
/// and then, and the frame's time noted while the strip shows.
pub(crate) fn frame() {
    if FRAMES.fetch_add(1, Ordering::Relaxed) == 0 {
        let _ = FIRST_FRAME.set(std::time::Instant::now());
    }
    poll_key();
    if size() == Size::Small {
        super::painted::frame(PRESENTS.load(Ordering::Relaxed));
    }
}

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame: each the mean duration of the
/// slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}

#[cfg(test)]
#[test]
fn every_start_value_but_off_shows_the_strip() {
    for v in ["mini", "small", " MINI ", "1", "medium", "yes"] {
        assert!(shown_at_start(v), "{v}");
    }
    for v in ["", " ", "0", "off", "OFF"] {
        assert!(!shown_at_start(v), "{v:?}");
    }
    assert_eq!([Size::of(0), Size::of(1), Size::of(2), Size::of(3)], [Size::Off, Size::Small, Size::Off, Size::Small]);
}
