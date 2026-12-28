/**
 * 主进程在线增量更新引擎（腾讯云 COS 主源 → Cloudflare R2 备源自动回退 + 原生 ak-updater.exe 替换）。
 *
 * 职责边界：
 *   - 零外部 npm 依赖，仅使用 Node 内置 fetch / crypto / zlib / child_process；
 *   - 负责检查 latest.json、SemVer 与 Electron 底座校验、清单差异计算、多源容错流式下载、
 *     逐文件 SHA-256 强校验、本地 staging 与 plan.txt 生成、监听对局防打断保护、以及拉起 ak-updater.exe；
 *   - 与 Electron BrowserWindow / UI 解耦，便于单测全链路覆盖与 v0.3 新界面无冲突接线。
 */
import { spawn } from 'node:child_process';
import * as crypto from 'node:crypto';
import { EventEmitter } from 'node:events';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';

export const DEFAULT_UPDATE_LATEST_URL = 'https://update.954642.xyz/stable/latest.json';
/** 站位求解 fork 不使用原版的更新源（见构造函数）。 */
export const FORK_DISABLES_DEFAULT_FEED = true;
export const DEFAULT_UPDATE_LATEST_URLS = [
  DEFAULT_UPDATE_LATEST_URL,
  'https://arknights-live-1312864400.cos.ap-shanghai.myqcloud.com/stable/latest.json',
];

const SHA256_HEX_RE = /^[a-f0-9]{64}$/i;
const WIN32_RESERVED_NAME_RE = /^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)/i;
const MAX_ZIP_ENTRY_BYTES = 64 * 1024 * 1024;
const MAX_ZIP_TOTAL_BYTES = 256 * 1024 * 1024;
const MAX_ZIP_ENTRIES = 10_000;
const MAX_HTTP_RESPONSE_BYTES = 64 * 1024 * 1024;

export interface AppManifestFileEntry {
  size: number;
  sha256: string;
}

export interface AppManifest {
  schemaVersion: number;
  appVersion: string;
  electronVersion: string;
  arch?: string;
  builtAt?: string;
  simUpstream?: { commit?: string | null; commitDate?: string | null } | null;
  files: Record<string, AppManifestFileEntry>;
}

export interface UpdateSource {
  id: string;
  label: string;
  manifestUrl: string;
  filesBaseUrl: string;
  patchZipUrl?: string;
}

export interface UpdateFeed {
  schemaVersion: number;
  channel: string;
  version: string;
  electronVersion: string;
  arch?: string;
  publishedAt?: string;
  simUpstream?: { commit?: string | null; commitDate?: string | null } | null;
  releaseNotes?: string[];
  releaseNotesMarkdown?: string;
  sources?: UpdateSource[];
  manifestUrl?: string;
  manifestSha256: string;
  filesBaseUrl?: string;
  patchZip?: {
    url?: string;
    size: number;
    sha256: string;
  };
  portableZip?: {
    url: string;
    fallbackUrl?: string;
    size?: number;
    sha256?: string;
  };
  minAutoUpdateVersion?: string;
}

export type UpdateStatus =
  | 'idle'
  | 'checking'
  | 'up-to-date'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'full-required'
  | 'applying'
  | 'error';

export interface UpdateState {
  /** 用户主动发起的安装校验，下载就绪后仍需确认重启。 */
  repair?: boolean;
  status: UpdateStatus;
  currentVersion: string;
  electronVersion: string;
  latestVersion?: string;
  targetElectronVersion?: string;
  publishedAt?: string;
  releaseNotes: string[];
  releaseNotesMarkdown?: string;
  activeSourceId?: string;
  activeSourceLabel?: string;
  downloadMode?: 'files' | 'patch-zip';
  filesTotal: number;
  filesDone: number;
  bytesTotal: number;
  bytesDone: number;
  percent: number;
  removedCount: number;
  stagedPlanPath?: string;
  portableZip?: UpdateFeed['portableZip'];
  deferredReason?: string;
  fullRequiredReason?: string;
  error?: string;
  checkedAt?: string;
}

export interface ManifestDiffItem {
  rel: string;
  size: number;
  sha256: string;
}

export interface ManifestDiff {
  changed: ManifestDiffItem[];
  removed: string[];
  changedBytes: number;
}

export interface UpdaterServiceOptions {
  currentVersion: string;
  electronVersion: string;
  isPackaged: boolean;
  resourcesDir: string;
  manifestFile: string;
  updatesDir: string;
  updaterExe: string;
  restartExe?: string;
  logsDir?: string;
  latestUrls?: string[];
  isLiveActive?: () => boolean;
  quitApp?: () => void;
  fetchFn?: typeof fetch;
  spawnFn?: typeof spawn;
  allowDevApply?: boolean;
  timeoutMs?: number;
  concurrency?: number;
  pid?: number;
  log?: (level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>) => void;
}

export interface ApplyUpdateResult {
  ok: boolean;
  deferred?: boolean;
  reason?: string;
  planPath?: string;
  runnerExe?: string;
}

// ── 纯工具函数（SemVer / URL 协议 / 路径安全 / CRC32 / 内置 ZIP 解压）─────────

interface ParsedSemver {
  major: number;
  minor: number;
  patch: number;
  prerelease: Array<string | number>;
}

export function parseSemver(raw: string): ParsedSemver | null {
  const s = String(raw || '').trim().replace(/^v/i, '');
  const m = s.match(
    /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/,
  );
  if (!m) return null;
  const prerelease = m[4]
    ? m[4].split('.').map((p) => (/^\d+$/.test(p) ? Number(p) : p))
    : [];
  return {
    major: Number(m[1]),
    minor: Number(m[2]),
    patch: Number(m[3]),
    prerelease,
  };
}

export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return String(a).localeCompare(String(b));
  if (pa.major !== pb.major) return pa.major - pb.major;
  if (pa.minor !== pb.minor) return pa.minor - pb.minor;
  if (pa.patch !== pb.patch) return pa.patch - pb.patch;
  const aPre = pa.prerelease;
  const bPre = pb.prerelease;
  if (aPre.length === 0 && bPre.length === 0) return 0;
  if (aPre.length === 0) return 1;
  if (bPre.length === 0) return -1;
  const len = Math.max(aPre.length, bPre.length);
  for (let i = 0; i < len; i++) {
    if (i >= aPre.length) return -1;
    if (i >= bPre.length) return 1;
    const x = aPre[i];
    const y = bPre[i];
    if (x === y) continue;
    if (typeof x === 'number' && typeof y === 'number') return x - y;
    if (typeof x === 'number') return -1;
    if (typeof y === 'number') return 1;
    return String(x).localeCompare(String(y));
  }
  return 0;
}

export function isAllowedUpdateUrl(raw: string): boolean {
  if (typeof raw !== 'string' || !raw.trim()) return false;
  try {
    const u = new URL(raw.trim());
    if (u.protocol === 'https:') return true;
    if (u.protocol === 'http:' && (u.hostname === '127.0.0.1' || u.hostname === 'localhost' || u.hostname === '[::1]')) {
      return true;
    }
    return false;
  } catch {
    return false;
  }
}

export function isSafeRelPath(rel: string): boolean {
  if (typeof rel !== 'string' || !rel || rel.length > 512) return false;
  if (rel.startsWith('/') || rel.startsWith('\\') || /[<>:"|?*\x00-\x1f]/.test(rel)) {
    return false;
  }
  const parts = rel.split(/[\\/]/);
  for (const seg of parts) {
    if (!seg || seg === '.' || seg === '..') return false;
    if (seg.endsWith('.') || seg.endsWith(' ')) return false;
    if (WIN32_RESERVED_NAME_RE.test(seg)) return false;
  }
  return true;
}

export function sha256Buffer(buf: Buffer): string {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

const CRC32_TABLE = (() => {
  const tbl = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    tbl[i] = c >>> 0;
  }
  return tbl;
})();

function crc32Buffer(buf: Buffer): number {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

/**
 * 纯 Node ZIP 解包器（兼容 build-patch.js 产出的 STORE/DEFLATE + UTF-8 文件名 ZIP，
 * 附带 EOCD 注释边界校验、ZIP64/加密/重名拒绝、单文件与总解压上限防炸弹、CRC32 与路径穿越校验）。
 */
export function extractZipEntries(
  zipBuf: Buffer,
  limits: { maxEntryBytes?: number; maxTotalBytes?: number; maxEntries?: number } = {},
): Map<string, Buffer> {
  const maxEntryBytes = limits.maxEntryBytes ?? MAX_ZIP_ENTRY_BYTES;
  const maxTotalBytes = limits.maxTotalBytes ?? MAX_ZIP_TOTAL_BYTES;
  const maxEntries = limits.maxEntries ?? MAX_ZIP_ENTRIES;

  if (zipBuf.length < 22) throw new Error('ZIP 文件损坏（长度不足）');
  let eocdOffset = -1;
  const minOffset = Math.max(0, zipBuf.length - 65557);
  for (let i = zipBuf.length - 22; i >= minOffset; i--) {
    if (zipBuf.readUInt32LE(i) === 0x06054b50) {
      const commentLen = zipBuf.readUInt16LE(i + 20);
      if (i + 22 + commentLen === zipBuf.length) {
        eocdOffset = i;
        break;
      }
    }
  }
  if (eocdOffset < 0) throw new Error('ZIP 文件缺少合法中央目录结束记录（EOCD）');

  const totalEntries = zipBuf.readUInt16LE(eocdOffset + 10);
  const centralSize = zipBuf.readUInt32LE(eocdOffset + 12);
  const centralOffset = zipBuf.readUInt32LE(eocdOffset + 16);
  if (totalEntries === 0xffff || centralSize === 0xffffffff || centralOffset === 0xffffffff) {
    throw new Error('不支持 ZIP64 格式压缩包');
  }
  if (totalEntries > maxEntries) {
    throw new Error(`ZIP 条目数超限 (${totalEntries} > ${maxEntries})`);
  }
  if (centralOffset + centralSize > eocdOffset) {
    throw new Error('ZIP 中央目录越界');
  }

  const out = new Map<string, Buffer>();
  const seenLower = new Set<string>();
  let cumulativeBytes = 0;
  let cursor = centralOffset;

  for (let i = 0; i < totalEntries; i++) {
    if (cursor + 46 > centralOffset + centralSize) throw new Error('ZIP 中央目录项截断');
    if (zipBuf.readUInt32LE(cursor) !== 0x02014b50) throw new Error('ZIP 中央目录签名无效');

    const flags = zipBuf.readUInt16LE(cursor + 8);
    const method = zipBuf.readUInt16LE(cursor + 10);
    const expectedCrc = zipBuf.readUInt32LE(cursor + 16);
    const compSize = zipBuf.readUInt32LE(cursor + 20);
    const uncompSize = zipBuf.readUInt32LE(cursor + 24);
    const nameLen = zipBuf.readUInt16LE(cursor + 28);
    const extraLen = zipBuf.readUInt16LE(cursor + 30);
    const commentLen = zipBuf.readUInt16LE(cursor + 32);
    const localOffset = zipBuf.readUInt32LE(cursor + 42);

    const entryEnd = cursor + 46 + nameLen + extraLen + commentLen;
    if (entryEnd > centralOffset + centralSize) {
      throw new Error('ZIP 中央目录文件名或扩展区越界');
    }

    const rawName = zipBuf.subarray(cursor + 46, cursor + 46 + nameLen).toString('utf8').replace(/\\/g, '/');
    cursor = entryEnd;

    if (rawName.endsWith('/')) continue;
    if ((flags & 0x0001) !== 0) {
      throw new Error(`不支持加密 ZIP 条目: ${rawName}`);
    }
    if (compSize === 0xffffffff || uncompSize === 0xffffffff || localOffset === 0xffffffff) {
      throw new Error(`不支持 ZIP64 条目: ${rawName}`);
    }
    if (!isSafeRelPath(rawName)) {
      throw new Error(`ZIP 包含非法路径条目: ${rawName}`);
    }
    const lowerName = rawName.toLowerCase();
    if (seenLower.has(lowerName)) {
      throw new Error(`ZIP 包含重复或大小写冲突条目: ${rawName}`);
    }
    seenLower.add(lowerName);

    if (uncompSize > maxEntryBytes) {
      throw new Error(`ZIP 单文件解压体积超限 (${rawName}: ${uncompSize} > ${maxEntryBytes})`);
    }
    if (cumulativeBytes + uncompSize > maxTotalBytes) {
      throw new Error(`ZIP 累计解压体积超限 (> ${maxTotalBytes})`);
    }

    if (localOffset + 30 > zipBuf.length || zipBuf.readUInt32LE(localOffset) !== 0x04034b50) {
      throw new Error(`ZIP 本地文件头损坏: ${rawName}`);
    }
    const localNameLen = zipBuf.readUInt16LE(localOffset + 26);
    const localExtraLen = zipBuf.readUInt16LE(localOffset + 28);
    const dataStart = localOffset + 30 + localNameLen + localExtraLen;
    const dataEnd = dataStart + compSize;
    if (dataEnd > zipBuf.length) throw new Error(`ZIP 文件数据越界: ${rawName}`);

    const compSlice = zipBuf.subarray(dataStart, dataEnd);
    let data: Buffer;
    if (method === 0) {
      if (compSize !== uncompSize) throw new Error(`ZIP STORE 条目长度不一致: ${rawName}`);
      data = Buffer.from(compSlice);
    } else if (method === 8) {
      data = zlib.inflateRawSync(compSlice, { maxOutputLength: Math.max(1, Math.min(uncompSize, maxEntryBytes)) });
    } else {
      throw new Error(`ZIP 不支持的压缩方式 (${method}): ${rawName}`);
    }
    if (data.length !== uncompSize) {
      throw new Error(`ZIP 解压长度不匹配: ${rawName}`);
    }
    if (crc32Buffer(data) !== expectedCrc) {
      throw new Error(`ZIP CRC32 校验失败: ${rawName}`);
    }
    cumulativeBytes += data.length;
    out.set(rawName, data);
  }
  return out;
}

export function sanitizePortableZip(raw: UpdateFeed['portableZip']): UpdateFeed['portableZip'] | undefined {
  if (!raw || !isAllowedUpdateUrl(raw.url)) return undefined;
  const fallbackUrl = raw.fallbackUrl && isAllowedUpdateUrl(raw.fallbackUrl) ? raw.fallbackUrl.trim() : undefined;
  return {
    url: raw.url.trim(),
    ...(fallbackUrl ? { fallbackUrl } : {}),
    ...(typeof raw.size === 'number' && Number.isFinite(raw.size) ? { size: raw.size } : {}),
    ...(typeof raw.sha256 === 'string' && SHA256_HEX_RE.test(raw.sha256) ? { sha256: raw.sha256.toLowerCase() } : {}),
  };
}

export function normalizeFeedSources(feed: UpdateFeed): UpdateSource[] {
  const list: UpdateSource[] = [];
  if (Array.isArray(feed.sources)) {
    for (const s of feed.sources) {
      if (
        s &&
        s.id &&
        isAllowedUpdateUrl(s.manifestUrl) &&
        isAllowedUpdateUrl(s.filesBaseUrl)
      ) {
        const patchZipUrl = s.patchZipUrl && isAllowedUpdateUrl(s.patchZipUrl) ? String(s.patchZipUrl).trim() : undefined;
        list.push({
          id: String(s.id),
          label: String(s.label || s.id),
          manifestUrl: String(s.manifestUrl).trim(),
          filesBaseUrl: String(s.filesBaseUrl).trim().replace(/\/+$/, ''),
          ...(patchZipUrl ? { patchZipUrl } : {}),
        });
      }
    }
  }
  if (
    list.length === 0 &&
    feed.manifestUrl &&
    feed.filesBaseUrl &&
    isAllowedUpdateUrl(feed.manifestUrl) &&
    isAllowedUpdateUrl(feed.filesBaseUrl)
  ) {
    const patchZipUrl = feed.patchZip?.url && isAllowedUpdateUrl(feed.patchZip.url) ? String(feed.patchZip.url).trim() : undefined;
    list.push({
      id: 'default',
      label: '默认更新源',
      manifestUrl: String(feed.manifestUrl).trim(),
      filesBaseUrl: String(feed.filesBaseUrl).trim().replace(/\/+$/, ''),
      ...(patchZipUrl ? { patchZipUrl } : {}),
    });
  }
  return list;
}

export function computeManifestDiff(
  localManifest: AppManifest | null,
  remoteManifest: AppManifest,
  resourcesDir?: string,
): ManifestDiff {
  const localFiles = localManifest?.files || {};
  const remoteFiles = remoteManifest.files || {};
  const changed: ManifestDiffItem[] = [];
  const seenRemoteLower = new Set<string>();
  let changedBytes = 0;

  for (const [rel, meta] of Object.entries(remoteFiles)) {
    if (!isSafeRelPath(rel)) {
      throw new Error(`远端清单包含非法路径: ${rel}`);
    }
    const lower = rel.replace(/\\/g, '/').toLowerCase();
    if (seenRemoteLower.has(lower)) {
      throw new Error(`远端清单包含 Windows 大小写冲突路径: ${rel}`);
    }
    seenRemoteLower.add(lower);
    if (!meta || typeof meta.sha256 !== 'string' || !SHA256_HEX_RE.test(meta.sha256)) {
      throw new Error(`远端清单缺少有效 sha256: ${rel}`);
    }
    const localEntry = localFiles[rel];
    const missingOnDisk = resourcesDir ? !fs.existsSync(path.join(resourcesDir, rel)) : false;
    if (!localEntry || localEntry.sha256 !== meta.sha256 || missingOnDisk) {
      const size = Number(meta.size) || 0;
      changed.push({ rel, size, sha256: meta.sha256.toLowerCase() });
      changedBytes += size;
    }
  }
  changed.sort((a, b) => a.rel.localeCompare(b.rel));

  const removed: string[] = [];
  for (const rel of Object.keys(localFiles)) {
    if (remoteFiles[rel]) continue;
    if (!isSafeRelPath(rel)) continue;
    removed.push(rel);
  }
  removed.sort();

  return { changed, removed, changedBytes };
}

// 修复只信任已校验的远端清单。逐个异步读取，不用本地清单推断文件完整性或删除项。
async function scanInstallation(
  root: string, target: AppManifest, signal: AbortSignal, progress: (done: number, total: number) => void,
): Promise<ManifestDiff> {
  const files = computeManifestDiff(null, target).changed;
  const diff: ManifestDiff = { changed: [], removed: [], changedBytes: 0 };
  progress(0, files.length);
  for (const [i, item] of files.entries()) {
    signal.throwIfAborted();
    const file = path.join(root, item.rel);
    let matches = false;
    try {
      const stat = await fs.promises.lstat(file);
      if (!stat.isFile()) throw new Error('目标不是普通文件');
      if (stat.size === item.size) {
        const hash = crypto.createHash('sha256');
        for await (const chunk of fs.createReadStream(file, { signal })) hash.update(chunk);
        matches = hash.digest('hex') === item.sha256;
      }
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== 'ENOENT') {
        throw new Error('无法检查文件，请关闭占用它的程序后重试：' + item.rel);
      }
    }
    if (!matches) {
      diff.changed.push(item);
      diff.changedBytes += item.size;
    }
    if ((i + 1) % 32 === 0 || i + 1 === files.length) progress(i + 1, files.length);
  }
  return diff;
}

function assertSingleLineValue(label: string, val: string): string {
  if (/[\r\n\0]/.test(val)) {
    throw new Error(`更新计划字段 ${label} 包含非法换行或空字符`);
  }
  return val;
}

export function formatUpdatePlan(opts: {
  pid: number;
  resourcesDir: string;
  stageDir: string;
  backupDir: string;
  restartExe?: string;
  restartArgs?: string[];
  logFile?: string;
  statusFile?: string;
  waitTimeoutMs?: number;
  retryAttempts?: number;
  retryDelayMs?: number;
  restartOnFail?: boolean;
  cleanupStage?: boolean;
  applyFiles: string[];
  removeFiles: string[];
}): string {
  const lines: string[] = [
    'VERSION=1',
    `PID=${Math.max(0, Math.floor(opts.pid))}`,
    `WAIT_TIMEOUT_MS=${opts.waitTimeoutMs ?? 20000}`,
    ...(opts.retryAttempts ? [`RETRY_ATTEMPTS=${opts.retryAttempts}`] : []),
    ...(opts.retryDelayMs ? [`RETRY_DELAY_MS=${opts.retryDelayMs}`] : []),
    `RESTART_ON_FAIL=${opts.restartOnFail ? '1' : '0'}`,
    `CLEANUP_STAGE=${opts.cleanupStage === false ? '0' : '1'}`,
    `RESOURCES_DIR=${assertSingleLineValue('RESOURCES_DIR', path.resolve(opts.resourcesDir))}`,
    `STAGE_DIR=${assertSingleLineValue('STAGE_DIR', path.resolve(opts.stageDir))}`,
    `BACKUP_DIR=${assertSingleLineValue('BACKUP_DIR', path.resolve(opts.backupDir))}`,
  ];
  if (opts.restartExe) lines.push(`RESTART_EXE=${assertSingleLineValue('RESTART_EXE', path.resolve(opts.restartExe))}`);
  for (const arg of opts.restartArgs || []) {
    if (arg) lines.push(`RESTART_ARG=${assertSingleLineValue('RESTART_ARG', arg)}`);
  }
  if (opts.logFile) lines.push(`LOG_FILE=${assertSingleLineValue('LOG_FILE', path.resolve(opts.logFile))}`);
  if (opts.statusFile) lines.push(`STATUS_FILE=${assertSingleLineValue('STATUS_FILE', path.resolve(opts.statusFile))}`);

  // 严格先 REMOVE、再普通 APPLY、最后 APPLY=app-manifest.json：
  // 1) 在 Windows 大小写不敏感 NTFS 上，避免仅改大小写重命名时后面的 REMOVE 误删刚写入的新文件；
  // 2) 确保 app-manifest.json 始终作为最后一步事务提交标记写入。
  for (const rel of opts.removeFiles) {
    if (!isSafeRelPath(rel)) throw new Error(`更新计划包含非法 REMOVE 路径: ${rel}`);
    lines.push(`REMOVE=${assertSingleLineValue('REMOVE', rel.replace(/\\/g, '/'))}`);
  }
  const normalApply: string[] = [];
  let hasManifestApply = false;
  for (const rel of opts.applyFiles) {
    if (!isSafeRelPath(rel)) throw new Error(`更新计划包含非法 APPLY 路径: ${rel}`);
    const norm = rel.replace(/\\/g, '/');
    if (norm.toLowerCase() === 'app-manifest.json') {
      hasManifestApply = true;
    } else {
      normalApply.push(norm);
    }
  }
  for (const rel of normalApply) {
    lines.push(`APPLY=${assertSingleLineValue('APPLY', rel)}`);
  }
  if (hasManifestApply) {
    lines.push('APPLY=app-manifest.json');
  }
  return `${lines.join('\n')}\n`;
}

// ── 主更新服务 ────────────────────────────────────────────────────────────────

export class UpdaterService extends EventEmitter {
  private readonly opts: Required<
    Pick<
      UpdaterServiceOptions,
      'currentVersion' | 'electronVersion' | 'isPackaged' | 'resourcesDir' | 'manifestFile' | 'updatesDir' | 'updaterExe'
    >
  > &
    UpdaterServiceOptions;
  private readonly fetchFn: typeof fetch;
  private readonly spawnFn: typeof spawn;
  private readonly latestUrls: string[];
  private readonly timeoutMs: number;
  private readonly concurrency: number;

  private state: UpdateState;
  private latestFeed: UpdateFeed | null = null;
  private remoteManifest: AppManifest | null = null;
  private remoteManifestBuf: Buffer | null = null;
  private pendingDiff: ManifestDiff | null = null;
  private sources: UpdateSource[] = [];
  private preferredSourceIdx = 0;
  private scanAbort: AbortController | null = null;
  private downloadAbort: AbortController | null = null;
  private downloadCancelledByUser = false;
  private inFlightCheck: Promise<UpdateState> | null = null;
  private inFlightDownload: Promise<UpdateState> | null = null;

  constructor(options: UpdaterServiceOptions) {
    super();
    this.opts = { ...options };
    this.fetchFn = options.fetchFn || fetch;
    this.spawnFn = options.spawnFn || spawn;
    this.timeoutMs = options.timeoutMs ?? 25_000;
    this.concurrency = Math.max(1, options.concurrency ?? 4);
    const envUrl = process.env.AK_UPDATE_URL?.trim();
    // 站位求解 fork：默认不连原版更新源。原版的增量包会把本 fork 的文件（求解器、改过的界面）换回原版并删掉
    // sh_place.exe 与 vendor/placement-solver，所以只在显式给了 AK_UPDATE_URL / latestUrls 时才检查更新。
    const rawLatestUrls =
      options.latestUrls && options.latestUrls.length > 0
        ? options.latestUrls
        : envUrl
          ? [envUrl]
          : FORK_DISABLES_DEFAULT_FEED
            ? []
            : [...DEFAULT_UPDATE_LATEST_URLS];
    this.latestUrls = rawLatestUrls.filter((u) => isAllowedUpdateUrl(u));

    this.state = {
      status: 'idle',
      currentVersion: options.currentVersion,
      electronVersion: options.electronVersion,
      releaseNotes: [],
      filesTotal: 0,
      filesDone: 0,
      bytesTotal: 0,
      bytesDone: 0,
      percent: 0,
      removedCount: 0,
    };
  }

  getState(): UpdateState {
    return { ...this.state, releaseNotes: [...this.state.releaseNotes] };
  }

  private setState(patch: Partial<UpdateState>): UpdateState {
    this.state = { ...this.state, ...patch };
    const snap = this.getState();
    this.emit('state', snap);
    return snap;
  }

  private log(level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>): void {
    this.opts.log?.(level, msg, meta);
  }

  private readLocalManifest(): AppManifest | null {
    try {
      if (!fs.existsSync(this.opts.manifestFile)) return null;
      const parsed = JSON.parse(fs.readFileSync(this.opts.manifestFile, 'utf8')) as AppManifest;
      if (parsed?.schemaVersion === 1 && parsed.files && typeof parsed.files === 'object') {
        return parsed;
      }
    } catch (err) {
      this.log('warn', '读取本地 app-manifest.json 失败', { error: String(err) });
    }
    return null;
  }

  private async fetchBuffer(
    url: string,
    signal?: AbortSignal,
    onChunk?: (chunkBytes: number) => void,
  ): Promise<Buffer> {
    if (signal?.aborted) throw new Error('已取消更新下载');
    const connectTimeoutMs = Math.min(this.timeoutMs, 15_000);
    const idleTimeoutMs = this.timeoutMs;
    const ac = new AbortController();
    let timer = setTimeout(() => ac.abort(new Error(`连接超时 (${connectTimeoutMs}ms)`)), connectTimeoutMs);
    const resetIdle = () => {
      clearTimeout(timer);
      timer = setTimeout(() => ac.abort(new Error(`读取超时 (${idleTimeoutMs}ms 无数据)`)), idleTimeoutMs);
    };
    const onOuterAbort = () => ac.abort(signal?.reason);
    signal?.addEventListener('abort', onOuterAbort, { once: true });
    let activeReader: ReadableStreamDefaultReader<Uint8Array> | null = null;
    try {
      const res = await this.fetchFn(url, { method: 'GET', signal: ac.signal });
      if (!res.ok) {
        await res.body?.cancel().catch(() => {});
        throw new Error(`HTTP ${res.status}`);
      }
      if (!res.body || typeof res.body.getReader !== 'function') {
        resetIdle();
        const buf = Buffer.from(await res.arrayBuffer());
        if (buf.length > MAX_HTTP_RESPONSE_BYTES) {
          throw new Error(`响应体超出上限 (${buf.length} > ${MAX_HTTP_RESPONSE_BYTES})`);
        }
        onChunk?.(buf.length);
        return buf;
      }
      resetIdle();
      const reader = res.body.getReader();
      activeReader = reader;
      const chunks: Buffer[] = [];
      let total = 0;
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        resetIdle();
        const piece = Buffer.from(value.buffer, value.byteOffset, value.byteLength);
        total += piece.length;
        if (total > MAX_HTTP_RESPONSE_BYTES) {
          throw new Error(`响应体超出上限 (${total} > ${MAX_HTTP_RESPONSE_BYTES})`);
        }
        chunks.push(piece);
        onChunk?.(piece.length);
      }
      activeReader = null;
      return Buffer.concat(chunks, total);
    } catch (err) {
      if (activeReader) {
        await activeReader.cancel().catch(() => {});
        activeReader = null;
      }
      throw err;
    } finally {
      clearTimeout(timer);
      signal?.removeEventListener('abort', onOuterAbort);
    }
  }

  /**
   * 按当前优选源顺序（COS → R2）尝试拉取并校验 SHA-256，任意源失败自动无缝切到下一个源。
   */
  private async fetchFromSources(
    buildUrl: (src: UpdateSource) => string | null,
    expectedSha256: string,
    signal?: AbortSignal,
    onProgressBytes?: (receivedBytes: number) => void,
  ): Promise<{ buf: Buffer; source: UpdateSource }> {
    if (!SHA256_HEX_RE.test(expectedSha256)) {
      throw new Error('缺少合法的 SHA-256 校验值');
    }
    if (this.sources.length === 0) throw new Error('更新源列表为空');
    const errors: string[] = [];
    const total = this.sources.length;
    const startIdx = this.preferredSourceIdx % total;

    for (let offset = 0; offset < total; offset++) {
      if (signal?.aborted) throw new Error('已取消更新下载');
      const idx = (startIdx + offset) % total;
      const src = this.sources[idx];
      const url = buildUrl(src);
      if (!url || !isAllowedUpdateUrl(url)) continue;
      let received = 0;
      try {
        const buf = await this.fetchBuffer(url, signal, (n) => {
          received += n;
          onProgressBytes?.(received);
        });
        const actual = sha256Buffer(buf);
        if (actual !== expectedSha256.toLowerCase()) {
          throw new Error(`SHA-256 校验失败 (got ${actual.slice(0, 10)}...)`);
        }
        // 仅当本次确实从当前优选源出发发生回退时才更新 preferredSourceIdx，避免并发慢请求把已切好的源翻回去
        if (offset > 0 && startIdx === this.preferredSourceIdx) {
          this.preferredSourceIdx = idx;
          this.setState({ activeSourceId: src.id, activeSourceLabel: src.label });
        } else if (!this.state.activeSourceId) {
          this.setState({ activeSourceId: src.id, activeSourceLabel: src.label });
        }
        return { buf, source: src };
      } catch (err) {
        if (signal?.aborted) throw new Error('已取消更新下载');
        const msg = err instanceof Error ? err.message : String(err);
        errors.push(`${src.id}: ${msg}`);
        this.log('warn', `更新源 ${src.id} 下载失败，准备回退备源`, { url, error: msg });
      }
    }
    throw new Error(`所有更新源均不可用（${errors.join('；')}）`);
  }

  private async fetchLatestFeed(signal?: AbortSignal): Promise<UpdateFeed> {
    if (this.latestUrls.length === 0) {
      throw new Error(
        FORK_DISABLES_DEFAULT_FEED
          ? '这是带站位求解的 fork 版本，不使用原版的自动更新；新版本请到 GitHub 上 shaojiaxuan/arknights-live 的 Releases 下载'
          : '未配置合法的 HTTPS 更新入口 URL',
      );
    }
    const errors: string[] = [];
    for (const url of this.latestUrls) {
      try {
        const buf = await this.fetchBuffer(url, signal);
        const feed = JSON.parse(buf.toString('utf8')) as UpdateFeed;
        if (
          !feed ||
          feed.schemaVersion !== 1 ||
          typeof feed.version !== 'string' ||
          !parseSemver(feed.version) ||
          /[\\/]/.test(feed.version) ||
          !isSafeRelPath(`v${feed.version}`) ||
          typeof feed.electronVersion !== 'string' ||
          !feed.electronVersion.trim() ||
          typeof feed.manifestSha256 !== 'string' ||
          !SHA256_HEX_RE.test(feed.manifestSha256)
        ) {
          throw new Error('latest.json 格式不合法、版本号非法或缺少有效 manifestSha256');
        }
        return feed;
      } catch (err) {
        errors.push(`${url}: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    throw new Error(`获取更新清单失败（${errors.join('；')}）`);
  }

  /** 暂存目录可能被清理，失效后允许重新检查和修复。 */
  private readyPlan(): string | undefined {
    if (this.state.status !== 'ready') return;
    const plan = this.state.stagedPlanPath;
    try {
      if (plan && fs.statSync(plan).isFile()) return plan;
    } catch { /* 暂存计划不可访问，同样需要重新生成。 */ }
    this.setState({
      status: 'error', stagedPlanPath: undefined, deferredReason: undefined, percent: 0,
      error: this.state.repair ? '修复文件已失效，请重试修复' : '更新文件已失效，请重新检查更新',
    });
  }

  /** 与普通更新互斥，不覆盖已就绪的替换计划。 */
  async repairInstallation(): Promise<UpdateState> {
    if (this.inFlightCheck || this.inFlightDownload || this.state.status === 'applying' || this.readyPlan()) {
      return this.getState();
    }
    const controller = new AbortController();
    this.scanAbort = controller;
    const task = this.doCheckForUpdates(controller.signal);
    this.inFlightCheck = task;
    let result: UpdateState;
    try {
      result = await task;
    } finally {
      this.inFlightCheck = null;
      this.scanAbort = null;
    }
    // 同版本自动准备修复；跨版本先由用户确认要下载更新。
    if (result.status === 'available' && result.latestVersion === this.opts.currentVersion) {
      return this.downloadUpdate();
    }
    return result;
  }

  /** 1. 检查更新：比对版本与 Electron 底座，拉取远端清单并计算精确差异。 */
  async checkForUpdates(): Promise<UpdateState> {
    if (this.inFlightCheck) return this.inFlightCheck;
    if (this.state.status === 'downloading' || this.state.status === 'applying' ||
        (this.state.repair && this.readyPlan())) {
      return this.getState();
    }

    const task = this.doCheckForUpdates();
    this.inFlightCheck = task;
    try {
      return await task;
    } finally {
      if (this.inFlightCheck === task) this.inFlightCheck = null;
    }
  }

  private async doCheckForUpdates(signal?: AbortSignal): Promise<UpdateState> {
    const repair = Boolean(signal);
    this.remoteManifest = null;
    this.remoteManifestBuf = null;
    this.pendingDiff = null;
    this.setState({
      status: 'checking',
      repair,
      filesDone: 0, filesTotal: 0, percent: 0, bytesDone: 0, bytesTotal: 0,
      removedCount: 0, downloadMode: undefined, portableZip: undefined,
      latestVersion: undefined, activeSourceId: undefined, activeSourceLabel: undefined,
      releaseNotes: [], releaseNotesMarkdown: undefined,
      error: undefined,
      deferredReason: undefined,
      fullRequiredReason: undefined,
      stagedPlanPath: undefined,
    });

    try {
      if (repair && !this.opts.isPackaged && !this.opts.allowDevApply) throw new Error('请在完整便携版中使用文件修复');
      const feed = await this.fetchLatestFeed(signal);
      signal?.throwIfAborted();
      this.latestFeed = feed;
      this.sources = normalizeFeedSources(feed);
      this.preferredSourceIdx = 0;

      const checkedAt = new Date().toISOString();
      const notes = Array.isArray(feed.releaseNotes) ? feed.releaseNotes.map(String) : [];
      const notesMarkdown =
        typeof feed.releaseNotesMarkdown === 'string' && feed.releaseNotesMarkdown.trim()
          ? feed.releaseNotesMarkdown.trim().slice(0, 65536)
          : undefined;
      const portableZip = sanitizePortableZip(feed.portableZip);
      const cmp = compareSemver(feed.version, this.opts.currentVersion);
      if (repair && (cmp < 0 || (cmp === 0 && feed.version !== this.opts.currentVersion))) {
        throw new Error('更新源没有当前版本的清单，已停止修复以避免降级');
      }
      if (!repair && cmp <= 0) {
        return this.setState({
          status: 'up-to-date',
          latestVersion: feed.version,
          targetElectronVersion: feed.electronVersion,
          publishedAt: feed.publishedAt,
          releaseNotes: notes,
          releaseNotesMarkdown: notesMarkdown,
          portableZip,
          checkedAt,
        });
      }

      // Electron 底座变化或低于最低在线增量版本 → 引导下载完整便携包（夸克 + GitHub）
      if (feed.electronVersion !== this.opts.electronVersion) {
        return this.setState({
          status: 'full-required', repair: false,
          latestVersion: feed.version,
          targetElectronVersion: feed.electronVersion,
          publishedAt: feed.publishedAt,
          releaseNotes: notes,
          releaseNotesMarkdown: notesMarkdown,
          portableZip,
          fullRequiredReason: `新版 Electron 运行时已由 ${this.opts.electronVersion} 升级至 ${feed.electronVersion}，需要下载完整便携包更新`,
          checkedAt,
        });
      }
      if (feed.minAutoUpdateVersion && compareSemver(this.opts.currentVersion, feed.minAutoUpdateVersion) < 0) {
        return this.setState({
          status: 'full-required', repair: false,
          latestVersion: feed.version,
          targetElectronVersion: feed.electronVersion,
          publishedAt: feed.publishedAt,
          releaseNotes: notes,
          releaseNotesMarkdown: notesMarkdown,
          portableZip,
          fullRequiredReason: `当前版本 v${this.opts.currentVersion} 低于在线增量更新最低基线 v${feed.minAutoUpdateVersion}，请先下载完整便携包升级一次`,
          checkedAt,
        });
      }

      // 拉取并强校验远端 app-manifest.json（COS 优先，失败自动切 R2）
      const { buf: manifestBuf, source } = await this.fetchFromSources(
        (s) => s.manifestUrl,
        feed.manifestSha256,
        signal,
      );
      const remoteManifest = JSON.parse(manifestBuf.toString('utf8')) as AppManifest;
      if (
        remoteManifest.schemaVersion !== 1 ||
        remoteManifest.appVersion !== feed.version ||
        remoteManifest.electronVersion !== feed.electronVersion ||
        !remoteManifest.files ||
        typeof remoteManifest.files !== 'object' ||
        Array.isArray(remoteManifest.files) ||
        Object.keys(remoteManifest.files).length === 0
      ) {
        throw new Error(`远端清单不合法或与 latest.json (${feed.version}/${feed.electronVersion}) 不一致`);
      }

      let diff: ManifestDiff;
      if (signal) {
        if (remoteManifest.arch && remoteManifest.arch !== process.arch) throw new Error('安装包架构不匹配');
        this.setState({ latestVersion: feed.version });
        diff = await scanInstallation(this.opts.resourcesDir, remoteManifest, signal, (filesDone, filesTotal) => {
          this.setState({ filesDone, filesTotal, percent: Math.floor(filesDone * 100 / filesTotal) });
        });
        signal.throwIfAborted();
        if (cmp === 0 && !diff.changed.length) {
          const local = await fs.promises.readFile(this.opts.manifestFile).catch(() => null);
          signal.throwIfAborted();
          if (local?.equals(manifestBuf)) return this.setState({ status: 'up-to-date', checkedAt, percent: 100 });
        }
      } else {
        diff = computeManifestDiff(this.readLocalManifest(), remoteManifest, this.opts.isPackaged ? this.opts.resourcesDir : undefined);
      }
      this.remoteManifest = remoteManifest;
      this.remoteManifestBuf = manifestBuf;
      this.pendingDiff = diff;

      const usePatchZip = this.shouldUsePatchZip(feed, diff);
      const bytesTotal = usePatchZip && feed.patchZip ? feed.patchZip.size : diff.changedBytes;

      return this.setState({
        status: 'available',
        latestVersion: feed.version,
        targetElectronVersion: feed.electronVersion,
        publishedAt: feed.publishedAt,
        releaseNotes: notes,
        releaseNotesMarkdown: notesMarkdown,
        activeSourceId: source.id,
        activeSourceLabel: source.label,
        downloadMode: usePatchZip ? 'patch-zip' : 'files',
        filesTotal: diff.changed.length,
        filesDone: 0,
        bytesTotal,
        bytesDone: 0,
        percent: 0,
        removedCount: diff.removed.length,
        portableZip,
        checkedAt,
      });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (signal?.aborted) return this.setState({ status: 'idle', repair: false, percent: 0 });
      this.log('error', '检查更新失败', { error: msg });
      return this.setState({
        status: 'error',
        error: msg,
        checkedAt: new Date().toISOString(),
      });
    }
  }

  private shouldUsePatchZip(feed: UpdateFeed, diff: ManifestDiff): boolean {
    if (this.state.repair && feed.version === this.opts.currentVersion) return false;
    if (!feed.patchZip || !SHA256_HEX_RE.test(feed.patchZip.sha256 || '') || !(feed.patchZip.size > 0)) {
      return false;
    }
    const hasPatchUrl =
      this.sources.some((s) => Boolean(s.patchZipUrl)) ||
      Boolean(feed.patchZip.url && isAllowedUpdateUrl(feed.patchZip.url));
    if (!hasPatchUrl) return false;
    return diff.changed.length > 35 && feed.patchZip.size < diff.changedBytes * 0.85;
  }

  cancelDownload(): void {
    this.scanAbort?.abort();
    if (this.downloadAbort) {
      this.downloadCancelledByUser = true;
      this.downloadAbort.abort(new Error('用户取消下载'));
      this.downloadAbort = null;
    }
  }

  /** 监听结束后清理之前因对局进行中而留下的延迟重启提示。 */
  clearDeferredReason(): void {
    if (this.state.deferredReason) {
      this.setState({ deferredReason: undefined });
    }
  }

  /**
   * 2. 下载差异文件（支持单文件与 patchZip 混合模式、COS→R2 自动回退与逐文件 SHA-256 校验），
   *    并落盘至 staging 目录和生成 ak-updater.exe 所需 plan.txt。
   */
  async downloadUpdate(): Promise<UpdateState> {
    if (this.inFlightDownload) return this.inFlightDownload;
    if (this.scanAbort || this.state.status === 'applying') return this.getState();
    if (this.readyPlan() || (this.state.repair && this.state.status === 'error')) return this.getState();

    const task = this.doDownloadUpdate();
    this.inFlightDownload = task;
    try {
      return await task;
    } finally {
      if (this.inFlightDownload === task) this.inFlightDownload = null;
    }
  }

  private async doDownloadUpdate(): Promise<UpdateState> {
    if (this.inFlightCheck) {
      await this.inFlightCheck;
    }
    if (
      this.state.status !== 'available' ||
      !this.latestFeed ||
      !this.remoteManifest ||
      !this.remoteManifestBuf ||
      !this.pendingDiff
    ) {
      const checked = await this.checkForUpdates();
      if (checked.status !== 'available') return checked;
    }

    const feed = this.latestFeed!;
    const remoteManifestBuf = this.remoteManifestBuf!;
    const diff = this.pendingDiff!;
    const usePatchZip = this.shouldUsePatchZip(feed, diff);

    const ac = new AbortController();
    this.downloadAbort = ac;
    this.downloadCancelledByUser = false;

    let stagingRoot = '';
    try {
      const verDirName = `v${feed.version}`;
      if (!parseSemver(feed.version) || /[\\/]/.test(verDirName) || !isSafeRelPath(verDirName)) {
        throw new Error(`非法版本号路径段: ${feed.version}`);
      }
      const updatesRootResolved = path.resolve(this.opts.updatesDir);
      stagingRoot = path.resolve(updatesRootResolved, 'staging', verDirName);
      const backupDir = path.resolve(updatesRootResolved, 'backup', verDirName);
      const stagingPrefix = `${path.resolve(updatesRootResolved, 'staging')}${path.sep}`;
      const backupPrefix = `${path.resolve(updatesRootResolved, 'backup')}${path.sep}`;
      if (!stagingRoot.startsWith(stagingPrefix) || !backupDir.startsWith(backupPrefix)) {
        throw new Error(`更新暂存或备份目录越界: ${verDirName}`);
      }
      const stageResourcesDir = path.join(stagingRoot, 'resources');
      const planPath = path.join(stagingRoot, 'plan.txt');
      const statusPath = path.join(stagingRoot, 'result.txt');

      fs.rmSync(stagingRoot, { recursive: true, force: true });
      fs.mkdirSync(stageResourcesDir, { recursive: true });

      const totalFiles = diff.changed.length;
      const totalBytes = usePatchZip && feed.patchZip ? feed.patchZip.size : diff.changedBytes;
      let filesDone = 0;
      let bytesDone = 0;

      this.setState({
        status: 'downloading',
        downloadMode: usePatchZip ? 'patch-zip' : 'files',
        filesTotal: totalFiles,
        filesDone: 0,
        bytesTotal: totalBytes,
        bytesDone: 0,
        percent: 0,
        error: undefined,
        deferredReason: undefined,
        stagedPlanPath: undefined,
      });

      const writeStagedFile = (rel: string, data: Buffer) => {
        const dst = path.join(stageResourcesDir, rel);
        fs.mkdirSync(path.dirname(dst), { recursive: true });
        fs.writeFileSync(dst, data);
      };

      let remaining = [...diff.changed];

      if (usePatchZip && feed.patchZip) {
        let lastEmitAt = 0;
        const { buf: zipBuf } = await this.fetchFromSources(
          (s) => s.patchZipUrl || (feed.patchZip?.url && isAllowedUpdateUrl(feed.patchZip.url) ? feed.patchZip.url : null),
          feed.patchZip.sha256,
          ac.signal,
          (received) => {
            const now = Date.now();
            if (now - lastEmitAt >= 120) {
              lastEmitAt = now;
              const pct = Math.min(85, Math.round((received / Math.max(1, totalBytes)) * 85));
              this.setState({ bytesDone: received, percent: pct });
            }
          },
        );
        if (ac.signal.aborted) throw new Error('已取消更新下载');
        bytesDone = zipBuf.length;
        const zipEntries = extractZipEntries(zipBuf);
        const stillMissing: ManifestDiffItem[] = [];

        for (const item of remaining) {
          const entryBuf = zipEntries.get(`resources/${item.rel}`) || zipEntries.get(item.rel);
          if (entryBuf && sha256Buffer(entryBuf) === item.sha256) {
            writeStagedFile(item.rel, entryBuf);
            filesDone++;
          } else {
            stillMissing.push(item);
          }
        }
        remaining = stillMissing;
        this.setState({
          filesDone,
          bytesDone,
          percent: remaining.length === 0 ? 99 : 85,
        });
      }

      if (remaining.length > 0) {
        const backfillTotal = remaining.length;
        let backfillDone = 0;
        const byHash = new Map<string, ManifestDiffItem[]>();
        for (const item of remaining) {
          const arr = byHash.get(item.sha256);
          if (arr) arr.push(item);
          else byHash.set(item.sha256, [item]);
        }
        const groups = [...byHash.entries()];
        let cursor = 0;
        let poolError: unknown = null;
        const limit = Math.min(this.concurrency, groups.length);

        const settled = await Promise.allSettled(
          Array.from({ length: limit }, async () => {
            while (!poolError && !ac.signal.aborted && cursor < groups.length) {
              const [hash, items] = groups[cursor++];
              try {
                const { buf } = await this.fetchFromSources(
                  (s) => `${s.filesBaseUrl}/${hash}`,
                  hash,
                  ac.signal,
                );
                if (poolError || ac.signal.aborted) return;
                for (const it of items) {
                  writeStagedFile(it.rel, buf);
                  filesDone++;
                  backfillDone++;
                  if (!usePatchZip) bytesDone += buf.length;
                }
                const pct = usePatchZip
                  ? Math.min(99, 85 + Math.round((backfillDone / Math.max(1, backfillTotal)) * 14))
                  : Math.min(99, Math.round((bytesDone / Math.max(1, totalBytes)) * 100));
                this.setState({ filesDone, bytesDone, percent: pct });
              } catch (err) {
                if (!poolError) {
                  poolError = err;
                  if (!ac.signal.aborted) ac.abort(err);
                }
                throw err;
              }
            }
          }),
        );
        if (poolError) throw poolError;
        const rejected = settled.find((r): r is PromiseRejectedResult => r.status === 'rejected');
        if (rejected) throw rejected.reason;
      }

      if (this.downloadCancelledByUser || ac.signal.aborted) throw new Error('已取消更新下载');

      // 写入已校验的 app-manifest.json，并由 formatUpdatePlan 保证其作为最后一步 APPLY
      writeStagedFile('app-manifest.json', remoteManifestBuf);

      const applyFiles = [...diff.changed.map((c) => c.rel), 'app-manifest.json'];
      const logFile = this.opts.logsDir
        ? path.join(this.opts.logsDir, 'updater.log')
        : path.join(this.opts.updatesDir, 'updater.log');
      const planText = formatUpdatePlan({
        pid: this.opts.pid ?? process.pid,
        resourcesDir: this.opts.resourcesDir,
        stageDir: stageResourcesDir,
        backupDir,
        restartExe: this.opts.restartExe,
        restartArgs: [`--updated-from=${this.opts.currentVersion}`],
        logFile,
        statusFile: statusPath,
        restartOnFail: Boolean(this.opts.restartExe),
        cleanupStage: true,
        applyFiles,
        removeFiles: diff.removed,
      });
      fs.writeFileSync(planPath, planText, 'utf8');

      this.downloadAbort = null;
      return this.setState({
        status: 'ready',
        filesDone: totalFiles,
        bytesDone: totalBytes,
        percent: 100,
        stagedPlanPath: planPath,
      });
    } catch (err) {
      const wasCancelled = this.downloadCancelledByUser;
      this.downloadAbort = null;
      this.downloadCancelledByUser = false;
      if (stagingRoot) {
        try {
          fs.rmSync(stagingRoot, { recursive: true, force: true });
        } catch {
          /* 若暂存目录正被占用，跳过清理避免覆盖原始错误 */
        }
      }
      if (wasCancelled) {
        this.log('info', '用户取消了更新下载');
        return this.setState({
          status: this.state.repair ? 'idle' : 'available',
          repair: false,
          filesDone: 0,
          bytesDone: 0,
          percent: 0,
          stagedPlanPath: undefined,
          error: undefined,
        });
      }
      const msg = err instanceof Error ? err.message : String(err);
      this.log('error', '下载更新失败', { error: msg });
      return this.setState({
        status: 'error',
        error: msg,
      });
    }
  }

  private pruneOldRunners(): void {
    try {
      if (!fs.existsSync(this.opts.updatesDir)) return;
      for (const name of fs.readdirSync(this.opts.updatesDir)) {
        if (/^ak-updater-runner(?:-\d+(?:-\d+)?)?\.exe$/i.test(name)) {
          try {
            fs.unlinkSync(path.join(this.opts.updatesDir, name));
          } catch {
            /* 若旧 runner 仍在退出占用则跳过 */
          }
        }
      }
    } catch {
      /* ignore */
    }
  }

  /**
   * 3. 应用已暂存更新并重启：
   *    - 若当前正在监听对局，拒绝强退并返回 deferred 提示；
   *    - 将 bin/ak-updater.exe 复制为唯一命名的 runner 后再启动，支持更新器自身热替换并避开文件锁冲突。
   */
  applyAndRestart(): ApplyUpdateResult {
    const planPath = this.readyPlan();
    if (!planPath) return { ok: false, reason: this.state.error || '尚未下载就绪的更新包' };
    if (!this.opts.isPackaged && !this.opts.allowDevApply) {
      return { ok: false, reason: '开发模式不执行原地覆盖更新，请通过 git 或打包后测试' };
    }
    if (this.opts.isLiveActive?.()) {
      const reason = '当前正在监听对局，请等待本局结束并停止监听后再重启更新';
      this.setState({ deferredReason: reason });
      return { ok: false, deferred: true, reason };
    }
    // 运行器自身也可能丢失或损坏，使用刚下载并验证过的副本启动修复。
    const runnerRel = path.relative(this.opts.resourcesDir, this.opts.updaterExe).split(path.sep).join('/');
    const runnerFile = this.pendingDiff?.changed.find(item => item.rel === runnerRel);
    const runnerSource = this.state.repair && runnerFile
      ? path.join(path.dirname(planPath), 'resources', runnerFile.rel)
      : this.opts.updaterExe;
    if (!fs.existsSync(runnerSource)) {
      const reason = `缺少内置更新程序: ${this.opts.updaterExe}`;
      this.setState({ status: 'error', error: reason });
      return { ok: false, reason };
    }

    let runnerExe = '';
    try {
      fs.mkdirSync(this.opts.updatesDir, { recursive: true });
      this.pruneOldRunners();
      runnerExe = path.join(this.opts.updatesDir, `ak-updater-runner-${Date.now()}-${process.pid}.exe`);
      fs.copyFileSync(runnerSource, runnerExe);
      if (this.state.repair) {
        const expected = this.remoteManifest?.files[runnerRel]?.sha256;
        if (!expected || sha256Buffer(fs.readFileSync(runnerExe)) !== expected.toLowerCase()) {
          fs.unlinkSync(runnerExe);
          throw new Error('更新程序校验失败，请重新检查安装文件');
        }
      }
    } catch (err) {
      const reason = `准备更新执行器失败: ${err instanceof Error ? err.message : String(err)}`;
      this.log('error', reason);
      this.setState({ status: 'error', error: reason });
      return { ok: false, reason };
    }

    try {
      const child = this.spawnFn(runnerExe, ['--plan', planPath], {
        detached: true,
        windowsHide: true,
        stdio: 'ignore',
      });
      if (child && typeof child.once === 'function') {
        child.once('error', (err) => {
          this.log('error', '更新执行器启动异常', { error: String(err) });
        });
      }
      if (this.spawnFn === spawn && !child?.pid) {
        const reason = '启动内置更新程序失败（未获得子进程 PID）';
        this.setState({ status: 'error', error: reason });
        return { ok: false, reason };
      }
      if (child && typeof child.unref === 'function') child.unref();

      this.setState({ status: 'applying', deferredReason: undefined });
      this.opts.quitApp?.();
      return {
        ok: true,
        planPath,
        runnerExe,
      };
    } catch (err) {
      const reason = `启动内置更新程序失败: ${err instanceof Error ? err.message : String(err)}`;
      this.log('error', reason);
      this.setState({ status: 'error', error: reason });
      return { ok: false, reason };
    }
  }
}
