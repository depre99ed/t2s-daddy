//! The menu's tab icons: Material Symbols (Rounded, filled; Apache-2.0, `assets/icons/`), one SVG
//! file each. Only their outlines are used: the `d` of each `<path>` (a `viewBox 0 -960 960 960`)
//! is flattened to polygons and filled, anti-aliased, with the non-zero rule.
//!
//! To change an icon, point its line of [`SOURCES`] at another file of `assets/icons/`.

use std::sync::OnceLock;

/// An icon of a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Graphics,
    Advanced,
    Controls,
    Interface,
    Saves,
    Music,
    Runner,
}

/// Each icon's file, in the order of [`Icon`].
const SOURCES: [&str; 7] = [
    include_str!("../../../assets/icons/display_settings.svg"),
    include_str!("../../../assets/icons/tune.svg"),
    include_str!("../../../assets/icons/sports_esports.svg"),
    include_str!("../../../assets/icons/dashboard.svg"),
    include_str!("../../../assets/icons/save.svg"),
    include_str!("../../../assets/icons/headphones.svg"),
    include_str!("../../../assets/icons/memory.svg"),
];

/// The viewBox's side: 960 units, y from -960 to 0.
const SIDE: f32 = 960.0;

type Poly = Vec<(f32, f32)>;

fn outlines(icon: Icon) -> &'static [Poly] {
    static CACHE: OnceLock<Vec<Vec<Poly>>> = OnceLock::new();
    &CACHE.get_or_init(|| SOURCES.iter().map(|svg| paths_of(svg)).collect())[icon as usize]
}

/// Every `d="…"` of the file, flattened.
fn paths_of(svg: &str) -> Vec<Poly> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(i) = rest.find(" d=\"") {
        rest = &rest[i + 4..];
        let end = rest.find('"').unwrap_or(rest.len());
        out.extend(flatten(&rest[..end]));
        rest = &rest[end..];
    }
    out
}

/// Numbers and command letters of a path's data.
fn tokens(d: &str) -> Vec<Result<f32, char>> {
    let b = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() {
            out.push(Err(c));
            i += 1;
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            let start = i;
            i += 1;
            let mut dot = c == '.';
            while i < b.len() {
                let n = b[i] as char;
                if n.is_ascii_digit() {
                    i += 1;
                } else if n == '.' && !dot {
                    dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Ok(d[start..i].parse().unwrap_or(0.0)));
        } else {
            i += 1;
        }
    }
    out
}

fn cubic(poly: &mut Poly, p: [(f32, f32); 4]) {
    for k in 1..=16 {
        let t = k as f32 / 16.0;
        let m = 1.0 - t;
        let (a, b, c, d) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
        poly.push((a * p[0].0 + b * p[1].0 + c * p[2].0 + d * p[3].0, a * p[0].1 + b * p[1].1 + c * p[2].1 + d * p[3].1));
    }
}

/// A path's data as closed polygons (arcs are not used by these icons and end in a line).
fn flatten(d: &str) -> Vec<Poly> {
    let toks = tokens(d);
    let mut polys: Vec<Poly> = Vec::new();
    let mut cur: Poly = Vec::new();
    let (mut pen, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    // The last control point, for the smooth commands.
    let mut last_c: Option<(f32, f32)> = None;
    let mut last_q: Option<(f32, f32)> = None;
    let mut i = 0;
    let mut cmd = 'M';
    let need = |c: char| match c.to_ascii_uppercase() {
        'M' | 'L' | 'T' => 2,
        'H' | 'V' => 1,
        'C' => 6,
        'S' | 'Q' => 4,
        'A' => 7,
        _ => 0,
    };
    while i < toks.len() {
        if let Err(c) = toks[i] {
            cmd = c;
            i += 1;
            if c == 'z' || c == 'Z' {
                if !cur.is_empty() {
                    polys.push(std::mem::take(&mut cur));
                }
                pen = start;
                last_c = None;
                last_q = None;
                continue;
            }
        }
        let n = need(cmd);
        if n == 0 || i + n > toks.len() {
            break;
        }
        let mut a = [0.0f32; 7];
        for (k, slot) in a.iter_mut().enumerate().take(n) {
            match toks[i + k] {
                Ok(v) => *slot = v,
                Err(_) => return polys,
            }
        }
        i += n;
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { pen } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => {
                if !cur.is_empty() {
                    polys.push(std::mem::take(&mut cur));
                }
                pen = (a[0] + ox, a[1] + oy);
                start = pen;
                cur.push(pen);
                // Further pairs are lines.
                cmd = if rel { 'l' } else { 'L' };
                last_c = None;
                last_q = None;
            }
            'L' => {
                pen = (a[0] + ox, a[1] + oy);
                cur.push(pen);
                last_c = None;
                last_q = None;
            }
            'H' => {
                pen = (a[0] + ox, pen.1);
                cur.push(pen);
                last_c = None;
                last_q = None;
            }
            'V' => {
                pen = (pen.0, a[0] + oy);
                cur.push(pen);
                last_c = None;
                last_q = None;
            }
            'C' => {
                let (p1, p2, p3) = ((a[0] + ox, a[1] + oy), (a[2] + ox, a[3] + oy), (a[4] + ox, a[5] + oy));
                cubic(&mut cur, [pen, p1, p2, p3]);
                pen = p3;
                last_c = Some(p2);
                last_q = None;
            }
            'S' => {
                let p1 = last_c.map_or(pen, |c| (2.0 * pen.0 - c.0, 2.0 * pen.1 - c.1));
                let (p2, p3) = ((a[0] + ox, a[1] + oy), (a[2] + ox, a[3] + oy));
                cubic(&mut cur, [pen, p1, p2, p3]);
                pen = p3;
                last_c = Some(p2);
                last_q = None;
            }
            'Q' | 'T' => {
                let (q, end) = if cmd.to_ascii_uppercase() == 'Q' {
                    ((a[0] + ox, a[1] + oy), (a[2] + ox, a[3] + oy))
                } else {
                    (last_q.map_or(pen, |c| (2.0 * pen.0 - c.0, 2.0 * pen.1 - c.1)), (a[0] + ox, a[1] + oy))
                };
                // A quadratic as the cubic with the same curve.
                let p1 = (pen.0 + 2.0 / 3.0 * (q.0 - pen.0), pen.1 + 2.0 / 3.0 * (q.1 - pen.1));
                let p2 = (end.0 + 2.0 / 3.0 * (q.0 - end.0), end.1 + 2.0 / 3.0 * (q.1 - end.1));
                cubic(&mut cur, [pen, p1, p2, end]);
                pen = end;
                last_q = Some(q);
                last_c = None;
            }
            _ => {
                pen = (a[5] + ox, a[6] + oy);
                cur.push(pen);
            }
        }
    }
    if !cur.is_empty() {
        polys.push(cur);
    }
    polys
}

/// Calls `put(x, y, coverage)` for every pixel the icon covers when drawn `size` pixels wide with
/// its top left corner at `(x, y)`; coverage 0 to 1, anti-aliased (4 sub-rows a pixel, exact
/// across).
pub(super) fn fill(icon: Icon, x: f32, y: f32, size: f32, mut put: impl FnMut(i32, i32, f32)) {
    const SUB: usize = 4;
    let k = size / SIDE;
    // Edges in pixels, each from its upper end down: (x0, y0, x1, y1, direction).
    let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
    for poly in outlines(icon) {
        for n in 0..poly.len() {
            let (a, b) = (poly[n], poly[(n + 1) % poly.len()]);
            let (ax, ay) = (x + a.0 * k, y + (a.1 + SIDE) * k);
            let (bx, by) = (x + b.0 * k, y + (b.1 + SIDE) * k);
            if ay < by {
                edges.push((ax, ay, bx, by, 1));
            } else if by < ay {
                edges.push((bx, by, ax, ay, -1));
            }
        }
    }
    let (first, last) = (y.floor() as i32 - 1, (y + size).ceil() as i32 + 1);
    let (left, width) = (x.floor() as i32 - 1, (size.ceil() as usize) + 3);
    let mut acc = vec![0.0f32; width];
    let mut hits: Vec<(f32, i32)> = Vec::new();
    for py in first..last {
        acc.iter_mut().for_each(|v| *v = 0.0);
        for s in 0..SUB {
            let sy = py as f32 + (s as f32 + 0.5) / SUB as f32;
            hits.clear();
            for &(x0, y0, x1, y1, dir) in &edges {
                if sy >= y0 && sy < y1 {
                    hits.push((x0 + (x1 - x0) * (sy - y0) / (y1 - y0), dir));
                }
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            let mut from = 0.0;
            for &(hx, dir) in &hits {
                let before = wind;
                wind += dir;
                if before == 0 && wind != 0 {
                    from = hx;
                } else if before != 0 && wind == 0 {
                    // Span from..hx.
                    let (a, b) = (from - left as f32, hx - left as f32);
                    let (ia, ib) = ((a.floor().max(0.0)) as usize, (b.ceil().max(0.0) as usize).min(width));
                    for (p, slot) in acc.iter_mut().enumerate().take(ib).skip(ia) {
                        let over = (b.min(p as f32 + 1.0) - a.max(p as f32)).clamp(0.0, 1.0);
                        *slot += over / SUB as f32;
                    }
                }
            }
        }
        for (p, &v) in acc.iter().enumerate() {
            if v > 0.0 {
                put(left + p as i32, py, v.min(1.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every icon parses to closed outlines and fills a believable share of its square.
    #[test]
    fn every_icon_is_filled() {
        for icon in [Icon::Graphics, Icon::Advanced, Icon::Controls, Icon::Interface, Icon::Saves, Icon::Music, Icon::Runner] {
            assert!(!outlines(icon).is_empty());
            let mut sum = 0.0;
            let mut outside = false;
            fill(icon, 0.0, 0.0, 24.0, |x, y, c| {
                sum += c;
                outside |= !(-1..25).contains(&x) || !(-1..25).contains(&y);
            });
            assert!(sum > 60.0 && sum < 420.0, "{icon:?}: {sum}");
            assert!(!outside, "{icon:?} leaves its square");
        }
    }
}
