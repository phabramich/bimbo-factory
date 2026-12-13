// Run from a built checkout with Playwright available locally or via NODE_PATH.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { unzipSync } from 'fflate';

const { chromium } = createRequire(import.meta.url)('playwright');
const root = fileURLToPath(new URL('../../', import.meta.url));
const socket = createServer().listen(0, '127.0.0.1');
await once(socket, 'listening');
const addr = `127.0.0.1:${socket.address().port}`;
await new Promise(resolve => socket.close(resolve));

const dir = await mkdtemp(join(tmpdir(), 'bimbo-delivery-'));
const env = { ...process.env };
delete env.FACTORY_LLM_API_KEY;
delete env.OPENAI_API_KEY;
const server = spawn(join(root, 'target/debug/bimbo-factory'),
  ['serve', '--addr', addr, '--seed-demo', '--data-dir', dir],
  { cwd: root, stdio: 'inherit', env });
const stopped = once(server, 'exit');
let browser;
try {
  const origin = `http://${addr}`;
  const api = `${origin}/factory/api/v1`;
  const repo = `${api}/repos/jk-rechnoy`;
  const view = `${origin}/#/repos/jk-rechnoy`;
  for (let i = 0; i < 450; i++) {
    if (server.exitCode !== null) throw Error('Factory exited during startup');
    if (await fetch(repo).then(r => r.ok, () => false)) break;
    await sleep(100);
  }
  browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] });
  const page = await browser.newPage({ viewport: { width: 1540, height: 1040 } });
  page.setDefaultTimeout(45000);
  const responses = [];
  const errors = [];
  page.on('pageerror', err => errors.push(err.message));
  page.on('response', r => responses.push(r.url()));
  const post = async (path, data) => {
    const response = await page.request.post(repo + path, { data });
    assert(response.ok(), await response.text());
    return response.json();
  };

  await page.goto(`${view}/mr/2`);
  const rooms = page.locator('details').filter({ hasText: 'Изменения по помещениям' });
  await rooms.waitFor();
  assert.equal(await rooms.locator('tbody tr').count(), 6);
  assert(!responses.some(url => /diffViewport|render-plan|GLTFLoader/.test(url)));
  const button = name => page.getByRole('button',{name,exact:true});
  await button('Сравнить планы MR').click();
  const panel = page.locator('.bim-design');
  await panel.getByLabel('Слой').selectOption('spaces');
  await panel.locator('.bd-scroll button').first().click();
  await panel.locator('.bd-detail strong').waitFor();
  await panel.getByRole('button',{name:'Закрыть'}).click();
  await button('Анализ модели').click();
  await panel.getByLabel('Б',{exact:true}).selectOption({index:1});
  await panel.getByRole('button',{name:'Ведомости'}).click();
  await panel.getByLabel('Ведомость').selectOption('materials');
  await panel.locator('tbody tr').first().waitFor();
  await panel.getByRole('button',{name:'Закрыть'}).click();
  await rooms.locator('a').first().click();
  await page.locator('#vp-stage canvas').waitFor();
  assert(responses.some(url => url.includes('expectedBaseCommit=')));

  await page.goto(`${view}/mr/2/artifacts`);
  const download = page.waitForEvent('download');
  await page.locator('[data-package]').click();
  const archive = unzipSync(await readFile(await (await download).path()));
  const manifestName = Object.keys(archive).find(n => n.endsWith('-manifest.json'));
  const manifest = JSON.parse(new TextDecoder().decode(archive[manifestName]));
  assert.equal(manifest.evaluationMode, 'mergedResult');
  assert.equal(manifest.overallStatus, 'pass');
  assert.equal(Object.keys(archive).length, manifest.files.length + 1);
  assert(manifest.files.some(f => f.kind === 'roomsCsv'));
  assert(manifest.files.some(f => f.kind === 'scheduleCsv'));
  for (const file of manifest.files) {
    const bytes = archive[file.filename];
    assert.equal(bytes.length, file.sizeBytes);
    assert.equal(createHash('sha256').update(bytes).digest('hex'), file.sha256);
  }

  const assets = await (await page.request.get(`${api}/assets`)).json();
  const ahu = assets.find(a => a.name === 'pvu-800-ahu.glb');
  await page.goto(`${origin}/#/library/assets`);
  await page.locator(`[data-create-fam="${ahu.sha256}"]`).click();
  await page.waitForFunction(() => document.querySelector('#cf-measure')?.innerText.includes('измерены'));
  const dims = await page.locator('[data-dimension]').evaluateAll(fields => fields.map(f => f.valueAsNumber));
  assert.deepEqual(dims, [1.2, 0.73, 0.74, -0.6, -0.38, 0]);
  await page.locator('#cf-slug').fill('qa-unit');
  await page.locator('#cf-name').fill('qa-unit');
  await page.locator('#cf-cat').selectOption('hvacEquipment');
  const saved = page.waitForResponse(r => r.request().method() === 'POST' && r.url().endsWith('/library/families'));
  await page.locator('#cf-ok').click();
  const family = await (await saved).json();
  const branch = 'qa/placements';
  await post('/branches', { name: branch, fromRef: 'main' });
  for (const [x, rotationDeg] of [[4, 0], [8, 90]]) {
    await post('/branches/instantiate-family', {
      branch, familyId: family.id, storeyId: 'storey:1', position: [x, -4, 0], rotationDeg, commit: true,
    });
  }
  await page.goto(`${view}/library`);
  const unit=page.locator('.family-card').filter({hasText:'qa-unit'});
  await unit.locator('[data-versions]').click();
  await page.getByLabel('Новая версия').fill('1.1.0');
  await button('Опубликовать версию').click();
  await unit.locator('[data-versions]').filter({hasText:'1.1.0'}).click();
  await button('Выбрать версию').click();
  await unit.locator('[data-versions]').filter({hasText:'архив'}).click();
  await button('Выбрать версию').click();
  await unit.locator('[data-update-family]').click();
  await page.locator('[data-branch]').selectOption(branch);
  await page.getByText('Затронуто 2 экз.',{exact:false}).waitFor();
  const applied=page.waitForResponse(r=>r.url().endsWith('/update-family')&&r.request().postDataJSON().applyToken);
  await page.locator('[data-apply]').click();
  assert.ok((await (await applied).json()).appliedRevision);
  const mr = await post('/mrs', { sourceBranch: branch, targetBranch: 'main', title: 'Проверка ПВУ' });
  responses.length = 0;
  await page.goto(`${view}/mr/${mr.mr.number}/3d`);
  const status = page.locator('[data-assets]');
  await status.filter({ hasText: 'ресурсы · 1' }).waitFor();
  assert.equal(responses.filter(url => url.endsWith('/api/v1/assets/' + ahu.sha256)).length, 1);
  await page.locator('[data-vmode=head]').click();
  await page.locator('#chk-clip').check();
  await page.route('**/api/v1/assets/*', route => route.fulfill({ status: 404 }));
  await page.reload();
  await status.filter({ hasText: 'габариты у 2' }).waitFor();
  assert.deepEqual(errors, []);
  console.log('MR plans, branch schedules, room review, ZIP, GLB, published versions, replacements and asset fallback passed.');
} finally {
  await browser?.close();
  if (server.exitCode === null) server.kill();
  await stopped;
  await rm(dir, { recursive: true, force: true });
}
