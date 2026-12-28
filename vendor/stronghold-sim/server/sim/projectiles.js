// server/sim/projectiles.js — projectile flight & impact (DESIGN §5.4 addProjectile).
//
// A projectile homes on `target` (a unit) or flies to a fixed point `to` ({x,y}). On arrival `onHit(ctx)` runs
// with ctx = { battle, projectile, target (null if it died / point shot), x, y }. When a homing target dies
// mid-flight the projectile fizzles, unless `hitDead: true` (then it lands at the last known position). `life` (s) instead of `speed`:
// it lands that long after it was made, whatever the distance (the client's projectiles that do not fly: 银灰's blades, §37.558).
// It first moves in the tick after the one it was made in, as the client's do.

import { FIXED_STEP, TICK, PROJECTILE_SPEED } from './constants.js';
import { hypot } from './detmath.js';

let seq = 0;
const fin = (v, d) => (typeof v === 'number' && Number.isFinite(v) ? v : d);

// AdvancedMovement checks the remaining distance after moving. The sim supplies
// planar map positions only. Muzzle offsets and height are not available here.
const f = Math.fround;
const reachSq = f(f(0.1) * f(0.1));
const lengthSq = (x, y) => f(f(x * x) + f(y * y));
function advanceTrace(p, dt) {
  const dx = f(f(p.tx) - f(p.x)), dy = f(f(p.ty) - f(p.y));
  const distance = f(Math.sqrt(lengthSq(dx, dy)));
  const speed = f(p.speed), step = dt === TICK ? FIXED_STEP : f(dt);
  if (distance <= f(speed * step)) {
    p.x = p.tx; p.y = p.ty;
    return true;
  }
  p.x = f(f(p.x) + f(f(f(dx / distance) * step) * speed));
  p.y = f(f(p.y) + f(f(f(dy / distance) * step) * speed));
  const rx = f(f(p.tx) - p.x), ry = f(f(p.ty) - p.y);
  return lengthSq(rx, ry) <= reachSq;
}

export class ProjectileSystem {
  constructor(battle) {
    this.battle = battle;
    /** @type {object[]} */
    this.list = [];
  }

  add(p) {
    const from = p.from || { x: 0, y: 0 };
    // non-finite coordinates would never "arrive" (NaN distance) and leak the projectile for maxAge
    const fx = fin(from.x, 0), fy = fin(from.y, 0);
    const target = p.target && typeof p.target === 'object' ? p.target : null;
    const visual = p.visual ?? 'arrow';
    const speedChangeable = p.speedChangeable ?? (visual !== 'none' && visual !== '');
    const proj = {
      id: ++seq,
      x: fx,
      y: fy,
      target,
      // the target "life" it was fired at: an op that dies and is redeployed mid-flight is a new target (fizzle)
      tseq: target ? target.deploySeq : 0,
      tx: fin(p.to ? p.to.x : (target ? target.x : fx), fx),
      ty: fin(p.to ? p.to.y : (target ? target.y : fy), fy),
      speed: Number.isFinite(p.speed) && p.speed >= 0 ? p.speed : PROJECTILE_SPEED,
      life: p.life > 0 ? p.life : 0,
      regularTrace: !!p.regularTrace,
      made: this.battle.tickCount ?? -1,
      onHit: p.onHit ?? null,
      visual,
      speedChangeable,
      // PRTS 弹道: automatic removal follows speed-change eligibility, normally visible VFX.
      removable: p.removable ?? speedChangeable,
      source: p.source ?? (p.from && p.from.id != null ? p.from : null),
      hitDead: !!p.hitDead,
      data: p.data ?? null,
      age: 0,
      maxAge: p.maxAge > 0 ? p.maxAge : 10,
    };
    this.list.push(proj);
    return proj;
  }

  update(dt) {
    if (!this.list.length) return;
    const keep = [];
    const arrived = [];
    const moving = this.list;
    this.list = []; // flight hooks may spawn projectiles; those start moving on the next update.
    for (const p of moving) {
      if (p.made === this.battle.tickCount) { keep.push(p); continue; }
      p.age += dt;
      // Stationary effects expire in queue order and cannot be intercepted.
      if (p.stationarySteps) {
        if (--p.stationarySteps === 0) arrived.push(p);
        else keep.push(p);
        continue;
      }
      if (p.target) {
        if (p.target.alive && !p.target.hidden && p.target.deploySeq === p.tseq) { p.tx = fin(p.target.x, p.tx); p.ty = fin(p.target.y, p.ty); }
        else if (!p.hitDead) continue; // fizzle
        else p.target = null;
      }
      let lands;
      if (p.regularTrace && !p.life && p.age < p.maxAge) {
        lands = advanceTrace(p, dt);
      } else {
        const dx = p.tx - p.x, dy = p.ty - p.y;
        const d = hypot(dx, dy);
        const step = p.life > 0 ? d * Math.min(1, dt / Math.max(dt, p.life - p.age + dt)) : p.speed * dt;
        lands = (p.life > 0 ? p.age >= p.life - 1e-5 : d <= step) || p.age >= p.maxAge;
        if (lands) {
          p.x = p.tx; p.y = p.ty;
        } else {
          p.x += (dx / d) * step;
          p.y += (dy / d) * step;
        }
      }
      if (this.battle._hooks.projectileStep) {
        const ctx = { projectile: p, cancel: false };
        this.battle.emit('projectileStep', ctx);
        if (ctx.cancel) continue;
      }
      if (lands) arrived.push(p);
      else keep.push(p);
    }
    this.list = keep.concat(this.list);
    for (const p of arrived) {
      if (!p.onHit) continue;
      const t = p.target && p.target.alive && p.target.deploySeq === p.tseq ? p.target : null;
      this.battle._safe(() => p.onHit({ battle: this.battle, projectile: p, target: t, x: p.x, y: p.y }), 'projectile.onHit', p.source);
    }
  }

  clear() { this.list = []; }
}
