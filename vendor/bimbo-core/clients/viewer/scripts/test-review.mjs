// Run from a built checkout, using an isolated database and a disposable Chrome profile.
import assert from 'node:assert/strict';
import { PerspectiveCamera, Vector3 } from 'three';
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
const dir = await mkdtemp(join(tmpdir(), 'bimbo-review-'));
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
  const mode = page.locator('.switcher .action[aria-pressed=true]').first();
  assert.equal(await mode.evaluate((el) => getComputedStyle(el).backgroundColor), 'rgb(255, 223, 237)');
  const activeTool = page.locator('.tool-bar .tool-btn[aria-pressed=true]').first();
  assert.equal(await activeTool.evaluate((el) => getComputedStyle(el).backgroundColor), 'rgb(40, 42, 48)');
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
  const change = {
    ...args(1),
    ops: [{ op: 'replaceEntities', entities: { mass: { ...(await mass()), name: 'Wall' } } }],
  };
  const patched = await run('patch', change);
  assert.equal(patched.revision, 2, JSON.stringify(patched));
  assert.equal((await mass()).name, 'Wall');
  await page.locator('.agent-log summary').first().click();
  await page.locator('.agent-log .entity-link[title="mass"]').first().waitFor();
  await button('Undo agent change').click();
  await page.waitForFunction(() => window.bimbo.revision() === 3);
  assert.equal((await mass()).name, 'Rooms');
  assert.equal((await run('redo', args(3))).revision, 4);
  assert.equal((await run('undo', args(4))).revision, 5);
  assert.equal((await mass()).name, 'Rooms');
  await button('Stop agent editing').click();
  assert.equal((await run('redo', args(5))).isError, true);
  await button('Allow agent editing').click();
  await button('Agent access').click();
  console.log('WebMCP: native commit, peer refresh, patch, preview, report, undo, redo and guards passed');

  const canvas = page.locator('.viewport-canvas-host canvas');
  const bounds = await canvas.boundingBox();
  const camera = async () => (await run('context')).camera;
  const assertCamera = async (before) => {
    const current = await camera();
    assert.equal(current.mode, before.mode);
    assert.equal(current.halfHeight, before.halfHeight);
    for (const key of ['position', 'target'])
      assert.ok(Math.hypot(...current[key].map((x, i) => x - before[key][i])) < 1e-8);
  };
  const palette = page.locator('.tool-palette');
  const dock = await palette.boundingBox();
  assert.ok(dock.height <= 44 && dock.width < 216);
  assert.equal(await palette.getByRole('button').count(), 5);
  assert.equal(await button('Create').count(), 0);
  const initial = await camera();
  await button('Details').click();
  assert.deepEqual(await canvas.boundingBox(), bounds);
  await assertCamera(initial);
  await button('Close panel').click();

  // In perspective the dolly must follow the off-centre cursor ray.
  assert.equal(initial.mode, 'perspective');
  const perspective = new PerspectiveCamera(36, bounds.width / bounds.height, 0.05, 5000);
  perspective.up.set(0, 0, 1);
  perspective.position.fromArray(initial.position);
  perspective.lookAt(...initial.target);
  perspective.updateMatrixWorld();
  const ray = new Vector3(-0.25, 0.25, 0).unproject(perspective).sub(perspective.position).normalize();
  await page.mouse.move(bounds.x + bounds.width * 0.375, bounds.y + bounds.height * 0.375);
  await page.mouse.wheel(0, -100);
  await page.waitForFunction(
    async (x) => Math.abs((await window.bimbo.agent.execute('bimbo_context')).camera.position[0] - x) > 1e-5,
    initial.position[0],
  );
  const travel = new Vector3(...(await camera()).position).sub(perspective.position).normalize();
  assert.ok(travel.dot(ray) > 0.99999, 'Perspective zoom drifted from cursor');
  assert.equal(await button('Fit model').count(), 0);
  await button('View settings').click();
  await button('Fit model').click();
  await button('Close settings').click();
  await button('Sections').click();
  await button('Cut X').click();
  await button('Cut Z').click();
  await button('Reverse cut').click();
  const coord = page.getByLabel('Cut coordinate (m)');
  await coord.fill('1.125');
  await coord.press('Enter');
  const cuts = (await run('context')).cuts;
  assert.equal(cuts.length, 2);
  assert.deepEqual(cuts[1], { axis: 2, flip: true, position: 1.125 });
  await button('View settings').click();
  await button('Save view…').click();
  assert.equal((await run('context')).writable, false);
  assert.equal((await run('redo', args(5))).isError, true);
  await page.getByLabel('View name').fill('Review cuts');
  await button('Save view').click();
  assert.equal((await run('context')).writable, true);
  await button('Clear all').click();
  assert.equal((await run('context')).cuts.length, 0);
  await button('View settings').click();
  await button('Review cuts').click();
  assert.deepEqual((await run('context')).cuts, cuts);
  await button('Sections').click();
  await button('Clear all').click();
  await button('View settings').click();
  await button('Orthographic').click();
  await button('Top').click();
  const project = ({ target, halfHeight }, x, y) => [
    bounds.x + bounds.width / 2 + ((x - target[0]) * bounds.height) / (2 * halfHeight),
    bounds.y + bounds.height / 2 - ((y - target[1]) * bounds.height) / (2 * halfHeight),
  ];
  await button('Zoom out').click();
  await button('Close settings').click();
  const view = await camera();
  const start = project(view, 0, 0),
    end = project(view, 6, 0);
  await button('Tape').click();
  assert.deepEqual(await canvas.boundingBox(), bounds);
  const marker = page.locator('.plane-dot');
  await page.mouse.move(start[0] + 4, start[1] - 2);
  assert.equal(await marker.getAttribute('data-snap'), 'Vertex');
  const point = await marker.boundingBox();
  assert.ok(Math.abs(point.x + point.width / 2 - start[0]) < 0.5);
  await page.keyboard.down('Alt');
  await page.mouse.move(start[0] + 3, start[1] - 3);
  assert.equal(await marker.getAttribute('data-snap'), 'Face');
  await page.keyboard.up('Alt');
  await page.mouse.click(start[0] + 4, start[1] - 2);
  await page.mouse.move(...project(view, 3, 0));
  assert.equal(await marker.getAttribute('data-snap'), 'Midpoint');
  await page.mouse.move(...project(view, 4, 0));
  assert.equal(await marker.getAttribute('data-snap'), 'Edge');
  await button('Close panel').click();
  await assertCamera(view);
  await page.mouse.move(...end);
  await page.mouse.click(...end);
  const measurement = (await run('context')).measurement;
  assert.equal(measurement.complete, true);
  assert.equal(measurement.length, 6);
  assert.equal(measurement.start[2], 3);
  await button('Tape').click();
  await button('XY').click();
  await page.getByLabel('Plane coordinate (m)').fill('1.25');
  await button('Tape').click();
  await page.mouse.click(...start);
  await page.mouse.click(...end);
  const locked = (await run('context')).measurement;
  assert.equal(locked.start[2], 1.25);
  assert.equal(locked.end[2], 1.25);
  assert.equal(locked.length, 6);
  await page.keyboard.press('Escape');
  assert.equal((await run('context')).revision, 5);
  const anchor = project(view, 4, 3);
  await page.mouse.move(...anchor);
  await page.mouse.wheel(0, -100);
  await page.waitForFunction(
    async (h) => (await window.bimbo.agent.execute('bimbo_context')).camera.halfHeight < h,
    view.halfHeight,
  );
  const zoomed = project(await camera(), 4, 3);
  assert.ok(Math.hypot(anchor[0] - zoomed[0], anchor[1] - zoomed[1]) < 1);
  console.log('Camera, sections, saved views, vertex, edge, midpoint, tape and plane passed');
  await button('Tape').click();
  await page.mouse.move(...zoomed);
  await marker.waitFor();
  const beforeWheel = await camera();
  await page.mouse.wheel(0, 100);
  await page.waitForFunction(
    async (h) => (await window.bimbo.agent.execute('bimbo_context')).camera.halfHeight > h,
    beforeWheel.halfHeight,
  );
  await marker.waitFor();
  await page.keyboard.press('Escape');
  const panStart = await camera();
  await button('Pan').click();
  await page.mouse.move(640, 430);
  await page.mouse.down();
  await page.mouse.move(700, 390, { steps: 6 });
  await page.mouse.up();
  const panEnd = await camera();
  assert.notDeepEqual(panEnd.target, panStart.target);
  for (let i = 0; i < 3; i++)
    assert.ok(
      Math.abs(panEnd.position[i] - panStart.position[i] - (panEnd.target[i] - panStart.target[i])) < 1e-7,
    );
  assert.equal((await run('context')).selection, null);
  await page.keyboard.press('v');
  assert.equal((await run('context')).tool, 'select');
  await button('View settings').click();
  await button('Top').click();
  await button('Zoom out').click();
  await button('Close settings').click();
  await button('Edit model').click();
  assert.equal(await button('Wall').count(), 0);
  await button('Create').click();
  await button('Wall').click();
  await page.waitForFunction(
    () => document.querySelector('.viewport-canvas-host canvas').style.cursor === 'crosshair',
  );
  await page.getByLabel('Plane offset (m)').fill('1.2');
  const zoom = await camera();
  await button('Close panel').click();
  await button('Create').click();
  await page.mouse.click(410, 390);
  await page.locator('.create-choices').waitFor({ state: 'hidden' });
  assert.equal((await run('context')).tool, 'wall');
  for (const x of [0, 6]) {
    const [px, py] = project(zoom, x, 0);
    await page.mouse.move(px + 2, py - 2);
    assert.equal(await marker.getAttribute('data-snap'), 'Intersection');
    await page.mouse.click(px + 2, py - 2);
  }
  await button('Create').click();
  await page.keyboard.press('Escape');
  assert.equal((await run('context')).tool, 'wall');
  await button('Wall').click();
  await button('Finish').click();
  await page.waitForFunction(() => window.bimbo.revision() === 6);
  const wall = (await run('query', { filter: { types: ['Wall'], compact: false } })).items[0];
  assert.equal(wall.baseOffset, 1.2);
  assert.deepEqual(wall.curve.start, [0, 0]);
  assert.deepEqual(wall.curve.end, [6, 0]);
  await page.evaluate((id) => window.bimbo.select(id), wall.id);
  const actions = page.locator('.selection-actions');
  await actions.getByRole('button', { name: 'Opening' }).click();
  await page.locator('.tool-status').filter({ hasText: 'Pick the centre' }).waitFor();
  await page.keyboard.press('Escape');
  await actions.getByRole('button', { name: 'Push/Pull' }).click();
  await page.locator('.tool-opt-tag').filter({ hasText: wall.name }).waitFor();
  await page.keyboard.press('Escape');
  await actions.getByRole('button', { name: 'Move' }).click();
  await page.locator('.tool-status').filter({ hasText: 'Choose a reference point' }).waitFor();
  await page.keyboard.press('Escape');
  await page.evaluate(() => window.bimbo.select('mass'));
  assert.equal(await actions.getByRole('button').count(), 2);
  assert.equal(await actions.getByRole('button', { name: 'Opening' }).count(), 0);
  await button('Done editing').click();
  assert.equal(await actions.count(), 0);
  assert.equal((await run('context')).revision, 6);
  await page.getByLabel('Active document').selectOption('two');
  await page.waitForFunction(async () => (await window.bimbo.agent.execute('bimbo_context')).ready);
  assert.equal((await run('context')).writable, false);
  await page.getByLabel('Active document').selectOption('one');
  await page.waitForFunction(() => window.bimbo.revision() === 6);
  const logo = button('Main menu').locator('.wordmark');
  await logo.evaluate(img => img.decode());
  assert.equal(await logo.getAttribute('alt'), 'BIMbo');
  assert.ok(await logo.evaluate(img => img.naturalWidth > 0 && !img.draggable));
  await logo.click();
  const languages = page.locator('#main-menu').getByRole('combobox');
  assert.equal(await languages.inputValue(), 'en');
  await page.keyboard.press('End');
  assert.ok(await languages.evaluate((el) => el === document.activeElement));
  await languages.selectOption('ru');
  await button('Рулетка').waitFor();
  await page.waitForFunction(() => window.bimbo.revision() === 6);
  await page.evaluate(() => window.bimbo.select('mass'));
  await page
    .locator('.entity-title')
    .getByText('Rooms', { exact: true })
    .or(page.locator('.entity-title', { hasText: 'Rooms' }))
    .first()
    .waitFor();
  await button('Закрыть панель').click();
  await button('Сечения').click();
  await button('Сечение Z').click();
  await button('Рулетка').click();
  await button('Доступ агента').click();
  await button('Разрешить агенту правки').click();
  assert.equal((await run('context')).writable, true);
  await page.reload();
  await button('Рулетка').waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.lang), 'ru');
  assert.equal((await run('context')).writable, false);
  await button('Главное меню').click();
  assert.equal(await languages.inputValue(), 'ru');
  for (const [locale, name, menu, edit] of [
    ['de', 'Deutsch', 'Hauptmenü', 'Modell bearbeiten'],
    ['es', 'Español', 'Menú principal', 'Editar modelo'],
    ['fr', 'Français', 'Menu principal', 'Modifier le modèle'],
    ['zh', '简体中文', '主菜单', '编辑模型'],
    ['en', 'English', 'Main menu', 'Edit model'],
  ]) {
    assert.equal(await languages.locator('option').count(), 6);
    await languages.selectOption({ label: name });
    await button(edit).waitFor();
    await page.waitForFunction(() => window.bimbo?.revision() === 6);
    assert.equal(await page.evaluate(() => document.documentElement.lang), locale);
    assert.equal(await page.evaluate(() => localStorage.getItem('bimbo.language')), locale);
    assert.equal(new URL(page.url()).searchParams.get('lang'), locale);
    await button(menu).click();
    assert.equal(await languages.inputValue(), locale);
  }
  await page.keyboard.press('Escape');
  await button('Tape').waitFor();
  assert.deepEqual(errors, []);
  console.log('Dynamic wall placement, grant reset and language switch passed');
} catch (error) {
  console.error(await page?.evaluate(() => document.body.innerText.slice(0, 800)));
  throw error;
} finally {
  await browser?.close();
  if (server?.kill()) await once(server, 'exit');
  await rm(dir, { recursive: true, force: true });
}
