import type { SimViewState, ViewState } from './types';

type Result = NonNullable<SimViewState['result']>;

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
