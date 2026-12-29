// Replaces every browser clock with one the renderer controls, so a page looks the same at frame N every time.
(() => {
  if (window.__fc) return;
  let now = 0, id = 1, seed = 1;
  const EPOCH = 1700000000000, timers = new Map(), raf = new Map(), RealDate = Date;
  const frameFns = [], waits = new Set(), errors = [];
  class VDate extends RealDate { constructor(...a) { a.length ? super(...a) : super(EPOCH + now); } static now() { return EPOCH + now; } }
  window.Date = VDate;
  performance.now = () => now;
  window.requestAnimationFrame = (f) => { raf.set(id, f); return id++; };
  window.cancelAnimationFrame = (i) => raf.delete(i);
  const add = (f, ms, a, every) => { timers.set(id, { at: now + Math.max(+ms || 0, every ? 1 : 0), f: typeof f === "function" ? f : () => {}, a, every }); return id++; };
  window.setTimeout = (f, ms, ...a) => add(f, ms, a);
  window.setInterval = (f, ms, ...a) => add(f, ms, a, Math.max(+ms || 0, 1));
  window.clearTimeout = window.clearInterval = (i) => timers.delete(i);
  Math.random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  addEventListener("error", (e) => errors.push(String(e.error?.stack || e.message)));
  addEventListener("unhandledrejection", (e) => errors.push(String(e.reason?.stack || e.reason)));
  const channel = new MessageChannel(); let ticks = [];
  channel.port1.onmessage = () => { const t = ticks; ticks = []; t.forEach((f) => f()); };
  // A real event-loop turn, which virtual timers cannot provide.
  const turn = () => new Promise((r) => { ticks.push(r); channel.port2.postMessage(0); });
  const run = (f, a) => { try { f(...a); } catch (e) { errors.push(String(e?.stack || e)); } };
  window.__fc = {
    errors, onFrame: (f) => { frameFns.push(f); return f; }, wait: (p) => { waits.add(p); p.finally?.(() => waits.delete(p)); return p; },
    reseed: (s) => { seed = s | 0; },
    async step(ms, frame) {
      for (let guard = 0; guard < 20000; guard++) {
        let k = null, t = null;
        for (const [i, x] of timers) if (x.at <= ms && (!t || x.at < t.at)) { k = i; t = x; }
        if (!t) break;
        now = Math.max(now, t.at);
        if (t.every) t.at += t.every; else timers.delete(k);
        run(t.f, t.a);
      }
      now = ms;
      const fs = [...raf.values()]; raf.clear(); fs.forEach((f) => run(f, [now]));
      for (const f of frameFns) { try { await f(ms / 1000, frame); } catch (e) { errors.push(String(e?.stack || e)); } }
      for (const a of document.getAnimations?.() ?? []) { try { a.pause(); a.currentTime = ms - (a.__t0 ??= ms); } catch {} }
      await turn();
      while (waits.size) await Promise.allSettled([...waits]);
    },
    async settle() {
      await turn(); await document.fonts?.ready;
      await Promise.all([...document.images].map((i) => i.decode().catch(() => errors.push("image did not load: " + i.src))));
      while (waits.size) await Promise.allSettled([...waits]);
    },
  };
})();
