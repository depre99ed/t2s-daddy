//! T2's Daddy's look for everything the layer draws over the game: the settings menu as a panel on
//! the right ([`menu`]), the F9 stats strip in a corner ([`stats`]), the notices ([`notice`]) and
//! the pipelines' progress at the start ([`progress`]) at the top, in Inter and the launcher's
//! palette (`tokens`). Painted on the processor into pictures the overlay blends over the frame,
//! never on the title's threads.

mod canvas;
mod icons;
pub use icons::Icon;
pub mod menu;
pub mod notice;
pub(crate) mod power;
pub(crate) mod progress;
pub(crate) mod stats;
pub(crate) mod system;
pub mod text;
mod tokens;

#[cfg(test)]
mod preview;

/// How long the menu's panel takes to slide in, and out.
pub(crate) const SLIDE_IN_MS: u64 = tokens::D2_MS;
pub(crate) const SLIDE_OUT_MS: u64 = tokens::D1_MS;

/// The name the launcher gives the runner (`LARP_RUNNER_NAME`), [`larp_core::PRODUCT_NAME`]
/// ("T2's Daddy") without it.
pub fn runner_name() -> String {
    std::env::var("LARP_RUNNER_NAME")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| larp_core::PRODUCT_NAME.to_owned())
}

/// The runner's version as shown after its name: `LARP_RUNNER_VERSION`, else this build's
/// ([`larp_core::PRODUCT_VERSION`], "1.2.3-t2.7").
pub fn runner_version() -> String {
    std::env::var("LARP_RUNNER_VERSION")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| larp_core::PRODUCT_VERSION.to_owned())
}

/// A stand-in for the game's picture behind the previews (no game runs in a test): a sky, a
/// horizon and a street, so that what shows through the panels can be judged.
pub fn backdrop(w: u32, h: u32) -> Vec<[u8; 3]> {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)).round() as u8);
    let (sky, glow, street, near) = ([58.0, 92.0, 140.0], [226.0, 168.0, 122.0], [64.0, 60.0, 66.0], [24.0, 24.0, 28.0]);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let base = if t < 0.55 { mix(sky, glow, t / 0.55) } else { mix(street, near, (t - 0.55) / 0.45) };
            // A few towers against the sky.
            let col = (x as f32 / w as f32 * 9.0) as u32;
            let top = 0.25 + 0.06 * ((col * 7 % 5) as f32);
            let tower = t > top && t < 0.55 && (x as f32 / w as f32 * 9.0).fract() < 0.7;
            px.push(if tower { mix([28.0, 34.0, 48.0], [70.0, 60.0, 64.0], (t - top) / 0.3) } else { base });
        }
    }
    px
}

/// `picture` (straight alpha, `pw` x `ph`) laid over `under` (`w` wide) at `(x, y)`.
pub fn lay_over(under: &mut [[u8; 3]], w: u32, picture: &[[u8; 4]], pw: u32, ph: u32, x: u32, y: u32) {
    let h = under.len() as u32 / w.max(1);
    for py in 0..ph.min(h.saturating_sub(y)) {
        for px in 0..pw.min(w.saturating_sub(x)) {
            let [r, g, b, a] = picture[(py * pw + px) as usize];
            let d = &mut under[((y + py) * w + x + px) as usize];
            let mix = |o: u8, c: u8| ((u32::from(c) * u32::from(a) + u32::from(o) * (255 - u32::from(a)) + 127) / 255) as u8;
            *d = [mix(d[0], r), mix(d[1], g), mix(d[2], b)];
        }
    }
}

/// The menu painted for an output `w` x `h` over [`backdrop`], against the right edge as the
/// overlay places it, `shown` of it slid in (1: all).
pub fn menu_preview(view: &menu::MenuView, w: u32, h: u32, shown: f32) -> Option<Vec<[u8; 3]>> {
    preview_of(menu::paint(view, w, h)?, w, h, shown)
}

/// The menu on its way from the view `old` to `new`, `t` of the way there (0 to 1): the cursor's
/// band or a chip gliding, one list fading into another, over [`backdrop`].
pub fn menu_preview_between(old: &menu::MenuView, new: &menu::MenuView, w: u32, h: u32, t: f32) -> Option<Vec<[u8; 3]>> {
    preview_of(menu::paint_between(old, new, w, h, t)?, w, h, 1.0)
}

fn preview_of((pw, ph, px): (u32, u32, Vec<[u8; 4]>), w: u32, h: u32, shown: f32) -> Option<Vec<[u8; 3]>> {
    let mut out = backdrop(w, h);
    let visible = ((pw as f32 * shown.clamp(0.0, 1.0)).round() as u32).min(pw);
    if visible > 0 {
        // The panel's left part shows first as it slides in.
        let cut: Vec<[u8; 4]> = (0..ph).flat_map(|y| px[(y * pw) as usize..(y * pw + visible) as usize].to_vec()).collect();
        lay_over(&mut out, w, &cut, visible, ph, w - visible, (h - ph) / 2);
    }
    Some(out)
}

/// Writes RGB rows as a PNG file.
pub fn write_png(path: &std::path::Path, w: u32, h: u32, rgb: &[[u8; 3]]) -> std::io::Result<()> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }
    fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        png.extend((data.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend(kind);
        png.extend(data);
        let crc = crc32(&png[start..]);
        png.extend(crc.to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        for p in &rgb[y * w as usize..(y + 1) * w as usize] {
            raw.extend_from_slice(p);
        }
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    let mut compressed = vec![0u8; zlib_rs::compress_bound(raw.len())];
    let (idat, _) = zlib_rs::compress_slice(&mut compressed, &raw, zlib_rs::DeflateConfig::new(6));
    chunk(&mut png, b"IDAT", idat);
    chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

/// The F9 strip painted for an output `height` high at the panels' size `scale` (1: 100 %), with
/// sample figures: the default figures on the default background, or `items` (names as
/// `panel_items` has them) on `bg` (`#rrggbb` or `none`) at `bg_opacity` percent in `text`'s
/// colour. Its size and pixels.
#[allow(clippy::too_many_arguments)]
pub fn stats_preview(
    fps: f64,
    low1: f64,
    busy: f32,
    watts: f32,
    vram: (u64, u64),
    generated: Option<(u32, f64)>,
    height: u32,
    scale: f32,
    look: Option<(&str, &str, u8, &str)>,
) -> (u32, u32, Vec<[u8; 4]>) {
    let f = stats::Figures {
        fps,
        frame_ms: 1000.0 / fps.max(1.0),
        low1: Some(low1),
        generated,
        busy: Some(busy),
        watts: Some(watts),
        vram: Some(vram),
        gpu_temp: Some(64.0),
        cpu: Some(23.0),
        ram: Some(11_200_000_000),
        clock: Some("21:37".into()),
        session: Some(system::played(std::time::Duration::from_secs(65 * 60))),
    };
    let look = match look {
        None => stats::Look::default(),
        Some((items, bg, bg_opacity, text)) => stats::Look {
            items: super::panels::items_of(items),
            bg: super::panels::bg_of(bg).map(|c| (c, f32::from(bg_opacity.min(100)) / 100.0)),
            text: super::panels::colour_of(text).unwrap_or(super::panels::DEFAULT_TEXT),
        },
    };
    stats::paint(&f, &look, height, scale)
}

/// Where the overlay puts the F9 strip, `size` large, on an output `output` large, for the anchor
/// numbered `anchor` (an index into `panels::ANCHORS`) and the offset `offset` (pixels of a
/// 1080-row output, across then down).
pub fn strip_place(anchor: usize, offset: (i32, i32), size: (u32, u32), output: (u32, u32)) -> (u32, u32) {
    let anchor = anchor.min(super::panels::ANCHORS.len() - 1) as u8;
    super::panels::position((anchor % 3, anchor / 3), offset, size, output, super::panels::margin(output.1))
}

/// A notice painted for an output `w` x `h`.
pub fn notice_preview(message: &str, tone: menu::Tone, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    notice::paint(message, tone, w, h)
}

/// Whether panels appear and go without moving: `LARP_REDUCED_MOTION=1`, or Windows' "Animation
/// effects" turned off.
pub(crate) fn reduced_motion() -> bool {
    static READ: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READ.get_or_init(|| {
        if let Ok(v) = std::env::var("LARP_REDUCED_MOTION") {
            return matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes");
        }
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        let mut on: i32 = 1;
        // SAFETY: a query into a BOOL of ours.
        let asked = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        };
        asked.is_ok() && on == 0
    })
}
