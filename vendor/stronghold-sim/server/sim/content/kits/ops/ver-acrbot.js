// server/sim/content/kits/ops/ver-acrbot.js — “暴躁铁皮” (char_618_acrbot), 规程·序列Ⅰ.
// 无法被友方治疗 is the unyield profession. The equipment-slot sentence is not simulated (no equip grid here).
// 荒蛮之心 splashes from the stripped base ATK. S1 cleanses 异常 already on her and refuses new ones
// [ASSUMED: the immunity covers a stun she is opened under, and every 异常 while the skill runs].
// Targets (the client's selectors in charpack char_618_acrbot, both modes: _limitTargetNum 0 with
// _limitedMaxTargetNumToBlockedCnt 1, _allowZeroBlockCntLimit 0): every attack takes up to her block count of targets,
// never fewer than 1 — the profile's hitAllBlocked (`trait` below; GitHub #960: she hit one target). Default picks from
// the enemies (targetSide 2), 大丑的愤怒's mode from enemies and allies (targetSide 7): during S1 the swing adds the other
// allies in range after the enemies the engine picked, up to the same count, and with no enemy the tick swings at the
// allies [ASSUMED: enemies first (blocked ones first, acquireTargets' order), then allies nearest first].

import { alliesInGridOf, batMod, num, statBuff, talentBb, traitBb } from '../shared/tier1.js';
import { ABNORMAL, cleanseAbnormal } from '../shared/tier6.js';
import { descOf, kitSkills, posDur } from '../shared/version.js';
import { fpFromFloat, Q32_STEP } from '../../../periodicTimer.js';
import { hypot } from '../../../detmath.js';
import { attackUnused, restartAttackCycle } from '../../../ai.js';

const S1 = 'skchr_acrbot_1';

function acrbot(_bb, chess, def) {
  const t0 = talentBb(chess, 0);
  const t1 = talentBb(chess, 1);
  const tb = traitBb(chess);
  const { skills, skill } = kitSkills(chess, def, (id, rec, sbb) => {
    if (id === S1) return {
      id, kind: 'duration', duration: posDur(rec),
      // Legacy rules use the basic search alone. On the regular board SkillRuntime also
      // restores the TANK damage callback without giving up the list search.
      trigger: 'DEFAULT',
      mods: {
        batPct: batMod(sbb.base_attack_time, chess, descOf(rec)),
        atkPct: num(sbb.atk),
        hpPct: num(sbb.max_hp),
      },
      onStart({ battle, unit }) { cleanseAbnormal(battle, unit); },
    };
    return { id, kind: 'instant' };
  });
  /** Targets one swing of hers takes (ai.js targetCount for a hitAllBlocked profile). */
  const swingCount = (unit) => Math.max(1, Math.floor(Math.max(1, Math.floor(unit.s.blockCnt)) + (unit.s.maxTargets || 0)));
  /** The other allies in her range, nearest first (ties by id), not already in `taken`. */
  const alliesNear = (battle, unit, taken) => alliesInGridOf(battle, unit)
    .filter((a) => a !== unit && a.alive && !taken.includes(a))
    .sort((a, b) => hypot(a.x - unit.x, a.y - unit.y) - hypot(b.x - unit.x, b.y - unit.y) || a.id - b.id);
  return {
    skills, skill,
    trait: { hitAllBlocked: true },
    install(battle, unit) {
      statBuff(battle, unit, 'acrbot:chief', {
        rangeExtend: num(t1.ability_range_forward_extend),
        blockCnt: num(t1.block_cnt),
      });
      // Elite module: damage_scale 0.85 is the damage still taken ("降低15%"). The normal trait has no key.
      const cut = num(tb.damage_scale);
      if (tb.damage_scale != null && cut > 0 && cut < 1) {
        battle.on('hit', (ctx) => {
          if (ctx.target !== unit || !ctx.dmg || !ctx.source) return;
          if (!unit.blocking?.includes(ctx.source)) return;
          ctx.dmg.mul *= cut;
        }, { owner: unit });
      }
      battle.on('beforeStatus', (ctx) => {
        if (ctx.target !== unit) return;
        const sk = unit.skill;
        if (!sk?.active || sk.id !== S1) return;
        if (ABNORMAL.has(ctx.status)) ctx.cancel = true;
      }, { owner: unit });
      battle.on('beforeAttack', (ctx) => {
        if (ctx.attacker !== unit) return;
        const sk = unit.skill;
        if (!sk?.active || sk.id !== S1) return;
        const n = swingCount(unit);
        const next = [];
        for (const t of ctx.targets || []) if (t && t !== unit && t.alive && !next.includes(t)) next.push(t);
        for (const a of alliesNear(battle, unit, next)) { if (next.length >= n) break; next.push(a); }
        if (next.length) ctx.targets = next.slice(0, n);
      }, { owner: unit });
      battle.on('tick', () => {
        if (!unit.alive || !unit.deployed || !attackUnused(battle, unit) || !unit.canAct || unit.s.flags.disarm) return;
        const sk = unit.skill;
        if (!sk?.active || sk.id !== S1) return;
        const allies = alliesNear(battle, unit, []).slice(0, swingCount(unit));
        if (!allies.length) return;
        if (battle.forceAttack(unit, allies)) restartAttackCycle(battle, unit);
      }, { owner: unit });
      battle.on('death', (ctx) => {
        if (ctx.unit !== unit || ctx.reason !== 'killed') return;
        const amount = unit.s.atk * num(t0.atk_scale, 1);
        const stun = num(t0.stun);
        const radius = num(t0.projectile_range, 1.7);
        if (unit.manualChecks && unit.def.charId === 'char_618_acrbot' && unit.skill?.id === S1
          && !unit.form && !unit.def.standInFor && !unit.def.diyFor) {
          // EmitProjectileOnSourceRootTile. Cache ATK at the death hook; the duration
          // comes from the projectile, not the unused projectile_life_time blackboard key.
          const from = { x: unit.tileC, y: unit.tileR };
          const shot = battle.addProjectile({ from, source: unit, visual: 'none', speed: 0, onHit() {
            const targets = battle.foesInRadius(from.x, from.y, radius, true);
            const lives = targets.map(e => e._lifeSeq ?? e.deploySeq);
            for (const [i, e] of targets.entries()) {
              if (!e.alive || !e.deployed || (e._lifeSeq ?? e.deploySeq) !== lives[i]) continue;
              battle.dealDamage({ source: unit, target: e, amount, type: 'arts', attackType: 'NORMAL',
                applyWay: 'NONE', isSkill: true, tags: ['skill'] });
              if (e.alive && e.deployed && (e._lifeSeq ?? e.deploySeq) === lives[i] && stun > 0) {
                battle.applyStatus(e, 'stun', { duration: stun, source: unit });
              }
            }
          } });
          shot.stationarySteps = Math.ceil(fpFromFloat(0.7) / Q32_STEP);
          return;
        }
        for (const e of battle.foesInRadius(unit.x, unit.y, radius, true)) {
          battle.dealDamage({ source: unit, target: e, amount, type: 'arts', isSkill: true, tags: ['skill'] });
          if (e.alive && stun > 0) battle.applyStatus(e, 'stun', { duration: stun, source: unit });
        }
      }, { owner: unit });
    },
  };
}

export default { char_618_acrbot: acrbot };
