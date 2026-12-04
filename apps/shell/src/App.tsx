import React, { useMemo, useState } from 'react';
import { ArrowUpToLine, ChevronDown, ChevronUp, GripHorizontal, Layers, X } from 'lucide-react';
import {
  GlassIconButton,
  GlassSurface,
  IslandProvider,
  useHostBridge,
  useIslandSnapshot,
} from '@xz-island/plugin-sdk';
import {
  createHostBridge,
  isTauriRuntime,
  parseSurfaceRoute,
  type SurfaceRoute,
} from './bridge/TauriHostBridge';
import { PLUGIN_MAP } from './plugins/registry';
import { WallpaperStage } from './components/WallpaperStage';
import { IslandHost } from './components/IslandHost';
import { FloatingWidgetCanvas } from './components/FloatingWidgetCanvas';
import { PreviewDock } from './components/PreviewDock';
import { SettingsDrawer } from './components/SettingsDrawer';

function NativeWidgetViewport({ instanceId }: { instanceId: string }): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const bridge = useHostBridge();
  const widget = snapshot.widgets.find((w) => w.instanceId === instanceId);
  const plugin = widget ? PLUGIN_MAP.get(widget.pluginId) : undefined;

  if (!widget || !plugin) {
    return <div className="h-screen w-screen bg-transparent" />;
  }

  const isTop = widget.layerMode === 'always-on-top';
  const ambientHex = widget.pluginId === 'com.xzisland.media' ? snapshot.media.accentHex : undefined;

  return (
    <div className="flex h-screen w-screen items-start justify-start bg-transparent p-1.5">
      <GlassSurface ambientHex={ambientHex} ambientStrength={0.18} className="w-full p-3.5">
        <div
          data-tauri-drag-region
          className="mb-2.5 flex cursor-grab items-center justify-between gap-2 active:cursor-grabbing"
        >
          <div data-tauri-drag-region className="flex min-w-0 flex-1 items-center gap-1.5">
            <GripHorizontal
              className="pointer-events-none h-3.5 w-3.5 shrink-0"
              style={{ color: 'var(--xz-fg-muted)' }}
            />
            <span
              className="pointer-events-none truncate text-[11.5px] font-semibold"
              style={{ color: 'var(--xz-fg-secondary)' }}
            >
              {widget.title}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => bridge.toggleWidgetLayer(widget.instanceId)}
              title="切换单窗层级（贴桌面层 / 始终置顶）"
              className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium transition-colors cursor-pointer"
              style={{
                backgroundColor: isTop ? 'var(--xz-accent-soft)' : 'var(--xz-control-bg)',
                color: isTop ? 'var(--xz-accent)' : 'var(--xz-fg-secondary)',
                border: `1px solid ${isTop ? 'var(--xz-accent-border)' : 'var(--xz-glass-border)'}`,
              }}
            >
              {isTop ? <ArrowUpToLine className="h-3 w-3" /> : <Layers className="h-3 w-3" />}
              <span>{isTop ? '始终置顶' : '贴桌面层'}</span>
            </button>

            <GlassIconButton
              aria-label={widget.collapsed ? '展开悬浮窗' : '折叠悬浮窗'}
              onClick={() => bridge.toggleWidgetCollapsed(widget.instanceId)}
              className="h-6 w-6"
            >
              {widget.collapsed ? (
                <ChevronDown className="h-3 w-3" />
              ) : (
                <ChevronUp className="h-3 w-3" />
              )}
            </GlassIconButton>

            <GlassIconButton
              aria-label="关闭悬浮窗"
              onClick={() => bridge.closeWidget(widget.instanceId)}
              className="h-6 w-6"
            >
              <X className="h-3 w-3" />
            </GlassIconButton>
          </div>
        </div>

        {!widget.collapsed && (
          <div>
            {plugin.renderWidget?.({ manifest: plugin.manifest, widgetInstance: widget })}
          </div>
        )}
      </GlassSurface>
    </div>
  );
}

function ShellViewport({ route }: { route: SurfaceRoute }): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [showMockOfficeWindow, setShowMockOfficeWindow] = useState(false);

  const rootAttrs = {
    'data-glass-tone': snapshot.glassTone,
    style: {
      '--xz-glass-opacity': String(snapshot.settings.glassOpacity),
    } as React.CSSProperties,
  };

  if (route.kind === 'widget') {
    return (
      <div {...rootAttrs} className="h-screen w-screen bg-transparent">
        <NativeWidgetViewport instanceId={route.instanceId} />
      </div>
    );
  }

  if (route.kind === 'island') {
    return (
      <div {...rootAttrs} className="h-screen w-screen bg-transparent">
        <IslandHost onOpenSettings={() => setSettingsOpen(true)} />
        <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      </div>
    );
  }

  return (
    <div {...rootAttrs} className="h-screen w-screen">
      <WallpaperStage wallpaperId={snapshot.settings.wallpaperId}>
        <IslandHost onOpenSettings={() => setSettingsOpen(true)} />
        <FloatingWidgetCanvas showMockOfficeWindow={showMockOfficeWindow} />
        <PreviewDock
          showMockOfficeWindow={showMockOfficeWindow}
          onToggleMockOfficeWindow={() => setShowMockOfficeWindow((v) => !v)}
          onOpenSettings={() => setSettingsOpen(true)}
        />
        <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      </WallpaperStage>
    </div>
  );
}

export function App(): React.ReactElement {
  const bridge = useMemo(() => createHostBridge(), []);
  const route = useMemo(
    () => parseSurfaceRoute(window.location.search, isTauriRuntime()),
    [],
  );

  return (
    <IslandProvider bridge={bridge}>
      <ShellViewport route={route} />
    </IslandProvider>
  );
}
