import { t as tx } from '../i18n';
import type { BimboTool } from '../sdk';
import { storeyContext, toLocal, toWorld } from './storey';
import { el, sdk, type Point2, type Point3 } from './helpers';

export function createOpeningTool(): BimboTool {
  let session = 0;
  let kind: 'door' | 'window' = 'door';
  let width = 0.9;
  let height = 2.1;
  let sillHeight = 0.0;

  const runLoop = async (token: number, selectionId?: string) => {
    const bimbo = sdk();
    let prompt = tx('Select the wall for your opening');
    while (session === token) {
      bimbo.showStatus(prompt);
      prompt = tx('Select the wall for your opening');
      const wallId = selectionId ?? (await bimbo.pickEntity());
      selectionId = undefined;
      if (session !== token || !wallId) return;

      try {
        const insp = await bimbo.inspect(wallId);
        if (session !== token) return;
        if (insp.entity.type !== 'Wall') {
          prompt = `${tx('Select a wall instead of')} “${insp.entity.name}”`;
          continue;
        }
        await bimbo.select(wallId);
        if (session !== token) return;

        const curve = insp.entity.curve as { kind: string; start: Point2; end: Point2 };
        if (curve.kind !== 'line' || !insp.entity.parent) {
          prompt = tx('Choose a straight wall');
          continue;
        }
        const { owner, frames, elevation } = await storeyContext(insp.entity.parent, insp.revision, []);
        if (token !== session) return;
        const frame = frames.get(owner.id)!;
        const z = elevation + Number(insp.entity.baseOffset ?? 0);
        const [x, y] = curve.start,
          dx = curve.end[0] - x,
          dy = curve.end[1] - y;
        const len = Math.hypot(dx, dy);
        function preview(point: Point3) {
          const [px, py] = toLocal(point, frame);
          const along = ((px - x) * dx + (py - y) * dy) / len;
          const distance = Math.abs((px - x) * dy - (py - y) * dx) / len;
          const offset = along - width * 0.5;
          if (distance > 0.6 || offset < 0 || offset + width > len) {
            bimbo.clearPreview();
            bimbo.showStatus(tx('Point to the wall base · Keep the full opening inside the wall'));
            return null;
          }
          const corner = (s: number, h: number): Point3 => {
            const [a, c] = toWorld([x + (dx * s) / len, y + (dy * s) / len, 0], frame);
            return [a, c, z + sillHeight + h];
          };
          const points = [
            corner(offset, 0),
            corner(offset + width, 0),
            corner(offset + width, height),
            corner(offset, height),
          ];
          bimbo.setPreview([
            {
              positions: points,
              normals: [],
              indices: [0, 1, 2, 0, 2, 3],
              color: '#2375fd',
              opacity: 0.55,
              overlay: true,
            },
          ]);
          bimbo.setPreviewLines([{ points, closed: true, color: '#125ee1' }]);
          bimbo.showStatus(insp.entity.name + tx(' · Offset ') + offset.toFixed(3) + tx(' m'));
          return offset;
        }
        bimbo.showStatus(insp.entity.name + tx(' · Pick the centre along the base of this wall'));
        let offsetAlongAxis: number | null = null;
        while (offsetAlongAxis === null) {
          const pt = await bimbo.pickPoint(z, preview);
          if (!pt || session !== token) return;
          offsetAlongAxis = preview(pt);
        }
        const accepted = await bimbo.review(
          (kind === 'door' ? tx('Add door to ') : tx('Add window to ')) + insp.entity.name + '?',
          width +
            ' × ' +
            height +
            tx(' m · Sill ') +
            sillHeight +
            tx(' m · Offset ') +
            offsetAlongAxis.toFixed(3) +
            tx(' m'),
        );
        if (session !== token) return;
        if (!accepted) {
          bimbo.setActiveTool('select');
          return;
        }
        if (bimbo.revision() !== insp.revision) throw Error(tx('Wall changed. Select again.'));
        await bimbo.commit({
          type: 'createOpening',
          wallId,
          name: kind === 'door' ? 'Door' : 'Window',
          kind,
          offsetAlongAxis,
          sillHeight,
          width,
          height,
        });
        if (session === token) {
          bimbo.setActiveTool('select');
          bimbo.showStatus(tx('Opening placed · Ctrl / ⌘ Z to undo'));
        }
        return;
      } catch (err) {
        if (token !== session) return;
        bimbo.clearPreview();
        prompt = `${tx('Could not place opening')} · ${err instanceof Error ? err.message : String(err)}`;
      }
    }
  };

  return {
    id: 'opening',
    label: tx('Opening'),
    hotkey: 'O',
    hint: tx('Choose a door or window, select a wall, then click the opening centre.'),
    onActivate: (selectionId) => {
      void runLoop(++session, selectionId);
    },
    onDeactivate: () => {
      ++session;
    },
    renderOptions: container => {
      const kindSelect = el('select', 'tool-opt-select');
      kindSelect.setAttribute('aria-label', tx('Opening type'));
      for (const optVal of ['door', 'window'] as const) {
        const opt = el('option', undefined, optVal === 'door' ? tx('Door') : tx('Window'));
        opt.value = optVal;
        if (optVal === kind) opt.selected = true;
        kindSelect.append(opt);
      }

      const wInput = el('input', 'tool-opt-input');
      wInput.type = 'number';
      wInput.step = '0.1';
      wInput.min = '0.2';
      wInput.value = String(width);

      const hInput = el('input', 'tool-opt-input');
      hInput.type = 'number';
      hInput.step = '0.1';
      hInput.min = '0.2';
      hInput.value = String(height);

      const sInput = el('input', 'tool-opt-input');
      sInput.type = 'number';
      sInput.step = '0.1';
      sInput.min = '0';
      sInput.value = String(sillHeight);

      kindSelect.addEventListener('change', () => {
        kind = kindSelect.value as 'door' | 'window';
        if (kind === 'door') {
          width = 0.9;
          height = 2.1;
          sillHeight = 0.0;
        } else {
          width = 1.5;
          height = 1.4;
          sillHeight = 0.9;
        }
        wInput.value = String(width);
        hInput.value = String(height);
        sInput.value = String(sillHeight);
      });

      wInput.addEventListener('change', () => {
        const v = Number(wInput.value);
        if (Number.isFinite(v) && v > 0) width = v;
        else wInput.value = String(width);
      });
      hInput.addEventListener('change', () => {
        const v = Number(hInput.value);
        if (Number.isFinite(v) && v > 0) height = v;
        else hInput.value = String(height);
      });
      sInput.addEventListener('change', () => {
        const v = Number(sInput.value);
        if (Number.isFinite(v) && v >= 0) sillHeight = v;
        else sInput.value = String(sillHeight);
      });

      const wLbl = el('label', 'tool-opt-label', tx('Width (m)'));
      wLbl.append(wInput);
      const hLbl = el('label', 'tool-opt-label', tx('Height (m)'));
      hLbl.append(hInput);
      const sLbl = el('label', 'tool-opt-label', tx('Sill (m)'));
      sLbl.title = tx('Distance from the wall base to the bottom of the opening');
      sLbl.append(sInput);

      container.append(kindSelect, wLbl, hLbl, sLbl);
    },
  };
}
