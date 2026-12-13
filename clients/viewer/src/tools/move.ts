import type { EntityRecord } from '../api';
import { Axis } from '../snapping';
import { t as tx } from '../i18n';
import type { BimboTool } from '../sdk';
import { storeyContext, toLocal } from './storey';
import { el, sdk, previewBoxes, type Point3 } from './helpers';

const movable = new Set([
  'Wall',
  'CurtainWall',
  'Column',
  'Member',
  'Slab',
  'Space',
  'Roof',
  'Stair',
  'Ramp',
  'Shaft',
  'Footing',
  'Mass',
  'MepNode',
  'Section',
  'Building',
]);

export function canMove(entity: EntityRecord) {
  if (entity.type === 'FamilyInstance') return (entity.placement as { mode?: string })?.mode === 'free';
  if (entity.type === 'Railing') return (entity.source as { mode?: string })?.mode === 'path';
  return movable.has(entity.type);
}

function displacement([dx, dy, dz]: Point3): string {
  const distance = Math.hypot(dx, dy, dz);
  return `${distance.toFixed(2)} ${tx('m')} · ΔX ${dx.toFixed(2)} · ΔY ${dy.toFixed(2)} · ΔZ ${dz.toFixed(2)}`;
}

export function createMoveTool(): BimboTool {
  let session = 0;
  let stretchConnected = true;
  const planes = el('div', 'work-planes');
  let axis: Axis | undefined = Axis.Z;
  const options = [Axis.Z, Axis.Y, Axis.X, undefined];
  options.forEach((value, i) => {
    const btn = el('button', 'plane-choice', ['XY', 'XZ', 'YZ', tx('3D surfaces')][i]);
    btn.setAttribute('aria-pressed', String(value === axis));
    btn.onclick = () => {
      axis = value;
      for (const item of planes.children) item.setAttribute('aria-pressed', String(item === btn));
    };
    planes.append(btn);
  });

  const runLoop = async (token: number, selectionId?: string) => {
    const bimbo = sdk();
    let prompt = tx('Select an element to move');
    while (token === session) {
      bimbo.showStatus(prompt);
      prompt = tx('Select an element to move');
      const entityId = selectionId ?? (await bimbo.pickEntity());
      selectionId = undefined;
      if (token !== session || !entityId) return;

      const revision = bimbo.revision();
      const insp = await bimbo.inspect(entityId);
      if (token !== session) return;
      const floor = insp.parent?.type === 'Storey' ? insp.parent.id : bimbo.getActiveStorey()?.id;
      const context = floor ? await storeyContext(floor, revision, []) : null;
      if (token !== session) return;
      const frame =
        context?.frames.get(insp.parent?.type === 'Storey' ? context.owner.id : (insp.entity.parent ?? '')) ??
        [];
      await bimbo.select(entityId);
      if (token !== session) return;
      bimbo.showStatus(tx('Choose a reference point for the move'));
      const basePt = await bimbo.pickPoint();
      if (token !== session || !basePt) continue;

      bimbo.showStatus(tx('Click where the reference point should go'));
      planes.inert = true;
      const preview = (hover: Point3) => {
        if (token !== session) return;
        const dx = hover[0] - basePt[0];
        const dy = hover[1] - basePt[1];
        const dz = hover[2] - basePt[2];
        if (insp.aabb) {
          const { min, max } = insp.aabb;
          previewBoxes([
            [min[2], max[2]].flatMap<Point3>((z) => [
              [min[0] + dx, min[1] + dy, z + dz],
              [max[0] + dx, min[1] + dy, z + dz],
              [max[0] + dx, max[1] + dy, z + dz],
              [min[0] + dx, max[1] + dy, z + dz],
            ]),
          ]);
        }
        bimbo.setPreviewLines([{ start: basePt, end: hover, color: '#145ad3', dashed: true }]);
        bimbo.showStatus(displacement([dx, dy, dz]) + tx(' · Click to preview'));
      };
      const targetPt = await bimbo.pickPoint(
        axis === undefined ? undefined : { axis, position: basePt[axis] },
        preview,
        [basePt],
      );
      if (token !== session || !targetPt) return;
      planes.inert = false;

      const from = toLocal(basePt, frame),
        to = toLocal(targetPt, frame);
      const delta: Point3 = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
      if (Math.hypot(delta[0], delta[1], delta[2]) < 1e-6) {
        bimbo.clearPreview();
        prompt = tx('The points coincide · Select an element to try again');
        continue;
      }

      try {
        preview(targetPt);
        const accepted = await bimbo.review(
          tx('Move ') + insp.entity.name + '?',
          displacement(delta) + (stretchConnected ? tx(' · Keep connections') : ''),
        );
        if (token !== session) return;
        if (!accepted) {
          bimbo.setActiveTool('select');
          return;
        }
        if (revision !== bimbo.revision()) throw Error(tx('Model changed. Select again.'));
        await bimbo.commit({
          type: 'moveEntity',
          entityId,
          delta,
          stretchConnected,
        });
        if (token === session) {
          bimbo.setActiveTool('select');
          bimbo.showStatus(tx('Moved ') + displacement(delta));
        }
        return;
      } catch (err) {
        if (token !== session) return;
        bimbo.clearPreview();
        prompt = `${tx('Could not move element')} · ${err instanceof Error ? err.message : String(err)}`;
      }
    }
  };

  return {
    id: 'move',
    label: tx('Move'),
    hotkey: 'M',
    hint: tx('Select an element, then pick a reference point and its destination.'),
    onActivate: (selectionId) => {
      void runLoop(++session, selectionId);
    },
    onDeactivate: () => {
      ++session;
    },
    renderOptions: (container) => {
      const lbl = el('label', 'tool-opt-check');
      const cb = el('input');
      cb.type = 'checkbox';
      cb.checked = stretchConnected;
      cb.addEventListener('change', () => {
        stretchConnected = cb.checked;
      });
      lbl.title = tx('Move adjoining wall ends and the network nodes attached to free equipment');
      lbl.append(cb, tx('Keep connections'));
      planes.inert = false;
      planes.title = tx('Move through the reference point on the selected plane');
      container.append(lbl, planes);
    },
  };
}
