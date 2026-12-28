// server/sim/battle/blocking.js — Battle methods: blocking: the contact rule (block radius, capacity, fenced tiles,
// 起飞), the blocked targets of a blocker, block release and the 隐匿 switch-off after a block ends.
// Installed on Battle.prototype by server/sim/Battle.js (a method container: never instantiated; `this` is the battle).

import { ROWS, COLS, BLOCK_RADIUS_SQ, STEALTH_RESTORE } from '../constants.js';
import { fpDiv, fpFromFloat, Q32_ONE, Q32_STEP } from '../periodicTimer.js';
import { canTargetEnemy, stealthOffKey } from '../targeting.js';

// An explicit refresh can establish a new contact between the very same units.
// Only a ground contact made by the opening poll has the verified release order.
const openingContacts = new WeakMap();

// CheckInBlockRange reads local map positions as floats, rounds each operation
// separately and accepts equality. Keep the unrounded distance for ranking.
const groundRadiusSq = Math.fround(BLOCK_RADIUS_SQ.ground);
function withinOpeningRange(e, o, c, r, d2) {
  if (o.kind === 'device') return d2 < BLOCK_RADIUS_SQ.device;
  if (!e._lockBlockerLife || e.motion !== 'WALK' || e.form || e.mem.ab || e.mem.carrier
    || e.unbalanceUntil !== -Infinity || o.kind !== 'op' || o._leftOpeningTile || o.x !== c || o.y !== r
    || o.form || o.trait.doll || o.trait.dollSwitching) return d2 < BLOCK_RADIUS_SQ.ground;
  const f = Math.fround;
  const dx = f(f(e.x) - c), dy = f(f(e.y) - r);
  return f(f(dx * dx) + f(dy * dy)) <= groundRadiusSq;
}

function rejectsBlock(f) {
  return f.unblockable || f.levitate || f.fear || f.sleep;
}

// An earlier read of e.s or e.isFlying can resolve pending max-HP changes before
// the enemy's update. Use the same ground and flag rules without touching its stats.
function acceptsGroundPoll(e) {
  const { flags } = e.readGroundBlockStats();
  return !rejectsBlock(flags) && (flags.groundbind || (e.motion !== 'FLY' && !flags.float));
}

function pollDistance(e, u) {
  const f = Math.fround;
  const dx = f(f(e.x) - f(u.x)), dy = f(f(e.y) - f(u.y));
  return f(f(dx * dx) + f(dy * dy));
}

const blockDuration = fpFromFloat(0.2);
const f32 = Math.fround;

// Character.BlockeeOffsetPosSet keeps BlockBalancer's offset. Only handle the
// unobstructed branch: a nearby stable destination needs a separate crowd solver.
function blockDestination(moves, u, e) {
  if (!e._groundBlockPosition || u.kind !== 'op' || !u.ground || u.x !== u.tileC || u.y !== u.tileR
    || u.form || u.trait.doll || e.form || e.mem.ab || e.mem.carrier || e.unbalanceUntil !== -Infinity) return null;
  const d2 = pollDistance(e, u);
  if (!(d2 < 0.25 && d2 > 0)) return null;
  const length = f32(Math.sqrt(d2));
  if (length <= f32(1e-5)) return null;
  const axis = (v, center) => f32(center + f32(f32(f32(v) - center) / length) * 0.5);
  const x = axis(e.x, u.x), y = axis(e.y, u.y);
  for (const other of u.blocking) {
    const stable = moves?.get(other) ?? other;
    if (pollDistance(stable, { x, y }) < f32(f32(0.1) * f32(0.1))) return null;
  }
  return { x, y, fromX: f32(e.x), fromY: f32(e.y), elapsed: 0 };
}

export class BattleBlocking {
  // BattleTweenMgr ticks before battle objects. A new contact starts at t=0.
  _tickBlockMoves() {
    const moves = this._blockMoves;
    for (const [e, m] of moves) {
      m.elapsed += Q32_STEP;
      if (e.alive) {
        const t = f32(fpDiv(Math.min(m.elapsed, blockDuration), blockDuration) / Q32_ONE);
        e.x = f32(m.fromX + f32(f32(m.x - m.fromX) * t));
        e.y = f32(m.fromY + f32(f32(m.y - m.fromY) * t));
      }
      if (!e.alive || m.elapsed >= blockDuration) moves.delete(e);
    }
  }

  // SearchBlockee / FilterWithVolume: one query per operator. Select the whole
  // batch before AddBlockee notifies content. A release cannot refill this batch.
  _pollOpeningBlocks(list, n) {
    const due = this.allyUnits.filter(u => {
      const poll = u._openingBlock;
      return poll && poll.deployment === u.deploySeq && u.ground && u.deployed && u.alive
        && (poll.updates + this.tickCount) % 3 === 0;
    });
    for (const u of due.sort((a, b) => a.deploySeq - b.deploySeq)) {
      const life = u._openingBlock.deployment, r = u.tileR, c = u.tileC;
      if (u.deploySeq !== life || this._occ[r * COLS + c] !== u || !u.alive || !u.deployed) continue;
      const candidates = [];
      for (let i = 0; i < n; i++) {
        const e = list[i];
        if (!e.alive || e.kind === 'device' || e.hidden || e.mem.carrier || e.blockedBy || !(life < e.deploySeq)) continue;
        const dx = e.x - c, dy = e.y - r;
        if (!withinOpeningRange(e, u, c, r, dx * dx + dy * dy) || !acceptsGroundPoll(e)) continue;
        if (this._blockerFor(u, e, e.blockWeight ?? 1, false, true)) candidates.push(e);
      }
      if (!candidates.length) continue;
      // Equal weights keep list order [ASSUMED]. Do not reorder the enemy update list.
      candidates.sort((a, b) => pollDistance(a, u) - pollDistance(b, u));
      let free = u.readGroundBlockStats().blockCnt;
      for (const e of u.blocking) free -= e.blockWeight ?? 1;
      for (const e of candidates) {
        if (this._endReq || u.deploySeq !== life || !u.deployed || !u.alive) break;
        const weight = e.blockWeight ?? 1;
        if (weight > free) continue;
        free -= weight;
        if (e.blockedBy || !e.alive || e.hidden || e.mem.carrier || !acceptsGroundPoll(e)
          || !this._blockerFor(u, e, weight, false, true)) continue;
        this._registerContact(u, e, true);
      }
    }
  }

  /**
   * Try to block enemy `e` where it stands. Returns true if it is (now) blocked. Official contact rule (constants.js
   * BLOCK_RADIUS, PRTS 游戏数据基础 §阻挡半径): the enemy's position within the blocker's block radius of the blocker's
   * centre (ground 0.7071 — the tile's circumscribed circle, reaching 0.21 tile into the side neighbours; air 0.8944;
   * devices 0.4472), and the blocker has free capacity for the enemy's block weight (and may block it at all: a unit on
   * a fenced tile blocks no ground enemy, _blockerFor). Regular opening operators poll for ground enemies on
   * object updates 1, 4, 7, ... before enemy actions. Other blockers check on every enemy update, moving or not.
   * Either can take over when a blocker is gone or capacity frees up — a stunned or frozen enemy too, an operator redeployed
   * onto it included (晕眩 / 冻结 hold no 不可阻挡: ai.js updateEnemy, GitHub #232). Simultaneous opening polls on
   * one board take deployment order. Otherwise the nearest wins [ASSUMED], ties go to the first in row-then-column
   * scan order. The air radius grows with the blocker's
   * 阻挡半径倍率 (PRTS 游戏数据基础 "飞行阻挡半径 = 0.8944 × 阻挡半径倍率"; mod `blockRadiusScale` = 倍率 − 1: 凯尔希·思衡托's
   * 遗尘守望 / S1, +0.23); ground blocking ignores it (PRTS 数值范围 "对地面阻挡的单位不生效"). Below 1.5 tiles the 3×3 scan
   * still finds every blocker.
   * Never blocked: an enemy holding 不可阻挡 (PRTS 异常效果 BLOCK_FREE 「无法阻挡/被阻挡，自动解除阻挡」) — the flag itself
   * (恐惧 / 诱导 carry it), 浮空, and 沉睡 (SLEEPING = 无法行动+无敌+不可阻挡: a sleeper takes no block slot, DESIGN §24.9);
   * once it wakes it is blocked again only by a blocker with room.
   */
  _checkBlock(e, pass = 'immediate') {
    if (e.blockedBy || e.hidden || !e.alive) return !!e.blockedBy;
    const opening = pass === 'opening';
    if (!opening && rejectsBlock(e.s.flags)) return false;
    const r0 = Math.round(e.y), c0 = Math.round(e.x);
    const w = e.blockWeight ?? 1;
    let u = null, bd = Infinity;
    const fly = !opening && e.isFlying;
    for (let r = r0 - 1; r <= r0 + 1; r++) {
      if (r < 0 || r >= ROWS) continue;
      for (let c = c0 - 1; c <= c0 + 1; c++) {
        // A diagonal tile centre is out of reach for ordinary tile-centred blockers.
        if (c < 0 || c >= COLS || (!fly && r !== r0 && c !== c0)) continue;
        const o = this._occ[r * COLS + c];
        if (!o || o.mem?.lethaniaPursuit) continue;
        // Explicit contact refreshes bypass the clock. An empty or disabled poll still
        // counts, so neither restored capacity nor a movement step triggers a retry.
        const poll = o._openingBlock;
        const timed = !fly && poll && poll.deployment === o.deploySeq && o.deploySeq < e.deploySeq;
        if (opening) {
          if (!timed || (poll.updates + this.tickCount) % 3 !== 0 || !o.ground) continue;
        } else if (pass === 'movement' && timed) continue;
        const d2 = (e.x - c) * (e.x - c) + (e.y - r) * (e.y - r);
        if (opening) {
          if (!withinOpeningRange(e, o, c, r, d2)) continue;
          if (!acceptsGroundPoll(e)) return false;
        }
        if (!this._blockerFor(o, e, w, fly, opening)) continue;
        if (!opening) {
          const k = fly ? 1 + (o.s.blockRadiusScale || 0) : 1;
          const r2 = o.kind === 'device' ? BLOCK_RADIUS_SQ.device : fly ? BLOCK_RADIUS_SQ.fly * k * k : BLOCK_RADIUS_SQ.ground;
          if (!(d2 < r2)) continue;
        }
        // Each initial operator registers a block during its own update. A later operator
        // sees that enemy already claimed. Keep the existing order among different enemies.
        const preferred = opening && u && o.ownerId === u.ownerId ? o.deploySeq < u.deploySeq : d2 < bd;
        if (preferred) { u = o; bd = d2; }
      }
    }
    // Continuous Leithania pursuers do not occupy `_occ`; scan their entity list by actual coordinates so multiple
    // summons may share a deployment tile without hiding one another from blocking. Only in a battle that has had a
    // pursuer (`_lethaniaPursuers`, set where the mark is given): elsewhere the scan would cost every enemy every tick.
    if (!opening && this._lethaniaPursuers) for (const o of this.allyUnits) {
      if (!o.mem?.lethaniaPursuit || o.kind !== 'token' || !o.alive || !o.deployed) continue;
      if (!this._blockerFor(o, e, w, fly)) continue;
      const d2 = (e.x - o.x) * (e.x - o.x) + (e.y - o.y) * (e.y - o.y);
      const k = fly ? 1 + (o.s.blockRadiusScale || 0) : 1;
      const r2 = fly ? BLOCK_RADIUS_SQ.fly * k * k : BLOCK_RADIUS_SQ.ground;
      if (d2 < r2 && d2 < bd) { u = o; bd = d2; }
    }
    if (!u) return false;
    this._registerContact(u, e, opening);
    return true;
  }

  _registerContact(u, e, opening) {
    const move = blockDestination(this._blockMoves, u, e);
    this._blockMoves?.delete(e);
    e.blockedBy = u;
    u.blocking.push(e);
    // The spawn flag identifies the inspected regular-wave ground templates
    // even when idle. A runtime child may share the template and inTotal flag.
    if (opening && e._lockBlockerLife) openingContacts.set(e, u._openingBlock);
    e.moving = false;
    if (move) (this._blockMoves ??= new Map()).set(e, move);
    if (this._hooks.blocked) this.emit('blocked', { blocker: u, enemy: e });
  }

  /**
   * The enemies ally `u` blocks that it may target with `profile` — always selectable by their blocker, inside its range
   * or not, whatever its facing ("可以选择且优先选择阻挡单位", PRTS 选择器; ai.js acquireTargets, the skills' DEFAULT
   * trigger). That holds for a ranged operator on a melee tile too: the user's rule after playtest #6, "阻挡了就一定要能
   * 打到" — whatever blocks an enemy can hit it, where it stands (DESIGN §20; it replaces the playtest #5 QA's melee-only
   * restriction). Only for attacks that hit enemies: a heal
   * attack never asks — it keeps selecting injured allies while its unit blocks (PRTS 卫戍协议/帮助 "对于医疗干员
   * （咒愈师分支除外），攻击目标为需要治疗的单位"; PRTS 选择器 adds only the blocked units its side can pick).
   */
  blockedTargets(u, profile) {
    const out = [];
    if (!u || !u.blocking || !u.blocking.length) return out;
    for (const e of u.blocking) if (e.blockedBy === u && canTargetEnemy(u, e, profile)) out.push(e);
    return out;
  }

  /**
   * Can ally/device `u` block enemy `e` (block weight `w`) right now — everything but the contact distance. A unit on a
   * tile ground units cannot pass blocks no ground enemy: the fenced tiles (围墙 tile_fence_bound / 围栏 tile_fence —
   * low ground, deployable, passable to flyers only) — PRTS 围墙 / 围栏 地形机制 "部署在其中的单位，若当前阻挡类型为'地面
   * 阻挡'则无法阻挡敌人". The gate reads the tile's ground passability; on the stages the fenced tiles are the only low
   * tiles ground units cannot pass. Air blocking (blockFly against flyers) stays [ASSUMED: PRTS restricts the rule to
   * 地面阻挡]. Nothing walks onto such a tile, so it matters for an enemy pushed or pulled against the fence
   * (Battle.displace stops it at the tile edge, 0.5 from the fenced unit — inside the ground block radius). An airborne
   * unit (起飞, flag `liftoff`: "不阻挡地面敌人…可以阻挡飞行敌人") blocks flyers only.
   */
  _blockerFor(u, e, w, fly = e.isFlying, opening = false) {
    // flag `noNewBlock`: a unit that takes no new enemy by contact — it blocks only those content hands it (酒神's 迷狂牢笼,
    // PRTS "只在生成/刷新时判定阻挡新的敌人"); the blocks it holds go on as usual
    if (!u.alive || !u.deployed || u.hidden) return false;
    const us = opening ? u.readGroundBlockStats() : u.s;
    if (us.flags.noBlock || us.flags.sleep || us.flags.noNewBlock) return false;
    if (fly && !(us.flags.blockFly || (u.profile && u.profile.blockFly))) return false;
    // ground enemies: only a ground unit that has not taken off (起飞 "不阻挡地面敌人": flag `liftoff`), standing on a tile
    // ground units can pass (not a fenced 围墙 / 围栏 tile)
    if (!fly && (!u.ground || us.flags.liftoff || this.grid.tile(u.tileR, u.tileC).pass !== 'ALL')) return false;
    const cap = us.blockCnt;
    if (cap <= 0) return false;
    let used = 0;
    const held = u.blocking;
    for (let i = 0; i < held.length; i++) used += held[i].blockWeight ?? 1;
    return used + w <= cap;
  }

  // BlockManager checks the total volume on the attribute change, before a
  // later enemy can start another attack. Existing swings keep their targets.
  _releaseOpeningExcess(u, before) {
    const poll = u._openingBlock, held = u.blocking;
    // [ASSUMED] An unblocked hook can restore capacity, replace the deployment
    // or release other contacts. Recheck the survivors after each notification.
    for (let n = held.length; n > 0 && held.length; n--) {
      if (u.blocking !== held || held.length > n || u.deploySeq !== poll.deployment || u._leftOpeningTile
        || !u.alive || !u.deployed || u.hidden || !u.ground || u.form || u.trait.doll || u.trait.dollSwitching) return;
      const { blockCnt, flags } = u.readGroundBlockStats();
      if (blockCnt >= before || flags.noBlock || flags.noNewBlock || flags.liftoff || flags.sleep) return;
      let used = 0;
      for (const e of held) {
        // Leave mixed, special and airborne groups to the ordinary ally pass.
        // Stealth restoration has its own timer and must not tick early.
        if (openingContacts.get(e) !== poll || e.blockedBy !== u || !e.alive || e.hidden || e.motion !== 'WALK'
          || e.mem.ab || e.form || e.mem.carrier) return;
        const f = e.readGroundBlockStats().flags;
        if (rejectsBlock(f) || f.float || f.stealth) return;
        used += e.blockWeight ?? 1;
      }
      if (used <= blockCnt) return;
      const last = held.pop();
      last.blockedBy = null;
      this._blockEnded(last, u, false); // stealth was checked without resolving pending HP changes
    }
  }

  _unblock(e) {
    const bl = e.blockedBy;
    if (!bl) return;
    // Enemy.ReleaseFromBlocker kills without completing. BlockManager clearing
    // its own list only unregisters the enemy and leaves its tween running.
    this._blockMoves?.delete(e);
    const i = bl.blocking.indexOf(e);
    if (i >= 0) bl.blocking.splice(i, 1);
    e.blockedBy = null;
    this._blockEnded(e, bl);
  }

  /** Release every enemy blocked by ally `u` (death, retreat, block count drop, substitution…). */
  releaseBlocked(u) {
    if (!u || !u.blocking || !u.blocking.length) return;
    const was = u.blocking;
    u.blocking = [];
    for (const e of was) if (e.blockedBy === u) { e.blockedBy = null; this._blockEnded(e, u); }
  }

  /**
   * A block on enemy `e` by `blocker` just ended — every release goes through here (`_unblock`: displacement, hiding,
   * the enemy's removal; `releaseBlocked`: the blocker's death, retreat or substitution; ai.js enforceBlockCapacity: a
   * block count drop), with `e.blockedBy` already cleared and `e` already out of `blocker.blocking`. It switches the
   * enemy's 隐匿 off for its restore time (`_stealthSwitch`) and emits 'unblocked' `{ blocker, enemy }`, in the phase
   * that ended the block — before the allies' attacks of that tick — so an effect that lasts while the block does
   * (畸变恶性瘤's attack speed ×0.2 on its blocker, DESIGN §37.514) ends before the blocker's next swing samples its
   * attack interval.
   */
  _blockEnded(e, blocker, checkStealth = true) {
    if (e._openingMotion) e._openingMotion = null;
    openingContacts.delete(e);
    if (checkStealth) this._stealthSwitch(e);
    if (this._hooks.unblocked) this.emit('unblocked', { blocker, enemy: e });
  }

  /**
   * A block on enemy `e` just ended (`_blockEnded`). Each 隐匿 source it holds stays switched off for its restore time — PRTS 作战机制 §隐匿 "对于
   * 绝大部分可隐匿的敌人而言，在被我方单位阻挡后会解除隐匿，不被阻挡的3秒后重新进入隐匿" (STEALTH_RESTORE), or the source's
   * own "（解除阻挡N秒后恢复）" (buff `data.stealthRestore`, content/enemies/helpers.js STEALTH_RESTORE_BY_KEY: 0 s / 1 s on some enemy pages) — as a
   * `stealthOff` buff per source; meanwhile it is targetable, operator splash reaches it and it is drawn solid
   * (targeting.js enemyStealthed). A new block inside the window lifts it again and its end restarts the window. Our
   * operators' 隐匿 / 迷彩 are never lifted by blocking (only enemies get here).
   */
  _stealthSwitch(e) {
    if (!e || e.side !== 'enemy' || !e.alive || !e.s.flags.stealth) return;
    for (const b of e.buffs.slice()) {
      if (!b.flags || !b.flags.stealth) continue;
      const t = Number.isFinite(b.data?.stealthRestore) ? b.data.stealthRestore : STEALTH_RESTORE;
      if (t > 0) this.addBuff(e, { key: stealthOffKey(b.key), duration: t, flags: { stealthOff: true } });
    }
  }
}
