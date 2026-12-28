// server/sim/content/kits/ops/ver-cuttle.js — 安哲拉 (char_218_cuttle), 第一期 (DESIGN §35.22.9).
// 优先攻击防御力最低 is the longrange profile. The distance scale is the elite trait blackboard (same shape as 伊芙利特).

import { regulationWave } from '../../../battle/waveTiming.js';
import { hypot } from '../../../detmath.js';
import { installAura, num, talentBb, traitBb, up } from '../shared/tier1.js';
import { abyssalOf, isAbyssal } from '../shared/tier5.js';
import { kitSkills } from '../shared/version.js';

const S1 = 'skcom_atk_up[3]';
const S2 = 'skchr_cuttle_2';

// cuttle_t_1 is a deck buff. Capture each player's own cards before battle-start devour.
// Neither losing a source nor fielding it later changes the total.
export function installCuttleDeckBuff(battle) {
  if (!regulationWave(battle)) return;
  const hunters = abyssalOf(battle.data.raw);
  for (const { playerId, input, units } of battle.players) {
    const seen = new Set(), standIns = new Set();
    let aspd = 0;
    for (const card of [...(input.units ?? []), ...(input.bench ?? [])]) {
      if (!card?.chessId || card.kind === 'token' || seen.has(card.uid)) continue;
      if (card.uid != null) seen.add(card.uid);
      // An unresolved stand-in can fall back to the regular record. Its slot proves no identity.
      if (card.standIn) {
        if (card.uid != null) standIns.add(card.uid);
        continue;
      }
      if (card.diy || battle.data.raw.chess?.[card.chessId]?.charId !== 'char_218_cuttle') continue;
      // An explicit loadout keeps a default bench card independent of another copy's potential.
      const def = battle.data.getChess(card.chessId, { potential: card.potential });
      aspd += num(talentBb(def?.raw).attack_speed);
    }
    if (!(aspd > 0)) continue;
    const give = (u) => {
      if (u.kind !== 'op' || u.ownerId !== playerId || u.def.standInFor || standIns.has(u.uid)) return;
      if (!hunters.has(u.def.charId) && u.def.raw?.groupId !== 'abyssal') return;
      battle.addBuff(u, { key: 'cuttle:abyss', mods: { aspd }, persist: true, allowDead: true });
    };
    for (const u of units) give(u);
    battle.onArrival(give);
  }
}

function cuttle(_bb, chess, def) {
  const tb = traitBb(chess);
  const aspd = num(talentBb(chess, 0).attack_speed);
  const { skills, skill, sid } = kitSkills(chess, def, (id, rec, sbb) => {
    if (id === S1) return { kind: 'duration', duration: rec?.duration, mods: { atkPct: num(sbb.atk) } };
    if (id === S2) return {
      kind: 'duration', duration: rec?.duration,
      mods: { atkPct: num(sbb.atk) },
      attack: {
        onHit({ battle, unit, target }) {
          const slow = Math.abs(num(sbb['attack@move_speed']));
          const dur = num(sbb['attack@duration']);
          if (target?.alive && slow > 0 && dur > 0) battle.applyStatus(target, 'slow', { value: slow, duration: dur, source: unit });
        },
      },
    };
    return { kind: 'instant' };
  });
  return {
    skills, skill,
    install(battle, unit) {
      if (aspd && battle.data.raw?.config?.version?.id === 'act3autochess@V3_1') {
        // 编入队伍时: V3_1 hunters retain the bonus through the source's knock-out and redeployment.
        const give = (a) => {
          if (a?.kind !== 'op' || a.ownerId !== unit.ownerId || !isAbyssal(a)) return;
          if ((a.findBuff('cuttle:abyss')?.mods.aspd ?? 0) >= aspd) return;
          battle.addBuff(a, { key: 'cuttle:abyss', mods: { aspd }, persist: true, allowDead: true, source: unit });
        };
        for (const a of battle.allyUnits) give(a);
        battle.on('deploy', (ctx) => give(ctx.unit), { owner: unit });
      } else if (aspd && !regulationWave(battle)) {
        installAura(battle, unit, { key: 'cuttle:abyss', select: isAbyssal, mods: { aspd }, value: aspd });
      }
      const ds = num(tb.damage_scale);
      if (ds > 0 && tb.max_dist != null) {
        const lo = num(tb.min_dist), hi = num(tb.max_dist, 4);
        battle.on('hit', (c) => {
          const e = c.target;
          if (c.source !== unit || !e || e.side !== 'enemy' || c.dmg?.type === 'element' || !up(unit)) return;
          const d = hypot(e.x - unit.x, e.y - unit.y);
          c.dmg.mul *= 1 + ds * (hi > lo ? Math.max(0, Math.min(1, (d - lo) / (hi - lo))) : 1);
        }, { owner: unit });
      }
      if (sid === S2) battle.on('beforeAttack', (ctx) => {
        if (ctx.attacker !== unit || !unit.skill?.active) return;
        // [ASSUMED] when every enemy is below half health she holds the shot; there is no fallback target.
        ctx.targets = (ctx.targets || []).filter((t) => t && t.hpRatio >= 0.5);
      }, { owner: unit });
    },
  };
}

export default { char_218_cuttle: cuttle };
