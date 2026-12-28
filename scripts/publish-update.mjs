/**
 * 零依赖在线增量更新双源发布脚本（腾讯云 COS 国内主加速 + Cloudflare R2 总控调度/免费备源）。
 *
 * 架构与安全约束：
 *   - 远端内容寻址目录：
 *       <channel>/files/<sha256>                             不可变内容寻址单文件（跨版本自动去重）
 *       <channel>/v<ver>/app-manifest.json                   该版本完整文件清单
 *       <channel>/v<ver>/arknights-live-<ver>-patch-win-x64.zip  轻量增量补丁包
 *       <channel>/latest.json                                总控入口（最后上传，保证原子切换）
 *   - COS 硬保护：默认严禁向腾讯云 COS 上传 > 16 MiB 对象或完整便携包（*-win-x64.zip / *-setup.exe），
 *     完整包仅通过夸克网盘（QUARK_SHARE_URL）与 GitHub Releases 分发，避免 COS 流量误烧。
 *
 * 常用命令：
 *   npm run publish:update:dry                               # 干跑预览本次需上传的差异文件与 latest.json
 *   npm run publish:update                                   # 同步差异文件并原子发布 latest.json 到 COS + R2
 *   npm run publish:update -- --targets r2                   # 仅发布到 R2
 *   npm run publish:update -- --force                        # 强制重传所有文件（忽略远端已存在检查）
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { formatBytes, loadReleaseEnv } from './publish-quark.mjs';
import {
  checkOfficialMetadata, checkStable, officialFile, resolveOfficial, validateTagOptions, verifyPublished,
} from './publish-update-official.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const PROJECT_ROOT = path.resolve(__dirname, '..');

export const COS_MAX_OBJECT_BYTES = 16 * 1024 * 1024;
const DEFAULT_CHANNEL = 'stable';
const DEFAULT_CONCURRENCY = 6;
const DEFAULT_RETRIES = 3;
const DEFAULT_TIMEOUT_MS = 60_000;
const DEFAULT_MIN_AUTO_UPDATE_VERSION = '0.3.0';
const GITHUB_RELEASES_BASE = 'https://github.com/c-x-b/arknights-live/releases/tag';

const FORBIDDEN_COS_KEY_RE = /(?:^|\/)(?:arknights-live-[^/]+-win-x64(?:-setup\.exe|\.zip))$/i;

function isPlaceholder(v) {
  const s = String(v || '').trim();
  return !s || /^<[^<>]+>$/.test(s) || /<YOUR_|<ACCOUNT_ID>/i.test(s);
}

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function sha1Hex(buf) {
  return crypto.createHash('sha1').update(buf).digest('hex');
}

function hmacSha256(key, data) {
  return crypto.createHmac('sha256', key).update(data).digest();
}

function hmacSha1Hex(key, data) {
  return crypto.createHmac('sha1', key).update(data).digest('hex');
}

function asciiCompare(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

function cosEncode(str) {
  return encodeURIComponent(str).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
}

function encodeObjectKey(key) {
  return String(key || '')
    .replace(/\\/g, '/')
    .split('/')
    .filter(Boolean)
    .map((seg) => cosEncode(seg))
    .join('/');
}

function normalizeObjectKey(key) {
  return String(key || '')
    .replace(/\\/g, '/')
    .replace(/^\/+|\/+$/g, '')
    .replace(/\/+/g, '/');
}

async function sha256FileStream(filePath) {
  const hash = crypto.createHash('sha256');
  const stream = fs.createReadStream(filePath);
  for await (const chunk of stream) {
    hash.update(chunk);
  }
  return hash.digest('hex');
}

function trimTrailingSlash(url) {
  return String(url || '').trim().replace(/\/+$/, '');
}

async function fetchWithRetry(fetchFn, url, init, { retries = DEFAULT_RETRIES, timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  let lastErr = null;
  for (let attempt = 1; attempt <= retries; attempt++) {
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), timeoutMs);
    try {
      const res = await fetchFn(url, { redirect: 'error', ...init, signal: ac.signal });
      clearTimeout(timer);
      if (res.status >= 500 && attempt < retries) {
        await res.body?.cancel().catch(() => {});
        await new Promise((r) => setTimeout(r, attempt * 600));
        continue;
      }
      return res;
    } catch (err) {
      clearTimeout(timer);
      lastErr = err;
      if (attempt < retries) {
        await new Promise((r) => setTimeout(r, attempt * 600));
        continue;
      }
    }
  }
  throw lastErr || new Error(`请求失败: ${url}`);
}

// ── 1. 腾讯云 COS 原生签名客户端（q-sign-algorithm=sha1）──────────────────────

export function signCosRequest({
  method,
  pathname,
  host,
  secretId,
  secretKey,
  query = {},
  headers = {},
  nowSec = Math.floor(Date.now() / 1000),
  ttlSec = 600,
}) {
  const keyTime = `${nowSec - 60};${nowSec + ttlSec}`;
  const signKey = hmacSha1Hex(secretKey, keyTime);

  const qEntries = Object.entries(query).map(([k, v]) => [cosEncode(k.toLowerCase()), cosEncode(String(v))]);
  qEntries.sort((a, b) => asciiCompare(a[0], b[0]) || asciiCompare(a[1], b[1]));
  const urlParamList = qEntries.map(([k]) => k).join(';');
  const httpParams = qEntries.map(([k, v]) => `${k}=${v}`).join('&');

  const hMap = new Map();
  hMap.set('host', String(host).trim());
  for (const [k, v] of Object.entries(headers)) {
    if (v != null && String(v) !== '') hMap.set(k.toLowerCase(), String(v).trim());
  }
  const hEntries = [...hMap.entries()].sort((a, b) => asciiCompare(a[0], b[0]));
  const headerList = hEntries.map(([k]) => k).join(';');
  const httpHeaders = hEntries.map(([k, v]) => `${cosEncode(k)}=${cosEncode(v)}`).join('&');

  const httpString = `${method.toLowerCase()}\n${pathname}\n${httpParams}\n${httpHeaders}\n`;
  const stringToSign = `sha1\n${keyTime}\n${sha1Hex(httpString)}\n`;
  const signature = hmacSha1Hex(signKey, stringToSign);

  return [
    'q-sign-algorithm=sha1',
    `q-ak=${secretId}`,
    `q-sign-time=${keyTime}`,
    `q-key-time=${keyTime}`,
    `q-header-list=${headerList}`,
    `q-url-param-list=${urlParamList}`,
    `q-signature=${signature}`,
  ].join('&');
}

export class CosStorageClient {
  constructor({ bucket, region, secretId, secretKey, publicBaseUrl = '', fetchFn = fetch, maxObjectBytes = COS_MAX_OBJECT_BYTES }) {
    this.id = 'cos';
    this.label = '腾讯云 COS（国内高速）';
    this.bucket = String(bucket || '').trim();
    this.region = String(region || '').trim();
    this.secretId = String(secretId || '').trim();
    this.secretKey = String(secretKey || '').trim();
    this.host = `${this.bucket}.cos.${this.region}.myqcloud.com`;
    this.publicBaseUrl = trimTrailingSlash(publicBaseUrl) || `https://${this.host}`;
    this.fetchFn = fetchFn;
    this.maxObjectBytes = maxObjectBytes;
  }

  assertSafeForCos(key, byteLength) {
    const norm = normalizeObjectKey(key);
    const isPatch = /-patch-win-x64\.zip$/i.test(norm);
    if (!isPatch && FORBIDDEN_COS_KEY_RE.test(norm)) {
      throw new Error(`COS 安全拦截：禁止上传完整安装包 (${norm})，完整包请通过夸克网盘与 GitHub Releases 分发`);
    }
    if (byteLength > this.maxObjectBytes) {
      throw new Error(
        `COS 安全拦截：对象 ${norm} 体积 ${formatBytes(byteLength)} 超过上限 ${formatBytes(this.maxObjectBytes)}`,
      );
    }
  }

  async request(method, key, { body = undefined, contentType = '', cacheControl = '' } = {}) {
    const norm = normalizeObjectKey(key);
    const pathname = `/${norm}`;
    const headers = {};
    if (contentType) headers['content-type'] = contentType;
    if (cacheControl) headers['cache-control'] = cacheControl;
    const auth = signCosRequest({
      method,
      pathname,
      host: this.host,
      secretId: this.secretId,
      secretKey: this.secretKey,
      headers,
    });
    const url = `https://${this.host}/${encodeObjectKey(norm)}`;
    return fetchWithRetry(this.fetchFn, url, {
      method,
      headers: { ...headers, Authorization: auth },
      body,
    });
  }

  async headObject(key) {
    const res = await this.request('HEAD', key);
    if (res.status === 404) return null;
    if (!res.ok) throw new Error(`COS HEAD ${key} 失败 (${res.status})`);
    return {
      size: Number(res.headers.get('content-length') || 0),
      etag: res.headers.get('etag') || '',
    };
  }

  async putObject(key, body, { contentType = 'application/octet-stream', cacheControl = '', redact = false } = {}) {
    const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
    this.assertSafeForCos(key, buf.length);
    const res = await this.request('PUT', key, { body: buf, contentType, cacheControl });
    if (!res.ok) {
      if (redact) {
        await res.body?.cancel().catch(() => {});
        throw new Error(`COS PUT ${key} 失败 (${res.status})`);
      }
      const txt = await res.text().catch(() => '');
      throw new Error(`COS PUT ${key} 失败 (${res.status}): ${txt.slice(0, 240)}`);
    }
    return { size: buf.length };
  }

  async deleteObject(key) {
    const res = await this.request('DELETE', key);
    if (!res.ok && res.status !== 404) {
      throw new Error(`COS DELETE ${key} 失败 (${res.status})`);
    }
  }
}

// ── 2. Cloudflare R2 S3 客户端（AWS SigV4）──────────────────────────────────

export function signAwsV4Request({
  method,
  endpoint,
  bucket,
  key,
  accessKeyId,
  secretAccessKey,
  region = 'auto',
  service = 's3',
  query = '',
  headers = {},
  body = Buffer.alloc(0),
  now = new Date(),
}) {
  const host = new URL(endpoint).host;
  const amzDate = now.toISOString().replace(/[:-]|\.\d{3}/g, '');
  const dateStamp = amzDate.slice(0, 8);
  const normKey = normalizeObjectKey(key);
  const encodedPath = normKey
    ? `/${encodeURIComponent(bucket)}/${encodeObjectKey(normKey)}`
    : `/${encodeURIComponent(bucket)}`;
  const payloadHash = sha256Hex(body);

  const canonicalMap = {
    host,
    'x-amz-content-sha256': payloadHash,
    'x-amz-date': amzDate,
  };
  for (const [k, v] of Object.entries(headers)) {
    if (v != null && String(v) !== '') canonicalMap[k.toLowerCase()] = String(v).trim();
  }
  const canonicalQuery = query
    ? String(query)
        .split('&')
        .filter(Boolean)
        .map((pair) => {
          const eq = pair.indexOf('=');
          const k = eq >= 0 ? pair.slice(0, eq) : pair;
          const v = eq >= 0 ? pair.slice(eq + 1) : '';
          return [cosEncode(decodeURIComponent(k)), cosEncode(decodeURIComponent(v))];
        })
        .sort((a, b) => asciiCompare(a[0], b[0]) || asciiCompare(a[1], b[1]))
        .map(([k, v]) => `${k}=${v}`)
        .join('&')
    : '';
  const sortedKeys = Object.keys(canonicalMap).sort(asciiCompare);
  const canonicalHeaders = sortedKeys.map((k) => `${k}:${canonicalMap[k]}\n`).join('');
  const signedHeaders = sortedKeys.join(';');
  const canonicalRequest = [method, encodedPath, canonicalQuery, canonicalHeaders, signedHeaders, payloadHash].join('\n');

  const scope = `${dateStamp}/${region}/${service}/aws4_request`;
  const stringToSign = ['AWS4-HMAC-SHA256', amzDate, scope, sha256Hex(canonicalRequest)].join('\n');

  const kDate = hmacSha256(`AWS4${secretAccessKey}`, dateStamp);
  const kRegion = hmacSha256(kDate, region);
  const kService = hmacSha256(kRegion, service);
  const kSigning = hmacSha256(kService, 'aws4_request');
  const signature = crypto.createHmac('sha256', kSigning).update(stringToSign).digest('hex');

  const authorization = `AWS4-HMAC-SHA256 Credential=${accessKeyId}/${scope}, SignedHeaders=${signedHeaders}, Signature=${signature}`;
  const reqHeaders = { ...canonicalMap, Authorization: authorization };
  delete reqHeaders.host;
  const url = `${trimTrailingSlash(endpoint)}${encodedPath}${canonicalQuery ? `?${canonicalQuery}` : ''}`;
  return { url, headers: reqHeaders };
}

export class R2StorageClient {
  constructor({ endpoint, bucket, accessKeyId, secretAccessKey, publicBaseUrl, fetchFn = fetch }) {
    this.id = 'r2';
    this.label = 'Cloudflare R2（备用源）';
    this.endpoint = trimTrailingSlash(endpoint);
    this.bucket = String(bucket || '').trim();
    this.accessKeyId = String(accessKeyId || '').trim();
    this.secretAccessKey = String(secretAccessKey || '').trim();
    this.publicBaseUrl = trimTrailingSlash(publicBaseUrl);
    this.fetchFn = fetchFn;
  }

  async request(method, key, { query = '', body = Buffer.alloc(0), contentType = '', cacheControl = '' } = {}) {
    const headers = {};
    if (contentType) headers['content-type'] = contentType;
    if (cacheControl) headers['cache-control'] = cacheControl;
    const signed = signAwsV4Request({
      method,
      endpoint: this.endpoint,
      bucket: this.bucket,
      key,
      accessKeyId: this.accessKeyId,
      secretAccessKey: this.secretAccessKey,
      query,
      headers,
      body,
    });
    return fetchWithRetry(this.fetchFn, signed.url, {
      method,
      headers: signed.headers,
      body: method === 'PUT' ? body : undefined,
    });
  }

  async headObject(key) {
    const res = await this.request('HEAD', key);
    if (res.status === 404) return null;
    if (!res.ok) throw new Error(`R2 HEAD ${key} 失败 (${res.status})`);
    return {
      size: Number(res.headers.get('content-length') || 0),
      etag: res.headers.get('etag') || '',
    };
  }

  async putObject(key, body, { contentType = 'application/octet-stream', cacheControl = '', redact = false } = {}) {
    const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
    const res = await this.request('PUT', key, { body: buf, contentType, cacheControl });
    if (!res.ok) {
      if (redact) {
        await res.body?.cancel().catch(() => {});
        throw new Error(`R2 PUT ${key} 失败 (${res.status})`);
      }
      const txt = await res.text().catch(() => '');
      throw new Error(`R2 PUT ${key} 失败 (${res.status}): ${txt.slice(0, 240)}`);
    }
    return { size: buf.length };
  }

  async deleteObject(key) {
    const res = await this.request('DELETE', key);
    if (!res.ok && res.status !== 404) {
      throw new Error(`R2 DELETE ${key} 失败 (${res.status})`);
    }
  }
}

// ── 3. 元数据解析与 latest.json 契约构建 ──────────────────────────────────────

export function extractChangelogMarkdown(changelogPath, version) {
  if (!changelogPath || !fs.existsSync(changelogPath)) return '';
  const raw = fs.readFileSync(changelogPath, 'utf8');
  const escaped = String(version || '').replace(/^v/i, '').replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const headingRe = new RegExp(`^##\\s+\\[?v?${escaped}\\]?(?:\\s|$|\\()`);
  const lines = raw.split(/\r?\n/);
  let inSection = false;
  const body = [];
  for (const line of lines) {
    if (headingRe.test(line)) {
      inSection = true;
      continue;
    }
    if (inSection) {
      if (/^##\s+/.test(line)) break;
      body.push(line);
    }
  }
  return body.join('\n').trim();
}

export function extractChangelogNotes(changelogPath, version) {
  if (!changelogPath || !fs.existsSync(changelogPath)) return [];
  const raw = fs.readFileSync(changelogPath, 'utf8');
  const escaped = String(version || '').replace(/^v/i, '').replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const headingRe = new RegExp(`^##\\s+\\[?v?${escaped}\\]?(?:\\s|$|\\()`);
  const lines = raw.split(/\r?\n/);
  let inSection = false;
  const notes = [];
  for (const line of lines) {
    if (headingRe.test(line)) {
      inSection = true;
      continue;
    }
    if (inSection) {
      if (/^##\s+/.test(line)) break;
      const m = line.match(/^\s*[-*]\s+(.+)$/);
      if (m) {
        notes.push(m[1].replace(/\*\*/g, '').trim());
      }
    }
  }
  return notes;
}

export function buildLatestJson({
  channel = DEFAULT_CHANNEL,
  manifest,
  manifestSha256,
  clients,
  patchZipInfo = null,
  portableZipInfo = null,
  releaseNotes = [],
  releaseNotesMarkdown = '',
  minAutoUpdateVersion = DEFAULT_MIN_AUTO_UPDATE_VERSION,
  publishedAt = new Date().toISOString(),
}) {
  const version = manifest.appVersion;
  const verPrefix = `${channel}/v${version}`;
  const filesPrefix = `${channel}/files`;
  const patchName = patchZipInfo?.fileName || `arknights-live-${version}-patch-win-x64.zip`;

  const sources = clients.map((c) => {
    const base = trimTrailingSlash(c.publicBaseUrl);
    return {
      id: c.id,
      label: c.label,
      manifestUrl: `${base}/${verPrefix}/app-manifest.json`,
      filesBaseUrl: `${base}/${filesPrefix}`,
      ...(patchZipInfo ? { patchZipUrl: `${base}/${verPrefix}/${patchName}` } : {}),
    };
  });

  // R2 优先作为默认兼容顶层 URL（若仅配了 COS 则落到首个源）
  const canonicalSource = sources.find((s) => s.id === 'r2') || sources[0];

  const payload = {
    schemaVersion: 1,
    channel,
    version,
    electronVersion: manifest.electronVersion,
    arch: manifest.arch || 'x64',
    publishedAt,
    ...(manifest.simUpstream ? { simUpstream: manifest.simUpstream } : {}),
    releaseNotes: releaseNotes.length > 0 ? releaseNotes : [`Arknights Live v${version} 常规更新`],
    ...(typeof releaseNotesMarkdown === 'string' && releaseNotesMarkdown.trim()
      ? { releaseNotesMarkdown: releaseNotesMarkdown.trim() }
      : {}),
    sources,
    manifestUrl: canonicalSource.manifestUrl,
    manifestSha256,
    filesBaseUrl: canonicalSource.filesBaseUrl,
    ...(patchZipInfo
      ? {
          patchZip: {
            url: canonicalSource.patchZipUrl,
            size: patchZipInfo.size,
            sha256: patchZipInfo.sha256,
          },
        }
      : {}),
    ...(portableZipInfo
      ? {
          portableZip: portableZipInfo,
        }
      : {}),
    minAutoUpdateVersion,
  };

  return payload;
}

async function runPool(items, concurrency, worker) {
  const limit = Math.max(1, Math.min(concurrency, items.length || 1));
  let idx = 0;
  let failed = false;
  const runners = Array.from({ length: limit }, async () => {
    while (!failed && idx < items.length) {
      const cur = idx++;
      try {
        await worker(items[cur], cur);
      } catch (err) {
        failed = true;
        throw err;
      }
    }
  });
  await Promise.all(runners);
}

async function fetchRemoteKnownHashesForClient(client, channel, fetchFn, log) {
  const known = new Set();
  const latestUrl = `${trimTrailingSlash(client.publicBaseUrl)}/${channel}/latest.json`;
  try {
    const res = await fetchWithRetry(fetchFn, latestUrl, { method: 'GET' }, { retries: 1, timeoutMs: 15_000 });
    if (!res.ok) return known;
    const latest = await res.json();
    const src = Array.isArray(latest?.sources) ? latest.sources.find((s) => s.id === client.id) : null;
    if (!/^\d+\.\d+\.\d+$/.test(latest.version) ||
        src?.manifestUrl !== `${trimTrailingSlash(client.publicBaseUrl)}/${channel}/v${latest.version}/app-manifest.json`) return known;
    const mRes = await fetchWithRetry(fetchFn, src.manifestUrl, { method: 'GET' }, { retries: 1, timeoutMs: 20_000 });
    if (!mRes.ok) return known;
    const raw = Buffer.from(await mRes.arrayBuffer());
    if (sha256Hex(raw) !== latest.manifestSha256) return known;
    const prevManifest = JSON.parse(raw.toString('utf8'));
    if (prevManifest.appVersion !== latest.version) return known;
    if (prevManifest && prevManifest.files && typeof prevManifest.files === 'object') {
      for (const meta of Object.values(prevManifest.files)) {
        if (meta && typeof meta.sha256 === 'string' && meta.sha256.length === 64) {
          known.add(meta.sha256);
        }
      }
      log(`[diff:${client.id}] 已读取远端基线 v${prevManifest.appVersion || '?'}，可跳过 ${known.size} 个未变更内容哈希`);
    }
  } catch {
    /* 首次发布或无旧版 latest.json，忽略 */
  }
  return known;
}

const VALID_TARGETS = new Set(['cos', 'r2']);

export function resolveClientsFromEnv(env, { targets = null, fetchFn = fetch } = {}) {
  const wanted = targets ? new Set(targets.map((t) => t.toLowerCase())) : null;
  if (wanted) {
    const unknown = [...wanted].filter((t) => !VALID_TARGETS.has(t));
    if (unknown.length > 0) {
      throw new Error(`未知发布目标: ${unknown.join(', ')}（仅支持 cos, r2）`);
    }
  }
  const clients = [];

  const cosRequired = ['COS_BUCKET', 'COS_REGION', 'COS_SECRET_ID', 'COS_SECRET_KEY'];
  const cosAuthKeys = ['COS_SECRET_ID', 'COS_SECRET_KEY', 'COS_BUCKET'];
  const r2Required = ['R2_ENDPOINT', 'R2_BUCKET', 'R2_ACCESS_KEY_ID', 'R2_SECRET_ACCESS_KEY', 'R2_PUBLIC_BASE_URL'];
  const r2AuthKeys = ['R2_ACCESS_KEY_ID', 'R2_SECRET_ACCESS_KEY'];

  const cosHasAuth = cosAuthKeys.some((k) => !isPlaceholder(env[k]));
  const cosMissing = cosRequired.filter((k) => isPlaceholder(env[k]));
  const r2HasAuth = r2AuthKeys.some((k) => !isPlaceholder(env[k]));
  const r2Missing = r2Required.filter((k) => isPlaceholder(env[k]));

  if (!wanted || wanted.has('cos')) {
    if (cosMissing.length === 0) {
      clients.push(
        new CosStorageClient({
          bucket: env.COS_BUCKET,
          region: env.COS_REGION,
          secretId: env.COS_SECRET_ID,
          secretKey: env.COS_SECRET_KEY,
          publicBaseUrl: isPlaceholder(env.COS_PUBLIC_BASE_URL) ? '' : env.COS_PUBLIC_BASE_URL,
          fetchFn,
        }),
      );
    } else if (cosHasAuth || wanted?.has('cos')) {
      throw new Error(`COS 凭据配置不完整，缺少: ${cosMissing.join(', ')}`);
    }
  }
  if (!wanted || wanted.has('r2')) {
    if (r2Missing.length === 0) {
      clients.push(
        new R2StorageClient({
          endpoint: env.R2_ENDPOINT,
          bucket: env.R2_BUCKET,
          accessKeyId: env.R2_ACCESS_KEY_ID,
          secretAccessKey: env.R2_SECRET_ACCESS_KEY,
          publicBaseUrl: env.R2_PUBLIC_BASE_URL,
          fetchFn,
        }),
      );
    } else if (r2HasAuth || wanted?.has('r2')) {
      throw new Error(`R2 凭据配置不完整，缺少: ${r2Missing.join(', ')}`);
    }
  }
  return clients;
}

// ── 4. 主发布流程 ─────────────────────────────────────────────────────────────

export async function publishUpdate(opts = {}) {
  const projectRoot = opts.projectRoot || PROJECT_ROOT;
  const env = opts.env || loadReleaseEnv(projectRoot);
  const fetchFn = opts.fetchFn || fetch;
  const log = typeof opts.log === 'function' ? opts.log : console.log;
  const channel = String(opts.channel || DEFAULT_CHANNEL).trim();
  const dry = Boolean(opts.dry);
  const force = Boolean(opts.force);
  const skipExisting = opts.skipExisting !== false && !force;
  const concurrency = Math.max(1, Number(opts.concurrency) || DEFAULT_CONCURRENCY);

  if (opts.tag && !/^[a-z0-9][a-z0-9_-]*$/i.test(channel)) throw new Error('无效的发布通道');
  const official = await resolveOfficial(opts, { projectRoot, env, fetchFn, log }, sha256Hex);
  const minAutoUpdateVersion = String(opts.minAutoUpdateVersion || official?.minimum || DEFAULT_MIN_AUTO_UPDATE_VERSION).trim();
  if (official?.minimum && minAutoUpdateVersion !== official.minimum)
    throw new Error('最低升级版本与官方补丁基线不一致');
  const resourcesDir = official?.resourcesDir || path.resolve(opts.resourcesDir || path.join(projectRoot, 'release', 'win-unpacked', 'resources'));
  const manifestPath = path.join(resourcesDir, 'app-manifest.json');
  if (!fs.existsSync(manifestPath)) {
    throw new Error(`缺少清单文件: ${manifestPath}（请先执行 pack:dir / pack:zip）`);
  }
  const manifestBuf = fs.readFileSync(manifestPath);
  const manifest = JSON.parse(manifestBuf.toString('utf8'));
  if (manifest.schemaVersion !== 1 || !manifest.appVersion || !manifest.files) {
    throw new Error(`无效的 app-manifest.json: ${manifestPath}`);
  }
  const manifestSha256 = sha256Hex(manifestBuf);
  official?.verify('app-manifest.json', manifestSha256);
  const version = String(opts.version || manifest.appVersion).trim();
  if (version !== manifest.appVersion) {
    throw new Error(`指定版本 v${version} 与 app-manifest.json 中的 v${manifest.appVersion} 不一致`);
  }

  // 解析客户端（COS 排第一，R2 排第二）
  const targets = opts.targets || (official ? ['cos', 'r2'] : null);
  const clients = opts.clients || resolveClientsFromEnv(env, { targets, fetchFn });
  if (clients.length === 0) {
    throw new Error('未检测到已配置的 COS 或 R2 凭据，请先完善 .env.release 或环境变量');
  }

  if (official) checkOfficialMetadata(official, manifest, minAutoUpdateVersion, clients);

  // 可选补丁包与完整包元信息（完整包绝不上传到 COS/R2，仅记录下载链接与校验值）
  const defaultPatchPath = path.join(projectRoot, 'release', `arknights-live-${version}-patch-win-x64.zip`);
  let patchZipPath = '';
  if (official) {
    patchZipPath = official.patchZipPath;
  } else if (opts.patchZipPath) {
    patchZipPath = path.resolve(opts.patchZipPath);
    if (!fs.existsSync(patchZipPath)) {
      throw new Error(`指定的增量补丁包不存在: ${patchZipPath}`);
    }
  } else if (fs.existsSync(defaultPatchPath)) {
    patchZipPath = defaultPatchPath;
  }
  let patchZipInfo = null;
  let patchZipBuf = null;
  if (patchZipPath) {
    patchZipBuf = fs.readFileSync(patchZipPath);
    patchZipInfo = {
      fileName: path.basename(patchZipPath),
      size: patchZipBuf.length,
      sha256: sha256Hex(patchZipBuf),
    };
  }

  const defaultPortablePath = path.join(projectRoot, 'release', `arknights-live-${version}-win-x64.zip`);
  let portableZipPath = '';
  if (official) {
    portableZipPath = official.portableZipPath;
  } else if (opts.portableZipPath) {
    portableZipPath = path.resolve(opts.portableZipPath);
    if (!fs.existsSync(portableZipPath)) {
      throw new Error(`指定的完整便携包不存在: ${portableZipPath}`);
    }
  } else if (fs.existsSync(defaultPortablePath)) {
    portableZipPath = defaultPortablePath;
  }
  const quarkShareUrl = !isPlaceholder(env.QUARK_SHARE_URL) ? String(env.QUARK_SHARE_URL).trim() : '';
  const githubReleaseUrl = `${GITHUB_RELEASES_BASE}/v${version}`;
  let portableZipInfo = null;
  if (quarkShareUrl || githubReleaseUrl) {
    portableZipInfo = {
      url: quarkShareUrl || githubReleaseUrl,
      ...(quarkShareUrl ? { fallbackUrl: githubReleaseUrl } : {}),
    };
    if (portableZipPath && fs.existsSync(portableZipPath)) {
      const st = fs.statSync(portableZipPath);
      portableZipInfo.size = st.size;
      portableZipInfo.sha256 = await sha256FileStream(portableZipPath);
    }
  }

  if (official) {
    official.verify(path.basename(patchZipPath), patchZipInfo.sha256);
    official.verify(path.basename(portableZipPath), portableZipInfo.sha256);
  }

  // 按 sha256 对所有文件去重，并校验磁盘文件实际存在
  const uniqueBlobs = new Map();
  for (const [rel, meta] of Object.entries(manifest.files)) {
    const localPath = official ? officialFile(resourcesDir, rel, meta) : path.join(resourcesDir, rel);
    if (official && (fs.statSync(localPath).size !== meta.size || sha256Hex(fs.readFileSync(localPath)) !== meta.sha256)) {
      throw new Error('官方清单文件校验不一致 ' + rel);
    }
    if (!fs.existsSync(localPath)) {
      throw new Error(`清单文件缺失对应磁盘文件: ${rel}`);
    }
    if (!uniqueBlobs.has(meta.sha256)) {
      uniqueBlobs.set(meta.sha256, {
        sha256: meta.sha256,
        size: meta.size,
        rel,
        localPath,
        key: `${channel}/files/${meta.sha256}`,
      });
    }
  }

  const changelogPath = path.join(projectRoot, 'CHANGELOG.md');
  const releaseNotes = official?.notes || opts.releaseNotes || extractChangelogNotes(changelogPath, version);
  const releaseNotesMarkdown =
    official ? official.markdown : opts.releaseNotesMarkdown != null
      ? String(opts.releaseNotesMarkdown).trim()
      : extractChangelogMarkdown(changelogPath, version);
  const latestPayload = buildLatestJson({
    channel,
    manifest,
    manifestSha256,
    clients,
    patchZipInfo,
    portableZipInfo,
    releaseNotes,
    releaseNotesMarkdown,
    minAutoUpdateVersion,
    publishedAt: official?.publishedAt ?? opts.publishedAt,
  });
  const latestBuf = Buffer.from(JSON.stringify(latestPayload, null, 2) + '\n', 'utf8');

  const publicRequest = (client, key, method) => fetchWithRetry(fetchFn,
    `${trimTrailingSlash(client.publicBaseUrl)}/${key}`,
    { method, cache: 'no-store', headers: { 'cache-control': 'no-cache' } },
    { retries: 1, timeoutMs: 20_000 });
  const checkAll = async () => {
    if (!official) return;
    for (const client of clients) await checkStable(client, latestPayload, publicRequest);
  };
  // --force 仅影响差异去重。统一分发在写入其他渠道前也会调用此预检。
  await checkAll();

  // 按目标源独立读取远端旧基线（避免某源首次接入时被另一源的旧清单误跳过）
  const knownByClient = new Map();
  for (const client of clients) {
    const known =
      !force && opts.checkRemoteBaseline !== false
        ? await fetchRemoteKnownHashesForClient(client, channel, fetchFn, log)
        : new Set();
    knownByClient.set(client.id, known);
  }

  const blobsToConsider = [...uniqueBlobs.values()];
  if (official) {
    const cos = clients.find(c => c.id === 'cos');
    if (cos?.assertSafeForCos) {
      cos.assertSafeForCos(`${channel}/v${version}/${patchZipInfo.fileName}`, patchZipBuf.length);
      cos.assertSafeForCos(`${channel}/v${version}/app-manifest.json`, manifestBuf.length);
      cos.assertSafeForCos(`${channel}/latest.json`, latestBuf.length);
      for (const blob of blobsToConsider) {
        if (!knownByClient.get(cos.id).has(blob.sha256)) cos.assertSafeForCos(blob.key, blob.size);
      }
    }
  }
  const previewKnown = knownByClient.get(clients[0].id) || new Set();
  const previewCandidates = force ? blobsToConsider : blobsToConsider.filter((b) => !previewKnown.has(b.sha256));
  const candidateBytes = previewCandidates.reduce((sum, b) => sum + b.size, 0);

  log(`=== 在线增量更新发布计划（v${version} / ${channel}）===`);
  log(`  目标存储源 : ${clients.map((c) => `${c.id} (${c.publicBaseUrl})`).join(', ')}`);
  log(`  总文件清单 : ${Object.keys(manifest.files).length} 项（去重内容块 ${blobsToConsider.length} 个）`);
  log(`  预计待传块 : ${previewCandidates.length} 个 (${formatBytes(candidateBytes)})（以主源 ${clients[0].id} 计）`);
  if (patchZipInfo) log(`  增量补丁包 : ${patchZipInfo.fileName} (${formatBytes(patchZipInfo.size)})`);
  if (portableZipInfo) log(`  完整包引导 : ${portableZipInfo.url}`);

  if (dry) {
    log('[DRY] 预览模式完成，未发起任何写入请求。');
    return {
      mode: 'dry',
      verifiedTargets: [],
      version,
      channel,
      clients: clients.map((c) => c.id),
      totalBlobs: blobsToConsider.length,
      candidateBlobs: previewCandidates.length,
      candidateBytes,
      latestPayload,
    };
  }

  const statsByTarget = {};
  const putOptions = official ? { redact: true } : {};
  const verManifestKey = `${channel}/v${version}/app-manifest.json`;
  const verPatchKey = patchZipInfo ? `${channel}/v${version}/${patchZipInfo.fileName}` : '';
  const latestKey = `${channel}/latest.json`;

  // 步骤 1–3：先往所有目标源上传内容块、patchZip、app-manifest.json
  for (const client of clients) {
    const known = knownByClient.get(client.id) || new Set();
    const clientCandidates = force ? blobsToConsider : blobsToConsider.filter((b) => !known.has(b.sha256));
    let uploadedBlobs = 0;
    let skippedBlobs = blobsToConsider.length - clientCandidates.length;
    let uploadedBytes = 0;

    await runPool(clientCandidates, concurrency, async (blob) => {
      if (skipExisting) {
        const existing = await client.headObject(blob.key);
        if (existing && existing.size === blob.size) {
          skippedBlobs++;
          return;
        }
      }
      const data = fs.readFileSync(blob.localPath);
      const actualSha = sha256Hex(data);
      if (data.length !== blob.size || actualSha !== blob.sha256) {
        throw new Error(
          `磁盘文件与 app-manifest.json 校验不一致，拒绝写入不可变缓存: ${blob.rel} (size ${data.length}/${blob.size}, sha ${actualSha.slice(0, 10)}/${blob.sha256.slice(0, 10)})`,
        );
      }
      await client.putObject(blob.key, data, {
        ...putOptions,
        contentType: 'application/octet-stream',
        cacheControl: 'public, max-age=31536000, immutable',
      });
      uploadedBlobs++;
      uploadedBytes += data.length;
    });

    if (patchZipInfo && patchZipBuf) {
      // 版本化 patchZip 与 app-manifest.json 始终覆盖上传，避免同版本重打恰巧同字节数时远端残留旧包与新 sha256 不匹配
      await client.putObject(verPatchKey, patchZipBuf, {
        ...putOptions,
        contentType: 'application/zip',
        cacheControl: 'public, max-age=31536000, immutable',
      });
      uploadedBytes += patchZipBuf.length;
    }

    await client.putObject(verManifestKey, manifestBuf, {
      ...putOptions,
      contentType: 'application/json; charset=utf-8',
      cacheControl: 'public, max-age=31536000, immutable',
    });
    uploadedBytes += manifestBuf.length;

    statsByTarget[client.id] = { uploadedBlobs, skippedBlobs, uploadedBytes };
    log(
      `  [${client.id}] 制品上传完成: 新传 ${uploadedBlobs} 块 / 跳过 ${skippedBlobs} 块 / 合计 ${formatBytes(uploadedBytes)}`,
    );
  }

  // 内容上传期间可能已有其他主机更新入口，切换前再核验全部目标。
  await checkAll();
  // 步骤 4（最后一步）：原子写入 latest.json（确保所有源的文件与清单就绪后才暴露新版本）
  for (const client of clients) {
    await client.putObject(latestKey, latestBuf, {
      ...putOptions,
      contentType: 'application/json; charset=utf-8',
      cacheControl: 'no-cache, max-age=60',
    });
    log(`  [${client.id}] 已原子发布 ${latestKey}`);
  }

  const verifiedTargets = [];
  if (official) {
    const results = await Promise.allSettled(clients.map(client =>
      verifyPublished(client, publicRequest, latestKey, latestBuf, verPatchKey, patchZipInfo.size)));
    const failures = [];
    for (const [i, result] of results.entries()) {
      if (result.status === 'fulfilled') verifiedTargets.push(result.value);
      else failures.push(`[${clients[i].id}] ${result.reason.message}`);
    }
    if (failures.length) throw new Error('更新源回读未通过 ' + failures.join(' / '));
  }
  log(`[OK] 在线增量更新 v${version} 已同步发布至 ${clients.map((c) => c.id).join(' + ')}`);
  return {
    mode: 'published',
    verifiedTargets,
    version,
    channel,
    statsByTarget,
    latestPayload,
  };
}

// ── 5. CLI 入口 ───────────────────────────────────────────────────────────────

export function parseCliArgs(argv) {
  const opts = {
    dry: false,
    force: false,
    channel: DEFAULT_CHANNEL,
    version: '',
    tag: '',
    resourcesDir: '',
    patchZipPath: '',
    portableZipPath: '',
    minAutoUpdateVersion: '',
    targets: null,
    concurrency: DEFAULT_CONCURRENCY,
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--dry') opts.dry = true;
    else if (a === '--force') opts.force = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else if (a === '--channel' && argv[i + 1]) opts.channel = argv[++i];
    else if (a === '--tag') {
      if (opts.tag || !argv[i + 1]) throw new Error('请指定唯一 --tag vX.Y.Z');
      opts.tag = argv[++i];
    } else if (a === '--version' && argv[i + 1]) opts.version = argv[++i];
    else if (a === '--resources' && argv[i + 1]) opts.resourcesDir = argv[++i];
    else if (a === '--patch-zip' && argv[i + 1]) opts.patchZipPath = argv[++i];
    else if (a === '--portable-zip' && argv[i + 1]) opts.portableZipPath = argv[++i];
    else if (a === '--min-auto-update-version' && argv[i + 1]) opts.minAutoUpdateVersion = argv[++i];
    else if (a === '--concurrency' && argv[i + 1]) opts.concurrency = Number(argv[++i]) || DEFAULT_CONCURRENCY;
    else if (a === '--targets' && argv[i + 1]) {
      opts.targets = argv[++i].split(',').map((s) => s.trim()).filter(Boolean);
    } else {
      throw new Error(`未知参数: ${a}（运行 --help 查看用法）`);
    }
  }
  validateTagOptions(opts);
  return opts;
}

function printHelp() {
  console.log(`用法：npm run publish:update -- [选项]

选项：
  --tag <vX.Y.Z>                  使用官方 GitHub Release 归档并校验，禁止混用本地产物
  --dry                           干跑预览本次需上传的差异块与 latest.json，不写远端
  --force                         强制重传所有文件，忽略远端基线与 HEAD 去重
  --targets <cos,r2>              指定发布目标（--tag 默认要求双源，本地默认自动使用已配置的源）
  --channel <name>                发布通道（默认 stable）
  --resources <dir>               源 resources 目录（默认 release/win-unpacked/resources）
  --patch-zip <file>              增量补丁包路径（默认自动定位 release/arknights-live-<ver>-patch-win-x64.zip）
  --portable-zip <file>           完整便携包路径（仅用于计算 latest.json 的 size/sha256，绝不上传至 COS/R2）
  --min-auto-update-version <ver> 允许在线增量更新的最低旧版本号（默认 0.3.0）
  --concurrency <n>               并发上传数（默认 6）
  -h, --help                      显示帮助`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  (async () => {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.help) {
      printHelp();
      return;
    }
    if (opts.tag) {
      const { withReleaseLock } = await import('./release-lock.mjs');
      await withReleaseLock(PROJECT_ROOT, () => publishUpdate(opts));
    } else {
      await publishUpdate(opts);
    }
  })().catch((err) => {
    console.error(`[publish-update] 错误: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  });
}
