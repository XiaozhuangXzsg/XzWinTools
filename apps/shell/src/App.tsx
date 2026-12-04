import React, { useMemo, useState } from 'react';
import { IslandProvider, useIslandSnapshot } from '@xz-island/plugin-sdk';
import { MockHostBridge } from './bridge/MockHostBridge';
import { WallpaperStage } from './components/WallpaperStage';
import { IslandHost } from './components/IslandHost';
import { FloatingWidgetCanvas } from './components/FloatingWidgetCanvas';
import { PreviewDock } from './components/PreviewDock';
import { SettingsDrawer } from './components/SettingsDrawer';

function ShellViewport(): React.ReactElement {
  const snapshot = useIslandSnapshot();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [showMockOfficeWindow, setShowMockOfficeWindow] = useState(false);

  return (
    <div
      data-glass-tone={snapshot.glassTone}
      style={
        {
          '--xz-glass-opacity': String(snapshot.settings.glassOpacity),
        } as React.CSSProperties
      }
      className="h-screen w-screen"
    >
      <WallpaperStage wallpaperId={snapshot.settings.wallpaperId}>
        <IslandHost />
        <FloatingWidgetCanvas showMockOfficeWindow={showMockOfficeWindow} />
        <PreviewDock
          showMockOfficeWindow={showMockOfficeWindow}
          onToggleMockOfficeWindow={() => setShowMockOfficeWindow((v) => !v)}
          onOpenSettings={() => setSettingsOpen(true)}
        />
        <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      </WallpaperStage>
    </div>
  );
}

export function App(): React.ReactElement {
  const bridge = useMemo(() => new MockHostBridge(), []);
  return (
    <IslandProvider bridge={bridge}>
      <ShellViewport />
    </IslandProvider>
  );
}
