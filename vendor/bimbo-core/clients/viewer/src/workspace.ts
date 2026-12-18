import { language, nextLanguage, t as tx } from './i18n';
import { View } from './coordination';
import { el } from './tools/helpers';
import { icon } from './icons';
import { choice } from './schedules';

export enum Panel {
  Closed = '',
  Browse = 'Browse',
  Details = 'Details',
  Checks = 'Checks',
  Tools = 'Tool settings',
  Agent = 'WebMCP',
  Library = 'My tools',
}

function action(label: string, artwork: string, text = '', className = '') {
  const button = el('button', 'action ' + className);
  button.setAttribute('aria-label', label);
  button.append(icon(artwork));
  if (text) button.append(el('span', '', text));
  else button.title = label;
  return button;
}

function heading(label: string, close: HTMLButtonElement) {
  const header = el('div', 'section-header');
  header.append(el('strong', '', label), close);
  return header;
}

function mainMenu(
  commands: HTMLButtonElement,
  overview: HTMLButtonElement,
  refresh: HTMLButtonElement,
  beforeOpen: () => void,
) {
  const brand = el('button', 'brand');
  brand.title = tx('Main menu');
  brand.setAttribute('aria-label', brand.title);
  brand.setAttribute('aria-haspopup', 'menu');
  const mark = el('img', 'wordmark');
  mark.src = new URL('./brand.svg', import.meta.url).href;
  mark.alt = 'BIMbo';
  mark.draggable = false;
  brand.append(mark, icon('down'));
  const popup = el('div', 'main-menu surface');
  popup.id = 'main-menu';
  popup.setAttribute('role', 'menu');
  popup.setAttribute('aria-label', brand.title);
  brand.setAttribute('aria-controls', popup.id);

  function item(label: string, artwork: string) {
    const row = el('button', 'main-item');
    row.setAttribute('role', 'menuitem');
    row.tabIndex = -1;
    row.append(icon(artwork), el('span', '', tx(label)));
    return row;
  }
  const newDoc = item('New project', 'plus');
  const summary = item('Project overview', 'details');
  const reload = item('Refresh projects', 'refresh');
  const find = item('Find a command…', 'search');
  const shortcut = el('kbd', '', /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘ K' : 'Ctrl K');
  shortcut.setAttribute('aria-hidden', 'true');
  find.append(shortcut);
  const fullscreen = item('Full screen', 'fullscreen');
  fullscreen.hidden = !document.fullscreenEnabled;
  document.addEventListener('fullscreenchange', () => {
    const full = !!document.fullscreenElement;
    fullscreen.replaceChildren(
      icon(full ? 'windowed' : 'fullscreen'),
      el('span', '', tx(full ? 'Exit full screen' : 'Full screen')),
    );
  });
  summary.onclick = () => overview.click();
  reload.onclick = () => refresh.click();
  find.onclick = () => commands.click();

  const languages = el('div', 'menu-languages');
  languages.setAttribute('role', 'group');
  languages.setAttribute('aria-label', tx('Language'));
  languages.append(icon('globe'), el('span', '', tx('Language')));
  const choice = (name: string, code: string) => {
    const option = el('button', '', name);
    option.lang = code;
    option.tabIndex = -1;
    option.setAttribute('role', 'menuitemradio');
    option.setAttribute('aria-checked', String(code === language));
    if (code !== language) option.onclick = nextLanguage;
    languages.append(option);
    return option;
  };
  const ru = choice('Русский', 'ru');
  const en = choice('English', 'en');
  const lang = language === 'ru' ? en : ru;
  popup.append(newDoc, summary, reload, el('hr'), find, fullscreen, el('hr'), languages);

  function close(restore = false) {
    popup.hidden = true;
    brand.setAttribute('aria-expanded', 'false');
    if (restore) brand.focus({ preventScroll: true });
  }
  function items() {
    return Array.from(popup.querySelectorAll<HTMLButtonElement>('button:enabled:not([hidden])'));
  }
  function open(last = false) {
    beforeOpen();
    summary.disabled = !window.bimbo?.docId();
    popup.hidden = false;
    brand.setAttribute('aria-expanded', 'true');
    popup.scrollTop = 0;
    items()
      .at(last ? -1 : 0)
      ?.focus();
  }
  close();
  brand.onclick = () => (popup.hidden ? open() : close());
  brand.onkeydown = (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      open(e.key === 'ArrowUp');
    }
  };
  // Return focus before an action opens a dialog so cancelling takes the user back to the logo.
  popup.addEventListener(
    'click',
    (e) => {
      if (e.target instanceof Element && e.target.closest('button:enabled')) close(true);
    },
    true,
  );
  // Clicking a divider or a group label must not send the next keystroke to the drawing.
  popup.onmousedown = (e) => {
    if (e.target instanceof Element && !e.target.closest('button:enabled')) e.preventDefault();
  };
  popup.onkeydown = (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      close(true);
      return;
    }
    e.stopPropagation();
    if (e.key === 'Tab') return close(true);
    if (e.key === 'Escape') {
      e.preventDefault();
      return close(true);
    }
    if (e.key === 'Enter' || e.key === ' ') return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    const rows = items();
    const current = rows.indexOf(document.activeElement as HTMLButtonElement);
    const step =
      e.key === 'ArrowDown' || e.key === 'ArrowRight'
        ? 1
        : e.key === 'ArrowUp' || e.key === 'ArrowLeft'
          ? -1
          : 0;
    if (step) rows[(current + step + rows.length) % rows.length]?.focus();
    else if (e.key === 'Home') rows[0]?.focus();
    else if (e.key === 'End') rows.at(-1)?.focus();
  };
  popup.addEventListener('focusout', (e) => {
    if (e.relatedTarget instanceof Node && !popup.contains(e.relatedTarget) && e.relatedTarget !== brand)
      close();
  });
  document.addEventListener(
    'pointerdown',
    (e) => {
      if (!popup.hidden && e.target instanceof Node && !popup.contains(e.target) && !brand.contains(e.target))
        close();
    },
    true,
  );
  return { brand, popup, newDoc, lang, fullscreen };
}

export function buildShell(root: HTMLElement) {
  const shell = el('div', 'shell');
  const topbar = el('header', 'topbar');
  const project = el('div', 'project surface');
  const docSelect = el('select');
  docSelect.title = tx('Active document');
  docSelect.setAttribute('aria-label', tx('Active document'));
  const wsDot = el('span', 'ws-dot disconnected');
  const wsLabel = el('span', '', tx('Offline'));
  const revBadge = el('span', 'revision');
  const status = el('button', 'sync');
  status.title = tx('Connection and model information');
  status.setAttribute('aria-label', status.title);
  status.append(wsDot);

  const switcher = el('nav', 'switcher surface');
  switcher.setAttribute('aria-label', tx('Drawing mode'));
  const svgCloseBtn = action(tx('3D model'), 'model', tx('3D model'));
  const svgModalBtn = action(tx('Floor plan'), 'plan', tx('Floor plan'));
  const visualize = action(tx('Visualize'), 'visualize', tx('Visualize'), 'visualize');
  visualize.title = tx('Visualize · Lighting, materials and surroundings');
  visualize.disabled = true;
  const edition = action(tx('Showcase'), 'edition', tx('Showcase'), 'edition');
  edition.disabled = true;
  switcher.append(svgCloseBtn, svgModalBtn, visualize, edition);
  const right = el('div', 'top-actions surface');
  const undo = action(tx('Undo'), 'undo');
  const redo = action(tx('Redo'), 'redo');
  const commands = action(tx('Commands'), 'search');
  commands.title = tx('Find tools and objects (⌘ K or Ctrl K)');
  const review = action(tx('Run checks'), 'issues', '', 'run-checks');
  const leftBtn = action(tx('Browse'), 'browse');
  const rightBtn = action(tx('Details'), 'details');
  const history = el('div', 'history');
  history.append(undo, redo);
  const editMode = action(tx('Edit model'), 'select', tx('Edit model'), 'edit-mode');
  undo.title = tx('Undo (Ctrl / ⌘ Z)');
  redo.title = tx('Redo (Ctrl / ⌘ Shift Z)');
  const agent = action(tx('Agent access'), 'agent', 'WebMCP', 'agent');
  const libraryButton = action(tx('My tools'), 'plugins', '', 'library-button');
  const libraryPanel = el('section', 'library-panel');
  const agentPanel = el('section', 'agent-panel');
  agentPanel.hidden = true;
  project.append(docSelect, status, history);
  right.append(commands, leftBtn, review, rightBtn, libraryButton, agent, editMode);
  for (const control of [svgCloseBtn, svgModalBtn]) control.title = control.getAttribute('aria-label')!;
  topbar.append(project, switcher, right);

  const workspace = el('main', 'workspace');
  const vpWrap = el('div', 'viewport-wrap');
  const viewportHost = el('div', 'viewport-canvas-host');
  const toastEl = el('div', 'viewport-toast');
  toastEl.setAttribute('role', 'status');
  const tools = el('div', 'tool-dock');
  const toolSide = el('section', 'tool-side');
  const toolOptionsEl = el('div', 'tool-options-strip');
  const toolBarEl = el('div', 'tool-bar');
  const toolStatusEl = el('div', 'tool-status');
  toolStatusEl.setAttribute('role', 'status');
  const toolInfo = el('div', 'tool-info');
  const stopTool = el('button', 'stop-tool', tx('Cancel tool'));
  stopTool.title = tx('Return to Select (Esc)');
  const snapLabel = el('label', 'tool-opt-check');
  const snap = el('input');
  snap.type = 'checkbox';
  snapLabel.title = tx('Round coordinates on the work plane to the nearest 100 mm');
  snapLabel.append(snap, tx('Snap 100 mm'));

  const magnetic = el('input');
  magnetic.type = 'checkbox';
  magnetic.checked = true;
  const magnetLabel = el('label', 'tool-opt-check');
  magnetLabel.title = tx('Snap to geometry. Hold Alt to bypass.');
  magnetLabel.append(magnetic, tx('Object snap'));
  const toolContext = el('div', 'tool-context');
  const snapOptions = el('div', 'snap-options');
  snapOptions.append(magnetLabel, snapLabel);
  toolInfo.append(toolStatusEl);
  toolContext.append(toolInfo, toolOptionsEl, snapOptions, stopTool);
  const palette = el('div', 'tool-palette surface');
  tools.append(palette);

  // The drawing never depends on which panels are visible.
  const filters = el('div', 'filters surface');
  const storeySelect = el('select');
  const floor = el('label', 'floor');
  floor.append(icon('storey'), storeySelect);
  const settings = action(tx('View settings'), 'settings', tx('View'));
  const viewLabel = settings.querySelector('span')!;
  const resetView = action(tx('Reset view'), 'reset');
  const viewPopup = el('div', 'view-popup surface');
  const closeView = action(tx('Close settings'), 'close');
  const viewBar = el('div', 'view-bar');
  const phaseSelect = el('select');
  const sections = el('div', 'section-tools');
  const modes = el('div', 'disciplines');
  const modesByView = new Map(
    Object.values(View).map((mode) => {
      const b = el('button', 'mode', tx(mode));
      b.dataset.view = mode;
      b.setAttribute('aria-label', tx(mode) + ' ' + tx('view'));
      modes.append(b);
      return [mode, b];
    }),
  );
  const sectionButton = action(tx('Sections'), 'section', '', 'tool-btn');
  const explode = action(tx('Exploded view'), 'stack', '', 'tool-btn');
  explode.dataset.tip = tx('Exploded view');
  explode.removeAttribute('title');
  explode.disabled = true;
  sectionButton.dataset.tip = tx('Sections');
  sectionButton.removeAttribute('title');
  const createGroup = el('div', 'create-group');
  const currentTool = el('button', 'current-tool');
  const createButton = action(tx('Create'), 'plus', tx('Create'), 'create-button');
  createButton.append(icon('down'));
  createButton.title = tx('Create tools');
  const choices = el('div', 'create-choices surface');
  choices.id = 'create-choices';
  choices.setAttribute('role', 'group');
  choices.setAttribute('aria-label', tx('Create tools'));
  createButton.setAttribute('aria-controls', choices.id);
  createGroup.append(currentTool, createButton, choices);
  palette.setAttribute('role', 'group');
  palette.setAttribute('aria-label', tx('Navigation and measurement'));
  palette.append(toolBarEl, sectionButton, explode);
  tools.append(createGroup);

  const closeChoices = (restoreFocus = false) => {
    choices.hidden = true;
    createButton.setAttribute('aria-expanded', 'false');
    if (restoreFocus) createButton.focus();
  };
  closeChoices();
  createButton.onclick = () => {
    if (!choices.hidden) return closeChoices();
    choices.hidden = false;
    createButton.setAttribute('aria-expanded', 'true');
    choices.querySelector<HTMLButtonElement>('button:enabled')?.focus({ preventScroll: true });
  };
  document.addEventListener(
    'pointerdown',
    (event) => {
      if (choices.hidden || !(event.target instanceof Node) || createGroup.contains(event.target)) return;
      closeChoices();
      // A click that dismisses the menu must not also place a point on the drawing.
      if (viewportHost.contains(event.target)) {
        event.preventDefault();
        event.stopPropagation();
      }
    },
    true,
  );
  createGroup.addEventListener('focusout', (event) => {
    if (event.relatedTarget instanceof Node && !createGroup.contains(event.relatedTarget)) closeChoices();
  });
  createGroup.addEventListener('keydown', (event) => {
    if (choices.hidden) {
      if (event.target === createButton && ['ArrowDown', 'ArrowUp'].includes(event.key)) {
        event.preventDefault();
        createButton.click();
      }
      return;
    }
    if (event.key === 'Delete' || event.key === 'Backspace') {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeChoices(true);
      return;
    }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    const items = Array.from(choices.querySelectorAll<HTMLButtonElement>('button:enabled'));
    const next =
      items.indexOf(document.activeElement as HTMLButtonElement) + (event.key === 'ArrowUp' ? -1 : 1);
    const index =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? items.length - 1
          : (next + items.length) % items.length;
    items[index]?.focus();
  });
  toolSide.append(toolContext, sections);
  const toggleChipsHost = el('div', 'toggle-chips');
  const camera = el('div', 'group-title camera-controls');
  const fitBtn = action(tx('Fit model'), 'fit');
  const closer = action(tx('Zoom in'), 'plus');
  const farther = action(tx('Zoom out'), 'minus');
  camera.append(el('span', '', tx('Camera')), farther, closer, fitBtn);
  const camGroup = el('div', 'segmented');
  const perspBtn = el('button', 'btn is-active', tx('Perspective'));
  const orthoBtn = el('button', 'btn', tx('Orthographic'));
  camGroup.append(perspBtn, orthoBtn);
  const views = el('div', 'segmented');
  const isoBtn = el('button', 'btn', tx('Isometric'));
  const topBtn = el('button', 'btn', tx('Top'));
  const frontBtn = el('button', 'btn', tx('Front'));
  views.append(isoBtn, topBtn, frontBtn);
  const elevations = el('div', 'segmented');
  const bookmarks = el('div', 'view-bookmarks');
  const restore = el('button', 'btn', tx('Restore defaults'));
  restore.onclick = () => resetView.click();
  viewPopup.append(
    heading(tx('View settings'), closeView),
    el('div', 'group-title', tx('Show')),
    modes,
    viewBar,
    phaseSelect,
    toggleChipsHost,

    camera,
    camGroup,
    views,
    elevations,
    bookmarks,
    restore,
  );
  filters.append(floor, settings, resetView);
  const showSettings = (show: boolean) => {
    viewPopup.hidden = !show;
    settings.setAttribute('aria-expanded', String(show));
  };
  settings.onclick = () => showSettings(viewPopup.hidden);
  closeView.onclick = () => {
    showSettings(false);
    settings.focus();
  };
  document.addEventListener('pointerdown', (event) => {
    if (
      event.target instanceof Node &&
      !viewPopup.hidden &&
      !viewPopup.contains(event.target) &&
      !settings.contains(event.target)
    )
      showSettings(false);
  });
  showSettings(false);

  const compass = action(tx('Isometric view'), 'model', '', 'compass');
  compass.title = tx('Return to isometric view');
  compass.replaceChildren();
  const axes = ['x', 'y', 'z'].map((axis) => {
    const line = el('span', 'axis ' + axis);
    const label = el('b', '', axis.toUpperCase());
    line.append(label);
    compass.append(line);
    return { line, label };
  });
  const empty = el('div', 'empty-scene');
  empty.hidden = true;
  const refreshDocsBtn = action(tx('Refresh documents and model'), 'refresh', tx('Refresh'));
  const hudEl = el('div', 'viewport-hud');

  const panel = el('aside', 'panel surface');
  const closePanel = action(tx('Close panel'), 'close');
  const back = action(tx('Back to list'), 'back');
  const panelTitle = heading('', closePanel);
  panelTitle.prepend(back);
  const panelName = panelTitle.querySelector('strong')!;
  const treeSec = el('section', 'sidebar-left');
  const treeHdr = el('div', 'navigation');
  const treeSearchInput = el('input', 'tree-search');
  treeSearchInput.type = 'search';
  treeSearchInput.setAttribute('aria-label', tx('Search list'));
  const treeHost = el('div', 'tree-scroll');
  treeSec.append(treeHdr, treeSearchInput, treeHost);

  const details = el('section', 'sidebar-right');
  const rawToggleBtn = el('button', 'btn', tx('Raw JSON'));
  const inspectorHost = el('div', 'inspector-scroll');
  const quantitiesHost = el('div', 'quantities');
  const more = el('details', 'model-info');
  const syncRow = el('div', 'sync-row');
  syncRow.append(wsLabel, revBadge, refreshDocsBtn);
  more.append(el('summary', '', tx('Model information')), syncRow, hudEl);
  more.append(rawToggleBtn);
  details.append(inspectorHost, quantitiesHost, more);
  const issues = el('section', 'checks');
  const clashHdr = el('div', 'section-header');
  const clashCountBadge = el('span', 'badge-count', '0');
  const issuesTab = el('div', 'tabs check-tabs');
  issuesTab.setAttribute('role', 'group');
  issuesTab.setAttribute('aria-label', tx('Issue type'));
  const checkButtons = [tx('Clashes'), tx('Model checks')].map((text, index) => {
    const button = el('button', 'tab', text);
    button.setAttribute('aria-pressed', String(index === 0));
    issuesTab.append(button);
    return button;
  });
  clashHdr.append(issuesTab, clashCountBadge);
  const clashesHost = el('div', 'clash-list');
  issues.append(clashHdr, clashesHost);
  const footer = el('div', 'panel-footer');
  const checksButton = action(tx('Checks'), 'issues', tx('Checks'));
  const overview = action(tx('Project overview'), 'details', tx('Overview'));
  const room = el('button', 'create-item');
  room.append(icon('plan'), el('span', '', tx('Add room')));
  const planRoom = action(tx('Add room'), 'plan', tx('Room'), 'plan-room');
  planRoom.onclick = () => room.click();
  footer.append(overview, planRoom, checksButton);
  const libraryTabs = el('div', 'segmented library-tabs');
  const myTools = el('button', 'btn', tx('My tools'));
  const permissions = el('button', 'btn', 'WebMCP');
  libraryTabs.setAttribute('role', 'tablist');
  for (const tab of [myTools, permissions]) tab.setAttribute('role', 'tab');
  libraryTabs.append(myTools, permissions);
  panelTitle.insertBefore(libraryTabs, closePanel);
  panel.append(panelTitle, treeSec, details, issues, toolSide, libraryPanel, agentPanel, footer);

  let current = Panel.Closed;
  let previous = Panel.Closed;
  const showPanel = (next: Panel) => {
    if (next !== current) {
      if (current === Panel.Library) libraryPanel.dispatchEvent(new Event('leave'));
      previous = next === Panel.Details ? current : Panel.Closed;
      current = next;
    }
    showSettings(false);
    panel.hidden = current === Panel.Closed;
    const tool = current === Panel.Tools;
    toolSide.hidden = !tool;
    agentPanel.hidden = current !== Panel.Agent;
    agent.setAttribute('aria-expanded', String(!agentPanel.hidden));
    libraryPanel.hidden = current !== Panel.Library;
    libraryTabs.hidden = libraryPanel.hidden && agentPanel.hidden;
    panelName.hidden = !libraryTabs.hidden;
    libraryButton.setAttribute('aria-expanded', String(!libraryPanel.hidden));
    myTools.setAttribute('aria-selected', String(!libraryPanel.hidden));
    permissions.setAttribute('aria-selected', String(!agentPanel.hidden));
    footer.hidden = tool || !libraryTabs.hidden;
    panel.classList.toggle('parameters', tool);
    const heading = tool
      ? toolContext.hidden
        ? tx('Sections')
        : (toolContext.dataset.title ?? '')
      : !libraryTabs.hidden
        ? tx('Tools')
        : tx(current);
    panelName.textContent = heading;
    panel.setAttribute('aria-label', heading);
    sectionButton.setAttribute('aria-expanded', String(tool && toolContext.hidden));
    if (tool) toolSide.scrollTop = 0;
    back.hidden = previous === Panel.Closed;
    treeSec.hidden = current !== Panel.Browse;
    details.hidden = current !== Panel.Details;
    issues.hidden = current !== Panel.Checks;
    leftBtn.setAttribute('aria-pressed', String(current === Panel.Browse));
    rightBtn.setAttribute('aria-pressed', String(current === Panel.Details));
    review.setAttribute('aria-pressed', String(current === Panel.Checks));
    checksButton.setAttribute('aria-pressed', String(current === Panel.Checks));
    if (current === Panel.Checks) clashesHost.dispatchEvent(new Event('panelopen'));
  };
  const toggle = (next: Panel) => showPanel(current === next ? Panel.Closed : next);
  agent.onclick = () => toggle(Panel.Agent);
  libraryButton.onclick = () => toggle(Panel.Library);
  myTools.onclick = () => showPanel(Panel.Library);
  permissions.onclick = () => showPanel(Panel.Agent);
  leftBtn.onclick = () => toggle(Panel.Browse);
  rightBtn.onclick = () => toggle(Panel.Details);
  checksButton.onclick = () => showPanel(Panel.Checks);
  review.onclick = () => toggle(Panel.Checks);
  sectionButton.onclick = () => {
    if (current === Panel.Tools && toolContext.hidden) return showPanel(Panel.Closed);
    showPanel(Panel.Tools);
    sections.scrollIntoView({ block: 'nearest' });
  };
  closePanel.onclick = () => showPanel(Panel.Closed);
  back.onclick = () => showPanel(previous);
  status.onclick = () => {
    showPanel(Panel.Details);
    more.open = true;
    more.scrollIntoView({ block: 'nearest' });
  };
  showPanel(Panel.Closed);

  // A plan takes the place of the model, with the same project and details controls.
  const svgBackdrop = el('div', 'modal-backdrop');
  const svgHeader = el('div', 'modal-header surface');
  const svgStoreySelect = el('select');
  const layers = action(tx('Plan layers'), 'storey', tx('Layers'));
  const svgDrafting = action('Чертёжный вид', 'plan', 'Чертёж');
  svgDrafting.setAttribute('aria-pressed', 'false');
  const planFit = action(tx('Fit plan'), 'fit');
  const scope = el('span', 'plan-scope');
  const svgExport = action(tx('Save SVG'), 'download', tx('Save SVG'));
  const svgSystem = choice(tx('Plan systems'), []);
  const zoomIn = action(tx('Zoom in on plan'), 'plus');
  const zoomOut = action(tx('Zoom out of plan'), 'minus');
  svgHeader.append(svgStoreySelect, scope, layers, svgDrafting, svgSystem, zoomOut, zoomIn, planFit, svgExport);
  const svgBody = el('div', 'modal-body');
  svgBackdrop.append(svgHeader, svgBody);
  const setPlanOpen = (open: boolean) => {
    showSettings(false);
    if (open) closeChoices();
    if (open && current === Panel.Tools) showPanel(Panel.Closed);
    svgBackdrop.classList.toggle('open', open);
    svgModalBtn.setAttribute('aria-pressed', String(open));
    svgCloseBtn.setAttribute('aria-pressed', String(!open));
    for (const control of [tools, filters, compass, viewportHost]) control.inert = open;
  };
  setPlanOpen(false);
  vpWrap.append(viewportHost, empty, filters, viewPopup, compass, tools, svgBackdrop, toastEl);
  workspace.append(vpWrap, panel);
  const app = mainMenu(commands, overview, refreshDocsBtn, () => {
    closeChoices();
    showSettings(false);
  });
  project.prepend(app.brand, app.popup);
  shell.append(topbar, workspace);
  root.replaceChildren(shell);

  return {
    shell,
    panelTitle,
    explode,
    edition,
    visualize,
    editMode,
    history,
    newDoc: app.newDoc,
    fullscreen: app.fullscreen,
    room,
    planRoom,
    undo,
    redo,
    commands,
    showPanel,
    panel: () => current,
    previous: () => previous,
    overview,
    details,
    elevations,
    bookmarks,
    viewPopup,
    showSettings,
    settings,
    filters,
    empty,
    closer,
    farther,
    axes,
    compass,
    viewBar,
    sectionButton,
    sections,
    modesByView,
    magnetic,
    magnetLabel,
    agent,
    libraryPanel,
    libraryButton,
    agentPanel,
    lang: app.lang,
    treeHdr,
    treeSec,
    checkButtons,
    viewLabel,
    resetView,
    svgSystem,
    svgExport,
    svgDrafting,
    zoomIn,
    zoomOut,
    topbar,
    docSelect,
    refreshDocsBtn,
    wsDot,
    wsLabel,
    revBadge,
    status,
    perspBtn,
    orthoBtn,
    fitBtn,
    isoBtn,
    topBtn,
    frontBtn,
    svgModalBtn,
    storeySelect,
    phaseSelect,
    toggleChipsHost,
    treeSearchInput,
    treeHost,
    viewportHost,
    hudEl,
    toastEl,
    toolOptionsEl,
    toolBarEl,
    createGroup,
    createButton,
    currentTool,
    choices,
    closeChoices,
    toolStatusEl,
    snap,
    snapLabel,
    toolContext,
    stopTool,
    inspectorHost,
    rawToggleBtn,
    quantitiesHost,
    clashCountBadge,
    clashesHost,
    svgBackdrop,
    svgStoreySelect,
    layers,
    planFit,
    scope,
    svgCloseBtn,
    svgBody,
    setPlanOpen,
  };
}
