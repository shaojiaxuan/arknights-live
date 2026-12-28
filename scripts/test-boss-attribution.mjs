/** 用 vendor 实际属性聚合和伤害结算函数生成输入，反事实期望值独立手算。 */
import assert from 'node:assert/strict';
import { Unit } from '../vendor/stronghold-sim/server/sim/units.js';
import { makeBuff } from '../vendor/stronghold-sim/server/sim/buffs.js';
import { makeDamageInfo } from '../vendor/stronghold-sim/server/sim/attack/helpers.js';
import { calculateBaseDamage, estimateTargetDamage, mitigate } from '../vendor/stronghold-sim/server/sim/attack/calculation.js';
import { explainBossHit } from './boss-attribution.mjs';

const mods = { Unit, calculateBaseDamage, estimateTargetDamage, mitigate };
const raw = { items: { equip: { name: '测试装备' } }, bonds: { kjeragShip: { name: '谢拉格' } } };
const battle = { tickCount: 30, time: 1 };
const op = (name, atk = 0) => new Unit({ name, side: 'ally', kind: 'op', base: { atk } });
const boss = (base = {}) => new Unit({ side: 'enemy', kind: 'enemy', base });
function add(unit, key, mods, source, stacks = 1) {
  unit.buffs.push(makeBuff({ key, mods, source, stacks }));
  unit.markDirty();
}
function hit(source, target, input, dynamic = [], output = 1) {
  const ss = source?.s, ts = target.s;
  const dmg = makeDamageInfo({ isAttack: true, amount: ss?.atk, ...input });
  if (dmg.type === 'arts' && dmg.calculation !== 'resolved') dmg.amount += ts.artsAttackAddition;
  const final = calculateBaseDamage(dmg, dmg.type, ts, ss, target) * output;
  const estimate = estimateTargetDamage(final, dmg.type, ts);
  const ctx = { source, target, credit: source, dmg };
  return explainBossHit({ battle, ctx, estimate, ss, ts, final, dynamic, mods, raw });
}
const near = (x, y) => assert.ok(Number.isFinite(x) && Math.abs(x - y) < 1e-6, x + ' ≠ ' + y);

{
  const u = op('术师', 200000), t = boss({ res: 20 });
  const lisa = op('铃兰');
  lisa.skill = { active: true, id: 'skchr_lisa_3' };
  add(u, 'skill:own', { atkPct: 0.25 }, u);
  add(u, 'inspire', { atkFlat: 40000 }, op('魔王'));
  add(t, 'fragile', { dmgTakenMul: 1.4 }, lisa);
  add(t, 'saria:calcify', { artsTakenMul: 1.5 });
  add(t, 'freeze', { resFlat: -15 }, op('耶拉'));
  add(u, 'bond:kjerag', { dmgDealtMul: 1.1 });
  const row = hit(u, t, { type: 'arts', mul: 1.5 }, [{ key: 'bond:kjerag:cold', mul: 1.5, amount: 1 }]);
  near(row.snapshot.estimate, 300000 * 0.95 * 1.4 * 1.5 * 1.1 * 1.5);
  near(row.base, 200000 * 1.25 * 0.8);
  assert.deepEqual(new Set(row.sources), new Set([
    '谢拉格挂冰（耶拉）', '魔王 S2 鼓舞', '谢拉格', '铃兰 S3 脆弱', '塞雷娅 S3 法伤', '耶拉 冻结减抗',
  ]));
  assert.ok(Array.isArray(row.sourceDetails) && row.sourceDetails.length === row.sources.length);
  const lisaDetail = row.sourceDetails.find(d => d.label === '铃兰 S3 脆弱');
  assert.ok(lisaDetail && Math.abs(lisaDetail.mul - 1.4) < 1e-6 && lisaDetail.without < row.snapshot.estimate);
  assert.equal(row.snapshot.attack.atk, 300000);
  assert.equal(row.snapshot.defense.res, 5);
  assert.equal(row.snapshot.dynamic[0].mul, 1.5);
  assert.equal(row.approximate, false);
  lisa.name = '后续状态';
  t.buffs[0].mods.dmgTakenMul = 1;
  assert.equal(row.snapshot.debuffs[0].source.name, '铃兰');
  assert.equal(row.snapshot.debuffs[0].mods.dmgTakenMul, 1.4);
  assert.doesNotThrow(() => JSON.stringify(row));
}

{
  // 装备属性叠层和命中时的增幅、穿透同时生效。天赋自减防与自身技能保留。
  const u = op('输出', 400000), t = boss({ def: 200000 });
  add(u, 'item:equip#2:stat', { atkPct: 0.1 }, null, 2);
  add(t, 'defDown', { defMul: 0.5 }, op('减防'));
  add(t, 'self', { defFlat: -10000 }, u);
  add(t, 'saria:calcify', { artsTakenMul: 1.5 });
  const row = hit(u, t, { type: 'phys', amount: 720000, defIgnorePct: 0.75, mul: 2 },
    [{ key: 'item:equip', amount: 1.5, mul: 2, defIgnorePct: 0.5 }]);
  near(row.base, 400000 - 190000 * 0.75);
  assert.deepEqual(row.sources, ['测试装备', '减防']);
  assert.equal(row.snapshot.defense.def, 95000);
  const bypass = hit(u, t, { type: 'phys', defIgnorePct: 1 });
  assert.deepEqual(bypass.sources, ['测试装备'], '穿透已满不能误算减防');
  near(bypass.base, 400000);
}

{
  const u = op('术师', 300000), t = boss({ res: 60 });
  add(t, 'mark', { resFlat: -20, artsAttackAddition: 3000 }, op('逻各斯'));
  add(u, 'inspire', { atkFlat: 100000 }, op('魔王'));
  const row = hit(u, t, { type: 'arts', isAttack: false, isSkill: true, tags: ['skill', 'dot', 'ifrit:burn'] }, [], 2);
  near(row.snapshot.estimate, 403000 * 0.6 * 2);
  near(row.base, 300000 * 0.4 * 2);
  assert.equal(row.approximate, true);
  assert.deepEqual(row.sources, ['魔王 S2 鼓舞', '逻各斯']);
  const fixed = hit(u, t, { type: 'arts', amount: 500000, isAttack: false, isSkill: true, tags: ['skill', 'logosPerish'] });
  near(fixed.base, 200000);
  assert.deepEqual(fixed.sources, ['逻各斯']);
  const resolved = hit(u, t, { type: 'arts', amount: 305000, calculation: 'resolved' });
  near(resolved.base, 305000);
  assert.deepEqual(resolved.sources, []);
}

{
  const t = boss({ res: 40 });
  add(t, 'resDown', { resFlat: -20 }, op('减抗'));
  add(t, 'fragile', { dmgTakenMul: 1.5 }, op('易伤'));
  add(t, 'elemFragile', { elementalTakenMul: 2 }, op('元素'));
  const row = hit(null, t, { type: 'elemental', amount: 180000 });
  near(row.base, 180000);
  assert.deepEqual(row.sources, ['元素 元素脆弱']);
  const loss = explainBossHit({ battle, ctx: { target: t, dmg: { type: 'arts' } }, ts: t.s,
    estimate: 320000, lossInput: 400000, mods, raw });
  near(loss.base, 240000);
  assert.deepEqual(loss.sources, ['减抗']);
  t.markDirty();
  const direct = explainBossHit({ battle, ctx: { target: t, dmg: { type: 'true' } },
    estimate: 300000, lossInput: 300000, mods, raw });
  assert.equal(direct.base, 300000);
  assert.equal(t._dirty, true, '只读探针不能触发原单位惰性面板更新');
}
{
  // 炸弹和雷击等不标 isAttack，部分元素伤害和 DOT 也按攻击力结算。
  const u = op('输出', 200000), t = boss();
  add(u, 'inspire', { atkFlat: 100000 }, op('魔王'));
  add(u, 'item:equip', { atkScaleMul: 1.5 });
  for (const tag of ['wisdel:bomb', 'wisdel:shock', 'leizi2:thunder', 'droneAttack', 'judge:thorns', 'funnel']) {
    const row = hit(u, t, { type: 'arts', amount: 450000, isAttack: false, tags: [tag] });
    near(row.base, 200000);
    assert.deepEqual(row.sources, ['魔王 S2 鼓舞', '测试装备'], tag);
  }
  for (const type of ['arts', 'elemental']) {
    const row = hit(u, t, { type, isAttack: false, calculation: 'precomputed', tags: ['talent', 'logosLexicon'] });
    near(row.base, 200000);
    assert.deepEqual(row.sources, ['魔王 S2 鼓舞'], type);
  }
  const dot = hit(u, t, { type: 'elemental', isAttack: false, tags: ['dot', 'module', 'ifrit:meltdown'] });
  near(dot.base, 200000);
  assert.deepEqual(dot.sources, ['魔王 S2 鼓舞']);
  for (const tag of ['dot', 'talent', 'skill']) {
    const row = hit(u, t, { type: 'arts', isAttack: false, isSkill: tag === 'skill', tags: [tag] });
    assert.equal(row.base, null, tag);
    assert.equal(row.approximate, true);
    assert.deepEqual(row.sources, []);
    assert.equal(row.snapshot.estimate, 300000);
  }
}

{
  const u = op('输出', 250000), t = boss(), lisa = op('铃兰');
  add(t, 'fragile', { dmgTakenMul: 1.4 }, lisa);
  for (const index of [0, 1, 2]) {
    lisa.skill = { active: index !== 2, id: 'skchr_lisa_' + (index + 1) };
    assert.deepEqual(hit(u, t, {}).sources, ['铃兰 脆弱'], '一二技能或未开启的三技能不应标注 S3');
  }
  lisa.skill = { active: true, def: { index: 2 } };
  assert.deepEqual(hit(u, t, {}).sources, ['铃兰 S3 脆弱']);
}

console.log('Boss 去拐归因通过：四拐、装备与穿透、减防减抗、固定伤、无来源、流失及快照隔离');

// 赤刃明霄陈 S3 龙剑气，生命比例主导时不按攻击力缩小；降攻后可以切换到比例项。
{
  const u = op('赤刃明霄陈', 1000);
  u.skill = { id: 'skchr_chen3_3', bb: { hp_ratio: 0.05, projectile_min_atk_scale: 10 } };
  const t = boss({ maxHp: 10000000, def: 1000, res: 30 });
  add(u, 'inspire', { atkFlat: 1000 }, op('魔王'));
  add(u, 'bond:kjerag', { dmgDealtMul: 2 });
  const wave = amount => hit(u, t, { type: 'phys', isSkill: true, isAttack: false, amount, tags: ['skill', 'chen3:wave'] });
  t.hp = 10000000;
  const high = wave(500000);
  near(high.base, 499000);
  assert.deepEqual(high.sources, ['谢拉格']);
  t.hp = 4000000;
  const mid = wave(200000);
  near(mid.base, 199000);
  assert.ok(mid.base < 300000 && mid.snapshot.estimate >= 300000);
  t.hp = 300000;
  near(wave(20000).base, 14000);
}

// 减抗时剑气走法术，去掉该来源后物理更优，恰好从触限降到黄警。
{
  const u = op('赤刃明霄陈', 1000);
  u.skill = { id: 'skchr_chen3_3', bb: { hp_ratio: 0.05, projectile_min_atk_scale: 10 } };
  const t = boss({ maxHp: 6000000, def: 600, res: 30 });
  t.hp = 6000000;
  add(t, 'resDown', { resFlat: -40 }, op('削弱者'));
  const row = hit(u, t, { type: 'arts', isSkill: true, isAttack: false, amount: 300000, tags: ['skill', 'chen3:wave'] });
  near(row.base, 299400);
  assert.deepEqual(row.sources, ['削弱者 减抗']);
}

{
  const u = op('锏', 1000), t = boss({ def: 800 });
  u.skill = { id: 'skchr_blkkgt_3', active: false };
  add(u, 'inspire', { atkFlat: 4000 }, op('魔王'));
  add(u, 'bond:kjerag', { dmgDealtMul: 1.25 });
  add(t, 'cold', {}, op('帕拉斯'));
  const row = hit(u, t, { type: 'phys', amount: 5000 * 20, mul: 3.04 * 1.1,
    isAttack: false, isSkill: true, tags: ['skill', 'slash'] }, [{ key: 'bond:kjerag:cold', mul: 3.04 }]);
  near(row.base, (1000 * 20 - 800) * 1.1);
  assert.ok(row.sources.includes('谢拉格挂冰（帕拉斯）') && row.sources.includes('魔王 S2 鼓舞'));
}
