//! The card's power draw in watts and its temperature, for the F9 strip: NVIDIA's management
//! library (`nvml.dll`, put in System32 by the driver), loaded the first time the strip asks, on
//! the strip's own painting thread. One query of each twice a second while the strip shows them;
//! none on another card's driver, where the strip leaves the figures out.

use std::sync::Mutex;

type Init = unsafe extern "system" fn() -> i32;
type Handle = unsafe extern "system" fn(u32, *mut *mut std::ffi::c_void) -> i32;
type Power = unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32;
type Temperature = unsafe extern "system" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32;

struct Nvml {
    device: usize,
    power: Power,
    /// `nvmlDeviceGetTemperature`, if the library has it.
    temperature: Option<Temperature>,
}

/// `NVML_TEMPERATURE_GPU`: the card's own sensor.
const TEMPERATURE_GPU: u32 = 0;

/// `None` until asked; `Some(None)` when there is no such library or card.
static NVML: Mutex<Option<Option<Nvml>>> = Mutex::new(None);

fn load() -> Option<Nvml> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut dir = [0u16; 260];
    // SAFETY: a buffer of ours and its length.
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() {
        return None;
    }
    // System32's own copy, by its full path: never one found elsewhere.
    let path: Vec<u16> = dir[..n].iter().copied().chain("\\nvml.dll".encode_utf16()).chain([0]).collect();
    // SAFETY: a zero-ended path; the library stays loaded for the process's life.
    let module = unsafe { LoadLibraryW(path.as_ptr()) };
    if module.is_null() {
        return None;
    }
    // SAFETY: the exports by their documented names and signatures.
    unsafe {
        let init: Init = std::mem::transmute(GetProcAddress(module, c"nvmlInit_v2".as_ptr().cast())?);
        let handle: Handle = std::mem::transmute(GetProcAddress(module, c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast())?);
        let power: Power = std::mem::transmute(GetProcAddress(module, c"nvmlDeviceGetPowerUsage".as_ptr().cast())?);
        let temperature: Option<Temperature> =
            GetProcAddress(module, c"nvmlDeviceGetTemperature".as_ptr().cast()).map(|f| std::mem::transmute(f));
        if init() != 0 {
            return None;
        }
        let mut device = std::ptr::null_mut();
        if handle(0, &mut device) != 0 || device.is_null() {
            return None;
        }
        Some(Nvml { device: device as usize, power, temperature })
    }
}

/// NVIDIA's library, loaded the first time.
fn with<R>(f: impl FnOnce(&Nvml) -> Option<R>) -> Option<R> {
    let mut held = NVML.lock().unwrap_or_else(|e| e.into_inner());
    let nvml = held.get_or_insert_with(|| {
        let loaded = load();
        tracing::debug!(found = loaded.is_some(), "F9 strip: the card's power and temperature from nvml.dll");
        loaded
    });
    f(nvml.as_ref()?)
}

/// The card's temperature now, in degrees Celsius, when NVIDIA's library tells it.
pub(crate) fn temperature() -> Option<f32> {
    with(|nvml| {
        let read = nvml.temperature?;
        let mut celsius = 0u32;
        // SAFETY: the device handle NVML gave, its sensor's number, and a u32 of ours.
        let ok = unsafe { read(nvml.device as *mut _, TEMPERATURE_GPU, &mut celsius) } == 0;
        (ok && celsius > 0).then_some(celsius as f32)
    })
}

/// The card's draw now, in watts, when NVIDIA's library tells it.
pub(crate) fn watts() -> Option<f32> {
    with(watts_of)
}

fn watts_of(nvml: &Nvml) -> Option<f32> {
    let mut milliwatts = 0u32;
    // SAFETY: the device handle NVML gave, and a u32 of ours.
    let ok = unsafe { (nvml.power)(nvml.device as *mut _, &mut milliwatts) } == 0;
    (ok && milliwatts > 0).then(|| milliwatts as f32 / 1000.0)
}
