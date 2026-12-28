/**
 * 只读对局状态跃迁事件提取器（AppEventTracker）。
 *
 * 直接消费现有的 ViewState / SimViewState 快照差值，不修改 src/engine/engine.ts 或 src/main/sim-service.ts。
 * - idle 快照保持未初始化态，直到首帧有效对局数据到达才建基线，确保中途切入（round > 1）可靠跳过历史刷屏；
 * - match:start 仅在正式入局（round >= 1）触发，避免赛前选人/取消匹配重复触发；
 * - match:end 按 R14/R15 Boss 胜负口径与常规血量口径一致判定 win；
 * - 盟约升阶按单局最高已达档位（peak tier）记录，避免休整期挪动棋子反复重播；
 * - 干员获得/精锐晋升（unit:acquired）与装备获得（item:acquired）仅消费正实体 ID，跳过乐观占位并跨版本解析棋子键；
 * - sim:leak_warning 仅在休整期、自身视角、非未来波次且尚无 actualBattle 时触发。
 */
import type { ChessData } from '../../engine/chess';
import type { ViewState } from '../../engine/engine';
import type { SimViewState } from '../sim-service';
import type { AppEvent } from './types';

function computeMatchWin(state: ViewState): boolean {
  const boss = state.boss && state.boss.round === state.round ? state.boss : null;
  if (boss) {
    return Boolean(boss.hidden) || boss.hp === 0;
  }
  return (state.hp ?? 0) > 0;
}

function isSelfView(state: ViewState): boolean {
  return state.viewingSeat == null || (state.mySeat != null && state.viewingSeat === state.mySeat);
}

function isUnitElite(unit: { c: number; star: string }, data: ChessData | null): boolean {
  if (unit.star === 'b') return true;
  const rawKey = data?.charIds.get(unit.c) ?? '';
  return rawKey ? Boolean(data?.upgraded.has(rawKey)) : false;
}

function isItemGolden(item: { c: number; gold: boolean }, data: ChessData | null): boolean {
  if (item.gold) return true;
  const rawKey = data?.itemIds.get(item.c) ?? '';
  return rawKey ? Boolean(data?.upgraded.has(rawKey)) : false;
}

function countEquippedItems(state: ViewState): Map<string, number> {
  const counts = new Map<string, number>();
  for (const u of [...(state.board ?? []), ...(state.bench ?? [])]) {
    if (u.id <= 0 || !Array.isArray(u.eqn)) continue;
    for (const eqName of u.eqn) {
      if (!eqName) continue;
      counts.set(eqName, (counts.get(eqName) ?? 0) + 1);
    }
  }
  return counts;
}

function hasRosterBaseline(state: ViewState): boolean {
  return (
    state.syncedAt !== null ||
    (state.board?.length ?? 0) > 0 ||
    (state.bench?.length ?? 0) > 0 ||
    (state.beq?.length ?? 0) > 0
  );
}

function hasBondsBaseline(state: ViewState): boolean {
  return (state.covenants?.length ?? 0) > 0 || (state.syncedAt !== null && !state.layoutPending);
}

export class AppEventTracker {
  private chessData: ChessData | null;
  private initialized = false;
  private bondsPrimed = false;
  private rosterPrimed = false;
  private matchActive = false;
  private matchEnded = false;
  private lastPhase: ViewState['phase'] = 'idle';
  private lastRound = 0;
  private lastPrepRound = 0;
  private lastBattleStartRound = 0;
  private lastBattleEndRound = 0;
  private lastBossRound = 0;
  private lastCountdownKey = '';
  private lastSimLeakRound = 0;
  private lastSimLeakVal = 0;
  private peakBondTiers = new Map<string, number>();
  private seenUnitStates = new Map<number, boolean>();
  private seenItemStates = new Map<number, boolean>();
  private prevBeqIds = new Set<number>();
  private prevEquippedItemCounts = new Map<string, number>();
  /** 仅记录中途 seedRoster 时已装备在干员身上的未知实体件数，避免整局正常合成/新获装备被误吞。 */
  private unseededEquippedBudget = new Map<string, number>();

  constructor(chessData: ChessData | null = null) {
    this.chessData = chessData;
  }

  setChessData(chessData: ChessData | null): void {
    this.chessData = chessData;
  }

  private resolveChessData(state: ViewState): ChessData | null {
    if (!this.chessData) return null;
    if (state.gameVersion && this.chessData.versions?.has(state.gameVersion)) {
      return this.chessData.versions.get(state.gameVersion)!;
    }
    return this.chessData;
  }

  private seedBonds(state: ViewState): void {
    if (!isSelfView(state) || !hasBondsBaseline(state)) return;
    for (const cov of state.covenants ?? []) {
      this.peakBondTiers.set(cov.id, cov.tier);
    }
    this.bondsPrimed = true;
  }

  private seedRoster(state: ViewState): void {
    if (!isSelfView(state) || state.layoutPending || !hasRosterBaseline(state)) return;
    const data = this.resolveChessData(state);
    for (const u of [...(state.board ?? []), ...(state.bench ?? [])]) {
      if (u.id <= 0) continue;
      this.seenUnitStates.set(u.id, isUnitElite(u, data));
    }
    this.prevBeqIds.clear();
    for (const it of state.beq ?? []) {
      if (it.id <= 0) continue;
      this.seenItemStates.set(it.id, isItemGolden(it, data));
      this.prevBeqIds.add(it.id);
    }
    this.prevEquippedItemCounts = countEquippedItems(state);
    this.unseededEquippedBudget = new Map(this.prevEquippedItemCounts);
    this.rosterPrimed = true;
  }

  reset(): void {
    this.initialized = false;
    this.bondsPrimed = false;
    this.rosterPrimed = false;
    this.matchActive = false;
    this.matchEnded = false;
    this.lastPhase = 'idle';
    this.lastRound = 0;
    this.lastPrepRound = 0;
    this.lastBattleStartRound = 0;
    this.lastBattleEndRound = 0;
    this.lastBossRound = 0;
    this.lastCountdownKey = '';
    this.lastSimLeakRound = 0;
    this.lastSimLeakVal = 0;
    this.peakBondTiers.clear();
    this.seenUnitStates.clear();
    this.seenItemStates.clear();
    this.prevBeqIds.clear();
    this.prevEquippedItemCounts.clear();
    this.unseededEquippedBudget.clear();
  }

  /** 以当前快照初始化基线（不派发历史事件），适合对局中途刚启用语音包时调用。 */
  prime(state: ViewState | null, sim?: SimViewState | null): void {
    this.reset();
    if (!state) return;
    const inMatch = state.round >= 1;
    if (!inMatch) return;
    this.initialized = true;
    this.lastPhase = state.phase;
    this.lastRound = state.round;
    this.matchActive = state.phase !== 'result';
    this.matchEnded = state.phase === 'result';
    if (state.phase === 'prep') this.lastPrepRound = state.round;
    if (state.phase === 'battle') this.lastBattleStartRound = state.round;
    if (state.battle) this.lastBattleEndRound = state.round;
    if (state.round >= 14) this.lastBossRound = state.round;
    this.seedBonds(state);
    this.seedRoster(state);
    if (sim && sim.status === 'ready' && sim.isSelf && !sim.isFutureWave && sim.result) {
      this.lastSimLeakRound = sim.result.round;
      this.lastSimLeakVal = Number.isFinite(sim.result.meanLeaks) ? Math.max(0, sim.result.meanLeaks) : 0;
    }
  }

  onViewState(state: ViewState, now = Date.now()): AppEvent[] {
    const events: AppEvent[] = [];

    // 尚未进入正式回合（idle 或赛前选人 prematch / round=0）：重置并保持未初始化，避免中途切入保护失效或选人阶段重复播报
    if (state.phase === 'idle' || state.round < 1) {
      if (this.initialized) this.reset();
      return events;
    }

    // 不经 idle 的连续新一局切换（回合回落，或终局后开启新回合）
    if (
      this.initialized &&
      ((this.lastRound >= 1 && state.round < this.lastRound) || (this.matchEnded && state.phase !== 'result'))
    ) {
      this.reset();
    }

    if (!this.initialized) {
      // 中途加入（round > 1）只建立基线，不触发开局/盟约/Boss/棋子/装备历史事件刷屏
      if (state.round > 1) {
        this.prime(state);
        return events;
      }
      this.initialized = true;
      this.bondsPrimed = true;
      this.rosterPrimed = true;
    }

    if (!this.matchActive && state.phase !== 'result') {
      this.matchActive = true;
      this.matchEnded = false;
      events.push({
        type: 'match:start',
        timestamp: now,
        round: state.round,
      });
    }

    if (state.round >= 14 && state.round !== this.lastBossRound && state.phase !== 'result') {
      this.lastBossRound = state.round;
      const bossName =
        state.boss?.name ||
        (state.round >= 15 ? state.plannedBosses?.hidden?.name : state.plannedBosses?.normal?.name) ||
        undefined;
      events.push({
        type: 'boss:incoming',
        timestamp: now,
        round: state.round,
        ...(bossName ? { bossName } : {}),
      });
    }

    if (state.phase === 'prep' && (this.lastPhase !== 'prep' || state.round !== this.lastPrepRound)) {
      this.lastPrepRound = state.round;
      this.lastCountdownKey = '';
      events.push({
        type: 'round:prep_start',
        timestamp: now,
        round: state.round,
      });
    }

    if (state.phase === 'battle' && (this.lastPhase !== 'battle' || state.round !== this.lastBattleStartRound)) {
      this.lastBattleStartRound = state.round;
      events.push({
        type: 'round:battle_start',
        timestamp: now,
        round: state.round,
      });
    }

    if (state.battle && state.round !== this.lastBattleEndRound) {
      this.lastBattleEndRound = state.round;
      events.push({
        type: 'round:battle_end',
        timestamp: now,
        round: state.round,
        leaks: state.battle.leaks,
        win: state.battle.leaks === 0,
      });
    }

    // 仅本机视角检测盟约升阶，并记录单局最高已达档位防止休整挪子重复刷屏
    const selfView = isSelfView(state);
    if (selfView && Array.isArray(state.covenants)) {
      if (!this.bondsPrimed) {
        this.seedBonds(state);
      } else {
        for (const cov of state.covenants) {
          const prevPeak = this.peakBondTiers.get(cov.id) ?? 0;
          if (cov.tier > prevPeak && cov.active) {
            this.peakBondTiers.set(cov.id, cov.tier);
            events.push({
              type: 'bond:tier_up',
              timestamp: now,
              round: state.round,
              bondId: cov.id,
              bondName: cov.name,
              tier: cov.tier,
            });
          } else if (cov.tier > prevPeak) {
            this.peakBondTiers.set(cov.id, cov.tier);
          }
        }
      }
    }

    // 本机视角增量检测新获得干员 / 干员晋升精锐 / 新获得装备（跳过乐观占位负 ID、未同步布局与售出卸回装备）
    if (selfView && !state.layoutPending && state.phase !== 'result') {
      if (!this.rosterPrimed) {
        this.seedRoster(state);
      } else {
        const data = this.resolveChessData(state);
        for (const u of [...(state.board ?? []), ...(state.bench ?? [])]) {
          if (u.id <= 0) continue;
          const rawKey = data?.charIds.get(u.c) ?? '';
          const chessKey = rawKey ? (data?.upgradeOf.get(rawKey) ?? rawKey) : '';
          const isDiy = rawKey.includes('_diy');
          const elite = isUnitElite(u, data);
          const prevElite = this.seenUnitStates.get(u.id);
          if (prevElite === undefined || (!prevElite && elite)) {
            this.seenUnitStates.set(u.id, elite);
            events.push({
              type: 'unit:acquired',
              timestamp: now,
              round: state.round,
              unitName: u.n,
              ...(u.av ? { charId: u.av } : {}),
              ...(chessKey ? { chessKey } : {}),
              ...(u.lv > 0 ? { tier: u.lv } : {}),
              isDiy,
              elite,
            });
          }
        }

        // 统计本帧从干员身上卸下/售出回退的装备件数，仅对中途 prime 前已穿在身上的未知实体做防误报抵扣
        const curEquipped = countEquippedItems(state);
        const returnedBudget = new Map<string, number>();
        if (this.unseededEquippedBudget.size > 0) {
          for (const [eqName, prevCnt] of this.prevEquippedItemCounts) {
            const curCnt = curEquipped.get(eqName) ?? 0;
            const unseededCap = this.unseededEquippedBudget.get(eqName) ?? 0;
            if (prevCnt > curCnt && unseededCap > 0) {
              returnedBudget.set(eqName, Math.min(prevCnt - curCnt, unseededCap));
            }
          }
        }

        const curBeq = (state.beq ?? []).filter((it) => it.id > 0);
        // 已知实体的装备重新回到 beq 时优先消耗回退预算，避免同帧新获同名装备被误吞
        if (returnedBudget.size > 0) {
          for (const it of curBeq) {
            if (!this.seenItemStates.has(it.id) || this.prevBeqIds.has(it.id)) continue;
            const itemName = it.full || it.n;
            const ret = returnedBudget.get(itemName) ?? 0;
            if (ret > 0) {
              returnedBudget.set(itemName, ret - 1);
            }
          }
        }

        for (const it of curBeq) {
          const gold = isItemGolden(it, data);
          const prevGold = this.seenItemStates.get(it.id);
          if (prevGold !== undefined && (prevGold || !gold)) continue;
          this.seenItemStates.set(it.id, gold);

          const itemName = it.full || it.n;
          if (prevGold === undefined) {
            const ret = returnedBudget.get(itemName) ?? 0;
            if (ret > 0) {
              returnedBudget.set(itemName, ret - 1);
              const leftUnseeded = (this.unseededEquippedBudget.get(itemName) ?? 1) - 1;
              if (leftUnseeded > 0) this.unseededEquippedBudget.set(itemName, leftUnseeded);
              else this.unseededEquippedBudget.delete(itemName);
              continue;
            }
          }

          const rawKey = data?.itemIds.get(it.c) ?? '';
          const itemKey = rawKey ? (data?.upgradeOf.get(rawKey) ?? rawKey) : '';
          events.push({
            type: 'item:acquired',
            timestamp: now,
            round: state.round,
            itemName,
            ...(itemKey ? { itemKey } : {}),
            ...(it.lv > 0 ? { tier: it.lv } : {}),
            gold,
          });
        }

        this.prevBeqIds = new Set(curBeq.map((it) => it.id));
        this.prevEquippedItemCounts = curEquipped;
      }
    }

    if (state.phase === 'result' && !this.matchEnded) {
      this.matchEnded = true;
      this.matchActive = false;
      events.push({
        type: 'match:end',
        timestamp: now,
        round: state.round,
        win: computeMatchWin(state),
      });
    }

    this.lastPhase = state.phase;
    this.lastRound = state.round;
    return events;
  }

  onSimState(sim: SimViewState | null, now = Date.now()): AppEvent[] {
    if (
      !sim ||
      sim.status !== 'ready' ||
      sim.stale ||
      !sim.isSelf ||
      sim.isFutureWave ||
      !sim.result ||
      sim.result.actualBattle ||
      this.lastPhase !== 'prep'
    ) {
      return [];
    }
    const round = sim.result.round;
    const meanLeaks = sim.result.meanLeaks;
    if (!Number.isFinite(meanLeaks) || meanLeaks <= 0) {
      if (round === this.lastSimLeakRound) {
        this.lastSimLeakVal = 0;
      }
      return [];
    }

    // 同回合内仅在首次预计漏怪或漏怪显著恶化（+0.5 以上）时再提醒，避免调站位重复刷屏
    const worsened = round === this.lastSimLeakRound && (this.lastSimLeakVal === 0 || meanLeaks >= this.lastSimLeakVal + 0.5);
    if (round !== this.lastSimLeakRound || worsened) {
      this.lastSimLeakRound = round;
      this.lastSimLeakVal = meanLeaks;
      return [
        {
          type: 'sim:leak_warning',
          timestamp: now,
          round,
          expectedLeaks: meanLeaks,
        },
      ];
    }
    return [];
  }

  /** 预留休整倒计时提醒事件（当上游提供剩余秒数时按回合+阈值去重触发）。 */
  emitPrepCountdown(round: number, remainingSec: number, now = Date.now()): AppEvent[] {
    if (!Number.isFinite(round) || round <= 0 || !Number.isFinite(remainingSec) || remainingSec < 0) return [];
    const bucket = Math.ceil(remainingSec);
    const key = `${round}:${bucket}`;
    if (key === this.lastCountdownKey) return [];
    this.lastCountdownKey = key;
    return [
      {
        type: 'round:prep_countdown',
        timestamp: now,
        round,
        remainingSec: bucket,
      },
    ];
  }
}
