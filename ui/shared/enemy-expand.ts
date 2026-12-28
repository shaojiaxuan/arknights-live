import type { OverlayPhase, ViewState, WidgetLayoutSpec } from './types';

/** 统一分发自定义展开快捷键（默认 `` ` ``）目标：赛前仅控制 Ban 位面板，常规休整期仅控制全波敌情面板，避免跨阶段串台 */
export function resolveBackquoteTarget(phase: OverlayPhase): 'ban_pool' | 'enemy' | null {
  if (phase === 'prematch') return 'ban_pool';
  if (phase === 'prep') return 'enemy';
  return null;
}

export interface EnemyExpandState {
  /** 仅当等于当前 state.round 且处于常规休整期（variant === 'prep'）时才展开全波敌情；null 表示收起（当前+下回合） */
  expandedRound: number | null;
  /** 本局 R1 开局已自动展开过的波次计划签名；局间回到 idle 或清空计划时重置 */
  autoExpandedSig: string;
}

export const INITIAL_ENEMY_EXPAND_STATE: EnemyExpandState = {
  expandedRound: null,
  autoExpandedSig: '',
};

/** 生成整局波次计划签名（覆盖全部 R1–R13 波次与双 Boss，避免同 R1 怪 + 同 Boss 跨局碰撞） */
export function computeWavePlanSig(state: Pick<ViewState, 'wavePlan' | 'plannedBosses'>): string {
  const plan = (state.wavePlan ?? []).filter((w) => w.round >= 1 && w.round <= 13);
  if (!plan.length) return '';
  const wavesKey = plan
    .map((w) => `${w.round}:${w.enemies.map((e) => `${e.id}x${e.count}`).join(',')}`)
    .join('|');
  const normalBoss = state.plannedBosses?.normal?.id || '';
  const hiddenBoss = state.plannedBosses?.hidden?.id || '';
  return `${plan.length}#${wavesKey}#${normalBoss}#${hiddenBoss}`;
}

export interface EnemyExpandInput {
  round: number;
  phase: ViewState['phase'];
  variant: WidgetLayoutSpec['variant'];
  planSig: string;
  hasRemainingPlan: boolean;
}

/**
 * 按当前回合/阶段同步敌情面板展开状态：
 * - 对局结束 / 尚未开局 / 无波次计划：彻底复位（含本局 R1 自动展开标记），避免跨局状态残留；
 * - 离开常规休整（进入战斗、等待、协防、结算、决策或 Boss 期）：无论此前是否手动收起，一律收起；
 * - 切入新回合（如 R1 → R2，哪怕跳过战斗帧）：旧回合展开态自动失效清零，确保 R2+ 默认只展示当前+下回合；
 * - 仅在 R1 首次进入常规休整且已拿到全局波次计划时自动展开全波敌情一次（R1 内手动收起后不再重复弹出）。
 */
export function syncEnemyExpandState(
  prev: EnemyExpandState,
  input: EnemyExpandInput,
): EnemyExpandState {
  const { round, phase, variant, planSig, hasRemainingPlan } = input;

  if (!planSig || round <= 0 || phase === 'idle') {
    if (prev.expandedRound === null && prev.autoExpandedSig === '') return prev;
    return INITIAL_ENEMY_EXPAND_STATE;
  }

  const inPrep = variant === 'prep' && phase === 'prep' && round >= 1;

  if (!inPrep || !hasRemainingPlan) {
    if (prev.expandedRound === null) return prev;
    return { ...prev, expandedRound: null };
  }

  if (round === 1 && prev.autoExpandedSig !== planSig) {
    return {
      expandedRound: 1,
      autoExpandedSig: planSig,
    };
  }

  if (prev.expandedRound !== null && prev.expandedRound !== round) {
    return { ...prev, expandedRound: null };
  }

  return prev;
}

/** 用户点击展开/收起按钮或按自定义展开快捷键切换全波敌情；仅在常规休整期且有剩余波次时生效 */
export function toggleEnemyExpandState(
  prev: EnemyExpandState,
  input: Pick<EnemyExpandInput, 'round' | 'phase' | 'variant' | 'hasRemainingPlan'>,
): EnemyExpandState {
  const inPrep = input.variant === 'prep' && input.phase === 'prep' && input.round >= 1;
  if (!inPrep || !input.hasRemainingPlan) return prev;
  const nextRound = prev.expandedRound === input.round ? null : input.round;
  if (nextRound === prev.expandedRound) return prev;
  return { ...prev, expandedRound: nextRound };
}

/** 渲染期即时判定是否展开全波敌情（即便在 effect 刷回前的首帧也绝不把 R1 展开态带入 R2） */
export function isEnemyPlanExpanded(
  expandState: EnemyExpandState,
  input: Pick<EnemyExpandInput, 'round' | 'phase' | 'variant' | 'hasRemainingPlan'>,
): boolean {
  return (
    input.variant === 'prep' &&
    input.phase === 'prep' &&
    input.round >= 1 &&
    input.hasRemainingPlan &&
    expandState.expandedRound === input.round
  );
}
