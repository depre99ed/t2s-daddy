//! What a change of settings did to the frame rate: when a setting that takes effect at once was
//! changed while the menu was open, the title's rate is measured again a few seconds after the
//! menu closed (the game running again, the change settled) over two of the frame line's seconds,
//! and a notice says "38 → 41 fps" against the rate of the seconds before the menu opened.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use larp_gpu::overlay::perf;
use larp_gpu::overlay::t2::menu::Tone;

/// After the menu closed, how long before the measure starts, and how many seconds it is over.
const SETTLE: Duration = Duration::from_secs(3);
const OVER: u64 = 2;
/// How long the notice shows.
const SHOWN: Duration = Duration::from_secs(4);

/// One more at each measure asked or called off: a measure under way that sees another number
/// stops.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Any measure under way stops (the menu opens again).
pub(super) fn cancel() {
    ASKED.fetch_add(1, Ordering::AcqRel);
}

/// Measures the rate after the menu closed, against `before`, and shows the notice.
pub(super) fn schedule(before: f64) {
    let me = ASKED.fetch_add(1, Ordering::AcqRel) + 1;
    let current = move || ASKED.load(Ordering::Acquire) == me && !super::menu_open();
    let spawned = std::thread::Builder::new().name("larp-fps-effect".into()).spawn(move || {
        std::thread::sleep(SETTLE);
        if !current() {
            return;
        }
        let start = perf::seconds_counted();
        let until = Instant::now() + Duration::from_secs(OVER + 2);
        while perf::seconds_counted() < start + OVER {
            if Instant::now() >= until || !current() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let Some(after) = perf::recent_fps(OVER as usize) else { return };
        if !current() {
            return;
        }
        let (b, a) = (before.round(), after.round());
        let tone = if a > b {
            Tone::Ok
        } else if a < b {
            Tone::Wait
        } else {
            Tone::Plain
        };
        println!("settings       menu: the frame rate after the changes {after:.1} (before the menu {before:.1})");
        let shown = larp_gpu::overlay::t2::notice::show(&larp_core::i18n::format("t2.fps.effect", &[&b, &a]), tone);
        std::thread::sleep(SHOWN);
        larp_gpu::overlay::t2::notice::hide(shown);
    });
    if let Err(e) = spawned {
        tracing::debug!(%e, "settings menu: no thread for the frame rate's measure");
    }
}
