import { describe, expect, it } from 'vitest';
import { isTauriRuntime, parseSurfaceRoute } from '../TauriHostBridge';

describe('TauriHostBridge runtime routing', () => {
  it('returns preview surface when outside Tauri runtime', () => {
    expect(isTauriRuntime()).toBe(false);
    expect(parseSurfaceRoute('?surface=widget&instanceId=w-1', false)).toEqual({
      kind: 'preview',
    });
  });

  it('routes to island or specific widget inside Tauri runtime', () => {
    expect(parseSurfaceRoute('', true)).toEqual({ kind: 'island' });
    expect(parseSurfaceRoute('?surface=island', true)).toEqual({ kind: 'island' });
    expect(parseSurfaceRoute('?surface=widget&instanceId=widget-1', true)).toEqual({
      kind: 'widget',
      instanceId: 'widget-1',
    });
    expect(parseSurfaceRoute('?surface=widget', true)).toEqual({ kind: 'island' });
  });
});
