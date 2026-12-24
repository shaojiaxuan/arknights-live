/** 真实录包协防全链路解码预期 + 367/369/313 结算对账 + 状态机与损坏包边界。先 npm run build。 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {
  parseAssistance,
  parseAssistKill,
  parseAssistLeak,
  parseAssistSettlement,
} = require('../dist/engine/assistance');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { readRecord } = require('../dist/engine/record');
const { loadChessData } = require('../dist/engine/chess');
const { buildMatchReview } = require('../dist/engine/review');
const {
  hasMaintainerArchive,
  isPrivateArchiveRequired,
  listAllTestRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');
const hasArchive = hasMaintainerArchive();
const data = loadChessData(root);
const ids = new Set([...data.bonds.values()].map((x) => x.identifier));

const toBasic = (a) => ({
  round: a.round,
  total: a.total,
  players: a.players.map(({ seat, leaks }) => ({ seat, leaks })),
});

// 公开脱敏样例精确快照预期（始终运行）
const publicExpected = {
  'fixture-v3_1-multi-early-stop.jsonl': [[1, 2, 0, 0, 0]],
};

// 维护者私有录包逐回合精确预期（有 records/ 时运行）
const privateExpected = {
  '2026-11-18_联合终极_sample.jsonl': [[2, 0, 0, 4, 0], [3, 0, 1, 0, 0], [4, 0, 1, 4, 1]],
  '2026-11-21_18-56-16_live.jsonl': [[7, 0, 3, 0, 2], [8, 2, 18, 0, 0], [9, 1, 20, 0, 0], [11, 0, 6, 1, 0], [13, 0, 28, 0, 0]],
  '2026-11-21_21-55-46_live.jsonl': [[4, 1, 0, 1, 0], [6, 0, 0, 5, 7], [7, 1, 0, 0, 1], [8, 0, 2, 0, 10], [9, 0, 0, 16, 0], [10, 2, 0, 0, 0], [11, 0, 5, 0, 0], [12, 4, 14, 0, 12], [13, 0, 17, 0, 2]],
  '2026-11-22_17-03-35_live.jsonl': [[2, 0, 0, 4, 0], [3, 0, 0, 6, 0], [5, 6, 0, 8, 0], [6, 2, 0, 11, 0], [7, 0, 0, 8, 0], [8, 12, 0, 16, 0], [12, 0, 0, 19, 0], [13, 0, 0, 19, 0]],
  '2026-11-23_22-34-14_live.jsonl': [[2, 1, 0, 0, 3], [3, 4, 2, 0, 0], [4, 2, 5, 0, 2], [5, 0, 11, 0, 8], [6, 4, 15, 0, 14], [8, 2, 6, 0, 0], [9, 0, 2, 0, 16], [10, 0, 3, 1, 5], [11, 0, 16, 0, 0], [13, 0, 0, 0, 12]],
  '2026-11-24_15-56-16_live.jsonl': [[1, 2, 0, 0, 0]],
};

let packets = 0;
let ownChecks = 0;
let publicAssistFixture = null;
let exact23Fixture = null;

function verifyExpectedEntry(label, filePath, rows, captureTag) {
  const { frames } = readRecord(filePath);
  const engine = new LiveEngine(data, detectSeat(frames), true);
  const seen = [];
  let ownReportedRound = null;
  for (const f of frames) {
    if (f.dir === 'c2s' && f.msg === 311 && f.data.length >= 8) ownReportedRound = f.data[0];
    const steps = engine.push(f);
    if (f.msg === 302 && f.dir === 's2c' && f.data[1] === 5) {
      const row = rows.find((r) => r[0] === f.data[2]);
      assert(row, label + ' unexpected round');
      const want = { round: row[0], total: row.slice(1).reduce((a, b) => a + b), players: row.slice(1).map((leaks, i) => ({ seat: i + 1, leaks })) };
      const parsed = parseAssistance(f.data, ids, data);
      assert(parsed);
      assert.deepEqual(toBasic(parsed), want, label + ' R' + row[0]);
      assert.deepEqual(toBasic(engine.current.assistance), want);
      assert(parsed.defenders.length === 1 || parsed.defenders.length === 2);
      if (parsed.defenders.length === 2) {
        assert.equal(parsed.defenders[0].role, 'front');
        assert.equal(parsed.defenders[1].role, 'back');
      } else {
        assert.equal(parsed.defenders[0].role, 'solo');
      }
      const phase = steps.find((s) => s.kind === 'phase' && s.state.phase === 'assist');
      assert(phase);
      assert.deepEqual(toBasic(phase.state.assistance), want);
      assert(phase.label.includes(`共 ${want.total} 只`));
      for (const p of want.players) assert(phase.detail.includes(`座位 ${p.seat}`));
      // 自己作战阶段逐条 337 与服务器按原玩家归属的协防列表，作为第二条独立证据。
      const own = want.players.find((p) => p.seat === engine.current.mySeat);
      if (own && engine.current.battle && ownReportedRound === row[0]) {
        assert.equal(own.leaks, engine.current.battle.leaks, label + ' own leaks R' + row[0]);
        ownChecks++;
      }
      seen.push(row[0]);
      packets++;
      if (captureTag === 'pub' && row[0] === 1) publicAssistFixture = f;
      if (captureTag === '23' && row[0] === 2) exact23Fixture = f;
    }
    if (engine.current.phase === 'prep') assert.equal(engine.current.assistance, null, '休整时清空旧回合统计');
  }
  assert.deepEqual(seen, rows.map((r) => r[0]));
  console.log('PASS ' + label + ': ' + rows.length + ' assistance snapshots');
}

for (const [file, rows] of Object.entries(publicExpected)) {
  verifyExpectedEntry(file, resolveFixtureRecord(file), rows, 'pub');
}
for (const [file, rows] of Object.entries(privateExpected)) {
  const p = tryResolvePrivateRecord(file);
  if (!p) {
    if (isPrivateArchiveRequired()) assert.fail(`缺少维护者私有录包 ${file}`);
    skipPrivate(`逐回合协防精确快照 ${file}`);
    continue;
  }
  verifyExpectedEntry(file, p, rows, file.startsWith('2026-11-23') ? '23' : '');
}

// 全量可用录包的协防守恒校验 + 特定场景（前后场/超时截断/中途抓包313恢复）实证校验
const allRecords = listAllTestRecords();
let pubAssistRounds = 0;
let privAssistRounds = 0;
let totalCaughtAll = 0;
let totalLeakedAll = 0;
let totalTimeoutAll = 0;
let dualDefenderRounds = 0;
let frontFirstKillRounds = 0;

for (const meta of allRecords) {
  const file = meta.name + '.jsonl';
  const rec = readRecord(meta.file);
  const review = buildMatchReview(rec, data);
  assert.equal(review.assistSummary.rounds, review.assistances.length, file + ' assistSummary.rounds');

  let sumEsc = 0;
  let sumCaught = 0;
  let sumLeaked = 0;
  let sumTimeout = 0;

  for (const a of review.assistances) {
    if (meta.tier === 'public') pubAssistRounds++;
    else privAssistRounds++;
    assert.equal(a.total, a.caught + a.leaked + a.timeout + a.pending, `${file} R${a.round} 总数守恒`);
    assert.equal(a.enemies.length, a.total, `${file} R${a.round} enemies.length === total`);
    assert.equal(a.players.reduce((s, p) => s + p.leaks, 0), a.total, `${file} R${a.round} players.leaks 守恒`);
    assert.equal(a.players.reduce((s, p) => s + p.caught, 0), a.caught, `${file} R${a.round} players.caught 守恒`);
    assert.equal(a.players.reduce((s, p) => s + p.finalLeaks, 0), a.leaked, `${file} R${a.round} players.finalLeaks 守恒`);
    assert.equal(a.players.reduce((s, p) => s + p.timeoutLeaks, 0), a.timeout, `${file} R${a.round} players.timeoutLeaks 守恒`);
    assert.equal(a.defenders.reduce((s, d) => s + d.caught, 0), a.caught, `${file} R${a.round} defenders.caught 守恒`);
    for (const d of a.defenders) {
      assert.equal(d.caughtByLeaker.reduce((s, x) => s + x.count, 0), d.caught, `${file} R${a.round} seat${d.seat} caughtByLeaker 守恒`);
      assert.equal(d.killsByOperator.reduce((s, x) => s + x.count, 0), d.caught, `${file} R${a.round} seat${d.seat} killsByOperator 守恒`);
    }
    assert.equal(a.enemiesByType.reduce((s, e) => s + e.total, 0), a.total, `${file} R${a.round} enemiesByType.total 守恒`);
    assert.equal(a.enemiesByType.reduce((s, e) => s + e.caught, 0), a.caught, `${file} R${a.round} enemiesByType.caught 守恒`);
    assert.equal(a.enemiesByType.reduce((s, e) => s + e.leaked, 0), a.leaked, `${file} R${a.round} enemiesByType.leaked 守恒`);
    assert.equal(a.enemiesByType.reduce((s, e) => s + e.timeout, 0), a.timeout, `${file} R${a.round} enemiesByType.timeout 守恒`);

    const rr = review.rounds.find((r) => r.round === a.round);
    if (rr) {
      assert(rr.summary.assist, `${file} R${a.round} 应挂载到 review.rounds[].summary.assist`);
      assert.equal(rr.summary.assistTotal, a.total);
    } else {
      assert.equal(a.startedAt, null, `${file} R${a.round} 仅中途抓包缺 302 时允许无对应 ReviewRound`);
    }

    if (a.defenders.length === 2 && a.defenders[0].role === 'front') {
      dualDefenderRounds++;
      const kills = a.enemies.filter((e) => e.outcome === 'caught' && e.resolvedAt != null).sort((x, y) => x.resolvedAt - y.resolvedAt);
      if (kills.length && kills[0].killerRole === 'front') frontFirstKillRounds++;
    }

    sumEsc += a.total;
    sumCaught += a.caught;
    sumLeaked += a.leaked;
    sumTimeout += a.timeout;
  }

  assert.equal(review.assistSummary.totalEscaped, sumEsc);
  assert.equal(review.assistSummary.totalCaught, sumCaught);
  assert.equal(review.assistSummary.totalLeaked, sumLeaked);
  assert.equal(review.assistSummary.totalTimeout, sumTimeout);
  assert.equal(review.assistSummary.bySeat.reduce((s, x) => s + x.leakedIntoAssist, 0), sumEsc);
  assert.equal(review.assistSummary.bySeat.reduce((s, x) => s + x.savedByAssist, 0), sumCaught);
  assert.equal(review.assistSummary.bySeat.reduce((s, x) => s + x.caughtForTeam, 0), sumCaught);

  totalCaughtAll += sumCaught;
  totalLeakedAll += sumLeaked;
  totalTimeoutAll += sumTimeout;

  // 实证抽检：2026-11-26 视频核验过的前后场与超时截断
  if (file.startsWith('2026-11-26_21-17-00')) {
    const r4 = review.assistances.find((x) => x.round === 4);
    assert(r4);
    assert.deepEqual(r4.defenders.map((d) => [d.seat, d.role]), [[1, 'front'], [2, 'back']]);
    assert.equal(r4.status, 'timeout');
    assert.equal(r4.hasSettlement, false);
    assert.equal(r4.total, 8);
    assert.equal(r4.caught, 7);
    assert.equal(r4.timeout, 1);
    assert.equal(r4.pending, 0);
    assert(r4.enemies.some((e) => e.outcome === 'timeout' && e.enemyName === '自制投石机'));

    const r6 = review.assistances.find((x) => x.round === 6);
    assert.deepEqual(r6.defenders.map((d) => [d.seat, d.role]), [[3, 'front'], [1, 'back']]);
    const r10 = review.assistances.find((x) => x.round === 10);
    assert.deepEqual(r10.defenders.map((d) => [d.seat, d.role]), [[3, 'front'], [4, 'back']]);
  }
  // 实证抽检：2026-11-23 R9 超时截断
  if (file.startsWith('2026-11-23_22-34-14')) {
    const r9 = review.assistances.find((x) => x.round === 9);
    assert(r9 && r9.status === 'timeout' && r9.hasSettlement === false && r9.timeout === 2 && r9.caught === 16);
  }
  // 实证抽检：2026-11-25_19-37-30 中途抓包无 302 state=5，仍凭 313 恢复 R1 协防
  if (file.startsWith('2026-11-25_19-37-30')) {
    const r1 = review.assistances.find((x) => x.round === 1);
    assert(r1 && r1.hasSettlement === true && r1.status === 'settled' && r1.total > 0);
    assert(r1.defenders.every((d) => d.role === 'unknown'));
  }
}

assert(pubAssistRounds >= 15, `公开样例应覆盖 15+ 次协防，实际 ${pubAssistRounds}`);
if (hasArchive) assert(privAssistRounds >= 78, `维护者归档应覆盖全部 78+ 次协防，实际 ${privAssistRounds}`);
assert(dualDefenderRounds > 0 && frontFirstKillRounds / dualDefenderRounds > 0.9, '双人协防前场应占绝对多数首杀');

// 既有边界条件测试（重复包 / 335-337 不影响 / 截断 / 损坏 / 空列表 / 跨回合重置，公开样例必跑）
const fixture = exact23Fixture || publicAssistFixture;
assert(fixture, '应取得至少一条 s2c:302 state=5 协防包用于边界校验');
const offsets = exact23Fixture
  ? { listCount: 1493, seat: 1495, len: 1496, listEnd: 1599, defender: 1601, bondId: 1673 + 7, round: 2 }
  : { listCount: 1364, seat: 1366, len: 1367, listEnd: 1420, defender: 1421, bondId: 1473 + 7, round: 1 };
let t = fixture.t;
const e = new LiveEngine(data, 1, true);
const push = (msg, p, dir = 's2c') => e.push({ t: ++t, msg, data: p, dir });
push(302, fixture.data);
const frozen = e.snapshot().assistance;
assert.equal(e.current.phase, 'assist', '单条协防包支持中途采集');
assert(!push(302, fixture.data).some((s) => s.kind === 'phase'), '重复包不重复统计');
push(335, Buffer.alloc(9), 'c2s');
push(337, Buffer.alloc(4), 'c2s');
assert.deepEqual(e.current.assistance, frozen, '协防期间战斗包 335/337 不改变协防统计');
push(302, fixture.data.subarray(0, 30));
assert.deepEqual(e.current.assistance, frozen);
const phase = Buffer.alloc(11);
phase[0] = 1;
phase[1] = 3;
phase[2] = fixture.data[2] + 1;
push(302, phase);
assert.equal(e.current.assistance, null, '跨回合清空当前协防视图');
assert.equal(e.current.assistances.length, 1, '跨回合后历史 assistances 仍保留该波记录');
assert.equal(e.current.assistances[0].status, 'timeout', '未收到 313 的未清怪在跨回合时自动记为 timeout');

const late = new LiveEngine(data, 1, true);
const header = fixture.data.subarray(0, 11);
late.push({ ...fixture, data: header });
assert.equal(late.current.assistance, null);
const recovered = late.push({ ...fixture, t: fixture.t + 1 });
assert.equal(recovered.filter((s) => s.kind === 'phase' && s.label.includes('协防统计')).length, 1);
assert.deepEqual(toBasic(late.current.assistance), toBasic(frozen));

for (let end = 0; end < fixture.data.length; end++) {
  assert.equal(parseAssistance(fixture.data.subarray(0, end), ids), null, 'truncation ' + end);
}
// 畸形字节变异与空列表防覆盖校验（2026-11-23 R2 或公开样例 R1 均完整执行）
const badSeat = Buffer.from(fixture.data); badSeat[offsets.seat] = 0; assert.equal(parseAssistance(badSeat, ids), null);
const badCount = Buffer.from(fixture.data); badCount.writeUInt16BE(65535, offsets.listCount); assert.equal(parseAssistance(badCount, ids), null);
const badLen = Buffer.from(fixture.data); badLen.writeUInt16BE(65535, offsets.len); assert.equal(parseAssistance(badLen, ids), null);
const badDefender = Buffer.from(fixture.data); badDefender[offsets.defender] = 0; assert.equal(parseAssistance(badDefender, ids), null);
const badBond = Buffer.from(fixture.data); badBond[offsets.bondId] = 0; assert.equal(parseAssistance(badBond, ids), null);
const zero = Buffer.concat([fixture.data.subarray(0, offsets.listCount), Buffer.alloc(2), fixture.data.subarray(offsets.listEnd)]);
assert.deepEqual(toBasic(parseAssistance(zero, ids)), { round: offsets.round, total: 0, players: [1, 2, 3, 4].map((seat) => ({ seat, leaks: 0 })) }, '确实为空时可显示 0');
late.push({ ...fixture, t: fixture.t + 2, data: zero });
assert.deepEqual(toBasic(late.current.assistance), toBasic(frozen), '后续快照不覆盖初始出怪数');
for (const code of [3, 4, 6, 7]) {
  const other = Buffer.from(fixture.data);
  other[1] = code;
  assert.equal(parseAssistance(other, ids), null);
}
assert.equal(parseAssistance(Buffer.concat([fixture.data, Buffer.from([0])]), ids), null, '必须完整读到包尾');

// 367 / 369 / 313 畸形包拒绝边界
assert.equal(parseAssistKill(Buffer.alloc(10)), null);
assert.equal(parseAssistKill(Buffer.from([0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 1])), null, '367 无效座位');
assert.equal(parseAssistKill(Buffer.from([0, 0, 0, 1, 2, 1, 0, 0, 0, 1, 1])), null, '367 无效 isSummon');
assert.equal(parseAssistLeak(Buffer.alloc(4)), null);
assert.equal(parseAssistLeak(Buffer.from([0, 0, 0, 1, 2])), null, '369 无效 isSummon');
assert.equal(parseAssistSettlement(Buffer.alloc(5)), null);
assert.equal(parseAssistSettlement(Buffer.from([0, 0, 0, 0, 0, 0])), null, '313 无效回合 0');
assert.equal(parseAssistSettlement(Buffer.from([1, 0, 0, 0, 0, 0, 0])), null, '313 尾部多余字节');

console.log(JSON.stringify({
  packets,
  ownChecks,
  publicAssistRounds: pubAssistRounds,
  privateAssistRounds: privAssistRounds,
  dualDefenderRounds,
  frontFirstKillRounds,
  totalCaughtAll,
  totalLeakedAll,
  totalTimeoutAll,
  boundaries: 'duplicates, late snapshot, empty list, timeout, mid-assist 313 recovery, truncation, invalid 302/367/369/313, round reset',
}));
