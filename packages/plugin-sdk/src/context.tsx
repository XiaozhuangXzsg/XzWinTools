import React, { createContext, useContext, useEffect, useState } from 'react';
import type {
  GlassTone,
  HostBridge,
  IslandSnapshot,
  PluginManifest,
  WidgetInstanceState,
} from '@xz-island/contract';

export interface IslandContextValue {
  bridge: HostBridge;
  snapshot: IslandSnapshot;
}

const IslandContext = createContext<IslandContextValue | null>(null);

export interface IslandProviderProps {
  bridge: HostBridge;
  children: React.ReactNode;
}

export function IslandProvider({ bridge, children }: IslandProviderProps): React.ReactElement {
  const [snapshot, setSnapshot] = useState<IslandSnapshot>(() => bridge.getSnapshot());

  useEffect(() => {
    setSnapshot(bridge.getSnapshot());
    return bridge.subscribe((next) => setSnapshot(next));
  }, [bridge]);

  return <IslandContext.Provider value={{ bridge, snapshot }}>{children}</IslandContext.Provider>;
}

export function useIslandContext(): IslandContextValue {
  const ctx = useContext(IslandContext);
  if (!ctx) {
    throw new Error('useIslandContext must be used within <IslandProvider>.');
  }
  return ctx;
}

export function useHostBridge(): HostBridge {
  return useIslandContext().bridge;
}

export function useIslandSnapshot(): IslandSnapshot {
  return useIslandContext().snapshot;
}

export function useGlassTone(): GlassTone {
  return useIslandContext().snapshot.glassTone;
}

export function useWidgetActions() {
  const bridge = useHostBridge();
  return {
    spawnWidget: (pluginId: string, manifest: PluginManifest) => bridge.spawnWidget(pluginId, manifest),
    closeWidget: (instanceId: string) => bridge.closeWidget(instanceId),
    toggleLayer: (instanceId: string) => bridge.toggleWidgetLayer(instanceId),
    toggleCollapsed: (instanceId: string) => bridge.toggleWidgetCollapsed(instanceId),
  };
}

export interface PluginSurfaceRenderProps {
  manifest: PluginManifest;
  widgetInstance?: WidgetInstanceState;
}

export interface IslandPluginDefinition {
  manifest: PluginManifest;
  renderCompact?: (props: PluginSurfaceRenderProps) => React.ReactNode;
  renderExpanded?: (props: PluginSurfaceRenderProps) => React.ReactNode;
  renderWidget?: (props: PluginSurfaceRenderProps) => React.ReactNode;
}

export function definePlugin(definition: IslandPluginDefinition): IslandPluginDefinition {
  return definition;
}
