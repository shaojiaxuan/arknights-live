/**
 * 从外部 Stronghold-Protocol 仓库提取「最小无头战斗推演引擎」到 vendor/stronghold-sim/：
 *  - 仅追踪 scripts/sim-worker-host.mjs 直接及传递依赖的纯 JS ESM 模块与 Worker 线程文件（零 npm 依赖）；
 *  - 仅复制卫戍协议三期所需数据目录（data/versions/act3autochess-v3_1 与 act3autochess-v3_1_1），
 *    排除浏览器前端、i18n、历史一/二期数据、美术清单、测试与文档（体积从 >120 MB 裁剪至 ~15.7 MB，zip 增量仅 ~2.5 MB）；
 *  - 随包保留上游 GPL-3.0 LICENSE 与 UPSTREAM.json 溯源清单。
 *
 * 用法：
 *   node scripts/sync-sim-engine.mjs [Stronghold-Protocol 路径] [--versions act3autochess-v3_1,act3autochess-v3_1_1]
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const OUT_DIR = path.join(ROOT, 'vendor', 'stronghold-sim');

const ENTRY_SEEDS = [
  'server/data.js',
  'server/workers/pool.js',
  'server/match/gamedata.js',
  'server/sim/simdata.js',
  'server/sim/spec.js',
  'server/match/waves.js',
  'server/sim/content/choices.js',
  'server/match/player/diy.js',
  'shared/plugins/rules.js',
  'shared/potential.js',
  'shared/constants.js',
];

/**
 * server/sim/content/index.js 与 kits/index.js 使用模板字符串动态 import（`./${n}.js`、`./ops/${file}`），
 * 静态正则无法追踪，因此把 server/sim/content 下所有 .js 文件一并作为种子纳入依赖闭包。
 */
function collectDirJs(spRoot, relDir) {
  const out = [];
  const absDir = path.join(spRoot, relDir);
  if (!fs.existsSync(absDir)) return out;
  const walk = (dir, prefix) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const rel = `${prefix}/${entry.name}`;
      const abs = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(abs, rel);
      else if (entry.isFile() && entry.name.endsWith('.js')) out.push(rel);
    }
  };
  walk(absDir, relDir.replace(/\\/g, '/'));
  return out;
}

const DEFAULT_VERSIONS = ['act3autochess-v3_1', 'act3autochess-v3_1_1'];
const SKIP_DATA_FILES = new Set(['assets.json', 'card-roster.json', 'emotes.json', 'local-fx.json']);

function parseArgs(argv) {
  let spArg = '';
  let versions = DEFAULT_VERSIONS;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--versions' && argv[i + 1]) {
      versions = argv[++i].split(',').map((s) => s.trim()).filter(Boolean);
    } else if (!argv[i].startsWith('-') && !spArg) {
      spArg = argv[i];
    }
  }
  return { spArg, versions };
}

function resolveSpRoot(arg) {
  const candidates = [
    arg,
    process.env.SP_ROOT,
    path.resolve(ROOT, '..', 'Stronghold-Protocol'),
    path.resolve(ROOT, '..', 'arknights', 'Stronghold-Protocol'),
  ].filter(Boolean);
  for (const dir of candidates) {
    if (fs.existsSync(path.join(dir, 'server', 'data.js'))) {
      return path.resolve(dir);
    }
  }
  throw new Error(`找不到 Stronghold-Protocol 目录，请传入路径或设置 SP_ROOT。已尝试：${candidates.join(' | ')}`);
}

function traceJsClosure(spRoot, seeds) {
  const visited = new Set();
  const queue = [...seeds];
  const externalImports = new Set();

  const resolveRel = (fromRel, spec) => {
    let target = path.posix.normalize(path.posix.join(path.posix.dirname(fromRel), spec));
    if (!fs.existsSync(path.join(spRoot, target)) && fs.existsSync(path.join(spRoot, `${target}.js`))) {
      target += '.js';
    }
    return target;
  };

  while (queue.length) {
    const rel = queue.shift();
    if (visited.has(rel)) continue;
    const full = path.join(spRoot, rel);
    if (!fs.existsSync(full)) {
      throw new Error(`依赖文件缺失：${rel}`);
    }
    visited.add(rel);
    const src = fs.readFileSync(full, 'utf8');

    const importRe = /(?:import|export)\s+(?:[^'"]*?\s+from\s+)?['"]([^'"]+)['"]|import\(\s*['"]([^'"]+)['"]\s*\)/g;
    let m;
    while ((m = importRe.exec(src))) {
      const spec = m[1] || m[2];
      if (spec.startsWith('.')) {
        const target = resolveRel(rel, spec);
        if (!visited.has(target)) queue.push(target);
      } else if (!spec.startsWith('node:')) {
        externalImports.add(spec);
      }
    }

    const workerUrlRe = /new\s+URL\(\s*['"]([^'"]+\.(?:m?js))['"]\s*,\s*import\.meta\.url\s*\)/g;
    while ((m = workerUrlRe.exec(src))) {
      const target = resolveRel(rel, m[1]);
      if (!visited.has(target)) queue.push(target);
    }
  }

  if (externalImports.size > 0) {
    throw new Error(`推演核心意外引用了第三方 npm 包：${[...externalImports].join(', ')}`);
  }
  return [...visited].sort();
}

function readGitMeta(spRoot) {
  const run = (args) => {
    try {
      return execFileSync('git', ['-C', spRoot, ...args], { encoding: 'utf8', windowsHide: true }).trim();
    } catch {
      return '';
    }
  };
  return {
    commit: run(['rev-parse', 'HEAD']),
    commitDate: run(['log', '-1', '--format=%cI']),
    subject: run(['log', '-1', '--format=%s']),
    origin: run(['remote', 'get-url', 'origin']),
  };
}

function copyFileEnsured(src, dst) {
  fs.mkdirSync(path.dirname(dst), { recursive: true });
  fs.copyFileSync(src, dst);
  return fs.statSync(src).size;
}

// 同步时保留本地上限计算修正和干员级叠层统计钩子。
function applyLivePatches(outDir) {
  const patchOnce = (rel, target, replacement) => {
    const file = path.join(outDir, rel);
    const src = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
    if (src.includes(replacement)) return;
    if (!src.includes(target)) {
      throw new Error(`[sync-sim] 无法应用 arknights-live 本地补丁，目标片段已变化：${rel}`);
    }
    fs.writeFileSync(file, src.replace(target, replacement), 'utf8');
  };

  // 若上游源码尚未将坚雷固定加成与基础上限分开保留，则补齐本地修正（供 regulation.js 结算）。
  const battleJs = path.join(outDir, 'server/sim/content/garrisons/battle.js');
  if (!fs.readFileSync(battleJs, 'utf8').includes('_capBase: baseCap, _capAdd: commandBonus')) {
    patchOnce(
      'server/sim/content/garrisons/battle.js',
      "  // a 规程 指令 may raise the per-battle cap (unit.commandLayerCapBonus, bandCommands.js)\n  const cap = S.num(bb.max_add_count_per_battle, 0) > 0\n    ? S.num(bb.max_add_count_per_battle) + S.num(unit.commandLayerCapBonus) : Infinity;",
      "  // Modified by arknights-live (2026): percentage boosts scale only the original cap.\n  const baseCap = S.num(bb.max_add_count_per_battle, 0);\n  const commandBonus = S.num(unit.commandLayerCapBonus);\n  const cap = baseCap > 0 ? baseCap + commandBonus : Infinity;",
    );
    patchOnce(
      'server/sim/content/garrisons/battle.js',
      "    unit, g, gid: g.garrisonId, key: g.effectKey, bb, bbStr: g.bbStr || {}, grantedBy,",
      "    unit, g, gid: g.garrisonId, key: g.effectKey, bb, bbStr: g.bbStr || {}, grantedBy,\n    _capBase: baseCap, _capAdd: commandBonus,",
    );
  }

  patchOnce(
    'server/sim/battle/economy.js',
    `    pp.layerGains[bondId] = (pp.layerGains[bondId] ?? 0) + add;\n    if (ps && ps.bonds[bondId])`,
    `    pp.layerGains[bondId] = (pp.layerGains[bondId] ?? 0) + add;\n` +
      `    // Modified by arknights-live (2026): read-only per-unit garrison layer telemetry hook (unitLayerGains)\n` +
      `    const attrSrc = opts.attrUnit ?? source;\n` +
      `    if (reason === 'garrison' && attrSrc && attrSrc.uid != null) {\n` +
      `      const uMap = (pp.unitLayerGains ||= {});\n` +
      `      const uRec = (uMap[attrSrc.uid] ||= {});\n` +
      `      uRec[bondId] = (uRec[bondId] ?? 0) + add;\n` +
      `    }\n` +
      `    if (ps && ps.bonds[bondId])`,
  );

  patchOnce(
    'server/sim/content/garrisons/battle.js',
    `    playerId: it.unit.ownerId, bonds, n, requireActive: true, source: it.unit, reason: 'garrison',`,
    `    playerId: it.unit.ownerId, bonds, n, requireActive: true, source: it.unit,\n` +
      `    // Modified by arknights-live (2026): pass garrison attribution unit for read-only telemetry\n` +
      `    attrUnit: it.grantedBy ? it.grantedBy.unit : it.unit,\n` +
      `    reason: 'garrison',`,
  );

  patchOnce(
    'server/sim/content/support/index.js',
    `export function gainLayers(battle, { playerId, bonds, n, requireActive = true, source = null, reason = 'content', cap = Infinity, capKey = null } = {}) {`,
    `// Modified by arknights-live (2026): forward optional attrUnit for read-only telemetry\n` +
      `export function gainLayers(battle, { playerId, bonds, n, requireActive = true, source = null, attrUnit = null, reason = 'content', cap = Infinity, capKey = null } = {}) {`,
  );

  patchOnce(
    'server/sim/content/support/index.js',
    `    const added = battle.addLayers(playerId, b, k, reason, { source });`,
    `    const added = battle.addLayers(playerId, b, k, reason, { source, attrUnit }); // Modified by arknights-live`,
  );

  // REQ-017: 保留只读 Boss 限伤探针钩子（零事件派发、零 RNG、零战斗数值影响）。
  patchOnce(
    'shared/constants.js',
    `export const BOSS_HIT_LIMIT = 300000;`,
    `export const BOSS_HIT_LIMIT = 300000;\n// Local read-only settlement extension (optional, per battle).\nexport const BOSS_PROBE_VERSION = 1;`,
  );

  patchOnce(
    'server/sim/attack/health.js',
    `import { mitigate } from './calculation.js';`,
    `import { mitigate } from './calculation.js';\n\n` +
      `// Optional per-battle observer. No event dispatch, RNG, lazy stat reads or writes to DamageInfo.\n` +
      `// Failures must never interrupt settlement or the caller's content hook.\n` +
      `export function observeBossHit(battle, ctx, estimate, ss, ts, final, lossInput) {\n` +
      `  if (!ctx.target.isBoss || (battle.kind !== 'boss' && battle.kind !== 'hidden')\n` +
      `      || Math.ceil(estimate) < BOSS_HIT_LIMIT * 0.9) return;\n` +
      `  try { battle.bossHitProbe.hit(ctx, estimate, ss, ts, final, lossInput); } catch { /* observer only */ }\n` +
      `}\n\n` +
      `export function observeBossFactor(battle, target, dmg, key, mul, amount, penetration) {\n` +
      `  if (!target?.isBoss || (battle.kind !== 'boss' && battle.kind !== 'hidden')) return;\n` +
      `  try { battle.bossHitProbe.factor(dmg, key, mul, amount, penetration); } catch { /* observer only */ }\n` +
      `}`,
  );

  patchOnce(
    'server/sim/attack/health.js',
    `  if (!noHitLimit && leaderHitCancelled(battle, target, lost)) return 0;`,
    `  if (battle.bossHitProbe && !noHitLimit) observeBossHit(battle, ctx, lost, null, target._s, lost, amount);\n` +
      `  if (!noHitLimit && leaderHitCancelled(battle, target, lost)) return 0;`,
  );

  patchOnce(
    'server/sim/attack/hit.js',
    `import { leaderHitCancelled, applyHpDecrease } from './health.js';`,
    `import { leaderHitCancelled, applyHpDecrease, observeBossHit } from './health.js';`,
  );

  patchOnce(
    'server/sim/attack/hit.js',
    `  if (estimate > 0 && leaderHitCancelled(battle, target, estimate)) return 0;`,
    `  if (battle.bossHitProbe) observeBossHit(battle, ctx, estimate, ss, ts, final);\n` +
      `  if (estimate > 0 && leaderHitCancelled(battle, target, estimate)) return 0;`,
  );

  patchOnce(
    'server/sim/content/bonds/core.js',
    `import * as S from '../support/index.js';`,
    `import { observeBossFactor } from '../../attack/health.js';\nimport * as S from '../support/index.js';`,
  );

  patchOnce(
    'server/sim/content/bonds/core.js',
    `    if (base > 0 && target > 0) c.dmg.mul *= target / base;`,
    `    if (base > 0 && target > 0) {\n` +
      `      c.dmg.mul *= target / base;\n` +
      `      if (battle.bossHitProbe) observeBossFactor(battle, t, c.dmg, 'bond:kjerag:cold', target / base, 1);\n` +
      `    }`,
  );

  patchOnce(
    'server/sim/content/bonds/regulation.js',
    `import * as S from '../support/index.js';`,
    `import { observeBossFactor } from '../../attack/health.js';\nimport * as S from '../support/index.js';`,
  );

  patchOnce(
    'server/sim/content/bonds/regulation.js',
    `        c.dmg.mul *= frozenScale;\n        battle.removeStatus(t, 'freeze');`,
    `        c.dmg.mul *= frozenScale;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, t, c.dmg, 'bond:kjerag:giant', frozenScale, 1);\n` +
      `        battle.removeStatus(t, 'freeze');`,
  );

  patchOnce(
    'server/sim/content/garrisons/battle.js',
    `import * as S from '../support/index.js';`,
    `import { observeBossFactor } from '../../attack/health.js';\nimport * as S from '../support/index.js';`,
  );

  patchOnce(
    'server/sim/content/garrisons/battle.js',
    `          if (Array.isArray(tags) && tags.includes(it.bbStr.check_tag)) dmg.amount *= S.num(it.bb.atk, 1);`,
    `          if (Array.isArray(tags) && tags.includes(it.bbStr.check_tag)) {\n` +
      `            const scale = S.num(it.bb.atk, 1);\n` +
      `            dmg.amount *= scale;\n` +
      `            if (battle.bossHitProbe) observeBossFactor(battle, target, dmg, \`garrison:\${it.gid}\`, 1, scale);\n` +
      `          }`,
  );

  patchOnce(
    'server/sim/content/garrisons/battle.js',
    `          if (hit) dmg.mul = S.num(dmg.mul, 1) * (1 + S.num(it.bb.damage_scale_per_stack, 0) * it.k);`,
    `          if (hit) {\n` +
      `            const scale = 1 + S.num(it.bb.damage_scale_per_stack, 0) * it.k;\n` +
      `            dmg.mul = S.num(dmg.mul, 1) * scale;\n` +
      `            if (battle.bossHitProbe) observeBossFactor(battle, target, dmg, \`garrison:\${it.gid}\`, scale, 1);\n` +
      `          }`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `import {\n  num, itemRecord, itemKeyOf, itemEffectKey, itemIdsWithEffect,`,
    `import { observeBossFactor } from '../../attack/health.js';\nimport {\n  num, itemRecord, itemKeyOf, itemEffectKey, itemIdsWithEffect,`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `    if (defP) c.dmg.defIgnorePct = Math.min(1, (c.dmg.defIgnorePct || 0) + defP);\n    if (resP) c.dmg.resIgnorePct = Math.min(1, (c.dmg.resIgnorePct || 0) + resP);`,
    `    const beforeDef = battle.bossHitProbe && (c.dmg.defIgnorePct || 0);\n` +
      `    const beforeRes = battle.bossHitProbe && (c.dmg.resIgnorePct || 0);\n` +
      `    if (defP) c.dmg.defIgnorePct = Math.min(1, (c.dmg.defIgnorePct || 0) + defP);\n` +
      `    if (resP) c.dmg.resIgnorePct = Math.min(1, (c.dmg.resIgnorePct || 0) + resP);\n` +
      `    if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, 1, 1, {\n` +
      `      defIgnorePct: (c.dmg.defIgnorePct || 0) - beforeDef, resIgnorePct: (c.dmg.resIgnorePct || 0) - beforeRes,\n` +
      `    });`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `      if (c.target.s && c.target.s.flags.burstLock) c.dmg.mul *= sc;`,
    `      if (c.target.s && c.target.s.flags.burstLock) {\n` +
      `        c.dmg.mul *= sc;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, sc, 1);\n` +
      `      }`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `      if (hardControl(c.target)) c.dmg.mul *= sc;`,
    `      if (hardControl(c.target)) {\n` +
      `        c.dmg.mul *= sc;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, sc, 1);\n` +
      `      }`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `      if (chance(battle, pr)) c.dmg.amount *= sc;`,
    `      if (chance(battle, pr)) {\n` +
      `        c.dmg.amount *= sc;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, 1, sc);\n` +
      `      }`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `      if (strict) {\n` +
      `        // The scope negates CheckDistance, which includes equality after single-precision rounding.\n` +
      `        const dx = f(f(c.target.x) - f(u.x)), dy = f(f(c.target.y) - f(u.y));\n` +
      `        if (f(f(dx * dx) + f(dy * dy)) > radiusSq) c.dmg.mul *= sc;\n` +
      `      } else if (hypot(c.target.x - u.x, c.target.y - u.y) >= r - 1e-6) c.dmg.mul *= sc;`,
    `      const hitScope = strict\n` +
      `        ? (() => {\n` +
      `            // The scope negates CheckDistance, which includes equality after single-precision rounding.\n` +
      `            const dx = f(f(c.target.x) - f(u.x)), dy = f(f(c.target.y) - f(u.y));\n` +
      `            return f(f(dx * dx) + f(dy * dy)) > radiusSq;\n` +
      `          })()\n` +
      `        : hypot(c.target.x - u.x, c.target.y - u.y) >= r - 1e-6;\n` +
      `      if (hitScope) {\n` +
      `        c.dmg.mul *= sc;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, sc, 1);\n` +
      `      }`,
  );

  patchOnce(
    'server/sim/content/items/battle.js',
    `      if (m !== 1) c.dmg.mul *= m;`,
    `      if (m !== 1) {\n` +
      `        c.dmg.mul *= m;\n` +
      `        if (battle.bossHitProbe) observeBossFactor(battle, c.target, c.dmg, S.tag, m, 1);\n` +
      `      }`,
  );
}

function main() {
  const { spArg, versions } = parseArgs(process.argv.slice(2));
  const spRoot = resolveSpRoot(spArg);
  const seeds = [...new Set([...ENTRY_SEEDS, ...collectDirJs(spRoot, 'server/sim/content')])];
  const jsFiles = traceJsClosure(spRoot, seeds);

  fs.rmSync(OUT_DIR, { recursive: true, force: true });
  fs.mkdirSync(OUT_DIR, { recursive: true });

  let jsBytes = 0;
  for (const rel of jsFiles) {
    jsBytes += copyFileEnsured(path.join(spRoot, rel), path.join(OUT_DIR, rel));
  }
  applyLivePatches(OUT_DIR);

  let dataFiles = 0;
  let dataBytes = 0;
  for (const slug of versions) {
    const srcVerDir = path.join(spRoot, 'data', 'versions', slug);
    if (!fs.existsSync(srcVerDir)) {
      throw new Error(`找不到版本数据目录：${srcVerDir}`);
    }
    const dstVerDir = path.join(OUT_DIR, 'data', 'versions', slug);
    for (const entry of fs.readdirSync(srcVerDir, { withFileTypes: true })) {
      if (!entry.isFile() || !entry.name.endsWith('.json')) continue;
      if (SKIP_DATA_FILES.has(entry.name.toLowerCase())) continue;
      dataBytes += copyFileEnsured(path.join(srcVerDir, entry.name), path.join(dstVerDir, entry.name));
      dataFiles++;
    }
  }

  const spPkg = JSON.parse(fs.readFileSync(path.join(spRoot, 'package.json'), 'utf8'));
  const minimalPkg = {
    name: 'stronghold-protocol-sim-core',
    version: spPkg.version || '0.0.0',
    private: true,
    type: 'module',
    license: spPkg.license || 'GPL-3.0-or-later',
    description: 'Trimmed headless simulation engine subset extracted from Stronghold-Protocol for arknights-live',
    homepage: spPkg.homepage || 'https://github.com/sganggs/Stronghold-Protocol',
  };
  fs.writeFileSync(path.join(OUT_DIR, 'package.json'), `${JSON.stringify(minimalPkg, null, 2)}\n`, 'utf8');

  const licenseSrc = path.join(spRoot, 'LICENSE');
  if (fs.existsSync(licenseSrc)) {
    fs.copyFileSync(licenseSrc, path.join(OUT_DIR, 'LICENSE'));
  }

  const gitMeta = readGitMeta(spRoot);
  const upstream = {
    sourceRepo: gitMeta.origin || 'https://github.com/sganggs/Stronghold-Protocol',
    license: minimalPkg.license,
    version: minimalPkg.version,
    commit: gitMeta.commit,
    commitDate: gitMeta.commitDate,
    commitSubject: gitMeta.subject,
    syncedAt: new Date().toISOString(),
    versions,
    localPatches: [
      {
        summary: 'Read-only per-unit garrison layer telemetry hooks (unitLayerGains); no combat/RNG behavior changes',
        files: [
          'server/sim/battle/economy.js',
          'server/sim/content/garrisons/battle.js',
          'server/sim/content/support/index.js',
        ],
      },
      {
        summary: 'Apply percentage boosts to the base layer cap before adding the command bonus',
        files: ['server/sim/content/garrisons/battle.js'],
      },
      {
        summary: 'Read-only Boss hit-limit probe hooks (bossHitProbe / BOSS_PROBE_VERSION); no combat/RNG behavior changes',
        files: [
          'shared/constants.js',
          'server/sim/attack/health.js',
          'server/sim/attack/hit.js',
          'server/sim/content/bonds/core.js',
          'server/sim/content/bonds/regulation.js',
          'server/sim/content/garrisons/battle.js',
          'server/sim/content/items/battle.js',
        ],
      },
    ],
    stats: {
      jsFiles: jsFiles.length,
      jsBytes,
      dataFiles,
      dataBytes,
      totalBytes: jsBytes + dataBytes,
    },
  };
  fs.writeFileSync(path.join(OUT_DIR, 'UPSTREAM.json'), `${JSON.stringify(upstream, null, 2)}\n`, 'utf8');

  console.log(
    `Synced minimal Stronghold-Protocol sim core -> ${OUT_DIR}\n` +
      `  JS:   ${jsFiles.length} files (${(jsBytes / 1048576).toFixed(2)} MB)\n` +
      `  Data: ${dataFiles} files across [${versions.join(', ')}] (${(dataBytes / 1048576).toFixed(2)} MB)\n` +
      `  Total: ${((jsBytes + dataBytes) / 1048576).toFixed(2)} MB (commit ${gitMeta.commit.slice(0, 8)})`,
  );
}

main();
