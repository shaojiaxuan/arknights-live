// Exercise the actual worker and builtin data without local recordings.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { SimService, SimWorkerHostClient, resolveSimIdlePolicy } = require('../dist/main/sim-service');
const { ComputeRegistry } = require('../dist/main/plugins/compute');

const builtinRoot = path.resolve(__dirname, '../vendor/stronghold-sim');
const hostScript = path.resolve(__dirname, 'sim-worker-host.mjs');
const snapshot = {
  gameVersion: 'V3_1_1', modeId: 'mode_single_20', mapId: 'act3autochess_m03',
  seat: 1, isSelf: true, round: 1, currentRound: 1, phase: 'prep', isFutureWave: false,
  board: [{ uid: 1, chessId: 'chess_char_1_18_a', x: 2, y: 9, dir: 1, items: [] }],
  waveActions: [{ id: 'enemy_1007_slime', count: 2, index: 0 }],
};

function run(host, input) {
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => reject(new Error('worker timed out')), 20000);
    host.run({
      id: host.nextId(), priority: 'high', snapshot: input, seeds: 4, seedOffset: 0,
      result: result => { clearTimeout(timeout); resolve(result); },
      error: error => { clearTimeout(timeout); reject(new Error(error)); },
    });
  });
}

async function test() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-sim-fallback-'));
  const logs = [], changes = [];
  fs.mkdirSync(path.join(tmp, 'server'));
  fs.writeFileSync(path.join(tmp, 'server', 'data.js'), ''); // passes discovery but missing modules
  const host = new SimWorkerHostClient({
    hostScript, spRoot: tmp, builtinRoot,
    onFallback: root => changes.push(root),
    onLog: (level, message, meta) => logs.push({ level, message, meta }),
  });
  try {
    const cancelled = host.nextId();
    host.run({
      id: cancelled, priority: 'low', snapshot, seeds: 4, seedOffset: 0,
      result: () => assert.fail('cancelled result'), error: () => assert.fail('cancelled error'),
    });
    host.cancel(cancelled);
    const [first, second] = await Promise.all([run(host, snapshot), run(host, snapshot)]);
    for (const result of [first, second]) {
      assert.equal(result.round, 1);
      assert.equal(result.seeds, 4);
      assert.equal(result.errors, 0);
      assert.equal(result.scheduledCount, 2);
    }
    assert.deepEqual(changes, [builtinRoot]);
    const failure = logs.find(l => l.message === 'worker failed');
    assert.equal(failure.meta.root, tmp);
    assert.match(failure.meta.reason, /ERR_MODULE_NOT_FOUND|Cannot find module/);
    assert(logs.some(l => l.message === 'worker ready' && l.meta.root === builtinRoot));
    await assert.rejects(run(host, { ...snapshot, mapId: 'missing-stage' }), /未知地图/);
    assert(logs.some(l => l.message === 'simulation failed' && l.meta.round === 1));
    assert.deepEqual(changes, [builtinRoot], 'builtin failure must not loop');
    assert.equal((await run(host, snapshot)).errors, 0);
    assert(!JSON.stringify(logs).includes('chess_char_'), 'no snapshot in logs');
    console.log('PASS external load failure, builtin retry, cancellation, queue, error log and recovery');
  } finally {
    host.dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

async function testSimServiceErrorIsolationAndThrottle() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-sim-err-'));
  let now = 100_000;
  let nextWireId = 1;
  let behavior = 'ok';
  const calls = [];
  const states = [];
  const fakeHost = {
    ready: true,
    nextId: () => nextWireId++,
    cancel: () => {},
    dispose: () => {},
    run: (job) => {
      calls.push({ round: job.snapshot.round, seat: job.snapshot.seat, x: job.snapshot.board[0]?.x, seeds: job.seeds, seedOffset: job.seedOffset });
      const mode = typeof behavior === 'function' ? behavior(job) : behavior;
      queueMicrotask(() => {
        if (mode === 'error') {
          job.error('模拟推演异常');
          return;
        }
        const leaks = typeof mode === 'number' ? mode : 0;
        const result = {
          round: job.snapshot.round,
          currentRound: job.snapshot.currentRound,
          isFutureWave: job.snapshot.isFutureWave,
          seat: job.snapshot.seat,
          isSelf: job.snapshot.isSelf,
          seeds: job.seeds,
          errors: 0,
          scheduledCount: 2,
          leakProb: leaks > 0 ? 1 : 0,
          meanLeaks: leaks,
          minLeaks: leaks,
          maxLeaks: leaks,
          meanKills: 2 - leaks,
          meanTime: 10,
          topLeaked: [],
          unitStats: [],
          layerGains: [],
          actualBattle: null,
        };
        const raw = {
          seeds: job.seeds,
          leaksList: Array(job.seeds).fill(leaks),
          killsSum: (2 - leaks) * job.seeds,
          timeSum: 10 * job.seeds,
          leakCounts: {},
          leakRuns: {},
          unitDmg: {},
          unitKills: {},
          unitDead: {},
          layerSums: {},
        };
        job.result(result, raw);
      });
    },
  };

  let curRound = 1;
  let curBoardX = 2;
  let viewingSeat = 1;
  const makeSnap = (seat = viewingSeat) => ({
    ...snapshot,
    round: curRound,
    currentRound: curRound,
    seat,
    isSelf: seat === 1,
    board: [{ uid: 1, chessId: 'chess_char_1_18_a', x: curBoardX, y: 9, dir: 1, items: [] }],
    bench: [],
    bonds: [],
    summons: [],
    cmdUses: [],
    pickedBuffChoices: [],
  });
  const fakeEngine = {
    seatUsed: 1,
    get current() {
      return {
        round: curRound,
        phase: 'prep',
        mapId: 'act3autochess_m03',
        mySeat: 1,
        viewingSeat,
        players: [{ seat: 1 }, { seat: 2 }],
        battle: null,
      };
    },
    buildSimSnapshot: (opts) => makeSnap(opts?.seat ?? viewingSeat),
  };

  const svc = new SimService({
    hostScript,
    spRoot: builtinRoot,
    prefsFile: path.join(tmp, 'sim-prefs.json'),
    sharedHost: fakeHost,
    writePrefs: false,
    now: () => now,
    errorRetryBackoffMs: [10_000, 30_000],
    onChange: (st) => states.push(st),
  });

  const flush = () => new Promise((r) => setTimeout(r, 15));
  try {
    // 1) 阵容 A 成功算出 0 漏
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(svc.current.status, 'ready');
    assert.equal(svc.current.result?.meanLeaks, 0);
    assert.equal(svc.current.stale, false);

    // 2) 同一阵容 A 追加采样失败：保留 A 的有效结果并标 error，手动重试后恢复并追加采样
    behavior = 'error';
    svc.runManual(fakeEngine, { force: true });
    await flush();
    assert.equal(svc.current.status, 'error');
    assert.equal(svc.current.result?.meanLeaks, 0, '同一阵容追加采样失败应保留当前阵容已有结果');
    assert.equal(svc.current.stale, false);
    assert.match(svc.current.error, /模拟推演异常/);

    behavior = 0;
    svc.runManual(fakeEngine, { force: true });
    await flush();
    assert.equal(svc.current.status, 'ready');
    assert.equal(svc.current.result?.seeds, 20, '追加采样重试成功后应累加样本');
    assert.equal(svc.current.error, '');

    // 3) 换阵到 B 后推演失败：必须清空 A 的旧 0 漏结果，不得误导玩家
    curBoardX = 3;
    behavior = 'error';
    states.length = 0;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    assert.equal(states[0]?.status, 'running');
    assert.equal(states[0]?.stale, true, '换阵计算期间可暂留旧值并标记 stale');
    await flush();
    assert.equal(svc.current.status, 'error');
    assert.equal(svc.current.result, null, '换阵重算失败后必须隐藏旧阵容预测');
    assert.equal(svc.current.stale, false);
    assert.match(svc.current.error, /模拟推演异常/);

    // 4) 同阵容 B 持续报错 + 60ms 心跳轰炸：应按退避限频，第 3 次失败后停止自动重试
    const callsAfterFirstFail = calls.length;
    for (let i = 0; i < 15; i++) {
      now += 60;
      svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    }
    await flush();
    assert.equal(calls.length, callsAfterFirstFail, '退避窗口内相同失败阵容不得自动重算');

    // 跨过第 1 段退避（10s）后允许 1 次自动重试；再失败则进入第 2 段退避（30s）
    now += 10_000;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(calls.length, callsAfterFirstFail + 1, '超过 10s 退避后允许第 1 次自动重试');

    now += 15_000;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(calls.length, callsAfterFirstFail + 1, '第 2 段 30s 退避内不得重算');

    now += 20_000;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(calls.length, callsAfterFirstFail + 2, '超过 30s 退避后允许最后 1 次自动重试');

    now += 100_000;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(calls.length, callsAfterFirstFail + 2, '连续失败达到上限后停止自动重试');

    // 5) 手动重试立即绕过退避并恢复新预测
    behavior = 2;
    svc.runManual(fakeEngine, { force: true });
    await flush();
    assert.equal(svc.current.status, 'ready');
    assert.equal(svc.current.result?.meanLeaks, 2);
    assert.equal(svc.current.error, '');

    // 6) 切换队友视角失败时清空旧结果，重试成功恢复；换阵/进入下一回合立即清除退避
    viewingSeat = 2;
    behavior = 'error';
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(svc.current.status, 'error');
    assert.equal(svc.current.seat, 2);
    assert.equal(svc.current.isSelf, false);
    assert.equal(svc.current.result, null, '切换队友视角失败不得残留自己或旧预测');

    behavior = 1;
    svc.runManual(fakeEngine, { seat: 2, force: true });
    await flush();
    assert.equal(svc.current.status, 'ready');
    assert.equal(svc.current.result?.seat, 2);
    assert.equal(svc.current.result?.meanLeaks, 1);

    // 换阵与切回合均立即解除失败退避
    viewingSeat = 1;
    curBoardX = 4;
    behavior = 'error';
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(svc.current.status, 'error');

    curRound = 2;
    behavior = 0;
    svc.onEngineUpdate(fakeEngine, fakeEngine.current, { listening: true, playing: false, immediate: true });
    await flush();
    assert.equal(svc.current.status, 'ready');
    assert.equal(svc.current.round, 2);
    assert.equal(svc.current.result?.meanLeaks, 0);

    console.log('PASS lineup-change error isolation, append-error preservation, teammate failure, and retry backoff');
  } finally {
    svc.dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

async function waitForCondition(predicate, timeoutMs = 4000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) return true;
    await new Promise((r) => setTimeout(r, 25));
  }
  return predicate();
}

async function waitForPidExit(pid, timeoutMs = 4000) {
  return waitForCondition(() => {
    try {
      process.kill(pid, 0);
      return false;
    } catch (err) {
      return Boolean(err && err.code === 'ESRCH');
    }
  }, timeoutMs);
}

async function testSimHostIdleLifecycle() {
  // 1) 纯业务策略状态矩阵校验
  assert.equal(resolveSimIdlePolicy({
    enabled: false, liveListening: true, livePlaying: true, overlayAttached: true, overlayPreview: true, replayVisible: true,
  }), 'disabled');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: true, livePlaying: true, overlayAttached: false, overlayPreview: false, replayVisible: false,
  }), 'match-active');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: true, livePlaying: false, overlayAttached: false, overlayPreview: false, replayVisible: true,
  }), 'replay-active', '游戏已关闭但在回放页时不得按待机短超时回收');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: false, livePlaying: false, overlayAttached: false, overlayPreview: true, replayVisible: false,
  }), 'replay-active');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: true, livePlaying: false, overlayAttached: true, overlayPreview: false, replayVisible: false,
  }), 'between-matches');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: true, livePlaying: false, overlayAttached: false, overlayPreview: false, replayVisible: false,
  }), 'standby', '游戏窗口消失且无回放时应进入待机回收态');
  assert.equal(resolveSimIdlePolicy({
    enabled: true, liveListening: false, livePlaying: false, overlayAttached: false, overlayPreview: false, replayVisible: false,
  }), 'standby');

  // 1.5) ComputeRegistry 必须将 setIdlePolicy 同步给主宿主及懒创建的 exact 宿主
  {
    const hostPolicies = [];
    const exactPolicies = [];
    const stub = (bucket) => ({
      ready: true,
      nextId: () => 1,
      run: () => {},
      cancel: () => {},
      dispose: () => {},
      setIdlePolicy: (p) => bucket.push(p),
    });
    const reg = new ComputeRegistry(stub(hostPolicies), { createExact: () => stub(exactPolicies) });
    reg.setIdlePolicy('standby');
    assert.deepEqual(hostPolicies, ['standby']);
    assert.deepEqual(exactPolicies, []);
    void reg.builtin;
    assert.deepEqual(exactPolicies, ['standby'], '懒创建的 exact 宿主应立即继承当前空闲策略');
    reg.setIdlePolicy('match-active');
    assert.deepEqual(hostPolicies, ['standby', 'match-active']);
    assert.deepEqual(exactPolicies, ['standby', 'match-active']);
    reg.dispose();
  }

  // 2) 真实子进程空闲回收、不误计崩溃次数、在途保护与自动冷启恢复
  const logs = [];
  const host = new SimWorkerHostClient({
    hostScript,
    spRoot: builtinRoot,
    idleTimeouts: {
      'match-active': null,
      'replay-active': 800,
      'between-matches': 500,
      standby: 250,
      disabled: 60,
    },
    onLog: (level, message, meta) => logs.push({ level, message, meta }),
  });

  try {
    // a) match-active 永不空闲退出
    host.setIdlePolicy('match-active');
    const r1 = await run(host, snapshot);
    assert.equal(r1.errors, 0);
    const pid1 = host.pid;
    assert.ok(pid1, '首次推演后应存在子进程 PID');
    await new Promise((r) => setTimeout(r, 320));
    assert.equal(host.running, true, '对局中不得空闲回收推演进程');
    assert.equal(host.pid, pid1);

    // b) 切到 standby 后按宽限自动优雅退出，且系统进程确实退出、不报 worker failed
    host.setIdlePolicy('standby');
    assert.equal(await waitForCondition(() => !host.running, 2500), true, '进入待机并超过宽限后应回收子进程');
    assert.equal(host.ready, false);
    assert.equal(await waitForPidExit(pid1), true, '旧推演子进程应已真正退出');
    assert.ok(logs.some((l) => l.message === 'worker idle shutdown' && l.meta?.policy === 'standby'));
    assert.equal(logs.some((l) => l.message === 'worker failed'), false, '空闲退出不得误判为崩溃');

    // c) 切到 standby 并在宽限前切回 match-active：应取消回收，保持同一 PID
    host.setIdlePolicy('between-matches');
    const r2 = await run(host, snapshot);
    assert.equal(r2.errors, 0);
    const pid2 = host.pid;
    assert.ok(pid2, '回收后再次推演应自动拉起新子进程');
    host.setIdlePolicy('standby');
    await new Promise((r) => setTimeout(r, 50));
    host.setIdlePolicy('match-active');
    await new Promise((r) => setTimeout(r, 320));
    assert.equal(host.running, true, '宽限内重新进入对局应取消空闲回收');
    assert.equal(host.pid, pid2);

    // d) 在途任务保护：任务运行中切到 disabled (60ms)，不得中断在途任务；完成后才回收
    host.setIdlePolicy('match-active');
    const inflightPromise = run(host, snapshot);
    host.setIdlePolicy('disabled');
    const r3 = await inflightPromise;
    assert.equal(r3.errors, 0, '在途推演任务不得因策略切换被中断');
    assert.equal(await waitForCondition(() => !host.running, 2500), true, '在途任务结束后应按 disabled 宽限回收');
    assert.equal(await waitForPidExit(pid2), true);

    // e) 连续 4 轮回收 + 重启（大于崩溃上限 3），确认不触发重启次数熔断
    host.setIdlePolicy('disabled');
    const startsBefore = logs.filter((l) => l.message === 'worker starting').length;
    for (let cycle = 0; cycle < 4; cycle++) {
      const res = await run(host, snapshot);
      assert.equal(res.errors, 0);
      const curPid = host.pid;
      assert.ok(curPid);
      assert.equal(await waitForCondition(() => !host.running, 2500), true);
      assert.equal(await waitForPidExit(curPid), true);
    }
    const startsAfter = logs.filter((l) => l.message === 'worker starting').length;
    assert.equal(startsAfter - startsBefore, 4, '应完成 4 轮完整冷启拉起');
    assert.equal(logs.some((l) => l.message === 'worker failed'), false);
    assert.equal(logs.some((l) => l.message === 'worker restart limit reached'), false);
    console.log('PASS SimWorkerHostClient & ComputeRegistry lifecycle idle shutdown, in-flight safety, and multi-cycle respawn');
  } finally {
    host.dispose(true);
  }
}

test()
  .then(() => testSimServiceErrorIsolationAndThrottle())
  .then(() => testSimHostIdleLifecycle())
  .catch(e => { console.error(e); process.exitCode = 1; });
