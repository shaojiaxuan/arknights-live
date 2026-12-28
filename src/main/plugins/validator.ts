/**
 * 插件目录与清单（plugin.json / tokens.css / triggers.json）严格校验器。
 */
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { parseSemver } from '../updater';
import { sanitizeThemeCss } from './css-sanitizer';
import {
  ALLOWED_AUDIO_MIME,
  MAX_ASSET_FILE_BYTES,
  MAX_MANIFEST_BYTES,
  MAX_PLUGIN_FILES,
  MAX_PLUGIN_TOTAL_BYTES,
  MAX_THEME_CSS_BYTES,
  MAX_TRIGGERS_JSON_BYTES,
  buildPluginAssetUrl,
  checkAppVersionCompat,
  isValidPluginId,
  normalizePluginRelPath,
  resolveSafePluginFile,
} from './security';
import {
  APP_EVENT_TYPES,
  ActiveThemePayload,
  ActiveVoicePayload,
  AppEventType,
  FUTURE_PLUGIN_KINDS,
  FuturePluginKind,
  PERMISSIONS_BY_KIND,
  PLUGIN_API_VERSION,
  PluginCompat,
  PluginManifest,
  PluginRecord,
  SUPPORTED_PLUGIN_KINDS,
  SupportedPluginKind,
  VoicePlayMode,
  VoiceTriggerRule,
  VoiceTriggerWhen,
} from './types';

const APP_EVENT_SET = new Set<string>(APP_EVENT_TYPES);
const SUPPORTED_KIND_SET = new Set<string>(SUPPORTED_PLUGIN_KINDS);
const FUTURE_KIND_SET = new Set<string>(FUTURE_PLUGIN_KINDS);
const COMBO_GROUP_RE = /^[a-zA-Z0-9_-]{1,64}$/;

export interface ValidatedPluginEntry {
  record: PluginRecord;
  compute?: { entry: string; digest: string };
  pluginDir: string;
  themePayload: Omit<ActiveThemePayload, 'revision'> | null;
  voicePayload: Omit<ActiveVoicePayload, 'revision'> | null;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

/** 递归审计插件目录：禁止任何符号链接，限制总文件数与总体积。 */
function auditPluginDirectoryTree(pluginDir: string): { ok: true; fileCount: number; totalBytes: number } | { ok: false; error: string } {
  let rootLstat: fs.Stats;
  try {
    rootLstat = fs.lstatSync(pluginDir);
  } catch {
    return { ok: false, error: '插件目录不可读取' };
  }
  if (rootLstat.isSymbolicLink() || !rootLstat.isDirectory()) {
    return { ok: false, error: '插件根目录不能是符号链接或非目录' };
  }

  let fileCount = 0;
  let totalBytes = 0;
  const stack: Array<{ dir: string; depth: number }> = [{ dir: pluginDir, depth: 0 }];

  while (stack.length > 0) {
    const cur = stack.pop()!;
    if (cur.depth > 8) {
      return { ok: false, error: '插件目录嵌套层级过深（超过 8 层）' };
    }
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(cur.dir, { withFileTypes: true });
    } catch {
      return { ok: false, error: '读取插件子目录失败' };
    }
    for (const ent of entries) {
      const full = path.join(cur.dir, ent.name);
      let lst: fs.Stats;
      try {
        lst = fs.lstatSync(full);
      } catch {
        return { ok: false, error: `无法读取文件状态: ${ent.name}` };
      }
      if (lst.isSymbolicLink()) {
        return { ok: false, error: `插件目录内禁止包含符号链接: ${ent.name}` };
      }
      if (lst.isDirectory()) {
        stack.push({ dir: full, depth: cur.depth + 1 });
      } else if (lst.isFile()) {
        fileCount += 1;
        totalBytes += lst.size;
        if (fileCount > MAX_PLUGIN_FILES) {
          return { ok: false, error: `插件文件数超过上限 (${MAX_PLUGIN_FILES})` };
        }
        if (totalBytes > MAX_PLUGIN_TOTAL_BYTES) {
          return { ok: false, error: `插件总体积超过上限 (${Math.round(MAX_PLUGIN_TOTAL_BYTES / (1024 * 1024))} MB)` };
        }
      }
    }
  }

  return { ok: true, fileCount, totalBytes };
}

function validateCompat(raw: unknown): { ok: true; compat?: PluginCompat } | { ok: false; error: string } {
  if (raw === undefined) return { ok: true };
  if (!isPlainObject(raw)) return { ok: false, error: 'compat 必须是对象' };
  const compat: PluginCompat = {};
  if (raw.appVersion !== undefined) {
    if (typeof raw.appVersion !== 'string' || !raw.appVersion.trim() || raw.appVersion.length > 64) {
      return { ok: false, error: 'compat.appVersion 必须是非空版本约束字符串' };
    }
    compat.appVersion = raw.appVersion.trim();
  }
  if (raw.gameVersions !== undefined) {
    if (!Array.isArray(raw.gameVersions) || raw.gameVersions.length > 32) {
      return { ok: false, error: 'compat.gameVersions 必须是字符串数组（最多 32 项）' };
    }
    const cleaned: string[] = [];
    for (const item of raw.gameVersions) {
      if (typeof item !== 'string' || !item.trim() || item.trim().length > 40) {
        return { ok: false, error: 'compat.gameVersions 中包含非法版本号' };
      }
      cleaned.push(item.trim());
    }
    compat.gameVersions = cleaned;
  }
  return { ok: true, compat };
}

function validateWhen(raw: unknown): { ok: true; when?: VoiceTriggerWhen } | { ok: false; error: string } {
  if (raw === undefined) return { ok: true };
  if (!isPlainObject(raw)) return { ok: false, error: 'when 条件必须是对象' };
  const allowedKeys = new Set([
    'win',
    'minLeaks',
    'minRound',
    'bondId',
    'minTier',
    'unitName',
    'charId',
    'chessKey',
    'isDiy',
    'elite',
    'itemName',
    'itemKey',
    'gold',
  ]);
  for (const k of Object.keys(raw)) {
    if (!allowedKeys.has(k)) {
      return { ok: false, error: `when 包含不支持的条件字段: ${k}` };
    }
  }
  const when: VoiceTriggerWhen = {};
  if (raw.win !== undefined) {
    if (typeof raw.win !== 'boolean') return { ok: false, error: 'when.win 必须是布尔值' };
    when.win = raw.win;
  }
  if (raw.minLeaks !== undefined) {
    if (typeof raw.minLeaks !== 'number' || !Number.isFinite(raw.minLeaks) || raw.minLeaks < 0) {
      return { ok: false, error: 'when.minLeaks 必须是非负数字' };
    }
    when.minLeaks = raw.minLeaks;
  }
  if (raw.minRound !== undefined) {
    if (typeof raw.minRound !== 'number' || !Number.isInteger(raw.minRound) || raw.minRound < 1 || raw.minRound > 99) {
      return { ok: false, error: 'when.minRound 必须是 1..99 的整数' };
    }
    when.minRound = raw.minRound;
  }
  if (raw.bondId !== undefined) {
    if (typeof raw.bondId !== 'string' || !raw.bondId.trim() || raw.bondId.length > 64) {
      return { ok: false, error: 'when.bondId 必须是非空字符串' };
    }
    when.bondId = raw.bondId.trim();
  }
  if (raw.minTier !== undefined) {
    if (typeof raw.minTier !== 'number' || !Number.isInteger(raw.minTier) || raw.minTier < 1 || raw.minTier > 10) {
      return { ok: false, error: 'when.minTier 必须是 1..10 的整数' };
    }
    when.minTier = raw.minTier;
  }
  for (const key of ['unitName', 'charId', 'chessKey', 'itemName', 'itemKey'] as const) {
    if (raw[key] !== undefined) {
      if (typeof raw[key] !== 'string' || !raw[key].trim() || raw[key].length > 64) {
        return { ok: false, error: `when.${key} 必须是不超过 64 字符的非空字符串` };
      }
      when[key] = raw[key].trim();
    }
  }
  for (const key of ['isDiy', 'elite', 'gold'] as const) {
    if (raw[key] !== undefined) {
      if (typeof raw[key] !== 'boolean') {
        return { ok: false, error: `when.${key} 必须是布尔值` };
      }
      when[key] = raw[key];
    }
  }
  return { ok: true, when };
}

function validateVoiceTriggers(
  pluginId: string,
  pluginDir: string,
  rawJson: unknown,
): {
  ok: true;
  volumeScale: number;
  defaultCooldownMs: number;
  triggers: VoiceTriggerRule[];
  sampleClipUrl: string | null;
  clipCount: number;
} | { ok: false; errors: string[] } {
  const errors: string[] = [];
  if (!isPlainObject(rawJson)) {
    return { ok: false, errors: ['triggers.json 顶层必须是 JSON 对象'] };
  }

  let volumeScale = 1;
  if (rawJson.volumeScale !== undefined) {
    if (typeof rawJson.volumeScale !== 'number' || !Number.isFinite(rawJson.volumeScale) || rawJson.volumeScale < 0 || rawJson.volumeScale > 2) {
      errors.push('volumeScale 必须是 0..2 的数字');
    } else {
      volumeScale = rawJson.volumeScale;
    }
  }

  let defaultCooldownMs = 2500;
  if (rawJson.defaultCooldownMs !== undefined) {
    if (
      typeof rawJson.defaultCooldownMs !== 'number' ||
      !Number.isFinite(rawJson.defaultCooldownMs) ||
      rawJson.defaultCooldownMs < 0 ||
      rawJson.defaultCooldownMs > 300000
    ) {
      errors.push('defaultCooldownMs 必须是 0..300000 毫秒');
    } else {
      defaultCooldownMs = Math.round(rawJson.defaultCooldownMs);
    }
  }

  const rawList: Array<Record<string, unknown>> = [];
  if (Array.isArray(rawJson.triggers)) {
    for (const item of rawJson.triggers) {
      if (!isPlainObject(item)) {
        errors.push('triggers 数组元素必须是对象');
        continue;
      }
      rawList.push(item);
    }
  } else if (isPlainObject(rawJson.triggers)) {
    for (const [eventKey, val] of Object.entries(rawJson.triggers)) {
      if (eventKey === '__proto__' || eventKey === 'constructor' || eventKey === 'prototype') {
        errors.push(`triggers 包含非法键名: ${eventKey}`);
        continue;
      }
      if (Array.isArray(val)) {
        rawList.push({ event: eventKey, clips: val });
      } else if (isPlainObject(val)) {
        rawList.push({ ...val, event: eventKey });
      } else {
        errors.push(`triggers["${eventKey}"] 必须是数组或配置对象`);
      }
    }
  } else {
    errors.push('triggers.json 缺少合法的 triggers 数组或映射表');
  }

  if (rawList.length === 0 && errors.length === 0) {
    errors.push('triggers 不能为空，至少需要声明一条事件规则');
  }
  if (rawList.length > 100) {
    errors.push('triggers 规则数量超过上限 (100)');
    return { ok: false, errors: errors.slice(0, 20) };
  }

  const rules: VoiceTriggerRule[] = [];
  const uniqueClips = new Set<string>();
  let sampleClipUrl: string | null = null;

  for (let idx = 0; idx < rawList.length; idx++) {
    if (errors.length >= 20) break;
    const item = rawList[idx];
    const tag = `triggers[${idx}]`;
    const event = typeof item.event === 'string' ? item.event.trim() : '';
    if (!APP_EVENT_SET.has(event)) {
      errors.push(`${tag}: 不支持的事件名 "${event}"（合法事件: ${APP_EVENT_TYPES.join(', ')}）`);
      continue;
    }

    if (!Array.isArray(item.clips) || item.clips.length === 0 || item.clips.length > 50) {
      errors.push(`${tag} (${event}): clips 必须是 1..50 项的非空音频路径数组`);
      continue;
    }

    const resolvedClips: string[] = [];
    for (const clip of item.clips) {
      if (typeof clip !== 'string' || !clip.trim()) {
        errors.push(`${tag} (${event}): clips 包含非字符串或空路径`);
        continue;
      }
      const checked = resolveSafePluginFile(pluginDir, clip, {
        allowedExtensions: ALLOWED_AUDIO_MIME,
        maxBytes: MAX_ASSET_FILE_BYTES,
      });
      if (!checked.ok) {
        errors.push(`${tag} (${event}): 音频文件无效 (${clip}): ${checked.error}`);
        continue;
      }
      const url = buildPluginAssetUrl(pluginId, checked.relPath);
      resolvedClips.push(url);
      uniqueClips.add(checked.relPath);
      if (!sampleClipUrl) sampleClipUrl = url;
    }

    let mode: VoicePlayMode = 'random';
    if (item.mode !== undefined) {
      if (item.mode !== 'random' && item.mode !== 'sequential' && item.mode !== 'combo') {
        errors.push(`${tag} (${event}): mode 仅支持 "random"、"sequential" 或 "combo"`);
      } else {
        mode = item.mode;
      }
    }

    let comboWindowMs: number | undefined;
    if (item.comboWindowMs !== undefined) {
      if (
        typeof item.comboWindowMs !== 'number' ||
        !Number.isFinite(item.comboWindowMs) ||
        item.comboWindowMs < 0 ||
        item.comboWindowMs > 300000
      ) {
        errors.push(`${tag} (${event}): comboWindowMs 必须是 0..300000 毫秒`);
      } else {
        comboWindowMs = Math.round(item.comboWindowMs);
      }
    }

    let comboGroup: string | undefined;
    if (item.comboGroup !== undefined) {
      if (typeof item.comboGroup !== 'string' || !COMBO_GROUP_RE.test(item.comboGroup.trim())) {
        errors.push(`${tag} (${event}): comboGroup 必须是 1..64 位字母、数字、短横线或下划线`);
      } else {
        comboGroup = item.comboGroup.trim();
      }
    }

    if ((comboWindowMs !== undefined || comboGroup !== undefined) && mode !== 'combo') {
      errors.push(`${tag} (${event}): comboWindowMs / comboGroup 仅在 mode="combo" 时有效`);
    }

    let priority = 50;
    if (item.priority !== undefined) {
      if (typeof item.priority !== 'number' || !Number.isFinite(item.priority) || item.priority < 0 || item.priority > 100) {
        errors.push(`${tag} (${event}): priority 必须是 0..100 的数字`);
      } else {
        priority = item.priority;
      }
    }

    let cooldownMs = defaultCooldownMs;
    if (item.cooldownMs !== undefined) {
      if (typeof item.cooldownMs !== 'number' || !Number.isFinite(item.cooldownMs) || item.cooldownMs < 0 || item.cooldownMs > 300000) {
        errors.push(`${tag} (${event}): cooldownMs 必须是 0..300000 毫秒`);
      } else {
        cooldownMs = Math.round(item.cooldownMs);
      }
    }

    let volume = 1;
    if (item.volume !== undefined) {
      if (typeof item.volume !== 'number' || !Number.isFinite(item.volume) || item.volume < 0 || item.volume > 1) {
        errors.push(`${tag} (${event}): volume 必须是 0..1 的数字`);
      } else {
        volume = item.volume;
      }
    }

    const whenRes = validateWhen(item.when);
    if (!whenRes.ok) {
      errors.push(`${tag} (${event}): ${whenRes.error}`);
      continue;
    }

    if (resolvedClips.length > 0) {
      rules.push({
        event: event as AppEventType,
        clips: resolvedClips,
        mode,
        priority,
        cooldownMs,
        volume,
        ...(comboWindowMs !== undefined ? { comboWindowMs } : {}),
        ...(comboGroup !== undefined ? { comboGroup } : {}),
        ...(whenRes.when ? { when: whenRes.when } : {}),
      });
    }
  }

  if (errors.length > 0) {
    return { ok: false, errors };
  }

  return {
    ok: true,
    volumeScale,
    defaultCooldownMs,
    triggers: rules,
    sampleClipUrl,
    clipCount: uniqueClips.size,
  };
}

export interface ValidatePluginOptions {
  /** 扫描 pluginsDir 时强制校验目录名与 manifest.id 一致；导入预检时允许源目录名不同。 */
  requireDirNameMatchId?: boolean;
  currentAppVersion: string;
}

export function validatePluginDirectory(pluginDir: string, opts: ValidatePluginOptions): ValidatedPluginEntry {
  const dirName = path.basename(pluginDir);
  const makeError = (errors: string[], manifest: PluginManifest | null = null): ValidatedPluginEntry => ({
    record: {
      id: manifest?.id ?? dirName,
      dirName,
      status: 'error',
      enabled: false,
      manifest,
      errors,
      warnings: [],
    },
    pluginDir,
    themePayload: null,
    voicePayload: null,
  });

  const treeAudit = auditPluginDirectoryTree(pluginDir);
  if (!treeAudit.ok) {
    return makeError([treeAudit.error]);
  }

  const manifestFile = resolveSafePluginFile(pluginDir, 'plugin.json', {
    allowedExtensions: ['.json'],
    maxBytes: MAX_MANIFEST_BYTES,
  });
  if (!manifestFile.ok) {
    return makeError([`缺少或无法读取 plugin.json: ${manifestFile.error}`]);
  }

  let rawManifest: unknown;
  let manifestBytes: Buffer;
  try {
    manifestBytes = fs.readFileSync(manifestFile.realPath);
    rawManifest = JSON.parse(manifestBytes.toString('utf8'));
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    return makeError([`plugin.json 解析失败（JSON 格式错误）: ${msg}`]);
  }

  if (!isPlainObject(rawManifest)) {
    return makeError(['plugin.json 顶层必须是 JSON 对象']);
  }

  const schemaErrors: string[] = [];

  const id = rawManifest.id;
  if (!isValidPluginId(id)) {
    schemaErrors.push('id 必须为 2..64 位小写字母、数字、短横线或下划线，且以字母或数字开头');
  } else if (opts.requireDirNameMatchId && dirName !== id) {
    schemaErrors.push(`目录名 "${dirName}" 须与 plugin.json 中的 id "${id}" 完全一致`);
  }

  const name = typeof rawManifest.name === 'string' ? rawManifest.name.trim() : '';
  if (!name || name.length > 80) {
    schemaErrors.push('name 必须为 1..80 字符的非空字符串');
  }

  const version = typeof rawManifest.version === 'string' ? rawManifest.version.trim() : '';
  if (!version || !parseSemver(version)) {
    schemaErrors.push(`version 必须是合法 SemVer（如 "1.0.0"），当前为 "${String(rawManifest.version ?? '')}"`);
  }

  const apiVersion = rawManifest.apiVersion;
  if (typeof apiVersion !== 'number' || !Number.isInteger(apiVersion) || apiVersion !== PLUGIN_API_VERSION) {
    schemaErrors.push(`apiVersion 必须为 ${PLUGIN_API_VERSION}，当前为 ${String(apiVersion)}`);
  }

  const rawKind = typeof rawManifest.kind === 'string' ? rawManifest.kind.trim() : '';
  const isSupportedKind = SUPPORTED_KIND_SET.has(rawKind);
  const isFutureKind = FUTURE_KIND_SET.has(rawKind);
  if (!isSupportedKind && !isFutureKind) {
    schemaErrors.push(`不支持的插件类型 kind="${rawKind}"（当前支持: ${SUPPORTED_PLUGIN_KINDS.join(', ')}）`);
  }

  let author: string | undefined;
  if (rawManifest.author !== undefined) {
    if (typeof rawManifest.author !== 'string' || rawManifest.author.trim().length > 80) {
      schemaErrors.push('author 必须为不超过 80 字符的字符串');
    } else if (rawManifest.author.trim()) {
      author = rawManifest.author.trim();
    }
  }

  let description: string | undefined;
  if (rawManifest.description !== undefined) {
    if (typeof rawManifest.description !== 'string' || rawManifest.description.trim().length > 300) {
      schemaErrors.push('description 必须为不超过 300 字符的字符串');
    } else if (rawManifest.description.trim()) {
      description = rawManifest.description.trim();
    }
  }

  const compatRes = validateCompat(rawManifest.compat);
  if (!compatRes.ok) {
    schemaErrors.push(compatRes.error);
  }

  const rawEntry = typeof rawManifest.entry === 'string' ? rawManifest.entry : '';
  const entry = normalizePluginRelPath(rawEntry);
  if (!entry) {
    schemaErrors.push(`entry 必须是安全的相对路径，当前为 "${rawEntry}"`);
  }

  let permissions: string[] = [];
  if (rawManifest.permissions === undefined) {
    if (isSupportedKind) {
      permissions = [...PERMISSIONS_BY_KIND[rawKind as SupportedPluginKind]];
    }
  } else if (!Array.isArray(rawManifest.permissions) || !rawManifest.permissions.every((p) => typeof p === 'string' && p.trim().length > 0)) {
    schemaErrors.push('permissions 必须是非空字符串数组');
  } else {
    permissions = rawManifest.permissions.map((p) => p.trim());
  }

  if (schemaErrors.length > 0) {
    return makeError(schemaErrors);
  }

  const manifest: PluginManifest = {
    id: id as string,
    name,
    version,
    apiVersion: PLUGIN_API_VERSION,
    kind: rawKind as SupportedPluginKind | FuturePluginKind,
    ...(author ? { author } : {}),
    ...(description ? { description } : {}),
    ...(compatRes.ok && compatRes.compat ? { compat: compatRes.compat } : {}),
    entry: entry!,
    permissions,
  };

  // 未来保留扩展点（如 overlay-widget）：安全识别并跳过
  if (isFutureKind) {
    return {
      record: {
        id: manifest.id,
        dirName,
        status: 'unsupported',
        enabled: false,
        manifest,
        errors: [],
        warnings: [`插件类型 "${manifest.kind}" 将在后续版本支持，当前已安全跳过`],
      },
      pluginDir,
      themePayload: null,
      voicePayload: null,
    };
  }

  // 检查应用版本兼容性
  const appCompat = checkAppVersionCompat(manifest.compat?.appVersion, opts.currentAppVersion);
  if (!appCompat.ok) {
    return {
      record: {
        id: manifest.id,
        dirName,
        status: 'unsupported',
        enabled: false,
        manifest,
        errors: [],
        warnings: [appCompat.reason || '当前程序版本不满足 compat.appVersion 要求'],
      },
      pluginDir,
      themePayload: null,
      voicePayload: null,
    };
  }

  const supportedKind = manifest.kind as SupportedPluginKind;
  const allowedPerms = PERMISSIONS_BY_KIND[supportedKind];
  const badPerms = manifest.permissions.filter((p) => !(allowedPerms as readonly string[]).includes(p));
  if (badPerms.length > 0) {
    return makeError(
      [`${supportedKind} 插件声明了未授权权限: ${badPerms.join(', ')}（仅允许: ${allowedPerms.join(', ')}）`],
      manifest,
    );
  }

  if (supportedKind === 'sim-backend' || supportedKind === 'formation-proposer') {
    // 只接受自包含脚本，避免未纳入信任指纹的同包依赖。
    if (treeAudit.fileCount !== 2) return makeError(['计算插件仅允许 plugin.json 和一个入口脚本'], manifest);
    const script = resolveSafePluginFile(pluginDir, manifest.entry, {
      allowedExtensions: ['.mjs', '.cjs'], maxBytes: 4 * 1024 * 1024,
    });
    if (!script.ok) return makeError([script.error], manifest);
    try {
      const digest = createHash('sha256')
        .update(manifestBytes).update('\0').update(fs.readFileSync(script.realPath)).digest('hex');
      return {
        record: { id: manifest.id, dirName, status: 'ready', enabled: false, manifest, errors: [], warnings: [] },
        pluginDir, themePayload: null, voicePayload: null,
        compute: { entry: script.realPath, digest },
      };
    } catch {
      return makeError(['读取计算插件入口失败'], manifest);
    }
  }

  if (supportedKind === 'theme') {
    const cssFile = resolveSafePluginFile(pluginDir, manifest.entry, {
      allowedExtensions: ['.css'],
      maxBytes: MAX_THEME_CSS_BYTES,
    });
    if (!cssFile.ok) {
      return makeError([`主题入口文件校验失败: ${cssFile.error}`], manifest);
    }

    let rawCss: string;
    try {
      rawCss = fs.readFileSync(cssFile.realPath, 'utf8');
    } catch (err) {
      return makeError([`读取主题 CSS 失败: ${err instanceof Error ? err.message : String(err)}`], manifest);
    }

    const sanitized = sanitizeThemeCss(rawCss, manifest.id, pluginDir);
    if (!sanitized.ok) {
      return makeError(sanitized.errors, manifest);
    }

    return {
      record: {
        id: manifest.id,
        dirName,
        status: 'ready',
        enabled: false,
        manifest,
        errors: [],
        warnings: sanitized.warnings,
        stats: { tokenCount: sanitized.tokenCount },
      },
      pluginDir,
      themePayload: {
        pluginId: manifest.id,
        name: manifest.name,
        version: manifest.version,
        css: sanitized.css,
        tokenCount: sanitized.tokenCount,
        warnings: sanitized.warnings,
      },
      voicePayload: null,
    };
  }

  // voice 插件
  const triggersFile = resolveSafePluginFile(pluginDir, manifest.entry, {
    allowedExtensions: ['.json'],
    maxBytes: MAX_TRIGGERS_JSON_BYTES,
  });
  if (!triggersFile.ok) {
    return makeError([`语音包入口文件校验失败: ${triggersFile.error}`], manifest);
  }

  let rawTriggers: unknown;
  try {
    rawTriggers = JSON.parse(fs.readFileSync(triggersFile.realPath, 'utf8'));
  } catch (err) {
    return makeError([`语音包 triggers.json 解析失败: ${err instanceof Error ? err.message : String(err)}`], manifest);
  }

  const parsedVoice = validateVoiceTriggers(manifest.id, pluginDir, rawTriggers);
  if (!parsedVoice.ok) {
    return makeError(parsedVoice.errors, manifest);
  }

  return {
    record: {
      id: manifest.id,
      dirName,
      status: 'ready',
      enabled: false,
      manifest,
      errors: [],
      warnings: [],
      stats: {
        triggerCount: parsedVoice.triggers.length,
        clipCount: parsedVoice.clipCount,
      },
    },
    pluginDir,
    themePayload: null,
    voicePayload: {
      pluginId: manifest.id,
      name: manifest.name,
      version: manifest.version,
      volumeScale: parsedVoice.volumeScale,
      defaultCooldownMs: parsedVoice.defaultCooldownMs,
      triggers: parsedVoice.triggers,
      sampleClipUrl: parsedVoice.sampleClipUrl,
    },
  };
}
