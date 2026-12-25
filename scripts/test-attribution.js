/**
 * 盟约层数归因全量回归测试：
 *  1. 校验全部 12 份历史录包均严格满足守恒不变量：baseline + sum(sources.stacks) === total；
 *  2. 校验全部 12 份录包的非 Boss 战叠层残差为 0（7,922 / 7,922 精确协议或规则+diff 守恒）；
 *  3. 核对典型对局的多通道来源拆解（339 局内、354 获得、306 复奏刷新/身份牌、302 休整开始/结束、强制休整、盟誓、Boss 战）；
 *  4. 核对 MatchReview.covenantAttribution 透传与一致性。
 */
const assert = require('node:assert/strict');
const path = require('node:path');
const { loadChessData } = require('../dist/engine/chess');
const { CovenantAttributor } = require('../dist/engine/attribution');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { readRecord } = require('../dist/engine/record');
const { buildMatchReview } = require('../dist/engine/review');
const { resolveChessData } = require('../dist/engine/version');
const {
  hasMaintainerArchive,
  listAllTestRecords,
  resolveFixtureRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');
const latest = loadChessData(root);
const hasArchive = hasMaintainerArchive();
const records = listAllTestRecords();
const pubCount = records.filter((r) => r.tier === 'public').length;
const privCount = records.filter((r) => r.tier === 'private').length;

assert(pubCount >= 6, `公开样例应至少包含 6 份，实际 ${pubCount}`);
if (hasArchive) assert(privCount >= 12, `维护者归档应至少包含 12 份私有录包，实际 ${privCount}`);

let totalTracked = 0;
let totalVerified = 0;
let totalBoss = 0;
let totalResidual = 0;
let pubVerified = 0;
let pubBoss = 0;
let privVerified = 0;
let privBoss = 0;

const byPubName = new Map();
const byPrivName = new Map();
const battlePeakLive = new Map(); // `${meta.tier}:${meta.name}#R${round}` -> LiveBattleUnitStack[]
const { parseBattle339 } = require('../dist/engine/attribution');
let liveChecks = 0, settledChecks = 0, nonStackFiltered = 0;

for (const meta of records) {
  const rec = readRecord(meta.file);
  const data = resolveChessData(latest, rec);
  const stackableByIdent = new Map();
  for (const b of data.bonds.values()) stackableByIdent.set(b.identifier, b.stack);
  const seat = detectSeat(rec.frames);
  const eng = new LiveEngine(data, seat ?? 4, seat !== null);
  const sumLive = (list, temp) => (list || []).reduce((s, u) => s + (temp ? u.tempStacks : u.stacks), 0);
  for (const f of rec.frames) {
    const before = eng.current.covenantAttribution?.liveBattleUnits;
    eng.push(f);
    const after = eng.current.covenantAttribution?.liveBattleUnits;
    if (eng.current.phase === 'battle' && after?.length) {
      battlePeakLive.set(`${meta.tier}:${meta.name}#R${eng.current.round}`, after);
    }
    if (before?.length && ['waiting', 'prep', 'assist', 'result'].includes(eng.current.phase)) {
      assert.equal(after, undefined);
      settledChecks++;
    }
    if (f.dir !== 'c2s' || f.msg !== 339 || !after) continue;
    const pkt = parseBattle339(f.data);
    if (!pkt) continue;
    const isOwn = eng.current.board.some(u => u.id === pkt.entityId)
      || eng.current.bench.some(u => u.id === pkt.entityId)
      || sumLive(after, false) !== sumLive(before, false)
      || sumLive(after, true) !== sumLive(before, true);
    if (!isOwn) continue;
    const sum = temp => pkt.entries.reduce((s, e) => {
      if (!!e.isTemp !== temp) return s;
      if (!temp && stackableByIdent.get(e.bondId) === false) {
        nonStackFiltered++;
        return s;
      }
      return s + e.delta;
    }, 0);
    assert.equal(sumLive(after, false), sumLive(before, false) + sum(false));
    assert.equal(sumLive(after, true), sumLive(before, true) + sum(true));
    for (const u of after) {
      assert.equal(u.bonds.reduce((s, b) => s + b.stacks, 0), u.stacks);
    }
    liveChecks++;
  }
  const attr = eng.current.covenantAttribution;
  if (eng.current.round === 0 && !attr) continue; // 跳过未开局录包
  assert(attr, `${meta.name} 应产出 covenantAttribution`);

  for (const b of attr.bonds) {
    const sum = b.sources.reduce((s, e) => s + e.stacks, 0);
    assert.equal(b.baseline + sum, b.total, `${meta.name} ${b.name} 守恒失败: ${b.baseline} + ${sum} !== ${b.total}`);
    assert.equal(b.tracked, sum, `${meta.name} ${b.name} tracked 与来源和不一致`);
    assert.equal(b.residualStacks, 0, `${meta.name} ${b.name} 存在未闭合残差: ${b.residualStacks}`);
  }
  assert.equal(attr.totalResidual, 0, `${meta.name} 总残差应为 0`);

  totalTracked += attr.totalTracked;
  totalVerified += attr.totalVerified;
  totalBoss += attr.totalBoss;
  totalResidual += attr.totalResidual;
  if (meta.tier === 'public') {
    pubVerified += attr.totalVerified;
    pubBoss += attr.totalBoss;
    byPubName.set(meta.name, attr);
  } else {
    privVerified += attr.totalVerified;
    privBoss += attr.totalBoss;
    byPrivName.set(meta.name, attr);
  }
}

assert(liveChecks > 0 && settledChecks > 0);
if (hasArchive) assert(nonStackFiltered > 0, '全量维护者归档应覆盖非可叠层盟约过滤');
console.log('339 live / settled / nonStackFiltered checks', liveChecks, settledChecks, nonStackFiltered);
assert.equal(totalResidual, 0, '全部测试录包总残差应严格为 0');
assert(pubVerified > 2000, `公开样例应验证通过 >2000 层，实际 ${pubVerified}`);
assert(pubBoss > 500, `公开样例 Boss 战层数应 >500，实际 ${pubBoss}`);
if (hasArchive) {
  assert(privVerified > 7500, `维护者私有归档应验证通过 >7500 层，实际 ${privVerified}`);
  assert(privBoss > 900, `维护者私有归档 Boss 战层数应 >900，实际 ${privBoss}`);
}

// Boss 战以本人永久累计为准。跨回合有服务端表时重新校准，末轮无表时保留累计。
{
  const attr = new CovenantAttributor(latest);
  const id = latest.bonds.get('preciShip').identifier;
  const sync = (round, nextPhase, stackCount) => attr.onBondSync({
    source: '302', round, isNewRound: nextPhase === 'prep', nextPhase,
    prevPhase: nextPhase === 'prep' ? 'battle' : 'prep', prevRoster: null, nextRoster: null,
    table: { rows: [{ identifier: id, active: true, charCount: 2, stackCount }] },
  });
  const bond = () => attr.snapshot().bonds[0];
  sync(14, 'battle', 100);
  assert(!attr.onBossLayers(14, 1, [2, id, 0, 5, 105]));
  assert(!attr.onBossLayers(14, 1, [1, id, 0, 5]));
  assert(attr.onBossLayers(14, 1, [1, id, 1, 3, 3]));
  assert.equal(bond().liveBattleTempDelta, 3);
  assert.equal(bond().total, 100);
  assert(attr.onBossLayers(14, 1, [1, id, 0, 2, 108]));
  assert(!attr.onBossLayers(14, 1, [1, id, 0, 2, 108]));
  assert(!attr.onBossLayers(14, 1, [1, id, 0, 3, 103]));
  assert.equal(bond().bossStacks, 8);
  sync(15, 'prep', 107);
  assert.equal(bond().liveBattleTempDelta, undefined);
  assert.equal(bond().prevRoundDelta, 7);
  assert.equal(bond().bossStacks, 7);
  sync(15, 'battle', 107);
  assert(!attr.onBossLayers(14, 1, [1, id, 0, 5, 112]));
  assert(attr.onBossLayers(15, 1, [1, id, 0, 4, 111]));
  attr.finishLiveUnits();
  assert.equal(bond().total, 111);
  assert.equal(bond().bossStacks, 11);
  assert.equal(bond().roundDelta, 4);
  assert.deepEqual(attr.snapshot().roundHistory.map(p => p.totals.preciShip), [107, 111]);
  sync(15, 'result', 112);
  assert.equal(bond().total, 112);
  assert.equal(bond().bossStacks, 12);
  assert.equal(bond().roundDelta, 5);
  assert.equal(bond().residualStacks, 0);
}

// 重点对局明细断言 1：苏苏洛·强制休整 + 安洁莉娜 + 塞雷娅 + 复奏 + 伺夜 + 霍尔海雅 + Boss 战
{
  const attr = [...byPrivName.entries()].find(([n]) => n.includes('2026-11-26_21-17-00'))?.[1];
  if (!attr && !hasArchive) {
    skipPrivate('2026-11-26_21-17-00 苏苏洛·强制休整明细归因');
  } else {
    assert(attr, '应找到 2026-11-26_21-17-00 录包');
    const sira = attr.bonds.find((b) => b.bondId === 'siracusaShip');
    assert(sira && sira.total === 506, `叙拉古应为 506 层，实际 ${sira?.total}`);
    const src = (name) => sira.sources.find((s) => s.name === name);
    assert.equal(src('安洁莉娜')?.stacks, 126);
    assert.equal(src('强制休整')?.stacks, 124);
    assert.equal(src('强制休整')?.kind, 'band');
    assert.equal(src('塞雷娅')?.stacks, 100);
    assert.equal(src('伺夜')?.stacks, 96);
    assert.equal(src('伺夜')?.confidence, 'exact');
    assert.equal(src('复奏')?.stacks, 38);
    assert.equal(src('复奏')?.channels.refresh, 38);
    assert.equal(src('Boss 战叠层')?.stacks, 20);
    assert.equal(src('Boss 战叠层')?.confidence, 'boss');
    assert.equal(src('拉普兰德')?.stacks, 2);

    const preci = attr.bonds.find((b) => b.bondId === 'preciShip');
    assert(preci && preci.total === 300);
    assert.equal(preci.sources.find((s) => s.name === '霍尔海雅')?.stacks, 132);
    assert.equal(preci.sources.find((s) => s.name === '伺夜')?.stacks, 92);
    assert.equal(preci.sources.find((s) => s.name === 'Boss 战叠层')?.stacks, 68);
    assert.equal(preci.sources.find((s) => s.name === '灰喉')?.stacks, 8);
  }
}

// 重点对局明细断言 2：团队盟誓（流明的盟誓 +15）+ 变形同构体赋予迅捷 + 中途抓包 baseline
{
  const attr = [...byPrivName.entries()].find(([n]) => n.includes('2026-11-21_18-56-16'))?.[1];
  if (!attr && !hasArchive) {
    skipPrivate('2026-11-21_18-56-16 团队盟誓与变形同构体明细');
  } else {
    assert(attr, '应找到 2026-11-21_18-56-16 录包');
    assert.equal(attr.hasBaseline, true);
    const doc = attr.bonds.find((b) => b.bondId === 'docShip');
    assert(doc && doc.total === 284);
    const oath = doc.sources.find((s) => s.name === '流明的盟誓');
    assert.equal(oath?.kind, 'allybuff');
    assert.equal(oath?.stacks, 15);
    const swift = attr.bonds.find((b) => b.bondId === 'swiftShip');
    assert(swift && swift.total === 325);
    assert(swift.sources.find((s) => s.name === 'Boss 战叠层')?.note?.includes('霍尔海雅'), '变形同构体赋予迅捷后应识别霍尔海雅为 Boss 候选');
  }
}

// 重点对局明细断言 3：306 随身身份牌（+6 聚合 / +6 灵巧）与 302 决策转休整（空弦/青枳）
{
  const attr = [...byPrivName.entries()].find(([n]) => n.includes('2026-11-18'))?.[1];
  if (!attr && !hasArchive) {
    skipPrivate('2026-11-18 随身身份牌与决策转休整明细');
  } else {
    assert(attr);
    const doc = attr.bonds.find((b) => b.bondId === 'docShip');
    assert(doc && doc.sources.some((s) => s.kind === 'item' && s.name === '随身身份牌' && s.stacks === 6));
  }
}

// 重点对局明细断言 4：MatchReview 透传 covenantAttribution（公开样例必跑 + 私有录包复验）
{
  const pubRev = buildMatchReview(readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl')), latest);
  assert(pubRev.covenantAttribution, '公开样例 MatchReview 应包含 covenantAttribution');
  assert.equal(pubRev.covenantAttribution.totalTracked, 941);
  const egir = pubRev.covenantAttribution.bonds.find(b => b.bondId === 'egirShip');
  assert.equal(egir.total, 400);
  assert.equal(egir.bossStacks, 166);
  assert.equal(egir.roundDelta, 79);
  assert.deepEqual(pubRev.covenantAttribution.roundHistory.slice(-2).map(p => p.totals.egirShip), [321, 400]);
  assert.equal(pubRev.finalBonds.find(b => b.id === 'egirShip').stackCount, 400);
  assert.equal(pubRev.covenantAttribution.totalResidual, 0);

  const meta = records.find((r) => r.tier === 'private' && r.name.includes('2026-11-26_21-17-00'));
  if (!meta && !hasArchive) {
    skipPrivate('2026-11-26_21-17-00 MatchReview covenantAttribution 透传');
  } else {
    assert(meta, '应找到 2026-11-26_21-17-00 私有录包');
    const rev = buildMatchReview(readRecord(meta.file), latest);
    assert(rev.covenantAttribution, 'MatchReview 应包含 covenantAttribution');
    assert.equal(rev.covenantAttribution.totalTracked, 1087);
    assert.equal(rev.covenantAttribution.totalResidual, 0);
  }
}

// 重点对局明细断言 5：战中 c2s:339 华法琳与前方干员精确拆分（实时 liveBattleUnits + 战后盟约归因）
if (!hasArchive) {
  skipPrivate('私有录包战中 c2s:339 华法琳精确拆分明细');
} else {
  const findPeak = (substr, round) => {
    const entry = [...battlePeakLive.entries()].find(([k]) => k.startsWith('private:') && k.includes(substr) && k.endsWith(`#R${round}`));
    assert(entry, `应找到 ${substr} R${round} liveBattleUnits`);
    return entry[1];
  };
  const stacksOf = (list, name, golden) =>
    list.filter(u => u.name === name && (golden === undefined || u.golden === golden)).reduce((s, u) => s + u.stacks, 0);

  // 1) 华法琳★ + 霍尔海雅★（不同步长 2 vs 8，含大嘴莫布临时精锐）
  const r13Mob = findPeak('2026-12-05_17-49-21', 13);
  assert.equal(stacksOf(r13Mob, '霍尔海雅', true), 90, '大嘴莫布 R13 霍尔海雅★自身应为 90');
  assert.equal(stacksOf(r13Mob, '华法琳', true), 60, '大嘴莫布 R13 华法琳★授予应拆分归因到华法琳★ = 60');
  const r7Mob = findPeak('2026-12-05_17-49-21', 7);
  assert.equal(stacksOf(r7Mob, '霍尔海雅'), 46, '大嘴莫布 R7 临时精锐霍尔海雅自身应为 46');
  assert.equal(stacksOf(r7Mob, '华法琳', false), 18, '大嘴莫布 R7 华法琳应拆分得 18');

  // 2) 双华法琳（普通+精锐）同时授予水灯心★（含凛御银灰上限倍率 + 独行过滤）
  const r12Gol = findPeak('2026-12-12_22-47-41', 12);
  assert.equal(stacksOf(r12Gol, '华法琳', false), 26, '歌利亚 R12 普通华法琳应得 26');
  assert.equal(stacksOf(r12Gol, '华法琳', true), 50, '歌利亚 R12 精锐华法琳★应得 50');
  assert.equal(stacksOf(r12Gol, '水灯心'), 0, '歌利亚 R12 水灯心★自身无永久叠层，不应残留华法琳或独行层数');

  // 3) 华法琳 + 陨星（同步长 +1/+1 与 +2/+2，按同帧触发序 + 上限余量拆分）
  const r8Met = findPeak('2026-12-09_20-18-08', 8);
  assert.equal(stacksOf(r8Met, '陨星'), 4, '车尔尼 R8 陨星自身应为 4');
  assert.equal(stacksOf(r8Met, '华法琳', false), 14, '车尔尼 R8 华法琳应拆分得 14');
  const r13Met = findPeak('2026-11-23_22-34-14', 13);
  assert.equal(stacksOf(r13Met, '陨星', true), 4, '阿米娅 R13 陨星★自身应为 4');
  assert.equal(stacksOf(r13Met, '华法琳', true), 14, '阿米娅 R13 华法琳★应拆分得 14');

  // 4) 华法琳★ -> 仇白★（无自带叠层干员）
  const r12Qb = findPeak('2026-11-21_21-55-46', 12);
  assert.equal(stacksOf(r12Qb, '华法琳', true), 57, '坎诺特-渡桥 R12 华法琳★应得 57');
  assert.equal(stacksOf(r12Qb, '仇白'), 0, '坎诺特-渡桥 R12 仇白★不应残留华法琳层数');

  // 5) 华法琳 -> 佩佩（同步长 +1/+1 控场成对触发）& 华法琳★ -> 霍尔海雅 + 正直教官
  const r6Pepe = findPeak('2026-11-21_18-56-16', 6);
  assert.equal(stacksOf(r6Pepe, '佩佩'), 27, '坎诺特-坚雷 R6 佩佩自身应为 27');
  assert.equal(stacksOf(r6Pepe, '华法琳', false), 1, '坎诺特-坚雷 R6 华法琳应得 1');
  const r13Can = findPeak('2026-11-21_18-56-16', 13);
  assert.equal(stacksOf(r13Can, '霍尔海雅'), 96, '坎诺特-坚雷 R13 霍尔海雅自身应为 96');
  assert.equal(stacksOf(r13Can, '华法琳', true), 102, '坎诺特-坚雷 R13 华法琳★应得 102');

  // 6) 华法琳 -> 水月（混杂阿戈尔吞噬 +4）
  const r12Pith = findPeak('2026-12-15_22-15-03', 12);
  assert.equal(stacksOf(r12Pith, '水月'), 4, 'Pith R12 水月应保留阿戈尔吞噬 4');
  assert.equal(stacksOf(r12Pith, '华法琳', false), 2, 'Pith R12 华法琳应得 2');

  // 7) 战后盟约归因也准确归因到华法琳，且全盘 0 残差
  const mobAttr = [...byPrivName.entries()].find(([n]) => n.includes('2026-12-05_17-49-21'))?.[1];
  assert(mobAttr);
  const mobPreci = mobAttr.bonds.find(b => b.bondId === 'preciShip');
  const warfSrc = mobPreci?.sources.find(s => s.name === '华法琳');
  assert(warfSrc && warfSrc.stacks > 0, '大嘴莫布战后精准盟约归因应包含华法琳战中授予层数');
}

// 重点断言 6：合成 c2s:339 验证双同星华法琳合并归因、白+金独立拆分及阿米娅联动
{
  const make339 = (entityId, seq, entries) => {
    const buf = Buffer.alloc(8 + entries.length * 6);
    buf.writeUInt32BE(entityId, 0);
    buf.writeUInt16BE(seq, 4);
    buf.writeUInt16BE(entries.length, 6);
    entries.forEach((e, i) => {
      const off = 8 + i * 6;
      buf[off] = e.isTemp ? 1 : 0;
      buf[off + 1] = e.bondId;
      buf.writeUInt16BE(e.delta, off + 2);
      buf.writeUInt16BE(e.total ?? e.delta, off + 4);
    });
    return buf;
  };

  const runSynth339 = (board, activeBondIds, packets) => {
    const attr = new CovenantAttributor(latest);
    const table = {
      rows: activeBondIds.map((identifier) => ({ identifier, active: true, count: 4, tier: 1, stackCount: 0, maxCount: 4 })),
    };
    const roster = { board, bench: [] };
    attr.onBondSync({ source: '302', table, round: 10, prevPhase: 'prep', nextPhase: 'prep', prevRoster: null, nextRoster: roster });
    attr.onBondSync({ source: '302', table, round: 10, prevPhase: 'prep', nextPhase: 'battle', prevRoster: roster, nextRoster: roster });
    for (const pkt of packets) {
      attr.onBattle339(make339(pkt.entityId, pkt.seq, pkt.entries), pkt.at);
    }
    return attr.snapshot().liveBattleUnits || [];
  };

  const uQiubai = { id: 50, chess: 228, name: '仇白', av: 'char_4082_qiubai', golden: false, lv: 4, x: 3, y: 4, dn: 1, equipChesses: [] };
  const uHohey = { id: 50, chess: 153, name: '霍尔海雅', av: 'char_4027_heyak', golden: true, lv: 4, x: 3, y: 4, dn: 1, equipChesses: [] };
  const uWarfW = (id, x, y, dn) => ({ id, chess: 262, name: '华法琳', av: 'char_171_bldsk', golden: false, lv: 4, x, y, dn, equipChesses: [] });
  const uWarfG = (id, x, y, dn) => ({ id, chess: 263, name: '华法琳', av: 'char_171_bldsk', golden: true, lv: 4, x, y, dn, equipChesses: [] });
  const uAmiyaW = (id, x, y, dn) => ({ id, chess: 276, name: '阿米娅', av: 'char_1037_amiya3', golden: false, lv: 5, x, y, dn, equipChesses: [] });
  const byUid = (list, uid) => list.find((u) => u.uid === uid)?.stacks ?? 0;

  // 6a) 双白华法琳（反序 id=200/100）-> 仇白：+2,+2,+2,+1 归属最小 id=100 共 14 层
  const live2W = runSynth339(
    [uQiubai, uWarfW(200, 3, 3, 1), uWarfW(100, 3, 5, 3)],
    [1, 13],
    [2, 2, 2, 1].map((d, i) => ({ entityId: 50, seq: i + 1, at: 1000 + i * 5000, entries: [{ bondId: 1, delta: d }, { bondId: 13, delta: d }] })),
  );
  assert.equal(byUid(live2W, 100), 14, '双白华法琳应全部归属最小 uid=100');
  assert.equal(byUid(live2W, 200), 0);
  assert.equal(byUid(live2W, 50), 0);

  // 6b) 双白华法琳 + 白阿米娅 -> 仇白：+3,+3,+3,+2 共 22 层归属 uid=100
  const live2WA = runSynth339(
    [uQiubai, uWarfW(200, 3, 3, 1), uWarfW(100, 3, 5, 3), uAmiyaW(300, 2, 4, 0)],
    [1, 13],
    [3, 3, 3, 2].map((d, i) => ({ entityId: 50, seq: i + 1, at: 1000 + i * 5000, entries: [{ bondId: 1, delta: d }, { bondId: 13, delta: d }] })),
  );
  assert.equal(byUid(live2WA, 100), 22, '双白华法琳 + 白阿米娅 4 次触发应得 22 层');
  assert.equal(byUid(live2WA, 200), 0);
  assert.equal(byUid(live2WA, 300), 0);

  // 6c) 白华法琳 + 金华法琳★ + 白阿米娅 -> 仇白：白 7×2×2=28，金 7×3×2=42
  const pktsWG = [];
  for (let i = 0; i < 7; i++) {
    const t = 1000 + i * 5000;
    pktsWG.push({ entityId: 50, seq: i * 2 + 1, at: t, entries: [{ bondId: 1, delta: 2 }, { bondId: 13, delta: 2 }] });
    pktsWG.push({ entityId: 50, seq: i * 2 + 2, at: t, entries: [{ bondId: 1, delta: 3 }, { bondId: 13, delta: 3 }] });
  }
  const liveWG = runSynth339([uQiubai, uWarfW(100, 3, 3, 1), uWarfG(200, 3, 5, 3), uAmiyaW(300, 2, 4, 0)], [1, 13], pktsWG);
  assert.equal(byUid(liveWG, 100), 28, '异星白华法琳 + 白阿米娅应拆分得 28');
  assert.equal(byUid(liveWG, 200), 42, '异星金华法琳★ + 白阿米娅应拆分得 42');
  assert.equal(byUid(liveWG, 50), 0);

  // 6d) 双白华法琳 + 白阿米娅 -> 霍尔海雅★（自身 +5 × 8 轮 = 80；双白华法琳 +3,+3,+3,+2 = 22）
  const pktsHohey = [];
  const wSeq = [3, 3, 3, 2];
  for (let i = 0; i < 8; i++) {
    const t = 1000 + i * 5000;
    pktsHohey.push({ entityId: 50, seq: pktsHohey.length + 1, at: t, entries: [{ bondId: 26, delta: 5 }, { bondId: 11, delta: 5 }] });
    if (i < wSeq.length) {
      pktsHohey.push({ entityId: 50, seq: pktsHohey.length + 1, at: t, entries: [{ bondId: 26, delta: wSeq[i] }, { bondId: 11, delta: wSeq[i] }] });
    }
  }
  const liveHohey = runSynth339([uHohey, uWarfW(200, 3, 3, 1), uWarfW(100, 3, 5, 3), uAmiyaW(300, 2, 4, 0)], [26, 11], pktsHohey);
  assert.equal(byUid(liveHohey, 50), 80, '霍尔海雅★自身 8 次开技(+5/盟约)应保留 80');
  assert.equal(byUid(liveHohey, 100), 22, '双白华法琳 + 白阿米娅应拆分归属 uid=100 = 22');
  assert.equal(byUid(liveHohey, 200), 0);

  // 6e) Mon3tr(+30%) + 薇薇安娜(+7) 混叠顺序无关：白华法琳(base 7 -> ceil(7×1.3)+7 = 17/盟约) + 霍尔海雅(base 8 -> ceil(8×1.3)+7 = 18/盟约)
  const uHoheyW = { id: 50, chess: 152, name: '霍尔海雅', av: 'char_4027_heyak', golden: false, lv: 4, x: 3, y: 4, dn: 1, equipChesses: [] };
  const uM3W = { id: 60, chess: 210, name: 'Mon3tr', av: 'char_4179_monstr', golden: false, lv: 5, x: 3, y: 5, dn: 1, equipChesses: [] };
  const uVivW = { id: 70, chess: 100, name: '薇薇安娜', av: 'char_4098_vvana', golden: false, lv: 5, x: 5, y: 7, dn: 1, equipChesses: [] };
  for (const pair of [[uM3W, uVivW], [uVivW, uM3W]]) {
    const pktsMix = [];
    // 霍尔海雅 5 次开技 (+4,+4,+4,+4,+2 = 18/盟约)，华法琳 17 次 (+1×17 = 17/盟约)
    const hoSteps = [4, 4, 4, 4, 2];
    for (let i = 0; i < 17; i++) {
      const t = 1000 + i * 2000;
      if (i < hoSteps.length) {
        pktsMix.push({ entityId: 50, seq: pktsMix.length + 1, at: t, entries: [{ bondId: 26, delta: hoSteps[i] }, { bondId: 11, delta: hoSteps[i] }] });
      }
      pktsMix.push({ entityId: 50, seq: pktsMix.length + 1, at: t, entries: [{ bondId: 26, delta: 1 }, { bondId: 11, delta: 1 }] });
    }
    const liveMix = runSynth339([...pair, uHoheyW, uWarfW(100, 3, 3, 1)], [26, 11], pktsMix);
    assert.equal(byUid(liveMix, 50), 36, '霍尔海雅吃 M3+薇 应精确截断在 18×2=36');
    assert.equal(byUid(liveMix, 100), 34, '华法琳吃 M3+薇 应精确截断在 17×2=34');
  }

  // 6f) 合成校验：非可叠层盟约（soloShip, stack=false）在 c2s:339 中必须被过滤，不计入 liveBattleUnits
  const soloId = latest.bonds.get('soloShip').identifier;
  const liveSoloFiltered = runSynth339(
    [uQiubai, uWarfW(100, 3, 3, 1)],
    [1, soloId],
    [{ entityId: 50, seq: 1, at: 1000, entries: [{ bondId: 1, delta: 1 }, { bondId: soloId, delta: 5 }] }],
  );
  assert.equal(liveSoloFiltered.reduce((s, u) => s + u.stacks, 0), 1, '独行(非可叠层) c2s:339 delta 必须被过滤，仅计入可叠层盟约');
  assert.equal(byUid(liveSoloFiltered, 100), 1, '华法琳仅计入可叠层盟约 1 层');
}

// 重点断言 7：休整期结束 SERVER_ADD_BOND_ACTIVATED_MOST_LAYER（星源/夏栎）结算中途反超最高层
{
  // 7a) 真实录包 2026-12-19 三船光平：R6 休整结束迷迭香(+10)先将助力推至 10 超过灵巧(6)，星源★(+4)叠入助力
  const attrMifune = [...byPrivName.entries()].find(([n]) => n.includes('2026-12-19_12-57-47'))?.[1];
  if (!attrMifune && !hasArchive) {
    skipPrivate('2026-12-19_12-57-47 三船光平星源反超实录');
  } else {
    assert(attrMifune, '应找到 2026-12-19_12-57-47 录包');
    const deput = attrMifune.bonds.find((b) => b.bondId === 'deputShip');
    assert(deput && deput.total === 83, `三船光平助力应为 83 层，实际 ${deput?.total}`);
    assert.equal(deput.residualStacks, 0, '三船光平助力残差应为 0');
    assert.equal(deput.sources.find((s) => s.name === '星源')?.stacks, 16, '三船光平助力中星源应归因 16 层（R6–R9 各 +4）');
  }

  // 7b) 合成校验：单星源★反超、多干员(夏栎+星源★)中途反超拆分、以及低层盟约不可冒领防护
  const deputId = latest.bonds.get('deputShip').identifier;
  const skillId = latest.bonds.get('skillfulShip').identifier;
  const mkTable = (skillStack, deputStack) => ({
    rows: [
      { identifier: skillId, active: true, count: 2, charCount: 2, tier: 1, stackCount: skillStack, maxCount: 2 },
      { identifier: deputId, active: true, count: 2, charCount: 2, tier: 1, stackCount: deputStack, maxCount: 2 },
    ],
  });
  const uClick = { id: 144, chess: 162, name: '卡达', av: 'char_328_cammou', golden: false, lv: 1, x: 3, y: 3, dn: 1, equipChesses: [] };
  const uRosm = { id: 379, chess: 140, name: '迷迭香', av: 'char_391_rosmon', golden: false, lv: 5, x: 4, y: 4, dn: 1, equipChesses: [] };
  const uMirror = { id: 142, chess: 286, name: '镜匠', av: 'char_4169_caledo', golden: false, lv: 1, x: 3, y: 5, dn: 1, equipChesses: [] };
  const uAstgG = { id: 378, chess: 269, name: '星源', av: 'char_135_halo', golden: true, lv: 2, x: 4, y: 5, dn: 1, equipChesses: [] };
  const uQuercus = { id: 196, chess: 196, name: '夏栎', av: 'char_492_quercu', golden: false, lv: 1, equipChesses: [] };

  // 同层不能用人数或枚举顺序猜目标。即使当前领先，其他休整效果也可能反超。
  const preview = (rows, board = [], bench = [uQuercus]) => new CovenantAttributor(latest)
    .previewPredictedLayers({ board, bench, itemChesses: new Map() }, new Map(rows.map(r => [r.identifier, r])));
  const tie = mkTable(0, 0).rows;
  tie[1].identifier = latest.bonds.get('preciShip').identifier;
  tie[1].charCount = 3;
  for (const rows of [tie, [...tie].reverse()]) {
    const pred = preview(rows);
    assert.deepEqual(pred.prepEnd.map(g => [g.name, g.layers, g.randomSources]),
      [['精准', 0.5, ['夏栎']], ['灵巧', 0.5, ['夏栎']]]);
  }
  const leader = preview([{ ...tie[0], stackCount: 5 }, tie[1]]);
  assert.equal(leader.prepEnd[0].randomSources, undefined);
  assert.equal(leader.prepEnd[0].identifier, skillId);
  assert.equal(leader.prepEnd[0].layers, 1);
  const cross = preview(mkTable(6, 0).rows, [uClick, uRosm, uMirror, uAstgG], []);
  assert.equal(cross.prepEnd.find(g => g.identifier === deputId).layers, 17);
  assert.equal(cross.prepEnd.find(g => g.identifier === skillId).layers, 4);
  const split = preview(mkTable(6, 0).rows, [uAstgG, uMirror, uClick, uRosm]);
  assert.equal(split.prepEnd.find(g => g.identifier === skillId).layers, 5);
  assert.equal(split.prepEnd.find(g => g.identifier === deputId).layers, 17);
  // 夏栎先随机 +1，卡达再给灵巧 +1，星源★有一半路径需要二次抽选。
  const repeated = preview(tie, [uAstgG, uClick]);
  assert.deepEqual(repeated.prepEnd.map(g => [g.name, g.layers]), [['灵巧', 4.5], ['精准', 1.5]]);

  const letter = preview([{ ...tie[0], stackCount: 5 }, { ...tie[1], stackCount: 6 }],
    [{ ...uClick, chess: 24, name: '携带者', equipChesses: [416] }]);
  assert.equal(letter.prepEnd.find(g => g.identifier === skillId).layers, 3);

  const runPrepFin = (roster, beforeStacks, afterStacks) => {
    const attr = new CovenantAttributor(latest);
    attr.onBondSync({
      source: '306',
      table: mkTable(beforeStacks[0], beforeStacks[1]),
      round: 6,
      prevPhase: 'prep',
      nextPhase: 'prep',
      prevRoster: null,
      nextRoster: roster,
    });
    attr.onBondSync({
      source: '302',
      table: mkTable(afterStacks[0], afterStacks[1]),
      round: 6,
      prevPhase: 'prep',
      nextPhase: 'battle',
      prevRoster: roster,
      nextRoster: roster,
    });
    return attr.snapshot();
  };

  // 单星源★反超：灵巧 6->10(+4=卡达1+镜匠1+助力2)，助力 0->17(+17=迷迭香10+镜匠1+助力2+星源★4)
  const snapCross = runPrepFin({ board: [uClick, uRosm, uMirror, uAstgG], bench: [], itemChesses: new Map() }, [6, 0], [10, 17]);
  assert.equal(snapCross.totalResidual, 0, '单星源★中途反超应 0 残差');
  assert.equal(snapCross.bonds.find((b) => b.bondId === 'deputShip')?.sources.find((s) => s.name === '星源')?.stacks, 4);
  assert.equal(snapCross.bonds.find((b) => b.bondId === 'skillfulShip')?.sources.find((s) => s.name === '星源'), undefined);

  // 多干员拆分：整备区夏栎(+1)先叠灵巧(6->7)，迷迭香(+10)推高助力后星源★(+4)叠助力
  const snapSplit = runPrepFin({ board: [uClick, uRosm, uMirror, uAstgG], bench: [uQuercus], itemChesses: new Map() }, [6, 0], [11, 17]);
  assert.equal(snapSplit.totalResidual, 0, '夏栎+星源★跨盟约拆分应 0 残差');
  assert.equal(snapSplit.bonds.find((b) => b.bondId === 'skillfulShip')?.sources.find((s) => s.name === '夏栎')?.stacks, 1);
  assert.equal(snapSplit.bonds.find((b) => b.bondId === 'deputShip')?.sources.find((s) => s.name === '星源')?.stacks, 4);

  // 不可行低层防护：灵巧=20，助力无迷迭香仅到 6（6-4=2 < 20），绝不能把星源★错误归因给助力
  const snapGuard = runPrepFin({ board: [uAstgG], bench: [], itemChesses: new Map() }, [20, 0], [22, 6]);
  assert.equal(snapGuard.bonds.find((b) => b.bondId === 'deputShip')?.sources.find((s) => s.name === '星源'), undefined);
  assert.equal(snapGuard.bonds.find((b) => b.bondId === 'deputShip')?.residualStacks, 4, '不满足最高层可达边界的差额必须保留为残差');
}

// 重点断言 8：投资人盟约（investShip）对 SERVER_GAIN 的 2× / 3× 倍增归因与预计叠层
{
  // 8a) 真实录包 2026-12-20_22-22-12 歌利亚：投资人 <100 层 2× 与 >=100 层 3×（铃兰 + 忍冬/锡人 + 伊桑卖赠忍冬 + R14->R15）
  const attrGol = [...byPrivName.entries()].find(([n]) => n.includes('2026-12-20_22-22-12'))?.[1];
  if (!attrGol && !hasArchive) {
    skipPrivate('2026-12-20_22-22-12 歌利亚投资人倍增实录');
  } else {
    assert(attrGol, '应找到 2026-12-20_22-22-12 录包');
    assert.equal(attrGol.totalResidual, 0, '歌利亚投资人局应严格 0 残差');
    const sira = attrGol.bonds.find((b) => b.bondId === 'siracusaShip');
    assert(sira && sira.total === 429 && sira.residualStacks === 0 && sira.bossStacks === 0);
    assert.equal(sira.sources.find((s) => s.name === '铃兰')?.stacks, 192, '铃兰 2×(R9–R12) + 3×双铃兰(R14–R15) 应归因 192');
    assert.equal(sira.sources.find((s) => s.name === '忍冬')?.stacks, 66, '忍冬 2×买/合 + 3×伊桑卖赠应归因 66');
    const swift = attrGol.bonds.find((b) => b.bondId === 'swiftShip');
    assert(swift && swift.total === 294 && swift.residualStacks === 0 && swift.bossStacks === 0);
    const kjerag = attrGol.bonds.find((b) => b.bondId === 'kjeragShip');
    assert(kjerag && kjerag.total === 158 && kjerag.residualStacks === 0 && kjerag.bossStacks === 0);
    assert.equal(kjerag.sources.find((s) => s.name === '铃兰')?.stacks, 144);
    const invest = attrGol.bonds.find((b) => b.bondId === 'investShip');
    assert(invest && invest.total === 106 && invest.residualStacks === 0);
    assert.equal(invest.sources.find((s) => s.name === '铃兰')?.stacks, 16);
    assert.equal(invest.sources.find((s) => s.name === '锡人')?.stacks, 20);
  }

  // 8b) 合成校验：previewPredictedLayers + 306 伊桑赠卡 3× + 投资人干员 3 合 1 跌破门槛回落 1×
  const siraId = latest.bonds.get('siracusaShip').identifier;
  const swiftId = latest.bonds.get('swiftShip').identifier;
  const invId = latest.bonds.get('investShip').identifier;
  const uSuz = { id: 175, chess: 110, name: '铃兰', av: 'char_358_lisa', golden: false, lv: 5, x: 4, y: 3, dn: 1, equipChesses: [] };
  const uVul = { id: 135, chess: 106, name: '忍冬', av: 'char_4026_vulpis', golden: false, lv: 3, x: 4, y: 4, dn: 1, equipChesses: [] };
  const uTin1 = { id: 134, chess: 182, name: '锡人', av: 'char_4151_tinman', golden: false, lv: 2, equipChesses: [] };
  const uTin2 = { id: 250, chess: 182, name: '锡人', av: 'char_4151_tinman', golden: false, lv: 2, equipChesses: [] };
  const uTinG = { id: 272, chess: 183, name: '锡人', av: 'char_4151_tinman', golden: true, lv: 2, equipChesses: [] };
  const mkInvTable = (invActive, invCount, invStack, siraStack, swiftStack) => ({
    rows: [
      { identifier: siraId, active: true, count: 3, charCount: 3, tier: 1, stackCount: siraStack, maxCount: 3 },
      { identifier: swiftId, active: true, count: 2, charCount: 2, tier: 1, stackCount: swiftStack, maxCount: 2 },
      { identifier: invId, active: invActive, count: invCount, charCount: invCount, tier: invActive ? 1 : 0, stackCount: invStack, maxCount: 3 },
    ],
  });

  const attrInv = new CovenantAttributor(latest);
  const rosterBase = { board: [uSuz, uVul], bench: [uTin1, uTin2], itemChesses: new Map() };
  attrInv.onBondSync({
    source: '302',
    table: mkInvTable(true, 3, 58, 40, 20),
    round: 12,
    prevPhase: 'prep',
    nextPhase: 'prep',
    prevRoster: null,
    nextRoster: rosterBase,
  });
  // 预计叠层：投资人 <100 层 -> 铃兰触发忍冬(+6) × 2 = +12
  const pred2x = attrInv.previewPredictedLayers(rosterBase, new Map(mkInvTable(true, 3, 58, 40, 20).rows.map((r) => [r.identifier, r])));
  assert.equal(pred2x.prepStart.find((p) => p.bondId === 'siracusaShip')?.layers, 12, '投资人 2× 时预计铃兰休整开始应为 +12');
  const pred3x = attrInv.previewPredictedLayers(rosterBase, new Map(mkInvTable(true, 3, 100, 40, 20).rows.map((r) => [r.identifier, r])));
  assert.equal(pred3x.prepStart.find((p) => p.bondId === 'siracusaShip')?.layers, 18, '投资人达 100 层 3× 时预计铃兰休整开始应为 +18');

  // 锡人 3 合 1 升精锐时 charCount=3 跌破门槛，应按 1× 精确归因 +8（0 残差）
  const rosterMerged = { board: [uSuz, uVul], bench: [uTinG], itemChesses: new Map() };
  attrInv.onBondSync({
    source: '354',
    table: mkInvTable(true, 3, 66, 40, 20),
    round: 12,
    prevPhase: 'prep',
    nextPhase: 'prep',
    prevRoster: rosterBase,
    nextRoster: rosterMerged,
  });
  assert.equal(attrInv.snapshot().totalResidual, 0, '投资人干员 3 合 1 跌破门槛应 0 残差');

  // 达 100 层后通过 306（伊桑卖出赠卡）获得普通忍冬，应按 3× 精确归因 +18（0 残差）
  attrInv.onBondSync({
    source: '302',
    table: mkInvTable(true, 3, 106, 40, 20),
    round: 14,
    prevPhase: 'prep',
    nextPhase: 'prep',
    prevRoster: rosterMerged,
    nextRoster: rosterMerged,
  });
  const uVul2 = { id: 364, chess: 106, name: '忍冬', av: 'char_4026_vulpis', golden: false, lv: 3, equipChesses: [] };
  attrInv.onBondSync({
    source: '306',
    table: mkInvTable(true, 3, 106, 58, 38),
    round: 14,
    prevPhase: 'prep',
    nextPhase: 'prep',
    prevRoster: rosterMerged,
    nextRoster: { board: [uSuz, uVul], bench: [uTinG, uVul2], itemChesses: new Map() },
  });
  const snap3x = attrInv.snapshot();
  assert.equal(snap3x.bonds.find((b) => b.bondId === 'siracusaShip')?.sources.find((s) => s.name === '忍冬')?.stacks, 18);
  assert.equal(snap3x.bonds.find((b) => b.bondId === 'siracusaShip')?.residualStacks, 0);
}

// 重点断言 9：战后多弹性转化候选共享临时层数池（R10 乌啾 + 折桠★ 共享 8 层临时乌萨斯，公开样例 fixture-v3_1_1-single-full 必跑）
{
  const attrUrsus = byPubName.get('fixture-v3_1_1-single-full')
    || [...byPrivName.entries()].find(([n]) => n.includes('2026-12-20_19-53-35'))?.[1];
  assert(attrUrsus, '应找到 fixture-v3_1_1-single-full 录包');
  assert.equal(attrUrsus.totalResidual, 0, '怒潮凛冬乌萨斯局应严格 0 残差');
}

console.log(`PASS test-attribution: ${records.length} 局全部守恒，累计 ${totalTracked} 层（验证精确 ${totalVerified} 层 + Boss 战 ${totalBoss} 层，残差 ${totalResidual} 层）`);
