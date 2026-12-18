import {
  Axis,
  Snap,
  SnapIndex,
  type MepSnapPrimitives,
  type WorkPlane,
  type Pick,
} from './snapping';
import { t as tx } from './i18n';
import type { Cut } from './sections';
import type { Layout } from './edition/layout';
import { Display, roomColor } from './coordination';
import { BatchedSceneRenderer, createBufferGeometryFromMeshData } from './render/batchedScene';
import {
  extractMepSnapPrimitives,
  type MepSnapPoint,
  type MepSnapSegment,
} from './render/bmbp';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import {
  assetUrl,
  type Aabb3,
  type ClashReport,
  type InstanceMeshRef,
  type Point3,
  type RenderLine,
  type RenderMesh,
  type RenderPlan,
  type RoomRow,
  type StoreyOverview,
} from './api';

// Configure Three.js for BIMbo Z-up world coordinates (zero axis swapping).
THREE.Object3D.DEFAULT_UP.set(0, 0, 1);

const selectionColor = '#2198ed';
const edgeColor = '#2c3745';
const edgeOpacity = 0.34;

export type CameraMode = 'perspective' | 'orthographic';
export type ViewPreset = 'iso' | 'top' | 'front' | 'rear' | 'left' | 'right';
export interface CameraPose {
  position: Point3;
  target: Point3;
  mode: CameraMode;
  halfHeight: number;
}

export interface PreviewMesh {
  positions: Point3[];
  indices: number[];
  normals?: Point3[];
  color?: string;
  opacity?: number;
  wireframe?: boolean;
  overlay?: boolean;
}

export interface PreviewLine {
  points?: Point3[];
  start?: Point3;
  end?: Point3;
  color?: string;
  closed?: boolean;
  dashed?: boolean;
}

export interface ViewportCallbacks {
  onSelectEntity: (entityId: string | null) => void;
  beforeAuthoring?: () => void;
}

type ActivePick =
  | { kind: 'entity'; resolve: (id: string | null) => void }
  | {
      kind: 'point';
      work: WorkPlane | undefined;
      draft: Point3[];
      onHover?: (pt: Point3) => void;
      resolve: (pt: Point3 | null) => void;
    };

interface HighlightBackup {
  mesh: THREE.Mesh;
  material: THREE.Material;
  emissiveHex: number | null;
  emissiveIntensity: number;
}

interface EdgeBatchPart {
  start: number;
  vertexCount: number;
}

interface EdgeBatchRecord {
  line: THREE.LineSegments;
  geometry: THREE.BufferGeometry;
  positions: Float32Array;
  partsByEntity: Map<string, EdgeBatchPart[]>;
  nextVertex: number;
  capacityVertices: number;
  deletedVertices: number;
}

export class BimViewport {
  private readonly container: HTMLElement;
  private readonly callbacks: ViewportCallbacks;
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene: THREE.Scene;
  private readonly labels = document.createElement('div');
  private labelCamera = '';
  private roomTags: {
    room: RoomRow;
    center: THREE.Vector3;
    box: THREE.Box3;
    tag: HTMLButtonElement | null;
  }[] = [];

  private readonly perspCamera: THREE.PerspectiveCamera;
  private readonly orthoCamera: THREE.OrthographicCamera;
  private activeCamera: THREE.PerspectiveCamera | THREE.OrthographicCamera;
  private cameraMode: CameraMode = 'perspective';
  private controls: OrbitControls;

  private readonly meshesGroup = new THREE.Group();
  private readonly edgesGroup = new THREE.Group();
  private readonly spacesGroup = new THREE.Group();
  private readonly instancesGroup = new THREE.Group();
  private readonly gridLinesGroup = new THREE.Group();
  private readonly clashesGroup = new THREE.Group();
  private readonly selectionBoxGroup = new THREE.Group();
  private readonly previewGroup = new THREE.Group();
  private readonly previewLinesGroup = new THREE.Group();

  private readonly gltfLoader = new GLTFLoader(new THREE.LoadingManager().setURLModifier(url => {
    if (!/^(blob:|data:)/.test(url)) throw new Error('Use self-contained GLB resources.');
    return url;
  }));
  private readonly gltfCache = new Map<string, Promise<THREE.Group | null>>();
  private readonly entityObjects = new Map<string, Set<THREE.Object3D>>();
  private readonly batched = new BatchedSceneRenderer({ castShadow: true });
  private edgeBatch: EdgeBatchRecord | null = null;
  private highlightedBatchedIds: string[] = [];
  private readonly roomColors = new Map<string, THREE.Color>();
  private readonly mepSnapSegments = new Map<string, MepSnapSegment[]>();
  private readonly mepSnapPoints = new Map<string, MepSnapPoint[]>();
  private readonly raycaster = new THREE.Raycaster();
  snapToObjects = true;
  private snapIndex = new SnapIndex();
  snapToGrid = false;
  private clickPointer: number | null = null;
  private readonly workPlane = new THREE.Group();
  private hoverPointer: PointerEvent | null = null;
  private refreshHover?: number;
  private readonly cursorDot = document.createElement('span');
  private readonly cursorLabel = document.createElement('span');
  private readonly pointerDownPos = new THREE.Vector2();

  private worldBounds: THREE.Box3 | null = null;
  private selectedEntityId: string | null = null;
  private highlightBackups: HighlightBackup[] = [];
  private activePick: ActivePick | null = null;
  private showEdges = true;
  private showSpaces = true;
  private showGrid = true;
  private showClashes = true;
  private display = (_id: string, _type: string) => Display.Solid;
  private readonly types = new Map<string, string>();
  private readonly studio = new THREE.Group();
  private readonly sun = new THREE.DirectionalLight('#fff8ed', 1.78);
  private readonly ground = new THREE.Mesh(
    new THREE.PlaneGeometry(1, 1),
    new THREE.ShadowMaterial({ color: '#334761', opacity: 0.09, depthWrite: false }),
  );
  private hasBuilding = false;
  private cuts: THREE.Plane[] = [];

  private applySeq = 0;
  private rafId = 0;
  private renderScheduled = false;
  private _presentationOpen = false;
  private resizeObserver: ResizeObserver;
  private hasInitialFit = false;
  private fittedPreset: ViewPreset | null = null;
  private layout: Layout | null = null;
  private originalEdges?: Float32Array;
  private readonly restZ = new WeakMap<THREE.Object3D, number>();
  private readonly floorTags = new Map<string, { button: HTMLButtonElement; point: THREE.Vector3 }>();
  private floorCamera = '';
  private readonly clock = new THREE.Clock();

  constructor(container: HTMLElement, callbacks: ViewportCallbacks) {
    this.container = container;
    this.callbacks = callbacks;

    this.scene = new THREE.Scene();
    this.renderer = new THREE.WebGLRenderer({
      alpha: true,
      antialias: true,
      powerPreference: 'high-performance',
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.outputColorSpace = THREE.SRGBColorSpace;
    // Retain catalogue and service colours, including on unlit line work.
    this.renderer.toneMapping = THREE.NoToneMapping;
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.autoUpdate = false;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.labels.className = 'room-labels';
    this.cursorLabel.className = 'plane-cursor';
    this.cursorLabel.hidden = true;
    this.cursorDot.className = 'plane-dot';
    this.cursorDot.hidden = true;
    this.dimension.className = 'dimension';
    this.dimension.hidden = true;
    this.dimension.append(this.dimensionText);
    this.container.append(
      this.renderer.domElement,
      this.labels,
      this.dimension,
      this.cursorLabel,
      this.cursorDot,
    );
    this.scene.add(this.workPlane);

    const width = Math.max(container.clientWidth, 1);
    const height = Math.max(container.clientHeight, 1);
    const aspect = width / height;

    this.perspCamera = new THREE.PerspectiveCamera(36, aspect, 0.05, 5000);
    this.perspCamera.up.set(0, 0, 1);
    this.perspCamera.position.set(18, -18, 14);

    const frustumHalf = 15;
    this.orthoCamera = new THREE.OrthographicCamera(
      -frustumHalf * aspect,
      frustumHalf * aspect,
      frustumHalf,
      -frustumHalf,
      -500,
      5000,
    );
    this.orthoCamera.up.set(0, 0, 1);
    this.orthoCamera.position.copy(this.perspCamera.position);

    this.activeCamera = this.perspCamera;
    this.controls = this.createControls(this.activeCamera);

    this.setupStudioEnvironment();

    this.meshesGroup.name = 'bimbo:meshes';
    this.meshesGroup.add(this.batched.root);
    this.edgesGroup.name = 'bimbo:edges';
    this.spacesGroup.name = 'bimbo:spaces';
    this.instancesGroup.name = 'bimbo:instances';
    this.gridLinesGroup.name = 'bimbo:gridLines';
    this.clashesGroup.name = 'bimbo:clashes';
    this.selectionBoxGroup.name = 'bimbo:selectionBox';
    this.previewGroup.name = 'bimbo:preview';
    this.previewLinesGroup.name = 'bimbo:previewLines';

    this.scene.add(
      this.meshesGroup,
      this.edgesGroup,
      this.spacesGroup,
      this.instancesGroup,
      this.gridLinesGroup,
      this.clashesGroup,
      this.selectionBoxGroup,
      this.previewGroup,
      this.previewLinesGroup,
    );

    this.handleResize();
    this.resizeObserver = new ResizeObserver(() => this.handleResize());
    this.resizeObserver.observe(this.container);

    this.renderer.domElement.addEventListener('pointerdown', this.onPointerDown);
    this.renderer.domElement.addEventListener('pointerleave', this.hideCursor);
    this.renderer.domElement.addEventListener('pointermove', this.onPointerMove);
    this.renderer.domElement.addEventListener('pointerup', this.onPointerUp);
    window.addEventListener('keydown', this.onKeyDown);

    this.requestRender();
  }

  private panning = false;

  setPanMode(on: boolean) {
    this.panning = on;
    this.configureDrag(this.controls);
    this.container.classList.toggle('panning', on);
  }

  private configureDrag(ctrl: OrbitControls) {
    ctrl.mouseButtons.LEFT = this.panning ? THREE.MOUSE.PAN : THREE.MOUSE.ROTATE;
    ctrl.touches.ONE = this.panning ? THREE.TOUCH.PAN : THREE.TOUCH.ROTATE;
  }

  private createControls(camera: THREE.PerspectiveCamera | THREE.OrthographicCamera): OrbitControls {
    const ctrl = new OrbitControls(camera, this.renderer.domElement);
    ctrl.enableDamping = true;
    ctrl.zoomToCursor = true;
    this.configureDrag(ctrl);
    ctrl.dampingFactor = 0.08;
    ctrl.screenSpacePanning = true;
    ctrl.maxDistance = 2000;
    ctrl.minDistance = 0.2;
    ctrl.target.set(0, 0, 0);
    ctrl.addEventListener('change', () => {
      this.fittedPreset = null;
      camera.updateMatrixWorld();
      // A stationary pointer receives no new move event after wheel zoom or damping.
      // Refresh once the camera settles so the marker matches the next click.
      if (this.hoverPointer) {
        this.cursorDot.hidden = this.cursorLabel.hidden = true;
        window.clearTimeout(this.refreshHover);
        this.refreshHover = window.setTimeout(() => {
          if (this.hoverPointer) this.onPointerMove(this.hoverPointer);
        }, 60);
      }
      this.projectDimension();
      this.onCameraChange?.();
      this.requestRender();
    });
    ctrl.update();
    return ctrl;
  }

  private setupStudioEnvironment(): void {
    const hemi = new THREE.HemisphereLight('#fafbff', '#eee9e4', 1.9);
    hemi.position.set(0, 0, 1);
    const fill = new THREE.DirectionalLight('#eef5ff', 0.74);
    fill.position.set(4, 3, 2);
    this.sun.position.set(-0.4, -0.55, 1);
    this.sun.castShadow = true;
    this.sun.shadow.mapSize.set(1024, 1024);
    this.ground.receiveShadow = true;
    this.ground.visible = false;
    this.ground.renderOrder = -2;
    this.scene.add(hemi, this.sun, this.sun.target, fill, this.ground);

    // Construction grid in XY. Keep the dashed BIM axes visually distinct.
    const grid = new THREE.GridHelper(160, 80, '#acb9c9', '#c4ceda');
    grid.rotation.x = Math.PI / 2;
    grid.material.transparent = true;
    grid.material.depthWrite = false;
    grid.material.opacity = 0.14;
    grid.renderOrder = -1;
    this.studio.add(grid);
    this.scene.add(this.studio);
  }

  // The receiving surface is transparent outside the shadow, cannot be
  // picked, and disappears in section and outline views. Cache a single
  // shadow map across camera movements. Only opaque batches cast onto it.
  private updateStudio(): void {
    const bounds = this.worldBounds;
    this.hasBuilding = false;
    this.ground.visible = false;
    if (!bounds || bounds.isEmpty()) return;
    const center = bounds.getCenter(new THREE.Vector3());
    const radius = Math.max(1, bounds.getSize(new THREE.Vector3()).length() * 0.55);
    this.studio.position.set(
      Math.round(center.x / 2) * 2,
      Math.round(center.y / 2) * 2,
      Math.min(0, bounds.min.z) - 0.002,
    );
    this.ground.position.set(center.x, center.y, bounds.min.z - 0.01);
    this.ground.scale.set(4 * radius, 4 * radius, 1);
    this.sun.target.position.copy(center);
    this.sun.position
      .set(-0.4, -0.55, 1)
      .multiplyScalar(2 * radius)
      .add(center);
    const camera = this.sun.shadow.camera;
    camera.top = camera.right = radius;
    camera.left = camera.bottom = -radius;
    camera.far = 4 * radius;
    camera.updateProjectionMatrix();
    this.renderer.shadowMap.needsUpdate = true;
  }

  private handleResize(): void {
    const width = Math.max(this.container.clientWidth, 1);
    const height = Math.max(this.container.clientHeight, 1);
    const aspect = width / height;

    this.renderer.setSize(width, height, false);

    this.perspCamera.aspect = aspect;
    this.perspCamera.updateProjectionMatrix();

    const halfH = (this.orthoCamera.top - this.orthoCamera.bottom) / 2;
    this.orthoCamera.left = -halfH * aspect;
    this.orthoCamera.right = halfH * aspect;
    this.orthoCamera.updateProjectionMatrix();
    // Keep an automatically composed view intact on a narrow screen. A manual
    // orbit, pan, zoom or focus belongs to the user and survives panel changes.
    if (this.fittedPreset && this.worldBounds) this.setViewPreset(this.fittedPreset);
    this.projectDimension();
    this.requestRender();
  }

  get presentationOpen(): boolean {
    return this._presentationOpen;
  }

  set presentationOpen(open: boolean) {
    if (this._presentationOpen === open) return;
    this._presentationOpen = open;
    if (!open) this.requestRender();
  }

  requestRender = (): void => {
    if (this.renderScheduled || this._presentationOpen) return;
    this.renderScheduled = true;
    this.rafId = window.requestAnimationFrame(this.renderFrame);
  };

  private renderFrame = (): void => {
    this.renderScheduled = false;
    this.rafId = 0;
    if (this._presentationOpen) return;
    const elapsed = this.clock.getElapsedTime();

    const hasPulsingClashes =
      this.clashesGroup.visible && this.clashesGroup.children.length > 0;
    if (hasPulsingClashes) {
      const pulse = 1 + 0.18 * Math.sin(elapsed * 4.2);
      for (const child of this.clashesGroup.children) {
        if (child.userData.isClashHalo) {
          child.scale.setScalar(pulse);
        }
      }
    }

    const controlsMoving = this.controls.update();
    this.renderer.render(this.scene, this.activeCamera);
    this.projectRooms();
    this.projectFloors();

    if (hasPulsingClashes || controlsMoving) {
      this.requestRender();
    }
  };

  setCameraMode(mode: CameraMode): void {
    if (this.cameraMode === mode) return;
    const prevTarget = this.controls.target.clone();
    const prevPos = this.activeCamera.position.clone();
    const dist = Math.max(prevPos.distanceTo(prevTarget), 0.5);

    this.cameraMode = mode;
    if (mode === 'orthographic') {
      const width = Math.max(this.container.clientWidth, 1);
      const height = Math.max(this.container.clientHeight, 1);
      const aspect = width / height;
      const halfH = dist * Math.tan(THREE.MathUtils.degToRad(this.perspCamera.fov / 2));
      this.orthoCamera.left = -halfH * aspect;
      this.orthoCamera.right = halfH * aspect;
      this.orthoCamera.top = halfH;
      this.orthoCamera.bottom = -halfH;
      this.orthoCamera.zoom = 1;
      this.orthoCamera.position.copy(prevPos);
      this.orthoCamera.up.set(0, 0, 1);
      this.orthoCamera.updateProjectionMatrix();
      this.activeCamera = this.orthoCamera;
    } else {
      const halfH =
        (this.orthoCamera.top - this.orthoCamera.bottom) / (2 * Math.max(this.orthoCamera.zoom, 0.05));
      const newDist = halfH / Math.tan(THREE.MathUtils.degToRad(this.perspCamera.fov / 2));
      const dir = prevPos.clone().sub(prevTarget);
      if (dir.lengthSq() < 1e-8) {
        dir.set(1, -1, 1);
      }
      dir.normalize().multiplyScalar(Math.max(newDist, 0.5));
      this.perspCamera.position.copy(prevTarget).add(dir);
      this.perspCamera.up.set(0, 0, 1);
      this.perspCamera.updateProjectionMatrix();
      this.activeCamera = this.perspCamera;
    }

    this.controls.dispose();
    this.controls = this.createControls(this.activeCamera);
    this.controls.target.copy(prevTarget);
    this.controls.update();
    this.requestRender();
  }

  cameraPose(): CameraPose {
    return {
      position: this.activeCamera.position.toArray(),
      target: this.controls.target.toArray(),
      mode: this.cameraMode,
      halfHeight: this.orthoCamera.top / this.orthoCamera.zoom,
    };
  }

  restoreCamera(pose: CameraPose) {
    this.setCameraMode(pose.mode);
    this.fittedPreset = null;
    // Flush damping before replacing the target and position.
    this.controls.enableDamping = false;
    this.controls.update();
    this.controls.enableDamping = true;
    // Keep the stored framing for the next projection switch as well.
    const half = pose.halfHeight;
    const cam = this.orthoCamera;
    cam.top = half;
    cam.bottom = -half;
    cam.right = half * this.perspCamera.aspect;
    cam.left = -cam.right;
    cam.zoom = 1;
    cam.updateProjectionMatrix();
    this.controls.target.fromArray(pose.target);
    this.activeCamera.position.fromArray(pose.position);
    this.controls.update();
    this.requestRender();
  }

  getCameraMode(): CameraMode {
    return this.cameraMode;
  }

  onCameraChange?: () => void;

  viewAxes(): { x: [number, number]; y: [number, number]; z: [number, number] } {
    // Camera right and down expressed in world coordinates.
    const m = this.activeCamera.matrixWorld.elements;
    return { x: [m[0], -m[4]], y: [m[1], -m[5]], z: [m[2], -m[6]] };
  }

  zoomBy(factor: number): void {
    if (!Number.isFinite(factor) || factor <= 0) return;
    this.fittedPreset = null;
    const camera = this.activeCamera;
    if (camera instanceof THREE.OrthographicCamera) {
      camera.zoom = THREE.MathUtils.clamp(camera.zoom * factor, 0.01, 1000);
      camera.updateProjectionMatrix();
    } else {
      const offset = camera.position.clone().sub(this.controls.target);
      const distance = THREE.MathUtils.clamp(
        offset.length() / factor,
        this.controls.minDistance,
        this.controls.maxDistance,
      );
      camera.position.copy(this.controls.target).add(offset.setLength(distance));
    }
    this.controls.update();
    this.requestRender();
  }

  setShowEdges(show: boolean): void {
    this.showEdges = show;
    this.edgesGroup.visible = show;
    this.requestRender();
  }

  setShowSpaces(show: boolean): void {
    this.showSpaces = show;
    this.spacesGroup.visible = show;
    this.batched.setSpacesVisible(show);
    if (this.selectedEntityId && this.types.get(this.selectedEntityId) === 'Space') {
      this.applySelectionHighlight(this.selectedEntityId);
    }
    this.requestRender();
  }

  setShowGrid(show: boolean): void {
    this.showGrid = show;
    this.gridLinesGroup.visible = show;
    const background = show && !this.workPlane.children.length;
    this.studio.visible = background && !!this.container.closest('.is-editing');
    this.container.classList.toggle('dotted', background && !this.studio.visible);
    this.requestRender();
  }

  setShowClashes(show: boolean): void {
    this.showClashes = show;
    this.clashesGroup.visible = show;
    this.requestRender();
  }

  hasGeometry(id: string): boolean {
    return this.types.has(id);
  }

  selectable(id: string): boolean {
    if (!this.isSolid(id) || (this.types.get(id) === 'Space' && !this.showSpaces)) return false;
    const bounds = this.cuts.length && this.computeEntityBox(id);
    return !bounds || this.kept(bounds);
  }

  inView(id: string): boolean {
    const type = this.types.get(id);
    return !!type && this.display(id, type) !== Display.Hidden;
  }

  setRoomLabels(rooms: RoomRow[], zone: string): void {
    this.labels.replaceChildren();
    this.roomTags = [];
    this.roomColors.clear();
    const rows = new Map(rooms.map((room) => [room.id, room]));
    for (const [id, type] of this.types) {
      if (type !== 'Space') continue;
      this.batched.setEntityColor(
        id,
        id === this.selectedEntityId ? new THREE.Color(selectionColor) : null,
      );
    }
    this.batched.setGroupOpacity('spaces', rooms.length > 0 ? 0.48 : null);
    for (const [id, type] of this.types) {
      if (type !== 'Space') continue;
      const room = rows.get(id);
      if (!room || !this.batched.isEntityVisible(id)) continue;
      const color = new THREE.Color(roomColor(room, zone));
      this.roomColors.set(id, color);
      if (id !== this.selectedEntityId) {
        this.batched.setEntityColor(id, color);
      }
      const box = this.batched.getEntityBoundingBox(id, new THREE.Box3());
      if (!box) continue;
      const center = box.getCenter(new THREE.Vector3());
      this.roomTags.push({ room, center, box, tag: null });
    }
    this.labelCamera = '';
    this.requestRender();
  }

  private projectRooms(): void {
    if (!this.roomTags.length) return;
    const camera = this.activeCamera;
    const key =
      camera.matrixWorld.elements.join() +
      camera.projectionMatrix.elements.join() +
      this.container.clientWidth +
      '/' +
      this.container.clientHeight;
    if (key === this.labelCamera) return;
    this.labelCamera = key;
    const width = this.container.clientWidth;
    const height = this.container.clientHeight;
    const pt = new THREE.Vector3();
    const occupied: [number, number][] = [];
    for (const item of this.roomTags) {
      const { room, center, box } = item;
      if (item.tag) item.tag.hidden = true;
      if (occupied.length >= 80) continue;
      pt.copy(center);
      if (!this.kept(box)) continue;
      for (const plane of this.cuts) {
        if (plane.distanceToPoint(pt) < 0) plane.projectPoint(pt, pt);
      }
      pt.project(camera);
      const x = ((1 + pt.x) * width) / 2;
      const middle = ((1 - pt.y) * height) / 2;
      if (Math.abs(pt.z) > 1 || x < 60 || x > width - 60 || middle < 0 || middle > height) continue;
      // Try a small nudge within half a label height before dropping a crowded tag.
      const y = [middle, middle - 20, middle + 20].find(
        (candidate) =>
          candidate >= 72 &&
          candidate <= height - 90 &&
          !occupied.some(([a, b]) => Math.abs(a - x) < 120 && Math.abs(b - candidate) < 42),
      );
      if (y === undefined) continue;
      occupied.push([x, y]);
      if (!item.tag) {
        const label = document.createElement('button');
        label.className = 'room-label';
        label.title = room.name;
        const name = document.createElement('strong');
        name.textContent = room.name;
        label.append(name, [room.number, room.areaM2.toFixed(2) + tx(' m²')].filter(Boolean).join(' · '));
        label.onclick = () => this.callbacks.onSelectEntity(room.id);
        this.labels.append(label);
        item.tag = label;
      }
      item.tag.hidden = false;
      item.tag.style.transform =
        'translate(' + Math.round(x) + 'px, ' + Math.round(y) + 'px) translate(-50%, -50%)';
    }
  }

  getBounds(): Aabb3 | null {
    if (!this.worldBounds || this.worldBounds.isEmpty()) return null;
    return { min: this.worldBounds.min.toArray(), max: this.worldBounds.max.toArray() };
  }

  private kept(bounds: THREE.Box3) {
    // All cuts are axis-aligned. Check the farthest corner on the retained side.
    return this.cuts.every(
      (p) => Math.max(p.distanceToPoint(bounds.min), p.distanceToPoint(bounds.max)) >= 0,
    );
  }

  setSections(cuts: Cut[]) {
    this.labelCamera = '';
    this.cuts = cuts.map(({ axis, position, flip }) => {
      const sign = flip ? 1 : -1;
      return new THREE.Plane(new THREE.Vector3().setComponent(axis, sign), -sign * position);
    });
    this.renderer.clippingPlanes = this.cuts;
    this.batched.setClippingPlanes(this.cuts);
    this.projectDimension();
    this.ground.visible = this.hasBuilding && !this.cuts.length && !this.layout;
    this.requestRender();
  }

  private isSolid(id: string): boolean {
    const type = this.types.get(id);
    return !type || this.display(id, type) === Display.Solid;
  }

  setDisplay(display: (id: string, type: string) => Display, outlineMode: boolean): void {
    this.snapIndex.reset();
    this.display = display;
    this.hasBuilding = false;
    const visibilityChanged = this.batched.applyVisibility((meta) => {
      const visible = this.isSolid(meta.entityId);
      if (
        visible &&
        (meta.entityType === 'Wall' ||
          meta.entityType === 'Slab' ||
          meta.entityType === 'Mass' ||
          meta.entityType === 'Footing')
      ) {
        this.hasBuilding = true;
      }
      return visible;
    });
    if (visibilityChanged) {
      this.renderer.shadowMap.needsUpdate = true;
    }
    this.ground.visible = this.hasBuilding && !this.cuts.length && !this.layout;
    for (const [id, objects] of this.entityObjects) {
      const visible = this.isSolid(id);
      for (const object of objects) object.visible = visible;
    }
    const batch = this.edgeBatch;
    if (batch) {
      const material = batch.line.material as THREE.LineBasicMaterial;
      material.color.set(outlineMode ? '#566d85' : edgeColor);
      material.opacity = outlineMode ? 0.39 : edgeOpacity;
      // Use an index to skip hidden edge ranges without copying vertex data.
      const ranges: EdgeBatchPart[] = [];
      let count = 0;
      for (const [id, parts] of batch.partsByEntity) {
        const mode = display(id, this.types.get(id) ?? '');
        if (mode === Display.Hidden || (outlineMode && mode !== Display.Edges)) continue;
        for (const part of parts) {
          ranges.push(part);
          count += part.vertexCount;
        }
      }
      let index = batch.geometry.getIndex();
      // The unfiltered model can keep drawing the original packed vertex buffer.
      // Removed ranges are already zeroed by removeBatchedEdges.
      if (!index && count === batch.nextVertex - batch.deletedVertices) {
        batch.geometry.setDrawRange(0, batch.nextVertex);
      } else {
        if (!index || index.count < count) {
          index = new THREE.BufferAttribute(new Uint32Array(batch.capacityVertices), 1);
          batch.geometry.setIndex(index);
        }
        let offset = 0;
        for (const part of ranges) {
          for (let i = 0; i < part.vertexCount; ++i) index.array[offset++] = part.start + i;
        }
        index.needsUpdate = true;
        batch.geometry.setDrawRange(0, count);
      }
    }
    this.applySelectionHighlight(this.selectedEntityId);
    this.requestRender();
  }

  // Authoring coordinates and batch geometry are immutable during storey separation.
  // Only packed edge lines need an unshifted buffer because they share one draw call.
  setLayout(next: Layout | null, levels: StoreyOverview[] = []) {
    if (this.layout === next) return;
    this.layout = next;
    this.snapIndex.reset();
    for (const id of this.batched.getEntityIds()) {
      this.batched.setEntityZOffset(id, this.lift(id));
    }
    for (const [id, objects] of this.entityObjects) {
      for (const obj of objects) {
        const base = this.restZ.get(obj) ?? (obj.matrixAutoUpdate ? obj.position.z : obj.matrix.elements[14]);
        this.restZ.set(obj, base);
        if (obj.matrixAutoUpdate) obj.position.z = base + this.lift(id);
        else obj.matrix.elements[14] = base + this.lift(id);
        obj.updateMatrixWorld(true);
      }
    }
    const edge = this.edgeBatch;
    if (edge) {
      const rest = this.originalEdges ?? edge.positions.slice(0, edge.nextVertex * 3);
      for (const [id, parts] of edge.partsByEntity) {
        const dz = this.lift(id);
        for (const p of parts)
          for (let j = p.start * 3 + 2; j < (p.start + p.vertexCount) * 3; j += 3)
            edge.positions[j] = rest[j]! + dz;
      }
      const attr = edge.geometry.getAttribute('position') as THREE.BufferAttribute;
      attr.clearUpdateRanges();
      attr.needsUpdate = true;
      this.originalEdges = next ? rest : undefined;
    }
    this.updateBatchBounds();
    this.renderer.shadowMap.needsUpdate = true;
    for (const tag of this.floorTags.values()) tag.button.remove();
    this.floorTags.clear();
    this.floorCamera = '';
    if (next) {
      const boxes = new Map<string, THREE.Box3>();
      for (const [id, type] of this.types) {
        const floor = next.floorOf(id);
        if (!floor || type.startsWith('Mep') || type === 'Space') continue;
        const b = this.computeEntityBox(id);
        if (b) boxes.set(floor, (boxes.get(floor) ?? new THREE.Box3()).union(b));
      }
      for (const [i, s] of levels.entries()) {
        const box = boxes.get(s.id);
        if (!box) continue;
        const point = box.min.clone();
        point.z = s.elevation + this.lift(s.id) + s.height * 0.45;
        const button = document.createElement('button');
        button.textContent =
          s.name.match(/^-?\d+(?=\s|$)/)?.[0]?.padStart(2, '0') ?? String(i + 1).padStart(2, '0');
        button.className = 'level-flag';
        button.title = s.name;
        button.setAttribute('aria-label', s.name);
        button.onclick = () => this.callbacks.onSelectEntity(s.id);
        this.container.append(button);
        this.floorTags.set(s.id, { button, point });
      }
    }
    this.markFloor();
    this.requestRender();
  }

  private lift(id: string) {
    return this.layout?.offsets.get(id) ?? 0;
  }
  private markFloor() {
    const floor = this.layout?.floorOf(this.selectedEntityId ?? '');
    for (const [id, tag] of this.floorTags) tag.button.setAttribute('aria-pressed', String(floor === id));
  }
  private projectFloors() {
    if (!this.floorTags.size) return;
    const camera = this.activeCamera;
    const w = this.container.clientWidth,
      h = this.container.clientHeight;
    const key = camera.matrixWorld.elements.join() + camera.projectionMatrix.elements.join() + w + '/' + h;
    if (this.floorCamera === key) return;
    this.floorCamera = key;
    const used: number[] = [];
    for (const { button, point } of this.floorTags.values()) {
      const p = point.clone().project(camera);
      const x = ((p.x + 1) * w) / 2,
        y = ((1 - p.y) * h) / 2;
      button.hidden =
        Math.abs(p.z) > 1 ||
        x < 15 ||
        x > w ||
        y < 65 ||
        y > h - 65 ||
        used.some((v) => Math.abs(v - y) < 25);
      if (button.hidden) continue;
      used.push(y);
      button.style.transform = 'translate(' + Math.max(6, x - 57) + 'px,' + (y - 12) + 'px)';
    }
  }

  async applyRenderPlan(plan: RenderPlan): Promise<void> {
    this.setLayout(null);
    this.snapIndex.reset();
    const seq = ++this.applySeq;

    this.clearHighlights();
    this.batched.clear();
    this.disposeGroup(this.edgesGroup);
    this.disposeGroup(this.spacesGroup);
    this.disposeGroup(this.instancesGroup);
    this.disposeGroup(this.gridLinesGroup);
    this.entityObjects.clear();
    this.roomColors.clear();
    this.mepSnapSegments.clear();
    this.mepSnapPoints.clear();
    this.types.clear();
    this.edgeBatch = null;
    this.highlightedBatchedIds = [];

    this.edgesGroup.visible = this.showEdges;
    this.spacesGroup.visible = this.showSpaces;
    this.batched.setSpacesVisible(this.showSpaces);
    this.gridLinesGroup.visible = this.showGrid;

    if (plan.templates && plan.templates.length > 0) {
      this.batched.registerTemplates(plan.templates);
    }
    this.batched.prepare(plan, (m) => (m.entityType === 'Space' ? { groupTag: 'spaces' } : undefined));

    for (const m of plan.meshes) {
      this.addRenderMesh(m);
    }
    for (const inst of plan.templateInstances ?? []) {
      this.types.set(inst.entityId, inst.entityType);
      this.batched.addTemplateInstance(
        inst,
        inst.entityType === 'Space' ? { groupTag: 'spaces' } : undefined,
      );
    }
    this.recordMepSnapPrimitives(plan);

    for (const line of plan.lines) {
      this.addGridLine(line);
    }

    this.batched.updateBounds();
    this.worldBounds = this.computeBounds(plan.worldAabb);
    this.updateStudio();
    if (!this.hasInitialFit && this.worldBounds) {
      this.fitToModel();
      this.hasInitialFit = true;
    }
    this.requestRender();

    const instances = plan.instances ?? [];
    if (instances.length > 0) {
      await Promise.all(instances.map((inst) => this.addInstance(inst, seq)));
      if (seq !== this.applySeq) return;
      this.worldBounds = this.computeBounds(plan.worldAabb);
      this.updateStudio();
      this.requestRender();
    }
  }

  async applyRenderPlanDelta(plan: RenderPlan, affectedEntityIds: string[]): Promise<void> {
    this.setLayout(null);
    this.snapIndex.reset();
    const seq = ++this.applySeq;
    this.clearHighlights();
    this.gridLinesGroup.visible = this.showGrid;

    for (const entityId of affectedEntityIds) {
      this.types.delete(entityId);
      this.roomColors.delete(entityId);
      this.mepSnapSegments.delete(entityId);
      this.mepSnapPoints.delete(entityId);
      this.removeEntityObjects(entityId);
    }
    if (plan.templates && plan.templates.length > 0) {
      this.batched.registerTemplates(plan.templates);
    }
    for (const mesh of plan.meshes) {
      this.addRenderMesh(mesh);
    }
    for (const inst of plan.templateInstances ?? []) {
      this.types.set(inst.entityId, inst.entityType);
      this.batched.addTemplateInstance(
        inst,
        inst.entityType === 'Space' ? { groupTag: 'spaces' } : undefined,
      );
    }
    this.recordMepSnapPrimitives(plan);
    for (const line of plan.lines) {
      this.addGridLine(line);
    }
    this.batched.updateBounds();
    this.worldBounds = this.computeSceneMeshBox();
    this.updateStudio();
    this.requestRender();

    const instances = plan.instances ?? [];
    if (instances.length > 0) {
      await Promise.all(instances.map((inst) => this.addInstance(inst, seq)));
      if (seq !== this.applySeq) return;
      this.worldBounds = this.computeSceneMeshBox();
      this.updateStudio();
      this.requestRender();
    }
  }

  getSceneStats(): { meshes: number; instances: number; lines: number; drawCalls: number } {
    const instanceIds = new Set<string>();
    this.instancesGroup.traverse((obj) => {
      const entityId = obj.userData.entityId;
      if (typeof entityId === 'string' && entityId.length > 0) {
        instanceIds.add(entityId);
      }
    });
    return {
      meshes: this.batched.getInstanceCount() + this.spacesGroup.children.length,
      instances: instanceIds.size,
      lines: this.gridLinesGroup.children.length,
      drawCalls: this.renderer.info.render.calls,
    };
  }

  resetInitialFit(): void {
    this.hasInitialFit = false;
    this.fittedPreset = null;
    this.requestRender();
  }

  setClashes(clashes: ClashReport[]): void {
    this.disposeGroup(this.clashesGroup);
    this.clashesGroup.visible = this.showClashes;

    const coreGeo = new THREE.SphereGeometry(0.16, 16, 12);
    const haloGeo = new THREE.SphereGeometry(0.32, 16, 12);

    clashes.forEach((clash, idx) => {
      const coreMat = new THREE.MeshBasicMaterial({
        color: '#ef4444',
      });
      const core = new THREE.Mesh(coreGeo.clone(), coreMat);
      core.position.set(clash.point[0], clash.point[1], clash.point[2] + this.lift(clash.entityA));
      core.userData.entityId = clash.entityA;
      core.userData.clashIndex = idx;

      const haloMat = new THREE.MeshBasicMaterial({
        color: '#f87171',
        transparent: true,
        opacity: 0.32,
        depthWrite: false,
        forceSinglePass: true,
      });
      const halo = new THREE.Mesh(haloGeo.clone(), haloMat);
      halo.position.copy(core.position);
      halo.userData.isClashHalo = true;
      halo.userData.entityId = clash.entityA;

      this.clashesGroup.add(core, halo);
    });

    coreGeo.dispose();
    haloGeo.dispose();
    this.requestRender();
  }

  setSelectedEntity(entityId: string | null): void {
    this.selectedEntityId = entityId;
    this.markFloor();
    this.applySelectionHighlight(entityId);
  }

  fitToModel(): void {
    this.setViewPreset('iso');
  }

  setViewPreset(preset: ViewPreset): void {
    // Fit the visible geometry. Long datum lines or hidden disciplines
    // must not shrink a building to a small patch in the middle.
    const box = new THREE.Box3();
    for (const [id, type] of this.types) {
      if (this.display(id, type) === Display.Hidden || (type === 'Space' && !this.showSpaces)) continue;
      const bounds = this.computeEntityBox(id);
      if (bounds) box.union(bounds);
    }
    if (box.isEmpty() && this.worldBounds) box.copy(this.worldBounds);
    const center = box.isEmpty() ? new THREE.Vector3(0, 0, 1.5) : box.getCenter(new THREE.Vector3());
    const half = box.isEmpty()
      ? new THREE.Vector3(6, 6, 3)
      : box.getSize(new THREE.Vector3()).multiplyScalar(0.5);

    // Stay just clear of the pole so OrbitControls has a stable up vector.
    const back =
      preset === 'top'
        ? new THREE.Vector3(0, -0.0001, 1)
        : preset === 'front'
          ? new THREE.Vector3(0, -1, 0)
          : preset === 'rear'
            ? new THREE.Vector3(0, 1, 0)
            : preset === 'left'
              ? new THREE.Vector3(-1, 0, 0)
              : preset === 'right'
                ? new THREE.Vector3(1, 0, 0)
                : this.layout
                  ? this.layout.alongY
                    ? new THREE.Vector3(0.83, -0.56, 0.32)
                    : new THREE.Vector3(0.56, -0.83, 0.32)
                  : new THREE.Vector3(0.57, -0.82, 0.85);
    back.normalize();
    const right = new THREE.Vector3(-back.y, back.x, 0).normalize();
    const up = back.clone().cross(right);
    const aspect = this.perspCamera.aspect;
    const slope = Math.tan(THREE.MathUtils.degToRad(this.perspCamera.fov / 2));
    const fitWidth = 0.82 * aspect;
    const fitHeight = 0.71;
    const extent = (direction: THREE.Vector3) =>
      Math.abs(direction.x) * half.x + Math.abs(direction.y) * half.y + Math.abs(direction.z) * half.z;

    let distance: number;
    if (this.activeCamera instanceof THREE.OrthographicCamera) {
      const halfH = Math.max(extent(right) / fitWidth, extent(up) / fitHeight, 0.5);
      const camera = this.orthoCamera;
      camera.left = -halfH * aspect;
      camera.right = halfH * aspect;
      camera.top = halfH;
      camera.bottom = -halfH;
      camera.zoom = 1;
      camera.updateProjectionMatrix();
      distance = Math.max(halfH / slope, extent(back) + 1);
      center.addScaledVector(up, -halfH * 0.035);
    } else {
      // For each frustum side solve axis·p <= k * (distance - back·p)
      // over the box. Opposite sides have different near corners in an
      // oblique view. Shift the target to balance their projected margins.
      const fit = (axis: THREE.Vector3, span: number) => {
        const k = slope * span;
        const hi = extent(axis.clone().addScaledVector(back, k));
        const lo = extent(axis.clone().addScaledVector(back, -k));
        center.addScaledVector(axis, (hi - lo) / 2);
        return (hi + lo) / (2 * k);
      };
      distance = Math.max(fit(right, fitWidth), fit(up, fitHeight), extent(back) + 0.5, 1.5);
      center.addScaledVector(up, -distance * slope * 0.035);
    }

    // Drain any remaining inertial drag before moving to the exact preset.
    this.controls.enableDamping = false;
    this.controls.update();
    this.controls.enableDamping = true;
    this.controls.maxDistance = Math.max(2000, distance * 2);
    this.activeCamera.far = Math.max(5000, distance * 4);
    this.activeCamera.updateProjectionMatrix();
    this.controls.target.copy(center);
    this.activeCamera.position.copy(center).addScaledVector(back, distance);
    this.controls.update();
    this.fittedPreset = preset;
    this.requestRender();
  }

  focusPoint(pt: Point3, distance = 4.5, entityId?: string): void {
    this.fittedPreset = null;
    const target = new THREE.Vector3(pt[0], pt[1], pt[2] + (entityId ? this.lift(entityId) : 0));
    const dir = this.activeCamera.position.clone().sub(this.controls.target);
    if (dir.lengthSq() < 1e-6) {
      dir.set(1, -1, 0.8);
    }
    dir.normalize().multiplyScalar(distance);
    this.controls.target.copy(target);
    this.activeCamera.position.copy(target).add(dir);
    if (this.activeCamera instanceof THREE.OrthographicCamera) {
      const width = Math.max(this.container.clientWidth, 1);
      const height = Math.max(this.container.clientHeight, 1);
      const aspect = width / height;
      const halfH = distance * 0.5;
      this.orthoCamera.left = -halfH * aspect;
      this.orthoCamera.right = halfH * aspect;
      this.orthoCamera.top = halfH;
      this.orthoCamera.bottom = -halfH;
      this.orthoCamera.zoom = 1;
      this.orthoCamera.updateProjectionMatrix();
    }
    this.controls.update();
    this.requestRender();
  }

  focusEntity(entityId: string): void {
    this.focusEntities([entityId]);
  }

  focusEntities(ids: string[]): void {
    const box = new THREE.Box3();
    for (const id of ids) {
      const bounds = this.computeEntityBox(id);
      if (bounds) box.union(bounds);
    }
    if (box.isEmpty()) return;
    const center = new THREE.Vector3();
    const sphere = new THREE.Sphere();
    box.getCenter(center);
    box.getBoundingSphere(sphere);
    const dist = Math.max((sphere.radius * 2.8) / Math.min(1, this.perspCamera.aspect), 3.0);
    this.focusPoint([center.x, center.y, center.z], dist);
  }

  pickEntity(): Promise<string | null> {
    this.cancelActivePick();
    return new Promise((resolve) => {
      this.activePick = { kind: 'entity', resolve };
      this.labels.inert = true;
      this.renderer.domElement.style.cursor = 'crosshair';
    });
  }

  measurement: { start: Point3; end: Point3; length: number; complete: boolean } | null = null;
  private readonly dimension = document.createElement('div');
  private readonly dimensionText = document.createElement('span');

  measure(start?: Point3, end?: Point3, complete = false) {
    this.measurement =
      start && end
        ? { start, end, complete, length: new THREE.Vector3(...start).distanceTo(new THREE.Vector3(...end)) }
        : null;
    this.projectDimension();
    this.requestRender();
  }

  private projectDimension() {
    const data = this.measurement;
    const line = this.dimension;
    if (!data) {
      line.hidden = true;
      return;
    }
    const { start, end, complete, length } = data;
    const a = new THREE.Vector3(...start),
      b = new THREE.Vector3(...end);
    line.hidden = this.cuts.some((p) => p.distanceToPoint(a) < -1e-5 || p.distanceToPoint(b) < -1e-5);
    a.project(this.activeCamera);
    b.project(this.activeCamera);
    if (line.hidden || Math.abs(a.z) > 1 || Math.abs(b.z) > 1) {
      line.hidden = true;
      return;
    }
    const w = this.container.clientWidth / 2,
      h = this.container.clientHeight / 2;
    const dx = (b.x - a.x) * w,
      dy = (a.y - b.y) * h,
      angle = Math.atan2(dy, dx);
    line.style.width = Math.hypot(dx, dy) + 'px';
    line.style.transform =
      'translate(' + (a.x + 1) * w + 'px,' + (1 - a.y) * h + 'px) rotate(' + angle + 'rad)';
    line.classList.toggle('complete', complete);
    this.dimensionText.style.transform = 'translate(-50%,-50%) rotate(' + -angle + 'rad)';
    this.dimensionText.hidden = length < 0.00001;
    this.dimensionText.textContent = length.toFixed(3) + ' ' + tx('m');
  }

  pickPoint(
    plane?: number | WorkPlane,
    onHover?: (pt: Point3) => void,
    draft: Point3[] = [],
  ): Promise<Point3 | null> {
    this.callbacks.beforeAuthoring?.();
    this.cancelActivePick();
    return new Promise((resolve) => {
      const work = typeof plane === 'number' ? { axis: Axis.Z, position: plane } : plane;
      this.activePick = { kind: 'point', work, draft, onHover, resolve };
      if (work) this.showPlane(work);
      this.labels.inert = true;
      this.renderer.domElement.style.cursor = 'crosshair';
      this.requestRender();
    });
  }

  cancelPick(): void {
    this.cancelActivePick();
  }

  setPreviewLines(lines: PreviewLine[]): void {
    if (lines.length && this.layout) this.callbacks.beforeAuthoring?.();
    this.disposeGroup(this.previewLinesGroup);
    for (const line of lines) {
      const rawPts: Point3[] = line.points
        ? [...line.points]
        : line.start && line.end
          ? [line.start, line.end]
          : [];
      if (rawPts.length < 2) continue;
      if (line.closed) {
        const first = rawPts[0];
        if (first) rawPts.push(first);
      }

      const vectors = rawPts.map((p) => new THREE.Vector3(p[0], p[1], p[2] + 0.004));
      const geo = new THREE.BufferGeometry().setFromPoints(vectors);
      const color = line.color ?? selectionColor;
      if (line.dashed) {
        const mat = new THREE.LineDashedMaterial({
          color,
          dashSize: 0.35,
          gapSize: 0.2,
          transparent: true,
          opacity: 0.95,
          depthTest: false,
        });
        const l = new THREE.Line(geo, mat);
        l.computeLineDistances();
        l.renderOrder = 999;
        this.previewLinesGroup.add(l);
      } else {
        const mat = new THREE.LineBasicMaterial({
          color,
          transparent: true,
          opacity: 0.95,
          depthTest: false,
        });
        const l = new THREE.Line(geo, mat);
        l.renderOrder = 999;
        this.previewLinesGroup.add(l);
      }
    }
    this.requestRender();
  }

  setPreview(meshes: PreviewMesh[]): void {
    if (meshes.length && this.layout) this.callbacks.beforeAuthoring?.();
    this.clearPreview();
    for (const m of meshes) {
      const vertCount = m.positions.length;
      if (vertCount === 0 || m.indices.length === 0) continue;

      const posArr = new Float32Array(vertCount * 3);
      const normArr = new Float32Array(vertCount * 3);
      for (let i = 0; i < vertCount; i++) {
        const p = m.positions[i];
        const n = m.normals?.[i];
        if (p) {
          posArr[i * 3] = p[0];
          posArr[i * 3 + 1] = p[1];
          posArr[i * 3 + 2] = p[2];
        }
        if (n) {
          normArr[i * 3] = n[0];
          normArr[i * 3 + 1] = n[1];
          normArr[i * 3 + 2] = n[2];
        } else {
          normArr[i * 3 + 2] = 1;
        }
      }

      const geo = new THREE.BufferGeometry();
      geo.setAttribute('position', new THREE.BufferAttribute(posArr, 3));
      geo.setAttribute('normal', new THREE.BufferAttribute(normArr, 3));
      geo.setIndex(
        vertCount > 65535
          ? new THREE.Uint32BufferAttribute(m.indices, 1)
          : new THREE.Uint16BufferAttribute(m.indices, 1),
      );
      if (!m.normals || m.normals.length === 0) {
        geo.computeVertexNormals();
      }

      const opacity = m.opacity ?? 0.45;
      const mat = new THREE.MeshStandardMaterial({
        color: new THREE.Color(m.color ?? selectionColor),
        opacity,
        transparent: opacity < 0.999,
        depthWrite: false,
        depthTest: !m.overlay,
        wireframe: Boolean(m.wireframe),
        side: THREE.DoubleSide,
        forceSinglePass: true,
      });
      const mesh = new THREE.Mesh(geo, mat);
      if (m.overlay) mesh.renderOrder = 995;
      this.previewGroup.add(mesh);
    }
    this.requestRender();
  }

  clearPreview(): void {
    this.measure();
    this.disposeGroup(this.previewGroup);
    this.disposeGroup(this.previewLinesGroup);
    this.requestRender();
  }

  dispose(): void {
    window.cancelAnimationFrame(this.rafId);
    this.renderScheduled = false;
    this.resizeObserver.disconnect();
    this.cancelActivePick();
    this.renderer.domElement.removeEventListener('pointerdown', this.onPointerDown);
    this.renderer.domElement.removeEventListener('pointerleave', this.hideCursor);
    this.renderer.domElement.removeEventListener('pointermove', this.onPointerMove);
    this.renderer.domElement.removeEventListener('pointerup', this.onPointerUp);
    window.removeEventListener('keydown', this.onKeyDown);
    this.clearHighlights();
    this.batched.dispose();
    this.disposeGroup(this.meshesGroup);
    this.disposeGroup(this.edgesGroup);
    this.disposeGroup(this.spacesGroup);
    this.disposeGroup(this.instancesGroup);
    this.disposeGroup(this.gridLinesGroup);
    this.disposeGroup(this.clashesGroup);
    this.disposeGroup(this.selectionBoxGroup);
    this.disposeGroup(this.previewGroup);
    this.disposeGroup(this.previewLinesGroup);
    this.disposeGroup(this.studio);
    this.ground.geometry.dispose();
    this.ground.material.dispose();
    this.sun.shadow.dispose();
    this.controls.dispose();
    this.renderer.dispose();
    this.labels.remove();
    this.dimension.remove();
    this.cursorDot.remove();
    this.cursorLabel.remove();
    this.renderer.domElement.remove();
  }

  private createEdgeBatch(capacityVertices: number): EdgeBatchRecord {
    const capacity = Math.max(1024, capacityVertices);
    const positions = new Float32Array(capacity * 3);
    const attribute = new THREE.BufferAttribute(positions, 3);
    attribute.setUsage(THREE.DynamicDrawUsage);
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', attribute);
    geometry.setDrawRange(0, 0);
    const material = new THREE.LineBasicMaterial({
      color: edgeColor,
      transparent: true,
      opacity: edgeOpacity,
      depthWrite: false,
    });
    const line = new THREE.LineSegments(geometry, material);
    line.frustumCulled = false;
    this.edgesGroup.add(line);
    return {
      line,
      geometry,
      positions,
      partsByEntity: new Map(),
      nextVertex: 0,
      capacityVertices: capacity,
      deletedVertices: 0,
    };
  }

  private compactEdgeBatch(batch: EdgeBatchRecord): void {
    const parts = [...batch.partsByEntity.values()].flat().sort((a, b) => a.start - b.start);
    let write = 0;
    for (const part of parts) {
      if (part.start !== write) {
        batch.positions.copyWithin(write * 3, part.start * 3, (part.start + part.vertexCount) * 3);
        part.start = write;
      }
      write += part.vertexCount;
    }
    batch.nextVertex = write;
    batch.deletedVertices = 0;
    batch.geometry.setDrawRange(0, write);
    const attribute = batch.geometry.getAttribute('position') as THREE.BufferAttribute;
    attribute.clearUpdateRanges();
    attribute.needsUpdate = true;
  }

  private ensureEdgeBatchCapacity(batch: EdgeBatchRecord, vertexCount: number): void {
    if (batch.nextVertex + vertexCount > batch.capacityVertices) {
      this.compactEdgeBatch(batch);
    }
    if (batch.nextVertex + vertexCount <= batch.capacityVertices) return;

    const required = batch.nextVertex + vertexCount;
    const nextCapacity = Math.max(batch.capacityVertices * 2, required);
    const positions = new Float32Array(nextCapacity * 3);
    positions.set(batch.positions.subarray(0, batch.nextVertex * 3));
    const attribute = new THREE.BufferAttribute(positions, 3);
    attribute.setUsage(THREE.DynamicDrawUsage);
    batch.geometry.setAttribute('position', attribute);
    batch.positions = positions;
    batch.capacityVertices = nextCapacity;
  }

  private getEdgeBatch(vertexCount: number): EdgeBatchRecord {
    if (!this.edgeBatch) {
      this.edgeBatch = this.createEdgeBatch(Math.max(1024, vertexCount * 2));
    }
    this.ensureEdgeBatchCapacity(this.edgeBatch, vertexCount);
    return this.edgeBatch;
  }

  private removeBatchedEdges(entityId: string): void {
    const batch = this.edgeBatch;
    if (!batch) return;
    const parts = batch.partsByEntity.get(entityId);
    if (!parts) return;
    for (const part of parts) {
      batch.positions.fill(0, part.start * 3, (part.start + part.vertexCount) * 3);
      batch.deletedVertices += part.vertexCount;
      (batch.geometry.getAttribute('position') as THREE.BufferAttribute).addUpdateRange(
        part.start * 3,
        part.vertexCount * 3,
      );
    }
    batch.partsByEntity.delete(entityId);
    batch.geometry.getAttribute('position').needsUpdate = true;
    if (batch.deletedVertices > Math.max(1024, Math.floor(batch.capacityVertices * 0.3))) {
      this.compactEdgeBatch(batch);
    }
  }

  private addEdgesForRenderMesh(m: RenderMesh, geometry: THREE.BufferGeometry): void {
    if (m.entityType === 'MepNode' || m.entityType === 'MepSegment') return;
    const edgesGeo = new THREE.EdgesGeometry(geometry, 28);
    const attribute = edgesGeo.getAttribute('position');
    const vertexCount = attribute.count - (attribute.count % 2);
    if (vertexCount <= 0) {
      edgesGeo.dispose();
      return;
    }
    const batch = this.getEdgeBatch(vertexCount);
    const start = batch.nextVertex;
    batch.positions.set(attribute.array.subarray(0, vertexCount * 3), start * 3);
    batch.nextVertex += vertexCount;
    const parts = batch.partsByEntity.get(m.entityId) ?? [];
    parts.push({ start, vertexCount });
    batch.partsByEntity.set(m.entityId, parts);
    batch.geometry.setDrawRange(0, batch.nextVertex);
    const batchAttribute = batch.geometry.getAttribute('position') as THREE.BufferAttribute;
    batchAttribute.addUpdateRange(start * 3, vertexCount * 3);
    batchAttribute.needsUpdate = true;
    edgesGeo.dispose();
  }

  private updateBatchBounds(): void {
    this.batched.updateBounds();
  }

  private recordMepSnapPrimitives(plan: RenderPlan): void {
    const extracted = extractMepSnapPrimitives(plan);
    for (const seg of extracted.segments) {
      const list = this.mepSnapSegments.get(seg.entityId) ?? [];
      list.push(seg);
      this.mepSnapSegments.set(seg.entityId, list);
    }
    for (const pt of extracted.points) {
      const list = this.mepSnapPoints.get(pt.entityId) ?? [];
      list.push(pt);
      this.mepSnapPoints.set(pt.entityId, list);
    }
  }

  private getMepSnapPrimitives(): MepSnapPrimitives | undefined {
    if (this.mepSnapSegments.size === 0 && this.mepSnapPoints.size === 0) return undefined;
    const segments: MepSnapSegment[] = [];
    for (const list of this.mepSnapSegments.values()) segments.push(...list);
    const points: MepSnapPoint[] = [];
    for (const list of this.mepSnapPoints.values()) points.push(...list);
    return { segments, points };
  }

  private trackEntityObject(entityId: string, object: THREE.Object3D): void {
    let objects = this.entityObjects.get(entityId);
    if (!objects) {
      objects = new Set();
      this.entityObjects.set(entityId, objects);
    }
    objects.add(object);
  }

  private removeEntityObjects(entityId: string): void {
    this.batched.removeEntity(entityId);
    this.removeBatchedEdges(entityId);
    const objects = this.entityObjects.get(entityId);
    if (!objects) return;
    const seen = new Set<THREE.Object3D>();
    for (const object of objects) {
      if (seen.has(object)) continue;
      seen.add(object);
      object.parent?.remove(object);
      this.disposeObjectSubtree(object);
    }
    this.entityObjects.delete(entityId);
  }

  private disposeObjectSubtree(root: THREE.Object3D): void {
    const sharedGltf = root.userData.sharedGltf === true;
    root.traverse((obj) => {
      if (obj instanceof THREE.Mesh || obj instanceof THREE.Line || obj instanceof THREE.LineSegments) {
        if (obj instanceof THREE.BatchedMesh) {
          obj.dispose();
        } else if (!sharedGltf) {
          obj.geometry?.dispose();
        }
        const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
        for (const mat of mats) {
          if (!sharedGltf || obj.userData.ownsMaterial === true) {
            mat?.dispose();
          }
        }
      }
    });
  }

  private addGridLine(line: RenderLine): void {
    const start = new THREE.Vector3(line.start[0], line.start[1], line.start[2]);
    const end = new THREE.Vector3(line.end[0], line.end[1], line.end[2]);
    const geo = new THREE.BufferGeometry().setFromPoints([start, end]);
    const mat = new THREE.LineDashedMaterial({
      color: line.color || '#64748b',
      dashSize: 0.45,
      gapSize: 0.25,
      transparent: true,
      opacity: 0.75,
    });
    const threeLine = new THREE.Line(geo, mat);
    threeLine.computeLineDistances();
    threeLine.userData.entityId = line.entityId;
    threeLine.userData.entityType = line.entityType;
    this.gridLinesGroup.add(threeLine);
    this.trackEntityObject(line.entityId, threeLine);
  }

  private addRenderMesh(m: RenderMesh): void {
    this.types.set(m.entityId, m.entityType);
    const geometry = createBufferGeometryFromMeshData(m.positions, m.normals, m.indices);
    if (!geometry) return;

    const isSpace = m.entityType === 'Space';
    this.batched.addMesh(m, isSpace ? { groupTag: 'spaces' } : undefined, geometry);
    if (!isSpace) {
      this.addEdgesForRenderMesh(m, geometry);
    }
    geometry.dispose();
  }

  private async addInstance(inst: InstanceMeshRef, seq: number): Promise<void> {
    this.types.set(inst.entityId, 'FamilyInstance');
    const template = inst.format === 'glb' ? await this.loadGltfCached(inst.sha256) : null;
    if (seq !== this.applySeq) return;

    if (template) {
      const clone = template.clone(true);
      const mat4 = new THREE.Matrix4().fromArray(inst.transform);
      const holder = new THREE.Group();
      holder.matrixAutoUpdate = false;
      holder.matrix.copy(mat4);
      holder.userData.entityId = inst.entityId;
      holder.userData.sharedGltf = true;

      clone.traverse((obj) => {
        if (obj instanceof THREE.Mesh) {
          obj.userData.entityId = inst.entityId;
          if (inst.materialOverrideColor) {
            const baseMat = Array.isArray(obj.material) ? obj.material[0] : obj.material;
            if (baseMat instanceof THREE.MeshStandardMaterial) {
              const clonedMat = baseMat.clone();
              clonedMat.color.set(inst.materialOverrideColor);
              obj.material = clonedMat;
              obj.userData.ownsMaterial = true;
            }
          }
        }
      });

      holder.add(clone);
      this.instancesGroup.add(holder);
      this.trackEntityObject(inst.entityId, holder);
      return;
    }

    // Fallback when GLB asset is missing (404) or fails to decode: translucent wireframe bbox.
    this.addBboxFallback(inst);
  }

  private addBboxFallback(inst: InstanceMeshRef): void {
    const min = new THREE.Vector3(inst.bbox.min[0], inst.bbox.min[1], inst.bbox.min[2]);
    const max = new THREE.Vector3(inst.bbox.max[0], inst.bbox.max[1], inst.bbox.max[2]);
    const size = new THREE.Vector3().subVectors(max, min);
    const center = new THREE.Vector3().addVectors(min, max).multiplyScalar(0.5);

    const sx = Math.max(size.x, 0.05);
    const sy = Math.max(size.y, 0.05);
    const sz = Math.max(size.z, 0.05);

    const boxGeo = new THREE.BoxGeometry(sx, sy, sz);
    const fillMat = new THREE.MeshBasicMaterial({
      color: inst.materialOverrideColor || selectionColor,
      transparent: true,
      opacity: 0.14,
      depthWrite: false,
      forceSinglePass: true,
    });
    const fillMesh = new THREE.Mesh(boxGeo, fillMat);
    fillMesh.position.copy(center);
    fillMesh.userData.entityId = inst.entityId;

    const wireGeo = new THREE.EdgesGeometry(boxGeo);
    const wireMat = new THREE.LineBasicMaterial({
      color: selectionColor,
      transparent: true,
      opacity: 0.75,
    });
    const wire = new THREE.LineSegments(wireGeo, wireMat);
    wire.position.copy(center);
    wire.userData.entityId = inst.entityId;

    this.instancesGroup.add(fillMesh, wire);
    this.trackEntityObject(inst.entityId, fillMesh);
    this.trackEntityObject(inst.entityId, wire);
  }

  private loadGltfCached(sha256: string): Promise<THREE.Group | null> {
    const existing = this.gltfCache.get(sha256);
    if (existing) return existing;

    const promise = (async () => {
      try {
        const resp = await fetch(assetUrl(sha256));
        if (!resp.ok) return null;
        const buffer = await resp.arrayBuffer();
        const gltf = await this.gltfLoader.parseAsync(buffer, '');
        return gltf.scene;
      } catch {
        return null;
      }
    })();

    this.gltfCache.set(sha256, promise);
    return promise;
  }

  private showPlane({ axis, position }: WorkPlane) {
    const bounds = this.getBounds();
    const extent = bounds ? Math.max(bounds.max[0] - bounds.min[0], bounds.max[1] - bounds.min[1]) : 0;
    const step = Math.max(1, Math.ceil(extent / 40));
    const size = step * 64;
    const grid = new THREE.GridHelper(size, 64, '#105bbc', '#2777d3');
    grid.rotation.x = Math.PI / 2;
    grid.material.depthTest = grid.material.depthWrite = false;
    grid.material.transparent = true;
    grid.material.opacity = 0.24;
    grid.renderOrder = 990;
    const fill = new THREE.Mesh(
      new THREE.PlaneGeometry(size, size),
      new THREE.MeshBasicMaterial({
        color: '#3d92ec',
        transparent: true,
        opacity: 0.055,
        side: THREE.DoubleSide,
        depthWrite: false,
        depthTest: false,
        forceSinglePass: true,
      }),
    );
    fill.renderOrder = 989;
    const target = this.controls.target;
    this.workPlane.quaternion.setFromUnitVectors(
      new THREE.Vector3(0, 0, 1),
      new THREE.Vector3().setComponent(axis, 1),
    );
    this.workPlane.position
      .copy(target)
      .divideScalar(step)
      .round()
      .multiplyScalar(step)
      .setComponent(axis, position);
    this.workPlane.add(grid, fill);
    this.setShowGrid(this.showGrid);
    this.cursorLabel.textContent =
      ['YZ', 'XZ', 'XY'][axis] +
      ' · ' +
      Axis[axis] +
      ' ' +
      position.toFixed(3) +
      ' ' +
      tx('m') +
      ' · ' +
      tx('Grid') +
      ' ' +
      step +
      ' ' +
      tx('m');
    this.cursorLabel.style.transform = 'translate(0,68px)';
    this.cursorLabel.hidden = false;
    this.requestRender();
  }

  private clearPlane() {
    this.hideCursor();
    this.disposeGroup(this.workPlane);
    this.setShowGrid(this.showGrid);
    this.requestRender();
  }

  private cancelActivePick(): void {
    if (!this.activePick) return;
    const pending = this.activePick;
    this.clearPlane();
    this.activePick = null;
    this.labels.inert = false;
    this.renderer.domElement.style.cursor = '';
    pending.resolve(null);
  }

  private onKeyDown = (e: KeyboardEvent): void => {
    if (e.key === 'Escape' && this.activePick) {
      this.cancelActivePick();
    }
  };

  private surfaceHit(ndc: THREE.Vector2): { point: THREE.Vector3; entityId: string } | null {
    this.raycaster.setFromCamera(ndc, this.activeCamera);
    const objects: THREE.Object3D[] = [...this.batched.getPickableMeshes(), this.instancesGroup];
    if (this.spacesGroup.visible && this.spacesGroup.children.length > 0) {
      objects.push(this.spacesGroup);
    }
    const hit = this.raycaster.intersectObjects(objects, true).find((h) => this.canPick(h));
    if (!hit) return null;
    const entityId = this.findEntityIdForIntersection(hit);
    return entityId ? { point: hit.point, entityId } : null;
  }

  private surface(ndc: THREE.Vector2) {
    return this.surfaceHit(ndc)?.point;
  }

  private computePointPick(e: PointerEvent, pick: Extract<ActivePick, { kind: 'point' }>): Pick | null {
    const { width, height, left, top } = this.renderer.domElement.getBoundingClientRect();
    const x = e.clientX - left,
      y = e.clientY - top;
    const ndc = new THREE.Vector2((x * 2) / width - 1, 1 - (y * 2) / height);
    const { work, draft } = pick;
    const camera = this.activeCamera;
    const snap = this.snapToObjects && !e.altKey;
    const mep = this.getMepSnapPrimitives();
    if (snap && (this.edgeBatch || mep)) {
      this.snapIndex.build(
        camera,
        width,
        height,
        this.edgeBatch,
        (id) => this.inView(id),
        this.cuts,
        work,
        mep,
        (id) => this.lift(id),
      );
      const nearest = this.snapIndex.nearest(camera, width, height, x, y, draft, work, (p, mepEntityId) => {
        const projected = p.clone().project(camera);
        const first = this.surfaceHit(new THREE.Vector2(projected.x, projected.y));
        if (!first) return true;
        if (mepEntityId && (first.entityId === mepEntityId || this.types.get(first.entityId) === 'MepNode')) {
          return true;
        }
        return (
          first.point.distanceTo(this.raycaster.ray.origin) >=
          p.distanceTo(this.raycaster.ray.origin) - 0.002
        );
      });
      if (nearest) return nearest;
    }
    if (!work) {
      const hit = this.surface(ndc);
      if (hit) return { point: hit.toArray(), kind: Snap.Face };
    }
    this.raycaster.setFromCamera(ndc, camera);
    const { axis, position } = work ?? { axis: Axis.Z, position: 0 };
    if (Math.abs(this.raycaster.ray.direction.getComponent(axis)) < 0.001) return null;
    const plane = new THREE.Plane(new THREE.Vector3().setComponent(axis, 1), -position);
    const hit = this.raycaster.ray.intersectPlane(plane, new THREE.Vector3());
    if (!hit) return null;
    // Intersecting a ray can leave a residual on the fixed coordinate.
    const point = hit.setComponent(axis, position).toArray();
    let kind = Snap.Plane;
    if (this.snapToGrid && !e.altKey) {
      for (let i = 0; i < 3; i++) if (i !== axis) point[i] = Math.round(point[i]! * 10) / 10;
      kind = Snap.Grid;
    }
    // A soft ortho constraint, measured in screen pixels from the last draft point.
    const last = draft.at(-1);
    if (work && last && snap) {
      const projected = hit.clone().project(camera);
      let best = 6;
      let lock = -1;
      for (let i = 0; i < 3; i++) {
        if (i === axis) continue;
        const aligned = hit.clone().setComponent(i, last[i]!).project(camera);
        const d = Math.hypot(
          ((aligned.x - projected.x) * width) / 2,
          ((aligned.y - projected.y) * height) / 2,
        );
        if (d < best) {
          best = d;
          lock = i;
        }
      }
      if (lock >= 0) {
        point[lock] = last[lock]!;
        kind = Snap.Axis;
      }
    }
    if (!point.every(Number.isFinite)) return null;
    return { point, kind };
  }

  private onPointerDown = (e: PointerEvent): void => {
    this.clickPointer = !this.panning && e.isPrimary && e.button === 0 ? e.pointerId : null;
    this.pointerDownPos.set(e.clientX, e.clientY);
  };

  private hideCursor = () => {
    this.hoverPointer = null;
    window.clearTimeout(this.refreshHover);
    this.cursorDot.hidden = this.cursorLabel.hidden = true;
  };

  private onPointerMove = (e: PointerEvent): void => {
    if (
      this.clickPointer === e.pointerId &&
      Math.hypot(e.clientX - this.pointerDownPos.x, e.clientY - this.pointerDownPos.y) > 5
    )
      this.clickPointer = null;
    if (this.activePick?.kind !== 'point') return;
    if (e.buttons) return this.hideCursor();
    window.clearTimeout(this.refreshHover);
    this.hoverPointer = e;
    const hit = this.computePointPick(e, this.activePick);
    const label = this.cursorLabel;
    const rect = this.renderer.domElement.getBoundingClientRect();
    this.cursorDot.hidden = !hit;
    label.hidden = false;
    if (hit) {
      const pos = new THREE.Vector3(...hit.point).project(this.activeCamera);
      this.cursorDot.dataset.snap = hit.kind;
      this.cursorDot.style.transform =
        'translate(' + ((pos.x + 1) * rect.width) / 2 + 'px,' + ((1 - pos.y) * rect.height) / 2 + 'px)';
      label.textContent =
        tx(hit.kind) +
        '  ·  ' +
        ['X', 'Y', 'Z']
          .map((axis, i) => axis + ' ' + hit.point[i]!.toFixed(3).replace('-0.000', '0.000'))
          .join('  ') +
        ' ' +
        tx('m');
      this.activePick.onHover?.(hit.point);
    } else label.textContent = tx('Plane out of reach · Orbit or use Top');
    // Keep coordinates on the inside of the cursor near the right-hand menu.
    const left = e.clientX - rect.left;
    const preferred = left > rect.width / 2 ? left - label.offsetWidth - 24 : left + 6;
    const x = Math.max(0, Math.min(preferred, rect.width - label.offsetWidth - 18));
    const y = Math.max(0, Math.min(e.clientY - rect.top - 58, rect.height - label.offsetHeight - 20));
    label.style.transform = 'translate(' + x + 'px,' + y + 'px)';
  };

  private onPointerUp = (e: PointerEvent): void => {
    if (e.button !== 0 || this.clickPointer !== e.pointerId) return;
    this.clickPointer = null;
    const dx = e.clientX - this.pointerDownPos.x;
    const dy = e.clientY - this.pointerDownPos.y;
    if (dx * dx + dy * dy > 25) return; // drag, not click

    if (this.activePick?.kind === 'point') {
      const pending = this.activePick;
      const point = this.computePointPick(e, pending)?.point;
      if (!point) return;
      this.activePick = null;
      this.clearPlane();
      this.labels.inert = false;
      this.renderer.domElement.style.cursor = '';
      pending.resolve(point);
      return;
    }

    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = new THREE.Vector2(
      ((e.clientX - rect.left) / rect.width) * 2 - 1,
      -((e.clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(ndc, this.activeCamera);

    const pickables: THREE.Object3D[] = [...this.batched.getPickableMeshes(), this.instancesGroup];
    if (this.spacesGroup.visible && this.spacesGroup.children.length > 0) {
      pickables.push(this.spacesGroup);
    }
    if (this.clashesGroup.visible) pickables.push(this.clashesGroup);

    const hits = this.raycaster.intersectObjects(pickables, true);
    let pickedId: string | null = null;
    for (const hit of hits) {
      if (!this.canPick(hit)) continue;
      const entityId = this.findEntityIdForIntersection(hit);
      if (entityId) {
        pickedId = entityId;
        break;
      }
    }

    if (this.activePick?.kind === 'entity') {
      const pending = this.activePick;
      this.activePick = null;
      this.labels.inert = false;
      this.renderer.domElement.style.cursor = '';
      pending.resolve(pickedId);
      return;
    }

    this.callbacks.onSelectEntity(pickedId);
  };

  private canPick(hit: THREE.Intersection): boolean {
    if (this.cuts.some((p) => p.distanceToPoint(hit.point) < -1e-6)) return false;
    const id = this.findEntityIdForIntersection(hit);
    if (!id || (this.types.get(id) === 'Space' && !this.showSpaces)) return false;
    return this.isSolid(id);
  }

  private findEntityIdForIntersection(hit: THREE.Intersection): string | null {
    const meta = this.batched.resolveHit(hit);
    if (meta) return meta.entityId;
    return this.findEntityId(hit.object);
  }

  private findEntityId(obj: THREE.Object3D | null): string | null {
    let cur: THREE.Object3D | null = obj;
    while (cur) {
      const eid = cur.userData?.entityId;
      if (typeof eid === 'string' && eid.length > 0) {
        return eid;
      }
      cur = cur.parent;
    }
    return null;
  }

  private clearHighlights(): void {
    for (const id of this.highlightedBatchedIds) {
      this.batched.setEntityColor(id, this.roomColors.get(id) ?? null);
    }
    this.highlightedBatchedIds = [];
    for (const item of this.highlightBackups) {
      const mat = item.material;
      if (item.emissiveHex !== null && 'emissive' in mat && mat.emissive instanceof THREE.Color) {
        mat.emissive.setHex(item.emissiveHex);
        if ('emissiveIntensity' in mat) {
          (mat as THREE.MeshStandardMaterial).emissiveIntensity = item.emissiveIntensity;
        }
      }
    }
    this.highlightBackups = [];
    this.disposeGroup(this.selectionBoxGroup);
  }

  private applySelectionHighlight(entityId: string | null): void {
    this.clearHighlights();
    if (!entityId || !this.selectable(entityId)) {
      this.requestRender();
      return;
    }

    // A storey has no mesh of its own. Trace it with its visible slabs.
    if (this.layout?.floorOf(entityId) === entityId) {
      const tint = new THREE.Color(selectionColor);
      for (const [id, type] of this.types) {
        if (type !== 'Slab' || this.layout.floorOf(id) !== entityId || !this.selectable(id)) continue;
        if (this.batched.hasEntity(id)) {
          this.batched.setEntityColor(id, tint);
          this.highlightedBatchedIds.push(id);
        }
      }
      this.requestRender();
      return;
    }

    const combinedBox = new THREE.Box3();
    let found = false;

    const inspectGroup = (group: THREE.Group) => {
      group.traverse((obj) => {
        if (obj instanceof THREE.Mesh && this.findEntityId(obj) === entityId) {
          found = true;
          combinedBox.expandByObject(obj);
          const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
          for (const mat of mats) {
            if (mat instanceof THREE.MeshStandardMaterial || mat instanceof THREE.MeshPhysicalMaterial) {
              this.highlightBackups.push({
                mesh: obj,
                material: mat,
                emissiveHex: mat.emissive.getHex(),
                emissiveIntensity: mat.emissiveIntensity,
              });
              mat.emissive.set(selectionColor);
              mat.emissiveIntensity = 0.42;
            }
          }
        }
      });
    };

    inspectGroup(this.instancesGroup);
    inspectGroup(this.spacesGroup);

    if (this.batched.hasEntity(entityId)) {
      const box = this.batched.getEntityBoundingBox(entityId, new THREE.Box3());
      if (box && !box.isEmpty()) {
        combinedBox.union(box);
      }
      this.batched.setEntityColor(entityId, new THREE.Color(selectionColor));
      this.highlightedBatchedIds.push(entityId);
      found = true;
    }

    if (found && !combinedBox.isEmpty()) {
      const helper = new THREE.Box3Helper(combinedBox, new THREE.Color(selectionColor));
      this.selectionBoxGroup.add(helper);
    }
    this.requestRender();
  }

  private computeEntityBox(entityId: string): THREE.Box3 | null {
    const box = new THREE.Box3();
    let found = false;
    for (const object of this.entityObjects.get(entityId) ?? []) {
      box.expandByObject(object);
      found = true;
    }
    const batchedBox = this.batched.getEntityBoundingBox(entityId, new THREE.Box3());
    if (batchedBox && !batchedBox.isEmpty()) {
      box.union(batchedBox);
      found = true;
    }
    return found && !box.isEmpty() ? box : null;
  }

  private computeBounds(worldAabb: Aabb3 | null): THREE.Box3 | null {
    if (worldAabb) {
      return new THREE.Box3(
        new THREE.Vector3(worldAabb.min[0], worldAabb.min[1], worldAabb.min[2]),
        new THREE.Vector3(worldAabb.max[0], worldAabb.max[1], worldAabb.max[2]),
      );
    }
    return this.computeSceneMeshBox();
  }

  private computeSceneMeshBox(): THREE.Box3 | null {
    const box = new THREE.Box3();
    const batchedBox = this.batched.getWorldBoundingBox(new THREE.Box3());
    if (batchedBox && !batchedBox.isEmpty()) {
      box.union(batchedBox);
    }
    if (this.spacesGroup.children.length > 0) box.expandByObject(this.spacesGroup);
    if (this.gridLinesGroup.children.length > 0) box.expandByObject(this.gridLinesGroup);
    if (this.instancesGroup.children.length > 0) {
      box.expandByObject(this.instancesGroup);
    }
    return box.isEmpty() ? null : box;
  }

  private disposeGroup(group: THREE.Group): void {
    while (group.children.length > 0) {
      const child = group.children[0];
      if (!child) break;
      group.remove(child);
      this.disposeObjectSubtree(child);
    }
  }
}
