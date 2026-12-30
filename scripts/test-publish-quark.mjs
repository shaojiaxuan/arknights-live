/**
 * 夸克网盘自动推送脚本（scripts/publish-quark.mjs）全链路 mock 自动化测试。
 *
 * 覆盖：
 *  1. 零依赖 QR Code 编码器（Version 1..15 矩阵、定位符、终端半块字符与 SVG 渲染）
 *  2. --login 一键扫码登录全链路（getToken -> 50004001/50004003/2000000 轮询 -> account/info 换票 -> /config 补 __puus -> 自动写入 .env.release）
 *  3. --check-auth 触发服务端 __puus 轮换并自动回写持久化到 .env.release（保留其他配置项）
 *  4. 正常五段式分片直传 OSS（含多片分块、auth_meta 校验、CompleteMultipartUpload XML + MD5 + callback、/file/upload/finish、回查体积）
 *  5. /file/update/hash 秒传短路（跳过 OSS 分片 PUT）
 *  6. 自动创建多级目录（/Arknights-Live/v0.2.8）、同名旧文件覆盖 vs --skip-existing 跳过
 *  7. 可选 --create-share 异步 task 轮询 + /share/password 返回链接
 *  8. Cookie 过期（401）给出清晰中文排查提示，且 --dry 无需凭据安全预览
 */

import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { encodeQr, renderQrSvg, renderQrTerminal } from './lib/qrcode.mjs';
import {
  buildCompleteMultipartXml,
  buildOssObjectUrl,
  buildQuarkGuideFile,
  buildQuarkScanUrl,
  buildQuarkVersionGuideFile,
  formatFriendlyQuarkFileName,
  mergeCookieHeader,
  parseEnvFile,
  publishToQuark,
  QUARK_GUIDE_FILE_RE,
  QUARK_VERSION_GUIDE_FILE_RE,
  upsertEnvFileKey,
} from './publish-quark.mjs';

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

async function startMockQuarkServer() {
  let seq = 100;
  const nextId = (prefix) => `${prefix}_${++seq}`;
  const nodes = new Map([['0', { fid: '0', name: '', parentFid: null, isDir: true, size: 0 }]]);
  const rapidHashes = new Set();
  const uploads = new Map();
  const shares = new Map();
  let puusVersion = 0;
  let failAuth = false;
  let qrPollCount = 0;
  const seenAuthMetas = [];
  const seenCookies = [];

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    const bodyBuf = await readBody(req);

    // ── CAS 扫码登录模拟端点 ──
    if (url.pathname === '/cas/ajax/getTokenForQrcodeLogin' && req.method === 'GET') {
      qrPollCount = 0;
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 2000000, message: 'ok', data: { members: { token: 'sta_mock_qr_token_001' } } }));
      return;
    }

    if (url.pathname === '/cas/ajax/getServiceTicketByQrcodeToken' && req.method === 'GET') {
      assert.equal(url.searchParams.get('token'), 'sta_mock_qr_token_001');
      qrPollCount += 1;
      res.writeHead(200, { 'Content-Type': 'application/json' });
      if (qrPollCount === 1) {
        res.end(JSON.stringify({ status: 50004001, message: 'Query result is empty', data: { members: {} } }));
      } else if (qrPollCount === 2) {
        res.end(JSON.stringify({ status: 50004003, message: 'scanned', data: { members: {} } }));
      } else {
        res.end(JSON.stringify({ status: 2000000, message: 'ok', data: { members: { service_ticket: 'st_mock_ticket_777' } } }));
      }
      return;
    }

    if (url.pathname === '/pan/account/info' && req.method === 'GET') {
      assert.equal(url.searchParams.get('st'), 'st_mock_ticket_777');
      res.writeHead(200, {
        'Content-Type': 'application/json',
        'Set-Cookie': [
          '__pus=qr_pus_abc123; Path=/; HttpOnly',
          '__kp=qr_kp_xyz; Path=/',
          '__uid=10086; Path=/',
        ],
      });
      res.end(JSON.stringify({ success: true, data: { nickname: 'MockUser' } }));
      return;
    }

    // ── OSS 模拟端点 ──
    if (url.pathname.startsWith('/oss/')) {
      const objKey = url.pathname.slice('/oss/'.length);
      const uploadId = url.searchParams.get('uploadId');
      const task = [...uploads.values()].find((u) => u.objKey === objKey && u.uploadId === uploadId);
      if (!task) {
        res.writeHead(404);
        res.end('no such upload');
        return;
      }
      if (!req.headers.authorization?.startsWith('OSS mock:')) {
        res.writeHead(403);
        res.end('invalid auth');
        return;
      }

      if (req.method === 'PUT') {
        const partNum = Number(url.searchParams.get('partNumber'));
        assert(partNum >= 1, 'partNumber 必须 >= 1');
        task.parts.set(partNum, Buffer.from(bodyBuf));
        const etag = `"${crypto.createHash('md5').update(bodyBuf).digest('hex')}"`;
        res.writeHead(200, { ETag: etag });
        res.end();
        return;
      }

      if (req.method === 'POST') {
        const md5 = crypto.createHash('md5').update(bodyBuf).digest('base64');
        assert.equal(req.headers['content-md5'], md5, 'CompleteMultipartUpload Content-MD5 必须匹配');
        assert(req.headers['x-oss-callback'], '缺少 x-oss-callback');
        const xml = bodyBuf.toString('utf8');
        assert(xml.includes('<CompleteMultipartUpload>'), '缺少 XML 根节点');
        task.committed = true;
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ status: 'ok' }));
        return;
      }
    }

    // ── 夸克驱动 API 端点 ──
    const cookie = String(req.headers.cookie || '');
    seenCookies.push(cookie);
    if (failAuth || !cookie.includes('__pus=')) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 401, code: 31001, message: 'require login [auth expired]' }));
      return;
    }

    const sendJson = (payload, extraHeaders = {}) => {
      res.writeHead(200, { 'Content-Type': 'application/json', ...extraHeaders });
      res.end(JSON.stringify({ status: 200, code: 0, message: 'ok', ...payload }));
    };

    const json = bodyBuf.length ? JSON.parse(bodyBuf.toString('utf8')) : {};
    const apiPath = url.pathname.replace(/^\/1\/clouddrive/, '');

    if (apiPath === '/config' && req.method === 'GET') {
      puusVersion += 1;
      sendJson({ data: {} }, { 'Set-Cookie': `__puus=rotated_puus_${puusVersion}; Path=/; HttpOnly` });
      return;
    }

    if (apiPath === '/member' && req.method === 'GET') {
      sendJson({ data: { member_type: 'NORMAL', total_capacity: 10 * 1024 ** 3, use_capacity: 1024 ** 3 } });
      return;
    }

    if (apiPath === '/file/sort' && req.method === 'GET') {
      const pdir = url.searchParams.get('pdir_fid') || '0';
      const children = [...nodes.values()]
        .filter((n) => n.parentFid === pdir)
        .map((n) => ({
          fid: n.fid,
          file_name: n.name,
          file: !n.isDir,
          size: n.size,
          updated_at: Date.now(),
        }));
      sendJson({ data: { list: children }, metadata: { _total: children.length, _page: 1, _size: 100 } });
      return;
    }

    if (apiPath === '/file' && req.method === 'POST') {
      const fid = nextId('dir');
      nodes.set(fid, { fid, name: json.file_name, parentFid: json.pdir_fid, isDir: true, size: 0 });
      sendJson({ data: { fid } });
      return;
    }

    if (apiPath === '/file/delete' && req.method === 'POST') {
      for (const fid of json.filelist || []) nodes.delete(String(fid));
      sendJson({ data: {} });
      return;
    }

    if (apiPath === '/file/rename' && req.method === 'POST') {
      const node = nodes.get(String(json.fid));
      if (node) node.name = String(json.file_name);
      sendJson({ data: {} });
      return;
    }

    if (apiPath === '/file/upload/pre' && req.method === 'POST') {
      const taskId = nextId('task');
      const uploadId = nextId('up');
      const objKey = `obj/${taskId}/${encodeURIComponent(json.file_name)}`;
      uploads.set(taskId, {
        taskId,
        uploadId,
        objKey,
        fileName: json.file_name,
        pdirFid: json.pdir_fid,
        size: json.size,
        parts: new Map(),
        committed: false,
      });
      const port = server.address().port;
      sendJson({
        data: {
          task_id: taskId,
          upload_id: uploadId,
          bucket: 'mock-bucket',
          obj_key: objKey,
          upload_url: `http://127.0.0.1:${port}/oss`,
          auth_info: 'mock-auth-info',
          callback: { callbackUrl: 'https://cb.mock', callbackBody: 'ok=1' },
          finish: false,
        },
        metadata: { part_size: 4096 },
      });
      return;
    }

    if (apiPath === '/file/update/hash' && req.method === 'POST') {
      const task = uploads.get(json.task_id);
      assert(task, 'update/hash 应命中有效 task_id');
      const key = `${json.md5}:${json.sha1}`;
      if (rapidHashes.has(key)) {
        const fid = nextId('file');
        nodes.set(fid, {
          fid,
          name: task.fileName,
          parentFid: task.pdirFid,
          isDir: false,
          size: task.size,
          data: null,
        });
        sendJson({ data: { finish: true, fid } });
        return;
      }
      sendJson({ data: { finish: false } });
      return;
    }

    if (apiPath === '/file/upload/auth' && req.method === 'POST') {
      assert.equal(json.auth_info, 'mock-auth-info');
      seenAuthMetas.push(json.auth_meta);
      sendJson({ data: { auth_key: `OSS mock:${crypto.randomBytes(6).toString('hex')}` } });
      return;
    }

    if (apiPath === '/file/upload/finish' && req.method === 'POST') {
      const task = uploads.get(json.task_id);
      assert(task && task.committed, 'upload/finish 前必须先完成 CompleteMultipartUpload');
      const ordered = [...task.parts.entries()]
        .sort((a, b) => a[0] - b[0])
        .map(([, b]) => b);
      const assembled = Buffer.concat(ordered);
      assert.equal(assembled.length, task.size, '合并后文件体积必须等于声明体积');
      const fid = nextId('file');
      nodes.set(fid, {
        fid,
        name: task.fileName,
        parentFid: task.pdirFid,
        isDir: false,
        size: assembled.length,
        data: assembled,
      });
      sendJson({ data: { fid } });
      return;
    }

    if (apiPath === '/share' && req.method === 'POST') {
      const shareId = nextId('share');
      const taskId = nextId('stask');
      shares.set(shareId, { title: json.title, shareUrl: `https://pan.quark.cn/s/${shareId}` });
      shares.set(taskId, { shareId });
      sendJson({ data: { task_id: taskId } });
      return;
    }

    if (apiPath === '/task' && req.method === 'GET') {
      const st = shares.get(url.searchParams.get('task_id'));
      sendJson({ data: { status: 2, share_id: st?.shareId } });
      return;
    }

    if (apiPath === '/share/password' && req.method === 'POST') {
      const sh = shares.get(json.share_id);
      sendJson({ data: { share_url: sh.shareUrl, passcode: '', title: sh.title } });
      return;
    }

    res.writeHead(404);
    res.end(`unknown route: ${req.method} ${url.pathname}`);
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  return {
    apiBase: `http://127.0.0.1:${port}/1/clouddrive`,
    uopBase: `http://127.0.0.1:${port}/cas/ajax`,
    panBase: `http://127.0.0.1:${port}/pan`,
    nodes,
    rapidHashes,
    seenAuthMetas,
    seenCookies,
    setFailAuth: (v) => { failAuth = v; },
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

async function run() {
  // 1) QR 编码器与纯函数单元测试
  const scanUrl = buildQuarkScanUrl('sta_sample_token_1234567890');
  const qr = encodeQr(scanUrl);
  assert(qr.version >= 7 && qr.size === qr.version * 4 + 17);
  assert.equal(qr.modules[0][0], true);
  assert.equal(qr.modules[qr.size - 8][8], true);
  const ascii = renderQrTerminal(qr);
  assert(ascii.includes('█') && ascii.includes('▀'));
  const svg = renderQrSvg(qr);
  assert(svg.startsWith('<svg ') && svg.includes('<path '));

  assert.equal(
    mergeCookieHeader('a=1; __puus=old; __pus=keep', ['__puus=new123; Path=/; HttpOnly', 'other=ignored; Path=/']),
    'a=1; __puus=new123; __pus=keep',
  );
  assert.equal(
    buildOssObjectUrl('http://pds-hz.quark.cn', 'my-bucket', 'dir/file.zip'),
    'https://my-bucket.pds-hz.quark.cn/dir/file.zip',
  );
  assert.equal(
    buildOssObjectUrl('http://127.0.0.1:9999/oss', 'my-bucket', 'a/b.zip'),
    'http://127.0.0.1:9999/oss/a/b.zip',
  );
  const xml = buildCompleteMultipartXml(['abc', '"def"']);
  assert(xml.includes('<PartNumber>1</PartNumber>\n<ETag>"abc"</ETag>'));
  assert(xml.includes('<PartNumber>2</PartNumber>\n<ETag>"def"</ETag>'));

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-quark-test-'));
  const envFile = path.join(tmpDir, '.env.release');
  const mock = await startMockQuarkServer();

  try {
    // 2) upsertEnvFileKey 保留已有配置并精准更新目标字段
    fs.writeFileSync(envFile, '# comment\nCOS_BUCKET=demo-130\nQUARK_COOKIE=old\nQUARK_TARGET_DIR=/Arknights-Live\n', 'utf8');
    upsertEnvFileKey(envFile, 'QUARK_COOKIE', '__pus=updated; __puus=v0');
    const parsedEnv = parseEnvFile(fs.readFileSync(envFile, 'utf8'));
    assert.equal(parsedEnv.COS_BUCKET, 'demo-130');
    assert.equal(parsedEnv.QUARK_TARGET_DIR, '/Arknights-Live');
    assert.equal(parsedEnv.QUARK_COOKIE, '__pus=updated; __puus=v0');

    // 3) --login 扫码全链路测试（不弹浏览器，自动持久化到 .env.release）
    const loginRes = await publishToQuark({
      env: {},
      login: true,
      noBrowser: true,
      envFilePath: envFile,
      uopBase: mock.uopBase,
      panBase: mock.panBase,
      apiBase: mock.apiBase,
      pollIntervalMs: 10,
      timeoutMs: 5000,
      log: () => {},
    });
    assert.equal(loginRes.mode, 'login');
    assert.equal(loginRes.saved, true);
    const afterLoginEnv = parseEnvFile(fs.readFileSync(envFile, 'utf8'));
    assert(afterLoginEnv.QUARK_COOKIE.includes('__pus=qr_pus_abc123'), '扫码后应写入 __pus');
    assert(afterLoginEnv.QUARK_COOKIE.includes('__puus=rotated_puus_1'), '扫码后 /config 应补全 __puus');
    assert.equal(afterLoginEnv.COS_BUCKET, 'demo-130', '回写不应破坏其他配置项');

    // 4) --check-auth 触发服务端 __puus 轮换并自动回写 .env.release
    const checkRes = await publishToQuark({
      env: {},
      checkAuth: true,
      envFilePath: envFile,
      cookie: afterLoginEnv.QUARK_COOKIE,
      apiBase: mock.apiBase,
      finishDelayMs: 0,
      log: () => {},
    });
    assert.equal(checkRes.mode, 'check-auth');
    assert.equal(checkRes.cookieRotated, true);
    const afterCheckEnv = parseEnvFile(fs.readFileSync(envFile, 'utf8'));
    assert(afterCheckEnv.QUARK_COOKIE.includes('__puus=rotated_puus_2'), 'check-auth 轮换的 __puus 应自动持久化到 .env.release');

    // 准备模拟发版文件：1 个 10 KB 多分片 zip + 1 个秒传文件 + 1 个 SHA256SUMS.txt
    const patchFile = path.join(tmpDir, 'arknights-live-0.2.8-patch-win-x64.zip');
    const rapidFile = path.join(tmpDir, 'arknights-live-0.2.8-win-x64.zip');
    const sumsFile = path.join(tmpDir, 'SHA256SUMS.txt');

    const patchBuf = crypto.randomBytes(10240);
    const rapidBuf = Buffer.from('rapid-upload-test-payload-0.2.8');
    const sumsBuf = Buffer.from('deadbeef  arknights-live-0.2.8-patch-win-x64.zip\n');
    fs.writeFileSync(patchFile, patchBuf);
    fs.writeFileSync(rapidFile, rapidBuf);
    fs.writeFileSync(sumsFile, sumsBuf);

    const rMd5 = crypto.createHash('md5').update(rapidBuf).digest('hex');
    const rSha1 = crypto.createHash('sha1').update(rapidBuf).digest('hex');
    mock.rapidHashes.add(`${rMd5}:${rSha1}`);

    // 5) --dry 无需 Cookie 即可预览
    const dryRes = await publishToQuark({
      env: {},
      dry: true,
      dir: tmpDir,
      version: '0.2.8',
      targetDir: '/Arknights-Live',
      log: () => {},
    });
    assert.equal(dryRes.mode, 'dry');
    assert.equal(dryRes.remoteDir, '/Arknights-Live/v0.2.8');
    assert.equal(dryRes.files.length, 3);

    // 6) 真实全链路上传（保留原英文 zip 文件名 + 目录下载指引 txt + 根目录指引 txt + 多分片直传 + 秒传 + 分享链接 + __puus 自动续期）
    const expectedPatchName = 'arknights-live-0.2.8-patch-win-x64.zip';
    const expectedFullName = 'arknights-live-0.2.8-win-x64.zip';
    const expectedGuide = buildQuarkGuideFile('0.2.8');
    const expectedVersionGuide = buildQuarkVersionGuideFile('0.2.8');
    assert(formatFriendlyQuarkFileName(expectedPatchName).startsWith('【增量补丁'));
    assert(formatFriendlyQuarkFileName(expectedFullName).startsWith('【完整包'));
    assert(QUARK_GUIDE_FILE_RE.test(expectedGuide.fileName));
    assert(QUARK_VERSION_GUIDE_FILE_RE.test(expectedVersionGuide.fileName));

    const res1 = await publishToQuark({
      env: {},
      dir: tmpDir,
      version: '0.2.8',
      targetDir: '/Arknights-Live',
      createShare: true,
      envFilePath: envFile,
      cookie: afterCheckEnv.QUARK_COOKIE,
      apiBase: mock.apiBase,
      finishDelayMs: 0,
      log: () => {},
    });
    assert.equal(res1.mode, 'uploaded');
    assert.equal(res1.results.length, 3);
    assert.equal(res1.guideFile?.fileName, expectedGuide.fileName);
    assert.equal(res1.versionGuideFile?.fileName, expectedVersionGuide.fileName);
    const byName = new Map(res1.results.map((r) => [r.fileName, r]));
    assert.equal(byName.get(expectedPatchName).mode, 'multipart');
    assert.equal(byName.get(expectedPatchName).parts, 3);
    assert.equal(byName.get(expectedFullName).mode, 'rapid-hash');
    assert.equal(byName.get('SHA256SUMS.txt').mode, 'multipart');
    assert(res1.createdShare?.shareUrl?.startsWith('https://pan.quark.cn/s/'));
    const uploadedPatchNode = [...mock.nodes.values()].find(
      (n) => !n.isDir && n.name === expectedPatchName,
    );
    assert(uploadedPatchNode && Buffer.compare(uploadedPatchNode.data, patchBuf) === 0, '远端合并字节必须与源文件逐字节一致');
    const rootDirNode = [...mock.nodes.values()].find((n) => n.isDir && n.name === 'Arknights-Live');
    const rootGuidesAfter1 = [...mock.nodes.values()].filter(
      (n) => !n.isDir && n.parentFid === rootDirNode.fid && QUARK_GUIDE_FILE_RE.test(n.name),
    );
    assert.equal(rootGuidesAfter1.length, 1, '根目录应有且仅有 1 份当前版本指引文件');
    assert.equal(rootGuidesAfter1[0].name, expectedGuide.fileName);
    assert(mock.seenCookies.some((c) => c.includes('__puus=rotated_puus_3')), '应自动合并服务端轮换的 __puus');
    assert(mock.seenAuthMetas.some((m) => m.startsWith('PUT\n\napplication/zip\n')));
    assert(mock.seenAuthMetas.some((m) => m.startsWith('POST\n') && m.includes('x-oss-callback:')));

    // 7) --skip-existing 跳过同名同体积文件，且升级版本号时自动替换旧根目录指引文件
    const resSkip = await publishToQuark({
      env: {},
      dir: tmpDir,
      version: '0.2.8',
      targetDir: '/Arknights-Live',
      skipExisting: true,
      saveEnv: false,
      cookie: afterCheckEnv.QUARK_COOKIE,
      apiBase: mock.apiBase,
      finishDelayMs: 0,
      log: () => {},
    });
    assert(resSkip.results.every((r) => r.mode === 'skipped'));

    // 8) 默认覆盖模式（删除旧文件并重传）+ 模拟发新版 v0.3.0 自动清理旧指引文件
    const resOverwrite = await publishToQuark({
      env: {},
      dir: tmpDir,
      version: '0.3.0',
      targetDir: '/Arknights-Live',
      saveEnv: false,
      cookie: afterCheckEnv.QUARK_COOKIE,
      apiBase: mock.apiBase,
      finishDelayMs: 0,
      log: () => {},
    });
    assert.equal(resOverwrite.results.length, 3);
    assert(resOverwrite.results.every((r) => r.mode !== 'skipped'));
    const rootGuidesAfter2 = [...mock.nodes.values()].filter(
      (n) => !n.isDir && n.parentFid === rootDirNode.fid && QUARK_GUIDE_FILE_RE.test(n.name),
    );
    assert.equal(rootGuidesAfter2.length, 1, '发布新版后旧版根目录指引应被自动清理');
    assert.equal(rootGuidesAfter2[0].name, buildQuarkGuideFile('0.3.0').fileName);

    // 9) Cookie 过期报错应包含明确中文排查指引
    mock.setFailAuth(true);
    await assert.rejects(
      () =>
        publishToQuark({
          env: {},
          checkAuth: true,
          saveEnv: false,
          cookie: '__pus=expired',
          apiBase: mock.apiBase,
          finishDelayMs: 0,
          log: () => {},
        }),
      (err) => {
        assert.equal(err.isAuth, true);
        assert(/npm run quark:login|Cookie 可能已过期/.test(err.message));
        return true;
      },
    );

    console.log('PASS publish-quark: QR login, .env.release auto-rotation, multipart OSS upload, rapid-hash, dir mkdir, overwrite/skip, share link, auth-expired hint');
  } finally {
    await mock.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
