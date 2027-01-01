// Side panels, the property inspector and the export dialog. Forms are built from the project schema
// and the model registry, so new fields and models need no change here.
import { holding, S, $, h, btn, run, api, job, attempt, toast, edit, at, select, seek, scene, catalog, draw, drawJobs, jobList, reload, check, colorOf, frameUrl } from './app.js'

let schema = null
export const loadSchema = () => run('project_schema').then(s => { schema = s; if (S.project && S.raw) draw() }).catch(() => {})
const redraw = () => holding(() => $('.side')?.replaceWith(panels()))
const cache = {}
/** Loads once, then draws the panel again. */
function need(key, load) {
  if (cache[key] === undefined) { cache[key] = null; load().then(v => { cache[key] = v; redraw() }).catch(e => { delete cache[key]; toast(e.message, true) }) }
  return cache[key]
}
const wait = h2 => [h2, h('p', { className: 'hint' }, 'Loading')]

const TABS = [['director', 'Director'], ['skills', 'Skills'], ['assets', 'Assets'], ['people', 'Characters'], ['style', 'Style'], ['motion', 'Motion presets'], ['generate', 'Generate'], ['queue', 'Queue']]
export function panels() {
  const P = { director, skills, assets, people, style, motion, generate, queue }
  const live = S.jobs.some(j => ['queued', 'running'].includes(j.status))
  return h('aside', { className: 'side' + (S.side ? '' : ' shut'), 'aria-label': 'Tools' },
    h('nav', { className: 'rail' }, TABS.map(([k, l]) => btn(l + (k === 'queue' && live ? ' (working)' : ''), () => { S.side = S.side === k ? null : k; draw() }, { icon: k, cls: 'q', on: S.side === k }))),
    S.side && h('div', { className: 'pane', ...(S.side === 'queue' && { 'data-jobs': '' }) }, P[S.side]()))
}

// Who writes. Nothing is preselected unless it was set up or picked before, because some of these cost money.
const models = ready => (ready?.languageModel.choices || []).filter(c => c.ready)
director.who = ready => { const k = localStorage.getItem('director'); return k === '' ? '' : models(ready).find(c => c.id === k)?.id || ready?.languageModel.using || '' }
director.named = who => ['openai', 'gemini', 'openrouter', 'local'].includes(who) // These have no default model.
director.chosen = who => ({ director: who || undefined, model: (director.named(who) && localStorage.getItem('model:' + who)) || undefined })
export function picker(ready, none, changed) {
  const who = director.who(ready), lm = ready.languageModel
  return h('div', { className: 'f' },
    h('label', { htmlFor: 'dw' }, 'Written by'), h('select', { id: 'dw', onchange: e => { localStorage.setItem('director', e.target.value); changed() } }, h('option', { value: '', selected: !who }, none), models(ready).map(c => h('option', { value: c.id, selected: c.id === who }, c.name))),
    ...(director.named(who) ? [h('label', { htmlFor: 'dm' }, 'Model'), h('input', { id: 'dm', value: localStorage.getItem('model:' + who) || (lm.using === who && lm.model) || '', placeholder: 'model name', onchange: e => localStorage.setItem('model:' + who, e.target.value.trim()) })] : []))
}
// A proposal: edits the director suggests. Nothing is saved until the person keeps them.
const last = p => p.split('.').at(-1)
/** Groups edits by the item they change. Edits inside a new item belong to that item, since they need it. */
function groups(ops) {
  const out = new Map(), made = []
  for (const op of ops) {
    const p = op.op === 'insert' && op.value?.id ? `${op.path}.${op.value.id}` : op.op === 'duplicate' ? `${op.path.slice(0, op.path.lastIndexOf('.'))}.${op.id}` : op.path
    const key = made.find(m => `${p}.`.startsWith(m + '.')) || p.match(/^(scenes\.[^.]+(\.layers\.[^.]+)*|characters\.[^.]+|audio\.tracks\.[^.]+|[^.]+)/)[0]
    if (p === key && ['insert', 'duplicate'].includes(op.op)) made.push(key)
    if (!out.has(key)) out.set(key, [])
    out.get(key).push(op)
  }
  return [...out]
}
/** The edits still ticked, in their order. */
export const chosen = () => { const off = new Set(groups(S.proposal.ops).filter(([k]) => S.proposal.off.has(k)).flatMap(g => g[1])); return S.proposal.ops.filter(o => !off.has(o)) }
const brief = v => { const t = typeof v === 'string' ? v : JSON.stringify(v); return t.length > 70 ? t.slice(0, 67) + '...' : t }
function words(op, key) {
  const f = op.path === key ? '' : op.path.startsWith(key + '.') ? op.path.slice(key.length + 1) : '', was = at(op.path)
  if (op.op === 'set') return `${f || 'value'}: ${was === undefined ? brief(op.value) : `${brief(was)} to ${brief(op.value)}`}`
  if (op.op === 'insert') return `add ${op.value?.name || op.value?.type || op.value?.id || brief(op.value)}${f ? ` to ${f}` : ''}`
  if (op.op === 'remove') return f ? `remove ${f}` : 'remove it'
  if (op.op === 'move') return `move to place ${op.index + 1}`
  return `copy of ${last(op.path)}`
}
const place = k => { const p = k.split('.'); return p[0] === 'scenes' && p.length > 2 ? `${last(k)} in ${p[1]}` : p[0] === 'scenes' && p[1] ? `scene ${p[1]}` : last(k) }
function proposal() {
  const P = S.proposal, G = groups(P.ops), n = G.filter(([k]) => !P.off.has(k)).length
  const done = text => { S.chat.push({ text }); localStorage.setItem('chat:' + S.project, JSON.stringify(S.chat.slice(-60))) }
  const keep = async () => {
    const ops = chosen()
    // Cleared first, so the redraw after saving does not apply the edits twice.
    S.proposal = null
    if (await edit(ops, P.message.slice(0, 80))) { done(n === G.length ? 'Kept.' : `Kept ${n} of ${G.length} changes.`); draw() } else { S.proposal = P; draw() }
  }
  const look = k => { const id = k.startsWith('scenes.') && k.split('.')[1], s = id && S.out.scenes.find(s => s.id === id); P.show = true; if (s) { S.time = s.start + s.duration * .6; P.look = null } else P.look = id && at(k) === undefined ? id : null; draw() }
  return h('section', { className: 'prop st', 'aria-label': 'Proposed changes' }, h('h2', {}, 'Proposed changes'),
    h('div', { className: 'list' }, G.map(([k, ops]) => h('div', { className: 'li' }, h('input', { type: 'checkbox', checked: !P.off.has(k), 'aria-label': `Keep the change to ${place(k)}`, onchange: e => { e.target.checked ? P.off.delete(k) : P.off.add(k); draw() } }), h('button', { type: 'button', style: { flex: 1, textAlign: 'left', minWidth: 0 }, onclick: () => look(k) }, place(k), h('small', {}, ops.map(o => words(o, k)).join('\n')))))),
    h('div', { className: 'row' }, btn(n === G.length ? 'Keep' : `Keep ${n} of ${G.length}`, keep, { cls: 'go', off: !n }), btn('Discard', () => { S.proposal = null; done('Discarded.'); draw() }, { cls: 'q' })))
}
export function director() {
  const ready = need('doctor', () => run('doctor'))
  const say = attempt(async e => {
    e.preventDefault()
    const t = $('textarea', e.target), m = t.value.trim()
    if (!m) return
    const put = x => { S.chat.push(x); localStorage.setItem('chat:' + S.project, JSON.stringify(S.chat.slice(-60))) }
    const project = S.project
    S.draft = ''
    put({ me: true, text: m }); S.thinking = true; draw()
    try {
      const r = await job('direct', { project, message: m, focus: S.sel || undefined, propose: true, ...director.chosen(who) })
      // The answer may come after another film was opened.
      if (S.project !== project) return
      put({ text: r.note.text + (r.ops.length ? '' : '\nNothing to change.') + (r.note.rejected?.length ? `\nRefused: ${r.note.rejected.join('; ')}` : '') })
      if (r.ops.length) {
        S.proposal = { message: m, ops: r.ops, off: new Set(), show: true, look: null }
        const ids = r.ops.map(o => o.path.match(/^scenes\.([^.]+)/)?.[1]).filter(Boolean), s = S.out.scenes.find(s => ids.includes(s.id))
        if (s && !ids.includes(scene())) S.time = s.start + s.duration * .6
      }
    } catch (x) { if (S.project === project) put({ text: x.message }) } finally { S.thinking = false; draw() }
  })
  const q = h('textarea', { rows: 3, value: S.draft, oninput: e => { S.draft = e.target.value }, placeholder: 'Make the second scene calmer and move the title up', 'aria-label': 'Ask for a change', onkeydown: e => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); e.target.form.requestSubmit() } } })
  const choices = models(ready), who = director.who(ready)
  const off = ready && !choices.length
  return [h('h2', {}, 'Director'),
    off ? h('div', { className: 'st' }, h('p', { className: 'hint' }, 'The director needs a language model. Install Claude Code, Codex or Gemini CLI and sign in, or set a key for Claude, OpenAI, Gemini or OpenRouter. Then start the studio again.'), h('p', { className: 'hint' }, 'You can also work from your own agent: run `video connect codex` and its changes appear here at once.')) : h('p', { className: 'hint' }, S.sel ? `Working on ${S.sel.split('.').at(-1)}.` : 'Select something to talk about it, or ask about the whole film.'), choices.length > 0 && picker(ready, 'Choose a model', draw),
    h('div', { className: 'chat', role: 'log' }, S.chat.map(m => h('p', { className: m.me ? 'me' : '' }, m.text)), S.thinking && h('p', { className: 'hint' }, 'Thinking')),
    S.proposal && proposal(),
    h('form', { className: 'st', onsubmit: say }, q, h('div', { className: 'row' }, h('button', { className: 'b go', disabled: !who || S.thinking || !!S.proposal, title: S.proposal ? 'Keep or discard the proposed changes first' : null }, 'Ask')))]
}

function skills() {
  const T = h('h2', {}, 'Skills')
  const all = need('skills', () => run('search_skills', { limit: 500, project: S.project }))
  if (!all) return wait(T)
  const cats = [...new Set(all.skills.map(s => s.category))].sort()
  const box = h('div', { className: 'list' })
  const fill = attempt(async () => {
    const q = S.skillQ || '', c = S.skillC || ''
    const v = q ? (await run('search_skills', { query: q, limit: 60, project: S.project })).skills : all.skills
    box.replaceChildren(...v.filter(s => !c || s.category === c).map(s => h('button', { type: 'button', className: 'li', onclick: () => skillDialog(s.id) }, h('span', {}, s.name, h('small', {}, s.description)))))
    if (!box.children.length) box.append(h('p', { className: 'hint' }, 'No skill fits. Try other words.'))
  })
  fill()
  let t
  return [T, h('input', { type: 'search', placeholder: 'What should the shot do?', 'aria-label': 'Search skills', value: S.skillQ || '', oninput: e => { S.skillQ = e.target.value; clearTimeout(t); t = setTimeout(fill, 250) } }),
    h('select', { 'aria-label': 'Category', onchange: e => { S.skillC = e.target.value; fill() } }, h('option', { value: '' }, `All ${all.total} skills`), cats.map(c => h('option', { value: c, selected: S.skillC === c }, c.replace('-', ' ')))), box]
}
const skillDialog = attempt(async id => {
  const s = await run('get_skill', { id, project: S.project })
  const f = h('form', { className: 'f' }, Object.entries(s.example.params || {}).flatMap(([k, p]) => [h('label', { htmlFor: 'p-' + k, title: p.about }, k), h('input', { id: 'p-' + k, name: k, value: p.default ?? '', title: p.about })]))
  const body = (s.guide.match(/## Use it\n([\s\S]*?)(?=\n## |$)/)?.[1] || '').trim(), mist = (s.guide.match(/## Common mistakes\n([\s\S]*?)(?=\n## |$)/)?.[1] || '').trim()
  const cur = scene()
  const add = into => attempt(async () => {
    const params = {}
    for (const [k, v] of new FormData(f)) { const d = s.example.params[k].default; if (String(d) !== v) params[k] = typeof d === 'number' ? +v : v }
    const i = S.out.scenes.findIndex(x => x.id === cur)
    const before = S.rev
    const r = await run('apply_skill', { project: S.project, skill: id, params, ...(into ? { into: cur } : { index: i < 0 ? undefined : i + 1 }) })
    S.undo.push(before || r.revision - 1); S.rev = r.revision; S.redo = []
    d.close(); await reload()
    if (!into) { const op = r.ops.find(o => o.path === 'scenes'); if (op) select('scenes.' + op.value.id, true) }
  })
  const d = dialog(s.name, h('p', {}, s.description), h('p', { className: 'hint', style: { margin: '8px 0' } }, body), f, mist && h('p', { className: 'hint', style: { marginTop: '10px' } }, 'Avoid: ' + mist.replace(/^- /gm, '').replaceAll('\n', ' ')), h('div', { className: 'foot' }, cur && btn('Add to this scene', add(true)), btn('Add as new scene', add(false), { cls: 'go' })))
})

function assets() {
  const list = Object.entries(S.raw?.assets || {})
  const up = attempt(async file => {
    if (!file) return
    const lic = $('#lic').value.trim()
    if (!lic) { $('#lic').focus(); return toast('Say under which licence you may use the file, for example CC0-1.0 or own work.', true) }
    const { src } = await (await api('/api/upload?' + new URLSearchParams({ project: S.project, name: file.name }), { method: 'PUT', body: file })).json()
    let id = file.name.replace(/\.[^.]+$/, '').replace(/[^a-zA-Z0-9]+/g, '-').replace(/^-|-$/g, '') || 'asset', n = 2
    const base = id; while (S.raw.assets?.[id]) id = `${base}-${n++}`
    await edit([{ op: 'set', path: 'assets.' + id, value: { src, license: lic, source: $('#src').value.trim() } }], 'Add ' + id)
  })
  const drop = h('label', { className: 'b', ondragover: e => e.preventDefault(), ondrop: e => { e.preventDefault(); up(e.dataTransfer.files[0]) } }, 'Choose or drop a file', h('input', { type: 'file', hidden: true, onchange: e => up(e.target.files[0]) }))
  const place = id => {
    const src = S.raw.assets[id].src, s = scene()
    if (!s) return toast('Add a scene first.')
    const type = /\.(mp4|mov|webm|mkv)$/i.test(src) ? 'video' : /\.(png|jpe?g|webp|svg|gif)$/i.test(src) ? 'image' : null
    if (!type) return select('assets.' + id)
    let n = id, i = 2; while (at(`scenes.${s}.layers.${n}`)) n = `${id}-${i++}`
    edit([{ op: 'insert', path: `scenes.${s}.layers`, value: { id: n, type, src: id, ...(type === 'image' ? { width: '50%' } : { width: '100%', height: '100%' }) } }], 'Place ' + id).then(ok => ok && select(`scenes.${s}.layers.${n}`))
  }
  return [h('h2', {}, 'Assets'), h('div', { className: 'f' }, h('label', { htmlFor: 'lic' }, 'Licence'), h('input', { id: 'lic', placeholder: 'CC0-1.0, own work' }), h('label', { htmlFor: 'src' }, 'Source'), h('input', { id: 'src', placeholder: 'Address or author' })), drop,
    h('div', { className: 'list' }, list.map(([id, a]) => h('div', { className: 'li' + (S.sel === 'assets.' + id ? ' on' : '') },
      /\.(png|jpe?g|webp|svg|gif)$/i.test(a.src) ? h('img', { alt: '', loading: 'lazy', src: `/files/${S.project === '.' ? '' : S.project + '/'}${a.src}` }) : null,
      h('button', { type: 'button', style: { flex: 1, textAlign: 'left', minWidth: 0 }, onclick: () => select('assets.' + id) }, id, h('small', { className: a.license ? '' : 'err' }, a.license || 'No licence recorded')), btn('Place in scene', () => place(id), { icon: 'plus', cls: 'q' }))),
      !list.length && h('p', { className: 'hint' }, 'Pictures, video, sound, 3D models, fonts and data used by this film are listed here with their licences.'))]
}

function people() {
  const v = Object.entries(S.raw?.characters || {})
  const add = () => { let n = 1; while (S.raw.characters?.['person' + n]) n++; edit([{ op: 'set', path: 'characters.person' + n, value: { name: 'Person ' + n, hairStyle: ['short', 'bob', 'curly', 'bun', 'spiky'][n % 5], top: ['#e4572e', '#2f6f73', '#f2b134', '#5b3fd4'][n % 4] } }], 'New character').then(ok => ok && select('characters.person' + n)) }
  const place = id => { const s = scene(); if (!s) return toast('Add a scene first.'); let n = id, i = 2; while (at(`scenes.${s}.layers.${n}`)) n = `${id}-${i++}`; const hh = S.out.output.height; edit([{ op: 'insert', path: `scenes.${s}.layers`, value: { id: n, type: 'character', character: id, x: '50%', y: '95%', anchor: [.5, 1], height: Math.round(hh * .62) } }], 'Place ' + id).then(ok => ok && select(`scenes.${s}.layers.${n}`)) }
  return [h('h2', {}, 'Characters'), h('div', { className: 'list' }, v.map(([id, c]) => h('div', { className: 'li' + (S.sel === 'characters.' + id ? ' on' : '') }, h('span', { className: 'swatches', style: { flex: 'none' } }, [c.hair || '#3b2a20', c.skin || '#e8b48c', c.top || '#4a6fa5', c.bottom || '#2b2f3a'].map(k => h('i', { style: { background: k } }))), h('button', { type: 'button', style: { flex: 1, textAlign: 'left' }, onclick: () => select('characters.' + id) }, c.name || id, h('small', {}, c.voice || 'No voice chosen')), btn('Place in scene', () => place(id), { icon: 'plus', cls: 'q' }))),
    !v.length && h('p', { className: 'hint' }, 'A character keeps the same look and voice in every scene.')), btn('New character', add)]
}

function style() {
  const T = h('h2', {}, 'Style'), v = need('styles', () => catalog('styles'))
  if (!v) return wait(T)
  return [T, h('div', { className: 'list' }, Object.entries(v).map(([k, s]) => h('button', { type: 'button', className: 'li' + (S.raw.style === k ? ' on' : ''), 'aria-pressed': S.raw.style === k, onclick: () => edit([{ op: 'set', path: 'style', value: k }], 'Style ' + k) }, h('span', { className: 'swatches', style: { flex: 'none' } }, ['bg', 'surface', 'fg', 'accent', 'accent2'].map(c => h('i', { style: { background: s.colors[c] } }))), h('span', {}, k, h('small', {}, s.description)))))]
}
function motion() {
  const T = h('h2', {}, 'Motion presets'), v = need('motion', () => catalog('motion'))
  if (!v) return wait(T)
  const y = S.sel?.includes('.layers.')
  const use = (slot, k) => edit([{ op: 'set', path: `${S.sel}.${slot}`, value: slot === 'loop' ? { preset: k } : { ...(typeof at(`${S.sel}.${slot}`) === 'object' ? at(`${S.sel}.${slot}`) : {}), preset: k } }], `${slot} ${k}`)
  return [T, h('p', { className: 'hint' }, y ? `Choose how ${S.sel.split('.').at(-1)} enters, leaves or keeps moving.` : 'Select a layer first.'), h('div', { className: 'list' }, Object.entries(v).map(([k, d]) => h('div', { className: 'li' }, h('span', {}, k, h('small', {}, d)), y && ['in', 'out', 'loop'].map(s => btn(s, () => use(s, k), { cls: 'q', title: `Use ${k} as ${s}` })))))]
}

function generate() {
  const T = h('h2', {}, 'Generate'), reg = need('models', () => run('list_models')), past = need('gen:' + S.project, () => run('generations', { project: S.project }))
  if (!reg) return wait(T)
  const names = Object.keys(reg.models).sort((a, b) => reg.models[b].ready - reg.models[a].ready || (reg.providers[reg.models[b].provider]?.kind === 'builtin') - (reg.providers[reg.models[a].provider]?.kind === 'builtin') || a.localeCompare(b))
  const k = S.model && reg.models[S.model] ? S.model : names[0], m = reg.models[k]
  const field = (n, p) => p.enum?.length ? h('select', { name: n }, h('option', { value: '' }, n === 'p:aspect_ratio' ? 'Same as the film' : ''), p.enum.map(o => h('option', { value: o, selected: o === p.default && n !== 'p:aspect_ratio' }, String(o)))) : p.type === 'boolean' ? h('input', { type: 'checkbox', name: n, checked: !!p.default }) : h('input', { name: n, type: ['number', 'integer'].includes(p.type) ? 'number' : 'text', step: p.type === 'integer' ? 1 : 'any', min: p.min, max: p.max, value: p.default ?? '', required: p.required })
  const cost = (r, s) => { const c = m.prices?.[r] != null ? m.prices[r] * (s || 1) : Object.keys(m.prices || {}).length ? null : m.cost; return c > 0 ? `About $${+c.toFixed(3)}` : '' }
  const send = attempt(async e => {
    e.preventDefault()
    const d = new FormData(e.target), params = {}, inputs = {}
    for (const [n, p] of Object.entries(m.params)) { const v = d.get('p:' + n); if (p.type === 'boolean') params[n] = v === 'on'; else if (v) params[n] = ['number', 'integer'].includes(p.type) ? +v : v }
    for (const n of Object.keys(m.inputs)) { const v = d.get('i:' + n); if (v) inputs[n] = v === 'film' ? `film@${S.time.toFixed(3)}` : v }
    const asset = d.get('asset') || undefined
    toast('Started. You can keep working.')
    try { const r = await job('generate', { project: S.project, model: k, prompt: d.get('prompt') || '', params, inputs, asset }); toast(`Finished ${r.asset || r.file}`) } finally { delete cache['gen:' + S.project]; redraw() }
  })
  const f = h('form', { className: 'st', onsubmit: send, oninput: e => { const d = new FormData(e.currentTarget); if (m.ready) e.currentTarget.querySelector('.row .hint').textContent = cost(d.get('p:resolution'), +d.get('p:duration')) } }, h('textarea', { name: 'prompt', rows: 3, placeholder: m.task === 'speech' ? 'Text to speak' : 'Describe it', 'aria-label': 'Prompt' }),
    h('div', { className: 'f' }, Object.entries(m.inputs).flatMap(([n, p]) => [h('label', { title: p.about }, n), h('select', { name: 'i:' + n, required: p.required }, h('option', { value: '' }, p.required ? 'Choose an asset' : 'None'), p.kind === 'image' && h('option', { value: 'film' }, 'The film at the playhead'), Object.keys(S.raw.assets || {}).map(a => h('option', { value: a }, a)))]), Object.entries(m.params).flatMap(([n, p]) => { const e = field('p:' + n, p); e.title = p.about || ''; return [h('label', { title: p.about }, n), e] }), h('label', {}, 'Save as'), h('input', { name: 'asset', placeholder: 'asset id', pattern: '[A-Za-z0-9_\\-]+' })),
    h('div', { className: 'row' }, h('button', { className: 'b go', disabled: !m.ready }, 'Generate'), h('span', { className: 'hint' }, m.ready && cost(m.params.resolution?.default, m.params.duration?.default) || (m.ready ? '' : `Set the key for ${m.provider} first`))))
  return [T, h('select', { 'aria-label': 'Model', onchange: e => { S.model = e.target.value; redraw() } }, names.map(n => h('option', { value: n, selected: n === k }, `${n} (${reg.models[n].task}${reg.models[n].ready ? '' : ', not set up'})`))), h('p', { className: 'hint' }, m.about), f,
    past?.generations?.length ? [h('h2', {}, 'Earlier'), h('div', { className: 'list' }, past.generations.map(g => h('div', { className: 'li' }, h('span', {}, g.request.prompt || g.request.model, h('small', { className: g.status === 'failed' ? 'err' : '' }, g.status === 'failed' ? g.error : `${g.request.model}, ${g.output || g.status}`)))))] : null]
}
function queue() { return [h('h2', {}, 'Queue'), jobList()] }

// Inspector ------------------------------------------------------------
function resolve(s) { while (s?.$ref) { const { $ref, ...rest } = s; s = { ...schema.$defs[$ref.split('/').at(-1)], ...rest } } if (s?.anyOf) { const v = s.anyOf.filter(x => x.type !== 'null'); if (v.length === 1) return { ...resolve(v[0]), description: s.description } } return s }
/** Finds the schema of the value at a path. */
function describe(path) {
  if (!schema) return null
  let s = resolve(schema), v = S.raw
  for (const k of path.split('.')) {
    v = Array.isArray(v) ? v.find(x => x?.id === k) ?? v[k] : v?.[k]
    s = resolve(s?.properties?.[k] || s?.items || (typeof s?.additionalProperties === 'object' ? s.additionalProperties : null))
    if (s?.allOf) s = { properties: merge(s, v?.type) }
    else if (s?.oneOf && v?.type) s = { properties: variant(s, v.type) }
    if (!s) return null
  }
  return s
}
const variant = (s, type) => { const x = s.oneOf.map(resolve).find(o => o.properties?.type?.const === type); return x?.properties || {} }
const merge = (s, type) => Object.assign({}, ...s.allOf.map(resolve).map(x => x.oneOf ? variant(x, type) : x.properties))
const options = s => { const v = s?.enum || (s?.oneOf?.every(o => o.const != null) && s.oneOf.map(o => o.const)); return v || null }

export function inspector() {
  const tabs = [['props', 'Properties'], ['layers', 'Layers'], ['checks', 'Checks'], ['history', 'History']]
  const B = { props, layers, checks, history: past }
  return h('aside', { className: 'ins', 'aria-label': 'Details', ...(S.checking && { 'data-jobs': '' }) }, h('div', { className: 'tabs', role: 'tablist' }, tabs.map(([k, l]) => h('button', { type: 'button', role: 'tab', className: 'b q', 'aria-selected': String(S.tab === k), onclick: () => { S.tab = k; draw() } }, l))), B[S.tab]())
}
const isColor = (k, v) => typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v) && /colou?r|fill|top|bottom|hair|skin|bg|accent|stroke|background/i.test(k)
const FIRST = ['text', 'narration', 'name', 'duration', 'src', 'character', 'x', 'y', 'width', 'height', 'size', 'color', 'fill', 'font', 'weight', 'start', 'end', 'in', 'out', 'loop', 'opacity', 'scale', 'rotation']
function props() {
  const path = S.sel || (scene() ? 'scenes.' + scene() : null)
  if (!path) return film()
  const node = at(path), d = describe(path)?.properties || {}
  if (node === undefined) return film()
  const type = node.type, id = path.split('.').at(-1)
  const set = (k, v) => edit([v === undefined ? { op: 'remove', path: `${path}.${k}` } : { op: 'set', path: `${path}.${k}`, value: v }], `${id} ${k}`)
  const keys = Object.keys(node).filter(k => !['id', 'type', 'layers', 'skills', 'objects', 'speech', 'sfx', 'locked'].includes(k)).sort((a, b) => (FIRST.indexOf(a) + 1 || 99) - (FIRST.indexOf(b) + 1 || 99))
  const spare = Object.keys(d).filter(k => node[k] === undefined && !['id', 'type', 'layers', 'locked'].includes(k)).sort()
  const rows = keys.flatMap(k => field(k, node[k], resolve(d[k]), v => set(k, v)))
  const chips = path.split('.').filter((_, i) => i % 2 === 1)
  return [h('div', { className: 'row wrap' }, chips.map((c, i) => btn(c, () => select(path.split('.').slice(0, i * 2 + 2).join('.')), { cls: 'q', on: i === chips.length - 1 ? true : null })), type && h('span', { className: 'hint' }, type)),
    h('div', { className: 'f' }, rows),
    spare.length > 0 && h('select', { 'aria-label': 'Add a property', onchange: e => { const k = e.target.value; if (k) set(k, blank(k, resolve(d[k]))) } }, h('option', { value: '' }, 'Add a property'), spare.map(k => h('option', { value: k, title: resolve(d[k])?.description }, k))),
    lists(path, node),
    h('div', { className: 'row wrap' }, path.startsWith('scenes.') && path.split('.').length === 2 && [btn('Add text', () => addLayer(path, { id: 'text', type: 'text', text: 'New text', size: 90 })), btn('Add shape', () => addLayer(path, { id: 'shape', type: 'shape', shape: 'rect', width: 400, height: 240, fill: 'accent' }))],
      'locked' in d && lock(path, node, true),
      btn('Duplicate', () => { let n = 2; const up = path.slice(0, -id.length - 1); while (at(`${up}.${id}-${n}`) !== undefined) n++; edit([{ op: 'duplicate', path, id: `${id}-${n}` }], 'Duplicate ' + id) }, { cls: 'q', off: !path.startsWith('scenes.') }), btn('Delete', () => { S.sel = null; edit([{ op: 'remove', path }], 'Delete ' + id) }, { cls: 'q' }))]
}
const lock = (path, node, text) => btn(node.locked ? 'Unlock' : 'Lock', () => edit([node.locked ? { op: 'remove', path: path + '.locked' } : { op: 'set', path: path + '.locked', value: true }], `${node.locked ? 'Unlock' : 'Lock'} ${last(path)}`), { icon: node.locked ? 'lock' : 'unlock', text, cls: 'q', on: node.locked ? true : null, title: node.locked ? 'Unlock, so AI may change this again' : 'Lock, so AI and automatic repair leave this alone' })
function addLayer(path, v) { let n = 1; while (at(`${path}.layers.${v.id}${n > 1 ? n : ''}`)) n++; if (n > 1) v.id += n; edit([{ op: 'insert', path: path + '.layers', value: v }], 'Add ' + v.id).then(ok => ok && select(`${path}.layers.${v.id}`)) }
const blank = (k, s) => { const o = options(s); if (o) return o[0]; if (s?.default != null && s.default !== '') return s.default; const t = [].concat(s?.type || [])[0]; return /colou?r|fill/i.test(k) ? 'accent' : ['in', 'out'].includes(k) ? { preset: 'fade' } : k === 'loop' ? { preset: 'float' } : t === 'number' || t === 'integer' ? 0 : t === 'boolean' ? true : t === 'array' ? [] : t === 'object' ? {} : t === 'string' ? '' : 0 }
let uid = 0
function field(k, v, s, set) {
  const id = 'f' + ++uid, tip = s?.description || null, lab = h('label', { htmlFor: id, title: tip }, k)
  const parse = t => t.trim() === '' ? undefined : !isNaN(+t) ? +t : t
  if (typeof v === 'boolean') return [lab, h('input', { id, type: 'checkbox', checked: v, title: tip, onchange: e => set(e.target.checked) })]
  const o = options(s)
  if (o && (v == null || typeof v !== 'object')) return [lab, h('select', { id, title: tip, onchange: e => set(e.target.value) }, o.map(x => h('option', { value: x, selected: x === v }, x)))]
  if (v && typeof v === 'object') {
    const flat = Array.isArray(v) && v.length <= 4 && v.every(n => typeof n === 'number')
    if (flat) return [lab, h('div', { className: 'row' }, v.map((n, i) => h('input', { type: 'number', step: 'any', value: n, 'aria-label': `${k} ${i + 1}`, onchange: e => set(v.map((m, j) => j === i ? +e.target.value : m)) })))]
    const t = JSON.stringify(v, null, 1).replace(/\n\s+(?=[\d\]"-])/g, ' '), long = JSON.stringify(v)
    return [h('label', { className: 'w', htmlFor: id, title: tip }, k), h('textarea', { id, className: 'w j', spellcheck: false, rows: Math.min(10, Math.max(2, Math.ceil(long.length / 34))), value: long.length < 90 ? long : t, title: tip, onchange: e => { try { set(e.target.value.trim() ? JSON.parse(e.target.value) : undefined) } catch (x) { toast(`${k} is not valid JSON: ${x.message}`, true) } } })]
  }
  if (['text', 'narration', 'notes', 'code', 'tex'].includes(k)) return [h('label', { className: 'w', htmlFor: id }, k), h('textarea', { id, className: 'w', rows: Math.min(8, Math.max(2, Math.ceil(String(v).length / 32))), value: v, onchange: e => set(e.target.value) })]
  const inp = h('input', { id, value: v ?? '', title: tip, onchange: e => set(typeof v === 'string' && isNaN(+v) ? (e.target.value === '' ? undefined : parse(e.target.value)) : parse(e.target.value)), onkeydown: e => { if (typeof v !== 'number' || !['ArrowUp', 'ArrowDown'].includes(e.key)) return; e.preventDefault(); const st = (Math.abs(v) >= 20 ? 1 : .05) * (e.shiftKey ? 10 : 1); e.target.value = +(+e.target.value + (e.key === 'ArrowUp' ? st : -st)).toFixed(3) } })
  return [lab, isColor(k, v) ? h('div', { className: 'row' }, h('input', { type: 'color', value: v, 'aria-label': k, onchange: e => set(e.target.value) }), inp) : inp]
}
function lists(path, node) {
  const out = []
  if (node.type === 'world') out.push(h('h2', {}, 'Objects'), h('p', { className: 'hint' }, 'Drag the selected picture to turn the camera.'), h('div', { className: 'list' }, (node.objects || []).map(o => h('button', { type: 'button', className: 'li', onclick: () => select(`${path}.objects.${o.id}`) }, h('i', { className: 'dot', style: { '--k': colorOf('world') } }), h('span', {}, o.id, h('small', {}, [o.shape, o.material].filter(Boolean).join(', ')))))))
  for (const k of ['speech', 'sfx']) if (node[k]?.length) out.push(h('h2', {}, k === 'speech' ? 'Speech' : 'Sound effects'), h('div', { className: 'list' }, node[k].map((x, i) => h('button', { type: 'button', className: 'li', onclick: () => select(`${path}.${k}.${i}`) }, h('span', {}, x.text || x.name, h('small', {}, x.who || `at ${x.at || 0}`))))))
  return out
}
function film() {
  const r = S.raw, set = (k, v) => edit([v === undefined ? { op: 'remove', path: k } : { op: 'set', path: k, value: v }], k)
  return [h('h2', {}, 'Film'), h('div', { className: 'f' }, field('title', r.title || '', null, v => set('title', v)), field('language', r.language || 'en', null, v => set('language', v)), ...['width', 'height', 'fps', 'loudness'].flatMap(k => field(k, r.output?.[k] ?? { width: 1920, height: 1080, fps: 30, loudness: -14 }[k], null, v => set('output.' + k, v))), field('voice', r.audio?.voice || '', null, v => set('audio.voice', v)), field('captions', r.captions?.burn || false, null, v => set('captions.burn', v)))]
}
function layers() {
  const s = scene(), raw = s && at('scenes.' + s)
  if (!raw) return h('p', { className: 'hint' }, 'No scene selected.')
  const row = (y, p, depth, i, n) => [h('div', { className: 'li' + (S.sel === p ? ' on' : ''), style: { paddingLeft: 8 + depth * 14 + 'px' } }, h('i', { className: 'dot', style: { '--k': colorOf(y.type) } }), h('button', { type: 'button', style: { flex: 1, textAlign: 'left', minWidth: 0 }, onclick: () => { S.sel = p; draw() } }, y.id, h('small', {}, y.type)),
    btn('Move up', () => edit([{ op: 'move', path: p, index: i + 1 }], 'Order'), { icon: 'up', cls: 'q', off: i === n - 1 }), btn('Move down', () => edit([{ op: 'move', path: p, index: i - 1 }], 'Order'), { icon: 'down', cls: 'q', off: i === 0 }), lock(p, y), btn(y.hidden ? 'Show' : 'Hide', () => edit([{ op: 'set', path: p + '.hidden', value: !y.hidden }], y.hidden ? 'Show' : 'Hide'), { icon: y.hidden ? 'off' : 'eye', cls: 'q' })),
  ...(y.layers || []).map((c, j, a) => row(c, `${p}.layers.${c.id}`, depth + 1, j, a.length)).reverse()]
  const v = raw.layers || []
  return [h('h2', {}, `Layers of ${raw.name || s}`), h('div', { className: 'list' }, v.map((y, i) => row(y, `scenes.${s}.layers.${y.id}`, 0, i, v.length)).reverse()), !v.length && h('p', { className: 'hint' }, 'This scene is empty.')]
}
function checks() {
  const r = S.report, j = S.jobs.find(j => j.action === 'check' && ['queued', 'running'].includes(j.status))
  if (S.checking) return h('p', { className: 'hint' }, j?.stage || 'Checking')
  if (!r) return [h('p', { className: 'hint' }, 'Checks draw sample frames and measure readability, contrast, overlap, movement, sound and timing.'), h('div', { className: 'row' }, btn('Check now', check, { cls: 'go' }))]
  const go = i => { const p = i.path; if (i.time != null) S.time = i.time; let q = p; while (q && at(q) === undefined) q = q.includes('.') ? q.slice(0, q.lastIndexOf('.')) : ''; S.sel = q || null; draw() }
  return [h('div', { className: 'row' }, h('h2', { style: { flex: 1 } }, `Score ${r.score}`), btn('Repair', () => check(null, true), { off: !r.issues.some(i => i.fix?.length) }), btn('Check again', check, { cls: 'q' })),
    h('div', { className: 'f' }, Object.entries(r.groups).filter(g => g[1] < 100).flatMap(([k, v]) => [h('label', {}, k), h('div', { className: 'bar2' }, h('i', { style: { width: v + '%' } }))])),
    h('div', { className: 'list' }, r.issues.map(i => h('div', { className: 'li' }, h('button', { type: 'button', style: { flex: 1, textAlign: 'left', minWidth: 0 }, onclick: () => go(i) }, h('span', { className: i.severity === 'error' ? 'err' : '' }, i.message), h('small', {}, `${i.path.replace(/^scenes\./, '') || 'film'}${i.time != null ? `, ${i.time.toFixed(1)} s` : ''}`)), i.fix?.length > 0 && btn('Fix', async () => { if (await edit(i.fix, 'Fix ' + i.code)) { r.issues = r.issues.filter(x => x !== i); draw() } }, { cls: 'q' })))), !r.issues.length && h('p', { className: 'hint' }, 'Nothing to report.')]
}
function past() {
  const box = h('div', { className: 'list' }, h('p', { className: 'hint' }, 'Loading'))
  run('history', { project: S.project }).then(r => box.replaceChildren(...r.revisions.slice().reverse().map(v => h('div', { className: 'li' }, h('span', {}, v.label, h('small', {}, `Revision ${v.n}, ${new Date(v.unix * 1000).toLocaleString()}`)), btn('Restore', attempt(async () => { const n = S.rev || r.revisions.length; const x = await run('restore', { project: S.project, revision: v.n }); S.undo.push(n); S.rev = x.revision; await reload() }), { cls: 'q' }))), ...r.revisions.length ? [] : [h('p', { className: 'hint' }, 'Changes are recorded from the first edit on.')])).catch(e => toast(e.message, true))
  return [h('h2', {}, 'History'), box]
}

// Export ---------------------------------------------------------------
export function dialog(title, ...kids) {
  const d = h('dialog', { onclose: () => d.remove(), onclick: e => e.target === d && d.close() }, h('h2', {}, title), ...kids)
  document.body.append(d); d.showModal()
  return d
}
export function exportDialog() {
  const F = [['mp4', 'MP4, H.264, plays everywhere'], ['hevc', 'MP4, H.265, smaller'], ['webm', 'WebM, VP9'], ['mov', 'MOV, ProRes, for editing'], ['gif', 'GIF, no sound'], ['png', 'PNG frames'], ['wav', 'Sound only, WAV'], ['subtitles', 'Subtitles, SRT and VTT'], ['stems', 'Sound stems, WAV'], ['poster', 'Poster image'], ['page', 'Web page with player'], ['source', 'Project archive']]
  const f = h('form', { className: 'f' },
    h('label', { htmlFor: 'xf' }, 'Format'), h('select', { id: 'xf', name: 'format' }, F.map(([v, l]) => h('option', { value: v }, l))),
    h('label', { htmlFor: 'xv' }, 'Shape'), h('select', { id: 'xv', name: 'variant' }, h('option', { value: '' }, `${S.out?.output?.width} × ${S.out?.output?.height}`), (S.out?.output?.variants || []).map(v => h('option', { value: v }, v))),
    h('label', { htmlFor: 'xs' }, 'Size'), h('select', { id: 'xs', name: 'scale' }, [['1', 'Full'], ['0.6667', 'Two thirds'], ['0.5', 'Half'], ['2', 'Double']].map(([v, l]) => h('option', { value: v }, l))),
    h('label', { htmlFor: 'xc' }, 'Quality'), h('select', { id: 'xc', name: 'crf' }, [['', 'Project setting'], ['14', 'Very high'], ['20', 'High'], ['26', 'Small file']].map(([v, l]) => h('option', { value: v }, l))),
    h('label', { htmlFor: 'xl' }, 'Language'), h('input', { id: 'xl', name: 'locale', placeholder: 'Original, or a file in locales' }),
    h('label', { htmlFor: 'xh' }, 'Hardware'), h('input', { id: 'xh', name: 'hardware', type: 'checkbox', title: 'Use a hardware encoder when one works' }))
  const go = attempt(async () => {
    const v = Object.fromEntries([...new FormData(f)].filter(x => x[1] !== '')), look = { project: S.project, variant: v.variant, locale: v.locale }
    d.close(); S.side = 'queue'; draw()
    const r = ['subtitles', 'stems', 'poster', 'page', 'source'].includes(v.format) ? await job('export', { ...look, what: v.format }) : await job('render', { ...look, format: v.format, scale: +v.scale, crf: v.crf ? +v.crf : undefined, hardware: !!v.hardware })
    toast('Written to ' + (r.file || r.files?.[0] || 'the renders folder'))
  })
  const d = dialog('Export', f, h('div', { className: 'foot' }, btn('Cancel', () => d.close(), { cls: 'q' }), btn('Start', go, { cls: 'go' })))
}
