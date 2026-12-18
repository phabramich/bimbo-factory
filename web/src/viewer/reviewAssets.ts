import { tx } from '../i18n';
import * as THREE from 'three';
import type { InstanceMeshRef } from '../api';

// Only the registered binary and its embedded resources belong to this review.
const manager = new THREE.LoadingManager().setURLModifier(url => {
  if (!/^(blob:|data:)/.test(url)) throw new Error('Expected a self-contained GLB');
  return url;
});

export async function loadTemplate(ref: Pick<InstanceMeshRef, 'format' | 'sha256'>, signal: AbortSignal) {
  if (ref.format !== 'glb' || !/^[0-9a-f]{64}$/.test(ref.sha256)) return null;
  const res = await fetch(`/api/v1/assets/${ref.sha256}`, { signal });
  if (!res.ok) return null;
  const { GLTFLoader } = await import('three/examples/jsm/loaders/GLTFLoader.js');
  const { scene } = await new GLTFLoader(manager).parseAsync(await res.arrayBuffer(), '');
  scene.updateMatrixWorld(true);
  return scene;
}

// Share geometry across both sides and all placements. Each display mode owns
// its material so that clipping and diff colours never modify the original.
export function placeInstance(ref: InstanceMeshRef, template: THREE.Group | null, tint?: string, opacity = 1) {
  const root = new THREE.Group();
  const transform = new THREE.Matrix4().fromArray(ref.transform);
  const material = (source: THREE.Material) => {
    if (tint) return new THREE.MeshStandardMaterial({
      color: tint, opacity, transparent: opacity < 1, depthWrite: opacity >= 0.9, side: THREE.DoubleSide,
    });
    const copy = source.clone();
    if (ref.materialOverrideColor && copy instanceof THREE.MeshStandardMaterial) {
      copy.color.set(ref.materialOverrideColor);
    }
    return copy;
  };
  template?.traverseVisible(part => {
    if (!(part instanceof THREE.Mesh)) return;
    const obj = new THREE.Mesh(part.geometry,
      Array.isArray(part.material) ? part.material.map(material) : material(part.material));
    obj.matrixAutoUpdate = false;
    obj.matrix.multiplyMatrices(transform, part.matrixWorld);
    obj.userData.entityId = ref.entityId;
    root.add(obj);
  });
  if (root.children.length === 0) {
    // The reported box is already in world space, including mirror and scale.
    const min = new THREE.Vector3(...ref.bbox.min);
    const max = new THREE.Vector3(...ref.bbox.max);
    const dims = max.clone().sub(min);
    const box = new THREE.Mesh(new THREE.BoxGeometry(dims.x, dims.y, dims.z),
      new THREE.MeshBasicMaterial({ color: tint ?? '#be185d', wireframe: true }));
    box.position.lerpVectors(min, max, 0.5);
    box.userData.entityId = ref.entityId;
    root.userData.fallback = true;
    root.add(box);
  }
  return root;
}

export function releaseObjects(root: THREE.Object3D) {
  const resources = new Set<THREE.BufferGeometry | THREE.Material | THREE.Texture>();
  root.traverse(obj => {
    if (!(obj instanceof THREE.Mesh || obj instanceof THREE.Line || obj instanceof THREE.Points)) return;
    resources.add(obj.geometry);
    for (const mat of Array.isArray(obj.material) ? obj.material : [obj.material]) {
      resources.add(mat);
      for (const value of Object.values(mat)) {
        if (value instanceof THREE.Texture) resources.add(value);
      }
    }
  });
  for (const resource of resources) resource.dispose();
  root.clear();
}

// The local family box is defined in BIM axes, independently of any
// placement. GLB encodes (X,Z,-Y). Preserve the modelling origin.
export async function measureFamily(sha256: string, signal: AbortSignal) {
  const template = await loadTemplate({ sha256, format: 'glb' }, signal);
  if (!template) throw new Error(tx("File unavailable"));
  try {
    const box = new THREE.Box3().setFromObject(template, true);
    if (box.isEmpty()) throw new Error(tx("No geometry"));
    return {
      min: [box.min.x, -box.max.z, box.min.y],
      max: [box.max.x, -box.min.z, box.max.y],
    };
  } finally {
    releaseObjects(template);
  }
}
