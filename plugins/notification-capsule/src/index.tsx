import React from 'react';
import {
  Bell,
  BellOff,
  Check,
  Download,
  Mail,
  MessageSquare,
  PictureInPicture2,
  Trash2,
} from 'lucide-react';
import type { NotificationItem, PluginManifest } from '@xz-island/contract';
import {
  GlassButton,
  GlassIconButton,
  definePlugin,
  useHostBridge,
  useIslandSnapshot,
  useWidgetActions,
} from '@xz-island/plugin-sdk';
import rawManifest from '../manifest.json';

const manifest = rawManifest as PluginManifest;

function NotificationAppIcon({ appId }: { appId: string }) {
  if (appId === 'wechat') return <MessageSquare className="h-3.5 w-3.5 text-[#3B82F6]" />;
  if (appId === 'download') return <Download className="h-3.5 w-3.5 text-[#3B82F6]" />;
  if (appId === 'mail') return <Mail className="h-3.5 w-3.5 text-[#3B82F6]" />;
  return <Bell className="h-3.5 w-3.5 text-[#3B82F6]" />;
}

function formatAgo(ts: number): string {
  const diffSec = Math.max(1, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return `${diffSec}s`;
  return `${Math.floor(diffSec / 60)}m`;
}

function NotificationCompact(): React.ReactElement {
  const { activeToast, notifications } = useIslandSnapshot();
  const target: NotificationItem | undefined = activeToast ?? notifications[0];

  if (!target) {
    return (
      <div className="flex w-full items-center justify-between gap-2 px-1 text-[12px]">
        <span className="flex items-center gap-1.5">
          <Bell className="h-3.5 w-3.5 text-[#3B82F6]" />
          <span>暂无新通知</span>
        </span>
      </div>
    );
  }

  return (
    <div className="flex w-full items-center justify-between gap-2.5 px-1">
      <div className="flex min-w-0 items-center gap-2">
        <span
          className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full"
          style={{ backgroundColor: 'var(--xz-accent-soft)' }}
        >
          <NotificationAppIcon appId={target.appId} />
        </span>
        <span className="truncate text-[12px] font-medium">
          {target.appName} · {target.title}
        </span>
      </div>
      <span className="shrink-0 text-[10.5px] font-mono tabular-nums" style={{ color: 'var(--xz-fg-muted)' }}>
        {formatAgo(target.timestampMs)}
      </span>
    </div>
  );
}

function NotificationListBody({ showDetach }: { showDetach: boolean }): React.ReactElement {
  const { notifications } = useIslandSnapshot();
  const bridge = useHostBridge();
  const { spawnWidget } = useWidgetActions();

  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center justify-between">
        <span className="text-[12px] font-semibold">
          通知队列 ({notifications.filter((n) => !n.read).length} 未读)
        </span>
        <div className="flex items-center gap-1.5" onPointerDown={(e) => e.stopPropagation()}>
          <GlassButton onClick={() => bridge.pushSampleNotification()}>模拟通知</GlassButton>
          {notifications.length > 0 && (
            <GlassIconButton
              aria-label="清空通知"
              title="清空全部通知"
              onClick={() => bridge.clearNotifications()}
            >
              <Trash2 className="h-3.5 w-3.5" />
            </GlassIconButton>
          )}
          {showDetach && (
            <GlassIconButton
              aria-label="拆出通知悬浮窗"
              title="拆出桌面独立悬浮窗"
              onClick={() => spawnWidget(manifest.id, manifest)}
            >
              <PictureInPicture2 className="h-3.5 w-3.5" />
            </GlassIconButton>
          )}
        </div>
      </div>

      {notifications.length === 0 ? (
        <div
          className="rounded-[14px] px-3 py-4 text-center text-[12px]"
          style={{
            backgroundColor: 'var(--xz-control-bg)',
            color: 'var(--xz-fg-muted)',
          }}
        >
          当前无系统通知，点击上方「模拟通知」可触发灵动岛 Toast 弹出。
        </div>
      ) : (
        <div className="flex max-h-[120px] flex-col gap-1.5 overflow-y-auto pr-0.5">
          {notifications.slice(0, 4).map((item) => (
            <div
              key={item.id}
              className="flex items-start justify-between gap-2 rounded-[14px] px-2.5 py-2"
              style={{
                backgroundColor: 'var(--xz-control-bg)',
                border: '1px solid var(--xz-glass-border)',
                opacity: item.read ? 0.65 : 1,
              }}
            >
              <div className="mt-0.5 shrink-0">
                <NotificationAppIcon appId={item.appId} />
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="truncate text-[12px] font-semibold">{item.title}</span>
                  <span className="text-[10px] font-mono tabular-nums" style={{ color: 'var(--xz-fg-muted)' }}>
                    {item.appName}
                  </span>
                </div>
                <p className="truncate text-[11.5px]" style={{ color: 'var(--xz-fg-secondary)' }}>
                  {item.body}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-1" onPointerDown={(e) => e.stopPropagation()}>
                {!item.read && (
                  <GlassIconButton
                    aria-label="标为已读"
                    onClick={() => bridge.markNotificationRead(item.id)}
                  >
                    <Check className="h-3 w-3" />
                  </GlassIconButton>
                )}
                <GlassIconButton
                  aria-label="静音该应用"
                  title="静音该应用通知"
                  onClick={() => bridge.muteNotificationApp(item.appId)}
                >
                  <BellOff className="h-3 w-3" />
                </GlassIconButton>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export const notificationCapsulePlugin = definePlugin({
  manifest,
  renderCompact: () => <NotificationCompact />,
  renderExpanded: () => <NotificationListBody showDetach={true} />,
  renderWidget: () => <NotificationListBody showDetach={false} />,
});
