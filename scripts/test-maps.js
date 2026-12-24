const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { parseChessHeader, parseChessMapId, parseRoomBanPool } = require('../dist/engine/parsers');
const { LiveEngine, detectSeat, computeRoundMarks } = require('../dist/engine/engine');
const { loadChessData } = require('../dist/engine/chess');
const { readRecord } = require('../dist/engine/record');
const { loadTerrainMap, loadRouteData } = require('../dist/main/maps');
const Terrain = require('../renderer/terrain');
const Routes = require('../renderer/routes');
const {
  listAllTestRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');
const root = path.resolve(__dirname, '..');
const routeData = loadRouteData(root);
assert(routeData && routeData.modes && routeData.levels, 'routes.json 加载成功');
let matches = 0, placements = 0, teammateSnapshots = 0, routeChecks = 0, bossMirrorChecks = 0;
for (const meta of listAllTestRecords()) {
  const file = meta.name + '.jsonl';
  const { frames } = readRecord(meta.file);
  const engine = new LiveEngine(loadChessData(root), detectSeat(frames), true);
  let expectedId = null;
  let expectedMode = null;
  for (const frame of frames) {
    if (frame.dir === 's2c' && frame.msg === 802 && engine.current.round === 0 && !expectedMode) {
      const room = parseRoomBanPool(frame.data);
      if (room && room.sets.length && room.modeId) expectedMode = room.modeId;
    }
    if (frame.dir === 's2c' && frame.msg === 300) {
      const header = parseChessHeader(frame.data);
      expectedId = parseChessMapId(frame.data);
      expectedMode = header?.modeId ?? null;
      assert(expectedId && expectedMode, file);
      matches++;
      const minMapLen = 2 + Buffer.byteLength(expectedMode) + 2 + Buffer.byteLength(expectedId);
      for (let length = 0; length < minMapLen; length++) assert.equal(parseChessMapId(frame.data.subarray(0, length)), null);
    }
    engine.push(frame);
    assert.equal(engine.current.mapId, expectedId, file);
    assert.equal(engine.current.modeId, expectedMode, file);
    if (!expectedId || frame.msg !== 302) continue;
    const bundle = loadTerrainMap(root, expectedId, Terrain.stage(engine.current));
    assert(bundle, file);
    const view = Terrain.viewport(bundle, false);
    assert.equal(view.width / view.height, 9 / 5);
    assert.equal(view.cells.length, 45);
    for (const unit of engine.current.board) {
      const cell = view.cells.find(cell => cell.row === unit.x && cell.col === unit.y);
      assert(cell, `${file}: ${unit.n} ${unit.x},${unit.y}`);
      assert.equal((cell.px - view.left) / view.cellWidth, unit.y - 2 + .5);
      assert.equal((cell.py - view.top) / view.cellHeight, 6 - unit.x + .5);
      placements++;
    }
    // 验证队友阵容解析：含召唤物（f=3 共用实体号）的玩家段也不应丢失
    if (engine.current.players.length >= 2) {
      teammateSnapshots++;
      for (const p of engine.current.players) {
        assert(p.seat >= 1 && p.seat <= 4);
        for (const u of p.board) {
          assert(view.cells.some(c => c.row === u.x && c.col === u.y), `${file} seat ${p.seat}: ${u.n} ${u.x},${u.y}`);
        }
      }
    }
    // 验证出怪路线解析（R1–R15 半图 & Boss 全图）
    if (engine.current.round >= 1 && engine.current.wave?.round === engine.current.round) {
      const halfPlan = Routes.compute(routeData, engine.current, bundle, view, { full: false, activeSeat: engine.current.mySeat });
      assert(halfPlan, `${file} R${engine.current.round} 路线应可解析`);
      assert(halfPlan.routes.length > 0 || halfPlan.bossSpots.length > 0, `${file} R${engine.current.round} 应至少有一条路线或首领点位`);
      routeChecks++;
      if (bundle.stage === 'boss') {
        const fullView = Terrain.viewport(bundle, true);
        const fullPlan = Routes.compute(routeData, engine.current, bundle, fullView, { full: true, activeSeat: engine.current.mySeat });
        assert(fullPlan && (fullPlan.routes.length > 0 || fullPlan.bossSpots.length > 0), `${file} R${engine.current.round} Boss 全图路线`);
        // 核对 Boss 双人对称镜像：右侧玩家镜像后每个格子仍落在 85 格 Boss 地图内
        const group = engine.current.boss?.groups?.find(g => g.seats.includes(engine.current.mySeat));
        if (group && group.seats.length === 2) {
          const rightPlayer = engine.current.players.find(p => p.seat === group.seats[1]);
          if (rightPlayer && rightPlayer.board.length) {
            for (const u of rightPlayer.board) {
              assert(fullView.cells.some(c => c.row === u.x && c.col === 20 - u.y), `${file} Boss 右侧镜像越界`);
            }
            bossMirrorChecks++;
          }
        }
      }
    }
  }
  const fresh = new LiveEngine(loadChessData(root), 1, true);
  assert.equal(fresh.current.mapId, null);
  assert.equal(fresh.current.modeId, null);
  assert.deepEqual(fresh.current.players, []);
  engine.push({ t: 0, dir: 's2c', msg: 300, data: Buffer.alloc(0) });
  assert.equal(engine.current.mapId, null);
  assert.equal(engine.current.modeId, null);
}
assert(matches >= 5 && placements > 100 && teammateSnapshots > 50 && routeChecks > 50 && bossMirrorChecks > 0);
// 核对 R14/R15（含 Mon3tr/夜莺/迷迭香等召唤物，公开样例 fixture-v3_1-multi-no300 必跑）四位玩家全部完整解析
{
  const { frames } = readRecord(tryResolvePrivateRecord('2026-11-24_20-15-56') || resolveFixtureRecord('fixture-v3_1-multi-no300.jsonl'));
  const eng = new LiveEngine(loadChessData(root), detectSeat(frames), true);
  let r14Players = 0, r15Players = 0;
  for (const fr of frames) {
    eng.push(fr);
    if (fr.msg === 302 && fr.data[2] === 14 && fr.data[1] === 6) r14Players = eng.current.players.filter(p => p.board.length > 0).length;
    if (fr.msg === 302 && fr.data[2] === 15 && fr.data[1] === 6) r15Players = eng.current.players.filter(p => p.board.length > 0).length;
  }
  assert.equal(r14Players, 4, 'R14 含召唤物时 4 位玩家阵容必须全部解析');
  assert.equal(r15Players, 4, 'R15 含召唤物时 4 位玩家阵容必须全部解析');
}
// 核对决策阶段（wave 未下发）只展示常规地面路线、绝不臆测飞行路线；且 2026-11-26 全程无飞行怪时绝不出现飞行路线
{
  const rec26Path = tryResolvePrivateRecord('2026-11-26_21-17-00');
  if (!rec26Path) {
    skipPrivate('2026-11-26 全程无飞行怪与决策阶段地面预览检查');
  } else {
    const { frames } = readRecord(rec26Path);
    const eng = new LiveEngine(loadChessData(root), detectSeat(frames), true);
    let checkedNoWave = 0;
    for (const fr of frames) {
      eng.push(fr);
      const st = eng.current;
      if (!st.round || !st.mapId) continue;
      const bundle = loadTerrainMap(root, st.mapId, Terrain.stage(st));
      const view = Terrain.viewport(bundle, false);
      const plan = Routes.compute(routeData, st, bundle, view, { full: false, activeSeat: st.mySeat });
      assert.equal(plan?.summary?.flyRoutes ?? 0, 0, `2026-11-26 R${st.round} [${st.phase}] 不应出现飞行路线`);
      if (st.round <= 13 && st.wave?.round !== st.round) {
        assert(plan.preview && plan.summary.walkRoutes >= 1 && plan.summary.flyRoutes === 0, `R${st.round} 决策阶段应只展示常规地面路径`);
        checkedNoWave++;
      }
    }
    assert(checkedNoWave > 0, '应覆盖决策阶段 wave 未下发的帧');
  }
}
// 核对悬赏飞行怪自动补充飞行路线，且半图 Boss 巡逻不会把另一侧巡逻混入本方视图
{
  const m04Init = loadTerrainMap(root, 'act3autochess_m04', 'initial');
  const m04View = Terrain.viewport(m04Init, false);
  const flyBountyPlan = Routes.compute(routeData, {
    modeId: 'mode_multi_abyss', round: 3, mySeat: 1,
    wave: { round: 3, actions: [{ id: 'enemy_1000_gopro_2', count: 5, index: 0 }] },
    bounty: { id: 'enemyeffect_10_1', name: '妖怪', enemyId: 'enemy_1005_yokai', count: 1, until: 3 },
  }, m04Init, m04View, { full: false, activeSeat: 1 });
  assert.equal(flyBountyPlan.summary.walkRoutes, 1);
  assert.equal(flyBountyPlan.summary.flyRoutes, 1, '悬赏选飞行怪应自动叠加飞行路线');
  assert.equal(flyBountyPlan.bountyMotion, 'fly');

  // 11-25_20 R15 假想敌：鳍（无底图方格模式）半图只保留己侧巡逻，不画出 col > 10 的对侧巡逻
  const eelHalf = Routes.compute(routeData, {
    modeId: null, round: 15, mySeat: 1,
    boss: { round: 15, id: 'boss_16', groups: [{ group: 1, seats: [1, 2] }] },
    wave: { round: 15, actions: [{ id: 'enemy_1000_gopro_2', count: 5, index: 0, group: 1 }] },
  }, null, null, { full: false, activeSeat: 1 });
  const bossPatrols = eelHalf.routes.filter(r => r.kind === 'boss');
  assert.equal(bossPatrols.length, 1, 'Boss 半图只应显示己方一侧的巡逻环路');
  assert(bossPatrols[0].cellSegments[0].every(p => p.col <= 10), 'Boss 半图巡逻不应越界到对侧列');
}
// 核对 R1 开局加载 310 (hp=0, state<=1) 不误标阵亡，而真实 0 血队友正确为 hp=0
{
  const recPub4 = readRecord(resolveFixtureRecord('fixture-v3_1-multi-full.jsonl')).frames;
  const engPub4 = new LiveEngine(loadChessData(root), detectSeat(recPub4), true);
  for (const fr of recPub4) {
    engPub4.push(fr);
    if (engPub4.current.round === 1 && engPub4.current.players.length === 4) {
      assert(engPub4.current.players.every(p => p.hp > 0), '公开样例 R1 加载阶段不应把存活队友误标为 0 血');
    }
  }
  const recPub0 = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl')).frames;
  const engPub0 = new LiveEngine(loadChessData(root), detectSeat(recPub0), true);
  for (const fr of recPub0) engPub0.push(fr);
  assert.equal(engPub0.current.players.find(p => p.seat === 4)?.hp, 0, '公开样例空位/0血队友应识别为 hp=0');

  const rec23Path = tryResolvePrivateRecord('2026-11-23_22-34-14');
  const rec22Path = tryResolvePrivateRecord('2026-11-22_17-03-35');
  if (!rec23Path || !rec22Path) {
    skipPrivate('2026-11-23/2026-11-22 私有录包 R1 存活与 0 血淘汰核对');
  } else {
    const rec23 = readRecord(rec23Path).frames;
    const eng23 = new LiveEngine(loadChessData(root), detectSeat(rec23), true);
    for (const fr of rec23) {
      eng23.push(fr);
      if (eng23.current.round === 1 && eng23.current.players.length === 4) {
        assert(eng23.current.players.every(p => p.hp > 0), '2026-11-23 R1 加载阶段不应把存活队友误标为 0 血');
      }
    }
    const rec22 = readRecord(rec22Path).frames;
    const eng22 = new LiveEngine(loadChessData(root), detectSeat(rec22), true);
    for (const fr of rec22) eng22.push(fr);
    assert.equal(eng22.current.players.find(p => p.seat === 4)?.hp, 0, '2026-11-22 seat 4 应识别为已淘汰（0 血）');
  }
}
// 核对决策回合时间轴拆分（R3-悬赏决策 + R3，R11-装备决策/机变决策 + R11），且跳到决策回合休整时已含完整波次与精确路线
{
  const chess = loadChessData(root);
  // 公开样例必跑：装备决策（fixture-v3_1_1-multi-full）与机变决策（fixture-v3_1-multi-full）及决策→休整跳转完整波次/路线校验
  const pubMulti = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl')).frames;
  const pubMultiSeat = detectSeat(pubMulti);
  const pubMultiMarks = computeRoundMarks(pubMulti, chess, pubMultiSeat);
  const pubR3Dec = pubMultiMarks.find(m => m.round === 3 && m.kind === 'decision');
  const pubR3Prep = pubMultiMarks.find(m => m.round === 3 && m.kind === 'round');
  assert(pubR3Dec && pubR3Dec.label === 'R3-悬赏决策', '公开样例应拆出 R3-悬赏决策');
  assert(pubR3Prep && pubR3Prep.label === 'R3' && pubR3Prep.t > pubR3Dec.t, '公开样例 R3 休整标记应晚于决策标记');
  assert(pubMultiMarks.some(m => m.label === 'R11-装备决策'), '公开样例应按实际决策类型命名为 R11-装备决策');
  {
    const decEng = new LiveEngine(chess, pubMultiSeat, true);
    let sawDecisionPreview = false;
    for (const f of pubMulti) {
      if (f.t > pubR3Prep.t) break;
      decEng.push(f);
      const st = decEng.current;
      if (st.round === 3 && st.mapId && st.wave?.round !== 3) {
        const b = loadTerrainMap(root, st.mapId, Terrain.stage(st));
        const p = Routes.compute(routeData, st, b, Terrain.viewport(b, false), { full: false, activeSeat: st.mySeat });
        assert(p.preview && p.summary.walkRoutes >= 1 && p.summary.flyRoutes === 0, '公开样例 R3 决策阶段应只展示常规地面预览路径');
        sawDecisionPreview = true;
      }
    }
    assert(sawDecisionPreview, '公开样例应覆盖 R3 决策阶段 wave 未下发帧');
    assert.equal(decEng.current.round, 3);
    assert.equal(decEng.current.wave?.round, 3, '公开样例跳到 R3 休整时应已收到本回合波次');
    assert(decEng.current.wave?.actions?.length > 0, '公开样例跳到 R3 时应有精确出怪动作');
    assert(decEng.current.bounty && decEng.current.bounty.until >= 3, '公开样例跳到 R3 时已选悬赏应生效');
    const b = loadTerrainMap(root, decEng.current.mapId, Terrain.stage(decEng.current));
    const p = Routes.compute(routeData, decEng.current, b, Terrain.viewport(b, false), { full: false, activeSeat: decEng.current.mySeat });
    assert(!p.preview && p.summary.walkRoutes >= 1, '公开样例跳到 R3 休整后应直接展示精确路线');
  }
  const pubV31 = readRecord(resolveFixtureRecord('fixture-v3_1-multi-full.jsonl')).frames;
  const pubV31Marks = computeRoundMarks(pubV31, chess, detectSeat(pubV31));
  assert(pubV31Marks.some(m => m.label === 'R11-机变决策'), '公开样例应按实际决策类型命名为 R11-机变决策');

  const rec26Path = tryResolvePrivateRecord('2026-11-26_21-17-00');
  const rec18Path = tryResolvePrivateRecord('2026-11-18');
  if (!rec26Path || !rec18Path) {
    skipPrivate('2026-11-26/2026-11-18 私有录包决策时间轴明细核对');
  } else {
    const rec26 = readRecord(rec26Path).frames;
    const marks26 = computeRoundMarks(rec26, chess, detectSeat(rec26));
    for (const r of [3, 9, 11]) {
      const dec = marks26.find(m => m.round === r && m.kind === 'decision');
      const prep = marks26.find(m => m.round === r && m.kind === 'round');
      assert(dec && dec.label === `R${r}-悬赏决策`, `2026-11-26 应拆出 R${r}-悬赏决策`);
      assert(prep && prep.label === `R${r}` && prep.t > dec.t, `2026-11-26 R${r} 休整标记应晚于决策标记`);
      const eng = new LiveEngine(chess, detectSeat(rec26), true);
      for (const f of rec26) { if (f.t > prep.t) break; eng.push(f); }
      assert.equal(eng.current.round, r);
      assert.equal(eng.current.wave?.round, r, `跳到 R${r} 时应已收到本回合波次`);
      assert(eng.current.wave?.actions?.length > 0, `跳到 R${r} 时应有精确出怪动作`);
      assert(eng.current.bounty && eng.current.bounty.until >= r, `跳到 R${r} 时已选悬赏应生效`);
      const bundle = loadTerrainMap(root, eng.current.mapId, Terrain.stage(eng.current));
      const plan = Routes.compute(routeData, eng.current, bundle, Terrain.viewport(bundle, false), { full: false, activeSeat: eng.current.mySeat });
      assert(!plan.preview && plan.summary.walkRoutes >= 1, `跳到 R${r} 时应直接展示精确路线`);
    }
    const rec18 = readRecord(rec18Path).frames;
    const marks18 = computeRoundMarks(rec18, chess, detectSeat(rec18));
    assert(marks18.some(m => m.label === 'R11-装备决策'), '应按实际决策类型命名为 R11-装备决策');
  }
}
// 核对全部 16 个多人首领关卡的 bossRoutes 只含真正的首领站位或巡逻路线（如假想敌：胄仅中心站桩点，不含武器假路径）
{
  const m09Boss = loadTerrainMap(root, 'act3autochess_m09', 'boss');
  const m09Full = Terrain.viewport(m09Boss, true);
  const zhouPlan = Routes.compute(routeData, {
    modeId: 'mode_multi_abyss', round: 15, mySeat: 3,
    boss: { round: 15, id: 'boss_8', groups: [{ group: 1, seats: [3, 2] }] },
    wave: { round: 15, actions: [] },
  }, m09Boss, m09Full, { full: true, activeSeat: 3 });
  assert.equal(zhouPlan.bossSpots.length, 1, '假想敌：胄应只有中心站桩菱形点');
  assert.equal(zhouPlan.routes.filter(r => r.kind === 'boss').length, 0, '假想敌：胄不应画出武器行走至蓝门的假紫线');
  for (const round of ['14', '15']) {
    for (const entry of routeData.modes.mode_multi_abyss[round]) {
      const lvl = routeData.levels[entry.l];
      assert(lvl.bossRoutes && lvl.bossRoutes.length >= 1 && lvl.bossRoutes.length <= 2, `${entry.l} bossRoutes 数量应为 1（站桩）或 2（左右巡逻）`);
      for (const ri of lvl.bossRoutes) {
        const r = lvl.routes[ri];
        const isPatrol = (r.c || []).some(c => c[0] === 'P');
        const isSpot = (r.s[0] === r.e[0] && r.s[1] === r.e[1]) || (r.w || 0) >= 50;
        assert(isPatrol || isSpot, `${entry.l} r${ri} 应为站桩点或巡逻路径`);
      }
    }
  }
  // 核对 V3_1_1 全部 5 个巡逻首领统一改为下路巡逻，且 V3_1 历史归档保留旧上路巡逻并按 gameVersion 自动切换
  assert.equal(routeData.gameVersion, 'V3_1_1');
  assert.equal(routeData.versions?.V3_1?.gameVersion, 'V3_1');
  for (const lvlId of ['level_act3autochess_h07_02', 'level_act3autochess_h07_10', 'level_act3autochess_h07_11', 'level_act3autochess_h08_02', 'level_act3autochess_h08_06']) {
    const cur = routeData.levels[lvlId];
    assert.equal(cur.bossRoutes.length, 2, `${lvlId} 应有左右两侧巡逻路线`);
    assert.deepEqual(cur.routes[cur.bossRoutes[0]], { m: 'W', s: [2, 8], e: [1, 0], c: [['P', 1, 7], ['P', 1, 1]] }, `${lvlId} V3_1_1 左侧应走下路`);
    assert.deepEqual(cur.routes[cur.bossRoutes[1]], { m: 'W', s: [2, 8], e: [1, 16], c: [['P', 1, 9], ['P', 1, 15]] }, `${lvlId} V3_1_1 右侧应走下路`);
    const old = routeData.versions.V3_1.levels[lvlId];
    assert.deepEqual(old.routes[old.bossRoutes[0]].s, [3, 8], `${lvlId} V3_1 归档应保留旧出生点`);
  }
  const m10Boss = loadTerrainMap(root, 'act3autochess_m10', 'boss');
  const m10Half = Terrain.viewport(m10Boss, false);
  const baseFin = {
    modeId: 'mode_multi_abyss', round: 14, mySeat: 3,
    boss: { round: 14, id: 'boss_13', groups: [{ group: 2, seats: [3, 1] }] },
    wave: { round: 14, actions: [] },
  };
  const finNew = Routes.compute(routeData, { ...baseFin, gameVersion: 'V3_1_1' }, m10Boss, m10Half, { full: false, activeSeat: 3 });
  const finOld = Routes.compute(routeData, { ...baseFin, gameVersion: 'V3_1' }, m10Boss, m10Half, { full: false, activeSeat: 3 });
  const newPts = finNew.routes.find(r => r.kind === 'boss').cellSegments[0];
  const oldPts = finOld.routes.find(r => r.kind === 'boss').cellSegments[0];
  assert.deepEqual([newPts[0].row, newPts[0].col], [3, 10], 'V3_1_1 假想敌：鳍从 (3,10) 出生');
  assert(newPts.every(p => p.row <= 4), 'V3_1_1 假想敌：鳍在 M10 上不走顶行 (row 5)');
  assert.deepEqual([oldPts[0].row, oldPts[0].col], [4, 10], 'V3_1 归档假想敌：鳍保持从 (4,10) 出生');
  assert(oldPts.some(p => p.row === 5), 'V3_1 归档假想敌：鳍保持旧上路 (row 5)');
}
for (const id of ['../m04', 'act3autochess_m99', '', null]) assert.equal(loadTerrainMap(root, id, 'initial'), null);
assert.equal(loadTerrainMap(root, 'act3autochess_m04', '../initial'), null);
assert.equal(loadTerrainMap(root, 'act3autochess_m04', 'unite'), null);
assert.equal(Terrain.viewport({}, false), null);
const boss = loadTerrainMap(root, 'act3autochess_m04', 'boss');
assert.equal(Terrain.viewport(boss, true).cells.length, 85);
assert.equal(Terrain.stage({ round: 13, phase: 'assist' }), 'initial');
assert.equal(Terrain.stage({ round: 14, phase: 'prep' }), 'boss');
console.log(`PASS ${matches} map headers, ${placements} placements, ${teammateSnapshots} team syncs, ${routeChecks} route checks, ${bossMirrorChecks} Boss mirrors`);
