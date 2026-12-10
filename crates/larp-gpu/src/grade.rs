//! A colour grade of our own over the title's finished picture (`F10`,
//! "Grading"; `color_grade` and `grade_*` in the settings file,
//! `LARP_COLOR_GRADE*`).
//!
//! # Where it hooks
//!
//! Into the draw of the present's base plane (`crate::planes`): where a
//! grade is on, the base plane is drawn into the window's back buffer by
//! the plane shader instead of being copied (`planes::grading_active`), and
//! that shader grades the colour as it samples it. No extra pass, no extra
//! texture: one full-screen triangle that replaces a copy. With the grade
//! off (the default, the preset "off") the copy stays, and nothing here
//! costs anything. The interface planes the title hands over separately
//! (its Series S layout) are blended over afterwards, so they are not graded;
//! with one plane (the interface already drawn into the picture by the
//! title) the interface is graded with the rest. The layer's own F9/F10
//! panels are drawn after, and are never graded.
//!
//! # What it does (in this order, on the encoded SDR picture)
//!
//! Exposure (in EV, applied as in linear light), white balance (temperature,
//! tint), shadows (lift), mid-tones (gamma), highlights (gain), tone tints of
//! the shadows and of the highlights, contrast (an S curve that keeps black
//! and white where they are), saturation, vibrance (saturation weighted
//! toward the duller colours); then the result is mixed with the original by
//! the overall intensity.
//!
//! HDR: with an HDR output the grade is left out (the picture is PQ
//! encoded, and these curves are tuned for SDR); the menu says so.
//!
//! # Presets
//!
//! 0 off, 1 vivid, 2 natural, 3 cinema, 4 custom. Moving any slider makes the
//! grade custom and keeps the values; picking a preset puts its values in
//! the sliders (the custom ones are kept to come back to).

use std::sync::Mutex;

/// Options: 0 is the preset, the others the sliders ([`NAMES`]).
pub const PARAMS: usize = 14;

pub const OFF: u32 = 0;
/// Vivid: video-game colours, bolder blues.
pub const VIVID: u32 = 1;
pub const NATURAL: u32 = 2;
pub const CINEMA: u32 = 3;
pub const CUSTOM: u32 = 4;

/// The sliders' names, as `PARAMS` indexes them.
pub const NAMES: [&str; PARAMS] = [
    "preset",
    "exposure",
    "contrast",
    "saturation",
    "vibrance",
    "temperature",
    "tint",
    "shadows",
    "midtones",
    "highlights",
    "shadow_tone",
    "highlight_tone",
    "mix",
    "blues",
];

/// Each slider's range: exposure in EV, the others in percent or in units
/// of a percent.
const RANGE: [(f32, f32); PARAMS] = [
    (0.0, 4.0),
    (-1.0, 1.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (-30.0, 30.0),
    (0.0, 100.0),
    (-30.0, 30.0),
];

/// The values of a preset (index 0, the preset itself, unused).
const NEUTRAL: [f32; PARAMS] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 0.0];
/// Vibrance +35 %, saturation +12 %, contrast +10 %, blues and cyans +25 %, highlights a touch down (no burnt whites).
const VIVID_VALUES: [f32; PARAMS] = [0.0, 0.0, 10.0, 12.0, 35.0, 0.0, 0.0, 0.0, 0.0, -3.0, 0.0, 0.0, 100.0, 25.0];
/// Contrast +6 %, vibrance +15 %, saturation +3 %, a hint of warmth, shadows a touch deeper.
const NATURAL_VALUES: [f32; PARAMS] = [0.0, 0.0, 6.0, 3.0, 15.0, 4.0, 0.0, -4.0, 0.0, 0.0, 0.0, 0.0, 100.0, 0.0];
/// Contrast +12 %, saturation -5 %, teal shadows, warm highlights, lifted blacks.
const CINEMA_VALUES: [f32; PARAMS] = [0.0, 0.0, 12.0, -5.0, 0.0, 0.0, 0.0, 8.0, 0.0, 0.0, -12.0, 10.0, 100.0, 0.0];

struct State {
    preset: u32,
    values: [f32; PARAMS],
    /// The sliders as they were when a preset replaced custom ones.
    kept: Option<[f32; PARAMS]>,
}

static STATE: Mutex<State> = Mutex::new(State { preset: OFF, values: NEUTRAL, kept: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The slider's value when its option is at default.
fn default_of(param: usize) -> f32 {
    NEUTRAL[param]
}

/// Gives option `param` its value (`None`: its default); applies at the next present.
/// Option 0 is the preset (a number from 0 to 4); a slider makes the grade custom.
pub fn ask(param: usize, value: Option<f64>) {
    if param >= PARAMS {
        return;
    }
    let mut s = state();
    if param == 0 {
        let new = value.filter(|v| v.is_finite()).map_or(OFF, |v| v.round().clamp(0.0, 4.0) as u32);
        if new == s.preset {
            return;
        }
        if s.preset == CUSTOM {
            s.kept = Some(s.values);
        }
        match new {
            VIVID => s.values = VIVID_VALUES,
            NATURAL => s.values = NATURAL_VALUES,
            CINEMA => s.values = CINEMA_VALUES,
            CUSTOM => {
                if let Some(k) = s.kept {
                    s.values = k;
                }
            }
            _ => s.values = NEUTRAL,
        }
        s.preset = new;
        return;
    }
    let (lo, hi) = RANGE[param];
    let v = value.filter(|v| v.is_finite()).map_or(default_of(param), |v| (v as f32).clamp(lo, hi));
    s.values[param] = v;
    s.preset = CUSTOM;
}

/// The options' values as the menu shows them: the preset, then the sliders.
pub fn shown() -> [f64; PARAMS] {
    let s = state();
    let mut out = [0.0; PARAMS];
    for (o, v) in out.iter_mut().zip(s.values) {
        *o = f64::from(v);
    }
    out[0] = f64::from(s.preset);
    out
}

/// Whether a grade is applied to the picture now: a preset other than off,
/// values that change something, and an SDR output.
pub fn active() -> bool {
    let s = state();
    s.preset != OFF && changes(&s.values) && !crate::hdr::hdr_active()
}

fn changes(v: &[f32; PARAMS]) -> bool {
    v[12] > 0.0 && v[1..12].iter().chain(&v[13..]).any(|x| x.abs() > 1e-4)
}

/// The shader's constants after the plane shader's own three: the 13
/// numbers it grades with.
pub(crate) const CONSTANTS: usize = 14;

pub(crate) fn constants() -> [u32; CONSTANTS] {
    let v = state().values;
    let f = |x: f32| x.to_bits();
    [
        // Exposure as a factor on the encoded colour (2^EV in linear light).
        f((v[1]).exp2().powf(1.0 / 2.2)),
        f(v[12] / 100.0),
        // White balance: temperature (warm: more red, less blue), tint
        // (positive: magenta, less green).
        f(1.0 + 0.002 * v[5]),
        f(1.0 - 0.002 * v[6]),
        f(1.0 - 0.002 * v[5]),
        // Contrast as the weight of the S curve.
        f(2.0 * v[2] / 100.0),
        f(1.0 + v[3] / 100.0),
        f(v[4] / 100.0),
        // Shadows (lift), mid-tones (the exponent), highlights (gain).
        f(0.3 * v[7] / 100.0),
        f(1.0 / (1.0 + 0.5 * v[8] / 100.0)),
        f(1.0 + 0.5 * v[9] / 100.0),
        // Tone tints: shadows, highlights (positive: warm, negative: cool).
        f(0.2 * v[10] / 100.0),
        f(0.2 * v[11] / 100.0),
        // Blues and cyans: selective saturation and a little light.
        f(v[13] / 100.0),
    ]
}

/// The HLSL the plane shader grades with: `grade(float3)`, reading the
/// constants [`constants`] gives, declared there in this order.
pub(crate) const HLSL: &str = r#"
float3 tone_shift(float t) {
    return float3(t * 0.8, max(-t, 0.0) * 0.3, -t * 0.8);
}
float3 grade(float3 x) {
    float3 original = saturate(x);
    x = original * g_exposure;
    x *= float3(g_wb_r, g_wb_g, g_wb_b);
    x = saturate(x);
    // Shadows, mid-tones, highlights.
    x += g_lift * (1.0 - x) * (1.0 - x);
    x = pow(max(x, 0.0), g_gamma);
    x *= g_gain;
    // Tints of the shadows and of the highlights.
    float luma0 = dot(x, float3(0.2126, 0.7152, 0.0722));
    float shade = (1.0 - luma0) * (1.0 - luma0);
    float light = luma0 * luma0;
    x += tone_shift(g_shadow_tone) * shade + tone_shift(g_highlight_tone) * light;
    x = saturate(x);
    // Contrast: an S curve whose ends stay put.
    float3 s = x * x * (3.0 - 2.0 * x);
    x = x + g_contrast * (s - x);
    // Saturation, spared near white so the highlights do not burn.
    float luma = dot(x, float3(0.2126, 0.7152, 0.0722));
    float white = 1.0 - 0.7 * smoothstep(0.8, 1.0, luma);
    x = luma + (x - luma) * (1.0 + (g_saturation - 1.0) * white);
    // Vibrance: more for the duller colours, little for skin (orange, r > g > b).
    float chroma = max(x.r, max(x.g, x.b)) - min(x.r, min(x.g, x.b));
    float h = (x.g - x.b) / max(x.r - x.b, 1e-4);
    float skin = (x.r > x.g && x.g > x.b) ? smoothstep(0.1, 0.3, h) * (1.0 - smoothstep(0.6, 0.9, h)) : 0.0;
    x = luma + (x - luma) * (1.0 + g_vibrance * (1.0 - saturate(chroma * 1.6)) * (1.0 - 0.8 * skin) * white);
    // Blues and cyans (sea, sky): more colour and a little light.
    float sea = saturate((x.b - x.r) * 4.0) * saturate((x.b - x.g) * 8.0 + 0.5);
    float luma2 = dot(x, float3(0.2126, 0.7152, 0.0722));
    x = luma2 + (x - luma2) * (1.0 + g_blues * sea * 1.2 * white);
    x *= 1.0 + 0.1 * g_blues * sea;
    return lerp(original, saturate(x), g_mix);
}
"#;

/// For the menu: what the grade does now, or why it does nothing.
pub fn status() -> String {
    let s = state();
    if s.preset == OFF || !changes(&s.values) {
        return String::new();
    }
    if crate::hdr::hdr_active() {
        return larp_core::i18n::text("status.grade_hdr").to_owned();
    }
    larp_core::i18n::text("status.grade_active").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is the process's: tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn reset() {
        ask(0, Some(0.0));
        let mut s = state();
        s.kept = None;
        s.preset = OFF;
        s.values = NEUTRAL;
    }

    #[test]
    fn a_preset_puts_its_values_in_the_sliders() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        ask(0, Some(1.0));
        let v = shown();
        assert_eq!((v[0], v[2], v[3], v[4], v[12], v[13]), (1.0, 10.0, 12.0, 35.0, 100.0, 25.0));
        ask(0, Some(2.0));
        let v = shown();
        assert_eq!((v[0], v[2], v[3], v[4], v[13]), (2.0, 6.0, 3.0, 15.0, 0.0));
        ask(0, Some(3.0));
        let v = shown();
        assert_eq!((v[0], v[2], v[3], v[10] < 0.0, v[11] > 0.0, v[7] > 0.0), (3.0, 12.0, -5.0, true, true, true));
        reset();
    }

    #[test]
    fn moving_a_slider_makes_it_custom_and_keeps_the_values() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        ask(0, Some(2.0));
        ask(2, Some(10.0));
        let v = shown();
        assert_eq!((v[0], v[2], v[4]), (4.0, 10.0, 15.0));
        // A preset, then back to custom: the custom values return.
        ask(0, Some(3.0));
        assert_eq!(shown()[2], 12.0);
        ask(0, Some(4.0));
        assert_eq!(shown()[2], 10.0);
        reset();
    }

    #[test]
    fn off_is_inactive_and_neutral_values_do_nothing() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        assert!(!changes(&NEUTRAL));
        assert!(changes(&NATURAL_VALUES) && changes(&CINEMA_VALUES) && changes(&VIVID_VALUES));
        // The neutral constants are the identity.
        let c = constants();
        let f = |i: usize| f32::from_bits(c[i]);
        assert_eq!((f(0), f(1), f(2), f(3), f(4), f(5), f(6), f(7)), (1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0));
        assert_eq!((f(8), f(9), f(10), f(11), f(12), f(13)), (0.0, 1.0, 1.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn values_are_held_to_their_range_and_default_is_neutral() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        ask(2, Some(500.0));
        assert_eq!(shown()[2], 30.0);
        ask(12, None);
        assert_eq!(shown()[12], 100.0);
        reset();
    }
}
