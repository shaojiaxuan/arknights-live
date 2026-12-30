/**
 * npm run build 后运行 node scripts/test-boss-service.mjs。
 * --team-scan 同一次联算旁听所有座位，查找可复现的触限案例。
 * --batch 使用 records/*.jsonl 的最后休整帧，不读开战后的敌人或战报来填充预测。
 */
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import os from 'node:os';
import readline from 'node:readline';
import { spawn } from 'node:child_process';
import { bossOvertimeLoss } from './sim-boss.mjs';
import { checkSkillfulAura } from '../ui/overlay/skillful-aura.ts';

const require = createRequire(import.meta.url);
const { ROOT_DIR, listPrivateRecords, resolveFixtureRecord } = require('./record-helper.js');
const { readRecord } = require('../dist/engine/record.js');
const { LiveEngine, detectSeat } = require('../dist/engine/engine.js');
const { loadChessData } = require('../dist/engine/chess.js');
const { resolveChessData } = require('../dist/engine/version.js');
const { SimService, SimWorkerHostClient } = require('../dist/main/sim-service.js');

const chess = loadChessData(ROOT_DIR);
const live = { listening: true, playing: false };
const opts = {
  spRoot: path.join(ROOT_DIR, 'vendor', 'stronghold-sim'),
  hostScript: path.join(ROOT_DIR, 'scripts', 'sim-worker-host.mjs'),
  prefsFile: path.join(ROOT_DIR, 'dist', '__boss_test_prefs.json'),
  writePrefs: false,
  nodeExecPath: process.execPath,
};
let notify;
const svc = new SimService({ ...opts, onChange: state => notify?.(state) });
svc.setPreferences({ enabled: true, seeds: 4 });

// 第一遍只记录休整末帧索引。用独立引擎重放到该帧，防止后续状态回流。
function* lastPrep(file, rounds) {
  const rec = readRecord(file);
  const data = resolveChessData(chess, rec);
  const seat = detectSeat(rec.frames) ?? rec.header.seat;
  const scan = new LiveEngine(data, seat, true);
  const end = new Map();
  for (const [i, frame] of rec.frames.entries()) {
    scan.push(frame);
    const { round, phase } = scan.current;
    if (phase === 'prep' && rounds.includes(round)) end.set(round, i);
  }
  if (!end.size) return;
  const engine = new LiveEngine(data, seat, true);
  for (const [i, frame] of rec.frames.entries()) {
    engine.push(frame);
    const round = engine.current.round;
    if (i !== end.get(round)) continue;
    assert.equal(engine.current.phase, 'prep');
    yield engine;
    end.delete(round);
    if (!end.size) break;
  }
}

function fixture(mode, round) {
  const file = resolveFixtureRecord('fixture-v3_1_1-' + mode + '-full.jsonl');
  const engine = lastPrep(file, [round]).next().value;
  assert.ok(engine, mode + ' R' + round + ' 缺少休整帧');
  return engine;
}

// 监听先于触发，缓存命中可能同步完成。首遍与全部种子分别计时。
async function predict(run) {
  const start = performance.now();
  let progressMs, limitMs, firstMs, partial, timer;
  try {
    return await new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(new Error('推演等待超时 ' + svc.current.status)), 30000);
      notify = state => {
        const elapsed = performance.now() - start;
        if (state.status === 'error' || state.status === 'unsupported') {
          reject(new Error(state.error || state.reason));
        }
        if (state.bossProgress || state.boss) progressMs ??= elapsed;
        if (state.limits?.length) limitMs ??= elapsed;
        if (state.boss && !state.stale) {
          firstMs ??= elapsed;
          if (state.status === 'running') partial ??= state.boss;
        }
        if (state.status === 'ready') resolve({ state, progressMs, limitMs, firstMs, partial, wallMs: elapsed });
      };
      run();
    });
  } finally {
    clearTimeout(timer);
    notify = undefined;
  }
}

function verify({ state, firstMs }, snap) {
  assert.equal(state.round, snap.round);
  assert.equal(state.seat, snap.seat);
  assert.equal(state.isSelf, snap.isSelf);
  assert.equal(state.result, null, '普通波次与 Boss 结果隔离');
  const b = state.boss;
  assert.ok(b && firstMs >= 0 && !state.stale);
  assert.equal(b.errors, 0);
  assert.equal(b.probeUnavailable, false);
  assert.equal(b.probeErrors, 0);
  assert.deepEqual(b.limits, state.limits);
  for (const row of state.limits) {
    assert.ok(row.peak >= 270000 && (row.peak >= 300000) === (row.count > 0));
    assert.ok(row.loss >= row.count * 300000);
    assert.ok(row.base === null || Number.isFinite(row.base));
  }
  assert.ok(b.poolHp > 0 && b.seeds >= 1);
  assert.ok(0 <= b.minDamage && b.minDamage <= b.meanDamage && b.meanDamage <= b.maxDamage);
  assert.ok(Number.isFinite(b.maxDamage) && Number.isFinite(b.elapsedMs));
  assert.ok(b.kills >= 0 && b.kills <= b.seeds);
  assert.ok(b.kills ? Number.isFinite(b.killSec) && b.killSec > 0 : b.killSec === null);
  assert.ok(b.participants >= 1 && b.participants <= b.expected);
  const ids = new Set([...snap.board, ...snap.bench].map(u => u.uid));
  assert.ok(b.units.length > 0);
  for (const u of b.units) {
    assert.ok(ids.has(u.uid), '排行必须来自选中座位');
    assert.ok(Number.isFinite(u.damage) && u.damage >= 0);
    assert.ok(Number.isInteger(u.deaths) && u.deaths >= 0);
  }
  return b;
}

async function checkRegularPool(normal, boss, next) {
  const changes = [];
  const host = new SimWorkerHostClient({
    ...opts,
    onLog(_level, message, meta) {
      if (message === 'regular simulation pool') changes.push([meta.action, meta.size]);
    },
  });
  const channel = priority => new SimService({ ...opts, priority, sharedHost: host, onChange() {} });
  const high = channel('high'), low = channel('low');
  const size = Math.min(5, Math.max(2, os.availableParallelism() - 2));
  const run = async (service, engine) => {
    service.onEngineUpdate(engine, engine.snapshot(), {
      listening: service === high, playing: false, immediate: true,
    });
    const until = Date.now() + 30000;
    while (service.current.status === 'running' && Date.now() < until) {
      await new Promise(resolve => setTimeout(resolve, 15));
    }
    assert.equal(service.current.status, 'ready', service.current.error || service.current.reason);
    return service.current;
  };
  try {
    for (const service of [high, low]) service.setPreferences({ enabled: true, seeds: 10 });
    assert.equal((await run(high, normal)).result.seeds, 10);
    const child = host.child;
    assert.ok(child.spawnargs.includes('--max-semi-space-size=4'), '推演子进程应带 V8 4 MiB 新生代参数');
    const replayBoss = await run(low, boss);
    assert.equal(replayBoss.boss.seeds, 2);
    assert.deepEqual(changes, [['create', size]], '回放跳到首领关保留热池');

    // 先派发回放常规任务，再让实时首领抢占。补跑应使用原池。
    const pending = run(low, normal);
    assert.equal(low.current.status, 'running');
    const realBoss = await run(high, boss);
    assert.equal(realBoss.boss.meanDamage, replayBoss.boss.meanDamage);
    assert.equal((await pending).result.round, 13);
    assert.deepEqual(changes, [['create', size]], '有回放任务排队时保留热池');

    high.reset();
    high.runManual(normal, { force: true });
    high.reset(); // 旧任务已取消，工作线程可能还在收尾。
    await run(high, boss);
    assert.deepEqual(changes, [['create', size], ['release', size]]);
    high.reset();
    await run(high, boss);
    assert.equal(changes.length, 2, '首领重复计算不应重建常规池');
    high.reset();
    assert.equal((await run(high, next)).result.round, 1);
    assert.deepEqual(changes, [['create', size], ['release', size], ['create', size]]);
    assert.equal(host.child, child, '连开下一局只需要重建线程池');
  } finally {
    high.dispose();
    low.dispose();
    host.dispose();
  }
}

async function regression() {
  const gd = { combatTimeScale: 2, bossOvertimeDue(t, after) { return Math.max(0, Math.floor(t / this.combatTimeScale - after)); } };
  assert.equal(bossOvertimeLoss(gd, 181.49, 120), 0);
  assert.equal(bossOvertimeLoss(gd, 181.5, 120), 1);
  const multi = fixture('multi', 14);
  const solo = fixture('single', 15);
  const normal = fixture('multi', 13);
  const snap = multi.buildSimSnapshot();
  const single = solo.buildSimSnapshot();
  assert.ok(snap.boss.id && snap.teammates.length > 0);
  assert.ok(snap.teammates.every(m => m.seat !== snap.seat && !m.teammates && !m.boss));
  assert.equal(single.teammates.length, 0);
  assert.equal(normal.buildSimSnapshot({ targetRound: 14 }), null);
  assert.equal(multi.buildSimSnapshot({ targetRound: 15 }), null);
  assert.equal(multi.buildSimSnapshot({ seat: 99 }), null);
  const auto = (engine, viewingSeat = null) =>
    svc.onEngineUpdate(engine, { ...engine.snapshot(), viewingSeat }, live);
  const heartbeat = setInterval(() => auto(multi), 50);
  let initial;
  try { initial = await predict(() => auto(multi)); }
  finally { clearInterval(heartbeat); }
  const b14 = verify(initial, snap);
  assert.ok(initial.partial && initial.partial.seeds < b14.seeds, '连发心跳不能饿死首遍结果');
  assert.ok(b14.meanDamage > 0 && b14.participants > 1);

  const other = snap.teammates.find(m => m.board.length && m.hp !== 0);
  assert.ok(other, '公开样例应包含可观战队友');
  const watched = multi.buildSimSnapshot({ seat: other.seat });
  verify(await predict(() => auto(multi, other.seat)), watched);
  auto(multi);
  assert.equal(svc.current.status, 'ready', '切回本机应同步复用缓存');
  assert.deepEqual(svc.current.boss, b14);

  // 仅队友朝向改变也必须废弃旧缓存，防抖期撤回则恢复已算结果。
  const changed = structuredClone(snap);
  const unit = changed.teammates.find(m => m.seat === other.seat).board[0];
  unit.dir = (unit.dir % 4) + 1;
  const altered = { seatUsed: snap.seat, buildSimSnapshot: () => changed };
  svc.onEngineUpdate(altered, { ...multi.snapshot(), viewingSeat: null }, live);
  assert.equal(svc.current.status, 'running');
  assert.ok(!svc.current.boss);
  auto(multi);
  assert.equal(svc.current.status, 'ready');
  assert.deepEqual(svc.current.boss, b14);

  // 正在计算的请求被更新的手动请求取消。拒绝任何旧代际的 ready。
  const result = await predict(() => {
    svc.runManual(multi, { force: true });
    svc.runManual(solo, { force: true });
  });
  const b15 = verify(result, single);
  assert.equal(b15.participants, 1);
  assert.ok(b15.meanDamage > 0);
  svc.onEngineUpdate(solo, { ...solo.snapshot(), phase: 'battle' }, live);
  assert.equal(svc.current.status, 'idle');
  assert.ok(!svc.current.boss, '进入 Boss 作战后收起预测');
  const wave = await predict(() => svc.runManual(normal, { force: true }));
  assert.equal(wave.state.result.round, 13);
  assert.equal(svc.runManual(normal, { targetRound: 14 }).result.round, 13);
  assert.ok(!wave.state.boss);

  svc.reset();
  const paused = { listening: false, playing: false, deferAuto: true };
  svc.onEngineUpdate(solo, solo.snapshot(), paused);
  assert.equal(svc.current.status, 'idle', '后台回放遵守暂停自动推演');
  assert.ok(!svc.current.boss);
  verify(await predict(() => auto(solo)), single);
  const missing = { current: { ...solo.snapshot(), boss: null }, seatUsed: single.seat, buildSimSnapshot: () => null };
  svc.onEngineUpdate(missing, missing.current, live);
  assert.ok(['idle', 'unsupported'].includes(svc.current.status));
  assert.ok(!svc.current.boss && !svc.current.result);
  svc.reset();
  assert.ok(!svc.current.boss);
  svc.dispose();
  await checkRegularPool(normal, multi, fixture('multi', 1));
  // 额外验证 #21 单活跃版本池与首领释池的组合：首领释池后 stats 不报错，且切版本可安全退役空池上下文
  {
    const v31File = resolveFixtureRecord('fixture-v3_1-multi-full.jsonl');
    const v31Eng = lastPrep(v31File, [1]).next().value;
    assert.ok(v31Eng, 'V3_1 R1 缺少休整帧');
    const child = spawn(process.execPath, ['--max-semi-space-size=4', opts.hostScript, '--sp-root', opts.spRoot, '--workers', '2'], {
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const rl = readline.createInterface({ input: child.stdout, crlfDelay: Infinity });
    const waiters = new Map();
    const poolEvents = [];
    let readyRes;
    const readyP = new Promise(r => { readyRes = r; });
    rl.on('line', line => {
      const m = JSON.parse(line);
      if (m.type === 'ready') readyRes(m);
      else if (m.type === 'pool') poolEvents.push([m.action, m.version, m.size]);
      else if (m.id != null && waiters.has(m.id) && (m.type === 'stats' || m.type === 'result' || m.type === 'error' || (m.type === 'boss' && !m.partial))) {
        const fn = waiters.get(m.id);
        waiters.delete(m.id);
        fn(m);
      }
    });
    let seq = 0;
    const rpc = payload => new Promise((resolve, reject) => {
      const id = ++seq;
      const t = setTimeout(() => reject(new Error('RPC timeout: ' + payload.cmd)), 45000);
      waiters.set(id, m => { clearTimeout(t); resolve(m); });
      child.stdin.write(JSON.stringify({ ...payload, id }) + '\n');
    });
    try {
      await readyP;
      const r1 = await rpc({ cmd: 'run', snapshot: normal.buildSimSnapshot(), seeds: 4 });
      assert.equal(r1.type, 'result');
      const rb = await rpc({ cmd: 'run', snapshot: multi.buildSimSnapshot(), seeds: 2, releasePool: true });
      assert.equal(rb.type, 'boss');
      const stAfterBoss = await rpc({ cmd: 'stats' });
      assert.equal(stAfterBoss.activeVersion, 'act3autochess@V3_1_1');
      assert.equal(stAfterBoss.retiringPools, 0);
      assert.equal(stAfterBoss.pool, null, '首领释池后 stats 应安全返回 pool=null');
      const rV31 = await rpc({ cmd: 'run', snapshot: v31Eng.buildSimSnapshot(), seeds: 4 });
      assert.equal(rV31.type, 'result');
      assert.equal(rV31.result.errors, 0);
      const stV31 = await rpc({ cmd: 'stats' });
      assert.equal(stV31.activeVersion, 'act3autochess@V3_1');
      assert.equal(stV31.retiringPools, 0);
      assert.ok(stV31.pool && stV31.pool.threads >= 1);
      assert.deepEqual(poolEvents, [
        ['create', 'act3autochess@V3_1_1', 2],
        ['release', 'act3autochess@V3_1_1', 2],
        ['create', 'act3autochess@V3_1', 2],
      ]);
    } finally {
      rl.close();
      if (!child.killed && child.exitCode === null) {
        try { child.stdin.write('{"cmd":"shutdown"}\n'); } catch {}
        await new Promise(resolve => {
          const t = setTimeout(() => { try { child.kill(); } catch {}; resolve(); }, 5000);
          child.once('close', () => { clearTimeout(t); resolve(); });
        });
      }
    }
  }
  console.log('PASS 实时首领释放、回放保留、抢占补跑、取消、连开重建、空池 stats 跨版本切换与 V8 4 MiB 参数');
  console.log('Boss 服务通过：双关、共享血池、观战、缓存、取消、回放隔离和 R13 切换');
}

const rounded = n => Math.round(n * 10) / 10;
const mean = values => values.length ? rounded(values.reduce((sum, n) => sum + n, 0) / values.length) : null;

async function batch() {
  const files = listPrivateRecords();
  const rows = [];
  let skipped = 0, failures = 0;
  for (const { file, name } of files) {
    svc.reset();
    for (const engine of lastPrep(file, [14, 15])) {
      const view = engine.snapshot();
      const key = name.slice(0, 19) + ' R' + view.round;
      const snap = engine.buildSimSnapshot();
      if (!snap?.boss || !snap.board.length) {
        console.log(key, '缺少 Boss 分组或阵容，跳过');
        skipped++;
        continue;
      }
      const aura = checkSkillfulAura({ ...view, viewingSeat: null });
      try {
        const run = await predict(() => svc.runManual(engine, { force: true, seat: snap.seat }));
        const b = verify(run, snap);
        const row = {
          key, boss: snap.boss.name, players: b.participants, seeds: b.seeds,
          progressMs: rounded(run.progressMs), firstMs: rounded(run.firstMs), wallMs: rounded(run.wallMs),
          limitMs: run.limitMs != null ? rounded(run.limitMs) : null,
          limits: b.limits, workerMs: b.elapsedMs, meanDamage: Math.round(b.meanDamage), killSec: b.killSec,
          aura: aura && { stacks: aura.stacks, missed: aura.missed.map(u => u.name) },
        };
        rows.push(row);
        console.log(JSON.stringify(row));
      } catch (error) {
        failures++;
        console.error(key, error);
        svc.reset();
      }
    }
  }
  const warm = rows.slice(1);
  console.log(JSON.stringify({
    records: files.length, predictions: rows.length, skipped, failures,
    r14: rows.filter(r => r.key.endsWith('R14')).length,
    r15: rows.filter(r => r.key.endsWith('R15')).length,
    missedAura: rows.filter(r => r.aura?.missed.length).length,
    alerts: rows.filter(r => r.limits.length).length,
    cancelledHits: rows.filter(r => r.limits.some(l => l.count)).length,
    assisted: rows.filter(r => r.limits.some(l => l.count && l.base != null && Math.ceil(l.base) < 300000 && l.sources.length)).length,
    avgLimitMs: mean(rows.flatMap(r => r.limitMs == null ? [] : [r.limitMs])),
    avgProgressMs: mean(rows.map(r => r.progressMs)),
    avgFirstMs: mean(rows.map(r => r.firstMs)), warmFirstMs: mean(warm.map(r => r.firstMs)),
    avgWallMs: mean(rows.map(r => r.wallMs)), avgWorkerMs: mean(rows.map(r => r.workerMs)),
  }));
  assert.ok(rows.length, 'records/ 没有可推演的 Boss 休整帧');
  assert.equal(failures, 0);
}

// 通过与观战相同的服务接口复核带拐场景与火陈炎龙豁免，避免仅测试脚本内辅助探针。
async function verifyAssistExamples() {
  for (const [stamp, name] of [['2026-12-17_21-23-38', '锏'], ['2026-12-05_17-49-21', '赤刃明霄陈']]) {
    const entry = listPrivateRecords().find(r => r.name.startsWith(stamp));
    if (!entry) continue;
    svc.reset();
    const engine = lastPrep(entry.file, [15]).next().value;
    const snap = engine.buildSimSnapshot({ seat: 4 });
    const run = await predict(() => svc.runManual(engine, { force: true, seat: 4 }));
    const result = verify(run, snap);
    const limits = result.limits.filter(l => l.name === name);
    console.log(JSON.stringify({ stamp, name, limitMs: run.limitMs, limits }));
    if (name === '锏') {
      const assisted = limits.find(l => l.cause === 'assisted');
      assert.ok(assisted && assisted.count && Math.ceil(assisted.base) < 300000);
      assert.ok(assisted.sources.includes('魔王 S2 鼓舞'));
      assert.ok(assisted.sources.some(label => label.includes('谢拉格挂冰')));
    } else {
      // 赤刃明霄陈炎龙剑气（chen3:wave）已明确豁免，不应在限伤表中出现。
      assert.equal(limits.some(l => l.snapshot?.damage?.tags?.includes?.('chen3:wave')), false);
    }
  }
}

async function scanTeam() {
  const { loadSimModules, createSpecBuilder, versionToSpId } = await import('./sim-spec-builder.mjs');
  const { createBossProbe } = await import('./boss-probe.mjs');
  const { runBossPrediction } = await import('./sim-boss.mjs');
  const mods = await loadSimModules(opts.spRoot);
  const builder = createSpecBuilder(mods);
  const versions = new Map();
  let fights = 0, seats = 0, alerts = 0, capped = 0;
  for (const { file, name } of listPrivateRecords()) {
    for (const engine of lastPrep(file, [14, 15])) {
      const snap = engine.buildSimSnapshot();
      if (!snap?.boss) continue;
      const spVersion = versionToSpId(snap.gameVersion);
      if (!versions.has(spVersion)) {
        const raw = mods.getVersionData(spVersion);
        versions.set(spVersion, { spVersion, raw, ds: new mods.DataSource(raw), gds: new Map() });
      }
      const ctx = versions.get(spVersion);
      const start = performance.now();
      const probes = new Map();
      for (const s of [snap, ...snap.teammates]) {
        const pid = 'seat-' + s.seat;
        const record = {};
        record.probe = createBossProbe(mods, ctx.raw, pid, () => { record.first ??= rounded(performance.now() - start); });
        probes.set(pid, record);
      }
      let seed = 0;
      const observed = { ...mods, createBattleFromSpec(...args) {
        const battle = mods.createBattleFromSpec(...args);
        const bySeat = new Map();
        for (const [pid, { probe }] of probes) {
          probe.attach(battle, pid, seed + 1);
          bySeat.set(pid, battle.bossHitProbe);
        }
        battle.bossHitProbe = {
          factor(...f) { for (const p of bySeat.values()) p.factor(...f); },
          hit(ctx, ...rest) { bySeat.get((ctx.credit ?? ctx.source)?.ownerId)?.hit(ctx, ...rest); },
        };
        return battle;
      } };
      const result = await runBossPrediction(snap, ctx, observed, builder, { onResult: () => seed++ });
      assert.equal(result.errors, 0);
      fights++;
      for (const [pid, { probe, first }] of probes) {
        seats++;
        assert.equal(probe.failures, 0);
        const limits = probe.rows();
        if (!limits.length) continue;
        alerts++;
        if (limits.some(row => row.count)) capped++;
        console.log(JSON.stringify({ key: name.slice(0, 19), round: snap.round, pid, first, limits }));
      }
    }
  }
  console.log(JSON.stringify({ fights, seats, alerts, capped }));
}

try {
  if (process.argv.includes('--team-scan')) await scanTeam();
  else if (process.argv.includes('--batch')) {
    await verifyAssistExamples();
    await batch();
  }
  else await regression();
} finally {
  svc.dispose();
}
