// Run with node clients/viewer/scripts/test-route.mjs. No database or browser required.
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

const server = await createServer({
  root: fileURLToPath(new URL('../', import.meta.url)),
  configFile: false,
  optimizeDeps: { noDiscovery: true, include: [] },
  server: { middlewareMode: true, hmr: false },
});
const { createPlaceTool } = await server.ssrLoadModule('/src/tools/place.ts');
const { createRouteTool } = await server.ssrLoadModule('/src/tools/route.ts')
  .finally(() => server.close());

// Only emulate the controls the tool reads. Real pointer projection belongs to the viewport.
class Control {
  style = {};
  children = [];
  value = '';
  append(...elements) { this.children.push(...elements); }
  setAttribute() {}
  removeAttribute() {}
  replaceChildren(...elements) {
    this.children = elements;
    this.value = elements[0]?.value ?? '';
  }
  get valueAsNumber() { return parseFloat(this.value); }
  click() { if (!this.disabled) return this.onclick?.(); }
}
globalThis.document = { createElement: () => new Control() };
globalThis.Option = class {
  constructor(label, value) { this.label = label; this.value = value; }
};

// Counter-rotated wing sits at world [11,23,7]. Floor datum is four metres above it.
const floor = { id: 'floor', name: 'Upper', height: 4, elevation: 4 };
const building = {
  id: 'building', type: 'Building', parent: 'site',
  placement: { position: [10, 20, 5], rotationZ: Math.PI / 2 },
};
const wing = {
  id: 'wing', type: 'Section', parent: 'building',
  placement: { position: [3, -1, 2], rotationZ: -Math.PI / 2 },
};
const catalog = [
  { type: 'ProfileType', usage: 'duct', id: 'duct-id', name: 'Air' },
  { type: 'ProfileType', usage: 'pipe', id: 'pipe-id', name: 'Water' },
  ...['building', 'site'].map(parent => ({
    type: 'MepSystem', parent, id: parent + '-water',
    domain: 'coldWater', name: parent + ' water', color: '#112233',
  })),
];

let revision = 5;
let plane, pick, saved, status, active, confirmPlace;
globalThis.window = { bimbo: {
  docId: () => 'doc',
  revision: () => revision,
  getActiveStorey: () => floor,
  getSelection: () => null,
  inspect: async id => ({
    revision, entity: id === floor.id ? floor : wing, parent: id === floor.id ? wing : building,
  }),
  query: async ({ offset }) => ({
    revision, total: catalog.length, items: catalog.slice(offset, offset + 2),
  }),
  showStatus: text => { status = text; },
  pickPoint: z => {
    plane = z;
    return new Promise(resolve => { pick = resolve; });
  },
  cancelPick: () => { pick?.(null); pick = null; },
  setPreviewLines() {},
  setPreview() {},
  clearPreview() {},
  review:()=>new Promise(resolve=>{confirmPlace=resolve;}),
  commit: async intent => { saved = intent; },
  setActiveTool: id => { active = id; tool.onDeactivate(); },
} };

const tool = createRouteTool();
const holder = new Control();
tool.renderOptions(holder);
const [system, , kind, profile, widthLabel, depthLabel, profileName, label, finish] = holder.children;
const height = label.children[0];

async function draw(id) {
  saved = null;
  active = 'route';
  await tool.onActivate();
  if (id) {
    system.value = id;
    system.onchange();
  }
  assert.equal(plane, 13.7);
  pick([12, 25, plane]);
await Promise.resolve();
  await Promise.resolve();
  height.value = '1.5';
  void height.oninput();
  assert.equal(plane, 12.5);
  pick([15, 27, plane]);
  await Promise.resolve();
}

const rounded = points => points.map(p => p.map(c => Number(c.toFixed(7))));
await draw();
await finish.click();
assert.equal(saved.type, 'batch');
assert.equal(saved.items[0].intent.parentId, 'wing');
assert.equal(saved.items[1].intent.typeId, 'duct-id');
assert.equal(saved.items[1].intent.systemId, saved.items[0].as);
assert.deepEqual(rounded(saved.items[1].intent.points), [[1, 2, 6.7], [4, 4, 5.5]]);

await draw('building-water');
await finish.click();
assert.equal(saved.type, 'routeMepPolyline');
assert.equal(saved.typeId, 'pipe-id');
assert.deepEqual(rounded(saved.points), [[5, -2, 8.7], [7, -5, 7.5]]);

await draw('site-water');
await finish.click();
assert.deepEqual(saved.points, [[12, 25, 13.7], [15, 27, 12.5]]);

await draw();
revision++;
await finish.click();
assert.equal(saved, null);
assert.equal(active, 'select');
assert.match(status, /changed/);

await draw();
tool.onKeyDown({ key: 'Backspace', preventDefault() {} });
assert.equal(finish.disabled, true);
height.onkeydown({ key: 'Escape', preventDefault() {} });
assert.equal(active, 'select');
assert.equal(saved, null);

// Where a profile is missing, never substitute a segment from another trade.
await draw('$power');
assert.equal(kind.value, 'conduit');
assert.equal(profile.value, '$circle');
await finish.click();
assert.equal(saved.items.at(-1).intent.kind, 'conduit');

// Architectural file with no mechanical catalog. All dependencies travel
// in the same commit, in resolution order, with distances converted to metres.
catalog.length = 0;
await draw();
assert.equal(kind.children.length, 7);
assert.equal(kind.value, 'duct');
assert.equal(profile.value, '$rect');
const width = widthLabel.children.at(-1);
const depth = depthLabel.children.at(-1);
width.value = '600';
width.oninput();
depth.value = '0';
depth.oninput();
assert.equal(finish.disabled, true);
depth.value = '250';
depth.oninput();
assert.equal(profileName.value, 'Duct 600 × 250 mm');
await finish.click();
const [material, duct, air, route] = saved.items;
assert.equal(material.intent.type, 'createMaterial');
assert.equal(duct.intent.type, 'createProfileType');
assert.equal(duct.intent.materialId, material.as);
assert.deepEqual(duct.intent.profile, { kind: 'rect', width: 0.6, height: 0.25 });
assert.equal(air.intent.type, 'createMepSystem');
assert.equal(route.intent.typeId, duct.as);
assert.equal(route.intent.systemId, air.as);

for (const segment of ['pipe', 'duct', 'cableTray', 'conduit', 'cable', 'wire', 'busbar']) {
  await draw();
  kind.value = segment;
  kind.onchange();
  await finish.click();
  const usage = ['cable', 'wire', 'busbar'].includes(segment) ? 'other' : segment;
  assert.equal(saved.items[1].intent.usage, usage);
  assert.equal(saved.items.at(-1).intent.kind, segment);
}

catalog.push({ ...material.intent, type: 'Material', id: 'existing-material' });
await draw('$coldWater');
assert.equal(kind.value, 'pipe');
assert.equal(profile.value, '$circle');
profileName.value = 'Branch main';
profileName.oninput();
width.value = '63';
width.oninput();
await finish.click();
assert.equal(saved.items.length, 3);
const pipe = saved.items[0].intent;
assert.equal(pipe.usage, 'pipe');
assert.equal(pipe.name, 'Branch main');
assert.equal(pipe.materialId, 'existing-material');
assert.deepEqual(pipe.profile, { kind: 'circle', radius: 0.0315 });
catalog.splice(0, catalog.length,
  { id: 'terminal', name: 'Supply terminal', type: 'FamilyType', hosting: 'free' });
const placement = createPlaceTool();
const options = new Control();
placement.renderOptions(options);
await placement.onActivate();
assert.equal(plane, 11);
const offset = options.children[1].children[0];
offset.value = '2.52';
void offset.oninput();
assert.equal(plane, 13.52);
const beforePlacement=saved;
pick([12, 25, plane]);
await Promise.resolve();
assert.equal(saved,beforePlacement);
confirmPlace(true);
await Promise.resolve();
assert.equal(saved.type, 'placeFamilyInstance');
assert.equal(saved.typeId, 'terminal');
assert.deepEqual(rounded([saved.placement.placement.position]), [[1, 2, 2.52]]);
placement.onDeactivate();
console.log('Route and Place SDK checks passed');
