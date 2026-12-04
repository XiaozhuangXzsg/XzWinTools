import React from 'react';
import {
  Pause,
  PictureInPicture2,
  Play,
  SkipBack,
  SkipForward,
} from 'lucide-react';
import type { PluginManifest } from '@xz-island/contract';
import {
  AudioWaveform,
  GlassIconButton,
  GlassSlider,
  definePlugin,
  useHostBridge,
  useIslandSnapshot,
  useWidgetActions,
} from '@xz-island/plugin-sdk';
import rawManifest from '../manifest.json';

const manifest = rawManifest as PluginManifest;

function formatTime(sec: number): string {
  const safe = Math.max(0, Math.floor(sec));
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${m}:${String(s).padStart(2, '0')}`;
}

function MediaCompact(): React.ReactElement {
  const { media } = useIslandSnapshot();
  return (
    <div className="flex w-full items-center justify-between gap-2.5 px-1">
      <div className="flex min-w-0 items-center gap-2">
        <img
          src={media.artworkUrl}
          alt={media.album}
          width={20}
          height={20}
          className="h-5 w-5 shrink-0 rounded-[6px] object-cover ring-1 ring-white/15"
        />
        <span className="truncate text-[12px] font-medium tracking-tight">
          {media.title}
        </span>
      </div>
      <AudioWaveform playing={media.isPlaying} accentHex={media.accentHex} bars={4} />
    </div>
  );
}

function MediaExpanded(): React.ReactElement {
  const { media } = useIslandSnapshot();
  const bridge = useHostBridge();
  const { spawnWidget } = useWidgetActions();

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-3">
        <img
          src={media.artworkUrl}
          alt={media.album}
          width={48}
          height={48}
          className="h-12 w-12 shrink-0 rounded-[12px] object-cover shadow-sm ring-1 ring-white/20"
        />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <p className="truncate text-[14px] font-semibold tracking-tight">{media.title}</p>
            <span
              className="shrink-0 whitespace-nowrap rounded-full px-1.5 py-0.5 text-[10px] font-medium"
              style={{
                backgroundColor: 'var(--xz-control-bg)',
                color: 'var(--xz-fg-secondary)',
              }}
            >
              {media.sourceApp}
            </span>
          </div>
          <p className="truncate text-[12px]" style={{ color: 'var(--xz-fg-secondary)' }}>
            {media.artist} · {media.album}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <AudioWaveform playing={media.isPlaying} accentHex={media.accentHex} bars={5} />
          <GlassIconButton
            title="拆出桌面独立悬浮窗"
            aria-label="拆出媒体悬浮窗"
            onClick={() => spawnWidget(manifest.id, manifest)}
          >
            <PictureInPicture2 className="h-3.5 w-3.5" />
          </GlassIconButton>
        </div>
      </div>

      <div className="flex items-center gap-2.5">
        <span
          className="w-9 text-[11px] font-mono tabular-nums"
          style={{ color: 'var(--xz-fg-muted)' }}
        >
          {formatTime(media.positionSec)}
        </span>
        <div className="flex-1">
          <GlassSlider
            ariaLabel="播放进度"
            value={media.positionSec}
            min={0}
            max={media.durationSec}
            accentHex={media.accentHex}
            onChange={(val) => bridge.seekMedia(val)}
          />
        </div>
        <span
          className="w-9 text-right text-[11px] font-mono tabular-nums"
          style={{ color: 'var(--xz-fg-muted)' }}
        >
          {formatTime(media.durationSec)}
        </span>
      </div>

      <div className="flex items-center justify-center gap-3">
        <GlassIconButton aria-label="上一曲" onClick={() => bridge.prevTrack()}>
          <SkipBack className="h-3.5 w-3.5" />
        </GlassIconButton>
        <GlassIconButton
          size="md"
          active={media.isPlaying}
          aria-label={media.isPlaying ? '暂停' : '播放'}
          onClick={() => bridge.togglePlayPause()}
        >
          {media.isPlaying ? <Pause className="h-4 w-4" /> : <Play className="h-4 w-4 translate-x-[0.5px]" />}
        </GlassIconButton>
        <GlassIconButton aria-label="下一曲" onClick={() => bridge.nextTrack()}>
          <SkipForward className="h-3.5 w-3.5" />
        </GlassIconButton>
      </div>
    </div>
  );
}

function MediaWidget(): React.ReactElement {
  const { media } = useIslandSnapshot();
  const bridge = useHostBridge();

  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center gap-3">
        <img
          src={media.artworkUrl}
          alt={media.album}
          width={44}
          height={44}
          className="h-11 w-11 shrink-0 rounded-[11px] object-cover ring-1 ring-white/20"
        />
        <div className="min-w-0 flex-1">
          <p className="truncate text-[13px] font-semibold tracking-tight">{media.title}</p>
          <p className="truncate text-[11.5px]" style={{ color: 'var(--xz-fg-secondary)' }}>
            {media.artist}
          </p>
        </div>
        <div className="flex items-center gap-1.5" onPointerDown={(e) => e.stopPropagation()}>
          <GlassIconButton aria-label="上一曲" onClick={() => bridge.prevTrack()}>
            <SkipBack className="h-3.5 w-3.5" />
          </GlassIconButton>
          <GlassIconButton
            active={media.isPlaying}
            aria-label={media.isPlaying ? '暂停' : '播放'}
            onClick={() => bridge.togglePlayPause()}
          >
            {media.isPlaying ? <Pause className="h-3.5 w-3.5" /> : <Play className="h-3.5 w-3.5" />}
          </GlassIconButton>
          <GlassIconButton aria-label="下一曲" onClick={() => bridge.nextTrack()}>
            <SkipForward className="h-3.5 w-3.5" />
          </GlassIconButton>
        </div>
      </div>

      <div className="flex items-center gap-2">
        <span className="text-[10.5px] font-mono tabular-nums" style={{ color: 'var(--xz-fg-muted)' }}>
          {formatTime(media.positionSec)}
        </span>
        <div className="flex-1">
          <GlassSlider
            ariaLabel="悬浮窗播放进度"
            value={media.positionSec}
            min={0}
            max={media.durationSec}
            accentHex={media.accentHex}
            onChange={(val) => bridge.seekMedia(val)}
          />
        </div>
        <span className="text-[10.5px] font-mono tabular-nums" style={{ color: 'var(--xz-fg-muted)' }}>
          {formatTime(media.durationSec)}
        </span>
      </div>
    </div>
  );
}

export const mediaIslandPlugin = definePlugin({
  manifest,
  renderCompact: () => <MediaCompact />,
  renderExpanded: () => <MediaExpanded />,
  renderWidget: () => <MediaWidget />,
});
