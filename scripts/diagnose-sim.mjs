/**
 * 模拟对局误差 5 层自动化诊断工具（支持单局 .jsonl 或整个目录批量排查）
 *
 * 复用 scripts/sim-spec-builder.mjs（与客户端 sim-worker-host.mjs 100% 同一套映射逻辑），
 * 引擎目录默认对齐客户端优先级：vendor/stronghold-sim > ../Stronghold-Protocol > ../arknights/Stronghold-Protocol。
 *
 * 5 层自动排查漏斗：
 *   L0 引擎完整性体检：检查 KITS 数量与 9 个领域模块加载状态（防止 vendor 裁剪漏文件）
 *   L1 全回合误差扫描：兼容单人（mode_single_*）与联机（协防 302 + 337 交叉校验），自动挑出异常回合
 *   L2 输入与面板自检：解码 c2s:371 实机 ATK/ASPD 与模拟器开战面板逐一核对，检查模式/词缀/波次/悬赏
 *   L3 机制完整度体检：扫描异常回合出场敌人与干员，标出有能力/天赋但未挂 kit 的白板条目
 *   L4 实机 vs 模拟时间线对齐：自动拟合 1x/2x 倍速，对齐干员掉血/阵亡/技能/漏怪并定位首个分叉点
 *   L5 波动性与敏感性分类：结合多种子跨度与 ±5% 攻血扰动，自动区分映射偏差 / 缺机制 / 临界帧差 / 细节缺陷
 *
 * 用法：
 *   npm run sim:diagnose -- debug/
 *   npm run sim:diagnose -- debug/xxx.jsonl --round 5,7 --seeds 6 --out report.md
 *   npm run sim:diagnose -- debug/xxx.jsonl --all-seats --sp-root ../arknights/Stronghold-Protocol
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import {
  own,
  resolveSpRoot,
  versionToSpId,
  loadSimModules,
  createSpecBuilder,
  computeScaleFromEnemyEffects,
} from './sim-spec-builder.mjs';
import {
  discoverRecordFiles,
  inferSourceId,
  readSimEngineMeta,
} from './sim-record-sources.mjs';
import {
  STATIC_DETECTORS,
  TRACE_DETECTORS,
  DEEP_DETECTORS,
  runDetectors,
  loadKnownFindings,
  aggregateFindings,
} from './sim-findings.mjs';

const require = createRequire(import.meta.url);
const LIVE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { readRecord } = require(path.join(LIVE_ROOT, 'dist/engine/record.js'));
const { loadChessData } = require(path.join(LIVE_ROOT, 'dist/engine/chess.js'));
const { resolveChessData } = require(path.join(LIVE_ROOT, 'dist/engine/version.js'));
const { LiveEngine } = require(path.join(LIVE_ROOT, 'dist/engine/engine.js'));

function parseArgs(argv) {
  const opts = {
    targets: [],
    allSources: false,
    with300: false,
    onlyFile: '',
    rounds: null,
    seat: null,
    allSeats: false,
    seeds: 6,
    threshold: 1.0,
    spRoot: '',
    out: '',
    jsonOut: '',
    perturb: true,
    ablate: true,
    hiddenScan: true,
    workers: Math.min(6, Math.max(2, (os.availableParallelism?.() || 4) - 2)),
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--round' || a === '--rounds') {
      const val = argv[++i] || '';
      opts.rounds = new Set(val.split(',').map((s) => Number(s.trim())).filter((n) => Number.isInteger(n) && n > 0));
    } else if (a === '--all-sources') {
      opts.allSources = true;
    } else if (a === '--with-300') {
      opts.with300 = true;
    } else if (a === '--file' && argv[i + 1]) {
      opts.onlyFile = argv[++i];
    } else if (a === '--seat' && argv[i + 1]) {
      opts.seat = Number(argv[++i]) || null;
    } else if (a === '--all-seats') {
      opts.allSeats = true;
    } else if (a === '--seeds' && argv[i + 1]) {
      opts.seeds = Math.max(1, Math.min(30, Number(argv[++i]) || 6));
    } else if (a === '--threshold' && argv[i + 1]) {
      opts.threshold = Math.max(0, Number(argv[++i]));
    } else if (a === '--sp-root' && argv[i + 1]) {
      opts.spRoot = argv[++i];
    } else if (a === '--out' && argv[i + 1]) {
      opts.out = argv[++i];
    } else if (a === '--json' && argv[i + 1]) {
      opts.jsonOut = argv[++i];
    } else if (a === '--workers' && argv[i + 1]) {
      opts.workers = Math.max(1, Math.min(12, Number(argv[++i]) || 4));
    } else if (a === '--no-perturb') {
      opts.perturb = false;
    } else if (a === '--no-ablate') {
      opts.ablate = false;
    } else if (a === '--no-hidden-scan') {
      opts.hiddenScan = false;
    } else if (!a.startsWith('-')) {
      opts.targets.push(a);
    }
  }
  return opts;
}

function collectJsonlFiles(opts) {
  return discoverRecordFiles({
    targets: opts.targets,
    allSources: opts.allSources,
    onlyFile: opts.onlyFile,
    liveRoot: LIVE_ROOT,
  });
}

/** 解码 c2s:371：[round:u8][n1:u16]+n1*[uid:u32,hpPct:u8,spPct:u8,redeploy:u8]+[n2:u16]+n2*[uid:u32,atk:u32,aspd:u32] */
function parse371(buf) {
  if (!buf || buf.length < 3) return null;
  let o = 0;
  const round = buf[o++];
  const n1 = buf.readUInt16BE(o); o += 2;
  const states = [];
  for (let i = 0; i < n1; i++) {
    if (o + 7 > buf.length) break;
    const uid = buf.readUInt32BE(o); o += 4;
    const hpPct = buf[o++];
    const spPct = buf[o++];
    const redeploy = buf[o++];
    states.push({ uid, hpPct, spPct, redeploy });
  }
  const stats = [];
  if (o + 2 <= buf.length) {
    const n2 = buf.readUInt16BE(o); o += 2;
    for (let i = 0; i < n2; i++) {
      if (o + 12 > buf.length) break;
      const uid = buf.readUInt32BE(o); o += 4;
      const atk = buf.readUInt32BE(o); o += 4;
      const aspd = buf.readUInt32BE(o); o += 4;
      stats.push({ uid, atk, aspd });
    }
  }
  return { round, states, stats };
}

/** 从二进制帧提取 ASCII 词缀 ID（用于核对 s2c:302 里的 aceffect_enemy_* 等） */
function extractAsciiTokens(buf, prefix) {
  if (!buf || !buf.length) return [];
  const str = buf.toString('latin1');
  const re = new RegExp(`${prefix}[A-Za-z0-9_]+`, 'g');
  const counts = new Map();
  let m;
  while ((m = re.exec(str))) {
    counts.set(m[0], (counts.get(m[0]) || 0) + 1);
  }
  return [...counts.entries()].map(([id, count]) => ({ id, count }));
}

function readEngineMeta(spRoot) {
  return readSimEngineMeta(spRoot);
}

/**
 * 重放整局 .jsonl，提取每回合：
 *   - 开战瞬间每个座位的 SimSnapshot
 *   - 实机漏怪 / 击杀（兼容单人 c2s:337 + actualBattle 与联机协防 302）
 *   - 本机座位的战中遥测流（c2s:371 / c2s:335 / c2s:337 / 开战 302 词缀）
 */
function replayRecord(recPath, baseChess, source = '') {
  const rec = readRecord(recPath);
  const has300 = rec.frames.some((fr) => fr.msg === 300);
  const mySeat = rec.header.seat;
  const chess = resolveChessData(baseChess, rec);
  const eng = new LiveEngine(chess, mySeat, true);

  const rounds = new Map();
  const activeSeats = new Set([mySeat]);
  let prevPhase = null;
  let lastBattleRound = 0;

  const ensureRound = (r) => {
    let rd = rounds.get(r);
    if (!rd) {
      rd = {
        round: r,
        startT: null,
        endT: null,
        snapsBySeat: new Map(),
        playerHpBySeat: new Map(),
        assistLeaksBySeat: new Map(),
        assistLeakedEnemiesBySeat: new Map(),
        selfActualBattle: null,
        self335Kills: [],
        self337Leaks: [],
        self371: [],
        enemyEffects302: [],
      };
      rounds.set(r, rd);
    }
    return rd;
  };

  for (const f of rec.frames) {
    const steps = eng.push(f);
    const r = eng.state.round;
    const p = eng.state.phase;

    for (const pl of eng.state.players || []) {
      if (pl?.seat) activeSeats.add(pl.seat);
    }

    if (r >= 1) {
      if (p === 'battle' && prevPhase !== 'battle') {
        const rd = ensureRound(r);
        rd.startT = f.t;
        lastBattleRound = r;
        if (f.msg === 302 && f.data) {
          rd.enemyEffects302 = extractAsciiTokens(f.data, 'aceffect_enemy_');
        }
        for (const pl of eng.state.players || []) {
          if (pl?.seat != null) rd.playerHpBySeat.set(pl.seat, pl.hp);
        }
        for (const seat of activeSeats) {
          const snap = eng.buildSimSnapshot({ seat });
          if (snap) rd.snapsBySeat.set(seat, snap);
        }
      }

      if (p === 'battle') {
        const rd = ensureRound(r);
        const dt = rd.startT != null ? (f.t - rd.startT) / 1000 : 0;
        if (f.msg === 335 && f.data && f.data.length >= 9) {
          rd.self335Kills.push({
            dt,
            enemyUid: f.data.readUInt32BE(0),
            killerUid: f.data.readUInt32BE(4),
            flag: f.data[8],
          });
        } else if (f.msg === 337 && f.data && f.data.length >= 5) {
          rd.self337Leaks.push({
            dt,
            enemyUid: f.data.readUInt32BE(0),
            flag: f.data[4],
          });
        } else if (f.msg === 371 && f.data) {
          const parsed = parse371(f.data);
          if (parsed) rd.self371.push({ dt, ...parsed });
        }
      }

      if (p !== 'battle' && prevPhase === 'battle' && lastBattleRound === r) {
        const rd = ensureRound(r);
        rd.endT = f.t;
        if (eng.state.battle) rd.selfActualBattle = { ...eng.state.battle };
      }

      // 捕获 311 战后结算更新的 selfActualBattle
      if (eng.state.battle && lastBattleRound === r) {
        const rd = ensureRound(r);
        rd.selfActualBattle = { ...eng.state.battle };
      }

      // 捕获联机协防明细（4 座位精确初始漏怪 + 漏怪名单）
      if (eng.state.assistance && eng.state.assistance.round === r) {
        const rd = ensureRound(r);
        for (const ap of eng.state.assistance.players || []) {
          rd.assistLeaksBySeat.set(ap.seat, ap.leaks);
          if (ap.enemies?.length) {
            rd.assistLeakedEnemiesBySeat.set(
              ap.seat,
              ap.enemies.map((e) => ({ id: e.enemyId, name: e.enemyName || e.enemyId, count: e.total ?? 1 })),
            );
          }
        }
      }
      for (const st of steps) {
        if (st.detail && st.detail.includes('协防初始出怪')) {
          const rd = ensureRound(r);
          for (const mm of st.detail.matchAll(/座位\s*(\d)(?:（我）)?：(\d+)/g)) {
            const seat = Number(mm[1]);
            if (!rd.assistLeaksBySeat.has(seat)) rd.assistLeaksBySeat.set(seat, Number(mm[2]));
          }
        }
      }
    }
    prevPhase = p;
  }

  return {
    file: path.basename(recPath),
    filePath: recPath,
    source: source || inferSourceId(recPath, LIVE_ROOT),
    has300,
    gameVersion: eng.state.gameVersion || rec.header.gameVersion || 'V3_1_1',
    mySeat,
    modeId: eng.state.modeId || '',
    mapId: eng.state.mapId || '',
    activeSeats: [...activeSeats].sort((a, b) => a - b),
    rounds,
  };
}

/** 估算实机倍速（1.0x / 2.0x）：优先从 c2s:371 自然回技力干员斜率估算（按干员先取中位数，避免单干员充能/过载段数过多主导投票），辅以战斗总时长与本局已观测倍速 */
function estimateRealSpeed(rd, snap, simUnitMap, simDur, { isCoop = false, fallbackSpeed = 2.0 } = {}) {
  const opMedians = [];
  let totalSegs = 0;
  const samples = rd.self371;
  if (samples.length >= 2) {
    const byUid = new Map();
    for (const s of samples) {
      for (const st of s.states) {
        let arr = byUid.get(st.uid);
        if (!arr) { arr = []; byUid.set(st.uid, arr); }
        arr.push({ dt: s.dt, hpPct: st.hpPct, spPct: st.spPct });
      }
    }
    for (const [uid, arr] of byUid) {
      const su = simUnitMap.get(uid);
      if (!su || !su.skill || su.skill.spType !== 'time' || !(su.skill.spCost > 0)) continue;
      const expectedRate = su.s.spRecovery || 1;
      if (!(expectedRate > 0)) continue;
      const opRatios = [];
      for (let i = 1; i < arr.length; i++) {
        const a = arr[i - 1], b = arr[i];
        const dw = b.dt - a.dt;
        const dp = b.spPct - a.spPct;
        if (dw < 1.0 || dw > 10.0) continue;
        if (a.hpPct === 0 || b.hpPct === 0) continue;
        if (a.spPct < 4 || b.spPct > 96 || dp <= 4) continue;
        const spGain = (dp / 100) * su.skill.spCost;
        const ratio = (spGain / dw) / expectedRate;
        if (ratio >= 0.6 && ratio <= 2.6) opRatios.push(ratio);
      }
      if (opRatios.length > 0) {
        opRatios.sort((a, b) => a - b);
        opMedians.push(opRatios[Math.floor(opRatios.length / 2)]);
        totalSegs += opRatios.length;
      }
    }
  }
  if (opMedians.length >= 2 || totalSegs >= 2) {
    opMedians.sort((a, b) => a - b);
    const mid = Math.floor(opMedians.length / 2);
    const med = opMedians.length % 2 === 1 ? opMedians[mid] : (opMedians[mid - 1] + opMedians[mid]) / 2;
    const label = `371-SP斜率(${opMedians.length}人/${totalSegs}段)`;
    if (Math.abs(med - 2.0) <= 0.25) return { speed: 2.0, raw: med, verified: true, source: label };
    if (Math.abs(med - 1.0) <= 0.2) return { speed: 1.0, raw: med, verified: true, source: label };
    return { speed: Number(med.toFixed(2)), raw: med, verified: true, source: label };
  }
  if (opMedians.length === 1) {
    const r = opMedians[0];
    if (Math.abs(r - 2.0) <= 0.25) return { speed: 2.0, raw: r, verified: true, source: '371-SP斜率(1人/1段)' };
    if (Math.abs(r - 1.0) <= 0.15) return { speed: 1.0, raw: r, verified: true, source: '371-SP斜率(1人/1段)' };
  }
  const realWall = rd.startT != null && rd.endT != null ? (rd.endT - rd.startT) / 1000 : 0;
  if (realWall > 5 && simDur > 5) {
    const r = simDur / realWall;
    if (Math.abs(r - 2.0) <= 0.45) return { speed: 2.0, raw: r, verified: false, source: '战斗时长比' };
    // 联机房间墙钟含加载/等队友/协防等待，时长比仅可验证 2x，不可据此将无 SP 斜率回合误判为 1x
    if (!isCoop && Math.abs(r - 1.0) <= 0.35) return { speed: 1.0, raw: r, verified: false, source: '战斗时长比' };
  }
  return { speed: fallbackSpeed, raw: fallbackSpeed, verified: false, source: fallbackSpeed === 2.0 ? '默认2x' : `沿用本局${fallbackSpeed}x` };
}

/** 根据开战 302 帧里的 aceffect_enemy_* 计算实机敌方基础属性缩放（复用共享增量词缀表） */
function computeScaleFrom302(enemyEffects302, raw) {
  const res = computeScaleFromEnemyEffects(enemyEffects302, raw?.effects);
  if (!res) return null;
  return {
    hpMul: res.hpMul,
    atkMul: res.atkMul,
    speedMul: res.speedMul,
    aspdAdd: res.aspdAdd ?? 0,
  };
}

/** 提取实机事件流（换算为游戏秒 gt = Math.max(0, dt * speed - t0Offset)） */
function extractRealEvents(rd, snap, speed, t0Offset = 0) {
  const nameByUid = new Map((snap.board || []).map((u) => [u.uid, `${u.name}@(${u.x},${u.y})`]));
  const events = [];
  const opSummary = new Map();
  for (const u of snap.board || []) {
    opSummary.set(u.uid, {
      uid: u.uid,
      name: u.name,
      pos: `(${u.x},${u.y})`,
      deaths: 0,
      firstDeathGt: null,
      firstSkillGt: null,
      minHpPct: 100,
    });
  }

  const prev = new Map();
  for (const s of rd.self371) {
    const gt = Math.max(0, s.dt * speed - t0Offset);
    for (const st of s.states) {
      const p = prev.get(st.uid);
      const sum = opSummary.get(st.uid);
      const label = nameByUid.get(st.uid) || `#${st.uid}`;
      if (sum && st.hpPct < sum.minHpPct) sum.minHpPct = st.hpPct;
      if (p) {
        if (st.hpPct === 0 && p.hpPct > 0) {
          if (sum) {
            sum.deaths += 1;
            if (sum.firstDeathGt == null) sum.firstDeathGt = gt;
          }
          events.push({ gt, side: 'REAL', kind: 'OP_DEAD', uid: st.uid, text: `干员阵亡 ${label}` });
        } else if (st.hpPct > 0 && p.hpPct === 0) {
          events.push({ gt, side: 'REAL', kind: 'OP_REDEPLOY', uid: st.uid, text: `干员再部署 ${label}` });
        } else if (p.hpPct - st.hpPct >= 25 && st.hpPct > 0) {
          events.push({ gt, side: 'REAL', kind: 'OP_HURT', uid: st.uid, text: `干员大额掉血 ${label} ${p.hpPct}%→${st.hpPct}%` });
        }
        if (st.hpPct > 0 && p.hpPct > 0 && p.spPct >= 50 && st.spPct <= 25 && (p.spPct - st.spPct) >= 40) {
          if (sum && sum.firstSkillGt == null) sum.firstSkillGt = gt;
          events.push({ gt, side: 'REAL', kind: 'OP_SKILL', uid: st.uid, text: `干员开技 ${label} (SP ${p.spPct}%→${st.spPct}%)` });
        }
      }
      prev.set(st.uid, st);
    }
  }
  for (const lk of rd.self337Leaks) {
    events.push({ gt: Math.max(0, lk.dt * speed - t0Offset), side: 'REAL', kind: 'LEAK', text: `漏怪 #${lk.enemyUid}` });
  }
  events.sort((a, b) => a.gt - b.gt);

  // 解码 c2s:335 逐怪击杀流
  const realKills = (rd.self335Kills || []).map((k) => ({
    gt: Number(Math.max(0, k.dt * speed - t0Offset).toFixed(1)),
    wallDt: Number(k.dt.toFixed(2)),
    enemyUid: k.enemyUid,
    killerUid: k.killerUid,
    killerLabel: nameByUid.get(k.killerUid) || `#${k.killerUid}`,
  }));

  // 提取 c2s:371 战中面板跃变（ATK/ASPD 变化 ≥ 5，捕获技能/暴击/减员光环等动态变化）
  const realStatJumps = [];
  const lastStat = new Map();
  for (const s of rd.self371) {
    if (!s.stats?.length) continue;
    const gt = Number(Math.max(0, s.dt * speed - t0Offset).toFixed(1));
    for (const st of s.stats) {
      const prevSt = lastStat.get(st.uid);
      if (prevSt && (Math.abs(st.atk - prevSt.atk) >= 5 || Math.abs(st.aspd - prevSt.aspd) >= 5)) {
        realStatJumps.push({
          gt,
          uid: st.uid,
          label: nameByUid.get(st.uid) || `#${st.uid}`,
          prevAtk: prevSt.atk,
          atk: st.atk,
          prevAspd: prevSt.aspd,
          aspd: st.aspd,
        });
      }
      lastStat.set(st.uid, { atk: st.atk, aspd: st.aspd });
    }
  }

  return { events, opSummary, realKills, realStatJumps };
}

/** 估算 s2c:302 进战斗到真正 t=0 之间的加载/倒计时偏移（游戏秒） */
function estimateT0Offset(realOps, simOps, realWallDur, simDur, speed) {
  const deltas = [];
  for (const [uid, ro] of realOps) {
    const so = simOps.get(uid);
    if (ro.firstSkillGt != null && so?.firstSkillGt != null) {
      const d = ro.firstSkillGt - so.firstSkillGt;
      if (d >= 4 && d <= 24) deltas.push(d);
    }
    if (ro.firstDeathGt != null && so?.firstDeathGt != null) {
      const d = ro.firstDeathGt - so.firstDeathGt;
      if (d >= 4 && d <= 24) deltas.push(d);
    }
  }
  if (deltas.length >= 2) {
    deltas.sort((a, b) => a - b);
    return Number(deltas[Math.floor(deltas.length / 2)].toFixed(1));
  }
  if (realWallDur > 0 && simDur > 0) {
    const d = realWallDur * speed - simDur;
    if (d >= 6 && d <= 22) return Number(d.toFixed(1));
  }
  return 0;
}

/** 运行单种子带埋点的本地 Battle，提取 L2 面板历史、L3 干员 kit 回退与衍生敌怪、L4 模拟时间线 */
function runInstrumentedBattle(spec, seed, ds, snap, contentKits, kitCharIds, tierKitKeysByChar) {
  const b = createBattleFromSpecRef({ ...spec, seed }, ds, { recordEvents: false });
  const events = [];
  const simOpSummary = new Map();
  const simUnitMap = new Map();
  const panelAtStart = new Map();
  const panelHistory = new Map(); // uid -> Array<{ t, atk, aspd, buffs }>
  const spawnedEnemyCounts = new Map();
  const genericOps = [];
  const simKills = [];

  b.on('enemySpawn', ({ enemy }) => {
    if (enemy?.defId) spawnedEnemyCounts.set(enemy.defId, (spawnedEnemyCounts.get(enemy.defId) || 0) + 1);
  });

  b.on('death', ({ unit, reason, killer }) => {
    if (unit.side === 'ally' && unit.kind === 'op') {
      const s = simOpSummary.get(unit.uid);
      if (s) {
        s.deaths += 1;
        if (s.firstDeathGt == null) s.firstDeathGt = b.time;
      }
      events.push({ gt: b.time, side: 'SIM', kind: 'OP_DEAD', uid: unit.uid, text: `干员阵亡 ${unit.name}@(${unit.tileR - 7},${unit.tileC})` });
    } else if (unit.side === 'enemy' && reason === 'killed') {
      const killerLabel = killer
        ? (killer.kind === 'op' ? `${killer.name}@(${killer.tileR - 7},${killer.tileC})` : `${killer.name || killer.defId}`)
        : '-';
      simKills.push({
        gt: Number(b.time.toFixed(1)),
        enemyId: unit.id,
        defId: unit.defId,
        name: unit.name || unit.defId,
        killerUid: killer?.uid ?? null,
        killerLabel,
      });
    }
  });
  b.on('leak', ({ enemy }) => {
    if (enemy && enemy.counted !== false) {
      events.push({ gt: b.time, side: 'SIM', kind: 'LEAK', text: `漏怪 ${enemy.name}(${enemy.defId})` });
    }
  });
  b.on('skillStart', ({ unit }) => {
    if (unit && unit.side === 'ally' && unit.kind === 'op') {
      const s = simOpSummary.get(unit.uid);
      if (s && s.firstSkillGt == null) s.firstSkillGt = b.time;
      events.push({ gt: b.time, side: 'SIM', kind: 'OP_SKILL', uid: unit.uid, text: `干员开技 ${unit.name}@(${unit.tileR - 7},${unit.tileC}) [${unit.skill?.id || ''}]` });
    }
  });
  b.on('statusApplied', ({ target, status, duration, source }) => {
    if (target && target.side === 'ally' && target.kind === 'op' && (status === 'stun' || status === 'freeze') && duration >= 1.5) {
      events.push({ gt: b.time, side: 'SIM', kind: 'OP_CC', uid: target.uid, text: `受控(${status} ${duration.toFixed(1)}s) ${target.name} <- ${source?.name || '?'}` });
    }
  });
  b.on('elementBurst', ({ target, element }) => {
    if (target && target.side === 'ally' && target.kind === 'op') {
      events.push({ gt: b.time, side: 'SIM', kind: 'OP_BURST', uid: target.uid, text: `元素爆发(${element}) ${target.name}` });
    }
  });

  b.start();
  for (const u of b.allyUnits) {
    if (u.kind !== 'op') continue;
    simUnitMap.set(u.uid, u);
    const snapPanel = {
      t: 0,
      atk: Math.round(u.s.atk),
      baseAtk: u.base?.atk ?? u.s.atk,
      charId: u.def?.charId || '',
      aspd: Math.round(u.s.aspd),
      maxHp: Math.round(u.s.maxHp),
      def: Math.round(u.s.def),
      res: Math.round(u.s.res),
      buffs: (u.buffs || []).map((bf) => bf.key),
    };
    panelAtStart.set(u.uid, snapPanel);
    panelHistory.set(u.uid, [snapPanel]);
    simOpSummary.set(u.uid, {
      uid: u.uid,
      name: u.name,
      chessId: u.defId,
      charId: u.def?.charId || '',
      pos: `(${u.tileR - 7},${u.tileC})`,
      deaths: 0,
      firstDeathGt: null,
      firstSkillGt: null,
      minHpPct: 100,
    });
    // L3 检查该干员是否命中手写 kit
    const baseId = String(u.defId || '').replace(/_[ab]$/, '_a');
    const charId = u.def?.charId || '';
    const isOther = !!(u.def?.standInFor || u.def?.diyFor);
    let hasKit = false;
    if (isOther) {
      hasKit = !!contentKits[charId];
    } else {
      const byBase = !!contentKits[baseId] && (!kitCharIds[baseId] || kitCharIds[baseId] === charId);
      const byTierChar = !!(tierKitKeysByChar[charId]?.length);
      const byChar = !!contentKits[charId];
      hasKit = byBase || byTierChar || byChar;
    }
    if (!hasKit) {
      genericOps.push({ uid: u.uid, name: u.name, chessId: u.defId, charId, skillId: u.skill?.id || '' });
    }
  }

  let sampledTick = false;
  let lastSampleSec = -1;
  const lastHpPct = new Map();
  while (!b.finished) {
    b.step();
    if (!sampledTick && b.time >= 0.1) {
      sampledTick = true;
      for (const u of b.allyUnits) {
        if (u.kind !== 'op') continue;
        panelHistory.get(u.uid)?.push({
          t: Number(b.time.toFixed(2)),
          atk: Math.round(u.s.atk),
          aspd: Math.round(u.s.aspd),
          buffs: (u.buffs || []).map((bf) => bf.key),
        });
      }
    }
    const sec = Math.floor(b.time);
    if (sec !== lastSampleSec) {
      lastSampleSec = sec;
      for (const u of b.allyUnits) {
        if (u.kind !== 'op') continue;
        if (sec >= 1 && sec <= 120) {
          panelHistory.get(u.uid)?.push({
            t: sec,
            atk: Math.round(u.s.atk),
            aspd: Math.round(u.s.aspd),
            buffs: (u.buffs || []).map((bf) => bf.key),
          });
        }
        const pct = u.alive && u.s.maxHp > 0 ? Math.round((u.hp / u.s.maxHp) * 100) : 0;
        const sum = simOpSummary.get(u.uid);
        if (sum && pct < sum.minHpPct) sum.minHpPct = pct;
        const prevPct = lastHpPct.get(u.uid);
        if (prevPct != null && prevPct - pct >= 25 && pct > 0) {
          events.push({ gt: b.time, side: 'SIM', kind: 'OP_HURT', uid: u.uid, text: `干员大额掉血 ${u.name}@(${u.tileR - 7},${u.tileC}) ${prevPct}%→${pct}%` });
        }
        lastHpPct.set(u.uid, pct);
      }
    }
  }

  const res = b.result();
  const pp = res?.perPlayer?.[spec.players[0].playerId];
  const dmgByUid = new Map((pp?.unitStats || []).map((x) => [x.uid, x]));
  for (const [uid, s] of simOpSummary) {
    const us = dmgByUid.get(uid);
    s.dmg = Math.round(us?.dmg || 0);
    s.taken = Math.round(us?.taken || 0);
    s.kills = us?.kills || 0;
  }

  events.sort((a, b2) => a.gt - b2.gt);
  return {
    simDur: b.time,
    leaks: (pp?.leaked || []).filter((l) => l && l.counted !== false).length,
    leakedList: (pp?.leaked || []).filter((l) => l && l.counted !== false),
    kills: pp?.killed ?? 0,
    errors: b.errors || [],
    simUnitMap,
    panelAtStart,
    panelHistory,
    spawnedEnemyCounts,
    simOpSummary,
    genericOps,
    events,
    simKills,
  };
}

/** 核对本机回合首条 c2s:371 面板 vs 模拟历史面板窗口，复用给全回合巡检与深度诊断 */
function evaluate371Panels(rd, snap, inst, speedInfo, t0Offset) {
  const panelDiffs = [];
  const panelChecked = [];
  let first371Meta = null;
  const firstWithStats = rd.self371.find((x) => x.stats && x.stats.length > 0);
  if (!firstWithStats) return { panelDiffs, panelChecked, first371Meta };
  const estGt = speedInfo ? Math.max(0, firstWithStats.dt * speedInfo.speed - t0Offset) : firstWithStats.dt * 2;
  first371Meta = { wallDt: firstWithStats.dt, estGt };
  const boardByUid = new Map((snap.board || []).map((u) => [u.uid, u]));
  for (const st of firstWithStats.stats) {
    const hist = inst.panelHistory.get(st.uid);
    if (!hist || !hist.length) continue;
    const p0 = hist[0];
    let best = p0;
    let bestDist = Math.abs(p0.atk - st.atk) + Math.abs(p0.aspd - st.aspd);
    for (const h of hist) {
      if (h.t > estGt + 15) break;
      const d = Math.abs(h.atk - st.atk) + Math.abs(h.aspd - st.aspd);
      if (d < bestDist) { bestDist = d; best = h; }
    }
    const u = boardByUid.get(st.uid);
    // 陨星天赋「爆破附着改装」在实机中体现为当次攻击瞬时 +60% 基础攻击力面板，模拟中写在伤害乘区；精确命中时不记为面板偏差
    const isMeteoTransientCrit = p0.charId === 'char_219_meteo'
      && Math.abs(best.aspd - st.aspd) < 3
      && (Math.abs((st.atk - best.atk) - (p0.baseAtk || 0) * 0.6) <= 4 || Math.abs(st.atk - best.atk * 1.6) <= 4);
    const rec = {
      uid: st.uid,
      name: u?.name || `#${st.uid}`,
      chessId: u?.chessId || '',
      realAtk: st.atk,
      simAtk: best.atk,
      simAtT: best.t,
      simStartAtk: p0.atk,
      simStartAspd: p0.aspd,
      realAspd: st.aspd,
      simAspd: best.aspd,
      atkDiff: best.atk - st.atk,
      aspdDiff: best.aspd - st.aspd,
      loadout: u?.loadout || null,
      items: u?.items || [],
      buffs: best.buffs || [],
      transientCrit: isMeteoTransientCrit,
    };
    panelChecked.push(rec);
    if (!isMeteoTransientCrit && (Math.abs(rec.atkDiff) >= 3 || Math.abs(rec.aspdDiff) >= 3)) {
      panelDiffs.push(rec);
    }
  }
  return { panelDiffs, panelChecked, first371Meta };
}

/** 检测“实机开过技能但模拟全程未开技”的零误报技能触发缺口（如隐德来希 S3 对空军） */
function detectMissedSkillTriggers(realOps, simOps) {
  const missed = [];
  if (!realOps || !simOps) return missed;
  for (const [uid, ro] of realOps) {
    const so = simOps.get(uid);
    if (!so) continue;
    if (ro.firstSkillGt != null && so.firstSkillGt == null) {
      missed.push({
        uid,
        name: ro.name,
        pos: ro.pos,
        chessId: so.chessId,
        realFirstSkillGt: Number(ro.firstSkillGt.toFixed(1)),
      });
    }
  }
  return missed;
}

/** L5：单因子敌方 kit 消融（逐个屏蔽本回合已覆盖敌人的特殊能力/衍生射程，定位高影响单位） */
function runEnemyKitAblation(spec, playerId, round, seat, ds, raw, coveredEnemies, baseMean, actLeaks, seeds = 3) {
  const results = [];
  const candidates = (coveredEnemies || []).slice(0, 6);
  for (const ce of candidates) {
    const enemyRec = own(raw.enemies, ce.key);
    const hasImplicitRange = (enemyRec?.stats?.rawRangeRadius ?? 0) < 0 && enemyRec?.applyWay === 'RANGED';
    const leaks = [];
    for (let k = 1; k <= seeds; k++) {
      const seed = k * 1009 + round * 37 + seat;
      const b = createBattleFromSpecRef({ ...spec, seed }, ds, { recordEvents: false });
      b.on('enemySpawn', ({ enemy }) => {
        if (enemy.defId !== ce.key) return;
        if (enemy.mem?.ab) enemy.mem.ab.list = [];
        if (hasImplicitRange) enemy.base.rangeRadius = 0;
      });
      b.start();
      while (!b.finished) b.step();
      const pp = b.result()?.perPlayer?.[playerId];
      leaks.push((pp?.leaked || []).filter((l) => l && l.counted !== false).length);
    }
    const mean = leaks.reduce((a, x) => a + x, 0) / leaks.length;
    const delta = mean - baseMean;
    if (Math.abs(delta) >= 0.5) {
      results.push({
        key: ce.key,
        name: ce.name,
        resetImplicitRange: hasImplicitRange,
        mean: Number(mean.toFixed(2)),
        min: Math.min(...leaks),
        max: Math.max(...leaks),
        delta: Number(delta.toFixed(2)),
        distToReal: actLeaks != null ? Number(Math.abs(mean - actLeaks).toFixed(2)) : null,
      });
    }
  }
  results.sort((a, b) => {
    if (a.distToReal != null && b.distToReal != null && a.distToReal !== b.distToReal) {
      return a.distToReal - b.distToReal;
    }
    return Math.abs(b.delta) - Math.abs(a.delta);
  });
  return results;
}

let createBattleFromSpecRef = null;

/** 干员技能内联生成的伪敌方单位（不在 enemies.json 中，L3 审计豁免） */
const INLINE_ENEMY_EXEMPT = Object.freeze({
  enemy_5601_entlec: '隐德来希 S3 内联召唤物（心烛）',
});

// 仅对已核对的饲育者死亡抽取判定。不同版本直接读取当前黑板，缺值不视为零。
// 同一子体若也来自其余档位、别的母体、波次或实际生成，仍需诊断。
function unreachableNucleus(parent, rec, child) {
  if (child !== 'enemy_1434_dsshel' ||
      (parent !== 'enemy_1437_dsfull' && parent !== 'enemy_1437_dsfull_2') ||
      (rec.effectRef ?? parent) !== parent) return false;
  const choices = rec.talents?.bbStr;
  return own(rec.talents?.bb, '0.prob1') === 0 && own(choices, '0.enemy_1') === child &&
    ['0.enemy_2', '0.enemy_3'].every(key => {
      const other = own(choices, key);
      return typeof other === 'string' && other.length && other !== child;
    });
}

/** L3：静态扫描该回合所有敌人（含召唤/死亡分裂衍生怪与实战中生成怪）是否缺 kit */
export function auditEnemies(spawns, spawnedEnemyCounts, raw, enemyRegistries) {
  const { KITS, REGULATION_KITS, BOSS_KITS, REGULATION_BOSS_KITS, STATS_ONLY } = enemyRegistries;
  const counts = new Map();
  const isDerived = new Set();
  for (const s of spawns || []) {
    counts.set(s.enemyKey, (counts.get(s.enemyKey) || 0) + (s.count || 1));
  }
  // 递归补充 rec.summons 衍生敌怪
  const queue = [...counts.keys()];
  const seen = new Set(queue);
  while (queue.length) {
    const k = queue.shift();
    const rec = own(raw.enemies, k);
    for (const sk of rec?.summons || []) {
      if (unreachableNucleus(k, rec, sk) && !(spawnedEnemyCounts?.get(sk) > 0)) continue;
      if (!seen.has(sk)) {
        seen.add(sk);
        queue.push(sk);
        isDerived.add(sk);
        counts.set(sk, spawnedEnemyCounts?.get(sk) || 0);
      }
    }
  }
  // 补充战斗过程中实际生成的敌怪
  for (const [k, cnt] of spawnedEnemyCounts || []) {
    if (k === 'enemy_1434_dsshel' && !(cnt > 0)) continue;
    if (!counts.has(k)) {
      isDerived.add(k);
      counts.set(k, cnt);
    } else if (isDerived.has(k) && cnt > counts.get(k)) {
      counts.set(k, cnt);
    }
  }
  const missingKit = [];
  const statsOnly = [];
  const covered = [];

  for (const [key, count] of counts) {
    const rec = own(raw.enemies, key);
    if (!rec) {
      if (own(INLINE_ENEMY_EXEMPT, key)) {
        statsOnly.push({ key, name: INLINE_ENEMY_EXEMPT[key], count, derived: isDerived.has(key), reason: '内联召唤物（豁免）' });
        continue;
      }
      missingKit.push({ key, name: '(未知敌人)', count, derived: isDerived.has(key), reason: 'enemies.json 无记录', abilities: [], talentKeys: [], skills: [] });
      continue;
    }
    const ref = rec.effectRef ?? key;
    const hasKit = !!(KITS[ref] || REGULATION_KITS[ref] || BOSS_KITS[ref] || REGULATION_BOSS_KITS[ref]);
    if (hasKit) {
      covered.push({ key, name: rec.name, count, derived: isDerived.has(key) });
      continue;
    }
    if (STATS_ONLY[ref]) {
      statsOnly.push({ key, name: rec.name, count, derived: isDerived.has(key), reason: STATS_ONLY[ref] });
      continue;
    }
    const abilities = (rec.abilities || []).map((a) => `[${a.format}]${a.text}`).filter((t) => !t.includes('进入目标点损失1目标生命') || (rec.abilities.length > 1));
    const talentKeys = Object.keys(rec.talents?.bb || {});
    const skills = (rec.skills || []).map((s) => `${s.prefabKey}(sp=${s.spCost || 0},cd=${s.cooldown || 0})`);
    const hasNonTrivial = abilities.length > 0 || talentKeys.length > 0 || skills.length > 0;
    if (hasNonTrivial) {
      missingKit.push({ key, name: rec.name, count, derived: isDerived.has(key), reason: isDerived.has(key) ? '衍生怪未挂 kit' : '未挂 kit 且非 STATS_ONLY', abilities, talentKeys, skills });
    } else {
      statsOnly.push({ key, name: rec.name, count, derived: isDerived.has(key), reason: '无特殊能力/白板' });
    }
  }
  return { missingKit, statsOnly, covered };
}

/** 识别首个分叉点 */
function detectFirstDivergence(scaleMismatch, panelDiffs, enemyAudit, realEvs, simEvs, realOps, simOps, realLeaks, simMean) {
  if (scaleMismatch) {
    return `敌方强化倍率不一致：实机 302 (hp×${scaleMismatch.real.hpMul.toFixed(3)}, atk×${scaleMismatch.real.atkMul.toFixed(3)}, spd×${scaleMismatch.real.speedMul}) vs 模拟 (hp×${scaleMismatch.sim.hpMul.toFixed(3)}, atk×${scaleMismatch.sim.atkMul.toFixed(3)}, spd×${scaleMismatch.sim.speedMul})`;
  }
  if (panelDiffs.length > 0) {
    const first = panelDiffs[0];
    return `面板存在静态偏差：${first.name} 实机 ATK=${first.realAtk}/ASPD=${first.realAspd} vs 模拟最接近值 ATK=${first.simAtk}/ASPD=${first.simAspd}（共 ${panelDiffs.length} 名干员偏差）`;
  }
  if (enemyAudit.missingKit.length > 0) {
    const names = enemyAudit.missingKit.map((e) => `${e.name}(${e.key}${e.derived ? ',衍生' : `×${e.count}`})`).join('、');
    return `本回合存在未实现机制的白板敌人：${names}`;
  }
  // 对比最早阵亡
  const realDeaths = [...realOps.values()].filter((o) => o.firstDeathGt != null).sort((a, b) => a.firstDeathGt - b.firstDeathGt);
  const simDeaths = [...simOps.values()].filter((o) => o.firstDeathGt != null).sort((a, b) => a.firstDeathGt - b.firstDeathGt);
  for (const ro of realDeaths) {
    const so = simOps.get(ro.uid);
    if (!so || so.deaths === 0) {
      return `干员生死分叉：实机约 t=${ro.firstDeathGt.toFixed(1)}s 时 ${ro.name}${ro.pos} 阵亡，但模拟中该干员全程存活（最低血量 ${so?.minHpPct ?? '?'}%）`;
    }
    if (Math.abs(ro.firstDeathGt - so.firstDeathGt) >= 6) {
      return `干员阵亡时序分叉：${ro.name}${ro.pos} 实机约 t=${ro.firstDeathGt.toFixed(1)}s 阵亡，模拟在 t=${so.firstDeathGt.toFixed(1)}s 阵亡`;
    }
  }
  for (const so of simDeaths) {
    const ro = realOps.get(so.uid);
    if (ro && ro.deaths === 0) {
      return `干员生死分叉：模拟在 t=${so.firstDeathGt.toFixed(1)}s 时 ${so.name}${so.pos} 阵亡，但实机全程存活（最低血量 ${ro.minHpPct}%）`;
    }
  }
  // 对比首次开技时差
  for (const [uid, ro] of realOps) {
    const so = simOps.get(uid);
    if (ro.firstSkillGt != null && so?.firstSkillGt != null && Math.abs(ro.firstSkillGt - so.firstSkillGt) >= 2.0) {
      return `技能轴分叉：${ro.name}${ro.pos} 实机首次开技约 t=${ro.firstSkillGt.toFixed(1)}s，模拟在 t=${so.firstSkillGt.toFixed(1)}s（差 ${(so.firstSkillGt - ro.firstSkillGt).toFixed(1)}s）`;
    }
  }
  // 对比首个漏怪时间
  const rFirstLeak = realEvs.find((e) => e.kind === 'LEAK');
  const sFirstLeak = simEvs.find((e) => e.kind === 'LEAK');
  if (rFirstLeak && !sFirstLeak) return `漏怪分叉：实机约 t=${rFirstLeak.gt.toFixed(1)}s 起共漏 ${realLeaks} 怪，但代表种子模拟 0 漏`;
  if (!rFirstLeak && sFirstLeak) return `漏怪分叉：模拟约 t=${sFirstLeak.gt.toFixed(1)}s 起漏怪（均值 ${simMean.toFixed(2)}），但实机 0 漏`;
  if (rFirstLeak && sFirstLeak && Math.abs(rFirstLeak.gt - sFirstLeak.gt) >= 5) {
    return `漏怪节奏分叉：实机首漏约 t=${rFirstLeak.gt.toFixed(1)}s，模拟首漏在 t=${sFirstLeak.gt.toFixed(1)}s`;
  }
  return `面板与 kit 均对齐，差异可能来自细节时序/索敌/机制微差（实机漏 ${realLeaks} vs 模拟 ${simMean.toFixed(2)}）`;
}

/** L5：自动归类标签 */
function classifyAnomaly({ scaleMismatch, panelDiffs, modeFallback, assumptions, enemyAudit, genericOps, minLeaks, maxLeaks, actLeaks, perturbLow, perturbHigh }) {
  const tags = [];
  if (scaleMismatch) {
    tags.push('🔴 敌方模式倍率不一致');
  }
  if (panelDiffs.length > 0 || modeFallback || assumptions.some((a) => a.includes('跳过'))) {
    tags.push('🔴 输入/面板映射偏差');
  }
  if (enemyAudit.missingKit.length > 0 || genericOps.length > 0) {
    tags.push('🟠 疑似缺机制/白板');
  }
  const spread = maxLeaks - minLeaks;
  const crossesAct = actLeaks != null && (
    (actLeaks >= minLeaks && actLeaks <= maxLeaks)
    || (perturbLow != null && perturbHigh != null
      && actLeaks >= Math.min(perturbLow.min, perturbHigh.min)
      && actLeaks <= Math.max(perturbLow.max, perturbHigh.max))
  );
  if (!tags.length && (spread >= 3 || crossesAct)) {
    tags.push('🟡 临界帧差 / 随机性放大');
  }
  if (!tags.length) {
    tags.push('🔵 确定性机制细节差异（待查 PRTS/源码）');
  }
  return tags.join(' + ');
}

async function runBatchSeeds(pool, spec, playerId, round, seat, seeds, scaleMul = 1.0) {
  const scaledSpec = scaleMul === 1.0
    ? spec
    : {
        ...spec,
        spawns: spec.spawns.map((s) => ({
          ...s,
          mods: {
            ...(s.mods || {}),
            hpMul: (s.mods?.hpMul ?? 1) * scaleMul,
            atkMul: (s.mods?.atkMul ?? 1) * scaleMul,
          },
        })),
      };
  const handles = [];
  for (let k = 1; k <= seeds; k++) {
    const seed = k * 1009 + round * 37 + seat;
    handles.push({ seed, h: pool.submit('battle', { spec: { ...scaledSpec, seed }, players: [playerId] }) });
  }
  const runs = await Promise.all(handles.map(async ({ seed, h }) => ({ seed, run: await h.promise })));
  const leaksList = [];
  const killsList = [];
  const enemyLeakCounts = new Map();
  let errors = 0;
  for (const { run } of runs) {
    errors += Array.isArray(run.errors) ? run.errors.length : (Number(run.errors) || 0);
    const pp = run.result?.perPlayer?.[playerId];
    const counted = (pp?.leaked || []).filter((l) => l && l.counted !== false);
    leaksList.push(counted.length);
    killsList.push(pp?.killed ?? 0);
    for (const l of counted) {
      enemyLeakCounts.set(l.enemyKey, (enemyLeakCounts.get(l.enemyKey) || 0) + 1);
    }
  }
  const mean = leaksList.reduce((a, b) => a + b, 0) / leaksList.length;
  const meanKills = killsList.reduce((a, b) => a + b, 0) / killsList.length;
  // 找最接近均值的代表种子
  let repSeed = runs[0].seed;
  let bestDiff = Infinity;
  runs.forEach(({ seed }, idx) => {
    const d = Math.abs(leaksList[idx] - mean);
    if (d < bestDiff) { bestDiff = d; repSeed = seed; }
  });
  return {
    mean,
    min: Math.min(...leaksList),
    max: Math.max(...leaksList),
    meanKills,
    leaksList,
    repSeed,
    errors,
    enemyLeakCounts,
  };
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (!opts.targets.length && !opts.allSources) {
    console.log('用法：npm run sim:diagnose -- <record.jsonl | 目录 | --all-sources> [--with-300] [--file 子串] [--round 3,5] [--seat 4 | --all-seats] [--seeds 6] [--threshold 1] [--sp-root 路径] [--out report.md]');
    process.exit(1);
  }
  const discovered = collectJsonlFiles(opts);
  if (!discovered.length) {
    console.error('未找到任何 .jsonl 录像文件。');
    process.exit(1);
  }

  const spRoot = resolveSpRoot(opts.spRoot);
  if (!fs.existsSync(path.join(spRoot, 'server', 'data.js'))) {
    console.error(`未找到 Stronghold-Protocol 引擎目录：${spRoot}`);
    process.exit(1);
  }

  const tStart = performance.now();
  const baseChess = loadChessData(LIVE_ROOT);
  const allReplays = discovered.map((item) => replayRecord(item.filePath, baseChess, item.source));
  const skippedNo300 = opts.with300 ? allReplays.filter((rp) => !rp.has300) : [];
  const replays = opts.with300 ? allReplays.filter((rp) => rp.has300) : allReplays;
  if (skippedNo300.length) {
    console.log(`[filter] --with-300 跳过 ${skippedNo300.length} 份无 s2c:300 中途录包：${skippedNo300.map((x) => x.file).join(', ')}`);
  }
  if (!replays.length) {
    console.error('过滤后无可用录像文件。');
    process.exit(1);
  }

  // 先加载 server/data.js，并以首份录像版本初始化 setData（确保后续 content 模块加载时版本正确）
  const spUrl = (rel) => pathToFileURL(path.join(spRoot, rel)).href;
  const dataMod = await import(spUrl('server/data.js'));
  const initialVer = versionToSpId(replays[0].gameVersion);
  dataMod.setData(dataMod.getVersionData(initialVer));

  const mods = await loadSimModules(spRoot);
  createBattleFromSpecRef = mods.createBattleFromSpec;
  const { buildSpecFromSnapshot } = createSpecBuilder(mods);

  // 加载 L0 / L3 所需的内部注册表
  const [contentMod, kitsIndexMod, enemiesMod, regEnemiesMod, bossesMod, regBossesMod] = await Promise.all([
    import(spUrl('server/sim/content/index.js')),
    import(spUrl('server/sim/content/kits/index.js')),
    import(spUrl('server/sim/content/enemies.js')),
    import(spUrl('server/sim/content/enemies/regulation.js')),
    import(spUrl('server/sim/content/bosses.js')),
    import(spUrl('server/sim/content/regulation-bosses.js')),
  ]);

  const enemyRegistries = {
    KITS: enemiesMod.KITS || {},
    REGULATION_KITS: regEnemiesMod.REGULATION_KITS || {},
    BOSS_KITS: bossesMod.BOSS_KITS || {},
    REGULATION_BOSS_KITS: regBossesMod.REGULATION_BOSS_KITS || {},
    STATS_ONLY: enemiesMod.STATS_ONLY || {},
  };

  // L0 引擎完整性体检
  const engineMeta = readEngineMeta(spRoot);
  const loadedKitCount = Object.keys(contentMod.KITS || {}).length;
  const domainStatus = (contentMod.MODULES || []).map(([name, m]) => ({ name, ok: typeof m?.install === 'function' }));
  const missingDomains = domainStatus.filter((d) => !d.ok).map((d) => d.name);
  const l0Healthy = loadedKitCount >= 200 && missingDomains.length === 0;

  const md = [];
  const knownFindings = loadKnownFindings();
  const jsonReport = {
    generatedAt: new Date().toISOString(),
    seeds: opts.seeds,
    allSeats: opts.allSeats,
    with300: opts.with300,
    allSources: opts.allSources,
    engine: { ...engineMeta, loadedKitCount, domainStatus, healthy: l0Healthy },
    skippedNo300: skippedNo300.map((x) => x.file),
    matches: [],
  };

  md.push('# 模拟对局误差自动化诊断报告');
  md.push('');
  md.push('## L0 引擎完整性体检');
  md.push(`- **引擎路径**：\`${spRoot}\`（${engineMeta.kind}${engineMeta.commit ? ` · commit \`${engineMeta.commit}\`` : ''}${engineMeta.subject ? ` · ${engineMeta.subject}` : ''}）`);
  md.push(`- **干员 Kit 数量**：**${loadedKitCount}** ${loadedKitCount >= 200 ? '✅' : '❌ 异常偏少（疑似 vendor 裁剪漏文件！）'}`);
  md.push(`- **领域模块（${domainStatus.length}）**：${domainStatus.map((d) => `${d.name}:${d.ok ? '✅' : '❌'}`).join(' · ')}`);
  if (!l0Healthy) {
    md.push('> ⚠️ **严重警告**：模拟引擎模块加载不完整，请先检查 `npm run sync-sim` 或使用 `--sp-root` 指向完整 `Stronghold-Protocol` 仓库！');
  }
  md.push('');

  console.log(`\n[L0] 引擎=${spRoot} (${engineMeta.commit || '?'}) | KITS=${loadedKitCount} | 领域模块=${missingDomains.length === 0 ? '全部正常' : '缺失:' + missingDomains.join(',')}`);

  const versionCtx = new Map();
  const getCtx = (spVersion) => {
    let ctx = versionCtx.get(spVersion);
    if (ctx) return ctx;
    const raw = mods.getVersionData(spVersion);
    const ds = new mods.DataSource(raw, null);
    const pool = new mods.SimulationPool({ data: raw, size: opts.workers, maxQueue: 256, timeoutMs: 45000 });
    ctx = { spVersion, raw, ds, pool, gds: new Map() };
    versionCtx.set(spVersion, ctx);
    return ctx;
  };

  try {
    for (const rp of replays) {
      const spVersion = versionToSpId(rp.gameVersion);
      const ctx = getCtx(spVersion);
      dataMod.setData(ctx.raw);
      mods.setGameData(ctx.raw);

      const seatsToScan = opts.allSeats
        ? rp.activeSeats
        : [opts.seat ?? rp.mySeat];

      md.push(`---`);
      md.push(`## 对局：\`${rp.file}\``);
      md.push(`- **版本**：\`${rp.gameVersion}\`（\`${spVersion}\`） · **模式**：\`${rp.modeId || '未知'}\` · **地图**：\`${rp.mapId || '未知'}\` · **本机座位**：${rp.mySeat}P · **扫描座位**：${seatsToScan.map((s) => `${s}P`).join(', ')}`);
      md.push('');

      console.log(`\n=== 诊断对局：${rp.file} (${rp.gameVersion}, ${rp.modeId}, self=${rp.mySeat}P) ===`);

      const roundRows = [];
      const deepItems = [];
      const selfScanItems = [];
      const instCache = new Map();
      const sortedRounds = [...rp.rounds.keys()].sort((a, b) => a - b);
      const isCoopMatch = rp.activeSeats.length > 1 || String(rp.modeId || '').includes('multi');
      let lastVerifiedSpeed = 2.0;

      for (const r of sortedRounds) {
        const rd = rp.rounds.get(r);
        for (const seat of seatsToScan) {
          // 跳过进战前已淘汰的座位（hp <= 0），避免用冻结棋盘按 0 漏误计误差
          if (rd.playerHpBySeat.has(seat) && rd.playerHpBySeat.get(seat) <= 0) continue;
          const snap = rd.snapsBySeat.get(seat);
          if (!snap || !snap.waveActions?.length || !snap.board?.length) continue;

          // 检查是否为 Boss 回合（跳过普通波次以外的回合）
          const effMode = own(ctx.raw.config?.modes, snap.modeId) ? snap.modeId : 'mode_multi_abyss';
          let gdTmp = ctx.gds.get(effMode);
          if (!gdTmp) { gdTmp = new mods.GameData(ctx.raw, effMode); ctx.gds.set(effMode, gdTmp); }
          const rc = gdTmp.roundCfg(r);
          if (!rc || rc.isBoss) continue;

          let built;
          try {
            built = buildSpecFromSnapshot(snap, ctx);
          } catch (err) {
            roundRows.push({ r, seat, error: err.message });
            continue;
          }

          const batch = await runBatchSeeds(ctx.pool, built.spec, built.playerId, r, seat, opts.seeds, 1.0);

          // 实机漏怪口径（兼容单人模式 & 联机模式；无协防包时队友真实漏怪未知，不回退填 0）
          const isSelf = seat === rp.mySeat;
          const hasAssist = rd.assistLeaksBySeat.has(seat);
          const assistLeaks = hasAssist ? rd.assistLeaksBySeat.get(seat) : null;
          const c337Leaks = isSelf ? rd.self337Leaks.length : null;
          const battleLeaks = isSelf && rd.selfActualBattle ? rd.selfActualBattle.leaks : null;
          const actLeaks = hasAssist
            ? assistLeaks
            : (isSelf ? (battleLeaks ?? c337Leaks ?? 0) : null);
          const leakSource = hasAssist
            ? (c337Leaks != null && c337Leaks !== assistLeaks ? `协防302=${assistLeaks} (337包=${c337Leaks})` : '协防302')
            : (isSelf ? (battleLeaks != null ? '311/337' : '337') : '无协防');

          const actKills = isSelf
            ? (rd.selfActualBattle?.kills ?? rd.self335Kills.length)
            : null;
          const err = actLeaks != null ? Math.abs(batch.mean - actLeaks) : null;
          const topLeaked = [...batch.enemyLeakCounts.entries()]
            .sort((a, b) => b[1] - a[1])
            .slice(0, 3)
            .map(([id, tot]) => `${ctx.raw.enemies?.[id]?.name || id}×${(tot / opts.seeds).toFixed(1)}`)
            .join(', ');

          const row = {
            r,
            seat,
            isSelf,
            actLeaks,
            leakSource,
            simMean: Number(batch.mean.toFixed(2)),
            simMin: batch.min,
            simMax: batch.max,
            err: err != null ? Number(err.toFixed(2)) : null,
            actKills,
            simKills: Number(batch.meanKills.toFixed(1)),
            scheduled: built.scheduledCount,
            topLeaked,
            simErrors: batch.errors,
            assistLeakedNames: (rd.assistLeakedEnemiesBySeat.get(seat) || []).map((e) => `${String(e.name || e.id).replace(/\s+/g, '')}×${e.count}`),
          };
          roundRows.push(row);

          const mark = err == null ? 'ℹ️' : (err >= opts.threshold ? '⚠️' : '✅');
          const actStr = actLeaks != null ? String(actLeaks).padStart(2) : '未知';
          const errStr = err != null ? err.toFixed(2) : '   -';
          console.log(
            `  ${mark} R${String(r).padStart(2)} ${seat}P | 实机漏=${actStr} (${leakSource}) | 模拟=${batch.mean.toFixed(2).padStart(5)} [${batch.min}..${batch.max}] | 误差=${errStr} | 击杀=${actKills ?? '-'}/${batch.meanKills.toFixed(1)}` +
            (topLeaked ? ` | 常漏: ${topLeaked}` : ''),
          );

          const wantDeep = opts.rounds
            ? opts.rounds.has(r)
            : ((err != null && err >= opts.threshold) || batch.errors > 0);
          if (wantDeep) {
            deepItems.push({ r, seat, rd, snap, built, batch, row });
          }
          if (opts.hiddenScan && isSelf && rd.self371.length > 0 && (!opts.rounds || opts.rounds.has(r))) {
            selfScanItems.push({ r, seat, rd, snap, built, batch, row, inDeep: wantDeep });
          }
        }
      }

      const validRows = roundRows.filter((x) => !x.error && x.err != null);
      const unknownRows = roundRows.filter((x) => !x.error && x.err == null);
      const mae = validRows.length ? validRows.reduce((s, x) => s + x.err, 0) / validRows.length : null;
      const maeR1_7Rows = validRows.filter((x) => x.r <= 7);
      const maeR1_7 = maeR1_7Rows.length ? maeR1_7Rows.reduce((s, x) => s + x.err, 0) / maeR1_7Rows.length : null;
      const exactCnt = validRows.filter((x) => x.err < 0.5).length;

      md.push('### L1 全回合误差总览');
      md.push(`- **汇总**：共 ${validRows.length} 个已验证常规回合${unknownRows.length ? `（另有 ${unknownRows.length} 个无协防队友回合未计入误差）` : ''} · **整体 MAE = ${mae != null ? mae.toFixed(3) : '-'}** · **前 7 回合 MAE = ${maeR1_7 != null ? maeR1_7.toFixed(3) : '-'}** · 精确命中（误差 < 0.5）：${exactCnt}/${validRows.length} · 异常回合（误差 ≥ ${opts.threshold}）：**${deepItems.length}**`);
      md.push('');
      md.push('| 回合 | 座位 | 实机漏怪 | 模拟均值 [区间] | 误差 | 击杀(实/模) | 模拟常漏怪 | 实机协防漏怪 |');
      md.push('|---:|:---:|---:|:---:|---:|:---:|---|---|');
      for (const x of roundRows) {
        if (x.error) {
          md.push(`| R${x.r} | ${x.seat}P | - | 错误：${x.error} | - | - | - | - |`);
          continue;
        }
        const flag = x.err != null && x.err >= opts.threshold ? '⚠️ ' : '';
        const actLeakTxt = x.actLeaks == null
          ? '未知 (无协防)'
          : (x.leakSource.includes('337包=') ? `${x.actLeaks} (${x.leakSource})` : `${x.actLeaks}`);
        const errTxt = x.err != null ? x.err.toFixed(2) : '-';
        const assistTxt = x.assistLeakedNames.length ? x.assistLeakedNames.slice(0, 4).join(', ') : '-';
        md.push(`| ${flag}R${x.r} | ${x.seat}P | ${actLeakTxt} | ${x.simMean.toFixed(2)} [${x.simMin}..${x.simMax}] | ${errTxt} | ${x.actKills ?? '-'} / ${x.simKills} | ${x.topLeaked || '-'} | ${assistTxt} |`);
      }
      md.push('');

      // L2 全回合隐藏偏差巡检（含 0 漏怪回合：Tier 0 静态 + Tier 2 单次 Trace 插件检测）
      const hiddenIssues = [];
      const matchFindings = [];
      const scannedTraceKeys = new Set();
      if (opts.hiddenScan && selfScanItems.length > 0) {
        for (const item of selfScanItems) {
          const { r, seat, rd, snap, built, batch, row, inDeep } = item;
          const cacheKey = `${r}:${seat}`;
          scannedTraceKeys.add(cacheKey);
          const inst = runInstrumentedBattle(
            built.spec,
            batch.repSeed,
            ctx.ds,
            snap,
            contentMod.KITS || {},
            kitsIndexMod.KIT_CHAR_IDS || {},
            kitsIndexMod.TIER_KIT_KEYS_BY_CHAR || {},
          );
          const speedInfo = estimateRealSpeed(rd, snap, inst.simUnitMap, inst.simDur, { isCoop: isCoopMatch, fallbackSpeed: lastVerifiedSpeed });
          if (speedInfo.verified) lastVerifiedSpeed = speedInfo.speed;
          const rawReal = extractRealEvents(rd, snap, speedInfo.speed, 0);
          const realWallDur = rd.startT != null && rd.endT != null ? (rd.endT - rd.startT) / 1000 : 0;
          const t0Offset = estimateT0Offset(rawReal.opSummary, inst.simOpSummary, realWallDur, inst.simDur, speedInfo.speed);
          const realData = t0Offset > 0 ? extractRealEvents(rd, snap, speedInfo.speed, t0Offset) : rawReal;
          const panelRes = evaluate371Panels(rd, snap, inst, speedInfo, t0Offset);
          const missedSkills = detectMissedSkillTriggers(realData.opSummary, inst.simOpSummary);
          const realScale302 = computeScaleFrom302(rd.enemyEffects302, ctx.raw);
          const simScale = { hpMul: built.scale.hpMul ?? 1, atkMul: built.scale.atkMul ?? 1, speedMul: built.scale.speedMul ?? 1, aspdAdd: built.scale.aspdAdd ?? 0 };
          const enemyAudit = auditEnemies(built.spawns, inst.spawnedEnemyCounts, ctx.raw, enemyRegistries);
          let scaleDiff = null;
          if (realScale302) {
            const hpRel = Math.abs(simScale.hpMul - realScale302.hpMul) / Math.max(0.01, realScale302.hpMul);
            const atkRel = Math.abs(simScale.atkMul - realScale302.atkMul) / Math.max(0.01, realScale302.atkMul);
            const spdRel = Math.abs(simScale.speedMul - realScale302.speedMul) / Math.max(0.01, realScale302.speedMul);
            const aspdDiff = Math.abs(simScale.aspdAdd - (realScale302.aspdAdd ?? 0));
            if (hpRel > 0.02 || atkRel > 0.02 || spdRel > 0.02 || aspdDiff > 0.5) {
              scaleDiff = { real: realScale302, sim: simScale };
            }
          }
          // Tier 0 静态检测 + Tier 2 单次 Trace 订阅检测（0 额外仿真）
          const roundFindings = [
            ...runDetectors(STATIC_DETECTORS, {
              round: r,
              seat,
              gameVersion: rp.gameVersion,
              modeId: built.modeId,
              realScale302,
              simScale,
              enemyAudit,
            }),
            ...runDetectors(TRACE_DETECTORS, {
              round: r,
              seat,
              modeId: built.modeId,
              simErrors: inst.errors.length + (batch.errors || 0),
              genericOps: inst.genericOps,
              panelDiffs: panelRes.panelDiffs,
              missedSkills,
              realOps: realData.opSummary,
              simOps: inst.simOpSummary,
              err: row.err,
            }),
          ];
          matchFindings.push(...roundFindings);
          instCache.set(cacheKey, { inst, speedInfo, t0Offset, realData, panelRes, missedSkills, enemyAudit, roundFindings });
          if (panelRes.panelDiffs.length > 0 || missedSkills.length > 0 || scaleDiff || inst.errors.length > 0 || enemyAudit.missingKit.length > 0) {
            hiddenIssues.push({
              round: r,
              seat,
              inDeep,
              actLeaks: row.actLeaks,
              simMean: row.simMean,
              panelDiffs: panelRes.panelDiffs.map((d) => ({ name: d.name, chessId: d.chessId, realAtk: d.realAtk, simAtk: d.simAtk, atkDiff: d.atkDiff, realAspd: d.realAspd, simAspd: d.simAspd, aspdDiff: d.aspdDiff })),
              missedSkills,
              missingEnemyKits: enemyAudit.missingKit.map((e) => ({ key: e.key, name: e.name, count: e.count, derived: Boolean(e.derived) })),
              scaleDiff,
              errors: inst.errors.length,
            });
          }
        }
        const aggSelf = aggregateFindings([{ file: rp.file, findings: matchFindings }], knownFindings);
        md.push(`### L2 全回合分级体检（本机 ${selfScanItems.length} 个回合，含 0 漏怪回合）`);
        if (aggSelf.activeDirect.length === 0 && aggSelf.activeClue.length === 0 && aggSelf.mutedKnownBugs.length === 0) {
          md.push(`- ✅ 全部 ${selfScanItems.length} 个本机回合无显式报错或显著线索${aggSelf.lowCount ? `（另有 ${aggSelf.lowCount} 条后期微差/低波动已折叠）` : ''}`);
        } else {
          if (aggSelf.activeDirect.length) {
            md.push(`- 🔴 **显式直达报错（${aggSelf.activeDirect.length} 类）**：`);
            for (const x of aggSelf.activeDirect) {
              md.push(`  - \`${x.fingerprint}\`（${x.roundCount} 回合）：${x.sampleSummary}`);
            }
          }
          if (aggSelf.activeClue.length) {
            md.push(`- 🟡 **强线索（${aggSelf.activeClue.length} 类）**：`);
            for (const x of aggSelf.activeClue.slice(0, 10)) {
              md.push(`  - \`${x.fingerprint}\`（${x.roundCount} 回合）：${x.sampleSummary}`);
            }
            if (aggSelf.activeClue.length > 10) {
              md.push(`  - *...其余 ${aggSelf.activeClue.length - 10} 类线索已省略，详见 JSON*`);
            }
          }
          if (aggSelf.mutedKnownBugs.length || aggSelf.mutedNoiseCount || aggSelf.lowCount) {
            md.push(`- 📦 **已静默/折叠**：已知旧账 ${aggSelf.mutedKnownBugs.length} 类（${aggSelf.mutedKnownBugCount} 条） · 观测噪音 ${aggSelf.mutedNoiseCount} 条 · 微差/波动 ${aggSelf.lowCount} 条`);
          }
          console.log(`  [L2分级体检] 🔴显式=${aggSelf.activeDirect.length}类 | 🟡线索=${aggSelf.activeClue.length}类 | 📦已知=${aggSelf.mutedKnownBugs.length}类 | ⚪微差=${aggSelf.lowCount}`);
        }
        md.push('');
      }

      // 对异常回合（或 --round 指定回合）执行 L2–L5 深度分析
      const deepReports = [];
      if (deepItems.length) {
        md.push(`### L2–L5 异常回合深度诊断（共 ${deepItems.length} 项）`);
        md.push('');
      }

      for (const item of deepItems) {
        const { r, seat, rd, snap, built, batch, row } = item;
        const cached = instCache.get(`${r}:${seat}`);
        const inst = cached?.inst ?? runInstrumentedBattle(
          built.spec,
          batch.repSeed,
          ctx.ds,
          snap,
          contentMod.KITS || {},
          kitsIndexMod.KIT_CHAR_IDS || {},
          kitsIndexMod.TIER_KIT_KEYS_BY_CHAR || {},
        );

        // L2：检查实机 302 敌方强化倍率 vs 模拟 gd.enemyScale
        const realScale302 = computeScaleFrom302(rd.enemyEffects302, ctx.raw);
        const simScale = {
          hpMul: built.scale.hpMul ?? 1,
          atkMul: built.scale.atkMul ?? 1,
          speedMul: built.scale.speedMul ?? 1,
          aspdAdd: built.scale.aspdAdd ?? 0,
        };
        let scaleMismatch = null;
        if (realScale302) {
          const hpRel = Math.abs(simScale.hpMul - realScale302.hpMul) / Math.max(0.01, realScale302.hpMul);
          const atkRel = Math.abs(simScale.atkMul - realScale302.atkMul) / Math.max(0.01, realScale302.atkMul);
          const spdRel = Math.abs(simScale.speedMul - realScale302.speedMul) / Math.max(0.01, realScale302.speedMul);
          const aspdDiff = Math.abs(simScale.aspdAdd - (realScale302.aspdAdd ?? 0));
          if (hpRel > 0.02 || atkRel > 0.02 || spdRel > 0.02 || aspdDiff > 0.5) {
            let exactBatch = null;
            if (opts.perturb) {
              const exactSpec = {
                ...built.spec,
                spawns: built.spec.spawns.map((s) => ({
                  ...s,
                  mods: { ...(s.mods || {}), hpMul: realScale302.hpMul, atkMul: realScale302.atkMul, speedMul: realScale302.speedMul, aspdAdd: realScale302.aspdAdd ?? 0 },
                })),
              };
              exactBatch = await runBatchSeeds(ctx.pool, exactSpec, built.playerId, r, seat, Math.min(4, opts.seeds), 1.0);
            }
            scaleMismatch = { real: realScale302, sim: simScale, exactBatch };
          }
        }

        // L4 先估算实机倍速与读条偏移（供 L2 面板时间窗口核对与 L4 时间线对齐共用）
        let speedInfo = cached?.speedInfo ?? null;
        let t0Offset = cached?.t0Offset ?? 0;
        let realData = cached?.realData ?? null;
        if (!realData && seat === rp.mySeat && rd.self371.length > 0) {
          speedInfo = estimateRealSpeed(rd, snap, inst.simUnitMap, inst.simDur, { isCoop: isCoopMatch, fallbackSpeed: lastVerifiedSpeed });
          if (speedInfo.verified) lastVerifiedSpeed = speedInfo.speed;
          const rawReal = extractRealEvents(rd, snap, speedInfo.speed, 0);
          const realWallDur = rd.startT != null && rd.endT != null ? (rd.endT - rd.startT) / 1000 : 0;
          t0Offset = estimateT0Offset(rawReal.opSummary, inst.simOpSummary, realWallDur, inst.simDur, speedInfo.speed);
          realData = t0Offset > 0 ? extractRealEvents(rd, snap, speedInfo.speed, t0Offset) : rawReal;
        }

        // L2：面板比对（复用 evaluate371Panels）
        const panelRes = cached?.panelRes ?? (seat === rp.mySeat ? evaluate371Panels(rd, snap, inst, speedInfo, t0Offset) : { panelDiffs: [], panelChecked: [], first371Meta: null });
        const { panelDiffs, panelChecked, first371Meta } = panelRes;

        // L3：敌人（含衍生怪）与装备/盟约/策略静态体检（优先复用 L2 缓存）
        const enemyAudit = cached?.enemyAudit ?? auditEnemies(built.spawns, inst.spawnedEnemyCounts, ctx.raw, enemyRegistries);
        const unknownItems = [];
        for (const u of snap.board || []) {
          for (const id of u.items || []) {
            if (!own(ctx.raw.items, id)) unknownItems.push(`${u.name}:${id}`);
          }
        }
        const unknownBonds = (snap.bonds || []).filter((b) => !own(ctx.raw.bonds, b.id)).map((b) => b.id);

        // L4：首个分叉点
        let firstDivergence = '';
        if (realData) {
          firstDivergence = detectFirstDivergence(
            scaleMismatch,
            panelDiffs,
            enemyAudit,
            realData.events,
            inst.events,
            realData.opSummary,
            inst.simOpSummary,
            row.actLeaks,
            row.simMean,
          );
        } else {
          firstDivergence = scaleMismatch
            ? `敌方强化倍率不一致：实机 302 (hp×${scaleMismatch.real.hpMul.toFixed(3)}, atk×${scaleMismatch.real.atkMul.toFixed(3)}, spd×${scaleMismatch.real.speedMul}) vs 模拟 (hp×${scaleMismatch.sim.hpMul.toFixed(3)}, atk×${scaleMismatch.sim.atkMul.toFixed(3)}, spd×${scaleMismatch.sim.speedMul})`
            : (enemyAudit.missingKit.length
                ? `存在未实现机制的敌人：${enemyAudit.missingKit.map((e) => `${e.name}(${e.key})`).join('、')}`
                : (seat !== rp.mySeat ? '队友座位无战中 c2s:371 遥测，建议查看 L2/L3 体检与 L5 敏感性' : '本回合未捕获 c2s:371 遥测'));
        }

        // L5：±5% 攻血敏感性扰动 + 单因子敌方 kit 消融
        let perturbLow = null;
        let perturbHigh = null;
        if (opts.perturb) {
          const pSeeds = Math.min(4, opts.seeds);
          [perturbLow, perturbHigh] = await Promise.all([
            runBatchSeeds(ctx.pool, built.spec, built.playerId, r, seat, pSeeds, 0.95),
            runBatchSeeds(ctx.pool, built.spec, built.playerId, r, seat, pSeeds, 1.05),
          ]);
        }
        let ablation = [];
        if (opts.ablate && row.err != null && row.err >= 1.5 && !scaleMismatch && enemyAudit.missingKit.length === 0 && enemyAudit.covered.length > 0) {
          ablation = runEnemyKitAblation(
            built.spec,
            built.playerId,
            r,
            seat,
            ctx.ds,
            ctx.raw,
            enemyAudit.covered,
            row.simMean,
            row.actLeaks,
            Math.min(3, opts.seeds),
          );
        }

        const category = classifyAnomaly({
          scaleMismatch,
          panelDiffs,
          modeFallback: built.modeFallback,
          assumptions: built.assumptions,
          enemyAudit,
          genericOps: inst.genericOps,
          minLeaks: row.simMin,
          maxLeaks: row.simMax,
          actLeaks: row.actLeaks,
          perturbLow,
          perturbHigh,
        });

        console.log(`    ↳ [R${r} ${seat}P] 归类: ${category}`);
        console.log(`      首分叉: ${firstDivergence}`);

        // 写入 Markdown 深度区块
        md.push(`#### R${r} · ${seat}P（实机漏 **${row.actLeaks ?? '未知'}** vs 模拟 **${row.simMean.toFixed(2)} [${row.simMin}..${row.simMax}]**，误差 ${row.err != null ? row.err.toFixed(2) : '-'}）`);
        md.push(`- **自动归类**：${category}`);
        md.push(`- **首个分叉线索**：${firstDivergence}`);
        md.push(`- **L2 模式与波次**：\`mode=${built.modeId}\`${built.modeFallback ? ' ⚠️(fallback!)' : ''} · \`wave=${built.waveObj.templateId}\` · 模拟缩放 \`hp×${simScale.hpMul.toFixed(3)}, atk×${simScale.atkMul.toFixed(3)}, spd×${simScale.speedMul}${simScale.aspdAdd ? `, aspd+${simScale.aspdAdd}` : ''}\` · 策略 \`${snap.bandId || '-'}\` / 指令 \`${snap.commandEffectId || '-'}\` · 计划刷怪 ${built.scheduledCount}（悬赏/特殊 ${built.activeBounties.length} 组）`);
        if (scaleMismatch) {
          const exactTxt = scaleMismatch.exactBatch
            ? ` → 换用实机倍率后模拟漏怪变为 **${scaleMismatch.exactBatch.mean.toFixed(2)} [${scaleMismatch.exactBatch.min}..${scaleMismatch.exactBatch.max}]**（实机 **${row.actLeaks}**）`
            : '';
          md.push(`- **L2 敌方倍率核对（s2c:302）**：❌ **实机 302 词缀倍率与模拟模式表不一致！** 实机 \`hp×${scaleMismatch.real.hpMul.toFixed(3)}, atk×${scaleMismatch.real.atkMul.toFixed(3)}, spd×${scaleMismatch.real.speedMul}${scaleMismatch.real.aspdAdd ? `, aspd+${scaleMismatch.real.aspdAdd}` : ''}\`${exactTxt}`);
        } else if (realScale302) {
          md.push(`- **L2 敌方倍率核对（s2c:302）**：✅ 实机 302 词缀倍率（\`hp×${realScale302.hpMul.toFixed(3)}, atk×${realScale302.atkMul.toFixed(3)}, spd×${realScale302.speedMul}${realScale302.aspdAdd ? `, aspd+${realScale302.aspdAdd}` : ''}\`）与模拟一致`);
        }
        if (built.assumptions.length) md.push(`- **L2 估算假设**：${built.assumptions.join('；')}`);
        if (rd.enemyEffects302.length) {
          md.push(`- **L2 实机 302 敌方词缀**：${rd.enemyEffects302.map((e) => `\`${e.id}\`×${e.count}`).join(', ')}`);
        }
        if (snap.pickedBuffChoices?.length) {
          md.push(`- **L2 机变 Buff**：${snap.pickedBuffChoices.map((c) => `\`${c.id}\`(${c.seat}P)`).join(', ')}`);
        }
        if (inst.errors.length) {
          md.push(`- **引擎运行报错**：⚠️ ${inst.errors.length} 条（${inst.errors.slice(0, 3).map((e) => e.message || String(e)).join(' | ')}）`);
        }

        // L2 面板结果
        if (panelChecked.length > 0) {
          const metaNote = first371Meta ? `，首条 371 采于进战后墙钟 ${first371Meta.wallDt.toFixed(1)}s / 约游戏 ${first371Meta.estGt.toFixed(1)}s` : '';
          if (panelDiffs.length === 0) {
            md.push(`- **L2 面板核对（c2s:371）**：✅ 已核对 ${panelChecked.length} 名干员 ATK/ASPD，与实机对齐${metaNote}`);
          } else {
            md.push(`- **L2 面板核对（c2s:371）**：❌ 发现 **${panelDiffs.length}/${panelChecked.length}** 名干员面板偏差${metaNote}：`);
            for (const d of panelDiffs) {
              const ld = d.loadout ? `type=${d.loadout.charType},sk=${d.loadout.skillIndex},pot=${d.loadout.potentialRank},eq=${d.loadout.currentEquip || '-'},cult=${d.loadout.cultivateEffectId || '-'}` : '无300';
              md.push(`  - **${d.name}** (\`${d.chessId}\`): 实机 ATK=${d.realAtk} / ASPD=${d.realAspd} vs 模拟最接近(t=${d.simAtT}s) ATK=${d.simAtk} (${d.atkDiff >= 0 ? '+' : ''}${d.atkDiff}) / ASPD=${d.simAspd} (${d.aspdDiff >= 0 ? '+' : ''}${d.aspdDiff}) · 开战t=0(${d.simStartAtk}/${d.simStartAspd}) · \`${ld}\` · items=[${d.items.join(',')}] · buffs=[${d.buffs.slice(0, 6).join(',')}]`);
            }
          }
        }

        // L3 机制体检结果
        if (enemyAudit.missingKit.length === 0 && inst.genericOps.length === 0 && !unknownItems.length && !unknownBonds.length) {
          md.push(`- **L3 机制体检**：✅ 本回合 ${enemyAudit.covered.length} 种敌人（含衍生怪）与全部上阵干员/装备/盟约均已覆盖`);
        } else {
          if (enemyAudit.missingKit.length > 0) {
            md.push(`- **L3 缺 Kit 敌人（高危）**：`);
            for (const e of enemyAudit.missingKit) {
              md.push(`  - ❌ **${e.name}** (\`${e.key}\`${e.derived ? '，衍生怪' : ` ×${e.count}`}) — ${e.reason}`);
              if (e.abilities.length) md.push(`    - 能力：${e.abilities.join(' / ')}`);
              if (e.talentKeys.length) md.push(`    - talents.bb：\`${e.talentKeys.join(', ')}\``);
              if (e.skills.length) md.push(`    - skills：\`${e.skills.join(', ')}\``);
            }
          }
          if (inst.genericOps.length > 0) {
            md.push(`- **L3 落入通用白板的干员**：${inst.genericOps.map((o) => `⚠️ ${o.name}(\`${o.chessId}\`/\`${o.charId}\`, sk=\`${o.skillId}\`)`).join('、')}`);
          }
          if (unknownItems.length) md.push(`- **L3 未识别装备**：${unknownItems.join(', ')}`);
          if (unknownBonds.length) md.push(`- **L3 未识别盟约**：${unknownBonds.join(', ')}`);
        }

        // L5 敏感性结果 + 单因子敌方 kit 消融
        if (perturbLow && perturbHigh) {
          md.push(`- **L5 敏感性扰动（4 种子）**：敌方攻血 ×0.95 → **${perturbLow.mean.toFixed(2)} [${perturbLow.min}..${perturbLow.max}]** ｜ 基准 → **${row.simMean.toFixed(2)} [${row.simMin}..${row.simMax}]** ｜ ×1.05 → **${perturbHigh.mean.toFixed(2)} [${perturbHigh.min}..${perturbHigh.max}]**`);
        }
        if (ablation.length > 0) {
          const parts = ablation.slice(0, 3).map((a) => `屏蔽 \`${a.name}(${a.key})\`${a.resetImplicitRange ? ' kit+隐式射程' : ' kit'} → **${a.mean.toFixed(2)} [${a.min}..${a.max}]**（Δ=${a.delta >= 0 ? '+' : ''}${a.delta.toFixed(2)}）`);
          md.push(`- **L5 单因子敌方机制消融（3 种子）**：${parts.join(' ｜ ')}`);
        }

        // L4 干员生死与时间线对照（仅本机座位有 371）
        if (realData) {
          md.push(`- **L4 时间线对齐**（估算实机倍速 **${speedInfo.speed}x**，来源：${speedInfo.source}，已扣除开战读条偏移 **${t0Offset.toFixed(1)}s**；代表种子 \`${batch.repSeed}\` 漏 ${inst.leaks} 怪，模拟时长 ${inst.simDur.toFixed(1)}s）：`);
          md.push('');
          md.push('  | 干员 | 站位 | 实机阵亡(首死) | 模拟阵亡(首死) | 实机首技 | 模拟首技 | 模拟输出 / 承伤 |');
          md.push('  |---|:---:|:---:|:---:|:---:|:---:|---:|');
          for (const [uid, ro] of realData.opSummary) {
            const so = inst.simOpSummary.get(uid);
            const rDead = ro.deaths ? `${ro.deaths}次 (${ro.firstDeathGt.toFixed(1)}s)` : `存活(最低${ro.minHpPct}%)`;
            const sDead = so ? (so.deaths ? `${so.deaths}次 (${so.firstDeathGt.toFixed(1)}s)` : `存活(最低${so.minHpPct}%)`) : '-';
            const rSk = ro.firstSkillGt != null ? `${ro.firstSkillGt.toFixed(1)}s` : '-';
            const sSk = so?.firstSkillGt != null ? `${so.firstSkillGt.toFixed(1)}s` : '-';
            const diffFlag = (ro.deaths > 0) !== ((so?.deaths || 0) > 0) ? '⚠️ ' : '';
            md.push(`  | ${diffFlag}${ro.name} | ${ro.pos} | ${rDead} | ${sDead} | ${rSk} | ${sSk} | ${so ? `${so.dmg} / ${so.taken}` : '-'} |`);
          }
          md.push('');

          // 精简关键事件时间线（合并实机与模拟的阵亡、大额掉血、漏怪、晕眩/元素爆发，限 22 条）
          const keyKinds = new Set(['OP_DEAD', 'OP_HURT', 'LEAK', 'OP_CC', 'OP_BURST']);
          const merged = [
            ...realData.events.filter((e) => keyKinds.has(e.kind)),
            ...inst.events.filter((e) => keyKinds.has(e.kind)),
          ].sort((a, b) => a.gt - b.gt).slice(0, 22);
          if (merged.length) {
            md.push('  <details><summary>关键战斗事件时间线（实机换算游戏秒 vs 模拟，前 22 条）</summary>');
            md.push('');
            md.push('  ```text');
            for (const ev of merged) {
              md.push(`  [t=${ev.gt.toFixed(1).padStart(5)}s] [${ev.side.padEnd(4)}] ${ev.text}`);
            }
            md.push('  ```');
            md.push('  </details>');
            md.push('');
          }

          // 逐怪击杀流（c2s:335 vs 模拟）与战中面板跃变（c2s:371）
          if (realData.realKills.length || inst.simKills.length || realData.realStatJumps.length) {
            md.push(`  <details><summary>逐怪击杀（实机 335: ${realData.realKills.length} / 模拟: ${inst.simKills.length}）与战中面板跃变（${realData.realStatJumps.length} 条）</summary>`);
            md.push('');
            md.push('  ```text');
            if (realData.realKills.length) {
              md.push('  [REAL 335 击杀顺序]');
              for (const k of realData.realKills.slice(0, 20)) {
                md.push(`    t=${String(k.gt.toFixed(1)).padStart(5)}s (wall=${k.wallDt.toFixed(2)}s) #${k.enemyUid} <- ${k.killerLabel}`);
              }
              if (realData.realKills.length > 20) md.push(`    ... (其余 ${realData.realKills.length - 20} 条已省略)`);
            }
            if (inst.simKills.length) {
              md.push('  [SIM 击杀顺序]');
              for (const k of inst.simKills.slice(0, 20)) {
                md.push(`    t=${String(k.gt.toFixed(1)).padStart(5)}s ${k.name}(${k.defId}) <- ${k.killerLabel}`);
              }
              if (inst.simKills.length > 20) md.push(`    ... (其余 ${inst.simKills.length - 20} 条已省略)`);
            }
            if (realData.realStatJumps.length) {
              md.push('  [REAL 371 战中面板跃变]');
              for (const j of realData.realStatJumps.slice(0, 20)) {
                md.push(`    t=${String(j.gt.toFixed(1)).padStart(5)}s ${j.label} ATK ${j.prevAtk}→${j.atk} / ASPD ${j.prevAspd}→${j.aspd}`);
              }
              if (realData.realStatJumps.length > 20) md.push(`    ... (其余 ${realData.realStatJumps.length - 20} 条已省略)`);
            }
            md.push('  ```');
            md.push('  </details>');
            md.push('');
          }
        }
        md.push('');

        // 补充未经过 L2 巡检的回合（如队友座位/无 371 回合）的静态与 Trace Findings，以及 Tier 3 深度 Findings
        const dk = `${r}:${seat}`;
        let baseRoundFindings = cached?.roundFindings || [];
        if (!scannedTraceKeys.has(dk)) {
          baseRoundFindings = [
            ...runDetectors(STATIC_DETECTORS, {
              round: r,
              seat,
              gameVersion: rp.gameVersion,
              modeId: built.modeId,
              realScale302,
              simScale,
              enemyAudit,
            }),
            ...runDetectors(TRACE_DETECTORS, {
              round: r,
              seat,
              modeId: built.modeId,
              simErrors: inst.errors.length + (batch.errors || 0),
              genericOps: inst.genericOps,
              panelDiffs,
              missedSkills: realData ? detectMissedSkillTriggers(realData.opSummary, inst.simOpSummary) : [],
              realOps: realData?.opSummary || null,
              simOps: inst.simOpSummary,
              err: row.err,
            }),
          ];
          matchFindings.push(...baseRoundFindings);
        }
        const hasDirectThisRound = baseRoundFindings.some((f) => f.level === 'DIRECT');
        const deepFindings = runDetectors(DEEP_DETECTORS, {
          round: r,
          seat,
          waveId: built.waveObj?.templateId || '',
          actLeaks: row.actLeaks,
          simMean: row.simMean,
          simMin: row.simMin,
          simMax: row.simMax,
          perturbLow,
          perturbHigh,
          ablation,
          hasDirect: hasDirectThisRound,
        });
        matchFindings.push(...deepFindings);

        deepReports.push({
          round: r,
          seat,
          category,
          firstDivergence,
          panelDiffs,
          missingEnemyKits: enemyAudit.missingKit,
          genericOps: inst.genericOps,
          perturb: perturbLow && perturbHigh ? {
            low: { mean: perturbLow.mean, min: perturbLow.min, max: perturbLow.max },
            high: { mean: perturbHigh.mean, min: perturbHigh.min, max: perturbHigh.max },
          } : null,
          ablation,
        });
      }

      jsonReport.matches.push({
        file: rp.file,
        source: rp.source,
        has300: rp.has300,
        gameVersion: rp.gameVersion,
        modeId: rp.modeId,
        mapId: rp.mapId,
        mySeat: rp.mySeat,
        verifiedRounds: validRows.length,
        mae: mae != null ? Number(mae.toFixed(3)) : null,
        maeR1_7: maeR1_7 != null ? Number(maeR1_7.toFixed(3)) : null,
        findings: matchFindings,
        hiddenIssues,
        rounds: roundRows,
        deep: deepReports,
      });
    }
  } finally {
    await Promise.all([...versionCtx.values()].map((ctx) => ctx.pool.close().catch(() => {})));
  }

  const elapsed = ((performance.now() - tStart) / 1000).toFixed(1);
  md.push(`---`);
  md.push(`*诊断完成，总耗时 ${elapsed}s。*`);
  const mdText = `${md.join('\n')}\n`;

  if (opts.out) {
    const outPath = path.resolve(opts.out);
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, mdText, 'utf8');
    console.log(`\n[done] Markdown 诊断报告已保存：${outPath}（耗时 ${elapsed}s）`);
  } else {
    console.log(`\n[done] 诊断完成（耗时 ${elapsed}s）。如需保存完整 Markdown 报告，请加 --out report.md`);
  }
  if (opts.jsonOut) {
    const jPath = path.resolve(opts.jsonOut);
    fs.mkdirSync(path.dirname(jPath), { recursive: true });
    fs.writeFileSync(jPath, `${JSON.stringify(jsonReport, null, 2)}\n`, 'utf8');
    console.log(`[done] JSON 报告已保存：${jPath}`);
  }
}

if (import.meta.main ?? (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)) {
  main().catch((err) => {
    console.error('[diagnose-sim] 运行失败:', err);
    process.exit(1);
  });
}
