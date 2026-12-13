import { getChecks } from './api';
import type { createPlugins } from './plugins';
import type { BimboSdkHandle } from './sdk';
import { t } from './i18n';
import { el } from './tools/helpers';

export enum Change {
  Intent = 'commit/intent',
  Patch = 'commit/patch',
  Undo = 'undo',
  Redo = 'redo',
}

type Args = Record<string, unknown>;
interface Tool {
  name: string;
  description: string;
  inputSchema: Args;
  annotations: { readOnlyHint: boolean; untrustedContentHint: boolean };
  execute(input: Args): Promise<unknown>;
}
interface ModelContext {
  registerTool(tool: Tool, options: { signal: AbortSignal }): Promise<void> | void;
}
interface Schema {
  oneOf: { properties: { type: { enum: string[] } } }[];
  definitions: Args;
}

async function describe({ type, definition, entity }: Args) {
  const resp = await fetch('/api/v1/schema');
  if (!resp.ok) throw Error(resp.statusText);
  const schema: Schema = (await resp.json())[entity ? 'entity' : 'intent'];
  if (typeof definition === 'string' && Object.hasOwn(schema.definitions, definition))
    return schema.definitions[definition];
  const types = schema.oneOf.map((row) => row.properties.type.enum[0]);
  return schema.oneOf[types.indexOf(String(type))] ?? { types, definitions: Object.keys(schema.definitions) };
}

const str = { type: 'string', minLength: 1 };
const obj = { type: 'object' };
const base = { docId: str, baseRevision: { type: 'integer', minimum: 0 } };
const edit = { ...base, requestId: str };
const expect = Object.keys(base);
const write = Object.keys(edit);

export interface AgentBridge {
  tools: Tool[];
  execute(name: string, input?: Args): Promise<unknown>;
}

// One implementation for native WebMCP and same-tab automation in older browsers.
// Permission belongs to this tab and document. Never infer it from human edit mode.
export function connectAgent(
  handle: BimboSdkHandle,
  ui: { agent: HTMLButtonElement; agentPanel: HTMLElement },
  plugins: ReturnType<typeof createPlugins>,
  ready: () => boolean,
  view: () => Args,
  notify: (message: string) => void,
  name: (id: string) => string,
) {
  const b = handle.sdk;
  const tools: Tool[] = [];
  let allowed: string | null = null;
  let latest = -1;
  let version = 0;
  let native = false;
  const writable = () =>
    !!allowed && allowed === b.docId() && ready() && !document.querySelector('dialog[open]');
  const allow = el('button', 'btn');
  const status = el('div', 'summary-line');
  const hint = el('div', 'summary-line');
  const log = el('div', 'agent-log');
  const undo = el('button', 'btn', t('Undo agent change'));
  ui.agentPanel.append(status, hint, allow, log, undo);
  function paint() {
    ui.agent.setAttribute('aria-pressed', String(!!allowed));
    ui.agent.title = 'WebMCP · ' + (allowed ? t('Agent can edit this project') : t('Agent access'));
    allow.textContent = allowed ? t('Stop agent editing') : t('Allow agent editing');
    allow.disabled = !b.docId();
    allow.classList.toggle('primary-action', !allowed);
    status.textContent =
      (native ? 'WebMCP' : t('Browser SDK only')) +
      ' · ' +
      (allowed ? t('Editing enabled') : t('Read only')) +
      ' · ' +
      (b.docId() ?? '—');
    hint.textContent =
      (!native ? t('Native WebMCP is unavailable. Use window.bimbo.agent in this tab.') + ' ' : '') +
      t('Edits are saved immediately. Access ends when you switch projects or reload this tab.');
    plugins.refresh();
    undo.hidden = latest < 0;
    undo.disabled = !ready() || latest !== b.revision();
  }
  allow.onclick = () => {
    allowed = allowed ? null : b.docId();
    paint();
  };
  function guard(input: Args) {
    if (!ready() || !b.docId() || input.docId !== b.docId() || input.baseRevision !== b.revision())
      throw Error('Document or revision changed. Read bimbo_context again.');
  }
  async function change(kind: Change, input: Args, humanUndo = false) {
    guard(input);
    if (!(humanUndo && kind === Change.Undo && latest === b.revision()) && !writable())
      throw Error('Agent editing is off or paused. Only the user can enable it in WebMCP.');
    if (typeof input.requestId !== 'string' || !input.requestId.trim()) throw Error('Missing requestId');
    const before = version;
    const result = await handle.agentWrite(kind, input.requestId, input.intent, input.ops);
    const revision = Number(input.baseRevision) + 1;
    if (before === version) {
      latest = kind === Change.Undo ? -1 : revision;
      const title =
        kind === Change.Undo
          ? t('Undo')
          : kind === Change.Redo
            ? t('Redo')
            : kind === Change.Patch
              ? t('Model changes')
              : t('Agent edit');
      const text = 'WebMCP · r' + revision + ' · ' + title;
      const row = el('details');
      row.append(el('summary', '', 'r' + revision + ' · ' + title));
      const ids = [...(result.createdIds ?? []), ...(result.updatedIds ?? [])];
      const removed = result.deletedIds ?? [];
      row.append(
        el(
          'div',
          'summary-line',
          t('Written') + ' ' + ids.length + ' · ' + t('Deleted') + ' ' + removed.length,
        ),
      );
      // Large batches stay collapsed. Build their links only for an explicit review.
      row.ontoggle = () => {
        if (!row.open || row.childElementCount > 2) return;
        for (const id of ids) {
          const inspect = el('button', 'entity-link', name(id));
          inspect.append(el('small', '', id));
          inspect.title = id;
          inspect.onclick = () => {
            void b.select(id);
          };
          row.append(inspect);
        }
        for (const id of removed) row.append(el('del', '', id));
      };
      log.prepend(row);
      if (log.childElementCount > 6) log.lastChild?.remove();
      paint();
      notify(text);
    }
    return { docId: input.docId, revision, requestId: input.requestId, ...result };
  }
  undo.onclick = () => {
    void change(
      Change.Undo,
      { docId: b.docId(), baseRevision: latest, requestId: crypto.randomUUID() },
      true,
    ).catch((e) => notify(String(e)));
  };
  function add(
    name: string,
    description: string,
    properties: Args,
    required: string[],
    run: (input: Args) => unknown,
    readOnlyHint = true,
  ) {
    tools.push({
      name: 'bimbo_' + name,
      description,
      inputSchema: { type: 'object', properties, required, additionalProperties: false },
      annotations: { readOnlyHint, untrustedContentHint: true },
      async execute(input = {}) {
        try {
          if (required.some((key) => input[key] === undefined))
            throw Error('Required: ' + required.join(', '));
          return await run(input);
        } catch (error) {
          // A thrown error becomes an opaque OperationError in Chrome.
          return {
            isError: true,
            error: error instanceof Error ? error.message : String(error),
            docId: b.docId(),
            revision: b.revision(),
          };
        }
      },
    });
  }
  add(
    'context',
    'Read visible BIM project, revision, selection, tools, measurement and view. Read before editing.',
    {},
    [],
    () => ({
      docId: b.docId(),
      revision: b.revision(),
      ready: ready(),
      writable: writable(),
      selection: b.getSelection(),
      storey: b.getActiveStorey(),
      tool: b.getActiveTool(),
      ...view(),
    }),
  );
  add(
    'schema',
    'List supported intents or get one by type. Request a referenced definition by name. Set entity=true for patch entity schemas.',
    { type: str, definition: str, entity: { type: 'boolean' } },
    [],
    describe,
  );
  add(
    'query',
    'Find entities in the current document. Filter by types (PascalCase array), storeyId, parentId, nameContains, offset, limit, compact. Defaults to 50 compact rows.',
    { filter: obj },
    [],
    ({ filter }) => b.query({ compact: true, limit: 50, ...(filter as Args) }),
  );
  add('inspect', 'Read a full entity with relationships and bounds.', { id: str }, ['id'], ({ id }) =>
    b.inspect(String(id)),
  );
  add(
    'report',
    'Read diagnostics, clashes, coordination or quantities for the current model.',
    { report: { enum: ['checks', 'clashes', 'coordination', 'quantities'] } },
    ['report'],
    ({ report }) => {
      if (!b.docId()) throw Error('No document');
      switch (report) {
        case 'checks':
          return getChecks(b.docId()!);
        case 'clashes':
          return b.clashes();
        case 'coordination':
          return b.coordination();
        case 'quantities':
          return b.quantities();
        default:
          throw Error('Unknown report');
      }
    },
  );
  add(
    'plan',
    'Validate a proposed intent or batch without writing. Generated IDs are provisional.',
    { ...base, intent: obj },
    [...expect, 'intent'],
    async (input) => {
      guard(input);
      const result = (await b.plan(input.intent)) as { patch: { baseRevision: number } };
      guard(input);
      if (result.patch.baseRevision !== input.baseRevision) throw Error('Stale plan');
      return result;
    },
  );
  add(
    'commit',
    'Commit one BIM intent or {type:"batch",items:[{intent:...}]} in one revision. Supply current docId, baseRevision and unique requestId. Use bimbo_schema for fields.',
    { ...edit, intent: obj },
    [...write, 'intent'],
    (input) => change(Change.Intent, input),
    false,
  );
  add(
    'patch',
    'Apply full entities atomically. Use replaceEntities with entities keyed by ID or deleteEntities with ids. Never supply partial entities. Use a unique requestId.',
    {
      ...edit,
      ops: {
        type: 'array',
        minItems: 1,
        items: {
          type: 'object',
          properties: {
            op: { enum: ['replaceEntities', 'deleteEntities'] },
            entities: obj,
            ids: { type: 'array', items: str },
          },
          required: ['op'],
        },
      },
    },
    [...write, 'ops'],
    (input) => change(Change.Patch, input),
    false,
  );
  for (const kind of [Change.Undo, Change.Redo]) {
    add(
      kind,
      kind + ' the latest project change, including edits by others. Check revision and user intent first.',
      edit,
      write,
      (input) => change(kind, input),
      false,
    );
  }
  plugins.register(add);
  b.agent = {
    tools,
    async execute(name, input = {}) {
      const tool = tools.find((t) => t.name === name);
      if (!tool) throw Error('Unknown BIMbo tool');
      return tool.execute(input);
    },
  };
  const ctx =
    (document as Document & { modelContext?: ModelContext }).modelContext ??
    (navigator as Navigator & { modelContext?: ModelContext }).modelContext;
  if (ctx?.registerTool) {
    const controller = new AbortController();
    void Promise.all(tools.map(async (tool) => ctx.registerTool(tool, { signal: controller.signal })))
      .then(() => {
        native = true;
        paint();
      })
      .catch((err) => {
        controller.abort();
        console.warn('WebMCP registration failed', err);
      });
  }
  paint();
  return {
    paint,
    reset() {
      plugins.reset();
      version++;
      allowed = null;
      latest = -1;
      log.replaceChildren();
      paint();
    },
  };
}
