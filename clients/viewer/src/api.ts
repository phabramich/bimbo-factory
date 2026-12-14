export type Point3 = [number, number, number];

export interface Aabb3 {
  min: Point3;
  max: Point3;
}

export interface DocumentSummary {
  id: string;
  name: string;
  revision: number;
  entityCount: number;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface StoreyOverview {
  id: string;
  name: string;
  sectionId?: string | null;
  elevation: number;
  height: number;
  countsByType: Record<string, number>;
}

export interface SectionOverview {
  id: string;
  name: string;
  sectionCode?: string | null;
  storeys: StoreyOverview[];
  gridAxisCount: number;
  zoneCount: number;
}

export interface BuildingOverview {
  id: string;
  name: string;
  sections: SectionOverview[];
  storeys: StoreyOverview[];
  gridAxisCount: number;
  zoneCount: number;
}

export interface DocumentSummaryView {
  docId: string;
  name: string;
  revision: number;
  countsByType: Record<string, number>;
  sectionCount: number;
  zoneCount: number;
  buildings: BuildingOverview[];
  worldAabb: Aabb3 | null;
}

export interface RenderMesh {
  entityId: string;
  entityType: string;
  name: string;
  buildingId: string | null;
  storeyId: string | null;
  materialId: string | null;
  color: string;
  opacity: number;
  doubleSided?: boolean;
  positions: Point3[] | Float32Array;
  normals: Point3[] | Float32Array;
  indices: number[] | Uint32Array;
  aabb: Aabb3;
}

export interface RenderLine {
  entityId: string;
  entityType: string;
  label: string;
  buildingId: string | null;
  start: Point3;
  end: Point3;
  color: string;
}

export interface InstanceMeshRef {
  entityId: string;
  sha256: string;
  format: string;
  transform: number[];
  mirrored: boolean;
  materialOverrideColor?: string | null;
  bbox: Aabb3;
}

export interface RenderPlan {
  revision: number;
  meshes: RenderMesh[];
  instances?: InstanceMeshRef[];
  lines: RenderLine[];
  worldAabb: Aabb3 | null;
  baseRevision?: number;
  affectedEntityIds?: string[];
}

export interface RenderPlanDiff extends RenderPlan {
  baseRevision: number;
  affectedEntityIds: string[];
}

export interface RenderPlanOptions {
  storeyIds?: string[];
  spaces?: boolean;
  openings?: boolean;
  grid?: boolean;
  phaseId?: string;
  includeRebar?: boolean;
  maxChordErr?: number;
  sinceRevision?: number;
}

export type ClashKind =
  | 'mepStructural'
  | 'mepArchitectural'
  | 'mepMep'
  | 'structuralArchitectural'
  | 'architecturalArchitectural'
  | 'structuralStructural';

export interface ClashReport {
  kind: ClashKind;
  entityA: string;
  entityB: string;
  penetrationM: number;
  point: Point3;
}

export interface ClashesResponse {
  revision: number;
  docId: string;
  clearanceM: number;
  total: number;
  clashes: ClashReport[];
}

export interface QuantityReport {
  docId: string;
  revision: number;
  asOfPhaseId?: string | null;
  totalGrossFloorAreaM2: number;
  totalSpaceAreaM2: number;
  massVolumeByUsage: Record<string, number>;
  rebarMassKg: number;
  entityCounts: Record<string, number>;
}

export interface CompactEntity {
  id: string;
  type: string;
  name: string;
  parent: string | null;
  mark?: string;
  typeId?: string;
  aabb?: Aabb3;
}

export interface EntityRecord {
  id: string;
  type: string;
  name: string;
  parent: string | null;
  [key: string]: unknown;
}

export interface PhaseEntity extends EntityRecord {
  type: 'Phase';
  order: number;
  kind: string;
}

export interface QueryResult<T = CompactEntity> {
  revision: number;
  total: number;
  items: T[];
}

export interface InspectResult {
  revision: number;
  entity: EntityRecord;
  aabb: Aabb3 | null;
  parent: EntityRecord | null;
  children: EntityRecord[];
  typeEntity: EntityRecord | null;
  instanceIds: string[];
}

export interface ChangeSet {
  docId: string;
  requestId: string;
  revision: number;
  actor: string;
  kind: 'commit' | 'undo' | 'redo';
  transaction: unknown;
}

export type WsServerMessage =
  | { type: 'snapshot'; docId: string; model: { revision: number } }
  | {
      type: 'changeSet';
      docId: string;
      changeSet: ChangeSet;
      invalidatedIds: string[];
    }
  | { type: 'resyncRequired'; docId: string; currentRevision: number }
  | { type: 'pong' }
  | { type: 'error'; code: string; message: string };

export type WsConnectionStatus = 'connecting' | 'connected' | 'disconnected';

async function fetchJson<T>(url: string, init?: RequestInit): Promise<T> {
  const resp = await fetch(url, init);
  if (!resp.ok) {
    let detail = `${resp.status} ${resp.statusText}`;
    try {
      const errBody = (await resp.json()) as { message?: string; code?: string };
      if (errBody.message) {
        detail = errBody.code ? `${errBody.code}: ${errBody.message}` : errBody.message;
      }
    } catch {
      // ignore non-JSON error body
    }
    throw new Error(detail);
  }
  return (await resp.json()) as T;
}

export function assetUrl(sha256: string): string {
  return `/api/assets/${encodeURIComponent(sha256)}`;
}

export function createDocument(name:string): Promise<DocumentSummary> {
  return fetchJson('/api/v1/docs', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({name})});
}

export async function listDocs(): Promise<DocumentSummary[]> {
  return fetchJson<DocumentSummary[]>('/api/v1/docs');
}

export async function getSummary(docId: string): Promise<DocumentSummaryView> {
  return fetchJson<DocumentSummaryView>(
    `/api/v1/docs/${encodeURIComponent(docId)}/summary`,
  );
}

export class HttpStatusError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

function buildRenderPlanQuery(opts: RenderPlanOptions): string {
  const params = new URLSearchParams();
  if (opts.storeyIds && opts.storeyIds.length > 0) {
    params.set('storeyIds', opts.storeyIds.join(','));
  }
  if (opts.spaces !== undefined) {
    params.set('spaces', String(opts.spaces));
  }
  if (opts.openings !== undefined) {
    params.set('openings', String(opts.openings));
  }
  if (opts.grid !== undefined) {
    params.set('grid', String(opts.grid));
  }
  if (opts.phaseId) {
    params.set('phaseId', opts.phaseId);
  }
  if (opts.includeRebar !== undefined) {
    params.set('includeRebar', String(opts.includeRebar));
  }
  if (opts.maxChordErr !== undefined) {
    params.set('maxChordErr', String(opts.maxChordErr));
  }
  if (opts.sinceRevision !== undefined) {
    params.set('sinceRevision', String(opts.sinceRevision));
  }
  const qs = params.toString();
  return qs ? `?${qs}` : '';
}

interface BinaryMeshHeader {
  entityId: string;
  entityType: string;
  name: string;
  buildingId?: string | null;
  storeyId?: string | null;
  materialId?: string | null;
  color: string;
  opacity: number;
  doubleSided?: boolean;
  aabb?: Aabb3;
  posByteOffset: number;
  posFloatCount: number;
  normByteOffset: number;
  normFloatCount: number;
  idxByteOffset: number;
  idxCount: number;
}

interface BinaryPlanHeader {
  docId?: string;
  revision: number;
  baseRevision?: number;
  affectedEntityIds?: string[];
  bbox: Aabb3 | null;
  instances?: InstanceMeshRef[];
  gridLines?: RenderLine[];
  spaces?: unknown[];
  meshes: BinaryMeshHeader[];
}

export function parseRenderPlanBinary(buffer: ArrayBuffer): RenderPlan {
  if (buffer.byteLength < 12) {
    throw new Error('Invalid BMBP payload: shorter than 12 bytes');
  }
  const magic = new Uint8Array(buffer, 0, 4);
  if (
    magic[0] !== 0x42 ||
    magic[1] !== 0x4d ||
    magic[2] !== 0x42 ||
    magic[3] !== 0x50
  ) {
    throw new Error('Invalid BMBP magic header');
  }
  const view = new DataView(buffer);
  const version = view.getUint32(4, true);
  if (version !== 1) {
    throw new Error(`Unsupported BMBP version: ${version}`);
  }
  const jsonLen = view.getUint32(8, true);
  const binStart = 12 + jsonLen;
  if (binStart > buffer.byteLength) {
    throw new Error('Invalid BMBP payload: JSON header truncated');
  }

  const jsonBytes = new Uint8Array(buffer, 12, jsonLen);
  const header = JSON.parse(
    new TextDecoder().decode(jsonBytes),
  ) as BinaryPlanHeader;

  const meshes: RenderMesh[] = header.meshes.map((mh) => {
    const positions = new Float32Array(
      buffer,
      binStart + mh.posByteOffset,
      mh.posFloatCount,
    );
    const normals = new Float32Array(
      buffer,
      binStart + mh.normByteOffset,
      mh.normFloatCount,
    );
    const indices = new Uint32Array(
      buffer,
      binStart + mh.idxByteOffset,
      mh.idxCount,
    );

    let aabb = mh.aabb;
    if (!aabb) {
      if (positions.length >= 3) {
        const min: Point3 = [positions[0]!, positions[1]!, positions[2]!];
        const max: Point3 = [positions[0]!, positions[1]!, positions[2]!];
        for (let i = 3; i < positions.length; i += 3) {
          const x = positions[i]!;
          const y = positions[i + 1]!;
          const z = positions[i + 2]!;
          if (x < min[0]) min[0] = x;
          if (y < min[1]) min[1] = y;
          if (z < min[2]) min[2] = z;
          if (x > max[0]) max[0] = x;
          if (y > max[1]) max[1] = y;
          if (z > max[2]) max[2] = z;
        }
        aabb = { min, max };
      } else {
        aabb = { min: [0, 0, 0], max: [0, 0, 0] };
      }
    }

    return {
      entityId: mh.entityId,
      entityType: mh.entityType,
      name: mh.name,
      buildingId: mh.buildingId ?? null,
      storeyId: mh.storeyId ?? null,
      materialId: mh.materialId ?? null,
      color: mh.color,
      opacity: mh.opacity,
      doubleSided: mh.doubleSided ?? true,
      positions,
      normals,
      indices,
      aabb,
    };
  });

  return {
    revision: header.revision,
    meshes,
    instances: header.instances ?? [],
    lines: header.gridLines ?? [],
    worldAabb: header.bbox ?? null,
    baseRevision: header.baseRevision,
    affectedEntityIds: header.affectedEntityIds,
  };
}

export async function fetchRenderPlanBinary(
  docId: string,
  opts: RenderPlanOptions,
): Promise<RenderPlan> {
  const suffix = buildRenderPlanQuery(opts);
  const resp = await fetch(
    `/api/v1/docs/${encodeURIComponent(docId)}/render-plan.bin${suffix}`,
  );
  if (!resp.ok) {
    throw new HttpStatusError(
      resp.status,
      `Binary RenderPlan failed (${resp.status} ${resp.statusText})`,
    );
  }
  const buffer = await resp.arrayBuffer();
  return parseRenderPlanBinary(buffer);
}

export async function fetchRenderPlanDiffBinary(
  docId: string,
  sinceRevision: number,
  opts: RenderPlanOptions,
): Promise<RenderPlanDiff> {
  const suffix = buildRenderPlanQuery({ ...opts, sinceRevision });
  const resp = await fetch(
    `/api/v1/docs/${encodeURIComponent(docId)}/render-plan-diff.bin${suffix}`,
  );
  if (!resp.ok) {
    throw new HttpStatusError(
      resp.status,
      `Binary RenderPlan diff failed (${resp.status} ${resp.statusText})`,
    );
  }
  const buffer = await resp.arrayBuffer();
  const plan = parseRenderPlanBinary(buffer);
  if (
    typeof plan.baseRevision !== 'number' ||
    !Array.isArray(plan.affectedEntityIds)
  ) {
    throw new Error('Invalid BMBP diff: missing baseRevision/affectedEntityIds');
  }
  return plan as RenderPlanDiff;
}

export async function getRenderPlan(
  docId: string,
  opts: RenderPlanOptions,
): Promise<RenderPlan> {
  const suffix = buildRenderPlanQuery(opts);
  return fetchJson<RenderPlan>(
    `/api/v1/docs/${encodeURIComponent(docId)}/render-plan${suffix}`,
  );
}

export async function getClashes(
  docId: string,
  clearance = 0,
): Promise<ClashesResponse> {
  const params = new URLSearchParams({ clearance: String(clearance) });
  return fetchJson<ClashesResponse>(
    `/api/v1/docs/${encodeURIComponent(docId)}/clashes?${params.toString()}`,
  );
}

export async function getQuantities(
  docId: string,
  phaseId?: string,
): Promise<QuantityReport> {
  const params = new URLSearchParams();
  if (phaseId) {
    params.set('phaseId', phaseId);
  }
  const qs = params.toString();
  const suffix = qs ? `?${qs}` : '';
  return fetchJson<QuantityReport>(
    `/api/v1/docs/${encodeURIComponent(docId)}/quantities${suffix}`,
  );
}

export async function inspectEntity(
  docId: string,
  entityId: string,
): Promise<InspectResult> {
  return fetchJson<InspectResult>(
    `/api/v1/docs/${encodeURIComponent(docId)}/entities/${encodeURIComponent(entityId)}?parent=true&children=true&type=true&instances=true`,
  );
}

export class RevisionChanged extends Error {}

async function queryPages<T>(docId: string, filter: Record<string, unknown>): Promise<QueryResult<T>> {
  const items: T[] = [];
  let revision: number | undefined;
  while (true) {
    const page = await fetchJson<QueryResult<T>>(
      '/api/v1/docs/' + encodeURIComponent(docId) + '/query',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ...filter, offset: items.length, limit: 1000 }),
      },
    );
    if (revision !== undefined && page.revision !== revision) throw new RevisionChanged();
    revision = page.revision;
    items.push(...page.items);
    if (items.length >= page.total || page.items.length === 0) return { ...page, items };
  }
}

export function presentationCatalog(docId: string) {
  return queryPages<EntityRecord>(docId, { types: ['Site', 'Material'], compact: false });
}

export function queryAllCompactEntities(docId: string, asOfPhaseId?: string) {
  return queryPages<CompactEntity>(docId, { compact: true, asOfPhaseId });
}

export async function queryPhases(docId: string) {
  const result = await queryPages<PhaseEntity>(docId, { types: ['Phase'], compact: false });
  result.items.sort((a,b) => a.order - b.order);
  return result;
}

export async function getStoreySvg(
  docId: string,
  storeyId: string,
  opts: {
    width?: number;
    height?: number;
    grid?: boolean;
    spaces?: boolean;
    labels?: boolean;
    phase?: string;
    working?: boolean;
    style?: 'drafting' | 'standard';
  } = {},
): Promise<string> {
  const params = new URLSearchParams();
  if (opts.working) params.set('working','true');
  if (opts.phase) params.set('phase',opts.phase);
  if (opts.style) params.set('style', opts.style);
  params.set('width', String(opts.width ?? 1200));
  params.set('height', String(opts.height ?? 800));
  params.set('grid', String(opts.grid ?? true));
  params.set('spaces', String(opts.spaces ?? true));
  params.set('labels', String(opts.labels ?? true));
  const resp = await fetch(
    `/api/v1/docs/${encodeURIComponent(docId)}/storeys/${encodeURIComponent(storeyId)}/svg?${params.toString()}`,
  );
  if (!resp.ok) {
    throw new Error(`SVG request failed (${resp.status})`);
  }
  return resp.text();
}

export interface WsClientCallbacks {
  onStatusChange: (status: WsConnectionStatus) => void;
  onSnapshot: (docId: string, revision: number) => void;
  onChangeSet: (docId: string, revision: number, invalidatedIds: string[]) => void;
  onResyncRequired: (docId: string, currentRevision: number) => void;
  onError: (code: string, message: string) => void;
}

export class BimboWsClient {
  private ws: WebSocket | null = null;
  private docId: string | null = null;
  private reconnectDelayMs = 500;
  private reconnectTimer: number | null = null;
  private pingTimer: number | null = null;
  private disposed = false;
  private readonly callbacks: WsClientCallbacks;

  constructor(callbacks: WsClientCallbacks) {
    this.callbacks = callbacks;
  }

  connect(): void {
    if (this.disposed) return;
    if (
      this.ws &&
      (this.ws.readyState === WebSocket.OPEN ||
        this.ws.readyState === WebSocket.CONNECTING)
    ) {
      return;
    }

    this.clearReconnectTimer();
    this.callbacks.onStatusChange('connecting');

    const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const url = `${proto}//${window.location.host}/ws`;
    const ws = new WebSocket(url);
    this.ws = ws;

    ws.addEventListener('open', () => {
      if (this.ws !== ws || this.disposed) return;
      this.reconnectDelayMs = 500;
      this.callbacks.onStatusChange('connected');
      if (this.docId) {
        this.send({ type: 'subscribe', docId: this.docId });
      }
      this.startPing();
    });

    ws.addEventListener('message', (event) => {
      if (this.ws !== ws || typeof event.data !== 'string') return;
      try {
        const msg = JSON.parse(event.data) as WsServerMessage;
        switch (msg.type) {
          case 'snapshot':
            this.callbacks.onSnapshot(msg.docId, msg.model.revision);
            break;
          case 'changeSet':
            this.callbacks.onChangeSet(
              msg.docId,
              msg.changeSet.revision,
              msg.invalidatedIds ?? [],
            );
            break;
          case 'resyncRequired':
            this.callbacks.onResyncRequired(msg.docId, msg.currentRevision);
            break;
          case 'error':
            this.callbacks.onError(msg.code, msg.message);
            break;
          case 'pong':
            break;
        }
      } catch {
        // ignore malformed WS frames
      }
    });

    ws.addEventListener('close', () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.stopPing();
      this.callbacks.onStatusChange('disconnected');
      if (!this.disposed) {
        this.scheduleReconnect();
      }
    });

    ws.addEventListener('error', () => {
      if (this.ws !== ws) return;
      ws.close();
    });
  }

  subscribe(docId: string | null): void {
    const prev = this.docId;
    if (prev === docId) return;
    if (prev && this.ws?.readyState === WebSocket.OPEN) {
      this.send({ type: 'unsubscribe', docId: prev });
    }
    this.docId = docId;
    if (docId && this.ws?.readyState === WebSocket.OPEN) {
      this.send({ type: 'subscribe', docId });
    }
  }

  dispose(): void {
    this.disposed = true;
    this.clearReconnectTimer();
    this.stopPing();
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
  }

  private send(payload: unknown): void {
    if (this.ws?.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(payload));
    }
  }

  private startPing(): void {
    this.stopPing();
    this.pingTimer = window.setInterval(() => {
      this.send({ type: 'ping' });
    }, 25_000);
  }

  private stopPing(): void {
    if (this.pingTimer !== null) {
      window.clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
  }

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private scheduleReconnect(): void {
    this.clearReconnectTimer();
    const delay = this.reconnectDelayMs;
    this.reconnectDelayMs = Math.min(this.reconnectDelayMs * 2, 15_000);
    this.reconnectTimer = window.setTimeout(() => {
      this.connect();
    }, delay);
  }
}

export interface RoomRow {
  bound?: boolean;
  id: string;
  name: string;
  number?: string;
  storeyId: string;
  function: string;
  height: number;
  areaM2: number;
  unheated: boolean;
  zones: { id: string; name: string; kind: string; unitCode?: string; color?: string }[];
}

export interface SystemRow {
  id: string;
  name: string;
  domain: string;
  color: string;
  sourceInstanceId?: string;
  specs?: Record<string, string | number>;
  connectedComponents: string[][];
  segmentIds: string[];
  equipmentIds: string[];
  lengthM: number;
  electricalLoadVa?: number;
  componentCount: number;
  openEndIds: string[];
  runs: { kind: string; typeId: string; name: string; count: number; lengthM: number }[];
}

export interface EquipmentRow {
  id: string;
  name: string;
  category: string;
  storeyId?: string;
  ports: { id: string; domain: string; flow: string; worldPosition?: Point3; occupied: boolean }[];
}

export interface Coordination {
  equipment: EquipmentRow[];
  structuralIds: string[];
  revision: number;
  systems: SystemRow[];
  rooms: RoomRow[];
}

export interface Diagnostic {
  severity: string;
  code: string;
  entityIds: string[];
  message: string;
}

export function getCoordination(docId: string, phaseId?: string): Promise<Coordination> {
  const suffix = phaseId ? '?' + new URLSearchParams({ phaseId }) : '';
  return fetchJson(`/api/v1/docs/${encodeURIComponent(docId)}/coordination${suffix}`);
}

export function getChecks(docId: string): Promise<{ revision: number; diagnostics: Diagnostic[] }> {
  return fetchJson(`/api/v1/docs/${encodeURIComponent(docId)}/check`);
}

export function getNorms(docId: string): Promise<unknown> {
  return fetchJson(`/api/v1/docs/${encodeURIComponent(docId)}/norms`);
}
