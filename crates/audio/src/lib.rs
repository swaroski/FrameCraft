//! Audio synthesis, analysis and mixing at 48 kHz stereo. Every sound is generated, so there is nothing to license.
pub mod music;
pub mod sfx;

use anyhow::{bail, Context, Result};
use std::{f32::consts::TAU, path::Path};

pub const SR: usize = 48000;

#[derive(Clone, Default, Debug)]
pub struct Buf {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}
impl Buf {
    pub fn new(n: usize) -> Self {
        Buf { l: vec![0.0; n], r: vec![0.0; n] }
    }
    pub fn mono(v: Vec<f32>) -> Self {
        Buf { l: v.clone(), r: v }
    }
    pub fn secs(s: f64) -> Self {
        Buf::new((s.max(0.0) * SR as f64).ceil() as usize)
    }
    pub fn len(&self) -> usize {
        self.l.len()
    }
    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }
    /// Adds `o` starting at sample `at` with gain and equal-power pan.
    pub fn add(&mut self, o: &Buf, at: isize, g: f32, pan: f32) {
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * TAU / 8.0;
        let (gl, gr) = (g * a.cos() * std::f32::consts::SQRT_2, g * a.sin() * std::f32::consts::SQRT_2);
        let s = (-at).max(0) as usize;
        for i in s..o.len() {
            let j = (i as isize + at) as usize;
            if j >= self.len() {
                break;
            }
            self.l[j] += o.l[i] * gl;
            self.r[j] += o.r[i] * gr;
        }
    }
    pub fn gain(&mut self, g: f32) {
        self.l.iter_mut().chain(&mut self.r).for_each(|v| *v *= g);
    }
    pub fn peak(&self) -> f32 {
        self.l.iter().chain(&self.r).fold(0.0, |m, v| m.max(v.abs()))
    }
    pub fn fade(&mut self, a: f64, b: f64) {
        let n = self.len();
        let (a, b) = (((a * SR as f64) as usize).min(n), ((b * SR as f64) as usize).min(n));
        for i in 0..a {
            let k = i as f32 / a as f32;
            self.l[i] *= k;
            self.r[i] *= k;
        }
        for i in 0..b {
            let k = i as f32 / b as f32;
            self.l[n - 1 - i] *= k;
            self.r[n - 1 - i] *= k;
        }
    }
    pub fn save(&self, p: &Path) -> Result<()> {
        let mut w = hound::WavWriter::create(p, hound::WavSpec { channels: 2, sample_rate: SR as u32, bits_per_sample: 24, sample_format: hound::SampleFormat::Int }).with_context(|| format!("cannot write {}", p.display()))?;
        for (l, r) in self.l.iter().zip(&self.r) {
            for v in [l, r] {
                w.write_sample((v.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
            }
        }
        Ok(w.finalize()?)
    }
    pub fn load(p: &Path) -> Result<Buf> {
        let mut r = hound::WavReader::open(p).with_context(|| format!("cannot read {}", p.display()))?;
        let s = r.spec();
        let v: Vec<f32> = match s.sample_format {
            hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
            hound::SampleFormat::Int => { let k = 1.0 / (1i64 << (s.bits_per_sample - 1)) as f32; r.samples::<i32>().map(|x| x.map(|x| x as f32 * k)).collect::<Result<_, _>>()? }
        };
        let ch = s.channels as usize;
        if ch == 0 {
            bail!("no channels in {}", p.display());
        }
        let pick = |c: usize| resample(&v.iter().skip(c.min(ch - 1)).step_by(ch).copied().collect::<Vec<_>>(), s.sample_rate as f64 / SR as f64);
        Ok(Buf { l: pick(0), r: pick(1) })
    }
}

/// Band-limited resampling. `ratio` is input samples per output sample.
pub fn resample(x: &[f32], ratio: f64) -> Vec<f32> {
    if (ratio - 1.0).abs() < 1e-9 || x.is_empty() {
        return x.to_vec();
    }
    let cut = (1.0 / ratio).min(1.0);
    let h = (12.0 / cut).ceil() as isize;
    (0..(x.len() as f64 / ratio) as usize)
        .map(|i| {
            let c = i as f64 * ratio;
            let b = c.floor() as isize;
            let mut s = 0.0;
            for k in b - h + 1..=b + h {
                if k < 0 || k as usize >= x.len() {
                    continue;
                }
                let d = (c - k as f64) * cut;
                let w = 0.5 + 0.5 * (std::f64::consts::PI * (c - k as f64) / h as f64).cos();
                s += x[k as usize] as f64 * w * cut * if d.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d) };
            }
            s as f32
        })
        .collect()
}

pub fn db(v: f64) -> f32 {
    10f64.powf(v / 20.0) as f32
}

/// Second-order filter.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Biquad {
    fn norm(b: [f32; 3], a: [f32; 3]) -> Self {
        Biquad { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }
    fn w(f: f32, q: f32) -> (f32, f32) {
        let w = TAU * f.clamp(10.0, SR as f32 * 0.45) / SR as f32;
        (w.cos(), w.sin() / (2.0 * q))
    }
    pub fn low(f: f32, q: f32) -> Self {
        let (c, a) = Self::w(f, q);
        Self::norm([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + a, -2.0 * c, 1.0 - a])
    }
    pub fn high(f: f32, q: f32) -> Self {
        let (c, a) = Self::w(f, q);
        Self::norm([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + a, -2.0 * c, 1.0 - a])
    }
    pub fn band(f: f32, q: f32) -> Self {
        let (c, a) = Self::w(f, q);
        Self::norm([a, 0.0, -a], [1.0 + a, -2.0 * c, 1.0 - a])
    }
    pub fn shelf(f: f32, gain: f32) -> Self {
        let g = 10f32.powf(gain / 40.0);
        let (c, a) = Self::w(f, 0.707);
        let s = 2.0 * g.sqrt() * a;
        Self::norm([g * (g + 1.0 + (g - 1.0) * c + s), -2.0 * g * (g - 1.0 + (g + 1.0) * c), g * (g + 1.0 + (g - 1.0) * c - s)], [g + 1.0 - (g - 1.0) * c + s, 2.0 * (g - 1.0 - (g + 1.0) * c), g + 1.0 - (g - 1.0) * c - s])
    }
    /// Changes the tuning without resetting state.
    pub fn retune(&mut self, o: Biquad) {
        self.b = o.b;
        self.a = o.a;
    }
    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Fast deterministic white noise.
#[derive(Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn n(&mut self) -> f32 {
        self.f() * 2.0 - 1.0
    }
}

/// Stereo reverb: parallel damped combs into allpasses.
pub fn reverb(b: &Buf, size: f32, damp: f32, wet: f32) -> Buf {
    const C: [usize; 8] = [1215, 1293, 1390, 1476, 1548, 1623, 1695, 1760];
    const A: [usize; 4] = [605, 480, 371, 245];
    let fb = 0.7 + 0.28 * size.clamp(0.0, 1.0);
    let run = |x: &[f32], y: &[f32], off: usize| -> Vec<f32> {
        let pre = SR / 60;
        let mut cs: Vec<(Vec<f32>, usize, f32)> = C.iter().map(|c| (vec![0.0; c + off], 0, 0.0)).collect();
        let mut al: Vec<(Vec<f32>, usize)> = A.iter().map(|c| (vec![0.0; c + off], 0)).collect();
        (0..x.len()).map(|i| {
            let s = if i >= pre { (x[i - pre] + y[i - pre]) * 0.02 } else { 0.0 };
            let mut o = 0.0;
            for (d, p, l) in &mut cs {
                let v = d[*p];
                *l = v * (1.0 - damp) + *l * damp;
                d[*p] = s + *l * fb;
                *p = (*p + 1) % d.len();
                o += v;
            }
            for (d, p) in &mut al {
                let v = d[*p];
                d[*p] = o + v * 0.5;
                o = v - o;
                *p = (*p + 1) % d.len();
            }
            o
        }).collect()
    };
    let (wl, wr) = rayon::join(|| run(&b.l, &b.r, 0), || run(&b.l, &b.r, 23));
    Buf { l: b.l.iter().zip(&wl).map(|(d, w)| d + w * wet * 3.0).collect(), r: b.r.iter().zip(&wr).map(|(d, w)| d + w * wet * 3.0).collect() }
}

/// Integrated loudness in LUFS (ITU-R BS.1770 gating).
pub fn lufs(b: &Buf) -> f64 {
    let k = |x: &[f32]| -> Vec<f64> { let (mut s, mut h) = (Biquad::shelf(1500.0, 4.0), Biquad::high(38.0, 0.5)); x.iter().map(|v| (h.run(s.run(*v)) as f64).powi(2)).collect() };
    let (l, r) = rayon::join(|| k(&b.l), || k(&b.r));
    let (n, hop) = (SR * 2 / 5, SR / 10);
    if l.len() < n {
        return -70.0;
    }
    let e: Vec<f64> = (0..=(l.len() - n) / hop).map(|i| (i * hop..i * hop + n).map(|j| l[j] + r[j]).sum::<f64>() / n as f64).collect();
    let ld = |p: f64| -0.691 + 10.0 * p.max(1e-12).log10();
    let mean = |g: f64| { let v: Vec<f64> = e.iter().copied().filter(|p| ld(*p) > g).collect(); if v.is_empty() { 1e-12 } else { v.iter().sum::<f64>() / v.len() as f64 } };
    ld(mean(ld(mean(-70.0)) - 10.0)).max(-70.0)
}

/// Look-ahead limiter.
pub fn limit(b: &mut Buf, ceil: f32) {
    let n = b.len();
    let la = SR / 200;
    // Smallest gain needed over the look-ahead window, then smoothed.
    let need: Vec<f32> = (0..n).map(|i| (ceil / b.l[i].abs().max(b.r[i].abs()).max(1e-9)).min(1.0)).collect();
    let mut q: std::collections::VecDeque<usize> = Default::default();
    let mut g = 1.0f32;
    let rel = 1.0 - (-1.0 / (0.12 * SR as f32)).exp();
    let mut out = vec![1.0f32; n];
    for i in 0..n + la {
        if i < n {
            while q.back().is_some_and(|j| need[*j] >= need[i]) { q.pop_back(); }
            q.push_back(i);
        }
        if i >= la {
            let o = i - la;
            while q.front().is_some_and(|j| *j < o) { q.pop_front(); }
            let t = q.front().map(|j| need[*j]).unwrap_or(1.0);
            g = if t < g { g + (t - g) * 0.045 } else { g + (t - g) * rel };
            out[o] = g.min(need[o]);
        }
    }
    for i in 0..n {
        b.l[i] *= out[i];
        b.r[i] *= out[i];
    }
}

/// Normalises to a loudness target with peaks kept under -1 dB.
pub fn master(b: &mut Buf, target: f64) -> f64 {
    for _ in 0..3 {
        let l = lufs(b);
        if l <= -69.0 {
            return l;
        }
        b.gain(db((target - l).clamp(-40.0, 40.0)));
        limit(b, 0.89);
    }
    lufs(b)
}

/// Loudness curves of a signal at 100 Hz for lip-sync, meters and audio-reactive motion.
#[derive(Clone, Default)]
pub struct Bands {
    pub level: Vec<f32>,
    /// 32 logarithmic bands per step.
    pub spec: Vec<[f32; 32]>,
}
pub const HOP: usize = SR / 100;
impl Bands {
    pub fn new(b: &Buf) -> Bands {
        use rayon::prelude::*;
        const N: usize = 2048;
        let m: Vec<f32> = b.l.iter().zip(&b.r).map(|(a, b)| (a + b) * 0.5).collect();
        let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(N);
        let win: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()).collect();
        let v: Vec<(f32, [f32; 32])> = (0..m.len().div_ceil(HOP)).into_par_iter().map(|i| {
            let c = (i * HOP) as isize;
            let at = |j: isize| if j >= 0 && (j as usize) < m.len() { m[j as usize] } else { 0.0 };
            let rms = ((c - 480..c + 480).map(|j| at(j).powi(2)).sum::<f32>() / 960.0).sqrt();
            if rms < 1e-5 {
                return (0.0, [0.0; 32]);
            }
            let mut x: Vec<rustfft::num_complex::Complex<f32>> = (0..N).map(|j| (at(c + j as isize - N as isize / 2) * win[j]).into()).collect();
            fft.process(&mut x);
            let s = std::array::from_fn(|k| {
                let f = |k: f32| 45.0 * (12000f32 / 45.0).powf(k / 32.0) * N as f32 / SR as f32;
                let (a, b) = (f(k as f32), f(k as f32 + 1.0).max(f(k as f32) + 1.0));
                let e = (a as usize..(b.ceil() as usize)).map(|j| x[j].norm()).fold(0.0, f32::max);
                // Tilt so that treble is as visible as bass.
                e / N as f32 * 4.0 * (1.0 + k as f32 * 0.16)
            });
            (rms, s)
        }).collect();
        // Scale to the track's own range so quiet tracks still move.
        let top = |mut q: Vec<f32>| { q.sort_by(f32::total_cmp); q.get(q.len() * 97 / 100).copied().unwrap_or(1.0).max(1e-4) };
        let (pl, ps) = (top(v.iter().map(|x| x.0).filter(|v| *v > 1e-4).collect()), top(v.iter().map(|x| x.1.iter().copied().fold(0.0, f32::max)).filter(|v| *v > 1e-4).collect()));
        Bands { level: v.iter().map(|x| (x.0 / pl).min(1.0).powf(0.8)).collect(), spec: v.iter().map(|x| x.1.map(|e| (e / ps).min(1.0).powf(0.6))).collect() }
    }
    /// `band` is level, low, mid, high, or "i/n".
    pub fn get(&self, band: &str, t: f64) -> f64 {
        let f = t * 100.0;
        if f < 0.0 || self.level.is_empty() {
            return 0.0;
        }
        let i = f as usize;
        if i >= self.level.len() {
            return 0.0;
        }
        let j = (i + 1).min(self.level.len() - 1);
        let avg = |i: usize, a: usize, b: usize| self.spec[i][a..b].iter().sum::<f32>() / (b - a) as f32;
        let v = |i: usize| match band {
            "level" => self.level[i],
            "low" => avg(i, 0, 8),
            "mid" => avg(i, 8, 20),
            "high" => avg(i, 20, 32),
            _ => match band.split_once('/').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))) {
                Some((a, n)) if n > 0.0 => { let x = (a / n * 31.0).clamp(0.0, 31.0); let k = x as usize; self.spec[i][k] + (self.spec[i][(k + 1).min(31)] - self.spec[i][k]) * x.fract() }
                _ => 0.0,
            },
        };
        let k = f.fract() as f32;
        (v(i) * (1.0 - k) + v(j) * k) as f64
    }
}

/// Lowers `b` while `key` is active. `amount` is in dB.
pub fn duck(b: &mut Buf, key: &Bands, amount: f64) {
    let lo = db(-amount);
    let (mut g, at, rel) = (1.0f32, 1.0 - (-1.0 / (0.05 * SR as f32)).exp(), 1.0 - (-1.0 / (0.45 * SR as f32)).exp());
    for i in 0..b.len() {
        // Look a little ahead so the music has dipped before the first word.
        let j = i / HOP;
        let on = key.level.get(j..(j + 20).min(key.level.len())).is_some_and(|w| w.iter().any(|v| *v > 0.06));
        let t = if on { lo } else { 1.0 };
        g += (t - g) * if t < g { at } else { rel };
        b.l[i] *= g;
        b.r[i] *= g;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sine(f: f32, a: f32, s: f64) -> Buf {
        Buf::mono((0..(s * SR as f64) as usize).map(|i| (TAU * f * i as f32 / SR as f32).sin() * a).collect())
    }
    #[test]
    fn loudness_matches_the_standard() {
        // EBU Tech 3341: a stereo 1 kHz sine at -23 dBFS reads -23 LUFS.
        let l = lufs(&sine(1000.0, db(-23.0), 5.0));
        assert!((l + 23.0).abs() < 0.25, "{l}");
        let mut b = sine(300.0, 0.05, 4.0);
        b.l[SR..SR + 50].iter_mut().for_each(|v| *v = 0.99);
        let got = master(&mut b, -16.0);
        assert!((got + 16.0).abs() < 0.6 && b.peak() <= 0.891, "{got} {}", b.peak());
    }
    #[test]
    fn analysis_and_resampling() {
        let b = Bands::new(&sine(90.0, 0.5, 1.0));
        assert!(b.get("low", 0.5) > 4.0 * b.get("high", 0.5) && b.get("level", 0.5) > 0.9 && b.get("level", 9.0) == 0.0);
        let x = resample(&sine(440.0, 0.5, 1.0).l, 0.5);
        assert!((x.len() as i64 - 2 * SR as i64).abs() < 3 && (x[1000..90000].iter().fold(0f32, |m, v| m.max(*v)) - 0.5).abs() < 0.01);
    }
    #[test]
    fn every_generator_makes_sound() {
        use rayon::prelude::*;
        sfx::NAMES.par_iter().for_each(|(n, _)| { let b = sfx::make(n, 1, 1.0, None).unwrap(); let p = b.peak(); assert!(p > 0.05 && p <= 1.0 && p.is_finite(), "{n} {p}"); assert!(b.l[0].abs() < 0.1 && b.l[b.len() - 1].abs() < 0.02, "{n} clicks"); });
        sfx::AMBIENCE.par_iter().for_each(|(n, _)| { let b = sfx::ambience(n, 2.0, 1).unwrap(); assert!(b.peak() > 0.005 && b.peak() <= 1.0, "{n}"); });
        music::PRESETS.par_iter().for_each(|p| { let b = music::compose(p.name, None, None, 8.0, 3, &|_| 0.8).unwrap(); assert!(b.peak() > 0.05 && b.l.iter().all(|v| v.is_finite()), "{}", p.name); });
        assert!(sfx::make("nope", 1, 1.0, None).is_none() && music::compose("nope", None, None, 1.0, 1, &|_| 1.0).is_err());
    }
}
