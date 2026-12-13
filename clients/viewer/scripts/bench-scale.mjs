#!/usr/bin/env node
const args = new Map(process.argv.slice(2).map((arg, i, arr) => {
  if (!arg.startsWith('--')) return [];
  return [arg.slice(2), arr[i + 1] && !arr[i + 1].startsWith('--') ? arr[i + 1] : 'true'];
}).filter((x) => x.length));
const server = (args.get('server') ?? 'http://127.0.0.1:7331').replace(/\/$/, '');
const docId = args.get('doc') ?? `bench-${Date.now()}`;
const wallCount = Number(args.get('walls') ?? '500');

async function request(method, path, body, raw = false) {
  const started = performance.now();
  const res = await fetch(`${server}${path}`, {
    method,
    headers: body ? { 'content-type': 'application/json' } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const elapsedMs = performance.now() - started;
  if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
  const data = raw ? await res.arrayBuffer() : await res.json();
  return { data, elapsedMs, bytes: raw ? data.byteLength : undefined };
}

function wallIntent(index) {
  const x = (index % 50) * 8;
  const y = Math.floor(index / 50) * 8;
  return {
    as: `$w${index}`,
    intent: {
      type: 'createWall', storeyId: '$s', typeId: '$wt', name: `Wall ${index}`,
      start: [x, y], end: [x + 5, y], height: 3,
    },
  };
}

await request('POST', '/api/v1/docs', { id: docId, name: `Scale Bench ${wallCount}` });
const items = [
  { as: '$mat', intent: { type: 'createMaterial', name: 'Concrete', category: 'concrete', color: '#cccccc', opacity: 1 } },
  { as: '$wt', intent: { type: 'createAssemblyType', name: 'Wall 200', usage: 'wall', layers: [{ materialId: '$mat', thickness: 0.2, role: 'structure' }] } },
  { as: '$b', intent: { type: 'createBuilding', name: 'Bench' } },
  { as: '$s', intent: { type: 'createStorey', buildingId: '$b', name: 'L1', elevation: 0, height: 3 } },
  ...Array.from({ length: wallCount }, (_, i) => wallIntent(i)),
];
const create = await request('POST', `/api/v1/docs/${encodeURIComponent(docId)}/commit/intent`, {
  requestId: `bench-create-${Date.now()}`, baseRevision: 0,
  intent: { type: 'batch', items },
});
const wallId = create.data.compiled.refMap.$w0;
const full = await request('GET', `/api/v1/docs/${encodeURIComponent(docId)}/render-plan.bin?spaces=true&openings=true&grid=true&includeRebar=false`, undefined, true);
const update = await request('POST', `/api/v1/docs/${encodeURIComponent(docId)}/commit/intent`, {
  requestId: `bench-update-${Date.now()}`, baseRevision: 1,
  intent: { type: 'updateWall', id: wallId, start: [0, 0.25], end: [5, 0.25] },
});
const diff = await request('GET', `/api/v1/docs/${encodeURIComponent(docId)}/render-plan-diff.bin?spaces=true&openings=true&grid=true&includeRebar=false&sinceRevision=1`, undefined, true);
console.log(JSON.stringify({ docId, wallCount, createMs: +create.elapsedMs.toFixed(1), fullMs: +full.elapsedMs.toFixed(1), fullBytes: full.bytes, updateMs: +update.elapsedMs.toFixed(1), diffMs: +diff.elapsedMs.toFixed(1), diffBytes: diff.bytes, diffRatio: +(diff.bytes / full.bytes).toFixed(4) }, null, 2));
