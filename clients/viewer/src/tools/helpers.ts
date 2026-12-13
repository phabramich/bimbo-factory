import type { BimboSdk } from '../sdk';

export type Point2 = [number, number];
export type Point3 = [number, number, number];

export function sdk(): BimboSdk {
  if (!window.bimbo) {
    throw new Error('window.bimbo SDK is not initialized');
  }
  return window.bimbo;
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export function vertexHistory() {
  const points: Point3[] = [],
    future: Point3[] = [];
  return {
    points,
    push(point: Point3) {
      future.length = 0;
      points.push(point);
    },
    step(redo: boolean) {
      const p = (redo ? future : points).pop();
      if (p) (redo ? points : future).push(p);
    },
  };
}

// A single disposable mesh for a set of rectangular envelopes. Both rings use
// the same winding and are ordered from the base to the top of each box.
export function previewBoxes(boxes: Point3[][]) {
  const positions: Point3[] = [],
    indices: number[] = [];
  for (const box of boxes) {
    const base = positions.length;
    positions.push(...box);
    const quad = (a: number, b: number, c: number, d: number) => {
      indices.push(base + a, base + b, base + c, base + c, base + d, base + a);
    };
    quad(0, 3, 2, 1);
    quad(4, 5, 6, 7);
    for (let i = 0; i < 4; i++) {
      const j = (i + 1) % 4;
      quad(i, j, j + 4, i + 4);
    }
  }
  sdk().setPreview(
    positions.length
      ? [{ positions, indices, normals: [], color: '#2074f3', opacity: 0.28, overlay: true }]
      : [],
  );
}
