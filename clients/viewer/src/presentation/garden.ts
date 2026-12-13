import * as T from 'three';
import { foliage, radial, lampPools } from './planting';
import type { Maps } from './assets';
import type { Offset } from './site';

export function randomStream(seed: number) {
  return () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
}

// Use one draw call per profile, including when a district contains many trees.
export function copies(geometry: T.BufferGeometry, material: T.Material, shadow = true) {
  const transforms: T.Matrix4[] = [],
    colors: T.Color[] = [];
  const item = new T.Object3D();
  return {
    add(
      x: number,
      y: number,
      z: number,
      w: number,
      d: number,
      h: number,
      color: T.ColorRepresentation,
      yaw = 0,
      tilt = 0,
    ) {
      item.position.set(x, y, z);
      item.scale.set(w, d, h);
      item.rotation.set(tilt, 0, yaw, 'ZXY');
      item.updateMatrix();
      transforms.push(item.matrix.clone());
      colors.push(new T.Color(color));
    },
    finish(parent: T.Group) {
      if (!transforms.length) {
        geometry.dispose();
        material.dispose();
        return;
      }
      const mesh = new T.InstancedMesh(geometry, material, transforms.length);
      transforms.forEach((m, i) => {
        mesh.setMatrixAt(i, m);
        mesh.setColorAt(i, colors[i]!);
      });
      mesh.receiveShadow = true;
      mesh.castShadow = shadow;
      parent.add(mesh);
    },
  };
}

export function woodland(center: T.Vector3) {
  const rnd = randomStream(2101);
  const wood = copies(
    new T.CylinderGeometry(0.68, 1, 1, 7).rotateX(Math.PI / 2),
    new T.MeshStandardMaterial({ roughness: 1 }),
  );
  const leaves = copies(new T.PlaneGeometry(), foliage(randomStream(642)));
  const contact = copies(
    new T.PlaneGeometry(),
    new T.MeshBasicMaterial({
      map: radial(),
      color: '#1e2b14',
      transparent: true,
      opacity: 0.63,
      depthWrite: false,
    }),
    false,
  );
  const far = copies(
    new T.IcosahedronGeometry(1, 0),
    new T.MeshStandardMaterial({ roughness: 1, flatShading: true }),
    false,
  );
  const greens = ['#627e3b', '#7b8e3f', '#537049', '#416747', '#738b53', '#96a64f', '#627737'];
  function tree(x: number, y: number, h: number) {
    const dist = Math.hypot(center.x - x, center.y - y);
    const color = new T.Color(greens[Math.floor(rnd() * greens.length)]!);
    const r = h * (0.19 + 0.13 * rnd());
    wood.add(x, y, h * 0.32, h * 0.018, h * 0.018, h * 0.64, '#68533d');
    contact.add(x, y, -0.031, r * 3.1, r * 2.7, 1, 'white');
    if (dist > 56) {
      far.add(x, y, h * 0.69, r, r, h * 0.35, color, rnd() * 6);
      return;
    }
    const count = dist < 26 ? 94 : 27;
    for (let i = 0; i < count; i++) {
      const a = i * 2.4,
        k = (i + 0.5) / count;
      const radius = r * Math.sqrt(1 - (2 * k - 1) ** 2) * (0.45 + 0.44 * rnd());
      const size = r * (0.68 + rnd() * 0.68);
      leaves.add(
        x + Math.cos(a) * radius,
        y + Math.sin(a) * radius,
        h * (0.45 + k * 0.45),
        size,
        size * (0.8 + 0.35 * rnd()),
        size * 1.16,
        new T.Color('#dee3bd').multiplyScalar(0.39 + k * 0.59 + rnd() * 0.2),
        a,
        rnd() * Math.PI,
      );
    }
    for (let i = 0; i < 11; i++) {
      const a = i * 2.4;
      wood.add(
        x + Math.sin(a) * r * 0.23,
        y - Math.cos(a) * r * 0.23,
        h * (0.41 + 0.022 * i),
        h * 0.007,
        h * 0.007,
        h * 0.35,
        '#594634',
        a,
        0.51,
      );
    }
  }
  return {
    tree,
    finish: (group: T.Group) => {
      wood.finish(group);
      leaves.finish(group);
      far.finish(group);
      contact.finish(group);
    },
  };
}

export function garden(bounds: T.Box3, maps: Maps, terrain: boolean) {
  const center = bounds.getCenter(new T.Vector3()),
    size = bounds.getSize(new T.Vector3());
  const group = new T.Group();
  const base = Math.min(bounds.min.z, 0);
  group.position.z = terrain ? base - 0.25 : Math.max(base, -0.25) - 0.018;
  const radius = Math.max(700, size.length() * 2);
  const ground = new T.PlaneGeometry(radius * 2, radius * 2);
  const uv = ground.getAttribute('uv');
  for (let i = 0; i < uv.count; i++) uv.setXY(i, uv.getX(i) * radius * 0.36, uv.getY(i) * radius * 0.36);
  const lawn = new T.Mesh(
    ground,
    new T.MeshStandardMaterial({ map: maps.grass, color: '#a7c397', roughness: 1 }),
  );
  lawn.position.set(center.x, center.y, -0.06);
  lawn.receiveShadow = true;
  group.add(lawn);
  const garden = new T.Group();
  group.add(garden);
  const lamps = copies(new T.BoxGeometry(), new T.MeshStandardMaterial({ metalness: 0.5, color: '#41413d' }));
  const shine = new T.MeshStandardMaterial({ emissive: '#ffbc71', emissiveIntensity: 0 });
  const bulbs = copies(new T.BoxGeometry(), shine, false);
  const shrubs = copies(new T.PlaneGeometry(), foliage(randomStream(1402)));
  const pools = lampPools(garden);
  const contact = copies(
    new T.PlaneGeometry(),
    new T.MeshBasicMaterial({
      map: radial(),
      color: '#2d311c',
      opacity: 0.68,
      transparent: true,
      depthWrite: false,
    }),
    false,
  );
  const rnd = randomStream(274);
  const left = bounds.min.x - 1.6,
    right = bounds.max.x + 1.6,
    front = bounds.min.y - 2.2;
  const trees = woodland(center);
  const sites: Offset[] = [];
  function pave(x: number, y: number, w: number, d: number) {
    const g = new T.BoxGeometry(w, d, 0.09);
    const uv = g.getAttribute('uv'),
      p = g.getAttribute('position');
    for (let i = 0; i < uv.count; i++) uv.setXY(i, p.getX(i) * 0.45, p.getY(i) * 0.45);
    const m = new T.Mesh(
      g,
      new T.MeshStandardMaterial({
        ...maps.paving,
        normalScale: new T.Vector2(0.36, 0.36),
        roughness: 0.89,
        color: '#efe4d4',
      }),
    );
    m.position.set(x, y, -0.04);
    m.receiveShadow = true;
    garden.add(m);
  }
  // A low apron and entrance path. These are optional presentation props.
  if (!terrain && Math.max(size.x, size.y) < 120) {
    pave(center.x, center.y - 0.3, size.x + 3.2, size.y + 3.8);
    pave(center.x, front - 3.98, 2.4, 8);
    for (const side of [-1, 1]) {
      const x = side < 0 ? left : right;
      for (let i = 0; i < 3; i++) {
        const px = x + side * (2.5 + rnd() * 2.2),
          py = i === 0 ? front - 1 - rnd() * 2 : bounds.max.y + i * 4 + rnd() * 4;
        sites.push({ x: px, y: py });
        trees.tree(px, py, 4.2 + rnd() * 3);
      }
      for (let i = 0; i < Math.min(85, size.x * 2.1); i++) {
        const k = rnd();
        const px = center.x + side * (1.9 + k * (size.x * 0.5 - 0.7)),
          py = front - 0.65 - rnd() * 0.74;
        const r = 0.3 + rnd() * 0.45;
        contact.add(px, py, -0.028, r * 3.6, r * 3, 1, 'white');
        for (let l = 0; l < 10; l++)
          shrubs.add(
            px + 0.3 * (rnd() - 0.5),
            py + 0.33 * (rnd() - 0.5),
            0.05 + 0.28 * rnd(),
            r * 1.72,
            r * 1.66,
            1,
            rnd() > 0.46 ? '#e1e7a3' : '#9ab58b',
            rnd() * 6,
            rnd() * 2.9,
          );
      }
      for (let i = 0; i < 3; i++) {
        const px = center.x + side * 1.48,
          py = front - 0.33 - 3.25 * i;
        pools.add(px, py);
        lamps.add(px, py, 0.34, 0.105, 0.105, 0.74, '#999999');
        bulbs.add(px, py, 0.65, 0.112, 0.112, 0.095, '#ffe5b0');
      }
    }
    for (let x = left; x < right; x += 0.85) contact.add(x, bounds.min.y, 0.009, 2.1, 1.8, 1, 'white');
    for (let y = bounds.min.y; y < bounds.max.y; y += 0.85)
      contact.add(bounds.max.x, y, 0.009, 1.7, 2.1, 1, 'white');
    contact.finish(garden);
    trees.finish(garden);
    shrubs.finish(garden);
    lamps.finish(garden);
    bulbs.finish(garden);
  }
  // Distant irregular treeline closes the horizon without inventing city blocks.
  const belt = woodland(center);
  for (let i = 0; i < 240; i++) {
    const a = 2.4 * i,
      r = Math.max(245, size.length() * 1.45) + rnd() * 72;
    belt.tree(center.x + Math.sin(a) * r, center.y + Math.cos(a) * r, 8 + rnd() * 17);
  }
  belt.finish(group);
  return {
    group,
    props: garden,
    paved: (active: boolean) => {
      lawn.material.map = active ? maps.paving.map : maps.grass;
      lawn.material.color.set(active ? '#efe4d4' : '#a7c397');
    },
    sites,
    lighting: (level: number) => {
      shine.emissiveIntensity = level * 3;
      pools.lighting(level);
    },
  };
}
