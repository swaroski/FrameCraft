//! Web engine: HTML, JavaScript and TSX rendered in headless Chromium on a controlled clock.
//!
//! Pages run without network access. Every request is answered from the project folder or refused.
use crate::{stage, tools, Log};
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Read,
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use tungstenite::{stream::MaybeTlsStream, Message, WebSocket};
use vf_core::project::safe_join;

const HOST: &str = "https://video.local";
const FILES: [(&str, &str); 4] = [("clock.js", include_str!("../web/clock.js")), ("video.js", include_str!("../web/video.js")), ("react.js", include_str!("../web/react.js")), ("compat.js", include_str!("../web/compat.js"))];
const PACKAGE: &str = include_str!("../web/package.json");

fn lib_dir() -> PathBuf {
    tools::home().join(format!("web-{}", &vf_core::hash(&[PACKAGE.as_bytes()])[..10]))
}
pub fn libraries() -> Vec<(String, String)> {
    let v: Value = serde_json::from_str(PACKAGE).unwrap();
    v["dependencies"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().into())).collect()
}
pub fn installed() -> bool {
    lib_dir().join("node_modules/esbuild").is_dir()
}
/// Installs pinned browser libraries. Package install scripts never run.
pub fn install(log: Log) -> Result<()> {
    if installed() {
        return Ok(());
    }
    stage(log, "installing web libraries");
    let dir = lib_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("package.json"), PACKAGE)?;
    let mut c = Command::new(tools::on_path(if cfg!(windows) { "npm.cmd" } else { "npm" }).context("npm is not installed. Install Node.js 20 or newer")?);
    c.current_dir(&dir).args(["install", "--ignore-scripts", "--no-audit", "--no-fund", "--loglevel=error"]);
    tools::run(c, "npm install", Duration::from_secs(600)).map(|_| ())
}

/// Bundles an entry file into one script.
fn bundle(project: &Path, entry: &Path, log: Log) -> Result<Vec<u8>> {
    install(log)?;
    let libs = lib_dir();
    let tmp = tools::tempdir(&libs)?;
    for (n, s) in FILES {
        std::fs::write(tmp.0.join(n), s)?;
    }
    let react = matches!(entry.extension().and_then(|e| e.to_str()), Some("tsx" | "jsx"));
    let e = serde_json::to_string(&entry.display().to_string())?;
    // A default export is either a React component or a setup function that may return a draw function.
    let main = if react {
        format!("import * as m from {e}; import {{ mount }} from \"video/react\"; if (m.default) mount(m.default);")
    } else {
        format!("import * as m from {e}; import * as video from \"video\"; if (typeof m.default === \"function\") video.wait(Promise.resolve(m.default(video)).then((d) => typeof d === \"function\" && video.onFrame(d)));")
    };
    std::fs::write(tmp.0.join("main.js"), main)?;
    let (out, meta) = (tmp.0.join("out.js"), tmp.0.join("meta.json"));
    let exe = ["linux-x64", "linux-arm64", "darwin-arm64", "darwin-x64"].iter().map(|p| libs.join(format!("node_modules/@esbuild/{p}/bin/esbuild"))).chain(["win32-x64", "win32-arm64"].iter().map(|p| libs.join(format!("node_modules/@esbuild/{p}/esbuild.exe")))).find(|p| p.is_file()).context("esbuild is missing; delete the web library folder and run `video install web`")?;
    let t = |n: &str| tmp.0.join(n).display().to_string();
    let mut c = Command::new(exe);
    c.current_dir(project).env("NODE_PATH", libs.join("node_modules")).arg(t("main.js")).args(["--bundle", "--format=esm", "--jsx=automatic", "--target=chrome120", "--log-level=error", "--define:process.env.NODE_ENV=\"production\"", "--loader:.glsl=text", "--loader:.svg=text", "--loader:.png=dataurl", "--loader:.jpg=dataurl", "--loader:.woff2=dataurl", "--loader:.ttf=dataurl"]);
    c.arg(format!("--alias:video/react={}", t("react.js"))).arg(format!("--alias:video={}", t("video.js"))).arg(format!("--alias:remotion={}", t("compat.js")));
    c.arg(format!("--metafile={}", meta.display())).arg(format!("--outfile={}", out.display()));
    tools::run(c, "bundling", Duration::from_secs(120)).with_context(|| format!("{}", entry.display()))?;
    // Imports must stay inside the project or the library folder.
    let m: Value = serde_json::from_slice(&std::fs::read(&meta)?)?;
    let (proj, libs) = (project.canonicalize()?, libs.canonicalize()?);
    for k in m["inputs"].as_object().into_iter().flatten().map(|(k, _)| k) {
        if k.starts_with('<') || k.starts_with("(disabled)") {
            continue;
        }
        let f = proj.join(k).canonicalize().with_context(|| format!("import {k}"))?;
        if !f.starts_with(&proj) && !f.starts_with(&libs) {
            bail!("import \"{k}\" is outside the project folder");
        }
    }
    Ok(std::fs::read(out)?)
}

pub struct Browser {
    child: Child,
    port: u16,
    _dir: tools::Tmp,
}
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Browser {
    pub fn launch() -> Result<Self> {
        let exe = tools::need("chrome")?;
        std::fs::create_dir_all(tools::home())?;
        let dir = tools::tempdir(&tools::home())?;
        let mut c = Command::new(&exe);
        c.args(["--headless", "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-background-networking", "--disable-component-update", "--disable-sync", "--mute-audio", "--hide-scrollbars", "--force-color-profile=srgb", "--force-device-scale-factor=1", "--font-render-hinting=none", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"]);
        // Nothing may reach the network, including sockets the request filter does not see.
        c.args(["--proxy-server=127.0.0.1:9", "--proxy-bypass-list=<-loopback>", "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]);
        c.arg(format!("--user-data-dir={}", dir.0.display()));
        // Containers without user namespaces cannot use Chromium's own sandbox.
        if std::env::var("FRAMECRAFT_CHROME_NO_SANDBOX").is_ok_and(|v| v == "1") {
            c.arg("--no-sandbox");
        }
        let mut child = c.arg("about:blank").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("cannot start the browser")?;
        let t0 = Instant::now();
        let port = loop {
            if let Some(p) = std::fs::read_to_string(dir.0.join("DevToolsActivePort")).ok().and_then(|s| s.lines().next()?.parse().ok()) {
                break p;
            }
            if child.try_wait()?.is_some() || t0.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let mut e = String::new();
                let _ = child.stderr.take().unwrap().read_to_string(&mut e);
                bail!("the browser did not start: {}. In a container, set FRAMECRAFT_CHROME_NO_SANDBOX=1", tools::tail(e.as_bytes(), b""));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        // Keep the pipe drained so the browser never blocks on its own log.
        let mut e = child.stderr.take().unwrap();
        std::thread::spawn(move || std::io::copy(&mut e, &mut std::io::sink()));
        Ok(Browser { child, port, _dir: dir })
    }
}

/// One browser tab under our control.
pub struct Page {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    id: u64,
    dir: PathBuf,
    routes: HashMap<String, (String, Vec<u8>)>,
    pub blocked: Vec<String>,
    loaded: bool,
}
impl Page {
    pub fn open(b: &Browser, dir: &Path, routes: HashMap<String, (String, Vec<u8>)>, w: u32, h: u32, scale: f64, alpha: bool) -> Result<Self> {
        let v: Value = ureq::put(format!("http://127.0.0.1:{}/json/new?about:blank", b.port)).send_empty()?.body_mut().read_json()?;
        let (ws, _) = tungstenite::connect(v["webSocketDebuggerUrl"].as_str().context("no debugger address")?)?;
        if let MaybeTlsStream::Plain(s) = ws.get_ref() {
            s.set_read_timeout(Some(Duration::from_secs(90)))?;
            s.set_nodelay(true)?;
        }
        let mut p = Page { ws, id: 0, dir: dir.into(), routes, blocked: vec![], loaded: false };
        p.call("Page.enable", json!({}))?;
        p.call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}))?;
        p.call("Emulation.setDeviceMetricsOverride", json!({"width": w, "height": h, "deviceScaleFactor": scale, "mobile": false}))?;
        if alpha {
            p.call("Emulation.setDefaultBackgroundColorOverride", json!({"color": {"r": 0, "g": 0, "b": 0, "a": 0}}))?;
        }
        Ok(p)
    }
    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.id += 1;
        self.ws.send(Message::text(json!({"id": self.id, "method": method, "params": params}).to_string()))?;
        Ok(self.id)
    }
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        loop {
            let v = self.next().with_context(|| format!("waiting for {method}"))?;
            if v["id"] == id {
                if let Some(e) = v.get("error") {
                    bail!("{method}: {}", e["message"].as_str().unwrap_or("failed"));
                }
                return Ok(v["result"].clone());
            }
        }
    }
    fn next(&mut self) -> Result<Value> {
        loop {
            let Message::Text(t) = self.ws.read().context("the page stopped responding")? else { continue };
            let v: Value = serde_json::from_str(&t)?;
            match v["method"].as_str() {
                Some("Fetch.requestPaused") => self.serve(&v["params"])?,
                Some("Page.loadEventFired") => self.loaded = true,
                Some("Inspector.targetCrashed") => bail!("the page crashed"),
                _ => return Ok(v),
            }
            if self.loaded && v["method"] == "Page.loadEventFired" {
                return Ok(v);
            }
        }
    }
    /// Answers a request from memory or the project folder, or refuses it.
    fn serve(&mut self, p: &Value) -> Result<()> {
        let (rid, url) = (p["requestId"].clone(), p["request"]["url"].as_str().unwrap_or_default().to_string());
        if url.starts_with("data:") || url.starts_with("blob:") {
            self.send("Fetch.continueRequest", json!({"requestId": rid}))?;
            return Ok(());
        }
        let found = url.strip_prefix(HOST).and_then(|r| {
            let path = r.split(['?', '#']).next().unwrap_or("/");
            if let Some((t, b)) = self.routes.get(path) {
                return Some((t.clone(), b.clone()));
            }
            let rel = percent(path.trim_start_matches('/'))?;
            // Hidden files hold caches, history and keys.
            if rel.split('/').any(|s| s.starts_with('.')) {
                return None;
            }
            let f = match rel.strip_prefix("lib/") { Some(l) => safe_join(&lib_dir().join("node_modules"), l).ok()?, None => safe_join(&self.dir, &rel).ok()? };
            Some((mime(&rel).into(), std::fs::read(f).ok()?))
        });
        match found {
            Some((t, b)) => self.send("Fetch.fulfillRequest", json!({"requestId": rid, "responseCode": 200, "responseHeaders": [{"name": "Content-Type", "value": t}, {"name": "Access-Control-Allow-Origin", "value": "*"}], "body": B64.encode(b)}))?,
            None => {
                if !url.ends_with("/favicon.ico") {
                    self.blocked.push(url);
                }
                self.send("Fetch.failRequest", json!({"requestId": rid, "errorReason": "BlockedByClient"}))?
            }
        };
        Ok(())
    }
    pub fn eval(&mut self, js: &str) -> Result<Value> {
        let r = self.call("Runtime.evaluate", json!({"expression": js, "awaitPromise": true, "returnByValue": true}))?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!("{}", e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("script error"));
        }
        Ok(r["result"]["value"].clone())
    }
    pub fn goto(&mut self, path: &str) -> Result<()> {
        self.loaded = false;
        self.call("Page.navigate", json!({"url": format!("{HOST}{path}")}))?;
        while !self.loaded {
            self.next()?;
        }
        Ok(())
    }
    fn check(&mut self) -> Result<()> {
        let e = self.eval("window.__fc ? window.__fc.errors.slice(0, 3).join('\\n') : ''")?;
        match e.as_str() {
            Some(s) if !s.is_empty() => Err(anyhow!("the page reported: {s}{}", if self.blocked.is_empty() { String::new() } else { format!("\nblocked requests: {}", self.blocked.join(", ")) })),
            _ => Ok(()),
        }
    }
    pub fn shot(&mut self) -> Result<Vec<u8>> {
        let r = self.call("Page.captureScreenshot", json!({"format": "png", "optimizeForSpeed": true}))?;
        Ok(B64.decode(r["data"].as_str().context("no picture")?)?)
    }
}
fn percent(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let (mut o, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' {
            o.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            o.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(o).ok()
}
pub fn mime(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or_default().to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8", "js" | "mjs" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8", "json" | "map" => "application/json", "svg" => "image/svg+xml", "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "gif" => "image/gif",
        "woff2" => "font/woff2", "ttf" => "font/ttf", "otf" => "font/otf", "wasm" => "application/wasm", "glb" => "model/gltf-binary", "gltf" => "model/gltf+json", "mp4" => "video/mp4", "webm" => "video/webm", "mov" => "video/quicktime", "wav" => "audio/wav", "mp3" => "audio/mpeg", "txt" | "srt" | "md" => "text/plain; charset=utf-8", "vtt" => "text/vtt", _ => "application/octet-stream",
    }
}

pub struct Job<'a> {
    pub src: &'a str,
    pub props: &'a Value,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub fps: f64,
    pub frames: usize,
    pub seed: u64,
}

/// Renders every frame of a page to `out/%05d.png`.
pub fn render(project: &Path, j: &Job, out: &Path, log: Log) -> Result<()> {
    let entry = safe_join(project, j.src)?;
    let html = matches!(entry.extension().and_then(|e| e.to_str()), Some("html" | "htm"));
    let mut routes: HashMap<String, (String, Vec<u8>)> = HashMap::new();
    let start = if html {
        format!("/{}", j.src)
    } else {
        routes.insert("/__bundle.js".into(), (mime("a.js").into(), bundle(project, &entry, log)?));
        routes.insert("/".into(), (mime("a.html").into(), b"<!doctype html><meta charset=utf-8><style>html,body{margin:0;height:100%;overflow:hidden}#root{position:absolute;inset:0;overflow:hidden}canvas{display:block}</style><div id=root></div><script type=module src=/__bundle.js></script>".to_vec()));
        "/".into()
    };
    let cfg = json!({"width": j.width, "height": j.height, "fps": j.fps, "duration": j.frames as f64 / j.fps, "props": j.props}).to_string().replace('<', "\\u003c");
    let boot = format!("window.__cfg = {cfg};\n{}\nwindow.__fc.reseed({});", FILES[0].1, j.seed as u32);
    let b = Browser::launch()?;
    // Each tab plays the page from the start and captures its own part, which keeps simulations exact.
    let tabs = (j.frames / 24).clamp(1, 3);
    let done = AtomicUsize::new(0);
    stage(log, format!("web: {} ({} frames)", j.src, j.frames));
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..tabs).map(|k| {
            let (b, routes, boot, start, done) = (&b, routes.clone(), &boot, &start, &done);
            s.spawn(move || -> Result<()> {
                let mut p = Page::open(b, project, routes, j.width, j.height, j.scale, true)?;
                p.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": boot}))?;
                p.goto(start)?;
                p.eval("window.__fc.settle()")?;
                p.check()?;
                let (a, z) = (j.frames * k / tabs, j.frames * (k + 1) / tabs);
                for f in 0..z {
                    p.eval(&format!("window.__fc.step({}, {f})", f as f64 * 1000.0 / j.fps))?;
                    if f >= a {
                        std::fs::write(out.join(format!("{f:05}.png")), p.shot()?)?;
                        done.fetch_add(1, Ordering::Relaxed);
                    }
                    if f % 30 == 0 {
                        p.check()?;
                    }
                }
                p.check()
            })
        }).collect();
        hs.into_iter().try_for_each(|h| h.join().map_err(|_| anyhow!("web renderer failed"))?)
    }).with_context(|| format!("web layer {}", j.src))
}
