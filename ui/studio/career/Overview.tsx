import { memo } from 'preact/compat';
import { useEffect, useMemo, useState } from 'preact/hooks';
import type { SklandCareerSummary } from '../../../src/main/skland';
import { localHighlights, rate, sum, type Match } from './model';
import { axis, bondUrl, growth, Icon, Plot, Strategy, tooltip } from './Visuals';

// Markup and wording follow stronghold_stats/ui/web/js/view-overview.js so the shared CSS applies unchanged.
const LOW_SAMPLE = 5;
const FOLD_TOP = 10;
const LIST_TOP = 16;
const MIN_OPERATOR_PICKS = 3;
const MIN_SEEN = 3;
const TREND_MAX_POINTS = 20;

const isLow = (n?: number | null) => n != null && n > 0 && n < LOW_SAMPLE;
function LowBadge({ n }: { n?: number | null }) {
  return isLow(n) ? (
    <span class="low-sample" title={'只有 ' + n + ' 局有效记录，仅供参考'}>
      样本少
    </span>
  ) : null;
}
const percent = (v: number | null | undefined, digits = 1) =>
  v == null || !Number.isFinite(v) ? '0%' : digits ? (v * 100).toFixed(digits) + '%' : Math.round(v * 100) + '%';
const capNum = (v: number | null) => (v == null ? '—' : String(+v.toFixed(1)));
function Damage({ v }: { v: number | null }) {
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
function avgOf(rows: Match[], key: 'spent' | 'leaks' | 'cover' | 'boss14' | 'boss15' | 'refresh') {
  const ns = rows.map((m) => m[key]).filter((x): x is number => x != null);
  return { n: ns.length, avg: ns.length ? sum(ns) / ns.length : null };
}
function Title({ text }: { text: string }) {
  return (
    <div class="section-title">
      <div class="section-title-main">
        <h2>{text}</h2>
        <span class="section-rule" aria-hidden="true" />
      </div>
    </div>
  );
}
function Empty({ title, desc }: { title: string; desc?: string }) {
  return (
    <div class="block-empty viewfinder">
      <div class="block-empty-title">{title}</div>
      {desc && <div class="block-empty-desc">{desc}</div>}
    </div>
  );
}
function FoldButton({ hidden, open, total, limit, toggle }: { hidden: number; open: boolean; total: number; limit: number; toggle: () => void }) {
  if (hidden > 0)
    return (
      <button type="button" class="fold-btn" onClick={toggle}>
        展开其余 {hidden} 项
      </button>
    );
  if (open && total > limit)
    return (
      <button type="button" class="fold-btn" onClick={toggle}>
        收起
      </button>
    );
  return null;
}

type SortKey = 'strategy' | 'total' | 'win_rate' | 'spent' | 'leaks' | 'cover' | 'boss14' | 'boss15' | 'refresh';
const columns: Array<[SortKey, string]> = [
  ['strategy', '策略'],
  ['total', '场次'],
  ['win_rate', '胜率'],
  ['spent', '均消费'],
  ['leaks', '均漏怪'],
  ['cover', '均兜怪'],
  ['boss14', 'R14 伤害'],
  ['boss15', 'R15 伤害'],
  ['refresh', '均刷新'],
];

function StrategySection({ rows, current, filter }: { rows: Match[]; current: string; filter: (name: string) => void }) {
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: 'total', dir: -1 });
  const [open, setOpen] = useState(false);
  const list = [...new Set(rows.map((r) => r.strategy).filter((s) => s && s !== '未知'))].map((name) => {
    const matches = rows.filter((r) => r.strategy === name);
    const wr = rate(matches);
    const local = matches.filter((m) => m.file);
    return {
      name,
      total: matches.length,
      wr,
      win_rate: wr.value ?? 0,
      local: local.length,
      spent: avgOf(matches, 'spent').avg,
      leaks: avgOf(local, 'leaks').avg,
      cover: avgOf(local, 'cover').avg,
      boss14: avgOf(local, 'boss14').avg,
      boss15: avgOf(local, 'boss15').avg,
      refresh: avgOf(local, 'refresh').avg,
    };
  });
  list.sort((a, b) => {
    if (sort.key === 'strategy') return sort.dir * a.name.localeCompare(b.name, 'zh-CN');
    const va = a[sort.key] ?? -1,
      vb = b[sort.key] ?? -1;
    if (va !== vb) return sort.dir * (va - vb);
    return b.total - a.total;
  });
  const shown = open ? list : list.slice(0, FOLD_TOP);
  const row = (r: (typeof list)[number]) => {
    const low = isLow(r.local);
    const capTitle = r.local ? '本地记录 ' + r.local + ' 局' + (low ? '，样本少，仅供参考' : '') : undefined;
    const capClass = low ? 'is-low-sample' : undefined;
    return (
      <tr data-select-strategy={r.name} class={current === r.name ? 'is-filtered' : ''} onClick={() => filter(r.name)}>
        <td>
          <div class="strat-cell">
            <Strategy name={r.name} size={36} />
            <span class="strat-name">{r.name}</span>
          </div>
        </td>
        <td>
          <b>{r.total}</b>
          <span class="strat-wl">
            {r.wr.wins}胜 {r.wr.losses}负
          </span>
        </td>
        <td title={r.total < 3 ? '样本不足' : undefined}>
          <div class="strat-rate-cell">
            <span class="strat-rate-num" style={{ color: r.wr.color }}>
              {percent(r.win_rate)}
            </span>
            <div class="strat-rate-track">
              <div class="strat-rate-fill" style={{ width: Math.round(r.win_rate * 100) + '%', background: r.wr.color }} />
            </div>
          </div>
        </td>
        <td>{r.spent ? Math.round(r.spent) + 'G' : '—'}</td>
        <td title={capTitle} class={capClass}>
          {capNum(r.leaks)}
        </td>
        <td title={capTitle} class={capClass}>
          {capNum(r.cover)}
        </td>
        <td title={capTitle} class={capClass}>
          <Damage v={r.boss14} />
        </td>
        <td title={capTitle} class={capClass}>
          <Damage v={r.boss15} />
        </td>
        <td title={capTitle} class={capClass}>
          {capNum(r.refresh)}
        </td>
      </tr>
    );
  };
  return (
    <section class="section">
      <Title text="策略表现" />
      <div class="card">
        {list.length ? (
          <div class="strat-table-wrap">
            <table class="strat-table">
              <thead>
                <tr>
                  {columns.map(([key, label]) => (
                    <th
                      data-sort-key={key}
                      class={sort.key === key ? 'sort-active' : ''}
                      onClick={() =>
                        setSort(
                          sort.key === key
                            ? { key, dir: sort.dir === -1 ? 1 : -1 }
                            : { key, dir: key === 'strategy' ? 1 : -1 },
                        )
                      }
                    >
                      {label}
                      {sort.key === key && <span class="strat-sort-arrow">{sort.dir === 1 ? '▲' : '▼'}</span>}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {shown.map(row)}
                {list.length > FOLD_TOP && (
                  <tr class="fold-row">
                    <td colSpan={9}>
                      <FoldButton
                        hidden={list.length - shown.length}
                        open={open}
                        total={list.length}
                        limit={FOLD_TOP}
                        toggle={() => setOpen(!open)}
                      />
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        ) : (
          <Empty title="暂无策略统计" desc="当前筛选条件下暂无对局记录" />
        )}
      </div>
    </section>
  );
}

function CovenantSection({ rows }: { rows: Match[] }) {
  const withBonds = rows.filter((m) => m.bonds.length > 0).length;
  const list = [...new Map(rows.flatMap((m) => m.bonds).map((b) => [b.name, b])).values()]
    .map((b) => {
      const matches = rows.filter((m) => m.bonds.some((x) => x.name === b.name));
      const stacks = matches.flatMap((m) =>
        m.bonds.filter((x) => x.name === b.name && x.stack != null && x.stack > 0).map((x) => x.stack!),
      );
      return {
        ...b,
        count: matches.length,
        rate: withBonds ? matches.length / withBonds : 0,
        stacking: stacks.length > 0,
        avg: stacks.length ? sum(stacks) / stacks.length : null,
        max: stacks.length ? Math.max(...stacks) : null,
      };
    })
    .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name, 'zh-CN'));
  const layers = (stacking: boolean, v: number | null) =>
    stacking && v != null ? (
      <>
        <b>{Math.round(v)}</b> 层
      </>
    ) : (
      '—'
    );
  return (
    <section class="section">
      <Title text="盟约表现" />
      <div class="card">
        {list.length ? (
          <div class="cov-grid">
            {list.map((c) => (
              <div class="cov-tile" title={c.name}>
                <Icon name={c.name} src={bondUrl(c.id)} size={48} />
                <div class="cov-tile-info">
                  <div class="cov-tile-head">
                    <span class="cov-tile-name">{c.name}</span>
                    <span class="cov-tile-cnt">{c.count}局</span>
                  </div>
                  <div class="cov-tile-rate-row">
                    <span class="cov-tile-rate" style={{ color: 'var(--text-2)' }}>
                      <small class="cov-tile-rate-lbl">出场率</small>
                      {percent(c.rate, 0)}
                    </span>
                    <div class="cov-tile-bar">
                      <div
                        class="cov-tile-bar-fill"
                        style={{ width: Math.round(c.rate * 100) + '%', background: 'var(--rhodes)' }}
                      />
                    </div>
                  </div>
                  <div class="cov-tile-meta">
                    均 {layers(c.stacking, c.avg)} · 最高 {layers(c.stacking, c.max)}
                  </div>
                </div>
              </div>
            ))}
          </div>
        ) : (
          <Empty title="暂无盟约记录" />
        )}
      </div>
    </section>
  );
}

function OperatorSection({ rows }: { rows: Match[] }) {
  const [tab, setTab] = useState<'win' | 'pick'>('win');
  const [open, setOpen] = useState({ win: false, pick: false });
  const winList = useMemo(() => {
    const ops = new Map<string, { name: string; av: string; picks: number; wins: number; elite: number }>();
    for (const m of rows) {
      const seen = new Set<string>();
      for (const u of m.units) {
        const key = u.av || u.name;
        if (seen.has(key)) continue;
        seen.add(key);
        const e = ops.get(key) ?? { name: u.name.replace(/^精锐/, ''), av: u.av, picks: 0, wins: 0, elite: 0 };
        e.picks++;
        if (m.result === 'win') e.wins++;
        if (u.elite) e.elite++;
        ops.set(key, e);
      }
    }
    return [...ops.values()]
      .filter((o) => o.picks >= MIN_OPERATOR_PICKS)
      .map((o) => ({ ...o, wr: o.wins / o.picks }))
      .sort((a, b) => b.wr - a.wr || b.picks - a.picks || a.name.localeCompare(b.name, 'zh-CN'));
  }, [rows]);
  const local = rows.filter((m) => m.grabs);
  const pickList = useMemo(() => {
    const ops = new Map<string, { name: string; av: string; seen: number; grabbed: number }>();
    for (const m of local)
      for (const g of m.grabs!) {
        const e = ops.get(g.av) ?? { name: g.name, av: g.av, seen: 0, grabbed: 0 };
        e.seen += g.seen;
        e.grabbed += g.grabbed;
        ops.set(g.av, e);
      }
    return [...ops.values()]
      .filter((o) => o.seen > 0)
      .map((o) => ({ ...o, rate: Math.min(o.grabbed, o.seen) / o.seen }))
      .sort(
        (a, b) =>
          Number(a.seen < MIN_SEEN) - Number(b.seen < MIN_SEEN) ||
          b.rate - a.rate ||
          b.seen - a.seen ||
          a.name.localeCompare(b.name, 'zh-CN'),
      );
  }, [rows]);
  const avatar = (av: string) => window.api?.assetsBase + '/operator-avatars/' + encodeURIComponent(av) + '.png';
  const top = <T,>(items: T[], key: 'win' | 'pick', row: (x: T) => preact.JSX.Element) => {
    const shown = open[key] ? items : items.slice(0, LIST_TOP);
    return (
      <>
        <div class="op-wr-list">{shown.map(row)}</div>
        {(items.length > shown.length || (open[key] && items.length > LIST_TOP)) && (
          <div class="fold-bar">
            <FoldButton
              hidden={items.length - shown.length}
              open={open[key]}
              total={items.length}
              limit={LIST_TOP}
              toggle={() => setOpen({ ...open, [key]: !open[key] })}
            />
          </div>
        )}
      </>
    );
  };
  const winBody = winList.length ? (
    top(winList, 'win', (op) => {
      const col = rate(rows.filter((m) => m.units.some((u) => (u.av || u.name) === (op.av || op.name)))).color;
      return (
        <div
          class="op-wr-row"
          title={
            op.name +
            ' · 出场 ' +
            op.picks +
            ' 场\n胜场 ' +
            op.wins +
            '/' +
            op.picks +
            ' · 胜率 ' +
            percent(op.wr) +
            '\n精锐率 ' +
            percent(op.elite / op.picks)
          }
        >
          <Icon name={op.name} src={avatar(op.av)} size={34} />
          <span class="op-wr-name">{op.name}</span>
          <div class="op-wr-track">
            <div class="op-wr-fill" style={{ width: Math.round(op.wr * 100) + '%', background: col }} />
          </div>
          <span class="op-wr-stat">
            <b style={{ color: col }}>{percent(op.wr, 0)}</b> · {op.picks} 场
          </span>
        </div>
      );
    })
  ) : (
    <Empty title="暂无满 3 场的干员记录" desc="筛选范围内上场至少 3 场的干员将按胜率降序展示" />
  );
  const pickBody = pickList.length ? (
    <>
      {isLow(local.length) && (
        <div class="low-sample-note">
          <LowBadge n={local.length} />
          抓取率只来自 {local.length} 局本地记录，仅供参考
        </div>
      )}
      {top(pickList, 'pick', (op) => (
        <div class="op-wr-row" title={op.name + '\n商店出现 ' + op.seen + ' 次 · 买下 ' + op.grabbed + ' 次'}>
          <Icon name={op.name} src={avatar(op.av)} size={34} />
          <span class="op-wr-name">{op.name}</span>
          <div class="op-wr-track">
            <div class="op-wr-fill" style={{ width: Math.round(op.rate * 100) + '%', background: 'var(--accent)' }} />
          </div>
          <span class="op-wr-stat">
            <b style={{ color: 'var(--accent)' }}>{percent(op.rate, 0)}</b> · {op.grabbed}/{op.seen}
          </span>
        </div>
      ))}
    </>
  ) : (
    <Empty title="暂无本地对局" desc="实时伴侣记录的对局会统计干员抓取率" />
  );
  return (
    <section class="section">
      <Title text="干员表现" />
      <div class="card">
        <div class="card-head op-card-head">
          <div class="segmented small">
            <button type="button" class={tab === 'win' ? 'active' : ''} onClick={() => setTab('win')}>
              胜率
            </button>
            <button type="button" class={tab === 'pick' ? 'active' : ''} onClick={() => setTab('pick')}>
              抓取率
            </button>
          </div>
        </div>
        {tab === 'pick' ? pickBody : winBody}
      </div>
    </section>
  );
}

function TrendCard({ rows, open }: { rows: Match[]; open: (id: string) => void }) {
  const [chosen, setChosen] = useState('');
  const [menu, setMenu] = useState(false);
  // Rows are newest first; the chart reads left to right in time.
  const source = useMemo(() => rows.filter((m) => m.bonds.some((b) => b.stack != null && b.stack > 0)).reverse(), [rows]);
  const options = useMemo(() => {
    const map = new Map<string, { name: string; id: string; count: number; max: number }>();
    for (const m of source)
      for (const b of m.bonds) {
        if (!b.stack || b.stack <= 0) continue;
        const cur = map.get(b.name);
        if (!cur) map.set(b.name, { name: b.name, id: b.id, count: 1, max: b.stack });
        else {
          cur.count++;
          cur.max = Math.max(cur.max, b.stack);
        }
      }
    return [...map.values()].sort((a, b) => b.count - a.count || b.max - a.max || a.name.localeCompare(b.name, 'zh-CN'));
  }, [source]);
  const choice = options.some((o) => o.name === chosen) ? chosen : '';
  const { points, total } = useMemo(() => {
    const matched = source.flatMap((m) => {
      const list = m.bonds.filter((b) => b.stack != null && b.stack > 0 && (!choice || b.name === choice));
      if (!list.length) return [];
      const best = list.reduce((a, b) => (b.stack! > a.stack! ? b : a));
      return [{ m, b: best }];
    });
    return { points: matched.slice(-TREND_MAX_POINTS), total: matched.length };
  }, [source, choice]);
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (!(e.target as Element).closest('.trend-cov-dropdown')) setMenu(false);
    };
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [menu]);
  const recent = rate(points.map((p) => p.m));
  const active = options.find((o) => o.name === choice);
  const option = useMemo(
    () => ({
      tooltip,
      grid: { left: 44, right: 16, top: 52, bottom: 32 },
      yAxis: axis,
      xAxis: {
        type: 'category',
        data: points.map((p) => p.m.date + ' · ' + p.m.strategy + ' · ' + p.b.name),
        axisTick: { show: false },
        axisLine: { lineStyle: { color: '#ffffff22' } },
        axisLabel: {
          interval: 0,
          formatter: (_: string, i: number) => '{' + points[i].m.result + '| }',
          rich: Object.fromEntries(
            ['win', 'loss', 'unknown'].map((k, i) => [
              k,
              { width: 11, height: 11, backgroundColor: ['#4fd18b', '#f0524f', '#6b717a'][i] },
            ]),
          ),
        },
      },
      series: [
        {
          ...growth,
          name: choice || '最高叠层',
          data: points.map((p) => p.b.stack),
          label: {
            ...growth.label,
            formatter: ({ dataIndex: i }: { dataIndex: number }) => '{b' + i + '| }\n' + points[i].b.stack,
            rich: Object.fromEntries(
              points.map(({ b }, i) => [
                'b' + i,
                { width: 15, height: 15, lineHeight: 20, backgroundColor: { image: bondUrl(b.id) } },
              ]),
            ),
          },
        },
      ],
    }),
    [points, choice],
  );
  return (
    <section class="card trend-card">
      <div class="card-head">
        <div class="card-title-group">
          <h2>近期走势</h2>
          {points.length > 0 && (
            <span class="recent-wl-summary">
              近 {points.length}
              {total > points.length ? ' / ' + total : ''} 局 · <b class="w">{recent.wins}胜</b>{' '}
              <b class="l">{recent.losses}负</b>
            </span>
          )}
        </div>
        <div class="trend-head-right">
          {options.length > 0 && (
            <div class={'trend-cov-dropdown' + (menu ? ' open' : '')}>
              <button
                type="button"
                class={'trend-cov-trigger' + (choice ? ' is-filtered' : '')}
                aria-expanded={menu}
                onClick={() => setMenu(!menu)}
              >
                {active && <Icon name={active.name} src={bondUrl(active.id)} size={16} />}
                <span>{active ? active.name : '每局最高'}</span>
                <svg class="trend-cov-caret" viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M4 6l4 4 4-4" />
                </svg>
              </button>
              <div class="trend-cov-menu" hidden={!menu}>
                <button
                  type="button"
                  class={'trend-cov-item is-all' + (!choice ? ' active' : '')}
                  onClick={() => {
                    setChosen('');
                    setMenu(false);
                  }}
                >
                  <span class="tci-label">每局最高</span>
                  <span class="tci-count num">{source.length}局</span>
                </button>
                <div class="trend-cov-grid">
                  {options.map((o) => (
                    <button
                      type="button"
                      class={'trend-cov-item' + (choice === o.name ? ' active' : '')}
                      onClick={() => {
                        setChosen(o.name);
                        setMenu(false);
                      }}
                    >
                      <Icon name={o.name} src={bondUrl(o.id)} size={16} />
                      <span class="tci-label">{o.name}</span>
                      <span class="tci-count num">{o.count}</span>
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
      {points.length ? (
        <Plot className="ov-trend-chart" option={option} count={points.length} pick={(i) => open(points[i].m.id)} />
      ) : (
        <Empty title="暂无盟约叠层记录" desc="记录对局或调整筛选条件后展示每局叠层走势" />
      )}
    </section>
  );
}

export const Overview = memo(function Overview({
  rows,
  profile,
  player,
  season,
  localRounds,
  mixed,
  current,
  open,
  filter,
}: {
  rows: Match[];
  profile: SklandCareerSummary | null;
  player?: Match['player'];
  season: string;
  localRounds: number;
  mixed: boolean;
  current: string;
  open: (id: string) => void;
  filter: (s: string) => void;
}) {
  const wr = rate(rows),
    demo = !!rows[0].demo;
  const total = rows.length;
  const spent = avgOf(rows, 'spent');
  const local = rows.filter((m) => m.file || m.demo);
  const kpi = {
    leaks: avgOf(local, 'leaks'),
    cover: avgOf(local, 'cover'),
    boss14: avgOf(local, 'boss14'),
    boss15: avgOf(local, 'boss15'),
    refresh: avgOf(local, 'refresh'),
  };
  const hasBoss = rows.some((m) => m.bossKilled != null);
  const bossKills = rows.filter((m) => m.bossKilled).length;
  const secretKills = rows.filter((m) => m.secretKilled).length;
  const bossSummary = hasBoss ? (
    <span>
      击杀 Boss <b>{bossKills}</b> 局（隐藏 <b class="boss-secret-hi">{secretKills}</b>）
    </span>
  ) : null;
  const seasonTag = season ? '赛季「' + season + '」' : '';
  const name = profile?.playerName;
  const [badAvatar, setBadAvatar] = useState(false);
  const me = demo ? undefined : player;
  const top = localHighlights(rows);
  const item = (label: string, value: preact.ComponentChildren, samples?: number) => (
    <div
      class={'ov-kpi-item' + (isLow(samples) ? ' is-low-sample' : '')}
      title={samples != null ? '有效记录 ' + samples + ' 局' : undefined}
    >
      <div class="ov-kpi-label">
        {label}
        <LowBadge n={samples} />
      </div>
      <div class="ov-kpi-val">{value ?? '—'}</div>
    </div>
  );
  return (
    <div class="overview-container">
      <header class="career-banner">
        <div class="career-bg" aria-hidden="true">
          <img class="career-bg-img" src={window.api?.assetsBase + '/career/season.webp'} alt="" />
          <div class="career-bg-mask" />
        </div>
        {demo && (
          <div class="career-demo-corner">
            <span class="tag tag-warn">演示数据</span>
          </div>
        )}
        <div class="career-inner">
          <div class="career-left">
            {name && !demo ? (
              <>
                <div class="career-avatar">
                  {profile?.avatarUrl && !badAvatar ? (
                    <img src={profile.avatarUrl} alt={name} onError={() => setBadAvatar(true)} />
                  ) : (
                    <span class="career-avatar-fb">{name.slice(0, 1)}</span>
                  )}
                </div>
                <div class="career-identity">
                  <div class="career-title-row">
                    <h1 class="career-name">{name}</h1>
                    {!!profile?.playerLevel && <span class="career-lv">Lv.{profile.playerLevel}</span>}
                    {(profile?.maxMode || seasonTag) && (
                      <span class="career-season-tag">{[profile?.maxMode, seasonTag].filter(Boolean).join(' · ')}</span>
                    )}
                  </div>
                  <div class="career-meta-row">
                    <span>
                      奖杯 <b>{(profile?.totalTrophy ?? 0).toLocaleString()}</b>
                    </span>
                    <span>
                      获赞 <b>{(profile?.totalBeLike ?? 0).toLocaleString()}</b>
                    </span>
                    {bossSummary}
                  </div>
                </div>
              </>
            ) : (
              <>
                {demo && (
                  <div class="career-avatar">
                    <span class="career-avatar-fb">卫</span>
                  </div>
                )}
                <div class="career-identity">
                  <div class="career-title-row">
                    <h1 class="career-name">{me?.nick ?? (demo ? '演示复盘档案' : '本地复盘档案')}</h1>
                    {me?.nickNum && <span class="career-num">#{me.nickNum}</span>}
                    {demo && <span class="career-season-tag">固定样本 · 与本地记录隔离</span>}
                  </div>
                  <div class="career-meta-row">
                    {demo && (
                      <span>
                        本地逐回合 <b>{localRounds}</b> 局
                      </span>
                    )}
                    {!demo && top.favorite && (
                      <span>
                        常用策略 <b>{top.favorite}</b>
                      </span>
                    )}
                    {!demo && top.stack && (
                      <span>
                        最高叠层 <b>{top.stack.name + ' ' + top.stack.stack}</b>
                      </span>
                    )}
                    {!demo && top.streak > 1 && (
                      <span>
                        最长连胜 <b>{top.streak}</b> 局
                      </span>
                    )}
                    {bossSummary}
                  </div>
                </div>
              </>
            )}
          </div>
          <div class="career-right">
            <div class="career-wr" title={total < 3 ? '样本不足' : '胜率按通关与失败局计算，未判定局不参与'}>
              <span class="career-wr-val" style={{ color: wr.color }}>
                {percent(wr.value ?? 0)}
              </span>
              <span class="career-wr-cap">胜率</span>
              <span class="career-wr-total">
                <b>{total}</b> 局
              </span>
              <span class="w num">{wr.wins} 胜</span>
              <span class="l num">{wr.losses} 负</span>
            </div>
          </div>
        </div>
      </header>
      {mixed && (
        <div class="index-note">
          已关联 {rows.filter((r) => r.file && r.official).length} 局 · 未能确认同局的记录分别保留，可能重复
        </div>
      )}
      <section class="card ov-kpi-card" aria-label="关键指标">
        <div class="ov-kpi-strip">
          {item(
            '场均消费',
            spent.avg ? (
              <>
                {Math.round(spent.avg)}
                <small>G</small>
              </>
            ) : null,
          )}
          {item('场均漏怪', kpi.leaks.avg == null ? null : capNum(kpi.leaks.avg), kpi.leaks.n)}
          {item('场均兜怪', kpi.cover.avg == null ? null : capNum(kpi.cover.avg), kpi.cover.n)}
          {item('R14 Boss 场均伤害', kpi.boss14.avg == null ? null : <Damage v={kpi.boss14.avg} />, kpi.boss14.n)}
          {item('R15 Boss 场均伤害', kpi.boss15.avg == null ? null : <Damage v={kpi.boss15.avg} />, kpi.boss15.n)}
          {item('场均刷新', kpi.refresh.avg == null ? null : capNum(kpi.refresh.avg), kpi.refresh.n)}
        </div>
      </section>
      <TrendCard rows={rows} open={open} />
      <div class="overview-lower-slot">
        <StrategySection rows={rows} current={current} filter={filter} />
        <CovenantSection rows={rows} />
        <OperatorSection rows={rows} />
      </div>
    </div>
  );
});
