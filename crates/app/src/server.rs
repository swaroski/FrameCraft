//! REST API and the studio web app.
use crate::actions::{all, find_action, stamp, store, Mode};
use crate::jobs::{now, Jobs};
use anyhow::{Context, Result};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as P, Query, Request, State as S};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine;
use include_dir::{include_dir, Dir};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

static STUDIO: Dir = include_dir!("$CARGO_MANIFEST_DIR/studio");

pub fn bearer(h: &HeaderMap) -> Option<&str> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}
/// Compares secrets without revealing where they differ.
pub fn same(a: &str, b: &str) -> bool {
    blake3::hash(a.as_bytes()) == blake3::hash(b.as_bytes())
}
pub fn token() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("the system has no random source");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

struct Fail(StatusCode, String);
impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        Fail(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}
type Res<T> = Result<T, Fail>;

async fn work<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Res<T> {
    match tokio::task::spawn_blocking(f).await { Ok(r) => Ok(r?), Err(_) => Err(Fail(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())) }
}

#[derive(Clone)]
struct App {
    jobs: Arc<Jobs>,
    token: Arc<str>,
    frames: Arc<tokio::sync::Semaphore>,
}

async fn guard(S(app): S<App>, r: Request, next: Next) -> Response {
    let path = r.uri().path().to_string();
    if path == "/health" { return next.run(r).await }
    let h = r.headers();
    let cookie = h.get_all(header::COOKIE).iter().filter_map(|c| c.to_str().ok()).flat_map(|c| c.split(';')).find_map(|c| c.trim().strip_prefix("framecraft="));
    let by_cookie = cookie.is_some_and(|c| same(c, &app.token));
    let ok = bearer(h).is_some_and(|t| same(t, &app.token)) || by_cookie && (matches!(*r.method(), Method::GET | Method::HEAD)
        // Another page cannot add this header without permission, so it cannot use the cookie to make changes.
        || h.contains_key("x-framecraft"));
    if path == "/" {
        let given = r.uri().query().unwrap_or_default().split('&').find_map(|q| q.strip_prefix("token="));
        if given.is_some_and(|t| same(t, &app.token)) {
            // The token moves to a cookie so it does not stay in the address bar.
            return ([(header::SET_COOKIE, format!("framecraft={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000", app.token)), (header::LOCATION, "/".into())], StatusCode::SEE_OTHER).into_response();
        }
        if !ok { return (StatusCode::UNAUTHORIZED, "Open the studio with the address printed by `video studio`. It contains your access token.").into_response() }
    }
    if !ok { return Fail(StatusCode::UNAUTHORIZED, "missing or wrong token".into()).into_response() }
    let mut out = next.run(r).await;
    let h = out.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // Files inside a project are not trusted to act as the studio.
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(if path.starts_with("/files/") { "sandbox" } else { "default-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'" }));
    if !h.contains_key(header::CACHE_CONTROL) { h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store")); }
    out
}

#[derive(Deserialize)]
struct RunQ { webhook: Option<String>, wait: Option<f64> }
async fn run(S(app): S<App>, P(name): P<String>, Query(q): Query<RunQ>, Json(args): Json<Value>) -> Res<Response> {
    let a = find_action(&name).map_err(|e| Fail(StatusCode::NOT_FOUND, e.to_string()))?;
    if a.mode == Mode::Job {
        let j = app.jobs.clone();
        let i = work(move || { let i = j.start(a, args, q.webhook)?; Ok(match q.wait { Some(s) => j.wait(&i.id, Duration::from_secs_f64(s.clamp(0.0, 300.0))).unwrap_or(i), None => i }) }).await?;
        return Ok((if i.finished.is_some() { StatusCode::OK } else { StatusCode::ACCEPTED }, [(header::LOCATION, format!("/api/jobs/{}", i.id))], Json(i)).into_response());
    }
    let o = work(move || a.call(&app.jobs.cx(&vf_media::quiet, &AtomicBool::new(false)), args)).await?;
    let mut v = o.value;
    if !o.images.is_empty() { v["images"] = o.images.iter().map(|(l, b)| json!({"label": l, "png": base64::engine::general_purpose::STANDARD.encode(b)})).collect::<Vec<_>>().into() }
    Ok(Json(v).into_response())
}

/// One frame as an image, for the studio and simple integrations.
async fn frame(S(app): S<App>, Query(q): Query<std::collections::BTreeMap<String, String>>) -> Res<Response> {
    let _p = app.frames.clone().acquire_owned().await.map_err(|e| Fail(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))?;
    let args: serde_json::Map<String, Value> = q.into_iter().map(|(k, v)| { let x = if matches!(k.as_str(), "project" | "scene" | "variant" | "locale") { json!(v) } else { serde_json::from_str(&v).unwrap_or(json!(v)) }; (k, x) }).collect();
    let o = work(move || find_action("inspect_frame")?.call(&app.jobs.cx(&vf_media::quiet, &AtomicBool::new(false)), args.into())).await?;
    let info = base64::engine::general_purpose::STANDARD.encode(o.value.to_string());
    let png = o.images.into_iter().next().context("no picture").map_err(Fail::from)?.1;
    let mut r = ([(header::CONTENT_TYPE, "image/png")], png).into_response();
    // Lets the studio place selection boxes without a second request.
    if info.len() < 48_000 { if let Ok(v) = HeaderValue::from_str(&info) { r.headers_mut().insert("x-frame", v); } }
    Ok(r)
}

/// Cheap to ask often: tells an editor whether the file or any job changed.
async fn watch(S(app): S<App>, Query(q): Query<std::collections::BTreeMap<String, String>>) -> Res<Json<Value>> {
    let p = q.get("project").cloned().unwrap_or_default();
    work(move || {
        let cx = app.jobs.cx(&vf_media::quiet, &NEVER);
        let s = if p.is_empty() { None } else { cx.open(&p).ok().map(|l| stamp(&l.raw)) };
        let mut j = app.jobs.list();
        j.reverse();
        j.truncate(40);
        Ok(Json(json!({"stamp": s, "jobs": j})))
    }).await
}
static NEVER: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize)]
struct Up { project: String, name: String }
async fn upload(S(app): S<App>, Query(q): Query<Up>, body: Bytes) -> Res<Json<Value>> {
    work(move || { let l = app.jobs.cx(&vf_media::quiet, &NEVER).open(&q.project)?; Ok(Json(json!({"src": store(&l, &q.name, &body)?}))) }).await
}

async fn files(S(app): S<App>, P(path): P<String>, r: Request) -> Res<Response> {
    let f = vf_core::project::safe_join(&app.jobs.root, &path)?;
    // Settings and credentials live in hidden files. Only the studio's own previews are an exception.
    if path.split('/').any(|p| p.starts_with('.')) { return Err(Fail(StatusCode::NOT_FOUND, "not found".into())) }
    match tower_http::services::ServeFile::new(f).oneshot(r).await { Ok(r) => Ok(r.map(Body::new).into_response()), Err(e) => match e {} }
}

async fn studio(P(name): P<String>) -> Response {
    match STUDIO.get_file(&name) { Some(f) => ([(header::CONTENT_TYPE, vf_media::web::mime(&name)), (header::CACHE_CONTROL, "no-cache")], f.contents()).into_response(), None => StatusCode::NOT_FOUND.into_response() }
}
/// Bundled fonts by position in the renderer's list.
async fn font(P(n): P<usize>) -> Response {
    match vf_render::text::FONTS.get(n) { Some((_, b)) => ([(header::CONTENT_TYPE, "font/ttf"), (header::CACHE_CONTROL, "max-age=86400")], *b).into_response(), None => StatusCode::NOT_FOUND.into_response() }
}

pub fn openapi() -> Value {
    let paths: serde_json::Map<String, Value> = all().iter().filter(|a| !a.local).map(|a| {
        let ok = if a.mode == Mode::Job { json!({"202": {"description": "Started. Poll /api/jobs/{id} or give a webhook."}, "400": {"description": "Refused"}}) } else { json!({"200": {"description": "Result"}, "400": {"description": "Refused"}}) };
        let q = if a.mode == Mode::Job { json!([{"name": "webhook", "in": "query", "schema": {"type": "string"}, "description": "Receives the finished job, signed in X-FrameCraft-Signature."}, {"name": "wait", "in": "query", "schema": {"type": "number"}, "description": "Seconds to wait for the result."}]) } else { json!([]) };
        (format!("/api/run/{}", a.name), json!({"post": {"operationId": a.name, "summary": a.about, "parameters": q, "requestBody": {"required": true, "content": {"application/json": {"schema": a.schema}}}, "responses": ok}}))
    }).collect();
    json!({"openapi": "3.1.0", "info": {"title": "FrameCraft", "version": env!("CARGO_PKG_VERSION")}, "components": {"securitySchemes": {"token": {"type": "http", "scheme": "bearer"}}}, "security": [{"token": []}], "paths": paths})
}

async fn metrics(S(app): S<App>) -> String {
    let l = app.jobs.list();
    let mut out = String::from("# TYPE framecraft_jobs gauge\n");
    for s in ["queued", "running", "done", "failed", "cancelled", "interrupted"] { out += &format!("framecraft_jobs{{status=\"{s}\"}} {}\n", l.iter().filter(|i| i.status == s).count()) }
    let sum = |k: &str| l.iter().filter(|i| i.action == "render").filter_map(|i| i.result[k].as_f64()).sum::<f64>();
    out += &format!("# TYPE framecraft_render_frames gauge\nframecraft_render_frames {}\n# TYPE framecraft_render_cached_frames gauge\nframecraft_render_cached_frames {}\n# TYPE framecraft_render_seconds gauge\nframecraft_render_seconds {}\n", sum("frames"), sum("cached"), sum("seconds"));
    out
}

pub fn router(jobs: Arc<Jobs>, token: String) -> Router {
    let app = App { jobs, token: token.into(), frames: Arc::new(tokio::sync::Semaphore::new(2)) };
    Router::new()
        .route("/", get(|| studio(P("index.html".into()))))
        .route("/studio/{*file}", get(studio))
        .route("/fonts/{n}", get(font))
        .route("/health", get(|| async { Json(json!({"ok": true, "time": now()})) }))
        .route("/metrics", get(metrics))
        .route("/api/openapi.json", get(|| async { Json(openapi()) }))
        .route("/api/actions", get(|| async { Json(all().iter().filter(|a| !a.local).map(|a| json!({"name": a.name, "about": a.about, "job": a.mode == Mode::Job, "schema": a.schema})).collect::<Vec<_>>()) }))
        .route("/api/run/{action}", post(run).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/api/jobs", get(|S(a): S<App>| async move { Json(a.jobs.list()) }))
        .route("/api/jobs/{id}", get(|S(a): S<App>, P(id): P<String>| async move { a.jobs.get(&id).map(Json).ok_or(Fail(StatusCode::NOT_FOUND, "no such job".into())) }).delete(|S(a): S<App>, P(id): P<String>| async move { if a.jobs.cancel(&id) { StatusCode::ACCEPTED } else { StatusCode::NOT_FOUND } }))
        .route("/api/frame", get(frame))
        .route("/api/watch", get(watch))
        .route("/api/upload", put(upload).layer(DefaultBodyLimit::max(1 << 30)))
        .route("/files/{*path}", get(files))
        .layer(axum::middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

pub async fn listen(r: Router, addr: &str, ready: impl FnOnce(std::net::SocketAddr)) -> Result<()> {
    let l = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))?;
    ready(l.local_addr()?);
    axum::serve(l, r).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
