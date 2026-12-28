import type { OverlayPhase, ViewState } from '../shared/types';
import {
  BOARD_MAX_COL, BOARD_MAX_ROW, BOARD_MIN_COL, BOARD_MIN_ROW,
} from '../shared/board-projection.ts';

export const HIGH_SKILLFUL_INACTIVE_THRESHOLD = 100;

type Tile = { row: number; col: number };
export interface SkillfulAura {
  active: boolean;
  stacks: number | null;
  wide: boolean;
  memberCount: number;
  minTier: number;
  covered: Tile[];
  missed: (Tile & { name: string })[];
}

const key = (row: number, col: number) => row * (BOARD_MAX_COL + 1) + col;
const inBoard = (row: number, col: number) =>
  Number.isInteger(row) && row >= BOARD_MIN_ROW && row <= BOARD_MAX_ROW &&
  Number.isInteger(col) && col >= BOARD_MIN_COL && col <= BOARD_MAX_COL;

/** 只检查本机休整布局：已激活时检视光环覆盖，未激活且灵巧 > 100 层时给出高灵巧未开预警。成员自身受益，重叠光环取并集，备战席不计。 */
export function checkSkillfulAura(state: ViewState | null): SkillfulAura | null {
  if (!state || state.layoutPending || (state.viewingSeat != null && state.viewingSeat !== state.mySeat)) return null;
  // 两版 config.modes.inactiveBondIds，避免缺少服务端快照时按阵容误激活。
  if (/^mode_(multi_funny|single_(funny|[1-4]))$/.test(state.modeId ?? '')) return null;
  const bond = state.covenants.find((c) => c.id === 'skillfulShip');
  const stacks = bond?.stackCount ?? null;

  const board = state.board.filter((u) => inBoard(u.x, u.y));
  const members = board.filter((u) => u.skillfulKey);
  // 同一棋子的普通、精锐只计一名，激活后每个实例都能发光环。
  const memberCount = new Set(members.map((u) => u.skillfulKey)).size;
  const minTier = bond?.tiers[0] ?? 2;
  const active = !(bond?.source === 'server' && !bond.active) && memberCount >= minTier;

  if (!active) {
    if (stacks != null && stacks > HIGH_SKILLFUL_INACTIVE_THRESHOLD) {
      return { active: false, stacks, wide: false, memberCount, minTier, covered: [], missed: [] };
    }
    return null;
  }

  const wide = stacks != null && stacks >= 40;
  const covered = new Map<number, Tile>();
  // 尚未收到层数时，对角格可能已覆盖，既不高亮也不报警。
  const uncertain = new Set<number>();
  for (const { x, y } of members) {
    for (let row = x - 1; row <= x + 1; row++) {
      for (let col = y - 1; col <= y + 1; col++) {
        if (!inBoard(row, col)) continue;
        const k = key(row, col);
        if (wide || row === x || col === y) covered.set(k, { row, col });
        else if (stacks == null) uncertain.add(k);
      }
    }
  }
  const missed: SkillfulAura['missed'] = [];
  for (const { x, y, n } of board) {
    const k = key(x, y);
    if (!covered.has(k) && !uncertain.has(k)) missed.push({ row: x, col: y, name: n });
  }
  return { active: true, stacks, wide, memberCount, minTier, covered: [...covered.values()], missed };
}

export function showSkillfulAura(
  phase: OverlayPhase,
  status: { widgetsHidden: boolean; calibrating: boolean },
  layout: { boss_predict: { visible: boolean } },
  recap: boolean,
): boolean {
  return !status.widgetsHidden && !status.calibrating &&
    phase === 'boss_prep' && layout.boss_predict.visible && !recap;
}
