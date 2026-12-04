import React from 'react';
import {
  Activity,
  ArrowDown,
  Cpu,
  HardDrive,
  Moon,
  PictureInPicture2,
  Volume2,
  VolumeX,
} from 'lucide-react';
import type { PluginManifest } from '@xz-island/contract';
import {
  GlassButton,
  GlassIconButton,
  GlassSlider,
  definePlugin,
  useHostBridge,
  useIslandSnapshot,
  useWidgetActions,
} from '@xz-island/plugin-sdk';
import rawManifest from '../manifest.json';

const manifest = rawManifest as PluginManifest;

function SystemCompact(): React.ReactElement {
  const { systemStats, audio } = useIslandSnapshot();
  return (
    <div className="flex w-full items-center justify-between gap-3 px-1 text-[11.5px] font-mono tabular-nums">
      <span className="flex items-center gap-1.5">
        <Cpu className="h-3.5 w-3.5 text-[#3B82F6]" />
        <span>{Math.round(systemStats.cpuPercent)}%</span>
      </span>
      <span className="flex items-center gap-1" style={{ color: 'var(--xz-fg-secondary)' }}>
        <ArrowDown className="h-3 w-3" />
        <span>{systemStats.downloadMbps.toFixed(1)}M</span>
      </span>
      <span className="flex items-center" style={{ color: 'var(--xz-fg-muted)' }}>
        {audio.muted ? <VolumeX className="h-3.5 w-3.5" /> : <Volume2 className="h-3.5 w-3.5" />}
      </span>
    </div>
  );
}

function MetricPill({
  icon,
  label,
  value,
}: {
  icon: React.ReactNode;
  label: string;
  value: string;
}) {
  return (
    <div
      className="flex flex-1 flex-col gap-0.5 rounded-[14px] px-2.5 py-2"
      style={{
        backgroundColor: 'var(--xz-control-bg)',
        border: '1px solid var(--xz-glass-border)',
      }}
    >
      <span className="flex items-center gap-1 text-[10.5px]" style={{ color: 'var(--xz-fg-muted)' }}>
        {icon}
        {label}
      </span>
      <span className="text-[13px] font-semibold font-mono tabular-nums">{value}</span>
    </div>
  );
}

function SystemBody({ showDetach }: { showDetach: boolean }): React.ReactElement {
  const { systemStats, audio } = useIslandSnapshot();
  const bridge = useHostBridge();
  const { spawnWidget } = useWidgetActions();

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <MetricPill
          icon={<Cpu className="h-3 w-3 text-[#3B82F6]" />}
          label="CPU"
          value={`${Math.round(systemStats.cpuPercent)}%`}
        />
        <MetricPill
          icon={<HardDrive className="h-3 w-3 text-[#3B82F6]" />}
          label="内存"
          value={`${systemStats.memoryUsedGb.toFixed(1)}G`}
        />
        <MetricPill
          icon={<Activity className="h-3 w-3 text-[#3B82F6]" />}
          label="下行"
          value={`${systemStats.downloadMbps.toFixed(1)}M`}
        />
        {showDetach && (
          <GlassIconButton
            title="拆出系统监视悬浮窗"
            aria-label="拆出系统悬浮窗"
            onClick={() => spawnWidget(manifest.id, manifest)}
          >
            <PictureInPicture2 className="h-3.5 w-3.5" />
          </GlassIconButton>
        )}
      </div>

      <div className="flex items-center gap-2.5" onPointerDown={(e) => e.stopPropagation()}>
        <GlassIconButton
          active={audio.muted}
          aria-label={audio.muted ? '取消静音' : '静音'}
          onClick={() => bridge.toggleMute()}
        >
          {audio.muted ? <VolumeX className="h-3.5 w-3.5" /> : <Volume2 className="h-3.5 w-3.5" />}
        </GlassIconButton>
        <div className="flex-1">
          <GlassSlider
            ariaLabel="系统主音量"
            value={audio.muted ? 0 : audio.volumePercent}
            min={0}
            max={100}
            onChange={(val) => bridge.setVolume(val)}
          />
        </div>
        <span
          className="w-8 text-right text-[11px] font-mono tabular-nums"
          style={{ color: 'var(--xz-fg-secondary)' }}
        >
          {audio.muted ? '0%' : `${audio.volumePercent}%`}
        </span>
        <GlassButton
          variant={audio.focusMode ? 'primary' : 'subtle'}
          onClick={() => bridge.toggleFocusMode()}
        >
          <Moon className="h-3 w-3" />
          <span>{audio.focusMode ? '专注中' : '专注'}</span>
        </GlassButton>
      </div>
    </div>
  );
}

export const systemControlPlugin = definePlugin({
  manifest,
  renderCompact: () => <SystemCompact />,
  renderExpanded: () => <SystemBody showDetach={true} />,
  renderWidget: () => <SystemBody showDetach={false} />,
});
