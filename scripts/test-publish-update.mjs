/**
 * 双源增量更新发布脚本（scripts/publish-update.mjs）全链路回归测试。
 *
 * 覆盖：
 *   1. COS 原生 q-sign-algorithm=sha1 签名与 R2 AWS SigV4 签名构造校验（含 RFC 3986 特殊字符与查询串规范化）
 *   2. COS 安全拦截：禁止上传完整便携包 / 安装程序（含尾斜杠绕过）及超限大对象，允许轻量补丁包
 *   3. 凭据不完整显式报错（避免 CI 静默跳过 R2）与显式 --patch-zip 不存在报错
 *   4. CHANGELOG.md 版本变更条目解析
 *   5. 磁盘文件漂移防不可变缓存投毒、双源中途失败原子不发布 latest.json、跨版本内容寻址去重、新增源不误跳过与 --dry 零写入
 */
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  CosStorageClient,
  buildLatestJson,
  extractChangelogMarkdown,
  extractChangelogNotes,
  publishUpdate,
  resolveClientsFromEnv,
  signAwsV4Request,
  signCosRequest,
} from './publish-update.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PROJECT_ROOT = path.resolve(__dirname, '..');

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function createMemoryClient(id, label, publicBaseUrl, { cosGuard = false, failKey = null } = {}) {
  const store = new Map();
  const putOrder = [];
  const headCalls = [];
  const cosHelper = cosGuard
    ? new CosStorageClient({ bucket: 'test-123', region: 'ap-shanghai', secretId: 'id', secretKey: 'key' })
    : null;

  return {
    id,
    label,
    publicBaseUrl,
    store,
    putOrder,
    headCalls,
    async headObject(key) {
      headCalls.push(key);
      const val = store.get(key);
      return val ? { size: val.length, etag: sha256(val) } : null;
    },
    async putObject(key, body) {
      if (failKey && key.includes(failKey)) {
        throw new Error(`injected put failure on ${id}:${key}`);
      }
      const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
      if (cosHelper) cosHelper.assertSafeForCos(key, buf.length);
      store.set(key, buf);
      putOrder.push(key);
      return { size: buf.length };
    },
    async deleteObject(key) {
      store.delete(key);
    },
  };
}

function writeSampleRelease(root, version, filesMap) {
  const resourcesDir = path.join(root, 'resources');
  fs.rmSync(resourcesDir, { recursive: true, force: true });
  const manifestFiles = {};
  for (const [rel, text] of Object.entries(filesMap)) {
    const full = path.join(resourcesDir, rel);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    const buf = Buffer.from(text, 'utf8');
    fs.writeFileSync(full, buf);
    manifestFiles[rel] = { size: buf.length, sha256: sha256(buf) };
  }
  const manifest = {
    schemaVersion: 1,
    appVersion: version,
    electronVersion: '45.3.2',
    arch: 'x64',
    builtAt: '2026-12-22T12:00:00.000Z',
    simUpstream: { commit: 'fde0305e', commitDate: '2026-12-20T08:00:00+08:00' },
    files: manifestFiles,
  };
  fs.writeFileSync(path.join(resourcesDir, 'app-manifest.json'), JSON.stringify(manifest, null, 2) + '\n', 'utf8');
  const patchPath = path.join(root, `arknights-live-${version}-patch-win-x64.zip`);
  fs.writeFileSync(patchPath, Buffer.from(`fake-patch-${version}`));
  const portablePath = path.join(root, `arknights-live-${version}-win-x64.zip`);
  fs.writeFileSync(portablePath, Buffer.from(`fake-portable-${version}`));
  return { resourcesDir, patchPath, portablePath, manifest };
}

async function run() {
  // 1) 签名算法确定性测试（含大小写去重、RFC 3986 字符与查询串规范化）
  const cosAuth = signCosRequest({
    method: 'PUT',
    pathname: '/stable/latest.json',
    host: 'arknights-live-1300000000.cos.ap-shanghai.myqcloud.com',
    secretId: 'AKID_TEST',
    secretKey: 'SECRET_TEST',
    headers: { 'Content-Type': 'application/json', Host: 'arknights-live-1300000000.cos.ap-shanghai.myqcloud.com' },
    nowSec: 1700000000,
  });
  assert.match(cosAuth, /^q-sign-algorithm=sha1&q-ak=AKID_TEST&q-sign-time=1699999940;1700000600&/);
  assert.match(cosAuth, /q-header-list=content-type;host/);
  assert.match(cosAuth, /q-signature=[a-f0-9]{40}$/);

  const awsSigned = signAwsV4Request({
    method: 'PUT',
    endpoint: 'https://acc123.r2.cloudflarestorage.com',
    bucket: 'arknights-live',
    key: "stable/files/a!b'c(d)*",
    query: 'z=2&a=1',
    accessKeyId: 'R2_KEY',
    secretAccessKey: 'R2_SECRET',
    body: Buffer.from('hello'),
    now: new Date('2026-12-22T12:00:00.000Z'),
  });
  assert.equal(awsSigned.url, 'https://acc123.r2.cloudflarestorage.com/arknights-live/stable/files/a%21b%27c%28d%29%2A?a=1&z=2');
  assert.match(
    awsSigned.headers.Authorization,
    /^AWS4-HMAC-SHA256 Credential=R2_KEY\/20261222\/auto\/s3\/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=[a-f0-9]{64}$/,
  );

  // 2) COS 安全拦截：禁止完整包 / 安装程序 / 尾斜杠绕过 / 超限大文件
  const cosGuard = new CosStorageClient({
    bucket: 'arknights-live-1300000000',
    region: 'ap-shanghai',
    secretId: 'id',
    secretKey: 'key',
    maxObjectBytes: 1024,
  });
  assert.throws(() => cosGuard.assertSafeForCos('stable/v0.3.0/arknights-live-0.3.0-win-x64.zip', 100), /禁止上传完整安装包/);
  assert.throws(() => cosGuard.assertSafeForCos('stable/v0.3.0/arknights-live-0.3.0-win-x64.zip/', 100), /禁止上传完整安装包/);
  assert.throws(() => cosGuard.assertSafeForCos('stable/v0.3.0/arknights-live-0.3.0-win-x64-setup.exe', 100), /禁止上传完整安装包/);
  assert.throws(() => cosGuard.assertSafeForCos('stable/files/hugeblob', 2048), /超过上限/);
  cosGuard.assertSafeForCos('stable/v0.3.0/arknights-live-0.3.0-patch-win-x64.zip', 512);

  // 3) 部分凭据缺失显式报错（防止 CI 静默跳过 R2）
  assert.throws(
    () =>
      resolveClientsFromEnv({
        R2_ENDPOINT: 'https://acc.r2.cloudflarestorage.com',
        R2_BUCKET: 'arknights-live',
        R2_ACCESS_KEY_ID: 'key',
        R2_SECRET_ACCESS_KEY: 'secret',
        R2_PUBLIC_BASE_URL: '',
      }),
    /R2 凭据配置不完整.*R2_PUBLIC_BASE_URL/,
  );
  assert.throws(
    () =>
      resolveClientsFromEnv({
        COS_SECRET_ID: 'id',
        COS_SECRET_KEY: 'key',
        COS_REGION: 'ap-shanghai',
        COS_BUCKET: '',
      }),
    /COS 凭据配置不完整.*COS_BUCKET/,
  );
  assert.throws(() => resolveClientsFromEnv({}, { targets: ['cos', 'r3'] }), /未知发布目标.*r3/);

  // 4) CHANGELOG.md 提取
  const realNotes = extractChangelogNotes(path.join(PROJECT_ROOT, 'CHANGELOG.md'), '0.2.8');
  assert.ok(realNotes.length >= 2, '应能从 CHANGELOG.md 提取 v0.2.8 变更列表');
  const realMd = extractChangelogMarkdown(path.join(PROJECT_ROOT, 'CHANGELOG.md'), '0.2.8');
  assert.match(realMd, /\*\*支持 MuMu 安卓模拟器/, '应保留 Markdown 原始粗体格式');

  // 5) 端到端发布：原子顺序 + 跨版本去重 + 新增源不误跳过 + 漂移防护 + 中途失败不发 latest.json + dry-run
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-pub-upd-'));
  try {
    fs.writeFileSync(
      path.join(tmpDir, 'CHANGELOG.md'),
      '# 更新日志\n\n## v0.3.1\n\n- **优化**：测试热更增量\n- 修复若干边界问题\n\n## v0.3.0\n\n- 首版在线更新\n',
      'utf8',
    );

    const cos = createMemoryClient('cos', '腾讯云 COS（国内高速）', 'https://cos.example.test', { cosGuard: true });
    const r2 = createMemoryClient('r2', 'Cloudflare R2（备用源）', 'https://r2.example.test');
    const mockFetch = async (url) => {
      for (const client of [cos, r2]) {
        if (url.startsWith(`${client.publicBaseUrl}/`)) {
          const key = url.slice(client.publicBaseUrl.length + 1);
          const buf = client.store.get(key);
          if (!buf) return new Response('not found', { status: 404 });
          return new Response(buf, { status: 200 });
        }
      }
      return new Response('not found', { status: 404 });
    };

    const env = { QUARK_SHARE_URL: 'https://pan.quark.cn/s/demo123' };

    // 5a) 首次发布 v0.3.0 到 R2
    const rel0 = writeSampleRelease(tmpDir, '0.3.0', {
      'app/dist/main/main.js': 'main-v030',
      'app/dist/ui/index.html': 'ui-v030',
      'assets/equipment-icons/M3茧甲.png': 'png-same',
    });

    // 显式传不存在的 --patch-zip 或 --portable-zip 均应报错
    await assert.rejects(
      () =>
        publishUpdate({
          projectRoot: tmpDir,
          resourcesDir: rel0.resourcesDir,
          patchZipPath: path.join(tmpDir, 'does-not-exist.zip'),
          clients: [r2],
          env,
          fetchFn: mockFetch,
          log: () => {},
        }),
      /指定的增量补丁包不存在/,
    );
    await assert.rejects(
      () =>
        publishUpdate({
          projectRoot: tmpDir,
          resourcesDir: rel0.resourcesDir,
          portableZipPath: path.join(tmpDir, 'missing-portable.zip'),
          clients: [r2],
          env,
          fetchFn: mockFetch,
          log: () => {},
        }),
      /指定的完整便携包不存在/,
    );

    // dry-run 不写入任何数据
    const dryRes = await publishUpdate({
      projectRoot: tmpDir,
      resourcesDir: rel0.resourcesDir,
      patchZipPath: rel0.patchPath,
      portableZipPath: rel0.portablePath,
      clients: [r2],
      env,
      fetchFn: mockFetch,
      dry: true,
      log: () => {},
    });
    assert.equal(dryRes.mode, 'dry');
    assert.equal(r2.putOrder.length, 0);

    const pub0 = await publishUpdate({
      projectRoot: tmpDir,
      resourcesDir: rel0.resourcesDir,
      patchZipPath: rel0.patchPath,
      portableZipPath: rel0.portablePath,
      clients: [r2],
      env,
      fetchFn: mockFetch,
      log: () => {},
    });
    assert.equal(pub0.mode, 'published');
    assert.equal(pub0.statsByTarget.r2.uploadedBlobs, 3);
    assert.equal(r2.putOrder.at(-1), 'stable/latest.json');
    assert.equal(r2.putOrder.some((k) => k.endsWith('0.3.0-win-x64.zip')), false);

    // 5b) 第二次发布 v0.3.1 到 COS + R2（仅改 1 个文件，首次接入 COS）
    const rel1 = writeSampleRelease(tmpDir, '0.3.1', {
      'app/dist/main/main.js': 'main-v031-changed',
      'app/dist/ui/index.html': 'ui-v030',
      'assets/equipment-icons/M3茧甲.png': 'png-same',
    });
    r2.putOrder.length = 0;

    const pub1 = await publishUpdate({
      projectRoot: tmpDir,
      resourcesDir: rel1.resourcesDir,
      patchZipPath: rel1.patchPath,
      portableZipPath: rel1.portablePath,
      clients: [cos, r2],
      env,
      fetchFn: mockFetch,
      log: () => {},
    });

    assert.equal(pub1.statsByTarget.r2.uploadedBlobs, 1);
    assert.equal(pub1.statsByTarget.r2.skippedBlobs, 2);
    assert.equal(pub1.statsByTarget.cos.uploadedBlobs, 3);
    assert.equal(pub1.statsByTarget.cos.skippedBlobs, 0);

    const latest = JSON.parse(r2.store.get('stable/latest.json').toString('utf8'));
    assert.equal(latest.schemaVersion, 1);
    assert.equal(latest.version, '0.3.1');
    assert.equal(latest.minAutoUpdateVersion, '0.3.0');
    assert.deepEqual(
      latest.sources.map((s) => s.id),
      ['cos', 'r2'],
    );
    assert.equal(latest.portableZip.url, 'https://pan.quark.cn/s/demo123');
    assert.equal(latest.portableZip.fallbackUrl, 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1');
    assert.equal(latest.portableZip.sha256, sha256(fs.readFileSync(rel1.portablePath)));
    assert.deepEqual(latest.releaseNotes, ['优化：测试热更增量', '修复若干边界问题']);
    assert.equal(latest.releaseNotesMarkdown, '- **优化**：测试热更增量\n- 修复若干边界问题');
    assert.equal(cos.putOrder.at(-1), 'stable/latest.json');
    assert.equal(r2.putOrder.at(-1), 'stable/latest.json');
    assert.equal(latest.manifestUrl, 'https://r2.example.test/stable/v0.3.1/app-manifest.json');
    assert.equal(typeof buildLatestJson, 'function');

    // 5c) 磁盘文件漂移（与 app-manifest.json 哈希不符）必须拦截，绝不投毒不可变缓存或写 latest.json
    const relDrift = writeSampleRelease(tmpDir, '0.3.2', {
      'app/dist/main/main.js': 'expected-content',
    });
    fs.writeFileSync(path.join(relDrift.resourcesDir, 'app/dist/main/main.js'), 'DRIFTED_CONTENT!', 'utf8');
    const freshCos = createMemoryClient('cos', 'COS', 'https://cos2.example.test', { cosGuard: true });
    await assert.rejects(
      () =>
        publishUpdate({
          projectRoot: tmpDir,
          resourcesDir: relDrift.resourcesDir,
          clients: [freshCos],
          env,
          fetchFn: mockFetch,
          checkRemoteBaseline: false,
          log: () => {},
        }),
      /校验不一致/,
    );
    assert.equal(freshCos.store.has('stable/latest.json'), false);

    // 5d) 备源上传中途失败时，主源与备源均不得提前发布 latest.json
    const relFail = writeSampleRelease(tmpDir, '0.3.3', {
      'app/dist/main/main.js': 'v033-ok',
    });
    const okCos = createMemoryClient('cos', 'COS', 'https://cos3.example.test', { cosGuard: true });
    const badR2 = createMemoryClient('r2', 'R2', 'https://r2-3.example.test', { failKey: 'app-manifest.json' });
    await assert.rejects(
      () =>
        publishUpdate({
          projectRoot: tmpDir,
          resourcesDir: relFail.resourcesDir,
          clients: [okCos, badR2],
          env,
          fetchFn: mockFetch,
          checkRemoteBaseline: false,
          log: () => {},
        }),
      /injected put failure/,
    );
    assert.equal(okCos.store.has('stable/latest.json'), false, '任一源失败时主源也不得发布 latest.json');
    assert.equal(badR2.store.has('stable/latest.json'), false);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }

  console.log('PASS publish-update: signing, COS guards, partial-env checks, drift guard, atomic fail-safe & per-source dedup');
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
