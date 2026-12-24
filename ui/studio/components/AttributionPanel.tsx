import { useEffect, useMemo, useState } from 'preact/hooks';
import type { ViewState } from '@shared/types';
import type { AttributionChannel, AttributionEntry, BondAttributionView } from '../../../src/engine/attribution';

interface Props {
  assetsBase: string;
  state: ViewState | null;
  selectedCovId: string | null;
  onSelectCovId: (id: string | null) => void;
  avatarLookup: { byUid: Map<number, string>; byName: Map<string, string> };
}

interface BondPalette {
  color: string;
  shades: Array<{ bg: string; glow: string }>;
}

const BOND_PALETTES: BondPalette[] = [
  {
    color: '#f59e0b',
    shades: [
      { bg: 'linear-gradient(180deg,#d97706,#b45309)', glow: 'rgba(245,158,11,0.72)' },
      { bg: 'linear-gradient(180deg,#ea580c,#c2410c)', glow: 'rgba(249,115,22,0.68)' },
      { bg: 'linear-gradient(180deg,#ca8a04,#a16207)', glow: 'rgba(234,179,8,0.66)' },
      { bg: 'linear-gradient(180deg,#b45309,#92400e)', glow: 'rgba(217,119,6,0.58)' },
      { bg: 'linear-gradient(180deg,#64748b,#475569)', glow: 'rgba(148,163,184,0.55)' },
    ],
  },
  {
    color: '#38bdf8',
    shades: [
      { bg: 'linear-gradient(180deg,#0284c7,#0369a1)', glow: 'rgba(56,189,248,0.72)' },
      { bg: 'linear-gradient(180deg,#0891b2,#0e7490)', glow: 'rgba(34,211,238,0.65)' },
      { bg: 'linear-gradient(180deg,#2563eb,#1d4ed8)', glow: 'rgba(96,165,250,0.65)' },
      { bg: 'linear-gradient(180deg,#0369a1,#075985)', glow: 'rgba(56,189,248,0.55)' },
      { bg: 'linear-gradient(180deg,#64748b,#475569)', glow: 'rgba(148,163,184,0.55)' },
    ],
  },
  {
    color: '#fb7185',
    shades: [
      { bg: 'linear-gradient(180deg,#e11d48,#be123c)', glow: 'rgba(251,113,133,0.72)' },
      { bg: 'linear-gradient(180deg,#db2777,#be185d)', glow: 'rgba(244,114,182,0.68)' },
      { bg: 'linear-gradient(180deg,#f43f5e,#e11d48)', glow: 'rgba(251,113,133,0.6)' },
      { bg: 'linear-gradient(180deg,#64748b,#475569)', glow: 'rgba(148,163,184,0.55)' },
    ],
  },
  {
    color: '#34d399',
    shades: [
      { bg: 'linear-gradient(180deg,#059669,#047857)', glow: 'rgba(52,211,153,0.72)' },
      { bg: 'linear-gradient(180deg,#0d9488,#0f766e)', glow: 'rgba(45,212,191,0.66)' },
      { bg: 'linear-gradient(180deg,#16a34a,#15803d)', glow: 'rgba(74,222,128,0.62)' },
      { bg: 'linear-gradient(180deg,#64748b,#475569)', glow: 'rgba(148,163,184,0.55)' },
    ],
  },
  {
    color: '#a78bfa',
    shades: [
      { bg: 'linear-gradient(180deg,#7c3aed,#6d28d9)', glow: 'rgba(167,139,250,0.72)' },
      { bg: 'linear-gradient(180deg,#6366f1,#4f46e5)', glow: 'rgba(129,140,248,0.65)' },
      { bg: 'linear-gradient(180deg,#9333ea,#7e22ce)', glow: 'rgba(192,132,252,0.62)' },
      { bg: 'linear-gradient(180deg,#64748b,#475569)', glow: 'rgba(148,163,184,0.55)' },
    ],
  },
];

const CHANNEL_META: Record<AttributionChannel, { text: string; cls: string }> = {
  battle: { text: '战中', cls: 'battle' },
  battle_fin: { text: '战后', cls: 'battle' },
  prep_start: { text: '休整入', cls: 'prep' },
  prep_fin: { text: '休整结', cls: 'prep' },
  gain: { text: '买合', cls: 'gain' },
  refresh: { text: '刷店', cls: 'gain' },
  equip: { text: '装备', cls: 'gain' },
  command: { text: '策略', cls: 'gain' },
  allybuff: { text: '盟誓', cls: 'prep' },
  boss: { text: 'Boss战', cls: 'boss' },
  residual: { text: '残差', cls: 'residual' },
};

const KIND_LABELS: Record<string, string> = {
  char: '干员',
  item: '装备',
  bond: '盟约',
  band: '策略',
  allybuff: '盟誓',
  boss: 'Boss',
  residual: '残差',
};

function BondMaskIcon({ id, name, assetsBase, color }: { id: string; name: string; assetsBase: string; color: string }) {
  const [status, setStatus] = useState<'loading' | 'ok' | 'err'>('loading');
  const url = `${assetsBase}/covenant-icons/${encodeURIComponent(id)}.png`;
  return (
    <span class="st-a3-bond-ico" style={{ '--bc': color } as any}>
      {status !== 'err' && (
        <img
          src={url}
          alt=""
          style={{ display: 'none' }}
          onLoad={() => setStatus('ok')}
          onError={() => setStatus('err')}
        />
      )}
      {status === 'ok' ? (
        <span
          class="st-a3-bond-mask"
          style={{ WebkitMaskImage: `url('${url}')`, maskImage: `url('${url}')` } as any}
        />
      ) : (
        <span style={{ fontSize: '9px', fontWeight: 800 }}>{Array.from(name).slice(0, 1).join('')}</span>
      )}
    </span>
  );
}

export function AttributionPanel({ assetsBase, state, selectedCovId, onSelectCovId, avatarLookup }: Props) {
  const attr = state?.covenantAttribution ?? null;
  const bonds = attr?.bonds ?? [];
  const [scope, setScope] = useState<'total' | 'round'>('total');
  const [hoverRound, setHoverRound] = useState<number | null>(null);
  const [hoverSegKey, setHoverSegKey] = useState<string | null>(null);
  const [expandedAll, setExpandedAll] = useState(false);

  const activeBond: BondAttributionView | null = useMemo(() => {
    if (!bonds.length) return null;
    if (selectedCovId) {
      const hit = bonds.find((b) => b.bondId === selectedCovId);
      if (hit) return hit;
    }
    return bonds[0];
  }, [bonds, selectedCovId]);

  useEffect(() => {
    setHoverSegKey(null);
    setExpandedAll(false);
  }, [activeBond?.bondId, scope]);

  // 折线图展示的最多 5 个核心盟约（固定按总层数降序）
  const chartBonds = useMemo(() => bonds.slice(0, 5), [bonds]);
  const paletteByBondId = useMemo(() => {
    const map = new Map<string, BondPalette>();
    bonds.forEach((b, i) => {
      map.set(b.bondId, BOND_PALETTES[i % BOND_PALETTES.length]);
    });
    return map;
  }, [bonds]);

  // 补齐连续回合序列（1..maxRound）以便折线连续且平滑
  const curvePoints = useMemo(() => {
    const hist = attr?.roundHistory ?? [];
    if (!hist.length) return [];
    const byRound = new Map<number, Record<string, number>>();
    for (const h of hist) byRound.set(h.round, h.totals);
    const minR = Math.min(1, hist[0].round);
    const maxR = Math.max(state?.round || 1, hist[hist.length - 1].round);
    const out: Array<{ round: number; totals: Record<string, number> }> = [];
    let lastTotals: Record<string, number> = {};
    for (let r = minR; r <= maxR; r++) {
      if (byRound.has(r)) lastTotals = byRound.get(r)!;
      out.push({ round: r, totals: lastTotals });
    }
    return out;
  }, [attr?.roundHistory, state?.round]);

  const effectiveHoverRound = useMemo(() => {
    if (!curvePoints.length) return null;
    if (hoverRound != null && curvePoints.some((p) => p.round === hoverRound)) return hoverRound;
    return curvePoints[curvePoints.length - 1].round;
  }, [curvePoints, hoverRound]);

  if (!attr || !bonds.length || !activeBond) {
    return (
      <div class="st-card" style={{ padding: '14px 10px', textAlign: 'center', color: 'var(--muted)', fontSize: '12px' }}>
        暂无盟约叠层归因记录
      </div>
    );
  }

  const activePalette = paletteByBondId.get(activeBond.bondId) ?? BOND_PALETTES[0];
  const rawSources: AttributionEntry[] = scope === 'round' ? activeBond.roundSources : activeBond.sources;
  const denom = Math.max(1, scope === 'round' ? activeBond.roundDelta : activeBond.total);

  // 堆叠条最多显示 4 个主力段 + 其余归拢段
  const barSegs = (() => {
    const top = rawSources.slice(0, 4);
    const rest = rawSources.slice(4);
    const restSum = rest.reduce((s, e) => s + e.stacks, 0);
    const list: Array<{
      key: string;
      name: string;
      kind: string;
      av?: string;
      stacks: number;
    }> = top.map((s) => ({
      key: s.key,
      name: s.name,
      kind: s.kind,
      av: s.kind === 'char' ? (s.av || avatarLookup.byName.get(s.name.replace(/★$/, ''))) : undefined,
      stacks: s.stacks,
    }));
    if (restSum > 0) {
      list.push({ key: '_rest', name: `其余 ${rest.length} 项`, kind: 'other', stacks: restSum });
    }
    return list;
  })();

  const shownRows = expandedAll ? rawSources : rawSources.slice(0, 6);
  const hiddenCount = rawSources.length - shownRows.length;

  // SVG 成长曲线几何参数
  const W = 326;
  const H = 108;
  const padL = 26;
  const padR = 8;
  const padT = 8;
  const padB = 18;
  const maxVal = Math.max(
    10,
    ...curvePoints.flatMap((pt) => chartBonds.map((b) => pt.totals[b.bondId] ?? 0)),
  );
  const niceMax = Math.ceil(maxVal / 50) * 50 || Math.ceil(maxVal / 10) * 10;
  const rMin = curvePoints[0]?.round ?? 1;
  const rMax = Math.max(rMin + 1, curvePoints[curvePoints.length - 1]?.round ?? 2);
  const xOf = (r: number) => padL + ((r - rMin) / Math.max(1, rMax - rMin)) * (W - padL - padR);
  const yOf = (v: number) => padT + (1 - v / niceMax) * (H - padT - padB);

  const yTicks = [0, Math.round(niceMax / 3), Math.round((niceMax * 2) / 3), niceMax];
  const xTickRounds = (() => {
    const arr: number[] = [];
    const span = rMax - rMin;
    const step = span <= 6 ? 1 : span <= 11 ? 2 : 3;
    for (let r = rMin; r <= rMax; r += step) arr.push(r);
    if (arr[arr.length - 1] !== rMax) arr.push(rMax);
    return arr;
  })();

  const curPtIdx = effectiveHoverRound != null ? curvePoints.findIndex((p) => p.round === effectiveHoverRound) : -1;
  const curPt = curPtIdx >= 0 ? curvePoints[curPtIdx] : null;
  const prevPt = curPtIdx > 0 ? curvePoints[curPtIdx - 1] : null;

  return (
    <div class="st-a3-wrap">
      {/* 顶栏：累计/本回合切换 + 守恒校验标 */}
      <div class="st-row">
        <div class="st-row-wrap" style={{ gap: '4px' }}>
          <button class={`st-btn sm ${scope === 'total' ? 'active' : ''}`} onClick={() => setScope('total')}>
            全场累计
          </button>
          <button class={`st-btn sm ${scope === 'round' ? 'active' : ''}`} onClick={() => setScope('round')}>
            本回合
          </button>
        </div>
        <span class={`st-pill ${attr.totalResidual === 0 ? 'is-live' : 'is-warn'}`}>
          {attr.totalResidual === 0
            ? `100% 守恒 · ${attr.totalTracked}层`
            : `残差 ${attr.totalResidual} · 计 ${attr.totalTracked}层`}
        </span>
      </div>

      {/* 1. R1–R15 叠层成长曲线图 */}
      {curvePoints.length >= 2 && (
        <div class="st-card st-a3-chart-card">
          <div class="st-card-head">
            <span class="st-card-title">叠层成长曲线（R{rMin}–R{rMax}）</span>
            {effectiveHoverRound != null && (
              <span class="st-pill is-warn mono">R{effectiveHoverRound} 快照</span>
            )}
          </div>

          <div class="st-a3-chart-box" onMouseLeave={() => setHoverRound(null)}>
            <svg class="st-a3-svg" viewBox={`0 0 ${W} ${H}`}>
              {yTicks.map((v) => (
                <g key={v}>
                  <line
                    x1={padL}
                    y1={yOf(v)}
                    x2={W - padR}
                    y2={yOf(v)}
                    stroke="rgba(255,255,255,0.07)"
                    stroke-width="1"
                  />
                  <text x={padL - 4} y={yOf(v) + 3} text-anchor="end" fill="#64748b" font-size="8.5">
                    {v}
                  </text>
                </g>
              ))}
              {xTickRounds.map((r) => (
                <text key={r} x={xOf(r)} y={H - 3} text-anchor="middle" fill="#64748b" font-size="8.5">
                  R{r}
                </text>
              ))}
              {effectiveHoverRound != null && (
                <line
                  x1={xOf(effectiveHoverRound)}
                  y1={padT}
                  x2={xOf(effectiveHoverRound)}
                  y2={H - padB}
                  stroke="rgba(251,191,36,0.45)"
                  stroke-dasharray="3 2"
                />
              )}
              {chartBonds.map((b) => {
                const pal = paletteByBondId.get(b.bondId) ?? BOND_PALETTES[0];
                const isSel = activeBond.bondId === b.bondId;
                const pts = curvePoints
                  .map((p) => `${xOf(p.round).toFixed(1)},${yOf(p.totals[b.bondId] ?? 0).toFixed(1)}`)
                  .join(' ');
                const dotVal = curPt ? (curPt.totals[b.bondId] ?? 0) : 0;
                return (
                  <g key={b.bondId}>
                    <polyline
                      points={pts}
                      fill="none"
                      stroke={pal.color}
                      stroke-width={isSel ? 2.4 : 1.4}
                      opacity={isSel ? 1 : 0.42}
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    />
                    {effectiveHoverRound != null && (
                      <circle
                        cx={xOf(effectiveHoverRound)}
                        cy={yOf(dotVal)}
                        r={isSel ? 3.8 : 2.6}
                        fill={pal.color}
                        stroke="#090d14"
                        stroke-width="1.4"
                      />
                    )}
                  </g>
                );
              })}
              {/* 悬停感应热区 */}
              {curvePoints.map((p) => {
                const colW = (W - padL - padR) / Math.max(1, curvePoints.length - 1);
                return (
                  <rect
                    key={p.round}
                    x={Math.max(padL - 6, xOf(p.round) - colW / 2)}
                    y={0}
                    width={Math.max(12, colW)}
                    height={H}
                    fill="transparent"
                    style={{ cursor: 'pointer' }}
                    onMouseEnter={() => setHoverRound(p.round)}
                  />
                );
              })}
            </svg>

            {curPt && (
              <div class="st-a3-tip mono">
                {chartBonds.slice(0, 4).map((b) => {
                  const pal = paletteByBondId.get(b.bondId) ?? BOND_PALETTES[0];
                  const val = curPt.totals[b.bondId] ?? 0;
                  const delta = val - (prevPt?.totals[b.bondId] ?? 0);
                  return (
                    <span
                      key={b.bondId}
                      style={{
                        color: pal.color,
                        fontWeight: activeBond.bondId === b.bondId ? 800 : 600,
                        opacity: activeBond.bondId === b.bondId ? 1 : 0.8,
                      }}
                    >
                      {b.name} {val}
                      {delta > 0 ? `(+${delta})` : ''}
                    </span>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}

      {/* 2. 盟约切换芯片（与顶部盟约圆盘双向联动） */}
      <div class="st-row-wrap" style={{ gap: '4px' }}>
        {bonds.map((b) => {
          const pal = paletteByBondId.get(b.bondId) ?? BOND_PALETTES[0];
          const isSel = activeBond.bondId === b.bondId;
          const val = scope === 'round' ? `+${b.roundDelta}` : String(b.total);
          return (
            <button
              key={b.bondId}
              class={`st-a3-bond-chip ${isSel ? 'active' : ''}`}
              style={{ '--bc': pal.color } as any}
              onClick={() => onSelectCovId(b.bondId)}
            >
              <span class="st-a3-dot" style={{ background: pal.color }} />
              <span>{b.name}</span>
              <strong class="mono">{val}</strong>
            </button>
          );
        })}
      </div>

      {/* 3. 当前选中盟约：堆叠来源条 + 带头像与触发通道的精准明细 */}
      <div class="st-card st-a3-detail-card" style={{ borderTopColor: activePalette.color }}>
        <div class="st-card-head">
          <div class="st-row" style={{ gap: '6px' }}>
            <BondMaskIcon id={activeBond.bondId} name={activeBond.name} assetsBase={assetsBase} color={activePalette.color} />
            <strong style={{ fontSize: '12.5px', color: 'var(--text)' }}>{activeBond.name}</strong>
            {scope === 'total' && (
              <span style={{ fontSize: '10.5px', color: 'var(--text-2)' }}>
                精校 {activeBond.verifiedStacks}
                {activeBond.bossStacks > 0 ? ` · Boss ${activeBond.bossStacks}` : ''}
              </span>
            )}
          </div>
          <strong class="mono" style={{ fontSize: '13px', color: activePalette.color }}>
            {scope === 'round' ? `本轮 +${activeBond.roundDelta}` : `${activeBond.total} 层`}
          </strong>
        </div>

        {/* 堆叠构成横条 */}
        {barSegs.length > 0 && (
          <div class={`st-a3-stack-track ${hoverSegKey ? 'has-hover' : ''}`}>
            {barSegs.map((seg, idx) => {
              const wPct = Math.max(4, (seg.stacks / denom) * 100);
              const shade = activePalette.shades[Math.min(idx, activePalette.shades.length - 1)];
              const isAct = hoverSegKey === seg.key;
              const showName = wPct >= 24;
              const showVal = wPct >= 34;
              return (
                <div
                  key={seg.key}
                  class={`st-a3-seg ${!showName ? 'compact' : ''} ${isAct ? 'active' : ''}`}
                  style={{
                    width: `${wPct.toFixed(1)}%`,
                    background: shade.bg,
                    '--glow': shade.glow,
                  } as any}
                  title={`${seg.name}：+${seg.stacks} (${Math.round((seg.stacks / denom) * 100)}%)`}
                  onMouseEnter={() => setHoverSegKey(seg.key)}
                  onMouseLeave={() => setHoverSegKey(null)}
                >
                  {seg.av ? (
                    <img class="st-a3-seg-av" src={`${assetsBase}/operator-avatars/${seg.av}.png`} alt={seg.name} />
                  ) : seg.kind === 'item' ? (
                    <img
                      class="st-a3-seg-av"
                      style={{ objectFit: 'contain' }}
                      src={`${assetsBase}/equipment-icons/${encodeURIComponent(seg.name)}.png`}
                      alt={seg.name}
                    />
                  ) : seg.kind === 'boss' ? (
                    <span style={{ fontSize: '10px' }}>👑</span>
                  ) : null}
                  {showName && <span class="st-a3-seg-nm">{seg.name}</span>}
                  {showVal && <span class="st-a3-seg-val mono">+{seg.stacks}</span>}
                </div>
              );
            })}
          </div>
        )}

        {/* 来源明细列表 */}
        {shownRows.length === 0 ? (
          <div style={{ fontSize: '11px', color: 'var(--muted)', padding: '4px 0' }}>本阶段无新增叠层</div>
        ) : (
          <div class="st-a3-src-list">
            {shownRows.map((src) => {
              const charAv =
                src.kind === 'char'
                  ? src.av || avatarLookup.byName.get(src.name.replace(/★$/, ''))
                  : undefined;
              const share = Math.round((src.stacks / denom) * 100);
              const isHi = hoverSegKey === src.key;
              const chList = Object.entries(src.channels ?? {}).filter(([, v]) => (v ?? 0) > 0);
              return (
                <div
                  key={src.key}
                  class={`st-a3-src-row ${isHi ? 'is-hi' : ''}`}
                  onMouseEnter={() => setHoverSegKey(src.key)}
                  onMouseLeave={() => setHoverSegKey(null)}
                  title={src.note || undefined}
                >
                  {charAv ? (
                    <img
                      class="st-attr-av"
                      src={`${assetsBase}/operator-avatars/${charAv}.png`}
                      alt={src.name}
                      onError={(ev) => {
                        (ev.currentTarget as HTMLImageElement).style.display = 'none';
                      }}
                    />
                  ) : src.kind === 'item' ? (
                    <img
                      class="st-attr-av item"
                      src={`${assetsBase}/equipment-icons/${encodeURIComponent(src.name)}.png`}
                      alt={src.name}
                    />
                  ) : (
                    <span class={`st-attr-tag ${src.kind}`}>{KIND_LABELS[src.kind] ?? src.kind}</span>
                  )}
                  <div class="st-a3-src-mid">
                    <span class="st-a3-src-nm">{src.name}</span>
                    <div class="st-row-wrap" style={{ gap: '3px' }}>
                      {chList.map(([ch, val]) => {
                        const meta = CHANNEL_META[ch as AttributionChannel] ?? { text: ch, cls: '' };
                        return (
                          <span key={ch} class={`st-ch-tag ${meta.cls}`}>
                            {meta.text} +{val}
                          </span>
                        );
                      })}
                    </div>
                  </div>
                  <span class="st-a3-src-pct mono">{share}%</span>
                  <strong class="st-a3-src-val mono" style={{ color: activePalette.color }}>
                    +{src.stacks}
                  </strong>
                </div>
              );
            })}
            {hiddenCount > 0 && (
              <button class="st-link" style={{ alignSelf: 'flex-start' }} onClick={() => setExpandedAll(true)}>
                + 展开其余 {hiddenCount} 项来源
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
