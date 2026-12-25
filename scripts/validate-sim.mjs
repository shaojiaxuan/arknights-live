/**
 * 离线模拟对局精度回归验证脚本：
 *   从 records/*.jsonl 提取带完整 300/303 信息的真实对局（R1–R13 个人回合），
 *   将战前状态（布阵、朝向、精锐、装备、300 潜能/技能/模组/练度/自选/补位、召唤物、
 *   手牌备战席、盟约层数、策略指令、机变 Buff、悬赏、精确 302/303 出怪波次）
 *   映射为 Stronghold-Protocol 的 BattleSpec，使用 SimulationPool 多线程跑 N 种子蒙特卡洛推演，
 *   并与实战真实击杀 / 漏怪数逐回合对比。
 *
 * 用法（需 Node >= 22，可直接复用自带 Electron 的 Node 24）：
 *   $env:ELECTRON_RUN_AS_NODE="1"
 *   & .\node_modules\electron\dist\electron.exe scripts/validate-sim.mjs [--seeds 5] [--workers 6] [--team] [--file 子串] [--round 8] [--json out.json]
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import { gameDataForSnapshot } from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const LIVE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SP_ROOT = [
  process.env.SP_ROOT,
  path.join(LIVE_ROOT, 'vendor', 'stronghold-sim'),
  path.resolve(LIVE_ROOT, '..', 'Stronghold-Protocol'),
  path.resolve(LIVE_ROOT, '..', 'arknights', 'Stronghold-Protocol'),
].find((d) => d && fs.existsSync(path.join(d, 'server', 'data.js'))) || path.join(LIVE_ROOT, 'vendor', 'stronghold-sim');

const { readRecord } = require(path.join(LIVE_ROOT, 'dist/engine/record.js'));
const { loadChessData } = require(path.join(LIVE_ROOT, 'dist/engine/chess.js'));
const { LiveEngine, extractEnemyEffectTokens } = require(path.join(LIVE_ROOT, 'dist/engine/engine.js'));
const {
  parseGamePhase,
  parsePlayerContents,
  parseChessPlayers,
  parseDecisionPool,
  parseHeaderTokens,
  parseCommandTokens,
  parseWave,
  readSegHead,
  u32,
} = require(path.join(LIVE_ROOT, 'dist/engine/parsers.js'));
const { parseTeamBondTables } = require(path.join(LIVE_ROOT, 'dist/engine/bonds.js'));

const spUrl = (rel) => pathToFileURL(path.join(SP_ROOT, rel)).href;
const { getVersionData } = await import(spUrl('server/data.js'));
const { SimulationPool } = await import(spUrl('server/workers/pool.js'));
const { GameData } = await import(spUrl('server/match/gamedata.js'));
const { DataSource } = await import(spUrl('server/sim/simdata.js'));
const { buildBattleSpec } = await import(spUrl('server/sim/spec.js'));
const { roundMods, withBounties, classOf } = await import(spUrl('server/match/waves.js'));
const { bountyOf, mapAliases, hasBattlePart, gateOf, benchGate } = await import(spUrl('server/sim/content/choices.js'));
const { diyGameData } = await import(spUrl('server/match/player/diy.js'));
const { grantedBondsByMorph } = await import(spUrl('shared/plugins/rules.js'));
const { CULTIVATE_EFFECTS } = await import(spUrl('shared/potential.js'));
const { GEO } = await import(spUrl('shared/constants.js'));

const DIR_NAMES = ['UP', 'RIGHT', 'DOWN', 'LEFT'];
const MIN_ACTION_INTERVAL_RATIO = 0.05;

function parseArgs(argv) {
  const opts = { seeds: 5, workers: 6, team: false, file: null, round: null, json: null, verbose: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--seeds' && argv[i + 1]) opts.seeds = Math.max(1, Number(argv[++i]) || 5);
    else if (a === '--workers' && argv[i + 1]) opts.workers = Math.max(1, Math.min(16, Number(argv[++i]) || 6));
    else if (a === '--team') opts.team = true;
    else if (a === '--verbose' || a === '-v') opts.verbose = true;
    else if (a === '--file' && argv[i + 1]) opts.file = argv[++i];
    else if (a === '--round' && argv[i + 1]) opts.round = Number(argv[++i]);
    else if (a === '--json' && argv[i + 1]) opts.json = argv[++i];
  }
  return opts;
}

const own = (obj, k) => (obj && typeof obj === 'object' && typeof k === 'string' && Object.hasOwn(obj, k) ? obj[k] : null);

function versionToSpId(ver) {
  if (ver === 'V3_1') return 'act3autochess@V3_1';
  if (ver === 'V3_1_1') return 'act3autochess@V3_1_1';
  return null;
}

/** 根据初始策略 + 当前激活指令构建 commandEffectId & bondEffectOverrides（对齐 bandCommands.js:40-50） */
function resolveCommandFields(raw, bandId, commandEffectId) {
  const allSkills = Object.values(raw.bands || {}).flatMap((b) => b.skills || []);
  const band = own(raw.bands, bandId);
  let skill = commandEffectId ? allSkills.find((s) => s.effectId === commandEffectId) || null : null;
  if (!skill && band?.skills?.length) skill = band.skills[0];
  const overrides = {};
  const apply = (buffs) => {
    for (const b of buffs || []) {
      if (b?.key === 'auto_chess_effect_replace') Object.assign(overrides, { ...(b.bb || {}), ...(b.bbStr || {}) });
    }
  };
  apply(band?.buffs);
  apply(skill?.buffs);
  return {
    bandId: band ? bandId : null,
    ...(skill ? { commandEffectId: skill.effectId } : {}),
    ...(Object.keys(overrides).length ? { bondEffectOverrides: overrides } : {}),
  };
}

function pieceBonds(raw, rec, items) {
  const bonds = Array.isArray(rec?.bonds) ? rec.bonds.slice() : [];
  for (const id of grantedBondsByMorph(items, (itemId) => own(raw.items, itemId))) {
    if (!bonds.includes(id)) bonds.push(id);
  }
  return bonds;
}

/** 识别 302 头部决策池（与 LiveEngine 一致，兼容单人 3 选 1 与多人 6 选 1） */
function findDecisionPoolFrom302(rawBuf, firstSegOffset, verData) {
  const kindOf = (t) => {
    if (t.startsWith('enemyeffect_')) return 'bounty';
    if (t.startsWith('chess_item_')) return 'equip';
    const info = verData.effectInfo.get(t);
    if (info?.t === 'BUFF_GAIN' || info?.t === 'ENEMY_GAIN') return info.t === 'ENEMY_GAIN' ? 'bounty' : 'buff';
    if (verData.effectInfo.has(t)) return 'buff';
    return null;
  };
  if (rawBuf.length >= 2 && rawBuf[1] === 2) {
    const parsed = parseDecisionPool(rawBuf);
    if (parsed?.options?.length) {
      const kinds = new Set(parsed.options.map(kindOf).filter(Boolean));
      if (kinds.size === 1) return { ids: parsed.options, kind: [...kinds][0] };
    }
  }
  if (!firstSegOffset || firstSegOffset <= 0) return null;
  const minLen = rawBuf.length >= 2 && rawBuf[1] === 2 ? 3 : 6;
  const tokens = parseHeaderTokens(rawBuf, firstSegOffset);
  let best = null;
  let i = 0;
  while (i < tokens.length) {
    const kind = kindOf(tokens[i]);
    if (!kind) {
      i++;
      continue;
    }
    let j = i + 1;
    while (j < tokens.length && kindOf(tokens[j]) === kind) j++;
    if (j - i >= minLen) best = { ids: tokens.slice(i, j), kind };
    i = j;
  }
  return best;
}

/** 将单个干员的抓包数据 + 300 编队配置转为 Stronghold-Protocol 单位字段 */
function buildUnitLoadoutFields(chessId, baseChessKey, charIdFallback, seatLoadouts, raw, ds) {
  const rec = own(raw.chess, chessId);
  if (!rec) return null;
  const ld = seatLoadouts.find((e) => e.chessId === baseChessKey)
    || (charIdFallback ? seatLoadouts.find((e) => e.charId === charIdFallback) : null)
    || null;

  const out = {};
  if (rec.isDiy || ld?.charType === 3) {
    if (!ld?.charId) return null;
    const diy = { charId: ld.charId, skillIndex: ld.skillIndex };
    if (ld.currentEquip) diy.uniEquipId = ld.currentEquip;
    out.diy = diy;
    const def = ds.getChess(chessId, { diy });
    if (!def) return null;
    if (!def.raw?.diyProto) {
      if (Number.isInteger(ld.potentialRank)) out.potential = Math.max(1, Math.min(6, ld.potentialRank + 1));
      const ci = CULTIVATE_EFFECTS.indexOf(ld.cultivateEffectId);
      if (ci >= 0) out.cultivate = ci;
    }
    return { fields: out, def };
  }

  if (ld?.charType === 1) {
    out.standIn = true;
    const def = ds.getChess(chessId, { standIn: true });
    return def ? { fields: out, def } : null;
  }

  if (ld) {
    if (Number.isInteger(ld.skillIndex) && rec.skills?.some((sk) => sk.index === ld.skillIndex)) {
      out.skillIndex = ld.skillIndex;
    }
    if (ld.currentEquip && rec.modules?.some((m) => m.uniEquipId === ld.currentEquip)) {
      out.moduleId = ld.currentEquip;
    } else if (rec.modules?.length) {
      out.moduleId = 'none';
    }
    if (Number.isInteger(ld.potentialRank)) out.potential = Math.max(1, Math.min(6, ld.potentialRank + 1));
    const ci = CULTIVATE_EFFECTS.indexOf(ld.cultivateEffectId);
    if (ci >= 0) out.cultivate = ci;
  }
  const def = ds.getChess(chessId, out);
  return def ? { fields: out, def } : null;
}

/** 从一条录包中提取所有 R1–R13 对战样本 */
function extractMatchSamples(filePath, liveData, spDataByVer) {
  const file = path.basename(filePath);
  const rec = readRecord(filePath);
  const f300 = rec.frames.find((fr) => fr.msg === 300);
  if (!f300) return { file, skipped: 'no_msg_300', samples: [] };

  const eng = new LiveEngine(liveData, rec.header.seat, true);
  const players300 = parseChessPlayers(f300.data);
  const bandBySeat = new Map(players300.map((p) => [p.seat, p.initialBandId]));

  // 全队决策跟踪（悬赏 & 机变 Buff）
  let decisionPool = [];
  let decisionKind = null;
  const seatBounties = new Map(); // seat -> [{ id, startRound, untilRound }]
  const seatChoices = new Map(); // seat -> string[] (effectId)
  const seenDecisionPick = new Set(); // `${round}:${seat}:${idx}`

  // 本机每回合操作统计 & 主动指令记录（含目标实体 ID，用于 全场聚焦/战中标记 等）
  const roundStats = new Map(); // round -> { refreshes, buys, sells, spent, gainedChess, arts, cmdUses[] }
  const ensureRS = (r) => {
    if (!roundStats.has(r)) roundStats.set(r, { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0, cmdUses: [] });
    return roundStats.get(r);
  };

  // 每回合战前快照与实战结果
  const battleStarts = new Map(); // round -> { snap, raw302, spVersion, verData, decisionState }
  const ownResults = new Map(); // round -> { kills, leaks, loss }
  const assistResults = new Map(); // round -> { total, bySeat: Map<seat, { leaks, enemies[] }> }
  const activeSeatsAtEnd = new Map(); // round -> Set<seat>

  let curRound = 0;
  let curPhase = 'idle';
  let spRaw = null;
  let verData = null;

  for (const fr of rec.frames) {
    const steps = eng.push(fr);

    // 读取 version（300 处理完后就确定了）
    if (!verData && fr.msg === 300) {
      const sn0 = eng.snapshot();
      verData = liveData.versions.get(sn0.gameVersion) || liveData;
      const spVer = versionToSpId(sn0.gameVersion);
      if (spVer) spRaw = spDataByVer.get(spVer);
    }

    // 记录本机休整期统计（供部分特质/策略读取）
    if (fr.dir === 'c2s' && curRound >= 1 && curRound <= 13 && curPhase === 'prep') {
      const rs = ensureRS(curRound);
      if (fr.msg === 315) { rs.refreshes++; rs.spent += 1; }
      else if (fr.msg === 317) { rs.buys++; rs.gainedChess++; }
      else if (fr.msg === 325) { rs.sells++; }
      else if (fr.msg === 376) {
        const sn = eng.snapshot();
        const targetEntityId = fr.data.length >= 11 && fr.data[0] === 1
          ? u32(fr.data, fr.data.length - 4)
          : (fr.data.length >= 4 ? u32(fr.data, 0) : null);
        rs.cmdUses.push({ id: sn.command?.id || 'unknown', targetEntityId });
      }
    }

    // c2s:331 本机悬赏/决策点选兜底（若未收到对应 332）
    if (fr.dir === 'c2s' && fr.msg === 331 && fr.data.length >= 1 && decisionPool.length) {
      const idx = fr.data[0];
      const sn = eng.snapshot();
      const seat = sn.mySeat;
      const effectId = decisionPool[idx];
      const key = `${curRound}:${seat}:${idx}`;
      if (seat != null && effectId && !seenDecisionPick.has(key)) {
        seenDecisionPick.add(key);
        if (decisionKind === 'bounty') {
          const eff = own(spRaw?.effects, effectId);
          const card = eff ? bountyOf(eff) : null;
          const span = card?.rounds || 1;
          if (!seatBounties.has(seat)) seatBounties.set(seat, []);
          seatBounties.get(seat).push({ id: effectId, card, startRound: curRound, untilRound: curRound + span - 1 });
        } else if (decisionKind === 'buff') {
          const tacticCard = (spRaw?.choices?.cards?.tactic || []).find((c) => c.effectId === effectId);
          const targets = tacticCard?.team ? [1, 2, 3, 4] : [seat];
          for (const s of targets) {
            if (!seatChoices.has(s)) seatChoices.set(s, []);
            seatChoices.get(s).push(effectId);
          }
        }
      }
    }

    // 捕获决策选择（s2c:332 全队，c2s:331 本机兜底）
    if (fr.dir === 's2c' && fr.msg === 332 && fr.data.length >= 2 && decisionPool.length) {
      const seat = fr.data[0], idx = fr.data[1];
      const effectId = decisionPool[idx];
      const key = `${curRound}:${seat}:${idx}`;
      if (effectId && !seenDecisionPick.has(key)) {
        seenDecisionPick.add(key);
        if (decisionKind === 'bounty') {
          const eff = own(spRaw?.effects, effectId);
          const card = eff ? bountyOf(eff) : null;
          const span = card?.rounds || 1;
          if (!seatBounties.has(seat)) seatBounties.set(seat, []);
          seatBounties.get(seat).push({ id: effectId, card, startRound: curRound, untilRound: curRound + span - 1 });
        } else if (decisionKind === 'buff') {
          const tacticCard = (spRaw?.choices?.cards?.tactic || []).find((c) => c.effectId === effectId);
          const targets = tacticCard?.team ? [1, 2, 3, 4] : [seat];
          for (const s of targets) {
            if (!seatChoices.has(s)) seatChoices.set(s, []);
            seatChoices.get(s).push(effectId);
          }
        }
      }
    }

    // 捕获本机回合结果（result step 里的 s.state.round 就是刚打完的那一回合）
    for (const s of steps) {
      if (s.kind === 'result' && s.state?.battle) {
        ownResults.set(s.state.round, { ...s.state.battle });
      }
    }

    // 捕获 302：决策池、开战瞬间全队快照、协防漏怪真值
    if (fr.dir === 's2c' && fr.msg === 302 && verData) {
      const sig = parseGamePhase(fr.data);
      const bondIds = new Set([...verData.bonds.values()].map((b) => b.identifier));
      const tbs = parseTeamBondTables(fr.data, bondIds).sort((a, b) => (a.shelf ?? 0) - (b.shelf ?? 0));
      const firstSeg = tbs.find((t) => t.shelf != null);
      const pc0 = firstSeg ? parsePlayerContents(fr.data, firstSeg.shelf, verData.charIds, verData.itemIds) : null;
      const found = findDecisionPoolFrom302(fr.data, pc0?.roster.start ?? 0, verData);
      if (found) {
        decisionPool = found.ids;
        decisionKind = found.kind;
      }

      if (sig) {
        curRound = sig.round;
        curPhase = sig.phase;
        if (sig.phase === 'battle' && sig.round >= 1 && sig.round <= 13 && !battleStarts.has(sig.round)) {
          const sn = eng.snapshot();
          // 深拷贝当前决策状态
          const bountiesSnap = new Map();
          for (const [s, arr] of seatBounties) {
            bountiesSnap.set(s, arr.filter((b) => sig.round >= b.startRound && sig.round <= b.untilRound));
          }
          const choicesSnap = new Map();
          for (const [s, arr] of seatChoices) choicesSnap.set(s, arr.slice());
          battleStarts.set(sig.round, {
            round: sig.round,
            snap: sn,
            raw302: fr.data,
            bountiesSnap,
            choicesSnap,
            rsSnap: { ...ensureRS(sig.round) },
          });
        }
        if (sig.phase === 'assist' && sig.round >= 1 && sig.round <= 13) {
          const sn = eng.snapshot();
          if (sn.assistance) {
            const bySeat = new Map();
            for (const p of sn.assistance.players) {
              const enemies = (sn.assistance.enemies || [])
                .filter((e) => e.leakerSeat === p.seat)
                .map((e) => e.enemyId || e.enemyName || '?');
              bySeat.set(p.seat, { leaks: p.leaks, enemies });
            }
            assistResults.set(sig.round, { total: sn.assistance.total, bySeat });
          }
        }
      }
    }
  }

  const finalSnap = eng.snapshot();
  const spVersion = versionToSpId(finalSnap.gameVersion);
  if (!spVersion || !spRaw) return { file, skipped: `unsupported_version_${finalSnap.gameVersion}`, samples: [] };
  if (!finalSnap.mapId || !finalSnap.modeId) return { file, skipped: 'missing_map_or_mode', samples: [] };

  const allLoadouts = eng.getAllPlayerLoadouts();
  const wavePlanByRound = new Map((finalSnap.wavePlan || []).map((w) => [w.round, w]));
  const base = new GameData(spRaw, finalSnap.modeId);
  const ds = new DataSource(spRaw, null);

  const samples = [];
  for (const [round, bs] of [...battleStarts.entries()].sort((a, b) => a[0] - b[0])) {
    const bondIds = new Set([...verData.bonds.values()].map((b) => b.identifier));
    const bondIdByNum = new Map([...verData.bonds.entries()].map(([id, b]) => [b.identifier, id]));
    const tbs = parseTeamBondTables(bs.raw302, bondIds).sort((a, b) => (a.shelf ?? 0) - (b.shelf ?? 0));
    const allCmds = parseCommandTokens(bs.raw302);

    // 解析波次：优先本回合 302 头部 / snap.wave，缺失时回退 303 wavePlan
    const firstShelf = tbs.find((t) => t.shelf != null)?.shelf ?? 0;
    const firstPc = firstShelf ? parsePlayerContents(bs.raw302, firstShelf, verData.charIds, verData.itemIds) : null;
    const wave302 = firstPc ? parseWave(bs.raw302, firstPc.roster.start, round) : [];
    const waveActions = wave302.length
      ? wave302.map((w) => ({ id: w.id, count: w.count, index: w.index }))
      : (bs.snap.wave?.round === round && bs.snap.wave?.actions?.length
          ? bs.snap.wave.actions
          : (wavePlanByRound.get(round)?.actions || []));
    if (!waveActions.length) continue;

    // 构造强类型波次模板
    const { gd, scale } = gameDataForSnapshot(
      { round, enemyEffects: extractEnemyEffectTokens(bs.raw302) }, base, spRaw.effects, finalSnap.modeId, spVersion,
    );
    const rc = gd.roundCfg(round);
    const tplId = rc?.template;
    const tpl = tplId ? gd.wave(tplId) : null;
    if (!tpl) continue;
    const baseSpawns = [];
    const baseActions = [];
    for (const wa of waveActions) {
      const s = tpl.spawns[wa.index];
      if (!s) continue;
      const tplCount = Math.max(1, Number.isInteger(s.count) ? s.count : 1);
      const tplInterval = Math.max(0, Number(s.interval) || 0);
      const win = tplCount * tplInterval;
      const count = wa.count;
      const step = count > 1 ? Math.max(win / count, MIN_ACTION_INTERVAL_RATIO * win) : 0;
      const slot = s.slot || classOf(gd, wa.id);
      baseSpawns.push({
        time: Math.max(0, Number(s.time) || 0),
        enemyKey: wa.id,
        routeIndex: Number.isInteger(s.routeIndex) ? s.routeIndex : 0,
        count,
        interval: step,
        mods: { ...roundMods(scale, false), slot },
        actionIndex: wa.index,
      });
      baseActions.push({
        index: wa.index,
        key: wa.id,
        tplKey: s.key ?? s.enemyKey,
        slot: s.slot ?? null,
        time: Math.max(0, Number(s.time) || 0),
        count,
        tplCount,
        window: win,
        routeIndex: Number.isInteger(s.routeIndex) ? s.routeIndex : 0,
        valid: true,
        server: !s.group,
      });
    }
    const waveObj = {
      templateId: tplId,
      spawns: baseSpawns,
      routes: tpl.routes || [],
      extraRoutes: tpl.extraRoutes || [],
      overrides: tpl.overrides || {},
      timeLimit: gd.combatTimeLimit(round),
      actions: baseActions,
    };

    const matchBands = [...new Set([...bandBySeat.values()].filter(Boolean))];
    const ownRes = ownResults.get(round) || null;
    const assistRes = assistResults.get(round) || null;

    // 为每个有真值的座位构建样本
    for (let ti = 0; ti < tbs.length; ti++) {
      const tb = tbs[ti];
      const seat = tb.seat;
      const isSelf = seat === finalSnap.mySeat;

      // 判定该座位的实战漏怪真值
      let actualLeaks = null;
      let actualKills = null;
      let actualLeakedEnemies = null;
      let truthSource = null;

      if (isSelf && ownRes && ownRes.leaks != null) {
        actualLeaks = ownRes.leaks;
        actualKills = ownRes.kills;
        truthSource = 'self_337';
        if (assistRes?.bySeat.has(seat)) actualLeakedEnemies = assistRes.bySeat.get(seat).enemies;
      } else if (!isSelf && assistRes?.bySeat.has(seat)) {
        actualLeaks = assistRes.bySeat.get(seat).leaks;
        actualLeakedEnemies = assistRes.bySeat.get(seat).enemies;
        truthSource = 'team_assist';
      } else if (!isSelf && !assistRes && ownRes && ownRes.leaks === 0) {
        // 本机 0 漏且未触发协防阶段 → 存活队友均 0 漏（若有队友漏怪，本机 0 漏必然触发协防兜底）
        actualLeaks = 0;
        truthSource = 'team_no_assist_clean';
      }

      if (actualLeaks == null) continue;
      if (tb.shelf == null) continue;

      const pc = parsePlayerContents(bs.raw302, tb.shelf, verData.charIds, verData.itemIds);
      const head = readSegHead(bs.raw302, tb.shelf, true);
      if (!pc) continue;
      // 跳过已阵亡（hp===0 且场上无人）的队友
      if (head && head.hp <= 0 && !pc.units.some((u) => u.f === 0 && u.x >= 2)) continue;

      const nextShelf = ti + 1 < tbs.length ? (tbs[ti + 1].shelf ?? bs.raw302.length) : bs.raw302.length;
      const cmdLimit = Math.min(nextShelf, tb.table.end + 1200);
      const cmdTk = allCmds.find((c) => c.at >= tb.table.end && c.at < cmdLimit);

      const bandId = bandBySeat.get(seat) || null;
      const cmdFields = resolveCommandFields(spRaw, bandId, cmdTk?.id || null);

      const seatLoadouts = allLoadouts[seat] || [];
      const itemByEnt = new Map(pc.roster.items.map((it) => [it.entityId, it]));
      const posByEnt = new Map();
      const f3List = [];
      for (const u of pc.units) {
        if (u.f === 3) f3List.push(u);
        else posByEnt.set(u.e, u);
      }

      const units = [];
      const bench = [];
      const ownerDefs = new Map(); // entityId -> { chessId, def, diy }
      const usedTiles = new Set();
      let unmappedUnits = 0;

      for (const ch of pc.roster.chars) {
        const chessId = verData.charIds.get(ch.chess);
        if (!chessId) { unmappedUnits++; continue; }
        const baseChessKey = verData.upgradeOf.get(chessId) || chessId;
        const charIdFallback = verData.avatars.get(ch.chess) || '';
        const built = buildUnitLoadoutFields(chessId, baseChessKey, charIdFallback, seatLoadouts, spRaw, ds);
        if (!built) { unmappedUnits++; continue; }

        const items = ch.equips
          .map((eid) => {
            const it = itemByEnt.get(eid);
            return it ? verData.itemIds.get(it.chess) : null;
          })
          .filter((id) => id && own(spRaw.items, id)?.itemType === 'EQUIP');

        const pos = posByEnt.get(ch.entityId);
        if (pos && pos.x >= 2 && pos.y >= 2) {
          const row = pos.x + 7;
          const col = pos.y;
          const dir = DIR_NAMES[pos.d] || 'RIGHT';
          const tk = `${row},${col}`;
          if (usedTiles.has(tk)) continue;
          usedTiles.add(tk);
          units.push({
            uid: ch.entityId,
            kind: 'chess',
            chessId,
            row,
            col,
            dir,
            items,
            ...built.fields,
          });
          ownerDefs.set(ch.entityId, { chessId, def: built.def, fields: built.fields });
        } else {
          const slot = pos && pos.x < 1 ? Math.max(0, -pos.y) : bench.length;
          bench.push({
            uid: ch.entityId,
            kind: 'chess',
            chessId,
            idx: slot,
            dir: 'RIGHT',
            items,
            bonds: pieceBonds(spRaw, built.def.raw, items),
            ...built.fields,
          });
        }
      }

      // 手动部署的召唤物（f === 3）
      let tokenUid = 900000;
      const tokenPlacedByOwner = new Map();
      for (const fu of f3List) {
        if (fu.x < 2 || fu.y < 2) continue;
        const owner = ownerDefs.get(fu.e);
        if (!owner) continue;
        const row = fu.x + 7;
        const col = fu.y;
        const tk = `${row},${col}`;
        if (usedTiles.has(tk)) continue;
        const ownerGd = owner.fields.diy ? diyGameData(gd, new Map([[owner.chessId, owner.def.raw]])) : gd;
        const avail = owner.fields.standIn ? [] : ownerGd.placeableTokens(owner.chessId, owner.def.loadout);
        if (!avail.length) continue;
        // 选取该干员尚未用尽上限的第一个可部署召唤物
        const usedMap = tokenPlacedByOwner.get(fu.e) || new Map();
        const slot = avail.find((t) => (usedMap.get(t.tokenId) || 0) < (t.count || 1)) || avail[0];
        usedMap.set(slot.tokenId, (usedMap.get(slot.tokenId) || 0) + 1);
        tokenPlacedByOwner.set(fu.e, usedMap);
        usedTiles.add(tk);
        units.push({
          uid: ++tokenUid,
          kind: 'token',
          tokenId: slot.tokenId,
          ownerUid: fu.e,
          row,
          col,
          dir: DIR_NAMES[fu.d] || 'RIGHT',
        });
      }

      // 盟约表（精确使用 302 服务端同步层数、人数、激活档位）
      const bonds = {};
      for (const row of tb.table.rows) {
        const bId = bondIdByNum.get(row.identifier);
        const spBond = own(spRaw.bonds, bId);
        if (!bId || !spBond) continue;
        let tier = 0;
        if (row.active) {
          const ths = spBond.thresholds || [];
          if (spBond.thresholdTemplate === 'count_threshold_downward' || spBond.mode === 'below' || spBond.activeType === 'BELOW') {
            tier = 1;
          } else {
            for (let k = ths.length - 1; k >= 0; k--) {
              if (row.charCount >= ths[k]) { tier = k + 1; break; }
            }
            if (tier === 0) tier = 1;
          }
        }
        bonds[bId] = {
          count: row.charCount,
          active: row.active,
          tier,
          layers: row.stackCount,
        };
      }

      // 装备未装备栏数 + 备战席干员数 → handUnits（供 火力/锐利 等机变门槛判定）
      const boundItems = new Set();
      for (const ch of pc.roster.chars) for (const eid of ch.equips) boundItems.add(eid);
      const looseItems = pc.roster.items.filter((it) => !boundItems.has(it.entityId)).length;
      const handUnits = bench.length + looseItems;

      // 机变 Buff & 地形装置覆盖
      const deviceOverrides = {};
      const stage = own(spRaw.stages, finalSnap.mapId);
      if (bandId && own(spRaw.bands, bandId)) {
        for (const [alias, active] of Object.entries(mapAliases(spRaw.bands[bandId]))) {
          if (stage?.devices?.some((d) => d.alias === alias)) deviceOverrides[alias] = !!active;
        }
      }
      const playerEffects = [];
      const pickedChoices = bs.choicesSnap.get(seat) || [];
      pickedChoices.forEach((eid, idx) => {
        const effect = own(spRaw.effects, eid);
        if (!effect || !hasBattlePart(effect)) return;
        for (const [alias, active] of Object.entries(mapAliases(effect))) {
          if (stage?.devices?.some((d) => d.alias === alias)) deviceOverrides[alias] = !!active;
        }
        playerEffects.push({
          id: `choice:${eid}#${idx}`,
          key: `choice:${eid}`,
          data: { effectId: eid },
          params: { prepOk: benchGate(gateOf(effect), handUnits) },
        });
      });

      const playerId = `seat-${seat}`;
      const activeBounties = (bs.bountiesSnap.get(seat) || [])
        .filter((b) => b.card)
        .map((b, i) => ({ id: `bounty-${i}`, card: b.card }));

      const spawns = activeBounties.length
        ? withBounties(gd, round, waveObj, activeBounties, playerId)
        : baseSpawns.map((s) => ({ ...s, mods: { ...s.mods } }));

      const handPieces = bench.map((u) => ({
        slot: u.idx,
        id: u.chessId,
        bonds: u.bonds,
        uid: u.uid,
        position: spRaw.chess[u.chessId]?.position ? String(spRaw.chess[u.chessId].position).toUpperCase() : null,
      }));

      // 应用本回合 c2s:376 主动指令产生的战中标记（如 大嘴莫布【全场聚焦】临时升精锐）
      const commandMarks = [];
      if (isSelf && bs.rsSnap.cmdUses.length) {
        const allSkills = Object.values(spRaw.bands || {}).flatMap((b) => b.skills || []);
        let markSeq = 0;
        for (const use of bs.rsSnap.cmdUses) {
          const sk = allSkills.find((s) => s.effectId === use.id);
          if (!sk?.buffs?.length) continue;
          for (const b of sk.buffs) {
            if (b?.key !== 'skill_mark_char_inst_tag' || !b.bbStr?.tag || !use.targetEntityId) continue;
            const tag = b.bbStr.tag;
            const targetUnit = units.find((u) => u.kind === 'chess' && u.uid === use.targetEntityId);
            const tagEff = own(spRaw.effects, tag);
            let handledUpgrade = false;
            for (const tb2 of tagEff?.buffs || []) {
              if (tb2?.key === 'auto_chess_battle_chess_upgrade' && targetUnit) {
                const goldId = gd.goldenIdOf(targetUnit.chessId);
                if (goldId && goldId !== targetUnit.chessId) {
                  const baseChessKey = verData.upgradeOf.get(goldId) || targetUnit.chessId;
                  const builtGold = buildUnitLoadoutFields(goldId, baseChessKey, null, seatLoadouts, spRaw, ds);
                  if (builtGold) {
                    targetUnit.chessId = goldId;
                    delete targetUnit.skillIndex;
                    delete targetUnit.moduleId;
                    delete targetUnit.standIn;
                    delete targetUnit.diy;
                    Object.assign(targetUnit, builtGold.fields);
                  }
                }
                handledUpgrade = true;
              }
            }
            if (!handledUpgrade && targetUnit) {
              commandMarks.push({ id: `cmdmark-${++markSeq}`, uid: use.targetEntityId, tag, round });
            }
          }
        }
      }

      const playerInput = {
        playerId,
        seat: 0,
        side: 'L',
        colOffset: 0,
        coords: 'board',
        units,
        bonds,
        ...cmdFields,
        ...(commandMarks.length ? { commandMarks } : {}),
        ...(bench.length ? { bench } : {}),
        playerEffects,
        deviceOverrides,
        contentInfo: {
          round,
          kind: 'normal',
          shopLevel: head?.level ?? bs.snap.term ?? 1,
          funds: head?.gold ?? bs.snap.gold ?? 0,
          handUnits,
          handChess: bench.length,
          ...(handPieces.length ? { handPieces } : {}),
          roundStats: isSelf ? {
            refreshes: bs.rsSnap.refreshes,
            buys: bs.rsSnap.buys,
            sells: bs.rsSnap.sells,
            spent: bs.rsSnap.spent,
            gainedChess: bs.rsSnap.gainedChess,
            arts: bs.rsSnap.arts,
          } : {},
          matchBands,
          teammates: [...bandBySeat.entries()]
            .filter(([s]) => s !== seat)
            .map(([s, b]) => ({ playerId: `seat-${s}`, bandId: b })),
        },
      };

      const spec = buildBattleSpec({
        battleId: `${file}:R${round}:s${seat}`,
        fieldId: `R${round}:s${seat}`,
        kind: 'normal',
        seed: 1,
        modeId: finalSnap.modeId,
        round,
        stageId: finalSnap.mapId,
        rect: GEO.NORMAL_RECT,
        timeLimit: waveObj.timeLimit,
        players: [playerInput],
        spawns,
        routes: waveObj.routes,
        flags: { layerGainsEnabled: true, ...gd.dp },
        enemyOverrides: waveObj.overrides,
        waveId: tplId,
        content: 'full',
        version: spVersion,
      });

      const scheduledCount = spawns.reduce((acc, s) => acc + (s.count || 1), 0);
      samples.push({
        file,
        version: finalSnap.gameVersion,
        spVersion,
        modeId: finalSnap.modeId,
        mapId: finalSnap.mapId,
        round,
        seat,
        isSelf,
        truthSource,
        actualLeaks,
        actualKills,
        actualLeakedEnemies,
        scheduledCount,
        unitCount: units.length,
        unmappedUnits,
        bounties: activeBounties.map((b) => b.card.name),
        choices: pickedChoices,
        bandId,
        commandEffectId: cmdFields.commandEffectId || null,
        cmdUsesInPrep: isSelf ? bs.rsSnap.cmdUses.map((u) => u.id) : [],
        opsSummary: units.map((u) => (u.kind === 'token' ? `[T:${u.tokenId}]` : `${spRaw.chess[u.chessId]?.name || u.chessId}${u.chessId.endsWith('_b') ? '★' : ''}${u.diy ? `(DIY:${u.diy.charId})` : ''}${u.items?.length ? `[${u.items.length}eq]` : ''}`)),
        spec,
        playerId,
      });
    }
  }

  return { file, skipped: null, version: finalSnap.gameVersion, mapId: finalSnap.mapId, modeId: finalSnap.modeId, mySeat: finalSnap.mySeat, samples };
}

function summarizeGroup(label, results) {
  if (!results.length) { console.log(`\n=== ${label}: 0 samples ===`); return null; }
  let tp = 0, fp = 0, tn = 0, fn = 0;
  let tpAny = 0, fpAny = 0, tnAny = 0, fnAny = 0;
  let absErrSum = 0, sqErrSum = 0, exact = 0, within1 = 0, within2 = 0, inRange = 0;
  let totalMatchesCount = 0, totalMismatchCount = 0, simErrorSamples = 0;
  const absErrs = [];

  for (const r of results) {
    const act = r.actualLeaks;
    const mean = r.sim.meanLeaks;
    const med = r.sim.medianLeaks;
    const err = Math.abs(act - mean);
    absErrSum += err;
    sqErrSum += err * err;
    absErrs.push(err);
    if (act === Math.round(mean)) exact++;
    if (err <= 1.0001) within1++;
    if (err <= 2.0001) within2++;
    if (act >= r.sim.minLeaks && act <= r.sim.maxLeaks) inRange++;
    if (r.sim.errors > 0) simErrorSamples++;

    const actPos = act > 0;
    const predPos50 = r.sim.leakProb >= 0.5;
    if (actPos && predPos50) tp++;
    else if (!actPos && predPos50) fp++;
    else if (!actPos && !predPos50) tn++;
    else fn++;

    const predPosAny = r.sim.leakProb > 0;
    if (actPos && predPosAny) tpAny++;
    else if (!actPos && predPosAny) fpAny++;
    else if (!actPos && !predPosAny) tnAny++;
    else fnAny++;

    if (r.actualKills != null) {
      if (r.actualKills + r.actualLeaks === r.scheduledCount) totalMatchesCount++;
      else totalMismatchCount++;
    }
  }

  absErrs.sort((a, b) => a - b);
  const n = results.length;
  const mae = absErrSum / n;
  const rmse = Math.sqrt(sqErrSum / n);
  const medAe = absErrs[Math.floor(n / 2)];
  const acc50 = (tp + tn) / n;
  const prec50 = tp + fp ? tp / (tp + fp) : 1;
  const rec50 = tp + fn ? tp / (tp + fn) : 1;
  const f150 = prec50 + rec50 ? (2 * prec50 * rec50) / (prec50 + rec50) : 0;
  const accAny = (tpAny + tnAny) / n;
  const recAny = tpAny + fnAny ? tpAny / (tpAny + fnAny) : 1;

  // 仅在有漏怪（actual > 0）或预测漏怪的样本上再算一次 MAE
  const leakSubset = results.filter((r) => r.actualLeaks > 0);
  const leakMae = leakSubset.length
    ? leakSubset.reduce((s, r) => s + Math.abs(r.actualLeaks - r.sim.meanLeaks), 0) / leakSubset.length
    : 0;

  console.log(`\n==================== ${label} (N=${n}, actualLeakRounds=${leakSubset.length}) ====================`);
  console.log(`  Binary (leakProb >= 50%): Acc=${(acc50 * 100).toFixed(1)}%  Prec=${(prec50 * 100).toFixed(1)}%  Recall=${(rec50 * 100).toFixed(1)}%  F1=${(f150 * 100).toFixed(1)}%  [TP=${tp} FP=${fp} TN=${tn} FN=${fn}]`);
  console.log(`  Binary (leakProb >   0%): Acc=${(accAny * 100).toFixed(1)}%  Recall=${(recAny * 100).toFixed(1)}%  [TP=${tpAny} FP=${fpAny} TN=${tnAny} FN=${fnAny}]`);
  console.log(`  Count Regression:         MAE=${mae.toFixed(2)}  RMSE=${rmse.toFixed(2)}  MedAE=${medAe.toFixed(2)}  LeakOnlyMAE=${leakMae.toFixed(2)}`);
  console.log(`  Hit Rates:                Exact=${exact}/${n} (${(exact / n * 100).toFixed(1)}%)  |err|<=1: ${within1}/${n} (${(within1 / n * 100).toFixed(1)}%)  |err|<=2: ${within2}/${n} (${(within2 / n * 100).toFixed(1)}%)  InSeedRange=${inRange}/${n} (${(inRange / n * 100).toFixed(1)}%)`);
  if (totalMatchesCount + totalMismatchCount > 0) {
    console.log(`  Wave Count Parity:        kills+leaks == scheduled: ${totalMatchesCount}/${totalMatchesCount + totalMismatchCount} (diffs=${totalMismatchCount}, usually splits/summons)`);
  }
  console.log(`  Sim Runtime Errors:       ${simErrorSamples}/${n} samples had battle.errors > 0`);

  return { n, leakRounds: leakSubset.length, acc50, prec50, rec50, f150, tp, fp, tn, fn, mae, rmse, medAe, leakMae, exact, within1, within2, inRange };
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const t0 = performance.now();

  const liveData = loadChessData(LIVE_ROOT);
  const spDataByVer = new Map([
    ['act3autochess@V3_1', getVersionData('act3autochess@V3_1')],
    ['act3autochess@V3_1_1', getVersionData('act3autochess@V3_1_1')],
  ]);

  const recordsDir = path.join(LIVE_ROOT, 'records');
  let files = fs.readdirSync(recordsDir).filter((f) => f.endsWith('.jsonl')).sort();
  if (opts.file) files = files.filter((f) => f.includes(opts.file));

  const allSamples = [];
  const skippedFiles = [];
  for (const f of files) {
    const res = extractMatchSamples(path.join(recordsDir, f), liveData, spDataByVer);
    if (res.skipped) { skippedFiles.push(`${res.file} (${res.skipped})`); continue; }
    for (const s of res.samples) {
      if (!opts.team && !s.isSelf) continue;
      if (opts.round != null && s.round !== opts.round) continue;
      allSamples.push(s);
    }
  }

  console.log(`Loaded ${allSamples.length} battle samples (seeds=${opts.seeds}, workers=${opts.workers}, team=${opts.team}). Skipped ${skippedFiles.length} partial records.`);
  if (!allSamples.length) return;

  // 按版本启动所需 SimulationPool
  const pools = new Map();
  const versionsUsed = [...new Set(allSamples.map((s) => s.spVersion))];
  const workersPerPool = Math.max(1, Math.floor(opts.workers / versionsUsed.length));
  for (const ver of versionsUsed) {
    pools.set(ver, new SimulationPool({ data: spDataByVer.get(ver), size: workersPerPool, maxQueue: 5000, timeoutMs: 60000 }));
  }

  // 提交全部蒙特卡洛仿真任务
  const simStart = performance.now();
  const results = await Promise.all(allSamples.map(async (sample) => {
    const pool = pools.get(sample.spVersion);
    const seedPromises = [];
    for (let k = 1; k <= opts.seeds; k++) {
      const seedSpec = { ...sample.spec, seed: k * 1009 + sample.round * 37 + sample.seat };
      seedPromises.push(pool.submit('battle', { spec: seedSpec, players: [sample.playerId] }).promise);
    }
    const runs = await Promise.all(seedPromises);
    const leaksList = [];
    const leaksInTotalList = [];
    const lprList = [];
    const killsList = [];
    const timeList = [];
    const leakedFreq = new Map();
    let errors = 0, crashed = 0;

    for (const run of runs) {
      if (run.crashed) crashed++;
      errors += Array.isArray(run.errors) ? run.errors.length : (Number(run.errors) || 0);
      const pp = run.result?.perPlayer?.[sample.playerId];
      const counted = (pp?.leaked || []).filter((l) => l && l.counted !== false);
      leaksList.push(counted.length);
      leaksInTotalList.push(pp?.leakedInTotal ?? counted.length);
      lprList.push(Math.min(10, counted.reduce((s, l) => s + (l.lpr ?? 1), 0)));
      killsList.push(pp?.killed ?? 0);
      timeList.push(run.time ?? 0);
      for (const l of counted) leakedFreq.set(l.enemyKey, (leakedFreq.get(l.enemyKey) || 0) + 1);
    }

    const sorted = [...leaksList].sort((a, b) => a - b);
    const meanLeaks = leaksList.reduce((a, b) => a + b, 0) / leaksList.length;
    const meanInTotal = leaksInTotalList.reduce((a, b) => a + b, 0) / leaksInTotalList.length;
    const medianLeaks = sorted[Math.floor(sorted.length / 2)];
    const leakProb = leaksList.filter((x) => x > 0).length / leaksList.length;
    const meanKills = killsList.reduce((a, b) => a + b, 0) / killsList.length;
    const meanTime = timeList.reduce((a, b) => a + b, 0) / timeList.length;

    return {
      ...sample,
      spec: undefined, // 不在摘要里留巨型 spec
      sim: {
        seeds: opts.seeds,
        leaksList,
        meanLeaks,
        meanInTotal,
        medianLeaks,
        minLeaks: sorted[0],
        maxLeaks: sorted[sorted.length - 1],
        leakProb,
        meanLpr: lprList.reduce((a, b) => a + b, 0) / lprList.length,
        meanKills,
        meanTime,
        errors,
        crashed,
        topLeaked: [...leakedFreq.entries()].sort((a, b) => b[1] - a[1]).slice(0, 5),
      },
    };
  }));

  const simMs = performance.now() - simStart;
  for (const pool of pools.values()) await pool.close();

  const selfResults = results.filter((r) => r.isSelf);
  const teamResults = results.filter((r) => !r.isSelf);

  const selfSummary = summarizeGroup('SELF (R1-R13 Own Seat, Exact c2s:337)', selfResults);
  if (teamResults.length) {
    summarizeGroup('TEAMMATES (R1-R13 Assist-Confirmed & Clean Rounds)', teamResults);
    summarizeGroup('ALL SEATS COMBINED', results);
  }

  // 按对局汇总本机表现
  console.log('\n--- Per-Match Breakdown (SELF) ---');
  const byFile = new Map();
  for (const r of selfResults) {
    if (!byFile.has(r.file)) byFile.set(r.file, []);
    byFile.get(r.file).push(r);
  }
  for (const [f, list] of byFile) {
    const mae = list.reduce((s, r) => s + Math.abs(r.actualLeaks - r.sim.meanLeaks), 0) / list.length;
    const binOk = list.filter((r) => (r.actualLeaks > 0) === (r.sim.leakProb >= 0.5)).length;
    const ver = list[0].version, map = list[0].mapId;
    console.log(`  ${f} [${ver} ${map}] N=${list.length} BinAcc=${binOk}/${list.length} MAE=${mae.toFixed(2)}`);
  }

  // 打印所有明显偏差样本（本机优先）
  const discrepancies = selfResults
    .filter((r) => Math.abs(r.actualLeaks - r.sim.meanLeaks) >= 1 || ((r.actualLeaks > 0) !== (r.sim.leakProb >= 0.5)) || opts.verbose)
    .sort((a, b) => Math.abs(b.actualLeaks - b.sim.meanLeaks) - Math.abs(a.actualLeaks - a.sim.meanLeaks));

  console.log(`\n--- SELF Discrepancies & Notable Rounds (${discrepancies.length}/${selfResults.length}) ---`);
  for (const r of discrepancies) {
    const diff = (r.sim.meanLeaks - r.actualLeaks).toFixed(1);
    const sign = r.sim.meanLeaks >= r.actualLeaks ? '+' : '';
    const actTot = r.actualKills != null ? `${r.actualKills}+${r.actualLeaks}=${r.actualKills + r.actualLeaks}` : `?/${r.actualLeaks}`;
    console.log(`  ${r.file.slice(0, 28)} R${String(r.round).padStart(2)} | act=${r.actualLeaks} (${actTot}, sched=${r.scheduledCount}) | sim=${r.sim.meanLeaks.toFixed(1)} [${r.sim.minLeaks}..${r.sim.maxLeaks}] p=${Math.round(r.sim.leakProb * 100)}% (${sign}${diff}) | ops=${r.unitCount} band=${r.bandId}/${r.commandEffectId}${r.cmdUsesInPrep.length ? ` USED:${r.cmdUsesInPrep.join(',')}` : ''}${r.bounties.length ? ` B:${r.bounties.join(',')}` : ''}${r.choices.length ? ` C:${r.choices.length}` : ''}${r.sim.errors ? ` ERR:${r.sim.errors}` : ''}`);
    if (opts.verbose || Math.abs(r.actualLeaks - r.sim.meanLeaks) >= 2 || ((r.actualLeaks > 0) !== (r.sim.leakProb >= 0.5))) {
      console.log(`      lineup: ${r.opsSummary.join(', ')}`);
      if (r.actualLeakedEnemies?.length) console.log(`      actualLeaked: ${r.actualLeakedEnemies.join(', ')}`);
      if (r.sim.topLeaked.length) console.log(`      simTopLeaked: ${r.sim.topLeaked.map(([k, n]) => `${k}×${(n / r.sim.seeds).toFixed(1)}`).join(', ')}`);
    }
  }

  console.log(`\nElapsed: total=${((performance.now() - t0) / 1000).toFixed(2)}s, sim=${(simMs / 1000).toFixed(2)}s (${(simMs / (results.length * opts.seeds)).toFixed(1)} ms/battle wall-clock)`);

  if (opts.json) {
    fs.writeFileSync(opts.json, JSON.stringify({ opts, summary: selfSummary, skippedFiles, results }, null, 2), 'utf8');
    console.log(`Wrote JSON report to ${opts.json}`);
  }
}

main().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
