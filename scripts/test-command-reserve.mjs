import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { createSpecBuilder, loadSimModules, versionToSpId } from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const { snapshotSig, SimWorkerHostClient } = require('../dist/main/sim-service');
const { ROOT_DIR } = require('./record-helper');
const mods = await loadSimModules(path.join(ROOT_DIR, 'vendor', 'stronghold-sim'));
const spVersion = versionToSpId('V3_1_1');
const raw = mods.getVersionData(spVersion);
mods.setData(raw);
const ctx = { spVersion, raw, ds: new mods.DataSource(raw, null), gds: new Map() };
const builder = createSpecBuilder(mods);
const id = 'aceffect_band_91';
const mark = { id, targetEntityId: 320, confirmed: true };
const chessId = 'chess_char_3_11_a';
const carrier = {
  uid: 320, chessId, charId: 'char_263_skadi', x: 5, y: 7, dir: 2, items: [],
  loadout: { skillIndex: 1, charType: 0, potentialRank: 5 },
};
const hand = {
  ...carrier, uid: 447, slot: 0, handSlot: 0, x: 0, y: 0, dir: 1, items: ['chess_item_1_01_e_a'],
  loadout: { ...carrier.loadout, potentialRank: 1, currentEquip: 'uniequip_002_skadi', cultivateEffectId: 'aceffect_char_2' },
};
const later = { ...hand, uid: 500, slot: 4, handSlot: 4, y: -4 };
const snapshot = {
  gameVersion: 'V3_1_1', modeId: 'mode_multi_abyss', mapId: 'act3autochess_m05',
  round: 11, currentRound: 11, phase: 'prep', seat: 1, isSelf: true, isFutureWave: false, hasLoadouts: true,
  shopLevel: 5, board: [carrier], bench: [later, hand], commandEffectId: id, cmdUses: [mark],
  bonds: [], summons: [], waveActions: [{id:'enemy_1007_slime', count:1, index:0}],
};
const build = patch => builder.buildSpecFromSnapshot({ ...snapshot, ...patch }, ctx);
const { spec, reserveCandidates } = build({});
const player = spec.players[0];
assert.deepEqual(reserveCandidates.map(u => u.uid), [447,500]);
assert.equal(player.units.length, 1);
assert.equal(player.commandMarks.length, 1);
assert.equal(player.contentInfo.handChess, 2);
assert.equal(player.commandReserves.length, 1);
const reserve = player.commandReserves[0];
assert.deepEqual(reserve.items, hand.items);
assert.equal(reserve.potential, 2);
assert.equal(reserve.moduleId, undefined, '普通棋子不启用模组');
const elite = u => ({...u, chessId:'chess_char_3_11_b'});
const golden = build({board:[elite(carrier)],bench:[elite(hand)]}).spec.players[0];
assert.equal(golden.commandReserves[0].moduleId, hand.loadout.currentEquip);
assert.notEqual(golden.units[0].moduleId, golden.commandReserves[0].moduleId);
assert.equal(reserve.cultivate, mods.CULTIVATE_EFFECTS.indexOf(hand.loadout.cultivateEffectId));
assert.equal(reserve.commandReserveFor, 320);
assert.equal(reserve.uid, 447);
assert.ok(!('bonds' in reserve));
assert.deepEqual(build({actualBattle:{kills: 999}, bench:[hand,later]}).spec.players[0].commandReserves, [reserve]);
const unknown = { ...hand, handSlot: undefined };
for (const patch of [
  {cmdUses:[{...mark,confirmed:undefined}]}, {cmdUses:[mark,mark]}, {cmdUses:[{...mark,targetEntityId:447}]},
  {isSelf:false}, {isFutureWave:true}, {commandEffectId:null}, {bench:[]},
  {bench:[unknown]}, {bench:[unknown,later]}, {bench:[hand,{...later,handSlot:0}]},
  {bench:[hand,{...later,uid:447}]}, {bench:[{...hand,uid:320}]},
  {bench:[{...hand,loadout:{...hand.loadout,skillIndex:0}},later]},
]) {
  const p = build(patch).spec.players[0];
  assert.ok(!('commandReserves' in p) && !('commandMarks' in p), JSON.stringify(patch));
}
const sig = (u, command = mark) => snapshotSig({...snapshot,bench:[u],cmdUses:[command]},10);
for (const key of ['skillIndex','potentialRank','currentEquip','cultivateEffectId','charType']) {
  assert.notEqual(sig(hand), sig({...hand,loadout:{...hand.loadout,[key]:null}}));
}
assert.notEqual(sig(hand), sig(unknown));
assert.notEqual(sig(hand), sig(hand,{...mark,confirmed:undefined}));
assert.notEqual(sig(hand), sig({...hand,items:[]}));

// 接到内置引擎时仅注册一次，开局不部署，零伤不消耗，正伤触发一次。
const battle = mods.createBattleFromSpec(spec, ctx.ds, { recordEvents: false });
battle.start();
const allies = battle.players[0].units;
const target = allies.find(u => u.uid === 320);
const reserves = allies.filter(u => u.uid === 447);
assert.equal(reserves.length, 1);
assert.equal(reserves[0].deferDeploy, true);
assert.equal(reserves[0].alive, false);
const calls = [];
const deploy = battle.redeploy.bind(battle);
battle.redeploy = (unit, options) => { calls.push(unit.uid); return deploy(unit, options); };
battle.emit('damaged', { target, amount: 0 });
assert.deepEqual(calls, []);
battle.emit('damaged', { target, amount: 1 });
battle.emit('damaged', { target, amount: 1 });
assert.deepEqual(calls, [447]);
assert.ok(reserves[0].alive);
// 用无攻击无人机隔离战斗伤害，未触发正伤的候补不得占阵亡名额。
const host = new SimWorkerHostClient({
  hostScript: path.join(ROOT_DIR, 'scripts/sim-worker-host.mjs'), spRoot: path.join(ROOT_DIR, 'vendor/stronghold-sim'),
});
try {
  const result = await new Promise((resolve, reject) => host.run({
    id: host.nextId(), priority: 'high', snapshot: {...snapshot, waveActions:[{id:"enemy_1005_yokai",count:1,index:0}]},
    seeds: 1, seedOffset: 0, result: resolve, error: reject,
  }));
  assert.equal(result.errors, 0);
  assert.equal(result.unitStats.find(u => u.uid === 320).avgTaken, 0);
  assert.ok(!result.unitStats.some(u => u.uid === 447));
} finally { host.dispose(); }
console.log('PASS command reserve consumption, slot provenance, snapshot key, carrier stats and delayed deployment');
