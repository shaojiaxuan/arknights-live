/** 校验 s2c 300 全队干员配置（潜能、技能、模组、练度、自选盟约）解析与引擎接入。先 build。 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { loadChessData } = require('../dist/engine/chess');
const { LiveEngine } = require('../dist/engine/engine');
const { parseChessHeader, parseChessLoadouts, parseChessPlayers } = require('../dist/engine/parsers');
const { readRecord } = require('../dist/engine/record');
const {
  listAllTestRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');
const records = listAllTestRecords();
const data = loadChessData(root);

let checkedRecords = 0;
let totalPlayers = 0;
let totalEntries = 0;

for (const meta of records) {
  const f = meta.name + '.jsonl';
  const rec = readRecord(meta.file);
  const f300 = rec.frames.find((fr) => fr.msg === 300);
  if (!f300) continue;
  checkedRecords++;

  const header = parseChessHeader(f300.data);
  const expectedPlayers = header?.modeId?.startsWith('mode_single_') ? 1 : 4;
  const players = parseChessPlayers(f300.data);
  const loadouts = parseChessLoadouts(f300.data);
  assert.equal(loadouts.length, players.length, `${f}: 玩家数应与 parseChessPlayers 一致`);
  assert.equal(
    loadouts.length,
    expectedPlayers,
    `${f}: ${expectedPlayers === 1 ? '单人' : '协同'}模式应解析出 ${expectedPlayers} 名玩家`,
  );

  const eng = new LiveEngine(data, rec.header.seat, true);
  eng.push(f300);
  const all = eng.getAllPlayerLoadouts();

  for (const g of loadouts) {
    totalPlayers++;
    assert.ok(g.seat >= 1 && g.seat <= expectedPlayers, `${f}: 座位号合法`);
    assert.ok(g.entries.length >= 70 && g.entries.length <= 150, `${f}: S${g.seat} 干员池数量异常 (${g.entries.length})`);
    assert.equal(eng.getPlayerLoadouts(g.seat).length, g.entries.length, `${f}: 引擎缓存数量应一致`);
    assert.equal(all[g.seat].length, g.entries.length, `${f}: 全队副本数量应一致`);
    for (const e of g.entries) {
      totalEntries++;
      assert.ok(e.chessId.startsWith('chess_char_'), `${f}: chessId 格式`);
      assert.ok(e.charId.startsWith('char_'), `${f}: charId 格式`);
      assert.ok(e.potentialRank >= 0 && e.potentialRank <= 5, `${f}: potentialRank 越界`);
      assert.ok(e.skillIndex >= 0 && e.skillIndex <= 2, `${f}: skillIndex 越界`);
      if (e.cultivateEffectId) {
        assert.match(e.cultivateEffectId, /^aceffect_char_[1-4]$/, `${f}: cultivateEffectId 格式`);
      }
      if (e.charType === 3) {
        assert.ok(e.bondList.length >= 1, `${f}: DIY 干员 ${e.chessId} 应带盟约列表`);
      }
    }
  }

  // 截断包应安全拒绝该玩家，不抛错也不返回错位数据
  const truncated = f300.data.subarray(0, Math.floor(f300.data.length / 2));
  const partial = parseChessLoadouts(truncated);
  assert.ok(partial.length < expectedPlayers, `${f}: 截断包不应伪造完整 ${expectedPlayers} 人`);
}

assert.ok(checkedRecords >= 5, `预期至少校验 5 份含 s2c:300 录包，实际 ${checkedRecords}`);

// 损坏与空负载不抛错
assert.deepEqual(parseChessLoadouts(Buffer.alloc(0)), []);
assert.deepEqual(parseChessLoadouts(Buffer.alloc(128, 0xff)), []);

// 公开样例抽查：fixture-v3_1_1-multi-full 4 座位均含完整编队与有效字段
{
  const pub = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl'));
  const pubEng = new LiveEngine(data, pub.header.seat, true);
  pubEng.push(pub.frames.find((fr) => fr.msg === 300));
  for (const seat of [1, 2, 3, 4]) {
    const list = pubEng.getPlayerLoadouts(seat);
    assert.ok(list.length >= 70, `公开样例 S${seat} 编队条目不足`);
    assert.ok(list.some((e) => e.currentEquip && e.cultivateEffectId), `公开样例 S${seat} 应含模组与练度`);
  }
}

// 维护者私有录包抽查：2026-12-05 场次 S1 逻各斯与艾雅法拉字段
const dec05Path = tryResolvePrivateRecord('2026-12-05_17-49-21');
if (!dec05Path) {
  skipPrivate('2026-12-05 S1 逻各斯/艾雅法拉字段精查');
} else {
  const dec05 = readRecord(dec05Path);
  const eng05 = new LiveEngine(data, dec05.header.seat, true);
  eng05.push(dec05.frames.find((fr) => fr.msg === 300));
  const s1 = eng05.getPlayerLoadouts(1);
  const logos = s1.find((e) => e.charId === 'char_4133_logos');
  assert.ok(logos, '应找到 S1 逻各斯');
  assert.equal(logos.potentialRank, 0);
  assert.equal(logos.skillIndex, 2);
  assert.equal(logos.currentEquip, 'uniequip_003_logos');
  assert.equal(logos.cultivateEffectId, 'aceffect_char_4');

  const eyja = s1.find((e) => e.charId === 'char_180_amgoat');
  assert.ok(eyja, '应找到 S1 艾雅法拉');
  assert.equal(eyja.potentialRank, 5);
  assert.equal(eyja.skillIndex, 2);
  assert.equal(eyja.currentEquip, 'uniequip_002_amgoat');
  assert.equal(eyja.cultivateEffectId, 'aceffect_char_4');

  // 验证阿米娅升变形态 tmplId 被正确保留
  const amiya = s1.find((e) => e.charId === 'char_002_amiya' && e.tmplId);
  if (amiya) assert.equal(amiya.tmplId, 'char_1037_amiya3');
}

console.log(`PASS loadouts: ${checkedRecords} records, ${totalPlayers} players, ${totalEntries} operator entries verified`);
