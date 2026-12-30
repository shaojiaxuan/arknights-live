// 只在临时目录建本地状态库，所有外部边界均注入 mock。
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { distribute, parseDistributionArgs } from './distribute.mjs';
import { parseRelayArgs, relay } from './release-relay.mjs';
import { withReleaseLock } from './release-lock.mjs';

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-relay-'));
const events = [], logs = [];
const log = msg => logs.push(msg);
const sha256 = { 'app-manifest.json': 'a'.repeat(64), 'patch.zip': 'b'.repeat(64),
  'portable.zip': 'c'.repeat(64), 'SHA256SUMS.txt': 'd'.repeat(64) };
const opts = {
  projectRoot: root, tag: 'v1.10.0', env: { QUARK_COOKIE: 'mock-secret' }, log,
  clients: [{ id: 'cos' }, { id: 'r2' }], fetchFn: async () => assert.fail('禁用网络'),
  latest: async () => 'v1.10.0',
  archive: async ({ tag }) => {
    events.push('archive');
    const dir = path.join(root, 'release/official', tag);
    return { tag, version: tag.slice(1), dir, sha256, files: Object.keys(sha256).map(name => path.join(dir, name)),
      patchZipPath: path.join(dir, 'patch.zip'), portableZipPath: path.join(dir, 'portable.zip') };
  },
  quark: async ({ files, version, dry, skipExisting, verify, updateGuide, friendlyNames, expectedSha256 }) => {
    assert.equal(expectedSha256, sha256);
    assert.ok(files.every(f => f.startsWith(path.join(root, 'release/official', 'v' + version))));
    assert.ok(skipExisting && verify && updateGuide && friendlyNames === false);
    events.push(dry ? 'preview' : 'quark');
    return dry ? { mode: 'dry' } : { mode: 'uploaded', version, verifiedFiles: Object.keys(sha256) };
  },
  update: async ({ tag, official, dry }) => {
    assert.equal(official.tag, tag);
    assert.equal(official.sha256, sha256);
    events.push(dry ? 'preflight' : 'update');
    const version = official.version;
    return dry ? { mode: 'dry' } : {
      mode: 'published', version, verifiedTargets: ['r2', 'cos'],
      latestPayload: { version, manifestSha256: sha256['app-manifest.json'],
        patchZip: { sha256: sha256['patch.zip'] }, portableZip: { sha256: sha256['portable.zip'] } },
    };
  },
};
try {
  assert.deepEqual(parseDistributionArgs(['--tag', opts.tag, '--dry']), { tag: opts.tag, dry: true });
  for (const args of [[], ['--tag'], ['--tag', '../bad'], ['--tag', 'v1.1.0', '--force']])
    assert.throws(() => parseDistributionArgs(args));
  for (const args of [[], ['--once', '--watch'], ['--watch', '--interval', '0'], ['--dry', '--unknown']])
    assert.throws(() => parseRelayArgs(args));
  await assert.rejects(distribute({ ...opts, clients: [{ id: 'r2' }] }), /COS/);
  await assert.rejects(distribute({ ...opts, env: {} }), /QUARK_COOKIE/);
  const linked = path.join(root, 'linked');
  fs.mkdirSync(linked);
  fs.symlinkSync(root, path.join(linked, 'release'), process.platform === 'win32' ? 'junction' : 'dir');
  await assert.rejects(withReleaseLock(linked, () => assert.fail()), /链接/);
  fs.unlinkSync(path.join(linked, 'release'));
  await withReleaseLock(root, () => assert.rejects(distribute(opts), /正在运行/));
  assert.deepEqual(events, []);
  assert.equal((await distribute({ ...opts, dry: true })).mode, 'dry');
  assert.deepEqual(events.splice(0), ['archive', 'preflight', 'preview']);
  await assert.rejects(distribute({ ...opts, update: async () => { throw Error('mock-secret'); } }), /预检失败/);
  assert.deepEqual(events.splice(0), ['archive']);
  await assert.rejects(distribute({ ...opts, quark: async () => ({ version: '1.10.0', mode: 'uploaded', verifiedFiles: [] }) }), /夸克/);
  assert.deepEqual(events.splice(0), ['archive', 'preflight']);
  for (const bad of [{ verifiedTargets: ['cos'] }, { latestPayload: { version: '1.10.0' } }]) {
    await assert.rejects(distribute({ ...opts, update: async req => ({ ...await opts.update(req), ...bad }) }), /对账/);
    assert.deepEqual(events.splice(0), ['archive', 'preflight', 'quark', 'update']);
  }
  const once = () => relay(parseRelayArgs(['--once']), { run: args => distribute({ ...opts, ...args }), log });
  const result = await once();
  assert.equal(result.mode, 'distributed');
  assert.deepEqual(result.receipt.sha256, sha256);
  assert.deepEqual(events.splice(0), ['archive', 'preflight', 'quark', 'update']);
  assert.equal((await once()).mode, 'unchanged');
  await assert.rejects(distribute({ ...opts, tag: 'v1.9.9' }), /回退/);
  assert.deepEqual(events, []);
  assert.equal((await distribute(opts)).mode, 'distributed', '允许显式同版本修复');
  const abort = new AbortController();
  await relay(parseRelayArgs(['--watch', '--interval', '60']), {
    signal: abort.signal, log, run: async () => { abort.abort(); throw Error('offline'); },
  });
  assert.match(logs.at(-1), /重试/);
  assert.ok(!logs.join('').includes('mock-secret'));
  console.log('PASS 全渠道预检、同源对账、失败重试、互斥、守护去重和防回退');
} finally { fs.rmSync(root, { recursive: true, force: true }); }
