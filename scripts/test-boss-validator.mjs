/**
 * 单元测试：validate-boss-sim.mjs 的机制扣血（hpLoss）隔离与全种子 L1 聚合
 */
import assert from 'node:assert/strict';
import {
  attachBossTrackers,
  summarizeSimHits,
  summarizeSimHitsAcrossSeeds,
} from './validate-boss-sim.mjs';

function createFakeBattle() {
  const listeners = new Map();
  return {
    time: 0,
    on(event, fn) {
      if (!listeners.has(event)) listeners.set(event, []);
      listeners.get(event).push(fn);
    },
    emit(event, payload) {
      for (const fn of listeners.get(event) || []) fn(payload);
    },
    fx() {},
  };
}

// 1. 机制百分比扣血（ev.kind === 'hpLoss'，如隐藏胄妖怪死亡扣共享血池 2% = 548568）
//    应计入 mechanicLossCount / mechanicLossTotal 与 total，但不污染常规普攻 topHits
{
  const battle = createFakeBattle();
  const hitBuckets = new Map();
  const deathCounts = new Map();
  const hitCapCounts = { total: 0 };
  attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts);

  const op = { kind: 'op', ownerId: 'seat-2', uid: 1523 };
  const boss = { isBoss: true };
  battle.time = 177.27;
  battle.emit('hpChanged', {
    target: boss,
    credit: op,
    kind: 'hpLoss',
    amount: 548568,
    hpRemoved: 548568,
  });

  const bucket = hitBuckets.get('seat-2:1523');
  assert.ok(bucket, '应创建 bucket');
  const summary = summarizeSimHits(bucket);
  assert.equal(summary.hitCount, 0, 'hpLoss 不得计入常规命中次数');
  assert.equal(summary.hitSeeds, 0);
  assert.deepEqual(summary.topHits, [], '仅有 hpLoss 时 topHits 应为空，避免误报 18712% L1 误差');
  assert.equal(summary.mechanicLossCount, 1);
  assert.equal(summary.mechanicLossTotal, 548568);
  assert.equal(summary.total, 548568, 'total 仍保留完整扣血总额');
}

// 2. 常规伤害（ev.kind === 'damage'）与机制扣血混合时，仅常规伤害参与 topHits 与攻速间隔
{
  const battle = createFakeBattle();
  const hitBuckets = new Map();
  const deathCounts = new Map();
  const hitCapCounts = { total: 0 };
  attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts);

  const op = { kind: 'op', ownerId: 'seat-2', uid: 1523 };
  const boss = { isBoss: true };
  for (let i = 0; i < 5; i++) {
    battle.time = 10 + i * 1.2;
    battle.emit('hpChanged', { target: boss, credit: op, kind: 'damage', amount: 2916, hpRemoved: 2916 });
  }
  battle.time = 20;
  battle.emit('hpChanged', { target: boss, credit: op, kind: 'hpLoss', amount: 548568, hpRemoved: 548568 });

  const summary = summarizeSimHits(hitBuckets.get('seat-2:1523'));
  assert.equal(summary.hitCount, 5);
  assert.equal(summary.topHits[0].damage, 2916);
  assert.equal(summary.topHits[0].count, 5);
  assert.equal(summary.intervalSec, 1.2);
  assert.equal(summary.mechanicLossCount, 1);
  assert.equal(summary.mechanicLossTotal, 548568);
  assert.equal(summary.total, 5 * 2916 + 548568);
}

// 3. 多种子聚合：即使种子 0 无常规命中，也能聚合并统计后续有效种子的命中与间隔（且不跨种子串时间）
{
  const seed0 = { ownerId: 'seat-2', uid: 1523, hits: [], times: [], total: 548568, mechanicLossCount: 1, mechanicLossTotal: 548568 };
  const seed1 = { ownerId: 'seat-2', uid: 1523, hits: [2916, 2916, 2916, 2916], times: [5, 6, 7, 8], total: 11664, mechanicLossCount: 0, mechanicLossTotal: 0 };
  const seed2 = { ownerId: 'seat-2', uid: 1523, hits: [2916, 2916, 3500, 2916], times: [10, 11.2, 12.4, 13.6], total: 12248, mechanicLossCount: 0, mechanicLossTotal: 0 };

  const agg = summarizeSimHitsAcrossSeeds([seed0, seed1, seed2]);
  assert.equal(agg.hitCount, 8);
  assert.equal(agg.hitSeeds, 2);
  assert.equal(agg.topHits[0].damage, 2916);
  assert.equal(agg.topHits[0].count, 7);
  assert.equal(agg.intervalSec, 1.1, '应按单种子计算间隔后取均值 (1.0 + 1.2)/2 = 1.1');
  assert.equal(agg.mechanicLossCount, 1);
  assert.equal(agg.mechanicLossTotal, 548568);
  assert.equal(agg.total, 548568 + 11664 + 12248);
}

// 4. 召唤物（token）的伤害归因沿 ownerUnit 解析到干员
{
  const battle = createFakeBattle();
  const hitBuckets = new Map();
  const deathCounts = new Map();
  const hitCapCounts = { total: 0 };
  attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts);

  const op = { kind: 'op', ownerId: 'seat-1', uid: 99 };
  const token = { kind: 'token', ownerUnit: op };
  const boss = { isBoss: true };
  battle.time = 12;
  battle.emit('hpChanged', { target: boss, credit: token, kind: 'damage', amount: 4200, hpRemoved: 4200 });

  const summary = summarizeSimHits(hitBuckets.get('seat-1:99'));
  assert.equal(summary.hitCount, 1);
  assert.equal(summary.topHits[0].damage, 4200);
}

console.log('test-boss-validator: all 4 assertions passed');
