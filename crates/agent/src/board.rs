//! Storyboards: the plan between a brief and a project. A person, an agent or the offline planner writes one.
use crate::skills::{words, Apply, Registry, Skill};
use anyhow::{bail, Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, HashSet, VecDeque}, path::PathBuf, sync::OnceLock};
use vf_core::{library, ops::Op, Loaded};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Brief {
    pub prompt: String,
    /// Narration, one scene per paragraph.
    pub script: Option<String>,
    pub style: Option<String>,
    pub duration: Option<f64>,
    /// Such as 16:9, 9:16 or 1:1.
    pub aspect_ratio: Option<String>,
    /// Recipe name; chosen from the words of the prompt when omitted.
    pub kind: Option<String>,
    pub language: Option<String>,
    pub voice: Option<String>,
    pub captions: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(default)]
pub struct Board {
    pub title: String,
    /// A built-in style.
    pub style: String,
    /// A music preset, or empty for none.
    pub music: String,
    /// Beats per minute, or 0 for the preset's own tempo.
    pub bpm: f64,
    pub beats: Vec<Beat>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(default)]
pub struct Beat {
    /// Short scene id: a-z, 0-9 and -.
    pub id: String,
    /// What the viewer should understand or feel here.
    pub purpose: String,
    pub skill: String,
    pub settings: Vec<Setting>,
    /// Spoken words, or empty.
    pub narration: String,
    /// Seconds, or 0 to use the skill's length or fit the narration.
    pub seconds: f64,
    /// Transition into this scene, or empty for a cut.
    pub transition: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Setting {
    pub name: String,
    /// Text, or JSON for numbers and lists.
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub about: String,
    pub words: Vec<String>,
    pub style: String,
    pub music: String,
    pub bpm: f64,
    /// Skills in order. `*` lets the search choose from the text.
    pub beats: Vec<String>,
    pub transition: String,
}
pub fn recipes() -> &'static BTreeMap<String, Recipe> {
    static R: OnceLock<BTreeMap<String, Recipe>> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(include_str!("../../../library/recipes.json")).expect("recipes.json"))
}

pub fn size(aspect: &str) -> Result<(u32, u32)> {
    let (a, b) = aspect.split_once([':', 'x']).context("write the aspect ratio like 16:9")?;
    let (a, b): (f64, f64) = (a.trim().parse()?, b.trim().parse()?);
    if !(a > 0.0 && b > 0.0 && (0.2..=5.0).contains(&(a / b))) { bail!("aspect ratio {aspect} is out of range") }
    let even = |v: f64| ((v / 2.0).round() * 2.0) as u32;
    Ok(if a >= b { (even(1080.0 * a / b), 1080) } else { (1080, even(1080.0 * b / a)) })
}
/// "cinematic-3d" and similar loose names become a built-in style.
pub fn style(name: &str, text: &str) -> String {
    let st = library::styles();
    if st.contains_key(name) { return name.into() }
    let (n, q) = (words(name), words(text));
    let old = name.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "-");
    if library::renamed(&old) != old { return library::renamed(&old).into() }
    // A style's description is only compared with the asked-for name. In a whole brief, words such as "light" or "small" match by accident.
    let score = |k: &str, s: &library::Style| {
        let hits = |v: &[String], of: &str| words(of).iter().filter(|w| v.contains(w)).count();
        let tags = s.tags.join(" ");
        // The older names are plainer, such as "pixel". A brief is compared with those alone, since "rim light" or "heat view" would match by accident.
        let plain = library::old_names().iter().find(|o| o.1 == k).map_or(k, |o| o.0);
        8 * hits(&n, &format!("{k} {plain}")) + 4 * hits(&n, &tags) + 2 * hits(&n, &s.description) + 2 * hits(&q, plain) + hits(&q, &tags.replace("light", "").replace("dark", ""))
    };
    st.iter().map(|(k, s)| (score(k, s), std::cmp::Reverse(k))).max().filter(|x| x.0 > 0).map(|x| x.1.0.clone()).unwrap_or("midnight".into())
}
/// The recipe whose words fit best.
pub fn kind(b: &Brief) -> Result<(&'static str, &'static Recipe)> {
    let r = recipes();
    if let Some(k) = &b.kind { return r.get_key_value(k).map(|(k, v)| (k.as_str(), v)).with_context(|| format!("unknown kind \"{k}\". Available: {}", r.keys().cloned().collect::<Vec<_>>().join(", "))) }
    let q = words(&b.prompt);
    let hits = |v: &Recipe| v.words.iter().filter(|w| words(w).iter().all(|w| q.contains(w))).count();
    let best = r.iter().max_by_key(|(k, v)| (hits(v), *k == "general")).unwrap();
    Ok((best.0, best.1))
}

fn subject(prompt: &str) -> String {
    let p = prompt.split(['.', '\n', '!', '?']).next().unwrap_or_default().trim();
    let low = p.to_lowercase();
    // "A 30 second video about bees" is about bees.
    let cut = [" about ", " explaining ", " showing ", " called ", " titled ", " named ", " for "].iter().filter_map(|k| low.find(k).map(|i| i + k.len())).min();
    let s = cut.and_then(|i| p.get(i..)).unwrap_or(p);
    let s = ["create ", "make ", "a ", "an ", "the "].iter().fold(s, |s, k| if s.to_lowercase().starts_with(k) { &s[k.len()..] } else { s });
    let mut c = s.trim_matches(['"', '\'', ' ', ',']).chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
fn headline(s: &str, max: usize) -> String {
    let s = vf_core::project::split_marks(s).0;
    let first = s.split(['.', '!', '?', ';', ':']).next().unwrap_or_default().trim();
    let clause = first.split(',').next().unwrap_or(first).trim();
    // A few words too many read better than a sentence cut in half.
    let max = if first.split_whitespace().count() <= max + 4 { max + 4 } else { max };
    let pick = if first.split_whitespace().count() <= max { first } else { clause };
    let w: Vec<&str> = pick.split_whitespace().take(max).collect();
    w.join(" ").trim_end_matches([',', ' ']).to_string()
}
fn number(s: &str) -> Option<f64> {
    s.split_whitespace().filter_map(|w| w.trim_matches(|c: char| !c.is_ascii_digit()).replace(',', "").parse::<f64>().ok()).find(|v| !(1500.0..2100.0).contains(v) || v.fract() != 0.0)
}

/// Fills a storyboard from the brief's own words. No language model is involved, so nothing is invented.
pub fn plan(b: &Brief, reg: &Registry) -> Result<Board> {
    if b.prompt.trim().is_empty() && b.script.as_deref().unwrap_or_default().trim().is_empty() { bail!("describe the video, or give a script") }
    let (_, r) = kind(b)?;
    let script: Vec<String> = b.script.iter().flat_map(|s| s.split("\n\n")).map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty()).collect();
    let title = if b.prompt.trim().is_empty() { headline(&script[0], 6) } else { headline(&subject(&b.prompt), 7) };
    let spoken = !script.is_empty();
    // Without a script, the sentences after the first one become the lines.
    let texts: Vec<String> = if spoken { script } else { b.prompt.split(['.', '\n', '!', '?', ';']).skip(1).map(|s| s.trim().to_string()).filter(|s| s.split_whitespace().count() > 1).collect() };
    let mut beats: Vec<Beat> = vec![];
    let mut used: HashSet<String> = HashSet::new();
    // Lines still to be shown. Every line is used once, so no scene repeats another.
    let mut left: VecDeque<String> = if spoken { texts.clone().into() } else { std::iter::once(title.clone()).chain(texts.iter().filter(|t| **t != title).cloned()).collect() };
    let words_in = |s: &Skill| s.example.params.values().filter(|p| matches!(p.slot.as_str(), "title" | "line")).count();
    let total = left.len();
    // A skill named after the chosen style is that style's own opening picture. Its second line may stay empty.
    let look = b.style.as_deref().and_then(|s| reg.skills.get(&style(s, &b.prompt))).filter(|s| s.tags.iter().any(|t| t == "layout") && s.example.params.values().all(|p| matches!(p.slot.as_str(), "title" | "line" | "blank")));
    while let Some(text) = left.pop_front() {
        let (i, last) = (beats.len(), left.is_empty());
        // Spoken scenes show parts of their own paragraph; written ones may take the next lines too.
        let own: Vec<String> = if spoken { text.split(['.', '!', '?', ';']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect() } else { std::iter::once(text.clone()).chain(left.iter().cloned()).collect() };
        let fixed = if i == 0 { r.beats.first() } else if last && total > 2 { r.beats.last() } else { r.beats.get(1 + (i - 1) % r.beats.len().saturating_sub(2).max(1)) }.map(String::as_str).unwrap_or("*");
        let ok = |s: &Skill| s.tags.iter().any(|t| t == "layout") && words_in(s) <= own.len() && (number(&text).is_some() || !s.example.params.values().any(|p| p.slot == "number"));
        let skill = match look.filter(|_| i == 0).or_else(|| reg.skills.get(fixed).filter(|s| fixed != "*" && ok(s))) {
            Some(s) => s,
            None => {
                let all = reg.search(&format!("{text} {}", b.prompt), None, 400);
                all.iter().map(|x| x.0).chain(reg.skills.values()).filter(|s| ok(s)).find(|s| !used.contains(&s.id)).or_else(|| reg.skills.values().find(|s| ok(s))).or_else(|| reg.skills.values().filter(|s| s.tags.iter().any(|t| t == "layout")).min_by_key(|s| words_in(s))).context("no layout skills are installed")?
            }
        };
        used.insert(skill.id.clone());
        let mut lines = own.iter();
        let mut settings: Vec<Setting> = vec![];
        // The title takes the first part, whatever order the skill lists its settings in.
        let mut order: Vec<_> = skill.example.params.iter().collect();
        order.sort_by_key(|(_, p)| p.slot != "title");
        for (k, p) in order {
            let v = match p.slot.as_str() {
                "title" => lines.next().map(|t| headline(t, 8)).unwrap_or_default(),
                "line" => lines.next().map(|t| headline(t, 14)).unwrap_or_default(),
                "number" => number(&text).map(|n| n.to_string()).unwrap_or_default(),
                "blank" => String::new(),
                _ => continue,
            };
            settings.push(Setting { name: k.clone(), value: v });
        }
        if !spoken { for _ in 1..words_in(skill) { left.pop_front(); } }
        beats.push(Beat { id: format!("s{}", i + 1), purpose: headline(&text, 12), skill: skill.id.clone(), settings, narration: if spoken { text } else { String::new() }, seconds: 0.0, transition: if i == 0 { String::new() } else { r.transition.clone() } });
        if beats.len() >= 40 { break }
    }
    // A short brief has few words to show, so a shot that needs none can fill the time.
    let want = b.duration.map(|d| (d / 7.0).round() as usize).unwrap_or(beats.len()).min(12);
    if !spoken && beats.len() < want {
        let shot = |s: &&Skill| s.category == "cinematography" && s.example.params.is_empty() && s.needs.is_empty();
        for (s, _) in reg.search(&b.prompt, Some("cinematography"), 20).into_iter().filter(|(s, _)| shot(s)).take(want - beats.len()) {
            let id = format!("s{}", beats.len() + 1);
            beats.insert(1, Beat { id, purpose: s.name.clone(), skill: s.id.clone(), settings: vec![], narration: String::new(), seconds: 0.0, transition: r.transition.clone() });
        }
    }
    if let (false, Some(d)) = (spoken, b.duration) { let n = beats.len() as f64; for x in &mut beats { x.seconds = (d / n * 10.0).round() / 10.0 } }
    Ok(Board { title, style: b.style.as_deref().map(|s| style(s, &b.prompt)).unwrap_or_else(|| if r.style.is_empty() { style("", &b.prompt) } else { r.style.clone() }), music: r.music.clone(), bpm: r.bpm, beats })
}

/// Turns a storyboard into a project. Beats that fail are reported together, so one pass can fix them all.
pub fn assemble(dir: PathBuf, brief: &Brief, b: &Board, reg: &Registry) -> Result<Loaded> {
    if b.beats.is_empty() { bail!("the storyboard has no beats") }
    let (w, h) = size(brief.aspect_ratio.as_deref().unwrap_or("16:9"))?;
    let mut l = Loaded::new(dir, json!({
        "version": vf_core::spec::VERSION, "title": b.title, "description": brief.prompt, "language": brief.language.as_deref().unwrap_or("en"),
        "output": {"width": w, "height": h, "fps": 30}, "style": style(&b.style, &brief.prompt), "scenes": [],
        "meta": {"brief": brief, "storyboard": b.beats.iter().map(|b| json!({"scene": b.id, "purpose": b.purpose})).collect::<Vec<_>>()}
    }))?;
    if let Some(v) = &brief.voice { l.raw["audio"]["voice"] = json!(v) }
    if brief.captions { l.raw["captions"]["burn"] = json!(true) }
    let mut bad = vec![];
    for x in &b.beats {
        let r = (|| -> Result<()> {
            let s = reg.get(&x.skill)?;
            s.apply(&mut l, &Apply { skill: x.skill.clone(), scene: Some(x.id.clone()), params: x.settings.iter().map(|s| (s.name.clone(), Value::String(s.value.clone()))).collect(), ..Default::default() })?;
            let at = |f: &str| format!("scenes.{}.{f}", x.id);
            let mut ops = vec![];
            if !x.narration.is_empty() {
                ops.push(Op::Set { path: at("narration"), value: json!(x.narration) });
                if x.seconds <= 0.0 && find(&l, &at("duration")) { ops.push(Op::Remove { path: at("duration") }) }
            }
            if x.seconds > 0.0 { ops.push(Op::Set { path: at("duration"), value: json!(x.seconds.clamp(0.5, 600.0)) }) }
            if x.transition.is_empty() || l.raw["scenes"].as_array().is_some_and(|a| a.len() == 1) { if find(&l, &at("transition")) { ops.push(Op::Remove { path: at("transition") }) } } else { ops.push(Op::Set { path: at("transition"), value: json!({"type": x.transition, "duration": 0.6}) }) }
            if !x.purpose.is_empty() { ops.push(Op::Set { path: at("notes"), value: json!(x.purpose) }) }
            l.edit(&ops)?;
            Ok(())
        })();
        if let Err(e) = r { bad.push(format!("beat \"{}\": {e:#}", x.id)) }
    }
    if !bad.is_empty() { bail!("{}", bad.join("\n")) }
    // Tracks that belong to a skill's example would fight the film's own score.
    if !b.music.is_empty() {
        let mut m = json!({"id": "music", "kind": "music", "preset": b.music, "gain": -4});
        if b.bpm > 0.0 { m["bpm"] = json!(b.bpm.clamp(40.0, 220.0)) }
        let keep: Vec<Value> = l.raw["audio"]["tracks"].as_array().into_iter().flatten().filter(|t| t["kind"] != "music").cloned().collect();
        l.edit(&[Op::Set { path: "audio.tracks".into(), value: keep.into_iter().chain([m]).collect() }])?;
    }
    Ok(l)
}
fn find(l: &Loaded, p: &str) -> bool {
    vf_core::ops::find(&mut l.raw.clone(), p).is_ok_and(|v| !v.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styles_are_found_by_loose_names() {
        for (n, k) in [("stained glass", "leaded-window"), ("ukiyo-e", "carved-waves"), ("art deco", "grand-foyer"), ("Japanese woodblock", "carved-waves"), ("16-bit pixel", "tile-quest"), ("80s anime", "night-cels"), ("noir", "noir")] { assert_eq!(style(n, ""), k, "{n}") }
        assert_eq!(style("", "How black holes bend light"), "midnight");
    }
    #[test]
    fn a_chosen_style_opens_with_its_own_picture() {
        let reg = Registry::load(None);
        let brief = |style: Option<&str>| Brief { prompt: "A film about the sea".into(), style: style.map(String::from), ..Default::default() };
        let first = |b: Brief| plan(&b, &reg).unwrap().beats.remove(0);
        let b = first(brief(Some("ukiyo-e")));
        assert_eq!(b.skill, "carved-waves");
        assert_eq!(b.settings.iter().map(|s| (s.name.as_str(), s.value.as_str())).collect::<Vec<_>>(), [("title", "Sea"), ("line", "")]);
        assert_ne!(first(brief(None)).skill, "carved-waves");
    }
}
