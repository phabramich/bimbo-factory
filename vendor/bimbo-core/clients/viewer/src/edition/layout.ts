import type { CompactEntity, Coordination, StoreyOverview } from '../api';
import { storeyIndex } from './levels';

export interface Layout {
  offsets: Map<string, number>;
  facade: Set<string>;
  services: Set<string>;
  alongY: boolean;
  floorOf: (id: string) => string | null;
}

// Visual offsets are per elevation, so adjacent wings at the same height stay aligned.
export function layout(
  levels: StoreyOverview[],
  entities: CompactEntity[],
  report: Coordination,
  gap: number,
): Layout {
  const owner = storeyIndex(entities);
  const descending = levels.slice().reverse();
  const ranks = new Map(
    [...new Set(levels.map((s) => s.elevation))].sort((a, b) => a - b).map((z, i) => [z, i]),
  );
  const offsets = new Map<string, number>();
  const floors = new Map<string, string>();
  const byId = new Map(levels.map((s) => [s.id, s]));
  const services = new Set(
    report.equipment.filter((e) => !['casework', 'sanitary'].includes(e.category)).map((e) => e.id),
  );
  const bounds = new Map<string, { left: number; right: number; front: number; back: number }>();
  let x = 0,
    y = 0;
  for (const e of entities) {
    const box = e.aabb;
    let id = owner(e.id);
    // MEP routes belong to a system. Keep each complete segment with its midpoint level.
    if (e.type === 'MepSegment' || e.type === 'MepNode') {
      services.add(e.id);
      if (!id && box) {
        const z = (box.min[2] + box.max[2]) / 2;
        id = (descending.find((s) => s.elevation <= z + 0.001) ?? levels[0])?.id ?? null;
      }
    }
    const floor = id && byId.get(id);
    if (!floor) continue;
    floors.set(e.id, floor.id);
    offsets.set(e.id, (ranks.get(floor.elevation) ?? 0) * gap);
    if (!box || !['Wall', 'CurtainWall'].includes(e.type)) continue;
    const b = bounds.get(floor.id) ?? { left: Infinity, right: -Infinity, front: Infinity, back: -Infinity };
    b.left = Math.min(b.left, box.min[0]);
    b.right = Math.max(b.right, box.max[0]);
    b.front = Math.min(b.front, box.min[1]);
    b.back = Math.max(b.back, box.max[1]);
    bounds.set(floor.id, b);
    x = Math.max(x, b.right - b.left);
    y = Math.max(y, b.back - b.front);
  }
  const alongY = y >= x;
  // Hide only the outer strip facing the initial camera. No wall, room or opening is edited.
  const facade = new Set<string>();
  const axis = alongY ? 0 : 1;
  for (const e of entities) {
    const b = bounds.get(floors.get(e.id) ?? '');
    if (!b || !e.aabb || !['Wall', 'CurtainWall', 'Covering'].includes(e.type)) continue;
    const { min, max } = e.aabb;
    const distance = alongY ? b.right - max[0] : min[1] - b.front;
    if (
      max[axis] - min[axis] < 0.65 &&
      max[2] - min[2] > 0.02 &&
      distance < (e.type === 'Covering' ? 0.46 : 0.08)
    )
      facade.add(e.id);
  }
  for (const e of entities) if (e.parent && facade.has(e.parent)) facade.add(e.id);
  return { offsets, facade, services, alongY, floorOf: (id) => floors.get(id) ?? null };
}
