// Independent implementation of common Remotion function names, so frame-based React components can run
// here without the `remotion` package. Written from the public documentation; contains no Remotion code.
import * as React from "react";
import * as video from "video";
import { Sequence, useFrame, useLength } from "video/react";
export { Sequence };
export const useCurrentFrame = useFrame;
export const useVideoConfig = () => { const durationInFrames = useLength(); return { width: video.width, height: video.height, fps: video.fps, durationInFrames, id: "main", defaultProps: {}, props: video.props }; };
export const AbsoluteFill = React.forwardRef(({ style, ...p }, ref) => React.createElement("div", { ref, ...p, style: { position: "absolute", inset: 0, width: "100%", height: "100%", display: "flex", flexDirection: "column", ...style } }));
export const staticFile = (p) => video.file("public/" + p);
export const Img = (p) => React.createElement("img", p);
const bez = (x1, y1, x2, y2) => (x) => { let a = 0, b = 1, t = x; const f = (t, p, q) => 3 * (1 - t) ** 2 * t * p + 3 * (1 - t) * t * t * q + t ** 3; for (let i = 0; i < 40; i++) { t = (a + b) / 2; f(t, x1, x2) < x ? (a = t) : (b = t); } return x <= 0 ? 0 : x >= 1 ? 1 : f(t, y1, y2); };
const quad = (t) => t * t, cubic = (t) => t ** 3;
export const Easing = { linear: (t) => t, quad, cubic, ease: bez(0.42, 0, 1, 1), poly: (n) => (t) => t ** n, sin: (t) => 1 - Math.cos((t * Math.PI) / 2), circle: (t) => 1 - Math.sqrt(1 - t * t), exp: (t) => (t === 0 ? 0 : 2 ** (10 * (t - 1))), back: (s = 1.70158) => (t) => t * t * ((s + 1) * t - s), bezier: bez, in: (f) => f, out: (f) => (t) => 1 - f(1 - t), inOut: (f) => (t) => (t < 0.5 ? f(t * 2) / 2 : 1 - f((1 - t) * 2) / 2) };
export function interpolate(x, input, output, { easing = (t) => t, extrapolateLeft = "extend", extrapolateRight = "extend" } = {}) {
  if (input.length !== output.length || input.length < 2) throw new Error("interpolate needs two ranges of equal length, at least 2");
  let i = 1; while (i < input.length - 1 && x >= input[i]) i++;
  const [a, b, c, d] = [input[i - 1], input[i], output[i - 1], output[i]]; let v = x;
  if (v < a) { if (extrapolateLeft === "identity") return v; if (extrapolateLeft === "clamp") v = a; }
  if (v > b) { if (extrapolateRight === "identity") return v; if (extrapolateRight === "clamp") v = b; }
  const t = (v - a) / (b - a); return c + (d - c) * (t < 0 || t > 1 ? t : easing(t));
}
export function spring({ frame, fps, config = {}, from = 0, to = 1, durationInFrames, delay = 0 }) {
  const { damping = 10, mass = 1, stiffness = 100, overshootClamping = false } = config;
  const w = Math.sqrt(stiffness / mass), z = damping / (2 * Math.sqrt(stiffness * mass));
  let f = Math.max(0, frame - delay);
  if (durationInFrames) f *= (Math.log(200) / (Math.min(z, 1) * w)) * fps / durationInFrames;
  const t = f / fps; let y;
  if (z < 1) { const d = w * Math.sqrt(1 - z * z); y = 1 - Math.exp(-z * w * t) * (Math.cos(d * t) + ((z * w) / d) * Math.sin(d * t)); }
  else if (z === 1) y = 1 - Math.exp(-w * t) * (1 + w * t);
  else { const r = Math.sqrt(z * z - 1), a = -w * (z - r), b = -w * (z + r); y = 1 + (b * Math.exp(a * t) - a * Math.exp(b * t)) / (a - b); }
  if (overshootClamping) y = Math.min(y, 1);
  return from + (to - from) * y;
}
export function random(seed) { let h = 2166136261; for (const c of String(seed)) h = Math.imul(h ^ c.charCodeAt(0), 16777619); h = Math.imul(h ^ (h >>> 15), 2246822507); return ((h ^ (h >>> 13)) >>> 0) / 4294967296; }
export function Series({ children }) { let at = 0; return React.Children.map(children, (c) => { const from = at + (c.props.offset ?? 0); at = from + c.props.durationInFrames; return React.createElement(Sequence, { ...c.props, from }); }); }
Series.Sequence = () => null;
