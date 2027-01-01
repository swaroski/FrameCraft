//! Generative models behind one request format.
//!
//! A registry describes each model: its task, inputs, settings and limits. Forms, validation and
//! documentation are derived from it, so adding a model needs no code. Definitions come from the
//! built-in list and the user's own file, never from a project, so a project cannot redirect keys.
use crate::{ffmpeg, stage, tools, Log};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use vf_core::{project::safe_join, Loaded};

const MAX_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Provider {
    /// builtin, comfyui or http
    pub kind: String,
    pub about: String,
    pub url: String,
    /// Values may use `${NAME}` for environment variables.
    pub headers: BTreeMap<String, String>,
    #[serde(flatten)]
    pub call: Call,
}
/// How an HTTP provider is called. A model may override its provider's settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Call {
    pub submit: Option<String>,
    pub body: Option<Value>,
    /// Pointer to the address to poll. Without it the reply is the result.
    pub poll: Option<String>,
    pub status: Option<String>,
    pub done: Vec<String>,
    pub failed: Vec<String>,
    /// Pointer to an address holding the result once finished.
    pub result_url: Option<String>,
    pub result: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub provider: String,
    /// image, video, speech, music, sfx, model3d, upscale, interpolate, removeBackground, lipSync ...
    pub task: String,
    pub about: String,
    /// The provider's own name for the model.
    pub remote: String,
    pub inputs: BTreeMap<String, Input>,
    pub params: BTreeMap<String, Param>,
    pub prompt_field: Option<String>,
    /// US dollars per call, when known.
    pub cost: Option<f64>,
    /// US dollars by `resolution`. For a model with a `duration`, the price of one second.
    pub prices: BTreeMap<String, f64>,
    pub license: String,
    pub workflow: Option<Value>,
    /// Setting name to workflow pointer.
    pub map: BTreeMap<String, String>,
    #[serde(flatten)]
    pub call: Call,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    /// image, video, audio or any
    pub kind: String,
    pub required: bool,
    pub about: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Param {
    pub r#type: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub r#enum: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    pub about: String,
    pub required: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Registry {
    pub providers: BTreeMap<String, Provider>,
    pub models: BTreeMap<String, Model>,
}

/// One request format for every model.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub model: String,
    pub prompt: String,
    pub params: Map<String, Value>,
    /// Input name to asset id or project file, including earlier results. Write film@12.5 for the film's own picture at 12.5 seconds. A clip given as a picture lends its last frame, or its first one for `end`.
    pub inputs: BTreeMap<String, String>,
    /// Refuse when the known price is higher.
    pub max_cost: Option<f64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Generation {
    pub id: String,
    /// running, done or failed
    pub status: String,
    pub request: Request,
    pub task: String,
    pub provider: String,
    pub remote: String,
    pub created: u64,
    pub seconds: f64,
    pub cost: Option<f64>,
    /// Project-relative output.
    pub output: String,
    pub error: String,
    /// Where the provider reports on this job. Kept until the file is here, so a paid job is picked up again and never sent twice.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub poll: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_url: Option<String>,
}

pub fn config_file() -> PathBuf {
    if let Some(p) = std::env::var_os("FRAMECRAFT_MODELS") {
        return p.into();
    }
    let base = if cfg!(windows) { std::env::var_os("APPDATA").map(PathBuf::from) } else { std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or(std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))) };
    base.unwrap_or_default().join("framecraft/models.json")
}
pub fn registry() -> Result<Registry> {
    let mut r: Registry = serde_json::from_str(include_str!("../../../library/models.json"))?;
    let f = config_file();
    if let Ok(b) = std::fs::read(&f) {
        let u: Registry = serde_json::from_slice(&b).with_context(|| f.display().to_string())?;
        r.providers.extend(u.providers);
        r.models.extend(u.models);
    }
    Ok(r)
}
/// True when the provider's keys are present.
pub fn configured(p: &Provider) -> bool {
    p.kind == "builtin" || p.headers.values().all(|h| expand(h).is_ok())
}
fn expand(s: &str) -> Result<String> {
    let (mut o, mut r) = (String::new(), s);
    while let Some(a) = r.find("${") {
        let b = r[a..].find('}').context("unclosed ${ in a header")? + a;
        o.push_str(&r[..a]);
        o.push_str(&std::env::var(&r[a + 2..b]).ok().filter(|v| !v.is_empty()).with_context(|| format!("set the environment variable {} to use this provider", &r[a + 2..b]))?);
        r = &r[b + 1..];
    }
    Ok(o + r)
}

/// What a call costs with these settings, when known.
pub fn price(m: &Model, params: &Map<String, Value>) -> Option<f64> {
    if m.prices.is_empty() { return m.cost }
    let each = m.prices.get(params.get("resolution").and_then(Value::as_str).unwrap_or_default())?;
    Some(each * params.get("duration").and_then(Value::as_f64).unwrap_or(1.0))
}

/// Fills defaults and checks every setting against the model's limits.
pub fn validate(name: &str, m: &Model, q: &Request) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    for (k, v) in &q.params {
        let Some(p) = m.params.get(k) else { bail!("model \"{name}\" has no setting \"{k}\". It accepts: {}", m.params.keys().cloned().collect::<Vec<_>>().join(", ")) };
        let ok = match p.r#type.as_str() { "number" => v.is_number(), "integer" => v.is_i64() || v.is_u64(), "boolean" => v.is_boolean(), "string" => v.is_string(), _ => true };
        if !ok {
            bail!("{k} must be a {}", p.r#type);
        }
        let same = |e: &Value| e == v || (e.as_f64().is_some() && e.as_f64() == v.as_f64());
        if !p.r#enum.is_empty() && !p.r#enum.iter().any(same) {
            bail!("{k} must be one of {}", Value::from(p.r#enum.clone()));
        }
        if let Some(x) = v.as_f64() {
            if p.min.is_some_and(|a| x < a) || p.max.is_some_and(|b| x > b) {
                bail!("{k} = {x} is outside {}..{}", p.min.map(|v| v.to_string()).unwrap_or_default(), p.max.map(|v| v.to_string()).unwrap_or_default());
            }
        }
        out.insert(k.clone(), v.clone());
    }
    for (k, p) in &m.params {
        match (&p.default, out.contains_key(k)) {
            (Some(d), false) if !d.is_null() => { out.insert(k.clone(), d.clone()); }
            (_, false) if p.required => bail!("{k} is required by \"{name}\""),
            _ => {}
        }
    }
    for (k, i) in &m.inputs {
        if i.required && !q.inputs.contains_key(k) {
            bail!("\"{name}\" needs an input \"{k}\" ({})", i.kind);
        }
    }
    if let Some(k) = q.inputs.keys().find(|k| !m.inputs.contains_key(*k)) {
        bail!("\"{name}\" has no input \"{k}\"");
    }
    if let (Some(c), Some(x)) = (price(m, &out), q.max_cost) {
        if c > x {
            bail!("\"{name}\" costs about ${c:.3} per call, above the limit of ${x:.3}");
        }
    }
    Ok(out)
}

fn record(l: &Loaded, g: &Generation) -> Result<()> {
    let d = l.dir.join(".video/generations");
    std::fs::create_dir_all(&d)?;
    let t = d.join(format!("{}.tmp", g.id));
    std::fs::write(&t, serde_json::to_vec_pretty(g)?)?;
    Ok(std::fs::rename(t, d.join(format!("{}.json", g.id)))?)
}
/// Every generation in the project, newest first.
pub fn history(l: &Loaded) -> Vec<Generation> {
    let mut v: Vec<Generation> = std::fs::read_dir(l.dir.join(".video/generations")).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
    v.sort_by_key(|g| std::cmp::Reverse(g.created));
    v
}
fn key(m: &Model, q: &Request, params: &Map<String, Value>, files: &[(String, PathBuf)]) -> Result<String> {
    let mut h = vec![m.provider.clone(), m.remote.clone(), q.model.clone(), q.prompt.clone(), serde_json::to_string(params)?];
    for (k, f) in files {
        h.push(format!("{k}:{}", crate::engine::file_hash(f)?));
    }
    Ok(vf_core::hash(&h.iter().map(|s| s.as_bytes()).collect::<Vec<_>>()))
}

/// Runs a request and returns the output file. The same request returns the stored result.
pub fn generate(l: &Loaded, q: &Request, log: Log) -> Result<PathBuf> {
    let reg = registry()?;
    let m = reg.models.get(&q.model).with_context(|| format!("unknown model \"{}\". Available: {}", q.model, reg.models.keys().cloned().collect::<Vec<_>>().join(", ")))?;
    let p = reg.providers.get(&m.provider).with_context(|| format!("model \"{}\" names unknown provider \"{}\"", q.model, m.provider))?;
    let proj = l.project().ok();
    let mut fitted = q.clone();
    if let (Some(p), Some(a)) = (&proj, m.params.get("aspect_ratio")) {
        // The film's own shape, where the model offers it.
        let film = p.output.width as f64 / p.output.height as f64;
        let same = |v: &&Value| v.as_str().and_then(|s| s.split_once(':')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).is_some_and(|r| (r / film - 1.0).abs() < 0.02);
        if let Some(v) = a.r#enum.iter().find(same) { fitted.params.entry("aspect_ratio").or_insert(v.clone()); }
    }
    let q = &fitted;
    let params = validate(&q.model, m, q)?;
    let files: Vec<(String, PathBuf)> = q.inputs.iter().map(|(k, r)| {
        let f = match &proj { Some(p) => l.file(p, r)?, None => safe_join(&l.dir, r)? };
        if !f.is_file() { bail!("input \"{k}\": {r} does not exist") }
        Ok((k.clone(), f))
    }).collect::<Result<_>>()?;
    let id = key(m, q, &params, &files)?;
    let old = std::fs::read(l.dir.join(format!(".video/generations/{id}.json"))).ok().and_then(|b| serde_json::from_slice::<Generation>(&b).ok()).unwrap_or_default();
    if old.status == "done" && l.dir.join(&old.output).is_file() {
        return Ok(l.dir.join(old.output));
    }
    let mut g = Generation { id: id.clone(), status: "running".into(), request: q.clone(), task: m.task.clone(), provider: m.provider.clone(), remote: m.remote.clone(), created: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(), cost: price(m, &params), poll: old.poll, result_url: old.result_url, ..Default::default() };
    record(l, &g)?;
    stage(log, format!("generating with {}", q.model));
    let t0 = Instant::now();
    let dir = l.dir.join("assets/generated");
    let r = (|| {
        std::fs::create_dir_all(&dir)?;
        let t = tools::tempdir(&dir)?;
        let files = files.iter().map(|(k, f)| Ok((k.clone(), if m.inputs[k].kind == "image" { still(f, k == "end", &t.0.join(format!("in-{k}.png")))? } else { f.clone() }))).collect::<Result<Vec<_>>>()?;
        let f = match p.kind.as_str() {
            "builtin" => builtin(&q.model, &params, &files, &t.0)?,
            "comfyui" => comfy(p, m, q, &params, &files, &t.0)?,
            "http" => http(p, m, q, &params, &files, &t.0, &mut g, &|g| record(l, g))?,
            k => bail!("provider \"{}\" has unknown kind \"{k}\"", m.provider),
        };
        let out = dir.join(format!("{id}.{}", f.extension().and_then(|e| e.to_str()).unwrap_or("bin")));
        std::fs::rename(&f, &out)?;
        Ok(out)
    })();
    g.seconds = (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0;
    match &r {
        Ok(f) => { g.poll.clear(); g.result_url = None; g.status = "done".into(); g.output = f.strip_prefix(&l.dir)?.to_string_lossy().replace('\\', "/") }
        Err(e) => { g.status = "failed".into(); g.cost = None; g.error = format!("{e:#}") }
    }
    record(l, &g)?;
    r
}

/// A picture as it is, or one frame of a clip.
fn still(f: &Path, first: bool, out: &Path) -> Result<PathBuf> {
    let ext = f.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if !["mp4", "mov", "webm", "mkv", "m4v", "gif"].contains(&ext.as_str()) { return Ok(f.into()) }
    let mut c = ffmpeg::cmd()?;
    c.args(ffmpeg::LOCAL);
    if !first { c.args(["-sseof", "-1"]); }
    c.arg("-i").arg(f).args(["-an", "-update", "1"]);
    if first { c.args(["-frames:v", "1"]); }
    ffmpeg::run({ c.arg(out); c }, "taking a frame")?;
    if !out.is_file() { bail!("{} has no picture to take", f.display()) }
    Ok(out.into())
}

fn builtin(name: &str, q: &Map<String, Value>, files: &[(String, PathBuf)], t: &Path) -> Result<PathBuf> {
    let src = &files.first().context("no input")?.1;
    let i = ffmpeg::probe(src)?;
    let still = i.frames <= 1;
    let n = |k: &str| q.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let vf = match name {
        "upscale" => format!("scale=iw*{0}:ih*{0}:flags=lanczos,unsharp=5:5:{1}", n("factor"), n("sharpen")),
        "interpolate" => format!("minterpolate=fps={}:mi_mode=mci:mc_mode=aobmc:vsbmc=1", n("fps")),
        "key-background" => key_filter(q["color"].as_str().unwrap_or("#00ff00"), n("tolerance"), n("softness"))?,
        o => bail!("no built-in model \"{o}\""),
    };
    let alpha = name == "key-background";
    let out = t.join(if still { "out.png" } else if alpha { "out.mov" } else { "out.mp4" });
    let mut c = ffmpeg::cmd()?;
    c.args(ffmpeg::LOCAL).arg("-i").arg(src).args(["-vf", &vf]);
    if !still {
        c.args(ffmpeg::codec_args(if alpha { ffmpeg::Format::Mov } else { ffmpeg::Format::Mp4 }, 14, i.fps.max(1.0), alpha, false)).args(["-c:a", "copy"]);
    }
    ffmpeg::run({ c.arg(&out); c }, name)?;
    Ok(out)
}
/// Colour key with spill removal.
pub fn key_filter(color: &str, tol: f64, soft: f64) -> Result<String> {
    let c = vf_core::anim::hex(color).with_context(|| format!("\"{color}\" is not a hex colour"))?;
    let h = |v: f32| (v * 255.0).round() as u8;
    let spill = if c[1] > c[2] { "green" } else { "blue" };
    Ok(format!("chromakey=0x{:02x}{:02x}{:02x}:{}:{},despill=type={spill}", h(c[0]), h(c[1]), h(c[2]), tol.clamp(0.01, 1.0), soft.clamp(0.0, 1.0)))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).http_status_as_error(false).max_redirects(3).build().into()
}
fn origin(u: &str) -> &str {
    let s = u.find("://").map(|i| i + 3).unwrap_or(0);
    &u[..u[s..].find('/').map(|i| i + s).unwrap_or(u.len())]
}
/// The provider's own refusal, unlike a lost connection.
#[derive(Debug)]
struct Refused(u16, String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.1) }
}
impl std::error::Error for Refused {}
enum Reply {
    Json(Value),
    File(Vec<u8>, String),
}
/// Sends a request. Keys go only to the provider's own address, and replies are never logged.
fn send(p: &Provider, url: &str, body: Option<&Value>) -> Result<Reply> {
    let own = origin(url) == origin(&p.url);
    if !own && !url.starts_with("https://") {
        bail!("refusing to read a result from {}", origin(url));
    }
    let a = agent();
    let mut hs = vec![];
    if own || (p.kind == "http" && origin(url).ends_with(".fal.run") && origin(&p.url).ends_with(".fal.run")) {
        for (k, v) in &p.headers { hs.push((k.clone(), expand(v)?)) }
    }
    let mut r = match body {
        Some(b) => hs.iter().fold(a.post(url), |r, (k, v)| r.header(k, v)).send_json(b),
        None => hs.iter().fold(a.get(url), |r, (k, v)| r.header(k, v)).call(),
    }.with_context(|| format!("cannot reach {}", origin(url)))?;
    let ty = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().split(';').next().unwrap_or_default().to_lowercase();
    let b = r.body_mut().with_config().limit(MAX_BYTES).read_to_vec()?;
    if !r.status().is_success() {
        bail!(Refused(r.status().as_u16(), format!("{} answered {}: {}", origin(url), r.status(), String::from_utf8_lossy(&b).chars().take(300).collect::<String>())));
    }
    if ty.contains("json") { Ok(Reply::Json(serde_json::from_slice(&b)?)) } else { Ok(Reply::File(b, ty)) }
}
fn extension(ty: &str, url: &str, b: &[u8]) -> &'static str {
    match b { [0x89, b'P', b'N', b'G', ..] => return "png", [0xff, 0xd8, ..] => return "jpg", [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', ..] => return "webp", [b'R', b'I', b'F', b'F', ..] => return "wav", [_, _, _, _, b'f', b't', b'y', b'p', ..] => return "mp4", [0x1a, 0x45, 0xdf, 0xa3, ..] => return "webm", [b'g', b'l', b'T', b'F', ..] => return "glb", [b'I', b'D', b'3', ..] => return "mp3", _ => {} }
    let u = url.split('?').next().unwrap_or_default().to_lowercase();
    ["png", "jpg", "webp", "mp4", "webm", "mov", "wav", "mp3", "ogg", "flac", "glb"].into_iter().find(|e| u.ends_with(&format!(".{e}")) || ty.ends_with(e)).unwrap_or("bin")
}
fn store(b: Vec<u8>, ty: &str, url: &str, t: &Path) -> Result<PathBuf> {
    if b.is_empty() { bail!("the provider returned an empty file") }
    let f = t.join(format!("out.{}", extension(ty, url, &b)));
    std::fs::write(&f, b)?;
    Ok(f)
}
/// First media address or embedded file in a reply.
fn media(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.starts_with("https://") || s.starts_with("http://") || s.starts_with("data:") => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(media),
        Value::Object(o) => o.get("b64_json").and_then(Value::as_str).map(|s| format!("data:;base64,{s}")).or_else(|| ["url", "video", "image", "audio", "images"].iter().find_map(|k| o.get(*k).and_then(media))).or_else(|| o.values().find_map(media)),
        _ => None,
    }
}
/// Writes a request from its template. `$input` and `*` stand for every setting that has no place of its own,
/// `$name` for one of them. A part that needs a missing one is left out.
fn fill(t: &Value, input: &Map<String, Value>, remote: &str) -> Value {
    fn named(t: &Value, out: &mut Vec<String>) {
        match t {
            Value::String(s) => out.extend(s.strip_prefix('$').map(String::from)),
            Value::Array(a) => a.iter().for_each(|v| named(v, out)),
            Value::Object(o) => o.values().for_each(|v| named(v, out)),
            _ => {}
        }
    }
    fn go(t: &Value, input: &Map<String, Value>, rest: &Map<String, Value>, remote: &str) -> Option<Value> {
        Some(match t {
            Value::String(s) if s == "$input" => Value::Object(rest.clone()),
            Value::String(s) if s == "$remote" => remote.into(),
            Value::String(s) if s.starts_with('$') => input.get(&s[1..])?.clone(),
            Value::Array(a) => {
                let v: Vec<Value> = a.iter().filter_map(|v| go(v, input, rest, remote)).collect();
                if v.is_empty() && !a.is_empty() { return None }
                v.into()
            }
            Value::Object(o) => {
                let mut m = Map::new();
                for (k, v) in o { if k == "*" { m.extend(rest.clone()) } else { m.insert(k.clone(), go(v, input, rest, remote)?); } }
                Value::Object(m)
            }
            v => v.clone(),
        })
    }
    let mut own = vec![];
    named(t, &mut own);
    let rest: Map<String, Value> = input.iter().filter(|(k, _)| !own.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    match t {
        // At the top, only the part that lacks something goes.
        Value::Object(o) => o.iter().flat_map(|(k, v)| if k == "*" { rest.clone() } else { go(v, input, &rest, remote).map(|v| (k.clone(), v)).into_iter().collect() }).collect(),
        t => go(t, input, &rest, remote).unwrap_or_default(),
    }
}
fn data_uri(f: &Path) -> Result<String> {
    if std::fs::metadata(f)?.len() > 50 << 20 { bail!("{} is too large to upload (50 MB limit)", f.display()) }
    Ok(format!("data:{};base64,{}", crate::web::mime(&f.to_string_lossy()), B64.encode(std::fs::read(f)?)))
}

#[allow(clippy::too_many_arguments)]
fn http(p: &Provider, m: &Model, q: &Request, params: &Map<String, Value>, files: &[(String, PathBuf)], t: &Path, g: &mut Generation, save: &dyn Fn(&Generation) -> Result<()>) -> Result<PathBuf> {
    let mut input = params.clone();
    if !q.prompt.is_empty() { input.insert(m.prompt_field.clone().unwrap_or("prompt".into()), q.prompt.clone().into()); }
    for (k, f) in files { input.insert(k.clone(), data_uri(f)?.into()); }
    let c = &m.call;
    let d = &p.call;
    let pick = |a: &Option<String>, b: &Option<String>| a.clone().or(b.clone());
    let path = pick(&c.submit, &d.submit).context("the provider has no submit address")?.replace("{remote}", &m.remote);
    let body = fill(c.body.as_ref().or(d.body.as_ref()).unwrap_or(&json!({"*": "$input"})), &input, &m.remote);
    let resumed = !g.poll.is_empty();
    let mut v = if resumed { Value::Null } else { match send(p, &format!("{}{path}", p.url.trim_end_matches('/')), Some(&body))? { Reply::File(b, ty) => return store(b, &ty, "", t), Reply::Json(v) => v } };
    if let Some(ptr) = pick(&c.poll, &d.poll) {
        if !resumed {
            g.poll = v.pointer(&ptr).and_then(Value::as_str).context("the provider gave no address to follow")?.to_string();
            g.result_url = pick(&c.result_url, &d.result_url).and_then(|r| v.pointer(&r)?.as_str().map(String::from));
            save(g)?;
        }
        let (url, result) = (g.poll.clone(), g.result_url.clone());
        let st = pick(&c.status, &d.status).unwrap_or("/status".into());
        let (done, failed) = (if c.done.is_empty() { &d.done } else { &c.done }, if c.failed.is_empty() { &d.failed } else { &c.failed });
        let (t0, mut wait, mut lost) = (Instant::now(), 400u64, 0);
        loop {
            let s = v.pointer(&st).and_then(Value::as_str).unwrap_or_default().to_string();
            if done.contains(&s) { break }
            if failed.contains(&s) { g.poll.clear(); bail!("the provider reported: {}", v.get("error").map(|e| e.to_string()).unwrap_or(s)) }
            if t0.elapsed() > Duration::from_secs(1800) { bail!("no result after 30 minutes") }
            std::thread::sleep(Duration::from_millis(wait));
            wait = (wait * 3 / 2).min(8000);
            match send(p, &url, None) {
                Ok(Reply::Json(n)) => { v = n; lost = 0 }
                Ok(_) => bail!("unexpected reply while waiting"),
                Err(e) => {
                    let gone = e.downcast_ref::<Refused>().is_some_and(|r| (400..500).contains(&r.0) && r.0 != 429);
                    if gone { g.poll.clear() }
                    lost += 1;
                    if gone || lost > 5 { return Err(e) }
                }
            }
        }
        if let Some(u) = result {
            v = match send(p, &u, None)? { Reply::Json(v) => v, Reply::File(b, ty) => return store(b, &ty, &u, t) };
        }
    }
    let r = pick(&c.result, &d.result).and_then(|r| v.pointer(&r).cloned()).unwrap_or(v);
    let u = media(&r).context("the reply holds no media")?;
    if let Some(d) = u.strip_prefix("data:") {
        let (ty, b) = d.split_once(',').context("bad data address")?;
        return store(B64.decode(b.trim())?, ty.split(';').next().unwrap_or_default(), "", t);
    }
    match send(p, &u, None)? { Reply::File(b, ty) => store(b, &ty, &u, t), Reply::Json(_) => bail!("the result address returned JSON, not media") }
}

fn comfy(p: &Provider, m: &Model, q: &Request, params: &Map<String, Value>, files: &[(String, PathBuf)], t: &Path) -> Result<PathBuf> {
    let base = p.url.trim_end_matches('/');
    let mut w = m.workflow.clone().context("this ComfyUI model has no workflow")?;
    let mut set = |k: &str, v: Value| -> Result<()> {
        let Some(ptr) = m.map.get(k) else { return Ok(()) };
        *w.pointer_mut(ptr).with_context(|| format!("the workflow has no {ptr}"))? = v;
        Ok(())
    };
    set("prompt", q.prompt.clone().into())?;
    for (k, v) in params { set(k, v.clone())? }
    for (k, f) in files {
        let name = format!("framecraft-{}.{}", crate::engine::file_hash(f)?, f.extension().and_then(|e| e.to_str()).unwrap_or("png"));
        let b = "----framecraft7d1f2c";
        let mut body = format!("--{b}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend(std::fs::read(f)?);
        body.extend(format!("\r\n--{b}\r\nContent-Disposition: form-data; name=\"overwrite\"\r\n\r\ntrue\r\n--{b}--\r\n").bytes());
        let mut r = agent().post(format!("{base}/upload/image")).header("content-type", format!("multipart/form-data; boundary={b}")).send(&body[..])?;
        let v: Value = r.body_mut().read_json()?;
        set(k, v["name"].clone())?;
    }
    let Reply::Json(v) = send(p, &format!("{base}/prompt"), Some(&json!({"prompt": w})))? else { bail!("unexpected reply from ComfyUI") };
    let id = v["prompt_id"].as_str().context("ComfyUI did not accept the workflow")?.to_string();
    let t0 = Instant::now();
    loop {
        let Reply::Json(h) = send(p, &format!("{base}/history/{id}"), None)? else { bail!("unexpected reply from ComfyUI") };
        if let Some(j) = h.get(&id) {
            if j["status"]["status_str"] == "error" { bail!("ComfyUI reported an error in the workflow") }
            let f = j["outputs"].as_object().into_iter().flatten().flat_map(|(_, o)| ["images", "gifs", "videos", "audio"].iter().filter_map(|k| o[*k].as_array()).flatten().cloned().collect::<Vec<_>>()).next();
            if let Some(f) = f {
                let e = |k: &str| f[k].as_str().unwrap_or_default().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
                let u = format!("{base}/view?filename={}&subfolder={}&type={}", e("filename"), e("subfolder"), e("type"));
                return match send(p, &u, None)? { Reply::File(b, ty) => store(b, &ty, f["filename"].as_str().unwrap_or_default(), t), _ => bail!("ComfyUI returned no file") };
            }
            if j["status"]["completed"] == true { bail!("the workflow finished without an output") }
        }
        if t0.elapsed() > Duration::from_secs(3600) { bail!("ComfyUI did not finish within an hour") }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Adds a Replicate model to the user's registry by reading its published input schema.
pub fn import(provider: &str, remote: &str) -> Result<String> {
    if provider != "replicate" { bail!("only Replicate publishes a schema to import; add other models to {}", config_file().display()) }
    if remote.split('/').count() != 2 || !remote.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)) { bail!("use owner/name") }
    let reg = registry()?;
    let p = &reg.providers[provider];
    let Reply::Json(v) = send(p, &format!("{}/models/{remote}", p.url), None)? else { bail!("unexpected reply") };
    let (name, m) = from_schema(provider, remote, &v)?;
    let f = config_file();
    let mut u: Value = std::fs::read(&f).ok().map(|b| serde_json::from_slice(&b)).transpose()?.unwrap_or(json!({}));
    u["models"][&name] = serde_json::to_value(m)?;
    std::fs::create_dir_all(f.parent().unwrap())?;
    std::fs::write(&f, serde_json::to_string_pretty(&u)?)?;
    Ok(name)
}
fn from_schema(provider: &str, remote: &str, v: &Value) -> Result<(String, Model)> {
    let s = &v["latest_version"]["openapi_schema"]["components"]["schemas"];
    let req: Vec<&str> = s["Input"]["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut m = Model { provider: provider.into(), remote: remote.into(), about: v["description"].as_str().unwrap_or_default().into(), license: v["license_url"].as_str().unwrap_or_default().into(), ..Default::default() };
    for (k, d) in s["Input"]["properties"].as_object().context("the model publishes no input schema")? {
        // Choices are stored in a separate schema.
        let r = d["allOf"][0]["$ref"].as_str().and_then(|r| r.rsplit('/').next()).map(|r| &s[r]).unwrap_or(d);
        let about = d["description"].as_str().unwrap_or_default().to_string();
        if r["format"] == "uri" {
            m.inputs.insert(k.clone(), Input { kind: "any".into(), required: req.contains(&k.as_str()), about });
        } else if k != "prompt" {
            m.params.insert(k.clone(), Param { r#type: r["type"].as_str().unwrap_or_default().into(), r#enum: r["enum"].as_array().cloned().unwrap_or_default(), min: r["minimum"].as_f64(), max: r["maximum"].as_f64(), default: d.get("default").cloned(), about, required: req.contains(&k.as_str()) });
        }
    }
    let text = format!("{remote} {}", m.about).to_lowercase();
    m.task = if text.contains("video") { "video" } else if text.contains("speech") || text.contains("tts") { "speech" } else if text.contains("music") { "music" } else { "image" }.into();
    Ok((remote.rsplit('/').next().unwrap().to_string(), m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    /// Tiny server that plays both an async HTTP provider and ComfyUI.
    fn server() -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log: std::sync::Arc<std::sync::Mutex<Vec<_>>> = Default::default();
        let (b, lg) = (base.clone(), log.clone());
        std::thread::spawn(move || {
            let mut polls = 0;
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut auth, mut len) = (String::new(), String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let lo = h.to_lowercase();
                    if let Some(v) = lo.strip_prefix("content-length:") { len = v.trim().parse().unwrap() }
                    if lo.starts_with("authorization:") { auth = h.trim().into() }
                    if h.trim().is_empty() { break }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let path = first.split(' ').nth(1).unwrap().to_string();
                lg.lock().unwrap().push((path.clone(), auth, String::from_utf8_lossy(&body).into()));
                let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
                let (ty, out): (&str, Vec<u8>) = match path.as_str() {
                    "/run/acme/v1" => ("application/json", json!({"poll": format!("{b}/job/1"), "status": "starting"}).to_string().into()),
                    "/job/1" => { polls += 1; ("application/json", json!({"status": if polls > 1 { "ok" } else { "starting" }, "output": [format!("{b}/file.png")]}).to_string().into()) }
                    "/prompt" => ("application/json", json!({"prompt_id": "p1"}).to_string().into()),
                    "/history/p1" => ("application/json", json!({"p1": {"outputs": {"7": {"images": [{"filename": "a b.png", "subfolder": "", "type": "output"}]}}}}).to_string().into()),
                    _ => ("image/png", png.to_vec()),
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
                let _ = s.write_all(&out);
            }
        });
        (base, log)
    }
    #[test]
    fn requests_are_checked_sent_and_remembered() {
        let (base, log) = server();
        let d = tools::tempdir(&std::env::temp_dir()).unwrap();
        let cfg = d.0.join("models.json");
        std::fs::write(&cfg, json!({
            "providers": {"acme": {"kind": "http", "url": base, "headers": {"Authorization": "Bearer ${FC_TEST_KEY}"}, "submit": "/run/{remote}", "body": {"input": "$input"}, "poll": "/poll", "status": "/status", "done": ["ok"], "failed": ["bad"], "result": "/output"}, "comfyui": {"kind": "comfyui", "url": base}},
            "models": {"acme": {"provider": "acme", "task": "image", "remote": "acme/v1", "cost": 0.5, "params": {"steps": {"type": "integer", "min": 1, "max": 9, "default": 4}, "size": {"type": "string", "enum": ["s", "m"]}}}}
        }).to_string()).unwrap();
        // Only this test reads these variables.
        std::env::set_var("FRAMECRAFT_MODELS", &cfg);
        let l = Loaded::new(d.0.clone(), json!({"scenes": []})).unwrap();
        let q = |p: Value| Request { model: "acme".into(), prompt: "a red kite".into(), params: p.as_object().unwrap().clone(), ..Default::default() };
        let err = |r: Request| format!("{:#}", generate(&l, &r, &crate::quiet).unwrap_err());
        assert!(err(q(json!({"stepz": 3}))).contains("no setting \"stepz\""));
        assert!(err(q(json!({"steps": 30}))).contains("outside 1..9"));
        assert!(err(q(json!({"size": "xl"}))).contains("one of"));
        assert!(err(Request { max_cost: Some(0.1), ..q(json!({})) }).contains("above the limit"));
        assert!(err(q(json!({}))).contains("FC_TEST_KEY"));
        std::env::set_var("FC_TEST_KEY", "k1");
        let f = generate(&l, &q(json!({"size": "m"})), &crate::quiet).unwrap();
        assert!(f.extension().unwrap() == "png" && std::fs::read(&f).unwrap().len() == 7);
        let n = log.lock().unwrap().len();
        assert_eq!(generate(&l, &q(json!({"size": "m"})), &crate::quiet).unwrap(), f);
        assert_eq!(log.lock().unwrap().len(), n, "a repeated request must not call the provider");
        let first = log.lock().unwrap()[0].clone();
        assert!(first.1.ends_with("Bearer k1") && serde_json::from_str::<Value>(&first.2).unwrap() == json!({"input": {"size": "m", "steps": 4, "prompt": "a red kite"}}), "{first:?}");
        let c = generate(&l, &Request { model: "comfyui-image".into(), prompt: "kite".into(), ..Default::default() }, &crate::quiet).unwrap();
        assert!(c.is_file() && log.lock().unwrap().iter().any(|r| r.0 == "/view?filename=a%20b.png&subfolder=&type=output"));
        assert!(!std::fs::read_to_string(d.0.join(".video/generations").join(format!("{}.json", history(&l)[0].id))).unwrap().contains("k1"));
        assert_eq!(history(&l).iter().filter(|g| g.status == "done").count(), 2);
    }
    #[test]
    fn a_template_places_pictures_and_leaves_out_what_is_missing() {
        let pic = |n: &str, f: &str| json!({"type": "image_url", "frame_type": f, "image_url": {"url": n}});
        let body = json!({"*": "$input", "model": "$remote", "frame_images": [pic("$start", "first_frame"), pic("$end", "last_frame")]});
        let input = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(fill(&body, &input(json!({"prompt": "x", "start": "data:a"})), "m"), json!({"prompt": "x", "model": "m", "frame_images": [pic("data:a", "first_frame")]}));
        assert_eq!(fill(&body, &input(json!({"prompt": "$5 off"})), "m"), json!({"prompt": "$5 off", "model": "m"}));
    }
    #[test]
    fn built_in_models_are_complete_and_priced() {
        let r: Registry = serde_json::from_str(include_str!("../../../library/models.json")).unwrap();
        for (k, m) in &r.models {
            assert!(r.providers.contains_key(&m.provider), "{k}");
            // Every picture an OpenRouter model takes has a place in its request.
            if m.provider == "openrouter" { let b = m.call.body.as_ref().unwrap().to_string(); assert!(m.inputs.keys().all(|i| b.contains(&format!("\"${i}\""))), "{k}") }
        }
        let q = |p: Value, max| Request { params: p.as_object().unwrap().clone(), max_cost: Some(max), ..Default::default() };
        let m = &r.models["openrouter-omni"];
        let p = validate("omni", m, &q(json!({"duration": 10}), 0.7)).unwrap();
        assert!((price(m, &p).unwrap() - 0.695).abs() < 1e-9);
        assert!(validate("omni", m, &q(json!({"duration": 10, "resolution": "4K"}), 0.7)).unwrap_err().to_string().contains("above the limit"));
    }
    #[test]
    fn a_paid_job_is_picked_up_again() {
        use std::sync::{Arc, Mutex};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let (b, log) = (base.clone(), seen.clone());
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0);
            r.read_line(&mut first).unwrap();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap() }
                if h.trim().is_empty() { break }
            }
            r.read_exact(&mut vec![0; len]).unwrap();
            let path = first.split(' ').nth(1).unwrap().to_string();
            let n = { let mut g = log.lock().unwrap(); g.push(path.clone()); g.iter().filter(|p| **p == path).count() };
            // The first download breaks, as a lost connection would.
            let (code, ty, out) = match path.as_str() {
                "/make" => (200, "application/json", json!({"poll": format!("{b}/job"), "status": "wait"}).to_string()),
                "/job" => (200, "application/json", json!({"status": "ok", "out": [format!("{b}/file.mp3")]}).to_string()),
                _ if n == 1 => (500, "text/plain", "later".into()),
                _ => (200, "audio/mpeg", "sound".into()),
            };
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        });
        let p: Provider = serde_json::from_value(json!({"kind": "http", "url": base, "submit": "/make", "poll": "/poll", "status": "/status", "done": ["ok"], "result": "/out"})).unwrap();
        let (m, q, d) = (Model::default(), Request::default(), tools::tempdir(&std::env::temp_dir()).unwrap());
        let (mut g, saved) = (Generation::default(), Mutex::new(String::new()));
        let mut go = || http(&p, &m, &q, &Map::new(), &[], &d.0, &mut g, &|g| { *saved.lock().unwrap() = g.poll.clone(); Ok(()) });
        assert!(format!("{:#}", go().unwrap_err()).contains("500"));
        assert!(saved.lock().unwrap().ends_with("/job"), "the job must be on record before we wait for it");
        assert_eq!(std::fs::read(go().unwrap()).unwrap(), b"sound");
        assert_eq!(seen.lock().unwrap().iter().filter(|p| *p == "/make").count(), 1, "the job must not be paid for twice");
    }
    #[test]
    fn schema_import_exposes_settings() {
        let v = json!({"description": "Makes video", "latest_version": {"openapi_schema": {"components": {"schemas": {"ratio": {"type": "string", "enum": ["16:9", "9:16"]}, "Input": {"required": ["prompt", "image"], "properties": {"prompt": {"type": "string"}, "image": {"type": "string", "format": "uri"}, "ratio": {"allOf": [{"$ref": "#/components/schemas/ratio"}], "default": "16:9"}, "seconds": {"type": "integer", "minimum": 2, "maximum": 10}}}}}}}});
        let (n, m) = from_schema("replicate", "a/b", &v).unwrap();
        assert!(n == "b" && m.task == "video" && m.inputs["image"].required && m.params["ratio"].r#enum.len() == 2 && m.params["seconds"].max == Some(10.0) && !m.params.contains_key("prompt"));
    }
}
