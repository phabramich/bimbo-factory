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
const dir = await mkdtemp(join(tmpdir(), 'bimbo-review-'));
const db = ['--db', join(dir, 'test.db')];
let server, browser, page;
try {
  execFileSync(cli, [...db, 'import', process.argv[2], '--id', 'sample']);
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
  page.setDefaultTimeout(30000);
  page.on('pageerror', (err) => errors.push(err.message));
  await page.goto(url + '/?doc=sample');
  await page.waitForFunction(
    async () =>
      window.bimbo?.agent &&
      (await window.bimbo.agent.execute('bimbo_context')).ready &&
      window.bimbo.getActiveStorey(),
  );
  const button = (name) => page.getByRole('button', { name, exact: true });
  if (!(await page.locator('.design-open').isVisible())) await button('Browse').click();
  await button('Анализ модели').click();
  const panel = page.locator('.bim-design');
  await panel.getByLabel('Этаж А').selectOption('storey:50737');
  await panel.getByLabel('Этаж Б').selectOption('storey:50765');
  await panel.getByLabel('Слой').selectOption('openings');
  const search = panel.getByLabel('Поиск', { exact: true });
  await search.fill('no-such-opening');
  await panel.getByText('По запросу ничего не найдено.').waitFor();
  await search.fill('');
  await panel.getByText('open:50737-281 → open:50765-222').click();
  await panel.getByText(/Δ 20\.66/).waitFor();
  if (process.env.BIMBO_DESIGN_SCREENSHOT)
    await page.screenshot({ path: process.env.BIMBO_DESIGN_SCREENSHOT });
  const bounds = await panel.evaluate((el) => {
    const rect = (selector) => el.querySelector(selector).getBoundingClientRect();
    const map = rect('.bd-map');
    return rect('.bd-legend').bottom <= map.top && map.bottom <= rect('.bd-detail').top;
  });
  assert(bounds, 'Plan legend and selection must leave the drawing unobstructed');
  await button('Весь план').click();
  assert.equal(await panel.locator('.bd-scroll .active, .bd-map .picked').count(), 0);
  await panel.getByText('open:50737-281 → open:50765-222').click();
  await panel.locator('.bd-detail button').first().click();
  await panel.getByText('Возможный вырез', { exact: true }).waitFor();
  await button('Планы').click();
  await panel.getByLabel('Допуск, мм').fill('25');
  await panel.getByLabel('Допуск, мм').blur();
  await panel.getByText('В пределах допуска расхождений нет.').waitFor();
  await button('Сходство этажей').click();
  await panel.locator('tbody tr').first().waitFor();
  await button('Вертикали').click();
  await panel.getByText(/Проверено/).waitFor();
  await button('Ведомости').click();
  await panel.getByLabel('Ведомость').selectOption('spaces');
  await panel.getByText(/956 строк/).waitFor();
  await button('Нормы').click();
  // Debug builds trace the entire 22-storey scene for the first report.
  await panel.locator('.bd-norm-card').first().waitFor({ timeout: 90000 });
  const cards = await panel.locator('.bd-norm-card').allTextContents();
  assert.equal(cards.length, 4);
  assert(!cards.some(text => /undefined|NaN/.test(text)));
  await panel.getByLabel('Статус', { exact: true }).selectOption('fail');
  const statuses = await panel.locator('tbody tr td:nth-child(3)').allTextContents();
  assert(statuses.length > 0 && statuses.every(text => text === 'Нарушение'));
  await button('Далее').click();
  await panel.getByText(/^101–/).waitFor();
  await panel.getByLabel('Статус', { exact: true }).selectOption('warn');
  await panel.getByText('Предупреждение', { exact: true }).first().waitFor();
  await button('Закрыть').click();
  assert.deepEqual(errors, []);
  console.log('Swiss Dwellings overlay, impact, tolerance, rank, stacks, schedules and norms passed');
} catch (error) {
  console.error(await page?.evaluate(() => document.body.innerText.slice(-950)));
  throw error;
} finally {
  await browser?.close();
  if (server?.kill()) await once(server, 'exit');
  await rm(dir, { recursive: true, force: true });
}
