/** R14/R15 在线推演和录包校验共用同一套阵容、模板、护卫与战场构建逻辑。 */
import { setImmediate as yieldToHost } from 'node:timers/promises';
import { DIR_NAMES, MIN_ACTION_INTERVAL_RATIO, own, gameDataForSnapshot } from './sim-spec-builder.mjs';

export const GAME_SPEED = 1.5; // 联机 Boss 战实测游戏倍速：1s 现实时间 = 1.5s 游戏内时间

/** 构建单个玩家的 PlayerBattleInput（与 sim-spec-builder 保持 100% 干员/装备/盟约/机变对齐） */
export function buildBossPlayerInput(snapshot, ctx, mods, builder, { side, colOffset, kind, lpForBoss }) {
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
        roundStats: snapshot.roundStats ?? {},
        matchBands: snapshot.matchBands || [],
        teammates: (snapshot.teammateBands || []).map((t) => ({ playerId: `seat-${t.seat}`, bandId: t.bandId })),
      },
    },
  };
}

/** 当中途录包缺 s2c 300 导致 mapId 为 null 时，按地块真实可部署属性反推匹配度最高的官方地图 */
export function inferStageId(seatSnaps, raw) {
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
export function buildBossFieldWave(gd, mods, { round, bossId, solo, groupNum, bossEnemies, seed }) {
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

/** 每对座位独立战场、同回合共用一个血池。保留校验脚本的波次与战斗种子序列。 */
export function createBossField(ctx, mods, builder, {
  gd, modeId, kind, round, bossId, bossEnemies, groupNum, gi, snapshots,
  teamLp, stageId, pool, seedBase, battleId,
}) {
  const wave = buildBossFieldWave(gd, mods, {
    round, bossId, solo: snapshots.length === 1, groupNum, bossEnemies, seed: seedBase + gi * 17,
  });
  const builtPlayers = snapshots.map((ss, j) => buildBossPlayerInput(ss, ctx, mods, builder, {
    side: j === 0 ? 'L' : 'R', colOffset: j === 0 ? 0 : 8, kind, lpForBoss: teamLp,
  }));
  const players = builtPlayers.map((b) => ({ playerId: b.playerId, bounties: b.activeBounties }));
  const spec = mods.buildBattleSpec({
    battleId, fieldId: `b${gi + 1}`, kind, seed: seedBase + gi * 31, modeId, round, stageId,
    rect: { ...mods.GEO.BOSS_RECT }, timeLimit: Infinity,
    players: builtPlayers.map((b) => b.input),
    spawns: mods.bossFieldSpawns(gd, round, wave, players),
    routes: wave.routes,
    flags: { layerGainsEnabled: mods.bossLayerGainsEnabled(gd), ...gd.dp, enemyScale: gd.enemyScale(round) },
    enemyOverrides: wave.overrides, waveId: wave.templateId, bossId,
    boss: { poolHp: pool.maxHp, poolMax: pool.maxHp }, content: 'full', version: ctx.spVersion,
  });
  const battle = mods.createBattleFromSpec(spec, ctx.ds, { sharedBoss: pool, recordEvents: false, quiet: true });
  return { battle, builtPlayers };
}

function prepareBoss(snapshot, ctx, mods, builder) {
  const { boss, seat, round } = snapshot;
  if (!boss?.id || boss.round !== round || (round !== 14 && round !== 15)) throw new Error('缺少本轮首领信息');
  const { gd: base, modeId } = builder.getGameData(ctx, snapshot.modeId);
  const { gd } = gameDataForSnapshot(snapshot, base, ctx.raw.effects, modeId, ctx.spVersion);
  if (!gd.boss(boss.id) || !own(gd.roundCfg(round)?.bossTemplates, boss.id)) {
    throw new Error(`本轮缺少首领模板：${boss.id}`);
  }
  const groups = boss.groups?.length ? boss.groups : [{ group: 1, seats: [seat] }];
  const seats = groups.flatMap(g => g.seats);
  const expected = seats.length;
  if (!seats.includes(seat) || new Set(seats).size !== expected || groups.some(g => g.seats.length > 2)) {
    throw new Error('首领战分组异常');
  }
  const snapshots = new Map([[seat, snapshot]]);
  for (const mate of snapshot.teammates ?? []) {
    if (!seats.includes(mate.seat) || snapshots.has(mate.seat) || mate.round !== round ||
        mate.gameVersion !== snapshot.gameVersion || !mate.board?.length) continue;
    snapshots.set(mate.seat, mate);
  }
  const stageId = own(ctx.raw.stages, snapshot.mapId) ? snapshot.mapId : inferStageId(snapshots, ctx.raw);
  const poolHp = boss.maxHp > 0 ? boss.maxHp : mods.bossPoolHp(gd, boss.id, expected);
  const teamLp = boss.teamHp > 0 ? boss.teamHp : seats.reduce((n, s) => n + Math.max(0, snapshots.get(s)?.hp ?? 10), 0);
  const fields = groups.map((g, gi) => ({
    groupNum: g.group, gi, snapshots: g.seats.filter(s => snapshots.has(s)).map(s => ({ ...snapshots.get(s), mapId: stageId })),
  })).filter(g => g.snapshots.length);
  return {
    gd, modeId, kind: boss.hidden ? 'hidden' : 'boss', round, bossId: boss.id,
    bossEnemies: boss.enemies, teamLp, stageId, poolHp, fields, participants: snapshots.size, expected,
  };
}

// vendor 内容模块按进程读取当前版本；让出事件循环后须重新绑定。
// setData 会遍历整份版本数据做深冻结，仅在版本切换时调用。
let activeRaw;
export function activateVersion(ctx, mods) {
  if (activeRaw === ctx.raw) return;
  mods.setData(ctx.raw);
  mods.setGameData(ctx.raw);
  activeRaw = ctx.raw;
}

/** 实机前端 1.5 倍速，vendor 按自身配置换算真实秒。 */
export function bossOvertimeLoss(gd, gameSec, afterReal) {
  return gd.bossOvertimeDue(gameSec / GAME_SPEED * gd.combatTimeScale, afterReal);
}

/** 每帧同步推进两个半场。每段计算主动让出事件循环，取消后不再构建下一枚种子。 */
export async function runBossPrediction(snapshot, ctx, mods, builder, {
  cancelled = () => false, onResult = () => {}, onProgress, attachProbe,
} = {}) {
  const start = performance.now();
  activateVersion(ctx, mods);
  const plan = prepareBoss(snapshot, ctx, mods, builder);
  const { gd, poolHp, participants, expected } = plan;
  const pid = `seat-${snapshot.seat}`;
  const totals = [];
  const units = new Map();
  let kills = 0, killTime = 0, errors = 0;
  const overtimeAt = gd.bossLevelTime(plan.round) || gd.bossOvertimeAfterReal;
  const maxTime = gd.bossOvertimeDrainReal > 0
    ? (overtimeAt + Math.ceil(plan.teamLp / gd.bossOvertimeDrainReal) + 1) * GAME_SPEED : 300;
  const noteUnit = (uid, name) => {
    if (!units.has(uid)) units.set(uid, { uid, name, damage: 0, deaths: 0, deadSeeds: 0 });
    return units.get(uid);
  };
  let firstDurationSec = 0;
  for (let seeds = 1; seeds <= 2; seeds++) {
    await yieldToHost();
    if (cancelled()) return null;
    activateVersion(ctx, mods);
    const seedBase = 2003 + (seeds - 1) * 131;
    const pool = new mods.SharedBossPool(poolHp);
    let lpLoss = 0;
    const deadInSeed = new Set();
    const pendingDeaths = new Set();
    const settlePendingDeaths = () => {
      if (!pendingDeaths.size) return;
      for (const unit of pendingDeaths) {
        // step 结束后复核：排除阿戈尔 5 免费复活、不屈免死、切换备战席/消解空间离场替换。
        if (!unit.alive && !unit.removed && !unit.mem?.indomPending) {
          noteUnit(unit.uid, unit.name || unit.defId).deaths++;
          deadInSeed.add(unit.uid);
        }
      }
      pendingDeaths.clear();
    };
    const battles = plan.fields.map(field => {
      const { battle, builtPlayers } = createBossField(ctx, mods, builder, {
        ...plan, ...field, seedBase, pool, battleId: `boss:R${plan.round}:b${field.gi + 1}:${seedBase}`,
      });
      const ownPlayer = builtPlayers.find(p => p.playerId === pid);
      if (ownPlayer) {
        for (const { uid, name } of ownPlayer.unitMetaByUid.values()) noteUnit(uid, name);
        if (!ownPlayer.unitMetaByUid.size) throw new Error('没有可推演的场上干员');
        battle.on('death', (ev) => {
          const { unit, reason, killer } = ev;
          // 友方献祭/开局吞噬、切换备战席、主动撤退与不屈免死不计入阵亡风险；
          // 同步校验 !unit.alive && !unit.removed 并以 Set 去重，推迟到当前 step 末复核以覆盖同帧延迟复活/替换。
          if (
            reason === 'killed' &&
            killer?.side !== 'ally' &&
            !ev.revivedBy &&
            !unit?.mem?.indomPending &&
            unit && !unit.alive && !unit.removed &&
            unit.kind === 'op' &&
            unit.ownerId === pid &&
            Number.isSafeInteger(unit.uid)
          ) {
            pendingDeaths.add(unit);
          }
        }, { priority: -900, owner: 'prediction' });
        attachProbe?.(battle, pid, seeds);
      }
      // 与 MatchBoss 的各半场漏怪、领袖扣血、全队加时共用生命规则一致。
      battle.on('enemyLeak', ({ enemy }) => {
        if (enemy) lpLoss += Number.isFinite(enemy.lpr) && enemy.lpr >= 0 ? enemy.lpr : 1;
      });
      battle.on('lpLoss', ({ amount }) => { if (amount > 0) lpLoss += amount; });
      return battle;
    });
    let gameSec = 0, ticks = 0, nextProgress = start + 100;
    while (pool.hp > 0 && gameSec < maxTime && battles.some(b => !b.finished)) {
      for (const b of battles) {
        if (!b.finished) b.step();
        gameSec = Math.max(gameSec, b.time);
      }
      settlePendingDeaths();
      if (lpLoss + bossOvertimeLoss(gd, gameSec, overtimeAt) >= plan.teamLp) break;
      if (++ticks % 24 === 0) {
        await yieldToHost();
        if (cancelled()) return null;
        // 长局首遍先回传已经算完的时间段，禁止按前几秒 DPS 外推整场。
        if (seeds === 1 && onProgress && performance.now() >= nextProgress) {
          nextProgress = performance.now() + 250;
          onProgress({
            seconds: Math.floor(gameSec / GAME_SPEED),
            damage: Math.round(pool.byPlayer.get(pid) ?? 0),
            remaining: Math.round(100 * pool.hp / poolHp),
          });
        }
        activateVersion(ctx, mods);
      }
    }
    settlePendingDeaths();
    if (cancelled()) return null;
    if (seeds === 1) firstDurationSec = Number((gameSec / GAME_SPEED).toFixed(1));
    for (const uid of deadInSeed) {
      const u = units.get(uid);
      if (u) u.deadSeeds++;
    }
    totals.push(Math.round(pool.byPlayer.get(pid) ?? 0));
    if (pool.hp <= 0) {
      kills++;
      killTime += gameSec / GAME_SPEED;
    }
    for (const b of battles) {
      errors += b.errorCount || 0;
      for (const row of b.leaderHits()) {
        if (row.pid === pid) noteUnit(row.uid, ctx.raw.chess[row.chess]?.name ?? row.chess).damage += row.dmg;
      }
    }
    const boss = {
      poolHp, participants, expected, seeds, errors, kills,
      durationSec: firstDurationSec || undefined,
      killSec: kills ? Number((killTime / kills).toFixed(1)) : null,
      minDamage: Math.min(...totals), maxDamage: Math.max(...totals),
      meanDamage: Math.round(totals.reduce((a, b) => a + b, 0) / seeds),
      units: [...units.values()].map(u => ({
        uid: u.uid,
        name: u.name,
        damage: Math.round(u.damage / seeds),
        deaths: u.deaths,
        avgDeaths: Number((u.deaths / seeds).toFixed(2)),
        deathRate: Math.round((u.deadSeeds / seeds) * 100),
      }))
        .sort((a, b) => b.damage - a.damage || a.uid - b.uid),
      elapsedMs: Math.round(performance.now() - start),
    };
    onResult(boss, seeds === 1);
    if (seeds === 2) return boss;
  }
}
