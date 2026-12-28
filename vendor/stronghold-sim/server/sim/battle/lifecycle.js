// server/sim/battle/lifecycle.js — Battle methods: lifecycle: start (the battle-start deployment: by column, operators
// then summons; 联防 forced exits; `battleStart`), step (the tick order of the Battle.js header), the end checks, timeout
// / forced / cleared finishes and the BattleResult.
// Installed on Battle.prototype by server/sim/Battle.js (a method container: never instantiated; `this` is the battle).

import { bodyInRange } from '../body.js';
import { FORCED_EXIT, MAX_BATTLE_TIME } from '../constants.js';
import { initOpeningSearch, noteAttackCommit, updateAlly, updateEnemy } from '../ai.js';
import { PrecisePeriodicTimer, fpFromFloat } from '../periodicTimer.js';
import { deploymentClock, regulationWave } from './waveTiming.js';

// Tick zero is the first DP update. After the opening half-second and the main coroutine's
// yield, AutoChessBattleTrigger waits another 0.2 s before its first scan at tick 21.
const FIRST_MANUAL_SCAN = 21;
const MANUAL_SCAN_PERIOD = 6;

// One scan for one player. Stop on the first success, even if later operators still have checks to skip.
function checkManualPlayer(battle, list) {
  for (const u of list) {
    if (battle._endReq) return;
    if (!u.alive || !u.deployed || !(u.skill?.usesManualChecks || u.skill?.usesDamageRangeCheck)) continue;
    if (battle._safe(() => u.skill.checkManualSkill(), 'checkManualSkill', u)) break;
  }
}

// The per-board coroutine outlives the preparation window. A failed attempt
// consumes its slot but only a successful deployment starts the next wait.
function advanceOpeningLane(battle, lane, tick) {
  if (tick < lane.next) return;
  while (lane.index < lane.queue.length && !battle._endReq) { // loop-cap: consume one board slot per attempt
    const u = lane.queue[lane.index++];
    if (u.deferDeploy || u.removed || u.deploySeq) continue;
    const opening = {};
    if (!battle._safe(() => battle._deploy(u, { initial: true, opening }), 'initialDeploy', u)) continue;
    lane.next = tick + lane.gap;
    if (u.kind === 'op') {
      // Negative offsets make the first object pass after a late placement poll one.
      const updates = lane.updates - tick;
      u._openingBlock = { deployment: opening.deployment, updates };
      initOpeningSearch(u, opening.deployment, updates);
    }
    return { u, opening };
  }
}

function resumeOpening(battle) {
  const lanes = battle._openingLanes;
  for (const lane of lanes) {
    const entry = advanceOpeningLane(battle, lane, lane.updates + 1 + battle.tickCount);
    const skill = entry?.u.skill, mode = skill?._openingMode;
    if (mode && !mode.onLocate && !mode.attached) {
      // Resume after the next object pass, not at the end of the placement tick.
      battle._coroTasks.attachments ??= [];
      battle._coroTasks.attachments.push({ skill, mode });
    }
  }
  if (lanes.every(lane => lane.index >= lane.queue.length)) battle._openingLanes = null;
}

// Existing objects update before the deployment coroutine resumes. Later operators' hooks
// must not affect earlier ticks. Advance opening attack modes, talents, natural SP, bond timers and block polling only.
// Leave the battle clock, other effect durations, attacks, DP and wave actions at their origin.
function deployOpening(battle, lists) {
  const lanes = lists.map((list) => ({
    // Command reserves come from the hand. Deferred summons still occupy board tiles.
    ...deploymentClock(battle.round, list.filter(u => u.commandReserveFor == null).length), index: 0, next: 0,
    queue: [...list.filter((u) => u.kind === 'op'), ...list.filter((u) => u.kind === 'token')],
  }));
  const recovering = [], modes = [], holders = [];
  const updates = lanes[0]?.updates ?? 0;
  for (let tick = 0; tick <= updates; tick++) {
    for (const u of holders) {
      const solo = u._lateSolo;
      u._bondPolls?.advance(true);
      if (solo && solo === u._lateSolo) battle._safe(solo, 'lateSolo', u);
    }
    for (const skill of modes) skill._tickOpening(true);
    for (const { u, opening } of recovering) {
      if (u.alive && u.deployed && u.deploySeq === opening.deployment) {
        battle._safe(() => u.skill.recoverTimeSp(battle.dt, opening), 'deploymentSp', u);
      }
    }
    // A cast started by the deployment coroutine resumes after the next object pass.
    for (const skill of modes) skill._attachOpeningMode();
    for (const lane of lanes) {
      const entry = advanceOpeningLane(battle, lane, tick);
      if (!entry) continue;
      const { u } = entry;
      if (u._bondPolls || u._lateSolo) holders.push(u);
      if (u.skill?._openingMode || u.skill?._openingAspd) modes.push(u.skill);
      if (u.kind === 'op' && u.skill?.spType === 'time' && !Number.isFinite(u.carry?.sp)) {
        recovering.push(entry);
      }
    }
    // Locate starts in this object pass, after the existing deployment coroutine was queued.
    for (const skill of modes) skill._attachOpeningMode(true);
  }
  const pending = lanes.filter(lane => lane.index < lane.queue.length);
  if (pending.length) battle._openingLanes = pending;
  // A piece outside the preparation window has not had its first update yet.
  for (const skill of modes) if (skill._openingMode && !skill._openingMode.onLocate && !skill._openingMode.attached) {
    battle.on('tick', () => skill._attachOpeningMode(), { once: true });
  }
}

function coroutineTasks(battle) {
  return battle._coroTasks ??= { seq: 0, wave: null, triggers: null, ready: [], collecting: false };
}

export class BattleLifecycle {
  _scheduleSummon(remaining, summon) {
    const tasks = coroutineTasks(this);
    tasks.ready.push({ order: ++tasks.seq, remaining, summon });
  }

  _isAutoTriggerTick() {
    return this.tickCount >= FIRST_MANUAL_SCAN && (this.tickCount - FIRST_MANUAL_SCAN) % MANUAL_SCAN_PERIOD === 0;
  }

  // A successful hand switch appends the new operator to that player's manual checks.
  // Replace the list so a skill that caused the switch can finish its current scan.
  _replaceManualOperator(outgoing, incoming) {
    if (!this._operationOrder) return;
    const index = this._operationOrder.findIndex(list => list.includes(outgoing) && list.includes(incoming));
    if (index < 0) return;
    const remaining = this._operationOrder[index].filter(u => u !== outgoing && u !== incoming);
    this._operationOrder[index] = [...remaining, incoming];
  }

  start() {
    if (this.started) return;
    this.started = true;
    this._safe(() => this._spawnStageDevices(), 'stageDevices');
    // PRTS 卫戍协议/帮助 §作战阶段: "按从上到下>从左到右的顺序部署。优先部署干员，随后为召唤物（如果有）", noted "自卫戍协议：
    // 盟约 下半（2026/3/14）起，部署顺序由“从左到右>从下到上”更改为“从上到下>从左到右”" — a scanning order: down each column
    // (top first), the columns from left to right; act 1's along each row, the rows from the bottom. It is the order PRTS
    // gives the 阿戈尔 devour ("从最先部署（更靠左和靠上的）的【阿戈尔】干员开始", content/bonds/core.js egirOrder) and the one
    // act-2 videos show. Per player the operators, left column first, top to bottom within a column (the mirrored right
    // boss side from its own left, i.e. the highest field column — PRTS "部署顺序…左右镜像", research 01 §4.3), then the
    // summon pieces in the same order. Until 0.1.3 the top row came first (row-major). [ASSUMED] On a shared field (联防,
    // boss) the players' fields deploy at the same time (PRTS: one unit after another with a fixed delay, from the battle
    // start), so the i-th operators of all players come in together (in `players` order), then the summons likewise
    const seq0 = this._deploySeq;
    const rowBottomUp = this.data.raw?.config?.version?.rules?.deployOrder === 'rowBottomUp';
    const lists = this.players.map((ps) => ps.units.filter((u) => u.kind === 'op' || u.kind === 'token').slice().sort((a, b) => {
      const col = ps.mirror ? b.homeC - a.homeC : a.homeC - b.homeC;
      return (rowBottomUp ? a.homeR - b.homeR || col : col || b.homeR - a.homeR) || a.id - b.id;
    }));
    const regulation = regulationWave(this);
    this._regulationDp = regulation;
    this._regulationHpRegen = regulation;
    this._regulationBuffTime = regulation;
    this._regulationRedeploy = regulation;
    if (regulation) {
      const rate = this.flags.dpPerSec;
      const period = rate > 0 ? fpFromFloat(1 / Math.fround(rate)) : 0;
      for (const ps of this.players) {
        ps.dpTimer = new PrecisePeriodicTimer(period);
        ps._dpRate = rate;
      }
      coroutineTasks(this);
      // Ordinary retreats, moves and redeploys keep board order. Hand reserves wait off field until switched in.
      this._operationOrder = lists.map((list) => list.filter((u) => u.kind === 'op'));
      for (const list of this._operationOrder) for (const u of list) u.manualChecks = true;
    } else if (this.kind === 'normal' && this.modeId === 'mode_single_18'
      && this.data.raw?.config?.version?.id === 'act3autochess@V3_1_1'
      && Number.isInteger(this.round) && this.round >= 1 && this.round <= 13) {
      // Preserve the solo deployment and SP clocks. Only verified loadouts join this scan.
      this._soloManualOrder = lists.map(list => list.filter(u => u.kind === 'op'));
    }
    // a summon piece flagged `deferDeploy` by content (one its owner's loadout does not make — 赫默 on S1 with a drone
    // piece —, or a skill's summon when shared/constants.js SKILL_SUMMON_START_DEPLOY is off: content/tokens.js
    // dockSkillSummons) stays off the field, its tile reserved (isReservedTile), until content deploys it
    // (_startDeploying: a board piece content brings in during this deployment — a tactician's 流形 / 狼群 comes with
    // its owner's deploy — takes its 联防 carry on that first deployment too)
    this._startDeploying = true;
    if (regulation) deployOpening(this, lists);
    else for (const kind of ['op', 'token']) {
      const per = lists.map((l) => l.filter((u) => u.kind === kind && !u.deferDeploy));
      const n = Math.max(0, ...per.map((l) => l.length));
      for (let i = 0; i < n; i++) for (const l of per) if (l[i]) this._safe(() => this._deploy(l[i], { initial: true }), 'initialDeploy', l[i]);
    }
    this._startDeploying = false;
    // 仇恨 (targeting.js sortAllyTargets: the later deployed is attacked first): every summon that came in during the
    // initial deployment — also one an operator's deploy brought along (a tactician's 援军, a start-of-battle summon)
    // — ranks after all the operators (of every player on the field [ASSUMED]), in the order it came
    const summons = this.allyUnits.filter((u) => u.kind === 'token' && u.alive && u.deployed && u.deploySeq > seq0).sort((a, b) => a.deploySeq - b.deploySeq);
    for (const t of summons) t.aggroSeq = ++this._deploySeq;
    // 联防 (PRTS 卫戍协议/帮助 "部署完成后…上一阶段为退场状态的干员强制退场"): an operator knocked out at the end of its
    // own combat is withdrawn right after the deployment — down on its tile, its redeploy timer starting now (re-read
    // after battleStart below; DESIGN §5.5). Its HP ratio is the end-of-phase one (0, as after kill()) until it
    // redeploys at full HP.
    for (const u of this.allyUnits) {
      if (u.kind === 'op' && u.alive && u.carry && u.carry.down === true) {
        this._safe(() => { u.hp = 0; this.retreat(u, { reason: FORCED_EXIT }); }, 'forcedExit', u);
      }
    }
    this.emit('battleStart', {});
    // Preparation polls can only be advanced as empty if there was no target.
    // Include stage objects installed by battleStart, before the first wave.
    if (regulation && (this.enemies.length || this._allyTargets?.size)) {
      for (const u of this.allyUnits) {
        if (!u._openingSearch || u._openingBlock.updates <= 31) continue;
        if (this.enemies.some(e => e.alive && !e.hidden && bodyInRange(e, u.rangeKeySet))
          || this.allyTargetsInKeys(u.rangeKeys, u).length) u._openingSearch = null;
      }
    }
    // 联防 restores the previous phase's state after all opening effects have established the new stats. In
    // particular, Egir rebuilds devour attributes without charging carried targets for its opening damage again.
    // Keep fractional HP: a legal survivor below 1% (or below 1 HP after max-HP changes) must not be healed by carry.
    if (this.kind === 'unite') for (const u of this.allyUnits) {
      const cs = u.carry;
      if (!cs || cs.down || !u.alive || !u.deployed || u.deploySeq <= seq0) continue;
      if (u.kind === 'op' && Number.isFinite(cs.hpPct) && cs.hpPct > 0) u.hp = u.s.maxHp * Math.min(1, cs.hpPct);
      if (Number.isFinite(cs.sp) && u.skill) u.skill.setSpTotal(cs.sp);
    }
    // redeploy-time effects that start with the battle (机变 征召 "所有干员的再部署时间-50%", added by a battleStart
    // handler) cover the operators forced out above too: their timer is re-read with them, as a later knock-out's is
    for (const u of this.allyUnits) {
      if (u.kind !== 'op' || u.alive || u.removed || u.removeReason !== FORCED_EXIT) continue;
      u.respawnAt = u.deathAt + Math.max(0, u.base.respawnTime * u.persist.redeployMul * u.s.redeployMul);
    }
  }

  step() {
    if (this.finished || this._stepping) return; // re-entrant step() from a hook is a no-op
    // forceEnd() requested while stepping (content hook, repeated engine errors) is deferred to the end of the
    // current phase: the remaining phases are skipped and the result is built once, so nothing mutates it later.
    this._stepping = true;
    try {
      if (!this.started) this._phase('start', () => this.start());
      const dt = this.dt;
      if (this._blockMoves?.size) this._phase('blockMoves', () => this._tickBlockMoves());
      this._phase('scheduled', () => this._runScheduled());
      if (!this._waveAfterObjects) this._phase('spawns', () => this._processSpawns());
      this._phase('dp', () => {
        if (this._regulationDp) {
          const rate = this.flags.dpPerSec;
          for (const ps of this.players) {
            if (!ps.dpTimer || ps._dpRate !== rate) {
              const period = rate > 0 ? fpFromFloat(1 / Math.fround(rate)) : 0;
              if (!ps.dpTimer) ps.dpTimer = new PrecisePeriodicTimer(period);
              else ps.dpTimer.setPeriodKeepProgress(period);
              ps._dpRate = rate;
            }
            if (ps.dp >= this.flags.dpMax || !ps.dpTimer.valid) continue;
            const gain = ps.dpTimer.advance();
            if (gain > 0) {
              ps.dp = Math.min(this.flags.dpMax, ps.dp + gain);
              if (ps.dp >= this.flags.dpMax) ps.dpTimer.reset(ps.dpTimer.period, true);
            }
          }
        } else {
          for (const ps of this.players) ps.dp = Math.min(this.flags.dpMax, ps.dp + this.flags.dpPerSec * dt);
        }
      });
      if (this._regulationRedeploy) this._phase('deck', () => this._tickRespawnCards());
      this._phase('buffs', () => this._tickBuffs(dt));
      // Allies whose attack comes off cooldown this tick keep the target they have now, before enemies move.
      this._phase('attackCommit', () => noteAttackCommit(this, dt));
      this._phase('enemies', () => {
        // enemies spawned by hooks during this loop start moving next tick (a leak hook that spawns an enemy which
        // leaks at once would otherwise loop forever inside a single tick)
        const list = this.enemies, n = list.length;
        // Opening operators check contact before later enemies attack or move. Keep the
        // same snapshot for both passes, including when a block callback spawns an enemy.
        if (this._operationOrder?.length === 1) {
          try { this._pollOpeningBlocks(list, n); } catch (err) { this._internalError('openingBlock', err); }
        } else if (this._operationOrder) for (let i = 0; i < n && !this._endReq; i++) {
          const e = list[i];
          if (!e.alive || e.kind === 'device' || e.blockedBy || e.hidden || e.mem.carrier) continue;
          try { this._checkBlock(e, 'opening'); } catch (err) { this._internalError('openingBlock', err); }
        }
        for (let i = 0; i < n && !this._endReq; i++) {
          const e = list[i];
          if (!e.alive || e.kind === 'device') continue; // fixed hostile stage devices also live outside the road rect
          try { updateEnemy(this, e, dt); } catch (err) { this._internalError('updateEnemy', err); }
          this._clampPos(e);
        }
      });
      this._compactEnemies();
      this._phase('enemyIndex', () => this._buildEnemyIndex());
      this._phase('allies', () => {
        if (this._coroTasks) this._coroTasks.collecting = true;
        try {
          const list = this.allyUnits;
          for (let i = 0; i < list.length && !this._endReq; i++) {
            const u = list[i];
            if (!u.alive || !u.deployed) continue;
            try {
              if (u.skill) u.skill.tick(dt);
              if (u.alive && u.kind !== 'device') updateAlly(this, u, dt);
            } catch (err) { this._internalError('updateAlly', err); }
          }
        } finally {
          if (this._coroTasks) this._coroTasks.collecting = false;
        }
      });
      // Emitted AFTER the skill tick and the allies' attacks: a skill that starts (or ends) this tick has already changed
      // `s.interval`, so the value the client gets is the one the current swing runs on. (The snapshot carries the same
      // number, and the view adopts that too - see render/units.js sync - so the event is a fast path, not the only one.)
      if (!this._coroTasks) this._phase('rate', () => this._emitRateChanges());
      this._phase('projectiles', () => this.projectiles.update(dt));
      if (this._soloManualOrder && this._isAutoTriggerTick()) {
        for (const list of this._soloManualOrder) checkManualPlayer(this, list);
      }
      if (this._coroTasks) {
        this._phase('coroutines', () => {
          const tasks = this._coroTasks;
          // The deployment coroutines were registered before combat began.
          if (tasks.attachments) {
            for (const { skill, mode } of tasks.attachments) {
              if (skill._openingMode === mode) skill._attachOpeningMode();
            }
            tasks.attachments = null;
          }
          if (this._openingLanes) resumeOpening(this);
          const triggerStart = FIRST_MANUAL_SCAN - MANUAL_SCAN_PERIOD;
          // Mode change follows the half-second wait even when no wave is queued.
          if (this.tickCount === triggerStart - 1 && regulationWave(this) && this._hooks.normalModeStart) this.emit('normalModeStart', {});
          if (this._waveAfterObjects && this.tickCount === triggerStart - 1 && tasks.wave == null) {
            tasks.wave = ++tasks.seq;
          }
          if (this.tickCount === triggerStart && tasks.triggers == null) {
            tasks.triggers = this._operationOrder.map(() => ++tasks.seq);
          }
          if (this._waveAfterObjects && this._pending.length && this._pending[0].time <= this.time + 1e-9) {
            tasks.ready.push({ order: tasks.wave ?? Number.MAX_SAFE_INTEGER, wave: true });
          }
          if (tasks.triggers && this._isAutoTriggerTick()) {
            for (let p = 0; p < tasks.triggers.length; p++) {
              tasks.ready.push({ order: tasks.triggers[p], playerIdx: p });
            }
          }
          const ready = tasks.ready;
          tasks.ready = [];
          ready.sort((a, b) => a.order - b.order);
          for (const item of ready) {
            if (this._endReq) break;
            if (item.summon) {
              // Only this snapshot advances. A death during a resume joins the next pass.
              if (--item.remaining > 0) tasks.ready.push(item);
              else this._safe(item.summon, 'summon');
              continue;
            }
            if (item.wave) {
              this._phase('spawns', () => this._processSpawns());
              continue;
            }
            if (item.playerIdx != null) {
              if (this._regulationRedeploy) {
                this._phase('redeploy', () => this._autoDeployPlayer(this._operationOrder[item.playerIdx]));
              }
              if (!this._endReq) checkManualPlayer(this, this._operationOrder[item.playerIdx]);
              continue;
            }
            const { unit, swing } = item;
            if (!unit.alive || !unit.deployed) continue;
            if (item.end ? unit._attackEnd !== item.end : unit.swing !== swing || unit.deploySeq !== swing.seq) continue;
            this._safe(() => updateAlly(this, unit, 0, true), 'resumeAttack', unit);
          }
        });
        this._phase('rate', () => this._emitRateChanges());
      }
      // Regular wave actions run as coroutines after the object pass. Newly created enemies
      // are observable now but first take part in object updates on the next step.
      if (!this._coroTasks && this._waveAfterObjects) this._phase('spawns', () => this._processSpawns());
      if (!this._coroTasks) this._phase('redeploy', () => this._checkRedeploys());
      this._phase('boss', () => this._bossSync());
      if (this._hooks.tick) this._phase('tickHook', () => this.emit('tick', { dt }));
      if (this._regulationRedeploy) this._syncRespawnCards();
      this._compactEnemies();
      if (this._toRelease.length) this._releaseRemoved();
      if (!this._endReq && !this.finished) {
        this.tickCount++;
        this.time = this.tickCount * dt; // no floating drift over long battles
        this._phase('endCheck', () => this._checkEnd());
      }
    } finally {
      this._stepping = false;
    }
    if (this._endReq && !this.finished) {
      try { this.forceEnd(this._endReq); } catch (e) { this._handlerError('internal:forceEnd', null, e); this._hardFinish(this._endReq); }
    }
  }

  /** Last-resort finish when building the normal result threw (never throws itself). */
  _hardFinish(reason) {
    if (this.finished) return;
    this.finished = true;
    this.reason = reason === 'timeout' ? 'timeout' : 'forced';
    this._endReq = null;
    try { this._result = this._buildResult(); } catch { this._result = { time: this.time, reason: this.reason, perPlayer: {}, killed: this.killed, total: this.total, resolved: this.resolved, errors: this.errorCount }; }
    this.projectiles.clear();
  }

  /** Run until finished or `maxSeconds` of game time elapsed. Returns the result when finished. */
  runToEnd(maxSeconds = MAX_BATTLE_TIME) {
    const limit = this.time + maxSeconds;
    while (!this.finished && this.time < limit) this.step(); // loop-cap: battle time limit
    return this.finished ? this.result() : null;
  }

  _phase(name, fn) {
    if (this.finished || this._endReq) return;
    try { fn(); } catch (e) { this._internalError(name, e); }
  }

  _checkEnd() {
    if (this.finished) return;
    if (this.sharedBoss && this.sharedBoss.hp <= 0) { this._finish('cleared'); return; }
    // A boss / hidden field with a shared pool ends only when the pool is empty or the match forces an end (DESIGN
    // §5.5) — never merely because it emptied: the h07_04 pair leader (official route: no wait) can walk into the
    // objective, and the field then idles while another field may still empty the pool or the overtime drain ends it.
    const poolHolds = !!this.sharedBoss && (this.kind === 'boss' || this.kind === 'hidden');
    if (this.autoFinish && !poolHolds && !this._pending.length && this.started && !this._anyEnemyAlive()) {
      if (!this._hasPendingEnemySchedules()) { this._finish('cleared'); return; }
    }
    if (this.time >= this.timeLimit - 1e-9) { this._timeout(); return; }
    if (this.time >= MAX_BATTLE_TIME) { this._timeout(); return; }
  }

  _hasPendingEnemySchedules() {
    // [ASSUMED] A pending managed child keeps the battle open even before registration.
    if (this._coroTasks?.ready.some(item => item.summon)) return true;
    for (const s of this._sched) if (!s.cancelled && s.holdsBattle) return true;
    return false;
  }

  /** Is any enemy still alive? (Checked every tick; a plain loop instead of a per-tick `some` closure.) */
  _anyEnemyAlive() {
    const list = this.enemies;
    for (let i = 0; i < list.length; i++) if (list[i].alive && list[i].kind !== 'device') return true;
    return false;
  }

  _timeout() {
    // Remaining non-boss enemies on the field count as leaked (DESIGN §5.5). Spawns that never happened before the
    // limit are dropped: they are removed from `total` and reported in `result().unspawned` (not leaks). A content-made
    // neutral (`mem.noLeak`: 隐德来希's 心烛, which follows its original) is never a leak — it is in no spawn schedule, so
    // a client result listing it would be rejected (fields.js validateClientResult 'leak key').
    for (const e of this.enemies) {
      if (!e.alive || e.isBoss || e.mem.noLeak) continue;
      this._recordLeak(e, true);
    }
    this.unspawned = [];
    for (const p of this._pending) {
      if (p.precounted) {
        this.total--;
        const pp = this._pp(p.ownerPlayerId ?? this._ownerForTile(p.pos ?? this._routeFor(p.routeIndex, p.route)?.start));
        if (pp) pp.total--;
      }
      this.unspawned.push({ enemyKey: p.enemyKey, time: p.time, tag: p.tag ?? null, sourcePlayerId: p.sourcePlayerId ?? null });
    }
    this._pending = [];
    this._finish('timeout');
  }

  forceEnd(reason = 'forced') {
    if (this.finished) return;
    if (this._stepping) { if (!this._endReq) this._endReq = reason; return; } // finalised when step() unwinds
    this._endReq = null;
    if (!this.started) this.start();
    if (this.finished) return;
    if (reason === 'timeout') this._timeout();
    else this._finish('forced');
  }

  _finish(reason) {
    if (this.finished) return;
    this.finished = true;
    this.reason = reason;
    this._endReq = null;
    const res = this._buildResult();
    this._result = res;
    this.emit('battleEnd', { result: res });
    // re-sync fields that battleEnd handlers may have changed (layer gains / coins live in perPlayer objects)
    for (const pid of Object.keys(res.perPlayer)) {
      const pp = res.perPlayer[pid];
      pp.perfect = !pp.leaked.some((l) => l.counted !== false);
    }
    this.projectiles.clear();
  }

  _buildResult() {
    const perPlayer = {};
    for (const ps of this.players) {
      const pp = this._perPlayer[ps.playerId];
      pp.perfect = !pp.leaked.some((l) => l.counted !== false);
      // the HUD capsule's numerator of this field (DESIGN §14): this player's own scheduled enemies resolved — knocked
      // down or leaked (`counted` keeps the LP / 完美作战 reading, runtime splits and summons included — a 联防 field
      // tags its runtime spawns `uniteRuntime`, spawns.js, which only its billing reads)
      pp.resolved = Math.min(pp.total, pp.killedInTotal + pp.leakedInTotal);
      // Actual enemy deaths credited to this player's operators / summons, independent of the enemy's wave owner.
      // Sum the full unit list before compactBattleResult caps unitStats (long fights may spawn many summons).
      pp.creditedKills = ps.units.reduce((n, u) => n + u.stats.kills, 0);
      // the operators and the board's summon pieces (a board uid): 联防 carries an operator's HP ratio and SP, a summon's
      // SP only (match/unite.js). `sp` is the official 技力 — stored charges included (PRTS 技能 "可充能X次…当前技力上限等于该
      // 技能技力需求的X倍"); a running skill spent its SP at activation, so it reports what was left (0 for one charge).
      // `skillActive` is reported, never carried.
      pp.unitsEnd = ps.units.filter((u) => u.kind === 'op' || (u.kind === 'token' && u.uid != null)).map((u) => ({
        uid: u.uid, id: u.id, defId: u.defId,
        hpPct: u.alive ? Math.max(0, Math.min(1, u.hp / u.s.maxHp)) : 0,
        sp: u.skill && !u.skill.noSkill ? Math.round(u.skill.spTotal * 100) / 100 : 0,
        skillActive: !!(u.skill && u.skill.active && u.skill.kind !== 'passive'),
        alive: !!u.alive,
      }));
      pp.unitStats = ps.units.map((u) => ({
        id: u.id, uid: u.uid, defId: u.defId, name: u.name, kind: u.kind,
        dmg: Math.round(u.stats.dmg), kills: u.stats.kills, heal: Math.round(u.stats.heal), taken: Math.round(u.stats.taken), attacks: u.stats.attacks,
      }));
      perPlayer[ps.playerId] = pp;
    }
    const res = { time: Math.round(this.time * 1000) / 1000, reason: this.reason, perPlayer, killed: this.killed, total: this.total, resolved: this.resolved, errors: this.errorCount };
    if (this.unspawned && this.unspawned.length) res.unspawned = this.unspawned;
    if (this.sharedBoss) res.bossHpLeft = Math.max(0, this.sharedBoss.hp);
    return res;
  }

  /** BattleResult (valid once finished; a provisional result before). */
  result() {
    if (this._result) return this._result;
    return this._buildResult();
  }
}
