import * as T from 'three';
import type { RenderPlan } from '../api';
import { release } from '../presentation/assets';
import { building } from '../presentation/model';
import type { Layout } from './layout';
import { t } from '../i18n';

// All storeys share one orthographic projection. Crop each layer separately to
// keep decoded offline images proportional to the building, not its height x N.
export interface Plate {
  src: string;
  x: number;
  y: number;
  w: number;
  h: number;
}
export async function render(plan: RenderPlan, floors: string[], projection: Layout, signal: AbortSignal) {
  const scene = new T.Scene();
  const renderer = new T.WebGLRenderer({ antialias: true, alpha: true });
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFSoftShadowMap;
  const sun = new T.DirectionalLight('#fff4e3', 1.8);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  sun.shadow.bias = -0.0002;
  sun.shadow.normalBias = 0.012;
  const fill = new T.DirectionalLight('#fcfdff', 0.85);
  fill.position.set(0.9, -0.35, 0.2);
  const hemisphere = new T.HemisphereLight('#fffdf7', '#f4e3dc', 1.8);
  hemisphere.position.set(0, 0, 1);
  scene.add(sun, sun.target, fill, hemisphere);
  const empty = (): RenderPlan => ({
    revision: plan.revision,
    meshes: [],
    instances: [],
    lines: [],
    worldAabb: null,
  });
  const shell = empty(),
    rest = empty(),
    byId = new Map(floors.map((f) => [f, empty()]));
  const bucket = (id: string, floor?: string | null) =>
    projection.facade.has(id) ? shell : (byId.get(floor || projection.floorOf(id) || '') ?? rest);
  for (const m of plan.meshes) {
    if (
      m.entityType === 'Space' ||
      m.entityType.startsWith('Mep') ||
      projection.services.has(m.entityId) ||
      m.indices.length < 3
    )
      continue;
    bucket(m.entityId, m.storeyId).meshes.push(m);
  }
  for (const ref of plan.instances ?? [])
    if (!projection.services.has(ref.entityId)) bucket(ref.entityId).instances!.push(ref);
  let missing = 0;
  async function add(p: RenderPlan) {
    if (!p.meshes.length && !p.instances?.length) return null;
    const model = building(p, [], null, new Set());
    scene.add(model.root);
    if (p.instances?.length) missing += await model.loadInstances(signal);
    signal.throwIfAborted();
    model.root.updateMatrixWorld(true);
    return model;
  }
  try {
    const levels = [];
    for (const f of floors) levels.push(await add(byId.get(f)!));
    const fixed = await add(rest),
      skin = await add(shell);
    const all = [...levels, fixed, skin].filter((v) => v !== null);
    if (!all.length) throw Error(t('No visible model on this level or phase.'));
    const box = new T.Box3();
    for (const model of all) box.union(model.bounds);
    const center = box.getCenter(new T.Vector3()),
      radius = Math.max(1, box.getSize(new T.Vector3()).length());
    const sunlight = projection.alongY ? new T.Vector3(0.7, -0.85, 1.35) : new T.Vector3(0.95, -0.64, 1.35);
    sun.position.copy(center).addScaledVector(sunlight.normalize(), radius * 1.6);
    sun.target.position.copy(center);
    Object.assign(sun.shadow.camera, {
      left: -radius * 0.57,
      right: radius * 0.57,
      bottom: -radius * 0.57,
      top: radius * 0.57,
      near: 0.01,
      far: radius * 3,
    });
    sun.shadow.camera.updateProjectionMatrix();
    const camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.01, radius * 5);
    camera.up.set(0, 0, 1);
    const prepare = (outer: boolean) => {
      const back = (
        projection.alongY
          ? new T.Vector3(outer ? 0.56 : 0.83, outer ? -0.83 : -0.56, outer ? 0.46 : 0.305)
          : new T.Vector3(outer ? 0.83 : 0.56, outer ? -0.56 : -0.83, outer ? 0.46 : 0.305)
      ).normalize();
      camera.position.copy(center).addScaledVector(back, radius * 2);
      camera.lookAt(center);
      camera.updateMatrixWorld();
      const bounds = new T.Box3();
      const area = new Map<T.Object3D, T.Box3>();
      for (const m of all) {
        const b = m.bounds.clone().applyMatrix4(camera.matrixWorldInverse);
        area.set(m.root, b);
        bounds.union(b);
      }
      const size = bounds.getSize(new T.Vector3());
      const resolution = Math.min(2080, Math.max(900, Math.round(11500 / Math.sqrt(floors.length))));
      const pixels = resolution / Math.max(size.x, size.y, 0.1);
      const capture = (root?: T.Object3D): Plate => {
        signal.throwIfAborted();
        const b = root ? area.get(root)! : bounds;
        for (const m of all) m.root.visible = !root || m.root === root;
        const pad = 2 / pixels;
        const x = b.min.x - pad,
          y = b.max.y + pad;
        const w = Math.max(0.001, b.max.x - b.min.x + pad * 2),
          h = Math.max(0.001, b.max.y - b.min.y + pad * 2);
        Object.assign(camera, { left: x, right: x + w, top: y, bottom: y - h });
        camera.updateProjectionMatrix();
        renderer.setSize(Math.ceil(w * pixels), Math.ceil(h * pixels), false);
        renderer.render(scene, camera);
        if (renderer.getContext().isContextLost()) throw Error(t('Presentation unavailable'));
        const src = renderer.domElement.toDataURL('image/webp', 0.94);
        return {
          src,
          x: (x - bounds.min.x) / (size.x || 1),
          y: (bounds.max.y - y) / (size.y || 1),
          w: w / (size.x || 1),
          h: h / (size.y || 1),
        };
      };
      return { aspect: (size.x || 1) / (size.y || 1), capture };
    };
    const facade = prepare(true).capture().src;
    const { aspect, capture } = prepare(false);
    const base = fixed ? capture(fixed.root) : null;
    const plates = [];
    for (const model of levels) {
      plates.push(model ? capture(model.root) : null);
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    return { facade, aspect, base, plates, missing };
  } finally {
    release(scene, true);
    renderer.dispose();
    renderer.forceContextLoss();
  }
}
