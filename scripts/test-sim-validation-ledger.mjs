/**
 * 校验管理工具链自测（scripts/sim-record-sources.mjs & scripts/sim-validation-ledger.mjs）
 * 运行：node scripts/run-node22.js scripts/test-sim-validation-ledger.mjs
 */

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { LIVE_ROOT, discoverRecordFiles, getDefaultRecordSources } from './sim-record-sources.mjs';

const require = createRequire(import.meta.url);
const { FIXTURE_RECORDS_DIR } = require('./record-helper.js');
import {
  baseChessIdOf,
  detectScaleMismatch,
  detectPanelFindings,
  detectMissedSkillFindings,
  aggregateFindings,
} from './sim-findings.mjs';

const LEDGER_SCRIPT = path.join(LIVE_ROOT, 'scripts', 'sim-validation-ledger.mjs');

function runLedger(args, extraEnv = {}) {
  const r = spawnSync(process.execPath, [LEDGER_SCRIPT, ...args], {
    encoding: 'utf8',
    env: { ...process.env, ELECTRON_RUN_AS_NODE: '1', ...extraEnv },
    cwd: LIVE_ROOT,
  });
  return r;
}

// 1. 多目录发现与去重测试
{
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-sources-'));
  try {
    const dirA = path.join(tmp, 'a');
    const dirB = path.join(tmp, 'b');
    fs.mkdirSync(dirA);
    fs.mkdirSync(dirB);
    fs.writeFileSync(path.join(dirA, 'match_1.jsonl'), 'short\n');
    fs.writeFileSync(path.join(dirB, 'match_1.jsonl'), 'much longer content\n');
    fs.writeFileSync(path.join(dirA, 'match_2.jsonl'), 'abc\n');
    fs.writeFileSync(path.join(dirA, 'match_2_snapshot.jsonl'), 'skip\n');
    fs.writeFileSync(path.join(dirA, 'worklog.jsonl'), 'skip\n');

    const res = discoverRecordFiles({ targets: [dirA, dirB], allSources: false, liveRoot: LIVE_ROOT });
    assert.equal(res.length, 2, '应按文件名去重并忽略快照和工作日志');
    const m1 = res.find((x) => x.file === 'match_1.jsonl');
    assert.equal(m1.filePath, path.join(dirB, 'match_1.jsonl'), '同名冲突应保留较大文件');
    console.log('PASS 1: discoverRecordFiles 去重与快照过滤');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

// 2. 默认 3 来源解析测试
{
  const srcs = getDefaultRecordSources(LIVE_ROOT);
  assert.deepEqual(srcs.map((s) => s.id), ['records', 'debug', 'appdata']);
  console.log('PASS 2: getDefaultRecordSources 返回 records / debug / appdata');
}

// 3. 台账全生命周期隔离测试（scan -> import-notes -> 再次 scan 不覆盖 audited -> record -> pending）
{
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ledger-'));
  try {
    const ledgerJson = path.join(tmp, 'ledger.json');
    const ledgerMd = path.join(tmp, 'ledger.md');
    const fakeReg = path.join(tmp, 'reg.json');
    const fakeBoss = path.join(tmp, 'boss.json');
    const notesPath = path.join(tmp, 'notes.json');

    // 取 2 份公开脱敏录像做完全隔离的小规模测试（不依赖私有 records/ 或 %APPDATA%）
    const sampleFiles = discoverRecordFiles({ targets: [FIXTURE_RECORDS_DIR], allSources: false, liveRoot: LIVE_ROOT });
    assert.ok(sampleFiles.length >= 2, '公开测试样例目录需至少包含 2 份录像');
    const f1 = sampleFiles.find((x) => x.file === 'fixture-v3_1-multi-early-stop.jsonl') || sampleFiles[0];
    const f2 = sampleFiles.find((x) => x.file === 'fixture-v3_1_1-multi-full.jsonl') || sampleFiles[1];

    fs.writeFileSync(fakeReg, JSON.stringify({
      generatedAt: '2026-12-13T15:00:00.000Z',
      seeds: 6,
      engine: { commit: 'cec78fcf', subject: 'test' },
      matches: [
        { file: f1.file, verifiedRounds: 1, mae: 0.0, maeR1_7: 0.0, hiddenIssues: [], rounds: [{ r: 1, seat: 4, err: 0, actLeaks: 0, simMean: 0 }] },
        { file: f2.file, verifiedRounds: 13, mae: 0.5, maeR1_7: 0.2, hiddenIssues: [{ round: 5, panelDiffs: [{}], missedSkills: [] }], rounds: [{ r: 5, seat: 1, err: 1.5, actLeaks: 2, simMean: 0.5 }] },
      ],
    }));
    fs.writeFileSync(fakeBoss, JSON.stringify({
      generatedAt: '2026-12-13T15:00:00.000Z',
      seeds: 6,
      engine: { commit: 'cec78fcf', subject: 'test' },
      cohort300: { modeT: { killTimeAbsErr: { median: 14.08 }, l4PlayerFull: { median: 18.5 } } },
      fightReports: [
        { file: f2.file, round: 14, bossId: 'boss_13', bossName: '假想敌：鳍', hidden: false, fightDurWallSec: 36.4, simKillWallSec: 40.0, killTimeErrPct: 9.89, killRatePct: 100 },
      ],
    }));

    const rScan1 = runLedger(['scan', '--dir', FIXTURE_RECORDS_DIR, '--ledger', ledgerJson, '--md', ledgerMd, '--regular-baseline', fakeReg, '--boss-baseline', fakeBoss]);
    assert.equal(rScan1.status, 0, `scan 失败: ${rScan1.stderr}`);
    let data = JSON.parse(fs.readFileSync(ledgerJson, 'utf8'));
    assert.equal(data.matches[f1.file].regular.auditStatus, 'baseline_only', '首次吸收基线应为 baseline_only');
    assert.equal(data.matches[f2.file].regular.baseline.anomalies, 1);
    assert.equal(data.matches[f2.file].boss.auditStatus, 'baseline_only');

    // import-notes 标记 f1 为 audited
    fs.writeFileSync(notesPath, JSON.stringify({
      [f1.file]: {
        regular: { auditStatus: 'audited', auditedAt: '2026-12-08', scope: 'R1', summary: '测试审计结论', linkedFixes: ['PR#1091'] },
      },
    }));
    const rImp = runLedger(['import-notes', notesPath, '--ledger', ledgerJson, '--md', ledgerMd]);
    assert.equal(rImp.status, 0, `import-notes 失败: ${rImp.stderr}`);

    // 再次 scan 吸收基线，不能把已 audited 的 f1 降级回 baseline_only
    const rScan2 = runLedger(['scan', '--dir', FIXTURE_RECORDS_DIR, '--ledger', ledgerJson, '--md', ledgerMd, '--regular-baseline', fakeReg, '--boss-baseline', fakeBoss]);
    assert.equal(rScan2.status, 0, `第二次 scan 失败: ${rScan2.stderr}`);
    data = JSON.parse(fs.readFileSync(ledgerJson, 'utf8'));
    assert.equal(data.matches[f1.file].regular.auditStatus, 'audited', '重复 scan 不得降级 audited 状态');
    assert.deepEqual(data.matches[f1.file].regular.linkedFixes, ['PR#1091']);

    // record 单条更新与问题登记
    const rRec = runLedger([
      'record', '--ledger', ledgerJson, '--md', ledgerMd,
      '--file', f2.file,
      '--regular-status', 'partial',
      '--regular-scope', 'R1-R7',
      '--regular-summary', '仅查前7回合',
      '--fixes', 'cec78fcf',
      '--issues', '待查R8;待查R12',
    ]);
    assert.equal(rRec.status, 0, `record 失败: ${rRec.stderr}`);
    data = JSON.parse(fs.readFileSync(ledgerJson, 'utf8'));
    assert.equal(data.matches[f2.file].regular.auditStatus, 'partial');
    assert.deepEqual(data.matches[f2.file].regular.openIssues, ['待查R8', '待查R12']);
    const mdText = fs.readFileSync(ledgerMd, 'utf8');
    assert.ok(mdText.includes('待查R8'), 'Markdown 仪表盘应渲染未闭环问题');
    assert.ok(mdText.includes('cec78fcf'), 'Markdown 仪表盘应渲染当前引擎与修复');

    const rPend = runLedger(['pending', '--ledger', ledgerJson, '--md', ledgerMd]);
    assert.equal(rPend.status, 0, `pending 失败: ${rPend.stderr}`);
    assert.ok(rPend.stdout.includes('待深度审计常规对局'));
    console.log('PASS 3: sim-validation-ledger scan / import-notes / 非破坏性合并 / record / pending');

    // 4. 分级检测器、指纹聚类与 mute/unmute/findings 全链路测试
    const knownJson = path.join(tmp, 'known.json');
    assert.equal(baseChessIdOf('chess_char_4_14_a'), 'chess_char_4_14');
    assert.equal(baseChessIdOf('chess_char_4_14_b'), 'chess_char_4_14');

    const scFind = detectScaleMismatch({
      round: 5,
      seat: 1,
      gameVersion: 'V3_1',
      modeId: 'mode_multi_abyss',
      realScale302: { hpMul: 2.2, atkMul: 1.3, speedMul: 1.0 },
      simScale: { hpMul: 2.2, atkMul: 1.3, speedMul: 1.3 },
    });
    assert.equal(scFind.length, 1);
    assert.equal(scFind[0].level, 'DIRECT');
    assert.equal(scFind[0].fingerprint, 'SCALE_MISMATCH:V3_1:mode_multi_abyss');

    // 面板分级：3 人同向 >=2.5% -> PANEL_SYSTEMIC；单人微差 (<2%) -> LOW
    const pSys = detectPanelFindings({
      round: 8,
      seat: 3,
      modeId: 'mode_multi_abyss',
      panelDiffs: [
        { uid: 1, name: 'A', chessId: 'chess_char_1_01_a', realAtk: 1000, simAtk: 960, atkDiff: -40, realAspd: 100, simAspd: 100, aspdDiff: 0 },
        { uid: 2, name: 'B', chessId: 'chess_char_1_02_a', realAtk: 1000, simAtk: 960, atkDiff: -40, realAspd: 100, simAspd: 100, aspdDiff: 0 },
        { uid: 3, name: 'C', chessId: 'chess_char_1_03_a', realAtk: 1000, simAtk: 960, atkDiff: -40, realAspd: 100, simAspd: 100, aspdDiff: 0 },
        { uid: 4, name: 'D', chessId: 'chess_char_1_04_a', realAtk: 3000, simAtk: 3020, atkDiff: 20, realAspd: 100, simAspd: 100, aspdDiff: 0 },
      ],
    });
    assert.ok(pSys.some((x) => x.code === 'PANEL_SYSTEMIC' && x.level === 'DIRECT'), '3人同向偏移应触发 PANEL_SYSTEMIC DIRECT');
    assert.ok(pSys.some((x) => x.code === 'PANEL_DRIFT_MINOR' && x.level === 'LOW'), '3000攻差20点(<1%)应降级为 LOW');

    const msFind = detectMissedSkillFindings({
      round: 9,
      seat: 3,
      missedSkills: [
        { uid: 10, name: '涤火杰西卡', chessId: 'chess_char_4_14_a', pos: '(2,4)', realFirstSkillGt: 25.0 },
        { uid: 11, name: '涤火杰西卡', chessId: 'chess_char_4_14_b', pos: '(2,5)', realFirstSkillGt: 27.0 },
      ],
    });
    assert.equal(msFind.length, 1, '同回合普/精锐形态应按 baseChessId 合并去重');
    assert.equal(msFind[0].fingerprint, 'MISSED_SKILL:chess_char_4_14');

    const agg = aggregateFindings(
      [{ file: 'm1.jsonl', findings: [...scFind, ...pSys, ...msFind] }],
      {
        rules: [
          { fingerprint: 'SCALE_MISMATCH:V3_1:*', kind: 'known_bug', reason: '历史版本已知' },
          { fingerprint: 'MISSING_ENEMY_KIT:enemy_fixed_already', kind: 'known_bug', reason: '已修旧账应提示可关闭' },
        ],
      },
    );
    assert.equal(agg.mutedKnownBugs.length, 1, '通配符 known_bug 应命中静默');
    assert.equal(agg.resolvedKnownBugs.length, 1, '0 命中的 known_bug 应进入可关闭列表');
    assert.equal(agg.activeDirect.length, 1, '未静默的 PANEL_SYSTEMIC 应保留在 activeDirect');
    assert.equal(agg.lowCount, 1, '微差应计入 lowCount 折叠');

    // CLI mute -> findings -> unmute
    const rMute = runLedger([
      'mute', '--ledger', ledgerJson, '--md', ledgerMd,
      '--known-findings', knownJson, '--regular-baseline', fakeReg,
      '--fp', 'PANEL_DIFF:*', '--kind', 'expected_noise', '--reason', '单测临时噪音规则',
    ]);
    assert.equal(rMute.status, 0, `mute 失败: ${rMute.stderr}`);
    const rFind = runLedger(['findings', '--known-findings', knownJson, '--regular-baseline', fakeReg]);
    assert.equal(rFind.status, 0, `findings 失败: ${rFind.stderr}`);
    assert.ok(rFind.stdout.includes('全盘指纹聚类体检'));
    const rUnmute = runLedger([
      'unmute', '--ledger', ledgerJson, '--md', ledgerMd,
      '--known-findings', knownJson, '--regular-baseline', fakeReg,
      '--fp', 'PANEL_DIFF:*',
    ]);
    assert.equal(rUnmute.status, 0, `unmute 失败: ${rUnmute.stderr}`);
    console.log('PASS 4: sim-findings 分级检测 / 聚类 / 通配符静默 / 可关闭旧账检测 / CLI mute-unmute');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

console.log('\nALL SIM VALIDATION LEDGER TESTS PASSED');
