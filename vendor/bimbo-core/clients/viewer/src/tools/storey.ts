import type { EntityRecord, QueryResult } from '../api';
import { sdk, type Point3 } from './helpers';

interface Placement {
  position: Point3;
  rotationZ: number;
}

// Picked points are in world coordinates. Systems can belong to any ancestor
// of the storey, so undo exactly that ancestor's chain of placements.
export function toLocal(point: Point3, frame: Placement[]): Point3 {
  return frame.reduce<Point3>(([x, y, z], { position, rotationZ }) => {
    const dx = x - position[0];
    const dy = y - position[1];
    const c = Math.cos(rotationZ);
    const s = Math.sin(rotationZ);
    return [c * dx + s * dy, c * dy - s * dx, z - position[2]];
  }, point);
}

export async function storeyContext(storeyId: string, revision: number, types: string[]) {
  const bimbo = sdk();
  const checkRevision = (actual: number) => {
    if (actual !== revision) throw new Error('Model changed. Reopen the tool.');
  };
  const floor = await bimbo.inspect(storeyId);
  checkRevision(floor.revision);
  const owner = floor.parent;
  if (!owner) throw new Error('The active storey has no parent');
  let building = owner;
  if (owner.type === 'Section') {
    const section = await bimbo.inspect(owner.id);
    checkRevision(section.revision);
    if (!section.parent) throw new Error('The section has no building');
    building = section.parent;
  }
  if (!building.parent) throw new Error('The building has no site');
  const buildingFrame = [building.placement as Placement];
  const frames = new Map<string, Placement[]>([
    [building.parent, []],
    [building.id, buildingFrame],
  ]);
  if (owner !== building) frames.set(owner.id, [...buildingFrame, owner.placement as Placement]);
  const elevation = frames
    .get(owner.id)!
    .reduce((z, placement) => z + placement.position[2], Number(floor.entity.elevation));

  const items: EntityRecord[] = [];
  while (types.length) {
    const page = (await bimbo.query({
      types,
      offset: items.length,
      limit: 1000,
    })) as QueryResult<EntityRecord>;
    checkRevision(page.revision);
    items.push(...page.items);
    if (!page.items.length || items.length >= page.total) break;
  }
  return { frames, elevation, owner, floor: floor.entity, items };
}

export function toWorld(point: Point3, frame: Placement[]): Point3 {
  return frame.reduceRight<Point3>(([x, y, z], { position, rotationZ }) => {
    const c = Math.cos(rotationZ),
      s = Math.sin(rotationZ);
    return [position[0] + c * x - s * y, position[1] + s * x + c * y, z + position[2]];
  }, point);
}
