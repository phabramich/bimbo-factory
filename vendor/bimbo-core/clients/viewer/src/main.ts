import {connectAgent} from './webmcp';
import { createPlugins } from './plugins';
import {sections} from './sections';
import {language,t as tx} from './i18n';
import './style.css';
import { savedViews } from './views';
import { properties } from './properties';
import { button, draft } from './forms';
import { projectSetup, addRoom } from './project';
import { planTools } from './plan';
import { describePorts, finishEnd } from './ports';
import { el } from './tools/helpers';
import { buildShell, Panel } from './workspace';
import { commandMenu, type Action } from './actions';
import { icon } from './icons';
import { area, describe, planImage, storeyIndex } from './edition/levels';
import { Schedules, Tab, download } from './schedules';
import { View, Display, Context, emptyReport, members, objectFacts, useColor, visibility, words } from './coordination';
import { layout, type Layout } from './edition/layout';
import {
  BimboWsClient,
  HttpStatusError,
  RevisionChanged,
  fetchRenderPlanBinary,
  fetchRenderPlanDiffBinary,
  getClashes,
  getChecks,
  getCoordination,
  type Diagnostic,
  getQuantities,
  getRenderPlan,
  presentationCatalog,
  getStoreySvg,
  getSummary,
  inspectEntity,
  listDocs, createDocument,
  queryAllCompactEntities,
  queryPhases,
  type ClashReport,
  type CompactEntity,
  type DocumentSummary,
  type DocumentSummaryView,
  type InspectResult,
  type PhaseEntity,
  type QuantityReport,
  type RenderPlan,
  type RenderPlanOptions,
  type StoreyOverview,
  type WsConnectionStatus,
} from './api';
import { BimViewport, type CameraMode } from './viewport';
import { createBimboSdk, commitIntent, isReviewTool, type BimboSdkHandle } from './sdk';
import { registerBaseTools } from './tools';
import { canMove } from './tools/move';
import { PUSHPULL_TYPES } from './tools/pushpull';

interface AppState {
  docs: DocumentSummary[];
  docId: string | null;
  revision: number;
  summary: DocumentSummaryView | null;
  phases: PhaseEntity[];
  entities: CompactEntity[];
  clashes: ClashReport[];
  quantities: QuantityReport | null;
  selectedEntityId: string | null;
  inspected: InspectResult | null;
  showRawJson: boolean;
  storeyFilter: string;
  phaseFilter: string;
  showSpaces: boolean;
  showGrid: boolean;
  includeRebar: boolean;
  showClashes: boolean;
  showEdges: boolean;
  diagnostics: Diagnostic[] | null;
  collapsedIds: Set<string>;
  wsStatus: WsConnectionStatus;
}

const state: AppState = {
  docs: [],
  docId: null,
  revision: 0,
  summary: null,
  phases: [],
  entities: [],
  clashes: [],
  quantities: null,
  selectedEntityId: null,
  inspected: null,
  showRawJson: false,
  storeyFilter: '',
  phaseFilter: '',
  showSpaces: false,
  showGrid: true,
  includeRebar: false,
  showClashes: false,
  showEdges: true,
  diagnostics: null,
  collapsedIds: new Set<string>(),
  wsStatus: 'disconnected',
};

function collectAllStoreys(summary: DocumentSummaryView | null): StoreyOverview[] {
  if (!summary) return [];
  const seen = new Map<string, StoreyOverview>();
  for (const bldg of summary.buildings) {
    for (const s of bldg.storeys) {
      seen.set(s.id, s);
    }
    for (const sec of bldg.sections) {
      for (const s of sec.storeys) {
        seen.set(s.id, s);
      }
    }
  }
  return Array.from(seen.values()).sort((a, b) => a.elevation - b.elevation);
}

function formatNum(n: number, decimals = 2): string {
  return Number.isFinite(n) ? n.toFixed(decimals) : '—';
}

function formatPoint(pt: [number, number, number]): string {
  return `[${pt[0].toFixed(2)}, ${pt[1].toFixed(2)}, ${pt[2].toFixed(2)}]`;
}

function bootstrap(): void {
  const root = document.getElementById('app');
  if (!root) return;
  const ui = buildShell(root);

  let toastTimer: number | null = null;
  let refreshTimer: number | null = null;
  let refreshInFlight: Promise<void> | null = null;
  let requestedRevision = 0;
  let wsKnownRevision = 0;
  let generation = 0;
  let syncSeq = 0;
  let refreshQueued = false;
  let activeRenderRevision: number | null = null;
  let activeRenderOptionsKey: string | null = null;
  let hydratePromise: Promise<void> = Promise.resolve();
  let clashesLoadedRevision: number | null = null;
  let clashSeq = 0;

  let updateFactoryBridge = () => {};

  const factoryParams = new URLSearchParams(location.search);
  const fRepo = factoryParams.get('repo');
  const fBranch = factoryParams.get('branch');
  const fMr = factoryParams.get('mr');
  const fReadonly = factoryParams.get('readonly') === '1';

  let draftingMode = false;
  let editing = false;
  let editingSelection: string | null = null;
  let local = { revision: -1, undo: 0, redo: 0 };
  const visibleTool = (tool: { id: string }) => editing || isReviewTool(tool.id);
  let sdkHandle: BimboSdkHandle | null = null;

  const loadRenderPlanFast = async (
    docId: string,
    opts: RenderPlanOptions,
  ): Promise<RenderPlan> => {
    try {
      return await fetchRenderPlanBinary(docId, opts);
    } catch (err) {
      if (err instanceof HttpStatusError && err.status === 404) {
        return await getRenderPlan(docId, opts);
      }
      throw err;
    }
  };

  const showToast = (message: string) => {
    ui.toastEl.textContent = message;
    ui.toastEl.classList.add('visible');
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      ui.toastEl.classList.remove('visible');
    }, 5000);
  };

  const updateHud = () => {
    requestAnimationFrame(writeHud);
  };
  const writeHud = () => {
    if (!state.docId) {
      ui.hudEl.textContent = 'Z-UP · ' + tx('No document selected');
      return;
    }
    const sceneStats = viewport.getSceneStats();
    const meshes = sceneStats.meshes;
    const insts = sceneStats.instances;
    const lines = sceneStats.lines;
    const drawCalls = sceneStats.drawCalls;
    const sel = state.selectedEntityId ? ` · ${state.selectedEntityId}` : '';
    ui.hudEl.textContent = `Z-UP · ${meshes} ${tx('meshes')} · ${insts} ${tx('inst')} · ${lines} ${tx('axes')} · ${drawCalls} ${tx('calls')}${sel}`;
  };

  const viewport = new BimViewport(ui.viewportHost, {
    beforeAuthoring: () => assemble(),
    onSelectEntity: (entityId) => {
      if(sdkHandle?.sdk.getActiveTool()==='select')void selectEntity(entityId);
    },
  });
  const names = new Map<string, string>();
  const name = (id: string) => names.get(id) ?? id;
  const schedules = new Schedules({
    update: () => updateView(),
    name, search: ui.treeSearchInput,
    hasGeometry: id => viewport.hasGeometry(id),
    focus: ids => viewport.focusEntities(ids),
    select: id => void selectEntity(id),
  });
  ui.viewBar.append(schedules.context);
  ui.treeHdr.append(schedules.tabs);
  async function design(entity?: string) {
    const doc=state.docId,rev=state.revision;
    if (!doc) return;
    const {openDesign}=await import('./design');
    openDesign({title:doc, revision:rev, entity, initialLevel:state.storeyFilter, phase:state.phaseFilter,
      request:async query=>{
        const result=await fetch('/api/v1/docs/'+encodeURIComponent(doc)+'/design',{
          method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(query)
        });
        if(!result.ok)throw Error((await result.json()).message??'Снимок недоступен');
        return result.json();
      },
      select:async id=>{
        if(state.docId!==doc||state.revision!==rev)return;
        if(state.storeyFilter&&!viewport.hasGeometry(id)){
          state.storeyFilter='';ui.storeySelect.value='';
          await refreshActiveDocument();
        }
        await selectEntity(id);
        if(viewport.hasGeometry(id))viewport.focusEntities([id]);
      }
    });
  }
  const analysis=button('Анализ модели',()=>void design());
  analysis.classList.add('btn','design-open');
  ui.treeHdr.after(analysis);
  ui.clashesHost.before(button('Планы, вертикали и ведомости',()=>void design()));
  ui.treeSec.insertBefore(schedules.controls, ui.treeHost);
  const cuts = sections(ui.sections,ui.sectionButton,viewport,() => updateView());
  for(const [mode,button] of ui.modesByView) button.onclick=()=>{
    schedules.view.value=mode;
    schedules.view.dispatchEvent(new Event('change'));
  };
  ui.compass.onclick = () => viewport.setViewPreset('iso');
  ui.closer.onclick = () => viewport.zoomBy(1.25);
  ui.farther.onclick = () => viewport.zoomBy(0.8);
  let compassKey = '';
  const updateCompass = () => {
    const axes = Object.values(viewport.viewAxes());
    const key = axes.join();
    if (key === compassKey) return;
    compassKey = key;
    for (const [i, [x, y]] of axes.entries()) {
      const { line, label } = ui.axes[i]!;
      const angle = Math.atan2(y, x);
      const length = Math.hypot(x, y) * 28;
      line.hidden = length < 7;
      line.style.width = length + 'px';
      line.style.transform = 'rotate(' + angle + 'rad)';
      label.style.transform = 'rotate(' + -angle + 'rad)';
    }
  };
  viewport.onCameraChange = updateCompass;
  updateCompass();

  const renderToggleChips = () => {
    const defs: Array<{
      label: string;
      get: () => boolean;
      set: (v: boolean) => void;
      needsPlanReload: boolean;
    }> = [
      {
        label: tx('Spaces'),
        get: () => state.showSpaces || schedules.mode === View.Rooms,
        set: (v) => {
          state.showSpaces = v;
          if ((!v && schedules.mode === View.Rooms) || (v && [View.Structure, View.Services].includes(schedules.mode))) {
            schedules.view.value = View.Model;
          }
        },
        needsPlanReload: false,
      },
      {
        label: tx('Grid'),
        get: () => state.showGrid,
        set: (v) => {
          state.showGrid = v;
          viewport.setShowGrid(v);
        },
        needsPlanReload: false,
      },
      {
        label: tx('Rebar'),
        get: () => state.includeRebar,
        set: (v) => {
          state.includeRebar = v;
        },
        needsPlanReload: true,
      },
      {
        label: tx('Clashes'),
        get: () => state.showClashes,
        set: (v) => {
          state.showClashes = v;
          viewport.setShowClashes(v);
          if (v) void loadClashes();
        },
        needsPlanReload: false,
      },
      {
        label: tx('Edges'),
        get: () => state.showEdges,
        set: (v) => {
          state.showEdges = v;
          viewport.setShowEdges(v);
        },
        needsPlanReload: false,
      },
    ];

    ui.toggleChipsHost.replaceChildren();
    for (const def of defs) {
      const lbl = el(
        'label',
        `chip-toggle${def.get() ? ' checked' : ''}`,
        def.label,
      );
      const cb = el('input');
      cb.type = 'checkbox';
      cb.checked = def.get();
      cb.addEventListener('change', () => {
        def.set(cb.checked);
        lbl.classList.toggle('checked', cb.checked);
        if (def.needsPlanReload) {
          void refreshActiveDocument();
        } else updateView();
      });
      lbl.prepend(cb);
      ui.toggleChipsHost.append(lbl);
    }
  };

  const renderDocSelect = () => {
    ui.docSelect.replaceChildren();
    ui.empty.hidden = state.docs.length > 0;
    if (!state.docs.length) emptyWorkspace(false);
    if (state.docs.length === 0) {
      const opt = el('option', undefined, tx('(no documents)'));
      opt.value = '';
      ui.docSelect.append(opt);
      ui.docSelect.disabled = true;
      return;
    }
    ui.docSelect.disabled = false;
    const counts = new Map<string, number>();
    for (const doc of state.docs) counts.set(doc.name, (counts.get(doc.name) ?? 0) + 1);
    for (const doc of state.docs) {
      const opt = el('option', '', counts.get(doc.name)! > 1 ? doc.name + ' (' + doc.id + ')' : doc.name);
      opt.value = doc.id;
      if (doc.id === state.docId) opt.selected = true;
      ui.docSelect.append(opt);
    }
  };

  const renderStoreyAndPhaseFilters = () => {
    const storeys = collectAllStoreys(state.summary);
    ui.storeySelect.replaceChildren();
    const allOpt = el('option', undefined, tx('All storeys'));
    allOpt.value = '';
    ui.storeySelect.append(allOpt);
    for (const st of storeys) {
      const opt = el(
        'option',
        undefined,
        st.name + ' · ' + formatNum(st.elevation) + tx(' m'),
      );
      opt.value = st.id;
      if (st.id === state.storeyFilter) opt.selected = true;
      ui.storeySelect.append(opt);
    }
    if (state.storeyFilter && !storeys.some((s) => s.id === state.storeyFilter)) {
      state.storeyFilter = '';
      ui.storeySelect.value = '';
    }

    ui.phaseSelect.hidden = state.phases.length === 0;
    ui.phaseSelect.replaceChildren();
    const allPhase = el('option', undefined, tx('All phases'));
    allPhase.value = '';
    ui.phaseSelect.append(allPhase);
    for (const ph of state.phases) {
      const opt = el('option', undefined, `${ph.order}. ${ph.name}`);
      opt.value = ph.id;
      if (ph.id === state.phaseFilter) opt.selected = true;
      ui.phaseSelect.append(opt);
    }
    if (state.phaseFilter && !state.phases.some((p) => p.id === state.phaseFilter)) {
      state.phaseFilter = '';
      ui.phaseSelect.value = '';
    }
  };

  const renderTree = () => {
    ui.treeHost.replaceChildren();
    schedules.render(ui.treeHost, state.storeyFilter, state.selectedEntityId);
    if (schedules.tab !== Tab.Tree) return;
    if (state.entities.length === 0) {
      ui.treeHost.append(el('div', 'empty-hint', tx('No entities in document.')));
      return;
    }

    const q = ui.treeSearchInput.value.trim().toLowerCase();
    if (q.length > 0) {
      const matches = state.entities.filter(
        (e) =>
          e.name.toLowerCase().includes(q) ||
          e.id.toLowerCase().includes(q) ||
          e.type.toLowerCase().includes(q),
      );
      if (matches.length === 0) {
        ui.treeHost.append(el('div', 'empty-hint', tx('No matching entities.')));
        return;
      }
      for (const item of matches.slice(0, 300)) {
        ui.treeHost.append(createTreeRow(item, 0, false));
      }
      return;
    }

    const byId = new Map<string, CompactEntity>();
    const childrenMap = new Map<string, CompactEntity[]>();
    const roots: CompactEntity[] = [];

    for (const item of state.entities) {
      byId.set(item.id, item);
    }
    for (const item of state.entities) {
      if (item.parent && byId.has(item.parent)) {
        const arr = childrenMap.get(item.parent) ?? [];
        arr.push(item);
        childrenMap.set(item.parent, arr);
      } else {
        roots.push(item);
      }
    }

    const sortItems = (arr: CompactEntity[]) =>
      arr.sort(
        (a, b) =>
          a.type.localeCompare(b.type) ||
          a.name.localeCompare(b.name) ||
          a.id.localeCompare(b.id),
      );

    sortItems(roots);
    for (const arr of childrenMap.values()) sortItems(arr);

    const frag = document.createDocumentFragment();
    const visit = (item: CompactEntity, depth: number) => {
      const kids = childrenMap.get(item.id) ?? [];
      const hasKids = kids.length > 0;
      const isCollapsed = state.collapsedIds.has(item.id);
      frag.append(createTreeRow(item, depth, hasKids, isCollapsed));
      if (hasKids && !isCollapsed) {
        for (const kid of kids) {
          visit(kid, depth + 1);
        }
      }
    };
    for (const rootItem of roots) {
      visit(rootItem, 0);
    }
    ui.treeHost.append(frag);
  };

  const createTreeRow = (
    item: CompactEntity,
    depth: number,
    hasKids: boolean,
    isCollapsed = false,
  ): HTMLElement => {
    const row = el(
      'div',
      `tree-node-row${item.id === state.selectedEntityId ? ' selected' : ''}`,
    );
    row.style.paddingLeft = `${6 + depth * 14}px`;

    const twist = el(
      'span',
      'tree-twist',
      hasKids ? (isCollapsed ? '▶' : '▼') : '·',
    );
    if (hasKids) {
      twist.addEventListener('click', (ev) => {
        ev.stopPropagation();
        if (state.collapsedIds.has(item.id)) {
          state.collapsedIds.delete(item.id);
        } else {
          state.collapsedIds.add(item.id);
        }
        renderTree();
      });
    }

    const typeSpan = el('span', 'tree-type', words(item.type));
    const nameSpan = el('span', 'tree-name', item.name || item.id);
    nameSpan.title = `${item.type} · ${item.name} (${item.id})`;

    row.append(twist, typeSpan, nameSpan);
    row.addEventListener('click', () => {
      void selectEntity(item.id);
    });
    row.addEventListener('dblclick', () => {
      viewport.focusEntity(item.id);
    });
    return row;
  };

  const renderInspector = () => {
    ui.inspectorHost.replaceChildren();
    ui.panelTitle.querySelector('.floor-step')?.remove();
    ui.details.classList.toggle('context-card', !!state.selectedEntityId);
    ui.rawToggleBtn.hidden = !state.inspected;
    ui.quantitiesHost.hidden = !!state.selectedEntityId;
    ui.rawToggleBtn.classList.toggle('is-active', state.showRawJson);

    if (!state.selectedEntityId) {
      const { rooms, systems } = schedules.report;
      const title = el('div', 'project-title', state.summary?.name || tx('No document'));
      ui.inspectorHost.append(title);
      if (state.summary) {
        const counts = [state.summary.buildings.length, collectAllStoreys(state.summary).length, rooms.length]
          .map((n, i) => language==='ru' ? ['Зданий','Этажей','Помещений'][i]+' '+n : n + ' ' + ['building', 'storey', 'room'][i] + (n === 1 ? '' : 's'));
        const open = systems.reduce((total, s) => total + s.openEndIds.length, 0);
        ui.inspectorHost.append(el('div', 'summary-line', counts.join(' · ')));
        const programs = new Map<string, number>();
        for (const room of rooms) {
          programs.set(room.function, (programs.get(room.function) ?? 0) + room.areaM2);
        }
        const total = rooms.reduce((sum, r) => sum + r.areaM2, 0);
        if (total) ui.inspectorHost.append(el('div', 'group-title', tx('Project area by use')));
        for (const [use, area] of [...programs].sort((a,b) => b[1]-a[1])) {
          const line = el('div', 'program');
          const bar = el('span');
          bar.style.backgroundColor = useColor(use);
          bar.style.width = (100 * area / total) + '%';
          line.append(el('span', '', words(use)), el('span', 'measure', area.toFixed(2) + tx(' m²')), bar);
          ui.inspectorHost.append(line);
        }
        if (systems.length) ui.inspectorHost.append(el('div', 'group-title', tx('Engineering')),
          el('div', 'summary-line', systems.length + tx(' systems · ') + open + tx(' open ends')));
      }
      return;
    }

    if (!state.inspected) {
      ui.inspectorHost.append(
        el('div', 'empty-hint', tx('Loading details…')),
      );
      return;
    }

    const { entity, aabb, parent, children, typeEntity, instanceIds } =
      state.inspected;

    const header = el('div', 'entity-header');
    const badgeRow = el('div', 'entity-badge-row');
    const floorId = storeyIndex(state.entities);
    const planOpen = ui.svgBackdrop.classList.contains('open');
    const levels = collectAllStoreys(state.summary);
    const zoneRooms =
      entity.type === 'Zone'
        ? schedules.report.rooms.filter((r) => r.zones.some((z) => z.id === entity.id))
        : [];
    const floor =
      floorId(entity.id) ??
      zoneRooms.find((r) => r.storeyId === state.storeyFilter)?.storeyId ??
      zoneRooms[0]?.storeyId;
    const level = levels.find((s) => s.id === floor);
    const focusBtn = el('button', 'btn', tx('Focus'));
    focusBtn.addEventListener('click', () => {
      if (ui.svgBackdrop.classList.contains('open')) {
        if (!sheet.focus(entity.id)) showToast(tx('Object is outside this plan or on a hidden layer.'));
        return;
      }
      const system = schedules.report.systems.find((s) => s.id === entity.id);
      viewport.focusEntities(system ? members(system) : [entity.id]);
    });
    const typeLabel = entity.type === 'Space' ? tx('Room') : words(entity.type).replace('Mep ', 'MEP ');
    badgeRow.append(el('span', 'type-pill', typeLabel), focusBtn);
    if (floor && !['Storey', 'Roof', 'Zone'].includes(entity.type)) {
      const locate = el('button', 'btn', planOpen ? tx('See in 3D') : tx('On plan'));
      locate.onclick = async () => {
        if (planOpen) {
          ui.setPlanOpen(false);
          if (state.storeyFilter && state.storeyFilter !== floor) {
            state.storeyFilter = floor;
            await refreshActiveDocument();
          }
          if (entity.type === 'Space') schedules.open(Tab.Rooms);
          else if (!viewport.selectable(entity.id)) {
            schedules.reset();
            updateView();
          }
          viewport.focusEntity(entity.id);
        } else {
          await openSvgModal(floor);
          if (state.selectedEntityId === entity.id) sheet.focus(entity.id);
        }
        renderInspector();
      };
      badgeRow.append(locate);
    }
    const floorOverview = entity.type === 'Storey' || entity.type === 'Zone';
    const contents =
      level && floorOverview ? describe(level, zoneRooms.length ? zoneRooms : schedules.report.rooms) : null;
    const title =
      entity.type === 'Storey' && contents?.count && contents.title !== tx('Storey')
        ? contents.title
        : entity.name || typeLabel;
    const compact = !!contents?.count && entity.type === 'Storey' && !editing;
    const [label, ...variants] = compact ? title.split(' · ') : [title];
    const heading = el('div', 'entity-title', label);
    if (variants.length) heading.append(el('span', 'unit-type', variants.join(' · ')));
    header.append(heading, badgeRow);
    if (level && state.docId) {
      const step = el('div', 'floor-step');
      const names = level.name.split(' · ');
      const numbered = names.length > 1 && /^-?\d+$/.test(names[0]!);
      const go = button(
        compact && numbered ? tx('Storey') + ' ' + names[0]!.padStart(2, '0') : level.name,
        () => void selectEntity(level.id),
      );
      go.title = level.name;
      go.prepend(icon('browse'));
      step.append(go);
      for (const dir of [-1, 1]) {
        const next = levels[levels.indexOf(level) + dir];
        const jump = button('', () => {
          if (!next) return;
          if (planOpen) void openSvgModal(next.id);
          void selectEntity(next.id);
        });
        jump.append(icon(dir === 1 ? 'next' : 'previous'));
        jump.title = dir === 1 ? tx('Next storey') : tx('Previous storey');
        jump.setAttribute('aria-label', jump.title);
        jump.disabled = !next;
        step.append(jump);
      }
      ui.panelTitle.querySelector('strong')!.after(step);
      if (compact) {
        const z = new Intl.NumberFormat(language, {
          minimumFractionDigits: 3,
          signDisplay: 'exceptZero',
        }).format(level.elevation);
        heading.after(
          el('div', 'level-caption', (numbered ? names[1] : level.name) + '   /   ' + z + ' ' + tx('m')),
        );
      }
      const strip = button('', () => void openSvgModal(level.id));
      strip.className = 'context-plan';
      strip.title = tx('Open floor plan');
      strip.setAttribute('aria-label', strip.title);
      const img = el('img');
      img.alt = '';
      strip.append(img);
      header.insertBefore(strip, badgeRow);
      void planImage(state.docId, state.revision, state.phaseFilter, level.id, floorOverview ? '' : entity.id)
        .then((url) => {
          if (url) img.src = url;
          else strip.remove();
        })
        .catch(() => strip.remove());
      if (contents?.count) {
        badgeRow.remove();
        const total = (key: string, value: number) => {
          const line = el('div', 'level-total');
          line.append(el('span', '', tx(key)), el('strong', '', area(value)));
          header.append(line);
        };
        total('Inside', contents.internal);
        for (const r of contents.inside) {
          const room = button(r.name, () => {
            if (!planOpen && !state.showSpaces && schedules.mode !== View.Rooms) schedules.open(Tab.Rooms);
            void selectEntity(r.id);
          });
          room.className = 'level-room';
          room.append(el('span', '', area(r.areaM2)));
          header.append(room);
        }
        if (contents.outside.length) total('Outside', contents.external);
        const open = button(tx('Open floor plan'), () => void openSvgModal(level.id));
        open.prepend(icon('plan'));
        open.classList.add('open-floor');
        header.append(open);
      }
    }
    ui.inspectorHost.append(header);
    ui.inspectorHost.append(button('Связи элемента',()=>void design(entity.id)));
    const canChange=editing && sdkHandle?.sdk.getActiveTool()==='select';
    const row=canChange && entity.type!=='Site'?el('div','edit-row'):null;
    if(row)ui.inspectorHost.append(row);
    if(row && entity.type==='Space'){
      const bound=Array.isArray(entity.boundaryWalls)&&entity.boundaryWalls.length>0;
      row.append(button(bound?'Отвязать стены':'Привязать к стенам',async()=>{
        const sdk=sdkHandle?.sdk;
        if(!sdk)return;
        const rev=sdk.revision(),doc=sdk.docId();
        const intent={type:'bindSpaceWalls',id:entity.id,enabled:!bound};
        try{
          const plan=await sdk.plan(intent) as {patch:{baseRevision:number;ops:{entities?:Record<string,{boundaryWalls?:{wallId:string}[]}>}[]}};
          const walls=plan.patch.ops.flatMap(op=>op.entities?.[entity.id]?.boundaryWalls??[]);
          if(sdk.docId()!==doc||plan.patch.baseRevision!==rev||sdk.revision()!==rev)throw Error('Модель изменилась');
          if(await sdk.review(bound?'Снять привязку?':'Привязать границы?',bound?'Текущий контур сохранится.':'Стены · '+walls.map(w=>name(w.wallId)).join(', ')))await sdk.commit(intent);
        }catch(e){sdk.showStatus(String(e));if(row.isConnected)row.after(el('div','summary-line',String(e)))}
      }));
    }
    if (row && !planOpen && viewport.selectable(entity.id)) {
      const actions = el('div', 'selection-actions');
      actions.setAttribute('role', 'group');
      actions.setAttribute('aria-label', tx('Actions for selection'));
      const offer = (id: string) => {
        const tool = sdkHandle?.getTool(id);
        if (!tool) return;
        const item = button(tool.label, () => {
          editingSelection = entity.id;
          sdkHandle?.sdk.setActiveTool(id, entity.id);
        });
        item.prepend(icon(id));
        item.title = tool.hint ?? tool.label;
        actions.append(item);
      };
      if (canMove(entity)) offer('move');
      if (PUSHPULL_TYPES.has(entity.type)) offer('pushpull');
      if (entity.type === 'Wall' && (entity.curve as { kind?: string })?.kind === 'line') offer('opening');
      if (actions.childElementCount) row.before(actions);
    }
    properties(ui.inspectorHost,row,state.inspected,name);
    if (row) {
      const remove = button(tx('Delete…'),()=>void requestDeletion(entity.id));
      remove.classList.add('danger');
      row.append(remove);
    }
    schedules.details(entity.id, ui.inspectorHost);
    const equipment = schedules.report.equipment.find(e => e.id === entity.id);
    if (equipment) describePorts(ui.inspectorHost, equipment);
    if (canChange && entity.type === 'MepNode' && !state.phaseFilter) {
      finishEnd(ui.inspectorHost, schedules.report, entity.id, aabb ?
        [(aabb.min[0] + aabb.max[0])/2, (aabb.min[1] + aabb.max[1])/2, (aabb.min[2] + aabb.max[2])/2] : undefined);
    }

    // Structured fields
    const table = el('table', 'kv-table');
    for (const [k,v] of objectFacts(state.inspected, name)) {
      const tr = el('tr');
      tr.append(el('td', 'k', k), el('td', 'v', v));
      table.append(tr);
    }
    if (table.childElementCount > 0) ui.inspectorHost.append(table);

    // Relationships
    const links = el('div', 'link-list');
    const makeLink = (prefix: string, targetId: string, label?: string) => {
      const btn = el(
        'button',
        'entity-link',
        words(prefix).replace(/ Id$/, '') + ' · ' + (label ?? name(targetId)),
      );
      btn.addEventListener('click', () => {
        void selectEntity(targetId);
      });
      return btn;
    };

    for (const key of ['startNodeId', 'endNodeId', 'hostedInCarrierId', 'fittingInstanceId']) {
      const id = entity[key];
      if (typeof id === 'string') links.append(makeLink(key, id, name(id)));
    }
    const port = entity.portRef as { instanceId?: string; connectorId?: string } | undefined;
    if (port?.instanceId) links.append(makeLink(port.connectorId ?? tx('Port'), port.instanceId, name(port.instanceId)));
    if (parent) {
      links.append(makeLink('parent', parent.id, parent.name || parent.id));
    }
    if (typeEntity) {
      links.append(
        makeLink('type', typeEntity.id, typeEntity.name || typeEntity.id),
      );
    }
    for (const child of children.slice(0, 24)) {
      links.append(makeLink(child.type, child.id, child.name || child.id));
    }
    for (const iid of instanceIds.slice(0, 12)) {
      links.append(makeLink('inst', iid));
    }
    if (links.childElementCount > 0) {
      const group = el('details', 'relations');
      group.append(el('summary', '', tx('Related objects')), links);
      ui.inspectorHost.append(group);
    }

    if (compact) {
      const extra = el('details','floor-more');
      extra.append(el('summary','',tx('Details')));
      while (header.nextSibling) extra.append(header.nextSibling);
      if (extra.childElementCount > 1) ui.inspectorHost.append(extra);
    }

    if (state.showRawJson) {
      const pre = el(
        'pre',
        'raw-json',
        JSON.stringify(state.inspected, null, 2),
      );
      ui.inspectorHost.append(pre);
    }
  };

  const renderQuantities = () => {
    ui.quantitiesHost.replaceChildren();
    const q = state.quantities;
    if (!q) {
      ui.quantitiesHost.append(el('div', 'empty-hint', tx('No quantities yet.')));
      return;
    }

    const grid = el('div', 'qty-grid');
    const addCard = (label: string, value: string) => {
      const card = el('div', 'qty-card');
      card.append(el('div', 'qty-label', label), el('div', 'qty-val', value));
      grid.append(card);
    };

    const totalMassVol = Object.values(q.massVolumeByUsage).reduce(
      (acc, n) => acc + n,
      0,
    );

    addCard(tx('Floor area'), `${formatNum(q.totalGrossFloorAreaM2)}${tx(' m²')}`);
    addCard(tx('Room area'), `${formatNum(q.totalSpaceAreaM2)}${tx(' m²')}`);
    if (q.rebarMassKg) addCard(tx('Rebar'), `${formatNum(q.rebarMassKg, 1)}${tx(' kg')}`);
    if (totalMassVol) addCard(tx('Mass volume'), `${formatNum(totalMassVol)}${tx(' m³')}`);
    ui.quantitiesHost.append(grid);
  };

  let modelChecks = false;
  const renderClashes = () => {
    ui.clashesHost.replaceChildren();
    const checks = modelChecks;
    const rows = checks ? state.diagnostics : state.clashes;
    ui.clashCountBadge.textContent = rows ? String(rows.length) : '—';
    ui.clashCountBadge.classList.toggle('has-clashes', !!rows?.length);
    if (!rows?.length) {
      ui.clashesHost.append(el('div', 'empty-hint', !rows ? tx('Checks unavailable') :
        checks ? tx('No model advisories.') : tx('No clashes in view.')));
      return;
    }
    if (checks) {
      ui.clashesHost.append(el('div', 'summary-line', tx('Whole document · all phases')));
      for (const item of state.diagnostics ?? []) {
        const row = el('div', 'issue');
        const issueTitle = item.code.replaceAll('_', ' ');
        const description = language === 'ru' && item.code === 'MEP_OPEN_FREE_END'
          ? 'Нет заглушки или подключения к оборудованию.'
          : language === 'ru' && item.code === 'DOOR_SWING_BLOCKED'
            ? 'Траектория открывания двери пересекает предмет. Проверьте зазор на плане.'
            : item.message;
        row.append(el('strong', '', tx(issueTitle)), el('div', '', description));
        row.title = item.code + ' · ' + item.message;
        for (const id of item.entityIds) {
          const button = el('button', 'entity-link', name(id));
          button.onclick = () => {
            void selectEntity(id);
            viewport.focusEntity(id);
          };
          row.append(button);
        }
        if (item.code === 'DOOR_SWING_BLOCKED' && item.entityIds[0]) {
          const id = item.entityIds[0];
          const show = el('button','btn',tx('Check on plan'));
          show.onclick = async () => {
            const wall = state.entities.find(e=>e.id===id)?.parent;
            const floor = state.entities.find(e=>e.id===wall)?.parent;
            if (!floor) { showToast(tx('Switch to all phases to see this door.')); return; }
            await selectEntity(id);
            if (state.selectedEntityId !== id) return;
            await openSvgModal(floor);
            if (state.selectedEntityId === id) sheet.focus(id);
          };
          row.append(show);
        }
        ui.clashesHost.append(row);
      }
      return;
    }
    for (const clash of state.clashes) {
      const btn = el('button', 'clash-item');
      const head = el('div', 'clash-head');
      head.append(
        el('span', undefined, clash.kind),
        el('span', undefined, `${(clash.penetrationM * 1000).toFixed(1)}${tx(' mm')}`),
      );
      const pair = el(
        'div',
        'clash-sub',
        `${name(clash.entityA)} ↔ ${name(clash.entityB)}`,
      );
      const coords = el('div', 'clash-sub', `@ ${formatPoint(clash.point)}`);
      btn.append(head, pair, coords);
      btn.addEventListener('click', () => {
        viewport.focusPoint(clash.point, 4.0, clash.entityA);
        void selectEntity(clash.entityA);
      });
      ui.clashesHost.append(btn);
    }
  };

  const selectEntity = async (entityId: string | null) => {
    const doc = state.docId;
    const request = ++inspectSeq;
    state.selectedEntityId = entityId;
    state.showRawJson = false;
    ui.rawToggleBtn.textContent = tx('Raw JSON');
    if (entityId) {
      if (sdkHandle?.sdk.getActiveTool() === 'select' && !plugins.active()) ui.showPanel(Panel.Details);
      ui.details.scrollTop = 0;
    } else if (ui.panel() === Panel.Details) ui.showPanel(ui.previous());
    highlightPlan();
    ui.inspectorHost.scrollTop = 0;
    viewport.setSelectedEntity(entityId);
    renderTree();
    updateHud();
    sdkHandle?.notifySelectionChange(entityId);

    if (!entityId || !state.docId) {
      state.inspected = null;
      renderInspector();
      return;
    }

    state.inspected = null;
    renderInspector();
    try {
      const inspected = await inspectEntity(state.docId, entityId);
      if (state.docId === doc && inspectSeq === request) {
        state.inspected = inspected;
        renderInspector();
      }
    } catch (err) {
      if (state.docId === doc && inspectSeq === request) {
        state.inspected = null;
        renderInspector();
        showToast(
          `${tx('Could not inspect element')} · ${err instanceof Error ? err.message : String(err)}`,
        );
      }
    }
  };

  let inspectSeq = 0;
  let allClashes: ClashReport[] = [];
  const loadClashes = async (force = false) => {
    const { docId, revision } = state;
    if (!docId || (!state.showClashes && (ui.panel() !== Panel.Checks || modelChecks))) return;
    if (!force && clashesLoadedRevision === revision) return;
    const seq = ++clashSeq;
    try {
      const resp = await getClashes(docId);
      if (seq === clashSeq && docId === state.docId && resp.revision === state.revision) {
        clashesLoadedRevision = resp.revision;
        allClashes = resp.clashes;
        updateView();
      }
    } catch (error) {
      if (seq === clashSeq) showToast(String(error));
    }
  };
  ui.clashesHost.addEventListener('panelopen', () => {
    void loadClashes();
  });
  let checkSeq = 0;
  const loadChecks = async () => {
    const { docId, revision } = state;
    if (!docId || !modelChecks) return;
    const seq = ++checkSeq;
    try {
      const checks = await getChecks(docId);
      if (seq === checkSeq && docId === state.docId && checks.revision === revision && revision === state.revision) {
        state.diagnostics = checks.diagnostics;
        renderClashes();
      }
    } catch (error) {
      if (seq === checkSeq) showToast(String(error));
    }
  };
  for (const [index, button] of ui.checkButtons.entries()) {
    button.onclick=()=>{
      modelChecks=index===1;
      for(const tab of ui.checkButtons) tab.setAttribute('aria-pressed',String(tab===button));
      renderClashes();
      void loadClashes();
      void loadChecks();
    };
  }

  let spread: { pose: ReturnType<BimViewport['cameraPose']>; floor: string; layout: Layout } | null = null;
  const gap = el('input');
  gap.type = 'range';
  gap.min = '0';
  gap.max = '5';
  gap.step = '0.1';
  gap.value = '2';
  gap.setAttribute('aria-label', tx('Storey spacing'));
  const peel = button('', () => {
    peel.setAttribute('aria-pressed', String(peel.getAttribute('aria-pressed') !== 'true'));
    updateView();
  });
  peel.prepend(icon('section'));
  peel.title = tx('Open facade');
  peel.setAttribute('aria-label', peel.title);
  peel.setAttribute('aria-pressed', 'true');
  const spreadTools = el('div', 'spread-tools');
  const distance = el('output');
  spreadTools.hidden = true;
  spreadTools.append(peel, gap, distance);
  ui.filters.append(spreadTools);
  ui.explode.setAttribute('aria-pressed', 'false');
  const makeLayout = () =>
    layout(collectAllStoreys(state.summary), state.entities, schedules.report, gap.valueAsNumber);
  gap.oninput = () => {
    if (!spread) return;
    spread.layout = makeLayout();
    updateView();
  };
  gap.onchange = () => viewport.fitToModel();
  function assemble(restoreFloor = true) {
    if (!spread) return;
    const { pose, floor } = spread;
    spread = null;
    setCameraUi(pose.mode);
    viewport.restoreCamera(pose);
    updateView();
    if (restoreFloor && floor && collectAllStoreys(state.summary).some((s) => s.id === floor)) {
      state.storeyFilter = floor;
      ui.storeySelect.value = floor;
      void refreshActiveDocument();
    }
  }
  async function separate(spacing: number) {
    if (plugins.active()) ui.showPanel(Panel.Closed);
    gap.valueAsNumber = spacing;
    sdkHandle?.sdk.setActiveTool('select');
    ui.setPlanOpen(false);
    const doc = state.docId,
      floor = state.storeyFilter;
    const pose = viewport.cameraPose();
    if (floor) {
      state.storeyFilter = '';
      ui.storeySelect.value = '';
      ui.explode.disabled = true;
      await refreshActiveDocument();
      if (state.docId !== doc || state.storeyFilter || activeRenderRevision === null || ui.explode.disabled)
        return;
    }
    await hydratePromise;
    if (state.docId !== doc || ui.explode.disabled) return;
    spread = { pose, floor, layout: makeLayout() };
    setCameraUi('orthographic');
    updateView();
    viewport.fitToModel();
  }
  ui.explode.onclick = () => (spread ? assemble() : void separate(gap.valueAsNumber || 2));

  const updateView = () => {
    ui.explode.setAttribute('aria-pressed', String(!!spread));
    spreadTools.hidden = !spread;
    distance.value = gap.valueAsNumber.toLocaleString(language, { minimumFractionDigits: 1 }) + ' ' + tx('m');
    viewport.setLayout(spread?.layout ?? null, collectAllStoreys(state.summary));
    cuts.apply();
    const { mode, report, zoneId } = schedules;
    for (const [item, button] of ui.modesByView) button.setAttribute('aria-pressed', String(item === mode));
    const active = report.systems.find((s) => s.id === schedules.systemId);
    if (active && state.storeyFilter && !members(active).some((id) => viewport.hasGeometry(id))) {
      schedules.systemId = '';
    }
    const { systemId } = schedules;
    const context = schedules.context.value as Context;
    if (ui.svgBackdrop.classList.contains('open') && !ui.svgSystem.matches(':focus')) {
      const system = mode === View.Services ? systemId : ' ';
      ui.svgSystem.value = system;
      highlightPlan();
    }
    const normal = visibility(report, mode, systemId, context, zoneId);
    const layer = spread?.layout;
    const opened = peel.getAttribute('aria-pressed') === 'true';
    const filter = (id: string, type: string) => {
      if (
        layer &&
        mode !== View.Services &&
        ((opened && layer.facade.has(id)) || (mode === View.Model && layer.services.has(id)))
      )
        return Display.Hidden;
      return normal(id, type);
    };
    const outline = mode === View.Rooms || (mode === View.Services && context === Context.Outline);
    viewport.setDisplay(filter, outline);
    viewport.setShowSpaces(mode === View.Rooms || state.showSpaces);
    viewport.setRoomLabels(mode === View.Rooms ? report.rooms : [], zoneId);
    viewport.setShowGrid(state.showGrid);
    viewport.setShowClashes(state.showClashes);
    state.clashes = allClashes.filter((c) => viewport.inView(c.entityA) && viewport.inView(c.entityB));
    viewport.setClashes(state.showClashes ? state.clashes : []);
    const system = mode === View.Services && report.systems.find((s) => s.id === systemId);
    const title = system ? system.name : mode === View.Rooms && zoneId ? name(zoneId) : tx(mode);
    ui.viewLabel.textContent = mode === View.Model ? tx('View') : title;
    ui.resetView.hidden =
      !spread &&
      mode === View.Model &&
      !state.phaseFilter &&
      !state.showSpaces &&
      state.showEdges &&
      state.showGrid &&
      !state.showClashes &&
      !state.includeRebar &&
      !cuts.read().length &&
      viewport.getCameraMode() === 'perspective';
    ui.settings.classList.toggle('filtered', !ui.resetView.hidden);
    const selected = state.selectedEntityId;
    if (selected && !ui.svgBackdrop.classList.contains('open')) {
      const wasSystem = report.systems.some((s) => s.id === selected);
      if (
        (wasSystem && (mode !== View.Services || systemId !== selected)) ||
        (!spread && viewport.hasGeometry(selected) && !viewport.selectable(selected))
      ) {
        void selectEntity(null);
      }
    }
    renderToggleChips();
    renderTree();
    renderClashes();
    updateHud();
  };

  ui.resetView.onclick = () => {
    assemble();
    schedules.reset();
    setCameraUi('perspective');
    const changed = state.includeRebar || state.phaseFilter;
    state.phaseFilter = '';
    ui.phaseSelect.value = '';
    state.includeRebar = false;
    if (changed) void refreshActiveDocument();
    cuts.restore([]);
    state.showEdges = true;
    viewport.setShowEdges(true);
    state.showSpaces = false;
    state.showGrid = true;
    state.showClashes = false;
    updateView();
    void selectEntity(null);
    viewport.fitToModel();
  };

  const options = (): RenderPlanOptions => ({
    storeyIds: state.storeyFilter ? [state.storeyFilter] : undefined,
    phaseId: state.phaseFilter || undefined,
    // These are cheap local switches. Keep their geometry available for the room schedule.
    spaces: true, grid: true, includeRebar: state.includeRebar, openings: true,
  });

  const refreshActiveDocument = (assumeModelChanged = false): Promise<void> => {
    if (refreshInFlight) {
      refreshQueued = true;
      return refreshInFlight;
    }
    refreshInFlight = (async () => {
      do {
        refreshQueued = false;
        await syncDocument(assumeModelChanged);
        assumeModelChanged = true;
      } while (refreshQueued);
    })().finally(() => { refreshInFlight = null; });
    return refreshInFlight;
  };

  const syncDocument = async (assumeModelChanged: boolean) => {
    if (!state.docId) return;
    const docId = state.docId;
    const version = generation;
    const mySync = ++syncSeq;
    const opts = options();
    const key = JSON.stringify(opts);
    const current = () =>
      version === generation && state.docId === docId && key === JSON.stringify(options());
    const isLatestSync = () => current() && mySync === syncSeq;
    const base = activeRenderOptionsKey === key ? activeRenderRevision : null;
    const fetchPlan = async (): Promise<RenderPlan> => {
      if (base !== null && (requestedRevision > base || assumeModelChanged)) {
        try {
          const diff = await fetchRenderPlanDiffBinary(docId, base, opts);
          const levelChanged = state.storeyFilter && diff.affectedEntityIds.includes(state.storeyFilter);
          if (!levelChanged && diff.baseRevision === base && diff.revision >= base) return diff;
        } catch (err) {
          console.warn('Reloading full scene after diff failure', err);
        }
      }
      return loadRenderPlanFast(docId, opts);
    };
    try {
      // Phase 1 (critical path for first 3D frame): fetch ONLY summary + render plan.
      const [summary, plan] = await Promise.all([getSummary(docId), fetchPlan()]);
      if (!current()) return;
      if (summary.revision !== plan.revision) {
        throw new RevisionChanged();
      }
      state.summary = summary;
      renderStoreyAndPhaseFilters();
      if (!current()) {
        refreshQueued = true;
        return;
      }
      if (plan.affectedEntityIds && base !== null && plan.baseRevision === base) {
        await viewport.applyRenderPlanDelta(plan, plan.affectedEntityIds);
      } else {
        await viewport.applyRenderPlan(plan);
      }
      if (!current()) {
        activeRenderRevision = null;
        return;
      }
      activeRenderOptionsKey = key;
      activeRenderRevision = plan.revision;

      if (
        state.revision !== plan.revision &&
        sdkHandle?.sdk.getActiveTool() === 'tape' &&
        viewport.measurement
      ) {
        sdkHandle.sdk.setActiveTool('select');
        showToast(tx('Model changed. Measure again on the current revision.'));
      }
      state.revision = plan.revision;
      state.diagnostics = null;
      agent.paint();
      requestedRevision = Math.max(requestedRevision, plan.revision);
      ui.revBadge.textContent = tx('Revision ') + plan.revision;
      updateFactoryBridge();
      document.title = summary.name + ' · BIMbo';
      ui.empty.hidden = Object.keys(summary.countsByType).length > 1;
      ui.visualize.disabled = !ui.empty.hidden;
      const levels = collectAllStoreys(summary);
      ui.edition.disabled = ui.visualize.disabled || !levels.length;
      ui.explode.disabled = ui.edition.disabled || new Set(levels.map((s) => s.elevation)).size < 2;
      if (spread) {
        if (ui.explode.disabled) assemble(false);
        else spread.layout = makeLayout();
      }
      if (!ui.empty.hidden) emptyWorkspace(true);
      ui.planRoom.disabled = ui.room.disabled = !levels.length;
      menu.refresh();
      updateView();
      void loadChecks();
      void loadClashes(true);
      if (ui.svgBackdrop.classList.contains('open')) openSvgModal(ui.svgStoreySelect.value);

      if (plan.revision < wsKnownRevision) {
        requestedRevision = Math.max(requestedRevision, wsKnownRevision);
        scheduleDebouncedRefresh();
      }

      // Phase 2 (non-blocking background hydrate AFTER first 3D frame).
      const handleHydrateError = (err: unknown, label: string) => {
        if (!isLatestSync()) return;
        if (err instanceof RevisionChanged) {
          requestedRevision = Math.max(requestedRevision, state.revision + 1);
          scheduleDebouncedRefresh();
        } else {
          console.warn(`${label} failed`, err);
        }
      };

      const hydrateFast = Promise.all([
        queryPhases(docId),
        getQuantities(docId, opts.phaseId),
        getCoordination(docId, opts.phaseId).catch((error) => {
          if (isLatestSync()) showToast(tx('Schedules unavailable · ') + error.message);
          return null;
        }),
      ])
        .then(([phases, quantities, report]) => {
          if (!isLatestSync()) return;
          const revs = [phases.revision, quantities.revision, report?.revision];
          if (revs.some((r) => r !== undefined && r !== plan.revision)) {
            const maxRev = Math.max(...revs.filter((r): r is number => typeof r === 'number'));
            if (maxRev > plan.revision) {
              requestedRevision = Math.max(requestedRevision, maxRev);
              scheduleDebouncedRefresh();
            } else {
              throw new RevisionChanged();
            }
            return;
          }
          state.phases = phases.items;
          state.quantities = quantities;
          schedules.load(report ?? emptyReport());
          if (
            !report ||
            (!report.systems.length && schedules.tab === Tab.Systems && schedules.mode === View.Model)
          ) {
            schedules.tab = report?.rooms.length
              ? Tab.Rooms
              : report?.equipment.length
                ? Tab.Equipment
                : Tab.Tree;
          }
          if (spread) {
            spread.layout = makeLayout();
          }
          renderStoreyAndPhaseFilters();
          renderQuantities();
          updateView();
          renderInspector();
        })
        .catch((err) => handleHydrateError(err, 'Background metadata hydrate'));

      const hydrateEntities = queryAllCompactEntities(docId, opts.phaseId)
        .then((entities) => {
          if (!isLatestSync()) return;
          if (entities.revision !== plan.revision) {
            if (entities.revision > plan.revision) {
              requestedRevision = Math.max(requestedRevision, entities.revision);
              scheduleDebouncedRefresh();
            } else {
              throw new RevisionChanged();
            }
            return;
          }
          state.entities = entities.items;
          names.clear();
          for (const entity of entities.items) names.set(entity.id, entity.name);
          if (spread) {
            spread.layout = makeLayout();
          }
          menu.refresh();
          const selected = state.selectedEntityId;
          if (selected && !names.has(selected)) {
            void selectEntity(null);
          } else {
            updateView();
            renderInspector();
          }
        })
        .catch((err) => handleHydrateError(err, 'Background entities hydrate'));

      hydratePromise = Promise.all([hydrateFast, hydrateEntities]).then(() => undefined);

      if (state.selectedEntityId) {
        const selected = state.selectedEntityId;
        const seq = ++inspectSeq;
        void inspectEntity(docId, selected)
          .then((inspected) => {
            if (isLatestSync() && seq === inspectSeq && state.selectedEntityId === selected) {
              state.inspected = inspected;
              renderInspector();
            }
          })
          .catch(() => {});
      } else {
        renderInspector();
      }
    } catch (err) {
      if (!current()) return;
      if (err instanceof RevisionChanged) {
        // A commit landed between requests. Keep the last complete view until the retry.
        requestedRevision = Math.max(requestedRevision, state.revision + 1);
        scheduleDebouncedRefresh();
      } else {
        activeRenderRevision = null;
        showToast(tx('Sync failed · ') + String(err));
      }
    }
  };

  const scheduleDebouncedRefresh = () => {
    if (refreshTimer !== null) window.clearTimeout(refreshTimer);
    refreshTimer = window.setTimeout(() => {
      refreshTimer = null;
      if (activeRenderRevision === null || activeRenderRevision < requestedRevision) void refreshActiveDocument(true);
    }, 100);
  };

  const wsClient = new BimboWsClient({
    onStatusChange: (status) => {
      state.wsStatus = status;
      ui.wsDot.className = `ws-dot ${status}`;
      ui.wsLabel.textContent =
        status === 'connected'
          ? tx('Connected')
          : status === 'connecting'
            ? tx('Connecting')
            : tx('Offline');
      ui.status.title = ui.wsLabel.textContent + tx(' · Model information');
    },
    onSnapshot: (docId, revision) => {
      if (docId !== state.docId || revision === activeRenderRevision) return;
      if (refreshInFlight && activeRenderRevision === null) {
        wsKnownRevision = Math.max(wsKnownRevision, revision);
        return;
      }
      if (refreshInFlight && revision <= requestedRevision) return;
      requestedRevision = Math.max(requestedRevision, revision);
      scheduleDebouncedRefresh();
    },
    onChangeSet: (docId, revision) => {
      if (docId !== state.docId || revision <= (activeRenderRevision ?? -1)) return;
      requestedRevision = Math.max(requestedRevision, revision);
      scheduleDebouncedRefresh();
    },
    onResyncRequired: (docId, revision) => {
      if (docId !== state.docId) return;
      ++generation;
      wsKnownRevision = 0;
      clashesLoadedRevision = null;
      requestedRevision = Math.max(requestedRevision, revision);
      activeRenderRevision = null;
      activeRenderOptionsKey = null;

      scheduleDebouncedRefresh();
    },
    onError: (code, message) => {
      showToast(`WS ${code}: ${message}`);
    },
  });

  const switchDocument = async (nextDocId: string | null) => {
    assemble(false);
    setEditing(false);
    local = { revision: -1, undo: 0, redo: 0 };
    ++generation;
    ++syncSeq;
    wsKnownRevision = 0;
    clashesLoadedRevision = null;
    hydratePromise = Promise.resolve();
    state.docId = nextDocId;
    if (fRepo && fBranch) updateFactoryBridge();
    agent.reset();
    ui.visualize.disabled = true;
    ui.edition.disabled = ui.explode.disabled = true;
    loadViews(nextDocId);
    ui.editMode.disabled = !nextDocId || fReadonly;
    const url = new URL(location.href);
    if (nextDocId) url.searchParams.set('doc', nextDocId);
    else url.searchParams.delete('doc');
    window.history.replaceState(window.history.state,'',url);
    ui.planRoom.disabled = ui.room.disabled = true;
    ++inspectSeq;
    ++planSeq;
    requestedRevision = 0;
    state.revision = 0;
    state.summary = null;
    state.phases = [];
    state.quantities = null;
    state.entities = [];
    state.diagnostics = null;
    state.clashes = [];
    allClashes = [];
    names.clear();
    schedules.reset();
    schedules.load(emptyReport());
    ui.revBadge.textContent = '…';
    ui.showPanel(Panel.Closed);
    cuts.restore([]);
    ui.setPlanOpen(false);
    ui.svgBody.replaceChildren();
    viewport.setClashes([]);
    void viewport.applyRenderPlan({revision: 0, meshes: [], lines: [], worldAabb: null});
    renderQuantities();
    state.selectedEntityId = null;
    state.inspected = null;
    state.storeyFilter = '';
    state.phaseFilter = '';
    state.collapsedIds.clear();
    renderStoreyAndPhaseFilters();
    activeRenderRevision = null;
    activeRenderOptionsKey = null;

    viewport.setSelectedEntity(null);
    viewport.resetInitialFit();
    updateView();
    wsClient.subscribe(nextDocId);
    renderInspector();

    if (nextDocId) {
      renderDocSelect();
      await refreshActiveDocument();
    } else {
      updateHud();
    }
  };

  const loadDocs = async () => {
    try {
      const docs = await listDocs();
      state.docs = docs;
      renderDocSelect();
      const params = new URLSearchParams(location.search);
      const requested = params.get('doc');
      const first = docs.find(doc => doc.id === requested) ?? docs[0];
      if (!state.docId && first) {
        await switchDocument(first.id);
        if (requested === first.id && state.docId === first.id) {
          if (location.hash.startsWith('#visualize=')) ui.visualize.click();
          else if (!location.hash && ['structure', 'services'].includes(params.get('view') ?? '')) {
            const storey = params.get('level');
            const system = params.get('system');
            const url = new URL(location.href);
            for (const key of ['view', 'level', 'system']) url.searchParams.delete(key);
            window.history.replaceState(window.history.state, '', url);
            if (storey && collectAllStoreys(state.summary).some(s => s.id === storey)) {
              state.storeyFilter = storey;
              await refreshActiveDocument();
            }
            if (state.docId !== first.id) return;
            await hydratePromise;
            if (state.docId !== first.id) return;
            if (params.get('view') === 'structure') {
              schedules.view.value = View.Structure;
              schedules.open(Tab.Tree);
            } else {
              schedules.systemId = schedules.report.systems.find(s => s.id === system)?.id ?? '';
              schedules.open(Tab.Systems);
            }
            viewport.fitToModel();
          }
          else if (!location.hash && params.has('spread') && !ui.explode.disabled) {
            const spacing = Number(params.get('spread'));
            const storey = params.get('level');
            const url = new URL(location.href);
            url.searchParams.delete('spread');
            url.searchParams.delete('level');
            window.history.replaceState(window.history.state, '', url);
            if (Number.isFinite(spacing) && spacing >= 0 && spacing <= 5) {
              await separate(spacing);
              if (storey && collectAllStoreys(state.summary).some(s => s.id === storey)) {
                await selectEntity(storey);
              }
            }
          }
          else if (!location.hash && params.has('floor')) {
            const storey = 'storey:' + params.get('floor');
            if (collectAllStoreys(state.summary).some(s => s.id === storey)) {
              await openSvgModal(storey);
              const url = new URL(location.href);
              url.searchParams.delete('floor');
              window.history.replaceState(window.history.state, '', url);
            }
          }
        }
      } else if (state.docId && !docs.some((d) => d.id === state.docId)) {
        await switchDocument(first ? first.id : null);
      }
    } catch (err) {
      showToast(
        `${tx('Failed to list documents')} · ${err instanceof Error ? err.message : String(err)}`,
      );
    }
  };

  const startProject = (empty = false) => {
    const target = empty ? state.docId : null;
    const base = state.revision;
    let pending = target;
    projectSetup(
      async (name, intent) => {
        if (!pending) pending = (await createDocument(name)).id;
        try {
          await commitIntent(pending, target ? base : 0, intent);
        } catch (error) {
          if (!target) {
            await loadDocs();
            throw Error(tx('Project created. Setup incomplete. ') + String(error));
          }
          throw error;
        }
        const id = pending;
        await loadDocs();
        await switchDocument(id);
        setEditing(true);
        viewport.fitToModel();
      },
      target ? state.summary?.name : undefined,
    );
  };
  const emptyWorkspace = (setup: boolean) => {
    const action = el('button', 'btn primary-action', setup ? tx('Set up building') : tx('New project'));
    if (setup && !editing) action.textContent = tx('Start editing');
    action.onclick = () => {
      if (setup && !editing) setEditing(true);
      else startProject(setup);
    };
    ui.empty.replaceChildren(
      el('strong', '', setup ? tx('Set up your first level') : tx('Start a drawing')),
      el(
        'span',
        '',
        setup
          ? tx('Choose the number and height of your storeys.')
          : tx('Create a project to draw walls, rooms and systems.'),
      ),
      action,
    );
  };
  ui.newDoc.onclick = () => startProject();
  ui.fullscreen.onclick = async () => {
    try {
      if (document.fullscreenElement) await document.exitFullscreen();
      else await document.documentElement.requestFullscreen();
    } catch {
      showToast(tx('Full screen is unavailable'));
    }
  };
  ui.room.onclick = () => {
    if (!editing) return;
    const storeys = collectAllStoreys(state.summary);
    const floor =
      storeys.find(
        s =>
          s.id ===
          (ui.svgBackdrop.classList.contains('open') ? ui.svgStoreySelect.value : state.storeyFilter),
      ) ?? storeys[0];
    if (floor) {
      ui.closeChoices();
      if (sdkHandle?.sdk.getActiveTool() !== 'select') sdkHandle?.sdk.setActiveTool('select');
      addRoom(floor, () => {
        schedules.clearZone();
        schedules.open(Tab.Rooms);
        ui.showPanel(Panel.Browse);
        viewport.fitToModel();
      });
    }
  };

  // Plan selection shares the inspector and SDK, while the sheet has its own layer visibility.
  let planSeq = 0;
  const sheet = planTools(ui);
  const highlightPlan = () => {
    const system = ui.svgSystem.value;
    for (const shape of ui.svgBody.querySelectorAll<SVGElement>('[data-entity-id]')) {
      const { entityId, systemId } = shape.dataset;
      shape.classList.toggle('picked', entityId === state.selectedEntityId);
      if (systemId) shape.style.display = system && system !== systemId ? 'none' : '';
    }
  };
  ui.svgSystem.onchange = highlightPlan;
  ui.svgBody.onclick = event => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const id = target.closest('[data-entity-id]')?.getAttribute('data-entity-id');
    if (id) void selectEntity(id);
  };
  ui.svgExport.onclick = () => {
    const plan = ui.svgBody.querySelector('svg')?.cloneNode(true) as SVGSVGElement | undefined;
    if (!plan) return;
    for (const shape of plan.querySelectorAll<SVGElement>('[data-entity-id], [style]')) {
      if (shape.style.display === 'none') shape.remove();
      else shape.classList.remove('picked');
    }
    download(ui.svgStoreySelect.value + '.svg', 'image/svg+xml', new XMLSerializer().serializeToString(plan));
  };


  const loadStoreySvgIntoModal = async () => {
    const docId = state.docId;
    const seq = ++planSeq;
    const storeyId = ui.svgStoreySelect.value;
    if (!docId || !storeyId) {
      ui.svgBody.replaceChildren(
        el('div', 'empty-hint', tx('No storey available to render.')),
      );
      return;
    }
    const scroll = [ui.svgBody.scrollLeft, ui.svgBody.scrollTop] as const;
    ui.svgBody.replaceChildren(el('div', 'empty-hint', tx('Preparing plan…')));
    try {
      const svgText = await getStoreySvg(docId, storeyId, {
        working: true, phase: state.phaseFilter,
        width: 1200, height: 920, grid: true, spaces: true,
        labels: true,
        style: draftingMode ? 'drafting' : undefined,
      });
      if (seq !== planSeq || docId !== state.docId) return;
      const parsed = new DOMParser().parseFromString(svgText, 'image/svg+xml');
      const svgNode = parsed.documentElement;
      if (svgNode.nodeName.toLowerCase() === 'svg') {
        ui.svgBody.replaceChildren(document.importNode(svgNode, true));
        sheet.annotate();
        ui.svgBody.scrollTo(...scroll);
        ui.scope.textContent = state.phaseFilter ? name(state.phaseFilter) : tx('All phases');
        const active = ui.svgSystem.options.length ? ui.svgSystem.value : null;
        const choices = new Map<string,string>();
        for (const item of svgNode.querySelectorAll<SVGElement>('[data-system-id]')) {
          const id = item.dataset.systemId;
          if (id) choices.set(id, names.get(id) ?? item.querySelector('title')?.textContent?.split(' · ')[0] ?? id);
        }
        ui.svgSystem.replaceChildren(new Option(tx('All routes'), ''), new Option(tx('Hide routes'), ' '));
        for (const [id,label] of choices) ui.svgSystem.add(new Option(label, id));
        const preferred = schedules.mode === View.Services ? schedules.systemId :
          ' ';
        const value = active ?? preferred;
        if (value === ' ' || choices.has(value)) ui.svgSystem.value = value;
        highlightPlan();
      } else {
        ui.svgBody.replaceChildren(
          el('div', 'empty-hint', tx('Invalid SVG response.')),
        );
      }
    } catch (err) {
      if (seq !== planSeq || docId !== state.docId) return;
      ui.svgBody.replaceChildren(
        el(
          'div',
          'empty-hint',
          err instanceof Error ? err.message : String(err),
        ),
      );
    }
  };

  const openSvgModal = (storey = state.storeyFilter) => {
    if (!ui.svgBackdrop.classList.contains('open')) {
      sheet.scale(0);
      ui.svgSystem.replaceChildren();
      sdkHandle?.sdk.setActiveTool('select');
    }
    const storeys = collectAllStoreys(state.summary);
    ui.svgStoreySelect.replaceChildren();
    for (const st of storeys) {
      const opt = el(
        'option',
        undefined,
        `${st.name} (${formatNum(st.elevation)}${tx(' m')})`,
      );
      opt.value = st.id;
      ui.svgStoreySelect.append(opt);
    }
    if (storeys.some(s => s.id === storey)) ui.svgStoreySelect.value = storey;
    ui.setPlanOpen(true);
    renderInspector();
    return loadStoreySvgIntoModal();
  };

  // Wire UI events
  ui.docSelect.addEventListener('change', () => {
    const val = ui.docSelect.value || null;
    void switchDocument(val);
  });
  ui.refreshDocsBtn.addEventListener('click', () => {
    void loadDocs();
    void refreshActiveDocument();
  });

  const setCameraUi = (mode: CameraMode) => {
    if (viewport.getCameraMode() !== mode) viewport.setCameraMode(mode);
    if (mode === 'orthographic') ui.resetView.hidden = false;
    ui.perspBtn.classList.toggle('is-active', mode === 'perspective');
    ui.orthoBtn.classList.toggle('is-active', mode === 'orthographic');
  };
  ui.perspBtn.addEventListener('click', () => setCameraUi('perspective'));
  ui.orthoBtn.addEventListener('click', () => setCameraUi('orthographic'));

  ui.fitBtn.addEventListener('click', () => viewport.fitToModel());
  ui.isoBtn.addEventListener('click', () => viewport.setViewPreset('iso'));
  ui.topBtn.addEventListener('click', () => viewport.setViewPreset('top'));
  ui.frontBtn.addEventListener('click', () => viewport.setViewPreset('front'));

  for (const preset of ['left', 'rear', 'right'] as const) {
    ui.elevations.append(button(words(preset), () => viewport.setViewPreset(preset)));
  }
  const loadViews = savedViews(
    ui.bookmarks,
    () => ({
      pose: viewport.cameraPose(),
      spread: spread ? {
        pose: spread.pose, floor: spread.floor, gap: gap.valueAsNumber,
        open: peel.getAttribute('aria-pressed') === 'true',
      } : undefined,
      storey: state.storeyFilter,
      phase: state.phaseFilter,
      view: schedules.mode,
      context: schedules.context.value as Context,
      zone: schedules.zoneId,
      system: schedules.systemId,
      cuts: cuts.read(),
      spaces: state.showSpaces,
      grid: state.showGrid,
      clashes: state.showClashes,
      edges: state.showEdges,
      rebar: state.includeRebar,
    }),
    async v => {
      assemble(false);
      const version = generation;
      sdkHandle?.sdk.setActiveTool('select');
      ui.showSettings(false);
      void selectEntity(null);
      const changed =
        v.storey !== state.storeyFilter || v.phase !== state.phaseFilter || v.rebar !== state.includeRebar;
      state.storeyFilter = v.storey;
      state.phaseFilter = v.phase;
      state.includeRebar = v.rebar;
      if (changed) await refreshActiveDocument();
      if (generation !== version) return;
      await hydratePromise;
      if (generation !== version) return;
      schedules.view.value = v.view;
      schedules.context.value = v.context;
      schedules.zoneId = v.zone;
      schedules.systemId = schedules.report.systems.some(s => s.id === v.system) ? v.system : '';
      state.showGrid = v.grid;
      state.showClashes = v.clashes;
      state.showSpaces = v.spaces;
      state.showEdges = v.edges;
      viewport.setShowEdges(v.edges);
      cuts.restore(v.cuts ?? (v.axis ? [{axis:v.axis-1, position:v.cut!, flip:false}] : []));
      if (v.spread && !ui.explode.disabled && !state.storeyFilter) {
        gap.valueAsNumber = v.spread.gap;
        peel.setAttribute('aria-pressed', String(v.spread.open));
        spread = {pose:v.spread.pose, floor:v.spread.floor, layout:makeLayout()};
      }
      setCameraUi(v.pose.mode);
      updateView();
      if (v.clashes) void loadClashes();
      viewport.restoreCamera(v.pose);
      if (
        v.storey !== state.storeyFilter ||
        v.phase !== state.phaseFilter ||
        v.zone !== schedules.zoneId ||
        v.system !== schedules.systemId
      )
        showToast(tx('Some saved filters are no longer available.'));
    },
  );

  ui.storeySelect.setAttribute('aria-label', tx('Storey'));
  ui.phaseSelect.setAttribute('aria-label', tx('Phase'));
  ui.svgStoreySelect.setAttribute('aria-label', tx('Plan storey'));
  ui.storeySelect.addEventListener('change', () => {
    assemble(false);
    sdkHandle?.sdk.setActiveTool('select');
    void selectEntity(null);
    state.storeyFilter = ui.storeySelect.value;
    void refreshActiveDocument();
  });
  ui.phaseSelect.addEventListener('change', () => {
    sdkHandle?.sdk.setActiveTool('select');
    void selectEntity(null);
    state.phaseFilter = ui.phaseSelect.value;
    void refreshActiveDocument();
  });
  ui.treeSearchInput.addEventListener('input', () => {
    renderTree();
  });
  ui.rawToggleBtn.addEventListener('click', () => {
    state.showRawJson = !state.showRawJson;
    ui.rawToggleBtn.textContent = state.showRawJson ? tx('Hide JSON') : tx('Raw JSON');
    renderInspector();
  });

  ui.svgModalBtn.onclick = () => {
    if (!ui.svgBackdrop.classList.contains('open')) openSvgModal();
  };
  ui.svgCloseBtn.onclick = () => { ui.setPlanOpen(false); renderInspector(); };
  ui.svgDrafting.onclick = () => {
    draftingMode = !draftingMode;
    ui.svgDrafting.setAttribute('aria-pressed', String(draftingMode));
    void loadStoreySvgIntoModal();
  };
  ui.svgStoreySelect.addEventListener('change', () => {
    sheet.scale(0);
    void loadStoreySvgIntoModal();
  });
  ui.overview.onclick = () => {
    void selectEntity(null);
    ui.showPanel(Panel.Details);
  };
  ui.stopTool.onclick = () => sdkHandle?.sdk.setActiveTool('select');
  function setEditing(on: boolean) {
    editing = on && Boolean(state.docId) && !fReadonly;
    ui.shell.classList.toggle('is-editing', editing);
    viewport.setShowGrid(state.showGrid);
    ui.editMode.setAttribute('aria-pressed', String(editing));
    ui.editMode.disabled = !state.docId || fReadonly;
    const label = editing ? tx('Done editing') : tx('Edit model');
    ui.editMode.setAttribute('aria-label', label);
    ui.editMode.title = editing
      ? tx('Return to view mode. Applied changes are saved.')
      : tx('Enable drawing and changes');
    ui.editMode.replaceChildren(icon(editing ? 'check' : 'edit'), el('span', '', label));
    ui.history.hidden = !editing;
    sdkHandle?.sdk.setActiveTool('select');
    if (state.summary && !ui.empty.hidden) emptyWorkspace(true);
    plugins.refresh();
    plugins.drawPreview();
    menu.refresh();
  }
  ui.editMode.onclick = () => setEditing(!editing);

  if (fRepo && fBranch) {
    const bridge = el('div', 'factory-bridge');
    ui.topbar.append(bridge);
    const baseFactory = `/#/repos/${encodeURIComponent(fRepo)}`;
    const backHref = fMr ? `${baseFactory}/mr/${encodeURIComponent(fMr)}` : `${baseFactory}/branches`;

    const doCreateBranch = async () => {
      const suggested = `feat/from-${fBranch.replace(/[^a-zA-Z0-9_-]/g, '-')}`;
      const name = window.prompt('Имя новой ветки от ' + fBranch, suggested)?.trim();
      if (!name) return;
      try {
        const res = await fetch(`/factory/api/v1/repos/${encodeURIComponent(fRepo)}/branches`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ name, from: fBranch }),
        });
        if (!res.ok) throw Error(await res.text());
        const created = (await res.json()) as { studioDocId: string; name: string };
        const nextUrl = new URL(location.href);
        nextUrl.searchParams.set('doc', created.studioDocId);
        nextUrl.searchParams.set('branch', created.name);
        nextUrl.searchParams.delete('readonly');
        nextUrl.searchParams.delete('mr');
        location.href = nextUrl.toString();
      } catch (err) {
        showToast('Не удалось создать ветку · ' + (err instanceof Error ? err.message : String(err)));
      }
    };

    const doCommit = (expectedHeadCommit: string) => {
      const expectedRevision = state.revision;
      const d = draft('Коммит в ' + fBranch, 'Закоммитить');
      const message = d.text('Сообщение коммита', 'Правки из Studio');
      d.open(async () => {
        if (state.docId !== factoryParams.get('doc') || state.revision !== expectedRevision)
          throw Error('Модель изменилась. Откройте форму заново.');
        const res = await fetch(`/factory/api/v1/repos/${encodeURIComponent(fRepo)}/branches/commit`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ branch: fBranch, author: 'architect', message: message.value.trim(),
            expectedRevision, expectedHeadCommit }),
        });
        if (!res.ok) {
          const err = await res.json().catch(() => null);
          updateFactoryBridge();
          throw Error(err?.message || 'Не удалось сохранить коммит. Код ' + res.status);
        }
        updateFactoryBridge();
        showToast(`Коммит сохранён в ${fBranch}`);
      });
      message.select();
    };

    let bridgeVersion = 0;
    updateFactoryBridge = () => {
      const version = ++bridgeVersion;
      bridge.replaceChildren();
      bridge.hidden = state.docId !== factoryParams.get('doc');
      if (bridge.hidden) return;
      bridge.append(el('span', 'fb-branch', `${fRepo} · ${fBranch}`));
      if (fReadonly) {
        bridge.append(el('span', 'fb-ro', 'Только чтение'));
        const forkBtn = el('button', 'fb-btn primary', 'Создать ветку');
        forkBtn.onclick = () => void doCreateBranch();
        bridge.append(forkBtn);
      } else {
        const commitBtn = el('button', 'fb-btn', 'Закоммитить');
        commitBtn.disabled = true;
        commitBtn.title = 'Проверяем изменения в рабочей копии…';
        bridge.append(commitBtn);
        // Revision numbers alone cannot distinguish a saved commit, undo
        // or a draft that was already present when Studio opened.
        void fetch(`/factory/api/v1/repos/${encodeURIComponent(fRepo)}/branches?name=${encodeURIComponent(fBranch)}`)
          .then(async res => {
            if (!res.ok) throw Error();
            const branches: { name: string; workspaceDocId: string; protected: boolean; headCommit: string;
              dirty: { isDirty: boolean; liveRevision: number; added: number; modified: number; deleted: number } }[] = await res.json();
            if (version !== bridgeVersion) return;
            const branch = branches.find(b => b.name === fBranch && b.workspaceDocId === state.docId);
            if (!branch || branch.protected || branch.dirty.liveRevision !== state.revision) {
              commitBtn.title = 'Проверьте ветку и обновите модель';
              return;
            }
            const d = branch.dirty;
            if (d.isDirty) {
              commitBtn.before(el('span', 'fb-dirty', `+${d.added} ~${d.modified} −${d.deleted}`));
              commitBtn.classList.add('primary');
              commitBtn.disabled = false;
              commitBtn.title = 'Сохранить правки в ветке ' + fBranch;
              commitBtn.onclick = () => doCommit(branch.headCommit);
            } else {
              commitBtn.title = 'Все изменения уже сохранены';
            }
          }).catch(() => { commitBtn.title = 'Статус рабочей копии недоступен'; });
      }
      const link = document.createElement('a');
      link.href = backHref;
      link.textContent = fMr ? `MR !${fMr} →` : 'Factory →';
      bridge.append(link);
    };
    updateFactoryBridge();
  }

  async function requestDeletion(id: string) {
    const b = sdkHandle?.sdk;
    if (!editing || !b || refreshInFlight || b.getActiveTool() !== 'select') return;
    const item = state.entities.find(e => e.id === id);
    if (!item || item.type === 'Site') return;
    const rev = state.revision,
      doc = state.docId;
    const intent = { type: 'deleteEntity', id, cascade: true };
    const d = draft(tx('Delete ') + (item.name || item.type) + '?', tx('Delete'));
    const info = d.note(tx('Checking dependent objects…'));
    const valid = () =>
      editing && doc === state.docId && id === state.selectedEntityId && rev === state.revision;
    const save = d.dialog.querySelector<HTMLButtonElement>('[type=submit]')!;
    save.disabled = true;
    d.open(async () => {
      if (!valid()) throw Error(tx('Project changed. Review the selection again.'));
      await b.commit(intent);
    });
    // The preview and commit must refer to exactly the same document snapshot.
    try {
      const plan = (await b.plan(intent)) as { deletedIds: string[]; patch: { baseRevision: number } };
      if (!valid() || plan.patch.baseRevision !== rev)
        throw Error(tx('Project changed. Review the selection again.'));
      const ids = new Set(plan.deletedIds);
      const visible = new Map(state.entities.map(e => [e.id, e]));
      info.textContent =
        ids.size === 1
          ? tx('This object will be removed.')
          : ids.size + tx(' objects will be removed, including dependent objects.');
      const list = el('ul', 'wide affected');
      for (const entityId of ids) {
        const row = visible.get(entityId);
        list.append(el('li', '', row ? words(row.type) + ' · ' + (row.name || row.id) : entityId));
      }
      d.body.append(list);
      save.disabled = !ids.has(id);
      save.classList.add('danger');
    } catch (error) {
      info.textContent = String(error);
    }
  }

  const history = async (redo: boolean) => {
    if (!editing || !sdkHandle || ui.undo.disabled || !state.docId) return;
    const b = sdkHandle.sdk;
    const active = b.getActiveTool();
    if (active !== 'select') {
      if (!sdkHandle.getTool(active)?.historyStep?.(redo)) {
        b.setActiveTool('select');
        showToast(tx('Tool cancelled · Model unchanged'));
      }
      return;
    }
    const rev = state.revision,
      doc = state.docId;
    const perform = async () => {
      if (!editing || rev !== state.revision || doc !== state.docId)
        throw Error(tx('Project changed. Review the latest edit.'));
      ui.undo.disabled = ui.redo.disabled = true;
      try {
        await (redo ? b.redo() : b.undo());
        showToast(redo ? tx('Change restored') : tx('Change undone'));
      } finally {
        ui.undo.disabled = ui.redo.disabled = false;
      }
    };
    if (local.revision !== rev || !(redo ? local.redo : local.undo)) {
      const verb = redo ? tx('Redo') : tx('Undo');
      const d = draft(verb + tx(' a project change?'), verb);
      d.note(
        tx('Revision ') +
          rev +
          tx(' · This change may belong to another session. It affects everyone viewing this project.'),
      );
      d.open(perform);
    } else {
      try {
        await perform();
      } catch (error) {
        showToast(String(error));
      }
    }
  };
  ui.undo.onclick = () => void history(false);
  ui.redo.onclick = () => void history(true);

  // A read-only second scene. A modal keeps a pending tool, camera and draft intact.
  ui.visualize.onclick = async () => {
    const { docId, revision, summary, storeyFilter, phaseFilter } = state;
    if (!docId || !summary || viewport.presentationOpen) return;
    const dialog = el('dialog', 'presentation-view');
    dialog.setAttribute('aria-label', tx('Presentation'));
    const pending = el('div', 'presentation-wait');
    const message = el('span', '', tx('Preparing presentation…'));
    pending.append(
      message,
      button(tx('Back'), () => dialog.close()),
    );
    dialog.append(pending);
    const abort = new AbortController();
    dialog.onkeydown = event => event.stopPropagation();
    dialog.onclose = () => {
      abort.abort();
      viewport.presentationOpen = false;
      if (location.hash.startsWith('#visualize='))
        window.history.replaceState(window.history.state, '', location.pathname + location.search);
      dialog.remove();
    };
    document.body.append(dialog);
    dialog.showModal();
    viewport.presentationOpen = true;
    try {
      const [module, plan, catalog] = await Promise.all([
        import('./presentation/presentation'),
        loadRenderPlanFast(docId, {
          storeyIds: storeyFilter ? [storeyFilter] : undefined,
          phaseId: phaseFilter || undefined,
          spaces: false,
          grid: false,
          openings: true,
          includeRebar: false,
          quality: 'review',
        }),
        presentationCatalog(docId),
        hydratePromise,
      ]);
      if (!dialog.open) return;
      if (
        docId !== state.docId ||
        state.revision !== revision ||
        revision !== plan.revision ||
        catalog.revision !== revision
      )
        throw Error(tx('Model updated. Reopen this view on the current revision.'));
      module.mount(dialog, summary.name, plan, catalog.items, abort.signal, schedules.mode === View.Services,
        schedules.report.equipment);
    } catch (error) {
      if (!dialog.open) return;
      abort.abort();
      message.textContent = tx('Presentation unavailable · ') + String(error);
      dialog.replaceChildren(pending);
    }
  };

  async function openShowcase() {
    const { docId, summary, revision, phaseFilter, storeyFilter, selectedEntityId } = state;
    if (!docId || !summary || viewport.presentationOpen) return;
    const abort = new AbortController();
    const dialog = el('dialog', 'presentation-view floor-studio');
    dialog.setAttribute('aria-label', tx('Showcase'));
    const wait = el('div', 'presentation-wait');
    const message = el('span', '', tx('Preparing presentation…'));
    const back = button(tx('Back'), () => dialog.close());
    wait.append(message, back);
    dialog.append(wait);
    dialog.onkeydown = (e) => e.stopPropagation();
    dialog.onclose = () => {
      abort.abort();
      viewport.presentationOpen = false;
      dialog.remove();
    };
    document.body.append(dialog);
    viewport.presentationOpen = true;
    dialog.showModal();
    try {
      const [studio, plan, report] = await Promise.all([
        import('./edition/studio'),
        loadRenderPlanFast(docId, {
          phaseId: phaseFilter || undefined,
          spaces: false,
          openings: true,
          grid: false,
          includeRebar: false,
        }),
        getCoordination(docId, phaseFilter || undefined),
        hydratePromise,
      ]);
      if (!dialog.open) return;
      if (
        state.docId !== docId ||
        state.phaseFilter !== phaseFilter ||
        [state.revision, summary.revision, report.revision, plan.revision].some((r) => r !== revision)
      )
        throw Error(tx('Model updated. Reopen this view on the current revision.'));
      const floorId = storeyIndex(state.entities);
      const selected = ui.svgBackdrop.classList.contains('open')
        ? ui.svgStoreySelect.value
        : (selectedEntityId && floorId(selectedEntityId)) || storeyFilter;
      await studio.mount(
        dialog,
        {
          docId,
          plan,
          report,
          levels: collectAllStoreys(summary),
          selected,
          entities: state.entities,
          project: summary.name,
          phase: phaseFilter,
          phaseName: phaseFilter ? name(phaseFilter) : '',
        },
        abort.signal,
      );
    } catch (error) {
      if (!dialog.open) return;
      abort.abort();
      message.textContent = tx('Presentation unavailable · ') + String(error);
      dialog.replaceChildren(wait);
    }
  }
  ui.edition.onclick = () => void openShowcase();

  const primary = new Set<string>();
  const menu = commandMenu(query => {
    const commands: Action[] = (sdkHandle?.sdk.listTools() ?? []).filter(visibleTool).map(tool => ({
      section: primary.has(tool.id) ? tx('Tool') : tx('Extension'),
      label: tool.label, artwork: tool.id, shortcut: tool.hotkey,
      run: () => sdkHandle?.sdk.setActiveTool(tool.id),
    }));
    for (const tab of Object.values(Tab)) {
      commands.push({ section: tx('Browse'), label: tx(tab), artwork: 'browse', run: () => {
        ui.showPanel(Panel.Browse);
        schedules.open(tab);
      } });
    }
    const add = (label: string, artwork: string, run: () => void, keywords = '') =>
      commands.push({ label, artwork, run, keywords, section: tx('Workspace') });
    add(tx('My tools'),'plugins',()=>ui.showPanel(Panel.Library),'plugin WebMCP');
    add(tx('New project'),'plus',()=>startProject(),'building storeys');
    if(state.docId)add(editing?tx('Done editing'):tx('Edit model'),'select',()=>setEditing(!editing));
    if(editing && state.summary && Object.keys(state.summary.countsByType).length===1) add(tx('Set up building'),'storey',()=>startProject(true),'levels');
    if(editing && !ui.room.disabled) add(tx('Add room'),'plan',()=>ui.room.click(),'rectangle walls floor');
    if (!ui.visualize.disabled)
      add(tx('Visualize'), 'visualize', () => ui.visualize.click(), 'OSM surroundings presentation street sunset light');
    if (!ui.edition.disabled) {
      add(tx('Showcase'), 'edition', () => ui.edition.click(), 'HTML export presentation подача презентация');
      add(tx('Exploded view'), 'stack', () => ui.explode.click(), 'storeys floors этажи взрыв');
    }
    add(tx('Floor plan'), 'plan', () => ui.svgModalBtn.click(), '2D SVG');
    add(tx('3D model'), 'model', () => ui.setPlanOpen(false));
    if(state.docId)add('Анализ модели','plan',()=>void design(),'Планы этажи сравнение ведомости связи design compare');
    add(tx('Project overview'), 'details', () => ui.overview.click(), 'area quantities');
    for (const axis of ['X','Y','Z']) add(tx('Cut ' + axis), 'section', ()=>{
      ui.setPlanOpen(false);
      ui.showPanel(Panel.Tools);
      ui.sections.querySelectorAll<HTMLButtonElement>('.axis-cut')[['X','Y','Z'].indexOf(axis)]?.click();
    });
    add(tx('View settings'), 'settings', () => {
      ui.setPlanOpen(false);
      ui.showSettings(true);
    }, 'section cut phase camera');
    for (const view of Object.values(View)) {
      add(tx(view) + ' ' + tx('view'), 'model', () => {
        ui.setPlanOpen(false);
        schedules.view.value = view;
        schedules.view.dispatchEvent(new Event('change'));
      });
    }
    add(tx('Reset view'), 'reset', () => { ui.setPlanOpen(false); ui.resetView.click(); });
    add(tx('Fit model'), 'fit', () => { ui.setPlanOpen(false); ui.fitBtn.click(); });
    for (const [index, label] of [tx('Clashes'), tx('Model checks')].entries()) {
      add(label, 'issues', () => {
        ui.showPanel(Panel.Checks);
        ui.checkButtons[index]?.click();
      }, 'diagnostics');
    }
    if(editing)add(tx('Undo'), 'undo', () => ui.undo.click());
    if(editing)add(tx('Redo'), 'redo', () => ui.redo.click());
    add(tx('Refresh projects'), 'refresh', () => ui.refreshDocsBtn.click());
    if (query) {
      let count = 0;
      for (const item of state.entities) {
        const keywords = [item.name, item.id, item.mark, item.type].join(' ');
        if (!keywords.toLowerCase().includes(query)) continue;
        commands.push({
          label: item.name || item.id, section: words(item.type), artwork: 'model', keywords,
          run: () => {
            sdkHandle?.sdk.setActiveTool('select');
            if (item.type === 'MepSystem') schedules.showSystem(schedules.report.systems.find(s => s.id === item.id));
            else {
              if (item.type === 'Space') {
                schedules.open(Tab.Rooms);
                schedules.clearZone();
              } else if (viewport.hasGeometry(item.id) && !viewport.selectable(item.id)) {
                schedules.view.value = View.Model;
                updateView();
              }
              void selectEntity(item.id);
              if (viewport.hasGeometry(item.id)) viewport.focusEntity(item.id);
            }
          },
        });
        if (++count === 30) break;
      }
    }
    return commands;
  });
  ui.commands.onclick = () => menu.show();

  const renderToolbar = (activate: boolean) => {
    if (!sdkHandle) return;
    const tools = sdkHandle.sdk.listTools().filter(visibleTool);
    const activeId = sdkHandle.sdk.getActiveTool();
    const active = sdkHandle.getTool(activeId);
    const toggleSettings = () => {
      if (ui.panel() === Panel.Tools) ui.showPanel(Panel.Closed);
      else if (!ui.toolContext.hidden) ui.showPanel(Panel.Tools);
    };
    ui.closeChoices();
    ui.toolBarEl.replaceChildren();
    ui.planRoom.hidden = !editing || activeId !== 'select';
    ui.createGroup.hidden = !editing;
    ui.currentTool.hidden = !active || isReviewTool(activeId);
    ui.currentTool.replaceChildren();
    if (active && !ui.currentTool.hidden) {
      ui.currentTool.append(icon(activeId), el('span', '', active.label));
      ui.currentTool.title = active.label + ' · ' + tx('Tool settings');
      ui.currentTool.onclick = () => { ui.closeChoices(); toggleSettings(); };
    }
    ui.choices.replaceChildren();
    for (const t of tools) {
      const review = isReviewTool(t.id);
      if (!review && (t.id === 'move' || t.id === 'pushpull')) continue;
      const item = el('button', review ? 'tool-btn' : 'create-item');
      item.setAttribute('aria-pressed', String(t.id === activeId));
      item.setAttribute('aria-label', t.label);
      if (review) {
        item.dataset.tip = t.hotkey ? t.label + '   ' + t.hotkey.toUpperCase() : t.label;
        if (t.hotkey) item.setAttribute('aria-keyshortcuts', t.hotkey);
        if (t.hint) item.setAttribute('aria-description', t.hint);
      } else {
        item.title = [t.label, t.hotkey && '(' + t.hotkey + ')', t.hint].filter(Boolean).join(' ');
      }
      item.dataset.tool = t.id;
      item.append(icon(t.id));
      if (!review) {
        item.append(el('span', '', t.label));
        if (t.hotkey) item.append(el('kbd', '', t.hotkey));
      }
      item.onclick = () => {
        if (!review) ui.closeChoices(true);
        if (t.id !== activeId) sdkHandle?.sdk.setActiveTool(t.id);
        else if (review || ui.panel() !== Panel.Tools) toggleSettings();
      };
      if (review) {
        ui.toolBarEl.append(item);
      } else {
        if (!primary.has(t.id) && !ui.choices.querySelector('.group-title'))
          ui.choices.append(el('div', 'group-title', tx('Extension tools')));
        ui.choices.append(item);
      }
    }
    ui.choices.querySelector('[data-tool=polygon]')?.after(ui.room);
    if (!activate) return;
    ui.lang.disabled = activeId !== 'select' && activeId !== 'pan';
    ui.lang.title = ui.lang.disabled ? tx('Return to Select (Esc)') : '';
    ui.magnetLabel.hidden=!['tape','move','polygon','wall','opening','place','route'].includes(activeId);
    ui.magnetic.onchange=()=>{viewport.snapToObjects=ui.magnetic.checked;};
    ui.snapLabel.hidden=!['polygon','wall','place','route','move','tape'].includes(activeId);
    viewport.snapToGrid=!ui.snapLabel.hidden && ui.snap.checked;
    ui.snap.onchange=()=>{viewport.snapToGrid=ui.snap.checked;};
    ui.toolOptionsEl.replaceChildren();
    active?.renderOptions?.(ui.toolOptionsEl);
    ui.toolContext.dataset.title = active?.label ?? '';
    ui.toolContext.hidden = (activeId === 'select' || activeId === 'pan') && !active?.renderOptions;
    for (const select of ui.toolOptionsEl.querySelectorAll<HTMLSelectElement>(':scope > select[aria-label]')) {
      const field=el('label','tool-field',select.getAttribute('aria-label')!);
      select.replaceWith(field);
      field.append(select);
    }
  };

  sdkHandle = createBimboSdk({
    hasBoundRooms: () => !!state.phaseFilter || schedules.report.rooms.some(r => r.bound),
    canEdit: () => editing && !viewport.presentationOpen,
    onWrite: (revision, direction) => {
      if (local.revision !== revision - 1) local = { revision, undo: 0, redo: 0 };
      local.revision = revision;
      local.undo = Math.max(0, local.undo + (direction || 1));
      local.redo = direction ? Math.max(0, local.redo - direction) : 0;
    },
    getDocId: () => state.docId,
    getRevision: () => state.revision,
    getSelection: () => state.selectedEntityId,
    getActiveStorey: () => {
      const storeys = collectAllStoreys(state.summary);
      if (storeys.length === 0) return null;
      const picked = state.storeyFilter ? storeys.find(s => s.id === state.storeyFilter) : storeys[0];
      const target = picked ?? storeys[0];
      return target ? { id: target.id, elevation: target.elevation } : null;
    },
    select: entityId => selectEntity(entityId),
    refresh: assumeModelChanged => refreshActiveDocument(assumeModelChanged),
    viewport,
    onToolsChange: () => {
      if (primary.size) renderToolbar(false);
      menu.refresh();
    },
    onActiveToolChange: id => {
      if(id!=='select'&&id!=='pan')assemble();
      if (id === 'place' || id === 'route') {
        if (state.phaseFilter) {
          state.phaseFilter = '';
          ui.phaseSelect.value = '';
          void refreshActiveDocument();
        }
      }
      if (id === 'place') {
        schedules.reset();
        updateView();
      } else if (id === 'route') {
        // Keep the new run in view even if the previous view isolated a different network.
        schedules.systemId = '';
        schedules.context.value = Context.Outline;
        const selected = state.selectedEntityId;
        schedules.open(Tab.Systems);
        if (schedules.report.systems.some(s => s.id === selected)) void selectEntity(selected);
      }
      if (id !== 'select') ui.setPlanOpen(false);
      renderToolbar(true);
      if (!ui.toolContext.hidden) ui.showPanel(Panel.Tools);
      else if (ui.panel() === Panel.Tools) {
        const backToObject = id === 'select' && editingSelection && editingSelection === state.selectedEntityId;
        ui.showPanel(backToObject ? Panel.Details : Panel.Closed);
      }
      if (!['move', 'pushpull', 'opening'].includes(id)) editingSelection = null;
      renderInspector();
    },
    onStatus: text => {
      ui.toolStatusEl.textContent = text;
      if (sdkHandle?.sdk.getActiveTool() === 'select' && text !== sdkHandle.getTool('select')?.hint) {
        showToast(text);
      }
    },
  });

  const synchronized = () => !!state.docId && activeRenderRevision === state.revision &&
    requestedRevision <= state.revision && !viewport.presentationOpen;
  const plugins = createPlugins(sdkHandle.sdk, ui, synchronized, name, id => {
    if (!names.has(id)) return;
    ui.setPlanOpen(false);
    if (schedules.report.rooms.some(room => room.id === id)) schedules.open(Tab.Rooms);
    viewport.focusEntity(id);
    void selectEntity(id);
  }, showToast);
  const agent = connectAgent(sdkHandle,ui,plugins,
    synchronized,
    () => ({mode:schedules.mode, phaseId:state.phaseFilter, storeyFilter:state.storeyFilter,
      cuts:cuts.read(), camera:viewport.cameraPose(), measurement:viewport.measurement,
      exploded: spread ? { gapMeters:gap.valueAsNumber, openFacade:peel.getAttribute('aria-pressed')==='true' } : null,
      plan:ui.svgBackdrop.classList.contains('open')}), showToast, name);
  registerBaseTools(on => viewport.setPanMode(on));
  // Registered extensions join the create menu and command search.
  for (const tool of sdkHandle.sdk.listTools()) primary.add(tool.id);
  setEditing(false);
  ui.planRoom.disabled = ui.room.disabled = true;
  // Escape should dismiss the popover without consuming a pending tool pick.
  ui.shell.addEventListener('keydown', event => {
    if (event.key === 'Escape' && ui.panel() === Panel.Library && plugins.stopPick()) {
      event.preventDefault();
      event.stopPropagation();
    } else if (event.key === 'Escape' && ui.panel() === Panel.Agent && ui.viewPopup.hidden) {
      event.preventDefault();
      event.stopPropagation();
      ui.showPanel(Panel.Closed);
      ui.agent.focus();
    } else if (event.key === 'Escape' && !ui.viewPopup.hidden) {
      event.preventDefault();
      event.stopPropagation();
      ui.showSettings(false);
      ui.settings.focus();
    }
  });
  window.addEventListener('keydown', event => {
    if (event.defaultPrevented || document.querySelector('dialog[open]')) return;
    const target = event.target as HTMLElement | null;
    const typing =
      target?.isContentEditable || target?.matches('textarea, input:not([type=checkbox]):not([type=range])');
    if (!typing && (event.ctrlKey || event.metaKey) && !event.altKey) {
      const z = event.code === 'KeyZ' || event.key.toLowerCase() === 'z';
      if (z || event.code === 'KeyY' || event.key.toLowerCase() === 'y') {
        event.preventDefault();
        if (!event.repeat) void history(!z || event.shiftKey);
        return;
      }
    }
    if (
      !typing &&
      sdkHandle?.sdk.getActiveTool() === 'select' &&
      (event.key === 'Delete' || event.key === 'Backspace')
    ) {
      event.preventDefault();
      const id = state.selectedEntityId;
      if (!event.repeat && id && (ui.panel() === Panel.Details || viewport.selectable(id)))
        void requestDeletion(id);
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      menu.show();
      return;
    }
    if (event.key === 'Escape') {
      if (!ui.viewPopup.hidden) {
        ui.showSettings(false);
        return;
      }
      if (sdkHandle?.sdk.getActiveTool() !== 'select') {
        sdkHandle?.sdk.setActiveTool('select');
        return;
      }
      if (ui.panel() !== Panel.Closed) {
        ui.showPanel(ui.previous());
        return;
      }
      if (!ui.svgBackdrop.classList.contains('open')) void selectEntity(null);
    }
    if (ui.svgBackdrop.classList.contains('open')) {
      if (event.key === 'Escape') ui.svgCloseBtn.click();
    } else {
      sdkHandle?.handleKeyDown(event);
    }
  });

  renderToggleChips();
  renderInspector();
  renderQuantities();
  renderClashes();
  wsClient.connect();
  void loadDocs();
}

bootstrap();
