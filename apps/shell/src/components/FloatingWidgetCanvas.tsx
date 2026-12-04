import React, { useRef, useState } from 'react';
import {
  ArrowUpToLine,
  ChevronDown,
  ChevronUp,
  GripHorizontal,
  Layers,
  X,
} from 'lucide-react';
import type { WidgetInstanceState } from '@xz-island/contract';
import { GlassIconButton, GlassSurface, useHostBridge, useIslandSnapshot } from '@xz-island/plugin-sdk';
import { PLUGIN_MAP } from '../plugins/registry';

interface DragSession {
  instanceId: string;
  startX: number;
  startY: number;
  origX: number;
  origY: number;
  width: number;
}

function FloatingWidgetCard({
  widget,
  onStartDrag,
}: {
  widget: WidgetInstanceState;
  onStartDrag: (e: React.PointerEvent, widget: WidgetInstanceState) => void;
}) {
  const bridge = useHostBridge();
  const snapshot = useIslandSnapshot();
  const plugin = PLUGIN_MAP.get(widget.pluginId);
  if (!plugin || !snapshot.settings.enabledPluginIds.includes(widget.pluginId)) {
    return null;
  }

  const isTop = widget.layerMode === 'always-on-top';
  const ambientHex = widget.pluginId === 'com.xzisland.media' ? snapshot.media.accentHex : undefined;

  return (
    <div
      style={{
        left: widget.x,
        top: widget.y,
        width: widget.width,
        zIndex: isTop ? 30 : 10,
      }}
      className="fixed transition-[box-shadow] duration-200"
    >
      <GlassSurface ambientHex={ambientHex} ambientStrength={0.18} className="p-3.5">
        {/* Subtle handle + single-window layer toggle */}
        <div
          onPointerDown={(e) => onStartDrag(e, widget)}
          className="mb-2.5 flex cursor-grab items-center justify-between gap-2 active:cursor-grabbing"
        >
          <div className="flex min-w-0 items-center gap-1.5">
            <GripHorizontal className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--xz-fg-muted)' }} />
            <span className="truncate text-[11.5px] font-semibold" style={{ color: 'var(--xz-fg-secondary)' }}>
              {widget.title}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1" onPointerDown={(e) => e.stopPropagation()}>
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
              {widget.collapsed ? <ChevronDown className="h-3 w-3" /> : <ChevronUp className="h-3 w-3" />}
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

export function FloatingWidgetCanvas({
  showMockOfficeWindow,
}: {
  showMockOfficeWindow: boolean;
}): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const bridge = useHostBridge();
  const dragRef = useRef<DragSession | null>(null);
  const [, setDraggingId] = useState<string | null>(null);

  const handleStartDrag = (e: React.PointerEvent, widget: WidgetInstanceState) => {
    if (e.button !== 0) return;
    dragRef.current = {
      instanceId: widget.instanceId,
      startX: e.clientX,
      startY: e.clientY,
      origX: widget.x,
      origY: widget.y,
      width: widget.width,
    };
    setDraggingId(widget.instanceId);

    const onMove = (ev: PointerEvent) => {
      const curr = dragRef.current;
      if (!curr) return;
      const maxX = Math.max(16, window.innerWidth - curr.width - 16);
      const maxY = Math.max(64, window.innerHeight - 120);
      const nextX = Math.max(12, Math.min(maxX, curr.origX + (ev.clientX - curr.startX)));
      const nextY = Math.max(64, Math.min(maxY, curr.origY + (ev.clientY - curr.startY)));
      bridge.updateWidgetPosition(curr.instanceId, Math.round(nextX), Math.round(nextY));
    };

    const onUp = () => {
      dragRef.current = null;
      setDraggingId(null);
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  return (
    <>
      {/* Optional Mock Office Window at z-index 20 to prove desktop (10) vs always-on-top (30) layering */}
      {showMockOfficeWindow && (
        <div
          className="fixed left-1/2 top-1/2 z-20 w-[640px] max-w-[82vw] -translate-x-1/2 -translate-y-1/2 rounded-[18px] p-5 shadow-2xl transition-all"
          style={{
            backgroundColor:
              snapshot.glassTone === 'dark' ? 'rgba(28, 33, 44, 0.94)' : 'rgba(255, 255, 255, 0.94)',
            border: '1px solid var(--xz-glass-border)',
            color: 'var(--xz-fg-primary)',
          }}
        >
          <div className="mb-3 flex items-center justify-between border-b pb-2.5" style={{ borderColor: 'var(--xz-glass-border)' }}>
            <div className="flex items-center gap-2">
              <span className="h-2.5 w-2.5 rounded-full bg-rose-400/80" />
              <span className="h-2.5 w-2.5 rounded-full bg-amber-400/80" />
              <span className="h-2.5 w-2.5 rounded-full bg-emerald-400/80" />
              <span className="ml-2 text-[12px] font-semibold">
                模拟办公窗口 (z-index: 20) — 层级隔离验证窗口
              </span>
            </div>
            <span className="text-[11px] font-mono" style={{ color: 'var(--xz-fg-muted)' }}>
              Desktop(10) &lt; Window(20) &lt; Topmost(30)
            </span>
          </div>
          <p className="text-[12.5px] leading-relaxed" style={{ color: 'var(--xz-fg-secondary)' }}>
            将任意独立悬浮窗拖动到本窗口重叠区域即可实时验证层级策略：设置为「贴桌面层」的小组件会退到办公窗口后方绝不遮挡正文；设置为「始终置顶」的小组件会浮在办公窗口最前方。
          </p>
          <div className="mt-4 grid grid-cols-2 gap-3 text-[11.5px]" style={{ color: 'var(--xz-fg-muted)' }}>
            <div className="rounded-[12px] p-3" style={{ backgroundColor: 'var(--xz-control-bg)' }}>
              <p className="font-semibold" style={{ color: 'var(--xz-fg-primary)' }}>
                贴桌面层 (Desktop Layer)
              </p>
              <p className="mt-1">类似 macOS 桌面小组件，专注办公时不挡视线，Win+D 仍保持贴桌面。</p>
            </div>
            <div className="rounded-[12px] p-3" style={{ backgroundColor: 'var(--xz-control-bg)' }}>
              <p className="font-semibold" style={{ color: 'var(--xz-fg-primary)' }}>
                始终置顶 (Always on Top)
              </p>
              <p className="mt-1">适合快捷剪贴板、实时歌词、盯盘或 AI 辅助悬浮面板。</p>
            </div>
          </div>
        </div>
      )}

      {snapshot.widgets.map((widget) => (
        <FloatingWidgetCard key={widget.instanceId} widget={widget} onStartDrag={handleStartDrag} />
      ))}
    </>
  );
}
