@group(0) @binding(0) var acc: texture_2d<f32>;
@group(0) @binding(1) var<uniform> k: vec4f;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0); }
const W = vec3f(0.2126, 0.7152, 0.0722);
fn at(p: vec2i) -> vec4f { let c = textureLoad(acc, clamp(p, vec2i(0), vec2i(textureDimensions(acc)) - 1), 0); let a = clamp(c.a, 0.0, 1.0); return vec4f(max(c.rgb, vec3f(0.0)) / max(a, 1e-4), a); }
@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
  // Remove isolated sparkles, then smooth noise that is small next to real edges.
  let q = vec2i(p.xy); var c = at(q); let a = c.a; var m = 0.0;
  for (var i = 0; i < 9; i++) { if (i != 4) { m = max(m, dot(at(q + vec2i(i % 3 - 1, i / 3 - 1)).rgb, W)); } }
  let l0 = dot(c.rgb, W); c = vec4f(c.rgb * min(1.0, (m * 1.6 + 0.02) / max(l0, 1e-4)), a);
  let b = log2(dot(c.rgb, W) + 0.03); var sum = c.rgb; var w = 1.0;
  for (var i = 0; i < 25; i++) {
    let o = vec2i(i % 5 - 2, i / 5 - 2); if (i == 12) { continue; }
    let n = at(q + o); let d = (log2(dot(n.rgb, W) + 0.03) - b) / (k.y * 2.2);
    let g = exp(-f32(dot(o, o)) * 0.28 - d * d) * step(abs(n.a - a), 0.05); sum += min(n.rgb, vec3f(m * 1.6 + 0.02)) * g; w += g;
  }
  let x = sum / w * k.x * 0.82;
  let l = dot(x, vec3f(0.2126, 0.7152, 0.0722)); let y = mix(x, vec3f(l), smoothstep(1.0, 9.0, l) * 0.55);
  let t = clamp(y * (2.51 * y + 0.03) / (y * (2.43 * y + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
  let s = select(1.055 * pow(t, vec3f(1.0 / 2.4)) - 0.055, t * 12.92, t < vec3f(0.0031308));
  let n = fract(52.9829189 * fract(dot(p.xy, vec2f(0.06711056, 0.00583715)))) / 255.0;
  return vec4f(clamp(s + n - 0.002, vec3f(0.0), vec3f(1.0)) * a, a);
}
