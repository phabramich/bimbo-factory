import type { BimboSdk } from '../sdk';
import { t } from '../i18n';
import { el } from '../tools/helpers';
import { button, draft } from '../forms';
import { icon } from '../icons';
import { download } from '../schedules';
import { Panel, type buildShell } from '../workspace';
import { Axis } from '../snapping';
import { authoring } from './api';
import { controls } from './controls';
import { definition, Kind, valuesFor, type Field, type Values, type Plugin } from './definition';
import { Library, Scope, type Entry } from './library';
import { runPlugin, type Run } from './runtime';
import './style.css';

function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
function toolButton(key: string, title: string, callback: () => void) {
  const btn = button('', callback);
  btn.title = title;
  btn.setAttribute('aria-label', title);
  btn.append(icon(key));
  return btn;
}

export function createPlugins(
  b: BimboSdk,
  ui: ReturnType<typeof buildShell>,
  ready: () => boolean,
  name: (id: string) => string,
  focus: (id: string) => void,
  notify: (message: string) => void,
) {
  const host = ui.libraryPanel;
  let current: Entry | undefined;
  let values: Values = {};
  let tab: () => string | undefined = () => undefined;
  let modelEpoch = 0;
  let cycle = 0;
  let picking = false;
  let preview = false;
  let revision = -1;
  let last: Run | undefined;
  const form = el('div', 'plugin-form');
  const results = el('div', 'plugin-results');
  results.setAttribute('role', 'status');
  function libraryChanged(id?: string) {
    if (!current || (id ? current.plugin.id === id : current.scope === Scope.Saved)) home();
  }
  const library = new Library(libraryChanged);
  const canOpen = () => b.getActiveTool() === 'select' && !document.querySelector('dialog[open]');
  const api = authoring(
    {
      sdk: b,
      library,
      ready,
      canOpen,
      open,
      libraryChanged,
      run,
      active: () =>
        current && !host.hidden
          ? { id: current.plugin.id, values: structuredClone(values), tab: tab() }
          : null,
    },
    ui.agentPanel,
  );

  function status(message: string) {
    results.replaceChildren(el('div', 'plugin-note', message));
  }
  function stopPick() {
    if (!picking) return false;
    picking = false;
    host.classList.remove('plugin-picking');
    b.cancelPick();
    form.inert = false;
    results.replaceChildren();
    return true;
  }
  function invalidate() {
    cycle++;
    stopPick();
    if (preview && b.getActiveTool() === 'select') b.setPreviewLines([]);
    preview = false;
    last = undefined;
    form.inert = false;
    results.replaceChildren();
  }
  host.addEventListener('leave', invalidate);
  function home() {
    invalidate();
    current = undefined;
    values = {};
    const toolbar = el('div', 'plugin-toolbar');
    const file = el('input');
    file.type = 'file';
    file.accept = '.json,application/json';
    file.hidden = true;
    file.onchange = async () => {
      const f = file.files?.[0];
      if (!f) return;
      file.value = '';
      try {
        if (f.size > 400000) throw Error(t('Tool file is too large.'));
        const source = definition(JSON.parse(await f.text()));
        editSource(source);
      } catch (error) {
        notify(errorText(error));
      }
    };
    const add = button(t('New tool'), () => editSource());
    add.classList.add('primary-action');
    add.prepend(icon('plus'));
    toolbar.append(
      add,
      button(t('Import'), () => file.click()),
      file,
    );
    host.replaceChildren(toolbar);
    for (const [scope, label] of [
      [Scope.Draft, t('This session')],
      [Scope.Saved, t('Saved here')],
      [Scope.Sample, t('Examples')],
    ] as const) {
      const entries = library.all().filter((item) => item.scope === scope);
      if (!entries.length) continue;
      host.append(el('div', 'plugin-heading', label));
      for (const entry of entries) {
        const { plugin } = entry;
        const row = el('button', 'plugin-row');
        row.setAttribute('aria-label', plugin.title);
        row.onclick = () => open(entry);
        const copy = el('span');
        copy.append(el('strong', '', plugin.title));
        if (plugin.description) copy.append(el('small', '', plugin.description));
        row.append(
          icon(
            scope === Scope.Sample
              ? ({ 'sample-areas': 'plan', 'sample-height': 'wall', 'sample-box': 'model' }[plugin.id] ??
                  'plugins')
              : 'plugins',
          ),
          copy,
          icon('down'),
        );
        host.append(row);
      }
    }
    host.append(
      el(
        'p',
        'plugin-hint',
        t(
          'Ask your agent to build a tool via WebMCP, or adapt an example. Personal tools stay in this browser.',
        ),
      ),
    );
    host.scrollTop = 0;
  }

  function editSource(initial?: Plugin, editing?: Entry) {
    const same = editing && editing.scope !== Scope.Sample;
    const source = structuredClone(
      initial ?? {
        id: 'my-tool',
        title: t('New tool'),
        fields: [],
        actions: [
          {
            id: 'run',
            label: t('Run'),
            code: "const { total } = await bim.query({types:['Wall']});\nreturn {metrics:[{label:'Wall',value:total}]};",
          },
        ],
      },
    );
    if (!same && (source.id.startsWith('sample-') || library.all().some((e) => e.plugin.id === source.id)))
      source.id = 'copy-' + crypto.randomUUID().slice(0, 8);
    const dialog = draft(t('Tool definition'), t('Save tool'));
    dialog.dialog.classList.add('plugin-editor');
    dialog.note(t('Review the JSON and JavaScript. Saving does not run the tool.'));
    const editor = el('textarea', 'wide');
    editor.spellcheck = false;
    editor.setAttribute('aria-label', t('Tool definition'));
    // Switch between the full portable definition and unescaped JS for a single action.
    const sections = el('select', 'wide');
    sections.setAttribute('aria-label', t('Edit section'));
    let index = -1;
    let documentSource = source;
    function populate() {
      sections.replaceChildren(new Option(t('Menu and actions') + ' · JSON', '-1'));
      documentSource.actions.forEach((action, i) =>
        sections.add(new Option('JS · ' + action.label, String(i))),
      );
    }
    function display(next: number) {
      index = next;
      sections.value = String(index);
      editor.value =
        index < 0 ? JSON.stringify(documentSource, null, 2) : documentSource.actions[index]!.code;
      editor.setSelectionRange(0, 0);
      editor.scrollTop = 0;
    }
    function collect() {
      if (index < 0) documentSource = definition(JSON.parse(editor.value));
      else documentSource.actions[index]!.code = editor.value;
      return documentSource;
    }
    sections.onchange = () => {
      const next = Number(sections.value);
      try {
        collect();
        populate();
        display(documentSource.actions[next] ? next : -1);
        editor.focus();
      } catch (error) {
        sections.value = String(index);
        editor.setCustomValidity(errorText(error));
        editor.reportValidity();
      }
    };
    editor.oninput = () => editor.setCustomValidity('');
    populate();
    display(initial ? 0 : -1);
    dialog.body.append(sections, editor);
    const epoch = modelEpoch;
    dialog.open(async () => {
      const plugin = definition(collect());
      const version = same && plugin.id === editing.plugin.id ? editing.version : undefined;
      const item = await library.install(plugin, version, true, () => {
        if (modelEpoch !== epoch) throw Error(t('Project changed.'));
      });
      open(item);
    });
  }

  function manage(entry: Entry) {
    const { plugin, version, scope } = entry;
    const bar = el('div', 'plugin-controls');
    bar.append(button(t('Back'), home));
    const edit = () => editSource(plugin, entry);
    if (scope === Scope.Draft)
      bar.append(
        button(t('Save tool'), async () => {
          try {
            valuesFor(plugin, values);
            const saved = await library.install(plugin, version, true);
            if (current === entry) open(saved, values, tab());
          } catch (e) {
            notify(errorText(e));
          }
        }),
      );
    if (scope === Scope.Sample) bar.append(button(t('Make a copy'), edit));
    else bar.append(toolButton('agent', t('Edit code'), edit));
    bar.append(
      toolButton('download', t('Export tool'), () =>
        download(plugin.id + '.json', 'application/json', JSON.stringify(plugin, null, 2)),
      ),
    );
    if (scope !== Scope.Sample)
      bar.append(
        toolButton('trash', t('Remove tool'), () => {
          const dialog = draft(t('Remove tool'), t('Delete'));
          dialog.note(plugin.title + ' · ' + t('The model will stay unchanged.'));
          dialog.open(async () => {
            library.remove(plugin.id, version);
            home();
          });
        }),
      );
    return bar;
  }

  function open(entry: Entry, initial?: unknown, selectedTab?: string) {
    const inputs = valuesFor(entry.plugin, initial);
    invalidate();
    current = entry;
    values = inputs;
    ui.showPanel(Panel.Library);
    const plugin = entry.plugin;
    host.replaceChildren(manage(entry), el('h3', '', plugin.title));
    if (plugin.description) host.append(el('p', 'plugin-description', plugin.description));
    form.replaceChildren();
    tab = controls(
      form,
      plugin,
      values,
      name,
      invalidate,
      pick,
      (id) => {
        const before = cycle;
        void run(entry, id, values, true).catch((e) => {
          if (before === cycle) status(errorText(e));
        });
      },
      selectedTab,
    );
    host.append(form, results);
    host.scrollTop = 0;
  }

  async function pick(field: Field, done: (value: unknown) => void) {
    if (!ready() || !canOpen() || ui.svgBackdrop.classList.contains('open'))
      return status(t('Return to Select in the 3D view.'));
    invalidate();
    const token = cycle;
    picking = true;
    host.classList.add('plugin-picking');
    form.inert = true;
    status(t('Pick in the model or press Esc.'));
    results.append(button(t('Cancel'), () => stopPick()));
    try {
      const axes: Record<string, Axis> = { XY: Axis.Z, XZ: Axis.Y, YZ: Axis.X };
      const value =
        field.type === Kind.Entity
          ? await b.pickEntity()
          : await b.pickPoint(
              field.plane ? { axis: axes[field.plane]!, position: field.coordinate ?? 0 } : undefined,
            );
      if (token === cycle && picking && value !== null) done(value);
    } finally {
      if (token === cycle) stopPick();
    }
  }

  function drawPreview() {
    const lines = last?.result.lines;
    if (lines?.length && canOpen() && !ui.svgBackdrop.classList.contains('open')) {
      b.setPreviewLines(lines.map((points) => ({ points, color: '#205ed3' })));
      preview = true;
    }
  }

  function render(run: Run, token: number) {
    const { result, plan } = run;
    results.replaceChildren();
    if (result.message) status(result.message);
    for (const metric of result.metrics ?? []) {
      const row = el('div', 'plugin-metric');
      row.append(el('span', '', metric.label), el('strong', '', String(metric.value)));
      results.append(row);
    }
    drawPreview();
    if (plan && result.intent) {
      const proposal = el('div', 'plugin-proposal');
      proposal.append(el('strong', '', t('Preview changes') + ' · r' + run.revision));
      const summary = el('div', 'plugin-note');
      summary.textContent = [
        t('New') + ' ' + plan.createdIds.length,
        t('Changed') + ' ' + plan.updatedIds.length,
        t('Deleted') + ' ' + plan.deletedIds.length,
      ].join(' · ');
      proposal.append(summary);
      const affected = [...plan.deletedIds, ...plan.updatedIds];
      if (affected.length)
        proposal.append(
          el(
            'div',
            'plugin-note',
            affected.slice(0, 4).map(name).join(', ') + (affected.length > 4 ? ' …' : ''),
          ),
        );
      for (const item of plan.diagnostics.slice(0, 4)) proposal.append(el('p', 'plugin-note', item.message));
      const details = el('details');
      details.append(
        el('summary', '', t('Review command') + ' · ' + String(result.intent.type)),
        el('pre', '', JSON.stringify(result.intent, null, 2)),
      );
      proposal.append(details);
      const apply = button(t('Apply changes'), async () => {
        if (!b.canEdit()) {
          if (ready() && !document.querySelector('dialog[open]')) ui.editMode.click();
          return;
        }
        if (
          !canOpen() ||
          !ready() ||
          cycle !== token ||
          b.docId() !== run.docId ||
          b.revision() !== run.revision
        )
          return status(t('Refresh the preview.'));
        apply.disabled = true;
        const entry = current;
        try {
          await b.commit(result.intent);
          if (entry === current && b.docId() === run.docId && !host.hidden) {
            invalidate();
            status(t('Applied at revision ') + b.revision());
          }
        } catch (e) {
          if (token === cycle) status(errorText(e));
        }
      });
      apply.classList.add('primary-action', 'plugin-apply');
      if (!b.canEdit()) apply.textContent = t('Enable editing');
      proposal.append(apply);
      results.append(proposal);
    }
    for (const row of result.rows ?? []) {
      const line = row.id ? el('button', 'plugin-output') : el('div', 'plugin-output');
      line.append(el('span', '', row.label), el('strong', '', String(row.value)));
      if (row.id)
        line.onclick = () => {
          focus(row.id!);
        };
      results.append(line);
    }
    if (!results.childElementCount) status(t('Completed'));
  }

  async function run(entry: Entry, action: string, input: unknown, show: boolean) {
    const same = current === entry && !host.hidden;
    if (show && !canOpen()) throw Error(t('Return to Select in the 3D view.'));
    const params = valuesFor(entry.plugin, input ?? (same ? values : {}));
    const act = entry.plugin.actions.find((a) => a.id === action);
    if (!act) throw Error('Unknown action');
    if (show) {
      open(entry, params, act.tab ?? (same ? tab() : undefined));
      form.inert = true;
      status(t('Running…'));
    }
    const token = cycle,
      epoch = modelEpoch,
      rev = b.revision(),
      doc = b.docId();
    function guard() {
      if (
        !ready() ||
        b.docId() !== doc ||
        epoch !== modelEpoch ||
        b.revision() !== rev ||
        library.get(entry.plugin.id) !== entry ||
        (show && (token !== cycle || host.hidden))
      )
        throw Error(t('Refresh the preview.'));
    }
    try {
      const data = await runPlugin(b, entry.plugin, action, params, guard);
      guard();
      if (show) {
        if (data.result.set) open(entry, data.values, tab());
        last = structuredClone(data);
        render(last, cycle);
      }
      return data;
    } catch (e) {
      if (show && cycle === token) status(errorText(e));
      throw e;
    } finally {
      if (show && cycle === token) form.inert = false;
    }
  }

  function refresh() {
    api.paint();
    if (b.revision() !== revision) {
      revision = b.revision();
      const stale = !!last;
      invalidate();
      if (stale && !host.hidden) status(t('Refresh the preview.'));
    }
    const apply = host.querySelector<HTMLButtonElement>('.plugin-apply');
    if (apply) apply.textContent = b.canEdit() ? t('Apply changes') : t('Enable editing');
  }
  home();
  return {
    register: api.register,
    refresh,
    drawPreview,
    active: () => !!current && !host.hidden,
    stopPick,
    reset() {
      modelEpoch++;
      library.reset();
      api.reset();
      home();
    },
  };
}
