//! Per-pixel effects on premultiplied RGBA.
use tiny_skia::{Pixmap, PremultipliedColorU8};
use vf_core::anim::Rgba;

pub fn new(w: u32, h: u32) -> Pixmap {
    Pixmap::new(w.max(1), h.max(1)).expect("valid size")
}

/// Runs `f` on unpremultiplied colour (0..1). Alpha is kept.
pub fn map(p: &mut Pixmap, f: impl Fn(usize, usize, [f32; 3]) -> [f32; 3]) {
    let w = p.width() as usize;
    for (i, px) in p.pixels_mut().iter_mut().enumerate() {
        let a = px.alpha();
        if a == 0 {
            continue;
        }
        let k = 1.0 / a as f32;
        let c = f(i % w, i / w, [px.red() as f32 * k, px.green() as f32 * k, px.blue() as f32 * k]);
        let m = a as f32;
        let q = |v: f32| (v.clamp(0.0, 1.0) * m + 0.5) as u8;
        *px = PremultipliedColorU8::from_rgba(q(c[0]).min(a), q(c[1]).min(a), q(c[2]).min(a), a).unwrap_or(*px);
    }
}

/// Gaussian-like blur: three box passes, at reduced size for large radii.
pub fn blur(p: &mut Pixmap, radius: f32) {
    if radius < 0.4 {
        return;
    }
    let (w, h) = (p.width() as usize, p.height() as usize);
    let f = ((radius / 5.0) as usize).clamp(1, 8);
    if f > 1 && w > f * 4 && h > f * 4 {
        let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
        let mut s = vec![[0f32; 4]; sw * sh];
        let src = p.data();
        for (y, row) in s.chunks_mut(sw).enumerate() {
            for (x, out) in row.iter_mut().enumerate() {
                let (mut acc, mut n) = ([0f32; 4], 0f32);
                for yy in y * f..((y + 1) * f).min(h) {
                    let r = &src[(yy * w + x * f) * 4..(yy * w + ((x + 1) * f).min(w)) * 4];
                    for c in r.chunks_exact(4) {
                        for k in 0..4 {
                            acc[k] += c[k] as f32;
                        }
                        n += 1.0;
                    }
                }
                *out = acc.map(|v| v / n);
            }
        }
        boxes(&mut s, sw, sh, radius / f as f32);
        let dst = p.data_mut();
        for y in 0..h {
            let fy = ((y as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(sh - 1);
            for x in 0..w {
                let fx = ((x as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(sw - 1);
                let (a, b, c, d) = (&s[y0 * sw + x0], &s[y0 * sw + x1], &s[y1 * sw + x0], &s[y1 * sw + x1]);
                let o = (y * w + x) * 4;
                for k in 0..4 {
                    let t = a[k] + (b[k] - a[k]) * tx;
                    let u = c[k] + (d[k] - c[k]) * tx;
                    dst[o + k] = (t + (u - t) * ty + 0.5) as u8;
                }
            }
        }
    } else {
        let mut s: Vec<[f32; 4]> = p.data().chunks_exact(4).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]).collect();
        boxes(&mut s, w, h, radius);
        for (d, s) in p.data_mut().chunks_exact_mut(4).zip(&s) {
            for k in 0..4 {
                d[k] = (s[k] + 0.5) as u8;
            }
        }
    }
}

fn boxes(s: &mut Vec<[f32; 4]>, w: usize, h: usize, sigma2: f32) {
    // Three boxes of radius r approximate a gaussian with sigma = r.
    let r = (sigma2 * 0.6).round().max(1.0) as usize;
    let mut t = vec![[0f32; 4]; s.len()];
    for _ in 0..3 {
        pass(s, &mut t, w, h, r);
        pass(&t, s, h, w, r);
    }
}

/// Horizontal box pass that writes transposed output, so two passes blur both axes.
fn pass(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut acc = [0f32; 4];
        for i in 0..=2 * r {
            let c = row[(i as isize - r as isize).clamp(0, w as isize - 1) as usize];
            for j in 0..4 {
                acc[j] += c[j];
            }
        }
        for x in 0..w {
            dst[x * h + y] = acc.map(|v| v * k);
            let (a, b) = (row[(x + r + 1).min(w - 1)], row[x.saturating_sub(r)]);
            for j in 0..4 {
                acc[j] += a[j] - b[j];
            }
        }
    }
}

/// Solid colour using the alpha of `p`.
pub fn tint_alpha(p: &Pixmap, c: Rgba, strength: f32) -> Pixmap {
    let mut o = p.clone();
    for px in o.pixels_mut() {
        let a = (px.alpha() as f32 / 255.0 * c[3] * strength).clamp(0.0, 1.0);
        let q = |v: f32| (v * a * 255.0 + 0.5) as u8;
        let al = (a * 255.0 + 0.5) as u8;
        *px = PremultipliedColorU8::from_rgba(q(c[0]).min(al), q(c[1]).min(al), q(c[2]).min(al), al).unwrap();
    }
    o
}

/// Adds `src` as light.
pub fn add(p: &mut Pixmap, src: &Pixmap, k: f32) {
    let k = (k.clamp(0.0, 4.0) * 256.0) as u32;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(src.data().chunks_exact(4)) {
        let a = (d[3] as u32 + (s[3] as u32 * k >> 8)).min(255);
        for i in 0..3 {
            d[i] = (d[i] as u32 + (s[i] as u32 * k >> 8)).min(a) as u8;
        }
        d[3] = a as u8;
    }
}

pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn hash(x: usize, y: usize, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ s.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

pub fn grain(p: &mut Pixmap, amount: f32, frame: u32, px: f32) {
    let s = (1.0 / px.max(0.05)).max(1.0);
    map(p, |x, y, c| {
        // Scale coordinates so grain keeps its look in low-resolution previews.
        let n = (hash((x as f32 * s) as usize, (y as f32 * s) as usize, frame) + hash(x + 7, y + 3, frame ^ 91) - 1.0) * 0.09 * amount;
        let k = 1.0 - (luma(c) - 0.45).abs() * 0.9;
        c.map(|v| v + n * k)
    });
}

pub fn vignette(p: &mut Pixmap, amount: f32) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    map(p, |x, y, c| {
        let (u, v) = (x as f32 / w * 2.0 - 1.0, y as f32 / h * 2.0 - 1.0);
        let d = (u * u + v * v) * 0.5;
        let k = 1.0 - amount * 0.75 * d.powf(1.4);
        c.map(|v| v * k)
    });
}

/// Colour correction parameters; zero is neutral.
#[derive(Default, Clone, Copy)]
pub struct GradeV {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub hue: f32,
    pub lift: f32,
}
/// Named looks: parameters plus shadow and highlight tints.
pub fn look(name: &str) -> Option<(GradeV, [f32; 3], [f32; 3])> {
    let g = GradeV::default();
    Some(match name {
        "tealOrange" => (GradeV { contrast: 0.14, saturation: 0.08, ..g }, [-0.045, 0.012, 0.05], [0.05, 0.012, -0.05]),
        "noir" => (GradeV { contrast: 0.35, saturation: -1.0, ..g }, [0.0; 3], [0.0; 3]),
        "vintage" => (GradeV { contrast: -0.08, saturation: -0.22, temperature: 0.12, lift: 0.045, ..g }, [0.03, 0.005, 0.03], [0.03, 0.02, -0.04]),
        "bleach" => (GradeV { contrast: 0.3, saturation: -0.5, ..g }, [0.0, 0.0, 0.01], [0.01, 0.01, 0.0]),
        "cool" => (GradeV { temperature: -0.2, contrast: 0.05, ..g }, [0.0, 0.0, 0.03], [0.0; 3]),
        "warm" => (GradeV { temperature: 0.2, contrast: 0.05, ..g }, [0.02, 0.0, 0.0], [0.02, 0.01, 0.0]),
        "matrix" => (GradeV { contrast: 0.18, saturation: -0.3, ..g }, [-0.02, 0.035, 0.0], [-0.01, 0.045, -0.02]),
        "dream" => (GradeV { contrast: -0.12, saturation: 0.1, exposure: 0.12, lift: 0.03, ..g }, [0.03, 0.0, 0.05], [0.02, 0.0, 0.02]),
        _ => return None,
    })
}
pub fn grade(p: &mut Pixmap, g: GradeV, sh: [f32; 3], hi: [f32; 3], mix: f32) {
    let e = g.exposure.exp2();
    let (s, c) = g.hue.to_radians().sin_cos();
    map(p, |_, _, o| {
        let mut v = [o[0] * e * (1.0 + g.temperature * 0.35), o[1] * e * (1.0 + g.tint * 0.2), o[2] * e * (1.0 - g.temperature * 0.35)];
        if g.hue != 0.0 {
            let r = v;
            v = [
                r[0] * (0.213 + c * 0.787 - s * 0.213) + r[1] * (0.715 - c * 0.715 - s * 0.715) + r[2] * (0.072 - c * 0.072 + s * 0.928),
                r[0] * (0.213 - c * 0.213 + s * 0.143) + r[1] * (0.715 + c * 0.285 + s * 0.140) + r[2] * (0.072 - c * 0.072 - s * 0.283),
                r[0] * (0.213 - c * 0.213 - s * 0.787) + r[1] * (0.715 - c * 0.715 + s * 0.715) + r[2] * (0.072 + c * 0.928 + s * 0.072),
            ];
        }
        let l = luma(v);
        std::array::from_fn(|i| {
            let mut x = l + (v[i] - l) * (1.0 + g.saturation);
            x = (x - 0.45) * (1.0 + g.contrast) + 0.45;
            x += sh[i] * (1.0 - l).max(0.0) + hi[i] * l + g.lift * (1.0 - x.clamp(0.0, 1.0));
            o[i] + (x - o[i]) * mix
        })
    });
}

pub fn pixelate(p: &mut Pixmap, size: f32) {
    let s = size.round().max(1.0) as usize;
    if s < 2 {
        return;
    }
    let (w, h) = (p.width() as usize, p.height() as usize);
    let px = p.pixels_mut();
    for by in (0..h).step_by(s) {
        for bx in (0..w).step_by(s) {
            let c = px[(by + s / 2).min(h - 1) * w + (bx + s / 2).min(w - 1)];
            for y in by..(by + s).min(h) {
                px[y * w + bx..y * w + (bx + s).min(w)].fill(c);
            }
        }
    }
}

/// Copies pixels from moved positions, per colour channel.
pub fn displace(p: &mut Pixmap, f: impl Fn(f32, f32, usize) -> (f32, f32)) {
    let src = p.clone();
    let (w, h) = (p.width() as i32, p.height() as i32);
    let s = src.data();
    let d = p.data_mut();
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            let mut a = 0;
            for k in 0..3 {
                let (sx, sy) = f(x as f32, y as f32, k);
                let (sx, sy) = ((sx.round() as i32).clamp(0, w - 1), (sy.round() as i32).clamp(0, h - 1));
                let i = ((sy * w + sx) * 4) as usize;
                d[o + k] = s[i + k];
                a = a.max(s[i + 3]);
            }
            d[o + 3] = a;
        }
    }
}

pub fn glitch(p: &mut Pixmap, amount: f32, frame: u32, px: f32) {
    if amount <= 0.0 {
        return;
    }
    let band = (26.0 * px).max(2.0);
    displace(p, |x, y, k| {
        let b = (y / band) as usize;
        let on = hash(b, 1, frame / 2) < 0.28 * amount.min(2.0);
        let dx = if on { (hash(b, 2, frame / 2) - 0.5) * 150.0 * amount * px } else { 0.0 };
        (x + dx + (k as f32 - 1.0) * 7.0 * amount * px, y)
    });
}

pub fn sharpen(p: &mut Pixmap, amount: f32) {
    let mut b = p.clone();
    blur(&mut b, 1.6);
    let bd = b.data().to_vec();
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(bd.chunks_exact(4)) {
        for k in 0..3 {
            d[k] = (d[k] as f32 + (d[k] as f32 - s[k] as f32) * amount).clamp(0.0, d[3] as f32) as u8;
        }
    }
}

/// Bright areas spread as light.
pub fn bloom(p: &mut Pixmap, amount: f32, px: f32) {
    let mut b = p.clone();
    map(&mut b, |_, _, c| {
        let k = ((luma(c) - 0.6) / 0.4).clamp(0.0, 1.0);
        c.map(|v| v * k)
    });
    let mut wide = b.clone();
    blur(&mut b, 14.0 * px);
    blur(&mut wide, 60.0 * px);
    for (d, (a, b)) in p.data_mut().chunks_exact_mut(4).zip(b.data().chunks_exact(4).zip(wide.data().chunks_exact(4))) {
        for k in 0..3 {
            let l = (a[k] as f32 * 0.6 + b[k] as f32 * 0.7) * amount / 255.0;
            let v = d[k] as f32 / 255.0;
            d[k] = ((1.0 - (1.0 - v) * (1.0 - l).max(0.0)) * 255.0).min(d[3] as f32) as u8;
        }
    }
}

pub fn halftone(p: &mut Pixmap, size: f32) {
    let s = size.max(3.0);
    let src = p.clone();
    let (w, h) = (p.width() as f32, p.height() as f32);
    let (sn, cs) = 0.4f32.sin_cos();
    map(p, |x, y, c| {
        let (x, y) = (x as f32, y as f32);
        let (u, v) = ((x * cs + y * sn) / s, (y * cs - x * sn) / s);
        let (cu, cv) = (u.floor() + 0.5, v.floor() + 0.5);
        let (cx, cy) = ((cu * cs - cv * sn) * s, (cu * sn + cv * cs) * s);
        let q = src.pixel(cx.clamp(0.0, w - 1.0) as u32, cy.clamp(0.0, h - 1.0) as u32).map(|q| luma([q.red() as f32 / 255.0, q.green() as f32 / 255.0, q.blue() as f32 / 255.0])).unwrap_or(0.0);
        let r = (1.0 - q).sqrt() * 0.72;
        let k = ((r - (u - cu).hypot(v - cv)) * s).clamp(0.0, 1.0);
        c.map(|v| (v + 0.35).min(1.0) * (1.0 - k) + v * 0.35 * k)
    });
}
