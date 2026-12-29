//! Model Context Protocol server over standard input and output.
use crate::actions::{all, find_action, Mode};
use crate::jobs::{Info, Jobs};
use base64::Engine;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Clients often give up after a minute, so longer work continues in the background.
const PATIENCE: u64 = 45;
const GUIDE: &str = "FrameCraft makes videos from an editable project file. A good order of work: search_skills and get_skill for each shot; create_video for a first version from a brief, or new_project and apply_skill to build scene by scene; describe_format before writing layers by hand; edit_project for changes, addressed by id; inspect_frame and storyboard to look at the result; check to measure quality, with fix to repair it; render at the end. Always look at frames before calling a scene finished. Long work returns a job id: call wait_job until it ends. Paths are relative to the workspace folder.";

fn tools() -> Vec<Value> {
    let mut v: Vec<Value> = all().iter().map(|a| json!({"name": a.name, "description": a.about, "inputSchema": a.schema, "annotations": {"readOnlyHint": a.mode == Mode::Read, "destructiveHint": matches!(a.name, "write_project" | "cache"), "openWorldHint": matches!(a.name, "generate" | "direct" | "create_video" | "install")}})).collect();
    let id = json!({"type": "object", "properties": {"id": {"type": "string"}, "seconds": {"type": "number", "description": "Longest time to wait, up to 50."}}, "required": ["id"]});
    v.push(json!({"name": "wait_job", "description": "Wait for background work and return its progress or result.", "inputSchema": id, "annotations": {"readOnlyHint": true}}));
    v.push(json!({"name": "cancel_job", "description": "Stop background work. Finished parts stay cached.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}}));
    v
}
fn text(v: &Value) -> Value {
    // Plain text reads better than escaped JSON.
    match v.as_object().filter(|o| o.len() == 1).and_then(|o| o["text"].as_str().or(None)) { Some(t) => json!({"type": "text", "text": t}), None => json!({"type": "text", "text": v.to_string()}) }
}
fn job(i: Info) -> Value {
    match i.status.as_str() {
        "done" => json!({"content": [text(&i.result)], "structuredContent": i.result}),
        "queued" | "running" => { let v = json!({"job": i.id, "status": i.status, "stage": i.stage, "done": i.done, "total": i.total, "next": "Call wait_job with this id."}); json!({"content": [text(&v)], "structuredContent": v}) }
        _ => json!({"content": [{"type": "text", "text": format!("{}: {}", i.status, i.error)}], "isError": true}),
    }
}

fn call(jobs: &Arc<Jobs>, p: &Value, note: &dyn Fn(&Info)) -> Result<Value, String> {
    let name = p["name"].as_str().ok_or("no tool name")?;
    let args = if p["arguments"].is_null() { json!({}) } else { p["arguments"].clone() };
    let wait = |id: &str, secs: f64| {
        let t = std::time::Instant::now();
        loop {
            let Some(i) = jobs.wait(id, Duration::from_millis(900)) else { return Err(format!("no job \"{id}\"")) };
            if !matches!(i.status.as_str(), "queued" | "running") || t.elapsed().as_secs_f64() > secs { return Ok(job(i)) }
            note(&i);
        }
    };
    match name {
        "wait_job" => return wait(args["id"].as_str().ok_or("give the job id")?, args["seconds"].as_f64().unwrap_or(PATIENCE as f64).clamp(0.0, 50.0)),
        "cancel_job" => return if jobs.cancel(args["id"].as_str().unwrap_or_default()) { Ok(json!({"content": [{"type": "text", "text": "stopping"}]})) } else { Err("no such job".into()) },
        _ => {}
    }
    let a = find_action(name).map_err(|e| e.to_string())?;
    if a.mode == Mode::Job { return wait(&jobs.start(a, args, None).map_err(|e| format!("{e:#}"))?.id, PATIENCE as f64) }
    let o = a.call(&jobs.cx(&vf_media::quiet, &AtomicBool::new(false)), args).map_err(|e| format!("{e:#}"))?;
    let mut c = vec![text(&o.value)];
    for (l, b) in &o.images {
        if o.images.len() > 1 { c.push(json!({"type": "text", "text": l})) }
        c.push(json!({"type": "image", "mimeType": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(b)}));
    }
    let mut r = json!({"content": c});
    if o.value.is_object() { r["structuredContent"] = o.value }
    Ok(r)
}

pub fn handle(jobs: &Arc<Jobs>, m: &Value, send: &(dyn Fn(Value) + Sync)) -> Option<Value> {
    // Messages without an id are notifications and get no answer.
    let id = m.get("id").filter(|i| !i.is_null())?.clone();
    let p = &m["params"];
    let r = match m["method"].as_str().unwrap_or_default() {
        "initialize" => { let v = p["protocolVersion"].as_str().filter(|v| VERSIONS.contains(v)).unwrap_or(VERSIONS[0]); Ok(json!({"protocolVersion": v, "capabilities": {"tools": {}}, "serverInfo": {"name": "framecraft", "title": "FrameCraft", "version": env!("CARGO_PKG_VERSION")}, "instructions": GUIDE})) }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let tok = p["_meta"]["progressToken"].clone();
            let last = Mutex::new(-1f64);
            let note = |i: &Info| if !tok.is_null() {
                let mut l = last.lock().unwrap();
                // Progress must always grow.
                *l = (i.done as f64).max(*l + 0.001);
                send(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": tok, "progress": *l, "total": (i.total as f64).max(*l), "message": i.stage}}));
            };
            Ok(call(jobs, p, &note).unwrap_or_else(|e| json!({"content": [{"type": "text", "text": e}], "isError": true})))
        }
        o => Err(json!({"code": -32601, "message": format!("unknown method {o}")})),
    };
    Some(match r { Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}), Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}) })
}

pub fn serve(jobs: Arc<Jobs>) -> anyhow::Result<()> {
    let send = |v: Value| { let mut o = std::io::stdout().lock(); let _ = writeln!(o, "{v}"); let _ = o.flush(); };
    std::thread::scope(|s| {
        for l in std::io::stdin().lock().lines() {
            let l = l?;
            if l.trim().is_empty() { continue }
            let jobs = &jobs;
            // Each call has its own thread, so a render does not block looking at frames.
            match serde_json::from_str::<Value>(&l) {
                Ok(m) => { s.spawn(move || if let Some(r) = handle(jobs, &m, &send) { send(r) }); }
                Err(e) => send(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}})),
            }
        }
        for i in jobs.list() { if i.finished.is_none() { jobs.cancel(&i.id); } }
        Ok(())
    })
}
