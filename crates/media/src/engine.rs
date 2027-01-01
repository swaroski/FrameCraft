//! Pictures that come from outside the built-in renderer: clips, web pages, Blender, programs, models.
use crate::{blender, ffmpeg, gen, mix::Mixed, stage, tools, web, Log};
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, SystemTime},
};
use vf_core::{Ctx, GenTask, Kind, Layer, Loaded, Project, Scene};
use vf_render::Env;

/// Content hash of a file, remembered while its size and time stay the same.
pub fn file_hash(p: &Path) -> Result<String> {
    type Seen = Mutex<HashMap<PathBuf, (u64, SystemTime, String)>>;
    static C: OnceLock<Seen> = OnceLock::new();
    let m = std::fs::metadata(p).with_context(|| format!("cannot read {}", p.display()))?;
    let (len, t) = (m.len(), m.modified()?);
    let c = C.get_or_init(Default::default);
    if let Some(x) = c.lock().unwrap().get(p).filter(|x| x.0 == len && x.1 == t) {
        return Ok(x.2.clone());
    }
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    let s = h.finalize().to_hex()[..24].to_string();
    c.lock().unwrap().insert(p.into(), (len, t, s.clone()));
    Ok(s)
}
/// Hash of a source folder, for web pages that import their neighbours.
pub fn dir_hash(d: &Path) -> Result<String> {
    fn go(d: &Path, out: &mut Vec<String>) -> Result<()> {
        let mut v: Vec<_> = std::fs::read_dir(d)?.collect::<Result<_, _>>()?;
        v.sort_by_key(|e| e.file_name());
        for e in v {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') || n == "node_modules" || n == "out" { continue }
            if out.len() > 5000 { bail!("too many files next to the page; give it its own folder") }
            if e.file_type()?.is_dir() { go(&e.path(), out)? } else { out.push(format!("{n}:{}", file_hash(&e.path())?)) }
        }
        Ok(())
    }
    let mut v = vec![];
    go(d, &mut v)?;
    Ok(vf_core::hash(&[v.join("\n").as_bytes()]))
}

struct Clip {
    dir: PathBuf,
    ext: &'static str,
    n: usize,
    looped: bool,
    reverse: bool,
}
#[derive(Default)]
struct Frames {
    map: HashMap<PathBuf, Arc<tiny::Pixmap>>,
    order: VecDeque<PathBuf>,
}
mod tiny {
    pub use vf_render::Pixmap;
}
/// Supplies audio levels and external frames to the renderer.
pub struct Shared {
    pub audio: Arc<Mixed>,
    fps: f64,
    clips: RwLock<HashMap<usize, Clip>>,
    frames: Mutex<Frames>,
}
pub struct Handle(pub Arc<Shared>);
impl Env for Handle {
    fn audio(&self, track: &str, band: &str, t: f64) -> f64 {
        self.0.audio.bands.get(track).map(|b| b.get(band, t)).unwrap_or(0.0)
    }
    fn baked(&self, l: &Layer, t: f64) -> Option<Arc<tiny::Pixmap>> {
        let s = &self.0;
        let clips = s.clips.read().unwrap();
        let c = clips.get(&(l as *const Layer as usize))?;
        let mut i = (t.max(0.0) * s.fps + 1e-6).floor() as usize;
        i = if c.looped { i % c.n } else { i.min(c.n - 1) };
        if c.reverse { i = c.n - 1 - i }
        let f = c.dir.join(format!("{i:05}.{}", c.ext));
        if let Some(p) = s.frames.lock().unwrap().map.get(&f) { return Some(p.clone()) }
        let p = Arc::new(load(&f).map_err(|e| eprintln!("{e:#}")).ok()?);
        let mut q = s.frames.lock().unwrap();
        if q.order.len() >= 40 { if let Some(o) = q.order.pop_front() { q.map.remove(&o); } }
        if q.map.insert(f.clone(), p.clone()).is_none() { q.order.push_back(f) }
        Some(p)
    }
}
pub fn load(f: &Path) -> Result<tiny::Pixmap> {
    let i = image::open(f).with_context(|| format!("cannot read {}", f.display()))?.into_rgba8();
    let (w, h) = i.dimensions();
    let mut p = tiny::Pixmap::new(w, h).context("empty picture")?;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(i.as_raw().chunks_exact(4)) {
        let a = s[3] as u32;
        (0..3).for_each(|k| d[k] = ((s[k] as u32 * a + 127) / 255) as u8);
        d[3] = s[3];
    }
    Ok(p)
}
impl Shared {
    pub fn new(audio: Arc<Mixed>, fps: f64) -> Arc<Self> {
        Arc::new(Shared { audio, fps, clips: Default::default(), frames: Default::default() })
    }
}

pub struct Bake<'a> {
    pub loaded: &'a Loaded,
    pub project: &'a Project,
    pub shared: &'a Shared,
    pub scale: f64,
    pub samples: f32,
    pub allow_exec: bool,
    pub log: Log<'a>,
}
impl Bake<'_> {
    /// Prepares every external layer of a scene. `end` is the last picture time used.
    pub fn scene(&self, s: &Scene, dur: f64, end: f64) -> Result<()> {
        let mut v = vec![];
        s.walk(&mut |l| if matches!(l.kind, Kind::Video(_) | Kind::Web(_) | Kind::Blender(_) | Kind::Command(_) | Kind::Generated(_)) && !l.common.hidden { v.push(l) });
        for l in v {
            let len = (l.common.end.unwrap_or(end).min(end) - l.common.start).max(0.0);
            let n = ((len * self.project.output.fps).ceil() as usize).max(1);
            if let Some(c) = self.layer(l, dur, n).with_context(|| format!("scene '{}', layer '{}'", s.id, l.common.id))? {
                self.shared.clips.write().unwrap().insert(l as *const Layer as usize, c);
            }
        }
        Ok(())
    }
    fn cached(&self, key: &[String], ext: &'static str, make: impl FnOnce(&Path) -> Result<()>) -> Result<Clip> {
        let k = vf_core::hash(&key.iter().map(|s| s.as_bytes()).collect::<Vec<_>>());
        let root = self.loaded.dir.join(".video/cache/baked");
        let dir = root.join(k);
        if !dir.join("ok").is_file() {
            std::fs::create_dir_all(&root)?;
            let t = tools::tempdir(&root)?;
            make(&t.0)?;
            std::fs::write(t.0.join("ok"), "")?;
            // An unfinished folder can only be left by an interrupted older run.
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::rename(&t.0, &dir)?;
        }
        let n = std::fs::read_dir(&dir)?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == ext)).count();
        if n == 0 { bail!("no frames were produced") }
        Ok(Clip { dir, ext, n, looped: false, reverse: false })
    }
    fn layer(&self, l: &Layer, dur: f64, n: usize) -> Result<Option<Clip>> {
        let (p, o) = (self.project, &self.project.output);
        let fps = o.fps;
        let px = |v: f64| (((v * self.scale) / 2.0).round() as u32 * 2).max(2);
        let mut base = vec![l.kind.name().to_string(), n.to_string(), fps.to_string(), self.scale.to_string(), o.width.to_string(), o.height.to_string()];
        Ok(Some(match &l.kind {
            Kind::Video(v) => {
                let f = self.loaded.file(p, &v.src)?;
                base.extend([file_hash(&f)?, serde_json::to_string(&(v.from, v.speed, &v.key_color, v.key_tolerance, v.key_softness, v.looped))?]);
                let i = ffmpeg::probe(&f)?;
                if !i.video { bail!("{} has no picture", v.src) }
                let alpha = i.alpha || v.key_color.is_some();
                let ext = if alpha { "png" } else { "jpg" };
                let mut c = self.cached(&base, ext, |out| {
                    stage(self.log, format!("decoding {}", v.src));
                    let max = (o.width.max(o.height) as f64 * self.scale * 1.25).round() as u32;
                    let mut vf = vec![format!("scale='min(iw,{max})':-2:flags=lanczos")];
                    if let Some(k) = &v.key_color { vf.push(gen::key_filter(k, v.key_tolerance, v.key_softness)?) }
                    vf.push(format!("setpts=(PTS-STARTPTS)/{}", v.speed.abs().max(0.01)));
                    vf.push(format!("fps={fps}"));
                    let mut c = ffmpeg::cmd()?;
                    c.args(ffmpeg::LOCAL).args(["-ss", &v.from.to_string()]);
                    // The native VP9 decoder ignores transparency.
                    if i.alpha && i.codec == "vp9" { c.args(["-c:v", "libvpx-vp9"]); }
                    c.arg("-i").arg(&f).args(["-an", "-vf", &vf.join(","), "-frames:v", &n.to_string(), "-start_number", "0"]);
                    if !alpha { c.args(["-q:v", "2", "-pix_fmt", "yuvj444p"]); }
                    c.arg(out.join(format!("%05d.{ext}")));
                    ffmpeg::run(c, "decoding").map(|_| ())
                })?;
                c.looped = v.looped;
                c.reverse = v.reverse;
                c
            }
            Kind::Web(w) => {
                let f = vf_core::project::safe_join(&self.loaded.dir, &w.src)?;
                let parent = f.parent().unwrap();
                base.extend([w.src.clone(), if parent == self.loaded.dir { file_hash(&f)? } else { dir_hash(parent)? }, serde_json::to_string(&(&w.props, &w.width, &w.height))?, vf_core::hash(&[include_bytes!("../web/clock.js"), include_bytes!("../web/video.js"), include_bytes!("../web/react.js"), include_bytes!("../web/compat.js")])]);
                let known = web::libraries();
                if let Some(x) = w.libs.iter().find(|x| !known.iter().any(|k| k.0 == **x)) { bail!("web library \"{x}\" is not available. Included: {}", known.iter().map(|k| k.0.as_str()).collect::<Vec<_>>().join(", ")) }
                self.cached(&base, "png", |out| web::render(&self.loaded.dir, &web::Job { src: &w.src, props: &serde_json::to_value(&w.props)?, width: w.width.unwrap_or(o.width as f64) as u32, height: w.height.unwrap_or(o.height as f64) as u32, scale: self.scale, fps, frames: n, seed: p.seed }, out, self.log))?
            }
            Kind::Blender(b) => {
                let c = Ctx { t: l.common.start, dur, gt: l.common.start, w: o.width as f64, h: o.height as f64, i: 0.0, n: 1.0, seed: p.seed, audio: None };
                base.extend([serde_json::to_string(b)?, serde_json::to_string(&p.brand)?, self.samples.to_string(), l.common.start.to_string(), dur.to_string(), vf_core::hash(&[include_bytes!("blender.py")])]);
                for f in b.script.iter().chain(&b.file).map(|f| f.as_str()).chain(b.world.iter().flat_map(|w| w.models())) { base.push(file_hash(&self.loaded.file(p, f)?)?) }
                self.cached(&base, "png", |out| blender::render(self.loaded, p, &blender::Job { b, ctx: c, width: px(o.width as f64), height: px(o.height as f64), fps, frames: n, samples: self.samples, allow_exec: self.allow_exec }, out, self.log))?
            }
            Kind::Command(k) => {
                base.push(serde_json::to_string(k)?);
                for a in &k.run { if let Ok(f) = vf_core::project::safe_join(&self.loaded.dir, a) { if f.is_file() { base.push(file_hash(&f)?) } } }
                self.cached(&base, "png", |out| blender::command(self.loaded, k, px(o.width as f64), px(o.height as f64), fps, n, out, self.allow_exec, self.log))?
            }
            Kind::Generated(g) => {
                let Some(m) = &g.provider else {
                    if g.fallback.is_some() { return Ok(None) }
                    bail!("choose a model in `provider`, or add a `fallback` layer");
                };
                let mut q = gen::Request { model: m.clone(), prompt: g.prompt.clone(), ..Default::default() };
                let reg = gen::registry()?;
                for (k, v) in &g.params {
                    match (reg.models.get(m).is_some_and(|m| m.inputs.contains_key(k)), v.as_str()) { (true, Some(s)) => { q.inputs.insert(k.clone(), s.into()); } _ => { q.params.insert(k.clone(), v.clone()); } }
                }
                let f = match gen::generate(self.loaded, &q, self.log) {
                    Ok(f) => f,
                    Err(e) if g.fallback.is_some() => { crate::warn(self.log, format!("layer '{}' uses its fallback: {e:#}", l.common.id)); return Ok(None) }
                    Err(e) => return Err(e),
                };
                base.push(file_hash(&f)?);
                let still = matches!(g.task, GenTask::Image) || ffmpeg::probe(&f)?.frames <= 1;
                self.cached(&base, "png", |out| {
                    let mut c = ffmpeg::cmd()?;
                    c.args(ffmpeg::LOCAL).arg("-i").arg(&f);
                    if !still { c.args(["-vf", &format!("fps={fps}")]); }
                    c.args(["-frames:v", &if still { 1 } else { n }.to_string(), "-start_number", "0"]).arg(out.join("%05d.png"));
                    tools::run(c, "decoding", Duration::from_secs(1800)).map(|_| ())
                })?
            }
            _ => return Ok(None),
        }))
    }
}
/// Values that change an external layer's picture, for cache keys.
pub fn describe(l: &Loaded, p: &Project, s: &Scene) -> Result<Vec<String>> {
    let mut out = vec![];
    let mut err = None;
    s.walk(&mut |y| {
        let mut add = |r: &str| match l.file(p, r).and_then(|f| file_hash(&f)) { Ok(h) => out.push(h), Err(e) => err = Some(e) };
        if let Kind::World(w) | Kind::Blender(vf_core::Blender { world: Some(w), .. }) = &y.kind { w.models().into_iter().for_each(&mut add) }
        match &y.kind {
            Kind::Image(i) => add(&i.src),
            Kind::Video(v) => add(&v.src),
            Kind::Map(m) if !m.src.is_empty() => add(&m.src),
            Kind::Blender(b) => b.script.iter().chain(&b.file).for_each(|f| add(f)),
            Kind::Command(k) => k.run.iter().filter(|a| l.file(p, a).is_ok_and(|f| f.is_file())).for_each(|a| add(a)),
            Kind::Web(w) => match vf_core::project::safe_join(&l.dir, &w.src).and_then(|f| if f.parent() == Some(&l.dir) { file_hash(&f) } else { dir_hash(f.parent().unwrap()) }) { Ok(h) => out.push(h), Err(e) => err = Some(e) },
            Kind::Generated(g) => {
                g.params.values().filter_map(|v| v.as_str()).filter(|r| l.file(p, r).is_ok_and(|f| f.is_file())).for_each(&mut add);
                out.push(json!([g.provider, g.prompt, g.params]).to_string())
            }
            _ => {}
        }
    });
    match err { Some(e) => Err(e), None => Ok(out) }
}
