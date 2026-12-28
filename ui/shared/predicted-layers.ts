import type { SimCapBondEntry, SimViewState, ViewState } from './types';

type Result = NonNullable<SimViewState['result']>;

/** 多盟约分别计上限时生成紧凑角标（如 20×2 / 54+9）与说明文案；单盟约或共享上限返回 null。 */
export function formatCapBonds(capBonds?: SimCapBondEntry[]): { short: string; detail: string } | null {
  const valid = (capBonds ?? []).filter((b) => Number.isFinite(b.cap) && b.cap > 0);
  if (valid.length < 2) return null;
  const first = valid[0].cap;
  const allEqual = valid.every((b) => b.cap === first);
  const short = allEqual
    ? `${first}×${valid.length}`
    : valid.length <= 3
      ? valid.map((b) => b.cap).join('+')
      : `${valid.length}盟约`;
  const detail = `每盟约分别上限：${valid.map((b) => `${b.name}${b.cap}`).join('、')}`;
  return { short, detail };
}

/** 悬浮窗与复盘使用相同的预测口径，并列最高的随机收益按均值合并。 */
export function predictedLayerTotals(prep: ViewState['predictedLayers'], battle?: Result['layerGains']) {
  const map = new Map<string, { name: string; total: number; parts: string[]; random?: boolean }>();
  const add = (name: string, value: number, label: string) => {
    if (!(value > 0)) return;
    const row = map.get(name) ?? { name, total: 0, parts: [] };
    row.total += value;
    row.parts.push(`${label}+${Math.round(value * 10) / 10}`);
    map.set(name, row);
  };
  for (const g of prep?.prepStart ?? []) add(g.name, g.layers, '休整入');
  for (const g of prep?.prepEnd ?? []) {
    add(g.name, g.layers, '休整结');
    const row = map.get(g.name);
    if (row && g.randomSources?.length) {
      row.random = true;
      row.parts.push(`${g.randomSources.join('、')}在并列最高中随机选一个，显示平均收益`);
    }
  }
  for (const g of battle ?? []) {
    if (g.avgLayers >= 0.5) add(g.name, g.avgLayers, '战中');
  }
  return [...map.values()].sort((a, b) => b.total - a.total);
}
