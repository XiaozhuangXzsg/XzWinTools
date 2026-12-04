import { describe, expect, it } from 'vitest';
import {
  resolveActiveIslandSurface,
  validatePluginManifest,
  validateWebEmbedUrl,
  type IslandSnapshot,
  type PluginManifest,
} from '../index';

const baseManifest: PluginManifest = {
  id: 'com.xzisland.media',
  name: '媒体灵动岛',
  version: '0.1.0',
  apiVersion: '1',
  entry: './src/index.tsx',
  surfaces: {
    islandCompact: { enabled: true, priority: 90, minWidth: 180 },
    islandExpanded: { enabled: true, width: 384, height: 168 },
    floatingWidget: {
      enabled: true,
      defaultSize: { width: 320, height: 140 },
      defaultLayer: 'desktop',
    },
  },
  permissions: ['media.read', 'media.control'],
};

function makeSnapshot(overrides: Partial<IslandSnapshot> = {}): IslandSnapshot {
  return {
    settings: {
      displayMode: 'floating-pill',
      themeMode: 'auto',
      wallpaperId: 'obsidian-silk',
      glassOpacity: 0.64,
      monitorStrategy: 'primary',
      enabledPluginIds: ['com.xzisland.media', 'com.xzisland.notifications'],
      mutedAppIds: [],
    },
    glassTone: 'dark',
    islandState: 'compact',
    activePluginId: 'com.xzisland.media',
    fullscreenActive: false,
    media: {
      isPlaying: true,
      title: 'Midnight Glass',
      artist: 'Klara',
      album: 'Reflections',
      sourceApp: 'Spotify',
      durationSec: 210,
      positionSec: 45,
      artworkUrl: 'data:image/svg+xml;utf8,<svg/>',
      accentHex: '#3B82F6',
    },
    systemStats: {
      cpuPercent: 18,
      memoryUsedGb: 11.4,
      memoryTotalGb: 32,
      downloadMbps: 42.5,
      uploadMbps: 6.1,
    },
    audio: {
      volumePercent: 68,
      muted: false,
      focusMode: false,
    },
    notifications: [],
    activeToast: null,
    clipboard: [],
    widgets: [],
    ...overrides,
  };
}

describe('validatePluginManifest', () => {
  it('accepts a valid multi-surface L1 plugin manifest', () => {
    const res = validatePluginManifest(baseManifest);
    expect(res.valid).toBe(true);
    expect(res.errors).toEqual([]);
  });

  it('rejects unknown permissions and missing surfaces', () => {
    const bad = {
      ...baseManifest,
      id: 'bad-id',
      permissions: ['media.read', 'shell.exec'],
      surfaces: {
        islandCompact: { enabled: false, priority: 10 },
      },
    };
    const res = validatePluginManifest(bad);
    expect(res.valid).toBe(false);
    expect(res.errors.length).toBeGreaterThanOrEqual(3);
  });

  it('rejects path traversal or absolute entry paths', () => {
    const res = validatePluginManifest({
      ...baseManifest,
      entry: '../../evil.js',
    });
    expect(res.valid).toBe(false);
    expect(res.errors.some((e) => e.includes('entry path'))).toBe(true);
  });
});

describe('validateWebEmbedUrl', () => {
  it('accepts public HTTPS URLs', () => {
    expect(validateWebEmbedUrl('https://example.com/widget').valid).toBe(true);
  });

  it('blocks non-HTTPS and local/private network addresses', () => {
    expect(validateWebEmbedUrl('http://example.com').valid).toBe(false);
    expect(validateWebEmbedUrl('https://localhost:3000').valid).toBe(false);
    expect(validateWebEmbedUrl('https://127.0.0.1/admin').valid).toBe(false);
    expect(validateWebEmbedUrl('https://192.168.1.10').valid).toBe(false);
  });
});

describe('resolveActiveIslandSurface', () => {
  it('gives toast priority over expanded and compact states', () => {
    const snap = makeSnapshot({
      islandState: 'expanded',
      activeToast: {
        id: 't1',
        appId: 'wechat',
        appName: 'WeChat',
        title: 'Design Review',
        body: 'Looks sharp.',
        timestampMs: Date.now(),
        read: false,
      },
    });
    const resolved = resolveActiveIslandSurface(snap);
    expect(resolved).toEqual({
      effectiveState: 'toast',
      pluginId: 'com.xzisland.notifications',
    });
  });

  it('respects expanded state when no toast is active', () => {
    const snap = makeSnapshot({ islandState: 'expanded' });
    expect(resolveActiveIslandSurface(snap)).toEqual({
      effectiveState: 'expanded',
      pluginId: 'com.xzisland.media',
    });
  });

  it('collapses to idle when state is idle', () => {
    const snap = makeSnapshot({ islandState: 'idle' });
    expect(resolveActiveIslandSurface(snap).effectiveState).toBe('idle');
  });
});
