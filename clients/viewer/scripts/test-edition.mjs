// Run against a multi-storey architectural model with plan geometry and rooms.
// Uses a temporary Chrome profile. The test only reads the supplied document.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const url = new URL(process.argv[2] ?? process.env.BIMBO_VIEWER_URL);
url.searchParams.set('lang', 'en');
const dir = await mkdtemp(join(tmpdir(), 'bimbo-edition-'));
const browser = await chromium.launch({
  channel: process.env.BIMBO_BROWSER_CHANNEL || 'chrome',
  args: ['--enable-unsafe-swiftshader'],
});
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, locale: 'en-US' });
  page.setDefaultTimeout(9500);
  const errors = [];
  page.on('pageerror', (err) => errors.push(err.message));
  const button = (name) => page.getByRole('button', { name, exact: true });
  const context = () => page.evaluate(() => window.bimbo.agent.execute('bimbo_context'));
  const checkCamera = async (before) => {
    const current = (await context()).camera;
    assert.equal(current.mode, before.mode);
    assert.ok(Math.abs(current.halfHeight - before.halfHeight) < 1e-8);
    for (const key of ['target', 'position'])
      assert.ok(Math.hypot(...current[key].map((x, i) => x - before[key][i])) < 1e-7);
  };
  await page.goto(url.href);
  await page.waitForFunction(
    async () =>
      window.bimbo?.getActiveStorey() &&
      window.bimbo.agent &&
      (await window.bimbo.agent.execute('bimbo_context')).ready,
  );
  await page.locator('.tool-palette [aria-label="Exploded view"]:enabled').waitFor({ timeout: 15000 });
  const initial = await context();
  const toggle = button('Exploded view');
  const canvas = await page.locator('.viewport-canvas-host canvas').elementHandle();
  const bounds = await canvas.boundingBox();
  assert.ok(await toggle.isEnabled(), 'Select a project with several storeys');
  await toggle.click();
  const flags = page.locator('.level-flag:visible');
  await flags.nth(1).waitFor();
  assert.equal(await toggle.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.locator('dialog[open]').count(), 0);
  assert.equal((await context()).camera.mode, 'orthographic');
  const separated = (await context()).camera;
  assert.deepEqual((await context()).exploded, { gapMeters: 2, openFacade: true });
  await flags.nth(1).click();
  await page.locator('.context-card .context-plan img[src]').evaluate((img) => img.decode());
  await page.locator('.context-card .level-room').first().waitFor();
  assert.equal(await flags.nth(1).getAttribute('aria-pressed'), 'true');
  await page.waitForFunction(() => {
    const active = document.querySelector('.level-flag[aria-pressed=true]');
    return active && getComputedStyle(active).backgroundColor === 'rgb(255, 223, 237)';
  });
  assert.deepEqual(await canvas.boundingBox(), bounds);
  await checkCamera(separated);
  await button('Previous storey').click();
  await page.locator('.floor-step').waitFor();
  assert.equal(await flags.first().getAttribute('aria-pressed'), 'true');
  await page.locator('.context-plan').click();
  await page.locator('.modal-backdrop.open .modal-body svg').first().waitFor();
  await button('3D model').click();
  const slider = page.getByRole('slider', { name: 'Storey spacing' });
  await slider.press('Home');
  assert.equal(await slider.inputValue(), '0');
  await slider.press('ArrowRight');
  await button('Open facade').click();
  assert.equal(await button('Open facade').getAttribute('aria-pressed'), 'false');
  await button('View settings').click();
  await button('Save view…').click();
  await page.getByLabel('View name').fill('Spread check');
  await button('Save view').click();
  await toggle.click();
  await checkCamera(initial.camera);
  assert.equal(await flags.count(), 0);
  await button('View settings').click();
  await button('Spread check').click();
  assert.equal(await slider.inputValue(), '0.1');
  assert.equal(await button('Open facade').getAttribute('aria-pressed'), 'false');
  await button('Tape').click();
  assert.equal(await toggle.getAttribute('aria-pressed'), 'false');
  await checkCamera(initial.camera);
  await page.keyboard.press('Escape');
  assert.equal((await context()).revision, initial.revision);
  assert.equal((await context()).exploded, null);
  const storey = page.getByLabel('Storey', { exact: true });
  const [floor] = await storey.selectOption({ index: 2 });
  await toggle.click();
  await flags.nth(1).waitFor();
  assert.equal(await storey.inputValue(), '');
  await toggle.click();
  assert.equal(await storey.inputValue(), floor);
  await checkCamera(initial.camera);
  console.log('Same canvas, level card, plan, facade, spacing, bookmarks and camera return passed');

  const preview = page.locator('iframe.showcase-preview');
  await button('Showcase').click();
  await preview.waitFor({ timeout: 90000 });
  const frame = page.frameLocator('iframe.showcase-preview');
  await frame.locator('.layer.on').waitFor();
  const heading = await frame.locator('h1').innerText();
  const save = page.waitForEvent('download');
  await button('Download HTML').click();
  const file = join(dir, 'showcase.html');
  await (await save).saveAs(file);
  await button('Back').click();
  await preview.waitFor({ state: 'detached' });
  assert.equal((await context()).revision, initial.revision);
  assert.doesNotMatch(
    await readFile(file, 'utf8'),
    /data-entity-id|\/api\/v1\/docs|replaceEntities|data-bimbo-osm/,
  );

  await page.route('**/summary', async (route) => {
    const response = await route.fetch();
    const json = await response.json();
    await route.fulfill({ response, json: { ...json, revision: json.revision + 1 } });
  });
  await button('Showcase').click();
  await page.getByText(/Model updated\. Reopen/).waitFor({ timeout: 90000 });
  assert.equal(await button('Download HTML').count(), 0);
  await button('Back').click();
  console.log('Snapshot export and mismatched revision rejection passed');

  await page.unroute('**/summary');
  const link = new URL(url);
  link.searchParams.set('view', 'structure');
  link.searchParams.set('level', floor);
  await page.goto(link.href);
  await page.locator('[data-view="Structure"][aria-pressed=true]').waitFor({ state: 'attached', timeout: 30000 });
  assert.equal(await storey.inputValue(), floor);
  assert.equal(new URL(page.url()).searchParams.has('level'), false);
  const system = await page.evaluate(async () => (await window.bimbo.coordination()).systems[0]);
  if (system) {
    link.searchParams.delete('level');
    link.searchParams.set('view', 'services');
    link.searchParams.set('system', system.id);
    await page.goto(link.href);
    await page.locator('[data-view="Services"][aria-pressed=true]').waitFor({ state: 'attached', timeout: 30000 });
    assert.equal(await page.locator('.filters .filtered span').first().textContent(), system.name);
  }
  assert.equal((await context()).revision, initial.revision);

  const reader = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  reader.on('pageerror', (err) => errors.push(err.message));
  reader.on('request', (req) => {
    if (/^https?:/.test(req.url())) errors.push('External request ' + req.url());
  });
  await reader.context().setOffline(true);
  await reader.goto(pathToFileURL(file).href);
  assert.equal(await reader.locator('h1').innerText(), heading);
  const decoded = async () =>
    reader.locator('.art img').evaluateAll(async (images) => {
      await Promise.all(images.map((img) => img.decode()));
      return images.length;
    });
  assert.ok((await decoded()) > 1);
  await reader.locator('.rooms').click();
  await reader.locator('dialog[open] .room').first().waitFor();
  await reader.keyboard.press('Escape');
  await reader.keyboard.press('ArrowRight');
  assert.notEqual(await reader.locator('h1').innerText(), heading);
  for (const [index, name] of ['Cutaway', 'Facade', 'Floor plan', 'By floor'].entries()) {
    await reader.getByRole('button', { name, exact: true }).click();
    assert.equal(await reader.locator('.modes button[aria-pressed=true]').innerText(), name);
    assert.ok((await decoded()) > (index === 0 || index === 3 ? 1 : 0));
  }
  await reader.setViewportSize({ width: 390, height: 844 });
  const modes = await reader.locator('.modes').boundingBox();
  assert.ok(modes.x >= 0 && modes.x + modes.width <= 390);
  await reader.getByRole('button', { name: 'Floor plan', exact: true }).click();
  assert.equal(await decoded(), 1);
  assert.deepEqual(errors, []);
  console.log('Offline Chrome, all four illustrations, room list, keys and phone layout passed');
} finally {
  await browser.close();
  await rm(dir, { recursive: true, force: true });
}
