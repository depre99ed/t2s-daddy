//! The game process's own figures for the F9 strip: its share of the processor, its memory and the
//! local time. Each is one cheap system call (the process's times, its working set, the clock),
//! made on the strip's painting thread at most twice a second, and only while the strip shows it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The shortest while between two readings of the process's times: a share over less is noise.
const AT_MOST_EVERY: Duration = Duration::from_millis(500);

/// The last reading: when, the process's processor time then (100 ns), and the share it gave.
struct Times {
    at: Instant,
    busy: u64,
    share: Option<f32>,
}

static TIMES: Mutex<Option<Times>> = Mutex::new(None);

/// The process's processor time so far (kernel and user, all its threads), in 100 ns.
fn process_time() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, exited, kernel, user] = &mut t;
    // SAFETY: the process's own pseudo handle and four FILETIMEs of ours.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) } != 0;
    let value = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    ok.then(|| value(&t[2]) + value(&t[3]))
}

/// The machine's logical processors, all groups.
fn processors() -> u32 {
    use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
    // SAFETY: a plain query.
    let n = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    if n > 0 { n } else { std::thread::available_parallelism().map_or(1, |n| n.get() as u32) }
}

/// The share of the whole processor (all its logical processors) the game used since `before`,
/// in percent, as the task manager counts it.
fn share(busy: u64, before: u64, wall: Duration, processors: u32) -> f32 {
    let wall_100ns = wall.as_nanos() as f64 / 100.0;
    if wall_100ns <= 0.0 || processors == 0 {
        return 0.0;
    }
    (busy.saturating_sub(before) as f64 / wall_100ns / f64::from(processors) * 100.0).clamp(0.0, 100.0) as f32
}

/// The game's share of the processor over the last half second or more, in percent; none at the
/// first reading (there is nothing to weigh it against yet).
pub(crate) fn cpu() -> Option<f32> {
    let now = Instant::now();
    let mut held = TIMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = held.as_ref()
        && now.duration_since(t.at) < AT_MOST_EVERY
    {
        return t.share;
    }
    let busy = process_time()?;
    let share = held.as_ref().map(|t| share(busy, t.busy, now.duration_since(t.at), processors()));
    *held = Some(Times { at: now, busy, share });
    share
}

/// The game's memory in the PC's RAM now (its working set), in bytes.
pub(crate) fn ram() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: an all-zero counters structure is valid; it is ours and its size is given.
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the process's own pseudo handle and our structure.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0;
    (ok && c.WorkingSetSize > 0).then_some(c.WorkingSetSize as u64)
}

/// The local time as the strip shows it: `HH:MM`.
pub(crate) fn clock() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: an all-zero SYSTEMTIME is valid; GetLocalTime fills it.
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

/// A time played as the strip shows it: `12 min` under an hour, else `1 h 05`.
pub(crate) fn played(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

#[cfg(test)]
#[test]
fn the_game_figures_read_as_the_strip_shows_them() {
    // Half of one of eight processors over a second: 6.25 % of the whole.
    assert_eq!(share(5_000_000, 0, Duration::from_secs(1), 8), 6.25);
    assert_eq!(share(0, 10, Duration::from_secs(1), 8), 0.0);
    assert_eq!(share(1_000_000_000, 0, Duration::from_secs(1), 1), 100.0);
    assert_eq!(played(Duration::from_secs(59)), "0 min");
    assert_eq!(played(Duration::from_secs(12 * 60 + 30)), "12 min");
    assert_eq!(played(Duration::from_secs(3600 + 5 * 60)), "1 h 05");
    let c = clock();
    assert_eq!(c.len(), 5);
    assert_eq!(&c[2..3], ":");
    assert!(ram().is_some_and(|b| b > 0));
    assert!(process_time().is_some());
    // The first reading has nothing to weigh against; a second one too soon gives the same.
    let first = cpu();
    assert_eq!(cpu(), first);
}
