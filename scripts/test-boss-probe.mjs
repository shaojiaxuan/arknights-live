// 使用真实模板和内容逻辑，两版数据、两枚种子均逐字节比较。无需私有录包。
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createSpecBuilder, loadSimModules, versionToSpId } from './sim-spec-builder.mjs';
import { runBossPrediction } from './sim-boss.mjs';
import { createBossProbe } from './boss-probe.mjs';
import { loseHp } from '../vendor/stronghold-sim/server/sim/attack/health.js';

const mods = await loadSimModules(fileURLToPath(new URL('../vendor/stronghold-sim/', import.meta.url)));
const builder = createSpecBuilder(mods);
const limit = mods.BOSS_HIT_LIMIT;
assert.equal(limit, 300000);
assert.equal(mods.BOSS_PROBE_VERSION, 1);

// 物理流失保留减免前数值，护卫、训练、旁路流失不进入观察器。
{
  const calls = [];
  const stats = { def: 1000 };
  const target = { isBoss: true, alive: true, s: stats, _s: stats };
  const ctx = { target, dmg: { type: 'phys' } };
  const battle = {
    kind: 'hidden', fx() {},
    bossHitProbe: { hit(_ctx, estimate, ss, ts, final, lossInput) {
      calls.push({ estimate, ss, ts, final, lossInput });
    } },
  };
  assert.equal(loseHp(battle, ctx, 301000), 0);
  assert.deepEqual(calls, [{ estimate: limit, ss: null, ts: stats, final: limit, lossInput: 301000 }]);
  // 不给非首领目标和训练战启用隐含的限伤或探针。
  for (const [kind, isBoss] of [['boss', false], ['training', true]]) {
    battle.kind = kind;
    target.isBoss = isBoss;
    target.hp = 1e6;
    target.stats = { taken: 0 };
    battle._hooks = {};
    battle._ev = () => {};
    assert.equal(loseHp(battle, ctx, 301000), limit);
  }
  assert.equal(calls.length, 1);
}

// 用相同的普通攻击、减免前流失、旁路流失、冰冻增伤输入消除随机触限的偶然性。
// 保留首领、干员、装备、盟约和伤害结算的全部原生逻辑。
function exercise(battle, checks) {
  const source = battle.allyUnits.find(u => u.uid === 1);
  const target = battle.enemies.find(e => e.isBoss && e.alive);
  if (!target || !source?.alive) return;
  const loss = (amount, noHitLimit = false) =>
    battle.dealHPLose({ source, target, amount, type: 'true', noHitLimit });
  checks.push(loss(269999), loss(269999.25), loss(299999), loss(299999.25), loss(limit), loss(limit, true));
  battle.applyStatus(target, 'cold', { force: true, duration: 3, source });
  checks.push(battle.dealDamage({ source, target, amount: 250000, type: 'true', isAttack: true }));
}

async function run(ctx, input, attachProbe) {
  const battles = [];
  const observed = {
    ...mods,
    createBattleFromSpec(spec, ds, opts) {
      const battle = mods.createBattleFromSpec(spec, ds, { ...opts, recordEvents: true });
      const checks = [];
      battles.push({ battle, checks });
      battle.on('tick', () => {
        if (!checks.length) exercise(battle, checks);
        // 让首领和干员继续正常战斗 5 秒，再结算。末击无来源且绕过限伤。
        if (battle.time >= 5) {
          const target = battle.enemies.find(e => e.isBoss && e.alive);
          if (target) battle.dealHPLose({ target, amount: input.boss.maxHp, noHitLimit: true });
        }
      });
      return battle;
    },
  };
  const { elapsedMs, ...prediction } = await runBossPrediction(input, ctx, observed, builder, { attachProbe });
  assert.equal(prediction.errors, 0);
  assert.equal(battles.length, 2);
  const states = battles.map(({ battle, checks }) => {
    assert.deepEqual(checks, [269999, 269999.25, 299999, 0, 0, limit, 0], '整击撤销、取整边界、旁路和叠拐');
    return {
      result: battle.result(), rng: battle.rng.state(), events: battle.drainEvents(),
      snapshot: battle.snapshot(), hits: battle.leaderHits(), byPlayer: battle.sharedBoss.byPlayer,
    };
  });
  return { prediction, states };
}

// V8 序列化会因内部数组存储形式不同而变化。先严格比较结构，再逐个比较
// IEEE 754 双精度位模式（含 -0 和 NaN），保留 Map 记录和事件顺序。
function compareBattle(actual, reference) {
  assert.deepEqual(actual, reference);
  const encode = result => Buffer.from(JSON.stringify(result, (_, value) => {
    if (typeof value === 'number') {
      const bytes = Buffer.allocUnsafe(8);
      bytes.writeDoubleBE(value);
      return bytes.toString('hex');
    }
    if (value instanceof Map || value instanceof Set) return [...value];
    return value;
  }));
  assert.ok(encode(actual).equals(encode(reference)), '战斗数值或事件顺序发生变化');
}

for (const [gameVersion, round, id] of [['V3_1', 14, 'boss_1'], ['V3_1_1', 15, 'boss_8']]) {
  const spVersion = versionToSpId(gameVersion);
  const raw = mods.getVersionData(spVersion);
  const ctx = { spVersion, raw, ds: new mods.DataSource(raw), gds: new Map() };
  const input = {
    gameVersion, round, modeId: 'mode_single_20', mapId: 'act3autochess_m03',
    seat: 1, isSelf: true, hp: 20,
    boss: { id, round, hidden: round === 15, groups: [], maxHp: 2000000 },
    board: [{ uid: 1, chessId: 'chess_char_1_06_a', x: 3, y: 5, dir: 1, items: ['chess_item_4_04_e_a'] }],
    bonds: [{ id: 'kjeragShip', count: 3, active: true, layers: 100 }],
  };
  const reference = await run(ctx, input);
  const probe = createBossProbe(mods, raw, 'seat-1');
  const enabled = await run(ctx, input, probe.attach);
  compareBattle(enabled, reference);
  assert.equal(probe.failures, 0);
  const loss = probe.rows().find(r => r.skill === '流失');
  assert.equal(loss.peak, limit);
  assert.equal(loss.count, 4);
  assert.equal(loss.loss, 4 * limit);
  const boosted = probe.rows().find(r => r.skill !== '流失');
  assert.equal(boosted.count, 2);
  assert.ok(boosted.peak >= limit && Math.abs(boosted.base - 250000) < 0.001);
  assert.ok(boosted.snapshot.dynamic.some(d => d.key === 'bond:kjerag:cold' && d.mul > 1));
  assert.ok(boosted.snapshot.dynamic.some(d => d.key === 'item:chess_item_4_04_e_a' && d.mul > 1));

  const calls = [];
  const broken = await run(ctx, input, battle => {
    battle.bossHitProbe = {
      hit(_ctx, estimate, _ss, _ts, _final, lossInput) {
        if (lossInput != null) calls.push(estimate);
        throw new Error('broken hit observer');
      },
      factor() { throw new Error('broken factor observer'); },
    };
  });
  assert.deepEqual(calls, [...Array(2)].flatMap(() => [269999.25, 299999, 299999.25, limit]));
  compareBattle(broken, reference);
  console.log(`PASS ${gameVersion} R${round} 关闭/开启/异常探针，双种子逐字节一致`);
}

// 同一技能前期本体已触限、后期仅加拐才触限。两种输入顺序都必须可定位。
for (const order of [[320000, 250000], [250000, 320000]]) {
  const probe = createBossProbe(mods, {}, 'p');
  const battle = { time: 1 };
  probe.attach(battle, 'p', 1);
  const source = new mods.Unit({ name: '输出', side: 'ally', kind: 'op', ownerId: 'p', uid: 1, base: { atk: 1000 } });
  const target = new mods.Unit({ name: '首领', side: 'enemy', kind: 'enemy', base: {} });
  for (const amount of order) {
    const dmg = { amount, type: 'true', isSkill: true, mul: 1.4 };
    battle.bossHitProbe.factor(dmg, 'bond:kjerag:cold', 1.4, 1);
    battle.bossHitProbe.hit({ source, target, credit: source, dmg }, amount * 1.4, source.s, target.s, amount * 1.4);
  }
  assert.equal(probe.failures, 0);
  assert.deepEqual(probe.rows().map(row => [row.cause, row.count, row.peak, row.base]), [
    ['self', 1, 448000, 320000], ['assisted', 1, 350000, 250000],
  ]);
}

// 赤刃明霄陈炎龙剑气（chen3:wave）豁免，但普通 S3 斩击（chen3:slash）与特殊标签仍保留，且 seed 1 产出 timeline。
{
  const probe = createBossProbe(mods, {}, 'p');
  const handlers = new Map();
  const battle = {
    time: 2,
    tickCount: 6,
    allyUnits: [],
    on(ev, fn) {
      if (!handlers.has(ev)) handlers.set(ev, []);
      handlers.get(ev).push(fn);
    },
  };
  const chen = new mods.Unit({ name: '赤刃明霄陈', side: 'ally', kind: 'op', ownerId: 'p', uid: 10, base: { atk: 1000 } });
  chen.skill = { active: true, def: { index: 2 }, id: 'skchr_chen3_3' };
  const blaze = new mods.Unit({ name: '烛煌', side: 'ally', kind: 'op', ownerId: 'p', uid: 11, base: { atk: 1000 } });
  blaze.skill = { active: false, def: { index: 2 }, id: 'skchr_blaze2_3' };
  const target = new mods.Unit({ name: '首领', side: 'enemy', kind: 'enemy', base: {} });
  target.isBoss = true;
  battle.allyUnits = [chen, blaze];
  probe.attach(battle, 'p', 1);

  for (const fn of handlers.get('tick') ?? []) fn();
  // 1) 火陈炎龙剑气（500万）应被豁免，不出现在限伤表中
  battle.bossHitProbe.hit(
    { source: chen, target, credit: chen, dmg: { amount: 5_000_000, type: 'phys', isSkill: true, tags: ['skill', 'chen3:wave'] } },
    5_000_000, chen.s, target.s, 5_000_000,
  );
  assert.equal(probe.rows().length, 0, 'chen3:wave 应豁免不报限伤');

  // 2) 火陈普通技能斩击与烛煌一天赋熔点引爆应正常捕获，且标签精准
  battle.time = 6;
  for (const fn of handlers.get('damageApplied') ?? []) {
    fn({ source: blaze, credit: blaze, target, amount: 80000, dmg: { isAttack: true, type: 'arts', tags: [] } });
  }
  battle.time = 10;
  battle.bossHitProbe.hit(
    { source: chen, target, credit: chen, dmg: { amount: 350000, type: 'phys', isSkill: true, tags: ['skill', 'chen3:s3'] } },
    350000, chen.s, target.s, 350000,
  );
  battle.bossHitProbe.hit(
    { source: blaze, target, credit: blaze, dmg: { amount: 380000, type: 'elemental', isSkill: false, tags: ['talent', 'blazeMelt'] } },
    380000, blaze.s, target.s, 380000,
  );
  const rows = probe.rows(20);
  assert.equal(rows.length, 2);
  const meltRow = rows.find(r => r.uid === 11);
  assert.equal(meltRow.skill, '熔点引爆');
  assert.ok(meltRow.timeline && meltRow.timeline.points.length >= 2, 'seed 1 应产出 DPH 时间轴');
  assert.equal(meltRow.timeline.skillTag, 'S3');
  const chenRow = rows.find(r => r.uid === 10);
  assert.equal(chenRow.skill, 'S3');
  assert.ok(chenRow.timeline?.skillWindows?.length >= 1, '开启中的持续技能应记录窗口');
  console.log('PASS 火陈炎龙豁免、熔点引爆精准标签及 seed 1 DPH 时间轴生成');
}
