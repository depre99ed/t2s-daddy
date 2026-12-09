//! Pictures the layer draws over the frame it presents, all in T2's Daddy's look ([`t2`]): the
//! settings menu (`larp_hle::settings`) against the right edge, the performance strip ([`perf`])
//! where [`panels`] places it (the top left corner by default), the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, and the save assist's notices
//! (`larp_hle::save_assist`) a little below it, each shown and hidden on its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! Each picture is painted on the processor by its owner (a thread of its own, never the
//! present), once per change of what it shows, into an upload buffer of its own; each present
//! while it shows blends that buffer over the back buffer by each pixel's alpha (`blend`), or,
//! where that pass cannot be made, copies it solid (`CopyTextureRegion`), on either path a
//! picture reaches the swap chain by (`Host::present`, and frame generation's own presents).
//! With none shown, the present reads one flag and nothing else is done; nothing runs on the
//! recording threads.

pub mod perf;
mod painted;
pub mod panels;
pub mod t2;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A place a picture is drawn at, each with a picture of its own: the menu's against the right
/// edge ([`show_side`]), the performance strip's place ([`show_painted_in_corner`]: a corner,
/// the middle of an edge or the centre, and an offset from there, [`panels::place`]), the middle
/// of the top ([`show_at_top_painted`]), below that, the notice ([`show_notice_painted`]) and the
/// small indicator in the bottom right corner ([`show_indicator_painted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
    Notice = 3,
    Indicator = 4,
}

/// Every place, in the order they are drawn (the indicator first: the menu goes over it).
const PLACES: [Place; 5] = [Place::Indicator, Place::Middle, Place::Corner, Place::Top, Place::Notice];

/// A place's picture: whether it shows, and its painter with its number (one more at each show,
/// over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Painter)>>,
}

/// Paints a picture for an output `width` x `height`: its size and its
/// pixels (RGBA in display values, rows top to bottom; the alpha is how
/// solid each pixel is over the frame), or none if it does not fit.
pub type Painter = std::sync::Arc<dyn Fn(u32, u32) -> Option<(u32, u32, Vec<[u8; 4]>)> + Send + Sync>;

static SLOTS: [Slot; 5] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 5];
/// Whether any picture shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

/// Puts `painter` at `place`; its number.
fn put_content(place: Place, painter: Painter) -> u64 {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, painter));
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
    number
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// The middle's picture as T2's Daddy's menu shows it: against the output's right edge, sliding
/// in when it comes ([`show_side`]) and out when it goes ([`hide_side`]).
struct Slide {
    /// The middle's content is the side panel.
    side: bool,
    /// Coming in (or in), or going out.
    opening: bool,
    /// When the slide began: at the first present that draws it.
    start: Option<Instant>,
    /// How much of it showed when the slide began (0 none, 1 all).
    from: f32,
}

static SLIDE: Mutex<Slide> = Mutex::new(Slide { side: false, opening: true, start: None, from: 0.0 });

fn slide() -> std::sync::MutexGuard<'static, Slide> {
    SLIDE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Slide {
    /// How much of the panel shows at `now` (0 to 1).
    fn shown(&self, now: Instant) -> f32 {
        let Some(start) = self.start else { return self.from };
        if t2::reduced_motion() {
            return if self.opening { 1.0 } else { 0.0 };
        }
        let whole = Duration::from_millis(if self.opening { t2::SLIDE_IN_MS } else { t2::SLIDE_OUT_MS });
        let left = if self.opening { 1.0 - self.from } else { self.from };
        let length = whole.as_secs_f32() * left;
        let t = if length <= 0.0 { 1.0 } else { (now.saturating_duration_since(start).as_secs_f32() / length).min(1.0) };
        if self.opening {
            // Ease out: fast, then settling.
            self.from + (1.0 - self.from) * (1.0 - (1.0 - t).powi(3))
        } else {
            // Ease in: leaving, faster as it goes.
            self.from * (1.0 - t * t)
        }
    }
}

/// Shows the picture `painter` paints against the right edge of the output, from the next present
/// on: sliding in if it was not there (or was going), in place of the one there if it was.
pub fn show_side(painter: Painter) {
    let mut s = slide();
    let there = s.side && SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire);
    if !there || !s.opening {
        let from = if there { s.shown(Instant::now()) } else { 0.0 };
        *s = Slide { side: true, opening: true, start: None, from };
    }
    put_content(Place::Middle, painter);
}

/// The side panel slides out, then shows no more.
pub fn hide_side() {
    let mut s = slide();
    if !s.side {
        take_away(Place::Middle);
        return;
    }
    if !SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire) {
        return;
    }
    if !s.opening {
        return;
    }
    let from = s.shown(Instant::now());
    *s = Slide { side: true, opening: false, start: None, from };
}

/// The last output a picture was drawn on, as `width << 32 | height` (0: none yet).
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// The output a present draws the pictures on (one store; read by the painters to paint for it
/// ahead, the menu's at its opening; a picture painted for another size is painted again).
pub(crate) fn note_output(width: u32, height: u32) {
    OUTPUT.store((u64::from(width) << 32) | u64::from(height), Ordering::Relaxed);
}

/// The last output seen, 1920 x 1080 before any.
pub(crate) fn last_output() -> (u32, u32) {
    match OUTPUT.load(Ordering::Relaxed) {
        0 => (1920, 1080),
        v => ((v >> 32) as u32, v as u32),
    }
}

/// Shows in the corner, from the next present on, the picture `painter` paints.
pub(crate) fn show_painted_in_corner(painter: Painter) {
    put_content(Place::Corner, painter);
}

/// Shows no picture in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// Shows in the middle of the top, from the next present on, the picture `painter` paints, in
/// place of the one shown there.
pub(crate) fn show_at_top_painted(painter: Painter) {
    put_content(Place::Top, painter);
}

/// Shows no picture at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// Shows as the small indicator, in the bottom right corner, from the next present on, the
/// picture `painter` paints.
pub(crate) fn show_indicator_painted(painter: Painter) {
    put_content(Place::Indicator, painter);
}

/// Shows no indicator from the next present on.
pub(crate) fn hide_indicator() {
    take_away(Place::Indicator);
}

/// Shows no notice from the next present on.
pub fn hide_notice() {
    take_away(Place::Notice);
}

/// Shows as the notice, in the middle of the output's width a twelfth of its height down (below
/// the pipelines' progress), from the next present on, the picture `painter` paints; its number,
/// for [`hide_notice_if`].
pub(crate) fn show_notice_painted(painter: Painter) -> u64 {
    put_content(Place::Notice, painter)
}

/// Shows no notice from the next present on, if the one shown is the one numbered `number`.
pub(crate) fn hide_notice_if(number: u64) {
    let slot = &SLOTS[Place::Notice as usize];
    let held = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_ref().is_some_and(|(n, _)| *n == number) {
        take_away(Place::Notice);
    }
    drop(held);
}

/// Whether a picture is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A picture painted: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
    /// Its pixels with their alpha: blended over the frame where the pass
    /// for it can be made (`blend`), else copied solid from `pixels`.
    pub(crate) rgba: Option<Vec<[u8; 4]>>,
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize) {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30;
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// The picture to draw at `place`: its number and its picture, painted for the output and
/// squeezed as the window stretches it, unless it is the one numbered `drawn` (or the painter has
/// none for this output). Painted outside the place's lock, which showing takes.
fn picture(place: Place, drawn: u64, output: (u32, u32), squeeze_by: (f32, f32)) -> Option<(u64, Picture)> {
    let (number, paint) = {
        let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        let (number, paint) = panel.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, paint.clone())
    };
    let (width, height, pixels) = paint(output.0, output.1)?;
    if width == 0 || height == 0 || pixels.len() != (width * height) as usize {
        return None;
    }
    let rgb = pixels.iter().map(|&[r, g, b, _]| [r, g, b]).collect();
    let picture = Picture { width, height, pixels: rgb, rgba: Some(pixels) };
    Some((number, squeeze(picture, squeeze_by.0, squeeze_by.1)))
}

/// `picture` made `fx` as wide and `fy` as high, each pixel the mean of what it covers:
/// the window stretches the swap chain's buffer to another shape (a monitor wider than
/// 16:9), and the title's picture is drawn narrower to make up for it
/// (`planes::aspect_viewport`); so is a panel, or the window would stretch it.
fn squeeze(picture: Picture, fx: f32, fy: f32) -> Picture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let nw = ((w as f32 * fx).round() as usize).clamp(1, w.max(1));
    let nh = ((h as f32 * fy).round() as usize).clamp(1, h.max(1));
    if nw == w && nh == h {
        return picture;
    }
    // Each of `to` taking the mean of the `from` it covers, along one axis.
    fn weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
        let step = from as f32 / to as f32;
        (0..to)
            .map(|i| {
                let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
                (a.floor() as usize..(b.ceil() as usize).min(from))
                    .map(|j| (j, ((j + 1) as f32).min(b) - (j as f32).max(a)))
                    .filter(|&(_, wt)| wt > 0.0)
                    .map(|(j, wt)| (j, wt / step))
                    .collect()
            })
            .collect()
    }
    // The pixels of `N` channels, `w` x `h`, made `nw` x `nh`.
    fn resample<const N: usize>(from: &[[u8; N]], (w, h): (usize, usize), (nw, nh): (usize, usize)) -> Vec<[u8; N]> {
        let (wx, wy) = (weights(w, nw), weights(h, nh));
        let mut across = vec![[0f32; N]; nw * h];
        for y in 0..h {
            for (x, taps) in wx.iter().enumerate() {
                let mut sum = [0f32; N];
                for &(j, wt) in taps {
                    let p = from[y * w + j];
                    for n in 0..N {
                        sum[n] += f32::from(p[n]) * wt;
                    }
                }
                across[y * nw + x] = sum;
            }
        }
        let mut pixels = vec![[0u8; N]; nw * nh];
        for (y, taps) in wy.iter().enumerate() {
            for x in 0..nw {
                let mut sum = [0f32; N];
                for &(j, wt) in taps {
                    let p = across[j * nw + x];
                    for n in 0..N {
                        sum[n] += p[n] * wt;
                    }
                }
                pixels[y * nw + x] = sum.map(|v| v.round().clamp(0.0, 255.0) as u8);
            }
        }
        pixels
    }
    let rgba = picture.rgba.as_deref().map(|p| resample(p, (w, h), (nw, nh)));
    let pixels = match &rgba {
        Some(rgba) => rgba.iter().map(|&[r, g, b, _]| [r, g, b]).collect(),
        None => resample(&picture.pixels, (w, h), (nw, nh)),
    };
    Picture { width: nw as u32, height: nh as u32, pixels, rgba }
}

/// How much narrower (or lower) a picture is drawn on an output `width` x `height`, so that
/// the window's stretch gives it back its shape, in 4096ths: `(4096, 4096)` when the
/// window has the buffer's shape.
fn squeeze_of(width: u32, height: u32) -> (u32, u32) {
    match crate::planes::aspect_viewport([width, height]) {
        Some(vp) if width > 0 && height > 0 => (
            ((vp.Width / width as f32) * 4096.0).round().clamp(256.0, 4096.0) as u32,
            ((vp.Height / height as f32) * 4096.0).round().clamp(256.0, 4096.0) as u32,
        ),
        _ => (4096, 4096),
    }
}

pub(crate) use copy::record;

/// A painted picture blended over the back buffer by each pixel's alpha:
/// one triangle whose pixel shader reads the picture from an upload
/// buffer (after Darner's see-through pass, host/overlay.rs).
mod blend {
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::s;

    use crate::host::{Host, transition};

    const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=8, b0), SRV(t0)"
cbuffer Set : register(b0) { uint left; uint top; uint pitch; uint linear_light; uint wide; uint high; uint pq; float paper_white; };
ByteAddressBuffer picture : register(t0);
static const float PQ_M1 = 0.1593017578125, PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375, PQ_C2 = 18.8515625, PQ_C3 = 18.6875;
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953,
};
[RootSignature(RS)]
float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}
[RootSignature(RS)]
float4 shade(float4 at : SV_Position) : SV_Target {
    // Kept inside the picture: helper lanes past its edge must not read
    // outside the buffer (a root view has no bounds check).
    uint2 p = uint2(clamp(int2(at.xy) - int2(left, top), int2(0, 0), int2(wide, high) - 1));
    uint word = picture.Load(p.y * pitch + p.x * 4);
    float4 c = float4(word & 255, (word >> 8) & 255, (word >> 16) & 255, word >> 24) / 255.0;
    if (linear_light != 0) {
        float3 lo = c.rgb / 12.92;
        float3 hi = pow((c.rgb + 0.055) / 1.055, 2.4);
        c.rgb = lerp(hi, lo, step(c.rgb, 0.04045));
    }
    if (pq != 0) {
        c.rgb = mul(BT709_TO_BT2020, pow(c.rgb, 2.2)) * (paper_white / 10000.0);
        float3 q = pow(saturate(c.rgb), PQ_M1);
        c.rgb = pow((PQ_C1 + PQ_C2 * q) / (1 + PQ_C3 * q), PQ_M2);
    }
    return c;
}
"#;

    struct Pass {
        root: ID3D12RootSignature,
        vs: Vec<u8>,
        ps: Vec<u8>,
        made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
    }
    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Pass {}
    // SAFETY: as above.
    unsafe impl Sync for Pass {}

    fn pass(host: &Host) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| {
            let made = || -> windows::core::Result<Pass> {
                let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
                let ps = crate::host::compile(SOURCE, s!("shade"), s!("ps_5_1"))?;
                // SAFETY: the root signature is inside the pixel shader.
                let root: ID3D12RootSignature = unsafe { host.device.CreateRootSignature(0, &ps[..])? };
                Ok(Pass { root, vs, ps, made: Mutex::default() })
            };
            made().inspect_err(|e| tracing::warn!(error = %e, "overlay: no blend pass, the menu is drawn solid")).ok()
        })
        .as_ref()
    }

    fn pipeline(host: &Host, pass: &Pass, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        let mut made = pass.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = made.iter().find(|m| m.0 == format.0) {
            return p.clone();
        }
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D12_BLEND_SRC_ALPHA,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: 0x7,
            ..Default::default()
        };
        let mut formats = [DXGI_FORMAT(0); 8];
        formats[0] = format;
        // SAFETY: the description points at live data and never releases its pointer.
        let p = unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&pass.root),
                VS: code(&pass.vs[..]),
                PS: code(&pass.ps[..]),
                BlendState: blend,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: formats,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            host.device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc)
        }
        .inspect_err(|e| tracing::warn!(error = %e, format = format.0, "overlay: no blend pipeline for this format"))
        .ok();
        made.push((format.0, p.clone()));
        p
    }

    fn takes(format: DXGI_FORMAT) -> bool {
        [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT]
            .contains(&format)
    }

    /// Whether a picture can be blended over a back buffer of `format`.
    pub(super) fn ready(host: &Host, format: DXGI_FORMAT) -> bool {
        takes(format) && pass(host).is_some_and(|p| pipeline(host, p, format).is_some())
    }

    /// Records `picture` (RGBA rows `pitch` bytes apart, `size` pixels)
    /// blended over `back` (a copy destination, left so) at `at`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        (width, height): (u32, u32),
        picture: &ID3D12Resource,
        pitch: u32,
        at: (u32, u32),
        size: (u32, u32),
    ) -> bool {
        if !takes(format) || at.0 >= width || at.1 >= height {
            return false;
        }
        let Some(pass) = pass(host) else { return false };
        let Some(pipeline) = pipeline(host, pass, format) else { return false };
        let rtv = host.rtv(0, Some(back), None);
        let linear = u32::from(format == DXGI_FORMAT_R16G16B16A16_FLOAT);
        let pq = u32::from(format == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active());
        let words = [at.0, at.1, pitch, linear, size.0.max(1), size.1.max(1), pq, crate::hdr::paper_white().to_bits()];
        let rect = RECT {
            left: at.0 as i32,
            top: at.1 as i32,
            right: (at.0 + size.0).min(width) as i32,
            bottom: (at.1 + size.1).min(height) as i32,
        };
        // SAFETY: an open list; live resources; the pass lives as long as the process.
        unsafe {
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            list.SetGraphicsRootSignature(&pass.root);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetGraphicsRootShaderResourceView(1, picture.GetGPUVirtualAddress());
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]);
            list.RSSetScissorRects(&[rect]);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
        true
    }
}

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{PLACES, Place, SLOTS, Texel, encode, picture, squeeze_of};

    /// A place's drawn picture: an upload buffer laid out as a texture of the
    /// back buffer's format (or as RGBA to blend), for one output, and the
    /// number of the picture in it. A changed picture is drawn into a new
    /// buffer; the one before lives on with the lists that copy from it.
    struct Drawn {
        output: (u32, u32, i32, (u32, u32)),
        buffer: Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
        number: u64,
        /// The buffer holds RGBA blended over the frame, not a texture copied.
        blend: bool,
    }

    static DRAWN: [Mutex<Option<Drawn>>; 5] = [const { Mutex::new(None) }; 5];

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    /// Records into `list` the pictures shown, over `back` (in the
    /// copy-destination state, `width` x `height` of `format`), drawing
    /// a picture first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        // (The painters paint for this output ahead: T2's menu, `super::t2::menu`.)
        super::note_output(width, height);
        let texel = texel(format)?;
        let buffers: Vec<ID3D12Resource> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|&place| record_one(host, list, back, format, texel, width, height, place))
            .collect();
        (!buffers.is_empty()).then_some(buffers)
    }

    /// [`record`] for the picture at `place`.
    #[allow(clippy::too_many_arguments)]
    fn record_one(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        texel: Texel,
        width: u32,
        height: u32,
        place: Place,
    ) -> Option<ID3D12Resource> {
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let sq = squeeze_of(width, height);
        let output = (width, height, format.0, sq);
        if drawn.as_ref().is_some_and(|d| d.output != output) {
            *drawn = None;
        }
        let d = drawn.get_or_insert_with(|| Drawn { output, buffer: None, number: 0, blend: false });
        let (fx, fy) = (sq.0 as f32 / 4096.0, sq.1 as f32 / 4096.0);
        if let Some((number, picture)) = picture(place, d.number, (width, height), (fx, fy)) {
            if let Some(rgba) = picture.rgba.as_ref().filter(|_| super::blend::ready(host, format)) {
                let pitch = u64::from(picture.width) * 4;
                let (resource, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
                // SAFETY: the new buffer, mapped, holds the picture's rows; nothing reads it yet.
                unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr().cast::<u8>(), data, rgba.len() * 4) };
                let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        Width: picture.width,
                        Height: picture.height,
                        Depth: 1,
                        RowPitch: pitch as u32,
                    },
                };
                d.buffer = Some((resource, footprint));
                d.number = number;
                d.blend = true;
                return blended(host, list, back, format, width, height, d, place);
            }
            d.blend = false;
            let pitch = (picture.width as u64 * texel.bytes() as u64)
                .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
            let (resource, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: picture.width,
                    Height: picture.height,
                    Depth: 1,
                    RowPitch: pitch as u32,
                },
            };
            // SAFETY: the new buffer, mapped, is `pitch` bytes a row for the
            // picture's rows, and nothing reads it yet.
            unsafe { encode(&picture, texel, data, pitch as usize) };
            d.buffer = Some((resource, footprint));
            d.number = number;
        }
        if d.blend {
            return blended(host, list, back, format, width, height, d, place);
        }
        let (buffer, footprint) = d.buffer.as_ref()?;
        let f = footprint.Footprint;
        let (x, y) = at(place, (f.Width, f.Height), (width, height), false)?;
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: an open list; the back buffer is a copy destination and
        // holds the footprint at (x, y); the caller keeps the buffer until
        // the list has run.
        unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
        Some(buffer.clone())
    }

    /// The picture in `d`, blended over the output where its place has it.
    #[allow(clippy::too_many_arguments)]
    fn blended(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
        d: &Drawn,
        place: Place,
    ) -> Option<ID3D12Resource> {
        let (buffer, footprint) = d.buffer.as_ref()?;
        let f = footprint.Footprint;
        let at = at(place, (f.Width, f.Height), (width, height), true)?;
        super::blend::draw(host, list, back, format, (width, height), buffer, f.RowPitch, at, (f.Width, f.Height))
            .then(|| buffer.clone())
    }

    /// Where a picture `(w, h)` at `place` goes on an output `(width, height)`: the strip where
    /// the panels' place has it, the menu against the right edge (sliding when `animate`), the
    /// progress in the middle of the top and the notice below it; none if it does not fit or the
    /// menu has slid out.
    fn at(place: Place, (w, h): (u32, u32), (width, height): (u32, u32), animate: bool) -> Option<(u32, u32)> {
        if w > width || h > height {
            return None;
        }
        let inset = (16 * height).div_ceil(1080);
        Some(match place {
            Place::Corner => super::panels::place((w, h), (width, height), super::panels::margin(height)),
            Place::Middle => match side_x(width, w, animate) {
                Side::Not => ((width - w) / 2, (height - h) / 2),
                Side::At(x) => (x, (height - h) / 2),
                Side::Hidden => return None,
            },
            Place::Top => ((width - w) / 2, inset.min(height - h)),
            Place::Notice => ((width - w) / 2, (inset + height / 12).min(height - h)),
            Place::Indicator => {
                let margin = super::panels::margin(height);
                (width.saturating_sub(w + margin), height.saturating_sub(h + margin))
            }
        })
    }

    /// Where the middle's picture is when it is the side panel.
    enum Side {
        /// It is not: in the middle.
        Not,
        /// Its left edge at this present's column.
        At(u32),
        /// Nothing of it shows now.
        Hidden,
    }

    /// The side panel's left edge at this present, `panel` wide on an output `width` wide: sliding
    /// (`animate`, when it is blended) or in place. Once it has slid out the middle shows nothing
    /// more.
    fn side_x(width: u32, panel: u32, animate: bool) -> Side {
        let mut s = super::slide();
        if !s.side {
            return Side::Not;
        }
        let now = std::time::Instant::now();
        if s.start.is_none() {
            s.start = Some(now);
        }
        let shown = if animate {
            s.shown(now)
        } else if s.opening {
            1.0
        } else {
            0.0
        };
        if !s.opening && shown <= 0.0 {
            super::take_away(Place::Middle);
            return Side::Hidden;
        }
        let visible = ((panel as f32 * shown).round() as u32).min(width).min(panel);
        if visible == 0 { Side::Hidden } else { Side::At(width - visible) }
    }
}
