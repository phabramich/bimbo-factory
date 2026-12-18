import { tx } from '../i18n';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import {
  BatchedSceneRenderer,
  type BatchStyleOverride,
} from '../../../vendor/bimbo-core/clients/viewer/src/render/batchedScene';
import { loadTemplate, placeInstance, releaseObjects } from './reviewAssets';
import type {
  Aabb3,
  InstanceMeshRef,
  Point3,
  RenderMesh,
  RenderPlan,
  RenderTemplate,
  RenderTemplateInstance,
  ReviewSeverity,
  SemanticDiff,
  ThreadStatus,
} from '../api';

THREE.Object3D.DEFAULT_UP.set(0, 0, 1);

export type DiffViewMode = 'diff' | 'head' | 'base';
export type ClipAxis = 'x' | 'y' | 'z';
export type DisciplineKey = 'arch' | 'struct' | 'mep' | 'spaces';
export type ContextPlanLoader = (signal: AbortSignal) => Promise<RenderPlan>;

export interface LoadDiffOptions {
  preserveCamera?: boolean;
  contextLoader?: ContextPlanLoader;
}

export interface SelectedEntityInfo {
  entityId: string;
  entityType: string;
  name: string;
  point: Point3;
  discipline?: DisciplineKey;
}

export interface MeasureResult {
  points: Point3[];
  dist3d?: number;
  distXY?: number;
  distZ?: number;
}

export interface ViewportPin {
  id: string;
  label: string;
  title: string;
  severity: ReviewSeverity;
  status: ThreadStatus;
  point: Point3;
  entityIds: string[];
}

interface FlyAnim {
  startPos: THREE.Vector3;
  endPos: THREE.Vector3;
  startTarget: THREE.Vector3;
  endTarget: THREE.Vector3;
  startMs: number;
  durationMs: number;
}

interface BatchedPlanSource {
  templates?: RenderTemplate[];
  meshes: Array<{ mesh: RenderMesh; style?: BatchStyleOverride }>;
  templateInstances: Array<{ inst: RenderTemplateInstance; style?: BatchStyleOverride }>;
}

interface DiffEntityMeta {
  entityType: string;
  name: string;
}

const GEOM_TOL = 1e-5;
const MATRIX_TOL = 1e-4;

const CONTEXT_STYLE: BatchStyleOverride = {
  color: '#cbd5e1',
  opacity: 0.1,
  groupTag: 'context',
  frontSideOnly: true,
  rough: 0.85,
  castShadow: false,
};

const SOLID_MODEL_STYLE: BatchStyleOverride = {
  castShadow: false,
};

function classifyDiscipline(entityType: string): DisciplineKey {
  const t = entityType.toLowerCase();
  if (t.includes('space') || t.includes('zone')) return 'spaces';
  if (t.includes('mep')) return 'mep';
  if (
    t === 'column' ||
    t === 'beam' ||
    t === 'foundation' ||
    t === 'footing' ||
    t === 'brace' ||
    t === 'truss'
  ) {
    return 'struct';
  }
  return 'arch';
}

function extendBounds(bounds: Map<string, THREE.Box3>, id: string, aabb: Aabb3): void {
  const box = bounds.get(id) ?? new THREE.Box3();
  box.expandByPoint(new THREE.Vector3(...aabb.min)).expandByPoint(new THREE.Vector3(...aabb.max));
  bounds.set(id, box);
}

function samePositions(a: Point3[] | Float32Array, b: Point3[] | Float32Array): boolean {
  if (a instanceof Float32Array && b instanceof Float32Array) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (Math.abs(a[i]! - b[i]!) > GEOM_TOL) return false;
    }
    return true;
  }
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      const pa = a[i]!;
      const pb = b[i]!;
      if (
        Math.abs(pa[0] - pb[0]) > GEOM_TOL ||
        Math.abs(pa[1] - pb[1]) > GEOM_TOL ||
        Math.abs(pa[2] - pb[2]) > GEOM_TOL
      ) {
        return false;
      }
    }
    return true;
  }
  const lenA = a instanceof Float32Array ? a.length : a.length * 3;
  const lenB = b instanceof Float32Array ? b.length : b.length * 3;
  if (lenA !== lenB) return false;
  for (let i = 0; i < lenA; i++) {
    const va = a instanceof Float32Array ? a[i]! : a[Math.floor(i / 3)]![i % 3]!;
    const vb = b instanceof Float32Array ? b[i]! : b[Math.floor(i / 3)]![i % 3]!;
    if (Math.abs(va - vb) > GEOM_TOL) return false;
  }
  return true;
}

function sameIndices(
  a: number[] | Uint16Array | Uint32Array,
  b: number[] | Uint16Array | Uint32Array,
): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function sameGeometry(a: RenderMesh, b: RenderMesh): boolean {
  if (a.color !== b.color || Math.abs(a.opacity - b.opacity) > GEOM_TOL) return false;
  return samePositions(a.positions, b.positions) && sameIndices(a.indices, b.indices);
}

function sameTransform(a: number[] | Float32Array, b: number[] | Float32Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (Math.abs(a[i]! - b[i]!) > MATRIX_TOL) return false;
  }
  return true;
}

class TemplateComparator {
  private readonly baseTemplates = new Map<number, RenderTemplate>();
  private readonly headTemplates = new Map<number, RenderTemplate>();
  private readonly pairCache = new Map<string, boolean>();

  constructor(basePlan: RenderPlan, headPlan: RenderPlan) {
    for (const t of basePlan.templates ?? []) this.baseTemplates.set(t.id, t);
    for (const t of headPlan.templates ?? []) this.headTemplates.set(t.id, t);
  }

  sameInstance(a: RenderTemplateInstance, b: RenderTemplateInstance): boolean {
    if (a.color !== b.color || Math.abs(a.opacity - b.opacity) > GEOM_TOL) return false;
    if (!sameTransform(a.transform, b.transform)) return false;

    const baseTmpl = this.baseTemplates.get(a.templateId);
    const headTmpl = this.headTemplates.get(b.templateId);
    if (!baseTmpl || !headTmpl) return a.templateId === b.templateId;

    const cacheKey = `${baseTmpl.id}:${headTmpl.id}`;
    let same = this.pairCache.get(cacheKey);
    if (same === undefined) {
      same =
        samePositions(baseTmpl.positions, headTmpl.positions) &&
        sameIndices(baseTmpl.indices, headTmpl.indices);
      this.pairCache.set(cacheKey, same);
    }
    return same;
  }
}

function populateBatchedRenderer(
  renderer: BatchedSceneRenderer,
  sources: BatchedPlanSource[],
): void {
  renderer.clear();
  const combinedTemplates: RenderTemplate[] = [];
  const combinedMeshes: RenderMesh[] = [];
  const combinedInsts: RenderTemplateInstance[] = [];
  const meshStyles = new Map<RenderMesh, BatchStyleOverride | undefined>();
  const instStyles = new Map<RenderTemplateInstance, BatchStyleOverride | undefined>();

  for (const src of sources) {
    const idMap = new Map<number, number>();
    for (const tmpl of src.templates ?? []) {
      const mappedId = combinedTemplates.length;
      idMap.set(tmpl.id, mappedId);
      combinedTemplates.push(mappedId === tmpl.id ? tmpl : { ...tmpl, id: mappedId });
    }
    for (const item of src.meshes) {
      combinedMeshes.push(item.mesh);
      meshStyles.set(item.mesh, item.style);
    }
    for (const item of src.templateInstances) {
      const mappedTmplId = idMap.get(item.inst.templateId);
      if (mappedTmplId === undefined) continue;
      const inst =
        mappedTmplId === item.inst.templateId
          ? item.inst
          : { ...item.inst, templateId: mappedTmplId };
      combinedInsts.push(inst);
      instStyles.set(inst, item.style);
    }
  }

  if (combinedTemplates.length === 0 && combinedMeshes.length === 0 && combinedInsts.length === 0) {
    return;
  }

  if (combinedTemplates.length > 0) {
    renderer.registerTemplates(combinedTemplates);
  }
  renderer.prepare(
    { meshes: combinedMeshes, templateInstances: combinedInsts },
    (m) => meshStyles.get(m),
    (inst) => instStyles.get(inst),
  );
  for (const m of combinedMeshes) {
    renderer.addMesh(m, meshStyles.get(m));
  }
  for (const inst of combinedInsts) {
    renderer.addTemplateInstance(inst, instStyles.get(inst));
  }
  renderer.updateBounds();
}

function releasePlacedGlbGroup(grp: THREE.Group): void {
  const resources = new Set<THREE.BufferGeometry | THREE.Material | THREE.Texture>();
  for (const placed of grp.children) {
    const isFallback = Boolean(placed.userData?.fallback);
    placed.traverse((obj) => {
      if (!(obj instanceof THREE.Mesh || obj instanceof THREE.Line || obj instanceof THREE.Points)) {
        return;
      }
      if (isFallback) resources.add(obj.geometry);
      for (const mat of Array.isArray(obj.material) ? obj.material : [obj.material]) {
        resources.add(mat);
        for (const value of Object.values(mat)) {
          if (value instanceof THREE.Texture) resources.add(value);
        }
      }
    });
  }
  for (const resource of resources) resource.dispose();
  grp.clear();
}

export class DiffViewport {
  private readonly container: HTMLElement;
  private readonly pinLayer: HTMLElement;
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene: THREE.Scene;
  private readonly camera: THREE.PerspectiveCamera;
  private readonly controls: OrbitControls;
  private readonly clipPlane: THREE.Plane;
  private clipEnabled = false;

  private readonly diffRenderer = new BatchedSceneRenderer({
    castShadow: false,
    receiveShadow: false,
    defaultGroupTag: 'diff',
  });
  private readonly contextRenderer = new BatchedSceneRenderer({
    castShadow: false,
    receiveShadow: false,
    defaultGroupTag: 'context',
  });
  private baseOnlyRenderer: BatchedSceneRenderer | null = null;
  private headOnlyRenderer: BatchedSceneRenderer | null = null;
  private baseOnlyBuilt = false;
  private headOnlyBuilt = false;

  private readonly diffMarkersGroup = new THREE.Group();
  private readonly addedGlbGroup = new THREE.Group();
  private readonly modifiedGlbGroup = new THREE.Group();
  private readonly deletedGlbGroup = new THREE.Group();
  private readonly ghostGlbGroup = new THREE.Group();
  private readonly contextGlbGroup = new THREE.Group();
  private readonly headOnlyGlbGroup = new THREE.Group();
  private readonly baseOnlyGlbGroup = new THREE.Group();
  private readonly linesGroup = new THREE.Group();
  private readonly highlightGroup = new THREE.Group();
  private readonly measureGroup = new THREE.Group();
  private gridHelper: THREE.GridHelper | null = null;

  private viewMode: DiffViewMode = 'diff';
  private showGhost = true;
  private showContext = false;
  private showPins = true;
  private disciplineVis: Record<DisciplineKey, boolean> = {
    arch: true,
    struct: true,
    mep: true,
    spaces: true,
  };

  private pins: ViewportPin[] = [];
  private pinElements: Array<{ pin: ViewportPin; el: HTMLButtonElement; line: HTMLElement }> = [];
  private activePinId: string | null = null;
  private readonly lastPinView = new THREE.Matrix4();
  private pinsDirty = false;
  private onPinClick: ((pin: ViewportPin) => void) | null = null;

  private placePinMode = false;
  private onPlacePin: ((point: Point3, entityId: string | null) => void) | null = null;
  private measureMode = false;
  private measurePoints: Point3[] = [];
  private onMeasure: ((res: MeasureResult) => void) | null = null;
  private onSelectEntity: ((info: SelectedEntityInfo | null) => void) | null = null;
  private onWorldBoundsChange: (() => void) | null = null;
  private pointerDownPos = { x: 0, y: 0 };

  private highlighted: string[] = [];
  private readonly headBounds = new Map<string, THREE.Box3>();
  private readonly baseBounds = new Map<string, THREE.Box3>();
  private readonly diffMetaById = new Map<string, DiffEntityMeta>();

  private baseChangesPlan: RenderPlan | null = null;
  private headChangesPlan: RenderPlan | null = null;
  private contextPlan: RenderPlan | null = null;
  private contextLoader: ContextPlanLoader | null = null;
  private contextLoadPromise: Promise<void> | null = null;
  private contextController: AbortController | null = null;

  private addedIds = new Set<string>();
  private modifiedIds = new Set<string>();
  private deletedIds = new Set<string>();
  private affectedEntityIds = new Set<string>();
  private headLineIds = new Set<string>();

  private assetRequest?: AbortController;
  private readonly glbTemplatePromises = new Map<string, Promise<THREE.Group | null>>();
  private readonly loadedGlbTemplates = new Set<THREE.Group>();
  private readonly loadedAssetShas = new Set<string>();
  private readonly missingAssets = new Set<string>();
  private readonly outsideAssets = new Set<string>();
  private lastAssetStatus = '';

  private sceneGeneration = 0;
  private pendingFitAll = false;
  private hasRealWorldBox = false;
  private worldBox: THREE.Box3 | null = null;
  private readonly changeBox = new THREE.Box3();
  private flyAnim: FlyAnim | null = null;
  private animId = 0;
  private resizeObs: ResizeObserver;

  constructor(
    container: HTMLElement,
    pinLayer: HTMLElement,
    private readonly assetLabel: HTMLElement,
  ) {
    this.container = container;
    this.pinLayer = pinLayer;

    this.scene = new THREE.Scene();
    this.scene.background = new THREE.Color('#f1f5f9');

    const w = Math.max(container.clientWidth, 100);
    const h = Math.max(container.clientHeight, 100);
    this.camera = new THREE.PerspectiveCamera(45, w / h, 0.1, 1000);
    this.camera.position.set(22, -18, 16);
    this.camera.up.set(0, 0, 1);

    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.setSize(w, h);
    this.renderer.localClippingEnabled = true;
    container.appendChild(this.renderer.domElement);

    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.08;
    this.controls.target.set(8, 6, 3);

    this.clipPlane = new THREE.Plane(new THREE.Vector3(0, 0, -1), 100);

    const hemi = new THREE.HemisphereLight(0xffffff, 0x94a3b8, 1.15);
    const dir1 = new THREE.DirectionalLight(0xffffff, 0.9);
    dir1.position.set(30, -25, 45);
    const dir2 = new THREE.DirectionalLight(0xe2e8f0, 0.45);
    dir2.position.set(-25, 30, 20);
    this.scene.add(hemi, dir1, dir2);

    const grid = new THREE.GridHelper(60, 60, 0xcbd5e1, 0xe2e8f0);
    grid.rotation.x = Math.PI / 2;
    grid.position.z = -0.02;
    this.gridHelper = grid;
    this.scene.add(grid);

    this.scene.add(
      this.contextRenderer.root,
      this.contextGlbGroup,
      this.diffRenderer.root,
      this.diffMarkersGroup,
      this.addedGlbGroup,
      this.modifiedGlbGroup,
      this.deletedGlbGroup,
      this.ghostGlbGroup,
      this.linesGroup,
      this.highlightGroup,
      this.measureGroup,
    );

    this.renderer.domElement.addEventListener('pointerdown', this.handlePointerDown);
    this.renderer.domElement.addEventListener('pointerup', this.handlePointerUp);

    this.resizeObs = new ResizeObserver(() => this.handleResize());
    this.resizeObs.observe(container);
    this.controls.addEventListener('change', this.requestFrame);
    this.controls.addEventListener('start', this.cancelAutoCamera);
    this.requestFrame();
  }

  private cancelAutoCamera = (): void => {
    this.pendingFitAll = false;
    this.flyAnim = null;
  };

  private handleResize(): void {
    const w = Math.max(this.container.clientWidth, 100);
    const h = Math.max(this.container.clientHeight, 100);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.renderer.setSize(w, h);
    this.requestFrame();
    this.pinsDirty = true;
  }

  private handlePointerDown = (e: PointerEvent): void => {
    this.pointerDownPos = { x: e.clientX, y: e.clientY };
  };

  private getVisibleRenderers(): BatchedSceneRenderer[] {
    if (this.viewMode === 'diff') {
      const list = [this.diffRenderer];
      if (this.showContext) list.push(this.contextRenderer);
      return list;
    }
    if (this.viewMode === 'head') {
      return this.headOnlyRenderer ? [this.headOnlyRenderer] : [];
    }
    return this.baseOnlyRenderer ? [this.baseOnlyRenderer] : [];
  }

  private resolvePickHit(
    hit: THREE.Intersection,
    visibleRenderers: BatchedSceneRenderer[],
  ): {
    entityId: string;
    entityType: string;
    name: string;
    discipline: DisciplineKey;
  } | null {
    if (this.clipEnabled && this.clipPlane.distanceToPoint(hit.point) < 0) {
      return null;
    }
    if (hit.object instanceof THREE.BatchedMesh) {
      for (const r of visibleRenderers) {
        const meta = r.resolveHit(hit);
        if (!meta) continue;
        if (meta.groupTag === 'ghost') return null;
        const discipline = classifyDiscipline(meta.entityType);
        if (!this.disciplineVis[discipline]) return null;
        return {
          entityId: meta.entityId,
          entityType: meta.entityType,
          name: meta.name,
          discipline,
        };
      }
      return null;
    }
    if (!(hit.object instanceof THREE.Mesh) || !hit.object.visible) {
      return null;
    }
    const ud = hit.object.userData ?? {};
    if (
      hit.object instanceof THREE.InstancedMesh &&
      hit.instanceId !== undefined &&
      Array.isArray(ud.markerMeta)
    ) {
      if (!this.disciplineVis.arch) return null;
      const meta = ud.markerMeta[hit.instanceId] as
        | { entityId: string; name: string; entityType: string; discipline: DisciplineKey }
        | undefined;
      return meta ?? null;
    }
    const disc = ud.discipline as DisciplineKey | undefined;
    if (disc && !this.disciplineVis[disc]) return null;
    const entityId = String(ud.entityId ?? '');
    const entityType = String(ud.entityType ?? '');
    const name = String(ud.name ?? entityId);
    return {
      entityId,
      entityType,
      name,
      discipline: disc ?? classifyDiscipline(entityType),
    };
  }

  private handlePointerUp = (e: PointerEvent): void => {
    const dist = Math.hypot(e.clientX - this.pointerDownPos.x, e.clientY - this.pointerDownPos.y);
    if (dist > 5) {
      return;
    }
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = new THREE.Vector2(
      ((e.clientX - rect.left) / rect.width) * 2 - 1,
      -((e.clientY - rect.top) / rect.height) * 2 + 1,
    );
    const raycaster = new THREE.Raycaster();
    raycaster.setFromCamera(ndc, this.camera);

    const visibleRenderers = this.getVisibleRenderers();
    const targets: THREE.Object3D[] = [];
    for (const r of visibleRenderers) {
      targets.push(...r.getPickableMeshes());
    }
    if (this.viewMode === 'diff') {
      targets.push(
        this.diffMarkersGroup,
        this.addedGlbGroup,
        this.modifiedGlbGroup,
        this.deletedGlbGroup,
      );
      if (this.showContext) targets.push(this.contextGlbGroup);
    } else if (this.viewMode === 'head') {
      targets.push(this.headOnlyGlbGroup);
    } else {
      targets.push(this.baseOnlyGlbGroup);
    }

    const hits = raycaster.intersectObjects(targets, true);
    let picked: {
      hit: THREE.Intersection;
      entityId: string;
      entityType: string;
      name: string;
      discipline: DisciplineKey;
    } | null = null;
    for (const h of hits) {
      const resolved = this.resolvePickHit(h, visibleRenderers);
      if (resolved) {
        picked = { hit: h, ...resolved };
        break;
      }
    }

    if (this.placePinMode && this.onPlacePin) {
      if (picked) {
        const pt: Point3 = [
          Math.round(picked.hit.point.x * 100) / 100,
          Math.round(picked.hit.point.y * 100) / 100,
          Math.round(picked.hit.point.z * 100) / 100,
        ];
        this.onPlacePin(pt, picked.entityId || null);
      }
      return;
    }

    if (this.measureMode && this.onMeasure) {
      if (picked) {
        const pt: Point3 = [
          Math.round(picked.hit.point.x * 1000) / 1000,
          Math.round(picked.hit.point.y * 1000) / 1000,
          Math.round(picked.hit.point.z * 1000) / 1000,
        ];
        if (this.measurePoints.length >= 2) this.measurePoints = [];
        this.measurePoints.push(pt);
        this.rebuildMeasureOverlay();
        if (this.measurePoints.length === 1) {
          this.onMeasure({ points: [...this.measurePoints] });
        } else {
          const [a, b] = this.measurePoints;
          const dx = b[0] - a[0];
          const dy = b[1] - a[1];
          const dz = b[2] - a[2];
          this.onMeasure({
            points: [...this.measurePoints],
            dist3d: Math.hypot(dx, dy, dz),
            distXY: Math.hypot(dx, dy),
            distZ: Math.abs(dz),
          });
        }
      }
      return;
    }

    if (this.onSelectEntity) {
      if (picked) {
        if (picked.entityId) this.highlightEntities([picked.entityId]);
        this.onSelectEntity({
          entityId: picked.entityId,
          entityType: picked.entityType,
          name: picked.name,
          discipline: picked.discipline,
          point: [
            Math.round(picked.hit.point.x * 100) / 100,
            Math.round(picked.hit.point.y * 100) / 100,
            Math.round(picked.hit.point.z * 100) / 100,
          ],
        });
      } else {
        this.highlightEntities([]);
        this.onSelectEntity(null);
      }
    }
  };

  setPlacePinMode(
    enabled: boolean,
    onPlace?: (point: Point3, entityId: string | null) => void,
  ): void {
    this.placePinMode = enabled;
    this.onPlacePin = onPlace ?? null;
    if (enabled) this.measureMode = false;
    this.renderer.domElement.style.cursor = enabled || this.measureMode ? 'crosshair' : 'grab';
  }

  setMeasureMode(enabled: boolean, onMeasure?: (res: MeasureResult) => void): void {
    this.measureMode = enabled;
    this.onMeasure = onMeasure ?? null;
    if (enabled) {
      this.placePinMode = false;
      this.measurePoints = [];
      this.clearGroup(this.measureGroup);
    }
    this.renderer.domElement.style.cursor = enabled || this.placePinMode ? 'crosshair' : 'grab';
  }

  setOnSelectEntity(cb: ((info: SelectedEntityInfo | null) => void) | null): void {
    this.onSelectEntity = cb;
  }

  setOnWorldBoundsChange(cb: (() => void) | null): void {
    this.onWorldBoundsChange = cb;
  }

  setContextLoader(loader: ContextPlanLoader | null): void {
    this.contextLoader = loader;
    if (loader && !this.contextPlan && (this.showContext || this.viewMode !== 'diff')) {
      void this.ensureContextLoaded();
    }
  }

  private rebuildMeasureOverlay(): void {
    this.clearGroup(this.measureGroup);
    for (const pt of this.measurePoints) {
      const geo = new THREE.SphereGeometry(0.14, 12, 12);
      const mat = new THREE.MeshBasicMaterial({ color: 0x0284c7 });
      const s = new THREE.Mesh(geo, mat);
      s.position.set(pt[0], pt[1], pt[2]);
      this.measureGroup.add(s);
    }
    if (this.measurePoints.length === 2) {
      const [a, b] = this.measurePoints;
      const geo = new THREE.BufferGeometry().setFromPoints([
        new THREE.Vector3(...a),
        new THREE.Vector3(...b),
      ]);
      const mat = new THREE.LineBasicMaterial({ color: 0x0284c7 });
      this.measureGroup.add(new THREE.Line(geo, mat));
    }
  }

  setSceneData(
    basePlan: RenderPlan,
    headPlan: RenderPlan,
    diff: SemanticDiff,
    preserveCamera = false,
    contextLoader?: ContextPlanLoader,
  ): void {
    this.loadDiff(basePlan, headPlan, diff, { preserveCamera, contextLoader });
  }

  loadDiff(
    basePlan: RenderPlan,
    headPlan: RenderPlan,
    diff: SemanticDiff,
    optionsOrPreserve: boolean | LoadDiffOptions = false,
  ): void {
    const opts: LoadDiffOptions =
      typeof optionsOrPreserve === 'boolean'
        ? { preserveCamera: optionsOrPreserve }
        : optionsOrPreserve;
    const preserveCamera = opts.preserveCamera ?? false;

    this.sceneGeneration += 1;
    this.pendingFitAll = false;
    this.hasRealWorldBox = false;
    this.contextController?.abort();
    this.contextController = null;
    this.contextLoadPromise = null;
    this.contextPlan = null;
    this.contextLoader = opts.contextLoader ?? null;

    this.assetRequest?.abort();
    this.assetRequest = undefined;
    this.clearAllGlbState();

    this.diffRenderer.clear();
    this.contextRenderer.clear();
    this.baseOnlyRenderer?.clear();
    this.headOnlyRenderer?.clear();
    this.baseOnlyBuilt = false;
    this.headOnlyBuilt = false;

    this.clearGroup(this.diffMarkersGroup);
    this.clearGroup(this.linesGroup);
    this.clearGroup(this.highlightGroup);
    this.clearGroup(this.measureGroup);

    this.highlighted = [];
    this.headBounds.clear();
    this.baseBounds.clear();
    this.diffMetaById.clear();
    this.headLineIds.clear();
    this.affectedEntityIds.clear();
    this.lastAssetStatus = '';
    this.assetLabel.textContent = '';

    this.baseChangesPlan = basePlan;
    this.headChangesPlan = headPlan;

    const addedIds = new Set(diff.added.map((a) => a.id));
    const modifiedIds = new Set(diff.modified.map((m) => m.id));
    const deletedIds = new Set(diff.deleted.map((d) => d.id));

    for (const item of [...diff.added, ...diff.modified, ...diff.deleted]) {
      this.diffMetaById.set(item.id, { entityType: item.entityType, name: item.name });
    }

    // Read change.parent FIRST (compact diff), falling back to before?.parent / after?.parent.
    const cutHosts = new Set<string>();
    for (const change of [...diff.added, ...diff.modified, ...diff.deleted]) {
      if (change.entityType !== 'Opening') continue;
      if (change.parent) cutHosts.add(change.parent);
      const legacy = change as { before?: { parent?: string }; after?: { parent?: string } };
      if (legacy.before?.parent) cutHosts.add(legacy.before.parent);
      if (legacy.after?.parent) cutHosts.add(legacy.after.parent);
    }

    // Classify dependent geometry / transform changes across meshes, templateInstances, and GLB refs.
    const origMeshes = new Map<string, RenderMesh[]>();
    for (const mesh of basePlan.meshes ?? []) {
      const group = origMeshes.get(mesh.entityId) ?? [];
      group.push(mesh);
      origMeshes.set(mesh.entityId, group);
    }
    for (const mesh of headPlan.meshes ?? []) {
      const old = origMeshes.get(mesh.entityId)?.shift();
      if (
        !addedIds.has(mesh.entityId) &&
        !cutHosts.has(mesh.entityId) &&
        (!old || !sameGeometry(old, mesh))
      ) {
        modifiedIds.add(mesh.entityId);
      }
    }
    for (const [id, group] of origMeshes) {
      if (group.length > 0 && !deletedIds.has(id) && !cutHosts.has(id)) {
        modifiedIds.add(id);
      }
    }

    const tmplCmp = new TemplateComparator(basePlan, headPlan);
    const origInsts = new Map<string, RenderTemplateInstance[]>();
    for (const inst of basePlan.templateInstances ?? []) {
      const group = origInsts.get(inst.entityId) ?? [];
      group.push(inst);
      origInsts.set(inst.entityId, group);
    }
    for (const inst of headPlan.templateInstances ?? []) {
      const old = origInsts.get(inst.entityId)?.shift();
      if (
        !addedIds.has(inst.entityId) &&
        !cutHosts.has(inst.entityId) &&
        (!old || !tmplCmp.sameInstance(old, inst))
      ) {
        modifiedIds.add(inst.entityId);
      }
    }
    for (const [id, group] of origInsts) {
      if (group.length > 0 && !deletedIds.has(id) && !cutHosts.has(id)) {
        modifiedIds.add(id);
      }
    }

    const oldRefs = new Map((basePlan.instances ?? []).map((ref) => [ref.entityId, ref]));
    for (const ref of headPlan.instances ?? []) {
      const old = oldRefs.get(ref.entityId);
      if (
        old &&
        (old.sha256 !== ref.sha256 ||
          old.materialOverrideColor !== ref.materialOverrideColor ||
          !sameTransform(old.transform, ref.transform))
      ) {
        modifiedIds.add(ref.entityId);
      }
      extendBounds(this.headBounds, ref.entityId, ref.bbox);
    }
    for (const ref of basePlan.instances ?? []) {
      extendBounds(this.baseBounds, ref.entityId, ref.bbox);
    }

    this.addedIds = addedIds;
    this.modifiedIds = modifiedIds;
    this.deletedIds = deletedIds;

    // Record bounds for both meshes and templateInstances on both sides.
    for (const m of headPlan.meshes ?? []) {
      extendBounds(this.headBounds, m.entityId, m.aabb);
    }
    for (const inst of headPlan.templateInstances ?? []) {
      extendBounds(this.headBounds, inst.entityId, inst.aabb);
    }
    for (const m of basePlan.meshes ?? []) {
      extendBounds(this.baseBounds, m.entityId, m.aabb);
    }
    for (const inst of basePlan.templateInstances ?? []) {
      extendBounds(this.baseBounds, inst.entityId, inst.aabb);
    }

    // Track union of changed/dependent/cutHost/returned entity IDs so lazy context skips them.
    for (const id of addedIds) this.affectedEntityIds.add(id);
    for (const id of modifiedIds) this.affectedEntityIds.add(id);
    for (const id of deletedIds) this.affectedEntityIds.add(id);
    for (const id of cutHosts) this.affectedEntityIds.add(id);
    for (const plan of [basePlan, headPlan]) {
      for (const m of plan.meshes ?? []) this.affectedEntityIds.add(m.entityId);
      for (const inst of plan.templateInstances ?? []) this.affectedEntityIds.add(inst.entityId);
      for (const ref of plan.instances ?? []) this.affectedEntityIds.add(ref.entityId);
    }

    // Build diffRenderer (added, modified, deleted, ghost) and initial contextRenderer (cutHosts + any unchanged items in headPlan).
    const headDiffMeshes: Array<{ mesh: RenderMesh; style: BatchStyleOverride }> = [];
    const headDiffInsts: Array<{ inst: RenderTemplateInstance; style: BatchStyleOverride }> = [];
    const headCtxMeshes: Array<{ mesh: RenderMesh; style: BatchStyleOverride }> = [];
    const headCtxInsts: Array<{ inst: RenderTemplateInstance; style: BatchStyleOverride }> = [];

    for (const m of headPlan.meshes ?? []) {
      if (addedIds.has(m.entityId)) {
        headDiffMeshes.push({
          mesh: m,
          style: {
            color: '#16a34a',
            opacity: m.entityType === 'Space' ? 0.32 : 1,
            groupTag: 'added',
            castShadow: false,
          },
        });
      } else if (modifiedIds.has(m.entityId)) {
        headDiffMeshes.push({
          mesh: m,
          style: {
            color: '#f59e0b',
            opacity: m.entityType === 'Space' ? 0.32 : 1,
            groupTag: 'modified',
            castShadow: false,
          },
        });
      } else {
        headCtxMeshes.push({ mesh: m, style: CONTEXT_STYLE });
      }
    }

    for (const inst of headPlan.templateInstances ?? []) {
      if (addedIds.has(inst.entityId)) {
        headDiffInsts.push({
          inst,
          style: {
            color: '#16a34a',
            opacity: inst.entityType === 'Space' ? 0.32 : 1,
            groupTag: 'added',
            castShadow: false,
          },
        });
      } else if (modifiedIds.has(inst.entityId)) {
        headDiffInsts.push({
          inst,
          style: {
            color: '#f59e0b',
            opacity: inst.entityType === 'Space' ? 0.32 : 1,
            groupTag: 'modified',
            castShadow: false,
          },
        });
      } else {
        headCtxInsts.push({ inst, style: CONTEXT_STYLE });
      }
    }

    const baseDiffMeshes: Array<{ mesh: RenderMesh; style: BatchStyleOverride }> = [];
    const baseDiffInsts: Array<{ inst: RenderTemplateInstance; style: BatchStyleOverride }> = [];

    for (const m of basePlan.meshes ?? []) {
      if (deletedIds.has(m.entityId)) {
        baseDiffMeshes.push({
          mesh: m,
          style: { color: '#ef4444', opacity: 0.48, groupTag: 'deleted', castShadow: false },
        });
      } else if (modifiedIds.has(m.entityId)) {
        baseDiffMeshes.push({
          mesh: m,
          style: {
            color: '#6366f1',
            opacity: 0.24,
            groupTag: 'ghost',
            frontSideOnly: true,
            rough: 0.85,
            castShadow: false,
          },
        });
      }
    }

    for (const inst of basePlan.templateInstances ?? []) {
      if (deletedIds.has(inst.entityId)) {
        baseDiffInsts.push({
          inst,
          style: { color: '#ef4444', opacity: 0.48, groupTag: 'deleted', castShadow: false },
        });
      } else if (modifiedIds.has(inst.entityId)) {
        baseDiffInsts.push({
          inst,
          style: {
            color: '#6366f1',
            opacity: 0.24,
            groupTag: 'ghost',
            frontSideOnly: true,
            rough: 0.85,
            castShadow: false,
          },
        });
      }
    }

    populateBatchedRenderer(this.diffRenderer, [
      { templates: headPlan.templates, meshes: headDiffMeshes, templateInstances: headDiffInsts },
      { templates: basePlan.templates, meshes: baseDiffMeshes, templateInstances: baseDiffInsts },
    ]);

    populateBatchedRenderer(this.contextRenderer, [
      { templates: headPlan.templates, meshes: headCtxMeshes, templateInstances: headCtxInsts },
    ]);

    // Batched wireframe markers for openings without solid geometry (1 draw call total).
    const markerEntries: {
      box: THREE.Box3;
      color: string;
      entityId: string;
      name: string;
      entityType: string;
      discipline: DisciplineKey;
    }[] = [];
    for (const change of [...diff.added, ...diff.modified, ...diff.deleted]) {
      if (change.entityType !== 'Opening' || !change.aabb || this.hasGeometry(change.id)) continue;
      const removed = deletedIds.has(change.id);
      const bounds = removed ? this.baseBounds : this.headBounds;
      extendBounds(bounds, change.id, change.aabb);
      const box = bounds.get(change.id)!;
      const color = removed ? '#ef4444' : addedIds.has(change.id) ? '#16a34a' : '#f59e0b';
      markerEntries.push({
        box,
        color,
        entityId: change.id,
        name: change.name + ` · ${tx("bounding box")}`,
        entityType: 'Opening',
        discipline: 'arch',
      });
    }
    if (markerEntries.length > 0) {
      const unitBox = new THREE.BoxGeometry(1, 1, 1);
      const mat = new THREE.MeshBasicMaterial({
        color: '#ffffff',
        wireframe: true,
        clippingPlanes: this.clipEnabled ? [this.clipPlane] : [],
      });
      const inst = new THREE.InstancedMesh(unitBox, mat, markerEntries.length);
      const center = new THREE.Vector3();
      const size = new THREE.Vector3();
      const dummy = new THREE.Matrix4();
      const quat = new THREE.Quaternion();
      const col = new THREE.Color();
      for (let i = 0; i < markerEntries.length; i++) {
        const entry = markerEntries[i];
        entry.box.getCenter(center);
        entry.box.getSize(size);
        dummy.compose(center, quat, size);
        inst.setMatrixAt(i, dummy);
        inst.setColorAt(i, col.set(entry.color));
      }
      inst.instanceMatrix.needsUpdate = true;
      if (inst.instanceColor) inst.instanceColor.needsUpdate = true;
      inst.computeBoundingBox();
      inst.computeBoundingSphere();
      inst.userData = {
        discipline: 'arch' satisfies DisciplineKey,
        markerMeta: markerEntries.map(({ entityId, name, entityType, discipline }) => ({
          entityId,
          name,
          entityType,
          discipline,
        })),
      };
      inst.visible = this.disciplineVis.arch;
      this.diffMarkersGroup.add(inst);
    }

    this.addPlanLines(headPlan.lines ?? [], true);

    // Load GLB instances present in diff plans immediately (baseOnly/headOnly GLBs remain lazy).
    if ((basePlan.instances?.length ?? 0) > 0 || (headPlan.instances?.length ?? 0) > 0) {
      this.assetRequest = new AbortController();
      const { signal } = this.assetRequest;
      const gen = this.sceneGeneration;
      void this.loadDiffAssets(
        basePlan.instances ?? [],
        headPlan.instances ?? [],
        addedIds,
        modifiedIds,
        deletedIds,
        signal,
        gen,
      ).catch(() => {
        if (!signal.aborted && gen === this.sceneGeneration) {
          this.setAssetStatusText(tx("Could not load external geometry"));
        }
      });
    }

    const box = new THREE.Box3();
    for (const aabb of [basePlan.worldAabb, headPlan.worldAabb]) {
      if (aabb) {
        box.expandByPoint(new THREE.Vector3(...aabb.min)).expandByPoint(new THREE.Vector3(...aabb.max));
      }
    }
    for (const ref of [...(headPlan.instances ?? []), ...(basePlan.instances ?? [])]) {
      box.expandByPoint(new THREE.Vector3(...ref.bbox.min)).expandByPoint(new THREE.Vector3(...ref.bbox.max));
    }
    const diffBox = this.diffRenderer.getWorldBoundingBox();
    if (diffBox) box.union(diffBox);
    const ctxBox = this.contextRenderer.getWorldBoundingBox();
    if (ctxBox) box.union(ctxBox);
    for (const id of [...addedIds, ...modifiedIds, ...deletedIds]) {
      const b = this.baseBounds.get(id);
      const h = this.headBounds.get(id);
      if (b) box.union(b);
      if (h) box.union(h);
    }
    this.hasRealWorldBox = !box.isEmpty();
    if (box.isEmpty()) box.set(new THREE.Vector3(0, 0, 0), new THREE.Vector3(16, 12, 6));
    this.worldBox = box;

    this.changeBox.makeEmpty();
    for (const id of [...addedIds, ...modifiedIds, ...deletedIds]) {
      const before = this.baseBounds.get(id);
      const after = this.headBounds.get(id);
      if (before) this.changeBox.union(before);
      if (after) this.changeBox.union(after);
    }

    // Lazily build baseOnly/headOnly if caller already switched viewMode before loadDiff.
    if (this.viewMode === 'head') this.ensureHeadOnlyBuilt();
    else if (this.viewMode === 'base') this.ensureBaseOnlyBuilt();

    this.rebuildGrid();
    this.applyRendererFilters();
    this.applyClippingToAll();
    this.applyVisibility();

    if (this.contextLoader && (this.showContext || this.viewMode !== 'diff')) {
      void this.ensureContextLoaded();
    }

    if (!preserveCamera) {
      this.fitChanges();
      if (!this.hasChanges() && this.contextLoader) {
        this.pendingFitAll = true;
      }
    }
  }

  private addPlanLines(lines: RenderPlan['lines'], recordAsHead: boolean): void {
    for (const line of lines) {
      if (recordAsHead) {
        this.headLineIds.add(line.entityId);
      } else if (this.headLineIds.has(line.entityId) || this.deletedIds.has(line.entityId)) {
        continue;
      }
      const geo = new THREE.BufferGeometry().setFromPoints([
        new THREE.Vector3(...line.start),
        new THREE.Vector3(...line.end),
      ]);
      const mat = new THREE.LineBasicMaterial({ color: 0x94a3b8, transparent: true, opacity: 0.45 });
      this.linesGroup.add(new THREE.Line(geo, mat));
    }
  }

  private ensureContextLoaded(): Promise<void> {
    if (this.contextPlan || !this.contextLoader) return Promise.resolve();
    if (this.contextLoadPromise) return this.contextLoadPromise;

    const controller = new AbortController();
    this.contextController = controller;
    const gen = this.sceneGeneration;
    if (!this.lastAssetStatus) {
      this.assetLabel.textContent = tx("Loading building context…");
    }

    const promise = (async () => {
      try {
        const plan = await this.contextLoader!(controller.signal);
        if (controller.signal.aborted || gen !== this.sceneGeneration) return;
        this.contextPlan = plan;
        this.applyLoadedContext(plan, controller.signal, gen);
      } catch (err) {
        if (!controller.signal.aborted && gen === this.sceneGeneration) {
          this.assetLabel.textContent = this.lastAssetStatus || tx("Could not load context");
          console.error('Failed to load MR context render plan:', err);
        }
      } finally {
        if (gen === this.sceneGeneration && this.contextController === controller) {
          this.contextLoadPromise = null;
          this.contextController = null;
          if (!controller.signal.aborted && this.assetLabel.textContent === tx("Loading building context…")) {
            this.assetLabel.textContent = this.lastAssetStatus;
          }
        }
      }
    })();

    this.contextLoadPromise = promise;
    return promise;
  }

  private applyLoadedContext(plan: RenderPlan, signal: AbortSignal, gen: number): void {
    const headPlan = this.headChangesPlan;
    const headCtxMeshes: Array<{ mesh: RenderMesh; style: BatchStyleOverride }> = [];
    const headCtxInsts: Array<{ inst: RenderTemplateInstance; style: BatchStyleOverride }> = [];
    if (headPlan) {
      for (const m of headPlan.meshes ?? []) {
        if (!this.addedIds.has(m.entityId) && !this.modifiedIds.has(m.entityId)) {
          headCtxMeshes.push({ mesh: m, style: CONTEXT_STYLE });
        }
      }
      for (const inst of headPlan.templateInstances ?? []) {
        if (!this.addedIds.has(inst.entityId) && !this.modifiedIds.has(inst.entityId)) {
          headCtxInsts.push({ inst, style: CONTEXT_STYLE });
        }
      }
    }

    const ctxMeshes: Array<{ mesh: RenderMesh; style: BatchStyleOverride }> = [];
    const ctxInsts: Array<{ inst: RenderTemplateInstance; style: BatchStyleOverride }> = [];
    for (const m of plan.meshes ?? []) {
      if (this.affectedEntityIds.has(m.entityId)) continue;
      ctxMeshes.push({ mesh: m, style: CONTEXT_STYLE });
      extendBounds(this.headBounds, m.entityId, m.aabb);
      extendBounds(this.baseBounds, m.entityId, m.aabb);
    }
    for (const inst of plan.templateInstances ?? []) {
      if (this.affectedEntityIds.has(inst.entityId)) continue;
      ctxInsts.push({ inst, style: CONTEXT_STYLE });
      extendBounds(this.headBounds, inst.entityId, inst.aabb);
      extendBounds(this.baseBounds, inst.entityId, inst.aabb);
    }

    populateBatchedRenderer(this.contextRenderer, [
      {
        templates: headPlan?.templates,
        meshes: headCtxMeshes,
        templateInstances: headCtxInsts,
      },
      {
        templates: plan.templates,
        meshes: ctxMeshes,
        templateInstances: ctxInsts,
      },
    ]);

    this.addPlanLines(plan.lines ?? [], false);

    // Invalidate lazy baseOnly/headOnly caches if they were built before context arrived.
    if (this.headOnlyBuilt) {
      this.headOnlyBuilt = false;
      this.headOnlyRenderer?.clear();
      releasePlacedGlbGroup(this.headOnlyGlbGroup);
    }
    if (this.baseOnlyBuilt) {
      this.baseOnlyBuilt = false;
      this.baseOnlyRenderer?.clear();
      releasePlacedGlbGroup(this.baseOnlyGlbGroup);
    }

    if (this.viewMode === 'head') this.ensureHeadOnlyBuilt();
    else if (this.viewMode === 'base') this.ensureBaseOnlyBuilt();

    const ctxGlbRefs = (plan.instances ?? []).filter((ref) => !this.affectedEntityIds.has(ref.entityId));
    for (const ref of ctxGlbRefs) {
      extendBounds(this.headBounds, ref.entityId, ref.bbox);
      extendBounds(this.baseBounds, ref.entityId, ref.bbox);
    }
    if (ctxGlbRefs.length > 0) {
      void this.loadContextGlbAssets(ctxGlbRefs, signal, gen);
    }

    if (!this.worldBox || !this.hasRealWorldBox) this.worldBox = new THREE.Box3();
    if (plan.worldAabb) {
      this.worldBox
        .expandByPoint(new THREE.Vector3(...plan.worldAabb.min))
        .expandByPoint(new THREE.Vector3(...plan.worldAabb.max));
    }
    for (const ref of ctxGlbRefs) {
      this.worldBox
        .expandByPoint(new THREE.Vector3(...ref.bbox.min))
        .expandByPoint(new THREE.Vector3(...ref.bbox.max));
    }
    const ctxBox = this.contextRenderer.getWorldBoundingBox();
    if (ctxBox) this.worldBox.union(ctxBox);
    if (!this.worldBox.isEmpty()) {
      this.hasRealWorldBox = true;
    } else if (!this.hasRealWorldBox) {
      this.worldBox.set(new THREE.Vector3(0, 0, 0), new THREE.Vector3(16, 12, 6));
    }

    this.rebuildGrid();
    this.onWorldBoundsChange?.();
    this.applyRendererFilters();
    this.applyClippingToAll();
    this.applyVisibility();
    this.highlightEntities(this.highlighted);

    if (this.pendingFitAll) {
      this.pendingFitAll = false;
      this.fitAll();
    } else {
      this.requestFrame();
    }
  }

  private ensureHeadOnlyBuilt(): void {
    if (this.headOnlyBuilt) return;
    this.headOnlyBuilt = true;
    const headPlan = this.headChangesPlan;
    if (!headPlan) return;

    if (!this.headOnlyRenderer) {
      this.headOnlyRenderer = new BatchedSceneRenderer({
        castShadow: false,
        receiveShadow: false,
        defaultGroupTag: 'head',
      });
      this.scene.add(this.headOnlyRenderer.root, this.headOnlyGlbGroup);
    }

    const sources: BatchedPlanSource[] = [
      {
        templates: headPlan.templates,
        meshes: (headPlan.meshes ?? []).map((mesh) => ({ mesh, style: SOLID_MODEL_STYLE })),
        templateInstances: (headPlan.templateInstances ?? []).map((inst) => ({
          inst,
          style: SOLID_MODEL_STYLE,
        })),
      },
    ];
    if (this.contextPlan) {
      sources.push({
        templates: this.contextPlan.templates,
        meshes: (this.contextPlan.meshes ?? [])
          .filter((m) => !this.affectedEntityIds.has(m.entityId))
          .map((mesh) => ({ mesh, style: SOLID_MODEL_STYLE })),
        templateInstances: (this.contextPlan.templateInstances ?? [])
          .filter((inst) => !this.affectedEntityIds.has(inst.entityId))
          .map((inst) => ({ inst, style: SOLID_MODEL_STYLE })),
      });
    }

    populateBatchedRenderer(this.headOnlyRenderer, sources);
    this.applyRendererFilters();
    this.applyClippingToAll();

    const glbRefs = [
      ...(headPlan.instances ?? []),
      ...(this.contextPlan?.instances ?? []).filter((ref) => !this.affectedEntityIds.has(ref.entityId)),
    ];
    if (glbRefs.length > 0) {
      const signal = this.ensureAssetAbortSignal();
      void this.populateSideGlbGroup(
        this.headOnlyGlbGroup,
        glbRefs,
        this.headBounds,
        signal,
        this.sceneGeneration,
      );
    }
  }

  private ensureBaseOnlyBuilt(): void {
    if (this.baseOnlyBuilt) return;
    this.baseOnlyBuilt = true;
    const basePlan = this.baseChangesPlan;
    if (!basePlan) return;

    if (!this.baseOnlyRenderer) {
      this.baseOnlyRenderer = new BatchedSceneRenderer({
        castShadow: false,
        receiveShadow: false,
        defaultGroupTag: 'base',
      });
      this.scene.add(this.baseOnlyRenderer.root, this.baseOnlyGlbGroup);
    }

    const sources: BatchedPlanSource[] = [
      {
        templates: basePlan.templates,
        meshes: (basePlan.meshes ?? []).map((mesh) => ({ mesh, style: SOLID_MODEL_STYLE })),
        templateInstances: (basePlan.templateInstances ?? []).map((inst) => ({
          inst,
          style: SOLID_MODEL_STYLE,
        })),
      },
    ];
    if (this.contextPlan) {
      sources.push({
        templates: this.contextPlan.templates,
        meshes: (this.contextPlan.meshes ?? [])
          .filter((m) => !this.affectedEntityIds.has(m.entityId))
          .map((mesh) => ({ mesh, style: SOLID_MODEL_STYLE })),
        templateInstances: (this.contextPlan.templateInstances ?? [])
          .filter((inst) => !this.affectedEntityIds.has(inst.entityId))
          .map((inst) => ({ inst, style: SOLID_MODEL_STYLE })),
      });
    }

    populateBatchedRenderer(this.baseOnlyRenderer, sources);
    this.applyRendererFilters();
    this.applyClippingToAll();

    const glbRefs = [
      ...(basePlan.instances ?? []),
      ...(this.contextPlan?.instances ?? []).filter((ref) => !this.affectedEntityIds.has(ref.entityId)),
    ];
    if (glbRefs.length > 0) {
      const signal = this.ensureAssetAbortSignal();
      void this.populateSideGlbGroup(
        this.baseOnlyGlbGroup,
        glbRefs,
        this.baseBounds,
        signal,
        this.sceneGeneration,
      );
    }
  }

  private ensureAssetAbortSignal(): AbortSignal {
    if (!this.assetRequest) {
      this.assetRequest = new AbortController();
    }
    return this.assetRequest.signal;
  }

  private getGlbTemplate(ref: InstanceMeshRef, signal: AbortSignal): Promise<THREE.Group | null> {
    const existing = this.glbTemplatePromises.get(ref.sha256);
    if (existing) return existing;

    const gen = this.sceneGeneration;
    const promise = loadTemplate(ref, signal)
      .then((template) => {
        if (signal.aborted || gen !== this.sceneGeneration) {
          if (template) releaseObjects(template);
          return null;
        }
        if (template) {
          this.loadedGlbTemplates.add(template);
          this.loadedAssetShas.add(ref.sha256);
        }
        return template;
      })
      .catch(() => null);

    this.glbTemplatePromises.set(ref.sha256, promise);
    return promise;
  }

  private placeGlbInstance(
    ref: InstanceMeshRef,
    template: THREE.Group | null,
    boundsMap: Map<string, THREE.Box3> | null,
    tint?: string,
    opacity = 1,
  ): THREE.Group {
    const placed = placeInstance(ref, template, tint, opacity);
    const meta = this.diffMetaById.get(ref.entityId);
    const disc = meta ? classifyDiscipline(meta.entityType) : undefined;
    const planes = this.clipEnabled ? [this.clipPlane] : [];

    placed.traverse((obj) => {
      if (!(obj instanceof THREE.Mesh)) return;
      if (meta) {
        obj.userData.entityType = meta.entityType;
        obj.userData.name = meta.name;
        obj.userData.discipline = disc;
      }
      if (disc) obj.visible = this.disciplineVis[disc];
      if (planes.length > 0) {
        const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
        for (const m of mats) {
          m.clippingPlanes = planes;
          m.needsUpdate = true;
        }
      }
    });

    if (placed.userData.fallback) {
      this.missingAssets.add(ref.entityId);
    } else if (boundsMap) {
      const declared = new THREE.Box3(
        new THREE.Vector3(...ref.bbox.min),
        new THREE.Vector3(...ref.bbox.max),
      );
      const measured = new THREE.Box3().setFromObject(placed);
      if (!declared.expandByScalar(0.001).containsBox(measured)) {
        measured.setFromObject(placed, true);
        if (!declared.containsBox(measured)) this.outsideAssets.add(ref.entityId);
      }
      if (!measured.isEmpty()) {
        boundsMap.set(ref.entityId, measured);
        this.worldBox?.union(measured);
      }
    }

    return placed;
  }

  private refreshAssetStatus(): void {
    const warnings = [
      this.missingAssets.size &&
        `${tx("Only bounds are visible for")} ${this.missingAssets.size} ${tx("objects. Check the file format and availability.")}`,
      this.outsideAssets.size &&
        `${tx("Geometry exceeds the family bounds for")} ${this.outsideAssets.size} ${tx("objects. Check dimensions and insertion point.")}`,
    ].filter(Boolean);
    const text =
      warnings.join(' ') ||
      (this.loadedAssetShas.size > 0 ? `${tx("External assets")} · ${this.loadedAssetShas.size}` : '');
    this.setAssetStatusText(text);
  }

  private setAssetStatusText(text: string): void {
    this.lastAssetStatus = text;
    this.assetLabel.textContent = text;
  }

  private async loadDiffAssets(
    base: InstanceMeshRef[],
    head: InstanceMeshRef[],
    added: Set<string>,
    modified: Set<string>,
    deleted: Set<string>,
    signal: AbortSignal,
    gen: number,
  ): Promise<void> {
    this.setAssetStatusText(tx("Loading external assets…"));
    for (const isBase of [false, true]) {
      for (const ref of isBase ? base : head) {
        if (signal.aborted || gen !== this.sceneGeneration) return;
        const template = await this.getGlbTemplate(ref, signal);
        if (signal.aborted || gen !== this.sceneGeneration) return;

        // Measure bounds once via an un-tinted placement if not measured yet.
        if (isBase) {
          if (deleted.has(ref.entityId)) {
            this.deletedGlbGroup.add(
              this.placeGlbInstance(ref, template, this.baseBounds, '#ef4444', 0.48),
            );
          } else if (modified.has(ref.entityId)) {
            this.ghostGlbGroup.add(
              this.placeGlbInstance(ref, template, this.baseBounds, '#6366f1', 0.24),
            );
          }
        } else if (added.has(ref.entityId)) {
          this.addedGlbGroup.add(this.placeGlbInstance(ref, template, this.headBounds, '#16a34a'));
        } else if (modified.has(ref.entityId)) {
          this.modifiedGlbGroup.add(
            this.placeGlbInstance(ref, template, this.headBounds, '#f59e0b'),
          );
        } else {
          this.contextGlbGroup.add(
            this.placeGlbInstance(ref, template, this.headBounds, '#94a3b8', 0.3),
          );
        }
      }
    }
    if (signal.aborted || gen !== this.sceneGeneration) return;
    this.highlightEntities(this.highlighted);
    this.refreshAssetStatus();
    this.requestFrame();
  }

  private async loadContextGlbAssets(
    refs: InstanceMeshRef[],
    signal: AbortSignal,
    gen: number,
  ): Promise<void> {
    for (const ref of refs) {
      if (signal.aborted || gen !== this.sceneGeneration) return;
      const template = await this.getGlbTemplate(ref, signal);
      if (signal.aborted || gen !== this.sceneGeneration) return;
      this.contextGlbGroup.add(
        this.placeGlbInstance(ref, template, this.headBounds, '#94a3b8', 0.3),
      );
      const measured = this.headBounds.get(ref.entityId);
      if (measured) this.baseBounds.set(ref.entityId, measured.clone());
    }
    if (signal.aborted || gen !== this.sceneGeneration) return;
    this.highlightEntities(this.highlighted);
    this.refreshAssetStatus();
    this.requestFrame();
  }

  private async populateSideGlbGroup(
    targetGroup: THREE.Group,
    refs: InstanceMeshRef[],
    boundsMap: Map<string, THREE.Box3>,
    signal: AbortSignal,
    gen: number,
  ): Promise<void> {
    releasePlacedGlbGroup(targetGroup);
    for (const ref of refs) {
      if (signal.aborted || gen !== this.sceneGeneration) return;
      const template = await this.getGlbTemplate(ref, signal);
      if (signal.aborted || gen !== this.sceneGeneration) return;
      targetGroup.add(this.placeGlbInstance(ref, template, boundsMap));
    }
    if (signal.aborted || gen !== this.sceneGeneration) return;
    this.highlightEntities(this.highlighted);
    this.refreshAssetStatus();
    this.requestFrame();
  }

  private clearAllGlbState(): void {
    for (const grp of [
      this.addedGlbGroup,
      this.modifiedGlbGroup,
      this.deletedGlbGroup,
      this.ghostGlbGroup,
      this.contextGlbGroup,
      this.headOnlyGlbGroup,
      this.baseOnlyGlbGroup,
    ]) {
      releasePlacedGlbGroup(grp);
    }
    for (const template of this.loadedGlbTemplates) {
      releaseObjects(template);
    }
    this.loadedGlbTemplates.clear();
    this.glbTemplatePromises.clear();
    this.loadedAssetShas.clear();
    this.missingAssets.clear();
    this.outsideAssets.clear();
  }

  private rebuildGrid(): void {
    if (!this.worldBox) return;
    if (this.gridHelper) {
      this.scene.remove(this.gridHelper);
      this.gridHelper.geometry.dispose();
      const mats = Array.isArray(this.gridHelper.material)
        ? this.gridHelper.material
        : [this.gridHelper.material];
      for (const m of mats) m.dispose();
      this.gridHelper = null;
    }
    const center = new THREE.Vector3();
    const size = new THREE.Vector3();
    this.worldBox.getCenter(center);
    this.worldBox.getSize(size);
    const span = Math.max(40, Math.ceil((Math.max(size.x, size.y) * 2) / 10) * 10);
    const divs = Math.min(200, Math.max(20, Math.round(span / 2)));
    const grid = new THREE.GridHelper(span, divs, 0xcbd5e1, 0xe2e8f0);
    grid.rotation.x = Math.PI / 2;
    grid.position.set(center.x, center.y, this.worldBox.min.z - 0.02);
    this.gridHelper = grid;
    this.scene.add(grid);
  }

  private clearGroup(grp: THREE.Group): void {
    this.requestFrame();
    releaseObjects(grp);
  }

  private entityBounds(id: string): THREE.Box3 | undefined {
    return this.viewMode === 'base'
      ? this.baseBounds.get(id)
      : this.headBounds.get(id) ?? this.baseBounds.get(id);
  }

  setViewMode(mode: DiffViewMode): void {
    this.viewMode = mode;
    if (mode === 'head') {
      this.ensureHeadOnlyBuilt();
      if (!this.contextPlan && this.contextLoader) {
        void this.ensureContextLoaded();
      }
    } else if (mode === 'base') {
      this.ensureBaseOnlyBuilt();
      if (!this.contextPlan && this.contextLoader) {
        void this.ensureContextLoaded();
      }
    }
    this.highlightEntities(this.highlighted);
    this.applyVisibility();
  }

  setToggles(opts: { showGhost?: boolean; showContext?: boolean; showPins?: boolean }): void {
    let ghostChanged = false;
    if (opts.showGhost !== undefined && opts.showGhost !== this.showGhost) {
      this.showGhost = opts.showGhost;
      ghostChanged = true;
    }
    if (opts.showContext !== undefined) {
      this.showContext = opts.showContext;
      if (this.showContext && !this.contextPlan && this.contextLoader) {
        void this.ensureContextLoaded();
      }
    }
    if (opts.showPins !== undefined) {
      this.showPins = opts.showPins;
      this.pinLayer.style.display = this.showPins ? 'block' : 'none';
      if (this.showPins) this.pinsDirty = true;
    }
    if (ghostChanged) this.applyRendererFilters();
    this.applyVisibility();
  }

  private applyRendererFilters(): void {
    this.diffRenderer.setSpacesVisible(this.disciplineVis.spaces);
    this.diffRenderer.applyVisibility((meta) => {
      if (meta.groupTag === 'ghost' && !this.showGhost) return false;
      return this.disciplineVis[classifyDiscipline(meta.entityType)];
    });

    for (const r of [this.contextRenderer, this.baseOnlyRenderer, this.headOnlyRenderer]) {
      if (!r) continue;
      r.setSpacesVisible(this.disciplineVis.spaces);
      r.applyVisibility((meta) => this.disciplineVis[classifyDiscipline(meta.entityType)]);
    }

    for (const grp of [
      this.diffMarkersGroup,
      this.addedGlbGroup,
      this.modifiedGlbGroup,
      this.deletedGlbGroup,
      this.ghostGlbGroup,
      this.contextGlbGroup,
      this.headOnlyGlbGroup,
      this.baseOnlyGlbGroup,
    ]) {
      grp.traverse((obj) => {
        if (obj instanceof THREE.Mesh) {
          const disc = obj.userData?.discipline as DisciplineKey | undefined;
          if (disc) obj.visible = this.disciplineVis[disc];
        }
      });
    }
  }

  setDisciplineFilter(vis: Partial<Record<DisciplineKey, boolean>>): void {
    this.requestFrame();
    this.disciplineVis = { ...this.disciplineVis, ...vis };
    this.applyRendererFilters();
  }

  private applyClippingToAll(): void {
    const planes = this.clipEnabled ? [this.clipPlane] : [];
    for (const r of [
      this.diffRenderer,
      this.contextRenderer,
      this.baseOnlyRenderer,
      this.headOnlyRenderer,
    ]) {
      r?.setClippingPlanes(planes);
    }
    for (const grp of [
      this.diffMarkersGroup,
      this.addedGlbGroup,
      this.modifiedGlbGroup,
      this.deletedGlbGroup,
      this.ghostGlbGroup,
      this.contextGlbGroup,
      this.headOnlyGlbGroup,
      this.baseOnlyGlbGroup,
    ]) {
      grp.traverse((obj) => {
        if (obj instanceof THREE.Mesh || obj instanceof THREE.LineSegments) {
          const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
          for (const m of mats) {
            m.clippingPlanes = planes;
            m.needsUpdate = true;
          }
        }
      });
    }
  }

  setClip(axis: ClipAxis, val: number | null): void {
    this.requestFrame();
    if (val === null) {
      this.clipEnabled = false;
    } else {
      this.clipEnabled = true;
      const normal =
        axis === 'x'
          ? new THREE.Vector3(-1, 0, 0)
          : axis === 'y'
            ? new THREE.Vector3(0, -1, 0)
            : new THREE.Vector3(0, 0, -1);
      this.clipPlane.set(normal, val);
    }
    this.applyClippingToAll();
  }

  setClipZ(z: number | null): void {
    this.setClip('z', z);
  }

  getAxisBounds(axis: ClipAxis): { min: number; max: number } {
    if (!this.worldBox) return axis === 'z' ? { min: 0, max: 12 } : { min: -10, max: 20 };
    return { min: this.worldBox.min[axis], max: this.worldBox.max[axis] };
  }

  getZBounds(): { min: number; max: number } {
    return this.getAxisBounds('z');
  }

  private applyVisibility(): void {
    this.requestFrame();
    const isDiff = this.viewMode === 'diff';
    const isHead = this.viewMode === 'head';
    const isBase = this.viewMode === 'base';

    this.diffRenderer.root.visible = isDiff;
    this.diffMarkersGroup.visible = isDiff;
    this.addedGlbGroup.visible = isDiff;
    this.modifiedGlbGroup.visible = isDiff;
    this.deletedGlbGroup.visible = isDiff;
    this.ghostGlbGroup.visible = isDiff && this.showGhost;

    this.contextRenderer.root.visible = isDiff && this.showContext;
    this.contextGlbGroup.visible = isDiff && this.showContext;

    if (this.headOnlyRenderer) this.headOnlyRenderer.root.visible = isHead;
    this.headOnlyGlbGroup.visible = isHead;

    if (this.baseOnlyRenderer) this.baseOnlyRenderer.root.visible = isBase;
    this.baseOnlyGlbGroup.visible = isBase;

    this.linesGroup.visible = !isDiff || this.showContext;
  }

  setPins(pins: ViewportPin[], onClick: (pin: ViewportPin) => void): void {
    this.requestFrame();
    this.pinsDirty = true;
    this.pins = pins;
    this.onPinClick = onClick;
    this.pinLayer.innerHTML = '';
    this.pinElements = [];

    for (const pin of pins) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `pin-badge ${pin.status === 'resolved' ? 'resolved' : pin.severity}`;
      if (pin.id === this.activePinId) {
        btn.classList.add('active');
      }
      btn.textContent = pin.label;
      btn.title = pin.title;
      btn.setAttribute('aria-label', pin.label + ' · ' + pin.title);
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        this.setActivePin(pin.id);
        this.onPinClick?.(pin);
      });
      const line = document.createElement('span');
      line.className = 'pin-line';
      this.pinLayer.append(line, btn);
      this.pinElements.push({ pin, el: btn, line });
    }
  }

  setActivePin(pinId: string | null): void {
    this.activePinId = pinId;
    for (const { pin, el } of this.pinElements) {
      el.classList.toggle('active', pin.id === pinId);
    }
  }

  highlightEntities(entityIds: string[]): void {
    this.highlighted = entityIds;
    this.clearGroup(this.highlightGroup);
    if (entityIds.length === 0) return;

    for (const id of entityIds) {
      const box = this.entityBounds(id)?.clone().expandByScalar(0.08);
      if (!box) continue;
      const helper = new THREE.Box3Helper(box, 0x2563eb);
      this.highlightGroup.add(helper);
    }
    this.requestFrame();
  }

  hasChanges(): boolean {
    return !this.changeBox.isEmpty();
  }

  hasGeometry(id: string): boolean {
    return this.headBounds.has(id) || this.baseBounds.has(id);
  }

  fitChanges(): void {
    this.pendingFitAll = false;
    this.fit(this.hasChanges() ? this.changeBox : this.worldBox);
  }

  fitAll(): void {
    this.pendingFitAll = this.contextLoadPromise !== null;
    this.fit(this.worldBox);
  }

  private fit(box: THREE.Box3 | null): void {
    if (!box) return;
    const center = box.getCenter(new THREE.Vector3());
    // Fit all eight corners in camera space. A tall riser needs less
    // horizontal margin than a sphere enclosing the building.
    const direction = new THREE.Vector3(0.95, -0.95, 0.68).normalize();
    const right = new THREE.Vector3().crossVectors(this.camera.up, direction).normalize();
    const up = new THREE.Vector3().crossVectors(direction, right);
    const slope = Math.tan(THREE.MathUtils.degToRad(this.camera.fov / 2));
    let distance = 1;
    for (const x of [box.min.x, box.max.x]) {
      for (const y of [box.min.y, box.max.y]) {
        for (const z of [box.min.z, box.max.z]) {
          const v = new THREE.Vector3(x, y, z).sub(center);
          const extent = Math.max(Math.abs(v.dot(right)) / this.camera.aspect, Math.abs(v.dot(up)));
          distance = Math.max(distance, v.dot(direction) + (1.08 * extent) / slope);
        }
      }
    }
    this.camera.far = Math.max(
      1000,
      distance * 2,
      (this.worldBox?.getSize(new THREE.Vector3()).length() ?? 0) * 6,
    );
    this.camera.updateProjectionMatrix();
    const endTarget = center.clone();
    const endPos = center.clone().add(direction.multiplyScalar(distance));
    this.requestFrame();
    this.flyAnim = {
      startPos: this.camera.position.clone(),
      endPos,
      startTarget: this.controls.target.clone(),
      endTarget,
      startMs: performance.now(),
      durationMs: 360,
    };
  }

  flyToEntity(entityId: string): void {
    this.flyTo(null, null, [entityId]);
  }

  flyTo(point?: Point3 | null, aabb?: Aabb3 | null, entityIds: string[] = []): void {
    this.pendingFitAll = false;
    this.highlightEntities(entityIds);
    let target: THREE.Vector3 | null = null;
    let dist = 8.5;

    if (point) {
      target = new THREE.Vector3(...point);
    } else if (aabb) {
      target = new THREE.Vector3(
        0.5 * (aabb.min[0] + aabb.max[0]),
        0.5 * (aabb.min[1] + aabb.max[1]),
        0.5 * (aabb.min[2] + aabb.max[2]),
      );
      const diag = Math.hypot(
        aabb.max[0] - aabb.min[0],
        aabb.max[1] - aabb.min[1],
        aabb.max[2] - aabb.min[2],
      );
      dist = Math.max(diag * 1.4, 1.8);
    } else if (entityIds.length > 0) {
      for (const id of entityIds) {
        const box = this.entityBounds(id);
        if (box) {
          target = box.getCenter(new THREE.Vector3());
          dist = Math.max(box.getSize(new THREE.Vector3()).length() * 1.4, 1.8);
          break;
        }
      }
    }

    if (!target) return;
    const endPos = target.clone().add(new THREE.Vector3(dist * 0.72, -dist * 0.72, dist * 0.52));
    this.requestFrame();
    this.flyAnim = {
      startPos: this.camera.position.clone(),
      endPos,
      startTarget: this.controls.target.clone(),
      endTarget: target,
      startMs: performance.now(),
      durationMs: 420,
    };
  }

  getDrawCallCount(): number {
    return this.renderer.info.render.calls;
  }

  private updatePinOverlay(): void {
    if (!this.showPins || this.pins.length === 0) return;
    if (!this.pinsDirty && this.lastPinView.equals(this.camera.matrixWorldInverse)) return;
    this.pinsDirty = false;
    this.lastPinView.copy(this.camera.matrixWorldInverse);
    const w = this.container.clientWidth;
    const h = this.container.clientHeight;
    const v = new THREE.Vector3();

    // Separate neighbouring labels in screen space only. The line ends at the original 3D anchor.
    const placed: Array<[number, number]> = [];
    for (const { pin, el, line } of this.pinElements) {
      v.set(pin.point[0], pin.point[1], pin.point[2]);
      v.project(this.camera);
      el.hidden = line.hidden = Math.abs(v.z) > 1 || Math.abs(v.x) > 1 || Math.abs(v.y) > 1;
      if (el.hidden) continue;
      const x = (v.x * 0.5 + 0.5) * w;
      const y = (-v.y * 0.5 + 0.5) * h;
      const cx = THREE.MathUtils.clamp(x, 23, w - 23);
      let cy = THREE.MathUtils.clamp(y - 18, 15, h - 15);
      for (let i = 0; i < 10; i++) {
        const row = y + (i % 2 ? 1 : -1) * (18 + Math.floor(i / 2) * 30);
        if (row < 15 || row > h - 15) continue;
        if (placed.every(([px, py]) => Math.abs(cx - px) >= 46 || Math.abs(row - py) >= 30)) {
          cy = row;
          break;
        }
      }
      placed.push([cx, cy]);
      el.style.left = cx + 'px';
      el.style.top = cy + 'px';
      line.style.left = x + 'px';
      line.style.top = y + 'px';
      line.style.width = Math.hypot(cx - x, cy - y) + 'px';
      line.style.transform = `rotate(${Math.atan2(cy - y, cx - x)}rad)`;
    }
  }

  // Large models can hold up clicks on the review form if we redraw every
  // frame. OrbitControls emits change events through the end of damping.
  private requestFrame = (): void => {
    if (!this.animId) this.animId = requestAnimationFrame(this.animate);
  };

  private animate = (): void => {
    this.animId = 0;
    if (this.flyAnim) {
      const elapsed = performance.now() - this.flyAnim.startMs;
      const t = Math.min(elapsed / this.flyAnim.durationMs, 1);
      const ease = 1 - Math.pow(1 - t, 3);
      this.camera.position.lerpVectors(this.flyAnim.startPos, this.flyAnim.endPos, ease);
      this.controls.target.lerpVectors(this.flyAnim.startTarget, this.flyAnim.endTarget, ease);
      if (t >= 1) {
        this.flyAnim = null;
      } else this.requestFrame();
    }
    this.controls.update();
    this.renderer.render(this.scene, this.camera);
    this.updatePinOverlay();
  };

  dispose(): void {
    this.sceneGeneration += 1;
    cancelAnimationFrame(this.animId);
    this.resizeObs.disconnect();
    this.renderer.domElement.removeEventListener('pointerdown', this.handlePointerDown);
    this.renderer.domElement.removeEventListener('pointerup', this.handlePointerUp);
    this.controls.removeEventListener('change', this.requestFrame);
    this.controls.removeEventListener('start', this.cancelAutoCamera);
    this.controls.dispose();
    this.contextController?.abort();
    this.assetRequest?.abort();
    this.clearAllGlbState();

    this.diffRenderer.dispose();
    this.contextRenderer.dispose();
    this.baseOnlyRenderer?.dispose();
    this.headOnlyRenderer?.dispose();

    releaseObjects(this.diffMarkersGroup);
    releaseObjects(this.linesGroup);
    releaseObjects(this.highlightGroup);
    releaseObjects(this.measureGroup);
    if (this.gridHelper) {
      this.scene.remove(this.gridHelper);
      this.gridHelper.geometry.dispose();
      const mats = Array.isArray(this.gridHelper.material)
        ? this.gridHelper.material
        : [this.gridHelper.material];
      for (const m of mats) m.dispose();
      this.gridHelper = null;
    }

    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
