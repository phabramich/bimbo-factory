import type { CompactEntity, RoomRow, StoreyOverview } from '../api';
import { getStoreySvg } from '../api';
import { language, t } from '../i18n';

export function storeyIndex(entities: CompactEntity[]) {
  const objects = new Map(entities.map((e) => [e.id, e]));
  return (id: string) => {
    let e = objects.get(id);
    while (e?.parent && e.type !== 'Storey') e = objects.get(e.parent);
    return e?.type === 'Storey' ? e.id : null;
  };
}

export const area = (m2: number) =>
  new Intl.NumberFormat(language, {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(m2) + t(' m²');

export function describe(storey: StoreyOverview, rooms: RoomRow[]) {
  const onFloor = rooms.filter((r) => r.storeyId === storey.id);
  const homes = new Map(
    onFloor.flatMap((r) => r.zones.filter((z) => z.kind === 'apartment').map((z) => [z.id, z] as const)),
  );
  const home = homes.size === 1 ? [...homes.values()][0] : undefined;
  const rows = onFloor.filter(
    (r) => r.function !== 'stairwell' && (!home || r.zones.some((z) => z.id === home.id)),
  );
  const inside = rows.filter((r) => !['balcony', 'terrace'].includes(r.function));
  const outside = rows.filter((r) => !inside.includes(r));
  const total = (a: RoomRow[]) => a.reduce((sum, r) => sum + r.areaM2, 0);
  const zone = home?.name || home?.unitCode;
  const title = zone ? t('Apartment') + ' ' + zone : t('Storey');
  return { title, inside, outside, internal: total(inside), external: total(outside), count: rows.length };
}

// Only retain one revision-specific source drawing. Selection changes just recolour it.
let cache: { key: string; svg: Promise<string> } | undefined;
export async function planImage(doc: string, revision: number, phase: string, storey: string, selected = '') {
  const key = JSON.stringify([doc, revision, phase, storey]);
  if (cache?.key !== key)
    cache = {
      key,
      svg: getStoreySvg(doc, storey, {
        working: true,
        phase,
        width: 1700,
        height: 1700,
        grid: false,
        labels: false,
        spaces: true,
      }),
    };
  const source = await cache.svg.catch((e) => {
    if (cache?.key === key) cache = undefined;
    throw e;
  });
  const xml = new DOMParser().parseFromString(source, 'image/svg+xml');
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg'),
    drawing = document.createElementNS(ns, 'g');
  const focus = document.createElementNS(ns, 'g');
  svg.append(drawing);
  // Rebuild geometric marks only. The sheet title, IDs, event attributes, links and raw XML stay out of exports.
  for (const s of xml.querySelectorAll('path, polygon, polyline, circle, line, rect, ellipse')) {
    const group = s.closest('g[id]')?.id;
    const match = !!selected && s.closest('[data-entity-id]')?.getAttribute('data-entity-id') === selected;
    if (
      !match &&
      (!group ||
        !['walls', 'shafts', 'slabs', 'railings', 'spaces', 'openings', 'family-instances'].includes(group))
    )
      continue;
    if (
      !match &&
      group === 'family-instances' &&
      s.closest('[data-layer]')?.getAttribute('data-layer') !== 'furniture'
    )
      continue;
    const shape = document.createElementNS(ns, s.localName);
    for (const k of [
      'x',
      'y',
      'x1',
      'y1',
      'x2',
      'y2',
      'points',
      'd',
      'r',
      'rx',
      'ry',
      'cx',
      'cy',
      'width',
      'height',
      'fill-rule',
    ]) {
      const value = s.getAttribute(k);
      if (value) shape.setAttribute(k, value);
    }
    const ink = group === 'walls' ? '#27292e' : group === 'spaces' ? '#edece8' : '#fff';
    shape.setAttribute('fill', s.getAttribute('fill') === 'none' ? 'none' : match ? '#78c7ff' : ink);
    shape.setAttribute(
      'stroke',
      match
        ? '#0068cf'
        : group === 'walls'
          ? '#25262b'
          : group === 'family-instances'
            ? '#777e85'
            : '#8c929a',
    );
    shape.setAttribute('stroke-width', match ? '5' : group === 'spaces' ? '1' : '1.6');
    if (match) shape.setAttribute('fill-opacity', '.63');
    (match ? focus : drawing).append(shape);
  }
  drawing.append(focus);
  svg.style.cssText = 'position:fixed;left:-6000px;visibility:hidden;pointer-events:none';
  document.body.append(svg);
  try {
    const b = drawing.getBBox();
    if (!(b.width > 0 && b.height > 0)) return '';
    const pad = Math.max(b.width, b.height) * 0.035;
    if (focus.childElementCount) {
      const box = focus.getBBox();
      if (Math.max(box.width, box.height) < pad * 2) {
        const pin = document.createElementNS(ns, 'circle');
        pin.setAttribute('cx', String(box.x + box.width / 2));
        pin.setAttribute('cy', String(box.y + box.height / 2));
        pin.setAttribute('r', String(pad * 0.6));
        pin.setAttribute('fill', '#087acc');
        pin.setAttribute('stroke', '#fff');
        pin.setAttribute('stroke-width', '4');
        drawing.append(pin);
      }
    }
    const vertical = b.height > b.width;
    const width = Math.max(b.height, b.width) + 2 * pad,
      height = Math.min(b.height, b.width) + 2 * pad;
    const x = (vertical ? -b.y - b.height : b.x) - pad,
      y = (vertical ? b.x : b.y) - pad;
    if (vertical) drawing.setAttribute('transform', 'rotate(90)');
    svg.setAttribute('viewBox', [x, y, width, height].join(' '));
    svg.setAttribute('width', String(width));
    svg.setAttribute('height', String(height));
  } finally {
    svg.remove();
    svg.removeAttribute('style');
  }
  return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(new XMLSerializer().serializeToString(svg));
}
