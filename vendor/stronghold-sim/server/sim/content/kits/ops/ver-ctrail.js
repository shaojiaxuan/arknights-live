// server/sim/content/kits/ops/ver-ctrail.js — 云迹 (char_4165_ctrail), 规程·序列Ⅰ.
// The skywalker branch's permanent flyer block is removed: she blocks flyers only while airborne.
// [ASSUMED] she does not block ground enemies while flying (起飞). [ASSUMED] `attack@height_offset` is
// presentation only. [ASSUMED] the airborne talent multiplies the attack and stacks with the skill's ATK%,
// it does not replace that ATK%. S1's data trigger is DEFAULT; the skill is a deploy-time takeoff.

import { cutSwing } from '../../../ai.js';
import { regulationWave } from '../../../battle/waveTiming.js';
import { sortEnemyTargets } from '../../../targeting.js';
import { num, skillRec, talentBb, toggleBuff, up } from '../shared/tier1.js';
import { gridOf, kitSkills, posDur } from '../shared/version.js';

const S1 = 'skchr_ctrail_1';
const S2 = 'skchr_ctrail_2';
const LIFTOFF = Object.freeze({ liftoff: true, blockFly: true });

function takeOff(battle, unit) {
  battle.releaseBlocked(unit);
  battle.fx('takeoff', { x: unit.x, y: unit.y, id: unit.id });
}
function land(battle, unit) { battle.releaseBlocked(unit); }

const FLIGHT = 'ctrail:flight';
const TRANSITION = 'ctrail:transition';

// The S2 clock and ATK belong to the skill. Each targetless transition
// starts on the next holder update and plays a 30-frame clip at normal speed.
function changeFlight(battle, unit, takingOff, groundDef) {
  battle.removeBuff(unit, TRANSITION);
  if (!up(unit)) return;
  cutSwing(unit);
  unit.skill._attackWaitTick = battle.tickCount;
  let frame = 0;
  battle.addBuff(unit, { key: TRANSITION, onTick({ buff }) {
    unit.skill._attackWaitTick = battle.tickCount;
    if (takingOff && frame === 0 && !unit.findBuff(FLIGHT)) {
      battle.removeBuff(unit, 'ctrail:ground');
      battle.addBuff(unit, { key: FLIGHT, flags: LIFTOFF });
      takeOff(battle, unit);
    }
    if (frame++ < 30) return;
    battle.removeBuff(unit, buff);
    unit.atkCd = 0;
    // The landing clip still uses the airborne talent and blocking mode.
    if (!takingOff && up(unit) && !unit.skill.active && unit.findBuff(FLIGHT)) {
      battle.removeBuff(unit, FLIGHT);
      if (groundDef) battle.addBuff(unit, { key: 'ctrail:ground', mods: { defPct: groundDef }, tags: ['talent'] });
      land(battle, unit);
    }
  } });
}

function ctrail(_bb, chess) {
  const t0 = talentBb(chess, 0);
  const s2 = skillRec(chess, S2)?.bb ?? {};
  const maxWalk = Math.max(0, Math.floor(num(s2['attack@max_walk_target'], 2)));
  const maxT = Math.max(1, Math.floor(num(s2['attack@max_target'], 3)));
  // Apply the ground cap before truncating the whole list so a later flyer can fill the last slot.
  function lockTargets(cands) {
    let ground = 0;
    const out = [];
    for (const e of cands) {
      if (out.length >= maxT) break;
      if (!e.isFlying) { if (ground >= maxWalk) continue; ground++; }
      out.push(e);
    }
    return out;
  }
  const airScale = num(t0.atk_scale, 1);
  const groundDef = num(t0.def);
  const { skills, skill } = kitSkills(chess, null, (id, rec, sbb) => {
    if (id === S1) {
      const g = gridOf(rec);
      return {
        kind: 'duration', activateOnDeploy: true, spCost: 0, spType: 'none', trigger: 'NEVER',
        duration: posDur(rec),
        mods: { atkPct: num(sbb.atk), dodgePhys: num(sbb.prob) },
        flags: LIFTOFF,
        targeting: g ? { rangeGrid: g } : undefined,
        onStart({ battle, unit }) { takeOff(battle, unit); },
        onEnd({ battle, unit }) { land(battle, unit); },
      };
    }
    if (id === S2) {
      const g = gridOf(rec);
      return {
        kind: 'duration',
        duration: posDur(rec),
        mods: { atkPct: num(sbb.atk) },
        flags: LIFTOFF,
        targeting: g ? { rangeGrid: g, maxTargets: maxT } : { maxTargets: maxT },
        attack: {
          onHit({ battle, unit, target }) {
            if (!target?.alive || !target.isFlying) return;
            const dur = num(sbb['attack@sluggish']);
            if (dur > 0) battle.applyStatus(target, 'sluggish', { duration: dur, source: unit });
          },
        },
        onStart({ battle, unit }) { takeOff(battle, unit); },
        onEnd({ battle, unit }) { land(battle, unit); },
      };
    }
    return { kind: 'instant' };
  });
  return {
    trait: { blockFly: false },
    skills, skill,
    install(battle, unit) {
      const regular = unit.skill?.id === S2 && regulationWave(battle) && unit.def.charId === 'char_4165_ctrail'
        && !unit.def.standInFor && !unit.def.diyFor;
      if (regular) {
        const spec = { ...unit.skill.spec };
        delete spec.flags;
        spec.attack = { ...spec.attack, lockTargets };
        spec.onStart = () => changeFlight(battle, unit, true, groundDef);
        spec.onEnd = () => changeFlight(battle, unit, false, groundDef);
        unit.skill.spec = spec;
      }
      const drop = () => battle.removeBuff(unit, 'trait:skywalker');
      drop();
      battle.on('deploy', (ctx) => { if (ctx.unit === unit) drop(); }, { owner: unit });
      if (groundDef) toggleBuff(battle, unit, 'ctrail:ground', () => !unit.s.flags.liftoff, { defPct: groundDef });
      if (airScale !== 1) {
        battle.on('hit', (ctx) => {
          if (ctx.source !== unit || !up(unit) || !unit.s.flags.liftoff || !ctx.dmg?.isAttack) return;
          ctx.dmg.amount *= airScale; // the talent raises ATK before DEF / RES mitigation
        }, { owner: unit });
      }
      battle.on('beforeAttack', (ctx) => {
        if (ctx.attacker !== unit) return;
        if (regular && unit.findBuff(TRANSITION)) { ctx.targets = []; return; }
        if (!unit.skill?.active || unit.skill.id !== S2) return;
        // An ordinary S2 windup already selected its volley. Preserve the
        // previous behavior for direct orders and other boards.
        if (ctx.profile?.lockTargets && ctx.startedAt < battle.time) return;
        const prof = ctx.profile || unit.profile;
        const cands = battle.enemiesInKeys(unit.rangeKeys, unit, prof);
        for (const e of battle.blockedTargets(unit, prof)) if (!cands.includes(e)) cands.push(e);
        if (!cands.length) return;
        // One priority order, then a cap on ground targets; flyers fill the rest (予愿安洁莉娜 S3).
        sortEnemyTargets(battle, unit, cands, prof.priority);
        const out = lockTargets(cands);
        if (out.length) ctx.targets = out;
      }, { owner: unit });
    },
  };
}

export default { char_4165_ctrail: ctrail };
