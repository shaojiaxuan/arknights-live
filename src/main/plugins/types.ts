/** 资源包为纯声明式。计算插件须另经本机用户授权，才能在独立进程执行。 */
export const PLUGIN_API_VERSION = 1;
export const PLUGIN_PROTOCOL_SCHEME = 'ak-plugin';

export const COMPUTE_KINDS = ['sim-backend', 'formation-proposer'] as const;
export type ComputePluginKind = typeof COMPUTE_KINDS[number];
export type SupportedPluginKind = 'theme' | 'voice' | ComputePluginKind;
export type FuturePluginKind = 'overlay-widget' | 'review-template';
export type PluginKind = SupportedPluginKind | FuturePluginKind;
export const SUPPORTED_PLUGIN_KINDS: readonly SupportedPluginKind[] = ['theme', 'voice', ...COMPUTE_KINDS];
export const FUTURE_PLUGIN_KINDS: readonly FuturePluginKind[] = ['overlay-widget', 'review-template'];

export type PhaseAPermission = 'ui:tokens' | 'audio:events';
export const PHASE_A_PERMISSIONS_BY_KIND: Readonly<Record<'theme' | 'voice', readonly PhaseAPermission[]>> = {
  theme: ['ui:tokens'],
  voice: ['audio:events'],
};
export const PERMISSIONS_BY_KIND: Readonly<Record<SupportedPluginKind, readonly string[]>> = {
  ...PHASE_A_PERMISSIONS_BY_KIND,
  'sim-backend': ['sim:run'],
  'formation-proposer': ['formation:propose'],
};

export const APP_EVENT_TYPES = [
  'match:start',
  'match:end',
  'round:prep_start',
  'round:prep_countdown',
  'round:battle_start',
  'round:battle_end',
  'sim:leak_warning',
  'bond:tier_up',
  'boss:incoming',
  'unit:acquired',
  'item:acquired',
] as const;

export type AppEventType = (typeof APP_EVENT_TYPES)[number];

export interface AppEvent {
  type: AppEventType;
  timestamp: number;
  round?: number;
  leaks?: number;
  expectedLeaks?: number;
  win?: boolean;
  bondId?: string;
  bondName?: string;
  tier?: number;
  remainingSec?: number;
  bossName?: string;
  unitName?: string;
  charId?: string;
  chessKey?: string;
  isDiy?: boolean;
  elite?: boolean;
  itemName?: string;
  itemKey?: string;
  gold?: boolean;
  isPreview?: boolean;
}

export interface PluginCompat {
  appVersion?: string;
  gameVersions?: string[];
}

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  apiVersion: number;
  kind: PluginKind;
  author?: string;
  description?: string;
  compat?: PluginCompat;
  entry: string;
  permissions: string[];
}

export interface ActiveThemePayload {
  pluginId: string;
  name: string;
  version: string;
  css: string;
  tokenCount: number;
  warnings: string[];
  revision: number;
}

export type VoicePlayMode = 'random' | 'sequential' | 'combo';

export interface VoiceTriggerWhen {
  win?: boolean;
  minLeaks?: number;
  minRound?: number;
  bondId?: string;
  minTier?: number;
  unitName?: string;
  charId?: string;
  chessKey?: string;
  isDiy?: boolean;
  elite?: boolean;
  itemName?: string;
  itemKey?: string;
  gold?: boolean;
}

export interface VoiceTriggerRule {
  event: AppEventType;
  clips: string[];
  mode: VoicePlayMode;
  priority: number;
  cooldownMs: number;
  volume: number;
  comboWindowMs?: number;
  comboGroup?: string;
  when?: VoiceTriggerWhen;
}

export interface ActiveVoicePayload {
  pluginId: string;
  name: string;
  version: string;
  volumeScale: number;
  defaultCooldownMs: number;
  triggers: VoiceTriggerRule[];
  sampleClipUrl: string | null;
  revision: number;
}

export interface PluginAudioSettings {
  muted: boolean;
  volume: number;
}

export const DEFAULT_PLUGIN_AUDIO_SETTINGS: PluginAudioSettings = {
  muted: false,
  volume: 0.8,
};

export interface PluginRegistryState {
  schemaVersion: 1;
  compute: Partial<Record<ComputePluginKind, { id: string; digest: string }>>;
  activeThemeId: string | null;
  activeVoiceId: string | null;
  audio: PluginAudioSettings;
  updatedAt: string;
}

export type PluginStatus = 'ready' | 'unsupported' | 'error';

export interface PluginRecord {
  id: string;
  dirName: string;
  status: PluginStatus;
  enabled: boolean;
  manifest: PluginManifest | null;
  errors: string[];
  warnings: string[];
  stats?: {
    tokenCount?: number;
    triggerCount?: number;
    clipCount?: number;
  };
}

export interface PluginRuntimeSnapshot {
  pluginsDir: string;
  plugins: PluginRecord[];
  activeThemeId: string | null;
  activeVoiceId: string | null;
  activeTheme: ActiveThemePayload | null;
  activeVoice: ActiveVoicePayload | null;
  audio: PluginAudioSettings;
  fallbackNotice: string | null;
  computeNotices: Partial<Record<ComputePluginKind, string>>;
  revision: number;
}

export interface PluginImportResult {
  ok: boolean;
  canceled?: boolean;
  conflict?: {
    pluginId: string;
    name: string;
    existingVersion?: string;
    incomingVersion?: string;
  };
  pluginId?: string;
  name?: string;
  error?: string;
  snapshot?: PluginRuntimeSnapshot;
}

export interface PluginActionResult {
  ok: boolean;
  error?: string;
  snapshot: PluginRuntimeSnapshot;
}

export interface PluginReadmeResult {
  ok: boolean;
  content: string | null;
  fileName?: string;
  error?: string;
}
