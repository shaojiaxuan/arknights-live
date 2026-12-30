/** Boss 真实录包交叉验证、独立预期、跨回合尾包、损坏包和回放重建。先 build。 */
const assert = require('node:assert/strict');
const path = require('node:path');
const { readRecord } = require('../dist/engine/record');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { loadChessData } = require('../dist/engine/chess');
const { parseCombatPacket, parseBossDetail } = require('../dist/engine/combat');
const {
  isPrivateArchiveRequired,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');

// Layer 1：公开脱敏 Boss 录包精确预期（V3_1_1 多人/单人 + V3_1 多人，始终运行，零恒真断言）
const publicExpected = {
  'fixture-v3_1_1-multi-full.jsonl': {
    // 以归零时确认的最后伤害步为界，逐步取整后分别推进 1758 / 2929 帧。
    dpsSeconds: [83.35, 141.8],
    bosses: ['boss_11', 'boss_8'],
    counts: [4314, 7833],
    damage: [8062752, 21721920],
    totals: [12779185, 8878388, 0, 0],
    settlement: true,
  },
  'fixture-v3_1_1-single-full.jsonl': {
    dpsSeconds: [44.8, 40.95],
    bosses: ['boss_11', 'boss_10'],
    counts: [875, 881],
    damage: [2177668, 7731221],
    totals: [7731221, null, null, null],
    settlement: false,
  },
  'fixture-v3_1-multi-full.jsonl': {
    dpsSeconds: [17.05, 72.25],
    bosses: ['boss_1', 'boss_15'],
    counts: [329, 926],
    damage: [11243066, 16967982],
    totals: [14723278, 14928442, 103770, 1887766],
    settlement: true,
  },
};

// Layer 2：维护者私有录包逐项精确预期（按文件命中逐条运行）
const privateExpected = {
  '2026-11-21_18-56-16_live.jsonl': { bosses: ['boss_7', 'boss_8'], counts: [1300, 1830], damage: [7104441, 18944197], totals: [0, 1790567, 9497335, 9313470], settlement: true },
  '2026-11-21_21-55-46_live.jsonl': { bosses: ['boss_3', 'boss_16'], counts: [1886, 1183], damage: [10349090, 18082921], totals: [1487483, 712315, 17259049, 5333571], settlement: true },
  '2026-11-22_17-03-35_live.jsonl': { bosses: ['boss_4', 'boss_14'], counts: [949, 2959], damage: [4302811, 9589805], totals: [9588900, 3726252, 2412179, 0], settlement: true },
  '2026-11-23_22-34-14_live.jsonl': { bosses: ['boss_6', 'boss_9'], counts: [1480, 14818], damage: [9726336, 20483189], totals: [15634979, 4830370, 1597933, 1920508], settlement: true },
};

let packets = 0, boundaries = 0, tail = 0;

function verifyBossRecord(label, filePath, want) {
  const frames = readRecord(filePath).frames;
  const engine = new LiveEngine(loadChessData(root), detectSeat(frames), true);
  const incremental = new LiveEngine(loadChessData(root), 4, false);
  let activeRound = 0;
  for (const f of frames) {
    if (f.msg === 302 && [6, 104].includes(f.data[1])) activeRound = f.data[2];
    const steps = engine.push(f); incremental.push(f);
    if ([341, 348].includes(f.msg)) {
      const p = parseCombatPacket(f.data, f.msg === 348); assert(p, label + ' msg ' + f.msg); packets++;
      // 重复输入同一条原始消息，统计与 HP 必须保持不变。
      const before = engine.snapshot(); assert.deepEqual(engine.push(f), []); assert.deepEqual(engine.snapshot(), before);
      if (engine.current.round !== activeRound || engine.current.phase !== 'battle') tail++;
    }
    if (f.msg === 302 && [14, 15].includes(f.data[2]) && f.data[0] > 0) {
      const boss = parseBossDetail(f.data); assert(boss);
      assert.ok(boss.teamHp > 0 && boss.teamHp < 1000, "队伍生命与共享血池分开读取");
      assert.equal(boss.id, want.bosses[f.data[2] - 14]);
      assert.equal(engine.current.boss.id, boss.id); assert.equal(engine.current.boss.enemyId.startsWith('enemy_'), true);
      if (f.data[1] === 6) {
        assert(boss.hp > 100000); assert.equal(engine.current.boss.maxHp, boss.hp);
        assert.equal(engine.current.wave.scope, 'team');
        assert.equal(engine.current.wave.total + 1, boss.enemyTotal, '共享 Boss 目标只计一次');
      } else { assert.equal(boss.hp, null); assert(engine.current.wave.total > 0); }
      boundaries++;
    }
    assert.deepEqual(engine.current.damage, incremental.current.damage, '实时与回放同源：' + label);
    assert.deepEqual(engine.current.boss, incremental.current.boss);
    assert(steps.filter(s => s.kind === 'damage').length <= 1);
  }
  const rows = engine.current.damage; assert.equal(rows.length, 2);
  for (let i = 0; i < 2; i++) {
    assert.equal(rows[i].reports, want.counts[i]);
    assert.equal(rows[i].partial, false);
    if (want.dpsSeconds) assert.equal(rows[i].dpsSeconds, want.dpsSeconds[i], label + ' Boss 游戏时间');
    assert(rows[i].endedAt >= rows[i].startedAt); assert(rows[i].recent.length <= 60);
    assert.equal(rows[i].operators.reduce((n, o) => n + o.reported, 0), want.damage[i]);
    assert(!rows[i].operators.some(o => o.name.startsWith('未知干员')), '完整阵容应识别所有干员');
  }
  assert.deepEqual(rows[1].players.map(p => p.damage), want.totals);
  if (want.settlement) {
    assert(rows[1].players.every(p => p.source === 'settlement'), `${label} 多人 R15 结算来源应全部为 settlement`);
  }
  const log = engine.damageLog().trim().split('\n').map(JSON.parse);
  assert.equal(log.length, 1 + want.counts.reduce((a, b) => a + b));
  assert.deepEqual(log[0].rounds, rows);
  for (let i = 0; i < 2; i++) {
    assert.equal(log.slice(1).filter(e => e.round === 14 + i).reduce((n, e) => n + e.damage, 0), want.damage[i]);
  }
  // 跳转通过空引擎顺序重建，导出不能残留未来事件。
  const upto = frames.findIndex(f => f.msg === 302 && f.data[2] === 15 && f.data[1] === 3);
  const seek = new LiveEngine(loadChessData(root), detectSeat(frames), true);
  for (const f of frames.slice(0, upto)) seek.push(f);
  const seekLog = seek.damageLog().trim().split('\n').map(JSON.parse);
  assert(seekLog.slice(1).every(e => e.round === 14 && e.at <= frames[upto].t));
  const seeking = new LiveEngine(loadChessData(root), detectSeat(frames), true);
  for (const f of frames) seeking.push(f);
  assert.deepEqual(seeking.current, engine.current, '全量重建确定性');
  console.log('PASS ' + label + ': ' + want.counts.join('/') + ' events, Boss HP/wave/owners/settlement/replay/export');
}

for (const [file, want] of Object.entries(publicExpected)) {
  verifyBossRecord(file, resolveFixtureRecord(file), want);
}
for (const [file, want] of Object.entries(privateExpected)) {
  const p = tryResolvePrivateRecord(file);
  if (!p) {
    if (isPrivateArchiveRequired()) assert.fail(`缺少维护者私有录包 ${file}`);
    skipPrivate(`Boss 精确核对 ${file}`);
    continue;
  }
  verifyBossRecord(file, p, want);
}

function packet(seq, actions, down = false, sender = 1) {
  const head = Buffer.alloc(down ? 10 : 7); head.writeInt32BE(seq); if (down) head.writeInt32BE(100, 4); else head[4] = sender;
  head.writeUInt16BE(actions.length, down ? 8 : 5);
  return Buffer.concat([head, ...actions.map(([op, values]) => { const b = Buffer.alloc(3 + 4 * values.length); b[0] = op; b.writeUInt16BE(values.length, 1); values.forEach((v, i) => b.writeInt32BE(v, 3 + 4 * i)); return b; })]);
}
const synthFixturePath = tryResolvePrivateRecord('2026-11-23_22-34-14') || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl');
const fixture = readRecord(synthFixturePath).frames;
const battle = fixture.find(f => f.msg === 302 && f.data[2] === 14 && f.data[1] === 6);
const prep15 = fixture.find(f => f.msg === 302 && f.data[2] === 15 && f.data[1] === 3);
const battle15 = fixture.find(f => f.msg === 302 && f.data[2] === 15 && f.data[1] === 6);
{
  // 同一批步可在一个追帧包里到达；收包时间不参与游戏时钟。
  const engine = new LiveEngine(loadChessData(root), 1, true);
  engine.push(battle15);
  const row = () => engine.current.damage.find(d => d.round === 15);
  const down = (seq, ms = 100, actions = []) => {
    const buf = packet(seq, actions, true);
    buf.writeInt32BE(ms, 4);
    return buf;
  };
  const send = (data, msg = 348) => engine.push({ ...battle15, t: battle15.t + 20000, msg, data });
  const batch = steps => send(Buffer.concat([Buffer.from([0, steps.length]), ...steps]), 344);
  batch(Array.from({ length: 70 }, (_, i) => down(i)));
  send(down(70, 100, [[8, [321, 1, 70]]]));
  assert.equal(row().dpsSeconds, null, '前 40 步忽略，R15 第 93 帧刚开始调度，尚无输出时间');
  send(down(71, 98, [[8, [300, 1, 71]]])); // 2 帧
  assert.equal(row().dpsSeconds, 0.1);
  send(down(71, 98));
  assert.equal(row().dpsSeconds, 0.1, '重复步只计一次');
  send(down(73));
  assert.equal(row().dpsSeconds, null, '缺步不显示 DPS');
  batch([down(72, 132), down(73)]);
  assert.equal(row().dpsSeconds, 0.45, '补齐 4 帧和 3 帧，重叠部分去重');
  send(down(74, 100, [[8, [123, 1, 72]]]));
  assert.equal(row().dpsSeconds, 0.45, '确认延后时不倒退');
  send(down(75));
  assert.equal(row().dpsSeconds, 0.45, '没有伤害时也继续计时');
  send(down(76, 100, [[8, [50, 2, 75]], [8, [0, 1, 72, 74]], [8, [0, 2, 73]]]));
  assert.equal(row().dpsSeconds, 0.6, '多组确认取最后有效伤害步');
  send(down(77, 100, [[8, [0, 1, 76]]]));
  assert.equal(row().dpsSeconds, 0.6, '击杀后不再延长');
  const settlement = fixture.find(f => f.msg === 302 && f.data[0] === 0 && [7, 8].includes(f.data[1]) && f.data[2] === 15);
  engine.push(settlement);
  const settled = row().players[0].damage;
  assert.equal(row().players[0].source, 'settlement');
  for (const seq of [74, 75, 75]) {
    engine.push({ ...battle15, dir: 'c2s', t: settlement.t + 1, msg: 341, data: packet(seq, [[3, [20, -1, 0, 1]]]) });
  }
  assert.equal(row().operators[0].reported, 40, '迟到的上报和截止步后的上报分别保留，重复包去重');
  assert.equal(row().players[0].damage, settled, '上报不覆盖服务器结算');
  assert.equal(row().dpsSeconds, 0.6, '上报不改变已定格的游戏时间');

  const failed = new LiveEngine(loadChessData(root), 1, true);
  failed.push(battle);
  for (let seq = 0; seq <= 80; seq++) {
    const data = down(seq, 100, seq === 75 ? [[8, [123, 1, 72]]] : []);
    failed.push({ ...battle, msg: 348, t: battle.t + seq * 100, data });
  }
  assert.equal(failed.current.damage[0].dpsSeconds, 1.15, 'R14 扣 91 帧，首击前的等待计入，无伤害时延续 3 步延迟');
  failed.push(prep15);
  assert.equal(failed.current.damage[0].dpsSeconds, 1.6, '未击杀时使用整场有效步数');
  assert.equal(failed.current.damage[1].dpsSeconds, null, '跨回合不沿用上一次时长');
  failed.push({ ...battle, msg: 348, t: prep15.t + 5, data: down(81) });
  assert.equal(failed.current.damage[0].dpsSeconds, 1.6, '结算后的尾包不延长战斗');

  const missing = new LiveEngine(loadChessData(root), 1, true);
  missing.push(battle);
  for (let seq = 0; seq <= 80; seq++) {
    if (seq !== 60) missing.push({ ...battle, msg: 348, t: battle.t + seq * 100, data: down(seq) });
  }
  missing.push(prep15);
  assert.equal(missing.current.damage[0].dpsSeconds, null, '结算不能掩盖缺步');
  missing.push({ ...battle, msg: 348, t: prep15.t + 1, data: down(60) });
  assert.equal(missing.current.damage[0].dpsSeconds, 1.6, '允许补齐结算前已知缺口');
  missing.push({ ...battle, msg: 348, t: prep15.t + 2, data: down(81, 100, [[8, [0, 1, 77]]]) });
  assert.equal(missing.current.damage[0].dpsSeconds, 1.15, '迟到的归零确认应回溯至最后确认步');
}
let t = battle.t;
const e = new LiveEngine(loadChessData(root), 1, true), push = (msg, data, dir = 's2c') => e.push({ t: ++t, msg, dir, data });
push(302, battle.data);
const seat1Board = e.current.players.find(p => p.seat === 1)?.board || [];
const chessCounts = new Map();
for (const u of seat1Board) chessCounts.set(u.c, (chessCounts.get(u.c) || 0) + 1);
const probeUnit = seat1Board.find(u => chessCounts.get(u.c) === 1) || seat1Board[0];
assert(probeUnit, '应能从 R14 Boss 帧解析出座位 1 干员用于合成伤害验证');
push(348, packet(3, [[20, [1, probeUnit.c, 1234]]], true)); assert(e.current.damage[0].partial);
assert.equal(e.current.damage[0].dpsSeconds, null);
assert.equal(e.current.damage[0].players[0].source, 'ranking'); assert.equal(e.current.damage[0].players[1].damage, null);
// 同一操作的上报与累计榜单不可相加。
push(341, packet(4, [[3, [1000, probeUnit.id, 1, 1]]]), 'c2s');
assert.equal(e.current.damage[0].operators.find(o => o.chess === probeUnit.c).damage, 1234);
push(348, packet(4, [[20, [1, probeUnit.c, 1200]]], true)); assert.equal(e.current.damage[0].operators.find(o => o.chess === probeUnit.c).damage, 1234);
push(341, packet(5, [[3, [50, -1, 0, -1]], [3, [3, -1, 2, 2]]]), 'c2s');
assert(e.current.damage[0].operators.some(o => o.seat === null && o.name === '其他来源'));
assert.equal(e.current.damage[0].players[1].damage, 3);
push(302, prep15.data); push(341, packet(6, [[3, [7, probeUnit.id, 1, 1]]]), 'c2s');
assert.equal(e.current.damage[0].reports, 4, '休整后的尾包归上一场'); assert.equal(e.current.damage[1].reports, 0);
push(302, battle15.data); push(341, packet(4, [[3, [11, -1, 0, 1]]]), 'c2s');
assert.equal(e.current.damage[1].reports, 1, '序号随新战斗重置');
const valid = packet(10, [[3, [15, -1, 0, 1]]], false, 3);
for (let n = 0; n < valid.length; n++) assert.equal(parseCombatPacket(valid.subarray(0, n), false), null, 'truncated ' + n);
assert.equal(parseCombatPacket(Buffer.concat([valid, Buffer.alloc(1)]), false), null);
for (const params of [[-1, 3, 1, 1], [1, 3, 4, 1], [1, 3, 1, 5], [1, 3, 1, 0]]) assert.equal(parseCombatPacket(packet(10, [[3, params]]), false), null);
assert.equal(parseCombatPacket(packet(10, [[20, [1, probeUnit.c]]], true), true), null);
const bossInfo = parseBossDetail(battle.data);
const badGroup = Buffer.from(battle.data), at = badGroup.indexOf(bossInfo.id); badGroup[at + bossInfo.id.length + 4] = 3; assert.equal(parseBossDetail(badGroup), null);
for (let n = 0; n < 11; n++) assert.equal(parseBossDetail(battle.data.subarray(0, n)), null);
console.log(`PASS ${packets} combat packets, ${boundaries} Boss boundaries, ${tail} late packets; dedup, truncated/invalid packets, partial/ranking/source and seek isolation`);
