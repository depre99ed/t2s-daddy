//! Text in Inter, the launcher's typeface (SIL Open Font License 1.1, `assets/fonts/Inter-OFL.txt`),
//! three weights cut down to the menu's languages by `tools/inter-subset/subset.py`, with their pair
//! kerning. A character Inter has not got (Chinese) is drawn by Windows' own fonts (GDI) on the same
//! baseline, so a mixed line reads as one.
//!
//! Glyphs are rasterised by `ab_glyph` at a quarter-pixel of horizontal position and kept per thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};

/// The three weights the look uses (400, 500, 600).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular = 0,
    Medium = 1,
    SemiBold = 2,
}

impl Weight {
    fn gdi(self) -> i32 {
        [400, 500, 600][self as usize]
    }
}

/// How a text is set: its size (pixels a em), weight, extra space between letters (in ems) and
/// whether its digits take one width each (figures that change keep their place).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub size: f32,
    pub weight: Weight,
    pub tracking: f32,
    pub tabular: bool,
}

impl Style {
    pub const fn new(size: f32, weight: Weight) -> Style {
        Style { size, weight, tracking: 0.0, tabular: false }
    }

    pub const fn tracked(self, em: f32) -> Style {
        Style { tracking: em, ..self }
    }

    pub const fn tabular(self) -> Style {
        Style { tabular: true, ..self }
    }

    /// The same at `k` times the size.
    pub fn at(self, k: f32) -> Style {
        Style { size: self.size * k, ..self }
    }
}

const FILES: [&[u8]; 3] = [
    include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
];

fn fonts() -> Option<&'static [FontRef<'static>; 3]> {
    static FONTS: OnceLock<Option<[FontRef<'static>; 3]>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let parse = |bytes: &'static [u8]| FontRef::try_from_slice(bytes).ok();
            Some([parse(FILES[0])?, parse(FILES[1])?, parse(FILES[2])?])
        })
        .as_ref()
}

/// Whether the embedded fonts were read (they always should be).
pub fn ready() -> bool {
    fonts().is_some()
}

/// Inter's scale for `size` pixels a em (ab_glyph's scale is of the ascent to the descent).
fn scale_of(font: &FontRef<'static>, size: f32) -> PxScale {
    let em = font.units_per_em().unwrap_or(2048.0);
    PxScale::from(size * font.height_unscaled() / em)
}

/// A glyph's coverage, one byte a pixel, and where its box stands from the pen on the baseline.
pub(super) struct Mask {
    pub left: i32,
    pub top: i32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy)]
enum Piece {
    Inter(GlyphId),
    Other(char),
}

/// A text laid out: each glyph and its pen position from the start (before rounding).
pub(super) struct Run {
    placed: Vec<(Piece, f32)>,
    pub width: f32,
    style: Style,
}

/// Whether a character is drawn as a space.
fn blank(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\u{a0}'
}

pub(super) fn layout(text: &str, style: Style) -> Run {
    let mut placed = Vec::with_capacity(text.len());
    let track = style.tracking * style.size;
    let mut x = 0.0f32;
    let Some(fonts) = fonts() else {
        for c in text.chars() {
            placed.push((Piece::Other(c), x));
            x += fallback::advance(c, style) + track;
        }
        return Run { width: (x - track).max(0.0), placed, style };
    };
    let font = &fonts[style.weight as usize];
    let scaled = font.as_scaled(scale_of(font, style.size));
    let digit = if style.tabular {
        ('0'..='9').map(|d| scaled.h_advance(font.glyph_id(d))).fold(0.0f32, f32::max)
    } else {
        0.0
    };
    let mut prev: Option<GlyphId> = None;
    for c in text.chars() {
        let c = if blank(c) { ' ' } else { c };
        let id = font.glyph_id(c);
        if id.0 == 0 {
            placed.push((Piece::Other(c), x));
            x += fallback::advance(c, style) + track;
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            x += scaled.kern(p, id);
        }
        let advance = scaled.h_advance(id);
        if style.tabular && c.is_ascii_digit() {
            placed.push((Piece::Inter(id), x + (digit - advance) / 2.0));
            x += digit;
        } else {
            placed.push((Piece::Inter(id), x));
            x += advance;
        }
        x += track;
        prev = Some(id);
    }
    let width = if placed.is_empty() { 0.0 } else { x - track };
    Run { placed, width, style }
}

/// The width of `text` set in `style`, in pixels.
pub fn width(text: &str, style: Style) -> f32 {
    layout(text, style).width
}

/// Inter's ascent and descent (positive) at `size`, as a line's box is drawn around them.
pub fn extent(size: f32) -> (f32, f32) {
    match fonts() {
        Some(f) => {
            let scaled = f[0].as_scaled(scale_of(&f[0], size));
            (scaled.ascent(), -scaled.descent())
        }
        None => (size * 0.97, size * 0.24),
    }
}

/// The height of Inter's capitals at `size` (a line is centred on them).
pub fn cap_height(size: f32) -> f32 {
    size * 0.727
}

type Key = (Weight, u32, u32, u8);

thread_local! {
    static GLYPHS: RefCell<HashMap<Key, Rc<Mask>>> = RefCell::new(HashMap::new());
}

/// Every glyph of `run` with its pixel position, the pen starting at `x` on the baseline `y`.
pub(super) fn each_glyph(run: &Run, x: f32, y: f32, mut put: impl FnMut(i32, i32, &Mask)) {
    let baseline = y.round() as i32;
    for &(piece, at) in &run.placed {
        let pen = x + at;
        let mask = match piece {
            Piece::Inter(id) => {
                let base = pen.floor();
                let quarter = ((pen - base) * 4.0).round() as u8;
                let (base, quarter) = if quarter == 4 { (base + 1.0, 0) } else { (base, quarter) };
                let key = (run.style.weight, u32::from(id.0), (run.style.size * 16.0).round() as u32, quarter);
                let mask = GLYPHS.with(|g| {
                    let mut g = g.borrow_mut();
                    if g.len() > 4096 {
                        g.clear();
                    }
                    g.entry(key).or_insert_with(|| Rc::new(raster(run.style, id, f32::from(quarter) / 4.0))).clone()
                });
                put(base as i32 + mask.left, baseline + mask.top, &mask);
                continue;
            }
            Piece::Other(' ') => continue,
            Piece::Other(c) => fallback::mask(c, run.style),
        };
        if let Some(mask) = mask {
            put(pen.round() as i32 + mask.left, baseline + mask.top, &mask);
        }
    }
}

fn raster(style: Style, id: GlyphId, offset: f32) -> Mask {
    let empty = Mask { left: 0, top: 0, w: 0, h: 0, data: Vec::new() };
    let Some(fonts) = fonts() else { return empty };
    let font = &fonts[style.weight as usize];
    let glyph = id.with_scale_and_position(scale_of(font, style.size), point(offset, 0.0));
    let Some(outline) = font.outline_glyph(glyph) else { return empty };
    let bounds = outline.px_bounds();
    let (w, h) = (bounds.width().max(0.0) as u32, bounds.height().max(0.0) as u32);
    let mut data = vec![0u8; (w * h) as usize];
    outline.draw(|x, y, c| {
        if x < w && y < h {
            data[(y * w + x) as usize] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
    Mask { left: bounds.min.x as i32, top: bounds.min.y as i32, w, h, data }
}

/// Characters Inter has not got, drawn by Windows' fonts: Chinese in Microsoft YaHei UI
/// (JhengHei UI when the language is Traditional Chinese), anything else in Segoe UI.
mod fallback {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;

    use super::{Mask, Style};

    /// Room around a character in the drawing: GDI's antialiasing reaches past its cell.
    const PAD: i32 = 4;
    const SIDE: u32 = 256;

    struct Gdi {
        dc: HDC,
        bitmap: HBITMAP,
        bits: *mut u8,
        fonts: HashMap<(&'static str, i32, i32), HFONT>,
        drawn: HashMap<(char, u32, i32), Option<Rc<Mask>>>,
        advances: HashMap<(char, u32, i32), f32>,
    }

    impl Drop for Gdi {
        fn drop(&mut self) {
            // SAFETY: objects this thread made; the DC goes first so none is selected after.
            unsafe {
                DeleteDC(self.dc);
                DeleteObject(self.bitmap);
                for &f in self.fonts.values() {
                    DeleteObject(f);
                }
            }
        }
    }

    thread_local! {
        static GDI: RefCell<Option<Gdi>> = const { RefCell::new(None) };
    }

    fn cjk(c: char) -> bool {
        larp_core::i18n::char_width(c) > 1
    }

    fn face(c: char) -> &'static str {
        if !cjk(c) {
            "Segoe UI"
        } else if larp_core::i18n::language() == "zh-TW" {
            "Microsoft JhengHei UI"
        } else {
            "Microsoft YaHei UI"
        }
    }

    fn with<R>(f: impl FnOnce(&mut Gdi) -> R) -> Option<R> {
        GDI.with(|g| {
            let mut g = g.borrow_mut();
            if g.is_none() {
                *g = make();
            }
            g.as_mut().map(f)
        })
    }

    fn make() -> Option<Gdi> {
        // SAFETY: a memory DC and a 32-bit DIB section of our own, selected for the thread's life.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = SIDE as i32;
            info.bmiHeader.biHeight = -(SIDE as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            Some(Gdi {
                dc,
                bitmap,
                bits: bits.cast(),
                fonts: HashMap::new(),
                drawn: HashMap::new(),
                advances: HashMap::new(),
            })
        }
    }

    impl Gdi {
        fn select(&mut self, face: &'static str, px: i32, weight: i32) {
            let font = *self.fonts.entry((face, px, weight)).or_insert_with(|| {
                let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
                // SAFETY: a plain font creation, deleted with the DC.
                unsafe {
                    CreateFontW(
                        -px,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        u32::from(DEFAULT_CHARSET),
                        u32::from(OUT_TT_PRECIS),
                        u32::from(CLIP_DEFAULT_PRECIS),
                        u32::from(ANTIALIASED_QUALITY),
                        u32::from(VARIABLE_PITCH | FF_SWISS),
                        name.as_ptr(),
                    )
                }
            });
            // SAFETY: our DC and a font of ours.
            unsafe { SelectObject(self.dc, font) };
        }
    }

    fn key(c: char, style: Style) -> (char, u32, i32) {
        (c, (style.size * 4.0).round() as u32, style.weight.gdi())
    }

    pub(super) fn advance(c: char, style: Style) -> f32 {
        let k = key(c, style);
        with(|g| {
            if let Some(&a) = g.advances.get(&k) {
                return a;
            }
            g.select(face(c), style.size.round() as i32, k.2);
            let mut units = [0u16; 2];
            let units = c.encode_utf16(&mut units);
            let mut size = SIZE::default();
            // SAFETY: our DC with its font; the character's units.
            unsafe { GetTextExtentPoint32W(g.dc, units.as_ptr(), units.len() as i32, &mut size) };
            let a = size.cx.max(0) as f32;
            g.advances.insert(k, a);
            a
        })
        .unwrap_or(style.size * 0.6)
    }

    pub(super) fn mask(c: char, style: Style) -> Option<Rc<Mask>> {
        let k = key(c, style);
        with(|g| {
            if let Some(found) = g.drawn.get(&k) {
                return found.clone();
            }
            let made = draw(g, c, style).map(Rc::new);
            if g.drawn.len() > 2048 {
                g.drawn.clear();
            }
            g.drawn.insert(k, made.clone());
            made
        })
        .flatten()
    }

    fn draw(g: &mut Gdi, c: char, style: Style) -> Option<Mask> {
        g.select(face(c), style.size.round() as i32, style.weight.gdi());
        let mut units = [0u16; 2];
        let units = c.encode_utf16(&mut units);
        // SAFETY: our DC, its DIB's memory (SIDE x SIDE x 4 bytes), the character's units.
        unsafe {
            let mut metrics: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(g.dc, &mut metrics);
            let mut size = SIZE::default();
            GetTextExtentPoint32W(g.dc, units.as_ptr(), units.len() as i32, &mut size);
            let w = (size.cx + 2 * PAD).clamp(1, SIDE as i32) as u32;
            let h = (size.cy + 2 * PAD).clamp(1, SIDE as i32) as u32;
            for row in 0..h {
                std::ptr::write_bytes(g.bits.add((row * SIDE * 4) as usize), 0, (w * 4) as usize);
            }
            TextOutW(g.dc, PAD, PAD, units.as_ptr(), units.len() as i32);
            GdiFlush();
            let mut data = vec![0u8; (w * h) as usize];
            for y in 0..h {
                for x in 0..w {
                    let p = g.bits.add(((y * SIDE + x) * 4) as usize);
                    data[(y * w + x) as usize] = (*p).max(*p.add(1)).max(*p.add(2));
                }
            }
            Some(Mask { left: -PAD, top: -(PAD + metrics.tmAscent), w, h, data })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fonts_are_read_and_kern() {
        let f = fonts().expect("the embedded fonts");
        let scaled = f[0].as_scaled(scale_of(&f[0], 100.0));
        let kern = scaled.kern(f[0].glyph_id('T'), f[0].glyph_id('o'));
        assert!(kern < -1.0, "T o is kerned in ({kern})");
        assert!(f.iter().all(|font| font.glyph_id('é').0 != 0 && font.glyph_id('Ж').0 != 0 && font.glyph_id('→').0 != 0));
    }

    #[test]
    fn tabular_digits_keep_their_width() {
        let style = Style::new(14.0, Weight::SemiBold).tabular();
        assert_eq!(width("11", style), width("88", style));
        assert!(width("Inter", Style::new(14.0, Weight::Regular)) > 20.0);
    }
}
