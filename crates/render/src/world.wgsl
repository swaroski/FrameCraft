struct U {
  cam: array<vec4f, 4>, // pos+tan(fov/2), right+aperture, up+focus, forward+time
  a: vec4f,             // width, height, sample, samples
  b: vec4f,             // seed, exposure, max distance, fog density
  fog: vec4f,           // colour, height
  top: vec4f,           // colour, kind
  hor: vec4f,           // colour, stars
  gnd: vec4f,           // colour, clouds
  sun: vec4f,           // direction, strength
  sunc: vec4f,          // colour, ambient
  m: vec4f,             // nebula, volumetrics, transparent, bounces
  bh0: vec4f,           // position, radius (0 is off)
  bh1: vec4f,           // inner, outer, brightness, spin
  bh2: vec4f,           // colour, tilt
  d: array<vec4f, /*N*/>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var vol: texture_3d<f32>;

const PI = 3.14159265;
var<private> g_px: vec2u;
var<private> g_dim: u32;
var<private> g_rd: vec3f;
var<private> g_edge: f32;
var<private> l_q: vec3f;
var<private> l_c: vec2f;
var<private> l_e: f32;

fn pcg(v: vec3u) -> vec3u {
  var x = v * 1664525u + 1013904223u;
  x.x += x.y * x.z; x.y += x.z * x.x; x.z += x.x * x.y;
  x ^= x >> vec3u(16u);
  x.x += x.y * x.z; x.y += x.z * x.x; x.z += x.x * x.y;
  return x;
}
// Per-pixel random offset plus a low-discrepancy sequence over samples.
fn rnd2() -> vec2f {
  g_dim += 1u;
  let h = vec2f(pcg(vec3u(g_px, g_dim * 7919u + u32(u.b.x))).xy) / 4294967296.0;
  return fract(h + u.a.z * vec2f(0.7548776662, 0.5698402910));
}
fn h21(p: vec2f) -> f32 { return f32(pcg(vec3u(bitcast<u32>(i32(p.x)), bitcast<u32>(i32(p.y)), 77u)).x) / 4294967296.0; }
fn h22(p: vec2f) -> vec2f { return vec2f(pcg(vec3u(bitcast<u32>(i32(p.x)), bitcast<u32>(i32(p.y)), 91u)).xy) / 4294967296.0; }
fn h31(p: vec3f) -> f32 { return f32(pcg(vec3u(bitcast<u32>(i32(p.x)), bitcast<u32>(i32(p.y)), bitcast<u32>(i32(p.z)))).x) / 4294967296.0; }
fn n3(p: vec3f) -> f32 {
  let i = floor(p); let f = p - i; let w = f * f * (3.0 - 2.0 * f);
  return mix(mix(mix(h31(i), h31(i + vec3f(1,0,0)), w.x), mix(h31(i + vec3f(0,1,0)), h31(i + vec3f(1,1,0)), w.x), w.y),
             mix(mix(h31(i + vec3f(0,0,1)), h31(i + vec3f(1,0,1)), w.x), mix(h31(i + vec3f(0,1,1)), h31(i + vec3f(1,1,1)), w.x), w.y), w.z);
}
fn n2(p: vec2f) -> f32 {
  let i = floor(p); let f = p - i; let w = f * f * (3.0 - 2.0 * f);
  return mix(mix(h21(i), h21(i + vec2f(1,0)), w.x), mix(h21(i + vec2f(0,1)), h21(i + vec2f(1,1)), w.x), w.y);
}
fn fbm3(q: vec3f, o: i32) -> f32 {
  var p = q; var a = 0.5; var v = 0.0; var s = 0.0;
  for (var i = 0; i < o; i++) { v += a * n3(p); s += a; a *= 0.5; p = p.zxy * 2.03 + 11.7; }
  return v / s;
}
fn fbm2(q: vec2f, o: i32) -> f32 {
  var p = q; var a = 0.5; var v = 0.0; var s = 0.0;
  for (var i = 0; i < o; i++) { v += a * n2(p); s += a; a *= 0.5; p = vec2f(p.x * 1.6 + p.y * 1.2, p.y * 1.6 - p.x * 1.2) + 5.3; }
  return v / s;
}

// ---- solids: p in object space, s = size, r = rounding
fn sBox(p: vec3f, s: vec3f) -> f32 { let q = abs(p) - s; return length(max(q, vec3f(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0); }
fn sCyl(p: vec3f, s: vec3f) -> f32 { let d = abs(vec2f(length(p.xz), p.y)) - s.xy; return min(max(d.x, d.y), 0.0) + length(max(d, vec2f(0.0))); }
fn sCone(p: vec3f, s: vec3f) -> f32 {
  let q = vec2f(length(p.xz), p.y + s.y); let h = 2.0 * s.y;
  let n = normalize(vec2f(h, s.x)); let e = dot(q - vec2f(0.0, h), n);
  let along = clamp(dot(q - vec2f(s.x, 0.0), normalize(vec2f(-s.x, h))) / length(vec2f(s.x, h)), 0.0, 1.0);
  let side = length(q - mix(vec2f(s.x, 0.0), vec2f(0.0, h), along));
  let base = select(length(vec2f(max(q.x - s.x, 0.0), q.y)), abs(q.y), q.x < s.x);
  let d = min(side, base);
  return select(d, -d, e < 0.0 && q.y > 0.0);
}
fn sTorus(p: vec3f, s: vec3f) -> f32 { return length(vec2f(length(p.xz) - s.x, p.y)) - s.y; }
fn sCap(p: vec3f, s: vec3f) -> f32 { return length(vec3f(p.x, p.y - clamp(p.y, -s.y, s.y), p.z)) - s.x; }
fn sEll(p: vec3f, s: vec3f) -> f32 { let a = length(p / s); let b = length(p / (s * s)); return a * (a - 1.0) / max(b, 1e-5); }
fn sHex(p0: vec3f, s: vec3f) -> f32 {
  let k = vec3f(-0.8660254, 0.5, 0.57735); var p = abs(p0.xzy);
  let t = 2.0 * min(dot(k.xy, p.xy), 0.0); p = vec3f(p.xy - t * k.xy, p.z);
  let d = vec2f(length(p.xy - vec2f(clamp(p.x, -k.z * s.x, k.z * s.x), s.x)) * sign(p.y - s.x), p.z - s.y);
  return min(max(d.x, d.y), 0.0) + length(max(d, vec2f(0.0)));
}
fn sOct(p0: vec3f, s: vec3f) -> f32 { let p = abs(p0) / s; return (p.x + p.y + p.z - 1.0) * 0.57735 * min(s.x, min(s.y, s.z)); }
fn sLink(p: vec3f, s: vec3f) -> f32 { let q = vec3f(p.x, max(abs(p.y) - s.x, 0.0), p.z); return length(vec2f(length(q.xy) - s.y, q.z)) - s.z; }
fn sGear(p: vec3f, s: vec3f) -> f32 {
  let n = max(round(s.z), 3.0); let a = atan2(p.z, p.x); let r = length(p.xz);
  let k = 2.0 * PI / n; let q = (fract(a / k) - 0.5) * k * r;
  let tooth = max(abs(q) - 0.27 * k * s.x * (1.6 - 0.6 * r / s.x), r - s.x);
  let ring = min(tooth, r - s.x * (1.0 - 1.5 / n));
  let d = vec2f(max(ring, s.x * 0.22 - r), abs(p.y) - s.y);
  return (min(max(d.x, d.y), 0.0) + length(max(d, vec2f(0.0)))) * 0.8;
}
fn sTower(p: vec3f, s: vec3f, c: vec2f) -> f32 {
  let r = h22(c + 3.0); let h = s.y; let y = p.y + h;
  let a = 0.55 + 0.3 * r.x; let b = 0.62 + 0.25 * r.y;
  var d = sBox(vec3f(p.x, y - h * a, p.z), vec3f(s.x, h * a, s.z));
  d = min(d, sBox(vec3f(p.x, y - h * 0.93, p.z), vec3f(s.x * b, h * 0.93, s.z * b)));
  d = min(d, sBox(vec3f(p.x, y - h, p.z), vec3f(s.x * b * 0.5, h, s.z * b * 0.5)));
  if (r.x > 0.55) { d = min(d, sCyl(vec3f(p.x, y - h * 1.12, p.z), vec3f(s.x * 0.035, h * 1.12, 0.0))); }
  return d;
}
fn terrH(p: vec2f, s: vec3f) -> f32 {
  let q = p / s.x; var h = fbm2(q, 5); h = h * h * 1.7;
  return (h - 0.3) * s.y;
}
fn sTerrain(p: vec3f, s: vec3f) -> f32 { return (p.y - terrH(p.xz, s)) * 0.55; }
fn oceanH(p: vec2f, s: vec3f) -> f32 {
  let t = u.cam[3].w * s.z; var h = 0.0; var a = 0.46; var k = 6.2832 / s.x;
  // Bent crests and calmer patches, or a few sines line up into a grid.
  let g = p / (s.x * 2.7) + t * 0.05; let b = vec2f(n2(g), n2(g + 37.0)) - 0.5;
  var q = p + b * s.x * 2.2; let calm = 0.65 + 0.7 * n2(p / (s.x * 6.0) - t * 0.03);
  for (var i = 0; i < 7; i++) {
    // Waves run around the wind instead of in every direction.
    let r = 0.5 + 1.15 * sin(f32(i) * 2.4 + 0.3); let d = vec2f(cos(r), sin(r));
    let x = dot(q, d) * k + t * sqrt(k) * 1.8 + f32(i) * 1.9; let w = exp(sin(x) - 1.0);
    h += w * a; q -= d * w * cos(x) * a * 0.35 / k;
    a *= 0.6; k *= 1.57;
  }
  return (h * calm - 0.5) * s.y;
}
fn sOcean(p: vec3f, s: vec3f) -> f32 { return (p.y - oceanH(p.xz, s)) * 0.7; }
fn tile(q: vec2f, o: u32) -> f32 {
  let e = u.d[o]; let n = u.d[o + 1u];
  let c = clamp(q, e.xy - e.zw, e.xy + e.zw);
  let uv = (c - e.xy + e.zw) / (2.0 * e.zw);
  let v = (n.x + mix(0.5 / n.z, 1.0 - 0.5 / n.z, 1.0 - uv.y)) / n.y;
  return textureSampleLevel(atlas, smp, vec2f(mix(0.5 / n.z, 1.0 - 0.5 / n.z, uv.x), v), 0.0).x + length(q - c);
}
fn sExtrude(p: vec3f, s: vec3f, r: f32, o: u32) -> f32 {
  let w = vec2f(tile(p.xy, o), abs(p.z) - s.z) + r;
  return min(max(w.x, w.y), 0.0) + length(max(w, vec2f(0.0))) - r;
}
fn sLathe(p: vec3f, o: u32) -> f32 { return tile(vec2f(length(p.xz), p.y), o); }
// A model's distance volume. Outside its box, the way to the box and on to the surface is a safe step.
fn sMesh(p0: vec3f, o: u32) -> f32 {
  let e = u.d[o]; let n = u.d[o + 1u]; let p = p0 / n.y; let c = clamp(p, -e.xyz, e.xyz); let r = p - c;
  let d = textureSampleLevel(vol, smp, ((c + e.xyz) / e.w + 0.5 + vec3f(0.0, 0.0, n.x)) / vec3f(textureDimensions(vol)), 0.0).x;
  return select(d, sqrt(dot(r, r) + d * d), dot(r, r) > 0.0) * n.y * 0.9;
}
fn smin(a: f32, b: f32, k: f32) -> f32 { let h = max(k - abs(a - b), 0.0) / max(k, 1e-4); return min(a, b) - h * h * k * 0.25; }
fn xf(p: vec3f, o: u32) -> vec3f { let q = vec4f(p, 1.0); return vec3f(dot(u.d[o], q), dot(u.d[o + 1u], q), dot(u.d[o + 2u], q)); }
fn rotY(p: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(p.x * c - p.z * s, p.y, p.x * s + p.z * c); }

// Finds the repeat cell. Returns (local position, height factor); factor 0 is empty.
fn cell(q0: vec3f, o: u32, r: u32, bound: f32) -> vec4f {
  let e = u.d[r]; let k = u.d[r + 1u]; let g = u.d[r + 2u];
  var q = q0;
  if (q.y > bound) { return vec4f(0.0, q.y - bound, 0.0, -1.0); }
  let row = round(q.z / e.y);
  let dir = select(1.0, -1.0, (i32(row) & 1) != 0);
  q.x += g.x * u.cam[3].w * dir;
  var c = vec2f(round(q.x / e.x), row);
  var lo = (c - 0.5) * e.xy; var hi = (c + 0.5) * e.xy;
  for (var i = 0; i < 2; i++) {
    let n = e[i + 2];
    if (n > 0.0) {
      c[i] = clamp(c[i], -n, n); lo[i] = (c[i] - 0.5) * e[i]; hi[i] = (c[i] + 0.5) * e[i];
      if (c[i] >= n) { hi[i] = 1e6; } if (c[i] <= -n) { lo[i] = -1e6; }
    }
  }
  let rd = vec3f(dot(u.d[o].xyz, g_rd), dot(u.d[o + 1u].xyz, g_rd), dot(u.d[o + 2u].xyz, g_rd));
  let ex = select(lo - q.xz, hi - q.xz, rd.xz > vec2f(0.0)) / select(rd.xz, vec2f(1e-6), abs(rd.xz) < vec2f(1e-6));
  g_edge = min(g_edge, max(min(abs(ex.x), abs(ex.y)), 0.0) + 0.004);
  l_c = c;
  let h = h22(c); let h2 = h22(c + 517.0);
  if (h.x < k.w || abs(c.x * e.x) < g.y) { return vec4f(0.0); }
  q.x -= c.x * e.x + (h2.x - 0.5) * k.z * e.x * 0.5; q.z -= c.y * e.y + (h2.y - 0.5) * k.z * e.y * 0.5;
  if (g.z > 0.5) { q = rotY(q, h.y * 6.2832); }
  return vec4f(q, mix(k.x, k.y, h.y * h.y * 0.4 + h.y * 0.6));
}
/*MAP*/

fn normal(p: vec3f, e: f32) -> vec3f {
  var n = vec3f(0.0);
  for (var i = 0u; i < 4u; i++) {
    let k = vec3f(vec3u((i + 3u) >> 1u & 1u, i >> 1u & 1u, i & 1u)) * 2.0 - 1.0;
    n += k * map(p + k * e);
  }
  return normalize(n);
}
fn march(ro: vec3f, rd: vec3f, tmax: f32, steps: i32) -> f32 {
  var t = 0.0; g_rd = rd;
  for (var i = 0; i < steps; i++) {
    g_edge = 1e5;
    let d = map(ro + rd * t);
    if (abs(d) < 0.0004 + t * 0.0005) { return t; }
    t += min(d, g_edge);
    if (t > tmax) { return -1.0; }
  }
  return select(-1.0, t, map(ro + rd * t) < 0.02 * (1.0 + t * 0.05));
}
fn vis(p: vec3f, l: vec3f, tmax: f32) -> f32 {
  var t = 0.004; g_rd = l;
  for (var i = 0; i < 72; i++) {
    g_edge = 1e5;
    let d = map(p + l * t);
    if (d < 0.0006 + t * 0.0004) { return 0.0; }
    t += min(max(d, 0.002), g_edge);
    if (t > tmax) { return 1.0; }
  }
  return 1.0;
}
fn occl(p: vec3f, n: vec3f, s: f32) -> f32 {
  var o = 0.0; var w = 1.0; let j = 0.6 + 0.8 * rnd2().x;
  for (var i = 1; i <= 5; i++) { let h = s * 0.11 * f32(i * i) * 0.45 * j; o += max(h - map(p + n * h), 0.0) * w / s; w *= 0.72; }
  return clamp(1.0 - 1.5 * o, 0.0, 1.0);
}
fn basis(n: vec3f) -> mat3x3f {
  let s = select(-1.0, 1.0, n.z >= 0.0); let a = -1.0 / (s + n.z); let b = n.x * n.y * a;
  return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}

fn stars(d: vec3f, amt: f32) -> vec3f {
  var c = vec3f(0.0);
  for (var i = 0; i < 2; i++) {
    let s = 90.0 + 130.0 * f32(i); let a = abs(d); var f: vec3f;
    if (a.x > a.y && a.x > a.z) { f = vec3f(d.yz / a.x, sign(d.x)); } else if (a.y > a.z) { f = vec3f(d.xz / a.y, 3.0 * sign(d.y)); } else { f = vec3f(d.xy / a.z, 5.0 * sign(d.z)); }
    let g = f.xy * s; let id = floor(g); let h = h31(vec3f(id, f.z * 7.0 + f32(i)));
    let o = (h22(id + f.z * 31.0) - 0.5) * 0.7; let r = length(fract(g) - 0.5 - o);
    let b = smoothstep(1.0 - 0.09 * amt, 1.0, h);
    let tint = mix(vec3f(1.0, 0.78, 0.6), vec3f(0.7, 0.83, 1.0), h22(id + 9.0).x);
    c += tint * b * b * 3.2 * exp(-r * r * 60.0);
  }
  return c;
}
fn sky(d: vec3f, full: bool) -> vec3f {
  let k = u.top.w; let y = d.y;
  var c = mix(u.hor.rgb, u.top.rgb, pow(clamp(y, 0.0, 1.0), select(0.55, 0.8, k == 1.0)));
  c = mix(c, u.gnd.rgb, smoothstep(0.0, -0.22, y));
  let s = max(dot(d, u.sun.xyz), 0.0);
  if (k == 1.0) {
    // Studio: a large overhead softbox and two strips, for clean product reflections.
    let o = smoothstep(0.62, 0.9, y) * 1.6;
    let a = atan2(d.x, d.z);
    let st = smoothstep(0.24, 0.1, abs(a - 1.35)) + smoothstep(0.17, 0.08, abs(a + 1.6)) * 0.7;
    return (c + vec3f(o) + vec3f(st * smoothstep(-0.05, 0.1, y) * smoothstep(0.85, 0.55, y) * 2.2)) * u.sunc.w;
  }
  if (k == 2.0 || k == 3.0 || k == 0.0) {
    c += u.sunc.rgb * u.sun.w * (0.09 * pow(s, 8.0) + 0.22 * pow(s, 90.0));
    if (full) { c += u.sunc.rgb * u.sun.w * 14.0 * smoothstep(0.99955, 0.9998, s); }
  }
  if (u.hor.w > 0.0 && y > -0.3) { c += stars(d, u.hor.w) * smoothstep(-0.05, 0.25, y + f32(k == 5.0)); }
  if (u.m.x > 0.0) {
    let q = d * 2.3; let w = fbm3(q + 4.0, 4); let n = fbm3(q * 1.4 + w * 2.2, 5);
    let band = exp(-pow(dot(d, normalize(vec3f(0.35, 0.8, -0.45))) * 2.3, 2.0));
    let v = pow(max(n - 0.33, 0.0) * 1.9, 1.7) * band;
    c += (mix(vec3f(0.1, 0.22, 0.75), vec3f(0.95, 0.3, 0.42), smoothstep(0.35, 0.65, w)) * v * 1.5 + vec3f(0.55, 0.5, 0.62) * v * v * 1.6) * u.m.x;
  }
  if (u.gnd.w > 0.0 && y > 0.015) {
    let p = d.xz / (y + 0.09) * 1.1 + u.cam[3].w * 0.006; let n = fbm2(p + fbm2(p * 1.7, 3) * 0.7, 5);
    let a = smoothstep(0.66 - u.gnd.w * 0.3, 0.92 - u.gnd.w * 0.18, n) * smoothstep(0.015, 0.2, y);
    let l = u.hor.rgb * 0.85 + u.sunc.rgb * u.sun.w * (0.16 + 0.35 * pow(s, 6.0));
    c = mix(c, l * (1.12 - 0.5 * smoothstep(0.6, 1.0, n)), a * 0.92);
  }
  return c * u.sunc.w;
}
fn irr(n: vec3f) -> vec3f {
  let g = mix(mix(u.hor.rgb, u.top.rgb, max(n.y, 0.0)), u.gnd.rgb, max(-n.y, 0.0) * 0.8 + 0.1);
  let st = select(0.0, 0.75 * max(n.y, 0.0) + 0.25, u.top.w == 1.0);
  return (g + st) * u.sunc.w;
}

struct Mat { c: vec3f, r: f32, metal: f32, e: vec3f, coat: f32, glass: f32, ior: f32, n: vec3f }
fn hgt(k: i32, q: vec3f) -> f32 {
  switch k {
    case 5: { return n2(vec2f(q.x * 3.0, q.y * 160.0 + q.z * 160.0)); }
    case 8: { let r = floor(q.y * 2.0); let f = abs(fract(vec2f(q.x + q.z + 0.5 * fract(r * 0.5) * 1.0, q.y * 2.0)) - 0.5); return smoothstep(0.5, 0.44, max(f.x, f.y)) + 0.25 * n3(q * 9.0); }
    case 9: { let f = abs(fract(q.xz + q.yy * 0.5) - 0.5); return smoothstep(0.495, 0.465, max(f.x, f.y)); }
    case 10: { return fbm3(vec3f(q.x, u.cam[3].w * 0.6, q.z) * 2.0, 4); }
    case 11: { return 0.5 + 0.5 * sin(q.x * 9.0 + fbm3(q * 1.3, 3) * 9.0); }
    case 17: { return fbm3(q * 7.0, 3); }
    default: { return fbm3(q * 3.0, 5); }
  }
}
fn material(id: u32, q0: vec3f, n0: vec3f, c: vec2f, t: f32) -> Mat {
  let o = /*M*/u + id * 5u; let a = u.d[o]; let b = u.d[o + 1u]; let e = u.d[o + 2u]; let g = u.d[o + 3u]; let k = i32(u.d[o + 4u].x);
  var m = Mat(a.rgb, a.w, b.w, e.rgb, e.w, g.x, g.y, n0);
  let q = q0 / g.z; let c2 = b.rgb; let nl = abs(n0);
  // Face coordinates chosen by the dominant normal axis.
  let f = select(select(q.xy, q.xz, nl.y > 0.6), q.zy, nl.x > max(nl.y, nl.z));
  switch k {
    case 1: { m.c = mix(a.rgb, c2, smoothstep(0.35, 0.65, fbm3(q * 2.0, 4))); }
    case 2: { let s = (i32(floor(f.x)) + i32(floor(f.y))) & 1; m.c = select(a.rgb, c2, s == 1); }
    case 3: { let w = 0.02 + 0.0012 * t; let d = abs(fract(f + 0.5) - 0.5); let l = 1.0 - smoothstep(w * 0.6, w, min(d.x, d.y)); m.c = mix(a.rgb, c2, l); m.e *= l; }
    case 4: {
      if (nl.y < 0.6) {
        let w = vec2f(f.x * 2.2, f.y * 1.5); let i = floor(w); let r = fract(w) - 0.5;
        let on = h31(vec3f(i + c * 37.0, floor(nl.x + 0.5))); let bl = h31(vec3f(floor(i / vec2f(3.0, 1.0)), c.x + c.y * 13.0));
        let win = smoothstep(0.40, 0.36, abs(r.x)) * smoothstep(0.36, 0.32, abs(r.y));
        let far = smoothstep(160.0, 40.0, t);
        let lit = step(0.52, on * 0.6 + bl * 0.4);
        m.c = mix(a.rgb, vec3f(0.02, 0.025, 0.035), win * far); m.r = mix(a.w, 0.08, win * far);
        m.e = mix(e.rgb * 0.18, e.rgb * win * lit * (0.35 + 1.1 * h31(vec3f(i.yx, c.x + 3.0))), far);
        m.e = mix(m.e, m.e * c2 * 2.0, step(0.86, on));
      } else { m.e = vec3f(0.0); }
    }
    case 5: { m.r = clamp(a.w + (hgt(5, q) - 0.5) * 0.25, 0.03, 1.0); m.c = a.rgb * (0.92 + 0.16 * hgt(5, q)); }
    case 6: { let v = q * vec3f(1.0, 0.22, 1.0); let r = length(v.xz + (fbm3(v * 1.5, 3) - 0.5) * 0.7) * 7.0; let g0 = fract(r); m.c = mix(a.rgb, c2, smoothstep(0.1, 0.9, g0) * 0.8 + 0.2 * n2(vec2f(f.x * 40.0, f.y * 2.0))); }
    case 7: { let v = abs(sin((q.x + q.y * 0.6) * 2.4 + fbm3(q * 1.7, 5) * 8.0)); m.c = mix(c2, a.rgb, pow(v, 0.32)); }
    case 8: { let h = hgt(8, q); m.c = mix(c2, a.rgb * (0.8 + 0.4 * h21(floor(vec2f(q.x + q.z, q.y * 2.0)))), smoothstep(0.3, 0.9, h)); }
    case 9: { let i = floor(q.xz + q.yy * 0.5 + 0.0); m.c = a.rgb * (0.86 + 0.2 * h21(i)); m.c = mix(c2, m.c, hgt(9, q)); m.r = a.w + 0.12 * (h21(i + 5.0) - 0.5); }
    case 10: { m.c = mix(a.rgb, c2, pow(fbm3(vec3f(q0.x, 0.0, q0.z) / g.z, 3), 2.0)); }
    case 11: { m.c = mix(a.rgb, c2, 0.35 * hgt(11, q) + 0.3 * n3(q * 60.0)); }
    case 12: { m.c = mix(a.rgb, c2, fbm2(q.xz * 3.0, 4)) * (0.65 + 0.6 * n2(q.xz * 46.0)); }
    case 13: { m.c = mix(a.rgb, c2, smoothstep(0.3, 0.7, fbm3(q * 2.2, 5))) * (0.7 + 0.6 * fbm3(q * 9.0, 3)); }
    case 14: { let s = smoothstep(0.5, 0.78, n0.y + (fbm3(q * 2.0, 4) - 0.5) * 0.5); m.c = mix(c2 * (0.6 + 0.8 * fbm3(q * 5.0, 4)), a.rgb, s); m.r = mix(0.9, a.w, s); }
    case 15: { m.c = select(a.rgb, c2, fract(f.x) > 0.5); }
    case 16: { m.c = select(a.rgb, c2, fract((f.x + f.y) * 0.7) > 0.5); }
    case 17: { m.c = a.rgb * (0.75 + 0.5 * hgt(17, q)); }
    case 18: {
      // Watch dial: minute track and hour marks on the local XY plane.
      let r = length(q.xy); let an = atan2(q.x, q.y) / 6.2832; let mi = abs(fract(an * 60.0 + 0.5) - 0.5) / 60.0 * 6.2832 * r; let ho = abs(fract(an * 12.0 + 0.5) - 0.5) / 12.0 * 6.2832 * r;
      let l = max(smoothstep(0.007, 0.004, mi) * step(0.90, r) * step(r, 0.95), smoothstep(0.024, 0.019, ho) * step(0.74, r) * step(r, 0.95));
      m.c = mix(a.rgb * (0.85 + 0.15 * cos(an * 12.566)), c2, l * step(0.5, nl.z)); m.metal = mix(b.w, 0.9, l); m.r = mix(a.w, 0.2, l);
    }
    default: {}
  }
  if (g.w > 0.0) {
    let ep = 0.012; let h = hgt(k, q);
    let gr = vec3f(hgt(k, q + vec3f(ep, 0, 0)) - h, hgt(k, q + vec3f(0, ep, 0)) - h, hgt(k, q + vec3f(0, 0, ep)) - h) / ep;
    m.n = normalize(n0 - (gr - n0 * dot(gr, n0)) * g.w * 0.12 * smoothstep(120.0, 20.0, t));
  }
  return m;
}
fn ggx(n: vec3f, v: vec3f, l: vec3f, r: f32, f0: vec3f) -> vec3f {
  let h = normalize(v + l); let a = max(r * r, 0.0025); let nh = max(dot(n, h), 0.0); let nl = max(dot(n, l), 0.0); let nv = max(dot(n, v), 1e-3);
  let q = nh * nh * (a * a - 1.0) + 1.0; let D = a * a / (PI * q * q); let k = a * 0.5;
  let V = 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
  return (f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0)) * D * V * nl;
}
fn hasCone(o: u32, L: vec3f) -> f32 { let c = dot(-L, u.d[o + 1u].xyz); let k = u.d[o + 1u].w; return smoothstep(k, mix(k, 1.0, 0.25), c); }
fn lights(p: vec3f, n: vec3f, v: vec3f, m: Mat, f0: vec3f, tail: bool) -> vec3f {
  var c = vec3f(0.0); let kd = m.c * (1.0 - m.metal) / PI;
  if (u.sun.w > 0.0 && dot(n, u.sun.xyz) > 0.0) {
    let r = rnd2(); let a = r.x * 6.2832; let l = normalize(u.sun.xyz + basis(u.sun.xyz) * vec3f(cos(a), sin(a), 0.0) * sqrt(r.y) * 0.018);
    let s = vis(p + n * 0.002, l, 90.0);
    c += s * u.sunc.rgb * u.sun.w * (kd * PI * max(dot(n, l), 0.0) + ggx(n, v, l, max(m.r, 0.06), f0));
  }
  for (var i = 0u; i < /*NL*/u; i++) {
    let o = /*L*/u + i * 3u; let P = u.d[o]; let C = u.d[o + 2u]; let r = rnd2(); var q: vec3f;
    if (C.w > 1.5) {
      let b = basis(u.d[o + 1u].xyz); q = P.xyz + b * vec3f((r - 0.5) * 2.0 * P.w, 0.0);
    } else { let z = 1.0 - 2.0 * r.x; let a = r.y * 6.2832; let s = sqrt(1.0 - z * z); q = P.xyz + vec3f(s * cos(a), s * sin(a), z) * P.w * 0.3; }
    let D = q - p; let d = length(D); let l = D / d; let nl = dot(n, l);
    if (nl <= 0.0) { continue; }
    var e = C.rgb / (d * d + 0.01);
    if (C.w > 1.5) { e *= max(dot(-l, u.d[o + 1u].xyz), 0.0); } else if (C.w > 0.5) { e *= hasCone(o, l); }
    if (max(e.x, max(e.y, e.z)) * nl < 0.0015) { continue; }
    if (u.d[o + 1u].w > -1.5 || C.w < 1.5) { e *= vis(p + n * 0.002, l, d - 0.02); }
    var sp = vec3f(0.0);
    // Glossy surfaces see area lights through their reflection ray instead.
    if (!(tail && C.w > 1.5 && m.r < 0.4)) { sp = ggx(n, v, l, max(m.r, 0.08), f0); }
    c += e * (kd * nl + sp);
  }
  return c;
}
fn softbox(ro: vec3f, rd: vec3f, tmax: f32) -> vec3f {
  var c = vec3f(0.0);
  for (var i = 0u; i < /*NL*/u; i++) {
    let o = /*L*/u + i * 3u; let C = u.d[o + 2u]; if (C.w < 1.5) { continue; }
    let P = u.d[o]; let n = u.d[o + 1u].xyz; let dn = dot(rd, n); if (dn >= -0.01) { continue; }
    let t = dot(P.xyz - ro, n) / dn; if (t < 0.0 || t > tmax) { continue; }
    let q = (ro + rd * t - P.xyz) * basis(n); let a = abs(q.xy) / P.w; let m = max(a.x, a.y);
    c += C.rgb / (4.0 * P.w * P.w) * smoothstep(1.0, 0.85, m) * (1.15 - 0.4 * dot(a, a) * 0.5);
  }
  return c;
}
fn fogAmt(ro: vec3f, rd: vec3f, t: f32) -> f32 {
  let H = u.fog.w; let k = rd.y / H; let b = u.b.w * exp(-max(ro.y, -H) / H);
  let od = select(b * t, b * (1.0 - exp(-clamp(t * k, -20.0, 40.0))) / k, abs(k) > 1e-5);
  return 1.0 - exp(-od);
}
fn fogCol(rd: vec3f) -> vec3f { return u.fog.rgb + u.sunc.rgb * u.sun.w * 0.16 * pow(max(dot(rd, u.sun.xyz), 0.0), 6.0); }
// Light scattered by drifting haze, with shadows from the sun and glow from lamps.
fn shafts(ro: vec3f, rd: vec3f, tm: f32) -> vec4f {
  let far = min(tm, 70.0); let n = 9; let dt = far / f32(n); let j = rnd2().x; var tr = 1.0; var c = vec3f(0.0);
  for (var i = 0; i < n; i++) {
    let t = (f32(i) + j) * dt; let p = ro + rd * t;
    let d = u.m.y * 0.045 * exp(-max(p.y, 0.0) / 9.0) * smoothstep(0.25, 0.8, fbm3(p * 0.16 + vec3f(u.cam[3].w * 0.12, 0.0, 0.0), 3)) * 2.2;
    if (d < 1e-5) { continue; }
    var l = u.fog.rgb * 0.35 + irr(vec3f(0.0, 1.0, 0.0)) * 0.12;
    if (u.sun.w > 0.0) { l += u.sunc.rgb * u.sun.w * vis(p, u.sun.xyz, 50.0) * (0.10 + 0.9 * pow(max(dot(rd, u.sun.xyz), 0.0), 8.0)); }
    for (var k = 0u; k < min(/*NL*/u, 4u); k++) {
      let o = /*L*/u + k * 3u; let D = u.d[o].xyz - p; let r2 = dot(D, D); let L = D / sqrt(r2);
      var e = u.d[o + 2u].rgb / (r2 + 0.3) * 0.08; if (u.d[o + 2u].w > 0.5 && u.d[o + 2u].w < 1.5) { e *= hasCone(o, L) * 4.0; }
      l += e;
    }
    let a = exp(-d * dt); c += tr * (1.0 - a) * l; tr *= a;
  }
  return vec4f(c, tr);
}

fn disc(p: vec3f, rs: f32, rd: vec3f, nrm: vec3f) -> vec4f {
  let r = length(p) / rs; if (r < u.bh1.x || r > u.bh1.y) { return vec4f(0.0); }
  let e = basis(nrm); let q = p * e; let a = atan2(q.y, q.x); let w = u.bh1.w * u.cam[3].w * 2.6 / pow(r, 1.5);
  let k = (r - u.bh1.x) / (u.bh1.y - u.bh1.x);
  // Two turbulence layers fade into each other so the shear never winds up.
  var n = 0.0;
  for (var i = 0; i < 2; i++) {
    let ph = fract(u.cam[3].w * 0.05 + 0.5 * f32(i)); let an = a + (ph - 0.5) * 20.0 * u.bh1.w * 2.6 / pow(r, 1.5);
    n += fbm3(vec3f(cos(an) * r * 0.55, sin(an) * r * 0.55, r * 3.4 + 7.0 * f32(i)), 5) * (1.0 - abs(ph * 2.0 - 1.0));
  }
  let v = normalize(cross(nrm, p)) * sign(u.bh1.w + 1e-4) * 0.72 / sqrt(r);
  let dop = pow(1.0 / (1.0 + dot(v, rd)), 3.2) * sqrt(max(1.0 - 1.0 / r, 0.0));
  let heat = pow(1.0 - k, 2.2);
  let col = mix(u.bh2.rgb * vec3f(1.0, 0.42, 0.2), mix(u.bh2.rgb, vec3f(1.0, 0.95, 0.88), heat * 0.8), heat * 0.75 + 0.25);
  let den = smoothstep(0.0, 0.06, k) * smoothstep(1.0, 0.45, k) * smoothstep(0.22, 0.75, n);
  return vec4f(col * dop * (0.35 + 3.6 * heat) * u.bh1.z * (0.3 + 1.5 * n), clamp(den * 1.35, 0.0, 0.97));
}
struct Hit { t: f32, ro: vec3f, rd: vec3f, c: vec3f, tr: f32 }
fn bend(ro0: vec3f, rd0: vec3f) -> Hit {
  let C = u.bh0.xyz; let rs = u.bh0.w; var p = ro0 - C; var v = rd0; var c = vec3f(0.0); var tr = 1.0; var t = 0.0;
  let h2 = pow(length(cross(p, v)), 2.0); let ti = u.bh2.w; let nr = normalize(vec3f(sin(ti), cos(ti), 0.0));
  var side = dot(p, nr); let j = 0.75 + 0.5 * rnd2().x;
  for (var i = 0; i < 300; i++) {
    let r = length(p);
    if (r < rs * 1.005) { return Hit(-2.0, p, v, c, tr); }
    if (t > u.b.z || (r > rs * 30.0 && dot(p, v) > 0.0)) { break; }
    g_rd = v; g_edge = 1e5; let d = map(p + C);
    if (d < 0.0006 + t * 0.0006) { return Hit(t, p + C, v, c, tr); }
    var s = min(min(max(0.045 * (r - rs * 0.9), 0.012 * rs), d), g_edge);
    if (r > rs * 14.0) { s = min(max(s, (r - rs * 13.5) * 0.5), d); }
    s *= select(1.0, j, i == 0);
    v = normalize(v - 1.5 * rs * h2 * p / pow(r, 5.0) * s);
    let q = p + v * s; let ns = dot(q, nr);
    if (ns * side < 0.0) { let x = mix(p, q, side / (side - ns)); let e = disc(x, rs, v, nr); c += tr * e.rgb * e.a; tr *= 1.0 - e.a; }
    side = ns; p = q; t += s;
  }
  return Hit(-1.0, p + C, v, c, tr);
}

// Rare bright reflections would show as sparkle, so indirect light is capped.
// The cap shrinks with the chance of the bounce, which keeps faint reflections calm.
var<private> g_lim: f32 = 3.0;
fn cap(c: vec3f, b: i32) -> vec3f { let m = max(c.x, max(c.y, c.z)); return select(c, c * min(1.0, g_lim / max(m, 1e-4)), b > 0); }
fn trace(ro0: vec3f, rd0: vec3f) -> vec4f {
  var ro = ro0; var rd = rd0; var c = vec3f(0.0); var th = vec3f(1.0); var al = 1.0; let nb = i32(u.m.w);
  for (var b = 0; b <= nb + 2; b++) {
    var t: f32;
    if (u.bh0.w > 0.0 && b == 0) {
      let h = bend(ro, rd); c += th * h.c; th *= h.tr;
      if (h.t == -2.0) { break; }
      if (h.t == -1.0) { c += th * sky(h.rd, true); break; }
      ro = h.ro - h.rd * 0.001; rd = h.rd; t = 0.001;
    } else { t = march(ro, rd, u.b.z, select(110, 230, b == 0)); }
    if (b > 0 || t < 0.0) { if (b > 0) { c += cap(th * softbox(ro, rd, select(1e4, t, t > 0.0)), b); } }
    if (b == 0 && u.m.y > 0.0) { let v = shafts(ro, rd, select(u.b.z, t, t > 0.0)); c += v.rgb; th *= v.a; }
    if (t < 0.0) {
      if (b == 0 && u.m.z > 0.5) { al = 0.0; break; }
      var s = sky(rd, b == 0);
      if (u.b.w > 0.0) { let f = fogAmt(ro, rd, u.b.z) * mix(0.25, 1.0, pow(1.0 - clamp(rd.y, 0.0, 1.0), 6.0)); s = mix(s, fogCol(rd), f); }
      c += cap(th * s, b); break;
    }
    var p = ro + rd * t; let hit = mapi(p); let q = l_q; let cl = l_c;
    // Models are sampled on a grid, so their slope is measured across one voxel.
    let ne = l_e; var n = normal(p, max(0.0005 + t * 0.0004, ne));
    let m = material(u32(hit.y), q, n, cl, t); n = m.n;
    if (dot(n, rd) > 0.0) { n = normalize(n - rd * dot(n, rd) * 1.02); }
    let f = fogAmt(ro, rd, t); if (u.b.w > 0.0) { c += th * f * fogCol(rd); th *= 1.0 - f; }
    c += cap(th * m.e, b);
    let v = -rd; let nv = max(dot(n, v), 0.0); let sch = pow(1.0 - nv, 5.0);
    let r = rnd2();
    if (m.glass > 0.0 && r.x < m.glass) {
      let f0 = pow((m.ior - 1.0) / (m.ior + 1.0), 2.0); let F = f0 + (1.0 - f0) * sch;
      if (r.y < F) { rd = reflect(rd, n); ro = p + n * 0.003; continue; }
      var d = refract(rd, n, 1.0 / m.ior); var o = p - n * 0.004; var len = 0.0;
      for (var k = 0; k < 3; k++) {
        var s = 0.0; g_rd = d;
        for (var i = 0; i < 60; i++) { let x = -map(o + d * s); if (x < 0.0006) { break; } s += max(x, 0.002); }
        len += s; o += d * s; let ni = -normal(o, max(0.0008, ne)); let e = refract(d, ni, m.ior);
        if (dot(e, e) > 0.1) { rd = e; ro = o - ni * 0.004; break; }
        d = reflect(d, ni); rd = d; o += ni * 0.004; ro = o;
      }
      th *= exp(-(1.0 - m.c) * len * 1.6); continue;
    }
    let f0 = mix(vec3f(0.04), m.c, m.metal); let tail = b < nb;
    let ao = occl(p, n, 1.0);
    c += cap(th * (lights(p, n, v, m, f0, tail) + m.c * (1.0 - m.metal) * irr(n) * ao), b);
    // Coat reflects sharply on top of the base layer.
    let kc = m.coat * (0.04 + 0.96 * sch); let coat = rnd2().x < 0.5 && m.coat > 0.0;
    var rr = m.r; var F = (f0 + (max(vec3f(1.0 - m.r), f0) - f0) * sch); 
    if (m.coat > 0.0) { if (coat) { rr = 0.02; F = vec3f(kc * 2.0); } else { F = F * (1.0 - kc) * 2.0; } }
    let mx = max(F.x, max(F.y, F.z));
    if (!tail) { c += th * F * irr(reflect(rd, n)) * ao; break; }
    let pr = clamp(mx * 2.5, 0.3, 1.0); let x = rnd2();
    if (m.r > 0.75 && m.metal < 0.5 && m.coat <= 0.0) { c += th * F * irr(n) * ao * 0.5; break; }
    if (x.x > pr) { break; }
    g_lim *= pr;
    th *= F / pr * mix(1.0, ao, m.r);
    let y = rnd2(); let a2 = pow(rr, 4.0); let cz = sqrt((1.0 - y.x) / (1.0 + (a2 - 1.0) * y.x)); let sz = sqrt(max(1.0 - cz * cz, 0.0));
    let hv = basis(n) * vec3f(sz * cos(6.2832 * y.y), sz * sin(6.2832 * y.y), cz);
    rd = reflect(rd, hv); if (dot(rd, n) < 0.0) { rd = reflect(rd, n); }
    ro = p + n * (0.003 + t * 0.0006);
  }
  return vec4f(min(c, vec3f(24.0)), al);
}

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0); }
@fragment fn fs(@builtin(position) fp: vec4f) -> @location(0) vec4f {
  g_px = vec2u(fp.xy);
  let j = rnd2(); let e = rnd2(); let L = u.cam[2].w;
  let s = (vec2f(fp.x, u.a.y - fp.y) - 0.5 + j - u.a.xy * 0.5) / (u.a.y * 0.5) * u.cam[0].w;
  let f = (u.cam[1].xyz * s.x + u.cam[2].xyz * s.y + u.cam[3].xyz) * L;
  let an = e.x * 6.2832; let lens = (u.cam[1].xyz * cos(an) + u.cam[2].xyz * sin(an)) * sqrt(e.y) * u.cam[1].w;
  let c = trace(u.cam[0].xyz + lens, normalize(f - lens));
  return select(c, vec4f(0.0), c != c) / u.a.w;
}
