import * as T from 'three';

// Thin twigs, pairs of leaves and irregular gaps form a single alpha-tested card.
// Instance it at many different angles so an orbit and the sun see the same canopy.
export function foliage(rnd: () => number) {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 256;
  const ctx = canvas.getContext('2d')!;
  function frond(x: number, y: number, a: number, length: number) {
    const vx = Math.cos(a) * length,
      vy = Math.sin(a) * length;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + vx, y + vy);
    ctx.strokeStyle = '#49371c';
    ctx.lineWidth = 1.6;
    ctx.stroke();
    for (let i = 0; i < 13; i++) {
      const t = (i + 1) / 13;
      const theta = a + (0.6 + 0.65 * rnd()) * (i % 2 ? 1 : -1);
      const r = 6 + rnd() * 7;
      ctx.fillStyle = 'hsl(' + (65 + 24 * rnd()) + ' 39% ' + (25 + 32 * rnd()) + '%)';
      ctx.beginPath();
      ctx.ellipse(
        x + t * vx + Math.cos(theta) * r,
        y + t * vy + Math.sin(theta) * r,
        r,
        r * (0.31 + 0.3 * rnd()),
        theta,
        0,
        Math.PI * 2,
      );
      ctx.fill();
    }
  }
  for (let i = 0; i < 22; i++) {
    const a = 2.4 * i,
      r = 12 + rnd() * 48;
    const x = 128 + r * Math.cos(a),
      y = 128 + r * Math.sin(a);
    frond(x, y, a, 87 - r * 0.6);
    frond(x, y, a - 0.87, 48);
    frond(x, y, a + 0.83, 41);
  }
  const map = new T.CanvasTexture(canvas);
  map.colorSpace = T.SRGBColorSpace;
  return new T.MeshStandardMaterial({ map, side: T.DoubleSide, alphaTest: 0.47, roughness: 0.98 });
}

export function radial() {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 128;
  const ctx = canvas.getContext('2d')!;
  const gradient = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
  gradient.addColorStop(0, '#fff');
  gradient.addColorStop(0.24, '#ffffffaa');
  gradient.addColorStop(0.62, '#ffffff25');
  gradient.addColorStop(1, '#ffffff00');
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 128, 128);
  return new T.CanvasTexture(canvas);
}

export function lampPools(group: T.Group) {
  const map = radial();
  const glow = new T.SpriteMaterial({
    map,
    transparent: true,
    color: '#ffbe5e',
    depthWrite: false,
    blending: T.AdditiveBlending,
  });
  const pool = new T.MeshBasicMaterial({
    map,
    transparent: true,
    depthWrite: false,
    color: '#ffa23d',
    blending: T.AdditiveBlending,
  });
  function add(x: number, y: number) {
    const bulb = new T.Sprite(glow);
    bulb.scale.setScalar(1.13);
    bulb.position.set(x, y, 0.66);
    const surface = new T.Mesh(new T.PlaneGeometry(3.1, 3.1), pool);
    surface.position.set(x, y, 0.021);
    group.add(bulb, surface);
  }
  return {
    add,
    lighting: (level: number) => {
      glow.opacity = level * 0.93;
      pool.opacity = level * 0.64;
    },
  };
}
