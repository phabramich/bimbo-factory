import { t as tx } from '../i18n';
import * as T from 'three';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import {
  assetUrl,
  type EntityRecord,
  type RenderMesh,
  type RenderPlan,
  type RenderTemplate,
} from '../api';
import { type Maps, release } from './assets';

export enum Finish {
  Original = 'Original',
  Brick = 'Brick',
  Stone = 'Limestone',
  Graphite = 'Graphite',
}

function addPlanarUvs(g: T.BufferGeometry) {
  const pos = g.getAttribute('position');
  const normal = g.getAttribute('normal');
  const uv = new Float32Array(pos.count * 2);
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i),
      y = pos.getY(i),
      z = pos.getZ(i);
    const nx = normal.getX(i),
      ny = normal.getY(i),
      l = Math.hypot(nx, ny);
    const vertical = Math.abs(normal.getZ(i)) < 0.7 && l > 1e-6;
    uv[i * 2] = (vertical ? (y * nx - x * ny) / l : x) / 2;
    uv[i * 2 + 1] = (vertical ? z : y) / 2;
  }
  g.setAttribute('uv', new T.BufferAttribute(uv, 2));
  return g;
}

function surface(m: RenderMesh) {
  const g = new T.BufferGeometry();
  const positions = m.positions instanceof Float32Array ? m.positions : new Float32Array(m.positions.flat());
  const normals = m.normals instanceof Float32Array ? m.normals : new Float32Array(m.normals.flat());
  g.setAttribute('position', new T.BufferAttribute(positions, 3));
  g.setIndex(new T.Uint32BufferAttribute(m.indices, 1));
  if (normals.length === positions.length) g.setAttribute('normal', new T.BufferAttribute(normals, 3));
  else g.computeVertexNormals();
  return addPlanarUvs(g);
}

function surfaceFromTemplate(tmpl: RenderTemplate, transform: number[] | Float32Array) {
  const g = new T.BufferGeometry();
  const positions =
    tmpl.positions instanceof Float32Array ? tmpl.positions.slice() : new Float32Array(tmpl.positions.flat());
  const normals =
    tmpl.normals instanceof Float32Array ? tmpl.normals.slice() : new Float32Array(tmpl.normals.flat());
  g.setAttribute('position', new T.BufferAttribute(positions, 3));
  g.setIndex(new T.Uint32BufferAttribute(tmpl.indices, 1));
  if (normals.length === positions.length) g.setAttribute('normal', new T.BufferAttribute(normals, 3));
  else g.computeVertexNormals();
  g.applyMatrix4(new T.Matrix4().fromArray(transform));
  return addPlanarUvs(g);
}

export function building(plan: RenderPlan, materials: EntityRecord[], maps: Maps | null, fittings: ReadonlySet<string>) {
  const root = new T.Group(),
    services = new T.Group(),
    bounds = new T.Box3(),
    whole = new T.Box3();
  const catalog = new Map(materials.map(m => [m.id, m]));
  const batches = new Map<
    string,
    {
      geometry: T.BufferGeometry[];
      sample: Pick<RenderMesh, 'entityType' | 'materialId' | 'color' | 'opacity'>;
      isService: boolean;
    }
  >();
  const styles: ((finish: Finish) => void)[] = [];
  const panes: T.MeshStandardMaterial[] = [];
  let terrain = false;
  root.add(services);
  for (const m of plan.meshes) {
    if (m.entityType === 'Space' || m.indices.length < 3) continue;
    const isService = m.entityType.startsWith('Mep') || fittings.has(m.entityId);
    if (m.entityType === 'Terrain') terrain = true;
    const box = new T.Box3(new T.Vector3(...m.aabb.min), new T.Vector3(...m.aabb.max));
    whole.union(box);
    if (!['Terrain', 'SiteElement', 'Footing', 'Reinforcement'].includes(m.entityType) && !isService)
      bounds.union(box);
    const key = JSON.stringify([m.entityType, m.materialId, m.color, m.opacity, isService]);
    const batch = batches.get(key) ?? { geometry: [], sample: m, isService };
    batch.geometry.push(surface(m));
    batches.set(key, batch);
  }
  if (plan.templateInstances?.length && plan.templates?.length) {
    const templatesById = new Map(plan.templates.map((t) => [t.id, t]));
    for (const inst of plan.templateInstances) {
      if (inst.entityType === 'Space') continue;
      const tmpl = templatesById.get(inst.templateId);
      if (!tmpl || tmpl.indices.length < 3) continue;
      const isService = inst.entityType.startsWith('Mep') || fittings.has(inst.entityId);
      const box = new T.Box3(new T.Vector3(...inst.aabb.min), new T.Vector3(...inst.aabb.max));
      whole.union(box);
      if (!['Terrain', 'SiteElement', 'Footing', 'Reinforcement'].includes(inst.entityType) && !isService)
        bounds.union(box);
      const key = JSON.stringify([inst.entityType, inst.materialId, inst.color, inst.opacity, isService]);
      const batch = batches.get(key) ?? { geometry: [], sample: inst, isService };
      batch.geometry.push(surfaceFromTemplate(tmpl, inst.transform));
      batches.set(key, batch);
    }
  }
  for (const { geometry, sample: m, isService } of batches.values()) {
    const category = catalog.get(m.materialId ?? '')?.category;
    const glass = category === 'glass' || (m.opacity < 0.65 && m.entityType === 'Opening');
    const metal = category === 'steel' || category === 'aluminum';
    const mat = new T.MeshStandardMaterial({
      color: m.color || '#dddad3',
      side: T.DoubleSide,
      roughness: metal ? 0.36 : 0.78,
      metalness: metal ? 0.64 : 0.02,
      opacity: m.opacity,
      transparent: m.opacity < 1,
      depthWrite: m.opacity >= 1,
      forceSinglePass: true,
    });
    if (glass) {
      mat.color.set('#85b4c6');
      mat.metalness = 0.84;
      mat.roughness = 0.085;
      mat.envMapIntensity = 1.05;
      mat.transparent = true;
      mat.depthWrite = false;
      mat.opacity = 0.33;
      mat.side = T.FrontSide;
      mat.forceSinglePass = true;
      panes.push(mat);
    } else if (!isService) {
      const wall = m.entityType === 'Wall' || m.entityType === 'CurtainWall';
      const original = mat.color.clone();
      const update = (choice: Finish) => {
        const palette = wall ? choice : Finish.Original;
        const isBrick = palette === Finish.Brick || (palette === Finish.Original && category === 'brick');
        const cladding = palette === Finish.Graphite || palette === Finish.Stone;
        const tex = isBrick
            ? maps?.brick
          : cladding
              ? maps?.cladding
            : category === 'concrete'
                ? maps?.paving
              : undefined;
        mat.color.copy(original);
        if (palette === Finish.Brick) mat.color.set('#eea17a');
        if (palette === Finish.Stone) mat.color.set('#fff2d6');
        if (palette === Finish.Graphite) mat.color.set('#555d64');
        if (tex) mat.color.multiplyScalar(isBrick ? 2.45 : 1.55);
        mat.map = tex?.map ?? null;
        mat.normalMap = tex?.normalMap ?? null;
        mat.normalScale.setScalar(0.52);
        mat.needsUpdate = true;
      };
      update(Finish.Original);
      if (wall) styles.push(update);
    }
    const merged = mergeGeometries(geometry);
    geometry.forEach(g => g.dispose());
    const mesh = new T.Mesh(merged, mat);
    mesh.castShadow = !glass && m.opacity > 0.6;
    mesh.receiveShadow = true;
    (isService ? services : root).add(mesh);
  }
  for (const ref of plan.instances ?? []) {
    bounds.expandByPoint(new T.Vector3(...ref.bbox.min)).expandByPoint(new T.Vector3(...ref.bbox.max));
  }
  if (bounds.isEmpty()) bounds.copy(whole);
  if (bounds.isEmpty()) throw Error(tx('No visible model on this level or phase.'));
  services.visible = bounds.equals(whole) && !root.children.some(c => c !== services);
  // GLB assets use the same scene transform as the authoring view, with local-only resources.
  async function loadInstances(signal: AbortSignal) {
    const assets = new T.LoadingManager();
    assets.setURLModifier(url => {
      if (!/^(blob:|data:)/.test(url)) throw Error('Use self-contained GLB resources.');
      return url;
    });
    const loader = new GLTFLoader(assets);
    const cache = new Map<string, Promise<T.Group>>();
    const refs = plan.instances ?? [];
    let missing = 0;
    for (const ref of refs) {
      if (signal.aborted) break;
      try {
        let template = cache.get(ref.sha256);
        if (!template) {
          template = fetch(assetUrl(ref.sha256), { signal }).then(async res => {
            if (!res.ok) throw Error('Missing local asset');
            const gltf = await loader.parseAsync(await res.arrayBuffer(), '');
            if (signal.aborted) {
              release(gltf.scene, true);
              throw Error('Cancelled');
            }
            return gltf.scene;
          });
          cache.set(ref.sha256, template);
        }
        const obj = (await template).clone();
        if (signal.aborted) break;
        obj.applyMatrix4(new T.Matrix4().fromArray(ref.transform));
        obj.traverse(child => {
          if (!(child instanceof T.Mesh)) return;
          child.castShadow = child.receiveShadow = true;
          if (ref.materialOverrideColor && child.material instanceof T.MeshStandardMaterial) {
            child.material = child.material.clone();
            child.material.color.set(ref.materialOverrideColor);
          }
        });
        root.add(obj);
      } catch {
        if (!signal.aborted) missing++;
      }
    }
    return missing;
  }
  return {
    root,
    services,
    bounds,
    terrain,
    loadInstances,
    finish: (palette: Finish) => styles.forEach(update => update(palette)),
    windows: (intensity: number) =>
      panes.forEach(m => {
        m.emissive.set('#ffaf60');
        m.emissiveIntensity = intensity;
      }),
  };
}
