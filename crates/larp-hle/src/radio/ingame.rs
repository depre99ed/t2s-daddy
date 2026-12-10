//! The folder music inside the game's own mixer (`LARP_RADIO_MUSIC_INGAME`, on by default).
//!
//! The player's thread (`folder.rs`) decodes and resamples to the mixer's rate (48 kHz) into
//! this ring; the mixer's output step (`gameinput/haptics.rs::radio_step`) reads one frame
//! (256 samples) from it and **adds** it to the radio's group, after the game's own radio has been
//! faded out there. From then on the sound goes through the rest of the game's chain (sends,
//! master, the final rendering) as the game's radio does.
//!
//! The ring has one writer (the player's thread) and one reader (the mixer's thread). It takes
//! no lock and makes no allocation after [`Ring::new`]; when it holds nothing the reader leaves
//! the group as it is (silence from us, never a wait). The volume, the fades in and out and the
//! pauses are the gain the volume thread (`drive.rs`) already writes: the reader moves to it
//! sample by sample, so a fade is heard when it happens, not 150 ms later. The level is fixed:
//! nothing here adapts to the game.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// The mixer's rate (`gameinput/haptics.rs::RATE`).
pub(crate) const MIXER_RATE: f32 = 48_000.0;
/// The ring's size in frames (a power of two): about 680 ms at 48 kHz.
const CAPACITY: usize = 32_768;
/// How much the player keeps queued ahead of the mixer, in frames (150 ms).
pub(crate) const AHEAD: usize = 7_200;
/// Below this the sum is left as it is; above it the peaks are rounded off toward 1.
const KNEE: f32 = 0.8;

/// The sum of the game's sound and ours, with a soft limit: unchanged up to [`KNEE`], then a
/// smooth curve (same slope at the knee) that never goes above 1.
pub(crate) fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let room = 1.0 - KNEE;
    (KNEE + room * ((a - KNEE) / room).tanh()).copysign(x)
}

/// A one-writer, one-reader ring of stereo frames.
pub(crate) struct Ring {
    left: Box<[AtomicU32]>,
    right: Box<[AtomicU32]>,
    /// Frames written and read since the start (never wrap in practice, they are 64 bits).
    write: AtomicU64,
    read: AtomicU64,
    /// What the reader drops: everything written before this position (a skip, a pause).
    skip_to: AtomicU64,
    /// The gain the music is to be heard at (written by the volume thread).
    gain: Arc<AtomicU32>,
    /// The gain the reader has reached (reader only).
    level: AtomicU32,
    /// The reader is inside (two readers would tear the position).
    busy: AtomicBool,
    stats: Stats,
}

/// What the probe reports (all relaxed counters; the reader adds, the probe takes).
#[derive(Default)]
struct Stats {
    calls: AtomicU64,
    /// Frames the group asked for while the music was audible and the ring had less.
    short: AtomicU64,
    /// The group's channel count, as last seen.
    channels: AtomicU32,
    /// Sum of squares of the group's two first channels before / after our mix, in 2^-20 units.
    before: AtomicU64,
    after: AtomicU64,
    samples: AtomicU64,
}

/// One second of the probe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Second {
    pub calls: u64,
    pub short: u64,
    pub channels: u32,
    pub queued: usize,
    /// RMS of the group (first two channels) before and after the music is added.
    pub before: f32,
    pub after: f32,
}

const FIXED: f64 = (1u64 << 20) as f64;

impl Ring {
    pub(crate) fn new(gain: Arc<AtomicU32>) -> Ring {
        Ring::with_capacity(CAPACITY, gain)
    }

    fn with_capacity(capacity: usize, gain: Arc<AtomicU32>) -> Ring {
        assert!(capacity.is_power_of_two());
        let make = || (0..capacity).map(|_| AtomicU32::new(0)).collect::<Box<[_]>>();
        Ring {
            left: make(),
            right: make(),
            write: AtomicU64::new(0),
            read: AtomicU64::new(0),
            skip_to: AtomicU64::new(0),
            gain,
            level: AtomicU32::new(0),
            busy: AtomicBool::new(false),
            stats: Stats::default(),
        }
    }

    fn mask(&self) -> u64 {
        self.left.len() as u64 - 1
    }

    /// Frames waiting for the reader (what a flush dropped is not counted, whether the reader
    /// has moved past it yet or not).
    pub(crate) fn queued(&self) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let r = self.read.load(Ordering::Acquire).max(self.skip_to.load(Ordering::Acquire));
        w.saturating_sub(r).min(self.left.len() as u64) as usize
    }

    /// Writer: how many frames fit now.
    pub(crate) fn room(&self) -> usize {
        self.left.len() - self.queued()
    }

    /// Writer: appends what fits of `frames`; the number taken.
    pub(crate) fn push(&self, frames: &[[f32; 2]]) -> usize {
        let n = frames.len().min(self.room());
        let w = self.write.load(Ordering::Relaxed);
        for (i, f) in frames[..n].iter().enumerate() {
            let at = ((w + i as u64) & self.mask()) as usize;
            self.left[at].store(f[0].to_bits(), Ordering::Relaxed);
            self.right[at].store(f[1].to_bits(), Ordering::Relaxed);
        }
        self.write.store(w + n as u64, Ordering::Release);
        n
    }

    /// Writer: what is queued is never heard (a skip, a pause); what is pushed after is.
    pub(crate) fn flush(&self) {
        self.skip_to.store(self.write.load(Ordering::Relaxed), Ordering::Release);
    }

    /// Reader, on the XMA decoder thread (`xma.rs`, which never runs together with [`Ring::mix`]):
    /// the next frame, `None` when there is none. No lock, no allocation.
    pub(crate) fn pop(&self) -> Option<[f32; 2]> {
        let read = self.read.load(Ordering::Relaxed).max(self.skip_to.load(Ordering::Acquire));
        let write = self.write.load(Ordering::Acquire);
        if read >= write {
            self.read.store(read, Ordering::Release);
            return None;
        }
        let at = (read & self.mask()) as usize;
        let frame = [f32::from_bits(self.left[at].load(Ordering::Relaxed)), f32::from_bits(self.right[at].load(Ordering::Relaxed))];
        self.read.store(read + 1, Ordering::Release);
        Some(frame)
    }

    /// The gain the music is to be heard at (0 to 1): the volume and the fades, as the volume
    /// thread writes them.
    pub(crate) fn gain_target(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /// Reader, on the mixer's thread: adds the music to the frame of the group's first two
    /// channels (`right` is `None` for a group of one channel: both sides are mixed down into
    /// it). Both slices are the frame's length. Nothing is allocated and nothing waits.
    pub(crate) fn mix(&self, left: &mut [f32], mut right: Option<&mut [f32]>, probe: bool) {
        if self.busy.swap(true, Ordering::Acquire) {
            return;
        }
        let len = left.len();
        let target = f32::from_bits(self.gain.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let level = f32::from_bits(self.level.load(Ordering::Relaxed));
        self.stats.calls.fetch_add(1, Ordering::Relaxed);
        let before = if probe { Self::energy(left, right.as_deref()) } else { 0.0 };
        if target > 0.0 || level > 0.0 {
            let mut read = self.read.load(Ordering::Relaxed).max(self.skip_to.load(Ordering::Acquire));
            let write = self.write.load(Ordering::Acquire);
            let n = (write.saturating_sub(read)).min(len as u64) as usize;
            if n < len {
                self.stats.short.fetch_add(1, Ordering::Relaxed);
            }
            for i in 0..n {
                let at = (read & self.mask()) as usize;
                read += 1;
                let (l, r) = (f32::from_bits(self.left[at].load(Ordering::Relaxed)), f32::from_bits(self.right[at].load(Ordering::Relaxed)));
                let g = level + (target - level) * (i + 1) as f32 / len as f32;
                match right.as_deref_mut() {
                    Some(right) => {
                        left[i] = soft_limit(left[i] + l * g);
                        right[i] = soft_limit(right[i] + r * g);
                    }
                    None => left[i] = soft_limit(left[i] + 0.5 * (l + r) * g),
                }
            }
            self.read.store(read, Ordering::Release);
            // The gain reached at the last sample mixed: with nothing to play it does not move
            // (the music comes in by a rise, not by a step).
            if n > 0 {
                self.level.store((level + (target - level) * n as f32 / len as f32).to_bits(), Ordering::Relaxed);
            }
        }
        if probe {
            let after = Self::energy(left, right.as_deref());
            let channels = if right.is_some() { 2 } else { 1 };
            self.stats.before.fetch_add((f64::from(before) * FIXED) as u64, Ordering::Relaxed);
            self.stats.after.fetch_add((f64::from(after) * FIXED) as u64, Ordering::Relaxed);
            self.stats.samples.fetch_add((len * channels) as u64, Ordering::Relaxed);
        }
        self.busy.store(false, Ordering::Release);
    }

    fn energy(left: &[f32], right: Option<&[f32]>) -> f32 {
        let sum = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
        sum(left) + right.map_or(0.0, sum)
    }

    /// The group's channel count (the hook tells it, for the probe).
    pub(crate) fn note_channels(&self, channels: usize) {
        self.stats.channels.store(channels as u32, Ordering::Relaxed);
    }

    /// The probe's second since the last call (counters go back to zero).
    pub(crate) fn take_second(&self) -> Second {
        let s = &self.stats;
        let samples = s.samples.swap(0, Ordering::Relaxed).max(1) as f64;
        let rms = |sum: u64| ((sum as f64 / FIXED) / samples).sqrt() as f32;
        Second {
            calls: s.calls.swap(0, Ordering::Relaxed),
            short: s.short.swap(0, Ordering::Relaxed),
            channels: s.channels.load(Ordering::Relaxed),
            queued: self.queued(),
            before: rms(s.before.swap(0, Ordering::Relaxed)),
            after: rms(s.after.swap(0, Ordering::Relaxed)),
        }
    }
}

/// The ring the mixer's hook reads (set once, when the folder's player starts in the game).
static RING: OnceLock<Arc<Ring>> = OnceLock::new();

/// The folder player's ring is the mixer's from now on.
pub(crate) fn install(ring: Arc<Ring>) {
    if RING.set(ring).is_err() {
        tracing::warn!("radio music: a second folder player asked to play in the game's mixer; the first stays");
    }
}

/// The player's ring, once the folder's player runs in the game (`None` before, and with Spotify).
pub(crate) fn ring() -> Option<&'static Ring> {
    RING.get().map(|r| &**r)
}

/// From the mixer's output step, for the radio's group: adds the music to its buffers.
///
/// # Safety
/// `buffers` points at `channels` channel pointers of a group of the title's mixer, each null or
/// holding `frame` floats, valid during the output step, which nothing else touches.
pub(crate) unsafe fn mix_into_group(buffers: *const *mut f32, channels: usize, frame: usize, probe: bool) {
    let Some(ring) = RING.get() else { return };
    if channels == 0 {
        return;
    }
    if probe {
        ring.note_channels(channels);
    }
    // SAFETY: as the caller says; the two channels are different buffers.
    unsafe {
        let first = std::ptr::read_volatile(buffers);
        if first.is_null() {
            return;
        }
        let second = if channels >= 2 { std::ptr::read_volatile(buffers.add(1)) } else { std::ptr::null_mut() };
        let left = std::slice::from_raw_parts_mut(first, frame);
        let right = (!second.is_null() && second != first).then(|| std::slice::from_raw_parts_mut(second, frame));
        ring.mix(left, right, probe);
    }
}

/// The probe's line for the second that went by (`None`: the music is not in the mixer).
pub(crate) fn probe_line() -> Option<String> {
    let s = RING.get()?.take_second();
    let db = |x: f32| 20.0 * x.max(1e-6).log10();
    Some(format!(
        "radio probe: in-game mix: group of {} channel(s), {} calls/s (so {:.0} Hz at 256 samples), {} short, {} frames queued, level {:.0} dB before / {:.0} dB after",
        s.channels,
        s.calls,
        s.calls as f32 * 256.0,
        s.short,
        s.queued,
        db(s.before),
        db(s.after)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(capacity: usize, gain: f32) -> (Ring, Arc<AtomicU32>) {
        let g = Arc::new(AtomicU32::new(gain.to_bits()));
        (Ring::with_capacity(capacity, Arc::clone(&g)), g)
    }

    #[test]
    fn an_empty_ring_leaves_the_group_as_it_is() {
        let (ring, _) = ring(1024, 1.0);
        let (mut l, mut r) = (vec![0.25f32; 256], vec![-0.5f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.iter().all(|&x| x == 0.25) && r.iter().all(|&x| x == -0.5));
        assert_eq!(ring.queued(), 0);
        assert_eq!(ring.take_second().short, 1, "the probe sees that the music ran short");
    }

    #[test]
    fn the_music_is_added_to_what_the_group_carries() {
        let (ring, _) = ring(1024, 1.0);
        ring.push(&vec![[0.1, -0.2]; 256]);
        let (mut l, mut r) = (vec![0.3f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        // The gain went from 0 to 1 over the frame, then stays.
        assert!((l[255] - 0.4).abs() < 1e-6 && (r[255] + 0.2).abs() < 1e-6, "{} {}", l[255], r[255]);
        assert!(l[0] < l[255] && l[0] > 0.3, "the first sample has only started to rise: {}", l[0]);
        ring.push(&vec![[0.1, -0.2]; 256]);
        let (mut l, mut r) = (vec![0.3f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.iter().all(|&x| (x - 0.4).abs() < 1e-6) && r.iter().all(|&x| (x + 0.2).abs() < 1e-6));
        assert_eq!(ring.queued(), 0);
    }

    #[test]
    fn a_group_of_one_channel_gets_the_two_sides_mixed_down() {
        let (ring, _) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        ring.push(&vec![[0.2, 0.4]; 4]);
        let mut l = vec![0.0f32; 4];
        ring.mix(&mut l, None, false);
        assert!(l.iter().all(|&x| (x - 0.3).abs() < 1e-6), "{l:?}");
    }

    #[test]
    fn a_short_ring_gives_what_it_has_then_silence() {
        let (ring, _) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        ring.push(&[[0.5, 0.5]; 100]);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l[..100].iter().all(|&x| x == 0.5));
        assert!(l[100..].iter().all(|&x| x == 0.0) && r[100..].iter().all(|&x| x == 0.0));
        assert_eq!(ring.take_second().short, 1);
    }

    #[test]
    fn the_sum_is_never_clipped_but_rounded_off() {
        assert_eq!(soft_limit(0.5), 0.5);
        assert_eq!(soft_limit(-0.8), -0.8);
        let mut last = 0.0;
        for k in 0..400 {
            let x = k as f32 * 0.01;
            let y = soft_limit(x);
            assert!(y <= 1.0 && y >= last, "{x} -> {y}");
            last = y;
        }
        assert!((soft_limit(-3.0) + soft_limit(3.0)).abs() < 1e-6, "symmetric");
        // Two loud sounds added.
        let (ring, _) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        ring.push(&[[0.9, -0.9]; 8]);
        let (mut l, mut r) = (vec![0.9f32; 8], vec![-0.9f32; 8]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.iter().all(|&x| x < 1.0 && x > 0.9) && r.iter().all(|&x| x > -1.0 && x < -0.9));
    }

    #[test]
    fn the_fade_moves_sample_by_sample_to_the_gain_and_silence_is_silence() {
        let (ring, gain) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        gain.store(0.0f32.to_bits(), Ordering::Relaxed);
        ring.push(&vec![[0.5, 0.5]; 512]);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.windows(2).all(|w| w[1] <= w[0]), "a fall, not a step");
        assert_eq!(l[255], 0.0);
        assert!(l[0] > 0.49);
        // Gain and level at 0: nothing is read, nothing is heard, the music waits.
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.iter().all(|&x| x == 0.0));
        assert_eq!(ring.queued(), 256, "the second frame is still there for when the music comes back");
        // And it comes back by a rise.
        gain.store(1.0f32.to_bits(), Ordering::Relaxed);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l.windows(2).all(|w| w[1] >= w[0]) && l[0] < 0.01 && l[255] > 0.49, "{} {}", l[0], l[255]);
    }

    #[test]
    fn a_flush_drops_what_was_queued_and_keeps_what_comes_after() {
        let (ring, _) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        ring.push(&[[0.7, 0.7]; 300]);
        ring.flush();
        assert_eq!(ring.queued(), 0, "dropped frames do not count, so the player carries on at once");
        ring.push(&[[0.1, 0.1]; 50]);
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        ring.mix(&mut l, Some(&mut r), false);
        assert!(l[..50].iter().all(|&x| (x - 0.1).abs() < 1e-6), "{:?}", &l[..4]);
        assert!(l[50..].iter().all(|&x| x == 0.0));
        assert_eq!(ring.queued(), 0);
    }

    #[test]
    fn the_ring_takes_only_what_fits_and_wraps_around() {
        let (ring, _) = ring(8, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        let ramp: Vec<[f32; 2]> = (0..12).map(|i| [i as f32 * 0.01; 2]).collect();
        assert_eq!(ring.push(&ramp), 8);
        assert_eq!((ring.room(), ring.queued()), (0, 8));
        let mut l = vec![0.0f32; 5];
        ring.mix(&mut l, None, false);
        assert_eq!(ring.room(), 5);
        assert_eq!(ring.push(&ramp[8..]), 4);
        let mut l = vec![0.0f32; 7];
        ring.mix(&mut l, None, false);
        let expected: Vec<f32> = [5, 6, 7, 8, 9, 10, 11].iter().map(|&i| i as f32 * 0.01).collect();
        assert!(l.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-6), "{l:?}");
    }

    #[test]
    fn the_probe_measures_before_and_after() {
        let (ring, _) = ring(1024, 1.0);
        ring.level.store(1.0f32.to_bits(), Ordering::Relaxed);
        ring.note_channels(2);
        ring.push(&[[0.5, 0.5]; 256]);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        ring.mix(&mut l, Some(&mut r), true);
        let s = ring.take_second();
        assert_eq!((s.calls, s.channels), (1, 2));
        assert!(s.before < 1e-4 && (s.after - 0.5).abs() < 1e-3, "{s:?}");
    }
}
