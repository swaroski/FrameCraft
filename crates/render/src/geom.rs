//! Path building, trimming, morphing and hand-drawn distortion.
use tiny_skia::{Path, PathBuilder, PathSegment, Point, Rect, Transform};
use vf_core::noise1;

pub type Pt = [f32; 2];
/// Flattened sub-path: points and whether it is closed.
pub type Poly = (Vec<Pt>, bool);

pub fn flatten(p: &Path) -> Vec<Poly> {
    let mut out: Vec<Poly> = vec![];
    let mut cur: Vec<Pt> = vec![];
    let mut last = [0.0, 0.0];
    let steps = |len: f32| (len / 6.0).ceil().clamp(4.0, 64.0) as usize;
    let d = |a: Pt, b: Pt| (a[0] - b[0]).hypot(a[1] - b[1]);
    for s in p.segments() {
        match s {
            PathSegment::MoveTo(a) => {
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), false));
                }
                cur = vec![[a.x, a.y]];
                last = [a.x, a.y];
            }
            PathSegment::LineTo(a) => {
                cur.push([a.x, a.y]);
                last = [a.x, a.y];
            }
            PathSegment::QuadTo(c, b) => {
                let (c, b) = ([c.x, c.y], [b.x, b.y]);
                let n = steps(d(last, c) + d(c, b));
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    cur.push(std::array::from_fn(|k| u * u * last[k] + 2.0 * u * t * c[k] + t * t * b[k]));
                }
                last = b;
            }
            PathSegment::CubicTo(c, e, b) => {
                let (c, e, b) = ([c.x, c.y], [e.x, e.y], [b.x, b.y]);
                let n = steps(d(last, c) + d(c, e) + d(e, b));
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    cur.push(std::array::from_fn(|k| u * u * u * last[k] + 3.0 * u * u * t * c[k] + 3.0 * u * t * t * e[k] + t * t * t * b[k]));
                }
                last = b;
            }
            PathSegment::Close => {
                if cur.len() > 1 {
                    last = cur[0];
                    out.push((std::mem::take(&mut cur), true));
                    cur = vec![last];
                }
            }
        }
    }
    if cur.len() > 1 {
        out.push((cur, false));
    }
    out
}

pub fn build(polys: &[Poly]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for (p, closed) in polys {
        for (i, a) in p.iter().enumerate() {
            if i == 0 { b.move_to(a[0], a[1]) } else { b.line_to(a[0], a[1]) }
        }
        if *closed {
            b.close();
        }
    }
    b.finish()
}

fn seg_len(p: &Poly) -> f32 {
    let mut l: f32 = p.0.windows(2).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).sum();
    if p.1 {
        let (a, b) = (p.0[0], p.0[p.0.len() - 1]);
        l += (a[0] - b[0]).hypot(a[1] - b[1]);
    }
    l
}

/// Point and direction at `f` (0..1) of a polyline.
pub fn along(p: &[Pt], f: f32) -> (Pt, Pt) {
    let total: f32 = p.windows(2).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).sum();
    let mut left = total * f.clamp(0.0, 1.0);
    for w in p.windows(2) {
        let l = (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1]);
        if left <= l && l > 0.0 {
            let k = left / l;
            return ([w[0][0] + (w[1][0] - w[0][0]) * k, w[0][1] + (w[1][1] - w[0][1]) * k], [(w[1][0] - w[0][0]) / l, (w[1][1] - w[0][1]) / l]);
        }
        left -= l;
    }
    (p.last().copied().unwrap_or([0.0; 2]), [1.0, 0.0])
}

/// Keeps the part between two fractions of each sub-path.
pub fn trim(polys: &[Poly], a: f32, b: f32) -> Vec<Poly> {
    let (a, b) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
    if a <= 0.0 && b >= 1.0 {
        return polys.to_vec();
    }
    let mut out = vec![];
    for p in polys {
        let total = seg_len(p);
        let (s, e) = (total * a, total * b);
        if e <= s || total <= 0.0 {
            continue;
        }
        let mut pts = p.0.clone();
        if p.1 {
            pts.push(p.0[0]);
        }
        let (mut at, mut run) = (0.0, vec![]);
        for w in pts.windows(2) {
            let l = (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1]);
            if l > 0.0 && at + l > s && at < e {
                let f = |x: f32| -> Pt {
                    let k = ((x - at) / l).clamp(0.0, 1.0);
                    [w[0][0] + (w[1][0] - w[0][0]) * k, w[0][1] + (w[1][1] - w[0][1]) * k]
                };
                if run.is_empty() {
                    run.push(f(s));
                }
                run.push(f(e));
            }
            at += l;
        }
        if run.len() > 1 {
            out.push((run, false));
        }
    }
    out
}

fn resample(p: &Poly, n: usize) -> Vec<Pt> {
    let mut pts = p.0.clone();
    if p.1 {
        pts.push(p.0[0]);
    }
    let m = if p.1 { n as f32 } else { (n - 1).max(1) as f32 };
    (0..n).map(|i| along(&pts, i as f32 / m).0).collect()
}

fn area(p: &[Pt]) -> f32 {
    (0..p.len()).map(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); a[0] * b[1] - b[0] * a[1] }).sum::<f32>() / 2.0
}

/// Blends one shape into another. Sub-paths are paired by size, points by nearest rotation.
pub fn morph(a: &[Poly], b: &[Poly], f: f32) -> Vec<Poly> {
    if a.is_empty() || b.is_empty() {
        return if f < 0.5 { a.to_vec() } else { b.to_vec() };
    }
    const N: usize = 180;
    let order = |v: &[Poly]| {
        let mut v = v.to_vec();
        v.sort_by(|x, y| seg_len(y).total_cmp(&seg_len(x)));
        v
    };
    let (a, b) = (order(a), order(b));
    (0..a.len().max(b.len()))
        .map(|i| {
            // Missing partners grow from, or shrink to, their own centre.
            let point = |p: &Poly| {
                let n = p.0.len() as f32;
                let c = p.0.iter().fold([0.0, 0.0], |s, q| [s[0] + q[0] / n, s[1] + q[1] / n]);
                (vec![c; 2], p.1)
            };
            let (x, y) = match (a.get(i), b.get(i)) {
                (Some(x), Some(y)) => (x.clone(), y.clone()),
                (Some(x), None) => (x.clone(), point(x)),
                (None, Some(y)) => (point(y), y.clone()),
                _ => unreachable!(),
            };
            let (p, mut q) = (resample(&x, N), resample(&y, N));
            if x.1 && y.1 {
                if area(&p) * area(&q) < 0.0 {
                    q.reverse();
                }
                let cost = |o: usize| (0..N).step_by(6).map(|k| { let (a, b) = (p[k], q[(k + o) % N]); (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) }).sum::<f32>();
                let best = (0..N).step_by(3).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(0);
                q.rotate_left(best);
            }
            (p.iter().zip(&q).map(|(a, b)| [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]).collect(), if f < 0.5 { x.1 } else { y.1 })
        })
        .collect()
}

/// Displaces a path like a hand-drawn line. `unit` is the size of a design pixel in path units. `frame` selects the redraw.
pub fn rough(polys: &[Poly], amount: f32, unit: f32, seed: u64, frame: u64) -> Vec<Poly> {
    let s = seed ^ frame.wrapping_mul(0x9E37_79B9);
    polys
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let len = seg_len(p);
            let n = ((len / (9.0 * unit)).ceil() as usize).clamp(3, 600);
            let mut r = resample(p, n);
            let mut at = 0.0;
            let mut prev = r[0];
            for (k, q) in r.iter_mut().enumerate() {
                at += (q[0] - prev[0]).hypot(q[1] - prev[1]);
                prev = *q;
                // Closed shapes fade the offset at the seam so the ends still meet.
                let edge = if p.1 { let f = k as f32 / n as f32; (f.min(1.0 - f) * 10.0).min(1.0) } else { 1.0 };
                let x = at as f64 / (46.0 * unit as f64) + i as f64 * 31.0;
                q[0] += noise1(s, x) as f32 * amount * edge;
                q[1] += noise1(s ^ 0xABCD, x) as f32 * amount * edge;
            }
            (r, p.1)
        })
        .collect()
}

/// Smooth curve through points.
pub fn spline(p: &[Pt], closed: bool) -> Vec<Pt> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let n = p.len();
    let g = |i: isize| if closed { p[i.rem_euclid(n as isize) as usize] } else { p[i.clamp(0, n as isize - 1) as usize] };
    let segs = if closed { n } else { n - 1 };
    let mut out = vec![];
    for i in 0..segs as isize {
        let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
        for k in 0..14 {
            let t = k as f32 / 14.0;
            out.push(std::array::from_fn(|j| 0.5 * (2.0 * b[j] + (c[j] - a[j]) * t + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - d[j]) * t * t + (3.0 * b[j] - a[j] - 3.0 * c[j] + d[j]) * t * t * t)));
        }
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}

pub fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.01 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let k = r * 0.447_715;
    let (x2, y2) = (x + w, y + h);
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(x2 - r, y);
    b.cubic_to(x2 - k, y, x2, y + k, x2, y + r);
    b.line_to(x2, y2 - r);
    b.cubic_to(x2, y2 - k, x2 - k, y2, x2 - r, y2);
    b.line_to(x + r, y2);
    b.cubic_to(x + k, y2, x, y2 - k, x, y2 - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + k, x + k, y, x + r, y);
    b.close();
    b.finish()
}

/// SVG files may embed images but never read other files.
pub fn resolvers() -> resvg::usvg::Resolvers<'static> {
    let mut r = resvg::usvg::Resolvers::default();
    r.image_href.resolve_string = Box::new(|_, _, _| None);
    r
}

/// Parses SVG path data.
pub fn svg_path(d: &str) -> Option<Path> {
    let clean: String = d.chars().filter(|c| c.is_ascii_alphanumeric() || " ,.-+\n\t".contains(*c)).collect();
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="8000" height="8000"><path d="{clean}" fill="black"/></svg>"#);
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default(), &resolvers()).ok()?;
    fn first(g: &resvg::usvg::Group) -> Option<Path> {
        g.children().iter().find_map(|n| match n {
            resvg::usvg::Node::Path(p) => Some(p.data().clone()),
            resvg::usvg::Node::Group(g) => first(g),
            _ => None,
        })
    }
    first(tree.root())
}

pub fn centre(p: Path) -> Option<Path> {
    let b = p.bounds();
    p.transform(Transform::from_translate(-(b.left() + b.right()) / 2.0, -(b.top() + b.bottom()) / 2.0))
}

pub fn map_pt(t: &Transform, p: Pt) -> Pt {
    let mut q = [Point::from_xy(p[0], p[1])];
    t.map_points(&mut q);
    [q[0].x, q[0].y]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trims_and_morphs() {
        let line = vec![(vec![[0.0, 0.0], [10.0, 0.0]], false)];
        assert_eq!(trim(&line, 0.25, 0.5)[0].0, vec![[2.5, 0.0], [5.0, 0.0]]);
        assert!(trim(&line, 0.5, 0.5).is_empty());
        let sq = flatten(&round_rect(0.0, 0.0, 10.0, 10.0, 0.0).unwrap());
        assert!(sq[0].1);
        let half = trim(&sq, 0.0, 0.5);
        assert!((seg_len(&half[0]) - 20.0).abs() < 0.01);
        let big = flatten(&round_rect(-5.0, -5.0, 20.0, 20.0, 0.0).unwrap());
        assert!((area(&morph(&sq, &big, 1.0)[0].0).abs() - 400.0).abs() < 12.0);
        assert!(svg_path("M0 0 L10 0 L10 10 Z").is_some() && svg_path("\"><script>").is_none());
    }
}
