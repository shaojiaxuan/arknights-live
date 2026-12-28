// Battle marks of 规程 指令. Targets arrive in the server's PlayerBattleInput; no automatic column selection.
import { buffsOf, bodyInRangeTile, fxOn, isOp, onField } from '../support/index.js';
import { roundHalfEven } from '../../detmath.js';
import { isHpLoss } from '../../attack.js';
import { regulationWave } from '../../battle/waveTiming.js';
import { addShieldLayer, reviveNow } from '../items/battle.js';

/** Blackboard enemy_id of skill_add_pos_effect_enemy (“模拟宝藏”). The payoff is gated on this id, not a band id. */
const CHEST_ENEMY = 'enemy_9038_achest';

const MARKS = {
  act3autochess_band12_buff(battle, ps, mark, p) {
    const unit = ps.units.find(u => u.uid === mark.uid && isOp(u));
    if (!unit) return;
    const regular = regulationWave(battle) && !unit.def.standInFor && !unit.def.diyFor
      && unit.def.charId && battle.data.raw.chess?.[unit.defId]?.charId === unit.def.charId;
    let left = p.max_respawn_cnt + (!regular && p.start_dead ? 1 : 0);
    battle.on('death', c => {
      if (c.unit !== unit) return;
      if (!regular) {
        if (left > 0 && reviveNow(battle, c, 'command')) left--;
        return;
      }
      if (c.reason === 'killed' && left > 0) {
        // Reserve before dispatching deploy callbacks, which may cause another death.
        left--;
        if (!reviveNow(battle, c, 'command')) left++;
      }
    }, { priority: 12 });
    if (!p.start_dead) return;
    if (regular) {
      battle.on('normalModeStart', () => {
        if (!onField(unit)) return;
        const life = unit._lifeSeq;
        const pending = battle._lateRebuild ??= new Map();
        pending.set(unit, () => {
          if (!onField(unit) || life !== unit._lifeSeq) return;
          // RebuildCharacterOnTileInRange uses SILENT_WITHDRAW. Dispatch
          // exit cleanup but never compete with a real knockout for a revive.
          const tile = [unit.tileR, unit.tileC];
          battle.retreat(unit, { reason: 'silentWithdraw' });
          if (!unit.alive && life === unit._lifeSeq) battle.redeploy(unit, { free: true, tile });
        });
      }, { once: true });
    } else battle.on('battleStart', () => { if (onField(unit)) battle.kill(unit); });
  },
  act1autochess_band17_buff(battle, ps, mark, p) {
    const unit = ps.units.find(u => u.uid === mark.uid && isOp(u));
    if (!unit) return;
    battle.on('attack', c => {
      if (c.attacker === unit && onField(unit) && battle.rng() < p.prob) {
        addShieldLayer(battle, unit, `command:shield:${mark.id}`, 1);
      }
    });
  },
  act3autochess_band19_buff(battle, ps, mark, p) {
    const [r, c] = battle.mapTile(ps, mark.row, mark.col);
    // buff_template_data act3autochess_band19_buff stores `triggered` on each enemy's own buff blackboard
    // (CURRENT) and fires ON_OWNER_ROOT_TILE_CHANGED with AutoChessCheckPosition on BUFF_OWNER: every enemy
    // whose root tile enters the marked tile is feared once per mark, rather than consuming the tile globally.
    // No source: the feared enemy flutters inside its own tile (fear.js), as official footage shows — BV1xGsS6yEcV
    // p1 0:20–0:27 (R1) and 1:06–1:21 (R4): each enemy stays on the marked tile for the 3 s, then walks on (round 84).
    const seen = new Set();
    battle.on('tick', () => {
      for (const enemy of battle.enemies) {
        if (!enemy.alive || enemy.hidden || seen.has(enemy.id)) continue;
        if (roundHalfEven(enemy.y) !== r || roundHalfEven(enemy.x) !== c) continue;
        seen.add(enemy.id);
        if (battle.applyStatus(enemy, 'fear', { duration: p.fear, source: null })) {
          fxOn(battle, 'fear', enemy, `command:${mark.id}`, mark.tag);
        }
      }
    });
  },
  act3autochess_band22_buff(battle, ps, mark) {
    const unit = ps.units.find(u => u.uid === mark.uid && isOp(u));
    const reserve = ps.units.find(u => u.commandReserveFor === mark.uid);
    if (!unit) return;
    const regular = regulationWave(battle) && !unit.def.diyFor && !unit.def.standInFor;
    let used = false;
    // A damage callback can rebuild the same card before this late switch runs.
    if (regular && !reserve) return;
    const lives = regular ? new WeakMap() : null;
    if (lives) battle.on('hit', ({ target, dmg }) => {
      if (!used && target === unit) lives.set(dmg, unit._lifeSeq);
    }, { priority: 100 });
    battle.on('damaged', c => {
      if (used || c.target !== unit || !(c.amount > 0)) return;
      // A direct skill cost changes HP without triggering damage taken.
      if (c.source === unit && unit.manualChecks && isHpLoss(c.dmg) && c.dmg.tags.includes('hpCost')) return;
      // Devour's FixedValueDamage skips modifier events, including damage taken.
      if (isHpLoss(c.dmg) && c.dmg.tags.includes('bond:egir:devour') && regulationWave(battle)) return;
      // The input already selected a legal hand card. A failed precheck
      // stops before marking or killing; actual deployment can still fail later.
      if (regular && (!onField(unit) || !reserve.deferDeploy || !isOp(reserve) || reserve.removed
        || reserve.deploySeq || (lives.has(c.dmg) && lives.get(c.dmg) !== unit._lifeSeq))) return;
      used = true;
      if (unit.alive) battle.kill(unit);
      if (!reserve) return;
      // [ASSUMED] The summoned reserve replaces the knocked-down body's tile for the rest of this battle.
      // The owned board and bench stay intact; the ordinary knock-down hooks above still run.
      if (unit.alive) battle.retreat(unit, { permanent: true });
      unit.removed = true;
      unit.respawnAt = Infinity;
      reserve.deferDeploy = false;
      if (battle.redeploy(reserve, { free: true })) battle._replaceManualOperator(unit, reserve);
    }, { priority: -100 });
  },
};

function installChest(battle, ps, mark) {
  const [r, c] = battle.mapTile(ps, mark.row, mark.col);
  // touched = an enemy overlapped the tile this battle (the mark must not return). spawned = the device stood.
  let touched = false, spawned = false, chest = null;
  battle.on('battleStart', () => {
    const rec = battle.data.raw.enemies?.[CHEST_ENEMY];
    // Ally device, not spawnEnemy: the touch scan walks battle.enemies and must not see the chest itself.
    // [ASSUMED] blockCnt stays 0. The enemy record's blockCnt is 1, but a device blocker holds an enemy at
    // radius 0.4472, and the written rule is 触碰, not 阻挡. Enemies walk onto the tile.
    const hp = rec?.stats?.maxHp > 0 ? rec.stats.maxHp : 100;
    chest = battle.spawnDevice(CHEST_ENEMY, r, c, { hp, atk: 0, blockCnt: 0, name: rec?.name });
    if (!chest) return;
    spawned = true;
    battle.addBuff(chest, { key: 'command:chest', flags: { untargetable: true, invulnerable: true, noMove: true }, persist: true });
  });
  battle.on('tick', () => {
    if (touched || !spawned) return;
    // [ASSUMED] Touch = bodyInRangeTile. A point enemy's 0.1 circle overlaps the chest tile; a huge enemy's
    // rectangle does. Flyers count — the text does not exclude them. An edge-only graze does not.
    // A kill on this tick (allies strike before the tick hook) still touched the tile. Dead enemies from
    // earlier ticks are already compacted out. [ASSUMED] one sample after movement: no enemy here moves
    // far enough in a 1/30 s tick to cross the overlap and leave it.
    if (!battle.enemies.some(e => !e.hidden && (e.alive || e.deathAt === battle.time) && bodyInRangeTile(e, r, c))) return;
    touched = true;
    if (chest?.alive) battle.retreat(chest, { permanent: true });
  });
  battle.on('battleEnd', ({ result }) => {
    const pp = result?.perPlayer?.[ps.playerId];
    if (!pp) return;
    const standing = spawned && !touched && !!chest?.alive;
    // [ASSUMED] A device that never spawned was not touched, so the mark stays for the next battle and pays nothing.
    (pp.commandChests ||= []).push({ id: mark.id, alive: standing || !spawned });
    if (!standing) return;
    const n = Math.trunc(Number(mark.coin));
    if (n > 0) battle.addCoins(ps.playerId, n);
  });
}

export function installCommandMarks(battle) {
  for (const ps of battle.players) for (const mark of ps.input.commandMarks || []) {
    if (mark.enemyId === CHEST_ENEMY) installChest(battle, ps, mark);
    for (const b of buffsOf(battle.data.raw.effects?.[mark.tag])) MARKS[b.bbKey]?.(battle, ps, mark, b.p);
  }
}
