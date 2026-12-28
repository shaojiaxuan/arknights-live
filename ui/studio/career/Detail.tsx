import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { MatchReview } from '@engine/review';
import type { TerrainBundle } from '../types';
import { FavoriteButton, type Favorites } from './Favorites';
import { MatchConfig, Squad } from './Squad';
import { Group, LineupBoard, LineupUnit, RoundBonds, RoundNumbers, RoundEvents, Shop, SpareItems } from './RoundInfo';
import { BoardView } from '../components/BoardView';
import { blankReason, layerValue, roundDamage, roundSpans, roundsOf, type Match, type Round } from './model';
import { axis, BondIcon, bondUrl, Finance, gapHint, growth, Icon, Plot, Short, Strategy, tooltip } from './Visuals';

function VideoFrame({ file, ms }: { file: string; ms: number }) {
  const [result, setResult] = useState<{ dataUrl: string; errorMs: number | null }>();
  const [state, setState] = useState('');
  async function extract() {
    setState('正在提取…');
    try {
      setResult(await window.api!.careerFrame(file, ms));
      setState('');
    } catch {
      setState('提取失败，请检查同期录像与 FFmpeg');
    }
  }
  return (
    <div class="rr-group">
      <b>同期实机画面</b>
      {result ? (
        <>
          <img style={{ width: '100%' }} src={result.dataUrl} />
          <small>
            {result.errorMs == null ? '无时间索引，位置为估算' : '与目标时间偏差 ' + result.errorMs + ' ms'}
          </small>
        </>
      ) : (
        <button class="btn-ghost" disabled={state === '正在提取…'} onClick={extract}>
          {state === '正在提取…' ? state : '查看实机帧'}
        </button>
      )}
      {state && state !== '正在提取…' && <small>{state}</small>}
    </div>
  );
}
// 站位默认用 Live 的地形图；切换后在本次运行内沿用到其他回合和对局。
let lastView: 'grid' | 'map' = 'map';
function Formation({ r, review }: { r: Round; review?: MatchReview }) {
  const [terrain, setTerrain] = useState<TerrainBundle | null>(null);
  const [seat, setSeat] = useState<number | null>(null),
    [team, setTeam] = useState(false);
  const [view, pickView] = useState<'grid' | 'map'>(lastView);
  const setView = (v: 'grid' | 'map') => pickView((lastView = v));
  const map = r.state?.mapId,
    stage = (r.source?.isBoss ?? r.number >= 14) ? 'boss' : 'initial';
  useEffect(() => {
    let current = true;
    setTerrain(null);
    if (map && view === 'map')
      void window.api
        ?.terrainMap(map, stage)
        .then((raw) => {
          const t = raw as TerrainBundle | null;
          if (current && t?.image?.w && t.cells?.length) setTerrain(t);
        })
        .catch(() => {});
    return () => {
      current = false;
    };
  }, [map, stage, view]);
  const approx = r.state && r.state.phase !== 'battle';
  return (
    <div class="rr-left">
      <div class="rr-group">
        <div class="rd-group-title">
          <span>{approx ? '近似阵容' : '开战阵容'}</span>
          {r.state && (
            <div class="segmented small lineup-view">
              <button class={view === 'map' ? 'active' : ''} onClick={() => setView('map')}>
                地图
              </button>
              <button class={view === 'grid' ? 'active' : ''} onClick={() => setView('grid')}>
                网格
              </button>
            </div>
          )}
        </div>
        {!r.state ? (
          <div class="demo-board">
            {r.board.map((u) => (
              <div style={{ gridColumn: u.x! + 1, gridRow: u.y! + 1 }}>
                <LineupUnit u={u} />
              </div>
            ))}
          </div>
        ) : view === 'grid' ? (
          <div class="lineup-field">
            <LineupBoard board={r.board} />
          </div>
        ) : (
          <BoardView
            state={r.state}
            terrainBundle={terrain}
            assetsBase={window.api!.assetsBase}
            routeData={null}
            hoveredEnemy={null}
            selectedSeat={seat}
            onSelectSeat={setSeat}
            teamOverview={team}
            onToggleTeamOverview={() => setTeam(!team)}
          />
        )}
      </div>
      <Group title="备战席">
        {r.bench.length > 0 && (
          <div class="lineup-bench">
            {r.bench.map((u) => (
              <LineupUnit u={u} compact />
            ))}
          </div>
        )}
      </Group>
      <SpareItems r={r} />
      {review &&
        (review.meta.videoFile && r.ms != null ? (
          <VideoFrame key={r.number} file={review.meta.file} ms={r.ms} />
        ) : (
          <small class="rr-empty">未关联同期视频，可使用棋盘回放</small>
        ))}
    </div>
  );
}

type Opt = { name: string; id: string };
function BondPicker({ list, value, pick }: { list: Opt[]; value: string; pick: (name: string) => void }) {
  const [open, setOpen] = useState(false);
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!host.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [open]);
  const active = list.find((b) => b.name === value);
  if (!active) return null;
  return (
    <div ref={host} class={'trend-cov-dropdown' + (open ? ' open' : '')}>
      <button
        type="button"
        class="trend-cov-trigger is-filtered"
        aria-label="选择盟约"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}
      >
        <Icon name={active.name} src={bondUrl(active.id)} size={16} />
        {active.name}
        <svg class="trend-cov-caret" viewBox="0 0 16 16">
          <path d="M4 6l4 4 4-4" />
        </svg>
      </button>
      <div class="trend-cov-menu" hidden={!open}>
        <small>选择盟约</small>
        <div class="trend-cov-grid">
          {list.map((b) => (
            <button
              class={'trend-cov-item' + (b.name === value ? ' active' : '')}
              type="button"
              onClick={() => {
                pick(b.name);
                setOpen(false);
              }}
            >
              <Icon name={b.name} src={bondUrl(b.id)} size={16} />
              <span class="tci-label">{b.name}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

function Rounds({
  list,
  coop,
  replay,
  review,
  official,
}: {
  review?: MatchReview;
  list: Round[];
  coop: boolean;
  replay: (ms: number) => void;
  official?: Match['official'];
}) {
  const [selected, setSelected] = useState(0),
    [financial, setFinancial] = useState(0);
  const r = list.find((s) => s.number === selected) ?? list[list.length - 1];
  const detail = useRef<HTMLElement>(null);
  const [peak, setPeak] = useState(false);
  // Covenants with layers, settled value first, then the highest observed.
  const bonds = useMemo(() => {
    const ids = new Map<string, Opt>();
    for (const row of list) for (const b of row.bonds) if (b.stack != null) ids.set(b.name, { name: b.name, id: b.id });
    for (const b of official?.bonds ?? []) if (b.layer != null && !ids.has(b.name)) ids.set(b.name, { name: b.name, id: b.id });
    return [...ids.values()]
      .map((b) => {
        const values = list.map((row) => layerValue(row, b.name, false));
        const end = official?.bonds.find((x) => x.name === b.name)?.layer ?? null;
        return { ...b, end, peak: Math.max(0, ...values.map((v) => v ?? 0)) };
      })
      .filter((b) => b.peak > 0 || (b.end ?? 0) > 0)
      .sort((a, b) => (b.end ?? -1) - (a.end ?? -1) || b.peak - a.peak);
  }, [list, official]);
  const [choice, setChoice] = useState('');
  const name = bonds.some((b) => b.name === choice) ? choice : (bonds[0]?.name ?? '');
  const end = bonds.find((b) => b.name === name)?.end ?? null;
  function pick(number: number, scroll = false) {
    setSelected(number);
    setFinancial(number);
    if (scroll) detail.current?.scrollIntoView({ block: 'start', behavior: 'smooth' });
  }
  function step(event: KeyboardEvent, index: number) {
    const target =
      event.key === 'ArrowRight'
        ? index + 1
        : event.key === 'ArrowLeft'
          ? index - 1
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? list.length - 1
              : -1;
    if (!list[target]) return;
    event.preventDefault();
    pick(list[target].number);
    detail.current?.querySelectorAll<HTMLButtonElement>('.round-chip')[target]?.focus();
  }
  const dual = !!name;
  const ticks = dual ? [...list.map((row) => 'R' + row.number), '结算'] : list.map((row) => 'R' + row.number);
  const quiet = list.flatMap((row, i) =>
    !row.source?.isBoss && row.leaks === 0 && (!coop || row.cover === 0) ? [{ coord: [i, 0] }] : [],
  );
  const hasLeaks = list.some((s) => s.leaks != null);
  const hasCover = coop && list.some((s) => s.cover != null);
  const option = useMemo(() => {
    const quantityLabel = (color: string) => ({
      show: true,
      position: 'top',
      distance: 4,
      fontWeight: 600,
      fontSize: 11,
      color,
      textBorderColor: '#131518',
      textBorderWidth: 2,
      formatter: (p: { value: number | null }) => (p.value && p.value > 0 ? String(p.value) : ''),
    });
    const bars = (label: string, color: string, key: 'leaks' | 'cover') => ({
      type: 'bar',
      name: label,
      stack: 'defense',
      color,
      barMaxWidth: 22,
      emphasis: { focus: 'series' },
      data: [...list.map((s) => (s.source?.isBoss ? null : (s[key] ?? null))), ...(dual ? [null] : [])],
      label: quantityLabel(color),
    });
    const tracks: Record<string, unknown>[] = [];
    if (hasLeaks)
      tracks.push({
        ...bars('漏怪', '#f0524f', 'leaks'),
        markPoint: {
          silent: true,
          symbol: 'circle',
          symbolSize: 11,
          label: { show: false },
          itemStyle: { color: 'transparent', borderColor: '#a9aeb5', borderWidth: 1.5 },
          data: quiet,
        },
      });
    if (hasCover) tracks.push(bars('兜怪', '#2ec5d3', 'cover'));
    if (dual)
      tracks.push({
        ...growth,
        smooth: 0.35,
        lineStyle: { color: '#ffcc00', width: 2.2, cap: 'round' },
        itemStyle: { color: '#ffcc00', borderColor: '#131518', borderWidth: 1.5 },
        yAxisIndex: 1,
        z: 4,
        name: name + ' · ' + (peak ? '回合峰值' : '层数'),
        data: [...list.map((s) => layerValue(s, name, peak)), end],
        symbolSize: (_: unknown, p: { dataIndex: number }) => (list[p.dataIndex]?.number === r.number ? 11 : 6),
        label: quantityLabel('#eceef0'),
      });
    const valueAxis = {
      ...axis,
      splitNumber: 4,
      axisLabel: { color: '#6b717a' },
      splitLine: { lineStyle: { color: 'rgba(255,255,255,0.07)', type: 'dashed' } },
    };
    return {
      tooltip: { ...tooltip, axisPointer: { type: 'shadow', shadowStyle: { color: 'rgba(255,255,255,0.07)' } } },
      grid: { left: 36, right: dual ? 48 : 12, top: dual ? 34 : 14, bottom: 28 },
      xAxis: {
        type: 'category',
        data: ticks,
        axisTick: { show: false },
        axisLine: { lineStyle: { color: 'rgba(255,255,255,0.14)' } },
        axisLabel: { color: '#6b717a', fontSize: 11, hideOverlap: true },
      },
      yAxis: dual
        ? [
            { ...valueAxis, name: '只', nameTextStyle: { color: '#6b717a' } },
            { ...valueAxis, name: '层', position: 'right', splitLine: { show: false }, nameTextStyle: { color: '#6b717a' } },
          ]
        : valueAxis,
      series: tracks,
    };
  }, [list, name, r, coop, peak, end]);
  return (
    <>
      <section id="networkTrends" class="section">
        <div class="section-title-main">
          <h2>逐回合走势</h2>
          <span class="tag ok">
            {r.state ? '抓包' : '演示'} · {list.length} 回合
          </span>
          <span class="section-rule" />
        </div>
        <div class="trend-grid">
          <div class="card timeline-card trend-wide">
            <div class="card-head">
              <h3>{bonds.length ? '盟约成长' : '防守表现'}</h3>
              <div class="legend-inline">
                {hasLeaks && (
                  <span>
                    <i style={{ background: '#f0524f' }} />
                    漏怪
                  </span>
                )}
                {hasCover && (
                  <span>
                    <i style={{ background: '#2ec5d3' }} />
                    兜怪
                  </span>
                )}
                {dual && (
                  <span>
                    <i style={{ background: '#ffcc00' }} />
                    盟约层数
                  </span>
                )}
                {quiet.length > 0 && (
                  <span>
                    <i class="zero-ring" />
                    {coop ? '零漏零兜' : '零漏怪'}
                  </span>
                )}
              </div>
              {r.source && dual && (
                <div class="segmented small layer-mode" title="开战：作战开始时的层数；峰值：该回合观测到的最大层数">
                  <button aria-pressed={!peak} class={!peak ? 'active' : ''} onClick={() => setPeak(false)}>
                    开战
                  </button>
                  <button data-peak aria-pressed={peak} class={peak ? 'active' : ''} onClick={() => setPeak(true)}>
                    峰值
                  </button>
                </div>
              )}
              <BondPicker list={bonds} value={name} pick={setChoice} />
            </div>
            <Plot option={option} count={list.length} pick={(i) => pick(list[i].number, true)} />
          </div>
          {list.some((x) => x.expenses || x.source?.finance) && (
            <Finance rows={list} number={financial} select={(n) => (n ? pick(n) : setFinancial(0))} />
          )}
        </div>
      </section>
      <section ref={detail} class="section rr-section" id="networkRounds">
        <div class="section-title-main">
          <h2>回合细节复盘</h2>
          <span class="section-rule" />
        </div>
        <div class="card rr-card">
          <div class="round-strip-wrap">
            <div class="round-strip rr-strip" style={{ '--rounds': list.length }}>
              {list.map((s, i) => {
                const marks = [
                  s.source?.changes.termUp && 'var(--tier)',
                  (s.leaks ?? 0) > 0 && 'var(--leak)',
                  !!s.source?.changes.decisions.length && 'var(--accent)',
                ].filter(Boolean) as string[];
                return (
                  <button
                    type="button"
                    class={'round-chip' + (r === s ? ' active' : '')}
                    data-round={s.number}
                    aria-label={'第 ' + s.number + ' 回合'}
                    aria-pressed={r === s}
                    onKeyDown={(e) => step(e, i)}
                    onClick={() => pick(s.number)}
                  >
                    <span class="rc-num">{s.number}</span>
                    {marks.length > 0 && (
                      <span class="rc-marks">
                        {marks.map((c) => (
                          <i style={{ background: c }} />
                        ))}
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          </div>
          <div class="round-legend">
            <span>
              <i style={{ background: 'var(--tier)' }} />
              升本
            </span>
            <span>
              <i style={{ background: 'var(--leak)' }} />
              有漏怪
            </span>
            <span>
              <i style={{ background: 'var(--accent)' }} />
              特殊事件
            </span>
          </div>
          <div class="rr-round">
            <div class="rr-head">
              <h3>第 {r.number} 回合</h3>
              {r.source?.isBoss && (
                <span class="tag" title={r.source.summary.bossName || undefined}>
                  Boss 回合{r.source.summary.bossName ? ' · ' + r.source.summary.bossName : ''}
                </span>
              )}
              <span class="tag">
                上场 {r.board.length} · 精锐 {r.board.filter((u) => u.elite).length}
              </span>
              {r.source?.changes.decisions.map((d) => (
                <span class="tag ok">{d.pick}</span>
              ))}
              {r.source && !r.expenses && <span class="tag tag-warn">资金待核对</span>}
              {r.ms != null && (
                <button class="btn-accent" data-round-replay onClick={() => replay(r.ms!)}>
                  从本回合回放
                </button>
              )}
            </div>
            <div class="rr-body">
              <Formation r={r} review={review} />
              <div class="rr-right">
                <Group title={r.state && r.state.phase !== 'battle' ? '盟约 · 近似快照' : '开战盟约'}>
                  {r.bonds.length ? <RoundBonds r={r} /> : <div class="rr-empty">没有已激活的盟约记录</div>}
                </Group>
                <RoundNumbers r={r} coop={coop} />
                <Group title="商店操作">{r.source ? <Shop r={r} /> : null}</Group>
                <Events r={r} />
                <Group title="阵容与装备变化">
                  {r.notes.length > 0 ? (
                    <div class="rr-chips">
                      {r.notes.map((n) => (
                        <span class="rr-chip">{n}</span>
                      ))}
                    </div>
                  ) : null}
                </Group>
              </div>
            </div>
          </div>
        </div>
      </section>
    </>
  );
}
function Events({ r }: { r: Round }) {
  const body = RoundEvents({ r });
  return body ? <Group title="事件与奖励">{body}</Group> : null;
}
interface BarProps {
  favorites: Favorites;
  /** 没有对局时是实时画面。 */
  match?: Match;
  review?: MatchReview;
  board: boolean;
  dev: boolean;
  /** 已同步过森空岛，才提示这一局有没有对应战绩。 */
  synced: boolean;
  onReview: () => void;
  onBoard: () => void;
  guide: () => void;
}
/** 单局页的顶栏，复盘分析与棋盘回放共用。 */
export function MatchBar({ match: m, review, board, dev, favorites, synced, onReview, onBoard, guide }: BarProps) {
  if (!m)
    return (
      <header class="match-bar">
        <b class="mb-title">实时画面</b>
        <button class="btn-ghost mb-end" data-board-back onClick={onReview}>
          返回复盘
        </button>
      </header>
    );
  const gaps = roundSpans(m.missing ?? []);
  const strategy = review?.strategy;
  const isRandomBand = strategy?.initialBandId === 'band_random' || m.official?.strategyId === 'band_random';
  const titleText = isRandomBand
    ? m.strategy
    : strategy?.switched.length
      ? [...strategy.switched.map((s) => s.band), strategy.band].join(' → ')
      : m.strategy;
  const randomRounds = strategy?.roundCommands?.length
    ? strategy.roundCommands
    : (review?.rounds ?? [])
        .map((r) => ({ round: r.round, id: r.preBattleState.command?.id ?? '', band: r.summary.commandBand ?? '', name: r.summary.commandName ?? '' }))
        .filter((c) => c.id !== 'aceffect_band_72' && (c.band || c.name));
  const titleTip = isRandomBand && randomRounds.length
    ? `${m.strategy}：${randomRounds.map((c) => `R${c.round} ${c.band || c.name}`).join(' → ')}`
    : titleText;
  const durationMs = review?.meta.durationMs ?? m.durationMs;
  const source = m.demo ? '' : m.official ? '森空岛已同步' : m.file && synced ? '森空岛未同步' : '';
  return (
    <header class={'match-bar ' + m.result}>
      <div class="mb-result">
        <b>{m.interrupted ? '中断保存' : resultLabel[m.result]}</b>
        <span>R{m.max || review?.rounds.at(-1)?.round || 0}</span>
        {m.secretFailed && (
          <em class="mb-secret-miss" title="常规 Boss 已击杀通关，隐秘 Boss 未通过">
            隐秘未通过
          </em>
        )}
      </div>
      <Strategy name={m.strategy} size={32} />
      <h1 class="mb-title" title={titleTip}>
        {titleText}
      </h1>
      <div class="mb-meta">
        {[m.mode, m.difficulty, durationMs ? mmss(durationMs) : '', m.date].filter(Boolean).map((t) => (
          <span>{t}</span>
        ))}
      </div>
      <div class="mb-end">
        {m.missing && (
          <span class="tag tag-warn" title={'没有录到 ' + gaps + '，整局漏怪、兜怪和消费无法统计'}>
            记录不全 · 缺 {gaps.split('、').length > 2 ? m.missing.length + ' 个回合' : gaps}
          </span>
        )}
        {m.demo && <span class="tag tag-warn">演示数据</span>}
        {source && <span class={'tag ' + (m.official ? 'ok' : '')}>{source}</span>}
        {!m.file && m.official && <span class="tag">仅结算概要</span>}
        {m.file && !m.demo && (
          <>
            {dev && !board && (
              <button class="btn-ghost" onClick={guide}>
                制作攻略
              </button>
            )}
            <FavoriteButton match={m} favorites={favorites} />
            <nav class="view-tabs">
              <button type="button" aria-pressed={!board} class={board ? '' : 'active'} onClick={onReview}>
                复盘分析
              </button>
              <button type="button" data-replay aria-pressed={board} class={board ? 'active' : ''} onClick={onBoard}>
                棋盘回放
              </button>
            </nav>
          </>
        )}
      </div>
    </header>
  );
}
interface Props {
  match: Match;
  review?: MatchReview;
  replay: (ms: number) => void;
  error: string;
}
const resultLabel = { win: '通关', loss: '失败', unknown: '胜负未知' };
const mmss = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
};
export function Detail({ match: m, review, replay, error }: Props) {
  const isRandomBand = review?.strategy?.initialBandId === 'band_random' || m.official?.strategyId === 'band_random';
  const list = useMemo(() => m.demo ?? (review ? roundsOf(review, isRandomBand) : []), [review, m.demo, isRandomBand]);
  const last = list.at(-1);
  // 没录到开局时不知道模式，出现过协防就一定是联机。
  const coop = m.mode === '联机' || (!m.mode && list.some((r) => r.source?.summary.assist));
  const stat = (label: string, value: preact.ComponentChildren, color: string) => ({
    label,
    value,
    color,
    dim: value == null,
  });
  const total = (label: string, value: number | undefined, color: string, key: 'leaks' | 'cover' | 'expenses') => ({
    ...stat(label, value, color),
    title: value == null ? blankReason(m, list, key) : undefined,
  });
  const bossStat = (n: 14 | 15, value?: number | null) => {
    const row = review && list.find((r) => r.number === n);
    const share = row ? roundDamage(review, row).share : null;
    const shareText = value != null && share != null ? '占全队 ' + (share * 100).toFixed(1) + '%' : '';
    const note = n === 15 && m.secretFailed
      ? shareText ? `${shareText} · 未通过` : '隐秘未通过'
      : shareText || undefined;
    return {
      ...stat('R' + n + ' Boss 伤害', value != null ? <Short v={value} /> : null, 'var(--accent)'),
      note,
    };
  };
  const stats: Array<ReturnType<typeof stat> & { note?: string; hint?: string; title?: string }> = [
    total('漏怪', m.leaks, 'var(--leak)', 'leaks'),
    ...(coop ? [total('兜怪', m.cover, 'var(--cover)', 'cover')] : []),
    {
      ...total('整局消费 · G', m.spent, 'var(--gold)', 'expenses'),
      note: m.spentGap ? '含 ' + m.spentGap + ' G 差额' : undefined,
      hint: gapHint + '整局消费可能有同等大小的误差。',
    },
    stat('最终商店等级', last?.tier, 'var(--tier)'),
    bossStat(14, m.boss14),
    bossStat(15, m.boss15),
  ];
  return (
    <div class="detail-view">
      <section class="match-stats" aria-label="本局数据" style={{ '--n': stats.length }}>
        {stats.map((st) => (
          <div class={'stat' + (st.dim ? ' dim' : '')} title={st.title}>
            <div class="stat-label">
              <i style={{ background: st.color }} />
              <span>{st.label}</span>
            </div>
            <div class="stat-value">{st.value ?? '—'}</div>
            {st.note && (
              <div class="stat-note" title={st.hint}>
                {st.note}
              </div>
            )}
          </div>
        ))}
      </section>
      {error && <p class="tag tag-warn">{error}</p>}
      {!m.file && m.official && (
        <section class="card official-card">
          <div class="card-head">
            <div class="card-title-group">
              <h2>森空岛 · 结算</h2>
            </div>
          </div>
          <div class="squad-cov-group">
            {m.official.bonds.map((b) => (
              <div class="squad-cov-item">
                <BondIcon bond={{ id: b.id, stack: b.layer, name: b.name }} size={34} />
                <span class="squad-cov-name">{b.name}</span>
              </div>
            ))}
          </div>
          <p>未匹配到唯一的本地对局文件，仅提供结算概要。</p>
        </section>
      )}
      {review && <MatchConfig review={review} />}
      <Squad match={m} review={review} list={list} />
      {list.length ? (
        <Rounds review={review} list={list} coop={coop} replay={replay} official={m.official} />
      ) : (
        m.file && !error && <p>{review ? '没有逐回合数据' : '正在读取回合…'}</p>
      )}
    </div>
  );
}
