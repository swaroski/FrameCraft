//! Loading, migrating, resolving and validating projects.
use crate::anim::{hex, Rgba};
use crate::{library, spec::*};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map as JMap, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Component as PathPart, Path, PathBuf},
};

pub const FILE: &str = "project.json";
const MAX_BYTES: u64 = 32 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// A problem found by validation or QA.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    /// Stable code such as `text.clipped`.
    pub code: String,
    /// ID path such as `scenes.intro.layers.title`.
    pub path: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    /// Edit operations that would fix it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fix: Vec<crate::ops::Op>,
}
impl Issue {
    pub fn new(severity: Severity, code: &str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Issue { severity, code: code.into(), path: path.into(), message: message.into(), time: None, fix: vec![] }
    }
}

/// A word with its time in scene seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// Speech laid out in a scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub who: String,
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub words: Vec<Word>,
    /// Synthesised or recorded audio, when available.
    pub audio: Option<PathBuf>,
    pub gain: f64,
    pub pan: f64,
}

/// Timing of one scene's speech.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneTiming {
    pub lines: Vec<Line>,
    pub marks: BTreeMap<String, f64>,
    pub end: f64,
}

/// A project on disk plus its raw JSON, which stays exactly as the author wrote it.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub dir: PathBuf,
    pub raw: Value,
    /// The one changing this is a model, an agent or automatic repair, so locked items stay as they are.
    pub guarded: bool,
}

/// Splits narration into plain text and marks. Returns (text, [(mark, word index)]).
pub fn split_marks(s: &str) -> (String, Vec<(String, usize)>) {
    let (mut out, mut marks, mut rest) = (String::new(), vec![], s);
    while let Some(a) = rest.find('[') {
        let Some(b) = rest[a..].find(']') else { break };
        out.push_str(&rest[..a]);
        marks.push((rest[a + 1..a + b].trim().to_string(), out.split_whitespace().count()));
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    (out.split_whitespace().collect::<Vec<_>>().join(" "), marks)
}

/// Approximate speaking time, used before audio exists.
pub fn estimate_seconds(text: &str, rate: f64) -> f64 {
    let syll: usize = text.split_whitespace().map(|w| (w.chars().filter(|c| c.is_alphanumeric()).count() as f64 / 3.0).ceil().max(1.0) as usize).sum();
    let pauses = text.matches(['.', '!', '?']).count() as f64 * 0.35 + text.matches([',', ';', ':']).count() as f64 * 0.15;
    (syll as f64 / 5.0 + pauses).max(0.4) / rate.max(0.3)
}

/// Spreads words over a time span by length, with pauses at punctuation.
pub fn spread_words(text: &str, start: f64, end: f64) -> Vec<Word> {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let cost = |w: &str| {
        let p = if w.ends_with(['.', '!', '?']) { 3.5 } else if w.ends_with([',', ';', ':']) { 1.8 } else { 0.0 };
        (w.chars().count() as f64 + 1.6, p)
    };
    let total: f64 = ws.iter().enumerate().map(|(i, w)| cost(w).0 + if i + 1 < ws.len() { cost(w).1 } else { 0.0 }).sum();
    let k = (end - start) / total.max(1.0);
    let mut t = start;
    ws.iter()
        .map(|w| {
            let (c, p) = cost(w);
            let r = Word { text: w.to_string(), start: t, end: (t + c * k).min(end) };
            t += (c + p) * k;
            r
        })
        .collect()
}

impl Loaded {
    pub fn open(path: &Path) -> Result<Self> {
        let file = if path.is_dir() { path.join(FILE) } else { path.to_path_buf() };
        let len = std::fs::metadata(&file).with_context(|| format!("no project at {}", file.display()))?.len();
        if len > MAX_BYTES {
            bail!("{} is larger than {} MB", file.display(), MAX_BYTES >> 20);
        }
        let raw: Value = serde_json::from_slice(&std::fs::read(&file)?).with_context(|| format!("{} is not valid JSON", file.display()))?;
        let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).canonicalize().map(plain)?;
        Ok(Loaded { dir, raw: migrate(raw)?, guarded: false })
    }
    pub fn new(dir: PathBuf, raw: Value) -> Result<Self> {
        Ok(Loaded { dir, raw: migrate(raw)?, guarded: false })
    }
    /// Writes atomically so an interrupted save cannot lose the project.
    pub fn save(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.raw)? + "\n")?;
        std::fs::rename(&tmp, self.dir.join(FILE))?;
        Ok(())
    }
    /// Typed view without speech timing: marks use estimated times.
    pub fn project(&self) -> Result<Project> {
        self.resolve(None, None)
    }
    /// Expands styles, components, data files, portrait overrides and cues.
    pub fn resolve(&self, variant: Option<&str>, timing: Option<&BTreeMap<String, SceneTiming>>) -> Result<Project> {
        let mut v = self.raw.clone();
        let root = v.as_object_mut().context("project must be a JSON object")?;
        if let Some(name) = variant {
            let size = root.get("output").and_then(|o| o.get("variants")).and_then(|x| x.get(name)).cloned().with_context(|| format!("output.variants has no \"{name}\""))?;
            for k in ["width", "height"] {
                root["output"][k] = size[k].clone();
            }
        }
        apply_style(root)?;
        load_data(root, &self.dir)?;
        let own: BTreeMap<String, Component> = root.get("components").cloned().map(serde_json::from_value).transpose().context("components")?.unwrap_or_default();
        let out: Output = root.get("output").cloned().map(serde_json::from_value).transpose().context("output")?.unwrap_or_default();
        let portrait = out.height > out.width;
        if let Some(scenes) = root.get_mut("scenes").and_then(Value::as_array_mut) {
            for s in scenes {
                let id = s.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if let Some(l) = s.get_mut("layers") {
                    expand(l, &own, portrait, 0).with_context(|| format!("scene '{id}'"))?;
                }
                let est;
                let marks = match timing.and_then(|t| t.get(&id)) {
                    Some(t) => &t.marks,
                    None => {
                        est = estimate(s);
                        &est
                    }
                };
                cues(s, marks).with_context(|| format!("scene '{id}'"))?;
            }
        }
        serde_json::from_value(v).map_err(|e| anyhow!("{e}"))
    }

    /// Resolves an asset id or relative path to a file inside the project folder.
    pub fn file(&self, p: &Project, r: &str) -> Result<PathBuf> {
        safe_join(&self.dir, p.assets.get(r).map(|a| a.src.as_str()).unwrap_or(r))
    }

    /// Validates structure and references. Never renders.
    pub fn check(&self) -> Vec<Issue> {
        let mut out = vec![];
        let p = match self.project() {
            Ok(p) => p,
            Err(e) => {
                out.push(Issue::new(Severity::Error, "schema", "", format!("{e:#}")));
                return out;
            }
        };
        unknown_fields(&self.raw, &mut out);
        validate(self, &p, &mut out);
        out
    }
}

/// Windows answers `canonicalize` with `\\?\C:\films`, which people cannot read and many programs refuse.
pub fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) { Some(s) if s.as_bytes().get(1) == Some(&b':') => s.into(), _ => p }
}

pub fn safe_join(dir: &Path, rel: &str) -> Result<PathBuf> {
    let r = Path::new(rel);
    if rel.is_empty() || r.is_absolute() || r.components().any(|c| !matches!(c, PathPart::Normal(_) | PathPart::CurDir)) {
        bail!("\"{rel}\" must be a relative path inside the project folder");
    }
    let full = dir.join(r);
    // A symlink must not lead outside the project either.
    if let Ok(real) = full.canonicalize() {
        if !real.starts_with(dir.canonicalize()?) {
            bail!("\"{rel}\" points outside the project folder");
        }
    }
    Ok(full)
}

/// Upgrades older files step by step.
pub fn migrate(mut v: Value) -> Result<Value> {
    let o = v.as_object_mut().context("project must be a JSON object")?;
    let mut ver = o.get("version").and_then(Value::as_u64).unwrap_or(VERSION as u64) as u32;
    if ver > VERSION {
        bail!("project format {ver} is newer than this build supports ({VERSION}); update the tool");
    }
    if ver == 0 {
        bail!("project format 0 does not exist");
    }
    if ver == 1 {
        // v1 kept size and rate at the top level and called narration "voiceover".
        let mut out = o.remove("output").unwrap_or_else(|| json!({}));
        for k in ["width", "height", "fps"] {
            if let Some(x) = o.remove(k) {
                out[k] = x;
            }
        }
        o.insert("output".into(), out);
        for s in o.get_mut("scenes").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(m) = s.as_object_mut() {
                if let Some(x) = m.remove("voiceover") {
                    m.insert("narration".into(), x);
                }
            }
        }
        ver = 2;
    }
    o.insert("version".into(), json!(ver));
    Ok(v)
}

fn apply_style(root: &mut JMap<String, Value>) -> Result<()> {
    let name = root.get("style").and_then(Value::as_str).unwrap_or("editorial").to_string();
    let st = library::styles().get(library::renamed(&name)).with_context(|| format!("unknown style \"{name}\". Available: {}", library::styles().keys().cloned().collect::<Vec<_>>().join(", ")))?;
    let b = root.entry("brand").or_insert_with(|| json!({}));
    for (k, src) in [("colors", &st.colors), ("fonts", &st.fonts)] {
        let m = b.as_object_mut().context("brand must be an object")?.entry(k).or_insert_with(|| json!({}));
        let m = m.as_object_mut().with_context(|| format!("brand.{k} must be an object"))?;
        for (a, v) in src {
            m.entry(a.clone()).or_insert_with(|| json!(v));
        }
    }
    let m = b["colors"].as_object_mut().unwrap();
    for (i, c) in st.series.iter().enumerate() {
        m.entry(format!("series{}", i + 1)).or_insert_with(|| json!(c));
    }
    if !st.finish.is_empty() {
        for s in root.get_mut("scenes").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            s.entry("effects").or_insert_with(|| json!(st.finish));
        }
    }
    Ok(())
}

fn load_data(root: &mut JMap<String, Value>, dir: &Path) -> Result<()> {
    for (id, d) in root.get_mut("data").and_then(Value::as_object_mut).into_iter().flatten() {
        let Some(src) = d.get("src").and_then(Value::as_str) else { continue };
        let path = safe_join(dir, src)?;
        let text = std::fs::read_to_string(&path).with_context(|| format!("data '{id}': cannot read {src}"))?;
        d["rows"] = if src.ends_with(".json") { serde_json::from_str(&text).with_context(|| format!("data '{id}'"))? } else { csv(&text) };
    }
    Ok(())
}

/// Minimal RFC 4180 reader: quoted fields, embedded commas, quotes and newlines.
pub fn csv(s: &str) -> Value {
    let (mut rows, mut row, mut cell, mut q) = (vec![], vec![], String::new(), false);
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match (q, c) {
            (true, '"') if it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            (true, '"') => q = false,
            (true, c) => cell.push(c),
            (false, '"') => q = true,
            (false, ',') => row.push(std::mem::take(&mut cell)),
            (false, '\n') => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (false, '\r') => {}
            (false, c) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    let mut it = rows.into_iter();
    let head = it.next().unwrap_or_default();
    it.filter(|r| r.iter().any(|c| !c.is_empty()))
        .map(|r| {
            let m: JMap<String, Value> = head
                .iter()
                .zip(r)
                .map(|(h, c)| (h.trim().to_string(), if c.trim().is_empty() { Value::Null } else { c.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| json!(v)).unwrap_or(json!(c)) }))
                .collect();
            Value::Object(m)
        })
        .collect()
}

/// Replaces `{{name}}` in strings. A string that is only `{{name}}` takes the parameter's own type.
pub fn substitute(v: &mut Value, params: &BTreeMap<String, Value>) {
    match v {
        Value::String(s) if s.contains("{{") => {
            if let Some(p) = s.strip_prefix("{{").and_then(|x| x.strip_suffix("}}")).and_then(|k| params.get(k.trim())) {
                *v = p.clone();
                return;
            }
            for (k, p) in params {
                let t = p.as_str().map(String::from).unwrap_or_else(|| p.to_string());
                *s = s.replace(&format!("{{{{{k}}}}}"), &t);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| substitute(x, params)),
        Value::Object(o) => o.values_mut().for_each(|x| substitute(x, params)),
        _ => {}
    }
}

fn expand(layers: &mut Value, own: &BTreeMap<String, Component>, portrait: bool, depth: usize) -> Result<()> {
    if depth > 12 {
        bail!("components or groups are nested too deeply (is a component using itself?)");
    }
    for l in layers.as_array_mut().context("layers must be a list")? {
        let Some(o) = l.as_object_mut() else { bail!("each layer must be an object") };
        if let Some(Value::Object(over)) = o.remove("portrait") {
            if portrait {
                o.extend(over);
            }
        }
        if o.get("type").and_then(Value::as_str) == Some("component") {
            let name = o.get("use").and_then(Value::as_str).unwrap_or_default().to_string();
            let c = own.get(&name).or_else(|| library::components().get(&name)).with_context(|| format!("unknown component \"{name}\". Built in: {}", library::components().keys().cloned().collect::<Vec<_>>().join(", ")))?;
            let mut params = c.params.clone();
            for (k, v) in o.remove("params").and_then(|p| p.as_object().cloned()).unwrap_or_default() {
                if !c.params.contains_key(&k) {
                    bail!("component \"{name}\" has no parameter \"{k}\". It accepts: {}", c.params.keys().cloned().collect::<Vec<_>>().join(", "));
                }
                params.insert(k, v);
            }
            let mut inner = Value::Array(c.layers.clone());
            substitute(&mut inner, &params);
            o.remove("use");
            o.insert("type".into(), json!("group"));
            o.insert("layers".into(), inner);
        }
        if let Some(c) = o.get_mut("layers") {
            expand(c, own, portrait, depth + 1)?;
        }
        if let Some(c) = o.get_mut("mask").and_then(|m| m.get_mut("layers")) {
            expand(c, own, portrait, depth + 1)?;
        }
        if let Some(f) = o.get_mut("fallback").filter(|f| f.is_object()) {
            let mut a = Value::Array(vec![f.take()]);
            expand(&mut a, own, portrait, depth + 1)?;
            *f = a[0].take();
        }
    }
    Ok(())
}

/// Lays out speech with estimated timing.
pub fn layout_speech(narration: Option<&str>, speech: &[Speech], len: &mut dyn FnMut(&Speech, &str) -> (f64, Option<PathBuf>)) -> SceneTiming {
    let mut all: Vec<Speech> = vec![];
    if let Some(n) = narration.filter(|n| !n.trim().is_empty()) {
        all.push(Speech { text: n.into(), at: Some(0.4), ..Default::default() });
    }
    all.extend(speech.iter().cloned());
    let mut out = SceneTiming::default();
    let mut cur: f64 = 0.2;
    for s in &all {
        // Sentences are timed separately so that marks and captions cannot drift.
        let (text, marks) = split_marks(&s.text);
        let mut start = s.at.unwrap_or(cur + s.gap);
        let first = out.lines.len();
        // A recording is one piece, however many sentences it holds.
        for sent in if s.asset.is_some() { vec![text.clone()] } else { sentences(&text) } {
            let (d, audio) = len(s, &sent);
            out.lines.push(Line { who: s.who.clone(), words: spread_words(&sent, start, start + d), text: sent, start, end: start + d, audio, gain: s.gain, pan: s.pan });
            start += d + 0.18;
        }
        let words: Vec<&Word> = out.lines[first..].iter().flat_map(|l| &l.words).collect();
        for (m, i) in marks {
            let t = words.get(i).map(|w| w.start).or(words.last().map(|w| w.end)).unwrap_or(start);
            out.marks.insert(m, (t * 1000.0).round() / 1000.0);
        }
        cur = out.lines.last().map(|l| l.end).unwrap_or(cur);
        out.end = out.end.max(cur);
    }
    out
}

fn sentences(s: &str) -> Vec<String> {
    let (mut out, mut cur) = (vec![], String::new());
    for w in s.split_whitespace() {
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
        let abbr = ["Mr.", "Mrs.", "Dr.", "St.", "vs.", "e.g.", "i.e.", "No."].contains(&w);
        if !abbr && w.trim_end_matches(['"', '\'', ')', '”']).ends_with(['.', '!', '?', '。', '！', '？', '।']) && cur.split_whitespace().count() >= 2 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn estimate(scene: &Value) -> BTreeMap<String, f64> {
    let sp: Vec<Speech> = scene.get("speech").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    layout_speech(scene.get("narration").and_then(Value::as_str), &sp, &mut |_, t| (estimate_seconds(t, 1.0), None)).marks
}

fn cues(v: &mut Value, marks: &BTreeMap<String, f64>) -> Result<()> {
    match v {
        Value::String(s) if s.starts_with("cue:") => {
            let body = &s[4..];
            let cut = body.find(['+', '-']).unwrap_or(body.len());
            let t = marks.get(body[..cut].trim()).with_context(|| format!("\"{s}\" refers to a mark that is not in the narration. Marks: {}", marks.keys().cloned().collect::<Vec<_>>().join(", ")))?;
            let off: f64 = if cut < body.len() { body[cut..].replace(' ', "").parse().with_context(|| format!("bad offset in \"{s}\""))? } else { 0.0 };
            *v = json!((t + off).max(0.0));
        }
        Value::Array(a) => a.iter_mut().try_for_each(|x| cues(x, marks))?,
        Value::Object(o) => o.values_mut().try_for_each(|x| cues(x, marks))?,
        _ => {}
    }
    Ok(())
}

/// Reports input keys that the typed model did not keep.
fn unknown_fields(raw: &Value, out: &mut Vec<Issue>) {
    fn walk(a: &Value, b: &Value, path: String, out: &mut Vec<Issue>) {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                for (k, v) in a {
                    match b.get(k) {
                        Some(w) => walk(v, w, format!("{path}.{k}"), out),
                        None => {
                            let near = b.keys().min_by_key(|c| distance(c, k)).filter(|c| distance(c, k) <= 2);
                            let hint = near.map(|n| format!(" Did you mean \"{n}\"?")).unwrap_or_default();
                            out.push(Issue::new(Severity::Error, "schema.unknown", path.trim_start_matches('.'), format!("unknown field \"{k}\".{hint}")));
                        }
                    }
                }
            }
            (Value::Array(a), Value::Array(b)) => a.iter().zip(b).enumerate().for_each(|(i, (x, y))| {
                let id = x.get("id").and_then(Value::as_str).map(String::from).unwrap_or(i.to_string());
                walk(x, y, format!("{path}.{id}"), out)
            }),
            _ => {}
        }
    }
    // Parse the raw file without expansion, so messages match what the author wrote.
    let mut plain = raw.clone();
    let _ = strip_cues(&mut plain);
    let mut raw2 = plain.clone();
    // `portrait` and component bodies are free-form until they are expanded.
    if let Ok(p) = serde_json::from_value::<Project>(plain) {
        if let Ok(full) = serde_json::to_value(&p) {
            if let Some(o) = raw2.as_object_mut() {
                o.remove("components");
            }
            walk(&raw2, &full, String::new(), out);
        }
    }
}
fn strip_cues(v: &mut Value) -> Result<()> {
    match v {
        Value::String(s) if s.starts_with("cue:") => *v = json!(0.0),
        Value::Array(a) => {
            a.iter_mut().try_for_each(strip_cues)?;
            // Zeroed cues may break keyframe order; only names matter here.
            if a.iter().all(|k| k.as_array().is_some_and(|k| k.len() >= 2 && k[0].is_number())) {
                for (i, k) in a.iter_mut().enumerate() {
                    k[0] = json!(i);
                }
            }
        }
        Value::Object(o) => o.values_mut().try_for_each(strip_cues)?,
        _ => {}
    }
    Ok(())
}

pub fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.to_lowercase().chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let c = (prev + (x != *y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = c;
        }
    }
    row[b.len()]
}

impl Project {
    /// Resolves a colour name, hex value or `name/percent` with opacity.
    pub fn color(&self, s: &str) -> Option<Rgba> {
        let (name, a) = match s.split_once('/') {
            Some((n, p)) => (n, p.parse::<f32>().ok()? / 100.0),
            None => (s, 1.0),
        };
        let mut c = match name {
            "white" => [1.0; 4],
            "black" => [0.0, 0.0, 0.0, 1.0],
            "transparent" | "none" => [0.0; 4],
            _ => hex(name).or_else(|| hex(self.brand.colors.get(name)?))?,
        };
        c[3] *= a;
        Some(c)
    }
    pub fn series(&self, i: usize) -> Rgba {
        let n = (1..).take_while(|k| self.brand.colors.contains_key(&format!("series{k}"))).count().max(1);
        self.color(&format!("series{}", i % n + 1)).unwrap_or([0.5, 0.5, 0.5, 1.0])
    }
    pub fn scene(&self, id: &str) -> Option<(usize, &Scene)> {
        self.scenes.iter().enumerate().find(|(_, s)| s.id == id)
    }
    /// Expands a font role to a family name.
    pub fn font<'a>(&'a self, f: &'a str) -> &'a str {
        self.brand.fonts.get(f).map(String::as_str).unwrap_or(f)
    }
}

/// Visits every colour name mentioned in a JSON tree of layers.
fn color_strings(v: &Value, key: &str, out: &mut Vec<(String, String)>) {
    const KEYS: [&str; 22] = ["color", "color2", "colors", "fill", "line", "ocean", "low", "high", "dark", "light", "top", "horizon", "ground", "sunColor", "emissionColor", "keyColor", "palette", "skin", "hair", "bottom", "shoes", "ink"];
    match v {
        Value::String(s) if KEYS.contains(&key) => out.push((key.into(), s.clone())),
        Value::Array(a) => {
            // Colour keyframes: [[time, colour, ease], ...]
            if a.len() >= 2 && a[0].is_number() && a[1].is_string() {
                if KEYS.contains(&key) {
                    out.push((key.into(), a[1].as_str().unwrap().into()));
                }
            } else {
                a.iter().for_each(|x| color_strings(x, key, out));
            }
        }
        Value::Object(o) => o.iter().for_each(|(k, x)| {
            // Free-form maps are not ours to interpret.
            if k != "props" && k != "params" {
                color_strings(x, if key == "colors" || key == "palette" { key } else { k }, out)
            }
        }),
        _ => {}
    }
}

fn validate(l: &Loaded, p: &Project, out: &mut Vec<Issue>) {
    use Severity::*;
    let mut push = |s, c: &str, path: String, m: String| out.push(Issue::new(s, c, path, m));
    let o = &p.output;
    for (n, w, h) in std::iter::once(("output".to_string(), o.width, o.height)).chain(o.variants.iter().map(|(k, s)| (format!("output.variants.{k}"), s.width, s.height))) {
        if !(16..=8192).contains(&w) || !(16..=8192).contains(&h) {
            push(Error, "output.size", n, format!("size {w}x{h} is outside 16..8192"));
        } else if w % 2 == 1 || h % 2 == 1 {
            push(Error, "output.size", n, format!("size {w}x{h} must be even for video encoding"));
        }
    }
    if !(1.0..=240.0).contains(&o.fps) {
        push(Error, "output.fps", "output".into(), format!("fps {} is outside 1..240", o.fps));
    }
    if p.scenes.is_empty() {
        push(Error, "scenes.empty", "scenes".into(), "the project has no scenes".into());
    }
    for (k, a) in &p.assets {
        match safe_join(&l.dir, &a.src) {
            Err(e) => push(Error, "asset.path", format!("assets.{k}"), e.to_string()),
            Ok(f) if !f.is_file() => push(Error, "asset.missing", format!("assets.{k}"), format!("file {} does not exist", a.src)),
            Ok(f) => {
                if let Some(h) = &a.hash {
                    // Saved hashes are the first 24 digits; a full one also works.
                    if std::fs::read(&f).map(|b| h.len() < 24 || !blake3::hash(&b).to_hex().starts_with(h.as_str())).unwrap_or(true) {
                        push(Error, "asset.changed", format!("assets.{k}"), format!("{} no longer matches its locked hash", a.src));
                    }
                }
            }
        }
        if a.license.is_empty() {
            push(Warning, "asset.license", format!("assets.{k}"), "no licence recorded".into());
        }
    }
    for (k, d) in &p.data {
        if d.source.is_empty() {
            push(Warning, "data.source", format!("data.{k}"), "no source recorded; viewers and QA cannot verify the numbers".into());
        }
        if d.rows.is_empty() {
            push(Error, "data.empty", format!("data.{k}"), "no rows".into());
        }
    }
    for (k, c) in &p.brand.colors {
        if hex(c).is_none() {
            push(Error, "color", format!("brand.colors.{k}"), format!("\"{c}\" is not a hex colour"));
        }
    }
    let mut ids = HashSet::new();
    for s in &p.scenes {
        let path = format!("scenes.{}", s.id);
        if s.id.is_empty() || !ids.insert(&s.id) {
            push(Error, "scene.id", path.clone(), "every scene needs a unique id".into());
        }
        let speech = s.narration.is_some() || !s.speech.is_empty();
        match s.duration {
            None if !speech => push(Error, "scene.duration", path.clone(), "set a duration, or add narration to fit the scene to".into()),
            Some(d) if !(0.04..=7200.0).contains(&d) => push(Error, "scene.duration", path.clone(), format!("duration {d} is outside 0.04..7200")),
            _ => {}
        }
        if let (Some(t), Some(d)) = (&s.transition, s.duration) {
            if t.duration > d {
                push(Error, "transition.long", path.clone(), "the transition is longer than the scene".into());
            }
        }
        for c in &s.choices {
            if p.scene(&c.to).is_none() {
                push(Error, "choice.target", path.clone(), format!("choice \"{}\" leads to unknown scene \"{}\"", c.label, c.to));
            }
        }
        for sp in &s.speech {
            if sp.who != "narrator" && !p.characters.contains_key(&sp.who) {
                push(Error, "speech.who", path.clone(), format!("unknown speaker \"{}\"", sp.who));
            }
            if let Some(a) = &sp.asset {
                if !p.assets.contains_key(a) {
                    push(Error, "asset.missing", path.clone(), format!("speech uses unknown asset \"{a}\""));
                }
            }
        }
        let mut lids = HashSet::new();
        s.walk(&mut |ly| {
            let c = &ly.common;
            let lp = format!("{path}.layers.{}", c.id);
            // Component instances may repeat inner ids, so duplicates only matter at the top level.
            if !c.id.is_empty() && s.layers.iter().any(|x| std::ptr::eq(x, ly)) && !lids.insert(c.id.clone()) {
                push(Error, "layer.id", lp.clone(), "duplicate layer id".into());
            }
            if c.end.is_some_and(|e| e <= c.start) {
                push(Error, "layer.time", lp.clone(), format!("ends at {} but starts at {}", c.end.unwrap(), c.start));
            }
            if s.duration.is_some_and(|d| c.start >= d) {
                push(Warning, "layer.time", lp.clone(), "starts after the scene has ended, so it never appears".into());
            }
            for (m, k) in c.r#in.iter().map(|m| (&m.preset, "in")).chain(c.out.iter().map(|m| (&m.preset, "out"))) {
                if !library::presets().get(m).is_some_and(|x| !x.keys.is_empty()) {
                    push(Error, "preset", format!("{lp}.{k}"), format!("unknown motion preset \"{m}\""));
                }
            }
            if let Some(m) = &c.r#loop {
                if !library::presets().get(&m.preset).is_some_and(|x| !x.looped.is_empty()) {
                    push(Error, "preset", format!("{lp}.loop"), format!("unknown loop preset \"{}\"", m.preset));
                }
            }
            let mut need = |src: &str| match l.file(p, src) {
                Ok(f) if f.is_file() => {}
                Ok(_) => push(Error, "asset.missing", lp.clone(), format!("\"{src}\" is neither an asset id nor a file in the project")),
                Err(e) => push(Error, "asset.path", lp.clone(), e.to_string()),
            };
            if let Kind::World(w) | Kind::Blender(Blender { world: Some(w), .. }) = &ly.kind {
                w.models().into_iter().for_each(&mut need);
            }
            match &ly.kind {
                Kind::Image(i) => need(&i.src),
                Kind::Video(v) => need(&v.src),
                Kind::Web(w) => need(&w.src),
                Kind::Blender(b) => b.script.iter().chain(&b.file).for_each(|f| need(f)),
                Kind::Map(m) if !m.src.is_empty() => need(&m.src),
                Kind::Character(ch) if !p.characters.contains_key(&ch.character) => push(Error, "character", lp.clone(), format!("unknown character \"{}\"", ch.character)),
                Kind::Chart(ch) => match p.data.get(&ch.data) {
                    None => push(Error, "chart.data", lp.clone(), format!("unknown data \"{}\"", ch.data)),
                    Some(d) => {
                        for f in [Some(&ch.x_field), Some(&ch.y_field), ch.series.as_ref(), ch.time.as_ref()].into_iter().flatten() {
                            if d.rows.first().is_some_and(|r| !r.contains_key(f)) {
                                push(Error, "chart.column", lp.clone(), format!("data \"{}\" has no column \"{f}\". Columns: {}", ch.data, d.rows[0].keys().cloned().collect::<Vec<_>>().join(", ")));
                            }
                        }
                        if matches!(ch.kind, ChartKind::Bar | ChartKind::Column | ChartKind::Race | ChartKind::Stacked) && ch.min.is_some_and(|m| m > 0.0) {
                            push(Error, "chart.baseline", lp.clone(), "bars that do not start at zero exaggerate differences; remove `min` or use a line chart".into());
                        }
                    }
                },
                Kind::Plot(pl) => {
                    for it in &pl.items {
                        for f in [&it.f, &it.g].into_iter().filter(|f| !f.is_empty()) {
                            if let Err(e) = crate::expr::parse(f) {
                                push(Error, "plot.expression", lp.clone(), format!("\"{f}\": {e}"));
                            }
                        }
                    }
                }
                Kind::World(w) => {
                    fn go(o: &Object, w: &World, f: &mut dyn FnMut(String)) {
                        if !o.material.is_empty() && !w.materials.contains_key(&o.material) {
                            f(format!("object \"{}\" uses unknown material \"{}\"", o.id, o.material));
                        }
                        if o.shape == Solid::Lathe && o.profile.len() < 2 {
                            f(format!("lathe \"{}\" needs at least two profile points", o.id));
                        }
                        if o.shape == Solid::Extrude && o.text.is_none() && o.d.is_none() {
                            f(format!("extrude \"{}\" needs `text` or `d`", o.id));
                        }
                        if o.shape == Solid::Mesh && o.src.is_none() {
                            f(format!("mesh \"{}\" needs `src`, a .glb, .obj or .stl file", o.id));
                        }
                        o.children.iter().for_each(|c| go(c, w, f));
                    }
                    w.objects.iter().for_each(|o| go(o, w, &mut |m| push(Error, "world", lp.clone(), m)));
                }
                _ => {}
            }
        });
        let mut cols = vec![];
        color_strings(&serde_json::to_value(s).unwrap_or_default(), "", &mut cols);
        for (k, c) in cols {
            if !c.is_empty() && p.color(&c).is_none() {
                push(Error, "color", path.clone(), format!("{k}: \"{c}\" is not a hex colour or a brand colour name"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn load(v: Value) -> Loaded {
        Loaded::new(std::env::temp_dir(), v).unwrap()
    }
    #[test]
    fn layer_fields_do_not_collide() {
        let c = serde_json::to_value(Common::default()).unwrap();
        for t in Kind::NAMES {
            let k: Kind = serde_json::from_value(json!({"type": t})).unwrap_or_else(|e| panic!("{t}: {e}"));
            for f in serde_json::to_value(&k).unwrap().as_object().unwrap().keys() {
                assert!(c.get(f).is_none(), "{t}.{f} collides with a common field");
            }
        }
    }
    #[test]
    fn roundtrip_and_unknown_fields() {
        let v = json!({"title":"x","scenes":[{"id":"a","duration":2,"layers":[{"id":"t","type":"text","text":"Hi","szie":40,"y":[[0,1],[1,"2"]]}]}]});
        assert!(load(v).check()[0].message.contains("layer 't'"));
        let v = json!({"title":"x","scenes":[{"id":"a","duration":2,"layers":[{"id":"t","type":"text","text":"Hi","szie":40,"portrait":{"size":3}}]}]});
        let i = load(v).check();
        assert_eq!(i.len(), 1, "{i:?}");
        assert!(i[0].message.contains("Did you mean \"size\"") && i[0].path == "scenes.a.layers.t");
        let p = load(json!({"scenes":[{"id":"a","duration":2,"layers":[{"type":"shape","shape":"star"}]}]})).project().unwrap();
        let back: Project = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(p, back);
    }
    #[test]
    fn migrates_v1() {
        let l = load(json!({"version":1,"width":640,"height":360,"scenes":[{"id":"a","voiceover":"Hello there."}]}));
        let p = l.project().unwrap();
        assert_eq!((p.version, p.output.width, p.scenes[0].narration.as_deref()), (2, 640, Some("Hello there.")));
        assert!(migrate(json!({"version": 99})).is_err());
    }
    #[test]
    fn components_cues_and_portrait() {
        let v = json!({"output":{"width":1080,"height":1920},"components":{"tag":{"params":{"label":"x","s":40},"layers":[{"type":"text","text":"<{{label}}>","size":"{{s}}"}]}},
            "scenes":[{"id":"a","narration":"One two. [mark] Three four five.","layers":[{"type":"component","use":"tag","params":{"s":77},"start":"cue:mark+0.5","portrait":{"y":10}}]}]});
        let p = load(v).project().unwrap();
        let l = &p.scenes[0].layers[0];
        assert!(l.common.start > 0.9 && l.common.y == Some(Num::Const(10.0)), "{:?}", l.common);
        let Kind::Group(g) = &l.kind else { panic!() };
        let Kind::Text(t) = &g.layers[0].kind else { panic!() };
        assert_eq!((t.text.as_str(), &t.size), ("<x>", &Num::Const(77.0)));
        let bad = load(json!({"scenes":[{"id":"a","duration":1,"layers":[{"type":"text","start":"cue:nope"}]}]}));
        assert!(bad.project().is_err());
        let rec = load(json!({"components":{"r":{"layers":[{"type":"component","use":"r"}]}},"scenes":[{"id":"a","duration":1,"layers":[{"type":"component","use":"r"}]}]}));
        assert!(format!("{:#}", rec.project().unwrap_err()).contains("nested too deeply"));
    }
    #[test]
    fn worlds_name_missing_models() {
        let v = |o: Value| load(json!({"scenes":[{"id":"a","duration":1,"layers":[{"id":"w","type":"world","objects":[{"id":"g","shape":"group","children":[o]}]}]}]})).check();
        assert!(v(json!({"id":"m","shape":"mesh"})).iter().any(|i| i.message.contains("needs `src`")));
        assert!(v(json!({"id":"m","shape":"mesh","src":"none.glb"})).iter().any(|i| i.code == "asset.missing"));
        assert!(v(json!({"id":"m","shape":"mesh","src":"../x.glb"})).iter().any(|i| i.code == "asset.path"));
    }
    #[test]
    fn a_style_finishes_scenes_that_have_no_effects() {
        let p = load(json!({"style":"newsreel","scenes":[{"id":"a","duration":1},{"id":"b","duration":1,"effects":[]}]})).project().unwrap();
        assert!(p.scenes[0].effects.iter().any(|e| matches!(e, Effect::Grain(_))));
        assert!(p.scenes[1].effects.is_empty());
    }
    #[test]
    fn paths_and_csv() {
        assert_eq!(plain(r"\\?\C:\my films".into()), PathBuf::from(r"C:\my films"));
        assert_eq!(plain(r"\\?\UNC\pc\films".into()), PathBuf::from(r"\\?\UNC\pc\films"));
        for bad in ["../x", "/etc/passwd", "a/../../b", ""] {
            assert!(safe_join(Path::new("/tmp"), bad).is_err(), "{bad}");
        }
        assert_eq!(csv("a,b\n1,\"x, \"\"y\"\"\"\n,z\n"), json!([{"a":1.0,"b":"x, \"y\""},{"a":null,"b":"z"}]));
    }
    use crate::Num;
}
