/**
 * 单回合战斗显微镜 CLI（取代一次性 debug_rX / trace_enemy / ablate 脚本）
 *
 * 用法：
 *   npm run sim:inspect -- <record.jsonl> --round 5 [--seat 4] [--seed 1] [--step 5]
 *     [--trace-enemy 6|enemy_1373_ltnhor]
 *     [--disable-enemy-kit enemy_1376_ltndru,enemy_1373_ltnhor]
 *     [--disable-enemy-range enemy_1376_ltndru]
 *     [--seeds 10]   (多 seed 汇总模式，适合快速反事实对比)
 *     [--sp-root <dir>]
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import {
  own,
  resolveSpRoot,
  versionToSpId,
  loadSimModules,
  createSpecBuilder,
} from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const LIVE_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { readRecord } = require(path.join(LIVE_ROOT, 'dist/engine/record.js'));
const { loadChessData } = require(path.join(LIVE_ROOT, 'dist/engine/chess.js'));
const { resolveChessData } = require(path.join(LIVE_ROOT, 'dist/engine/version.js'));
const { LiveEngine } = require(path.join(LIVE_ROOT, 'dist/engine/engine.js'));

function parseArgs(argv) {
  const opts = {
    file: '',
    round: null,
    seat: null,
    seed: null,
    seeds: 1,
    step: 5,
    traceEnemy: '',
    disableKit: new Set(),
    disableRange: new Set(),
    spRoot: '',
    noMap: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if ((a === '--round' || a === '-r') && argv[i + 1]) opts.round = Number(argv[++i]);
    else if ((a === '--seat' || a === '-s') && argv[i + 1]) opts.seat = Number(argv[++i]);
    else if (a === '--seed' && argv[i + 1]) opts.seed = Number(argv[++i]);
    else if (a === '--seeds' && argv[i + 1]) opts.seeds = Math.max(1, Number(argv[++i]) || 1);
    else if (a === '--step' && argv[i + 1]) opts.step = Math.max(1, Number(argv[++i]) || 5);
    else if (a === '--trace-enemy' && argv[i + 1]) opts.traceEnemy = argv[++i];
    else if (a === '--disable-enemy-kit' && argv[i + 1]) {
      for (const id of argv[++i].split(',').map((s) => s.trim()).filter(Boolean)) opts.disableKit.add(id);
    } else if (a === '--disable-enemy-range' && argv[i + 1]) {
      for (const id of argv[++i].split(',').map((s) => s.trim()).filter(Boolean)) opts.disableRange.add(id);
    } else if (a === '--sp-root' && argv[i + 1]) opts.spRoot = argv[++i];
    else if (a === '--no-map') opts.noMap = true;
    else if (!a.startsWith('-') && !opts.file) opts.file = a;
  }
  return opts;
}

function parse371(buf) {
  if (!buf || buf.length < 3) return null;
  let o = 0;
  const round = buf[o++];
  const n1 = buf.readUInt16BE(o); o += 2;
  const states = [];
  for (let i = 0; i < n1 && o + 7 <= buf.length; i++) {
    states.push({ uid: buf.readUInt32BE(o), hpPct: buf[o + 4], spPct: buf[o + 5], redeploy: buf[o + 6] });
    o += 7;
  }
  const stats = [];
  if (o + 2 <= buf.length) {
    const n2 = buf.readUInt16BE(o); o += 2;
    for (let i = 0; i < n2 && o + 12 <= buf.length; i++) {
      stats.push({ uid: buf.readUInt32BE(o), atk: buf.readUInt32BE(o + 4), aspd: buf.readUInt32BE(o + 8) });
      o += 12;
    }
  }
  return { round, states, stats };
}

function extractAsciiTokens(buf, prefix) {
  if (!buf || !buf.length) return [];
  const str = buf.toString('latin1');
  const re = new RegExp(`${prefix}[A-Za-z0-9_]+`, 'g');
  const counts = new Map();
  let m;
  while ((m = re.exec(str))) counts.set(m[0], (counts.get(m[0]) || 0) + 1);
  return [...counts.entries()].map(([id, count]) => ({ id, count }));
}

function applyDisables(b, opts) {
  if (!opts.disableKit.size && !opts.disableRange.size) return;
  b.on('enemySpawn', ({ enemy }) => {
    if (opts.disableKit.has(enemy.defId) && enemy.mem?.ab) enemy.mem.ab.list = [];
    if (opts.disableRange.has(enemy.defId)) enemy.base.rangeRadius = 0;
  });
}

function renderGridAndRoutes(b, built) {
  console.log('\n=== MAP GRID (local r=6..0, c=1..11) ===');
  for (let r = 13; r >= 7; r--) {
    let line = `r=${r - 7}: `;
    for (let c = 1; c <= 11; c++) {
      const t = b.grid.tile(r, c);
      const op = b.allyUnits.find((u) => u.kind === 'op' && u.tileR === r && u.tileC === c);
      const ch = t.special
        ? t.special[0].toUpperCase()
        : (t.pass === 'ALL' ? (t.build === 'ALL' ? '.' : 'f') : (t.build === 'RANGED' ? 'h' : '#'));
      line += (op ? `[${op.name[0]}]` : ` ${ch} `).padEnd(5);
    }
    console.log(line);
  }
  const endTiles = b.grid.specialTiles('end').filter(([r, c]) => r >= 7 && r <= 13 && c <= 11);
  if (endTiles.length) {
    const [er, ec] = endTiles[0];
    const ff = b.grid.flowField(er, ec);
    const starts = new Set();
    for (const s of built.spec.spawns || []) {
      const rt = built.spec.routes?.[s.routeIndex];
      if (rt?.motion === 'WALK' && Array.isArray(rt.start)) starts.add(`${rt.start[0]},${rt.start[1]}`);
    }
    for (const key of starts) {
      let [r, c] = key.split(',').map(Number);
      const pts = [];
      for (let i = 0; i < 32; i++) {
        pts.push(`(${r - 7},${c})`);
        const nxt = ff.next[r * 21 + c];
        if (nxt < 0) break;
        r = Math.floor(nxt / 21); c = nxt % 21;
      }
      console.log(`  WALK route -> (${er - 7},${ec}): ${pts.join(' -> ')}`);
    }
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (!opts.file || !opts.round) {
    console.log('用法：npm run sim:inspect -- <record.jsonl> --round <N> [--seat <S>] [--seed <seed>] [--seeds <N>] [--step 5] [--trace-enemy <id|defId>] [--disable-enemy-kit <id,...>] [--disable-enemy-range <id,...>]');
    process.exit(1);
  }
  const recPath = path.resolve(opts.file);
  if (!fs.existsSync(recPath)) {
    console.error(`找不到录像文件：${recPath}`);
    process.exit(1);
  }

  const spRoot = resolveSpRoot(opts.spRoot);
  const baseChess = loadChessData(LIVE_ROOT);
  const rec = readRecord(recPath);
  const mySeat = rec.header.seat;
  const targetSeat = opts.seat ?? mySeat;
  const eng = new LiveEngine(resolveChessData(baseChess, rec), mySeat, true);

  let snap = null;
  let prevPhase = null;
  let startT = null;
  const self335 = [];
  const self337 = [];
  const self371 = [];
  let effects302 = [];
  let actualBattle = null;
  let assistInfo = null;

  for (const f of rec.frames) {
    eng.push(f);
    const r = eng.state.round;
    const p = eng.state.phase;
    if (r === opts.round) {
      if (p === 'battle' && prevPhase !== 'battle') {
        startT = f.t;
        if (f.msg === 302 && f.data) effects302 = extractAsciiTokens(f.data, 'aceffect_enemy_');
        snap = eng.buildSimSnapshot({ seat: targetSeat });
      }
      if (p === 'battle' && startT != null) {
        const dt = (f.t - startT) / 1000;
        if (f.msg === 335 && f.data?.length >= 9) {
          self335.push({ dt, enemyUid: f.data.readUInt32BE(0), killerUid: f.data.readUInt32BE(4), flag: f.data[8] });
        } else if (f.msg === 337 && f.data?.length >= 5) {
          self337.push({ dt, enemyUid: f.data.readUInt32BE(0), flag: f.data[4] });
        } else if (f.msg === 371 && f.data) {
          const parsed = parse371(f.data);
          if (parsed) self371.push({ dt, ...parsed });
        }
      }
      if (eng.state.battle) actualBattle = { ...eng.state.battle };
      if (eng.state.assistance?.round === r) {
        const ap = (eng.state.assistance.players || []).find((x) => x.seat === targetSeat);
        if (ap) assistInfo = ap;
      }
    }
    prevPhase = p;
  }

  if (!snap) {
    console.error(`未在录像中找到 R${opts.round} ${targetSeat}P 的开战快照。`);
    process.exit(1);
  }

  const mods = await loadSimModules(spRoot);
  const spVer = versionToSpId(rec.header.gameVersion || 'V3_1_1');
  const raw = mods.getVersionData(spVer);
  mods.setData(raw);
  mods.setGameData(raw);
  const ds = new mods.DataSource(raw, null);
  const { buildSpecFromSnapshot } = createSpecBuilder(mods);
  const built = buildSpecFromSnapshot(snap, { spVersion: spVer, raw, ds, gds: new Map() });

  const activeBonds = (snap.bonds || []).filter((x) => x.active || x.count > 0)
    .map((x) => `${x.id}:${x.count}${x.active ? '*' : ''}${x.layers ? `(L${x.layers})` : ''}`);
  console.log(`=== R${opts.round} ${targetSeat}P | ${path.basename(recPath)} ===`);
  console.log(`ver=${spVer} | mode=${built.modeId} | map=${snap.mapId} | wave=${built.waveObj.templateId} | scale=(hp×${(built.scale.hpMul ?? 1).toFixed(3)}, atk×${(built.scale.atkMul ?? 1).toFixed(3)}, spd×${built.scale.speedMul ?? 1})`);
  console.log(`band=${snap.bandId || '-'} | cmd=${snap.commandEffectId || '-'} | bonds=[${activeBonds.join(', ')}]`);
  if (effects302.length) console.log(`302 effects: ${effects302.map((e) => `${e.id}×${e.count}`).join(', ')}`);
  if (opts.disableKit.size || opts.disableRange.size) {
    console.log(`COUNTERFACTUAL: disableKit=[${[...opts.disableKit].join(',')}] disableRange=[${[...opts.disableRange].join(',')}]`);
  }
  if (assistInfo || actualBattle) {
    const assistTxt = assistInfo ? `协防漏=${assistInfo.leaks} (${(assistInfo.enemies || []).map((e) => `${e.enemyName || e.enemyId}×${e.total ?? 1}`).join(', ') || '-'})` : '';
    const bTxt = targetSeat === mySeat && actualBattle ? `实机结算: kills=${actualBattle.kills} leaks=${actualBattle.leaks}` : '';
    console.log(`REAL RESULT: ${[bTxt, assistTxt].filter(Boolean).join(' | ')}`);
  }

  // 多 seed 汇总模式
  if (opts.seeds > 1) {
    const leaks = [];
    const hist = {};
    const leakByEnemy = new Map();
    for (let k = 1; k <= opts.seeds; k++) {
      const seed = k * 1009 + opts.round * 37 + targetSeat;
      const b = mods.createBattleFromSpec({ ...built.spec, seed }, ds, { recordEvents: false });
      applyDisables(b, opts);
      b.start();
      while (!b.finished) b.step();
      const pp = b.result()?.perPlayer?.[built.playerId];
      const counted = (pp?.leaked || []).filter((l) => l && l.counted !== false);
      leaks.push(counted.length);
      hist[counted.length] = (hist[counted.length] || 0) + 1;
      for (const l of counted) leakByEnemy.set(l.enemyKey, (leakByEnemy.get(l.enemyKey) || 0) + 1);
    }
    const mean = leaks.reduce((a, x) => a + x, 0) / leaks.length;
    console.log(`\n=== MULTI-SEED (${opts.seeds} seeds) ===`);
    console.log(`mean=${mean.toFixed(2)} [${Math.min(...leaks)}..${Math.max(...leaks)}] hist=${JSON.stringify(hist)}`);
    const top = [...leakByEnemy.entries()].sort((a, b) => b[1] - a[1])
      .map(([id, cnt]) => `${raw.enemies?.[id]?.name || id}(${id})×${(cnt / opts.seeds).toFixed(2)}`);
    if (top.length) console.log(`leaked enemies: ${top.join(', ')}`);
  }

  // 单 seed 显微镜
  const repSeed = opts.seed ?? (1009 + opts.round * 37 + targetSeat);
  const b = mods.createBattleFromSpec({ ...built.spec, seed: repSeed }, ds, { recordEvents: false });
  applyDisables(b, opts);

  const perOp = new Map();
  const traceHits = [];
  const spawnLines = [];
  const deathLines = [];
  const traceTarget = opts.traceEnemy;

  b.on('enemySpawn', ({ enemy }) => {
    spawnLines.push(
      `  t=${enemy.spawnTime != null ? enemy.spawnTime.toFixed(2) : b.time.toFixed(2)} id=${enemy.id} ${enemy.defId}(${enemy.name}) hp=${Math.round(enemy.s.maxHp)} atk=${Math.round(enemy.s.atk)} def=${Math.round(enemy.s.def)} res=${Math.round(enemy.s.res)} spd=${enemy.s.moveSpeed} rng=${enemy.base.rangeRadius} pos=(${(enemy.y - 7).toFixed(1)},${enemy.x.toFixed(1)})`,
    );
  });
  b.on('damaged', ({ source, target, dmg }) => {
    if (source?.side === 'ally' && target?.side === 'enemy') {
      const k = `${source.name}@(${source.tileR - 7},${source.tileC})`;
      let r = perOp.get(k);
      if (!r) { r = { hits: 0, dmg: 0, byEnemy: {} }; perOp.set(k, r); }
      r.hits++; r.dmg += Math.round(dmg.amount);
      const ek = `${target.id}:${target.name}`;
      r.byEnemy[ek] = (r.byEnemy[ek] || 0) + Math.round(dmg.amount);
    }
    if (traceTarget && target?.side === 'enemy' && (String(target.id) === traceTarget || target.defId === traceTarget)) {
      const src = source ? `${source.name}@(${source.tileR - 7},${source.tileC})` : 'env';
      traceHits.push(
        `  t=${b.time.toFixed(2)} ${src} -> ${target.id}:${target.name}@(${(target.y - 7).toFixed(2)},${target.x.toFixed(2)}) raw=${Math.round(dmg.amount)} type=${dmg.type} sk=${!!dmg.isSkill} tags=[${(dmg.tags || []).join(',')}] hpLeft=${Math.round(target.hp)}`,
      );
    }
  });
  b.on('death', ({ unit, reason, killer }) => {
    const kl = killer ? (killer.kind === 'op' ? `${killer.name}@(${killer.tileR - 7},${killer.tileC})` : killer.name) : '-';
    deathLines.push(
      `  t=${b.time.toFixed(2)} [${unit.side === 'ally' ? 'ALLY' : 'ENM '}] ${unit.id}:${unit.name}@(${(unit.y - 7).toFixed(1)},${unit.x.toFixed(1)}) ${reason} by=${kl}`,
    );
  });

  b.start();
  if (!opts.noMap) renderGridAndRoutes(b, built);

  console.log('\n=== OPERATORS (t=0) ===');
  for (const u of b.allyUnits) {
    if (u.kind !== 'op') continue;
    const sk = u.skill ? `${u.skill.id}(sp=${u.skill.spCost}/init=${u.skill.initSp}/type=${u.skill.spType})` : '-';
    console.log(
      `  uid=${u.uid} ${u.name}@(${u.tileR - 7},${u.tileC}) ${u.defId} atk=${u.s.atk.toFixed(1)} aspd=${Math.round(u.s.aspd)} hp=${Math.round(u.s.maxHp)} def=${Math.round(u.s.def)} res=${Math.round(u.s.res)} bat=${u.base.bat} blk=${u.s.blockCnt} sk=${sk} buffs=[${u.buffs.map((x) => x.key).join(',')}]`,
    );
  }

  if (targetSeat === mySeat && (self335.length || self371.length)) {
    const nameByUid = new Map((snap.board || []).map((u) => [u.uid, `${u.name}@(${u.x},${u.y})`]));
    console.log('\n=== REAL TELEMETRY (335 kills + 371 snapshots) ===');
    const mergedReal = [
      ...self335.map((k) => ({ dt: k.dt, line: `  wall=${k.dt.toFixed(2)}s [335 KILL] #${k.enemyUid} <- ${nameByUid.get(k.killerUid) || k.killerUid}` })),
      ...self337.map((l) => ({ dt: l.dt, line: `  wall=${l.dt.toFixed(2)}s [337 LEAK] #${l.enemyUid}` })),
      ...self371.map((s) => ({
        dt: s.dt,
        line: `  wall=${s.dt.toFixed(2)}s [371] HP/SP: ${s.states.map((x) => `${nameByUid.get(x.uid) || x.uid}:${x.hpPct}%/${x.spPct}%`).join(' | ')}` +
          (s.stats.length ? `\n             STATS: ${s.stats.map((x) => `${nameByUid.get(x.uid) || x.uid}=${x.atk}/${x.aspd}`).join(' | ')}` : ''),
      })),
    ].sort((a, b2) => a.dt - b2.dt);
    for (const m of mergedReal.slice(0, 40)) console.log(m.line);
    if (mergedReal.length > 40) console.log(`  ... (${mergedReal.length - 40} more telemetry frames omitted)`);
  }

  const snapLines = [];
  let nextT = opts.step;
  while (!b.finished) {
    b.step();
    if (b.time >= nextT) {
      const ops = b.allyUnits.filter((u) => u.kind === 'op' && u.alive).map((u) => {
        const hp = Math.round((100 * u.hp) / u.s.maxHp);
        const sp = u.skill ? (u.skill.active ? 'ACT' : `${Math.round((100 * u.skill.sp) / Math.max(1, u.skill.spCost))}%`) : '-';
        return `${u.name}(${u.tileR - 7},${u.tileC}):${hp}%/${sp}`;
      });
      const es = b.enemies.filter((e) => e.alive).map((e) => `${e.id}:${e.name}@(${(e.y - 7).toFixed(1)},${e.x.toFixed(1)}) ${Math.round(e.hp)}/${Math.round(e.s.maxHp)} blk=${e.blockedBy?.name || '-'}`);
      snapLines.push(`  t=${String(nextT).padStart(3)}s | OPS: ${ops.join(' ')}\n        | ENM: ${es.join(' ; ') || '(none)'}`);
      nextT += opts.step;
    }
  }

  const pp = b.result()?.perPlayer?.[built.playerId];
  const leaked = (pp?.leaked || []).filter((l) => l && l.counted !== false);
  console.log(`\n=== SIM SEED=${repSeed} RESULT: dur=${b.time.toFixed(1)}s kills=${pp?.killed ?? 0} leaks=${leaked.length} errors=${b.errors.length} ===`);
  if (b.errors.length) console.log('ERRORS:', b.errors.slice(0, 5));

  console.log('\n=== ENEMY SPAWNS ===');
  for (const l of spawnLines) console.log(l);

  console.log('\n=== DEATHS & LEAKS ===');
  for (const l of deathLines) console.log(l);

  console.log(`\n=== SNAPSHOTS (every ${opts.step}s) ===`);
  for (const l of snapLines) console.log(l);

  console.log('\n=== PER-OP RAW DAMAGE ===');
  for (const [k, v] of perOp) {
    const breakdown = Object.entries(v.byEnemy).sort((a, b2) => b2[1] - a[1]).map(([ek, d]) => `${ek}:${d}`).join(', ');
    console.log(`  ${k}: hits=${v.hits} rawDmg=${v.dmg} | ${breakdown}`);
  }

  if (traceTarget) {
    console.log(`\n=== TRACE HITS ON ${traceTarget} (${traceHits.length} hits) ===`);
    for (const l of traceHits.slice(0, 80)) console.log(l);
    if (traceHits.length > 80) console.log(`  ... (${traceHits.length - 80} more hits omitted)`);
  }
}

main().catch((err) => {
  console.error('[inspect-round] 运行失败:', err);
  process.exit(1);
});
