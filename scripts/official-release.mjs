// Release 中继只接受固定上游和 release.yml 的用户发行版产物。
// 不执行包中程序，不调用系统解压器，也不把 GitHub 令牌发送给附件 CDN。
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { createHash } from 'node:crypto';
import { Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import unzipper from 'unzipper';
import { classifyLayer, verifyManifest } from './build-manifest.js';

const API = 'https://api.github.com/repos/c-x-b/arknights-live/releases/';
const CDN = ['release-assets.githubusercontent.com', 'objects.githubusercontent.com', 'github-releases.githubusercontent.com'];
const MANIFEST = 'app-manifest.json';
const SUMS = 'SHA256SUMS.txt';
const MB = 1024 ** 2;
const sha = data => createHash('sha256').update(data).digest('hex');
const requireValid = (ok, message) => { if (!ok) throw new Error(message); };

export function validateTag(tag) {
  requireValid(typeof tag === 'string' && /^v(?:0|[1-9]\d{0,8})(?:\.(?:0|[1-9]\d{0,8})){2}$/.test(tag),
    '正式版 tag 必须为 vX.Y.Z');
  return tag;
}

export function parseChecksums(text) {
  const result = new Map();
  for (const line of text.replace(/^\uFEFF/, '').replace(/\r?\n$/, '').split(/\r?\n/)) {
    const match = /^([a-f\d]{64})  ([A-Za-z0-9][A-Za-z0-9._-]*)$/i.exec(line);
    requireValid(match && !result.has(match[2]), 'SHA256SUMS.txt 格式错误或文件名重复');
    result.set(match[2], match[1].toLowerCase());
  }
  return result;
}

async function github(endpoint, { env = process.env, fetchFn = fetch }) {
  const asset = endpoint.startsWith('assets/');
  const token = env.GH_TOKEN || env.GITHUB_TOKEN;
  const headers = {
    Accept: asset ? 'application/octet-stream' : 'application/vnd.github+json',
    'User-Agent': 'arknights-live-release-relay',
    ...(token && { Authorization: 'Bearer ' + token }),
  };
  const signal = AbortSignal.timeout(asset ? 600_000 : 30_000);
  let res = await fetchFn(API + endpoint, { headers, signal, redirect: 'manual' });
  if (asset && res.status === 302) {
    const url = new URL(res.headers.get('location'));
    requireValid(url.protocol === 'https:' && CDN.includes(url.host) && !url.username && !url.password,
      'GitHub 附件重定向来源异常');
    res = await fetchFn(url.href, { signal, redirect: 'error' });
  }
  requireValid(res.status === 200, 'GitHub Release 请求失败 HTTP ' + res.status);
  return res;
}

async function getRelease(endpoint, options) {
  const release = await (await github(endpoint, options)).json();
  validateTag(release.tag_name);
  requireValid(release.draft === false && release.prerelease === false &&
    typeof release.published_at === 'string' && Number.isFinite(Date.parse(release.published_at)),
    '拒绝草稿、预发布或未正式发布的 Release');
  return release;
}

export async function latestOfficialTag(options = {}) {
  return (await getRelease('latest', options)).tag_name;
}

function releaseAssets(version, assets) {
  const prefix = 'arknights-live-' + version;
  const portable = prefix + '-win-x64.zip';
  const patch = prefix + '-patch-win-x64.zip';
  const setup = prefix + '-win-x64-setup.exe';
  const required = [SUMS, MANIFEST, patch, portable];
  const limits = new Map([[SUMS, 4096], [MANIFEST, 16 * MB], [patch, 5 * MB], [portable, 512 * MB], [setup, 512 * MB]]);
  const byName = new Map();
  for (const asset of assets) {
    const { id, state, digest, size, name } = asset;
    requireValid(limits.has(name) && !byName.has(name) && state === 'uploaded' &&
      Number.isSafeInteger(id) && id > 0 && Number.isSafeInteger(size) && size > 0 && size <= limits.get(name) &&
      typeof digest === 'string' && /^sha256:[a-f0-9]{64}$/i.test(digest), 'GitHub Release 附件、size 或 digest 异常');
    byName.set(name, { name, id, size, hash: digest.slice(7).toLowerCase() });
  }
  requireValid(required.every(name => byName.has(name)), 'GitHub Release 缺少正式附件');
  if (byName.has(setup)) required.push(setup);
  return { patch, portable, list: required.map(name => byName.get(name)) };
}

async function readAsset(dir, asset, reuse, options) {
  const { name, id, hash, size } = asset;
  const file = path.join(dir, name);
  const digest = createHash('sha256');
  let bytes = 0;
  const meter = new Transform({
    transform(chunk, encoding, done) {
      bytes += chunk.length;
      if (bytes > size) return done(new Error('附件体积超限 ' + name));
      digest.update(chunk);
      done(null, chunk);
    },
  });
  if (reuse) {
    const st = fs.lstatSync(file);
    requireValid(st.isFile() && st.nlink === 1 && st.size === size, '归档附件类型或大小异常 ' + name);
    meter.resume();
    await pipeline(fs.createReadStream(file), meter);
  } else {
    const res = await github('assets/' + id, options);
    requireValid(res.body, 'GitHub 附件为空 ' + name);
    await pipeline(res.body, meter, fs.createWriteStream(file, { flags: 'wx' }));
  }
  requireValid(bytes === size && digest.digest('hex') === hash, '附件大小或 SHA256 校验失败 ' + name);
}

function safePath(rel) {
  requireValid(typeof rel === 'string' && rel.length <= 512 &&
    !/[\\<>:"|?*\x00-\x1f\uFFFD]/.test(rel) && rel.split('/').every(part =>
      part && !/[. ]$/.test(part) && !/^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)/i.test(part)),
  '非法文件路径 ' + rel);
}

// 只读取中央目录列出的常规文件。写入路径由已核验的清单决定。
// 同时检查本地文件头，限制实际解压长度，避免歧义文件名和伪造解压体积。
async function inspectZip(file, patch, visit) {
  const zip = fs.readFileSync(file);
  const { files } = await unzipper.Open.buffer(zip);
  requireValid(files.length > 0 && files.length <= 50000, 'ZIP 条目数量异常');
  const seen = new Set();
  let total = 0;
  let executable = false;
  for (const entry of files) {
    const name = entry.path;
    const dir = name.endsWith('/');
    const rel = dir ? name.slice(0, -1) : name;
    safePath(rel);
    const lower = rel.toLowerCase();
    const type = (entry.externalFileAttributes >>> 16) & 0xf000;
    requireValid(!seen.has(lower) && (!type || type === (dir ? 0x4000 : 0x8000)) &&
      !(entry.externalFileAttributes & 0x400), 'ZIP 重复或特殊条目 ' + name);
    seen.add(lower);
    const { offsetToLocalFileHeader: offset, compressedSize, uncompressedSize } = entry;
    const method = zip.readUInt16LE(offset + 8);
    const nameEnd = offset + 30 + zip.readUInt16LE(offset + 26);
    const start = nameEnd + zip.readUInt16LE(offset + 28);
    const end = start + compressedSize;
    total += uncompressedSize;
    requireValid(zip.readUInt32LE(offset) === 0x04034b50 && zip.subarray(offset + 30, nameEnd).equals(Buffer.from(name)) &&
      !(zip.readUInt16LE(offset + 6) & 1) && (method === 0 || method === 8) && end <= zip.length &&
      total <= (patch ? 256 : 1024) * MB && uncompressedSize <= (patch ? 64 : 512) * MB,
    'ZIP 文件头、路径或体积异常 ' + name);
    if (dir) continue;
    if (name === 'arknights-live.exe' && uncompressedSize > 0 && compressedSize > 0) executable = true;
    if (!name.startsWith('resources/')) {
      requireValid(!patch && !lower.startsWith('resources/'), '补丁或资源路径异常 ' + name);
      continue;
    }
    requireValid(uncompressedSize <= 64 * MB, '资源文件过大 ' + name);
    const compressed = zip.subarray(start, end);
    const data = method === 0 ? compressed : zlib.inflateRawSync(compressed, { maxOutputLength: Math.max(1, uncompressedSize) });
    requireValid(data.length === uncompressedSize, 'ZIP 解压长度错误 ' + name);
    visit(name.slice('resources/'.length), data);
  }
  requireValid(patch || executable, '便携包缺少主程序');
}

function verifyTree(root, expected, prefix = '') {
  for (const ent of fs.readdirSync(root, { withFileTypes: true })) {
    const full = path.join(root, ent.name);
    const rel = prefix + ent.name;
    requireValid(!ent.isSymbolicLink(), '归档含链接 ' + rel);
    if (ent.isDirectory()) verifyTree(full, expected, rel + '/');
    else requireValid(ent.isFile() && expected.delete(rel) && fs.lstatSync(full).nlink === 1, '归档含未知文件 ' + rel);
  }
}

async function verifyBundle(dir, version, assets, reuse) {
  const resources = path.join(dir, 'resources');
  const manifestBytes = fs.readFileSync(path.join(dir, MANIFEST));
  const manifest = JSON.parse(manifestBytes);
  requireValid(manifest.schemaVersion === 1 && manifest.appVersion === version && manifest.arch === 'x64' &&
    typeof manifest.electronVersion === 'string' && manifest.electronVersion, '正式清单版本或架构错误');
  const files = new Map(Object.entries(manifest.files));
  for (const rel of files.keys()) {
    safePath(rel);
    requireValid(classifyLayer(rel), '未知清单分层 ' + rel);
  }
  files.set(MANIFEST, { size: manifestBytes.length, sha256: sha(manifestBytes) });
  if (reuse) {
    const expected = new Set([...assets.list.map(a => a.name), ...Array.from(files.keys(), p => 'resources/' + p)]);
    verifyTree(dir, expected);
    requireValid(!expected.size, '归档文件不完整');
    requireValid(manifestBytes.equals(fs.readFileSync(path.join(resources, MANIFEST))), '归档内外清单不符');
  }
  let assetBaseVersion;
  for (const patch of [false, true]) {
    const included = new Set();
    let meta;
    await inspectZip(path.join(dir, patch ? assets.patch : assets.portable), patch, (rel, data) => {
      if (patch && rel === 'patch-meta.json') {
        meta = JSON.parse(data);
        return;
      }
      // Electron 打包器可另附安装/更新辅助文件，不纳入增量清单。
      if (!patch && ['elevate.exe', 'app-update.yml'].includes(rel)) return;
      const expected = files.get(rel);
      requireValid(expected && data.length === expected.size && sha(data) === expected.sha256,
        'ZIP 内容与正式清单不符 ' + rel);
      included.add(rel);
      if (!patch && !reuse) {
        const target = path.join(resources, rel);
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.writeFileSync(target, data, { flag: 'wx' });
      }
    });
    if (patch) {
      requireValid(meta?.schemaVersion === 1 && ['core+sim+assets', 'diff'].includes(meta.kind) &&
        meta.toVersion === version && meta.requiredElectronVersion === manifest.electronVersion &&
        meta.arch === manifest.arch && meta.counts?.totalFiles === included.size - 1 &&
        Array.isArray(meta.removedFiles), '补丁元数据不一致');
      if (meta.kind === 'core+sim+assets') assetBaseVersion = meta.assetBaseVersion;
      for (const rel of meta.removedFiles) {
        safePath(rel);
        requireValid(classifyLayer(rel) && !files.has(rel), '补丁删除路径错误 ' + rel);
      }
    }
    for (const rel of files.keys()) {
      const layer = classifyLayer(rel);
      if (!patch || rel === MANIFEST || layer === 'core' || (layer === 'sim' && meta.kind !== 'diff')) {
        requireValid(included.has(rel), 'ZIP 缺少清单文件 ' + rel);
      }
    }
  }
  verifyManifest(resources);
  const features = JSON.parse(fs.readFileSync(path.join(resources, 'app/dist/build-features.json')));
  requireValid(features.channel === 'user' && features.devFeatures === false, '禁止中继开发者版');
  return assetBaseVersion;
}

export async function fetchOfficialRelease({ tag, projectRoot, env, fetchFn, log = () => {} }) {
  const version = validateTag(tag).slice(1);
  const options = { env, fetchFn };
  const release = await getRelease('tags/' + tag, options);
  requireValid(release.tag_name === tag, 'GitHub Release tag 不匹配');
  const assets = releaseAssets(version, release.assets);
  const sha256 = Object.fromEntries(assets.list.map(a => [a.name, a.hash]));
  const root = path.resolve(projectRoot, 'release');
  const archive = path.join(root, 'official');
  for (const folder of [root, archive]) {
    if (!fs.lstatSync(folder, { throwIfNoEntry: false })) fs.mkdirSync(folder);
    requireValid(fs.lstatSync(folder).isDirectory(), '归档目录类型错误或存在符号链接');
  }
  const dir = path.join(archive, tag);
  const previous = fs.lstatSync(dir, { throwIfNoEntry: false });
  requireValid(!previous || previous.isDirectory(), '版本目录类型错误或存在符号链接');
  const work = previous ? dir : fs.mkdtempSync(path.join(archive, '.' + tag + '-'));
  let minimum;
  try {
    for (const asset of assets.list) await readAsset(work, asset, !!previous, options);
    const sums = parseChecksums(fs.readFileSync(path.join(work, SUMS), 'utf8'));
    requireValid(sums.size === assets.list.length - 1 &&
      assets.list.slice(1).every(a => sums.get(a.name) === a.hash), 'SHA256SUMS.txt 与 GitHub digest 不一致');
    const base = await verifyBundle(work, version, assets, !!previous);
    const documented = /已安装 v(\d+\.\d+\.\d+) 或更高版本完整包/.exec(release.body || '')?.[1];
    requireValid(!documented || !base || documented === base, '发布说明和补丁基线不一致');
    minimum = documented || base;
    if (minimum) validateTag('v' + minimum);
    if (!previous) fs.renameSync(work, dir);
  } finally {
    if (!previous && fs.existsSync(work)) fs.rmSync(work, { recursive: true, force: true });
  }
  log('[OK] 已核验 GitHub Release ' + tag + ' ' + dir);
  return {
    tag, version, dir, sha256, minimum, files: assets.list.map(a => path.join(dir, a.name)),
    resourcesDir: path.join(dir, 'resources'), patchZipPath: path.join(dir, assets.patch),
    portableZipPath: path.join(dir, assets.portable), publishedAt: release.published_at, body: release.body || '',
  };
}
