import React, { useEffect, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { ChevronUp, Activity, Bell, Clipboard, Disc3, SlidersHorizontal } from 'lucide-react';
import { resolveActiveIslandSurface } from '@xz-island/contract';
import { GlassIconButton, useHostBridge, useIslandSnapshot } from '@xz-island/plugin-sdk';
import { BUILTIN_PLUGINS, PLUGIN_MAP } from '../plugins/registry';

const SPRING_MORPH = {
  type: 'spring' as const,
  stiffness: 420,
  damping: 32,
  mass: 0.85,
};

const PLUGIN_SHORT_LABELS: Record<string, string> = {
  'com.xzisland.media': '媒体',
  'com.xzisland.system': '系统',
  'com.xzisland.notifications': '通知',
  'com.xzisland.quick-deck': '快捷卡',
};

function getPluginShortLabel(pluginId: string, fullName: string): string {
  return PLUGIN_SHORT_LABELS[pluginId] ?? fullName;
}

function PluginTabIcon({ pluginId }: { pluginId: string }) {
  if (pluginId === 'com.xzisland.media') return <Disc3 className="h-3.5 w-3.5" />;
  if (pluginId === 'com.xzisland.system') return <Activity className="h-3.5 w-3.5" />;
  if (pluginId === 'com.xzisland.notifications') return <Bell className="h-3.5 w-3.5" />;
  return <Clipboard className="h-3.5 w-3.5" />;
}

function NotchEar({ side, fill }: { side: 'left' | 'right'; fill: string }) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 14 14"
      className={`pointer-events-none shrink-0 ${side === 'left' ? '' : '-scale-x-100'}`}
      aria-hidden="true"
    >
      <path d="M14 0 L0 0 C7.732 0 14 6.268 14 14 Z" fill={fill} />
    </svg>
  );
}

export function IslandHost({
  onOpenSettings,
}: {
  onOpenSettings?: () => void;
} = {}): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const bridge = useHostBridge();
  const capsuleRef = useRef<HTMLDivElement | null>(null);
  const geometryVersionRef = useRef(0);
  const [clockText, setClockText] = useState(() =>
    new Date().toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false }),
  );

  useEffect(() => {
    const id = window.setInterval(() => {
      setClockText(
        new Date().toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit', hour12: false }),
      );
    }, 15_000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    const el = capsuleRef.current;
    if (!el || !bridge.reportIslandHitRect) return;

    const emitRect = () => {
      const rect = el.getBoundingClientRect();
      geometryVersionRef.current += 1;
      bridge.reportIslandHitRect?.({
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        width: Math.round(rect.width),
        height: Math.round(rect.height),
        dpr: window.devicePixelRatio || 1,
        geometryVersion: geometryVersionRef.current,
      });
    };

    emitRect();
    const ro = new ResizeObserver(emitRect);
    ro.observe(el);
    window.addEventListener('resize', emitRect);
    return () => {
      ro.disconnect();
      window.removeEventListener('resize', emitRect);
    };
  }, [bridge, snapshot.islandState, snapshot.settings.displayMode, snapshot.fullscreenActive]);

  const resolution = resolveActiveIslandSurface(snapshot);
  const activePlugin = PLUGIN_MAP.get(resolution.pluginId) ?? BUILTIN_PLUGINS[0];
  const isNotch = snapshot.settings.displayMode === 'docked-notch';
  const isExpanded = resolution.effectiveState === 'expanded';
  const isToast = resolution.effectiveState === 'toast';
  const isIdle = resolution.effectiveState === 'idle';

  const targetWidth = isExpanded
    ? Math.max(416, activePlugin?.manifest.surfaces.islandExpanded?.width ?? 416)
    : isToast
      ? 296
      : isIdle
        ? 136
        : activePlugin?.manifest.surfaces.islandCompact?.minWidth ?? 224;

  const borderRadius = isNotch
    ? isExpanded
      ? '0px 0px 26px 26px'
      : '0px 0px 20px 20px'
    : isExpanded
      ? '28px'
      : '999px';

  const ambientHex =
    snapshot.media.isPlaying && (resolution.pluginId === 'com.xzisland.media' || isExpanded)
      ? snapshot.media.accentHex
      : undefined;

  const ambientGradient = ambientHex
    ? `radial-gradient(110% 95% at 18% 0%, ${ambientHex}33, transparent 62%)`
    : undefined;

  const enabledPlugins = BUILTIN_PLUGINS.filter((p) =>
    snapshot.settings.enabledPluginIds.includes(p.manifest.id),
  );

  return (
    <div className="pointer-events-none fixed inset-x-0 top-0 z-40 flex justify-center">
      <motion.div
        initial={false}
        animate={{
          y: snapshot.fullscreenActive ? -96 : isNotch ? 0 : 10,
          opacity: snapshot.fullscreenActive ? 0 : 1,
        }}
        transition={SPRING_MORPH}
        className="pointer-events-auto flex items-start"
      >
        {isNotch && <NotchEar side="left" fill="var(--xz-notch-fill)" />}

        <motion.div
          ref={capsuleRef}
          layout
          transition={SPRING_MORPH}
          onClick={() => {
            if (isToast) {
              bridge.setIslandState('expanded', 'com.xzisland.notifications');
              return;
            }
            if (!isExpanded) {
              bridge.setIslandState('expanded', resolution.pluginId);
            }
          }}
          style={{
            width: targetWidth,
            borderRadius,
            backgroundColor: isNotch ? 'var(--xz-notch-fill)' : 'var(--xz-glass-bg)',
            backgroundImage: ambientGradient,
            backdropFilter: 'blur(28px) saturate(180%)',
            WebkitBackdropFilter: 'blur(28px) saturate(180%)',
            border: isNotch ? '1px solid var(--xz-glass-border)' : '1px solid var(--xz-glass-border)',
            borderTopWidth: isNotch ? 0 : 1,
            boxShadow: 'var(--xz-glass-shadow), inset 0 1px 0 var(--xz-glass-specular)',
            color: 'var(--xz-fg-primary)',
          }}
          className={`relative overflow-hidden ${!isExpanded ? 'cursor-pointer' : ''}`}
        >
          <AnimatePresence mode="wait" initial={false}>
            {isExpanded ? (
              <motion.div
                key={`expanded-${resolution.pluginId}`}
                initial={{ opacity: 0, scale: 0.98 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.98 }}
                transition={{ duration: 0.16, delay: 0.03 }}
                className="flex flex-col gap-3 p-3.5"
              >
                {/* Top switcher strip */}
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
                    {enabledPlugins.map((p) => {
                      const active = p.manifest.id === resolution.pluginId;
                      return (
                        <button
                          key={p.manifest.id}
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            bridge.setIslandState('expanded', p.manifest.id);
                          }}
                          className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-1 text-[11px] font-medium transition-colors cursor-pointer"
                          style={{
                            backgroundColor: active ? 'var(--xz-accent-soft)' : 'transparent',
                            color: active ? 'var(--xz-accent)' : 'var(--xz-fg-secondary)',
                            border: `1px solid ${active ? 'var(--xz-accent-border)' : 'transparent'}`,
                          }}
                        >
                          <PluginTabIcon pluginId={p.manifest.id} />
                          <span>{getPluginShortLabel(p.manifest.id, p.manifest.name)}</span>
                        </button>
                      );
                    })}
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {onOpenSettings && (
                      <GlassIconButton
                        aria-label="打开设置"
                        title="设置与插件管理"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpenSettings();
                        }}
                      >
                        <SlidersHorizontal className="h-3.5 w-3.5" />
                      </GlassIconButton>
                    )}
                    <GlassIconButton
                      aria-label="收起灵动岛"
                      title="收起为紧凑胶囊"
                      onClick={(e) => {
                        e.stopPropagation();
                        bridge.setIslandState('compact');
                      }}
                    >
                      <ChevronUp className="h-3.5 w-3.5" />
                    </GlassIconButton>
                  </div>
                </div>

                {/* Active plugin expanded surface */}
                <div>
                  {activePlugin?.renderExpanded?.({ manifest: activePlugin.manifest })}
                </div>
              </motion.div>
            ) : isIdle ? (
              <motion.div
                key="idle-pill"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.14 }}
                className="flex h-8 items-center justify-between px-3.5 text-[11.5px] font-mono tabular-nums"
              >
                <span className="flex items-center gap-1.5">
                  <span className="h-1.5 w-1.5 rounded-full bg-[#3B82F6]" />
                  <span>XzIsland</span>
                </span>
                <span style={{ color: 'var(--xz-fg-secondary)' }}>{clockText}</span>
              </motion.div>
            ) : (
              <motion.div
                key={`compact-${resolution.pluginId}-${isToast ? 'toast' : 'norm'}`}
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.14 }}
                className="flex h-9 items-center px-2.5"
              >
                {activePlugin?.renderCompact?.({ manifest: activePlugin.manifest })}
              </motion.div>
            )}
          </AnimatePresence>
        </motion.div>

        {isNotch && <NotchEar side="right" fill="var(--xz-notch-fill)" />}
      </motion.div>
    </div>
  );
}
