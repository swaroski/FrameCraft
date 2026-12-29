//! Transitions between two finished frames.
use crate::effects as fx;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use vf_core::{anim::ease, noise1, rand01, Direction, Project, Transition, TransitionKind as K};

/// Mixes per pixel with a weight 0 (a) to 1 (b).
fn mix(a: &Pixmap, b: &Pixmap, f: impl Fn(f32, f32) -> f32) -> Pixmap {
    let (w, h) = (a.width() as usize, a.height() as usize);
    let mut o = a.clone();
    for (i, (d, s)) in o.data_mut().chunks_exact_mut(4).zip(b.data().chunks_exact(4)).enumerate() {
        let k = (f((i % w) as f32 / w as f32, (i / w) as f32 / h as f32).clamp(0.0, 1.0) * 256.0) as u32;
        for j in 0..4 {
            d[j] = ((d[j] as u32 * (256 - k) + s[j] as u32 * k) >> 8) as u8;
        }
    }
    o
}
fn put(o: &mut Pixmap, p: &Pixmap, t: Transform, a: f32) {
    let q = if t.is_identity() { FilterQuality::Nearest } else { FilterQuality::Bilinear };
    o.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint { opacity: a.clamp(0.0, 1.0), quality: q, ..Default::default() }, t, None);
}

/// `p` runs 0..1 from the outgoing to the incoming scene.
pub fn apply(a: &Pixmap, b: &Pixmap, tr: &Transition, p: f64, project: &Project, seed: u64) -> Pixmap {
    let e = ease(tr.ease.as_deref().unwrap_or("inOutCubic"), p) as f32;
    let (w, h) = (a.width() as f32, a.height() as f32);
    let px = h / project.output.height as f32;
    let (dx, dy) = match tr.direction.unwrap_or_default() {
        Direction::Left => (-1.0, 0.0),
        Direction::Right => (1.0, 0.0),
        Direction::Up => (0.0, -1.0),
        Direction::Down => (0.0, 1.0),
    };
    // 0 where the movement starts, 1 where it ends.
    let along = move |u: f32, v: f32| match (dx as i32, dy as i32) {
        (-1, _) => 1.0 - u,
        (1, _) => u,
        (_, -1) => 1.0 - v,
        _ => v,
    };
    let col = project.color(tr.color.as_deref().unwrap_or("black")).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let blank = || {
        let mut o = fx::new(a.width(), a.height());
        o.fill(crate::draw::color(col, 1.0));
        o
    };
    let asp = w / h;
    let soft = |d: f32, s: f32| (d / s + 0.5).clamp(0.0, 1.0);
    let zoom = |s: f32| Transform::from_translate(w / 2.0, h / 2.0).pre_scale(s, s).pre_translate(-w / 2.0, -h / 2.0);
    match tr.r#type {
        K::Cut => if p < 0.5 { a.clone() } else { b.clone() },
        K::Crossfade => mix(a, b, |_, _| e),
        K::FadeColor => if p < 0.5 { mix(a, &blank(), |_, _| ease("inOutSine", p * 2.0) as f32) } else { mix(&blank(), b, |_, _| ease("inOutSine", p * 2.0 - 1.0) as f32) },
        K::Flash => {
            let mut o = if p < 0.35 { a.clone() } else { b.clone() };
            let k = (1.0 - ((p as f32 - 0.35).abs() / if p < 0.35 { 0.35 } else { 0.65 })).max(0.0).powi(2);
            let c = if tr.color.is_some() { col } else { [1.0; 4] };
            fx::map(&mut o, |_, _, v| std::array::from_fn(|i| v[i] + (c[i] - v[i]) * k));
            o
        }
        K::Push | K::Whip => {
            let mut o = blank();
            put(&mut o, a, Transform::from_translate((dx * w * e).round(), (dy * h * e).round()), 1.0);
            put(&mut o, b, Transform::from_translate((dx * w * (e - 1.0)).round(), (dy * h * (e - 1.0)).round()), 1.0);
            if tr.r#type == K::Whip {
                // Smear along the movement, strongest at mid-transition.
                let s = (p as f32 * std::f32::consts::PI).sin() * 0.16;
                let src = o.clone();
                for i in 1..12 {
                    let k = (i as f32 / 12.0 - 0.5) * s;
                    put(&mut o, &src, Transform::from_translate(dx * k * w, dy * k * h), 1.0 / (i + 1) as f32);
                }
            }
            o
        }
        K::Slide | K::Curtain => {
            let (under, over, off) = if tr.r#type == K::Slide { (a, b, e - 1.0) } else { (b, a, e) };
            let mut o = under.clone();
            let edge = 0.06;
            // The moving sheet casts a shadow on the one below.
            fx::map(&mut o, |x, y, c| {
                let q = along(x as f32 / w, y as f32 / h);
                let d = if off < 0.0 { q - (1.0 + off) } else { off - q };
                let k = if d > 0.0 { 1.0 - 0.45 * (1.0 - d / edge).max(0.0) } else { 1.0 };
                c.map(|v| v * k)
            });
            put(&mut o, over, Transform::from_translate((dx * w * off).round(), (dy * h * off).round()), 1.0);
            o
        }
        K::Wipe => mix(a, b, |u, v| soft(e * 1.04 - 0.02 - along(u, v), 0.02)),
        K::Iris => mix(a, b, |u, v| soft(e * 1.06 * (asp * asp + 1.0).sqrt() / 2.0 - ((u - 0.5) * asp).hypot(v - 0.5), 0.012)),
        K::Clock => mix(a, b, |u, v| { let g = ((u - 0.5) * asp).atan2(0.5 - v) / std::f32::consts::TAU; soft(e * 1.02 - g.rem_euclid(1.0), 0.006) }),
        K::Blinds => mix(a, b, |u, v| { let q = along(u, v) * 9.0; soft(e * 1.5 - q.fract() - q.floor() / 18.0, 0.04) }),
        K::Zoom => {
            let mut o = a.clone();
            put(&mut o, a, zoom(1.0 + e * e * 1.6), 1.0);
            put(&mut o, b, zoom(0.7 + 0.3 * e), ((e - 0.35) / 0.4).clamp(0.0, 1.0));
            fx::blur(&mut o, (p as f32 * std::f32::consts::PI).sin() * 6.0 * px);
            o
        }
        K::Glitch => {
            let f = (p * 14.0) as u64;
            let mut o = if rand01(seed, f, 3) < p { b.clone() } else { a.clone() };
            fx::glitch(&mut o, (p as f32 * std::f32::consts::PI).sin() * 2.4, f as u32 * 2, px);
            o
        }
        K::Pixelate => {
            let mut o = mix(a, b, |_, _| soft(p as f32 - 0.5, 0.25));
            fx::pixelate(&mut o, (p as f32 * std::f32::consts::PI).sin().powi(2) * 70.0 * px);
            o
        }
        K::Dissolve | K::Ink => {
            let ink = tr.r#type == K::Ink;
            let (gw, gh) = (160usize, 90usize);
            let n: Vec<f32> = (0..gw * gh).map(|i| { let (x, y) = ((i % gw) as f64, (i / gw) as f64); let mut s = 0.0; let (mut f, mut am) = (if ink { 0.05 } else { 0.35 }, 0.5); for k in 0..4 { let r = (y * f).floor(); let t = y * f - r; let t = t * t * (3.0 - 2.0 * t); s += am * (noise1(seed + k * 97 + r as u64 * 13, x * f) * (1.0 - t) + noise1(seed + k * 97 + (r as u64 + 1) * 13, x * f) * t); f *= 2.1; am *= 0.5 } (s * 0.9 + 0.5) as f32 }).collect();
            mix(a, b, |u, v| {
                let (x, y) = (u * (gw - 1) as f32, v * (gh - 1) as f32);
                let (i, j) = (x as usize, y as usize);
                let g = |i: usize, j: usize| n[j.min(gh - 1) * gw + i.min(gw - 1)];
                let (fx, fy) = (x.fract(), y.fract());
                let q = (g(i, j) * (1.0 - fx) + g(i + 1, j) * fx) * (1.0 - fy) + (g(i, j + 1) * (1.0 - fx) + g(i + 1, j + 1) * fx) * fy;
                let q = if ink { q * 0.45 + ((u - 0.5) * asp).hypot(v - 0.5) * 0.75 } else { q };
                soft(e * 1.25 - 0.1 - q, if ink { 0.03 } else { 0.1 })
            })
        }
        K::Ripple => {
            let mut o = mix(a, b, |_, _| e);
            let (am, t) = ((p as f32 * std::f32::consts::PI).sin() * 26.0 * px, p as f32 * 18.0);
            fx::displace(&mut o, |x, y, _| { let (u, v) = (x - w / 2.0, y - h / 2.0); let r = u.hypot(v).max(1.0); let k = (r / h * 34.0 - t).sin() * am / r; (x + u * k, y + v * k) });
            o
        }
        K::Morph => {
            let mut o = a.clone();
            put(&mut o, a, zoom(1.0 + 0.12 * e), 1.0);
            put(&mut o, b, zoom(1.12 - 0.12 * e), e);
            o
        }
        K::Cube => {
            let mut o = blank();
            let s = (1.0 - e).max(0.001);
            // Horizontal foreshortening of two faces of a turning cube.
            let (ax, bx) = if dx > 0.0 { (w * e, 0.0) } else { (0.0, w * s) };
            put(&mut o, a, Transform::from_row(s, 0.0, 0.0, 1.0, ax, 0.0), 1.0);
            put(&mut o, b, Transform::from_row(e.max(0.001), 0.0, 0.0, 1.0, bx, 0.0), 1.0);
            let cut = if dx > 0.0 { e } else { s };
            fx::map(&mut o, |x, _, c| { let left = (x as f32 / w) < cut; let is_a = left != (dx > 0.0); let k = if is_a { 1.0 - 0.55 * e } else { 0.45 + 0.55 * e }; c.map(|v| v * k) });
            o
        }
    }
}
