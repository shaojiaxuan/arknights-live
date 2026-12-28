import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { checkSkillfulAura, showSkillfulAura } from '../ui/overlay/skillful-aura.ts';

const require = createRequire(import.meta.url);
const { LiveEngine } = require('../dist/engine/engine.js');
const { loadChessData } = require('../dist/engine/chess.js');
const root = fileURLToPath(new URL('../', import.meta.url));

const unit = (x, y, n, skillfulKey) => ({ x, y, n, skillfulKey });
const board = [
  unit(2, 2, '甲', 'a'), unit(2, 4, '乙', 'b'), unit(2, 3, '交叠'),
  unit(3, 3, '对角'), unit(5, 9, '甲'), unit(5, 10, '远端'),
];
const bond = { id: 'skillfulShip', source: 'server', active: true, stackCount: 39, tiers: [2] };
const state = { board, bench: [unit(5, 9, '替补', 'c')], covenants: [bond], mySeat: 1 };
const check = (patch = {}) => checkSkillfulAura({ ...state, ...patch });
const at = (stackCount) => check({ covenants: [{ ...bond, stackCount }] });
const misses = (result) => result.missed.map((m) => m.name);

assert.equal(checkSkillfulAura(null), null);
assert.equal(check({ viewingSeat: 2 }), null);
assert.equal(check({ viewingSeat: 2, covenants: [{ ...bond, active: false, stackCount: 150 }] }), null);
assert.equal(check({ layoutPending: true }), null);
assert.equal(check({ layoutPending: true, covenants: [{ ...bond, active: false, stackCount: 150 }] }), null);
assert.equal(check({ covenants: [{ ...bond, active: false, stackCount: 100 }] }), null);
assert.deepEqual(check({ covenants: [{ ...bond, active: false, stackCount: 101 }] }), {
  active: false, stacks: 101, wide: false, memberCount: 2, minTier: 2, covered: [], missed: [],
});
assert.deepEqual(check({ board: [board[0], unit(3, 3, '甲★', 'a')], covenants: [{ ...bond, active: true, stackCount: 120 }] }), {
  active: false, stacks: 120, wide: false, memberCount: 1, minTier: 2, covered: [], missed: [],
});
assert.deepEqual(check({ board: [unit(5, 10, '远端')], covenants: [{ ...bond, active: false, stackCount: 105 }] }), {
  active: false, stacks: 105, wide: false, memberCount: 0, minTier: 2, covered: [], missed: [],
});
assert.equal(check({ board: [board[0], unit(3, 3, '甲★', 'a')] }), null);
assert.equal(check({ board: [board[0], unit(3, 3, '甲★', 'a')], covenants: [{ ...bond, active: true, stackCount: 100 }] }), null);
assert.equal(check({ board: [board[0], unit(6, 5, '墙', 'b')] }), null);
assert.equal(check({ modeId: 'mode_multi_funny', covenants: [{ ...bond, active: false, stackCount: 150 }] }), null);
assert.equal(check().active, true);
assert.equal(check().memberCount, 2);
assert.equal(check().minTier, 2);
assert.deepEqual(misses(check()), ['对角', '甲', '远端']);
assert.equal(check().covered.length, 6);
assert.equal(at(40).wide, true);
assert.equal(at(40).covered.length, 8);
assert.deepEqual(misses(at(40)), ['甲', '远端']);
assert.equal(at(null).covered.length, 6);
assert.deepEqual(misses(at(null)), ['甲', '远端']);
assert.deepEqual(misses(check({ board: [...board, unit(5, 8, '甲★', 'a')] })), ['对角', '远端']);
assert.deepEqual(misses(check({ board: [board[0], board[1], unit(3, 2, '移动')] })), []);

// 真棋子表与引擎布局合成，含普通 / 精锐、变形同构体 + 两阶手套及调和。
for (const version of ['V3_1', 'V3_1_1']) {
  const { modes } = require(`../vendor/stronghold-sim/data/versions/act3autochess-${version.toLowerCase()}/config.json`);
  for (const [modeId, mode] of Object.entries(modes)) {
    assert.equal(!check({ modeId, covenants: [] }), !!mode.inactiveBondIds?.includes(bond.id), modeId);
  }
  const data = loadChessData(root, version);
  const engine = new LiveEngine(data, 1, true);
  const find = (id) => [...data.chessBonds].find(([, bonds]) => bonds.includes(id))[0];
  const gloves = Object.entries(data.attributionRules.giveBondItems)
    .filter(([, bond]) => bond === 'skillfulShip').map(([id]) => Number(id));
  assert.equal(gloves.length, 2);
  for (const glove of gloves) {
    const chars = [
      { entityId: 1, chess: find('skillfulShip'), equips: [] },
      { entityId: 2, chess: 0, equips: [11, 12] },
      { entityId: 3, chess: find('maniShip'), equips: [] },
    ];
    engine.roster = { chars, items: [
      { entityId: 11, chess: data.attributionRules.canGiveBondItems[0] },
      { entityId: 12, chess: glove },
    ] };
    const positions = chars.map(({ entityId: e }) => ({ e, x: 3, y: e * 3, f: 0, d: 1 }));
    engine.applyLayout(positions);
    const aura = checkSkillfulAura(engine.current);
    assert.deepEqual(misses(aura), [engine.current.board[2].n]);
    chars[1].equips = [12];
    engine.applyLayout(positions);
    assert.equal(checkSkillfulAura(engine.current), null, '仅装备手套不能获得灵巧');
  }
}
console.log('灵巧覆盖、边界、成员识别与两版装备规则通过');

const layout = { sim: { visible: true }, boss_predict: { visible: true } };
for (const phase of ['idle', 'prematch', 'decision', 'prep', 'combat', 'boss_prep', 'boss_combat']) {
  assert.equal(showSkillfulAura(phase, {}, layout, false), phase === 'boss_prep');
  assert.equal(showSkillfulAura(phase, { widgetsHidden: true }, layout, false), false);
  assert.equal(showSkillfulAura(phase, { calibrating: true }, layout, false), false);
}
assert.equal(showSkillfulAura('boss_prep', {}, { sim: { visible: true }, boss_predict: { visible: false } }, false), false);
assert.equal(showSkillfulAura('boss_prep', {}, layout, true), false);
