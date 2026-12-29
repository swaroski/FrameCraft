//! Renders any frame of any scene, independently and deterministically.
pub mod character;
pub mod data;
pub mod draw;
pub mod effects;
pub mod geom;
pub mod gpu;
pub mod math;
pub mod mesh;
pub mod pattern;
pub mod sim;
pub mod text;
pub mod transition;

use anyhow::{Context, Result};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
pub use tiny_skia::Pixmap;
use tiny_skia::{BlendMode, FillRule, FilterQuality, Mask, PixmapPaint, PremultipliedColorU8, Transform};
use vf_core::{anim::Rgba, library::Pose, Blend, Ctx, Effect, Kind, Layer, Loaded, Project, Scene};

/// What the renderer needs from the outside: audio analysis and pre-rendered external frames.
pub trait Env: Sync + Send {
    /// Level 0..1 of a track band ("level", "low", "mid", "high" or "3/64") at project time.
    fn audio(&self, _track: &str, _band: &str, _time: f64) -> f64 {
        0.0
    }
    /// Frame of a layer drawn by an external engine, at layer time `t`.
    fn baked(&self, _layer: &Layer, _t: f64) -> Option<Arc<Pixmap>> {
        None
    }
}
pub struct NoEnv;
impl Env for NoEnv {}

/// Where something was drawn, for quality checks.
#[derive(Debug, Clone, Serialize)]
pub struct Mark {
    pub path: String,
    pub kind: &'static str,
    /// Canvas-space bounds: left, top, right, bottom.
    pub bbox: [f32; 4],
    pub opacity: f32,
    pub text: String,
    pub color: Rgba,
    /// Rendered text size in canvas pixels.
    pub size: f32,
    pub role: String,
    /// True while an entrance or exit is running.
    pub moving: bool,
    pub order: usize,
    /// Drawn values for charts: label, value and drawn length.
    pub values: Vec<(String, f64, f32)>,
}

#[derive(Default)]
pub struct Probe(Mutex<Vec<Mark>>);
impl Probe {
    pub fn push(&self, mut m: Mark) {
        let mut v = self.0.lock().unwrap();
        m.order = v.len();
        v.push(m);
    }
    pub fn take(self) -> Vec<Mark> {
        self.0.into_inner().unwrap()
    }
}

#[derive(Clone, Copy)]
pub struct Quality<'a> {
    /// Output pixels per design pixel.
    pub scale: f32,
    /// Multiplier for 3D samples.
    pub samples: f32,
    pub motion_blur: bool,
    pub probe: Option<&'a Probe>,
}
impl Default for Quality<'_> {
    fn default() -> Self {
        Quality { scale: 1.0, samples: 1.0, motion_blur: true, probe: None }
    }
}

pub struct Renderer {
    pub loaded: Loaded,
    pub project: Arc<Project>,
    pub env: Box<dyn Env>,
    pub(crate) images: Mutex<HashMap<(PathBuf, u32), Arc<Pixmap>>>,
    pub(crate) sims: Mutex<HashMap<usize, Arc<sim::Baked>>>,
    pub(crate) worlds: Mutex<HashMap<usize, String>>,
    pub(crate) meshes: Mutex<HashMap<PathBuf, Arc<mesh::Mesh>>>,
}

/// State passed down while drawing.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub r: &'a Renderer,
    pub scene: &'a Scene,
    pub c: Ctx<'a>,
    pub q: Quality<'a>,
    pub tf: Transform,
    pub alpha: f32,
    pub path: &'a str,
    pub role: &'a str,
    pub moving: bool,
}
impl Cx<'_> {
    pub fn col(&self, c: &vf_core::Col) -> Rgba {
        c.get(&self.c, &|s| self.name(s))
    }
    pub fn name(&self, s: &str) -> Rgba {
        self.r.project.color(s).unwrap_or([1.0, 0.0, 1.0, 1.0])
    }
    /// Average scale of the current transform.
    pub fn px(&self) -> f32 {
        (self.tf.sx * self.tf.sy - self.tf.kx * self.tf.ky).abs().sqrt()
    }
    pub fn mark(&self, kind: &'static str, tf: &Transform, b: [f32; 4], text: &str, color: Rgba, size: f32, values: Vec<(String, f64, f32)>) {
        let Some(p) = self.q.probe else { return };
        let c = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| geom::map_pt(tf, p));
        let s = self.q.scale;
        let m = |f: fn(f32, f32) -> f32, i: usize| c.iter().map(|p| p[i]).reduce(f).unwrap() / s;
        p.push(Mark { path: self.path.into(), kind, bbox: [m(f32::min, 0), m(f32::min, 1), m(f32::max, 0), m(f32::max, 1)], opacity: self.alpha, text: text.into(), color, size: size * (tf.sx * tf.sy - tf.kx * tf.ky).abs().sqrt() / s, role: self.role.into(), moving: self.moving, order: 0, values });
    }
}

/// Local box a layer was drawn into.
#[derive(Clone, Copy)]
pub struct Bx {
    pub tf: Transform,
    pub w: f32,
    pub h: f32,
}

pub fn blend_mode(b: Blend) -> BlendMode {
    match b {
        Blend::Normal => BlendMode::SourceOver,
        Blend::Multiply => BlendMode::Multiply,
        Blend::Screen => BlendMode::Screen,
        Blend::Overlay => BlendMode::Overlay,
        Blend::Add => BlendMode::Plus,
        Blend::Darken => BlendMode::Darken,
        Blend::Lighten => BlendMode::Lighten,
        Blend::Difference => BlendMode::Difference,
        Blend::SoftLight => BlendMode::SoftLight,
        Blend::HardLight => BlendMode::HardLight,
        Blend::ColorDodge => BlendMode::ColorDodge,
        Blend::ColorBurn => BlendMode::ColorBurn,
        Blend::Exclusion => BlendMode::Exclusion,
        Blend::Color => BlendMode::Color,
        Blend::Luminosity => BlendMode::Luminosity,
    }
}

impl Renderer {
    pub fn new(loaded: Loaded, project: Arc<Project>, env: Box<dyn Env>) -> Self {
        for f in project.brand.fonts.values() {
            // A font role may name an asset instead of an installed family.
            if let Some(b) = project.assets.contains_key(f).then(|| loaded.file(&project, f).ok()).flatten().and_then(|p| std::fs::read(p).ok()) {
                text::add_font(b);
            }
        }
        Renderer { loaded, project, env, images: Default::default(), sims: Default::default(), worlds: Default::default(), meshes: Default::default() }
    }

    /// Output pixel size at a given scale.
    pub fn size(&self, scale: f32) -> (u32, u32) {
        let f = |v: u32| (((v as f32 * scale) / 2.0).round() as u32 * 2).max(2);
        (f(self.project.output.width), f(self.project.output.height))
    }

    /// Picture time after the scene's speed ramp.
    pub fn ramp(&self, s: &Scene, t: f64, dur: f64) -> f64 {
        let Some(sp) = &s.speed else { return t };
        let c = |t| Ctx { t, dur, gt: t, w: 0.0, h: 0.0, i: 0.0, n: 1.0, seed: 0, audio: None };
        let n = (t * 120.0).ceil().max(1.0);
        (0..n as usize).map(|i| sp.get(&c((i as f64 + 0.5) / n * t)).max(0.0) * t / n).sum()
    }

    /// Draws scene time `t`. `gt` is project time, used for audio.
    pub fn frame(&self, s: &Scene, t: f64, dur: f64, gt: f64, q: Quality) -> Result<Pixmap> {
        let step = s.effects.iter().find_map(|e| if let Effect::StepTime(a) = e { Some(a) } else { None });
        let mb = s.motion_blur.as_ref().filter(|m| q.motion_blur && m.samples > 1 && step.is_none());
        let Some(mb) = mb else {
            let mut t = self.ramp(s, t, dur);
            if let Some(a) = step {
                let f = a.amount.get(&self.ctx(s, t, dur, gt, None)).max(1.0);
                t = (t * f + 1e-6).floor() / f;
            }
            return self.still(s, t, dur, gt, q);
        };
        let n = mb.samples.clamp(2, 32);
        let (w, h) = self.size(q.scale);
        let mut acc = vec![0u32; (w * h * 4) as usize];
        for i in 0..n {
            let dt = ((i as f64 + 0.5) / n as f64 - 0.5) * mb.shutter / self.project.output.fps;
            let p = self.still(s, self.ramp(s, (t + dt).max(0.0), dur), dur, gt, Quality { probe: if i == n / 2 { q.probe } else { None }, samples: q.samples / n as f32, ..q })?;
            acc.iter_mut().zip(p.data()).for_each(|(a, b)| *a += *b as u32);
        }
        let mut out = effects::new(w, h);
        out.data_mut().iter_mut().zip(&acc).for_each(|(d, a)| *d = ((a + n / 2) / n) as u8);
        Ok(out)
    }

    fn ctx<'a>(&'a self, s: &Scene, t: f64, dur: f64, gt: f64, audio: Option<vf_core::anim::AudioFn<'a>>) -> Ctx<'a> {
        let o = &self.project.output;
        let seed = u64::from_le_bytes(vf_core::hash(&[&self.project.seed.to_le_bytes(), s.id.as_bytes()]).as_bytes()[..8].try_into().unwrap());
        Ctx { t, dur, gt, w: o.width as f64, h: o.height as f64, i: 0.0, n: 1.0, seed, audio }
    }

    fn still(&self, s: &Scene, t: f64, dur: f64, gt: f64, q: Quality) -> Result<Pixmap> {
        let af = |tr: &str, b: &str, t: f64| self.env.audio(tr, b, t);
        let c = self.ctx(s, t, dur, gt, Some(&af));
        let (w, h) = self.size(q.scale);
        let sx = w as f32 / c.w as f32;
        let q = Quality { scale: sx, ..q };
        let mut cv = effects::new(w, h);
        let cx = Cx { r: self, scene: s, c, q, tf: Transform::from_scale(sx, h as f32 / c.h as f32), alpha: 1.0, path: "", role: "", moving: false };
        match &s.background {
            Some(p) => draw::fill_canvas(&mut cv, p, &cx),
            None if !self.project.output.alpha => draw::fill_canvas(&mut cv, &vf_core::Paint::Solid("bg".into()), &cx),
            None => {}
        }
        let cam = &s.camera;
        let sh = cam.shake.get(&c);
        let n = |k: u64| vf_core::noise1(c.seed ^ k, t * 2.2 * cam.shake_speed) * sh;
        let (camx, camy, zoom, rot) = (cam.x.rel(&c, c.w) + n(1), cam.y.rel(&c, c.h) + n(2), cam.zoom.get(&c), cam.rotation.get(&c) + n(3) * 0.02);
        for l in &s.layers {
            let base = if l.common.fixed {
                cx.tf
            } else {
                let d = l.common.depth;
                let z = (1.0 + (zoom - 1.0) * d).max(0.01) as f32;
                cx.tf.pre_translate(c.w as f32 / 2.0, c.h as f32 / 2.0).pre_concat(Transform::from_rotate(rot as f32)).pre_scale(z, z).pre_translate(-(c.w / 2.0 + camx * d) as f32, -(c.h / 2.0 + camy * d) as f32)
            };
            self.layer(&mut cv, l, &Cx { tf: base, path: &s.id, ..cx }).with_context(|| format!("scene '{}', layer '{}'", s.id, l.common.id))?;
        }
        for e in &s.effects {
            self.effect(&mut cv, e, &cx, None);
        }
        Ok(cv)
    }

    pub(crate) fn layer(&self, cv: &mut Pixmap, l: &Layer, cx: &Cx) -> Result<()> {
        let m = &l.common;
        let t = cx.c.t;
        let end = m.end.unwrap_or(cx.c.dur);
        // The last frame of a scene still belongs to layers that end with it.
        if m.hidden || t < m.start - 1e-9 || (t >= end - 1e-9 && m.end.is_some_and(|e| e < cx.c.dur - 1e-9)) {
            return Ok(());
        }
        let c = &cx.c;
        let is_text = matches!(l.kind, Kind::Text(_));
        let mut pose = Pose::default();
        let mut moving = false;
        // Text with unit animation applies its own offsets per unit.
        let unit = |mo: &vf_core::Motion| is_text && (mo.by.is_some() || vf_core::library::presets().get(&mo.preset).is_some_and(|p| p.by.is_some()));
        if let Some(i) = &m.r#in {
            let u = (t - m.start - i.delay) / i.duration.max(1e-6);
            moving |= u < 1.0;
            if u < 1.0 && !unit(i) {
                pose.motion(i, u);
            }
        }
        if let Some(o) = &m.out {
            let u = (end - o.delay - t) / o.duration.max(1e-6);
            moving |= u < 1.0;
            if u < 1.0 && !unit(o) {
                pose.motion(o, u);
            }
        }
        if let Some(lo) = &m.r#loop {
            pose.looped(lo, c);
        }
        let alpha = (m.opacity.get(c) * pose.opacity).clamp(0.0, 1.0) as f32;
        if alpha <= 0.002 {
            return Ok(());
        }
        // Motion offsets are authored for a 1080-line canvas.
        let k = c.h.min(c.w) / 1080.0;
        let x = m.x.as_ref().map(|v| v.rel(c, c.w)).unwrap_or(c.w / 2.0) + pose.x * k;
        let y = m.y.as_ref().map(|v| v.rel(c, c.h)).unwrap_or(c.h / 2.0) + pose.y * k;
        let s = m.scale.get(c);
        let nz = |v: f64| if v.abs() < 1e-4 { 1e-4 } else { v } as f32;
        let tf = cx
            .tf
            .pre_translate(x as f32, y as f32)
            .pre_concat(Transform::from_rotate((m.rotation.get(c) + pose.rotation) as f32))
            .pre_concat(Transform::from_skew((m.skew_x.get(c) + pose.skew).to_radians().tan() as f32, 0.0))
            .pre_scale(nz(s * m.scale_x.get(c) * pose.sx), nz(s * m.scale_y.get(c) * pose.sy));
        let path = format!("{}.{}", cx.path, if m.id.is_empty() { l.kind.name() } else { &m.id });
        let role = m.role.as_deref().unwrap_or(cx.role);
        let clipped = pose.clip != [0.0, 0.0, 1.0, 1.0];
        let simple = matches!(l.kind, Kind::Text(_) | Kind::Shape(_) | Kind::Image(_) | Kind::Math(_));
        let direct = m.effects.is_empty() && m.blend == Blend::Normal && m.mask.is_none() && !clipped && pose.blur < 0.3 && (simple || alpha > 0.998);
        let sub = Cx { tf, alpha: if simple { alpha } else { 1.0 }, path: &path, role, moving: cx.moving || moving, ..*cx };
        if direct {
            draw::kind(cv, l, &sub, pose.trim)?;
            return Ok(());
        }
        let mut o = effects::new(cv.width(), cv.height());
        let b = draw::kind(&mut o, l, &sub, pose.trim)?;
        for e in &m.effects {
            self.effect(&mut o, e, &sub, Some(b));
        }
        effects::blur(&mut o, pose.blur as f32 * k as f32 * cx.q.scale);
        if clipped {
            let f = |v: f64, edge: f64, size: f32, far: f32| if v == edge { far } else { v as f32 * size };
            let r = [f(pose.clip[0], 0.0, b.w, -4000.0), f(pose.clip[1], 0.0, b.h, -4000.0), f(pose.clip[2], 1.0, b.w, 8000.0), f(pose.clip[3], 1.0, b.h, 8000.0)];
            match geom::round_rect(r[0], r[1], (r[2] - r[0]).max(0.001), (r[3] - r[1]).max(0.001), 0.0) {
                Some(p) if r[2] > r[0] && r[3] > r[1] => {
                    let mut mk = Mask::new(o.width(), o.height()).context("mask")?;
                    mk.fill_path(&p, FillRule::Winding, true, b.tf);
                    o.apply_mask(&mk);
                }
                _ => return Ok(()),
            }
        }
        if let Some(mask) = &m.mask {
            let mut mk = effects::new(o.width(), o.height());
            // Mask layers live in the same space as the masked layer's parent.
            for ml in &mask.layers {
                self.layer(&mut mk, ml, &Cx { q: Quality { probe: None, ..cx.q }, path: &path, ..*cx })?;
            }
            effects::blur(&mut mk, mask.feather.get(c) as f32 * cx.q.scale);
            for (d, s) in o.pixels_mut().iter_mut().zip(mk.pixels()) {
                let mut a = if mask.luma { (s.red() as u32 * 54 + s.green() as u32 * 183 + s.blue() as u32 * 19) >> 8 } else { s.alpha() as u32 };
                if mask.invert {
                    a = 255 - a.min(255);
                }
                let f = |v: u8| ((v as u32 * a + 127) / 255) as u8;
                *d = PremultipliedColorU8::from_rgba(f(d.red()), f(d.green()), f(d.blue()), f(d.alpha())).unwrap();
            }
        }
        cv.draw_pixmap(0, 0, o.as_ref(), &PixmapPaint { opacity: if simple { 1.0 } else { alpha }, blend_mode: blend_mode(m.blend), quality: FilterQuality::Nearest }, Transform::identity(), None);
        Ok(())
    }

    fn effect(&self, p: &mut Pixmap, e: &Effect, cx: &Cx, b: Option<Bx>) {
        use effects as fx;
        let c = &cx.c;
        let px = cx.q.scale;
        let g = |n: &vf_core::Num| n.get(c) as f32;
        let frame = (c.t * self.project.output.fps).round() as u32;
        match e {
            Effect::Blur(a) => fx::blur(p, g(&a.amount) * px),
            Effect::Glow(a) => {
                let mut l = match &a.color {
                    Some(col) => fx::tint_alpha(p, cx.col(col), 1.0),
                    None => p.clone(),
                };
                let mut wide = l.clone();
                fx::blur(&mut l, g(&a.radius) * 0.4 * px);
                fx::blur(&mut wide, g(&a.radius) * 1.6 * px);
                let s = g(&a.strength);
                let mut o = fx::new(p.width(), p.height());
                fx::add(&mut o, &wide, s);
                fx::add(&mut o, &l, s * 0.8);
                o.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                *p = o;
            }
            Effect::Shadow(a) => {
                let mut s = fx::tint_alpha(p, cx.col(&a.color), 1.0);
                fx::blur(&mut s, g(&a.blur) * px * 0.6);
                let mut o = fx::new(p.width(), p.height());
                o.draw_pixmap((g(&a.x) * px) as i32, (g(&a.y) * px) as i32, s.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                o.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                *p = o;
            }
            Effect::Outline(a) => {
                let s = fx::tint_alpha(p, cx.col(&a.color), 1.0);
                let mut o = fx::new(p.width(), p.height());
                let r = a.width as f32 * px;
                let n = ((r * 2.0) as usize).clamp(12, 48);
                for i in 0..n {
                    let (sn, cs) = (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
                    o.draw_pixmap(0, 0, s.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, Transform::from_translate(cs * r, sn * r), None);
                }
                o.draw_pixmap(0, 0, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                *p = o;
            }
            Effect::Grade(a) => {
                let mix = g(&a.mix);
                if let Some((gv, sh, hi)) = a.look.as_deref().and_then(fx::look) {
                    fx::grade(p, gv, sh, hi, mix);
                }
                let v = fx::GradeV { exposure: g(&a.exposure), contrast: g(&a.contrast), saturation: g(&a.saturation), temperature: g(&a.temperature), tint: g(&a.tint), hue: g(&a.hue), lift: g(&a.lift) };
                if [v.exposure, v.contrast, v.saturation, v.temperature, v.tint, v.hue, v.lift].iter().any(|v| *v != 0.0) {
                    fx::grade(p, v, [0.0; 3], [0.0; 3], mix);
                }
            }
            Effect::Pixelate(a) => fx::pixelate(p, g(&a.amount) * px),
            Effect::Chromatic(a) => {
                let (w, h, k) = (p.width() as f32 / 2.0, p.height() as f32 / 2.0, g(&a.amount) * 0.004);
                fx::displace(p, |x, y, ch| {
                    let s = 1.0 + (ch as f32 - 1.0) * k;
                    (w + (x - w) * s, h + (y - h) * s)
                });
            }
            Effect::Grain(a) => fx::grain(p, g(&a.amount), frame, px),
            Effect::Vignette(a) => fx::vignette(p, g(&a.amount)),
            Effect::Glitch(a) => fx::glitch(p, g(&a.amount), frame, px),
            Effect::Wave(a) => {
                let (am, l, t) = (g(&a.amount) * px, a.length as f32 * px, (c.t * a.speed) as f32 * 4.0);
                fx::displace(p, |x, y, _| (x + (y / l * std::f32::consts::TAU + t).sin() * am, y + (x / l * 5.0 + t * 0.8).sin() * am * 0.4));
            }
            Effect::Posterize(a) => {
                let n = g(&a.amount).max(2.0) - 1.0;
                fx::map(p, |_, _, c| c.map(|v| (v * n).round() / n));
            }
            Effect::Halftone(a) => fx::halftone(p, g(&a.amount).max(1.0) * 8.0 * px),
            Effect::Scanlines(a) => {
                let (k, s) = (g(&a.amount), 4.0 * px);
                fx::map(p, |_, y, c| c.map(|v| v * (1.0 - k * 0.45 * (0.5 + 0.5 * (y as f32 / s * std::f32::consts::TAU).sin()))));
            }
            Effect::Duotone(a) => {
                let (d, l, m) = (cx.col(&a.dark), cx.col(&a.light), g(&a.mix));
                fx::map(p, |_, _, c| {
                    let k = fx::luma(c);
                    std::array::from_fn(|i| c[i] + (d[i] + (l[i] - d[i]) * k - c[i]) * m)
                });
            }
            Effect::Bloom(a) => fx::bloom(p, g(&a.amount), px),
            Effect::Rough(a) => {
                let (am, f, s) = (g(&a.amount) as f64 * 3.0 * px as f64, (c.t * 8.0).floor() as u64, 14.0 * px as f64);
                fx::displace(p, |x, y, _| ((x as f64 + vf_core::noise1(f, y as f64 / s + (x as f64 / s).floor() * 0.7) * am) as f32, (y as f64 + vf_core::noise1(f + 9, x as f64 / s) * am) as f32));
            }
            Effect::Sharpen(a) => fx::sharpen(p, g(&a.amount)),
            Effect::Letterbox(a) => {
                let (w, h) = (p.width() as f32, p.height() as f32);
                let r = g(&a.amount).max(0.2);
                let bar = if w / h < r { (h - w / r) / 2.0 } else { 0.0 };
                let side = if w / h > r { (w - h * r) / 2.0 } else { 0.0 };
                let blk = PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap();
                for (i, q) in p.pixels_mut().iter_mut().enumerate() {
                    let (x, y) = ((i % w as usize) as f32, (i / w as usize) as f32);
                    if y < bar || y >= h - bar || x < side || x >= w - side {
                        *q = blk;
                    }
                }
            }
            Effect::Shine(a) => {
                let (w, h) = (p.width() as f32, p.height() as f32);
                let b = b.map(|b| {
                    let q = [[0.0, 0.0], [b.w, 0.0], [b.w, b.h], [0.0, b.h]].map(|q| geom::map_pt(&b.tf, q)[0]);
                    (q.iter().copied().fold(f32::MAX, f32::min), q.iter().copied().fold(f32::MIN, f32::max))
                });
                let (l, r) = b.unwrap_or((0.0, w));
                let (at, wd, st, sk) = (g(&a.at), a.width as f32 * (r - l), a.strength as f32, a.angle.to_radians().tan() as f32);
                let cxp = l - wd * 2.0 + (r - l + wd * 4.0) * at;
                fx::map(p, |x, y, c| {
                    let d = (x as f32 + (y as f32 - h / 2.0) * sk - cxp) / wd.max(1.0);
                    let k = (-d * d * 2.0).exp() * st;
                    c.map(|v| v + (1.0 - v) * k)
                });
            }
            Effect::LightLeak(a) => {
                let (w, h, k, t) = (p.width() as f32, p.height() as f32, g(&a.amount), c.t as f32);
                fx::map(p, |x, y, c| {
                    let (u, v) = (x as f32 / w, y as f32 / h);
                    let d = ((u - 0.95 - 0.12 * (t * 0.5).sin()).powi(2) * 2.0 + (v - 0.25 - 0.3 * (t * 0.31).cos()).powi(2)) * 3.5;
                    let l = (-d * 3.0).exp() * k;
                    let q = [1.0, 0.45 + 0.2 * (t + v * 3.0).sin(), 0.15];
                    std::array::from_fn(|i| 1.0 - (1.0 - c[i]) * (1.0 - l * q[i]).max(0.0))
                });
            }
            Effect::StepTime(_) => {}
        }
    }
}
