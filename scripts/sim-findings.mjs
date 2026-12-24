/**
 * 模拟器校验分级检测器、指纹聚类与声明式已知/噪音治理模块
 *
 * 设计原则：
 *   1. 四级成本漏斗：
 *      - Tier 0 (static) : 0 仿真耗时（L0 模块、302 敌方倍率、L3 白板敌人）
 *      - Tier 2 (trace)  : 共用单次 runInstrumentedBattle 内存 Trace（面板、未开技、生死反转、白板干员、报错）
 *      - Tier 3 (deep)   : 仅异常/指定回合按需运行（扰动分类、单因子敌方消融），永不进全盘默认回归
 *   2. 三级结论分级：
 *      - DIRECT : 确定性显式报错，直接定位修改点
 *      - CLUE   : 高信噪比强线索，跨局聚类后按复现频次排序
 *      - LOW    : 临界随机波动 / 后期微差，默认折叠不抢注意力
 *   3. 声明式静默治理（debug/sim-known-findings.json）：
 *      - known_bug      : 已知暂未修旧账，折叠静默；若全盘 0 命中则高亮提示“可关闭旧账”
 *      - expected_noise : 已证实观测噪音，静默过滤不污染门禁
 */

import fs from 'node:fs';
import path from 'node:path';
import { LIVE_ROOT } from './sim-record-sources.mjs';

export const DEFAULT_KNOWN_FINDINGS_PATH = path.join(LIVE_ROOT, 'debug', 'sim-known-findings.json');

export const LEVEL_ORDER = { DIRECT: 0, CLUE: 1, LOW: 2 };

/** 归一化干员棋子 ID：去除普/精锐后缀 _a / _b，使同干员形态聚类到同一根因指纹 */
export function baseChessIdOf(chessId) {
  return String(chessId || '').replace(/_[ab]$/, '');
}

/** 构造标准 Finding 对象 */
export function makeFinding({
  level,
  tier,
  code,
  fingerprint,
  round = null,
  seat = null,
  summary,
  evidence = null,
}) {
  return {
    level,
    tier,
    code,
    fingerprint,
    round,
    seat,
    summary,
    ...(evidence ? { evidence } : {}),
  };
}

// ============================================================================
// Tier 0 · 静态/协议直检（0 仿真耗时）
// ============================================================================

export function detectScaleMismatch({ round, seat, gameVersion, modeId, realScale302, simScale }) {
  if (!realScale302 || !simScale) return [];
  const hpSim = simScale.hpMul ?? 1;
  const atkSim = simScale.atkMul ?? 1;
  const spdSim = simScale.speedMul ?? 1;
  const aspdSim = simScale.aspdAdd ?? 0;
  const aspdReal = realScale302.aspdAdd ?? 0;
  const axes = [];
  if (Math.abs(hpSim - realScale302.hpMul) / Math.max(0.01, realScale302.hpMul) > 0.02) axes.push('hp');
  if (Math.abs(atkSim - realScale302.atkMul) / Math.max(0.01, realScale302.atkMul) > 0.02) axes.push('atk');
  if (Math.abs(spdSim - realScale302.speedMul) / Math.max(0.01, realScale302.speedMul) > 0.02) axes.push('spd');
  if (Math.abs(aspdSim - aspdReal) > 0.5) axes.push('aspd');
  if (!axes.length) return [];

  const ver = gameVersion || 'unknown';
  const mode = modeId || 'unknown';
  const axisKey = axes.join('+');
  return [makeFinding({
    level: 'DIRECT',
    tier: 'static',
    code: 'SCALE_MISMATCH',
    fingerprint: `SCALE_MISMATCH:${ver}:${mode}`,
    round,
    seat,
    summary: `302 敌方倍率与模拟不一致（${ver}/${mode} ${axisKey}：实机 hp×${realScale302.hpMul.toFixed(2)} atk×${realScale302.atkMul.toFixed(2)} spd×${realScale302.speedMul}${aspdReal ? ` aspd+${aspdReal}` : ''} vs 模拟 hp×${hpSim.toFixed(2)} atk×${atkSim.toFixed(2)} spd×${spdSim}${aspdSim ? ` aspd+${aspdSim}` : ''}）`,
    evidence: {
      gameVersion: ver,
      modeId: mode,
      axes,
      real: { hpMul: Number(realScale302.hpMul.toFixed(3)), atkMul: Number(realScale302.atkMul.toFixed(3)), speedMul: realScale302.speedMul, ...(aspdReal ? { aspdAdd: aspdReal } : {}) },
      sim: { hpMul: Number(hpSim.toFixed(3)), atkMul: Number(atkSim.toFixed(3)), speedMul: spdSim, ...(aspdSim ? { aspdAdd: aspdSim } : {}) },
    },
  })];
}

export function detectMissingEnemyKits({ round, seat, enemyAudit }) {
  const out = [];
  for (const e of enemyAudit?.missingKit || []) {
    out.push(makeFinding({
      level: 'DIRECT',
      tier: 'static',
      code: 'MISSING_ENEMY_KIT',
      fingerprint: `MISSING_ENEMY_KIT:${e.key}`,
      round,
      seat,
      summary: `敌人缺 kit（白板）：${e.name}(${e.key}${e.derived ? ',衍生' : `×${e.count}`}) — ${e.reason}`,
      evidence: { key: e.key, name: e.name, count: e.count, derived: Boolean(e.derived), reason: e.reason },
    }));
  }
  return out;
}

export const STATIC_DETECTORS = [
  detectScaleMismatch,
  detectMissingEnemyKits,
];

// ============================================================================
// Tier 2 · 单次 Trace 订阅检测器（共用 1 遍 runInstrumentedBattle，0 额外仿真）
// ============================================================================

export function detectSimRuntimeErrors({ round, seat, simErrors }) {
  if (!simErrors || simErrors <= 0) return [];
  return [makeFinding({
    level: 'DIRECT',
    tier: 'trace',
    code: 'SIM_ERROR',
    fingerprint: `SIM_ERROR:R${round}`,
    round,
    seat,
    summary: `模拟运行期报错 ${simErrors} 次`,
    evidence: { count: simErrors },
  })];
}

export function detectGenericOpKits({ round, seat, genericOps }) {
  const out = [];
  const seen = new Set();
  for (const g of genericOps || []) {
    const baseId = baseChessIdOf(g.chessId);
    if (!baseId || seen.has(baseId)) continue;
    seen.add(baseId);
    out.push(makeFinding({
      level: 'DIRECT',
      tier: 'trace',
      code: 'GENERIC_OP_KIT',
      fingerprint: `GENERIC_OP_KIT:${baseId}`,
      round,
      seat,
      summary: `干员退回白板通用攻击：${g.name}(${g.chessId})`,
      evidence: { chessId: g.chessId, baseChessId: baseId, name: g.name },
    }));
  }
  return out;
}

/**
 * 面板偏差分级（ATK 与 ASPD 均采用“相对误差 + 绝对下限”双阈值，消除后期高数值/高攻速微差刷屏）：
 *   - 同回合 >= 3 名干员同向偏移 >= 3.0% ATK（且 >= 12）或 >= 5.0% ASPD（且 >= 8）：DIRECT (PANEL_SYSTEMIC)
 *   - 单干员明显偏差（ATK >= 8.0% 且 >= 25，或 ASPD >= 12.0% 且 >= 15）：DIRECT (PANEL_DIFF)
 *   - 单干员中等偏差（ATK >= 3.5% 且 >= 12，或 ASPD >= 5.0% 且 >= 8）：CLUE (PANEL_DIFF)
 *   - 更小的后期高数值/叠层时序漂移：降级为 LOW，默认折叠
 */
export function detectPanelFindings({ round, seat, panelDiffs, modeId }) {
  if (!panelDiffs?.length) return [];
  const out = [];

  // 先检测同回合多干员同向系统性偏移
  const atkLowOps = [];
  const atkHighOps = [];
  const aspdLowOps = [];
  const aspdHighOps = [];
  for (const d of panelDiffs) {
    const absAtk = Math.abs(d.atkDiff || 0);
    const absAspd = Math.abs(d.aspdDiff || 0);
    const atkRel = d.realAtk > 0 ? absAtk / d.realAtk : 0;
    const aspdRel = d.realAspd > 0 ? absAspd / d.realAspd : 0;
    if (atkRel >= 0.03 && absAtk >= 12) {
      if (d.atkDiff < 0) atkLowOps.push({ ...d, atkRel });
      else atkHighOps.push({ ...d, atkRel });
    }
    if (aspdRel >= 0.05 && absAspd >= 8) {
      if (d.aspdDiff < 0) aspdLowOps.push({ ...d, aspdRel });
      else aspdHighOps.push({ ...d, aspdRel });
    }
  }

  const coveredUids = new Set();
  const emitSystemic = (ops, axis, dir) => {
    if (ops.length < 3) return;
    const relKey = axis === 'atk' ? 'atkRel' : 'aspdRel';
    const medianPct = Number((ops.map((x) => x[relKey] * 100).sort((a, b) => a - b)[Math.floor(ops.length / 2)]).toFixed(1));
    for (const o of ops) coveredUids.add(o.uid ?? `${o.chessId}:${o.name}`);
    out.push(makeFinding({
      level: 'DIRECT',
      tier: 'trace',
      code: 'PANEL_SYSTEMIC',
      fingerprint: `PANEL_SYSTEMIC:${modeId || 'any'}:${axis}:${dir}`,
      round,
      seat,
      summary: `同回合 ${ops.length} 名干员 ${axis.toUpperCase()} 系统性偏${dir === 'low' ? '低' : '高'}（中位 ${medianPct}%）：${ops.slice(0, 4).map((o) => o.name).join('、')}`,
      evidence: {
        axis,
        dir,
        count: ops.length,
        medianPct,
        ops: ops.slice(0, 6).map((o) => ({ name: o.name, chessId: o.chessId, realAtk: o.realAtk, simAtk: o.simAtk, realAspd: o.realAspd, simAspd: o.simAspd })),
      },
    }));
  };
  emitSystemic(atkLowOps, 'atk', 'low');
  emitSystemic(atkHighOps, 'atk', 'high');
  emitSystemic(aspdLowOps, 'aspd', 'low');
  emitSystemic(aspdHighOps, 'aspd', 'high');

  // 逐干员判定单点面板偏差（按 baseChessId 去重，取同回合最大偏差）
  const bestByKey = new Map();
  for (const d of panelDiffs) {
    const uidKey = d.uid ?? `${d.chessId}:${d.name}`;
    if (coveredUids.has(uidKey)) continue;
    const absAtk = Math.abs(d.atkDiff || 0);
    const absAspd = Math.abs(d.aspdDiff || 0);
    const atkRel = d.realAtk > 0 ? absAtk / d.realAtk : 0;
    const aspdRel = d.realAspd > 0 ? absAspd / d.realAspd : 0;

    let level = 'LOW';
    let axis = 'minor';
    const atkDirect = atkRel >= 0.08 && absAtk >= 25;
    const aspdDirect = aspdRel >= 0.12 && absAspd >= 15;
    const atkClue = atkRel >= 0.035 && absAtk >= 12;
    const aspdClue = aspdRel >= 0.05 && absAspd >= 8;

    if (atkDirect || aspdDirect) {
      level = 'DIRECT';
      axis = atkDirect && aspdDirect ? 'atk+aspd' : (atkDirect ? 'atk' : 'aspd');
    } else if (atkClue || aspdClue) {
      level = 'CLUE';
      axis = atkClue && aspdClue ? 'atk+aspd' : (atkClue ? 'atk' : 'aspd');
    }

    const baseId = baseChessIdOf(d.chessId) || d.name;
    const fp = level === 'LOW' ? 'PANEL_DRIFT_MINOR' : `PANEL_DIFF:${baseId}:${axis}`;
    const score = (2 - LEVEL_ORDER[level]) * 1000 + atkRel * 100 + aspdRel * 100;
    const prev = bestByKey.get(fp);
    if (!prev || score > prev.score) {
      bestByKey.set(fp, {
        score,
        finding: makeFinding({
          level,
          tier: 'trace',
          code: level === 'LOW' ? 'PANEL_DRIFT_MINOR' : 'PANEL_DIFF',
          fingerprint: fp,
          round,
          seat,
          summary: `${d.name}(${baseId}) 面板偏差：实机 ATK ${d.realAtk}/ASPD ${d.realAspd} vs 模拟 ${d.simAtk}/${d.simAspd}（ATK ${d.atkDiff >= 0 ? '+' : ''}${d.atkDiff} / ${(atkRel * 100).toFixed(1)}%, ASPD ${d.aspdDiff >= 0 ? '+' : ''}${d.aspdDiff} / ${(aspdRel * 100).toFixed(1)}%）`,
          evidence: {
            name: d.name,
            chessId: d.chessId,
            baseChessId: baseId,
            axis,
            realAtk: d.realAtk,
            simAtk: d.simAtk,
            atkDiff: d.atkDiff,
            atkRelPct: Number((atkRel * 100).toFixed(2)),
            realAspd: d.realAspd,
            simAspd: d.simAspd,
            aspdDiff: d.aspdDiff,
            aspdRelPct: Number((aspdRel * 100).toFixed(2)),
          },
        }),
      });
    }
  }
  for (const { finding } of bestByKey.values()) out.push(finding);
  return out;
}

export function detectMissedSkillFindings({ round, seat, missedSkills }) {
  if (!missedSkills?.length) return [];
  const out = [];
  const seen = new Set();
  for (const s of missedSkills) {
    const baseId = baseChessIdOf(s.chessId) || s.name;
    if (seen.has(baseId)) continue;
    seen.add(baseId);
    out.push(makeFinding({
      level: 'CLUE',
      tier: 'trace',
      code: 'MISSED_SKILL',
      fingerprint: `MISSED_SKILL:${baseId}`,
      round,
      seat,
      summary: `${s.name}(${baseId}) 实机在 t≈${s.realFirstSkillGt}s 开技，模拟全程未开技`,
      evidence: {
        name: s.name,
        chessId: s.chessId,
        baseChessId: baseId,
        pos: s.pos,
        realFirstSkillGt: s.realFirstSkillGt,
      },
    }));
  }
  return out;
}

export function detectSurvivalFlipFindings({ round, seat, realOps, simOps, err }) {
  if (!realOps || !simOps) return [];
  const isAnomalyRound = err != null && err >= 1.0;
  const flips = [];
  for (const [uid, ro] of realOps) {
    const so = simOps.get(uid);
    if (!so) continue;
    const realDead = (ro.deaths || 0) > 0;
    const simDead = (so.deaths || 0) > 0;
    if (realDead === simDead) continue;
    const dir = realDead ? 'real_dead_sim_alive' : 'real_alive_sim_dead';
    const gt = realDead ? (ro.firstDeathGt ?? 999) : (so.firstDeathGt ?? 999);
    const survivorMinHp = realDead ? (so.minHpPct ?? 0) : (ro.minHpPct ?? 0);
    // 0 漏怪回合仅保留“存活侧最低血量 >= 50%”的剧烈生死反转（如实机暴毙 vs 模拟几乎无伤）；残血临界反转降为 LOW
    const level = (isAnomalyRound || survivorMinHp >= 50) ? 'CLUE' : 'LOW';
    flips.push({ ro, so, dir, gt, survivorMinHp, level });
  }
  if (!flips.length) return [];
  // 每回合只保留最早的 1-2 个显著生死反转，防止团灭雪崩刷屏
  flips.sort((a, b) => (LEVEL_ORDER[a.level] - LEVEL_ORDER[b.level]) || (a.gt - b.gt));
  const top = flips.slice(0, isAnomalyRound ? 2 : 1);
  return top.map(({ ro, so, dir, gt, survivorMinHp, level }) => {
    const baseId = baseChessIdOf(so.chessId) || ro.name;
    const desc = dir === 'real_dead_sim_alive'
      ? `${ro.name}${ro.pos} 实机 t≈${gt.toFixed(1)}s 阵亡，模拟全程存活（最低血量 ${survivorMinHp}%）`
      : `${ro.name}${ro.pos} 模拟 t=${gt.toFixed(1)}s 阵亡，实机全程存活（最低血量 ${survivorMinHp}%）`;
    return makeFinding({
      level,
      tier: 'trace',
      code: level === 'LOW' ? 'SURVIVAL_FLIP_MINOR' : 'SURVIVAL_FLIP',
      fingerprint: level === 'LOW' ? 'SURVIVAL_FLIP_MINOR' : `SURVIVAL_FLIP:${baseId}:${dir}`,
      round,
      seat,
      summary: desc,
      evidence: {
        name: ro.name,
        chessId: so.chessId,
        baseChessId: baseId,
        pos: ro.pos,
        dir,
        firstDeathGt: Number(gt.toFixed(1)),
        survivorMinHp,
        err: err ?? null,
      },
    });
  });
}

export const TRACE_DETECTORS = [
  detectSimRuntimeErrors,
  detectGenericOpKits,
  detectPanelFindings,
  detectMissedSkillFindings,
  detectSurvivalFlipFindings,
];

// ============================================================================
// Tier 3 · 深度按需检测器（仅异常/点名回合运行，不进默认全盘回归）
// ============================================================================

export function detectAblationTopFindings({ round, seat, ablation }) {
  if (!ablation?.length) return [];
  const top = ablation[0];
  if (Math.abs(top.delta) < 1.0) return [];
  return [makeFinding({
    level: 'CLUE',
    tier: 'deep',
    code: 'ABLATION_TOP',
    fingerprint: `ABLATION_TOP:${top.key}`,
    round,
    seat,
    summary: `单因子消融 Top-1：屏蔽 ${top.name}(${top.key}) 使模拟漏怪变化 Δ=${top.delta >= 0 ? '+' : ''}${top.delta.toFixed(2)}（→ ${top.mean.toFixed(2)}）`,
    evidence: top,
  })];
}

export function detectLeakGapFindings({ round, seat, waveId, actLeaks, simMean, simMin, simMax, perturbLow, perturbHigh, hasDirect }) {
  if (actLeaks == null || Math.abs(simMean - actLeaks) < 1.0) return [];
  const spread = (simMax ?? simMean) - (simMin ?? simMean);
  const crossesRange = actLeaks >= simMin && actLeaks <= simMax;
  const crossesPerturb = perturbLow != null && perturbHigh != null
    && actLeaks >= Math.min(perturbLow.min, perturbHigh.min)
    && actLeaks <= Math.max(perturbLow.max, perturbHigh.max);

  if (!hasDirect && (crossesRange || crossesPerturb || spread >= 3)) {
    return [makeFinding({
      level: 'LOW',
      tier: 'deep',
      code: 'LEAK_FLUCTUATION',
      fingerprint: `LEAK_FLUCTUATION:${waveId || `R${round}`}`,
      round,
      seat,
      summary: `临界波动（实机 ${actLeaks} vs 模拟 ${simMean.toFixed(2)} [${simMin}..${simMax}]，区间/扰动覆盖）`,
      evidence: { actLeaks, simMean, simMin, simMax, waveId },
    })];
  }
  if (!hasDirect) {
    return [makeFinding({
      level: 'CLUE',
      tier: 'deep',
      code: 'LEAK_DETERMINISTIC',
      fingerprint: `LEAK_DETERMINISTIC:${waveId || `R${round}`}`,
      round,
      seat,
      summary: `确定性漏怪偏差（实机 ${actLeaks} vs 模拟 ${simMean.toFixed(2)} [${simMin}..${simMax}]，波次 ${waveId || `R${round}`}）`,
      evidence: { actLeaks, simMean, simMin, simMax, waveId },
    })];
  }
  return [];
}

export const DEEP_DETECTORS = [
  detectAblationTopFindings,
  detectLeakGapFindings,
];

export function runDetectors(detectors, ctx) {
  const out = [];
  for (const fn of detectors) {
    const items = fn(ctx);
    if (Array.isArray(items) && items.length) out.push(...items);
  }
  return out;
}

// ============================================================================
// 声明式已知旧账 / 观测噪音治理（debug/sim-known-findings.json）
// ============================================================================

export function loadKnownFindings(filePath = DEFAULT_KNOWN_FINDINGS_PATH) {
  if (!filePath || !fs.existsSync(filePath)) {
    return { schemaVersion: 1, updatedAt: null, rules: [] };
  }
  try {
    const raw = JSON.parse(fs.readFileSync(filePath, 'utf8'));
    return {
      schemaVersion: raw.schemaVersion || 1,
      updatedAt: raw.updatedAt || null,
      rules: Array.isArray(raw.rules) ? raw.rules : [],
    };
  } catch {
    return { schemaVersion: 1, updatedAt: null, rules: [] };
  }
}

export function saveKnownFindings(doc, filePath = DEFAULT_KNOWN_FINDINGS_PATH) {
  const out = {
    schemaVersion: 1,
    updatedAt: new Date().toISOString(),
    rules: doc.rules || [],
  };
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(out, null, 2)}\n`, 'utf8');
  return out;
}

function globToRegex(pattern) {
  const esc = String(pattern).replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*');
  return new RegExp(`^${esc}$`);
}

export function matchKnownRule(fingerprint, rules) {
  for (const r of rules || []) {
    if (!r?.fingerprint) continue;
    if (r.fingerprint === fingerprint) return r;
    if (r.fingerprint.includes('*') && globToRegex(r.fingerprint).test(fingerprint)) return r;
  }
  return null;
}

/** 兼容旧版未含 findings[] 字段的 baseline JSON：按既有 hiddenIssues 实时合成 Finding */
export function extractMatchFindings(match) {
  if (Array.isArray(match?.findings)) return match.findings;
  const out = [];
  for (const h of match?.hiddenIssues || []) {
    if (h.scaleDiff) {
      out.push(...detectScaleMismatch({
        round: h.round,
        seat: h.seat,
        gameVersion: match.gameVersion,
        modeId: match.modeId,
        realScale302: h.scaleDiff.real,
        simScale: h.scaleDiff.sim,
      }));
    }
    if (h.panelDiffs?.length) {
      out.push(...detectPanelFindings({
        round: h.round,
        seat: h.seat,
        panelDiffs: h.panelDiffs,
        modeId: match.modeId,
      }));
    }
    if (h.missedSkills?.length) {
      out.push(...detectMissedSkillFindings({
        round: h.round,
        seat: h.seat,
        missedSkills: h.missedSkills,
      }));
    }
    if (h.errors > 0) {
      out.push(...detectSimRuntimeErrors({ round: h.round, seat: h.seat, simErrors: h.errors }));
    }
  }
  return out;
}

/**
 * 跨全盘按 fingerprint 聚类，并应用已知/噪音静默规则
 */
export function aggregateFindings(matches, knownDoc = { rules: [] }) {
  const rules = knownDoc?.rules || [];
  const ruleHitMap = new Map(); // rule.fingerprint -> { rule, hits, matches: Set, rounds: Set, samples: [] }
  const activeMap = new Map();  // fingerprint -> { fingerprint, level, tier, code, hits, matches: Set, roundKeys: Set, sampleSummary, samples: [] }
  let lowCount = 0;
  let totalRawFindings = 0;

  for (const m of matches || []) {
    const file = m.file || 'unknown';
    const findings = extractMatchFindings(m);
    for (const f of findings) {
      totalRawFindings++;
      if (f.level === 'LOW') {
        lowCount++;
        continue;
      }
      const matchedRule = matchKnownRule(f.fingerprint, rules);
      const rk = `${file}:R${f.round ?? '?'}:${f.seat ?? '?'}P`;
      if (matchedRule) {
        let bucket = ruleHitMap.get(matchedRule.fingerprint);
        if (!bucket) {
          bucket = { rule: matchedRule, hits: 0, matches: new Set(), roundKeys: new Set(), fingerprints: new Set(), samples: [] };
          ruleHitMap.set(matchedRule.fingerprint, bucket);
        }
        bucket.hits++;
        bucket.matches.add(file);
        bucket.roundKeys.add(rk);
        bucket.fingerprints.add(f.fingerprint);
        if (bucket.samples.length < 3) bucket.samples.push(`${file.slice(0, 19)} R${f.round ?? '?'}: ${f.summary}`);
        continue;
      }

      let bucket = activeMap.get(f.fingerprint);
      if (!bucket) {
        bucket = {
          fingerprint: f.fingerprint,
          level: f.level,
          tier: f.tier,
          code: f.code,
          hits: 0,
          matches: new Set(),
          roundKeys: new Set(),
          sampleSummary: f.summary,
          samples: [],
        };
        activeMap.set(f.fingerprint, bucket);
      }
      // 同一指纹若在某处升级为 DIRECT，则取更高严重级
      if (LEVEL_ORDER[f.level] < LEVEL_ORDER[bucket.level]) {
        bucket.level = f.level;
        bucket.sampleSummary = f.summary;
      }
      bucket.hits++;
      bucket.matches.add(file);
      bucket.roundKeys.add(rk);
      if (bucket.samples.length < 3) {
        bucket.samples.push(`${file.slice(0, 19)} R${f.round ?? '?'}`);
      }
    }
  }

  const normalizeBucket = (b) => ({
    fingerprint: b.fingerprint,
    level: b.level,
    tier: b.tier,
    code: b.code,
    hits: b.hits,
    matchCount: b.matches.size,
    roundCount: b.roundKeys.size,
    matches: [...b.matches].sort(),
    sampleSummary: b.sampleSummary,
    samples: b.samples,
  });

  const activeList = [...activeMap.values()].map(normalizeBucket);
  const sortActive = (a, b) => (b.matchCount - a.matchCount) || (b.roundCount - a.roundCount) || a.fingerprint.localeCompare(b.fingerprint);
  const activeDirect = activeList.filter((x) => x.level === 'DIRECT').sort(sortActive);
  const activeClue = activeList.filter((x) => x.level === 'CLUE').sort(sortActive);

  const mutedKnownBugs = [];
  const mutedNoise = [];
  const resolvedKnownBugs = [];

  for (const r of rules) {
    const b = ruleHitMap.get(r.fingerprint);
    if (!b) {
      if (r.kind === 'known_bug') resolvedKnownBugs.push(r);
      continue;
    }
    const item = {
      rule: r,
      hits: b.hits,
      matchCount: b.matches.size,
      roundCount: b.roundKeys.size,
      matchedFingerprints: [...b.fingerprints].sort(),
      samples: b.samples,
    };
    if (r.kind === 'expected_noise') mutedNoise.push(item);
    else mutedKnownBugs.push(item);
  }

  mutedKnownBugs.sort((a, b) => b.roundCount - a.roundCount);
  mutedNoise.sort((a, b) => b.roundCount - a.roundCount);

  return {
    totalRawFindings,
    lowCount,
    activeDirect,
    activeClue,
    mutedKnownBugs,
    resolvedKnownBugs,
    mutedNoise,
    mutedNoiseCount: mutedNoise.reduce((acc, x) => acc + x.hits, 0),
    mutedKnownBugCount: mutedKnownBugs.reduce((acc, x) => acc + x.hits, 0),
  };
}
