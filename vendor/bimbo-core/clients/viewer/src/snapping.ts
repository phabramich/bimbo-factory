import { Camera, Plane, Vector2, Vector3 } from 'three';
import type { MepSnapPrimitives, Point3 } from './render/bmbp';

export type { MepSnapPrimitives };

export enum Axis {
  X,
  Y,
  Z,
}
export interface WorkPlane {
  axis: Axis;
  position: number;
}
export enum Snap {
  Vertex = 'Vertex',
  Midpoint = 'Midpoint',
  Edge = 'Edge',
  Section = 'Intersection',
  Grid = 'Grid',
  Plane = 'Work plane',
  Face = 'Face',
  Axis = 'Aligned',
  Draft = 'Draft point',
}
export interface Pick {
  point: Point3;
  kind: Snap;
}
interface Edges {
  positions: Float32Array;
  partsByEntity: Map<string, { start: number; vertexCount: number }[]>;
}

const tolerance = 0.00001;

// Use the actual model edges, never triangle diagonals or selection boxes.
// Bucket by screen tiles once per camera/model/plane, not once per mouse move.
export class SnapIndex {
  private tiles = new Map<number, number[]>();
  private key = '';
  private data: number[] = [];
  private mepEntityIds: string[] = [];
  private columns = 0;
  private tile = 48;
  reset() {
    this.key = '';
    this.tiles.clear();
    this.data = [];
    this.mepEntityIds = [];
  }
  build(
    camera: Camera,
    width: number,
    height: number,
    edges: Edges | null,
    visible: (id: string) => boolean,
    cuts: Plane[],
    work?: WorkPlane,
    mep?: MepSnapPrimitives,
    lift?: (id: string) => number,
  ) {
    const key = [
      width,
      height,
      // OrbitControls can leave sub-nanometre drift in an otherwise fixed pose.
      ...camera.matrixWorld.elements.map((v) => v.toFixed(10)),
      ...camera.projectionMatrix.elements,
      ...cuts.flatMap((c) => [...c.normal.toArray(), c.constant]),
      work?.axis,
      work?.position,
    ].join(',');
    if (key === this.key) return;
    this.reset();
    this.key = key;
    this.columns = Math.ceil(width / this.tile) + 1;
    const a = new Vector3(),
      b = new Vector3(),
      pa = new Vector3(),
      pb = new Vector3();
    const screen = (p: Vector3) => {
      p.project(camera);
      p.x = ((p.x + 1) * width) / 2;
      p.y = ((1 - p.y) * height) / 2;
    };
    const appendSegment = (
      ax: number,
      ay: number,
      az: number,
      bx: number,
      by: number,
      bz: number,
      mepEntityIdx = -1,
    ) => {
      a.set(ax, ay, az);
      b.set(bx, by, bz);
      let clipped = 0;
      for (const cut of cuts) {
        const da = cut.distanceToPoint(a),
          db = cut.distanceToPoint(b);
        if (da < -tolerance && db < -tolerance) return;
        if (da < -tolerance) {
          a.lerp(b, da / (da - db));
          clipped |= 1;
        }
        if (db < -tolerance) {
          b.lerp(a, db / (db - da));
          clipped |= 2;
        }
      }
      if (work) {
        const da = a.getComponent(work.axis) - work.position,
          db = b.getComponent(work.axis) - work.position;
        if (Math.abs(da) > tolerance || Math.abs(db) > tolerance) {
          if (Math.min(da, db) > tolerance || Math.max(da, db) < -tolerance) return;
          if (Math.abs(da) > tolerance) {
            if (Math.abs(db) <= tolerance) a.copy(b);
            else {
              a.lerp(b, da / (da - db));
              clipped = 3;
            }
          }
          b.copy(a);
        }
        a.setComponent(work.axis, work.position);
        b.setComponent(work.axis, work.position);
      }
      screen(pa.copy(a));
      screen(pb.copy(b));
      if (Math.min(pa.z, pb.z) > 1 || Math.max(pa.z, pb.z) < -1) return;
      const left = Math.max(0, Math.floor((Math.min(pa.x, pb.x) - 12) / this.tile));
      const right = Math.min(this.columns - 1, Math.floor((Math.max(pa.x, pb.x) + 12) / this.tile));
      const top = Math.max(0, Math.floor((Math.min(pa.y, pb.y) - 12) / this.tile));
      const bottom = Math.min(
        Math.floor(height / this.tile),
        Math.floor((Math.max(pa.y, pb.y) + 12) / this.tile),
      );
      if (left > right || top > bottom) return;
      const i = this.data.length;
      this.data.push(a.x, a.y, a.z, b.x, b.y, b.z, clipped, mepEntityIdx);
      for (let y = top; y <= bottom; ++y)
        for (let x = left; x <= right; ++x) {
          const tile = y * this.columns + x;
          const row = this.tiles.get(tile);
          if (row) row.push(i);
          else this.tiles.set(tile, [i]);
        }
    };
    if (edges) {
      for (const [id, parts] of edges.partsByEntity) {
        if (!visible(id)) continue;
        for (const { start, vertexCount } of parts) {
          for (let i = start; i < start + vertexCount; i += 2) {
            const o = i * 3;
            appendSegment(
              edges.positions[o]!,
              edges.positions[o + 1]!,
              edges.positions[o + 2]!,
              edges.positions[o + 3]!,
              edges.positions[o + 4]!,
              edges.positions[o + 5]!,
            );
          }
        }
      }
    }
    if (mep) {
      for (const seg of mep.segments) {
        if (!visible(seg.entityId)) continue;
        const dz = lift ? lift(seg.entityId) : 0;
        const idx = this.mepEntityIds.length;
        this.mepEntityIds.push(seg.entityId);
        appendSegment(seg.a[0], seg.a[1], seg.a[2] + dz, seg.b[0], seg.b[1], seg.b[2] + dz, idx);
      }
      for (const pt of mep.points) {
        if (!visible(pt.entityId)) continue;
        const dz = lift ? lift(pt.entityId) : 0;
        const idx = this.mepEntityIds.length;
        this.mepEntityIds.push(pt.entityId);
        appendSegment(pt.p[0], pt.p[1], pt.p[2] + dz, pt.p[0], pt.p[1], pt.p[2] + dz, idx);
      }
    }
  }

  nearest(
    camera: Camera,
    width: number,
    height: number,
    x: number,
    y: number,
    draft: Point3[],
    work: WorkPlane | undefined,
    clear: (p: Vector3, mepEntityId?: string) => boolean,
  ): Pick | null {
    const candidates: {
      p: Vector3;
      kind: Snap;
      score: number;
      depth: number;
      mepEntityId?: string;
    }[] = [];
    const projected = new Vector3();
    const distance = (p: Vector3) => {
      projected.copy(p).project(camera);
      if (Math.abs(projected.z) > 1) return Infinity;
      return Math.hypot(((projected.x + 1) * width) / 2 - x, ((1 - projected.y) * height) / 2 - y);
    };
    const add = (p: Vector3, kind: Snap, bias = 0, mepEntityId?: string) => {
      const px = distance(p);
      // Within half a pixel (e.g. top view), prefer the nearer floor.
      if (px <= (kind === Snap.Edge ? 6 : 10))
        candidates.push({
          p: p.clone(),
          kind,
          score: Math.round(px * 2) / 2 + bias,
          depth: projected.z,
          mepEntityId,
        });
    };
    for (const pt of draft) {
      const p = new Vector3(...pt);
      if (work) p.setComponent(work.axis, work.position);
      add(p, Snap.Draft, -2);
    }
    const a = new Vector3(),
      b = new Vector3(),
      mid = new Vector3();
    const tile = Math.floor(y / this.tile) * this.columns + Math.floor(x / this.tile);
    const mouse = new Vector2(x, y),
      dir = new Vector2(),
      start = new Vector2();
    for (const i of this.tiles.get(tile) ?? []) {
      a.fromArray(this.data, i);
      b.fromArray(this.data, i + 3);
      const clipped = this.data[i + 6]!;
      const mepIdx = this.data[i + 7]!;
      const mepEntityId = mepIdx >= 0 ? this.mepEntityIds[mepIdx] : undefined;
      add(a, clipped & 1 ? Snap.Section : Snap.Vertex, 0, mepEntityId);
      if (a.distanceToSquared(b) < 1e-12) continue;
      add(b, clipped & 2 ? Snap.Section : Snap.Vertex, 0, mepEntityId);
      add(mid.lerpVectors(a, b, 0.5), Snap.Midpoint, 1, mepEntityId);
      const pa = a.clone().project(camera),
        pb = b.clone().project(camera);
      start.set(((pa.x + 1) * width) / 2, ((1 - pa.y) * height) / 2);
      dir.set(((pb.x - pa.x) * width) / 2, ((pa.y - pb.y) * height) / 2);
      const u = mouse.clone().sub(start).dot(dir) / dir.lengthSq();
      // Interpolate depth in projected space before unprojecting a perspective edge.
      if (u > 0 && u < 1) add(pa.lerp(pb, u).unproject(camera), Snap.Edge, 8, mepEntityId);
    }
    candidates.sort((a, b) => a.score - b.score || a.depth - b.depth);
    const seen = new Set<string>();
    for (const { p, kind, mepEntityId } of candidates) {
      const key = p
        .toArray()
        .map((n) => n.toFixed(5))
        .join();
      if (seen.has(key)) continue;
      seen.add(key);
      if (work || kind === Snap.Draft || clear(p, mepEntityId)) return { point: p.toArray(), kind };
      if (seen.size >= 6) break;
    }
    return null;
  }
}
