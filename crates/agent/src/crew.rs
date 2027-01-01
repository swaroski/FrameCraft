//! The production crew: a storyboard, specialist passes, automatic repair and a visual review.
//! Every stage is saved, so a stopped production continues where it was.
use crate::{board::{self, Board, Brief}, llm::{Ask, Model, Part, Usage}, skills::Registry};
use anyhow::{bail, Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, OnceLock}, time::Instant};
use vf_core::{library, ops::Op, Loaded};
use vf_media::{render::{Options, Production}, Event, Log};
use vf_render::Quality;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Role {
    pub id: String,
    pub title: String,
    pub duty: String,
    /// plan, refine or review
    pub stage: String,
    /// Words in the project or brief that call for this role. Empty means always.
    pub when: Vec<String>,
    pub effort: String,
}
pub fn roles() -> &'static [Role] {
    static R: OnceLock<Vec<Role>> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(include_str!("../../../library/roles.json")).expect("roles.json"))
}
/// The roles this production needs.
pub fn cast(stage: &str, text: &str) -> Vec<&'static Role> {
    let t = text.to_lowercase();
    roles().iter().filter(|r| r.stage == stage && (r.when.is_empty() || r.when.iter().any(|w| t.contains(w.as_str())))).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    pub cost: f64,
    pub seconds: f64,
    /// Rounds of review and repair.
    pub reviews: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Limits { cost: 2.0, seconds: 1800.0, reviews: 2 }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub brief: Brief,
    pub board: Option<Board>,
    /// Finished stages.
    pub done: Vec<String>,
    pub usage: Vec<Usage>,
    pub notes: Vec<Note>,
    pub score: f64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Note {
    pub role: String,
    pub text: String,
    pub applied: usize,
    pub rejected: Vec<String>,
}
impl State {
    fn file(dir: &Path) -> PathBuf {
        dir.join(".video/production.json")
    }
    pub fn load(dir: &Path) -> Option<State> {
        serde_json::from_slice(&std::fs::read(Self::file(dir)).ok()?).ok()
    }
    fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir.join(".video"))?;
        let t = dir.join(".video/production.tmp");
        std::fs::write(&t, serde_json::to_vec_pretty(self)?)?;
        Ok(std::fs::rename(t, Self::file(dir))?)
    }
    pub fn cost(&self) -> f64 {
        self.usage.iter().filter_map(|u| u.cost).sum()
    }
}

/// Edits as a model writes them: values are JSON text, which strict schemas can describe.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct Edit {
    /// set, remove, insert, move or duplicate
    op: String,
    /// Such as scenes.intro.layers.title.size
    path: String,
    /// JSON for set and insert, a number for move, a new id for duplicate, otherwise empty.
    value: String,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct Changes {
    /// One or two sentences on what changed and why, or why nothing needs to.
    note: String,
    edits: Vec<Edit>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
struct Review {
    /// 0 to 10 for each.
    composition: f64,
    hierarchy: f64,
    continuity: f64,
    prompt_adherence: f64,
    polish: f64,
    note: String,
    /// Only edits that fix something visible in the frames.
    edits: Vec<Edit>,
}
fn op(e: &Edit) -> Result<Op> {
    // Text without quotes is still text.
    let val = || serde_json::from_str(&e.value).unwrap_or(Value::String(e.value.clone()));
    // Some models end a list's path with "-", as JSON Patch does.
    let path = e.path.strip_suffix(".-").unwrap_or(&e.path).to_string();
    Ok(match e.op.as_str() {
        "set" => Op::Set { path, value: val() },
        "remove" => Op::Remove { path },
        "insert" => Op::Insert { path, value: val(), index: None },
        "move" => Op::Move { path, index: e.value.trim().parse().context("move needs an index")? },
        "duplicate" => Op::Duplicate { path, id: e.value.trim_matches('"').into() },
        o => bail!("unknown edit \"{o}\""),
    })
}
/// Every sound is one that can be made. The mix comes last, so a wrong name there would lose finished work.
fn sounds(raw: &Value) -> Result<()> {
    let names = |l: &[(&'static str, &str)]| l.iter().map(|x| x.0).collect::<Vec<_>>();
    let known = |what: &str, v: &Value, l: Vec<&str>| match v.as_str() { Some(n) if !l.contains(&n) && raw["assets"].get(n).is_none() => bail!("unknown {what} \"{n}\"; use one of {}", l.join(", ")), _ => Ok(()) };
    for x in raw["scenes"].as_array().into_iter().flatten().flat_map(|s| s["sfx"].as_array().into_iter().flatten()) { known("sound", &x["name"], names(vf_audio::sfx::NAMES))? }
    for t in raw["audio"]["tracks"].as_array().into_iter().flatten() {
        match t["kind"].as_str() {
            Some("ambience") => known("ambience", &t["preset"], names(vf_audio::sfx::AMBIENCE))?,
            Some("music") => known("music preset", &t["preset"], vf_audio::music::PRESETS.iter().map(|p| p.name).collect())?,
            _ => {}
        }
    }
    Ok(())
}
/// Speech runs at about 2.4 words a second, and scenes need a little air between them.
fn fits(b: &Board, brief: &Brief) -> Result<()> {
    let (Some(d), None) = (brief.duration, &brief.script) else { return Ok(()) };
    let n: usize = b.beats.iter().map(|x| vf_core::project::split_marks(&x.narration).0.split_whitespace().count()).sum();
    if n as f64 > d * 2.3 { bail!("the narration has {n} words, too many for {d} seconds; use {} or fewer, in fewer beats if needed", (d * 2.0) as usize) }
    Ok(())
}
/// Applies what is valid, leaves locked items alone and reports what was refused.
fn apply(l: &mut Loaded, edits: &[Edit]) -> (Vec<Op>, Vec<String>) {
    l.guarded = true;
    let mut bad = vec![];
    let mut good = vec![];
    for e in edits.iter().take(80) {
        // Models may shape the film, not decide what programs run on this computer.
        let risky = e.path.starts_with("assets.") || [r#""type":"command""#, r#""type":"blender""#, r#""type":"web""#].iter().any(|k| e.value.replace(' ', "").contains(k));
        let was = l.raw.clone();
        let r = if risky { Err(anyhow::anyhow!("models may not add files or programs")) } else { op(e).and_then(|o| { l.edit(std::slice::from_ref(&o))?; sounds(&l.raw).inspect_err(|_| l.raw = was)?; Ok(o) }) };
        match r { Ok(o) => good.push(o), Err(x) => bad.push(format!("{} {}: {x:#}", e.op, e.path)) }
    }
    (good, bad)
}

/// Compact description of layer types, from the same types that parse projects.
pub fn reference(kinds: Option<&[&str]>) -> String {
    let s = serde_json::to_value(schemars::schema_for!(vf_core::Layer)).unwrap_or_default();
    let defs = &s["$defs"];
    fn short(v: &Value, defs: &Value) -> String {
        if let Some(r) = v["$ref"].as_str() {
            let n = r.rsplit('/').next().unwrap_or_default();
            if let Some(e) = defs[n]["enum"].as_array().or(defs[n]["oneOf"].as_array().filter(|o| o.iter().all(|x| x["const"].is_string()))) { return e.iter().filter_map(|x| x.as_str().or(x["const"].as_str())).collect::<Vec<_>>().join("|") }
            return n.into();
        }
        if let Some(a) = v["anyOf"].as_array() { return a.iter().filter(|x| x["type"] != "null").map(|x| short(x, defs)).collect::<Vec<_>>().join(" or ") }
        if v["type"] == "array" { return format!("[{}]", short(&v["items"], defs)) }
        match &v["type"] { Value::String(s) => s.clone(), Value::Array(a) => a.iter().filter_map(Value::as_str).filter(|x| *x != "null").collect::<Vec<_>>().join("|"), _ => "any".into() }
    }
    let fields = |d: &Value| d["properties"].as_object().into_iter().flatten().filter(|(k, _)| *k != "type").map(|(k, v)| {
        let def = v.get("default").filter(|d| !d.is_null() && **d != json!([]) && **d != json!({}) && **d != json!("")).map(|d| format!("={d}")).unwrap_or_default();
        let about = v["description"].as_str().map(|d| format!("  # {}", d.replace('\n', " "))).unwrap_or_default();
        format!("  {k}: {}{}{about}", short(v, defs), if def.len() < 60 { def } else { String::new() })
    }).collect::<Vec<_>>().join("\n");
    let mut out = format!("Common fields of every layer:\n{}\n", fields(&defs["Common"]));
    let mut nested: Vec<String> = vec![];
    for v in defs["Kind"]["oneOf"].as_array().into_iter().flatten() {
        let t = v["properties"]["type"]["const"].as_str().unwrap_or_default();
        if kinds.is_some_and(|k| !k.contains(&t)) { continue }
        let d = v["$ref"].as_str().map(|r| &defs[r.rsplit('/').next().unwrap_or_default()]).unwrap_or(v);
        out += &format!("\ntype \"{t}\"\n{}\n", fields(d));
        nested.push(fields(d));
    }
    // Structures named by the fields above, such as Motion or Camera3d.
    let mut done = std::collections::BTreeSet::new();
    let mut text = out.clone();
    loop {
        let mut add = String::new();
        for (n, d) in defs.as_object().into_iter().flatten() {
            if ["Common", "Kind", "Layer"].contains(&n.as_str()) || !d["properties"].is_object() || !done.contains(n) && !text.split(|c: char| !c.is_alphanumeric()).any(|w| w == n) || done.contains(n) { continue }
            done.insert(n.clone());
            add += &format!("\n{n}\n{}\n", fields(d));
        }
        if add.is_empty() { break }
        text = add.clone();
        out += &add;
    }
    out
}
const FORMAT: &str = r##"FrameCraft projects are JSON. Positions are pixels or percent on the canvas, from the top left; a layer's x and y default to the centre. Times are scene seconds, or "cue:mark" for a [mark] in the narration.
Any number may be a constant, a list of keyframes [[seconds, value, "ease"]] or an expression such as "960 + 40*sin(t*2)" with t, p (0..1), dur, w, h, i, n. Colours are names from the style (bg, fg, muted, accent, accent2, surface), hex, or name/percent for transparency.
Entrances and exits: "in": {"preset": "rise", "duration": 0.7, "by": "word"}. Edits address items by id: scenes.<scene>.layers.<layer>.<field>. "set" writes a field, "insert" adds an item to a list and takes the list's path. An edit that breaks validation is rejected.
The person locked every item with "locked": true. Leave it exactly as it is; edits to it are refused.
A cue works only when that scene's narration holds the mark: "cue:sea" needs "[sea]sea". Add the mark first.
Layers inside a group use canvas positions too. The group's own x and y default to w/2 and h/2, which leave its layers where they are.
Sound effects belong to a scene: insert {"at": 1.2, "name": "whoosh", "gain": -6} into scenes.<scene>.sfx. audio.tracks holds only long beds, such as {"id": "sea", "kind": "ambience", "preset": "ocean", "start": 0, "end": 8, "gain": -20}."##;

fn catalogue(reg: &Registry, brief: &Brief) -> String {
    let q = format!("{} {}", brief.prompt, brief.script.as_deref().unwrap_or_default());
    let mut ids: Vec<&str> = reg.search(&q, None, 28).iter().map(|s| s.0.id.as_str()).collect();
    if let Ok((_, r)) = board::kind(brief) { ids.extend(r.beats.iter().map(String::as_str)) }
    let look = brief.style.as_deref().map(|s| board::style(s, &q));
    ids.extend(look.as_deref());
    // Keep some range, so the plan is not limited to literal matches.
    for c in crate::skills::CATEGORIES { ids.extend(reg.search(c, Some(c), 3).iter().map(|s| s.0.id.as_str())) }
    ids.sort();
    ids.dedup();
    ids.iter().filter_map(|i| reg.skills.get(*i)).filter(|s| s.needs.iter().all(|n| n == "speech")).map(|s| {
        let p = s.example.params.iter().map(|(k, p)| format!("    {k} = {} : {}", p.default, p.about)).collect::<Vec<_>>().join("\n");
        format!("{} [{}] {}\n{p}", s.id, s.category, s.description)
    }).collect::<Vec<_>>().join("\n")
}

pub struct Crew<'a> {
    pub model: Option<&'a dyn Model>,
    pub limits: Limits,
    pub log: Log<'a>,
    pub cancel: &'a AtomicBool,
}
impl Crew<'_> {
    fn say(&self, m: impl Into<String>) {
        (self.log)(Event::Stage { message: m.into() });
    }
    fn ask<T: serde::de::DeserializeOwned + JsonSchema>(&self, st: &mut State, dir: &Path, r: &Role, parts: Vec<Part>) -> Result<T> {
        let m = self.model.context("no language model is configured")?;
        if self.cancel.load(Ordering::Relaxed) { bail!("cancelled") }
        if st.cost() >= self.limits.cost { bail!("the cost limit of ${:.2} is reached", self.limits.cost) }
        let q = Ask { role: r.id.clone(), system: format!("You are the {} of a video production.\n{}\n\n{FORMAT}", r.title, r.duty), parts, schema: serde_json::to_value(schemars::schema_for!(T))?, effort: r.effort.clone() };
        let (v, u) = m.ask(&q)?;
        st.usage.push(u);
        st.save(dir)?;
        serde_json::from_value(v).context("the model's answer does not fit the request")
    }

    /// Brief to finished project. Rendering is a separate step.
    pub fn produce(&self, dir: &Path, brief: &Brief) -> Result<(Loaded, State)> {
        let t0 = Instant::now();
        std::fs::create_dir_all(dir)?;
        let reg = Registry::load(Some(dir));
        let mut st = State::load(dir).filter(|s| s.brief == *brief).unwrap_or(State { brief: brief.clone(), ..Default::default() });
        let has = dir.join(vf_core::project::FILE).is_file();
        if has && st.done.is_empty() { bail!("{} already holds a project", dir.display()) }
        if !st.done.iter().any(|s| s == "assemble") {
            let (b, l) = self.storyboard(&mut st, dir, brief, &reg)?;
            st.board = Some(b);
            l.commit("Storyboard")?;
            st.done.push("assemble".into());
            st.save(dir)?;
        }
        let mut l = Loaded::open(dir)?;
        let late = |s: &Self| t0.elapsed().as_secs_f64() > s.limits.seconds;
        if self.model.is_some() {
            for r in cast("refine", &format!("{} {}", l.raw, brief.prompt)) {
                if st.done.contains(&r.id) || late(self) || st.cost() >= self.limits.cost { continue }
                self.say(format!("{} is working", r.title));
                match self.ask::<Changes>(&mut st, dir, r, vec![Part::Text(self.context(&l, brief))]) {
                    Ok(c) => { let (ops, rejected) = apply(&mut l, &c.edits); let applied = ops.len(); if applied > 0 { l.commit(&format!("{}: {}", r.title, c.note))?; } st.notes.push(Note { role: r.id.clone(), text: c.note, applied, rejected }) }
                    // One specialist failing should not lose the film.
                    Err(e) => vf_media::warn(self.log, format!("{}: {e:#}", r.title)),
                }
                st.done.push(r.id.clone());
                st.save(dir)?;
            }
        }
        let o = Options::preview();
        self.say("checking and repairing");
        let c = vf_qa::correct(&mut l, &o, &vf_qa::Budget::default(), self.log, self.cancel)?;
        st.score = c.after;
        for _ in 0..if self.model.is_some() { self.limits.reviews } else { 0 } {
            if late(self) || st.cost() >= self.limits.cost { break }
            let applied = self.review(&mut l, &mut st, dir, brief)?;
            if applied == 0 { break }
            st.score = vf_qa::correct(&mut l, &o, &vf_qa::Budget::default(), self.log, self.cancel)?.after;
        }
        st.done.push("review".into());
        st.save(dir)?;
        Ok((l, st))
    }
    fn storyboard(&self, st: &mut State, dir: &Path, brief: &Brief, reg: &Registry) -> Result<(Board, Loaded)> {
        if self.model.is_none() {
            self.say("planning from the brief");
            let b = board::plan(brief, reg)?;
            let l = board::assemble(dir.into(), brief, &b, reg)?;
            return Ok((b, l));
        }
        self.say("writing the storyboard");
        let lead = cast("plan", &brief.prompt);
        let r = Role { id: "producer".into(), title: "executive producer".into(), duty: lead.iter().map(|r| format!("{}: {}", r.title, r.duty)).collect::<Vec<_>>().join("\n"), effort: "high".into(), ..Default::default() };
        let styles = library::styles().iter().map(|(k, s)| format!("{k}: {}", s.description)).collect::<Vec<_>>().join("\n");
        let mut parts = vec![Part::Text(format!("Skills you can use, with their settings and defaults:\n{}\n\nStyles:\n{styles}\n\nMusic presets: {}\n\nTransitions: crossfade, push, slide, wipe, iris, zoom, whip, dissolve, flash, ink\n\nBrief:\n{}\n\nWrite the storyboard. Set every text setting; never leave a default text. Use facts only from the brief or facts you are certain of. Use a chart only for figures you can give with their source. When the brief names a style and a skill has the same id, that skill is the style's own opening picture: open with it.", catalogue(reg, brief), vf_audio::music::PRESETS.iter().map(|p| p.name).collect::<Vec<_>>().join(", "), serde_json::to_string_pretty(brief)?))];
        for i in 0..3 {
            let b: Board = self.ask(st, dir, &r, parts.clone())?;
            // A last try that runs long is still a film.
            let fit = if i < 2 { fits(&b, brief) } else { Ok(()) };
            match fit.and_then(|_| board::assemble(dir.into(), brief, &b, reg)).and_then(|l| sounds(&l.raw).map(|_| l)) {
                Ok(l) => return Ok((b, l)),
                Err(e) => { vf_media::warn(self.log, format!("the storyboard needs changes: {e:#}")); parts.push(Part::Text(format!("Your storyboard was:\n{}\nIt could not be built:\n{e:#}\nReturn a corrected storyboard.", serde_json::to_string(&b)?))) }
            }
        }
        bail!("no valid storyboard after three attempts")
    }
    fn context(&self, l: &Loaded, brief: &Brief) -> String {
        let mut raw = l.raw.clone();
        raw.as_object_mut().map(|o| o.remove("meta"));
        let mut kinds: Vec<&str> = vf_core::Kind::NAMES.iter().copied().filter(|k| raw.to_string().contains(&format!("\"type\":\"{k}\""))).collect();
        kinds.push("text");
        let names = |l: &[(&'static str, &str)]| l.iter().map(|x| x.0).collect::<Vec<_>>().join(", ");
        let long = brief.duration.map(|d| format!("\nThe whole film should last {d} seconds.")).unwrap_or_default();
        format!("Brief:\n{}{long}\n\nLayer reference:\n{}\nEntrance and loop presets: {}\nSound effects: {}\nAmbience presets: {}\n\nProject:\n{raw}", brief.prompt, reference(Some(&kinds)), library::presets().keys().cloned().collect::<Vec<_>>().join(", "), names(vf_audio::sfx::NAMES), names(vf_audio::sfx::AMBIENCE))
    }
    fn review(&self, l: &mut Loaded, st: &mut State, dir: &Path, brief: &Brief) -> Result<usize> {
        let r = cast("review", "")[0];
        self.say("reviewing frames");
        let p = Production::prepare(l, &Options::preview(), self.log)?;
        let mut parts = vec![Part::Text(self.context(l, brief))];
        for (n, png) in stills(&p, None, 8, 640)? { parts.push(Part::Text(n)); parts.push(Part::Png(png)) }
        let q = vf_qa::check(l, &p, self.log);
        parts.push(Part::Text(format!("Automatic checks scored {}: {}\n\nReview the frames against the brief.", q.score, serde_json::to_string(&q.issues.iter().take(20).collect::<Vec<_>>())?)));
        let v: Review = self.ask(st, dir, r, parts)?;
        let (ops, rejected) = apply(l, &v.edits);
        let applied = ops.len();
        vf_qa::remember(l, &json!({"kind": "review", "composition": v.composition, "hierarchy": v.hierarchy, "continuity": v.continuity, "promptAdherence": v.prompt_adherence, "polish": v.polish, "note": v.note, "edits": applied}))?;
        if applied > 0 { l.commit(&format!("Review: {}", v.note))?; }
        st.notes.push(Note { role: r.id.clone(), text: v.note, applied, rejected });
        st.save(dir)?;
        Ok(applied)
    }
    /// A request in plain words becomes a few edits. With `propose` they are returned and not saved.
    pub fn direct(&self, l: &mut Loaded, message: &str, focus: Option<&str>, propose: bool) -> Result<(Note, Vec<Op>)> {
        let dir = l.dir.clone();
        let mut st = State::load(&dir).unwrap_or_default();
        let r = roles().iter().find(|r| r.id == "director").context("no director role")?;
        let brief = st.brief.clone();
        let ask = format!("Request: {message}\n{}Change only what the request needs.", focus.map(|f| format!("The person has selected {f}.\n")).unwrap_or_default());
        let c: Changes = self.ask(&mut st, &dir, r, vec![Part::Text(self.context(l, &brief)), Part::Text(ask)])?;
        let (ops, rejected) = apply(l, &c.edits);
        if !ops.is_empty() && !propose { l.commit(message)?; }
        Ok((Note { role: r.id.clone(), text: c.note, applied: ops.len(), rejected }, ops))
    }
}

/// Evenly spread frames as PNG, labelled with scene and time.
pub fn stills(p: &Production, scene: Option<&str>, n: usize, width: u32) -> Result<Vec<(String, Vec<u8>)>> {
    let which: Vec<usize> = p.project.scenes.iter().enumerate().filter(|(_, s)| scene.is_none_or(|x| s.id == x)).map(|x| x.0).collect();
    if which.is_empty() { bail!("no scene \"{}\"", scene.unwrap_or("")) }
    let per = n.div_ceil(which.len()).max(1);
    // Short films show every scene; long ones are sampled.
    let all: Vec<(usize, f64)> = which.into_iter().flat_map(|i| (0..per).map(move |j| (i, (j as f64 + 0.6) / per as f64))).collect();
    let step = (all.len() as f64 / n as f64).max(1.0);
    (0..n.min(all.len())).map(|i| {
        let (s, f) = all[(i as f64 * step) as usize];
        let t = p.slots[s].start + p.slots[s].dur * f.min(0.95);
        let q = Quality { scale: width as f32 / p.project.output.width as f32, samples: 0.3, motion_blur: false, probe: None };
        Ok((format!("Scene {} at {t:.1} s", p.project.scenes[s].id), vf_media::render::png(p.at(t, q)?)?))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrong_sounds_and_long_scripts_are_caught_early() {
        let mut l = Loaded::new(std::env::temp_dir(), json!({"version": 2, "title": "a", "scenes": [{"id": "a", "duration": 2, "layers": []}]})).unwrap();
        let e = |path: &str, value: &str| Edit { op: "insert".into(), path: path.into(), value: value.into() };
        let (n, bad) = apply(&mut l, &[e("scenes.a.sfx", r#"{"at": 1, "name": "whoosh"}"#), e("scenes.a.sfx", r#"{"at": 1, "name": "kaboom"}"#), e("audio.tracks.-", r#"{"id": "s", "kind": "ambience", "preset": "ocean"}"#), e("audio.tracks", r#"{"id": "m", "kind": "music", "preset": "polka-metal"}"#)]);
        assert_eq!((n.len(), bad.len()), (2, 2), "{bad:?}");
        assert_eq!((l.raw["scenes"][0]["sfx"].as_array().unwrap().len(), l.raw["audio"]["tracks"].as_array().unwrap().len()), (1, 1));
        let b = |n: usize| Board { beats: vec![board::Beat { narration: "[a]word ".repeat(n), ..Default::default() }], ..Default::default() };
        let brief = |script: Option<&str>| Brief { duration: Some(20.0), script: script.map(String::from), ..Default::default() };
        assert!(fits(&b(40), &brief(None)).is_ok() && fits(&b(60), &brief(None)).is_err() && fits(&b(60), &brief(Some("mine"))).is_ok());
    }
}
