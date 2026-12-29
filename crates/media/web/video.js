// The `video` module for web layers.
const cfg = window.__cfg;
export const { width, height, fps, duration, props } = cfg;
/** Calls `draw(seconds, frame)` for every frame. May be async. */
export const onFrame = (f) => window.__fc.onFrame(f);
/** Delays the first frame until a promise settles. */
export const wait = (p) => window.__fc.wait(p);
/** URL of a file in the project folder. */
export const file = (p) => "/" + String(p).replace(/^\/+/, "");
export const root = () => document.getElementById("root");
export const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
export const map = (x, a, b, c, d) => c + (d - c) * clamp((x - a) / (b - a));
export const ease = (x) => { x = clamp(x); return x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2; };
export default { width, height, fps, duration, props, onFrame, wait, file, root, clamp, map, ease };
