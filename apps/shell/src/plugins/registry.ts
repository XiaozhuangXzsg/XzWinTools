import type { IslandPluginDefinition } from '@xz-island/plugin-sdk';
import { mediaIslandPlugin } from '@xz-island/plugin-media';
import { systemControlPlugin } from '@xz-island/plugin-system';
import { notificationCapsulePlugin } from '@xz-island/plugin-notifications';
import { quickDeckPlugin } from '@xz-island/plugin-quick-deck';

export const BUILTIN_PLUGINS: IslandPluginDefinition[] = [
  mediaIslandPlugin,
  systemControlPlugin,
  notificationCapsulePlugin,
  quickDeckPlugin,
];

export const PLUGIN_MAP = new Map<string, IslandPluginDefinition>(
  BUILTIN_PLUGINS.map((plugin) => [plugin.manifest.id, plugin]),
);
