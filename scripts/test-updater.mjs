/**
 * 主进程更新引擎（src/main/updater.ts）与原生替换器（bin/ak-updater.exe）全链路回归测试。
 *
 * 覆盖：
 *   1. SemVer 比对、URL 协议白名单、路径穿越/保留名/换行注入拦截
 *   2. 纯 Node ZIP 解包（中文路径、CRC32 篡改拒绝、路径穿越拒绝、ZIP 炸弹体积上限拒绝、大小写冲突重名拒绝）
 *   3. 缺失 manifestSha256 拒绝、Electron 底座/最低在线基线 -> full-required（夸克 + GitHub 引导）
 *   4. COS 403 / SHA-256 投毒 -> 自动回退 R2；R2 入口失效 -> 自动回退备入口；混合 patchZip + 缺失块回填
 *   5. 并发 check/download 去重、cancelDownload 干净回到 available、监听防打断、spawn 异常不退出应用
 *   6. 真实 bin/ak-updater.exe：中文+空格路径全量替换/等待父进程/自更新/重启、Windows 仅改大小写重命名、
 *      独占锁（stdin 确定性释放）触发 REMOVE+APPLY 完整逆序回滚及回滚后直接重试、
 *      根目录/目录重叠/路径穿越拒绝、NTFS 目录联接防穿透删除
 */
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PROJECT_ROOT = path.resolve(__dirname, '..');

const {
  UpdaterService,
  compareSemver,
  computeManifestDiff,
  extractZipEntries,
  formatUpdatePlan,
  isAllowedUpdateUrl,
  isSafeRelPath,
  parseSemver,
} = require(path.join(PROJECT_ROOT, 'dist', 'main', 'updater.js'));
const { verifyPatch } = require('./verify-patch.js');
const { buildPatch, writeZipFile } = require(path.join(PROJECT_ROOT, 'scripts', 'build-patch.js'));

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function makeManifest(version, electronVersion, filesMap) {
  const files = {};
  for (const [rel, content] of Object.entries(filesMap)) {
    const buf = Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8');
    files[rel] = { size: buf.length, sha256: sha256(buf) };
  }
  const obj = {
    schemaVersion: 1,
    appVersion: version,
    electronVersion,
    arch: 'x64',
    builtAt: '2026-12-22T12:00:00.000Z',
    files,
  };
  const buf = Buffer.from(JSON.stringify(obj, null, 2) + '\n', 'utf8');
  return { obj, buf, sha256: sha256(buf) };
}

function startMockServer(handler) {
  return new Promise((resolve, reject) => {
    const server = http.createServer(handler);
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function testRepair() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-repair-'));
  try {
    const resourcesDir = path.join(root, 'resources');
    const manifestFile = path.join(resourcesDir, 'app-manifest.json');
    const updaterExe = path.join(resourcesDir, 'bin/ak-updater.exe');
    const files = {
      'app/main.js': 'good',
      'assets/图标.webp': 'image',
      'assets/copy.webp': 'image',
      'bin/ak-updater.exe': 'runner',
    };
    const manifest = makeManifest('0.3.1', '45.3.2', files);
    for (const [rel, data] of Object.entries(files)) {
      const dest = path.join(resourcesDir, rel);
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.writeFileSync(dest, data);
    }
    fs.writeFileSync(manifestFile, manifest.buf);
    const personal = path.join(resourcesDir, 'private.json');
    fs.writeFileSync(personal, 'keep');
    const sources = ['cos', 'r2'].map(id => ({
      id, manifestUrl: 'https://' + id + '/manifest', filesBaseUrl: 'https://' + id + '/files',
    }));
    const feed = { schemaVersion: 1, version: '0.3.1', electronVersion: '45.3.2', sources, manifestSha256: manifest.sha256 };
    const requests = [];
    let live = false;
    let spawned = false;
    const make = (overrides = {}) => new UpdaterService({
      currentVersion: feed.version, electronVersion: feed.electronVersion, isPackaged: true,
      resourcesDir, manifestFile, updatesDir: path.join(root, 'updates'), updaterExe,
      latestUrls: ['https://cos/latest.json'], isLiveActive: () => live,
      spawnFn: exe => {
        assert.equal(fs.readFileSync(exe, 'utf8'), 'runner');
        spawned = true;
        return { unref() {} };
      },
      fetchFn: async url => {
        if (url.endsWith('/latest.json')) return Response.json(feed);
        if (url.endsWith('/manifest')) return new Response(manifest.buf);
        requests.push(url);
        if (url.startsWith('https://cos/')) return new Response('incorrect');
        const data = Object.values(files).find(x => url.endsWith('/' + sha256(Buffer.from(x))));
        assert.ok(data);
        return new Response(data);
      },
      ...overrides,
    });
    const service = make();
    const clean = await service.repairInstallation();
    assert.equal(clean.status, 'up-to-date');
    assert.equal(clean.filesDone, 4);
    assert.equal(clean.repair, true);
    assert.equal(requests.length, 0);
    const cancel = make();
    cancel.on('state', st => {
      if (st.status === 'checking' && st.filesTotal) cancel.cancelDownload();
    });
    assert.equal((await cancel.repairInstallation()).status, 'idle');
    assert.equal((await make({ currentVersion: '0.3.2' }).repairInstallation()).status, 'error');
    assert.equal((await make({ electronVersion: '44' }).repairInstallation()).status, 'full-required');
    assert.equal((await make({ isPackaged: false }).repairInstallation()).status, 'error');
    feed.manifestSha256 = '0'.repeat(64);
    assert.equal((await make().repairInstallation()).status, 'error');
    feed.manifestSha256 = manifest.sha256;

    fs.writeFileSync(manifestFile, '{');
    const manifestOnly = await make().repairInstallation();
    assert.equal(manifestOnly.status, 'ready');
    assert.deepEqual(fs.readFileSync(manifestOnly.stagedPlanPath, 'utf8').match(/^APPLY=.+/gm), ['APPLY=app-manifest.json']);
    fs.writeFileSync(manifestFile, manifest.buf);
    fs.writeFileSync(path.join(resourcesDir, 'app/main.js'), 'evil');
    fs.unlinkSync(path.join(resourcesDir, 'assets/图标.webp'));
    fs.unlinkSync(path.join(resourcesDir, 'assets/copy.webp'));
    fs.unlinkSync(updaterExe);
    assert.equal((await service.checkForUpdates()).status, 'up-to-date');
    const newer = await make({ currentVersion: '0.3.0' }).repairInstallation();
    assert.equal(newer.status, 'available');
    assert.equal(requests.length, 0, '跨版本需确认后才下载');
    const cancelDownload = make();
    cancelDownload.on('state', st => {
      if (st.status === 'downloading') cancelDownload.cancelDownload();
    });
    assert.equal((await cancelDownload.repairInstallation()).status, 'idle');
    let ready = await service.repairInstallation();
    assert.equal(ready.status, 'ready');
    assert.equal(ready.downloadMode, 'files');
    assert.equal(ready.filesDone, 4);
    assert.equal(requests.filter(url => url.startsWith('https://r2/')).length, 3, '同哈希只取一次');
    assert.equal((await service.checkForUpdates()).status, 'ready');
    const plan = fs.readFileSync(ready.stagedPlanPath, 'utf8');
    assert.doesNotMatch(plan, /^REMOVE=|private\.json/m);
    assert.equal(plan.match(/^APPLY=.+/gm).at(-1), 'APPLY=app-manifest.json');
    assert.equal(fs.readFileSync(path.join(resourcesDir, 'app/main.js'), 'utf8'), 'evil');
    live = true;
    assert.equal(service.applyAndRestart().deferred, true);
    assert.equal(spawned, false);
    live = false;
    fs.unlinkSync(ready.stagedPlanPath);
    assert.match(service.applyAndRestart().reason, /修复文件已失效/);
    assert.equal(spawned, false);
    const expired = service.getState();
    assert.equal(expired.status, 'error');
    assert.equal(expired.repair, true);
    assert.equal(expired.stagedPlanPath, undefined);
    assert.equal(expired.deferredReason, undefined);
    ready = await service.repairInstallation();
    assert.equal(ready.status, 'ready');
    fs.unlinkSync(ready.stagedPlanPath);
    assert.equal((await service.checkForUpdates()).status, 'up-to-date');
    ready = await service.repairInstallation();
    fs.unlinkSync(ready.stagedPlanPath);
    ready = await service.repairInstallation();
    assert.ok(fs.existsSync(ready.stagedPlanPath), '直接重试也应重新生成丢失的计划');
    const stage = path.join(path.dirname(ready.stagedPlanPath), 'resources');
    fs.writeFileSync(path.join(stage, 'bin/ak-updater.exe'), 'tampered');
    assert.equal(service.applyAndRestart().ok, false);
    assert.equal(spawned, false);
    assert.equal((await service.repairInstallation()).status, 'ready');
    assert.equal(service.applyAndRestart().ok, true);
    assert.equal(spawned, true);
    fs.cpSync(stage, resourcesDir, { recursive: true });
    assert.equal((await make().repairInstallation()).status, 'up-to-date');
    assert.equal(fs.readFileSync(personal, 'utf8'), 'keep');
    console.log('PASS repair: scan, cancellation, same-size corruption, manifest, failover, runner recovery, live guard and recheck');
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

async function run() {
  await testRepair();
  // 1) SemVer、URL 协议、路径安全与计划防注入单测
  assert.equal(compareSemver('0.3.1', '0.3.0') > 0, true);
  assert.equal(compareSemver('v0.10.0', '0.2.9') > 0, true);
  assert.equal(compareSemver('0.3.0-beta.1', '0.3.0') < 0, true);
  assert.equal(compareSemver('0.3.0', '0.3.0'), 0);
  assert.equal(parseSemver('1.0.0-..'), null);
  assert.equal(parseSemver('1.0.0-a.'), null);
  assert.equal(parseSemver('9.9.9/../../../records'), null);

  assert.equal(isAllowedUpdateUrl('https://update.954642.xyz/stable/latest.json'), true);
  assert.equal(isAllowedUpdateUrl('http://127.0.0.1:8080/test'), true);
  assert.equal(isAllowedUpdateUrl('http://evil.example.com/a'), false);
  assert.equal(isAllowedUpdateUrl('file:///C:/Windows/win.ini'), false);
  assert.equal(isAllowedUpdateUrl('javascript:alert(1)'), false);

  assert.equal(isSafeRelPath('app/dist/main/main.js'), true);
  assert.equal(isSafeRelPath('assets/equipment-icons/M3茧甲.png'), true);
  assert.equal(isSafeRelPath('../evil.txt'), false);
  assert.equal(isSafeRelPath('app/../../evil.txt'), false);
  assert.equal(isSafeRelPath('/etc/passwd'), false);
  assert.equal(isSafeRelPath('C:\\Windows\\win.ini'), false);
  assert.equal(isSafeRelPath('app/CON.js'), false);
  assert.equal(isSafeRelPath('app/nul'), false);
  assert.equal(isSafeRelPath('app/trailing.'), false);
  assert.equal(isSafeRelPath('app/a|b.js'), false);

  // formatUpdatePlan 顺序与换行注入校验：REMOVE 必须在 APPLY 之前，app-manifest.json 必须是最后一条 APPLY
  const orderedPlan = formatUpdatePlan({
    pid: 0,
    resourcesDir: 'C:/tmp/res',
    stageDir: 'C:/tmp/stage',
    backupDir: 'C:/tmp/bak',
    applyFiles: ['app-manifest.json', 'assets/foo.png', 'app/main.js'],
    removeFiles: ['assets/Foo.png'],
  });
  const opLines = orderedPlan
    .trim()
    .split('\n')
    .filter((l) => l.startsWith('REMOVE=') || l.startsWith('APPLY='));
  assert.deepEqual(opLines, ['REMOVE=assets/Foo.png', 'APPLY=assets/foo.png', 'APPLY=app/main.js', 'APPLY=app-manifest.json']);

  assert.throws(
    () =>
      formatUpdatePlan({
        pid: 0,
        resourcesDir: 'C:/tmp/res',
        stageDir: 'C:/tmp/stage',
        backupDir: 'C:/tmp/bak',
        restartArgs: ['--ok\nREMOVE=app/main.js'],
        applyFiles: ['app/main.js'],
        removeFiles: [],
      }),
    /非法换行/,
  );

  // 远端清单存在 Windows 大小写冲突路径时必须拦截
  assert.throws(
    () =>
      computeManifestDiff(
        null,
        makeManifest('0.3.1', '45.3.2', { 'assets/Foo.png': 'a', 'assets/foo.png': 'b' }).obj,
      ),
    /大小写冲突/,
  );

  // 2) 纯 Node ZIP 解包校验（中文路径、CRC32 篡改拒绝、路径穿越拒绝、ZIP 炸弹体积上限拒绝、大小写重名拒绝）
  const zipTmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-zip-test-'));
  try {
    const zipPath = path.join(zipTmpDir, 'patch.zip');
    writeZipFile(zipPath, [
      { zipPath: 'resources/app/main.js', data: Buffer.from('console.log("ok");\n') },
      { zipPath: 'resources/assets/equipment-icons/M3茧甲.png', data: Buffer.from('PNG_DATA_12345') },
    ]);
    const zipBuf = fs.readFileSync(zipPath);
    const extracted = extractZipEntries(zipBuf);
    assert.equal(extracted.get('resources/app/main.js').toString('utf8'), 'console.log("ok");\n');
    assert.equal(extracted.get('resources/assets/equipment-icons/M3茧甲.png').toString('utf8'), 'PNG_DATA_12345');

    // CI 必须用正式清单识别仅换行符变化的文件，即使手选基线与目标一致。
    const asset = 'assets/index.json';
    const sim = 'vendor/stronghold-sim/a.js';
    const minimum = makeManifest('0.3.0', '45.3.2', { [asset]: '{}\r\n', [sim]: 'old' });
    const target = makeManifest('0.3.2', '45.3.2', { [asset]: '{}\n', [sim]: 'new' });
    const extra = makeManifest('0.3.1', '45.3.2', { [asset]: '{}\n', [sim]: 'new' });
    const checkPath = path.join(zipTmpDir, 'verify.zip');
    const checkEntries = [
      { zipPath: 'resources/app-manifest.json', data: target.buf },
      { zipPath: 'resources/' + sim, data: Buffer.from('new') },
    ];
    const check = () => verifyPatch(fs.readFileSync(checkPath), target.buf, [minimum.obj, extra.obj]);
    writeZipFile(checkPath, checkEntries);
    assert.throws(check, /缺少 assets\/index.json/);
    writeZipFile(checkPath, [...checkEntries, { zipPath: 'resources/' + asset, data: Buffer.from('{}\r\n') }]);
    assert.throws(check, /内容不匹配/);
    assert.throws(() => verifyPatch(zipBuf, target.buf, [minimum.obj]), /清单与发布清单不一致/);

    const resourcesDir = path.join(zipTmpDir, 'resources');
    const minimumManifest = path.join(zipTmpDir, 'minimum.json');
    const baseManifest = path.join(zipTmpDir, 'extra.json');
    fs.writeFileSync(minimumManifest, minimum.buf);
    fs.writeFileSync(baseManifest, extra.buf);
    for (const [rel, text] of [[asset, '{}\n'], [sim, 'new']]) {
      fs.mkdirSync(path.dirname(path.join(resourcesDir, rel)), { recursive: true });
      fs.writeFileSync(path.join(resourcesDir, rel), text);
    }
    target.obj.layers = {
      core: { fileCount: 0, totalBytes: 0 },
      sim: { fileCount: 1, totalBytes: 3 },
      assets: { fileCount: 1, totalBytes: 3 },
    };
    target.buf = Buffer.from(JSON.stringify(target.obj));
    fs.writeFileSync(path.join(resourcesDir, 'app-manifest.json'), target.buf);
    buildPatch({ resourcesDir, minimumManifest, baseManifest, out: checkPath });
    assert.equal(check(), 2);

    // 篡改实际内容字节（本地头 30 字节 + 文件名 21 字节之后）
    const badZip = Buffer.from(zipBuf);
    const dataOffset = 30 + Buffer.byteLength('resources/app/main.js', 'utf8');
    badZip[dataOffset + 2] ^= 0xff;
    assert.throws(() => extractZipEntries(badZip));

    // ZIP 炸弹体积上限拦截
    const bombZipPath = path.join(zipTmpDir, 'bomb.zip');
    writeZipFile(bombZipPath, [{ zipPath: 'resources/big.txt', data: Buffer.alloc(4096, 0x41) }]);
    assert.throws(() => extractZipEntries(fs.readFileSync(bombZipPath), { maxEntryBytes: 1024 }), /单文件解压体积超限/);

    // 0 字节 DEFLATE 条目（method=8, uncompSize=0）应正常解包，不触发 maxOutputLength=0 RangeError
    const emptyDeflated = (await import('node:zlib')).deflateRawSync(Buffer.alloc(0));
    const emptyName = Buffer.from('resources/empty.txt', 'utf8');
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0x0800, 6);
    lh.writeUInt16LE(8, 8);
    lh.writeUInt32LE(emptyDeflated.length, 18);
    lh.writeUInt32LE(0, 22);
    lh.writeUInt16LE(emptyName.length, 26);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(0x0014, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0x0800, 8);
    ch.writeUInt16LE(8, 10);
    ch.writeUInt32LE(emptyDeflated.length, 20);
    ch.writeUInt32LE(0, 24);
    ch.writeUInt16LE(emptyName.length, 28);
    const eocd = Buffer.alloc(22);
    eocd.writeUInt32LE(0x06054b50, 0);
    eocd.writeUInt16LE(1, 8);
    eocd.writeUInt16LE(1, 10);
    eocd.writeUInt32LE(ch.length + emptyName.length, 12);
    eocd.writeUInt32LE(lh.length + emptyName.length + emptyDeflated.length, 16);
    const zeroDeflateZip = Buffer.concat([lh, emptyName, emptyDeflated, ch, emptyName, eocd]);
    assert.equal(extractZipEntries(zeroDeflateZip).get('resources/empty.txt').length, 0);

    // 大小写冲突重名条目拦截
    const dupZipPath = path.join(zipTmpDir, 'dup.zip');
    writeZipFile(dupZipPath, [
      { zipPath: 'resources/Foo.txt', data: Buffer.from('1') },
      { zipPath: 'resources/foo.txt', data: Buffer.from('2') },
    ]);
    assert.throws(() => extractZipEntries(fs.readFileSync(dupZipPath)), /重复或大小写冲突/);

    // 非法穿越条目拦截
    const evilZipPath = path.join(zipTmpDir, 'evil.zip');
    writeZipFile(evilZipPath, [{ zipPath: '../outside.txt', data: Buffer.from('pwn') }]);
    assert.throws(() => extractZipEntries(fs.readFileSync(evilZipPath)), /非法路径/);
  } finally {
    fs.rmSync(zipTmpDir, { recursive: true, force: true });
  }

  // 3) 多源容错、缺失 manifestSha256、并发/取消、监听防打断与混合 patchZip 回填测试
  const workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-updater-svc-'));
  const blobs = new Map();
  const putBlob = (content) => {
    const buf = Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8');
    const h = sha256(buf);
    blobs.set(h, buf);
    return buf;
  };

  let cosMode = '403';
  let r2BlobGate = null; // 可选确定性闸门（供 cancelDownload 无竞态测试）
  let r2FailHash = '';
  let currentLatest = null;
  let currentRemoteManifestBuf = null;
  let currentPatchZipBuf = null;

  const cosServer = await startMockServer((req, res) => {
    if (cosMode === '403') {
      res.writeHead(403);
      res.end('AccessDenied');
      return;
    }
    if (req.url === '/stable/v0.3.1/app-manifest.json') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(currentRemoteManifestBuf);
      return;
    }
    if (req.url?.startsWith('/stable/files/')) {
      const hash = req.url.slice('/stable/files/'.length);
      const buf = blobs.get(hash);
      if (!buf) {
        res.writeHead(404);
        res.end();
        return;
      }
      res.writeHead(200);
      res.end(cosMode === 'tamper' ? Buffer.from('CORRUPTED_MIRROR_DATA') : buf);
      return;
    }
    res.writeHead(404);
    res.end();
  });

  const r2Server = await startMockServer(async (req, res) => {
    if (req.url === '/stable/latest.json') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(currentLatest));
      return;
    }
    if (req.url?.endsWith('/app-manifest.json')) {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(currentRemoteManifestBuf);
      return;
    }
    if (req.url?.endsWith('-patch-win-x64.zip') && currentPatchZipBuf) {
      res.writeHead(200, { 'content-type': 'application/zip' });
      res.end(currentPatchZipBuf);
      return;
    }
    if (req.url?.startsWith('/stable/files/')) {
      const hash = req.url.slice('/stable/files/'.length);
      if (r2BlobGate) {
        r2BlobGate.onHit?.();
        await r2BlobGate.wait;
      }
      if (r2FailHash && hash === r2FailHash) {
        res.writeHead(500);
        res.end('boom');
        return;
      }
      const buf = blobs.get(hash);
      if (!buf) {
        res.writeHead(404);
        res.end();
        return;
      }
      res.writeHead(200);
      res.end(buf);
      return;
    }
    res.writeHead(404);
    res.end();
  });

  try {
    const resDir = path.join(workDir, 'install', 'resources');
    const updatesDir = path.join(workDir, 'userData', 'updates');
    fs.mkdirSync(path.join(resDir, 'app'), { recursive: true });
    fs.mkdirSync(path.join(resDir, 'bin'), { recursive: true });

    const localFiles = {
      'app/main.js': 'main-0.3.0',
      'app/old.js': 'obsolete-file',
      'assets/keep.txt': 'unchanged',
    };
    for (const [rel, txt] of Object.entries(localFiles)) {
      const p = path.join(resDir, rel);
      fs.mkdirSync(path.dirname(p), { recursive: true });
      fs.writeFileSync(p, txt, 'utf8');
    }
    const localM = makeManifest('0.3.0', '45.3.2', localFiles);
    const manifestFile = path.join(resDir, 'app-manifest.json');
    fs.writeFileSync(manifestFile, localM.buf);

    const remoteFiles = {
      'app/main.js': 'main-0.3.1',
      'assets/keep.txt': 'unchanged',
      'assets/图标 汉字.txt': 'new-unicode-asset',
    };
    for (const txt of Object.values(remoteFiles)) putBlob(txt);
    const remoteM = makeManifest('0.3.1', '45.3.2', remoteFiles);
    currentRemoteManifestBuf = remoteM.buf;

    const makeFeed = (overrides = {}) => ({
      schemaVersion: 1,
      channel: 'stable',
      version: '0.3.1',
      electronVersion: '45.3.2',
      arch: 'x64',
      releaseNotes: ['修复若干问题'],
      releaseNotesMarkdown: '### 本次更新\n\n- **修复**若干问题',
      sources: [
        {
          id: 'cos',
          label: '腾讯云 COS（国内高速）',
          manifestUrl: `${cosServer.baseUrl}/stable/v0.3.1/app-manifest.json`,
          filesBaseUrl: `${cosServer.baseUrl}/stable/files`,
          patchZipUrl: `${cosServer.baseUrl}/stable/v0.3.1/arknights-live-0.3.1-patch-win-x64.zip`,
        },
        {
          id: 'r2',
          label: 'Cloudflare R2（备用源）',
          manifestUrl: `${r2Server.baseUrl}/stable/v0.3.1/app-manifest.json`,
          filesBaseUrl: `${r2Server.baseUrl}/stable/files`,
          patchZipUrl: `${r2Server.baseUrl}/stable/v0.3.1/arknights-live-0.3.1-patch-win-x64.zip`,
        },
      ],
      manifestSha256: remoteM.sha256,
      portableZip: {
        url: 'https://pan.quark.cn/s/demo',
        fallbackUrl: 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1',
      },
      minAutoUpdateVersion: '0.3.0',
      ...overrides,
    });

    let liveActive = true;
    let quitCalled = false;
    let spawnedCalls = [];

    const stubUpdaterExe = path.join(workDir, 'ak-updater-stub.exe');
    fs.writeFileSync(stubUpdaterExe, 'stub-updater', 'utf8');
    const createSvc = (extra = {}) =>
      new UpdaterService({
        currentVersion: '0.3.0',
        electronVersion: '45.3.2',
        isPackaged: true,
        resourcesDir: resDir,
        manifestFile,
        updatesDir,
        updaterExe: fs.existsSync(path.join(PROJECT_ROOT, 'bin', 'ak-updater.exe'))
          ? path.join(PROJECT_ROOT, 'bin', 'ak-updater.exe')
          : stubUpdaterExe,
        restartExe: path.join(workDir, 'install', 'arknights-live.exe'),
        latestUrls: [`${r2Server.baseUrl}/stable/latest.json`],
        isLiveActive: () => liveActive,
        quitApp: () => {
          quitCalled = true;
        },
        spawnFn: (...args) => {
          spawnedCalls.push(args);
          return { pid: 99999, once() {}, unref() {} };
        },
        ...extra,
      });

    // 3a) up-to-date + latestUrls 备入口自动回退
    currentLatest = makeFeed({ version: '0.3.0' });
    const sUpToDate = await createSvc({
      latestUrls: [`${cosServer.baseUrl}/broken/latest.json`, `${r2Server.baseUrl}/stable/latest.json`],
    }).checkForUpdates();
    assert.equal(sUpToDate.status, 'up-to-date');
    assert.equal(sUpToDate.releaseNotesMarkdown, '### 本次更新\n\n- **修复**若干问题');

    // 3b) 缺失/非法 manifestSha256 或含路径穿越的 feed.version 必须被直接拦截
    currentLatest = makeFeed({ manifestSha256: '' });
    const sBadSha = await createSvc().checkForUpdates();
    assert.equal(sBadSha.status, 'error');
    assert.match(sBadSha.error, /manifestSha256/);

    currentLatest = makeFeed({ version: '9.9.9/../../../records' });
    const sBadVer = await createSvc().checkForUpdates();
    assert.equal(sBadVer.status, 'error');
    assert.match(sBadVer.error, /版本号非法/);

    // 3c) Electron 底座升级 / 低于最低基线 -> full-required（同时校验非法 portableZip 协议会被剔除）
    currentLatest = makeFeed({
      electronVersion: '46.0.0',
      portableZip: { url: 'file:///C:/evil.exe', fallbackUrl: 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1' },
    });
    const sFullBadUrl = await createSvc().checkForUpdates();
    assert.equal(sFullBadUrl.status, 'full-required');
    assert.equal(sFullBadUrl.portableZip, undefined, '非法 file:// 链接不得暴露给前端');

    currentLatest = makeFeed({ electronVersion: '46.0.0' });
    const sFullElec = await createSvc().checkForUpdates();
    assert.equal(sFullElec.status, 'full-required');
    assert.equal(sFullElec.portableZip.url, 'https://pan.quark.cn/s/demo');

    currentLatest = makeFeed({ minAutoUpdateVersion: '0.3.0' });
    const sFullMin = await createSvc({ currentVersion: '0.2.8' }).checkForUpdates();
    assert.equal(sFullMin.status, 'full-required');

    // 3d) COS 403 -> 自动回退 R2；并发 checkForUpdates / downloadUpdate 合并无踩踏
    cosMode = '403';
    currentLatest = makeFeed();
    const svcFailover = createSvc();
    const [chk1, chk2] = await Promise.all([svcFailover.checkForUpdates(), svcFailover.checkForUpdates()]);
    assert.equal(chk1.status, 'available');
    assert.equal(chk2.status, 'available');
    assert.equal(chk1.activeSourceId, 'r2');

    // cancelDownload（确定性闸门触发，无定时竞态）应干净回到 available（不进 error 态）
    let releaseGate;
    let hitResolve;
    const hitPromise = new Promise((r) => {
      hitResolve = r;
    });
    r2BlobGate = {
      onHit: () => hitResolve(),
      wait: new Promise((r) => {
        releaseGate = r;
      }),
    };
    const cancelProm = svcFailover.downloadUpdate();
    await hitPromise;
    svcFailover.cancelDownload();
    releaseGate();
    const cancelledState = await cancelProm;
    r2BlobGate = null;
    assert.equal(cancelledState.status, 'available', '主动取消下载后应回到 available 态');
    assert.equal(cancelledState.error, undefined);

    // 并发多 worker 下载中 1 个文件失败时，必须立即中止并等所有 worker 收尾再清理 stagingRoot，不留残余目录
    r2FailHash = sha256(Buffer.from('main-0.3.1', 'utf8'));
    const failedDl = await svcFailover.downloadUpdate();
    assert.equal(failedDl.status, 'error');
    assert.equal(fs.existsSync(path.join(updatesDir, 'staging', 'v0.3.1')), false, '失败后不应有泄漏 worker 重建 staging 目录');
    r2FailHash = '';

    // 跨版本二次检查变为 full-required 后，再调 downloadUpdate 不得复用旧版缓存绕过 Electron 门禁
    const svcCross = createSvc();
    await svcCross.checkForUpdates(); // v0.3.1 available
    currentLatest = makeFeed({ version: '0.4.0', electronVersion: '46.0.0' });
    const chkFullAgain = await svcCross.checkForUpdates();
    assert.equal(chkFullAgain.status, 'full-required');
    const dlBlockedByFull = await svcCross.downloadUpdate();
    assert.equal(dlBlockedByFull.status, 'full-required', '跨版本二次检查后绝不可复用旧缓存绕过 full-required');
    currentLatest = makeFeed();

    // 暂存根目录准备阶段抛错（如 staging 被同名文件占坑）必须被捕获进入 error 态，不得产生未处理 rejection
    const stagingPath = path.join(updatesDir, 'staging');
    fs.rmSync(stagingPath, { recursive: true, force: true });
    fs.mkdirSync(updatesDir, { recursive: true });
    fs.writeFileSync(stagingPath, 'blocking-file', 'utf8');
    const blockedDl = await svcFailover.downloadUpdate();
    assert.equal(blockedDl.status, 'error', '暂存目录创建失败应优雅进入 error 态而非未捕获异常');
    assert.ok(blockedDl.error && blockedDl.error.length > 0);
    fs.unlinkSync(stagingPath);

    // 并发 downloadUpdate 复用同一任务
    const [dl1, dl2] = await Promise.all([svcFailover.downloadUpdate(), svcFailover.downloadUpdate()]);
    assert.equal(dl1.status, 'ready');
    assert.equal(dl2.status, 'ready');
    assert.equal(dl1.percent, 100);
    const planText = fs.readFileSync(dl1.stagedPlanPath, 'utf8');
    assert.ok(planText.indexOf('REMOVE=app/old.js') < planText.indexOf('APPLY=app/main.js'), 'REMOVE 必须在 APPLY 之前');
    assert.ok(planText.trim().endsWith('APPLY=app-manifest.json'), 'app-manifest.json 必须在最后');

    // 3e) 监听对局中拒绝重启 + clearDeferredReason 清理提示 + spawn 异常时不退出应用
    liveActive = true;
    const deferred = svcFailover.applyAndRestart();
    assert.equal(deferred.ok, false);
    assert.equal(deferred.deferred, true);
    assert.ok(svcFailover.getState().deferredReason);
    assert.equal(quitCalled, false);
    svcFailover.clearDeferredReason();
    assert.equal(svcFailover.getState().deferredReason, undefined, 'clearDeferredReason 应清理过期延迟提示');

    // spawn 抛出异常时不得调用 quitApp
    liveActive = false;
    const svcBadSpawn = createSvc({
      spawnFn: () => {
        throw new Error('EACCES mock');
      },
    });
    await svcBadSpawn.checkForUpdates();
    await svcBadSpawn.downloadUpdate();
    const failedApply = svcBadSpawn.applyAndRestart();
    assert.equal(failedApply.ok, false);
    assert.equal(quitCalled, false);

    // 正常放行：使用唯一 runner 名并退出应用
    const applied = svcFailover.applyAndRestart();
    assert.equal(applied.ok, true);
    assert.equal(quitCalled, true);
    assert.equal(spawnedCalls.length, 1);
    assert.match(path.basename(applied.runnerExe), /^ak-updater-runner-\d+-\d+\.exe$/);
    assert.ok(fs.existsSync(applied.runnerExe));

    // 3f) COS SHA-256 投毒 -> 自动回退 R2
    cosMode = 'tamper';
    const svcTamper = createSvc();
    await svcTamper.checkForUpdates();
    const dlTamper = await svcTamper.downloadUpdate();
    assert.equal(dlTamper.status, 'ready');
    assert.equal(dlTamper.activeSourceId, 'r2');
    assert.equal(fs.readFileSync(path.join(updatesDir, 'staging', 'v0.3.1', 'resources', 'app', 'main.js'), 'utf8'), 'main-0.3.1');

    // 3g) 混合 patchZip + 缺失块回填（40 个变更文件，patchZip 含 39 个，第 40 个回填）
    const manyFiles = { 'assets/keep.txt': 'unchanged' };
    const zipEntries = [];
    for (let i = 0; i < 40; i++) {
      const rel = `sim/mod-${String(i).padStart(2, '0')}.js`;
      const content = `// module ${i}\n` + 'export const pad = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";\n'.repeat(25);
      manyFiles[rel] = content;
      const buf = putBlob(content);
      if (i < 39) zipEntries.push({ zipPath: `resources/${rel}`, data: buf });
    }
    const bigM = makeManifest('0.3.2', '45.3.2', manyFiles);
    currentRemoteManifestBuf = bigM.buf;
    const tmpPatchZip = path.join(workDir, 'big-patch.zip');
    writeZipFile(tmpPatchZip, zipEntries);
    currentPatchZipBuf = fs.readFileSync(tmpPatchZip);
    cosMode = '403';
    currentLatest = makeFeed({
      version: '0.3.2',
      manifestSha256: bigM.sha256,
      sources: [
        {
          id: 'r2',
          label: 'Cloudflare R2（备用源）',
          manifestUrl: `${r2Server.baseUrl}/stable/v0.3.2/app-manifest.json`,
          filesBaseUrl: `${r2Server.baseUrl}/stable/files`,
          patchZipUrl: `${r2Server.baseUrl}/stable/v0.3.2/arknights-live-0.3.2-patch-win-x64.zip`,
        },
      ],
      patchZip: {
        url: `${r2Server.baseUrl}/stable/v0.3.2/arknights-live-0.3.2-patch-win-x64.zip`,
        size: currentPatchZipBuf.length,
        sha256: sha256(currentPatchZipBuf),
      },
    });
    const svcHybrid = createSvc();
    const chkHybrid = await svcHybrid.checkForUpdates();
    assert.equal(chkHybrid.downloadMode, 'patch-zip');
    const dlHybrid = await svcHybrid.downloadUpdate();
    assert.equal(dlHybrid.status, 'ready');
    assert.ok(fs.readFileSync(path.join(updatesDir, 'staging', 'v0.3.2', 'resources', 'sim', 'mod-39.js'), 'utf8').includes('// module 39'));

    // 跨版本确认后复用压缩补丁；同版即使达到补丁阈值也只补损坏项。
    const repairUpgrade = createSvc();
    const offer = await repairUpgrade.repairInstallation();
    assert.equal(offer.status, 'available');
    assert.equal(offer.downloadMode, 'patch-zip');
    assert.equal((await repairUpgrade.downloadUpdate()).status, 'ready');
    const sameVersion = await createSvc({ currentVersion: '0.3.2' }).repairInstallation();
    assert.equal(sameVersion.status, 'ready');
    assert.equal(sameVersion.downloadMode, 'files');
    assert.equal(sameVersion.filesDone, 40);
  } finally {
    await cosServer.close();
    await r2Server.close();
    fs.rmSync(workDir, { recursive: true, force: true });
  }

  // 4) 真实 bin/ak-updater.exe 测试（仅 Windows）
  if (process.platform === 'win32') {
    const updaterBin = path.join(PROJECT_ROOT, 'bin', 'ak-updater.exe');
    assert.ok(fs.existsSync(updaterBin), `缺少编译后的 ${updaterBin}`);
    const verRun = spawnSync(updaterBin, ['--version'], { encoding: 'utf8', windowsHide: true });
    assert.equal(verRun.status, 0);
    assert.match(verRun.stdout, /^ak-updater \d+\.\d+\.\d+/);

    const realTmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-real-upd-'));
    try {
      const runnerExe = path.join(realTmp, 'ak-updater-runner.exe');
      fs.copyFileSync(updaterBin, runnerExe);

      // 4a) 中文+空格路径全量替换 + 等待父进程退出 + 仅改大小写重命名 + 自更新 + 重启 + 目录联接防穿透
      const installRoot = path.join(realTmp, '测试目录 更新 1');
      const resourcesDir = path.join(installRoot, 'resources');
      const stageDir = path.join(realTmp, '暂存区', 'v0.3.1', 'resources');
      const backupDir = path.join(realTmp, '备份区', 'v0.3.1');
      const planFile = path.join(realTmp, '暂存区', 'v0.3.1', 'plan.txt');
      const statusFile = path.join(realTmp, '暂存区', 'v0.3.1', 'result.txt');
      const logFile = path.join(realTmp, 'updater.log');
      const restartMarker = path.join(realTmp, 'restarted.txt');

      // 在旧 backupDir 中放置一个指向外部敏感目录的 NTFS Junction，验证清理 backupDir 时不会删外部目录内容
      const outsideSecretDir = path.join(realTmp, 'outside-secret');
      fs.mkdirSync(outsideSecretDir, { recursive: true });
      fs.writeFileSync(path.join(outsideSecretDir, 'precious.txt'), 'DO_NOT_DELETE', 'utf8');
      fs.mkdirSync(backupDir, { recursive: true });
      fs.symlinkSync(outsideSecretDir, path.join(backupDir, 'evil-junction'), 'junction');

      fs.mkdirSync(path.join(resourcesDir, 'app'), { recursive: true });
      fs.mkdirSync(path.join(resourcesDir, 'assets'), { recursive: true });
      fs.mkdirSync(path.join(resourcesDir, 'bin'), { recursive: true });
      fs.writeFileSync(path.join(resourcesDir, 'app', 'main.js'), 'OLD_MAIN', 'utf8');
      fs.writeFileSync(path.join(resourcesDir, 'app', 'obsolete.js'), 'DELETE_ME', 'utf8');
      fs.writeFileSync(path.join(resourcesDir, 'assets', 'CaseFile.txt'), 'OLD_CASE', 'utf8');
      fs.copyFileSync(updaterBin, path.join(resourcesDir, 'bin', 'ak-updater.exe'));

      fs.mkdirSync(path.join(stageDir, 'app'), { recursive: true });
      fs.mkdirSync(path.join(stageDir, 'assets', '装备'), { recursive: true });
      fs.mkdirSync(path.join(stageDir, 'bin'), { recursive: true });
      fs.writeFileSync(path.join(stageDir, 'app', 'main.js'), 'NEW_MAIN_031', 'utf8');
      fs.writeFileSync(path.join(stageDir, 'assets', 'casefile.txt'), 'NEW_LOWER_CASE', 'utf8');
      fs.writeFileSync(path.join(stageDir, 'assets', '装备', 'M3茧甲.png'), 'NEW_ICON', 'utf8');
      fs.writeFileSync(path.join(stageDir, 'app-manifest.json'), '{"appVersion":"0.3.1"}\n', 'utf8');
      fs.writeFileSync(path.join(stageDir, 'bin', 'ak-updater.exe'), Buffer.concat([fs.readFileSync(updaterBin), Buffer.from('V2')]));

      const dummyParent = spawn(process.execPath, ['-e', 'setTimeout(() => process.exit(0), 400);'], { windowsHide: true });
      const restartScriptFile = path.join(realTmp, 'restart-check.js');
      fs.writeFileSync(
        restartScriptFile,
        `require('node:fs').writeFileSync(${JSON.stringify(restartMarker)}, process.argv.slice(2).join('|'), 'utf8');\n`,
        'utf8',
      );
      fs.writeFileSync(
        planFile,
        formatUpdatePlan({
          pid: dummyParent.pid,
          resourcesDir,
          stageDir,
          backupDir,
          restartExe: process.execPath,
          restartArgs: [restartScriptFile, '--updated-from=0.3.0'],
          logFile,
          statusFile,
          applyFiles: ['app/main.js', 'assets/casefile.txt', 'assets/装备/M3茧甲.png', 'bin/ak-updater.exe', 'app-manifest.json'],
          removeFiles: ['app/obsolete.js', 'assets/CaseFile.txt'],
        }),
        'utf8',
      );

      const applyRun = spawnSync(runnerExe, ['--plan', planFile], { encoding: 'utf8', windowsHide: true });
      assert.equal(applyRun.status, 0, `ak-updater.exe 失败: ${applyRun.stderr}\n${fs.existsSync(logFile) ? fs.readFileSync(logFile, 'utf8') : ''}`);
      assert.equal(fs.readFileSync(path.join(resourcesDir, 'app', 'main.js'), 'utf8'), 'NEW_MAIN_031');
      assert.equal(fs.readFileSync(path.join(resourcesDir, 'assets', 'casefile.txt'), 'utf8'), 'NEW_LOWER_CASE');
      assert.ok(fs.readdirSync(path.join(resourcesDir, 'assets')).includes('casefile.txt'), 'Windows 仅改大小写重命名后应保留新文件名');
      assert.equal(fs.readFileSync(path.join(resourcesDir, 'assets', '装备', 'M3茧甲.png'), 'utf8'), 'NEW_ICON');
      assert.equal(fs.existsSync(path.join(resourcesDir, 'app', 'obsolete.js')), false);
      assert.equal(fs.readFileSync(path.join(resourcesDir, 'app-manifest.json'), 'utf8'), '{"appVersion":"0.3.1"}\n');
      assert.equal(fs.readFileSync(path.join(resourcesDir, 'bin', 'ak-updater.exe')).subarray(-2).toString('utf8'), 'V2');
      assert.equal(fs.readFileSync(path.join(outsideSecretDir, 'precious.txt'), 'utf8'), 'DO_NOT_DELETE', 'NTFS Junction 外部目录文件绝不可被误删');
      assert.equal(fs.existsSync(backupDir), false);
      assert.equal(fs.existsSync(stageDir), false);
      assert.match(fs.readFileSync(statusFile, 'utf8'), /status=ok/);

      for (let i = 0; i < 100 && !fs.existsSync(restartMarker); i++) await sleep(100);
      assert.ok(fs.existsSync(restartMarker), '应成功拉起 RESTART_EXE');
      assert.equal(fs.readFileSync(restartMarker, 'utf8'), '--updated-from=0.3.0');

      // 4b) 独占锁（stdin 确定性控制）触发 REMOVE + APPLY 完整逆序回滚，解锁后用同一 STAGE_DIR 直接重试成功！
      const rbResources = path.join(realTmp, '回滚目录', 'resources');
      const rbStage = path.join(realTmp, '回滚暂存', 'resources');
      const rbBackup = path.join(realTmp, '回滚备份');
      const rbPlan = path.join(realTmp, '回滚暂存', 'plan.txt');
      const rbStatus = path.join(realTmp, '回滚暂存', 'result.txt');
      const rbLog = path.join(realTmp, 'rollback.log');

      fs.mkdirSync(path.join(rbResources, 'app'), { recursive: true });
      fs.writeFileSync(path.join(rbResources, 'app', 'a.js'), 'ORIG_A', 'utf8');
      fs.writeFileSync(path.join(rbResources, 'app', 'locked.js'), 'ORIG_LOCKED', 'utf8');
      fs.writeFileSync(path.join(rbResources, 'app', 'removed-before-fail.js'), 'ORIG_REMOVED', 'utf8');

      fs.mkdirSync(path.join(rbStage, 'app'), { recursive: true });
      fs.writeFileSync(path.join(rbStage, 'app', 'a.js'), 'NEW_A', 'utf8');
      fs.writeFileSync(path.join(rbStage, 'app', 'new-added.js'), 'NEW_ADDED', 'utf8');
      fs.writeFileSync(path.join(rbStage, 'app', 'locked.js'), 'NEW_LOCKED', 'utf8');

      fs.writeFileSync(
        rbPlan,
        formatUpdatePlan({
          pid: 0,
          resourcesDir: rbResources,
          stageDir: rbStage,
          backupDir: rbBackup,
          logFile: rbLog,
          statusFile: rbStatus,
          retryAttempts: 2,
          retryDelayMs: 50,
          restartOnFail: false,
          applyFiles: ['app/a.js', 'app/new-added.js', 'app/locked.js'],
          removeFiles: ['app/removed-before-fail.js'],
        }),
        'utf8',
      );

      // 使用 [Console]::In.ReadLine() 确定性持锁，收到 stdin EOF 立刻解锁，避免慢机定时竞态
      const lockPath = path.join(rbResources, 'app', 'locked.js');
      const lockReady = path.join(realTmp, 'lock-ready.txt');
      const lockPs = spawn(
        'powershell.exe',
        [
          '-NoProfile',
          '-Command',
          `$s = [System.IO.File]::Open('${lockPath.replace(/'/g, "''")}', [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None); Set-Content -Path '${lockReady.replace(/'/g, "''")}' -Value 'locked'; [void][Console]::In.ReadLine(); $s.Close()`,
        ],
        { windowsHide: true, stdio: ['pipe', 'ignore', 'ignore'] },
      );
      const lockExit = new Promise((resolve) => lockPs.once('close', resolve));
      try {
        for (let i = 0; i < 150 && !fs.existsSync(lockReady); i++) await sleep(100);
        assert.ok(fs.existsSync(lockReady), '文件独占锁辅助进程未就绪');
        const rbRun = spawnSync(runnerExe, ['--plan', rbPlan], { encoding: 'utf8', windowsHide: true });
        assert.notEqual(rbRun.status, 0, '遇锁文件时 ak-updater.exe 应失败并返回非 0');
      } finally {
        try {
          lockPs.stdin.end('\n');
        } catch {
          try {
            lockPs.kill();
          } catch {
            /* ignore */
          }
        }
        await lockExit;
      }

      // 校验 REMOVE 与 APPLY 全部完整逆序回滚，且 STAGE_DIR 仍然完好
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'a.js'), 'utf8'), 'ORIG_A', '已覆盖的 a.js 必须恢复');
      assert.equal(fs.existsSync(path.join(rbResources, 'app', 'new-added.js')), false, '新增文件必须回滚删除');
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'removed-before-fail.js'), 'utf8'), 'ORIG_REMOVED', '先期 REMOVE 的文件必须完整恢复');
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'locked.js'), 'utf8'), 'ORIG_LOCKED');
      assert.match(fs.readFileSync(rbStatus, 'utf8'), /status=rolled-back/);

      // 解锁后无需重新下载，直接用同一 plan.txt 重试应一次性成功！
      const retryRun = spawnSync(runnerExe, ['--plan', rbPlan], { encoding: 'utf8', windowsHide: true });
      assert.equal(retryRun.status, 0, `回滚后直接重试应成功: ${retryRun.stderr}`);
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'a.js'), 'utf8'), 'NEW_A');
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'new-added.js'), 'utf8'), 'NEW_ADDED');
      assert.equal(fs.readFileSync(path.join(rbResources, 'app', 'locked.js'), 'utf8'), 'NEW_LOCKED');
      assert.equal(fs.existsSync(path.join(rbResources, 'app', 'removed-before-fail.js')), false);
      assert.match(fs.readFileSync(rbStatus, 'utf8'), /status=ok/);

      // 4c) 路径穿越、盘符根目录 BACKUP_DIR、重叠目录、\\?\ 设备命名空间与未知键必须直接被拦截（exit 2）
      const badCases = [
        `VERSION=1\nPID=0\nRESOURCES_DIR=${rbResources}\nSTAGE_DIR=${rbStage}\nBACKUP_DIR=${rbBackup}\nAPPLY=../escape.txt\n`,
        `VERSION=1\nPID=0\nRESOURCES_DIR=${rbResources}\nSTAGE_DIR=${rbStage}\nBACKUP_DIR=C:\\\nAPPLY=app/a.js\n`,
        `VERSION=1\nPID=0\nRESOURCES_DIR=${rbResources}\nSTAGE_DIR=${rbStage}\nBACKUP_DIR=${rbResources}\nAPPLY=app/a.js\n`,
        `VERSION=1\nPID=0\nRESOURCES_DIR=${rbResources}\nSTAGE_DIR=${rbStage}\nBACKUP_DIR=\\\\?\\${rbResources}\nAPPLY=app/a.js\n`,
        `VERSION=1\nPID=0\nRESOURCES_DIR=${rbResources}\nSTAGE_DIR=${rbStage}\nBACKUP_DIR=${rbBackup}\nUNKNOWN_KEY=1\nAPPLY=app/a.js\n`,
      ];
      for (let i = 0; i < badCases.length; i++) {
        const badPlan = path.join(realTmp, `bad-plan-${i}.txt`);
        fs.writeFileSync(badPlan, badCases[i], 'utf8');
        const badRun = spawnSync(runnerExe, ['--plan', badPlan], { encoding: 'utf8', windowsHide: true });
        assert.equal(badRun.status, 2, `非法计划 #${i} 应返回 exit 2`);
      }
      assert.equal(fs.existsSync(path.join(realTmp, '回滚目录', 'escape.txt')), false);
    } finally {
      await sleep(150);
      try {
        fs.rmSync(realTmp, { recursive: true, force: true });
      } catch {
        /* ignore */
      }
    }
  }

  console.log('PASS updater: all security, concurrency, ZIP-bomb, failover, case-rename, junction-guard, rollback & retry checks');
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
