export type Point3 = [number, number, number];

export interface Aabb3 {
  min: Point3;
  max: Point3;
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
  indices: number[] | Uint16Array | Uint32Array;
  aabb: Aabb3;
}

export interface RenderTemplate {
  id: number;
  positions: Point3[] | Float32Array;
  normals: Point3[] | Float32Array;
  indices: number[] | Uint16Array | Uint32Array;
}

export interface RenderTemplateInstance {
  entityId: string;
  entityType: string;
  name: string;
  buildingId: string | null;
  storeyId: string | null;
  materialId: string | null;
  color: string;
  opacity: number;
  templateId: number;
  transform: number[] | Float32Array;
  aabb: Aabb3;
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

export interface RenderLine {
  entityId: string;
  entityType: string;
  label: string;
  buildingId: string | null;
  start: Point3;
  end: Point3;
  color: string;
}

export interface RenderPlan {
  docId?: string;
  revision: number;
  meshes: RenderMesh[];
  instances?: InstanceMeshRef[];
  templates?: RenderTemplate[];
  templateInstances?: RenderTemplateInstance[];
  lines: RenderLine[];
  worldAabb: Aabb3 | null;
  baseRevision?: number;
  affectedEntityIds?: string[];
}

export interface RenderPlanDiff extends RenderPlan {
  baseRevision: number;
  affectedEntityIds: string[];
}

export interface MepSnapSegment {
  entityId: string;
  a: Point3;
  b: Point3;
}

export interface MepSnapPoint {
  entityId: string;
  p: Point3;
}

export interface MepSnapPrimitives {
  segments: MepSnapSegment[];
  points: MepSnapPoint[];
}

type BinaryIndexType = 'u16' | 'u32';

interface BinaryMeshHeaderV1 {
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

interface BinaryMeshHeaderV2 extends BinaryMeshHeaderV1 {
  idxType: BinaryIndexType;
}

interface BinaryTemplateHeader {
  id: number;
  posByteOffset: number;
  posFloatCount: number;
  normByteOffset: number;
  normFloatCount: number;
  idxByteOffset: number;
  idxCount: number;
  idxType: BinaryIndexType;
}

interface BinaryTemplateInstanceHeader {
  templateId: number;
  entityId: string;
  entityType: string;
  name: string;
  buildingIdx?: number | null;
  storeyIdx?: number | null;
  materialIdx?: number | null;
  colorIdx: number;
  opacity: number;
}

interface BinaryPlanHeaderV1 {
  docId?: string;
  revision: number;
  baseRevision?: number;
  affectedEntityIds?: string[];
  bbox: Aabb3 | null;
  instances?: InstanceMeshRef[];
  gridLines?: RenderLine[];
  spaces?: unknown[];
  meshes: BinaryMeshHeaderV1[];
}

interface BinaryPlanHeaderV2 {
  docId?: string;
  revision: number;
  baseRevision?: number;
  affectedEntityIds?: string[];
  bbox: Aabb3 | null;
  instances?: InstanceMeshRef[];
  gridLines?: RenderLine[];
  spaces?: unknown[];
  strings?: string[];
  meshes?: BinaryMeshHeaderV2[];
  templates?: BinaryTemplateHeader[];
  templateInstances?: BinaryTemplateInstanceHeader[];
  instanceTransformsByteOffset?: number;
  instanceAabbsByteOffset?: number;
}

const textDecoder = new TextDecoder();

function sliceFloat32(
  buffer: ArrayBuffer,
  binStart: number,
  byteOffset: number,
  floatCount: number,
  label: string,
): Float32Array {
  if (!Number.isInteger(byteOffset) || byteOffset < 0 || !Number.isInteger(floatCount) || floatCount < 0) {
    throw new Error(`Invalid BMBP float slice params for ${label}`);
  }
  const absOffset = binStart + byteOffset;
  if (absOffset % 4 !== 0) {
    throw new Error(`Unaligned BMBP float32 offset ${absOffset} for ${label}`);
  }
  const byteLength = floatCount * 4;
  if (absOffset + byteLength > buffer.byteLength) {
    throw new Error(`BMBP float32 slice out of bounds for ${label}`);
  }
  return new Float32Array(buffer, absOffset, floatCount);
}

function sliceIndices(
  buffer: ArrayBuffer,
  binStart: number,
  byteOffset: number,
  idxCount: number,
  idxType: BinaryIndexType,
  label: string,
): Uint16Array | Uint32Array {
  if (!Number.isInteger(byteOffset) || byteOffset < 0 || !Number.isInteger(idxCount) || idxCount < 0) {
    throw new Error(`Invalid BMBP index slice params for ${label}`);
  }
  const absOffset = binStart + byteOffset;
  if (idxType === 'u16') {
    if (absOffset % 2 !== 0) {
      throw new Error(`Unaligned BMBP u16 offset ${absOffset} for ${label}`);
    }
    const byteLength = idxCount * 2;
    if (absOffset + byteLength > buffer.byteLength) {
      throw new Error(`BMBP u16 slice out of bounds for ${label}`);
    }
    return new Uint16Array(buffer, absOffset, idxCount);
  }
  if (idxType === 'u32') {
    if (absOffset % 4 !== 0) {
      throw new Error(`Unaligned BMBP u32 offset ${absOffset} for ${label}`);
    }
    const byteLength = idxCount * 4;
    if (absOffset + byteLength > buffer.byteLength) {
      throw new Error(`BMBP u32 slice out of bounds for ${label}`);
    }
    return new Uint32Array(buffer, absOffset, idxCount);
  }
  throw new Error(`Unsupported BMBP index type: ${String(idxType)}`);
}

function computeAabbFromPositions(positions: Float32Array): Aabb3 {
  if (positions.length < 3) {
    return { min: [0, 0, 0], max: [0, 0, 0] };
  }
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
  return { min, max };
}

function decodeMeshEntry(
  buffer: ArrayBuffer,
  binStart: number,
  mh: BinaryMeshHeaderV1,
  idxType: BinaryIndexType,
): RenderMesh {
  const label = `mesh '${mh.entityId}'`;
  const positions = sliceFloat32(buffer, binStart, mh.posByteOffset, mh.posFloatCount, `${label}.pos`);
  const normals = sliceFloat32(buffer, binStart, mh.normByteOffset, mh.normFloatCount, `${label}.norm`);
  const indices = sliceIndices(buffer, binStart, mh.idxByteOffset, mh.idxCount, idxType, `${label}.idx`);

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
    aabb: mh.aabb ?? computeAabbFromPositions(positions),
  };
}

/**
 * Decode a BMBP v1 or v2 binary payload into a RenderPlan using zero-copy
 * Float32Array / Uint16Array / Uint32Array views over the underlying ArrayBuffer.
 */
export function decodeRenderPlanBinary(buffer: ArrayBuffer): RenderPlan {
  if (buffer.byteLength < 12) {
    throw new Error('Invalid BMBP payload: shorter than 12 bytes');
  }
  const magic = new Uint8Array(buffer, 0, 4);
  if (magic[0] !== 0x42 || magic[1] !== 0x4d || magic[2] !== 0x42 || magic[3] !== 0x50) {
    throw new Error('Invalid BMBP magic header');
  }
  const view = new DataView(buffer);
  const version = view.getUint32(4, true);
  if (version !== 1 && version !== 2) {
    throw new Error(`Unsupported BMBP version: ${version}`);
  }
  const jsonLen = view.getUint32(8, true);
  if (jsonLen % 4 !== 0) {
    throw new Error('Invalid BMBP payload: JSON header is not 4-byte aligned');
  }
  const binStart = 12 + jsonLen;
  if (binStart > buffer.byteLength) {
    throw new Error('Invalid BMBP payload: JSON header truncated');
  }

  const jsonBytes = new Uint8Array(buffer, 12, jsonLen);
  const jsonText = textDecoder.decode(jsonBytes);

  if (version === 1) {
    const header = JSON.parse(jsonText) as BinaryPlanHeaderV1;
    const meshes = (header.meshes ?? []).map((mh) => decodeMeshEntry(buffer, binStart, mh, 'u32'));
    return {
      docId: header.docId,
      revision: header.revision,
      meshes,
      instances: header.instances ?? [],
      lines: header.gridLines ?? [],
      worldAabb: header.bbox ?? null,
      baseRevision: header.baseRevision,
      affectedEntityIds: header.affectedEntityIds,
    };
  }

  const header = JSON.parse(jsonText) as BinaryPlanHeaderV2;
  const meshes = (header.meshes ?? []).map((mh) =>
    decodeMeshEntry(buffer, binStart, mh, mh.idxType ?? 'u32'),
  );

  const templates: RenderTemplate[] = (header.templates ?? []).map((th) => {
    const label = `template ${th.id}`;
    return {
      id: th.id,
      positions: sliceFloat32(buffer, binStart, th.posByteOffset, th.posFloatCount, `${label}.pos`),
      normals: sliceFloat32(buffer, binStart, th.normByteOffset, th.normFloatCount, `${label}.norm`),
      indices: sliceIndices(buffer, binStart, th.idxByteOffset, th.idxCount, th.idxType ?? 'u32', `${label}.idx`),
    };
  });

  const rawInstances = header.templateInstances ?? [];
  const instCount = rawInstances.length;
  const strings = header.strings ?? [];
  const resolveString = (idx: number, field: string): string => {
    const val = strings[idx];
    if (val === undefined) {
      throw new Error(`Invalid BMBP v2 ${field} string index ${idx}`);
    }
    return val;
  };

  let templateInstances: RenderTemplateInstance[] = [];
  if (instCount > 0) {
    const transforms = sliceFloat32(
      buffer,
      binStart,
      header.instanceTransformsByteOffset ?? 0,
      instCount * 16,
      'instanceTransforms',
    );
    const aabbs = sliceFloat32(
      buffer,
      binStart,
      header.instanceAabbsByteOffset ?? 0,
      instCount * 6,
      'instanceAabbs',
    );

    templateInstances = rawInstances.map((tih, i) => {
      const buildingId =
        tih.buildingIdx !== undefined && tih.buildingIdx !== null
          ? resolveString(tih.buildingIdx, 'buildingIdx')
          : null;
      const storeyId =
        tih.storeyIdx !== undefined && tih.storeyIdx !== null
          ? resolveString(tih.storeyIdx, 'storeyIdx')
          : null;
      const materialId =
        tih.materialIdx !== undefined && tih.materialIdx !== null
          ? resolveString(tih.materialIdx, 'materialIdx')
          : null;
      const color = resolveString(tih.colorIdx, 'colorIdx');
      const transform = transforms.subarray(i * 16, (i + 1) * 16);
      const aBase = i * 6;
      const aabb: Aabb3 = {
        min: [aabbs[aBase]!, aabbs[aBase + 1]!, aabbs[aBase + 2]!],
        max: [aabbs[aBase + 3]!, aabbs[aBase + 4]!, aabbs[aBase + 5]!],
      };

      return {
        templateId: tih.templateId,
        entityId: tih.entityId,
        entityType: tih.entityType,
        name: tih.name,
        buildingId,
        storeyId,
        materialId,
        color,
        opacity: tih.opacity,
        transform,
        aabb,
      };
    });
  }

  return {
    docId: header.docId,
    revision: header.revision,
    meshes,
    instances: header.instances ?? [],
    templates,
    templateInstances,
    lines: header.gridLines ?? [],
    worldAabb: header.bbox ?? null,
    baseRevision: header.baseRevision,
    affectedEntityIds: header.affectedEntityIds,
  };
}

/**
 * Extract semantic snap centerlines for straight MEP segments and center points
 * for MEP nodes (avoiding dense cylinder/sphere tessellation edges).
 */
export function extractMepSnapPrimitives(
  plan: Pick<RenderPlan, 'meshes' | 'templateInstances'>,
): MepSnapPrimitives {
  const segments: MepSnapSegment[] = [];
  const points: MepSnapPoint[] = [];
  const seenSegments = new Set<string>();
  const seenPoints = new Set<string>();

  for (const inst of plan.templateInstances ?? []) {
    const m = inst.transform;
    if (m.length < 15) continue;

    if (inst.entityType === 'MepSegment') {
      if (seenSegments.has(inst.entityId)) continue;
      const ax = m[12]!;
      const ay = m[13]!;
      const az = m[14]!;
      const bx = ax + m[8]!;
      const by = ay + m[9]!;
      const bz = az + m[10]!;
      if (
        Number.isFinite(ax) &&
        Number.isFinite(ay) &&
        Number.isFinite(az) &&
        Number.isFinite(bx) &&
        Number.isFinite(by) &&
        Number.isFinite(bz)
      ) {
        seenSegments.add(inst.entityId);
        segments.push({
          entityId: inst.entityId,
          a: [ax, ay, az],
          b: [bx, by, bz],
        });
      }
    } else if (inst.entityType === 'MepNode') {
      if (seenPoints.has(inst.entityId)) continue;
      const px = m[12]!;
      const py = m[13]!;
      const pz = m[14]!;
      if (Number.isFinite(px) && Number.isFinite(py) && Number.isFinite(pz)) {
        seenPoints.add(inst.entityId);
        points.push({
          entityId: inst.entityId,
          p: [px, py, pz],
        });
      }
    }
  }

  for (const mesh of plan.meshes ?? []) {
    if (mesh.entityType !== 'MepNode' || seenPoints.has(mesh.entityId)) continue;
    const { min, max } = mesh.aabb;
    const px = (min[0] + max[0]) * 0.5;
    const py = (min[1] + max[1]) * 0.5;
    const pz = (min[2] + max[2]) * 0.5;
    if (Number.isFinite(px) && Number.isFinite(py) && Number.isFinite(pz)) {
      seenPoints.add(mesh.entityId);
      points.push({
        entityId: mesh.entityId,
        p: [px, py, pz],
      });
    }
  }

  return { segments, points };
}
