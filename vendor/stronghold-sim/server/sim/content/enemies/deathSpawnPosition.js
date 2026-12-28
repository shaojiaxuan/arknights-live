// Scheduled death summons draw column then row on resumption. The passable
// tile selection (if required) happens earlier, at the time of the death.
import { roundHalfEven } from '../../detmath.js';
import { fpDiv, fpFromFloat, fpMul, Q32_ONE, Q32_STEP } from '../../periodicTimer.js';
import { spawnChildren } from './helpers.js';

// Only the matching DeadSpawn pairs have a verified zero-delay BORN state.
const BORN_CHILD = new Map([
  ['enemy_1195_sfyin', 'enemy_1196_msfyin'],
  ['enemy_1195_sfyin_2', 'enemy_1196_msfyin_2'],
  ['enemy_1197_sfshu', 'enemy_1198_msfshu'],
  ['enemy_1197_sfshu_2', 'enemy_1198_msfshu_2'],
  ['enemy_1199_sfjin', 'enemy_1200_msfjin'],
  ['enemy_1209_sfden', 'enemy_1210_msfden'],
]);

export function scheduleDeathChild(b, host, key, pos, route, seconds, bound) {
  const waits = Math.max(1, roundHalfEven(fpDiv(fpFromFloat(seconds), Q32_STEP) / Q32_ONE));
  b._scheduleSummon(waits, () => {
    const landing = deathSpawnPosition(b, pos, route, bound);
    const [child] = spawnChildren(b, host, key, 1, { pos: landing, route });
    if (!child?.alive || child.def.raw !== b.data.raw.enemies?.[key]) return;
    // Summons resume after the object pass. Even a zero wait uses one BORN update.
    if (BORN_CHILD.get(host.defId) === key) {
      child.bornUntilTick = b.tickCount + 1;
      child._openingMotion = { tick: child.bornUntilTick + 1, x: child.x, y: child.y, point: null, target: 0, speed: 0 };
    }
  });
}

function offset(coord, draw, radius) {
  const center = Math.trunc(Math.fround(coord) * Q32_ONE);
  const roll = fpFromFloat(draw);
  const delta = radius === Q32_ONE / 2 ? roll : fpMul(roll, radius * 2);
  return Math.fround((center + delta - radius) / Q32_ONE);
}

// The map stores x=column, y=row. Check the destination flow field, independent
// of the inherited checkpoint cursor. On failure keep both original coordinates.
export function deathSpawnPosition(b, pos, route, bound = 0.5) {
  const radius = fpFromFloat(bound);
  const x = offset(pos[1], b.rng(), radius);
  const y = offset(pos[0], b.rng(), radius);
  const c = roundHalfEven(x), r = roundHalfEven(y);
  const g = b.grid;
  if (!g.inRect(r, c) || !route.end) return pos;
  const field = g.flowField(route.end[0], route.end[1]);
  return field.dist[g.key(r, c)] >= 0 ? [y, x] : pos;
}
