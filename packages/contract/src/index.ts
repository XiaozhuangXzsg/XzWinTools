export type IslandDisplayMode = 'floating-pill' | 'docked-notch';

export type IslandState = 'idle' | 'compact' | 'expanded' | 'toast';

export type WidgetLayerMode = 'desktop' | 'always-on-top';

export type MonitorStrategy = 'primary' | 'active';

export type ThemeMode = 'auto' | 'dark' | 'light';

export type GlassTone = 'dark' | 'light';

export type WallpaperPresetId =
  | 'obsidian-silk'
  | 'alpine-mist'
  | 'midnight-aurora'
  | 'warm-daylight';

export const ALLOWED_PLUGIN_PERMISSIONS = [
  'media.read',
  'media.control',
  'system.stats',
  'audio.control',
  'notifications.read',
  'clipboard.read',
  'clipboard.write',
  'web.embed',
  'storage.local',
] as const;

export type PluginPermission = (typeof ALLOWED_PLUGIN_PERMISSIONS)[number];

export interface IslandCompactSurfaceSpec {
  enabled: boolean;
  priority: number;
  minWidth?: number;
}

export interface IslandExpandedSurfaceSpec {
  enabled: boolean;
  width: number;
  height: number;
}

export interface FloatingWidgetSurfaceSpec {
  enabled: boolean;
  defaultSize: {
    width: number;
    height: number;
  };
  defaultLayer: WidgetLayerMode;
  resizable?: boolean;
}

export interface PluginSurfaceConfig {
  islandCompact?: IslandCompactSurfaceSpec;
  islandExpanded?: IslandExpandedSurfaceSpec;
  floatingWidget?: FloatingWidgetSurfaceSpec;
}

export interface PluginManifest {
  id: string;
  name: string;
  description?: string;
  version: string;
  apiVersion: '1';
  entry: string;
  surfaces: PluginSurfaceConfig;
  permissions: PluginPermission[];
}

export interface WidgetInstanceState {
  instanceId: string;
  pluginId: string;
  title: string;
  monitorId?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  layerMode: WidgetLayerMode;
  collapsed: boolean;
}

export interface IslandHitRect {
  x: number;
  y: number;
  width: number;
  height: number;
  dpr: number;
  geometryVersion: number;
}

export interface MonitorDescriptor {
  id: string;
  name: string;
  isPrimary: boolean;
  scaleFactor: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MediaSessionSnapshot {
  isPlaying: boolean;
  title: string;
  artist: string;
  album: string;
  sourceApp: string;
  durationSec: number;
  positionSec: number;
  /** Supports inline SVG data URI in mock mode or native Tauri asset/base64 URI in Phase 1 */
  artworkUrl: string;
  accentHex: string;
}

export interface SystemStatsSnapshot {
  cpuPercent: number;
  memoryUsedGb: number;
  memoryTotalGb: number;
  downloadMbps: number;
  uploadMbps: number;
}

export interface AudioEndpointState {
  volumePercent: number;
  muted: boolean;
  focusMode: boolean;
}

export interface NotificationItem {
  id: string;
  appId: string;
  appName: string;
  title: string;
  body: string;
  timestampMs: number;
  read: boolean;
}

export interface ClipboardEntry {
  id: string;
  text: string;
  sourceApp: string;
  timestampMs: number;
}

export interface WebCardPreset {
  id: string;
  title: string;
  kind: 'pomodoro' | 'weather' | 'iframe';
  url?: string;
}

export interface HostSettings {
  displayMode: IslandDisplayMode;
  themeMode: ThemeMode;
  wallpaperId: WallpaperPresetId;
  glassOpacity: number;
  monitorStrategy: MonitorStrategy;
  enabledPluginIds: string[];
  mutedAppIds: string[];
}

export interface IslandSnapshot {
  settings: HostSettings;
  glassTone: GlassTone;
  islandState: IslandState;
  activePluginId: string;
  fullscreenActive: boolean;
  media: MediaSessionSnapshot;
  systemStats: SystemStatsSnapshot;
  audio: AudioEndpointState;
  notifications: NotificationItem[];
  activeToast: NotificationItem | null;
  clipboard: ClipboardEntry[];
  widgets: WidgetInstanceState[];
}

export interface HostBridge {
  getSnapshot(): IslandSnapshot;
  subscribe(listener: (snapshot: IslandSnapshot) => void): () => void;

  // Island & settings
  setIslandState(state: IslandState, pluginId?: string): void;
  updateSettings(patch: Partial<HostSettings>): void;
  togglePluginEnabled(pluginId: string): void;
  setFullscreenSimulation(active: boolean): void;
  reportIslandHitRect?(rect: IslandHitRect): void;

  // Media controls
  togglePlayPause(): void;
  nextTrack(): void;
  prevTrack(): void;
  seekMedia(positionSec: number): void;

  // System & audio
  setVolume(volumePercent: number): void;
  toggleMute(): void;
  toggleFocusMode(): void;

  // Notifications
  pushSampleNotification(preset?: 'wechat' | 'download' | 'mail'): void;
  dismissToast(): void;
  markNotificationRead(id: string): void;
  clearNotifications(): void;
  muteNotificationApp(appId: string): void;

  // Clipboard & Web Deck
  copyClipboardEntry(id: string): Promise<void>;
  addClipboardEntry(text: string, sourceApp?: string): void;

  // Floating Widgets (Multi-Surface)
  spawnWidget(pluginId: string, manifest?: PluginManifest): void;
  closeWidget(instanceId: string): void;
  updateWidgetPosition(instanceId: string, x: number, y: number): void;
  updateWidgetBounds?(instanceId: string, x: number, y: number, width: number, height: number): void;
  toggleWidgetLayer(instanceId: string): void;
  toggleWidgetCollapsed(instanceId: string): void;
}

export * from './validation';
