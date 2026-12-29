//! Narration and dialogue: local neural voices, recorded files or a configured provider.
use crate::{ffmpeg, gen, tools, Log};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use vf_audio::{db, Buf, SR};
use vf_core::{project::*, Loaded, Project, Speech};

/// Voices of the bundled local model, in speaker order.
pub const VOICES: [&str; 53] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky", "am_adam", "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa", "bf_alice", "bf_emma", "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george", "bm_lewis", "ef_dora", "em_alex", "ff_siwis", "hf_alpha", "hf_beta", "hm_omega", "hm_psi", "if_sara", "im_nicola",
    "jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro", "jm_kumo", "pf_dora", "pm_alex", "pm_santa", "zf_xiaobei", "zf_xiaoni", "zf_xiaoxiao", "zf_xiaoyi", "zm_yunjian", "zm_yunxi", "zm_yunxia", "zm_yunyang",
];
pub fn describe(v: &str) -> String {
    let lang = match &v[..1] { "a" => "American English", "b" => "British English", "e" => "Spanish", "f" => "French", "h" => "Hindi", "i" => "Italian", "j" => "Japanese", "p" => "Brazilian Portuguese", _ => "Mandarin" };
    format!("{lang}, {}", if &v[1..2] == "f" { "higher voice" } else { "lower voice" })
}
fn default_voice(lang: &str) -> &'static str {
    match lang.get(..2).unwrap_or("en") { "es" => "ef_dora", "fr" => "ff_siwis", "hi" => "hf_alpha", "it" => "if_sara", "ja" => "jf_alpha", "pt" => "pf_dora", "zh" => "zf_xiaoxiao", _ => "af_heart" }
}

pub fn available() -> bool {
    tools::find("sherpa").is_some() && tools::find("kokoro").is_some()
}

fn local(text: &str, voice: &str, rate: f64, out: &Path) -> Result<()> {
    let sid = VOICES.iter().position(|v| *v == voice).with_context(|| format!("unknown voice \"{voice}\"; run `video catalog voices`"))?;
    let (bin, m) = (tools::need("sherpa")?, tools::need("kokoro")?);
    let f = |n: &str| m.join(n).display().to_string();
    let mut c = Command::new(&bin);
    // The bundled libraries sit next to the program.
    if let Some(lib) = bin.parent().and_then(Path::parent).map(|p| p.join("lib")).filter(|p| p.is_dir()) {
        c.env("LD_LIBRARY_PATH", &lib).env("DYLD_LIBRARY_PATH", lib);
    }
    c.arg(format!("--kokoro-model={}", f("model.onnx"))).arg(format!("--kokoro-voices={}", f("voices.bin"))).arg(format!("--kokoro-tokens={}", f("tokens.txt"))).arg(format!("--kokoro-data-dir={}", f("espeak-ng-data")));
    let lang = match &voice[..1] { "e" => "es", "f" => "fr", "h" => "hi", "i" => "it", "j" => "ja", "p" => "pt-br", _ => "" };
    if lang.is_empty() {
        c.arg(format!("--kokoro-lexicon={},{}", f(if voice.starts_with('b') { "lexicon-gb-en.txt" } else { "lexicon-us-en.txt" }), f("lexicon-zh.txt")));
    } else {
        c.arg(format!("--kokoro-lang={lang}"));
    }
    c.arg(format!("--kokoro-length-scale={:.3}", 1.0 / rate.clamp(0.5, 2.0))).arg("--num-threads=4").arg(format!("--sid={sid}")).arg(format!("--output-filename={}", out.display()));
    // A leading dash must not be read as an option.
    c.arg(text.trim_start_matches('-'));
    tools::run(c, "speech synthesis", Duration::from_secs(240)).map(|_| ())
}

/// Removes silence at both ends and evens out loudness between lines.
fn tidy(mut b: Buf) -> Buf {
    let k = b.peak() * 0.02;
    let on = |i: &usize| b.l[*i].abs().max(b.r[*i].abs()) > k;
    let (Some(a), Some(z)) = ((0..b.len()).find(on), (0..b.len()).rev().find(on)) else { return b };
    let (a, z) = (a.saturating_sub(SR / 50), (z + SR / 20).min(b.len()));
    b = Buf { l: b.l[a..z].to_vec(), r: b.r[a..z].to_vec() };
    let l = vf_audio::lufs(&b);
    if l > -60.0 {
        b.gain(db((-19.0 - l).clamp(-12.0, 18.0)));
    }
    vf_audio::limit(&mut b, 0.8);
    b.fade(0.008, 0.03);
    b
}

/// Path of the synthesised line, from the cache when the text and voice are unchanged.
pub fn synth(l: &Loaded, text: &str, voice: &str, rate: f64) -> Result<PathBuf> {
    let dir = l.dir.join(".video/cache/speech");
    let out = dir.join(format!("{}.wav", vf_core::hash(&[b"v3", text.as_bytes(), voice.as_bytes(), &rate.to_le_bytes()])));
    if out.is_file() {
        return Ok(out);
    }
    std::fs::create_dir_all(&dir)?;
    let t = tools::tempdir(&dir)?;
    let raw = t.0.join("a.wav");
    match voice.strip_prefix("gen:") {
        // "gen:<model>" or "gen:<model>:<voice>"
        Some(m) => {
            let (m, v) = m.split_once(':').unwrap_or((m, ""));
            let mut params = serde_json::Map::new();
            if !v.is_empty() {
                params.insert("voice".into(), v.into());
            }
            let r = gen::generate(l, &gen::Request { model: m.into(), prompt: text.into(), params, ..Default::default() }, &crate::quiet)?;
            ffmpeg_wav(&r, &raw)?;
        }
        None => local(text, voice, rate, &raw)?,
    }
    let b = tidy(Buf::load(&raw)?);
    if b.is_empty() || b.peak() < 1e-3 {
        bail!("the voice \"{voice}\" produced silence for \"{text}\"");
    }
    let done = t.0.join("b.wav");
    b.save(&done)?;
    std::fs::rename(&done, &out)?;
    Ok(out)
}
pub(crate) fn ffmpeg_wav(src: &Path, out: &Path) -> Result<()> {
    let mut c = ffmpeg::cmd()?;
    c.args(ffmpeg::LOCAL).arg("-i").arg(src).args(["-vn", "-ac", "2", "-ar", "48000", "-c:a", "pcm_s24le"]).arg(out);
    ffmpeg::run(c, "audio conversion").map(|_| ())
}
/// Any audio or video file as samples, converted once.
pub fn load_audio(l: &Loaded, src: &Path) -> Result<Buf> {
    let dir = l.dir.join(".video/cache/audio");
    let out = dir.join(format!("{}.wav", crate::engine::file_hash(src)?));
    if !out.is_file() {
        std::fs::create_dir_all(&dir)?;
        let t = tools::tempdir(&dir)?;
        let w = t.0.join("a.wav");
        ffmpeg_wav(src, &w)?;
        std::fs::rename(&w, &out)?;
    }
    Buf::load(&out)
}

/// Times all speech. Without a voice engine, lines get estimated lengths and stay silent.
pub fn timing(l: &Loaded, p: &Project, log: Log) -> Result<(BTreeMap<String, SceneTiming>, Vec<Issue>)> {
    let voice = |s: &Speech| -> (String, f64) {
        let ch = p.characters.get(&s.who);
        let v = ch.and_then(|c| c.voice.clone()).or(p.audio.voice.clone()).unwrap_or(default_voice(&p.language).into());
        (v, ch.map(|c| c.rate).unwrap_or(p.audio.rate))
    };
    let mut jobs: Vec<(String, String, f64)> = vec![];
    for s in &p.scenes {
        layout_speech(s.narration.as_deref(), &s.speech, &mut |sp, t| {
            if sp.asset.is_none() {
                let (v, r) = voice(sp);
                if !jobs.iter().any(|j| j.0 == t && j.1 == v && j.2 == r) {
                    jobs.push((t.into(), v, r));
                }
            }
            (1.0, None)
        });
    }
    let mut notes = vec![];
    let ok = available();
    let usable = |v: &str| ok || v.starts_with("gen:");
    if jobs.iter().any(|j| !usable(&j.1)) {
        notes.push(Issue::new(Severity::Warning, "speech.engine", "audio", "no voice engine is installed, so speech is silent and its timing is estimated. Run `video install speech`"));
    }
    if !jobs.is_empty() {
        crate::stage(log, format!("speech: {} lines", jobs.len()));
    }
    // Each process loads the model (about 0.5 GB), so only a few run at once.
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build()?;
    let done: Vec<Option<(PathBuf, f64)>> = pool.install(|| {
        jobs.par_iter().map(|(t, v, r)| -> Result<_> {
            if !usable(v) {
                return Ok(None);
            }
            let f = synth(l, t, v, *r).with_context(|| format!("speaking \"{t}\""))?;
            let n = hound_len(&f)?;
            Ok(Some((f, n)))
        }).collect::<Result<_>>()
    })?;
    let mut fail = None;
    let mut out = BTreeMap::new();
    for s in &p.scenes {
        let t = layout_speech(s.narration.as_deref(), &s.speech, &mut |sp, text| {
            if let Some(a) = &sp.asset {
                return match l.file(p, a).and_then(|f| Ok((load_audio(l, &f)?.len() as f64 / SR as f64, Some(f)))) {
                    Ok(v) => v,
                    Err(e) => { fail = Some(e); (1.0, None) }
                };
            }
            let (v, r) = voice(sp);
            let i = jobs.iter().position(|j| j.0 == text && j.1 == v && j.2 == r);
            match i.and_then(|i| done[i].clone()) { Some((f, n)) => (n, Some(f)), None => (estimate_seconds(text, r), None) }
        });
        out.insert(s.id.clone(), t);
    }
    match fail { Some(e) => Err(e), None => Ok((out, notes)) }
}
fn hound_len(p: &Path) -> Result<f64> {
    Ok(Buf::load(p)?.len() as f64 / SR as f64)
}
