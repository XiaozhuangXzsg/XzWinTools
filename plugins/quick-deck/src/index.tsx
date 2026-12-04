import React, { useEffect, useState } from 'react';
import {
  Check,
  Clipboard,
  CloudSun,
  Copy,
  Globe,
  PictureInPicture2,
  Play,
  Plus,
  RotateCcw,
  Timer,
} from 'lucide-react';
import type { PluginManifest } from '@xz-island/contract';
import { validateWebEmbedUrl } from '@xz-island/contract';
import {
  GlassButton,
  GlassIconButton,
  ProgressRing,
  definePlugin,
  useHostBridge,
  useIslandSnapshot,
  useWidgetActions,
} from '@xz-island/plugin-sdk';
import rawManifest from '../manifest.json';

const manifest = rawManifest as PluginManifest;

type DeckMode = 'clipboard' | 'pomodoro' | 'weather' | 'web-embed';

function QuickDeckCompact(): React.ReactElement {
  const { clipboard } = useIslandSnapshot();
  return (
    <div className="flex w-full items-center justify-between gap-2 px-1 text-[12px]">
      <span className="flex items-center gap-1.5 font-medium">
        <Clipboard className="h-3.5 w-3.5 text-[#3B82F6]" />
        <span>快捷卡</span>
      </span>
      <span
        className="rounded-full px-1.5 py-0.5 text-[10.5px] font-mono tabular-nums"
        style={{
          backgroundColor: 'var(--xz-control-bg)',
          color: 'var(--xz-fg-secondary)',
        }}
      >
        {clipboard.length}
      </span>
    </div>
  );
}

function PomodoroCard(): React.ReactElement {
  const totalSec = 25 * 60;
  const [secondsLeft, setSecondsLeft] = useState(25 * 60);
  const [running, setRunning] = useState(false);

  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => {
      setSecondsLeft((prev) => (prev > 0 ? prev - 1 : 0));
    }, 1000);
    return () => window.clearInterval(id);
  }, [running]);

  const mins = Math.floor(secondsLeft / 60);
  const secs = secondsLeft % 60;
  const pct = ((totalSec - secondsLeft) / totalSec) * 100;

  return (
    <div
      className="flex items-center justify-between rounded-[14px] px-3.5 py-3"
      style={{
        backgroundColor: 'var(--xz-control-bg)',
        border: '1px solid var(--xz-glass-border)',
      }}
    >
      <div className="flex items-center gap-3">
        <ProgressRing percent={pct} size={40} strokeWidth={3} />
        <div>
          <p className="text-[11px]" style={{ color: 'var(--xz-fg-muted)' }}>
            深度专注计时器
          </p>
          <p className="text-[20px] font-semibold font-mono tabular-nums leading-tight">
            {String(mins).padStart(2, '0')}:{String(secs).padStart(2, '0')}
          </p>
        </div>
      </div>
      <div className="flex items-center gap-1.5" onPointerDown={(e) => e.stopPropagation()}>
        <GlassButton variant={running ? 'subtle' : 'primary'} onClick={() => setRunning((r) => !r)}>
          <Play className="h-3 w-3" />
          <span>{running ? '暂停' : '开始'}</span>
        </GlassButton>
        <GlassIconButton
          aria-label="重置计时"
          onClick={() => {
            setRunning(false);
            setSecondsLeft(totalSec);
          }}
        >
          <RotateCcw className="h-3.5 w-3.5" />
        </GlassIconButton>
      </div>
    </div>
  );
}

function WeatherCard(): React.ReactElement {
  return (
    <div
      className="flex items-center justify-between rounded-[14px] px-3.5 py-3"
      style={{
        backgroundColor: 'var(--xz-control-bg)',
        border: '1px solid var(--xz-glass-border)',
      }}
    >
      <div className="flex items-center gap-3">
        <div
          className="flex h-10 w-10 items-center justify-center rounded-[12px]"
          style={{ backgroundColor: 'var(--xz-accent-soft)' }}
        >
          <CloudSun className="h-5 w-5 text-[#3B82F6]" />
        </div>
        <div>
          <p className="text-[12px] font-semibold">本地天气卡片模板</p>
          <p className="text-[11px]" style={{ color: 'var(--xz-fg-secondary)' }}>
            微风晴朗 · 适宜桌面常驻
          </p>
        </div>
      </div>
      <div className="text-right font-mono tabular-nums">
        <p className="text-[20px] font-semibold leading-tight">22°</p>
        <p className="text-[10.5px]" style={{ color: 'var(--xz-fg-muted)' }}>
          16° / 25°
        </p>
      </div>
    </div>
  );
}

function WebEmbedCard(): React.ReactElement {
  const [urlInput, setUrlInput] = useState('https://example.com');
  const [activeUrl, setActiveUrl] = useState<string | null>(null);
  const [urlError, setUrlError] = useState<string | null>(null);

  return (
    <div className="flex flex-col gap-2" onPointerDown={(e) => e.stopPropagation()}>
      <div className="flex items-center gap-1.5">
        <input
          type="url"
          value={urlInput}
          onChange={(e) => {
            setUrlInput(e.target.value);
            if (urlError) setUrlError(null);
          }}
          placeholder="输入 https:// 公开网页小组件地址"
          className="h-7 flex-1 rounded-full px-3 text-[11.5px] outline-none"
          style={{
            backgroundColor: 'var(--xz-control-bg)',
            border: '1px solid var(--xz-glass-border)',
            color: 'var(--xz-fg-primary)',
          }}
        />
        <GlassButton
          variant="primary"
          onClick={() => {
            const check = validateWebEmbedUrl(urlInput);
            if (!check.valid || !check.normalizedUrl) {
              setUrlError(check.reason ?? '地址无效');
              return;
            }
            setUrlError(null);
            setActiveUrl(check.normalizedUrl);
          }}
        >
          加载
        </GlassButton>
      </div>
      {urlError && (
        <p className="px-2 text-[10.5px] text-rose-400">{urlError}</p>
      )}
      {activeUrl ? (
        <iframe
          title="通用网页卡片预览"
          src={activeUrl}
          sandbox="allow-scripts"
          referrerPolicy="no-referrer"
          className="h-[92px] w-full rounded-[12px] border"
          style={{ borderColor: 'var(--xz-glass-border)', backgroundColor: 'rgba(255,255,255,0.04)' }}
        />
      ) : (
        <div
          className="flex h-[84px] flex-col items-center justify-center gap-1 rounded-[12px] px-3 text-center text-[11.5px]"
          style={{
            backgroundColor: 'var(--xz-control-bg)',
            border: '1px dashed var(--xz-glass-border)',
            color: 'var(--xz-fg-secondary)',
          }}
        >
          <Globe className="h-4 w-4 text-[#3B82F6]" />
          <span>通用网页卡片包装器（严格 HTTPS 沙箱）：支持嵌入天气/日程/AI 工具</span>
        </div>
      )}
    </div>
  );
}

function QuickDeckBody({ showDetach }: { showDetach: boolean }): React.ReactElement {
  const { clipboard } = useIslandSnapshot();
  const bridge = useHostBridge();
  const { spawnWidget } = useWidgetActions();
  const [mode, setMode] = useState<DeckMode>('clipboard');
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const handleCopy = async (id: string) => {
    await bridge.copyClipboardEntry(id);
    setCopiedId(id);
    window.setTimeout(() => setCopiedId((curr) => (curr === id ? null : curr)), 1200);
  };

  const tabs: Array<{ id: DeckMode; label: string; icon: React.ReactNode }> = [
    { id: 'clipboard', label: '剪贴板', icon: <Clipboard className="h-3 w-3" /> },
    { id: 'pomodoro', label: '番茄钟', icon: <Timer className="h-3 w-3" /> },
    { id: 'weather', label: '天气', icon: <CloudSun className="h-3 w-3" /> },
    { id: 'web-embed', label: '网页', icon: <Globe className="h-3 w-3" /> },
  ];

  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1" onPointerDown={(e) => e.stopPropagation()}>
          {tabs.map((tab) => {
            const active = mode === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setMode(tab.id)}
                className="inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium transition-colors cursor-pointer"
                style={{
                  backgroundColor: active ? 'var(--xz-accent-soft)' : 'transparent',
                  color: active ? 'var(--xz-accent)' : 'var(--xz-fg-secondary)',
                  border: `1px solid ${active ? 'var(--xz-accent-border)' : 'transparent'}`,
                }}
              >
                {tab.icon}
                <span>{tab.label}</span>
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1" onPointerDown={(e) => e.stopPropagation()}>
          {mode === 'clipboard' && (
            <GlassIconButton
              title="新增模拟剪贴板记录"
              aria-label="新增剪贴板记录"
              onClick={() =>
                bridge.addClipboardEntry(
                  `cargo clippy --all-targets -- -D warnings #${clipboard.length + 1}`,
                  'Windows Terminal',
                )
              }
            >
              <Plus className="h-3.5 w-3.5" />
            </GlassIconButton>
          )}
          {showDetach && (
            <GlassIconButton
              title="拆出为桌面独立悬浮窗"
              aria-label="拆出快捷卡悬浮窗"
              onClick={() => spawnWidget(manifest.id, manifest)}
            >
              <PictureInPicture2 className="h-3.5 w-3.5" />
            </GlassIconButton>
          )}
        </div>
      </div>

      {mode === 'clipboard' && (
        <div className="flex max-h-[126px] flex-col gap-1.5 overflow-y-auto pr-0.5">
          {clipboard.slice(0, 4).map((entry) => {
            const isCopied = copiedId === entry.id;
            return (
              <button
                key={entry.id}
                type="button"
                onPointerDown={(e) => e.stopPropagation()}
                onClick={() => void handleCopy(entry.id)}
                className="flex items-center justify-between gap-2 rounded-[12px] px-2.5 py-1.5 text-left transition-colors hover:brightness-110 cursor-pointer"
                style={{
                  backgroundColor: 'var(--xz-control-bg)',
                  border: '1px solid var(--xz-glass-border)',
                }}
              >
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[11.5px] font-mono">{entry.text}</p>
                  <p className="text-[10px]" style={{ color: 'var(--xz-fg-muted)' }}>
                    {entry.sourceApp}
                  </p>
                </div>
                <span style={{ color: isCopied ? 'var(--xz-accent)' : 'var(--xz-fg-muted)' }}>
                  {isCopied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
                </span>
              </button>
            );
          })}
        </div>
      )}

      {mode === 'pomodoro' && <PomodoroCard />}
      {mode === 'weather' && <WeatherCard />}
      {mode === 'web-embed' && <WebEmbedCard />}
    </div>
  );
}

export const quickDeckPlugin = definePlugin({
  manifest,
  renderCompact: () => <QuickDeckCompact />,
  renderExpanded: () => <QuickDeckBody showDetach={true} />,
  renderWidget: () => <QuickDeckBody showDetach={false} />,
});
