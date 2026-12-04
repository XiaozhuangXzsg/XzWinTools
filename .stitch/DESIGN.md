# Design System: XzIsland Liquid Glass

## 1. Visual Theme & Atmosphere
A restrained, tactile macOS/iOS Liquid Glass desktop overlay for Windows 11. Minimalist translucent frosted surfaces with 1px specular top highlights, calibrated typography, and fluid spring-physics morphing.

## 2. Color Palette & Roles
- **Obsidian Glass Surface** (`#12141A` at 64% opacity, `blur(28px) saturate(180%)`) — Primary dark-mode island & widget base
- **Elevated Slate Glass** (`#1A1D26` at 74% opacity) — Recessed control wells and slider tracks
- **Frost Mist Surface** (`#F6F8FC` at 72% opacity) — Light-mode adaptive frosted surface
- **Specular Highlight** (`rgba(255, 255, 255, 0.24)`) — Crisp 1px top inner glass edge
- **Chalk White Ink** (`#F4F6FA`) — Primary dark-mode text
- **Muted Steel** (`#A1A9B8`) — Secondary metadata and artist labels
- **Ocean Blue Accent** (`#3B82F6`) — Single restrained accent for active toggles, focus rings, and playback progress

## 3. Typography Rules
- **Display & UI**: `Geist`, `'Microsoft YaHei UI'`, sans-serif
- **Telemetry / Numeric**: `JetBrains Mono` with `tabular-nums`
- **Banned**: `Inter`, generic serifs, pure `#000000`, neon purple glows, emojis.

## 4. Component Stylings
- **Floating Pill**: Detached 10px from top screen edge, 999px pill radius in compact state, 28px in expanded state.
- **Docked Notch**: Flush at `top: 0` with concave ear arcs joining the top edge, 22px bottom radius.
- **Floating Widgets**: Independent translucent cards (`22px` radius) with subtle hover header for pinning to Desktop Layer vs Always-on-Top.

## 5. Motion & Interaction
- **Spring Physics**: `stiffness: 420, damping: 32, mass: 0.85` for capsule morphing; zero linear easing.
