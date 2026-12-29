//! Generated score: harmony, bass, arpeggio, melody and drums arranged by an intensity curve.
use crate::{reverb, Biquad, Buf, Rng, SR};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq)]
enum Ins { Pad, Strings, Piano, Pluck, Bell, Lead, Sub, SynthBass, Choir, Brass, Marimba }
#[derive(Clone, Copy, PartialEq)]
enum Beat { None, Four, Half, Lofi, Trap, Taiko, Light, Synthwave }

pub struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    bpm: f64,
    key: &'static str,
    /// Chord roots as scale degrees, one per bar.
    prog: &'static [i32],
    pad: Ins,
    arp: Ins,
    lead: Ins,
    bass: Ins,
    beat: Beat,
    /// Steps per beat of the arpeggio.
    rate: usize,
    wet: f32,
    swing: f64,
}
macro_rules! p { ($n:literal, $a:literal, $b:literal, $k:literal, $p:expr, $pad:ident $arp:ident $lead:ident $bass:ident, $beat:ident, $r:literal, $w:literal, $s:literal) => { Preset { name: $n, about: $a, bpm: $b, key: $k, prog: &$p, pad: Ins::$pad, arp: Ins::$arp, lead: Ins::$lead, bass: Ins::$bass, beat: Beat::$beat, rate: $r, wet: $w, swing: $s } } }
pub const PRESETS: &[Preset] = &[
    p!("cinematic", "Slow strings and low drums that build", 84.0, "Dm", [0, 5, 2, 6], Strings Piano Strings Sub, Taiko, 2, 0.45, 0.0),
    p!("ambient", "Floating pads with sparse bells", 66.0, "C", [0, 4, 5, 3], Pad Bell Bell Sub, None, 1, 0.7, 0.0),
    p!("documentary", "Curious plucks over warm pads", 96.0, "G", [0, 5, 3, 4], Pad Marimba Piano Sub, Light, 2, 0.35, 0.0),
    p!("corporate", "Bright, steady and positive", 112.0, "D", [0, 4, 5, 3], Pad Pluck Piano SynthBass, Four, 2, 0.25, 0.0),
    p!("lofi", "Dusty keys with a lazy beat", 78.0, "F", [1, 4, 0, 5], Piano Piano Bell Sub, Lofi, 1, 0.25, 0.16),
    p!("electronic", "Driving club pulse", 124.0, "Am", [0, 5, 2, 6], Pad Pluck Lead SynthBass, Four, 4, 0.3, 0.0),
    p!("trailer", "Dark brass and heavy hits", 90.0, "Cm", [0, 0, 5, 6], Strings Strings Brass Sub, Taiko, 4, 0.5, 0.0),
    p!("playful", "Marimba and light percussion", 118.0, "C", [0, 3, 4, 0], Pluck Marimba Bell SynthBass, Light, 2, 0.2, 0.08),
    p!("piano", "Solo piano, reflective", 72.0, "Am", [0, 5, 2, 4], Piano Piano Piano Sub, None, 2, 0.5, 0.0),
    p!("suspense", "Uneasy pulse in a low register", 100.0, "Em", [0, 0, 1, 0], Strings Pluck Choir Sub, None, 4, 0.45, 0.0),
    p!("synthwave", "Eighties night drive", 104.0, "F#m", [0, 5, 2, 6], Pad Pluck Lead SynthBass, Synthwave, 4, 0.35, 0.0),
    p!("orchestral", "Hopeful orchestra with choir", 92.0, "Eb", [0, 3, 5, 4], Strings Strings Choir Sub, Taiko, 2, 0.5, 0.0),
    p!("hiphop", "Trap drums under dark bells", 142.0, "Gm", [0, 0, 5, 4], Pad Bell Bell Sub, Trap, 1, 0.3, 0.0),
    p!("luxury", "Elegant slow house with piano", 108.0, "Bm", [0, 5, 3, 4], Pad Piano Strings Sub, Half, 1, 0.45, 0.0),
    p!("wonder", "Rising arpeggios for discovery", 88.0, "E", [0, 5, 3, 0], Choir Bell Strings Sub, None, 4, 0.6, 0.0),
    p!("news", "Urgent pulse for bulletins", 120.0, "Bm", [0, 5, 6, 0], Strings Pluck Brass SynthBass, Four, 4, 0.2, 0.0),
];

/// Root as a MIDI note near C3, and whether the key is minor.
fn key(s: &str) -> Result<(i32, bool)> {
    let mut c = s.trim().chars();
    let base = match c.next().map(|c| c.to_ascii_uppercase()) { Some('C') => 0, Some('D') => 2, Some('E') => 4, Some('F') => 5, Some('G') => 7, Some('A') => 9, Some('B') => 11, _ => bail!("\"{s}\" is not a key; use names such as C, F#m or Bb") };
    let r: String = c.collect();
    let (acc, r) = match r.chars().next() { Some('#') => (1, &r[1..]), Some('b') => (-1, &r[1..]), _ => (0, r.as_str()) };
    let minor = match r { "" | "maj" | "major" => false, "m" | "min" | "minor" => true, _ => bail!("\"{s}\" is not a key") };
    let n = 48 + base + acc;
    Ok((if n > 54 { n - 12 } else { n }, minor))
}

/// One note as mono samples.
fn note(ins: Ins, midi: f32, dur: f32, vel: f32, seed: u64) -> Vec<f32> {
    let f = 440.0 * 2f32.powf((midi - 69.0) / 12.0);
    let mut r = Rng(seed);
    let sr = SR as f32;
    let (a, rel) = match ins { Ins::Pad | Ins::Choir => (0.5, 1.1), Ins::Strings => (0.16, 0.5), Ins::Brass => (0.07, 0.3), Ins::Lead => (0.02, 0.25), Ins::Sub => (0.02, 0.12), Ins::SynthBass => (0.004, 0.06), _ => (0.002, 0.25) };
    let a = f32::min(a, dur * 0.5);
    let len = ((dur + rel) * sr) as usize;
    let env = |t: f32| (t / a).min(1.0) * if t > dur { (1.0 - (t - dur) / rel).max(0.0).powi(2) } else { 1.0 };
    let mut out = vec![0.0f32; len];
    match ins {
        Ins::Pad | Ins::Strings | Ins::Brass | Ins::Lead | Ins::SynthBass | Ins::Choir => {
            let v = if ins == Ins::SynthBass { 2 } else { 5 };
            let det = match ins { Ins::Pad => 0.008, Ins::Strings => 0.006, Ins::Choir => 0.007, _ => 0.004 };
            for k in 0..v {
                let d = 1.0 + det * (k as f32 / (v - 1).max(1) as f32 * 2.0 - 1.0);
                let (mut p, w) = (r.f(), 4.5 + r.f());
                for (i, o) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    let vib = 1.0 + 0.0025 * (t * w * TAU).sin() * (t * 1.5).min(1.0);
                    let dt = f * d * vib / sr;
                    p = (p + dt).fract();
                    // Corrected saw: smooths the jump to avoid aliasing.
                    let bl = if p < dt { let x = p / dt; x + x - x * x - 1.0 } else if p > 1.0 - dt { let x = (p - 1.0) / dt; x * x + x + x + 1.0 } else { 0.0 };
                    *o += (2.0 * p - 1.0 - bl) / v as f32;
                }
            }
            let mut fl = Biquad::low(800.0, 0.8);
            let mut f2 = [Biquad::band(700.0, 4.0), Biquad::band(1150.0, 5.0), Biquad::band(2800.0, 6.0)];
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / sr;
                if i % 64 == 0 {
                    let c = match ins { Ins::Pad => 500.0 + 900.0 * vel + 200.0 * (t * 0.8).sin(), Ins::Strings => 900.0 + 2600.0 * vel, Ins::Brass => 300.0 + 3200.0 * vel * (t * 9.0).min(1.0), Ins::Lead => 1400.0 + 2600.0 * vel, Ins::SynthBass => 180.0 + 1900.0 * vel * (-t * 9.0).exp(), _ => 3500.0 };
                    fl.retune(Biquad::low(c.max(f * 1.1), if ins == Ins::SynthBass { 2.0 } else { 0.8 }));
                }
                let x = if ins == Ins::Choir { f2[0].run(*o) * 3.0 + f2[1].run(*o) * 2.0 + f2[2].run(*o) * 0.8 + *o * 0.08 } else { *o };
                *o = fl.run(x) * env(t);
            }
        }
        Ins::Piano => {
            // Stretched partials with faster decay for higher ones.
            for h in 1..=9 {
                let q = f * h as f32 * (1.0 + 0.0004 * (h * h) as f32).sqrt();
                if q > 9000.0 { break }
                let (g, d) = ((0.9 / (h as f32).powf(1.25 + 0.6 * (1.0 - vel))) * if h == 7 { 0.3 } else { 1.0 }, 0.5 + f / 420.0 + h as f32 * 0.33);
                let w = TAU * q / sr;
                for (i, o) in out.iter_mut().enumerate() { let t = i as f32 / sr; *o += (w * i as f32).sin() * g * (0.7 * (-t * d * 1.8).exp() + 0.3 * (-t * d * 0.45).exp()) }
            }
            let mut b = Biquad::band(1600.0, 0.8);
            for (i, o) in out.iter_mut().enumerate() { let t = i as f32 / sr; *o = (*o + b.run(r.n()) * (-t * 160.0).exp() * 0.25 * vel) * env(t) * 0.55 }
        }
        Ins::Pluck => {
            let n = (sr / f).max(2.0) as usize;
            let mut b = Biquad::low(1200.0 + 5000.0 * vel, 0.7);
            let mut d: Vec<f32> = (0..n).map(|_| b.run(r.n())).collect();
            let (mut p, fr) = (0, (sr / f).fract());
            let mut last = 0.0;
            for (i, o) in out.iter_mut().enumerate() { let v = d[p]; let nx = d[(p + 1) % n]; let y = (v * (1.0 - fr * 0.5) + nx * fr * 0.5) * 0.5 + last * 0.5; last = v; d[p] = y * 0.996; p = (p + 1) % n; *o = v * 1.3 * env(i as f32 / sr) }
        }
        Ins::Bell | Ins::Marimba => {
            let set: &[(f32, f32, f32)] = if ins == Ins::Bell { &[(1.0, 0.6, 1.6), (2.0, 0.28, 2.4), (3.01, 0.16, 3.6), (4.2, 0.1, 5.0), (5.4, 0.06, 8.0)] } else { &[(1.0, 0.8, 5.5), (3.93, 0.22, 15.0), (9.2, 0.07, 32.0)] };
            for (m, g, d) in set { let w = TAU * f * m / sr; if f * m > 14000.0 { continue } for (i, o) in out.iter_mut().enumerate() { let t = i as f32 / sr; *o += (w * i as f32).sin() * g * (-t * d).exp() * (t * 700.0).min(1.0) } }
            for (i, o) in out.iter_mut().enumerate() { let t = i as f32 / sr; if t > dur { *o *= (1.0 - (t - dur) / rel).max(0.0) } }
        }
        Ins::Sub => { let w = TAU * f / sr; for (i, o) in out.iter_mut().enumerate() { let s = (w * i as f32).sin(); *o = (s * 1.5).tanh() * 0.8 * env(i as f32 / sr) } }
    }
    out.iter_mut().for_each(|v| *v *= vel);
    out
}

fn drum(k: char, vel: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng(seed);
    let sr = SR as f32;
    let mut p = 0.0f32;
    let (len, mut b) = match k { 'k' => (0.35, Biquad::low(4000.0, 0.7)), 's' => (0.25, Biquad::band(1900.0, 0.6)), 'h' => (0.06, Biquad::high(7800.0, 0.8)), 'o' => (0.28, Biquad::high(7000.0, 0.8)), 'c' => (0.2, Biquad::band(1300.0, 1.1)), 't' => (1.4, Biquad::low(900.0, 0.8)), 'x' => (2.4, Biquad::high(4500.0, 0.5)), _ => (0.05, Biquad::band(3300.0, 2.0)) };
    (0..(len * sr) as usize).map(|i| {
        let t = i as f32 / sr;
        let end = ((len - t) * 60.0).min(1.0);
        let mut tone = |a: f32, b: f32, d: f32| { p = (p + (a + b * (-t * d).exp()) / sr).fract(); (p * TAU).sin() };
        let v = match k {
            'k' => tone(47.0, 170.0, 34.0) * (-t * 9.5).exp() * 1.1 + b.run(r.n()) * (-t * 180.0).exp() * 0.25,
            's' => tone(185.0, 60.0, 40.0) * (-t * 24.0).exp() * 0.45 + b.run(r.n()) * (-t * 17.0).exp() * 1.3,
            'h' => b.run(r.n()) * (-t * 75.0).exp() * 0.5,
            'o' => b.run(r.n()) * (-t * 13.0).exp() * 0.4,
            'c' => b.run(r.n()) * 2.2 * if t < 0.03 { ((t * 100.0).fract() < 0.6) as u8 as f32 * 0.8 } else { (-(t - 0.03) * 24.0).exp() },
            't' => (tone(52.0, 70.0, 16.0) * 1.7).tanh() * (-t * 3.4).exp() + b.run(r.n()) * (-t * 20.0).exp() * 0.4,
            'x' => b.run(r.n()) * (-t * 2.0).exp() * 0.32,
            _ => b.run(r.n()) * (-t * 85.0).exp(),
        };
        v * vel * end
    }).collect()
}

/// Writes a piece of the given length. `level` maps seconds to 0..1 arrangement density.
pub fn compose(preset: &str, bpm: Option<f64>, k: Option<&str>, secs: f64, seed: u64, level: &(dyn Fn(f64) -> f64 + Sync)) -> Result<Buf> {
    let ps = PRESETS.iter().find(|p| p.name == preset).with_context(|| format!("unknown music preset \"{preset}\". Available: {}", PRESETS.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")))?;
    let (root, minor) = key(k.unwrap_or(ps.key))?;
    let scale: [i32; 7] = if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    let deg = |d: i32| root + scale[d.rem_euclid(7) as usize] + 12 * d.div_euclid(7);
    let beat = 60.0 / bpm.unwrap_or(ps.bpm).clamp(40.0, 220.0);
    let bar = beat * 4.0;
    let bars = (secs / bar).ceil() as usize + 1;
    let rnd = |a: u64, b: u64| vf_core::rand01(seed, a, b);
    // The melody is one motif that returns, so the piece has a theme.
    let motif: Vec<(f64, f64, i32)> = { let rh: &[(f64, f64)] = [&[(0.0, 1.5), (1.5, 0.5), (2.0, 2.0)][..], &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.5), (3.5, 0.5)], &[(0.5, 1.0), (1.5, 1.0), (2.5, 1.5)]][(rnd(1, 1) * 3.0) as usize % 3]; rh.iter().enumerate().map(|(i, (a, d))| (*a, *d, [0, 2, 4, 2, 1, 5][(rnd(2, i as u64) * 6.0) as usize % 6])).collect() };
    enum E { N(Ins, f32, f32), D(char) }
    let mut ev: Vec<(f64, E, f32, f32, usize)> = vec![]; // time, event, velocity, pan, bus
    let mut prev: Vec<i32> = vec![];
    for b in 0..bars {
        let t0 = b as f64 * bar;
        let lv = level(t0.min(secs)).clamp(0.0, 1.0);
        if lv < 0.02 { continue }
        let d = ps.prog[b % ps.prog.len()];
        // Choose the inversion closest to the previous chord.
        let mut ch: Vec<i32> = vec![deg(d), deg(d + 2), deg(d + 4)];
        if lv > 0.45 || ps.name == "lofi" { ch.push(deg(d + 6)) }
        if !prev.is_empty() { let m = prev.iter().sum::<i32>() as f32 / prev.len() as f32; for n in &mut ch { while *n as f32 - m > 6.5 { *n -= 12 } while m - *n as f32 > 6.5 { *n += 12 } } }
        prev = ch.clone();
        for (i, n) in ch.iter().enumerate() { ev.push((t0, E::N(ps.pad, *n as f32 + 12.0, (bar * 0.98) as f32), 0.3 + 0.3 * lv as f32, i as f32 * 0.35 - 0.5, 0)) }
        if lv > 0.2 {
            let bn = deg(d) as f32 - if deg(d) >= root + 7 { 24.0 } else { 12.0 };
            if ps.bass == Ins::SynthBass { for s in 0..8 { ev.push((t0 + s as f64 * beat / 2.0, E::N(ps.bass, bn + if s % 4 == 3 && lv > 0.6 { 12.0 } else { 0.0 }, (beat * 0.42) as f32), 0.7, 0.0, 1)) } } else { ev.push((t0, E::N(ps.bass, bn, (bar * 0.9) as f32), 0.6, 0.0, 1)) }
        }
        if lv > 0.3 {
            let n = 4 * ps.rate;
            for s in 0..n {
                let up = [0, 1, 2, 3, 2, 1, 4, 2][(s + (rnd(3, (b % 4) as u64) * 3.0) as usize) % 8];
                if ps.rate < 4 && rnd(4, (b % 8 * 64 + s) as u64) > 0.55 + 0.4 * lv { continue }
                let sw = if s % 2 == 1 { ps.swing * beat / ps.rate as f64 } else { 0.0 };
                let m = ch[up % ch.len()] + 12 * (1 + up as i32 / ch.len() as i32);
                ev.push((t0 + s as f64 * beat / ps.rate as f64 + sw, E::N(ps.arp, m as f32, (beat / ps.rate as f64 * 1.4) as f32), (0.26 + 0.2 * lv as f32) * if s % ps.rate == 0 { 1.0 } else { 0.72 }, if s % 2 == 0 { -0.4 } else { 0.4 }, 0));
            }
        }
        if lv > 0.55 && b % 4 != 3 { for (a, l, n) in &motif { let m = deg(d + n + if b % 4 == 2 { 1 } else { 0 }); let m = if m + 24 > 86 { m + 12 } else { m + 24 }; ev.push((t0 + a * beat, E::N(ps.lead, m as f32, (l * beat * 0.95) as f32), 0.42 * lv as f32, 0.1, 0)) } }
        let mut hit = |c: char, at: f64, v: f64, pan: f32| ev.push((t0 + at * beat, E::D(c), v as f32, pan, 2));
        let on = lv > 0.38 && ps.beat != Beat::None;
        if on {
            match ps.beat {
                Beat::Four => { for s in 0..4 { hit('k', s as f64, 0.85, 0.0); hit('h', s as f64 + 0.5, 0.5, 0.25) } if lv > 0.55 { hit('c', 1.0, 0.6, 0.0); hit('c', 3.0, 0.6, 0.0) } if lv > 0.8 { (0..8).for_each(|s| hit('h', s as f64 * 0.5 + 0.25, 0.3, -0.25)) } }
                Beat::Half => { hit('k', 0.0, 0.8, 0.0); hit('k', 2.5, 0.5, 0.0); hit('c', 2.0, 0.5, 0.0); (0..4).for_each(|s| hit('h', s as f64 + 0.5, 0.3, 0.3)) }
                Beat::Lofi => { hit('k', 0.0, 0.8, 0.0); hit('k', 1.75 + ps.swing * 0.5, 0.45, 0.0); hit('s', 1.0, 0.45, 0.05); hit('s', 3.0, 0.45, 0.05); hit('k', 2.5, 0.6, 0.0); (0..8).for_each(|s| hit('h', s as f64 * 0.5 + if s % 2 == 1 { ps.swing * 0.5 } else { 0.0 }, 0.25 + 0.12 * (s % 2) as f64, 0.2)) }
                Beat::Trap => { hit('k', 0.0, 0.9, 0.0); hit('k', 1.5, 0.6, 0.0); hit('c', 2.0, 0.7, 0.0); let roll = b % 2 == 1; (0..16).for_each(|s| if s % 2 == 0 || (roll && s > 11) { hit('h', s as f64 * 0.25, 0.32, 0.2) }) }
                Beat::Taiko => { hit('t', 0.0, 0.9, -0.1); if lv > 0.6 { hit('t', 1.5, 0.5, 0.25); hit('t', 2.0, 0.7, 0.1); hit('t', 3.5, 0.5, -0.3) } if lv > 0.85 { (0..8).for_each(|s| hit('t', s as f64 * 0.5 + 0.25, 0.28, if s % 2 == 0 { 0.5 } else { -0.5 })) } }
                Beat::Light => { (0..8).for_each(|s| hit('r', s as f64 * 0.5, if s % 2 == 0 { 0.35 } else { 0.22 }, if s % 2 == 0 { -0.4 } else { 0.4 })); if lv > 0.55 { hit('k', 0.0, 0.5, 0.0); hit('k', 2.0, 0.45, 0.0); hit('c', 1.0, 0.25, 0.0); hit('c', 3.0, 0.25, 0.0) } }
                Beat::Synthwave => { hit('k', 0.0, 0.85, 0.0); hit('k', 2.0, 0.85, 0.0); hit('s', 1.0, 0.75, 0.0); hit('s', 3.0, 0.75, 0.0); (0..8).for_each(|s| hit('h', s as f64 * 0.5, 0.3, 0.2)) }
                Beat::None => {}
            }
            if b % 8 == 0 && lv > 0.6 { hit('x', 0.0, 0.7, 0.0) }
        }
    }
    let n = (secs * SR as f64) as usize;
    ev.retain(|e| e.0 < secs);
    // Render in chunks, then sum, so long pieces use every core.
    let parts: Vec<[Buf; 3]> = ev.par_chunks(ev.len().div_ceil(rayon::current_num_threads()).max(1)).map(|c| {
        let mut b = [Buf::new(n), Buf::new(n), Buf::new(n)];
        for (t, e, v, p, bus) in c {
            let sd = seed ^ (t * 1000.0) as u64;
            let (x, g) = match e { E::N(i, m, d) => (note(*i, *m, *d, *v, sd), if matches!(i, Ins::Pad | Ins::Strings | Ins::Choir) { 0.34 } else { 0.4 }), E::D(c) => (drum(*c, *v, sd), 0.62) };
            b[*bus].add(&Buf::mono(x), (t * SR as f64) as isize, g, *p);
        }
        b
    }).collect();
    let mut bus = [Buf::new(n), Buf::new(n), Buf::new(n)];
    for p in &parts { for i in 0..3 { bus[i].add(&p[i], 0, 1.0, 0.0) } }
    let [mel, bass, mut drums] = bus;
    if ps.beat == Beat::Taiko { drums = reverb(&drums, 0.8, 0.4, 0.25) }
    let mut out = reverb(&mel, 0.5 + ps.wet * 0.5, 0.35, ps.wet);
    // Kick makes room for itself in dance styles.
    if matches!(ps.beat, Beat::Four | Beat::Synthwave | Beat::Half) {
        for i in 0..n { let t = i as f64 / SR as f64; if level(t) > 0.38 { let ph = (t / beat).fract() as f32; let g = 1.0 - 0.45 * (1.0 - ph * 2.2).max(0.0); out.l[i] *= g; out.r[i] *= g } }
    }
    out.add(&bass, 0, 0.9, 0.0);
    out.add(&drums, 0, 1.0, 0.0);
    let mut hp = [Biquad::high(28.0, 0.7), Biquad::high(28.0, 0.7)];
    for i in 0..n { out.l[i] = (hp[0].run(out.l[i]) * 1.1).tanh(); out.r[i] = (hp[1].run(out.r[i]) * 1.1).tanh() }
    let g = 0.8 / out.peak().max(1e-6);
    out.gain(g);
    Ok(out)
}
