import * as T from 'three';
export const path = '/presentation/';

// Babylon .env packs six RGBD WebP images per mip. Only the base level
// is needed. Three prefilters the radiance for its own roughness model.
export async function panorama(name: string, signal: AbortSignal) {
  const response = await fetch(path + name + '.env', { signal });
  if (!response.ok) throw Error('Sky image unavailable');
  const bytes = new Uint8Array(await response.arrayBuffer());
  const end = bytes.indexOf(0, 8);
  const header = JSON.parse(new TextDecoder().decode(bytes.subarray(8, end)));
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = header.width;
  const context = canvas.getContext('2d', { willReadFrequently: true })!;
  const faces: T.DataTexture[] = [];
  const linear = Float32Array.from({ length: 256 }, (_, i) => (i / 255) ** 2.2);
  for (const { position, length } of header.specular.mipmaps.slice(0, 6)) {
    signal.throwIfAborted();
    const start = end + 1 + position;
    const face = await createImageBitmap(
      new Blob([bytes.subarray(start, start + length)], { type: header.imageType }),
    );
    context.clearRect(0, 0, canvas.width, canvas.height);
    context.save();
    context.translate(0, canvas.height);
    context.scale(1, -1);
    context.drawImage(face, 0, 0);
    context.restore();
    face.close();
    const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data;
    const hdr = new Uint16Array(pixels.length);
    for (let i = 0; i < pixels.length; i += 4) {
      const gain = 255 / Math.max(1, pixels[i + 3]!);
      for (let j = 0; j < 3; j++) hdr[i + j] = T.DataUtils.toHalfFloat(linear[pixels[i + j]!]! * gain);
      hdr[i + 3] = 0x3c00;
    }
    faces.push(new T.DataTexture(hdr, canvas.width, canvas.height, T.RGBAFormat, T.HalfFloatType));
  }
  const sky = new T.CubeTexture(faces);
  sky.type = T.HalfFloatType;
  sky.colorSpace = T.LinearSRGBColorSpace;
  sky.needsUpdate = true;
  return sky;
}

export function textures(manager: T.LoadingManager) {
  const loader = new T.TextureLoader(manager);
  const load = (name: string, normal = false) => {
    const map = loader.load(path + name + (normal ? '-n' : '') + '.jpg');
    if (!normal) map.colorSpace = T.SRGBColorSpace;
    map.wrapS = map.wrapT = T.RepeatWrapping;
    map.anisotropy = 4;
    return map;
  };
  const pair = (name: string) => ({ map: load(name), normalMap: load(name, true) });
  const grass = load('grass_ground');
  return {
    grass,
    paving: pair('concrete_pavement_02'),
    brick: pair('brick_wall_11'),
    cladding: pair('exterior_wall_cladding_03'),
  };
}

export type Maps = ReturnType<typeof textures>;
export function release(root: T.Object3D, disposeMaps = false) {
  const materials = new Set<T.Material>();
  root.traverse(obj => {
    if (obj instanceof T.Mesh || obj instanceof T.Line || obj instanceof T.Sprite) {
      if (!(obj instanceof T.Sprite)) obj.geometry.dispose();
      if (obj instanceof T.InstancedMesh) obj.dispose();
      for (const m of Array.isArray(obj.material) ? obj.material : [obj.material]) materials.add(m);
    }
    if (obj instanceof T.DirectionalLight) obj.shadow.dispose();
  });
  for (const m of materials) {
    if (disposeMaps) for (const v of Object.values(m)) if (v instanceof T.Texture) v.dispose();
    m.dispose();
  }
  root.clear();
}
