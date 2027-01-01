//! Built-in styles, motion presets, components, templates and skills, compiled into the binary.
use crate::anim::{ease, Ctx, Key, Num};
use crate::spec::{Component, LoopMotion, Motion};
use anyhow::{Context, Result};
use include_dir::{include_dir, Dir};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

pub static DIR: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../library");

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Style {
    pub description: String,
    pub colors: BTreeMap<String, String>,
    pub fonts: BTreeMap<String, String>,
    /// Categorical colours for charts.
    pub series: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Scene effects that belong to the look. A scene with its own `effects`, even an empty list, keeps those.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finish: Vec<crate::spec::Effect>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Preset {
    pub description: String,
    /// Channels over normalised time for entrances and exits.
    #[serde(default)]
    pub keys: BTreeMap<String, Vec<Key<f64>>>,
    /// Channel expressions of `t` for loops.
    #[serde(default, rename = "loop")]
    pub looped: BTreeMap<String, String>,
    #[serde(default)]
    pub by: Option<String>,
}

/// A small drawing that `add_asset` copies into a project.
#[derive(Debug, Clone, Deserialize)]
pub struct Sticker {
    pub name: String,
    pub keywords: Vec<String>,
    pub svg: String,
}

fn file<T: for<'a> Deserialize<'a>>(name: &str) -> T {
    let f = DIR.get_file(name).unwrap_or_else(|| panic!("library/{name} is missing"));
    serde_json::from_slice(f.contents()).unwrap_or_else(|e| panic!("library/{name}: {e}"))
}

pub fn styles() -> &'static BTreeMap<String, Style> {
    static S: OnceLock<BTreeMap<String, Style>> = OnceLock::new();
    S.get_or_init(|| file("styles.json"))
}
/// Names that styles and their skills had in version 0.2 and earlier, which saved projects can still hold, and the present ones.
pub fn old_names() -> &'static BTreeMap<String, String> {
    static S: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    S.get_or_init(|| file("renamed.json"))
}
pub fn renamed(name: &str) -> &str {
    old_names().get(name).map_or(name, String::as_str)
}
pub fn presets() -> &'static BTreeMap<String, Preset> {
    static S: OnceLock<BTreeMap<String, Preset>> = OnceLock::new();
    S.get_or_init(|| file("motion.json"))
}
pub fn components() -> &'static BTreeMap<String, Component> {
    static S: OnceLock<BTreeMap<String, Component>> = OnceLock::new();
    S.get_or_init(|| file("components.json"))
}
pub fn stickers() -> &'static BTreeMap<String, Sticker> {
    static S: OnceLock<BTreeMap<String, Sticker>> = OnceLock::new();
    S.get_or_init(|| file("stickers.json"))
}
/// Names of project templates.
pub fn templates() -> Vec<String> {
    let Some(d) = DIR.get_dir("templates") else { return vec![] };
    let mut v: Vec<String> = d.files().filter_map(|f| f.path().file_stem()?.to_str().map(String::from)).collect();
    v.sort();
    v
}
pub fn template(name: &str) -> Result<&'static str> {
    DIR.get_file(format!("templates/{name}.json")).and_then(|f| f.contents_utf8()).with_context(|| format!("no template '{name}'. Available: {}", templates().join(", ")))
}

/// Offsets that motion presets add to a layer or text unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub opacity: f64,
    pub x: f64,
    pub y: f64,
    pub sx: f64,
    pub sy: f64,
    pub rotation: f64,
    pub skew: f64,
    pub blur: f64,
    pub trim: f64,
    /// Visible part of the box: left, top, right, bottom in 0..1.
    pub clip: [f64; 4],
}
impl Default for Pose {
    fn default() -> Self {
        Pose { opacity: 1.0, x: 0.0, y: 0.0, sx: 1.0, sy: 1.0, rotation: 0.0, skew: 0.0, blur: 0.0, trim: 1.0, clip: [0.0, 0.0, 1.0, 1.0] }
    }
}
pub const CHANNELS: [&str; 14] = ["opacity", "x", "y", "scale", "scaleX", "scaleY", "rotation", "skew", "blur", "trim", "left", "top", "right", "bottom"];

impl Pose {
    fn put(&mut self, ch: &str, v: f64) {
        match ch {
            "opacity" => self.opacity *= v,
            "x" => self.x += v,
            "y" => self.y += v,
            "scale" => {
                self.sx *= v;
                self.sy *= v
            }
            "scaleX" => self.sx *= v,
            "scaleY" => self.sy *= v,
            "rotation" => self.rotation += v,
            "skew" => self.skew += v,
            "blur" => self.blur += v,
            "trim" => self.trim *= v,
            "left" => self.clip[0] = self.clip[0].max(v),
            "top" => self.clip[1] = self.clip[1].max(v),
            "right" => self.clip[2] = self.clip[2].min(v),
            "bottom" => self.clip[3] = self.clip[3].min(v),
            _ => {}
        }
    }
    /// Applies an entrance (`u` 0→1) or exit (`u` 1→0).
    pub fn motion(&mut self, m: &Motion, u: f64) {
        let Some(p) = presets().get(&m.preset) else { return };
        for (ch, k) in &p.keys {
            let c = Ctx { t: u.clamp(0.0, 1.0), dur: 1.0, gt: 0.0, w: 0.0, h: 0.0, i: 0.0, n: 1.0, seed: 0, audio: None };
            let v = match &m.ease {
                // A custom ease replaces the preset's curve between its end values.
                Some(e) => k[0].v + (k[k.len() - 1].v - k[0].v) * ease(e, c.t),
                None => Num::Keys(k.clone()).get(&c),
            };
            self.put(ch, v);
        }
    }
    pub fn looped(&mut self, l: &LoopMotion, c: &Ctx) {
        let Some(p) = presets().get(&l.preset) else { return };
        let c = Ctx { t: c.t * l.speed + l.phase, ..*c };
        for (ch, e) in &p.looped {
            let v = crate::expr::eval_str(e, &c) * l.amount;
            let mult = matches!(ch.as_str(), "opacity" | "scale" | "scaleX" | "scaleY" | "trim");
            self.put(ch, if mult { 1.0 + v } else { v });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_is_consistent() {
        for (n, p) in presets() {
            assert!(!p.keys.is_empty() || !p.looped.is_empty(), "{n} is empty");
            for ch in p.keys.keys().chain(p.looped.keys()) {
                assert!(CHANNELS.contains(&ch.as_str()), "{n}: unknown channel {ch}");
            }
            for k in p.keys.values() {
                assert_eq!((k[0].t, k[k.len() - 1].t), (0.0, 1.0), "{n} must span 0..1");
                assert!(k.iter().filter_map(|k| k.ease.as_ref()).all(|e| crate::anim::ease_known(e)), "{n} ease");
            }
            // Entrances must finish at rest.
            let mut pose = Pose::default();
            pose.motion(&Motion { preset: n.clone(), ..Default::default() }, 1.0);
            assert_eq!(pose, Pose::default(), "{n} does not end at rest");
            for e in p.looped.values() {
                crate::expr::parse(e).unwrap();
            }
        }
        for (n, s) in styles() {
            for c in ["bg", "fg", "muted", "accent", "accent2", "surface"] {
                assert!(s.colors.get(c).and_then(|h| crate::anim::hex(h)).is_some(), "style {n} lacks {c}");
            }
            for f in ["display", "body", "mono", "hand"] {
                assert!(s.fonts.contains_key(f), "style {n} lacks font {f}");
            }
            assert!(s.series.len() >= 5);
        }
        for (old, new) in old_names() {
            assert!(!styles().contains_key(old) && styles().contains_key(new) && DIR.get_dir(format!("skills/{new}")).is_some(), "{old} became {new}");
        }
        for (n, s) in stickers() {
            // The renderer has no fonts for SVG text, and would leave it out without a word.
            assert!(s.svg.starts_with("<svg ") && !s.svg.contains("<text") && !s.name.is_empty(), "sticker {n}");
        }
        assert!(!components().is_empty());
    }
}
