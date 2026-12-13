import { t as tx } from './i18n';
import type { Coordination, InspectResult, RoomRow, SystemRow } from './api';

export const domains: Record<string, [string, string, string]> = {
  hvacSupply: [tx('Air'), tx('Supply air'), '#35C9BF'],
  hvacReturn: [tx('Air'), tx('Return air'), '#809DF4'],
  hvacExhaust: [tx('Air'), tx('Exhaust air'), '#F79462'],
  hvacOutside: [tx('Air'), tx('Outside air'), '#77CE8F'],
  heating: [tx('Thermal'), tx('Heating'), '#E16453'],
  cooling: [tx('Thermal'), tx('Cooling'), '#54C1ED'],
  coldWater: [tx('Plumbing'), tx('Cold water'), '#408DFF'],
  hotWater: [tx('Plumbing'), tx('Hot water'), '#FA7769'],
  sewage: [tx('Plumbing'), tx('Sanitary drainage'), '#B38962'],
  stormDrain: [tx('Plumbing'), tx('Stormwater'), '#60A4AA'],
  gas: [tx('Utilities'), tx('Gas'), '#F5BA41'],
  fireSuppression: [tx('Fire protection'), tx('Fire suppression'), '#F24851'],
  fireAlarm: [tx('Fire protection'), tx('Fire alarm'), '#F5759D'],
  power: [tx('Electrical'), tx('Power'), '#FFAB37'],
  lighting: [tx('Electrical'), tx('Lighting'), '#F6D85B'],
  earthing: [tx('Electrical'), tx('Earthing'), '#79BA62'],
  data: [tx('Communications'), tx('Data'), '#AF82EC'],
  lowVoltage: [tx('Communications'), tx('Low voltage'), '#D18DCA'],
};

export enum View {
  Model = 'Model',
  Architecture = 'Architecture',
  Structure = 'Structure',
  Services = 'Services',
  Rooms = 'Rooms',
}

export enum Context {
  Outline = 'Outline',
  Solid = 'Solid',
  Isolate = 'Isolate',
}

export enum Display {
  Hidden,
  Edges,
  Solid,
}

export const emptyReport = (): Coordination => ({ equipment: [], structuralIds: [], rooms: [], systems: [], revision: 0 });

export function words(name: string): string {
  return tx(name.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, c => c.toUpperCase()));
}

export function domainLabel(key: string): string {
  return domains[key]?.[1] ?? words(key);
}

// Show authored measurements, never world-aligned extents of rotated objects.
export function objectFacts({ entity, typeEntity, parent }: InspectResult, name: (id: string) => string) {
  const facts = new Map<string, string>();
  const metres = (label: string, value: unknown) => {
    if (typeof value === 'number' && Number.isFinite(value)) {
      facts.set(label, value.toLocaleString('en', { maximumFractionDigits: 4 }) + tx(' m'));
    }
  };
  if (typeEntity) facts.set(tx('Type'), typeEntity.name);
  if (parent?.type === 'Storey') facts.set(tx('Storey'), parent.name);
  const curve = entity.curve as { kind?: string; start: number[]; end: number[] } | undefined;
  if (curve?.kind === 'line' && Array.isArray(curve.start) && Array.isArray(curve.end)) {
    metres(tx('Length'), Math.hypot(...curve.end.map((n, i) => n - curve.start[i]!)));
  }
  const span = entity.span as {height?: number; topStoreyId?: string; topOffset?: number} | undefined;
  if (span?.topStoreyId) facts.set(tx('Top storey'), name(span.topStoreyId));
  metres(tx('Height'), span?.height);
  metres(tx('Top offset'), span?.topOffset);
  const placement = entity.placement as {
    width?: number; height?: number; sillHeight?: number; offsetAlongAxis?: number;
    mode?: string; placement?: { position?: number[] };
  } | undefined;
  metres(tx('Width'), placement?.width);
  metres(tx('Height'), placement?.height);
  metres(tx('Sill height'), placement?.sillHeight);
  metres(tx('Along wall'), placement?.offsetAlongAxis);
  if (placement?.mode === 'free' && parent?.type === 'Storey') {
    metres(tx('Above storey'), placement.placement?.position?.[2]);
  }
  const dimensions = ['height', 'length', 'width', 'thickness', 'elevation', 'baseOffset', 'elevationOffset'];
  const plain = ['kind', 'role', 'function', 'alignment', 'category', 'hosting', 'justify', 'usage'];
  for (const [key, val] of Object.entries(entity)) {
    if (['id', 'type', 'name', 'parent', 'domain', 'color'].includes(key) ||
        key.endsWith('Id') || val == null || typeof val === 'object') continue;
    if (dimensions.includes(key)) metres(words(key), val);
    else if (typeof val === 'boolean') facts.set(words(key), val ? tx('Yes') : tx('No'));
    else if (plain.includes(key)) facts.set(words(key), words(String(val)));
    else facts.set(words(key), String(val));
  }
  return facts;
}

// Keep the room schedule, colour key and 3D volumes in agreement.
const roomColors: Record<string, string> = {
  office: '#69b4dc', retail: '#d59ee4', technical: '#eb8f73', storage: '#be9cea',
  kitchen: '#f0be6b', living: '#85c5aa', bedroom: '#8fa5e2', bathroom: '#52bfb8',
  corridor: '#bec4ce', lobby: '#eea587', stairwell: '#e1d074', elevator: '#c49f89',
  balcony: '#94bd7c', terrace: '#74bf93', parking: '#97a1b4',
};

export function useColor(use: string): string {
  return roomColors[use] ?? '#b8bfd1';
}

export function roomColor(room: RoomRow, zone: string): string {
  return room.zones.find(z => z.id === zone)?.color ?? useColor(room.function);
}

export function members(row: SystemRow): string[] {
  return [...row.segmentIds, ...row.connectedComponents.flat(), ...row.equipmentIds];
}

const structure = new Set(['Column', 'Member', 'Footing', 'Reinforcement', 'Slab', 'Wall', 'Shaft']);
const outlines = new Set([...structure, 'Stair', 'Ramp', 'CurtainWall', 'Roof', 'Railing', 'Opening']);

// View state is local. Membership comes from the same snapshot as the schedule,
// including shared equipment, fittings and inline instances.
export function visibility(report: Coordination, view: View, systemId: string, context: Context, zoneId: string) {
  const structural = new Set(report.structuralIds);
  const equipment = new Set(report.systems.flatMap(s => s.equipmentIds));
  for (const e of report.equipment) equipment.add(e.id);
  const system = report.systems.find(s => s.id === systemId);
  const selected = system ? new Set(members(system)) : null;
  const rooms = zoneId ? new Set(report.rooms.filter(r => r.zones.some(z => z.id === zoneId)).map(r => r.id)) : null;
  return (id: string, type: string): Display => {
    const service = type === 'MepNode' || type === 'MepSegment' || equipment.has(id);
    if (view === View.Services) {
      if (service) return !selected || selected.has(id) ? Display.Solid : Display.Hidden;
      if (type === 'Space' || context === Context.Isolate) return Display.Hidden;
      if (context === Context.Solid) return Display.Solid;
      return outlines.has(type) ? Display.Edges : Display.Hidden;
    }
    if (view === View.Structure) return structural.has(id) ? Display.Solid : Display.Hidden;
    if (view === View.Rooms) {
      if (type === 'Space') return !rooms || rooms.has(id) ? Display.Solid : Display.Hidden;
      return outlines.has(type) ? Display.Edges : Display.Hidden;
    }
    if (service && view === View.Architecture) return Display.Hidden;
    return Display.Solid;
  };
}

export function scheduleCsv(rooms: RoomRow[], systems?: SystemRow[]): string {
  const rows = systems
    ? [['System', 'Domain', 'Run length (m)', 'Segments', 'Equipment', 'Components', 'Open ends', 'Load (VA)', 'ID'],
        ...systems.map(s => [s.name, domainLabel(s.domain), s.lengthM, s.segmentIds.length, s.equipmentIds.length, s.componentCount, s.openEndIds.length, s.electricalLoadVa ?? '', s.id])]
    : [['Number', 'Room', 'Function', 'Storey ID', 'Area (m²)', 'Height (m)', 'Unheated', 'Zones', 'ID'],
        ...rooms.map(r => [r.number ?? '', r.name, words(r.function), r.storeyId, r.areaM2, r.height, String(r.unheated), r.zones.map(z => z.name).join(' / '), r.id])];
  return csvText(rows);
}

export function csvText(rows: (string | number)[][]): string {
  return rows.map(row => row.map(v => {
    const field = typeof v === 'string' && /^\s*[=+@-]/.test(v) ? "'" + v : typeof v === "number" ? String(Number(v.toFixed(6))) : v;
    return '"' + field.replaceAll('"', '""') + '"';
  }).join(',')).join('\r\n');
}
