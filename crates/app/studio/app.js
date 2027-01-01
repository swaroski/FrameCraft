// FrameCraft studio. The project file on disk is the only source of truth: every change is an edit
// operation sent to the server, and changes made elsewhere (an editor, an agent) appear here.
import { icon } from './icons.js'
import { panels, inspector, exportDialog, loadSchema, dialog, director, picker, chosen } from './panels.js'
import { timeline, placeHead } from './timeline.js'

export const S = { project: null, raw: null, stamp: null, out: null, sel: null, time: 0, view: 'edit', side: 'director', tab: 'props', zoom: 60, fit: true, jobs: [], undo: [], redo: [], preview: null, chat: [], draft: '', proposal: null, cat: {}, report: null, playing: false }
export const $ = (q, e = document) => e.querySelector(q)
export function h(tag, props = {}, ...kids) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k === 'style' && typeof v === 'object') for (const [a, b] of Object.entries(v)) e.style.setProperty(a.startsWith('--') ? a : a.replace(/[A-Z]/g, c => '-' + c.toLowerCase()), b)
    else if (k in e && !['list', 'form', 'type', 'role'].includes(k)) e[k] = v
    else e.setAttribute(k, v === true ? '' : v)
  }
  e.append(...kids.flat(9).filter(x => x != null && x !== false))
  return e
}
export const btn = (label, onclick, o = {}) => h('button', { type: 'button', className: `b ${o.cls || ''} ${o.icon && !o.text ? 'sq' : ''}`, title: o.title || (o.icon && !o.text ? label : null), 'aria-label': o.icon && !o.text ? label : null, 'aria-pressed': o.on == null ? null : String(o.on), disabled: o.off, onclick }, o.icon && icon(o.icon), (!o.icon || o.text) && label)
export function toast(text, bad) {
  const p = h('p', { className: bad ? 'bad' : '' }, text)
  $('#toasts').append(p)
  setTimeout(() => p.remove(), bad ? 9000 : 4000)
}

// Server ---------------------------------------------------------------
export async function api(url, o = {}) {
  let r
  try { r = await fetch(url, { ...o, headers: { 'x-framecraft': '1', ...o.headers } }) } catch { throw Error('FrameCraft is not answering. Check that `video studio` is still running.') }
  if (r.status === 401) throw Error('Your access has ended. Open the address printed by `video studio` again.')
  if (!r.ok) throw Error((await r.json().catch(() => ({}))).error || `The server answered ${r.status}`)
  return r
}
export const run = async (name, args = {}, q = '') => (await api(`/api/run/${name}${q}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(args) })).json()
const waiting = new Map()
/** Starts background work; resolves with its result. */
export async function job(name, args) {
  const j = await run(name, args)
  S.jobs.unshift(j)
  drawJobs()
  return new Promise((ok, no) => waiting.set(j.id, { ok, no }))
}
// A function declaration, because panels.js uses it while this module is still loading.
export function attempt(f) { return async (...a) => { try { return await f(...a) } catch (e) { toast(e.message, true) } } }

async function watch() {
  try {
    const w = await (await api('/api/watch?project=' + encodeURIComponent(S.project || ''))).json()
    const before = JSON.stringify(S.jobs)
    S.jobs = w.jobs
    for (const j of w.jobs) {
      const p = waiting.get(j.id)
      if (p && !['queued', 'running'].includes(j.status)) { waiting.delete(j.id); j.status === 'done' ? p.ok(j.result) : p.no(Error(j.status === 'cancelled' ? 'Cancelled' : j.error)) }
    }
    if (before !== JSON.stringify(S.jobs)) drawJobs()
    if (S.project && w.stamp && w.stamp !== S.stamp && !S.saving) await reload()
  } catch (e) { if (!S.offline) toast(e.message, true); S.offline = true; setTimeout(watch, 4000); return }
  S.offline = false
  setTimeout(watch, document.hidden ? 3000 : 700)
}

// Project --------------------------------------------------------------
export async function open(project) {
  Object.assign(S, { project, shown: null, raw: null, out: null, sel: null, time: 0, undo: [], redo: [], preview: null, draft: '', proposal: null, report: null, fit: true, view: 'edit' })
  S.chat = JSON.parse(localStorage.getItem('chat:' + project) || '[]')
  history.replaceState(null, '', '#' + encodeURIComponent(project))
  await reload()
  // The first instant is often still empty.
  if (S.out.scenes[0]) seek(S.out.scenes[0].duration * .6)
}
export async function reload() {
  const g = await run('get_project', { project: S.project })
  S.raw = g.content; S.stamp = g.stamp
  if (!S.out) draw()
  try { S.out = await run('outline', { project: S.project }) } catch (e) { S.out = { scenes: [], tracks: [], issues: [{ severity: 'error', message: e.message }], duration: 0 } }
  S.out.scenes ||= []; S.out.tracks ||= []
  if (S.sel && at(S.sel) === undefined) S.sel = null
  S.time = Math.min(S.time, Math.max(0, (S.out.duration || 0) - .001))
  draw()
}
/** Applies edit operations as one step. */
export async function edit(ops, label = 'Edit') {
  S.saving = true
  try {
    const prev = await currentRevision()
    const r = await run('edit_project', { project: S.project, ops, label })
    S.undo.push(prev); S.redo = []
    S.rev = r.revision
    await reload()
    return true
  } catch (e) { toast(e.message.replace(/^edit rejected: /, ''), true); draw() } finally { S.saving = false }
}
async function currentRevision() {
  if (S.rev) return S.rev
  const r = (await run('history', { project: S.project })).revisions
  return r.length || 1
}
async function step(from, to) {
  if (!from.length) return
  S.saving = true
  try { const now = await currentRevision(); const r = await run('restore', { project: S.project, revision: from.pop() }); to.push(now); S.rev = r.revision; await reload() } catch (e) { toast(e.message, true) } finally { S.saving = false }
}
export const undo = () => step(S.undo, S.redo), redo = () => step(S.redo, S.undo)

/** Reads the project by the same id paths that edit operations use. */
export function at(path, root = S.raw) {
  let v = root
  for (const k of path.split('.')) {
    if (v == null) return
    v = Array.isArray(v) ? v.find(x => x?.id === k) ?? v[k] : v[k]
  }
  return v
}
export const scene = () => S.sel?.startsWith('scenes.') ? S.sel.split('.')[1] : sceneAt(S.time)?.id
export const sceneAt = t => S.out?.scenes.findLast(s => s.start <= t + 1e-6) || S.out?.scenes[0]
export function select(path, seek) {
  S.sel = path
  if (path && S.tab !== 'props' && S.tab !== 'layers') S.tab = 'props'
  const s = path?.startsWith('scenes.') && S.out.scenes.find(s => s.id === path.split('.')[1])
  if (seek && s && sceneAt(S.time)?.id !== s.id) S.time = s.start + s.duration * .5
  draw()
}
export const colorOf = type => `var(--c-${({ text: 'text', math: 'text', code: 'text', shape: 'shape', backdrop: 'shape', particles: 'shape', image: 'image', video: 'image', character: 'character', world: 'world', blender: 'world', chart: 'data', map: 'data', plot: 'data', network: 'data' })[type] || 'shape'})`
export const fmt = t => { const m = Math.floor(t / 60); return `${m}:${(t - m * 60).toFixed(2).padStart(5, '0')}` }
export const catalog = async kind => S.cat[kind] ||= await run('catalog', { kind })

// Picture --------------------------------------------------------------
let busy = false, again = false, info = null
export function frameUrl(q) { return '/api/frame?' + new URLSearchParams({ project: S.project, ...q }) }
async function showFrame() {
  const screen = $('.screen'), img = $('.screen img')
  if (!img || S.playing) return
  if (busy) { again = true; return }
  busy = true
  screen.classList.add('wait')
  const t = S.time
  try {
    const width = Math.min(1600, Math.round(screen.clientWidth * Math.min(devicePixelRatio, 1.5)) || 640)
    let blob
    if (S.proposal?.show && chosen().length) { info = null; blob = await proposed(t, width) } else {
      const r = await api(frameUrl({ time: t, width }))
      const x = r.headers.get('x-frame')
      info = x ? JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(x), c => c.charCodeAt(0)))) : null
      blob = await r.blob()
    }
    const u = URL.createObjectURL(blob)
    // Redrawing the page reuses the last picture until the next one is ready.
    if (S.shown) URL.revokeObjectURL(S.shown)
    S.shown = u
    const cur = $('.screen img'); if (cur) cur.src = u
    $('.stage .msg')?.remove()
  } catch (e) { $('.stage .msg')?.remove(); $('.stage')?.append(h('p', { className: 'msg', role: 'alert' }, e.message)) }
  busy = false
  screen.classList.remove('wait')
  hits()
  if (again) { again = false; showFrame() }
}
/** The frame as it would be with the ticked changes. Times count from the scene, because a change may move its start. */
async function proposed(t, width) {
  const s = sceneAt(t), look = S.proposal.look
  const r = await run('inspect_frame', { project: S.project, ops: chosen(), layers: false, width, ...(look ? { scene: look } : { scene: s?.id, time: t - (s?.start || 0) }) })
  return new Blob([Uint8Array.from(atob(r.images[0].png), c => c.charCodeAt(0))], { type: 'image/png' })
}
function hits() {
  const screen = $('.screen')
  if (!screen) return
  screen.querySelectorAll('.hit').forEach(e => e.remove())
  if (!info || S.playing) return
  const [w, hh] = info.canvas
  for (const m of info.layers) {
    const p = m.path
    if (at(p) === undefined) continue
    const [a, b, c, d] = m.box, x0 = Math.max(0, a), y0 = Math.max(0, b), x1 = Math.min(w, c), y1 = Math.min(hh, d)
    if (x1 - x0 < 2 || y1 - y0 < 2) continue
    const whole = (x1 - x0) * (y1 - y0) > w * hh * .92
    if (whole && S.sel !== p) continue
    const e = h('button', { type: 'button', className: 'hit' + (S.sel === p ? ' on' : ''), 'aria-label': 'Select ' + p.split('.').at(-1), style: { left: x0 / w * 100 + '%', top: y0 / hh * 100 + '%', width: (x1 - x0) / w * 100 + '%', height: (y1 - y0) / hh * 100 + '%' } })
    e.onclick = () => S.sel !== p && select(p)
    e.onpointerdown = ev => S.sel === p && dragLayer(ev, e, p, w, hh)
    screen.append(e)
  }
}
const px = (v, full) => v == null ? full / 2 : typeof v === 'number' ? v : /^-?[\d.]+%$/.test(v) ? parseFloat(v) / 100 * full : /^-?[\d.]+$/.test(v) ? +v : null
function dragLayer(ev, el, p, w, hh) {
  const node = at(p), k = w / $('.screen').clientWidth
  const nested = p.split('.').length > 4
  if (node.type === 'world') return orbit(ev, p, node)
  const x = nested && node.x == null ? null : px(node.x, w), y = nested && node.y == null ? null : px(node.y, hh)
  if (x == null || y == null) return toast('This position is animated or calculated. Change it in Properties.')
  ev.preventDefault(); el.setPointerCapture(ev.pointerId)
  let dx = 0, dy = 0
  el.onpointermove = e => { dx = e.clientX - ev.clientX; dy = e.clientY - ev.clientY; if (e.shiftKey) Math.abs(dx) > Math.abs(dy) ? dy = 0 : dx = 0; el.style.translate = `${dx}px ${dy}px` }
  el.onpointerup = () => { el.onpointermove = el.onpointerup = null; if (Math.hypot(dx, dy) > 2) edit([{ op: 'set', path: p + '.x', value: Math.round(x + dx * k) }, { op: 'set', path: p + '.y', value: Math.round(y + dy * k) }], 'Move ' + p.split('.').at(-1)) }
}
/** Dragging a selected 3D layer turns its camera around the target. */
function orbit(ev, p, node) {
  const c = node.camera || {}, pos = c.pos, tg = c.target || [0, 0, 0]
  if (![pos, tg].every(v => Array.isArray(v) && v.length === 3 && v.every(n => typeof n === 'number'))) return toast('This camera is animated. Change its path in Properties.')
  ev.preventDefault()
  const v = pos.map((n, i) => n - tg[i]), r = Math.hypot(...v), a0 = Math.atan2(v[0], v[2]), e0 = Math.asin(v[1] / r)
  const el = ev.currentTarget; el.setPointerCapture(ev.pointerId)
  let q = null
  el.onpointermove = e => { const a = a0 - (e.clientX - ev.clientX) * .008, b = Math.max(-1.5, Math.min(1.5, e0 + (e.clientY - ev.clientY) * .008)); q = [tg[0] + r * Math.sin(a) * Math.cos(b), tg[1] + r * Math.sin(b), tg[2] + r * Math.cos(a) * Math.cos(b)].map(n => +n.toFixed(3)) }
  el.onpointerup = () => { el.onpointermove = el.onpointerup = null; if (q) edit([{ op: 'set', path: p + '.camera.pos', value: q }], 'Orbit camera') }
}
export function seek(t, quiet) {
  if (S.proposal && !quiet) S.proposal.look = null
  S.time = Math.max(0, Math.min(t, Math.max(0, (S.out?.duration || 0) - .001)))
  const v = $('.screen video')
  if (v && !quiet) v.currentTime = S.time
  const c = $('.tc'); if (c) c.firstChild.data = fmt(S.time)
  placeHead()
  if (!quiet) { showFrame(); hits() }
}
export const play = attempt(async () => {
  const v = $('.screen video')
  if (S.playing) { v?.pause(); return }
  if (!S.out?.duration) return
  if (S.preview?.stamp !== S.stamp) {
    if (S.building) return
    S.building = true; drawTransport()
    const stamp = S.stamp
    try { const r = await job('render', { project: S.project, preview: true, output: '.video/studio-preview.mp4'.replace('.video/', 'renders/') }); S.preview = { stamp, url: `/files/${S.project === '.' ? '' : S.project.split('/').map(encodeURIComponent).join('/') + '/'}${r.file}?${stamp}` } } finally { S.building = false; drawTransport() }
  }
  const box = $('.screen')
  if (!box) return
  let el = $('video', box)
  if (!el || el.dataset.u !== S.preview.url) {
    el?.remove()
    el = h('video', { src: S.preview.url, playsInline: true, onpause: stop, onended: stop, onerror: () => { toast('The preview file could not be played. Render it again.', true); S.preview = null; stop() } })
    el.dataset.u = S.preview.url
    box.append(el)
  }
  el.hidden = false
  el.currentTime = S.time >= S.out.duration - .05 ? 0 : S.time
  S.playing = true
  await el.play()
  drawTransport()
  const tick = () => { if (!S.playing) return; seek(el.currentTime, true); requestAnimationFrame(tick) }
  tick()
})
function stop() { S.playing = false; const v = $('.screen video'); if (v) v.hidden = true; drawTransport(); showFrame() }

// Drawing --------------------------------------------------------------
/** A redraw can come while someone types to the director or ticks a box, so the cursor goes back where it was. */
export function holding(redraw) {
  const own = '.pane textarea, .prop input', from = document.activeElement, on = from?.matches(own)
  redraw()
  const to = on && [...document.querySelectorAll(own)].find(e => e.getAttribute('aria-label') === from.getAttribute('aria-label'))
  if (to) { to.focus({ preventScroll: true }); if (to.tagName === 'TEXTAREA') to.setSelectionRange(from.selectionStart, from.selectionEnd) }
}
export function draw() {
  if (!S.project) return home()
  const app = $('#app')
  const keep = Object.fromEntries(['.pane', '.ins', '.time', '.board', '.chat'].map(q => [q, $(q, app)]).filter(x => x[1]).map(([q, e]) => [q, [e.scrollLeft, e.scrollTop]]))
  const main = S.view === 'edit' ? stage() : S.view === 'board' ? board() : code()
  holding(() => app.replaceChildren(h('div', { className: 'shell' }, top(), panels(), ...main, inspector(), h('section', { className: 'time', 'aria-label': 'Timeline' }, timeline()))))
  for (const [q, [x, y]] of Object.entries(keep)) { const e = $(q, app); if (e) { e.scrollLeft = x; e.scrollTop = y } }
  fitScreen(); placeHead()
  if (S.view === 'edit') showFrame()
}
function top() {
  const sc = S.report?.score
  return h('header', {},
    h('button', { type: 'button', className: 'mark', title: 'All projects', onclick: () => { S.project = null; history.replaceState(null, '', '#'); draw() } }, 'FrameCraft'),
    h('span', { className: 'name', title: S.project }, S.raw?.title || S.project),
    btn('Undo', undo, { icon: 'undo', cls: 'q', off: !S.undo.length }), btn('Redo', redo, { icon: 'redo', cls: 'q', off: !S.redo.length }),
    h('span', { className: 'grow' }),
    ...[['edit', 'Edit'], ['board', 'Storyboard'], ['code', 'Code']].map(([v, l]) => btn(l, () => { S.view = v; draw() }, { cls: 'q', on: S.view === v })),
    h('span', { className: 'grow' }),
    btn(sc == null ? 'Check' : `Check ${Math.round(sc)}`, check, { icon: 'check', text: true, title: 'Measure quality', cls: sc == null ? '' : 'score' + (sc < 90 ? ' low' : '') }),
    btn('Export', exportDialog, { cls: 'go' }),
    btn('Switch light and dark', () => { const r = document.documentElement, n = r.dataset.theme === 'light' ? 'dark' : 'light'; r.dataset.theme = n; localStorage.setItem('theme', n) }, { icon: 'sun', cls: 'q' }))
}
export const check = attempt(async (e, fix) => {
  S.tab = 'checks'; S.checking = true; draw()
  try { const r = await job('check', { project: S.project, fix: !!fix }); S.report = r.report || r; if (fix) toast(r.after > r.before ? `Score rose from ${r.before} to ${r.after}` : 'Nothing could be repaired automatically'); if (fix) await reload() } finally { S.checking = false; draw() }
})
function stage() {
  return [h('section', { className: 'stage', 'aria-label': 'Picture' }, h('div', { className: 'screen' }, h('img', { alt: S.proposal?.show ? 'Proposed frame' : 'Current frame', src: S.shown })),
    S.proposal && h('div', { className: 'versus', role: 'group', 'aria-label': 'Compare' }, [['Now', false], ['Proposed', true]].map(([l, v]) => btn(l, () => { S.proposal.show = v; draw() }, { cls: 'q', on: S.proposal.show === v })))), transport()]
}
function transport() {
  const fps = S.out?.output?.fps || 30
  return h('div', { className: 'transport' },
    btn('First frame', () => seek(0), { icon: 'first', cls: 'q' }), btn('Back one frame', () => seek(S.time - 1 / fps), { icon: 'back', cls: 'q' }),
    btn(S.building ? 'Preparing preview' : S.playing ? 'Pause' : 'Play', play, { icon: S.playing ? 'pause' : 'play', text: S.building, off: S.building }),
    btn('Forward one frame', () => seek(S.time + 1 / fps), { icon: 'fwd', cls: 'q' }),
    h('span', { className: 'tc' }, fmt(S.time), h('small', {}, ' / ' + fmt(S.out?.duration || 0))),
    h('span', { className: 'hint size' }, S.out?.output ? `${S.out.output.width} × ${S.out.output.height}, ${fps} fps` : ''),
    h('span', { className: 'grow' }),
    btn('Fit timeline', () => { S.fit = true; draw() }, { cls: 'q', on: S.fit }),
    h('input', { type: 'range', min: 4, max: 400, value: S.zoom, 'aria-label': 'Timeline zoom', style: { width: '120px' }, oninput: e => { S.fit = false; S.zoom = +e.target.value; drawTimeline() } }))
}
function drawTransport() { $('.transport')?.replaceWith(transport()) }
export function drawTimeline() { const t = $('.time'); if (t) { const x = t.scrollLeft; t.replaceChildren(timeline()); t.scrollLeft = x; placeHead() } }
export function drawJobs() { const p = $('.pane[data-jobs]'); if (p && !p.contains(document.activeElement)) $('.side')?.replaceWith(panels()); const i = $('.ins[data-jobs]'); i?.replaceWith(inspector()); const c = $('.jobs'); c && c.replaceWith(jobList()) }
export function jobList() {
  const v = S.jobs.filter(j => !S.project || j.project === S.project || !j.project)
  if (!v.length) return h('p', { className: 'hint jobs' }, 'Renders, checks and generations appear here while they run.')
  return h('div', { className: 'list jobs' }, v.slice(0, 20).map(j => {
    const live = ['queued', 'running'].includes(j.status)
    return h('div', { className: 'li' }, h('span', {}, j.action.replaceAll('_', ' '), h('small', { className: j.status === 'failed' ? 'err' : '' }, live ? (j.total ? `${j.done} of ${j.total}` : j.stage || j.status) : j.status === 'failed' ? j.error : j.result?.file || j.status), live && j.total > 0 && h('div', { className: 'bar2' }, h('i', { style: { width: j.done / j.total * 100 + '%' } }))),
      live ? btn('Cancel', () => api('/api/jobs/' + j.id, { method: 'DELETE' }), { icon: 'x', cls: 'q' }) : j.result?.file && h('a', { className: 'b q', href: `/files/${S.project === '.' ? '' : S.project + '/'}${j.result.file}`, download: '' }, 'Save'))
  }))
}
function fitScreen() {
  const st = $('.stage'), s = $('.screen')
  if (!st || !s) return
  const o = S.out?.output || S.raw?.output || {}, r = (o.width || 1920) / (o.height || 1080)
  const w = Math.min(st.clientWidth - 24, (st.clientHeight - 24) * r)
  s.style.width = w + 'px'; s.style.height = w / r + 'px'
}
addEventListener('resize', () => { fitScreen(); if (S.fit) drawTimeline() })

const stillCache = new Map(), lastStill = new Map()
/** A still that is only drawn again when its scene changes. */
export function still(id, width, time) {
  const key = JSON.stringify([S.project, S.raw.style, S.raw.brand, S.raw.output, at('scenes.' + id), width, time?.toFixed(2)])
  const img = h('img', { alt: '', draggable: false })
  const have = stillCache.get(key), slot = [S.project, id, width, time?.toFixed(1)].join()
  if (have) img.src = have
  else if (lastStill.has(slot)) img.src = lastStill.get(slot)
  if (!have) line(async () => {
    if (!img.isConnected) return
    const have = stillCache.get(key)
    if (!have) { const r = await api(frameUrl({ scene: id, width, layers: false, ...(time != null && { time }) })); stillCache.set(key, URL.createObjectURL(await r.blob())) }
    img.src = stillCache.get(key)
    lastStill.set(slot, img.src)
  })
  return img
}
let queue = Promise.resolve()
const line = f => { queue = queue.then(() => new Promise(r => setTimeout(r))).then(f).catch(() => {}) }

function board() {
  const o = S.out?.output || {}
  return [h('section', { className: 'board', 'aria-label': 'Storyboard', style: { '--ar': `${o.width || 16}/${o.height || 9}` } }, (S.out?.scenes || []).map((s, i) => {
    const raw = at('scenes.' + s.id) || {}
    const f = h('figure', { className: scene() === s.id ? 'on' : '', draggable: true, tabIndex: 0, onclick: e => e.target.tagName !== 'TEXTAREA' && select('scenes.' + s.id, true),
      ondblclick: () => { S.view = 'edit'; select('scenes.' + s.id, true) },
      onkeydown: e => { if (e.target === f && e.altKey && ['ArrowLeft', 'ArrowRight'].includes(e.key)) { e.preventDefault(); moveScene(s.id, i + (e.key === 'ArrowLeft' ? -1 : 1)) } },
      ondragstart: e => e.dataTransfer.setData('text/scene', s.id), ondragover: e => e.preventDefault(), ondrop: e => { e.preventDefault(); const id = e.dataTransfer.getData('text/scene'); if (id && id !== s.id) moveScene(id, i) } },
      still(s.id, 480), h('figcaption', {}, h('b', {}, s.name || s.id), ` ${s.duration.toFixed(1)} s`),
      h('textarea', { rows: 3, value: raw.narration || '', placeholder: s.speech?.length && !raw.narration ? s.speech.map(x => `${x.who}: ${x.text}`).join('\n') : 'Narration', 'aria-label': 'Narration of ' + s.id, onchange: e => edit([e.target.value.trim() ? { op: 'set', path: `scenes.${s.id}.narration`, value: e.target.value } : { op: 'remove', path: `scenes.${s.id}.narration` }], 'Narration') }))
    return f
  }), !S.out?.scenes?.length && h('p', { className: 'hint' }, 'No scenes yet. Pick a skill on the left to add the first one.'))]
}
export const moveScene = (id, index) => index >= 0 && index < S.out.scenes.length && edit([{ op: 'move', path: 'scenes.' + id, index }], 'Move ' + id)

function code() {
  const base = S.stamp
  const t = h('textarea', { spellcheck: false, 'aria-label': 'Project file', value: JSON.stringify(S.raw, null, 2) })
  const e = h('p', { className: 'err', role: 'alert' })
  const save = async () => {
    let v
    try { v = JSON.parse(t.value) } catch (x) { e.textContent = 'Not valid JSON: ' + x.message; return }
    S.saving = true
    try { const prev = await currentRevision(); const r = await run('write_project', { project: S.project, content: v, base }); S.undo.push(prev); S.rev = r.revision; S.saving = false; toast('Saved'); await reload() } catch (x) { e.textContent = x.message } finally { S.saving = false }
  }
  t.onkeydown = x => { if ((x.ctrlKey || x.metaKey) && x.key === 's') { x.preventDefault(); save() } }
  return [h('section', { className: 'code' }, t, h('div', { className: 'row' }, btn('Save file', save, { cls: 'go' }), e))]
}

// Home -----------------------------------------------------------------
const templates = attempt(async () => {
  const t = await run('catalog', { kind: 'templates' })
  const name = h('input', { id: 'tn', value: 'my-video', required: true, pattern: '[A-Za-z0-9_\\-]+', title: 'Letters, numbers, - and _' })
  const make = id => attempt(async () => { if (!name.reportValidity()) return; await run('new_project', { project: name.value, template: id }); d.close(); await open(name.value) })
  const d = dialog('Use a template', h('div', { className: 'f' }, h('label', { htmlFor: 'tn' }, 'Folder name'), name),
    h('div', { className: 'list', style: { marginTop: '12px' } }, Object.entries(t).map(([id, about]) => h('button', { type: 'button', className: 'li', onclick: make(id) }, h('span', {}, id.replaceAll('-', ' '), h('small', {}, about))))))
})
async function home() {
  document.title = 'FrameCraft studio'
  const list = h('div', { className: 'list' }, h('p', { className: 'hint' }, 'Looking for projects'))
  const f = h('form', { onsubmit: attempt(async e => {
    e.preventDefault()
    const d = Object.fromEntries([...new FormData(f)].filter(x => x[1] !== ''))
    if (!d.prompt && !d.script) return toast('Describe the video or paste a script.', true)
    const who = $('#dw')?.value
    const go = $('.go', f); go.disabled = true
    const st = $('.state', f)
    const t = setInterval(() => { st.textContent = S.jobs.find(j => j.action === 'create_video' && j.status === 'running')?.stage || 'Starting' }, 400)
    try { const r = await job('create_video', { ...d, duration: d.duration ? +d.duration : undefined, captions: !!d.captions, ai: !!who, ...director.chosen(who) }); await open(r.project) } finally { clearInterval(t); st.textContent = ''; go.disabled = false }
  }) },
    h('div', { className: 'st' }, h('label', { htmlFor: 'pr' }, 'What is the video about?'), h('textarea', { id: 'pr', name: 'prompt', rows: 3, placeholder: 'How tides work, for ten-year-olds' })),
    h('div', { className: 'st' }, h('label', { htmlFor: 'sc' }, 'Script'), h('textarea', { id: 'sc', name: 'script', rows: 6, placeholder: 'Optional. Leave an empty line between scenes. It is read aloud and shown.' })),
    h('div', { className: 'g' },
      h('div', { className: 'st' }, h('label', { htmlFor: 'sy' }, 'Style'), h('select', { id: 'sy', name: 'style' }, h('option', { value: '' }, 'Chosen from the brief'))),
      h('div', { className: 'st' }, h('label', { htmlFor: 'kd' }, 'Kind'), h('select', { id: 'kd', name: 'kind' }, h('option', { value: '' }, 'Chosen from the brief'))),
      h('div', { className: 'st' }, h('label', { htmlFor: 'ar' }, 'Shape'), h('select', { id: 'ar', name: 'aspectRatio' }, [['16:9', 'Wide 16:9'], ['9:16', 'Vertical 9:16'], ['1:1', 'Square 1:1'], ['4:5', 'Portrait 4:5']].map(([v, l]) => h('option', { value: v }, l)))),
      h('div', { className: 'st' }, h('label', { htmlFor: 'du' }, 'Seconds'), h('input', { id: 'du', name: 'duration', type: 'number', min: 2, max: 600, placeholder: 'Fits the script' }))),
    h('div', { className: 'row wrap' }, h('label', { className: 'row' }, h('input', { type: 'checkbox', name: 'captions' }), 'Burn in captions')),
    h('div', { className: 'who' }),
    h('div', { className: 'row' }, h('button', { className: 'b go', type: 'submit' }, 'Create video'), btn('Use a template', templates, { cls: 'q' }), h('a', { className: 'b q', style: { textDecoration: 'none' }, href: 'https://github.com/swaroski/FrameCraft/blob/main/docs/GALLERY.md', target: '_blank', rel: 'noopener' }, 'See styles and shots'), h('span', { className: 'hint state', role: 'status' })))
  $('#app').replaceChildren(h('div', { className: 'home' }, h('main', {}, h('h1', {}, 'Make a video'), f), h('section', {}, h('h2', {}, 'Your projects'), list)))
  attempt(async () => {
    const [p, st, rc, dr] = await Promise.all([run('list_projects'), catalog('styles'), catalog('recipes'), run('doctor')])
    if (S.project) return
    $('#sy')?.append(...Object.keys(st).map(k => h('option', { value: k }, k)))
    $('#kd')?.append(...Object.entries(rc).map(([k, v]) => h('option', { value: k, title: v.about }, k)))
    const pick = () => $('.who')?.replaceChildren(picker(dr, 'FrameCraft, from your script', pick))
    pick()
    p.projects.sort((a, b) => b.modified - a.modified)
    list.replaceChildren(...p.projects.length ? p.projects.map(x => {
      const img = h('img', { alt: '' })
      line(async () => { if (img.isConnected && x.scenes) img.src = URL.createObjectURL(await (await api('/api/frame?' + new URLSearchParams({ project: x.project, time: 1.2, width: 256, layers: false }))).blob()) })
      return h('button', { type: 'button', className: 'li', onclick: attempt(() => open(x.project)) }, img, h('span', {}, h('b', {}, x.title || x.project), h('small', {}, `${x.project}, ${x.scenes} scene${x.scenes === 1 ? '' : 's'}`)))
    }) : [h('p', { className: 'hint' }, 'Nothing here yet. Your first video will appear in this list.')])
  })()
}

// Keys -----------------------------------------------------------------
addEventListener('keydown', e => {
  if (!S.project || $('dialog[open]')) return
  const m = e.ctrlKey || e.metaKey
  if (/INPUT|TEXTAREA|SELECT/.test(e.target.tagName)) { if (e.key === 'Escape') e.target.blur(); return }
  const fps = S.out?.output?.fps || 30
  if (m && e.key.toLowerCase() === 'z') { e.preventDefault(); e.shiftKey ? redo() : undo() }
  else if (m && e.key === 'd' && S.sel) { e.preventDefault(); const id = S.sel.split('.').at(-1); let n = 2; const up = S.sel.slice(0, -id.length - 1); while (at(`${up}.${id}-${n}`) !== undefined) n++; edit([{ op: 'duplicate', path: S.sel, id: `${id}-${n}` }], 'Duplicate ' + id) }
  else if (m || e.altKey) return
  else if (e.key === ' ' && e.target.tagName !== 'BUTTON') { e.preventDefault(); play() }
  else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); seek(S.time + (e.key === 'ArrowLeft' ? -1 : 1) * (e.shiftKey ? 1 : 1 / fps)) }
  else if (e.key === 'Home') seek(0)
  else if ((e.key === 'Delete' || e.key === 'Backspace') && S.sel) { const p = S.sel; S.sel = null; edit([{ op: 'remove', path: p }], 'Delete ' + p.split('.').at(-1)) }
  else if (e.key === 'Escape') select(null)
})

document.documentElement.dataset.theme = localStorage.getItem('theme') || 'dark'
const first = decodeURIComponent(location.hash.slice(1))
if (first) open(first).catch(e => { toast(e.message, true); S.project = null; draw() })
else draw()
loadSchema()
watch()
