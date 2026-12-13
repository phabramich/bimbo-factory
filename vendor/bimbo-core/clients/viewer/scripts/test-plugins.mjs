// Run from a built checkout, using an isolated database and a disposable Chrome profile.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const root = fileURLToPath(new URL('../../../', import.meta.url));
const cli = join(root, 'target/debug/bimbo');
const dir = await mkdtemp(join(tmpdir(), 'bimbo-plugins-'));
const db = ['--db', join(dir, 'test.db')];
let server, browser, page;
try {
  for (const id of ['one', 'two']) execFileSync(cli, [...db, 'init', '--name', id, '--id', id]);
  const probe = createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const { port } = probe.address();
  await new Promise((resolve) => probe.close(resolve));
  const url = 'http://127.0.0.1:' + port;
  server = spawn(cli, [
    ...db,
    'serve',
    '--port',
    String(port),
    '--viewer-dir',
    join(root, 'clients/viewer/dist'),
  ]);
  const deadline = Date.now() + 10000;
  while (!(await fetch(url + '/health').catch(() => null))?.ok) {
    assert.ok(server.exitCode === null && Date.now() < deadline, 'Server did not start');
    await sleep(50);
  }
  browser = await chromium.launch({
    channel: process.env.BIMBO_BROWSER_CHANNEL || 'chrome',
    args: ['--enable-unsafe-swiftshader', '--enable-features=WebMCP'],
  });
  const context = await browser.newContext({ viewport: { width: 1440, height: 940 }, locale: 'en-US' });
  const errors = [];
  page = await context.newPage();
  const observer = await context.newPage();
  for (const p of [page, observer]) {
    p.setDefaultTimeout(7500);
    p.on('pageerror', (err) => errors.push(err.message));
    await p.goto(url + '/?doc=one');
    await p.waitForFunction(
      async () => window.bimbo?.agent && (await window.bimbo.agent.execute('bimbo_context')).ready,
    );
  }
  const button = (name) => page.getByRole('button', { name, exact: true });
  const run = (key, input = {}) =>
    page.evaluate(
      async ([key, input]) => {
        const ctx = document.modelContext;
        const tool = (await ctx.getTools()).find((t) => t.name === 'bimbo_' + key);
        return JSON.parse(await ctx.executeTool(tool, input));
      },
      [key, input],
    );
  const args = (rev) => ({ docId: 'one', baseRevision: rev, requestId: 'review-' + rev });
  assert.equal((await run('context')).writable, false);
  const intent = {
    type: 'batch',
    items: [
      { intent: { type: 'createBuilding', id: 'b', name: 'Building' } },
      { intent: { type: 'createStorey', id: 's', buildingId: 'b', name: 'Storey', elevation: 0, height: 3 } },
      {
        intent: {
          type: 'createMass',
          id: 'mass',
          name: 'Rooms',
          form: {
            mode: 'extruded',
            height: 3,
            baseOffset: 0,
            base: {
              kind: 'polygon',
              outer: [
                [0, 0],
                [6, 0],
                [6, 4],
                [0, 4],
              ],
            },
          },
        },
      },
    ],
  };
  assert.ok((await run('schema', { type: 'createMass' })).properties.form);
  assert.ok((await run('schema', { type: 'Wall', entity: true })).properties.curve);
  assert.equal((await run('commit', { ...args(0), intent })).isError, true);
  assert.equal((await run('plan', { docId: 'one', baseRevision: 0, intent })).patch.baseRevision, 0);
  assert.equal((await run('context')).revision, 0);
  await button('Agent access').click();
  await button('Allow agent editing').click();
  assert.equal(await page.evaluate(() => window.bimbo.canEdit()), false);
  const created = await run('commit', { ...args(0), intent });
  assert.equal(created.revision, 1, JSON.stringify(created));
  await observer.waitForFunction(() => window.bimbo.revision() === 1 && window.bimbo.getActiveStorey());
  assert.equal((await run('query', { filter: { types: ['Mass'] } })).total, 1);
  assert.equal((await run('report', { report: 'checks' })).revision, 1);
  assert.equal((await run('commit', { ...args(0), intent })).isError, true);
  assert.equal((await run('commit', { ...args(1), docId: 'two', intent })).isError, true);
  const mass = async () => (await run('inspect', { id: 'mass' })).entity;
  await button('Stop agent editing').click();
  const base = (rev = 1) => ({ docId: 'one', baseRevision: rev });
  const ready = async (p) =>
    p.waitForFunction(
      async () => window.bimbo?.agent && (await window.bimbo.agent.execute('bimbo_context')).ready,
    );
  const plugin = {
    id: 'mass-check',
    title: 'Mass inspector',
    fields: [
      { id: 'item', label: 'Object', type: 'entity', tab: 'Check' },
      { id: 'mode', label: 'Mode', type: 'select', options: ['Brief', 'Details'], tab: 'Check' },
      {
        id: 'extra',
        label: 'Show area',
        type: 'checkbox',
        when: { field: 'mode', equals: 'Details' },
        tab: 'Check',
        group: 'Options',
      },
      {
        id: 'delta',
        label: 'Change',
        type: 'range',
        min: 0,
        max: 5,
        step: 0.5,
        default: 1,
        tab: 'Change height',
      },
    ],
    actions: [
      {
        id: 'analyze',
        label: 'Inspect object',
        tab: 'Check',
        code: `
const id=values.item || (await bim.query({types:['Mass']})).items[0].id;
const {entity}=await bim.inspect(id);
const {revision}=await bim.report('checks');
return {message:[typeof window,typeof fetch,typeof document,typeof localStorage,typeof bim.commit].join(','),
metrics:[{label:'Revision',value:revision}],rows:[{label:entity.name,id,value:entity.form.height}],set:{item:id}};`,
      },
      {
        id: 'adjust',
        label: 'Preview height',
        tab: 'Change height',
        code: `
return {intent:{type:'pushPullEntity',entityId:values.item,deltaHeight:values.delta}};`,
      },
    ],
  };
  const id = plugin.id;
  const install = (extra = {}) => run('plugin_install', { ...base(), plugin, ...extra });
  const invoke = (action, extra = {}) => run('plugin_run', { ...base(), id, action, ...extra });
  const denied = async (promise) => {
    const result = await promise;
    assert.equal(result.isError, true, JSON.stringify(result));
    return result.error;
  };
  const form = page.locator('.plugin-form');
  const results = page.locator('.plugin-results');
  assert.equal((await run('plugin_list')).plugins.length, 3);
  assert.ok((await run('plugin_guide')).kinds.includes('point'));
  await denied(install());
  await button('Allow tool creation').click();
  assert.equal((await run('context')).writable, false);
  const entry = await install();
  assert.equal(entry.scope, 'session', JSON.stringify(entry));
  assert.equal(entry.shown, true);
  assert.deepEqual((await run('plugin_get', { id })).plugin, plugin);
  await denied(install());
  await denied(install({ docId: 'two', expectedVersion: entry.version }));
  await denied(install({ plugin: { ...plugin, id: 'sample-box' }, expectedVersion: '1' }));
  await denied(install({ plugin: { ...plugin, id: 'bad', fields: [...plugin.fields, plugin.fields[0]] } }));
  await denied(
    install({
      expectedVersion: entry.version,
      plugin: { ...plugin, actions: [{ id: 'bad', label: 'Syntax', code: 'return ( ;' }] },
    }),
  );
  assert.equal((await run('plugin_get', { id })).version, entry.version);
  await denied(invoke('analyze', { baseRevision: 0 }));
  await denied(invoke('adjust', { values: { delta: 20 } }));
  assert.equal(await form.getByLabel('Show area').isVisible(), false);
  await form.getByLabel('Mode').selectOption('Details');
  await form.getByLabel('Show area').check();
  await button('Inspect object').click();
  await results.filter({ hasText: 'undefined,undefined,undefined,undefined,undefined' }).waitFor();
  assert.equal(await results.locator('.plugin-output').textContent(), 'Rooms3');
  assert.equal((await run('plugin_list')).active.values.item, 'mass');
  await button('Change height').click();
  assert.equal(await results.textContent(), '', 'Results must stay in the tab that produced them');
  await form.getByLabel('Change', { exact: true }).press('ArrowRight');
  const change = await invoke('adjust', { show: true });
  assert.deepEqual(change.plan?.updatedIds, ['mass'], JSON.stringify(change));
  assert.equal(change.result.intent.deltaHeight, 1.5);
  assert.equal((await run('context')).revision, 1);
  await button('Enable editing').click();
  assert.equal((await run('context')).revision, 1);
  await button('Apply changes').click();
  const revision = async (n, p = page) => p.waitForFunction((n) => window.bimbo.revision() === n, n);
  await revision(2);
  assert.equal((await mass()).form.height, 4.5);
  await button('Undo').click();
  await revision(3);
  assert.equal((await mass()).form.height, 3);
  assert.equal((await run('context')).writable, false);
  console.log('Native WebMCP, custom tabs, conditions, reads, preview, manual apply and undo passed');
  await button('Preview height').click();
  await button('Apply changes').waitFor();
  await revision(3, observer);
  await observer.getByRole('button', { name: 'Edit model', exact: true }).click();
  await observer.evaluate(() =>
    window.bimbo.commit({ type: 'pushPullEntity', entityId: 'mass', deltaHeight: 0.25 }),
  );
  await revision(4);
  await button('Apply changes').waitFor({ state: 'detached' });
  assert.equal((await mass()).form.height, 3.25);
  await button('Save tool').click();
  await button('Save tool').waitFor({ state: 'detached' });
  const saved = await run('plugin_get', { id });
  assert.equal(saved.scope, 'personal');
  const peerHas = async (exists) =>
    observer.waitForFunction(
      async ({ id, exists }) => {
        const { plugins } = await window.bimbo.agent.execute('bimbo_plugin_list');
        return plugins.some((p) => p.id === id) === exists;
      },
      { id, exists },
    );
  await peerHas(true);
  await denied(install({ ...base(4), save: true, expectedVersion: entry.version }));
  await denied(install({ ...base(4), expectedVersion: saved.version }));
  const updated = await install({
    ...base(4),
    save: true,
    expectedVersion: saved.version,
    plugin: { ...plugin, title: 'Mass updated' },
  });
  assert.equal(updated.scope, 'personal');
  const download = page.waitForEvent('download');
  await button('Export tool').click();
  const path = await (await download).path();
  const test = {
    id: 'isolation',
    title: 'Test',
    fields: [],
    actions: [
      { id: 'spin', label: 'Loop', code: 'while(true){}' },
      { id: 'flood', label: 'Flood', code: 'for(let n=0;n<34;n++)await bim.inspect("mass");return {};' },
      { id: 'markup', label: 'Markup', code: 'return {message:"<b>hello</b>"};' },
    ],
  };
  assert.equal((await install({ ...base(4), plugin: test })).scope, 'session');
  await denied(invoke('spin', { ...base(4), id: test.id }));
  assert.match(await denied(invoke('flood', { ...base(4), id: test.id })), /excessive/);
  await invoke('markup', { ...base(4), id: test.id, show: true });
  assert.equal(await results.textContent(), '<b>hello</b>');
  assert.equal(await results.locator('b').count(), 0);
  await page.reload();
  await ready(page);
  assert.equal((await run('plugin_list')).canManage, false);
  assert.equal((await run('plugin_get', { id })).plugin.title, 'Mass updated');
  await denied(run('plugin_get', { id: test.id }));
  const remove = () => run('plugin_remove', { ...base(4), id, expectedVersion: updated.version });
  await denied(remove());
  await button('Agent access').click();
  await button('Allow tool creation').click();
  await denied(run('plugin_remove', { ...base(4), id, expectedVersion: saved.version }));
  assert.equal((await remove()).removed, id);
  await peerHas(false);
  await button('My tools').click();
  await page.locator('.library-panel input[type=file]').setInputFiles(path);
  await page.getByRole('dialog', { name: 'Tool definition' }).waitFor();
  await denied(install({ ...base(4) }));
  await button('Save tool').click();
  await button('Edit code').waitFor();
  assert.equal((await run('plugin_get', { id })).plugin.title, 'Mass updated');
  assert.equal(await results.textContent(), '');
  console.log('Peer refresh, stale previews, versions, limits, reload, removal and export/import passed');
  await run('plugin_open', { ...base(4), id: 'sample-box' });
  await button('First corner').click();
  await page.keyboard.press('Escape');
  await page.locator('.plugin-form:not([inert])').waitFor();
  assert.equal(await form.getAttribute('inert'), null);
  for (const [name, x, y] of [
    ['First corner', 440, 405],
    ['Second corner', 675, 536],
  ]) {
    await button(name).click();
    await page.mouse.move(x, y);
    await page.mouse.click(x, y);
    await button('Clear · ' + name).waitFor();
  }
  await button('Preview mass').click();
  await button('Enable editing').waitFor();
  const { active } = await run('plugin_list');
  assert.equal(active.values.a[2], 0);
  assert.equal(active.values.b[2], 0);
  assert.equal((await run('context')).revision, 4);
  await button('Enable editing').click();
  await button('Apply changes').click();
  await revision(5);
  assert.equal((await run('query', { filter: { types: ['Mass'] } })).total, 2);
  assert.deepEqual(errors, []);
  console.log('Viewport corner picks, Escape, preview lines and entity creation passed');
} catch (error) {
  console.error(await page?.evaluate(() => document.body.innerText.slice(0, 800)));
  throw error;
} finally {
  await browser?.close();
  if (server?.kill()) await once(server, 'exit');
  await rm(dir, { recursive: true, force: true });
}
