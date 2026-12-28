/** npm run build && node scripts/test-covenants.js；原始录包 → 解析 → 流式引擎。 */
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const path = require('node:path');
const { loadChessData } = require('../dist/engine/chess');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { readRecord } = require('../dist/engine/record');
const { parseBondTable, parseLayoutReceipt, parsePlayerBondTable, parseTeamBondTables, parseBattleBondTables } = require('../dist/engine/bonds');
const { exportCovenants } = require('./export-covenants');
const {
  isPrivateArchiveRequired,
  listPublicFixtureRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');
const root = path.resolve(__dirname, '..');
const definitions = loadChessData(root).bonds;
const identifiers = new Set([...definitions.values()].map((d) => d.identifier));
const byIdentifier = new Map([...definitions].map(([id, d]) => [d.identifier, { id, ...d }]));

// 接入前的独立 probe-bonds-v2 对 306/354/379 的数值和座位生成的摘要。
// 摘要覆盖所有玩家，不将后来实装的解析器输出反过来当作期望值。
const expected = {
  '2026-11-18_联合终极_sample.jsonl': [204, 'e34c6d11a4e4518c24cd70628e41cbd6ef210b790a4e640db557dcaf5ef0f3ee'],
  '2026-11-21_18-56-16_live.jsonl': [257, '9608748c57b4c1fc12d5d91029fd0006456e323416675a6f6df58b7f77d4dff2'],
  '2026-11-21_21-55-46_live.jsonl': [224, '2a4df8f4f0277c1c7d515e0782515fee58319f94254fb96b8f11d721bf7c385f'],
  '2026-11-22_17-03-35_live.jsonl': [173, 'f9cbf154a43abfd5de0ff7c0504ccfb95168c2072898e056ebfa16a941801855'],
  '2026-11-23_22-34-14_live.jsonl': [234, '5f781f14fdcfaf2395cf196003b63e552b6f1a247b337ffcc2f4990cb645a5b5'],
};

assert.equal(definitions.size, 26);
assert.equal(identifiers.size, 26);
assert(!definitions.has('lateranoShip'));
assert.deepEqual(definitions.get('suntShip').tiers, [2, 5]);
assert.deepEqual(definitions.get('soloShip').tiers, [1]);
assert.deepEqual(definitions.get('docShip').tiers, [2, 3]);
assert.equal(definitions.get('lethaniaShip').identifier, 10);
assert([...definitions.values()].every((d) => d.activityId === 'act3autochess' && d.version === 'V3_1_1'));
assert([...loadChessData(root, 'V3_1').bonds.values()].every((d) => d.activityId === 'act3autochess' && d.version === 'V3_1'));
assert.throws(() => exportCovenants({ season: { BondInfoDict: {} } }));

// 调和给场上核心盟约补一人。杰西卡按带装人数计层，坚守仍需独立激活。
{
  const engine = new LiveEngine(loadChessData(root), 4, true);
  const preview = (...codes) => {
    const board = codes.map((chess, id) => ({
      id, chess, name: id === 0 ? '涤火杰西卡' : String(chess),
      equipChesses: id === 0 ? [900, 901] : chess === 174 ? [902] : [],
    }));
    engine.state.board = board.map(u => ({ c: u.chess, n: u.name, star: '' }));
    engine.state.layoutPending = false;
    engine.lastServerRoster = { board, bench: [], itemChesses: new Map() };
    engine.refreshCovenants();
    return engine.current.predictedLayers?.prepEnd.find(g => g.bondId === 'victoriaShip')
      ?.sources.find(s => s.name === '涤火杰西卡')?.layers;
  };
  assert.equal(preview(122, 116, 174), 4);
  const view = id => engine.current.covenants.find(c => c.id === id);
  assert.equal(view('victoriaShip').count, 3);
  assert.equal(view('steadShip').active, false);
  assert.equal(view('yanShip'), undefined);
  assert.equal(preview(123, 116, 174, 175), 8);
  assert.equal(view('victoriaShip').count, 3);
  assert.equal(preview(122, 116), undefined);
  assert.equal(preview(122, 174), undefined);
  assert.equal(preview(122, 116, 118, 120, 124, 174), 4);
  assert.equal(view('victoriaShip').tier, 2);
}

function checkView(engine, table, at) {
  for (const row of table.rows) {
    const def = byIdentifier.get(row.identifier);
    const view = engine.current.covenants.find((c) => c.id === def.id);
    if (!view) {
      assert.equal(row.charCount, 0);
      assert.equal(row.active, false);
      if (def.stack) assert.equal(row.stackCount, 0);
      continue;
    }
    assert.equal(view.count, row.charCount, def.id);
    assert.equal(view.active, row.active, def.id);
    assert.equal(view.stackCount, def.stack ? row.stackCount : null, def.id);
    assert.equal(view.source, 'server');
    assert.equal(view.syncedAt, at);
  }
}

const totals = { records: 0, singlePackets: 0, battlePackets: 0, tables: 0, ownSnapshots: 0, teammateSnapshots: 0, teamUpdates: 0 };

function verifyRecordCovenants(label, filePath, expectedSummary) {
  const { frames } = readRecord(filePath);
  const seat = detectSeat(frames);
  assert(seat !== null, `${label}: 应识别本机座位`);
  const engine = new LiveEngine(loadChessData(root), seat, true);
  const hash = crypto.createHash('sha256');
  let tables = 0;
  for (const frame of frames) {
    const before = JSON.stringify(engine.current.covenants);
    let players = [];
    if (frame.dir === 's2c') {
      if (frame.msg === 306 || frame.msg === 354) {
        const table = parsePlayerBondTable(frame.data, frame.msg === 306 ? 12 : 19, identifiers);
        assert(table, `${label} msg=${frame.msg} t=${frame.t}`);
        players = [{ seat: frame.data[frame.msg === 306 ? 0 : 7], table }];
        totals.singlePackets++;
      } else if (frame.msg === 379) {
        players = parseBattleBondTables(frame.data, identifiers);
        assert.equal(players.length, 4, `${label} t=${frame.t}`);
        totals.battlePackets++;
      }
      if (players.length) {
        tables += players.length;
        hash.update(JSON.stringify([frame.msg, players.map((p) => [p.seat, p.table.rows.slice()
          .sort((a, b) => a.identifier - b.identifier).map((r) => [r.identifier, r.stackCount, r.charCount, r.active])])]) + '\n');
      }
      if (frame.msg === 302) players = parseTeamBondTables(frame.data, identifiers);
    }
    const steps = engine.push(frame);
    const own = players.find((p) => p.seat === seat);
    if (own) {
      checkView(engine, own.table, frame.t);
      if (frame.msg === 306) totals.ownSnapshots++;
      if (frame.msg === 302) totals.teamUpdates++;
    }
    if (frame.dir === 's2c' && frame.msg === 306 && frame.data[0] !== seat) {
      assert.equal(JSON.stringify(engine.current.covenants), before, '查看队友不能覆盖本机盟约');
      totals.teammateSnapshots++;
    }
    if (label.startsWith('2026-11-22')) {
      const seconds = (frame.t - frames[0].t) / 1000;
      const checkpoints = [[1738.482, 306, 227], [1901.373, 302, 268], [1994.665, 306, 280]];
      for (const [t, msg, stack] of checkpoints) if (Math.abs(seconds - t) < 0.0005 && frame.msg === msg && frame.dir === 's2c') {
        assert(own, '检查点必须从本包读出本机表，不能碰巧沿用上一份相同层数');
        assert.equal(engine.current.covenants.find((c) => c.id === 'lethaniaShip')?.stackCount, stack);
        assert.equal(engine.current.covenants.find((c) => c.id === 'lethaniaShip')?.syncedAt, frame.t);
      }
      if (Math.abs(seconds - 1738.482) < 0.0005 && frame.msg === 306) {
        const rows = engine.current.covenants;
        assert.equal(rows.find((c) => c.id === 'docShip').stackCount, 54);
        assert.equal(rows.find((c) => c.id === 'preciShip').stackCount, 51);
        assert.equal(rows.find((c) => c.id === 'steadShip').active, false);
        assert.equal(rows.find((c) => c.id === 'steadShip').stackCount, 2);
      }
    }
    if (label.startsWith('2026-11-23') && frame.dir === 's2c' && frame.msg === 306) {
      const seconds = (frame.t - frames[0].t) / 1000;
      const at = t => Math.abs(seconds - t) < 0.0005;
      const find = id => engine.current.covenants.find(c => c.id === id);
      // 独立解包 + 同步录像：1662s 坚守灰圈保留 13 层，1717s 已恢复激活。
      if (at(1661.568) || at(1715.264)) {
        assert(own); assert.equal(find('steadShip').stackCount, 13);
        assert.equal(find('steadShip').active, at(1715.264));
        if (at(1715.264)) { assert.equal(find('suntShip').count, 5); assert.equal(find('suntShip').tier, 2); }
      }
      // R12 → R13：层数增长后与 1877s / 2060s 录像圆圈逐项对应。
      for (const [t, stacks] of [[1876.053, [96, 105, 83, 33, 24, 66]], [2059.640, [124, 128, 95, 53, 36, 78]]]) if (at(t)) {
        assert(own);
        for (const [i, id] of ['preciShip', 'swiftShip', 'skillfulShip', 'steadShip', 'visiShip', 'miraShip'].entries())
          assert.equal(find(id)?.stackCount, stacks[i], id);
      }
    }
    // 每个事件所携带的快照也应包含当时收到的层数。
    // 结果、伤害与超时协防汇总属于刚结束的上一回合，保留上一回合盟约。
    const previousRoundStep = s => ['result', 'damage', 'assist'].includes(s.kind) && s.state.round !== engine.current.round;
    for (const step of steps.filter(previousRoundStep))
      assert.equal(JSON.stringify(step.state.covenants), before, '跨回合结果应保留上一回合盟约');
    if (own) for (const step of steps.filter(s => s.kind !== 'result' && !previousRoundStep(s))) {
      for (const c of step.state.covenants) if (c.source === 'server') {
        const id = definitions.get(c.id).identifier;
        const wire = own.table.rows.find((r) => r.identifier === id);
        assert.equal(c.stackCount, c.stack ? wire.stackCount : null);
      }
    }
  }
  if (expectedSummary) {
    const [expectedTables, expectedHash] = expectedSummary;
    assert.equal(tables, expectedTables);
    assert.equal(hash.digest('hex'), expectedHash, label);
  }
  totals.records++;
  totals.tables += tables;
  console.log(`PASS ${label}: ${tables} tables`);
}

// Layer 1：公开脱敏样例全量盟约解析与状态机同步验证（始终运行）
for (const meta of listPublicFixtureRecords()) {
  verifyRecordCovenants(meta.name + '.jsonl', meta.file, null);
}
assert(totals.tables >= 400, `公开样例应校验 >= 400 张盟约表，实际 ${totals.tables}`);

// Layer 2：维护者私有录包独立摘要与录像检查点核对（按文件命中逐条运行）
for (const [file, summary] of Object.entries(expected)) {
  const p = tryResolvePrivateRecord(file);
  if (!p) {
    if (isPrivateArchiveRequired()) assert.fail(`缺少维护者私有录包 ${file}`);
    skipPrivate(`盟约摘要与检查点 ${file}`);
    continue;
  }
  verifyRecordCovenants(file, p, summary);
}

// 损坏包、未知值与回退：优先取 2026-11-22 字节证据，无私有录包时回退公开 V3_1 多人样例
const priv22Path = tryResolvePrivateRecord('2026-11-22_17-03-35');
const latest = readRecord(priv22Path || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl')).frames;
let snapshot;
if (priv22Path) {
  snapshot = latest.find((f) => f.dir === 's2c' && f.msg === 306 &&
    Math.abs((f.t - latest[0].t) / 1000 - 1738.482) < 0.0005);
} else {
  const sampleSeat = detectSeat(latest);
  const v31Data = loadChessData(root, 'V3_1');
  const parseTeamSync = require('../dist/engine/parsers').parseTeamSync;
  snapshot = latest.find((f) => {
    if (f.dir !== 's2c' || f.msg !== 306 || f.data[0] !== sampleSeat) return false;
    const t = parsePlayerBondTable(f.data, 12, identifiers);
    if (!t || !t.rows.some((r) => !r.active && r.charCount > 0)) return false;
    const synced = parseTeamSync(f.data, v31Data.charIds, v31Data.itemIds);
    return synced[0]?.units?.length >= 4;
  }) || latest.find((f) => f.dir === 's2c' && f.msg === 306 && f.data[0] === sampleSeat);
}
assert(snapshot, '应找到用于损坏包/328验证的 s2c:306 帧');
const snapSeat = snapshot.data[0];
const table = parsePlayerBondTable(snapshot.data, 12, identifiers);
const bytes = snapshot.data.subarray(table.start, table.end);
if (priv22Path) {
  assert.equal(bytes.subarray(107, 114).toString('hex'), '0100e300000a04');
}
assert.equal(parseBondTable(bytes.subarray(0, -1), 0, identifiers), null);
for (const [at, value] of [[2, 2], [5, 1], [7, 255], [14, bytes[7]]]) {
  const broken = Buffer.from(bytes);
  broken[at] = value;
  assert.equal(parseBondTable(broken, 0, identifiers), null);
}
const reversed = Buffer.concat([bytes.subarray(0, 2), ...Array.from({ length: 26 }, (_, i) => bytes.subarray(2 + 7 * i, 9 + 7 * i)).reverse()]);
assert.deepEqual(parseBondTable(reversed, 0, identifiers).rows.sort((a, b) => a.identifier - b.identifier),
  table.rows.slice().sort((a, b) => a.identifier - b.identifier));
const isolated = new LiveEngine(loadChessData(root, 'V3_1'), snapSeat, true);
isolated.push(snapshot);
// 306 包含召唤物（f=3 与所属干员共用实体号）时也应完整解析出棋盘布局，且盟约层数来自服务器快照。
assert.equal(isolated.current.layoutPending, false);
if (priv22Path) {
  assert.equal(isolated.current.board.length, 8);
  assert.equal(isolated.current.covenants.find((c) => c.id === 'lethaniaShip').stackCount, 227);
} else {
  assert(isolated.current.board.length >= 1);
  assert(isolated.current.covenants.some((c) => c.source === 'server'));
}
const saved = JSON.stringify(isolated.current.covenants);
isolated.push({ ...snapshot, t: snapshot.t + 1, data: snapshot.data.subarray(0, table.end - 1) });
assert.equal(JSON.stringify(isolated.current.covenants), saved, '损坏包不得清零或覆盖最后一次完整同步');
const battle = latest.find((f) => f.msg === 379 && f.dir === 's2c');
assert.deepEqual(parseBattleBondTables(battle.data.subarray(0, -1), identifiers), []);
const unknown = new LiveEngine(loadChessData(root));
unknown.push(battle);
assert.equal(unknown.current.mySeat, null);
assert.deepEqual(unknown.current.covenants, []);
// 先收到拥有表、没有完整盟约表时，人数按布局估计，层数必须未知。
const fallback = new LiveEngine(loadChessData(root, 'V3_1'), snapSeat, true);
fallback.push({ ...snapshot, data: snapshot.data.subarray(0, table.start) });
const v31 = loadChessData(root, 'V3_1');
const units = require('../dist/engine/parsers').parseTeamSync(snapshot.data,
  v31.charIds, v31.itemIds)[0].units;
const layout = Buffer.alloc(3 + 10 * units.length);
layout[2] = units.length;
units.forEach((u, i) => {
  const at = 3 + 10 * i;
  layout.writeUInt32BE(u.e, at); layout.writeInt16BE(u.x, at + 4); layout.writeInt16BE(u.y, at + 6);
  layout[at + 8] = u.d; layout[at + 9] = u.f;
});
fallback.push({ t: snapshot.t + 1, dir: 'c2s', msg: 327, data: layout });
assert(fallback.current.covenants.length > 0);
assert(fallback.current.covenants.every((c) => c.stackCount === null && c.source === 'lineup'));
console.log('PASS malformed packets, ordering, unknown stacks, and unconfirmed seat');

// s2c:328 布局回执盟约增量：拖棋激活盟约后立即刷新 covenants 与 buildSimSnapshot，损坏包与队友包不污染本机
const make328 = (seatNum, unitList, bondRows) => {
  const buf = Buffer.alloc(3 + 10 * unitList.length + 2 + 7 * bondRows.length);
  buf[0] = seatNum;
  buf.writeUInt16BE(unitList.length, 1);
  unitList.forEach((u, i) => {
    const at = 3 + 10 * i;
    buf.writeUInt32BE(u.e, at);
    buf.writeInt16BE(u.x, at + 4);
    buf.writeInt16BE(u.y, at + 6);
    buf[at + 8] = u.d;
    buf[at + 9] = u.f;
  });
  const off = 3 + 10 * unitList.length;
  buf.writeUInt16BE(bondRows.length, off);
  bondRows.forEach((r, i) => {
    const at = off + 2 + 7 * i;
    buf[at] = r.active ? 1 : 0;
    buf.writeUInt16BE(r.stackCount, at + 1);
    buf[at + 3] = 0;
    buf[at + 4] = 0;
    buf[at + 5] = r.identifier;
    buf[at + 6] = r.charCount;
  });
  return buf;
};
const targetBond = priv22Path
  ? isolated.current.covenants.find((c) => c.id === 'steadShip')
  : (isolated.current.covenants.find((c) => !c.active) || { id: 'steadShip', stackCount: 2 });
const targetBondId = targetBond.id;
const targetIdent = definitions.get(targetBondId).identifier;
const targetStack = targetBond.stackCount ?? 2;
const otherIdent = definitions.get(targetBondId === 'preciShip' ? 'siracusaShip' : 'preciShip').identifier;
const delta328 = make328(snapSeat, units, [
  { identifier: otherIdent, stackCount: 51, charCount: 2, active: true },
  { identifier: targetIdent, stackCount: targetStack, charCount: 2, active: true },
]);
const parsed328 = parseLayoutReceipt(delta328, identifiers);
assert(parsed328 && parsed328.seat === snapSeat && parsed328.units.length === units.length && parsed328.rows.length === 2);
assert.equal(parseLayoutReceipt(delta328.subarray(0, -1), identifiers), null);
const badSeat328 = Buffer.from(delta328);
badSeat328[0] = 5;
assert.equal(parseLayoutReceipt(badSeat328, identifiers), null);

const covBefore328 = isolated.current.covenants.find((c) => c.id === targetBondId);
assert.equal(Boolean(covBefore328?.active), false);
isolated.push({ t: snapshot.t + 10, dir: 's2c', msg: 328, data: delta328 });
const covAfter328 = isolated.current.covenants.find((c) => c.id === targetBondId);
assert.equal(covAfter328.active, true, 's2c:328 应立即刷新本机盟约激活态');
assert.equal(covAfter328.count, 2);
assert.equal(covAfter328.stackCount, targetStack);
// 队友座位 328 不得覆盖本机盟约
const savedAfter328 = JSON.stringify(isolated.current.covenants);
const mateSeat = snapSeat === 1 ? 2 : 1;
const mate328 = make328(mateSeat, units, [{ identifier: targetIdent, stackCount: 99, charCount: 0, active: false }]);
isolated.push({ t: snapshot.t + 20, dir: 's2c', msg: 328, data: mate328 });
assert.equal(JSON.stringify(isolated.current.covenants), savedAfter328, '队友 s2c:328 不得污染本机盟约');
// 尚未收到全量盟约表前，328 不得构造残缺 server 快照
fallback.push({ t: snapshot.t + 10, dir: 's2c', msg: 328, data: delta328 });
assert(fallback.current.covenants.every((c) => c.source === 'lineup'));
console.log('PASS s2c:328 layout receipt bond delta');
console.log(JSON.stringify(totals));
