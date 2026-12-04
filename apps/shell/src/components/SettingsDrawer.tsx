import React from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { Monitor, PictureInPicture2, ShieldCheck, X } from 'lucide-react';
import {
  GlassButton,
  GlassIconButton,
  GlassSlider,
  GlassSurface,
  useHostBridge,
  useIslandSnapshot,
} from '@xz-island/plugin-sdk';
import { BUILTIN_PLUGINS } from '../plugins/registry';

export function SettingsDrawer({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const bridge = useHostBridge();
  const { settings } = snapshot;

  return (
    <AnimatePresence>
      {open && (
        <div className="fixed inset-0 z-50 flex justify-end">
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={onClose}
            className="fixed inset-0 bg-black/25 backdrop-blur-[2px]"
          />

          <motion.div
            initial={{ x: 380, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            exit={{ x: 380, opacity: 0 }}
            transition={{ type: 'spring', stiffness: 380, damping: 32 }}
            className="relative z-10 m-3 h-[calc(100vh-24px)] w-[368px] max-w-[92vw]"
          >
            <GlassSurface elevated className="flex h-full flex-col p-4">
              <div className="mb-4 flex items-center justify-between">
                <div>
                  <h2 className="text-[15px] font-semibold tracking-tight">XzIsland 控制中心</h2>
                  <p className="text-[11.5px]" style={{ color: 'var(--xz-fg-secondary)' }}>
                    液态玻璃视觉、多屏策略与 L1 插件管理
                  </p>
                </div>
                <GlassIconButton aria-label="关闭设置" onClick={onClose}>
                  <X className="h-4 w-4" />
                </GlassIconButton>
              </div>

              <div className="flex flex-1 flex-col gap-4 overflow-y-auto pr-1">
                {/* Appearance */}
                <section className="flex flex-col gap-2.5">
                  <h3 className="text-[11px] font-semibold uppercase tracking-wider" style={{ color: 'var(--xz-fg-muted)' }}>
                    形态与材质
                  </h3>

                  <div className="grid grid-cols-2 gap-2">
                    <GlassButton
                      variant={settings.displayMode === 'floating-pill' ? 'primary' : 'subtle'}
                      size="md"
                      onClick={() => bridge.updateSettings({ displayMode: 'floating-pill' })}
                    >
                      悬浮胶囊
                    </GlassButton>
                    <GlassButton
                      variant={settings.displayMode === 'docked-notch' ? 'primary' : 'subtle'}
                      size="md"
                      onClick={() => bridge.updateSettings({ displayMode: 'docked-notch' })}
                    >
                      贴顶伪刘海
                    </GlassButton>
                  </div>

                  <div className="grid grid-cols-3 gap-1.5">
                    {(
                      [
                        { id: 'auto', label: '壁纸自适应' },
                        { id: 'dark', label: '深曜玻璃' },
                        { id: 'light', label: '浅雾白' },
                      ] as const
                    ).map((item) => (
                      <GlassButton
                        key={item.id}
                        variant={settings.themeMode === item.id ? 'primary' : 'subtle'}
                        onClick={() => bridge.updateSettings({ themeMode: item.id })}
                      >
                        {item.label}
                      </GlassButton>
                    ))}
                  </div>

                  <div
                    className="rounded-[14px] px-3 py-2.5"
                    style={{
                      backgroundColor: 'var(--xz-control-bg)',
                      border: '1px solid var(--xz-glass-border)',
                    }}
                  >
                    <div className="mb-1 flex items-center justify-between text-[11.5px]">
                      <span>玻璃不透明度</span>
                      <span className="font-mono tabular-nums" style={{ color: 'var(--xz-fg-secondary)' }}>
                        {Math.round(settings.glassOpacity * 100)}%
                      </span>
                    </div>
                    <GlassSlider
                      ariaLabel="玻璃不透明度"
                      min={35}
                      max={90}
                      value={Math.round(settings.glassOpacity * 100)}
                      onChange={(v) => bridge.updateSettings({ glassOpacity: Number((v / 100).toFixed(2)) })}
                    />
                  </div>
                </section>

                {/* Multi-monitor */}
                <section className="flex flex-col gap-2">
                  <h3 className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider" style={{ color: 'var(--xz-fg-muted)' }}>
                    <Monitor className="h-3.5 w-3.5" />
                    <span>多显示器策略</span>
                  </h3>
                  <div className="grid grid-cols-2 gap-2">
                    <GlassButton
                      variant={settings.monitorStrategy === 'primary' ? 'primary' : 'subtle'}
                      onClick={() => bridge.updateSettings({ monitorStrategy: 'primary' })}
                    >
                      仅主显示器
                    </GlassButton>
                    <GlassButton
                      variant={settings.monitorStrategy === 'active' ? 'primary' : 'subtle'}
                      onClick={() => bridge.updateSettings({ monitorStrategy: 'active' })}
                    >
                      跟随当前活跃屏
                    </GlassButton>
                  </div>
                </section>

                {/* L1 Plugins */}
                <section className="flex flex-col gap-2">
                  <h3 className="text-[11px] font-semibold uppercase tracking-wider" style={{ color: 'var(--xz-fg-muted)' }}>
                    已加载 L1 插件 ({settings.enabledPluginIds.length}/{BUILTIN_PLUGINS.length})
                  </h3>

                  <div className="flex flex-col gap-2">
                    {BUILTIN_PLUGINS.map((plugin) => {
                      const enabled = settings.enabledPluginIds.includes(plugin.manifest.id);
                      const hasWidget = snapshot.widgets.some((w) => w.pluginId === plugin.manifest.id);

                      return (
                        <div
                          key={plugin.manifest.id}
                          className="flex flex-col gap-2 rounded-[16px] p-3"
                          style={{
                            backgroundColor: 'var(--xz-control-bg)',
                            border: '1px solid var(--xz-glass-border)',
                          }}
                        >
                          <div className="flex items-start justify-between gap-2">
                            <div className="min-w-0">
                              <p className="text-[13px] font-semibold">{plugin.manifest.name}</p>
                              <p className="text-[11px] leading-snug" style={{ color: 'var(--xz-fg-secondary)' }}>
                                {plugin.manifest.description}
                              </p>
                            </div>
                            <GlassButton
                              variant={enabled ? 'primary' : 'subtle'}
                              onClick={() => bridge.togglePluginEnabled(plugin.manifest.id)}
                            >
                              {enabled ? '已启用' : '已停用'}
                            </GlassButton>
                          </div>

                          <div className="flex items-center justify-between gap-2">
                            <div className="flex flex-wrap items-center gap-1">
                              <ShieldCheck className="h-3 w-3 text-[#3B82F6]" />
                              {plugin.manifest.permissions.map((perm) => (
                                <span
                                  key={perm}
                                  className="rounded-full px-1.5 py-0.5 text-[10px] font-mono"
                                  style={{
                                    backgroundColor: 'rgba(59, 130, 246, 0.1)',
                                    color: 'var(--xz-fg-secondary)',
                                  }}
                                >
                                  {perm}
                                </span>
                              ))}
                            </div>

                            {plugin.manifest.surfaces.floatingWidget?.enabled && enabled && (
                              <GlassIconButton
                                active={hasWidget}
                                title={hasWidget ? '已打开独立悬浮窗' : '打开桌面独立悬浮窗'}
                                aria-label="打开独立悬浮窗"
                                onClick={() => bridge.spawnWidget(plugin.manifest.id, plugin.manifest)}
                              >
                                <PictureInPicture2 className="h-3.5 w-3.5" />
                              </GlassIconButton>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </section>
              </div>
            </GlassSurface>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
