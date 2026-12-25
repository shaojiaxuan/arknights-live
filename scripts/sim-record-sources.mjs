/**
 * 模拟器校验录包多目录统一发现与元信息提取共享模块
 *
 * 统一覆盖 3 处本地录像来源（按文件名去重）：
 *   1. records  : <LIVE_ROOT>/records
 *   2. debug    : <LIVE_ROOT>/debug
 *   3. appdata  : %APPDATA%/arknights-live/records
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
export const LIVE_ROOT = path.resolve(SCRIPT_DIR, '..');

function resolveAppDataRecordsDir() {
  if (process.env.AK_LIVE_APPDATA_RECORDS) {
    return path.resolve(process.env.AK_LIVE_APPDATA_RECORDS);
  }
  const appData = process.env.APPDATA || path.join(os.homedir(), 'AppData', 'Roaming');
  return path.join(appData, 'arknights-live', 'records');
}

export function getDefaultRecordSources(liveRoot = LIVE_ROOT) {
  const list = [
    { id: 'records', label: 'records/', dir: path.join(liveRoot, 'records') },
    { id: 'debug', label: 'debug/', dir: path.join(liveRoot, 'debug') },
    { id: 'appdata', label: 'AppData', dir: resolveAppDataRecordsDir() },
  ];
  return list.map((s) => ({ ...s, exists: fs.existsSync(s.dir) }));
}

export function inferSourceId(filePath, liveRoot = LIVE_ROOT) {
  const norm = path.resolve(filePath).toLowerCase();
  for (const s of getDefaultRecordSources(liveRoot)) {
    const d = path.resolve(s.dir).toLowerCase();
    if (norm === d || norm.startsWith(`${d}${path.sep}`)) return s.id;
  }
  return 'custom';
}

/**
 * 发现并去重 .jsonl 对局录像
 * @param {{ targets?: string[], allSources?: boolean, onlyFile?: string, liveRoot?: string }} opts
 */
export function discoverRecordFiles({ targets = [], allSources = false, onlyFile = '', liveRoot = LIVE_ROOT } = {}) {
  const byFile = new Map();
  const addFile = (absPath, source) => {
    const file = path.basename(absPath);
    if (!file.endsWith('.jsonl')) return;
    if (onlyFile && !file.includes(onlyFile)) return;
    let st;
    try {
      st = fs.statSync(absPath);
    } catch {
      return;
    }
    if (!st.isFile()) return;
    const prev = byFile.get(file);
    if (!prev || st.size > prev.size || (st.size === prev.size && st.mtimeMs > prev.mtimeMs)) {
      byFile.set(file, {
        file,
        filePath: absPath,
        source: source || inferSourceId(absPath, liveRoot),
        size: st.size,
        mtimeMs: st.mtimeMs,
      });
    }
  };

  const scanDir = (dirPath, sourceId) => {
    if (!fs.existsSync(dirPath)) return;
    for (const name of fs.readdirSync(dirPath).sort()) {
      if (!name.endsWith('.jsonl')) continue;
      if (name.endsWith('_snapshot.jsonl') || name === 'worklog.jsonl') continue;
      addFile(path.join(dirPath, name), sourceId);
    }
  };

  const wantsAll = allSources || targets.includes('@all');
  if (wantsAll) {
    for (const src of getDefaultRecordSources(liveRoot)) {
      if (src.exists) scanDir(src.dir, src.id);
    }
  }

  for (const t of targets) {
    if (!t || t === '@all') continue;
    const abs = path.resolve(t);
    if (!fs.existsSync(abs)) {
      console.error(`[warn] 找不到路径：${abs}`);
      continue;
    }
    const st = fs.statSync(abs);
    if (st.isDirectory()) {
      scanDir(abs, inferSourceId(abs, liveRoot));
    } else if (st.isFile() && abs.endsWith('.jsonl')) {
      addFile(abs, inferSourceId(abs, liveRoot));
    }
  }

  return [...byFile.values()].sort((a, b) => a.file.localeCompare(b.file));
}

export function readSimEngineMeta(spRoot) {
  const upstreamPath = path.join(spRoot, 'UPSTREAM.json');
  if (fs.existsSync(upstreamPath)) {
    try {
      const up = JSON.parse(fs.readFileSync(upstreamPath, 'utf8'));
      const fullCommit = String(up.commit || '');
      return {
        kind: 'vendor',
        spRoot,
        version: up.version || 'unknown',
        commit: fullCommit.slice(0, 8),
        fullCommit,
        subject: up.commitSubject || '',
        syncedAt: up.syncedAt || '',
      };
    } catch { /* ignore */ }
  }
  let commit = '';
  let fullCommit = '';
  let subject = '';
  try {
    fullCommit = execFileSync('git', ['-C', spRoot, 'rev-parse', 'HEAD'], { encoding: 'utf8', windowsHide: true }).trim();
    commit = fullCommit.slice(0, 8);
    subject = execFileSync('git', ['-C', spRoot, 'log', '-1', '--format=%s'], { encoding: 'utf8', windowsHide: true }).trim();
  } catch { /* ignore */ }
  return { kind: 'repo', spRoot, version: '', commit, fullCommit, subject, syncedAt: '' };
}

/**
 * 单遍重放 .jsonl 提取对局元数据（不跑战斗模拟，毫秒级）
 */
export function inspectRecordMetadata(filePath, baseChess, source = '', liveRoot = LIVE_ROOT) {
  const { readRecord } = require(path.join(liveRoot, 'dist/engine/record.js'));
  const { resolveChessData } = require(path.join(liveRoot, 'dist/engine/version.js'));
  const { LiveEngine } = require(path.join(liveRoot, 'dist/engine/engine.js'));

  const st = fs.statSync(filePath);
  const rec = readRecord(filePath);
  const has300 = rec.frames.some((fr) => fr.msg === 300);
  const chess = resolveChessData(baseChess, rec);
  const eng = new LiveEngine(chess, rec.header.seat, true);

  let maxRound = 0;
  const settledRegularRounds = new Set();
  const enteredRegularBattleRounds = new Set();
  const bossMap = new Map(); // round -> { round, bossId, bossName, hidden }
  let prevPhase = null;

  for (const fr of rec.frames) {
    const steps = eng.push(fr);
    const r = eng.state.round || 0;
    const p = eng.state.phase;
    if (r > maxRound) maxRound = r;
    if (r >= 1 && r <= 13 && p === 'battle' && prevPhase !== 'battle') {
      enteredRegularBattleRounds.add(r);
    }
    if ((r === 14 || r === 15) && eng.state.boss?.id) {
      const b = eng.state.boss;
      if (!bossMap.has(r) || (!bossMap.get(r).bossName && b.name)) {
        bossMap.set(r, {
          round: r,
          bossId: b.id,
          bossName: b.name || b.id,
          hidden: Boolean(b.hidden),
        });
      }
    }
    for (const s of steps) {
      if (s.kind === 'result' && s.state?.round >= 1 && s.state.round <= 13) {
        settledRegularRounds.add(s.state.round);
      }
    }
    prevPhase = p;
  }

  const finalSnap = eng.snapshot();
  // 补齐仅在 damage 汇总里出现的 Boss 回合
  for (const d of finalSnap.damage || []) {
    if (!bossMap.has(d.round)) {
      bossMap.set(d.round, {
        round: d.round,
        bossId: d.bossId || '',
        bossName: d.bossName || d.bossId || `R${d.round} Boss`,
        hidden: Boolean(d.hidden),
      });
    }
  }

  const bosses = [...bossMap.values()].sort((a, b) => a.round - b.round);
  const regularBattleCount = Math.max(settledRegularRounds.size, enteredRegularBattleRounds.size);

  return {
    file: path.basename(filePath),
    filePath: path.resolve(filePath),
    source: source || inferSourceId(filePath, liveRoot),
    size: st.size,
    mtimeMs: st.mtimeMs,
    has300,
    gameVersion: finalSnap.gameVersion || rec.header.gameVersion || 'V3_1_1',
    modeId: finalSnap.modeId || '',
    mapId: finalSnap.mapId || '',
    mySeat: finalSnap.mySeat ?? rec.header.seat ?? 0,
    maxRound,
    regularBattleCount,
    settledRegularCount: settledRegularRounds.size,
    bosses,
  };
}
