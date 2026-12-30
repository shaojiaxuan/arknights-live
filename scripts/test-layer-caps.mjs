// 独立于本地录包，覆盖内置数据中所有有战中叠层上限的自带和授予特质。
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createSpecBuilder, loadSimModules, versionToSpId } from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const { SimWorkerHostClient } = require('../dist/main/sim-service');
const { CovenantAttributor } = require('../dist/engine/attribution');
const { loadChessData } = require('../dist/engine/chess');
const root = fileURLToPath(new URL('../', import.meta.url));
const spRoot = path.join(root, 'vendor/stronghold-sim');
const mods = await loadSimModules(spRoot);
const { buildSpecFromSnapshot } = createSpecBuilder(mods);
const command = 'aceffect_band_87';
const op = (uid, chessId, x, y, dir = 1) => ({ uid, chessId, x, y, dir, items: [] });

function snapshot(board, bondIds, round = 10) {
  return {
    gameVersion: 'V3_1_1', modeId: 'mode_single_20', mapId: 'act3autochess_m03',
    seat: 1, isSelf: true, round, currentRound: round, phase: 'prep', isFutureWave: false,
    bandId: 'band_limit', commandEffectId: command, cmdUses: [{ id: command, targetEntityId: 1 }],
    board, bonds: bondIds.map(id => ({ id, count: 4, active: true, layers: 0 })),
    waveActions: [{ id: 'enemy_1007_slime', count: 2, index: 0 }],
  };
}

for (const version of ['V3_1', 'V3_1_1']) {
  const spVersion = versionToSpId(version);
  const raw = mods.getVersionData(spVersion);
  mods.setData(raw);
  mods.setGameData(raw);
  const ctx = { spVersion, raw, ds: new mods.DataSource(raw, null), gds: new Map() };
  const operators = new Set();
  let checked = 0;
  for (const c of Object.values(raw.chess)) {
    for (const id of c.garrisonIds || []) {
      const g = raw.garrisons[id];
      if (g?.eventType !== 'IN_BATTLE') continue;
      const grant = g.bbStr?.give_garrison_id;
      const trait = grant ? raw.garrisons[grant] : g;
      const base = trait.bb.max_add_count_per_battle;
      if (!(base > 0)) continue;
      // 华法琳授予身前干员，精锐荒芜拉普兰德授予叙拉古干员（伺夜）。
      const receiver = g.battleRuneKey === 'give_garrison_to_all' ? 'chess_char_3_14_a' : 'chess_char_3_16_b';
      const carrier = op(1, grant ? receiver : c.chessId, 3, 4);
      const board = [carrier, op(2, 'chess_char_5_20_a', 3, 5)];
      if (grant) board.push(op(3, c.chessId, 3, 3));
      const snap = snapshot(board, raw.chess[carrier.chessId].bonds);
      snap.gameVersion = version;
      const { spec } = buildSpecFromSnapshot(snap, ctx);
      const battle = mods.createBattleFromSpec({ ...spec, spawns: [] }, ctx.ds, {
        recordEvents: false, logger: { info() {}, debug() {}, warn() {}, error() {} },
      });
      battle.start();
      const inst = battle._garInstances.find(i => i.unit.uid === 1 && i.gid === trait.garrisonId);
      assert.equal(inst?.cap, Math.ceil(base * 1.3 - 1e-9) + 10, `${version} ${c.name} ${id}`);
      operators.add(c.charId);
      checked++;
    }
  }
  assert.ok(operators.size >= 30);
  console.log(`[PASS] ${version} 坚雷 + Mon3tr：${operators.size} 名干员，${checked} 项战中特质`);
}

const mixed = snapshot([
  op(1, 'chess_char_4_18_a', 3, 4), op(2, 'chess_char_4_26_a', 3, 3),
  op(3, 'chess_char_5_20_a', 3, 5), op(4, 'chess_char_5_11_a', 5, 7),
], ['arcaneShip', 'preciShip']);
// 复现 R13 空弦同时承接普通及精锐华法琳，灵巧身份使凛御银灰生效。
const dual = snapshot([
  { ...op(1, 'chess_char_3_16_b', 3, 5), items: ['chess_item_2_10_e_a', 'chess_item_6_03_e_a'] },
  op(2, 'chess_char_4_26_a', 4, 5, 2), op(3, 'chess_char_4_26_b', 3, 4),
  op(4, 'chess_char_5_20_b', 4, 6), op(5, 'chess_char_5_08_a', 2, 5, 0),
], ['preciShip', 'visiShip', 'skillfulShip'], 13);
// 纯烬艾雅法拉：单盟约上限 20/40，双盟约分别上限合计 40/80，单盟约已满 999 时只计剩余盟约。
const eyjaOneNormal = snapshot([op(1, 'chess_char_5_01_a', 2, 4)], ['lethaniaShip']);
eyjaOneNormal.cmdUses = [];
const eyjaTwoNormal = snapshot([op(1, 'chess_char_5_01_a', 2, 4)], ['lethaniaShip', 'docShip']);
eyjaTwoNormal.cmdUses = [];
const eyjaTwoElite = snapshot([op(1, 'chess_char_5_01_b', 2, 4)], ['lethaniaShip', 'docShip']);
eyjaTwoElite.cmdUses = [];
const eyjaOneFull = snapshot([op(1, 'chess_char_5_01_a', 2, 4)], ['lethaniaShip', 'docShip']);
eyjaOneFull.cmdUses = [];
eyjaOneFull.bonds[0].layers = 999;

const extra = snapshot([
  op(1, 'chess_char_5_01_a', 2, 4), op(2, 'chess_char_5_20_a', 2, 5), op(3, 'chess_char_5_26_a', 2, 3),
], ['lethaniaShip', 'docShip']);
extra.bonds[0].layers = 990;
extra.waveActions[0].count = 60; // 延长战斗，让纯烬艾雅法拉实际打满。

const data = loadChessData(root);
const ids = new Map([...data.charIds, ...data.itemIds].map(([id, key]) => [key, id]));

// 检查战中 339 消息归因使用的各来源单盟约上限，避免只修正推演显示。
function checkRouting(snap, expected) {
  const attr = new CovenantAttributor(data);
  const { round } = snap;
  const board = snap.board.map(u => ({
    id: u.uid, chess: ids.get(u.chessId), golden: u.chessId.endsWith('_b'),
    x: u.x, y: u.y, dn: u.dir, equipChesses: u.items.map(i => ids.get(i)),
  }));
  const roster = { board, bench: [] };
  const table = { rows: snap.bonds.map(b => ({
    identifier: data.bonds.get(b.id).identifier, active: true, count: b.count, tier: 1, stackCount: 0, maxCount: 4,
  })) };
  attr.onRoundStart(round);
  attr.onMetaUpdate(null, null, command);
  for (const use of snap.cmdUses) attr.onClientAction(376, 1000, use);
  const sync = { source: '302', table, round, prevPhase: 'prep', nextRoster: roster };
  attr.onBondSync({ ...sync, nextPhase: 'prep', prevRoster: null });
  attr.onBondSync({ ...sync, nextPhase: 'battle', prevRoster: roster });
  const { slots } = attr.battleGrantRouting.get(1);
  assert.deepEqual(Object.fromEntries(slots.map(s => [s.owner.id, s.capPerBond])), expected);
}

const host = new SimWorkerHostClient({ hostScript: path.join(root, 'scripts/sim-worker-host.mjs'), spRoot });
async function stats(snapshot) {
  const ret = await new Promise((resolve, reject) => host.run({
    id: host.nextId(), priority: 'high', snapshot, seeds: 1, seedOffset: 0, result: resolve, error: reject,
  }));
  assert.equal(ret.errors, 0);
  return new Map(ret.unitLayerStats.map(u => [u.uid, u]));
}

function check(unit, base, cap, boosts) {
  assert.equal(unit.baseCap, base);
  assert.equal(unit.cap, cap);
  assert.deepEqual(unit.capBoosts.map(b => [b.name, b.delta]), boosts);
}

try {
  // 整备区有同盟约替补时，临光仍可能多次叠层，不能把自身上限压成两份单次收益。
  for (const [rank, base] of [['a', 12], ['b', 24]]) {
    const nearl = snapshot([
      op(1, 'chess_char_6_05_' + rank, 2, 4), op(2, 'chess_char_5_11_b', 5, 7),
    ], ['kazimierzShip', 'raidShip'], 13);
    nearl.mapId = 'act3autochess_m02';
    nearl.cmdUses = [];
    nearl.bench = [{ uid: 3, chessId: 'chess_char_6_05_a', slot: 0, items: [] }];
    const unit = (await stats(nearl)).get(1);
    check(unit, base * 2, (base + 14) * 2, [['薇薇安娜', 28]]);
    assert.deepEqual(unit.capBonds.map(b => b.cap), [base + 14, base + 14]);
    const withoutReserve = (await stats({ ...nearl, bench: [] })).get(1);
    assert.equal(unit.cap, withoutReserve.cap);
  }
  const cmd = '坚雷·正直教官';
  // ceil(7 × (1 + 60% + 75%)) + 13 = 30，精锐为 46，分别作用于三个盟约。
  checkRouting(dual, { 2: 30, 3: 46 });
  const pair = await stats(dual);
  check(pair.get(2), 21, 90, [['凛御银灰', 18], ['Mon3tr', 12], [cmd, 39]]);
  check(pair.get(3), 42, 138, [['凛御银灰', 33], ['Mon3tr', 24], [cmd, 39]]);
  const silver = { ...dual, board: [...dual.board.slice(0, 3), op(5, 'chess_char_5_08_b', 2, 5, 0)] };
  checkRouting(silver, { 2: 31, 3: 48 });
  check((await stats(silver)).get(2), 21, 93, [['凛御银灰', 33], [cmd, 39]]);

  // 霍尔海雅自身及华法琳授予的上限分别为 11 + 10 + 7 和 10 + 10 + 7。
  for (const board of [mixed.board, [...mixed.board].reverse()]) {
    const snap = { ...mixed, board };
    checkRouting(snap, { 1: 28, 2: 27 });
    const result = await stats(snap);
    const boosts = [['Mon3tr', 6], [cmd, 20], ['薇薇安娜', 14]];
    check(result.get(1), 16, 56, boosts);
    check(result.get(2), 14, 54, boosts);
  }
  const commandOnly = { ...mixed, board: mixed.board.slice(0, 2) };
  checkRouting(commandOnly, { 1: 18, 2: 17 });
  check((await stats(commandOnly)).get(2), 14, 34, [[cmd, 20]]);
  const noCommand = { ...mixed, cmdUses: [] };
  checkRouting(noCommand, { 1: 18, 2: 17 });
  check((await stats(noCommand)).get(2), 14, 34, [['Mon3tr', 6], ['薇薇安娜', 14]]);

  // 纯烬艾雅法拉每盟约 26 + 10，再按步长 2 加 18 次阿米娅，另一盟约只剩 9 层。
  const eyja = (await stats(extra)).get(1);
  check(eyja, 29, 63, [['Mon3tr', 6], [cmd, 10], ['阿米娅', 18]]);
  assert.equal(eyja.avgLayers, 63);
  assert.deepEqual(eyja.capBonds, [{ id: 'docShip', name: '聚合', cap: 54 }, { id: 'lethaniaShip', name: '莱塔尼亚', cap: 9 }]);

  // 复现 Issue #15：单盟约 20（无拆分），双盟约普通 40 (20×2) / 精锐 80 (40×2)，一盟约 999 满层时仅计另一盟约 20。
  const e1 = (await stats(eyjaOneNormal)).get(1);
  assert.equal(e1.cap, 20);
  assert.equal(e1.capBonds, undefined);
  const e2 = (await stats(eyjaTwoNormal)).get(1);
  assert.equal(e2.cap, 40);
  assert.deepEqual(e2.capBonds, [{ id: 'docShip', name: '聚合', cap: 20 }, { id: 'lethaniaShip', name: '莱塔尼亚', cap: 20 }]);
  const e2b = (await stats(eyjaTwoElite)).get(1);
  assert.equal(e2b.cap, 80);
  assert.deepEqual(e2b.capBonds, [{ id: 'docShip', name: '聚合', cap: 40 }, { id: 'lethaniaShip', name: '莱塔尼亚', cap: 40 }]);
  const eClip = (await stats(eyjaOneFull)).get(1);
  assert.equal(eClip.cap, 20);
  assert.equal(eClip.capBonds, undefined);
  assert.equal(pair.get(2).capBonds.length, 3);
  assert.equal(pair.get(2).capBonds.reduce((s, b) => s + b.cap, 0), pair.get(2).cap);
  console.log('[PASS] 叠层上限、加成明细、多盟约分计与战中归因');
} finally {
  host.dispose();
}
