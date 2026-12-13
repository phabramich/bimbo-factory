import type { BimboSdk } from '../sdk';
import { t } from '../i18n';
import { el } from '../tools/helpers';
import { identifier, Kind, type Values } from './definition';
import { type Entry, type Library } from './library';
import { examples } from './examples';
import type { Run } from './runtime';

export type Register = (
  name: string,
  description: string,
  properties: Values,
  required: string[],
  execute: (args: Values) => unknown,
  readOnlyHint?: boolean,
) => void;

interface Host {
  sdk: BimboSdk;
  library: Library;
  ready: () => boolean;
  canOpen: () => boolean;
  open: (entry: Entry, values?: unknown) => void;
  run: (entry: Entry, action: string, values: unknown, show: boolean) => Promise<Run>;
  libraryChanged: (id: string) => void;
  active: () => unknown;
}

const str = { type: 'string', minLength: 1 };
const base = { docId: str, baseRevision: { type: 'integer', minimum: 0 } };
const target = { ...base, id: str };
const obj = { type: 'object' };
const bool = { type: 'boolean' };
const guide = {
  workflow:
    'List/get, then install a new tool or send the complete edited plugin with expectedVersion. Save personally with save:true. Run previews without applying. Read bimbo_context before each operation.',
  fields:
    '{id,label,type,default?,group?,tab?,when?:{field,equals},min?,max?,step?,options?:string[],plane?,coordinate?}. Fields may be empty. entity gives ID or null. point gives world [x,y,z] or null, XY/XZ/YZ at coordinate (metres), free if plane omitted. Sliders need min/max. Untabbed fields/actions stay visible.',
  kinds: Object.values(Kind),
  actions:
    '{id,label,tab?,code}. Code is a JavaScript async function BODY, no imports, UI, fetch or storage. values holds the form. bim contains bimbo_context including selection ID, storey and camera. Each click uses a fresh VM.',
  reads: [
    'await bim.query({types:["Wall"],compact:false,limit:100,offset:0}) -> {items,total,revision}',
    'await bim.inspect(id) -> {entity,parent,children,...}',
    'await bim.report("coordination" | "quantities" | "checks" | "clashes")',
  ],
  result:
    'Return {message?:string, metrics?:[{label,value}], rows?:[{label,value,id?}], set?:{fieldId:newValue}, lines?:[[[x,y,z],...]], intent?:{type,...}}. Values in rows must be string/number. Rows with id focus an element. Use bimbo_schema to construct one intent or batch. All fields are optional. No write APIs inside JS.',
  limits:
    '32 fields, 12 actions, 32 reads per run, 1000 entities per page, 500 result rows, 32 MiB heap, 10s total. ID starts with a letter and uses letters, digits, underscore or hyphen. sample- prefix reserved.',
  example: { ...examples[0], id: 'room-analysis' },
};

export function authoring(host: Host, panel: HTMLElement) {
  const grant = el('button', 'btn');
  const help = el(
    'p',
    'summary-line',
    t('Allow this tab to manage personal tools. Model editing is a separate permission.'),
  );
  let doc: string | null = null;
  let generation = 0;
  const enabled = () => !!doc && doc === host.sdk.docId();
  const canManage = () => enabled() && host.ready() && !document.querySelector('dialog[open]');
  function paint() {
    grant.textContent = enabled() ? t('Stop managing tools') : t('Allow tool creation');
    grant.setAttribute('aria-pressed', String(enabled()));
    grant.disabled = !host.sdk.docId();
  }
  grant.onclick = () => {
    generation++;
    doc = enabled() ? null : host.sdk.docId();
    paint();
  };
  function guard(input: Values, write = false) {
    const epoch = generation;
    const check = () => {
      if (
        !host.ready() ||
        !host.sdk.docId() ||
        input.docId !== host.sdk.docId() ||
        input.baseRevision !== host.sdk.revision()
      )
        throw Error('Read bimbo_context again. The project or revision changed.');
      if (write && (epoch !== generation || !canManage()))
        throw Error('Tool authoring is off or paused. The user can enable it in WebMCP.');
    };
    check();
    return check;
  }
  function register(add: Register) {
    const lib = host.library;
    panel.append(el('hr'), el('strong', '', t('My tools')), help, grant);
    paint();
    add(
      'plugin_guide',
      'Learn to code BIMbo plugins with custom side menus, JS analysis, model picking and intent previews. Read first.',
      {},
      [],
      () => structuredClone(guide),
    );
    add(
      'plugin_list',
      'List examples, session tools, personal plugins, authoring permission and current form.',
      {},
      [],
      () => ({ canManage: canManage(), plugins: lib.list(), active: host.active() }),
    );
    add(
      'plugin_get',
      'Read a complete plugin definition, including code, scope and version for editing or copying.',
      { id: str },
      ['id'],
      (i) => structuredClone(lib.get(identifier(i.id))),
    );
    add(
      'plugin_install',
      'Create or update a custom JS tool. See bimbo_plugin_guide. Requires user tool permission. Defaults to session. Pass save:true for personal storage. An update requires expectedVersion.',
      {
        ...base,
        plugin: {
          type: 'object',
          properties: {
            id: str,
            title: str,
            description: str,
            fields: { type: 'array', items: obj },
            actions: {
              type: 'array',
              items: {
                type: 'object',
                properties: { id: str, label: str, code: str, tab: str },
                required: ['id', 'label', 'code'],
              },
            },
          },
          required: ['id', 'title', 'fields', 'actions'],
        },
        save: bool,
        show: bool,
        expectedVersion: str,
      },
      [...Object.keys(base), 'plugin'],
      async (i) => {
        const entry = await lib.install(
          i.plugin,
          i.expectedVersion === undefined ? undefined : String(i.expectedVersion),
          i.save === true,
          guard(i, true),
        );
        const shown = i.show !== false && host.canOpen();
        if (shown) host.open(entry);
        else host.libraryChanged(entry.plugin.id);
        return { id: entry.plugin.id, scope: entry.scope, version: entry.version, shown };
      },
      false,
    );
    add(
      'plugin_open',
      'Show a tool in the side menu with optional initial field values.',
      { ...target, values: obj },
      Object.keys(target),
      (i) => {
        guard(i);
        if (!host.canOpen()) throw Error('Finish the current tool first.');
        host.open(lib.get(identifier(i.id)), i.values);
        return host.active();
      },
      false,
    );
    add(
      'plugin_run',
      'Run a plugin action without writing the model. Optional show:true displays the output. Returns result.intent and a plan for review. An authorized agent can submit that intent separately via bimbo_commit with this same baseRevision.',
      { ...target, action: str, values: obj, show: bool },
      [...Object.keys(target), 'action'],
      (i) => {
        guard(i);
        return host.run(lib.get(identifier(i.id)), identifier(i.action), i.values, i.show === true);
      },
      false,
    );
    add(
      'plugin_remove',
      'Remove one personal or session tool by ID and exact version. Requires user tool permission. Never deletes model entities.',
      { ...target, expectedVersion: str },
      [...Object.keys(target), 'expectedVersion'],
      (i) => {
        guard(i, true);
        lib.remove(identifier(i.id), String(i.expectedVersion));
        host.libraryChanged(String(i.id));
        return { removed: i.id };
      },
      false,
    );
  }
  return {
    register,
    paint,
    reset() {
      doc = null;
      generation++;
      paint();
    },
  };
}
