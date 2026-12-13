import { t as tx } from '../i18n';
import { storeyContext, toLocal } from './storey';
import { domainLabel, domains, words } from '../coordination';
import type { BimboTool } from '../sdk';
import { el, sdk, vertexHistory, type Point3 } from './helpers';

// Nominal sketch dimensions in mm. A second dimension defaults to a rectangle.
const kinds: Record<string, { usage: string; width: number; height?: number }> = {
  duct: { usage: 'duct', width: 400, height: 200 },
  pipe: { usage: 'pipe', width: 50 },
  conduit: { usage: 'conduit', width: 25 },
  cableTray: { usage: 'cableTray', width: 300, height: 60 },
  cable: { usage: 'other', width: 12 },
  wire: { usage: 'other', width: 3 },
  busbar: { usage: 'other', width: 100, height: 30 },
};

enum Alias {
  Material = '$material',
  Profile = '$profile',
  System = '$system',
}

interface BatchItem {
  as?: Alias;
  intent: Record<string, unknown>;
}

const neutral = {
  type: 'createMaterial',
  name: 'MEP schematic',
  category: 'other',
  color: '#AAB5C0',
  opacity: 1,
};

async function loadRouteData(storeyId: string, revision: number) {
  const { frames, elevation, owner, floor, items } = await storeyContext(storeyId, revision, [
    'ProfileType',
    'MepSystem',
    'Material',
  ]);
  return {
    frames,
    elevation,
    owner,
    floor,
    material: items.find(
      e =>
        e.type === 'Material' &&
        e.name === neutral.name &&
        e.color === neutral.color &&
        e.category === neutral.category &&
        e.opacity === neutral.opacity,
    ),
    profiles: items.filter(e => e.type === 'ProfileType'),
    systems: items.filter(e => e.type === 'MepSystem' && e.parent && frames.has(e.parent)),
  };
}

function select(title: string, width: number) {
  const input = el('select', 'tool-opt-select');
  input.title = title;
  input.setAttribute('aria-label', title);
  input.style.maxWidth = width + 'px';
  return input;
}

function dimension(title: string) {
  const label = el('label', 'tool-opt-label', title);
  const input = el('input', 'tool-opt-input');
  input.type = 'number';
  input.step = 'any';
  input.min = '0';
  label.append(input);
  return { label, input };
}

export function createRouteTool(): BimboTool {
  const system = select(tx('System'), 162);
  const kind = select(tx('Segment kind'), 98);
  const profile = select(tx('Profile'), 154);
  const name = el('input', 'tool-opt-input');
  name.title = tx('New system name');
  name.placeholder = tx('System name');
  name.setAttribute('aria-label', name.title);
  name.maxLength = 256;
  name.style.width = '122px';
  const profileName = el('input', 'tool-opt-input');
  profileName.title = tx('New profile name · uses a neutral schematic material');
  profileName.placeholder = tx('Profile name');
  profileName.setAttribute('aria-label', tx('New profile name'));
  profileName.maxLength = 256;
  profileName.style.width = '144px';
  const width = dimension(tx('W (mm)'));
  const depth = dimension(tx('H (mm)'));
  depth.input.setAttribute('aria-label', tx('Profile height (mm)'));
  const { label, input: height } = dimension(tx('Height (m)'));
  height.removeAttribute('min');
  height.title = tx('Next point height above the active storey in metres');
  height.setAttribute('aria-label', tx('Next point height above storey (m)'));
  const finish = el('button', 'btn', tx('Finish'));
  finish.title = tx('Save route (Enter)');
  finish.setAttribute('aria-keyshortcuts', 'Enter');
  // The SDK ignores global shortcuts while an input or select has focus.
  const inputs = [system, name, kind, profile, profileName, width.input, depth.input, height];
  for (const control of inputs) {
    control.onkeydown = e => {
      if (e.key === 'Escape') {
        e.preventDefault();
        sdk().setActiveTool('select');
      } else if (e.key === 'Enter' && control.tagName === 'INPUT') {
        e.preventDefault();
        control.blur();
      }
    };
  }
  let session = 0;
  let removePoint: (redo?: boolean) => void = () => {};

  async function activate() {
    const token = ++session;
    const bimbo = sdk();
    const doc = bimbo.docId();
    const revision = bimbo.revision();
    const storey = bimbo.getActiveStorey();
    const controls = [...inputs, finish];
    for (const control of [system, kind, profile]) control.replaceChildren();
    profileName.hidden = width.label.hidden = depth.label.hidden = true;
    name.value = '';
    height.value = '';
    controls.forEach(c => {
      c.disabled = true;
    });
    finish.onclick = null;
    removePoint = () => {};
    if (!doc || !storey) {
      bimbo.showStatus(tx('Create a storey before routing'));
      return;
    }
    const current = () => {
      if (token !== session) return false;
      if (doc === bimbo.docId() && revision === bimbo.revision() && storey.id === bimbo.getActiveStorey()?.id)
        return true;
      bimbo.setActiveTool('select');
      bimbo.showStatus(tx('Model or storey changed · Route cancelled · Press R to restart'));
      return false;
    };

    const data = await loadRouteData(storey.id, revision);
    if (!current()) return;
    const { frames, elevation, owner, floor, profiles, systems } = data;
    const matches = (key: string) =>
      profiles.filter(
        p => p.usage === kinds[key]?.usage || (kinds[key]?.usage === 'other' && p.usage === 'conduit'),
      );
    controls.forEach(c => {
      c.disabled = false;
    });
    const existing = el('optgroup');
    existing.label = tx('Existing systems');
    for (const s of systems) {
      existing.append(new Option(s.name + ' · ' + domainLabel(String(s.domain)), s.id));
    }
    const create = el('optgroup');
    create.label = tx('New system');
    for (const [key, [, text]] of Object.entries(domains)) {
      create.append(new Option('+ ' + text, '$' + key));
    }
    system.replaceChildren(existing, create);
    const selected = systems.find(s => s.id === bimbo.getSelection());
    system.value =
      selected?.id ??
      (matches('duct').length
        ? '$hvacSupply'
        : matches('pipe').length
          ? '$coldWater'
          : matches('conduit').length
            ? '$power'
            : '$hvacSupply');
    kind.replaceChildren(...Object.keys(kinds).map(key => new Option(words(key), key)));
    height.value = String(Number(Math.min(2.7, Number(floor.height) * 0.8).toFixed(3)));

    const draft = vertexHistory();
    const { points } = draft;
    let color = '';
    let pick = 0;
    const preview = (hover?: Point3) => {
      const last = points.at(-1);
      const lines = points.length > 1 ? [{ points, color }] : [];
      bimbo.setPreviewLines(
        last && hover ? [...lines, { start: last, end: hover, color, dashed: true }] : lines,
      );
    };
    const status = () => {
      const validSize = (input: HTMLInputElement) =>
        Number.isFinite(input.valueAsNumber) && input.valueAsNumber > 0;
      const invalidProfile =
        !profileName.hidden &&
        (!profileName.value.trim() ||
          !validSize(width.input) ||
          (!depth.label.hidden && !validSize(depth.input)));
      finish.disabled =
        points.length < 2 ||
        !Number.isFinite(elevation + height.valueAsNumber) ||
        (!name.hidden && !name.value.trim()) ||
        invalidProfile;
      if (!name.hidden && !name.value.trim()) {
        bimbo.showStatus(tx('Name the new system'));
        return;
      }
      if (invalidProfile) {
        bimbo.showStatus(tx('Enter a profile name and positive dimensions in millimetres'));
        return;
      }
      const action =
        [tx('Choose a starting point'), tx('Choose the next point')][points.length] ??
        points.length + tx(' points · Enter to finish');
      bimbo.showStatus(floor.name + ' · ' + action + tx(' · Connect ends after saving'));
    };
    const nextPoint = async () => {
      if (!current()) return;
      const id = ++pick;
      bimbo.cancelPick();
      preview();
      status();
      const z = elevation + height.valueAsNumber;
      if (!Number.isFinite(z)) {
        bimbo.showStatus(tx('Enter the next point height in metres'));
        return;
      }
      const point = await bimbo.pickPoint(z, preview, points);
      if (id !== pick || !point || !current()) return;
      const last = points.at(-1);
      if (!last || Math.hypot(point[0] - last[0], point[1] - last[1], point[2] - last[2]) > 1e-4) {
        draft.push(point);
      }
      void nextPoint();
    };
    let customName = false;
    const resize = () => {
      if (!customName) {
        const size = depth.label.hidden
          ? 'Ø' + width.input.value
          : width.input.value + ' × ' + depth.input.value;
        profileName.value = words(kind.value) + ' ' + size + tx(' mm');
      }
      status();
    };
    const updateShape = () => {
      const createProfile = profile.value.startsWith('$');
      const rectangle = profile.value === '$rect';
      profileName.hidden = width.label.hidden = !createProfile;
      depth.label.hidden = !rectangle;
      width.label.replaceChildren(rectangle ? tx('W (mm)') : 'Ø (mm)', width.input);
      width.input.setAttribute('aria-label', rectangle ? tx('Profile width (mm)') : tx('Profile diameter (mm)'));
      customName = false;
      resize();
    };
    const updateProfiles = () => {
      const defaults = kinds[kind.value]!;
      width.input.value = String(defaults.width);
      depth.input.value = String(defaults.height ?? defaults.width);
      const shapes = [new Option(tx('+ Round'), '$circle'), new Option(tx('+ Rectangular'), '$rect')];
      profile.replaceChildren(
        ...matches(kind.value).map(p => new Option(p.name, p.id)),
        ...(defaults.height ? shapes.reverse() : shapes),
      );
      updateShape();
    };
    const updateSystem = () => {
      const target = systems.find(s => s.id === system.value);
      const domain = target ? String(target.domain) : system.value.slice(1);
      const [, text, tint] = domains[domain]!;
      color = target ? String(target.color) : tint;
      name.hidden = Boolean(target);
      name.value = target?.name ?? text;
      const preferred =
        domain.startsWith('hvac')
          ? 'duct'
          : ['power', 'earthing', 'lighting', 'data', 'lowVoltage', 'fireAlarm'].includes(domain)
            ? 'conduit'
            : 'pipe';
      kind.value = preferred;
      updateProfiles();
      preview();
      status();
    };
    system.onchange = updateSystem;
    kind.onchange = updateProfiles;
    profile.onchange = updateShape;
    profileName.oninput = () => {
      customName = true;
      status();
    };
    width.input.oninput = depth.input.oninput = resize;
    name.oninput = status;
    height.oninput = nextPoint;
    removePoint = (redo = false) => {
      if (!height.disabled) {
        draft.step(redo);
        void nextPoint();
      }
    };
    finish.onclick = async () => {
      if (finish.disabled || !current()) return;
      const target = systems.find(s => s.id === system.value);
      const frame = frames.get(target?.parent ?? owner.id)!;
      const items: BatchItem[] = [];
      let typeId = profile.value;
      if (!profileName.hidden) {
        if (!data.material) items.push({ as: Alias.Material, intent: neutral });
        const w = width.input.valueAsNumber / 1000;
        items.push({
          as: Alias.Profile,
          intent: {
            type: 'createProfileType',
            name: profileName.value.trim(),
            materialId: data.material?.id ?? Alias.Material,
            usage: kinds[kind.value]!.usage,
            profile:
              profile.value === '$rect'
                ? { kind: 'rect', width: w, height: depth.input.valueAsNumber / 1000 }
                : { kind: 'circle', radius: w / 2 },
          },
        });
        typeId = Alias.Profile;
      }
      if (!target)
        items.push({
          as: Alias.System,
          intent: {
            type: 'createMepSystem',
            name: name.value.trim(),
            parentId: owner.id,
            domain: system.value.slice(1),
            color,
          },
        });
      const route = {
        type: 'routeMepPolyline',
        systemId: target?.id ?? Alias.System,
        storeyId: floor.id,
        kind: kind.value,
        typeId,
        points: points.map(p => toLocal(p, frame)),
      };
      const intent = items.length ? { type: 'batch', items: [...items, { intent: route }] } : route;
      ++pick;
      bimbo.cancelPick();
      controls.forEach(c => {
        c.disabled = true;
      });
      bimbo.showStatus(tx('Saving route…'));
      try {
        await bimbo.commit(intent);
        if (token !== session) return;
        bimbo.setActiveTool('select');
        bimbo.showStatus(tx('Route saved · Select an open end to connect equipment or add a cap'));
      } catch (error) {
        if (!current()) return;
        controls.forEach(c => {
          c.disabled = false;
        });
        void nextPoint();
        bimbo.showStatus(error instanceof Error ? error.message : String(error));
      }
    };
    updateSystem();
    void nextPoint();
  }

  return {
    id: 'route',
    label: tx('Route'),
    hotkey: 'R',
    hint: tx('Click points to draw a route · Backspace removes the last point · Enter saves · Esc cancels'),
    renderOptions: container =>
      container.append(system, name, kind, profile, width.label, depth.label, profileName, label, finish),
    onActivate: activate,
    onDeactivate: () => {
      ++session;
    },
    historyStep: redo => {
      removePoint(redo);
      return true;
    },
    onKeyDown: e => {
      if (e.key === 'Enter' || e.key === 'Backspace') {
        e.preventDefault();
        if (e.key === 'Backspace') removePoint();
        else if (!e.repeat) finish.click();
      }
    },
  };
}
