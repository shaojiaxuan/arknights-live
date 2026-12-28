// 只通过本地 Node 子进程验证 Tier 2 协议，不使用外部插件。
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { PluginRpc } from '../dist/main/plugins/rpc.js';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak rpc-'));
const entry = path.join(dir, 'mock.mjs');
const listeners = process.listenerCount('exit');
const sessions = [];
function session(timeout = 2500, resolve = () => entry) {
  const rpc = new PluginRpc(resolve, timeout);
  sessions.push(rpc);
  return rpc;
}

try {
  fs.writeFileSync(entry, String.raw`
    import { createInterface } from 'node:readline';
    const send = msg => process.stdout.write(JSON.stringify(msg) + '\r\n');
    const cancelled = new Set();
    let helloCount = 0;
    createInterface({input: process.stdin}).on('line', line => {
      const {id, method, params} = JSON.parse(line);
      if (method === 'hello') {
        send({id, result:{protocol:params.protocol, pid:process.pid,
          secret:process.env.AK_RPC_TEST_SECRET, helloCount: ++helloCount}});
      } else if (method === 'cancel') {
        cancelled.add(id);
      } else if (params === 'cancelled') {
        send({id, result:cancelled.size});
      } else if (params === 'slow') {
        send({id, progress:1});
        setTimeout(() => send({id, progress:2}), 20);
        setTimeout(() => send({id, result:3}), 45);
      } else if (params === 'split') {
        const bytes = Buffer.from(JSON.stringify({id, result:'进度'}) + '\n');
        const mid = bytes.indexOf('进') + 1;
        process.stdout.write(bytes.subarray(0, mid));
        setTimeout(() => process.stdout.write(bytes.subarray(mid)), 10);
      } else if (params === 'hang') {
        process.on('SIGTERM', () => {});
      } else if (params === 'corrupt') console.log('oops');
      else if (params === 'oversize') process.stdout.write('x'.repeat(4 * 1024 * 1024 + 1));
      else if (params === 'wrong-id') send({id: id + 99, result:null});
      else if (params === 'ambiguous') send({id, result:1, progress:2});
      else if (params === 'error') send({id, error:'failed'});
      else if (params === 'crash') process.exit(1);
      else send({id, result:{method, params}});
    });
  `);
  let starts = 0;
  const rpc = session(2500, () => { starts++; return entry; });
  assert.equal(starts, 0);
  await assert.rejects(rpc.hello(AbortSignal.abort()), {name:'AbortError'});
  assert.equal(starts, 0);
  const a = new AbortController();
  process.env.AK_RPC_TEST_SECRET = 'must-not-leak';
  const first = rpc.hello(a.signal);
  delete process.env.AK_RPC_TEST_SECRET;
  const second = rpc.hello();
  a.abort();
  await assert.rejects(first, {name:'AbortError'});
  const hello = await second;
  assert.equal(hello.protocol, 1);
  assert.equal(hello.secret, undefined);
  assert.equal(hello.helloCount, 1);
  assert.equal(starts, 1);
  assert.deepEqual(await rpc.hello(), hello);
  const progress = [];
  const [slow, fast] = await Promise.all([
    rpc.call('simulate', 'slow', undefined, value => progress.push(value)),
    rpc.call('propose', {seat:2}),
  ]);
  assert.equal(slow, 3);
  assert.deepEqual(progress, [1, 2]);
  assert.deepEqual(fast, {method:'propose', params:{seat:2}});
  assert.equal(await rpc.call('simulate', 'split'), '进度');

  const b = new AbortController();
  const seen = [];
  await assert.rejects(rpc.call('simulate', 'slow', b.signal, value => {
    seen.push(value);
    b.abort();
  }), {name:'AbortError'});
  assert.equal(await rpc.call('simulate', 'cancelled'), 1);
  await sleep(80);
  assert.deepEqual(seen, [1]);
  assert.equal(rpc.failure, null);

  // 忽略取消时，空闲会话自动回收。下一次调用重新检查入口并重新握手。
  const c = new AbortController();
  const abandoned = rpc.call('simulate', 'hang', c.signal);
  c.abort();
  await assert.rejects(abandoned, {name:'AbortError'});
  await sleep(350);
  assert.equal(rpc.failure, null);
  await rpc.hello();
  assert.equal(starts, 2);
  const pending = rpc.call('propose', 'hang');
  rpc.dispose();
  rpc.dispose();
  await assert.rejects(pending);
  await assert.rejects(rpc.hello());

  for (const fault of ['corrupt', 'oversize', 'wrong-id', 'ambiguous', 'error', 'crash', 'hang', 'slow']) {
    const bad = session(fault === 'hang' ? 1000 : 2500);
    await bad.hello();
    const waiting = bad.call('simulate', 'hang');
    const fail = bad.call('propose', fault, undefined, () => { throw new Error('bad progress'); });
    await Promise.all([assert.rejects(waiting), assert.rejects(fail)]);
    assert.ok(bad.failure, fault);
    if (fault === 'hang') assert.match(bad.failure, /超时/);
    if (fault === 'oversize') assert.match(bad.failure, /过大/);
    await assert.rejects(bad.hello());
  }
  for (const badEntry of ['relative.mjs', path.join(dir, 'mock.exe'), path.join(dir, 'missing.cjs')]) {
    const bad = session(2500, () => badEntry);
    await assert.rejects(bad.hello());
    assert.ok(bad.failure);
  }
  const noHello = path.join(dir, 'silent.cjs');
  fs.writeFileSync(noHello, 'process.stdin.resume()');
  await assert.rejects(session(300, () => noHello).hello(), /超时/);
  const startup = session(2500, () => noHello);
  const d = new AbortController();
  const incomplete = startup.hello(d.signal);
  d.abort();
  await assert.rejects(incomplete, {name:'AbortError'});
  assert.equal(startup.failure, null);
} finally {
  for (const rpc of sessions) rpc.dispose();
  for (let i = 0; i < 100 && process.listenerCount('exit') > listeners; i++) await sleep(20);
  fs.rmSync(dir, {recursive:true, force:true, maxRetries:3});
}
assert.equal(process.listenerCount('exit'), listeners, '应清退所有子进程并移除退出钩子');
console.log('PASS Tier 2 RPC handshake, concurrent calls, cancellation, bounded frames, circuit and cleanup');
