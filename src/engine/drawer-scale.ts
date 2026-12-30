export const DRAWER_SCALE = { min: 80, max: 150, step: 5, default: 100 } as const;

export function normalizeDrawerPercent(value: unknown, fallback: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return fallback;
  const { min, max, step } = DRAWER_SCALE;
  return Math.max(min, Math.min(max, Math.round(value / step) * step));
}
