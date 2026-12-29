//! Procedural backdrops and particles.
use crate::{draw::*, effects, geom::*, Cx};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};
use vf_core::{anim::Rgba, rand01, Backdrop, ParticleKind as PK, Particles, PatternKind as K};

fn n2(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |a: f32, b: f32| {
        let mut h = (a as i32 as u32).wrapping_mul(374_761_393) ^ (b as i32 as u32).wrapping_mul(668_265_263) ^ s.wrapping_mul(974_634_777);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let (a, b) = (h(xi, yi) + (h(xi + 1.0, yi) - h(xi, yi)) * u, h(xi, yi + 1.0) + (h(xi + 1.0, yi + 1.0) - h(xi, yi + 1.0)) * u);
    a + (b - a) * v
}
fn fbm(mut x: f32, mut y: f32, s: u32) -> f32 {
    let (mut a, mut v) = (0.5, 0.0);
    for i in 0..4 {
        v += a * n2(x, y, s + i);
        (x, y) = (x * 1.62 + y * 1.18, y * 1.62 - x * 1.18);
        a *= 0.5;
    }
    v / 0.9375
}
fn ramp(c: &[Rgba], t: f32) -> Rgba {
    let f = t.clamp(0.0, 1.0) * (c.len() - 1) as f32;
    let i = (f as usize).min(c.len().saturating_sub(2));
    let k = f - i as f32;
    let (a, b) = (c[i], c[(i + 1).min(c.len() - 1)]);
    std::array::from_fn(|j| a[j] + (b[j] - a[j]) * k)
}

pub fn backdrop(cv: &mut Pixmap, k: &Backdrop, cx: &Cx, w: f32, h: f32) {
    let mut c: Vec<Rgba> = k.colors.iter().map(|c| cx.name(c)).collect();
    for d in ["bg", "surface", "accent"].iter().skip(c.len()) {
        c.push(cx.name(d));
    }
    let am = k.amount.get(&cx.c) as f32;
    let (s, t) = (k.size.max(0.05) as f32, (cx.c.t * k.speed) as f32);
    let sd = cx.c.seed as u32 & 0xffff;
    let base = c[0];
    // Smooth patterns are computed small and enlarged; detail patterns at full size.
    let raster = |cv: &mut Pixmap, div: f32, f: &(dyn Fn(f32, f32) -> Rgba + Sync)| {
        use rayon::prelude::*;
        let px = cx.px() / div;
        let (pw, ph) = (((w * px) as u32).clamp(2, 8192), ((h * px) as u32).clamp(2, 8192));
        let mut o = effects::new(pw, ph);
        o.pixels_mut().par_chunks_mut(pw as usize).enumerate().for_each(|(y, row)| {
            for (x, q) in row.iter_mut().enumerate() {
                let v = f((x as f32 + 0.5) / pw as f32 * w, (y as f32 + 0.5) / ph as f32 * h);
                // A little noise hides banding in slow gradients.
                let d = ((x as u32).wrapping_mul(1_664_525) ^ (y as u32).wrapping_mul(1_013_904_223)).wrapping_mul(2_654_435_761) >> 24;
                let d = d as f32 / 255.0;
                let a = v[3].clamp(0.0, 1.0);
                let al = (a * 255.0 + 0.5) as u8;
                let z = |c: f32| ((c.clamp(0.0, 1.0) * a * 255.0 + d) as u8).min(al);
                *q = PremultipliedColorU8::from_rgba(z(v[0]), z(v[1]), z(v[2]), al).unwrap();
            }
        });
        cv.draw_pixmap(0, 0, o.as_ref(), &PixmapPaint { opacity: 1.0, quality: if div == 1.0 { FilterQuality::Nearest } else { FilterQuality::Bilinear }, ..Default::default() }, cx.tf.pre_scale(w / pw as f32, h / ph as f32), None);
    };
    let mixc = |a: Rgba, b: Rgba, k: f32| -> Rgba { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k) };
    let flat = |cv: &mut Pixmap| rect(cv, 0.0, 0.0, w, h, 0.0, &solid(base, 1.0), cx.tf);
    let (sn, cs) = (k.angle as f32).to_radians().sin_cos();
    let used = k.colors.len().max(2);
    let c2 = &c[..used.min(c.len())];
    match k.pattern {
        K::Gradient => raster(cv, 4.0, &|x, y| { let (u, v) = (x / w - 0.5, y / h - 0.5); let f = u * cs + v * sn; let l = (cs.abs() + sn.abs()) / 2.0; mixc(base, ramp(c2, (f / l + 1.0) / 2.0 + 0.05 * (t * 0.4).sin()), am) }),
        K::Mesh => raster(cv, 6.0, &|x, y| {
            let (mut acc, mut sum) = ([0f32; 4], 0.0);
            for (i, q) in c2.iter().cycle().take(c2.len().max(5)).enumerate() {
                let f = i as f32;
                let (px, py) = (w * (0.5 + 0.48 * (f * 2.4 + t * 0.21 + f * t * 0.02).cos()), h * (0.5 + 0.48 * (f * 1.7 + t * 0.17).sin()));
                let d = ((x - px).powi(2) + (y - py).powi(2)) / (h * h * s * s);
                let g = 1.0 / (d * 6.0 + 0.12).powi(2);
                (0..4).for_each(|j| acc[j] += q[j] * g);
                sum += g;
            }
            mixc(base, acc.map(|v| v / sum), am)
        }),
        K::Noise => raster(cv, 4.0, &|x, y| { let q = 380.0 * s; let a = fbm(x / q + t * 0.05, y / q, sd); let v = fbm(x / q + a * 2.0, y / q + a * 2.0 - t * 0.04, sd + 9); mixc(base, ramp(c2, (v - 0.25) * 1.9), am) }),
        K::Aurora => raster(cv, 4.0, &|x, y| {
            let mut o = base;
            for (i, q) in c[1..].iter().take(3).enumerate() {
                let f = i as f32;
                let m = h * (0.32 + 0.14 * f) + (fbm(x / (520.0 * s) + t * 0.09 + f * 7.0, t * 0.05, sd) - 0.5) * h * 0.55;
                let r = 0.55 + 0.45 * n2(x / (34.0 * s) + t * 0.5, f, sd + 3);
                let d = (y - m) / h;
                let g = if d > 0.0 { (-d * 13.0).exp() } else { (d * 3.6).exp() } * r * am * 0.75;
                (0..3).for_each(|j| o[j] = 1.0 - (1.0 - o[j]) * (1.0 - q[j] * g));
            }
            o
        }),
        K::Paper => raster(cv, 1.0, &|x, y| { let f = (fbm(x / 3.0, y / 3.0, sd) - 0.5) * 0.09 + (fbm(x / 210.0, y / 210.0, sd + 4) - 0.5) * 0.09 + (n2(x / 1.4, y / 26.0, sd + 8) - 0.5) * 0.035; let k = f * am; [base[0] + k, base[1] + k, base[2] + k * 0.9, base[3]] }),
        K::Topo => raster(cv, 1.0, &|x, y| { let q = 330.0 * s; let v = fbm(x / q, y / q + t * 0.03, sd) * 15.0; let e = 0.008; let g = (fbm((x + e * q) / q, y / q + t * 0.03, sd) * 15.0 - v).hypot(fbm(x / q, (y + e * q) / q + t * 0.03, sd) * 15.0 - v) / (e * q); let d = (v - v.round()).abs() / g.max(1e-4); let major = (v.round() as i32) % 5 == 0; mixc(base, c[1], (1.0 - (d - if major { 1.4 } else { 0.5 })).clamp(0.0, 1.0) * am) }),
        K::Halftone => raster(cv, 1.0, &|x, y| { let q = 26.0 * s; let (u, v) = ((x * 0.92 + y * 0.39) / q, (y * 0.92 - x * 0.39) / q); let g = ((x / w * cs + y / h * sn) + 0.12 * (t * 0.8 + x / w * 4.0).sin()).clamp(0.0, 1.0); let d = (u.fract().abs() - 0.5).hypot(v.rem_euclid(1.0) - 0.5); mixc(base, c[1], ((g * 0.7 - d) * q).clamp(0.0, 1.0) * am) }),
        K::Checker => raster(cv, 1.0, &|x, y| { let q = 90.0 * s; if ((x / q + t * 0.3).floor() + (y / q + t * 0.3).floor()).rem_euclid(2.0) < 1.0 { base } else { mixc(base, c[1], am) } }),
        K::Plaid => raster(cv, 1.0, &|x, y| { let q = 200.0 * s; let b = |v: f32| { let f = (v / q).rem_euclid(1.0); if f < 0.4 { 0.5 } else if (0.55..0.6).contains(&f) || (0.72..0.75).contains(&f) { 0.9 } else { 0.0 } }; let z = mixc(base, c[1], b(x) * 0.5 * am); mixc(z, c[2], b(y) * 0.5 * am) }),
        K::Rays => raster(cv, 1.0, &|x, y| { let n = (12.0 / s).round().max(3.0); let a = (y - h * 0.5).atan2(x - w * 0.5) / std::f32::consts::TAU * n + t * 0.35; let r = (x - w * 0.5).hypot(y - h * 0.5).max(1.0); let e = (a.rem_euclid(1.0) - 0.5).abs(); mixc(base, c[1], ((0.25 - e) * r * std::f32::consts::TAU / n + 0.5).clamp(0.0, 1.0) * am) }),
        K::Stripes => raster(cv, 1.0, &|x, y| { let q = 60.0 * s; let f = ((x * cs + y * sn) / q + t * 0.4).rem_euclid(1.0); mixc(base, c[1], ((0.25 - (f - 0.5).abs()) * q + 0.5).clamp(0.0, 1.0) * am) }),
        K::Waves => {
            flat(cv);
            for i in 0..5 {
                let f = i as f32;
                let mut p: Vec<Pt> = (0..=80).map(|j| { let x = j as f32 / 80.0 * w; [x, h * (0.45 + f * 0.12) + (x / (240.0 * s) + t * (0.5 + f * 0.13) + f * 1.7).sin() * 34.0 * s + (x / (110.0 * s) - t * 0.6 + f).sin() * 11.0 * s] }).collect();
                p.extend([[w, h], [0.0, h]]);
                if let Some(q) = build(&[(p, true)]) {
                    fill(cv, &q, &solid(mixc(c[1], c[2], f / 4.0), am * 0.55), cx.tf);
                }
            }
        }
        K::Grid | K::Dots | K::Hex | K::Circuit => {
            flat(cv);
            let q = 80.0 * s;
            let mut ps: Vec<Poly> = vec![];
            let off = (t * 12.0).rem_euclid(q);
            let (nx, ny) = ((w / q) as i32 + 2, (h / q) as i32 + 2);
            match k.pattern {
                K::Grid => {
                    ps.extend((0..nx).map(|i| (vec![[i as f32 * q + off - q, 0.0], [i as f32 * q + off - q, h]], false)));
                    ps.extend((0..ny).map(|i| (vec![[0.0, i as f32 * q + off - q], [w, i as f32 * q + off - q]], false)));
                }
                K::Dots => {
                    for y in 0..ny {
                        for x in 0..nx {
                            let (px, py) = ((x as f32 - 0.5) * q, (y as f32 - 0.5) * q);
                            let g = 0.5 + 0.5 * (px / 300.0 + py / 240.0 - t * 1.4).sin();
                            circle(cv, px, py, q * (0.05 + 0.055 * g), &solid(c[1], am * (0.35 + 0.65 * g)), cx.tf);
                        }
                    }
                    return;
                }
                K::Hex => {
                    let r = q * 0.62;
                    for y in -1..(h / (r * 1.5)) as i32 + 2 {
                        for x in -1..(w / (r * 1.732)) as i32 + 2 {
                            let (px, py) = ((x as f32 + if y % 2 == 0 { 0.0 } else { 0.5 }) * r * 1.732, y as f32 * r * 1.5);
                            let hx: Vec<Pt> = (0..6).map(|i| { let (s, c) = (i as f32 * 60.0 + 30.0).to_radians().sin_cos(); [px + c * r, py + s * r] }).collect();
                            let g = n2(x as f32 * 0.9 + t * 0.4, y as f32 * 0.9, sd);
                            if g > 0.72 {
                                if let Some(p) = build(&[(hx.clone(), true)]) { fill(cv, &p, &solid(c[1], (g - 0.72) * 2.0 * am), cx.tf) }
                            }
                            ps.push((hx, true));
                        }
                    }
                }
                _ => {
                    let z = cx.c.seed;
                    for i in 0..((w * h / (q * q)) * 0.4) as u64 {
                        let g = |k: u64| rand01(z, i, k) as f32;
                        let mut p = [(g(0) * nx as f32).floor() * q * 0.5, (g(1) * 2.0 * ny as f32).floor() * q * 0.5];
                        let mut v = vec![p];
                        for j in 0..4 {
                            let l = (1.0 + (g(j + 2) * 4.0).floor()) * q * 0.5;
                            let d = [[l, 0.0], [l * 0.7, l * 0.7], [l, 0.0], [l * 0.7, -l * 0.7]][j as usize];
                            p = [p[0] + d[0], p[1] + d[1]];
                            v.push(p);
                        }
                        circle(cv, p[0], p[1], 6.0 * s, &solid(c[1], am), cx.tf);
                        let (a, _) = along(&v, (t * 0.3 + g(9)).fract());
                        circle(cv, a[0], a[1], 5.0 * s, &solid(c[2], 1.0), cx.tf);
                        ps.push((v, false));
                    }
                }
            }
            if let Some(p) = build(&ps) {
                let sk = tiny_skia::Stroke { width: 2.0 * s.min(2.0), ..Default::default() };
                cv.stroke_path(&p, &solid(c[1], am * 0.6), &sk, cx.tf, None);
            }
        }
    }
}

/// Position of every particle is a function of its age, so any frame can be drawn alone.
pub fn particles(cv: &mut Pixmap, k: &Particles, cx: &Cx) {
    let c = &cx.c;
    let (w, h) = (c.w as f32, c.h as f32);
    let sp = k.speed as f32;
    // rise, spread, default gravity, colours, prewarm
    let (def, pre): (&[&str], bool) = match k.preset {
        PK::Dust => (&["fg/50"], true),
        PK::Snow | PK::Stars => (&["#ffffff"], true),
        PK::Rain => (&["#bcd3ea/60"], true),
        PK::Confetti => (&["series1", "series2", "series3", "series4"], true),
        PK::Sparks => (&["#fff2b0", "#ffb03a"], false),
        PK::Embers => (&["#ff7a2a", "#ffc04d"], true),
        PK::Bubbles => (&["#ffffff/55"], true),
        PK::Smoke => (&["#9a9a9a/30"], true),
        PK::Petals => (&["#f5b8c8", "#f08fa9"], true),
        PK::Fireflies => (&["#e8ff8a"], true),
        PK::Burst => (&["accent", "accent2", "fg"], false),
    };
    let cols: Vec<Rgba> = if k.colors.is_empty() { def.iter().map(|s| cx.name(s)).collect() } else { k.colors.iter().map(|s| cx.name(s)).collect() };
    let burst = k.burst.or((k.preset == PK::Burst).then_some(0.0));
    let life = k.life.max(0.05);
    let rate = k.rate.clamp(0.1, 4000.0);
    let n = (rate * life).ceil().min(6000.0) as i64;
    let first = if burst.is_some() { 0 } else { ((c.t - life) * rate).ceil() as i64 };
    let wind = k.wind.get(c) as f32;
    let point = matches!(k.preset, PK::Sparks | PK::Burst | PK::Smoke) || burst.is_some();
    let (ew, eh) = (k.width.map(|v| v as f32).unwrap_or(if point { 0.0 } else { w * 1.1 }), k.height.map(|v| v as f32).unwrap_or(if point { 0.0 } else { h * 1.1 }));
    for i in first..first + n {
        if !pre && i < 0 {
            continue;
        }
        let r = |j: u64| rand01(c.seed ^ 0x51ED, i as u64, j) as f32;
        let age = (c.t - burst.unwrap_or(i as f64 / rate)) as f32;
        let u = age / (life as f32 * if burst.is_some() { 0.6 + 0.4 * r(20) } else { 1.0 });
        if !(0.0..1.0).contains(&u) {
            continue;
        }
        let col = cols[(r(7) * cols.len() as f32) as usize % cols.len()];
        let sz = k.size as f32 * (0.5 + r(3));
        let mut p = [w / 2.0 + (r(1) - 0.5) * ew, h / 2.0 + (r(2) - 0.5) * eh];
        let fade = (u * 6.0).min(1.0) * ((1.0 - u) * 4.0).min(1.0);
        let an = r(4) * std::f32::consts::TAU;
        let g = k.gravity.map(|g| g as f32);
        p[0] += wind * age;
        let dot = |cv: &mut Pixmap, p: Pt, r: f32, a: f32| circle(cv, p[0], p[1], r, &solid(col, a), cx.tf);
        let halo = |cv: &mut Pixmap, p: Pt, r: f32, a: f32| {
            let mk = |a: f32| color(col, a);
            if let Some(sh) = tiny_skia::RadialGradient::new(tiny_skia::Point::from_xy(p[0], p[1]), 0.0, tiny_skia::Point::from_xy(p[0], p[1]), r.max(0.1), vec![tiny_skia::GradientStop::new(0.0, mk(a)), tiny_skia::GradientStop::new(0.4, mk(a * 0.35)), tiny_skia::GradientStop::new(1.0, mk(0.0))], tiny_skia::SpreadMode::Pad, Transform::identity()) {
                circle(cv, p[0], p[1], r, &tiny_skia::Paint { shader: sh, anti_alias: true, ..Default::default() }, cx.tf);
            }
        };
        match k.preset {
            PK::Dust | PK::Fireflies => {
                let t = c.t as f32 * 0.35 * sp;
                p[0] += (t + an).sin() * 60.0 + age * 9.0 * sp;
                p[1] += (t * 1.3 + an * 2.0).cos() * 44.0 - age * 7.0 * sp;
                if k.preset == PK::Dust { dot(cv, p, sz * 0.35, fade * 0.8) } else { halo(cv, p, sz * 3.4, fade * (0.5 + 0.5 * (c.t as f32 * 2.0 + an).sin())); dot(cv, p, sz * 0.35, fade) }
            }
            PK::Snow | PK::Petals => {
                p[1] += (age - life as f32 / 2.0) * (90.0 + 80.0 * r(5)) * sp;
                p[0] += (age * 1.3 + an).sin() * 42.0;
                if k.preset == PK::Snow { dot(cv, p, sz * 0.5, fade * 0.95) } else {
                    let t = cx.tf.pre_translate(p[0], p[1]).pre_concat(Transform::from_rotate((age * 1.7 + an).to_degrees())).pre_scale(1.0, 0.45 + 0.4 * (age * 2.6 + an).sin());
                    if let Some(q) = build(&[(spline(&[[0.0, -sz * 1.7], [sz, 0.0], [0.0, sz * 1.4], [-sz, 0.0]], true), true)]) { fill(cv, &q, &solid(col, fade), t) }
                }
            }
            PK::Rain => {
                let v = (1500.0 + 500.0 * r(5)) * sp;
                let l = sz * 6.0;
                // Rain wraps over the emission height so density stays constant.
                p[1] = (r(2) * eh * 1.3 + age * v).rem_euclid(eh * 1.3) + (h - eh * 1.3) / 2.0;
                let d = wind / v;
                poly(cv, &[p, [p[0] - d * l, p[1] - l]], false, col, 0.8, (sz * 0.22).max(1.2), cx.tf);
            }
            PK::Confetti => {
                if burst.is_some() {
                    let v = 500.0 + 900.0 * r(5);
                    let a = -std::f32::consts::FRAC_PI_2 + (r(6) - 0.5) * 2.4;
                    let drag = (1.0 - (-1.7 * age).exp()) / 1.7;
                    p = [p[0] + a.cos() * v * sp * drag, p[1] + a.sin() * v * sp * drag + g.unwrap_or(260.0) * age * age / 2.0 * 1.2];
                } else {
                    p[1] += (age - life as f32 / 2.0) * (190.0 + 130.0 * r(5)) * sp;
                    p[0] += (age * 2.0 + an).sin() * 34.0;
                }
                let t = cx.tf.pre_translate(p[0], p[1]).pre_concat(Transform::from_rotate((age * (3.0 + 4.0 * r(8)) + an).to_degrees())).pre_scale(1.0, (age * (5.0 + 5.0 * r(9)) + an).cos());
                rect(cv, -sz, -sz * 0.6, sz * 2.0, sz * 1.2, 1.0, &solid(shade(col, 0.85 + 0.3 * r(11)), ((1.0 - u) * 4.0).min(1.0)), t);
            }
            PK::Sparks | PK::Burst => {
                let v = (300.0 + 700.0 * r(5)) * sp;
                let gr = g.unwrap_or(if k.preset == PK::Sparks { 900.0 } else { 0.0 });
                let at = |a: f32| { let d = (1.0 - (-2.2 * a).exp()) / 2.2; [p[0] + an.cos() * v * d, p[1] + an.sin() * v * d + gr * a * a / 2.0] };
                let q = at(age);
                poly(cv, &[at((age - 0.05).max(0.0)), q], false, col, 1.0 - u, sz * 0.5 * (1.0 - u * 0.6), cx.tf);
                if k.preset == PK::Burst { dot(cv, q, sz * 0.6 * (1.0 - u), 1.0 - u) }
            }
            PK::Embers => {
                p[1] -= (age - life as f32 / 2.0) * (90.0 + 100.0 * r(5)) * sp;
                p[0] += (age * 1.9 + an).sin() * 36.0;
                let f = fade * (0.6 + 0.4 * (c.t as f32 * 11.0 + an).sin());
                halo(cv, p, sz * 1.8, f * 0.6);
                dot(cv, p, sz * 0.32, f);
            }
            PK::Bubbles => {
                p[1] -= (age - life as f32 / 2.0) * (70.0 + 80.0 * r(5)) * sp;
                p[0] += (age * 2.2 + an).sin() * 20.0;
                if let Some(q) = tiny_skia::PathBuilder::from_circle(p[0], p[1], sz * 1.6) {
                    line(cv, &q, &solid(col, fade), 2.0, cx.tf);
                    fill(cv, &q, &solid(col, fade * 0.15), cx.tf);
                }
                dot(cv, [p[0] - sz * 0.55, p[1] - sz * 0.6], sz * 0.25, fade);
            }
            PK::Smoke => {
                p[1] -= age * (70.0 + 50.0 * r(5)) * sp;
                p[0] += (r(6) - 0.5) * age * 60.0 + (age + an).sin() * 14.0;
                halo(cv, p, sz * (2.0 + 9.0 * u), fade);
            }
            PK::Stars => {
                let f = 0.55 + 0.45 * (c.t as f32 * (1.0 + 2.0 * r(5)) * sp + an).sin();
                let p = [r(1) * w, r(2) * h];
                dot(cv, p, sz * 0.2, f * fade.max(0.2));
            }
        }
    }
}
