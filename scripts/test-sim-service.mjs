/**
 * 端到端测试 SimService + LiveEngine.buildSimSnapshot + sim-worker-host.mjs：
 *   1. V3_1_1 (2026-12-05) 本机当前回合推演、预告下一回合 (303) 预演、队友视角推演
 *   2. 同一常驻子进程内跨版本切换至 V3_1 (2026-11-26_21-17) 推演
 *   3. 中途取消旧任务并仅保留最新代际结果
 *   4. 正常 dispose 关闭子进程无残留
 */

import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import {
  computeScaleFromEnemyEffects,
  createSpecBuilder,
  resolveEnemyScaleForSnapshot,
  loadSimModules,
} from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { readRecord } = require(path.join(ROOT, 'dist/engine/record.js'));
const { loadChessData } = require(path.join(ROOT, 'dist/engine/chess.js'));
const { resolveChessData } = require(path.join(ROOT, 'dist/engine/version.js'));
const { LiveEngine, detectSeat, extractEnemyEffectTokens } = require(path.join(ROOT, 'dist/engine/engine.js'));
const { parseGamePhase } = require(path.join(ROOT, 'dist/engine/parsers.js'));
const { SimService, SimWorkerHostClient } = require(path.join(ROOT, 'dist/main/sim-service.js'));
const {
  isPrivateArchiveRequired,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require(path.join(ROOT, 'scripts/record-helper.js'));

const spRoot = [
  process.env.SP_ROOT,
  path.join(ROOT, 'vendor', 'stronghold-sim'),
  path.resolve(ROOT, '..', 'Stronghold-Protocol'),
  path.resolve(ROOT, '..', 'arknights', 'Stronghold-Protocol'),
].find((d) => d && fs.existsSync(path.join(d, 'server', 'data.js'))) || path.join(ROOT, 'vendor', 'stronghold-sim');
const tmpPrefs = path.join(os.tmpdir(), `ak-sim-test-${Date.now()}.json`);

const chess = loadChessData(ROOT);

function advanceToRoundBattleStart(filePath, targetRound) {
  const rec = readRecord(filePath);
  const seat = detectSeat(rec.frames) ?? rec.header.seat;
  const eng = new LiveEngine(resolveChessData(chess, rec), seat, true);
  for (const fr of rec.frames) {
    eng.push(fr);
    if (fr.dir === 's2c' && fr.msg === 302) {
      const sig = parseGamePhase(fr.data);
      if (sig?.round === targetRound && sig.phase === 'battle') break;
    }
  }
  return eng;
}

function waitReady(svc, timeoutMs = 20000) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Timeout waiting for sim ready (status=${svc.current.status}, err=${svc.current.error})`)), timeoutMs);
    const prev = onStateHook;
    onStateHook = (st) => {
      if (prev) prev(st);
      if (st.status === 'ready') { clearTimeout(timer); onStateHook = prev; resolve(st); }
      else if (st.status === 'error') { clearTimeout(timer); onStateHook = prev; reject(new Error(st.error)); }
    };
  });
}

let onStateHook = null;
const svc = new SimService({
  hostScript: path.join(ROOT, 'scripts', 'sim-worker-host.mjs'),
  spRoot,
  prefsFile: tmpPrefs,
  nodeExecPath: process.execPath,
  onChange: (st) => { if (onStateHook) onStateHook(st); },
});

try {
  assert.equal(svc.current.available, true, 'Stronghold-Protocol must be available');

  const priv1205 = tryResolvePrivateRecord('2026-12-05_17-49-21');
  const v311Path = priv1205 || resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl');
  const priv1126 = tryResolvePrivateRecord('2026-11-26_21-17-00');
  const v31Path = priv1126 || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl');
  const teammateSeat = priv1205 ? 1 : 2;

  // 1) V3_1_1 R10 本机（有私有 1205 时走 1205，否则走公开样例 fixture-v3_1_1-multi-full）
  const eng1205 = advanceToRoundBattleStart(v311Path, 10);
  const snap10 = eng1205.buildSimSnapshot();
  assert.ok(snap10, 'R10 snapshot should exist');
  assert.equal(snap10.gameVersion, 'V3_1_1');
  assert.equal(snap10.round, 10);
  assert.equal(snap10.hasLoadouts, true);
  assert.ok(snap10.board.length >= 6, `expected >=6 ops, got ${snap10.board.length}`);
  if (priv1205) {
    assert.ok(snap10.cmdUses.some((u) => u.id === 'aceffect_band_102'), 'should capture aceffect_band_102 c2s:376 use');
  }

  let p = waitReady(svc);
  svc.runManual(eng1205, { seeds: 6, force: true });
  let st = await p;
  console.log('[PASS 1] V3_1_1 R10 self:', `meanLeaks=${st.result.meanLeaks} [${st.result.minLeaks}..${st.result.maxLeaks}] clear=${Math.round(st.result.clearProb * 100)}% ops=${st.result.unitStats.length} (${st.result.elapsedMs}ms)`);
  assert.equal(st.result.errors, 0);
  assert.ok(st.result.unitStats.length >= 6);
  if (priv1205) assert.equal(st.result.diagnosis, null);

  // 2) 同一局预演 R11（303 预告）
  p = waitReady(svc);
  svc.runManual(eng1205, { targetRound: 11, seeds: 6, force: true });
  st = await p;
  console.log('[PASS 2] V3_1_1 R11 future preview:', `meanLeaks=${st.result.meanLeaks} isFuture=${st.result.isFutureWave} (${st.result.elapsedMs}ms)`);
  assert.equal(st.result.round, 11);
  assert.equal(st.result.isFutureWave, true);
  assert.ok(st.result.assumptions.some((a) => a.includes('预演')));

  // 3) 队友视角推演
  p = waitReady(svc);
  svc.runManual(eng1205, { seat: teammateSeat, seeds: 6, force: true });
  st = await p;
  console.log(`[PASS 3] V3_1_1 R10 teammate ${teammateSeat}P:`, `meanLeaks=${st.result.meanLeaks} seat=${st.result.seat} isSelf=${st.result.isSelf} (${st.result.elapsedMs}ms)`);
  assert.equal(st.result.seat, teammateSeat);
  assert.equal(st.result.isSelf, false);

  // 4) 同子进程跨版本切换到 V3_1 R12 + 中途取消测试
  const eng1126 = advanceToRoundBattleStart(v31Path, 12);
  let completedIds = 0;
  onStateHook = (s) => { if (s.status === 'ready') completedIds++; };
  svc.runManual(eng1126, { seeds: 20, force: true }); // 立即被下一条取消
  p = waitReady(svc);
  svc.runManual(eng1126, { seeds: 6, force: true });
  st = await p;
  console.log('[PASS 4] V3_1 R12 cross-version + cancel:', `meanLeaks=${st.result.meanLeaks} seeds=${st.result.seeds} (${st.result.elapsedMs}ms)`);
  assert.equal(st.result.round, 12);
  assert.equal(st.result.seeds, 6, 'cancelled 20-seed job must not overwrite 6-seed job');
  assert.equal(st.result.errors, 0);

  // 5) 回归：60ms 心跳广播不应饿死 180ms 防抖定时器（暂停/步进场景）
  svc.setPreferences({ seeds: 6 });
  svc.reset();
  const engR10Prep = (() => {
    const rec = readRecord(v311Path);
    const seat = detectSeat(rec.frames) ?? rec.header.seat;
    const eng = new LiveEngine(resolveChessData(chess, rec), seat, true);
    for (const fr of rec.frames) {
      eng.push(fr);
      if (eng.current.round === 10 && eng.current.phase === 'prep' && eng.current.board.length >= 6) break;
    }
    return eng;
  })();
  p = waitReady(svc, 10000);
  const heartbeat = setInterval(() => {
    svc.onEngineUpdate(engR10Prep, engR10Prep.snapshot(), { listening: false, playing: false });
  }, 60);
  try {
    svc.onEngineUpdate(engR10Prep, engR10Prep.snapshot(), { listening: false, playing: false });
    st = await p;
  } finally {
    clearInterval(heartbeat);
  }
  console.log('[PASS 5] 60ms heartbeat debounce non-starvation:', `round=${st.result.round} meanLeaks=${st.result.meanLeaks} (${st.result.elapsedMs}ms)`);
  assert.equal(st.result.round, 10);

  // 6) 回归：进度跳转 (immediate: true) 即使 playing=true 也立即算一次，且保留选中的队友视角
  svc.setViewTarget(eng1205, { seat: teammateSeat, run: false });
  svc.reset({ preserveView: true });
  p = waitReady(svc);
  svc.onEngineUpdate(eng1205, eng1205.snapshot(), { listening: false, playing: true, immediate: true });
  st = await p;
  console.log('[PASS 6] seek immediate + preserve teammate seat:', `round=${st.result.round} seat=${st.result.seat} isSelf=${st.result.isSelf}`);
  assert.equal(st.result.round, 10);
  assert.equal(st.result.seat, teammateSeat, `seek with preserveView should keep teammate ${teammateSeat}P`);
  assert.equal(st.result.isSelf, false);

  // 7) 回归：连续播放 (playing=true) 进入开战瞬间 noteBattleStart 自动触发模拟，并自动回填实绩
  svc.reset({ preserveView: false }); // 切回本机
  const rec1205 = readRecord(v311Path);
  const seat1205 = detectSeat(rec1205.frames) ?? rec1205.header.seat;
  const playEng = new LiveEngine(resolveChessData(chess, rec1205), seat1205, true);
  p = waitReady(svc);
  let battleTriggered = false;
  let battleDone = false;
  for (const fr of rec1205.frames) {
    const prevPhase = playEng.current.phase;
    const prevRound = playEng.current.round;
    playEng.push(fr);
    if (playEng.current.round === 10) {
      if (playEng.current.battle) svc.recordBattleResult(10, playEng.current.battle);
      if (!battleTriggered && playEng.current.phase === 'battle' && (prevPhase !== 'battle' || prevRound !== 10)) {
        battleTriggered = true;
        svc.noteBattleStart(playEng);
        svc.onEngineUpdate(playEng, playEng.snapshot(), { listening: false, playing: true });
      }
      if (battleTriggered && playEng.current.battle && !battleDone) {
        battleDone = true;
        break;
      }
    }
  }
  st = await p;
  console.log('[PASS 7] continuous playback battle-start auto-sim + actualBattle:', `round=${st.result.round} pred=${st.result.meanLeaks} actual=${JSON.stringify(st.result.actualBattle)}`);
  assert.equal(battleTriggered, true);
  assert.equal(st.result.round, 10);
  assert.equal(st.result.isSelf, true);
  assert.ok(st.result.actualBattle, 'should attach actualBattle when battle finishes');

  // 8) 回归：R5 模拟（私有 1205 时核对鸭爵策略四座位替换怪与归因）
  svc.reset({ preserveView: false });
  const engR5 = advanceToRoundBattleStart(v311Path, 5);
  const snapR5Self = engR5.buildSimSnapshot();
  function checkDuck(result) {
    const summary = result.bountySummary;
    assert.equal(summary.mode, 'duck');
    assert.equal(summary.items[0].kind, 'duck');
    assert.equal(summary.items[0].enemyId, 'enemy_2085_skzjxd_2');
    assert.equal(summary.allCollectProb, summary.items[0].collectProb);
    const duck = result.topLeaked.find(e => e.id === summary.items[0].enemyId);
    assert.equal(summary.allCollectProb, (result.seeds - Math.round(duck.avgCount * result.seeds)) / result.seeds);
    const d = result.diagnosis;
    assert(d.kind && d.summary && d.details.length >= 1 && d.details.length <= 3);
    assert(d.details.some(line => line.includes('圆仔')));
  }
  if (priv1205) {
    assert.equal(snapR5Self.hasExtraEnemiesSync, true);
    assert.deepEqual(snapR5Self.extraEnemies.map((e) => e.id), ['enemy_2085_skzjxd_2'], '3P 本机 R5 应解析到圆仔');
    assert.deepEqual(engR5.buildSimSnapshot({ seat: 1 }).extraEnemies.map((e) => e.id), ['enemy_2034_sythef_2'], '1P R5 应解析到流泪小子');
    assert.deepEqual(engR5.buildSimSnapshot({ seat: 2 }).extraEnemies.map((e) => e.id), ['enemy_2001_duckmi_2'], '2P R5 应解析到鸭爵');
    assert.deepEqual(engR5.buildSimSnapshot({ seat: 4 }).extraEnemies.map((e) => e.id), ['enemy_2002_bearmi_2'], '4P R5 应解析到高普尼克');
  } else {
    skipPrivate('2026-12-05 R5 鸭爵四座位替换怪精确检查');
  }
  p = waitReady(svc);
  svc.runManual(engR5, { seeds: 6, force: true });
  st = await p;
  assert.equal(st.result.errors, 0);
  if (priv1205) {
    console.log('[PASS 8] 1205 R5 Duck Lord (圆仔) sim:', `scheduled=${st.result.scheduledCount} meanLeaks=${st.result.meanLeaks} topLeaked=${st.result.topLeaked.map((e) => e.name).join(',')}`);
    assert.equal(st.result.scheduledCount, 8, '7 常规怪 + 1 圆仔 = 8');
    assert.ok(st.result.topLeaked.some((e) => e.id === 'enemy_2085_skzjxd_2'), '应预测出圆仔漏怪');
    checkDuck(st.result);
  } else {
    console.log('[PASS 8] public fixture R5 sim:', `scheduled=${st.result.scheduledCount} meanLeaks=${st.result.meanLeaks}`);
  }

  // 9) 回归：同阵容多次手动重算应换新种子并累加合并统计（6 -> 12 -> 18 遍），切目标后自动清零重来
  p = waitReady(svc);
  svc.runManual(engR5, { seeds: 6, force: true });
  st = await p;
  assert.equal(st.result.seeds, 12, '第 1 次追加重算应累计到 12 遍');
  p = waitReady(svc);
  svc.runManual(engR5, { seeds: 6, force: true });
  st = await p;
  assert.equal(st.result.seeds, 18, '第 2 次追加重算应累计到 18 遍');
  if (priv1205) checkDuck(st.result);
  console.log('[PASS 9] cumulative manual rerun:', `seeds=${st.result.seeds} meanLeaks=${st.result.meanLeaks} [${st.result.minLeaks}..${st.result.maxLeaks}]`);
  // 切到不同目标（队友）应重置回 6 遍
  p = waitReady(svc);
  svc.runManual(engR5, { seat: teammateSeat, seeds: 6, force: true });
  st = await p;
  assert.equal(st.result.seeds, 6, '切换目标后应重新从 6 遍开始计数');

  // 10) 回归：Mon3tr / 薇薇安娜 / 凛御银灰 / 佩佩 / 阿戈尔 / 跨版本 V3_1 叠层上限精确对齐
  svc.reset({ preserveView: false });
  const verifyCapCase = async (filePath, round, checks) => {
    const label = path.basename(filePath);
    const eng = advanceToRoundBattleStart(filePath, round);
    const pw = waitReady(svc);
    svc.runManual(eng, { seeds: 4, force: true });
    const res = (await pw).result;
    assert.equal(res.errors, 0, `${label} R${round} should have 0 sim errors`);
    for (const u of res.unitLayerStats || []) {
      if (u.cap != null && u.cap > 0) {
        assert.ok(u.avgLayers <= u.cap + 0.05, `${label} R${round} ${u.name} avgLayers(${u.avgLayers}) must not exceed cap(${u.cap})`);
      }
      if (u.capBoosts?.length) {
        const sum = u.capBoosts.reduce((s, b) => s + b.delta, 0);
        assert.equal((u.baseCap ?? 0) + sum, u.cap, `${label} R${round} ${u.name} baseCap + sum(capBoosts) must equal cap`);
        for (const b of u.capBoosts) {
          assert.ok(b.delta > 0 && b.charId && b.charId !== 'char_002_amiya', `${label} R${round} invalid boost meta: ${JSON.stringify(b)}`);
        }
        assert.ok(u.capDetail && u.capDetail.length > 0, `${label} R${round} ${u.name} should carry capDetail`);
      }
    }
    checks(res.unitLayerStats || []);
    return res;
  };

  // 阿戈尔吞噬(reason=bond)与克莱门莎(reason=band)不得污染干员特质叠层（公开样例 fixture-v3_1-multi-full 必跑）
  await verifyCapCase(tryResolvePrivateRecord('2026-11-25_21-23-03') || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl'), 12, (stats) => {
    const sk = stats.find((u) => u.name === '浊心斯卡蒂');
    assert.equal(sk?.cap, 20);
    assert.equal(sk?.avgLayers, 20, '浊心斯卡蒂特质叠层不应混入阿戈尔吞噬层数');
    assert.equal(stats.some((u) => u.name === '水月' || u.name === '克莱门莎'), false, '非特质来源不应出现在不稳定干员特质芯片中');
  });

  const requireOrSkip = (label, filePath) => {
    if (filePath) return true;
    if (isPrivateArchiveRequired()) assert.fail(`缺少维护者私有录包：${label}`);
    skipPrivate(label);
    return false;
  };

  if (requireOrSkip('PASS 10: 2026-12-05 薇薇安娜★+霍尔海雅★上限加成', priv1205)) {
    // 薇薇安娜★ (+14) + 霍尔海雅★ 变形同构体灵巧 (3 盟约)
    await verifyCapCase(priv1205, 13, (stats) => {
      const ho = stats.find((u) => u.name === '霍尔海雅');
      const wa = stats.find((u) => u.name === '华法琳');
      const eb = stats.find((u) => u.name === '黑键');
      assert.equal(ho?.cap, 90, '霍尔海雅★ + 薇薇安娜★(+14) × 3 激活盟约（含变形同构体）上限应为 90');
      assert.equal(ho?.baseCap, 48);
      assert.deepEqual(ho?.capBoosts?.map((b) => [b.name, b.charId, b.elite, b.delta]), [['薇薇安娜', 'char_4098_vvana', true, 42]]);
      assert.equal(wa?.cap, 84, '华法琳★ 授予霍尔海雅★ + 薇薇安娜★(+14) × 3 激活盟约上限应为 84');
      assert.equal(wa?.baseCap, 42);
      assert.equal(wa?.capBoosts?.[0]?.delta, 42);
      assert.equal(eb?.cap, 28, '黑键 + 薇薇安娜★(+14) 上限应为 28');
      assert.equal(eb?.baseCap, 14);
      assert.equal(eb?.capBoosts?.[0]?.delta, 14);
    });
  }
  const priv1121 = tryResolvePrivateRecord('2026-11-21_21-55-46');
  if (requireOrSkip('PASS 10: 2026-11-21 Mon3tr+华法琳★上限加成', priv1121)) {
    // Mon3tr (+30%) + 华法琳★ 授予 3 激活盟约（含变形同构体）
    await verifyCapCase(priv1121, 12, (stats) => {
      const wa = stats.find((u) => u.name === '华法琳');
      assert.equal(wa?.cap, 57, '华法琳★ 受授干员吃 Mon3tr(+30%) → ceil(14×1.3)×3 = 57');
      assert.equal(wa?.baseCap, 42);
      assert.deepEqual(wa?.capBoosts?.map((b) => [b.name, b.charId, b.elite, b.delta, b.detail]), [['Mon3tr', 'char_4179_monstr', false, 15, '+30%']]);
    });
  }
  const priv1212Gol = tryResolvePrivateRecord('2026-12-12_22-47-41');
  if (requireOrSkip('PASS 10: 2026-12-12 凛御银灰+华法琳上限加成', priv1212Gol)) {
    // 凛御银灰 (+75%) + 华法琳 / 华法琳★
    await verifyCapCase(priv1212Gol, 12, (stats) => {
      const waElite = stats.find((u) => u.name === '华法琳' && u.elite);
      const waNorm = stats.find((u) => u.name === '华法琳' && !u.elite);
      assert.equal(waElite?.cap, 50, '华法琳★ 受授干员吃凛御银灰(+75%) → ceil(14×1.75)×2 = 50');
      assert.equal(waElite?.baseCap, 28);
      assert.deepEqual(waElite?.capBoosts?.map((b) => [b.name, b.charId, b.delta, b.detail]), [['凛御银灰', 'char_1045_svash2', 22, '+75%']]);
      assert.equal(waNorm?.cap, 26, '华法琳 受授干员吃凛御银灰(+75%) → ceil(7×1.75)×2 = 26');
      assert.equal(waNorm?.baseCap, 14);
      assert.deepEqual(waNorm?.capBoosts?.map((b) => [b.name, b.charId, b.delta]), [['凛御银灰', 'char_1045_svash2', 12]]);
    });
  }
  const priv1118 = tryResolvePrivateRecord('2026-11-18');
  if (requireOrSkip('PASS 10: 2026-11-18 跨版本 V3_1 佩佩/艾丝黛尔上限', priv1118)) {
    // 跨版本 V3_1：佩佩 b-4 身后双盟约 (9×2 + 9×2 = 36) + 艾丝黛尔 V3_1 正确读取 cap=2（不被 V3_1_1 的 3 污染）
    await verifyCapCase(priv1118, 10, (stats) => {
      const pepes = stats.filter((u) => u.name === '佩佩');
      const est = stats.find((u) => u.name === '艾丝黛尔');
      assert.equal(pepes.length, 2);
      for (const pe of pepes) assert.equal(pe.cap, 36, '佩佩自身双盟约 + 身后双盟约应为 36');
      assert.equal(est?.cap, 2, '跨版本切回 V3_1 时艾丝黛尔上限应为 V3_1 的 2，不得残留 V3_1_1 的 3');
    });
  }
  console.log('[PASS 10] cap modifiers across real records (阿戈尔 + 可用私有录包)');

  // 11) 回归：合成阵容验证 纯烬艾雅法拉 + Mon3tr + 阿米娅(extra_cnt) + 坚雷【正直教官】 + 华法琳缺前置 + 999 满层余量
  const synthBase = advanceToRoundBattleStart(v311Path, 10).buildSimSnapshot();
  const synthOccupied = new Set(['2,4', '2,5', '2,3', '5,3']);
  const synthExcludedChars = new Set(['char_1016_agoat2', 'char_4179_monstr', 'char_4098_vvana', 'char_1045_svash2', 'char_002_amiya', 'char_1037_amiya3', 'char_171_bldsk']);
  const synthSnap = {
    ...synthBase,
    round: 10,
    bandId: 'band_limit',
    commandEffectId: 'aceffect_band_87',
    waveActions: synthBase.waveActions.map((w) => ({ ...w, count: w.count * 4 })),
    // Mon3tr 只乘纯烬艾雅法拉的基础上限，再加正直教官：ceil(20 * 1.3) + 10 = 36
    // 阿米娅 (+1/次)：step=2 -> ceil(36/2)=18 次触发 -> 每盟约 36 + 18 = 54
    // 莱塔尼亚余量 9 + 聚合余量 989 -> 有效总上限 = min(54, 9) + min(54, 989) = 63
    cmdUses: [{ id: 'aceffect_band_87', targetEntityId: 9001 }],
    board: [
      ...synthBase.board.filter((u) => ![424, 540, 286, 538].includes(u.uid) && !synthOccupied.has(`${u.x},${u.y}`) && !synthExcludedChars.has(u.charId)),
      { uid: 9001, chessId: 'chess_char_5_01_a', charId: 'char_1016_agoat2', name: '纯烬艾雅法拉', x: 2, y: 4, dir: 1, items: [] },
      { uid: 9002, chessId: 'chess_char_5_20_a', charId: 'char_4179_monstr', name: 'Mon3tr', x: 2, y: 5, dir: 1, items: [] },
      { uid: 9003, chessId: 'chess_char_5_26_a', charId: 'char_002_amiya', name: '阿米娅', x: 2, y: 3, dir: 1, items: [] },
      { uid: 9004, chessId: 'chess_char_4_26_a', charId: 'char_171_bldsk', name: '华法琳', x: 5, y: 3, dir: 0, items: [] }, // 朝上身前无人 → 缺前置 0/7
    ],
    bonds: [
      ...synthBase.bonds.filter((b) => b.id !== 'lethaniaShip' && b.id !== 'docShip'),
      { id: 'lethaniaShip', count: 6, active: true, layers: 990 },
      { id: 'docShip', count: 4, active: true, layers: 10 },
    ],
  };
  const fakeEng = {
    seatUsed: synthSnap.seat,
    current: { round: 10, mapId: synthSnap.mapId, phase: 'prep', players: [], board: synthSnap.board },
    buildSimSnapshot: () => synthSnap,
  };
  svc.reset({ preserveView: false });
  p = waitReady(svc);
  svc.runManual(fakeEng, { seeds: 4, force: true });
  st = await p;
  const eyjaStat = (st.result.unitLayerStats || []).find((u) => u.uid === 9001);
  const warfStat = (st.result.unitLayerStats || []).find((u) => u.uid === 9004);
  assert.equal(eyjaStat?.cap, 63, '纯烬艾雅法拉 + 正直教官(+10) + Mon3tr(+30%) + 阿米娅(+1) + 莱塔尼亚990余量9 应得上限 63');
  assert.equal(eyjaStat?.baseCap, 29, '999 余量截断后基础上限应为 9 + 20 = 29');
  assert.deepEqual(
    eyjaStat?.capBonds,
    [
      { id: 'docShip', name: '聚合', cap: 54 },
      { id: 'lethaniaShip', name: '莱塔尼亚', cap: 9 },
    ],
    '经 SimService buildResultFromAccumulator 后应完整保留多盟约分计 capBonds',
  );
  assert.deepEqual(
    eyjaStat?.capBoosts?.map((b) => [b.kind, b.name, b.charId, b.elite, b.delta]),
    [
      ['bondstackmax', 'Mon3tr', 'char_4179_monstr', false, 6],
      ['command', '坚雷·正直教官', 'char_260_durnar', false, 10],
      ['extra', '阿米娅', 'char_1037_amiya3', false, 18],
    ],
    '纯烬艾雅法拉应完整拆解三源上限加成且使用坚雷头像 char_260_durnar 与医疗阿米娅头像 char_1037_amiya3',
  );
  assert.ok(eyjaStat?.capDetail?.includes('受999上限截断') && eyjaStat?.capDetail?.includes('坚雷·正直教官'), 'capDetail 应包含 999 截断与坚雷拆解');
  assert.equal(eyjaStat?.avgLayers, 63, '实战满触应精确打满 63/63（聚合+54 + 莱塔尼亚+9）');
  assert.equal(warfStat?.cap, 7, '华法琳身前无人应保留基准上限 7');
  assert.equal(warfStat?.trigger, '缺前置', '华法琳身前无人应标记缺前置');
  console.log('[PASS 11] synthetic caps (正直教官 + Mon3tr + 阿米娅 extra_cnt + 999 room + 华法琳缺前置):', `eyja=${eyjaStat.avgLayers}/${eyjaStat.cap} warf=${warfStat.avgLayers}/${warfStat.cap}(${warfStat.trigger})`);

  // 12) 同一敌人不同收益条件 + 鸭爵，正式目标联合概率按种子汇总（公开样例合成鸭爵亦始终运行）
  {
    const duckExtra = priv1205
      ? snapR5Self.extraEnemies
      : [...(snapR5Self.extraEnemies || []), { id: 'enemy_2085_skzjxd_2', count: 1, reward: 2, effectInstId: 19 }];
    const mixed = {
      ...snapR5Self,
      hasExtraEnemiesSync: true,
      bounties: ['enemyeffect_2', 'enemyeffect_3_2'],
      extraEnemies: [...duckExtra,
        { id: 'enemy_1041_lazerd_2', count: 1, reward: 2, effectInstId: 20 },
        { id: 'enemy_1041_lazerd_2', count: 2, reward: 2, effectInstId: 21 }],
    };
    svc.reset({ preserveView: false });
    const mixedEngine = { ...fakeEng, current: engR5.current, buildSimSnapshot: () => mixed };
    for (const expectedSeeds of [6, 12]) {
      p = waitReady(svc);
      svc.runManual(mixedEngine, { seeds: 6, force: true });
      const result = (await p).result;
      const summary = result.bountySummary;
      assert.equal(result.seeds, expectedSeeds);
      assert.equal(summary.mode, 'bounty');
      assert.deepEqual(summary.items.map(b => b.kind), ['duck', 'bounty', 'perfect']);
      const perfect = Math.round(result.clearProb * result.seeds) / result.seeds;
      assert.equal(summary.items[2].collectProb, perfect);
      assert.equal(summary.allCollectProb, perfect);
    }
    const appended = svc.current.result.bountySummary;
    svc.reset({ preserveView: false });
    p = waitReady(svc);
    svc.runManual(mixedEngine, { seeds: 12, force: true });
    assert.deepEqual((await p).result.bountySummary, appended, '6+6 与单次 12 种子的各项概率应完全一致');
    console.log('[PASS 12] mixed bounty / perfect / duck');
  }

  // 13) 终版作战推演归因口径验证（单路图公开样例必跑；其余私有场景存在 records/ 时全量验证）
  const VALID_KINDS = new Set(['timeout', 'backline', 'burst', 'healing', 'control', 'leak', 'air']);
  const runDiagCase = async (filePath, round, seedNumber) => {
    const label = path.basename(filePath);
    svc.reset({ preserveView: false });
    const eng = advanceToRoundBattleStart(filePath, round);
    let res;
    if (seedNumber != null) {
      // 同一阵容可能有多种倒地或失阻路径。用 worker 的单种子请求固定要验证的路径。
      res = await new Promise((resolve, reject) => svc.host.run({
        id: svc.host.nextId(), priority: 'high', snapshot: eng.buildSimSnapshot(),
        seeds: 1, seedOffset: seedNumber - 1, result: resolve, error: reject,
      }));
      assert.equal(res.seeds, 1);
    } else {
      const pw = waitReady(svc);
      svc.runManual(eng, { seeds: 4, force: true });
      res = (await pw).result;
    }
    assert.equal(res.errors, 0);
    assert.ok(res.diagnosis, `${label} R${round} 应产出归因`);
    const d = res.diagnosis;
    assert.ok(VALID_KINDS.has(d.kind), `${label} R${round} 非法根因类型: ${d.kind}`);
    assert.ok(d.summary && d.details.length >= 1 && d.details.length <= 3, `${label} R${round} 归因结构异常`);
    assert.ok(!d.summary.includes('悬赏未刷新') && !d.summary.includes('超时未刷新'), '不应再输出超时未刷新悬赏');
    return d;
  };

  // m06 单路图（公开样例 fixture-v3_1-multi-full 必跑）
  const dSingle = await runDiagCase(tryResolvePrivateRecord('2026-11-25_21-23-03') || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl'), 3);
  assert.equal(dSingle.kind, 'leak');
  assert.equal(dSingle.lane, null, `m06 单路图不应标注上下路，实际 lane=${dSingle.lane}`);
  assert.ok(!/^[上下]路/.test(dSingle.summary), dSingle.summary);

  const priv1126Mech = tryResolvePrivateRecord('2026-11-26_20-46-06');
  const priv1212Gav = tryResolvePrivateRecord('2026-12-12_21-43-24');
  if (requireOrSkip('PASS 13: 2026-11-18 归因（burst/healing/squeeze-leak）', priv1118)) {
    const dFront = await runDiagCase(priv1118, 7, 2);
    assert.equal(dFront.kind, 'healing', dFront.summary);
    assert.ok(dFront.summary.includes('折桠') && dFront.details.some(line => line.includes('扛伤')), dFront.summary);
    const dBurst = await runDiagCase(priv1118, 7, 1);
    assert.equal(dBurst.kind, 'burst', `R7 折桠接敌后迅速倒地应判 burst，实际 ${dBurst.kind}: ${dBurst.summary}`);
    assert.equal(dBurst.lane, '下路');
    assert.ok(dBurst.summary.startsWith('下路前排被秒杀'), dBurst.summary);
    assert.ok(dBurst.summary.includes('折桠') && dBurst.details.some(line => line.includes('接敌')), dBurst.summary);

    const dHeal = await runDiagCase(priv1118, 5);
    assert.equal(dHeal.kind, 'healing', `R5 长线扛伤倒地应判 healing，实际 ${dHeal.kind}: ${dHeal.summary}`);
    assert.equal(dHeal.lane, '下路');
    assert.ok(dHeal.summary.startsWith('下路奶量不足'), dHeal.summary);

    const dSqueeze = await runDiagCase(priv1118, 9);
    assert.equal(dSqueeze.kind, 'leak', `R9 满阻挡挤过应判 leak，实际 ${dSqueeze.kind}: ${dSqueeze.summary}`);
    assert.equal(dSqueeze.lane, '下路');
    assert.ok(dSqueeze.summary.startsWith('下路漏怪'), dSqueeze.summary);
    assert.ok(dSqueeze.details.some((line) => line.includes('满阻挡')), dSqueeze.details.join(' | '));
  }
  if (requireOrSkip('PASS 13: 2026-11-26 Mechanist 归因（Saria/backline）', priv1126Mech)) {
    const dSaria = await runDiagCase(priv1126Mech, 11);
    assert.equal(dSaria.kind, 'healing', dSaria.summary);
    assert.equal(dSaria.lane, '下路');
    assert.ok(dSaria.summary.includes('塞雷娅') && dSaria.details.some(line => line.includes('扛伤')), dSaria.summary);

    const dBack = await runDiagCase(priv1126Mech, 9, 3);
    assert.equal(dBack.kind, 'backline', `R9 核心输出水灯心先倒应判 backline，实际 ${dBack.kind}: ${dBack.summary}`);
    assert.ok(dBack.summary.includes('后排先倒'), dBack.summary);
    assert.ok(dBack.details.some((line) => line.includes('核心输出') && (line.includes('远程') || line.includes('近战'))), dBack.details.join(' | '));

    const dR12 = await runDiagCase(priv1126Mech, 12);
    assert.ok(!(dR12.kind === 'backline' && dR12.summary.includes('塞雷娅')), `R12 奶盾塞雷娅不得误判为后排先倒，实际: ${dR12.summary}`);
  }
  if (requireOrSkip('PASS 13: 2026-12-12 归因（control+Gravel/timeout）', priv1212Gav)) {
    const dFull = await runDiagCase(priv1212Gav, 7);
    assert.equal(dFull.kind, 'leak', dFull.summary);
    assert.ok(dFull.details.some(line => line.includes('砾 满阻挡')), dFull.details.join(' | '));
    const dGravel = await runDiagCase(priv1212Gav, 7, 8);
    assert.equal(dGravel.kind, 'control', `R7 砾被冻结应判 control，实际 ${dGravel.kind}: ${dGravel.summary}`);
    assert.equal(dGravel.lane, '下路');
    assert.ok(dGravel.details.some(line => line.includes('砾 被冻结解除阻挡')), dGravel.details.join(' | '));

    // 原 1212 R11 在新引擎下已与实机一致为 0 漏；对 R2 叠加纯血量词缀构造稳定拖满时限的超时归因。
    const engTimeout = advanceToRoundBattleStart(priv1212Gav, 2);
    const snapTimeout = structuredClone(engTimeout.buildSimSnapshot());
    snapTimeout.enemyEffects = [{ id: 'aceffect_enemy_11', count: 20 }];
    const resTimeout = await new Promise((resolve, reject) => svc.host.run({
      id: svc.host.nextId(), priority: 'high', snapshot: snapTimeout,
      seeds: 1, seedOffset: 0, result: resolve, error: reject,
    }));
    assert.equal(resTimeout.errors, 0);
    const dTimeout = resTimeout.diagnosis;
    assert.ok(dTimeout && dTimeout.kind === 'timeout', `拖满时限应判 timeout，实际 ${dTimeout?.kind}: ${dTimeout?.summary}`);
    assert.ok(dTimeout.summary.startsWith('超时'), dTimeout.summary);
  }
  console.log('[PASS 13] redesigned diagnosis (single-lane public + available private records)');

  // 14 & 15) 用同一休整期的真实观战帧重排切屏顺序（有私有 1126 时运行完整观战帧序列）；16) 签名与 LRU 始终运行
  svc.reset();
  svc.setPreferences({ enabled: true, seeds: 6 });
  let lruLive;
  let lruSeat;
  let lruSample;
  const origSendToChild = svc.host.sendToChild.bind(svc.host);
  if (priv1126) {
    const rec = readRecord(priv1126);
    const live = new LiveEngine(resolveChessData(chess, rec), 3, true);
    const switches = new Map(), boards = new Map();
    for (const f of rec.frames) {
      if (live.current.round === 10 && f.msg === 355) switches.set(f.data[0], f);
      if (!switches.size) live.push(f);
      else if (f.msg === 306 && f.dir === 's2c' && f.data[3] === 10) boards.set(f.data[0], f);
      if (switches.has(3)) break;
    }
    assert.equal(live.current.phase, 'prep');
    const sent = [];
    svc.host.sendToChild = msg => {
      if (msg.cmd === 'run') sent.push([msg.snapshot.seat, msg.seedOffset]);
      origSendToChild(msg);
    };
    const states = [];
    onStateHook = st => states.push(st.status);
    const update = (listening = true, immediate = false) =>
      svc.onEngineUpdate(live, live.snapshot(), { listening, playing: false, immediate });
    const watch = seat => {
      live.push(switches.get(seat));
      if (seat !== 3) live.push(boards.get(seat));
      update();
    };
    const ready = (seat, seeds) => {
      assert.equal(svc.current.status, 'ready');
      assert.equal(svc.current.result.seat, seat);
      assert.equal(svc.current.isSelf, seat === 3);
      assert.equal(svc.current.result.seeds, seeds);
    };
    const rerun = async (seat, seeds) => {
      const done = waitReady(svc);
      svc.runManual(live, { force: true });
      await done;
      ready(seat, seeds);
    };
    p = waitReady(svc);
    update(true, true);
    await p;
    ready(3, 6);
    live.push(switches.get(1));
    update();
    assert.equal(live.current.viewingSeat, null, '等待 306 期间不能拿旧队友棋盘推演');
    ready(3, 6);
    live.push(boards.get(1));
    update();
    assert.equal(svc.current.status, 'running');
    assert.equal(svc.current.seat, 1);
    assert.equal(svc.current.result, null);
    watch(2);
    assert.equal(svc.current.seat, 2);
    states.length = 0;
    watch(3);
    assert.equal(live.current.viewingSeat, null);
    ready(3, 6);
    live.push(boards.get(2));
    assert.equal(live.current.viewingSeat, null, '迟到的队友 306 不得抢回视角');
    assert.equal(live.current.players.find(p => p.seat === 2).rosterSource, '306');
    update();
    await new Promise(resolve => setTimeout(resolve, 480));
    assert.deepEqual(states, ['ready']);
    assert.deepEqual(sent, [[3, 0]], '快速连切不应派发中间任务');

    p = waitReady(svc);
    watch(1);
    await p;
    ready(1, 6);
    await rerun(1, 12);
    watch(3);
    ready(3, 6);
    await rerun(3, 12);
    watch(1);
    ready(1, 12);
    update(false);
    ready(3, 12);
    update(true);
    ready(1, 12);
    watch(3);
    ready(3, 12);
    await rerun(3, 18);
    watch(1);
    ready(1, 12);

    // 仅切换阶段以固定输入，真实开战包若改变阵容或资金则理应重新计算。
    const battleView = { ...live.snapshot(), phase: 'battle' };
    const battleEngine = { seatUsed: 3, current: battleView, buildSimSnapshot: opts => live.buildSimSnapshot(opts) };
    svc.noteBattleStart(battleEngine);
    svc.onEngineUpdate(battleEngine, battleView, { listening: true, playing: false });
    ready(3, 18);
    assert.deepEqual(sent, [[3, 0], [1, 0], [1, 6], [3, 6], [3, 12]]);
    console.log('[PASS 14] live spectating / delayed frames / cache / manual append / offline / battle start');

    // 15) 缓存命中和空棋盘都要取消旧任务，晚到结果不得覆盖目标。
    update();
    ready(1, 12);
    svc.runManual(live, { seat: 2, force: true });
    const oldId = svc.inflightId;
    assert.equal(svc.current.seat, 2);
    watch(3);
    ready(3, 18);
    assert.equal(svc.inflightId, null);
    svc.onChildResult(oldId, { seat: 2 });
    ready(3, 18);
    const empty = { seatUsed: 3, buildSimSnapshot: () => null };
    const missing = viewingSeat => svc.onEngineUpdate(empty, { ...live.snapshot(), viewingSeat },
      { listening: true, playing: false });
    svc.runManual(live, { seat: 2, force: true });
    missing(1);
    assert.equal(svc.inflightId, null);
    assert.equal(svc.current.status, 'unsupported');
    assert.equal(svc.current.seat, 1);
    assert.equal(svc.current.isSelf, false);
    assert.equal(svc.current.result, null);
    missing(null);
    assert.equal(svc.current.status, 'idle');
    assert.equal(svc.current.seat, 3);
    assert.equal(svc.current.result, null);
    update();
    ready(3, 18);
    console.log('[PASS 15] explicit target / cancellation / empty boards');

    lruLive = live;
    lruSeat = 3;
    lruSample = svc.current.result;
  } else {
    skipPrivate('2026-11-26 R10 观战切屏回放顺序与取消测试 (PASS 14/15)');
    lruLive = eng1205;
    lruSeat = eng1205.seatUsed;
    p = waitReady(svc);
    svc.runManual(eng1205, { seeds: 6, force: true });
    lruSample = (await p).result;
  }

  // 16) 复用已验证的返回值，隔离检查签名与 LRU，不额外跑几十场模拟。
  const base = lruLive.buildSimSnapshot();
  const sample = lruSample;
  svc.reset();
  let requests = 0;
  svc.host.sendToChild = origSendToChild;
  const run = svc.host.run.bind(svc.host);
  svc.host.run = msg => {
    requests++;
    svc.onChildResult(msg.id, { ...sample, seeds: msg.seeds, isFutureWave: msg.snapshot.isFutureWave });
  };
  const probe = (changes, hit = false) => {
    const before = requests;
    svc.runManual({ seatUsed: lruSeat, current: lruLive.current, buildSimSnapshot: () => ({ ...base, ...changes }) }, {});
    assert.equal(requests - before, hit ? 0 : 1);
  };
  probe({});
  probe({ isFutureWave: true });
  probe({ hasLoadouts: !base.hasLoadouts });
  probe({ teammateDeckCarriers: [{ seat: 1, chessId: 'carrier', charId: 'char_4228_closur' }] });
  const board = structuredClone(base.board);
  board[0].loadout = { ...board[0].loadout, charType: 999 };
  probe({ board });
  probe({}, true);
  svc.reset();
  for (let funds = 0; funds < 32; funds++) probe({ funds });
  probe({ funds: 0 }, true);
  probe({ funds: 32 });
  probe({ funds: 0 }, true);
  probe({ funds: 1 });
  svc.setPreferences({ enabled: false });
  assert.equal(svc.resultCache.size, 0);
  svc.host.run = run;
  console.log('[PASS 16] snapshot signature / LRU eviction / preference invalidation');

  // 17) 回归：双同星华法琳不叠上限（含红框 warnText + 阿米娅 4 次触发）、白+金华法琳独立叠加、双阿米娅叠加及多次追加合并保留 warnText
  svc.setPreferences({ enabled: true, seeds: 4 });
  const runWarfarinCase = async (units, append = false) => {
    const snap = {
      ...synthBase,
      round: 10,
      bandId: 'band_sarkazb',
      commandEffectId: '',
      cmdUses: [],
      board: units,
      bonds: [
        { id: 'yanShip', count: 4, active: true, layers: 10 },
        { id: 'skillfulShip', count: 4, active: true, layers: 10 },
      ],
    };
    const eng = {
      seatUsed: snap.seat,
      current: { round: 10, mapId: snap.mapId, phase: 'prep', players: [], board: snap.board },
      buildSimSnapshot: () => snap,
    };
    svc.reset({ preserveView: false });
    let pr = waitReady(svc);
    svc.runManual(eng, { seeds: 4, force: true });
    let res = (await pr).result;
    if (append) {
      pr = waitReady(svc);
      svc.runManual(eng, { seeds: 4, force: true });
      res = (await pr).result;
    }
    return res.unitLayerStats || [];
  };
  const qiubai = { uid: 9100, chessId: 'chess_char_4_23_a', charId: 'char_4082_qiubai', name: '仇白', x: 3, y: 4, dir: 1, items: [] };
  const warfW = (uid, x, y, dir) => ({ uid, chessId: 'chess_char_4_26_a', charId: 'char_171_bldsk', name: '华法琳', x, y, dir, items: [] });
  const warfG = (uid, x, y, dir) => ({ uid, chessId: 'chess_char_4_26_b', charId: 'char_171_bldsk', name: '华法琳', x, y, dir, items: [] });
  const amiyaW = (uid, x, y, dir) => ({ uid, chessId: 'chess_char_5_26_a', charId: 'char_1037_amiya3', name: '阿米娅', x, y, dir, items: [] });

  // 17a) 双白华法琳对同一干员（反序传入 uid 9102 / 9101）：最小 uid 保留上限 14，另一华法琳标「不叠上限」
  const stats2W = await runWarfarinCase([qiubai, warfW(9102, 3, 3, 1), warfW(9101, 3, 5, 3)]);
  assert.equal(stats2W.find((u) => u.uid === 9101)?.cap, 14, '双白华法琳主干员上限应为 7×2=14（不叠加）');
  assert.equal(stats2W.find((u) => u.uid === 9101)?.warnText, undefined);
  assert.equal(stats2W.find((u) => u.uid === 9102)?.cap, null, '重复白华法琳不应有叠加 cap');
  assert.equal(stats2W.find((u) => u.uid === 9102)?.warnText, '不叠上限', '重复白华法琳应标红框 warnText');
  assert.equal(stats2W.some((u) => u.uid === 9100), false);

  // 17b) 双白华法琳 + 白阿米娅（且追加种子合并）：+2,+2,+2,+1 触发 4 次 → (7 + 4×1)×2 = 22，阿米娅不单出芯片，重复华法琳保留 warnText
  const stats2WA = await runWarfarinCase([qiubai, warfW(9102, 3, 3, 1), warfW(9101, 3, 5, 3), amiyaW(9103, 2, 4, 0)], true);
  assert.equal(stats2WA.find((u) => u.uid === 9101)?.cap, 22, '双白华法琳 + 白阿米娅应触发 4 次 -> (7+4)×2=22');
  assert.equal(stats2WA.find((u) => u.uid === 9101)?.baseCap, 14, '多轮累加合并后应保留 baseCap');
  assert.equal(stats2WA.find((u) => u.uid === 9101)?.capBonds?.length, 2, '多轮累加合并后应保留多盟约 capBonds');
  assert.equal(
    stats2WA.find((u) => u.uid === 9101)?.capBonds?.reduce((s, b) => s + b.cap, 0),
    22,
    '多轮累加合并后 capBonds 之和应等于总上限 22',
  );
  assert.deepEqual(
    stats2WA.find((u) => u.uid === 9101)?.capBoosts?.map((b) => [b.kind, b.name, b.charId, b.delta]),
    [['extra', '阿米娅', 'char_1037_amiya3', 8]],
    '多轮累加合并后应保留 capBoosts 且 阿米娅使用医疗形态头像 char_1037_amiya3',
  );
  assert.ok(stats2WA.find((u) => u.uid === 9101)?.capDetail, '多轮累加合并后应保留 capDetail');
  assert.equal(stats2WA.find((u) => u.uid === 9102)?.warnText, '不叠上限', '多轮累加合并后应保留 warnText');
  assert.equal(stats2WA.some((u) => u.uid === 9103), false, '阿米娅本身不应单独出现在特质芯片中');

  // 17c) 白华法琳 + 金华法琳★ + 白阿米娅：异星独立叠加（白 28 + 金 42，均无 warnText）
  const statsWG = await runWarfarinCase([qiubai, warfW(9101, 3, 3, 1), warfG(9102, 3, 5, 3), amiyaW(9103, 2, 4, 0)]);
  assert.equal(statsWG.find((u) => u.uid === 9101)?.cap, 28, '白华法琳 + 白阿米娅应为 (7+7)×2=28');
  assert.equal(statsWG.find((u) => u.uid === 9102)?.cap, 42, '金华法琳★ + 白阿米娅应为 (14+7)×2=42');
  assert.equal(statsWG.some((u) => u.warnText), false, '异星华法琳可叠加，不应出现 warnText');

  // 17d) 单白华法琳 + 双白阿米娅：阿米娅线性叠加 (+2/次 × 7 次 = 21/盟约 → 42)
  const stats1W2A = await runWarfarinCase([qiubai, warfW(9101, 3, 3, 1), amiyaW(9103, 3, 5, 3), amiyaW(9104, 2, 4, 0)]);
  assert.equal(stats1W2A.find((u) => u.uid === 9101)?.cap, 42, '单白华法琳 + 双白阿米娅应为 (7+14)×2=42');
  assert.equal(stats1W2A.some((u) => u.uid === 9103 || u.uid === 9104), false);
  console.log('[PASS 17] Warfarin same-tier shared cap / warnText / mixed tiers / Amiya stacking');

  // 18) 回归：休整期拖棋上霍尔海雅后经 s2c:328 实时激活「精准」（有私有 1217 时运行）；
  //     同时验证 Mon3tr(+30%) + 薇薇安娜(+7) 混叠在两种棋子顺序下均为 ceil(base×1.3)+7（始终运行）
  {
    const priv1217 = tryResolvePrivateRecord('2026-12-17_21-23-38');
    if (priv1217) {
      const rec328 = readRecord(priv1217);
      const seat328 = detectSeat(rec328.frames) ?? rec328.header.seat;
      const eng328 = new LiveEngine(resolveChessData(chess, rec328), seat328, true);
      let sawR7Deploy328 = false;
      for (const fr of rec328.frames) {
        eng328.push(fr);
        if (eng328.current.round === 7 && eng328.current.phase === 'prep' && fr.dir === 's2c' && fr.msg === 328) {
          if (eng328.current.board.some((u) => u.n === '霍尔海雅')) {
            sawR7Deploy328 = true;
            break;
          }
        }
      }
      assert.ok(sawR7Deploy328, '应在 R7 休整期捕获霍尔海雅上场后的 s2c:328');
      const snap328 = eng328.buildSimSnapshot();
      assert.equal(snap328.bonds.find((b) => b.id === 'preciShip')?.active, true, 's2c:328 后快照精准应立即激活');
      svc.reset({ preserveView: false });
      p = waitReady(svc);
      svc.runManual(eng328, { seeds: 4, force: true });
      st = await p;
      const hoStat = (st.result.unitLayerStats || []).find((u) => u.name === '霍尔海雅');
      const waStat = (st.result.unitLayerStats || []).find((u) => u.name === '华法琳');
      assert.equal(hoStat?.cap, 8, '开启精准后霍尔海雅应出现在干员叠层芯片中且上限为 8');
      assert.ok((hoStat?.avgLayers ?? 0) > 0, '霍尔海雅应实际叠出精准层数');
      assert.equal(waStat?.cap, 14, '华法琳对准双激活盟约空弦时上限应为 7×2=14');
    } else {
      skipPrivate('2026-12-17 R7 休整期 s2c:328 拖棋上霍尔海雅精查');
    }

    // Mon3tr(+30%) + 薇薇安娜(+7) 顺序无关验证：霍尔海雅(base 8 -> ceil(8×1.3)+7 = 18 × 2盟约 = 36) + 华法琳(base 7 -> ceil(7×1.3)+7 = 17 × 2盟约 = 34)
    const m3Op = { uid: 9201, chessId: 'chess_char_5_20_a', charId: 'char_4179_monstr', name: 'Mon3tr', x: 3, y: 5, dir: 1, items: [] };
    const vivOp = { uid: 9202, chessId: 'chess_char_5_11_a', charId: 'char_4098_vvana', name: '薇薇安娜', x: 5, y: 7, dir: 1, items: [] };
    const hoOp = { uid: 9203, chessId: 'chess_char_4_18_a', charId: 'char_4027_heyak', name: '霍尔海雅', x: 3, y: 4, dir: 1, items: [] };
    const waOp = { uid: 9204, chessId: 'chess_char_4_26_a', charId: 'char_171_bldsk', name: '华法琳', x: 3, y: 3, dir: 1, items: [] };
    for (const pair of [[m3Op, vivOp], [vivOp, m3Op]]) {
      const mixSnap = {
        ...synthBase,
        round: 10,
        cmdUses: [],
        board: [...pair, hoOp, waOp],
        bonds: [
          { id: 'arcaneShip', count: 3, active: true, layers: 20 },
          { id: 'preciShip', count: 2, active: true, layers: 20 },
        ],
      };
      const mixEng = {
        seatUsed: mixSnap.seat,
        current: { round: 10, mapId: mixSnap.mapId, phase: 'prep', players: [], board: mixSnap.board },
        buildSimSnapshot: () => mixSnap,
      };
      svc.reset({ preserveView: false });
      p = waitReady(svc);
      svc.runManual(mixEng, { seeds: 2, force: true });
      const mixRes = (await p).result;
      const hoMix = (mixRes.unitLayerStats || []).find((u) => u.uid === 9203);
      const waMix = (mixRes.unitLayerStats || []).find((u) => u.uid === 9204);
      assert.equal(hoMix?.cap, 36, '霍尔海雅吃 M3(+30%)+薇(+7) 应为 (ceil(8×1.3)+7)×2 = 36');
      assert.equal(hoMix?.baseCap, 16);
      assert.deepEqual(
        hoMix?.capBoosts?.map((b) => [b.name, b.delta]),
        [['Mon3tr', 6], ['薇薇安娜', 14]],
        '霍尔海雅双源加成拆解顺序与数值应与棋子顺序无关',
      );
      assert.equal(waMix?.cap, 34, '华法琳授予霍尔海雅吃 M3(+30%)+薇(+7) 应为 (ceil(7×1.3)+7)×2 = 34');
      assert.equal(waMix?.baseCap, 14);
      assert.deepEqual(
        waMix?.capBoosts?.map((b) => [b.name, b.delta]),
        [['Mon3tr', 6], ['薇薇安娜', 14]],
      );
    }
    console.log('[PASS 17e] s2c:328 live preciShip Ho\'olheyak chip + M3/Viviana order-independent ceil+add caps');

    // 17f) 回归：五类上限加成未生效预警（Mon3tr / 薇薇安娜★ / 凛御银灰 / 阿米娅 / 坚雷正直教官）+ 999 满层不误报
    const missSnap = {
      ...synthBase,
      round: 10,
      bandId: 'band_limit',
      commandEffectId: 'aceffect_band_87',
      cmdUses: [{ id: 'aceffect_band_87', targetEntityId: 9300 }],
      board: [
        { uid: 9300, chessId: 'chess_char_4_23_a', charId: 'char_4082_qiubai', name: '仇白', x: 2, y: 2, dir: 1, items: [] },
        { uid: 9301, chessId: 'chess_char_5_20_a', charId: 'char_4179_monstr', name: 'Mon3tr', x: 2, y: 6, dir: 1, items: [] },
        { uid: 9302, chessId: 'chess_char_5_11_b', charId: 'char_4098_vvana', name: '薇薇安娜', x: 5, y: 7, dir: 1, items: [] },
        { uid: 9303, chessId: 'chess_char_5_08_a', charId: 'char_1045_svash2', name: '凛御银灰', x: 5, y: 2, dir: 1, items: [] },
        { uid: 9304, chessId: 'chess_char_5_26_a', charId: 'char_1037_amiya3', name: '阿米娅', x: 5, y: 5, dir: 1, items: [] },
      ],
      bonds: [
        { id: 'yanShip', count: 4, active: true, layers: 20 },
        { id: 'skillfulShip', count: 4, active: true, layers: 20 },
      ],
    };
    const missEng = {
      seatUsed: missSnap.seat,
      current: { round: 10, mapId: missSnap.mapId, phase: 'prep', players: [], board: missSnap.board },
      buildSimSnapshot: () => missSnap,
    };
    svc.reset({ preserveView: false });
    p = waitReady(svc);
    svc.runManual(missEng, { seeds: 2, force: true });
    const missStats = (await p).result.unitLayerStats || [];
    for (const [uid, name, elite] of [
      [9301, 'Mon3tr', false],
      [9302, '薇薇安娜', true],
      [9303, '凛御银灰', false],
      [9304, '阿米娅', false],
    ]) {
      const hit = missStats.find((u) => u.uid === uid);
      assert.equal(hit?.name, name, `未生效预警应包含 ${name}`);
      assert.equal(hit?.elite, elite);
      assert.equal(hit?.warnText, '未生效', `${name} 应标「未生效」`);
      assert.equal(hit?.cap, null);
    }
    const cmdMiss = missStats.find((u) => u.name === '正直教官');
    assert.equal(cmdMiss?.warnText, '未生效', '坚雷正直教官施放给无战中叠层特质干员应标「未生效」');
    assert.ok((cmdMiss?.uid ?? 0) < 0, '正直教官预警应使用负合成 uid 避免与棋子冲突');

    // 999 满层不误报：纯烬艾雅法拉双激活盟约均已 999 层时，Mon3tr / 阿米娅 / 正直教官均已匹配，不得误报未生效
    const cap999Snap = {
      ...synthBase,
      round: 10,
      bandId: 'band_limit',
      commandEffectId: 'aceffect_band_87',
      cmdUses: [{ id: 'aceffect_band_87', targetEntityId: 9401 }],
      board: [
        { uid: 9401, chessId: 'chess_char_5_01_a', charId: 'char_1016_agoat2', name: '纯烬艾雅法拉', x: 2, y: 4, dir: 1, items: [] },
        { uid: 9402, chessId: 'chess_char_5_20_a', charId: 'char_4179_monstr', name: 'Mon3tr', x: 2, y: 5, dir: 1, items: [] },
        { uid: 9403, chessId: 'chess_char_5_26_a', charId: 'char_1037_amiya3', name: '阿米娅', x: 2, y: 3, dir: 1, items: [] },
      ],
      bonds: [
        { id: 'lethaniaShip', count: 6, active: true, layers: 999 },
        { id: 'docShip', count: 4, active: true, layers: 999 },
      ],
    };
    const cap999Eng = {
      seatUsed: cap999Snap.seat,
      current: { round: 10, mapId: cap999Snap.mapId, phase: 'prep', players: [], board: cap999Snap.board },
      buildSimSnapshot: () => cap999Snap,
    };
    svc.reset({ preserveView: false });
    p = waitReady(svc);
    svc.runManual(cap999Eng, { seeds: 2, force: true });
    const cap999Stats = (await p).result.unitLayerStats || [];
    assert.equal(cap999Stats.some((u) => u.warnText === '未生效'), false, '999 满层时已匹配的上限加成不应误报未生效');
    console.log('[PASS 17f] capBoosts decomposition + 5-source unapplied warnings + 999-capped no-false-warn');
  }

  svc.dispose();
  const opts = { hostScript: path.join(ROOT, 'scripts', 'sim-worker-host.mjs'), spRoot, prefsFile: tmpPrefs };
  const host = new SimWorkerHostClient(opts);
  const wire = [], finished = [];
  const write = host.sendToChild.bind(host);
  host.sendToChild = msg => { wire.push(msg); write(msg); };
  const channel = priority => new SimService({
    ...opts, sharedHost: host, priority, writePrefs: priority === 'high',
    onChange: state => { if (state.status === 'ready') finished.push(priority); },
  });
  const high = channel('high'), low = channel('low');
  const waitFor = async service => {
    const until = Date.now() + 20000;
    while (service.current.status === 'running' && Date.now() < until) {
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    assert.equal(service.current.status, 'ready', service.current.error || service.current.reason);
  };
  const deferred = { listening: false, playing: false, immediate: true, deferAuto: true };
  const auto = (eng, ctx = deferred) => low.onEngineUpdate(eng, eng.snapshot(), ctx);
  try {
    auto(engR5, { listening: false, playing: false });
    assert.ok(low.debounceTimer);
    low.noteBattleStart(engR5);
    auto(engR5, { ...deferred, immediate: false });
    assert.equal(low.debounceTimer, null);
    assert.equal(low.current.status, 'idle');
    assert.match(low.current.reason, /暂停自动推演/);
    assert.equal(host.child, null);
    low.runManual(engR5, { force: true });
    const child = host.child;
    high.runManual(eng1205, { force: true });
    assert.ok(child?.pid);
    assert.equal(host.child, child);
    assert.deepEqual(wire.map(m => m.cmd), ['run', 'cancel', 'run']);
    assert.equal(wire[0].id, wire[1].id);
    auto(engR5);
    await Promise.all([waitFor(high), waitFor(low)]);
    assert.deepEqual(finished, ['high', 'low']);
    assert.equal(host.child, child);
    assert.deepEqual(wire.map(m => m.cmd), ['run', 'cancel', 'run', 'run']);
    assert.notEqual(wire[0].id, wire[3].id);
    assert.deepEqual({ ...wire[3], id: wire[0].id }, wire[0]);
    assert.equal(high.current.result.round, 10);
    assert.equal(low.current.result.round, 5);
    console.log('[PASS 18] single worker / preemption / fresh wire ID / manual replay resumes');

    auto(eng1205);
    assert.equal(low.current.status, 'idle', '实时缓存不得泄入回放');
    assert.equal(low.current.result, null);
    auto(engR5, { ...deferred, playing: true, immediate: false });
    assert.equal(low.current.status, 'ready');
    assert.equal(low.current.result.round, 5);
    assert.equal(wire.length, 4);
    low.reset({ preserveView: true, preserveCache: true });
    auto(engR5);
    assert.equal(low.current.status, 'ready');
    assert.equal(wire.length, 4);
    low.reset();
    auto(engR5);
    assert.equal(low.current.status, 'idle');
    auto(engR5, { listening: false, playing: false });
    await waitFor(low);
    assert.equal(wire.length, 5);
    console.log('[PASS 19] isolated caches / same-record seek / deferAuto hit, miss and resume');

    low.runManual(engR5, { force: true });
    high.runManual(eng1205, { force: true });
    low.reset();
    await waitFor(high);
    assert.equal(low.current.status, 'idle');
    assert.deepEqual(wire.slice(5).map(m => m.cmd), ['run', 'cancel', 'run']);
    high.runManual(eng1205, { force: true });
    auto(engR5);
    low.setViewTarget(engR5, { seat: engR5.seatUsed, run: true });
    assert.equal(low.current.status, 'running');
    assert.equal(wire.length, 9, '高优先级运行中不得派发低优先级请求');
    high.dispose();
    await waitFor(low);
    assert.equal(host.child, child);
    assert.equal(wire.at(-1).snapshot.round, 5);
    const beforePrefs = fs.readFileSync(tmpPrefs, 'utf8');
    low.setPreferences({ enabled: false });
    assert.equal(fs.readFileSync(tmpPrefs, 'utf8'), beforePrefs);
    console.log('[PASS 20] cancelled retry / queued view change / independent disposal and preferences');
  } finally {
    high.dispose();
    low.dispose();
    host.dispose();
  }

  // 21. 2026-12-23 热更实机 302 敌方倍率实时对齐、历史回放保留与未来回合预告
  {
    const mods = await loadSimModules(spRoot);
    const raw311 = mods.getVersionData('act3autochess@V3_1_1');
    const gdAbyss = new mods.GameData(raw311, 'mode_multi_abyss');
    const gdHard = new mods.GameData(raw311, 'mode_multi_hard');

    // Length-prefixed binary extraction
    const mkTok = (s) => Buffer.concat([Buffer.from([s.length]), Buffer.from(s, 'ascii')]);
    const bin = Buffer.concat([mkTok('aceffect_enemy_47'), Buffer.from([0x01]), mkTok('aceffect_enemy_7'), mkTok('aceffect_enemy_47'), mkTok('aceffect_enemy_48')]);
    assert.deepEqual(extractEnemyEffectTokens(bin), [
      { id: 'aceffect_enemy_47', count: 2 },
      { id: 'aceffect_enemy_48', count: 1 },
      { id: 'aceffect_enemy_7', count: 1 },
    ]);

    // R3 live 302: 47 + 7 + 48 => hp=1.512, atk=1.21, speed=1.15, aspdAdd=10, supplyHp=1.26
    const r3Live = computeScaleFromEnemyEffects([
      { id: 'aceffect_enemy_47', count: 1 },
      { id: 'aceffect_enemy_7', count: 1 },
      { id: 'aceffect_enemy_48', count: 1 },
    ], raw311.effects);
    assert.equal(r3Live.hpMul, 1.512);
    assert.equal(r3Live.atkMul, 1.21);
    assert.equal(r3Live.speedMul, 1.15);
    assert.equal(r3Live.aspdAdd, 10);
    assert.equal(r3Live.supplyHpMul, 1.26);
    assert.equal(r3Live.roundEnemyExcludeEffect, 'aceffect_enemy_3');
    assert.deepEqual(r3Live.unknownIds, []);

    // Current round uses live-302
    const curRes = resolveEnemyScaleForSnapshot(
      { round: 3, currentRound: 3, isFutureWave: false, enemyEffects: [{ id: 'aceffect_enemy_47', count: 1 }, { id: 'aceffect_enemy_7', count: 1 }, { id: 'aceffect_enemy_48', count: 1 }] },
      gdAbyss, raw311.effects, 'mode_multi_abyss', 'act3autochess@V3_1_1',
    );
    assert.equal(curRes.source, 'live-302');
    assert.equal(curRes.scale.speedMul, 1.15);
    assert.equal(curRes.scale.aspdAdd, 10);

    // Future wave on 2026-12-23 new curve -> uses measured 15-round schedule
    const futNew = resolveEnemyScaleForSnapshot(
      { round: 15, currentRound: 13, isFutureWave: true, currentEnemyEffects: [{ id: 'aceffect_enemy_47', count: 2 }] },
      gdAbyss, raw311.effects, 'mode_multi_abyss', 'act3autochess@V3_1_1',
    );
    assert.equal(futNew.source, 'future-schedule-20261223');
    assert.ok(Math.abs(futNew.scale.hpMul - 13.341068) < 1e-4);
    assert.ok(Math.abs(futNew.scale.atkMul - 2.153345) < 1e-4);
    assert.equal(futNew.scale.speedMul, 1.15);
    assert.equal(futNew.scale.aspdAdd, 15);

    // Future wave on historical Dec-2026 V3_1_1 match -> preserves static old curve
    const futOld = resolveEnemyScaleForSnapshot(
      { round: 11, currentRound: 10, isFutureWave: true, currentEnemyEffects: [{ id: 'aceffect_enemy_7', count: 4 }, { id: 'aceffect_enemy_2', count: 2 }, { id: 'aceffect_enemy_2_3', count: 1 }, { id: 'aceffect_enemy_11', count: 1 }, { id: 'aceffect_enemy_16', count: 1 }, { id: 'aceffect_enemy_38', count: 1 }] },
      gdAbyss, raw311.effects, 'mode_multi_abyss', 'act3autochess@V3_1_1',
    );
    assert.equal(futOld.source, 'static');
    assert.equal(futOld.scale.speedMul, 1);
    assert.equal(futOld.scale.aspdAdd, undefined);

    // Future wave on another tweaked mode -> extrapolates from observed 302 scale
    const futExtrap = resolveEnemyScaleForSnapshot(
      { round: 4, currentRound: 3, isFutureWave: true, currentEnemyEffects: [{ id: 'aceffect_enemy_47', count: 1 }, { id: 'aceffect_enemy_7', count: 1 }, { id: 'aceffect_enemy_48', count: 1 }] },
      gdHard, raw311.effects, 'mode_multi_hard', 'act3autochess@V3_1_1',
    );
    assert.equal(futExtrap.source, 'future-extrapolated');
    assert.equal(futExtrap.scale.speedMul, 1.15);
    assert.equal(futExtrap.scale.aspdAdd, 10);

    // Verify LiveEngine snapshot wiring on real records
    const sCur = eng1205.buildSimSnapshot({ seat: eng1205.seatUsed });
    assert.ok(Array.isArray(sCur.enemyEffects) && sCur.enemyEffects.length > 0, '当前回合快照应携带 s2c:302 敌方词缀');
    const sFut = eng1205.buildSimSnapshot({ seat: eng1205.seatUsed, targetRound: 11 });
    assert.equal(sFut.enemyEffects, undefined);
    assert.ok(Array.isArray(sFut.currentEnemyEffects) && sFut.currentEnemyEffects.length > 0, '未来回合预告快照应携带当前已观测敌方词缀');
    console.log('[PASS 21] live s2c:302 enemy scale (aceffect_enemy_40..51), future preview schedule & historical preservation');
  }

  {
    const mods = await loadSimModules(spRoot);
    const spVersion = 'act3autochess@V3_1_1';
    const raw = mods.getVersionData(spVersion);
    const rows = [
      // 等级、首轮词缀、R9 血量、R15 血量、R15 器物排除倍率
      [16, 23, 2.089711, 4.036399, 1.469328],
      [17, 33, 2.408009, 4.974212, 1.693613],
      [18, 36, 2.771366, 5.475892, 1.7496],
      [19, 7, 3.187071, 7.196886, 2.078525],
    ];
    for (const [level, first, hp9, hp15, supply15] of rows) {
      const mode = `mode_single_${level}`;
      const gd = new mods.GameData(raw, mode);
      const resolve = snap => resolveEnemyScaleForSnapshot(snap, gd, raw.effects, mode, spVersion);
      const preview = round => resolve({
        round, currentRound: 1, isFutureWave: true, currentEnemyEffects: [{ id: `aceffect_enemy_${first}`, count: 1 }],
      });
      assert.deepEqual(preview(3).scale, preview(2).scale);
      assert.equal(preview(9).scale.hpMul, hp9);
      assert.equal(preview(9).scale.atkMul, 1.4641);
      assert.equal(preview(9).scale.speedMul, 1);
      assert.equal(preview(15).scale.hpMul, hp15);
      assert.equal(preview(15).scale.supplyHpMul, supply15);
      assert.equal(preview(15).scale.atkMul, 2.143589);
      assert.deepEqual(resolve({ round: 9 }).scale, preview(9).scale);
      assert.equal(resolve({ round: 9, enemyEffects: [{ id: 'aceffect_enemy_7', count: 1 }] }).scale.hpMul, 1.2);
    }
    for (const [version, level] of [['act3autochess@V3_1', 16], [spVersion, 14], [spVersion, 15], [spVersion, 20]]) {
      const data = mods.getVersionData(version);
      const mode = `mode_single_${level}`;
      const gd = new mods.GameData(data, mode);
      assert.deepEqual(resolveEnemyScaleForSnapshot({ round: 9 }, gd, data.effects, mode, version).scale, gd.enemyScale(9));
    }

    // 公开单人 17 样本，逐轮用开局词缀预告并与实机对照，含 R14/R15。
    const file = resolveFixtureRecord('fixture-v3_1_1-single-full.jsonl');
    const mode = 'mode_single_17';
    const gd = new mods.GameData(raw, mode);
    const checked = new Set();
    let currentEnemyEffects;
    for (const fr of readRecord(file).frames) {
      if (fr.msg !== 302 || fr.dir !== 's2c') continue;
      const round = fr.data[2];
      const effects = extractEnemyEffectTokens(fr.data);
      if (!effects.length || checked.has(round)) continue;
      currentEnemyEffects ??= effects;
      const { scale } = resolveEnemyScaleForSnapshot({ round, currentRound: 1, isFutureWave: true, currentEnemyEffects }, gd, raw.effects, mode, spVersion);
      assert.deepEqual({ ...scale, unknownIds: [] }, computeScaleFromEnemyEffects(effects, raw.effects), `单人 17 R${round}`);
      checked.add(round);
    }
    assert.equal(checked.size, 15);
    mods.setData(raw);
    mods.setGameData(raw);
    const ctx = { spVersion, raw, ds: new mods.DataSource(raw, null), gds: new Map([[mode, gd]]) };
    const snap = advanceToRoundBattleStart(file, 9).buildSimSnapshot();
    const original = gd.enemyScale(9);
    const built = createSpecBuilder(mods).buildSpecFromSnapshot(snap, ctx);
    assert.ok(built.spec.spawns.some(s => s.tag === 'bounty'));
    for (const s of built.spec.spawns) assert.equal(s.mods.hpMul, 2.408009);
    assert.deepEqual(gd.enemyScale(9), original);
    console.log('[PASS 22] solo 16–19 schedules, version isolation and bounty scaling');
  }

  // 23. 单活跃版本线程池：跨版本切换淘汰旧池、往返切回默认版本不污染数据、取消在途任务后切版本不泄漏旧池
  {
    const snapV311 = eng1205.buildSimSnapshot();
    const engV31 = advanceToRoundBattleStart(v31Path, 10);
    const snapV31 = engV31.buildSimSnapshot();
    const child = spawn(process.execPath, [
      path.join(ROOT, 'scripts', 'sim-worker-host.mjs'),
      '--sp-root', spRoot,
      '--workers', '2',
    ], { stdio: ['pipe', 'pipe', 'pipe'] });
    const rl = readline.createInterface({ input: child.stdout, crlfDelay: Infinity });
    const waiters = new Map();
    let readyResolve;
    const readyPromise = new Promise((r) => { readyResolve = r; });
    rl.on('line', (line) => {
      const m = JSON.parse(line);
      if (m.type === 'ready') readyResolve(m);
      else if (m.id != null && waiters.has(m.id)) {
        const fn = waiters.get(m.id);
        waiters.delete(m.id);
        fn(m);
      }
    });
    let seq = 0;
    const rpc = (payload) => new Promise((resolve, reject) => {
      const id = ++seq;
      const timer = setTimeout(() => reject(new Error(`RPC timeout: ${payload.cmd}`)), 45000);
      waiters.set(id, (msg) => { clearTimeout(timer); resolve(msg); });
      child.stdin.write(`${JSON.stringify({ ...payload, id })}\n`);
    });
    try {
      await readyPromise;
      const st0 = await rpc({ cmd: 'stats' });
      assert.equal(st0.activeVersion, null);
      assert.equal(st0.retiringPools, 0);
      assert.equal(st0.pool, null);

      // a) V3_1_1 -> V3_1 -> V3_1_1：淘汰旧池并验证切回默认版本后结果一致（不被非默认版本 setData 污染）
      const run1 = await rpc({ cmd: 'run', snapshot: snapV311, seeds: 4 });
      assert.equal(run1.type, 'result');
      assert.equal(run1.result.errors, 0);
      const st1 = await rpc({ cmd: 'stats' });
      assert.equal(st1.activeVersion, 'act3autochess@V3_1_1');
      assert.equal(st1.retiringPools, 0);
      assert.ok(st1.pool.threads >= 1 && st1.pool.threads <= 2);

      const run2 = await rpc({ cmd: 'run', snapshot: snapV31, seeds: 4 });
      assert.equal(run2.type, 'result');
      assert.equal(run2.result.errors, 0);
      const st2 = await rpc({ cmd: 'stats' });
      assert.equal(st2.activeVersion, 'act3autochess@V3_1');
      assert.equal(st2.retiringPools, 0, '切版本后旧版本线程池应已关闭释放');
      assert.ok(st2.pool.threads >= 1 && st2.pool.threads <= 2);

      const run3 = await rpc({ cmd: 'run', snapshot: snapV311, seeds: 4 });
      assert.equal(run3.type, 'result');
      assert.equal(run3.result.errors, 0);
      assert.equal(run3.result.meanLeaks, run1.result.meanLeaks);
      assert.equal(run3.result.meanKills, run1.result.meanKills);
      assert.equal(run3.result.clearProb, run1.result.clearProb);
      const st3 = await rpc({ cmd: 'stats' });
      assert.equal(st3.activeVersion, 'act3autochess@V3_1_1');
      assert.equal(st3.retiringPools, 0);

      // b) 取消在途任务并紧接着切换版本：旧上下文待退出后自动关闭，retiringPools 归零
      const cancelId = ++seq;
      child.stdin.write(`${JSON.stringify({ cmd: 'run', id: cancelId, snapshot: snapV311, seeds: 8 })}\n`);
      child.stdin.write(`${JSON.stringify({ cmd: 'cancel', id: cancelId })}\n`);
      const run4 = await rpc({ cmd: 'run', snapshot: snapV31, seeds: 4 });
      assert.equal(run4.type, 'result');
      assert.equal(run4.result.errors, 0);
      assert.equal(run4.result.meanLeaks, run2.result.meanLeaks);
      const st4 = await rpc({ cmd: 'stats' });
      assert.equal(st4.activeVersion, 'act3autochess@V3_1');
      assert.equal(st4.retiringPools, 0, '取消在途任务后切版本，旧池应在引用归零后关闭');
      console.log('[PASS 23] single-active-version pool eviction, default-version round-trip, and cancel-switch cleanup');
    } finally {
      rl.close();
      if (!child.killed && child.exitCode === null) {
        try { child.stdin.write(`${JSON.stringify({ cmd: 'shutdown' })}\n`); } catch { /* ignore */ }
        await new Promise((resolve) => {
          const t = setTimeout(() => { try { child.kill(); } catch { /* ignore */ } resolve(); }, 5000);
          child.once('close', () => { clearTimeout(t); resolve(); });
        });
      }
    }
  }

  console.log('\nALL SIM SERVICE TESTS PASSED!');
} finally {
  svc.dispose();
  try { fs.unlinkSync(tmpPrefs); } catch { /* ignore */ }
}
