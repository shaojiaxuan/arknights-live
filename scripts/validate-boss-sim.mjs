/**
 * 离线评测原型：使用 vendor/stronghold-sim 评测 R14 / R15 Boss 战精度与性能
 *
 * 模式：
 *   - Mode S（单人基准桩）：单玩家 _s 模板 + 真实 Boss 血池上限，对齐实机战斗时长 T_real * 1.5
 *   - Mode T（全队联算）：按 s2c 302 真实分组构建双半场 + 共享 SharedBossPool，同步 30Hz 步进
 *
 * 用法（需 Node 22+，需先 npm run build）：
 *   node scripts/validate-boss-sim.mjs [--records records] [--seeds 6] [--all] [--out shots/boss-sim-validation.json]
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import {
  DIR_NAMES,
  MIN_ACTION_INTERVAL_RATIO,
  own,
  resolveSpRoot,
  versionToSpId,
  loadSimModules,
  createSpecBuilder,
  gameDataForSnapshot,
} from './sim-spec-builder.mjs';
import {
  discoverRecordFiles,
  readSimEngineMeta,
} from './sim-record-sources.mjs';

const require = createRequire(import.meta.url);
const LIVE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { readRecord } = require(path.join(LIVE_ROOT, 'dist/engine/record.js'));
const { loadChessData, resolveChessIdentity } = require(path.join(LIVE_ROOT, 'dist/engine/chess.js'));
const { resolveChessData } = require(path.join(LIVE_ROOT, 'dist/engine/version.js'));
const { LiveEngine, extractEnemyEffectTokens } = require(path.join(LIVE_ROOT, 'dist/engine/engine.js'));

const GAME_SPEED = 1.5; // 联机 Boss 战实测游戏倍速：1s 现实时间 = 1.5s 游戏内时间

function parseArgs(argv) {
  const opts = {
    recordsDir: path.join(LIVE_ROOT, 'records'),
    allSources: false,
    seeds: 6,
    includeNo300: false,
    onlyFile: '',
    outPath: path.join(LIVE_ROOT, 'shots', 'boss-sim-validation.json'),
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--records' && argv[i + 1]) opts.recordsDir = path.resolve(argv[++i]);
    else if (a === '--all-sources') opts.allSources = true;
    else if (a === '--seeds' && argv[i + 1]) opts.seeds = Math.max(1, Math.min(20, Number(argv[++i]) || 6));
    else if (a === '--all') opts.includeNo300 = true;
    else if (a === '--file' && argv[i + 1]) opts.onlyFile = argv[++i];
    else if (a === '--out' && argv[i + 1]) opts.outPath = path.resolve(argv[++i]);
  }
  return opts;
}

/** 从 LiveEngine 当前状态为指定座位提取 Boss 战快照（复用与 buildSimSnapshot 相同的字段语义，但放开 R14/R15） */
function extractSeatBossSnapshot(eng, seat, round) {
  const isSelf = seat === eng.seatUsed;
  const rawRoster = isSelf ? eng.roster : eng.teammateRosters.get(seat) ?? null;
  const rawUnits = isSelf ? eng.layout : eng.teammateUnits.get(seat) ?? [];
  if (!rawRoster || !rawRoster.chars.length) return null;

  const data = eng.data;
  const seatLoadouts = eng.playerLoadouts.get(seat) ?? [];
  const hasLoadouts = seatLoadouts.length > 0;
  const itemByEnt = new Map(rawRoster.items.map((it) => [it.entityId, it]));
  const boundItems = new Set();
  for (const c of rawRoster.chars) for (const eid of c.equips) boundItems.add(eid);
  const looseItems = rawRoster.items.filter((it) => !boundItems.has(it.entityId)).length;

  const posByEnt = new Map();
  const summons = [];
  for (const u of rawUnits) {
    if (u.f === 3) {
      if (u.x >= 2 && u.y >= 2) summons.push({ ownerUid: u.e, x: u.x, y: u.y, dir: u.d });
    } else {
      posByEnt.set(u.e, u);
    }
  }

  const board = [];
  const bench = [];
  const usedTiles = new Set();
  for (const ch of rawRoster.chars) {
    const chessId = data.charIds.get(ch.chess);
    if (!chessId) continue;
    const baseChessId = data.upgradeOf.get(chessId) ?? chessId;
    const charId = data.avatars.get(ch.chess) ?? '';
    const loadout = seatLoadouts.find((e) => e.chessId === baseChessId)
      ?? (charId ? seatLoadouts.find((e) => e.charId === charId) : undefined)
      ?? null;
    const resolved = resolveChessIdentity(data, ch.chess, loadout);
    const items = ch.equips
      .map((eid) => {
        const it = itemByEnt.get(eid);
        return it ? (data.itemIds.get(it.chess) ?? '') : '';
      })
      .filter(Boolean);
    const pos = posByEnt.get(ch.entityId);
    if (pos && pos.x >= 2 && pos.y >= 2) {
      const tk = `${pos.x},${pos.y}`;
      if (usedTiles.has(tk)) continue;
      usedTiles.add(tk);
      board.push({
        uid: ch.entityId,
        chessId,
        baseChessId,
        charId: loadout?.charId || resolved.av || charId,
        name: resolved.name,
        ...(resolved.standInFor ? { standInFor: resolved.standInFor } : {}),
        x: pos.x,
        y: pos.y,
        dir: pos.d,
        items,
        loadout: loadout ? { ...loadout, bondList: [...loadout.bondList] } : null,
      });
    } else {
      const slot = pos && pos.x < 1 ? Math.max(0, -pos.y) : bench.length;
      bench.push({
        uid: ch.entityId,
        chessId,
        baseChessId,
        charId: loadout?.charId || resolved.av || charId,
        name: resolved.name,
        ...(resolved.standInFor ? { standInFor: resolved.standInFor } : {}),
        x: pos?.x ?? 0,
        y: pos?.y ?? -slot,
        dir: 1,
        slot,
        items,
        loadout: loadout ? { ...loadout, bondList: [...loadout.bondList] } : null,
      });
    }
  }
  if (!board.length) return null;

  const bondIdByNum = new Map();
  for (const [id, def] of data.bonds.entries()) bondIdByNum.set(def.identifier, id);
  const bondRows = isSelf ? eng.bondSnapshot?.rows : eng.teammateBonds.get(seat)?.rows;
  const bonds = [];
  if (bondRows) {
    for (const row of bondRows.values()) {
      const id = bondIdByNum.get(row.identifier);
      if (!id) continue;
      bonds.push({ id, count: row.charCount, active: row.active, layers: row.stackCount });
    }
  } else {
    const viewBonds = isSelf ? eng.state.covenants : (eng.teammates.get(seat)?.covenants ?? []);
    for (const c of viewBonds) {
      bonds.push({ id: c.id, count: c.count, active: c.active, layers: c.stackCount ?? 0 });
    }
  }

  const mateView = eng.teammates.get(seat);
  const profile = eng.playerProfiles.get(seat);
  const bandId = profile?.initialBandId || null;
  const commandEffectId = isSelf ? (eng.state.command?.id ?? null) : (mateView?.command?.id ?? null);

  const matchBands = [];
  const teammateBands = [];
  const teammateDeckCarriers = [];
  const hpBySeat = new Map();
  for (const pl of eng.state.players) if (pl.hp != null) hpBySeat.set(pl.seat, pl.hp);
  for (const [s, prof] of eng.playerProfiles.entries()) {
    if (prof.initialBandId && !matchBands.includes(prof.initialBandId)) matchBands.push(prof.initialBandId);
    if (s !== seat) {
      teammateBands.push({ seat: s, bandId: prof.initialBandId || null });
      if ((hpBySeat.get(s) ?? 1) <= 0) continue;
      const mRoster = s === eng.seatUsed ? eng.roster : eng.teammateRosters.get(s);
      if (!mRoster) continue;
      const mLoadouts = eng.playerLoadouts.get(s) ?? [];
      for (const ch of mRoster.chars) {
        const cid = data.charIds.get(ch.chess);
        if (!cid) continue;
        const baseCid = data.upgradeOf.get(cid) ?? cid;
        const rawCharId = data.avatars.get(ch.chess) ?? '';
        const ld = mLoadouts.find((e) => e.chessId === baseCid)
          ?? (rawCharId ? mLoadouts.find((e) => e.charId === rawCharId) : undefined)
          ?? null;
        const charId = ld?.charId || rawCharId;
        if (charId !== 'char_4228_closur') continue;
        teammateDeckCarriers.push({
          seat: s,
          chessId: cid,
          charId,
          loadout: ld ? { ...ld, bondList: [...ld.bondList] } : null,
        });
      }
    }
  }

  const bounties = (eng.seatBounties.get(seat) ?? [])
    .filter((b) => round >= b.startRound && round <= b.untilRound)
    .map((b) => b.id);
  const extraRec = eng.seatExtraEnemies.get(seat);
  const hasExtraEnemiesSync = Boolean(extraRec && extraRec.round === round);
  const extraEnemies = hasExtraEnemiesSync ? extraRec.items.map((e) => ({ ...e })) : [];

  const selfView = eng.state.players.find((p) => p.seat === seat);
  const cmdUses = isSelf
    ? (eng.roundCmdUses || []).filter((u) => u.round === round).map((u) => ({ ...u }))
    : [];

  return {
    gameVersion: eng.state.gameVersion,
    modeId: eng.state.modeId || 'mode_multi_abyss',
    mapId: eng.state.mapId,
    round,
    seat,
    isSelf,
    hasLoadouts,
    hp: selfView?.hp ?? 10,
    shopLevel: isSelf ? (eng.state.shopLevel || 1) : (mateView?.shopLevel || 1),
    funds: isSelf ? (eng.state.gold || 0) : (mateView?.gold || 0),
    looseItems,
    board,
    bench,
    summons,
    bonds,
    bandId,
    commandEffectId,
    cmdUses,
    pickedBuffChoices: (eng.pickedBuffChoices || []).map((c) => ({ ...c })),
    matchBands,
    teammateBands,
    teammateDeckCarriers,
    bounties,
    hasExtraEnemiesSync,
    extraEnemies,
    roundStats: {},
  };
}

/** 构建单个玩家的 PlayerBattleInput（与 sim-spec-builder 保持 100% 干员/装备/盟约/机变对齐） */
function buildBossPlayerInput(snapshot, ctx, mods, builder, { side, colOffset, kind, lpForBoss }) {
  const { raw, ds } = ctx;
  const { gd } = builder.getGameData(ctx, snapshot.modeId);
  const stage = own(raw.stages, snapshot.mapId);
  const units = [];
  const bench = [];
  const ownerDefs = new Map();
  const unitMetaByUid = new Map();
  const usedTiles = new Set();

  const pieceBonds = (rec, items) => {
    const bonds = Array.isArray(rec?.bonds) ? rec.bonds.slice() : [];
    for (const id of mods.grantedBondsByMorph(items, (itemId) => own(raw.items, itemId))) {
      if (!bonds.includes(id)) bonds.push(id);
    }
    return bonds;
  };

  for (const u of snapshot.board || []) {
    const built = builder.buildUnitLoadoutFields(u, raw, ds, snapshot.hasLoadouts);
    if (!built) continue;
    const items = (u.items || []).filter((id) => own(raw.items, id)?.itemType === 'EQUIP');
    const row = u.x + 7;
    const col = u.y;
    const tk = `${row},${col}`;
    if (usedTiles.has(tk)) continue;
    usedTiles.add(tk);
    units.push({
      uid: u.uid,
      kind: 'chess',
      chessId: u.chessId,
      row,
      col,
      dir: DIR_NAMES[u.dir] || 'RIGHT',
      items,
      ...built.fields,
    });
    ownerDefs.set(u.uid, { chessId: u.chessId, def: built.def, fields: built.fields });
    const resolvedName = (built.fields.standIn || built.fields.diy)
      ? (built.def.name || u.name || u.chessId)
      : (u.name || built.def.name || u.chessId);
    unitMetaByUid.set(u.uid, {
      uid: u.uid,
      seat: snapshot.seat,
      chessId: u.chessId,
      charId: built.def.charId || u.charId || '',
      name: resolvedName,
      elite: u.chessId.endsWith('_b'),
    });
  }

  for (const u of snapshot.bench || []) {
    const built = builder.buildUnitLoadoutFields(u, raw, ds, snapshot.hasLoadouts);
    if (!built) continue;
    const items = (u.items || []).filter((id) => own(raw.items, id)?.itemType === 'EQUIP');
    bench.push({
      uid: u.uid,
      kind: 'chess',
      chessId: u.chessId,
      idx: u.slot ?? bench.length,
      dir: 'RIGHT',
      items,
      bonds: pieceBonds(built.def.raw, items),
      ...built.fields,
    });
  }

  let tokenUid = 900000 + snapshot.seat * 1000;
  const tokenPlacedByOwner = new Map();
  for (const su of snapshot.summons || []) {
    const owner = ownerDefs.get(su.ownerUid);
    if (!owner) continue;
    const row = su.x + 7;
    const col = su.y;
    const tk = `${row},${col}`;
    if (usedTiles.has(tk)) continue;
    const ownerGd = owner.fields.diy ? mods.diyGameData(gd, new Map([[owner.chessId, owner.def.raw]])) : gd;
    const avail = owner.fields.standIn ? [] : ownerGd.placeableTokens(owner.chessId, owner.def.loadout);
    if (!avail.length) continue;
    const usedMap = tokenPlacedByOwner.get(su.ownerUid) || new Map();
    const slot = avail.find((t) => (usedMap.get(t.tokenId) || 0) < (t.count || 1)) || avail[0];
    usedMap.set(slot.tokenId, (usedMap.get(slot.tokenId) || 0) + 1);
    tokenPlacedByOwner.set(su.ownerUid, usedMap);
    usedTiles.add(tk);
    units.push({
      uid: ++tokenUid,
      kind: 'token',
      tokenId: slot.tokenId,
      ownerUid: su.ownerUid,
      row,
      col,
      dir: DIR_NAMES[su.dir] || 'RIGHT',
    });
  }

  const bonds = {};
  for (const row of snapshot.bonds || []) {
    const spBond = own(raw.bonds, row.id);
    if (!spBond) continue;
    let tier = 0;
    if (row.active) {
      const ths = spBond.thresholds || [];
      if (spBond.thresholdTemplate === 'count_threshold_downward' || spBond.mode === 'below' || spBond.activeType === 'BELOW') {
        tier = 1;
      } else {
        for (let k = ths.length - 1; k >= 0; k--) {
          if (row.count >= ths[k]) { tier = k + 1; break; }
        }
        if (tier === 0) tier = 1;
      }
    }
    bonds[row.id] = { count: row.count, active: row.active, tier, layers: row.layers };
  }

  const cmdFields = builder.resolveCommandFields(raw, snapshot.bandId, snapshot.commandEffectId);
  const commandMarks = [];
  if (snapshot.isSelf && snapshot.cmdUses?.length) {
    const allSkills = Object.values(raw.bands || {}).flatMap((b) => b.skills || []);
    let markSeq = 0;
    for (const use of snapshot.cmdUses) {
      const sk = allSkills.find((s) => s.effectId === use.id);
      if (!sk?.buffs?.length) continue;
      for (const b of sk.buffs) {
        if (b?.key !== 'skill_mark_char_inst_tag' || !b.bbStr?.tag || !use.targetEntityId) continue;
        const tag = b.bbStr.tag;
        const targetUnit = units.find((u) => u.kind === 'chess' && u.uid === use.targetEntityId);
        const tagEff = own(raw.effects, tag);
        let handledUpgrade = false;
        for (const tb2 of tagEff?.buffs || []) {
          if (tb2?.key === 'auto_chess_battle_chess_upgrade' && targetUnit) {
            const goldId = gd.goldenIdOf(targetUnit.chessId);
            if (goldId && goldId !== targetUnit.chessId) {
              const orig = (snapshot.board || []).find((x) => x.uid === targetUnit.uid);
              const builtGold = orig ? builder.buildUnitLoadoutFields({ ...orig, chessId: goldId }, raw, ds, snapshot.hasLoadouts) : null;
              if (builtGold) {
                targetUnit.chessId = goldId;
                delete targetUnit.skillIndex;
                delete targetUnit.moduleId;
                delete targetUnit.standIn;
                delete targetUnit.diy;
                Object.assign(targetUnit, builtGold.fields);
                const meta = unitMetaByUid.get(targetUnit.uid);
                if (meta) { meta.chessId = goldId; meta.elite = true; }
              }
            }
            handledUpgrade = true;
          }
        }
        if (!handledUpgrade && targetUnit) {
          commandMarks.push({ id: `cmdmark-${++markSeq}`, uid: use.targetEntityId, tag, round: snapshot.round });
        }
      }
    }
  }

  const handUnits = bench.length + (snapshot.looseItems || 0);
  const deviceOverrides = {};
  if (cmdFields.bandId && own(raw.bands, cmdFields.bandId) && stage) {
    for (const [alias, active] of Object.entries(mods.mapAliases(raw.bands[cmdFields.bandId]))) {
      if (stage.devices?.some((d) => d.alias === alias)) deviceOverrides[alias] = !!active;
    }
  }
  const tacticCards = raw.choices?.cards?.tactic || [];
  const playerEffects = [];
  let choiceIdx = 0;
  for (const picked of snapshot.pickedBuffChoices || []) {
    const card = tacticCards.find((c) => c.effectId === picked.id);
    if (!card?.team && picked.seat !== snapshot.seat) continue;
    const effect = own(raw.effects, picked.id);
    if (!effect || !mods.hasBattlePart(effect)) continue;
    if (stage) {
      for (const [alias, active] of Object.entries(mods.mapAliases(effect))) {
        if (stage.devices?.some((d) => d.alias === alias)) deviceOverrides[alias] = !!active;
      }
    }
    playerEffects.push({
      id: `choice:${picked.id}#${choiceIdx++}`,
      key: `choice:${picked.id}`,
      data: { effectId: picked.id },
      params: { prepOk: mods.benchGate(mods.gateOf(effect), handUnits) },
    });
  }

  const handPieces = bench.map((u) => ({
    slot: u.idx,
    id: u.chessId,
    bonds: u.bonds,
    uid: u.uid,
    position: raw.chess[u.chessId]?.position ? String(raw.chess[u.chessId].position).toUpperCase() : null,
  }));
  const deckCarriers = [];
  for (const c of snapshot.teammateDeckCarriers || []) {
    const built = builder.buildUnitLoadoutFields(c, raw, ds, snapshot.hasLoadouts);
    if (!built) continue;
    deckCarriers.push({ chessId: c.chessId, ...built.fields });
  }

  const activeBounties = (snapshot.hasExtraEnemiesSync ? snapshot.extraEnemies : [])
    .filter((e) => gd.enemy(e.id))
    .map((e, i) => ({
      id: `extra-${e.effectInstId || i}`,
      card: { enemyKey: e.id, count: Math.max(1, e.count || 1), coin: Math.max(0, e.reward || 0), payout: 'kill' },
    }));

  const playerId = `seat-${snapshot.seat}`;
  return {
    playerId,
    activeBounties,
    unitMetaByUid,
    input: {
      playerId,
      seat: side === 'R' ? 1 : 0,
      side,
      colOffset,
      coords: 'board',
      lpForBoss,
      units,
      bonds,
      ...cmdFields,
      ...(commandMarks.length ? { commandMarks } : {}),
      ...(bench.length ? { bench } : {}),
      playerEffects,
      deviceOverrides,
      contentInfo: {
        round: snapshot.round,
        kind,
        shopLevel: snapshot.shopLevel || 1,
        funds: snapshot.funds || 0,
        handUnits,
        handChess: bench.length,
        ...(handPieces.length ? { handPieces } : {}),
        ...(deckCarriers.length ? { deckCarriers } : {}),
        roundStats: {},
        matchBands: snapshot.matchBands || [],
        teammates: (snapshot.teammateBands || []).map((t) => ({ playerId: `seat-${t.seat}`, bandId: t.bandId })),
      },
    },
  };
}

/** 当中途录包缺 s2c 300 导致 mapId 为 null 时，按地块真实可部署属性反推匹配度最高的官方地图 */
function inferStageId(seatSnaps, raw) {
  const stages = Object.entries(raw.stages || {}).filter(([id, st]) => id.startsWith('act3autochess_m') && Array.isArray(st?.rows));
  if (!stages.length) return 'act3autochess_m01';
  // 与 server/sim/grid.js DEFAULT_LEGEND 对齐：r/b/m/g/i/z/w 为 LOW+ALL，h 为 HIGH+RANGED，#/X/R/f/p/S/E/d 为不可部署
  const BUILD_ALL = new Set(['r', 'b', 'm', 'g', 'i', 'z', 'w']);
  const BUILD_RANGED = new Set(['h']);
  let bestId = stages[0][0];
  let bestScore = -Infinity;
  for (const [sid, st] of stages) {
    let score = 0;
    const legend = st.legend || {};
    for (const ss of seatSnaps.values()) {
      for (const u of ss.board || []) {
        const ch = own(raw.chess, u.chessId);
        const pos = ch?.position ? String(ch.position).toUpperCase() : null;
        if (!pos) continue;
        const rowStr = st.rows[u.x + 7];
        const tile = rowStr ? rowStr[u.y] : null;
        if (!tile) { score -= 100; continue; }
        const leg = legend[tile];
        const build = leg?.build ?? (BUILD_ALL.has(tile) ? 'ALL' : (BUILD_RANGED.has(tile) ? 'RANGED' : 'NONE'));
        if (build === 'NONE') {
          score -= 100;
        } else if (pos === 'MELEE') {
          score += build === 'ALL' ? 2 : -100;
        } else if (pos === 'RANGED') {
          score += build === 'RANGED' ? 3 : 2;
        }
      }
    }
    // 同分时优先无特殊减益地形的常规图（m01/m02/m03），避免无依据误选 m06 沼泽 / m09 隐匿草丛
    if (sid === 'act3autochess_m01') score += 0.3;
    else if (sid === 'act3autochess_m02' || sid === 'act3autochess_m03') score += 0.2;
    if (score > bestScore) { bestScore = score; bestId = sid; }
  }
  return bestId;
}

/** 基于 Boss 模板 + s2c 302 真实护卫列表（若有）构建刷怪表 */
function buildBossFieldWave(gd, mods, { round, bossId, solo, groupNum, bossEnemies, seed }) {
  const rc = gd.roundCfg(round);
  const map = rc?.bossTemplates || {};
  let templateId = typeof map[bossId] === 'string' ? map[bossId] : Object.values(map).find((v) => typeof v === 'string');
  if (templateId && solo && !/_s$/.test(templateId) && gd.wave(`${templateId}_s`)) templateId = `${templateId}_s`;
  if (templateId && !solo && /_s$/.test(templateId) && gd.wave(templateId.replace(/_s$/, ''))) templateId = templateId.replace(/_s$/, '');
  const tpl = templateId ? gd.wave(templateId) : null;
  if (!tpl) throw new Error(`缺少 Boss 模板: ${bossId} R${round} solo=${solo}`);

  const scale = gd.enemyScale(round);
  const groupEnemies = (bossEnemies || []).filter((e) => (groupNum == null || e.group === groupNum) && e.actionIndex != null);
  const byAction = new Map();
  for (const e of groupEnemies) {
    if (!byAction.has(e.actionIndex)) byAction.set(e.actionIndex, []);
    byAction.get(e.actionIndex).push(e);
  }

  // 若 302 含确切 escort actionIndex 且不是 solo 映射（pair 模板 actionIndex 与 302 一一对应）
  if (!solo && byAction.size > 0) {
    const spawns = [];
    const actions = [];
    const routes = Array.isArray(tpl.routes) ? tpl.routes : [];
    for (let i = 0; i < (tpl.spawns || []).length; i++) {
      const s = tpl.spawns[i];
      if (!s || (s.action && String(s.action).toUpperCase() !== 'SPAWN')) continue;
      const tag = s.tag ?? null;
      const isBoss = tag === 'boss';
      const isPart = tag === 'part';
      const n = Math.max(1, Math.min(50, Number.isInteger(s.count) ? s.count : 1));
      const interval = Math.max(0, Number(s.interval) || 0);
      const time = Math.max(0, Number(s.time) || 0);
      const routeIndex = Number.isInteger(s.routeIndex) ? s.routeIndex : 0;
      const win = n * interval;
      const matched = byAction.get(i);
      if (!isBoss && !isPart && matched && matched.length > 0) {
        const totalCnt = matched.reduce((acc, x) => acc + (x.count || 1), 0);
        const step = totalCnt > 1 ? Math.max(win / totalCnt, MIN_ACTION_INTERVAL_RATIO * win) : 0;
        let offset = 0;
        for (const item of matched) {
          if (!gd.enemy(item.id)) continue;
          const cnt = Math.max(1, item.count || 1);
          const slot = s.slot || mods.classOf(gd, item.id);
          spawns.push({
            time: time + offset * step,
            enemyKey: item.id,
            routeIndex,
            count: cnt,
            interval: cnt > 1 ? step : 0,
            mods: { ...mods.roundMods(scale, false), slot },
            actionIndex: i,
          });
          offset += cnt;
        }
        actions.push({ index: i, key: matched[0].id, tplKey: s.key ?? s.enemyKey, slot: s.slot ?? null, time, count: totalCnt, tplCount: n, window: win, routeIndex, valid: true, server: !s.group });
      } else {
        const key = s.key ?? s.enemyKey;
        if (!key || !gd.enemy(key)) continue;
        const slot = s.slot || mods.classOf(gd, key);
        const spec = {
          time,
          enemyKey: key,
          routeIndex,
          count: n,
          interval: n > 1 ? interval : 0,
          mods: { ...mods.roundMods(scale, isBoss), slot },
          actionIndex: i,
        };
        if (tag) spec.tag = tag;
        if (s.unharmful || isPart) spec.countInTotal = false;
        spawns.push(spec);
        actions.push({ index: i, key, tplKey: key, slot: s.slot ?? null, time, count: n, tplCount: n, window: win, routeIndex, valid: true, server: !isBoss && !s.group });
      }
    }
    return { templateId, spawns, routes, extraRoutes: tpl.extraRoutes || [], overrides: tpl.overrides || {}, actions };
  }

  // Fallback：使用官方 buildBossWave（solo 模板或无 302 escort 时）
  const rng = mods.createRng(seed);
  return mods.buildBossWave(gd, rng, [], round, { bossId, solo });
}

function attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts, firstHitRef = null) {
  const resolveOp = (credit) => {
    let u = credit;
    for (let i = 0; i < 4 && u && u.kind === 'token' && u.ownerUnit; i++) u = u.ownerUnit;
    if (!u || u.kind !== 'op') return null;
    return u;
  };
  battle.on('hpChanged', (ev) => {
    if (!ev || !ev.target || !ev.target.isBoss || !(ev.hpRemoved > 0)) return;
    if (firstHitRef && battle.time < firstHitRef.minGameSec) firstHitRef.minGameSec = battle.time;
    const op = resolveOp(ev.credit);
    if (!op) return;
    const key = `${op.ownerId}:${op.uid}`;
    let b = hitBuckets.get(key);
    if (!b) { b = { ownerId: op.ownerId, uid: op.uid, hits: [], times: [], total: 0 }; hitBuckets.set(key, b); }
    const val = Math.round(ev.amount);
    if (val > 0) {
      b.hits.push(val);
      b.times.push(battle.time);
    }
    b.total += ev.hpRemoved;
  }, { priority: -900, owner: 'val' });

  battle.on('death', (ev) => {
    const u = ev?.unit;
    if (!u || u.side !== 'ally' || u.kind !== 'op') return;
    const key = `${u.ownerId}:${u.uid}`;
    deathCounts.set(key, (deathCounts.get(key) || 0) + 1);
  }, { priority: -900, owner: 'val' });

  const origFx = battle.fx.bind(battle);
  battle.fx = (type, payload) => {
    if (type === 'hitCap') hitCapCounts.total++;
    return origFx(type, payload);
  };
}

function summarizeSimHits(bucket) {
  if (!bucket || !bucket.hits.length) return { hitCount: 0, total: bucket?.total || 0, topHits: [], intervalSec: null };
  const freq = new Map();
  for (const h of bucket.hits) freq.set(h, (freq.get(h) || 0) + 1);
  const topHits = [...freq.entries()].map(([damage, count]) => ({ damage, count }))
    .sort((a, b) => b.count - a.count || b.damage - a.damage).slice(0, 6);
  const uniqT = [];
  for (const t of bucket.times) {
    if (!uniqT.length || t - uniqT[uniqT.length - 1] > 0.04) uniqT.push(t);
  }
  const diffs = [];
  for (let i = 1; i < uniqT.length; i++) {
    const d = uniqT[i] - uniqT[i - 1];
    if (d > 0.04 && d <= 3.75) diffs.push(d);
  }
  const intervalSec = diffs.length >= 3 ? Number((diffs.reduce((a, b) => a + b, 0) / diffs.length).toFixed(3)) : null;
  return { hitCount: bucket.hits.length, total: Math.round(bucket.total), topHits, intervalSec };
}

function analyzeRealHits(events) {
  const sorted = [...events].sort((a, b) => a.seq - b.seq);
  const totalDamage = sorted.reduce((s, e) => s + e.damage, 0);
  const freq = new Map();
  for (const e of sorted) freq.set(e.damage, (freq.get(e.damage) || 0) + 1);
  const topHits = [...freq.entries()].map(([damage, count]) => ({ damage, count }))
    .sort((a, b) => b.count - a.count || b.damage - a.damage).slice(0, 6);
  const modeDmg = topHits[0]?.damage;
  const modeSeqs = [...new Set(sorted.filter((e) => e.damage === modeDmg).map((e) => e.seq))].sort((a, b) => a - b);
  const diffs = [];
  for (let i = 1; i < modeSeqs.length; i++) {
    const d = modeSeqs[i] - modeSeqs[i - 1];
    if (d > 0 && d <= 25) diffs.push((d / 10) * GAME_SPEED);
  }
  const intervalSec = diffs.length >= 3 ? Number((diffs.reduce((a, b) => a + b, 0) / diffs.length).toFixed(3)) : null;
  return { hitCount: sorted.length, totalDamage, topHits, intervalSec };
}

function statsOf(arr) {
  const clean = arr.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
  if (!clean.length) return { n: 0, median: null, p90: null, mean: null };
  return {
    n: clean.length,
    median: Number(clean[Math.floor(clean.length * 0.5)].toFixed(2)),
    p90: Number(clean[Math.min(clean.length - 1, Math.floor(clean.length * 0.9))].toFixed(2)),
    mean: Number((clean.reduce((a, b) => a + b, 0) / clean.length).toFixed(2)),
  };
}

function spearman(xs, ys) {
  if (xs.length < 3) return null;
  const rank = (arr) => {
    const idx = arr.map((v, i) => ({ v, i })).sort((a, b) => b.v - a.v);
    const out = new Array(arr.length);
    for (let k = 0; k < idx.length; k++) out[idx[k].i] = k + 1;
    return out;
  };
  const rx = rank(xs), ry = rank(ys);
  const n = xs.length;
  let d2 = 0;
  for (let i = 0; i < n; i++) d2 += (rx[i] - ry[i]) ** 2;
  return Number((1 - (6 * d2) / (n * (n * n - 1))).toFixed(3));
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const spRoot = resolveSpRoot();
  const spUrl = (rel) => pathToFileURL(path.join(spRoot, rel)).href;
  const baseMods = await loadSimModules(spRoot);
  const [wavesMod, faMod, rngMod] = await Promise.all([
    import(spUrl('server/match/waves.js')),
    import(spUrl('server/match/finalAssault.js')),
    import(spUrl('server/sim/rng.js')),
  ]);
  const mods = {
    ...baseMods,
    buildBossWave: wavesMod.buildBossWave,
    bossFieldSpawns: wavesMod.bossFieldSpawns,
    SharedBossPool: faMod.SharedBossPool,
    bossLayerGainsEnabled: faMod.bossLayerGainsEnabled,
    createRng: rngMod.createRng,
  };
  const builder = createSpecBuilder(mods);

  const ctxByVer = new Map();
  const getCtx = (ver) => {
    const spVer = versionToSpId(ver);
    let ctx = ctxByVer.get(spVer);
    if (!ctx) {
      const raw = mods.getVersionData(spVer);
      mods.setData(raw);
      mods.setGameData(raw);
      ctx = { spVersion: spVer, raw, ds: new mods.DataSource(raw), gds: new Map() };
      ctxByVer.set(spVer, ctx);
    } else {
      mods.setData(ctx.raw);
      mods.setGameData(ctx.raw);
    }
    return ctx;
  };

  const baseChess = loadChessData(LIVE_ROOT);
  const discovered = discoverRecordFiles({
    targets: opts.allSources ? [] : [opts.recordsDir],
    allSources: opts.allSources,
    onlyFile: opts.onlyFile,
    liveRoot: LIVE_ROOT,
  });

  const fightReports = [];
  const allOpRowsS = [];
  const allOpRowsT = [];
  const perfStats = { modeSRuns: 0, modeSMs: 0, modeTRuns: 0, modeTMs: 0 };

  for (const item of discovered) {
    const file = item.file;
    const recPath = item.filePath;
    const rec = readRecord(recPath);
    const has300 = rec.frames.some((fr) => fr.msg === 300);
    if (!opts.includeNo300 && !has300) continue;

    const chess = resolveChessData(baseChess, rec);
    const eng = new LiveEngine(chess, rec.header.seat, true);
    const bossStarts = new Map(); // round -> { snap, seatSnaps, bossEnemies, groups }

    for (const fr of rec.frames) {
      eng.push(fr);
      if (fr.dir === 's2c' && fr.msg === 302 && (fr.data[2] === 14 || fr.data[2] === 15) && fr.data[1] === 6) {
        const round = fr.data[2];
        const snap = eng.snapshot();
        const prev = bossStarts.get(round);
        if (!prev || (!prev.bossEnemies.length && snap.boss?.enemies?.length)) {
          const seatSnaps = new Map();
          const allSeats = new Set((snap.boss?.groups || []).flatMap((g) => g.seats));
          for (const seat of allSeats) {
            const ss = extractSeatBossSnapshot(eng, seat, round);
            if (ss) seatSnaps.set(seat, ss);
          }
          bossStarts.set(round, {
            round,
            enemyEffects: extractEnemyEffectTokens(fr.data),
            gameVersion: snap.gameVersion,
            modeId: snap.modeId,
            mapId: snap.mapId,
            bossId: snap.boss?.id,
            bossName: snap.boss?.name,
            hidden: !!snap.boss?.hidden,
            groups: snap.boss?.groups || [],
            bossEnemies: snap.boss?.enemies || [],
            seatSnaps,
          });
        }
      }
    }

    const finalSnap = eng.snapshot();
    const dmgLines = eng.damageLog().trim().split('\n').slice(1).map((l) => JSON.parse(l));

    for (const r of finalSnap.damage) {
      const bs = bossStarts.get(r.round);
      if (!bs || !bs.bossId || !bs.seatSnaps.size) continue;

      const ctx = getCtx(bs.gameVersion);
      const { gd: base, modeId } = builder.getGameData(ctx, bs.modeId || 'mode_multi_abyss');
      const { gd } = gameDataForSnapshot(bs, base, ctx.raw.effects, modeId, ctx.spVersion);
      const effectiveMapId = (bs.mapId && own(ctx.raw.stages, bs.mapId)) ? bs.mapId : inferStageId(bs.seatSnaps, ctx.raw);
      const fightDurWallSec = r.startedAt != null && r.endedAt != null ? Number(((r.endedAt - r.startedAt) / 1000).toFixed(2)) : 60;
      const fightDurGameSec = Number((fightDurWallSec * GAME_SPEED).toFixed(2));
      const bossMaxHp = r.bossMaxHp || 15000000;
      const kind = bs.hidden ? 'hidden' : 'boss';
      const teamLp = [...bs.seatSnaps.values()].reduce((acc, s) => acc + Math.max(0, s.hp || 10), 0) || 40;

      // 真值：按 (seat, attackerEntityId) 汇总 source=1，同时统计全来源 (含 src0 无源传导/宿主归因) 与首击 seq
      const realBySeatOp = new Map();
      const realAllSourcesBySeat = new Map();
      let minRealSeq = Infinity;
      for (const ev of dmgLines) {
        if (ev.round !== r.round || ev.seat == null) continue;
        if (typeof ev.seq === 'number' && ev.seq > 0 && ev.seq < minRealSeq) minRealSeq = ev.seq;
        realAllSourcesBySeat.set(ev.seat, (realAllSourcesBySeat.get(ev.seat) || 0) + ev.damage);
        if (ev.source !== 1) continue;
        const k = `seat-${ev.seat}:${ev.attacker}`;
        if (!realBySeatOp.has(k)) realBySeatOp.set(k, []);
        realBySeatOp.get(k).push(ev);
      }
      const realFirstHitWallSec = Number.isFinite(minRealSeq) ? Number((minRealSeq / 10).toFixed(2)) : null;
      const realOpStats = new Map();
      for (const [k, evs] of realBySeatOp) realOpStats.set(k, analyzeRealHits(evs));

      const realPlayerTotals = {};
      for (const pl of r.players || []) {
        const opSource1Sum = [...realBySeatOp.entries()]
          .filter(([k]) => k.startsWith(`seat-${pl.seat}:`))
          .reduce((s, [, evs]) => s + evs.reduce((a, e) => a + e.damage, 0), 0);
        const all341Sum = realAllSourcesBySeat.get(pl.seat) || 0;
        const src0Sum = Math.max(0, all341Sum - opSource1Sum);
        realPlayerTotals[pl.seat] = {
          seat: pl.seat,
          total: pl.damage ?? 0,
          reported: all341Sum || (pl.source === 'reported' ? (pl.damage ?? 0) : 0),
          source: pl.source,
          opSource1Sum,
          src0Sum,
        };
      }

      // 构建有 c2s 341 覆盖的座位列表（用于 Mode S）
      const seatsWith341 = new Set([...realBySeatOp.keys()].map((k) => Number(k.split(':')[0].replace('seat-', ''))));

      // ==================== MODE S: 单人基准桩（对齐 T_real_game） ====================
      const modeSSeatAgg = {};
      for (const seat of seatsWith341) {
        const ss = bs.seatSnaps.get(seat);
        if (!ss) continue;
        const opTotalsRuns = new Map();
        const opDeathsRuns = new Map();
        const opHitsSample = new Map(); // seed 1 的逐击样本用于 L1/L2
        const playerTotals = [];
        let simErrors = 0;
        let hitCaps = 0;
        let unitMetaMap = null;

        for (let sIdx = 0; sIdx < opts.seeds; sIdx++) {
          const seed = 1001 + sIdx * 97;
          const built = buildBossPlayerInput(ss, ctx, mods, builder, { side: 'L', colOffset: 0, kind, lpForBoss: teamLp });
          if (!unitMetaMap) unitMetaMap = built.unitMetaByUid;
          const wave = buildBossFieldWave(gd, mods, { round: r.round, bossId: bs.bossId, solo: true, groupNum: null, bossEnemies: [], seed });
          const spawns = built.activeBounties.length
            ? mods.withBounties(gd, r.round, wave, built.activeBounties, built.playerId, { side: 'L' })
            : wave.spawns.map((sp) => ({ ...sp, mods: sp.mods ? { ...sp.mods } : undefined }));
          const spec = mods.buildBattleSpec({
            battleId: `bossS:${file.slice(0, 19)}:R${r.round}:S${seat}:${seed}`,
            fieldId: 'b1',
            kind,
            seed,
            modeId,
            round: r.round,
            stageId: effectiveMapId,
            rect: { ...mods.GEO.BOSS_RECT },
            timeLimit: Infinity,
            players: [built.input],
            spawns,
            routes: wave.routes,
            flags: { layerGainsEnabled: mods.bossLayerGainsEnabled(gd), ...gd.dp, enemyScale: gd.enemyScale(r.round) },
            enemyOverrides: wave.overrides,
            waveId: wave.templateId,
            bossId: bs.bossId,
            boss: { poolHp: bossMaxHp, poolMax: bossMaxHp },
            content: 'full',
            version: ctx.spVersion,
          });
          const pool = new mods.SharedBossPool(bossMaxHp);
          const battle = mods.createBattleFromSpec(spec, ctx.ds, { sharedBoss: pool, recordEvents: false, quiet: true });
          const hitBuckets = new Map();
          const deathCounts = new Map();
          const hitCapCounts = { total: 0 };
          attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts);

          const t0 = performance.now();
          while (!battle.finished && battle.time < fightDurGameSec) battle.step();
          const dtMs = performance.now() - t0;
          perfStats.modeSRuns++;
          perfStats.modeSMs += dtMs;

          simErrors += battle.errorCount || 0;
          hitCaps += hitCapCounts.total;
          playerTotals.push(Math.round(pool.byPlayer.get(built.playerId) || 0));

          for (const row of battle.leaderHits()) {
            const k = `${row.pid}:${row.uid}`;
            if (!opTotalsRuns.has(k)) opTotalsRuns.set(k, []);
            opTotalsRuns.get(k).push(row.dmg);
          }
          for (const [k, d] of deathCounts) {
            opDeathsRuns.set(k, (opDeathsRuns.get(k) || 0) + d);
          }
          if (sIdx === 0) {
            for (const [k, b] of hitBuckets) opHitsSample.set(k, summarizeSimHits(b));
          }
        }

        const meanPlayerTotal = Math.round(playerTotals.reduce((a, b) => a + b, 0) / playerTotals.length);
        const ops = [];
        for (const [uid, meta] of unitMetaMap || []) {
          const k = `seat-${seat}:${uid}`;
          const arr = opTotalsRuns.get(k) || [];
          const meanSimDmg = arr.length ? Math.round(arr.reduce((a, b) => a + b, 0) / opts.seeds) : 0;
          const real = realOpStats.get(k) || null;
          const sHit = opHitsSample.get(k) || null;
          const avgDeaths = Number(((opDeathsRuns.get(k) || 0) / opts.seeds).toFixed(2));
          let l1PrimaryAbsErr = null, l1BestAbsErr = null, l2AbsErr = null, l3ErrPct = null, l3AbsErr = null;
          if (real && real.hitCount >= 15 && sHit?.topHits?.length) {
            const realMode = real.topHits[0].damage;
            const simCands = sHit.topHits.map((x) => x.damage);
            l1PrimaryAbsErr = Number((Math.min(...simCands.map((v) => Math.abs(v - realMode) / realMode * 100))).toFixed(2));
            let best = Infinity;
            for (const rh of real.topHits.slice(0, 4)) {
              for (const sh of simCands) best = Math.min(best, Math.abs(sh - rh.damage) / rh.damage * 100);
            }
            l1BestAbsErr = Number(best.toFixed(2));
            if (real.intervalSec && sHit.intervalSec) {
              l2AbsErr = Number((Math.abs(sHit.intervalSec - real.intervalSec) / real.intervalSec * 100).toFixed(2));
            }
          }
          if (real && real.totalDamage > 0) {
            l3ErrPct = Number(((meanSimDmg - real.totalDamage) / real.totalDamage * 100).toFixed(2));
            l3AbsErr = Number(Math.abs(l3ErrPct).toFixed(2));
          }
          const opRow = {
            fightKey: `${file.slice(0, 19)}_R${r.round}`,
            round: r.round,
            gameVersion: bs.gameVersion,
            has300,
            bossId: bs.bossId,
            bossName: bs.bossName,
            hidden: bs.hidden,
            seat,
            uid,
            charId: meta.charId,
            name: meta.name + (meta.elite ? '★' : ''),
            realHitCount: real?.hitCount || 0,
            realTotal: real?.totalDamage || 0,
            simTotal: meanSimDmg,
            realTopHit: real?.topHits?.[0]?.damage || null,
            simTopHit: sHit?.topHits?.[0]?.damage || null,
            realInterval: real?.intervalSec || null,
            simInterval: sHit?.intervalSec || null,
            l1PrimaryAbsErr,
            l1BestAbsErr,
            l2AbsErr,
            l3ErrPct,
            l3AbsErr,
            avgDeaths,
          };
          ops.push(opRow);
          if (real && real.hitCount >= 15) allOpRowsS.push(opRow);
        }
        modeSSeatAgg[seat] = {
          seat,
          meanPlayerTotal,
          minPlayerTotal: Math.min(...playerTotals),
          maxPlayerTotal: Math.max(...playerTotals),
          simErrors,
          hitCaps: Number((hitCaps / opts.seeds).toFixed(1)),
          ops,
        };
      }

      // ==================== MODE T: 全队共享血池双半场联算 ====================
      const teamKillWallSecs = [];
      const teamFirstHitWallSecs = [];
      const teamEndedReasons = [];
      const playerFullRuns = new Map(); // seat -> number[]
      const playerAtTRealRuns = new Map(); // seat -> number[]
      const opFullRunsT = new Map(); // seat-X:uid -> number[]
      const opAtTRealRunsT = new Map();
      const opDeathsRunsT = new Map();
      const opHitsSampleT = new Map();
      const allUnitMetaT = new Map();
      let simErrorsT = 0;
      let hitCapsT = 0;

      for (let sIdx = 0; sIdx < opts.seeds; sIdx++) {
        const seedBase = 2003 + sIdx * 131;
        const pool = new mods.SharedBossPool(bossMaxHp);
        const battles = [];
        const hitBuckets = new Map();
        const deathCounts = new Map();
        const hitCapCounts = { total: 0 };
        const firstHitRef = { minGameSec: Infinity };

        for (let gi = 0; gi < bs.groups.length; gi++) {
          const g = bs.groups[gi];
          const validSeats = g.seats.filter((seat) => bs.seatSnaps.has(seat));
          if (!validSeats.length) continue;
          const solo = validSeats.length === 1;
          const wave = buildBossFieldWave(gd, mods, {
            round: r.round,
            bossId: bs.bossId,
            solo,
            groupNum: g.group,
            bossEnemies: bs.bossEnemies,
            seed: seedBase + gi * 17,
          });
          const builtPlayers = validSeats.map((seat, j) => {
            const b = buildBossPlayerInput(bs.seatSnaps.get(seat), ctx, mods, builder, {
              side: j === 0 ? 'L' : 'R',
              colOffset: j === 0 ? 0 : 8,
              kind,
              lpForBoss: teamLp,
            });
            for (const [uid, meta] of b.unitMetaByUid) allUnitMetaT.set(`seat-${seat}:${uid}`, meta);
            return b;
          });
          const fakePs = builtPlayers.map((b) => ({ playerId: b.playerId, bounties: b.activeBounties }));
          const spawns = mods.bossFieldSpawns(gd, r.round, wave, fakePs);
          const spec = mods.buildBattleSpec({
            battleId: `bossT:${file.slice(0, 19)}:R${r.round}:b${gi + 1}:${seedBase}`,
            fieldId: `b${gi + 1}`,
            kind,
            seed: seedBase + gi * 31,
            modeId,
            round: r.round,
            stageId: effectiveMapId,
            rect: { ...mods.GEO.BOSS_RECT },
            timeLimit: Infinity,
            players: builtPlayers.map((b) => b.input),
            spawns,
            routes: wave.routes,
            flags: { layerGainsEnabled: mods.bossLayerGainsEnabled(gd), ...gd.dp, enemyScale: gd.enemyScale(r.round) },
            enemyOverrides: wave.overrides,
            waveId: wave.templateId,
            bossId: bs.bossId,
            boss: { poolHp: bossMaxHp, poolMax: bossMaxHp },
            content: 'full',
            version: ctx.spVersion,
          });
          const battle = mods.createBattleFromSpec(spec, ctx.ds, { sharedBoss: pool, recordEvents: false, quiet: true });
          attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts, firstHitRef);
          battles.push(battle);
        }

        let snapTaken = false;
        const takeAtTReal = () => {
          snapTaken = true;
          for (const seat of bs.seatSnaps.keys()) {
            const v = Math.round(pool.byPlayer.get(`seat-${seat}`) || 0);
            if (!playerAtTRealRuns.has(seat)) playerAtTRealRuns.set(seat, []);
            playerAtTRealRuns.get(seat).push(v);
          }
          for (const b of battles) {
            for (const row of b.leaderHits()) {
              const k = `${row.pid}:${row.uid}`;
              if (!opAtTRealRunsT.has(k)) opAtTRealRunsT.set(k, []);
              opAtTRealRunsT.get(k).push(row.dmg);
            }
          }
        };

        const t0 = performance.now();
        const maxGameTime = 300; // 200s wall time cap
        while (pool.hp > 0 && battles.some((b) => !b.finished && b.time < maxGameTime)) {
          for (const b of battles) {
            if (!b.finished && b.time < maxGameTime) b.step();
          }
          const curT = battles[0]?.time || 0;
          if (!snapTaken && curT >= fightDurGameSec) takeAtTReal();
          if (pool.hp <= 0) break;
        }
        if (!snapTaken) takeAtTReal();
        const dtMs = performance.now() - t0;
        perfStats.modeTRuns++;
        perfStats.modeTMs += dtMs;

        const endGameTime = Math.max(...battles.map((b) => b.time));
        teamKillWallSecs.push(Number((endGameTime / GAME_SPEED).toFixed(2)));
        if (Number.isFinite(firstHitRef.minGameSec)) {
          teamFirstHitWallSecs.push(Number((firstHitRef.minGameSec / GAME_SPEED).toFixed(2)));
        }
        teamEndedReasons.push(pool.hp <= 0 ? 'killed' : 'timeout');
        simErrorsT += battles.reduce((s, b) => s + (b.errorCount || 0), 0);
        hitCapsT += hitCapCounts.total;

        for (const seat of bs.seatSnaps.keys()) {
          const v = Math.round(pool.byPlayer.get(`seat-${seat}`) || 0);
          if (!playerFullRuns.has(seat)) playerFullRuns.set(seat, []);
          playerFullRuns.get(seat).push(v);
        }
        for (const b of battles) {
          for (const row of b.leaderHits()) {
            const k = `${row.pid}:${row.uid}`;
            if (!opFullRunsT.has(k)) opFullRunsT.set(k, []);
            opFullRunsT.get(k).push(row.dmg);
          }
        }
        for (const [k, d] of deathCounts) opDeathsRunsT.set(k, (opDeathsRunsT.get(k) || 0) + d);
        if (sIdx === 0) {
          for (const [k, b] of hitBuckets) opHitsSampleT.set(k, summarizeSimHits(b));
        }
      }

      const meanKillWallSec = Number((teamKillWallSecs.reduce((a, b) => a + b, 0) / teamKillWallSecs.length).toFixed(2));
      const simFirstHitWallSec = teamFirstHitWallSecs.length
        ? Number((teamFirstHitWallSecs.reduce((a, b) => a + b, 0) / teamFirstHitWallSecs.length).toFixed(2))
        : null;
      const introDelayWallSec = (realFirstHitWallSec != null && simFirstHitWallSec != null)
        ? Number(Math.min(fightDurWallSec * 0.4, Math.max(0, realFirstHitWallSec - simFirstHitWallSec)).toFixed(2))
        : null;
      const netFightDurWallSec = introDelayWallSec != null
        ? Number(Math.max(1, fightDurWallSec - introDelayWallSec).toFixed(2))
        : null;
      const killRatePct = Number((teamEndedReasons.filter((x) => x === 'killed').length / teamEndedReasons.length * 100).toFixed(0));
      const killTimeErrPct = Number(((meanKillWallSec - fightDurWallSec) / fightDurWallSec * 100).toFixed(2));
      const netKillTimeErrPct = netFightDurWallSec != null
        ? Number(((meanKillWallSec - netFightDurWallSec) / netFightDurWallSec * 100).toFixed(2))
        : null;

      const modeTSeats = {};
      for (const seat of bs.seatSnaps.keys()) {
        const fullArr = playerFullRuns.get(seat) || [0];
        const tRealArr = playerAtTRealRuns.get(seat) || [0];
        modeTSeats[seat] = {
          seat,
          simFullMean: Math.round(fullArr.reduce((a, b) => a + b, 0) / fullArr.length),
          simAtTRealMean: Math.round(tRealArr.reduce((a, b) => a + b, 0) / tRealArr.length),
          real: realPlayerTotals[seat] || null,
        };
      }

      // 同半场双人/单人汇总（用于隔离实机 src0 无源传导记在联防宿主席位上的归因口径差异，如铳·隐弹簧）
      const modeTGroups = [];
      for (const g of bs.groups) {
        const validSeats = g.seats.filter((seat) => modeTSeats[seat]);
        if (!validSeats.length) continue;
        let simFullSum = 0, simAtTRealSum = 0, realTotalSum = 0, realSrc0Sum = 0, allHaveReal = true;
        for (const seat of validSeats) {
          const td = modeTSeats[seat];
          simFullSum += td.simFullMean || 0;
          simAtTRealSum += td.simAtTRealMean || 0;
          const rp = td.real;
          if (!rp || (rp.source !== 'settlement' && rp.source !== 'reported')) {
            allHaveReal = false;
          } else {
            const ref = rp.source === 'settlement' ? rp.total : (rp.reported || rp.opSource1Sum);
            realTotalSum += ref || 0;
            realSrc0Sum += rp.src0Sum || 0;
          }
        }
        const errAtTRealPct = allHaveReal && realTotalSum > 200000
          ? Number(((simAtTRealSum - realTotalSum) / realTotalSum * 100).toFixed(2)) : null;
        const errFullPct = allHaveReal && realTotalSum > 200000
          ? Number(((simFullSum - realTotalSum) / realTotalSum * 100).toFixed(2)) : null;
        modeTGroups.push({
          group: g.group,
          seats: validSeats,
          simFullSum,
          simAtTRealSum,
          realTotalSum: allHaveReal ? realTotalSum : null,
          realSrc0Sum,
          errAtTRealPct,
          absErrAtTRealPct: errAtTRealPct != null ? Math.abs(errAtTRealPct) : null,
          errFullPct,
          absErrFullPct: errFullPct != null ? Math.abs(errFullPct) : null,
        });
      }

      // Per-op Mode T rows for seats with c2s 341
      const modeTOps = [];
      for (const [k, real] of realOpStats) {
        const meta = allUnitMetaT.get(k);
        if (!meta) continue;
        const fullArr = opFullRunsT.get(k) || [];
        const tRealArr = opAtTRealRunsT.get(k) || [];
        const simFullMean = fullArr.length ? Math.round(fullArr.reduce((a, b) => a + b, 0) / opts.seeds) : 0;
        const simAtTRealMean = tRealArr.length ? Math.round(tRealArr.reduce((a, b) => a + b, 0) / opts.seeds) : 0;
        const sHit = opHitsSampleT.get(k) || null;
        const avgDeaths = Number(((opDeathsRunsT.get(k) || 0) / opts.seeds).toFixed(2));
        let l1PrimaryAbsErr = null, l1BestAbsErr = null, l2AbsErr = null;
        if (real.hitCount >= 15 && sHit?.topHits?.length) {
          const realMode = real.topHits[0].damage;
          const simCands = sHit.topHits.map((x) => x.damage);
          l1PrimaryAbsErr = Number((Math.min(...simCands.map((v) => Math.abs(v - realMode) / realMode * 100))).toFixed(2));
          let best = Infinity;
          for (const rh of real.topHits.slice(0, 4)) {
            for (const sh of simCands) best = Math.min(best, Math.abs(sh - rh.damage) / rh.damage * 100);
          }
          l1BestAbsErr = Number(best.toFixed(2));
          if (real.intervalSec && sHit.intervalSec) {
            l2AbsErr = Number((Math.abs(sHit.intervalSec - real.intervalSec) / real.intervalSec * 100).toFixed(2));
          }
        }
        const l3TRealErrPct = real.totalDamage > 0 ? Number(((simAtTRealMean - real.totalDamage) / real.totalDamage * 100).toFixed(2)) : null;
        const l3FullErrPct = real.totalDamage > 0 ? Number(((simFullMean - real.totalDamage) / real.totalDamage * 100).toFixed(2)) : null;
        const opRow = {
          fightKey: `${file.slice(0, 19)}_R${r.round}`,
          round: r.round,
          gameVersion: bs.gameVersion,
          has300,
          bossId: bs.bossId,
          bossName: bs.bossName,
          hidden: bs.hidden,
          seat: meta.seat,
          uid: meta.uid,
          charId: meta.charId,
          name: meta.name + (meta.elite ? '★' : ''),
          realHitCount: real.hitCount,
          realTotal: real.totalDamage,
          simAtTReal: simAtTRealMean,
          simFull: simFullMean,
          realTopHit: real.topHits?.[0]?.damage || null,
          simTopHit: sHit?.topHits?.[0]?.damage || null,
          l1PrimaryAbsErr,
          l1BestAbsErr,
          l2AbsErr,
          l3TRealErrPct,
          l3TRealAbsErr: l3TRealErrPct != null ? Math.abs(l3TRealErrPct) : null,
          l3FullErrPct,
          l3FullAbsErr: l3FullErrPct != null ? Math.abs(l3FullErrPct) : null,
          avgDeaths,
        };
        modeTOps.push(opRow);
        if (real.hitCount >= 15) allOpRowsT.push(opRow);
      }

      // Ranking consistency per seat (all operators of that seat with >= 15 hits)
      const rankStatsS = [];
      const rankStatsT = [];
      for (const seat of seatsWith341) {
        const sOps = (modeSSeatAgg[seat]?.ops || []).filter((o) => o.realTotal > 0);
        if (sOps.length >= 3) {
          const sp = spearman(sOps.map((x) => x.realTotal), sOps.map((x) => x.simTotal));
          const realTop3 = new Set([...sOps].sort((a, b) => b.realTotal - a.realTotal).slice(0, 3).map((x) => x.uid));
          const simTop3 = [...sOps].sort((a, b) => b.simTotal - a.simTotal).slice(0, 3).map((x) => x.uid);
          rankStatsS.push({ seat, n: sOps.length, spearman: sp, top3Hit: simTop3.filter((u) => realTop3.has(u)).length / 3 });
        }
        const tOps = modeTOps.filter((o) => o.seat === seat && o.realTotal > 0);
        if (tOps.length >= 3) {
          const sp = spearman(tOps.map((x) => x.realTotal), tOps.map((x) => x.simFull));
          const realTop3 = new Set([...tOps].sort((a, b) => b.realTotal - a.realTotal).slice(0, 3).map((x) => x.uid));
          const simTop3 = [...tOps].sort((a, b) => b.simFull - a.simFull).slice(0, 3).map((x) => x.uid);
          rankStatsT.push({ seat, n: tOps.length, spearman: sp, top3Hit: simTop3.filter((u) => realTop3.has(u)).length / 3 });
        }
      }

      const report = {
        fightKey: `${file.slice(0, 19)}_R${r.round}`,
        file,
        source: item.source,
        has300,
        gameVersion: bs.gameVersion,
        round: r.round,
        bossId: bs.bossId,
        bossName: bs.bossName,
        hidden: bs.hidden,
        bossMaxHp,
        fightDurWallSec,
        fightDurGameSec,
        realFirstHitWallSec,
        simFirstHitWallSec,
        introDelayWallSec,
        netFightDurWallSec,
        simKillWallSec: meanKillWallSec,
        killTimeErrPct,
        killTimeAbsErrPct: Math.abs(killTimeErrPct),
        netKillTimeErrPct,
        netKillTimeAbsErrPct: netKillTimeErrPct != null ? Math.abs(netKillTimeErrPct) : null,
        killRatePct,
        simErrorsT,
        hitCapsT: Number((hitCapsT / opts.seeds).toFixed(1)),
        groups: bs.groups,
        modeS: modeSSeatAgg,
        modeT: { seats: modeTSeats, groups: modeTGroups, ops: modeTOps },
        rankStatsS,
        rankStatsT,
      };
      fightReports.push(report);
      console.log(
        `[${has300 ? '300' : 'NO3'}] ${report.fightKey} ${bs.bossName}${bs.hidden ? '·隐' : ''} (${bs.gameVersion}) ` +
        `实机=${fightDurWallSec}s vs 模拟=${meanKillWallSec}s (${killTimeErrPct >= 0 ? '+' : ''}${killTimeErrPct}%, kill=${killRatePct}%) errT=${simErrorsT} cap=${report.hitCapsT}`,
      );
    }
  }

  // 汇总统计
  const summarizeCohort = (label, fList, opS, opT) => {
    const pErrS = [], pErrTAtReal = [], pErrTFull = [], pErrTSettle = [];
    const gErrTAtReal = [], gErrTFull = [];
    for (const f of fList) {
      for (const [seatStr, sData] of Object.entries(f.modeS)) {
        const r = f.modeT.seats[seatStr]?.real;
        if (!r || (r.source !== 'settlement' && r.source !== 'reported')) continue;
        const realRef = r.source === 'settlement' ? r.total : (r.reported || r.opSource1Sum);
        if (realRef > 200000) pErrS.push(Math.abs(sData.meanPlayerTotal - realRef) / realRef * 100);
      }
      for (const [, tData] of Object.entries(f.modeT.seats)) {
        const r = tData.real;
        if (!r || (r.source !== 'settlement' && r.source !== 'reported')) continue;
        if (r.source === 'settlement' && r.total > 200000) {
          pErrTSettle.push(Math.abs(tData.simFullMean - r.total) / r.total * 100);
        }
        const realRef = r.source === 'settlement' ? r.total : (r.reported || r.opSource1Sum);
        if (realRef > 200000) {
          pErrTFull.push(Math.abs(tData.simFullMean - realRef) / realRef * 100);
          pErrTAtReal.push(Math.abs(tData.simAtTRealMean - realRef) / realRef * 100);
        }
      }
      for (const gd of (f.modeT.groups || [])) {
        if (gd.absErrAtTRealPct != null) gErrTAtReal.push(gd.absErrAtTRealPct);
        if (gd.absErrFullPct != null) gErrTFull.push(gd.absErrFullPct);
      }
    }
    const top3S = fList.flatMap((f) => f.rankStatsS.map((x) => x.top3Hit));
    const top3T = fList.flatMap((f) => f.rankStatsT.map((x) => x.top3Hit));
    const spS = fList.flatMap((f) => f.rankStatsS.map((x) => x.spearman)).filter((x) => x != null);
    const spT = fList.flatMap((f) => f.rankStatsT.map((x) => x.spearman)).filter((x) => x != null);
    const avg = (a) => a.length ? Number((a.reduce((x, y) => x + y, 0) / a.length).toFixed(3)) : null;

    return {
      label,
      fights: fList.length,
      modeS: {
        l1Primary: statsOf(opS.map((x) => x.l1PrimaryAbsErr)),
        l1Best: statsOf(opS.map((x) => x.l1BestAbsErr)),
        l2: statsOf(opS.map((x) => x.l2AbsErr)),
        l3: statsOf(opS.map((x) => x.l3AbsErr)),
        l4Player: statsOf(pErrS),
        top3Hit: avg(top3S),
        spearman: avg(spS),
      },
      modeT: {
        l1Primary: statsOf(opT.map((x) => x.l1PrimaryAbsErr)),
        l1Best: statsOf(opT.map((x) => x.l1BestAbsErr)),
        l2: statsOf(opT.map((x) => x.l2AbsErr)),
        l3AtTReal: statsOf(opT.map((x) => x.l3TRealAbsErr)),
        l3Full: statsOf(opT.map((x) => x.l3FullAbsErr)),
        l4PlayerAtTReal: statsOf(pErrTAtReal),
        l4PlayerFull: statsOf(pErrTFull),
        l4PlayerSettlementOnly: statsOf(pErrTSettle),
        l4GroupAtTReal: statsOf(gErrTAtReal),
        l4GroupFull: statsOf(gErrTFull),
        killTimeAbsErr: statsOf(fList.map((f) => f.killTimeAbsErrPct)),
        netKillTimeAbsErr: statsOf(fList.map((f) => f.netKillTimeAbsErrPct)),
        top3Hit: avg(top3T),
        spearman: avg(spT),
      },
    };
  };

  const cohort300 = summarizeCohort(
    'with_300_only',
    fightReports.filter((f) => f.has300),
    allOpRowsS.filter((x) => x.has300),
    allOpRowsT.filter((x) => x.has300),
  );
  const cohortAll = summarizeCohort('all_fights', fightReports, allOpRowsS, allOpRowsT);

  console.log('\n=== 汇总（带 300 样本） ===');
  console.log(JSON.stringify(cohort300, null, 2));
  if (opts.includeNo300) {
    console.log('\n=== 汇总（全部 24 场含无 300） ===');
    console.log(JSON.stringify(cohortAll, null, 2));
  }
  console.log('\n=== 性能统计 ===');
  console.log({
    modeSAvgMs: perfStats.modeSRuns ? Number((perfStats.modeSMs / perfStats.modeSRuns).toFixed(1)) : 0,
    modeSRuns: perfStats.modeSRuns,
    modeTAvgMs: perfStats.modeTRuns ? Number((perfStats.modeTMs / perfStats.modeTRuns).toFixed(1)) : 0,
    modeTRuns: perfStats.modeTRuns,
  });

  const engineMeta = readSimEngineMeta(spRoot);
  fs.mkdirSync(path.dirname(opts.outPath), { recursive: true });
  fs.writeFileSync(opts.outPath, JSON.stringify({
    generatedAt: new Date().toISOString(),
    engine: engineMeta,
    allSources: opts.allSources,
    seeds: opts.seeds,
    perfStats,
    cohort300,
    cohortAll,
    fightReports,
  }, null, 2), 'utf8');
  console.log('报告已写入:', opts.outPath);
}

main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
