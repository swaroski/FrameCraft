//! Animated values: constants, expressions and keyframes with easing.
use crate::expr;
use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};
use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;

/// Supplies audio analysis to expressions: (track, band, project time) -> 0..1.
pub type AudioFn<'a> = &'a (dyn Fn(&str, &str, f64) -> f64 + Sync);

/// Everything an animated value may depend on.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// Seconds since the scene started.
    pub t: f64,
    /// Scene duration.
    pub dur: f64,
    /// Seconds since the project started.
    pub gt: f64,
    pub w: f64,
    pub h: f64,
    /// Index within a stagger or repeat.
    pub i: f64,
    pub n: f64,
    pub seed: u64,
    pub audio: Option<AudioFn<'a>>,
}

impl Ctx<'_> {
    pub fn at(self, t: f64) -> Self {
        Ctx { t, gt: self.gt + t - self.t, ..self }
    }
}

pub const VARS: [&str; 12] = ["t", "p", "T", "dur", "w", "h", "i", "n", "x", "y", "pi", "tau"];

impl expr::Env for Ctx<'_> {
    fn var(&self, n: &str) -> Option<f64> {
        Some(match n {
            "t" => self.t,
            "p" => if self.dur > 0.0 { self.t / self.dur } else { 0.0 },
            "T" => self.gt,
            "dur" => self.dur,
            "w" => self.w,
            "h" => self.h,
            "i" => self.i,
            "n" => self.n,
            _ => return None,
        })
    }
    fn audio(&self, track: &str, band: &str) -> f64 {
        self.audio.map(|f| f(track, band, self.gt)).unwrap_or(0.0)
    }
    fn seed(&self) -> u64 {
        self.seed
    }
}

/// Eases 0..1. Accepts names such as `outCubic`, `inOutExpo`, `spring`, `spring(180,12)`,
/// `cubic(.2,.8,.2,1)`, `steps(4)` and `hold`.
pub fn ease(name: &str, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    if let Some((f, rest)) = name.split_once('(') {
        let a: Vec<f64> = rest.trim_end_matches(')').split(',').filter_map(|v| v.trim().parse().ok()).collect();
        return match (f, a.as_slice()) {
            ("steps", [n, ..]) if *n >= 1.0 => (x * n).floor() / n,
            ("spring", [k, d, ..]) => spring(x, *k, *d),
            ("cubic", [a, b, c, d]) => bezier(x, *a, *b, *c, *d),
            _ => x,
        };
    }
    let (mode, base) = if let Some(b) = name.strip_prefix("inOut") {
        (2, b)
    } else if let Some(b) = name.strip_prefix("in") {
        (0, b)
    } else if let Some(b) = name.strip_prefix("out") {
        (1, b)
    } else {
        return match name {
            "hold" => 0.0,
            "spring" => spring(x, 170.0, 14.0),
            "smooth" => x * x * (3.0 - 2.0 * x),
            "smoother" => x * x * x * (x * (x * 6.0 - 15.0) + 10.0),
            _ => x,
        };
    };
    let f = |x: f64| -> f64 {
        match base {
            "Sine" => 1.0 - (x * std::f64::consts::FRAC_PI_2).cos(),
            "Quad" => x * x,
            "Cubic" => x.powi(3),
            "Quart" => x.powi(4),
            "Quint" => x.powi(5),
            "Expo" => ((10.0 * (x - 1.0)).exp2() - 2f64.powi(-10)) / (1.0 - 2f64.powi(-10)),
            "Circ" => 1.0 - (1.0 - x * x).sqrt(),
            "Back" => x * x * (2.70158 * x - 1.70158),
            "Elastic" => -(10.0 * x - 10.0).exp2() * ((x * 10.0 - 10.75) * std::f64::consts::TAU / 3.0).sin(),
            "Bounce" => {
                let y = 1.0 - x;
                let b = |y: f64, o: f64, a: f64| 7.5625 * (y - o) * (y - o) + a;
                1.0 - if y < 1.0 / 2.75 { b(y, 0.0, 0.0) } else if y < 2.0 / 2.75 { b(y, 1.5 / 2.75, 0.75) } else if y < 2.5 / 2.75 { b(y, 2.25 / 2.75, 0.9375) } else { b(y, 2.625 / 2.75, 0.984375) }
            }
            _ => x,
        }
    };
    match mode {
        0 => f(x),
        1 => 1.0 - f(1.0 - x),
        _ => if x < 0.5 { f(2.0 * x) / 2.0 } else { 1.0 - f(2.0 - 2.0 * x) / 2.0 },
    }
}

pub fn ease_known(name: &str) -> bool {
    const B: [&str; 10] = ["Sine", "Quad", "Cubic", "Quart", "Quint", "Expo", "Circ", "Back", "Elastic", "Bounce"];
    if let Some((f, rest)) = name.split_once('(') {
        let n = rest.trim_end_matches(')').split(',').filter(|v| v.trim().parse::<f64>().is_ok()).count();
        return rest.ends_with(')') && matches!((f, n), ("steps", 1) | ("spring", 2) | ("cubic", 4));
    }
    matches!(name, "linear" | "hold" | "spring" | "smooth" | "smoother") || ["inOut", "in", "out"].iter().any(|p| name.strip_prefix(p).is_some_and(|b| B.contains(&b)))
}

/// Damped spring from 0 to 1 over a normalised second, blended so it lands exactly on 1.
fn spring(x: f64, k: f64, d: f64) -> f64 {
    let w0 = k.max(1.0).sqrt();
    let z = (d / (2.0 * w0)).clamp(0.05, 0.999);
    let wd = w0 * (1.0 - z * z).sqrt();
    let y = 1.0 - (-z * w0 * x).exp() * ((wd * x).cos() + z * w0 / wd * (wd * x).sin());
    let s = ((x - 0.85) / 0.15).clamp(0.0, 1.0);
    y + (1.0 - y) * s * s * (3.0 - 2.0 * s)
}

fn bezier(x: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let b = |a: f64, c: f64, s: f64| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * c * s * s * (1.0 - s) + s.powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..30 {
        let m = (lo + hi) / 2.0;
        if b(x1, x2, m) < x { lo = m } else { hi = m }
    }
    b(y1, y2, lo)
}

/// One keyframe, written `[time, value]` or `[time, value, "ease"]`. The ease shapes the approach to this key.
#[derive(Debug, Clone, PartialEq)]
pub struct Key<V> {
    pub t: f64,
    pub v: V,
    pub ease: Option<String>,
}

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Key<V> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum K<V> {
            Three(f64, V, String),
            Two(f64, V),
            Obj { t: f64, v: V, ease: Option<String> },
        }
        Ok(match K::deserialize(d).map_err(|_| D::Error::custom("keyframe must be [time, value] or [time, value, \"ease\"]"))? {
            K::Three(t, v, e) => Key { t, v, ease: Some(e) },
            K::Two(t, v) => Key { t, v, ease: None },
            K::Obj { t, v, ease } => Key { t, v, ease },
        })
    }
}
impl<V: Serialize> Serialize for Key<V> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.ease {
            Some(e) => (self.t, &self.v, e).serialize(s),
            None => (self.t, &self.v).serialize(s),
        }
    }
}

/// Finds the surrounding keys and eased fraction at `t`.
fn segment<V>(k: &[Key<V>], t: f64) -> Option<(&V, &V, f64)> {
    let last = k.last()?;
    if t >= last.t {
        return Some((&last.v, &last.v, 0.0));
    }
    let j = k.iter().position(|x| x.t > t)?;
    if j == 0 {
        return Some((&k[0].v, &k[0].v, 0.0));
    }
    let (a, b) = (&k[j - 1], &k[j]);
    Some((&a.v, &b.v, ease(b.ease.as_deref().unwrap_or("inOutCubic"), (t - a.t) / (b.t - a.t).max(1e-9))))
}

/// Animated number.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Num {
    Const(f64),
    Expr(String),
    Keys(Vec<Key<f64>>),
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde_json::Value;
        let v = Value::deserialize(d)?;
        match v {
            Value::Number(n) => Ok(Num::Const(n.as_f64().unwrap_or(0.0))),
            Value::String(s) => {
                let body = s.trim().trim_end_matches('%');
                let ast = expr::parse(body).map_err(|e| D::Error::custom(format!("bad expression \"{s}\": {e}")))?;
                let mut names = vec![];
                expr::vars(&ast, &mut names);
                if let Some(b) = names.iter().find(|n| !VARS.contains(&n.as_str()) && *n != "e") {
                    return Err(D::Error::custom(format!("unknown variable '{b}' in \"{s}\" (available: {})", VARS.join(", "))));
                }
                Ok(Num::Expr(s))
            }
            Value::Array(_) => {
                let k: Vec<Key<f64>> = serde_json::from_value(v).map_err(D::Error::custom)?;
                check_keys(&k).map_err(D::Error::custom)?;
                Ok(Num::Keys(k))
            }
            o => Err(D::Error::custom(format!("expected a number, an expression string or keyframes, got {o}"))),
        }
    }
}

fn check_keys<V>(k: &[Key<V>]) -> Result<(), String> {
    if k.is_empty() {
        return Err("keyframe list is empty".into());
    }
    if k.windows(2).any(|w| w[1].t < w[0].t) {
        return Err("keyframe times must increase".into());
    }
    match k.iter().filter_map(|k| k.ease.as_ref()).find(|e| !ease_known(e)) {
        Some(e) => Err(format!("unknown ease \"{e}\"")),
        None => Ok(()),
    }
}

impl JsonSchema for Num {
    fn schema_name() -> Cow<'static, str> {
        "Num".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Animated number: a constant, an expression string such as \"sin(t*2)*10\" or \"50%\", or keyframes [[time, value, \"ease\"?], ...] in scene seconds.",
            "anyOf": [
                {"type": "number"},
                {"type": "string"},
                {"type": "array", "minItems": 1, "items": {"type": "array", "minItems": 2, "maxItems": 3, "prefixItems": [{"type": "number"}, {"type": "number"}, {"type": "string"}]}}
            ]
        })
    }
}

impl From<f64> for Num {
    fn from(v: f64) -> Self {
        Num::Const(v)
    }
}

impl Num {
    pub fn get(&self, c: &Ctx) -> f64 {
        self.rel(c, 100.0)
    }
    /// Evaluates with `"50%"` meaning half of `full`.
    pub fn rel(&self, c: &Ctx, full: f64) -> f64 {
        match self {
            Num::Const(v) => *v,
            Num::Expr(s) => match s.trim().strip_suffix('%') {
                Some(b) => expr::eval_str(b, c) / 100.0 * full,
                None => expr::eval_str(s, c),
            },
            Num::Keys(k) => segment(k, c.t).map(|(a, b, f)| a + (b - a) * f).unwrap_or(0.0),
        }
    }
    pub fn is_static(&self) -> bool {
        matches!(self, Num::Const(_)) || matches!(self, Num::Keys(k) if k.len() == 1)
    }
}

/// Animated colour: `"#rrggbb"`, `"#rrggbbaa"`, a brand colour name, or keyframes of those.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Col {
    Const(String),
    Keys(Vec<Key<String>>),
}

impl<'de> Deserialize<'de> for Col {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum C {
            S(String),
            K(Vec<Key<String>>),
        }
        match C::deserialize(d).map_err(|_| D::Error::custom("expected a colour string or colour keyframes"))? {
            C::S(s) => Ok(Col::Const(s)),
            C::K(k) => check_keys(&k).map(|_| Col::Keys(k)).map_err(D::Error::custom),
        }
    }
}
impl JsonSchema for Col {
    fn schema_name() -> Cow<'static, str> {
        "Col".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Colour: \"#rrggbb\", \"#rrggbbaa\", a brand colour name (bg, fg, accent, ...), or keyframes [[time, colour, \"ease\"?], ...].",
            "anyOf": [{"type": "string"}, {"type": "array", "minItems": 1, "items": {"type": "array"}}]
        })
    }
}
impl From<&str> for Col {
    fn from(v: &str) -> Self {
        Col::Const(v.into())
    }
}

pub type Rgba = [f32; 4];

pub fn hex(s: &str) -> Option<Rgba> {
    let h = s.strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    let full: String = if h.len() == 3 || h.len() == 4 { h.chars().flat_map(|c| [c, c]).collect() } else { h.into() };
    if full.len() != 6 && full.len() != 8 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(full.get(i..i + 2)?, 16).ok().map(|v| v as f32 / 255.0);
    Some([b(0)?, b(2)?, b(4)?, if full.len() == 8 { b(6)? } else { 1.0 }])
}

impl Col {
    /// `look` maps a name to a hex string.
    pub fn get(&self, c: &Ctx, look: &dyn Fn(&str) -> Rgba) -> Rgba {
        match self {
            Col::Const(s) => look(s),
            Col::Keys(k) => segment(k, c.t)
                .map(|(a, b, f)| {
                    let (a, b) = (look(a), look(b));
                    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f as f32)
                })
                .unwrap_or([0.0; 4]),
        }
    }
    pub fn names(&self) -> Vec<&str> {
        match self {
            Col::Const(s) => vec![s],
            Col::Keys(k) => k.iter().map(|k| k.v.as_str()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub fn ctx(t: f64) -> Ctx<'static> {
        Ctx { t, dur: 10.0, gt: t, w: 1920.0, h: 1080.0, i: 0.0, n: 1.0, seed: 1, audio: None }
    }
    #[test]
    fn keys_exprs_and_eases() {
        let n: Num = serde_json::from_str(r#"[[1,0],[2,10,"linear"],[3,10],[4,0,"hold"]]"#).unwrap();
        for (t, v) in [(0.0, 0.0), (1.5, 5.0), (2.5, 10.0), (3.9, 10.0), (4.0, 0.0), (9.0, 0.0)] {
            assert_eq!(n.get(&ctx(t)), v, "t={t}");
        }
        let n: Num = serde_json::from_str(r#""25%""#).unwrap();
        assert_eq!(n.rel(&ctx(0.0), 1920.0), 480.0);
        for bad in [r#""foo*2""#, r#"[[2,0],[1,0]]"#, r#"[[0,0],[1,1,"zoomy"]]"#, "[]", "true"] {
            assert!(serde_json::from_str::<Num>(bad).is_err(), "{bad}");
        }
        for e in ["linear", "outBack", "inOutElastic", "outBounce", "spring", "spring(200,8)", "cubic(.2,.8,.2,1)", "smoother", "inExpo", "outCirc"] {
            assert!(ease_known(e));
            assert!(ease(e, 0.001).abs() < 0.12 && (ease(e, 0.9999) - 1.0).abs() < 0.03, "{e} must be continuous at both ends");
        }
        assert_eq!(hex("#fff"), Some([1.0; 4]));
        assert_eq!(hex("#éé"), None);
    }
}
