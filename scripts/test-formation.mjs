import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { StrongholdBackend } = require('../dist/main/plugins/sim-backend.js');
const { FormationOptimizer, parseProposals } = require('../dist/main/plugins/formation.js');
const snapshot = {
  round: 11, seat: 4,
  board: [
    { uid: 1, x: 2, y: 4, items: ['amulet'], dir: 3 },
    { uid: 2, x: 3, y: 4, items: [], dir: 1 },
    { uid: 3, x: 5, y: 5, items: [], dir: 1 },
  ],
  actualBattle: { kills: 1, leaks: 1, loss: 1 },
};
const first = { uid: 1, x: 3, y: 4 };
const second = { uid: 2, x: 2, y: 4 };
const swap = { moves: [first, second] };
const original = {
  round: 11, seat: 4, errors: 0, scheduledCount: 38, seeds: 10, meanLeaks: 1, meanLpr: 2, clearProb: .5,
  layerGains: [{ id: 'A', avgLayers: .2 }, { id: 'B', avgLayers: 2 }],
  unitLayerStats: [{ uid: 1, avgLayers: 1, bonds: [{ id: 'B', avgLayers: 1 }] }],
};
const proposer = { propose: async () => [swap] };
const builtin = evaluate => ({ id: 'builtin:stronghold-js', evaluate });

assert.throws(() => new FormationOptimizer({ id: 'external' }, proposer), /内置/);
for (const malformed of [
  {}, Array(9).fill(swap), [{ ...swap, score: 999 }], [{ moves: [first] }],
  [{ moves: [{ ...first, items: ['weapon'] }, second] }], [{ moves: [{ ...first, x: '3' }, second] }],
]) assert.throws(() => parseProposals(malformed));

{
  const saved = structuredClone(snapshot);
  const calls = [];
  const backend = builtin(async (input, seeds) => {
    assert.equal(input.actualBattle, null);
    assert.equal(seeds, 10);
    calls.push(input);
    return calls.length === 1 ? original : { ...original, meanLeaks: .9 };
  });
  const optimizer = new FormationOptimizer(backend, {
    async propose(input) {
      assert.equal(input.actualBattle, null);
      input.board[0].items.length = 0;
      input.round = 15;
      return [
        { moves: [first, first] },                         // 重复 uid
        { moves: [first, { ...second, uid: 9 }] },        // 场外单位
        { moves: [first, { ...second, x: 5, y: 5 }] },    // 占用第三名干员的格子
        { moves: [first, { ...second, x: 3 }] },          // 重叠
        { moves: [{ ...first, x: 2 }, { ...second, x: 3 }] },
        swap,
      ];
    },
  });
  const verified = await optimizer.optimize(snapshot);
  assert.deepEqual(verified.proposal, swap);
  assert.equal(verified.baseline.meanLeaks, 1);
  assert.equal(verified.result.meanLeaks, .9);
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[0], { ...saved, actualBattle: null });
  assert.deepEqual(calls[1].board, [
    { ...saved.board[0], x: 3 }, { ...saved.board[1], x: 2 }, saved.board[2],
  ]);
  assert.deepEqual(snapshot, saved);
  assert.equal(await optimizer.optimize({ ...snapshot, round: 14 }), null);
  assert.equal(await optimizer.optimize({ ...snapshot, round: 15 }), null);
  await assert.rejects(optimizer.optimize(snapshot, 0), RangeError);
  assert.equal(calls.length, 2);
}

for (const patch of [
  { meanLeaks: 1 },                                // 持平
  { meanLeaks: 1.1 }, { meanLpr: 2.1 }, { clearProb: .4 },
  { layerGains: [{ id: 'B', avgLayers: 99 }] },    // 小增益也不能丢
  { unitLayerStats: [] },
  { unitLayerStats: [{ uid: 1, avgLayers: 2, bonds: [{ id: 'A', avgLayers: 2 }] }] },
  { errors: 1 }, { seeds: 9 }, { round: 12 }, { seat: 1 }, { scheduledCount: 37 },
  { meanLeaks: NaN }, { meanLeaks: -1 },
]) {
  let count = 0;
  const backend = builtin(async () => ++count === 1 ? original : { ...original, meanLeaks: .5, ...patch });
  assert.equal(await new FormationOptimizer(backend, proposer).optimize(snapshot), null);
  assert.equal(count, 2);
}

{
  let calls = 0;
  const backend = builtin(async () => { calls++; return { ...original, errors: 1 }; });
  assert.equal(await new FormationOptimizer(backend, { propose: async () => [] }).optimize(snapshot), null);
  assert.equal(calls, 0);
  assert.equal(await new FormationOptimizer(backend, proposer).optimize(snapshot), null);
  assert.equal(calls, 1);
}

{
  const controller = new AbortController();
  let calls = 0;
  const backend = builtin(async (_input, _seeds, signal) => {
    assert.equal(signal, controller.signal);
    if (++calls === 2) controller.abort();
    return { ...original, meanLeaks: calls === 1 ? 1 : 0 };
  });
  const optimizer = new FormationOptimizer(backend, { propose: async (_input, signal) => {
    assert.equal(signal, controller.signal);
    return [swap, swap];
  } });
  await assert.rejects(optimizer.optimize(snapshot, 10, controller.signal), { name: 'AbortError' });
  await assert.rejects(optimizer.optimize(snapshot, 10, controller.signal), { name: 'AbortError' });
  assert.equal(calls, 2);
}

// 同一组种子中只有一次微量叠层，面板不显示也必须在复核时保护。
{
  let calls = 0;
  const engine = new StrongholdBackend({
    nextId: () => ++calls,
    run(job) {
      assert.equal(job.seedOffset, 0);
      assert.equal(job.priority, 'low');
      const baseline = calls === 1;
      job.result({ ...original, layerGains: [], unitLayerStats: [] }, {
        seeds: 10, leaksList: Array(10).fill(baseline ? 1 : 0), lprSum: baseline ? 10 : 0,
        layerGains: baseline ? [{ id: 'A', total: 1 }] : [], unitLayers: [],
      });
    },
  });
  assert.equal(await new FormationOptimizer(engine, proposer).optimize(snapshot), null);
  assert.equal(calls, 2);
}

console.log('PASS formation proposals, exact recheck, layer floors, strict improvement and cancellation');
