//! 2D character rig: skeleton poses, blended acts, faces, lip-sync, and flat, line and paper looks.
use crate::{draw::*, effects, geom::*, Bx, Cx};
use anyhow::{Context, Result};
use tiny_skia::{Pixmap, PixmapPaint, Transform};
use vf_core::{anim::{ease, Rgba}, noise1, *};

/// Joint angles in degrees. 0 hangs straight down, positive swings towards the facing side.
#[derive(Clone, Copy, Default)]
struct Pose([f64; 15]);
const DX: usize = 0; // body offset in heights
const DY: usize = 1;
const LEAN: usize = 2;
const HEAD: usize = 3;
const SN: usize = 4; // near shoulder, elbow
const EN: usize = 5;
const SF: usize = 6;
const EF: usize = 7;
const HN: usize = 8; // near hip, knee (knee bends backwards)
const KN: usize = 9;
const HF: usize = 10;
const KF: usize = 11;
const SQ: usize = 12; // squash
const ROT: usize = 13; // whole body turn
const TURN: usize = 14; // head turn

fn act(a: ActKind, t: f64, c: &Ctx, talk: f64) -> Pose {
    let mut p = [0.0; 15];
    let br = (t * 1.9).sin();
    p[DY] = br * 0.002;
    p[LEAN] = br * 0.6;
    p[SN] = 7.0 + br * 1.5;
    p[EN] = 14.0;
    p[SF] = -7.0 - br * 1.5;
    p[EF] = 12.0;
    p[HN] = 4.0;
    p[HF] = -4.0;
    p[HEAD] = noise1(c.seed ^ 3, t * 0.5) * 3.0;
    // Gestures while speaking follow the voice.
    let mut talking = |k: f64| {
        let n = |s: u64| noise1(c.seed ^ s, t * 1.15);
        p[SN] += k * (16.0 + 20.0 * n(21));
        p[EN] += k * (62.0 + 34.0 * n(22) + talk * 14.0);
        p[SF] += k * (14.0 + 12.0 * n(23));
        p[EF] += k * (42.0 + 36.0 * n(24));
        p[HEAD] += k * (n(25) * 6.0 - talk * 3.0);
        p[LEAN] += k * n(26) * 2.5;
    };
    let s = |f: f64| (t * f).sin();
    match a {
        ActKind::Idle => {}
        ActKind::Talk => talking(1.0),
        ActKind::Walk | ActKind::Run => {
            let run = a == ActKind::Run;
            let ph = t * if run { 9.6 } else { 6.2 };
            let (st, kn, ar) = if run { (46.0, 78.0, 48.0) } else { (27.0, 44.0, 25.0) };
            let leg = |ph: f64| { let sw = ph.sin(); (sw * st + if run { 8.0 } else { 2.0 }, (ph.cos().max(0.0).powf(1.3)) * kn + 5.0) };
            (p[HN], p[KN]) = leg(ph);
            (p[HF], p[KF]) = leg(ph + std::f64::consts::PI);
            p[SN] = -ph.sin() * ar;
            p[SF] = ph.sin() * ar;
            p[EN] = if run { 88.0 } else { 20.0 - ph.sin() * 12.0 };
            p[EF] = if run { 88.0 } else { 20.0 + ph.sin() * 12.0 };
            p[LEAN] = if run { 12.0 } else { 3.5 };
            p[DY] = if run { -(ph.cos().abs()) * 0.035 + 0.012 } else { 0.0 };
            p[HEAD] = -p[LEAN] * 0.6 + (2.0 * ph).sin() * 1.5;
        }
        ActKind::Wave => { p[SN] = 152.0; p[EN] = 24.0 + s(9.0) * 26.0; p[LEAN] = -2.0; p[HEAD] = -4.0 }
        ActKind::Point => { p[SN] = 86.0 + s(3.0) * 2.0; p[EN] = 4.0; p[LEAN] = 4.0 }
        ActKind::Reach => { p[SN] = 76.0; p[EN] = 14.0; p[SF] = 62.0; p[EF] = 20.0; p[LEAN] = 11.0; p[HEAD] = -4.0 }
        ActKind::Jump => {
            // Crouch, launch, tuck and land, on a 1.2 s loop.
            let u = (t / 1.2).rem_euclid(1.0);
            let air = ((u - 0.25) / 0.5).clamp(0.0, 1.0);
            let hop = 4.0 * air * (1.0 - air);
            let crouch = if u < 0.25 { (u / 0.25 * std::f64::consts::PI).sin() } else if u > 0.75 { ((u - 0.75) / 0.25 * std::f64::consts::PI).sin() * 0.8 } else { 0.0 };
            p[DY] = -hop * 0.3 ;
            p[HN] = 6.0 + crouch * 38.0 + hop * 26.0;
            p[KN] = crouch * 74.0 + hop * 52.0;
            p[HF] = -2.0 + crouch * 38.0 + hop * 10.0;
            p[KF] = crouch * 74.0 + hop * 44.0;
            p[SN] = 10.0 - crouch * 46.0 + hop * 145.0;
            p[SF] = -10.0 - crouch * 30.0 - hop * 145.0;
            p[LEAN] += crouch * 14.0;
            p[SQ] = hop * 0.05 - crouch * 0.05;
        }
        ActKind::Sit => { p[HN] = 88.0; p[KN] = 88.0; p[HF] = 80.0; p[KF] = 82.0; p[SN] = 32.0; p[EN] = 46.0; p[SF] = 24.0; p[EF] = 50.0 }
        ActKind::Nod => p[HEAD] = 7.0 + s(8.0) * 9.0,
        ActKind::Shake => p[TURN] = s(9.0),
        ActKind::Think => { p[SN] = 34.0; p[EN] = 128.0; p[SF] = 24.0; p[EF] = 82.0; p[HEAD] = -9.0 + s(0.9) * 3.0 }
        ActKind::Cheer => { let j = s(7.0).abs(); p[SN] = 158.0 + s(14.0) * 9.0; p[SF] = -158.0 + s(14.0) * 9.0; p[EN] = 12.0; p[EF] = -12.0; p[DY] = -j * 0.05; p[KN] = (1.0 - j) * 16.0; p[KF] = p[KN]; p[HN] += (1.0 - j) * 8.0; p[HF] += (1.0 - j) * 8.0; p[HEAD] = -8.0 }
        ActKind::Sad => { p[LEAN] = 11.0; p[HEAD] = 20.0 + s(0.8) * 2.0; p[SN] = 14.0; p[EN] = 6.0; p[SF] = 8.0; p[EF] = 6.0 }
        ActKind::Shrug => { let k = ease("outBack", (t / 0.4).clamp(0.0, 1.0)); p[SN] = 26.0 * k; p[EN] = 84.0 * k; p[SF] = -26.0 * k; p[EF] = -84.0 * k; p[HEAD] = 9.0 * k }
        ActKind::Dance => { let b = t * 7.2; p[DX] = (b / 2.0).sin() * 0.035; p[DY] = -b.sin().abs() * 0.02; p[LEAN] = (b / 2.0).sin() * 9.0; p[SN] = 95.0 + b.sin() * 48.0; p[EN] = 60.0; p[SF] = -95.0 + b.sin() * 48.0; p[EF] = -60.0; p[HN] = 11.0 + b.sin() * 9.0; p[KN] = 16.0 + b.sin() * 13.0; p[HF] = -11.0 + b.sin() * 9.0; p[KF] = 16.0 - b.sin() * 13.0; p[HEAD] = -(b / 2.0).sin() * 9.0 }
        ActKind::Clap => { let k = s(15.0) * 12.0; p[SN] = 48.0 + k; p[EN] = 66.0; p[SF] = 48.0 - k; p[EF] = 66.0 }
        ActKind::Fall => { let k = ease("inQuad", (t / 0.6).clamp(0.0, 1.0)); p[ROT] = 86.0 * k; p[SN] = 95.0 * k; p[SF] = -60.0 * k; p[HN] = 18.0 * k; p[KN] = 30.0 * k }
        ActKind::Lookup => { p[HEAD] = -24.0 + s(0.7) * 2.0; p[LEAN] = -4.0 }
    }
    Pose(p)
}

struct Look<'a> {
    ch: &'a vf_core::Character,
    line: bool,
    paper: bool,
    skin: Rgba,
    hair: Rgba,
    top: Rgba,
    bottom: Rgba,
    shoes: Rgba,
    ink: Rgba,
}

struct Pen<'a, 'b> {
    cv: &'a mut Pixmap,
    cx: &'a Cx<'b>,
    tf: Transform,
    /// Hand-drawn wobble and its redraw index.
    wob: Option<(f32, u64)>,
    n: u64,
}
impl Pen<'_, '_> {
    fn shape(&mut self, p: Vec<Pt>, c: Rgba) {
        let q = self.r(vec![(p, true)]);
        if let Some(p) = build(&q) {
            fill(self.cv, &p, &solid(c, 1.0), self.tf);
        }
    }
    fn r(&mut self, p: Vec<Poly>) -> Vec<Poly> {
        self.n += 1;
        match self.wob { Some((a, f)) => rough(&p, a, 0.17, self.cx.c.seed ^ (self.n * 131), f), None => p }
    }
    fn stroke(&mut self, p: Vec<Pt>, closed: bool, c: Rgba, w: f32) {
        let q = self.r(vec![(p, closed)]);
        if let Some(p) = build(&q) {
            line(self.cv, &p, &solid(c, 1.0), w, self.tf);
        }
    }
    /// Tapered limb through points.
    fn limb(&mut self, p: &[Pt], a: f32, b: f32, c: Rgba) {
        let q = spline(p, false);
        let n = q.len() - 1;
        let (mut l, mut r) = (vec![], vec![]);
        for i in 0..=n {
            let (u, v) = (q[i.saturating_sub(1)], q[(i + 1).min(n)]);
            let d = [v[0] - u[0], v[1] - u[1]];
            let m = d[0].hypot(d[1]).max(1e-4);
            let w = (a + (b - a) * i as f32 / n as f32) / 2.0;
            l.push([q[i][0] - d[1] / m * w, q[i][1] + d[0] / m * w]);
            r.push([q[i][0] + d[1] / m * w, q[i][1] - d[0] / m * w]);
        }
        r.reverse();
        l.extend(r);
        self.shape(l, c);
        self.dot(q[0], a / 2.0, c);
        self.dot(q[n], b / 2.0, c);
    }
    fn dot(&mut self, p: Pt, r: f32, c: Rgba) {
        circle(self.cv, p[0], p[1], r, &solid(c, 1.0), self.tf);
    }
    fn oval(&mut self, p: Pt, a: f32, b: f32, rot: f32, c: Rgba) {
        self.shape(oval(p, a, b, rot), c);
    }
}
fn oval(p: Pt, a: f32, b: f32, rot: f32) -> Vec<Pt> {
    let (s, c) = rot.sin_cos();
    (0..40).map(|i| { let (y, x) = (i as f32 / 40.0 * std::f32::consts::TAU).sin_cos(); let (x, y) = (x * a, y * b); [p[0] + x * c - y * s, p[1] + x * s + y * c] }).collect()
}
/// End point of a bone hanging from `p`.
fn bone(p: Pt, deg: f64, l: f32) -> Pt {
    let a = deg.to_radians() as f32;
    [p[0] + a.sin() * l, p[1] + a.cos() * l]
}

struct FaceV { brow: f32, tilt: f32, eye: f32, mouth: f32, open: f32, blush: f32 }
fn face(k: FaceKind) -> FaceV {
    // brow height, brow tilt (positive is angry), eye opening, mouth curve, mouth opening
    let v = match k {
        FaceKind::Neutral => (0.0, 0.0, 1.0, 0.12, 0.0, 0.0),
        FaceKind::Happy => (0.25, -0.1, 0.92, 0.9, 0.12, 0.6),
        FaceKind::Sad => (0.2, -0.75, 0.72, -0.75, 0.0, 0.0),
        FaceKind::Angry => (-0.45, 0.95, 0.72, -0.55, 0.05, 0.0),
        FaceKind::Surprised => (0.95, -0.1, 1.35, 0.0, 0.75, 0.0),
        FaceKind::Worried => (0.45, -0.6, 1.08, -0.35, 0.06, 0.0),
        FaceKind::Laugh => (0.45, -0.15, 0.12, 1.0, 0.75, 0.7),
        FaceKind::Wink => (0.2, 0.0, 1.0, 0.75, 0.0, 0.4),
        FaceKind::Sleepy => (0.1, -0.2, 0.3, 0.0, 0.04, 0.0),
        FaceKind::Smirk => (0.2, 0.25, 0.85, 0.45, 0.0, 0.0),
    };
    FaceV { brow: v.0, tilt: v.1, eye: v.2, mouth: v.3, open: v.4, blush: v.5 }
}
/// Blends between the latest two entries of a schedule.
fn sched<T: Copy>(v: &[(f64, T)], t: f64, d: T, len: f64) -> (T, f64, T, f64, f64) {
    let i = v.iter().rposition(|x| x.0 <= t);
    let cur = i.map(|i| v[i]).unwrap_or((0.0, d));
    let prev = i.and_then(|i| i.checked_sub(1)).map(|i| v[i]).unwrap_or((0.0, d));
    let u = if i.is_some() && cur.0 > 0.0 { ease("inOutSine", ((t - cur.0) / len).clamp(0.0, 1.0)) } else { 1.0 };
    (prev.1, prev.0, cur.1, cur.0, u)
}

pub fn draw(cv: &mut Pixmap, l: &Layer, k: &CharacterLayer, cx: &Cx) -> Result<Bx> {
    let ch = cx.r.project.characters.get(&k.character).with_context(|| format!("unknown character '{}'", k.character))?;
    let c = &cx.c;
    let t = c.t;
    let seed = c.seed ^ u64::from_str_radix(&hash(&[k.character.as_bytes()])[..12], 16).unwrap_or(0);
    let c1 = Ctx { seed, ..*c };
    let h = k.height.rel(c, c.h) as f32;
    let an = l.common.anchor;
    let b = Bx { tf: cx.tf.pre_translate(-(an[0] as f32) * h * 0.46, -(an[1] as f32) * h), w: h * 0.46, h };
    let lv = |t: f64| cx.r.env.audio(&k.character, "level", t);
    let talk = lv(c.gt).max(0.7 * lv(c.gt - 0.04));
    let acts: Vec<(f64, ActKind)> = k.acts.iter().map(|a| (a.t, a.r#do)).collect();
    let (pa, pt, ca, ct, u) = sched(&acts, t, ActKind::Idle, 0.32);
    let (x, y) = (act(pa, t - pt, &c1, talk), act(ca, t - ct, &c1, talk));
    let mut p = Pose(std::array::from_fn(|i| x.0[i] + (y.0[i] - x.0[i]) * u)).0;
    // Standing characters still move their heads and hands a little when they speak.
    if ca == ActKind::Idle {
        p[HEAD] -= talk * 3.5;
        p[EN] += talk * 12.0;
    }
    let faces: Vec<(f64, FaceKind)> = k.faces.iter().map(|a| (a.t, a.face)).collect();
    let (fa, _, fb, _, fu) = sched(&faces, t, FaceKind::Neutral, 0.18);
    let (f0, f1) = (face(fa), face(fb));
    let m = |a: f32, b: f32| a + (b - a) * fu as f32;
    let fv = FaceV { brow: m(f0.brow, f1.brow), tilt: m(f0.tilt, f1.tilt), eye: m(f0.eye, f1.eye), mouth: m(f0.mouth, f1.mouth), open: m(f0.open, f1.open), blush: m(f0.blush, f1.blush) };
    let look = Look { ch, line: ch.style == CharStyle::Line, paper: ch.style == CharStyle::Paper, skin: cx.name(&ch.skin), hair: cx.name(&ch.hair), top: cx.name(&ch.top), bottom: cx.name(&ch.bottom), shoes: cx.name(&ch.shoes), ink: cx.name(&ch.ink) };
    // Local space: 100 units tall, feet at the origin, facing right.
    let s = h / 100.0;
    let flip = if k.facing == Facing::Left { -1.0 } else { 1.0 };
    let root = b.tf.pre_translate(b.w / 2.0, h).pre_scale(s * flip, s);
    if k.shadow {
        let lift = (-p[DY] as f32 * 2.0).clamp(0.0, 0.7);
        let pt = solid([0.0, 0.0, 0.0, 1.0], if look.line { 0.10 } else { 0.2 } * (1.0 - lift));
        if let Some(q) = build(&[(oval([p[DX] as f32 * 100.0, 0.4], 15.0 * (1.0 - lift * 0.4) + p[ROT] as f32 * 0.25, 2.2, 0.0), true)]) {
            fill(cv, &q, &pt, root);
        }
    }
    let sk = k.sketch.clone().or(look.line.then(Sketch::default));
    let wob = sk.as_ref().map(|s| (s.amount as f32 * 0.2, (t * s.boil).floor() as u64));
    let tf = root.pre_translate(p[DX] as f32 * 100.0, 0.0).pre_concat(Transform::from_rotate(p[ROT] as f32)).pre_scale(1.0 - p[SQ] as f32 * 0.7, 1.0 + p[SQ] as f32);
    let gaze = match (&k.look_x, &k.look_y) {
        (None, None) => [0.35 + noise1(seed, t * 0.4) as f32 * 0.35, noise1(seed ^ 1, t * 0.4) as f32 * 0.25],
        (x, y) => {
            let e = map_pt(&tf, [0.0, -86.0]);
            let q = cx.q.scale;
            let tx = x.as_ref().map(|v| v.rel(c, c.w) as f32 * q).unwrap_or(e[0]);
            let ty = y.as_ref().map(|v| v.rel(c, c.h) as f32 * q).unwrap_or(e[1]);
            let d = [(tx - e[0]) * flip, ty - e[1]];
            let n = d[0].hypot(d[1]).max(h * 0.3 * q);
            [d[0] / n, d[1] / n]
        }
    };
    let band = |b: &str| cx.r.env.audio(&k.character, b, c.gt) as f32;
    let mouth = (talk as f32, band("high") - band("low") * 0.6);
    let blink = { let q = t / 3.1 + rand01(seed, 9, 9); let f = q.fract() * 3.1; let d = 0.4 + 1.8 * rand01(seed, q.floor() as u64, 4); if (f - d).abs() < 0.075 { 0.08 } else { 1.0 } };
    let run = |cv: &mut Pixmap| body(&mut Pen { cv, cx: &Cx { c: c1, ..*cx }, tf, wob, n: 0 }, &look, &p, &fv, gaze, mouth, blink as f32, fb == FaceKind::Wink, k);
    if look.paper {
        // Cutout look: a pale paper edge and a small drop shadow.
        let mut o = effects::new(cv.width(), cv.height());
        run(&mut o);
        let q = cx.px();
        let mut sh = effects::tint_alpha(&o, [0.0, 0.0, 0.0, 0.45], 1.0);
        effects::blur(&mut sh, 5.0 * q);
        cv.draw_pixmap((5.0 * q) as i32, (8.0 * q) as i32, sh.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let e = effects::tint_alpha(&o, [0.98, 0.96, 0.91, 1.0], 1.0);
        for i in 0..16 {
            let (s, c) = (i as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
            cv.draw_pixmap(0, 0, e.as_ref(), &PixmapPaint::default(), Transform::from_translate(c * 4.5 * q, s * 4.5 * q), None);
        }
        cv.draw_pixmap(0, 0, o.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    } else {
        run(cv);
    }
    cx.mark("character", &b.tf, [0.0, 0.0, b.w, b.h], &k.character, look.top, 0.0, vec![(ch.name.clone(), talk, 0.0)]);
    Ok(b)
}

#[allow(clippy::too_many_arguments)]
fn body(d: &mut Pen, k: &Look, p: &[f64; 15], f: &FaceV, gaze: Pt, talk: (f32, f32), blink: f32, wink: bool, l: &CharacterLayer) {
    let front = l.facing == Facing::Front;
    let bw = k.ch.build as f32;
    let (ul, ll, ua, la, torso) = (22.0f32, 23.0f32, 15.5f32, 15.0f32, 29.0f32);
    // Drop the hips so the lowest foot touches the ground, unless airborne.
    let reach = |h: f64, kn: f64| (h.to_radians().cos() as f32) * ul + ((h - kn).to_radians().cos() as f32) * ll;
    let stand = reach(p[HN], p[KN]).max(reach(p[HF], p[KF])) + 2.6;
    let hip = [0.0, -stand + p[DY] as f32 * 100.0];
    let lean = p[LEAN];
    let up = |o: Pt, l: f32| -> Pt { let a = (lean as f32).to_radians(); [o[0] + a.sin() * l, o[1] - a.cos() * l] };
    let chest = up(hip, torso);
    let spread = if front { 7.2 * bw } else { 3.0 * bw };
    let sh = up(hip, torso - 2.5);
    let (snr, sfr) = ([sh[0] + if front { -spread } else { -1.0 }, sh[1]], [sh[0] + if front { spread } else { 1.6 }, sh[1]]);
    let leg = |h: f64, kn: f64, x: f32| -> [Pt; 3] { let a = [hip[0] + x, hip[1]]; let b = bone(a, h, ul); [a, b, bone(b, h - kn, ll)] };
    let hs = if front { 4.0 * bw } else { 1.3 };
    let (ln, lf) = (leg(if front { -p[HN].abs() * 0.4 } else { p[HN] }, p[KN], -hs), leg(if front { p[HF].abs() * 0.4 } else { p[HF] }, p[KF], hs));
    let arm = |o: Pt, s: f64, e: f64| -> [Pt; 3] { let b = bone(o, s + lean * 0.4, ua); [o, b, bone(b, s + e + lean * 0.4, la)] };
    // Facing the viewer, the arms open outwards on both sides.
    // An umbrella is carried upright, over the head.
    let mut p = *p;
    if l.holding.as_deref() == Some("umbrella") && p[SN] < 60.0 { p[SN] = 14.0; p[EN] = 104.0 }
    let (an, af) = if front { (arm(snr, -p[SN].abs(), -p[EN] * 0.8), arm(sfr, p[SF].abs(), p[EF].abs() * 0.8)) } else { (arm(snr, p[SN], p[EN]), arm(sfr, p[SF], p[EF])) };
    let has = |a: &str| k.ch.accessories.iter().any(|x| x == a);
    let dark = |c: Rgba| shade(c, 0.78);
    let hr = 8.6 * k.ch.head as f32;
    let ha = ((lean * 0.5 + p[HEAD]) as f32).to_radians();
    let neck = up(hip, torso + 2.6);
    let hc = [neck[0] + ha.sin() * hr * 0.95, neck[1] - ha.cos() * hr * 0.95];
    let hp = |x: f32, y: f32| -> Pt { [hc[0] + (x * ha.cos() - y * ha.sin()) * hr, hc[1] + (x * ha.sin() + y * ha.cos()) * hr] };
    let foot = |d: &mut Pen, a: Pt, kn: f64, h: f64, c: Rgba| {
        let r = ((h - kn) as f32 * 0.55).to_radians();
        let (s, q) = (-r).sin_cos();
        let o = |x: f32, y: f32| [a[0] + x * q - y * s, a[1] + x * s + y * q];
        let sz = if front { 0.7 } else { 1.0 };
        d.shape(spline(&[o(-2.6, -1.4), o(1.0, -2.0), o(6.2 * sz, 0.4), o(6.6 * sz, 2.4), o(-2.4, 2.4)], true), c);
    };
    if k.line {
        let w = 1.55;
        if has("cape") {
            let s = (d.cx.c.t * 4.0).sin() as f32;
            d.stroke(vec![chest, [chest[0] - 10.0, chest[1] + 14.0 + s], [chest[0] - 17.0, chest[1] + 30.0 - s]], false, k.top, w * 1.4);
        }
        for q in [&lf, &ln] {
            d.stroke(spline(q, false), false, k.ink, w);
            d.stroke(vec![q[2], [q[2][0] + if front { 1.5 } else { 5.0 }, q[2][1] + 1.0]], false, k.ink, w);
        }
        d.stroke(spline(&af, false), false, k.ink, w);
        if has("skirt") {
            d.shape(vec![up(hip, 9.0), [hip[0] + 9.0, hip[1] + 11.0], [hip[0] - 9.0, hip[1] + 11.0]], k.top);
        }
        d.stroke(vec![hip, chest, neck], false, k.ink, w);
        if has("scarf") {
            let s = (d.cx.c.t * 5.0).sin() as f32;
            d.stroke(vec![[neck[0] - 3.0, neck[1]], [neck[0] + 3.0, neck[1] + 0.6]], false, k.top, 3.2);
            d.stroke(spline(&[neck, [neck[0] - 7.0, neck[1] + 2.0 + s], [neck[0] - 13.0, neck[1] + 1.0 - s * 1.5]], false), false, k.top, 2.6);
        }
        d.oval(hc, hr, hr, 0.0, k.skin);
        d.stroke(oval(hc, hr, hr, 0.0), true, k.ink, w);
    } else {
        if has("cape") {
            let s = (d.cx.c.t * 3.0).sin() as f32 * 2.0;
            d.shape(spline(&[[chest[0] - 5.0, chest[1] + 2.0], [chest[0] + 4.0, chest[1] + 2.0], [hip[0] + 2.0, hip[1] + 20.0], [hip[0] - 18.0 + s, hip[1] + 24.0], [hip[0] - 11.0, hip[1]]], true), dark(k.hair));
        }
        if has("backpack") {
            d.shape(spline(&[[chest[0] - 11.0, chest[1] + 5.0], [chest[0] - 3.0, chest[1] + 2.0], [hip[0] - 3.0, hip[1] - 3.0], [hip[0] - 13.0, hip[1] - 4.0]], true), shade(k.bottom, 1.35));
        }
        // Far limbs first, slightly darker.
        d.limb(&af, 5.6 * bw, 4.0, dark(k.top));
        d.dot(af[2], 2.5, dark(k.skin));
        let bt = if has("skirt") { k.skin } else { k.bottom };
        d.limb(&lf, 7.4 * bw, 4.6, dark(bt));
        foot(d, lf[2], p[KF], p[HF], dark(k.shoes));
        d.limb(&ln, 7.8 * bw, 4.8, bt);
        foot(d, ln[2], p[KN], p[HN], k.shoes);
        d.limb(&[up(hip, torso - 2.0), up(hip, torso + 5.0)], 5.0, 4.6, dark(k.skin));
        let (a, b) = (if front { 9.4 } else { 7.4 } * bw, if front { 7.2 } else { 6.2 } * bw);
        let q = |x: f32, y: f32| { let o = up(hip, y); let r = (lean as f32).to_radians(); [o[0] + x * r.cos(), o[1] + x * r.sin()] };
        d.shape(spline(&[q(-b, -2.0), q(-b * 0.96, 10.0), q(-a, 22.0), q(-a * 0.55, torso), q(a * 0.55, torso), q(a, 22.0), q(b * 0.98, 10.0), q(b, -2.0)], true), k.top);
        if has("skirt") {
            d.shape(vec![q(-b, 3.0), q(b, 3.0), [hip[0] + b * 1.9, hip[1] + 15.0], [hip[0] - b * 1.9, hip[1] + 15.0]], k.bottom);
        }
        if has("scarf") {
            let s = (d.cx.c.t * 4.0).sin() as f32;
            d.limb(&[q(-5.0, torso + 1.0), q(5.0, torso + 0.4)], 5.2, 5.2, k.hair);
            d.limb(&[q(-3.0, torso), [chest[0] - 8.0, chest[1] + 7.0 + s], [chest[0] - 11.0, chest[1] + 14.0 - s]], 4.4, 3.6, dark(k.hair));
        }
    }
    head(d, k, f, gaze, talk, blink, wink, front, p[TURN] as f32, hr, &hp, ha);
    let hand = an[2];
    if let Some(o) = &l.holding {
        let r = (p[SN] + p[EN]) as f32;
        prop(d, k, o, hand, r);
    }
    if k.line {
        d.stroke(spline(&an, false), false, k.ink, 1.55);
        d.dot(hand, 1.3, k.ink);
    } else {
        d.limb(&an, 6.0 * bw, 4.2, shade(k.top, 1.08));
        d.dot(hand, 2.7, k.skin);
    }
}

#[allow(clippy::too_many_arguments)]
fn head(d: &mut Pen, k: &Look, f: &FaceV, gaze: Pt, talk: (f32, f32), blink: f32, wink: bool, front: bool, turn: f32, hr: f32, hp: &dyn Fn(f32, f32) -> Pt, ha: f32) {
    let has = |a: &str| k.ch.accessories.iter().any(|x| x == a);
    let sx = if front { 0.0 } else { 0.24 } + turn * 0.22;
    let hair = k.ch.hair_style;
    let poly = |v: &[(f32, f32)]| -> Vec<Pt> { spline(&v.iter().map(|q| hp(q.0, q.1)).collect::<Vec<_>>(), true) };
    let ln = k.line;
    if !matches!(hair, HairStyle::Bald | HairStyle::Short | HairStyle::Spiky) {
        // Hair behind the head.
        let v: Vec<Pt> = match hair {
            HairStyle::Long => poly(&[(-0.9, -0.6), (0.6, -0.9), (0.75, 0.4), (0.45, 1.6), (-1.0, 1.75), (-1.2, 0.5)]),
            HairStyle::Bob => poly(&[(-0.95, -0.6), (0.7, -0.8), (0.85, 0.7), (-1.0, 0.95), (-1.15, 0.2)]),
            HairStyle::Bun => oval(hp(-0.75, -0.95), hr * 0.45, hr * 0.42, 0.0),
            HairStyle::Ponytail => { let s = (d.cx.c.t * 3.0).sin() as f32 * 0.08; poly(&[(-0.8, -0.5), (-1.5, -0.4), (-1.75 + s, 0.8), (-1.45 + s, 1.3), (-1.2, 0.4)]) }
            _ => (0..14).flat_map(|i| { let a = i as f32 / 14.0 * std::f32::consts::TAU; let q = hp(a.cos() * 1.08, a.sin() * 1.02 - 0.18); vec![q] }).collect::<Vec<_>>(),
        };
        d.shape(v, if ln { k.hair } else { shade(k.hair, 0.85) });
    }
    if !ln {
        d.shape(poly(&[(-0.86, -0.35), (-0.45, -0.95), (0.45, -0.95), (0.88, -0.3), (0.84, 0.4), (0.38, 0.98), (-0.3, 0.96), (-0.8, 0.4)]), k.skin);
        d.oval(hp(if front { -0.93 } else { -0.42 }, 0.12), hr * 0.17, hr * 0.24, ha, shade(k.skin, 0.9));
        if front { d.oval(hp(0.93, 0.12), hr * 0.17, hr * 0.24, ha, shade(k.skin, 0.9)) }
        if f.blush > 0.02 {
            let c = [0.95, 0.4, 0.35, 0.28 * f.blush];
            d.oval(hp(sx - 0.42, 0.33), hr * 0.17, hr * 0.1, ha, c);
            d.oval(hp(sx + 0.44, 0.33), hr * 0.15, hr * 0.1, ha, c);
        }
    } else if !matches!(hair, HairStyle::Bald) && !matches!(hair, HairStyle::Short | HairStyle::Spiky) {
        d.oval(hp(0.0, 0.0), hr * 0.98, hr * 0.98, 0.0, k.skin);
        d.stroke(oval(hp(0.0, 0.0), hr, hr, 0.0), true, k.ink, 1.55);
    }
    let ew = hr * if ln { 0.085 } else { 0.155 };
    for (i, ox) in [-0.33f32, 0.36].iter().enumerate() {
        let o = hp(sx + ox, -0.08);
        let mut op = f.eye * blink;
        if wink && i == 1 { op = 0.08 }
        let closed = op < 0.22;
        if closed {
            // Closed eyes curve up when smiling.
            let c = if f.mouth > 0.3 { -0.13 } else { 0.07 };
            d.stroke(spline(&[hp(sx + ox - 0.15, -0.06), hp(sx + ox, -0.06 + c), hp(sx + ox + 0.15, -0.06)], false), false, k.ink, hr * 0.075);
        } else if ln {
            d.oval([o[0] + gaze[0] * hr * 0.09, o[1] + gaze[1] * hr * 0.09], ew, ew * 1.5 * op.min(1.4), ha, k.ink);
        } else {
            d.oval(o, ew * 1.12, ew * 1.35 * op, ha, [1.0, 1.0, 1.0, 1.0]);
            let q = [o[0] + gaze[0] * ew * 0.5, o[1] + gaze[1] * ew * 0.5];
            let r = (ew * 0.68).min(ew * 1.25 * op);
            d.dot(q, r, k.ink);
            d.dot([q[0] + r * 0.3, q[1] - r * 0.35], r * 0.3, [1.0; 4]);
        }
        let s = if i == 0 { 1.0 } else { -1.0 };
        let by = -0.42 - f.brow * 0.16;
        let ti = f.tilt * 0.14 * s;
        d.stroke(spline(&[hp(sx + ox - 0.19, by - ti), hp(sx + ox, by - 0.05), hp(sx + ox + 0.19, by + ti)], false), false, if ln { k.ink } else { shade(k.hair, 0.8) }, hr * if ln { 0.085 } else { 0.105 });
    }
    if !ln {
        d.stroke(spline(&[hp(sx + 0.07, 0.08), hp(sx + 0.17, 0.26), hp(sx + 0.05, 0.3)], false), false, shade(k.skin, 0.78), hr * 0.07);
    }
    if has("beard") {
        d.shape(poly(&[(-0.62, 0.3), (sx - 0.2, 0.46), (sx + 0.25, 0.46), (0.82, 0.25), (0.62, 0.95), (0.2, 1.32), (-0.35, 1.05)]), k.hair);
    }
    // Loud vowels open the mouth; hissing sounds widen it.
    let open = (f.open * 0.5 + talk.0 * 0.95).min(1.0);
    let wd = 0.27 + 0.05 * f.mouth.abs() + (talk.1 * 0.16 - talk.0 * 0.06).clamp(-0.09, 0.12);
    let (my, cu) = (0.55, f.mouth * 0.15);
    let q = |x: f32, y: f32| hp(sx + 0.03 + x, my + y);
    if open > 0.07 {
        let o = open * 0.36;
        let mut v = spline(&[q(-wd, -cu * 0.7), q(0.0, cu * 0.45 - o * 0.28), q(wd, -cu * 0.7)], false);
        let mut lo = spline(&[q(wd, -cu * 0.7), q(wd * 0.55, cu * 0.6 + o * 0.75), q(0.0, cu * 0.9 + o), q(-wd * 0.55, cu * 0.6 + o * 0.75), q(-wd, -cu * 0.7)], false);
        v.append(&mut lo);
        d.shape(v.clone(), [0.27, 0.07, 0.09, 1.0]);
        if o > 0.09 && !ln {
            d.oval(q(0.0, cu * 0.8 + o * 0.72), hr * wd * 0.55, hr * o * 0.27, ha, [0.85, 0.36, 0.36, 1.0]);
            d.shape(spline(&[q(-wd * 0.72, -cu * 0.35), q(0.0, cu * 0.45 - o * 0.2), q(wd * 0.72, -cu * 0.35), q(0.0, cu * 0.45 - o * 0.02)], true), [0.98, 0.97, 0.94, 1.0]);
        }
        d.stroke(v, true, k.ink, hr * 0.05);
    } else {
        d.stroke(spline(&[q(-wd, -cu), q(0.0, cu), q(wd, -cu * if f.tilt > 0.2 && f.mouth > 0.2 { 2.2 } else { 1.0 })], false), false, k.ink, hr * if ln { 0.09 } else { 0.08 });
    }
    match hair {
        HairStyle::Bald => {}
        HairStyle::Spiky => {
            let v: Vec<Pt> = (0..=12).map(|i| { let a = std::f32::consts::PI * (1.06 + i as f32 / 12.0 * 0.95); let r = if i % 2 == 0 { 0.95 } else { 1.42 }; hp(a.cos() * r, a.sin() * r) }).chain([hp(0.5, -0.5), hp(-0.4, -0.45)]).collect();
            d.shape(v, k.hair);
        }
        HairStyle::Curly => (0..9).for_each(|i| { let a = std::f32::consts::PI * (0.98 + i as f32 / 8.0 * 0.95); d.dot(hp(a.cos() * 0.88, a.sin() * 0.9 - 0.05), hr * 0.31, k.hair) }),
        _ if ln && hair == HairStyle::Short => (0..5).for_each(|i| { let x = -0.5 + i as f32 * 0.2; d.stroke(spline(&[hp(x, -0.88), hp(x + 0.1, -1.25), hp(x + 0.3, -1.3)], false), false, k.hair, 1.3) }),
        _ => d.shape(poly(&[(-1.0, 0.05), (-1.02, -0.6), (-0.45, -1.16), (0.42, -1.14), (0.94, -0.62), (0.8, -0.38), (0.25, -0.64), (-0.38, -0.46), (-0.62, 0.0)]), k.hair),
    }
    if has("glasses") {
        for ox in [-0.33, 0.36] { d.stroke(oval(hp(sx + ox, -0.07), hr * 0.27, hr * 0.25, 0.0), true, k.ink, hr * 0.065) }
        d.stroke(vec![hp(sx - 0.08, -0.1), hp(sx + 0.1, -0.1)], false, k.ink, hr * 0.065);
    }
    if has("hat") {
        d.shape(poly(&[(-1.4, -0.55), (0.0, -0.72), (1.45, -0.5), (0.0, -0.4)]), shade(k.bottom, 1.1));
        d.shape(vec![hp(-0.8, -0.6), hp(-0.66, -1.5), hp(0.66, -1.48), hp(0.84, -0.58)], shade(k.bottom, 1.1));
        d.stroke(vec![hp(-0.78, -0.74), hp(0.8, -0.72)], false, k.top, hr * 0.16);
    }
    if has("headphones") {
        d.stroke((0..=14).map(|i| { let a = std::f32::consts::PI * (1.0 + i as f32 / 14.0); hp(a.cos() * 1.06 - 0.05, a.sin() * 1.2 + 0.05) }).collect(), false, k.ink, hr * 0.14);
        d.oval(hp(-0.5, 0.12), hr * 0.27, hr * 0.38, ha, k.ink);
    }
    if has("antenna") {
        let s = (d.cx.c.t * 6.0).sin() as f32 * 0.08;
        d.stroke(spline(&[hp(0.0, -1.0), hp(0.05 + s, -1.45), hp(s * 2.0, -1.8)], false), false, k.ink, 1.0);
        d.dot(hp(s * 2.0, -1.88), hr * 0.17, k.top);
    }
}

fn prop(d: &mut Pen, k: &Look, name: &str, h: Pt, ang: f32) {
    let t0 = d.tf;
    // Most props stay upright; swords and flowers follow the arm.
    let turn = if matches!(name, "sword" | "flower") { 180.0 - ang } else { 0.0 };
    d.tf = d.tf.pre_translate(h[0], h[1]).pre_concat(Transform::from_rotate(turn));
    let ac = d.cx.name("accent");
    let (dk, lt) = ([0.12, 0.12, 0.15, 1.0], [0.96, 0.95, 0.9, 1.0]);
    let bx = |x: f32, y: f32, w: f32, h: f32| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    match name {
        "book" => { d.shape(bx(-1.0, -7.0, 10.0, 12.0), ac); d.shape(bx(0.2, -6.2, 8.0, 10.4), lt) }
        "phone" => { d.shape(bx(-1.0, -7.0, 4.6, 9.0), dk); d.shape(bx(-0.5, -6.3, 3.6, 7.4), [0.55, 0.8, 1.0, 1.0]) }
        "tablet" => { d.shape(bx(-1.0, -8.0, 13.0, 9.5), dk); d.shape(bx(-0.2, -7.2, 11.4, 7.9), [0.6, 0.83, 1.0, 1.0]) }
        "cup" => { d.shape(bx(-0.5, -5.0, 5.0, 6.0), lt); d.stroke(spline(&[[4.4, -4.0], [6.6, -2.4], [4.4, -0.4]], false), false, lt, 0.9) }
        "box" => { d.shape(bx(-2.0, -9.0, 14.0, 11.0), [0.74, 0.55, 0.36, 1.0]); d.shape(bx(3.9, -9.0, 2.2, 11.0), [0.88, 0.76, 0.56, 1.0]) }
        "lantern" => {
            let f = 0.85 + 0.15 * noise1(7, d.cx.c.t * 7.0) as f32;
            // A paper cutout cannot glow: its outline would trace the light.
            let (o, w) = (tiny_skia::Point::from_xy(0.0, 7.0), |a: f32| color([1.0, 0.72, 0.3, 1.0], a));
            if let Some(shader) = (!k.paper).then_some(()).and(tiny_skia::RadialGradient::new(o, 0.0, o, 34.0 * f, vec![tiny_skia::GradientStop::new(0.0, w(0.55)), tiny_skia::GradientStop::new(0.35, w(0.18)), tiny_skia::GradientStop::new(1.0, w(0.0))], tiny_skia::SpreadMode::Pad, Transform::identity())) {
                circle(d.cv, 0.0, 7.0, 34.0 * f, &tiny_skia::Paint { shader, anti_alias: true, ..Default::default() }, d.tf);
            }
            d.stroke(vec![[0.0, 0.0], [0.0, 3.0]], false, dk, 0.8);
            d.shape(bx(-3.0, 3.0, 6.0, 8.0), [1.0, 0.85, 0.45, 1.0]);
            d.shape(bx(-3.6, 2.4, 7.2, 1.4), dk);
            d.shape(bx(-3.6, 10.4, 7.2, 1.4), dk);
        }
        "flag" => { let t = d.cx.c.t as f32; d.stroke(vec![[0.0, 6.0], [0.0, -26.0]], false, dk, 1.1); let e = |y: f32| (0..=10).map(move |i| { let u = i as f32 / 10.0; [u * 17.0, y + (u * 5.0 - t * 6.0).sin() * u * 1.7] }); let v: Vec<Pt> = e(-26.0).chain(e(-15.0).collect::<Vec<_>>().into_iter().rev()).collect(); d.shape(v, ac) }
        "sword" => { d.shape(vec![[-0.8, -3.0], [-0.8, -24.0], [0.0, -27.0], [0.8, -24.0], [0.8, -3.0]], [0.82, 0.86, 0.9, 1.0]); d.shape(bx(-3.0, -3.4, 6.0, 1.3), [0.75, 0.6, 0.25, 1.0]); d.shape(bx(-0.7, -2.4, 1.4, 5.0), dk) }
        "flower" => { d.stroke(vec![[0.0, 3.0], [0.4, -9.0]], false, [0.3, 0.55, 0.3, 1.0], 0.9); for i in 0..6 { let (s, c) = (i as f32 * 1.047).sin_cos(); d.dot([0.4 + c * 2.1, -10.0 + s * 2.1], 1.6, ac) } d.dot([0.4, -10.0], 1.4, [1.0, 0.82, 0.3, 1.0]) }
        "umbrella" => {
            d.stroke(vec![[0.0, 4.0], [0.0, -50.0]], false, dk, 0.9);
            let mut top: Vec<Pt> = (0..=20).map(|i| { let a = std::f32::consts::PI * (1.0 + i as f32 / 20.0); [a.cos() * 27.0 - 4.0, -36.0 + a.sin() * 17.0] }).collect();
            // Scalloped lower edge.
            top.extend((1..24).map(|i| { let u = i as f32 / 24.0; [23.0 - u * 54.0, -36.0 - (u * 4.0 * std::f32::consts::PI).sin().abs() * 3.2] }));
            d.shape(top.clone(), ac);
            if k.line { top.push(top[0]); d.stroke(top, false, k.ink, 1.0) }
        }
        "balloon" => { let s = (d.cx.c.t * 1.6).sin() as f32 * 2.0; d.stroke(spline(&[[0.0, 0.0], [1.0 - s * 0.3, -14.0], [s, -26.0]], false), false, k.ink, 0.4); d.oval([s, -34.0], 6.4, 8.0, 0.0, ac); d.oval([s - 2.2, -37.0], 1.1, 1.9, 0.4, [1.0, 1.0, 1.0, 0.6]) }
        _ => {}
    }
    d.tf = t0;
}
