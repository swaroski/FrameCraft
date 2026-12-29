const $ = s => document.querySelector(s)
const el = (tag, props = {}, ...kids) => { const n = Object.assign(document.createElement(tag), props); n.append(...kids); return n }
const nice = s => (s = s.replaceAll('-', ' '), s[0].toUpperCase() + s.slice(1))
const calm = matchMedia('(prefers-reduced-motion:reduce)').matches

// Styles: the page takes the colours and type of the chosen one.
const SIZE = { 'Press Start 2P': .5, Orbitron: .74, Syne: .82, 'Archivo Black': .86, 'JetBrains Mono': .8, 'Bebas Neue': 1.2, Caveat: 1.15 }
function wear(id) {
  const s = DATA.styles.find(s => s.id === id) || DATA.styles[0], r = document.documentElement.style, light = s.colors.bg.match(/\w\w/g).reduce((n, c) => n + parseInt(c, 16), 0) > 380
  for (const [k, v] of Object.entries({ bg: s.colors.bg, fg: s.colors.fg, muted: s.colors.muted, accent: s.colors.accent, surface: s.colors.surface, s2: s.series[1], s3: s.series[2], display: `"${s.fonts.display}"`, body: `"${s.fonts.body}"`, fit: SIZE[s.fonts.display] || 1, bodyfit: { 'Press Start 2P': .72, 'JetBrains Mono': .94, Orbitron: .92 }[s.fonts.body] || 1 })) r.setProperty('--' + k, v)
  r.colorScheme = light ? 'light' : 'dark'
  $('#style').value = s.id
  $('#about').textContent = s.about
  document.querySelectorAll('.styles button').forEach(b => b.ariaPressed = b.value === s.id)
  history.replaceState(null, '', '?style=' + s.id + location.hash)
}
$('#style').append(...DATA.styles.map(s => el('option', { value: s.id }, nice(s.id))))
$('#style').onchange = e => wear(e.target.value)
document.querySelectorAll('[data-step]').forEach(b => b.onclick = () => { const n = DATA.styles.length; wear(DATA.styles[($('#style').selectedIndex + +b.dataset.step + n) % n].id) })
$('.styles').append(...DATA.styles.map(s => el('button', { type: 'button', value: s.id, title: s.about, onclick: () => wear(s.id) }, el('img', { src: `styles/${s.id}.webp`, alt: nice(s.id), width: 640, height: 360, loading: 'lazy' }))))

// Films play with sound, one at a time.
$('.films').append(...DATA.films.map((f, i) => el('figure', { className: f.tall ? 'tall' : i ? '' : 'lead' },
  el('video', { src: `films/${f.id}.mp4`, poster: `films/${f.id}.webp`, controls: true, preload: 'none', playsInline: true, ariaLabel: f.title, onplay: e => document.querySelectorAll('.films video').forEach(v => v !== e.target && v.pause()) }),
  el('figcaption', {}, el('h3', {}, el('a', { href: 'https://github.com/swaroski/FrameCraft/tree/main/examples/' + f.id }, f.title)), el('p', {}, f.about)))))

// Shots play under the pointer or the keyboard, and as they scroll past on a touch screen.
const play = (f, on) => { const v = f.querySelector('video'); on ? v.play().catch(() => {}) : v.pause() }
const say = t => { $('.said').textContent = t; clearTimeout(say.t); say.t = setTimeout(() => $('.said').textContent = '', 2400) }
const shots = DATA.skills.map(s => {
  const cmd = `video skills apply ${s.id} my-film`
  const f = el('figure', { onpointerenter: () => play(f, true), onpointerleave: () => play(f, false) },
    el('video', { src: `skills/${s.id}.mp4`, poster: `skills/${s.id}.webp`, muted: true, loop: true, playsInline: true, preload: 'none', ariaLabel: s.about }),
    el('figcaption', {}, el('h3', {}, s.title), el('p', {}, s.about)),
    el('button', { type: 'button', className: 'copy', ariaLabel: `Copy the command for ${s.title}`, onclick: () => navigator.clipboard.writeText(cmd).then(() => say('Copied: ' + cmd), () => say(cmd)) }, s.id))
  f.lastChild.insertAdjacentHTML('afterbegin', '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 6h7v7H6zM10 6V3H3v7h3"/></svg>')
  f.addEventListener('focusin', () => play(f, true)); f.addEventListener('focusout', () => play(f, false))
  return Object.assign(f, { skill: s, words: `${s.id} ${s.title} ${s.about} ${s.category}`.toLowerCase() })
})
$('.shots').append(...shots)
if (!calm && matchMedia('(hover:none)').matches) {
  const seen = new IntersectionObserver(es => es.forEach(e => play(e.target, e.isIntersecting)), { threshold: .7 })
  shots.forEach(f => seen.observe(f))
}
let cat = ''
function filter() {
  const q = $('#find').value.toLowerCase().split(/\s+/).filter(Boolean)
  let n = 0
  for (const f of shots) n += !(f.hidden = !((!cat || f.skill.category === cat) && q.every(w => f.words.includes(w))))
  $('.none').hidden = n > 0
  $('.none').textContent = n ? '' : 'No shot matches that. Try a single word, such as map or chart.'
  document.querySelectorAll('.cats button').forEach(b => b.ariaPressed = b.value === cat)
}
$('.cats').append(...['', ...new Set(shots.map(f => f.skill.category).sort())].map(c => el('button', { type: 'button', className: 'b', value: c, onclick: () => { cat = c; filter() } }, `${c ? nice(c) : 'All'} ${shots.filter(f => !c || f.skill.category === c).length}`)))
$('#find').oninput = filter
filter()
wear(new URLSearchParams(location.search).get('style') || 'candy')
