import * as T from 'three';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import { copies, randomStream, woodland } from './garden';
import { buildingHeight, type Feature, type Offset } from './site';

const dist = (a: Offset, b: Offset) => Math.hypot(a.x - b.x, a.y - b.y);
const box = (p: Offset) => new T.Vector2(p.x, p.y);

function roadWidth(tags: Feature['tags']) {
  const width = Number(tags.width);
  if (width > 0 && width < 50) return width;
  const type = tags.highway!;
  if (['footway', 'steps', 'path', 'cycleway', 'pedestrian'].includes(type)) return 1.8;
  if (type === 'service' || type === 'track') return 3.6;
  return Math.min(26, (Number(tags.lanes) || (/primary|secondary|trunk/.test(type) ? 4 : 2)) * 3.1);
}

function pavement(color: string, roughness = 1) {
  return new T.MeshStandardMaterial({ color, roughness, side: T.DoubleSide });
}

// Intersect the actual outline against the project clearance box, including
// the case where a single large OSM footprint encloses the project.
export function overlaps(points: Offset[], bounds: T.Box2) {
  let inside = false;
  const { x, y } = bounds.min;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1]!,
      b = points[i]!;
    if (bounds.containsPoint(box(a))) return true;
    if (a.y > y !== b.y > y && x < a.x + ((b.x - a.x) * (y - a.y)) / (b.y - a.y)) inside = !inside;
    for (const edge of [bounds.min.x, bounds.max.x]) {
      const t = (edge - a.x) / (b.x - a.x),
        py = a.y + t * (b.y - a.y);
      if (t >= 0 && t <= 1 && py >= y && py <= bounds.max.y) return true;
    }
    for (const edge of [bounds.min.y, bounds.max.y]) {
      const t = (edge - a.y) / (b.y - a.y),
        px = a.x + t * (b.x - a.x);
      if (t >= 0 && t <= 1 && px >= x && px <= bounds.max.x) return true;
    }
  }
  return inside;
}

export function district(features: Feature[], bounds: T.Box3, sites: Offset[], setback: number) {
  const group = new T.Group();
  const c = bounds.getCenter(new T.Vector3());
  const clearance = new T.Box2(box(bounds.min), box(bounds.max)).expandByScalar(setback);
  const city = new T.Group(),
    land = new T.Group();
  group.add(city, land);
  const baseColors = ['#dfd5c6', '#c8bfae', '#c5b7a3', '#e6dac8', '#b9ac9d', '#eeebe1'];
  const paints = baseColors.map(color => pavement(color));
  const roof = pavement('#918c84');
  const trim = copies(new T.BoxGeometry(), new T.MeshStandardMaterial({ roughness: 0.72 }), false);
  const green = woodland(c);
  const random = randomStream(4711);
  const lit = new T.MeshStandardMaterial({ roughness: 0.55, color: '#746557', emissive: '#ffb45c' });
  const frames = copies(
    new T.BoxGeometry(),
    new T.MeshStandardMaterial({ roughness: 0.51, metalness: 0.21 }),
    false,
  );
  const lights = copies(new T.BoxGeometry(), lit, false);
  const roads = copies(new T.PlaneGeometry(), pavement('#ffffff'), false);
  const curbs = copies(new T.PlaneGeometry(), pavement('#ffffff'), false);
  const stripes = copies(new T.PlaneGeometry(), pavement('#cfcbc0'), false);
  const greens: T.BufferGeometry[] = [],
    water: T.BufferGeometry[] = [],
    lots: T.BufferGeometry[] = [];
  let buildings = 0,
    streets = 0,
    trees = 0;
  let windowBudget = 28000;
  const occupied: T.Box2[] = [];
  const streetsides: Offset[] = [];
  const sorted = features
    .map(f => ({ ...f, area: new T.Box2().setFromPoints(f.points.map(box)) }))
    .sort((a, b) => a.area.distanceToPoint(box(c)) - b.area.distanceToPoint(box(c)));
  for (const { id, tags, points, area } of sorted) {
    if (area.distanceToPoint(box(c)) > 360 || points.length > 2500) continue;
    const closed = points.length > 3 && dist(points[0]!, points.at(-1)!) < 0.01;
    const shape = () => new T.Shape(points.slice(0, -1).map(box));
    if (tags.building && tags.building !== 'no' && closed) {
      if (buildings >= 850 || overlaps(points, clearance)) continue;
      const h = buildingHeight(tags);
      const shell = new T.ExtrudeGeometry(shape(), { depth: h, bevelEnabled: false });
      const mesh = new T.Mesh(shell, [roof, paints[Math.abs(id) % paints.length]!]);
      const near = area.distanceToPoint(box(c)) < 155;
      mesh.castShadow = near;
      mesh.receiveShadow = true;
      city.add(mesh);
      occupied.push(area);
      buildings++;
      if (area.distanceToPoint(box(c)) > 215 || h < 3.6) continue;
      for (let k = 1; k < points.length && windowBudget > 0; k++) {
        const a = points[k - 1]!,
          b = points[k]!,
          length = dist(a, b);
        const cols = Math.floor(length / 3.3),
          levels = Math.max(1, Math.round(h / 3.12));
        const yaw = Math.atan2(b.y - a.y, b.x - a.x);
        trim.add((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, h - 0.09, length, 0.27, 0.25, '#dcd6ca', yaw);
        if (near) trim.add((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, 0.4, length, 0.18, 0.8, '#92877b', yaw);
        for (let i = 0; i < cols && windowBudget > 0; i++) {
          const t = (i + 0.5) / cols,
            x = a.x + (b.x - a.x) * t,
            y = a.y + (b.y - a.y) * t;
          for (let n = 0; n < levels && windowBudget > 0; n++) {
            const bright = random() < 0.22;
            const target = bright ? lights : frames;
            target.add(
              x,
              y,
              ((n + 0.53) * h) / levels,
              1.52,
              0.095,
              1.63,
              bright ? '#e1d9c8' : random() < 0.58 ? '#687680' : '#536169',
              yaw,
            );
            if (near && windowBudget > 21000) {
              const z = ((n + 0.53) * h) / levels;
              trim.add(x, y, z - 0.835, 1.66, 0.25, 0.085, '#dbd6ca', yaw);
              trim.add(x, y, z, 0.077, 0.136, 1.62, '#d1d1c7', yaw);
              trim.add(x, y, z + 0.44, 1.52, 0.118, 0.058, '#e7e1d6', yaw);
            }
            windowBudget--;
          }
        }
      }
    } else if (
      tags.highway &&
      tags.tunnel !== 'yes' &&
      !['construction', 'proposed'].includes(tags.highway)
    ) {
      streets++;
      const w = roadWidth(tags);
      for (let i = 1; i < points.length; i++) {
        const a = points[i - 1]!,
          b = points[i]!,
          len = dist(a, b);
        if (len < 0.08 || len > 1200) continue;
        const x = (a.x + b.x) / 2,
          y = (a.y + b.y) / 2,
          yaw = Math.atan2(b.y - a.y, b.x - a.x);
        const z = w < 3 ? -0.021 : w < 5 ? -0.014 : -0.008;
        if (w >= 3) curbs.add(x, y, -0.027, len + 0.85, w + 1.55, 1, '#c7c1af', yaw);
        roads.add(
          x,
          y,
          z,
          len + Math.min(0.55 * w, 1.5),
          w,
          1,
          w < 3 ? '#a29883' : w < 5 ? '#837f7b' : '#67696a',
          yaw,
        );
        if (w < 3 && len > 13) {
          const side = random() > 0.5 ? 1 : -1;
          for (let j = 5; j < len; j += 10)
            streetsides.push({
              x: a.x + Math.cos(yaw) * j + Math.sin(yaw) * side * 2.9,
              y: a.y + Math.sin(yaw) * j - Math.cos(yaw) * side * 2.9,
            });
        }
        if (w >= 6) {
          for (let j = 2; j < len - 1; j += 6)
            stripes.add(a.x + Math.cos(yaw) * j, a.y + Math.sin(yaw) * j, -0.003, 2.25, 0.1, 1, 'white', yaw);
          for (let j = 3; j < len; j += 9) {
            const r = w * 0.5 + 2.35;
            streetsides.push({
              x: a.x + Math.cos(yaw) * j + Math.sin(yaw) * r,
              y: a.y + Math.sin(yaw) * j - Math.cos(yaw) * r,
            });
          }
        }
      }
    } else if (tags.natural === 'tree' && points.length === 1) {
      streetsides.unshift(points[0]!);
    } else if (closed) {
      const pool = tags.natural === 'water';
      const parking = tags.amenity === 'parking';
      if (
        !pool &&
        !parking &&
        !['grass', 'forest'].includes(tags.landuse ?? '') &&
        !['park', 'garden', 'pitch'].includes(tags.leisure ?? '') &&
        tags.natural !== 'wood'
      )
        continue;
      (pool ? water : parking ? lots : greens).push(new T.ShapeGeometry(shape()));
    }
  }
  for (const p of streetsides) {
    if (
      trees >= 510 ||
      dist(p, c) > 305 ||
      clearance.distanceToPoint(box(p)) < 9 ||
      occupied.some(b => b.containsPoint(box(p))) ||
      sites.some(s => dist(s, p) < 4)
    )
      continue;
    green.tree(p.x, p.y, 5 + random() * 5);
    sites.push(p);
    trees++;
  }
  function fill(geos: T.BufferGeometry[], color: string, z: number) {
    if (!geos.length) return;
    const mesh = new T.Mesh(mergeGeometries(geos), pavement(color));
    geos.forEach(g => g.dispose());
    mesh.receiveShadow = true;
    mesh.position.z = z;
    land.add(mesh);
  }
  fill(greens, '#859762', -0.05);
  fill(lots, '#aaa79e', -0.042);
  fill(water, '#658c98', -0.038);
  roads.finish(land);
  curbs.finish(land);
  stripes.finish(land);
  green.finish(land);
  lights.finish(city);
  frames.finish(city);
  trim.finish(city);
  return {
    group,
    city,
    buildings,
    streets,
    trees,
    lighting: (level: number) => {
      lit.emissiveIntensity = level * 1.6;
    },
  };
}
