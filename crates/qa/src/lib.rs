//! Deterministic quality checks, scoring and automatic correction.
//!
//! Checks measure what was drawn, not what was intended: the renderer reports every element's
//! place, colour and size, and pictures and sound are analysed directly.
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    process::Command,
    sync::atomic::AtomicBool,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use vf_core::{ops::{find, Op}, project::Issue, Kind, Loaded, Severity::{self, *}};
use vf_media::{ffmpeg, render::{Options, Production}, tools, Event, Log};
use vf_render::{Mark, Pixmap, Probe, Quality};

/// Every check, for documentation and tools.
pub const CHECKS: &[(&str, &str)] = &[
    ("text.clipped", "Text runs outside the picture"), ("text.margin", "Text sits too close to the edge"), ("text.small", "Text is too small to read on a phone"), ("text.contrast", "Text does not stand out from what is behind it"), ("text.overlap", "Two texts cover each other"), ("text.reading", "Text leaves before it can be read"), ("text.crowded", "Too many words on screen at once"), ("text.repeated", "The same words appear again and again"),
    ("layout.align", "Elements almost line up"), ("layout.hierarchy", "Nothing on screen leads"), ("look.generic", "Most scenes share one layout, entrance or length, the usual sign of a film left on defaults"), ("brand.color", "A colour outside the brand set (strict projects)"), ("character.cut", "A character's head is outside the picture"), ("character.side", "Two characters swap sides between scenes"), ("character.look", "A character changes size sharply between scenes"),
    ("chart.values", "Drawn lengths do not match the data"), ("motion.jump", "An element teleports between frames"), ("camera.fast", "The camera moves too fast to follow"), ("picture.empty", "A frame is a single flat colour"), ("picture.black", "Black frames inside the video"), ("picture.frozen", "Nothing moves for a long time"), ("picture.flicker", "Brightness flickers from frame to frame"), ("safety.flash", "More than three flashes in a second"),
    ("audio.silent", "The mix has no sound"), ("audio.loudness", "The mix misses its loudness target"), ("audio.clipping", "Samples reach the limit"), ("audio.masked", "Music or effects cover the speech"), ("speech.cut", "A scene ends before its speech"), ("speech.fast", "Speech is too fast"), ("speech.overlap", "Two lines are spoken at once"), ("speech.engine", "No voice engine is installed"),
    ("caption.speed", "A caption is too fast to read"), ("caption.order", "Caption times are out of order"), ("brief.duration", "The length differs from the brief"), ("brief.format", "The shape differs from the brief"), ("render.failed", "A frame could not be drawn"), ("file.frames", "The file has missing frames"), ("file.audio", "The file's sound is missing or the wrong length"), ("a11y.alt", "A picture has no description"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// 0..100
    pub score: f64,
    pub errors: usize,
    pub warnings: usize,
    /// Scores by group: text, layout, picture, motion, audio, story.
    pub groups: BTreeMap<String, f64>,
    pub issues: Vec<Issue>,
    pub samples: usize,
    pub seconds: f64,
}
fn group(code: &str) -> &'static str {
    match code.split('.').next().unwrap_or_default() { "text" | "caption" => "text", "layout" | "look" | "brand" | "chart" => "layout", "picture" | "render" | "file" | "safety" => "picture", "motion" | "camera" => "motion", "audio" | "speech" => "audio", "character" | "brief" => "story", _ => "project" }
}
impl Report {
    pub fn new(mut issues: Vec<Issue>, samples: usize, seconds: f64) -> Self {
        issues.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.path.cmp(&b.path)).then(a.code.cmp(&b.code)));
        let mut groups: BTreeMap<String, f64> = ["text", "layout", "picture", "motion", "audio", "story", "project"].map(|g| (g.to_string(), 100.0)).into();
        for i in &issues {
            *groups.get_mut(group(&i.code)).unwrap() -= match i.severity { Error => 25.0, Warning => 8.0, Info => 1.0 };
        }
        groups.values_mut().for_each(|v| *v = v.max(0.0));
        // The weakest group counts double, so one bad area cannot hide behind good ones.
        let low = groups.values().copied().fold(100.0, f64::min);
        let score = ((groups.values().sum::<f64>() + low) / (groups.len() + 1) as f64 * 10.0).round() / 10.0;
        let n = |s| issues.iter().filter(|i| i.severity == s).count();
        Report { score, errors: n(Error), warnings: n(Warning), groups, issues, samples, seconds }
    }
}

type C3 = [f32; 3];
fn lum(c: C3) -> f32 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}
/// WCAG contrast ratio.
pub fn contrast(a: C3, b: C3) -> f32 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
fn mean(p: &Pixmap) -> f32 {
    p.pixels().iter().map(|c| c.red() as f32 * 0.2126 + c.green() as f32 * 0.7152 + c.blue() as f32 * 0.0722).sum::<f32>() / 255.0 / p.pixels().len() as f32
}
fn spread(p: &Pixmap) -> f32 {
    let m = mean(p);
    (p.pixels().iter().map(|c| ((c.red() as f32 * 0.2126 + c.green() as f32 * 0.7152 + c.blue() as f32 * 0.0722) / 255.0 - m).powi(2)).sum::<f32>() / p.pixels().len() as f32).sqrt()
}
/// Contrast against the hardest part of the ring of pixels around a text box.
fn ring(p: &Pixmap, b: [f32; 4], s: f32, col: C3, pad: f32) -> Option<(f32, C3)> {
    let (w, h) = (p.width() as i32, p.height() as i32);
    let q = [(b[0] - pad) * s, (b[1] - pad) * s, (b[2] + pad) * s, (b[3] + pad) * s].map(|v| v.round() as i32);
    let mut v: Vec<(f32, C3)> = vec![];
    let mut add = |x: i32, y: i32| if x >= 0 && y >= 0 && x < w && y < h { let c = p.pixels()[(y * w + x) as usize]; let c = [c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0]; v.push((contrast(col, c), c)) };
    (q[0]..=q[2]).for_each(|x| { add(x, q[1]); add(x, q[3]) });
    (q[1]..=q[3]).for_each(|y| { add(q[0], y); add(q[2], y) });
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.get(v.len() / 8).copied()
}

/// True when no pixel in the box resembles the text's colour, so another layer hides it.
fn covered(p: &Pixmap, b: [f32; 4], s: f32, col: C3) -> bool {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let c = |v: f32, m: usize| ((v * s).round().max(0.0) as usize).min(m);
    !(c(b[1], h)..c(b[3], h)).any(|y| p.pixels()[y * w + c(b[0], w)..y * w + c(b[2], w)].iter().any(|q| [q.red(), q.green(), q.blue()].iter().zip(col).all(|(a, b)| (*a as f32 / 255.0 - b).abs() < 0.3)))
}

struct Sample {
    scene: usize,
    t: f64,
    marks: Vec<Mark>,
    small: Pixmap,
    scale: f32,
    /// Marks one frame later, for speed checks.
    next: Vec<Mark>,
}

/// Times worth looking at: spread over the scene, plus the middle of every short-lived text.
fn times(p: &Production, i: usize) -> Vec<f64> {
    let (s, k) = (&p.project.scenes[i], p.slots[i]);
    let mut v: Vec<f64> = [0.12, 0.35, 0.6, 0.93].iter().map(|f| f * k.dur).collect();
    for l in &s.layers {
        let c = &l.common;
        let e = c.end.unwrap_or(k.dur).min(k.dur);
        let settle = c.start + c.r#in.as_ref().map(|m| m.delay + m.duration).unwrap_or(0.0) + 0.05;
        if matches!(l.kind, Kind::Text(_) | Kind::Group(_)) && settle < e { v.push((settle + e) / 2.0) }
    }
    v.retain(|t| *t >= 0.0 && *t < k.dur);
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 0.12);
    let n = v.len();
    if n > 16 { v = (0..16).map(|i| v[i * n / 16]).collect() }
    v
}
/// Turns the name of a drawn item, such as `intro.title`, into the path that edits use.
pub fn raw_path(l: &Loaded, mark: &str) -> Option<String> {
    let mut it = mark.split('.');
    let mut p = format!("scenes.{}", it.next()?);
    let mut raw = l.raw.clone();
    for x in it {
        p = format!("{p}.layers.{x}");
        find(&mut raw, &p).ok()?;
    }
    Some(p)
}
fn get(l: &Loaded, path: &str) -> Value {
    let mut r = l.raw.clone();
    find(&mut r, path).cloned().unwrap_or(Value::Null)
}
fn set(path: &str, value: Value) -> Op {
    Op::Set { path: path.into(), value }
}

/// Inspects a prepared production. `l` is the project as written, used to propose edits.
pub fn check(l: &Loaded, p: &Production, log: Log) -> Report {
    let t0 = Instant::now();
    let mut out = l.check();
    out.extend(p.notes.iter().cloned());
    let o = &p.project.output;
    let (w, h) = (o.width as f32, o.height as f32);
    let short = w.min(h);
    let scale = (360.0 / short).min(1.0);
    let jobs: Vec<(usize, f64)> = (0..p.project.scenes.len()).flat_map(|i| times(p, i).into_iter().map(move |t| (i, t))).collect();
    log(Event::Stage { message: format!("checking {} moments", jobs.len()) });
    let res: Vec<Result<Sample>> = jobs.par_iter().map(|(i, t)| {
        let (s, k) = (&p.project.scenes[*i], p.slots[*i]);
        let shot = |t: f64| -> Result<(Vec<Mark>, Pixmap)> { let pr = Probe::default(); let f = p.renderer.frame(s, t, k.dur, k.start + t, Quality { scale, samples: 0.12, motion_blur: false, probe: Some(&pr) })?; Ok((pr.take(), f)) };
        let (marks, small) = shot(*t).with_context(|| format!("scenes.{} at {t:.2} s", s.id))?;
        let next = shot((t + 1.0 / o.fps).min(k.dur)).map(|n| n.0).unwrap_or_default();
        Ok(Sample { scene: *i, t: *t, marks, small, scale, next })
    }).collect();
    let n = res.len();
    let mut ss = vec![];
    for r in res { match r { Ok(s) => ss.push(s), Err(e) => out.push(Issue::new(Error, "render.failed", "", format!("{e:#}"))) } }
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for s in &ss {
        let id = &p.project.scenes[s.scene].id;
        let at = p.slots[s.scene].start + s.t;
        let mut add = |sev: Severity, code: &str, path: &str, m: String, fix: Vec<Op>| {
            let full = raw_path(l, path).unwrap_or_else(|| format!("scenes.{path}"));
            if seen.insert((code.into(), full.clone())) { out.push(Issue { time: Some((at * 100.0).round() / 100.0), fix, ..Issue::new(sev, code, full, m) }) }
        };
        moment(l, p, s, id, [w, h, short], &mut add);
    }
    scenes(p, &ss, &mut out);
    repeats(&ss, &p.project.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), &mut out);
    generic(p, &ss, &mut out);
    timing(l, p, &mut out);
    audio(l, p, &mut out);
    brief(l, p, &mut out);
    Report::new(out, n, (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0)
}

/// The same sentence twice in one scene, or in three scenes, says nothing new.
fn repeats(ss: &[Sample], ids: &[&str], out: &mut Vec<Issue>) {
    let mut m: BTreeMap<String, BTreeMap<usize, HashSet<&str>>> = BTreeMap::new();
    for s in ss {
        for k in s.marks.iter().filter(|k| k.kind == "text" && k.opacity > 0.5 && !matches!(k.role.as_str(), "decor" | "caption") && k.text.split_whitespace().count() > 1 && !k.text.trim_start().to_lowercase().starts_with("source")) { m.entry(k.text.trim().to_lowercase()).or_default().entry(s.scene).or_default().insert(&k.path); }
    }
    for (t, by) in m {
        let twice = by.iter().find(|x| x.1.len() > 1);
        if twice.is_none() && by.len() < 3 { continue }
        let i = twice.map(|x| *x.0).unwrap_or(*by.keys().next().unwrap());
        out.push(Issue::new(Warning, "text.repeated", format!("scenes.{}", ids[i]), if twice.is_some() { format!("\"{t}\" is shown more than once in this scene") } else { format!("\"{t}\" is shown in {} scenes", by.len()) }));
    }
}

/// Habits of a film nobody made choices for. Four scenes is the fewest that can show a habit.
/// MINIMAL: compares the largest text, entrances and lengths only; compare whole pictures if films slip through.
fn generic(p: &Production, ss: &[Sample], out: &mut Vec<Issue>) {
    let most = |n: usize, of: usize| n >= 4 && n * 5 >= of * 4;
    let mut note = |m: String| out.push(Issue::new(Warning, "look.generic", "scenes", m));
    let (w, h) = (p.project.output.width as f32, p.project.output.height as f32);
    let mut lead: BTreeMap<usize, &Mark> = BTreeMap::new();
    for s in ss {
        for m in s.marks.iter().filter(|m| m.kind == "text" && !m.moving && m.opacity > 0.5 && !matches!(m.role.as_str(), "decor" | "caption") && !m.text.trim().is_empty()) {
            if lead.get(&s.scene).is_none_or(|b| m.size > b.size) { lead.insert(s.scene, m); }
        }
    }
    let same = |a: &Mark, b: &Mark| {
        let mid = |m: &Mark, i: usize| (m.bbox[i] + m.bbox[i + 2]) / 2.0;
        ((mid(a, 0) - mid(b, 0)).abs() < w * 0.03 || (a.bbox[0] - b.bbox[0]).abs() < w * 0.01) && (mid(a, 1) - mid(b, 1)).abs() < h * 0.05 && (a.size / b.size - 1.0).abs() < 0.25
    };
    let n = lead.values().map(|a| lead.values().filter(|b| same(a, b)).count()).max().unwrap_or(0);
    if most(n, p.project.scenes.len()) { note(format!("the main text sits in the same place at the same size in {n} of {} scenes; vary the layout", p.project.scenes.len())) }

    let (mut all, mut by) = (0, BTreeMap::<&str, (usize, HashSet<usize>)>::new());
    for (i, s) in p.project.scenes.iter().enumerate() {
        s.walk(&mut |l| if let Some(m) = l.common.r#in.as_ref().filter(|_| l.common.role.as_deref() != Some("decor")) { all += 1; let e = by.entry(&m.preset).or_default(); e.0 += 1; e.1.insert(i); });
    }
    if let Some((k, (n, _))) = by.iter().find(|(_, (n, at))| n * 10 >= all * 9 && most(at.len(), p.project.scenes.len())) { note(format!("{n} of {all} entrances are \"{k}\"; choose each one for what it shows")) }

    let len: Vec<f64> = p.slots.iter().map(|k| k.dur).collect();
    let n = len.iter().map(|a| len.iter().filter(|b| (*a - **b).abs() < 0.05).count()).max().unwrap_or(0);
    if most(n, len.len()) { note(format!("{n} of {} scenes last equally long; let the content set the pace", len.len())) }
}

fn moment(l: &Loaded, p: &Production, s: &Sample, scene: &str, [w, h, short]: [f32; 3], add: &mut dyn FnMut(Severity, &str, &str, String, Vec<Op>)) {
    let vis: Vec<&Mark> = s.marks.iter().filter(|m| m.opacity > 0.5 && m.role != "decor").collect();
    let texts: Vec<&&Mark> = vis.iter().filter(|m| m.kind == "text" && !m.text.trim().is_empty()).collect();
    if spread(&s.small) < 0.0035 && !s.marks.is_empty() && !s.marks.iter().any(|m| m.moving) {
        add(Warning, "picture.empty", scene, "the frame is one flat colour although layers are active; a camera may be inside an object".into(), vec![]);
    }
    for (i, m) in texts.iter().enumerate() {
        let b = m.bbox;
        let raw = raw_path(l, &m.path);
        let label: String = m.text.chars().take(28).collect();
        let node = raw.as_ref().map(|r| get(l, r)).unwrap_or(Value::Null);
        let plain = |k: &str| node.get(k).is_none_or(|v| v.is_number());
        if !m.moving {
            let over = [-b[0], -b[1], b[2] - w, b[3] - h].into_iter().fold(0.0, f32::max);
            let safe = short * 0.022;
            if over > short * 0.004 {
                add(Error, "text.clipped", &m.path, format!("\"{label}\" runs {over:.0} px outside the picture"), refit(raw.as_deref(), &node, b, w, h, short * 0.05));
            } else if m.role != "caption" && [b[0], b[1], w - b[2], h - b[3]].into_iter().fold(f32::MAX, f32::min) < safe {
                add(Warning, "text.margin", &m.path, format!("\"{label}\" is closer than {safe:.0} px to the edge"), refit(raw.as_deref(), &node, b, w, h, short * 0.05));
            }
        }
        let min = short * 0.02;
        if m.size < min {
            let f = raw.as_ref().filter(|_| plain("size") && node["type"] == "text").map(|r| set(&format!("{r}.size"), json!((node["size"].as_f64().unwrap_or(96.0) * (min * 1.15 / m.size) as f64).ceil())));
            add(Warning, "text.small", &m.path, format!("\"{label}\" is {:.0} px tall; use at least {min:.0} px", m.size), f.into_iter().collect());
        }
        // Code dims lines on purpose, and symbols are not read as words.
        let reads = node["type"] != "code" && m.text.chars().filter(|c| c.is_alphanumeric()).count() > 0;
        if m.opacity > 0.9 && !m.moving && m.color[3] > 0.8 && reads && !covered(&s.small, b, s.scale, [m.color[0], m.color[1], m.color[2]]) {
            let col = [m.color[0], m.color[1], m.color[2]];
            if let Some((c, bg)) = ring(&s.small, b, s.scale, col, 3.0) {
                let need = if m.size > short * 0.045 || matches!(node["type"].as_str(), Some("plot" | "chart")) { 3.0 } else { 4.5 };
                // An outline of its own separates text from any background.
                let edge = node["stroke"]["color"].as_str().filter(|_| node["stroke"]["width"].as_f64().unwrap_or(4.0) as f32 > m.size * 0.05).and_then(|n| p.project.color(n));
                let c = edge.map_or(c, |e| c.max(contrast(col, [e[0], e[1], e[2]])));
                if c < need && m.role != "caption" {
                    let best = ["fg", "bg", "#ffffff", "#0b0b0b"].into_iter().filter_map(|n| p.project.color(n).map(|c| (n, contrast([c[0], c[1], c[2]], bg)))).max_by(|a, b| a.1.total_cmp(&b.1));
                    let f = raw.as_ref().filter(|_| node["type"] == "text" && node.get("color").is_none_or(Value::is_string)).zip(best.filter(|b| b.1 > c + 1.0)).map(|(r, b)| set(&format!("{r}.color"), json!(b.0)));
                    add(if c < need * 0.6 { Error } else { Warning }, "text.contrast", &m.path, format!("\"{label}\" has contrast {c:.1}:1 with its background; {need}:1 is needed"), f.into_iter().collect());
                }
            }
        }
        for n in &texts[i + 1..] {
            if m.moving || n.moving || m.path == n.path { continue }
            let ix = (b[2].min(n.bbox[2]) - b[0].max(n.bbox[0])).max(0.0) * (b[3].min(n.bbox[3]) - b[1].max(n.bbox[1])).max(0.0);
            let area = |b: [f32; 4]| ((b[2] - b[0]) * (b[3] - b[1])).max(1.0);
            if ix > 0.12 * area(b).min(area(n.bbox)) {
                // Move whichever starts lower, by exactly the overlap.
                let (hi, lo) = if b[1] <= n.bbox[1] { (**m, **n) } else { (**n, **m) };
                let dy = hi.bbox[3] - lo.bbox[1] + short * 0.02;
                let r = raw_path(l, &lo.path);
                let f = r.filter(|_| lo.bbox[3] + dy < h).and_then(|r| { let y = get(l, &r).get("y").cloned().unwrap_or(json!(h / 2.0)); y.as_f64().map(|y| set(&format!("{r}.y"), json!((y + dy as f64).round()))) });
                add(Error, "text.overlap", &lo.path, format!("\"{}\" overlaps \"{label}\"", n.text.chars().take(28).collect::<String>()), f.into_iter().collect());
            }
        }
        if let (true, Some(r)) = (p.project.brand.strict, &raw) {
            let c = m.color;
            let near = |x: [f32; 4]| (0..3).all(|i| (x[i] - c[i]).abs() < 0.03);
            let b = &p.project.brand;
            if !b.colors.values().chain(&b.allow).filter_map(|x| p.project.color(x)).any(near) && !near([1.0; 4]) && !near([0.0, 0.0, 0.0, 1.0]) {
                add(Warning, "brand.color", &m.path, format!("\"{label}\" uses a colour outside the brand"), vec![set(&format!("{r}.color"), json!("fg"))]);
            }
        }
    }
    let words: usize = texts.iter().map(|m| m.text.split_whitespace().count()).sum();
    if words > 60 { add(Warning, "text.crowded", scene, format!("{words} words are on screen at once"), vec![]) }
    let still: Vec<&&&Mark> = texts.iter().filter(|m| !m.moving && m.role != "caption").collect();
    if still.len() >= 3 {
        let mut z: Vec<f32> = still.iter().map(|m| m.size).collect();
        z.sort_by(|a, b| b.total_cmp(a));
        if z[0] < z[z.len() - 1] * 1.2 && z[0] < short * 0.05 { add(Info, "layout.hierarchy", scene, "all text is about the same small size; make the most important line larger".into(), vec![]) }
    }
    for (i, a) in still.iter().enumerate() {
        for b in &still[i + 1..] {
            let d = |f: fn([f32; 4]) -> f32| (f(a.bbox) - f(b.bbox)).abs();
            let ds = [d(|b| b[0]), d(|b| (b[0] + b[2]) / 2.0), d(|b| b[2])];
            let m = ds.into_iter().fold(f32::MAX, f32::min);
            if a.path != b.path && m > short * 0.004 && m < short * 0.013 { add(Info, "layout.align", &b.path, format!("almost lines up with \"{}\", off by {m:.0} px", a.text.chars().take(28).collect::<String>()), vec![]) }
        }
    }
    for m in vis.iter().filter(|m| m.kind == "character" && !m.moving) {
        let hh = m.bbox[3] - m.bbox[1];
        if m.bbox[1] < -hh * 0.06 && m.bbox[3] > 0.0 && m.bbox[2] > 0.0 && m.bbox[0] < w && !p.project.scenes[s.scene].camera.zoom.get(&zero(p)).gt(&1.4) {
            add(Warning, "character.cut", &m.path, format!("{}'s head is outside the picture", m.text), vec![]);
        }
    }
    if s.t > p.slots[s.scene].dur * 0.9 {
        for m in vis.iter().filter(|m| m.kind == "chart" && m.values.len() > 1) {
            let r: Vec<(f64, &str)> = m.values.iter().filter(|v| v.1.abs() > 1e-9 && v.2 > 0.0).map(|v| (v.2 as f64 / v.1.abs(), v.0.as_str())).collect();
            let top = r.iter().map(|x| x.0).fold(0.0, f64::max);
            if let Some(x) = r.iter().find(|x| x.0 < top * 0.97) { add(Error, "chart.values", &m.path, format!("\"{}\" is drawn at {:.0}% of its true length by the end of the scene", x.1, x.0 / top * 100.0), vec![]) }
        }
    }
    let next: HashMap<(&str, &str), &Mark> = s.next.iter().map(|m| ((m.path.as_str(), m.text.as_str()), m)).collect();
    for m in vis.iter().filter(|m| !m.moving && matches!(m.kind, "text" | "image" | "character")) {
        if s.marks.iter().filter(|x| x.path == m.path && x.text == m.text).count() > 1 { continue }
        if let Some(n) = next.get(&(m.path.as_str(), m.text.as_str())) {
            let c = |b: [f32; 4]| [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
            let d = ((c(m.bbox)[0] - c(n.bbox)[0]).powi(2) + (c(m.bbox)[1] - c(n.bbox)[1]).powi(2)).sqrt();
            if d > w.max(h) * 0.2 { add(Warning, "motion.jump", &m.path, format!("moves {d:.0} px in one frame"), vec![]) }
        }
    }
}
fn zero(p: &Production) -> vf_core::Ctx<'static> {
    vf_core::Ctx { t: 0.0, dur: 1.0, gt: 0.0, w: p.project.output.width as f64, h: p.project.output.height as f64, i: 0.0, n: 1.0, seed: 0, audio: None }
}
/// Moves or shrinks a layer so its box fits inside the margin.
fn refit(raw: Option<&str>, node: &Value, b: [f32; 4], w: f32, h: f32, m: f32) -> Vec<Op> {
    let Some(r) = raw else { return vec![] };
    let num = |k: &str, d: f32| match node.get(k) { None => Some(d as f64), Some(v) => v.as_f64() };
    let (Some(x), Some(y), Some(s)) = (num("x", w / 2.0), num("y", h / 2.0), num("scale", 1.0)) else { return vec![] };
    let k = ((w - 2.0 * m) / (b[2] - b[0])).min((h - 2.0 * m) / (b[3] - b[1])).min(1.0) as f64;
    // Scaling happens around the layer's position.
    let q = [x + (b[0] as f64 - x) * k, y + (b[1] as f64 - y) * k, x + (b[2] as f64 - x) * k, y + (b[3] as f64 - y) * k];
    let push = |a: f64, z: f64, size: f64| if a < m as f64 { m as f64 - a } else if z > size - m as f64 { size - m as f64 - z } else { 0.0 };
    let (dx, dy) = (push(q[0], q[2], w as f64), push(q[1], q[3], h as f64));
    let mut o = vec![];
    if k < 0.999 { o.push(set(&format!("{r}.scale"), json!((s * k * 1000.0).floor() / 1000.0))) }
    if dx.abs() > 0.5 { o.push(set(&format!("{r}.x"), json!((x + dx).round()))) }
    if dy.abs() > 0.5 { o.push(set(&format!("{r}.y"), json!((y + dy).round()))) }
    o
}

/// Checks across scenes.
fn scenes(p: &Production, ss: &[Sample], out: &mut Vec<Issue>) {
    let mut last: HashMap<&str, (usize, f32, f32)> = HashMap::new();
    let mut done = HashSet::new();
    for s in ss {
        let ch: Vec<(&str, f32, f32)> = s.marks.iter().filter(|m| m.kind == "character" && m.opacity > 0.5 && !m.moving).map(|m| (m.text.as_str(), (m.bbox[0] + m.bbox[2]) / 2.0, m.bbox[3] - m.bbox[1])).collect();
        for a in &ch {
            for b in &ch {
                let (Some(x), Some(y)) = (last.get(a.0), last.get(b.0)) else { continue };
                if a.0 < b.0 && x.0 == y.0 && x.0 + 1 == s.scene && (x.1 < y.1) != (a.1 < b.1) && done.insert((a.0, b.0, s.scene)) {
                    out.push(Issue::new(Warning, "character.side", format!("scenes.{}", p.project.scenes[s.scene].id), format!("{} and {} swap sides after the cut, which breaks the line of action", a.0, b.0)));
                }
            }
        }
        for c in &ch { last.insert(c.0, (s.scene, c.1, c.2)); }
    }
    for (i, s) in p.project.scenes.iter().enumerate() {
        let k = p.slots[i];
        let cx = |t: f64| vf_core::Ctx { t, dur: k.dur, ..zero(p) };
        let pan = |t: f64| (s.camera.x.rel(&cx(t), cx(t).w), s.camera.y.rel(&cx(t), cx(t).h));
        let step = 0.25f64.min(k.dur / 2.0);
        let v = (0..(k.dur / step) as usize).map(|j| { let (a, b) = (pan(j as f64 * step), pan((j + 1) as f64 * step)); (a.0 - b.0).hypot(a.1 - b.1) / step }).fold(0.0, f64::max);
        if v > cx(0.0).w * 2.0 { out.push(Issue::new(Warning, "camera.fast", format!("scenes.{}.camera", s.id), format!("the camera moves {:.1} screens per second", v / cx(0.0).w))) }
        s.walk(&mut |l| if matches!(&l.kind, Kind::Image(_) | Kind::Video(_)) && l.common.alt.is_empty() && l.common.role.as_deref() != Some("decor") { out.push(Issue::new(Info, "a11y.alt", format!("scenes.{}.layers.{}", s.id, l.common.id), "add `alt` text describing the picture")) });
    }
}

fn timing(l: &Loaded, p: &Production, out: &mut Vec<Issue>) {
    for (s, k) in p.project.scenes.iter().zip(&p.slots) {
        let path = format!("scenes.{}", s.id);
        let Some(t) = p.timing.get(&s.id) else { continue };
        if t.end > k.dur + 0.02 {
            out.push(Issue { fix: vec![set(&format!("{path}.duration"), json!((t.end + s.pad).max(k.dur).mul_add(100.0, 0.0).ceil() / 100.0))], ..Issue::new(Error, "speech.cut", path.clone(), format!("speech ends at {:.1} s but the scene ends at {:.1} s", t.end, k.dur)) });
        }
        for (i, a) in t.lines.iter().enumerate() {
            let n = a.words.len();
            let wps = n as f64 / (a.end - a.start).max(0.1);
            if n > 4 && wps > 5.0 { out.push(Issue { time: Some(k.start + a.start), ..Issue::new(Warning, "speech.fast", path.clone(), format!("\"{}…\" is spoken at {wps:.1} words per second", a.text.chars().take(28).collect::<String>())) }) }
            if let Some(b) = t.lines[i + 1..].iter().find(|b| b.start < a.end - 0.15 && b.end > a.start + 0.15) {
                out.push(Issue { time: Some(k.start + b.start), ..Issue::new(Warning, "speech.overlap", path.clone(), format!("\"{}…\" starts while another line is spoken", b.text.chars().take(28).collect::<String>())) });
            }
        }
        for y in &s.layers {
            let Kind::Text(tx) = &y.kind else { continue };
            let c = &y.common;
            if matches!(c.role.as_deref(), Some("decor" | "caption")) || tx.text.is_empty() { continue }
            let e = c.end.unwrap_or(k.dur).min(k.dur);
            let on = e - c.start - c.r#in.as_ref().map(|m| m.duration * 0.6 + m.delay).unwrap_or(0.0) - c.out.as_ref().map(|m| m.duration * 0.6).unwrap_or(0.0);
            let words = tx.text.split_whitespace().count() as f64;
            let need = 0.4 + words / 4.0;
            if on < need && words > 1.0 {
                let r = raw_path(l, &format!("{}.{}", s.id, c.id));
                // Extending the layer is safe; lengthening a scene is a pacing decision.
                let f = r.filter(|_| c.end.is_some_and(|x| x + need - on < k.dur)).map(|r| set(&format!("{r}.end"), json!(((e + need - on) * 100.0).ceil() / 100.0)));
                out.push(Issue { time: Some(k.start + c.start), fix: f.into_iter().collect(), ..Issue::new(Warning, "text.reading", format!("{path}.layers.{}", c.id), format!("{words} words are readable for {:.1} s; {need:.1} s is needed", on.max(0.0))) });
            }
        }
    }
    let cues = p.cues();
    for (i, c) in cues.iter().enumerate() {
        let cps = c.text.chars().count() as f64 / (c.end - c.start).max(0.05);
        if cps > 26.0 && c.text.len() > 12 { out.push(Issue { time: Some(c.start), ..Issue::new(Warning, "caption.speed", "captions", format!("\"{}\" needs {cps:.0} characters per second", c.text)) }) }
        if c.end <= c.start || cues.get(i + 1).is_some_and(|n| n.start < c.start) { out.push(Issue::new(Error, "caption.order", "captions", format!("\"{}\" has bad times", c.text))) }
    }
}

fn audio(l: &Loaded, p: &Production, out: &mut Vec<Issue>) {
    let a = &p.audio;
    if a.mix.peak() < 1e-4 { out.push(Issue::new(Info, "audio.silent", "audio", "the video has no sound")); return }
    let o = p.project.output.loudness;
    if p.project.audio.normalize && a.stems.iter().any(|(k, b)| *k != "sfx" && b.peak() > 1e-3) && (a.loudness - o).abs() > 1.5 { out.push(Issue::new(Warning, "audio.loudness", "audio", format!("the mix measures {:.1} LUFS, target {o}", a.loudness))) }
    if a.mix.peak() > 0.985 { out.push(Issue::new(Warning, "audio.clipping", "audio", "peaks reach full scale")) }
    // Compare speech with everything else while someone is speaking.
    let Some((sp, key)) = a.stems.get("speech").zip(a.bands.get("speech")) else { return };
    let on: Vec<usize> = key.level.iter().enumerate().filter(|x| *x.1 > 0.15).map(|x| x.0).collect();
    if on.len() < 50 { return }
    let power = |b: &vf_audio::Buf| on.iter().flat_map(|i| i * vf_audio::HOP..((i + 1) * vf_audio::HOP).min(b.len())).map(|i| (b.l[i] as f64).powi(2) + (b.r[i] as f64).powi(2)).sum::<f64>();
    let s = power(sp);
    let mut worst: Vec<(f64, &str)> = a.stems.iter().filter(|(k, _)| p.project.audio.tracks.iter().any(|t| t.id == **k) || *k == "sfx").map(|(k, b)| (power(b), k.as_str())).collect();
    let rest: f64 = worst.iter().map(|w| w.0).sum();
    let gap = 10.0 * (s / rest.max(1e-12)).log10();
    if gap < 8.0 {
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        let i = l.raw["audio"]["tracks"].as_array().and_then(|t| t.iter().position(|t| t["id"] == worst[0].1));
        let f = i.map(|i| set(&format!("audio.tracks.{i}.gain"), json!(((l.raw["audio"]["tracks"][i]["gain"].as_f64().unwrap_or(0.0) - (10.0 - gap).max(1.0)) * 10.0).round() / 10.0)));
        out.push(Issue { fix: f.into_iter().collect(), ..Issue::new(if gap < 3.0 { Error } else { Warning }, "audio.masked", format!("audio.tracks.{}", worst[0].1), format!("speech is only {gap:.1} dB above the other sound; 8 dB is needed")) });
    }
}

/// Compares the result with what was asked for, when the project records it.
fn brief(l: &Loaded, p: &Production, out: &mut Vec<Issue>) {
    let b = &l.raw["meta"]["brief"];
    if let Some(d) = b["duration"].as_f64() {
        if (p.duration() - d).abs() > (d * 0.12).max(1.0) { out.push(Issue::new(Warning, "brief.duration", "meta.brief", format!("the video lasts {:.1} s; the brief asks for {d} s", p.duration()))) }
    }
    if let Some((x, y)) = b["aspectRatio"].as_str().and_then(|s| s.split_once(':')).and_then(|(x, y)| Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?))) {
        let (w, h) = (l.raw["output"]["width"].as_f64().unwrap_or(1920.0), l.raw["output"]["height"].as_f64().unwrap_or(1080.0));
        if (w / h - x / y).abs() > 0.02 { out.push(Issue::new(Error, "brief.format", "output", format!("the picture is {w}x{h}; the brief asks for {x}:{y}"))) }
    }
}

/// Checks a finished file frame by frame.
pub fn check_file(p: &Production, f: &Path) -> Result<Vec<Issue>> {
    let mut out = vec![];
    let i = ffmpeg::probe(f)?;
    let fps = p.project.output.fps;
    let (gw, gh) = (64usize, 36usize);
    let mut c = Command::new(tools::need("ffmpeg")?);
    c.args(["-v", "error", "-nostdin", "-i"]).arg(f).args(["-vf", &format!("scale={gw}:{gh}:flags=area,format=gray"), "-f", "rawvideo", "-"]);
    let raw = tools::run(c, "reading the video", std::time::Duration::from_secs(900))?.stdout;
    let fr: Vec<&[u8]> = raw.chunks_exact(gw * gh).collect();
    if !matches!(f.extension().and_then(|e| e.to_str()), Some("gif")) && fr.len() as u64 != p.frames() {
        out.push(Issue::new(Error, "file.frames", "", format!("the file has {} frames; {} were expected", fr.len(), p.frames())));
    }
    if p.audio.mix.peak() > 1e-4 && !matches!(f.extension().and_then(|e| e.to_str()), Some("gif" | "png")) {
        if !i.audio { out.push(Issue::new(Error, "file.audio", "", "the file has no sound")) } else if (i.duration - p.duration()).abs() > 0.25 { out.push(Issue::new(Error, "file.audio", "", format!("the file lasts {:.2} s; {:.2} s was expected", i.duration, p.duration()))) }
    }
    let m: Vec<f32> = fr.iter().map(|f| f.iter().map(|v| *v as f32).sum::<f32>() / f.len() as f32 / 255.0).collect();
    let name = |n: usize| format!("scenes.{}", p.project.scenes[p.scene_at(n as f64 / fps)].id);
    let mut note = |sev, code: &str, n: usize, msg: String| if !out.iter().any(|i: &Issue| i.code == code && i.path == name(n)) { out.push(Issue { time: Some((n as f64 / fps * 100.0).round() / 100.0), ..Issue::new(sev, code, name(n), msg) }) };
    let edge = (fps * 0.8) as usize;
    let mut run = 0;
    for (n, v) in m.iter().enumerate() {
        run = if *v < 0.004 { run + 1 } else { 0 };
        if run as f64 > fps * 0.5 && n > edge && n + edge < m.len() { note(Warning, "picture.black", n, "the picture is black for more than half a second".into()) }
    }
    let diff: Vec<f32> = fr.windows(2).map(|w| w[0].iter().zip(w[1]).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / (gw * gh) as f32 / 255.0).collect();
    let mut hold = 0;
    for (n, d) in diff.iter().enumerate() {
        hold = if *d < 0.00002 { hold + 1 } else { 0 };
        if hold as f64 > fps * 3.0 { note(Warning, "picture.frozen", n, "nothing has moved for 3 seconds".into()) }
    }
    // Flicker alternates; motion does not.
    for (n, w) in m.windows(6).enumerate() {
        let d: Vec<f32> = w.windows(2).map(|p| p[1] - p[0]).collect();
        if d.iter().all(|x| x.abs() > 0.012) && d.windows(2).all(|p| p[0] * p[1] < 0.0) { note(Warning, "picture.flicker", n, "brightness flickers from frame to frame".into()) }
    }
    // WCAG 2.3.1: opposing brightness changes of 10% with a dark side below 0.8.
    let (mut flips, mut base, mut dir) = (vec![], m.first().copied().unwrap_or(0.0), 0i8);
    for (n, v) in m.iter().enumerate() {
        let d = v - base;
        if d.abs() >= 0.1 && v.min(base) < 0.8 { let s = if d > 0.0 { 1 } else { -1 }; if s != dir { flips.push(n); dir = s } base = *v } else if d * dir as f32 > 0.0 { base = *v }
    }
    if let Some(w) = flips.windows(7).find(|w| ((w[6] - w[0]) as f64) < fps) { note(Error, "safety.flash", w[0], "more than three flashes in one second can trigger seizures".into()) }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Budget {
    pub iterations: usize,
    pub seconds: f64,
    /// Stop once the score reaches this.
    pub target: f64,
}
impl Default for Budget {
    fn default() -> Self {
        Budget { iterations: 5, seconds: 300.0, target: 97.0 }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Round {
    pub iteration: usize,
    pub score: f64,
    pub errors: usize,
    pub warnings: usize,
    pub fixes: Vec<Op>,
    pub kept: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Correction {
    pub before: f64,
    pub after: f64,
    pub rounds: Vec<Round>,
    pub stopped: String,
    pub report: Report,
}

/// Repairs what the checks can repair. Every round is a revision, and a round that lowers the score is undone.
pub fn correct(l: &mut Loaded, o: &Options, b: &Budget, log: Log, cancel: &AtomicBool) -> Result<Correction> {
    let t0 = Instant::now();
    l.guarded = true;
    let look = |l: &Loaded| -> Result<Report> { Ok(check(l, &Production::prepare(l, o, log)?, log)) };
    let mut best = look(l)?;
    let (before, mut rounds) = (best.score, vec![]);
    let mut tried: HashSet<String> = HashSet::new();
    let stopped = loop {
        if best.score >= b.target && best.errors == 0 { break "target reached" }
        if rounds.len() >= b.iterations { break "iteration limit" }
        if t0.elapsed().as_secs_f64() > b.seconds { break "time limit" }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { break "cancelled" }
        // One edit per layer and round, so fixes cannot fight each other.
        let mut paths = HashSet::new();
        let fixes: Vec<Op> = best.issues.iter().filter(|i| !i.fix.is_empty() && i.severity != Info).filter(|i| tried.insert(serde_json::to_string(&i.fix).unwrap_or_default()) && paths.insert(i.path.clone())).flat_map(|i| i.fix.clone()).collect();
        if fixes.is_empty() { break "no automatic fixes left" }
        let mut next = l.clone();
        // A rejected edit must not block the others.
        fixes.iter().for_each(|f| { let _ = next.edit(std::slice::from_ref(f)); });
        let r = look(&next)?;
        let kept = (r.errors, -r.score) < (best.errors, -best.score);
        rounds.push(Round { iteration: rounds.len() + 1, score: r.score, errors: r.errors, warnings: r.warnings, fixes, kept });
        if kept {
            next.commit(&format!("Automatic fixes, score {} to {}", best.score, r.score))?;
            *l = next;
            best = r;
        }
    };
    let c = Correction { before, after: best.score, rounds, stopped: stopped.into(), report: best };
    remember(l, &json!({"kind": "correction", "before": c.before, "after": c.after, "rounds": c.rounds, "stopped": c.stopped}))?;
    Ok(c)
}
/// Appends to the project's QA history.
pub fn remember(l: &Loaded, v: &Value) -> Result<()> {
    use std::io::Write;
    let d = l.dir.join(".video");
    std::fs::create_dir_all(&d)?;
    let mut v = v.clone();
    v["time"] = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().into();
    Ok(writeln!(std::fs::OpenOptions::new().create(true).append(true).open(d.join("qa.jsonl"))?, "{v}")?)
}
pub fn history(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join(".video/qa.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project(v: Value) -> (tools::Tmp, Loaded) {
        let d = tools::tempdir(&std::env::temp_dir()).unwrap();
        let l = Loaded::new(d.0.clone(), v).unwrap();
        l.save().unwrap();
        (d, l)
    }
    fn run(l: &Loaded) -> Report {
        check(l, &Production::prepare(l, &Options::preview(), &vf_media::quiet).unwrap(), &vf_media::quiet)
    }
    #[test]
    fn broken_layouts_are_found_and_repaired() {
        let (_d, mut l) = project(json!({"output": {"width": 1280, "height": 720}, "style": "midnight", "scenes": [{"id": "a", "duration": 5, "layers": [
            {"id": "wide", "type": "text", "text": "This headline is far too wide for the frame it was given", "size": 120, "y": 150},
            {"id": "tiny", "type": "text", "text": "small print here", "size": 9, "y": 640},
            {"id": "dim", "type": "text", "text": "Hard to see", "size": 70, "y": 400, "color": "#10141f"},
            {"id": "over", "type": "text", "text": "On top", "size": 70, "y": 430, "x": 640}
        ]}]}));
        let r = run(&l);
        let has = |r: &Report, c: &str| r.issues.iter().any(|i| i.code == c);
        for c in ["text.clipped", "text.small", "text.contrast", "text.overlap"] { assert!(has(&r, c), "{c} missing: {:?}", r.issues) }
        let c = correct(&mut l, &Options::preview(), &Budget::default(), &vf_media::quiet, &AtomicBool::new(false)).unwrap();
        assert!(c.after > c.before + 20.0 && c.report.errors == 0, "{} -> {}: {:?}", c.before, c.after, c.report.issues);
        assert!(!l.history().is_empty() && history(&l.dir).len() == 1);
    }
    #[test]
    fn long_titles_shrink_to_their_lines() {
        let clipped = |lines: Value| {
            let (_d, l) = project(json!({"output": {"width": 1280, "height": 720}, "scenes": [{"id": "a", "duration": 4, "layers": [
                {"id": "t", "type": "text", "text": "A title with a good many more words than the shot was drawn for", "size": 150, "y": 40, "anchor": [0.5, 0], "width": 1000, "maxLines": lines}
            ]}]}));
            run(&l).issues.iter().any(|i| i.code == "text.clipped")
        };
        assert!(clipped(Value::Null) && !clipped(json!(2)));
    }
    #[test]
    fn films_left_on_defaults_are_called_generic() {
        let film = |vary: bool| {
            let scenes: Vec<Value> = ["One", "Two", "Three", "Four"].iter().enumerate().map(|(i, t)| {
                let k = if vary { i } else { 0 };
                let preset = ["fadeUp", "rise", "fade", "popSoft"][k];
                json!({"id": format!("s{i}"), "duration": 2.0 + k as f64 * 0.5, "layers": [{"id": "t", "type": "text", "text": t, "size": 120, "y": 200 + k * 110, "in": {"preset": preset}}]})
            }).collect();
            let (_d, l) = project(json!({"output": {"width": 1280, "height": 720}, "scenes": scenes}));
            run(&l).issues.iter().filter(|i| i.code == "look.generic").count()
        };
        assert_eq!((film(false), film(true)), (3, 0));
    }
    #[test]
    fn clean_projects_score_high() {
        let (_d, l) = project(json!({"output": {"width": 1280, "height": 720}, "scenes": [{"id": "a", "duration": 4, "layers": [{"id": "t", "type": "text", "text": "Hello", "size": 140, "in": {"preset": "rise"}}]}]}));
        let r = run(&l);
        assert!(r.score > 95.0 && r.errors + r.warnings == 0, "{r:?}");
    }
    #[test]
    fn finished_files_are_inspected() {
        if tools::find("ffmpeg").is_none() { return }
        // A strobe: the background alternates every two frames.
        let (d, l) = project(json!({"output": {"width": 320, "height": 180, "fps": 24}, "scenes": [{"id": "s", "duration": 2, "layers": [{"id": "f", "type": "shape", "shape": "rect", "width": 400, "height": 400, "fill": "#ffffff", "opacity": "step(0.5, fract(t*6))"}], "background": "#000000"}, {"id": "hold", "duration": 4, "background": "#335577"}]}));
        let p = Production::prepare(&l, &Options::default(), &vf_media::quiet).unwrap();
        let f = d.0.join("o.mp4");
        p.render(&f, ffmpeg::Format::Mp4, &[], &vf_media::quiet, &AtomicBool::new(false)).unwrap();
        let i = check_file(&p, &f).unwrap();
        assert!(i.iter().any(|i| i.code == "safety.flash" && i.path == "scenes.s") && i.iter().any(|i| i.code == "picture.frozen"), "{i:?}");
        assert!(!i.iter().any(|i| i.code.starts_with("file.")), "{i:?}");
    }
    #[test]
    fn contrast_follows_wcag() {
        assert!((contrast([0.0; 3], [1.0; 3]) - 21.0).abs() < 0.01);
    }
}
