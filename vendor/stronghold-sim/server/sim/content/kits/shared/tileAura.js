import { up } from './tier1.js';
import { bstate } from './tier6.js';

// Each recipient holds just the strongest source. Recompute after field changes (including
// nested withdrawals) and reconcile direction or selector changes at the end of the step.
export function trackTileAura(battle, unit, key, value, targets, mods) {
  const sources = bstate(battle)['tileAura:' + key] ??= new Map();
  if (!sources.size) {
    const refresh = () => {
      const best = new Map();
      for (const [source, entry] of sources) {
        if (!up(source)) continue;
        for (const a of entry.targets()) {
          if (!best.has(a) || best.get(a).value < entry.value) best.set(a, entry);
        }
      }
      for (const a of battle.allyUnits) {
        const held = a.findBuff(key), winner = best.get(a);
        if (!winner) {
          if (held && sources.has(held.source)) battle.removeBuff(a, held);
        } else if (winner.value > 0 && held?.source !== winner.source) {
          battle.addBuff(a, { key, source: winner.source, mods: winner.mods, tags: ['talent', 'aura'] });
        }
      }
    };
    for (const event of ['deploy', 'relocate', 'death']) {
      battle.on(event, c => { if (c.unit.side === 'ally') refresh(); }, { priority: -1000 });
    }
    battle.on('tick', refresh);
  }
  sources.set(unit, { source: unit, value, targets, mods });
}
