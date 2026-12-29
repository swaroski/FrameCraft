//! Rendering on several computers. A worker receives the project once and returns finished chunks.
use crate::actions::{Cx, Ready};
use crate::{export, server};
use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as P, State as S};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use vf_core::Loaded;
use vf_media::ffmpeg::Format;
use vf_media::render::{build_id, Helper, Options, Production};
use vf_media::{stage, tools, warn, Log};

#[derive(Clone)]
pub struct Remote {
    pub url: String,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
struct Ask {
    options: Options,
    format: String,
    index: usize,
    key: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(5))).timeout_global(Some(Duration::from_secs(1800))).max_redirects(0).http_status_as_error(false).build().into()
}

/// Connects to the workers that can help with this render. A worker that cannot is skipped with a warning.
pub fn helpers(remotes: &[Remote], l: &Loaded, o: &Options, f: Format, p: &Production, log: Log) -> Result<Vec<Helper>> {
    if remotes.is_empty() || matches!(f, Format::Png | Format::Wav) { return Ok(vec![]) }
    let pack = export::archive(l, true)?;
    let id = vf_core::hash(&[&pack]);
    let keys: Arc<Vec<String>> = Arc::new(p.chunks(f).into_iter().map(|c| c.key).collect());
    let name = serde_json::to_value(f)?.as_str().unwrap_or("mp4").to_string();
    let mut out: Vec<Helper> = vec![];
    for r in remotes {
        let a = agent();
        let auth = format!("Bearer {}", r.token);
        let ready = (|| -> Result<()> {
            let mut x = a.get(format!("{}/worker/info", r.url)).header("Authorization", &auth).call()?;
            if x.status() != 200 { bail!("answered {}", x.status()) }
            let v: Value = x.body_mut().read_json()?;
            if v["build"] != build_id() { bail!("runs a different build of FrameCraft, so its frames could differ") }
            if a.get(format!("{}/worker/project/{id}", r.url)).header("Authorization", &auth).call()?.status() != 200 {
                stage(log, format!("sending the project to {}", r.url));
                let mut s = a.put(format!("{}/worker/project/{id}", r.url)).header("Authorization", &auth).send(&pack[..])?;
                if s.status() != 200 { bail!("did not accept the project: {}", s.body_mut().read_to_string().unwrap_or_default()) }
            }
            Ok(())
        })();
        if let Err(e) = ready { warn(log, format!("worker {}: {e:#}", r.url)); continue }
        let (url, o, keys, name) = (format!("{}/worker/render/{id}", r.url), Options { allow_exec: false, ..o.clone() }, keys.clone(), name.clone());
        out.push(Box::new(move |i| {
            let mut x = a.post(&url).header("Authorization", &auth).send_json(Ask { options: o.clone(), format: name.clone(), index: i, key: keys[i].clone() })?;
            if x.status() != 200 { bail!("{}", x.body_mut().read_to_string().unwrap_or_default().chars().take(300).collect::<String>()) }
            Ok(x.body_mut().with_config().limit(1 << 30).read_to_vec()?)
        }));
    }
    if !out.is_empty() { stage(log, format!("{} worker{} helping", out.len(), if out.len() == 1 { "" } else { "s" })) }
    Ok(out)
}

struct Worker {
    dir: PathBuf,
    ready: Ready,
    /// One chunk at a time: each already uses every core.
    turn: tokio::sync::Mutex<()>,
}
type Fail = (StatusCode, String);
fn fail(e: anyhow::Error) -> Fail {
    (StatusCode::BAD_REQUEST, format!("{e:#}"))
}
fn folder(w: &Worker, id: &str) -> Result<PathBuf, Fail> {
    if id.len() != 24 || !id.chars().all(|c| c.is_ascii_hexdigit()) { return Err((StatusCode::BAD_REQUEST, "bad project id".into())) }
    Ok(w.dir.join(id))
}

pub fn router(token: String) -> Router {
    let w = Arc::new(Worker { dir: tools::home().join("worker"), ready: Ready::default(), turn: Default::default() });
    let auth = axum::middleware::from_fn(move |r: axum::extract::Request, n: axum::middleware::Next| {
        let ok = server::bearer(r.headers()).is_some_and(|t| server::same(t, &token));
        async move { if ok { n.run(r).await } else { axum::response::IntoResponse::into_response(StatusCode::UNAUTHORIZED) } }
    });
    Router::new()
        .route("/worker/info", get(|| async { Json(json!({"build": build_id(), "cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)})) }))
        .route("/worker/project/{id}", get(|S(w): S<Arc<Worker>>, P(id): P<String>| async move { Ok::<_, Fail>(if folder(&w, &id)?.is_dir() { StatusCode::OK } else { StatusCode::NOT_FOUND }) }))
        .route("/worker/project/{id}", put(receive))
        .route("/worker/render/{id}", post(chunk))
        .layer(DefaultBodyLimit::max(2 << 30))
        .layer(auth)
        .with_state(w)
}
async fn receive(S(w): S<Arc<Worker>>, P(id): P<String>, body: Bytes) -> Result<StatusCode, Fail> {
    let to = folder(&w, &id)?;
    tokio::task::spawn_blocking(move || -> Result<()> {
        if vf_core::hash(&[&body]) != id { bail!("the archive does not match its id") }
        if to.is_dir() { return Ok(()) }
        std::fs::create_dir_all(&w.dir)?;
        let t = tools::tempdir(&w.dir)?;
        let d = t.0.join("p");
        std::fs::create_dir_all(&d)?;
        export::unpack(&body, &d)?;
        std::fs::rename(&d, &to)?;
        // Keep the eight latest projects.
        let mut old: Vec<_> = std::fs::read_dir(&w.dir)?.flatten().filter(|e| e.file_name().len() == 24 && e.path().join(vf_core::project::FILE).is_file()).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        old.sort();
        for (_, p) in old.iter().rev().skip(8) { let _ = std::fs::remove_dir_all(p); }
        Ok(())
    }).await.map_err(|e| fail(e.into()))?.map_err(fail)?;
    Ok(StatusCode::OK)
}
async fn chunk(S(w): S<Arc<Worker>>, P(id): P<String>, Json(q): Json<Ask>) -> Result<Vec<u8>, Fail> {
    let dir = folder(&w, &id)?;
    let _turn = w.turn.lock().await;
    let w = w.clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let f = Format::parse(&q.format)?;
        let cancel = AtomicBool::new(false);
        let cx = Cx { root: None, local: false, allow_exec: false, log: &vf_media::quiet, cancel: &cancel, ready: &w.ready, workers: &[] };
        // Settings are part of the chunk key, so they must match the sender's exactly.
        // Script results travel with the project, so scripts never need to run here.
        let p = cx.ready(&Loaded::open(&dir)?, &Options { allow_exec: false, ..q.options })?;
        let chunks = p.chunks(f);
        let c = chunks.get(q.index).context("no such chunk")?;
        if c.key != q.key { bail!("this computer would draw the chunk differently") }
        eprintln!("chunk {} of {} for {}", q.index + 1, chunks.len(), &id[..8]);
        Ok(std::fs::read(p.render_chunk(c, f, &|_| {}, &cancel)?)?)
    }).await.map_err(|e| fail(e.into()))?.map_err(fail)
}
