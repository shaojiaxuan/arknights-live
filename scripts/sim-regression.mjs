/**
 * 模拟器多录像基线回归对比工具（复用 scripts/diagnose-sim.mjs 的 JSON 报告）
 *
 * 用法：
 *   1) 保存全盘基线（自动扫 records/ + debug/ + AppData 且仅含 300 完整包）：
 *      npm run sim:regression -- --all-sources --with-300 --save-baseline [debug/sim-baseline.json] [--seeds 6]
 *   2) 跑当前引擎并与基线对比：
 *      npm run sim:regression -- --all-sources --with-300 [--baseline debug/sim-baseline.json] [--seeds 6] [--out diff.md] [--fail-on-regression]
 *   3) 指定单个/部分录像或离线对比两份 JSON：
 *      npm run sim:regression -- <record.jsonl | 目录...> [--baseline debug/sim-baseline.json]
 *      npm run sim:regression -- --compare <old.json> <new.json> [--out diff.md] [--fail-on-regression]
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { loadKnownFindings, aggregateFindings } from './sim-findings.mjs';

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const LIVE_ROOT = path.resolve(SCRIPT_DIR, '..');
const DEFAULT_BASELINE = path.join(LIVE_ROOT, 'debug', 'sim-baseline.json');

function parseArgs(argv) {
  const opts = {
    targets: [],
    allSources: false,
    with300: false,
    onlyFile: '',
    saveBaseline: false,
    baseline: DEFAULT_BASELINE,
    compare: null,
    seeds: 6,
    spRoot: '',
    out: '',
    allSeats: false,
    failOnRegression: false,
    noLedgerSync: false,
    eps: 0.25,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--save-baseline') {
      opts.saveBaseline = true;
      if (argv[i + 1] && !argv[i + 1].startsWith('-')) opts.baseline = path.resolve(argv[++i]);
    } else if (a === '--all-sources') {
      opts.allSources = true;
    } else if (a === '--with-300') {
      opts.with300 = true;
    } else if (a === '--file' && argv[i + 1]) {
      opts.onlyFile = argv[++i];
    } else if (a === '--baseline' && argv[i + 1]) {
      opts.baseline = path.resolve(argv[++i]);
    } else if (a === '--compare' && argv[i + 1] && argv[i + 2]) {
      opts.compare = [path.resolve(argv[++i]), path.resolve(argv[++i])];
    } else if (a === '--seeds' && argv[i + 1]) {
      opts.seeds = Math.max(1, Number(argv[++i]) || 6);
    } else if (a === '--sp-root' && argv[i + 1]) {
      opts.spRoot = argv[++i];
    } else if (a === '--out' && argv[i + 1]) {
      opts.out = path.resolve(argv[++i]);
    } else if (a === '--all-seats') {
      opts.allSeats = true;
    } else if (a === '--fail-on-regression') {
      opts.failOnRegression = true;
    } else if (a === '--no-ledger-sync') {
      opts.noLedgerSync = true;
    } else if (a === '--eps' && argv[i + 1]) {
      opts.eps = Math.max(0.01, Number(argv[++i]) || 0.25);
    } else if (!a.startsWith('-')) {
      opts.targets.push(a);
    }
  }
  return opts;
}

function runDiagnoseToJson(targets, jsonPath, opts) {
  const diagArgs = [
    path.join(SCRIPT_DIR, 'diagnose-sim.mjs'),
    ...targets,
    '--seeds', String(opts.seeds),
    '--no-perturb',
    '--no-ablate',
    '--json', jsonPath,
  ];
  if (opts.allSources) diagArgs.push('--all-sources');
  if (opts.with300) diagArgs.push('--with-300');
  if (opts.onlyFile) diagArgs.push('--file', opts.onlyFile);
  if (opts.allSeats) diagArgs.push('--all-seats');
  if (opts.spRoot) diagArgs.push('--sp-root', opts.spRoot);

  // 当前进程已在 Electron Node 24 下运行，直接复用 process.execPath
  const r = spawnSync(process.execPath, diagArgs, {
    stdio: 'inherit',
    env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' },
    cwd: process.cwd(),
  });
  if (r.status !== 0) {
    console.error(`[sim-regression] diagnose-sim 退出码 ${r.status}`);
    process.exit(r.status ?? 1);
  }
  return JSON.parse(fs.readFileSync(jsonPath, 'utf8'));
}

function fmtSigned(n, digits = 2) {
  const s = Math.abs(n) < 1e-9 ? (0).toFixed(digits) : n.toFixed(digits);
  return n > 1e-9 ? `+${s}` : s;
}

function compareReports(oldRep, newRep, eps = 0.25) {
  const knownDoc = loadKnownFindings();
  const oldAgg = aggregateFindings(oldRep.matches || [], knownDoc);
  const newAgg = aggregateFindings(newRep.matches || [], knownDoc);

  const md = [];
  const oldByFile = new Map((oldRep.matches || []).map((m) => [m.file, m]));
  const newByFile = new Map((newRep.matches || []).map((m) => [m.file, m]));
  const allFiles = [...new Set([...oldByFile.keys(), ...newByFile.keys()])];

  md.push('# 模拟器回归对比报告');
  md.push('');
  md.push(`- **基线引擎**：\`${oldRep.engine?.commit || '?'}\`（KITS=${oldRep.engine?.loadedKitCount ?? '?'}） ${oldRep.engine?.subject ? `· ${oldRep.engine.subject}` : ''}`);
  md.push(`- **当前引擎**：\`${newRep.engine?.commit || '?'}\`（KITS=${newRep.engine?.loadedKitCount ?? '?'}） ${newRep.engine?.subject ? `· ${newRep.engine.subject}` : ''}`);
  md.push(`- **指纹净况（已过滤 ${knownDoc.rules.length} 条静默规则）**：🔴 显式 \`${oldAgg.activeDirect.length} → ${newAgg.activeDirect.length}\` 类 · 🟡 线索 \`${oldAgg.activeClue.length} → ${newAgg.activeClue.length}\` 类 · 📦 已知旧账 \`${newAgg.mutedKnownBugs.length}\` 类（已消除可关 \`${newAgg.resolvedKnownBugs.length}\` 类）`);
  md.push('');

  // 指纹净增量对比（跨全盘去重，不受单回合噪音或已知旧账干扰）
  const oldDirectMap = new Map(oldAgg.activeDirect.map((x) => [x.fingerprint, x]));
  const newDirectMap = new Map(newAgg.activeDirect.map((x) => [x.fingerprint, x]));
  const oldClueMap = new Map(oldAgg.activeClue.map((x) => [x.fingerprint, x]));
  const newClueMap = new Map(newAgg.activeClue.map((x) => [x.fingerprint, x]));

  const addedDirect = newAgg.activeDirect.filter((x) => !oldDirectMap.has(x.fingerprint));
  const resolvedDirect = oldAgg.activeDirect.filter((x) => !newDirectMap.has(x.fingerprint));
  const addedClue = newAgg.activeClue.filter((x) => !oldClueMap.has(x.fingerprint));
  const resolvedClue = oldAgg.activeClue.filter((x) => !newClueMap.has(x.fingerprint));

  if (addedDirect.length || resolvedDirect.length || addedClue.length || resolvedClue.length || newAgg.resolvedKnownBugs.length) {
    md.push('## 分级指纹净变化（按根因聚类）');
    for (const x of addedDirect) md.push(`- 🔴 **新增显式报错** \`${x.fingerprint}\`（${x.matchCount} 局 / ${x.roundCount} 回合）：${x.sampleSummary}`);
    for (const x of resolvedDirect) md.push(`- 🟢 **消除显式报错** \`${x.fingerprint}\`（原影响 ${x.matchCount} 局 / ${x.roundCount} 回合）`);
    for (const x of addedClue) md.push(`- 🟡 **新增强线索** \`${x.fingerprint}\`（${x.matchCount} 局 / ${x.roundCount} 回合）：${x.sampleSummary}`);
    for (const x of resolvedClue) md.push(`- 🟢 **消除线索** \`${x.fingerprint}\`（原影响 ${x.matchCount} 局 / ${x.roundCount} 回合）`);
    for (const r of newAgg.resolvedKnownBugs) md.push(`- 🎉 **可关闭已知旧账** \`${r.fingerprint}\`（当前全盘 0 命中 · ${r.reason || ''}）`);
    md.push('');
  }

  md.push('## 对局总览对比');
  md.push('| 对局 | MAE (旧 → 新, Δ) | R1-7 MAE | 异常回合 | 分级指纹 (🔴/🟡 旧→新) | 状态 |');
  md.push('|---|---:|---:|:---:|:---:|:---:|');

  const roundChanges = [];
  let regressedRounds = 0;
  let improvedRounds = 0;

  for (const file of allFiles) {
    const om = oldByFile.get(file);
    const nm = newByFile.get(file);
    if (!om || !nm) {
      const oMaeTxt = om?.mae != null ? om.mae.toFixed(3) : '-';
      const nMaeTxt = nm?.mae != null ? nm.mae.toFixed(3) : '-';
      md.push(`| \`${file}\` | ${oMaeTxt} → ${nMaeTxt} | - | - | - | 🆕 仅单侧存在 |`);
      continue;
    }

    if (om.mae == null && nm.mae == null) {
      md.push(`| \`${file}\` | - → - | - | 0 → 0 | 0/0 → 0/0 | ⚪ 无结算回合 |`);
      continue;
    }

    const oldMaeVal = om.mae ?? 0;
    const newMaeVal = nm.mae ?? 0;
    const dMae = newMaeVal - oldMaeVal;
    const oldMae7 = om.maeR1_7 ?? 0;
    const newMae7 = nm.maeR1_7 ?? 0;
    const dMae7 = newMae7 - oldMae7;
    const oldAnom = (om.rounds || []).filter((x) => x.err != null && x.err >= 1.0).length;
    const newAnom = (nm.rounds || []).filter((x) => x.err != null && x.err >= 1.0).length;

    const omAgg = aggregateFindings([om], knownDoc);
    const nmAgg = aggregateFindings([nm], knownDoc);
    const dDirect = nmAgg.activeDirect.length - omAgg.activeDirect.length;
    const dClue = nmAgg.activeClue.length - omAgg.activeClue.length;

    let status = '⚪ 持平';
    if (dMae <= -0.05 || (Math.abs(dMae) < 0.05 && (dDirect < 0 || (dDirect === 0 && dClue < 0)))) status = '🟢 改善';
    else if (dMae >= 0.05 || dDirect > 0) status = '🔴 回退';

    const fpCell = `${omAgg.activeDirect.length}/${omAgg.activeClue.length} → ${nmAgg.activeDirect.length}/${nmAgg.activeClue.length}`;
    const mae7Cell = om.maeR1_7 != null && nm.maeR1_7 != null
      ? `${oldMae7.toFixed(3)} → ${newMae7.toFixed(3)} (${fmtSigned(dMae7, 3)})`
      : '-';

    md.push(
      `| \`${file}\` | ${oldMaeVal.toFixed(3)} → **${newMaeVal.toFixed(3)}** (${fmtSigned(dMae, 3)}) | ${mae7Cell} | ${oldAnom} → ${newAnom} | ${fpCell} | ${status} |`,
    );

    // 逐回合漏怪误差变化
    const oldR = new Map((om.rounds || []).map((x) => [`${x.r}:${x.seat}`, x]));
    const newR = new Map((nm.rounds || []).map((x) => [`${x.r}:${x.seat}`, x]));
    for (const [key, nr] of newR) {
      const or = oldR.get(key);
      if (!or || or.err == null || nr.err == null) continue;
      const de = nr.err - or.err;
      if (Math.abs(de) >= eps) {
        const tag = de < 0 ? '🟢 改善' : '🔴 回退';
        if (de < 0) improvedRounds++;
        else if (de >= 0.5) regressedRounds++;
        roundChanges.push({ file, r: nr.r, seat: nr.seat, act: nr.actLeaks, oldMean: or.simMean, oldErr: or.err, newMean: nr.simMean, newErr: nr.err, de, tag });
      }
    }
  }
  md.push('');

  if (roundChanges.length) {
    md.push(`## 逐回合变化明细（|Δ误差| ≥ ${eps}，共 ${roundChanges.length} 项）`);
    md.push('| 对局 | 回合 | 实机漏 | 旧模拟 (误差) | 新模拟 (误差) | Δ误差 | 结论 |');
    md.push('|---|---:|---:|:---:|:---:|---:|:---:|');
    roundChanges.sort((a, b) => b.de - a.de);
    for (const c of roundChanges) {
      md.push(`| \`${c.file}\` | R${c.r} ${c.seat}P | ${c.act} | ${c.oldMean.toFixed(2)} (${c.oldErr.toFixed(2)}) | ${c.newMean.toFixed(2)} (${c.newErr.toFixed(2)}) | ${fmtSigned(c.de, 2)} | ${c.tag} |`);
    }
    md.push('');
  } else {
    md.push(`## 逐回合变化明细\n- ⚪ 所有回合漏怪误差变化均小于 ${eps}，无显著波动。\n`);
  }

  // 门禁判定：存在漏怪恶化回合(Δ>=0.5) 或 新增未静默的显式报错 DIRECT 指纹
  const hasRegression = regressedRounds > 0 || addedDirect.length > 0;
  md.push(`**结论**：改善回合 ${improvedRounds} · 回退回合(Δ≥0.5) ${regressedRounds} · 显式指纹(+${addedDirect.length}/-${resolvedDirect.length}) · 线索指纹(+${addedClue.length}/-${resolvedClue.length})`);
  return { text: `${md.join('\n')}\n`, hasRegression };
}

function main() {
  const opts = parseArgs(process.argv.slice(2));

  if (opts.compare) {
    const [oldPath, newPath] = opts.compare;
    if (!fs.existsSync(oldPath) || !fs.existsSync(newPath)) {
      console.error(`找不到对比 JSON：${oldPath} 或 ${newPath}`);
      process.exit(1);
    }
    const oldRep = JSON.parse(fs.readFileSync(oldPath, 'utf8'));
    const newRep = JSON.parse(fs.readFileSync(newPath, 'utf8'));
    const { text, hasRegression } = compareReports(oldRep, newRep, opts.eps);
    console.log(`\n${text}`);
    if (opts.out) {
      fs.mkdirSync(path.dirname(opts.out), { recursive: true });
      fs.writeFileSync(opts.out, text, 'utf8');
      console.log(`[sim-regression] 对比报告已保存：${opts.out}`);
    }
    if (opts.failOnRegression && hasRegression) process.exit(1);
    return;
  }

  if (!opts.targets.length && !opts.allSources) {
    console.log('用法：\n  保存全盘基线：npm run sim:regression -- --all-sources --with-300 --save-baseline [debug/sim-baseline.json] [--seeds 6]\n  对比全盘基线：npm run sim:regression -- --all-sources --with-300 [--baseline debug/sim-baseline.json] [--seeds 6] [--out diff.md] [--fail-on-regression]\n  指定路径对比：npm run sim:regression -- <录像或目录...> [--baseline debug/sim-baseline.json]\n  离线对比：npm run sim:regression -- --compare <old.json> <new.json>');
    process.exit(1);
  }

  if (opts.saveBaseline) {
    fs.mkdirSync(path.dirname(opts.baseline), { recursive: true });
    runDiagnoseToJson(opts.targets, opts.baseline, opts);
    console.log(`\n[sim-regression] 基线已保存到：${opts.baseline}`);
    const ledgerScript = path.join(SCRIPT_DIR, 'sim-validation-ledger.mjs');
    const ledgerJson = path.join(LIVE_ROOT, 'debug', 'sim-validation-ledger.json');
    if (!opts.noLedgerSync && fs.existsSync(ledgerScript) && fs.existsSync(ledgerJson)) {
      spawnSync(process.execPath, [ledgerScript, 'scan', '--regular-baseline', opts.baseline], {
        stdio: 'inherit',
        env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' },
        cwd: process.cwd(),
      });
    }
    return;
  }

  if (!fs.existsSync(opts.baseline)) {
    console.error(`[sim-regression] 未找到基线文件：${opts.baseline}\n请先运行 --save-baseline 生成基线。`);
    process.exit(1);
  }

  const oldRep = JSON.parse(fs.readFileSync(opts.baseline, 'utf8'));
  const tmpJson = path.join(os.tmpdir(), `sim-regression-${Date.now()}.json`);
  try {
    const newRep = runDiagnoseToJson(opts.targets, tmpJson, opts);
    const { text, hasRegression } = compareReports(oldRep, newRep, opts.eps);
    console.log(`\n${text}`);
    if (opts.out) {
      fs.mkdirSync(path.dirname(opts.out), { recursive: true });
      fs.writeFileSync(opts.out, text, 'utf8');
      console.log(`[sim-regression] 对比报告已保存：${opts.out}`);
    }
    if (opts.failOnRegression && hasRegression) process.exit(1);
  } finally {
    if (fs.existsSync(tmpJson)) fs.unlinkSync(tmpJson);
  }
}

main();
