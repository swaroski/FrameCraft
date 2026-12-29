//! Captions as files and as layers in the picture.
use crate::mix::Slot;
use std::collections::BTreeMap;
use vf_core::{project::SceneTiming, project::Word, CaptionStyle, Col, Common, Kind, Layer, Num, Paint, Plate, Project, Text};

/// One caption in project time.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub who: String,
    pub text: String,
    #[serde(skip)]
    pub words: Vec<Word>,
}

/// Groups a line's words into readable captions, breaking at punctuation.
fn group(words: &[Word], max: usize) -> Vec<Vec<Word>> {
    let mut out: Vec<Vec<Word>> = vec![vec![]];
    for (i, w) in words.iter().enumerate() {
        let cur = out.last().unwrap();
        let left = words.len() - i;
        let pause = cur.last().is_some_and(|p| p.text.ends_with([',', ';', ':', '.', '?', '!'])) && cur.len() * 2 >= max;
        // Avoid leaving a single word on its own.
        if cur.len() >= max || (pause && left > 1) || (left == 2 && cur.len() + 2 > max && cur.len() > 2) {
            out.push(vec![]);
        }
        out.last_mut().unwrap().push(w.clone());
    }
    out.retain(|g| !g.is_empty());
    out
}

pub fn cues(p: &Project, slots: &[Slot], timing: &BTreeMap<String, SceneTiming>, max: usize) -> Vec<Cue> {
    let mut out = vec![];
    for (s, k) in p.scenes.iter().zip(slots) {
        for l in timing.get(&s.id).into_iter().flat_map(|t| &t.lines) {
            for g in group(&l.words, max.max(1)) {
                let words: Vec<Word> = g.iter().map(|w| Word { text: w.text.clone(), start: w.start + k.start, end: w.end + k.start }).collect();
                out.push(Cue { start: words[0].start, end: words[words.len() - 1].end + 0.12, who: l.who.clone(), text: g.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "), words });
            }
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    for i in 1..out.len() {
        let s = out[i].start;
        // Overlapping dialogue keeps both captions; the rest never collide.
        if out[i - 1].who == out[i].who {
            out[i - 1].end = out[i - 1].end.min(s);
        }
    }
    out
}

fn stamp(t: f64, sep: char) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}
fn name<'a>(p: &'a Project, c: &'a Cue) -> Option<&'a str> {
    (c.who != "narrator").then(|| p.characters.get(&c.who).map(|x| x.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(&c.who))
}
pub fn srt(p: &Project, cues: &[Cue]) -> String {
    cues.iter().enumerate().map(|(i, c)| format!("{}\n{} --> {}\n{}{}\n\n", i + 1, stamp(c.start, ','), stamp(c.end, ','), name(p, c).map(|n| format!("{n}: ")).unwrap_or_default(), c.text)).collect()
}
pub fn vtt(p: &Project, cues: &[Cue]) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    "WEBVTT\n\n".to_string() + &cues.iter().map(|c| format!("{} --> {}\n{}{}\n\n", stamp(c.start, '.'), stamp(c.end, '.'), name(p, c).map(|n| format!("<v {}>", esc(n))).unwrap_or_default(), esc(&c.text))).collect::<String>()
}

/// Adds caption layers to every scene. They are ordinary text layers, so QA checks them too.
pub fn burn(p: &mut Project, timing: &BTreeMap<String, SceneTiming>, slots: &[Slot]) {
    let c = p.captions.clone();
    let (w, h) = (p.output.width as f64, p.output.height as f64);
    let size = c.size.unwrap_or(w.min(h) * if h > w { 0.062 } else { 0.05 });
    // Dark captions get a light edge.
    let dark = vf_core::anim::hex(&c.color).is_some_and(|c| c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11 < 0.4);
    let edge = if dark { "#ffffffd8" } else { "#000000c0" };
    let clean = |s: &str| s.replace(['{', '}', '|'], "");
    for (i, s) in p.scenes.iter_mut().enumerate() {
        let next = slots.get(i + 1).map(|n| n.trans).unwrap_or(0.0);
        for (j, l) in timing.get(&s.id).into_iter().flat_map(|t| &t.lines).enumerate() {
            let gs = group(&l.words, c.max_words);
                for (k, g) in gs.iter().enumerate() {
                // Linger briefly, but never into the next group.
                    let after = gs.get(k + 1).map(|n| n[0].start).unwrap_or(f64::MAX);
                    let end = (g[g.len() - 1].end + 0.12).min(slots[i].dur - next).min(after);
                let mut push = |id: String, a: f64, b: f64, text: String| {
                    if b <= a { return }
                    let common = Common { id, start: a, end: Some(b), x: Some(Num::Const(w / 2.0)), y: Some(Num::Const(h * c.y)), fixed: true, role: Some("caption".into()), ..Default::default() };
                    let col = |s: &str| Paint::Solid(Col::from(s));
                    let plate = (c.style != CaptionStyle::Plain).then(|| Plate { color: col("#0a0a0ccc"), pad_x: size * 0.45, pad_y: size * 0.24, radius: size * 0.22 });
                    let stroke = (c.style == CaptionStyle::Plain).then(|| vf_core::Stroke { color: edge.into(), width: Num::Const(size * 0.14), ..Default::default() });
                    s.layers.push(Layer { common, kind: Kind::Text(Text { text, font: c.font.clone().unwrap_or("body".into()), size: Num::Const(size), weight: 700, color: col(&c.color), width: Some(Num::Const(w * 0.84)), plate, stroke, ..Default::default() }) });
                };
                if c.style == CaptionStyle::Karaoke {
                    let hi = c.highlight.clone().unwrap_or("accent".into());
                    for q in 0..g.len() {
                        let text = g.iter().enumerate().map(|(n, w)| if n == q { format!("{{{hi}|{}}}", clean(&w.text)) } else { clean(&w.text) }).collect::<Vec<_>>().join(" ");
                        let b = g.get(q + 1).map(|w| w.start).unwrap_or(end);
                        push(format!("caption-{j}-{k}-{q}"), g[q].start, b.min(end), text);
                    }
                } else {
                    push(format!("caption-{j}-{k}"), g[0].start, end, g.iter().map(|w| clean(&w.text)).collect::<Vec<_>>().join(" "));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_and_stamps() {
        let w = vf_core::project::spread_words("One two three, four five six seven eight nine ten.", 0.0, 5.0);
        let g = group(&w, 5);
        assert!(g.iter().all(|g| (2..=5).contains(&g.len())), "{g:?}");
        assert_eq!(g.concat().len(), 10);
        assert_eq!(stamp(3661.5, ','), "01:01:01,500");
    }
}
