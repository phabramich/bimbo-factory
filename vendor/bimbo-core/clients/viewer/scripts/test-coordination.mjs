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
  execFileSync(cli, [...db, 'commit', 'studio', '--base-rev', '0',
    '--file', join(root, 'examples', 'coordination.intent.json')]);

  const probe = createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const { port } = probe.address();
  await new Promise(resolve => probe.close(resolve));
  const url = 'http://127.0.0.1:' + port;
  server = spawn(cli, [...db, 'serve', '--port', String(port),
    '--viewer-dir', join(root, 'clients/viewer/dist')], { stdio: 'inherit' });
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
  let diff = false;
  page.on('pageerror', err => errors.push(err.message));
  page.on('response', r => {
    if (r.ok() && r.url().includes('/render-plan-diff.bin')) diff = true;
  });
  const button = name => page.getByRole('button', { name, exact: true });
  const report = () => page.evaluate(() => window.bimbo.coordination());
  const revision = n => page.waitForFunction(n => window.bimbo?.revision() === n, n);
  const sketch = async () => {
    await page.keyboard.press('r');
    await page.getByLabel('New system name').fill('Spare duct');
    const canvas = page.locator('.viewport-canvas-host canvas');
    await canvas.click({ position: { x: 290, y: 330 } });
    await canvas.click({ position: { x: 420, y: 360 } });
    await page.keyboard.press('Enter');
  };

  await page.goto(url + '/?doc=studio');
  await revision(1);
  const before = await report();
  // Hold a real response across the next commit. The observer must catch up via
  // WebSocket even if the notification arrives while a refresh is in progress.
  const observer = await browser.newPage({ locale: 'en-US' });
  observer.setDefaultTimeout(10000);
  observer.on('pageerror', err => errors.push(err.message));
  const observed = n => observer.waitForFunction(n => window.bimbo?.revision() === n, n);
  await observer.goto(url + '/?doc=studio');
  await observed(1);
  let release;
  const blocked = new Promise(resolve => { release = resolve; });
  const held = observer.waitForRequest('**/coordination*');
  await observer.route('**/coordination*', async route => {
    const response = await route.fetch();
    await blocked;
    await route.fulfill({ response });
  }, { times: 1 });
  await button('Edit model').click();
  await page.keyboard.press('f');
  await page.getByLabel('Family type').selectOption('fam:supply');
  await page.getByLabel('Placement height above storey').fill('2.52');
  await page.locator('.viewport-canvas-host canvas').click({ position: { x: 480, y: 390 } });
  await page.getByRole('dialog').getByRole('button',{name:'Apply'}).click();
  await revision(2);
  const added = (await report()).equipment.find(e => !before.equipment.some(old => old.id === e.id));
  const { id } = added;
  assert.equal(added.ports[0].occupied, false);
  assert.equal(added.ports[0].worldPosition[2], 2.6);
  await held;
  await sketch();
  await revision(3);
  release();
  await observed(3);
  const row = observer.locator('.schedule-row').filter({ hasText: 'Spare duct' });
  assert.equal(await row.count(), 1);
  const run = (await report()).systems.find(s => s.name === 'Spare duct');
  assert.equal(run.segmentIds.length, 1);
  assert.equal(run.openEndIds.length, 2);
  await button('Browse').click();
  await page.locator('.schedule-row').filter({ hasText: run.name }).click();
  await button('Node 1').click();
  const first = await page.evaluate(() => window.bimbo.getSelection());
  assert.ok(run.openEndIds.includes(first));
  await page.getByLabel('Available equipment ports').selectOption({ index: 1 });
  await button('Snap to port').click();
  await button('Apply').click();
  await revision(4);
  const { entity } = await page.evaluate(id => window.bimbo.inspect(id), first);
  assert.equal(entity.portRef.instanceId, id);
  assert.deepEqual(entity.position, added.ports[0].worldPosition);
  assert.ok((await report()).equipment.find(e => e.id === id).ports[0].occupied);
  await button('Browse').click();
  await page.locator('.sidebar-left .schedule-row').filter({ hasText: run.name }).click();
  await button('Node 2').click();
  await button('Cap end').click();
  await button('Apply').click();
  await revision(5);
  assert.deepEqual((await report()).systems.find(s => s.id === run.id).openEndIds, []);
  for (let n = 6; n <= 9; n++) {
    await page.keyboard.press('Control+z');
    await revision(n);
  }
  assert.deepEqual(await report(), { ...before, revision: 9 });
  await observed(9);
  assert.equal(await row.count(), 0);
  await observer.close();
  assert.ok(diff, 'Expected a binary render diff');

  // The main toolbar should support a complete edit with no inspector or keyboard.
  const walls = () => page.evaluate(async () => (await window.bimbo.quantities()).entityCounts.Wall);
  const wallCount = await walls();
  await button('Reset view').click();
  await button('Create').click();
  await button('Wall').click();
  const finish = button('Finish');
  await page.locator('.plane-cursor').waitFor();
  const canvas = page.locator('.viewport-canvas-host canvas');
  assert.ok(await finish.isDisabled());
  await canvas.click({ position: { x: 310, y: 430 } });
  assert.ok(await finish.isDisabled());
  await canvas.click({ position: { x: 460, y: 470 } });
  await finish.click();
  await revision(10);
  assert.equal(await walls(), wallCount + 1);
  await button('Undo').click();
  await revision(11);
  assert.equal(await walls(), wallCount);
  await button('Redo').click();
  await revision(12);
  assert.equal(await walls(), wallCount + 1);
  await button('Undo').click();
  await revision(13);
  assert.equal(await walls(), wallCount);

  // A plain architectural file has no mechanical profiles. One undo must
  // remove the new catalog dependencies along with the first system.
  await button('Main menu').click();
  await page.getByRole('menuitem', { name: 'New project' }).click();
  await page.getByLabel('Project name').fill('Network test');
  await button('Create project').click();
  await page.getByRole('dialog').waitFor({state:'hidden'});
  await revision(1);
  const counts = () => page.evaluate(async () => (await window.bimbo.quantities()).entityCounts);
  const original = await counts();
  await sketch();
  await revision(2);
  assert.equal((await report()).systems.length, 1);
  await page.keyboard.press('Control+z');
  await revision(3);
  assert.deepEqual(await counts(), original);
  assert.deepEqual(errors, []);
  console.log('Coordination passed: place, route, snap, cap, live observer, four undos, first system and catalog undo');
} finally {
  await browser?.close();
  if (server?.kill()) await once(server, 'exit');
  await rm(dir, { recursive: true, force: true });
}
