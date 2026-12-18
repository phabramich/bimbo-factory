import * as THREE from 'three';
import type {
  Aabb3,
  Point3,
  RenderMesh,
  RenderPlan,
  RenderTemplate,
  RenderTemplateInstance,
} from './bmbp';

export type BatchKind = 'standard' | 'reinforcement' | 'space';

export interface BatchedSceneOptions {
  castShadow?: boolean;
  receiveShadow?: boolean;
  defaultGroupTag?: string;
}

export interface BatchStyleOverride {
  color?: string;
  opacity?: number;
  groupTag?: string;
  frontSideOnly?: boolean;
  rough?: number;
  metalness?: number;
  castShadow?: boolean;
}

export interface BatchedEntityMeta {
  entityId: string;
  entityType: string;
  name: string;
  groupTag: string;
  buildingId: string | null;
  storeyId: string | null;
  materialId: string | null;
}

interface BucketSpec {
  key: string;
  kind: BatchKind;
  isSpace: boolean;
  transparent: boolean;
  opacity: number;
  frontSideOnly: boolean;
  roughness: number;
  metalness: number;
  castShadow: boolean;
}

interface TemplateEntry {
  key: string;
  positions: Float32Array;
  normals: Float32Array;
  indices: Uint16Array | Uint32Array;
  geometry: THREE.BufferGeometry;
  vertexCount: number;
  indexCount: number;
}

interface BatchPart {
  geometryId: number;
  instanceId: number;
  templateKey: string | null;
  vertexCount: number;
  indexCount: number;
  baseColor: THREE.Color;
  baseMatrix: THREE.Matrix4;
  aabb: Aabb3 | null;
  meta: BatchedEntityMeta;
}

interface BatchRecord {
  spec: BucketSpec;
  mesh: THREE.BatchedMesh;
  material: THREE.MeshStandardMaterial;
  partsByEntity: Map<string, BatchPart[]>;
  entityByInstance: Map<number, string>;
  partByInstance: Map<number, BatchPart>;
  templateGeoIdByKey: Map<string, number>;
  templateRefCountByKey: Map<string, number>;
  instanceCapacity: number;
  vertexCapacity: number;
  indexCapacity: number;
  activeGeometryCount: number;
  deletedVertices: number;
  deletedIndices: number;
}

const _tmpMat = new THREE.Matrix4();
const _tmpBox = new THREE.Box3();
const _tmpColor = new THREE.Color();

function clamp(v: number, min: number, max: number): number {
  return Math.min(Math.max(v, min), max);
}

function quantizeOpacity(opacity: number): number {
  return clamp(Math.round(opacity / 0.05) * 0.05, 0.05, 0.95);
}

function toFloat32Positions(positions: Point3[] | Float32Array): Float32Array {
  if (positions instanceof Float32Array) return positions;
  const out = new Float32Array(positions.length * 3);
  for (let i = 0; i < positions.length; i++) {
    const p = positions[i];
    if (p) {
      out[i * 3] = p[0];
      out[i * 3 + 1] = p[1];
      out[i * 3 + 2] = p[2];
    }
  }
  return out;
}

function toFloat32Normals(normals: Point3[] | Float32Array, vertexCount: number): Float32Array {
  if (normals instanceof Float32Array) return normals;
  const out = new Float32Array(vertexCount * 3);
  for (let i = 0; i < vertexCount; i++) {
    const n = normals[i];
    if (n) {
      out[i * 3] = n[0];
      out[i * 3 + 1] = n[1];
      out[i * 3 + 2] = n[2];
    } else {
      out[i * 3 + 2] = 1;
    }
  }
  return out;
}

function toTypedIndices(
  indices: number[] | Uint16Array | Uint32Array,
  vertexCount: number,
): Uint16Array | Uint32Array {
  if (indices instanceof Uint16Array || indices instanceof Uint32Array) {
    return indices;
  }
  return vertexCount > 65535 ? new Uint32Array(indices) : new Uint16Array(indices);
}

export function createBufferGeometryFromMeshData(
  positions: Point3[] | Float32Array,
  normals: Point3[] | Float32Array,
  indices: number[] | Uint16Array | Uint32Array,
): THREE.BufferGeometry | null {
  const posArr = toFloat32Positions(positions);
  const vertCount = Math.floor(posArr.length / 3);
  if (vertCount === 0 || indices.length === 0) return null;

  const normArr = toFloat32Normals(normals, vertCount);
  const idxArr = toTypedIndices(indices, vertCount);

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(posArr, 3));
  geometry.setAttribute('normal', new THREE.BufferAttribute(normArr, 3));
  geometry.setIndex(new THREE.BufferAttribute(idxArr, 1));
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return geometry;
}

function hashTypedGeometry(
  positions: Float32Array,
  normals: Float32Array,
  indices: Uint16Array | Uint32Array,
): string {
  let h = 2166136261;
  const mix = (val: number) => {
    h ^= val | 0;
    h = Math.imul(h, 16777619);
  };
  mix(positions.length);
  mix(indices.length);

  const pView = new Int32Array(positions.buffer, positions.byteOffset, positions.length);
  const pStep = Math.max(1, Math.floor(pView.length / 64));
  for (let i = 0; i < pView.length; i += pStep) {
    mix(pView[i]!);
  }
  const nView = new Int32Array(normals.buffer, normals.byteOffset, normals.length);
  const nStep = Math.max(1, Math.floor(nView.length / 64));
  for (let i = 0; i < nView.length; i += nStep) {
    mix(nView[i]!);
  }
  const iStep = Math.max(1, Math.floor(indices.length / 64));
  for (let i = 0; i < indices.length; i += iStep) {
    mix(indices[i]!);
  }
  return `${positions.length}:${indices.length}:${h >>> 0}`;
}

function typedArraysEqual(
  a: Float32Array | Uint16Array | Uint32Array,
  b: Float32Array | Uint16Array | Uint32Array,
): boolean {
  if (a.length !== b.length || a.constructor !== b.constructor) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

/**
 * Shared Three.js BatchedMesh scene manager supporting opaque & quantized transparent
 * buckets, refcounted shared template geometries, per-entity visibility/color/z-offset,
 * clipping planes, and hit resolution. Zero Studio DOM/UI dependencies.
 */
export class BatchedSceneRenderer {
  readonly root = new THREE.Group();
  readonly spacesRoot = new THREE.Group();

  private readonly options: Required<BatchedSceneOptions>;
  private readonly batches = new Map<string, BatchRecord>();
  private readonly batchByMesh = new Map<THREE.BatchedMesh, BatchRecord>();
  private readonly currentTemplates = new Map<number, TemplateEntry>();
  private readonly templateEntriesByKey = new Map<string, TemplateEntry>();
  private readonly entityBatches = new Map<string, Set<BatchRecord>>();
  private readonly entityZOffsets = new Map<string, number>();
  private clippingPlanes: THREE.Plane[] | null = null;
  private templateKeySeq = 0;

  constructor(options: BatchedSceneOptions = {}) {
    this.options = {
      castShadow: options.castShadow ?? true,
      receiveShadow: options.receiveShadow ?? false,
      defaultGroupTag: options.defaultGroupTag ?? 'model',
    };
    this.root.name = 'bimbo:batchedRoot';
    this.spacesRoot.name = 'bimbo:spacesRoot';
    this.root.add(this.spacesRoot);
  }

  registerTemplates(templates: RenderTemplate[]): void {
    this.currentTemplates.clear();
    for (const tmpl of templates) {
      const positions = toFloat32Positions(tmpl.positions);
      const vertexCount = Math.floor(positions.length / 3);
      if (vertexCount === 0 || tmpl.indices.length === 0) continue;
      const normals = toFloat32Normals(tmpl.normals, vertexCount);
      const indices = toTypedIndices(tmpl.indices, vertexCount);

      const baseHash = hashTypedGeometry(positions, normals, indices);
      let entry = this.templateEntriesByKey.get(baseHash);
      let key = baseHash;
      if (
        entry &&
        (!typedArraysEqual(entry.positions, positions) ||
          !typedArraysEqual(entry.normals, normals) ||
          !typedArraysEqual(entry.indices, indices))
      ) {
        key = `${baseHash}#${++this.templateKeySeq}`;
        entry = undefined;
      }

      if (!entry) {
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
        geometry.setAttribute('normal', new THREE.BufferAttribute(normals, 3));
        geometry.setIndex(new THREE.BufferAttribute(indices, 1));
        geometry.computeBoundingBox();
        geometry.computeBoundingSphere();

        entry = {
          key,
          positions,
          normals,
          indices,
          geometry,
          vertexCount,
          indexCount: indices.length,
        };
        this.templateEntriesByKey.set(key, entry);
      }

      this.currentTemplates.set(tmpl.id, entry);
    }
  }

  prepare(
    plan: Pick<RenderPlan, 'meshes' | 'templateInstances'>,
    resolveMeshStyle?: (mesh: RenderMesh) => BatchStyleOverride | undefined,
    resolveInstanceStyle?: (inst: RenderTemplateInstance) => BatchStyleOverride | undefined,
  ): void {
    interface BucketTotals {
      spec: BucketSpec;
      instances: number;
      vertices: number;
      indices: number;
      seenTemplates: Set<string>;
    }
    const totals = new Map<string, BucketTotals>();

    const addCount = (spec: BucketSpec, vertices: number, indices: number, templateKey: string | null) => {
      if (this.batches.has(spec.key)) return;
      let entry = totals.get(spec.key);
      if (!entry) {
        entry = { spec, instances: 0, vertices: 0, indices: 0, seenTemplates: new Set() };
        totals.set(spec.key, entry);
      }
      entry.instances += 1;
      if (templateKey !== null) {
        if (!entry.seenTemplates.has(templateKey)) {
          entry.seenTemplates.add(templateKey);
          entry.vertices += vertices;
          entry.indices += indices;
        }
      } else {
        entry.vertices += vertices;
        entry.indices += indices;
      }
    };

    for (const mesh of plan.meshes) {
      const vertexCount =
        mesh.positions instanceof Float32Array
          ? Math.floor(mesh.positions.length / 3)
          : mesh.positions.length;
      const indexCount = mesh.indices.length;
      if (vertexCount === 0 || indexCount === 0) continue;
      const style = resolveMeshStyle?.(mesh);
      const spec = this.resolveBucketSpec(
        mesh.entityType,
        mesh.opacity,
        mesh.doubleSided,
        style,
      );
      addCount(spec, vertexCount, indexCount, null);
    }

    for (const inst of plan.templateInstances ?? []) {
      const tmpl = this.currentTemplates.get(inst.templateId);
      if (!tmpl) continue;
      const style = resolveInstanceStyle?.(inst);
      const spec = this.resolveBucketSpec(inst.entityType, inst.opacity, false, style);
      addCount(spec, tmpl.vertexCount, tmpl.indexCount, tmpl.key);
    }

    for (const total of totals.values()) {
      const batch = this.createBatch(
        total.spec,
        Math.max(8, Math.ceil(total.instances * 1.15)),
        Math.max(total.spec.isSpace ? 4096 : 16384, Math.ceil(total.vertices * 1.15)),
        Math.max(total.spec.isSpace ? 8192 : 32768, Math.ceil(total.indices * 1.15)),
      );
      this.batches.set(total.spec.key, batch);
    }
  }

  addMesh(
    mesh: RenderMesh,
    styleOverride?: BatchStyleOverride,
    prebuiltGeometry?: THREE.BufferGeometry,
  ): boolean {
    const geometry =
      prebuiltGeometry ??
      createBufferGeometryFromMeshData(mesh.positions, mesh.normals, mesh.indices);
    if (!geometry) return false;

    const posAttr = geometry.getAttribute('position');
    const vertexCount = posAttr ? posAttr.count : 0;
    const indexCount = geometry.getIndex()?.count ?? vertexCount;
    if (vertexCount === 0 || indexCount === 0) {
      if (!prebuiltGeometry) geometry.dispose();
      return false;
    }

    const spec = this.resolveBucketSpec(
      mesh.entityType,
      mesh.opacity,
      mesh.doubleSided,
      styleOverride,
    );
    const batch = this.getOrCreateBatch(spec, 1, vertexCount, indexCount);
    const geometryId = batch.mesh.addGeometry(geometry);
    batch.activeGeometryCount += 1;

    const instanceId = batch.mesh.addInstance(geometryId);
    const baseColor = new THREE.Color(styleOverride?.color ?? (mesh.color || '#cbd5e1'));
    const baseMatrix = new THREE.Matrix4();
    const zOffset = this.entityZOffsets.get(mesh.entityId) ?? 0;
    if (zOffset !== 0) {
      _tmpMat.makeTranslation(0, 0, zOffset);
      batch.mesh.setMatrixAt(instanceId, _tmpMat);
    }
    batch.mesh.setColorAt(instanceId, baseColor);

    const groupTag =
      styleOverride?.groupTag ?? (spec.isSpace ? 'spaces' : this.options.defaultGroupTag);
    const part: BatchPart = {
      geometryId,
      instanceId,
      templateKey: null,
      vertexCount,
      indexCount,
      baseColor,
      baseMatrix,
      aabb: mesh.aabb,
      meta: {
        entityId: mesh.entityId,
        entityType: mesh.entityType,
        name: mesh.name,
        groupTag,
        buildingId: mesh.buildingId,
        storeyId: mesh.storeyId,
        materialId: mesh.materialId,
      },
    };
    this.recordPart(batch, part);

    if (!prebuiltGeometry) geometry.dispose();
    return true;
  }

  addTemplateInstance(
    inst: RenderTemplateInstance,
    styleOverride?: BatchStyleOverride,
  ): boolean {
    const tmpl = this.currentTemplates.get(inst.templateId);
    if (!tmpl) return false;

    const spec = this.resolveBucketSpec(inst.entityType, inst.opacity, false, styleOverride);
    const existingGeoId = this.batches.get(spec.key)?.templateGeoIdByKey.get(tmpl.key);
    const batch =
      existingGeoId !== undefined
        ? this.getOrCreateBatch(spec, 1, 0, 0)
        : this.getOrCreateBatch(spec, 1, tmpl.vertexCount, tmpl.indexCount);

    let geometryId = batch.templateGeoIdByKey.get(tmpl.key);
    if (geometryId === undefined) {
      geometryId = batch.mesh.addGeometry(tmpl.geometry);
      batch.templateGeoIdByKey.set(tmpl.key, geometryId);
      batch.templateRefCountByKey.set(tmpl.key, 0);
      batch.activeGeometryCount += 1;
    }

    const instanceId = batch.mesh.addInstance(geometryId);
    batch.templateRefCountByKey.set(
      tmpl.key,
      (batch.templateRefCountByKey.get(tmpl.key) ?? 0) + 1,
    );

    const baseMatrix = new THREE.Matrix4().fromArray(inst.transform);
    const zOffset = this.entityZOffsets.get(inst.entityId) ?? 0;
    _tmpMat.copy(baseMatrix);
    _tmpMat.elements[14] = _tmpMat.elements[14]! + zOffset;
    batch.mesh.setMatrixAt(instanceId, _tmpMat);

    const baseColor = new THREE.Color(styleOverride?.color ?? (inst.color || '#cbd5e1'));
    batch.mesh.setColorAt(instanceId, baseColor);

    const groupTag =
      styleOverride?.groupTag ?? (spec.isSpace ? 'spaces' : this.options.defaultGroupTag);
    const part: BatchPart = {
      geometryId,
      instanceId,
      templateKey: tmpl.key,
      vertexCount: tmpl.vertexCount,
      indexCount: tmpl.indexCount,
      baseColor,
      baseMatrix,
      aabb: inst.aabb,
      meta: {
        entityId: inst.entityId,
        entityType: inst.entityType,
        name: inst.name,
        groupTag,
        buildingId: inst.buildingId,
        storeyId: inst.storeyId,
        materialId: inst.materialId,
      },
    };
    this.recordPart(batch, part);
    return true;
  }

  removeEntity(entityId: string): void {
    const batches = this.entityBatches.get(entityId);
    if (!batches) return;

    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;

      for (const part of parts) {
        batch.mesh.deleteInstance(part.instanceId);
        batch.entityByInstance.delete(part.instanceId);
        batch.partByInstance.delete(part.instanceId);

        if (part.templateKey !== null) {
          const nextRefs = (batch.templateRefCountByKey.get(part.templateKey) ?? 1) - 1;
          if (nextRefs <= 0) {
            batch.templateRefCountByKey.delete(part.templateKey);
            batch.templateGeoIdByKey.delete(part.templateKey);
            batch.mesh.deleteGeometry(part.geometryId);
            batch.activeGeometryCount -= 1;
            batch.deletedVertices += part.vertexCount;
            batch.deletedIndices += part.indexCount;
          } else {
            batch.templateRefCountByKey.set(part.templateKey, nextRefs);
          }
        } else {
          batch.mesh.deleteGeometry(part.geometryId);
          batch.activeGeometryCount -= 1;
          batch.deletedVertices += part.vertexCount;
          batch.deletedIndices += part.indexCount;
        }
      }

      batch.partsByEntity.delete(entityId);

      if (batch.activeGeometryCount === 0 && batch.mesh.instanceCount === 0) {
        this.resetEmptyBatchMesh(batch);
      } else if (batch.deletedVertices > Math.max(4096, Math.floor(batch.vertexCapacity * 0.25))) {
        batch.mesh.optimize();
        batch.deletedVertices = 0;
        batch.deletedIndices = 0;
      }
    }

    this.entityBatches.delete(entityId);
    this.entityZOffsets.delete(entityId);
  }

  hasEntity(entityId: string): boolean {
    const batches = this.entityBatches.get(entityId);
    return batches !== undefined && batches.size > 0;
  }

  getEntityIds(): string[] {
    return Array.from(this.entityBatches.keys());
  }

  isEntityVisible(entityId: string): boolean {
    const batches = this.entityBatches.get(entityId);
    if (!batches) return false;
    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;
      for (const part of parts) {
        if (batch.mesh.getVisibleAt(part.instanceId)) return true;
      }
    }
    return false;
  }

  setEntityVisible(entityId: string, visible: boolean): boolean {
    const batches = this.entityBatches.get(entityId);
    if (!batches) return false;
    let changed = false;
    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;
      for (const part of parts) {
        if (batch.mesh.getVisibleAt(part.instanceId) !== visible) {
          batch.mesh.setVisibleAt(part.instanceId, visible);
          changed = true;
        }
      }
    }
    return changed;
  }

  applyVisibility(predicate: (meta: BatchedEntityMeta) => boolean): boolean {
    let changed = false;
    for (const batch of this.batches.values()) {
      for (const parts of batch.partsByEntity.values()) {
        for (const part of parts) {
          const visible = predicate(part.meta);
          if (batch.mesh.getVisibleAt(part.instanceId) !== visible) {
            batch.mesh.setVisibleAt(part.instanceId, visible);
            changed = true;
          }
        }
      }
    }
    return changed;
  }

  setEntityColor(entityId: string, color: THREE.Color | null): void {
    const batches = this.entityBatches.get(entityId);
    if (!batches) return;
    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;
      for (const part of parts) {
        _tmpColor.copy(color ?? part.baseColor);
        batch.mesh.setColorAt(part.instanceId, _tmpColor);
      }
    }
  }

  setEntityZOffset(entityId: string, dz: number): void {
    if (dz === 0) {
      this.entityZOffsets.delete(entityId);
    } else {
      this.entityZOffsets.set(entityId, dz);
    }
    const batches = this.entityBatches.get(entityId);
    if (!batches) return;
    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;
      for (const part of parts) {
        _tmpMat.copy(part.baseMatrix);
        _tmpMat.elements[14] = _tmpMat.elements[14]! + dz;
        batch.mesh.setMatrixAt(part.instanceId, _tmpMat);
      }
    }
  }

  getEntityBoundingBox(entityId: string, target = new THREE.Box3()): THREE.Box3 | null {
    target.makeEmpty();
    const batches = this.entityBatches.get(entityId);
    if (!batches) return null;
    const zOffset = this.entityZOffsets.get(entityId) ?? 0;
    let found = false;
    for (const batch of batches) {
      const parts = batch.partsByEntity.get(entityId);
      if (!parts) continue;
      for (const part of parts) {
        if (part.aabb) {
          _tmpBox.min.set(part.aabb.min[0], part.aabb.min[1], part.aabb.min[2] + zOffset);
          _tmpBox.max.set(part.aabb.max[0], part.aabb.max[1], part.aabb.max[2] + zOffset);
          target.union(_tmpBox);
          found = true;
        } else {
          const partBox = batch.mesh.getBoundingBoxAt(part.geometryId, _tmpBox);
          if (partBox && !partBox.isEmpty()) {
            batch.mesh.getMatrixAt(part.instanceId, _tmpMat);
            partBox.applyMatrix4(_tmpMat);
            target.union(partBox);
            found = true;
          }
        }
      }
    }
    return found && !target.isEmpty() ? target : null;
  }

  setSpacesVisible(visible: boolean): void {
    this.spacesRoot.visible = visible;
  }

  setGroupOpacity(groupTag: string, opacity: number | null): void {
    for (const batch of this.batches.values()) {
      const matchesGroup =
        (groupTag === 'spaces' && batch.spec.isSpace) ||
        Array.from(batch.partByInstance.values()).some((part) => part.meta.groupTag === groupTag);
      if (!matchesGroup) continue;
      if (opacity === null) {
        batch.material.opacity = batch.spec.opacity;
        batch.material.transparent = batch.spec.transparent;
        batch.material.depthWrite = !batch.spec.transparent;
      } else {
        const clamped = clamp(opacity, 0.05, 1.0);
        batch.material.opacity = clamped;
        batch.material.transparent = clamped < 0.999 || batch.spec.isSpace;
        batch.material.depthWrite = !batch.material.transparent;
      }
    }
  }

  setClippingPlanes(planes: THREE.Plane[]): void {
    this.clippingPlanes = planes.length > 0 ? planes : null;
    for (const batch of this.batches.values()) {
      batch.material.clippingPlanes = this.clippingPlanes;
    }
  }

  resolveHit(hit: THREE.Intersection): BatchedEntityMeta | null {
    if (!(hit.object instanceof THREE.BatchedMesh) || hit.batchId === undefined) {
      return null;
    }
    const batch = this.batchByMesh.get(hit.object);
    if (!batch) return null;
    return batch.partByInstance.get(hit.batchId)?.meta ?? null;
  }

  getPickableMeshes(): THREE.BatchedMesh[] {
    const meshes: THREE.BatchedMesh[] = [];
    for (const batch of this.batches.values()) {
      if (!batch.mesh.visible || batch.mesh.instanceCount === 0) continue;
      if (batch.spec.isSpace && !this.spacesRoot.visible) continue;
      meshes.push(batch.mesh);
    }
    return meshes;
  }

  getInstanceCount(): number {
    let count = 0;
    for (const batch of this.batches.values()) {
      count += batch.mesh.instanceCount;
    }
    return count;
  }

  updateBounds(): void {
    for (const batch of this.batches.values()) {
      batch.mesh.computeBoundingBox();
      batch.mesh.computeBoundingSphere();
    }
  }

  getWorldBoundingBox(target = new THREE.Box3()): THREE.Box3 | null {
    target.makeEmpty();
    for (const batch of this.batches.values()) {
      if (batch.mesh.instanceCount === 0) continue;
      if (batch.mesh.boundingBox && !batch.mesh.boundingBox.isEmpty()) {
        target.union(batch.mesh.boundingBox);
      }
    }
    return target.isEmpty() ? null : target;
  }

  clear(): void {
    for (const batch of this.batches.values()) {
      batch.mesh.parent?.remove(batch.mesh);
      batch.mesh.dispose();
      batch.material.dispose();
    }
    this.batches.clear();
    this.batchByMesh.clear();
    this.entityBatches.clear();
    this.entityZOffsets.clear();
    this.currentTemplates.clear();
    for (const entry of this.templateEntriesByKey.values()) {
      entry.geometry.dispose();
    }
    this.templateEntriesByKey.clear();
  }

  dispose(): void {
    this.clear();
  }

  private resolveBucketSpec(
    entityType: string,
    opacity: number,
    doubleSided: boolean | undefined,
    styleOverride?: BatchStyleOverride,
  ): BucketSpec {
    const isSpace = entityType === 'Space' || styleOverride?.groupTag === 'spaces';
    const kind: BatchKind = isSpace
      ? 'space'
      : entityType === 'Reinforcement'
        ? 'reinforcement'
        : 'standard';

    const rawOpacity =
      styleOverride?.opacity !== undefined
        ? clamp(styleOverride.opacity, 0.05, 1.0)
        : isSpace
          ? clamp(opacity, 0.12, 0.28)
          : clamp(opacity, 0.05, 1.0);

    const transparent = isSpace || rawOpacity < 0.999;
    const bucketOpacity = transparent ? quantizeOpacity(rawOpacity) : 1;

    const isMepClosed = entityType === 'MepSegment' || entityType === 'MepNode';
    const frontSideOnly =
      styleOverride?.frontSideOnly !== undefined
        ? styleOverride.frontSideOnly
        : transparent
          ? isMepClosed || doubleSided === false
          : doubleSided === false;

    const roughness = Number((styleOverride?.rough ?? (isSpace ? 0.9 : 0.72)).toFixed(2));
    const metalness = Number(
      (styleOverride?.metalness ?? (kind === 'reinforcement' ? 0.45 : 0.08)).toFixed(2),
    );
    const castShadow =
      styleOverride?.castShadow ?? (kind === 'standard' && !transparent && this.options.castShadow);

    const key = [
      kind,
      isSpace ? 'S' : 'M',
      transparent ? 'T' : 'O',
      bucketOpacity.toFixed(2),
      frontSideOnly ? 'F' : 'D',
      roughness.toFixed(2),
      metalness.toFixed(2),
      castShadow ? 'C' : 'N',
    ].join('|');

    return {
      key,
      kind,
      isSpace,
      transparent,
      opacity: bucketOpacity,
      frontSideOnly,
      roughness,
      metalness,
      castShadow,
    };
  }

  private createBatch(
    spec: BucketSpec,
    instanceCapacity: number,
    vertexCapacity: number,
    indexCapacity: number,
  ): BatchRecord {
    const material = new THREE.MeshStandardMaterial({
      color: '#ffffff',
      opacity: spec.opacity,
      transparent: spec.transparent,
      depthWrite: !spec.transparent,
      roughness: spec.roughness,
      metalness: spec.metalness,
      side: spec.frontSideOnly ? THREE.FrontSide : THREE.DoubleSide,
      forceSinglePass: true,
      polygonOffset: true,
      polygonOffsetFactor: 1,
      polygonOffsetUnits: 1,
      ...(this.clippingPlanes ? { clippingPlanes: this.clippingPlanes } : {}),
    });

    const instCap = Math.max(1, instanceCapacity);
    const vertCap = Math.max(1, vertexCapacity);
    const idxCap = Math.max(1, indexCapacity);

    const mesh = new THREE.BatchedMesh(instCap, vertCap, idxCap, material);
    mesh.userData.meshBatchKind = spec.kind;
    mesh.castShadow = spec.castShadow;
    mesh.receiveShadow = this.options.receiveShadow;
    mesh.sortObjects = spec.transparent;
    mesh.perObjectFrustumCulled = false;

    (spec.isSpace ? this.spacesRoot : this.root).add(mesh);

    const record: BatchRecord = {
      spec,
      mesh,
      material,
      partsByEntity: new Map(),
      entityByInstance: new Map(),
      partByInstance: new Map(),
      templateGeoIdByKey: new Map(),
      templateRefCountByKey: new Map(),
      instanceCapacity: instCap,
      vertexCapacity: vertCap,
      indexCapacity: idxCap,
      activeGeometryCount: 0,
      deletedVertices: 0,
      deletedIndices: 0,
    };
    this.batchByMesh.set(mesh, record);
    return record;
  }

  private resetEmptyBatchMesh(batch: BatchRecord): void {
    const parent = batch.spec.isSpace ? this.spacesRoot : this.root;
    this.batchByMesh.delete(batch.mesh);
    parent.remove(batch.mesh);
    batch.mesh.dispose();

    const mesh = new THREE.BatchedMesh(
      batch.instanceCapacity,
      batch.vertexCapacity,
      batch.indexCapacity,
      batch.material,
    );
    mesh.userData.meshBatchKind = batch.spec.kind;
    mesh.castShadow = batch.spec.castShadow;
    mesh.receiveShadow = this.options.receiveShadow;
    mesh.sortObjects = batch.spec.transparent;
    mesh.perObjectFrustumCulled = false;
    parent.add(mesh);

    batch.mesh = mesh;
    batch.templateGeoIdByKey.clear();
    batch.templateRefCountByKey.clear();
    batch.deletedVertices = 0;
    batch.deletedIndices = 0;
    this.batchByMesh.set(mesh, batch);
  }

  private ensureBatchCapacity(
    batch: BatchRecord,
    neededInstances: number,
    neededVertices: number,
    neededIndices: number,
  ): void {
    if (batch.mesh.instanceCount + neededInstances > batch.instanceCapacity) {
      batch.instanceCapacity = Math.max(
        batch.instanceCapacity * 2,
        batch.mesh.instanceCount + neededInstances,
        16,
      );
      batch.mesh.setInstanceCount(batch.instanceCapacity);
    }

    if (
      neededVertices > 0 &&
      (batch.mesh.unusedVertexCount < neededVertices || batch.mesh.unusedIndexCount < neededIndices)
    ) {
      if (batch.activeGeometryCount === 0 && batch.mesh.instanceCount === 0) {
        this.resetEmptyBatchMesh(batch);
      } else if (batch.deletedVertices > 0 || batch.deletedIndices > 0) {
        batch.mesh.optimize();
        batch.deletedVertices = 0;
        batch.deletedIndices = 0;
      }
    }

    if (
      batch.mesh.unusedVertexCount < neededVertices ||
      batch.mesh.unusedIndexCount < neededIndices
    ) {
      const usedVertices = batch.vertexCapacity - batch.mesh.unusedVertexCount;
      const usedIndices = batch.indexCapacity - batch.mesh.unusedIndexCount;
      batch.vertexCapacity = Math.max(batch.vertexCapacity * 2, usedVertices + neededVertices);
      batch.indexCapacity = Math.max(batch.indexCapacity * 2, usedIndices + neededIndices);
      batch.mesh.setGeometrySize(batch.vertexCapacity, batch.indexCapacity);
    }
  }

  private getOrCreateBatch(
    spec: BucketSpec,
    neededInstances: number,
    neededVertices: number,
    neededIndices: number,
  ): BatchRecord {
    let batch = this.batches.get(spec.key);
    if (!batch) {
      batch = this.createBatch(
        spec,
        Math.max(16, neededInstances * 4),
        Math.max(spec.isSpace ? 4096 : 16384, neededVertices * 2),
        Math.max(spec.isSpace ? 8192 : 32768, neededIndices * 2),
      );
      this.batches.set(spec.key, batch);
    }
    this.ensureBatchCapacity(batch, neededInstances, neededVertices, neededIndices);
    return batch;
  }

  private recordPart(batch: BatchRecord, part: BatchPart): void {
    const eid = part.meta.entityId;
    const parts = batch.partsByEntity.get(eid) ?? [];
    parts.push(part);
    batch.partsByEntity.set(eid, parts);
    batch.entityByInstance.set(part.instanceId, eid);
    batch.partByInstance.set(part.instanceId, part);

    let set = this.entityBatches.get(eid);
    if (!set) {
      set = new Set();
      this.entityBatches.set(eid, set);
    }
    set.add(batch);
  }
}
