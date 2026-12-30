//! `video`: command line for FrameCraft.
mod actions;
mod connect;
mod export;
mod jobs;
mod mcp;
mod server;
mod worker;

use actions::{Cx, Out, Ready};
use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use serde_json::{json, Map, Value};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use vf_media::Event;

#[derive(Parser)]
#[command(name = "video", version, about = "Make videos from an editable project, by hand, with a model, or both", arg_required_else_help = true)]
struct Cli {
    /// Print results as JSON
    #[arg(long, global = true)]
    json: bool,
    /// Let the project's own scripts and programs run
    #[arg(long, global = true)]
    allow_scripts: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Args, Default)]
struct Look {
    /// Named size from output.variants
    #[arg(long)]
    variant: Option<String>,
    /// Translation from locales/<name>.json
    #[arg(long)]
    locale: Option<String>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create an empty project
    Init { project: String, #[arg(long, default_value = "blank")] template: String, #[arg(long)] title: Option<String>, #[arg(long)] style: Option<String>, #[arg(long)] aspect_ratio: Option<String> },
    /// Create a video project from a brief or a script
    Create {
        /// What the video is about
        prompt: Option<String>,
        /// Text file with the narration, one scene per paragraph
        #[arg(long)] script: Option<PathBuf>,
        #[arg(long)] style: Option<String>,
        /// Seconds
        #[arg(long)] duration: Option<f64>,
        /// 16:9, 9:16, 1:1, 4:5 or WIDTHxHEIGHT
        #[arg(long)] aspect_ratio: Option<String>,
        /// general, explainer, documentary, ad, social, trailer or story
        #[arg(long)] kind: Option<String>,
        #[arg(long)] language: Option<String>,
        #[arg(long)] voice: Option<String>,
        /// Burn captions into the picture
        #[arg(long)] captions: bool,
        /// Folder to create
        #[arg(long, short)] output: Option<String>,
        /// Plan without a language model
        #[arg(long)] offline: bool,
        /// Who writes the film: claude, codex, gemini, openai, openrouter, local or command
        #[arg(long)] with: Option<String>,
        /// Model name for that provider
        #[arg(long)] model: Option<String>,
        /// Spending limit for the language model in US dollars
        #[arg(long)] max_cost: Option<f64>,
        /// Also render the finished film
        #[arg(long)] render: bool,
    },
    /// Find, read, test and write production skills
    #[command(subcommand)]
    Skills(Skills),
    /// Render a quick low-resolution version
    Preview { #[arg(default_value = ".")] project: String, /** Only this scene */ #[arg(long)] scene: Option<String>, /** Write stills instead of a film */ #[arg(long)] stills: Option<usize>, #[command(flatten)] look: Look },
    /// Render the film
    Render {
        #[arg(default_value = ".")] project: String,
        /// mp4, hevc, webm, mov, gif, png or wav
        #[arg(long, short, default_value = "mp4")] format: String,
        #[arg(long, short)] output: Option<String>,
        #[arg(long)] scene: Option<String>,
        #[arg(long)] scale: Option<f32>,
        #[arg(long)] fps: Option<f64>,
        /// Quality: lower is better and larger
        #[arg(long)] crf: Option<u32>,
        /// Multiplier for 3D samples
        #[arg(long)] samples: Option<f32>,
        /// Use a hardware encoder when one works
        #[arg(long)] hardware: bool,
        /// Workers that help, such as http://192.168.1.20:7718
        #[arg(long, value_delimiter = ',')] workers: Vec<String>,
        #[command(flatten)] look: Look,
    },
    /// Measure quality, and repair what can be repaired
    Check { #[arg(default_value = ".")] project: String, #[arg(long)] fix: bool, /** Also check this finished file */ #[arg(long)] file: Option<String>, #[arg(long)] target: Option<f64>, #[command(flatten)] look: Look },
    /// Show one frame and what is on it
    Inspect { #[arg(default_value = ".")] project: String, #[arg(long)] frame: Option<u64>, /** Seconds */ #[arg(long)] time: Option<f64>, #[arg(long)] scene: Option<String>, #[arg(long, default_value_t = 1280)] width: u32, #[arg(long, short, default_value = "frame.png")] output: PathBuf, #[command(flatten)] look: Look },
    /// Write subtitles, stems, a poster, the source archive or a playable page
    Export { /** subtitles, stems, poster, source or page */ what: String, #[arg(default_value = ".")] project: String, /** Folder for the files */ #[arg(long, short)] output: Option<String>, #[arg(long)] time: Option<f64>, #[command(flatten)] look: Look },
    /// Summarise a project
    Outline { #[arg(default_value = ".")] project: String },
    /// Check structure and references without rendering
    Validate { #[arg(default_value = ".")] project: String },
    /// Apply edit operations given as a JSON list, or on standard input
    Edit { project: String, ops: Option<String>, #[arg(long, default_value = "Edit")] label: String },
    /// Ask the language model for a change
    Direct { project: String, message: String, /** Path of the item it is about */ #[arg(long)] focus: Option<String>, /** Who does it: claude, codex, gemini, openai, openrouter, local or command */ #[arg(long)] with: Option<String>, #[arg(long)] model: Option<String> },
    /// List revisions
    History { #[arg(default_value = ".")] project: String },
    /// Return to a revision
    Restore { project: String, revision: usize },
    /// Manage the project's files and their licences
    #[command(subcommand)]
    Assets(Assets),
    /// Take colours and fonts from a DESIGN.md
    Brand { /** The DESIGN.md file */ file: String, #[arg(default_value = ".")] project: String },
    /// List generation models
    Models { #[arg(long)] task: Option<String> },
    /// Generate media with a registered model
    Generate { model: String, prompt: String, #[arg(long, default_value = ".")] project: String, /** Setting as name=value; repeat for more */ #[arg(long = "set")] set: Vec<String>, /** Input as name=asset; repeat for more */ #[arg(long = "input")] input: Vec<String>, /** Add the result as this asset */ #[arg(long)] asset: Option<String>, /** Refuse a higher price, in US dollars */ #[arg(long)] max_cost: Option<f64> },
    /// List built-in styles, motion, voices, music, sounds and more
    Catalog { #[arg(default_value = "")] kind: String, #[arg(default_value = "")] query: String },
    /// Show or clear the render cache
    Cache { #[arg(default_value = ".")] project: String, #[arg(long)] clear: bool },
    /// Show available tools, graphics hardware and models
    Doctor,
    /// Download an optional tool: ffmpeg, speech, web or blender
    Install { tool: String },
    /// Open the visual studio in a browser
    Studio { /** Folder with projects */ #[arg(default_value = ".")] folder: PathBuf, #[arg(long, default_value = "127.0.0.1:7717")] listen: String, #[command(flatten)] serve: Serve },
    /// Run the REST API
    Serve { #[arg(default_value = ".")] folder: PathBuf, #[arg(long, default_value = "127.0.0.1:7717")] listen: String, #[command(flatten)] serve: Serve },
    /// Help another computer render
    Worker { #[arg(long, default_value = "127.0.0.1:7718")] listen: String },
    /// Let an agent app make videos: adds the FrameCraft tools and guide to it
    Connect { /** claude, codex, gemini, opencode, cursor, vscode or other */ #[arg(required = true)] agents: Vec<String>, /** Workspace folder; the agent's own folder when omitted */ #[arg(long)] folder: Option<PathBuf> },
    /// Run the Model Context Protocol server on standard input and output
    Mcp { #[arg(default_value = ".")] folder: PathBuf },
    /// Run any action with JSON arguments; without a name, list them
    Call { action: Option<String>, #[arg(default_value = "{}")] args: String },
}
#[derive(Args)]
struct Serve {
    /// Jobs that may run at once
    #[arg(long, default_value_t = 1)] jobs: usize,
    #[arg(long)] allow_private_webhooks: bool,
    #[arg(long, value_delimiter = ',')] workers: Vec<String>,
}
#[derive(Subcommand)]
enum Skills {
    /// List all skills
    List { #[arg(long)] category: Option<String> },
    /// Find skills for a shot
    Search { query: String, #[arg(long)] category: Option<String> },
    /// Read one skill
    Show { id: String, #[arg(long, default_value = ".")] project: String },
    /// Render the example and check it
    Test { ids: Vec<String>, #[arg(long, default_value = ".")] project: String },
    /// Add a skill's scene to a project
    Apply { id: String, #[arg(default_value = ".")] project: String, #[arg(long = "set")] set: Vec<String>, /** Add the layers to this scene */ #[arg(long)] into: Option<String> },
    /// Start a new skill in the project
    Create { id: String, #[arg(long, default_value = ".")] project: String, #[arg(long, default_value = "")] name: String, #[arg(long, default_value = "motion-graphics")] category: String, /** Start from this scene */ #[arg(long)] scene: Option<String> },
    /// Test a project skill and copy it to your library
    Publish { id: String, #[arg(long, default_value = ".")] project: String },
}
#[derive(Subcommand)]
enum Assets {
    List { #[arg(default_value = ".")] project: String },
    Add { id: String, #[arg(required_unless_present = "sticker")] file: Option<String>, /** A built-in drawing instead of a file; see `video catalog stickers` */ #[arg(long, conflicts_with = "file")] sticker: Option<String>, #[arg(long, default_value = ".")] project: String, #[arg(long, required_unless_present = "sticker")] license: Option<String>, #[arg(long, default_value = "")] source: String, #[arg(long, default_value = "")] author: String, #[arg(long, default_value = "")] alt: String },
    /// Record file hashes so later changes are noticed
    Lock { #[arg(default_value = ".")] project: String },
}

fn pairs(v: &[String]) -> Result<Map<String, Value>> {
    v.iter().map(|s| { let (k, x) = s.split_once('=').with_context(|| format!("write settings as name=value, not \"{s}\""))?; Ok((k.into(), serde_json::from_str(x).unwrap_or(json!(x)))) }).collect()
}
/// Drops empty options so defaults apply.
fn obj(v: Value) -> Value {
    Value::Object(v.as_object().cloned().unwrap_or_default().into_iter().filter(|(_, v)| !v.is_null()).collect())
}
fn with(mut v: Value, k: Look) -> Value {
    v["variant"] = json!(k.variant);
    v["locale"] = json!(k.locale);
    v
}

/// One changing line on a terminal, plain lines elsewhere.
struct Line(Mutex<(String, u64, std::time::Instant)>);
impl Line {
    fn log(&self, e: Event) {
        let mut s = self.0.lock().unwrap();
        let tty = std::io::stderr().is_terminal();
        let mut err = std::io::stderr().lock();
        let clear = if tty { "\r\x1b[K" } else { "" };
        let _ = match e {
            Event::Stage { message } => { s.0 = message.clone(); s.1 = 0; writeln!(err, "{clear}{message}") }
            Event::Warning { message } => writeln!(err, "{clear}warning: {message}"),
            Event::Progress { done, total, .. } => {
                if tty && s.2.elapsed().as_millis() > 100 || done >= total { s.2 = std::time::Instant::now(); if tty { write!(err, "{clear}{done}/{total} {}", s.0).and_then(|_| err.flush()).and_then(|_| if done >= total { writeln!(err) } else { Ok(()) }) } else { Ok(()) } }
                else if !tty && done * 10 / total.max(1) > s.1 { s.1 = done * 10 / total.max(1); writeln!(err, "{}%", s.1 * 10) } else { Ok(()) }
            }
        };
    }
}

fn show(v: &Value, pad: usize, out: &mut String) {
    let p = " ".repeat(pad);
    let flat = |v: &Value| match v { Value::String(s) => s.replace('\n', &format!("\n{p}  ")), Value::Number(n) => n.as_f64().filter(|f| f.fract() != 0.0).map(|f| format!("{}", (f * 100.0).round() / 100.0)).unwrap_or(n.to_string()), v => v.to_string() };
    let small = |v: &Value| match v { Value::Array(a) => a.iter().all(|x| !x.is_object() && !x.is_array()) && v.to_string().len() < 400, Value::Object(_) => false, _ => true };
    let list = |v: &Value| match v { Value::Array(a) => a.iter().map(flat).collect::<Vec<_>>().join(", "), v => flat(v) };
    match v {
        Value::Object(m) => for (k, v) in m.iter().filter(|(_, v)| !v.is_null() && **v != json!("") && **v != json!([]) && **v != json!({})) {
            if small(v) { *out += &format!("{p}{k}: {}\n", list(v)) } else { *out += &format!("{p}{k}:\n"); show(v, pad + 2, out) }
        },
        Value::Array(a) => for v in a { if small(v) { *out += &format!("{p}- {}\n", list(v)) } else { let mut s = String::new(); show(v, pad + 2, &mut s); if s.len() > pad + 2 { s.replace_range(pad..pad + 1, "-"); } *out += &s } },
        v => *out += &format!("{p}{}\n", list(v)),
    }
}
fn issues(v: &Value) -> String {
    v.as_array().into_iter().flatten().map(|i| format!("{} {}{}: {}{}\n", i["severity"].as_str().unwrap_or(""), i["code"].as_str().unwrap_or(""), i["path"].as_str().filter(|p| !p.is_empty()).map(|p| format!(" {p}")).unwrap_or_default(), i["message"].as_str().unwrap_or(""), i["time"].as_f64().map(|t| format!(" (at {t:.1} s)")).unwrap_or_default())).collect()
}
fn print(name: &str, v: &Value) -> String {
    let mut s = String::new();
    match name {
        "search_skills" => for k in v["skills"].as_array().into_iter().flatten() { s += &format!("{:<24}{:<17}{}\n", k["id"].as_str().unwrap_or(""), k["category"].as_str().unwrap_or(""), k["description"].as_str().unwrap_or("")) },
        "get_skill" => s = format!("{}\n\nSettings:\n{}", v["guide"].as_str().unwrap_or(""), { let mut o = String::new(); show(&v["example"]["params"], 2, &mut o); o }),
        "check" => { let r = if v["report"].is_object() { s += &format!("score {} to {}, {}\n", v["before"], v["after"], v["stopped"].as_str().unwrap_or("")); &v["report"] } else { v }; s += &format!("score {}, {} errors, {} warnings\n{}", r["score"], r["errors"], r["warnings"], issues(&r["issues"])) }
        "test_skill" => s = format!("{}: score {}\n{}", v["id"].as_str().unwrap_or(""), v["report"]["score"], issues(&v["report"]["issues"])),
        "validate" => { s = issues(&v["issues"]); if s.is_empty() { s = "valid\n".into() } }
        "render" => s = format!("{}\n{}x{}, {:.1} s, {} frames ({} reused), {:.1} MB, rendered in {:.1} s\n", v["path"].as_str().unwrap_or(""), v["width"], v["height"], v["duration"].as_f64().unwrap_or(0.0), v["frames"], v["cached"], v["bytes"].as_f64().unwrap_or(0.0) / 1e6, v["seconds"].as_f64().unwrap_or(0.0)),
        "export" => for f in v["files"].as_array().into_iter().flatten() { s += &format!("{}\n", f.as_str().unwrap_or("")) },
        _ => show(v, 0, &mut s),
    }
    s
}

fn remotes(urls: Vec<String>) -> Result<Vec<worker::Remote>> {
    if urls.is_empty() { return Ok(vec![]) }
    let token = std::env::var("FRAMECRAFT_WORKER_TOKEN").ok().filter(|t| !t.is_empty()).context("set FRAMECRAFT_WORKER_TOKEN to the token the worker printed")?;
    Ok(urls.into_iter().map(|u| worker::Remote { url: u.trim_end_matches('/').into(), token: token.clone() }).collect())
}
fn secret(var: &str) -> String {
    std::env::var(var).ok().filter(|t| t.len() >= 12).unwrap_or_else(server::token)
}

static CANCEL: AtomicBool = AtomicBool::new(false);

fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    match go(cli) {
        Ok(true) => {}
        Ok(false) => std::process::exit(2),
        Err(e) => { if json { println!("{}", json!({"error": format!("{e:#}")})) } else { eprintln!("error: {e:#}") } std::process::exit(1) }
    }
}

/// Returns false when the work succeeded but found errors in the project.
fn go(cli: Cli) -> Result<bool> {
    let line = Line(Mutex::new((String::new(), 0, std::time::Instant::now())));
    let log = |e| line.log(e);
    let ready = Ready::default();
    let mut workers = vec![];
    let rt = || tokio::runtime::Builder::new_multi_thread().enable_all().build();
    let mut out: Option<PathBuf> = None;
    let mut then_render = false;
    let (name, args) = match cli.cmd {
        Cmd::Init { project, template, title, style, aspect_ratio } => ("new_project", json!({"project": project, "template": template, "title": title, "style": style, "aspectRatio": aspect_ratio})),
        Cmd::Create { prompt, script, style, duration, aspect_ratio, kind, language, voice, captions, output, offline, with, model, max_cost, render } => {
            then_render = render;
            let script = script.map(|p| std::fs::read_to_string(&p).with_context(|| format!("cannot read {}", p.display()))).transpose()?;
            ("create_video", json!({"prompt": prompt, "script": script, "style": style, "duration": duration, "aspectRatio": aspect_ratio, "kind": kind, "language": language, "voice": voice, "captions": captions, "project": output, "ai": !offline, "director": with, "model": model, "maxCost": max_cost}))
        }
        Cmd::Skills(s) => match s {
            Skills::List { category } => ("search_skills", json!({"category": category, "limit": 500, "project": "."})),
            Skills::Search { query, category } => ("search_skills", json!({"query": query, "category": category, "project": "."})),
            Skills::Show { id, project } => ("get_skill", json!({"id": id, "project": project})),
            Skills::Test { ids, project } => {
                if ids.is_empty() { bail!("name at least one skill") }
                let mut ok = true;
                for id in ids {
                    let v = actions::find_action("test_skill")?.call(&Cx { root: None, local: true, allow_exec: cli.allow_scripts, log: &log, cancel: &CANCEL, ready: &ready, workers: &[] }, json!({"id": id, "project": project}))?.value;
                    ok &= v["report"]["errors"] == 0;
                    print!("{}", if cli.json { format!("{v}\n") } else { print("test_skill", &v) });
                }
                return Ok(ok);
            }
            Skills::Apply { id, project, set, into } => ("apply_skill", json!({"project": project, "skill": id, "params": pairs(&set)?, "into": into})),
            Skills::Create { id, project, name, category, scene } => ("create_skill", json!({"project": project, "id": id, "name": name, "category": category, "scene": scene})),
            Skills::Publish { id, project } => ("publish_skill", json!({"project": project, "id": id})),
        },
        Cmd::Preview { project, scene, stills: None, look } => ("render", with(json!({"project": project, "scene": scene, "preview": true}), look)),
        Cmd::Preview { project, scene, stills: Some(n), look } => { out = Some(PathBuf::from(&project).join("renders/stills")); ("storyboard", with(json!({"project": project, "scene": scene, "count": n, "width": 960}), look)) }
        Cmd::Render { project, format, output, scene, scale, fps, crf, samples, hardware, workers: w, look } => { workers = remotes(w)?; ("render", with(json!({"project": project, "format": format, "output": output, "scene": scene, "scale": scale, "fps": fps, "crf": crf, "samples": samples, "hardware": hardware}), look)) }
        Cmd::Check { project, fix, file, target, look } => ("check", with(json!({"project": project, "fix": fix, "file": file, "target": target}), look)),
        Cmd::Inspect { project, frame, time, scene, width, output, look } => { out = Some(output); ("inspect_frame", with(json!({"project": project, "frame": frame, "time": time, "scene": scene, "width": width}), look)) }
        Cmd::Export { what, project, output, time, look } => ("export", with(json!({"project": project, "what": what, "output": output, "time": time}), look)),
        Cmd::Outline { project } => ("outline", json!({"project": project})),
        Cmd::Validate { project } => ("validate", json!({"project": project})),
        Cmd::Edit { project, ops, label } => {
            let t = match ops { Some(o) => o, None => { let mut s = String::new(); std::io::stdin().read_to_string(&mut s)?; s } };
            ("edit_project", json!({"project": project, "ops": serde_json::from_str::<Value>(&t).context("the operations are not valid JSON")?, "label": label}))
        }
        Cmd::Direct { project, message, focus, with, model } => ("direct", json!({"project": project, "message": message, "focus": focus, "director": with, "model": model})),
        Cmd::History { project } => ("history", json!({"project": project})),
        Cmd::Restore { project, revision } => ("restore", json!({"project": project, "revision": revision})),
        Cmd::Assets(a) => match a {
            Assets::List { project } => ("list_assets", json!({"project": project})),
            Assets::Add { id, file, sticker, project, license, source, author, alt } => ("add_asset", json!({"project": project, "id": id, "file": file, "sticker": sticker, "license": license, "source": source, "author": author, "alt": alt})),
            Assets::Lock { project } => ("lock_assets", json!({"project": project})),
        },
        Cmd::Brand { file, project } => ("import_brand", json!({"project": project, "file": file})),
        Cmd::Models { task } => ("list_models", json!({"task": task})),
        Cmd::Generate { model, prompt, project, set, input, asset, max_cost } => ("generate", json!({"project": project, "model": model, "prompt": prompt, "params": pairs(&set)?, "inputs": input.iter().map(|s| s.split_once('=').with_context(|| format!("write inputs as name=asset, not \"{s}\""))).collect::<Result<std::collections::BTreeMap<_, _>>>()?, "asset": asset, "maxCost": max_cost})),
        Cmd::Catalog { kind, query } => ("catalog", json!({"kind": kind, "query": query})),
        Cmd::Cache { project, clear } => ("cache", json!({"project": project, "clear": clear})),
        Cmd::Doctor => ("doctor", json!({})),
        Cmd::Install { tool } => ("install", json!({"tool": tool})),
        Cmd::Call { action: None, .. } => {
            if cli.json { println!("{}", server::openapi()) } else { for a in actions::all() { println!("{:<18}{}", a.name, a.about) } }
            return Ok(true);
        }
        Cmd::Call { action: Some(a), args } => (actions::find_action(&a)?.name, serde_json::from_str(&args).context("the arguments are not valid JSON")?),
        Cmd::Worker { listen } => {
            let t = secret("FRAMECRAFT_WORKER_TOKEN");
            let r = worker::router(t.clone());
            rt()?.block_on(server::listen(r, &listen, |a| say(&format!("worker on http://{a}\nset FRAMECRAFT_WORKER_TOKEN={t} where you render, then: video render --workers http://{a}"))))?;
            return Ok(true);
        }
        Cmd::Connect { agents, folder } => return connect::connect(&agents, folder.as_deref()).map(|_| true),
        Cmd::Mcp { folder } => {
            let j = jobs::Jobs::new(folder.canonicalize().map(vf_core::project::plain)?, true, cli.allow_scripts, vec![], server::token(), false, 1);
            mcp::serve(j)?;
            return Ok(true);
        }
        Cmd::Studio { folder, listen, serve } => return host(folder, &listen, serve, cli.allow_scripts, true, rt()?),
        Cmd::Serve { folder, listen, serve } => return host(folder, &listen, serve, cli.allow_scripts, false, rt()?),
    };
    // The first interrupt stops cleanly and keeps finished chunks; the second one quits.
    let r = rt()?;
    r.spawn(async { loop { if tokio::signal::ctrl_c().await.is_err() { return } if CANCEL.swap(true, Ordering::Relaxed) { std::process::exit(130) } eprintln!("\nstopping; press again to quit at once") } });
    let cx = Cx { root: None, local: true, allow_exec: cli.allow_scripts, log: &log, cancel: &CANCEL, ready: &ready, workers: &workers };
    let Out { mut value, images } = actions::find_action(name)?.call(&cx, obj(args))?;
    if let Some(o) = out {
        if name == "storyboard" {
            std::fs::create_dir_all(&o)?;
            let files: Vec<PathBuf> = images.iter().enumerate().map(|(i, (_, b))| { let f = o.join(format!("{:02}.png", i + 1)); std::fs::write(&f, b).map(|_| f) }).collect::<std::io::Result<_>>()?;
            value["files"] = json!(files);
        } else if let Some((_, b)) = images.first() { std::fs::write(&o, b)?; value["file"] = json!(o) }
    }
    if then_render {
        let p = value["folder"].clone();
        value["render"] = actions::find_action("render")?.call(&cx, json!({"project": p}))?.value;
    }
    let bad = match name { "check" => value["errors"].as_u64().or(value["report"]["errors"].as_u64()).unwrap_or(0) > 0, "validate" => value["ok"] == false, _ => false };
    let text = if cli.json { format!("{value}\n") } else { print(name, &value) };
    // A closed pipe, as with `| head`, is not a failure.
    let _ = std::io::stdout().write_all(text.as_bytes());
    Ok(!bad)
}

/// Prints for a program that keeps running. Whoever started it may have stopped reading, which must not end it.
fn say(s: &str) {
    let _ = writeln!(std::io::stdout(), "{s}");
}

fn host(folder: PathBuf, listen: &str, s: Serve, scripts: bool, studio: bool, rt: tokio::runtime::Runtime) -> Result<bool> {
    let root = folder.canonicalize().map(vf_core::project::plain).with_context(|| format!("no folder {}", folder.display()))?;
    let token = secret("FRAMECRAFT_TOKEN");
    let j = jobs::Jobs::new(root, false, scripts, remotes(s.workers)?, token.clone(), s.allow_private_webhooks, s.jobs);
    let jobs = j.clone();
    let r = server::router(j, token.clone());
    rt.block_on(server::listen(r, listen, |a| {
        if !a.ip().is_loopback() { eprintln!("reachable from other computers; use a TLS proxy in front when the network is not yours") }
        say(&if studio { format!("http://{a}/?token={token}") } else { format!("API on http://{a}\ntoken {token}") })
    }))?;
    for i in jobs.list() { jobs.cancel(&i.id); }
    Ok(true)
}
