import * as THREE from 'three';
import { loadTemplate, placeInstance, releaseObjects } from './reviewAssets';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import type { Aabb3, InstanceMeshRef, Point3, RenderMesh, RenderPlan, ReviewSeverity, SemanticDiff, ThreadStatus } from '../api';

THREE.Object3D.DEFAULT_UP.set(0, 0, 1);

export type DiffViewMode = 'diff' | 'head' | 'base';
export type ClipAxis = 'x' | 'y' | 'z';
export type DisciplineKey = 'arch' | 'struct' | 'mep' | 'spaces';

export interface SelectedEntityInfo {
  entityId: string;
  entityType: string;
  name: string;
  point: Point3;
}

export interface MeasureResult {
  points: Point3[];
  dist3d?: number;
  distXY?: number;
  distZ?: number;
}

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

function extendBounds(bounds: Map<string, THREE.Box3>, id: string, aabb: Aabb3) {
  const box = bounds.get(id) ?? new THREE.Box3();
  box.expandByPoint(new THREE.Vector3(...aabb.min)).expandByPoint(new THREE.Vector3(...aabb.max));
  bounds.set(id, box);
}

function sameGeometry(a: RenderMesh, b: RenderMesh) {
  if (a.color !== b.color || a.opacity !== b.opacity || a.indices.length !== b.indices.length ||
      a.positions.length !== b.positions.length) return false;
  for (let i = 0; i < a.positions.length; ++i) {
    const x = a.positions[i], y = b.positions[i];
    if (x === y) continue;
    if (typeof x === 'number' || typeof y === 'number' || x.some((v, j) => v !== y[j])) return false;
  }
  for (let i = 0; i < a.indices.length; ++i) if (a.indices[i] !== b.indices[i]) return false;
  return true;
}

export class DiffViewport {
  private readonly container: HTMLElement;
  private readonly pinLayer: HTMLElement;
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene: THREE.Scene;
  private readonly camera: THREE.PerspectiveCamera;
  private readonly controls: OrbitControls;
  private readonly clipPlane: THREE.Plane;
  private clipAxis: ClipAxis = 'z';
  private clipEnabled = false;

  private readonly addedGroup = new THREE.Group();
  private readonly modifiedGroup = new THREE.Group();
  private readonly ghostGroup = new THREE.Group();
  private readonly deletedGroup = new THREE.Group();
  private readonly contextGroup = new THREE.Group();
  private readonly headOnlyGroup = new THREE.Group();
  private readonly baseOnlyGroup = new THREE.Group();
  private readonly linesGroup = new THREE.Group();
  private readonly highlightGroup = new THREE.Group();
  private readonly measureGroup = new THREE.Group();
  private gridHelper: THREE.GridHelper | null = null;

  private viewMode: DiffViewMode = 'diff';
  private showGhost = true;
  private showContext = true;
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
  private pointerDownPos = { x: 0, y: 0 };

  private highlighted: string[] = [];
  private readonly headBounds = new Map<string, THREE.Box3>();
  private readonly baseBounds = new Map<string, THREE.Box3>();
  private assetRequest?: AbortController;
  private worldBox: THREE.Box3 | null = null;
  private readonly changeBox = new THREE.Box3();
  private readonly geometries = new WeakMap<RenderMesh, THREE.BufferGeometry>();
  private largeScene = false;
  private flyAnim: FlyAnim | null = null;
  private animId = 0;
  private resizeObs: ResizeObserver;

  constructor(container: HTMLElement, pinLayer: HTMLElement, private readonly assetLabel: HTMLElement) {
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
      this.contextGroup,
      this.headOnlyGroup,
      this.baseOnlyGroup,
      this.ghostGroup,
      this.deletedGroup,
      this.modifiedGroup,
      this.addedGroup,
      this.linesGroup,
      this.highlightGroup,
      this.measureGroup,
    );

    this.renderer.domElement.addEventListener('pointerdown', this.handlePointerDown);
    this.renderer.domElement.addEventListener('pointerup', this.handlePointerUp);

    this.resizeObs = new ResizeObserver(() => this.handleResize());
    this.resizeObs.observe(container);
    this.controls.addEventListener('change', this.requestFrame);
    this.requestFrame();
  }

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
    const targets: THREE.Object3D[] = [];
    for (const grp of [
      this.addedGroup,
      this.modifiedGroup,
      this.deletedGroup,
      this.contextGroup,
      this.headOnlyGroup,
      this.baseOnlyGroup,
    ]) {
      if (grp.visible) {
        targets.push(grp);
      }
    }
    const hits = raycaster.intersectObjects(targets, true);
    // Edges and geometry hidden by discipline filter or current cut cannot be picked.
    const hit = hits.find(
      (h) =>
        h.object instanceof THREE.Mesh &&
        h.object.visible &&
        (!this.clipEnabled || this.clipPlane.distanceToPoint(h.point) >= 0),
    );

    if (this.placePinMode && this.onPlacePin) {
      if (hit) {
        const entityId = (hit.object.userData?.entityId as string | undefined) ?? null;
        const pt: Point3 = [
          Math.round(hit.point.x * 100) / 100,
          Math.round(hit.point.y * 100) / 100,
          Math.round(hit.point.z * 100) / 100,
        ];
        this.onPlacePin(pt, entityId);
      }
      return;
    }

    if (this.measureMode && this.onMeasure) {
      if (hit) {
        const pt: Point3 = [
          Math.round(hit.point.x * 1000) / 1000,
          Math.round(hit.point.y * 1000) / 1000,
          Math.round(hit.point.z * 1000) / 1000,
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
      if (hit) {
        const ud = hit.object.userData ?? {};
        const entityId = String(ud.entityId ?? '');
        const entityType = String(ud.entityType ?? '');
        const name = String(ud.name ?? entityId);
        if (entityId) this.highlightEntities([entityId]);
        this.onSelectEntity({
          entityId,
          entityType,
          name,
          point: [
            Math.round(hit.point.x * 100) / 100,
            Math.round(hit.point.y * 100) / 100,
            Math.round(hit.point.z * 100) / 100,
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
  ): void {
    this.clearGroup(this.addedGroup);
    this.clearGroup(this.modifiedGroup);
    this.clearGroup(this.ghostGroup);
    this.clearGroup(this.deletedGroup);
    this.clearGroup(this.contextGroup);
    this.clearGroup(this.headOnlyGroup);
    this.clearGroup(this.baseOnlyGroup);
    this.clearGroup(this.linesGroup);
    this.clearGroup(this.highlightGroup);
    this.clearGroup(this.measureGroup);
    this.assetRequest?.abort();
    this.highlighted = [];
    this.headBounds.clear();
    this.baseBounds.clear();

    const addedIds = new Set(diff.added.map((a) => a.id));
    const modifiedIds = new Set(diff.modified.map((m) => m.id));
    const deletedIds = new Set(diff.deleted.map((d) => d.id));

    this.largeScene = headPlan.meshes.length + basePlan.meshes.length > 2000;
    // A changed type, host or node may move geometry owned by an unchanged entity.
    // A cut changes the triangulation of its host. Highlight the opening
    // itself so a whole slab does not hide the pipe passing through it.
    const cutHosts = new Set<string>();
    for (const change of [...diff.added, ...diff.modified, ...diff.deleted]) {
      if (change.entityType !== 'Opening') continue;
      for (const side of ['before', 'after'] as const) {
        const value = (change as { before?: { parent?: string }; after?: { parent?: string } })[side];
        if (value?.parent) cutHosts.add(value.parent);
      }
    }
    const originals = new Map<string, RenderMesh[]>();
    for (const mesh of basePlan.meshes) {
      const group = originals.get(mesh.entityId) ?? [];
      group.push(mesh);
      originals.set(mesh.entityId, group);
    }
    for (const mesh of headPlan.meshes) {
      const old = originals.get(mesh.entityId)?.shift();
      if (!addedIds.has(mesh.entityId) && !cutHosts.has(mesh.entityId) && (!old || !sameGeometry(old, mesh))) modifiedIds.add(mesh.entityId);
    }
    for (const [id, group] of originals) if (group.length && !deletedIds.has(id) && !cutHosts.has(id)) modifiedIds.add(id);

    const oldRefs = new Map((basePlan.instances ?? []).map(ref => [ref.entityId, ref]));
    for (const ref of headPlan.instances ?? []) {
      const old = oldRefs.get(ref.entityId);
      // The family type or host may change without a change to the instance JSON.
      if (old && (old.sha256 !== ref.sha256 || old.materialOverrideColor !== ref.materialOverrideColor ||
          old.transform.some((n, i) => n !== ref.transform[i]))) modifiedIds.add(ref.entityId);
      extendBounds(this.headBounds, ref.entityId, ref.bbox);
    }
    for (const ref of basePlan.instances ?? []) extendBounds(this.baseBounds, ref.entityId, ref.bbox);
    if (basePlan.instances?.length || headPlan.instances?.length) {
      this.assetRequest = new AbortController();
      const { signal } = this.assetRequest;
      void this.loadAssets(basePlan.instances ?? [], headPlan.instances ?? [], addedIds, modifiedIds, deletedIds, signal)
        .catch(() => { if (!signal.aborted) this.assetStatus('Ошибка загрузки внешней геометрии'); });
    }

    for (const m of headPlan.meshes) {
      extendBounds(this.headBounds, m.entityId, m.aabb);
      this.headOnlyGroup.add(this.buildMeshObject(m, m.color, Math.min(m.opacity, 0.95), false));
      if (addedIds.has(m.entityId)) {
        this.addedGroup.add(this.buildMeshObject(m, '#16a34a', m.entityType === 'Space' ? 0.32 : 1, false));
      } else if (modifiedIds.has(m.entityId)) {
        this.modifiedGroup.add(this.buildMeshObject(m, '#f59e0b', m.entityType === 'Space' ? 0.32 : 1, false));
      } else {
        this.contextGroup.add(this.buildMeshObject(m, '#cbd5e1', Math.min(m.opacity, 0.10), true));
      }
    }

    for (const m of basePlan.meshes) {
      extendBounds(this.baseBounds, m.entityId, m.aabb);
      if (deletedIds.has(m.entityId)) {
        this.deletedGroup.add(this.buildMeshObject(m, '#ef4444', 0.48, false));
      } else if (modifiedIds.has(m.entityId)) {
        this.ghostGroup.add(this.buildMeshObject(m, '#6366f1', 0.24, true));
      }
      this.baseOnlyGroup.add(this.buildMeshObject(m, m.color, Math.min(m.opacity, 0.95), false));
    }

    for (const change of [...diff.added, ...diff.modified, ...diff.deleted]) {
      if (change.entityType !== 'Opening' || !change.aabb || this.hasGeometry(change.id)) continue;
      const removed = deletedIds.has(change.id);
      const group = removed ? this.deletedGroup : addedIds.has(change.id) ? this.addedGroup : this.modifiedGroup;
      const bounds = removed ? this.baseBounds : this.headBounds;
      extendBounds(bounds, change.id, change.aabb);
      const box = bounds.get(change.id)!;
      const color = removed ? '#ef4444' : addedIds.has(change.id) ? '#16a34a' : '#f59e0b';
      const size = box.getSize(new THREE.Vector3());
      const marker = new THREE.Mesh(new THREE.BoxGeometry(size.x, size.y, size.z),
        new THREE.MeshBasicMaterial({ color, wireframe: true }));
      box.getCenter(marker.position);
      marker.userData = { entityId: change.id, name: change.name + ' · габарит', entityType: 'Opening', discipline: 'arch' };
      group.add(marker);
    }
    for (const line of headPlan.lines) {
      const geo = new THREE.BufferGeometry().setFromPoints([
        new THREE.Vector3(...line.start),
        new THREE.Vector3(...line.end),
      ]);
      const mat = new THREE.LineBasicMaterial({ color: 0x94a3b8, transparent: true, opacity: 0.45 });
      this.linesGroup.add(new THREE.Line(geo, mat));
    }

    const box = new THREE.Box3();
    for (const aabb of [basePlan.worldAabb, headPlan.worldAabb]) {
      if (aabb) box.expandByPoint(new THREE.Vector3(...aabb.min)).expandByPoint(new THREE.Vector3(...aabb.max));
    }
    for (const ref of [...(headPlan.instances ?? []), ...(basePlan.instances ?? [])]) {
      box.expandByPoint(new THREE.Vector3(...ref.bbox.min)).expandByPoint(new THREE.Vector3(...ref.bbox.max));
    }
    if (box.isEmpty()) box.set(new THREE.Vector3(0, 0, 0), new THREE.Vector3(16, 12, 6));
    this.worldBox = box;
    this.changeBox.makeEmpty();
    for (const id of [...addedIds, ...modifiedIds, ...deletedIds]) {
      const before = this.baseBounds.get(id), after = this.headBounds.get(id);
      if (before) this.changeBox.union(before);
      if (after) this.changeBox.union(after);
    }
    this.rebuildGrid();
    this.applyVisibility();
    if (!preserveCamera) {
      this.fitChanges();
    }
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
    const span = Math.max(40, Math.ceil(Math.max(size.x, size.y) * 2 / 10) * 10);
    const divs = Math.min(200, Math.max(20, Math.round(span / 2)));
    const grid = new THREE.GridHelper(span, divs, 0xcbd5e1, 0xe2e8f0);
    grid.rotation.x = Math.PI / 2;
    grid.position.set(center.x, center.y, this.worldBox.min.z - 0.02);
    this.gridHelper = grid;
    this.scene.add(grid);
  }

  private assetStatus(text: string) {
    this.assetLabel.textContent = text;
  }

  private async loadAssets(base: InstanceMeshRef[], head: InstanceMeshRef[], added: Set<string>,
    modified: Set<string>, deleted: Set<string>, signal: AbortSignal) {
    this.assetStatus('Загрузка внешних ресурсов…');
    const templates = new Map<string, THREE.Group | null>();
    const missing = new Set<string>();
    const outside = new Set<string>();
    for (const isBase of [false, true]) {
      for (const ref of isBase ? base : head) {
        if (signal.aborted) return;
        let template = templates.get(ref.sha256);
        if (template === undefined) {
          template = await loadTemplate(ref, signal).catch(() => null);
          if (signal.aborted) {
            if (template) releaseObjects(template);
            return;
          }
          templates.set(ref.sha256, template);
        }
        const original = placeInstance(ref, template);
        if (original.userData.fallback) {
          missing.add(ref.entityId);
        } else {
          const declared = new THREE.Box3(new THREE.Vector3(...ref.bbox.min), new THREE.Vector3(...ref.bbox.max));
          const measured = new THREE.Box3().setFromObject(original);
          if (!declared.expandByScalar(0.001).containsBox(measured)) {
            measured.setFromObject(original, true);
            if (!declared.containsBox(measured)) outside.add(ref.entityId);
          }
          if (!measured.isEmpty()) {
            (isBase ? this.baseBounds : this.headBounds).set(ref.entityId, measured);
            this.worldBox?.union(measured);
          }
        }
        (isBase ? this.baseOnlyGroup : this.headOnlyGroup).add(original);
        if (isBase) {
          if (deleted.has(ref.entityId)) this.deletedGroup.add(placeInstance(ref, template, '#ef4444', 0.48));
          else if (modified.has(ref.entityId)) this.ghostGroup.add(placeInstance(ref, template, '#6366f1', 0.24));
        } else if (added.has(ref.entityId)) {
          this.addedGroup.add(placeInstance(ref, template, '#16a34a'));
        } else if (modified.has(ref.entityId)) {
          this.modifiedGroup.add(placeInstance(ref, template, '#f59e0b'));
        } else {
          this.contextGroup.add(placeInstance(ref, template, '#94a3b8', 0.3));
        }
      }
    }
    if (this.clipEnabled) this.setClip(this.clipAxis, this.clipPlane.constant);
    this.highlightEntities(this.highlighted);
    const warnings = [
      missing.size && `Показаны только габариты у ${missing.size} объектов. Проверьте формат и наличие файлов.`,
      outside.size && `За габарит семейства выходит геометрия ${outside.size} объектов. Проверьте размеры и точку вставки.`,
    ].filter(Boolean);
    this.assetStatus(warnings.join(' ') || `Внешние ресурсы · ${templates.size}`);
  }

  private buildMeshObject(
    mesh: RenderMesh,
    hexColor: string,
    opacity: number,
    softContext: boolean,
  ): THREE.Object3D {
    let geom = this.geometries.get(mesh);
    if (!geom) {
      geom = new THREE.BufferGeometry();
      const positions = mesh.positions instanceof Float32Array ? mesh.positions : new Float32Array(mesh.positions.flat());
      const normals = mesh.normals instanceof Float32Array ? mesh.normals : new Float32Array(mesh.normals.flat());
      geom.setAttribute('position', new THREE.BufferAttribute(positions, 3));
      geom.setIndex(mesh.indices instanceof Uint32Array ? new THREE.BufferAttribute(mesh.indices, 1) : mesh.indices);
      if (normals.length === positions.length) geom.setAttribute('normal', new THREE.BufferAttribute(normals, 3));
      else geom.computeVertexNormals();
      this.geometries.set(mesh, geom);
    }

    const mat = new THREE.MeshStandardMaterial({
      color: new THREE.Color(hexColor),
      transparent: opacity < 0.99,
      opacity,
      roughness: softContext ? 0.85 : 0.6,
      metalness: 0.05,
      side: THREE.DoubleSide,
      depthWrite: opacity >= 0.9,
      clippingPlanes: this.clipEnabled ? [this.clipPlane] : [],
    });

    const threeMesh = new THREE.Mesh(geom, mat);
    const disc = classifyDiscipline(mesh.entityType);
    threeMesh.userData = {
      entityId: mesh.entityId,
      entityType: mesh.entityType,
      name: mesh.name,
      discipline: disc,
    };
    threeMesh.visible = this.disciplineVis[disc];

    if (!softContext && (!this.largeScene || disc === 'arch' && mesh.entityType === 'Wall')) {
      const edges = new THREE.EdgesGeometry(geom, 25);
      const lineMat = new THREE.LineBasicMaterial({
        color: softContext ? 0x64748b : 0x1e293b,
        transparent: true,
        opacity: softContext ? 0.35 : 0.45,
        clippingPlanes: this.clipEnabled ? [this.clipPlane] : [],
      });
      const segs = new THREE.LineSegments(edges, lineMat);
      threeMesh.add(segs);
    }

    return threeMesh;
  }

  private clearGroup(grp: THREE.Group): void {
    this.requestFrame();
    releaseObjects(grp);
  }

  private entityBounds(id: string) {
    return this.viewMode === 'base' ? this.baseBounds.get(id)
      : this.headBounds.get(id) ?? this.baseBounds.get(id);
  }

  setViewMode(mode: DiffViewMode): void {
    this.viewMode = mode;
    this.highlightEntities(this.highlighted);
    this.applyVisibility();
  }

  setToggles(opts: { showGhost?: boolean; showContext?: boolean; showPins?: boolean }): void {
    if (opts.showGhost !== undefined) this.showGhost = opts.showGhost;
    if (opts.showContext !== undefined) this.showContext = opts.showContext;
    if (opts.showPins !== undefined) {
      this.showPins = opts.showPins;
      this.pinLayer.style.display = this.showPins ? 'block' : 'none';
    }
    this.applyVisibility();
  }

  setDisciplineFilter(vis: Partial<Record<DisciplineKey, boolean>>): void {
    this.requestFrame();
    this.disciplineVis = { ...this.disciplineVis, ...vis };
    for (const grp of [
      this.addedGroup,
      this.modifiedGroup,
      this.ghostGroup,
      this.deletedGroup,
      this.contextGroup,
      this.headOnlyGroup,
      this.baseOnlyGroup,
    ]) {
      grp.traverse((obj) => {
        if (obj instanceof THREE.Mesh) {
          const disc = obj.userData?.discipline as DisciplineKey | undefined;
          if (disc) obj.visible = this.disciplineVis[disc];
        }
      });
    }
  }

  setClip(axis: ClipAxis, val: number | null): void {
    this.requestFrame();
    this.clipAxis = axis;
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
    const planes = this.clipEnabled ? [this.clipPlane] : [];
    for (const grp of [
      this.addedGroup,
      this.modifiedGroup,
      this.ghostGroup,
      this.deletedGroup,
      this.contextGroup,
      this.headOnlyGroup,
      this.baseOnlyGroup,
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
    this.linesGroup.visible = this.viewMode !== 'diff' || this.showContext;
    if (this.viewMode === 'diff') {
      this.addedGroup.visible = true;
      this.modifiedGroup.visible = true;
      this.deletedGroup.visible = true;
      this.ghostGroup.visible = this.showGhost;
      this.contextGroup.visible = this.showContext;
      this.headOnlyGroup.visible = false;
      this.baseOnlyGroup.visible = false;
    } else if (this.viewMode === 'head') {
      this.addedGroup.visible = false;
      this.modifiedGroup.visible = false;
      this.deletedGroup.visible = false;
      this.ghostGroup.visible = false;
      this.contextGroup.visible = false;
      this.headOnlyGroup.visible = true;
      this.baseOnlyGroup.visible = false;
    } else {
      this.addedGroup.visible = false;
      this.modifiedGroup.visible = false;
      this.deletedGroup.visible = false;
      this.ghostGroup.visible = false;
      this.contextGroup.visible = false;
      this.headOnlyGroup.visible = false;
      this.baseOnlyGroup.visible = true;
    }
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
  }

  hasChanges(): boolean {
    return !this.changeBox.isEmpty();
  }

  hasGeometry(id: string): boolean {
    return this.headBounds.has(id) || this.baseBounds.has(id);
  }

  fitChanges(): void {
    this.fit(this.hasChanges() ? this.changeBox : this.worldBox);
  }

  fitAll(): void {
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
    for (const x of [box.min.x, box.max.x]) for (const y of [box.min.y, box.max.y]) {
      for (const z of [box.min.z, box.max.z]) {
        const v = new THREE.Vector3(x, y, z).sub(center);
        const extent = Math.max(Math.abs(v.dot(right)) / this.camera.aspect, Math.abs(v.dot(up)));
        distance = Math.max(distance, v.dot(direction) + 1.08 * extent / slope);
      }
    }
    this.camera.far = Math.max(1000, distance * 2, (this.worldBox?.getSize(new THREE.Vector3()).length() ?? 0) * 6);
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

  flyTo(point?: Point3 | null, aabb?: Aabb3 | null, entityIds: string[] = []): void {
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

  private updatePinOverlay(): void {
    if (!this.showPins || this.pins.length === 0) return;
    if (!this.pinsDirty && this.lastPinView.equals(this.camera.matrixWorldInverse)) return;
    this.pinsDirty = false;
    this.lastPinView.copy(this.camera.matrixWorldInverse);
    const w = this.container.clientWidth;
    const h = this.container.clientHeight;
    const v = new THREE.Vector3();

    // Separate neighbouring labels in screen space only. The line ends at the original 3D anchor.
    const placed: Array<[number,number]> = [];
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
        if (placed.every(([px,py]) => Math.abs(cx-px) >= 46 || Math.abs(row-py) >= 30)) {
          cy = row;
          break;
        }
      }
      placed.push([cx,cy]);
      el.style.left = cx + 'px';
      el.style.top = cy + 'px';
      line.style.left = x + 'px';
      line.style.top = y + 'px';
      line.style.width = Math.hypot(cx-x, cy-y) + 'px';
      line.style.transform = `rotate(${Math.atan2(cy-y, cx-x)}rad)`;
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
    cancelAnimationFrame(this.animId);
    this.resizeObs.disconnect();
    this.renderer.domElement.removeEventListener('pointerdown', this.handlePointerDown);
    this.renderer.domElement.removeEventListener('pointerup', this.handlePointerUp);
    this.controls.removeEventListener('change', this.requestFrame);
    this.controls.dispose();
    this.assetRequest?.abort();
    releaseObjects(this.scene);
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
