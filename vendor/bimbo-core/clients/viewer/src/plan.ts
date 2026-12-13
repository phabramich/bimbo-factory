import { t as tx } from './i18n';
import { el } from './tools/helpers';
import type { buildShell } from './workspace';

type Shell = ReturnType<typeof buildShell>;

// Keep annotation and presentation state on the sheet. No model transaction.
export function planTools(ui: Shell) {
  const host = ui.svgBody;
  const panel = el('div', 'sheet-layers surface');
  ui.svgBackdrop.append(panel);
  const layers = [
    [tx('Grid'), '#grid'],
    [tx('Rooms'), '#spaces, #space-labels'],
    [tx('Dimensions · mm'), '#dimensions'],
    [tx('Wall layers'), '[data-layer="build-up"]'],
    [tx('Furniture'), '[data-layer="furniture"]'],
    [tx('Fixtures'), '[data-layer="fixtures"]'],
    [tx('Other objects'), '[data-layer="objects"]'],
  ].map(([label, selector], i) => {
    const row = el('label', 'chip-toggle');
    const input = el('input');
    input.type = 'checkbox';
    input.checked = i !== 3;
    row.append(input, label!);
    panel.append(row);
    input.onchange = () => apply();
    return { input, selector: selector! };
  });
  const apply = () => {
    for (const { input, selector } of layers) {
      host.querySelectorAll<SVGElement>(selector).forEach(item => {
        item.style.display = input.checked ? '' : 'none';
      });
    }
  };
  const showLayers = (open: boolean) => {
    panel.hidden = !open;
    ui.layers.setAttribute('aria-expanded', String(open));
  };
  showLayers(false);
  ui.layers.onclick = () => showLayers(panel.hidden);
  document.addEventListener('pointerdown', e => {
    if (e.target instanceof Node && !panel.contains(e.target) && !ui.layers.contains(e.target))
      showLayers(false);
  });
  ui.svgBackdrop.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !panel.hidden) {
      e.stopPropagation();
      showLayers(false);
      ui.layers.focus();
    }
  });

  // Long names otherwise run through the partitions of small rooms.
  function annotate() {
    const rooms = new Map(
      Array.from(host.querySelectorAll<SVGPathElement>('#spaces [data-entity-id]'), p => [
        p.dataset.entityId,
        p.getBBox(),
      ]),
    );
    for (const g of host.querySelectorAll<SVGGElement>('#space-labels [data-entity-id]')) {
      const area = rooms.get(g.dataset.entityId);
      const text = g.querySelector('text');
      if (!area || !text || text.getComputedTextLength() + 6 < area.width) continue;
      const title = document.createElementNS('http://www.w3.org/2000/svg', 'title');
      title.textContent = text.textContent;
      g.prepend(title);
      const value = text.textContent ?? '';
      const number = value.match(/^\S*\d\S*(?=\s)/);
      if (number) text.textContent = number[0];
      else if (value.includes(' ')) {
        const words = value.split(' ');
        const first = words.splice(0, Math.ceil(words.length / 2));
        const line = text.cloneNode() as SVGTextElement;
        line.setAttribute('y', '-15');
        line.textContent = first.join(' ');
        text.textContent = words.join(' ');
        g.append(line);
      }
    }
    apply();
  }

  let zoom = 1;
  function scale(factor: number, x = host.clientWidth / 2, y = host.clientHeight / 2) {
    const old = zoom;
    zoom = Math.min(10, Math.max(1, old * factor));
    const dx = ((host.scrollLeft + x) * zoom) / old - x;
    const dy = ((host.scrollTop + y) * zoom) / old - y;
    host.style.setProperty('--zoom', String(zoom));
    host.scrollTo(dx, dy);
    ui.zoomOut.disabled = zoom === 1;
    ui.zoomIn.disabled = zoom === 10;
  }
  host.addEventListener(
    'wheel',
    e => {
      if (e.ctrlKey || e.metaKey || e.shiftKey || !e.deltaY) return;
      e.preventDefault();
      const box = host.getBoundingClientRect();
      scale(Math.exp(-Math.max(-200, Math.min(200, e.deltaY)) * 0.002), e.clientX - box.x, e.clientY - box.y);
    },
    { passive: false },
  );
  let drag: { x: number; y: number; left: number; top: number; pointer: number } | null = null;
  let panned = false;
  host.onpointerdown = e => {
    panned = false;
    if (zoom === 1 || e.pointerType === 'touch' || e.button !== 0) return;
    drag = { x: e.clientX, y: e.clientY, left: host.scrollLeft, top: host.scrollTop, pointer: e.pointerId };
  };
  host.onpointermove = e => {
    if (!drag || drag.pointer !== e.pointerId || !e.buttons) return;
    const dx = e.clientX - drag.x,
      dy = e.clientY - drag.y;
    if (!panned && Math.hypot(dx, dy) < 4) return;
    panned = true;
    host.setPointerCapture(e.pointerId);
    host.scrollTo(drag.left - dx, drag.top - dy);
  };
  host.onpointerup = host.onpointercancel = () => {
    drag = null;
  };
  host.addEventListener(
    'click',
    e => {
      if (panned) e.stopImmediatePropagation();
    },
    true,
  );
  ui.zoomIn.onclick = () => scale(1.4);
  ui.zoomOut.onclick = () => scale(1 / 1.4);
  ui.planFit.onclick = () => scale(0);
  function focus(id: string) {
    const target = Array.from(host.querySelectorAll<SVGGraphicsElement>('[data-entity-id]')).find(
      s => s.dataset.entityId === id && s.getClientRects().length,
    );
    if (!target) return false;
    scale(0);
    const rect = target.getBoundingClientRect();
    const box = host.getBoundingClientRect();
    const ratio = 0.45 * Math.min(box.width / Math.max(1, rect.width), box.height / Math.max(1, rect.height));
    scale(ratio);
    const at = target.getBoundingClientRect();
    host.scrollBy(at.x + at.width / 2 - box.x - box.width / 2, at.y + at.height / 2 - box.y - box.height / 2);
    return true;
  }
  return { annotate, focus, scale };
}
