import { useEffect, useMemo, useState } from 'preact/hooks';
import { placementEnemyText, type PlacementTileView, type PlacementViewState, type ViewState } from '@shared/types';
import type { BoardView as BoardUnit, PlayerBoardView, UnitView } from '../../../src/engine/engine';
import {
  solveRoutesForEnemy,
  type SolvedEnemyRoute,
  type TerrainCellLike,
} from '@shared/routes-solver';
import type { TerrainBundle, TerrainTile } from '../types';

export interface HoveredEnemyTarget {
  enemyId: string;
  name: string;
  isBounty?: boolean;
  round?: number;
}

interface Props {
  assetsBase: string;
  state: ViewState | null;
  terrainBundle: TerrainBundle | null;
  routeData: unknown;
  hoveredEnemy: HoveredEnemyTarget | null;
  selectedSeat: number | null;
  onSelectSeat: (seat: number | null) => void;
  teamOverview: boolean;
  onToggleTeamOverview: () => void;
  /** 站位求解的结果（主进程 placement-service） */
  placement?: PlacementViewState | null;
  onSolvePlacement?: () => void;
  onClearPlacement?: () => void;
}

const DIR_CLASS: Record<number, string> = {
  0: 'up',
  1: 'right',
  2: 'down',
  3: 'left',
};

function mirrorDir(dn: number): number {
  if (dn === 1) return 3;
  if (dn === 3) return 1;
  return dn;
}

interface TerrainViewport {
  left: number;
  top: number;
  width: number;
  height: number;
  cells: TerrainTile[];
  cellWidth: number;
  cellHeight: number;
}

function computeTerrainViewport(bundle: TerrainBundle | null, fullBoss: boolean): TerrainViewport | null {
  if (
    !bundle ||
    !['initial', 'boss'].includes(bundle.stage) ||
    !(bundle.image?.w > 0 && bundle.image?.h > 0) ||
    !(bundle.grid?.cellPx > 0 && bundle.grid?.cellPy > 0) ||
    !Array.isArray(bundle.cells)
  ) {
    return null;
  }
  const lastCol = fullBoss && bundle.stage === 'boss' ? bundle.grid.w - 3 : 10;
  const cells = bundle.cells.filter((c) => c.row >= 2 && c.row <= 6 && c.col >= 2 && c.col <= lastCol);
  if (!cells.length || cells.some((c) => !Number.isFinite(c.px) || !Number.isFinite(c.py))) return null;
  const cw = bundle.grid.cellPx;
  const ch = bundle.grid.cellPy;
  const left = Math.min(...cells.map((c) => c.px)) - cw / 2;
  const top = Math.min(...cells.map((c) => c.py)) - ch / 2;
  const width = Math.max(...cells.map((c) => c.px)) + cw / 2 - left;
  const height = Math.max(...cells.map((c) => c.py)) + ch / 2 - top;
  return { left, top, width, height, cells, cellWidth: cw, cellHeight: ch };
}

function cellClass(cell: TerrainCellLike | undefined): string {
  if (!cell) return '';
  const key = cell.key || '';
  if (key.includes('start')) return 'is-start';
  if (key.includes('end')) return 'is-end';
  if (key === 'tile_wall' || key === 'tile_forbidden' || cell.passable === 'NONE') return 'is-wall';
  if (cell.height === 'HIGHLAND' || cell.buildable === 'RANGED') return 'is-high';
  return '';
}

function seatLabel(p: PlayerBoardView, mySeat: number | null): string {
  const nick = p.profile?.nick;
  const tag = p.seat === mySeat ? `${p.seat}P(我)` : `${p.seat}P`;
  return nick ? `${tag} ${nick}` : tag;
}

interface DisplayedUnit {
  unit: BoardUnit;
  teammate: boolean;
  seat: number | null;
  /** 推荐站位视图：这名干员相对当前站位怎么变 */
  rec?: PlacementTileView['change'];
}

const DIR_CN = ['上', '右', '下', '左'];

export function BoardView(props: Props) {
  const {
    assetsBase,
    state,
    terrainBundle,
    routeData,
    hoveredEnemy,
    selectedSeat,
    onSelectSeat,
    teamOverview,
    onToggleTeamOverview,
    placement,
    onSolvePlacement,
    onClearPlacement,
  } = props;

  const [fullBoss, setFullBoss] = useState(false);
  const [showRec, setShowRec] = useState(true);
  const [pick, setPick] = useState(0);

  const isBossStage = Boolean(state && (state.round >= 14 || state.boss?.round === state.round));
  const useFullBoss = isBossStage && fullBoss;
  const effectiveSeat = selectedSeat ?? state?.mySeat ?? null;
  const viewingTeammate = Boolean(state && effectiveSeat != null && effectiveSeat !== state.mySeat);

  const activePlayer = useMemo<PlayerBoardView | null>(() => {
    if (!state || effectiveSeat == null) return null;
    return state.players?.find((p) => p.seat === effectiveSeat) ?? null;
  }, [state, effectiveSeat]);

  // 站位求解：只在看自己、单人棋盘、本回合休整期时可用
  const isPrep = state?.phase === 'prep';
  const placementForThisRound = Boolean(placement && state && placement.round === state.round && isPrep);
  const canSolve = Boolean(onSolvePlacement && isPrep && !viewingTeammate && !teamOverview && !useFullBoss);
  const options = placementForThisRound && placement?.status === 'ready' ? (placement.options ?? []) : [];
  const option = options[Math.min(pick, Math.max(0, options.length - 1))] ?? null;
  const recLayout = placementForThisRound && placement?.status === 'ready' ? (option?.layout ?? placement.layout ?? []) : [];
  const recBenched = option?.benched ?? placement?.benched ?? [];
  const recHasChange = recLayout.some((t) => t.change !== 'stay') || recBenched.length > 0;
  const recAvailable = recLayout.length > 0 && !viewingTeammate && !teamOverview && !useFullBoss;
  const recActive = recAvailable && showRec;
  useEffect(() => { setPick(0); setShowRec(true); }, [placement?.requestedAt]);

  const recView = useMemo(() => {
    if (!recActive || !state) return null;
    const units = new Map<string, DisplayedUnit>();
    const byId = new Map<number, BoardUnit>();
    for (const u of state.board ?? []) byId.set(u.id, u);
    const benchById = new Map<number, UnitView>();
    for (const u of state.bench ?? []) benchById.set(u.id, u);
    for (const t of recLayout) {
      const base = byId.get(t.uid);
      const fromBench = benchById.get(t.uid);
      const unit: BoardUnit = base
        ? { ...base, x: t.x, y: t.y, dn: t.dir, d: DIR_CN[t.dir] ?? base.d }
        : fromBench
          ? { ...fromBench, x: t.x, y: t.y, dn: t.dir, d: DIR_CN[t.dir] ?? '' }
          : { id: t.uid, n: t.name, star: '', eq: [], eqn: [], d: DIR_CN[t.dir] ?? '', dn: t.dir, x: t.x, y: t.y } as unknown as BoardUnit;
      units.set(`${t.x},${t.y}`, { unit, teammate: false, seat: state.mySeat ?? null, rec: t.change });
    }
    // 空出来的格子：原来有人、推荐里没人
    const vacated = new Set<string>();
    for (const u of state.board ?? []) {
      const k = `${u.x},${u.y}`;
      if (!units.has(k)) vacated.add(k);
    }
    const arrows = recLayout.filter((t) => t.change === 'move' && t.from).map((t) => ({ from: t.from!, to: { x: t.x, y: t.y } }));
    return { units, vacated, arrows };
  }, [recActive, recLayout, state]);

  const displayed = useMemo(() => {
    const map = new Map<string, DisplayedUnit>();
    if (!state) return { units: map, leftSeat: null as number | null, rightSeat: null as number | null, total: 0 };

    const primaryBoard = viewingTeammate ? (activePlayer?.board ?? []) : (state.board ?? []);

    if (useFullBoss) {
      const groups = state.boss?.round === state.round ? (state.boss.groups ?? []) : [];
      const group = groups.find((g) => effectiveSeat != null && g.seats.includes(effectiveSeat)) || groups[0] || null;
      if (group && group.seats.length >= 2) {
        const [leftSeat, rightSeat] = group.seats;
        const boardOf = (seat: number): BoardUnit[] =>
          seat === state.mySeat
            ? (state.board ?? [])
            : (state.players?.find((p) => p.seat === seat)?.board ?? []);
        const leftBoard = boardOf(leftSeat);
        const rightBoard = boardOf(rightSeat);
        for (const u of leftBoard) {
          map.set(`${u.x},${u.y}`, { unit: u, teammate: leftSeat !== state.mySeat, seat: leftSeat });
        }
        for (const u of rightBoard) {
          const md = mirrorDir(u.dn);
          map.set(`${u.x},${20 - u.y}`, {
            unit: { ...u, dn: md },
            teammate: rightSeat !== state.mySeat,
            seat: rightSeat,
          });
        }
        return { units: map, leftSeat, rightSeat, total: leftBoard.length + rightBoard.length };
      }
    }

    for (const u of primaryBoard) {
      // engine.ts 中 BoardView.x 为棋盘行 (row 2..6)，BoardView.y 为棋盘列 (col 2..10)
      map.set(`${u.x},${u.y}`, { unit: u, teammate: viewingTeammate, seat: effectiveSeat });
    }
    return { units: map, leftSeat: effectiveSeat, rightSeat: null as number | null, total: primaryBoard.length };
  }, [state, viewingTeammate, activePlayer, useFullBoss, effectiveSeat]);

  const shownUnits = recView ? recView.units : displayed.units;

  const terrainView = useMemo(
    () => computeTerrainViewport(terrainBundle, useFullBoss),
    [terrainBundle, useFullBoss],
  );

  const terrainCells = terrainBundle?.cells ?? null;

  const terrainByCell = useMemo(() => {
    const map = new Map<string, TerrainTile>();
    for (const c of terrainCells ?? []) {
      map.set(`${c.row},${c.col}`, c);
    }
    return map;
  }, [terrainCells]);

  const routes: SolvedEnemyRoute[] = useMemo(() => {
    if (!hoveredEnemy || !state) return [];
    return solveRoutesForEnemy(routeData, state, hoveredEnemy, terrainCells);
  }, [hoveredEnemy, state, routeData, terrainCells]);

  // 网格回退坐标参数（无地形底图时使用）
  const rowMax = 6;
  const rowMin = 2;
  const colMin = 2;
  const colMax = useFullBoss ? 18 : 10;
  const numRows = rowMax - rowMin + 1;
  const numCols = colMax - colMin + 1;

  const svgHeight = terrainView ? (terrainView.height / terrainView.width) * 1000 : (numRows / numCols) * 1000;

  const toSvgCoord = (row: number, col: number): { x: number; y: number } => {
    if (terrainView) {
      const tile = terrainByCell.get(`${row},${col}`);
      if (tile) {
        return {
          x: ((tile.px - terrainView.left) / terrainView.width) * 1000,
          y: ((tile.py - terrainView.top) / terrainView.height) * svgHeight,
        };
      }
    }
    return {
      x: ((col - colMin + 0.5) / numCols) * 1000,
      y: ((rowMax - row + 0.5) / numRows) * svgHeight,
    };
  };

  const renderUnitContent = (entry: DisplayedUnit | undefined) => {
    if (!entry) return null;
    const { unit, teammate, seat, rec } = entry;
    const dirCls = unit.dn >= 0 ? DIR_CLASS[unit.dn] : undefined;
    const standInHint = unit.standInFor ? `（替补·${unit.standInFor}）` : '';
    const title = `${teammate && seat ? `队友 ${seat}P · ` : ''}${unit.n}${unit.star ? '★' : ''}${standInHint} (${unit.d || '朝向未知'})${unit.eq.length ? ` · 装备：${unit.eq.join('、')}` : ''}`;
    return (
      <>
        <div
          class={`st-unit ${unit.star ? 'is-gold' : ''} ${teammate ? 'is-teammate' : ''} ${rec && rec !== 'stay' ? `is-rec-${rec}` : ''} ${recView && rec === 'stay' && recHasChange ? 'is-rec-stay' : ''}`}
          title={rec ? `${title}${rec === 'move' ? ' · 推荐挪到这里' : rec === 'rotate' ? ' · 推荐原地转向' : rec === 'enter' ? ' · 推荐从备战席上场' : ' · 不动'}` : title}
        >
          {unit.av ? (
            <img
              class="st-unit-av"
              src={`${assetsBase}/operator-avatars/${unit.av}.png`}
              alt={unit.n}
              draggable={false}
              onError={(ev) => {
                (ev.currentTarget as HTMLImageElement).style.display = 'none';
              }}
            />
          ) : (
            <span style={{ fontSize: '10px', fontWeight: 700, color: '#e2e8f0', textAlign: 'center', lineHeight: 1.15, padding: '0 2px' }}>
              {unit.n.slice(0, 3)}
            </span>
          )}
          {unit.star && <span class="st-unit-elite">★</span>}
          {unit.eqn?.length > 0 && (
            <div class="st-unit-eqs">
              {unit.eqn.slice(0, 3).map((eqName, i) => (
                <img
                  key={`${eqName}-${i}`}
                  class="st-unit-eq"
                  src={`${assetsBase}/equipment-icons/${encodeURIComponent(eqName)}.png`}
                  alt={eqName}
                  title={eqName}
                  draggable={false}
                />
              ))}
            </div>
          )}
        </div>
        {dirCls && <span class={`st-dir ${dirCls}`} />}
      </>
    );
  };

  const renderRouteSvg = () => {
    if (!routes.length) return null;
    return (
      <svg class="st-route-svg" viewBox={`0 0 1000 ${svgHeight.toFixed(1)}`} preserveAspectRatio="none">
        {routes.map((rt, idx) => {
          const color = rt.isBounty ? '#fbbf24' : rt.motion === 'fly' ? '#38bdf8' : '#fb7185';
          return (
            <g key={idx}>
              {rt.segments.map((seg, sIdx) => {
                const pts = seg.map((p) => {
                  const c = toSvgCoord(p.row, p.col);
                  return `${c.x.toFixed(1)},${c.y.toFixed(1)}`;
                });
                const start = seg[0] ? toSvgCoord(seg[0].row, seg[0].col) : null;
                const end = seg[seg.length - 1]
                  ? toSvgCoord(seg[seg.length - 1].row, seg[seg.length - 1].col)
                  : null;
                return (
                  <g key={sIdx}>
                    <polyline
                      points={pts.join(' ')}
                      fill="none"
                      stroke="rgba(9,13,20,0.85)"
                      stroke-width="11"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                    />
                    <polyline
                      points={pts.join(' ')}
                      fill="none"
                      stroke={color}
                      stroke-width="6"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-dasharray={rt.motion === 'fly' ? '14 10' : undefined}
                      opacity="0.95"
                    />
                    {start && (
                      <circle cx={start.x} cy={start.y} r="9" fill="#0b0f16" stroke={color} stroke-width="4" />
                    )}
                    {end && <circle cx={end.x} cy={end.y} r="9" fill={color} />}
                  </g>
                );
              })}
              {rt.spot && (() => {
                const sp = toSvgCoord(rt.spot.row, rt.spot.col);
                return <circle cx={sp.x} cy={sp.y} r="14" fill="none" stroke={color} stroke-width="5" />;
              })()}
            </g>
          );
        })}
      </svg>
    );
  };

  const renderRecSvg = () => {
    if (!recView || !recView.arrows.length) return null;
    return (
      <svg class="st-route-svg" viewBox={`0 0 1000 ${svgHeight.toFixed(1)}`} preserveAspectRatio="none">
        <defs>
          <marker id="st-rec-arrow" markerWidth="8" markerHeight="8" refX="6" refY="4" orient="auto" markerUnits="strokeWidth">
            <path d="M0,0.5 L7,4 L0,7.5 z" fill="#34d399" />
          </marker>
        </defs>
        {recView.arrows.map((a, i) => {
          const f = toSvgCoord(a.from.x, a.from.y);
          const t = toSvgCoord(a.to.x, a.to.y);
          // 终点往回缩一点，箭头不压住头像
          const dx = t.x - f.x;
          const dy = t.y - f.y;
          const len = Math.hypot(dx, dy) || 1;
          const shrink = Math.min(28, len * 0.3);
          const tx = t.x - (dx / len) * shrink;
          const ty = t.y - (dy / len) * shrink;
          return (
            <g key={i}>
              <line x1={f.x} y1={f.y} x2={tx} y2={ty} stroke="rgba(9,13,20,0.85)" stroke-width="10" stroke-linecap="round" />
              <line x1={f.x} y1={f.y} x2={tx} y2={ty} stroke="#34d399" stroke-width="5" stroke-linecap="round" stroke-dasharray="12 7" marker-end="url(#st-rec-arrow)" />
              <circle cx={f.x} cy={f.y} r="7" fill="#0b0f16" stroke="#fb7185" stroke-width="3" />
            </g>
          );
        })}
      </svg>
    );
  };

  const vacatedClass = (key: string) => (recView?.vacated.has(key) ? 'is-rec-vacated' : '');

  const players = state?.players ?? [];
  const terrainImgUrl = terrainBundle
    ? `${assetsBase}/maps/tunlab/maps/${terrainBundle.no}-${terrainBundle.stage}.webp`
    : null;

  return (
    <div class="st-board-panel">
      <div class="st-card-head">
        <div class="st-row-wrap">
          <span class="st-card-title">
            {teamOverview
              ? '全队 4 人阵容总览'
              : isBossStage
                ? `Boss 战场${terrainBundle ? ` · ${terrainBundle.no.toUpperCase()}` : ''}`
                : `布阵棋盘${terrainBundle ? ` · ${terrainBundle.no.toUpperCase()}` : ''}`}
          </span>
          {!teamOverview && (
            <span style={{ fontSize: '11px', color: '#94a3b8' }}>
              {displayed.total} 名在场
            </span>
          )}
          {!teamOverview && players.length > 0 && (
            <div class="st-row-wrap" style={{ gap: '4px' }}>
              {players.map((p) => (
                <button
                  key={p.seat}
                  class={`st-r-chip ${effectiveSeat === p.seat ? 'active' : ''}`}
                  onClick={() => onSelectSeat(p.seat)}
                  title={`切换到 ${seatLabel(p, state?.mySeat ?? null)}`}
                >
                  {p.seat === state?.mySeat ? `${p.seat}P(我)` : `${p.seat}P`}
                </button>
              ))}
            </div>
          )}
        </div>
        <div class="st-row-wrap" style={{ gap: '5px' }}>
          {onSolvePlacement && !teamOverview && (
            <button
              class="st-btn sm"
              onClick={() => { setShowRec(true); onSolvePlacement(); }}
              disabled={!canSolve || placement?.status === 'running'}
              title={canSolve ? '按当前局面求解推荐站位，结果画在这张棋盘上' : '只能在自己的休整期求解'}
            >
              {placement?.status === 'running' && placementForThisRound ? '求解中…' : '求解站位'}
            </button>
          )}
          {recAvailable && options.length > 0 && options.map((o, i) => (
            <button
              key={o.rank}
              class={`st-btn sm ${showRec && pick === i ? 'active' : ''}`}
              onClick={() => { setPick(i); setShowRec(true); }}
              title={`第 ${o.rank} 名${o.isBaseline ? '（就是当前站位）' : ''}：平均掉血 ${o.lpLost ?? '-'}，漏怪 ${o.leaks ?? '-'}`}
            >
              {`第${o.rank}名${o.isBaseline ? '·当前' : ''}`}
            </button>
          ))}
          {recAvailable && (
            <button
              class={`st-btn sm ${!showRec ? 'active' : ''}`}
              onClick={() => setShowRec(false)}
              title="看当前站位"
            >
              当前
            </button>
          )}
          {!teamOverview && isBossStage && (
            <button
              class={`st-btn sm ${useFullBoss ? 'active' : ''}`}
              onClick={() => setFullBoss((v) => !v)}
              title="切换单人布阵区与双人完整首领战场"
            >
              {useFullBoss ? '本方' : '全图'}
            </button>
          )}
          <button
            class={`st-btn sm ${teamOverview ? 'active' : ''}`}
            onClick={onToggleTeamOverview}
            disabled={players.length === 0}
          >
            👥 4人队伍
          </button>
        </div>
      </div>

      {!teamOverview && placementForThisRound && placement && placement.status !== 'idle' && (
        <div class={`st-rec-bar ${placement.status === 'error' ? 'is-error' : ''}`}>
          <span>{placement.message || (placement.status === 'running' ? '正在求解站位…' : '没有求解结果')}</span>
          {placement.status === 'ready' && (placement.result?.enemyList?.length ?? 0) > 0 && (
            <span title="这次模拟用的敌人，来自 arknights-live 的识别">敌人：{placementEnemyText(placement.result?.enemyList)}</span>
          )}
          {recActive && (
            <span class="st-rec-legend">
              <i class="lg-move" />挪过去 <i class="lg-enter" />上场 <i class="lg-rotate" />转向 <i class="lg-vacated" />空出
            </span>
          )}
          {recActive && option && (
            <span>
              正在看第 {option.rank} 名{option.isBaseline ? '（就是当前站位）' : ''}：平均掉血 {option.lpLost ?? '-'}，漏怪 {option.leaks ?? '-'}
              {!recHasChange ? '，和当前一样不用挪' : ''}
            </span>
          )}
          {recActive && recBenched.length > 0 && (
            <span>撤回备战席：{recBenched.map((b) => b.name).join('、')}</span>
          )}
          {(placement.result?.notes?.length ?? 0) > 0 && (
            <span class="st-rec-notes" title={placement.result!.notes!.join('\n')}>{placement.result!.notes!.join('；')}</span>
          )}
          {onClearPlacement && placement.status !== 'running' && (
            <button class="st-btn sm" onClick={onClearPlacement} title="清除这次求解结果">清除</button>
          )}
        </div>
      )}

      <div class="st-board-canvas">
        {teamOverview ? (
          <div class="st-team-grid">
            {players.map((p) => {
              const isSelf = p.seat === state?.mySeat;
              const activeCovs = (p.covenants ?? []).filter((c) => c.active).slice(0, 6);
              const units = p.lineup?.length ? p.lineup : p.board ?? [];
              return (
                <div
                  key={p.seat}
                  class={`st-team-card ${isSelf ? 'is-self' : ''}`}
                  onClick={() => {
                    onSelectSeat(p.seat);
                    onToggleTeamOverview();
                  }}
                  style={{ cursor: 'pointer' }}
                  title="点击切回单人棋盘查看此座位"
                >
                  <div class="st-row">
                    <strong style={{ fontSize: '12px', color: isSelf ? '#fde68a' : '#e2e8f0' }}>
                      {seatLabel(p, state?.mySeat ?? null)}
                    </strong>
                    <span style={{ fontSize: '11px', color: '#94a3b8' }}>
                      {p.hp != null ? `HP ${p.hp}` : ''}
                      {p.gold != null ? ` · 资金 ${p.gold}` : ''}
                      {p.term != null ? ` · 规程 ${p.term}` : ''}
                    </span>
                  </div>
                  {p.command && (
                    <div style={{ fontSize: '11px', color: '#7dd3fc' }}>
                      策略：{p.command.band ? `${p.command.band}·` : ''}
                      {p.command.name}
                    </div>
                  )}
                  <div class="st-row-wrap" style={{ gap: '4px' }}>
                    {activeCovs.map((c) => (
                      <span
                        key={c.id}
                        class={`st-pill ${c.tier >= 2 ? 'is-warn' : 'is-cyan'}`}
                        style={{ padding: '1px 6px', fontSize: '10.5px' }}
                      >
                        {c.name}
                        {c.stack && c.stackCount != null ? ` ${c.stackCount}` : ` ${c.count}`}
                      </span>
                    ))}
                  </div>
                  <div class="st-row-wrap" style={{ gap: '4px' }}>
                    {units.map((u) => (
                      <div
                        key={u.id}
                        class={`st-mini-unit ${u.star ? 'is-gold' : ''}`}
                        title={`${u.n}${u.star ? '★' : ''}${u.standInFor ? `（替补·${u.standInFor}）` : ''}${u.eq.length ? ` [${u.eq.join('、')}]` : ''}`}
                      >
                        {u.av ? (
                          <img src={`${assetsBase}/operator-avatars/${u.av}.png`} alt={u.n} />
                        ) : (
                          <div style={{ height: '34px', display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: '10px' }}>
                            {u.n.slice(0, 2)}
                          </div>
                        )}
                        <span>{u.n}</span>
                      </div>
                    ))}
                    {units.length === 0 && (
                      <span style={{ fontSize: '11px', color: '#64748b' }}>暂无阵容同步</span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        ) : terrainView && terrainBundle && terrainImgUrl ? (
          /* 真实地形底图模式（与原版 Terrain.viewport 1:1 对齐） */
          <div
            class="st-terrain-stage"
            style={{ '--ar': String(terrainView.width / terrainView.height) } as any}
          >
            <img
              class="st-terrain-img"
              src={terrainImgUrl}
              alt={terrainBundle.no}
              draggable={false}
              style={{
                width: `${(terrainBundle.image.w / terrainView.width) * 100}%`,
                height: `${(terrainBundle.image.h / terrainView.height) * 100}%`,
                left: `${(-terrainView.left / terrainView.width) * 100}%`,
                top: `${(-terrainView.top / terrainView.height) * 100}%`,
              }}
            />
            {terrainView.cells.map((tile) => {
              const key = `${tile.row},${tile.col}`;
              const entry = shownUnits.get(key);
              return (
                <div
                  key={key}
                  class={`st-terrain-cell ${vacatedClass(key)}`}
                  style={{
                    left: `${((tile.px - terrainView.cellWidth / 2 - terrainView.left) / terrainView.width) * 100}%`,
                    top: `${((tile.py - terrainView.cellHeight / 2 - terrainView.top) / terrainView.height) * 100}%`,
                    width: `${(terrainView.cellWidth / terrainView.width) * 100}%`,
                    height: `${(terrainView.cellHeight / terrainView.height) * 100}%`,
                  }}
                >
                  {renderUnitContent(entry)}
                </div>
              );
            })}
            {useFullBoss && displayed.leftSeat != null && (
              <>
                <span class={`st-side-tag left ${displayed.leftSeat === state?.mySeat ? 'self' : ''}`}>
                  左半场 · {displayed.leftSeat}P{displayed.leftSeat === state?.mySeat ? '(我)' : ''}
                </span>
                <span class={`st-side-tag right ${displayed.rightSeat === state?.mySeat ? 'self' : ''}`}>
                  右半场 · {displayed.rightSeat != null ? `${displayed.rightSeat}P${displayed.rightSeat === state?.mySeat ? '(我)' : ''}` : '单人'}
                </span>
              </>
            )}
            {renderRouteSvg()}
            {renderRecSvg()}
          </div>
        ) : (
          /* 无底图时的精确 5×9 / 5×17 网格回退 */
          <div class={`st-board-grid-wrap ${useFullBoss ? 'is-boss' : ''}`}>
            <div
              class="st-board-grid"
              style={{
                gridTemplateColumns: `repeat(${numCols}, minmax(0, 1fr))`,
                gridTemplateRows: `repeat(${numRows}, minmax(0, 1fr))`,
              }}
            >
              {Array.from({ length: numRows }, (_, rIdx) => {
                const row = rowMax - rIdx;
                return Array.from({ length: numCols }, (_, cIdx) => {
                  const col = colMin + cIdx;
                  const key = `${row},${col}`;
                  const cell = terrainByCell.get(key);
                  const entry = shownUnits.get(key);
                  return (
                    <div key={key} class={`st-cell ${cellClass(cell)} ${vacatedClass(key)}`}>
                      {renderUnitContent(entry)}
                    </div>
                  );
                });
              })}
            </div>
            {renderRouteSvg()}
            {renderRecSvg()}
          </div>
        )}
        {routes.length > 0 && !teamOverview && (
          <div class="st-route-pill">
            {routes.map((r) => r.label).join(' / ')}
          </div>
        )}
      </div>
    </div>
  );
}
