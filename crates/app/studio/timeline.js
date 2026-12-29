// The timeline shows the film itself: rendered pictures, the spoken script set along time, layers and sound.
import { S, $, h, at, edit, select, seek, scene, sceneAt, still, colorOf, drawTimeline, toast } from './app.js'

const HEAD = 96
const lane = (cls, label, ...kids) => h('div', { className: 'lane ' + cls }, h('div', { className: 'l', title: label }, label), h('div', { className: 't', style: { width: S.out.duration * S.zoom + 'px' } }, kids))

export function timeline() {
  if (!S.out) return h('p', { className: 'hint', style: { padding: '14px' } }, 'Preparing speech and sound')
  const d = S.out.duration || 0
  if (S.fit && d) S.zoom = Math.max(4, ((document.querySelector('.time')?.clientWidth || innerWidth) - HEAD - 24) / d)
  const z = S.zoom, x = t => t * z + 'px'
  const every = [.1, .25, .5, 1, 2, 5, 10, 30, 60, 120].find(s => s * z > 56) || 300
  const ticks = []
  for (let t = 0; t < d; t += every) ticks.push(h('span', { style: { left: x(t) } }, every < 1 ? t.toFixed(2) : `${Math.floor(t / 60)}:${String(Math.round(t % 60)).padStart(2, '0')}`))
  const cur = scene(), sc = S.out.scenes.find(s => s.id === cur)
  const o = S.out.output || {}, ar = (o.width || 16) / (o.height || 9)
  const l = h('div', { className: 'lanes' },
    lane('ruler', '', ticks),
    lane('pics', 'Picture', S.out.scenes.map((s, i) => clip(s, i, z, ar))),
    S.out.scenes.some(s => s.speech?.length) && lane('say', 'Script', S.out.scenes.flatMap(s => (s.speech || []).map(p => h('span', { style: { left: x(s.start + p.start), width: Math.max(4, (p.end - p.start) * z) + 'px' }, title: `${p.who}: ${p.text}`, onclick: () => { select('scenes.' + s.id); seek(s.start + p.start) } }, p.text)))),
    sc && sc.layers.map(y => layer(sc, y, z)),
    S.out.scenes.some(s => s.sfx?.length) && lane('fx', 'Effects', S.out.scenes.flatMap(s => (s.sfx || []).map((f, i) => h('button', { type: 'button', style: { left: x(s.start + f.at) }, title: `${f.name} at ${f.at.toFixed(2)} s`, onclick: () => select(`scenes.${s.id}.sfx.${i}`) }, f.name)))),
    S.out.tracks.map(t => sound(t, z)))
  l.append(h('div', { className: 'head' }))
  const scrub = e => { const r = $('.ruler .t', l).getBoundingClientRect(); seek((e.clientX - r.left) / S.zoom) }
  const ru = $('.ruler .t', l)
  ru.onpointerdown = e => { ru.setPointerCapture(e.pointerId); scrub(e); ru.onpointermove = scrub }
  ru.onpointerup = () => { ru.onpointermove = null }
  l.addEventListener('wheel', e => { if (!e.ctrlKey && !e.metaKey) return; e.preventDefault(); S.fit = false; S.zoom = Math.max(4, Math.min(400, S.zoom * (e.deltaY < 0 ? 1.15 : .87))); drawTimeline() }, { passive: false })
  return l
}
export function placeHead() {
  const e = $('.time .head')
  if (e) e.style.left = HEAD + S.time * S.zoom + 'px'
  document.querySelectorAll('.say span').forEach(s => { const a = parseFloat(s.style.left), b = a + parseFloat(s.style.width), t = S.time * S.zoom; s.classList.toggle('now', t >= a && t < b) })
  const t = $('.time')
  if (t && S.playing) { const x = HEAD + S.time * S.zoom; if (x > t.scrollLeft + t.clientWidth - 40) t.scrollLeft = x - HEAD - 40 }
}

/** Follows the pointer from a press; calls end with the total movement. */
function drag(ev, move, end) {
  const el = ev.currentTarget
  ev.stopPropagation(); ev.preventDefault()
  el.setPointerCapture(ev.pointerId); el.focus?.()
  let dx = 0
  el.onpointermove = e => { dx = e.clientX - ev.clientX; move(dx, e) }
  el.onpointerup = el.onpointercancel = e => { el.onpointermove = el.onpointerup = el.onpointercancel = null; end(Math.abs(dx) > 3 && e.type === 'pointerup' ? dx : 0) }
}
const snap = (t, s, ev) => {
  const fps = S.out.output?.fps || 30
  if (!ev?.altKey) for (const c of [0, s.duration, ...(s.speech || []).flatMap(p => [p.start, p.end]), ...Object.values(s.cues || {})]) if (Math.abs(c - t) * S.zoom < 6) return +c.toFixed(3)
  return +(Math.round(t * fps) / fps).toFixed(3)
}

function clip(s, i, z, ar) {
  const w = s.duration * z, n = Math.max(1, Math.min(6, Math.round(w / (66 * ar))))
  const p = 'scenes.' + s.id, raw = at(p) || {}
  const e = h('button', { type: 'button', className: 'clip' + (S.sel === p ? ' on' : ''), style: { left: s.start * z + 'px', width: Math.max(6, w) + 'px' }, 'aria-label': `Scene ${s.name || s.id}, ${s.duration.toFixed(1)} seconds` },
    w > 24 && Array.from({ length: n }, (_, k) => still(s.id, 180, s.duration * (k + .5) / n)), h('b', {}, s.name || s.id), h('i', { className: 'edge z', title: 'Drag to change the length' }))
  e.onclick = () => select(p, true)
  e.onpointerdown = ev => {
    if (ev.target.classList.contains('edge')) return
    drag(ev, dx => { if (Math.abs(dx) > 3) { e.classList.add('drag'); e.style.translate = dx + 'px' } }, dx => {
      if (!dx) return select(p, true)
      const mid = s.start + s.duration / 2 + dx / z
      let to = S.out.scenes.filter(o => o.id !== s.id && o.start + o.duration / 2 < mid).length
      e.classList.remove('drag'); e.style.translate = ''
      if (to !== i) edit([{ op: 'move', path: p, index: to }], 'Move ' + s.id)
    })
  }
  const edge = e.lastChild
  edge.onpointerdown = ev => drag(ev, dx => { e.style.width = Math.max(6, w + dx) + 'px' }, dx => {
    if (!dx) return drawTimeline()
    const v = snap(Math.max(.2, s.duration + dx / z), { duration: s.duration, speech: s.speech, cues: {} }, ev)
    const last = Math.max(0, ...(s.speech || []).map(x => x.end))
    if (v < last) toast('The scene now ends before its speech does.')
    edit([{ op: 'set', path: p + '.duration', value: v }], 'Length of ' + s.id)
  })
  return e
}
function layer(s, y, z) {
  const p = `scenes.${s.id}.layers.${y.id}`, raw = at(p) || {}, end = y.end ?? s.duration
  const free = v => v == null || typeof v === 'number'
  const e = h('button', { type: 'button', className: 'bar' + (S.sel?.startsWith(p) ? ' on' : ''), style: { '--k': colorOf(y.type), left: (s.start + y.start) * z + 'px', width: Math.max(8, (end - y.start) * z) + 'px' }, title: `${y.id} (${y.type})${free(raw.start) ? '' : ', starts at ' + raw.start}` }, y.id, h('i', { className: 'edge a' }), h('i', { className: 'edge z' }))
  e.onclick = () => S.sel !== p && select(p)
  const go = side => ev => drag(ev, dx => { if (side !== 'z') e.style.left = (s.start + y.start) * z + dx + 'px'; if (side) e.style.width = Math.max(8, (end - y.start) * z + (side === 'a' ? -dx : dx)) + 'px' }, dx => {
    if (!dx) { drawTimeline(); return S.sel !== p && select(p) }
    if (!free(raw.start) || !free(raw.end)) { toast('This layer follows the speech. Change its start in Properties.'); return drawTimeline() }
    const a = snap(Math.max(0, y.start + (side === 'z' ? 0 : dx / z)), s, ev), b = snap(Math.min(s.duration, end + (side === 'a' ? 0 : dx / z)), s, ev)
    if (b - a < .05) return drawTimeline()
    const ops = []
    if (side !== 'z') ops.push({ op: 'set', path: p + '.start', value: a })
    if (side === 'z' || (!side && raw.end != null)) ops.push({ op: 'set', path: p + '.end', value: b })
    edit(ops, 'Timing of ' + y.id)
  })
  e.onpointerdown = go(); e.children[0].onpointerdown = go('a'); e.children[1].onpointerdown = go('z')
  return lane('lay', y.id, e)
}
function sound(t, z) {
  const w = Math.max(1, Math.min(4000, Math.round(S.out.duration * z)))
  const c = h('canvas', { width: w, height: 30, style: { width: S.out.duration * z + 'px' }, onclick: () => select('audio.tracks.' + t.id) })
  const g = c.getContext('2d'), v = t.peaks || [], top = Math.max(.05, ...v)
  requestAnimationFrame(() => { g.fillStyle = getComputedStyle(document.documentElement).getPropertyValue('--c-music'); v.forEach((a, i) => { const k = Math.max(1, a / top * 28); g.fillRect(i / v.length * w, 15 - k / 2, Math.max(1, w / v.length - 1), k) }) })
  return lane('snd' + (S.sel === 'audio.tracks.' + t.id ? ' on' : ''), t.id, c)
}
