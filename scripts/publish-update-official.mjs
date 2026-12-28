import fs from 'node:fs';
import path from 'node:path';

const VERSION = /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/;

function validVersion(value) {
  return typeof value === 'string' && VERSION.test(value) && value.split('.').every(n => Number.isSafeInteger(Number(n)));
}

function newer(a, b) {
  const next = b.split('.').map(Number);
  for (const [i, n] of a.split('.').map(Number).entries()) {
    if (n !== next[i]) return n > next[i];
  }
  return false;
}

export function validateTagOptions(opts) {
  if (!opts.tag && !opts.official) return;
  if (typeof opts.tag !== 'string' || !opts.tag.startsWith('v') || !validVersion(opts.tag.slice(1))) {
    throw new Error('官方发布必须指定 --tag vX.Y.Z');
  }
  if (opts.version || opts.resourcesDir || opts.patchZipPath || opts.portableZipPath ||
      opts.publishedAt != null || opts.releaseNotes != null || opts.releaseNotesMarkdown != null) {
    throw new Error('--tag 不允许混用本地产物、版本或发布说明');
  }
}

function checkedFile(dir, file) {
  if (!path.isAbsolute(file) || path.relative(dir, file).split(path.sep)[0] === '..' ||
      !fs.lstatSync(file).isFile() ||
      path.relative(path.resolve(fs.realpathSync.native(dir), path.relative(dir, file)), fs.realpathSync.native(file))) {
    throw new Error('官方归档文件不在预期目录或使用了链接');
  }
  return file;
}

/** 已验证的归档允许统一分发复用。推送时再次比对原摘要，防止不同渠道之间制品被换掉。 */
export async function resolveOfficial(opts, context, hash) {
  validateTagOptions(opts);
  if (!opts.tag) return null;
  const { fetchOfficialRelease, parseChecksums, validateTag } = await import('./official-release.mjs');
  const tag = validateTag(opts.tag);
  const release = opts.official ?? await fetchOfficialRelease({ tag, ...context });
  const { version, dir, resourcesDir, patchZipPath, portableZipPath, publishedAt, body } = release;
  if (release.tag !== tag || version !== tag.slice(1) || typeof publishedAt !== 'string' ||
      !Number.isFinite(Date.parse(publishedAt)) || typeof body !== 'string') {
    throw new Error('官方发布元数据与指定 tag 不一致或无效');
  }
  const expected = path.resolve(context.projectRoot, 'release', 'official', tag);
  const physical = path.join(fs.realpathSync.native(context.projectRoot), 'release', 'official', tag);
  if (dir !== expected || path.relative(physical, fs.realpathSync.native(dir)) ||
      !fs.lstatSync(dir).isDirectory() || resourcesDir !== path.join(dir, 'resources') ||
      !fs.lstatSync(resourcesDir).isDirectory()) throw new Error('官方归档目录不匹配');
  const patch = `arknights-live-${version}-patch-win-x64.zip`;
  const portable = `arknights-live-${version}-win-x64.zip`;
  if (patchZipPath !== path.join(dir, patch) || portableZipPath !== path.join(dir, portable)) {
    throw new Error('官方压缩包路径或版本不匹配');
  }
  for (const name of ['app-manifest.json', 'SHA256SUMS.txt', patch, portable]) {
    const file = checkedFile(dir, path.join(dir, name));
    if (!release.files.includes(file) || !fs.statSync(file).size) throw new Error('官方归档缺少文件 ' + name);
  }
  const checksum = fs.readFileSync(path.join(dir, 'SHA256SUMS.txt'));
  if (release.sha256?.['SHA256SUMS.txt'] !== hash(checksum)) {
    throw new Error('官方 SHA256SUMS.txt 已变化');
  }
  const sums = parseChecksums(checksum.toString('utf8'));
  function verify(name, actual) {
    if (sums.get(name) !== actual || release.sha256[name] !== actual) {
      throw new Error('官方归档校验不一致 ' + name);
    }
  }
  verify('app-manifest.json', hash(fs.readFileSync(path.join(dir, 'app-manifest.json'))));
  checkedFile(resourcesDir, path.join(resourcesDir, 'app-manifest.json'));
  const markdown = (body.split(/^###\s+本次主要变更\s*$/m)[1] ?? body).split(/<details>/i)[0].trim();
  const notes = markdown.split(/\r?\n/).filter(line => /^\s*[-*]\s+/.test(line))
    .map(line => line.replace(/^\s*[-*]\s+/, '').replace(/\*\*/g, '').trim()).filter(Boolean);
  return { ...release, verify, notes, markdown };
}

export function checkOfficialMetadata(official, manifest, minimum, clients) {
  if (manifest.appVersion !== official.version || manifest.arch !== 'x64' || !validVersion(manifest.electronVersion) ||
      !validVersion(minimum) || newer(minimum, official.version) ||
      typeof manifest.files !== 'object' || Array.isArray(manifest.files) || !Object.keys(manifest.files).length) {
    throw new Error('官方清单版本、Electron、架构或最低升级版本无效');
  }
  const ids = new Set();
  const bases = new Set();
  for (const client of clients) {
    const url = new URL(client.publicBaseUrl);
    const base = url.href.replace(/\/+$/, '');
    if (!['cos', 'r2'].includes(client.id) || ids.has(client.id) || bases.has(base) || url.protocol !== 'https:' ||
        url.username || url.password || url.search || url.hash) throw new Error('官方发布更新源配置无效');
    ids.add(client.id);
    bases.add(base);
  }
}

export function officialFile(dir, rel, meta) {
  if (/[\\:\x00-\x1f]/.test(rel) || rel.split('/').some(part => !part || part === '.' || part === '..') ||
      !Number.isSafeInteger(meta?.size) || meta.size < 0 || !/^[a-f0-9]{64}$/.test(meta.sha256)) {
    throw new Error('官方清单包含无效文件路径或元数据 ' + rel);
  }
  return checkedFile(dir, path.join(dir, rel));
}

/** 读取每个存储源自己的入口，避免把过期的 CDN 缓存作为降级依据。404 才表示尚无发布。 */
export async function checkStable(client, payload, request) {
  if (payload.channel !== 'stable') return;
  const key = 'stable/latest.json';
  const res = typeof client.request === 'function'
    ? await client.request('GET', key)
    : await request(client, key, 'GET');
  if (res.status === 404) return;
  if (!res.ok) throw new Error(`[${client.id}] 无法确认稳定版入口 (${res.status})`);
  const prev = await res.json();
  if (prev?.schemaVersion !== 1 || prev.channel !== 'stable' || !validVersion(prev.version)) {
    throw new Error(`[${client.id}] 远端稳定版 latest.json 无效`);
  }
  if (newer(prev.version, payload.version)) {
    throw new Error(`[${client.id}] 拒绝将稳定版 v${prev.version} 降级为 v${payload.version}`);
  }
  if (prev.version === payload.version && (prev.manifestSha256 !== payload.manifestSha256 ||
      (prev.patchZip && prev.patchZip.sha256 !== payload.patchZip.sha256) ||
      (prev.portableZip?.sha256 && prev.portableZip.sha256 !== payload.portableZip.sha256))) {
    throw new Error(`[${client.id}] 同版本制品哈希冲突，拒绝覆盖`);
  }
}

// 切换入口后 CDN 可能仍返回旧内容。只重试公开读请求，绝不重放 PUT。
export async function verifyPublished(...args) {
  try { return await readPublished(...args); }
  catch {
    await new Promise(resolve => setTimeout(resolve, 1200));
    return readPublished(...args);
  }
}

async function readPublished(client, request, latestKey, latestBuf, patchKey, patchSize) {
  const res = await request(client, latestKey, 'GET');
  if (!res.ok || !latestBuf.equals(Buffer.from(await res.arrayBuffer()))) {
    throw new Error('latest.json 回读不一致');
  }
  const head = await request(client, patchKey, 'HEAD');
  if (head.status !== 200 || Number(head.headers.get('content-length')) !== patchSize) {
    throw new Error('补丁 HEAD 验证失败');
  }
  return client.id;
}
