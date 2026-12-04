import {
  type ClipboardEntry,
  type GlassTone,
  type HostBridge,
  type HostSettings,
  type IslandHitRect,
  type IslandSnapshot,
  type IslandState,
  type NotificationItem,
  type PluginManifest,
  type WallpaperPresetId,
} from '@xz-island/contract';

const STORAGE_KEY = 'xz-island-prototype-state-v1';

function makeAlbumSvg(c1: string, c2: string, label: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${c1}"/><stop offset="100%" stop-color="${c2}"/></linearGradient></defs><rect width="120" height="120" rx="22" fill="url(#g)"/><circle cx="60" cy="60" r="34" fill="rgba(255,255,255,0.12)" stroke="rgba(255,255,255,0.35)" stroke-width="1.5"/><circle cx="60" cy="60" r="10" fill="rgba(18,20,26,0.55)"/><text x="60" y="106" text-anchor="middle" fill="rgba(255,255,255,0.78)" font-family="sans-serif" font-size="10" font-weight="600">${label}</text></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

interface SampleTrack {
  title: string;
  artist: string;
  album: string;
  sourceApp: string;
  durationSec: number;
  accentHex: string;
  artworkUrl: string;
}

const SAMPLE_TRACKS: SampleTrack[] = [
  {
    title: 'Glass Horizon',
    artist: 'Hana Kimura',
    album: 'Translucent Sessions',
    sourceApp: 'Spotify',
    durationSec: 238,
    accentHex: '#3B82F6',
    artworkUrl: makeAlbumSvg('#1D4ED8', '#0F172A', 'GLASS'),
  },
  {
    title: 'Nordic Morning',
    artist: 'Soren Lindqvist',
    album: 'Fjord Echoes',
    sourceApp: '网易云音乐',
    durationSec: 196,
    accentHex: '#0EA5E9',
    artworkUrl: makeAlbumSvg('#0284C7', '#1E293B', 'FJORD'),
  },
  {
    title: 'Paper Planes in Kyoto',
    artist: 'Kei Takahashi',
    album: 'Rain & Cedar',
    sourceApp: 'Apple Music',
    durationSec: 264,
    accentHex: '#10B981',
    artworkUrl: makeAlbumSvg('#059669', '#111827', 'KYOTO'),
  },
];

const SAMPLE_TOASTS: Record<'wechat' | 'download' | 'mail', Omit<NotificationItem, 'id' | 'timestampMs' | 'read'>> = {
  wechat: {
    appId: 'wechat',
    appName: '微信',
    title: '产品设计评审',
    body: '新一批 Liquid Glass 圆角与对比度参数已确认，随时可以合入。',
  },
  download: {
    appId: 'download',
    appName: 'Edge',
    title: 'rustup-init.exe 下载完成',
    body: '文件已保存至 Downloads 目录 (14.8 MB)。',
  },
  mail: {
    appId: 'mail',
    appName: 'Outlook',
    title: 'GitHub: PR #42 Ready',
    body: 'feat(core): window hit-test rect & fullscreen detector passed CI.',
  },
};

export function inferWallpaperTone(wallpaperId: WallpaperPresetId): GlassTone {
  return wallpaperId === 'alpine-mist' || wallpaperId === 'warm-daylight' ? 'light' : 'dark';
}

function resolveGlassTone(settings: HostSettings): GlassTone {
  if (settings.themeMode === 'dark' || settings.themeMode === 'light') {
    return settings.themeMode;
  }
  return inferWallpaperTone(settings.wallpaperId);
}

interface PersistedSlice {
  settings?: Partial<HostSettings>;
  widgets?: IslandSnapshot['widgets'];
}

function loadPersisted(): PersistedSlice {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as PersistedSlice;
  } catch {
    return {};
  }
}

export class MockHostBridge implements HostBridge {
  private snapshot: IslandSnapshot;
  private listeners = new Set<(snap: IslandSnapshot) => void>();
  private trackIndex = 0;
  private toastTimerId: number | null = null;
  private tickTimerId: number | null = null;

  constructor() {
    const persisted = loadPersisted();
    const defaultSettings: HostSettings = {
      displayMode: 'floating-pill',
      themeMode: 'auto',
      wallpaperId: 'obsidian-silk',
      glassOpacity: 0.64,
      monitorStrategy: 'primary',
      enabledPluginIds: [
        'com.xzisland.media',
        'com.xzisland.system',
        'com.xzisland.notifications',
        'com.xzisland.quick-deck',
      ],
      mutedAppIds: [],
      ...persisted.settings,
    };

    const track = SAMPLE_TRACKS[0];
    this.snapshot = {
      settings: defaultSettings,
      glassTone: resolveGlassTone(defaultSettings),
      islandState: 'compact',
      activePluginId: 'com.xzisland.media',
      fullscreenActive: false,
      media: {
        isPlaying: true,
        title: track.title,
        artist: track.artist,
        album: track.album,
        sourceApp: track.sourceApp,
        durationSec: track.durationSec,
        positionSec: 74,
        artworkUrl: track.artworkUrl,
        accentHex: track.accentHex,
      },
      systemStats: {
        cpuPercent: 18,
        memoryUsedGb: 12.6,
        memoryTotalGb: 32,
        downloadMbps: 36.4,
        uploadMbps: 4.8,
      },
      audio: {
        volumePercent: 64,
        muted: false,
        focusMode: false,
      },
      notifications: [
        {
          id: 'n-init-1',
          appId: 'mail',
          appName: 'Outlook',
          title: 'Phase 0 原型就绪',
          body: '顶部灵动岛支持点击展开、悬浮胶囊与贴顶伪刘海切换。',
          timestampMs: Date.now() - 45_000,
          read: false,
        },
      ],
      activeToast: null,
      clipboard: [
        {
          id: 'clip-1',
          text: 'npm.cmd run typecheck && npm.cmd run test',
          sourceApp: 'Windows Terminal',
          timestampMs: Date.now() - 120_000,
        },
        {
          id: 'clip-2',
          text: 'pebrel agent paste codex --from-file docs/HANDOFF.md --wait',
          sourceApp: 'Antigravity',
          timestampMs: Date.now() - 320_000,
        },
        {
          id: 'clip-3',
          text: 'rgba(18, 20, 26, 0.64) · blur(28px) saturate(180%)',
          sourceApp: 'DESIGN.md',
          timestampMs: Date.now() - 600_000,
        },
      ],
      widgets: persisted.widgets ?? [
        {
          instanceId: 'widget-system-default',
          pluginId: 'com.xzisland.system',
          title: '系统状态与快捷控制',
          x: 44,
          y: 112,
          width: 336,
          height: 158,
          layerMode: 'desktop',
          collapsed: false,
        },
        {
          instanceId: 'widget-quick-deck-default',
          pluginId: 'com.xzisland.quick-deck',
          title: '快捷剪贴板 / 网页卡片',
          x: 780,
          y: 112,
          width: 344,
          height: 232,
          layerMode: 'always-on-top',
          collapsed: false,
        },
      ],
    };

    this.startTicker();
  }

  private startTicker() {
    this.tickTimerId = window.setInterval(() => {
      const prev = this.snapshot;
      let nextPosition = prev.media.positionSec;
      if (prev.media.isPlaying) {
        nextPosition = prev.media.positionSec + 1;
        if (nextPosition >= prev.media.durationSec) {
          this.nextTrack();
          return;
        }
      }

      const deltaCpu = (Math.random() - 0.48) * 3.5;
      const cpu = Math.max(6, Math.min(82, prev.systemStats.cpuPercent + deltaCpu));
      const down = Math.max(0.4, Math.min(180, prev.systemStats.downloadMbps + (Math.random() - 0.5) * 9));

      this.commit({
        ...prev,
        media: { ...prev.media, positionSec: nextPosition },
        systemStats: {
          ...prev.systemStats,
          cpuPercent: Number(cpu.toFixed(1)),
          downloadMbps: Number(down.toFixed(1)),
        },
      });
    }, 1000);
  }

  public dispose() {
    if (this.tickTimerId !== null) window.clearInterval(this.tickTimerId);
    if (this.toastTimerId !== null) window.clearTimeout(this.toastTimerId);
  }

  private commit(next: IslandSnapshot, persist = false) {
    this.snapshot = next;
    if (persist) {
      try {
        window.localStorage.setItem(
          STORAGE_KEY,
          JSON.stringify({
            settings: next.settings,
            widgets: next.widgets,
          }),
        );
      } catch {
        // Ignore storage quota errors in restricted preview mode
      }
    }
    this.listeners.forEach((fn) => fn(this.snapshot));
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
    this.commit({
      ...this.snapshot,
      islandState: state,
      activePluginId: pluginId ?? this.snapshot.activePluginId,
      activeToast: state === 'expanded' ? null : this.snapshot.activeToast,
    });
  }

  updateSettings(patch: Partial<HostSettings>): void {
    const nextSettings: HostSettings = { ...this.snapshot.settings, ...patch };
    this.commit(
      {
        ...this.snapshot,
        settings: nextSettings,
        glassTone: resolveGlassTone(nextSettings),
      },
      true,
    );
  }

  togglePluginEnabled(pluginId: string): void {
    const curr = this.snapshot.settings.enabledPluginIds;
    const exists = curr.includes(pluginId);
    const nextIds = exists ? curr.filter((id) => id !== pluginId) : [...curr, pluginId];
    const nextActive =
      exists && this.snapshot.activePluginId === pluginId
        ? nextIds[0] ?? 'com.xzisland.media'
        : this.snapshot.activePluginId;

    this.commit(
      {
        ...this.snapshot,
        activePluginId: nextActive,
        settings: { ...this.snapshot.settings, enabledPluginIds: nextIds },
      },
      true,
    );
  }

  setFullscreenSimulation(active: boolean): void {
    this.commit({ ...this.snapshot, fullscreenActive: active });
  }

  reportIslandHitRect(_rect: IslandHitRect): void {
    // Browser preview keeps pointer-events CSS natively; Phase 1 TauriHostBridge forwards to Rust Win32 hit-test
  }

  togglePlayPause(): void {
    this.commit({
      ...this.snapshot,
      media: { ...this.snapshot.media, isPlaying: !this.snapshot.media.isPlaying },
    });
  }

  nextTrack(): void {
    this.trackIndex = (this.trackIndex + 1) % SAMPLE_TRACKS.length;
    const t = SAMPLE_TRACKS[this.trackIndex];
    this.commit({
      ...this.snapshot,
      media: {
        ...this.snapshot.media,
        isPlaying: true,
        title: t.title,
        artist: t.artist,
        album: t.album,
        sourceApp: t.sourceApp,
        durationSec: t.durationSec,
        positionSec: 0,
        artworkUrl: t.artworkUrl,
        accentHex: t.accentHex,
      },
    });
  }

  prevTrack(): void {
    this.trackIndex = (this.trackIndex - 1 + SAMPLE_TRACKS.length) % SAMPLE_TRACKS.length;
    const t = SAMPLE_TRACKS[this.trackIndex];
    this.commit({
      ...this.snapshot,
      media: {
        ...this.snapshot.media,
        isPlaying: true,
        title: t.title,
        artist: t.artist,
        album: t.album,
        sourceApp: t.sourceApp,
        durationSec: t.durationSec,
        positionSec: 0,
        artworkUrl: t.artworkUrl,
        accentHex: t.accentHex,
      },
    });
  }

  seekMedia(positionSec: number): void {
    const clamped = Math.max(0, Math.min(this.snapshot.media.durationSec, positionSec));
    this.commit({
      ...this.snapshot,
      media: { ...this.snapshot.media, positionSec: clamped },
    });
  }

  setVolume(volumePercent: number): void {
    const v = Math.max(0, Math.min(100, Math.round(volumePercent)));
    this.commit({
      ...this.snapshot,
      audio: { ...this.snapshot.audio, volumePercent: v, muted: v === 0 },
    });
  }

  toggleMute(): void {
    this.commit({
      ...this.snapshot,
      audio: { ...this.snapshot.audio, muted: !this.snapshot.audio.muted },
    });
  }

  toggleFocusMode(): void {
    this.commit({
      ...this.snapshot,
      audio: { ...this.snapshot.audio, focusMode: !this.snapshot.audio.focusMode },
    });
  }

  pushSampleNotification(preset?: 'wechat' | 'download' | 'mail'): void {
    const keys: Array<'wechat' | 'download' | 'mail'> = ['wechat', 'download', 'mail'];
    const chosenKey = preset ?? keys[this.snapshot.notifications.length % keys.length];
    const tpl = SAMPLE_TOASTS[chosenKey];
    if (this.snapshot.settings.mutedAppIds.includes(tpl.appId)) {
      return;
    }

    const item: NotificationItem = {
      id: `notif-${Date.now()}`,
      ...tpl,
      timestampMs: Date.now(),
      read: false,
    };

    if (this.toastTimerId !== null) window.clearTimeout(this.toastTimerId);
    this.toastTimerId = window.setTimeout(() => {
      this.dismissToast();
    }, 4500);

    this.commit({
      ...this.snapshot,
      notifications: [item, ...this.snapshot.notifications].slice(0, 20),
      activeToast: item,
    });
  }

  dismissToast(): void {
    if (this.toastTimerId !== null) {
      window.clearTimeout(this.toastTimerId);
      this.toastTimerId = null;
    }
    if (!this.snapshot.activeToast) return;
    this.commit({ ...this.snapshot, activeToast: null });
  }

  markNotificationRead(id: string): void {
    this.commit({
      ...this.snapshot,
      notifications: this.snapshot.notifications.map((n) => (n.id === id ? { ...n, read: true } : n)),
    });
  }

  clearNotifications(): void {
    this.commit({ ...this.snapshot, notifications: [], activeToast: null });
  }

  muteNotificationApp(appId: string): void {
    const muted = Array.from(new Set([...this.snapshot.settings.mutedAppIds, appId]));
    this.commit(
      {
        ...this.snapshot,
        settings: { ...this.snapshot.settings, mutedAppIds: muted },
        activeToast: this.snapshot.activeToast?.appId === appId ? null : this.snapshot.activeToast,
      },
      true,
    );
  }

  async copyClipboardEntry(id: string): Promise<void> {
    const entry = this.snapshot.clipboard.find((c) => c.id === id);
    if (!entry) return;
    try {
      await navigator.clipboard?.writeText(entry.text);
    } catch {
      // Clipboard API may require secure focus in headless browser; safe no-op in mock
    }
  }

  addClipboardEntry(text: string, sourceApp = 'Manual'): void {
    const item: ClipboardEntry = {
      id: `clip-${Date.now()}`,
      text,
      sourceApp,
      timestampMs: Date.now(),
    };
    this.commit({
      ...this.snapshot,
      clipboard: [item, ...this.snapshot.clipboard].slice(0, 12),
    });
  }

  spawnWidget(pluginId: string, manifest?: PluginManifest): void {
    const existing = this.snapshot.widgets.find((w) => w.pluginId === pluginId);
    if (existing) {
      // Bring focus by un-collapsing if already exists
      this.commit(
        {
          ...this.snapshot,
          widgets: this.snapshot.widgets.map((w) =>
            w.instanceId === existing.instanceId ? { ...w, collapsed: false } : w,
          ),
        },
        true,
      );
      return;
    }

    const spec = manifest?.surfaces.floatingWidget;
    const offset = this.snapshot.widgets.length * 32;
    const newWidget = {
      instanceId: `widget-${pluginId}-${Date.now()}`,
      pluginId,
      title: manifest?.name ?? pluginId,
      x: 120 + offset,
      y: 160 + offset,
      width: spec?.defaultSize.width ?? 330,
      height: spec?.defaultSize.height ?? 180,
      layerMode: spec?.defaultLayer ?? 'desktop',
      collapsed: false,
    };

    this.commit(
      {
        ...this.snapshot,
        widgets: [...this.snapshot.widgets, newWidget],
      },
      true,
    );
  }

  closeWidget(instanceId: string): void {
    this.commit(
      {
        ...this.snapshot,
        widgets: this.snapshot.widgets.filter((w) => w.instanceId !== instanceId),
      },
      true,
    );
  }

  updateWidgetPosition(instanceId: string, x: number, y: number): void {
    this.commit(
      {
        ...this.snapshot,
        widgets: this.snapshot.widgets.map((w) => (w.instanceId === instanceId ? { ...w, x, y } : w)),
      },
      true,
    );
  }

  updateWidgetBounds(instanceId: string, x: number, y: number, width: number, height: number): void {
    this.commit(
      {
        ...this.snapshot,
        widgets: this.snapshot.widgets.map((w) =>
          w.instanceId === instanceId ? { ...w, x, y, width, height } : w,
        ),
      },
      true,
    );
  }

  toggleWidgetLayer(instanceId: string): void {
    this.commit(
      {
        ...this.snapshot,
        widgets: this.snapshot.widgets.map((w) =>
          w.instanceId === instanceId
            ? { ...w, layerMode: w.layerMode === 'desktop' ? 'always-on-top' : 'desktop' }
            : w,
        ),
      },
      true,
    );
  }

  toggleWidgetCollapsed(instanceId: string): void {
    this.commit(
      {
        ...this.snapshot,
        widgets: this.snapshot.widgets.map((w) =>
          w.instanceId === instanceId ? { ...w, collapsed: !w.collapsed } : w,
        ),
      },
      true,
    );
  }
}
