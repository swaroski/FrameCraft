//! Files other than the film: subtitles, stems, poster, source archive and a playable page.
use crate::actions::{safe, slug, Cx, Export, Out};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use vf_core::Loaded;
use vf_media::ffmpeg::Format;
use vf_media::render::Options;
use vf_media::subs;
use vf_render::Quality;

pub fn export(cx: &Cx, a: Export) -> Result<Out> {
    let l = cx.open(&a.project)?;
    let dir = match &a.output {
        Some(o) if cx.root.is_none() => PathBuf::from(o),
        Some(o) => safe(&l.dir, o)?,
        None => l.dir.join("renders"),
    };
    let o = Options { variant: a.look.variant.clone(), locale: a.look.locale.clone(), allow_exec: cx.allow_exec, ..Default::default() };
    let base = [Some(slug(l.raw["title"].as_str().unwrap_or("video"))), a.look.variant.clone(), a.look.locale.clone()].into_iter().flatten().collect::<Vec<_>>().join("-");
    std::fs::create_dir_all(&dir)?;
    let mut files = vec![];
    match a.what.as_str() {
        "source" => {
            let f = dir.join(format!("{base}-source.tar.gz"));
            std::fs::write(&f, archive(&l, false)?)?;
            files.push(f);
        }
        "subtitles" => {
            let p = cx.ready(&l, &o)?;
            let c = p.cues();
            if c.is_empty() { bail!("the project has no speech, so there are no subtitles") }
            for (e, t) in [("srt", subs::srt(&p.project, &c)), ("vtt", subs::vtt(&p.project, &c))] {
                let f = dir.join(format!("{base}.{}.{e}", p.project.language));
                std::fs::write(&f, t)?;
                files.push(f);
            }
        }
        "stems" => {
            let p = cx.ready(&l, &o)?;
            for (k, b) in p.audio.stems.iter().chain(std::iter::once((&"mix".to_string(), &p.audio.mix))).filter(|x| x.1.peak() > 0.0) {
                let f = dir.join(format!("{base}-{}.wav", slug(k)));
                b.save(&f)?;
                files.push(f);
            }
        }
        "poster" => {
            let p = cx.ready(&l, &o)?;
            let t = a.time.unwrap_or_else(|| p.slots.first().map(|s| s.start + s.dur * 0.6).unwrap_or(0.0));
            if !(0.0..=p.duration()).contains(&t) { bail!("{t} s is outside the film") }
            let f = dir.join(format!("{base}.png"));
            std::fs::write(&f, vf_media::render::png(p.at(t.min(p.duration() - 0.01), Quality { scale: o.scale, ..Default::default() })?)?)?;
            files.push(f);
        }
        "page" => {
            let p = cx.ready(&l, &o)?;
            let d = dir.join(format!("{base}-page"));
            std::fs::create_dir_all(&d)?;
            p.render(&d.join("video.mp4"), Format::Mp4, &[], cx.log, cx.cancel)?;
            let cues = p.cues();
            std::fs::write(d.join("captions.vtt"), subs::vtt(&p.project, &cues))?;
            std::fs::write(d.join("poster.png"), vf_media::render::png(p.at((p.duration() * 0.2).min(p.duration() - 0.05), Quality { scale: 1.0, ..Default::default() })?)?)?;
            let scenes: Vec<Value> = p.project.scenes.iter().zip(&p.slots).map(|(s, k)| json!({"id": s.id, "name": if s.name.is_empty() { &s.id } else { &s.name }, "start": k.start, "end": k.start + k.dur, "choices": s.choices})).collect();
            let data = json!({"title": p.project.title, "language": p.project.language, "width": p.project.output.width, "height": p.project.output.height, "scenes": scenes, "transcript": cues.iter().map(|c| json!([c.start, c.who, c.text])).collect::<Vec<_>>()});
            std::fs::write(d.join("index.html"), include_str!("page.html").replace("__LANG__", &esc(&p.project.language)).replace("__TITLE__", &esc(&p.project.title)).replace("__DATA__", &data.to_string().replace('<', "\\u003c")))?;
            files.push(d.join("index.html"));
        }
        o => bail!("unknown export \"{o}\". Use subtitles, stems, poster, source or page"),
    }
    Ok(json!({"files": files.iter().map(|f| f.strip_prefix(&l.dir).unwrap_or(f).to_string_lossy().replace('\\', "/")).collect::<Vec<_>>(), "folder": dir}).into())
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// Packs a project. With `work`, finished speech and engine bakes go along so a worker needs no other tools.
/// MINIMAL: built in memory, so projects beyond about 1 GB need a streaming upload.
pub fn archive(l: &Loaded, work: bool) -> Result<Vec<u8>> {
    let mut files = vec![];
    walk(&l.dir, Path::new(""), work, &mut files)?;
    files.sort();
    let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut put = |name: &str, b: &[u8]| -> Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_size(b.len() as u64);
        h.set_mode(0o644);
        // No times or owners, so equal projects give equal archives.
        h.set_mtime(0);
        Ok(t.append_data(&mut h, name, b)?)
    };
    put(vf_core::project::FILE, (serde_json::to_string_pretty(&l.raw)? + "\n").as_bytes())?;
    let mut total = 0;
    for f in files {
        let b = std::fs::read(l.dir.join(&f))?;
        total += b.len();
        if total > 2 << 30 { bail!("the project is larger than 2 GB") }
        put(&f.to_string_lossy().replace('\\', "/"), &b)?;
    }
    let mut z = t.into_inner()?;
    z.flush()?;
    Ok(z.finish()?)
}
fn walk(dir: &Path, rel: &Path, work: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(dir.join(rel))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        let r = rel.join(&name);
        let top = rel.as_os_str().is_empty();
        let t = e.file_type()?;
        // Links could lead out of the project; hidden files may hold credentials.
        if t.is_symlink() || (top && (name == vf_core::project::FILE || name == "renders")) || name == "node_modules" { continue }
        if name.starts_with('.') {
            if work && top && name == ".video" { for c in ["speech", "baked"] { let c = r.join("cache").join(c); if dir.join(&c).is_dir() { walk(dir, &c, true, out)? } } }
            continue;
        }
        if t.is_dir() { walk(dir, &r, work, out)? } else { out.push(r) }
    }
    Ok(())
}
/// Unpacks an archive made by `archive`. Accepts plain files only.
pub fn unpack(b: &[u8], to: &Path) -> Result<()> {
    use std::io::Read;
    std::fs::create_dir_all(to)?;
    let mut a = tar::Archive::new(flate2::read::GzDecoder::new(b).take(4 << 30));
    for e in a.entries()? {
        let mut e = e?;
        if !e.header().entry_type().is_file() { bail!("the archive holds something other than files") }
        if !e.unpack_in(to)? { bail!("the archive holds a path outside its folder") }
    }
    if !to.join(vf_core::project::FILE).is_file() { None.context("the archive holds no project")? }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archives_are_stable_and_leave_secrets_out() {
        let d = vf_media::tools::tempdir(&std::env::temp_dir()).unwrap();
        for (f, b) in [("assets/a.svg", "<svg/>"), (".env", "SECRET=1"), (".video/cache/speech/x.wav", "wav"), ("renders/x.mp4", "big")] {
            let p = d.0.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
        let l = Loaded::new(d.0.clone(), json!({"version": 2, "title": "x", "scenes": []})).unwrap();
        let a = archive(&l, true).unwrap();
        assert_eq!(a, archive(&l, true).unwrap());
        let to = d.0.join("out");
        unpack(&a, &to).unwrap();
        assert!(to.join("assets/a.svg").is_file() && to.join(".video/cache/speech/x.wav").is_file());
        assert!(!to.join(".env").exists() && !to.join("renders").exists());
    }
}
