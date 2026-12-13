// Build bimbo-cli and the viewer first. Requires Playwright (local or NODE_PATH)
// and Chrome. Set BIMBO_BROWSER_CHANNEL to use a different Playwright channel.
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
const dir = await mkdtemp(join(tmpdir(), 'bimbo-coordination-'));
const db = ['--db', join(dir, 'test.db')];
let server, browser;
try {
  execFileSync(cli, [...db, 'init', '--name', 'Studio', '--id', 'studio']);
  execFileSync(cli, [
    ...db,
    'commit',
    'studio',
    '--base-rev',
    '0',
    '--file',
    join(root, 'examples', 'coordination.intent.json'),
  ]);

  const probe = createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const { port } = probe.address();
  await new Promise(resolve => probe.close(resolve));
  const url = 'http://127.0.0.1:' + port;
  server = spawn(
    cli,
    [...db, 'serve', '--port', String(port), '--viewer-dir', join(root, 'clients/viewer/dist')],
    { stdio: 'inherit' },
  );
  const deadline = Date.now() + 10000;
  while (!(await fetch(url + '/health').catch(() => null))?.ok) {
    assert.ok(server.exitCode === null && Date.now() < deadline, 'Test server did not start');
    await sleep(50);
  }

  browser = await chromium.launch({
    channel: process.env.BIMBO_BROWSER_CHANNEL || 'chrome',
    args: ['--enable-unsafe-swiftshader'],
  });
  const page = await browser.newPage({ locale: 'en-US', viewport: { width: 1512, height: 940 } });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on('pageerror', err => errors.push(err.message));
  const btn = name => page.getByRole('button', { name, exact: true });
  const ready = n => page.waitForFunction(n => window.bimbo?.revision() === n, n);
  const current = () => page.evaluate(() => window.bimbo.revision());
  const tool = () => page.evaluate(() => window.bimbo.getActiveTool());
  const key = k => page.keyboard.press(k);
  const counts = () => page.evaluate(async () => (await window.bimbo.quantities()).entityCounts);
  const point = page.locator('.plane-cursor');
  const dialog = page.locator('.edit-dialog');
  const click = (x, y) => page.mouse.click(x, y);
  const choose = id => page.evaluate(id => window.bimbo.select(id), id);
  const inspect = id => page.evaluate(async id => (await window.bimbo.inspect(id)).entity, id);
  await page.goto(url + '/?doc=studio');
  await ready(1);
  await key('w');
  await key('Control+z');
  assert.equal(await tool(), 'select');
  assert.equal(await btn('Wall').count(), 0);
  assert.equal(
    await page.evaluate(async () => {
      try {
        await window.bimbo.undo();
        return false;
      } catch {
        return true;
      }
    }),
    true,
  );
  await btn('Edit model').click();
  await btn('Create').click();
  await btn('Place').click();
  await point.waitFor();
  await click(420, 420);
  await dialog.waitFor();
  await key('Control+z');
  await dialog.waitFor({ state: 'hidden' });
  await page.waitForFunction(() => window.bimbo.getActiveTool() === 'select');
  assert.equal(await tool(), 'select');
  assert.equal(await current(), 1);
  await btn('Main menu').click();
  await page.getByRole('menuitem', { name: 'New project' }).click();
  await page.getByLabel('Project name').fill('Drawing QA');
  await page.getByLabel('Storeys').fill('2');
  await btn('Create project').click();
  await dialog.waitFor({ state: 'hidden' });
  await ready(1);
  const doc = await page.evaluate(() => window.bimbo.docId());
  assert.notEqual(doc, 'studio');
  const original = await counts();
  assert.equal(original.Wall, 4);
  await btn('Create').click();
  await btn('Wall').click();
  await point.waitFor();
  await page.getByLabel('Snap 100 mm').check();
  await page.mouse.move(400, 370);
  await page.mouse.down();
  await page.mouse.move(440, 370);
  await page.mouse.move(400, 370);
  await page.mouse.up();
  await click(520, 370);
  assert.equal(await btn('Finish').isDisabled(), true);
  await click(800, 370);
  assert.equal(await btn('Finish').isEnabled(), true);
  await key('Control+z');
  assert.equal(await btn('Finish').isDisabled(), true);
  await key('Meta+Shift+z');
  assert.equal(await btn('Finish').isEnabled(), true);
  assert.equal(await current(), 1);
  await btn('Finish').click();
  await ready(2);
  await point.waitFor({ state: 'hidden' });
  assert.equal((await counts()).Wall, 5);
  const added = await page.evaluate(async () =>
    (await window.bimbo.query({ types: ['Wall'] })).items.find(w => w.name.startsWith('Wall')),
  );
  for (const n of [...added.curve.start, ...added.curve.end]) assert.equal(n * 10, Math.round(n * 10));
  await key('Meta+z');
  await ready(3);
  assert.deepEqual(await counts(), original);
  await key('Control+y');
  await ready(4);
  assert.equal((await counts()).Wall, 5);
  await btn('Floor plan').click();
  await page.locator('svg #dimensions').waitFor({ state: 'attached' });
  await key('Control+z');
  await ready(5);
  const door = await page.evaluate(async () =>
    (await window.bimbo.query({ types: ['Opening'] })).items.find(item => item.kind === 'door'),
  );
  await choose(door.parent);
  await btn('Edit properties').click();
  const propertyBounds = await dialog.boundingBox();
  const toolbar = await page.locator('.top-actions').boundingBox();
  assert.ok(toolbar.y > 0 && toolbar.y <= 20);
  assert.equal(propertyBounds.y, toolbar.y);
  assert.ok(Math.abs(propertyBounds.x + propertyBounds.width - toolbar.x - toolbar.width) <= 1);
  const field = page.getByLabel('Height (m)', { exact: true });
  await field.fill('2.85');
  await key('Control+z');
  assert.equal(await current(), 5);
  await field.fill('2.85');
  await page.getByLabel(/1 · .*\(mm\)/).fill('240');
  const wall = await inspect(door.parent);
  await btn('Check changes').click();
  await page.getByText('1 updated · 1 created', { exact: false }).waitFor();
  await btn('Apply').click();
  await ready(6);
  await dialog.waitFor({ state: 'hidden' });
  const adjusted = await inspect(door.parent);
  assert.equal(adjusted.span.height, 2.85);
  assert.notEqual(adjusted.typeId, wall.typeId);
  assert.equal((await inspect(adjusted.typeId)).layers[0].thickness, 0.24);
  assert.equal((await inspect(wall.typeId)).layers[0].thickness, 0.2);
  await btn('Delete…').click();
  await dialog.locator('li').filter({ hasText: 'Entrance' }).waitFor();
  await key('Escape');
  await dialog.waitFor({ state: 'hidden' });
  assert.equal(await current(), 6);
  await key('Delete');
  await btn('Delete').click();
  await ready(7);
  assert.equal((await counts()).Opening, 1);
  await key('Control+z');
  await ready(8);
  assert.deepEqual(await inspect(door.id), door);
  await btn('3D model').click();
  await btn('Create').click();
  await btn('Polygon').click();
  await page.waitForFunction(()=>document.querySelector('.viewport-canvas-host canvas').style.cursor==='crosshair');
  await page.mouse.move(480,380);
  await point.waitFor();
  await click(480, 380);
  await btn('Done editing').click();
  await point.waitFor({ state: 'hidden' });
  assert.equal(await current(), 8);
  await btn('View settings').click();
  await btn('Orthographic').click();
  await btn('Left').click();
  await btn('Sections').click();
  await btn('Cut Y').click();
  await btn('View settings').click();
  await btn('Save view…').click();
  await page.getByLabel('View name').fill('West section');
  await btn('Save view').click();
  await dialog.waitFor({ state: 'hidden' });
  await page.reload();
  await ready(8);
  assert.equal(await btn('Wall').count(), 0);
  await btn('View settings').click();
  await btn('West section').click();
  await btn('Sections').click();
  assert.equal(await btn('Cut Y').getAttribute('aria-pressed'), 'true');
  await btn('View settings').click();
  assert.match(await btn('Orthographic').getAttribute('class'), /is-active/);
  await btn('Reset view').click();
  await choose(door.parent);
  await key('Delete');
  assert.equal(await dialog.count(), 0);
  assert.deepEqual(await inspect(door.parent), adjusted);
  await btn('Edit model').click();
  await key('Control+z');
  await dialog.waitFor();
  assert.equal(await current(), 8);
  await btn('Cancel').click();
  await btn('Edit properties').click();
  await page.getByLabel('Name', { exact: true }).fill('Stale edit');
  const other = await browser.newPage({ locale: 'en-US' });
  await other.goto(page.url());
  await other.waitForFunction(() => window.bimbo?.revision() === 8);
  await other.getByRole('button', { name: 'Edit model', exact: true }).click();
  await other.evaluate(async id => {
    await window.bimbo.commit({ type: 'updateWall', id, name: 'Other edit' });
  }, door.parent);
  await ready(9);
  await btn('Apply').click();
  await dialog.getByText(/Project or selection changed/).waitFor();
  await btn('Cancel').click();
  assert.equal((await inspect(door.parent)).name, 'Other edit');
  await key('Control+z');
  await dialog.waitFor();
  await btn('Cancel').click();
  assert.equal(await current(), 9);
  await other.close();
  await page.getByLabel('Active document').selectOption('studio');
  await ready(1);
  assert.equal(await btn('Wall').count(), 0);
  await btn('View settings').click();
  assert.equal(await btn('West section').count(), 0);
  await btn('Close settings').click();
  await btn('Main menu').click();
  await page.getByRole('menuitem', { name: 'New project' }).click();
  await page.getByLabel('Project name').fill('Empty');
  await page.getByLabel('Start with a room on Level 1').uncheck();
  await btn('Create project').click();
  await dialog.waitFor({ state: 'hidden' });
  await ready(1);
  const empty = await counts();
  await btn('Create').click();
  await btn('Wall').click();
  await point.waitFor();
  await click(420, 440);
  await click(720, 440);
  await key('Enter');
  await ready(2);
  assert.equal((await counts()).Wall, 1);
  await key('Control+z');
  await ready(3);
  assert.deepEqual(await counts(), empty);
  await btn('Create').click();
  await btn('Route').click();
  await point.waitFor();
  await click(420, 400);
  await click(700, 390);
  assert.equal(await btn('Finish').isEnabled(), true);
  await key('Control+z');
  assert.equal(await btn('Finish').isEnabled(), false);
  await key('Control+Shift+z');
  assert.equal(await btn('Finish').isEnabled(), true);
  await key('Escape');
  assert.equal(await current(), 3);
  assert.deepEqual(errors, []);
  console.log('Architect passed · guarded view, drafts, keyboard, history, layers, delete, reopen');
} catch (error) {
  const page = browser?.contexts()[0]?.pages()[0];
  if (page)
    console.error(
      await page.evaluate(() => [
        window.bimbo?.revision(),
        window.bimbo?.getActiveTool(),
        document.querySelector('.tool-status')?.textContent,
        document.querySelector('.edit-dialog')?.innerText,
      ]),
    );
  throw error;
} finally {
  await browser?.close();
  if (server?.kill()) await once(server, 'exit');
  await rm(dir, { recursive: true, force: true });
}
