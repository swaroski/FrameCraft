//! Fixed-step simulations, computed once per layer and replayed by time.
use crate::{draw::*, geom::*, text, Cx};
use rapier2d::prelude::*;
use std::sync::Arc;
use tiny_skia::Pixmap;
use vf_core::{noise1, Body, BodyShape, Cloth, ClothPattern, Ctx, Layer, Physics, Pin};

const FPS: f64 = 60.0;

/// Values per frame at 60 Hz.
pub struct Baked(Vec<Vec<[f32; 3]>>);
impl Baked {
    fn at(&self, t: f64) -> Vec<[f32; 3]> {
        let f = (t.max(0.0) * FPS).min(self.0.len().saturating_sub(1) as f64);
        let (i, k) = (f as usize, f.fract() as f32);
        let (a, b) = (&self.0[i], &self.0[(i + 1).min(self.0.len() - 1)]);
        a.iter().zip(b).map(|(a, b)| std::array::from_fn(|j| a[j] + (b[j] - a[j]) * k)).collect()
    }
}
fn cached(cx: &Cx, l: &Layer, f: impl FnOnce(usize) -> Baked) -> Arc<Baked> {
    let mut m = cx.r.sims.lock().unwrap();
    m.entry(l as *const Layer as usize).or_insert_with(|| Arc::new(f(((cx.c.dur.min(600.0) + 0.5) * FPS) as usize))).clone()
}
fn copies(k: &Physics) -> Vec<(&Body, u32)> {
    k.bodies.iter().flat_map(|b| (0..b.count.clamp(1, 400)).map(move |i| (b, i))).collect()
}
fn extent(cx: &Cx, b: &Body) -> (f32, f32) {
    if b.shape == BodyShape::Text {
        let l = text::layout(&key(cx, b));
        let s = b.height as f32 / text::EM;
        return (l.width * s, b.height as f32 * 0.74);
    }
    (b.width as f32, b.height as f32)
}
fn key(cx: &Cx, b: &Body) -> text::Key {
    text::Key { text: b.text.clone(), font: cx.r.project.font("display").into(), weight: 700, italic: false, wrap: None, line: 1000, align: 0, tabular: false, raw: true }
}

/// Pixels per metre, so masses and speeds stay in the solver's comfortable range.
const M: f32 = 100.0;

fn simulate(k: &Physics, cx: &Cx, frames: usize) -> Baked {
    let mut world = PhysicsWorld::new();
    world.gravity = Vector::new(0.0, k.gravity as f32 / M);
    const SUB: usize = 4;
    world.integration_parameters.dt = 1.0 / (FPS as f32 * SUB as f32);
    let (w, h) = (cx.c.w as f32 / M, cx.c.h as f32 / M);
    let mat = |c: ColliderBuilder| c.restitution(k.bounce as f32).friction(k.friction as f32);
    for s in &k.walls {
        let (x, y, a, b) = match s.as_str() { "floor" => (w / 2.0, h + 1.0, w * 4.0, 1.0), "ceiling" => (w / 2.0, -1.0, w * 4.0, 1.0), "left" => (-1.0, h / 2.0, 1.0, h * 6.0), _ => (w + 1.0, h / 2.0, 1.0, h * 6.0) };
        world.insert(RigidBodyBuilder::fixed().translation(Vector::new(x, y)), mat(ColliderBuilder::cuboid(a, b)));
    }
    let all = copies(k);
    let mut handles: Vec<Option<RigidBodyHandle>> = vec![None; all.len()];
    let place = |b: &Body, i: u32| { let e = extent(cx, b); [b.x as f32 + (vf_core::rand01(cx.c.seed, i as u64, 3) as f32 - 0.5) * if i > 0 { e.0 * 0.5 } else { 0.0 }, b.y as f32 - i as f32 * (e.1 + 6.0)] };
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let t = f as f64 / FPS;
        for (i, (b, n)) in all.iter().enumerate() {
            if handles[i].is_none() && t >= b.start {
                let p = place(b, *n);
                let e = extent(cx, b);
                let rb = if b.fixed { RigidBodyBuilder::fixed() } else { RigidBodyBuilder::dynamic() };
                let rb = rb.translation(Vector::new(p[0] / M, p[1] / M)).rotation((b.rotation as f32).to_radians()).linvel(Vector::new(b.vx as f32 / M, b.vy as f32 / M)).angvel((b.spin as f32).to_radians());
                let c = if b.shape == BodyShape::Ball { ColliderBuilder::ball(e.0 / 2.0 / M) } else { ColliderBuilder::cuboid(e.0 / 2.0 / M, e.1 / 2.0 / M) };
                handles[i] = Some(world.insert(rb, mat(c).density(b.density.max(0.01) as f32)).0);
            }
        }
        out.push(all.iter().zip(&handles).map(|((b, n), h)| match h.and_then(|h| world.bodies.get(h)) {
            Some(r) => { let (t, a) = (r.translation(), r.rotation().angle()); [t.x * M, t.y * M, a] }
            None => { let p = place(b, *n); [p[0], p[1], 0.0] }
        }).collect::<Vec<_>>());
        (0..SUB).for_each(|_| world.step());
    }
    // Unwrap angles so interpolation never spins the long way round.
    for f in 1..out.len() {
        for i in 0..all.len() {
            let p = out[f - 1][i][2];
            let d = (out[f][i][2] - p + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            out[f][i][2] = p + d;
        }
    }
    Baked(out)
}

pub fn physics(cv: &mut Pixmap, l: &Layer, k: &Physics, cx: &Cx) {
    let b = cached(cx, l, |n| simulate(k, cx, n));
    for ((b, _), p) in copies(k).iter().zip(b.at(cx.c.t)) {
        if cx.c.t < b.start {
            continue;
        }
        let tf = cx.tf.pre_translate(p[0], p[1]).pre_concat(tiny_skia::Transform::from_rotate(p[2].to_degrees()));
        let pt = solid(cx.col(&b.color), 1.0);
        let (w, h) = extent(cx, b);
        match b.shape {
            BodyShape::Ball => { circle(cv, 0.0, 0.0, w / 2.0, &pt, tf); circle(cv, -w * 0.15, -w * 0.17, w * 0.09, &solid([1.0; 4], 0.45), tf) }
            BodyShape::Box => rect(cv, -w / 2.0, -h / 2.0, w, h, 6.0, &pt, tf),
            BodyShape::Text => {
                let lay = text::layout(&key(cx, b));
                let s = b.height as f32 / text::EM;
                let t = tf.pre_scale(s, s).pre_translate(-lay.width / 2.0, -lay.height / 2.0);
                for g in &lay.glyphs {
                    if let Some(o) = text::outline(g.font, g.id) {
                        fill(cv, &o, &pt, t.pre_translate(g.x, g.y));
                    }
                }
            }
        }
        if b.shape != BodyShape::Text && !b.text.is_empty() {
            label(cv, cx, &Label { text: &b.text, font: "display", weight: 700, size: h * 0.5, align: 0.0, color: cx.name("bg"), alpha: 1.0 }, 0.0, 0.0, tf);
        }
    }
}

const NX: usize = 29;
const NY: usize = 18;
fn drape(k: &Cloth, c: &Ctx, frames: usize) -> Baked {
    let (dx, dy) = (k.width as f32 / (NX - 1) as f32, k.height as f32 / (NY - 1) as f32);
    let mut p: Vec<[f32; 3]> = (0..NX * NY).map(|i| [(i % NX) as f32 * dx, (i / NX) as f32 * dy, 0.0]).collect();
    let mut q = p.clone();
    let rest = p.clone();
    let pin = |i: usize| match k.pin { Pin::Left => i.is_multiple_of(NX), Pin::Top => i < NX, Pin::Corners => i == 0 || i == NX - 1 };
    const SUB: usize = 4;
    let dt = 1.0 / (FPS as f32 * SUB as f32);
    let mut out = vec![];
    let warm = FPS as usize * 2;
    for f in 0..frames + warm {
        for s in 0..SUB {
            let t = (f * SUB + s) as f64 * dt as f64;
            let g = (0.75 + 0.5 * noise1(c.seed, t * 0.8)) * k.wind;
            for i in 0..p.len() {
                if pin(i) {
                    continue;
                }
                let (x, y) = ((i % NX) as f64, (i / NX) as f64);
                let fz = noise1(c.seed ^ 5, x * 0.17 - t * 2.6 + y * 0.05) * 2600.0 * g;
                let fx = if k.pin == Pin::Left { 2300.0 * g } else { noise1(c.seed ^ 9, t * 0.9 + y * 0.03) * 500.0 * g };
                let a = [fx as f32, 520.0, fz as f32];
                let o = p[i];
                for j in 0..3 {
                    p[i][j] += (p[i][j] - q[i][j]) * 0.992 + a[j] * dt * dt;
                }
                q[i] = o;
            }
            for _ in 0..7 {
                let mut fix = |a: usize, b: usize, l: f32| {
                    let d: [f32; 3] = std::array::from_fn(|j| p[b][j] - p[a][j]);
                    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-5);
                    let (wa, wb) = match (pin(a), pin(b)) { (true, true) => return, (true, _) => (0.0, 1.0), (_, true) => (1.0, 0.0), _ => (0.5, 0.5) };
                    let e = (n - l) / n;
                    for j in 0..3 {
                        p[a][j] += d[j] * e * wa;
                        p[b][j] -= d[j] * e * wb;
                    }
                };
                for y in 0..NY {
                    for x in 0..NX {
                        let i = y * NX + x;
                        if x + 1 < NX { fix(i, i + 1, dx) }
                        if y + 1 < NY { fix(i, i + NX, dy) }
                        if x + 1 < NX && y + 1 < NY { fix(i, i + NX + 1, dx.hypot(dy)) }
                    }
                }
            }
            for i in (0..p.len()).filter(|i| pin(*i)) {
                p[i] = rest[i];
            }
        }
        // Skip the settling period so the cloth is already moving at the first frame.
        if f >= warm {
            out.push(p.clone());
        }
    }
    Baked(out)
}

pub fn cloth(cv: &mut Pixmap, l: &Layer, k: &Cloth, cx: &Cx) {
    let b = cached(cx, l, |n| drape(k, &cx.c, n));
    let p = b.at(cx.c.t);
    let cols: Vec<_> = k.colors.iter().map(|c| cx.name(c)).collect();
    if cols.is_empty() {
        return;
    }
    // Slight perspective from depth.
    let pr = |q: [f32; 3]| -> Pt { let s = 1.0 / (1.0 - q[2] / 2400.0); [k.width as f32 / 2.0 + (q[0] - k.width as f32 / 2.0) * s, k.height as f32 / 2.0 + (q[1] - k.height as f32 / 2.0) * s] };
    let raw: Vec<f32> = (0..NX * NY).map(|i| { let x = i % NX; let (a, b) = (p[i - x.min(1)], p[i + (NX - 1 - x).min(1)]); (b[2] - a[2]) / (b[0] - a[0]).abs().max(8.0) }).collect();
    let slope: Vec<f32> = (0..NX * NY).map(|i| { let (x, y) = ((i % NX) as i32, (i / NX) as i32); (0..9).map(|k| raw[((y + k / 3 - 1).clamp(0, NY as i32 - 1) * NX as i32 + (x + k % 3 - 1).clamp(0, NX as i32 - 1)) as usize]).sum::<f32>() / 9.0 }).collect();
    // Draw the furthest parts first so folds overlap correctly.
    let mut ord: Vec<usize> = (0..NX * NY).filter(|i| i % NX < NX - 1 && i / NX < NY - 1).collect();
    ord.sort_by(|a, b| p[*a][2].total_cmp(&p[*b][2]));
    {
        for i in ord {
            let (x, y) = (i % NX, i / NX);
            let c = [p[i], p[i + 1], p[i + NX + 1], p[i + NX]];
            let idx = match k.pattern { ClothPattern::Solid => 0, ClothPattern::Stripes => y * cols.len() / (NY - 1), ClothPattern::Checker => (x / 4 + y / 4) % cols.len() };
            // Shade from smoothed vertex slopes over a finer mesh, so folds look continuous.
            const E: f32 = 0.03; // overlap that hides seams
            const D: usize = 3;
            let lerp = |u: f32, v: f32, f: &dyn Fn(usize) -> f32| (f(0) * (1.0 - u) + f(1) * u) * (1.0 - v) + (f(3) * (1.0 - u) + f(2) * u) * v;
            let sl = [slope[i], slope[i + 1], slope[i + NX + 1], slope[i + NX]];
            for a in 0..D * D {
                let (u0, v0) = ((a % D) as f32 / D as f32, (a / D) as f32 / D as f32);
                let s = 1.0 / D as f32;
                let at = |u: f32, v: f32| pr(std::array::from_fn(|j| lerp(u, v, &|q| c[q][j])));
                let k = lerp(u0 + s / 2.0, v0 + s / 2.0, &|q| sl[q]);
                let col = shade(cols[idx.min(cols.len() - 1)], (0.95 - k * 0.4).clamp(0.45, 1.3));
                if let Some(path) = build(&[(vec![at(u0 - E, v0 - E), at(u0 + s + E, v0 - E), at(u0 + s + E, v0 + s + E), at(u0 - E, v0 + s + E)], true)]) {
                    let pt = solid(col, 1.0);
                    line(cv, &path, &pt, 1.6, cx.tf);
                    fill(cv, &path, &pt, cx.tf);
                }
            }
        }
    }
    if !k.text.is_empty() {
        let lay = text::layout(&text::Key { text: k.text.clone(), font: cx.r.project.font("display").into(), weight: 700, italic: false, wrap: None, line: 1000, align: 0, tabular: false, raw: true });
        let s = (k.width as f32 * 0.7 / lay.width).min(k.height as f32 * 0.5 / text::EM);
        // Letters follow the cloth surface.
        let on = |x: f32, y: f32| -> Pt {
            let (u, v) = ((x / k.width as f32).clamp(0.0, 0.9999) * (NX - 1) as f32, (y / k.height as f32).clamp(0.0, 0.9999) * (NY - 1) as f32);
            let i = v as usize * NX + u as usize;
            let (a, b) = (u.fract(), v.fract());
            pr(std::array::from_fn(|j| (p[i][j] * (1.0 - a) + p[i + 1][j] * a) * (1.0 - b) + (p[i + NX][j] * (1.0 - a) + p[i + NX + 1][j] * a) * b))
        };
        for g in &lay.glyphs {
            if let Some(o) = text::outline(g.font, g.id) {
                let q: Vec<Poly> = flatten(&o).into_iter().map(|(v, c)| (v.into_iter().map(|q| on(k.width as f32 / 2.0 + (q[0] + g.x - lay.width / 2.0) * s, k.height as f32 / 2.0 + (q[1] + g.y - lay.height / 2.0) * s)).collect(), c)).collect();
                if let Some(path) = build(&q) {
                    fill(cv, &path, &solid(cx.name("bg"), 1.0), cx.tf);
                }
            }
        }
    }
}
