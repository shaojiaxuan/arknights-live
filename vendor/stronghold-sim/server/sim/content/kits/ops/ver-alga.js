// server/sim/content/kits/ops/ver-alga.js — 奥尔佳 (char_4245_alga), 规程·序列Ⅰ.
// The instructor trait (unblockedScale from atk_scale) stays with the profession. The talent aura is the
// talent grid, and the extra attack bonus looks at her current attack range. [ASSUMED] the self tile in
// that grid means she is one of the 干员 (the words say 周围8格). [ASSUMED] a token is not a 干员.
// [ASSUMED] 精英及领袖 is an elite-rank enemy, a boss-rank enemy, or a boss tag. [ASSUMED] two of them at
// the same ATK: the smaller id. Both S1 events use atk_scale.

import { regulationWave } from '../../../battle/waveTiming.js';
import { bodyInRange } from '../../../body.js';
import { PrecisePeriodicTimer, fpFromFloat } from '../../../periodicTimer.js';
import { absoluteRangeKeys } from '../../../targeting.js';
import { installAura, num, talentBb, talentGrid } from '../shared/tier1.js';
import { COLS, chargeKind, gridOf, kitSkills, posDur } from '../shared/version.js';

const S1 = 'skchr_alga_1';
const S2 = 'skchr_alga_2';

function covers(unit, grid, ally) {
  if (!grid) return false;
  const keys = absoluteRangeKeys(grid, unit.tileR, unit.tileC, unit.dir, 0);
  return keys.includes(ally.tileR * COLS + ally.tileC);
}

function isElite(e) {
  return !!(e && e.alive && (e.isBoss || e.def?.rank === 'ELITE' || e.def?.rank === 'BOSS'));
}

function eliteInRange(battle, unit) {
  const keys = unit.rangeKeys;
  if (!keys || !keys.length) return false;
  for (const e of battle.enemiesInKeys(keys, unit, { canHitFly: true })) {
    if (isElite(e)) return true;
  }
  return false;
}

// Each source has one check per recipient. [ASSUMED] Keep the strongest source as
// with the older aura, retaining the first of equal providers.
const providers = new WeakMap();
function setBonus(battle, source, ally, value) {
  let values = providers.get(ally);
  if (!values) providers.set(ally, values = new Map());
  if (value) values.set(source, value);
  else values.delete(source);
  let winner = null, best = 0;
  for (const [u, v] of values) if (v > best) { winner = u; best = v; }
  const key = 'alga:aura', cur = ally.findBuff(key);
  if (!winner || !ally.alive) {
    if (cur?.source === source) battle.removeBuff(ally, key);
    return;
  }
  if (cur?.source === winner && cur.data.v === best) return;
  if (cur && !values.has(cur.source) && cur.source !== source && cur.data?.v > best) return;
  battle.addBuff(ally, { key, source: winner, mods: { atkPct: best }, data: { v: best }, tags: ['aura'] });
}

function installCheck(battle, unit, grid, base, extra) {
  const clocks = new Map();
  function refresh(advance) {
    const active = unit.manualChecks && unit.alive && unit.deployed && !unit.form;
    const area = active ? absoluteRangeKeys(grid, unit.tileR, unit.tileC, unit.dir, 0) : [];
    const covered = new Set(active ? battle.alliesFor(unit).filter(a => a.kind === 'op' && area.includes(a.tileR * COLS + a.tileC)) : []);
    // A higher-priority death hook may have deployed a new life on the same object already.
    for (const [a, clock] of clocks) {
      if (covered.has(a) && clock.source === unit._lifeSeq && clock.recipient === a._lifeSeq) continue;
      clocks.delete(a);
      setBonus(battle, unit, a, 0);
    }
    let value;
    for (const a of covered) {
      const clock = clocks.get(a);
      if (!clock) clocks.set(a, { source: unit._lifeSeq, recipient: a._lifeSeq, timer: new PrecisePeriodicTimer(fpFromFloat(0.1)) });
      else if (!advance || !clock.timer.advance()) continue;
      // CheckEnemyLevelMaskInRange ignores target freedom. Keep the actual attack selector unchanged.
      if (value == null) {
        const elite = battle.enemies.some(e => isElite(e) && e.deployed && !e.hidden && bodyInRange(e, unit.rangeKeySet))
          || unit.blocking.some(e => e.blockedBy === unit && isElite(e));
        value = base + (elite ? extra : 0);
      }
      setBonus(battle, unit, a, value);
    }
  }
  // [ASSUMED] First check on contact; existing holders advance on the tick hook.
  for (const event of ['deploy', 'relocate', 'death']) {
    battle.on(event, c => { if (c.unit.kind === 'op') refresh(false); }, { owner: unit });
  }
  battle.on('tick', () => refresh(true), { owner: unit });
}

function alga(_bb, chess) {
  const t0 = talentBb(chess, 0);
  const grid = talentGrid(chess, 0);
  const auraGrid = grid?.length ? grid.map((p) => [p[0], p[1]]) : null;
  const baseUp = num(t0['alga[atk_up].atk']);
  const check = num(t0['alga[check_enemy].atk']);
  const { skills, skill } = kitSkills(chess, null, (id, rec, sbb) => {
    if (id === S1) {
      return {
        kind: chargeKind(rec),
        attack: { atkScale: num(sbb.atk_scale, 1), hits: 2 },
      };
    }
    if (id === S2) {
      const g = gridOf(rec);
      const dur = num(sbb['attack@debuff_duration']);
      const taunt = num(sbb['attack@taunt_level']);
      return {
        kind: 'duration',
        duration: posDur(rec),
        mods: { atkPct: num(sbb.atk) },
        targeting: g ? { rangeGrid: g } : undefined,
        attack: {
          onHit({ battle, unit, target }) {
            if (!target?.alive) return;
            if (dur > 0) battle.applyStatus(target, 'sluggish', { duration: dur, source: unit });
            if (taunt) battle.applyStatus(target, 'taunt', { value: taunt, duration: dur > 0 ? dur : undefined, source: unit });
          },
        },
      };
    }
    return { kind: 'instant' };
  });
  return {
    skills, skill,
    install(battle, unit) {
      const regular = regulationWave(battle) && unit.def.charId === 'char_4245_alga' && unit.skill?.id === S1
        && !unit.form && !unit.def.diyFor && !unit.def.standInFor;
      if (auraGrid && (baseUp || check)) {
        if (regular) {
          installCheck(battle, unit, auraGrid, baseUp, check);
        } else installAura(battle, unit, {
          // ranked by the percentage it writes this refresh: two 奥尔佳 keep the stronger (S2 ×talent_scale, the elite check)
          key: 'alga:aura', value: (a, m) => Math.abs(num(m?.atkPct)),
          select: (a) => a.kind === 'op' && covers(unit, auraGrid, a),
          mods: () => {
            let pct = baseUp;
            if (check && eliteInRange(battle, unit)) pct += check;
            if (unit.skill?.active && unit.skill.id === S2) pct *= num(unit.skill.bb?.talent_scale, 1);
            return { atkPct: pct };
          },
        });
      }
      const preferElite = (targets, prof) => {
        const cands = battle.enemiesInKeys(unit.rangeKeys, unit, prof);
        for (const e of battle.blockedTargets(unit, prof)) if (!cands.includes(e)) cands.push(e);
        let best = null;
        for (const e of cands) {
          if (!isElite(e)) continue;
          if (!best || e.s.atk > best.s.atk + 1e-9 || (Math.abs(e.s.atk - best.s.atk) <= 1e-9 && e.id < best.id)) best = e;
        }
        return best ? [best] : targets;
      };
      if (regular) {
        // Both Skill_1 clips have events at frames 9 and 16. The first is already baked into the skill clip.
        const spec = unit.skill.spec;
        const drawAtWindup = targets => preferElite(targets, unit.profile);
        unit.skill.spec = { ...spec, attack: { ...spec.attack, drawAtWindup, meleeEvents: [16 / 30] } };
      }
      battle.on('beforeAttack', (ctx) => {
        if (ctx.attacker !== unit || ctx.profile?.meleeEvents) return;
        ctx.targets = preferElite(ctx.targets, ctx.profile || unit.profile);
      }, { owner: unit });
    },
  };
}

export default { char_4245_alga: alga };
