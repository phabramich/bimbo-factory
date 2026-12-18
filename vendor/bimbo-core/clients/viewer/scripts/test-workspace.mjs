// Read-only smoke test against an already running Northlight Studio viewer.
// Requires Playwright (local or NODE_PATH) and Chrome. No server or fixture writes.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const { chromium } = createRequire(import.meta.url)('playwright');
const url = new URL(process.env.BIMBO_VIEWER_URL || 'http://127.0.0.1:17893/?doc=studio');
if (!url.searchParams.has('doc')) url.searchParams.set('doc', 'studio');
const desktop = { width: 1512, height: 940 };
const browser = await chromium.launch({
  channel: process.env.BIMBO_BROWSER_CHANNEL || 'chrome',
  args: ['--enable-unsafe-swiftshader'],
});

try {
  const page = await browser.newPage({ locale: 'en-US', viewport: desktop, serviceWorkers: 'block' });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  // Prevent a shortcut regression from changing even a temporary document.
  await page.route('**/api/**', route => {
    const method = route.request().method();
    const path = new URL(route.request().url()).pathname;
    if (['GET', 'HEAD', 'OPTIONS'].includes(method) ||
        (method === 'POST' && /\/(query|plan)$/.test(path))) return route.continue();
    errors.push('Unexpected write attempt: ' + method + ' ' + path);
    return route.abort('blockedbyclient');
  });

  const button = name => page.getByRole('button', { name, exact: true });
  const control = name => page.getByLabel(name, { exact: true });
  const canvas = page.locator('.viewport-canvas-host canvas');
  const plan = page.locator('svg:has([data-entity-id])');
  const inspector = page.locator('.inspector-scroll');
  const active = () => page.evaluate(() => window.bimbo.getActiveTool());
  const selection = () => page.evaluate(() => window.bimbo.getSelection());

  async function checkLayout(stage, fullModel = false) {
    const size = await page.evaluate(async () => {
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const root = document.documentElement;
      return {
        width: innerWidth, height: innerHeight,
        contentWidth: Math.max(root.scrollWidth, document.body.scrollWidth),
        contentHeight: Math.max(root.scrollHeight, document.body.scrollHeight),
      };
    });
    const label = stage + ' ' + JSON.stringify(size);
    const islands = await page.locator('.topbar > *').evaluateAll(groups => groups.map(group => {
      const {x, y, right, bottom} = group.getBoundingClientRect();
      return {x, y, right, bottom, overflow: group.scrollWidth - group.clientWidth};
    }));
    assert.equal(islands.length, 3);
    const history = await page.locator('.history').boundingBox();
    if (history && history.y > islands[1].bottom) {
      assert.ok(islands[2].right < history.x, 'Undo buttons overlap actions at ' + label);
    }
    for (const [i, a] of islands.entries()) {
      assert.ok(a.x > 0 && a.y > 0 && a.right < size.width && a.overflow <= 1, 'Toolbar overflow at ' + label);
      for (const b of islands.slice(i + 1)) {
        assert.ok(a.right < b.x || b.right < a.x || a.bottom < b.y || b.bottom < a.y, 'Toolbar overlap at ' + label);
      }
    }
    assert.ok(size.contentWidth <= size.width + 1 && size.contentHeight <= size.height + 1,
      'Document overflows at ' + label);
    if (!fullModel) return;
    assert.equal(await page.locator('.sidebar-left:visible, .sidebar-right:visible').count(), 0,
      'Expected closed panels at ' + label);
    const bounds = await canvas.boundingBox();
    assert.ok(bounds && bounds.x === 0 && bounds.y === 0 && bounds.width === size.width && bounds.height === size.height,
      'Model should fill the workspace at ' + label);
  }

  async function checkDaylight() {
    // Check the actual composite, including WebGL. Reading the canvas drawing
    // buffer directly can return transparent black between animation frames.
    const png = await page.screenshot();
    const lightFraction = await page.evaluate(async encoded => {
      const image = new Image();
      image.src = 'data:image/png;base64,' + encoded;
      await image.decode();
      const sample = document.createElement('canvas').getContext('2d');
      sample.drawImage(image, 0, 0, 96, 64);
      const rgba = sample.getImageData(0, 0, 96, 64).data;
      let light = 0;
      for (let i = 0; i < rgba.length; i += 4) {
        if (0.21 * rgba[i] + 0.72 * rgba[i + 1] + 0.07 * rgba[i + 2] > 185) light++;
      }
      return light / (96 * 64);
    }, png.toString('base64'));
    assert.ok(lightFraction > 0.45, 'Expected a light workspace, bright fraction ' + lightFraction);
  }

  async function showRoom(room) {
    await button('Browse').click();
    await button('Rooms').click();
    const row = page.locator('.sidebar-left .schedule-row').filter({ hasText: room.name });
    await row.waitFor();
    await checkLayout('room schedule');
    await row.click();
    await inspector.filter({ hasText: room.name }).waitFor();
    assert.equal(await selection(), room.id);
    assert.match(await inspector.innerText(), /m²/);
    await checkLayout('room details');
    await button('Close panel').click();
    await inspector.waitFor({ state: 'hidden' });
    // Desktop may allow the schedule and inspector side by side.
    if (await page.locator('.sidebar-left').isVisible()) await button('Close panel').click();
    await checkLayout('panels dismissed', true);
  }

  async function switchViews() {
    await button('Floor plan').click();
    await plan.waitFor();
    await plan.locator('[data-system-id]').first().waitFor({ state: 'attached' });
    await checkLayout('floor plan');
    const before = await plan.boundingBox();
    await button('Browse').click();
    assert.deepEqual(await plan.boundingBox(), before, 'Opening the panel moved the sheet');
    await button('Close panel').click();
    await button('3D model').click();
    await plan.waitFor({ state: 'hidden' });
    await canvas.waitFor();
  }

  await page.goto(url.href);
  await page.waitForFunction(doc => window.bimbo?.docId() === doc &&
    window.bimbo.revision() > 0 && window.bimbo.getActiveStorey(), url.searchParams.get('doc'));
  const before = await page.evaluate(() => window.bimbo.coordination());
  const room = before.rooms.find(r => r.id === 'space:studio');
  const plant = before.rooms.find(r => r.id === 'space:plant');
  assert.ok(room && plant, 'Load examples/coordination.intent.json in the target document first');
  await canvas.waitFor();
  await checkLayout('desktop startup', true);
  await checkDaylight();

  const mainMenu = button('Main menu');
  const menu = page.getByRole('menu', { name: 'Main menu' });
  const entry = name => menu.getByRole('menuitem', {name, exact: true});
  await mainMenu.press('ArrowDown');
  assert.equal(await entry('New project').evaluate(b => b === document.activeElement), true);
  await page.keyboard.press('ArrowDown');
  assert.equal(await entry('Project overview').evaluate(b => b === document.activeElement), true);
  await page.keyboard.press('Escape');
  assert.equal(await mainMenu.evaluate(b => b === document.activeElement), true);
  assert.equal(await mainMenu.getAttribute('aria-expanded'), 'false');
  await mainMenu.click();
  await entry('Find a command…').click();
  await control('Search commands').waitFor();
  await page.keyboard.press('Escape');
  await mainMenu.click();
  await entry('Project overview').click();
  await inspector.waitFor();
  await button('Close panel').click();
  assert.equal(await active(), 'select');

  await page.keyboard.press('Control+k');
  await control('Search commands').fill('Studio frontage');
  await page.keyboard.press('Enter');
  await inspector.getByText('13.2 m', { exact: true }).waitFor();
  await inspector.getByText('3.85 m', { exact: true }).waitFor();
  assert.equal(await selection(), 'wall:south');
  await button('Close panel').click();
  await button('View settings').click();
  await button('Fit model').click();
  await button('Structure view').click();
  assert.equal(await button('Structure view').getAttribute('aria-pressed'), 'true');
  await button('Model view').click();
  await button('Close settings').click();
  const storey = control('Storey');
  await storey.selectOption(room.storeyId);
  assert.equal(await page.evaluate(() => window.bimbo.getActiveStorey().id), room.storeyId);

  await switchViews();
  await showRoom(room);
  await button('Details').click();
  await inspector.waitFor();
  await button('Close panel').click();
  await inspector.waitFor({ state: 'hidden' });

  // Search keystrokes must not trigger tools or delete the selected room.
  const search = control('Search commands');
  await button('Commands').click();
  await search.waitFor();
  assert.ok(await search.evaluate(input => input === document.activeElement));
  const selected = await selection();
  await page.keyboard.type('wrf');
  await page.keyboard.press('Backspace');
  assert.equal(await search.inputValue(), 'wr');
  assert.equal(await active(), 'select');
  assert.equal(await selection(), selected);
  await page.keyboard.press('Escape');
  await search.waitFor({ state: 'hidden' });

  await button("Edit model").click();
  // Register after first use to catch a palette that snapshots only built-in tools.
  await page.evaluate(() => {
    const sdk = window.bimbo;
    const field = document.createElement('input');
    field.setAttribute('aria-label', 'Survey note');
    const status = document.createElement('output');
    sdk.registerTool({
      id: 'survey-probe', label: 'Survey probe',
      renderOptions: host => host.append(field, status),
      async onActivate() {
        status.textContent = 'Waiting for point';
        const point = await sdk.pickPoint(sdk.getActiveStorey().elevation);
        status.textContent = point?.every(Number.isFinite) ? 'Point received' : 'Cancelled';
      },
    });
  });
  await button('Commands').click();
  await search.fill('survey probe');
  await page.keyboard.press('Enter');
  await search.waitFor({ state: 'hidden' });
  assert.equal(await active(), 'survey-probe');
  const options = page.locator('.tool-options-strip');
  await mainMenu.click();
  assert.equal(await menu.getByRole('combobox', { name: 'Language' }).isDisabled(), true);
  // Exercise an actual pointer click on the label of the disabled select.
  const label = await menu.getByText('Language', { exact: true }).boundingBox();
  assert.ok(label);
  await page.mouse.click(label.x + label.width / 2, label.y + label.height / 2);
  await page.keyboard.press('Escape');
  assert.equal(await active(), 'survey-probe');
  await mainMenu.click();
  await page.mouse.click(700, 420);
  await menu.waitFor({state:'hidden'});
  assert.equal(await options.locator('output').innerText(), 'Waiting for point', 'Menu click consumed a pick');
  await options.getByLabel('Survey note').pressSequentially('wrf');
  assert.equal(await active(), 'survey-probe');
  const box = await canvas.boundingBox();
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 60, y + 20, { steps: 6 });
  await page.mouse.up();
  assert.equal(await options.locator('output').innerText(), 'Waiting for point', 'Drag consumed a pick');
  await page.mouse.click(x, y);
  await options.getByText('Point received', { exact: true }).waitFor();
  await button('Select').click();
  await control('Survey note').waitFor({ state: 'hidden' });
  await button('Create').click();
  await button('Survey probe').waitFor();
  await page.keyboard.press('End');
  assert.equal(await button('Survey probe').evaluate(b=>b===document.activeElement),true);
  await page.keyboard.press('Escape');
  await button('Create').click();
  await button('Wall').click();
  assert.equal(await active(), 'wall');
  await options.getByRole('spinbutton', {name:'Height (m)'}).waitFor();
  await options.getByRole('spinbutton', {name:'Plane offset (m)'}).waitFor();
  await canvas.click();
  await page.keyboard.press('Escape');
  assert.equal(await active(), 'select');

  for (const width of [320, 446, 471, 761, 981, 1021, 1121, 1281]) {
    await page.setViewportSize({ width, height: 844 });
    await checkLayout('toolbar breakpoints', true);
    await mainMenu.click();
    const box = await menu.boundingBox();
    assert.ok(box && box.x >= 0 && box.x + box.width <= width && box.y + box.height <= 844);
    await page.keyboard.press('Escape');
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await checkLayout('portrait', true);
  await showRoom(plant);
  await switchViews();
  await button('Commands').click();
  await search.waitFor();
  await checkLayout('portrait command palette');
  await page.keyboard.press('Escape');
  await search.waitFor({ state: 'hidden' });
  await page.setViewportSize(desktop);
  await checkLayout('restored desktop', true);
  assert.equal(await page.evaluate(() => window.bimbo.revision()), before.revision);
  assert.deepEqual(errors, []);
  console.log('Workspace passed: light startup, rooms, plan, custom tool, pointer and keyboard isolation, resizing');
} finally {
  await browser.close();
}
