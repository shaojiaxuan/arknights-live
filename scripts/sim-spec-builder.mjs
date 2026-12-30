/**
 * 共享战斗推演配置构建器（供 scripts/sim-worker-host.mjs 与 scripts/diagnose-sim.mjs 共用）。
 * 确保离线诊断工具与采集器实时面板使用 100% 同一套 SimSnapshot -> BattleSpec 映射逻辑。
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const DUCK_ENEMY_IDS = new Set([
  'enemy_2001_duckmi_2', 'enemy_2002_bearmi_2', 'enemy_2034_sythef_2', 'enemy_2085_skzjxd_2',
]);

// 自选干员未装模组时也可能携带自己的基础证章。未知装备仍交给模拟器校验。
export function buildDiyPick(raw, charId, skillIndex, currentEquip) {
  const diy = { charId, skillIndex };
  const unit = own(raw.backups?.units, charId);
  if (currentEquip && own(unit?.moduleNames, currentEquip)?.typeName !== 'ORIGINAL') {
    diy.uniEquipId = currentEquip;
  }
  return diy;
}

export const DIR_NAMES = ['UP', 'RIGHT', 'DOWN', 'LEFT'];
export const MIN_ACTION_INTERVAL_RATIO = 0.05;

export const own = (obj, k) => (obj && typeof obj === 'object' && typeof k === 'string' && Object.hasOwn(obj, k) ? obj[k] : null);

/**
 * 2026-12-23 V3_1_1 热更新增的 12 条敌方词缀（aceffect_enemy_40..51）。
 * 作为运行时增量词缀表叠加在 vendor/stronghold-sim 的 raw.effects 之上，避免手改 vendor 目录；
 * 待上游 Stronghold-Protocol 更新数据表后自动无缝兼容（raw.effects 存在时优先读 raw.effects）。
 */
export const EXTRA_ENEMY_EFFECTS = Object.freeze({
  aceffect_enemy_40: { name: '攻坚装备LXI', buffs: [{ key: 'enemy_attribute_mul', bb: { max_hp: 1.25 }, excludeKind: 'supply' }] },
  aceffect_enemy_41: { name: '攻坚装备LXII', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.05 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.2 }, excludeKind: 'supply' }] },
  aceffect_enemy_42: { name: '攻坚装备LXIII', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.05 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.3 }, excludeKind: 'supply' }] },
  aceffect_enemy_43: { name: '攻坚装备LXIV', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.1 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.2 }, excludeKind: 'supply' }] },
  aceffect_enemy_44: { name: '攻坚装备LXV', buffs: [{ key: 'enemy_attribute_mul', bb: { max_hp: 1.2 }, excludeKind: 'supply' }] },
  aceffect_enemy_45: { name: '攻坚装备LXVI', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.1 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.1 }, excludeKind: 'supply' }] },
  aceffect_enemy_46: { name: '攻坚装备LXVII', buffs: [{ key: 'enemy_attribute_mul', bb: { max_hp: 1.07 }, excludeKind: 'supply' }] },
  aceffect_enemy_47: { name: '攻坚装备LXVIII', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.1 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.2 }, excludeKind: 'supply' }, { key: 'enemy_attribute_add', bb: { attack_speed: 5 }, excludeKind: 'common' }] },
  aceffect_enemy_48: { name: '攻坚装备LXIX', buffs: [{ key: 'enemy_attribute_mul', bb: { max_hp: 1.05 }, excludeKind: 'supply' }, { key: 'env_gbuff_new', bb: { move_speed: 0.15 }, bbStr: { key: 'enemy_move_speed_mul' }, excludeKind: 'common' }, { key: 'enemy_attribute_add', bb: { attack_speed: 5 }, excludeKind: 'common' }] },
  aceffect_enemy_49: { name: '攻坚装备LXX', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.05 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.15 }, excludeKind: 'supply' }] },
  aceffect_enemy_50: { name: '攻坚装备LXXI', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.05 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.1 }, excludeKind: 'supply' }] },
  aceffect_enemy_51: { name: '攻坚装备LXXII', buffs: [{ key: 'enemy_attribute_mul', bb: { atk: 1.1 }, excludeKind: 'common' }, { key: 'enemy_attribute_mul', bb: { max_hp: 1.15 }, excludeKind: 'supply' }] },
});

/** 2026-12-23 热更后 V3_1_1 联机终极（mode_multi_abyss）R1–R15 每回合新增词缀实测序列（用于未来回合预告）。 */
export const V3_1_1_MULTI_ABYSS_20261223_SCHEDULE = Object.freeze([
  'aceffect_enemy_47',
  'aceffect_enemy_7',
  'aceffect_enemy_48',
  'aceffect_enemy_7',
  'aceffect_enemy_40',
  'aceffect_enemy_7',
  'aceffect_enemy_41',
  'aceffect_enemy_49',
  'aceffect_enemy_44',
  'aceffect_enemy_42',
  'aceffect_enemy_47',
  'aceffect_enemy_16',
  'aceffect_enemy_50',
  'aceffect_enemy_51',
  'aceffect_enemy_44',
]);

// V3_1_1 单人 16–19 各自的 R1–R15 实测新增词缀。R3 无新增，保留前两轮的叠层。
// 15 和 20 已有独立实测表，低等级没有对应录包，均保留原表。
const soloSchedule = (ids) => ids.map(id => id == null ? null : `aceffect_enemy_${id}`);
const V3_1_1_SOLO_SCHEDULES = {
  mode_single_16: soloSchedule([23, 7, null, 7, 2, 19, 2, 11, 11, 19, 7, 11, 27, 18, 2]),
  mode_single_17: soloSchedule([33, 7, null, 7, '2_5', 19, '2_3', 30, 11, 39, 7, 11, 27, 35, 2]),
  mode_single_18: soloSchedule([36, 7, null, 7, '2_3', 19, 11, 28, 16, 21, 7, 11, 21, 35, 2]),
  mode_single_19: soloSchedule([7, 7, null, 7, '2_5', 19, 2, 30, 16, 7, 7, '2_3', 21, 21, 2]),
};

const cleanScaleNum = (n) => Math.round(n * 1e6) / 1e6;

function normalizeExcludeKey(buff) {
  const str = buff?.bbStr?.enemy_exclude;
  if (typeof str !== 'string' || !str) return '';
  return str.split('|').filter(Boolean).sort().join('|');
}

/**
 * 根据实机 s2c:302 敌方词缀列表（[{ id, count }]）计算完整的敌方属性缩放（与 GameData.enemyScale 结构一致）。
 * 自动叠加 raw.effects 与 EXTRA_ENEMY_EFFECTS，同时识别 supplyHpMul（21 项补给线排除名单）与 attack_speed 加成。
 */
export function computeScaleFromEnemyEffects(enemyEffects, rawEffects, fallbackExcludeEffect = 'aceffect_enemy_3') {
  if (!Array.isArray(enemyEffects) || !enemyEffects.length) return null;
  const commonExcl = normalizeExcludeKey(own(rawEffects, 'aceffect_enemy_3')?.buffs?.[0]);
  const supplyExcl = normalizeExcludeKey(own(rawEffects, 'aceffect_enemy_2')?.buffs?.[0]);

  let hpMul = 1;
  let atkMul = 1;
  let speedMul = 1;
  let aspdAdd = 0;
  let supplyHpMul = 1;
  let matched = 0;
  const unknownIds = [];

  for (const entry of enemyEffects) {
    const id = entry?.id;
    const count = Math.max(1, Math.floor(Number(entry?.count) || 1));
    if (!id) continue;
    const eff = own(rawEffects, id) || own(EXTRA_ENEMY_EFFECTS, id);
    if (!eff?.buffs?.length) {
      unknownIds.push(id);
      continue;
    }
    for (let k = 0; k < count; k++) {
      for (const b of eff.buffs) {
        if (b?.key === 'env_gbuff_new' && b.bbStr?.key === 'enemy_move_speed_mul' && typeof b.bb?.move_speed === 'number') {
          speedMul *= 1 + b.bb.move_speed;
          matched++;
        } else if (b?.key === 'enemy_attribute_add' && typeof b.bb?.attack_speed === 'number') {
          aspdAdd += b.bb.attack_speed;
          matched++;
        } else if (b?.key === 'enemy_attribute_mul') {
          if (typeof b.bb?.max_hp === 'number') {
            hpMul *= b.bb.max_hp;
            const isSupply = b.excludeKind === 'supply'
              || (supplyExcl && supplyExcl !== commonExcl && normalizeExcludeKey(b) === supplyExcl);
            if (isSupply) supplyHpMul *= b.bb.max_hp;
            matched++;
          }
          if (typeof b.bb?.atk === 'number') {
            atkMul *= b.bb.atk;
            matched++;
          }
          if (typeof b.bb?.move_speed === 'number') {
            speedMul *= b.bb.move_speed;
            matched++;
          }
        }
      }
    }
  }
  if (!matched) return null;

  const excludeEffect = own(rawEffects, 'aceffect_enemy_3') ? 'aceffect_enemy_3' : fallbackExcludeEffect;
  return {
    hpMul: Math.max(0.01, cleanScaleNum(hpMul)),
    atkMul: Math.max(0, cleanScaleNum(atkMul)),
    speedMul: Math.max(0.01, cleanScaleNum(speedMul)),
    ...(supplyHpMul > 0 && Math.abs(supplyHpMul - 1) > 1e-6 ? { supplyHpMul: cleanScaleNum(supplyHpMul) } : {}),
    ...(aspdAdd !== 0 ? { aspdAdd: cleanScaleNum(aspdAdd) } : {}),
    ...(excludeEffect ? { roundEnemyExcludeEffect: excludeEffect } : {}),
    unknownIds,
  };
}

function scheduleToEffectCounts(schedule, round) {
  const counts = new Map();
  const limit = Math.min(schedule.length, Math.max(0, Math.floor(round)));
  for (let i = 0; i < limit; i++) {
    const id = schedule[i];
    if (id) counts.set(id, (counts.get(id) || 0) + 1);
  }
  return [...counts.entries()].map(([id, count]) => ({ id, count }));
}

function scaleDiffers(a, b) {
  if (!a || !b) return true;
  const hpRel = Math.abs((a.hpMul ?? 1) - (b.hpMul ?? 1)) / Math.max(0.01, b.hpMul ?? 1);
  const atkRel = Math.abs((a.atkMul ?? 1) - (b.atkMul ?? 1)) / Math.max(0.01, b.atkMul ?? 1);
  const spdRel = Math.abs((a.speedMul ?? 1) - (b.speedMul ?? 1)) / Math.max(0.01, b.speedMul ?? 1);
  const aspdDiff = Math.abs((a.aspdAdd ?? 0) - (b.aspdAdd ?? 0));
  return hpRel > 0.01 || atkRel > 0.01 || spdRel > 0.01 || aspdDiff > 0.1;
}

/**
 * 解析当前推演快照应使用的敌方属性倍率：
 * 1) 当前回合优先采用服务器 s2c:302 实时下发的敌方词缀（天然适配热更与历史回放）；
 * 2) 预告或缺包时，单人 16–19 按各自实测曲线，联机终极按热更词缀识别新曲线；
 *    观测值偏离已知曲线时，从实机倍率按对应曲线的回合增幅外推。
 */
export function resolveEnemyScaleForSnapshot(snapshot, gd, rawEffects, modeId, spVersion) {
  const schedule = spVersion === 'act3autochess@V3_1_1' && own(V3_1_1_SOLO_SCHEDULES, modeId);
  const soloScale = (round) => {
    if (!schedule || !(round >= 1 && round <= schedule.length)) return null;
    const result = computeScaleFromEnemyEffects(scheduleToEffectCounts(schedule, round), rawEffects);
    if (!result || result.unknownIds.length) return null;
    const { unknownIds, ...scale } = result;
    return scale;
  };
  const measured = soloScale(snapshot.round);
  const baseScale = measured ?? gd.enemyScale(snapshot.round);
  if (!snapshot.isFutureWave && snapshot.enemyEffects?.length) {
    const live = computeScaleFromEnemyEffects(snapshot.enemyEffects, rawEffects, baseScale.roundEnemyExcludeEffect);
    if (live) {
      const { unknownIds, ...scale } = live;
      return { scale, source: 'live-302', unknownIds };
    }
  }
  if (snapshot.isFutureWave && snapshot.currentEnemyEffects?.length) {
    const hasNewPatchEffect = snapshot.currentEnemyEffects.some((e) => own(EXTRA_ENEMY_EFFECTS, e.id));
    if (
      hasNewPatchEffect
      && spVersion === 'act3autochess@V3_1_1'
      && modeId === 'mode_multi_abyss'
      && snapshot.round >= 1
      && snapshot.round <= V3_1_1_MULTI_ABYSS_20261223_SCHEDULE.length
    ) {
      const schedScale = computeScaleFromEnemyEffects(
        scheduleToEffectCounts(V3_1_1_MULTI_ABYSS_20261223_SCHEDULE, snapshot.round),
        rawEffects,
        baseScale.roundEnemyExcludeEffect,
      );
      if (schedScale) {
        const { unknownIds, ...scale } = schedScale;
        return { scale, source: 'future-schedule-20261223', unknownIds };
      }
    }
    const curBase = soloScale(snapshot.currentRound) ?? gd.enemyScale(snapshot.currentRound);
    const curLive = computeScaleFromEnemyEffects(snapshot.currentEnemyEffects, rawEffects, curBase.roundEnemyExcludeEffect);
    if (curLive && scaleDiffers(curLive, curBase)) {
      const hpStep = (baseScale.hpMul ?? 1) / Math.max(0.01, curBase.hpMul ?? 1);
      const atkStep = (baseScale.atkMul ?? 1) / Math.max(0.01, curBase.atkMul ?? 1);
      const spdStep = (baseScale.speedMul ?? 1) / Math.max(0.01, curBase.speedMul ?? 1);
      const supStep = (baseScale.supplyHpMul ?? 1) / Math.max(0.01, curBase.supplyHpMul ?? 1);
      const nextSup = cleanScaleNum((curLive.supplyHpMul ?? 1) * supStep);
      const nextAspd = cleanScaleNum((curLive.aspdAdd ?? 0) + ((baseScale.aspdAdd ?? 0) - (curBase.aspdAdd ?? 0)));
      return {
        scale: {
          hpMul: Math.max(0.01, cleanScaleNum(curLive.hpMul * hpStep)),
          atkMul: Math.max(0, cleanScaleNum(curLive.atkMul * atkStep)),
          speedMul: Math.max(0.01, cleanScaleNum(curLive.speedMul * spdStep)),
          ...(nextSup > 0 && Math.abs(nextSup - 1) > 1e-6 ? { supplyHpMul: nextSup } : {}),
          ...(nextAspd !== 0 ? { aspdAdd: nextAspd } : {}),
          ...(curLive.roundEnemyExcludeEffect ? { roundEnemyExcludeEffect: curLive.roundEnemyExcludeEffect } : {}),
        },
        source: 'future-extrapolated',
        unknownIds: curLive.unknownIds,
      };
    }
  }
  return { scale: baseScale, source: measured ? 'solo-schedule' : 'static', unknownIds: [] };
}

// 悬赏、首领护卫等由上游刷怪函数内部重新读取 gd.enemyScale。只覆盖这次推演的回合，
// 避免同一波内出现两套倍率，也不修改同模式下其他对局共用的 GameData。
export function gameDataForSnapshot(snapshot, base, rawEffects, modeId, spVersion) {
  const resolved = resolveEnemyScaleForSnapshot(snapshot, base, rawEffects, modeId, spVersion);
  const gd = Object.create(base);
  gd.enemyScale = (round) => round === snapshot.round ? resolved.scale : base.enemyScale(round);
  return { ...resolved, gd };
}

export function versionToSpId(ver) {
  if (ver === 'V3_1') return 'act3autochess@V3_1';
  if (ver === 'V3_1_1') return 'act3autochess@V3_1_1';
  return 'act3autochess@V3_1_1';
}

/**
 * 解析 Stronghold-Protocol / vendor 引擎根目录（对齐客户端优先级）：
 *   显式参数 > SP_ROOT 环境变量 > vendor/stronghold-sim > ../Stronghold-Protocol > ../arknights/Stronghold-Protocol
 */
export function resolveSpRoot(explicitSpRoot = '') {
  if (explicitSpRoot) return path.resolve(explicitSpRoot);
  if (process.env.SP_ROOT) return path.resolve(process.env.SP_ROOT);
  const here = path.dirname(fileURLToPath(import.meta.url));
  const cands = [
    path.resolve(here, '..', 'vendor', 'stronghold-sim'),
    path.resolve(here, '..', '..', 'Stronghold-Protocol'),
    path.resolve(here, '..', '..', 'arknights', 'Stronghold-Protocol'),
  ];
  return cands.find((d) => fs.existsSync(path.join(d, 'server', 'data.js'))) || cands[0];
}

export async function loadSimModules(spRoot) {
  const spUrl = (rel) => pathToFileURL(path.join(spRoot, rel)).href;
  const [
    dataMod,
    poolMod,
    gdMod,
    simdataMod,
    specMod,
    wavesMod,
    assaultMod,
    rngMod,
    choicesMod,
    diyMod,
    rulesMod,
    potentialMod,
    constantsMod,
    simConstantsMod,
    dirMod,
    targetingMod,
    supportMod,
    bondsMetaMod,
    unitMod,
    calculationMod,
  ] = await Promise.all([
    import(spUrl('server/data.js')),
    import(spUrl('server/workers/pool.js')),
    import(spUrl('server/match/gamedata.js')),
    import(spUrl('server/sim/simdata.js')),
    import(spUrl('server/sim/spec.js')),
    import(spUrl('server/match/waves.js')),
    import(spUrl('server/match/finalAssault.js')),
    import(spUrl('server/sim/rng.js')),
    import(spUrl('server/sim/content/choices.js')),
    import(spUrl('server/match/player/diy.js')),
    import(spUrl('shared/plugins/rules.js')),
    import(spUrl('shared/potential.js')),
    import(spUrl('shared/constants.js')),
    import(spUrl('server/sim/constants.js')),
    import(spUrl('server/sim/dir.js')),
    import(spUrl('server/sim/targeting.js')),
    import(spUrl('server/sim/content/support/index.js')),
    import(spUrl('server/match/bondsMeta.js')),
    import(spUrl('server/sim/units.js')),
    import(spUrl('server/sim/attack/calculation.js')),
  ]);
  return {
    BOSS_HIT_LIMIT: constantsMod.BOSS_HIT_LIMIT,
    BOSS_PROBE_VERSION: constantsMod.BOSS_PROBE_VERSION,
    Unit: unitMod.Unit,
    calculateBaseDamage: calculationMod.calculateBaseDamage,
    estimateTargetDamage: calculationMod.estimateTargetDamage,
    mitigate: calculationMod.mitigate,
    getVersionData: dataMod.getVersionData,
    resetData: dataMod.resetData,
    resetVersionData: dataMod.resetVersionData,
    setData: dataMod.setData,
    SimulationPool: poolMod.SimulationPool,
    GameData: gdMod.GameData,
    DataSource: simdataMod.DataSource,
    buildBattleSpec: specMod.buildBattleSpec,
    createBattleFromSpec: specMod.createBattleFromSpec,
    buildBossWave: wavesMod.buildBossWave,
    bossFieldSpawns: wavesMod.bossFieldSpawns,
    SharedBossPool: assaultMod.SharedBossPool,
    bossLayerGainsEnabled: assaultMod.bossLayerGainsEnabled,
    bossPoolHp: assaultMod.bossPoolHp,
    createRng: rngMod.createRng,
    roundMods: wavesMod.roundMods,
    withBounties: wavesMod.withBounties,
    classOf: wavesMod.classOf,
    bountyOf: choicesMod.bountyOf,
    mapAliases: choicesMod.mapAliases,
    hasBattlePart: choicesMod.hasBattlePart,
    gateOf: choicesMod.gateOf,
    benchGate: choicesMod.benchGate,
    diyGameData: diyMod.diyGameData,
    grantedBondsByMorph: rulesMod.grantedBondsByMorph,
    CULTIVATE_EFFECTS: potentialMod.CULTIVATE_EFFECTS,
    GEO: constantsMod.GEO,
    BOND_LAYER_CAP: constantsMod.BOND_LAYER_CAP,
    COLS: simConstantsMod.COLS,
    frontOf: dirMod.frontOf,
    absoluteRangeKeys: targetingMod.absoluteRangeKeys,
    unitBonds: supportMod.unitBonds,
    isMember: supportMod.isMember,
    tierOf: supportMod.tierOf,
    rowMates: supportMod.rowMates,
    setGameData: supportMod.setGameData,
    computeBonds: bondsMetaMod.computeBonds,
    tierFor: bondsMetaMod.tierFor,
  };
}

export function createSpecBuilder(mods) {
  const {
    GameData,
    buildBattleSpec,
    roundMods,
    withBounties,
    classOf,
    bountyOf,
    mapAliases,
    hasBattlePart,
    gateOf,
    benchGate,
    diyGameData,
    grantedBondsByMorph,
    CULTIVATE_EFFECTS,
    GEO,
    computeBonds,
    tierFor,
  } = mods;

  function getGameData(ctx, modeId) {
    const effectiveMode = own(ctx.raw.config?.modes, modeId) ? modeId : 'mode_multi_abyss';
    let gd = ctx.gds.get(effectiveMode);
    if (!gd) {
      gd = new GameData(ctx.raw, effectiveMode);
      ctx.gds.set(effectiveMode, gd);
    }
    return { gd, modeId: effectiveMode, modeFallback: effectiveMode !== modeId };
  }

  function resolveCommandFields(raw, bandId, commandEffectId) {
    const allSkills = Object.values(raw.bands || {}).flatMap((b) => b.skills || []);
    const band = own(raw.bands, bandId);
    let skill = commandEffectId ? allSkills.find((s) => s.effectId === commandEffectId) || null : null;
    if (!skill && band?.skills?.length) skill = band.skills[0];
    const overrides = {};
    const apply = (buffs) => {
      for (const b of buffs || []) {
        if (b?.key === 'auto_chess_effect_replace') Object.assign(overrides, { ...(b.bb || {}), ...(b.bbStr || {}) });
      }
    };
    apply(band?.buffs);
    apply(skill?.buffs);
    return {
      bandId: band ? bandId : null,
      ...(skill ? { commandEffectId: skill.effectId } : {}),
      ...(Object.keys(overrides).length ? { bondEffectOverrides: overrides } : {}),
    };
  }

  function pieceBonds(raw, rec, items) {
    const bonds = Array.isArray(rec?.bonds) ? rec.bonds.slice() : [];
    for (const id of grantedBondsByMorph(items, (itemId) => own(raw.items, itemId))) {
      if (!bonds.includes(id)) bonds.push(id);
    }
    return bonds;
  }

  /**
   * 站位求解：候选摆法换了上场干员时，按候选实际上场的干员重算盟约人数与是否激活（复刻版 computeBonds 的规则），
   * 再加上「服务器实际人数 − 按当前站位重算的人数」这一差值，保留重算不到的加成（指令、特殊效果等）。层数沿用实时值。
   */
  function recomputeBondRows(snapshot, gd, raw) {
    const base = snapshot.placementBase;
    if (!base || typeof computeBonds !== 'function') return snapshot.bonds || [];
    const piece = (u) => ({
      kind: 'chess',
      id: u.chessId,
      items: (u.items || []).filter((id) => own(raw.items, id)?.itemType === 'EQUIP').map((id) => ({ id })),
    });
    const layers = {};
    for (const row of snapshot.bonds || []) if (row?.id) layers[row.id] = Number(row.layers) || 0;
    const stateOf = (board, bench) => {
      try {
        return computeBonds(gd, {
          board: new Map(board.map((u, i) => [String(i), piece(u)])),
          hand: bench.map(piece),
          layers,
          bondCountBonus: {},
        });
      } catch {
        return null;
      }
    };
    const before = stateOf(base.board || [], base.bench || []);
    const after = stateOf(snapshot.board || [], snapshot.bench || []);
    if (!before || !after) return snapshot.bonds || [];
    const liveRows = new Map((snapshot.bonds || []).filter((r) => r?.id).map((r) => [r.id, r]));
    const ids = new Set([...liveRows.keys(), ...Object.keys(after)]);
    const rows = [];
    for (const id of ids) {
      const live = liveRows.get(id);
      const delta = live ? (Number(live.count) || 0) - (before[id]?.count ?? 0) : 0;
      const count = Math.max(0, (after[id]?.count ?? 0) + delta);
      const bond = gd.bond?.(id);
      if (!bond) { if (live) rows.push(live); continue; }
      if (!count && !(layers[id] > 0)) continue;
      rows.push({ id, count, active: tierFor(bond, count) >= 1, layers: layers[id] ?? 0 });
    }
    return rows;
  }

  function buildUnitLoadoutFields(u, raw, ds, hasLoadouts) {
    const rec = own(raw.chess, u.chessId);
    if (!rec) return null;
    const ld = u.loadout || null;
    const out = {};

    if (rec.isDiy || ld?.charType === 3) {
      const charId = ld?.charId || u.charId;
      if (!charId) return null;
      const diy = buildDiyPick(raw, charId, Number.isInteger(ld?.skillIndex) ? ld.skillIndex : 2, ld?.currentEquip);
      out.diy = diy;
      const def = ds.getChess(u.chessId, { diy });
      if (!def) return null;
      if (!def.raw?.diyProto) {
        if (ld) {
          if (Number.isInteger(ld.potentialRank)) out.potential = Math.max(1, Math.min(6, ld.potentialRank + 1));
          const ci = CULTIVATE_EFFECTS.indexOf(ld.cultivateEffectId);
          if (ci >= 0) out.cultivate = ci;
        } else if (!hasLoadouts) {
          out.potential = 6;
          out.cultivate = 3;
        }
      }
      return { fields: out, def };
    }

    if (ld?.charType === 1) {
      out.standIn = true;
      const def = ds.getChess(u.chessId, { standIn: true });
      return def ? { fields: out, def } : null;
    }

    if (ld) {
      if (Number.isInteger(ld.skillIndex) && rec.skills?.some((sk) => sk.index === ld.skillIndex)) {
        out.skillIndex = ld.skillIndex;
      }
      if (ld.currentEquip && rec.modules?.some((m) => m.uniEquipId === ld.currentEquip)) {
        out.moduleId = ld.currentEquip;
      } else if (rec.modules?.length) {
        out.moduleId = 'none';
      }
      if (Number.isInteger(ld.potentialRank)) out.potential = Math.max(1, Math.min(6, ld.potentialRank + 1));
      const ci = CULTIVATE_EFFECTS.indexOf(ld.cultivateEffectId);
      if (ci >= 0) out.cultivate = ci;
    } else if (!hasLoadouts) {
      // 缺少 300 包时退回默认满潜满练（+10% 攻防血）
      out.potential = 6;
      out.cultivate = 3;
    }

    const def = ds.getChess(u.chessId, out);
    return def ? { fields: out, def } : null;
  }

  // 仅使用开战输入。运行时换入资格由引擎判断，有序候选仅供诊断。
  function commandReserve(snapshot, use, targetUnit, tagEff, units, bench, reserveCandidates) {
    if (!targetUnit || use.confirmed !== true || snapshot.isFutureWave ||
        snapshot.currentRound !== snapshot.round || snapshot.commandEffectId !== use.id ||
        !tagEff?.buffs?.some(t => t.bbStr?.key === 'act3autochess_band22_buff') ||
        snapshot.cmdUses.filter(c => c.id === use.id && c.confirmed).length !== 1) return null;
    // 本席原槽号小者靠右。装备、召唤物和布局缺失时的兜底槽都不能参与。
    const ordered = (snapshot.bench || [])
      .filter(u => Number.isInteger(u.handSlot) && u.handSlot >= 0 && u.handSlot < 10)
      .sort((a, b) => a.handSlot - b.handSlot);
    if (!ordered.length || new Set(ordered.map(u => u.handSlot)).size !== ordered.length ||
        new Set(ordered.map(u => u.uid)).size !== ordered.length ||
        ordered.some(u => units.some(v => v.uid === u.uid))) return null;
    for (const u of ordered) {
      reserveCandidates.push({ uid: u.uid, slot: u.handSlot, commandReserveFor: targetUnit.uid });
    }
    // 预绑定限同棋子同档同技能的已知载体。其余只留有序诊断，绝不跳过首选找同名。
    const first = ordered[0];
    const piece = bench.find(u => u.uid === first.uid);
    if (first.handSlot > 0 && ordered.length !== snapshot.bench.length) return null;
    if (!piece || first.chessId !== targetUnit.chessId ||
        piece.standIn || piece.diy || targetUnit.standIn || targetUnit.diy ||
        piece.skillIndex == null || piece.skillIndex !== targetUnit.skillIndex) return null;
    const { idx, bonds: handBonds, ...reserve } = piece;
    return { ...reserve, row: targetUnit.row, col: targetUnit.col, dir: targetUnit.dir,
      commandReserveFor: targetUnit.uid };
  }

  function buildSpecFromSnapshot(snapshot, ctx) {
    const { raw, ds, spVersion } = ctx;
    const assumptions = [];
    if (!snapshot.hasLoadouts) assumptions.push('未捕获开局 300 包，干员按默认技能/满潜/满练估算');
    if (snapshot.isFutureWave) assumptions.push(`正在使用当前阵容预演第 ${snapshot.round} 回合预告波次`);
    if (!snapshot.isSelf) assumptions.push(`模拟对象为队友 ${snapshot.seat}P（不含其本回合主动指令标记）`);

    const { gd: base, modeId, modeFallback } = getGameData(ctx, snapshot.modeId);
    if (modeFallback) assumptions.push('模式未识别，按多人绝境难度估算');

    const stage = own(raw.stages, snapshot.mapId);
    if (!stage) throw new Error(`未知地图：${snapshot.mapId}`);

    const round = snapshot.round;
    const { gd, scale, source: scaleSource, unknownIds } = gameDataForSnapshot(snapshot, base, raw.effects, modeId, spVersion);
    const rc = gd.roundCfg(round);
    const tplId = rc?.template;
    const tpl = tplId ? gd.wave(tplId) : null;
    if (!tpl) throw new Error(`缺少第 ${round} 回合波次模板`);

    if (unknownIds.length) {
      assumptions.push(`实机 302 含未收录敌方词缀（${unknownIds.join(', ')}），仅按已识别词缀估算`);
    }
    const baseSpawns = [];
    const baseActions = [];
    for (const wa of snapshot.waveActions || []) {
      const s = tpl.spawns[wa.index];
      if (!s) continue;
      const tplCount = Math.max(1, Number.isInteger(s.count) ? s.count : 1);
      const tplInterval = Math.max(0, Number(s.interval) || 0);
      const win = tplCount * tplInterval;
      const count = wa.count;
      const step = count > 1 ? Math.max(win / count, MIN_ACTION_INTERVAL_RATIO * win) : 0;
      const slot = s.slot || classOf(gd, wa.id);
      baseSpawns.push({
        time: Math.max(0, Number(s.time) || 0),
        enemyKey: wa.id,
        routeIndex: Number.isInteger(s.routeIndex) ? s.routeIndex : 0,
        count,
        interval: step,
        mods: { ...roundMods(scale, false), slot },
        actionIndex: wa.index,
      });
      baseActions.push({
        index: wa.index,
        key: wa.id,
        tplKey: s.key ?? s.enemyKey,
        slot: s.slot ?? null,
        time: Math.max(0, Number(s.time) || 0),
        count,
        tplCount,
        window: win,
        routeIndex: Number.isInteger(s.routeIndex) ? s.routeIndex : 0,
        valid: true,
        server: !s.group,
      });
    }
    if (!baseSpawns.length) throw new Error(`第 ${round} 回合无有效刷怪条目`);

    const waveObj = {
      templateId: tplId,
      spawns: baseSpawns,
      routes: tpl.routes || [],
      extraRoutes: tpl.extraRoutes || [],
      overrides: tpl.overrides || {},
      timeLimit: gd.combatTimeLimit(round),
      actions: baseActions,
    };

    const units = [];
    const bench = [];
    const ownerDefs = new Map();
    const unitMetaByUid = new Map();
    const usedTiles = new Set();
    let skippedOps = 0;

    for (const u of snapshot.board || []) {
      const built = buildUnitLoadoutFields(u, raw, ds, snapshot.hasLoadouts);
      if (!built) { skippedOps++; continue; }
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
      const standInFor = u.standInFor || (built.fields.standIn ? own(raw.chess, u.chessId)?.name : undefined);
      unitMetaByUid.set(u.uid, {
        uid: u.uid,
        chessId: u.chessId,
        charId: built.def.charId || u.charId || '',
        name: resolvedName,
        ...(standInFor && standInFor !== resolvedName ? { standInFor } : {}),
        elite: u.chessId.endsWith('_b'),
      });
    }

    for (const u of snapshot.bench || []) {
      const built = buildUnitLoadoutFields(u, raw, ds, snapshot.hasLoadouts);
      if (!built) continue;
      const items = (u.items || []).filter((id) => own(raw.items, id)?.itemType === 'EQUIP');
      bench.push({
        uid: u.uid,
        kind: 'chess',
        chessId: u.chessId,
        idx: u.slot ?? bench.length,
        dir: 'RIGHT',
        items,
        bonds: pieceBonds(raw, built.def.raw, items),
        ...built.fields,
      });
    }

    if (skippedOps > 0) assumptions.push(`跳过 ${skippedOps} 名未识别干员`);
    if (!units.length) throw new Error('场上无有效干员');

    // 手动部署召唤物（f === 3）
    let tokenUid = 900000;
    const tokenPlacedByOwner = new Map();
    for (const su of snapshot.summons || []) {
      const owner = ownerDefs.get(su.ownerUid);
      if (!owner) continue;
      const row = su.x + 7;
      const col = su.y;
      const tk = `${row},${col}`;
      if (usedTiles.has(tk)) continue;
      const ownerGd = owner.fields.diy ? diyGameData(gd, new Map([[owner.chessId, owner.def.raw]])) : gd;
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

    // 盟约表
    const bonds = {};
    for (const row of recomputeBondRows(snapshot, gd, raw)) {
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

    const cmdFields = resolveCommandFields(raw, snapshot.bandId, snapshot.commandEffectId);

    // c2s:376 本回合主动指令战中标记（如 大嘴莫布【全场聚焦】、坚雷【正直教官】）
    const commandMarks = [];
    const reserveCandidates = [];
    const commandReserves = [];
    if (snapshot.isSelf && snapshot.cmdUses?.length) {
      const allSkills = Object.values(raw.bands || {}).flatMap((b) => b.skills || []);
      let markSeq = 0;
      for (const use of snapshot.cmdUses) {
        const sk = allSkills.find((s) => s.effectId === use.id);
        if (!sk?.buffs?.length) continue;
        for (const b of sk.buffs) {
          if (b?.key === 'skill_layer_limit_grow_round' && use.targetEntityId) {
            const targetUnit = units.find((u) => u.kind === 'chess' && u.uid === use.targetEntityId);
            if (targetUnit) {
              targetUnit.commandLayerCapBonus = (targetUnit.commandLayerCapBonus || 0) + round;
            }
            continue;
          }
          if (b?.key !== 'skill_mark_char_inst_tag' || !b.bbStr?.tag || !use.targetEntityId) continue;
          const tag = b.bbStr.tag;
          const targetUnit = units.find((u) => u.kind === 'chess' && u.uid === use.targetEntityId);
          const tagEff = own(raw.effects, tag);
          // 消解空间。只在有当期证据的模式绑定，不把没有候补的标记送入击倒钩子。
          if (snapshot.gameVersion === 'V3_1_1' && snapshot.modeId === 'mode_multi_abyss' &&
              use.id === 'aceffect_band_91' && tag === 'eff_band22') {
            const reserve = commandReserve(snapshot, use, targetUnit, tagEff, units, bench, reserveCandidates);
            if (!reserve) continue;
            commandReserves.push(reserve);
            const meta = unitMetaByUid.get(targetUnit.uid);
            if (meta) unitMetaByUid.set(reserve.uid, { ...meta, uid: reserve.uid, commandReserveFor: reserve.commandReserveFor });
          }
          let handledUpgrade = false;
          for (const tb2 of tagEff?.buffs || []) {
            if (tb2?.key === 'auto_chess_battle_chess_upgrade' && targetUnit) {
              const goldId = gd.goldenIdOf(targetUnit.chessId);
              if (goldId && goldId !== targetUnit.chessId) {
                const orig = (snapshot.board || []).find((x) => x.uid === targetUnit.uid);
                const builtGold = orig ? buildUnitLoadoutFields({ ...orig, chessId: goldId }, raw, ds, snapshot.hasLoadouts) : null;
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
            commandMarks.push({ id: `cmdmark-${++markSeq}`, uid: use.targetEntityId, tag, round });
          }
        }
      }
    }

    // 机变 Buff 与地形装置覆盖
    const handUnits = bench.length + (snapshot.looseItems || 0);
    const deviceOverrides = {};
    if (cmdFields.bandId && own(raw.bands, cmdFields.bandId)) {
      for (const [alias, active] of Object.entries(mapAliases(raw.bands[cmdFields.bandId]))) {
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
      if (!effect || !hasBattlePart(effect)) continue;
      for (const [alias, active] of Object.entries(mapAliases(effect))) {
        if (stage.devices?.some((d) => d.alias === alias)) deviceOverrides[alias] = !!active;
      }
      playerEffects.push({
        id: `choice:${picked.id}#${choiceIdx++}`,
        key: `choice:${picked.id}`,
        data: { effectId: picked.id },
        params: { prepOk: benchGate(gateOf(effect), handUnits) },
      });
    }

    if (round >= 5 && snapshot.isFutureWave && (snapshot.matchBands || []).includes('band_ducklord')) {
      assumptions.push('队伍含鸭爵策略，预告回合第 5 回合起可能随机替换敌人');
    }

    const playerId = `seat-${snapshot.seat}`;
    const cards = (snapshot.bounties || []).map(id => bountyOf(own(raw.effects, id))).filter(Boolean);
    let activeBounties;
    if (snapshot.hasExtraEnemiesSync && !snapshot.isFutureWave) {
      // 直接使用服务器每回合针对该玩家下发的特殊/追加敌人表（已精准包含鸭爵替换怪与全部生效悬赏怪）
      activeBounties = (snapshot.extraEnemies || [])
        .filter((e) => gd.enemy(e.id))
        .map((e, i) => {
          const count = Math.max(1, e.count || 1);
          const coin = Math.max(0, e.reward || 0);
          const matches = cards.filter(c => c.enemyKey === e.id);
          const effect = matches.find(c => c.count === count && c.coin === coin)
            ?? matches.find(c => c.count === count) ?? matches.find(c => c.coin === coin) ?? matches[0];
          return {
            id: `extra-${e.effectInstId || 0}-${i}`,
            card: { enemyKey: e.id, count, coin, name: effect?.name, payout: effect?.payout ?? 'kill' },
          };
        });
    } else {
      activeBounties = cards.map((card, i) => ({ id: `bounty-${i}`, card }));
    }
    const bountySpecs = activeBounties.map(({ id, card }) => {
      const enemyId = card.enemyKey;
      const duck = DUCK_ENEMY_IDS.has(enemyId);
      if (duck) card.payout = 'kill';
      return {
        id, enemyId, count: card.count, coin: card.coin, payout: card.payout,
        kind: duck ? 'duck' : card.payout === 'perfect' ? 'perfect' : 'bounty',
        name: card.name || raw.enemies?.[enemyId]?.name || enemyId,
      };
    });

    const spawns = activeBounties.length
      ? withBounties(gd, round, waveObj, activeBounties, playerId)
      : baseSpawns.map((s) => ({ ...s, mods: { ...s.mods } }));

    const handPieces = bench.map((u) => ({
      slot: u.idx,
      id: u.chessId,
      bonds: u.bonds,
      uid: u.uid,
      position: raw.chess[u.chessId]?.position ? String(raw.chess[u.chessId].position).toUpperCase() : null,
    }));

    const deckCarriers = [];
    for (const c of snapshot.teammateDeckCarriers || []) {
      const built = buildUnitLoadoutFields(c, raw, ds, snapshot.hasLoadouts);
      if (!built) continue;
      deckCarriers.push({ chessId: c.chessId, ...built.fields });
    }

    const playerInput = {
      playerId,
      seat: 0,
      side: 'L',
      colOffset: 0,
      coords: 'board',
      units,
      bonds,
      ...cmdFields,
      ...(commandMarks.length ? { commandMarks } : {}),
      ...(commandReserves.length ? { commandReserves } : {}),
      ...(bench.length ? { bench } : {}),
      playerEffects,
      deviceOverrides,
      contentInfo: {
        round,
        kind: 'normal',
        shopLevel: snapshot.shopLevel || 1,
        funds: snapshot.funds || 0,
        handUnits,
        handChess: bench.length,
        ...(handPieces.length ? { handPieces } : {}),
        ...(deckCarriers.length ? { deckCarriers } : {}),
        roundStats: snapshot.roundStats || {},
        matchBands: snapshot.matchBands || [],
        teammates: (snapshot.teammateBands || []).map((t) => ({ playerId: `seat-${t.seat}`, bandId: t.bandId })),
      },
    };

    const spec = buildBattleSpec({
      battleId: `live:R${round}:s${snapshot.seat}`,
      fieldId: `R${round}:s${snapshot.seat}`,
      kind: 'normal',
      seed: 1,
      modeId,
      round,
      stageId: snapshot.mapId,
      rect: GEO.NORMAL_RECT,
      timeLimit: waveObj.timeLimit,
      players: [playerInput],
      spawns,
      routes: waveObj.routes,
      flags: { layerGainsEnabled: true, ...gd.dp },
      enemyOverrides: waveObj.overrides,
      waveId: tplId,
      content: 'full',
      version: spVersion,
    });

    const scheduledCount = spawns.reduce((acc, s) => acc + (s.count || 1), 0);
    return {
      spec,
      playerId,
      scheduledCount,
      assumptions,
      unitMetaByUid,
      ...(reserveCandidates.length ? { reserveCandidates } : {}),
      gd,
      modeId,
      modeFallback,
      scale,
      scaleSource,
      spawns,
      waveObj,
      activeBounties,
      bountySpecs,
    };
  }

  return {
    getGameData,
    resolveCommandFields,
    buildUnitLoadoutFields,
    buildSpecFromSnapshot,
  };
}
