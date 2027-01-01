//! Discoverable skills. A skill is a folder: `SKILL.md` explains when and how, `example.json` is a
//! working scene with parameters. Both are used directly, so a skill cannot drift from its example.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};
use vf_core::{library, ops::Op, project::{safe_join, substitute}, Issue, Loaded, Severity};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Param {
    pub default: Value,
    pub about: String,
    /// title, line or number: lets the planner fill the text without a language model.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub slot: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Example {
    pub params: BTreeMap<String, Param>,
    /// Characters, data, assets, components and audio tracks the scene needs.
    pub project: Map<String, Value>,
    pub scene: Value,
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    /// Situations that call for this skill.
    pub triggers: Vec<String>,
    pub engines: Vec<String>,
    /// Optional tools: blender, web, speech.
    pub needs: Vec<String>,
    pub see: Vec<String>,
    pub license: String,
    /// builtin, user or project
    pub origin: String,
    #[serde(skip)]
    pub body: String,
    #[serde(skip)]
    pub example: Example,
    #[serde(skip)]
    pub files: Vec<(String, Vec<u8>)>,
}

pub const SECTIONS: [&str; 4] = ["## Use it", "## Settings", "## Quality bar", "## Common mistakes"];
pub const CATEGORIES: [&str; 11] = ["cinematography", "animation", "character", "design", "motion-graphics", "storytelling", "editing", "audio", "data", "education", "advertising"];

fn list(s: &str) -> Vec<String> {
    s.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|x| x.trim().trim_matches('"').to_string()).filter(|x| !x.is_empty()).collect()
}
pub fn parse(id: &str, md: &str, example: &[u8]) -> Result<Skill> {
    let md = md.replace("\r\n", "\n");
    let (head, body) = md.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")).context("SKILL.md must start with a --- header")?;
    let mut s = Skill { id: id.into(), body: body.trim().into(), ..Default::default() };
    for l in head.lines().filter(|l| !l.trim().is_empty()) {
        let (k, v) = l.split_once(':').with_context(|| format!("header line \"{l}\" has no colon"))?;
        let v = v.trim();
        match k.trim() {
            "name" => s.name = v.into(), "description" => s.description = v.into(), "category" => s.category = v.into(), "license" => s.license = v.into(),
            "tags" => s.tags = list(v), "triggers" => s.triggers = list(v), "engines" => s.engines = list(v), "needs" => s.needs = list(v), "see" => s.see = list(v),
            k => bail!("unknown header field \"{k}\""),
        }
    }
    s.example = serde_json::from_slice(example).context("example.json")?;
    Ok(s)
}
fn load_dir(d: &Path, origin: &str) -> Result<Skill> {
    let id = d.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let read = |f: &str| std::fs::read(d.join(f)).with_context(|| format!("{}/{f}", d.display()));
    let mut s = parse(id, &String::from_utf8_lossy(&read("SKILL.md")?), &read("example.json")?).with_context(|| format!("skill {id}"))?;
    s.origin = origin.into();
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
        for e in std::fs::read_dir(d)?.flatten() {
            let p = e.path();
            // Links could reach outside the skill.
            if e.file_type()?.is_symlink() { continue }
            if p.is_dir() { walk(root, &p, out)? } else if e.metadata()?.len() < 20 << 20 { out.push((p.strip_prefix(root)?.to_string_lossy().replace('\\', "/"), std::fs::read(&p)?)) }
        }
        Ok(())
    }
    if d.join("files").is_dir() { walk(&d.join("files"), &d.join("files"), &mut s.files)? }
    Ok(s)
}
pub fn user_dir() -> PathBuf {
    vf_media::gen::config_file().with_file_name("skills")
}

/// Built-in skills, then the user's, then the project's. A later skill replaces an earlier one with the same id.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub skills: BTreeMap<String, Skill>,
    pub problems: Vec<String>,
}
impl Registry {
    pub fn builtin() -> &'static Registry {
        static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        R.get_or_init(|| {
            let mut r = Registry::default();
            for d in library::DIR.get_dir("skills").into_iter().flat_map(|d| d.dirs()) {
                let id = d.path().file_name().and_then(|n| n.to_str()).unwrap_or_default();
                let get = |f: &str| library::DIR.get_file(d.path().join(f)).map(|f| f.contents());
                match get("SKILL.md").zip(get("example.json")).context("incomplete").and_then(|(m, e)| parse(id, &String::from_utf8_lossy(m), e)) {
                    Ok(mut s) => {
                        s.origin = "builtin".into();
                        let base = d.path().join("files");
                        fn all<'a>(d: &'a include_dir::Dir<'a>, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
                            for f in d.files() { out.push((f.path().strip_prefix(base).unwrap_or(f.path()).to_string_lossy().replace('\\', "/"), f.contents().to_vec())) }
                            for d in d.dirs() { all(d, base, out) }
                        }
                        if let Some(f) = library::DIR.get_dir(&base) { all(f, &base, &mut s.files) }
                        r.skills.insert(id.into(), s);
                    }
                    Err(e) => r.problems.push(format!("{id}: {e:#}")),
                }
            }
            r
        })
    }
    pub fn load(project: Option<&Path>) -> Registry {
        let mut r = Registry::builtin().clone();
        for (d, o) in std::iter::once((user_dir(), "user")).chain(project.map(|p| (p.join("skills"), "project"))) {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| e.path().join("SKILL.md").is_file()) {
                match load_dir(&e.path(), o) { Ok(s) => { r.skills.insert(s.id.clone(), s); } Err(e) => r.problems.push(format!("{e:#}")) }
            }
        }
        r
    }
    pub fn get(&self, id: &str) -> Result<&Skill> {
        self.skills.get(id).or_else(|| self.skills.get(vf_core::library::renamed(id))).with_context(|| { let near = self.search(id, None, 4); format!("no skill \"{id}\".{}", if near.is_empty() { String::new() } else { format!(" Close: {}", near.iter().map(|s| s.0.id.as_str()).collect::<Vec<_>>().join(", ")) }) })
    }
    /// Ranks skills for a request. Rare words count more than common ones.
    pub fn search(&self, q: &str, category: Option<&str>, limit: usize) -> Vec<(&Skill, f64)> {
        let docs: Vec<(&Skill, HashMap<String, f64>)> = self.skills.values().map(|s| {
            let mut m: HashMap<String, f64> = HashMap::new();
            let mut add = |t: &str, w: f64| for x in words(t) { let e = m.entry(x).or_insert(0.0); *e = e.max(w) };
            add(&s.body, 0.4);
            add(&s.description, 1.5);
            add(&s.triggers.join(" "), 2.5);
            add(&s.tags.join(" "), 3.0);
            add(&s.category, 2.0);
            add(&format!("{} {}", s.name, s.id), 3.5);
            (s, m)
        }).collect();
        let n = docs.len().max(1) as f64;
        let q = words(q);
        let idf: Vec<f64> = q.iter().map(|w| (n / (1.0 + docs.iter().filter(|d| d.1.get(w).is_some_and(|v| *v > 1.0)).count() as f64)).ln().max(0.1)).collect();
        let mut v: Vec<(&Skill, f64)> = docs.iter().filter(|d| category.is_none_or(|c| d.0.category == c)).map(|(s, m)| (*s, q.iter().zip(&idf).filter_map(|(w, i)| m.get(w).map(|x| x * i)).sum())).filter(|x: &(_, f64)| q.is_empty() || x.1 > 0.5).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.id.cmp(&b.0.id)));
        v.truncate(limit);
        v
    }
}
/// Lower-case word stems, without filler words.
pub fn words(s: &str) -> Vec<String> {
    const STOP: &[&str] = &["the", "and", "for", "with", "that", "this", "from", "into", "are", "was", "has", "have", "its", "your", "you", "our", "make", "create", "video", "about", "when", "use", "scene", "show", "then", "each", "one", "two", "how", "what", "which", "while", "over", "not", "can", "will", "but"];
    let mut v: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| (w.len() > 2 || *w == "3d" || *w == "2d") && !STOP.contains(w)).map(|w| {
        let w = w.strip_suffix("ies").map(|x| format!("{x}y")).unwrap_or(w.into());
        for e in ["ing", "ed", "es", "s"] { if let Some(x) = w.strip_suffix(e).filter(|x| x.len() > 3) { return x.trim_end_matches('e').to_string() } }
        w.trim_end_matches('e').to_string()
    }).collect();
    v.sort();
    v.dedup();
    v
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Apply {
    pub skill: String,
    pub params: BTreeMap<String, Value>,
    /// Id for the new scene.
    pub scene: Option<String>,
    /// Add the skill's layers to this existing scene instead of creating one.
    pub into: Option<String>,
    pub index: Option<usize>,
}
impl Skill {
    /// The working scene with parameters filled in.
    pub fn build(&self, given: &BTreeMap<String, Value>) -> Result<Example> {
        let mut p: BTreeMap<String, Value> = self.example.params.iter().map(|(k, v)| (k.clone(), v.default.clone())).collect();
        for (k, v) in given {
            let Some(d) = p.get(k) else { bail!("skill \"{}\" has no setting \"{k}\". It accepts: {}", self.id, p.keys().cloned().collect::<Vec<_>>().join(", ")) };
            // Text such as "42" or "[1,2]" is accepted where the default is not text.
            let v = match (d, v) { (Value::String(_), _) | (_, Value::Number(_) | Value::Array(_) | Value::Object(_) | Value::Bool(_)) => v.clone(), (_, Value::String(s)) => serde_json::from_str(s).unwrap_or(v.clone()), _ => v.clone() };
            p.insert(k.clone(), v);
        }
        let mut v = json!([self.example.project, self.example.scene]);
        substitute(&mut v, &p);
        let scene = v[1].take();
        Ok(Example { params: Default::default(), project: v[0].as_object().cloned().unwrap_or_default(), scene })
    }
    /// The example as a project of its own.
    pub fn demo(&self, dir: PathBuf) -> Result<Loaded> {
        let mut l = Loaded::new(dir, json!({"title": self.name, "scenes": []}))?;
        self.apply(&mut l, &Apply { skill: self.id.clone(), scene: Some("demo".into()), ..Default::default() })?;
        for k in ["style", "output", "brand", "captions", "language"] { if let Some(v) = self.example.project.get(k) { l.raw[k] = v.clone() } }
        Ok(l)
    }
    /// Adds the skill's scene, and whatever it needs, to a project.
    pub fn apply(&self, l: &mut Loaded, a: &Apply) -> Result<Vec<Op>> {
        let b = self.build(&a.params)?;
        let mut scene = b.scene;
        let ids: Vec<String> = l.raw["scenes"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str().map(String::from)).collect();
        let free = |base: &str, used: &dyn Fn(&str) -> bool| if !used(base) { base.to_string() } else { (2..).map(|i| format!("{base}-{i}")).find(|x| !used(x)).unwrap() };
        let id = match &a.scene { Some(s) => s.clone(), None => free(&self.id, &|x| ids.iter().any(|i| i == x)) };
        let mut ops = vec![];
        for part in ["characters", "data", "assets", "components"] {
            for (k, v) in b.project.get(part).and_then(Value::as_object).into_iter().flatten() {
                match l.raw[part].get(k) {
                    Some(x) if x == v => {}
                    // A different item already uses the name.
                    Some(_) => { let n = free(&format!("{k}-{id}"), &|x| l.raw[part].get(x).is_some()); rename(&mut scene, k, &n); ops.push(Op::Set { path: format!("{part}.{n}"), value: v.clone() }) }
                    None => ops.push(Op::Set { path: format!("{part}.{k}"), value: v.clone() }),
                }
            }
        }
        for t in b.project.get("audio").and_then(|a| a["tracks"].as_array()).into_iter().flatten() {
            if !l.raw["audio"]["tracks"].as_array().into_iter().flatten().any(|x| x["id"] == t["id"]) { ops.push(Op::Insert { path: "audio.tracks".into(), value: t.clone(), index: None }) }
        }
        if let Some(into) = &a.into {
            let have = vf_core::ops::find(&mut l.raw.clone(), &format!("scenes.{into}")).cloned()?;
            for mut y in scene["layers"].as_array().cloned().unwrap_or_default() {
                let taken = |x: &str| have["layers"].as_array().into_iter().flatten().any(|e| e["id"] == x);
                if let Some(i) = y["id"].as_str().map(|i| free(i, &taken)) { y["id"] = i.into() }
                ops.push(Op::Insert { path: format!("scenes.{into}.layers"), value: y, index: None });
            }
        } else {
            let o = scene.as_object_mut().context("the example has no scene")?;
            o.shift_insert(0, "id".into(), id.into());
            o.insert("skills".into(), json!([self.id]));
            ops.push(Op::Insert { path: "scenes".into(), value: scene, index: a.index });
        }
        for (f, b) in &self.files {
            let p = safe_join(&l.dir, f)?;
            if std::fs::read(&p).is_ok_and(|old| old != *b) { bail!("the project already has a different file {f}") }
            std::fs::create_dir_all(p.parent().unwrap())?;
            std::fs::write(p, b)?;
        }
        l.edit(&ops).with_context(|| format!("skill \"{}\"", self.id))?;
        Ok(ops)
    }
    /// Problems with the skill's text and structure. Rendering is checked by `test`.
    pub fn lint(&self) -> Vec<String> {
        let mut v = vec![];
        let mut need = |ok: bool, m: &str| if !ok { v.push(m.to_string()) };
        need(self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "the folder name may only use a-z, 0-9 and -");
        need(!self.name.is_empty(), "name is missing");
        need((20..=220).contains(&self.description.len()), "description must have 20 to 220 characters");
        need(CATEGORIES.contains(&self.category.as_str()), &format!("category must be one of {}", CATEGORIES.join(", ")));
        need(self.tags.len() >= 2, "at least two tags are needed");
        need(!self.triggers.is_empty(), "triggers are missing");
        need(!self.engines.is_empty(), "engines are missing");
        need(!self.license.is_empty(), "license is missing");
        for s in SECTIONS { need(self.body.contains(s), &format!("section \"{s}\" is missing")) }
        let text = format!("{}{}", Value::Object(self.example.project.clone()), self.example.scene);
        for (k, p) in &self.example.params {
            need(text.contains(&format!("{{{{{k}}}}}")), &format!("setting \"{k}\" is never used"));
            need(!p.about.is_empty(), &format!("setting \"{k}\" has no description"));
        }
        v
    }
    /// Builds the example, draws it and runs the quality checks.
    pub fn test(&self, log: vf_media::Log) -> Result<vf_qa::Report> {
        if let Some(m) = self.lint().first() { bail!("{m}") }
        let t = vf_media::tools::tempdir(&std::env::temp_dir())?;
        let l = self.demo(t.0.clone())?;
        l.save()?;
        let p = vf_media::render::Production::prepare(&l, &vf_media::render::Options { scale: 0.25, samples: 0.1, motion_blur: false, ..Default::default() }, log)?;
        let mut r = vf_qa::check(&l, &p, log);
        // A single skill need not carry sound.
        r.issues.retain(|i| i.code != "audio.silent");
        if let Some(i) = r.issues.iter().find(|i| i.severity == Severity::Error) { bail!("{}: {} ({})", i.path, i.message, i.code) }
        Ok(r)
    }
}
fn rename(v: &mut Value, a: &str, b: &str) {
    match v {
        Value::String(s) if s == a => *s = b.into(),
        Value::Array(x) => x.iter_mut().for_each(|x| rename(x, a, b)),
        Value::Object(o) => o.iter_mut().for_each(|(k, x)| if k != "id" && k != "text" { rename(x, a, b) }),
        _ => {}
    }
}

/// Starts a new skill from an existing scene, or from a small working example.
pub fn create(dir: &Path, id: &str, name: &str, category: &str, scene: Option<(&Loaded, &str)>) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { bail!("the id may only use a-z, 0-9 and -") }
    if !CATEGORIES.contains(&category) { bail!("category must be one of {}", CATEGORIES.join(", ")) }
    let d = dir.join(id);
    if d.exists() { bail!("{} already exists", d.display()) }
    let ex = match scene {
        Some((l, s)) => {
            let mut sc = vf_core::ops::find(&mut l.raw.clone(), &format!("scenes.{s}"))?.clone();
            let text = sc.to_string();
            let mut p = Map::new();
            for part in ["characters", "data", "assets", "components"] {
                let m: Map<String, Value> = l.raw[part].as_object().into_iter().flatten().filter(|(k, _)| text.contains(&format!("\"{k}\""))).map(|(k, v)| (k.clone(), v.clone())).collect();
                if !m.is_empty() { p.insert(part.into(), m.into()); }
            }
            for k in ["style", "output"] { if !l.raw[k].is_null() { p.insert(k.into(), l.raw[k].clone()); } }
            sc.as_object_mut().unwrap().shift_remove("id");
            json!({"params": {}, "project": p, "scene": sc})
        }
        None => json!({"params": {"title": {"default": "Your title", "about": "Main line", "slot": "title"}}, "project": {"style": "midnight"}, "scene": {"duration": 4, "layers": [{"id": "title", "type": "text", "text": "{{title}}", "size": 120, "weight": 700, "width": 1500, "in": {"preset": "rise", "by": "word"}}]}}),
    };
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("example.json"), serde_json::to_string_pretty(&ex)? + "\n")?;
    std::fs::write(d.join("SKILL.md"), format!("---\nname: {name}\ndescription: Say in one sentence what this produces and when to choose it.\ncategory: {category}\ntags: [{category}, custom]\ntriggers: [words a brief would contain]\nengines: [2d]\nlicense: Apache-2.0\n---\n# {name}\n\n## Use it\nExplain the decision this skill helps with and the order of work.\n\n## Settings\nExplain values that matter, with ranges that look right.\n\n## Quality bar\n- State something a reviewer can check in a frame.\n\n## Common mistakes\n- State what usually goes wrong and the fix.\n"))?;
    Ok(d)
}
/// Copies a tested skill to the user's library, where every project finds it.
pub fn publish(dir: &Path, log: vf_media::Log) -> Result<PathBuf> {
    let s = load_dir(dir, "project")?;
    s.test(log)?;
    let to = user_dir().join(&s.id);
    std::fs::create_dir_all(&to)?;
    for f in ["SKILL.md", "example.json"] { std::fs::copy(dir.join(f), to.join(f))?; }
    for (f, b) in &s.files { let p = safe_join(&to.join("files"), f).or_else(|_| { std::fs::create_dir_all(to.join("files"))?; safe_join(&to.join("files"), f) })?; std::fs::create_dir_all(p.parent().unwrap())?; std::fs::write(p, b)? }
    Ok(to)
}
pub fn issues(r: &Registry) -> Vec<Issue> {
    r.problems.iter().map(|p| Issue::new(Severity::Warning, "skill.invalid", "skills", p.clone())).collect()
}
