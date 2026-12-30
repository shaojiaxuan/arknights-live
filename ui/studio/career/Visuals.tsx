import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { EChartsCoreOption } from 'echarts/core';
import type { Bond, Unit, Round } from './model';
import { damageText, sum } from './model';
import bands from './bands.json';

const base = window.api?.assetsBase;
export const bondUrl = (id: string) => base + '/covenant-icons/' + encodeURIComponent(id) + '.png';
export function Icon({ name, src, size, cls = '' }: { name: string; src?: string; size: number; cls?: string }) {
  const [bad, setBad] = useState('');
  return (
    <span class={'gi' + (cls ? ' ' + cls : '')} style={{ '--gi-size': size + 'px' }} title={name}>
      {src && src !== bad ? (
        <img class="gi-img" src={src} alt={name} onError={() => setBad(src)} />
      ) : (
        <span class="gi-fallback">{name.slice(0, 1)}</span>
      )}
    </span>
  );
}
export function Strategy({ name, size = 36 }: { name: string; size?: number }) {
  const map = bands as Record<string, string>;
  const bare = name.replace(/^[“"]+|[”"]+$/g, '');
  const id = map[name] ?? map[bare] ?? map[`“${bare}”`] ?? (/^band_[a-z0-9_]+$/i.test(name) ? name : undefined);
  const src = id ? base + '/strategy-icons/' + encodeURIComponent(id) + '.webp' : undefined;
  const fallback = name.replace(/^[“"「『《]+/, '').slice(0, 1) || name.slice(0, 1);
  const [bad, setBad] = useState('');
  return (
    <span class="gi gi-strategy" style={{ '--gi-size': size + 'px' }} title={name}>
      <span class="gi-strategy-main">
        {src && src !== bad ? (
          <img class="gi-img" src={src} alt={name} onError={() => setBad(src)} />
        ) : (
          <span class="gi-fallback">{fallback}</span>
        )}
      </span>
    </span>
  );
}
export function BondIcon({ bond, size = 22, stack = true, active = true }: { bond: Bond; size?: number; stack?: boolean; active?: boolean }) {
  const [bad, setBad] = useState('');
  const src = bondUrl(bond.id);
  const shown = stack && bond.stack != null && bond.stack > 0;
  return (
    <span
      class={'gi gi-bond' + (active ? '' : ' is-inactive') + (shown ? ' has-stack' : '')}
      style={{ '--gi-size': size + 'px' }}
      title={bond.name}
    >
      <span class="gi-bond-media">
        {src !== bad ? (
          <img class="gi-img" src={src} alt={bond.name} onError={() => setBad(src)} />
        ) : (
          <span class="gi-fallback">{bond.name.slice(0, 1)}</span>
        )}
      </span>
      {shown && <span class="gi-stack num">{bond.stack}</span>}
    </span>
  );
}
/** Same short form as stronghold_stats shortNumber: 万 / 亿 in a smaller unit. */
export function Short({ v }: { v?: number | null }) {
  if (v == null) return <>—</>;
  if (v >= 1e8)
    return (
      <>
        {(v / 1e8).toFixed(2)}
        <small>亿</small>
      </>
    );
  if (v >= 1e4)
    return (
      <>
        {(v / 1e4).toFixed(v >= 1e6 ? 0 : 1)}
        <small>万</small>
      </>
    );
  return <>{Math.round(v).toLocaleString()}</>;
}
export function Piece({ unit: u, top = 0, size = 52 }: { unit: Unit; top?: number; size?: number }) {
  return (
    <div
      class={'squad-unit' + (u.elite ? ' is-upgraded' : '') + (top ? ' has-dmg' : '')}
      title={
        u.name +
        (u.elite ? ' · 精锐' : '') +
        (u.gear?.length ? '\n装备：' + u.gear.join(' / ') : '') +
        (u.damage != null
          ? '\nBoss 伤害：' +
            Math.round(u.damage).toLocaleString() +
            (u.share != null ? '（' + (100 * u.share).toFixed(1) + '%）' : '')
          : '') +
        (u.dps != null ? '\nDPS 约 ' + u.dps.toLocaleString() + '（从开始出怪算起，含首领和部件的登场等待）' : '')
      }
    >
      <Icon size={size} name={u.name} src={base + '/operator-avatars/' + encodeURIComponent(u.av) + '.png'} cls="gi-char" />
      <div class="squad-unit-name">{u.name}</div>
      <div class="squad-equips">
        {u.gear?.slice(0, 3).map((g) => (
          <Icon
            size={18}
            name={g}
            src={base + '/equipment-icons/' + encodeURIComponent(g.replace(/^精锐/, '')) + '.png'}
            cls={'gi-item' + (/^精锐/.test(g) ? ' is-elite' : '')}
          />
        ))}
      </div>
      {top > 0 && (
        <div class={'squad-dmg' + (u.damage === top ? ' is-top' : '')}>
          <div class="squad-dmg-bar">
            <i style={{ width: (((u.damage ?? 0) / top) * 100).toFixed(1) + '%' }} />
          </div>
          <div class="squad-dmg-val">{u.included ? <small>已合计</small> : u.damage != null ? <Short v={u.damage} /> : '—'}</div>
          {u.dps != null && <div class="squad-dmg-dps">DPS ≈{u.dps.toLocaleString()}</div>}
          {u.combined && <span class="dmg-group">{u.combined} 名合计</span>}
        </div>
      )}
    </div>
  );
}

type PlotProps = {
  className?: string;
  option: EChartsCoreOption;
  pick?: (index: number) => void;
  count?: number;
  highlight?: string;
  onHover?: (name: string) => void;
  setup?: (chart: ReturnType<typeof import('./charts').init>) => void;
};
export function Plot({ className = 'chart-box', option, pick, count = 0, highlight, onHover, setup }: PlotProps) {
  const host = useRef<HTMLDivElement>(null);
  const handler = useRef(pick);
  handler.current = pick;
  const hoverRef = useRef(onHover);
  hoverRef.current = onHover;
  const chartRef = useRef<ReturnType<typeof import('./charts').init> | undefined>(undefined);
  const lit = useRef('');
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || lit.current === (highlight ?? '')) return;
    if (lit.current) chart.dispatchAction({ type: 'downplay', seriesIndex: 0, name: lit.current });
    lit.current = highlight ?? '';
    if (lit.current) {
      chart.dispatchAction({ type: 'highlight', seriesIndex: 0, name: lit.current });
      chart.dispatchAction({ type: 'showTip', seriesIndex: 0, name: lit.current });
    } else chart.dispatchAction({ type: 'hideTip' });
  }, [highlight]);
  useEffect(() => {
    let closed = false;
    const node = host.current!;
    let chart: ReturnType<typeof import('./charts').init> | undefined;
    const observer = new ResizeObserver(async () => {
      if (!node.clientWidth || !node.clientHeight) return;
      if (chart) {
        chart.resize();
        return;
      }
      const { init } = await import('./charts');
      if (closed || chart || !node.clientWidth || !node.clientHeight) return;
      chart = init(node);
      chartRef.current = chart;
      lit.current = '';
      chart.setOption({
        animation: false,
        textStyle: { fontFamily: 'Bahnschrift, Microsoft YaHei UI' },
        ...option,
      });
      chart.on('mouseover', (p: { name?: string }) => hoverRef.current?.(p.name ?? ''));
      chart.on('mouseout', () => hoverRef.current?.(''));
      setup?.(chart);
      if (count)
        chart.getZr().on('click', (event) => {
          const xy = [event.offsetX, event.offsetY];
          if (!chart?.containPixel('grid', xy)) return;
          const index = chart.convertFromPixel({ xAxisIndex: 0 }, xy[0]) as number;
          if (index >= 0 && index < count) handler.current?.(index);
        });
    });
    observer.observe(node);
    return () => {
      closed = true;
      observer.disconnect();
      chart?.dispose();
      chartRef.current = undefined;
    };
  }, [option, count]);
  return <div ref={host} class={className} />;
}

export const tooltip = {
  trigger: 'axis',
  renderMode: 'richText',
  backgroundColor: '#191c20',
  borderColor: '#393c41',
  textStyle: { color: '#eceef0' },
  confine: true,
};
export const axis = {
  type: 'value',
  min: 0,
  minInterval: 1,
  axisLabel: { color: '#8d949e' },
  splitLine: { lineStyle: { color: '#ffffff11', type: 'dashed' } },
};
export const growth = {
  type: 'line',
  smooth: 0.32,
  smoothMonotone: 'x',
  symbol: 'circle',
  symbolSize: 6,
  color: '#ffcc00',
  lineStyle: { width: 2.3 },
  itemStyle: { borderWidth: 1.5, borderColor: '#131518' },
  label: { show: true, position: 'top', distance: 4, color: '#eceef0', fontWeight: 600, fontSize: 11 },
  areaStyle: {
    color: {
      type: 'linear',
      x: 0,
      y: 0,
      x2: 0,
      y2: 1,
      colorStops: [
        { offset: 0, color: 'rgba(255,204,0,.22)' },
        { offset: 1, color: 'rgba(255,204,0,0)' },
      ],
    },
  },
};

type Slice = { name: string; value: number; color: string };
function Ring({ title, slices, empty }: { title: string; slices: Slice[]; empty: boolean }) {
  const shown = slices.filter((s) => s.value > 0).sort((a, b) => b.value - a.value);
  const total = sum(shown.map((s) => s.value));
  // The legend drives the ring; hovering the ring itself only marks the legend row.
  const [row, setRow] = useState(''),
    [sector, setSector] = useState('');
  const hover = row || sector;
  // Plot rebuilds its chart whenever the option changes, so hovering must not produce a new one.
  const option = useMemo(
    () => ({
      // Only the hover transition is animated, not the first draw.
      animation: true,
      animationDuration: 0,
      stateAnimation: { duration: 300, easing: 'cubicOut' as const },
      tooltip: { ...tooltip, trigger: 'item', formatter: '{b}　{c} G' },
      series: [
        {
          type: 'pie',
          radius: ['66%', '88%'],
          label: { show: false },
          stillShowZeroSum: false,
          emphasis: { scale: true, scaleSize: 6 },
          emptyCircleStyle: { color: 'rgba(255,255,255,0.07)' },
          itemStyle: { borderColor: '#131518', borderWidth: 2 },
          data: shown.map((s) => ({ name: s.name, value: s.value, itemStyle: { color: s.color } })),
        },
      ],
    }),
    [JSON.stringify(shown)],
  );
  return (
    <div class="finance-box">
      <div class="finance-ring">
        <Plot option={option} highlight={row} onHover={setSector} />
        <div class="finance-center">
          {title}
          <strong>{empty ? '暂无数据' : total + ' G'}</strong>
        </div>
      </div>
      <div class="finance-key" onMouseLeave={() => setRow('')}>
        {shown.map((s) => (
          <div data-name={s.name} class={hover === s.name ? 'active' : ''} onMouseEnter={() => setRow(s.name)}>
            <i style={{ background: s.color }} />
            {s.name}
            <b>{s.value} G</b>
            <span>{((100 * s.value) / total).toFixed(1)}%</span>
          </div>
        ))}
      </div>
    </div>
  );
}
const incomeCats: Array<[string, string]> = [
  ['基础发放', '#3a9be6'],
  ['远见', '#a98bf5'],
  ['装备', '#2ec5d3'],
  ['出售收入', '#ffcc00'],
  ['悬赏收入', '#ff7a45'],
  ['其他', '#a9aeb5'],
];
const costCats: Array<[string, string]> = [
  ['干员', '#3a9be6'],
  ['装备', '#2ec5d3'],
  ['刷新', '#a98bf5'],
  ['升本', '#ffcc00'],
  ['其他', '#a9aeb5'],
];
export const gapHint = '这部分差额没有找到对应的操作，已按增减计入资金获取或资金花费的「其他」。';
export function Finance({ rows, number, select }: { rows: Round[]; number: number; select: (n: number) => void }) {
  const list = number ? rows.filter((r) => r.number === number) : rows;
  const covered = list.filter((r) => r.expenses);
  const withIncome = covered.filter((r) => r.income);
  const totals = (key: 'income' | 'expenses', from: Round[], cats: Array<[string, string]>) =>
    cats.map(([name, color], i) => ({ name, color, value: sum(from.map((r) => r[key]?.[i] ?? 0)) }));
  const missing = list.filter((r) => !r.expenses || !r.income);
  const gaps = covered.filter((r) => r.source?.finance?.gap);
  return (
    <div class="card finance-card">
      <div class="card-head">
        <h3>资金收支</h3>
        <select
          class="gf-select"
          aria-label="资金统计回合"
          value={number}
          onChange={(e) => select(+e.currentTarget.value)}
        >
          <option value="0">全部回合</option>
          {rows.map((r) => (
            <option value={r.number}>第 {r.number} 回合</option>
          ))}
        </select>
      </div>
      <div class="finance-pair">
        <Ring title="资金获取" slices={totals('income', withIncome, incomeCats)} empty={!withIncome.length} />
        <Ring title="资金花费" slices={totals('expenses', covered, costCats)} empty={!covered.length} />
      </div>
      <small>{missing.length ? missing.map((r) => 'R' + r.number).join('、') + ' 收支待核对' : ''}</small>
      <small title={gapHint}>
        {gaps.length ? gaps.map((r) => 'R' + r.number + '（' + r.source!.finance!.gap + ' G）').join('、') + '有少量差额计入「其他」' : ''}
      </small>
    </div>
  );
}
