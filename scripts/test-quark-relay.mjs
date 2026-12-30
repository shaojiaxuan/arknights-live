// REQ-037：全内存夸克/OSS，无外部服务、真实发布配置或命令。
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  PROJECT_ROOT, buildQuarkGuideFile, formatFriendlyQuarkFileName, parseEnvFile, publishToQuark,
} from './publish-quark.mjs';
import { keepQuarkAlive } from './quark-keepalive.mjs';

const projectRoot = fs.mkdtempSync(path.join(PROJECT_ROOT, '.test-quark-relay-'));
const cookie = '__pus=mock_identity; __puus=mock_old';
const env = { QUARK_COOKIE: cookie };
const logs = [];
const log = message => logs.push(message);
const version = '0.3.8';
const full = 'arknights-live-' + version + '-win-x64.zip';
const sums = 'SHA256SUMS.txt';
const hash = (data, algorithm = 'sha256') => crypto.createHash(algorithm).update(data).digest('hex');
const response = (data, headers) => Response.json({ data, status: 200, code: 0 }, { headers });
const dir = (fid, file_name) => ({ fid, file_name, file: false });
const asset = (name, bytes) => ({ fid: 'id-' + name, file_name: name, file: true,
  size: bytes.length, md5: hash(bytes, 'md5'), sha1: hash(bytes, 'sha1'), sha256: hash(bytes) });
const originalFetch = globalThis.fetch;
globalThis.fetch = () => { throw Error('测试禁止外部请求'); };

try {
  const fullBytes = Buffer.alloc(1300, 42);
  const sumsBytes = Buffer.from(hash(fullBytes) + '  ' + full + '\n');
  const files = [full, sums].map(name => path.join(projectRoot, name));
  fs.writeFileSync(files[0], fullBytes);
  fs.writeFileSync(files[1], sumsBytes);
  const expectedSha256 = { [full]: hash(fullBytes), [sums]: hash(sumsBytes) };
  const root = [dir('version', 'v' + version), asset(buildQuarkGuideFile('0.3.7').fileName, Buffer.from('old'))];
  const remote = [];
  const calls = [], parts = [];
  let pre, stale = 1, detail = null;
  async function fetchFn(url, { method, headers, body }) {
    const { pathname, hostname, searchParams } = new URL(url);
    if (hostname === 'bucket.oss.invalid') {
      assert.equal(headers.Cookie, undefined);
      assert.equal(headers.Authorization, 'mock-oss');
      if (method === 'PUT') {
        parts.push(body);
        return new Response(null, { headers: { etag: 'part-' + parts.length } });
      }
      assert.equal(method, 'POST');
      return new Response(null);
    }
    assert.equal(hostname, 'drive-pc.quark.cn');
    assert.equal(headers.Cookie, cookie);
    const action = pathname.replace('/1/clouddrive', '');
    calls.push(action);
    const data = body ? JSON.parse(body) : {};
    switch (action) {
      case '/config': case '/member': return response({});
      case '/file/sort': {
        const fid = searchParams.get('pdir_fid');
        if (fid === '0') return response({ list: [dir('root', 'Arknights-Live')] });
        if (fid === 'root') return response({ list: root });
        assert.equal(fid, 'version');
        if (remote.length === files.length && stale-- > 0) return response({ list: [] });
        return response({ list: remote });
      }
      case '/file/info':
        assert.equal(searchParams.get('fid'), remote[0].fid);
        return response(detail);
      case '/file/upload/pre':
        pre = data;
        return Response.json({ status: 200, code: 0, metadata: { part_size: 1024 },
          data: { task_id: 'task', bucket: 'bucket', upload_url: 'https://oss.invalid', obj_key: 'file', upload_id: 'upload' } });
      case '/file/update/hash':
        if (pre.file_name === full) return response({ finish: false });
        (pre.pdir_fid === 'root' ? root : remote).push({
          fid: pre.file_name, file_name: pre.file_name, file: true, size: pre.size, md5: data.md5,
        });
        return response({ finish: true });
      case '/file/upload/auth': return response({ auth_key: 'mock-oss' });
      case '/file/upload/finish':
        remote.push(asset(pre.file_name, Buffer.concat(parts)));
        return response({});
      case '/file/delete':
        assert.ok(root.some(f => f.file_name === buildQuarkGuideFile(version).fileName), '先上传新指引');
        for (const fid of data.filelist) {
          const i = root.findIndex(f => f.fid === fid);
          assert.ok(i >= 0 && root[i].file_name === buildQuarkGuideFile('0.3.7').fileName);
          root.splice(i, 1);
        }
        return response({});
      default: throw Error('意外请求 ' + action);
    }
  }
  const run = (options = {}) => publishToQuark({
    projectRoot, env, fetchFn, files, version, expectedSha256, verify: true, skipExisting: true,
    friendlyNames: false, updateGuide: true, createShare: false, log, finishDelayMs: 0, ...options,
  });
  const dry = await run({ dry: true, env: {} });
  assert.equal(dry.mode, 'dry');
  assert.equal(calls.length, 0);
  await assert.rejects(run({ files: [] }), /清单/);
  await assert.rejects(run({ files: [files[0], files[0]] }), /重名/);
  await assert.rejects(run({ expectedSha256: { [full]: 'bad' } }), /官方归档/);
  const result = await run();
  assert.deepEqual(result.verifiedFiles, [full, sums]);
  assert.deepEqual(result.results.map(r => r.mode), ['multipart', 'rapid-hash']);
  assert.equal(parts.length, 2);
  assert.equal(stale, -1, '目录短暂滞后时应再次查询');
  calls.length = 0;
  remote[0].file_name = full; // 旧版原始英文名
  const repeated = await run();
  assert.deepEqual(repeated.results.map(r => r.mode), ['skipped', 'skipped']);
  assert.deepEqual(repeated.verifiedFiles, [full, sums]);
  assert.equal(repeated.guideFile.mode, 'skipped');

  const valid = structuredClone(remote[0]);
  remote[0].sha1 = 'abc';
  await assert.rejects(run(), /摘要不一致/, '同体积多摘要仅一项不匹配仍须失败');
  remote[0].size++;
  await assert.rejects(run(), /体积不一致/);
  remote[0] = { fid: valid.fid, file_name: full, file: true, size: valid.size };
  detail = valid;
  assert.deepEqual((await run()).verifiedFiles, [full, sums]);
  detail = remote[0];
  await assert.rejects(run(), /未提供文件摘要/);
  detail = { ...valid, fid: 'different' };
  await assert.rejects(run(), /详情/);
  remote[0] = valid;
  remote.push({ ...valid, file_name: formatFriendlyQuarkFileName(full) });
  await assert.rejects(run(), /重名/);
  remote.pop();
  assert.ok(calls.every(action => !action.includes('upload') && action !== '/file/delete'));
  const sumsIdx = remote.findIndex(f => f.file_name === sums);
  assert.ok(sumsIdx >= 0);
  remote.splice(sumsIdx, 1);
  await assert.rejects(run({ fetchFn: async (url, init) => {
    if (new URL(url).pathname.endsWith('/file/update/hash')) return response({ finish: true });
    return fetchFn(url, init);
  } }), /未找到/, '秒传响应成功也必须回查文件');
  await assert.rejects(run({ fetchFn: async (url, init) => {
    const res = await fetchFn(url, init);
    if (new URL(url).pathname.endsWith('/file/update/hash')) remote.at(-1).md5 = 'bad';
    return res;
  } }), /摘要不一致/);

  // 保活失败必须保留既有凭证及其他发布键，响应正文、凭证、异常内容都不能写入日志。
  const envFile = path.join(projectRoot, '.env.release');
  const before = '# test\r\nQUARK_COOKIE=duplicate\r\nQUARK_COOKIE=' + cookie + '\r\nOTHER=keep\r\n';
  fs.writeFileSync(envFile, before);
  // 验证模式也需要先确认账户，再安全持久化鉴权和上传期间的连续轮换。
  const badSumsIdx = remote.findIndex(f => f.file_name === sums);
  if (badSumsIdx >= 0) remote[badSumsIdx] = asset(sums, sumsBytes);
  else remote.push(asset(sums, sumsBytes));
  const during = cookie.replace('mock_old', 'mock_login');
  const final = cookie.replace('mock_old', 'mock_final');
  const publishSession = (memberStatus = 200, externalEdit = false) => {
    let first = true;
    return run({ fetchFn: async (url, init) => {
      const action = new URL(url).pathname;
      if (action.endsWith('/config')) return response({}, { 'Set-Cookie': '__puus=mock_login' });
      if (action.endsWith('/member')) {
        assert.equal(init.headers.Cookie, during);
        if (memberStatus !== 200) return Response.json({ message: cookie }, { status: memberStatus });
        return response({});
      }
      assert.equal(init.headers.Cookie, first ? during : final);
      const reply = await fetchFn(url, { ...init, headers: { ...init.headers, Cookie: cookie } });
      if (first) {
        if (externalEdit) fs.writeFileSync(envFile, 'QUARK_COOKIE=another_account');
        reply.headers.append('Set-Cookie', '__puus=mock_final');
        first = false;
      }
      return reply;
    } });
  };
  for (const status of [401, 503]) {
    await assert.rejects(publishSession(status), /member/);
    assert.equal(fs.readFileSync(envFile, 'utf8'), before, '完整鉴权失败不得回写');
  }
  await publishSession();
  assert.equal(parseEnvFile(fs.readFileSync(envFile, 'utf8')).QUARK_COOKIE, final);
  fs.writeFileSync(envFile, before);
  await publishSession(200, true);
  assert.equal(fs.readFileSync(envFile, 'utf8'), 'QUARK_COOKIE=another_account');
  await publishSession();
  assert.equal(fs.readFileSync(envFile, 'utf8'), 'QUARK_COOKIE=another_account');
  fs.writeFileSync(envFile, before);
  const keep = fetchFn => keepQuarkAlive({ projectRoot, env, fetchFn, log });
  const rotated = () => response({}, { 'Set-Cookie': '__puus=mock_new; Path=/; HttpOnly' });
  await assert.rejects(keep(async url => new URL(url).pathname.endsWith('/config') ? rotated() :
    Response.json({ status: 401, code: 31001, message: cookie }, { status: 401 })), /^Error: 夸克登录失效/);
  await assert.rejects(keep(async () => { throw Error(cookie); }), /^Error: 夸克保活失败/);
  assert.deepEqual(await keep(async () => response({})), { ok: true, cookieRotated: false, saved: false });
  assert.equal(fs.readFileSync(envFile, 'utf8'), before);
  const checked = await keep(async (url, init) => {
    if (new URL(url).pathname.endsWith('/config')) return rotated();
    assert.equal(init.headers.Cookie, cookie.replace('mock_old', 'mock_new'));
    return response({ member_type: 'mock_identity' });
  });
  assert.deepEqual(checked, { ok: true, cookieRotated: true, saved: true });
  const after = fs.readFileSync(envFile, 'utf8');
  assert.deepEqual(parseEnvFile(after), { QUARK_COOKIE: cookie.replace('mock_old', 'mock_new'), OTHER: 'keep' });
  assert.ok(after.startsWith('# test\r\n') && !after.includes('duplicate'));
  if (process.platform !== 'win32') assert.equal(fs.statSync(envFile).mode & 0o777, 0o600);
  await assert.rejects(keep(async () => rotated()), /保活失败/, '旧会话不能覆盖新凭证');
  assert.equal(fs.readFileSync(envFile, 'utf8'), after);
  assert.doesNotMatch(logs.join('\n'), /mock_identity|mock_old|mock_new|mock_login|mock_final|another_account|mock-oss/);
  console.log('PASS REQ-037 夸克官方资产对账、重跑、秒传、分片、目录延迟和凭证保活');
} finally {
  globalThis.fetch = originalFetch;
  fs.rmSync(projectRoot, { recursive: true, force: true });
}
