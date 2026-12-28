import { useEffect, useMemo, useState } from 'preact/hooks';
import type { SimViewState, ViewState } from '@shared/types';

interface Props {
  state: ViewState;
  sim: SimViewState | null;
  assetsBase?: string;
  unlocked?: boolean;
  hasR14Recap?: boolean;
  onOpenR14Recap?: () => void;
}

type LimitRow = NonNullable<SimViewState['limits']>[number];
type LimitTimeline = NonNullable<LimitRow['timeline']>;

const LIMIT_CAP = 300_000;

const UNIT_PALETTE = [
  { color: '#38bdf8', bg: 'linear-gradient(180deg, #0284c7 0%, #0369a1 100%)', glow: 'rgba(56, 189, 248, 0.72)' },
  { color: '#f59e0b', bg: 'linear-gradient(180deg, #d97706 0%, #b45309 100%)', glow: 'rgba(245, 158, 11, 0.72)' },
  { color: '#34d399', bg: 'linear-gradient(180deg, #059669 0%, #047857 100%)', glow: 'rgba(52, 211, 153, 0.68)' },
  { color: '#a78bfa', bg: 'linear-gradient(180deg, #7c3aed 0%, #6d28d9 100%)', glow: 'rgba(167, 139, 250, 0.68)' },
  { color: '#94a3b8', bg: 'linear-gradient(180deg, #475569 0%, #334155 100%)', glow: 'rgba(148, 163, 184, 0.55)' },
];

const SHORT_NAMES: Record<string, string> = {
  赤刃明宵陈: '火陈',
  '维娜·维多利亚': '维娜',
  涤火杰西卡: '杰西卡',
};

// 低于 30 万上限时不向 30.0万 进位，避免 299,999 逼近行误显为 30.0万（与 Math.ceil 判限口径一致）。
function fmtWan(value: number): string {
  if (value >= 10_000) {
    if (Math.ceil(value) < LIMIT_CAP && value >= 299_500) {
      return `${(Math.floor(value / 1000) / 10).toFixed(1)}万`;
    }
    return `${(value / 10_000).toFixed(1)}万`;
  }
  return String(Math.round(value));
}

function fmtShort(value: number): string {
  if (value >= 1_000_000) return `${Math.round(value / 10_000)}万`;
  if (value >= 10_000) return fmtWan(value);
  return String(Math.round(value));
}

// 单击判限以向上取整后的整数为准，避免把 299999 四舍五入显示成 30 万。
function fmtExact(value: number): string {
  return Math.ceil(value).toLocaleString('en-US');
}

function fmtAvg(value: number): string {
  return Number.isInteger(value) ? String(value) : value.toFixed(1);
}

function fmtMul(mul: number, without?: number): string {
  if (without === 0 || mul >= 99) return '×∞';
  return `×${Number(mul.toFixed(2))}`;
}

function shortBoss(name: string): string {
  return name.replace(/^假想敌[：:]/, '');
}

function shortOp(name: string): string {
  if (SHORT_NAMES[name]) return SHORT_NAMES[name];
  return name.length > 4 ? name.slice(0, 4) : name;
}

function shortSkill(skill: string): string {
  if (skill === '元素伤害') return '元素';
  if (skill === '其他伤害') return '附伤';
  return skill.replace(/期间普攻$/, '普攻');
}

function rowKeyOf(row: LimitRow): string {
  return `${row.uid}:${row.skill}:${row.cause}`;
}

function buildAvatarMap(state: ViewState, seat: number | null): { byUid: Map<number, string>; byName: Map<string, string> } {
  const byUid = new Map<number, string>();
  const byName = new Map<string, string>();
  const player = seat != null ? state.players?.find((p) => p.seat === seat) : null;
  const list =
    player && (player.board.length || player.lineup.length)
      ? (player.board.length ? player.board : player.lineup)
      : state.board ?? [];
  for (const u of list) {
    if (!u.av) continue;
    if (u.id != null) byUid.set(u.id, u.av);
    if (u.n && !byName.has(u.n)) byName.set(u.n, u.av);
  }
  return { byUid, byName };
}

function avatarUrl(assetsBase: string | undefined, av: string | undefined): string {
  return assetsBase && av ? `${assetsBase}/operator-avatars/${encodeURIComponent(av)}.png` : '';
}

function bossIconUrl(assetsBase: string | undefined, enemyId: string | undefined): string {
  return assetsBase && enemyId ? `${assetsBase}/enemy-icons/${encodeURIComponent(enemyId)}.png` : '';
}

function OpAvatar({ src, alt, size, cls = 'ov-bp-av' }: { src: string; alt: string; size?: number; cls?: string }) {
  if (!src) return null;
  return (
    <img
      class={cls}
      src={src}
      alt={alt}
      width={size}
      height={size}
      onError={(ev) => {
        (ev.currentTarget as HTMLImageElement).style.display = 'none';
      }}
    />
  );
}

function pendingText(sim: SimViewState | null): string {
  if (sim?.status === 'disabled') return '推演已关闭';
  if (sim?.status === 'unavailable') return '推演服务不可用';
  if (sim?.status === 'error') return sim.error || '推演失败';
  if (sim?.status === 'running' && sim.bossProgress) {
    const { seconds, damage: total, remaining } = sim.bossProgress;
    return `已推演 ${seconds} 秒 · 累计 ${fmtWan(total)} · 血池剩余 ${remaining}%`;
  }
  if (sim?.status === 'running') return '正在推演…';
  return sim?.reason || '等待首领和阵容数据';
}

interface SimLimitMetrics {
  factor: number;
  peak: number;
  count: number;
  loss: number;
  status: 'capped' | 'near' | 'safe';
  pts: Array<{ t: number; dph: number; base: number | null; label: string; inSkill: boolean }>;
}

function computeLimitMetrics(row: LimitRow, disabledSet: Set<string>, rKey: string): SimLimitMetrics {
  const details = row.sourceDetails ?? [];
  const offItems = details.filter((s) => s.mul > 1 && disabledSet.has(`${rKey}:${s.label}`));
  const hasZero = offItems.some((s) => Number.isFinite(s.without) && s.without <= 0);
  let div = 1;
  for (const s of offItems) div *= s.mul;
  const factor = hasZero ? 0 : 1 / div;

  // 先基于当前行的 peak / sourceDetails 估算拆拐峰值，避免混入跨技能点或多拐反涨。
  let peak: number;
  if (offItems.length === 0) {
    peak = row.peak;
  } else if (hasZero) {
    peak = 0;
  } else if (offItems.length === 1 && Number.isFinite(offItems[0].without)) {
    peak = Math.max(0, Math.min(row.peak, offItems[0].without));
  } else {
    const upper = Math.min(row.peak, ...offItems.filter((s) => Number.isFinite(s.without)).map((s) => s.without));
    const est = Math.max(row.base ?? 0, Math.round(row.peak * factor));
    peak = Math.max(0, Math.min(upper, est));
  }

  const ptFactor =
    offItems.length === 0
      ? 1
      : peak === 0
        ? 0
        : offItems.length === 1 && row.peak > 0
          ? peak / row.peak
          : factor;

  const rawPts = row.timeline?.points ?? [];
  const pts = rawPts.map(([t, dph, base, label, inSkill]) => ({
    t,
    base,
    label,
    inSkill: inSkill === 1,
    dph:
      ptFactor === 1
        ? dph
        : ptFactor === 0
          ? 0
          : Math.max(Math.min(base ?? 0, peak), Math.round(dph * ptFactor)),
  }));

  // 保持与多种子 row.count / row.loss 同口径，按限伤点比例缩放且杜绝 ×1 · -0。
  let count: number;
  let loss: number;
  if (offItems.length === 0) {
    count = row.count;
    loss = row.loss;
  } else if (Math.ceil(peak) < LIMIT_CAP) {
    count = 0;
    loss = 0;
  } else {
    const rawCapped = rawPts.filter((p) => Math.ceil(p[1]) >= LIMIT_CAP).length;
    const simCapped = pts.filter((p) => Math.ceil(p.dph) >= LIMIT_CAP).length;
    const keepRatio = rawCapped > 0 ? Math.max(0, Math.min(1, simCapped / rawCapped)) : 1;
    count = row.count > 0 ? Math.max(1, Math.round(row.count * keepRatio)) : 1;
    const effRatio = row.count > 0 ? count / row.count : 1;
    loss = row.loss > 0 ? Math.max(Math.round(peak), Math.round(row.loss * ptFactor * effRatio)) : Math.round(peak * count);
  }

  const status: SimLimitMetrics['status'] =
    Math.ceil(peak) >= LIMIT_CAP ? 'capped' : Math.ceil(peak) >= LIMIT_CAP * 0.9 ? 'near' : 'safe';
  return { factor: ptFactor, peak, count, loss, status, pts };
}

function gaugeCoords(base: number | null, peak: number): { capPct: number; basePct: number; peakPct: number } {
  const safePeak = Math.max(peak || 0, base ?? 0, 1);
  const safeBase = Math.max(0, Math.min(base ?? safePeak, safePeak));
  if (safePeak <= LIMIT_CAP) {
    const capPct = 90;
    const map = (v: number) => Math.min(capPct, (v / LIMIT_CAP) * capPct);
    return { capPct, basePct: map(safeBase), peakPct: map(safePeak) };
  }
  const ratio = safePeak / LIMIT_CAP;
  const capPct = Math.max(24, Math.min(56, 100 / Math.pow(ratio, 0.48)));
  const map = (v: number) => {
    if (v <= LIMIT_CAP) return (v / LIMIT_CAP) * capPct;
    return capPct + (Math.log(v / LIMIT_CAP) / Math.log(ratio)) * (100 - capPct);
  };
  return { capPct, basePct: map(safeBase), peakPct: 100 };
}

interface TimelineChartProps {
  chartId: string;
  row: LimitRow;
  timeline: LimitTimeline;
  metrics: SimLimitMetrics;
}

function LimitTimelineChart({ chartId, row, timeline, metrics }: TimelineChartProps) {
  const [scrubIdx, setScrubIdx] = useState<number | null>(null);
  useEffect(() => {
    setScrubIdx(null);
  }, [timeline]);
  const W = 360;
  const H = 88;
  const padL = 4;
  const padR = 4;
  const padT = 8;
  const padB = 15;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;
  const dur = Math.max(1, timeline.duration || 40);
  const maxPt = metrics.pts.reduce((m, p) => Math.max(m, p.dph), 0);
  const maxY = Math.max(LIMIT_CAP * 1.25, row.peak * 1.12, maxPt * 1.08);
  const xOf = (t: number) => padL + (Math.min(dur, Math.max(0, t)) / dur) * plotW;
  const yOf = (v: number) => padT + plotH - (Math.min(Math.max(0, v), maxY) / maxY) * plotH;
  const capY = yOf(LIMIT_CAP);
  const baseLineY = padT + plotH;

  const { dphPath, dphArea, basePath, instantPts } = useMemo(() => {
    const pts = metrics.pts;
    if (!pts.length) return { dphPath: '', dphArea: '', basePath: '', instantPts: [] as typeof pts };
    const line = pts.map((p, i) => `${i === 0 ? 'M' : 'L'}${xOf(p.t).toFixed(1)},${yOf(p.dph).toFixed(1)}`).join(' ');
    const area = `${line} L${xOf(pts[pts.length - 1].t).toFixed(1)},${baseLineY.toFixed(1)} L${xOf(pts[0].t).toFixed(1)},${baseLineY.toFixed(1)} Z`;
    const basePts = pts.filter((p) => p.base != null);
    const bLine =
      basePts.length >= 2
        ? basePts.map((p, i) => `${i === 0 ? 'M' : 'L'}${xOf(p.t).toFixed(1)},${yOf(p.base!).toFixed(1)}`).join(' ')
        : '';
    const inst = timeline.skillWindows.length === 0 ? pts.filter((p) => p.inSkill) : [];
    return { dphPath: line, dphArea: area, basePath: bLine, instantPts: inst };
  }, [metrics.pts, timeline.skillWindows.length, dur, maxY]);

  const scrubPt = scrubIdx != null ? metrics.pts[scrubIdx] ?? null : null;
  const clipAbove = `ov-bp-ca-${chartId}`;
  const clipBelow = `ov-bp-cb-${chartId}`;

  const onMove = (e: MouseEvent) => {
    if (!metrics.pts.length) return;
    const svg = e.currentTarget as SVGSVGElement | null;
    if (!svg) return;
    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0) return;
    const svgX = ((e.clientX - rect.left) / rect.width) * W;
    const t = Math.max(0, Math.min(1, (svgX - padL) / plotW)) * dur;
    let best = 0;
    let bestDist = Infinity;
    for (let i = 0; i < metrics.pts.length; i++) {
      const dist = Math.abs(metrics.pts[i].t - t);
      if (dist < bestDist) {
        bestDist = dist;
        best = i;
      }
    }
    setScrubIdx(best);
  };

  return (
    <div class="ov-bp-chart">
      <div class="ov-bp-chart-head mono">
        {scrubPt ? (
          <>
            <span class="ov-bp-chart-time">
              {scrubPt.t.toFixed(1)}s ·{' '}
              <span class={scrubPt.inSkill ? 'is-skill' : ''}>{scrubPt.label || (scrubPt.inSkill ? timeline.skillTag : '普攻')}</span>
            </span>
            <span class={Math.ceil(scrubPt.dph) >= LIMIT_CAP ? 'is-cap' : 'is-ok'}>
              {fmtWan(scrubPt.dph)}
              {scrubPt.base != null && <span class="ov-bp-chart-sub"> / 本体{fmtWan(scrubPt.base)}</span>}
            </span>
          </>
        ) : (
          <>
            <span class="ov-bp-chart-sub">
              {row.base != null ? <>本体 <strong class="ov-bp-sky">{fmtWan(row.base)}</strong></> : '去拐待确认'}
            </span>
            <span class={metrics.status === 'capped' ? 'is-cap' : metrics.status === 'near' ? 'is-near' : 'is-safe'}>
              峰 {fmtWan(metrics.peak)}
            </span>
          </>
        )}
      </div>

      <svg
        class="ov-bp-svg"
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        onMouseMove={onMove}
        onMouseLeave={() => setScrubIdx(null)}
      >
        <defs>
          <clipPath id={clipAbove}>
            <rect x={padL} y={0} width={plotW} height={Math.max(0, capY).toFixed(1)} />
          </clipPath>
          <clipPath id={clipBelow}>
            <rect x={padL} y={capY.toFixed(1)} width={plotW} height={Math.max(0, baseLineY - capY + 2).toFixed(1)} />
          </clipPath>
        </defs>

        {timeline.skillWindows.map(([t0, t1], i) => {
          const x0 = xOf(t0);
          const x1 = xOf(t1);
          const w = Math.max(2, x1 - x0);
          return (
            <g key={i}>
              <rect x={x0.toFixed(1)} y={padT} width={w.toFixed(1)} height={plotH} fill="rgba(251, 191, 36, 0.12)" />
              <rect x={x0.toFixed(1)} y={(baseLineY + 2).toFixed(1)} width={w.toFixed(1)} height={4} rx={1.5} fill="#fbbf24" opacity="0.92" />
            </g>
          );
        })}

        <line
          x1={padL}
          y1={(baseLineY + 4).toFixed(1)}
          x2={W - padR}
          y2={(baseLineY + 4).toFixed(1)}
          stroke="rgba(148,163,184,0.28)"
          stroke-width="1.5"
        />

        {instantPts.map((p, i) => (
          <circle key={i} cx={xOf(p.t).toFixed(1)} cy={(baseLineY + 4).toFixed(1)} r="1.8" fill="#fbbf24" opacity="0.9" />
        ))}

        {dphArea && <path d={dphArea} fill="rgba(56, 189, 248, 0.12)" clip-path={`url(#${clipBelow})`} />}
        {dphArea && <path d={dphArea} fill="rgba(244, 63, 94, 0.34)" clip-path={`url(#${clipAbove})`} />}
        {basePath && <path d={basePath} fill="none" stroke="rgba(56, 189, 248, 0.72)" stroke-width="1.3" stroke-dasharray="3 2.5" />}
        {dphPath && (
          <path
            d={dphPath}
            fill="none"
            stroke={metrics.status === 'near' ? '#fbbf24' : '#38bdf8'}
            stroke-width="1.8"
            stroke-linejoin="round"
            clip-path={`url(#${clipBelow})`}
          />
        )}
        {dphPath && (
          <path
            d={dphPath}
            fill="none"
            stroke="#fb7185"
            stroke-width="2.1"
            stroke-linejoin="round"
            clip-path={`url(#${clipAbove})`}
          />
        )}

        <line
          x1={padL}
          y1={capY.toFixed(1)}
          x2={W - padR}
          y2={capY.toFixed(1)}
          stroke="#fda4af"
          stroke-width="1.2"
          stroke-dasharray="4 3"
        />
        <text
          x={W - padR - 2}
          y={Math.max(10, capY - 2.5).toFixed(1)}
          text-anchor="end"
          fill="#fecdd3"
          font-size="9.5"
          font-weight="800"
          class="mono"
        >
          30万
        </text>

        <text x={padL + 1} y={H - 1} fill="#64748b" font-size="9" class="mono">0s</text>
        {timeline.skillWindows.map(([t0, t1], i) => {
          const x0 = xOf(t0);
          const x1 = xOf(t1);
          const mid = (x0 + x1) / 2;
          if (x1 - x0 < 22 || mid < 26 || mid > W - 34) return null;
          return (
            <text key={i} x={mid.toFixed(1)} y={H - 1} text-anchor="middle" fill="#fde68a" font-size="9" font-weight="700" class="mono">
              {timeline.skillTag}
            </text>
          );
        })}
        <text x={W - padR - 1} y={H - 1} text-anchor="end" fill="#64748b" font-size="9" class="mono">
          {dur.toFixed(0)}s
        </text>

        {scrubPt && (
          <>
            <line
              x1={xOf(scrubPt.t).toFixed(1)}
              y1={padT}
              x2={xOf(scrubPt.t).toFixed(1)}
              y2={baseLineY}
              stroke="rgba(255,255,255,0.68)"
              stroke-width="1"
              stroke-dasharray="2 2"
            />
            <circle
              cx={xOf(scrubPt.t).toFixed(1)}
              cy={yOf(scrubPt.dph).toFixed(1)}
              r="3.4"
              fill={Math.ceil(scrubPt.dph) >= LIMIT_CAP ? '#fb7185' : '#38bdf8'}
              stroke="#ffffff"
              stroke-width="1.2"
            />
          </>
        )}
      </svg>
    </div>
  );
}

export function BossPredictWidget({ state, sim, assetsBase, unlocked = false, hasR14Recap = false, onOpenR14Recap }: Props) {
  const isBossRound = state.round === 14 || state.round === 15;
  const target = sim?.bossSelectedSeat ?? state.viewingSeat ?? state.mySeat ?? null;
  const viewing = target != null && target !== state.mySeat;
  // 帧和推演走不同 IPC，换波、切换观战和重新摆阵期间不能串用旧结果。
  const matching =
    isBossRound &&
    sim?.round === state.round &&
    !sim.isFutureWave &&
    !sim.stale &&
    (target != null ? sim.seat === target : sim.isSelf);
  const current = matching && (sim.status === 'ready' || sim.status === 'running') ? sim : null;
  const boss = current?.boss;
  const limits = current?.limits ?? boss?.limits ?? [];

  const [hoverUid, setHoverUid] = useState<number | null>(null);
  const [swapFooter, setSwapFooter] = useState(false);
  const [pinnedLimitKey, setPinnedLimitKey] = useState<string | null>(null);
  const [dismissedHoverKey, setDismissedHoverKey] = useState<string | null>(null);
  const [flipUpKeys, setFlipUpKeys] = useState<Record<string, boolean>>({});
  const [disabledBuffs, setDisabledBuffs] = useState<Set<string>>(() => new Set());

  // 非 Boss 回合切换为 'inactive'，确保跨局再次进入 R14 同座位时状态彻底重置且符合 Hooks 规则。
  const contextKey = isBossRound ? `${state.round}:${target ?? 'self'}` : 'inactive';
  useEffect(() => {
    setHoverUid(null);
    setSwapFooter(false);
    setPinnedLimitKey(null);
    setDismissedHoverKey(null);
    setFlipUpKeys({});
    setDisabledBuffs(new Set());
  }, [contextKey]);

  const avatars = useMemo(() => buildAvatarMap(state, target), [state.players, state.board, target]);
  const ranked = useMemo(() => (boss ? [...boss.units].sort((a, b) => b.damage - a.damage) : []), [boss]);
  const totalDmg = useMemo(() => Math.max(1, ranked.reduce((s, u) => s + u.damage, 0)), [ranked]);
  const activeUnits = useMemo(() => ranked.filter((u) => u.damage > 0), [ranked]);
  const seeds = Math.max(1, boss?.seeds ?? 1);
  const fallen = useMemo(
    () =>
      ranked
        .filter((u) => (u.avgDeaths ?? u.deaths / seeds) > 0)
        .sort((a, b) => (b.avgDeaths ?? b.deaths / seeds) - (a.avgDeaths ?? a.deaths / seeds)),
    [ranked, seeds],
  );
  const totalAvgDeaths = useMemo(
    () => fallen.reduce((s, u) => s + (u.avgDeaths ?? u.deaths / seeds), 0),
    [fallen, seeds],
  );

  if (!isBossRound) return null;

  const getAv = (uid: number, name: string) => avatarUrl(assetsBase, avatars.byUid.get(uid) ?? avatars.byName.get(name));
  const top5 = activeUnits.slice(0, 5);
  const restDmg = activeUnits.slice(5).reduce((s, u) => s + u.damage, 0);
  const restPct = (restDmg / totalDmg) * 100;

  const missing = Boolean(boss && boss.participants < boss.expected);
  const isSolo = Boolean(boss && boss.expected === 1 && !state.modeId?.startsWith('mode_multi_'));
  const poolPct = boss && boss.poolHp > 0 ? (100 * boss.meanDamage) / boss.poolHp : null;
  const bossName = state.boss?.name || 'Boss';
  const bossImgSrc = bossIconUrl(assetsBase, state.boss?.enemyId);
  const focusUnit = hoverUid != null && swapFooter ? activeUnits.find((u) => u.uid === hoverUid) ?? null : null;

  const checkFlipUp = (rKey: string, el: HTMLElement | null) => {
    if (!el || typeof window === 'undefined') return;
    const rect = el.getBoundingClientRect();
    const scale = el.offsetHeight > 0 ? rect.height / el.offsetHeight : 1;
    const popEl = el.closest?.('.ov-bp-spark-wrap')?.querySelector?.('.ov-bp-spark-pop') as HTMLElement | null;
    const popH = popEl ? popEl.getBoundingClientRect().height : 0;
    const needH = (popH > 0 ? popH : 185 * scale) + 8 * scale;
    const shouldFlip = rect.bottom + needH > window.innerHeight && rect.top > needH;
    setFlipUpKeys((prev) => (Boolean(prev[rKey]) === shouldFlip ? prev : { ...prev, [rKey]: shouldFlip }));
  };

  const toggleBuff = (rKey: string, label: string) => {
    setDisabledBuffs((prev) => {
      const next = new Set(prev);
      const k = `${rKey}:${label}`;
      if (next.has(k)) next.delete(k);
      else next.add(k);
      return next;
    });
    // 在缩略波形浮层内点击乘区试算时自动锁定该行，防止交互中收起。
    setDismissedHoverKey(null);
    setPinnedLimitKey(rKey);
  };

  const titleText = viewing
    ? `R${state.round} 队友 ${target}P · ${shortBoss(bossName)}`
    : `R${state.round} · ${shortBoss(bossName)}`;

  return (
    <div class={`ov-card ov-boss-predict ${missing || (boss && !boss.kills) ? 'is-warn-top' : ''}`}>
      {/* 极简顶栏 */}
      <div class="ov-row ov-bp-head">
        <div class="ov-bp-head-l">
          <span
            class={`ov-bp-dot ${sim?.status === 'running' ? 'is-running' : boss?.kills ? 'is-ok' : ''}`}
          />
          {bossImgSrc && (
            <img
              class="ov-bp-boss-av"
              src={bossImgSrc}
              alt={bossName}
              onError={(ev) => {
                const img = ev.currentTarget as HTMLImageElement;
                const baseId = state.boss?.enemyId?.replace(/_2$/, '');
                if (baseId && baseId !== state.boss?.enemyId && !img.dataset.fb) {
                  img.dataset.fb = '1';
                  img.src = bossIconUrl(assetsBase, baseId);
                } else {
                  img.style.display = 'none';
                }
              }}
            />
          )}
          <span class="ov-title ov-bp-clip" title={bossName}>
            {titleText}
          </span>
          {boss && (
            <span
              class={`mono ov-bp-part ${missing ? 'is-warn' : ''}`}
              title={sim?.status === 'running' ? '继续采样…' : `推演耗时 ${Math.round(boss.elapsedMs)} ms`}
            >
              {isSolo ? '单人' : `${missing ? '缺快照 ' : ''}${boss.participants}/${boss.expected}`}
            </span>
          )}
        </div>
        <div class="ov-bp-head-r">
          {fallen.length > 0 && (
            <span class="ov-bp-death-wrap" data-interactive-surface="1">
              <span class="ov-bp-pill is-rose mono">⚠ 阵亡风险 {fmtAvg(totalAvgDeaths)}</span>
              <div class="ov-bp-death-pop">
                {fallen.map((u) => {
                  const avg = u.avgDeaths ?? u.deaths / seeds;
                  const rate = u.deathRate ?? Math.round((Math.min(u.deaths, seeds) / seeds) * 100);
                  return (
                    <div key={u.uid} class="ov-bp-death-row">
                      <span class="ov-bp-death-name">
                        <OpAvatar src={getAv(u.uid, u.name)} alt={u.name} size={15} />
                        <span class="ov-bp-clip">{u.name}</span>
                      </span>
                      <span class="mono ov-bp-death-val">
                        <strong>{fmtAvg(avg)}</strong>
                        <small>{rate}%</small>
                      </span>
                    </div>
                  );
                })}
              </div>
            </span>
          )}
          {hasR14Recap && onOpenR14Recap && (
            <button
              type="button"
              data-direct-click="1"
              class="ov-btn ov-btn-direct ov-boss-rbtn"
              title="切回查看 R14 Boss 伤害战报（免解锁直点）"
              onClick={onOpenR14Recap}
            >
              R14 战报
            </button>
          )}
        </div>
      </div>

      {boss ? (
        <>
          {/* 核心结论行 + 细血池条 */}
          <div class="ov-row ov-bp-hero">
            <div class="ov-bp-hero-l">
              <strong class="mono ov-bp-total" title={`场均伤害 ${fmtExact(boss.meanDamage)}`}>
                {fmtWan(boss.meanDamage)}
              </strong>
              <span class="mono ov-bp-range">
                {fmtShort(boss.minDamage)}–{fmtShort(boss.maxDamage)}
              </span>
            </div>
            <div class="ov-bp-hero-r">
              <span class="mono ov-bp-pool" title={boss.poolHp > 0 ? `Boss 血池 ${fmtWan(boss.poolHp)}` : '血池未知'}>
                {poolPct != null ? `${poolPct.toFixed(1)}%` : '—'}
              </span>
              <span
                class={`ov-bp-pill mono ${boss.kills ? 'is-ok' : 'is-warn'}`}
                title={sim?.status === 'running' ? '继续采样…' : `耗时 ${Math.round(boss.elapsedMs)} ms`}
              >
                {boss.killSec != null ? `${boss.killSec.toFixed(1)}s` : '未杀'} · {boss.kills}/{boss.seeds}
                {sim?.status === 'running' ? '…' : ''}
              </span>
            </div>
          </div>
          {poolPct != null && (
            <div class="ov-bp-pool-track">
              <div class="ov-bp-pool-fill" style={{ width: `${Math.min(100, poolPct)}%` }} />
            </div>
          )}

          {/* 堆叠彩色占比条 + 单行 Top 3 芯片（悬停芯片不隐藏自身，零抽搐） */}
          {activeUnits.length > 0 && (
            <>
              <div
                class={`ov-bp-stack ${hoverUid != null ? 'has-hover' : ''}`}
                data-interactive-surface="1"
                title={ranked.map((u, i) => `${i + 1}. ${u.name}  ${Math.round(u.damage)}`).join('\n')}
                onMouseLeave={() => {
                  setHoverUid(null);
                  setSwapFooter(false);
                }}
              >
                {top5.map((u, idx) => {
                  const pct = Math.max(2.5, (u.damage / totalDmg) * 100);
                  const pal = UNIT_PALETTE[idx % UNIT_PALETTE.length];
                  const av = getAv(u.uid, u.name);
                  const showFull = pct >= 26;
                  const showName = !showFull && pct >= 14;
                  return (
                    <div
                      key={u.uid}
                      class={`ov-bp-seg ${hoverUid === u.uid ? 'is-active' : ''}`}
                      style={{
                        width: `${pct.toFixed(2)}%`,
                        background: pal.bg,
                        '--seg-glow': pal.glow,
                      } as Record<string, string>}
                      onMouseEnter={() => {
                        setHoverUid(u.uid);
                        setSwapFooter(true);
                      }}
                    >
                      {pct >= 7 && <OpAvatar src={av} alt={u.name} cls="ov-bp-seg-av" />}
                      {(showFull || showName) && <span class="ov-bp-seg-name">{u.name}</span>}
                      {showFull && <span class="mono ov-bp-seg-pct">{Math.round(pct)}%</span>}
                    </div>
                  );
                })}
                {restPct >= 2 && (
                  <div
                    class="ov-bp-seg ov-bp-seg-rest"
                    style={{ width: `${restPct.toFixed(2)}%` }}
                    title={`其余 ${activeUnits.length - 5} 名干员 · ${fmtWan(restDmg)} (${restPct.toFixed(1)}%)`}
                    onMouseEnter={() => {
                      setHoverUid(null);
                      setSwapFooter(false);
                    }}
                  >
                    {restPct >= 10 && <span class="ov-bp-seg-name">其他</span>}
                  </div>
                )}
              </div>

              <div class="ov-bp-foot" data-interactive-surface="1">
                {focusUnit ? (
                  <div class="ov-bp-focus">
                    <OpAvatar src={getAv(focusUnit.uid, focusUnit.name)} alt={focusUnit.name} size={15} />
                    <span class="ov-bp-clip">{focusUnit.name}</span>
                    <strong class="mono">{fmtWan(focusUnit.damage)}</strong>
                    <span class="mono ov-bp-focus-pct">({((focusUnit.damage / totalDmg) * 100).toFixed(1)}%)</span>
                  </div>
                ) : (
                  <div class={`ov-bp-chips ${hoverUid != null ? 'has-hover' : ''}`}>
                    {activeUnits.slice(0, 3).map((u, idx) => {
                      const pal = UNIT_PALETTE[idx % UNIT_PALETTE.length];
                      return (
                        <span
                          key={u.uid}
                          class={`ov-bp-chip ${hoverUid === u.uid ? 'is-active' : ''}`}
                          title={`${u.name} · ${fmtExact(u.damage)} (${((u.damage / totalDmg) * 100).toFixed(1)}%)`}
                          onMouseEnter={() => {
                            setHoverUid(u.uid);
                            setSwapFooter(false);
                          }}
                          onMouseLeave={() => setHoverUid(null)}
                        >
                          <span class="ov-bp-chip-dot" style={{ background: pal.color }} />
                          <span>{shortOp(u.name)}</span>
                          <strong class="mono">{fmtShort(u.damage)}</strong>
                        </span>
                      );
                    })}
                  </div>
                )}
              </div>
            </>
          )}
          {boss.errors > 0 && <div class="ov-bp-warn">引擎异常 {boss.errors} 次</div>}
        </>
      ) : (
        <div class="ov-muted ov-bp-clip">{pendingText(matching || sim?.round == null ? sim : null)}</div>
      )}

      {/* 多行缩略波形限伤区：外层每位限伤项各占一行，悬停/点击固定弹出该项专属 DPH 时间轴 */}
      {limits.length > 0 && (
        <div class="ov-bp-sparks">
          {limits.map((row, idx) => {
            const rKey = rowKeyOf(row);
            const metrics = computeLimitMetrics(row, disabledBuffs, rKey);
            const pinned = pinnedLimitKey === rKey;
            const dismissed = dismissedHoverKey === rKey;
            const flipUp = Boolean(flipUpKeys[rKey]);
            const av = getAv(row.uid, row.name);
            const timeline = row.timeline;
            const statusCls = metrics.status === 'near' ? 'is-near' : metrics.status === 'safe' ? 'is-safe' : '';
            const details =
              row.sourceDetails && row.sourceDetails.length > 0
                ? row.sourceDetails
                : row.sources.map((label) => ({ label, mul: 1, without: row.peak }));

            // 迷你波形路径（≤ 48 点静态字符串）
            const miniW = 104;
            const miniH = 18;
            let miniPath = '';
            let miniCapY = 9;
            let miniBands: Array<[number, number]> = [];
            if (timeline && metrics.pts.length >= 2) {
              const dur = Math.max(1, timeline.duration || 40);
              const maxPt = metrics.pts.reduce((m, p) => Math.max(m, p.dph), 0);
              const maxY = Math.max(LIMIT_CAP * 1.25, row.peak * 1.12, maxPt * 1.08);
              const mx = (t: number) => (Math.min(dur, Math.max(0, t)) / dur) * miniW;
              const my = (v: number) => miniH - 3 - (Math.min(Math.max(0, v), maxY) / maxY) * (miniH - 5);
              miniCapY = my(LIMIT_CAP);
              miniPath = metrics.pts.map((p, i) => `${i === 0 ? 'M' : 'L'}${mx(p.t).toFixed(1)},${my(p.dph).toFixed(1)}`).join(' ');
              miniBands = timeline.skillWindows.map(([a, b]) => [mx(a), Math.max(1.5, mx(b) - mx(a))]);
            }
            const g = gaugeCoords(row.base, metrics.peak);

            return (
              <div
                key={rKey}
                class={`ov-bp-spark-wrap ${pinned ? 'is-open' : ''} ${dismissed ? 'is-dismissed' : ''}`}
                data-interactive-surface="1"
                onMouseEnter={(e) => checkFlipUp(rKey, e.currentTarget as HTMLElement)}
                onMouseLeave={() => {
                  if (dismissedHoverKey === rKey) setDismissedHoverKey(null);
                }}
              >
                <div
                  class={`ov-bp-spark-row ${statusCls}`}
                  data-direct-click="1"
                  title={`${row.name} ${row.skill} · 峰值 ${fmtExact(metrics.peak)}（悬停看曲线 · 点击固定）`}
                  onClick={(e) => {
                    if (unlocked) return;
                    checkFlipUp(rKey, e.currentTarget as HTMLElement);
                    if (pinnedLimitKey === rKey) {
                      setPinnedLimitKey(null);
                      setDismissedHoverKey(rKey);
                    } else {
                      setDismissedHoverKey(null);
                      setPinnedLimitKey(rKey);
                    }
                  }}
                >
                  <span class="ov-bp-spark-id">
                    <OpAvatar src={av} alt={row.name} size={15} />
                    <span class="ov-bp-spark-name">{shortOp(row.name)}</span>
                    <span class="mono ov-bp-spark-sk" title={row.skill}>{shortSkill(row.skill)}</span>
                  </span>

                  {miniPath ? (
                    <svg viewBox={`0 0 ${miniW} ${miniH}`} class="ov-bp-mini-svg">
                      {miniBands.map(([x, w], bi) => (
                        <rect key={bi} x={x.toFixed(1)} y={miniH - 2.5} width={w.toFixed(1)} height={2.2} rx={1} fill="#fbbf24" opacity="0.9" />
                      ))}
                      <line x1="0" y1={miniH - 1.4} x2={miniW} y2={miniH - 1.4} stroke="rgba(148,163,184,0.25)" stroke-width="1" />
                      <line x1="0" y1={miniCapY.toFixed(1)} x2={miniW} y2={miniCapY.toFixed(1)} stroke="#fda4af" stroke-width="0.9" stroke-dasharray="2.5 2" />
                      <path
                        d={miniPath}
                        fill="none"
                        stroke={metrics.status === 'capped' ? '#fb7185' : metrics.status === 'near' ? '#fbbf24' : '#34d399'}
                        stroke-width="1.5"
                        stroke-linejoin="round"
                      />
                    </svg>
                  ) : (
                    <div class="ov-bp-mini-gauge">
                      <div class="ov-bp-mini-base" style={{ width: `${g.basePct.toFixed(1)}%` }} />
                      <div
                        class={`ov-bp-mini-buff ${statusCls}`}
                        style={{ left: `${g.basePct.toFixed(1)}%`, width: `${Math.max(0, g.peakPct - g.basePct).toFixed(1)}%` }}
                      />
                      <span class="ov-bp-mini-cap" style={{ left: `${g.capPct.toFixed(1)}%` }} />
                    </div>
                  )}

                  <span class={`mono ov-bp-spark-val ${statusCls}`}>
                    <strong>{fmtWan(metrics.peak)}</strong>
                    {metrics.count > 0 && <small>×{metrics.count}</small>}
                  </span>
                </div>

                {/* 单干员专属放大浮层 */}
                <div class={`ov-bp-spark-pop ${statusCls} ${flipUp ? 'is-flip-up' : ''}`}>
                  <div class="ov-row ov-bp-pop-head">
                    <span class="ov-bp-pop-title">
                      <OpAvatar src={av} alt={row.name} size={16} />
                      <strong class="ov-bp-clip">{row.name}</strong>
                      <span class="mono ov-bp-pop-sk">{row.skill}</span>
                    </span>
                    <span class="ov-bp-pop-stat mono">
                      {metrics.status === 'capped' ? (
                        <strong class="is-cap">
                          ×{metrics.count} · -{fmtShort(metrics.loss)}
                        </strong>
                      ) : metrics.status === 'near' ? (
                        <strong class="is-near">{Math.round((metrics.peak / LIMIT_CAP) * 100)}%</strong>
                      ) : (
                        <strong class="is-safe">安全</strong>
                      )}
                      {pinned && (
                        <button
                          type="button"
                          data-direct-click="1"
                          class="ov-bp-pop-close"
                          title="收起"
                          onClick={(e) => {
                            e.stopPropagation();
                            setPinnedLimitKey(null);
                            setDismissedHoverKey(rKey);
                          }}
                        >
                          ✕
                        </button>
                      )}
                    </span>
                  </div>

                  {timeline && metrics.pts.length >= 2 ? (
                    <LimitTimelineChart chartId={`${idx}-${row.uid}`} row={row} timeline={timeline} metrics={metrics} />
                  ) : (
                    <div
                      class="ov-bp-gauge"
                      title={
                        row.base != null
                          ? `去拐本体 ${fmtExact(row.base)} → 峰值 ${fmtExact(metrics.peak)}（限伤线 300,000）`
                          : `峰值 ${fmtExact(metrics.peak)}`
                      }
                    >
                      <span class={`ov-bp-gauge-lbl mono ${statusCls}`} style={{ left: `${g.capPct.toFixed(1)}%` }}>
                        30万
                      </span>
                      <span class="ov-bp-gauge-line" style={{ left: `${g.capPct.toFixed(1)}%` }} />
                      <div class="ov-bp-gauge-track">
                        <div class="ov-bp-gauge-base" style={{ width: `${g.basePct.toFixed(1)}%` }} />
                        {g.peakPct - g.basePct > 0.5 && (
                          <div
                            class={`ov-bp-gauge-buff ${statusCls}`}
                            style={{ left: `${g.basePct.toFixed(1)}%`, width: `${(g.peakPct - g.basePct).toFixed(1)}%` }}
                          />
                        )}
                        <span class="ov-bp-gauge-vl mono">
                          {row.base != null ? `本体 ${fmtWan(row.base)}` : '去拐未知'}
                        </span>
                        <span class="ov-bp-gauge-vr mono">{fmtWan(metrics.peak)}</span>
                      </div>
                    </div>
                  )}

                  {details.length > 0 && (
                    <div class="ov-bp-buffs">
                      {details.map((s) => {
                        const off = disabledBuffs.has(`${rKey}:${s.label}`);
                        const interactive = s.mul > 1.002;
                        return (
                          <button
                            key={s.label}
                            type="button"
                            data-direct-click={interactive ? '1' : undefined}
                            disabled={!interactive}
                            class={`ov-bp-buff ${off ? 'is-off' : ''}`}
                            title={
                              interactive
                                ? `点击模拟${off ? '恢复' : '撤去'}「${s.label}」（撤去后降至 ${fmtWan(s.without)}）`
                                : s.label
                            }
                            onClick={(e) => {
                              e.stopPropagation();
                              if (interactive) toggleBuff(rKey, s.label);
                            }}
                          >
                            <span>{s.label}</span>
                            {interactive && <span class={`mono ov-bp-buff-mul ${statusCls}`}>{fmtMul(s.mul, s.without)}</span>}
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {boss?.probeUnavailable ? (
        <div class="ov-bp-warn">当前引擎不支持限伤检查</div>
      ) : (
        !!boss?.probeErrors && <div class="ov-bp-warn">限伤归因不完整 · {boss.probeErrors} 次异常</div>
      )}
    </div>
  );
}
