/** 多版本游戏数据（V3_1_1 最新 + V3_1 历史归档）与旧录包自动识别回归测试。 */
const assert = require('node:assert/strict');
const path = require('node:path');
const { loadChessData, chessName } = require('../dist/engine/chess');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { readRecord } = require('../dist/engine/record');
const { buildMatchReview } = require('../dist/engine/review');
const {
  detectVersionForTimestamp,
  detectVersionFrom300,
  detectVersionFromRecord,
  resolveChessData,
} = require('../dist/engine/version');
const { hasMaintainerArchive, listAllTestRecords } = require('./record-helper');

const root = path.resolve(__dirname, '..');
const latest = loadChessData(root);
const v31 = loadChessData(root, 'V3_1');

// 1. V3_1_1 最新数据核对
assert.equal(latest.version, 'V3_1_1');
assert.equal(v31.version, 'V3_1');
assert(latest.versions.has('V3_1') && latest.versions.has('V3_1_1'));

// 新增干员镜匠（1费 286/287）、替换干员截云/诗怀雅、装备整体 +2 偏移
assert.equal(chessName(latest, 286), '镜匠');
assert.equal(latest.avatars.get(286), 'char_4169_caledo');
assert.equal(latest.names.get('chess_char_2_24_a'), '截云');
assert.equal(latest.names.get('chess_char_3_27_a'), '诗怀雅');
assert.equal(latest.itemIds.get(312), 'chess_item_3_03_e_a');
assert.equal(chessName(latest, 312), '炎国短刀');
assert.equal(latest.effects.get(312)?.name, '炎国短刀');
assert(latest.effects.get(351)?.desc.includes('8%'), 'V3_1_1 精锐炎国短刀应使用精锐描述(+8%)');
assert(latest.bonds.get('siracusaShip').desc.includes('隐匿'), 'V3_1_1 叙拉古二档应为隐匿+恐惧');
assert(latest.bonds.get('kjeragShip').desc.includes('寒风'), 'V3_1_1 谢拉格二档应为寒风');
assert(latest.bonds.get('kazimierzShip').desc.includes('55%'), 'V3_1_1 卡西米尔二档应为 55%');
assert.equal(latest.skills.get('aceffect_band_84')?.c, 1);
assert.equal(latest.skills.get('aceffect_band_84')?.k, 2);
assert(latest.skills.get('aceffect_band_104')?.d.includes('耶拉'), 'V3_1_1 耶拉策略应改为获得干员耶拉');

// 2. V3_1 归档数据核对（保护旧录包）
assert.equal(v31.names.get('chess_char_2_18_a'), '矩');
assert.equal(v31.names.get('chess_char_3_20_a'), '乌有');
assert.equal(v31.itemIds.get(310), 'chess_item_3_03_e_a');
assert.equal(chessName(v31, 310), '炎国短刀');
assert(v31.bonds.get('siracusaShip').desc.includes('异常状态'), 'V3_1 叙拉古保留旧描述');
assert(v31.bonds.get('kjeragShip').desc.includes('雪山巨人'), 'V3_1 谢拉格保留旧描述');
assert(v31.bonds.get('kazimierzShip').desc.includes('65%'), 'V3_1 卡西米尔保留旧描述');
assert(v31.skills.has('aceffect_band_85'), 'V3_1 保留已移除的 aceffect_band_85');

// 3. 全部可用录包按所属版本自动识别（历史 2026-11-* / fixture-v3_1-* 为 V3_1，新版 2026-12-* / fixture-v3_1_1-* 为 V3_1_1）
const hasArchive = hasMaintainerArchive();
const records = listAllTestRecords();
const pubRecordsCount = records.filter((r) => r.tier === 'public').length;
const privRecordsCount = records.filter((r) => r.tier === 'private').length;
assert(pubRecordsCount >= 6, `公开样例应至少 6 份，实际 ${pubRecordsCount}`);
if (hasArchive) assert(privRecordsCount >= 12, `维护者归档应至少 12 份，实际 ${privRecordsCount}`);
let pubV31 = 0;
let pubV311 = 0;
let privV31 = 0;
let privV311 = 0;
for (const meta of records) {
  const rec = readRecord(meta.file);
  const expectedVer = rec.header?.gameVersion
    || (meta.name.startsWith('2026-11-') || meta.name.startsWith('fixture-v3_1-') ? 'V3_1' : 'V3_1_1');
  if (meta.tier === 'public') {
    if (expectedVer === 'V3_1') pubV31++;
    else pubV311++;
  } else {
    if (expectedVer === 'V3_1') privV31++;
    else privV311++;
  }
  const detectedVer = detectVersionFromRecord(rec, latest);
  assert.equal(detectedVer, expectedVer, `${meta.name} 应自动识别为 ${expectedVer}`);
  assert.equal(resolveChessData(latest, rec).version, expectedVer);

  // 流式引擎从相反版本起步，喂帧后均应自动切回正确版本（跳过无版本线索帧的未开局空录包）
  const hasVerFrame = rec.frames.some(
    (f) => f.dir === 's2c' && [300, 302, 306, 354, 379, 802].includes(f.msg),
  );
  if (hasVerFrame) {
    const startVer = expectedVer === 'V3_1' ? undefined : 'V3_1';
    const eng = new LiveEngine(loadChessData(root, startVer), detectSeat(rec.frames) ?? 4, true);
    for (const f of rec.frames) eng.push(f);
    assert.equal(eng.current.gameVersion, expectedVer, `${meta.name} 流式引擎应自动切换至 ${expectedVer}`);
  }

  const rev = buildMatchReview(rec, latest);
  assert.equal(rev.meta.gameVersion, expectedVer, `${meta.name} MatchReview 应标记 ${expectedVer}`);
  const siracusa = rev.covenantCatalog.find((c) => c.id === 'siracusaShip');
  if (expectedVer === 'V3_1') {
    assert(siracusa && siracusa.desc.includes('异常状态'), `${meta.name} 旧录包复盘应展示 V3_1 盟约说明`);
  } else {
    assert(siracusa && siracusa.desc.includes('隐匿'), `${meta.name} 新录包复盘应展示 V3_1_1 盟约说明`);
  }
}
assert(pubV31 >= 3, `公开样例应覆盖至少 3 份 V3_1 录包，实际 ${pubV31}`);
assert(pubV311 >= 3, `公开样例应覆盖至少 3 份 V3_1_1 录包，实际 ${pubV311}`);
if (hasArchive) assert(privV31 >= 12, `维护者私有归档应覆盖至少 12 份 V3_1 录包，实际 ${privV31}`);

// 4. 构造 V3_1_1 的 300 包：即使从 V3_1 起步也能自动切到 V3_1_1
{
  const pairs = [
    ['chess_char_1_20_a', 'char_4169_caledo'],
    ['chess_char_2_18_a', 'char_274_astesi'],
    ['chess_char_2_19_a', 'char_4163_rosesa'],
    ['chess_char_2_24_a', 'char_4078_bdhkgt'],
    ['chess_char_3_20_a', 'char_1036_fang2'],
    ['chess_char_3_27_a', 'char_308_swire'],
  ];
  const chunks = [];
  for (const [k, c] of pairs) {
    const kb = Buffer.from(k, 'ascii');
    const cb = Buffer.from(c, 'ascii');
    const b = Buffer.alloc(2 + kb.length + 2 + cb.length);
    b.writeUInt16BE(kb.length, 0); kb.copy(b, 2);
    b.writeUInt16BE(cb.length, 2 + kb.length); cb.copy(b, 4 + kb.length);
    chunks.push(b);
  }
  const syn300 = Buffer.concat(chunks);
  assert.equal(detectVersionFrom300(syn300, latest), 'V3_1_1');
  assert.equal(detectVersionFrom300(syn300, v31), 'V3_1_1');

  const eng = new LiveEngine(loadChessData(root, 'V3_1'), 1, true);
  eng.push({ t: Date.now(), dir: 's2c', msg: 300, data: syn300 });
  assert.equal(eng.current.gameVersion, 'V3_1_1');
}

// 5. 时间戳兜底边界：真实时间戳分界准确，合成低时间戳（t=100）不误判
assert.equal(detectVersionForTimestamp(Date.parse('2026-11-26T12:00:00+08:00'), latest), 'V3_1');
assert.equal(detectVersionForTimestamp(Date.parse('2026-12-04T12:00:00+08:00'), latest), 'V3_1_1');
assert.equal(detectVersionForTimestamp(100, latest), null);
assert.equal(detectVersionFromRecord({ header: { gameVersion: 'V3_1_1' }, frames: [] }, latest), 'V3_1_1');
assert.equal(detectVersionFromRecord({ header: { gameVersion: 'V3_1' }, frames: [] }, latest), 'V3_1');

console.log(`PASS multi-version data (V3_1_1 latest + V3_1 archived) and auto-detection across ${records.length} records (public V3_1=${pubV31}/V3_1_1=${pubV311}, private V3_1=${privV31}/V3_1_1=${privV311})`);
