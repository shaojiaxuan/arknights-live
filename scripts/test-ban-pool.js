/**
 * 赛前 Ban 位识别全链路回归测试：
 * 1. 房间服 s2c:802（多人 1 组 / 单人 2 组）与战斗服 s2c:300 的 Ban 位解析与 100% 零误差校验
 * 2. 全部本地真实 .jsonl 录包的剩余可用干员准确性与 1→6 阶升序排序校验
 * 3. computeRoundMarks 新阶段「赛前」（有 s2c:802 时首段为 0:prematch，历史无 802 录包保持原样）
 * 4. LiveSession 双轨监听集成测试：
 *    - 抓包端口包含 6000-6009,6100-6109
 *    - 大厅常驻 6001（state=4）绝不误触发 prematch 或开局
 *    - 房间 6001（state=5）实时发出 prematch 事件、自动去重、不污染战斗生命周期
 *    - 进入 6101 战斗后自动将赛前 s2c:802 帧前置写入 .jsonl 录包头部，回放自带「赛前」阶段
 *    - 仅赛前未进局（秒退/取消匹配）不落盘空对局且房间断开后正常清理状态
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { createRequire } = require('node:module');

const root = path.resolve(__dirname, '..');
const { loadChessData } = require('../dist/engine/chess');
const { buildBanOptionView, isRecruitTargetWhitelisted, LiveEngine, computeRoundMarks, detectSeat } = require('../dist/engine/engine');
const { parseRoomBanPool, parseChessBanPool, parseChessLoadouts } = require('../dist/engine/parsers');
const { readRecord } = require('../dist/engine/record');
const { readPcapng } = require('../dist/engine/pcapng');
const { framesFromPackets, extractPrematchBanFrames } = require('../dist/engine/convert');
const {
  hasMaintainerArchive,
  listAllTestRecords,
  tryResolvePrivateRecord,
} = require('./record-helper');

const data = loadChessData(root);
for (const version of ['V3_1', 'V3_1_1']) {
  const pool = loadChessData(root, version);
  assert(!pool.regularChars.some(c => ['char_616_pithst', 'char_618_acrbot'].includes(c.av)
    || /盟约·辅助干员|暴躁铁皮/.test(c.name)));
}
function assertPhoneOrder(phoneCombos, ctx) {
  assert(
    phoneCombos.every(c => c.targetTier > 1 && c.carrierTier <= c.targetTier
      && c.isSelf === (c.carrier === c.target)
      && c.minShop >= Math.max(2, c.isSelf ? c.carrierTier : c.carrierTier - 1)
      && isRecruitTargetWhitelisted(c.target, c.targetTier)),
    `${ctx}: 电话机必出禁止出现高本→低本、1阶目标或非白名单目标`,
  );
  for (let i = 1; i < phoneCombos.length; i++) {
    const prev = phoneCombos[i - 1];
    const cur = phoneCombos[i];
    const prevUp = prev.carrierTier < prev.targetTier ? 0 : 1;
    const curUp = cur.carrierTier < cur.targetTier ? 0 : 1;
    const ok = prev.minShop < cur.minShop
      || (prev.minShop === cur.minShop && (
        prev.maxShop < cur.maxShop
        || (prev.maxShop === cur.maxShop && (
          prevUp < curUp || (prevUp === curUp && prev.targetTier >= cur.targetTier)
        ))
      ));
    assert(
      ok,
      `${ctx}: 电话机必出应按升本顺序(minShop 升序)排列，同本内低打高/高阶目标优先，实际 ${prev.minShop}本 ${prev.carrier}(${prev.carrierTier})→${prev.target}(${prev.targetTier}) 在 ${cur.minShop}本 ${cur.carrier}(${cur.carrierTier})→${cur.target}(${cur.targetTier}) 之前`,
    );
  }
}
function assertPagerOrder(pagerCombos, ctx) {
  assert(
    pagerCombos.every(c => c.targetTier >= 3 && c.carrierTier <= c.targetTier && c.minShop >= Math.max(3, c.carrierTier)
      && c.isSelf === (c.carrier === c.target) && isRecruitTargetWhitelisted(c.target, c.targetTier)),
    `${ctx}: 寻呼必出禁止出现高本→低本、低于3阶目标或非白名单目标`,
  );
  for (let i = 1; i < pagerCombos.length; i++) {
    const prev = pagerCombos[i - 1];
    const cur = pagerCombos[i];
    const prevKind = prev.isSelf ? 2 : prev.carrierTier < prev.targetTier ? 0 : 1;
    const curKind = cur.isSelf ? 2 : cur.carrierTier < cur.targetTier ? 0 : 1;
    const ok = prev.minShop < cur.minShop
      || (prev.minShop === cur.minShop && (
        prev.maxShop < cur.maxShop
        || (prev.maxShop === cur.maxShop && (
          prev.targetTier > cur.targetTier || (prev.targetTier === cur.targetTier && prevKind <= curKind)
        ))
      ));
    assert(
      ok,
      `${ctx}: 寻呼必出应按升本顺序(minShop 升序)排列，同本内优先高阶目标与低找高/同找他/自印，实际 ${prev.minShop}本 ${prev.carrier}(${prev.carrierTier})→${prev.target}(${prev.targetTier}) 在 ${cur.minShop}本 ${cur.carrier}(${cur.carrierTier})→${cur.target}(${cur.targetTier}) 之前`,
    );
  }
}
function phoneShops(bannedBonds, carrier, target) {
  const { phoneCombos, pagerCombos } = buildBanOptionView({ index: 0, bannedBonds, bannedMap: new Map() }, data);
  assertPhoneOrder(phoneCombos, `banned=${bannedBonds.join(',')}`);
  assertPagerOrder(pagerCombos, `banned=${bannedBonds.join(',')}`);
  return phoneCombos.find(c => c.carrier === carrier && c.target === target)?.shops;
}
function pagerShops(bannedBonds, carrier, target) {
  const { pagerCombos } = buildBanOptionView({ index: 0, bannedBonds, bannedMap: new Map() }, data);
  assertPagerOrder(pagerCombos, `banned=${bannedBonds.join(',')}`);
  return pagerCombos.find(c => c.carrier === carrier && c.target === target)?.shops;
}
assert.equal(phoneShops(['kazimierzShip'], '锏', '薇薇安娜'), undefined, '高本→低本（6阶锏→5阶薇薇安娜）不应展示');
assert.equal(phoneShops(['kazimierzShip'], '锏', '锏'), undefined, '卡西米尔池还有5阶薇薇安娜时，电话机优先出他人不出锏');
assert.deepEqual(pagerShops(['kazimierzShip'], '锏', '锏'), [6], '卡西米尔2人池（薇薇安娜+锏）时寻呼可自印锏');
assert.deepEqual(phoneShops(['kazimierzShip', 'lethaniaShip'], '锏', '锏'), [6], '卡西米尔独苗1人池时电话机回退自印锏');
assert.equal(pagerShops(['kazimierzShip', 'lethaniaShip'], '锏', '锏'), undefined, '1人池自印已由电话机覆盖，寻呼不重复');
assert.deepEqual(phoneShops(['yanShip'], '烛煌', '烛煌'), [6], '炎独苗1人池时电话机回退自印烛煌');
assert.equal(pagerShops(['yanShip'], '烛煌', '烛煌'), undefined, '1人池独苗烛煌由电话机覆盖，寻呼不重复');
assert.equal(phoneShops(['yanShip'], '魔王', '魔王'), undefined, '无Ban恒定1人池（调和魔王）不应进入电话机自印');
assert.deepEqual(phoneShops(['victoriaShip', 'kazimierzShip'], '渡桥', '空弦'), [3]);
assert.deepEqual(phoneShops(['yanShip'], '野鬃', '砾'), [2], '白名单2阶砾应保留电话机必出');
assert.equal(phoneShops(['yanShip'], '杰克', '铸铁'), undefined, '非白名单2阶铸铁不应展示');
assert.equal(phoneShops(['yanShip'], '锡人', '山'), undefined, '非白名单4阶山不应展示');
assert.deepEqual(phoneShops(['lethaniaShip', 'sargonShip'], '复奏', '薇薇安娜'), [5]);
assert.deepEqual(pagerShops(['lethaniaShip', 'sargonShip'], '复奏', '薇薇安娜'), [6], '6本扩池至3人后转为寻呼必出，且不与5本电话机重复');
assert.deepEqual(pagerShops(['lethaniaShip', 'sargonShip'], '复奏', '锏'), [6]);
assert.deepEqual(pagerShops(['lethaniaShip', 'sargonShip'], '薇薇安娜', '锏'), [6]);
assert.deepEqual(pagerShops(['lethaniaShip', 'sargonShip'], '薇薇安娜', '薇薇安娜'), [5, 6]);
assert.deepEqual(phoneShops(['lethaniaShip', 'sargonShip', 'siracusaShip'], '薇薇安娜', '薇薇安娜'), [5], '莱塔尼亚5本独苗时电话机5本自印薇薇安娜');
assert.deepEqual(phoneShops(['lethaniaShip', 'sargonShip', 'siracusaShip'], '薇薇安娜', '锏'), [6], '6本锏进池后电话机转为必出锏');
assert.deepEqual(pagerShops(['lethaniaShip', 'sargonShip', 'siracusaShip'], '薇薇安娜', '薇薇安娜'), [6], '6本2人池时寻呼接管自印薇薇安娜');
assert.deepEqual(pagerShops(['victoriaShip', 'kazimierzShip'], '渡桥', '空弦'), [4], '4本远见3人池应保留白名单空弦寻呼必出');
assert.equal(pagerShops(['victoriaShip', 'kazimierzShip'], '渡桥', '寒檀'), undefined, '非白名单4阶寒檀不应展示');
assert.equal(pagerShops(['yanShip', 'kjeragShip'], '锡人', '可露希尔'), undefined, '排除的5阶可露希尔不应展示');
assert.equal(pagerShops(['yanShip'], '魔王', '魔王'), undefined, '无Ban恒定池（调和魔王）不应进入动态寻呼必出');

const regularIdentSet = new Set(data.regularChars.map((c) => c.identifier));
assert(regularIdentSet.size >= 100, `regularChars 应至少含 100 名常规干员，实际 ${regularIdentSet.size}`);

function assertAscendingTiers(bonds, ctx) {
  for (const b of bonds) {
    assert(b.total >= b.survivors.length, `${ctx} ${b.id}: total(${b.total}) < survivors(${b.survivors.length})`);
    for (let i = 1; i < b.survivors.length; i++) {
      assert(
        b.survivors[i - 1].tier <= b.survivors[i].tier,
        `${ctx} ${b.id}: 剩余干员必须按 1→6 阶升序排列，实际 ${b.survivors.map((s) => `${s.tier}${s.name}`).join(',')}`,
      );
    }
  }
}

function compareBanSets(a, b, ctx) {
  assert.deepEqual(
    [...a.bannedBonds].sort(),
    [...b.bannedBonds].sort(),
    `${ctx}: bannedBonds 集合不一致`,
  );
  for (const bondId of a.bannedBonds) {
    // 排除各玩家自选 DIY 槽位（如 chess_char_5_diy2_a，因人而异），校验全部常规干员 100% 零误差
    const la = [...(a.bannedMap.get(bondId) ?? [])].filter((id) => regularIdentSet.has(id)).sort((x, y) => x - y);
    const lb = [...(b.bannedMap.get(bondId) ?? [])].filter((id) => regularIdentSet.has(id)).sort((x, y) => x - y);
    assert.deepEqual(la, lb, `${ctx} ${bondId}: 常规干员 bannedMap 列表不一致`);
  }
}

// 1) 真实历史双端口 pcapng 验证（多人 + 单人）
const mpPcap = process.env.AK_TEST_MP_PCAP || '';
if (mpPcap && fs.existsSync(mpPcap)) {
  const pkts = readPcapng(fs.readFileSync(mpPcap));
  const prematchFrames = extractPrematchBanFrames(pkts);
  assert(prematchFrames.length >= 1, '多人实机 pcap 应提取出赛前 s2c:802 Ban 帧');

  const parsedRoom = parseRoomBanPool(prematchFrames[0].data);
  assert(parsedRoom && parsedRoom.state >= 5 && parsedRoom.sets.length === 1, '多人模式应为 1 组 Ban 位');
  assert.equal(parsedRoom.sets[0].bannedBonds.length, 10, '多人模式应禁用 10 个盟约');

  const battleConv = framesFromPackets(pkts);
  const f300 = battleConv.frames.find((f) => f.dir === 's2c' && f.msg === 300);
  assert(f300, '多人实机 pcap 应含战斗服 s2c:300');
  const parsedBattle = parseChessBanPool(f300.data);
  assert(parsedBattle, '多人实机 s2c:300 应成功解析 Ban 位');
  compareBanSets(parsedRoom.sets[0], parsedBattle, '多人 802 vs 300');

  // 合并赛前 + 战斗帧喂给 LiveEngine + computeRoundMarks
  const combined = [...prematchFrames, ...battleConv.frames];
  const marks = computeRoundMarks(combined, data);
  assert.equal(marks[0]?.kind, 'prematch', '合并帧时间轴首段应为 prematch');
  assert.equal(marks[0]?.label, '赛前');
  assert.equal(marks[0]?.id, '0:prematch');
  assert(marks.length >= 2 && marks[1].round === 1, '赛前段之后应为 R1');

  const eng = new LiveEngine(loadChessData(root), detectSeat(battleConv.frames), true);
  let prematchStepCount = 0;
  let prematchBondsSnap = null;
  for (const f of prematchFrames) {
    const steps = eng.push(f);
    prematchStepCount += steps.filter((s) => s.label === '赛前 Ban 位').length;
    assert.equal(eng.current.phase, 'prematch');
    assert.equal(eng.current.round, 0);
    assert.equal(eng.current.banPool?.source, 'prematch');
    assert.equal(eng.current.banPool?.bonds.length, 10);
    assertAscendingTiers(eng.current.banPool.bonds, '多人赛前');
    prematchBondsSnap = eng.current.banPool.bonds;
  }
  assert.equal(prematchStepCount, 1, '重复 802 心跳不应重复产出「赛前 Ban 位」步骤');

  eng.push(f300);
  assert.equal(eng.current.banPool?.source, 'battle');
  assert.deepEqual(
    eng.current.banPool.bonds.map((b) => [b.id, b.survivors.map((s) => s.name)]),
    prematchBondsSnap.map((b) => [b.id, b.survivors.map((s) => s.name)]),
    '进入战斗后 s2c:300 剩余干员应与赛前 s2c:802 100% 一致',
  );
  console.log('PASS multiplayer real pcap: 802 vs 300 100% zero-diff + prematch timeline mark + 1->6 ascending');
} else {
  console.log('SKIP multiplayer real pcap (external archive not present)');
}

const spPcap = process.env.AK_TEST_SP_PCAP || '';
if (spPcap && fs.existsSync(spPcap)) {
  const pkts = readPcapng(fs.readFileSync(spPcap));
  const prematchFrames = extractPrematchBanFrames(pkts);
  assert(prematchFrames.length >= 1, '单人实机 pcap 应提取出赛前 s2c:802 Ban 帧');

  const parsedRoom = parseRoomBanPool(prematchFrames[0].data);
  assert(parsedRoom && parsedRoom.sets.length === 2, `单人模式应含左/右 2 组 Ban 位，实际 ${parsedRoom?.sets.length}`);

  const eng = new LiveEngine(loadChessData(root), 1, true);
  eng.push(prematchFrames[0]);
  assert.equal(eng.current.banPool?.options.length, 2);
  assert.deepEqual(eng.current.banPool.options.map((o) => o.label), ['左组', '右组']);
  for (const opt of eng.current.banPool.options) {
    assert.equal(opt.bonds.length, 10);
    assertAscendingTiers(opt.bonds, `单人${opt.label}`);
  }

  const battleConv = framesFromPackets(pkts);
  const f300 = battleConv.frames.find((f) => f.dir === 's2c' && f.msg === 300);
  assert(f300, '单人实机 pcap 应含战斗服 s2c:300');
  const parsedBattle = parseChessBanPool(f300.data);
  assert(parsedBattle);
  compareBanSets(parsedRoom.sets[0], parsedBattle, '单人 802 左组 vs 300');
  console.log('PASS single-player real pcap: 2 ban groups (左组/右组) + option 0 matches s2c:300 100%');
} else {
  console.log('SKIP single-player real pcap (external archive not present)');
}

// 2) 全量可用 .jsonl 录包：s2c:300 Ban 位识别、802 vs 300 交叉校验、无 802 不生赛前段、剩余干员严格 1→6 阶并与牌库吻合
{
  const hasArchive = hasMaintainerArchive();
  const recs = listAllTestRecords();
  let pubChecked300 = 0;
  let privChecked300 = 0;
  let pubChecked802 = 0;
  let privChecked802 = 0;
  let verifiedLoadoutPool = 0;
  for (const meta of recs) {
    const rec = readRecord(meta.file);
    const f802 = rec.frames.find((f) => f.dir === 's2c' && f.msg === 802);
    const has802 = Boolean(f802);
    const marks = computeRoundMarks(rec.frames, data);
    if (!has802) {
      assert(!marks.some((m) => m.kind === 'prematch'), `${meta.name}: 无 802 历史录包不应出现 prematch 阶段`);
    }
    const f300 = rec.frames.find((f) => f.dir === 's2c' && f.msg === 300);
    if (!f300) continue;
    if (meta.tier === 'public') pubChecked300++;
    else privChecked300++;

    if (f802) {
      const roomBan = parseRoomBanPool(f802.data);
      const battleBan = parseChessBanPool(f300.data);
      assert(roomBan && roomBan.sets.length >= 1 && battleBan, `${meta.name}: 应同时解析出 802 与 300 Ban 位`);
      const matched = roomBan.sets.some((set) => {
        const a = [...set.bannedBonds].sort().join(',');
        const b = [...battleBan.bannedBonds].sort().join(',');
        if (a !== b) return false;
        compareBanSets(set, battleBan, `${meta.name} 802 vs 300`);
        return true;
      });
      assert(matched, `${meta.name}: s2c:802 候选中应有与 s2c:300 100% 吻合的 Ban 组`);
      if (meta.tier === 'public') pubChecked802++;
      else privChecked802++;
    }

    const eng = new LiveEngine(loadChessData(root), rec.header.seat, true);
    eng.push(f300);
    const pool = eng.current.banPool;
    assert(pool && pool.source === 'battle' && pool.bonds.length >= 6, `${meta.name}: 应从 s2c:300 识别本局 Ban 位`);
    assertAscendingTiers(pool.bonds, meta.name);

    // 若为 V3_1_1 且含 loadouts，抽核：每个声称剩余的常规干员都在实际 s2c:300 编队池内出现，且被禁编号不在剩余列表
    // 注意：某座位未持有原干员时，s2c:300 中 charId 为替补干员（charType=1），但 chessId 仍为原棋子键，故按 chessId 校验
    if (eng.current.gameVersion === 'V3_1_1') {
      const loadouts = parseChessLoadouts(f300.data);
      if (loadouts.length > 0) {
        const poolChessKeys = new Set(loadouts[0].entries.map((e) => e.chessId));
        const alive = data.regularChars.filter((c) => poolChessKeys.has(c.chessKey));
        const aliveAvs = new Set(alive.map((c) => c.av));
        assertPhoneOrder(pool.phoneCombos, meta.name);
        for (const combo of pool.phoneCombos) {
          assert(aliveAvs.has(combo.carrierAv) && aliveAvs.has(combo.targetAv));
          const minReachable = Math.max(2, combo.isSelf ? combo.carrierTier : combo.carrierTier - 1);
          const shops = [2, 3, 4, 5, 6].filter(level => {
            if (level < minReachable) return false;
            const others = alive.filter(c => c.tier <= level && c.name !== combo.carrier
              && c.bonds.includes(combo.firstBondId));
            if (combo.isSelf) {
              const fullCount = data.regularChars.filter(c => c.tier <= level && c.bonds.includes(combo.firstBondId)).length;
              return others.length === 0 && combo.carrierTier <= level && fullCount > 1;
            }
            return others.length === 1 && others[0].name === combo.target;
          });
          assert.deepEqual(combo.shops, shops, `${combo.carrier} → ${combo.target}`);
        }
        assertPagerOrder(pool.pagerCombos, meta.name);
        for (const combo of pool.pagerCombos) {
          assert(aliveAvs.has(combo.carrierAv) && aliveAvs.has(combo.targetAv));
          const shops = [3, 4, 5, 6].filter(level => {
            if (level < combo.carrierTier) return false;
            const fullCount = data.regularChars.filter(c => c.tier <= level && c.bonds.includes(combo.firstBondId)).length;
            if (fullCount <= 3) return false;
            const choices = alive.filter(c => c.tier <= level && c.bonds.includes(combo.firstBondId));
            if (!choices.some(c => c.name === combo.target)) return false;
            return combo.isSelf ? (choices.length >= 2 && choices.length <= 3) : choices.length === 3;
          });
          assert.deepEqual(combo.shops, shops, `pager ${combo.carrier} → ${combo.target}`);
        }
        const parsed300 = parseChessBanPool(f300.data);
        const byAv = new Map(data.regularChars.map((c) => [c.av, c]));
        for (const b of pool.bonds) {
          const bannedIdents = new Set(parsed300.bannedMap.get(b.id) ?? []);
          for (const s of b.survivors) {
            const reg = s.av ? byAv.get(s.av) : undefined;
            assert(reg && poolChessKeys.has(reg.chessKey), `${meta.name} ${b.id}: 剩余干员 ${s.name}(${s.av}) 未出现在 300 牌库中`);
            assert(!bannedIdents.has(reg.identifier), `${meta.name} ${b.id}: 剩余干员 ${s.name}(${reg?.identifier}) 与 bannedMap 冲突`);
          }
        }
        verifiedLoadoutPool++;
      }
    }
  }
  assert(pubChecked300 >= 5, `公开样例预期至少校验 5 份含 300 包录包，实际 ${pubChecked300}`);
  assert(pubChecked802 >= 3, `公开样例预期至少校验 3 份含 802+300 交叉验证录包，实际 ${pubChecked802}`);
  if (hasArchive) {
    assert(privChecked300 >= 10, `维护者私有归档预期至少校验 10 份含 300 包录包，实际 ${privChecked300}`);
  }
  console.log(`PASS historical records: public=${pubChecked300}(802=${pubChecked802}), private=${privChecked300}(802=${privChecked802}), ${verifiedLoadoutPool} cross-verified against 300 chess pool`);
}

// 3) 构造合成双轨 pcapng，端到端测试 LiveSession：6000-6009 + 6100-6109 隔离、赛前推送、前置保存与取消清理
function writeStr(str) {
  const b = Buffer.from(str, 'utf8');
  const len = Buffer.alloc(2);
  len.writeUInt16BE(b.length, 0);
  return Buffer.concat([len, b]);
}
function makeWireFrame(msg, body) {
  const out = Buffer.alloc(8 + body.length);
  out.writeUInt32BE(body.length, 0);
  out.writeUInt32BE(msg, 4);
  body.copy(out, 8);
  return out;
}
function buildSyntheticRoom802(state, sets) {
  const head = Buffer.alloc(11);
  head[8] = state;
  const parts = [head, writeStr('mode_multi_abyss')];
  if (sets.length > 0) {
    const sc = Buffer.alloc(2);
    sc.writeUInt16BE(sets.length, 0);
    parts.push(sc);
    for (let idx = 0; idx < sets.length; idx++) {
      const entries = Object.entries(sets[idx]);
      parts.push(Buffer.from([idx]));
      const bc = Buffer.alloc(2);
      bc.writeUInt16BE(entries.length, 0);
      parts.push(bc);
      for (const [bondId, idents] of entries) {
        parts.push(writeStr(bondId));
        const nc = Buffer.alloc(2);
        nc.writeUInt16BE(idents.length, 0);
        parts.push(nc);
        for (const id of idents) {
          const idBuf = Buffer.alloc(2);
          idBuf.writeUInt16BE(id, 0);
          parts.push(idBuf);
        }
      }
    }
  }
  return Buffer.concat(parts);
}
function buildSynthetic300(banObj) {
  const entries = Object.entries(banObj);
  const parts = [
    writeStr('mode_multi_abyss'),
    writeStr('act3autochess_m01'),
    writeStr('boss_01'),
    writeStr(''),
    Buffer.alloc(5),
  ];
  const cnt = Buffer.alloc(2);
  cnt.writeUInt16BE(entries.length, 0);
  parts.push(cnt);
  for (const [bondId] of entries) parts.push(writeStr(bondId));
  parts.push(Buffer.from([0, 0, 0, 0])); // padding
  parts.push(cnt);
  for (const [bondId, idents] of entries) {
    parts.push(writeStr(bondId));
    const nc = Buffer.alloc(2);
    nc.writeUInt16BE(idents.length, 0);
    parts.push(nc);
    for (const id of idents) {
      const idBuf = Buffer.alloc(2);
      idBuf.writeUInt16BE(id, 0);
      parts.push(idBuf);
    }
  }
  return Buffer.concat(parts);
}
function block(type, body) {
  const pad = (4 - (body.length % 4)) % 4;
  const total = 12 + body.length + pad;
  const buf = Buffer.alloc(total);
  buf.writeUInt32LE(type, 0);
  buf.writeUInt32LE(total, 4);
  body.copy(buf, 8);
  buf.writeUInt32LE(total, total - 4);
  return buf;
}
function ipv4Tcp(srcIp, sport, dstIp, dport, seq, flags, payload) {
  const ip = Buffer.alloc(20 + 20 + payload.length);
  ip[0] = 0x45;
  ip.writeUInt16BE(ip.length, 2);
  ip[9] = 6;
  srcIp.split('.').forEach((n, i) => { ip[12 + i] = Number(n); });
  dstIp.split('.').forEach((n, i) => { ip[16 + i] = Number(n); });
  ip.writeUInt16BE(sport, 20);
  ip.writeUInt16BE(dport, 22);
  ip.writeUInt32BE(seq >>> 0, 24);
  ip[32] = 0x50;
  ip[33] = flags;
  payload.copy(ip, 40);
  const eth = Buffer.alloc(14 + ip.length);
  eth.writeUInt16BE(0x0800, 12);
  ip.copy(eth, 14);
  return eth;
}
function epb(tsUs, frame) {
  const body = Buffer.alloc(20 + frame.length);
  body.writeUInt32LE(0, 0);
  body.writeUInt32LE(Math.floor(tsUs / 0x100000000), 4);
  body.writeUInt32LE(tsUs >>> 0, 8);
  body.writeUInt32LE(frame.length, 12);
  body.writeUInt32LE(frame.length, 16);
  frame.copy(body, 20);
  return block(0x00000006, body);
}
function loadMocked(relative, mocks) {
  const file = path.join(root, relative);
  const local = createRequire(file);
  const mod = { exports: {} };
  const wrapper = vm.runInNewContext('(function(require,module,exports,__dirname){' + fs.readFileSync(file, 'utf8') + '\n})', {
    console, Buffer, process, setTimeout, clearTimeout, setInterval, clearInterval,
  });
  wrapper((name) => (Object.hasOwn(mocks, name) ? mocks[name] : local(name)), mod, mod.exports, path.dirname(file));
  return mod.exports;
}

(async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'arknights-ban-live-'));
  let pcapPath = '';
  let capturedPortsSpec = null;
  const { LiveSession } = loadMocked('dist/live/session.js', {
    './capture': {
      findDumpcap: () => 'mock-dumpcap.exe',
      npcapPresent: () => true,
      listInterfaces: async () => [{ index: 1, name: '\\Device\\NPF_{MOCK}', desc: 'Ethernet', ip: '192.168.1.3', virtual: false, recommended: true }],
      LiveCapture: class {
        constructor(opts) {
          this.opts = opts;
          capturedPortsSpec = opts.ports;
          pcapPath = path.join(opts.dir, 'battle.pcapng');
        }
        get pcapFile() { return pcapPath; }
        get hotkeyFile() { return path.join(this.opts.dir, 'hotkeys.jsonl'); }
        setEscapeCapture() {}
        start() {}
        async waitRunning() { return { status: 'running', pcap: pcapPath, detail: '' }; }
        async stop() { return { status: 'stopped', pcap: pcapPath, detail: '' }; }
      },
    },
    './windows': {
      WindowGrabber: {
        open: async () => ({ alive: true, method: 'mock', isAlive: () => true, grab: async () => Buffer.alloc(0), close() {} }),
      },
      findWindows: async () => [],
    },
    './video': {
      findFfmpeg: () => null,
      VideoRecorder: class {
        get encoder() { return 'mjpeg-avi'; }
        async start() {}
        stats() { return { frames: 0, dropped: 0, errors: 0, bytes: 0, ms: 0, encoder: 'mjpeg-avi' }; }
        async stop() { return this.stats(); }
      },
    },
  });

  const session = new LiveSession('unused.ps1');
  const prematchEvents = [];
  let prematchClears = 0;
  const matchStarts = [];
  const savedFiles = [];
  session.on('prematch', (ev) => prematchEvents.push(ev));
  session.on('prematch-clear', () => { prematchClears++; });
  session.on('match-start', (ev) => matchStarts.push(ev));
  session.on('saved', (ev) => savedFiles.push(ev.file));

  await session.start({
    hwnd: '1',
    title: '明日方舟',
    recordsDir: tmp,
    dataDir: path.join(root, 'data'),
    scriptDir: path.join(root, 'scripts'),
    lifecycle: { resultGraceMs: 250, closeAfterResultMs: 80, closeGraceMs: 300, idleTimeoutMs: 4000 },
  });
  assert.equal(capturedPortsSpec, '6000-6009,6100-6109', 'LiveSession 默认应同时抓房间服与战斗服端口');

  const shbBody = Buffer.alloc(16);
  shbBody.writeUInt32LE(0x1a2b3c4d, 0);
  shbBody.writeUInt16LE(1, 4);
  shbBody.writeBigInt64LE(-1n, 8);
  const idbBody = Buffer.alloc(8);
  idbBody.writeUInt16LE(1, 0);
  idbBody.writeUInt32LE(65535, 4);
  fs.writeFileSync(pcapPath, Buffer.concat([block(0x0a0d0d0a, shbBody), block(0x00000001, idbBody)]));

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const baseUs = 1_760_000_000_000_000;

  // 阶段 A：大厅常驻连接 6001（state=4）→ 绝不触发 prematch 或 match-start
  const lobby802 = buildSyntheticRoom802(4, []);
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(baseUs + 100_000, ipv4Tcp('198.51.100.10', 6001, '192.168.1.3', 50001, 100, 0x18, makeWireFrame(802, lobby802))),
    ]),
  );
  await wait(350);
  assert.equal(prematchEvents.length, 0, '大厅 state=4 不应触发 prematch');
  assert.equal(matchStarts.length, 0, '大厅 6001 流量不应触发开局');
  assert.equal(session.current.phase, 'waiting');

  // 阶段 B：房间 6001（state=5，带 Ban 位）→ 发出 prematch；同签名心跳去重；仍保持 waiting
  const sampleBan = {
    iberiaShip: [1, 2, 3],
    sargonShip: [4, 5],
    fastShip: [6],
  };
  const room802 = buildSyntheticRoom802(5, [sampleBan]);
  const wire802 = makeWireFrame(802, room802);
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(baseUs + 1_000_000, ipv4Tcp('192.168.1.3', 50002, '198.51.100.10', 6001, 1000, 0x02, Buffer.alloc(0))),
      epb(baseUs + 1_010_000, ipv4Tcp('198.51.100.10', 6001, '192.168.1.3', 50002, 2000, 0x12, Buffer.alloc(0))),
      epb(baseUs + 1_020_000, ipv4Tcp('198.51.100.10', 6001, '192.168.1.3', 50002, 2001, 0x18, wire802)),
      epb(baseUs + 1_500_000, ipv4Tcp('198.51.100.10', 6001, '192.168.1.3', 50002, 2001 + wire802.length, 0x18, wire802)),
    ]),
  );
  const pmDeadline = Date.now() + 2000;
  while (prematchEvents.length === 0 && Date.now() < pmDeadline) await wait(40);
  await wait(300);
  assert.equal(prematchEvents.length, 1, '相同 Ban 签名的重复 802 心跳应去重，仅触发一次 prematch');
  assert.equal(prematchEvents[0].state, 5);
  assert.equal(prematchEvents[0].frames.length, 1);
  assert.equal(matchStarts.length, 0, '赛前房间绝不触发战斗开局');
  assert.equal(session.current.phase, 'waiting');

  // 阶段 C：切入战斗服 6101（300 + 302 R1 休整 + 302 结算 + FIN）→ 携带赛前帧开局并自动前置保存到 .jsonl
  const b300 = makeWireFrame(300, buildSynthetic300(sampleBan));
  const b302Prep = makeWireFrame(302, Buffer.from([1, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0]));
  const b302Res = makeWireFrame(302, Buffer.from([0, 7, 15, 0, 0, 0, 0, 0, 0, 0, 0]));
  const seq0 = 5001;
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(baseUs + 3_000_000, ipv4Tcp('192.168.1.3', 55001, '203.0.113.10', 6101, 3000, 0x02, Buffer.alloc(0))),
      epb(baseUs + 3_010_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, seq0 - 1, 0x12, Buffer.alloc(0))),
      epb(baseUs + 3_020_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, seq0, 0x18, b300)),
      epb(baseUs + 3_100_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, seq0 + b300.length, 0x18, b302Prep)),
    ]),
  );
  const startDeadline = Date.now() + 2000;
  while (matchStarts.length === 0 && Date.now() < startDeadline) await wait(40);
  assert.equal(matchStarts.length, 1, '6101 战斗帧应触发开局');
  assert.equal(matchStarts[0].prematchFrames.length, 1, 'match-start 应冻结并附带赛前 802 帧');
  assert.equal(session.current.phase, 'playing');

  // 结算并收尾
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(baseUs + 4_000_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, seq0 + b300.length + b302Prep.length, 0x18, b302Res)),
      epb(baseUs + 4_050_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, seq0 + b300.length + b302Prep.length + b302Res.length, 0x11, Buffer.alloc(0))),
    ]),
  );
  // 结算 + FIN 缩短至 1.2s 结束
  const deadline = Date.now() + 4000;
  while (savedFiles.length === 0 && Date.now() < deadline) await wait(50);
  assert.equal(savedFiles.length, 1, '对局结束后应自动保存 .jsonl 录包');

  const savedRec = readRecord(savedFiles[0]);
  assert.equal(savedRec.frames[0].dir, 's2c');
  assert.equal(savedRec.frames[0].msg, 802, '保存的 .jsonl 首帧应为赛前 s2c:802');
  assert(savedRec.frames.some((f) => f.msg === 300), '保存的 .jsonl 应包含战斗 s2c:300');
  const savedMarks = computeRoundMarks(savedRec.frames, data);
  assert.equal(savedMarks[0]?.kind, 'prematch', '自动保存的录包时间轴首段应为「赛前」');
  assert.equal(savedMarks[0]?.label, '赛前');

  // 阶段 D：仅开第二局赛前房间（未进战斗服）即停止监听 → 绝不误保存空对局
  const room802Second = buildSyntheticRoom802(5, [{ yanShip: [10], fastShip: [6] }]);
  const wire802Second = makeWireFrame(802, room802Second);
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(baseUs + 10_000_000, ipv4Tcp('192.168.1.3', 50003, '198.51.100.10', 6001, 1000, 0x02, Buffer.alloc(0))),
      epb(baseUs + 10_020_000, ipv4Tcp('198.51.100.10', 6001, '192.168.1.3', 50003, 9001, 0x18, wire802Second)),
    ]),
  );
  const pm2Deadline = Date.now() + 2000;
  while (prematchEvents.length < 2 && Date.now() < pm2Deadline) await wait(40);
  assert.equal(prematchEvents.length, 2, '第二局赛前房间应触发新的 prematch 事件');
  await session.stop();
  assert.equal(savedFiles.length, 1, '仅有赛前房间而无战斗对局时，停止监听不应保存空录包');

  // 阶段 E：断线重连 s2c:300 内嵌 302 立即恢复当前回合（不得滞留在赛前 Ban 位面板）
  const synthFresh300 = Buffer.concat([
    buildSynthetic300(sampleBan),
    Buffer.from([1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]), // code=1（加载屏）
  ]);
  const freshEng = new LiveEngine(data, 1);
  freshEng.push({ t: 1000, dir: 's2c', msg: 300, data: synthFresh300 });
  assert.equal(freshEng.current.round, 0, '开局加载屏 code=1 的 300 不应提前跳过赛前 Ban 位');
  assert.equal(freshEng.current.phase, 'idle');

  const synthReconnect300 = Buffer.concat([
    buildSynthetic300(sampleBan),
    Buffer.from([2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0]), // seat=2, code=3(prep), round=4
  ]);
  const reconnectEng = new LiveEngine(data, 1, false);
  const reconnectSteps = reconnectEng.push({ t: 2000, dir: 's2c', msg: 300, data: synthReconnect300 });
  assert.equal(reconnectEng.current.round, 4, '重连 300 内嵌 code=3 应立即切入对应回合');
  assert.equal(reconnectEng.current.phase, 'prep', '重连 300 内嵌 code=3 应立即进入 prep 阶段');
  assert.equal(reconnectEng.current.mySeat, 2, '重连 300 内嵌头应立即识别本机座位');
  assert(reconnectSteps.some((s) => s.kind === 'start' && s.state.round === 4), '重连 300 应立即产出回合起点步骤');
  assert.equal(detectSeat([{ t: 2000, dir: 's2c', msg: 300, data: synthReconnect300 }]), 2, '仅含重连 300 帧时 detectSeat 也应识别出座位');

  for (const [recName, expRound, expMinBoard] of [
    ['2026-12-20_21-19-38_歌利亚_R3止步.jsonl', 2, 1],
    ['2026-12-20_21-20-56_歌利亚_R4止步.jsonl', 3, 2],
  ]) {
    const recPath = tryResolvePrivateRecord(recName);
    if (!recPath) continue;
    const { frames: rf } = readRecord(recPath);
    const eng = new LiveEngine(data, 1, false);
    let checked = false;
    for (const f of rf) {
      eng.push(f);
      if (f.dir === 's2c' && f.msg === 300) {
        assert.equal(eng.current.round, expRound, `${recName}: 收到重连 s2c:300 后应立即处于 R${expRound}`);
        assert.equal(eng.current.phase, 'prep', `${recName}: 收到重连 s2c:300 后应立即进入 prep 而非滞留赛前`);
        assert(eng.current.board.length + eng.current.bench.length >= expMinBoard, `${recName}: 收到重连 s2c:300 后应立即恢复阵容`);
        assert(eng.current.wave && eng.current.wave.round === expRound, `${recName}: 收到重连 s2c:300 后应立即恢复本回合出怪预览`);
        assert(eng.current.shop.length > 0, `${recName}: 收到重连 s2c:300 后应立即恢复商店货架`);
        checked = true;
        break;
      }
    }
    assert(checked, `${recName} 应含 s2c:300`);
  }

  fs.rmSync(tmp, { recursive: true, force: true });
  console.log(`PASS LiveSession dual-track integration + reconnect 300 sync (ports=${capturedPortsSpec}, lobby isolated, prematch dedup + prepend to .jsonl, cancel no-save)`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
