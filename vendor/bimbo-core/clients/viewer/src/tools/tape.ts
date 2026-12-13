import type { BimboTool } from '../sdk';
import { Axis } from '../snapping';
import { t as tx } from '../i18n';
import { el, sdk, type Point3 } from './helpers';
import { storeyContext } from './storey';

function formatMeasure(a: Point3, b: Point3): string {
  const dx = b[0] - a[0],
    dy = b[1] - a[1],
    dz = b[2] - a[2];
  const delta = (n: number) => (Math.abs(n) < 0.0005 ? 0 : n).toFixed(3);
  return (
    Math.hypot(dx, dy, dz).toFixed(3) +
    ' ' +
    tx('m') +
    ' · ΔX ' +
    delta(dx) +
    ' · ΔY ' +
    delta(dy) +
    ' · ΔZ ' +
    delta(dz)
  );
}

export function createTapeTool(): BimboTool {
  let session = 0;
  let axis: Axis | undefined;
  const planes = el('div', 'work-planes');
  const label = el('label', 'tool-opt-label');
  const input = el('input', 'tool-opt-input');
  input.type = 'number';
  input.step = 'any';
  input.value = '0';
  input.setAttribute('aria-label', tx('Plane coordinate (m)'));
  input.oninput = () => void run();
  const options = [undefined, Axis.Z, Axis.Y, Axis.X];
  options.forEach((value, i) => {
    const choice = el('button', 'plane-choice', [tx('3D surfaces'), 'XY', 'XZ', 'YZ'][i]);
    choice.onclick = async () => {
      axis = value;
      const token = ++session;
      const b = sdk(),
        floor = b.getActiveStorey();
      b.cancelPick();
      input.value = '0';
      if (axis === Axis.Z && floor) {
        try {
          const context = await storeyContext(floor.id, b.revision(), []);
          if (token !== session) return;
          input.value = String(context.elevation);
        } catch (e) {
          if (token !== session) return;
          b.showStatus(String(e));
        }
      }
      void run();
    };
    planes.append(choice);
  });

  async function run() {
    const b = sdk(),
      token = ++session;
    b.cancelPick();
    b.measure();
    Array.from(planes.children).forEach((btn, i) =>
      btn.setAttribute('aria-pressed', String(options[i] === axis)),
    );
    label.hidden = axis === undefined;
    if (!label.contains(input)) label.append(el('span'), input);
    label.firstChild!.textContent = axis === undefined ? '' : Axis[axis] + ' (' + tx('m') + ')';
    const work = axis === undefined ? undefined : { axis, position: input.valueAsNumber };
    if (work && !Number.isFinite(work.position)) return b.showStatus(tx('Enter a coordinate'));
    let prompt = tx('Choose the first point to measure');
    while (token === session) {
      b.showStatus(prompt);
      const start = await b.pickPoint(work);
      if (!start || token !== session) return;
      b.measure(start, start);
      b.showStatus(tx('Choose the second point'));
      const end = await b.pickPoint(
        work,
        (hover) => {
          b.measure(start, hover);
          b.showStatus(formatMeasure(start, hover));
        },
        [start],
      );
      if (!end || token !== session) return;
      b.measure(start, end, true);
      prompt = formatMeasure(start, end) + ' · ' + tx('Click to measure again');
    }
  }
  return {
    id: 'tape',
    label: tx('Tape'),
    hotkey: 'T',
    hint: tx('Pick two points to measure 3D distance and offsets in metres. Measurements are temporary.'),
    onActivate: () => {
      axis = undefined;
      void run();
    },
    onDeactivate: () => {
      ++session;
    },
    renderOptions: (host) => host.append(planes, label),
  };
}
