// SVG paths are application artwork only. Labels from the model and SDK stay in text nodes.
const drawings: Record<string, string> = {
  stack: '<path d="m2 6 10-4 10 4-10 4zM2 12l10 4 10-4M2 18l10 4 10-4"/>',
  edition: '<path d="M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1Zm0 0v14M5 9h4M5 12h3"/>',
  previous: '<path d="m15 6-6 6 6 6"/>',
  next: '<path d="m9 6 6 6-6 6"/>',
  windowed: '<path d="M3 9h6V3m6 0v6h6M3 15h6v6m6 0v-6h6"/>',
  fullscreen: '<path d="M3 9V4h6m6 0h6v5m0 6v5h-6m-6 0H3v-5"/>',
  globe: '<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>',
  visualize: '<rect x="2" y="6" width="20" height="15" rx="3"/><circle cx="12" cy="13.5" r="4.25"/><path d="m7 6 2-3h6l2 3M18.5 9h.4"/>',
  trash: '<path d="M3 6h18M9 6V3h6v3m-10 0 1 15h12l1-15m-9 4v7m4-7v7"/>',
  plugins: '<path d="M4 4h5a3 3 0 1 1 6 0h5v5a3 3 0 1 0 0 6v5h-5a3 3 0 1 0-6 0H4v-5a3 3 0 1 1 0-6Z"/>',
  agent: '<path d="m8 6-6 6 6 6m8-12 6 6-6 6M14 4l-4 16"/>',
  section: '<path d="M5 8V5l7-3 7 3v3M5 14v4l7 4 7-4v-4M12 16v6"/><path class="wash" d="M2 12 12 7l10 5-10 5z"/>',
  flip: '<path d="M3 8h18l-5-5M21 16H3l5 5"/>',
  edit: '<path d="m4 15-1 6 6-1L21 8a2 2 0 0 0 0-3l-2-2a2 2 0 0 0-3 0L4 15Zm10-9 5 5M4 15l5 5"/>',
  select: '<path fill="currentColor" d="m5 3 14 10.5-6.9.9L8.7 21z"/>',
  pan: '<path d="M7 12V5a1.5 1.5 0 0 1 3 0v5-7a1.5 1.5 0 0 1 3 0v7-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v8c0 4-2.8 7-6.5 7-2.6 0-4.1-1-5.8-3.1L2.5 13a1.65 1.65 0 0 1 2.4-2.25L7 13z"/>',
  wall: '<path class="wash" d="M3 9 17 2l4 2v11l-14 7-4-2Z"/><path d="m3 9 4 2 14-7M7 11v11m6-14v11"/>',
  opening: '<path class="wash" d="m7 4 9 2v15l-9-2Z"/><path d="M4 20V3h15v17M2 21h5m9 0h6M13 13v1"/>',
  polygon: '<path class="wash" d="m4 8 9-5 8 7-3 10H7Z"/><g fill="white"><rect x="2.5" y="6.5" width="3" height="3" rx=".5"/><rect x="11.5" y="1.5" width="3" height="3" rx=".5"/><rect x="19.5" y="8.5" width="3" height="3" rx=".5"/><rect x="16.5" y="18.5" width="3" height="3" rx=".5"/><rect x="5.5" y="18.5" width="3" height="3" rx=".5"/></g>',
  move: '<path d="M12 2v20M2 12h20M9 5l3-3 3 3M5 9l-3 3 3 3m14-6 3 3-3 3M9 19l3 3 3-3"/>',
  pushpull: '<path class="wash" d="m3 12 9-4 9 4v6l-9 4-9-4z"/><path d="m3 12 9 4 9-4m-9 4v6"/><path stroke="currentColor" d="M12 12V1.5M9 4.5l3-3 3 3"/>',
  place: '<path class="wash" d="M5 12V6q0-2 2-2h10q2 0 2 2v6M4 18V10q3 0 3 3v1h10v-1q0-3 3-3v8z"/><path d="M6 18v3m12-3v3"/>',
  route: '<path d="M3 18h6q3 0 3-3V9q0-3 3-3h6"/><circle class="wash" cx="4" cy="18" r="2.4"/><circle class="wash" cx="20" cy="6" r="2.4"/><path stroke="currentColor" d="M7 4v6M4 7h6"/>',
  tape: '<path class="wash" d="M2 16 16 2l6 6L8 22z"/><path d="m6 12 2 2m1-5 3 3m0-6 2 2"/>',
  more: '<path d="M4 12h.2M12 12h.2m7.8 0h.2" stroke-width="3.3"/>',
  model: '<path d="m3 7 9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5m-9 5v10"/>',
  plan: '<path d="M3 3h18v18H3zM3 13h8m0-10v10m4 0h6M11 18v3"/>',
  undo: '<path d="M4 10h10a6 6 0 0 1 0 12h-2M9 5l-5 5 5 5" transform="translate(0 -1.5)"/>',
  redo: '<path d="M20 10H10a6 6 0 0 0 0 12h2M15 5l5 5-5 5" transform="translate(0 -1.5)"/>',
  search: '<circle cx="10.5" cy="10.5" r="7"/><path d="m16 16 5 5"/>',
  browse: '<path d="m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5"/>',
  details: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M14 4v16m3-12h1m-1 4h1"/>',
  check: '<path d="m5 12 4 4L19 6"/>',
  close: '<path d="m6 6 12 12M6 18 18 6"/>',
  back: '<path d="m13 5-7 7 7 7M6 12h14"/>',
  storey: '<path d="M4 20h16M6 20V4h12v16M6 9h12M6 14h12M2 14h20"/>',
  down: '<path d="m6 9 6 6 6-6"/>',
  settings: '<path d="M3 7h3m5 0h10M3 17h10m5 0h3"/><circle cx="8.5" cy="7" r="2.5"/><circle cx="15.5" cy="17" r="2.5"/>',
  fit: '<path d="M3 9V4h5m8 0h5v5M3 15v5h5m8 0h5v-5"/><rect x="8" y="9" width="8" height="6" rx=".8"/>',
  plus: '<path d="M5 12h14M12 5v14"/>',
  minus: '<path d="M5 12h14"/>',
  download: '<path d="M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5"/>',
  refresh: '<path d="M20 10a8 8 0 1 0-.8 6M20 4v6h-6"/>',
  reset: '<path d="M4 10a8 8 0 1 1 .8 6M4 4v6h6"/>',
  command: '<path d="M9 9H6a3 3 0 1 1 3-3v12a3 3 0 1 1-3-3h12a3 3 0 1 1-3 3V6a3 3 0 1 1 3 3Z"/>',
  issues: '<path d="m12 3 10 18H2zM12 10v4m0 3v.2"/>',
};

export function icon(id: string) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('glyph');
  svg.innerHTML = Object.hasOwn(drawings, id) ? drawings[id]! : drawings.command!;
  return svg;
}
