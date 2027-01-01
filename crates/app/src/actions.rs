//! Everything the tool can do, in one table. The command line, REST API, MCP server and studio all call it.
use anyhow::{bail, Context, Result};
use base64::Engine;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use vf_agent::{crew, llm, skills, Apply, Brief, Crew, Limits, Registry, State};
use vf_core::ops::{find, Op};
use vf_core::project::{safe_join, FILE};
pub use vf_core::project::safe_join as safe;
use vf_core::{library, Issue, Loaded, Severity};
use vf_media::ffmpeg::Format;
use vf_media::render::{Options, Production};
use vf_media::{gen, speech, tools, Log};
use vf_render::{Probe, Quality};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Returns quickly and changes nothing.
    Read,
    /// Returns quickly and changes files.
    Edit,
    /// May take minutes; servers run it in the background.
    Job,
}

pub struct Action {
    pub name: &'static str,
    pub about: &'static str,
    pub mode: Mode,
    pub schema: Value,
    /// Only for people at this computer, never over the network.
    pub local: bool,
    run: Box<dyn Fn(&Cx, Value) -> Result<Out> + Send + Sync>,
}

#[derive(Default)]
pub struct Out {
    pub value: Value,
    pub images: Vec<(String, Vec<u8>)>,
}
impl From<Value> for Out {
    fn from(value: Value) -> Self {
        Out { value, images: vec![] }
    }
}

/// Recently prepared productions, so looking at a frame does not rebuild the sound mix.
#[derive(Default)]
pub struct Ready(Mutex<Vec<(String, Arc<Production>)>>);

pub struct Cx<'a> {
    /// Projects must be inside this folder. None on the command line.
    pub root: Option<PathBuf>,
    /// The caller is a person or agent on this computer.
    pub local: bool,
    pub allow_exec: bool,
    pub log: Log<'a>,
    pub cancel: &'a AtomicBool,
    pub ready: &'a Ready,
    pub workers: &'a [crate::worker::Remote],
}

impl Cx<'_> {
    pub fn dir(&self, project: &str) -> Result<PathBuf> {
        let Some(root) = &self.root else { return Ok(PathBuf::from(if project.is_empty() { "." } else { project })) };
        let p = Path::new(project);
        let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string();
        if rel.is_empty() || rel == "." { return Ok(root.clone()) }
        safe_join(root, &rel)
    }
    pub fn open(&self, project: &str) -> Result<Loaded> {
        let mut l = Loaded::open(&self.dir(project)?)?;
        // The MCP server is the only caller on this computer with a fixed workspace. Its agents may not change locked items.
        l.guarded = self.local && self.root.is_some();
        Ok(l)
    }
    fn edit<T>(&self, project: &str, f: impl FnOnce(&mut Loaded) -> Result<T>) -> Result<T> {
        let dir = self.dir(project)?;
        let _k = lock(&dir, Duration::from_secs(5))?;
        f(&mut self.open(project)?)
    }
    fn options(&self, o: &Options) -> Options {
        // A request cannot grant itself permission to run programs.
        Options { allow_exec: self.allow_exec, ..o.clone() }
    }
    pub fn ready(&self, l: &Loaded, o: &Options) -> Result<Arc<Production>> {
        let key = vf_core::hash(&[l.dir.to_string_lossy().as_bytes(), l.raw.to_string().as_bytes(), &files_stamp(&l.dir).to_le_bytes(), serde_json::to_string(o)?.as_bytes()]);
        if let Some((_, p)) = self.ready.0.lock().unwrap().iter().find(|x| x.0 == key) { return Ok(p.clone()) }
        let p = Arc::new(Production::prepare(l, o, self.log)?);
        let mut v = self.ready.0.lock().unwrap();
        v.insert(0, (key, p.clone()));
        v.truncate(3);
        Ok(p)
    }
}

/// Changes whenever a project file other than the cache does.
fn files_stamp(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| !matches!(e.file_name().to_str(), Some(".video" | "renders" | "node_modules" | ".git" | FILE))).map(|e| {
        let Ok(m) = e.metadata() else { return 0 };
        if m.is_dir() { return files_stamp(&e.path()) }
        let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0);
        (t ^ m.len()).rotate_left(e.file_name().len() as u32)
    }).fold(0, u64::wrapping_add)
}

/// Held while a project is read, changed and saved. Works between processes too.
pub fn lock(dir: &Path, wait: Duration) -> Result<std::fs::File> {
    if !dir.is_dir() { bail!("no project at {}", dir.display()) }
    std::fs::create_dir_all(dir.join(".video"))?;
    let f = std::fs::File::create(dir.join(".video/lock"))?;
    let t = Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if t.elapsed() < wait => std::thread::sleep(Duration::from_millis(40)),
            Err(std::fs::TryLockError::WouldBlock) => bail!("the project is being changed by another task; try again when it finishes"),
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

pub fn stamp(raw: &Value) -> String {
    vf_core::hash(&[raw.to_string().as_bytes()])[..16].to_string()
}

pub fn schema<T: JsonSchema>() -> Value {
    let mut v = serde_json::to_value(schemars::generate::SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator().into_root_schema_for::<T>()).unwrap();
    let o = v.as_object_mut().unwrap();
    o.shift_remove("$schema");
    o.shift_remove("title");
    o.entry("properties").or_insert(json!({}));
    v
}

fn act<T: DeserializeOwned + JsonSchema + 'static>(name: &'static str, mode: Mode, about: &'static str, f: fn(&Cx, T) -> Result<Out>) -> Action {
    let s = schema::<T>();
    let known: Vec<String> = s["properties"].as_object().unwrap().keys().cloned().collect();
    Action {
        name, about, mode, schema: s, local: false,
        run: Box::new(move |cx, v| {
            // Flattened structs would drop a misspelled argument without a word.
            for k in v.as_object().context("arguments must be a JSON object")?.keys() {
                if !known.contains(k) {
                    let near = known.iter().min_by_key(|n| vf_core::project::distance(k, n));
                    bail!("unknown argument \"{k}\"{}. Accepted: {}", near.filter(|n| vf_core::project::distance(k, n) < 3).map(|n| format!(", did you mean \"{n}\"?")).unwrap_or_default(), known.join(", "));
                }
            }
            f(cx, serde_json::from_value(v)?)
        }),
    }
}

impl Action {
    pub fn call(&self, cx: &Cx, args: Value) -> Result<Out> {
        if self.local && !cx.local { bail!("{} is only available on the computer that runs FrameCraft", self.name) }
        (self.run)(cx, args)
    }
}

pub fn find_action(name: &str) -> Result<&'static Action> {
    all().iter().find(|a| a.name == name).with_context(|| format!("no action \"{name}\""))
}

macro_rules! args {
    ($($(#[$m:meta])* $n:ident { $($(#[$fm:meta])* $f:ident: $t:ty $(= $d:expr)?),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Deserialize, JsonSchema)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $n { $($(#[$fm])* pub $f: $t),* }
        #[allow(clippy::needless_update)]
        impl Default for $n { fn default() -> Self { $n { $($f: args!(@ $($d)?)),* } } }
    )*};
    (@ $d:expr) => { $d };
    (@) => { Default::default() };
}

args! {
    Empty {}
    Of { /** Project folder. */ project: String }
    Catalog { /** styles, motion, components, voices, music, sfx, ambience, models, templates, stickers, recipes, roles, checks, webLibraries or formats. Omit for all names. */ kind: String, /** Only entries containing this text. */ query: String }
    Reference { /** Layer types to describe, such as text, chart or world. Omit for the overview. */ layers: Vec<String> }
    Search { /** What the shot has to do, in plain words. */ query: String, /** cinematography, animation, character, design, motion-graphics, storytelling, editing, audio, data, education or advertising */ category: Option<String>, limit: usize = 12, /** Also search this project's own skills. */ project: String }
    Skill { id: String, project: String }
    ApplySkill { project: String, #[serde(flatten)] apply: Apply }
    CreateSkill { project: String, /** Lower-case id such as rain-window. */ id: String, name: String, category: String = "motion-graphics".into(), /** Start from this scene of the project. */ scene: Option<String> }
    New { /** Folder to create. */ project: String, template: String = "blank".into(), title: Option<String>, style: Option<String>, /** 16:9, 9:16, 1:1, 4:5 or WIDTHxHEIGHT */ aspect_ratio: Option<String> }
    Create { /** Folder to create; made from the prompt when omitted. */ project: String, #[serde(flatten)] brief: Brief, /** Use the configured language model. False plans offline from recipes and skills. */ ai: bool = true, /** Who writes: claude, openai, gemini, openrouter, claude-code, codex, gemini-cli, local or command. Omit for the configured one. */ director: Option<String>, /** Model name for that provider. */ model: Option<String>, /** Spending limit in US dollars for the language model. */ max_cost: f64 = 2.0, /** Time limit in seconds for model work. */ max_seconds: f64 = 1200.0, /** Rounds of visual review and repair by the model. */ reviews: usize = 2 }
    Get { project: String, /** Part to return, such as scenes.intro or audio. Omit for everything. */ path: String }
    Change { project: String, /** Applied together: one invalid edit rejects all. */ ops: Vec<Op>, /** Shown in the history. */ label: String = "Edit".into() }
    Write { project: String, /** The complete project file. */ content: Value, /** `stamp` of the version you changed. Rejected when the file has changed since. */ base: Option<String> }
    Direct { project: String, /** The change you want, in plain words. */ message: String, /** Path of the selected item, such as scenes.intro.layers.title */ focus: Option<String>, /** Who writes: claude, openai, gemini, openrouter, claude-code, codex, gemini-cli, local or command. Omit for the configured one. */ director: Option<String>, /** Model name for that provider. */ model: Option<String>, max_cost: f64 = 1.0, /** Return the edits as `ops` without saving them. Save the ones you want with edit_project. */ propose: bool }
    Restore { project: String, revision: usize }
    Check { project: String, /** Apply safe automatic corrections, and keep them only when the score improves. */ fix: bool, iterations: usize = 5, seconds: f64 = 300.0, target: f64 = 97.0, /** Also check this finished file, relative to the project. */ file: Option<String>, #[serde(flatten)] options: Look }
    Look { /** Named size from output.variants. */ variant: Option<String>, locale: Option<String> }
    Frame { project: String, /** Seconds. */ time: Option<f64>, /** Frame number. */ frame: Option<u64>, /** Scene id; with time, seconds are counted from its start. */ scene: Option<String>, /** Picture width in pixels. */ width: u32 = 960, /** Full samples and motion blur. */ full: bool, /** List what is drawn, with its position. */ layers: bool = true, /** Show the frame as it would be after these edits. Nothing is saved. */ ops: Vec<Op>, #[serde(flatten)] look: Look }
    Board { project: String, /** Only this scene */ scene: Option<String>, count: usize = 9, width: u32 = 480, #[serde(flatten)] look: Look }
    Render { project: String, /** mp4, hevc, webm, mov, gif, png or wav */ format: String = "mp4".into(), /** Output file. Default: renders/<name> in the project. */ output: Option<String>, /** Half size with fewer samples. */ preview: bool, /** Only this scene. */ scene: Option<String>, scale: Option<f32>, samples: Option<f32>, fps: Option<f64>, crf: Option<u32>, /** Use a hardware encoder when one works. */ hardware: bool, motion_blur: Option<bool>, #[serde(flatten)] look: Look }
    Export { project: String, /** subtitles, stems, poster, source or page */ what: String, /** Output folder. Default: renders in the project. */ output: Option<String>, /** Time of the poster in seconds. */ time: Option<f64>, #[serde(flatten)] look: Look }
    AddAsset { project: String, /** Id used in layers. Defaults to the sticker's. */ id: String, /** A built-in drawing from `catalog` stickers, such as coffee-mug. Its licence is filled in. */ sticker: Option<String>, /** File on this computer; it is copied into the project. */ file: Option<String>, /** File content as base64, with `name`. */ data: Option<String>, /** File name when sending data. */ name: Option<String>, /** SPDX id or licence statement. */ license: String, source: String, author: String, alt: String }
    ImportBrand { project: String, /** DESIGN.md on this computer. */ file: Option<String>, /** The text of a DESIGN.md, instead of `file`. */ text: Option<String> }
    Models { /** image, video, speech, music, sfx, model3d, upscale ... */ task: Option<String> }
    Generate { project: String, #[serde(flatten)] request: gen::Request, /** Add the result to the project's assets under this id. */ asset: Option<String> }
    Cache { project: String, /** Delete cached frames, speech and bakes. */ clear: bool }
    Install { /** ffmpeg, speech, web or blender */ tool: String }
}

pub fn all() -> &'static [Action] {
    static A: OnceLock<Vec<Action>> = OnceLock::new();
    use Mode::*;
    A.get_or_init(|| vec![
        act("catalog", Read, "List built-in styles, motion presets, components, voices, music, sound effects, stickers, models, templates and checks.", catalog),
        act("describe_format", Read, "Explain the project format: scenes, layers, animation, expressions, cues and edit operations, with the fields of the layer types you name.", |_, a: Reference| { let v: Vec<&str> = a.layers.iter().map(|s| s.as_str()).collect(); Ok(json!({"text": crew::reference((!v.is_empty()).then_some(&v))}).into()) }),
        act("project_schema", Read, "The JSON Schema of the project file, for editors and form builders.", |_, _: Empty| { static V: OnceLock<Value> = OnceLock::new(); Ok(V.get_or_init(|| serde_json::to_value(schemars::schema_for!(vf_core::Project)).unwrap()).clone().into()) }),
        act("search_skills", Read, "Find production skills that fit a shot. Returns ids and descriptions; read one with get_skill before using it.", search),
        act("get_skill", Read, "Read one skill: when to use it, settings, quality criteria, common mistakes and its working example.", |cx, a: Skill| { let r = registry(cx, &a.project)?; let s = r.get(&a.id)?; let mut v = serde_json::to_value(s)?; v["guide"] = s.body.clone().into(); v["example"] = serde_json::to_value(&s.example)?; Ok(v.into()) }),
        act("apply_skill", Edit, "Add a skill's scene, or its layers, to a project with your own text and settings.", |cx, a: ApplySkill| cx.edit(&a.project, |l| { let ops = registry(cx, &a.project)?.get(&a.apply.skill)?.apply(l, &a.apply)?; let n = l.commit(&format!("Skill {}", a.apply.skill))?; Ok(json!({"revision": n, "stamp": stamp(&l.raw), "ops": ops}).into()) })),
        act("test_skill", Job, "Render a skill's example and run the quality checks on it.", |cx, a: Skill| { let r = registry(cx, &a.project)?; let s = r.get(&a.id)?; let rep = s.test(cx.log)?; Ok(json!({"id": a.id, "report": rep}).into()) }),
        act("create_skill", Edit, "Start a new skill in the project's skills folder, optionally from an existing scene.", |cx, a: CreateSkill| { let l = cx.open(&a.project)?; let p = skills::create(&l.dir.join("skills"), &a.id, if a.name.is_empty() { &a.id } else { &a.name }, &a.category, a.scene.as_deref().map(|s| (&l, s)))?; Ok(json!({"folder": p, "next": "Edit SKILL.md and example.json, then run test_skill."}).into()) }),
        act("publish_skill", Job, "Test a project skill and copy it to the user's library, where every project finds it.", |cx, a: Skill| { let d = safe_join(&cx.dir(&a.project)?.join("skills"), &a.id)?; Ok(json!({"folder": skills::publish(&d, cx.log)?}).into()) }),
        act("new_project", Edit, "Create an empty project from a template.", new_project),
        act("create_video", Job, "Create a complete project from a brief or a script: storyboard, scenes, sound, quality checks and repair. Render it afterwards.", create),
        act("list_projects", Read, "List projects in the workspace.", |cx, _: Empty| { let mut v = vec![]; list(&cx.root.clone().unwrap_or(".".into()), "", 3, &mut v); Ok(json!({"projects": v}).into()) }),
        act("get_project", Read, "Read the project file, or one part of it.", |cx, a: Get| { let l = cx.open(&a.project)?; let v = if a.path.is_empty() { l.raw.clone() } else { find(&mut l.raw.clone(), &a.path)?.clone() }; Ok(json!({"stamp": stamp(&l.raw), "content": v}).into()) }),
        act("outline", Read, "Summarise a project: scenes with exact start times, layers, speech, sound, cost so far and validation problems.", outline),
        act("edit_project", Edit, "Change a project with small operations addressed by id, such as {\"op\":\"set\",\"path\":\"scenes.intro.layers.title.text\",\"value\":\"Hello\"}. Kept in the history.", |cx, a: Change| cx.edit(&a.project, |l| { if a.ops.is_empty() { bail!("no operations given") } let issues = l.edit(&a.ops)?; let n = l.commit(&a.label)?; Ok(json!({"revision": n, "stamp": stamp(&l.raw), "issues": issues}).into()) })),
        act("write_project", Edit, "Replace the whole project file. Prefer edit_project for small changes.", |cx, a: Write| cx.edit(&a.project, |l| {
            if a.base.as_ref().is_some_and(|b| *b != stamp(&l.raw)) { bail!("the project changed since you read it; read it again and repeat your change") }
            let next = Loaded { guarded: l.guarded, ..Loaded::new(l.dir.clone(), a.content)? };
            let issues = next.check();
            if let Some(e) = issues.iter().find(|i| i.severity == Severity::Error) { bail!("not saved: {} {}", e.path, e.message) }
            Ok(json!({"revision": next.commit("Edited as text")?, "stamp": stamp(&next.raw), "issues": issues}).into())
        })),
        act("direct", Job, "Ask the configured language model to make a targeted change to a project.", |cx, a: Direct| {
            let m = model(&a.director, &a.model)?.context("no language model is set up. Pass `director`: claude, codex, gemini, openai, openrouter or local. `video doctor` shows which are ready")?;
            let c = Crew { model: Some(m.as_ref()), limits: Limits { cost: a.max_cost, ..Default::default() }, log: cx.log, cancel: cx.cancel };
            let go = |l: &mut Loaded| { let read = stamp(&l.raw); let (n, ops) = c.direct(l, &a.message, a.focus.as_deref(), a.propose)?; Ok(json!({"note": n, "ops": ops, "stamp": if a.propose { read } else { stamp(&l.raw) }}).into()) };
            // A proposal does not hold the project, so people can keep editing while the model thinks.
            if a.propose { go(&mut cx.open(&a.project)?) } else { cx.edit(&a.project, go) }
        }),
        act("history", Read, "List revisions of a project.", |cx, a: Of| Ok(json!({"revisions": cx.open(&a.project)?.history()}).into())),
        act("restore", Edit, "Go back to an earlier revision. The current state stays in the history.", |cx, a: Restore| cx.edit(&a.project, |l| { l.restore(a.revision)?; let n = l.commit(&format!("Restored revision {}", a.revision))?; Ok(json!({"revision": n, "stamp": stamp(&l.raw)}).into()) })),
        act("validate", Read, "Check structure, references and settings without rendering.", |cx, a: Of| { let i = cx.open(&a.project)?.check(); Ok(json!({"ok": !i.iter().any(|i| i.severity == Severity::Error), "issues": i}).into()) }),
        act("check", Job, "Render sample frames and measure quality: clipped or unreadable text, contrast, overlap, empty pictures, jumps, flicker, sound levels, speech and caption timing. Can repair what it finds.", check),
        act("inspect_frame", Read, "Render one frame and list what is on it with positions.", frame),
        act("storyboard", Read, "Render evenly spread stills of the film or one scene.", |cx, a: Board| { let l = cx.open(&a.project)?; let p = cx.ready(&l, &cx.options(&look(&a.look, true)))?; let v = crew::stills(&p, a.scene.as_deref(), a.count.clamp(1, 60), a.width.clamp(64, 1920))?; Ok(Out { value: json!({"frames": v.iter().map(|x| &x.0).collect::<Vec<_>>()}), images: v }) }),
        act("render", Job, "Render the film to a file. Unchanged parts are reused from the last render.", render),
        act("export", Job, "Write extra files: subtitles (SRT and VTT), audio stems, a poster image, the portable source archive, or a playable HTML page.", crate::export::export),
        act("add_asset", Edit, "Copy a file or a built-in sticker into the project and register it with its licence and source.", add_asset),
        act("import_brand", Edit, "Take a brand's colours and fonts from a DESIGN.md file. They go on top of the project's style.", import_brand),
        act("list_assets", Read, "List project assets with licence, source and whether the file is present.", |cx, a: Of| { let l = cx.open(&a.project)?; Ok(json!({"assets": assets(&l)?}).into()) }),
        act("lock_assets", Edit, "Record the hash of every asset, so later changes to a file are noticed.", |cx, a: Of| cx.edit(&a.project, |l| { let p = l.project()?; let mut ops = vec![]; for k in p.assets.keys() { ops.push(Op::Set { path: format!("assets.{k}.hash"), value: vf_media::engine::file_hash(&l.file(&p, k)?)?.into() }) } l.edit(&ops)?; Ok(json!({"locked": ops.len(), "revision": l.commit("Lock assets")?}).into()) })),
        act("list_models", Read, "List generation models with their inputs, settings, price and whether they are ready to use.", models),
        act("generate", Job, "Generate an image, video, voice, music, sound or 3D model with a registered model and keep it with its settings. The same request returns the stored result.", |cx, a: Generate| {
            let l = cx.open(&a.project)?;
            let mut q = a.request.clone();
            for v in q.inputs.values_mut() {
                if let Some(t) = v.strip_prefix("film@") {
                    let time = Some(t.parse().ok().with_context(|| format!("write a time in seconds after film@, not \"{t}\""))?);
                    let png = frame(cx, Frame { project: a.project.clone(), time, frame: None, scene: None, width: l.project()?.output.width, full: true, layers: false, ops: vec![], look: Default::default() })?.images.remove(0).1;
                    let rel = format!("assets/generated/film-{}.png", vf_core::hash(&[&png]));
                    std::fs::create_dir_all(l.dir.join("assets/generated"))?;
                    std::fs::write(l.dir.join(&rel), png)?;
                    *v = rel;
                }
            }
            let f = gen::generate(&l, &q, cx.log)?;
            let rel = f.strip_prefix(&l.dir)?.to_string_lossy().replace('\\', "/");
            if let Some(id) = &a.asset {
                let reg = gen::registry()?;
                let m = &reg.models[&a.request.model];
                let v = json!({"src": rel, "license": if m.license.is_empty() { "See the provider's terms" } else { &m.license }, "source": format!("Generated with {}", a.request.model), "alt": a.request.prompt});
                cx.edit(&a.project, |l| { l.edit(&[Op::Set { path: format!("assets.{id}"), value: v }])?; l.commit(&format!("Generated {id}")) })?;
            }
            Ok(json!({"file": rel, "asset": a.asset}).into())
        }),
        act("generations", Read, "List earlier generations of a project with settings, cost and result.", |cx, a: Of| Ok(json!({"generations": gen::history(&cx.open(&a.project)?)}).into())),
        act("renders", Read, "List earlier renders and quality reports of a project.", |cx, a: Of| { let l = cx.open(&a.project)?; Ok(json!({"renders": vf_media::render::renders(&l.dir), "checks": vf_qa::history(&l.dir)}).into()) }),
        act("cache", Edit, "Show or clear the project's render cache.", |cx, a: Cache| { let l = cx.open(&a.project)?; Ok(json!({"bytes": vf_media::render::cache(&l.dir, a.clear)?, "cleared": a.clear}).into()) }),
        act("doctor", Read, "Show which optional tools, graphics hardware, encoders and models are available.", doctor),
        Action { local: true, ..act("install", Job, "Download an optional tool into the user's cache folder.", |cx, a: Install| { tools::install(&a.tool, cx.log)?; Ok(json!({"installed": a.tool}).into()) }) },
    ])
}

fn registry(cx: &Cx, project: &str) -> Result<Registry> {
    Ok(Registry::load(if project.is_empty() && cx.root.is_some() { None } else { Some(cx.dir(project)?) }.as_deref()))
}
fn look(k: &Look, preview: bool) -> Options {
    Options { variant: k.variant.clone(), locale: k.locale.clone(), ..if preview { Options::preview() } else { Options::default() } }
}

fn catalog(_: &Cx, a: Catalog) -> Result<Out> {
    let pairs = |v: &[(&str, &str)]| v.iter().map(|(k, d)| (k.to_string(), json!(d))).collect::<serde_json::Map<_, _>>();
    let one = |k: &str| -> Result<Value> {
        Ok(match k {
            "styles" => serde_json::to_value(library::styles())?,
            "motion" => library::presets().iter().map(|(k, p)| (k.clone(), json!(p.description))).collect::<serde_json::Map<_, _>>().into(),
            "components" => serde_json::to_value(library::components())?,
            "voices" => speech::VOICES.iter().map(|v| (v.to_string(), json!(speech::describe(v)))).collect::<serde_json::Map<_, _>>().into(),
            "music" => vf_audio::music::PRESETS.iter().map(|p| json!(p.name)).collect::<Vec<_>>().into(),
            "sfx" => pairs(vf_audio::sfx::NAMES).into(),
            "ambience" => pairs(vf_audio::sfx::AMBIENCE).into(),
            "models" => gen::registry()?.models.iter().map(|(k, m)| (k.clone(), json!(m.about))).collect::<serde_json::Map<_, _>>().into(),
            "templates" => Value::Object(library::templates().into_iter().map(|t| { let v: Value = library::template(&t).ok().and_then(|x| serde_json::from_str(x).ok()).unwrap_or_default(); (t, v["description"].as_str().unwrap_or("An empty project").into()) }).collect()),
            "stickers" => library::stickers().iter().map(|(k, s)| (k.clone(), json!(format!("{}: {}", s.name, s.keywords.join(", "))))).collect::<serde_json::Map<_, _>>().into(),
            "recipes" => serde_json::to_value(vf_agent::board::recipes())?,
            "roles" => serde_json::to_value(crew::roles())?,
            "checks" => pairs(vf_qa::CHECKS).into(),
            "webLibraries" => vf_media::web::libraries().into_iter().map(|(k, v)| (k, json!(v))).collect::<serde_json::Map<_, _>>().into(),
            "formats" => json!(["mp4", "hevc", "webm", "mov", "gif", "png", "wav"]),
            o => bail!("unknown list \"{o}\". Use styles, motion, components, voices, music, sfx, ambience, models, templates, stickers, recipes, roles, checks, webLibraries or formats"),
        })
    };
    if a.kind.is_empty() {
        let mut o = serde_json::Map::new();
        for k in ["styles", "motion", "components", "voices", "music", "sfx", "ambience", "models", "templates", "stickers", "recipes", "roles", "checks", "webLibraries", "formats"] {
            let v = one(k)?;
            o.insert(k.into(), match v { Value::Object(m) => json!(m.keys().collect::<Vec<_>>()), v => v });
        }
        return Ok(Value::Object(o).into());
    }
    let q = a.query.to_lowercase();
    let hit = |s: String| s.to_lowercase().contains(&q);
    Ok(match one(&a.kind)? {
        Value::Object(m) => Value::Object(m.into_iter().filter(|(k, v)| hit(format!("{k} {v}"))).collect()),
        Value::Array(v) => Value::Array(v.into_iter().filter(|v| hit(v.to_string())).collect()),
        v => v,
    }.into())
}

fn search(cx: &Cx, a: Search) -> Result<Out> {
    let r = registry(cx, &a.project)?;
    let v: Vec<Value> = r.search(&a.query, a.category.as_deref(), a.limit.clamp(1, 500)).into_iter().map(|(s, _)| json!({"id": s.id, "name": s.name, "category": s.category, "description": s.description, "engines": s.engines, "needs": s.needs, "origin": s.origin})).collect();
    Ok(json!({"skills": v, "total": r.skills.len(), "problems": r.problems}).into())
}

fn new_project(cx: &Cx, a: New) -> Result<Out> {
    if a.project.is_empty() { bail!("give the project a folder name") }
    let dir = cx.dir(&a.project)?;
    if dir.join(FILE).exists() { bail!("{} already holds a project", dir.display()) }
    let mut raw: Value = serde_json::from_str(library::template(&a.template)?)?;
    let name = dir.file_name().map(|s| s.to_string_lossy().replace(['-', '_'], " ")).unwrap_or_default();
    raw["title"] = a.title.unwrap_or(name).into();
    if let Some(s) = a.style { raw["style"] = s.into() }
    if let Some(r) = a.aspect_ratio { let (w, h) = vf_agent::board::size(&r)?; raw["output"]["width"] = w.into(); raw["output"]["height"] = h.into() }
    let l = Loaded::new(dir.clone(), raw)?;
    if let Some(e) = l.check().into_iter().find(|i| i.severity == Severity::Error) { bail!("{} {}", e.path, e.message) }
    std::fs::create_dir_all(dir.join("assets"))?;
    l.commit("New project")?;
    if !dir.join(".gitignore").exists() { std::fs::write(dir.join(".gitignore"), ".video/cache/\n.video/lock\nrenders/\n")? }
    Ok(json!({"project": a.project, "folder": Loaded::open(&dir)?.dir, "stamp": stamp(&l.raw)}).into())
}

pub fn slug(s: &str) -> String {
    let v: Vec<String> = s.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty() && !["a", "an", "the", "video", "of", "about", "for", "second", "make", "create"].contains(w)).take(5).map(String::from).collect();
    if v.is_empty() { "video".into() } else { v.join("-") }
}

fn model(with: &Option<String>, name: &Option<String>) -> Result<Option<Box<dyn llm::Model>>> {
    let mut c = llm::Config::load()?;
    if let Some(w) = with { c = c.using(w)? }
    if name.is_some() { c.model = name.clone() }
    c.connect()
}
fn create(cx: &Cx, a: Create) -> Result<Out> {
    if a.brief.prompt.trim().is_empty() && a.brief.script.as_ref().is_none_or(|s| s.trim().is_empty()) { bail!("describe the video, or give a script") }
    let project = if a.project.is_empty() {
        let s = slug(if a.brief.prompt.is_empty() { a.brief.script.as_deref().unwrap_or_default() } else { &a.brief.prompt });
        // The same brief continues where it stopped; another brief gets its own folder.
        std::iter::once(s.clone()).chain((2..).map(|i| format!("{s}-{i}"))).find(|n| cx.dir(n).is_ok_and(|d| !d.join(FILE).exists() || State::load(&d).is_some_and(|x| x.brief == a.brief && !x.done.iter().any(|y| y == "review")))).unwrap()
    } else { a.project.clone() };
    let dir = cx.dir(&project)?;
    std::fs::create_dir_all(&dir)?;
    let _k = lock(&dir, Duration::from_secs(1))?;
    let m = if a.ai { model(&a.director, &a.model)? } else { None };
    if m.is_none() && a.brief.script.is_none() { vf_media::stage(cx.log, "no language model is in use, so the film shows only the words of the brief. Give a script, or choose who writes with --with claude, codex or gemini") }
    let c = Crew { model: m.as_deref(), limits: Limits { cost: a.max_cost, seconds: a.max_seconds, reviews: a.reviews }, log: cx.log, cancel: cx.cancel };
    let (l, st) = c.produce(&dir, &a.brief)?;
    if !dir.join(".gitignore").exists() { std::fs::write(dir.join(".gitignore"), ".video/cache/\n.video/lock\nrenders/\n")? }
    Ok(json!({"project": project, "folder": l.dir, "title": l.raw["title"], "scenes": l.raw["scenes"].as_array().map(|s| s.len()), "score": st.score, "cost": st.cost() + 0.0, "notes": st.notes, "stamp": stamp(&l.raw)}).into())
}

fn list(dir: &Path, rel: &str, depth: usize, out: &mut Vec<Value>) {
    if let Ok(l) = Loaded::open(&dir.join(FILE)) {
        let m = std::fs::metadata(dir.join(FILE)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
        out.push(json!({"project": if rel.is_empty() { "." } else { rel }, "title": l.raw["title"], "style": l.raw["style"], "scenes": l.raw["scenes"].as_array().map(|s| s.len()).unwrap_or(0), "modified": m}));
        return;
    }
    if depth == 0 { return }
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !n.starts_with('.') && n != "node_modules" && n != "target").collect();
    v.sort();
    for n in v { list(&dir.join(&n), &if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") }, depth - 1, out) }
}

fn assets(l: &Loaded) -> Result<Vec<Value>> {
    let p = l.project()?;
    Ok(p.assets.iter().map(|(k, a)| {
        let f = l.file(&p, k).ok().filter(|f| f.is_file());
        let same = match (&a.hash, &f) { (Some(h), Some(f)) => Some(vf_media::engine::file_hash(f).is_ok_and(|x| x == *h)), _ => None };
        json!({"id": k, "src": a.src, "license": a.license, "source": a.source, "author": a.author, "alt": a.alt, "present": f.is_some(), "bytes": f.and_then(|f| f.metadata().ok()).map(|m| m.len()), "unchanged": same})
    }).collect())
}

fn outline(cx: &Cx, a: Of) -> Result<Out> {
    let l = cx.open(&a.project)?;
    let issues = l.check();
    let mut v = json!({"project": a.project, "title": l.raw["title"], "stamp": stamp(&l.raw), "style": l.raw["style"], "issues": issues, "history": l.history().len()});
    let gens = gen::history(&l);
    let model = State::load(&l.dir).map(|s| s.cost()).unwrap_or(0.0) + 0.0;
    let media: f64 = gens.iter().filter(|g| g.status == "done").filter_map(|g| g.cost).sum::<f64>() + 0.0;
    v["cost"] = json!({"languageModel": model, "generation": media, "total": model + media});
    if issues.iter().any(|i| i.severity == Severity::Error) { return Ok(v.into()) }
    let p = cx.ready(&l, &cx.options(&Options::preview()))?;
    let layer = |y: &vf_core::Layer| json!({"id": y.common.id, "type": y.kind.name(), "start": y.common.start, "end": y.common.end});
    v["duration"] = p.duration().into();
    v["output"] = json!({"width": p.project.output.width, "height": p.project.output.height, "fps": p.project.output.fps, "variants": p.project.output.variants.keys().collect::<Vec<_>>()});
    v["scenes"] = p.project.scenes.iter().zip(&p.slots).map(|(s, k)| json!({
        "id": s.id, "name": s.name, "start": k.start, "duration": k.dur, "transition": s.transition.as_ref().map(|t| json!({"type": t.r#type, "duration": k.trans})),
        "layers": s.layers.iter().map(layer).collect::<Vec<_>>(),
        "speech": p.timing.get(&s.id).map(|t| t.lines.iter().map(|x| json!({"who": x.who, "text": x.text, "start": x.start, "end": x.end})).collect::<Vec<_>>()),
        "cues": p.timing.get(&s.id).map(|t| &t.marks),
        "sfx": s.sfx.iter().map(|x| json!({"at": x.at, "name": x.name})).collect::<Vec<_>>(), "skills": s.skills,
    })).collect::<Vec<_>>().into();
    v["tracks"] = p.project.audio.tracks.iter().map(|t| {
        let b = p.audio.stems.get(&t.id);
        // Peak per slice, for the timeline.
        let peaks = b.map(|b| { let n = 240; let s = (b.len() / n).max(1); (0..n).map(|i| (b.l.iter().skip(i * s).take(s).step_by(16).fold(0f32, |m, x| m.max(x.abs())) * 100.0).round() / 100.0).collect::<Vec<_>>() });
        json!({"id": t.id, "peaks": peaks})
    }).collect::<Vec<_>>().into();
    v["loudness"] = p.audio.loudness.into();
    v["notes"] = serde_json::to_value(&p.notes)?;
    Ok(v.into())
}

fn check(cx: &Cx, a: Check) -> Result<Out> {
    let o = cx.options(&look(&a.options, true));
    if a.fix {
        let b = vf_qa::Budget { iterations: a.iterations, seconds: a.seconds, target: a.target };
        let r = cx.edit(&a.project, |l| vf_qa::correct(l, &o, &b, cx.log, cx.cancel))?;
        return Ok(serde_json::to_value(r)?.into());
    }
    let l = cx.open(&a.project)?;
    let p = cx.ready(&l, &o)?;
    let mut r = vf_qa::check(&l, &p, cx.log);
    if let Some(f) = &a.file {
        let full = cx.ready(&l, &cx.options(&look(&a.options, false)))?;
        let mut i = r.issues.clone();
        i.extend(vf_qa::check_file(&full, &safe_join(&l.dir, f)?)?);
        r = vf_qa::Report::new(i, r.samples, r.seconds);
    }
    vf_qa::remember(&l, &serde_json::to_value(&r)?)?;
    Ok(serde_json::to_value(r)?.into())
}

fn frame(cx: &Cx, a: Frame) -> Result<Out> {
    let mut l = cx.open(&a.project)?;
    if !a.ops.is_empty() { l.edit(&a.ops)?; }
    let p = cx.ready(&l, &cx.options(&look(&a.look, !a.full)))?;
    let mut t = match (a.frame, a.time) { (Some(f), _) => f as f64 / p.project.output.fps, (_, Some(t)) => t, _ => 0.0 };
    if let Some(s) = &a.scene {
        let (i, _) = p.project.scene(s).with_context(|| format!("no scene \"{s}\""))?;
        t = p.slots[i].start + if a.time.is_some() { t } else { p.slots[i].dur * 0.6 };
    }
    if !t.is_finite() || t < 0.0 || t > p.duration() + 1e-6 { bail!("{t:.2} s is outside the film, which lasts {:.2} s", p.duration()) }
    let t = t.min(p.duration() - 0.5 / p.project.output.fps);
    let probe = Probe::default();
    let scale = a.width.clamp(32, 4096) as f32 / p.project.output.width as f32;
    let q = Quality { scale, samples: if a.full { 1.0 } else { 0.25 }, motion_blur: a.full, probe: a.layers.then_some(&probe) };
    let png = vf_media::render::png(p.at(t, q)?)?;
    let i = p.scene_at(t);
    let marks: Vec<Value> = probe.take().into_iter().filter(|m| m.opacity > 0.01).map(|m| json!({"path": edit_path(&l, &m.path), "kind": m.kind, "box": m.bbox.map(|v| v.round()), "opacity": (m.opacity * 100.0).round() / 100.0, "text": m.text, "size": m.size.round(), "role": m.role})).collect();
    Ok(Out { value: json!({"time": t, "frame": (t * p.project.output.fps).floor(), "scene": p.project.scenes[i].id, "sceneTime": t - p.slots[i].start, "duration": p.duration(), "canvas": [p.project.output.width, p.project.output.height], "layers": marks}), images: vec![(format!("{t:.2} s"), png)] })
}

/// Parts drawn by a component or generated group belong to the nearest item the project file holds.
fn edit_path(l: &Loaded, mark: &str) -> String {
    let mut m = mark;
    loop {
        if let Some(p) = vf_qa::raw_path(l, m) { return p }
        match m.rsplit_once('.') { Some((a, _)) => m = a, None => return format!("scenes.{mark}") }
    }
}

/// Cuts a project down to one scene.
fn only(l: &Loaded, id: &str) -> Result<Loaded> {
    let mut l = l.clone();
    let s = l.raw["scenes"].as_array_mut().context("the project has no scenes")?;
    s.retain(|s| s["id"] == id);
    let Some(x) = s.first_mut() else { bail!("no scene \"{id}\"") };
    x.as_object_mut().unwrap().shift_remove("transition");
    Ok(l)
}

fn render(cx: &Cx, a: Render) -> Result<Out> {
    let mut l = cx.open(&a.project)?;
    let f = Format::parse(&a.format)?;
    if let Some(s) = &a.scene { l = only(&l, s)? }
    let mut o = cx.options(&look(&a.look, a.preview));
    if let Some(v) = a.scale { o.scale = v }
    if let Some(v) = a.samples { o.samples = v }
    if let Some(v) = a.motion_blur { o.motion_blur = v }
    o.fps = a.fps;
    if a.crf.is_some() { o.crf = a.crf }
    o.hardware = a.hardware;
    let p = cx.ready(&l, &o)?;
    let out = match &a.output {
        Some(x) if cx.root.is_none() => PathBuf::from(x),
        Some(x) => safe_join(&l.dir, x)?,
        None => {
            let tag: Vec<String> = [Some(slug(l.raw["title"].as_str().unwrap_or("video"))), a.scene.clone(), a.look.variant.clone(), a.look.locale.clone(), a.preview.then(|| "preview".into())].into_iter().flatten().collect();
            l.dir.join("renders").join(if f == Format::Png { format!("{}-frames", tag.join("-")) } else { format!("{}.{}", tag.join("-"), f.ext()) })
        }
    };
    let helpers = crate::worker::helpers(cx.workers, &l, &o, f, &p, cx.log)?;
    let r = p.render(&out, f, &helpers, cx.log, cx.cancel)?;
    let mut v = serde_json::to_value(&r)?;
    if let Ok(rel) = r.path.strip_prefix(&l.dir) { v["file"] = rel.to_string_lossy().replace('\\', "/").into() }
    v["warnings"] = json!(p.notes.iter().filter(|n| n.severity != Severity::Info).map(|n: &Issue| &n.message).collect::<Vec<_>>());
    Ok(v.into())
}

const TYPES: [&str; 28] = ["png", "jpg", "jpeg", "webp", "svg", "gif", "mp4", "mov", "webm", "mkv", "wav", "mp3", "m4a", "ogg", "flac", "glb", "gltf", "obj", "stl", "blend", "ttf", "otf", "json", "csv", "lottie", "hdr", "tsx", "html"];
fn add_asset(cx: &Cx, mut a: AddAsset) -> Result<Out> {
    let sticker = a.sticker.as_ref().map(|k| library::stickers().get(k).with_context(|| format!("no sticker \"{k}\". `catalog` with kind stickers lists them"))).transpose()?;
    if let (Some(s), Some(k)) = (sticker, &a.sticker) {
        for (f, v) in [(&mut a.id, k.as_str()), (&mut a.alt, &s.name)] { if f.is_empty() { *f = v.into() } }
        (a.license, a.source, a.author) = ("Apache-2.0".into(), "FrameCraft".into(), "FrameCraft".into());
    }
    if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) { bail!("the asset id may only use letters, digits, - and _") }
    if a.license.trim().is_empty() { bail!("say under which licence the file may be used, for example CC0-1.0, or \"own work\"") }
    let (name, bytes) = match (&a.file, &a.data, sticker) {
        (None, None, Some(s)) => (format!("{}.svg", a.sticker.as_deref().unwrap_or_default()), s.svg.clone().into_bytes()),
        (Some(f), None, None) => {
            if !cx.local { bail!("send the file content as `data`, or upload it first") }
            (Path::new(f).file_name().context("not a file")?.to_string_lossy().to_string(), std::fs::read(f).with_context(|| format!("cannot read {f}"))?)
        }
        (None, Some(d), None) => (a.name.clone().context("give the file a `name`")?, base64::engine::general_purpose::STANDARD.decode(d).context("data is not valid base64")?),
        _ => bail!("give one of `file`, `data` or `sticker`"),
    };
    cx.edit(&a.project, |l| {
        let rel = store(l, &name, &bytes)?;
        l.edit(&[Op::Set { path: format!("assets.{}", a.id), value: json!({"src": rel, "license": a.license, "source": a.source, "author": a.author, "alt": a.alt, "hash": vf_media::engine::file_hash(&l.dir.join(&rel))?}) }])?;
        Ok(json!({"id": a.id, "src": rel, "revision": l.commit(&format!("Add asset {}", a.id))?, "stamp": stamp(&l.raw)}).into())
    })
}
fn import_brand(cx: &Cx, a: ImportBrand) -> Result<Out> {
    let md = match (&a.file, a.text) {
        (Some(f), None) => {
            if !cx.local { bail!("send the content of the file as `text`") }
            std::fs::read_to_string(f).with_context(|| format!("cannot read {f}"))?
        }
        (None, Some(t)) => t,
        _ => bail!("give either `file` or `text`"),
    };
    let b = vf_core::brand::design_md(&md, &vf_render::text::has_font)?;
    cx.edit(&a.project, |l| {
        let ops: Vec<Op> = [("colors", &b.colors), ("fonts", &b.fonts)].into_iter().flat_map(|(k, m)| m.iter().map(move |(n, v)| (k, n, v))).map(|(k, n, v)| Op::Set { path: format!("brand.{k}.{n}"), value: v.as_str().into() }).collect();
        let issues = l.edit(&ops)?;
        Ok(json!({"colors": b.colors, "fonts": b.fonts, "notes": b.notes, "issues": issues, "revision": l.commit("Import brand")?, "stamp": stamp(&l.raw)}).into())
    })
}
/// Writes a file under `assets/` without replacing a different one.
pub fn store(l: &Loaded, name: &str, bytes: &[u8]) -> Result<String> {
    let name: String = Path::new(name).file_name().context("bad file name")?.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '-' }).collect();
    let (stem, ext) = name.rsplit_once('.').context("the file name needs an extension")?;
    let ext = ext.to_lowercase();
    if !TYPES.contains(&ext.as_str()) { bail!(".{ext} files are not supported. Use {}", TYPES.join(", ")) }
    std::fs::create_dir_all(l.dir.join("assets"))?;
    let stem = stem.trim_matches('.');
    let rel = std::iter::once(format!("assets/{stem}.{ext}")).chain((2..).map(|i| format!("assets/{stem}-{i}.{ext}"))).find(|r| std::fs::read(l.dir.join(r)).map_or(true, |b| b == bytes)).unwrap();
    std::fs::write(safe_join(&l.dir, &rel)?, bytes)?;
    Ok(rel)
}

fn models(_: &Cx, a: Models) -> Result<Out> {
    let r = gen::registry()?;
    let v: BTreeMap<&String, Value> = r.models.iter().filter(|(_, m)| a.task.as_ref().is_none_or(|t| *t == m.task)).map(|(k, m)| {
        let p = r.providers.get(&m.provider);
        (k, json!({"task": m.task, "about": m.about, "provider": m.provider, "ready": p.is_some_and(gen::configured), "inputs": m.inputs, "params": m.params, "cost": gen::price(m, &m.params.iter().filter_map(|(k, p)| Some((k.clone(), p.default.clone()?))).collect()), "prices": m.prices, "license": m.license}))
    }).collect();
    Ok(json!({"models": v, "providers": r.providers.iter().map(|(k, p)| (k, json!({"about": p.about, "kind": p.kind, "ready": gen::configured(p)}))).collect::<BTreeMap<_, _>>(), "config": gen::config_file()}).into())
}

fn doctor(cx: &Cx, _: Empty) -> Result<Out> {
    let tool = |n: &str| tools::find(n).map(|p| if cx.local { json!(p) } else { json!(true) });
    let c = llm::Config::load()?;
    let (model, choices, using) = (c.model.clone(), c.choices(), c.provider.clone());
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"), "build": &vf_media::render::build_id()[..12], "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "gpu": vf_render::gpu::adapter().map_err(|e| format!("{e:#}")).unwrap_or_else(|e| e),
        "ffmpeg": tool("ffmpeg"), "hardwareEncoder": vf_media::ffmpeg::hardware(), "speech": speech::available(), "web": vf_media::web::installed(), "blender": tool("blender"),
        "languageModel": match c.connect() { Ok(Some(_)) => json!({"ready": true, "using": using.unwrap_or("claude".into()), "model": model, "choices": choices}), Ok(None) => json!({"ready": false, "choices": choices}), Err(e) => json!({"ready": false, "error": format!("{e:#}"), "choices": choices}) },
        "install": tools::INSTALLABLE, "home": cx.local.then(tools::home),
    }).into())
}
