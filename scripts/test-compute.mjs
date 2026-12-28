import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { setTimeout as delay } from 'node:timers/promises';

const require = createRequire(import.meta.url);
const { PluginManager } = require('../dist/main/plugins');
const { ComputeRegistry } = require('../dist/main/plugins/compute');
const pluginsDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-registry-'));
const snap = {
  round: 3, currentRound: 3, seat: 1, isSelf: true, isFutureWave: false, gameVersion: 'A', modeId: 'normal',
  board: [{ uid: 1, x: 3, y: 2 }, { uid: 2, x: 4, y: 2 }], actualBattle: { kills: 1 },
};
const moves = [{ uid: 2, x: 3, y: 2 }, { uid: 1, x: 4, y: 2 }];
const regular = {
  round: 3, seat: 1, seeds: 4, errors: 0, actualBattle: { kills: 99 }, elapsedMs: 3,
  scheduledCount: 12, meanLeaks: 1, minLeaks: 0, maxLeaks: 2, medianLeaks: 1,
  clearProb: 0.5, leakProb: 0.5, meanLpr: 0.1, meanKills: 10, meanTime: 20,
  topLeaked: [], assumptions: [], layerGains: [], unitStats: [],
};
const boss = {
  poolHp: 3000, meanDamage: 100, minDamage: 90, maxDamage: 110, killSec: null, kills: 0,
  errors: 0, participants: 2, expected: 2, seeds: 2, elapsedMs: 5, units: [], limits: [],
};
const sim = 'sim-backend', proposer = 'formation-proposer';
function add(id, kind = sim) {
  const dir = path.join(pluginsDir, id);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, 'plugin.json'), JSON.stringify({
    id, kind, name: id, version: '1.0.0', apiVersion: 1, entry: 'worker.cjs',
  }));
  fs.writeFileSync(path.join(dir, 'worker.cjs'), `
    const name = '${id}', kind = '${kind}';
    require('node:readline').createInterface({ input: process.stdin }).on('line', line => {
      const {id, method, params} = JSON.parse(line);
      const send = obj => console.log(JSON.stringify({id, ...obj}));
      if (method === 'hello') return send({result: {protocol: 1, kind, capabilities: {
        gameVersions: ['A'], modes: ['normal'], regular: true, boss: true, probe: name !== 'noprobe'
      }}});
      if (method === 'cancel') return send({result:null});
      const s = params.snapshot;
      if (s.actualBattle || s.teammates?.some(t => t.actualBattle)) process.exit(3);
      if (method === 'propose') return send({result: [${JSON.stringify({moves})}]});
      if (name === 'crash') process.exit(1);
      if (name === 'hang') return;
      if (name === 'malformed') return send({result:{...(${JSON.stringify(regular)}), unitStats:[{}]}});
      if (s.round > 13) {
        send({progress: {type:'bossProgress',progress:{seconds:1,damage:100,remaining:30}}});
        send({progress: {type:'limits',limits:[]}});
        const boss = ${JSON.stringify(boss)};
        send({progress: {type:'boss',boss:{...boss,seeds:1}}});
        if (name === 'partial') return setTimeout(() => process.exit(2), 25);
        return send({result:boss});
      }
      send({result:${JSON.stringify(regular)}});
    });
  `);
}
let seq = 0, invalidations = 0, fallback = 0, exact = 0;
const host = {
  nextId: () => ++seq, ready: true, cancel() {}, dispose() {},
  run(job) { job.result('configured'); },
};
let pauseReview;
const registry = new ComputeRegistry(host, { createExact: () => ({
  ...host,
  cancel(id) { if (pauseReview) pauseReview(-id); },
  run(job) {
    if (job.priority === 'high') {
      fallback++;
      return job.result({source:'builtin'});
    }
    if (pauseReview) return pauseReview(job.id);
    exact++;
    assert.equal(job.seedOffset, 0);
    const improved = job.snapshot.board[0].x === 4;
    job.result(regular, { seeds: 4, leaksList: improved ? [0,0,0,0] : [0,0,1,0],
      lprSum: 0, layerGains: [{id:'alpha',total:1}], unitLayers: [] });
  },
}), timeoutMs: 1000, invalidate: () => invalidations++ });
const events = [];
const request = (snapshot = snap, extra = {}) => new Promise((resolve, reject) => registry.run({
  id: registry.nextId(), snapshot, seeds: snapshot.round > 13 ? 2 : 4, priority: 'high', seedOffset: 0,
  result: r => resolve(r.source ?? r), error: reject, progress: () => events.push('progress'), limits: () => events.push('limits'),
  resetProgress: () => events.push('reset'),
  boss: (boss, partial) => partial ? events.push('partial') : resolve(boss), ...extra,
}));
try {
  for (const id of ['good', 'crash', 'hang', 'malformed', 'partial', 'noprobe']) add(id);
  add('suggest', proposer);
  const manager = new PluginManager({ pluginsDir, currentAppVersion: '0.4.0', onChange: () => registry.sync(manager) });
  const select = async (id, kind = sim) => assert.ok((await manager.setActiveCompute(kind, id, async () => true)).ok);
  assert.equal(registry.sync(manager), false);
  assert.equal(await request(), 'configured');
  assert.equal(registry.builtin.id, 'builtin:stronghold-js');
  assert.ok((await registry.builtin.capabilities()).probe);
  await select('good');
  const r = await request();
  assert.equal(r.providerId, 'good');
  assert.equal(r.actualBattle, null);
  assert.equal(await request({ ...snap, gameVersion: 'B' }), 'builtin');
  assert.equal(await request({ ...snap, modeId: 'other' }), 'builtin');
  const end = { ...snap, round: 15, teammates: [snap] };
  events.length = 0;
  assert.deepEqual(await request(end), boss);
  assert.deepEqual(events, ['progress', 'limits', 'partial']);
  const id = registry.nextId();
  const cancelled = request(end, { id, progress: () => registry.cancel(id) });
  assert.equal(await Promise.race([cancelled, delay(80, 'cancelled')]), 'cancelled');
  assert.equal((await request()).providerId, 'good');
  assert.equal(fallback, 2);
  await select('suggest', proposer);
  const accepted = await registry.optimize(snap, 4);
  assert.deepEqual(accepted.proposal.moves, moves);
  assert.equal(accepted.baseline.layerGains[0].avgLayers, .25);
  assert.equal(exact, 2);
  assert.equal(await registry.optimize({ ...snap, modeId: 'other' }), null);
  assert.equal(exact, 2);
  let reviewId = 0;
  const reviewing = new Promise(resolve => { pauseReview = id => { reviewId = id; resolve(id); }; });
  const stopped = registry.optimize(snap, 4);
  const aborted = assert.rejects(stopped, { name: 'AbortError' });
  const assigned = await reviewing;
  await select(null, proposer);
  await aborted;
  assert.equal(reviewId, -assigned, '停用提案器必须取消内置复核');
  pauseReview = undefined;
  await select('noprobe');
  assert.equal(await request(end), 'builtin');
  await select('partial');
  events.length = 0;
  assert.equal(await request(end), 'builtin');
  assert.deepEqual(events, ['progress','limits','partial','reset']);
  for (const id of ['crash', 'hang', 'malformed']) {
    await select(id);
    assert.equal(await request(), 'builtin');
    assert.ok(manager.getSnapshot().computeNotices[sim]);
    const before = events.length;
    assert.equal(await request(), 'builtin');
    assert.equal(events.length, before, '熔断后应直达内置推演');
  }
  assert.equal(invalidations, 4, '每次熔断须同步清空实时和回放外置缓存');
  await select(null);
  assert.equal(await request(), 'configured');
  console.log('PASS Tier 2 registration, fallback, isolation, streaming, cancellation and exact proposal review');
} finally {
  registry.dispose();
  fs.rmSync(pluginsDir, {recursive:true,force:true});
}
