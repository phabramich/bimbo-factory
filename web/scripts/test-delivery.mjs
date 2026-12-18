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
  // Load a second example from the register. Use a fresh profile to verify English defaults.
  const review = await browser.newPage({ locale: 'de-DE', viewport: { width: 1500, height: 980 } });
  const reviewErrors = [];
  review.on('pageerror', err => reviewErrors.push(err.message));
  await review.goto(origin);
  const language = review.locator('#language');
  assert.equal(await language.inputValue(), 'en');
  assert.equal(await language.locator('option').count(), 6);
  await review.getByRole('button', { name: 'Load Swiss Dwellings' }).click();
  const hash = '#/repos/swiss-dwellings-plumbing/mr/1';
  await review.waitForURL(origin + '/' + hash + '/3d');
  await review.locator('#vp-stage canvas').waitFor();
  await review.getByText('Showing 80 of 4491', { exact: true }).waitFor();
  await review.getByLabel('Search changes').fill('inst:plumbing-p1');
  await review.locator('.change-row').click();
  await review.getByLabel('Change type').selectOption('Opening');
  await review.getByLabel('Search changes').fill('open:plumbing-w-1');
  await review.locator('[data-fly-entity="open:plumbing-w-1"]').click();
  await review.locator('#chk-context').check();
  await review.locator('#btn-place-pin').click();
  await review.getByRole('link', { name: 'Metrics', exact: true }).click();
  await review.getByText('2281.6 m', { exact: true }).waitFor();
  for (const [code, label] of Object.entries({
    de: 'Kennzahlen', fr: 'Indicateurs', es: 'Indicadores', zh: '指标', ru: 'Показатели', en: 'Metrics',
  })) {
    await language.selectOption(code);
    await review.waitForURL(origin + '/?lang=' + code + hash + '/metrics');
    await review.locator('.mr-tabs .active').waitFor();
    assert.equal(await review.locator('.mr-tabs .active').innerText(), label);
    assert.equal(await review.locator('html').getAttribute('lang'), code);
    assert.equal(await review.locator('.page-title').innerText(), '!1 Water supply and drainage');
    assert.match(await review.locator('.mr-actions a').first().getAttribute('href'), new RegExp('lang=' + code));
    if (code === 'fr') {
      await review.goto(origin + '/' + hash + '/metrics');
      assert.equal(await language.inputValue(), 'fr');
    }
  }
  await review.goto(origin + '/' + hash + '/overview');
  await review.locator('#btn-toggle-status').waitFor();
  await review.goto(origin);
  await review.getByRole('button', { name: 'Open demo' }).click();
  await review.waitForURL(origin + '/' + hash + '/3d');
  await review.locator('#vp-stage canvas').waitFor();
  const examples = await (await review.request.get(api + '/repos')).json();
  const demo = examples.find(r => r.slug === 'swiss-dwellings-plumbing');
  assert.equal(demo.commitCount, 2);
  assert.equal(demo.openMrCount, 1);
  assert.deepEqual(reviewErrors, []);
  await review.close();
  console.log('Swiss Dwellings review, repeat seeding, quantities and six interface languages passed.');

  const page = await browser.newPage({ viewport: { width: 1540, height: 1040 } });
  await page.addInitScript(() => {
    if (location.protocol === 'http:') localStorage.setItem('bimbo.factory.language', 'ru');
  });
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

  // The register and the project overview work without WebGL, including a committed floor plan.
  await page.goto(origin);
  const search = page.getByLabel('Поиск объектов');
  await search.fill('нет такого объекта');
  assert.equal(await page.locator('.project-row').count(), 0);
  await search.fill('Речной');
  await page.locator('.project-row .item-title').click();
  const floor = page.getByLabel('Этаж для просмотра');
  await floor.selectOption('storey:2');
  await page.waitForFunction(() => {
    const img = document.querySelector('.floor-preview img');
    return img?.naturalWidth > 0 && decodeURIComponent(img.src).endsWith('/storeys/storey:2/svg');
  });
  const snapshot = (await (await page.request.get(repo)).json()).mainMetrics.headCommit;
  assert((await page.locator('.floor-preview img').getAttribute('src')).includes(snapshot));
  await page.locator('#ov-new-mr').click();
  await page.locator('#mr-src').selectOption('feat/level3-and-mep');
  assert(await page.locator('#m-ok').isDisabled());
  assert.match(await page.locator('#pair-status a').getAttribute('href'), /mr\/1$/);
  await page.locator('#m-cancel').click();

  await page.locator('.forge-nav-item[href$="/branches"]').click();
  await page.locator('#br-btn-new').waitFor();
  assert.equal(await page.locator('tbody a[href*="/mr/"]').count(), 2);
  assert.equal(await page.locator('[data-delete-branch], [data-mr-branch]').count(), 0);
  await page.locator('.forge-nav-item[href$="/jk-rechnoy"]').click();

  // Open the third check explicitly. The automatic selection for this run would be clashes.
  await page.locator('.runs a[aria-label^="!1 Стандарты"]').click();
  await page.locator('[data-select-gate="standards"][aria-expanded="true"]').waitFor();
  await page.locator('[data-p-status="warn"]').click();
  assert.equal(await page.locator('.pipeline-card').count(), 1);
  await page.locator('[data-p-status="fail"]').click();
  await page.locator('[data-select-gate="ai_review"]').click();
  await page.getByText('Расчёт по правилам без языковой модели').waitFor();
  await page.locator('[data-select-gate="clashes"]').click();
  await page.getByText('120 мм', { exact: true }).waitFor();
  await page.locator('.pipeline-header .item-title').click();
  await page.locator('.mr-tabs a[href$="/overview"]').click();
  await page.locator('[data-tf=blocker]').click();
  assert.equal(await page.locator('#ov-threads-list .thread-card').count(), 4);
  await page.locator('#new-note').click();
  assert(await page.locator('#ov-nt-title').evaluate(el => el === document.activeElement));
  await page.locator('.stage-link').filter({ hasText: 'Стандарты' }).click();
  await page.locator('#mr-pipelines-wrap [data-select-gate="standards"][aria-expanded="true"]').waitFor();

  await page.setViewportSize({ width: 360, height: 800 });
  await page.locator('#nav-toggle').click();
  await page.locator('.forge-nav-item[href$="/jk-rechnoy"]').click();
  await page.locator('.runs').waitFor();
  assert(await page.locator('.runs').evaluate(el => el.scrollWidth <= el.clientWidth));
  assert.equal(await page.locator('.runs tbody tr:first-child .result').count(), 5);
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
  await page.locator('.request-row a.item-title[href$="/mr/1"]').click();
  await page.locator('#mr-tools').click();
  assert(await page.locator('#compare-plans').isVisible());
  await page.setViewportSize({ width: 1540, height: 1040 });

  await page.goto('about:blank');
  responses.length = 0;
  await page.goto(`${view}/mr/2/metrics`);
  const rooms = page.locator('details').filter({ hasText: 'Изменения по помещениям' });
  await rooms.waitFor();
  if (!(await rooms.evaluate(el => el.open))) await rooms.locator('summary').click();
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

  // Human pins still separate at the same location. Bot reports stay off the default canvas.
  for (let i=0; i<5; i++) await post('/mrs/1/threads', {
    title: 'Отметка ' + i, body: 'Проверить привязку', anchor: { point: [4.3, 2.5, 7.15] },
  });
  await page.goto(`${view}/mr/1`);
  await page.locator('[data-stab="threads"]').click();
  await page.locator('#chk-context').check();
  await page.waitForFunction(() => {
    const pins = [...document.querySelectorAll('.pin-badge:not([hidden])')].map(el=>el.getBoundingClientRect());
    const stage = document.querySelector('#vp-stage')?.getBoundingClientRect();
    return stage && pins.length === 6 && pins.every((a,i) =>
      a.left >= stage.left && a.right <= stage.right && a.top >= stage.top && a.bottom <= stage.bottom &&
      pins.slice(i+1).every(b => a.right <= b.left || a.left >= b.right || a.top >= b.bottom || a.bottom <= b.top));
  });
  await page.locator('.pin-note summary').click();
  await page.locator('#nt-title').fill('Отметка');
  await page.locator('#nt-body').fill('Проверить привязку');
  await page.locator('#nt-sev').selectOption('warning');
  await page.locator('[data-stab="diff"]').click();
  await page.locator('#chk-pins').uncheck();
  await page.locator('#btn-place-pin').click();
  await page.locator('#vp-stage canvas').click();
  await page.locator('[data-stab="threads"][aria-pressed="true"]').waitFor();
  await page.locator('#nt-clear-pin').click();
  assert(await page.locator('#nt-anchor').isHidden());
  await page.locator('#chk-pins').check();
  await page.locator('.pin-badge').filter({hasText:'№4'}).click();
  await page.locator('.thread-card.selected').filter({hasText:'№4'}).waitFor();
  assert.equal(await page.locator('#nt-title').inputValue(), 'Отметка');
  assert.equal(await page.locator('#nt-body').inputValue(), 'Проверить привязку');
  assert.equal(await page.locator('#nt-sev').inputValue(), 'warning');

  await page.goto(`${view}/mr/2/artifacts`);
  const download = page.waitForEvent('download');
  await page.locator('[data-package]').click();
  const archive = unzipSync(await readFile(await (await download).path()));
  const manifestName = Object.keys(archive).find(n => n.endsWith('-manifest.json'));
  const manifest = JSON.parse(new TextDecoder().decode(archive[manifestName]));
  assert.equal(manifest.evaluationMode, 'mergedResult');
  assert.equal(manifest.overallStatus, 'warn');
  const reportName = Object.keys(archive).find(n => n.endsWith('-norms.json'));
  const report = JSON.parse(new TextDecoder().decode(archive[reportName]));
  assert.equal(report.methodVersion, manifest.normsMethodVersion);
  assert.deepEqual(report.config, manifest.standards.norms.config);
  assert.equal(report.fire.status, 'insufficientData');
  assert(report.fire.uncheckedEgressSpaces > 0);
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
  await page.locator('.view-tools summary').click();
  await page.locator('#chk-clip').check();
  await page.locator('.view-tools summary').click();
  await page.locator('#commit-draft').click();
  const savedMr = page.waitForResponse(r => r.url() === repo + '/branches/commit');
  await page.locator('.commit-dialog #m-ok').click();
  assert.equal((await savedMr).status(), 201);
  await page.locator('#btn-merge:enabled').waitFor();
  assert.equal(await page.locator('#commit-draft').count(), 0);
  await page.route('**/api/v1/assets/*', route => route.fulfill({ status: 404 }));
  await page.reload();
  await status.filter({ hasText: 'габариты у 2' }).waitFor();
  await page.unroute('**/api/v1/assets/*');

  // Change project parameters through Factory and open the real protected
  // workspace from the sidebar. Studio reads the same report via POST /design.
  await page.goto(view + '/standards');
  await page.getByText('Параметры расчёта норм').click();
  await page.locator('#std-lat').fill('54');
  await page.locator('#std-lon').fill('33');
  await page.locator('#std-door').fill('1.1');
  const put = page.waitForResponse(r => r.url() === repo + '/standards' && r.request().method() === 'PUT');
  await page.locator('#btn-save-standards').click();
  assert((await put).ok());
  const mainStudio = new URL(await page.locator('.forge-nav-item[href*="/studio/"]').getAttribute('href'), origin);
  assert.equal(mainStudio.searchParams.get('readonly'), '1');
  const failedReads = [];
  page.on('response', r => {
    if (r.url().includes('/api/v1/docs/') && !r.ok()) failedReads.push([r.status(), r.url()]);
  });
  await page.goto(mainStudio.href);
  await page.locator('.fb-ro').waitFor();
  await page.waitForFunction(async () => window.bimbo?.agent &&
    (await window.bimbo.agent.execute('bimbo_context')).ready && window.bimbo.getActiveStorey());
  if (!(await page.locator('.design-open').isVisible())) {
    await page.getByRole('button', { name: /^(Browse|Обзор)$/ }).first().click();
  }
  await button('Анализ модели').click();
  await button('Нормы').click();
  await page.locator('.bim-design').getByText(/54\.0000°, 33\.0000°/).waitFor();
  assert.equal(await page.locator('.bd-norm-card').count(), 4);
  assert.deepEqual(failedReads, []);

  // A pre-existing working copy must still be committable after a reload.
  const draft = await post('/branches', { name: 'qa/draft' });
  await post('/branches/intent', { branch: draft.name, commit: false,
    intent: { type: 'updateSpace', id: 'space:1_living_sw', name: 'Черновик' } });
  const draftStudio = new URL(mainStudio);
  draftStudio.searchParams.delete('readonly');
  draftStudio.searchParams.set('doc', draft.workspaceDocId);
  draftStudio.searchParams.set('branch', draft.name);
  await page.goto(draftStudio.href);
  await page.locator('.fb-dirty').waitFor();
  const commit = page.waitForResponse(r => r.url() === repo + '/branches/commit');
  await button('Закоммитить').click();
  await page.locator('dialog[open] [type=submit]').click();
  assert((await commit).ok());
  await page.locator('.fb-dirty').waitFor({ state: 'detached' });
  await page.reload();
  await page.locator('.factory-bridge .fb-btn').waitFor();
  assert(await button('Закоммитить').isDisabled());
  const [clean] = await (await page.request.get(repo + '/branches?name=qa%2Fdraft')).json();
  assert.equal(clean.dirty.isDirty, false);
  // A second tab changes the draft after the branches dialog opens.
  const edit = name => post('/branches/intent', { branch: draft.name, commit: false,
    intent: { type: 'updateSpace', id: 'space:1_living_sw', name } });
  await edit('Новая гостиная');
  await page.goto(view + '/branches');
  const saveDraft = page.locator('[data-commit-branch="qa/draft"]');
  await saveDraft.click();
  await edit('Последняя правка');
  const submit = page.locator('.commit-dialog #m-ok');
  const stale = page.waitForResponse(r => r.url() === repo + '/branches/commit');
  await submit.click();
  assert.equal((await stale).status(), 409);
  await page.locator('.commit-dialog [role=alert]').filter({hasText:'Черновик изменился'}).waitFor();
  await page.reload();
  await saveDraft.click();
  const retried = page.waitForResponse(r => r.url() === repo + '/branches/commit');
  await submit.click();
  assert.equal((await retried).status(), 201);
  await saveDraft.waitFor({state:'detached'});
  assert.deepEqual(errors, []);
  console.log('Studio project norms, protected reads, reopened draft commit and MR plans, branch schedules, room review, ZIP, GLB, published versions, replacements and asset fallback passed.');
} finally {
  await browser?.close();
  if (server.exitCode === null) server.kill();
  await stopped;
  await rm(dir, { recursive: true, force: true });
}
