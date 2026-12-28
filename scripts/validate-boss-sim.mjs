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
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import {
  own,
  resolveSpRoot,
  versionToSpId,
  loadSimModules,
  createSpecBuilder,
  gameDataForSnapshot,
} from './sim-spec-builder.mjs';
import {
  GAME_SPEED, buildBossPlayerInput, buildBossFieldWave, inferStageId, createBossField,
} from './sim-boss.mjs';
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

export function attachBossTrackers(battle, hitBuckets, deathCounts, hitCapCounts, firstHitRef = null) {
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
    if (!b) {
      b = {
        ownerId: op.ownerId,
        uid: op.uid,
        hits: [],
        times: [],
        total: 0,
        mechanicLossCount: 0,
        mechanicLossTotal: 0,
      };
      hitBuckets.set(key, b);
    }
    if (ev.kind === 'hpLoss') {
      b.mechanicLossCount++;
      b.mechanicLossTotal += ev.hpRemoved;
    } else {
      const val = Math.round(ev.amount);
      if (val > 0) {
        b.hits.push(val);
        b.times.push(battle.time);
      }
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

function computeIntervalSec(times) {
  const uniqT = [];
  for (const t of times || []) {
    if (!uniqT.length || t - uniqT[uniqT.length - 1] > 0.04) uniqT.push(t);
  }
  const diffs = [];
  for (let i = 1; i < uniqT.length; i++) {
    const d = uniqT[i] - uniqT[i - 1];
    if (d > 0.04 && d <= 3.75) diffs.push(d);
  }
  return diffs.length >= 3 ? Number((diffs.reduce((a, b) => a + b, 0) / diffs.length).toFixed(3)) : null;
}

export function summarizeSimHits(bucket) {
  if (!bucket || !bucket.hits.length) {
    return {
      hitCount: 0,
      hitSeeds: 0,
      total: Math.round(bucket?.total || 0),
      mechanicLossCount: bucket?.mechanicLossCount || 0,
      mechanicLossTotal: Math.round(bucket?.mechanicLossTotal || 0),
      topHits: [],
      intervalSec: null,
    };
  }
  const freq = new Map();
  for (const h of bucket.hits) freq.set(h, (freq.get(h) || 0) + 1);
  const topHits = [...freq.entries()].map(([damage, count]) => ({ damage, count }))
    .sort((a, b) => b.count - a.count || b.damage - a.damage).slice(0, 6);
  return {
    hitCount: bucket.hits.length,
    hitSeeds: 1,
    total: Math.round(bucket.total),
    mechanicLossCount: bucket.mechanicLossCount || 0,
    mechanicLossTotal: Math.round(bucket.mechanicLossTotal || 0),
    topHits,
    intervalSec: computeIntervalSec(bucket.times),
  };
}

export function summarizeSimHitsAcrossSeeds(buckets) {
  const list = (buckets || []).filter(Boolean);
  if (!list.length) {
    return {
      hitCount: 0,
      hitSeeds: 0,
      total: 0,
      mechanicLossCount: 0,
      mechanicLossTotal: 0,
      topHits: [],
      intervalSec: null,
    };
  }
  const freq = new Map();
  let hitCount = 0;
  let hitSeeds = 0;
  let total = 0;
  let mechanicLossCount = 0;
  let mechanicLossTotal = 0;
  const intervals = [];
  for (const b of list) {
    total += b.total || 0;
    mechanicLossCount += b.mechanicLossCount || 0;
    mechanicLossTotal += b.mechanicLossTotal || 0;
    if (b.hits?.length) {
      hitSeeds++;
      hitCount += b.hits.length;
      for (const h of b.hits) freq.set(h, (freq.get(h) || 0) + 1);
      const iv = computeIntervalSec(b.times);
      if (iv != null) intervals.push(iv);
    }
  }
  const topHits = [...freq.entries()].map(([damage, count]) => ({ damage, count }))
    .sort((a, b) => b.count - a.count || b.damage - a.damage).slice(0, 6);
  const intervalSec = intervals.length
    ? Number((intervals.reduce((a, b) => a + b, 0) / intervals.length).toFixed(3))
    : null;
  return {
    hitCount,
    hitSeeds,
    total: Math.round(total),
    mechanicLossCount,
    mechanicLossTotal: Math.round(mechanicLossTotal),
    topHits,
    intervalSec,
  };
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
  const mods = await loadSimModules(spRoot);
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
        const opHitsRuns = new Map(); // 全种子逐击样本汇总用于 L1/L2（隔离机制 hpLoss）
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
          for (const [k, b] of hitBuckets) {
            if (!opHitsRuns.has(k)) opHitsRuns.set(k, []);
            opHitsRuns.get(k).push(b);
          }
        }

        const meanPlayerTotal = Math.round(playerTotals.reduce((a, b) => a + b, 0) / playerTotals.length);
        const ops = [];
        for (const [uid, meta] of unitMetaMap || []) {
          const k = `seat-${seat}:${uid}`;
          const arr = opTotalsRuns.get(k) || [];
          const meanSimDmg = arr.length ? Math.round(arr.reduce((a, b) => a + b, 0) / opts.seeds) : 0;
          const real = realOpStats.get(k) || null;
          const sHit = opHitsRuns.has(k) ? summarizeSimHitsAcrossSeeds(opHitsRuns.get(k)) : null;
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
            simHitCount: sHit?.hitCount || 0,
            simHitSeeds: sHit?.hitSeeds || 0,
            simMechanicLossCount: sHit?.mechanicLossCount || 0,
            simMechanicLossTotal: sHit?.mechanicLossTotal || 0,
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
      const opHitsRunsT = new Map();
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
          const { battle, builtPlayers } = createBossField(ctx, mods, builder, {
            gd, modeId, kind, round: r.round, bossId: bs.bossId, bossEnemies: bs.bossEnemies,
            groupNum: g.group, gi, snapshots: validSeats.map(seat => bs.seatSnaps.get(seat)),
            teamLp, stageId: effectiveMapId, pool, seedBase,
            battleId: `bossT:${file.slice(0, 19)}:R${r.round}:b${gi + 1}:${seedBase}`,
          });
          for (const player of builtPlayers) {
            for (const [uid, meta] of player.unitMetaByUid) allUnitMetaT.set(`${player.playerId}:${uid}`, meta);
          }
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
        for (const [k, b] of hitBuckets) {
          if (!opHitsRunsT.has(k)) opHitsRunsT.set(k, []);
          opHitsRunsT.get(k).push(b);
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
        const sHit = opHitsRunsT.has(k) ? summarizeSimHitsAcrossSeeds(opHitsRunsT.get(k)) : null;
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
          simHitCount: sHit?.hitCount || 0,
          simHitSeeds: sHit?.hitSeeds || 0,
          simMechanicLossCount: sHit?.mechanicLossCount || 0,
          simMechanicLossTotal: sHit?.mechanicLossTotal || 0,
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

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  main().catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
}
