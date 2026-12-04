import React from 'react';
import {
  AppWindow,
  BellRing,
  Maximize2,
  Minimize2,
  PanelTop,
  SlidersHorizontal,
} from 'lucide-react';
import { GlassButton, GlassSurface, useHostBridge, useIslandSnapshot } from '@xz-island/plugin-sdk';
import { WALLPAPER_PRESETS } from './WallpaperStage';

export function PreviewDock({
  showMockOfficeWindow,
  onToggleMockOfficeWindow,
  onOpenSettings,
}: {
  showMockOfficeWindow: boolean;
  onToggleMockOfficeWindow: () => void;
  onOpenSettings: () => void;
}): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const bridge = useHostBridge();
  const isNotch = snapshot.settings.displayMode === 'docked-notch';

  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-4 z-40 flex justify-center px-4">
      <GlassSurface
        radiusClassName="rounded-full"
        className="pointer-events-auto flex flex-wrap items-center justify-center gap-1.5 px-3 py-2"
      >
        <div className="flex items-center gap-1 pr-1">
          {WALLPAPER_PRESETS.map((wp) => {
            const active = snapshot.settings.wallpaperId === wp.id;
            return (
              <button
                key={wp.id}
                type="button"
                onClick={() => bridge.updateSettings({ wallpaperId: wp.id })}
                className="rounded-full px-2.5 py-1 text-[11.5px] font-medium transition-colors cursor-pointer"
                style={{
                  backgroundColor: active ? 'var(--xz-accent-soft)' : 'transparent',
                  color: active ? 'var(--xz-accent)' : 'var(--xz-fg-secondary)',
                  border: `1px solid ${active ? 'var(--xz-accent-border)' : 'transparent'}`,
                }}
              >
                {wp.label}
              </button>
            );
          })}
        </div>

        <span className="h-4 w-px" style={{ backgroundColor: 'var(--xz-glass-border)' }} />

        <GlassButton
          variant={isNotch ? 'primary' : 'subtle'}
          onClick={() =>
            bridge.updateSettings({
              displayMode: isNotch ? 'floating-pill' : 'docked-notch',
            })
          }
        >
          <PanelTop className="h-3.5 w-3.5" />
          <span>{isNotch ? '贴顶伪刘海' : '悬浮胶囊'}</span>
        </GlassButton>

        <GlassButton
          variant="subtle"
          onClick={() => bridge.pushSampleNotification()}
        >
          <BellRing className="h-3.5 w-3.5" />
          <span>触发通知</span>
        </GlassButton>

        <GlassButton
          variant={showMockOfficeWindow ? 'primary' : 'subtle'}
          onClick={onToggleMockOfficeWindow}
        >
          <AppWindow className="h-3.5 w-3.5" />
          <span>办公窗口遮挡测试</span>
        </GlassButton>

        <GlassButton
          variant={snapshot.fullscreenActive ? 'primary' : 'subtle'}
          onClick={() => bridge.setFullscreenSimulation(!snapshot.fullscreenActive)}
        >
          {snapshot.fullscreenActive ? (
            <Minimize2 className="h-3.5 w-3.5" />
          ) : (
            <Maximize2 className="h-3.5 w-3.5" />
          )}
          <span>{snapshot.fullscreenActive ? '退出全屏隐身' : '模拟全屏隐身'}</span>
        </GlassButton>

        <GlassButton variant="subtle" onClick={onOpenSettings}>
          <SlidersHorizontal className="h-3.5 w-3.5" />
          <span>设置与插件</span>
        </GlassButton>
      </GlassSurface>
    </div>
  );
}
