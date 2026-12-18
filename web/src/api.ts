import { language, tx } from './i18n';
import {
  decodeRenderPlanBinary,
  type InstanceMeshRef,
  type RenderLine,
  type RenderMesh,
  type RenderPlan,
  type RenderTemplate,
  type RenderTemplateInstance,
} from '../../vendor/bimbo-core/clients/viewer/src/render/bmbp';
export type {
  InstanceMeshRef,
  RenderLine,
  RenderMesh,
  RenderPlan,
  RenderTemplate,
  RenderTemplateInstance,
};
export type RenderQuality = 'interactive' | 'review' | 'export';
export type MrRenderScope = 'full' | 'changes' | 'context';
export type ActorType = 'human' | 'aiAgent' | 'pipeline';
export type GateStatus = 'pass' | 'warn' | 'fail';
export type MergeRequestStatus = 'open' | 'merged' | 'closed';
export type ReviewSource = 'ciClash' | 'ciStandard' | 'ciNorm' | 'aiReviewer' | 'human';
export type ReviewSeverity = 'blocker' | 'warning' | 'suggestion' | 'info';
export type ThreadStatus = 'open' | 'resolved';
export type ConflictKind = 'modifyModify' | 'modifyDelete' | 'addAdd';
export type ConflictChoice = 'takeOurs' | 'takeTheirs' | 'delete';
export type ArtifactKind = 'ifc43' | 'glb' | 'quantities' | 'storeySvg' | 'roomsCsv' | 'scheduleCsv' | 'normsReport' | 'normsCsv' | 'manifest' | 'model' | 'asset';
export type FamilyKind = 'static' | 'parametric';
export type FamilyParamType = 'number' | 'integer' | 'boolean';

export type Point3 = [number, number, number];

export interface Aabb3 {
  min: Point3;
  max: Point3;
}

export interface RepoRecord {
  id: string;
  slug: string;
  name: string;
  description: string;
  defaultBranch: string;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface RepoSummary extends RepoRecord {
  branchCount: number;
  commitCount: number;
  openMrCount: number;
}

export interface DirtyStatus {
  isDirty: boolean;
  added: number;
  modified: number;
  deleted: number;
  liveRevision: number;
}

export interface BranchView {
  repoId: string;
  name: string;
  headCommit: string;
  workspaceDocId: string;
  studioDocId?: string;
  protected: boolean;
  createdAtMs: number;
  updatedAtMs: number;
  dirty: DirtyStatus;
}

export interface CommitRecord {
  hash: string;
  repoId: string;
  parents: string[];
  treeHash: string;
  tree: Record<string, string>;
  roots: string[];
  format: string;
  version: string;
  author: string;
  actorType: ActorType;
  message: string;
  intentSummary?: string | null;
  entityCount: number;
  createdAtMs: number;
}

export interface RuleWaiver {
  id: string;
  ruleCode: string;
  entityId?: string | null;
  reason: string;
  approvedBy: string;
  expiresAtMs?: number | null;
  createdAtMs: number;
}

export interface NormsGateConfig {
  enabled: boolean;
  blockOnRegressions: boolean;
  blockOnBaseline: boolean;
  config?: {
    insolation?: { latitudeDeg?: number | null; longitudeDeg?: number | null; trueNorthRad?: number | null };
    fire?: { minEgressDoorWidthM?: number };
  };
}

export enum OpeningTaskStatus {
  Pending = 'pending',
  Approved = 'approved',
  Rejected = 'rejected',
  Applied = 'applied',
  Obsolete = 'obsolete',
}

export interface OpeningTaskRecord {
  id: string;
  repoId: string;
  mrNumber: number;
  mepEntityId: string;
  hostEntityId: string;
  hostKind: string;
  storeyId?: string | null;
  point: Point3;
  widthM: number;
  heightM: number;
  marginM: number;
  status: OpeningTaskStatus;
  createdBy: string;
  decidedBy?: string | null;
  comment?: string | null;
  appliedOpeningId?: string | null;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface SyncBranchResponse {
  status: 'upToDate' | 'synced' | 'conflicts';
  branch: BranchView;
  commit?: CommitRecord | null;
  conflicts: MergeConflict[];
}

export enum NormStatus {
  Pass = 'pass',
  Fail = 'fail',
  Warn = 'warn',
  NotApplicable = 'notApplicable',
  InsufficientData = 'insufficientData',
}

export interface NormFindingItem {
  domain: string;
  ruleCode: string;
  severity: NormStatus;
  title: string;
  message: string;
  entityIds: string[];
  storeyId?: string | null;
  point?: Point3 | null;
  measured?: number | null;
  limit?: number | null;
}

export interface NormsReport {
  overallStatus: NormStatus;
  methodVersion?: number;
  insolation: {
    windows: Array<{ status: NormStatus }>;
    worldSource: string;
    status: NormStatus;
    latitudeDeg: number;
    longitudeDeg: number;
  };
  keo: { spaces: Array<{ status: NormStatus }> };
  fire: { checkedEgressSpaces: number; uncheckedEgressSpaces?: number; findings: unknown[] };
  parking: { checkedZones: number; checkedRamps: number; findings: unknown[] };
  findings: NormFindingItem[];
  triangleCount: number;
}

export interface StandardsConfig {
  minStoreyHeightM: number;
  maxStoreyHeightM: number;
  minCorridorWidthM: number;
  minAreaByFunction: Record<string, number>;
  maxNewClashes: number;
  requireMepConnected: boolean;
  includeSoftDiagnostics: boolean;
  blockOnSoftDiagnostics: boolean;
  clearanceM?: number;
  worseningClashThresholdM?: number;
  blockOnlyNewStandardViolations?: boolean;
  waivers?: RuleWaiver[];
  norms?: NormsGateConfig;
}

export interface MergeRequestRecord {
  id: string;
  repoId: string;
  number: number;
  title: string;
  description: string;
  sourceBranch: string;
  targetBranch: string;
  baseCommit: string;
  headCommit: string;
  status: MergeRequestStatus;
  author: string;
  mergeCommit?: string | null;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface GateStageSummary {
  id: string;
  name: string;
  status: GateStatus;
  blocking: boolean;
}

export interface MrListItem extends MergeRequestRecord {
  gateStatus?: GateStatus | null;
  latestGates: GateStageSummary[];
  openThreadCount: number;
  unresolvedBlockerCount: number;
}

export interface GateResult {
  id: string;
  name: string;
  status: GateStatus;
  blocking: boolean;
  summary: string;
  details: unknown;
}

export interface GateRunRecord {
  id: string;
  mrId: string;
  baseCommit: string;
  headCommit: string;
  overallStatus: GateStatus;
  gates: GateResult[];
  tepDiff: TepDiff;
  deltaClashes: DeltaClashReport;
  createdAtMs: number;
}

export interface RepoPipelineRun extends GateRunRecord {
  mrNumber: number;
  mrTitle: string;
  mrStatus: MergeRequestStatus;
  sourceBranch: string;
  targetBranch: string;
}

export interface MainModelMetrics {
  headCommit: string;
  storeyCount: number;
  roomCount: number;
  entityCount: number;
  grossFloorAreaM2: number;
  residentialAreaM2: number;
  commonAreaM2: number;
  efficiencyK1: number;
  mepTotalLengthM: number;
}

export interface DiffResponse {
  baseCommit: string;
  headCommit: string;
  diff: SemanticDiff;
  tepDiff: TepDiff;
  deltaClashes: DeltaClashReport;
}

export interface FieldChange {
  path: string;
  before: unknown;
  after: unknown;
}

export interface DiffAddedItem {
  id: string;
  entityType: string;
  name: string;
  parent?: string;
  storeyId?: string | null;
  aabb?: Aabb3 | null;
  after?: unknown;
}

export interface DiffModifiedItem {
  id: string;
  entityType: string;
  name: string;
  parent?: string;
  storeyId?: string | null;
  aabb?: Aabb3 | null;
  fields: FieldChange[];
  before?: unknown;
  after?: unknown;
}

export interface DiffDeletedItem {
  id: string;
  entityType: string;
  name: string;
  parent?: string;
  storeyId?: string | null;
  aabb?: Aabb3 | null;
  before?: unknown;
}

export interface SemanticDiff {
  baseCommit?: string | null;
  headCommit: string;
  summary: {
    added: number;
    modified: number;
    deleted: number;
    unchanged: number;
  };
  added: DiffAddedItem[];
  modified: DiffModifiedItem[];
  deleted: DiffDeletedItem[];
  unchangedIds: string[];
  unchangedCount: number;
}

export interface MetricDelta {
  base: number;
  head: number;
  delta: number;
}

export interface CountDelta {
  base: number;
  head: number;
  delta: number;
}

export interface TepDiff {
  areaCoverage?: { explicitM2:MetricDelta; inferredM2:MetricDelta; unclassifiedM2:MetricDelta; conflictingM2:MetricDelta; commercialM2:MetricDelta };
  grossFloorAreaM2: MetricDelta;
  totalSpaceAreaM2: MetricDelta;
  residentialAreaM2: MetricDelta;
  commonAreaM2: MetricDelta;
  efficiencyK1: MetricDelta;
  areaByFunction: Record<string, MetricDelta>;
  rebarMassKg: MetricDelta;
  mepTotalLengthM: MetricDelta;
  roomCount: CountDelta;
  entityCount: CountDelta;
  entityCountsByType: Record<string, CountDelta>;
}

export interface ClashReport {
  kind: string;
  entityA: string;
  entityB: string;
  penetrationM: number;
  point: Point3;
}

export interface DeltaClashReport {
  newClashes: ClashReport[];
  worsenedClashes?: ClashReport[];
  resolvedClashes: ClashReport[];
  existingClashes: ClashReport[];
  baseTotal: number;
  headTotal: number;
}

export interface ReviewAnchor {
  entityIds: string[];
  point?: Point3 | null;
  storeyId?: string | null;
}

export interface ReviewComment {
  id: string;
  threadId: string;
  author: string;
  actorType: ActorType;
  body: string;
  createdAtMs: number;
}

export interface ReviewThreadRecord {
  id: string;
  mrId: string;
  source: ReviewSource;
  severity: ReviewSeverity;
  status: ThreadStatus;
  title: string;
  ruleCode?: string | null;
  botKey?: string | null;
  anchor: ReviewAnchor;
  suggestedIntent?: unknown;
  suggestedFixLabel?: string | null;
  appliedCommit?: string | null;
  comments: ReviewComment[];
  createdAtMs: number;
  updatedAtMs: number;
}

export interface MergeConflict {
  entityId: string;
  entityType: string;
  name: string;
  kind: ConflictKind;
  aabb?: Aabb3 | null;
  base?: unknown;
  ours?: unknown;
  theirs?: unknown;
}

export interface MergeCheckInfo {
  canMerge: boolean;
  lcaCommit?: string | null;
  conflicts: MergeConflict[];
  blockedReasons: string[];
}

export interface RoomRow {
  id: string;
  name: string;
  number?: string;
  ifcGlobalId: string;
  function: string;
  building: string;
  section: string;
  storey: string;
  zones: { name: string; unitCode?: string }[];
  createdPhase: string;
  demolishedPhase: string;
  height: number;
  baseOffset: number;
  unheated: boolean;
  areaM2: number;
}

export interface MrDetailResponse {
  draftRevision?: number;
  roomChanges: { id: string; before: RoomRow | null; after: RoomRow | null; outlineChanged: boolean }[];
  repo: RepoRecord;
  mr: MergeRequestRecord;
  latestGateRun?: GateRunRecord | null;
  diff: SemanticDiff;
  tepDiff: TepDiff;
  deltaClashes?: DeltaClashReport;
  threads: ReviewThreadRecord[];
  mergeCheck: MergeCheckInfo;
  sourceWorkspaceDocId: string | null;
  targetDirty: DirtyStatus;
  sourceDirty: DirtyStatus;
  evaluationMode: string;
}

export interface RepoDetailResponse {
  automaticChecks: boolean;
  repo: RepoRecord;
  branches: BranchView[];
  recentCommits: CommitRecord[];
  standards: StandardsConfig;
  openMrCount: number;
  pipelineCount: number;
  totalCommitCount: number;
  artifactCount: number;
  libraryFamilyCount: number;
  mainMetrics?: MainModelMetrics | null;
}

export interface BuildArtifactRecord {
  id: string;
  repoId: string;
  commitHash: string;
  branchName?: string | null;
  mrNumber?: number | null;
  gateRunId?: string | null;
  kind: ArtifactKind;
  label: string;
  filename: string;
  contentType: string;
  sha256: string;
  sizeBytes: number;
  createdBy: string;
  createdAtMs: number;
}

export interface AssetRecord {
  sha256: string;
  name: string;
  description: string;
  format: string;
  contentType: string;
  sizeBytes: number;
  tags: string[];
  createdBy: string;
  createdAtMs: number;
}

export interface FamilyParamDef {
  key: string;
  label: string;
  paramType: FamilyParamType;
  unit?: string | null;
  min?: number | null;
  max?: number | null;
  step?: number | null;
  defaultValue: unknown;
  description: string;
}

export interface SolidPrim {
  kind: 'box' | 'cylinder' | 'sphere' | 'extrude';
  min?: Point3;
  max?: Point3;
  base?: Point3;
  radius?: number;
  height?: number;
  axis?: Point3;
  center?: Point3;
  materialId?: string | null;
}

export interface ShapeAsset {
  kind: 'primitives' | 'meshRef' | 'brepRef';
  items?: SolidPrim[];
  sha256?: string;
  format?: string;
  bboxMin?: Point3;
  bboxMax?: Point3;
}

export interface ConnectorDef {
  id: string;
  position: Point3;
  direction: Point3;
  domain: string;
  flow: string;
}

export interface LibraryMaterialSpec {
  id: string;
  name: string;
  category: string;
  color: string;
  opacity: number;
}

export interface FamilyRecord {
  id: string;
  slug: string;
  name: string;
  description: string;
  category: string;
  hosting: string;
  kind: FamilyKind;
  version: string;
  ifcClassHint?: string | null;
  tags: string[];
  assetSha256?: string | null;
  paramsSchema: FamilyParamDef[];
  definition: unknown;
  createdBy: string;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface EvaluatedFamily {
  familyId: string;
  familySlug: string;
  typeId: string;
  typeName: string;
  category: string;
  hosting: string;
  ifcClassHint?: string | null;
  shape: ShapeAsset;
  connectors: ConnectorDef[];
  requiredMaterials: LibraryMaterialSpec[];
  resolvedParams: Record<string, unknown>;
  bbox: Aabb3;
  metrics: Record<string, unknown>;
}

export interface FamilyUpdate {
  types: {typeId:string;name:string;version:string;count:number}[];
  token?:string;
  revision?:number;
  instances?:{id:string;name:string;storey:string}[];
  before?:{name:string;bbox?:Aabb3;ports:number};
  after?:{name:string;bbox?:Aabb3;ports:number};
  diagnostics?:{message:string}[];
  appliedRevision?:number;
}

export interface FamilyPreviewResponse {
  family: FamilyRecord;
  evaluated: EvaluatedFamily;
  intentBatch: unknown;
}

export interface InstantiateFamilyResponse {
  branch: BranchView;
  familyTypeId: string;
  instanceId: string;
  revision: number;
  commit?: CommitRecord | null;
  evaluated: EvaluatedFamily;
}

export interface CommitDetailResponse {
  commit: CommitRecord;
  summary: {
    buildings: Array<{
      id: string;
      name: string;
      storeys: Array<{ id: string; name: string; elevation: number; height: number }>;
    }>;
  };
}

async function fetchJson<T>(url: string, init?: RequestInit): Promise<T> {
  const resp = await fetch(url, init);
  if (!resp.ok) {
    let msg = `${resp.status} ${resp.statusText}`;
    try {
      const body = (await resp.json()) as { code?: string; message?: string };
      if (body.code === 'REVISION_CONFLICT' && url.endsWith('/branches/commit')) {
        msg = tx('The draft has changed since you opened this page. Review it before committing.');
      } else if (body.message) {
        msg = body.code ? `${body.code}: ${body.message}` : body.message;
      }
    } catch {
      // ignore non-json error body
    }
    throw new Error(msg);
  }
  return (await resp.json()) as T;
}

export const api = {
  seedPlumbingDemo: () =>
    fetchJson<{ repo: RepoRecord; message: string }>('/factory/api/v1/demo/seed', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ plumbing: true }),
    }),

  listRepos: () => fetchJson<RepoSummary[]>('/factory/api/v1/repos'),

  createRepo: (payload: { slug: string; name: string; description: string; author?: string }) =>
    fetchJson<{ repo: RepoRecord }>('/factory/api/v1/repos', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  getRepo: (slug: string) =>
    fetchJson<RepoDetailResponse>(`/factory/api/v1/repos/${encodeURIComponent(slug)}`),

  putStandards: (slug: string, cfg: StandardsConfig) =>
    fetchJson<StandardsConfig>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/standards`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(cfg),
    }),

  listWaivers: (slug: string) =>
    fetchJson<RuleWaiver[]>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/standards/waivers`),

  addWaiver: (
    slug: string,
    payload: { ruleCode: string; entityId?: string | null; reason: string; approvedBy?: string },
  ) =>
    fetchJson<RuleWaiver[]>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/standards/waivers`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  deleteWaiver: (slug: string, waiverId: string) =>
    fetchJson<RuleWaiver[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/standards/waivers/${encodeURIComponent(waiverId)}`,
      { method: 'DELETE' },
    ),

  syncBranch: (slug: string, payload: { branch: string; target?: string; author?: string; expectedRevision?: number }) =>
    fetchJson<SyncBranchResponse>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches/sync`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  getCommitNorms: (slug: string, hashOrRef: string) =>
    fetchJson<NormsReport>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${encodeURIComponent(hashOrRef)}/norms`,
    ),

  createBranch: (slug: string, payload: { name: string; fromRef: string; fromWorkspaceRevision?: number }) =>
    fetchJson<BranchView>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  resetBranch: (slug: string, branch: string, expectedRevision: number) =>
    fetchJson<BranchView>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches/reset`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ branch, expectedRevision }),
    }),

  deleteBranch: async (slug: string, branch: string): Promise<void> => {
    const resp = await fetch(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches`, {
      method: 'DELETE',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ branch }),
    });
    if (!resp.ok) {
      let msg = `${resp.status} ${resp.statusText}`;
      try {
        const body = (await resp.json()) as { code?: string; message?: string };
        if (body.message) {
          msg = body.code ? `${body.code}: ${body.message}` : body.message;
        }
      } catch {
        // ignore non-json error body
      }
      throw new Error(msg);
    }
  },

  designRefs: (slug:string)=>fetchJson<[string,string][]>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/design`),
  design: (slug: string, query: Record<string,unknown>, source: Record<string,unknown>) =>
    fetchJson<unknown>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/design`, {
      method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({query,...source})
    }),

  listCommits: (slug: string, refName?: string, limit = 60) => {
    const qs = new URLSearchParams({ limit: String(limit) });
    if (refName && refName.trim()) {
      qs.set('ref', refName.trim());
    }
    return fetchJson<CommitRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits?${qs.toString()}`,
    );
  },

  diffRefs: (slug: string, base: string, head: string) => {
    const qs = new URLSearchParams({ base, head });
    return fetchJson<DiffResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/diff?${qs.toString()}`,
    );
  },

  listRepoPipelines: (slug: string, limit = 50) =>
    fetchJson<RepoPipelineRun[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/pipelines?limit=${limit}`,
    ),

  createCommit: (slug: string, payload: { branch: string; message: string; author: string; expectedRevision?: number; expectedHeadCommit?: string }) =>
    fetchJson<CommitRecord>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches/commit`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  getCommit: (slug: string, hash: string) =>
    fetchJson<CommitDetailResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${encodeURIComponent(hash)}`,
    ),

  getCommitRenderPlan: (slug: string, hash: string) =>
    fetchJson<RenderPlan>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${encodeURIComponent(hash)}/render-plan?spaces=true&grid=true`,
    ),

  getCommitRenderPlanBinary: async (
    slug: string,
    hash: string,
    opts?: {
      spaces?: boolean;
      grid?: boolean;
      openings?: boolean;
      v?: number;
      quality?: RenderQuality;
      signal?: AbortSignal;
    },
  ): Promise<RenderPlan> => {
    const query = new URLSearchParams({
      spaces: String(opts?.spaces ?? true),
      grid: String(opts?.grid ?? true),
      openings: String(opts?.openings ?? true),
      binary: 'true',
      v: String(opts?.v ?? 2),
      quality: opts?.quality ?? 'review',
    });
    const response = await fetch(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/commits/${encodeURIComponent(hash)}/render-plan?${query}`,
      opts?.signal ? { signal: opts.signal } : undefined,
    );
    if (!response.ok) {
      const error = await response.json().catch(() => null);
      throw new Error(error?.message ?? `${tx("3D loading error")} (${response.status})`);
    }
    return decodeRenderPlanBinary(await response.arrayBuffer());
  },

  listMrs: (slug: string) =>
    fetchJson<MrListItem[]>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs`),

  createMr: (
    slug: string,
    payload: { title: string; description: string; sourceBranch: string; targetBranch: string; author: string },
  ) =>
    fetchJson<MrDetailResponse>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  getMr: (slug: string, num: number, preview = false, compact = false) =>
    fetchJson<MrDetailResponse>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}?preview=${preview}&compact=${compact}`),

  listMrPipelines: (slug: string, num: number, limit = 20) =>
    fetchJson<GateRunRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/pipelines?limit=${limit}`,
    ),

  getMrRenderPlan: async (
    slug: string,
    num: number,
    side: 'base' | 'head',
    review: MrDetailResponse,
    opts?: {
      spaces?: boolean;
      grid?: boolean;
      openings?: boolean;
      binary?: boolean;
      v?: number;
      quality?: RenderQuality;
      scope?: MrRenderScope;
      signal?: AbortSignal;
    },
  ): Promise<RenderPlan> => {
    const binary = opts?.binary ?? true;
    const query = new URLSearchParams({
      side,
      spaces: String(opts?.spaces ?? true),
      grid: String(opts?.grid ?? true),
      expectedBaseCommit: review.mr.baseCommit,
      expectedHeadCommit: review.mr.headCommit,
      expectedMode: review.evaluationMode,
    });
    if (opts?.openings !== undefined) query.set('openings', String(opts.openings));
    if (opts?.scope) query.set('scope', opts.scope);
    if (binary) {
      query.set('binary', 'true');
      query.set('v', String(opts?.v ?? 2));
      query.set('quality', opts?.quality ?? 'review');
    } else {
      if (opts?.v !== undefined) query.set('v', String(opts.v));
      if (opts?.quality !== undefined) query.set('quality', opts.quality);
    }
    if (review.draftRevision !== undefined) {
      query.set('expectedDraftRevision', String(review.draftRevision));
    }
    const response = await fetch(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/render-plan?${query}`,
      opts?.signal ? { signal: opts.signal } : undefined,
    );
    if (!response.ok) {
      const error = await response.json().catch(() => null);
      throw new Error(error?.message ?? `${tx("3D loading error")} (${response.status})`);
    }
    if (!binary) {
      return (await response.json()) as RenderPlan;
    }
    return decodeRenderPlanBinary(await response.arrayBuffer());
  },

  setMrStatus: (slug: string, num: number, status: 'open' | 'closed') =>
    fetchJson<MrDetailResponse>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/status`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ status }),
    }),

  checkMr: (slug: string, num: number) =>
    fetchJson<MrDetailResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/check`,
      { method: 'POST' },
    ),

  createThread: (
    slug: string,
    num: number,
    payload: {
      title: string;
      body: string;
      author: string;
      severity: ReviewSeverity;
      anchor: ReviewAnchor;
    },
  ) =>
    fetchJson<ReviewThreadRecord>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/threads`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  addComment: (slug: string, num: number, threadId: string, payload: { body: string; author: string }) =>
    fetchJson<ReviewThreadRecord>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/threads/${encodeURIComponent(threadId)}/comments`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  resolveThread: (slug: string, num: number, threadId: string, resolved: boolean) =>
    fetchJson<ReviewThreadRecord>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/threads/${encodeURIComponent(threadId)}/resolve`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ resolved }),
      },
    ),

  applyThreadFix: (slug: string, num: number, threadId: string) =>
    fetchJson<MrDetailResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/threads/${encodeURIComponent(threadId)}/apply-fix`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ actor: 'reviewer-ui' }),
      },
    ),

  applyAllFixes: (slug: string, num: number) =>
    fetchJson<MrDetailResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/apply-all-fixes`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ actor: 'reviewer-ui' }),
      },
    ),

  listOpeningTasks: (slug: string, num: number) =>
    fetchJson<OpeningTaskRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/opening-tasks`,
    ),

  generateOpeningTasks: (slug: string, num: number, payload: { marginM?: number; actor?: string } = {}) =>
    fetchJson<OpeningTaskRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/opening-tasks/generate`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  decideOpeningTask: (
    slug: string,
    num: number,
    taskId: string,
    payload: { status: OpeningTaskStatus; decidedBy?: string; comment?: string },
  ) =>
    fetchJson<OpeningTaskRecord>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/opening-tasks/${encodeURIComponent(taskId)}/decision`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  applyOpeningTasks: (slug: string, num: number, payload: { actor?: string; commit?: boolean } = {}) =>
    fetchJson<{ appliedCount: number; tasks: OpeningTaskRecord[]; commit?: CommitRecord | null }>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/opening-tasks/apply`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  mergeMr: (
    slug: string,
    num: number,
    payload: { author?: string; conflictResolutions?: Record<string, ConflictChoice>; expectedHeadCommit: string; expectedBaseCommit: string },
  ) =>
    fetchJson<{ mergeCommit: CommitRecord; detail: MrDetailResponse }>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/mrs/${num}/merge`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  listRepoArtifacts: (
    slug: string,
    opts?: { kind?: ArtifactKind; mrNumber?: number; gateRunId?: string; limit?: number },
  ) => {
    const qs = new URLSearchParams();
    if (opts?.kind) qs.set('kind', opts.kind);
    if (opts?.mrNumber !== undefined) qs.set('mrNumber', String(opts.mrNumber));
    if (opts?.gateRunId) qs.set('gateRunId', opts.gateRunId);
    if (opts?.limit !== undefined) qs.set('limit', String(opts.limit));
    const qStr = qs.toString();
    return fetchJson<BuildArtifactRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/artifacts${qStr ? `?${qStr}` : ''}`,
    );
  },

  buildRepoArtifacts: (slug: string, payload: { ref?: string; actor?: string }) =>
    fetchJson<BuildArtifactRecord[]>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/artifacts/build`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),

  artifactDownloadUrl: (slug: string, artifactId: string) =>
    `/factory/api/v1/repos/${encodeURIComponent(slug)}/artifacts/${encodeURIComponent(artifactId)}/download`,

  listAssets: () => fetchJson<AssetRecord[]>('/factory/api/v1/assets'),

  uploadAsset: (
    params: { name: string; format: string; description?: string; tags?: string; createdBy?: string },
    file: Blob,
  ) => {
    const qs = new URLSearchParams({
      name: params.name,
      format: params.format,
    });
    if (params.description) qs.set('description', params.description);
    if (params.tags) qs.set('tags', params.tags);
    if (params.createdBy) qs.set('createdBy', params.createdBy);
    return fetchJson<AssetRecord>(`/factory/api/v1/assets?${qs.toString()}`, {
      method: 'POST',
      body: file,
    });
  },

  assetDownloadUrl: (sha256: string) =>
    `/factory/api/v1/assets/${encodeURIComponent(sha256)}/download`,

  listFamilies: () => fetchJson<FamilyRecord[]>('/factory/api/v1/library/families'),

  getFamily: (id: string) =>
    fetchJson<FamilyRecord>(`/factory/api/v1/library/families/${encodeURIComponent(id)}`),

  createFamily: (payload: {
    slug: string;
    name: string;
    description: string;
    category: string;
    hosting?: string;
    assetSha256: string;
    bboxMin: Point3;
    bboxMax: Point3;
    version?: string;
    ifcClassHint?: string;
    tags?: string[];
  }) =>
    fetchJson<FamilyRecord>('/factory/api/v1/library/families', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    }),

  familyVersions: (id:string)=>fetchJson<FamilyRecord[]>(`/factory/api/v1/library/families/${encodeURIComponent(id)}/versions`),
  publishFamily: (id:string, payload:Record<string,unknown>)=>
    fetchJson<FamilyRecord>(`/factory/api/v1/library/families/${encodeURIComponent(id)}/versions`,{
      method:'POST', headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)
    }),
  updateFamily: (slug:string, payload:Record<string,unknown>)=>
    fetchJson<FamilyUpdate>(`/factory/api/v1/repos/${encodeURIComponent(slug)}/branches/update-family`,{
      method:'POST', headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)
    }),

  previewFamily: (id: string, params: Record<string, unknown> = {}, version?:string) =>
    fetchJson<FamilyPreviewResponse>(
      `/factory/api/v1/library/families/${encodeURIComponent(id)}/preview`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ params, version }),
      },
    ),

  instantiateFamily: (
    slug: string,
    payload: {
      branch: string;
      familyId: string;
      version?:string;
      params: Record<string, unknown>;
      storeyId: string;
      position: Point3;
      rotationDeg?: number;
      name?: string;
      actor?: string;
      commit?: boolean;
      commitMessage?: string;
    },
  ) =>
    fetchJson<InstantiateFamilyResponse>(
      `/factory/api/v1/repos/${encodeURIComponent(slug)}/branches/instantiate-family`,
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      },
    ),
};

export function studioUrl(
  docId: string,
  opts?: { repo?: string; branch?: string; mr?: number; readonly?: boolean },
): string {
  const qs = new URLSearchParams({ doc: docId, lang: language });
  if (opts?.repo) qs.set('repo', opts.repo);
  if (opts?.branch) qs.set('branch', opts.branch);
  if (opts?.mr !== undefined) qs.set('mr', String(opts.mr));
  if (opts?.readonly) qs.set('readonly', '1');
  return `/studio/?${qs.toString()}`;
}
