import { t as tr } from '../i18n';
import { add, button, input, select, type Open } from './ui';

type Point = [number, number];
interface Item {
  id: string;
  name: string;
  paths: Point[][];
  closed: boolean;
  kind: string;
  spec: string;
  approximate: boolean;
}
interface Pair {
  left: number | null;
  right: number | null;
  status: string;
  deltaMm: number | null;
}
export interface Diff {
  left: Item[];
  right: Item[];
  pairs: Pair[];
}
const modes: Record<string, string> = {
  same: tr('Matching'),
  geometry: tr('Geometry'),
  type: tr('Type or properties'),
  fields: tr('Changed fields'),
  removed: tr('A only'),
  added: tr('B only'),
  ambiguous: tr('Review pair'),
};

function centroid(item: Item | undefined): [number, number] | null {
  if (!item) return null;
  let sx = 0,
    sy = 0,
    n = 0;
  for (const path of item.paths) {
    for (const [u, v] of path) {
      sx += u;
      sy += -v;
      n++;
    }
  }
  return n ? [sx / n, sy / n] : null;
}

export function draw(host: HTMLElement, d: Diff, open: Open, focus?: string) {
  const count = (s: string) => d.pairs.filter((p) => p.status === s).length;
  const header = add(host, 'div', '', 'bd-tools');
  add(header, 'strong', `${tr('A')}  ${d.left.length}   /   ${tr('B')}  ${d.right.length}    ·    ${tr('Matching')}  ${count('same')}`);
  const root = add(host, 'div', '', 'bd-split');
  const map = add(root, 'div', '', 'bd-map');
  const sidebar = add(root, 'div', '', 'bd-sidebar');
  const listTools = add(sidebar, 'div', '', 'bd-list-tools');
  const list = add(sidebar, 'div', '', 'bd-scroll');
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('aria-label', tr('Plans in project coordinates'));
  map.append(svg);
  const vecLayer = document.createElementNS(svg.namespaceURI!, 'g') as SVGGElement;
  vecLayer.setAttribute('class', 'bd-vectors');
  let current: Pair | undefined;
  let hoveredPair: Pair | undefined;
  let viewMode: 'both' | 'old' | 'new' = 'both';
  let highlightListed = false;
  const get = (p: Pair) => [
    p.left === null ? undefined : d.left[p.left],
    p.right === null ? undefined : d.right[p.right],
  ];
  function fit(items: (Item | undefined)[]) {
    let x = Infinity,
      y = Infinity,
      x2 = -Infinity,
      y2 = -Infinity;
    for (const i of items)
      if (i)
        for (const path of i.paths)
          for (const [u, v] of path) {
            x = Math.min(x, u);
            y = Math.min(y, -v);
            x2 = Math.max(x2, u);
            y2 = Math.max(y2, -v);
          }
    if (!Number.isFinite(x)) return;
    const margin = Math.max(0.35, Math.max(x2 - x, y2 - y) * 0.065);
    svg.setAttribute('viewBox', [x - margin, y - margin, x2 - x + margin * 2, y2 - y + margin * 2].join(' '));
  }
  const all = () => fit([...d.left, ...d.right]);
  const paths = new Map<Pair, SVGPathElement[]>();
  const buttons = new Map<Pair, HTMLButtonElement>();
  const drawVector = (p: Pair | undefined) => {
    vecLayer.replaceChildren();
    if (!p || p.status === 'same') return;
    const [a, b] = get(p);
    const ca = centroid(a);
    const cb = centroid(b);
    if (!ca || !cb) return;
    const dist = Math.hypot(cb[0] - ca[0], cb[1] - ca[1]);
    if (dist < 1e-4) return;
    const line = document.createElementNS(svg.namespaceURI!, 'line');
    line.setAttribute('x1', String(ca[0]));
    line.setAttribute('y1', String(ca[1]));
    line.setAttribute('x2', String(cb[0]));
    line.setAttribute('y2', String(cb[1]));
    line.setAttribute('class', 'bd-vector');
    line.setAttribute('vector-effect', 'non-scaling-stroke');
    vecLayer.append(line);
  };
  const setHover = (p: Pair | undefined) => {
    if (hoveredPair) {
      paths.get(hoveredPair)?.forEach((s) => s.classList.remove('hovered'));
      buttons.get(hoveredPair)?.classList.remove('hovered');
    }
    hoveredPair = p;
    if (p) {
      paths.get(p)?.forEach((s) => s.classList.add('hovered'));
      buttons.get(p)?.classList.add('hovered');
    }
    drawVector(p ?? current);
  };
  const drawPath = (i: Item, p: Pair, color: string) => {
    const shape = document.createElementNS(svg.namespaceURI!, 'path') as SVGPathElement;
    shape.setAttribute(
      'd',
      i.paths
        .filter((r) => r.length)
        .map((r) => 'M' + r.map(([x, y]) => x + ' ' + -y).join('L') + (i.closed ? 'Z' : ''))
        .join(' '),
    );
    shape.setAttribute('class', color + (i.closed ? ' closed' : ''));
    shape.setAttribute('vector-effect', 'non-scaling-stroke');
    if (i.approximate) shape.setAttribute('stroke-dasharray', '5 3');
    const title = document.createElementNS(svg.namespaceURI!, 'title');
    title.textContent = i.name + ' · ' + i.id;
    shape.append(title);
    svg.append(shape);
    shape.onmouseenter = () => setHover(p);
    shape.onmouseleave = () => setHover(undefined);
    shape.onclick = () => choose(p);
    paths.get(p)?.push(shape);
  };
  const details = add(root, 'div', '', 'bd-detail');
  details.setAttribute('aria-live', 'polite');
  function reset() {
    if (current) {
      paths.get(current)?.forEach((s) => s.classList.remove('picked'));
      buttons.get(current)?.classList.remove('active');
      current = undefined;
    }
    drawVector(hoveredPair);
    all();
    details.replaceChildren();
  }
  function choose(p: Pair) {
    if (current) paths.get(current)?.forEach((s) => s.classList.remove('picked'));
    current = p;
    paths.get(p)?.forEach((s) => {
      s.classList.add('picked');
      svg.append(s);
    });
    svg.append(vecLayer);
    drawVector(p);
    const items = get(p);
    fit(items);
    details.replaceChildren();
    add(
      details,
      'strong',
      (modes[p.status] ?? p.status) + (p.deltaMm !== null ? '  ·  Δ ' + p.deltaMm.toFixed(2) + tr(' mm') : ''),
    );
    items.forEach((i, n) => {
      if (!i) return;
      const line = add(details, 'div', '', 'bd-tools');
      add(
        line,
        'span',
        (n ? tr('B  ') : tr('A  ')) + i.name + ' · ' + i.id + ' · ' + i.spec + (i.approximate ? tr(' · bounding box') : ''),
      );
      button(line, tr('Links'), () => open.impact(i.id));
      if (n && open.select) button(line, tr('In model'), () => open.select?.(i.id));
    });
    for (const [pair, row] of buttons) row.classList.toggle('active', p === pair);
    const row = buttons.get(p);
    if (row && (row.offsetTop < list.scrollTop || row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight))
      list.scrollTop = row.offsetTop - (list.clientHeight - row.offsetHeight) / 2;
  }
  for (const p of [...d.pairs].sort((a, b) => Number(b.status === 'same') - Number(a.status === 'same'))) {
    paths.set(p, []);
    const [a, b] = get(p);
    if (p.status === 'same' && b) drawPath(b, p, 'both');
    else {
      if (a) drawPath(a, p, 'old');
      if (b) drawPath(b, p, 'new');
    }
  }
  svg.append(vecLayer);
  const filter = select(header, tr('Differences'), [
    ['', tr('All differences')],
    ...Object.entries(modes)
      .filter(([id]) => count(id) > 0)
      .map(([id, label]): [string, string] => [id, label + '  ' + count(id)]),
  ]);
  const modeStrip = add(header, 'div', '', 'bd-chips');
  const modeBtns = (
    [
      ['both', tr('Overlay')],
      ['old', tr('A only')],
      ['new', tr('B only')],
    ] as const
  ).map(([m, label]) => {
    const b = button(modeStrip, label, () => {
      viewMode = m;
      modeBtns.forEach((btn, idx) => btn.setAttribute('aria-pressed', String((['both', 'old', 'new'] as const)[idx] === m)));
      map.dataset.viewMode = m;
    });
    b.setAttribute('aria-pressed', String(m === viewMode));
    return b;
  });

  const search = input(listTools, tr('Search'), '');
  search.placeholder = tr('ID, name, type…');
  const hlBtn = button(listTools, tr('Highlight list'), () => {
    highlightListed = !highlightListed;
    hlBtn.setAttribute('aria-pressed', String(highlightListed));
    map.classList.toggle('dimmed', highlightListed);
  });
  hlBtn.setAttribute('aria-pressed', 'false');

  function render() {
    list.replaceChildren();
    buttons.clear();
    const q = search.value.trim().toLowerCase();
    for (const pairPaths of paths.values()) pairPaths.forEach((el) => el.classList.remove('listed'));
    for (const p of d.pairs) {
      if (filter.value ? p.status !== filter.value : p.status === 'same') continue;
      const [a, b] = get(p);
      if (q) {
        const hay = [a?.id, b?.id, a?.name, b?.name, a?.spec, b?.spec].filter(Boolean).join(' ').toLowerCase();
        if (!hay.includes(q)) continue;
      }
      const item = b ?? a;
      const btn = button(list, item?.name || item?.kind || '', () => choose(p));
      buttons.set(p, btn);
      if (current === p) btn.classList.add('active');
      paths.get(p)?.forEach((el) => el.classList.add('listed'));
      btn.onmouseenter = () => setHover(p);
      btn.onmouseleave = () => setHover(undefined);
      add(
        btn,
        'small',
        (modes[p.status] ?? p.status) + (p.deltaMm !== null ? ' · ' + p.deltaMm.toFixed(2) + tr(' mm') : ''),
      );
      add(btn, 'small', [a?.id, b?.id].filter(Boolean).join(' → '));
    }
    if (!buttons.size)
      add(
        list,
        'p',
        q ? tr('No search results.') : d.pairs.length ? tr('No differences within tolerance.') : tr('No elements on the selected layers.'),
      );
  }
  filter.onchange = () => {
    reset();
    render();
    list.scrollTop = 0;
  };
  search.oninput = () => render();
  render();
  all();
  const legend = add(header, 'div', '', 'bd-legend');
  add(legend, 'span', tr('A  original'), 'bd-old');
  add(legend, 'span', tr('B  comparison'), 'bd-new');
  button(legend, tr('Fit entire plan'), reset);
  svg.onwheel = (ev) => {
    ev.preventDefault();
    const matrix = svg.getScreenCTM()?.inverse();
    if (!matrix) return;
    const c = new DOMPoint(ev.clientX, ev.clientY).matrixTransform(matrix);
    const v = svg.viewBox.baseVal,
      f = ev.deltaY > 0 ? 1.22 : 1 / 1.22;
    if (v.width * f < 0.015 || v.width * f > 100000) return;
    svg.setAttribute(
      'viewBox',
      [c.x + (v.x - c.x) * f, c.y + (v.y - c.y) * f, v.width * f, v.height * f].join(' '),
    );
  };
  let start: DOMPoint | undefined;
  svg.onpointerdown = (e) => {
    if (e.target !== svg) return;
    start = new DOMPoint(e.clientX, e.clientY);
    svg.setPointerCapture(e.pointerId);
  };
  svg.onpointermove = (e) => {
    const inverse = svg.getScreenCTM()?.inverse();
    if (!start || !inverse) return;
    const a = start.matrixTransform(inverse);
    start = new DOMPoint(e.clientX, e.clientY);
    const b = start.matrixTransform(inverse);
    svg.viewBox.baseVal.x += a.x - b.x;
    svg.viewBox.baseVal.y += a.y - b.y;
  };
  svg.onlostpointercapture = () => {
    start = undefined;
  };
  const picked = focus && d.pairs.find((p) => get(p).some((i) => i?.id === focus));
  if (picked) choose(picked);
  add(
    host,
    'small',
    tr('Δ is the largest vertex or size deviation. Dashed lines mark bounding boxes. Hover to see the element and offset vector. Scroll to zoom.'),
  );
}
