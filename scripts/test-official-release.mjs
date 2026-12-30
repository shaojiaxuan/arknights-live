// 纯离线构造工作流同结构的 ZIP、REST 和下载重定向。
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { distribute } from './distribute.mjs';
import { buildQuarkGuideFile, buildQuarkVersionGuideFile } from './publish-quark.mjs';
import { publishUpdate } from './publish-update.mjs';
import { writeZipFile } from './build-patch.js';
import { fetchOfficialRelease, latestOfficialTag, parseChecksums, validateTag } from './official-release.mjs';

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-official-'));
const tag = 'v1.2.3';
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const json = obj => Buffer.from(JSON.stringify(obj));
const api = 'https://api.github.com/repos/c-x-b/arknights-live/releases/';
const cdn = 'https://release-assets.githubusercontent.com/fixture/';
const zip = entries => {
  const dest = path.join(tmp, 'fixture.zip');
  writeZipFile(dest, entries.map(([zipPath, data]) => ({ zipPath, data })));
  return fs.readFileSync(dest);
};

function fixture(opts = {}) {
  const projectRoot = fs.mkdtempSync(path.join(tmp, 'isolated-'));
  const features = json({ channel: opts.dev ? 'dev' : 'user', devFeatures: !!opts.dev });
  const rel = opts.rel || 'app/dist/build-features.json';
  const manifest = json({
    appVersion: '1.2.3', schemaVersion: 1, arch: 'x64', electronVersion: '45.3.2',
    files: { [rel]: { size: features.length, sha256: digest(features) } },
    layers: {
      core: { fileCount: 1, totalBytes: features.length },
      sim: { fileCount: 0, totalBytes: 0 }, assets: { fileCount: 0, totalBytes: 0 },
    },
  });
  const entries = [['resources/app-manifest.json', manifest], ['resources/' + rel, features]];
  const portable = zip([['arknights-live.exe', Buffer.from(opts.missingExe ? '' : 'MZ')], ...entries, ...(opts.extra || [])]);
  const patch = zip([
    ...entries.slice(0, 1), ['resources/' + rel, opts.patchData || features],
    ['resources/patch-meta.json', json({
      schemaVersion: 1, kind: 'core+sim+assets', arch: 'x64', requiredElectronVersion: '45.3.2',
      toVersion: '1.2.3', counts: { totalFiles: 1 }, removedFiles: [], ...opts.patchMeta,
    })],
  ]);
  const payloads = {
    'app-manifest.json': manifest,
    'arknights-live-1.2.3-win-x64.zip': portable,
    'arknights-live-1.2.3-patch-win-x64.zip': patch,
  };
  if (opts.setup) payloads['arknights-live-1.2.3-win-x64-setup.exe'] = Buffer.from('installer');
  payloads['SHA256SUMS.txt'] = Buffer.from(Object.entries(payloads)
    .map(([name, data]) => digest(opts.badSum ? Buffer.from('bad') : data) + '  ' + name + '\r\n').join(''));
  const release = {
    tag_name: tag, draft: false, prerelease: false, published_at: '2026-01-02T03:04:05Z', body: 'notes',
    assets: Object.entries(payloads).map(([name, data], i) => ({
      name, id: i + 1, state: 'uploaded', size: data.length, digest: 'sha256:' + digest(data),
    })),
  };
  const calls = [];
  const fetchFn = async (url, init) => {
    calls.push(url);
    if (url.startsWith(cdn)) {
      assert.equal(init.headers, undefined, 'CDN 不得携带鉴权');
      return new Response(Object.values(payloads)[Number(url.slice(cdn.length)) - 1]);
    }
    assert.equal(init.headers.Authorization, 'Bearer dummy');
    assert.equal(init.redirect, 'manual');
    if (url === api + 'tags/' + tag || url === api + 'latest') return Response.json(release);
    assert.ok(url.startsWith(api + 'assets/'));
    return Response.redirect((opts.cdn || cdn) + url.split('/').at(-1), 302);
  };
  const params = { tag, projectRoot, fetchFn, env: { GH_TOKEN: 'dummy' } };
  return { params, release, calls, payloads, get: () => fetchOfficialRelease(params) };
}

try {
  for (const invalid of ['v1.2.3-beta', '1.2.3', 'v1.02.3', 'v1.2.3/..', 'v1.2.3\n', null]) {
    assert.throws(() => validateTag(invalid));
  }
  assert.throws(() => parseChecksums(('a'.repeat(64) + '  a.zip\n').repeat(2)));
  await assert.rejects(fixture({ missingExe: true }).get(), /主程序/);
  const ok = fixture({ setup: true, patchMeta: { assetBaseVersion: '0.4.2' } });
  assert.equal(await latestOfficialTag(ok.params), tag);
  const release = await ok.get();
  assert.equal(release.dir, path.join(ok.params.projectRoot, 'release/official', tag));
  assert.equal(release.files.length, 5);
  assert.equal(release.minimum, '0.4.2');
  assert.ok(release.files.every(p => path.isAbsolute(p) && digest(fs.readFileSync(p)) === release.sha256[path.basename(p)]));
  assert.deepEqual(fs.readdirSync(release.resourcesDir).sort(), ['app', 'app-manifest.json']);
  const preview = await publishUpdate({
    tag, official: release, dry: true, projectRoot: ok.params.projectRoot, env: {},
    clients: [{ id: 'cos', publicBaseUrl: 'https://cos.example.test' }],
    fetchFn: async () => new Response(null, { status: 404 }), log: () => {},
  });
  assert.equal(preview.mode, 'dry');
  assert.equal(preview.version, release.version);
  assert.equal(preview.latestPayload.minAutoUpdateVersion, '0.4.2');
  // 端到端只替换 HTTP。按 Release 实际流向串联下载、归档、已有夸克文件对账、签名 PUT 和公开回读。
  const end = fixture();
  const stores = { cos: new Map(), r2: new Map() };
  const env = {
    GH_TOKEN: 'dummy', QUARK_COOKIE: 'session=mock',
    COS_BUCKET: 'test-0000', COS_REGION: 'ap-test', COS_SECRET_ID: 'mock', COS_SECRET_KEY: 'mock',
    COS_PUBLIC_BASE_URL: 'https://cos.example.test', R2_PUBLIC_BASE_URL: 'https://r2.example.test',
    R2_BUCKET: 'mock', R2_ENDPOINT: 'https://s3.example.test', R2_ACCESS_KEY_ID: 'mock', R2_SECRET_ACCESS_KEY: 'mock',
  };
  const requests = [];
  const fetchFn = async (url, init) => {
    if (url.startsWith(api) || url.startsWith(cdn)) return end.params.fetchFn(url, init);
    const { hostname, pathname, searchParams } = new URL(url);
    const headers = new Headers(init.headers);
    if (hostname === 'drive-pc.quark.cn') {
      assert.equal(headers.get('Cookie'), env.QUARK_COOKIE);
      assert.equal(init.method, 'GET');
      const guide = buildQuarkGuideFile('1.2.3');
      const vGuide = buildQuarkVersionGuideFile('1.2.3');
      const lists = {
        0: [{ fid: 'base', file_name: 'Arknights-Live' }],
        base: [{ fid: 'ver', file_name: tag }, { fid: 'guide', file_name: guide.fileName, file: true,
          size: Buffer.byteLength(guide.content), sha256: digest(guide.content) }],
        ver: [
          ...Object.entries(end.payloads).map(([name, bytes]) =>
            ({ fid: name, file: true, file_name: name, size: bytes.length, sha256: digest(bytes) })),
          { fid: 'vguide', file_name: vGuide.fileName, file: true,
            size: Buffer.byteLength(vGuide.content), sha256: digest(vGuide.content) },
        ],
      };
      const list = lists[searchParams.get('pdir_fid')];
      return Response.json({ status: 200, code: 0, data: { list } });
    }
    assert.equal(headers.get('cookie'), null);
    const id = hostname.includes('.myqcloud.com') || hostname === 'cos.example.test' ? 'cos' : 'r2';
    const key = pathname.slice(pathname.indexOf('stable/'));
    requests.push(id + ' ' + init.method + ' ' + key);
    if (init.method === 'PUT') {
      assert.ok(headers.has('authorization'));
      assert.ok(!key.endsWith('-win-x64.zip') || key.includes('-patch-'));
      stores[id].set(key, Buffer.from(init.body));
      return new Response(null);
    }
    const bytes = stores[id].get(key);
    if (!bytes) return new Response(null, { status: 404 });
    return new Response(init.method === 'HEAD' ? null : bytes, { headers: { 'content-length': String(bytes.length) } });
  };
  const done = await distribute({ ...end.params, env, fetchFn, log: () => {} });
  assert.equal(done.mode, 'distributed');
  assert.deepEqual(stores.cos, stores.r2);
  for (const id of ['cos', 'r2']) {
    assert.ok(requests.includes(id + ' GET stable/latest.json'));
    assert.ok(requests.includes(id + ' HEAD stable/v1.2.3/arknights-live-1.2.3-patch-win-x64.zip'));
    assert.ok(stores[id].get('stable/latest.json'));
  }
  console.log('PASS 全渠道 HTTP mock 串联真实归档、夸克复用、COS/R2 签名上传与双源回读');
  const count = ok.calls.length;
  assert.deepEqual(await ok.get(), release);
  assert.equal(ok.calls.length, count + 1, '缓存复验只请求 REST 元信息');
  fs.writeFileSync(path.join(release.resourcesDir, 'app-manifest.json'), '{"files":{"../../escape":{}}}');
  await assert.rejects(ok.get(), /归档内外清单不符/);
  const other = fixture();
  const archive = await other.get();
  fs.writeFileSync(archive.patchZipPath, 'foreign');
  await assert.rejects(other.get(), /归档/);
  assert.equal(fs.readFileSync(archive.patchZipPath, 'utf8'), 'foreign');
  for (const mutate of [
    r => { r.tag_name = 'v1.2.4'; }, r => { r.prerelease = true; }, r => { r.draft = true; },
    r => { r.assets[0].size++; }, r => { r.assets[1].digest = null; },
    r => { r.assets[0].digest = 'sha256:' + '0'.repeat(64); },
    r => { r.assets[0].name = '../outside'; }, r => { r.assets.pop(); },
  ]) {
    const bad = fixture();
    mutate(bad.release);
    await assert.rejects(bad.get());
  }
  for (const opts of [
    { dev: true }, { badSum: true }, { cdn: 'https://githubusercontent.com.evil.invalid/' },
    { extra: [['resources/../escape', Buffer.alloc(1)]] }, { rel: 'app/../../escape' },
    { extra: [['RESOURCES/App/dist/build-features.json', Buffer.alloc(1)]] },
    { patchData: Buffer.from('changed') }, { patchMeta: { toVersion: '1.2.4' } },
    { patchMeta: { removedFiles: ['../../escape'] } },
  ]) {
    const bad = fixture(opts);
    await assert.rejects(bad.get());
    assert.deepEqual(fs.readdirSync(path.join(bad.params.projectRoot, 'release/official')), []);
  }
  if (process.platform !== 'win32') {
    const bad = fixture();
    fs.symlinkSync(tmp, path.join(bad.params.projectRoot, 'release'));
    await assert.rejects(bad.get(), /链接/);
  }
  console.log('PASS GitHub 正式包验证、原子归档复用、补丁一致性、路径与鉴权隔离');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
