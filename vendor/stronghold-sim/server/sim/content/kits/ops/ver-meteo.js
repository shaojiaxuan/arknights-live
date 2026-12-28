// server/sim/content/kits/ops/ver-meteo.js — 陨星 (char_219_meteo), 规程·序列Ⅰ.
// 爆破附着改装: one ATK percentage roll per attack, shared by its splash.
// S1 "爆炸范围扩大" has no radius key [ASSUMED: 2 tiles, the PRTS 散射 reading; the branch splash is 1.1].
// S2's duration key is the DEF debuff, not a timed skill. The burst is not an attack, so the talent is rolled once here.

import { enemiesInGrid, num, onHitBy, statBuff, talentBb, traitBb } from '../shared/tier1.js';
import { chargeKind, kitSkills } from '../shared/version.js';

const S1 = 'skchr_meteo_1';
const S2 = 'skchr_meteo_2';
const S1_SPLASH = 2;
const ROLLED = 'meteo:rolled';

function meteo(_bb, chess, def) {
  const t0 = talentBb(chess, 0);
  const tb = traitBb(chess);
  const prob = num(t0.prob);
  const bonus = num(t0.atk);
  const { skills, skill } = kitSkills(chess, def, (id, rec, sbb) => {
    if (id === S1) return {
      id, kind: chargeKind(rec),
      attack: { atkScale: num(sbb.atk_scale, 1), splashRadius: S1_SPLASH },
    };
    if (id === S2) return {
      id, kind: chargeKind(rec),
      cast: 'client',   // the shell on the clip's strike frame, at the enemy picked as it starts (§37.548)
      aim: ({ battle, unit }) => enemiesInGrid(battle, unit, null, { n: 1 }),
      onCast({ battle, unit, targets: [primary] }) {
        if (!primary) return;
        const radius = unit.profile.splashRadius || 1.1;
        const victims = battle.foesInRadius(primary.x, primary.y, radius, true).slice();
        const proc = prob > 0 && battle.rng() < prob;
        const amount = unit.s.atk * num(sbb.atk_scale, 1) * (proc ? 1 + bonus : 1);
        for (const e of victims) {
          battle.dealDamage({ source: unit, target: e, amount, type: 'phys', isSkill: true, tags: ['skill'] });
        }
        const defCut = num(sbb.def);
        const dur = num(sbb.duration);
        if (defCut && dur > 0) {
          for (const e of victims) {
            if (e.alive) battle.addBuff(e, { key: 'meteo:def', duration: dur, mods: { defFlat: defCut }, source: unit });
          }
        }
      },
    };
    return { id, kind: 'instant' };
  });
  return {
    skills, skill,
    install(battle, unit) {
      if (tb.def_penetrate_fixed != null) statBuff(battle, unit, 'meteo:pierce', { defIgnoreFlat: num(tb.def_penetrate_fixed) });
      if (!(prob > 0) || !(bonus > 0)) return;
      if (def?.charId === 'char_219_meteo' && !def.standInFor && !def.diyFor) {
        // The talent's Dice compares a single-precision sample to prob with the client's LE tolerance.
        const threshold = Math.fround(Math.fround(prob) + Math.fround(1e-5));
        // The solo S1 loadout uses the same ATK modifier, independently of manual skill polling.
        const solo = battle.kind === 'normal' && battle.modeId?.startsWith('mode_single_')
          && battle.data.raw.config?.version?.id === 'act3autochess@V3_1_1'
          && Number.isInteger(battle.round) && battle.round >= 1 && battle.round <= 13 && def.skill?.id === S1;
        unit.profile.attackPctRoll = { threshold, bonus, tag: ROLLED, solo };
      }
      // Other rulesets and attacks outside the normal swing path retain their hit-time roll.
      onHitBy(battle, unit, ({ dmg }) => {
        if (!dmg?.isAttack || dmg.tags.includes(ROLLED)) return;
        const id = dmg.attackId ?? 0;
        if (unit.mem.meteoLastId !== id) {
          unit.mem.meteoLastId = id;
          unit.mem.meteoProc = battle.rng() < prob;
        }
        if (unit.mem.meteoProc) dmg.amount *= 1 + bonus;
      });
    },
  };
}

export default { char_219_meteo: meteo };
