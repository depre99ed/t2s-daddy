// DLSS-NR (NVIDIA DLSS "neural rendering") after the upscaler.
//
// Ported from larp-frontier by cuddlyblanket (https://github.com/cuddlyblanket/larp-frontier),
// file crates/larp-gpu/src/nr.rs as introduced in commit b6ecdc4 ("DLSS 5 neural rendering, DLSS
// presets and HDR in the launcher") and unchanged at release v2026.12.07-RC3 (commit 35de84c).
// Copyright (C) 2026 cuddlyblanket and the larp-frontier contributors.
// Modifications for T2's Daddy, 2026-12-09: switch names and parsing (letters for the look and the
// network, `LARP_DLSS_NR_PRESET` kept as an alias), a light default preset, an optional model
// folder (`LARP_DLSS_NR_PATH`), a one-line notice when DLSS is not the upscaler, unit tests.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU General Public License as published by the Free Software Foundation, either version 3 of the
// License, or (at your option) any later version. It is distributed WITHOUT ANY WARRANTY; see the
// GNU General Public License (the file LICENSE at the root of this repository) for more details.

//! DLSS-NR, NVIDIA's 3D-guided neural rendering, on the upscaled picture:
//! NVIDIA's model (`nvngx_dlssnr.dll`, as shipped with RTX Remix 1.6; looked
//! for by NGX in its model folders: `LARP_DLSS_PATH` / `dlss\` beside the
//! program, and `LARP_DLSS_NR_PATH` when set) re-lights and re-shades the
//! frame from its colour, motion vectors and depth. Run where DLSS's
//! evaluation succeeded (`crate::dlss::dispatch`), before the sharpening:
//! the upscaled picture is copied, the copy is the model's colour and the
//! title's output its output, as NIS's pass does (`crate::sharpen`).
//!
//! The feature goes through NGX's core like DLSS. Its parameter names are
//! the model's own (`DLSSNR.*`, as RTX Remix's `rtx_ngx_wrapper.cpp` sets
//! them); its feature number is not in the public SDK, so the free numbers
//! after Ray Reconstruction's (14 to 18) are tried at its first making, and
//! the one that makes it is kept (`LARP_DLSS_NR_FEATURE` names it).
//!
//! Off by default: without `LARP_DLSS_NR=1` nothing here runs (no model
//! folder added to NGX, no feature, no copy, no pass). Read once at start.
//! Switches: `LARP_DLSS_NR=1` on; `LARP_DLSS_NR_INTENSITY`,
//! `_STRUCTURE`, `_TONE`, `_SKIN` (0 to 1); `_MODEL` (`a`, `b`, `c`, or
//! `0` to `2`: NVIDIA's three looks); `_NETWORK` (`a` full, `b` lighter;
//! `_PRESET` is the same switch under larp-frontier's name); `_AUTOMASK`
//! (`1`: the model finds characters itself); `_PATH` (a folder holding
//! `nvngx_dlssnr.dll`). With only `LARP_DLSS_NR=1` the light preset
//! applies ([`LIGHT`]). Any failure (no model, a card or driver without
//! the feature, NGX refusing it) logs one line and the run goes on
//! without it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, ACCESS_SHADER_RESOURCE, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS};
use crate::dlss::{Map, Ngx, Params, succeeded};
use crate::host::HostList;

const FIRST: [u32; 6] = [0; 6];

/// The settings, read once.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    intensity: f32,
    structure: f32,
    tone: f32,
    skin: f32,
    /// NVIDIA's look, `DLSSNR.Style`: 0, 1, 2 for A, B, C.
    model: i32,
    /// The network, `DLSSNR.Hint.Render.Preset`: 1 for A (full), 2 for B (lighter).
    network: u32,
    auto_mask: bool,
    feature: Option<u32>,
    folder: Option<String>,
}

/// The light preset, what `LARP_DLSS_NR=1` alone gives: the lighter network
/// (B), look C, a third of the model's picture, characters found by the
/// model. Structure, tone and skin are those of the last larp-frontier
/// setup used here (0.5, 0.3, 0.5).
const LIGHT: Settings = Settings {
    intensity: 0.35,
    structure: 0.5,
    tone: 0.3,
    skin: 0.5,
    model: 2,
    network: 2,
    auto_mask: true,
    feature: None,
    folder: None,
};

fn number<T: std::str::FromStr>(var: &impl Fn(&str) -> Option<String>, name: &str, default: T) -> T {
    var(name).and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// A 0-to-1 strength (a value that is no number, or not finite, is the default).
fn strength(var: &impl Fn(&str) -> Option<String>, name: &str, default: f32) -> f32 {
    let v = number(var, name, default);
    if v.is_finite() { v.clamp(0.0, 1.0) } else { default }
}

/// The settings from the variables `var` gives; none when off.
fn parse(var: impl Fn(&str) -> Option<String>) -> Option<Settings> {
    let on = var("LARP_DLSS_NR")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
    if !on {
        return None;
    }
    let lower = |name: &str| var(name).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty());
    let model = match lower("LARP_DLSS_NR_MODEL").as_deref() {
        Some("a" | "0") => 0,
        Some("b" | "1") => 1,
        Some("c" | "2") => 2,
        _ => LIGHT.model,
    };
    let network = match lower("LARP_DLSS_NR_NETWORK").or_else(|| lower("LARP_DLSS_NR_PRESET")).as_deref() {
        Some("a" | "1") => 1,
        Some("b" | "2" | "default") => 2,
        _ => LIGHT.network,
    };
    let auto_mask = match lower("LARP_DLSS_NR_AUTOMASK").as_deref() {
        Some("0" | "off" | "false" | "no") => false,
        _ => LIGHT.auto_mask,
    };
    Some(Settings {
        intensity: strength(&var, "LARP_DLSS_NR_INTENSITY", LIGHT.intensity),
        structure: strength(&var, "LARP_DLSS_NR_STRUCTURE", LIGHT.structure),
        tone: strength(&var, "LARP_DLSS_NR_TONE", LIGHT.tone),
        skin: strength(&var, "LARP_DLSS_NR_SKIN", LIGHT.skin),
        model,
        network,
        auto_mask,
        feature: var("LARP_DLSS_NR_FEATURE").and_then(|v| v.trim().parse().ok()),
        folder: var("LARP_DLSS_NR_PATH").filter(|v| !v.trim().is_empty()).map(|v| v.trim().to_owned()),
    })
}

fn settings() -> Option<&'static Settings> {
    static S: OnceLock<Option<Settings>> = OnceLock::new();
    S.get_or_init(|| {
        let s = parse(|name| std::env::var(name).ok())?;
        tracing::info!(
            intensity = s.intensity,
            structure = s.structure,
            tone = s.tone,
            skin = s.skin,
            model = ["A", "B", "C"][s.model as usize],
            network = if s.network == 1 { "A" } else { "B" },
            auto_mask = s.auto_mask,
            folder = s.folder.as_deref().unwrap_or("(DLSS's model folder)"),
            "DLSS-NR: on (LARP_DLSS_NR); made at the first frame DLSS upscales (it needs DLSS or DLAA as the upscaler)"
        );
        Some(s)
    })
    .as_ref()
}

/// `LARP_DLSS_NR_SPLIT=1`: the right half of the picture is put back as it
/// was before neural rendering, to compare both on the same frame.
fn split() -> bool {
    static S: OnceLock<bool> = OnceLock::new();
    *S.get_or_init(|| std::env::var("LARP_DLSS_NR_SPLIT").is_ok_and(|v| v.trim() == "1"))
}

/// The folder `LARP_DLSS_NR_PATH` names, for NGX's model folders: none
/// when neural rendering is off, so NGX starts as without it.
pub(crate) fn extra_folder() -> Option<&'static str> {
    settings()?.folder.as_deref()
}

/// Whether neural rendering is asked for and has not given up.
pub(crate) fn on() -> bool {
    settings().is_some() && GIVEN_UP.get().is_none()
}

/// Said once when neural rendering is on but DLSS does not upscale this
/// run (`crate::dlss::prepare` refused, or another upscaler answers).
pub fn without_dlss(why: &str) {
    if settings().is_some() {
        give_up(format!("DLSS does not upscale this run ({why})"));
    }
}

/// Why it stopped for the run.
static GIVEN_UP: OnceLock<String> = OnceLock::new();

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!("DLSS-NR: off for this run, the game goes on without it: {why}");
    }
}

/// The feature number that made it (0: not found yet).
static FEATURE: AtomicU32 = AtomicU32::new(0);
static RUNS: AtomicU64 = AtomicU64::new(0);

/// A made feature, released when the last list that evaluated it has run.
struct Feature {
    handle: usize,
    params: usize,
    output: [u32; 2],
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else { return };
        let _held = crate::dlss::lock();
        // SAFETY: a handle and a map from the core that no list to run still uses.
        unsafe {
            (ngx.release)(self.handle as *mut c_void);
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

static MADE: Mutex<Option<Arc<Feature>>> = Mutex::new(None);
/// The copy of the upscaled picture the model reads.
static COPY: Mutex<Option<ID3D12Resource>> = Mutex::new(None);

/// Whether the core says the feature is there (`DLSSNR.Available`), said once.
fn available(ngx: &Ngx) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Relaxed) {
        return;
    }
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    if !succeeded(unsafe { (ngx.capability)(&mut caps) }) || caps.is_null() {
        return;
    }
    let map = Map { params: caps, layout: ngx.layout };
    tracing::info!(
        available = ?map.get_i32(c"DLSSNR.Available"),
        needs_newer_driver = ?map.get_i32(c"DLSSNR.NeedsUpdatedDriver"),
        init_result = ?map.get_i32(c"DLSSNR.FeatureInitResult"),
        "DLSS-NR: what NGX's core says of it"
    );
    // SAFETY: the capability map, ours to destroy.
    unsafe { (ngx.destroy)(caps) };
}

/// Makes the feature for an `output`-sized picture on `list`, trying the
/// feature numbers (module comment).
fn make(ngx: &Ngx, s: &Settings, list: *mut c_void, output: [u32; 2]) -> Option<Feature> {
    available(ngx);
    let found = FEATURE.load(Relaxed);
    let tries: Vec<u32> = match (found, s.feature) {
        (0, Some(f)) => vec![f],
        (0, None) => (14..=18).collect(),
        (f, _) => vec![f],
    };
    let mut last = 0;
    for feature in tries {
        let mut params = std::ptr::null_mut();
        // SAFETY: the export; it writes the map's pointer.
        let result = unsafe { (ngx.allocate)(&mut params) };
        if !succeeded(result) || params.is_null() {
            give_up(format!("no parameter map ({result:#x})"));
            return None;
        }
        let map = Map { params, layout: ngx.layout };
        map.set_u32(c"CreationNodeMask", 1);
        map.set_u32(c"VisibilityNodeMask", 1);
        map.set_u32(c"Width", output[0]);
        map.set_u32(c"Height", output[1]);
        map.set_u32(c"DLSSNR.Width", output[0]);
        map.set_u32(c"DLSSNR.Height", output[1]);
        map.set_i32(c"DLSSNR.Hint.Render.Preset", s.network as i32);
        map.set_i32(c"FreeMemOnReleaseFeature", 1);
        let mut handle = std::ptr::null_mut();
        // SAFETY: an open host list, a map of the core's and its out pointer.
        let result = unsafe { (ngx.create)(list, feature as i32, params, &mut handle) };
        if succeeded(result) && !handle.is_null() {
            if FEATURE.swap(feature, Relaxed) != feature {
                tracing::info!(feature, output = format_args!("{}x{}", output[0], output[1]), "DLSS-NR: made");
            }
            return Some(Feature { handle: handle as usize, params: params as usize, output });
        }
        last = result;
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
    }
    give_up(format!(
        "NGX made no DLSS-NR feature (last result {last:#x}); nvngx_dlssnr.dll is looked for in DLSS's model folder \
         (LARP_DLSS_PATH) and in LARP_DLSS_NR_PATH, and the card and driver must offer the feature"
    ));
    None
}

/// The model's copy of the picture, of `desc`'s size and format.
fn copy_for(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Option<ID3D12Resource> {
    let mut slot = COPY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = slot.as_ref() {
        // SAFETY: a live resource.
        let d = unsafe { c.GetDesc() };
        if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
            return Some(c.clone());
        }
    }
    let made_desc = D3D12_RESOURCE_DESC {
        MipLevels: 1,
        Alignment: 0,
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..*desc
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture in the common state.
    let result = unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &made_desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)
    };
    let made = match (result, made) {
        (Ok(()), Some(t)) => t,
        (result, _) => {
            give_up(format!("no copy of the picture ({}x{}: {result:?})", desc.Width, desc.Height));
            return None;
        }
    };
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
    *slot = Some(made.clone());
    Some(made)
}

/// What the upscaler's dispatch knows of the frame.
pub(crate) struct Frame {
    pub output: *mut c_void,
    pub depth: *mut c_void,
    pub vectors: *mut c_void,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub reset: bool,
    pub depth_inverted: bool,
}

/// Records the model over `frame.output` into `list`, after DLSS's
/// evaluation; the title's state is set again by its next draw.
pub(crate) fn record(list: &HostList, state: &mut crate::draw::State, ngx: &Ngx, frame: &Frame) {
    let Some(s) = settings() else { return };
    if GIVEN_UP.get().is_some() {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    // SAFETY: the host texture of the title's output, alive through this call.
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&frame.output) }) else { return };
    // SAFETY: a live resource.
    let desc = unsafe { output.GetDesc() };
    let Some(copy) = copy_for(&host.device, &desc) else { return };
    let raw = list.list.as_raw();
    let size = [desc.Width as u32, desc.Height];
    let feature = {
        let mut slot = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = slot.as_ref().filter(|f| f.output == size) {
            f.clone()
        } else {
            let made = {
                let _held = crate::dlss::lock();
                make(ngx, s, raw, size)
            };
            state.after_foreign(list);
            let Some(made) = made else { return };
            let made = Arc::new(made);
            // The one replaced goes once the lists that named it have run.
            if let Some(old) = slot.replace(made.clone()) {
                list.hold(Box::new(old));
            }
            made
        }
    };
    let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let [output_there, output_back] = crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    let [copy_there, copy_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
    let [read_there, read_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_SHADER_RESOURCE);
    crate::cardzones::own(list, "layer: DLSS-NR");
    let l = &list.list;
    // SAFETY: an open list; the output, live, and our copy, which the list keeps.
    unsafe {
        crate::barriers::record_textures(l, &[output_there, copy_there]);
        l.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(output), None);
        crate::barriers::record_textures(l, &[output_back, copy_back, read_there]);
    }
    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
    let result = {
        let _held = crate::dlss::lock();
        map.set_resource(c"DLSSNR.Color", copy.as_raw());
        map.set_resource(c"DLSSNR.Output", frame.output);
        map.set_resource(c"DLSSNR.MVec", frame.vectors);
        map.set_resource(c"DLSSNR.Depth", frame.depth);
        for (name, [x, y, w, h]) in [
            ("Color", [0, 0, size[0], size[1]]),
            ("Output", [0, 0, size[0], size[1]]),
            ("MVec", [0, 0, frame.render[0], frame.render[1]]),
            ("Depth", [0, 0, frame.render[0], frame.render[1]]),
        ] {
            let key = |part: &str| std::ffi::CString::new(format!("DLSSNR.{name}Subrect{part}")).unwrap_or_default();
            map.set_u32(&key("BaseX"), x);
            map.set_u32(&key("BaseY"), y);
            map.set_u32(&key("Width"), w);
            map.set_u32(&key("Height"), h);
        }
        let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
        map.set_f32(c"DLSSNR.MVecScaleX", scale(frame.vectors_scale[0]));
        map.set_f32(c"DLSSNR.MVecScaleY", scale(frame.vectors_scale[1]));
        map.set_f32(c"Jitter.Offset.X", frame.jitter[0]);
        map.set_f32(c"Jitter.Offset.Y", frame.jitter[1]);
        map.set_i32(c"DLSSNR.Reset", i32::from(frame.reset));
        map.set_i32(c"DLSSNR.DepthInverted", i32::from(frame.depth_inverted));
        map.set_i32(c"DLSSNR.Enabled", 1);
        map.set_f32(c"DLSSNR.Intensity", s.intensity);
        map.set_f32(c"DLSSNR.LocalStructureStrength", s.structure);
        map.set_f32(c"DLSSNR.LocalToneStrength", s.tone);
        map.set_f32(c"DLSSNR.SkinStructureStrength", if s.auto_mask { s.skin } else { 0.0 });
        map.set_i32(c"DLSSNR.Style", s.model);
        map.set_i32(c"DLSSNR.UseAutoMask", i32::from(s.auto_mask));
        // SAFETY: an open host list, a live feature and its map.
        unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
    };
    crate::barriers::record_textures(l, &[read_back]);
    if split() {
        let half = size[0] / 2;
        let right = D3D12_BOX { left: half, top: 0, front: 0, right: size[0], bottom: size[1], back: 1 };
        let [o_there, o_back] = crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_DEST);
        let [c_there, c_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_SOURCE);
        // SAFETY: an open list; the output, live, and our copy, which the list keeps.
        unsafe {
            crate::barriers::record_textures(l, &[o_there, c_there]);
            l.CopyTextureRegion(&location(output), half, 0, 0, &location(&copy), Some(&right));
            crate::barriers::record_textures(l, &[o_back, c_back]);
        }
    }
    list.keep(&copy);
    list.hold(Box::new(feature));
    state.after_foreign(list);
    if succeeded(result) {
        let n = RUNS.fetch_add(1, Relaxed);
        if n == 0 {
            tracing::info!(
                output = format_args!("{}x{}", size[0], size[1]),
                upscale = format_args!("{}x{}", frame.upscale[0], frame.upscale[1]),
                render = format_args!("{}x{}", frame.render[0], frame.render[1]),
                "DLSS-NR: first frame evaluated"
            );
        }
    } else {
        give_up(format!("an evaluation failed ({result:#x})"));
    }
}

/// For the settings menu and the log (empty when off).
pub fn status() -> String {
    if settings().is_none() {
        return String::new();
    }
    match GIVEN_UP.get() {
        Some(why) => format!("DLSS-NR is off: {why}."),
        None if RUNS.load(Relaxed) > 0 => "DLSS-NR runs.".to_owned(),
        None => "DLSS-NR waits for DLSS's first frame.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{LIGHT, Settings, parse};

    fn with(pairs: &[(&str, &str)]) -> Option<Settings> {
        parse(|name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned()))
    }

    #[test]
    fn off_unless_asked() {
        assert_eq!(with(&[]), None);
        for v in ["0", "off", "", "no", "2"] {
            assert_eq!(with(&[("LARP_DLSS_NR", v)]), None, "{v:?}");
        }
        // The other switches alone do not turn it on.
        assert_eq!(with(&[("LARP_DLSS_NR_INTENSITY", "1"), ("LARP_DLSS_NR_PATH", r"C:\nr")]), None);
    }

    #[test]
    fn on_alone_is_the_light_preset() {
        for v in ["1", "on", " ON \r\n", "true"] {
            assert_eq!(with(&[("LARP_DLSS_NR", v)]), Some(LIGHT), "{v:?}");
        }
        assert_eq!((LIGHT.network, LIGHT.model, LIGHT.intensity, LIGHT.auto_mask), (2, 2, 0.35, true));
    }

    #[test]
    fn values_are_read_clamped_and_letters_name_the_look_and_network() {
        let s = with(&[
            ("LARP_DLSS_NR", "1"),
            ("LARP_DLSS_NR_INTENSITY", "0.6"),
            ("LARP_DLSS_NR_STRUCTURE", "7"),
            ("LARP_DLSS_NR_TONE", "-1"),
            ("LARP_DLSS_NR_SKIN", "NaN"),
            ("LARP_DLSS_NR_MODEL", "A"),
            ("LARP_DLSS_NR_NETWORK", "a"),
            ("LARP_DLSS_NR_AUTOMASK", "off"),
            ("LARP_DLSS_NR_FEATURE", "15"),
            ("LARP_DLSS_NR_PATH", r" D:\nr\standard "),
        ])
        .unwrap();
        assert_eq!(s.intensity, 0.6);
        assert_eq!(s.structure, 1.0);
        assert_eq!(s.tone, 0.0);
        assert_eq!(s.skin, LIGHT.skin);
        assert_eq!((s.model, s.network, s.auto_mask), (0, 1, false));
        assert_eq!(s.feature, Some(15));
        assert_eq!(s.folder.as_deref(), Some(r"D:\nr\standard"));
    }

    #[test]
    fn frontiers_names_still_work_and_unknown_values_keep_the_preset() {
        let s = with(&[("LARP_DLSS_NR", "1"), ("LARP_DLSS_NR_PRESET", "a"), ("LARP_DLSS_NR_MODEL", "1")]).unwrap();
        assert_eq!((s.network, s.model), (1, 1));
        // The new name wins over the old one.
        let s = with(&[("LARP_DLSS_NR", "1"), ("LARP_DLSS_NR_PRESET", "a"), ("LARP_DLSS_NR_NETWORK", "b")]).unwrap();
        assert_eq!(s.network, 2);
        let s = with(&[("LARP_DLSS_NR", "1"), ("LARP_DLSS_NR_MODEL", "z"), ("LARP_DLSS_NR_NETWORK", "?")]).unwrap();
        assert_eq!((s.network, s.model), (LIGHT.network, LIGHT.model));
        assert_eq!(with(&[("LARP_DLSS_NR", "1"), ("LARP_DLSS_NR_PATH", "  ")]).unwrap().folder, None);
    }
}
