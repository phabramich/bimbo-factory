import type { Point3 } from '../api';

export enum Kind {
  Text = 'text',
  Number = 'number',
  Range = 'range',
  Check = 'checkbox',
  Select = 'select',
  Entity = 'entity',
  Point = 'point',
}

export interface Field {
  id: string;
  type: Kind;
  label: string;
  default?: unknown;
  min?: number;
  max?: number;
  step?: number;
  options?: string[];
  group?: string;
  tab?: string;
  plane?: string;
  coordinate?: number;
  when?: { field: string; equals: unknown };
}
export interface Action {
  id: string;
  label: string;
  code: string;
  tab?: string;
}
export interface Plugin {
  id: string;
  title: string;
  description?: string;
  fields: Field[];
  actions: Action[];
}
export type Values = Record<string, unknown>;
export interface ResultRow {
  label: string;
  value: string | number;
  id?: string;
}
export interface Output {
  message?: string;
  metrics?: ResultRow[];
  rows?: ResultRow[];
  set?: Values;
  lines?: Point3[][];
  intent?: Values;
}

export function record(value: unknown): value is Values {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
function requireThat(condition: unknown, message: string): asserts condition {
  if (!condition) throw Error(message);
}
function keys(value: unknown, allowed: string) {
  requireThat(record(value), 'Expected an object');
  const valid = allowed.split(' ');
  for (const key of Object.keys(value)) requireThat(valid.includes(key), 'Unknown property: ' + key);
}
function text(value: unknown, max = 96) {
  return typeof value === 'string' && value.trim() && value.length <= max;
}
export function identifier(value: unknown): string {
  requireThat(
    typeof value === 'string' &&
      /^[a-zA-Z][a-zA-Z0-9_-]{0,62}$/.test(value) &&
      !Object.hasOwn(Object.prototype, value),
    'Use a short identifier starting with a letter',
  );
  return value;
}
function point(value: unknown) {
  return Array.isArray(value) && value.length === 3 && value.every(Number.isFinite);
}

export function validateValue(f: Field, value: unknown) {
  let ok: unknown = false;
  switch (f.type) {
    case Kind.Point:
      ok = value === null || point(value);
      break;
    case Kind.Entity:
      ok = value === null || text(value, 256);
      break;
    case Kind.Check:
      ok = typeof value === 'boolean';
      break;
    case Kind.Text:
      ok = typeof value === 'string' && value.length <= 2048;
      break;
    case Kind.Select:
      ok = typeof value === 'string' && f.options?.includes(value);
      break;
    case Kind.Range:
    case Kind.Number:
      if (f.type === Kind.Range && f.step !== undefined && typeof value === 'number') {
        const steps = (value - f.min!) / f.step;
        if (!(Math.abs(steps - Math.round(steps)) < 1e-7)) break;
      }
      ok =
        typeof value === 'number' &&
        Number.isFinite(value) &&
        value >= (f.min ?? -Infinity) &&
        value <= (f.max ?? Infinity);
  }
  requireThat(ok, 'Invalid value for ' + f.label);
}
export function valuesFor(plugin: Plugin, values: unknown = {}): Values {
  requireThat(record(values), 'Expected field values');
  const out: Values = {};
  for (const id of Object.keys(values))
    requireThat(
      plugin.fields.some((f) => f.id === id),
      'Unknown field: ' + id,
    );
  for (const field of plugin.fields) {
    let value = Object.hasOwn(values, field.id) ? values[field.id] : field.default;
    if (value === undefined) {
      switch (field.type) {
        case Kind.Text:
          value = '';
          break;
        case Kind.Select:
          value = field.options?.[0];
          break;
        case Kind.Number:
        case Kind.Range:
          value = field.min ?? Math.min(0, field.max ?? 0);
          break;
        case Kind.Check:
          value = false;
          break;
        default:
          value = null;
      }
    }
    validateValue(field, value);
    out[field.id] = value;
  }
  return out;
}

export function definition(value: unknown): Plugin {
  keys(value, 'id title description fields actions');
  requireThat(JSON.stringify(value).length <= 96000, 'Tool exceeds 96 kB');
  const p = value as Plugin;
  identifier(p.id);
  requireThat(
    text(p.title) && (p.description === undefined || text(p.description, 600)),
    'Check title and description',
  );
  requireThat(Array.isArray(p.fields) && p.fields.length <= 32, 'Expected up to 32 fields');
  requireThat(
    Array.isArray(p.actions) && p.actions.length > 0 && p.actions.length <= 12,
    'Expected 1–12 actions',
  );
  for (const rows of [p.fields, p.actions]) {
    const ids = new Set<string>();
    for (const entry of rows) {
      requireThat(record(entry) && text(entry.label), 'Each field and command needs a label');
      const id = identifier(entry.id);
      requireThat(!ids.has(id), 'Duplicate id: ' + id);
      ids.add(id);
      requireThat(entry.tab === undefined || text(entry.tab, 40), 'Invalid tab');
    }
  }
  for (const a of p.actions) {
    keys(a, 'id label tab code');
    requireThat(text(a.code, 32000), 'Expected action code');
  }
  for (const f of p.fields) {
    keys(f, 'id label type group tab default min max step plane coordinate options when');
    requireThat(Object.values(Kind).includes(f.type), 'Unknown control: ' + f.type);
    requireThat(f.group === undefined || text(f.group, 60), 'Invalid field group');
    for (const n of [f.min, f.max, f.step, f.coordinate])
      requireThat(n === undefined || Number.isFinite(n), 'Non-finite control value');
    requireThat((f.min ?? -Infinity) < (f.max ?? Infinity) && (f.step ?? 1) > 0, 'Check numeric limits');
    if (f.type === Kind.Range)
      requireThat(f.min !== undefined && f.max !== undefined, 'Sliders require min and max');
    if (f.type === Kind.Select)
      requireThat(
        Array.isArray(f.options) &&
          f.options.length > 0 &&
          f.options.length <= 200 &&
          f.options.every((o) => text(o)),
        'Invalid options',
      );
    if (f.plane !== undefined) requireThat(['XY', 'XZ', 'YZ'].includes(f.plane), 'Invalid work plane');
    if (f.when !== undefined) {
      keys(f.when, 'field equals');
      const source = p.fields.find((other) => other.id === f.when?.field && other !== f);
      requireThat(source, 'Invalid conditional field');
      validateValue(source, f.when.equals);
    }
  }
  valuesFor(p);
  return p;
}

export function output(value: unknown): Output {
  keys(value, 'message metrics rows lines intent set');
  const data = value as Output;
  if (data.message !== undefined)
    requireThat(typeof data.message === 'string' && data.message.length <= 4000, 'Invalid message');
  for (const rows of [data.rows, data.metrics]) {
    if (rows === undefined) continue;
    requireThat(Array.isArray(rows) && rows.length <= 500, 'Limit result lists to 500 rows');
    for (const row of rows) {
      keys(row, 'label value id');
      requireThat(
        text(row.label, 256) &&
          (typeof row.value === 'string' || Number.isFinite(row.value)) &&
          (row.id === undefined || text(row.id, 256)),
        'Invalid result row',
      );
    }
  }
  if (data.lines !== undefined)
    requireThat(
      Array.isArray(data.lines) &&
        data.lines.length <= 100 &&
        data.lines.every(
          (line) => Array.isArray(line) && line.length >= 2 && line.length <= 300 && line.every(point),
        ),
      'Invalid preview lines',
    );
  if (data.set !== undefined) requireThat(record(data.set), 'Invalid field update');
  if (data.intent !== undefined) requireThat(record(data.intent) && text(data.intent.type), 'Invalid intent');
  return data;
}
