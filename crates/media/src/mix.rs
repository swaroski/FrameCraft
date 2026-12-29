//! Timeline layout and the audio mix.
use crate::{speech::load_audio, Log};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::BTreeMap;
use vf_audio::{db, duck, master, music, sfx, Bands, Buf, SR};
use vf_core::{project::SceneTiming, Ctx, Kind, Loaded, Project, TrackKind, TransitionKind};

/// Where a scene sits in the finished video.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Slot {
    pub start: f64,
    pub dur: f64,
    /// Overlap with the previous scene.
    pub trans: f64,
}

/// Places scenes back to back, overlapping by their transitions, on whole frames.
pub fn layout(p: &Project, timing: &BTreeMap<String, SceneTiming>) -> Vec<Slot> {
    let fps = p.output.fps;
    let snap = |t: f64| (t * fps).round() / fps;
    let durs: Vec<f64> = p.scenes.iter().map(|s| snap(s.duration.unwrap_or_else(|| timing.get(&s.id).map(|t| t.end).unwrap_or(0.0) + s.pad)).max(1.0 / fps)).collect();
    let mut out: Vec<Slot> = vec![];
    for (i, s) in p.scenes.iter().enumerate() {
        let trans = match &s.transition {
            Some(t) if i > 0 && t.r#type != TransitionKind::Cut => {
                // An overlap may not reach into the overlap before it.
                let free = durs[i - 1] - out[i - 1].trans;
                snap(t.duration.min(free).min(durs[i] * 0.9).max(0.0))
            }
            _ => 0.0,
        };
        let start = out.last().map(|q| q.start + q.dur - trans).unwrap_or(0.0);
        out.push(Slot { start: snap(start), dur: durs[i], trans });
    }
    out
}
pub fn total(s: &[Slot]) -> f64 {
    s.last().map(|s| s.start + s.dur).unwrap_or(0.0)
}

#[derive(Default)]
pub struct Mixed {
    pub mix: Buf,
    pub stems: BTreeMap<String, Buf>,
    pub bands: BTreeMap<String, Bands>,
    pub loudness: f64,
}

pub fn build(l: &Loaded, p: &Project, slots: &[Slot], timing: &BTreeMap<String, SceneTiming>, log: Log) -> Result<Mixed> {
    let len = total(slots);
    let at = |t: f64| (t * SR as f64) as isize;
    let mut stems: BTreeMap<String, Buf> = BTreeMap::new();
    let mut speech = Buf::secs(len);
    for (s, k) in p.scenes.iter().zip(slots) {
        for ln in timing.get(&s.id).into_iter().flat_map(|t| &t.lines) {
            let Some(f) = &ln.audio else { continue };
            let b = if f.starts_with(l.dir.join(".video")) { Buf::load(f)? } else { load_audio(l, f)? };
            speech.add(&b, at(k.start + ln.start), db(ln.gain), ln.pan as f32);
            stems.entry(ln.who.clone()).or_insert_with(|| Buf::secs(len)).add(&b, at(k.start + ln.start), db(ln.gain), ln.pan as f32);
        }
    }
    let mut fx = Buf::secs(len);
    for (i, (s, k)) in p.scenes.iter().zip(slots).enumerate() {
        for (j, e) in s.sfx.iter().enumerate() {
            let b = if p.assets.contains_key(&e.name) {
                load_audio(l, &l.file(p, &e.name)?)?
            } else {
                sfx::make(&e.name, p.seed ^ (i * 97 + j) as u64, e.pitch, e.length).with_context(|| format!("scene '{}': unknown sound \"{}\". Run `video catalog sfx` for the list", s.id, e.name))?
            };
            fx.add(&b, at(k.start + e.at), db(e.gain - 9.0), e.pan as f32);
        }
        let mut clips = vec![];
        s.walk(&mut |y| if let Kind::Video(v) = &y.kind { if v.audio { clips.push((y, v)) } });
        for (y, v) in clips {
            let b = load_audio(l, &l.file(p, &v.src)?)?;
            let a = ((v.from * SR as f64) as usize).min(b.len());
            let n = (((y.common.end.unwrap_or(k.dur) - y.common.start).max(0.0) * SR as f64) as usize).min(b.len() - a);
            let mut c = Buf { l: b.l[a..a + n].to_vec(), r: b.r[a..a + n].to_vec() };
            if (v.speed - 1.0).abs() > 1e-6 { c = Buf { l: vf_audio::resample(&c.l, v.speed), r: vf_audio::resample(&c.r, v.speed) } }
            c.fade(0.02, 0.05);
            fx.add(&c, at(k.start + y.common.start), 1.0, 0.0);
        }
    }
    let key = Bands::new(&speech);
    let tracks: Vec<(String, Buf)> = p.audio.tracks.par_iter().enumerate().filter(|(_, t)| !t.muted).map(|(i, t)| -> Result<_> {
        let (mut a, mut z) = (t.start, t.end.unwrap_or(len));
        if let Some(sc) = &t.scene {
            let (n, _) = p.scene(sc).with_context(|| format!("audio track '{}' names unknown scene \"{sc}\"", t.id))?;
            a = slots[n].start + t.start;
            z = slots[n].start + t.end.unwrap_or(slots[n].dur);
        }
        let d = (z.min(len) - a).max(0.0);
        let level = |x: f64| t.intensity.get(&Ctx { t: a + x, dur: len, gt: a + x, w: 0.0, h: 0.0, i: 0.0, n: 1.0, seed: p.seed, audio: None });
        let seed = p.seed.wrapping_mul(31).wrapping_add(i as u64);
        let what = || format!("audio track '{}'", t.id);
        let (mut b, base) = match t.kind {
            TrackKind::Music => (music::compose(t.preset.as_deref().unwrap_or("cinematic"), t.bpm, t.key.as_deref(), d, seed, &level).with_context(what)?, -8.0),
            TrackKind::Ambience => {
                let n = t.preset.as_deref().unwrap_or("room");
                (sfx::ambience(n, d, seed).with_context(|| format!("{}: unknown ambience \"{n}\"", what()))?, -7.0)
            }
            TrackKind::File => (load_audio(l, &l.file(p, t.asset.as_deref().unwrap_or_default()).with_context(what)?).with_context(what)?, -6.0),
        };
        let n = (d * SR as f64) as usize;
        b.l.truncate(n);
        b.r.truncate(n);
        b.fade(t.fade_in, t.fade_out);
        let mut out = Buf::secs(len);
        out.add(&b, at(a), db(t.gain + base), t.pan as f32);
        if t.duck > 0.0 {
            duck(&mut out, &key, t.duck);
        }
        Ok((if t.id.is_empty() { format!("track{}", i + 1) } else { t.id.clone() }, out))
    }).collect::<Result<_>>()?;
    let mut mix = Buf::secs(len);
    mix.add(&speech, 0, 1.0, 0.0);
    mix.add(&fx, 0, 1.0, 0.0);
    tracks.iter().for_each(|t| mix.add(&t.1, 0, 1.0, 0.0));
    let loudness = if p.audio.normalize { master(&mut mix, p.output.loudness) } else { vf_audio::limit(&mut mix, 0.97); vf_audio::lufs(&mix) };
    if mix.peak() > 0.0 {
        crate::stage(log, format!("audio mix: {:.1} s at {loudness:.1} LUFS", len));
    }
    let mut bands: BTreeMap<String, Bands> = stems.par_iter().map(|(k, b)| (k.clone(), Bands::new(b))).collect();
    stems.insert("speech".into(), speech);
    stems.insert("sfx".into(), fx);
    stems.extend(tracks);
    bands.insert("speech".into(), key);
    bands.insert("mix".into(), Bands::new(&mix));
    bands.extend(p.audio.tracks.iter().filter_map(|t| Some((t.id.clone(), Bands::new(stems.get(&t.id)?)))).collect::<Vec<_>>());
    Ok(Mixed { mix, stems, bands, loudness })
}
