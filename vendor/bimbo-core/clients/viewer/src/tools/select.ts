import { t as tx } from '../i18n';
import type { BimboTool } from '../sdk';

export function createSelectTool(): BimboTool {
  return {
    id: 'select',
    label: tx('Select'),
    hotkey: 'V',
    hint: tx('Click to inspect · Drag to orbit · Scroll to zoom'),
  };
}
