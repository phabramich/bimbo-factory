import { t as tx } from './i18n';
import type { WorkPlane } from './snapping';
import { Change, type AgentBridge } from './webmcp';
import {
  getClashes,
  getCoordination,
  type Coordination,
  getQuantities,
  inspectEntity,
  type ClashesResponse,
  type InspectResult,
  type Point3,
  type QuantityReport,
} from './api';
import { review } from './forms';
import type { BimViewport, PreviewLine, PreviewMesh } from './viewport';

export type { PreviewLine, PreviewMesh } from './viewport';

export interface ActiveStoreyInfo {
  id: string;
  elevation: number;
}

export function isReviewTool(id: string) {
  return id === 'select' || id === 'pan' || id === 'tape';
}

export interface BimboToolInfo {
  id: string;
  label: string;
  hotkey?: string;
  hint?: string;
}

export interface BimboTool extends BimboToolInfo {
  onActivate?: (selectionId?: string) => void | Promise<void>;
  historyStep?: (redo: boolean) => boolean;
  onDeactivate?: () => void;
  onKeyDown?: (e: KeyboardEvent) => void;
  onSelectionChange?: (entityId: string | null) => void;
  renderOptions?: (container: HTMLElement) => void;
}

export interface BimboSdkContext {
  hasBoundRooms?: () => boolean;
  getDocId: () => string | null;
  getRevision: () => number;
  getSelection: () => string | null;
  getActiveStorey: () => ActiveStoreyInfo | null;
  select: (entityId: string | null) => Promise<void>;
  refresh: (assumeModelChanged?: boolean) => Promise<void>;
  viewport: BimViewport;
  canEdit?: () => boolean;
  onWrite?: (revision: number, direction: number) => void;
  onToolsChange?: () => void;
  onActiveToolChange?: (id: string, tool: BimboTool) => void;
  onStatus?: (text: string) => void;
}

export interface BimboSdk {
  agent?: AgentBridge;
  canEdit: () => boolean;
  docId: () => string | null;
  revision: () => number;
  getSelection: () => string | null;
  select: (entityId: string | null) => Promise<void>;
  onSelectionChange: (cb: (entityId: string | null) => void) => () => void;
  getActiveStorey: () => ActiveStoreyInfo | null;
  review: (title: string, detail: string) => Promise<boolean>;
  plan: (intent: unknown) => Promise<unknown>;
  commit: (intent: unknown, requestId?: string) => Promise<unknown>;
  undo: (requestId?: string) => Promise<unknown>;
  redo: (requestId?: string) => Promise<unknown>;
  query: (filter?: Record<string, unknown>) => Promise<unknown>;
  inspect: (id: string) => Promise<InspectResult>;
  clashes: (clearance?: number) => Promise<ClashesResponse>;
  coordination: (phaseId?: string) => Promise<Coordination>;
  quantities: (phaseId?: string) => Promise<QuantityReport>;
  pickEntity: () => Promise<string | null>;
  measure: (start?: Point3, end?: Point3, complete?: boolean) => void;
  pickPoint: (
    plane?: number | WorkPlane,
    onHover?: (pt: Point3) => void,
    draft?: Point3[],
  ) => Promise<Point3 | null>;
  cancelPick: () => void;
  setPreview: (meshes: PreviewMesh[]) => void;
  setPreviewLines: (lines: PreviewLine[]) => void;
  clearPreview: () => void;
  showStatus: (text: string) => void;
  registerTool: (tool: BimboTool) => void;
  setActiveTool: (id: string, selectionId?: string) => void;
  getActiveTool: () => string;
  listTools: () => BimboToolInfo[];
}

declare global {
  interface Window {
    bimbo?: BimboSdk;
  }
}

async function postJson(url: string, body: unknown): Promise<unknown> {
  const resp = await fetch(url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  const text = await resp.text();
  let parsed: unknown = null;
  if (text.length > 0) {
    try {
      parsed = JSON.parse(text);
    } catch {
      parsed = text;
    }
  }
  if (!resp.ok) {
    const msg =
      typeof parsed === 'object' &&
      parsed !== null &&
      'message' in parsed &&
      typeof (parsed as { message: unknown }).message === 'string'
        ? (parsed as { message: string }).message
        : `${resp.status} ${resp.statusText}`;
    const errors = (parsed as { errors?: { message?: string }[] } | null)?.errors;
    const detail = errors
      ?.slice(0, 3)
      .map((e) => e.message)
      .filter(Boolean)
      .join(' ');
    throw new Error(
      resp.status === 409 ? tx('Project changed. Reopen this edit on the latest revision.') : detail || msg,
    );
  }
  return parsed;
}

function requireDocId(ctx: BimboSdkContext): string {
  const id = ctx.getDocId();
  if (!id) {
    throw new Error(tx('No active document selected'));
  }
  return id;
}

function makeRequestId(provided?: string): string {
  if (provided && provided.length > 0) return provided;
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `sdk-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

export function commitIntent(id: string, revision: number, intent: unknown, requestId?: string) {
  return postJson('/api/v1/docs/' + encodeURIComponent(id) + '/commit/intent', {
    requestId: makeRequestId(requestId),
    baseRevision: revision,
    actor: 'sdk',
    intent,
  });
}

interface ChangeSummary {
  createdIds?: string[];
  updatedIds?: string[];
  deletedIds?: string[];
  status?: string;
}
interface AgentResponse {
  compiled?: ChangeSummary;
  changeSet?: { transaction: { ops: { entities?: Record<string, unknown>; ids?: string[] }[] } };
}

export interface BimboSdkHandle {
  sdk: BimboSdk;
  agentWrite: (kind: Change, requestId: string, intent?: unknown, ops?: unknown) => Promise<ChangeSummary>;
  notifySelectionChange: (entityId: string | null) => void;
  getTool: (id: string) => BimboTool | undefined;
  handleKeyDown: (e: KeyboardEvent) => void;
}

export function createBimboSdk(ctx: BimboSdkContext): BimboSdkHandle {
  const tools = new Map<string, BimboTool>();
  const selectionListeners = new Set<(entityId: string | null) => void>();
  let activeToolId = 'select';
  let activationSeq = 0;

  const writable = () => ctx.canEdit?.() ?? true;
  const available = (id: string) => writable() || isReviewTool(id);
  let writing = false;
  async function write<T>(direction: number, send: (id: string, base: number) => Promise<T>, agent = false) {
    if (!agent && !writable()) throw Error(tx('Choose Edit model to make changes.'));
    if (writing) throw Error(tx('Please wait for the previous change.'));
    const id = requireDocId(ctx),
      base = ctx.getRevision();
    writing = true;
    try {
      const result = await send(id, base);
      if (id === ctx.getDocId()) {
        if (!agent) ctx.onWrite?.(base + 1, direction);
        await ctx.refresh(true);
      }
      return result;
    } finally {
      writing = false;
    }
  }

  const setActiveTool = (id: string, selectionId?: string): void => {
    if (selectionId !== undefined && selectionId !== ctx.getSelection()) return;
    const next = tools.get(id);
    if (!next || !available(id) || (id === activeToolId && id !== 'select')) return;
    const prev = tools.get(activeToolId);
    activationSeq += 1;
    const mySeq = activationSeq;

    ctx.viewport.cancelPick();
    ctx.viewport.clearPreview();
    if (prev && prev.id !== id) {
      prev.onDeactivate?.();
    }
    activeToolId = id;
    ctx.onStatus?.(next.hint ?? next.label);
    ctx.onActiveToolChange?.(id, next);

    Promise.resolve(next.onActivate?.(selectionId)).catch((err) => {
      if (mySeq === activationSeq) {
        ctx.onStatus?.(`${next.label} error: ${err instanceof Error ? err.message : String(err)}`);
      }
    });
  };

  const sdk: BimboSdk = {
    canEdit: writable,
    docId: () => ctx.getDocId(),
    revision: () => ctx.getRevision(),
    getSelection: () => ctx.getSelection(),
    select: (entityId) => ctx.select(entityId),

    onSelectionChange: (cb) => {
      selectionListeners.add(cb);
      return () => {
        selectionListeners.delete(cb);
      };
    },

    getActiveStorey: () => ctx.getActiveStorey(),

    review: async (title, detail) => {
      const doc = ctx.getDocId(),
        rev = ctx.getRevision(),
        seq = activationSeq;
      if (!writable() || !(await review(title, detail))) return false;
      if (seq !== activationSeq || doc !== ctx.getDocId() || rev !== ctx.getRevision() || !writable())
        throw Error(tx('Project changed. Review the placement again.'));
      return true;
    },
    plan: (intent) => {
      const id = requireDocId(ctx);
      return postJson(`/api/v1/docs/${encodeURIComponent(id)}/plan`, {
        intent,
      });
    },

    commit: (intent, requestId) => write(0, async (id, base) => {
      if (ctx.hasBoundRooms?.()) {
        const plan = await sdk.plan(intent) as {
          patch: { baseRevision: number };
          spaceChanges?: { id: string; name: string; beforeM2: number; afterM2: number }[];
        };
        if (plan.patch.baseRevision !== base || id !== ctx.getDocId()) throw Error(tx('Model changed. Select again.'));
        if (plan.spaceChanges?.length) {
          const changes = plan.spaceChanges.map(r => `${r.name} (${r.id})  ${r.beforeM2.toFixed(2)} → ${r.afterM2.toFixed(2)} м²`);
          if (!await sdk.review('Изменятся границы помещений', changes.join(' · '))) throw Error('Изменение отменено');
        }
        if (id !== ctx.getDocId() || base !== ctx.getRevision() || !writable()) throw Error(tx('Model changed. Select again.'));
      }
      return commitIntent(id, base, intent, requestId);
    }),
    undo: (requestId) =>
      write(-1, (id, baseRevision) =>
        postJson('/api/v1/docs/' + encodeURIComponent(id) + '/undo', {
          requestId: makeRequestId(requestId),
          baseRevision,
          actor: 'sdk',
        }),
      ),
    redo: (requestId) =>
      write(1, (id, baseRevision) =>
        postJson('/api/v1/docs/' + encodeURIComponent(id) + '/redo', {
          requestId: makeRequestId(requestId),
          baseRevision,
          actor: 'sdk',
        }),
      ),

    query: (filter = {}) => {
      const id = requireDocId(ctx);
      return postJson(`/api/v1/docs/${encodeURIComponent(id)}/query`, filter);
    },

    inspect: (entityId) => inspectEntity(requireDocId(ctx), entityId),
    clashes: (clearance = 0) => getClashes(requireDocId(ctx), clearance),
    coordination: (phaseId) => getCoordination(requireDocId(ctx), phaseId),
    quantities: (phaseId) => getQuantities(requireDocId(ctx), phaseId),

    pickEntity: () => ctx.viewport.pickEntity(),
    measure: (a, b, done) => ctx.viewport.measure(a, b, done),
    pickPoint: (plane, onHover, draft) => ctx.viewport.pickPoint(plane, onHover, draft),
    cancelPick: () => ctx.viewport.cancelPick(),
    setPreview: (meshes) => ctx.viewport.setPreview(meshes),
    setPreviewLines: (lines) => ctx.viewport.setPreviewLines(lines),
    clearPreview: () => ctx.viewport.clearPreview(),
    showStatus: (text) => ctx.onStatus?.(text),

    registerTool: (tool) => {
      tools.set(tool.id, tool);
      ctx.onToolsChange?.();
    },

    setActiveTool,
    getActiveTool: () => activeToolId,
    listTools: () =>
      Array.from(tools.values()).map(({ id, label, hotkey, hint }) => ({
        id,
        label,
        hotkey,
        hint,
      })),
  };

  window.bimbo = sdk;

  const notifySelectionChange = (entityId: string | null): void => {
    const active = tools.get(activeToolId);
    active?.onSelectionChange?.(entityId);
    for (const cb of selectionListeners) {
      cb(entityId);
    }
  };

  const handleKeyDown = (e: KeyboardEvent): void => {
    const target = e.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === 'INPUT' ||
        target.tagName === 'TEXTAREA' ||
        target.tagName === 'SELECT' ||
        target.isContentEditable)
    ) {
      return;
    }

    const active = tools.get(activeToolId);
    active?.onKeyDown?.(e);
    if (e.defaultPrevented) return;

    if (e.key === 'Escape' && activeToolId !== 'select' && tools.has('select')) {
      e.preventDefault();
      setActiveTool('select');
      return;
    }

    if (!e.metaKey && !e.ctrlKey && !e.altKey && e.key.length === 1) {
      const upper = e.code.startsWith('Key') ? e.code.slice(3) : e.key.toUpperCase();
      for (const tool of tools.values()) {
        if (available(tool.id) && tool.hotkey && tool.hotkey.toUpperCase() === upper) {
          e.preventDefault();
          setActiveTool(tool.id);
          return;
        }
      }
    }
  };

  return {
    sdk,
    // Internal handle only. The WebMCP adapter checks its own permission and
    // expected document/revision synchronously before entering this write lock.
    agentWrite: (kind, requestId, intent, ops) =>
      write(
        0,
        async (id, baseRevision) => {
          const body =
            kind === Change.Patch
              ? { transaction: { id: requestId, baseRevision, ops } }
              : { baseRevision, intent: kind === Change.Intent ? intent : undefined };
          const result = (await postJson('/api/v1/docs/' + encodeURIComponent(id) + '/' + kind, {
            requestId,
            actor: 'webmcp',
            ...body,
          })) as AgentResponse;
          if (result.compiled) return result.compiled;
          const changes = result.changeSet?.transaction.ops ?? [];
          return {
            status: 'committed',
            updatedIds: changes.flatMap((op) => Object.keys(op.entities ?? {})),
            deletedIds: changes.flatMap((op) => op.ids ?? []),
          };
        },
        true,
      ),
    notifySelectionChange,
    getTool: (id) => tools.get(id),
    handleKeyDown,
  };
}
