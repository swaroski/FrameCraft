//! Drives the built program from outside: command line, REST API, MCP and a render worker.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_video");
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}
fn folder(n: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("framecraft-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn video(dir: &PathBuf, args: &[&str]) -> (bool, Value) {
    let o = Command::new(BIN).arg("--json").args(args).current_dir(dir).output().unwrap();
    (o.status.success(), serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
}
fn project(dir: &PathBuf) {
    assert!(video(dir, &["init", "p", "--style", "midnight"]).0);
    let ops = json!([{"op": "set", "path": "output", "value": {"width": 320, "height": 180, "fps": 24}}, {"op": "set", "path": "scenes", "value": []}, {"op": "insert", "path": "scenes", "value": {"id": "a", "duration": 1, "layers": [{"id": "t", "type": "text", "text": "Hello there", "size": 40, "in": {"preset": "fade"}}]}}]);
    let (ok, v) = video(dir, &["edit", "p", &ops.to_string()]);
    assert!(ok, "{v}");
}
fn api() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).build().into()
}
fn start(args: &[&str], dir: &PathBuf, var: &str) -> (Kill, String) {
    let mut c = Command::new(BIN).args(args).current_dir(dir).env(var, "a-long-test-token").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut l = String::new();
    BufReader::new(c.stdout.take().unwrap()).read_line(&mut l).unwrap();
    let url = l.split_whitespace().last().unwrap().to_string();
    (Kill(c), url)
}

#[test]
fn edits_are_checked_and_reversible() {
    let d = folder("cli");
    project(&d);
    let (ok, v) = video(&d, &["edit", "p", r#"[{"op":"set","path":"scenes.a.layers.t.size","value":60},{"op":"set","path":"scenes.nope.duration","value":2}]"#]);
    assert!(!ok && v["error"].as_str().unwrap().contains("nope"), "{v}");
    assert_eq!(video(&d, &["call", "get_project", r#"{"project":"p","path":"scenes.a.layers.t.size"}"#]).1["content"], 40, "one bad edit must undo the others");
    let (_, v) = video(&d, &["call", "get_project", r#"{"project":"p","pth":"x"}"#]);
    assert!(v["error"].as_str().unwrap().contains("did you mean \"path\""), "{v}");
    assert!(video(&d, &["restore", "p", "1"]).0);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_brand_file_and_a_sticker_reach_the_project() {
    let d = folder("brand");
    project(&d);
    std::fs::write(d.join("DESIGN.md"), "---\ncolors:\n  primary: \"#ff0055\"\n  background: \"#101010\"\n  text: \"#fafafa\"\ntypography:\n  body:\n    fontFamily: No Such Face, Inter\n---\n").unwrap();
    let (ok, v) = video(&d, &["brand", "DESIGN.md", "p"]);
    assert!(ok && v["notes"][0].as_str().unwrap().contains("No Such Face"), "{v}");
    let (ok, v) = video(&d, &["assets", "add", "cup", "--sticker", "coffee-mug", "--project", "p"]);
    assert!(ok && v["src"] == "assets/coffee-mug.svg", "{v}");
    let raw = video(&d, &["call", "get_project", r#"{"project":"p"}"#]).1["content"].clone();
    assert_eq!((&raw["brand"]["colors"]["bg"], &raw["brand"]["fonts"]["body"], &raw["assets"]["cup"]["license"]), (&json!("#101010"), &json!("Inter"), &json!("Apache-2.0")));
    assert!(!video(&d, &["assets", "add", "x", "--sticker", "nope", "--project", "p"]).0);
    std::fs::remove_dir_all(d).unwrap();
}

#[cfg(unix)]
#[test]
fn a_model_proposes_and_leaves_locked_items_alone() {
    let d = folder("propose");
    project(&d);
    assert!(video(&d, &["edit", "p", r#"[{"op":"insert","path":"scenes.a.layers","value":{"id":"keep","type":"text","text":"Mine","y":40,"locked":true}}]"#]).0);
    std::fs::create_dir_all(d.join(".config/framecraft")).unwrap();
    std::fs::write(d.join("model.sh"), r##"cat >/dev/null; echo '{"note":"Bigger.","edits":[{"op":"set","path":"scenes.a.layers.t.size","value":"70"},{"op":"set","path":"scenes.a.layers.keep.text","value":"\"Theirs\""}]}'"##).unwrap();
    std::fs::write(d.join(".config/framecraft/agent.json"), json!({"provider": "command", "command": ["/bin/sh", d.join("model.sh")]}).to_string()).unwrap();
    let ask = |more: Value| { let mut a = json!({"project": "p", "message": "bigger"}); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); let o = Command::new(BIN).args(["--json", "call", "direct", &a.to_string()]).current_dir(&d).env("HOME", &d).env_remove("XDG_CONFIG_HOME").env_remove("FRAMECRAFT_MODELS").output().unwrap(); serde_json::from_slice::<Value>(&o.stdout).unwrap() };
    let layers = || video(&d, &["call", "get_project", r#"{"project":"p","path":"scenes.a.layers"}"#]).1["content"].clone();
    let before = layers();
    let v = ask(json!({"propose": true}));
    assert_eq!((v["ops"].as_array().unwrap().len(), layers()), (1, before), "a proposal must not be saved: {v}");
    assert!(v["note"]["rejected"][0].as_str().unwrap().contains("locked"), "{v}");
    let look = |ops: &Value| video(&d, &["call", "inspect_frame", &json!({"project": "p", "time": 0.8, "ops": ops}).to_string()]).1["layers"][0]["size"].as_f64().unwrap();
    assert!(look(&v["ops"]) > look(&json!([])) && layers()[0]["size"] == 40);
    ask(json!({}));
    assert_eq!((&layers()[0]["size"], &layers()[1]["text"]), (&json!(70), &json!("Mine")));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_frame_of_the_film_can_start_a_generated_picture() {
    let d = folder("film-input");
    project(&d);
    let (ok, v) = video(&d, &["generate", "upscale", "", "--project", "p", "--input", "source=film@0.5", "--asset", "big"]);
    assert!(ok, "{v}");
    let (_, v) = video(&d, &["call", "list_assets", r#"{"project":"p"}"#]);
    assert!(v.to_string().contains("big"), "{v}");
    let (ok, v) = video(&d, &["generate", "upscale", "", "--project", "p", "--input", "source=film@soon"]);
    assert!(!ok && v.to_string().contains("time in seconds"), "{v}");
    let _ = std::fs::remove_dir_all(d);
}
#[test]
fn rest_api_runs_jobs_and_keeps_strangers_out() {
    let d = folder("rest");
    project(&d);
    let (k, url) = start(&["serve", ".", "--listen", "127.0.0.1:0"], &d, "FRAMECRAFT_TOKEN");
    let a = api();
    let post = |name: &str, q: &str, v: Value| { let mut r = a.post(format!("{url}/api/run/{name}{q}")).header("Authorization", "Bearer a-long-test-token").send_json(v).unwrap(); (r.status().as_u16(), r.body_mut().read_json::<Value>().unwrap()) };
    assert_eq!(a.get(format!("{url}/api/jobs")).call().unwrap().status(), 401);
    // A cookie alone may read but not change anything, because other pages could make the browser send it.
    let c = "framecraft=a-long-test-token";
    assert_eq!(a.get(format!("{url}/api/jobs")).header("Cookie", c).call().unwrap().status(), 200);
    assert_eq!(a.post(format!("{url}/api/run/doctor")).header("Cookie", c).send_json(json!({})).unwrap().status(), 401);
    for p in ["../", "/etc", "p/../../x"] { assert_eq!(post("get_project", "", json!({"project": p})).0, 400, "{p}"); }
    assert_eq!(post("install", "", json!({"tool": "ffmpeg"})).0, 400);
    assert_eq!(post("add_asset", "", json!({"project": "p", "id": "x", "file": "/etc/hostname", "license": "x"})).0, 400);
    assert_eq!(post("render", "?webhook=http://127.0.0.1:1/", json!({"project": "p"})).0, 400);
    assert_eq!(a.get(format!("{url}/files/p/.video/history/index.json")).header("Cookie", c).call().unwrap().status(), 404);
    let (s, v) = post("render", "?wait=50", json!({"project": "p", "output": "renders/x.mp4"}));
    assert_eq!((s, v["status"].as_str().unwrap()), (200, "done"), "{v}");
    let mut r = a.get(format!("{url}/files/p/renders/x.mp4")).header("Cookie", c).header("Range", "bytes=4-7").call().unwrap();
    assert_eq!((r.status().as_u16(), r.body_mut().read_to_string().unwrap().as_str()), (206, "ftyp"));
    assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("sandbox"));
    let r = a.get(format!("{url}/api/frame?project=p&time=0.6&width=160")).header("Cookie", c).call().unwrap();
    assert_eq!(r.headers()["content-type"], "image/png");
    // An editor with an old copy must not overwrite newer work.
    let g = post("get_project", "", json!({"project": "p"})).1;
    assert_eq!(post("edit_project", "", json!({"project": "p", "ops": [{"op": "set", "path": "title", "value": "New"}]})).0, 200);
    assert_eq!(post("write_project", "", json!({"project": "p", "content": g["content"], "base": g["stamp"]})).0, 400);
    // Windows keeps a folder while a program runs in it.
    drop(k);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn mcp_serves_tools_and_pictures() {
    let d = folder("mcp");
    project(&d);
    let mut c = Kill(Command::new(BIN).arg("mcp").current_dir(&d).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let mut i = c.0.stdin.take().unwrap();
    let mut o = BufReader::new(c.0.stdout.take().unwrap()).lines();
    let mut n = 0;
    let mut call = |method: &str, params: Value| -> Value {
        n += 1;
        writeln!(i, "{}", json!({"jsonrpc": "2.0", "id": n, "method": method, "params": params})).unwrap();
        loop { let v: Value = serde_json::from_str(&o.next().unwrap().unwrap()).unwrap(); if v["id"] == n { return v } }
    };
    assert_eq!(call("initialize", json!({"protocolVersion": "2025-06-18"}))["result"]["protocolVersion"], "2025-06-18");
    let t = call("tools/list", json!({}));
    assert!(t["result"]["tools"].as_array().unwrap().iter().all(|t| t["inputSchema"]["type"] == "object"), "every tool needs an object schema");
    let r = call("tools/call", json!({"name": "list_projects", "arguments": {}}));
    assert_eq!(r["result"]["structuredContent"]["projects"][0]["project"], "p", "{r}");
    let r = call("tools/call", json!({"name": "inspect_frame", "arguments": {"project": "p", "time": 0.7}}));
    assert_eq!(r["result"]["content"][1]["mimeType"], "image/png");
    assert_eq!(r["result"]["structuredContent"]["layers"][0]["path"], "scenes.a.layers.t");
    let r = call("tools/call", json!({"name": "render", "arguments": {"project": "p"}, "_meta": {"progressToken": 7}}));
    assert_eq!(r["result"]["structuredContent"]["frames"], 24, "{r}");
    assert_eq!(call("tools/call", json!({"name": "get_project", "arguments": {"project": "../x"}}))["result"]["isError"], true);
    assert_eq!(call("nonsense", json!({}))["error"]["code"], -32601);
    // Agents may not touch what a person locked, by any route.
    assert!(video(&d, &["edit", "p", r#"[{"op":"set","path":"scenes.a.layers.t.locked","value":true}]"#]).0);
    let content = json!({"version": 2, "title": "x", "scenes": [{"id": "z", "duration": 1}]});
    for (name, args) in [("edit_project", json!({"ops": [{"op": "set", "path": "scenes.a.layers.t.locked", "value": false}]})), ("write_project", json!({"content": content})), ("restore", json!({"revision": 1}))] {
        let mut a = args; a["project"] = "p".into();
        let r = call("tools/call", json!({"name": name, "arguments": a}));
        assert!(r["result"]["isError"] == true && r["result"]["content"][0]["text"].as_str().unwrap().contains("is locked"), "{name}: {r}");
    }
    assert!(video(&d, &["edit", "p", r#"[{"op":"remove","path":"scenes.a.layers.t.locked"}]"#]).0, "a person can unlock it");
    // Windows keeps a folder while a program runs in it.
    drop(c);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_worker_renders_the_same_film() {
    let d = folder("worker");
    project(&d);
    video(&d, &["edit", "p", r#"[{"op":"set","path":"scenes.a.duration","value":20}]"#]);
    let (k, url) = start(&["worker", "--listen", "127.0.0.1:0"], &d, "FRAMECRAFT_WORKER_TOKEN");
    let run = |token: &str| { let o = Command::new(BIN).args(["--json", "render", "p", "--workers", &url]).env("FRAMECRAFT_WORKER_TOKEN", token).current_dir(&d).output().unwrap(); (o.status.success(), String::from_utf8_lossy(&o.stderr).to_string(), std::fs::read(d.join("p/renders/p.mp4")).unwrap()) };
    let (ok, log, with) = run("a-long-test-token");
    assert!(ok && log.contains("1 worker helping") && !log.contains("stopped helping"), "{log}");
    video(&d, &["cache", "p", "--clear"]);
    // A wrong token leaves the worker out, and the film still renders here.
    let (ok, log, alone) = run("wrong-token-here");
    assert!(ok && log.contains("401"), "{log}");
    assert!(with == alone, "the worker's part differs from a local render");
    // Windows keeps a folder while a program runs in it.
    drop(k);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn webhooks_are_signed_and_uploads_are_checked() {
    use hmac::{Hmac, KeyInit, Mac};
    use std::io::Read;
    let d = folder("hook");
    project(&d);
    let (k, url) = start(&["serve", ".", "--listen", "127.0.0.1:0", "--allow-private-webhooks"], &d, "FRAMECRAFT_TOKEN");
    let a = api();
    let auth = "Bearer a-long-test-token";
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let hook = format!("http://{}/done", l.local_addr().unwrap());
    let got = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (mut b, mut part) = (vec![], [0u8; 4096]);
        loop {
            let n = s.read(&mut part).unwrap();
            b.extend_from_slice(&part[..n]);
            let t = String::from_utf8_lossy(&b).to_string();
            let Some((head, body)) = t.split_once("\r\n\r\n") else { continue };
            let head = head.to_lowercase();
            let len: usize = head.lines().find_map(|x| x.strip_prefix("content-length: ")).unwrap().parse().unwrap();
            if body.len() < len { continue }
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
            return (head.lines().find_map(|x| x.strip_prefix("x-framecraft-signature: sha256=")).unwrap().to_string(), body.to_string());
        }
    });
    assert_eq!(a.post(format!("{url}/api/run/render?webhook={hook}")).header("Authorization", auth).send_json(json!({"project": "p"})).unwrap().status(), 202);
    let (sig, body) = got.join().unwrap();
    let mut m = Hmac::<sha2::Sha256>::new_from_slice(b"a-long-test-token").unwrap();
    m.update(body.as_bytes());
    assert_eq!(sig, m.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>());
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["status"], "done", "{body}");

    let up = |name: &str| { let mut r = a.put(format!("{url}/api/upload?project=p&name={name}")).header("Authorization", auth).send(&b"year,value\n2020,1\n"[..]).unwrap(); (r.status().as_u16(), r.body_mut().read_json::<Value>().unwrap()) };
    let (s, v) = up("rain.csv");
    assert_eq!(s, 200, "{v}");
    assert!(d.join("p").join(v["src"].as_str().unwrap()).is_file());
    let (_, v) = up("..%2F..%2Fescaped.csv");
    assert!(!d.join("escaped.csv").exists() && !d.join("../escaped.csv").exists(), "{v}");
    // Windows keeps a folder while a program runs in it.
    drop(k);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn translations_and_own_skills_work() {
    let d = folder("skill");
    project(&d);
    let run = |args: &[&str]| { let o = Command::new(BIN).arg("--json").args(args).current_dir(&d).env("HOME", &d).env_remove("XDG_CONFIG_HOME").output().unwrap(); (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)) };
    std::fs::create_dir_all(d.join("p/locales")).unwrap();
    std::fs::write(d.join("p/locales/de.json"), r#"[{"op":"set","path":"scenes.a.layers.t.text","value":"Guten Tag"}]"#).unwrap();
    let picture = |n: &str| std::fs::read(std::fs::read_dir(d.join(n)).unwrap().next().unwrap().unwrap().path()).unwrap();
    for (o, l) in [("en", None), ("de", Some("de"))] {
        let mut a = vec!["export", "poster", "p", "--time", "0.8", "-o", o];
        if let Some(l) = l { a.extend(["--locale", l]) }
        let (ok, m) = run(&a);
        assert!(ok, "{m}");
    }
    assert_ne!(picture("en"), picture("de"));
    let (ok, m) = run(&["render", "p", "--locale", "../de"]);
    assert!(!ok, "{m}");

    let (ok, m) = run(&["skills", "create", "warm-hello", "--project", "p", "--scene", "a"]);
    assert!(ok, "{m}");
    let (ok, m) = run(&["skills", "publish", "warm-hello", "--project", "p"]);
    assert!(ok, "a copied scene is a working skill: {m}");
    assert!(run(&["init", "q"]).0);
    let (ok, m) = run(&["skills", "apply", "warm-hello", "q"]);
    assert!(ok, "{m}");
    assert!(std::fs::read_to_string(d.join("q/project.json")).unwrap().contains("Hello there"));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn servers_outlive_a_closed_pipe() {
    let d = folder("pipe");
    for a in [&["worker"][..], &["serve", "."]] {
        let mut c = Kill(Command::new(BIN).args(a).args(["--listen", "127.0.0.1:0"]).current_dir(&d).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
        drop(c.0.stdout.take());
        std::thread::sleep(Duration::from_secs(1));
        assert!(c.0.try_wait().unwrap().is_none(), "{a:?} stopped");
    }
    std::fs::remove_dir_all(d).unwrap();
}
