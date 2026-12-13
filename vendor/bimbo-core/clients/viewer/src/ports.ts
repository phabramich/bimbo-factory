import { t as tx } from './i18n';
import type { Coordination, EquipmentRow, Point3 } from './api';
import { domainLabel, words } from './coordination';
import { el, sdk } from './tools/helpers';

export function describePorts(host: HTMLElement, equipment: EquipmentRow) {
  host.append(el('div', 'group-title', tx('Equipment ports')));
  for (const port of equipment.ports) {
    host.append(
      el(
        'div',
        'spec',
        [port.id, domainLabel(port.domain), words(port.flow), port.occupied ? tx('Bound') : tx('Available')].join(' · '),
      ),
    );
  }
}

export function finishEnd(host: HTMLElement, report: Coordination, id: string, origin?: Point3) {
  const system = report.systems.find(s => s.openEndIds.includes(id));
  if (!system) return;
  const isolated = system.connectedComponents.some(nodes => nodes.length === 1 && nodes[0] === id);
  const candidates = isolated
    ? []
    : report.equipment
        .flatMap(eq =>
          eq.ports.flatMap(port => {
            if (port.domain !== system.domain || port.occupied || !port.worldPosition) return [];
            const [x, y, z] = port.worldPosition;
            const distance = origin ? Math.hypot(x - origin[0], y - origin[1], z - origin[2]) : 0;
            const label = [eq.name, port.id, words(port.flow), eq.id].join(' · ');
            return [{ label, distance, portRef: { instanceId: eq.id, connectorId: port.id } }];
          }),
        )
        .sort((a, b) => a.distance - b.distance);
  const title = el('div', 'group-title', tx('Finish open end · ') + domainLabel(system.domain));
  const select = el('select');
  select.setAttribute('aria-label', tx('Available equipment ports'));
  select.add(new Option(tx('Choose a free port…'), ''));
  for (const [i, candidate] of candidates.entries()) {
    select.add(new Option(candidate.label, String(i)));
  }
  const note = el('div', 'summary-line');
  const attach = el('button', 'btn', tx('Snap to port'));
  const cap = el('button', 'btn', tx('Cap end'));
  attach.disabled = true;
  select.onchange = () => {
    const target = candidates[select.selectedIndex - 1];
    attach.disabled = !target;
    note.textContent = target
      ? target.label + (origin ? ' · move endpoint by ' + target.distance.toFixed(3) + tx(' m') : '')
      : '';
  };
  host.append(title);
  if (candidates.length) host.append(select);
  else
    note.textContent = isolated
      ? tx('Isolated node. Connect a segment before attaching a port.')
      : tx('No unbound ports in this domain.');
  host.append(note);
  if (candidates.length) host.append(attach);
  host.append(cap);
  const save = async (intent: unknown, title: string, detail: string) => {
    const bimbo = sdk();
    if (bimbo.revision() !== report.revision || bimbo.getSelection() !== id) {
      note.textContent = tx('The model changed. Select the end again.');
      return;
    }
    cap.disabled = attach.disabled = select.disabled = true;
    try {
      if (!(await bimbo.review(title, detail))) return;
      if (bimbo.revision() !== report.revision || bimbo.getSelection() !== id)
        throw Error(tx('Select the end again.'));
      await bimbo.commit(intent);
    } catch (error) {
      note.textContent = String(error);
    } finally {
      cap.disabled = select.disabled = false;
      attach.disabled = !select.value;
    }
  };
  attach.onclick = () => {
    const target = candidates[select.selectedIndex - 1];
    if (target)
      void save(
        { type: 'attachMepPort', nodeId: id, portRef: target.portRef },
        tx('Connect ') + system.name + '?',
        note.textContent ?? target.label,
      );
  };
  cap.onclick = () =>
    void save(
      { type: 'updateMepNode', id, kind: 'cap' },
      tx('Cap end?'),
      system.name + ' · ' + domainLabel(system.domain),
    );
}
