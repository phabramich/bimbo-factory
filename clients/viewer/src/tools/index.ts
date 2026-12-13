import { t as tx } from '../i18n';
import { createMoveTool } from './move';
import { createOpeningTool } from './opening';
import { createPlaceTool } from './place';
import { createPolygonTool } from './polygon';
import { createPushPullTool } from './pushpull';
import { createRouteTool } from './route';
import { createSelectTool } from './select';
import { createTapeTool } from './tape';
import { createWallTool } from './wall';

export function registerBaseTools(pan: (on: boolean) => void): void {
  const bimbo = window.bimbo;
  if (!bimbo) {
    throw new Error('window.bimbo must be initialized before registering tools');
  }

  bimbo.registerTool(createSelectTool());
  bimbo.registerTool({
    id: 'pan',
    label: tx('Pan'),
    hint: tx('Drag to pan the view'),
    hotkey: 'H',
    onActivate: () => pan(true),
    onDeactivate: () => pan(false),
  });
  bimbo.registerTool(createWallTool());
  bimbo.registerTool(createOpeningTool());
  bimbo.registerTool(createPolygonTool());
  bimbo.registerTool(createMoveTool());
  bimbo.registerTool(createPushPullTool());
  bimbo.registerTool(createPlaceTool());
  bimbo.registerTool(createRouteTool());
  bimbo.registerTool(createTapeTool());
}
