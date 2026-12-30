/**
 * 对局复盘提取器（buildMatchReview）全录包回归测试。
 * 用法：node scripts/test-review.js
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { loadChessData } = require('../dist/engine/chess');
const { readRecord } = require('../dist/engine/record');
const { buildMatchReview, briefFromReview, suggestRecordName, summarizeLocalHistory } = require('../dist/engine/review');
const { localResult } = require('../dist/engine/match-result');
const { VIDEO_PRESETS, normalizeVideoPreferences } = require('../dist/live/video-prefs');
const { getVideoMeta, extractVideoFrame } = require('../dist/main/video-frames');
const { generateSklandSign, buildSklandEndpoint, normalizeSklandSummary } = require('../dist/main/skland');
const {
  FIXTURE_RECORDS_DIR,
  PRIVATE_RECORDS_DIR,
  listAllTestRecords,
  listPublicFixtureRecords,
  listPrivateRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  skipPrivate,
} = require('./record-helper');

const root = path.resolve(__dirname, '..');
const chess = loadChessData(root);

const allRecords = listAllTestRecords();
assert.ok(allRecords.length >= 6, '应至少有 6 条可用测试录包');

let bossRecords = 0;
let damageRecords = 0;
let clearedRecords = 0;
let checkedRecords = 0;
let skippedEmpty = 0;

for (const meta of allRecords) {
  const name = meta.name + '.jsonl';
  const full = meta.file;
  const rec = readRecord(full);
  const review = buildMatchReview(rec, chess);

  assert.equal(review.schema, 1, `${name}: schema`);
  assert.equal(review.meta.name, name.replace(/\.jsonl$/i, ''), `${name}: meta.name`);
  assert.ok(review.meta.t0 > 0, `${name}: meta.t0`);
  assert.ok(review.meta.durationMs >= 0, `${name}: meta.durationMs`);
  assert.equal(review.rounds.length, review.curve.length, `${name}: curve 与 rounds 对齐`);

  const hasRoundFrame = rec.frames.some(
    (fr) =>
      fr.dir === 's2c' &&
      ((fr.msg === 302 && fr.data.length >= 3 && fr.data[2] >= 1 && fr.data[2] <= 30) ||
        (fr.msg === 306 && fr.data.length >= 14 && fr.data[3] >= 1 && fr.data[3] <= 30)),
  );
  if (!hasRoundFrame && review.rounds.length === 0) {
    skippedEmpty++;
    const suggested = suggestRecordName(review);
    assert.ok(suggested.length > 0 && !/[<>:"/\\|?*]/.test(suggested), `${name}: 建议命名合法 (${suggested})`);
    console.log(`[SKIP] ${name.padEnd(46)} (未开局空录包，frames=${rec.frames.length}) -> ${suggested}`);
    continue;
  }

  checkedRecords++;
  assert.ok(review.rounds.length > 0, `${name}: 至少提取出 1 个回合`);

  let prevRound = 0;
  let prevStart = -1;
  let recommendedCount = 0;
  let hasBoss = false;

  for (const r of review.rounds) {
    assert.ok(r.round > prevRound, `${name}: R${r.round} 回合号严格递增 (prev=${prevRound})`);
    assert.ok(r.startMs >= 0, `${name}: R${r.round} startMs >= 0`);
    assert.ok(r.startMs >= prevStart, `${name}: R${r.round} startMs 单调不减`);
    assert.ok(r.endMs >= r.startMs, `${name}: R${r.round} endMs >= startMs`);
    if (r.battleStartMs != null) {
      assert.ok(r.battleStartMs >= r.startMs && r.battleStartMs <= r.endMs,
        `${name}: R${r.round} battleStartMs 在 [startMs, endMs] 之间`);
    }
    assert.ok(r.preBattleState && typeof r.preBattleState.round === 'number',
      `${name}: R${r.round} preBattleState 完整`);
    for (const ev of r.events) {
      assert.ok(ev.tMs >= 0, `${name}: R${r.round} event.tMs >= 0`);
      assert.ok(ev.id && ev.label, `${name}: R${r.round} event 含 id/label`);
    }
    if (r.recommended) recommendedCount++;
    if (r.isBoss) hasBoss = true;
    prevRound = r.round;
    prevStart = r.startMs;
  }

  assert.ok(recommendedCount >= 1 && recommendedCount <= Math.min(8, review.rounds.length),
    `${name}: 推荐回合数合理 (${recommendedCount}/${review.rounds.length})`);

  // 干员与伤害归属检查
  if (review.meta.maxRound >= 3) {
    assert.ok(review.operators.length > 0, `${name}: 应识别出上场干员`);
    const finalBoardOps = review.operators.filter((o) => o.inFinalBoard);
    assert.ok(finalBoardOps.length > 0, `${name}: 应有终盘上场干员`);
  }

  if (hasBoss) bossRecords++;
  if (review.damage.length > 0) damageRecords++;
  if (review.meta.cleared) clearedRecords++;

  const recRounds = review.rounds.filter((r) => r.recommended).map((r) => `R${r.round}`).join(',');
  const topBonds = review.finalBonds.filter((b) => b.active).slice(0, 3)
    .map((b) => `${b.name}${b.count}`).join('/');
  const topOps = review.operators.slice(0, 3)
    .map((o) => `${o.name}${o.elite ? '★' : ''}${o.bossDamage > 0 ? `(${Math.round(o.bossDamage / 10000)}w)` : ''}`).join('、');
  const poolStr = review.enemyPool
    ? review.enemyPool.types.map((t) => `${t.name}${t.max != null ? `${t.used}/${t.max}` : `×${t.used}`}`).join(' ')
    : '-';

  const suggested = suggestRecordName(review);
  assert.ok(suggested.length > 0 && !/[<>:"/\\|?*]/.test(suggested), `${name}: 建议命名合法 (${suggested})`);
  assert.ok(!suggested.includes('绝技') && !suggested.includes('独行'), `${name}: 不包含绝技/独行 (${suggested})`);
  if (name.startsWith('2026-11-26_21-17-00')) {
    assert.equal(suggested, '2026-11-26_21-17-00_苏苏洛_叙精奥_通关', 'R14 已击杀进入 R15 时即使隐秘未通过仍算通关');
    assert.equal(review.meta.cleared, true);
    assert.equal(review.meta.bossDefeatedTeam, false);
    assert.equal(review.meta.secretFailed, true, 'R15 队伍生命归零未击杀隐秘 Boss 应标出 secretFailed');
    assert.ok(review.meta.videoFile && review.meta.videoFile.endsWith('match.mp4'), '重命名后仍应关联同期 live/match.mp4 视频');
    assert.equal(review.strategy?.band, '苏苏洛', '应解析出策略角色名 苏苏洛');
    assert.ok(review.strategy?.desc?.length > 5, '应带策略官方说明');
    assert.equal(review.bossFocusRound, 15, 'R15 存在时 Boss 聚焦回合应为 15');
    assert.ok(review.bondSeries.some((b) => b.id === 'siracusaShip' && b.peak >= 500), '应提取出叙拉古 500+ 峰值叠层曲线');
    assert.ok(review.upgradeSteps.length >= 3, '应提取出升本节奏节点');
    assert.ok(review.upgradeSteps.every((u) => Array.isArray(u.board) && u.board.length > 0), '升本节点应包含对应回合的干员阵容快照');
    assert.ok(review.suggestedStages.early && review.suggestedStages.mid && review.suggestedStages.late, '应推荐前中后期代表回合');
    assert.ok(review.suggestedTips.length >= 3, '应生成初始注意要点');
    assert.ok(review.covenantCatalog.length >= 20, '应包含完整盟约目录');
    const bell = review.operators.find((o) => o.name === '贝洛内');
    assert.ok(bell && bell.traitNormal.includes('叙拉古') && bell.traitElite.includes('+2%'), '应自动填充干员普通/精锐官方特质');
    const diyOp = review.operators.find((o) => o.name === '予愿安洁莉娜');
    assert.ok(diyOp && diyOp.isDiy === true, '应准确标记自选编队干员');
  }
  if (name.startsWith('2026-11-23_22-34-14')) {
    assert.equal(suggested, '2026-11-23_22-34-14_阿米娅_精迅灵聚_通关', '阿米娅策略应使用角色名 阿米娅');
  }

  console.log(
    `[OK] ${name.padEnd(48)} -> ${suggested}`
  );
}

// 录像画质与开关配置校验
assert.equal(VIDEO_PRESETS.high.fps, 30);
assert.equal(VIDEO_PRESETS.high.bitrateKbps, 5000);
assert.equal(normalizeVideoPreferences({}).enabled, false, '默认应关闭录像');
assert.equal(normalizeVideoPreferences({ enabled: true, preset: 'standard' }).enabled, true, '切换预设时保留已开启的录像开关');
const clamped = normalizeVideoPreferences({ preset: 'custom', width: 1921, height: 1081, fps: 120, bitrateKbps: 99999 });
assert.equal(clamped.width, 1920);
assert.equal(clamped.height, 1080);
assert.equal(clamped.fps, 60);
assert.equal(clamped.bitrateKbps, 25000);
const nativeRes = normalizeVideoPreferences({ preset: 'custom', width: 0, height: 0, fps: 24, bitrateKbps: 6000 });
assert.equal(nativeRes.width, 0);
assert.equal(nativeRes.height, 0);

assert.ok(bossRecords >= 1, '至少应有 1 条包含 Boss 回合的录包');
assert.ok(damageRecords >= 1, '至少应有 1 条包含伤害统计的录包');

// 森空岛签名、接口 URL 与战绩归一化纯函数校验（离线零网络）
const sig = generateSklandSign('test-token', '/api/v1/game/garrison/guide/history-log', 'seasonId=act3autochess', 1730000000);
assert.equal(sig.timestamp, '1730000000');
assert.match(sig.sign, /^[0-9a-f]{32}$/, '森空岛签名应为 32 位小写 MD5');
const ep = buildSklandEndpoint('garrison_history', { seasonId: 'act3autochess' }, '12345');
assert.equal(ep.url, 'https://zonai.skland.com/api/v1/game/garrison/guide/history-log?seasonId=act3autochess');
const skSum = normalizeSklandSummary({
  uid: '10001',
  nickName: '测试博士',
  seasonId: 'act3autochess',
  resource: {
    seasons: [{ seasonId: 'act3autochess', name: '卫戍协议·盟约' }],
    strategies: [{ strategyId: 'band_90', name: '强制休整' }],
    bonds: [{ bondId: 'siracusaShip', name: '叙拉古' }],
  },
  records: [
    { id: '1', modeType: 'MULTI', modeDifficulty: 'ABYSS', completeState: 1, passRound: 15, gameEndTs: 1730000000, bandId: 'band_90', bondInfo: [{ bondId: 'siracusaShip', activate: 1, layer: 502 }] },
    { id: '2', modeType: 'MULTI', modeDifficulty: 'ABYSS', completeState: 0, passRound: 11, gameEndTs: 1729990000, bandId: 'band_90', bondInfo: [{ bondId: 'siracusaShip', activate: 1, layer: 220 }] },
  ],
});
assert.equal(skSum.totalGames, 2);
assert.equal(skSum.wins, 1);
assert.equal(skSum.winRate, 50);
assert.equal(skSum.bestBondName, '叙拉古');
assert.equal(skSum.bestBondLayer, 502);

// 本地历史聚合（公开样例必跑）+ 实机录像抽帧校验（存在私有录包时运行）
(async () => {
  const pubRecords = listPublicFixtureRecords();
  const full = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl'));
  const pubRev = buildMatchReview(full, chess);
  assert.equal(pubRev.meta.cleared, true, 'R15 击杀并结算应通关');
  assert.equal(pubRev.meta.secretFailed, undefined, 'R15 击杀不应标记 secretFailed');

  // 用公开样例合成 R15 隐秘未通过（队伍生命归零、隐秘 Boss 残血）：整局仍应判通关并标记 secretFailed。
  const end15 = full.frames.findLastIndex(f => f.msg === 348);
  const last15 = full.frames[end15];
  const data15 = Buffer.from(last15.data);
  assert.equal(data15[10], 8);
  assert.equal(data15[25], 9);
  data15.writeInt32BE(6345284, 13);
  data15.writeInt32BE(0, 28);
  const secretFail = buildMatchReview({
    ...full,
    frames: full.frames.map((f, i) => (i === end15 ? { ...last15, data: data15 } : f)),
  }, chess);
  assert.equal(secretFail.meta.cleared, true, 'R15 隐秘未通过仍应算通关');
  assert.equal(secretFail.meta.bossDefeatedTeam, false, 'R15 隐秘未通过不应判常规 Boss 失败');
  assert.equal(secretFail.meta.secretFailed, true, 'R15 隐秘未通过应标记 secretFailed');
  assert.equal(briefFromReview(secretFail).secretFailed, true, 'briefFromReview 应透传 secretFailed');
  assert.match(suggestRecordName(secretFail), /_通关$/);

  // R15 缺 348 尾包或倒计时超时未击杀：只要 302 phase=7 结算包报告隐秘 Boss defeated=0，仍应标出 secretFailed。
  const settle15Idx = full.frames.findLastIndex(f => f.msg === 302 && f.data[1] === 7);
  const settle15FailData = Buffer.from(full.frames[settle15Idx].data);
  const hiddenBossTag = Buffer.from('boss_');
  const firstBossPos = settle15FailData.indexOf(hiddenBossTag);
  const secondBossPos = settle15FailData.indexOf(hiddenBossTag, firstBossPos + 5);
  assert.ok(secondBossPos > firstBossPos, '结算包应包含两个 Boss 记录');
  // 紧跟 boss_XX 字符串后的 2 字节为 [defeated, isHidden]
  const secondBossLen = settle15FailData.readUInt16BE(secondBossPos - 2);
  assert.equal(settle15FailData[secondBossPos + secondBossLen + 1], 1, '第二个 Boss 应为隐秘 Boss');
  settle15FailData[secondBossPos + secondBossLen] = 0;
  const secretTimeout = buildMatchReview({
    ...full,
    frames: full.frames
      .filter((_, i) => i !== end15)
      .map((f) => (f === full.frames[settle15Idx] ? { ...f, data: settle15FailData } : f)),
  }, chess);
  assert.equal(secretTimeout.meta.cleared, true, 'R15 缺尾包/超时未击杀仍算通关');
  assert.equal(secretTimeout.meta.secretFailed, true, '结算包 defeated=false 应兜底标记 secretFailed');

  // R15 缺 phase=7 结算包时保守返回未判定，不应标记 secretFailed。
  const noSettle15 = buildMatchReview({ ...full, frames: full.frames.slice(0, settle15Idx) }, chess);
  assert.equal(noSettle15.meta.cleared, false);
  assert.equal(noSettle15.meta.secretFailed, undefined);

  // 单人模式 R15 隐秘未通过：整局仍应算通关并标出 secretFailed。
  const singleFull = readRecord(resolveFixtureRecord('fixture-v3_1_1-single-full.jsonl'));
  const singleEnd15 = singleFull.frames.findLastIndex(f => f.msg === 348);
  const singleLast15 = singleFull.frames[singleEnd15];
  const singleData15 = Buffer.from(singleLast15.data);
  assert.equal(singleData15[10], 8);
  assert.equal(singleData15[25], 9);
  singleData15.writeInt32BE(5000000, 13);
  singleData15.writeInt32BE(0, 28);
  const singleSecretFail = buildMatchReview({
    ...singleFull,
    frames: singleFull.frames.map((f, i) => (i === singleEnd15 ? { ...singleLast15, data: singleData15 } : f)),
  }, chess);
  assert.equal(singleSecretFail.meta.cleared, true, '单人 R15 隐秘未通过应算通关');
  assert.equal(singleSecretFail.meta.bossDefeatedTeam, false);
  assert.equal(singleSecretFail.meta.secretFailed, true);
  assert.equal(localResult({ ...singleSecretFail.meta, finalHp: 0 }), 'win', '即使单人末帧血量归零，已通关局仍应判胜');

  // 用公开样例拼出 R14 直接结算，分别模拟队伍耗尽、缺尾包和正常击杀。
  const start15 = full.frames.findIndex(f => f.msg === 302 && f.data[2] === 15);
  const result = full.frames.findLast(f => f.msg === 302 && f.data[1] === 7);
  const frames = full.frames.slice(0, start15);
  const end = frames.findLastIndex(f => f.msg === 348);
  const last = frames[end];
  const settlement = {...result, t: last.t + 4, data: Buffer.from(result.data)};
  settlement.data[2] = 14;
  const review14 = tail => buildMatchReview({...full, frames: [...frames.slice(0, end), ...tail]}, chess);
  const data = Buffer.from(last.data);
  assert.equal(data[10], 8);
  assert.equal(data[25], 9);
  data.writeInt32BE(7624864, 13);
  data.writeInt32BE(0, 28);
  const loss = review14([{...last, data}, settlement]);
  assert.ok(loss.meta.finalHp > 0);
  assert.equal(loss.meta.cleared, false);
  assert.equal(loss.meta.bossDefeatedTeam, true);
  assert.equal(loss.meta.secretFailed, undefined);
  assert.match(suggestRecordName(loss), /R14止步$/);
  const missing = review14([settlement]);
  assert.equal(missing.meta.cleared, false);
  assert.equal(missing.meta.bossDefeatedTeam, false);
  assert.match(suggestRecordName(missing), /R14未判定$/);
  assert.match(suggestRecordName(review14([last])), /R14未判定$/, 'R14 击杀后可能还有隐藏关');
  assert.equal(review14([last, settlement]).meta.cleared, true);
  const interrupted = buildMatchReview({...full, header: {...full.header, interrupted: true}}, chess);
  assert.equal(interrupted.meta.secretFailed, undefined);
  assert.match(suggestRecordName(interrupted), /R15未判定$/);
  const historyWith = (current, ...others) => {
    const file = path.join(FIXTURE_RECORDS_DIR, 'current.jsonl');
    return summarizeLocalHistory(FIXTURE_RECORDS_DIR, {...current, meta: {...current.meta, file}}, chess, {
      entries: [{file}, ...others.map(file => ({file}))], briefs: {},
    });
  };
  const unknownOnly = historyWith(missing);
  assert.equal(unknownOnly.totalMatches, 1);
  assert.equal(unknownOnly.winRate, null);
  assert.equal(unknownOnly.sameBuildWinRate, null);
  const mixed = historyWith(interrupted, full.file);
  assert.equal(mixed.totalMatches, 2);
  assert.equal(mixed.sameBuildCount, 2);
  assert.equal(mixed.winRate, 100);
  assert.equal(mixed.sameBuildWinRate, 100);
  assert.equal(historyWith(loss, full.file).winRate, 50);
  // R12 淘汰后转为观战，保留原样例的队友通关结算及末帧正血量。
  const { parseTeamBondTables } = require('../dist/engine/bonds');
  const ids = new Set([...chess.bonds.values()].map(b => b.identifier));
  const watched = buildMatchReview({...full, frames: full.frames.map(f => {
    if (f.msg !== 302 || f.data[2] < 13 || f.data[1] === 7) return f;
    const data = Buffer.from(f.data);
    const mine = parseTeamBondTables(data, ids).find(p => p.seat === 1);
    data[mine.shelf - 10] = 0;
    data[0] = 2;
    return {...f, data};
  })}, chess);
  assert.equal(watched.meta.mySeat, 1);
  assert.equal(watched.meta.finalHp, 0);
  assert.equal(watched.meta.cleared, false);
  assert.equal(watched.meta.secretFailed, undefined);
  assert.equal(localResult(watched.meta), 'loss');
  assert.match(suggestRecordName(watched), /止步$/);
  assert.equal(historyWith(watched).winRate, 0);
  const sfHist = historyWith(secretFail);
  assert.equal(sfHist.winRate, 100);
  assert.equal(sfHist.allMatches[0].secretFailed, true, 'summarizeLocalHistory 应透传 secretFailed');
  const pubHist = summarizeLocalHistory(FIXTURE_RECORDS_DIR, pubRev, chess);
  assert.equal(pubHist.totalMatches, pubRecords.length, '公开样例目录历史聚合应覆盖全部样例');
  assert.equal(pubHist.allMatches.length, pubRecords.length, 'allMatches 应返回全部公开样例');
  assert.ok(pubRev.upgradeSteps.length >= 3, '公开样例应提取出升本节奏节点');
  assert.ok(pubRev.suggestedStages.early && pubRev.suggestedStages.mid && pubRev.suggestedStages.late, '公开样例应推荐前中后期代表回合');
  assert.ok(pubRev.covenantCatalog.length >= 20, '公开样例应包含完整盟约目录');

  const privRecords = listPrivateRecords();
  const latestPath = tryResolvePrivateRecord('2026-11-26_21-17-00');
  if (latestPath) {
    const rev = buildMatchReview(readRecord(latestPath), chess);
    const hist = summarizeLocalHistory(PRIVATE_RECORDS_DIR, rev, chess);
    assert.equal(hist.totalMatches, privRecords.length, '本地历史聚合应覆盖全部录包');
    assert.equal(hist.allMatches.length, privRecords.length, 'allMatches 应返回全量录包供多局折线图筛选');
    assert.ok(hist.sameBuildCount >= 1 && hist.bestStack >= 500, '本地历史聚合应算出峰值叠层与同流派场次');
    const meta = getVideoMeta(rev.meta.videoFile);
    assert.ok(meta.available && meta.width > 0 && meta.fps > 0, '应解析出同期录像元信息');
    if (meta.ffmpegReady) {
      const r7 = rev.rounds.find((r) => r.round === 7);
      const target = rev.meta.t0 + (r7.battleStartMs ?? r7.startMs) - 2000;
      const frame = await extractVideoFrame(rev.meta.videoFile, target, rev.meta.t0);
      assert.ok(frame.dataUrl.startsWith('data:image/png;base64,') && frame.dataUrl.length > 5000, 'ffmpeg 抽帧应返回有效 PNG DataURL');
      assert.ok(Math.abs(frame.errorMs) < 500, `时间戳对齐误差应在 500ms 内 (actual=${frame.errorMs}ms)`);
      console.log(`PASS 实机抽帧校验: ${meta.width}x${meta.height}@${meta.fps}fps, R7 帧 #${frame.frameIndex} (误差 ${frame.errorMs}ms)`);
    }
  } else {
    skipPrivate('2026-11-26 私有录包本地历史与实机抽帧校验');
  }
  console.log(`\nPASS: ${checkedRecords} 条有效录包（跳过未开局空录包 ${skippedEmpty} 条）全部通过 buildMatchReview + 智能命名 + 录像配置与抽帧校验（含 Boss ${bossRecords} 场，伤害统计 ${damageRecords} 场，通关 ${clearedRecords} 场）。`);
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
