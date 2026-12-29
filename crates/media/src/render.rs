//! The production pipeline: prepare once, then render any frame, chunk or finished file.
use crate::{engine, ffmpeg::{self, Format}, mix::{self, Mixed, Slot}, speech, stage, subs, tools, Event, Log};
use anyhow::{anyhow, bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use vf_core::{project::{Issue, SceneTiming}, ops::Op, Loaded, Project};
use vf_render::{Pixmap, Quality, Renderer};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Options {
    /// Named size from `output.variants`.
    pub variant: Option<String>,
    /// Applies `locales/<name>.json`.
    pub locale: Option<String>,
    pub scale: f32,
    /// Multiplier for 3D samples.
    pub samples: f32,
    pub fps: Option<f64>,
    pub motion_blur: bool,
    /// Let project scripts and programs run.
    pub allow_exec: bool,
    /// Use a hardware encoder when one works.
    pub hardware: bool,
    pub crf: Option<u32>,
}
impl Default for Options {
    fn default() -> Self {
        Options { variant: None, locale: None, scale: 1.0, samples: 1.0, fps: None, motion_blur: true, allow_exec: false, hardware: false, crf: None }
    }
}
impl Options {
    /// Fast settings for looking at work in progress.
    pub fn preview() -> Self {
        Options { scale: 0.5, samples: 0.25, motion_blur: false, crf: Some(24), ..Default::default() }
    }
    pub fn check(&self) -> Result<()> {
        if !(0.05..=4.0).contains(&self.scale) { bail!("scale must be between 0.05 and 4") }
        if !(0.01..=16.0).contains(&self.samples) { bail!("samples must be between 0.01 and 16") }
        if self.fps.is_some_and(|f| !(1.0..=240.0).contains(&f)) { bail!("fps must be between 1 and 240") }
        Ok(())
    }
}

/// A project ready to render.
pub struct Production {
    pub loaded: Loaded,
    pub project: Arc<Project>,
    pub timing: BTreeMap<String, SceneTiming>,
    pub slots: Vec<Slot>,
    pub audio: Arc<Mixed>,
    pub renderer: Renderer,
    pub options: Options,
    pub notes: Vec<Issue>,
    keys: Vec<String>,
}

/// Independent run of frames, encoded and cached on its own.
#[derive(Debug, Clone, Serialize)]
pub struct Chunk {
    pub frames: Range<u64>,
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub path: PathBuf,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: u64,
    pub cached: u64,
    pub duration: f64,
    pub seconds: f64,
    pub bytes: u64,
}
/// Renders one chunk elsewhere and returns the encoded file.
pub type Helper = Box<dyn Fn(usize) -> Result<Vec<u8>> + Send + Sync>;

pub fn build_id() -> &'static str {
    // A rebuilt renderer may draw differently, so its cache is separate.
    static B: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    B.get_or_init(|| std::env::current_exe().ok().and_then(|p| engine::file_hash(&p).ok()).unwrap_or_default())
}

impl Production {
    pub fn prepare(l: &Loaded, o: &Options, log: Log) -> Result<Self> {
        o.check()?;
        let mut l = l.clone();
        if let Some(n) = &o.locale {
            let f = vf_core::project::safe_join(&l.dir, &format!("locales/{n}.json"))?;
            let ops: Vec<Op> = serde_json::from_slice(&std::fs::read(&f).with_context(|| format!("no locale file locales/{n}.json"))?).with_context(|| format!("locales/{n}.json"))?;
            l.edit(&ops).with_context(|| format!("locales/{n}.json"))?;
        }
        if let Some(f) = o.fps { l.raw["output"]["fps"] = json!(f) }
        if let Some(e) = l.check().into_iter().find(|i| i.severity == vf_core::Severity::Error) {
            bail!("{}{}", if e.path.is_empty() { String::new() } else { format!("{}: ", e.path) }, e.message);
        }
        let (timing, notes) = speech::timing(&l, &l.project()?, log)?;
        let mut p = l.resolve(o.variant.as_deref(), Some(&timing))?;
        let slots = mix::layout(&p, &timing);
        if p.captions.burn { subs::burn(&mut p, &timing, &slots) }
        let audio = Arc::new(mix::build(&l, &p, &slots, &timing, log)?);
        let project = Arc::new(p);
        let shared = engine::Shared::new(audio.clone(), project.output.fps);
        let renderer = Renderer::new(l.clone(), project.clone(), Box::new(engine::Handle(shared.clone())));
        let b = engine::Bake { loaded: &l, project: &project, shared: &shared, scale: o.scale as f64, samples: o.samples, allow_exec: o.allow_exec, log };
        for (s, k) in project.scenes.iter().zip(&slots) {
            b.scene(s, k.dur, renderer.ramp(s, k.dur, k.dur).max(k.dur.min(renderer.ramp(s, k.dur, k.dur))))?;
        }
        let keys = project.scenes.iter().zip(&slots).map(|(s, k)| scene_key(&l, &project, &timing, s, k, o)).collect::<Result<_>>()?;
        Ok(Production { loaded: l, project, timing, slots, audio, renderer, options: o.clone(), notes, keys })
    }
    pub fn duration(&self) -> f64 {
        mix::total(&self.slots)
    }
    pub fn frames(&self) -> u64 {
        (self.duration() * self.project.output.fps).round() as u64
    }
    pub fn size(&self) -> (u32, u32) {
        self.renderer.size(self.options.scale)
    }
    /// Scene showing at a project time.
    pub fn scene_at(&self, t: f64) -> usize {
        self.slots.iter().rposition(|s| s.start <= t + 1e-9).unwrap_or(0)
    }
    pub fn cues(&self) -> Vec<subs::Cue> {
        subs::cues(&self.project, &self.slots, &self.timing, self.project.captions.max_words)
    }
    /// Draws project time `t`.
    pub fn at(&self, t: f64, q: Quality) -> Result<Pixmap> {
        let i = self.scene_at(t);
        let (p, k) = (&self.project, &self.slots[i]);
        let draw = |i: usize, q: Quality| { let k = &self.slots[i]; self.renderer.frame(&p.scenes[i], t - k.start, k.dur, t, q) };
        let a = draw(i, q)?;
        let x = t - k.start;
        match &p.scenes[i].transition {
            Some(tr) if k.trans > 0.0 && x < k.trans - 1e-9 => {
                let b = draw(i - 1, Quality { probe: None, ..q })?;
                // Offset by half a frame so neither end repeats a plain frame.
                Ok(vf_render::transition::apply(&b, &a, tr, (x + 0.5 / p.output.fps) / k.trans, p, p.seed ^ i as u64))
            }
            _ => Ok(a),
        }
    }
    pub fn quality(&self) -> Quality<'static> {
        Quality { scale: self.options.scale, samples: self.options.samples, motion_blur: self.options.motion_blur, probe: None }
    }
    /// Draws one frame. A panic in a renderer becomes an error for that frame only.
    pub fn frame(&self, n: u64) -> Result<Pixmap> {
        let t = n as f64 / self.project.output.fps;
        let go = || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.at(t, self.quality()))).unwrap_or_else(|_| Err(anyhow!("the renderer crashed")));
        go().or_else(|_| go()).with_context(|| format!("frame {n} ({t:.2} s)"))
    }

    /// Splits the timeline where scenes and transitions change, then into short runs.
    pub fn chunks(&self, f: Format) -> Vec<Chunk> {
        let fps = self.project.output.fps;
        let fr = |t: f64| (t * fps).round() as u64;
        let mut cuts: Vec<(u64, String)> = vec![];
        for (i, s) in self.slots.iter().enumerate() {
            let a = fr(s.start);
            if s.trans > 0.0 { cuts.push((a, format!("{}+{}", self.keys[i - 1], self.keys[i]))) }
            cuts.push((a + fr(s.trans), self.keys[i].clone()));
        }
        let codec = ffmpeg::codec_args(f, self.options.crf.unwrap_or(self.project.output.crf), fps, self.project.output.alpha && f.alpha(), self.options.hardware).join(" ");
        let end = self.frames();
        let mut out = vec![];
        for (i, (a, k)) in cuts.iter().enumerate() {
            let z = cuts.get(i + 1).map(|c| c.0).unwrap_or(end).min(end);
            let mut x = *a;
            while x < z {
                let y = (x + 96).min(z);
                out.push(Chunk { frames: x..y, key: vf_core::hash(&[build_id().as_bytes(), k.as_bytes(), &(x - a).to_le_bytes(), &(y - x).to_le_bytes(), codec.as_bytes(), f.chunk().as_bytes()]) });
                x = y;
            }
        }
        out
    }
    pub fn chunk_path(&self, c: &Chunk, f: Format) -> PathBuf {
        self.loaded.dir.join(".video/cache/chunks").join(format!("{}.{}", c.key, f.chunk()))
    }
    /// Renders and encodes one chunk unless it is already cached.
    pub fn render_chunk(&self, c: &Chunk, f: Format, tick: &(dyn Fn(u64) + Sync), cancel: &AtomicBool) -> Result<PathBuf> {
        let out = self.chunk_path(c, f);
        if out.is_file() { return Ok(out) }
        let dir = out.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let t = tools::tempdir(dir)?;
        let tmp = t.0.join(format!("c.{}", f.chunk()));
        let (w, h) = self.size();
        let alpha = self.project.output.alpha && f.alpha();
        let args = ffmpeg::codec_args(f, self.options.crf.unwrap_or(self.project.output.crf), self.project.output.fps, alpha, self.options.hardware);
        let mut enc = ffmpeg::Encoder::new(&tmp, w, h, self.project.output.fps, &args)?;
        let frames: Vec<u64> = c.frames.clone().collect();
        std::thread::scope(|s| -> Result<()> {
            // One batch encodes while the next one renders.
            let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<Vec<u8>>>(1);
            let wr = s.spawn(move || -> Result<()> {
                for b in rx { for f in b { enc.write(&f)? } }
                enc.finish()
            });
            for b in frames.chunks(rayon::current_num_threads().max(1)) {
                if cancel.load(Ordering::Relaxed) { bail!("cancelled") }
                let v = b.par_iter().map(|n| self.frame(*n).map(|p| if alpha { p.take_demultiplied() } else { p.take() })).collect::<Result<Vec<_>>>()?;
                if tx.send(v).is_err() { break }
                tick(b.len() as u64);
            }
            drop(tx);
            wr.join().map_err(|_| anyhow!("the encoder thread failed"))?
        })?;
        std::fs::rename(&tmp, &out)?;
        Ok(out)
    }

    /// Renders a file. Finished chunks are kept, so an interrupted or edited render continues where it can.
    pub fn render(&self, out: &Path, f: Format, helpers: &[Helper], log: Log, cancel: &AtomicBool) -> Result<Report> {
        let t0 = Instant::now();
        let (w, h) = self.size();
        let o = &self.project.output;
        let total = self.frames();
        let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let mut cached = 0;
        let done = AtomicU64::new(0);
        match f {
            Format::Wav => self.audio.mix.save(out)?,
            Format::Png => {
                std::fs::create_dir_all(out)?;
                (0..total).into_par_iter().try_for_each(|n| -> Result<()> {
                    if cancel.load(Ordering::Relaxed) { bail!("cancelled") }
                    std::fs::write(out.join(format!("{n:05}.png")), png(self.frame(n)?)?)?;
                    log(Event::Progress { done: done.fetch_add(1, Ordering::Relaxed) + 1, total, cached: 0 });
                    Ok(())
                })?;
                if self.audio.mix.peak() > 0.0 { self.audio.mix.save(&out.join("audio.wav"))? }
            }
            _ => {
                let chunks = self.chunks(f);
                let todo: Vec<usize> = (0..chunks.len()).filter(|i| !self.chunk_path(&chunks[*i], f).is_file()).collect();
                cached = total - todo.iter().map(|i| chunks[*i].frames.end - chunks[*i].frames.start).sum::<u64>();
                done.store(cached, Ordering::Relaxed);
                stage(log, format!("rendering {total} frames at {w}x{h}, {cached} already done"));
                let tick = |n: u64| log(Event::Progress { done: done.fetch_add(n, Ordering::Relaxed) + n, total, cached });
                let queue: Mutex<VecDeque<usize>> = Mutex::new(todo.into());
                std::thread::scope(|s| -> Result<()> {
                    for hp in helpers {
                        let (queue, chunks, tick) = (&queue, &chunks, &tick);
                        s.spawn(move || loop {
                            let Some(i) = queue.lock().unwrap().pop_back() else { return };
                            let c = &chunks[i];
                            let r = hp(i).and_then(|b| { let p = self.chunk_path(c, f); std::fs::create_dir_all(p.parent().unwrap())?; let t = tools::tempdir(p.parent().unwrap())?; let x = t.0.join("c"); std::fs::write(&x, b)?; Ok(std::fs::rename(x, p)?) });
                            match r {
                                Ok(()) => tick(c.frames.end - c.frames.start),
                                Err(e) => { queue.lock().unwrap().push_back(i); crate::warn(log, format!("a worker stopped helping: {e:#}")); return }
                            }
                        });
                    }
                    loop {
                        let Some(i) = queue.lock().unwrap().pop_front() else { return Ok(()) };
                        if let Err(e) = self.render_chunk(&chunks[i], f, &tick, cancel) { queue.lock().unwrap().clear(); return Err(e) }
                    }
                })?;
                // Work a failing worker gave back at the very end.
                for c in &chunks { self.render_chunk(c, f, &tick, cancel)?; }
                stage(log, "writing the file");
                self.assemble(&chunks, out, f)?;
            }
        }
        let bytes = if out.is_dir() { std::fs::read_dir(out)?.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum() } else { std::fs::metadata(out)?.len() };
        let r = Report { path: out.into(), format: format!("{f:?}").to_lowercase(), width: w, height: h, fps: o.fps, frames: total, cached, duration: self.duration(), seconds: (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0, bytes };
        self.note(&r)?;
        Ok(r)
    }
    fn note(&self, r: &Report) -> Result<()> {
        use std::io::Write;
        let d = self.loaded.dir.join(".video");
        std::fs::create_dir_all(&d)?;
        let mut v = serde_json::to_value(r)?;
        v["time"] = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().into();
        v["options"] = serde_json::to_value(&self.options)?;
        writeln!(std::fs::OpenOptions::new().create(true).append(true).open(d.join("renders.jsonl"))?, "{v}")?;
        Ok(())
    }
    fn assemble(&self, chunks: &[Chunk], out: &Path, f: Format) -> Result<()> {
        let dir = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let t = tools::tempdir(dir)?;
        let list: String = chunks.iter().map(|c| format!("file '{}'\n", self.chunk_path(c, f).display().to_string().replace('\'', "'\\''"))).collect();
        std::fs::write(t.0.join("list"), list)?;
        let tmp = t.0.join(format!("out.{}", f.ext()));
        let mut c = ffmpeg::cmd()?;
        c.args(["-f", "concat", "-safe", "0", "-i"]).arg(t.0.join("list"));
        if f == Format::Gif {
            c.args(["-vf", &format!("fps={},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a", self.project.output.fps.min(25.0)), "-loop", "0"]);
            ffmpeg::run({ c.arg(&tmp); c }, "gif")?;
        } else {
            let sound = self.audio.mix.peak() > 0.0;
            if sound {
                self.audio.mix.save(&t.0.join("a.wav"))?;
                c.arg("-i").arg(t.0.join("a.wav"));
            }
            let cues = self.cues();
            let soft = !cues.is_empty() && !self.project.captions.burn && f != Format::Mov;
            if soft {
                std::fs::write(t.0.join("s.srt"), subs::srt(&self.project, &cues))?;
                c.arg("-i").arg(t.0.join("s.srt"));
            }
            let esc = |s: &str| s.chars().flat_map(|c| if "=;#\\\n".contains(c) { vec!['\\', c] } else { vec![c] }).collect::<String>();
            let mut meta = format!(";FFMETADATA1\ntitle={}\n", esc(&self.project.title));
            for (s, k) in self.project.scenes.iter().zip(&self.slots) {
                let e = self.slots.iter().find(|n| n.start > k.start).map(|n| n.start).unwrap_or(self.duration());
                meta += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n", (k.start * 1000.0) as u64, (e * 1000.0) as u64, esc(if s.name.is_empty() { &s.id } else { &s.name }));
            }
            std::fs::write(t.0.join("meta"), meta)?;
            let m = 1 + sound as u8 + soft as u8;
            c.args(["-f", "ffmetadata", "-i"]).arg(t.0.join("meta")).args(["-map", "0:v", "-c:v", "copy", "-map_metadata", &m.to_string(), "-map_chapters", &m.to_string()]);
            if sound {
                c.args(["-map", "1:a"]).args(match f { Format::Webm => vec!["-c:a", "libopus", "-b:a", "160k"], Format::Mov => vec!["-c:a", "pcm_s24le"], _ => vec!["-c:a", "aac", "-b:a", "256k"] });
            }
            if soft {
                c.args(["-map", &format!("{}:s", 1 + sound as u8), "-c:s", if f == Format::Webm { "webvtt" } else { "mov_text" }, "-metadata:s:s:0", &format!("language={}", iso3(&self.project.language))]);
            }
            if f == Format::Hevc { c.args(["-tag:v", "hvc1"]); }
            if f.ext() == "mp4" { c.args(["-movflags", "+faststart"]); }
            ffmpeg::run({ c.arg(&tmp); c }, "muxing")?;
        }
        Ok(std::fs::rename(&tmp, out)?)
    }
}
fn iso3(l: &str) -> &'static str {
    match l.get(..2).unwrap_or("en") { "en" => "eng", "es" => "spa", "fr" => "fra", "de" => "deu", "it" => "ita", "pt" => "por", "hi" => "hin", "ja" => "jpn", "zh" => "zho", "ko" => "kor", "ar" => "ara", "ru" => "rus", _ => "und" }
}
/// PNG bytes with straight alpha.
pub fn png(p: Pixmap) -> Result<Vec<u8>> {
    p.encode_png().map_err(|e| anyhow!("{e}"))
}

/// Hash of everything that can change a scene's picture.
fn scene_key(l: &Loaded, p: &Project, timing: &BTreeMap<String, SceneTiming>, s: &vf_core::Scene, k: &Slot, o: &Options) -> Result<String> {
    let mut v = serde_json::to_value(s)?;
    let m = v.as_object_mut().unwrap();
    // These fields never affect pixels.
    for f in ["name", "narration", "speech", "sfx", "skills", "notes", "choices", "pad"] { m.remove(f); }
    if let Some(t) = m.get_mut("transition").filter(|t| t.is_object()) { t["duration"] = json!(k.trans) }
    let text = v.to_string();
    let used = |id: &str| text.contains(&serde_json::to_string(id).unwrap_or_default());
    let mut dep = vec![text.clone(), serde_json::to_string(&(k.dur, p.seed, &p.brand, o.scale, o.samples, o.motion_blur, p.output.width, p.output.height, p.output.fps, p.output.alpha))?];
    dep.push(serde_json::to_string(&p.characters.iter().filter(|c| used(c.0)).collect::<Vec<_>>())?);
    dep.push(serde_json::to_string(&p.data.iter().filter(|c| used(c.0)).map(|d| (d.0, &d.1.rows)).collect::<Vec<_>>())?);
    dep.extend(engine::describe(l, p, s)?);
    for f in p.brand.fonts.values().filter(|f| p.assets.contains_key(*f)) { dep.push(engine::file_hash(&l.file(p, f)?)?) }
    if text.contains("audio(") || text.contains("\"type\":\"waveform\"") {
        dep.push(serde_json::to_string(&(&p.audio, k.start, timing, p.scenes.iter().map(|s| &s.sfx).collect::<Vec<_>>()))?);
    } else if text.contains("\"type\":\"character\"") {
        // Mouths follow the character's own lines.
        dep.push(serde_json::to_string(&timing.get(&s.id))?);
    }
    Ok(vf_core::hash(&dep.iter().map(|s| s.as_bytes()).collect::<Vec<_>>()))
}

/// Size of the project's cache in bytes, and removes it when asked.
pub fn cache(dir: &Path, clear: bool) -> Result<u64> {
    fn size(d: &Path) -> u64 {
        std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()
    }
    let d = dir.join(".video/cache");
    let n = size(&d);
    if clear && d.is_dir() { std::fs::remove_dir_all(&d)? }
    Ok(n)
}
pub fn renders(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join(".video/renders.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
