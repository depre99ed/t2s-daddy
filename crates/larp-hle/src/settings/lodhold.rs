//! Keeps the title's world LOD scale where the settings want it.
//!
//! The title keeps one f32, the world LOD scale, in its image. Its own
//! settings apply stores the settings block's `lodScale` (field +0x524,
//! the `lod_scale` option) there and makes a distance of it
//! (`clamp(scale, 0, 1) * 950 + 50` metres, a second global). Later in a
//! run two other places of the title store over the scale: its LOD
//! start-up (`vmovups [scale], xmm0` of a 1.0 broadcast) and a subsystem
//! init that zeroes 32 bytes there. The scale has no other writer, and a
//! per-frame consumer divides by it, so a 0.0 left there turns every
//! scale-derived LOD parameter to the wrong side.
//!
//! The hold looks at the scale once a frame (at the entry of the settings
//! manager update's condition, which the title asks every frame in the
//! world; a half-second thread where that is not hooked) and puts a value
//! back when the title has replaced it:
//!
//! * with `lod_scale` set (file, menu or `LARP_*`), exactly that value;
//! * with `lod_scale` at default, only a value that cannot be a scale at
//!   all (zero, negative, NaN, infinite) is repaired, to the title's own
//!   value from its settings block (1.0 if that is not a scale either).
//!   The title's own 1.0 start-up value is left alone: that is the title's
//!   default, not a fault.
//!
//! `LARP_LOD_HOLD=0` turns the hold off (the log line stays). Nothing here
//! writes the metres global, which only the title's apply writes.
//!
//! Where the two globals and the three writers lie was read in build
//! 1.0.2.1's image (see `larp_game::hooks::LodScale`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

/// The scale an option value or the title's block is taken as at most:
/// the highest value the `lod_scale` option offers.
const MAX_SCALE: f64 = 4.0;
/// What a repair puts when the title's own block holds no usable scale: the
/// value the title's LOD start-up itself stores.
const FALLBACK: f32 = 1.0;
/// The shortest time between two reports of the scale in force.
const REPORT_EVERY_MS: u64 = 30_000;
/// Corrections said so far, to this many lines a run.
const SAY_AT_MOST: u8 = 16;

/// What the hold keeps the scale at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Want {
    /// Nothing known yet: the title's value is not touched.
    Nothing,
    /// The option asked for this value: held exactly.
    Exact(f32),
    /// The option is at default: only an impossible value is repaired, to
    /// this one.
    Repair(f32),
}

/// A value usable as a scale: finite, above zero, at most [`MAX_SCALE`].
pub(super) fn usable(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v <= MAX_SCALE
}

/// What to hold, from what the option writes (`explicit`: its value from
/// the file, the menu or the environment, `None` at default) and the
/// title's own value read from its settings block.
pub(super) fn want(explicit: Option<f64>, title: Option<f64>) -> Want {
    match explicit {
        Some(v) if usable(v) => Want::Exact(v as f32),
        // An unusable value asked for is not held: the title's own goes.
        Some(_) => Want::Nothing,
        None => Want::Repair(title.filter(|v| usable(*v)).map_or(FALLBACK, |v| v as f32)),
    }
}

/// The value to store for what the title has now (`current`), if any.
pub(super) fn decide(want: Want, current: f32) -> Option<f32> {
    match want {
        Want::Nothing => None,
        Want::Exact(v) => (current.to_bits() != v.to_bits()).then_some(v),
        Want::Repair(v) => (!current.is_finite() || current <= 0.0).then_some(v),
    }
}

/// Whether a report is due: the first ever (`last` none), then every
/// [`REPORT_EVERY_MS`].
pub(super) fn report_due(now_ms: u64, last: Option<u64>) -> bool {
    last.is_none_or(|l| now_ms.saturating_sub(l) >= REPORT_EVERY_MS)
}

/// Whether a correction may be said (and counts it): a few lines a run.
pub(super) fn say(said: &AtomicU8) -> bool {
    let n = said.load(Ordering::Relaxed);
    if n >= SAY_AT_MOST {
        return false;
    }
    said.store(n + 1, Ordering::Relaxed);
    true
}

/// `LARP_LOD_HOLD`: off for `0`, `off`, `false`, `no`; anything else on.
pub(super) fn enabled_by(text: Option<&str>) -> bool {
    !text.is_some_and(|t| matches!(t.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Whether the hold is on this run (the environment, read once).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled_by(std::env::var("LARP_LOD_HOLD").ok().as_deref()))
}

/// The title's scale global and the metres global, as addresses in the
/// running image (`0` until installed).
static SCALE_AT: AtomicUsize = AtomicUsize::new(0);
static METRES_AT: AtomicUsize = AtomicUsize::new(0);
/// The want as a mode (0 nothing, 1 exact, 2 repair) and a value's bits.
static MODE: AtomicU8 = AtomicU8::new(0);
static VALUE: AtomicU32 = AtomicU32::new(0);
/// Corrections said, corrections made, the last value found over.
static SAID: AtomicU8 = AtomicU8::new(0);
static MADE: AtomicU32 = AtomicU32::new(0);
static LAST_FOUND: AtomicU32 = AtomicU32::new(0);
/// The millisecond of the last report; `u64::MAX` before the first.
static LAST_REPORT: AtomicU64 = AtomicU64::new(u64::MAX);

/// Installs the two addresses (the image's base plus the table's offsets).
pub(super) fn install(scale: usize, metres: usize) {
    SCALE_AT.store(scale, Ordering::Relaxed);
    METRES_AT.store(metres, Ordering::Relaxed);
}

/// Sets what the hold keeps the scale at.
pub(super) fn set_want(w: Want) {
    let (mode, v) = match w {
        Want::Nothing => (0, 0.0),
        Want::Exact(v) => (1, v),
        Want::Repair(v) => (2, v),
    };
    VALUE.store(v.to_bits(), Ordering::Relaxed);
    MODE.store(mode, Ordering::Release);
}

fn current_want() -> Want {
    let mode = MODE.load(Ordering::Acquire);
    let v = f32::from_bits(VALUE.load(Ordering::Relaxed));
    match mode {
        1 => Want::Exact(v),
        2 => Want::Repair(v),
        _ => Want::Nothing,
    }
}

fn since_start_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn describe(w: Want) -> String {
    match w {
        Want::Nothing => "nothing asked".to_owned(),
        Want::Exact(v) => format!("held at {v}"),
        Want::Repair(v) => format!("title's own, a broken value is put back to {v}"),
    }
}

/// One look at the title's scale: a correction when the title replaced it,
/// and the scale in force said once in 30 seconds at most. Cheap when
/// nothing is installed: three relaxed loads.
pub(super) fn once() {
    let at = SCALE_AT.load(Ordering::Relaxed);
    if at == 0 {
        return;
    }
    let w = current_want();
    // SAFETY: the global the table names, in the image at `at` (installed
    // after the table's bytes were compared, before the title ran): a f32,
    // read as the u32 the title's own stores make it.
    let bits = unsafe { (at as *const u32).read_volatile() };
    if enabled()
        && let Some(put) = decide(w, f32::from_bits(bits))
    {
        // SAFETY: as above; the same width and alignment the title stores
        // with.
        unsafe { (at as *mut u32).write_volatile(put.to_bits()) };
        MADE.fetch_add(1, Ordering::Relaxed);
        LAST_FOUND.store(bits, Ordering::Relaxed);
        if say(&SAID) {
            tracing::info!(
                "lod: world LOD scale put back to {put} (the title had {}; held: {})",
                f32::from_bits(bits),
                describe(w)
            );
        }
    }
    let now = since_start_ms();
    let last = LAST_REPORT.load(Ordering::Relaxed);
    let last = (last != u64::MAX).then_some(last);
    if !report_due(now, last)
        || LAST_REPORT
            .compare_exchange(last.unwrap_or(u64::MAX), now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    // SAFETY: as above.
    let in_force = f32::from_bits(unsafe { (at as *const u32).read_volatile() });
    let metres_at = METRES_AT.load(Ordering::Relaxed);
    let metres = if metres_at == 0 {
        f32::NAN
    } else {
        // SAFETY: the metres global the table names, a f32, read only.
        f32::from_bits(unsafe { (metres_at as *const u32).read_volatile() })
    };
    tracing::info!(
        "lod: world LOD scale in force {in_force}, detail distance {metres} m; {}{}; corrected {} time(s){}",
        describe(w),
        if enabled() { "" } else { " (LARP_LOD_HOLD=0: not held)" },
        MADE.load(Ordering::Relaxed),
        match MADE.load(Ordering::Relaxed) {
            0 => String::new(),
            _ => format!(", last time over {}", f32::from_bits(LAST_FOUND.load(Ordering::Relaxed))),
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_value_is_held_exactly_and_corrected_only_when_it_differs() {
        let w = want(Some(0.75), Some(1.0));
        assert_eq!(w, Want::Exact(0.75));
        // The title's start-up stored 1.0, a subsystem init 0.0.
        assert_eq!(decide(w, 1.0), Some(0.75));
        assert_eq!(decide(w, 0.0), Some(0.75));
        assert_eq!(decide(w, f32::NAN), Some(0.75));
        assert_eq!(decide(w, 0.75), None);
    }

    #[test]
    fn at_default_only_an_impossible_scale_is_repaired() {
        let w = want(None, Some(0.5));
        assert_eq!(w, Want::Repair(0.5));
        assert_eq!(decide(w, 0.0), Some(0.5));
        assert_eq!(decide(w, -1.0), Some(0.5));
        assert_eq!(decide(w, f32::NAN), Some(0.5));
        assert_eq!(decide(w, f32::INFINITY), Some(0.5));
        // The title's own 1.0 (its LOD start-up) and any scale it chose stay.
        assert_eq!(decide(w, 1.0), None);
        assert_eq!(decide(w, 0.25), None);
    }

    #[test]
    fn at_default_a_block_without_a_scale_repairs_to_the_start_up_value() {
        assert_eq!(want(None, None), Want::Repair(1.0));
        assert_eq!(want(None, Some(0.0)), Want::Repair(1.0));
        assert_eq!(want(None, Some(f64::NAN)), Want::Repair(1.0));
        assert_eq!(want(None, Some(40.0)), Want::Repair(1.0));
    }

    #[test]
    fn an_unusable_asked_value_holds_nothing() {
        assert_eq!(want(Some(0.0), Some(1.0)), Want::Nothing);
        assert_eq!(want(Some(-2.0), Some(1.0)), Want::Nothing);
        assert_eq!(decide(Want::Nothing, 0.0), None);
        // The option's largest value is still a scale.
        assert_eq!(want(Some(4.0), None), Want::Exact(4.0));
        assert_eq!(want(Some(4.5), None), Want::Nothing);
    }

    #[test]
    fn the_report_comes_first_then_every_thirty_seconds() {
        assert!(report_due(0, None));
        assert!(!report_due(29_999, Some(0)));
        assert!(report_due(30_000, Some(0)));
        assert!(!report_due(10, Some(100)));
        assert!(report_due(90_000, Some(40_000)));
    }

    #[test]
    fn corrections_are_said_sixteen_times_a_run() {
        let said = AtomicU8::new(0);
        for i in 0..16 {
            assert!(say(&said), "line {i}");
        }
        assert!(!say(&said));
        assert_eq!(said.load(Ordering::Relaxed), 16);
    }

    #[test]
    fn the_hold_is_on_unless_switched_off() {
        assert!(enabled_by(None));
        assert!(enabled_by(Some("1")));
        assert!(enabled_by(Some("")));
        assert!(enabled_by(Some("on")));
        assert!(!enabled_by(Some("0")));
        assert!(!enabled_by(Some(" Off ")));
        assert!(!enabled_by(Some("false")));
        assert!(!enabled_by(Some("NO")));
    }

    #[test]
    fn nothing_is_touched_before_the_addresses_are_installed() {
        // `once` returns at the first load while no global is installed.
        once();
        assert_eq!(SCALE_AT.load(Ordering::Relaxed), 0);
    }
}
