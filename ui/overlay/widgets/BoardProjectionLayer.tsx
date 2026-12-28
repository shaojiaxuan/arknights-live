import { useEffect, useMemo, useRef } from 'preact/hooks';
import {
  BOARD_MAX_COL,
  BOARD_MAX_ROW,
  BOARD_MIN_COL,
  BOARD_MIN_ROW,
  BoardProjector,
  clampBoardQuad,
} from '@shared/board-projection';
import type { BoardQuad, FormationPlan, Point2D } from '@shared/types';
import type { SolvedEnemyRoute } from '@shared/routes-solver';

interface Props {
  quad: BoardQuad;
  aura?: ReturnType<typeof import('../skillful-aura').checkSkillfulAura>;
  shifted?: boolean;
  routes: SolvedEnemyRoute[];
  formation: FormationPlan | null;
  calibrating: boolean;
  onQuadChange: (next: BoardQuad) => void;
  onDraggingCornerChange?: (dragging: boolean) => void;
}

const CORNERS: Array<{ key: keyof BoardQuad; label: string }> = [
  { key: 'topLeft', label: '左上' },
  { key: 'topRight', label: '右上' },
  { key: 'bottomRight', label: '右下' },
  { key: 'bottomLeft', label: '左下' },
];

const VB_W = 1600;
const VB_H = 900;

function toSvgPts(pts: Point2D[]): string {
  return pts.map((p) => `${(p.x * VB_W).toFixed(1)},${(p.y * VB_H).toFixed(1)}`).join(' ');
}

function chevronPoints(a: Point2D, b: Point2D): string | null {
  const ax = a.x * VB_W;
  const ay = a.y * VB_H;
  const bx = b.x * VB_W;
  const by = b.y * VB_H;
  const dx = bx - ax;
  const dy = by - ay;
  const len = Math.hypot(dx, dy);
  if (len < 36) return null;
  const ux = dx / len;
  const uy = dy / len;
  const mx = (ax + bx) * 0.5;
  const my = (ay + by) * 0.5;
  const size = 11;
  const tipX = mx + ux * size;
  const tipY = my + uy * size;
  const backX = mx - ux * size * 0.7;
  const backY = my - uy * size * 0.7;
  const px = -uy * size * 0.75;
  const py = ux * size * 0.75;
  return `${tipX.toFixed(1)},${tipY.toFixed(1)} ${(backX + px).toFixed(1)},${(backY + py).toFixed(1)} ${(backX - px).toFixed(1)},${(backY - py).toFixed(1)}`;
}

export function BoardProjectionLayer({
  quad,
  shifted = false,
  aura,
  routes,
  formation,
  calibrating,
  onQuadChange,
  onDraggingCornerChange,
}: Props) {
  const projector = useMemo(() => new BoardProjector(quad), [quad]);
  const dragCleanupRef = useRef<(() => void) | null>(null);
  const hasRoutes = routes.length > 0;
  const hasFormation = Boolean(formation && formation.actions.length > 0);

  useEffect(() => {
    if (!calibrating && dragCleanupRef.current) {
      dragCleanupRef.current();
    }
  }, [calibrating]);

  useEffect(() => () => {
    dragCleanupRef.current?.();
  }, []);

  if (!aura && !hasRoutes && !hasFormation && !calibrating) return null;

  const startDragCorner = (cornerKey: keyof BoardQuad) => (ev: MouseEvent) => {
    ev.preventDefault();
    ev.stopPropagation();
    dragCleanupRef.current?.();
    onDraggingCornerChange?.(true);
    const onMove = (me: MouseEvent) => {
      const w = Math.max(1, window.innerWidth);
      const h = Math.max(1, window.innerHeight);
      const next = clampBoardQuad({
        ...quad,
        [cornerKey]: { x: me.clientX / w, y: me.clientY / h },
      });
      onQuadChange(next);
    };
    const cleanup = () => {
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
      onDraggingCornerChange?.(false);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', cleanup);
      window.removeEventListener('blur', cleanup);
    };
    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', cleanup);
    window.addEventListener('blur', cleanup);
  };

  return (
    <div style={{ position: 'absolute', inset: 0, pointerEvents: calibrating ? 'auto' : 'none', zIndex: 15 }}>
      <svg
        viewBox={`0 0 ${VB_W} ${VB_H}`}
        preserveAspectRatio="none"
        style={{ position: 'absolute', inset: 0, width: '100%', height: '100%', pointerEvents: 'none' }}
      >
        <defs>
          <marker id="ak-form-arrow" markerWidth="10" markerHeight="10" refX="7" refY="5" orient="auto">
            <path d="M0,1 L9,5 L0,9 z" fill="#34d399" />
          </marker>
        </defs>

        {/* 4 角校准网格（仅在校准模式显示完整 5×9 透视网，便于核对蓝门/红门对齐） */}
        {calibrating &&
          Array.from({ length: BOARD_MAX_ROW - BOARD_MIN_ROW + 1 }, (_, ri) => {
            const row = BOARD_MIN_ROW + ri;
            return Array.from({ length: BOARD_MAX_COL - BOARD_MIN_COL + 1 }, (_, ci) => {
              const col = BOARD_MIN_COL + ci;
              const poly = projector.tilePolygon(row, col, 0.02);
              const isBlue = col === 2;
              const isRed = col === 10;
              return (
                <polygon
                  key={`${row}-${col}`}
                  points={toSvgPts(poly)}
                  fill={isBlue ? 'rgba(56,189,248,0.18)' : isRed ? 'rgba(244,63,94,0.18)' : 'rgba(52,211,153,0.09)'}
                  stroke={isBlue ? '#38bdf8' : isRed ? '#fb7185' : 'rgba(52,211,153,0.72)'}
                  strokeWidth="1.6"
                />
              );
            });
          })}

        {aura && !calibrating && (
          <g>
            {aura.covered.map(({ row, col }) => (
              <polygon key={`in-${row}-${col}`} points={toSvgPts(projector.tilePolygon(row, col, 0.04))}
                fill="rgba(16,185,129,0.24)" stroke="#6ee7b7" strokeWidth="2.5" />
            ))}
            {aura.missed.map(({ row, col }) => (
              <polygon key={`out-${row}-${col}`} points={toSvgPts(projector.tilePolygon(row, col, 0.04))}
                fill="rgba(244,63,94,0.13)" stroke="#fb7185" strokeWidth="4" strokeDasharray="9 5" />
            ))}
          </g>
        )}

        {/* 悬停敌情/悬赏怪高对比路径（粗黑外描边 + 高饱和实心核 + 白色流动虚线 + 方向箭头 + 起止点标） */}
        {routes.map((r, idx) => {
          const stroke = r.isBounty ? '#fbbf24' : r.motion === 'fly' ? '#22d3ee' : '#ff3b5c';
          return (
            <g key={`route-${idx}`}>
              {r.segments.map((seg, si) => {
                const proj = projector.projectRoute(seg);
                if (proj.length < 2) return null;
                const d = proj
                  .map((p, pi) => `${pi === 0 ? 'M' : 'L'} ${(p.x * VB_W).toFixed(1)} ${(p.y * VB_H).toFixed(1)}`)
                  .join(' ');
                const start = proj[0];
                const end = proj[proj.length - 1];
                return (
                  <g key={`seg-${si}`}>
                    {/* 1. 高对比粗黑底边，确保在亮沙地砖上清晰弹出 */}
                    <path d={d} fill="none" stroke="rgba(0, 0, 0, 0.88)" strokeWidth="14" strokeLinecap="round" strokeLinejoin="round" />
                    {/* 2. 亮色主线 */}
                    <path d={d} fill="none" stroke={stroke} strokeWidth="7" strokeLinecap="round" strokeLinejoin="round" />
                    {/* 3. 白色方向流动虚线 */}
                    <path d={d} fill="none" stroke="#ffffff" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" class="ak-route-flow" opacity="0.9" />
                    {/* 4. 分段方向箭头 */}
                    {proj.slice(0, -1).map((pt, pi) => {
                      const tri = chevronPoints(pt, proj[pi + 1]);
                      if (!tri) return null;
                      return (
                        <polygon
                          key={`ch-${pi}`}
                          points={tri}
                          fill="#ffffff"
                          stroke="rgba(0,0,0,0.9)"
                          strokeWidth="2"
                        />
                      );
                    })}
                    {/* 5. 起点（出怪红门）与终点（蓝门）高亮标记 */}
                    <circle cx={start.x * VB_W} cy={start.y * VB_H} r="12" fill="rgba(0,0,0,0.85)" stroke={stroke} strokeWidth="3.5" />
                    <circle cx={start.x * VB_W} cy={start.y * VB_H} r="4.5" fill="#ffffff" />
                    <circle cx={end.x * VB_W} cy={end.y * VB_H} r="13" fill={stroke} stroke="rgba(0,0,0,0.9)" strokeWidth="3" />
                    <circle cx={end.x * VB_W} cy={end.y * VB_H} r="5" fill="#ffffff" />
                  </g>
                );
              })}
              {r.spot && (() => {
                const pt = projector.tileCenter(r.spot.row, r.spot.col);
                return <circle cx={pt.x * VB_W} cy={pt.y * VB_H} r="18" fill="rgba(0,0,0,0.55)" stroke={stroke} strokeWidth="4" />;
              })()}
            </g>
          );
        })}

        {/* 阶段 4 预留：自动摆阵差量动作 */}
        {formation?.actions.map((act, idx) => {
          const fromPoly = act.from ? projector.tilePolygon(act.from.x, act.from.y) : null;
          const toPoly = act.to ? projector.tilePolygon(act.to.x, act.to.y) : null;
          const fromCenter = act.from ? projector.tileCenter(act.from.x, act.from.y) : null;
          const toCenter = act.to ? projector.tileCenter(act.to.x, act.to.y) : null;
          const tri = act.to && act.dir != null ? projector.tileFacingEdge(act.to.x, act.to.y, act.dir) : null;
          return (
            <g key={`act-${idx}`}>
              {fromPoly && (
                <polygon
                  points={toSvgPts(fromPoly)}
                  fill="rgba(244,63,94,0.22)"
                  stroke="#fb7185"
                  strokeWidth="3"
                  strokeDasharray="8 5"
                />
              )}
              {toPoly && (
                <polygon points={toSvgPts(toPoly)} fill="rgba(16,185,129,0.28)" stroke="#34d399" strokeWidth="3.5" />
              )}
              {tri && (
                <polygon
                  points={toSvgPts([tri.tip, tri.baseA, tri.baseB])}
                  fill="#f59e0b"
                  stroke="#000"
                  strokeWidth="1.5"
                />
              )}
              {fromCenter && toCenter && (
                <line
                  x1={fromCenter.x * VB_W}
                  y1={fromCenter.y * VB_H}
                  x2={toCenter.x * VB_W}
                  y2={toCenter.y * VB_H}
                  stroke="#34d399"
                  strokeWidth="4.5"
                  strokeDasharray="9 6"
                  markerEnd="url(#ak-form-arrow)"
                />
              )}
            </g>
          );
        })}
      </svg>

      {/* 路线文字标签（悬停敌人时在顶部盟约下方清晰提示） */}
      {hasRoutes && (
        <div
          style={{
            position: 'absolute',
            top: '18.5%',
            left: '50%',
            transform: 'translateX(-50%)',
            background: 'rgba(10, 14, 20, var(--ov-panel-alpha, 0.92))',
            border: `1.5px solid ${routes[0].isBounty ? '#fbbf24' : '#ff3b5c'}`,
            boxShadow: '0 4px 16px rgba(0,0,0,calc(0.65 * var(--ov-panel-alpha, 1)))',
            borderRadius: '5px',
            padding: '4px 12px',
            color: '#ffffff',
            fontSize: '13px',
            fontWeight: 700,
            pointerEvents: 'none',
          }}
        >
          {routes.map((r) => r.label).join(' / ')}
        </div>
      )}

      {/* 校准模式提示当前校准的视角（常规商店展开 / 准备态商店收起） */}
      {calibrating && !hasRoutes && (
        <div
          style={{
            position: 'absolute',
            top: '18.5%',
            left: '50%',
            transform: 'translateX(-50%)',
            background: 'rgba(10, 14, 20, 0.92)',
            border: `1.5px solid ${shifted ? '#38bdf8' : '#34d399'}`,
            boxShadow: '0 4px 16px rgba(0,0,0,0.65)',
            borderRadius: '5px',
            padding: '4px 12px',
            color: '#ffffff',
            fontSize: '12px',
            fontWeight: 700,
            pointerEvents: 'none',
          }}
        >
          {shifted ? '4角校准中 · 准备/观战偏移棋盘（商店收起）' : '4角校准中 · 常规棋盘（商店展开）'}
        </div>
      )}

      {/* 4 角可拖拽校准手柄 */}
      {calibrating &&
        CORNERS.map((c) => {
          const pt = quad[c.key];
          return (
            <div
              key={c.key}
              class="ov-calib-handle"
              title={`拖动校准${shifted ? '准备态' : '常规'}棋盘${c.label}角`}
              style={{ left: `${pt.x * 100}%`, top: `${pt.y * 100}%` }}
              onMouseDown={startDragCorner(c.key)}
            />
          );
        })}
    </div>
  );
}
