// Run against the built Northlight sample. No remote service or project writes required.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { Box2, Vector2 } from 'three';
const root = fileURLToPath(new URL('../', import.meta.url));
const vite = await createServer({
  root,
  configFile: false,
  optimizeDeps: { noDiscovery: true, include: [] },
  server: { middlewareMode: true, hmr: false },
});
try {
  const { readMap, projection, buildingHeight, example, mapCenter } =
    await vite.ssrLoadModule('/src/presentation/site.ts');
  const { overlaps } = await vite.ssrLoadModule('/src/presentation/district.ts');
  const point = { x: 120, y: 20 };
  const angle = { ...example, trueNorthRad: Math.PI / 2 };
  const from = projection(angle, point);
  const delta = from({ lat: angle.latitude + 0.0001, lon: angle.longitude });
  assert.ok(Math.abs(delta.x - 108.87) < 0.1 && Math.abs(delta.y - 20) < 1e-5);
  const center = mapCenter(angle, point, { x: -45, y: 10 });
  const projected = from({ lat: center.latitude, lon: center.longitude });
  assert.ok(Math.hypot(projected.x + 45, projected.y - 10) < 1e-4);
  const node = (id, lat) => ({ type: 'node', id, lat, lon: example.longitude });
  const way = { id: 1, type: 'way', nodes: [1, 2], tags: { highway: 'track' } };
  const parsed = readMap(
    { elements: [way, node(1, example.latitude), node(2, example.latitude + 0.0001)] },
    example,
    point,
  );
  assert.equal(parsed.length, 1);
  assert.ok(parsed[0].points[1].y > 31);
  assert.throws(() => readMap({ elements: [way] }, example, point));
  assert.equal(buildingHeight({ height: '9.5 m' }), 9.5);
  assert.ok(Math.abs(buildingHeight({ 'building:levels': '4' }) - 12.4) < 0.001);
  const area = new Box2(new Vector2(-1, -1), new Vector2(1, 1));
  const rect = (x, y, w, h) =>
    [
      [x, y],
      [x + w, y],
      [x + w, y + h],
      [x, y + h],
      [x, y],
    ].map(([x, y]) => ({ x, y }));
  assert.ok(overlaps(rect(-7, -8, 14, 16), area));
  assert.ok(overlaps(rect(-2, -0.25, 4, 0.5), area));
  assert.ok(!overlaps(rect(3, 3, 2, 2), area));
} finally {
  await vite.close();
}

const { chromium } = createRequire(import.meta.url)('playwright');
const url = new URL(process.env.BIMBO_VIEWER_URL ?? 'http://127.0.0.1:17914/?doc=studio');
const browser = await chromium.launch({
  channel: process.env.BIMBO_BROWSER_CHANNEL ?? 'chrome',
  args: ['--enable-unsafe-swiftshader'],
});
const page = await browser.newPage({ locale: 'en-US', viewport: { width: 1360, height: 875 }, serviceWorkers: 'block' });
page.setDefaultTimeout(20000);
const errors = [];
const external = [];
let fail = false,
  georef = false,
  siteId,
  stale = false;
const anchor = { latitude: 55.736579, longitude: 37.574759, elevation: 0, trueNorthRad: 0 };
page.on('pageerror', e => errors.push(String(e)));
page.on('console', m => {
  if (/shader error|invalid_operation|too many active webgl/i.test(m.text())) errors.push(m.text());
});
await page.route('**/*', async route => {
  const r = route.request(),
    u = new URL(r.url());
  if (u.origin !== url.origin) {
    external.push(u);
    if (u.hostname !== 'maps.vk.com' || fail) return route.abort();
    return route.fulfill({
      path: root + 'public/presentation/khamovniki.json',
      contentType: 'application/json',
      headers: { 'Access-Control-Allow-Origin': '*' },
    });
  }
  if (!['GET', 'HEAD'].includes(r.method()) && !['/query', '/plan'].some(p => u.pathname.endsWith(p))) {
    errors.push('Write attempted ' + u.pathname);
    return route.abort();
  }
  if (georef && u.pathname.endsWith('/query') && r.postDataJSON()?.types?.includes('Site')) {
    const response = await route.fetch(),
      json = await response.json();
    const site = json.items.find(i => i.type === 'Site');
    siteId = site.id;
    site.world = anchor;
    if (stale) json.revision += 1;
    return route.fulfill({ response, json });
  }
  return route.continue();
});
const btn = name => page.getByRole('button', { name, exact: true });
const click = async name => btn(name).click();
const dialog = page.getByRole('dialog', { name: 'Presentation' });
const active = () => page.evaluate(() => window.bimbo.getActiveTool());
const state = () =>
  page.evaluate(async () => [
    window.bimbo.docId(),
    window.bimbo.revision(),
    window.bimbo.getSelection(),
    await window.bimbo.quantities(),
  ]);
async function rendered() {
  await dialog.locator('canvas').waitFor();
  await page.waitForFunction(() => document.querySelector('.presentation-render canvas')?.width > 300);
}
async function capture() {
  await page.waitForTimeout(460);
  const picture = await page.screenshot({ clip: { x: 150, y: 110, width: 1060, height: 650 } });
  return page.evaluate(async src => {
    const image = new Image();
    image.src = 'data:image/png;base64,' + src;
    await image.decode();
    const ctx = document.createElement('canvas').getContext('2d');
    ctx.drawImage(image, 0, 0, 64, 48);
    const p = ctx.getImageData(0, 0, 64, 48).data;
    const values = Array.from(
      { length: p.length / 4 },
      (_, i) => (p[4 * i] + p[4 * i + 1] + p[4 * i + 2]) / 3,
    );
    return {
      range: Math.max(...values) - Math.min(...values),
      mean: values.reduce((a, b) => a + b) / values.length,
    };
  }, picture.toString('base64'));
}
try {
  await page.goto(url.href);
  await page.waitForFunction(() => window.bimbo?.revision() > 0);
  await click('Edit model');
  await click('Create');
  await click('Wall');
  await page.locator('.plane-cursor').waitFor();
  await page.mouse.click(425, 420);
  await page.mouse.click(710, 489);
  assert.ok(await btn('Finish').isEnabled());
  const initial = await state();
  await click('Visualize');
  await rendered();
  assert.match(await page.locator('.presentation-project').evaluate(el => getComputedStyle(el).backgroundImage), /svg/);
  await page.getByText('Moscow · Example', { exact: true }).waitFor();
  assert.equal(external.length, 0);
  assert.equal(await page.evaluate(() => window.bimbo.canEdit()), false);
  await assert.rejects(
    page.evaluate(() => window.bimbo.undo()),
    /Choose Edit model/,
  );
  await page.keyboard.press('f');
  assert.equal(await btn('Scene').count(), 0);
  assert.ok(await page.locator('.presentation-credit a').isVisible());
  await page.keyboard.press('Escape');
  await btn('Scene').waitFor();
  const day = await capture();
  assert.ok(day.range > 55, JSON.stringify(day));
  await click('Street');
  await click('Sunset');
  await click('Aerial');
  await click('District');
  await click('Perspective');
  await click('Dusk');
  const dusk = await capture();
  assert.ok(dusk.mean < day.mean * 0.87, JSON.stringify({ dusk, day }));
  await click('Scene');
  await click('Graphite');
  await page.getByLabel('Show building services').check();
  await page.getByLabel('Garden & path').uncheck();
  await click('No map');
  await page
    .locator('.presentation-panel input[type=file]')
    .setInputFiles(root + 'public/presentation/khamovniki.json');
  await page.getByText(/Local map ·/).waitFor();
  assert.equal(external.length, 0);
  await click('Load OSM');
  await page.getByText('Map loaded for this view.').waitFor();
  assert.equal(external.length, 1);
  assert.ok(!external[0].href.includes('studio'));
  fail = true;
  await click('Load OSM');
  await page.getByText(/Could not reach Overpass/).waitFor();
  assert.ok(await page.locator('.presentation-credit a').isVisible());
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Delete');
  await click('Back');
  await page.locator('dialog.presentation-view').waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => window.bimbo.canEdit()), true);
  assert.equal(await active(), 'wall');
  assert.ok(await btn('Finish').isEnabled());
  assert.deepEqual(await state(), initial);
  await page.keyboard.press('Control+z');
  assert.ok(await btn('Finish').isDisabled());
  await page.keyboard.press('Escape');
  await click('Done editing');
  georef = true;
  await page.evaluate(() => {
    const map = document.createElement('script');
    map.type = 'application/json';
    map.dataset.bimboOsm = 'site:other';
    document.head.append(map);
    map.textContent = '{"elements":[]}';
  });
  await page.setViewportSize({ width: 375, height: 812 });
  await click('Visualize');
  await rendered();
  await page.getByText('Site coordinates available').waitFor();
  await click('Scene');
  assert.ok(await page.getByText('Site coordinates filled from this project.').isVisible());
  assert.equal(await page.getByLabel('Map origin').inputValue(), 'model');
  assert.equal(await page.getByLabel('Latitude').inputValue(), String(anchor.latitude));
  assert.equal(external.length, 2);
  assert.ok(await dialog.evaluate(el => el.clientWidth >= el.scrollWidth));
  await click('Example');
  await page.getByText('Moscow · Example', { exact: true }).waitFor();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await page.locator('dialog.presentation-view').waitFor({ state: 'detached' });
  assert.deepEqual(await state(), initial);
  assert.ok(siteId);
  await page.evaluate(({ id, lat, lon }) => {
    const map = document.querySelector('[data-bimbo-osm]');
    map.dataset.bimboOsm = id;
    map.textContent = JSON.stringify({
      elements: [
        { type: 'way', id: 1, tags: { highway: 'service' }, geometry: [{ lat, lon }, { lat: lat + 0.0003, lon }] },
      ],
    });
  }, { id: siteId, lat: anchor.latitude, lon: anchor.longitude });
  await click('Visualize');
  await rendered();
  await page.getByText(/^Local map ·/).waitFor();
  await click('Scene');
  assert.equal(await page.getByLabel('Garden & path').isChecked(), false);
  assert.equal(external.length, 2);
  await page.keyboard.press('Escape');
  await click('Back');
  await page.locator('dialog.presentation-view').waitFor({ state: 'detached' });
  assert.deepEqual(await state(), initial);
  stale = true;
  await click('Visualize');
  await dialog.getByText(/Model updated/).waitFor();
  assert.equal(await dialog.locator('canvas').count(), 0);
  await click('Back');
  await page.locator('dialog.presentation-view').waitFor({ state: 'detached' });
  assert.deepEqual(await state(), initial);
  georef = stale = false;
  await page.goto('about:blank');
  await page.goto(url.href + '#visualize=Street,Sunset');
  await rendered();
  for (const name of ['Street', 'Sunset']) assert.equal(await btn(name).getAttribute('aria-pressed'), 'true');
  await click('District');
  await click('Day');
  assert.equal(new URL(page.url()).hash, '#visualize=District,Day');
  assert.equal(external.length, 2);
  await click('Back');
  await page.locator('dialog.presentation-view').waitFor({ state: 'detached' });
  assert.equal(new URL(page.url()).hash, '');
  assert.deepEqual(errors, []);
  console.log('Presentation passed · projection, OSM, day/dusk, error recovery, mobile, isolation & draft', {
    day,
    dusk,
  });
} finally {
  await browser.close();
}
