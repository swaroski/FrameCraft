//! Charts, maps and node-link diagrams.
use crate::{draw::*, geom::*, Cx};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock},
};
use tiny_skia::Pixmap;
use vf_core::{anim::{ease, Rgba}, *};

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().filter(|f| f.fract() == 0.0).map(|f| format!("{f:.0}")).unwrap_or(n.to_string()),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}
fn f(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().replace(',', "").parse().ok())
}

struct Row<'a> {
    x: &'a Value,
    y: f64,
    ytext: &'a Value,
    series: String,
    time: f64,
}

fn rows<'a>(p: &'a Project, k: &Chart) -> Result<Vec<Row<'a>>> {
    let d = p.data.get(&k.data).with_context(|| format!("unknown data '{}'", k.data))?;
    let null = &Value::Null;
    Ok(d.rows
        .iter()
        .filter(|r| k.filter.iter().all(|(c, vs)| r.get(c).is_some_and(|v| vs.iter().any(|w| s(w) == s(v)))))
        .map(|r| {
            let g = |c: &str| r.get(c).unwrap_or(null);
            Row { x: r.get(&k.x_field).unwrap_or(null), y: f(g(&k.y_field)).unwrap_or(f64::NAN), ytext: r.get(&k.y_field).unwrap_or(null), series: k.series.as_ref().map(|c| s(g(c))).unwrap_or_default(), time: k.time.as_ref().and_then(|c| f(g(c))).unwrap_or(0.0) }
        })
        .collect())
}

/// Round tick positions covering a range.
pub fn ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let span = (hi - lo).abs().max(1e-12);
    let raw = span / n.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * mag);
    let mut v = vec![];
    let mut t = (lo / step).ceil() * step;
    while t <= hi + step * 1e-6 && v.len() < 100 {
        v.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
        t += step;
    }
    v
}

fn uniq(it: impl Iterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for x in it {
        if !v.contains(&x) {
            v.push(x);
        }
    }
    v
}

pub fn chart(cv: &mut Pixmap, k: &Chart, cx: &Cx, w: f32, h: f32) -> Result<()> {
    let p = &cx.r.project;
    let data = rows(p, k)?;
    let sz = k.size as f32;
    let (fg, mu) = (cx.name("fg"), cx.name("muted"));
    let prog = k.progress.get(&cx.c).clamp(0.0, 1.0);
    let hue = |name: &str, i: usize| k.colors.get(name).map(|c| cx.name(c)).unwrap_or_else(|| p.series(i));
    let dim = |name: &str| if k.highlight.is_empty() || k.highlight.iter().any(|x| x == name) { 1.0f32 } else { 0.28 };
    // Each item starts a little after the previous one.
    let each = |i: usize, n: usize| ease("outCubic", (prog * 1.6 - 0.6 * i as f64 / n.max(1) as f64).clamp(0.0, 1.0)) as f32;
    let txt = |cv: &mut Pixmap, t: &str, size: f32, al: f32, c: Rgba, a: f32, x: f32, y: f32, wt: u16| label(cv, cx, &Label { text: t, font: &k.font, weight: wt, size, align: al, color: c, alpha: a }, x, y, cx.tf);
    let mut vals: Vec<(String, f64, f32)> = vec![];
    match k.kind {
        ChartKind::Column | ChartKind::Bar | ChartKind::Stacked => {
            let mut cats = uniq(data.iter().map(|r| s(r.x)));
            let ser = uniq(data.iter().map(|r| r.series.clone()));
            let get = |c: &str, q: &str| data.iter().find(|r| s(r.x) == c && r.series == q).map(|r| r.y).filter(|v| v.is_finite()).unwrap_or(0.0);
            let total = |c: &str| ser.iter().map(|q| get(c, q)).sum::<f64>();
            if k.sort {
                cats.sort_by(|a, b| total(b).total_cmp(&total(a)));
            }
            cats.truncate(k.limit.unwrap_or(60));
            let stack = k.kind == ChartKind::Stacked;
            let vmax = cats.iter().flat_map(|c| if stack { vec![total(c)] } else { ser.iter().map(|q| get(c, q)).collect() }).fold(0.0, f64::max);
            let vmin = cats.iter().flat_map(|c| ser.iter().map(|q| get(c, q)).collect::<Vec<_>>()).fold(0.0, f64::min);
            let (lo, hi) = (k.min.unwrap_or(if vmin < 0.0 { vmin * 1.08 } else { 0.0 }).min(0.0), k.max.unwrap_or(vmax * 1.08).max(1e-9));
            let tk = ticks(lo, hi, 5);
            let single = ser.len() == 1;
            let top = if single { sz * 0.6 } else { legend(cv, cx, k, &ser, w, &hue) };
            let n = cats.len().max(1) as f32;
            if k.kind == ChartKind::Bar {
                let lw = cats.iter().map(|c| txt(cv, c, sz, 1.0, fg, 0.0, 0.0, 0.0, 600)).fold(0.0, f32::max) + sz;
                let vw = sz * 4.0;
                let pw = w - lw - vw;
                let row = (h - top) / n;
                let sx = |v: f64| lw + ((v - lo) / (hi - lo)) as f32 * pw;
                for (i, c) in cats.iter().enumerate() {
                    let y = top + row * (i as f32 + 0.5);
                    txt(cv, c, sz, 1.0, fg, dim(c), lw - sz * 0.6, y, 600);
                    let bh = row * 0.7 / ser.len() as f32;
                    for (j, q) in ser.iter().enumerate() {
                        let v = get(c, q);
                        let e = each(i, cats.len());
                        let x = sx(0.0) + (sx(v) - sx(0.0)) * e;
                        let yy = y - row * 0.35 + bh * j as f32;
                        let col = if single { hue(c, 0) } else { hue(q, j) };
                        rect(cv, x.min(sx(0.0)), yy, (x - sx(0.0)).abs(), bh * 0.94, 3.0, &solid(col, dim(if single { c } else { q })), cx.tf);
                        if k.labels {
                            txt(cv, &number(v * e as f64, &k.format), sz * 0.92, -1.0, fg, dim(c), x.max(sx(0.0)) + sz * 0.45, yy + bh * 0.47, 600);
                        }
                        if e > 0.999 {
                            vals.push((format!("{c}{q}"), v, sx(v) - sx(0.0)));
                        }
                    }
                }
            } else {
                let lw = if k.grid { tk.iter().map(|t| txt(cv, &number(*t, &k.format), sz * 0.85, 1.0, mu, 0.0, 0.0, 0.0, 400)).fold(0.0, f32::max) + sz * 0.8 } else { 0.0 };
                let lh = sz * 2.0;
                let (pw, ph) = (w - lw, h - top - lh);
                let sy = |v: f64| top + ph - ((v - lo) / (hi - lo)) as f32 * ph;
                if k.grid {
                    for t in &tk {
                        poly(cv, &[[lw, sy(*t)], [w, sy(*t)]], false, mu, if *t == 0.0 { 0.8 } else { 0.22 }, 2.0, cx.tf);
                        txt(cv, &number(*t, &k.format), sz * 0.85, 1.0, mu, 1.0, lw - sz * 0.5, sy(*t), 400);
                    }
                }
                let col = pw / n;
                for (i, c) in cats.iter().enumerate() {
                    let x = lw + col * (i as f32 + 0.5);
                    let e = each(i, cats.len());
                    let every = (sz * 0.6 * cats.iter().map(|c| c.len()).max().unwrap_or(1) as f32 / col).ceil().max(1.0) as usize;
                    if i % every == 0 {
                        txt(cv, c, sz * 0.92, 0.0, fg, dim(c), x, h - lh * 0.4, 400);
                    }
                    let bw = col * 0.72 / if stack { 1.0 } else { ser.len() as f32 };
                    let mut base = 0.0;
                    for (j, q) in ser.iter().enumerate() {
                        let v = get(c, q);
                        let (y0, y1) = (sy(base * e as f64), sy((base + v) * e as f64));
                        let xx = if stack { x - bw / 2.0 } else { x - col * 0.36 + bw * j as f32 };
                        let hu = if single { hue(c, 0) } else { hue(q, j) };
                        rect(cv, xx, y0.min(y1), bw * 0.95, (y1 - y0).abs(), if stack { 0.0 } else { 3.0 }, &solid(hu, dim(if single { c } else { q })), cx.tf);
                        if k.labels && !stack {
                            txt(cv, &number(v * e as f64, &k.format), sz * 0.9, 0.0, fg, dim(c), xx + bw * 0.475, y1 - sz * 0.75 * if v < 0.0 { -1.0 } else { 1.0 }, 600);
                        }
                        if e > 0.999 {
                            vals.push((format!("{c}{q}"), v, y0 - y1));
                        }
                        if stack { base += v }
                    }
                }
            }
        }
        ChartKind::Line | ChartKind::Area | ChartKind::Scatter => {
            let ser = uniq(data.iter().map(|r| r.series.clone()));
            let xs = uniq(data.iter().map(|r| s(r.x)));
            let numeric = data.iter().all(|r| f(r.x).is_some());
            let xv = |r: &Row| if numeric { f(r.x).unwrap() } else { xs.iter().position(|x| *x == s(r.x)).unwrap_or(0) as f64 };
            let ok = |r: &&Row| r.y.is_finite();
            let mm = |it: &mut dyn Iterator<Item = f64>| it.fold((f64::MAX, f64::MIN), |a, v| (a.0.min(v), a.1.max(v)));
            let (x0, x1) = mm(&mut data.iter().filter(ok).map(&xv));
            let (y0, y1) = mm(&mut data.iter().filter(ok).map(|r| r.y));
            if x0 > x1 {
                return Ok(());
            }
            let pad = (y1 - y0).max(1e-9) * 0.08;
            let zero = k.kind == ChartKind::Area || (y0 >= 0.0 && y0 < (y1 - y0) * 0.35);
            let (lo, hi) = (k.min.unwrap_or(if zero { y0.min(0.0) } else { y0 - pad }), k.max.unwrap_or(y1 + pad));
            let (xa, xb) = if k.kind == ChartKind::Scatter { let q = (x1 - x0) * 0.05; (x0 - q, x1 + q) } else { (x0, x1.max(x0 + 1e-9)) };
            let tk = ticks(lo, hi, 5);
            let lw = tk.iter().map(|t| txt(cv, &number(*t, &k.format), sz * 0.85, 1.0, mu, 0.0, 0.0, 0.0, 400)).fold(0.0, f32::max) + sz * 0.8;
            let named = !(ser.len() == 1 && ser[0].is_empty());
            let rw = if named && k.kind != ChartKind::Scatter { ser.iter().map(|q| txt(cv, q, sz, -1.0, fg, 0.0, 0.0, 0.0, 600)).fold(0.0, f32::max) + sz * 1.4 } else { sz * 2.5 };
            let top = if k.y_title.is_empty() { sz * 0.6 } else { sz * 2.0 };
            let bot = sz * if k.x_title.is_empty() { 1.8 } else { 3.2 };
            let (pw, ph) = (w - lw - rw, h - top - bot);
            let sx = |v: f64| lw + ((v - xa) / (xb - xa)) as f32 * pw;
            let sy = |v: f64| top + ph - ((v - lo) / (hi - lo)) as f32 * ph;
            txt(cv, &k.y_title, sz * 0.85, -1.0, mu, 1.0, 0.0, sz * 0.6, 400);
            txt(cv, &k.x_title, sz * 0.85, 0.0, mu, 1.0, lw + pw / 2.0, h - sz * 0.5, 400);
            for t in &tk {
                if k.grid {
                    poly(cv, &[[lw, sy(*t)], [lw + pw, sy(*t)]], false, mu, if *t == 0.0 { 0.7 } else { 0.22 }, 2.0, cx.tf);
                }
                txt(cv, &number(*t, &k.format), sz * 0.85, 1.0, mu, 1.0, lw - sz * 0.5, sy(*t), 400);
            }
            if numeric {
                for t in ticks(xa, xb, 6) {
                    let l = if (1000.0..=2200.0).contains(&t) && t.fract() == 0.0 { format!("{t:.0}") } else { number(t, if t.fract() == 0.0 { "0,0" } else { "0.0" }) };
                    txt(cv, &l, sz * 0.85, 0.0, mu, 1.0, sx(t), top + ph + sz * 0.95, 400);
                }
            } else {
                let ev = (xs.len() / 8).max(1);
                xs.iter().enumerate().filter(|(i, _)| i % ev == 0).for_each(|(i, x)| { txt(cv, x, sz * 0.85, 0.0, mu, 1.0, sx(i as f64), top + ph + sz * 0.95, 400); });
            }
            let head = match &k.at {
                Some(a) => a.get(&cx.c),
                None => xa + (xb - xa) * prog,
            };
            if k.kind == ChartKind::Scatter {
                let n = data.len();
                for (i, r) in data.iter().enumerate().filter(|(_, r)| r.y.is_finite()) {
                    let j = ser.iter().position(|q| *q == r.series).unwrap_or(0);
                    let e = each(i, n);
                    circle(cv, sx(xv(r)), sy(r.y), sz * 0.36 * e, &solid(hue(&r.series, j), 0.85 * dim(&r.series)), cx.tf);
                }
                if named {
                    legend(cv, cx, k, &ser, w, &hue);
                }
            } else {
                let mut ends: Vec<(f32, f32, usize, f64)> = vec![];
                // Dimmed series go underneath the highlighted ones.
                let mut ord: Vec<usize> = (0..ser.len()).collect();
                ord.sort_by(|a, b| dim(&ser[*a]).total_cmp(&dim(&ser[*b])));
                for j in ord {
                    let q = &ser[j];
                    let mut pts: Vec<(f64, f64)> = data.iter().filter(|r| r.series == *q && r.y.is_finite()).map(|r| (xv(r), r.y)).collect();
                    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut cut: Vec<(f64, f64)> = pts.iter().copied().filter(|p| p.0 <= head).collect();
                    if let (Some(a), Some(b)) = (cut.last().copied(), pts.iter().find(|p| p.0 > head)) {
                        let u = (head - a.0) / (b.0 - a.0);
                        cut.push((head, a.1 + (b.1 - a.1) * u));
                    }
                    if cut.is_empty() {
                        continue;
                    }
                    let line_pts: Vec<Pt> = cut.iter().map(|p| [sx(p.0), sy(p.1)]).collect();
                    let c = hue(q, j);
                    if k.kind == ChartKind::Area && line_pts.len() > 1 {
                        let mut a = line_pts.clone();
                        a.push([line_pts[line_pts.len() - 1][0], sy(lo.max(0.0))]);
                        a.push([line_pts[0][0], sy(lo.max(0.0))]);
                        if let Some(p) = build(&[(a, true)]) {
                            fill(cv, &p, &solid(c, 0.32 * dim(q)), cx.tf);
                        }
                    }
                    poly(cv, &line_pts, false, c, dim(q), if dim(q) < 1.0 { 3.0 } else { 6.0 }, cx.tf);
                    let l = line_pts[line_pts.len() - 1];
                    if dim(q) == 1.0 {
                        circle(cv, l[0], l[1], 9.0, &solid(c, 1.0), cx.tf);
                    }
                    ends.push((l[0], l[1], j, cut[cut.len() - 1].1));
                }
                // Push end labels apart so they never overlap.
                ends.sort_by(|a, b| a.1.total_cmp(&b.1));
                let gap = sz * 1.2;
                let mut ys: Vec<f32> = ends.iter().map(|e| e.1).collect();
                for _ in 0..40 {
                    for i in 1..ys.len() {
                        let d = gap - (ys[i] - ys[i - 1]);
                        if d > 0.0 {
                            ys[i] += d / 2.0;
                            ys[i - 1] -= d / 2.0;
                        }
                    }
                }
                for (e, y) in ends.iter().zip(&ys) {
                    let q = &ser[e.2];
                    let t = if named { q.clone() } else { number(e.3, &k.format) };
                    if k.labels {
                        txt(cv, &t, sz, -1.0, hue(q, e.2), dim(q).max(0.5), e.0 + sz * 0.7, *y, 600);
                    }
                }
                for nt in &k.notes {
                    let nx = f(&nt.x).unwrap_or_else(|| xs.iter().position(|x| *x == s(&nt.x)).unwrap_or(0) as f64);
                    let ny = nt.y.or_else(|| data.iter().filter(|r| r.y.is_finite()).min_by(|a, b| (xv(a) - nx).abs().total_cmp(&(xv(b) - nx).abs())).map(|r| r.y)).unwrap_or(lo);
                    let a = ease("outCubic", ((cx.c.t - nt.start) / 0.5).clamp(0.0, 1.0)) as f32;
                    if a > 0.0 && nx <= head + 1e-6 {
                        let (x, y, dy) = (sx(nx), sy(ny), nt.dy as f32);
                        poly(cv, &[[x, y], [x, y + dy * a]], false, fg, a * 0.8, 2.5, cx.tf);
                        circle(cv, x, y, 7.0, &solid(fg, a), cx.tf);
                        let tw = txt(cv, &nt.text, sz, 0.0, fg, 0.0, 0.0, 0.0, 600);
                        txt(cv, &nt.text, sz, 0.0, fg, a, x.clamp(tw / 2.0, (w - tw / 2.0).max(tw / 2.0)), y + dy * a + sz * 0.8 * dy.signum(), 600);
                    }
                }
            }
        }
        ChartKind::Donut => {
            let mut v: Vec<(String, f64)> = data.iter().map(|r| (s(r.x), r.y.max(0.0))).collect();
            if k.sort {
                v.sort_by(|a, b| b.1.total_cmp(&a.1));
            }
            let sum: f64 = v.iter().map(|x| x.1).sum::<f64>().max(1e-12);
            let r = h.min(w) / 2.0 - sz * 0.5;
            let (cx0, cy0) = (r + sz * 0.5, h / 2.0);
            let mut a0 = 0.0f64;
            let e = ease("inOutCubic", prog);
            for (i, (n, x)) in v.iter().enumerate() {
                let sw = x / sum * 360.0 * e;
                let m = (sw / 2.0).ceil().max(1.0) as usize;
                let at = |a: f64, r: f32| -> Pt { let (s, c) = (a - 90.0).to_radians().sin_cos(); [cx0 + c as f32 * r, cy0 + s as f32 * r] };
                let mut p: Vec<Pt> = (0..=m).map(|j| at(a0 + sw * j as f64 / m as f64, r)).collect();
                p.extend((0..=m).rev().map(|j| at(a0 + sw * j as f64 / m as f64, r * 0.58)));
                if let Some(q) = build(&[(p.clone(), true)]) {
                    fill(cv, &q, &solid(hue(n, i), dim(n)), cx.tf);
                    line(cv, &q, &solid(cx.name("bg"), 1.0), 4.0, cx.tf);
                }
                a0 += sw;
                let y = h / 2.0 + (i as f32 - (v.len() - 1) as f32 / 2.0) * sz * 1.9;
                let a = each(i, v.len());
                rect(cv, r * 2.0 + sz * 2.5, y - sz * 0.4, sz * 0.8, sz * 0.8, 4.0, &solid(hue(n, i), a * dim(n)), cx.tf);
                let l = txt(cv, n, sz, -1.0, fg, a * dim(n), r * 2.0 + sz * 3.9, y, 600);
                txt(cv, &number(*x, &k.format), sz, -1.0, mu, a, r * 2.0 + sz * 4.6 + l, y, 400);
                vals.push((n.clone(), *x, sw as f32));
            }
        }
        ChartKind::Race => {
            let mut by: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
            for r in data.iter().filter(|r| r.y.is_finite()) {
                by.entry(s(r.x)).or_default().push((r.time, r.y));
            }
            by.values_mut().for_each(|v| v.sort_by(|a, b| a.0.total_cmp(&b.0)));
            let (t0, t1) = data.iter().fold((f64::MAX, f64::MIN), |a, r| (a.0.min(r.time), a.1.max(r.time)));
            let now = k.at.as_ref().map(|a| a.get(&cx.c)).unwrap_or(t0 + (t1 - t0) * prog).clamp(t0, t1);
            let val = |v: &[(f64, f64)], t: f64| -> f64 {
                match v.iter().position(|p| p.0 > t) {
                    None => v[v.len() - 1].1,
                    Some(0) => v[0].1,
                    Some(i) => v[i - 1].1 + (v[i].1 - v[i - 1].1) * (t - v[i - 1].0) / (v[i].0 - v[i - 1].0),
                }
            };
            let n = k.limit.unwrap_or(10).min(by.len()).max(1);
            // Averaging ranks over a short window makes bars glide past each other.
            let steps = ((t1 - t0) / data.iter().map(|r| r.time as i64).collect::<std::collections::BTreeSet<_>>().len().max(2) as f64) * 0.7;
            let mut rank: HashMap<&str, f64> = HashMap::new();
            for q in 0..9 {
                let t = (now + (q as f64 / 8.0 - 0.5) * steps).clamp(t0, t1);
                let mut v: Vec<(&str, f64)> = by.iter().map(|(a, b)| (a.as_str(), val(b, t))).collect();
                v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
                v.iter().enumerate().for_each(|(i, x)| *rank.entry(x.0).or_default() += i as f64 / 9.0);
            }
            let names: Vec<&String> = by.keys().collect();
            let max = by.values().map(|v| val(v, now)).fold(0.0, f64::max).max(1e-9);
            let lw = names.iter().map(|c| txt(cv, c, sz, 1.0, fg, 0.0, 0.0, 0.0, 600)).fold(0.0, f32::max) + sz;
            let pw = w - lw - sz * 5.0;
            let row = h / n as f32;
            for t in ticks(0.0, max, 4).into_iter().skip(1) {
                let x = lw + (t / max) as f32 * pw;
                poly(cv, &[[x, 0.0], [x, h]], false, mu, 0.2, 2.0, cx.tf);
                txt(cv, &number(t, &k.format), sz * 0.7, 0.0, mu, 1.0, x, -sz * 0.6, 400);
            }
            for (i, c) in names.iter().enumerate() {
                let rk = rank[c.as_str()] as f32;
                if rk > n as f32 - 0.4 {
                    continue;
                }
                let a = ((n as f32 - 0.4 - rk) / 0.5).clamp(0.0, 1.0);
                let v = val(&by[*c], now);
                let y = row * (rk + 0.5);
                let l = (v / max) as f32 * pw;
                rect(cv, lw, y - row * 0.38, l, row * 0.76, 4.0, &solid(hue(c, i), a * dim(c)), cx.tf);
                txt(cv, c, sz, 1.0, fg, a * dim(c), lw - sz * 0.5, y, 600);
                txt(cv, &number(v, &k.format), sz * 0.95, -1.0, fg, a, lw + l + sz * 0.5, y, 600);
                vals.push(((*c).clone(), v, l));
            }
            txt(cv, &format!("{:.0}", now.floor()), sz * 4.6, 1.0, mu, 0.55, w, h - sz * 2.4, 800);
        }
        ChartKind::Timeline => {
            let n = data.len().max(1);
            let xs: Vec<f64> = data.iter().enumerate().map(|(i, r)| f(r.x).unwrap_or(i as f64)).collect();
            let even = k.sort;
            let (a, b) = xs.iter().fold((f64::MAX, f64::MIN), |q, v| (q.0.min(*v), q.1.max(*v)));
            let px = |i: usize| w * 0.05 + w * 0.9 * if even || b <= a { (i as f32 + 0.5) / n as f32 } else { ((xs[i] - a) / (b - a)) as f32 };
            let y = h / 2.0;
            poly(cv, &[[0.0, y], [w * prog as f32, y]], false, mu, 0.8, 4.0, cx.tf);
            for (i, r) in data.iter().enumerate() {
                let x = px(i);
                let e = ease("outBack", ((prog * w as f64 - x as f64) / (w as f64 * 0.07)).clamp(0.0, 1.0)) as f32;
                if e <= 0.0 {
                    continue;
                }
                let c = hue(&s(r.x), i);
                let up = if i % 2 == 0 { -1.0 } else { 1.0 };
                poly(cv, &[[x, y], [x, y + up * h * 0.2 * e]], false, c, 1.0, 3.0, cx.tf);
                circle(cv, x, y, 13.0 * e, &solid(c, 1.0), cx.tf);
                let ty = y + up * (h * 0.2 + sz * 1.1);
                txt(cv, &s(r.x), sz * 1.25, 0.0, c, e.min(1.0), x, ty, 800);
                let max = (w * 1.7 / n as f32 / (sz * 0.55)) as usize;
                for (j, l) in wrap(&s(r.ytext), max.max(10)).iter().enumerate() {
                    txt(cv, l, sz * 0.92, 0.0, fg, e.min(1.0), x, ty + up * (sz * 1.35 + if up < 0.0 { 0.0 } else { j as f32 * sz * 1.15 }) - if up < 0.0 { (wrap(&s(r.ytext), max.max(10)).len() - 1 - j) as f32 * sz * 1.15 } else { 0.0 }, 400);
                }
            }
        }
    }
    cx.mark("chart", &cx.tf, [0.0, 0.0, w, h], &k.data, fg, 0.0, vals);
    Ok(())
}

pub fn wrap(t: &str, max: usize) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for w in t.split_whitespace() {
        match v.last_mut() {
            Some(l) if l.chars().count() + w.chars().count() < max => {
                l.push(' ');
                l.push_str(w)
            }
            _ => v.push(w.into()),
        }
    }
    v
}

fn legend(cv: &mut Pixmap, cx: &Cx, k: &Chart, ser: &[String], _w: f32, hue: &dyn Fn(&str, usize) -> Rgba) -> f32 {
    let sz = k.size as f32;
    let mut x = 0.0;
    for (j, q) in ser.iter().enumerate() {
        rect(cv, x, sz * 0.2, sz * 0.8, sz * 0.8, 4.0, &solid(hue(q, j), 1.0), cx.tf);
        x += sz * 1.2 + label(cv, cx, &Label { text: q, font: &k.font, weight: 600, size: sz * 0.92, align: -1.0, color: cx.name("fg"), alpha: 1.0 }, x + sz * 1.2, sz * 0.6, cx.tf) + sz * 1.4;
    }
    sz * 2.2
}

type Shape = (String, String, Vec<Vec<[f64; 2]>>);
fn outlines(cx: &Cx, src: &str) -> Result<Arc<Vec<Shape>>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<Vec<Shape>>>>> = OnceLock::new();
    let path = if src.is_empty() { String::new() } else { cx.r.loaded.file(&cx.r.project, src)?.display().to_string() };
    let c = C.get_or_init(Default::default);
    if let Some(v) = c.lock().unwrap().get(&path) {
        return Ok(v.clone());
    }
    let text = if path.is_empty() { include_str!("../../../assets/maps/world-110m.json").to_string() } else { std::fs::read_to_string(&path)? };
    let j: Value = serde_json::from_str(&text).context("map file is not valid GeoJSON")?;
    let mut out = vec![];
    for ft in j["features"].as_array().context("GeoJSON needs a FeatureCollection")? {
        let p = &ft["properties"];
        let name = |ks: &[&str]| ks.iter().find_map(|k| p[*k].as_str()).unwrap_or_default().to_string();
        let g = &ft["geometry"];
        let one = |v: &Value| -> Vec<Vec<[f64; 2]>> { v.as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().filter_map(|q| Some([q[0].as_f64()?, q[1].as_f64()?])).collect()).collect() };
        let rings = match g["type"].as_str() {
            Some("Polygon") => one(&g["coordinates"]),
            Some("MultiPolygon") => g["coordinates"].as_array().into_iter().flatten().flat_map(one).collect(),
            _ => continue,
        };
        out.push((name(&["code", "ISO_A3", "iso_a3", "id"]), name(&["name", "NAME"]), rings));
    }
    let v = Arc::new(out);
    c.lock().unwrap().insert(path, v.clone());
    Ok(v)
}

pub fn map(cv: &mut Pixmap, k: &MapLayer, cx: &Cx, w: f32, h: f32) -> Result<()> {
    let c = &cx.c;
    let (l0, p0, z) = (k.lon.get(c), k.lat.get(c), k.zoom.get(c));
    let globe = k.projection == Projection::Globe;
    let r = if globe { h.min(w) as f64 / 2.0 * z } else { 0.0 };
    let wrap180 = |x: f64| (x + 540.0).rem_euclid(360.0) - 180.0;
    // Returns position and whether the point is on the visible side.
    let pr = |lon: f64, lat: f64| -> (Pt, bool) {
        let (cxm, cym) = (w as f64 / 2.0, h as f64 / 2.0);
        match k.projection {
            Projection::Globe => {
                let (l, p, q) = ((lon - l0).to_radians(), lat.to_radians(), p0.to_radians());
                let cc = q.sin() * p.sin() + q.cos() * p.cos() * l.cos();
                let (mut x, mut y) = (p.cos() * l.sin(), q.cos() * p.sin() - q.sin() * p.cos() * l.cos());
                if cc < 0.0 {
                    let n = x.hypot(y).max(1e-9);
                    x /= n;
                    y /= n;
                }
                ([(cxm + x * r) as f32, (cym - y * r) as f32], cc >= 0.0)
            }
            Projection::Mercator => {
                let m = |p: f64| (std::f64::consts::FRAC_PI_4 + p.clamp(-82.0, 82.0).to_radians() / 2.0).tan().ln();
                let s = w as f64 / std::f64::consts::TAU * z;
                ([(cxm + (lon - l0).to_radians() * s) as f32, (cym - (m(lat) - m(p0)) * s) as f32], true)
            }
            Projection::Natural => {
                // Equal Earth: areas stay comparable, which matters for shaded values.
                let e = |lon: f64, lat: f64| {
                    let t = (3f64.sqrt() / 2.0 * lat.to_radians().sin()).asin();
                    let (a, b, c, d) = (1.340264, -0.081106, 0.000893, 0.003796);
                    let t2 = t * t;
                    let t6 = t2 * t2 * t2;
                    (2.0 * 3f64.sqrt() * lon.to_radians() * t.cos() / (3.0 * (9.0 * d * t6 * t2 + 7.0 * c * t6 + 3.0 * b * t2 + a)), t * (a + b * t2 + t6 * (c + d * t2)))
                };
                let s = (w as f64 / 5.41).min(h as f64 / 2.64) * z;
                let ((x, y), (_, y0)) = (e(lon - l0, lat), e(0.0, p0));
                ([(cxm + x * s) as f32, (cym - (y - y0) * s) as f32], true)
            }
        }
    };
    if globe {
        let o = k.ocean.as_ref().map(|c| cx.col(c)).unwrap_or(cx.name("bg"));
        circle(cv, w / 2.0, h / 2.0, r as f32, &solid(o, cx.alpha), cx.tf);
    }
    let line_c = cx.col(&k.line);
    if k.graticule {
        for i in -6..=6 {
            for lat in [true, false] {
                let p: Vec<Pt> = (0..=60).filter_map(|j| { let (a, b) = if lat { (l0 - 180.0 + j as f64 * 6.0, i as f64 * 15.0) } else { (l0 + i as f64 * 30.0, -90.0 + j as f64 * 3.0) }; let q = pr(a, b); q.1.then_some(q.0) }).collect();
                if p.len() > 1 {
                    poly(cv, &p, false, line_c, 0.25, 1.5, cx.tf);
                }
            }
        }
    }
    let shade_by: Option<HashMap<String, f64>> = match &k.data {
        Some(d) => Some(cx.r.project.data.get(d).with_context(|| format!("unknown data '{d}'"))?.rows.iter().filter_map(|r| Some((s(r.get(&k.code)?), f(r.get(&k.value)?)?))).collect()),
        None => None,
    };
    let (lo, hi) = shade_by.iter().flat_map(|m| m.values()).fold((f64::MAX, f64::MIN), |a, v| (a.0.min(*v), a.1.max(*v)));
    let (cl, ch, base) = (cx.name(&k.low), cx.name(&k.high), cx.col(&k.fill));
    for (code, _, rings) in outlines(cx, &k.src)?.iter() {
        let mut ps = vec![];
        for ring in rings {
            if globe {
                let q: Vec<(Pt, bool)> = ring.iter().map(|p| pr(p[0], p[1])).collect();
                if q.iter().any(|p| p.1) {
                    ps.push((q.into_iter().map(|p| p.0).collect::<Vec<_>>(), true));
                }
                continue;
            }
            // Keep each ring continuous after recentring, then draw the copies that fall inside.
            let mut prev = wrap180(ring[0][0] - l0);
            let un: Vec<[f64; 2]> = ring.iter().map(|p| { let d = wrap180(p[0] - l0 - prev); prev += d; [prev, p[1]] }).collect();
            let (a, b) = un.iter().fold((f64::MAX, f64::MIN), |q, p| (q.0.min(p[0]), q.1.max(p[0])));
            for o in [-360.0, 0.0, 360.0] {
                if b + o > -180.0 && a + o < 180.0 {
                    ps.push((un.iter().map(|p| pr(l0 + (p[0] + o).clamp(-180.0, 180.0), p[1]).0).collect(), true));
                }
            }
        }
        if let Some(p) = build(&ps) {
            let v = shade_by.as_ref().and_then(|m| m.get(code));
            let col = match v {
                Some(v) => { let u = ((v - lo) / (hi - lo).max(1e-12)) as f32; std::array::from_fn(|i| cl[i] + (ch[i] - cl[i]) * u) }
                None => base,
            };
            fill(cv, &p, &solid(col, 1.0), cx.tf);
            line(cv, &p, &solid(line_c, 0.55), 1.4, cx.tf);
        }
    }
    for rt in &k.routes {
        let v = |p: [f64; 2]| { let (l, a) = (p[0].to_radians(), p[1].to_radians()); [a.cos() * l.cos(), a.cos() * l.sin(), a.sin()] };
        let (a, b) = (v(rt.from), v(rt.to));
        let om = a.iter().zip(&b).map(|(x, y)| x * y).sum::<f64>().clamp(-1.0, 1.0).acos().max(1e-6);
        let g = rt.progress.get(c).clamp(0.0, 1.0);
        let q: Vec<(Pt, bool)> = (0..=48).map(|i| { let u = i as f64 / 48.0 * g; let (m, n) = (((1.0 - u) * om).sin() / om.sin(), (u * om).sin() / om.sin()); let p: [f64; 3] = std::array::from_fn(|i| a[i] * m + b[i] * n); pr(p[1].atan2(p[0]).to_degrees(), p[2].asin().to_degrees()) }).collect();
        let vis: Vec<Pt> = q.iter().filter(|p| p.1).map(|p| p.0).collect();
        if vis.len() > 1 && g > 0.0 {
            poly(cv, &vis, false, cx.col(&rt.color), 1.0, rt.width as f32, cx.tf);
            if g < 1.0 {
                circle(cv, vis[vis.len() - 1][0], vis[vis.len() - 1][1], rt.width as f32 * 2.0, &solid(cx.col(&rt.color), 1.0), cx.tf);
            }
        }
    }
    for m in &k.markers {
        let e = ease("outBack", ((c.t - m.start) / 0.45).clamp(0.0, 1.0)) as f32;
        let (p, vis) = pr(m.lon, m.lat);
        if e <= 0.0 || !vis {
            continue;
        }
        let col = cx.col(&m.color);
        let ring = ((c.t - m.start) * 0.7).fract() as f32;
        circle(cv, p[0], p[1], m.size as f32 * (1.0 + ring * 2.2), &solid(col, 0.35 * (1.0 - ring)), cx.tf);
        circle(cv, p[0], p[1], m.size as f32 * e, &solid(col, 1.0), cx.tf);
        label(cv, cx, &Label { text: &m.label, font: "body", weight: 600, size: k.size as f32, align: -1.0, color: cx.name("fg"), alpha: e.min(1.0) }, p[0] + m.size as f32 * 1.8, p[1], cx.tf);
    }
    cx.mark("map", &cx.tf, [0.0, 0.0, w, h], "", base, 0.0, vec![]);
    Ok(())
}

pub fn network(cv: &mut Pixmap, k: &Network, cx: &Cx, w: f32, h: f32) {
    let n = k.nodes.len();
    if n == 0 {
        return;
    }
    let idx = |id: &str| k.nodes.iter().position(|x| x.id == id);
    let links: Vec<(usize, usize, &Link)> = k.links.iter().filter_map(|l| Some((idx(&l.from)?, idx(&l.to)?, l))).collect();
    // Depth from the roots, used by flow and tree layouts.
    let mut depth = vec![0usize; n];
    for _ in 0..n {
        for (a, b, _) in &links {
            if depth[*b] < depth[*a] + 1 && depth[*a] + 1 < n {
                depth[*b] = depth[*a] + 1;
            }
        }
    }
    let mut p: Vec<[f64; 2]> = match k.layout {
        GraphLayout::Ring => (0..n).map(|i| { let (s, c) = (i as f64 / n as f64 * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2).sin_cos(); [0.5 + c * 0.42, 0.5 + s * 0.42] }).collect(),
        GraphLayout::Flow | GraphLayout::Tree => {
            let md = depth.iter().max().copied().unwrap_or(0) + 1;
            (0..n).map(|i| {
                let peers: Vec<usize> = (0..n).filter(|j| depth[*j] == depth[i]).collect();
                let a = (depth[i] as f64 + 0.5) / md as f64;
                let b = (peers.iter().position(|j| *j == i).unwrap() as f64 + 0.5) / peers.len() as f64;
                if k.layout == GraphLayout::Flow { [a, b] } else { [b, a] }
            }).collect()
        }
        GraphLayout::Force => {
            let mut p: Vec<[f64; 2]> = (0..n).map(|i| { let (s, c) = (i as f64 * 2.39996).sin_cos(); let r = 0.08 + 0.36 * ((i as f64 + 0.5) / n as f64).sqrt(); [0.5 + c * r, 0.5 + s * r] }).collect();
            let kk = 0.75 / (n as f64).sqrt();
            for it in 0..240 {
                let temp = 0.05 * (1.0 - it as f64 / 240.0);
                let mut d = vec![[0f64; 2]; n];
                for i in 0..n {
                    for j in 0..i {
                        let (x, y) = (p[i][0] - p[j][0], p[i][1] - p[j][1]);
                        let l = x.hypot(y).max(1e-4);
                        let fr = kk * kk / l / l;
                        d[i][0] += x * fr; d[i][1] += y * fr;
                        d[j][0] -= x * fr; d[j][1] -= y * fr;
                    }
                    d[i][0] += (0.5 - p[i][0]) * 0.3;
                    d[i][1] += (0.5 - p[i][1]) * 0.3;
                }
                for (a, b, _) in &links {
                    let (x, y) = (p[*a][0] - p[*b][0], p[*a][1] - p[*b][1]);
                    let q = x.hypot(y) / kk;
                    d[*a][0] -= x * q; d[*a][1] -= y * q;
                    d[*b][0] += x * q; d[*b][1] += y * q;
                }
                for i in 0..n {
                    let l = d[i][0].hypot(d[i][1]).max(1e-9);
                    let m = l.min(temp);
                    p[i] = [p[i][0] + d[i][0] / l * m, p[i][1] + d[i][1] / l * m];
                }
            }
            // Use the whole box.
            let b = p.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
            p.iter().map(|q| [0.08 + 0.84 * (q[0] - b[0]) / (b[2] - b[0]).max(1e-6), 0.1 + 0.8 * (q[1] - b[1]) / (b[3] - b[1]).max(1e-6)]).collect()
        }
    };
    for (i, nd) in k.nodes.iter().enumerate() {
        p[i] = [nd.x.map(|v| v / w as f64).unwrap_or(p[i][0]), nd.y.map(|v| v / h as f64).unwrap_or(p[i][1])];
    }
    let q: Vec<Pt> = p.iter().map(|v| [v[0] as f32 * w, v[1] as f32 * h]).collect();
    let prog = k.progress.get(&cx.c);
    let show = |i: usize, st: f64| -> f32 { ease("outBack", ((cx.c.t - st) / 0.5).clamp(0.0, 1.0).min((prog * (n as f64 + 2.0) - i as f64).clamp(0.0, 1.0))) as f32 };
    let vis: Vec<f32> = k.nodes.iter().enumerate().map(|(i, x)| show(i, x.start)).collect();
    let base = cx.col(&k.color);
    let sz = k.size as f32;
    let boxed = matches!(k.layout, GraphLayout::Flow | GraphLayout::Tree);
    let half: Vec<f32> = k.nodes.iter().map(|x| label(cv, cx, &Label { text: &x.label, font: &k.font, weight: 600, size: sz, align: 0.0, color: base, alpha: 0.0 }, 0.0, 0.0, cx.tf) / 2.0 + sz * 0.9).collect();
    for (j, (a, b, l)) in links.iter().enumerate() {
        let g = vis[*a].min(vis[*b]).min(1.0) * ease("inOutCubic", ((cx.c.t - l.start) / 0.6).clamp(0.0, 1.0)) as f32;
        if g <= 0.01 {
            continue;
        }
        let (mut u, mut v) = (q[*a], q[*b]);
        if k.layout == GraphLayout::Flow {
            u[0] += half[*a];
            v[0] -= half[*b] + 8.0;
        } else if k.layout == GraphLayout::Tree {
            u[1] += sz;
            v[1] -= sz + 8.0;
        }
        let path: Vec<Pt> = if boxed {
            (0..=24).map(|i| { let t = i as f32 / 24.0; let e = t * t * (3.0 - 2.0 * t); if k.layout == GraphLayout::Flow { [u[0] + (v[0] - u[0]) * t, u[1] + (v[1] - u[1]) * e] } else { [u[0] + (v[0] - u[0]) * e, u[1] + (v[1] - u[1]) * t] } }).collect()
        } else {
            vec![u, v]
        };
        let cut = trim(&[(path.clone(), false)], 0.0, g);
        if let Some(pt) = build(&cut) {
            line(cv, &pt, &solid(cx.name("muted"), 0.7), 2.0 + l.weight as f32 * 1.5, cx.tf);
        }
        if boxed && g > 0.98 {
            let (tip, d) = along(&path, 1.0);
            if let Some(pt) = build(&[(vec![[tip[0] + d[0] * 8.0, tip[1] + d[1] * 8.0], [tip[0] - d[0] * 8.0 - d[1] * 8.0, tip[1] - d[1] * 8.0 + d[0] * 8.0], [tip[0] - d[0] * 8.0 + d[1] * 8.0, tip[1] - d[1] * 8.0 - d[0] * 8.0]], true)]) {
                fill(cv, &pt, &solid(cx.name("muted"), 1.0), cx.tf);
            }
        }
        if k.flow && g > 0.98 {
            for m in 0..2 {
                let (pt, _) = along(&path, (cx.c.t as f32 * 0.45 + m as f32 * 0.5 + j as f32 * 0.17).fract());
                circle(cv, pt[0], pt[1], 6.0, &solid(base, 1.0), cx.tf);
            }
        }
        if !l.label.is_empty() {
            let (m, _) = along(&path, 0.5);
            label(cv, cx, &Label { text: &l.label, font: &k.font, weight: 400, size: sz * 0.8, align: 0.0, color: cx.name("muted"), alpha: g }, m[0], m[1] - sz * 0.8, cx.tf);
        }
    }
    for (i, nd) in k.nodes.iter().enumerate().filter(|(i, _)| vis[*i] > 0.01) {
        let c = nd.color.as_ref().map(|c| cx.col(c)).unwrap_or(base);
        let t = cx.tf.pre_translate(q[i][0], q[i][1]).pre_scale(vis[i], vis[i]);
        if boxed {
            let hw = half[i];
            rect(cv, -hw, -sz, hw * 2.0, sz * 2.0, 10.0, &solid(cx.name("surface"), 1.0), t);
            if let Some(p) = round_rect(-hw, -sz, hw * 2.0, sz * 2.0, 10.0) {
                line(cv, &p, &solid(c, 1.0), 3.0, t);
            }
            label(cv, cx, &Label { text: &nd.label, font: &k.font, weight: 600, size: sz, align: 0.0, color: cx.name("fg"), alpha: vis[i].min(1.0) }, 0.0, 0.0, t);
        } else {
            circle(cv, 0.0, 0.0, nd.r as f32, &solid(c, 1.0), t);
            label(cv, cx, &Label { text: &nd.label, font: &k.font, weight: 600, size: sz, align: 0.0, color: cx.name("fg"), alpha: vis[i].min(1.0) }, 0.0, nd.r as f32 + sz * 0.9, t);
        }
    }
    cx.mark("network", &cx.tf, [0.0, 0.0, w, h], "", base, 0.0, vec![]);

}

#[cfg(test)]
mod tests {
    #[test]
    fn tick_steps() {
        assert_eq!(super::ticks(0.0, 100.0, 5), vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(super::ticks(-1.0, 1.0, 4), vec![-1.0, -0.5, 0.0, 0.5, 1.0]);
        assert!(super::ticks(5.0, 5.0, 4).len() <= 100);
    }
}
