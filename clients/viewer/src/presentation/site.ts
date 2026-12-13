import { t as tx } from '../i18n';
import type { EntityRecord } from '../api';

export interface Anchor {
  latitude: number;
  longitude: number;
  trueNorthRad: number;
}
export interface Offset {
  x: number;
  y: number;
}
export interface Sample {
  lat: number;
  lon: number;
}
interface Element extends Partial<Sample> {
  type: string;
  id: number;
  tags?: Record<string, string>;
  nodes?: number[];
  geometry?: Sample[];
}
export interface Feature {
  id: number;
  tags: Record<string, string>;
  points: Offset[];
}
export const example: Anchor = { latitude: 55.736579, longitude: 37.574759, trueNorthRad: 0 };

export function coordinates(site?: EntityRecord): Anchor | undefined {
  const w = site?.world as Anchor | undefined;
  if (w && valid(w)) return w;
}

export function valid(a: Anchor) {
  return (
    Number.isFinite(a.latitude) &&
    Number.isFinite(a.longitude) &&
    Math.abs(a.latitude) <= 90 &&
    Math.abs(a.longitude) <= 180 &&
    Number.isFinite(a.trueNorthRad)
  );
}

// WGS84 radii of curvature at the site. Z is local and OSM footprints are horizontal.
function frame(a: Anchor) {
  if (!valid(a)) throw Error(tx('Check latitude, longitude and north angle.'));
  const rad = Math.PI / 180,
    lat = a.latitude * rad;
  const den = 1 - 0.00669437999 * Math.sin(lat) ** 2;
  const east = (rad * 6378137 * Math.cos(lat)) / Math.sqrt(den);
  const north = (rad * 6335439.327) / Math.pow(den, 1.5);
  const c = Math.cos(a.trueNorthRad),
    s = Math.sin(a.trueNorthRad);
  return { east, north, c, s };
}

export function mapCenter(a: Anchor, origin: Offset, center: Offset): Anchor {
  const { east, north, c, s } = frame(a);
  const x = center.x - origin.x,
    y = center.y - origin.y;
  return {
    latitude: a.latitude + (y * c - x * s) / north,
    longitude: a.longitude + (x * c + y * s) / east,
    trueNorthRad: a.trueNorthRad,
  };
}

export function projection(a: Anchor, origin: Offset) {
  const { east, north, c, s } = frame(a);
  return ({ lat, lon }: Sample): Offset => {
    const dx = (((lon - a.longitude + 540) % 360) - 180) * east,
      dy = (lat - a.latitude) * north;
    return { x: origin.x + dx * c - dy * s, y: origin.y + dx * s + dy * c };
  };
}

function isPoint(p: Partial<Sample> | undefined): p is Sample {
  return (
    !!p &&
    Number.isFinite(p.lat) &&
    Number.isFinite(p.lon) &&
    Math.abs(p.lat!) <= 90 &&
    Math.abs(p.lon!) <= 180
  );
}

export function readMap(data: unknown, anchor: Anchor, origin: Offset): Feature[] {
  const elements = (data as { elements?: Element[] })?.elements;
  if (!Array.isArray(elements) || elements.length > 80000)
    throw Error(tx('Choose a local OpenStreetMap or Overpass JSON extract.'));
  const project = projection(anchor, origin);
  const nodes = new Map<number, Sample>();
  for (const e of elements) if (e?.type === 'node' && isPoint(e)) nodes.set(e.id, e);
  const features: Feature[] = [];
  let budget = 180000;
  for (const e of elements) {
    if (!e?.tags || !Number.isSafeInteger(e.id)) continue;
    const tags = e.tags;
    if (e.type === 'node' && tags.natural === 'tree' && isPoint(e)) {
      features.push({ id: e.id, tags, points: [project(e)] });
    } else if (e.type === 'way') {
      const geo = e.geometry ?? e.nodes?.map(id => nodes.get(id));
      if (!Array.isArray(geo) || geo.length < 2 || !geo.every(isPoint)) continue;
      budget -= geo.length;
      if (budget < 0) throw Error(tx('Map too complex. Choose a smaller area.'));
      const points = geo.map(project);
      features.push({ id: e.id, tags, points });
    }
  }
  if (!features.length) throw Error(tx('No usable streets or footprints in this extract.'));
  return features;
}

export function buildingHeight(tags: Record<string, string>) {
  const h = Number(
    String(tags.height ?? '')
      .replace(/\s*m$/i, '')
      .replace(',', '.'),
  );
  const levels = Number(tags['building:levels']);
  return Math.min(
    800,
    Number.isFinite(h) && h > 0
      ? h
      : Number.isFinite(levels) && levels > 0
        ? levels * 3.1
        : ['garage', 'garages', 'shed'].includes(tags.building ?? '')
          ? 3.2
          : 10,
  );
}

export async function fetchDistrict(anchor: Anchor, signal: AbortSignal): Promise<unknown> {
  if (!valid(anchor)) throw Error(tx('Check coordinates.'));
  const { east, north } = frame(anchor);
  const x = 210 / east,
    y = 210 / north;
  const { latitude: lat, longitude: lon } = anchor;
  if (Math.abs(lat) > 85 || Math.abs(lon) + x > 180) throw Error(tx('Use a local file for this map location.'));
  const bbox = [lat - y, lon - x, lat + y, lon + x].map(n => n.toFixed(6)).join(',');
  const ways = ['building', 'highway', 'landuse', 'natural', 'leisure']
    .map(key => 'way["' + key + '"](' + bbox + ');')
    .join('');
  const query = '[out:json][timeout:18];(' + ways + 'node["natural"="tree"](' + bbox + '););out geom;';
  const response = await fetch(
    'https://maps.vk.com/osm/tools/overpass/api/interpreter?' + new URLSearchParams({ data: query }),
    {
      signal,
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
    },
  );
  if (!response.ok)
    throw Error(
      'OpenStreetMap service unavailable (' + response.status + '). Try later or open a local OSM JSON file.',
    );
  const data = await response.json();
  if (data?.remark) throw Error(tx('Incomplete Overpass response. Retry or use a local map.'));
  return data;
}
