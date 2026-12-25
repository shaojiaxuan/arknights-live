/** npm run build && node scripts/test-team-board.js；验证 4 人队伍看板引擎数据（300/302/306/310/379 + MatchReview）。 */
const assert = require('node:assert/strict');
const path = require('node:path');
const { loadChessData } = require('../dist/engine/chess');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { parseChessHeader, parseChessPlayers, parsePlayerState } = require('../dist/engine/parsers');
const { parseBattlePlayerSnapshots, parsePlayerExtraEnemies } = require('../dist/engine/bonds');
const { readRecord } = require('../dist/engine/record');
const { buildMatchReview } = require('../dist/engine/review');
const {
  hasMaintainerArchive,
  listAllTestRecords,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');
const hasArchive = hasMaintainerArchive();
const chess = loadChessData(root);
const bondIds = new Set([...chess.bonds.values()].map((b) => b.identifier));

// 寻宝人：只有宝藏时仍是有效的空出怪表，与悬赏共存时保留真正的追加怪。
{
  const chest = Buffer.from('000003c20011656e656d795f393033385f616368657374010002000301', 'hex');
  const bounty = Buffer.from('000003bd0011656e656d795f323133355f73686b726274010000000003', 'hex');
  const parse = (...items) => parsePlayerExtraEnemies(Buffer.concat([Buffer.from([0, 0, 8, 0, items.length]), ...items]), 0);
  const expected = [{ effectInstId: 957, id: 'enemy_2135_shkrbt', count: 1, reward: 3 }];
  assert.deepEqual(parse(chest), []);
  assert.deepEqual(parse(bounty, chest), expected);
  assert.deepEqual(parse(chest, bounty), expected);
  assert.equal(parse(chest.subarray(0, -1)), null);
}

// 1. 实机截图逐项核对：2026-11-26_21-17-00 R6 作战开局（对应队伍看板实机图，存在私有录包时运行）
{
  const rec26Path = tryResolvePrivateRecord('2026-11-26_21-17-00');
  if (!rec26Path) {
    skipPrivate('2026-11-26_21-17-00 R6 实机截图队伍看板逐项核对');
  } else {
  const rec = readRecord(rec26Path);
  const seat = detectSeat(rec.frames);
  assert.equal(seat, 3);
  const eng = new LiveEngine(loadChessData(root), seat, true);
  let r6Battle = null;
  let r3Decision = null;
  let r3Prep379 = null;
  let spectate306Hit = 0;

  for (const f of rec.frames) {
    eng.push(f);
    if (f.dir === 's2c' && f.msg === 302 && f.data[2] === 6 && f.data[1] === 4) {
      r6Battle = JSON.parse(JSON.stringify(eng.current));
    }
    if (f.dir === 's2c' && f.msg === 302 && f.data[2] === 3 && f.data[1] === 2) {
      r3Decision = JSON.parse(JSON.stringify(eng.current));
    }
    if (f.dir === 's2c' && f.msg === 379 && eng.current.round === 3 && !r3Prep379) {
      r3Prep379 = JSON.parse(JSON.stringify(eng.current));
    }
    if (f.dir === 's2c' && f.msg === 306 && f.data[0] !== seat) {
      const target = eng.current.players.find((p) => p.seat === f.data[0]);
      if (target && target.rosterSource === '306') {
        assert(target.covenants.length > 0 || target.lineup.length === 0);
        spectate306Hit++;
      }
    }
  }

  assert(r6Battle, '应捕获 2026-11-26 R6 作战开局状态');
  assert.equal(r6Battle.players.length, 4);

  const bySeat = new Map(r6Battle.players.map((p) => [p.seat, p]));
  const wantMeta = [
    {
      seat: 1,
      hp: 21,
      term: 3,
      pWin: 0,
      win: 0,
      lose: 1,
      cmd: '变形同构',
      src: '302',
      lineup: ['角峰★', '烈夏', '乌啾', '折桠', '灰喉', '承曦格雷伊[溶剂]', '摆渡人', '蛇屠箱'],
      bonds: { ursusShip: [3, 10], steadShip: [3, 9], preciShip: [2, 2], indomShip: [2, 1] },
    },
    {
      seat: 2,
      hp: 24,
      term: 3,
      pWin: 3,
      win: 5,
      lose: 0,
      cmd: '二重奏',
      src: '302',
      lineup: ['空弦[精准狙]', '瑰盐', '罗比菈塔', '蓝毒', '涤火杰西卡', '角峰', '承曦格雷伊', '云迹★'],
      bonds: { skillfulShip: [2, 18], steadShip: [3, 14], preciShip: [2, 11] },
    },
    {
      seat: 3,
      hp: 18,
      term: 3,
      pWin: 0,
      win: 0,
      lose: 2,
      cmd: '强制休整',
      src: 'self',
      lineup: ['复奏', '伺夜', '奥斯塔', '拉普兰德', '灰喉', '安洁莉娜', '忍冬', '奥斯塔'],
      bonds: { siracusaShip: [6, 40], miraShip: [2, 14], preciShip: [2, 2] },
    },
    {
      seat: 4,
      hp: 23,
      term: 3,
      pWin: 0,
      win: 0,
      lose: 1,
      cmd: '不稳定要素',
      src: '302',
      lineup: ['旅骨', '海沫', '蓝毒', '霜叶', '折桠', '蓝毒[精准狙]', '承曦格雷伊', '云迹'],
      bonds: { iberiaShip: [3, 8], skillfulShip: [3, 8], indomShip: [2, 3], preciShip: [2, 1] },
    },
  ];

  const seenUids = new Set();
  for (const w of wantMeta) {
    const p = bySeat.get(w.seat);
    assert(p, `缺少座位 ${w.seat}`);
    assert(p.profile?.nick && p.profile.nick.trim().length > 0, `seat ${w.seat} 应有昵称`);
    assert(p.profile?.nickNum && /^\d+$/.test(p.profile.nickNum), `seat ${w.seat} 应有数字编号`);
    assert(p.profile?.uid && /^\d+$/.test(p.profile.uid), `seat ${w.seat} 应有数字 UID`);
    seenUids.add(p.profile.uid);
    assert.equal(p.hp, w.hp);
    assert.equal(p.term, w.term);
    assert.equal(p.perfectWinStreak, w.pWin);
    assert.equal(p.winStreak, w.win);
    assert.equal(p.loseStreak, w.lose);
    assert.equal(p.command?.name, w.cmd);
    assert.equal(p.rosterSource, w.src);
    const gotLineup = p.lineup.map((u) => u.n + (u.star ? '★' : '') + (u.eq.length ? `[${u.eq.join(',')}]` : ''));
    assert.deepEqual(gotLineup, w.lineup, `seat ${w.seat} 实机看板阵容不符`);
    for (const [bid, [cnt, stack]] of Object.entries(w.bonds)) {
      const c = p.covenants.find((x) => x.id === bid);
      assert(c && c.active, `seat ${w.seat} 应激活盟约 ${bid}`);
      assert.equal(c.count, cnt, `seat ${w.seat} ${bid} 人数`);
      assert.equal(c.stackCount, stack, `seat ${w.seat} ${bid} 层数`);
      assert.equal(c.source, 'server');
    }
  }
  assert.equal(seenUids.size, 4, '4 名玩家 UID 应互不相同');

  // R3 悬赏决策（code=2）尽管 378 无 379 回包，但 302 已提供完整 4 人阵容/盟约/档案
  assert(r3Decision, '应捕获 R3 悬赏决策状态');
  assert.equal(r3Decision.players.length, 4);
  for (const p of r3Decision.players) {
    assert(p.profile?.nick, `R3 决策 seat ${p.seat} 应有昵称`);
    assert(p.board.length > 0 && p.lineup.length > 0, `R3 决策 seat ${p.seat} 应有完整阵容`);
    assert(p.command?.name, `R3 决策 seat ${p.seat} 应有策略`);
  }

  // R3 休整期收到 379 后，队友 rosterSource 切换为 '379'，且不污染 board 坐标
  assert(r3Prep379, '应捕获 R3 休整期 379 快照');
  for (const p of r3Prep379.players) {
    if (p.seat !== seat) {
      assert.equal(p.rosterSource, '379', `R3 休整期 379 后 seat ${p.seat} 应标记 rosterSource='379'`);
    } else {
      assert.equal(p.rosterSource, 'self');
    }
    for (const u of p.board) {
      assert(u.x >= 1 && u.y >= 1, `379 不应将无坐标单位塞入 board (${p.seat}:${u.n})`);
    }
  }
  assert(spectate306Hit > 0, '2026-11-26 应覆盖观战队友 306 快照');

  // MatchReview 应包含 4 人 teamProfiles，且与引擎解析出的 4 人档案一一对应
  const review = buildMatchReview(rec, loadChessData(root));
  assert.equal(review.teamProfiles.length, 4);
  assert.deepEqual(
    review.teamProfiles.map((x) => ({
      seat: x.seat,
      isMe: x.isMe,
      uid: x.profile?.uid,
      nick: x.profile?.nick,
      nickNum: x.profile?.nickNum,
    })),
    [1, 2, 3, 4].map((s) => ({
      seat: s,
      isMe: s === seat,
      uid: bySeat.get(s).profile?.uid,
      nick: bySeat.get(s).profile?.nick,
      nickNum: bySeat.get(s).profile?.nickNum,
    })),
  );
  console.log('PASS 2026-11-26 R6 screenshot exact check, R3 decision/379, spectate 306, MatchReview');
  }
}

// 2. 全量可用录包回归：所有带 300 包的对局档案完整（单人 1 人 / 多人 4 人）、本机座位档案有效、379 全部解析、无坐标污染
{
  const records = listAllTestRecords();
  const pubRecords = records.filter((r) => r.tier === 'public').length;
  const privRecords = records.filter((r) => r.tier === 'private').length;
  assert(pubRecords >= 6, `公开样例预期至少 6 份，实际 ${pubRecords}`);
  if (hasArchive) assert(privRecords >= 10, `维护者归档预期至少 10 份，实际 ${privRecords}`);
  let pubWith300 = 0;
  let privWith300 = 0;
  let pubTotal379 = 0;
  let privTotal379 = 0;
  let pubLiveTermUpBy310 = 0;
  let privLiveTermUpBy310 = 0;

  for (const meta of records) {
    const rec = readRecord(meta.file);
    const seat = detectSeat(rec.frames);
    const localChess = loadChessData(root);
    const eng = new LiveEngine(localChess, seat ?? 1, seat !== null);
    let has300 = false;
    let expectedPlayers = 4;

    for (const f of rec.frames) {
      if (f.dir === 's2c' && f.msg === 300) {
        const header = parseChessHeader(f.data);
        if (header?.modeId) expectedPlayers = header.modeId.startsWith('mode_single_') ? 1 : 4;
        const profiles = parseChessPlayers(f.data);
        if (profiles.length) {
          has300 = true;
          const expectedSeats = Array.from({ length: expectedPlayers }, (_, i) => i + 1);
          assert.equal(profiles.length, expectedPlayers, `${meta.name} 300 应解出 ${expectedPlayers} 名玩家`);
          assert.deepEqual(profiles.map((p) => p.seat), expectedSeats, `${meta.name} 座位应覆盖 1..${expectedPlayers}`);
          if (seat != null) {
            const me = profiles.find((p) => p.seat === seat);
            assert(me && me.nick && /^\d+$/.test(me.uid), `${meta.name} 本机座位(${seat})档案应完整`);
          }
        }
      }
      if (f.dir === 's2c' && f.msg === 379) {
        const snaps = parseBattlePlayerSnapshots(f.data, bondIds);
        const expected379 = eng.current.modeId?.startsWith('mode_single_') ? 1 : expectedPlayers;
        assert.equal(snaps.length, expected379, `${meta.name} t=${f.t} 379 应解出 ${expected379} 名玩家`);
        for (const s of snaps) {
          const itemIds = new Set(s.items.map((i) => i.entityId));
          for (const c of s.chars) {
            assert(localChess.charIds.has(c.chess), `${meta.name} 379 未知棋子 ${c.chess}`);
            for (const eid of c.equips) assert(itemIds.has(eid), `${meta.name} 379 缺少装备实体 ${eid}`);
          }
        }
        if (meta.tier === 'public') pubTotal379++;
        else privTotal379++;
      }

      const prevTerms = new Map(eng.current.players.map((p) => [p.seat, p.term]));
      eng.push(f);
      if (f.dir === 's2c' && f.msg === 310) {
        for (const p of eng.current.players) {
          if (p.seat !== seat && prevTerms.get(p.seat) != null && p.term != null && p.term > prevTerms.get(p.seat)) {
            if (meta.tier === 'public') pubLiveTermUpBy310++;
            else privLiveTermUpBy310++;
          }
        }
      }
      for (const p of eng.current.players) {
        for (const u of p.board) {
          assert(u.x >= 1 && u.y >= 1, `${meta.name} seat ${p.seat} board 坐标无效`);
        }
      }
    }

    const review = buildMatchReview(rec, loadChessData(root));
    if (has300) {
      if (meta.tier === 'public') pubWith300++;
      else privWith300++;
      assert.equal(review.teamProfiles.length, expectedPlayers, `${meta.name} review.teamProfiles 应有 ${expectedPlayers} 人`);
      assert(review.teamProfiles.every((x) => Boolean(x.profile?.nick)), `${meta.name} ${expectedPlayers} 人档案应非空`);
    }
    if (seat != null && review.teamProfiles.length) {
      assert.equal(review.teamProfiles.filter((x) => x.isMe).length, 1, `${meta.name} 应恰好 1 个 isMe`);
    }
  }

  assert(pubWith300 >= 5, `公开样例预期至少 5 局带 300 档案，实际 ${pubWith300}`);
  assert(pubTotal379 >= 40, `公开样例预期至少 40 条 379 包，实际 ${pubTotal379}`);
  assert(pubLiveTermUpBy310 > 0, '公开样例 310 应能实时捕获队友休整期升本');
  if (hasArchive) {
    assert(privWith300 >= 7, `维护者归档预期至少 7 局带 300 档案，实际 ${privWith300}`);
    assert(privTotal379 >= 150, `维护者归档预期至少 150 条 379 包，实际 ${privTotal379}`);
    assert(privLiveTermUpBy310 > 0, '维护者归档 310 应能实时捕获队友休整期升本');
  }
  console.log(`PASS all ${records.length} records: public(300=${pubWith300}, 379=${pubTotal379}, 310up=${pubLiveTermUpBy310}), private(300=${privWith300}, 379=${privTotal379}, 310up=${privLiveTermUpBy310})`);
}

// 3. 边界与损坏包防护（300 / 310 / 379 截断与异常字节）
{
  assert.deepEqual(parseChessPlayers(Buffer.alloc(0)), []);
  assert.deepEqual(parseChessPlayers(Buffer.from('short payload')), []);
  assert.deepEqual(parsePlayerState(Buffer.alloc(0)), []);
  assert.deepEqual(parsePlayerState(Buffer.alloc(10)), []);
  assert.deepEqual(parseBattlePlayerSnapshots(Buffer.alloc(0), bondIds), []);
  assert.deepEqual(parseBattlePlayerSnapshots(Buffer.from([0, 4, 1, 0, 1]), bondIds), []);

  // 310 兼容旧合成测试包（level 字节为 0 时正常解析且不覆盖已有 term）
  const syn310 = Buffer.alloc(16);
  syn310.writeUInt16BE(1, 0);
  syn310[2] = 2; // seat 2
  syn310[5] = 0; // level=0 (legacy synthetic)
  syn310.writeUInt16BE(27, 6); // hp=27
  syn310[8] = 2; // state=2
  syn310[9] = 4; // perfectWinStreak=4
  syn310[10] = 5; // winStreak=5
  syn310[11] = 0; // loseStreak=0
  const parsed = parsePlayerState(syn310);
  assert.deepEqual(parsed, [{
    seat: 2,
    level: 0,
    hp: 27,
    state: 2,
    perfectWinStreak: 4,
    winStreak: 5,
    loseStreak: 0,
  }]);
  console.log('PASS malformed packets & boundary guards');
}
