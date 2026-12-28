/**
 * 插件安全边界：ID 校验、目录 containment、禁止符号链接穿越、扩展名白名单与 SemVer 兼容检查。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { compareSemver, isSafeRelPath, parseSemver } from '../updater';
import { PLUGIN_PROTOCOL_SCHEME } from './types';

export const PLUGIN_ID_RE = /^[a-z0-9][a-z0-9-_]{1,63}$/;
const WIN32_RESERVED_ID_RE = /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;
const IPV4_LIKE_HOST_RE = /^(?:\d+|0x[0-9a-f]+)$/i;

export const SAFE_PLUGIN_URL_CSS_RE =
  /url\("ak-plugin:\/\/[a-z0-9][a-z0-9-_]{1,63}\/[A-Za-z0-9._~%:@/+,-]+(?:\?v=[0-9a-f]{1,16})?"\)/g;

const VERSION_HASH_RE = /^[0-9a-f]{1,16}$/;
const ALLOWED_VERSION_QUERY_RE = /^\?v=[0-9a-f]{1,16}$/;

export const MAX_MANIFEST_BYTES = 64 * 1024;
export const MAX_README_BYTES = 128 * 1024;
export const MAX_THEME_CSS_BYTES = 256 * 1024;
export const MAX_TRIGGERS_JSON_BYTES = 128 * 1024;
export const MAX_ASSET_FILE_BYTES = 15 * 1024 * 1024;
export const MAX_PLUGIN_TOTAL_BYTES = 64 * 1024 * 1024;
export const MAX_PLUGIN_FILES = 300;
export const MAX_SCANNED_PLUGINS = 100;
export const MAX_IMPORT_ZIP_BYTES = 80 * 1024 * 1024;

export const ALLOWED_IMAGE_MIME: Readonly<Record<string, string>> = {
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.avif': 'image/avif',
};

export const ALLOWED_AUDIO_MIME: Readonly<Record<string, string>> = {
  '.ogg': 'audio/ogg',
  '.wav': 'audio/wav',
  '.mp3': 'audio/mpeg',
  '.flac': 'audio/flac',
  '.m4a': 'audio/mp4',
  '.webm': 'audio/webm',
};

export const ALLOWED_PROTOCOL_MIME: Readonly<Record<string, string>> = {
  ...ALLOWED_IMAGE_MIME,
  ...ALLOWED_AUDIO_MIME,
};

export function isValidPluginId(id: unknown): id is string {
  if (typeof id !== 'string' || !PLUGIN_ID_RE.test(id)) return false;
  if (WIN32_RESERVED_ID_RE.test(id)) return false;
  if (IPV4_LIKE_HOST_RE.test(id)) return false;
  return true;
}

export function normalizePluginRelPath(raw: string): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim().replace(/\\/g, '/').replace(/^\.\//, '');
  if (!isSafeRelPath(trimmed)) return null;
  return trimmed;
}

export function isStrictlyInsideDir(rootDir: string, candidatePath: string): boolean {
  const root = path.resolve(rootDir);
  const cand = path.resolve(candidatePath);
  const normRoot = process.platform === 'win32' ? root.toLowerCase() : root;
  const normCand = process.platform === 'win32' ? cand.toLowerCase() : cand;
  const rel = path.relative(normRoot, normCand);
  return rel !== '' && !rel.startsWith('..') && !path.isAbsolute(rel);
}

export interface SafePluginFileResult {
  ok: true;
  relPath: string;
  absPath: string;
  realPath: string;
  size: number;
  ext: string;
}

export interface SafePluginFileError {
  ok: false;
  error: string;
}

/**
 * 解析并校验插件内的文件：
 * 1. 拒绝相对路径穿越、绝对路径、Windows 保留名、控制字符；
 * 2. 逐级拒绝路径中任意符号链接 / NTFS Junction，彻底消除 symlink 逃逸；
 * 3. realpath 二次校验严格位于插件根目录内；
 * 4. 校验文件类型、扩展名白名单与体积上限。
 */
export function resolveSafePluginFile(
  pluginDir: string,
  rawRelPath: string,
  opts: {
    allowedExtensions?: Readonly<Record<string, string>> | readonly string[];
    maxBytes?: number;
  } = {},
): SafePluginFileResult | SafePluginFileError {
  const relPath = normalizePluginRelPath(rawRelPath);
  if (!relPath) {
    return { ok: false, error: `非法相对路径: ${String(rawRelPath)}` };
  }

  let pluginRootReal: string;
  try {
    const rootLstat = fs.lstatSync(pluginDir);
    if (rootLstat.isSymbolicLink() || !rootLstat.isDirectory()) {
      return { ok: false, error: '插件根目录无效或为符号链接' };
    }
    pluginRootReal = fs.realpathSync(pluginDir);
  } catch {
    return { ok: false, error: '插件目录不存在或不可访问' };
  }

  const segments = relPath.split('/');
  let cursor = pluginRootReal;
  for (let i = 0; i < segments.length; i++) {
    cursor = path.join(cursor, segments[i]);
    let lst: fs.Stats;
    try {
      lst = fs.lstatSync(cursor);
    } catch {
      return { ok: false, error: `文件不存在: ${relPath}` };
    }
    if (lst.isSymbolicLink()) {
      return { ok: false, error: `插件内禁止使用符号链接: ${relPath}` };
    }
    if (i < segments.length - 1) {
      if (!lst.isDirectory()) {
        return { ok: false, error: `路径中间段不是目录: ${relPath}` };
      }
    } else if (!lst.isFile()) {
      return { ok: false, error: `目标不是常规文件: ${relPath}` };
    }
  }

  let realPath: string;
  let stat: fs.Stats;
  try {
    realPath = fs.realpathSync(cursor);
    stat = fs.statSync(realPath);
  } catch {
    return { ok: false, error: `无法读取文件状态: ${relPath}` };
  }

  if (!isStrictlyInsideDir(pluginRootReal, realPath)) {
    return { ok: false, error: `路径越界，已拦截: ${relPath}` };
  }

  const ext = path.extname(relPath).toLowerCase();
  if (opts.allowedExtensions) {
    const allowed = Array.isArray(opts.allowedExtensions)
      ? opts.allowedExtensions.includes(ext)
      : Object.prototype.hasOwnProperty.call(opts.allowedExtensions, ext);
    if (!allowed) {
      return { ok: false, error: `不支持的文件扩展名 (${ext || '无'}): ${relPath}` };
    }
  }

  const maxBytes = opts.maxBytes ?? MAX_ASSET_FILE_BYTES;
  if (stat.size > maxBytes) {
    return { ok: false, error: `文件体积超限 (${stat.size} > ${maxBytes} 字节): ${relPath}` };
  }

  return {
    ok: true,
    relPath,
    absPath: cursor,
    realPath,
    size: stat.size,
    ext,
  };
}

/** 构造受控的 ak-plugin://<pluginId>/<encodedRel>[?v=<hex>] URL（额外编码括号与引号，支持可选内容哈希防缓存）。 */
export function buildPluginAssetUrl(pluginId: string, relPath: string, versionHash?: string): string {
  const encoded = relPath
    .split('/')
    .map((seg) =>
      encodeURIComponent(seg).replace(/[()'!*]/g, (ch) => `%${ch.charCodeAt(0).toString(16).toUpperCase()}`),
    )
    .join('/');
  const suffix = versionHash && VERSION_HASH_RE.test(versionHash) ? `?v=${versionHash}` : '';
  return `${PLUGIN_PROTOCOL_SCHEME}://${pluginId}/${encoded}${suffix}`;
}

/** 严格解析 ak-plugin://<pluginId>/<path>[?v=<hex>]，拒绝任意非法 query/hash/穿越/双重编码分隔符/点段归一化绕过。 */
export function parsePluginAssetUrl(rawUrl: string): { pluginId: string; relPath: string } | null {
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return null;
  const trimmed = rawUrl.trim();
  const schemePrefix = `${PLUGIN_PROTOCOL_SCHEME}://`;
  if (!trimmed.toLowerCase().startsWith(schemePrefix)) return null;

  // 在 WHATWG new URL() 对 %2e%2e / .. 做归一化之前先审查原始路径段，彻底阻止点段穿越尝试
  const afterScheme = trimmed.slice(schemePrefix.length);
  const firstSlash = afterScheme.indexOf('/');
  if (firstSlash <= 0) return null;
  const rawAuthority = afterScheme.slice(0, firstSlash);
  const rawRest = afterScheme.slice(firstSlash + 1);
  if (!rawRest || rawAuthority.includes('@') || rawAuthority.includes(':') || rawRest.includes('#') || rawRest.includes('\\')) {
    return null;
  }

  let rawTail = rawRest;
  const qIdx = rawRest.indexOf('?');
  if (qIdx >= 0) {
    const rawQuery = rawRest.slice(qIdx);
    if (!ALLOWED_VERSION_QUERY_RE.test(rawQuery)) return null;
    rawTail = rawRest.slice(0, qIdx);
  }
  if (!rawTail) return null;

  for (const rawSeg of rawTail.split('/')) {
    if (!rawSeg) return null;
    let decSeg: string;
    try {
      decSeg = decodeURIComponent(rawSeg);
    } catch {
      return null;
    }
    if (!decSeg || decSeg === '.' || decSeg === '..' || decSeg.includes('/') || decSeg.includes('\\') || decSeg.includes('\0')) {
      return null;
    }
  }

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== `${PLUGIN_PROTOCOL_SCHEME}:`) return null;
  if (parsed.username || parsed.password || parsed.port || parsed.hash) return null;
  if (parsed.search && !ALLOWED_VERSION_QUERY_RE.test(parsed.search)) return null;

  const pluginId = parsed.hostname.toLowerCase();
  if (!isValidPluginId(pluginId)) return null;

  const rawPathname = parsed.pathname.replace(/^\/+/, '');
  if (!rawPathname) return null;

  const rawSegments = rawPathname.split('/');
  const decodedSegments: string[] = [];
  for (const seg of rawSegments) {
    if (!seg) return null;
    let decoded: string;
    try {
      decoded = decodeURIComponent(seg);
    } catch {
      return null;
    }
    if (!decoded || decoded === '.' || decoded === '..' || decoded.includes('/') || decoded.includes('\\') || decoded.includes('\0')) {
      return null;
    }
    decodedSegments.push(decoded);
  }

  const relPath = normalizePluginRelPath(decodedSegments.join('/'));
  if (!relPath) return null;

  return { pluginId, relPath };
}

/**
 * 校验 compat.appVersion 约束（支持 `*`、精确版本、`>=`、`>`、`<=`、`<'、`^`、`~` 及空格组合范围）。
 */
export function checkAppVersionCompat(
  constraint: string | undefined,
  currentAppVersion: string,
): { ok: boolean; reason?: string } {
  if (constraint === undefined) return { ok: true };
  if (typeof constraint !== 'string' || !constraint.trim()) {
    return { ok: false, reason: 'compat.appVersion 不能为空字符串' };
  }
  const trimmed = constraint.trim();
  if (trimmed === '*') return { ok: true };

  const cur = parseSemver(currentAppVersion);
  if (!cur) return { ok: true };

  const tokens = trimmed.split(/\s+/).filter(Boolean);
  if (tokens.length === 0 || tokens.length > 4) {
    return { ok: false, reason: `无法解析 compat.appVersion: ${trimmed}` };
  }

  for (const token of tokens) {
    const m = /^(>=|<=|>|<|\^|~|=)?(.+)$/.exec(token);
    if (!m) return { ok: false, reason: `非法版本约束: ${token}` };
    const op = m[1] || '=';
    const verStr = m[2];
    const target = parseSemver(verStr);
    if (!target) {
      return { ok: false, reason: `非法 SemVer 版本号: ${verStr}` };
    }
    const cmp = compareSemver(currentAppVersion, verStr);
    if (op === '=' && cmp !== 0) {
      return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
    }
    if (op === '>=' && cmp < 0) {
      return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
    }
    if (op === '>' && cmp <= 0) {
      return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
    }
    if (op === '<=' && cmp > 0) {
      return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
    }
    if (op === '<' && cmp >= 0) {
      return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
    }
    if (op === '^') {
      const upper =
        target.major > 0
          ? `${target.major + 1}.0.0`
          : target.minor > 0
            ? `0.${target.minor + 1}.0`
            : `0.0.${target.patch + 1}`;
      if (cmp < 0 || compareSemver(currentAppVersion, upper) >= 0) {
        return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
      }
    }
    if (op === '~') {
      const upper = `${target.major}.${target.minor + 1}.0`;
      if (cmp < 0 || compareSemver(currentAppVersion, upper) >= 0) {
        return { ok: false, reason: `需要程序版本 ${trimmed}，当前为 ${currentAppVersion}` };
      }
    }
  }

  return { ok: true };
}
