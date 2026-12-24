/**
 * 模拟器对局校验台账管理工具（npm run sim:ledger）
 *
 * 维护本地结构化台账 debug/sim-validation-ledger.json 与可读仪表盘 debug/sim-validation-ledger.md：
 *   - 自动扫描 3 个录包目录（records/、debug/、AppData/Roaming/arknights-live/records/）并提取元信息
 *   - 自动吸收常规回归基线（debug/sim-baseline.json）与 Boss 评测基线（debug/boss-baseline.json）
 *   - 区分“自动基线跑分 (baseline_only)”与“深度人工审计 (audited / partial)”，保留历史审计结论、关联修复与未闭环问题
 *
 * 用法：
 *   npm run sim:ledger -- scan [--dir <path>] [--force-meta] [--regular-baseline <path>] [--boss-baseline <path>]
 *   npm run sim:ledger -- status | pending | findings
 *   npm run sim:ledger -- mute --fp <指纹或通配符> [--kind known_bug|expected_noise] --reason "..." [--issue "..."]
 *   npm run sim:ledger -- unmute --fp <指纹或通配符>
 *   npm run sim:ledger -- record --file <子串> [--suite core|full]
 *                                [--regular-status audited|partial|baseline_only|unverified]
 *                                [--regular-scope "R1-R13"] [--regular-summary "..."]
 *                                [--boss-status audited|baseline_only|unverified] [--boss-summary "..."]
 *                                [--fixes "PR#1091,cec78fcf"] [--issues "待查1;待查2"] [--clear-issues]
 *   npm run sim:ledger -- import-notes <notes.json>
 *   npm run sim:ledger -- render
 */

import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { resolveSpRoot } from './sim-spec-builder.mjs';
import {
  LIVE_ROOT,
  getDefaultRecordSources,
  discoverRecordFiles,
  readSimEngineMeta,
  inspectRecordMetadata,
} from './sim-record-sources.mjs';
import {
  DEFAULT_KNOWN_FINDINGS_PATH,
  loadKnownFindings,
  saveKnownFindings,
  aggregateFindings,
} from './sim-findings.mjs';

const require = createRequire(import.meta.url);

export const DEFAULT_LEDGER_JSON = path.join(LIVE_ROOT, 'debug', 'sim-validation-ledger.json');
export const DEFAULT_LEDGER_MD = path.join(LIVE_ROOT, 'debug', 'sim-validation-ledger.md');
export const DEFAULT_REGULAR_BASELINE = path.join(LIVE_ROOT, 'debug', 'sim-baseline.json');
export const DEFAULT_BOSS_BASELINES = [
  path.join(LIVE_ROOT, 'debug', 'boss-baseline.json'),
  path.join(LIVE_ROOT, 'shots', 'boss-sim-validation-postfix2.json'),
  path.join(LIVE_ROOT, 'shots', 'boss-sim-validation-postfix.json'),
  path.join(LIVE_ROOT, 'shots', 'boss-sim-validation.json'),
];

const VALID_REGULAR_STATUS = new Set(['audited', 'partial', 'baseline_only', 'unverified', 'skipped_no300', 'skipped_empty']);
const VALID_BOSS_STATUS = new Set(['audited', 'baseline_only', 'unverified', 'no_boss']);

const REGULAR_STATUS_LABEL = {
  audited: '✅ 已深审',
  partial: '🟡 部分审计',
  baseline_only: '📊 仅基线',
  unverified: '⬜ 未校验',
  skipped_no300: '⏭️ 缺300跳过',
  skipped_empty: '⏭️ 无结算回合',
};

const BOSS_STATUS_LABEL = {
  audited: '✅ 已评测',
  baseline_only: '📊 仅基线',
  unverified: '⬜ 未评测',
  no_boss: '— 无Boss',
};

function createEmptyEntry(meta) {
  return {
    file: meta.file,
    source: meta.source,
    filePath: meta.filePath,
    size: meta.size,
    mtimeMs: meta.mtimeMs,
    missingOnDisk: false,
    suite: 'full',
    has300: meta.has300,
    gameVersion: meta.gameVersion,
    modeId: meta.modeId,
    mapId: meta.mapId,
    mySeat: meta.mySeat,
    maxRound: meta.maxRound,
    regularBattleCount: meta.regularBattleCount,
    settledRegularCount: meta.settledRegularCount,
    bosses: meta.bosses || [],
    regular: {
      auditStatus: !meta.has300 ? 'skipped_no300' : (meta.regularBattleCount === 0 ? 'skipped_empty' : 'unverified'),
      auditedAt: null,
      auditedCommit: null,
      scope: '',
      summary: '',
      linkedFixes: [],
      openIssues: [],
      baseline: null,
    },
    boss: {
      auditStatus: (meta.bosses || []).length === 0 ? 'no_boss' : 'unverified',
      auditedAt: null,
      auditedCommit: null,
      summary: '',
      linkedFixes: [],
      openIssues: [],
      baseline: null,
    },
  };
}

function loadLedger(ledgerPath = DEFAULT_LEDGER_JSON) {
  if (!fs.existsSync(ledgerPath)) {
    return {
      schemaVersion: 1,
      updatedAt: null,
      currentEngine: null,
      sources: [],
      baselines: { regular: null, boss: null },
      matches: {},
    };
  }
  return JSON.parse(fs.readFileSync(ledgerPath, 'utf8'));
}

function saveLedger(ledger, ledgerJsonPath = DEFAULT_LEDGER_JSON, ledgerMdPath = DEFAULT_LEDGER_MD) {
  ledger.updatedAt = new Date().toISOString();
  fs.mkdirSync(path.dirname(ledgerJsonPath), { recursive: true });
  fs.writeFileSync(ledgerJsonPath, `${JSON.stringify(ledger, null, 2)}\n`, 'utf8');
  if (ledgerMdPath) {
    fs.mkdirSync(path.dirname(ledgerMdPath), { recursive: true });
    fs.writeFileSync(ledgerMdPath, renderLedgerMarkdown(ledger), 'utf8');
  }
}

function summarizeHidden(match) {
  let panels = 0;
  let skills = 0;
  let scales = 0;
  for (const h of match?.hiddenIssues || []) {
    panels += (h.panelDiffs || []).length;
    skills += (h.missedSkills || []).length;
    if (h.scaleDiff) scales += 1;
  }
  return { rounds: (match?.hiddenIssues || []).length, panels, skills, scales };
}

function ingestRegularBaseline(ledger, baselinePath, knownPath = DEFAULT_KNOWN_FINDINGS_PATH) {
  if (!baselinePath || !fs.existsSync(baselinePath)) return false;
  const rep = JSON.parse(fs.readFileSync(baselinePath, 'utf8'));
  const knownDoc = loadKnownFindings(knownPath);
  const commit = rep.engine?.commit || '';
  const updatedAt = rep.generatedAt || fs.statSync(baselinePath).mtime.toISOString();
  const seeds = rep.seeds ?? null;

  ledger.baselines.regular = {
    path: path.relative(LIVE_ROOT, baselinePath).replace(/\\/g, '/'),
    commit,
    subject: rep.engine?.subject || '',
    generatedAt: updatedAt,
    seeds,
    allSeats: Boolean(rep.allSeats),
    matchCount: (rep.matches || []).length,
  };

  const globalAgg = aggregateFindings(rep.matches || [], knownDoc);
  ledger.findingsOverview = {
    baselineCommit: commit,
    knownRuleCount: knownDoc.rules.length,
    totalRawFindings: globalAgg.totalRawFindings,
    lowCount: globalAgg.lowCount,
    mutedNoiseCount: globalAgg.mutedNoiseCount,
    mutedKnownBugCount: globalAgg.mutedKnownBugCount,
    activeDirect: globalAgg.activeDirect,
    activeClue: globalAgg.activeClue,
    mutedKnownBugs: globalAgg.mutedKnownBugs,
    resolvedKnownBugs: globalAgg.resolvedKnownBugs,
    mutedNoise: globalAgg.mutedNoise,
  };

  for (const m of rep.matches || []) {
    const entry = ledger.matches[m.file];
    if (!entry) continue;
    const validRounds = (m.rounds || []).filter((x) => !x.error && x.err != null);
    const verifiedRounds = m.verifiedRounds ?? validRounds.length;
    const exactRounds = validRounds.filter((x) => x.err < 0.5).length;
    const anomalies = validRounds.filter((x) => x.err >= 1.0).length;
    const simErrors = (m.rounds || []).reduce((acc, x) => acc + (x.simErrors || 0) + (x.error ? 1 : 0), 0);
    const hidden = summarizeHidden(m);
    const matchAgg = aggregateFindings([m], knownDoc);
    const anomalyRounds = validRounds
      .filter((x) => x.err >= 1.0)
      .map((x) => `R${x.r}(${x.actLeaks}/${x.simMean.toFixed(1)})`);

    entry.regular.baseline = {
      commit,
      seeds,
      verifiedRounds,
      mae: verifiedRounds > 0 ? m.mae : null,
      maeR1_7: m.maeR1_7 ?? null,
      exactRounds,
      anomalies,
      anomalyRounds,
      directCount: matchAgg.activeDirect.length,
      clueCount: matchAgg.activeClue.length,
      directFingerprints: matchAgg.activeDirect.map((x) => x.fingerprint),
      clueFingerprints: matchAgg.activeClue.map((x) => x.fingerprint),
      hiddenRounds: hidden.rounds,
      hiddenPanels: hidden.panels,
      hiddenSkills: hidden.skills,
      scaleDiffs: hidden.scales,
      simErrors,
      updatedAt,
    };

    if (!entry.has300) {
      if (entry.regular.auditStatus === 'unverified') entry.regular.auditStatus = 'skipped_no300';
    } else if (verifiedRounds === 0 && entry.regularBattleCount === 0) {
      if (entry.regular.auditStatus === 'unverified') entry.regular.auditStatus = 'skipped_empty';
    } else if (entry.regular.auditStatus === 'unverified') {
      entry.regular.auditStatus = 'baseline_only';
    }
  }
  return true;
}

function resolveBossBaselinePath(customPath) {
  if (customPath) return fs.existsSync(customPath) ? customPath : null;
  for (const p of DEFAULT_BOSS_BASELINES) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

function ingestBossBaseline(ledger, bossPath) {
  const resolved = resolveBossBaselinePath(bossPath);
  if (!resolved) return false;
  const rep = JSON.parse(fs.readFileSync(resolved, 'utf8'));
  const commit = rep.engine?.commit || (path.basename(resolved).includes('postfix2') ? 'cec78fcf' : '');
  const updatedAt = rep.generatedAt || fs.statSync(resolved).mtime.toISOString();
  const seeds = rep.seeds ?? null;

  ledger.baselines.boss = {
    path: path.relative(LIVE_ROOT, resolved).replace(/\\/g, '/'),
    commit,
    subject: rep.engine?.subject || '',
    generatedAt: updatedAt,
    seeds,
    fightCount: (rep.fightReports || []).length,
    cohort300KillTimeMedian: rep.cohort300?.modeT?.killTimeAbsErr?.median ?? null,
    cohort300L4Median: rep.cohort300?.modeT?.l4PlayerFull?.median ?? null,
  };

  const byFile = new Map();
  for (const f of rep.fightReports || []) {
    if (!byFile.has(f.file)) byFile.set(f.file, []);
    byFile.get(f.file).push({
      round: f.round,
      bossId: f.bossId,
      bossName: f.bossName,
      hidden: Boolean(f.hidden),
      durWallSec: f.fightDurWallSec,
      simKillWallSec: f.simKillWallSec,
      killTimeErrPct: f.killTimeErrPct,
      killRatePct: f.killRatePct,
      simErrorsT: f.simErrorsT || 0,
      top3HitT: f.rankStatsT?.[0]?.top3Hit ?? null,
      spearmanT: f.rankStatsT?.[0]?.spearman ?? null,
    });
  }

  for (const [file, fights] of byFile) {
    const entry = ledger.matches[file];
    if (!entry) continue;
    fights.sort((a, b) => a.round - b.round);
    entry.boss.baseline = {
      commit,
      seeds,
      fights,
      updatedAt,
    };
    if (entry.boss.auditStatus === 'unverified') {
      entry.boss.auditStatus = 'baseline_only';
    }
  }
  return true;
}

function runScan(opts) {
  const { loadChessData } = require(path.join(LIVE_ROOT, 'dist/engine/chess.js'));
  const ledger = loadLedger(opts.ledgerJson);
  const spRoot = resolveSpRoot(opts.spRoot);
  ledger.currentEngine = readSimEngineMeta(spRoot);

  const sources = opts.scanDir
    ? [{ id: 'custom', label: path.basename(opts.scanDir) || 'custom', dir: opts.scanDir, exists: fs.existsSync(opts.scanDir) }]
    : getDefaultRecordSources(LIVE_ROOT);
  const discovered = opts.scanDir
    ? discoverRecordFiles({ targets: [opts.scanDir], allSources: false, liveRoot: LIVE_ROOT })
    : discoverRecordFiles({ allSources: true, liveRoot: LIVE_ROOT });
  const countBySource = new Map();
  for (const d of discovered) countBySource.set(d.source, (countBySource.get(d.source) || 0) + 1);
  ledger.sources = sources.map((s) => ({
    id: s.id,
    label: s.label,
    dir: s.dir,
    exists: s.exists,
    count: countBySource.get(s.id) || 0,
  }));

  const seenFiles = new Set();
  let baseChess = null;
  let newCount = 0;
  let refreshedMeta = 0;

  for (const item of discovered) {
    seenFiles.add(item.file);
    const prev = ledger.matches[item.file];
    const needsMeta = !prev
      || opts.forceMeta
      || prev.size !== item.size
      || Math.abs((prev.mtimeMs || 0) - item.mtimeMs) > 1000
      || !prev.gameVersion;

    if (needsMeta) {
      if (!baseChess) baseChess = loadChessData(LIVE_ROOT);
      const meta = inspectRecordMetadata(item.filePath, baseChess, item.source, LIVE_ROOT);
      if (!prev) {
        ledger.matches[item.file] = createEmptyEntry(meta);
        newCount++;
      } else {
        Object.assign(prev, {
          source: meta.source,
          filePath: meta.filePath,
          size: meta.size,
          mtimeMs: meta.mtimeMs,
          missingOnDisk: false,
          has300: meta.has300,
          gameVersion: meta.gameVersion,
          modeId: meta.modeId,
          mapId: meta.mapId,
          mySeat: meta.mySeat,
          maxRound: meta.maxRound,
          regularBattleCount: meta.regularBattleCount,
          settledRegularCount: meta.settledRegularCount,
          bosses: meta.bosses,
        });
        if (!meta.has300 && prev.regular.auditStatus === 'unverified') prev.regular.auditStatus = 'skipped_no300';
        if (meta.regularBattleCount === 0 && prev.regular.auditStatus === 'unverified') prev.regular.auditStatus = 'skipped_empty';
        if (meta.bosses.length === 0) prev.boss.auditStatus = 'no_boss';
        refreshedMeta++;
      }
    } else {
      prev.source = item.source;
      prev.filePath = item.filePath;
      prev.missingOnDisk = false;
    }
  }

  for (const [file, entry] of Object.entries(ledger.matches)) {
    if (!seenFiles.has(file)) entry.missingOnDisk = true;
  }

  const regLoaded = ingestRegularBaseline(ledger, opts.regularBaseline || DEFAULT_REGULAR_BASELINE, opts.knownFindings);
  const bossLoaded = ingestBossBaseline(ledger, opts.bossBaseline || '');

  saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
  console.log(
    `[sim-ledger] 扫描完成：共 ${seenFiles.size} 局（新增 ${newCount}，更新元信息 ${refreshedMeta}）` +
    ` | 常规基线=${regLoaded ? `${ledger.baselines.regular.matchCount}局@${ledger.baselines.regular.commit}` : '无'}` +
    ` | Boss基线=${bossLoaded ? `${ledger.baselines.boss.fightCount}场@${ledger.baselines.boss.commit || '?'}` : '无'}`,
  );
  console.log(`[sim-ledger] JSON: ${opts.ledgerJson}`);
  console.log(`[sim-ledger] MD  : ${opts.ledgerMd}`);
  return ledger;
}

function mergeUniqueStrings(base, extra) {
  const set = new Set((base || []).map((s) => String(s).trim()).filter(Boolean));
  for (const item of extra || []) {
    const v = String(item).trim();
    if (v) set.add(v);
  }
  return [...set];
}

function runRecord(opts) {
  if (!opts.fileSubstr) {
    console.error('[sim-ledger] record 命令必须提供 --file <文件名子串>');
    process.exit(1);
  }
  const ledger = loadLedger(opts.ledgerJson);
  const matched = Object.values(ledger.matches).filter((m) => m.file.includes(opts.fileSubstr));
  if (matched.length === 0) {
    console.error(`[sim-ledger] 未找到包含 "${opts.fileSubstr}" 的对局，请先运行 npm run sim:ledger -- scan`);
    process.exit(1);
  }
  if (matched.length > 1) {
    console.error(`[sim-ledger] 匹配到多局（${matched.length}），请提供更精确的 --file 子串：\n  ${matched.map((m) => m.file).join('\n  ')}`);
    process.exit(1);
  }
  const entry = matched[0];
  const today = opts.date || new Date().toISOString().slice(0, 10);
  const commit = opts.commit || ledger.currentEngine?.commit || '';

  if (opts.suite) {
    if (opts.suite !== 'core' && opts.suite !== 'full') {
      console.error(`[sim-ledger] 无效 --suite: ${opts.suite}（支持 core | full）`);
      process.exit(1);
    }
    entry.suite = opts.suite;
  }

  if (opts.regularStatus) {
    if (!VALID_REGULAR_STATUS.has(opts.regularStatus)) {
      console.error(`[sim-ledger] 无效 --regular-status: ${opts.regularStatus}`);
      process.exit(1);
    }
    entry.regular.auditStatus = opts.regularStatus;
    if (opts.regularStatus === 'audited' || opts.regularStatus === 'partial') {
      entry.regular.auditedAt = today;
      if (commit) entry.regular.auditedCommit = commit;
    }
  }
  if (opts.regularScope != null) entry.regular.scope = opts.regularScope;
  if (opts.regularSummary != null) entry.regular.summary = opts.regularSummary;

  if (opts.bossStatus) {
    if (!VALID_BOSS_STATUS.has(opts.bossStatus)) {
      console.error(`[sim-ledger] 无效 --boss-status: ${opts.bossStatus}`);
      process.exit(1);
    }
    entry.boss.auditStatus = opts.bossStatus;
    if (opts.bossStatus === 'audited') {
      entry.boss.auditedAt = today;
      if (commit) entry.boss.auditedCommit = commit;
    }
  }
  if (opts.bossSummary != null) entry.boss.summary = opts.bossSummary;

  if (opts.fixes.length) {
    if (opts.bossStatus && !opts.regularStatus) {
      entry.boss.linkedFixes = mergeUniqueStrings(entry.boss.linkedFixes, opts.fixes);
    } else {
      entry.regular.linkedFixes = mergeUniqueStrings(entry.regular.linkedFixes, opts.fixes);
    }
  }
  if (opts.clearIssues) {
    if (opts.bossStatus && !opts.regularStatus) entry.boss.openIssues = [];
    else entry.regular.openIssues = [];
  }
  if (opts.issues.length) {
    if (opts.bossStatus && !opts.regularStatus) {
      entry.boss.openIssues = mergeUniqueStrings(entry.boss.openIssues, opts.issues);
    } else {
      entry.regular.openIssues = mergeUniqueStrings(entry.regular.openIssues, opts.issues);
    }
  }

  saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
  console.log(`[sim-ledger] 已更新对局记录：${entry.file}`);
  console.log(`  regular: ${entry.regular.auditStatus} (${entry.regular.scope || '-'}) | ${entry.regular.summary || '-'}`);
  console.log(`  boss   : ${entry.boss.auditStatus} | ${entry.boss.summary || '-'}`);
}

function runImportNotes(opts) {
  if (!opts.importPath || !fs.existsSync(opts.importPath)) {
    console.error(`[sim-ledger] 找不到导入文件：${opts.importPath || '(空)'}`);
    process.exit(1);
  }
  const ledger = loadLedger(opts.ledgerJson);
  const notes = JSON.parse(fs.readFileSync(opts.importPath, 'utf8'));
  let applied = 0;
  let missing = 0;
  for (const [key, patch] of Object.entries(notes)) {
    const entry = ledger.matches[key]
      || Object.values(ledger.matches).find((m) => m.file.includes(key));
    if (!entry) {
      console.warn(`[warn] 导入跳过未匹配条目：${key}`);
      missing++;
      continue;
    }
    if (patch.regular) {
      const r = patch.regular;
      if (r.auditStatus && VALID_REGULAR_STATUS.has(r.auditStatus)) entry.regular.auditStatus = r.auditStatus;
      if (r.auditedAt !== undefined) entry.regular.auditedAt = r.auditedAt;
      if (r.auditedCommit !== undefined) entry.regular.auditedCommit = r.auditedCommit;
      if (r.scope !== undefined) entry.regular.scope = r.scope;
      if (r.summary !== undefined) entry.regular.summary = r.summary;
      if (r.linkedFixes) entry.regular.linkedFixes = mergeUniqueStrings(entry.regular.linkedFixes, r.linkedFixes);
      if (r.openIssues) entry.regular.openIssues = r.openIssues.slice();
    }
    if (patch.boss) {
      const b = patch.boss;
      if (b.auditStatus && VALID_BOSS_STATUS.has(b.auditStatus)) entry.boss.auditStatus = b.auditStatus;
      if (b.auditedAt !== undefined) entry.boss.auditedAt = b.auditedAt;
      if (b.auditedCommit !== undefined) entry.boss.auditedCommit = b.auditedCommit;
      if (b.summary !== undefined) entry.boss.summary = b.summary;
      if (b.linkedFixes) entry.boss.linkedFixes = mergeUniqueStrings(entry.boss.linkedFixes, b.linkedFixes);
      if (b.openIssues) entry.boss.openIssues = b.openIssues.slice();
    }
    applied++;
  }
  saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
  console.log(`[sim-ledger] 导入完成：成功合并 ${applied} 局（未匹配 ${missing} 局），已刷新 ${opts.ledgerMd}`);
}

function collectStats(ledger) {
  const list = Object.values(ledger.matches)
    .filter((m) => !m.missingOnDisk)
    .sort((a, b) => a.file.localeCompare(b.file));
  const with300 = list.filter((m) => m.has300);
  const regCounts = { audited: 0, partial: 0, baseline_only: 0, unverified: 0, skipped_no300: 0, skipped_empty: 0 };
  const bossCounts = { audited: 0, baseline_only: 0, unverified: 0, no_boss: 0 };
  const maeVals = [];
  const mae7Vals = [];
  let totalVerifiedRounds = 0;
  let totalAnomalies = 0;
  let totalHiddenPanels = 0;
  let totalHiddenSkills = 0;
  let totalScaleDiffs = 0;

  for (const m of list) {
    regCounts[m.regular.auditStatus] = (regCounts[m.regular.auditStatus] || 0) + 1;
    bossCounts[m.boss.auditStatus] = (bossCounts[m.boss.auditStatus] || 0) + 1;
    const rb = m.regular.baseline;
    if (rb && rb.verifiedRounds > 0 && rb.mae != null) {
      maeVals.push({ rounds: rb.verifiedRounds, mae: rb.mae });
      if (rb.maeR1_7 != null) mae7Vals.push(rb.maeR1_7);
      totalVerifiedRounds += rb.verifiedRounds;
      totalAnomalies += rb.anomalies || 0;
      totalHiddenPanels += rb.hiddenPanels || 0;
      totalHiddenSkills += rb.hiddenSkills || 0;
      totalScaleDiffs += rb.scaleDiffs || 0;
    }
  }

  const weightedMae = totalVerifiedRounds
    ? maeVals.reduce((acc, x) => acc + x.mae * x.rounds, 0) / totalVerifiedRounds
    : null;
  const avgMae7 = mae7Vals.length
    ? mae7Vals.reduce((acc, x) => acc + x, 0) / mae7Vals.length
    : null;

  const pendingRegular = list.filter((m) => ['unverified', 'partial', 'baseline_only'].includes(m.regular.auditStatus));
  const pendingBoss = list.filter((m) => m.has300 && m.boss.auditStatus === 'unverified');
  const openIssueItems = [];
  for (const m of list) {
    for (const iss of m.regular.openIssues || []) openIssueItems.push({ file: m.file, kind: '常规', issue: iss });
    for (const iss of m.boss.openIssues || []) openIssueItems.push({ file: m.file, kind: 'Boss', issue: iss });
  }

  return {
    list,
    with300,
    regCounts,
    bossCounts,
    weightedMae,
    avgMae7,
    totalVerifiedRounds,
    totalAnomalies,
    totalHiddenPanels,
    totalHiddenSkills,
    totalScaleDiffs,
    pendingRegular,
    pendingBoss,
    openIssueItems,
  };
}

function fmtModeShort(modeId) {
  if (!modeId) return '-';
  if (modeId === 'mode_multi_abyss') return '绝境';
  if (modeId === 'mode_multi_hard') return '险境';
  if (modeId === 'mode_multi_normal') return '标准';
  const m = /^mode_single_(\d+)$/.exec(modeId);
  if (m) return `单人${m[1]}`;
  return modeId;
}

function fmtMapShort(mapId) {
  if (!mapId) return '-';
  return mapId.replace(/^act\d+autochess_/, '');
}

function renderLedgerMarkdown(ledger) {
  const st = collectStats(ledger);
  const curCommit = ledger.currentEngine?.commit || '?';
  const regBase = ledger.baselines?.regular;
  const bossBase = ledger.baselines?.boss;
  const regStale = regBase && curCommit && regBase.commit && regBase.commit !== curCommit;
  const bossStale = bossBase && curCommit && bossBase.commit && bossBase.commit !== curCommit;

  const md = [];
  md.push('# 模拟器对局校验管理台账');
  md.push('');
  md.push(`> 由 \`scripts/sim-validation-ledger.mjs\` 自动生成，数据真源：\`debug/sim-validation-ledger.json\`（更新时间：${ledger.updatedAt || '-'}）。`);
  md.push('');
  md.push('## 一、引擎与基线状态');
  md.push('');
  md.push(`- **当前内置模拟器**：\`${curCommit}\`（${ledger.currentEngine?.subject || '-'}）`);
  md.push(`- **常规 R1–R13 基线**：${regBase ? `\`${regBase.path}\` · \`${regBase.commit}\` · ${regBase.matchCount} 局 × ${regBase.seeds} 种子（${regBase.generatedAt?.slice(0, 16).replace('T', ' ')}）${regStale ? ' ⚠️ **落后于当前引擎**' : ' ✅ 与当前引擎对齐'}` : '❌ 尚未生成（运行 `npm run sim:regression -- --all-sources --with-300 --save-baseline`）'}`);
  md.push(`- **Boss R14–R15 基线**：${bossBase ? `\`${bossBase.path}\` · \`${bossBase.commit || '?'}\` · ${bossBase.fightCount} 场 × ${bossBase.seeds} 种子（300包耗时中位误差 ${bossBase.cohort300KillTimeMedian ?? '-'}%，L4 玩家总伤中位 ${bossBase.cohort300L4Median ?? '-'}%）${bossStale ? ' ⚠️ **落后于当前引擎**' : ' ✅ 与当前引擎对齐'}` : '❌ 尚未生成'}`);
  md.push(`- **录包目录来源**：${(ledger.sources || []).map((s) => `${s.label} (${s.count} 局)`).join(' · ')}`);
  md.push('');

  md.push('## 二、全盘覆盖率总览');
  md.push('');
  md.push('| 维度 | 统计 | 说明 |');
  md.push('|---|---|---|');
  md.push(`| **本地对局总数** | **${st.list.length}** 局 | 含 \`s2c:300\` 完整包 **${st.with300.length}** 局，中途缺 300 包 ${st.list.length - st.with300.length} 局 |`);
  md.push(`| **常规 R1–R13 审计进度** | ✅ 深审 **${st.regCounts.audited}** · 🟡 部分 **${st.regCounts.partial}** · 📊 仅基线 **${st.regCounts.baseline_only}** · ⬜ 未测 **${st.regCounts.unverified}** | 跳过：缺 300 包 ${st.regCounts.skipped_no300} 局，无结算回合 ${st.regCounts.skipped_empty} 局 |`);
  md.push(`| **常规基线汇总指标** | 加权 MAE **${st.weightedMae != null ? st.weightedMae.toFixed(3) : '-'}** · R1–7 均 MAE **${st.avgMae7 != null ? st.avgMae7.toFixed(3) : '-'}** | 共 ${st.totalVerifiedRounds} 常规回合 · 异常(err≥1) **${st.totalAnomalies}** · 隐藏面板/技能/倍率偏差 **${st.totalHiddenPanels}/${st.totalHiddenSkills}/${st.totalScaleDiffs}** |`);
  md.push(`| **Boss R14–R15 评测进度** | ✅ 已评测 **${st.bossCounts.audited}** · 📊 仅基线 **${st.bossCounts.baseline_only}** · ⬜ 未评测 **${st.bossCounts.unverified}** | 无 Boss 止步局 ${st.bossCounts.no_boss} 局 |`);
  md.push(`| **已登记未闭环问题** | **${st.openIssueItems.length}** 项 | 见下方第六节 |`);
  md.push('');

  const fo = ledger.findingsOverview;
  md.push('## 三、全盘指纹聚类体检（显式直达 / 强线索 / 已知静默）');
  md.push('');
  if (!fo) {
    md.push('- 尚未生成常规基线，运行 `npm run sim:regression -- --all-sources --with-300 --save-baseline` 后自动聚合。');
    md.push('');
  } else {
    md.push(`- **压噪效果**：原始 ${fo.totalRawFindings} 条检测项 → 活跃 🔴 显式 **${fo.activeDirect.length}** 类 · 🟡 强线索 **${fo.activeClue.length}** 类 · 📦 已静默旧账 **${fo.mutedKnownBugs.length}** 类（${fo.mutedKnownBugCount} 条） · ⚪ 噪音/微差折叠 ${fo.mutedNoiseCount + fo.lowCount} 条`);
    md.push('');
    if (fo.resolvedKnownBugs?.length) {
      md.push(`> 🎉 **可关闭的已知旧账（当前全盘 0 命中，共 ${fo.resolvedKnownBugs.length} 条）**：${fo.resolvedKnownBugs.map((r) => `\`${r.fingerprint}\``).join('、')}`);
      md.push('');
    }
    md.push(`### 1. 🔴 显式直达报错（${fo.activeDirect.length} 类，优先定位修改点）`);
    if (!fo.activeDirect.length) {
      md.push('- ✅ 当前无未静默的显式报错。');
    } else {
      md.push('| 指纹 | 影响规模 | 典型样本 | 摘要 |');
      md.push('|---|:---:|---|---|');
      for (const x of fo.activeDirect.slice(0, 20)) {
        md.push(`| \`${x.fingerprint}\` | ${x.matchCount} 局 / ${x.roundCount} 回合 | ${x.samples.join(', ')} | ${x.sampleSummary} |`);
      }
      if (fo.activeDirect.length > 20) md.push(`| *...其余 ${fo.activeDirect.length - 20} 类* | - | - | 运行 \`npm run sim:ledger -- findings\` 查看完整列表 |`);
    }
    md.push('');

    const multiClues = fo.activeClue.filter((x) => x.matchCount >= 2);
    const singleClueCount = fo.activeClue.length - multiClues.length;
    md.push(`### 2. 🟡 跨局复现强线索（≥2 局共 **${multiClues.length}** 类；另有单局偶发线索 ${singleClueCount} 类）`);
    if (!multiClues.length) {
      md.push('- ✅ 当前无跨局复现的未静默强线索。');
    } else {
      md.push('| 指纹 | 跨局复现 | 典型样本 | 摘要 |');
      md.push('|---|:---:|---|---|');
      for (const x of multiClues.slice(0, 15)) {
        md.push(`| \`${x.fingerprint}\` | **${x.matchCount} 局** / ${x.roundCount} 回合 | ${x.samples.join(', ')} | ${x.sampleSummary} |`);
      }
      if (multiClues.length > 15) md.push(`| *...其余 ${multiClues.length - 15} 类* | - | - | 运行 \`npm run sim:ledger -- findings\` 查看完整列表 |`);
    }
    md.push('');

    if (fo.mutedKnownBugs?.length) {
      md.push(`<details><summary>📦 已静默已知旧账（${fo.mutedKnownBugs.length} 类，命中 ${fo.mutedKnownBugCount} 条）</summary>`);
      md.push('');
      md.push('| 规则指纹 | 命中规模 | 原因说明 |');
      md.push('|---|:---:|---|');
      for (const x of fo.mutedKnownBugs) {
        md.push(`| \`${x.rule.fingerprint}\` | ${x.matchCount} 局 / ${x.roundCount} 回合 | ${x.rule.reason || '-'} |`);
      }
      md.push('');
      md.push('</details>');
      md.push('');
    }
  }

  md.push('## 四、待处理校验队列');
  md.push('');
  const regPriority = [...st.pendingRegular].sort((a, b) => {
    const score = (x) => {
      const rb = x.regular.baseline;
      const anom = rb?.anomalies || 0;
      const sc = rb?.scaleDiffs || 0;
      const h = (rb?.hiddenPanels || 0) + (rb?.hiddenSkills || 0);
      return (x.regular.auditStatus === 'unverified' ? 1000 : 0) + sc * 100 + anom * 10 + h;
    };
    return score(b) - score(a);
  });

  md.push(`### 1. 待深度审计常规对局（${regPriority.length} 局）`);
  if (!regPriority.length) {
    md.push('- ✅ 所有有效常规对局均已完成深度审计。');
  } else {
    md.push('| 对局 | 来源 | 模式/地图 | 状态 | 基线 MAE (R1-7) | 异常回合 | 隐藏(面板/技能/倍率) |');
    md.push('|---|:---:|:---:|:---:|---:|---:|:---:|');
    for (const m of regPriority) {
      const rb = m.regular.baseline;
      const maeTxt = rb?.mae != null ? `${rb.mae.toFixed(3)} (${rb.maeR1_7 != null ? rb.maeR1_7.toFixed(3) : '-'})` : '-';
      const anomTxt = rb ? `${rb.anomalies}${rb.anomalyRounds?.length ? `: ${rb.anomalyRounds.slice(0, 3).join(', ')}` : ''}` : '-';
      const hidTxt = rb ? `${rb.hiddenPanels}/${rb.hiddenSkills}/${rb.scaleDiffs}` : '-';
      md.push(`| \`${m.file}\` | ${m.source} | ${fmtModeShort(m.modeId)}/${fmtMapShort(m.mapId)} | ${REGULAR_STATUS_LABEL[m.regular.auditStatus]} | ${maeTxt} | ${anomTxt} | ${hidTxt} |`);
    }
  }
  md.push('');

  md.push(`### 2. 待补测 Boss 战对局（含 \`300\` 包，共 ${st.pendingBoss.length} 局）`);
  if (!st.pendingBoss.length) {
    md.push('- ✅ 所有含 `300` 包的通关对局均已完成 Boss 评测。');
  } else {
    md.push('| 对局 | 来源 | 版本/模式/地图 | Boss 回合 |');
    md.push('|---|:---:|:---:|---|');
    for (const m of st.pendingBoss) {
      const bTxt = (m.bosses || []).map((b) => `R${b.round} ${b.bossName}${b.hidden ? '·隐' : ''}`).join(', ') || '-';
      md.push(`| \`${m.file}\` | ${m.source} | ${m.gameVersion} · ${fmtModeShort(m.modeId)} · ${fmtMapShort(m.mapId)} | ${bTxt} |`);
    }
  }
  md.push('');

  md.push(`## 五、全盘对局校验总表（${st.list.length} 局）`);
  md.push('');
  md.push('| 对局 | 来源 | 版本/模式/地图/位 | 常规基线 MAE (R1-7 · 异常 · 隐藏) | 常规审计 | Boss 评测 | 结论 / 关联修复 |');
  md.push('|---|:---:|:---:|---|:---:|:---:|---|');
  for (const m of st.list) {
    const rb = m.regular.baseline;
    const bb = m.boss.baseline;
    const regMetric = rb && rb.verifiedRounds > 0 && rb.mae != null
      ? `**${rb.mae.toFixed(3)}** (R1-7:${rb.maeR1_7 != null ? rb.maeR1_7.toFixed(3) : '-'} · 异:${rb.anomalies} · 隐:${rb.hiddenPanels}/${rb.hiddenSkills}${rb.scaleDiffs ? `/倍${rb.scaleDiffs}` : ''})`
      : (m.has300 ? (m.regularBattleCount === 0 ? '0 回合' : '未跑基线') : '缺300');
    const bossTxt = bb?.fights?.length
      ? `${BOSS_STATUS_LABEL[m.boss.auditStatus]} (${bb.fights.map((f) => `R${f.round}${f.bossName.replace(/^假想敌：/, '')}${f.hidden ? '·隐' : ''}:${f.killTimeErrPct >= 0 ? '+' : ''}${f.killTimeErrPct}%`).join(', ')})`
      : `${BOSS_STATUS_LABEL[m.boss.auditStatus]}${m.bosses?.length ? ` (${m.bosses.map((b) => `R${b.round}${b.bossName.replace(/^假想敌：/, '')}${b.hidden ? '·隐' : ''}`).join(',')})` : ''}`;

    const noteParts = [];
    if (m.regular.scope) noteParts.push(`[${m.regular.scope}]`);
    if (m.regular.summary) noteParts.push(m.regular.summary);
    if (m.boss.summary) noteParts.push(`Boss: ${m.boss.summary}`);
    const fixes = mergeUniqueStrings(m.regular.linkedFixes, m.boss.linkedFixes);
    if (fixes.length) noteParts.push(`修: \`${fixes.join('`, `')}\``);
    const metaCell = `${m.gameVersion}/${fmtModeShort(m.modeId)}/${fmtMapShort(m.mapId)}/${m.mySeat}P${m.has300 ? '' : '(NO3)'}`;

    md.push(`| \`${m.file}\` | ${m.source} | ${metaCell} | ${regMetric} | ${REGULAR_STATUS_LABEL[m.regular.auditStatus]} | ${bossTxt} | ${noteParts.join('；') || '-'} |`);
  }
  md.push('');

  md.push(`## 六、未闭环问题汇总（共 ${st.openIssueItems.length} 项）`);
  md.push('');
  if (!st.openIssueItems.length) {
    md.push('- ✅ 当前无登记未闭环问题。');
  } else {
    md.push('| 对局 | 维度 | 待排查 / 未修复问题 |');
    md.push('|---|:---:|---|');
    for (const item of st.openIssueItems) {
      md.push(`| \`${item.file}\` | ${item.kind} | ${item.issue} |`);
    }
  }
  md.push('');
  return `${md.join('\n')}\n`;
}

function printStatus(opts) {
  let ledger = loadLedger(opts.ledgerJson);
  if (!ledger.updatedAt || !Object.keys(ledger.matches || {}).length) {
    ledger = runScan(opts);
  }
  const st = collectStats(ledger);
  const cur = ledger.currentEngine?.commit || '?';
  const regB = ledger.baselines?.regular;
  const bossB = ledger.baselines?.boss;

  console.log(`\n=== 模拟器校验台账状态（当前引擎: ${cur}） ===`);
  console.log(`录包总数: ${st.list.length}（完整300: ${st.with300.length}, 缺300: ${st.list.length - st.with300.length}）`);
  console.log(`常规 R1–R13: 深审=${st.regCounts.audited} | 部分=${st.regCounts.partial} | 仅基线=${st.regCounts.baseline_only} | 未测=${st.regCounts.unverified} | 跳过=${st.regCounts.skipped_no300 + st.regCounts.skipped_empty}`);
  if (regB) {
    console.log(`常规基线   : ${regB.commit} (${regB.matchCount}局×${regB.seeds}种子) | 加权MAE=${st.weightedMae?.toFixed(3) ?? '-'} | 异常回合=${st.totalAnomalies} | 隐藏=${st.totalHiddenPanels}/${st.totalHiddenSkills}/${st.totalScaleDiffs}${regB.commit !== cur ? ' [需更新]' : ' [最新]'}`);
  }
  console.log(`Boss R14–15: 已评测=${st.bossCounts.audited} | 仅基线=${st.bossCounts.baseline_only} | 未评测(含300)=${st.pendingBoss.length} | 无Boss=${st.bossCounts.no_boss}`);
  if (bossB) {
    console.log(`Boss 基线  : ${bossB.commit || '?'} (${bossB.fightCount}场×${bossB.seeds}种子)${bossB.commit && bossB.commit !== cur ? ' [需更新]' : ''}`);
  }

  if (st.pendingRegular.length) {
    console.log(`\n[待深度审计常规对局 (${st.pendingRegular.length})]`);
    for (const m of st.pendingRegular) {
      const rb = m.regular.baseline;
      const info = rb && rb.mae != null
        ? `MAE=${rb.mae.toFixed(3)} 异常=${rb.anomalies} 隐藏=${rb.hiddenPanels}/${rb.hiddenSkills}/倍${rb.scaleDiffs}`
        : '未跑基线';
      console.log(`  - [${m.regular.auditStatus}] ${m.file} (${m.source}, ${fmtModeShort(m.modeId)}/${fmtMapShort(m.mapId)}) | ${info}`);
    }
  }
  if (st.pendingBoss.length) {
    console.log(`\n[待补测 Boss 战对局 (${st.pendingBoss.length})]`);
    for (const m of st.pendingBoss) {
      const bTxt = (m.bosses || []).map((b) => `R${b.round}:${b.bossName}${b.hidden ? '·隐' : ''}`).join(', ');
      console.log(`  - ${m.file} (${m.source}, ${fmtModeShort(m.modeId)}) | ${bTxt}`);
    }
  }
  if (st.openIssueItems.length) {
    console.log(`\n[已登记未闭环问题 (${st.openIssueItems.length})]`);
    for (const it of st.openIssueItems) {
      console.log(`  - [${it.kind}] ${it.file}: ${it.issue}`);
    }
  }
}

function printFindings(opts) {
  const baselinePath = opts.regularBaseline || DEFAULT_REGULAR_BASELINE;
  if (!fs.existsSync(baselinePath)) {
    console.error(`[sim-ledger] 未找到常规基线：${baselinePath}，请先运行 npm run sim:regression -- --all-sources --with-300 --save-baseline`);
    process.exit(1);
  }
  const rep = JSON.parse(fs.readFileSync(baselinePath, 'utf8'));
  const knownDoc = loadKnownFindings(opts.knownFindings);
  const agg = aggregateFindings(rep.matches || [], knownDoc);

  console.log(`\n=== 全盘指纹聚类体检（基线: ${rep.engine?.commit || '?'} · ${(rep.matches || []).length} 局 · 静默规则 ${knownDoc.rules.length} 条） ===`);
  console.log(
    `压噪概览: 原始 ${agg.totalRawFindings} 条 → 🔴 显式=${agg.activeDirect.length} 类 | 🟡 强线索=${agg.activeClue.length} 类 | 📦 已知旧账=${agg.mutedKnownBugs.length} 类(${agg.mutedKnownBugCount}条) | 🎉 可关旧账=${agg.resolvedKnownBugs.length} | ⚪ 噪音/微差=${agg.mutedNoiseCount + agg.lowCount}`,
  );

  if (agg.resolvedKnownBugs.length) {
    console.log('\n[🎉 可关闭的已知旧账（当前全盘 0 命中）]');
    for (const r of agg.resolvedKnownBugs) {
      console.log(`  - ${r.fingerprint} | ${r.reason || '-'}`);
    }
  }

  console.log(`\n[🔴 显式直达报错 (${agg.activeDirect.length} 类)]`);
  if (!agg.activeDirect.length) console.log('  (无)');
  for (const x of agg.activeDirect) {
    console.log(`  - ${x.fingerprint} | ${x.matchCount}局/${x.roundCount}回合 [${x.samples.join(', ')}] | ${x.sampleSummary}`);
  }

  const multiClues = agg.activeClue.filter((x) => x.matchCount >= 2);
  const singleClues = agg.activeClue.length - multiClues.length;
  console.log(`\n[🟡 跨局复现强线索 (≥2局: ${multiClues.length} 类；单局偶发 ${singleClues} 类已省略)]`);
  if (!multiClues.length) console.log('  (无)');
  for (const x of multiClues.slice(0, 20)) {
    console.log(`  - ${x.fingerprint} | ${x.matchCount}局/${x.roundCount}回合 [${x.samples.join(', ')}] | ${x.sampleSummary}`);
  }

  if (agg.mutedKnownBugs.length) {
    console.log(`\n[📦 已静默已知旧账 (${agg.mutedKnownBugs.length} 类)]`);
    for (const x of agg.mutedKnownBugs) {
      console.log(`  - ${x.rule.fingerprint} | 命中 ${x.matchCount}局/${x.roundCount}回合 | ${x.rule.reason || '-'}`);
    }
  }
}

function runMute(opts) {
  if (!opts.fp) {
    console.error('[sim-ledger] mute 命令必须提供 --fp <指纹或通配符>');
    process.exit(1);
  }
  const kind = opts.kind || 'known_bug';
  if (kind !== 'known_bug' && kind !== 'expected_noise') {
    console.error(`[sim-ledger] 无效 --kind: ${kind}（仅支持 known_bug | expected_noise）`);
    process.exit(1);
  }
  const doc = loadKnownFindings(opts.knownFindings);
  const idx = doc.rules.findIndex((r) => r.fingerprint === opts.fp);
  const rule = {
    fingerprint: opts.fp,
    kind,
    reason: opts.reason || '',
    ...(opts.linkedIssue ? { linkedIssue: opts.linkedIssue } : {}),
    addedAt: opts.date || new Date().toISOString().slice(0, 10),
  };
  if (idx >= 0) doc.rules[idx] = rule;
  else doc.rules.push(rule);
  saveKnownFindings(doc, opts.knownFindings);
  console.log(`[sim-ledger] 已写入静默规则 [${kind}] ${opts.fp} → ${opts.knownFindings}`);

  // 若台账与常规基线已存在，立即刷新聚合视图与 Markdown
  if (fs.existsSync(opts.ledgerJson)) {
    const ledger = loadLedger(opts.ledgerJson);
    const regPath = opts.regularBaseline || DEFAULT_REGULAR_BASELINE;
    if (fs.existsSync(regPath)) ingestRegularBaseline(ledger, regPath, opts.knownFindings);
    saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
  }
}

function runUnmute(opts) {
  if (!opts.fp) {
    console.error('[sim-ledger] unmute 命令必须提供 --fp <指纹或通配符>');
    process.exit(1);
  }
  const doc = loadKnownFindings(opts.knownFindings);
  const before = doc.rules.length;
  doc.rules = doc.rules.filter((r) => r.fingerprint !== opts.fp);
  if (doc.rules.length === before) {
    console.error(`[sim-ledger] 未找到静默规则：${opts.fp}`);
    process.exit(1);
  }
  saveKnownFindings(doc, opts.knownFindings);
  console.log(`[sim-ledger] 已移除静默规则：${opts.fp}`);
  if (fs.existsSync(opts.ledgerJson)) {
    const ledger = loadLedger(opts.ledgerJson);
    const regPath = opts.regularBaseline || DEFAULT_REGULAR_BASELINE;
    if (fs.existsSync(regPath)) ingestRegularBaseline(ledger, regPath, opts.knownFindings);
    saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
  }
}

function parseArgs(argv) {
  const cmd = argv[0] && !argv[0].startsWith('-') ? argv[0] : 'scan';
  const rest = argv[0] && !argv[0].startsWith('-') ? argv.slice(1) : argv;
  const opts = {
    cmd,
    ledgerJson: DEFAULT_LEDGER_JSON,
    ledgerMd: DEFAULT_LEDGER_MD,
    knownFindings: DEFAULT_KNOWN_FINDINGS_PATH,
    regularBaseline: '',
    bossBaseline: '',
    scanDir: '',
    spRoot: '',
    forceMeta: false,
    fileSubstr: '',
    suite: '',
    regularStatus: '',
    regularScope: null,
    regularSummary: null,
    bossStatus: '',
    bossSummary: null,
    fixes: [],
    issues: [],
    clearIssues: false,
    commit: '',
    date: '',
    importPath: '',
    fp: '',
    kind: '',
    reason: '',
    linkedIssue: '',
  };

  for (let i = 0; i < rest.length; i++) {
    const a = rest[i];
    if (a === '--ledger' && rest[i + 1]) opts.ledgerJson = path.resolve(rest[++i]);
    else if (a === '--md' && rest[i + 1]) opts.ledgerMd = path.resolve(rest[++i]);
    else if (a === '--known-findings' && rest[i + 1]) opts.knownFindings = path.resolve(rest[++i]);
    else if (a === '--regular-baseline' && rest[i + 1]) opts.regularBaseline = path.resolve(rest[++i]);
    else if (a === '--boss-baseline' && rest[i + 1]) opts.bossBaseline = path.resolve(rest[++i]);
    else if (a === '--dir' && rest[i + 1]) opts.scanDir = path.resolve(rest[++i]);
    else if (a === '--sp-root' && rest[i + 1]) opts.spRoot = rest[++i];
    else if (a === '--force-meta') opts.forceMeta = true;
    else if (a === '--file' && rest[i + 1]) opts.fileSubstr = rest[++i];
    else if (a === '--suite' && rest[i + 1]) opts.suite = rest[++i];
    else if (a === '--regular-status' && rest[i + 1]) opts.regularStatus = rest[++i];
    else if (a === '--regular-scope' && rest[i + 1]) opts.regularScope = rest[++i];
    else if (a === '--regular-summary' && rest[i + 1]) opts.regularSummary = rest[++i];
    else if (a === '--boss-status' && rest[i + 1]) opts.bossStatus = rest[++i];
    else if (a === '--boss-summary' && rest[i + 1]) opts.bossSummary = rest[++i];
    else if (a === '--fixes' && rest[i + 1]) opts.fixes.push(...rest[++i].split(',').map((s) => s.trim()).filter(Boolean));
    else if (a === '--issues' && rest[i + 1]) opts.issues.push(...rest[++i].split(';').map((s) => s.trim()).filter(Boolean));
    else if (a === '--clear-issues') opts.clearIssues = true;
    else if (a === '--commit' && rest[i + 1]) opts.commit = rest[++i];
    else if (a === '--date' && rest[i + 1]) opts.date = rest[++i];
    else if ((a === '--fp' || a === '--fingerprint') && rest[i + 1]) opts.fp = rest[++i];
    else if (a === '--kind' && rest[i + 1]) opts.kind = rest[++i];
    else if (a === '--reason' && rest[i + 1]) opts.reason = rest[++i];
    else if (a === '--issue' && rest[i + 1]) opts.linkedIssue = rest[++i];
    else if (!a.startsWith('-') && cmd === 'import-notes' && !opts.importPath) opts.importPath = path.resolve(a);
  }
  return opts;
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.cmd === 'scan') {
    runScan(opts);
  } else if (opts.cmd === 'status' || opts.cmd === 'pending') {
    printStatus(opts);
  } else if (opts.cmd === 'findings') {
    printFindings(opts);
  } else if (opts.cmd === 'mute') {
    runMute(opts);
  } else if (opts.cmd === 'unmute') {
    runUnmute(opts);
  } else if (opts.cmd === 'record') {
    runRecord(opts);
  } else if (opts.cmd === 'import-notes') {
    runImportNotes(opts);
  } else if (opts.cmd === 'render') {
    const ledger = loadLedger(opts.ledgerJson);
    const regPath = opts.regularBaseline || DEFAULT_REGULAR_BASELINE;
    if (fs.existsSync(regPath)) ingestRegularBaseline(ledger, regPath, opts.knownFindings);
    saveLedger(ledger, opts.ledgerJson, opts.ledgerMd);
    console.log(`[sim-ledger] 已重绘：${opts.ledgerMd}`);
  } else {
    console.error(`未知子命令：${opts.cmd}（支持 scan | status | pending | findings | mute | unmute | record | import-notes | render）`);
    process.exit(1);
  }
}

main();
