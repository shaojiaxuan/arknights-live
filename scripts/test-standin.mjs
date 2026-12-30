/**
 * 预备（补位）干员与按座位自选 DIY 解析回归与边界单测。先 npm run build。
 */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import {
  resolveSpRoot,
  versionToSpId,
  loadSimModules,
  createSpecBuilder,
} from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const {
  loadChessData,
  baseChessKey,
  resolveChessIdentity,
  chessName,
} = require(path.join(ROOT, 'dist/engine/chess.js'));
const { LiveEngine, detectSeat } = require(path.join(ROOT, 'dist/engine/engine.js'));
const { DamageTracker } = require(path.join(ROOT, 'dist/engine/combat.js'));
const { AssistTracker } = require(path.join(ROOT, 'dist/engine/assistance.js'));
const { CovenantAttributor } = require(path.join(ROOT, 'dist/engine/attribution.js'));
const { buildMatchReview } = require(path.join(ROOT, 'dist/engine/review.js'));
const { readRecord } = require(path.join(ROOT, 'dist/engine/record.js'));
const { resolveChessData } = require(path.join(ROOT, 'dist/engine/version.js'));
const {
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require(path.join(ROOT, 'scripts/record-helper.js'));

const chessRoot = loadChessData(ROOT);

function findChessNum(data, key) {
  for (const [id, k] of data.charIds.entries()) {
    if (k === key) return id;
  }
  throw new Error(`未找到棋子键：${key}`);
}

// 1. 纯函数 resolveChessIdentity & baseChessKey
{
  const mlyssA = findChessNum(chessRoot, 'chess_char_6_19_a');
  const mlyssB = findChessNum(chessRoot, 'chess_char_6_19_b');
  assert.equal(baseChessKey(chessRoot, mlyssA), 'chess_char_6_19_a');
  assert.equal(baseChessKey(chessRoot, mlyssB), 'chess_char_6_19_a');

  const siA = resolveChessIdentity(chessRoot, mlyssA, { charId: 'char_608_acpion', charType: 1 });
  assert.equal(siA.name, '郁金香');
  assert.equal(siA.av, 'char_608_acpion');
  assert.equal(siA.baseKey, 'chess_char_6_19_a');
  assert.equal(siA.standInFor, '缪尔赛思');

  const siB = resolveChessIdentity(chessRoot, mlyssB, { charId: 'char_608_acpion', charType: 1 });
  assert.equal(siB.name, '郁金香');
  assert.equal(siB.av, 'char_608_acpion');
  assert.equal(siB.baseKey, 'chess_char_6_19_a');
  assert.equal(siB.standInFor, '缪尔赛思');

  const eyjaA = findChessNum(chessRoot, 'chess_char_4_02_a');
  const siEyja = resolveChessIdentity(chessRoot, eyjaA, { charId: 'char_604_ccast', charType: 1 });
  assert.equal(siEyja.name, '预备干员-术师');
  assert.equal(siEyja.av, 'char_604_ccast');
  assert.equal(siEyja.standInFor, '艾雅法拉');

  const diy51 = findChessNum(chessRoot, 'chess_char_5_diy1_a');
  const diyRes = resolveChessIdentity(chessRoot, diy51, { charId: 'char_2027_wang', charType: 3 });
  assert.equal(diyRes.name, '望');
  assert.equal(diyRes.av, 'char_2027_wang');
  assert.equal(diyRes.standInFor, undefined);

  const normalRes = resolveChessIdentity(chessRoot, mlyssA, { charId: 'char_249_mlyss', charType: 0 });
  assert.equal(normalRes.name, '缪尔赛思');
  assert.equal(normalRes.av, 'char_249_mlyss');
  assert.equal(normalRes.standInFor, undefined);

  console.log('  [PASS] resolveChessIdentity: 替补(普通/精锐)、DIY、普通干员解析准确');
}

// 2. 合成边界：双同款预备干员（森蚺→Sharp + 斯卡蒂→Sharp）盟约/绝技去重、归因隔离与追踪器解析
{
  const eunecA = findChessNum(chessRoot, 'chess_char_4_08_a'); // 森蚺
  const eunecB = findChessNum(chessRoot, 'chess_char_4_08_b'); // 森蚺★
  const skadiB = findChessNum(chessRoot, 'chess_char_3_11_b'); // 斯卡蒂★
  const diy51 = findChessNum(chessRoot, 'chess_char_5_diy1_a');

  const seatLoadoutMap = new Map([
    [1, new Map([
      ['chess_char_4_08_a', { charId: 'char_609_acguad', charType: 1 }],
      ['chess_char_3_11_a', { charId: 'char_609_acguad', charType: 1 }],
      ['chess_char_5_diy1_a', { charId: 'char_1035_wisdel', charType: 3 }],
    ])],
    [2, new Map([
      ['chess_char_5_diy1_a', { charId: 'char_2027_wang', charType: 3 }],
    ])],
  ]);
  const seatResolver = (seat, chess) => {
    const bk = baseChessKey(chessRoot, chess);
    const ld = seat != null ? seatLoadoutMap.get(seat)?.get(bk) ?? null : null;
    return resolveChessIdentity(chessRoot, chess, ld);
  };

  // 2a. computeCovenants 去重验证（通过 LiveEngine 内部实例验证）
  const eng = new LiveEngine(chessRoot, 1, true);
  // 注入双 Sharp 精锐 + 同棋子普通形态：绝技应计 2（森蚺★ + 斯卡蒂★），同棋子（森蚺 + 森蚺★）只计 1
  const covs = eng.computeCovenants(
    [
      { c: eunecA, n: 'Sharp', star: '' },
      { c: eunecB, n: 'Sharp', star: 'b' },
      { c: skadiB, n: 'Sharp', star: 'b' },
    ],
    [],
    null,
  );
  const sunt = covs.find((c) => c.id === 'suntShip'); // 绝技（只数精锐）
  assert.ok(sunt, '应计算出绝技盟约');
  assert.equal(sunt.count, 2, '两张不同棋子的 Sharp★ 应计为 2 名精锐，不可按显示名合并');
  const sargon = covs.find((c) => c.id === 'sargonShip'); // 森蚺所属萨尔贡：普通+精锐只算 1
  assert.ok(sargon, '森蚺替补 Sharp 仍继承萨尔贡盟约');
  assert.equal(sargon.count, 1, '同一棋子的普通+精锐替补只计 1 人');

  // 2b. DamageTracker 按座位解析替补与不同座位的同一 DIY 槽位
  const dt = new DamageTracker(chessRoot, seatResolver);
  const dmgRow = dt.ensure(14, 1000, true);
  dt.apply(14, { seq: 1, sender: null, duration: 100, actions: [{ op: 20, params: [1, eunecB, 50000, 1, diy51, 30000, 2, diy51, 40000] }] }, true, 1000);
  const op1StandIn = dmgRow.operators.find((o) => o.seat === 1 && o.chess === eunecB);
  const op1Diy = dmgRow.operators.find((o) => o.seat === 1 && o.chess === diy51);
  const op2Diy = dmgRow.operators.find((o) => o.seat === 2 && o.chess === diy51);
  assert.equal(op1StandIn?.name, 'Sharp');
  assert.equal(op1StandIn?.avatar, 'char_609_acguad');
  assert.equal(op1StandIn?.standInFor, '森蚺');
  assert.equal(op1Diy?.name, '维什戴尔');
  assert.equal(op1Diy?.avatar, 'char_1035_wisdel');
  assert.equal(op2Diy?.name, '望');
  assert.equal(op2Diy?.avatar, 'char_2027_wang');

  // 2c. CovenantAttributor：双同款替补隔离 key 与 note
  const attr = new CovenantAttributor(chessRoot, (ch) => seatResolver(1, ch));
  const k1 = attr.charSourceKey({ chess: eunecA, name: 'Sharp', baseKey: 'chess_char_4_08_a', standInFor: '森蚺' });
  const k2 = attr.charSourceKey({ chess: skadiB, name: 'Sharp', baseKey: 'chess_char_3_11_a', standInFor: '斯卡蒂' });
  assert.notEqual(k1, k2, '两张不同棋子替补成同一 Sharp 时归因 key 必须隔离');
  assert.equal(attr.charSourceNote({ standInFor: '森蚺' }), '替补·森蚺');

  // 2d. AssistTracker 接受 resolver 构造无报错
  const at = new AssistTracker(chessRoot, seatResolver);
  assert.equal(at.current, null);

  // 2e. buildMatchReview 端到端验证：本机同时上场「森蚺→Sharp」+「斯卡蒂→Sharp」
  // 构造最小合法 s2c:300（含 1P 10 条编队池，前两条为森蚺/斯卡蒂替补 Sharp）+ s2c:306（R1 场上 2 人）
  const wStr = (s) => {
    const b = Buffer.from(s, 'utf8');
    const hdr = Buffer.alloc(2);
    hdr.writeUInt16BE(b.length, 0);
    return Buffer.concat([hdr, b]);
  };
  const makeEntry = (chessId, charId, charType) => Buffer.concat([
    wStr(chessId),
    wStr(charId),
    wStr(''),
    wStr(''),
    wStr(''),
    wStr(`${charId}#1`),
    Buffer.from([charType, 0, 2, 0, 0, 0]),
  ]);
  const poolEntries = [
    makeEntry('chess_char_4_08_a', 'char_609_acguad', 1), // 森蚺 → Sharp
    makeEntry('chess_char_3_11_a', 'char_609_acguad', 1), // 斯卡蒂 → Sharp
    makeEntry('chess_char_1_01_a', 'char_4207_branch', 0),
    makeEntry('chess_char_1_02_a', 'char_127_estell', 0),
    makeEntry('chess_char_1_03_a', 'char_143_ghost', 0),
    makeEntry('chess_char_1_04_a', 'char_496_wildmn', 0),
    makeEntry('chess_char_1_05_a', 'char_185_frncat', 0),
    makeEntry('chess_char_1_06_a', 'char_199_yak', 0),
    makeEntry('chess_char_1_07_a', 'char_367_swllow', 0),
    makeEntry('chess_char_1_08_a', 'char_469_indigo', 0),
  ];
  const poolHdr = Buffer.alloc(3);
  poolHdr[0] = 1; // seat 1
  poolHdr.writeUInt16BE(poolEntries.length, 1);
  const f300Buf = Buffer.concat([
    wStr('mode_multi_abyss'),
    wStr('act3autochess_m01'),
    wStr(''),
    wStr(''),
    Buffer.alloc(7),
    wStr('12345678'),
    poolHdr,
    ...poolEntries,
    wStr('band_survive'),
    wStr('Tester'),
    wStr('0001'),
  ]);
  // 构造 s2c:306（seat=1, round=1, 货架 1 个森蚺, 拥有表 2 人: 森蚺★ + 斯卡蒂★, 布局 2 人上场, 26 盟约表）
  const shopBuf = Buffer.alloc(1 + 5);
  shopBuf[0] = 1;
  shopBuf[1] = 0; // index
  shopBuf[2] = 4; // price
  shopBuf.writeUInt16BE(eunecA, 3);
  shopBuf[5] = 0;
  const charRow = (eid, ch) => {
    const b = Buffer.alloc(11);
    b.writeUInt32BE(eid, 0);
    b.writeUInt16BE(0, 4);
    b.writeUInt16BE(ch, 6);
    b.writeUInt16BE(0, 8);
    b[10] = 1;
    return b;
  };
  const unitRow = (eid, x, y, d) => {
    const b = Buffer.alloc(10);
    b.writeUInt32BE(eid, 0);
    b.writeInt16BE(x, 4);
    b.writeInt16BE(y, 6);
    b[8] = d;
    b[9] = 0;
    return b;
  };
  const bondIds = [...chessRoot.bonds.values()].map((b) => b.identifier);
  const bondBuf = Buffer.alloc(2 + 7 * bondIds.length);
  bondBuf.writeUInt16BE(bondIds.length, 0);
  bondIds.forEach((bid, i) => {
    bondBuf[2 + 7 * i + 5] = bid;
  });
  const hdr306 = Buffer.alloc(12);
  hdr306[0] = 1; // seat 1
  hdr306[2] = 30; // hp
  hdr306[3] = 1; // round 1
  hdr306[4] = 1; // term 1
  hdr306[5] = 5; // gold
  hdr306[6] = 5; // price
  const f306Buf = Buffer.concat([
    hdr306,
    shopBuf,
    Buffer.from([0]), // single byte between shop and roster
    Buffer.from([0, 2]), // 2 chars
    charRow(101, eunecB),
    charRow(102, skadiB),
    Buffer.from([0, 0]), // 0 items
    Buffer.from([0, 0]), // zero u16 before layout
    Buffer.from([0, 2]), // 2 units
    unitRow(101, 4, 4, 1),
    unitRow(102, 4, 5, 1),
    bondBuf,
  ]);
  const synthRec = {
    file: path.join(ROOT, 'records/_synthetic_standin.jsonl'),
    header: { gameVersion: chessRoot.version, seat: 1, createdAt: '2026-12-20T00:00:00Z' },
    frames: [
      { t: 1000, dir: 's2c', msg: 300, data: f300Buf },
      { t: 2000, dir: 's2c', msg: 306, data: f306Buf },
    ],
  };
  const rev = buildMatchReview(synthRec, chessRoot);
  assert.equal(rev.operators.length, 2, '复盘干员表应保留两张不同棋子替补成的两个 Sharp，不可合并');
  assert.ok(rev.operators.every((o) => o.name === 'Sharp' && o.av === 'char_609_acguad'));
  const standInSet = new Set(rev.operators.map((o) => o.standInFor));
  assert.deepEqual(standInSet, new Set(['森蚺', '斯卡蒂']));
  const revEunec = rev.operators.find((o) => o.standInFor === '森蚺');
  const revSkadi = rev.operators.find((o) => o.standInFor === '斯卡蒂');
  assert.ok(revEunec.traitNormal && revSkadi.traitNormal && revEunec.traitNormal !== revSkadi.traitNormal, '替补干员在复盘中应各自保留原棋子特质');
  // 商店里刷出的森蚺应显示为 Sharp (替补·森蚺)
  const shopCell = rev.rounds[0]?.preBattleState?.shop?.[0];
  assert.equal(shopCell?.n, 'Sharp');
  assert.equal(shopCell?.av, 'char_609_acguad');
  assert.equal(shopCell?.standInFor, '森蚺');
  // 盟约目录中森蚺与斯卡蒂应均标为 played & inFinal
  const sargonCat = rev.covenantCatalog.find((c) => c.id === 'sargonShip');
  const eunecMember = sargonCat?.members.find((m) => m.name === '森蚺');
  assert.equal(eunecMember?.played, true);
  assert.equal(eunecMember?.inFinal, true);

  console.log('  [PASS] 合成边界: 双 Sharp 盟约/绝技去重、归因 key 隔离、DamageTracker 多座位 DIY/替补解析、buildMatchReview 复盘隔离');
}

// 3. 推演构建器 sim-spec-builder 替补元信息与跨近远程站位验证
{
  const spRoot = resolveSpRoot();
  const mods = await loadSimModules(spRoot);
  const builder = createSpecBuilder(mods);
  const raw = mods.getVersionData(versionToSpId('V3_1_1'));
  const ds = new mods.DataSource(raw, null);
  const ctx = { spVersion: 'act3autochess@V3_1_1', raw, ds, gds: new Map() };

  // 自选基础证章代表未装模组，不能让整名干员从推演阵容消失。
  const pick = (currentEquip, chessId = 'chess_char_5_diy5_a') => builder.buildUnitLoadoutFields({
    chessId, loadout: { charType: 3, charId: 'char_4152_morphs', skillIndex: 2, currentEquip },
  }, raw, ds, true);
  for (const id of ['chess_char_5_diy5_a', 'chess_char_5_diy5_b']) {
    const bare = pick('uniequip_001_morphs', id);
    assert.deepEqual(bare?.fields.diy, { charId: 'char_4152_morphs', skillIndex: 2 });
    assert.deepEqual(bare.fields, pick('', id).fields);
    assert.equal(pick('uniequip_002_morphs', id).fields.diy.uniEquipId, 'uniequip_002_morphs');
    assert.equal(pick('uniequip_001_huang', id), null, '其他干员的证章仍应拒绝');
    assert.equal(pick('uniequip_999_morphs', id), null, '未知模组仍应拒绝');
  }

  // 跨近远程站位验证
  assert.equal(raw.chess.chess_char_4_15_a.position, 'MELEE'); // 白铁原本近战
  assert.equal(ds.getChess('chess_char_4_15_a', { standIn: true }).position, 'RANGED'); // 替补 Raidian 远程
  assert.equal(raw.chess.chess_char_6_19_a.position, 'RANGED'); // 缪尔赛思原本远程
  assert.equal(ds.getChess('chess_char_6_19_a', { standIn: true }).position, 'MELEE'); // 替补 郁金香 近战

  // 即使快照里刻意传入旧的原干员名，unitMetaByUid 也必须纠正为替补真名并与头像一致
  const fakeSnap = {
    gameVersion: 'V3_1_1',
    modeId: 'mode_multi_abyss',
    mapId: 'act3autochess_m01',
    round: 1,
    currentRound: 1,
    isFutureWave: false,
    phase: 'prep',
    seat: 2,
    isSelf: false,
    hasLoadouts: true,
    shopLevel: 1,
    funds: 5,
    looseItems: 0,
    board: [{
      uid: 999,
      chessId: 'chess_char_6_19_a',
      baseChessId: 'chess_char_6_19_a',
      charId: 'char_608_acpion',
      name: '缪尔赛思',
      x: 4,
      y: 4,
      dir: 1,
      items: [],
      loadout: {
        chessId: 'chess_char_6_19_a',
        charId: 'char_608_acpion',
        tmplId: '',
        cultivateEffectId: '',
        currentEquip: 'uniequip_002_acpion',
        skinId: 'char_608_acpion#1',
        charType: 1,
        potentialRank: 0,
        skillIndex: 2,
        bondList: [],
      },
    }],
    bench: [],
    summons: [],
    bonds: [],
    bandId: 'band_mess',
    commandEffectId: null,
    matchBands: ['band_mess'],
    teammateBands: [],
    bounties: [],
    extraEnemies: [],
    hasExtraEnemiesSync: false,
    pickedBuffChoices: [],
    cmdUses: [],
    roundStats: { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0 },
    waveActions: [{ id: 'enemy_1007_slime', count: 2, index: 0 }],
    actualBattle: null,
  };
  const builtSpec = builder.buildSpecFromSnapshot(fakeSnap, ctx);
  const meta = builtSpec.unitMetaByUid.get(999);
  assert.equal(meta?.name, '郁金香', 'unitMetaByUid.name 必须为预备干员名');
  assert.equal(meta?.charId, 'char_608_acpion', 'unitMetaByUid.charId 必须为预备干员头像');
  assert.equal(meta?.standInFor, '缪尔赛思');
  assert.equal(builtSpec.spec.players[0].units[0].standIn, true);

  const huang = {
    uid: 1000, chessId: 'chess_char_6_diy1_a', x: 4, y: 3, dir: 1, items: [],
    loadout: { charType: 3, charId: 'char_017_huang', skillIndex: 1, currentEquip: 'uniequip_001_huang' },
  };
  const { spec } = builder.buildSpecFromSnapshot({
    ...fakeSnap, board: [huang], bench: [{ ...huang, uid: 1001, slot: 0 }],
  }, ctx);
  for (const unit of [spec.players[0].units[0], spec.players[0].bench?.[0]]) {
    assert.deepEqual(unit?.diy, { charId: 'char_017_huang', skillIndex: 1 });
  }
  console.log('  [PASS] 自选基础证章保留棋盘和备战区干员，正式及非法模组仍按原规则处理');
  console.log('  [PASS] sim-spec-builder: unitMetaByUid 替补名/头像对齐 & 跨近远程站位验证');
}

// 4. 实录回归 1：2026-12-12 2P 备战区 缪尔赛思 → 郁金香（存在私有录包时运行）
const dec12Path = tryResolvePrivateRecord('2026-12-12_21-43-24');
if (dec12Path) {
  const rec = readRecord(dec12Path);
  const activeChess = resolveChessData(chessRoot, rec);
  const mySeat = detectSeat(rec.frames) ?? rec.header.seat;
  const eng = new LiveEngine(activeChess, mySeat, true);
  let checkedBench = false;
  let checkedSimSnap = false;
  for (const f of rec.frames) {
    eng.push(f);
    const st = eng.current;
    if (st.round === 13 && st.phase === 'battle') {
      const p2 = st.players.find((p) => p.seat === 2);
      const tulip = p2?.bench.find((u) => u.id === 1259);
      if (tulip) {
        assert.equal(tulip.n, '郁金香');
        assert.equal(tulip.av, 'char_608_acpion');
        assert.equal(tulip.standInFor, '缪尔赛思');
        checkedBench = true;
      }
      const snap = eng.buildSimSnapshot({ seat: 2, targetRound: 13 });
      const snapUnit = snap?.bench.find((u) => u.uid === 1259);
      if (snapUnit) {
        assert.equal(snapUnit.name, '郁金香');
        assert.equal(snapUnit.charId, 'char_608_acpion');
        assert.equal(snapUnit.standInFor, '缪尔赛思');
        assert.equal(snapUnit.loadout?.charType, 1);
        checkedSimSnap = true;
      }
    }
  }
  assert.ok(checkedBench, '2026-12-12 实录应校验到 2P R13 备战区郁金香');
  assert.ok(checkedSimSnap, '2026-12-12 实录 SimSnapshot 应校验到 2P R13 备战区郁金香');
  console.log('  [PASS] 实录回归 2026-12-12: 2P R13 备战区 ViewState & SimSnapshot 均显示 郁金香 (替补·缪尔赛思)');
} else {
  skipPrivate('2026-12-12 2P 备战区 缪尔赛思 → 郁金香实录回归');
}

// 5. 实录回归 2：多人同槽位 DIY 冲突按座位精确解析（公开样例 fixture-v3_1-multi-early-stop 必跑）
const nov24Path = tryResolvePrivateRecord('2026-11-24_15-56-16') || resolveFixtureRecord('fixture-v3_1-multi-early-stop.jsonl');
{
  const rec = readRecord(nov24Path);
  const activeChess = resolveChessData(chessRoot, rec);
  const mySeat = detectSeat(rec.frames) ?? rec.header.seat;
  const eng = new LiveEngine(activeChess, mySeat, true);
  const f300 = rec.frames.find((f) => f.dir === 's2c' && f.msg === 300);
  eng.push(f300);
  const diy51 = findChessNum(activeChess, 'chess_char_5_diy1_a');
  const diy53 = findChessNum(activeChess, 'chess_char_5_diy3_a');
  const r1 = eng.resolveUnit(1, diy53);
  const r2a = eng.resolveUnit(2, diy53);
  const r2b = eng.resolveUnit(2, diy51);
  const r4 = eng.resolveUnit(4, diy51);
  assert.equal(r1.name, '维什戴尔');
  assert.equal(r1.av, 'char_1035_wisdel');
  assert.equal(r2a.name, '赤刃明霄陈');
  assert.equal(r2a.av, 'char_1050_chen3');
  assert.equal(r2b.name, '望');
  assert.equal(r2b.av, 'char_2027_wang');
  assert.equal(r4.name, '赤刃明霄陈');
  assert.equal(r4.av, 'char_1050_chen3');
  // 确认原全局 diySlotChar 兜底也被本机（4P）补齐，不退化为「自选1」
  assert.equal(chessName(activeChess, diy51), '赤刃明霄陈');
  console.log('  [PASS] 实录回归 DIY 冲突: 多人同槽位 DIY 按座位分别解析为 维什戴尔 / 赤刃明霄陈 / 望');
}

console.log('PASS test-standin: all stand-in & per-seat DIY checks passed');
