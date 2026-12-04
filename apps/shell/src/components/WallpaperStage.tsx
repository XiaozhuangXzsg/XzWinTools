import React from 'react';
import type { WallpaperPresetId } from '@xz-island/contract';

export interface WallpaperPresetMeta {
  id: WallpaperPresetId;
  label: string;
  tone: 'dark' | 'light';
}

export const WALLPAPER_PRESETS: WallpaperPresetMeta[] = [
  { id: 'obsidian-silk', label: '深曜丝绒', tone: 'dark' },
  { id: 'alpine-mist', label: '阿尔卑斯白昼', tone: 'light' },
  { id: 'midnight-aurora', label: '午夜极光', tone: 'dark' },
  { id: 'warm-daylight', label: '暖调晨光', tone: 'light' },
];

export function WallpaperStage({
  wallpaperId,
  children,
}: {
  wallpaperId: WallpaperPresetId;
  children: React.ReactNode;
}): React.ReactElement {
  const backgrounds: Record<WallpaperPresetId, string> = {
    'obsidian-silk':
      'radial-gradient(90% 75% at 20% 18%, rgba(37, 99, 235, 0.28), transparent 60%), radial-gradient(80% 70% at 85% 75%, rgba(14, 165, 233, 0.2), transparent 62%), linear-gradient(155deg, #0D111A 0%, #141925 48%, #0E131D 100%)',
    'alpine-mist':
      'radial-gradient(85% 70% at 18% 20%, rgba(191, 219, 254, 0.72), transparent 60%), radial-gradient(75% 65% at 82% 78%, rgba(224, 242, 254, 0.75), transparent 62%), linear-gradient(155deg, #E8EEF5 0%, #F4F7FB 50%, #DCE5F2 100%)',
    'midnight-aurora':
      'radial-gradient(95% 70% at 75% 15%, rgba(16, 185, 129, 0.24), transparent 55%), radial-gradient(80% 80% at 22% 82%, rgba(59, 130, 246, 0.28), transparent 60%), linear-gradient(160deg, #0B1218 0%, #101C26 52%, #0D131D 100%)',
    'warm-daylight':
      'radial-gradient(85% 75% at 25% 18%, rgba(254, 215, 170, 0.65), transparent 58%), radial-gradient(75% 70% at 82% 80%, rgba(219, 234, 254, 0.7), transparent 62%), linear-gradient(155deg, #F6EFE7 0%, #F8F5F0 52%, #EAECEF 100%)',
  };

  return (
    <div
      className="relative h-screen w-screen overflow-hidden transition-[background] duration-500"
      style={{ background: backgrounds[wallpaperId] }}
    >
      {/* Subtle architectural mesh rings for glass refraction */}
      <svg
        className="pointer-events-none absolute inset-0 h-full w-full opacity-25"
        viewBox="0 0 1440 900"
        preserveAspectRatio="xMidYMid slice"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id="xz-ribbon" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor="#3B82F6" stopOpacity="0.22" />
            <stop offset="50%" stopColor="#94A3B8" stopOpacity="0.08" />
            <stop offset="100%" stopColor="#0EA5E9" stopOpacity="0.18" />
          </linearGradient>
        </defs>
        <path
          d="M-120,620 C240,420 540,760 880,520 C1140,340 1320,460 1560,290"
          fill="none"
          stroke="url(#xz-ribbon)"
          strokeWidth="120"
          strokeLinecap="round"
        />
        <circle cx="1160" cy="210" r="240" fill="url(#xz-ribbon)" opacity="0.22" />
      </svg>

      {children}
    </div>
  );
}
