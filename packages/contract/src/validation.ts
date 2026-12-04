import {
  ALLOWED_PLUGIN_PERMISSIONS,
  type IslandSnapshot,
  type PluginManifest,
  type PluginPermission,
} from './index';

export interface ManifestValidationResult {
  valid: boolean;
  errors: string[];
}

const PLUGIN_ID_RE = /^[a-z0-9]+(\.[a-z0-9-]+)+$/;
const SEMVER_RE = /^\d+\.\d+\.\d+(-[a-z0-9.-]+)?$/i;

export function validatePluginManifest(input: unknown): ManifestValidationResult {
  const errors: string[] = [];

  if (!input || typeof input !== 'object') {
    return { valid: false, errors: ['Manifest must be a non-null object.'] };
  }

  const m = input as Partial<PluginManifest>;

  if (typeof m.id !== 'string' || !PLUGIN_ID_RE.test(m.id)) {
    errors.push('Invalid plugin id: must follow reverse-DNS format (e.g. com.xzisland.media).');
  }

  if (typeof m.name !== 'string' || m.name.trim().length === 0) {
    errors.push('Plugin name is required.');
  }

  if (typeof m.version !== 'string' || !SEMVER_RE.test(m.version)) {
    errors.push('Invalid plugin version: must be semver (e.g. 0.1.0).');
  }

  if (m.apiVersion !== '1') {
    errors.push('Unsupported apiVersion: expected "1".');
  }

  if (typeof m.entry !== 'string' || m.entry.trim().length === 0) {
    errors.push('Entry path is required.');
  } else {
    const normalized = m.entry.trim().replace(/\\/g, '/');
    if (
      normalized.startsWith('/') ||
      /^[a-zA-Z]:/.test(normalized) ||
      normalized.split('/').includes('..') ||
      /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(normalized)
    ) {
      errors.push('Invalid entry path: must stay relative inside plugin root without ".." traversal.');
    }
  }

  if (!m.surfaces || typeof m.surfaces !== 'object') {
    errors.push('Surfaces configuration is required.');
  } else {
    const hasAnySurface = Boolean(
      m.surfaces.islandCompact?.enabled ||
        m.surfaces.islandExpanded?.enabled ||
        m.surfaces.floatingWidget?.enabled,
    );
    if (!hasAnySurface) {
      errors.push('At least one surface (islandCompact, islandExpanded, or floatingWidget) must be enabled.');
    }
  }

  if (!Array.isArray(m.permissions)) {
    errors.push('Permissions must be an array.');
  } else {
    const allowedSet = new Set<string>(ALLOWED_PLUGIN_PERMISSIONS);
    for (const perm of m.permissions) {
      if (typeof perm !== 'string' || !allowedSet.has(perm)) {
        errors.push(`Disallowed or unknown permission: ${String(perm)}`);
      }
    }
  }

  return { valid: errors.length === 0, errors };
}

export interface WebEmbedValidationResult {
  valid: boolean;
  normalizedUrl?: string;
  reason?: string;
}

const PRIVATE_IPV4_RE =
  /^(127\.|10\.|192\.168\.|169\.254\.|0\.|172\.(1[6-9]|2\d|3[0-1])\.)/;

/**
 * Restricts embedded web card URLs to public HTTPS origins (blocks HTTP, loopback & LAN IPs).
 */
export function validateWebEmbedUrl(rawUrl: string): WebEmbedValidationResult {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl.trim());
  } catch {
    return { valid: false, reason: 'URL 格式无效。' };
  }

  if (parsed.protocol !== 'https:') {
    return { valid: false, reason: '仅允许安全的 https:// 来源。' };
  }

  const host = parsed.hostname.toLowerCase();
  if (
    host === 'localhost' ||
    host === '::1' ||
    host === '[::1]' ||
    host.endsWith('.local') ||
    PRIVATE_IPV4_RE.test(host)
  ) {
    return { valid: false, reason: '禁止嵌入本地或内网地址。' };
  }

  return { valid: true, normalizedUrl: parsed.toString() };
}

export function hasPluginPermission(
  manifest: PluginManifest,
  permission: PluginPermission,
): boolean {
  return manifest.permissions.includes(permission);
}

export interface IslandSurfaceResolution {
  effectiveState: 'idle' | 'compact' | 'expanded' | 'toast';
  pluginId: string;
}

/**
 * Deterministic priority order for top-center island arbitration:
 * toast > expanded > playing media > system/active plugin > idle
 */
export function resolveActiveIslandSurface(snapshot: IslandSnapshot): IslandSurfaceResolution {
  if (snapshot.activeToast && snapshot.settings.enabledPluginIds.includes('com.xzisland.notifications')) {
    return { effectiveState: 'toast', pluginId: 'com.xzisland.notifications' };
  }

  if (snapshot.islandState === 'expanded' && snapshot.settings.enabledPluginIds.includes(snapshot.activePluginId)) {
    return { effectiveState: 'expanded', pluginId: snapshot.activePluginId };
  }

  if (
    snapshot.media.isPlaying &&
    snapshot.settings.enabledPluginIds.includes('com.xzisland.media') &&
    snapshot.islandState !== 'idle'
  ) {
    return { effectiveState: 'compact', pluginId: snapshot.activePluginId || 'com.xzisland.media' };
  }

  if (snapshot.islandState === 'compact' && snapshot.settings.enabledPluginIds.includes(snapshot.activePluginId)) {
    return { effectiveState: 'compact', pluginId: snapshot.activePluginId };
  }

  return { effectiveState: 'idle', pluginId: snapshot.activePluginId };
}
