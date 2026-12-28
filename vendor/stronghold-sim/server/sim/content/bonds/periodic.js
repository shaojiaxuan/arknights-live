import { PrecisePeriodicTimer, fpFromFloat } from '../../periodicTimer.js';

// Register once per actual deployment. A move keeps the holder and its time;
// a fresh deployment discards all of the previous holder's timers.
export function watchBond(battle, unit, period, fn, firstDelay = 0) {
  const timer = new PrecisePeriodicTimer(fpFromFloat(period));
  timer.remaining = fpFromFloat(firstDelay);
  if (!unit._bondPolls) {
    unit._bondPolls = {
      entries: [],
      advance(preparing) {
        for (const entry of this.entries) {
          if (!unit.alive || !unit.deployed || unit._bondPolls !== this) break;
          if (entry.timer.advance()) battle._safe(() => entry.fn(unit, preparing), 'bondPeriod', unit);
        }
      },
    };
  }
  unit._bondPolls.entries.push({ timer, fn });
  return timer;
}

// A verified ordinary holder owns its periodic effects for this deployment.
// Late bench arrivals and borrowed forms continue through their existing paths.
export function regularHolders(battle, units) {
  return new Set(units.filter(u => u.kind === 'op' && u.commandReserveFor == null
    && u.def.charId && !u.def.standInFor && !u.def.diyFor && battle.data.raw.chess?.[u.def.id]?.charId === u.def.charId));
}

// AutoChessAssignBondStackCntToBB only short-circuits an unchanged nonzero count.
export function installLayerReaders(battle, units, read, key, mods, { checkDiff = true } = {}) {
  const holders = regularHolders(battle, units);
  battle.on('deploy', ({ unit, move }) => {
    if (move || !holders.has(unit) || !unit.alive || !unit.deployed || unit.s.flags.untargetable) return;
    let previous;
    watchBond(battle, unit, 0.3, () => {
      const layers = read();
      if (checkDiff && previous && previous === layers) return;
      previous = layers;
      battle.addBuff(unit, { key, mods: mods(layers) });
    });
  });
  return holders;
}
