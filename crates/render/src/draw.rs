//! Drawing for text, shapes, images and small built-in layer types.
use crate::{character, data, effects, geom, geom::*, gpu, math, pattern, sim, text, Bx, Cx};
use anyhow::{Context, Result};
use std::sync::Arc;
use tiny_skia::{Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint as SkPaint, Path, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke as SkStroke, StrokeDash, Transform};
use vf_core::{anim::Rgba, library, *};

pub fn color(c: Rgba, a: f32) -> Color {
    let q = |v: f32| v.clamp(0.0, 1.0);
    Color::from_rgba(q(c[0]), q(c[1]), q(c[2]), q(c[3] * a)).unwrap()
}
pub fn solid(c: Rgba, a: f32) -> SkPaint<'static> {
    let mut p = SkPaint { anti_alias: true, ..Default::default() };
    p.set_color(color(c, a));
    p
}

/// Builds a paint for a box at the local origin.
pub fn paint(pt: &Paint, cx: &Cx, b: [f32; 4], a: f32) -> SkPaint<'static> {
    let g = match pt {
        Paint::Solid(c) => return solid(cx.col(c), a),
        Paint::Gradient(g) => g,
    };
    let n = g.colors.len();
    if n == 0 {
        return solid([0.0; 4], 0.0);
    }
    let stops: Vec<GradientStop> = g.colors.iter().enumerate().map(|(i, c)| GradientStop::new(g.stops.get(i).map(|v| *v as f32).unwrap_or(i as f32 / (n - 1).max(1) as f32), color(cx.col(c), a))).collect();
    let (mx, my, hw, hh) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0, (b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0);
    let sh = match g.kind {
        GradientKind::Linear => {
            let (s, c) = (g.angle.get(&cx.c) as f32).to_radians().sin_cos();
            let l = (c * hw).abs() + (s * hh).abs();
            LinearGradient::new(Point::from_xy(mx - c * l, my - s * l), Point::from_xy(mx + c * l, my + s * l), stops, SpreadMode::Pad, Transform::identity())
        }
        GradientKind::Radial => RadialGradient::new(Point::from_xy(mx, my), 0.0, Point::from_xy(mx, my), hw.hypot(hh).max(0.1), stops, SpreadMode::Pad, Transform::identity()),
    };
    SkPaint { shader: sh.unwrap_or(Shader::SolidColor(color(cx.col(&g.colors[0]), a))), anti_alias: true, ..Default::default() }
}

/// Representative colour of a paint, for contrast checks.
pub fn flat(pt: &Paint, cx: &Cx) -> Rgba {
    match pt {
        Paint::Solid(c) => cx.col(c),
        Paint::Gradient(g) => {
            let n = g.colors.len().max(1) as f32;
            g.colors.iter().map(|c| cx.col(c)).fold([0.0; 4], |s, c| std::array::from_fn(|i| s[i] + c[i] / n))
        }
    }
}

pub fn fill_canvas(cv: &mut Pixmap, pt: &Paint, cx: &Cx) {
    let (w, h) = (cx.c.w as f32, cx.c.h as f32);
    let p = paint(pt, cx, [0.0, 0.0, w, h], 1.0);
    if let Some(r) = Rect::from_xywh(-1.0, -1.0, w + 2.0, h + 2.0) {
        cv.fill_rect(r, &p, cx.tf, None);
    }
}

pub fn fill(cv: &mut Pixmap, p: &Path, pt: &SkPaint, tf: Transform) {
    cv.fill_path(p, pt, FillRule::Winding, tf, None);
}
pub fn line(cv: &mut Pixmap, p: &Path, pt: &SkPaint, w: f32, tf: Transform) {
    if w > 0.0 {
        cv.stroke_path(p, pt, &SkStroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }, tf, None);
    }
}
pub fn poly(cv: &mut Pixmap, p: &[Pt], closed: bool, c: Rgba, a: f32, w: f32, tf: Transform) {
    if let Some(p) = build(&[(p.to_vec(), closed)]) {
        line(cv, &p, &solid(c, a), w, tf);
    }
}
pub fn circle(cv: &mut Pixmap, x: f32, y: f32, r: f32, pt: &SkPaint, tf: Transform) {
    if let Some(p) = (r > 0.0).then(|| PathBuilder::from_circle(x, y, r)).flatten() {
        fill(cv, &p, pt, tf);
    }
}
pub fn rect(cv: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, pt: &SkPaint, tf: Transform) {
    if let Some(p) = (w > 0.0 && h > 0.0).then(|| round_rect(x, y, w, h, r)).flatten() {
        fill(cv, &p, pt, tf);
    }
}

pub struct Label<'a> {
    pub text: &'a str,
    pub font: &'a str,
    pub weight: u16,
    pub size: f32,
    /// -1, 0 or 1: which side of the text sits on x.
    pub align: f32,
    pub color: Rgba,
    pub alpha: f32,
}
/// Draws one line of text, vertically centred on y. Returns its width.
pub fn label(cv: &mut Pixmap, cx: &Cx, l: &Label, x: f32, y: f32, tf: Transform) -> f32 {
    if l.text.is_empty() || l.size <= 0.0 {
        return 0.0;
    }
    let lay = text::layout(&text::Key { text: l.text.into(), font: cx.r.project.font(l.font).into(), weight: l.weight, italic: false, wrap: None, line: 1150, align: 0, tabular: true, raw: true });
    let k = l.size / text::EM;
    let w = lay.width * k;
    if l.alpha <= 0.0 {
        return w;
    }
    let t = tf.pre_translate(x - w * (l.align + 1.0) / 2.0, y - lay.height * k / 2.0).pre_scale(k, k);
    let p = solid(l.color, l.alpha);
    for g in &lay.glyphs {
        if let Some(o) = text::outline(g.font, g.id) {
            fill(cv, &o, &p, t.pre_translate(g.x, g.y));
        }
    }
    Cx { alpha: l.alpha, ..*cx }.mark("text", &t, [0.0, 0.0, lay.width, lay.height], l.text, l.color, text::EM, vec![]);
    w
}

/// Formats a number: "0", "0.0", "0,0", "0%", "$0,0", "0a" (1.2M).
pub fn number(v: f64, f: &str) -> String {
    let (pre, rest) = f.split_at(f.find('0').unwrap_or(0));
    let end = rest.rfind('0').map(|i| i + 1).unwrap_or(0);
    let (core, mut suf) = (&rest[..end], rest[end..].to_string());
    let mut dec = core.split_once('.').map(|x| x.1.len()).unwrap_or(0);
    let mut v = v;
    if let Some(s) = suf.strip_prefix('a') {
        let (d, u) = if v.abs() >= 1e12 { (1e12, "T") } else if v.abs() >= 1e9 { (1e9, "B") } else if v.abs() >= 1e6 { (1e6, "M") } else if v.abs() >= 1e3 { (1e3, "K") } else { (1.0, "") };
        v /= d;
        if dec == 0 && v.abs() < 100.0 && !u.is_empty() {
            dec = 1;
        }
        suf = format!("{u}{s}");
    }
    let mut s = format!("{:.*}", dec, v.abs());
    if core.contains(',') || (v.abs() >= 10000.0 && !f.ends_with("raw")) && core.contains(',') {
        let i = s.find('.').unwrap_or(s.len());
        let mut j = i as isize - 3;
        while j > 0 {
            s.insert(j as usize, ',');
            j -= 3;
        }
    }
    let neg = v < 0.0 && s.chars().any(|c| ('1'..='9').contains(&c));
    format!("{}{pre}{s}{suf}", if neg { "−" } else { "" })
}

/// Draws a layer and returns its local box.
pub fn kind(cv: &mut Pixmap, l: &Layer, cx: &Cx, trim: f64) -> Result<Bx> {
    let c = &cx.c;
    let an = l.common.anchor;
    let place = |w: f32, h: f32| Bx { tf: cx.tf.pre_translate(-(an[0] as f32) * w, -(an[1] as f32) * h), w, h };
    let full = place(c.w as f32, c.h as f32);
    let sub = |b: Bx| Cx { tf: b.tf, ..*cx };
    let boxed = |w: &Num, h: &Num| place(w.rel(c, c.w) as f32, h.rel(c, c.h) as f32);
    let opt = |w: &Option<Num>, h: &Option<Num>| place(w.as_ref().map(|v| v.rel(c, c.w)).unwrap_or(c.w) as f32, h.as_ref().map(|v| v.rel(c, c.h)).unwrap_or(c.h) as f32);
    Ok(match &l.kind {
        Kind::Text(t) => text_layer(cv, l, t, cx, trim),
        Kind::Shape(s) => shape(cv, l, s, cx, trim),
        Kind::Image(i) => {
            let src = image(cx, &i.src)?;
            media(cv, &src, cx, an, &i.width, &i.height, i.fit, i.radius.rel(c, 100.0) as f32, [&i.zoom, &i.focus_x, &i.focus_y])
        }
        Kind::Video(v) => {
            let src = cx.r.env.baked(l, c.t - l.common.start).with_context(|| format!("no decoded frames for {}", v.src))?;
            media(cv, &src, cx, an, &v.width, &v.height, v.fit, v.radius.rel(c, 100.0) as f32, [&v.zoom, &v.focus_x, &v.focus_y])
        }
        Kind::Web(_) | Kind::Blender(_) | Kind::Command(_) => {
            let src = cx.r.env.baked(l, c.t - l.common.start).with_context(|| format!("no rendered frames from the {} engine", l.kind.name()))?;
            let one = Num::Const(1.0);
            let mid = Num::Const(0.5);
            let (w, h) = if let Kind::Web(w) = &l.kind { (w.width.map(Num::Const), w.height.map(Num::Const)) } else { (None, None) };
            media(cv, &src, cx, an, &w, &h, Fit::Cover, 0.0, [&one, &mid, &mid])
        }
        Kind::Generated(g) => match (cx.r.env.baked(l, c.t - l.common.start), &g.fallback) {
            (Some(src), _) => {
                let (one, mid) = (Num::Const(1.0), Num::Const(0.5));
                media(cv, &src, cx, an, &g.width, &g.height, g.fit, 0.0, [&one, &mid, &mid])
            }
            (None, Some(f)) => {
                cx.r.layer(cv, f, &sub(full))?;
                full
            }
            _ => anyhow::bail!("no generative provider is configured and the layer has no fallback"),
        },
        Kind::Group(g) => {
            let n = g.repeat.unwrap_or(1).min(2000);
            let dur = l.common.end.unwrap_or(c.dur) - l.common.start;
            // Children start their own clock when the group appears.
            let run = |cv: &mut Pixmap| -> Result<()> {
                for i in 0..n {
                    let ci = if g.repeat.is_some() { Ctx { i: i as f64, n: n as f64, seed: c.seed.wrapping_add(i as u64 * 7919), ..*c } } else { *c };
                    let ci = Ctx { dur, ..ci.at(c.t - l.common.start - i as f64 * g.repeat_delay) };
                    if ci.t < 0.0 {
                        continue;
                    }
                    for ch in &g.layers {
                        cx.r.layer(cv, ch, &Cx { c: ci, tf: full.tf, ..*cx })?;
                    }
                }
                Ok(())
            };
            match g.clip {
                Some([w, h]) => {
                    let mut o = effects::new(cv.width(), cv.height());
                    run(&mut o)?;
                    let b = place(w as f32, h as f32);
                    let mut mk = tiny_skia::Mask::new(cv.width(), cv.height()).context("mask")?;
                    if let Some(p) = round_rect(0.0, 0.0, w as f32, h as f32, 0.0) {
                        mk.fill_path(&p, FillRule::Winding, true, b.tf);
                    }
                    o.apply_mask(&mk);
                    cv.draw_pixmap(0, 0, o.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                    b
                }
                None => {
                    run(cv)?;
                    full
                }
            }
        }
        Kind::Component(_) => anyhow::bail!("component was not expanded"),
        Kind::Chart(k) => {
            let b = boxed(&k.width, &k.height);
            data::chart(cv, k, &sub(b), b.w, b.h)?;
            b
        }
        Kind::Map(k) => {
            let b = boxed(&k.width, &k.height);
            data::map(cv, k, &sub(b), b.w, b.h)?;
            b
        }
        Kind::Network(k) => {
            let b = boxed(&k.width, &k.height);
            data::network(cv, k, &sub(b), b.w, b.h);
            b
        }
        Kind::Plot(k) => {
            let b = boxed(&k.width, &k.height);
            math::plot(cv, k, &sub(b), b.w, b.h);
            b
        }
        Kind::Math(m) => math::formula(cv, m, cx, an),
        Kind::Character(k) => character::draw(cv, l, k, cx)?,
        Kind::Particles(k) => {
            pattern::particles(cv, k, &sub(full));
            full
        }
        Kind::Backdrop(k) => {
            let b = opt(&k.width, &k.height);
            pattern::backdrop(cv, k, &sub(b), b.w, b.h);
            b
        }
        Kind::Waveform(k) => {
            let b = boxed(&k.width, &k.height);
            waveform(cv, k, &sub(b), b.w, b.h);
            b
        }
        Kind::PixelArt(k) => pixel_art(cv, k, cx, an),
        Kind::Iso(k) => {
            iso(cv, k, &sub(full));
            full
        }
        Kind::Code(k) => code(cv, k, cx, an),
        Kind::Physics(k) => {
            sim::physics(cv, l, k, &sub(full));
            full
        }
        Kind::Cloth(k) => {
            let b = place(k.width as f32, k.height as f32);
            sim::cloth(cv, l, k, &sub(b));
            b
        }
        Kind::World(k) => {
            let img = gpu::world(cx, l, k, cv.width(), cv.height())?;
            blit(cv, &img, full, c);
            full
        }
        Kind::Shader(k) => {
            let b = opt(&k.width, &k.height);
            let s = cx.px();
            let img = gpu::shader(cx, k, (b.w * s) as u32, (b.h * s) as u32)?;
            let t = b.tf.pre_scale(b.w / img.width() as f32, b.h / img.height() as f32);
            cv.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, opacity: cx.alpha, ..Default::default() }, t, None);
            b
        }
    })
}

fn blit(cv: &mut Pixmap, img: &Pixmap, b: Bx, c: &Ctx) {
    let t = b.tf.pre_scale(c.w as f32 / img.width() as f32, c.h as f32 / img.height() as f32);
    let near = (t.sx - 1.0).abs() < 1e-3 && (t.sy - 1.0).abs() < 1e-3 && t.kx.abs() < 1e-4 && t.tx.abs() < 0.01 && t.ty.abs() < 0.01;
    let t = if near { Transform::identity() } else { t };
    cv.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint { quality: if near { FilterQuality::Nearest } else { FilterQuality::Bilinear }, ..Default::default() }, t, None);
}

fn order(i: usize, n: usize, o: Order, seed: u64) -> f64 {
    match o {
        Order::Forward => i as f64,
        Order::Reverse => (n - 1 - i) as f64,
        Order::Center => (i as f64 - (n - 1) as f64 / 2.0).abs(),
        Order::Random => {
            let me = rand01(seed, i as u64, 5);
            (0..n).filter(|j| rand01(seed, *j as u64, 5) < me).count() as f64
        }
    }
}

fn text_layer(cv: &mut Pixmap, l: &Layer, t: &Text, cx: &Cx, trim: f64) -> Bx {
    let c = &cx.c;
    let mut size = t.size.rel(c, c.h).max(0.0) as f32;
    let mut s = t.text.clone();
    if let Some(v) = &t.value {
        let f = format!("0,0{}", if t.decimals > 0 { format!(".{}", "0".repeat(t.decimals)) } else { String::new() });
        s = s.replacen('#', &number(v.get(c), &f), 1);
    }
    if t.uppercase {
        // Keep colour names in markup untouched.
        let sp = text::spans(&s);
        s = sp.iter().map(|x| {
            let u = x.text.to_uppercase();
            match (&x.color, x.bold) {
                (Some(c), true) => format!("{{b,{c}|{u}}}"),
                (Some(c), false) => format!("{{{c}|{u}}}"),
                (None, true) => format!("{{b|{u}}}"),
                _ => u,
            }
        }).collect();
    }
    let track = t.tracking.get(c) as f32 * text::EM;
    if let Some(w) = &t.width {
        // A word wider than its column makes the text smaller; it is never broken in two.
        let words: String = text::spans(&s).iter().map(|x| x.text.as_str()).collect::<String>().split_whitespace().filter(|w| w.chars().all(|c| (c as u32) < 0x600)).collect::<Vec<_>>().join("\n");
        let one = text::layout(&text::Key { text: words, font: cx.r.project.font(&t.font).into(), weight: t.weight, italic: t.italic, wrap: None, line: 1000, align: -1, tabular: false, raw: true });
        let most = one.lines.iter().map(|l| l[1]).fold(0.0, f32::max) * 1.01 * size / text::EM;
        size *= (w.rel(c, c.w) as f32 / most.max(1.0)).clamp(0.3, 1.0);
    }
    let al = match t.align { Align::Left => -1, Align::Center => 0, Align::Right => 1 };
    let set = |size: f32| {
        let wrap = t.width.as_ref().map(|w| (w.rel(c, c.w) as f32 / (size / text::EM).max(1e-4)) as i32);
        text::layout(&text::Key { text: s.clone(), font: cx.r.project.font(&t.font).into(), weight: t.weight, italic: t.italic, wrap, line: (t.line_height * 1000.0) as i32, align: al, tabular: t.value.is_some(), raw: false })
    };
    let mut lay = set(size);
    if let (Some(m), Some(_)) = (t.max_lines, &t.width) {
        // Stops at a quarter of the size, because smaller text cannot be read anyway.
        for _ in 0..27 {
            if lay.lines.len() <= m.max(1) { break }
            size *= 0.95;
            lay = set(size);
        }
    }
    let k = size / text::EM;
    let sp = text::spans(&s);
    // Letter spacing is applied after layout so it can animate without rewrapping.
    let mut per_line = vec![0usize; lay.lines.len()];
    let at: Vec<usize> = lay.glyphs.iter().map(|g| { per_line[g.line] += 1; per_line[g.line] - 1 }).collect();
    let extra = |line: usize| per_line[line].saturating_sub(1) as f32 * track;
    let wide = (0..lay.lines.len()).map(|i| lay.lines[i][1] + extra(i)).fold(0.0, f32::max);
    let gx = |i: usize| {
        let g = &lay.glyphs[i];
        let ln = lay.lines[g.line];
        g.x - ln[0] + at[i] as f32 * track + (wide - ln[1] - extra(g.line)) * (al as f32 + 1.0) / 2.0
    };
    let (w, h) = (wide * k, lay.height * k);
    let bx = Bx { tf: cx.tf.pre_translate(-(l.common.anchor[0] as f32) * w, -(l.common.anchor[1] as f32) * h), w, h };
    if let Some(p) = t.plate.as_ref().filter(|_| w > 0.0) {
        let b = [-p.pad_x as f32, -p.pad_y as f32, w + p.pad_x as f32, h + p.pad_y as f32];
        rect(cv, b[0], b[1], b[2] - b[0], b[3] - b[1], p.radius as f32, &paint(&p.color, cx, b, cx.alpha), bx.tf);
    }
    let tf = bx.tf.pre_scale(k, k);
    let shown = t.typed.as_ref().map(|v| (v.get(c).clamp(0.0, 1.0) * lay.chars as f64 + 1e-6).floor() as usize).unwrap_or(usize::MAX);
    let em = size as f64 / 96.0;
    let base = paint(&t.color, cx, [0.0, 0.0, wide, lay.height], cx.alpha);
    let end = l.common.end.unwrap_or(c.dur);
    let mo = |m: &Option<Motion>| -> Option<(Motion, Unit)> {
        let m = m.as_ref()?;
        let by = m.by.or_else(|| match library::presets().get(&m.preset)?.by.as_deref()? { "char" => Some(Unit::Char), "word" => Some(Unit::Word), _ => Some(Unit::Line) })?;
        Some((m.clone(), by))
    };
    let (mi, mu) = (mo(&l.common.r#in), mo(&l.common.out));
    let count = |u: Unit| match u { Unit::Char => lay.chars, Unit::Word => lay.words, Unit::Line => lay.lines.len() }.max(1);
    let pose = |g: &text::Glyph| -> library::Pose {
        let mut p = library::Pose::default();
        let idx = |u: Unit| match u { Unit::Char => g.ch, Unit::Word => g.word.min(lay.words.max(1) - 1), Unit::Line => g.line };
        if let Some((m, u)) = &mi {
            let d = order(idx(*u), count(*u), m.order, c.seed) * m.stagger;
            let f = (c.t - l.common.start - m.delay - d) / m.duration.max(1e-6);
            if f < 1.0 { p.motion(m, f); }
        }
        if let Some((m, u)) = &mu {
            let n = count(*u);
            let d = (order(0, n, Order::Reverse, 0) - order(idx(*u), n, m.order, c.seed)) * m.stagger;
            let f = (end - m.delay - d - c.t) / m.duration.max(1e-6);
            if f < 1.0 { p.motion(m, f); }
        }
        p
    };
    // Pivot of each animated unit.
    let unit = mi.as_ref().map(|m| m.1).or(mu.as_ref().map(|m| m.1));
    let mut pivots: std::collections::HashMap<usize, [f32; 3]> = Default::default();
    let key = |g: &text::Glyph| match unit { Some(Unit::Char) => g.ch, Some(Unit::Word) => g.word, _ => g.line };
    if unit.is_some() {
        for (i, g) in lay.glyphs.iter().enumerate().filter(|(_, g)| !g.space) {
            let x = gx(i);
            let e = pivots.entry(key(g)).or_insert([x, x + g.w, g.y - text::EM * 0.35]);
            e[0] = e[0].min(x);
            e[1] = e[1].max(x + g.w);
        }
    }
    let boil = t.sketch.as_ref().map(|s| (s, (c.t * s.boil).floor() as u64));
    let mut drawn: Option<[f32; 4]> = None;
    let mut caret = (gx_or(&lay, 0, &gx), 0usize);
    let mut min_op = 1f32;
    for (i, g) in lay.glyphs.iter().enumerate() {
        if i >= shown {
            break;
        }
        caret = (gx(i) + g.w, g.line);
        if g.space {
            continue;
        }
        let Some(o) = text::outline(g.font, g.id) else { continue };
        let mut gt = tf;
        let mut a = 1.0;
        let mut blur = 0.0;
        let mut utrim = trim;
        if let Some(pv) = pivots.get(&key(g)) {
            let p = pose(g);
            a = p.opacity.clamp(0.0, 1.0) as f32;
            blur = p.blur as f32 * em as f32 * 0.5;
            utrim *= p.trim;
            // Clip channels act as fades when text animates by unit.
            a *= ((p.clip[2] - p.clip[0]) * (p.clip[3] - p.clip[1])).clamp(0.0, 1.0) as f32;
            let (px, py) = ((pv[0] + pv[1]) / 2.0, pv[2]);
            gt = tf
                .pre_translate(px + (p.x * em) as f32 / k, py + (p.y * em) as f32 / k)
                .pre_concat(Transform::from_rotate(p.rotation as f32))
                .pre_concat(Transform::from_skew(p.skew.to_radians().tan() as f32, 0.0))
                .pre_scale(p.sx as f32, p.sy as f32)
                .pre_translate(-px, -py);
        }
        min_op = min_op.min(a);
        if a <= 0.003 {
            continue;
        }
        let x = gx(i);
        let gt = gt.pre_translate(x, g.y);
        let e = drawn.get_or_insert([x, g.y - text::EM * 0.8, x + g.w, g.y + text::EM * 0.2]);
        *e = [e[0].min(x), e[1].min(g.y - text::EM * 0.8), e[2].max(x + g.w), e[3].max(g.y + text::EM * 0.2)];
        let mut pt = match sp.get(g.span).and_then(|s| s.color.as_ref()) {
            Some(n) => solid(cx.name(n), cx.alpha * a),
            None => {
                let mut p = base.clone();
                if a < 1.0 { p.shader.apply_opacity(a); }
                // Gradients span the whole text, not each glyph.
                p.shader.transform(Transform::from_translate(-x, -g.y));
                p
            }
        };
        let o: Arc<Path> = match boil {
            Some((s, f)) => build(&rough(&flatten(&o), s.amount as f32 / k, 1.0 / k.clamp(0.4, 3.0), i as u64, f)).map(Arc::new).unwrap_or(o),
            None => o,
        };
        if utrim < 1.0 {
            // Write-on: outline first, then the fill arrives.
            if let Some(p) = build(&geom::trim(&flatten(&o), 0.0, utrim as f32)) {
                line(cv, &p, &pt, 2.2 / k.max(0.2), gt);
            }
            pt.shader.apply_opacity(((utrim - 0.6) / 0.4).clamp(0.0, 1.0) as f32);
        }
        if blur > 0.4 {
            soft_glyph(cv, &o, &pt, gt, blur * cx.q.scale);
        } else {
            if let Some(s) = &t.stroke {
                cv.stroke_path(&o, &solid(cx.col(&s.color), cx.alpha * a), &SkStroke { width: s.width.get(c) as f32 / k * 2.0, line_join: LineJoin::Round, ..Default::default() }, gt, None);
            }
            fill(cv, &o, &pt, gt);
        }
    }
    if t.caret && (c.t * 2.0).fract() < 0.55 {
        let ln = caret.1.min(lay.lines.len().saturating_sub(1));
        let y = lay.lines.get(ln).map(|l| l[2]).unwrap_or(0.0);
        rect(cv, caret.0 + 6.0, y + lay.line_height * 0.14, 7.0, lay.line_height * 0.72, 0.0, &base, tf);
    }
    if let Some(b) = drawn {
        let plain: String = sp.iter().map(|s| s.text.as_str()).collect();
        let part = min_op < 0.99 || shown < lay.chars;
        Cx { moving: cx.moving || part, ..*cx }.mark("text", &tf, b, &plain, flat(&t.color, cx), text::EM, vec![]);
    }
    bx
}
fn gx_or(l: &text::Layout, i: usize, f: &dyn Fn(usize) -> f32) -> f32 {
    if l.glyphs.is_empty() { 0.0 } else { f(i) }
}

/// Draws one glyph blurred, using only a small temporary image.
fn soft_glyph(cv: &mut Pixmap, o: &Path, pt: &SkPaint, tf: Transform, r: f32) {
    let Some(b) = o.bounds().transform(tf) else { return };
    let pad = (r * 2.5).ceil() + 2.0;
    let (x, y) = ((b.left() - pad).floor(), (b.top() - pad).floor());
    let (w, h) = ((b.width() + pad * 2.0).ceil(), (b.height() + pad * 2.0).ceil());
    if w > 4000.0 || h > 4000.0 || x > cv.width() as f32 || y > cv.height() as f32 || x + w < 0.0 || y + h < 0.0 {
        return;
    }
    let mut p = effects::new(w as u32, h as u32);
    fill(&mut p, o, pt, tf.post_translate(-x, -y));
    effects::blur(&mut p, r);
    cv.draw_pixmap(x as i32, y as i32, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// Unit shape outlines centred on the origin.
fn outline(s: &ShapeLayer, c: &Ctx, w: f32, h: f32) -> Vec<Poly> {
    let (a, b) = (w / 2.0, h / 2.0);
    let ring = |n: usize, f: &dyn Fn(usize) -> f32| -> Vec<Pt> {
        (0..n).map(|i| { let (s, c) = (i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin_cos(); [c * a * f(i), s * b * f(i)] }).collect()
    };
    let inner = s.inner.get(c) as f32;
    let pts = |s: &ShapeLayer| -> Vec<Pt> { s.points.iter().map(|p| [p[0].rel(c, c.w) as f32, p[1].rel(c, c.h) as f32]).collect() };
    let one = |p: Vec<Pt>, cl: bool| if p.len() > 1 { vec![(p, cl)] } else { vec![] };
    let n = s.sides.clamp(2, 200) as usize;
    match s.shape {
        ShapeKind::Rect => round_rect(-a, -b, w, h, s.radius.rel(c, w.min(h) as f64) as f32).map(|p| flatten(&p)).unwrap_or_default(),
        ShapeKind::Ellipse => one(ring(96, &|_| 1.0), true),
        ShapeKind::Polygon => one(ring(n.max(3), &|_| 1.0), true),
        ShapeKind::Star => one(ring(n * 2, &|i| if i % 2 == 0 { 1.0 } else { inner }), true),
        ShapeKind::Gear => one(ring(n * 4, &|i| if i % 4 < 2 { 1.0 } else { 0.55 + inner * 0.5 }), true),
        ShapeKind::Ring => {
            let mut i = ring(96, &|_| inner);
            i.reverse();
            vec![(ring(96, &|_| 1.0), true), (i, true)]
        }
        ShapeKind::Arc | ShapeKind::Pie => {
            let (st, sw) = (s.start_angle.get(c) as f32 - 90.0, s.sweep.get(c) as f32);
            let m = ((sw.abs() / 3.0) as usize).max(2);
            let mut p: Vec<Pt> = (0..=m).map(|i| { let (s, c) = (st + sw * i as f32 / m as f32).to_radians().sin_cos(); [c * a, s * b] }).collect();
            if s.shape == ShapeKind::Pie {
                p.push([0.0, 0.0]);
            }
            one(p, s.shape == ShapeKind::Pie)
        }
        ShapeKind::Line | ShapeKind::Polyline | ShapeKind::Arrow => one(if s.points.is_empty() { vec![[-a, 0.0], [a, 0.0]] } else { pts(s) }, false),
        ShapeKind::Curve => one(spline(&pts(s), false), false),
        ShapeKind::Path => s.d.as_deref().and_then(svg_path).and_then(|p| if s.raw { Some(p) } else { centre(p) }).map(|p| flatten(&p)).unwrap_or_default(),
        ShapeKind::Heart => one((0..100).map(|i| { let t = i as f32 / 100.0 * std::f32::consts::TAU; [16.0 * t.sin().powi(3) / 16.0 * a, -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()) / 16.0 * b] }).collect(), true),
        ShapeKind::Cross => vec![(vec![[-a, -b], [a, b]], false), (vec![[a, -b], [-a, b]], false)],
        ShapeKind::Check => one(vec![[-a, 0.05 * h], [-a * 0.25, b], [a, -b]], false),
        ShapeKind::Bubble => {
            let mut p = round_rect(-a, -b, w, h * 0.82, s.radius.get(c).max(24.0) as f32).map(|p| flatten(&p)).unwrap_or_default();
            p.push((vec![[-a * 0.45, b * 0.6], [-a * 0.6, b], [-a * 0.12, b * 0.6]], true));
            p
        }
    }
}

fn shape(cv: &mut Pixmap, l: &Layer, s: &ShapeLayer, cx: &Cx, trim: f64) -> Bx {
    let c = &cx.c;
    let open = matches!(s.shape, ShapeKind::Line | ShapeKind::Polyline | ShapeKind::Curve | ShapeKind::Arrow);
    let raw = s.shape == ShapeKind::Path && s.raw;
    let (w, h) = (s.width.rel(c, c.w) as f32, s.height.rel(c, c.h) as f32);
    let mut p = outline(s, c, w, h);
    if let (Some(d), Some(m)) = (&s.morph_to, &s.morph) {
        if let Some(b) = svg_path(d).and_then(|p| if raw { Some(p) } else { centre(p) }) {
            p = morph(&p, &flatten(&b), m.get(c) as f32);
        }
    }
    let ext = p.iter().flat_map(|x| &x.0).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
    if p.is_empty() {
        return Bx { tf: cx.tf, w: 0.0, h: 0.0 };
    }
    // Lines and raw paths keep their own coordinates; closed shapes follow the anchor.
    let b = if open || raw {
        Bx { tf: cx.tf.pre_translate(ext[0], ext[1]), w: ext[2] - ext[0], h: ext[3] - ext[1] }
    } else {
        let (bw, bh) = (ext[2] - ext[0], ext[3] - ext[1]);
        let (bw, bh) = if s.shape == ShapeKind::Path { (bw, bh) } else { (w, h) };
        Bx { tf: cx.tf.pre_translate(-(l.common.anchor[0] as f32) * bw, -(l.common.anchor[1] as f32) * bh), w: bw, h: bh }
    };
    let tf = if open || raw { cx.tf } else { b.tf.pre_translate(b.w / 2.0, b.h / 2.0) };
    if let Some(f) = &s.fill {
        let a = cx.alpha * if trim < 1.0 { ((trim - 0.55) / 0.45).clamp(0.0, 1.0) as f32 } else { 1.0 };
        let q = match &s.sketch { Some(k) => rough(&p, k.amount as f32, 1.0, c.seed, (c.t * k.boil).floor() as u64), None => p.clone() };
        if let Some(path) = build(&q) {
            fill(cv, &path, &paint(f, cx, ext, a), tf);
        }
    }
    if let Some(st) = &s.stroke {
        let g = |n: &Option<Num>, d: f64| n.as_ref().map(|v| v.get(c)).unwrap_or(d) as f32;
        let te = g(&st.trim_end, 1.0) * trim as f32;
        let q = geom::trim(&p, g(&st.trim_start, 0.0), te);
        let wd = st.width.get(c) as f32;
        let pt = solid(cx.col(&st.color), cx.alpha);
        let sk = SkStroke {
            width: wd,
            line_cap: match st.cap { Cap::Round => LineCap::Round, Cap::Butt => LineCap::Butt, Cap::Square => LineCap::Square },
            line_join: LineJoin::Round,
            dash: (st.dash.len() >= 2 && st.dash.len().is_multiple_of(2)).then(|| StrokeDash::new(st.dash.iter().map(|v| *v as f32).collect(), g(&st.dash_offset, 0.0))).flatten(),
            ..Default::default()
        };
        let passes = s.sketch.as_ref().map(|k| k.passes.clamp(1, 5)).unwrap_or(1);
        for i in 0..passes {
            let q = match &s.sketch { Some(k) => rough(&q, k.amount as f32, 1.0, c.seed ^ (i as u64 + 1) * 977, (c.t * k.boil).floor() as u64), None => q.clone() };
            if let Some(path) = build(&q).filter(|_| wd > 0.0) {
                cv.stroke_path(&path, &pt, &sk, tf, None);
            }
        }
        if s.shape == ShapeKind::Arrow && te > 0.02 {
            if let Some((v, _)) = q.first().filter(|q| q.0.len() > 1) {
                let (tip, d) = along(v, 1.0);
                let z = wd * 3.2 + 8.0;
                let head = vec![[tip[0] + d[0] * z * 0.6, tip[1] + d[1] * z * 0.6], [tip[0] - d[0] * z - d[1] * z * 0.7, tip[1] - d[1] * z + d[0] * z * 0.7], [tip[0] - d[0] * z + d[1] * z * 0.7, tip[1] - d[1] * z - d[0] * z * 0.7]];
                if let Some(p) = build(&[(head, true)]) {
                    fill(cv, &p, &pt, tf);
                }
            }
        }
    }
    let col = s.fill.as_ref().map(|f| flat(f, cx)).or(s.stroke.as_ref().map(|s| cx.col(&s.color))).unwrap_or([0.0; 4]);
    cx.mark("shape", &b.tf, [0.0, 0.0, b.w, b.h], "", col, 0.0, vec![]);
    b
}

/// Loads and caches an image. SVG files are rasterised at the output size.
pub fn image(cx: &Cx, src: &str) -> Result<Arc<Pixmap>> {
    let r = cx.r;
    let path = r.loaded.file(&r.project, src)?;
    let svg = path.extension().is_some_and(|e| e == "svg");
    let key = (path.clone(), if svg { (cx.q.scale * 100.0) as u32 } else { 0 });
    if let Some(p) = r.images.lock().unwrap().get(&key) {
        return Ok(p.clone());
    }
    let bytes = std::fs::read(&path).with_context(|| format!("cannot read image {src}"))?;
    let p = if svg { rasterise(&bytes, r.project.output.height as f32 * cx.q.scale) } else { decode(&bytes) }.with_context(|| format!("image {src}"))?;
    let p = Arc::new(p);
    r.images.lock().unwrap().insert(key, p.clone());
    Ok(p)
}
fn rasterise(b: &[u8], target: f32) -> Result<Pixmap> {
    let t = resvg::usvg::Tree::from_data(b, &Default::default(), &geom::resolvers())?;
    let s = t.size();
    let k = (target / s.height()).clamp(0.05, 16.0).min(4096.0 / s.width().max(s.height()));
    let mut p = effects::new((s.width() * k).ceil() as u32, (s.height() * k).ceil() as u32);
    resvg::render(&t, Transform::from_scale(k, k), &mut p.as_mut());
    Ok(p)
}
/// Decodes PNG, JPEG or WebP into premultiplied pixels.
pub fn decode(b: &[u8]) -> Result<Pixmap> {
    let mut rd = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format()?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(16384);
    lim.max_image_height = Some(16384);
    rd.limits(lim);
    let i = rd.decode()?.into_rgba8();
    let mut p = effects::new(i.width(), i.height());
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(i.as_raw().chunks_exact(4)) {
        let a = s[3] as u32;
        for k in 0..3 {
            d[k] = ((s[k] as u32 * a + 127) / 255) as u8;
        }
        d[3] = s[3];
    }
    Ok(p)
}

#[allow(clippy::too_many_arguments)]
fn media(cv: &mut Pixmap, src: &Pixmap, cx: &Cx, an: [f64; 2], w: &Option<Num>, h: &Option<Num>, fit: Fit, radius: f32, z: [&Num; 3]) -> Bx {
    let c = &cx.c;
    let (iw, ih) = (src.width() as f32, src.height() as f32);
    let (bw, bh) = match (w, h) {
        (Some(w), Some(h)) => (w.rel(c, c.w) as f32, h.rel(c, c.h) as f32),
        (Some(w), None) => { let w = w.rel(c, c.w) as f32; (w, w * ih / iw) }
        (None, Some(h)) => { let h = h.rel(c, c.h) as f32; (h * iw / ih, h) }
        _ => (c.w as f32, c.h as f32),
    };
    let b = Bx { tf: cx.tf.pre_translate(-(an[0] as f32) * bw, -(an[1] as f32) * bh), w: bw, h: bh };
    let (kx, ky) = match fit {
        Fit::Cover => { let k = (bw / iw).max(bh / ih); (k, k) }
        Fit::Contain => { let k = (bw / iw).min(bh / ih); (k, k) }
        Fit::Fill => (bw / iw, bh / ih),
    };
    let zm = z[0].get(c).max(0.01) as f32;
    let (kx, ky) = (kx * zm, ky * zm);
    let off = |f: f32, b: f32, s: f32| (b - s) * if s >= b { f } else { 0.5 };
    let (ox, oy) = (off(z[1].get(c) as f32, bw, iw * kx), off(z[2].get(c) as f32, bh, ih * ky));
    let t = Transform::from_translate(ox, oy).pre_scale(kx, ky);
    let sh = tiny_skia::Pattern::new(src.as_ref(), SpreadMode::Pad, if b.tf.sx * kx > 2.5 { FilterQuality::Bicubic } else { FilterQuality::Bilinear }, cx.alpha, t);
    // Contained images only paint their own area.
    let r = [ox.max(0.0), oy.max(0.0), (ox + iw * kx).min(bw), (oy + ih * ky).min(bh)];
    if let Some(p) = (r[2] > r[0] && r[3] > r[1]).then(|| round_rect(r[0], r[1], r[2] - r[0], r[3] - r[1], radius)).flatten() {
        fill(cv, &p, &SkPaint { shader: sh, anti_alias: true, ..Default::default() }, b.tf);
    }
    cx.mark("image", &b.tf, [0.0, 0.0, bw, bh], "", [0.0; 4], 0.0, vec![]);
    b
}

fn waveform(cv: &mut Pixmap, k: &Waveform, cx: &Cx, w: f32, h: f32) {
    let n = k.bars.clamp(2, 512);
    let gt = cx.c.gt;
    let v = |i: usize| cx.r.env.audio(&k.track, &format!("{i}/{n}"), gt) as f32;
    let pt = paint(&k.color, cx, [0.0, 0.0, w, h], cx.alpha);
    match k.mode {
        WaveMode::Bars | WaveMode::Mirror => {
            let s = w / n as f32;
            for i in 0..n {
                let j = if k.mode == WaveMode::Mirror { ((i as f32 - (n - 1) as f32 / 2.0).abs() * 2.0) as usize } else { i };
                let bh = (v(j.min(n - 1)) * h).max(s * 0.6);
                rect(cv, i as f32 * s + s * 0.18, (h - bh) / 2.0, s * 0.64, bh, s * 0.32, &pt, cx.tf);
            }
        }
        WaveMode::Line => {
            // A trace of recent loudness, newest at the right.
            let p: Vec<Pt> = (0..n * 2).map(|i| { let f = i as f32 / (n * 2 - 1) as f32; let l = cx.r.env.audio(&k.track, "level", gt - (1.0 - f as f64) * 2.0) as f32; [f * w, h / 2.0 + (f * n as f32 * 1.9 + gt as f32 * 9.0).sin() * l * h * 0.5] }).collect();
            if let Some(p) = build(&[(spline(&p, false), false)]) {
                line(cv, &p, &pt, 5.0, cx.tf);
            }
        }
        WaveMode::Circle => {
            let r = k.radius.get(&cx.c) as f32;
            for i in 0..n {
                let j = if i * 2 < n { i * 2 } else { (n - 1 - i) * 2 };
                let (s, c) = (i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin_cos();
                let l = 6.0 + v(j.min(n - 1)) * h * 0.5;
                if let Some(p) = build(&[(vec![[w / 2.0 + c * r, h / 2.0 + s * r], [w / 2.0 + c * (r + l), h / 2.0 + s * (r + l)]], false)]) {
                    line(cv, &p, &pt, r * 3.6 / n as f32, cx.tf);
                }
            }
        }
    }
}

fn pixel_art(cv: &mut Pixmap, k: &PixelArt, cx: &Cx, an: [f64; 2]) -> Bx {
    let s = k.size.get(&cx.c) as f32;
    let Some(f) = (!k.frames.is_empty()).then(|| &k.frames[(cx.c.t.max(0.0) * k.fps) as usize % k.frames.len()]) else { return Bx { tf: cx.tf, w: 0.0, h: 0.0 } };
    let w = f.iter().map(|r| r.chars().count()).max().unwrap_or(0) as f32 * s;
    let h = f.len() as f32 * s;
    let tf = cx.tf.pre_translate(-(an[0] as f32) * w, -(an[1] as f32) * h);
    for (y, row) in f.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if let Some(c) = k.palette.get(&ch.to_string()) {
                if let Some(r) = Rect::from_xywh(x as f32 * s, y as f32 * s, s * 1.02, s * 1.02) {
                    let mut p = solid(cx.name(c), 1.0);
                    p.anti_alias = false;
                    cv.fill_rect(r, &p, tf, None);
                }
            }
        }
    }
    Bx { tf, w, h }
}

pub fn shade(c: Rgba, k: f32) -> Rgba {
    let f = |v: f32| if k < 1.0 { v * k } else { v + (1.0 - v) * (k - 1.0) };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

fn iso(cv: &mut Pixmap, k: &Iso, cx: &Cx) {
    let c = &cx.c;
    let t = k.tile.get(c) as f32;
    let (sn, cs) = (k.turn as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
    let (ox, oy) = (c.w as f32 / 2.0, c.h as f32 / 2.0);
    let pr = |x: f32, y: f32, z: f32| -> Pt {
        let (x, y) = (x * cs - y * sn, x * sn + y * cs);
        [ox + (x - y) * t * 0.866, oy + (x + y) * t * 0.5 - z * t]
    };
    let mut v: Vec<(f32, [f32; 6], &IsoBox)> = k.boxes.iter().map(|b| {
        let g = |n: &Num| n.get(c) as f32;
        let q = [g(&b.x), g(&b.y), g(&b.z), g(&b.w), g(&b.d), g(&b.h)];
        let (mx, my) = (q[0] + q[3] / 2.0, q[1] + q[4] / 2.0);
        ((mx * cs - my * sn) + (mx * sn + my * cs) + q[2] * 0.01, q, b)
    }).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, [x, y, z, w, d, h], b) in v {
        if w <= 0.0 || d <= 0.0 || h <= 0.001 {
            continue;
        }
        let col = cx.col(&b.color);
        let top = [[x, y], [x + w, y], [x + w, y + d], [x, y + d]];
        // Of the four sides, draw the two that face the viewer.
        for i in 0..4 {
            let (p, q) = (top[i], top[(i + 1) % 4]);
            let (nx, ny) = (q[1] - p[1], p[0] - q[0]);
            let (rx, ry) = (nx * cs - ny * sn, nx * sn + ny * cs);
            if rx + ry <= 1e-4 {
                continue;
            }
            let k = if rx > ry { 0.62 } else { 0.8 };
            let quad = vec![pr(p[0], p[1], z), pr(q[0], q[1], z), pr(q[0], q[1], z + h), pr(p[0], p[1], z + h)];
            if let Some(pt) = build(&[(quad, true)]) {
                fill(cv, &pt, &solid(shade(col, k), 1.0), cx.tf);
            }
            if b.windows {
                let len = (q[0] - p[0]).hypot(q[1] - p[1]);
                let (nw, nh) = ((len / 0.34).floor().max(1.0) as usize, (h / 0.42).floor() as usize);
                for a in 0..nw {
                    for e in 0..nh {
                        let lit = rand01(c.seed ^ (x * 91.0 + y * 17.0) as i64 as u64, (a + i * 40) as u64, e as u64);
                        let f = |u: f32, v: f32| { let u = (a as f32 + u) / nw as f32; pr(p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u, z + (e as f32 + v) * 0.42 + 0.06) };
                        if let Some(pt) = build(&[(vec![f(0.25, 0.2), f(0.75, 0.2), f(0.75, 0.75), f(0.25, 0.75)], true)]) {
                            fill(cv, &pt, &solid(if lit > 0.55 { [1.0, 0.87, 0.55, 1.0] } else { shade(col, k * 0.6) }, 1.0), cx.tf);
                        }
                    }
                }
            }
        }
        if let Some(pt) = build(&[(top.iter().map(|p| pr(p[0], p[1], z + h)).collect(), true)]) {
            fill(cv, &pt, &solid(shade(col, 1.12), 1.0), cx.tf);
        }
        if !b.label.is_empty() {
            let p = pr(x + w / 2.0, y + d / 2.0, z + h);
            label(cv, cx, &Label { text: &b.label, font: "body", weight: 600, size: 28.0, align: 0.0, color: cx.name("fg"), alpha: 1.0 }, p[0], p[1] - 34.0, cx.tf);
        }
    }
}

fn code(cv: &mut Pixmap, k: &Code, cx: &Cx, an: [f64; 2]) -> Bx {
    let c = &cx.c;
    let lines: Vec<&str> = k.code.trim_end().lines().collect();
    let (s, lh) = (k.size as f32, k.size as f32 * 1.55);
    let w = k.width.rel(c, c.w) as f32;
    let head = if k.frame { s * 2.2 } else { 0.0 };
    let pad = if k.frame { s * 1.2 } else { 0.0 };
    let h = head + pad * 2.0 + lh * lines.len() as f32;
    let tf = cx.tf.pre_translate(-(an[0] as f32) * w, -(an[1] as f32) * h);
    let cx = &Cx { tf, ..*cx };
    if k.frame {
        rect(cv, 0.0, 0.0, w, h, 16.0, &solid(cx.name("surface"), 1.0), tf);
        for (i, col) in ["#ff5f57", "#febc2e", "#28c840"].iter().enumerate() {
            circle(cv, s * 1.2 + i as f32 * s, s * 1.15, s * 0.27, &solid(cx.name(col), 1.0), tf);
        }
        label(cv, cx, &Label { text: &k.title, font: "mono", weight: 400, size: s * 0.8, align: 0.0, color: cx.name("muted"), alpha: 1.0 }, w / 2.0, s * 1.15, tf);
    }
    let foc = k.focus.iter().rev().find(|f| f[0] <= c.t);
    let total: usize = lines.iter().map(|l| l.chars().count() + 1).sum();
    let mut left = (k.typed.get(c).clamp(0.0, 1.0) * total as f64) as usize;
    let adv = text::layout(&text::Key { text: "0".into(), font: cx.r.project.font("mono").into(), weight: 400, italic: false, wrap: None, line: 1000, align: -1, tabular: false, raw: true }).width * s / text::EM;
    let gutter = if k.numbers { adv * 4.0 } else { 0.0 };
    for (i, l) in lines.iter().enumerate() {
        let y = head + pad + (i as f32 + 0.5) * lh;
        let on = foc.is_none_or(|f| (f[1]..=f[2]).contains(&(i as f64 + 1.0)));
        if foc.is_some() && on {
            rect(cv, 0.0, y - lh / 2.0, w, lh, 0.0, &solid(cx.name("accent"), 0.14), tf);
        }
        let a = if on { 1.0 } else { 0.32 };
        if k.numbers && left > 0 {
            label(cv, &Cx { q: crate::Quality { probe: None, ..cx.q }, ..*cx }, &Label { text: &(i + 1).to_string(), font: "mono", weight: 400, size: s * 0.82, align: 1.0, color: cx.name("muted"), alpha: 0.6 * a }, pad + adv * 2.4, y, tf);
        }
        let mut col = 0usize;
        for (tok, cl) in tokens(l, &k.lang) {
            let n = tok.chars().count();
            let vis: String = tok.chars().take(left.saturating_sub(col)).collect();
            if !vis.trim().is_empty() {
                let lead = vis.chars().take_while(|c| c.is_whitespace()).count();
                label(cv, cx, &Label { text: vis.trim(), font: "mono", weight: 400, size: s, align: -1.0, color: cx.name(cl), alpha: a }, pad + gutter + (col + lead) as f32 * adv, y, tf);
            }
            col += n;
        }
        if left > 0 && left <= col + 1 && left < total && (c.t * 2.0).fract() < 0.6 {
            rect(cv, pad + gutter + left.min(col) as f32 * adv, y - s * 0.6, adv * 0.5, s * 1.2, 0.0, &solid(cx.name("accent"), 1.0), tf);
        }
        left = left.saturating_sub(col + 1);
    }
    Bx { tf, w, h }
}

/// Splits a code line into coloured tokens. Good enough for mainstream languages.
fn tokens(l: &str, lang: &str) -> Vec<(String, &'static str)> {
    const KW: &[&str] = &["fn", "let", "mut", "pub", "struct", "enum", "impl", "use", "mod", "match", "if", "else", "for", "while", "loop", "return", "in", "as", "const", "static", "async", "await", "def", "class", "import", "from", "lambda", "function", "var", "export", "default", "new", "type", "interface", "trait", "where", "with", "try", "except", "catch", "finally", "throw", "raise", "and", "or", "not", "is", "None", "True", "False", "true", "false", "null", "self", "this", "SELECT", "FROM", "WHERE", "GROUP", "BY", "ORDER", "JOIN", "ON", "INSERT", "go", "func", "package", "defer", "yield", "print", "int", "float", "void", "bool"];
    let cm = if matches!(lang, "python" | "bash" | "yaml" | "toml") { "#" } else if lang == "sql" { "--" } else { "//" };
    let ch: Vec<char> = l.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < ch.len() {
        let st = i;
        let c = ch[i];
        let rest: String = ch[i..].iter().take(cm.len()).collect();
        let col = if rest == cm {
            i = ch.len();
            "muted"
        } else if c == '"' || c == '\'' || c == '`' {
            i += 1;
            while i < ch.len() && ch[i] != c {
                i += if ch[i] == '\\' { 2 } else { 1 };
            }
            i = (i + 1).min(ch.len());
            "series4"
        } else if c.is_ascii_digit() {
            while i < ch.len() && (ch[i].is_ascii_alphanumeric() || ch[i] == '.') {
                i += 1;
            }
            "series3"
        } else if c.is_alphabetic() || c == '_' {
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_') {
                i += 1;
            }
            let w: String = ch[st..i].iter().collect();
            if KW.contains(&w.as_str()) { "accent" } else if ch.get(i) == Some(&'(') || ch.get(i) == Some(&'!') { "accent2" } else { "fg" }
        } else if c.is_whitespace() {
            while i < ch.len() && ch[i].is_whitespace() {
                i += 1;
            }
            "fg"
        } else {
            i += 1;
            "muted"
        };
        out.push((ch[st..i].iter().collect(), col));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers() {
        for (v, f, s) in [(1234567.0, "0,0", "1,234,567"), (1234567.0, "0a", "1.2M"), (0.5, "0.0", "0.5"), (12.0, "0%", "12%"), (-1234.5, "$0,0.00", "−$1,234.50"), (999.0, "0,0", "999"), (331e6, "0a", "331M"), (-0.2, "0", "0")] {
            assert_eq!(super::number(v, f), s, "{v} {f}");
        }
    }
}
