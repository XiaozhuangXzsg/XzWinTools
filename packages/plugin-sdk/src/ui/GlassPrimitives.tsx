import React from 'react';

export interface GlassSurfaceProps extends React.HTMLAttributes<HTMLDivElement> {
  elevated?: boolean;
  ambientHex?: string;
  ambientStrength?: number;
  radiusClassName?: string;
  children: React.ReactNode;
}

export function GlassSurface({
  elevated = false,
  ambientHex,
  ambientStrength = 0.2,
  radiusClassName = 'rounded-[22px]',
  className = '',
  style,
  children,
  ...rest
}: GlassSurfaceProps): React.ReactElement {
  const ambientBackground = ambientHex
    ? `radial-gradient(120% 90% at 15% 0%, ${hexToRgba(ambientHex, ambientStrength)}, transparent 65%)`
    : undefined;

  return (
    <div
      className={`relative overflow-hidden transition-colors duration-300 ${radiusClassName} ${className}`}
      style={{
        backgroundColor: elevated ? 'var(--xz-glass-bg-elevated)' : 'var(--xz-glass-bg)',
        backgroundImage: ambientBackground,
        backdropFilter: 'blur(28px) saturate(180%)',
        WebkitBackdropFilter: 'blur(28px) saturate(180%)',
        border: '1px solid var(--xz-glass-border)',
        boxShadow: 'var(--xz-glass-shadow), inset 0 1px 0 var(--xz-glass-specular)',
        color: 'var(--xz-fg-primary)',
        ...style,
      }}
      {...rest}
    >
      {children}
    </div>
  );
}

export interface GlassButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'primary' | 'ghost' | 'subtle';
  size?: 'sm' | 'md';
}

export function GlassButton({
  variant = 'subtle',
  size = 'sm',
  className = '',
  style,
  children,
  ...rest
}: GlassButtonProps): React.ReactElement {
  const sizeClass = size === 'sm' ? 'h-7 px-2.5 text-xs' : 'h-8 px-3.5 text-[13px]';
  const variantStyles: Record<NonNullable<GlassButtonProps['variant']>, React.CSSProperties> = {
    primary: {
      backgroundColor: 'var(--xz-accent)',
      color: '#F8FAFC',
      border: '1px solid rgba(255,255,255,0.18)',
    },
    subtle: {
      backgroundColor: 'var(--xz-control-bg)',
      color: 'var(--xz-fg-primary)',
      border: '1px solid var(--xz-glass-border)',
    },
    ghost: {
      backgroundColor: 'transparent',
      color: 'var(--xz-fg-secondary)',
      border: '1px solid transparent',
    },
  };

  return (
    <button
      type="button"
      className={`inline-flex shrink-0 items-center justify-center gap-1.5 whitespace-nowrap rounded-full font-medium transition-all duration-150 active:scale-[0.96] hover:brightness-110 disabled:opacity-45 disabled:pointer-events-none cursor-pointer ${sizeClass} ${className}`}
      style={{ ...variantStyles[variant], ...style }}
      {...rest}
    >
      {children}
    </button>
  );
}

export interface GlassIconButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  active?: boolean;
  size?: 'sm' | 'md';
}

export function GlassIconButton({
  active = false,
  size = 'sm',
  className = '',
  style,
  children,
  ...rest
}: GlassIconButtonProps): React.ReactElement {
  const dim = size === 'sm' ? 'h-7 w-7' : 'h-8 w-8';
  return (
    <button
      type="button"
      className={`inline-flex shrink-0 items-center justify-center rounded-full transition-all duration-150 active:scale-[0.94] cursor-pointer ${dim} ${className}`}
      style={{
        backgroundColor: active ? 'var(--xz-accent-soft)' : 'var(--xz-control-bg)',
        color: active ? 'var(--xz-accent)' : 'var(--xz-fg-primary)',
        border: `1px solid ${active ? 'var(--xz-accent-border)' : 'var(--xz-glass-border)'}`,
        ...style,
      }}
      {...rest}
    >
      {children}
    </button>
  );
}

export interface GlassSliderProps {
  value: number;
  min?: number;
  max?: number;
  onChange: (value: number) => void;
  ariaLabel: string;
  accentHex?: string;
}

export function GlassSlider({
  value,
  min = 0,
  max = 100,
  onChange,
  ariaLabel,
  accentHex,
}: GlassSliderProps): React.ReactElement {
  const clamped = Math.min(max, Math.max(min, value));
  const pct = max === min ? 0 : ((clamped - min) / (max - min)) * 100;

  return (
    <div
      className="relative flex h-5 w-full items-center select-none"
      onPointerDown={(e) => e.stopPropagation()}
    >
      <div
        className="relative h-1.5 w-full overflow-hidden rounded-full"
        style={{ backgroundColor: 'var(--xz-track-bg)' }}
      >
        <div
          className="h-full rounded-full transition-[width] duration-75"
          style={{
            width: `${pct}%`,
            backgroundColor: accentHex ?? 'var(--xz-accent)',
          }}
        />
      </div>
      <input
        type="range"
        aria-label={ariaLabel}
        min={min}
        max={max}
        value={clamped}
        onChange={(e) => onChange(Number(e.target.value))}
        className="absolute inset-0 h-full w-full cursor-pointer opacity-0"
      />
    </div>
  );
}

export interface AudioWaveformProps {
  playing: boolean;
  accentHex?: string;
  bars?: number;
}

export function AudioWaveform({
  playing,
  accentHex = '#3B82F6',
  bars = 4,
}: AudioWaveformProps): React.ReactElement {
  const heights = [0.55, 1, 0.72, 0.88, 0.5];
  return (
    <div className="flex h-3.5 items-end gap-[2.5px]" aria-hidden="true">
      {Array.from({ length: bars }).map((_, idx) => {
        const base = heights[idx % heights.length];
        return (
          <span
            key={idx}
            className="w-[2.5px] rounded-full transition-all duration-300"
            style={{
              height: playing ? `${Math.round(base * 14)}px` : '4px',
              backgroundColor: accentHex,
              animation: playing ? `xzWaveBar ${0.72 + idx * 0.13}s ease-in-out infinite alternate` : 'none',
            }}
          />
        );
      })}
    </div>
  );
}

export interface ProgressRingProps {
  percent: number;
  size?: number;
  strokeWidth?: number;
  accentHex?: string;
}

export function ProgressRing({
  percent,
  size = 24,
  strokeWidth = 2.5,
  accentHex,
}: ProgressRingProps): React.ReactElement {
  const r = (size - strokeWidth) / 2;
  const circ = 2 * Math.PI * r;
  const clamped = Math.max(0, Math.min(100, percent));
  const offset = circ - (clamped / 100) * circ;

  return (
    <svg width={size} height={size} className="-rotate-90" aria-hidden="true">
      <circle
        cx={size / 2}
        cy={size / 2}
        r={r}
        fill="none"
        stroke="var(--xz-track-bg)"
        strokeWidth={strokeWidth}
      />
      <circle
        cx={size / 2}
        cy={size / 2}
        r={r}
        fill="none"
        stroke={accentHex ?? 'var(--xz-accent)'}
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeDasharray={circ}
        strokeDashoffset={offset}
        className="transition-all duration-300"
      />
    </svg>
  );
}

function hexToRgba(hex: string, alpha: number): string {
  const clean = hex.replace('#', '');
  if (clean.length !== 6) {
    return `rgba(59, 130, 246, ${alpha})`;
  }
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}
