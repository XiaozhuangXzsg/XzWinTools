import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  HostBridge,
  HostSettings,
  IslandHitRect,
  IslandSnapshot,
  IslandState,
  PluginManifest,
} from '@xz-island/contract';
import { MockHostBridge } from './MockHostBridge';

export type SurfaceRoute =
  | { kind: 'preview' }
  | { kind: 'island' }
  | { kind: 'widget'; instanceId: string };

export function isTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in (window as unknown as Record<string, unknown>)
  );
}

export function parseSurfaceRoute(search: string, tauriRuntime: boolean): SurfaceRoute {
  if (!tauriRuntime) {
    return { kind: 'preview' };
  }
  const params = new URLSearchParams(search);
  const surface = params.get('surface');
  const instanceId = params.get('instanceId') ?? '';
  if (surface === 'widget' && instanceId.trim().length > 0) {
    return { kind: 'widget', instanceId: instanceId.trim() };
  }
  return { kind: 'island' };
}

function createInitialTauriFallbackSnapshot(): IslandSnapshot {
  return {
    settings: {
      displayMode: 'floating-pill',
      themeMode: 'auto',
      wallpaperId: 'obsidian-silk',
      glassOpacity: 0.68,
      monitorStrategy: 'primary',
      enabledPluginIds: [
        'com.xzisland.media',
        'com.xzisland.system',
        'com.xzisland.notifications',
        'com.xzisland.quick-deck',
      ],
      mutedAppIds: [],
    },
    glassTone: 'dark',
    islandState: 'compact',
    activePluginId: 'com.xzisland.media',
    fullscreenActive: false,
    media: {
      isPlaying: false,
      title: '等待媒体会话',
      artist: 'Windows SMTC',
      album: 'XzIsland',
      sourceApp: 'System',
      durationSec: 180,
      positionSec: 0,
      artworkUrl:
        'data:image/svg+xml;utf8,' +
        encodeURIComponent(
          '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><rect width="96" height="96" rx="18" fill="#1E293B"/><circle cx="48" cy="48" r="22" fill="rgba(59,130,246,0.28)"/></svg>',
        ),
      accentHex: '#3B82F6',
    },
    systemStats: {
      cpuPercent: 0,
      memoryUsedGb: 0,
      memoryTotalGb: 16,
      downloadMbps: 0,
      uploadMbps: 0,
    },
    audio: {
      volumePercent: 50,
      muted: false,
      focusMode: false,
    },
    notifications: [],
    activeToast: null,
    clipboard: [],
    widgets: [],
  };
}

export class TauriHostBridge implements HostBridge {
  private snapshot: IslandSnapshot = createInitialTauriFallbackSnapshot();
  private listeners = new Set<(snap: IslandSnapshot) => void>();
  private unlistenPromise: Promise<() => void> | null = null;
  private lastHitKey = '';

  constructor() {
    void this.bootstrap();
  }

  private async bootstrap() {
    try {
      this.unlistenPromise = listen<IslandSnapshot>('xz://snapshot', (event) => {
        if (event.payload) {
          this.commit(event.payload);
        }
      });
      const initial = await invoke<IslandSnapshot>('get_snapshot');
      if (initial) {
        this.commit(initial);
      }
    } catch (err) {
      console.error('[XzIsland] Failed to initialize Tauri IPC bridge:', err);
    }
  }

  public dispose() {
    if (this.unlistenPromise) {
      void this.unlistenPromise.then((unlisten) => unlisten());
    }
  }

  private commit(next: IslandSnapshot) {
    this.snapshot = next;
    this.listeners.forEach((fn) => fn(this.snapshot));
  }

  private dispatchSnapshotCommand(command: string, args?: Record<string, unknown>) {
    void invoke<IslandSnapshot>(command, args)
      .then((next) => {
        if (next) this.commit(next);
      })
      .catch((err) => {
        console.error(`[XzIsland] Command ${command} failed:`, err);
      });
  }

  getSnapshot(): IslandSnapshot {
    return this.snapshot;
  }

  subscribe(listener: (snapshot: IslandSnapshot) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  setIslandState(state: IslandState, pluginId?: string): void {
    this.dispatchSnapshotCommand('set_island_state', {
      state,
      pluginId: pluginId ?? null,
    });
  }

  updateSettings(patch: Partial<HostSettings>): void {
    this.dispatchSnapshotCommand('update_settings', { patch });
  }

  togglePluginEnabled(pluginId: string): void {
    this.dispatchSnapshotCommand('toggle_plugin_enabled', { pluginId });
  }

  setFullscreenSimulation(_active: boolean): void {
    // No-op in real Windows runtime; fullscreen state is driven by SHQueryUserNotificationState
  }

  reportIslandHitRect(rect: IslandHitRect): void {
    const key = `${rect.x}:${rect.y}:${rect.width}:${rect.height}:${rect.dpr}`;
    if (key === this.lastHitKey) return;
    this.lastHitKey = key;
    void invoke<void>('report_island_hit_rect', { rect }).catch(() => {
      // Ignore transient hit-rect errors during window teardown
    });
  }

  togglePlayPause(): void {
    this.dispatchSnapshotCommand('media_toggle_play_pause');
  }

  nextTrack(): void {
    this.dispatchSnapshotCommand('media_next_track');
  }

  prevTrack(): void {
    this.dispatchSnapshotCommand('media_prev_track');
  }

  seekMedia(positionSec: number): void {
    this.dispatchSnapshotCommand('media_seek', { positionSec });
  }

  setVolume(volumePercent: number): void {
    this.dispatchSnapshotCommand('audio_set_volume', {
      volumePercent: Math.max(0, Math.min(100, Math.round(volumePercent))),
    });
  }

  toggleMute(): void {
    this.dispatchSnapshotCommand('audio_toggle_mute');
  }

  toggleFocusMode(): void {
    this.dispatchSnapshotCommand('audio_toggle_focus_mode');
  }

  pushSampleNotification(preset?: 'wechat' | 'download' | 'mail'): void {
    this.dispatchSnapshotCommand('notifications_push_sample', {
      preset: preset ?? null,
    });
  }

  dismissToast(): void {
    this.dispatchSnapshotCommand('notifications_dismiss_toast');
  }

  markNotificationRead(id: string): void {
    this.dispatchSnapshotCommand('notifications_mark_read', { id });
  }

  clearNotifications(): void {
    this.dispatchSnapshotCommand('notifications_clear');
  }

  muteNotificationApp(appId: string): void {
    this.dispatchSnapshotCommand('notifications_mute_app', { appId });
  }

  async copyClipboardEntry(id: string): Promise<void> {
    await invoke<void>('clipboard_copy_entry', { id });
  }

  addClipboardEntry(text: string, sourceApp?: string): void {
    this.dispatchSnapshotCommand('clipboard_add_entry', {
      text,
      sourceApp: sourceApp ?? null,
    });
  }

  spawnWidget(pluginId: string, _manifest?: PluginManifest): void {
    this.dispatchSnapshotCommand('widget_spawn', { pluginId });
  }

  closeWidget(instanceId: string): void {
    this.dispatchSnapshotCommand('widget_close', { instanceId });
  }

  updateWidgetPosition(instanceId: string, x: number, y: number): void {
    const existing = this.snapshot.widgets.find((w) => w.instanceId === instanceId);
    this.dispatchSnapshotCommand('widget_update_bounds', {
      instanceId,
      x,
      y,
      width: existing?.width ?? 336,
      height: existing?.height ?? 180,
    });
  }

  updateWidgetBounds(
    instanceId: string,
    x: number,
    y: number,
    width: number,
    height: number,
  ): void {
    this.dispatchSnapshotCommand('widget_update_bounds', {
      instanceId,
      x,
      y,
      width,
      height,
    });
  }

  toggleWidgetLayer(instanceId: string): void {
    this.dispatchSnapshotCommand('widget_toggle_layer', { instanceId });
  }

  toggleWidgetCollapsed(instanceId: string): void {
    this.dispatchSnapshotCommand('widget_toggle_collapsed', { instanceId });
  }
}

export function createHostBridge(): HostBridge {
  return isTauriRuntime() ? new TauriHostBridge() : new MockHostBridge();
}
