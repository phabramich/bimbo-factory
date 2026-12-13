import { t as tx } from '../i18n';
import * as T from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import type { EntityRecord, RenderPlan } from '../api';
import { panorama, release, textures } from './assets';
import { building } from './model';
import { district } from './district';
import { garden } from './garden';
import type { Feature } from './site';

export enum Light {
  Day = 'Day',
  Sunset = 'Sunset',
  Dusk = 'Dusk',
}
export enum Shot {
  Perspective = 'Perspective',
  Street = 'Street',
  Aerial = 'Aerial',
  District = 'District',
}
const palettes = {
  [Light.Day]: {
    sky: 'evening_road_01',
    skyGain: 0.78,
    env: 0.42,
    sun: '#fff1d2',
    power: 2.65,
    ambient: 1.06,
    altitude: 0.94,
    fog: '#dbebf3',
    haze: 0.005,
    glow: 0,
    exposure: 1.14,
  },
  [Light.Sunset]: {
    sky: 'belfast_sunset',
    skyGain: 0.78,
    env: 0.32,
    sun: '#ffb266',
    power: 3.45,
    ambient: 0.62,
    altitude: 0.34,
    fog: '#f5d6b3',
    haze: 0.006,
    glow: 0.26,
    exposure: 1.2,
  },
  [Light.Dusk]: {
    sky: 'belfast_sunset',
    skyGain: 0.09,
    env: 0.12,
    sun: '#a5baff',
    power: 0.57,
    ambient: 0.44,
    altitude: 0.55,
    fog: '#607495',
    haze: 0.007,
    glow: 1,
    exposure: 0.94,
  },
};

export function studio(
  host: HTMLElement,
  plan: RenderPlan,
  materials: EntityRecord[],
  signal: AbortSignal,
  notice: (msg: string) => void,
  fittings: ReadonlySet<string>,
) {
  const scene = new T.Scene();
  const camera = new T.PerspectiveCamera(42, 1, 0.08, 4000);
  camera.up.set(0, 0, 1);
  let dirty = true;
  const manager = new T.LoadingManager();
  manager.onLoad = () => {
    dirty = true;
  };
  const maps = textures(manager);
  const model = building(plan, materials, maps, fittings);
  const renderer = new T.WebGLRenderer({ antialias: true, powerPreference: 'high-performance' });
  renderer.setPixelRatio(Math.min(1.7, devicePixelRatio));
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFSoftShadowMap;
  renderer.shadowMap.autoUpdate = false;
  host.append(renderer.domElement);
  const controls = new OrbitControls(camera, renderer.domElement);
  controls.zoomToCursor = true;
  controls.enableDamping = true;
  controls.dampingFactor = 0.1;
  const defaultMaxPolar = Math.PI * 0.512;
  controls.maxPolarAngle = defaultMaxPolar;
  controls.maxDistance = 950;
  controls.minDistance = 0.5;
  controls.autoRotateSpeed = 0.65;
  const center = model.bounds.getCenter(new T.Vector3()),
    size = model.bounds.getSize(new T.Vector3());
  const span = Math.max(2, size.length());
  const narrow = size.y > size.x * 2 && size.z > size.x * 1.5;
  const site = garden(model.bounds, maps, model.terrain);
  const sun = new T.DirectionalLight();
  const ambient = new T.HemisphereLight('#d2e6ff', '#f5d7b6', 1);
  ambient.position.set(0, 0, 1);
  const interior = new T.PointLight('#ffad63', 0, span * 0.7, 1.65);
  interior.position.copy(center);
  interior.position.z += size.z * 0.26;
  const localExtent = Math.max(14, span * 0.95);
  let extent = localExtent;
  sun.target.position.copy(center);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  sun.shadow.bias = -0.00016;
  sun.shadow.normalBias = 0.018;
  Object.assign(sun.shadow.camera, {
    top: extent,
    right: extent,
    bottom: -extent,
    left: -extent,
    near: 0.1,
    far: extent * 6,
  });
  sun.shadow.camera.updateProjectionMatrix();
  scene.add(site.group, model.root, ambient, sun, sun.target, interior);
  scene.environmentRotation.x = scene.backgroundRotation.x = Math.PI / 2;
  scene.backgroundBlurriness = 0.035;
  let city: ReturnType<typeof district> | undefined;
  const skies = new Map<string, Promise<T.CubeTexture>>();
  let light = Light.Day,
    angle = -57,
    exposure = 1,
    selected: Shot | undefined;
  const redraw = () => {
    renderer.shadowMap.needsUpdate = true;
    dirty = true;
  };
  const aim = () => {
    const a = (angle * Math.PI) / 180,
      h = palettes[light].altitude;
    sun.position
      .set(Math.sin(a) * Math.cos(h), -Math.cos(a) * Math.cos(h), Math.sin(h))
      .multiplyScalar(3 * extent)
      .add(center);
    redraw();
  };
  const lighting = (value: Light) => {
    light = value;
    const p = palettes[value];
    renderer.toneMappingExposure = p.exposure * exposure;
    sun.color.set(p.sun);
    sun.intensity = p.power;
    ambient.intensity = p.ambient;
    ambient.color.set(value === Light.Dusk ? '#92b9ff' : '#dceaff');
    scene.fog = new T.FogExp2(p.fog, p.haze * Math.min(1, 35 / span) * 0.46);
    scene.background = new T.Color(p.fog);
    scene.backgroundIntensity = p.skyGain;
    scene.environmentIntensity = p.env;
    model.windows(p.glow * 0.78);
    site.lighting(p.glow);
    city?.lighting(p.glow);
    interior.intensity = p.glow * span * 0.8;
    aim();
    if (!skies.has(p.sky)) skies.set(p.sky, panorama(p.sky, signal));
    void skies
      .get(p.sky)!
      .then(sky => {
        if (signal.aborted || value !== light) return;
        scene.environment = scene.background = sky;
        dirty = true;
      })
      .catch(() => {
        if (!signal.aborted) notice(tx('Sky unavailable · using ambient light'));
      });
  };
  function shot(view: Shot) {
    selected = view;
    const radius = view === Shot.District ? Math.max(145, localExtent) : localExtent;
    if (radius !== extent) {
      extent = radius;
      Object.assign(sun.shadow.camera, {
        top: extent,
        right: extent,
        bottom: -extent,
        left: -extent,
        far: extent * 6,
      });
      sun.shadow.camera.updateProjectionMatrix();
      sun.shadow.normalBias = extent * 0.00095;
      aim();
    }
    controls.enableDamping = false;
    controls.update();
    controls.enableDamping = true;
    const street = view === Shot.Street,
      aerial = view === Shot.Aerial,
      wide = view === Shot.District;
    const elevation = street ? 0 : aerial ? 1.13 : wide ? 0.86 : 0.47;
    const yaw = street ? 0.27 : 0.62;
    const back = new T.Vector3(
      Math.sin(yaw) * Math.cos(elevation),
      -Math.cos(yaw) * Math.cos(elevation),
      Math.sin(elevation),
    );
    const right = new T.Vector3(-back.y, back.x, 0).normalize(),
      up = back.clone().cross(right);
    controls.target.copy(center);
    camera.fov = street ? 53 : wide ? 46 : 39;
    const slope = Math.tan((camera.fov * Math.PI) / 360);
    let distance = 2;
    for (const x of [-0.5, 0.5])
      for (const y of [-0.5, 0.5])
        for (const z of [-0.5, 0.5]) {
          const delta = new T.Vector3(size.x * x, size.y * y, size.z * z);
          distance = Math.max(
            distance,
            delta.dot(back) +
              Math.max(Math.abs(delta.dot(right)) / (camera.aspect * 0.79), Math.abs(delta.dot(up)) / 0.67) /
                slope,
          );
        }
    if (wide) distance = Math.max(155, distance * 2.35);
    controls.maxDistance = Math.max(950, distance * 1.6);
    camera.far = Math.max(4000, distance * 3);
    camera.position.copy(center).addScaledVector(back, distance);
    if (street) camera.position.z = site.group.position.z + 1.68;
    controls.maxPolarAngle = defaultMaxPolar;
    // Fitting the full depth of a tall, narrow building can put the eye
    // inside the opposite block. Frame the front at pedestrian height instead.
    if (street && narrow) {
      const setback = Math.max(3, size.z * 0.58, (size.x * 0.84) / camera.aspect);
      const eye = camera.position.z;
      const lower = Math.atan2(site.group.position.z - eye, setback);
      const upper = Math.atan2(model.bounds.max.z - eye, setback);
      const tilt = (upper + lower) / 2;
      const horizontal = 2 * Math.atan2(size.x * 0.68, setback * camera.aspect);
      camera.fov = T.MathUtils.radToDeg(Math.max((upper - lower) / 0.75, horizontal));
      controls.target.set(center.x, model.bounds.min.y, eye + setback * Math.tan(tilt));
      camera.position.set(center.x + setback * 0.085, model.bounds.min.y - setback, eye);
      controls.maxPolarAngle = Math.PI / 2 + tilt + 0.06;
    }
    camera.updateProjectionMatrix();
    controls.update();
    dirty = true;
  }
  controls.addEventListener('change', () => {
    dirty = true;
  });
  controls.addEventListener('start', () => {
    selected = undefined;
  });
  function resize() {
    const w = Math.max(host.clientWidth, 1),
      h = Math.max(host.clientHeight, 1);
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    if (selected) shot(selected);
    dirty = true;
  }
  const observer = new ResizeObserver(resize);
  observer.observe(host);
  resize();
  void model.loadInstances(signal).then(missing => {
    if (signal.aborted) return;
    if (missing) notice(missing + ' model assets unavailable');
    redraw();
  });
  const floor = site.group.position.z + 0.15;
  renderer.setAnimationLoop(() => {
    controls.update();
    if (camera.position.z < floor) {
      camera.position.z = floor;
      dirty = true;
    }
    if (!dirty) return;
    dirty = false;
    renderer.render(scene, camera);
  });
  signal.addEventListener(
    'abort',
    () => {
      renderer.setAnimationLoop(null);
      observer.disconnect();
      controls.dispose();
      for (const promise of skies.values()) void promise.then(t => t.dispose()).catch(() => {});
      release(scene, true);
      for (const t of [
        maps.grass,
        maps.paving.map,
        maps.paving.normalMap,
        maps.cladding.map,
        maps.cladding.normalMap,
        maps.brick.map,
        maps.brick.normalMap,
      ])
        t.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
      renderer.domElement.remove();
    },
    { once: true },
  );
  return {
    center,
    model,
    site,
    redraw,
    shot,
    lighting,
    sun: (value: number) => {
      angle = value;
      aim();
    },
    exposure: (value: number) => {
      exposure = value;
      renderer.toneMappingExposure = palettes[light].exposure * value;
      dirty = true;
    },
    orbit: (active: boolean) => {
      controls.autoRotate = active;
      if (active) selected = undefined;
    },
    replace: (features: Feature[]) => {
      const next = features.length
        ? district(features, model.bounds, [...site.sites], narrow ? 0 : 1.7)
        : undefined;
      if (city) {
        site.group.remove(city.group);
        release(city.group, true);
      }
      city = next;
      site.paved(narrow && !!next && !model.terrain);
      if (next) {
        site.group.add(next.group);
        next.lighting(palettes[light].glow);
      }
      redraw();
      return next;
    },
  };
}
