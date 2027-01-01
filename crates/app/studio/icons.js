// One drawn set: 16 px grid, 1.6 px round strokes.
const P = {
  lock: 'M4 7.5h8v5.5H4zM5.7 7.5V5.3a2.3 2.3 0 0 1 4.6 0v2.2', unlock: 'M4 7.5h8v5.5H4zM5.7 7.5V5.3a2.3 2.3 0 0 1 4.4-.9',
  undo: 'M6 3 3 6l3 3M3 6h6.5a3.5 3.5 0 0 1 0 7H7', redo: 'm10 3 3 3-3 3M13 6H6.5a3.5 3.5 0 0 0 0 7H9', check: 'm3 8.5 3.2 3.2L13 5', sun: 'M8 5.2a2.8 2.8 0 1 0 0 5.6 2.8 2.8 0 0 0 0-5.6M8 1.5v1M8 13.5v1M1.5 8h1M13.5 8h1M3.4 3.4l.7.7M11.9 11.9l.7.7M12.6 3.4l-.7.7M4.1 11.9l-.7.7',
  first: 'M4 3.5v9M12.5 3.5 6.5 8l6 4.5z', back: 'M10 4 6 8l4 4', fwd: 'm6 4 4 4-4 4', play: 'M5 3.2v9.6L12.8 8z', pause: 'M5.5 3.5v9M10.5 3.5v9', x: 'm4 4 8 8M12 4l-8 8', plus: 'M8 3v10M3 8h10', trash: 'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5M7 7v3.5M9 7v3.5',
  director: 'M2.5 3.5h11v7h-6l-3 2.5v-2.5h-2zM5.5 6h5M5.5 8h3', skills: 'M3 2.8h4v4H3zM9 2.8h4v4H9zM3 9.2h4v4H3zM11 9v4.4M8.8 11.2h4.4', assets: 'M2.5 3.5h11v9h-11zM2.5 10.5l3-3 2.5 2.5 2-2 3.5 3M10.2 6.2h.1', people: 'M8 2.6a2.4 2.4 0 1 0 0 4.8 2.4 2.4 0 0 0 0-4.8M3.2 13.4c.3-2.8 2.2-4.2 4.8-4.2s4.5 1.4 4.8 4.2', style: 'M8 2.2a5.8 5.8 0 1 0 0 11.6c1.4 0 1.6-1 1.1-1.8-.6-1 .1-2 1.2-2h1.6c1.2 0 1.9-.9 1.9-2C13.8 4.700 11.200 2.200 8 2.200M5 7h.1M7.200 4.900h.1M10.200 5.500h.1', motion: 'M2.500 12.500c4 0 3.500-9 11-9M2.500 5h2M2.500 8h3', generate: 'M8 2.500 9.300 6.700 13.500 8 9.300 9.300 8 13.500 6.700 9.300 2.500 8 6.700 6.700z', queue: 'M3 4h10M3 8h10M3 12h6', eye: 'M1.800 8S4 4 8 4s6.200 4 6.200 4S12 12 8 12 1.800 8 1.800 8M8 6.500a1.500 1.500 0 1 0 0 3 1.500 1.500 0 0 0 0-3', off: 'M1.800 8S4 4 8 4s6.200 4 6.200 4S12 12 8 12 1.800 8 1.800 8M3 13 13 3', up: 'm4 10 4-4 4 4', down: 'm4 6 4 4 4-4', lock: 'M4 7.500h8v5.500H4zM5.700 7.500V5.300a2.300 2.300 0 0 1 4.600 0v2.200',
}
export function icon(n) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  s.setAttribute('viewBox', '0 0 16 16'); s.setAttribute('class', 'i'); s.setAttribute('aria-hidden', 'true')
  const p = document.createElementNS(s.namespaceURI, 'path'); p.setAttribute('d', P[n] || P.x); s.append(p)
  return s
}
