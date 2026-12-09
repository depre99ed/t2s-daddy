//! A picture painted on the processor: premultiplied RGBA bytes, shapes smoothed at their edges,
//! and Inter text (`super::text`). Given back with straight alpha, as the overlay blends it.

use super::text::{self, Style};
use super::tokens::Rgb;

pub(crate) struct Canvas {
    pub w: u32,
    pub h: u32,
    /// Premultiplied R, G, B, A.
    px: Vec<[u8; 4]>,
}

#[allow(clippy::too_many_arguments)]
impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas { w, h, px: vec![[0; 4]; (w * h) as usize] }
    }

    /// `color` at `a` over pixel `(x, y)`.
    #[inline]
    fn put(&mut self, x: i32, y: i32, color: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let p = &mut self.px[(y as u32 * self.w + x as u32) as usize];
        let keep = 1.0 - a;
        for i in 0..3 {
            p[i] = (f32::from(color[i]) * a + f32::from(p[i]) * keep).round() as u8;
        }
        p[3] = (255.0 * a + f32::from(p[3]) * keep).round() as u8;
    }

    /// The whole picture `color` at `a` (what was there is replaced).
    pub fn fill(&mut self, color: Rgb, a: f32) {
        let v = [0, 1, 2].map(|i| (f32::from(color[i]) * a).round() as u8);
        self.px.fill([v[0], v[1], v[2], (255.0 * a).round() as u8]);
    }

    /// A rectangle, its edges smoothed where they fall inside a pixel.
    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Rgb, a: f32) {
        let (w, h) = (self.w as i32, self.h as i32);
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                self.put(x, y, color, a * cx * cy);
            }
        }
    }

    /// A shape given by its signed distance (negative inside) over the box `b`.
    fn shape(&mut self, b: (f32, f32, f32, f32), color: Rgb, a: f32, d: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w as i32, self.h as i32);
        for y in (b.1.floor() as i32 - 1).max(0)..(b.3.ceil() as i32 + 1).min(h) {
            for x in (b.0.floor() as i32 - 1).max(0)..(b.2.ceil() as i32 + 1).min(w) {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.put(x, y, color, a * cover);
                }
            }
        }
    }

    /// A rectangle with corners rounded to `r`.
    pub fn rounded(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, color: Rgb, a: f32) {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        self.shape((x0, y0, x1, y1), color, a, |px, py| {
            let (qx, qy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            outside + qx.max(qy).min(0.0) - r
        });
    }

    /// The outline of a rounded rectangle, `t` thick, inside its box.
    pub fn rounded_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, t: f32, color: Rgb, a: f32) {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        self.shape((x0, y0, x1, y1), color, a, |px, py| {
            let (qx, qy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d = outside + qx.max(qy).min(0.0) - r;
            (d + t / 2.0).abs() - t / 2.0
        });
    }

    /// What a rounded rectangle covers that the same one moved by `(dx, dy)` does not: a bar along
    /// the edge it is moved away from (`dx` 2: a 2 pixel bar curving round the left side), as an
    /// inset edge. Used for the picked row's bar and the segmented control's inner shade.
    pub fn crescent(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, (dx, dy): (f32, f32), color: Rgb, a: f32) {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        let sdf = move |px: f32, py: f32, cx: f32, cy: f32| {
            let (qx, qy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
            (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
        };
        self.shape((x0, y0, x1, y1), color, a, |px, py| sdf(px, py, cx, cy).max(-sdf(px, py, cx + dx, cy + dy)));
    }

    /// A tab's icon, `size` pixels wide with its top left corner at `(x, y)`.
    pub fn icon(&mut self, x: f32, y: f32, size: f32, icon: super::icons::Icon, color: Rgb, a: f32) {
        let mut cover: Vec<(i32, i32, f32)> = Vec::new();
        super::icons::fill(icon, x, y, size, |px, py, c| cover.push((px, py, c)));
        for (px, py, c) in cover {
            self.put(px, py, color, a * c);
        }
    }

    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, color: Rgb, a: f32) {
        self.shape((cx - r, cy - r, cx + r, cy + r), color, a, |px, py| {
            ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r
        });
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, color: Rgb, a: f32) {
        self.shape((cx - r - t, cy - r - t, cx + r + t, cy + r + t), color, a, |px, py| {
            (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() - t / 2.0
        });
    }

    /// A stroke from `p` to `q`, `t` thick, with round ends.
    pub fn line(&mut self, p: (f32, f32), q: (f32, f32), t: f32, color: Rgb, a: f32) {
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (p.0.min(q.0) - r, p.1.min(q.1) - r, p.0.max(q.0) + r, p.1.max(q.1) + r);
        self.shape(b, color, a, |x, y| {
            let s = (((x - p.0) * dx + (y - p.1) * dy) / len2).clamp(0.0, 1.0);
            ((x - p.0 - s * dx).powi(2) + (y - p.1 - s * dy).powi(2)).sqrt() - r
        });
    }

    /// A chevron pointing right (or left), its middle at `(x, y)`, `h` high.
    pub fn chevron(&mut self, x: f32, y: f32, h: f32, right: bool, t: f32, color: Rgb, a: f32) {
        let w = h * 0.5 * if right { 1.0 } else { -1.0 };
        self.line((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y), t, color, a);
        self.line((x + w / 2.0, y), (x - w / 2.0, y + h / 2.0), t, color, a);
    }

    /// `text` with its pen at `x` on the baseline `y`; its width.
    pub fn text(&mut self, x: f32, y: f32, text: &str, style: Style, color: Rgb, a: f32) -> f32 {
        let run = text::layout(text, style);
        let (w, h) = (self.w as i32, self.h as i32);
        let px = &mut self.px;
        text::each_glyph(&run, x, y, |gx, gy, mask| {
            for my in 0..mask.h as i32 {
                let yy = gy + my;
                if yy < 0 || yy >= h {
                    continue;
                }
                for mx in 0..mask.w as i32 {
                    let xx = gx + mx;
                    let m = mask.data[(my as u32 * mask.w + mx as u32) as usize];
                    if m == 0 || xx < 0 || xx >= w {
                        continue;
                    }
                    let cover = contrast(f32::from(m) / 255.0) * a;
                    let p = &mut px[(yy * w + xx) as usize];
                    let keep = 1.0 - cover;
                    for i in 0..3 {
                        p[i] = (f32::from(color[i]) * cover + f32::from(p[i]) * keep).round() as u8;
                    }
                    p[3] = (255.0 * cover + f32::from(p[3]) * keep).round() as u8;
                }
            }
        });
        run.width
    }

    /// `text` ending at `right`; where it begins.
    pub fn text_right(&mut self, right: f32, y: f32, text: &str, style: Style, color: Rgb, a: f32) -> f32 {
        let w = text::width(text, style);
        self.text(right - w, y, text, style, color, a);
        right - w
    }

    /// The picture, straight alpha.
    pub fn finish(self) -> Vec<[u8; 4]> {
        self.px
            .into_iter()
            .map(|p| match p[3] {
                0 => [0, 0, 0, 0],
                a => {
                    let un = |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                    [un(p[0]), un(p[1]), un(p[2]), a]
                }
            })
            .collect()
    }
}

/// Light text on a dark ground reads thin when its coverage is laid on as it is: a little lift.
fn contrast(c: f32) -> f32 {
    c.powf(0.85)
}

/// `text` cut with "…" to fit `room` pixels.
pub(crate) fn fit(text: &str, style: Style, room: f32) -> String {
    if text::width(text, style) <= room {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (0..chars.len()).rev() {
        let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
        if text::width(&cut, style) <= room {
            return cut;
        }
    }
    String::new()
}

/// `text` broken into lines no wider than `room` (between words, or between characters in a
/// Chinese text).
pub(crate) fn wrap(text: &str, style: Style, room: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let cjk = text.chars().any(|c| larp_core::i18n::char_width(c) > 1);
    let pieces: Vec<String> =
        if cjk { text.chars().map(String::from).collect() } else { text.split_whitespace().map(|w| format!("{w} ")).collect() };
    for p in pieces {
        let next = format!("{line}{p}");
        if !line.is_empty() && text::width(next.trim_end(), style) > room {
            lines.push(line.trim_end().to_owned());
            line = p;
        } else {
            line = next;
        }
    }
    if !line.trim().is_empty() {
        lines.push(line.trim_end().to_owned());
    }
    lines
}
