//! The performance strip's frames and painting: the frame thread only records frame times
//! ([`frame`]); a thread of its own paints the strip twice a second in T2's Daddy's look
//! (`super::t2::stats`) into a picture the overlay blends over the output. While the settings
//! menu's rows of its place, size, figures or colours are picked, another thread paints it at each
//! change, F9 off or not ([`preview`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The figures the strip is painted from, taken every half second.
#[derive(Clone)]
pub(super) struct Snapshot {
    /// The title's frame rate, its frame time and the 1 % low's rate.
    pub(super) fps: f64,
    pub(super) frame_ms: f64,
    pub(super) low1_fps: f64,
    /// Frame generation: frames shown for each of the title's (0: off), and whether it is AMD's.
    pub(super) generation: (u32, bool),
    /// The frames a second the screen shows (generated ones included).
    pub(super) screen_fps: f64,
    /// Whether any frame counts yet (until then the 1 % low is left out).
    pub(super) counted: bool,
    pub(super) height: u32,
}

/// How often the panel is painted anew.
const EVERY: Duration = Duration::from_millis(500);
/// What the 1 % low is of.
const MINUTE_MS: f64 = 60_000.0;
/// After the panel opens, frames are not counted for this long (the first frames after a load or
/// a switch are not the game's usual ones).
const WARM_MS: f64 = 2000.0;
/// The shortest while a rate is figured over.
const MIN_RATE_MS: f64 = 100.0;

/// The output's size the panel was last asked for, as `width << 32 | height` (0: not yet).
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// The frames recorded while the panel shows.
struct Recorder {
    start: Instant,
    /// The last minute's counted frames: when each ended (ms since `start`) and its time.
    minute: VecDeque<(f64, f32)>,
    /// The presents' count and the time at the last paint, and the title's frames since.
    counts: (u64, f64, u32),
    last_paint: f64,
    /// When the last frame was noted.
    last_frame: Option<Instant>,
    to_paint: Sender<Snapshot>,
}

static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);

/// One of the title's frames reached the host's present, while the strip shows.
pub(super) fn frame(presents: u64) {
    let mut held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    // The size is read again under the lock that hiding the panel takes: a present that read it
    // before F9 turned the panel off must not make a record (and a thread) anew.
    if super::perf::size() != super::perf::Size::Small {
        return;
    }
    let r = held.get_or_insert_with(|| Recorder {
        start: Instant::now(),
        minute: VecDeque::new(),
        counts: (presents, 0.0, 0),
        last_paint: -1e9,
        last_frame: None,
        to_paint: painter(),
    });
    let at = Instant::now();
    let now = at.duration_since(r.start).as_secs_f64() * 1000.0;
    // (The time since the last frame: none at the first.)
    let ms = r
        .last_frame
        .replace(at)
        .map_or(0.0, |last| at.duration_since(last).as_secs_f32() * 1000.0);
    r.counts.2 += 1;
    if ms > 0.0 && now >= WARM_MS {
        r.minute.push_back((now, ms));
        while r.minute.front().is_some_and(|f| now - f.0 > MINUTE_MS) {
            r.minute.pop_front();
        }
    }
    // (Not at the first frames: a rate over a few milliseconds is not one.)
    if now - r.last_paint < EVERY.as_secs_f64() * 1000.0 || now - r.counts.1 < MIN_RATE_MS {
        return;
    }
    r.last_paint = now;
    let snapshot = r.snapshot(now, presents);
    let _ = r.to_paint.send(snapshot);
}

/// F9 or the menu showed or hid the strip (`size`): the record goes with the strip.
pub(super) fn sized(size: super::perf::Size) {
    // Under the record's lock, with the painting thread's showing the picture: what it paints
    // before the strip is hidden is not shown after this.
    let mut held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if size != super::perf::Size::Small {
        *held = None;
    }
    if size == super::perf::Size::Off {
        super::hide_corner();
    }
}

impl Recorder {
    fn snapshot(&mut self, now: f64, presents: u64) -> Snapshot {
        // Rates over the last paint's while.
        let (presents0, at0, frames) = self.counts;
        let secs = ((now - at0) / 1000.0).max(0.001);
        let title = f64::from(frames) / secs;
        let screen = (presents - presents0) as f64 / secs;
        self.counts = (presents, now, 0);
        let lows = super::perf::frame_lows(self.minute.iter().map(|f| f.1));
        let (times, _, amd, streamline) = super::perf::generation();
        let (_, height) = output();
        let snapshot = Snapshot {
            fps: title,
            frame_ms: if title > 0.0 { 1000.0 / title } else { 0.0 },
            low1_fps: lows.map_or(0.0, |[ms, _, _]| 1000.0 / f64::from(ms)),
            generation: (times, amd),
            // (Through Streamline our presents are the title's: the generated ones are its own.)
            screen_fps: if times > 1 && streamline {
                title * f64::from(times)
            } else if times > 1 {
                screen
            } else {
                title
            },
            counted: lows.is_some(),

            height,
        };
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot.clone());
        snapshot
    }
}

fn output() -> (u32, u32) {
    match OUTPUT.load(Ordering::Relaxed) {
        0 => (1920, 1080),
        v => ((v >> 32) as u32, v as u32),
    }
}

/// A painted picture: its size and straight-alpha pixels.
type Strip = Arc<(u32, u32, Vec<[u8; 4]>)>;

/// Starts the painting thread; it ends when the recorder (the sender) goes.
fn painter() -> Sender<Snapshot> {
    let (to, from) = std::sync::mpsc::channel::<Snapshot>();
    let _ = std::thread::Builder::new()
        .name("larp-perf-panel".into())
        .spawn(move || paint_loop(from));
    to
}

fn paint_loop(from: Receiver<Snapshot>) {
    while let Ok(mut s) = from.recv() {
        // Only the newest.
        while let Ok(newer) = from.try_recv() {
            s = newer;
        }
        if RECORDER.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            continue;
        }
        let strip = Arc::new(paint_strip(&s));
        // Under the record's lock, which a change of size takes: a picture made as the panel is
        // hidden is not shown after.
        let held = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_some() && super::perf::size() == super::perf::Size::Small {
            super::show_painted_in_corner(shows(strip));
        }
    }
}

/// The strip for `s` at the panels' size: its size and straight-alpha pixels.
fn paint_strip(s: &Snapshot) -> (u32, u32, Vec<[u8; 4]>) {
    t2_strip(s)
}

/// The strip shown while the settings menu's rows of the strip's place, size, figures or colours
/// are picked ([`preview`]): whether it is wanted, and the asks so far (each paints it again).
struct Preview {
    on: bool,
    asked: u64,
}

static PREVIEW: Mutex<Preview> = Mutex::new(Preview { on: false, asked: 0 });
static PREVIEW_WAKE: Condvar = Condvar::new();
/// The output a preview was last asked again for from the present, as `width << 32 | height`, so
/// that the present asks once a size.
static PREVIEW_FOR: AtomicU64 = AtomicU64::new(0);
/// The figures the strip was last painted with (the preview shows them while the strip runs).
static LAST: Mutex<Option<Snapshot>> = Mutex::new(None);

fn preview_state() -> std::sync::MutexGuard<'static, Preview> {
    PREVIEW.lock().unwrap_or_else(|e| e.into_inner())
}

/// The menu's rows of the strip's place, size, figures or colours are picked (`on`, at each change and each second
/// the menu is shown again), or no longer: while they are, the strip shows where it goes, F9 off
/// or not, painted on a thread of its own. When they no longer are, the strip goes if F9 has it
/// off; F9's own strip goes on as it was.
pub(super) fn preview(on: bool) {
    let mut p = preview_state();
    if !on {
        if p.on {
            p.on = false;
            // Under the preview's lock, which its painting thread holds to show a picture: none
            // made before this shows after it.
            if super::perf::size() == super::perf::Size::Off {
                super::hide_corner();
            }
        }
        return;
    }
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("larp-perf-preview".into()).spawn(preview_loop);
    });
    p.on = true;
    p.asked += 1;
    PREVIEW_WAKE.notify_all();
}

fn preview_loop() {
    let mut done = 0u64;
    loop {
        let asked = {
            let mut p = preview_state();
            while !(p.on && p.asked != done) {
                p = PREVIEW_WAKE.wait(p).unwrap_or_else(|e| e.into_inner());
            }
            p.asked
        };
        done = asked;
        let output = super::last_output();
        let strip = Arc::new(paint_strip(&preview_snapshot(output.1)));
        let p = preview_state();
        if p.on && p.asked == asked {
            PREVIEW_FOR.store(0, Ordering::Relaxed);
            super::show_painted_in_corner(Arc::new(move |w, h| {
                if (w, h) == output {
                    return Some((strip.0, strip.1, strip.2.clone()));
                }
                // Painted for another output: painted again for this one, asked once.
                let key = (u64::from(w) << 32) | u64::from(h);
                if PREVIEW_FOR.swap(key, Ordering::Relaxed) != key {
                    let mut p = preview_state();
                    if p.on {
                        p.asked += 1;
                        PREVIEW_WAKE.notify_all();
                    }
                }
                None
            }));
        }
    }
}

/// The figures of a preview for an output `height` rows high: the strip's own last ones while it
/// runs, else the title's rate of the last second (no 1 % low: no frame of it was counted).
fn preview_snapshot(height: u32) -> Snapshot {
    if super::perf::size() == super::perf::Size::Small
        && let Some(mut s) = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
    {
        s.height = height;
        return s;
    }
    let fps = super::perf::recent_fps(1).unwrap_or(0.0);
    // With frame generation: the title's rate times the frames shown for each of its own.
    let (times, _, amd, _) = super::perf::generation();
    Snapshot {
        fps,
        frame_ms: if fps > 0.0 { 1000.0 / fps } else { 0.0 },
        low1_fps: 0.0,
        generation: (times, amd),
        screen_fps: if times > 1 { fps * f64::from(times) } else { fps },
        counted: false,
        height,
    }
}

/// The strip in T2's Daddy's look (`super::t2::stats`), as the menu set it, with the figures
/// read here, on the painting thread, and only those it shows: the card's busy share (the frame
/// line's), its draw and temperature (NVIDIA's library), its memory (DXGI), the game's share of
/// the processor and its memory (one system call each), the local time and the time played.
fn t2_strip(s: &Snapshot) -> (u32, u32, Vec<[u8; 4]>) {
    use super::panels::Item;
    use super::t2::{power, system};
    let look = super::t2::stats::Look::now();
    let has = |item: Item| look.items.contains(&item);
    let figures = super::t2::stats::Figures {
        fps: s.fps,
        frame_ms: s.frame_ms,
        low1: s.counted.then_some(s.low1_fps),
        generated: (s.generation.0 > 1).then_some((s.generation.0, s.screen_fps)),
        busy: if has(Item::Gpu) { super::perf::busy() } else { None },
        watts: if has(Item::Watts) { power::watts() } else { None },
        vram: if has(Item::Vram) { crate::host::host().and_then(|h| h.video_memory_groups()).map(|g| (g[0][1], g[0][0])) } else { None },
        gpu_temp: if has(Item::GpuTemp) { power::temperature() } else { None },
        cpu: if has(Item::Cpu) { system::cpu() } else { None },
        ram: if has(Item::Ram) { system::ram() } else { None },
        clock: has(Item::Clock).then(system::clock),
        session: if has(Item::Session) { super::perf::played().map(system::played) } else { None },
    };
    super::t2::stats::paint(&figures, &look, s.height, super::panels::scale())
}

/// A painter for the overlay giving `strip`, if it was painted for that output.
fn shows(strip: Strip) -> super::Painter {
    let painted_for = output();
    Arc::new(move |w, h| {
        OUTPUT.store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
        // (Whether it fits is the overlay's to say, once squeezed as the picture is.)
        ((w, h) == painted_for && strip.1 > 0).then(|| (strip.0, strip.1, strip.2.clone()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recorder with `frames` counted frames in its last minute, as 10 ms ones.
    fn recorder_with(frames: usize) -> Recorder {
        let (to_paint, _) = std::sync::mpsc::channel();
        Recorder {
            start: Instant::now(),
            minute: (0..frames).map(|i| (i as f64, 10.0)).collect(),
            counts: (0, 0.0, 0),
            last_paint: -1e9,
            last_frame: None,
            to_paint,
        }
    }

    /// The 1 % low is shown from 100 frames and includes the whole slow tail.
    #[test]
    fn low_needs_enough_frames() {
        assert!(!recorder_with(0).snapshot(1000.0, 0).counted);
        assert!(!recorder_with(1).snapshot(1000.0, 0).counted);
        assert!(!recorder_with(99).snapshot(1000.0, 0).counted);
        assert!(recorder_with(100).snapshot(1000.0, 0).counted);
        let mut r = recorder_with(200);
        r.minute[0].1 = 90.0;
        assert_eq!(r.snapshot(2000.0, 0).low1_fps, 20.0);
    }
}
