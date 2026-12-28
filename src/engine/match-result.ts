/** 录像命名、历史统计及生涯页共用。中断或证据不足时不计入胜率。 */
export function localResult(item?: {
  interrupted?: boolean;
  cleared: boolean;
  bossDefeatedTeam?: boolean;
  finalHp: number | null;
}): 'win' | 'loss' | 'unknown' {
  if (!item || item.interrupted) return 'unknown';
  if (item.cleared) return 'win';
  return item.bossDefeatedTeam || item.finalHp === 0 ? 'loss' : 'unknown';
}
