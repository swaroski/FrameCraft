//! Formula typesetting (a TeX subset) and mathematical plots.
use crate::{data::ticks, draw::*, geom::*, text, Bx, Cx};
use tiny_skia::{Path, PathBuilder, Pixmap, Transform};
use vf_core::{anim::Rgba, expr, *};

/// A typeset piece in EM units: baseline at y = 0, y down.
#[derive(Default, Clone)]
struct Tb {
    items: Vec<(Path, Transform)>,
    w: f32,
    up: f32,
    down: f32,
}
impl Tb {
    fn put(&mut self, o: Tb, x: f32, y: f32, k: f32) {
        self.up = self.up.max(o.up * k - y);
        self.down = self.down.max(o.down * k + y);
        self.w = self.w.max(x + o.w * k);
        let t = Transform::from_translate(x, y).pre_scale(k, k);
        self.items.extend(o.items.into_iter().map(|(p, q)| (p, t.pre_concat(q))));
    }
    fn push(&mut self, o: Tb, gap: f32) {
        let x = self.w + gap;
        self.put(o, x, 0.0, 1.0);
    }
    fn rule(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(p) = round_rect(x, y, w, h, 0.0) {
            self.items.push((p, Transform::identity()));
        }
    }
    fn draw(&mut self, pts: &[Pt], t: f32) {
        // Strokes become filled outlines so everything renders the same way.
        let mut b = PathBuilder::new();
        pts.iter().enumerate().for_each(|(i, p)| if i == 0 { b.move_to(p[0], p[1]) } else { b.line_to(p[0], p[1]) });
        let s = tiny_skia::Stroke { width: t, line_join: tiny_skia::LineJoin::Miter, ..Default::default() };
        if let Some(p) = b.finish().and_then(|p| p.stroke(&s, 1.0)) {
            self.items.push((p, Transform::identity()));
        }
    }
}
fn glyph(c: char, k: f32) -> Tb {
    let Some((p, a)) = text::math_glyph(c) else { return Tb { w: 50.0 * k, ..Default::default() } };
    let mut t = Tb { w: a * k, up: 45.0 * k, ..Default::default() };
    if let Some(p) = p {
        t.up = -p.bounds().top() * k;
        t.down = p.bounds().bottom().max(0.0) * k;
        t.items.push((p, Transform::from_scale(k, k)));
    }
    t
}
fn italic(c: char) -> char {
    match c {
        'h' => 'ℎ',
        'a'..='z' => char::from_u32(0x1D44E + c as u32 - 97).unwrap(),
        'A'..='Z' => char::from_u32(0x1D434 + c as u32 - 65).unwrap(),
        'α'..='ω' => char::from_u32(0x1D6FC + c as u32 - 0x3B1).unwrap(),
        _ => c,
    }
}
fn symbol(n: &str) -> Option<char> {
    const S: &str = "alpha α beta β gamma γ delta δ epsilon ε zeta ζ eta η theta θ iota ι kappa κ lambda λ mu μ nu ν xi ξ pi π rho ρ sigma σ tau τ upsilon υ phi φ chi χ psi ψ omega ω Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Phi Φ Psi Ψ Omega Ω cdot · times × div ÷ pm ± mp ∓ leq ≤ geq ≥ neq ≠ approx ≈ equiv ≡ sim ∼ propto ∝ infty ∞ partial ∂ nabla ∇ to → rightarrow → leftarrow ← Rightarrow ⇒ iff ⇔ in ∈ notin ∉ subset ⊂ cup ∪ cap ∩ forall ∀ exists ∃ sum ∑ prod ∏ int ∫ oint ∮ ldots … cdots ⋯ hbar ℏ ell ℓ degree ° angle ∠ perp ⊥ parallel ∥ circ ∘ odot ⊙ star ⋆ emptyset ∅ therefore ∴ mapsto ↦ langle ⟨ rangle ⟩ ll ≪ gg ≫ dagger † vdots ⋮";
    let mut it = S.split(' ');
    while let (Some(a), Some(b)) = (it.next(), it.next()) {
        if a == n {
            return b.chars().next();
        }
    }
    None
}

struct Tx<'a> {
    s: Vec<char>,
    i: usize,
    depth: usize,
    _p: std::marker::PhantomData<&'a ()>,
}
impl Tx<'_> {
    fn cmd(&mut self) -> String {
        let st = self.i;
        while self.i < self.s.len() && self.s[self.i].is_ascii_alphabetic() {
            self.i += 1;
        }
        if st == self.i && self.i < self.s.len() {
            self.i += 1;
        }
        self.s[st..self.i].iter().collect()
    }
    fn raw(&mut self) -> String {
        while self.s.get(self.i) == Some(&' ') {
            self.i += 1;
        }
        if self.s.get(self.i) != Some(&'{') {
            return String::new();
        }
        let st = self.i + 1;
        while self.i < self.s.len() && self.s[self.i] != '}' {
            self.i += 1;
        }
        self.i += 1;
        self.s[st..(self.i - 1).max(st).min(self.s.len())].iter().collect()
    }
    fn arg(&mut self) -> Tb {
        while self.s.get(self.i) == Some(&' ') {
            self.i += 1;
        }
        if self.s.get(self.i) == Some(&'{') {
            self.i += 1;
            return self.row(&['}']);
        }
        self.atom().map(|a| a.0).unwrap_or_default()
    }
    /// Reads until one of `stop` (consumed) or the end.
    fn row(&mut self, stop: &[char]) -> Tb {
        let mut out = Tb::default();
        self.depth += 1;
        while self.i < self.s.len() && self.depth < 24 {
            let c = self.s[self.i];
            if stop.contains(&c) {
                self.i += 1;
                break;
            }
            if self.s[self.i..].starts_with(&['\\', '\\']) || self.s[self.i..].starts_with(&['\\', 'e', 'n', 'd']) {
                break;
            }
            let before = self.i;
            if let Some((a, op)) = self.atom() {
                let g = if op && out.w > 0.0 { 22.0 } else { 0.0 };
                out.push(a, g);
                if op && g > 0.0 {
                    out.w += 22.0;
                }
            }
            if self.i == before {
                self.i += 1;
            }
        }
        self.depth -= 1;
        out
    }
    /// One atom with its scripts, and whether it is spaced like an operator.
    fn atom(&mut self) -> Option<(Tb, bool)> {
        let c = *self.s.get(self.i)?;
        self.i += 1;
        let (mut big, mut op, mut tall) = (false, false, false);
        let mut b = match c {
            ' ' => return None,
            '{' => self.row(&['}']),
            '\\' => {
                let n = self.cmd();
                match n.as_str() {
                    "frac" => {
                        let (a, d) = (self.arg(), self.arg());
                        let k = if self.depth > 2 { 0.7 } else { 0.86 };
                        let w = a.w.max(d.w) * k + 14.0;
                        let mut t = Tb::default();
                        let (ay, dy) = (-30.0 - a.down * k - 12.0, -20.0 + d.up * k + 6.0);
                        let (ax, dx) = ((w - a.w * k) / 2.0, (w - d.w * k) / 2.0);
                        t.put(a, ax, ay, k);
                        t.put(d, dx, dy, k);
                        t.rule(0.0, -28.0, w, 4.5);
                        t.w = w;
                        let mut o = Tb::default();
                        o.put(t, 5.0, 0.0, 1.0);
                        o.w += 5.0;
                        o
                    }
                    "sqrt" => {
                        let a = self.arg();
                        let (u, d, w) = (a.up.max(60.0) + 14.0, a.down.max(4.0) + 4.0, a.w);
                        let mut t = Tb::default();
                        t.put(a, 52.0, 0.0, 1.0);
                        t.draw(&[[4.0, -28.0], [16.0, -34.0], [32.0, d], [50.0, -u], [58.0 + w, -u]], 4.5);
                        t.w = 62.0 + w;
                        t.up = u + 3.0;
                        t.down = d;
                        t
                    }
                    "vec" | "hat" | "bar" => {
                        let a = self.arg();
                        let (u, w) = (a.up + 10.0, a.w);
                        let mut t = Tb::default();
                        t.put(a, 0.0, 0.0, 1.0);
                        match n.as_str() {
                            "vec" => t.draw(&[[4.0, -u], [w, -u], [w - 12.0, -u - 8.0], [w, -u], [w - 12.0, -u + 8.0]], 4.0),
                            "hat" => t.draw(&[[w * 0.2, -u], [w * 0.55, -u - 14.0], [w * 0.9, -u]], 4.0),
                            _ => t.rule(2.0, -u, w - 2.0, 4.0),
                        }
                        t.up = u + 14.0;
                        t
                    }
                    "text" | "mathrm" => {
                        let mut t = Tb::default();
                        for c in self.raw().chars() {
                            t.push(if c == ' ' { Tb { w: 28.0, ..Default::default() } } else { glyph(c, 1.0) }, 0.0);
                        }
                        t
                    }
                    "begin" => {
                        let env = self.raw();
                        let mut rows: Vec<Vec<Tb>> = vec![vec![]];
                        while self.i < self.s.len() {
                            let cell = self.row(&['&']);
                            rows.last_mut().unwrap().push(cell);
                            if self.s[self.i.min(self.s.len())..].starts_with(&['\\', '\\']) {
                                self.i += 2;
                                rows.push(vec![]);
                            } else if self.s[self.i.min(self.s.len())..].starts_with(&['\\', 'e']) {
                                self.i += 4;
                                self.raw();
                                break;
                            }
                        }
                        rows.retain(|r| r.iter().any(|c| c.w > 0.0));
                        let nc = rows.iter().map(Vec::len).max().unwrap_or(0);
                        let cw: Vec<f32> = (0..nc).map(|j| rows.iter().filter_map(|r| r.get(j)).map(|c| c.w).fold(0.0, f32::max)).collect();
                        let rh: Vec<(f32, f32)> = rows.iter().map(|r| r.iter().fold((68.0f32, 24.0f32), |m, c| (m.0.max(c.up), m.1.max(c.down)))).collect();
                        let h: f32 = rh.iter().map(|r| r.0 + r.1 + 10.0).sum();
                        let mut t = Tb::default();
                        let mut y = -h / 2.0 - 25.0;
                        for (r, (u, d)) in rows.into_iter().zip(&rh) {
                            y += u + 5.0;
                            let mut x = 24.0;
                            for (j, c) in r.into_iter().enumerate() {
                                let cx = x + (cw[j] - c.w) / 2.0;
                                t.put(c, cx, y, 1.0);
                                x += cw[j] + 50.0;
                            }
                            y += d + 5.0;
                        }
                        let w = 24.0 + cw.iter().sum::<f32>() + 50.0 * nc.saturating_sub(1) as f32 + 24.0;
                        let (a, z) = (-h / 2.0 - 27.0, h / 2.0 - 23.0);
                        let arc = |x: f32, s: f32| -> Vec<Pt> { (0..=20).map(|i| { let v = i as f32 / 20.0; [x + s * 16.0 * (1.0 - (v * std::f32::consts::PI).sin()), a + (z - a) * v] }).collect() };
                        match env.as_str() {
                            "pmatrix" => { t.draw(&arc(2.0, 1.0), 4.5); t.draw(&arc(w - 2.0, -1.0), 4.5) }
                            "vmatrix" => { t.rule(4.0, a, 4.5, z - a); t.rule(w - 8.0, a, 4.5, z - a) }
                            "bmatrix" => { t.draw(&[[18.0, a], [5.0, a], [5.0, z], [18.0, z]], 4.5); t.draw(&[[w - 18.0, a], [w - 5.0, a], [w - 5.0, z], [w - 18.0, z]], 4.5) }
                            _ => {}
                        }
                        t.w = w;
                        t.up = -a;
                        t.down = z;
                        t
                    }
                    "sum" | "prod" | "int" | "oint" => {
                        big = matches!(n.as_str(), "sum" | "prod");
                        tall = !big;
                        let mut g = glyph(symbol(&n).unwrap(), 1.55);
                        let mut t = Tb::default();
                        let shift = (g.down - g.up) / -2.0 - 25.0;
                        g.w += 6.0;
                        t.put(g, 4.0, shift, 1.0);
                        t.w += 10.0;
                        t
                    }
                    "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "lim" | "max" | "min" | "det" => {
                        big = matches!(n.as_str(), "lim" | "max" | "min");
                        let mut t = Tb::default();
                        n.chars().for_each(|c| t.push(glyph(c, 1.0), 0.0));
                        t.w += 14.0;
                        t
                    }
                    "," | ";" | ":" => Tb { w: 20.0, ..Default::default() },
                    "quad" => Tb { w: 100.0, ..Default::default() },
                    "left" | "right" => return self.atom(),
                    "{" | "}" | "|" | "%" | "$" | "_" | "&" => glyph(n.chars().next().unwrap(), 1.0),
                    _ => match symbol(&n) {
                        Some(c) => {
                            op = !c.is_alphabetic() && !"∞∂∇…⋯∅°∠⟨⟩ℏ†⋮".contains(c);
                            glyph(italic(c), 1.0)
                        }
                        // Unknown commands show their name, so mistakes are visible.
                        None => { let mut t = Tb::default(); n.chars().for_each(|c| t.push(glyph(c, 1.0), 0.0)); t }
                    },
                }
            }
            '-' => { op = true; glyph('−', 1.0) }
            '*' => { op = true; glyph('∗', 1.0) }
            '=' | '+' | '<' | '>' => { op = true; glyph(c, 1.0) }
            '\'' => glyph('′', 1.0),
            '^' | '_' => { self.i -= 1; Tb::default() }
            _ => glyph(italic(c), 1.0),
        };
        let (mut sup, mut sub) = (None, None);
        loop {
            match self.s.get(self.i) {
                Some('^') if sup.is_none() => { self.i += 1; sup = Some(self.arg()) }
                Some('_') if sub.is_none() => { self.i += 1; sub = Some(self.arg()) }
                _ => break,
            }
        }
        if sup.is_some() || sub.is_some() {
            let k = 0.66;
            let (u, d, w) = (b.up, b.down, b.w);
            let (dx, sx) = if tall { (-12.0, -52.0) } else { (4.0, 2.0) };
            if big {
                let full = [Some(w), sup.as_ref().map(|s| s.w * k), sub.as_ref().map(|s| s.w * k)].into_iter().flatten().fold(0.0, f32::max);
                let mut t = Tb::default();
                t.put(b, (full - w) / 2.0, 0.0, 1.0);
                if let Some(s) = sup { let y = -u - 10.0 - s.down * k; let x = (full - s.w * k) / 2.0; t.put(s, x, y, k) }
                if let Some(s) = sub { let y = d + 10.0 + s.up * k; let x = (full - s.w * k) / 2.0; t.put(s, x, y, k) }
                b = t;
                b.w += 8.0;
            } else {
                if let Some(s) = sup { let y = -(u - 26.0).max(36.0); b.put(s, w + dx, y, k) }
                if let Some(s) = sub { let y = (d + 8.0).max(18.0); b.put(s, w + sx, y, k) }
                b.w += 4.0;
            }
        }
        Some((b, op))
    }
}
fn typeset(s: &str) -> Tb {
    Tx { s: s.chars().take(4000).collect(), i: 0, depth: 0, _p: Default::default() }.row(&[])
}

pub fn formula(cv: &mut Pixmap, m: &Math, cx: &Cx, an: [f64; 2]) -> Bx {
    let t = typeset(&m.tex);
    let k = m.size.get(&cx.c) as f32 / 100.0;
    let (w, h) = (t.w * k, (t.up + t.down) * k);
    let ax = match m.align { Align::Left => 0.0, Align::Right => 1.0, Align::Center => an[0] as f32 };
    let b = Bx { tf: cx.tf.pre_translate(-ax * w, -(an[1] as f32) * h), w, h };
    let tf = b.tf.pre_scale(k, k).pre_translate(0.0, t.up);
    let c = cx.col(&m.color);
    let pr = m.progress.get(&cx.c) as f32;
    for (p, q) in &t.items {
        // Pieces fade in as the reveal passes their left edge.
        let x = p.bounds().transform(*q).map(|b| b.left()).unwrap_or(0.0) / t.w.max(1.0);
        let a = if pr >= 1.0 { 1.0 } else { ((pr * 1.12 - x) / 0.1).clamp(0.0, 1.0) };
        if a > 0.0 {
            fill(cv, p, &solid(c, a * cx.alpha), tf.pre_concat(*q));
        }
    }
    if pr > 0.0 {
        Cx { moving: cx.moving || pr < 1.0, ..*cx }.mark("math", &b.tf, [0.0, 0.0, w, h], &m.tex, c, 100.0 * k, vec![]);
    }
    b
}

struct Fx<'a> {
    c: &'a Ctx<'a>,
    x: f64,
    y: f64,
}
impl expr::Env for Fx<'_> {
    fn var(&self, n: &str) -> Option<f64> {
        match n {
            "x" | "u" => Some(self.x),
            "y" => Some(self.y),
            _ => expr::Env::var(self.c, n),
        }
    }
    fn audio(&self, a: &str, b: &str) -> f64 {
        expr::Env::audio(self.c, a, b)
    }
    fn seed(&self) -> u64 {
        self.c.seed
    }
}

pub fn plot(cv: &mut Pixmap, k: &Plot, cx: &Cx, w: f32, h: f32) {
    let c = &cx.c;
    let (x0, x1, y0, y1) = (k.x_min.get(c), k.x_max.get(c), k.y_min.get(c), k.y_max.get(c));
    let (sw, sh) = ((x1 - x0).max(1e-9), (y1 - y0).max(1e-9));
    let px = |x: f64, y: f64| -> Pt { [((x - x0) / sw) as f32 * w, h - ((y - y0) / sh) as f32 * h] };
    let base = cx.col(&k.color);
    let sz = k.size as f32;
    let fm = |v: f64| if v.fract().abs() < 1e-9 { format!("{v:.0}") } else { format!("{v:.2}").trim_end_matches('0').to_string() }.replace('-', "−");
    let txt = |cv: &mut Pixmap, s: &str, col: Rgba, al: f32, a: f32, x: f32, y: f32| label(cv, cx, &Label { text: s, font: "body", weight: 400, size: sz, align: al, color: col, alpha: a }, x, y, cx.tf);
    let (tx, ty) = (ticks(x0, x1, 10), ticks(y0, y1, 6));
    if k.grid {
        tx.iter().for_each(|t| poly(cv, &[px(*t, y0), px(*t, y1)], false, base, 0.22, 1.5, cx.tf));
        ty.iter().for_each(|t| poly(cv, &[px(x0, *t), px(x1, *t)], false, base, 0.22, 1.5, cx.tf));
    }
    let (ax, ay) = (0f64.clamp(x0, x1), 0f64.clamp(y0, y1));
    if k.axes {
        poly(cv, &[px(x0, ay), px(x1, ay)], false, base, 1.0, 3.0, cx.tf);
        poly(cv, &[px(ax, y0), px(ax, y1)], false, base, 1.0, 3.0, cx.tf);
    }
    if k.ticks {
        for t in tx.iter().filter(|t| t.abs() > 1e-9 && **t > x0 && **t < x1) {
            let p = px(*t, ay);
            txt(cv, &fm(*t), base, 0.0, 1.0, p[0], (p[1] + sz * 0.9).min(h - sz * 0.4));
        }
        for t in ty.iter().filter(|t| t.abs() > 1e-9 && **t > y0 && **t < y1) {
            let p = px(ax, *t);
            let s = fm(*t);
            if p[0] < sz * 2.5 { txt(cv, &s, base, -1.0, 1.0, p[0] + sz * 0.5, p[1]) } else { txt(cv, &s, base, 1.0, 1.0, p[0] - sz * 0.5, p[1]) };
        }
    }
    let ev = |f: &str, x: f64, y: f64| if f.is_empty() { 0.0 } else { expr::eval_str(f, &Fx { c, x, y }) };
    let inside = |p: &Pt| p[1] > -h && p[1] < h * 2.0;
    let arrow = |cv: &mut Pixmap, a: Pt, b: Pt, col: Rgba, al: f32, wd: f32| {
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        if l < 1.0 {
            return;
        }
        let d = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        let z = (wd * 4.0).min(l * 0.6);
        poly(cv, &[a, [b[0] - d[0] * z * 0.8, b[1] - d[1] * z * 0.8]], false, col, al, wd, cx.tf);
        if let Some(p) = build(&[(vec![b, [b[0] - d[0] * z - d[1] * z * 0.5, b[1] - d[1] * z + d[0] * z * 0.5], [b[0] - d[0] * z + d[1] * z * 0.5, b[1] - d[1] * z - d[0] * z * 0.5]], true)]) {
            fill(cv, &p, &solid(col, al), cx.tf);
        }
    };
    for it in &k.items {
        let (col, a, g) = (cx.col(&it.color), it.opacity.get(c) as f32, it.progress.get(c).clamp(0.0, 1.0));
        if a <= 0.0 || g <= 0.0 {
            continue;
        }
        let (fa, fb) = (it.from.as_ref().map(|v| v.get(c)).unwrap_or(x0), it.to.as_ref().map(|v| v.get(c)).unwrap_or(x1));
        let wd = it.width as f32;
        let n = 400;
        let at = |i: usize| fa + (fb - fa) * g * i as f64 / n as f64;
        let mut tag: Option<Pt> = None;
        match it.kind {
            PlotKind::Function | PlotKind::Param => {
                let pts: Vec<Pt> = (0..=n).map(|i| { let u = at(i); if it.kind == PlotKind::Param { px(ev(&it.f, u, 0.0), ev(&it.g, u, 0.0)) } else { px(u, ev(&it.f, u, 0.0)) } }).collect();
                // Split where the curve leaves the plane or jumps across a pole.
                let mut runs: Vec<Poly> = vec![(vec![], false)];
                for p in &pts {
                    let jump = runs.last().unwrap().0.last().is_some_and(|q| (q[1] - p[1]).abs() > h * 1.2);
                    if !inside(p) || jump {
                        runs.push((vec![], false));
                    }
                    if inside(p) {
                        runs.last_mut().unwrap().0.push(*p);
                    }
                }
                runs.retain(|r| r.0.len() > 1);
                if let Some(p) = build(&runs) {
                    let s = tiny_skia::Stroke { width: wd, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, dash: if it.dash { tiny_skia::StrokeDash::new(vec![wd * 3.0, wd * 3.0], 0.0) } else { None }, ..Default::default() };
                    cv.stroke_path(&p, &solid(col, a), &s, cx.tf, None);
                }
                tag = pts.iter().rev().find(|p| p[1] > sz * 1.5 && p[1] < h - sz && p[0] < w - sz * 2.0).map(|p| [p[0], p[1] - sz * 1.7]);
            }
            PlotKind::Area => {
                let mut p: Vec<Pt> = (0..=n).map(|i| px(at(i), ev(&it.f, at(i), 0.0))).collect();
                p.extend((0..=n).rev().map(|i| px(at(i), ev(&it.g, at(i), 0.0))));
                if let Some(q) = build(&[(p, true)]) {
                    fill(cv, &q, &solid(col, a * 0.38), cx.tf);
                }
                let m = (fa + fb) / 2.0;
                tag = Some(px(m, ev(&it.f, m, 0.0) / 2.0));
            }
            PlotKind::Riemann => {
                let m = it.count.get(c).round().clamp(1.0, 400.0) as usize;
                let dx = (fb - fa) / m as f64;
                for i in 0..((m as f64 * g).ceil() as usize).min(m) {
                    let x = fa + dx * i as f64;
                    let (p, q) = (px(x, ev(&it.f, x + dx / 2.0, 0.0)), px(x + dx, 0.0));
                    let (t, bt) = (p[1].min(q[1]), p[1].max(q[1]));
                    rect(cv, p[0], t, q[0] - p[0], bt - t, 0.0, &solid(col, a * 0.45), cx.tf);
                    if q[0] - p[0] > 5.0 {
                        poly(cv, &[[p[0], t], [q[0], t], [q[0], bt], [p[0], bt]], true, col, a, 2.0, cx.tf);
                    }
                }
            }
            PlotKind::Tangent => {
                let x = fa;
                let e = 1e-4;
                let (y, m) = (ev(&it.f, x, 0.0), (ev(&it.f, x + e, 0.0) - ev(&it.f, x - e, 0.0)) / (2.0 * e));
                let r = sw * 0.17 * g / (1.0 + (m * sw / sh * h as f64 / w as f64).powi(2)).sqrt();
                poly(cv, &[px(x - r, y - m * r), px(x + r, y + m * r)], false, col, a, wd, cx.tf);
                let p = px(x, y);
                circle(cv, p[0], p[1], wd * 1.8, &solid(col, a), cx.tf);
                tag = Some([p[0], p[1] - sz * 1.6]);
            }
            PlotKind::Point => {
                for q in &it.points {
                    let p = px(q[0].get(c), q[1].get(c));
                    circle(cv, p[0], p[1], wd * 2.0 * g as f32, &solid(col, a), cx.tf);
                    tag = Some([p[0], p[1] - sz * 1.1]);
                }
            }
            PlotKind::Vector => {
                let v: Vec<[f64; 2]> = it.points.iter().map(|q| [q[0].get(c), q[1].get(c)]).collect();
                let (s, e) = match v.as_slice() { [e] => ([0.0, 0.0], *e), [s, e, ..] => (*s, *e), _ => continue };
                let e = [s[0] + (e[0] - s[0]) * g, s[1] + (e[1] - s[1]) * g];
                let p = px(e[0], e[1]);
                arrow(cv, px(s[0], s[1]), p, col, a, wd);
                tag = Some([p[0] + sz, p[1] - sz * 0.7]);
            }
            PlotKind::Polygon => {
                let v: Vec<Pt> = it.points.iter().map(|q| px(q[0].get(c), q[1].get(c))).collect();
                if let Some(q) = build(&[(v.clone(), true)]) {
                    fill(cv, &q, &solid(col, a * 0.3 * g as f32), cx.tf);
                }
                if let Some(q) = build(&trim(&[(v.clone(), true)], 0.0, g as f32)) {
                    line(cv, &q, &solid(col, a), wd, cx.tf);
                }
                let m = v.len().max(1) as f32;
                tag = Some(v.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / m, s[1] + p[1] / m]));
            }
            PlotKind::Field => {
                let (nx, ny) = (20, (20.0 * h / w).ceil() as usize);
                let v: Vec<([f64; 2], [f64; 2])> = (0..nx * ny).map(|i| { let p = [x0 + sw * ((i % nx) as f64 + 0.5) / nx as f64, y0 + sh * ((i / nx) as f64 + 0.5) / ny as f64]; (p, [ev(&it.f, p[0], p[1]), ev(&it.g, p[0], p[1])]) }).collect();
                let mx = v.iter().map(|q| q.1[0].hypot(q.1[1])).fold(1e-9, f64::max);
                let cell = w / nx as f32;
                for (p, d) in &v {
                    let l = d[0].hypot(d[1]);
                    let (u, s) = ((l / mx).powf(0.4) as f32, px(p[0], p[1]));
                    if l > 1e-9 {
                        let r = cell * 0.42 * u * g as f32;
                        let q = [(d[0] / l) as f32 * r, -(d[1] / l) as f32 * r];
                        arrow(cv, [s[0] - q[0], s[1] - q[1]], [s[0] + q[0], s[1] + q[1]], col, a * (0.3 + 0.7 * u), wd * 0.6);
                    }
                }
            }
        }
        if let (Some(p), false) = (tag, it.label.is_empty()) {
            txt(cv, &it.label, col, 0.0, a * ((g as f32 - 0.6) / 0.4).clamp(0.0, 1.0), p[0], p[1]);
        }
    }
    cx.mark("plot", &cx.tf, [0.0, 0.0, w, h], "", base, 0.0, vec![]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typesets_without_panicking() {
        let a = typeset(r"\frac{1}{\sqrt{2\pi}} \int_0^\infty e^{-x^2} dx = \sum_{n=1}^{N} \alpha_n");
        assert!(a.items.len() > 18 && a.w > 500.0 && a.up > 60.0 && a.down > 20.0);
        assert!(typeset(r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix} x").items.len() >= 7);
        for bad in ["\\", "{", "}}}", "^", "_^", "\\frac", "\\begin{bmatrix} 1 &", "\\sqrt{", &"{".repeat(300), "\\left("] {
            typeset(bad);
        }
    }
}
