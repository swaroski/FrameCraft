//! Procedural sound effects and ambience beds.
use crate::{reverb, Biquad, Buf, Rng, SR};
use std::f32::consts::TAU;

pub const NAMES: &[(&str, &str)] = &[
    ("whoosh", "Air rush for fast moves and cuts"), ("whooshLow", "Heavy slow pass-by"), ("swish", "Light quick swish"), ("riser", "Rising tension, 2 s"), ("downer", "Falling tone after a peak"), ("impact", "Cinematic hit with tail"), ("boom", "Deep sub drop"), ("thud", "Dull body landing"), ("braam", "Brass-like trailer blast"),
    ("click", "Interface click"), ("tick", "Clock tick"), ("pop", "Soft pop for elements appearing"), ("plop", "Water drop"), ("tap", "Finger tap"), ("key", "Keyboard key"), ("typing", "One second of typing"), ("ding", "Small bell"), ("chime", "Rising chime"), ("success", "Positive two-note"), ("error", "Negative buzz"), ("notify", "Notification"), ("coin", "Retro pickup"), ("shutter", "Camera shutter"),
    ("glitch", "Digital stutter"), ("zap", "Electric zap"), ("laser", "Falling laser"), ("powerUp", "Machine starting"), ("powerDown", "Machine stopping"), ("scan", "Scanner sweep"), ("beep", "Plain beep"), ("static", "Radio static"),
    ("footstep", "One footstep"), ("knock", "Door knock"), ("door", "Door closing"), ("paper", "Paper rustle"), ("pageTurn", "Page turn"), ("scribble", "Marker on board"), ("splash", "Water splash"), ("fire", "Fire burst"), ("wind", "Gust"), ("thunder", "Thunder roll"), ("explosion", "Explosion"), ("engine", "Engine pass"), ("bird", "Bird call"), ("heartbeat", "Two heartbeats"), ("crowd", "Short cheer"), ("applause", "Clapping"), ("shimmer", "Sparkling sweep"), ("spring", "Cartoon spring"), ("slideWhistle", "Cartoon slide up"), ("squeak", "Rubber squeak"), ("camera", "Focus beep and shutter"), ("vinyl", "Record scratch"), ("hum", "Electrical hum"),
];
pub const AMBIENCE: &[(&str, &str)] = &[
    ("room", "Quiet room tone"), ("wind", "Open wind"), ("rain", "Steady rain"), ("ocean", "Slow waves"), ("forest", "Leaves and birds"), ("night", "Crickets"), ("city", "Distant traffic"), ("space", "Deep spaceship drone"), ("fire", "Crackling fire"), ("cafe", "Low murmur"), ("lab", "Equipment hum"), ("river", "Running water"), ("cave", "Drips and hollow air"), ("factory", "Machines"), ("underwater", "Muffled depth"),
];

type S = Vec<f32>;
fn n(s: f32) -> usize {
    (s * SR as f32) as usize
}
/// Tone whose frequency and level follow functions of time.
fn tone(d: f32, f: impl Fn(f32) -> f32, a: impl Fn(f32) -> f32, w: impl Fn(f32) -> f32) -> S {
    let mut p = 0.0f32;
    (0..n(d)).map(|i| { let t = i as f32 / SR as f32; p = (p + f(t) / SR as f32).fract(); w(p) * a(t) }).collect()
}
fn sin(p: f32) -> f32 {
    (p * TAU).sin()
}
fn saw(p: f32) -> f32 {
    2.0 * p - 1.0
}
fn sq(p: f32) -> f32 {
    if p < 0.5 { 0.6 } else { -0.6 }
}
/// Noise through a moving band-pass.
fn air(d: f32, r: &mut Rng, f: impl Fn(f32) -> f32, q: f32, a: impl Fn(f32) -> f32) -> S {
    let mut b = Biquad::band(500.0, q);
    (0..n(d)).map(|i| { let t = i as f32 / SR as f32; if i % 32 == 0 { b.retune(Biquad::band(f(t), q)) } b.run(r.n()) * a(t) * (1.0 + q) }).collect()
}
fn lp(mut x: S, f: f32) -> S {
    let mut b = Biquad::low(f, 0.7);
    x.iter_mut().for_each(|v| *v = b.run(*v));
    x
}
fn mix(a: &mut S, b: &S, at: f32, g: f32) {
    let o = n(at);
    if a.len() < o + b.len() { a.resize(o + b.len(), 0.0) }
    b.iter().enumerate().for_each(|(i, v)| a[o + i] += v * g);
}
fn dec(k: f32) -> impl Fn(f32) -> f32 {
    move |t| (t * 500.0).min(1.0) * (-t * k).exp()
}
fn hump(d: f32, pk: f32) -> impl Fn(f32) -> f32 {
    move |t| { let u = (t / d).clamp(0.0, 1.0); if u < pk { (u / pk).powi(2) } else { ((1.0 - u) / (1.0 - pk)).powi(2) } }
}

pub fn make(name: &str, seed: u64, pitch: f64, length: Option<f64>) -> Option<Buf> {
    let r = &mut Rng(seed.wrapping_mul(0x9E37_79B9).wrapping_add(name.len() as u64 * 7919 + name.bytes().map(u64::from).sum::<u64>()));
    (0..8).for_each(|_| { r.f(); });
    let k = pitch.clamp(0.1, 8.0) as f32;
    let l = |d: f32| length.map(|v| v.clamp(0.05, 60.0) as f32).unwrap_or(d);
    let (mut verb, mut pan) = (0.0f32, 0.0f32);
    let x: S = match name {
        "whoosh" => { let d = l(0.7); pan = 0.7; air(d, r, |t| k * (300.0 + 2600.0 * (t / d * 3.14).sin().max(0.0)), 1.1, hump(d, 0.45)) }
        "whooshLow" => { let d = l(1.3); pan = 0.6; let mut a = air(d, r, |t| k * (110.0 + 600.0 * (t / d * 3.14).sin().max(0.0)), 1.4, hump(d, 0.5)); mix(&mut a, &tone(d, |t| k * (50.0 + 40.0 * (t / d * 3.14).sin()), hump(d, 0.5), sin), 0.0, 0.5); a }
        "swish" => { let d = l(0.28); pan = 0.5; air(d, r, |t| k * (1800.0 + 5000.0 * t / d), 1.3, hump(d, 0.4)) }
        "riser" => { let d = l(2.0); verb = 0.3; let mut a = air(d, r, |t| k * 300.0 * (t / d * 3.6).exp(), 2.2, move |t| (t / d).powi(2) * ((d - t) * 60.0).min(1.0)); mix(&mut a, &tone(d, |t| k * 110.0 * (1.0 + 2.5 * (t / d).powi(2)), move |t| (t / d).powi(2) * 0.3 * ((d - t) * 60.0).min(1.0), saw), 0.0, 0.5); a }
        "downer" => { let d = l(1.8); verb = 0.3; tone(d, |t| k * 420.0 * (-t * 1.4).exp() + 30.0, move |t| (t * 60.0).min(1.0) * (1.0 - t / d).powi(2) * 0.6, |p| sin(p) + 0.2 * saw(p)) }
        "impact" => { verb = 0.5; let mut a = tone(1.6, |t| k * (42.0 + 150.0 * (-t * 26.0).exp()), dec(3.4), sin); mix(&mut a, &lp(air(0.5, r, |_| 900.0 * k, 0.4, dec(15.0)), 3000.0), 0.0, 0.7); a.iter_mut().for_each(|v| *v = (*v * 1.8).tanh()); a }
        "boom" => { let d = l(2.4); verb = 0.25; tone(d, |t| k * (30.0 + 60.0 * (-t * 3.0).exp()), dec(1.7), |p| (sin(p) * 1.6).tanh()) }
        "thud" => { let mut a = tone(0.35, |t| k * (55.0 + 90.0 * (-t * 40.0).exp()), dec(13.0), sin); mix(&mut a, &lp(air(0.1, r, |_| 300.0, 0.5, dec(45.0)), 700.0), 0.0, 0.6); a }
        "braam" => { let d = l(2.6); verb = 0.5; let mut a = vec![0.0; n(d)]; for (i, f) in [1.0, 1.008, 1.5, 0.5, 2.003].iter().enumerate() { mix(&mut a, &tone(d, |_| k * 55.0 * f, move |t| (t * 14.0).min(1.0) * (1.0 - t / d).powf(1.3), saw), 0.0, 0.3 - i as f32 * 0.03) } let mut b = Biquad::low(300.0, 1.2); let m = a.len() as f32; for (i, v) in a.iter_mut().enumerate() { if i % 32 == 0 { let u = i as f32 / m; b.retune(Biquad::low(200.0 + 2200.0 * (u * 12.0).min(1.0) * (1.0 - u).powi(2), 1.2)) } *v = (b.run(*v) * 2.4).tanh() } a }
        "click" => { let mut a = tone(0.05, |_| 2400.0 * k, dec(160.0), sin); mix(&mut a, &air(0.02, r, |_| 5000.0, 0.7, dec(260.0)), 0.0, 0.5); a }
        "tick" => tone(0.07, |_| 1900.0 * k, dec(110.0), |p| sin(p) + 0.4 * sin(p * 2.0)),
        "pop" => tone(0.12, |t| k * (320.0 + 700.0 * (t * 14.0).min(1.0)), dec(34.0), sin),
        "plop" => tone(0.25, |t| k * (300.0 + 1500.0 * (t * 5.0).powi(2)), dec(17.0), sin),
        "tap" => lp(air(0.06, r, |_| 1300.0 * k, 0.8, dec(85.0)), 4000.0),
        "key" => { let mut a = air(0.08, r, |_| 2700.0 * k, 0.9, dec(90.0)); mix(&mut a, &tone(0.05, |_| 210.0 * k, dec(80.0), sin), 0.004, 0.5); a }
        "typing" => { let d = l(1.0); let mut a = vec![]; let mut t = 0.0; let mut i = 0; while t < d - 0.1 { let b = make("key", seed + 77 + i, pitch * (0.9 + 0.2 * r.f() as f64), None)?; mix(&mut a, &b.l, t, 0.6 + 0.4 * r.f()); t += 0.07 + 0.09 * r.f(); i += 1 } a }
        "ding" => { verb = 0.35; let mut a = vec![]; for (f, g, q) in [(1.0, 0.6, 3.6), (2.76, 0.3, 6.0), (5.4, 0.14, 10.0)] { mix(&mut a, &tone(1.5, |_| 1318.0 * k * f, dec(q), sin), 0.0, g) } a }
        "chime" | "success" | "notify" => { verb = 0.35; let v: &[(f32, f32)] = match name { "chime" => &[(784.0, 0.0), (988.0, 0.08), (1175.0, 0.16), (1568.0, 0.24)], "success" => &[(659.0, 0.0), (988.0, 0.13)], _ => &[(1047.0, 0.0), (1319.0, 0.1)] }; let mut a = vec![]; for (f, at) in v { mix(&mut a, &tone(1.1, |_| f * k, dec(5.0), |p| sin(p) + 0.25 * sin(p * 2.0) + 0.1 * sin(p * 3.0)), *at, 0.5) } a }
        "error" => { let mut a = tone(0.14, |_| 160.0 * k, |t| ((0.14 - t) * 80.0).min(1.0) * (t * 300.0).min(1.0), sq); let b = tone(0.24, |_| 120.0 * k, |t| ((0.24 - t) * 40.0).min(1.0) * (t * 300.0).min(1.0), sq); mix(&mut a, &b, 0.18, 1.0); lp(a, 1800.0) }
        "coin" => { let mut a = tone(0.08, |_| 988.0 * k, |t| (t * 400.0).min(1.0) * ((0.08 - t) * 300.0).min(1.0), sq); mix(&mut a, &tone(0.4, |_| 1319.0 * k, dec(8.0), sq), 0.08, 1.0); a }
        "shutter" | "camera" => { let mut a = if name == "camera" { let mut a = tone(0.06, |_| 2000.0 * k, |t| (t * 400.0).min(1.0) * ((0.06 - t) * 300.0).min(1.0) * 0.4, sin); a.resize(n(0.25), 0.0); a } else { vec![] }; let o = a.len() as f32 / SR as f32; mix(&mut a, &air(0.05, r, |_| 3200.0 * k, 0.8, dec(90.0)), o, 1.0); mix(&mut a, &air(0.07, r, |_| 1900.0 * k, 0.8, dec(70.0)), o + 0.075, 0.8); a }
        "glitch" => { let d = l(0.4); let mut a = vec![]; let mut t = 0.0; while t < d - 0.04 { let w = 0.012 + 0.04 * r.f(); let f = 80.0 * (r.f() * 5.0).exp() * k; let c = r.f(); let b = if c < 0.3 { air(w, r, |_| f * 3.0, 0.5, |t| (t * 2000.0).min(1.0) * ((w - t) * 2000.0).min(1.0)) } else { tone(w, |_| f, |t| (t * 2000.0).min(1.0) * ((w - t) * 2000.0).min(1.0), sq) }; mix(&mut a, &b, t, 0.7); t += w + 0.02 * r.f() } a }
        "zap" => { let mut a = tone(0.35, |t| k * (2600.0 * (-t * 15.0).exp() + 90.0), dec(10.0), saw); let mut q = r.clone(); a.iter_mut().for_each(|v| *v *= 0.6 + 0.4 * q.n()); a }
        "laser" => tone(0.35, |t| k * (2800.0 * (-t * 9.0).exp() + 120.0), dec(9.0), |p| sin(p) * 0.7 + saw(p) * 0.2),
        "powerUp" => { let d = l(1.2); verb = 0.2; lp(tone(d, |t| k * (60.0 + 620.0 * (t / d).powi(2)), move |t| (t * 8.0).min(1.0) * ((d - t) * 6.0).min(1.0) * 0.6, |p| saw(p) * 0.5 + sin(p)), 3000.0) }
        "powerDown" => { let d = l(1.2); verb = 0.2; lp(tone(d, |t| k * (45.0 + 620.0 * (1.0 - t / d).powi(2)), move |t| (t * 30.0).min(1.0) * ((d - t) * 4.0).min(1.0) * 0.6, |p| saw(p) * 0.5 + sin(p)), 2500.0) }
        "scan" => { let d = l(1.0); verb = 0.2; tone(d, |t| k * (700.0 + 900.0 * (t / d * 6.28 * 2.0).sin().abs()), hump(d, 0.4), sin) }
        "beep" => { let d = l(0.18); tone(d, |_| 1000.0 * k, move |t| ((t * 200.0).min(1.0)) * ((d - t) * 200.0).min(1.0) * 0.6, sin) }
        "static" => { let d = l(0.6); let g = r.f() * 9.0; air(d, r, |_| 2600.0 * k, 0.35, move |t| (t * 100.0).min(1.0) * ((d - t) * 100.0).min(1.0) * (0.55 + 0.45 * (t * 47.0 + g).sin() * (t * 13.0).cos())) }
        "footstep" => { let mut a = lp(air(0.1, r, |_| 420.0 * k, 0.7, dec(48.0)), 1500.0); mix(&mut a, &air(0.09, r, |_| 2300.0 * k, 0.7, |t| hump(0.09, 0.4)(t) * 0.35), 0.035, 0.5); mix(&mut a, &tone(0.1, |t| k * (60.0 + 60.0 * (-t * 60.0).exp()), dec(38.0), sin), 0.0, 0.8); a }
        "knock" => { let mut a = vec![]; for i in 0..3 { mix(&mut a, &tone(0.12, |t| k * (165.0 + 90.0 * (-t * 80.0).exp()), dec(38.0), |p| sin(p) + 0.4 * sin(p * 2.7)), i as f32 * 0.17, 0.8) } verb = 0.15; a }
        "door" => { verb = 0.3; let mut a = air(0.28, r, |t| k * (500.0 + 700.0 * t), 5.0, |t| hump(0.28, 0.5)(t) * 0.25); mix(&mut a, &tone(0.4, |t| k * (52.0 + 90.0 * (-t * 40.0).exp()), dec(13.0), sin), 0.25, 1.0); mix(&mut a, &lp(air(0.15, r, |_| 700.0, 0.5, dec(38.0)), 2000.0), 0.25, 0.8); a }
        "paper" | "pageTurn" => { let d = l(if name == "paper" { 0.5 } else { 0.38 }); let s = r.f() * 40.0; air(d, r, |t| k * (3300.0 + 1800.0 * (t * 21.0 + s).sin()), 0.7, move |t| hump(d, 0.35)(t) * (0.6 + 0.4 * (t * 90.0 + s).sin() * (t * 37.0).cos())) }
        "scribble" => { let d = l(0.7); air(d, r, |t| k * (2300.0 + 900.0 * (t * 44.0).sin()), 1.8, move |t| ((t * 44.0).sin().abs() * 0.8 + 0.2) * (t * 40.0).min(1.0) * ((d - t) * 20.0).min(1.0) * 0.5) }
        "splash" => { verb = 0.2; let mut a = air(0.9, r, |t| k * (900.0 + 2600.0 * (-t * 6.0).exp()), 0.5, dec(5.5)); for _ in 0..9 { let f = 500.0 + 900.0 * r.f(); mix(&mut a, &tone(0.1, |t| k * f * (1.0 + t * 7.0), dec(38.0), sin), 0.1 + 0.6 * r.f(), 0.16) } a }
        "fire" => { let d = l(1.0); lp(air(d, r, |t| k * (300.0 + 500.0 * (-t * 3.0).exp()), 0.4, move |t| (t * 9.0).min(1.0) * (1.0 - t / d).powf(1.4)), 2400.0) }
        "wind" => { let d = l(2.0); air(d, r, |t| k * (330.0 + 260.0 * (t * 2.1).sin()), 2.2, hump(d, 0.5)) }
        "thunder" => { let d = l(3.6); verb = 0.6; let s = r.f() * 9.0; let mut a = lp(air(d, r, |_| 110.0 * k, 0.35, move |t| (t * 40.0).min(1.0) * (-t * 1.1).exp() * ((d - t) * 2.0).min(1.0) * (0.6 + 0.4 * (t * 9.0 + s).sin() * (t * 4.3).cos())), 260.0); mix(&mut a, &air(0.25, r, |_| 1700.0, 0.4, dec(18.0)), 0.0, 0.3); a.iter_mut().for_each(|v| *v = (*v * 4.0).tanh()); a }
        "explosion" => { verb = 0.4; let mut a = lp(air(2.2, r, |t| k * (120.0 + 900.0 * (-t * 7.0).exp()), 0.35, dec(2.4)), 1800.0); mix(&mut a, &tone(1.6, |t| k * (32.0 + 100.0 * (-t * 9.0).exp()), dec(2.6), sin), 0.0, 1.0); a.iter_mut().for_each(|v| *v = (*v * 2.6).tanh()); a }
        "engine" => { let d = l(2.2); pan = 0.9; lp(tone(d, |t| k * (92.0 - 24.0 * ((t / d - 0.5) * 9.0).tanh()), move |t| hump(d, 0.5)(t) * (0.8 + 0.2 * (t * 170.0).sin()), saw), 900.0) }
        "bird" => { verb = 0.25; let mut a = vec![]; let m = 2 + (r.f() * 3.0) as usize; for i in 0..m { let (f, w) = (2500.0 + 1500.0 * r.f(), 25.0 + 40.0 * r.f()); mix(&mut a, &tone(0.13, |t| k * (f + 700.0 * (t * w * 3.0).sin()), hump(0.13, 0.3), sin), i as f32 * 0.17, 0.4) } a }
        "heartbeat" => { let mut a = vec![]; for (at, g) in [(0.0, 1.0), (0.27, 0.7), (1.0, 1.0), (1.27, 0.7)] { mix(&mut a, &tone(0.25, |t| k * (46.0 + 34.0 * (-t * 30.0).exp()), dec(17.0), sin), at, g) } a }
        "crowd" | "applause" => { let d = l(2.2); verb = 0.3; let mut a = vec![0.0; n(d)]; if name == "crowd" { for _ in 0..34 { let (f, v, s) = (180.0 + 420.0 * r.f(), 0.8 + r.f(), 0.25 * r.f()); let w = d - s; mix(&mut a, &tone(w, |t| k * f * (1.0 + 0.22 * (t * v * 2.6).sin()), move |t| hump(w, 0.3)(t) * 0.05, saw), s, 1.0) } a = lp(a, 1900.0) } else { for _ in 0..(d * 190.0) as usize { let (t, f) = (r.f() * (d - 0.06), 900.0 + 1300.0 * r.f()); let g = hump(d, 0.3)(t); mix(&mut a, &air(0.03, r, |_| k * f, 1.2, dec(150.0)), t, 0.3 * g) } } a }
        "shimmer" => { verb = 0.5; let mut a = vec![]; for i in 0..18 { let f = 1500.0 * 1.09f32.powi(i) * (1.0 + 0.02 * r.n()); mix(&mut a, &tone(0.7, |_| f * k, dec(7.0), sin), i as f32 * 0.036, 0.13) } a }
        "spring" => tone(0.8, |t| k * (240.0 + 150.0 * (t * 62.0).sin() * (-t * 3.0).exp()), dec(5.0), |p| sin(p) + 0.3 * sin(p * 3.0)),
        "slideWhistle" => { let d = l(0.7); tone(d, |t| k * (480.0 + 900.0 * (t / d).powf(1.4)) * (1.0 + 0.012 * (t * 38.0).sin()), move |t| (t * 30.0).min(1.0) * ((d - t) * 20.0).min(1.0) * 0.6, |p| sin(p) + 0.12 * sin(p * 2.0)) }
        "squeak" => tone(0.2, |t| k * (850.0 + 900.0 * (t * 16.0).sin()), hump(0.2, 0.4), |p| sin(p) * 0.6 + 0.25 * sin(p * 2.0)),
        "vinyl" => air(0.45, r, |t| k * (900.0 + 1900.0 * (t * 21.0).sin().abs()), 3.4, |t| hump(0.45, 0.2)(t) * (0.4 + 0.6 * (t * 21.0).sin().abs())),
        "hum" => { let d = l(1.5); tone(d, |_| 60.0 * k, move |t| (t * 8.0).min(1.0) * ((d - t) * 8.0).min(1.0) * 0.5, |p| sin(p) + 0.5 * sin(p * 2.0) + 0.3 * sin(p * 5.0)) }
        _ => return None,
    };
    let tail = if verb > 0.0 { n(0.6 + verb * 2.4) } else { 0 };
    let m = x.len();
    let mut b = Buf::new(m + tail);
    for (i, v) in x.iter().enumerate() {
        // Moving sounds travel from left to right.
        let p = ((i as f32 / m as f32) * 2.0 - 1.0) * pan;
        b.l[i] = v * (1.0 - p.max(0.0) * 0.8);
        b.r[i] = v * (1.0 + p.min(0.0) * 0.8);
    }
    if verb > 0.0 {
        b = reverb(&b, 0.55 + verb * 0.4, 0.35, verb);
    }
    let g = 0.7 / b.peak().max(1e-6);
    b.gain(g);
    b.fade(0.001, 0.012);
    Some(b)
}

pub fn ambience(name: &str, secs: f64, seed: u64) -> Option<Buf> {
    if !AMBIENCE.iter().any(|a| a.0 == name) {
        return None;
    }
    let m = (secs * SR as f64) as usize;
    let mut b = Buf::new(m);
    // Two decorrelated noise beds make the sound wide.
    let bed = |b: &mut Buf, f: f32, q: f32, g: f32, slow: f32, depth: f32| {
        for (c, ch) in [&mut b.l, &mut b.r].into_iter().enumerate() {
            let mut r = Rng(seed ^ (c as u64 * 991 + f as u64));
            let mut fl = Biquad::band(f, q);
            for (i, v) in ch.iter_mut().enumerate() {
                let t = i as f64 / SR as f64;
                if i % 256 == 0 { fl.retune(Biquad::band(f * (1.0 + 0.35 * depth * vf_core::noise1(seed ^ c as u64, t * slow as f64) as f32), q)) }
                let a = 1.0 + depth * vf_core::noise1(seed ^ 77, t * slow as f64) as f32;
                *v += fl.run(r.n()) * g * (1.0 + q) * a;
            }
        }
    };
    let ev = |b: &mut Buf, s: &str, rate: f64, g: f32, lo: f64, hi: f64| {
        let mut r = Rng(seed ^ s.len() as u64 ^ (rate * 100.0) as u64);
        let mut t = r.f() as f64 / rate;
        while t < secs {
            if let Some(x) = make(s, r.0, lo + (hi - lo) * r.f() as f64, None) { b.add(&x, (t * SR as f64) as isize, g * (0.4 + 0.6 * r.f()), r.n() * 0.8) }
            t += (0.3 + 1.4 * r.f() as f64) / rate;
        }
    };
    let hum = |b: &mut Buf, f: f32, g: f32| for i in 0..m { let t = i as f32 / SR as f32; let a = 1.0 + 0.2 * (t * 0.7).sin(); let v = ((t * f).fract() * TAU).sin() + 0.4 * ((t * f * 2.01).fract() * TAU).sin() + 0.2 * ((t * f * 3.02).fract() * TAU).sin(); b.l[i] += v * g * a; b.r[i] += v * g * (2.0 - a) };
    match name {
        "room" => { bed(&mut b, 180.0, 0.4, 0.03, 0.2, 0.2); hum(&mut b, 60.0, 0.003) }
        "wind" => { bed(&mut b, 340.0, 1.5, 0.12, 0.35, 0.7); bed(&mut b, 900.0, 2.2, 0.025, 0.6, 0.9) }
        "rain" => { bed(&mut b, 5200.0, 0.35, 0.07, 0.3, 0.15); bed(&mut b, 900.0, 0.4, 0.04, 0.2, 0.2); ev(&mut b, "plop", 5.0, 0.03, 1.4, 3.0) }
        "ocean" => { bed(&mut b, 420.0, 0.4, 0.14, 0.16, 0.95); bed(&mut b, 2600.0, 0.4, 0.045, 0.16, 0.98) }
        "forest" => { bed(&mut b, 2400.0, 0.5, 0.022, 0.4, 0.7); bed(&mut b, 300.0, 0.6, 0.03, 0.2, 0.5); ev(&mut b, "bird", 0.55, 0.09, 0.8, 1.5) }
        "night" => { bed(&mut b, 260.0, 0.5, 0.03, 0.2, 0.4); for i in 0..m { let t = i as f32 / SR as f32; let g = |p: f32, f: f32| ((t * f).fract() * TAU).sin() * ((t * 31.0 + p).sin().max(0.0)) * ((t * 1.1 + p).sin().max(0.0)); b.l[i] += g(0.0, 4300.0) * 0.022; b.r[i] += g(2.1, 4550.0) * 0.022 } }
        "city" => { bed(&mut b, 130.0, 0.5, 0.14, 0.25, 0.4); bed(&mut b, 700.0, 0.5, 0.025, 0.4, 0.5); ev(&mut b, "engine", 0.3, 0.08, 0.7, 1.4) }
        "space" => { hum(&mut b, 41.0, 0.08); hum(&mut b, 61.7, 0.035); bed(&mut b, 220.0, 2.5, 0.04, 0.12, 0.8) }
        "fire" => { bed(&mut b, 240.0, 0.4, 0.09, 0.9, 0.4); ev(&mut b, "tap", 11.0, 0.07, 1.0, 3.2) }
        "cafe" => { bed(&mut b, 420.0, 1.0, 0.05, 2.4, 0.45); bed(&mut b, 800.0, 1.3, 0.025, 3.1, 0.6); ev(&mut b, "ding", 0.3, 0.016, 1.3, 2.4) }
        "lab" => { hum(&mut b, 100.0, 0.014); bed(&mut b, 1300.0, 0.5, 0.012, 0.1, 0.1); ev(&mut b, "beep", 0.4, 0.02, 1.2, 1.8) }
        "river" => { bed(&mut b, 1300.0, 0.5, 0.06, 0.8, 0.3); bed(&mut b, 3500.0, 0.6, 0.02, 1.3, 0.4); ev(&mut b, "plop", 7.0, 0.05, 0.6, 1.6) }
        "cave" => { bed(&mut b, 150.0, 1.4, 0.06, 0.15, 0.6); ev(&mut b, "plop", 0.8, 0.16, 0.8, 1.8); b = reverb(&b, 0.95, 0.3, 0.8) }
        "factory" => { hum(&mut b, 50.0, 0.035); bed(&mut b, 500.0, 0.5, 0.045, 1.7, 0.4); ev(&mut b, "thud", 1.6, 0.13, 0.9, 1.3) }
        _ => { bed(&mut b, 120.0, 0.8, 0.14, 0.2, 0.6); ev(&mut b, "plop", 1.2, 0.05, 0.4, 0.8) }
    }
    let p = b.peak();
    if p > 0.9 { b.gain(0.9 / p) }
    Some(b)
}
