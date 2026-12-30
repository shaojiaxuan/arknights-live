import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import {
  anchorToPositionStyle,
  computeAutoScale,
  computePhaseLayout,
  DEFAULT_OVERLAY_PREFERENCES,
  designWidthPx,
  MAX_WIDGET_SCALE,
  MIN_WIDGET_SCALE,
  resolveOverlayPhase,
  resolveResizeHandleCorner,
  resolveScaleOrigin,
  resolveWidgetOverridePhase,
  type ScaleOrigin,
} from '@shared/phase-layout';
import { resolveBackquoteTarget } from '@shared/enemy-expand';
import { matchesShortcutEvent } from '@engine/collapse-shortcut';
import { mountPluginThemeSync } from '@shared/theme-runtime';
import { isShiftedBoardState, resolveActiveBoardQuad } from '@shared/board-projection';
import { solveRoutesForEnemy, type TerrainCellLike } from '@shared/routes-solver';
import type {
  BoardQuad,
  FormationPlan,
  LiveStatus,
  OverlayBridgeApi,
  OverlayFramePayload,
  OverlayPhase,
  OverlayPreferences,
  OverlayRuntimeStatus,
  PlacementViewState,
  SimViewState,
  ViewState,
  WidgetAnchor,
  WidgetId,
} from '@shared/types';
import { checkSkillfulAura, showSkillfulAura } from './skillful-aura';
import { BoardProjectionLayer } from './widgets/BoardProjectionLayer';
import { EnemyWidget, type HoveredEnemyTarget } from './widgets/EnemyWidget';
import { SimPredictWidget } from './widgets/SimPredictWidget';
import { BossPredictWidget } from './widgets/BossPredictWidget';
import { BossDamageBarWidget } from './widgets/BossDamageBarWidget';
import { BanPoolWidget } from './widgets/BanPoolWidget';
import { QuickModalLayer, type QuickModalTab } from './widgets/QuickModalLayer';
import { FullscreenTopBar } from './widgets/FullscreenTopBar';

declare global {
  interface Window {
    overlayApi?: OverlayBridgeApi;
  }
}

const DEFAULT_STATUS: OverlayRuntimeStatus = {
  preview: false,
  attached: false,
  mode: 'idle',
  railVisible: false,
  unlocked: false,
  unlockReason: 'none',
  widgetsHidden: false,
  targetTitle: '',
  calibrating: false,
};

const BOSS_RECAP_LINGER_SEC = 15;

function hasBossRoundDamage(state: ViewState | null | undefined, round: number): boolean {
  return Boolean(
    state?.damage?.some(
      (d) =>
        d.round === round &&
        (d.startedAt != null || d.operators.length > 0 || d.players.some((p) => p.damage != null)),
    ),
  );
}

function resolvePostMatchBossRound(state: ViewState): number {
  if (state.round >= 15 && hasBossRoundDamage(state, 15)) return 15;
  if (hasBossRoundDamage(state, 14)) return 14;
  return state.round >= 15 ? 15 : 14;
}

export function OverlayApp() {
  const api = window.overlayApi;
  useEffect(() => mountPluginThemeSync(api), [api]);
  const [state, setState] = useState<ViewState | null>(null);
  const [moduleReminder, setModuleReminder] = useState<OverlayFramePayload['moduleReminder']>();
  const [listening, setListening] = useState(false);
  const [placement, setPlacement] = useState<PlacementViewState | null>(null);
  useEffect(() => api?.onPlacementState?.((p) => setPlacement(p)), [api]);
  const [livePhase, setLivePhase] = useState<LiveStatus['phase'] | null>(null);
  const [sim, setSim] = useState<SimViewState | null>(null);
  const [prefs, setPrefs] = useState<OverlayPreferences>(DEFAULT_OVERLAY_PREFERENCES);
  const [status, setStatus] = useState<OverlayRuntimeStatus>(DEFAULT_STATUS);
  const [routeData, setRouteData] = useState<unknown>(null);
  const [terrainCells, setTerrainCells] = useState<TerrainCellLike[] | null>(null);
  const [hoveredAura, setHoveredAura] = useState(false);
  const [hoveredEnemy, setHoveredEnemy] = useState<HoveredEnemyTarget | null>(null);
  const [hoveredDmgSegId, setHoveredDmgSegId] = useState<string | null>(null);
  const [r14RecapMode, setR14RecapMode] = useState<'auto' | 'manual' | 'dismissed'>('auto');
  const [r14RecapRemainSec, setR14RecapRemainSec] = useState<number>(BOSS_RECAP_LINGER_SEC);
  const [postMatchRecap, setPostMatchRecap] = useState<{
    state: ViewState;
    defaultRound: number;
    dismissed: boolean;
  } | null>(null);
  const [postMatchRemainSec, setPostMatchRemainSec] = useState<number>(BOSS_RECAP_LINGER_SEC);
  const [draggingId, setDraggingId] = useState<WidgetId | null>(null);
  const [resizingId, setResizingId] = useState<WidgetId | null>(null);
  const [snappedId, setSnappedId] = useState<WidgetId | null>(null);
  const [draggingCalibCorner, setDraggingCalibCorner] = useState(false);
  const [viewport, setViewport] = useState<{ w: number; h: number }>(() => ({
    w: window.innerWidth || 1920,
    h: window.innerHeight || 1080,
  }));
  const [modalTab, setModalTab] = useState<QuickModalTab | null>(null);
  const [banToggleSeq, setBanToggleSeq] = useState(0);
  const [waveToggleSeq, setWaveToggleSeq] = useState(0);
  const [topDrawerOpen, setTopDrawerOpen] = useState(false);
  const [enemyExpand, setEnemyExpand] = useState<{ expanded: boolean; twoCols: boolean }>({
    expanded: false,
    twoCols: false,
  });

  const tacticalHover = useRef<{ x: number; y: number } | null>(null);
  const widgetsHiddenRef = useRef(false);
  const expandShortcutRef = useRef('`');
  const finishEditDragRef = useRef<(() => void) | null>(null);
  const hoverInteractiveRef = useRef(false);
  const topHoverRef = useRef(false);
  const topPinnedRef = useRef(false);
  const suppressTopHoverRef = useRef(false);
  const hoveredDmgSegRef = useRef<string | null>(null);
  const hoveredDmgCardRef = useRef(false);
  const lastBossCombatStateRef = useRef<ViewState | null>(null);
  const phaseRef = useRef<OverlayPhase>('idle');
  const syncDirectHoverRef = useRef<(next: boolean) => void>(() => {});
  const statusUnlockedRef = useRef(false);
  const statusCalibratingRef = useRef(false);
  const prevUnlockedRef = useRef(false);
  const isPreviewRef = useRef(false);
  const draggingOpacityRef = useRef(false);
  const enterTimerRef = useRef<number | null>(null);
  const leaveTimerRef = useRef<number | null>(null);
  const snapTimerRef = useRef<number | null>(null);

  useEffect(() => {
    const onResize = () => {
      setViewport((prev) =>
        prev.w === window.innerWidth && prev.h === window.innerHeight
          ? prev
          : { w: window.innerWidth, h: window.innerHeight },
      );
    };
    window.addEventListener('resize', onResize);
    return () => {
      window.removeEventListener('resize', onResize);
      if (snapTimerRef.current != null) {
        window.clearTimeout(snapTimerRef.current);
        snapTimerRef.current = null;
      }
    };
  }, []);

  hoveredDmgSegRef.current = hoveredDmgSegId;
  statusUnlockedRef.current = status.unlocked;
  statusCalibratingRef.current = status.calibrating;
  expandShortcutRef.current = prefs.expandShortcut;
  const isPreview = status.targetTitle.includes('预览');
  isPreviewRef.current = isPreview;

  // 将前端全屏下拉栏开关态同步给主进程，以便仅在展开时动态捕获 Escape（平时绝不拦截游戏 Esc）
  useEffect(() => {
    void api?.setDrawerOpen?.(topDrawerOpen && !status.unlocked && !status.widgetsHidden);
  }, [api, topDrawerOpen, status.unlocked, status.widgetsHidden]);

  // 进入布局编辑 / 4 角校准时强制收起战况长抽屉；退回锁定态时抑制顶部悬停误弹并立即恢复穿透
  useEffect(() => {
    if (status.unlocked) {
      clearTopTimers();
      topPinnedRef.current = false;
      setTopDrawerOpen(false);
    } else if (prevUnlockedRef.current) {
      clearTopTimers();
      topPinnedRef.current = false;
      suppressTopHoverRef.current = topHoverRef.current;
      setTopDrawerOpen(false);
      syncDirectHoverRef.current(false);
    }
    prevUnlockedRef.current = status.unlocked;
  }, [status.unlocked]);

  // 进入 4 角校准时清空悬停敌情/伤害条与弹窗，保证 4×9 校准网格与四角视野纯净
  useEffect(() => {
    if (status.calibrating) {
      setHoveredEnemy(null);
      setHoveredDmgSegId(null);
      setModalTab((prev) => {
        if (prev) void api?.openModal?.(null);
        return null;
      });
    } else {
      setDraggingCalibCorner(false);
    }
  }, [api, status.calibrating]);

  const clearTopTimers = () => {
    if (enterTimerRef.current != null) {
      window.clearTimeout(enterTimerRef.current);
      enterTimerRef.current = null;
    }
    if (leaveTimerRef.current != null) {
      window.clearTimeout(leaveTimerRef.current);
      leaveTimerRef.current = null;
    }
  };

  const setActiveModal = (next: QuickModalTab | null) => {
    setModalTab(next);
    void api?.openModal?.(next);
  };

  // 外侧窄侧栏显示时自动收起全屏顶隙下拉栏，避免重复
  useEffect(() => {
    if (status.railVisible) {
      clearTopTimers();
      topPinnedRef.current = false;
      topHoverRef.current = false;
      setTopDrawerOpen(false);
    }
  }, [status.railVisible]);

  const dispatchBackquoteToggle = () => {
    if (widgetsHiddenRef.current) return;
    const target = resolveBackquoteTarget(phaseRef.current);
    if (target === 'ban_pool') {
      setBanToggleSeq((n) => n + 1);
    } else if (target === 'enemy') {
      setWaveToggleSeq((n) => n + 1);
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (modalTab) setActiveModal(null);
        topPinnedRef.current = false;
        setTopDrawerOpen(false);
      } else if (matchesShortcutEvent(e, expandShortcutRef.current)) {
        e.preventDefault?.();
        dispatchBackquoteToggle();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [modalTab]);

  useEffect(() => {
    if (!api) return;
    const syncDirectHover = (next: boolean) => {
      if (hoverInteractiveRef.current === next) return;
      hoverInteractiveRef.current = next;
      void api.setHoverInteractive?.(next);
    };
    syncDirectHoverRef.current = syncDirectHover;

    const syncTopHover = (inTopZone: boolean) => {
      if (!inTopZone) {
        suppressTopHoverRef.current = false;
      }
      if (inTopZone === topHoverRef.current) return;
      topHoverRef.current = inTopZone;
      clearTopTimers();
      if (inTopZone) {
        if (suppressTopHoverRef.current || statusUnlockedRef.current) return;
        enterTimerRef.current = window.setTimeout(() => {
          enterTimerRef.current = null;
          if (!suppressTopHoverRef.current && !statusUnlockedRef.current) setTopDrawerOpen(true);
        }, 120);
      } else {
        leaveTimerRef.current = window.setTimeout(() => {
          leaveTimerRef.current = null;
          if (!topPinnedRef.current && !statusUnlockedRef.current) {
            setTopDrawerOpen(false);
          }
        }, 320);
      }
    };

    const handlePoint = (px: number, py: number, updateHoverTargets: boolean) => {
      const hit = document.elementFromPoint(px, py);
      tacticalHover.current = hit?.closest('.ov-boss-predict, [data-skillful-hover]') ? { x: px, y: py } : null;
      const isInteractive = Boolean(hit?.closest('[data-direct-click="1"], [data-interactive-surface="1"]'));
      syncDirectHover(isInteractive);
      syncTopHover(Boolean(hit?.closest('[data-top-drawer-zone="1"]')));
      hoveredDmgCardRef.current = Boolean(hit?.closest('.ov-boss-dmg-card'));

      if (!updateHoverTargets || statusCalibratingRef.current) return;
      setHoveredAura(Boolean(hit?.closest('[data-skillful-hover]')));
      const segEl = hit?.closest('[data-dmg-seg]') as HTMLElement | null;
      const nextSegId = segEl?.dataset.dmgSeg || null;
      setHoveredDmgSegId((prev) => (prev === nextSegId ? prev : nextSegId));

      const el = hit?.closest('[data-enemy-id]') as HTMLElement | null;
      if (!el) {
        setHoveredEnemy((prev) => (prev ? null : prev));
        return;
      }
      const enemyId = el.dataset.enemyId || '';
      const name = el.dataset.enemyName || enemyId;
      const isBounty = el.dataset.enemyBounty === '1';
      const rNum = Number(el.dataset.enemyRound || 0);
      const round = Number.isFinite(rNum) && rNum > 0 ? rNum : undefined;
      setHoveredEnemy((prev) =>
        prev && prev.enemyId === enemyId && Boolean(prev.isBounty) === isBounty && prev.round === round
          ? prev
          : { enemyId, name, isBounty, round },
      );
    };

    let alive = true;
    let gotPrefsPush = false;
    const unsubs: Array<() => void> = [
      api.onFrame((payload) => {
        const nextState = payload.state;
        const notice = payload.moduleReminder;
        setModuleReminder(notice && notice.expiresAt > Date.now() ? notice : undefined);
        const nextPhase = resolveOverlayPhase(nextState);
        phaseRef.current = nextPhase;
        if (nextPhase === 'boss_combat') {
          if (hasBossRoundDamage(nextState, 14) || hasBossRoundDamage(nextState, 15)) {
            lastBossCombatStateRef.current = nextState;
          }
          setPostMatchRecap((prev) => (prev ? null : prev));
        } else if (nextPhase === 'idle') {
          const snap = lastBossCombatStateRef.current;
          if (snap) {
            lastBossCombatStateRef.current = null;
            setPostMatchRecap({
              state: snap,
              defaultRound: resolvePostMatchBossRound(snap),
              dismissed: false,
            });
            setPostMatchRemainSec(BOSS_RECAP_LINGER_SEC);
          }
        } else {
          lastBossCombatStateRef.current = null;
          setPostMatchRecap((prev) => (prev ? null : prev));
        }
        setState(nextState);
        setListening(Boolean(payload.listening));
        setLivePhase(payload.live?.phase ?? null);
      }),
      api.onSimState((s) => setSim(s)),
      api.onStatus((st) => {
        if (!st.unlocked) finishEditDragRef.current?.();
        if (widgetsHiddenRef.current !== st.widgetsHidden) {
          widgetsHiddenRef.current = st.widgetsHidden;
          tacticalHover.current = null;
          setHoveredAura(false);
          // 先清空原窗口的悬停与浮层，再接收 F10 等主动展开消息。
          clearTopTimers();
          topPinnedRef.current = false;
          topHoverRef.current = false;
          hoveredDmgCardRef.current = false;
          syncDirectHover(false);
          setTopDrawerOpen(false);
          setModalTab(null);
          setHoveredEnemy(null);
          setHoveredDmgSegId(null);
        }
        setStatus(st);
      }),
      api.onPreferences((p) => {
        gotPrefsPush = true;
        setPrefs((prev) => (draggingOpacityRef.current ? { ...p, panelOpacity: prev.panelOpacity } : p));
      }),
    ];

    const onDomMove = (ev: MouseEvent) => {
      handlePoint(ev.clientX, ev.clientY, isPreviewRef.current);
    };
    const onDomLeave = () => {
      tacticalHover.current = null;
      setHoveredAura(false);
      syncDirectHover(false);
      syncTopHover(false);
      hoveredDmgCardRef.current = false;
    };
    window.addEventListener('mousemove', onDomMove);
    window.addEventListener('mouseleave', onDomLeave);
    unsubs.push(() => {
      window.removeEventListener('mousemove', onDomMove);
      window.removeEventListener('mouseleave', onDomLeave);
      clearTopTimers();
      hoveredDmgCardRef.current = false;
      syncDirectHover(false);
    });

    if (api.onCursor) {
      unsubs.push(
        api.onCursor((pos) => {
          if (!pos.inside) {
            tacticalHover.current = null;
            setHoveredAura(false);
            syncDirectHover(false);
            syncTopHover(false);
            hoveredDmgCardRef.current = false;
            setHoveredEnemy((prev) => (prev ? null : prev));
            setHoveredDmgSegId((prev) => (prev ? null : prev));
            return;
          }
          handlePoint(pos.x * window.innerWidth, pos.y * window.innerHeight, true);
        }),
      );
    }
    if (api.onModal) {
      unsubs.push(
        api.onModal(({ tab }) => {
          setModalTab(tab === 'sim' || tab === 'team' || tab === 'attr' ? tab : null);
        }),
      );
    }
    if (api.onWavePlanToggle) {
      unsubs.push(
        api.onWavePlanToggle(() => {
          dispatchBackquoteToggle();
        }),
      );
    }
    if (api.onDrawerToggle) {
      unsubs.push(
        api.onDrawerToggle(() => {
          clearTopTimers();
          if (statusUnlockedRef.current) {
            void api.setDrawerOpen?.(false);
            return;
          }
          suppressTopHoverRef.current = false;
          setTopDrawerOpen((prev) => {
            const next = !prev;
            topPinnedRef.current = next;
            if (!next) {
              suppressTopHoverRef.current = topHoverRef.current;
              syncDirectHover(false);
            }
            return next;
          });
        }),
      );
    }
    if (api.onEscape) {
      unsubs.push(
        api.onEscape(() => {
          clearTopTimers();
          topPinnedRef.current = false;
          // 若按 Esc 时鼠标正悬停在顶隙区域，抑制自动悬停再展开，直到鼠标移出一次
          suppressTopHoverRef.current = topHoverRef.current;
          setTopDrawerOpen(false);
          setModalTab(null);
          syncDirectHover(false);
        }),
      );
    }
    void api.getPreferences().then((p) => {
      if (alive && !gotPrefsPush && p) setPrefs(p);
    }).catch(() => {});
    void api.routeData().then((d) => {
      if (alive) setRouteData(d);
    }).catch(() => {});
    void api.ready();
    return () => {
      alive = false;
      unsubs.forEach((u) => u());
    };
  }, [api]);

  // 加载当前关卡真实地形障碍，确保 SPFA 路线严格绕开箱子/墙壁/高台
  const mapStage = state && state.round >= 14 ? 'boss' : 'initial';
  useEffect(() => {
    if (!api || !state?.mapId) {
      setTerrainCells(null);
      return;
    }
    let alive = true;
    void api.terrainMap(state.mapId, mapStage).then((bundle) => {
      if (!alive) return;
      const cells = (bundle as { cells?: TerrainCellLike[] } | null)?.cells;
      setTerrainCells(Array.isArray(cells) ? cells : null);
    });
    return () => {
      alive = false;
    };
  }, [api, state?.mapId, mapStage]);

  const phase = useMemo(() => resolveOverlayPhase(state), [state]);

  // 站位求解：手动触发；结果只对求解时的那一回合有效，换回合或离开休整期就不再投影
  const placementLive = Boolean(
    placement && state && placement.round === state.round && state.phase === 'prep',
  );
  const formation = useMemo<FormationPlan | null>(() => {
    if (!placementLive || !placement || placement.status !== 'ready' || !placement.moves.length) return null;
    return {
      mode: 'full',
      objective: 'leak',
      status: 'ready',
      summary: placement.message,
      deltaLabel: `${placement.moves.length} 步`,
      actions: placement.moves.map((m) => ({ ...m })),
    };
  }, [placement, placementLive]);
  const solvePlacement = () => {
    if (!api?.placementSolve) return;
    setPlacement((prev) => ({
      status: 'running', message: '正在求解站位…', round: state?.round ?? null, mapId: state?.mapId ?? null,
      seat: null, requestedAt: Date.now(), result: null, moves: [], layout: [], benched: [], ...(prev && prev.status === 'running' ? prev : {}),
    }));
    void api.placementSolve().then((res) => setPlacement(res ?? null)).catch((err) => {
      setPlacement({ status: 'error', message: String(err), round: state?.round ?? null, mapId: null, seat: null, requestedAt: Date.now(), result: null, moves: [] });
    });
  };
  const clearPlacement = () => {
    setPlacement(null);
    void api?.placementClear?.();
  };
  phaseRef.current = phase;
  const layout = useMemo(() => computePhaseLayout(phase, prefs), [phase, prefs]);
  const autoScale = useMemo(() => computeAutoScale(viewport.w, viewport.h), [viewport.w, viewport.h]);
  const boardShifted = useMemo(() => isShiftedBoardState(state), [state]);
  const activeBoardQuad = useMemo(
    () => resolveActiveBoardQuad(prefs, boardShifted),
    [prefs, boardShifted],
  );
  const solvedRoutes = useMemo(() => {
    if (!hoveredEnemy || !state || !routeData) return [];
    return solveRoutesForEnemy(routeData, state, hoveredEnemy, terrainCells);
  }, [hoveredEnemy, state, routeData, terrainCells]);

  useEffect(() => {
    setHoveredEnemy(null);
    if (!state || state.round < 15) {
      setR14RecapMode('auto');
      setR14RecapRemainSec(BOSS_RECAP_LINGER_SEC);
    }
  }, [phase, state?.round]);

  const startDragWidget = (id: WidgetId) => (ev: MouseEvent) => {
    if (!status.unlocked || !api) return;
    if ((ev.target as HTMLElement)?.closest('button, [data-resize-handle="1"]')) return;
    const target = ev.currentTarget as HTMLElement;
    const scaleBox = (target.querySelector('.ov-scale-box') as HTMLElement | null) ?? target;
    const rect = scaleBox.getBoundingClientRect();
    const targetPhase = resolveWidgetOverridePhase(phase, id);
    const startX = ev.clientX;
    const startY = ev.clientY;
    const origLeft = rect.left;
    const origTop = rect.top;
    setDraggingId(id);

    const onMove = (me: MouseEvent) => {
      const vw = Math.max(1, window.innerWidth);
      const vh = Math.max(1, window.innerHeight);
      const nextX = Math.max(0, Math.min(95, ((origLeft + (me.clientX - startX)) / vw) * 100));
      const nextY = Math.max(0, Math.min(92, ((origTop + (me.clientY - startY)) / vh) * 100));
      setPrefs((prev) => ({
        ...prev,
        positionOverrides: {
          ...prev.positionOverrides,
          [targetPhase]: {
            ...(prev.positionOverrides?.[targetPhase] || {}),
            [id]: { x: Number(nextX.toFixed(2)), y: Number(nextY.toFixed(2)) },
          },
        },
      }));
    };
    const onUp = () => {
      finishEditDragRef.current = null;
      setDraggingId(null);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      setPrefs((latest) => {
        void api.setPreferences({ positionOverrides: latest.positionOverrides });
        return latest;
      });
    };
    finishEditDragRef.current = onUp;
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const applyWidgetScaleOverride = (
    targetPhase: OverlayPhase,
    id: WidgetId,
    nextScale: number | null,
    persist: boolean,
  ) => {
    setPrefs((prev) => {
      const prevPhaseMap = prev.scaleOverrides?.[targetPhase] || {};
      const nextPhaseMap = { ...prevPhaseMap };
      if (nextScale === null || Math.abs(nextScale - 1) < 0.005) {
        delete nextPhaseMap[id];
      } else {
        nextPhaseMap[id] = Number(
          Math.max(MIN_WIDGET_SCALE, Math.min(MAX_WIDGET_SCALE, nextScale)).toFixed(2),
        );
      }
      const nextOverrides = { ...prev.scaleOverrides };
      if (Object.keys(nextPhaseMap).length > 0) {
        nextOverrides[targetPhase] = nextPhaseMap;
      } else {
        delete nextOverrides[targetPhase];
      }
      if (persist) {
        void api?.setPreferences({ scaleOverrides: nextOverrides });
      }
      return { ...prev, scaleOverrides: nextOverrides };
    });
  };

  const resetWidgetScale = (id: WidgetId) => (ev: MouseEvent) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (!status.unlocked || !api) return;
    const targetPhase = resolveWidgetOverridePhase(phase, id);
    applyWidgetScaleOverride(targetPhase, id, null, true);
    setSnappedId(id);
    if (snapTimerRef.current != null) window.clearTimeout(snapTimerRef.current);
    snapTimerRef.current = window.setTimeout(() => {
      snapTimerRef.current = null;
      setSnappedId((cur) => (cur === id ? null : cur));
    }, 650);
  };

  const startResizeWidget = (id: WidgetId, origin: ScaleOrigin, startUserScale: number) => (ev: MouseEvent) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (!status.unlocked || !api) return;
    const boxEl = (ev.currentTarget as HTMLElement).closest('.ov-scale-box') as HTMLElement | null;
    if (!boxEl) return;
    const rect = boxEl.getBoundingClientRect();
    const targetPhase = resolveWidgetOverridePhase(phase, id);

    const pivotX = origin.includes('right')
      ? rect.right
      : origin.includes('center')
        ? (rect.left + rect.right) / 2
        : rect.left;
    const pivotY = origin.includes('bottom') ? rect.bottom : rect.top;
    const dx0 = ev.clientX - pivotX;
    const dy0 = ev.clientY - pivotY;
    const d0 = Math.max(24, Math.hypot(dx0, dy0));
    const ux = dx0 / d0;
    const uy = dy0 / d0;

    setResizingId(id);
    setSnappedId(null);

    const onMove = (me: MouseEvent) => {
      const proj = (me.clientX - pivotX) * ux + (me.clientY - pivotY) * uy;
      let next = startUserScale * (proj / d0);
      next = Math.max(MIN_WIDGET_SCALE, Math.min(MAX_WIDGET_SCALE, next));
      if (Math.abs(next - 1) <= 0.025) {
        next = 1;
        setSnappedId(id);
      } else {
        setSnappedId((cur) => (cur === id ? null : cur));
      }
      applyWidgetScaleOverride(targetPhase, id, next, false);
    };
    const onUp = () => {
      finishEditDragRef.current = null;
      setResizingId(null);
      setSnappedId(null);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      setPrefs((latest) => {
        void api.setPreferences({ scaleOverrides: latest.scaleOverrides });
        return latest;
      });
    };
    finishEditDragRef.current = onUp;
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  const handleQuadChange = (nextQuad: BoardQuad) => {
    if (boardShifted) {
      setPrefs((prev) => ({ ...prev, readyBoardQuad: nextQuad }));
      void api?.setPreferences({ readyBoardQuad: nextQuad });
      return;
    }
    setPrefs((prev) => ({ ...prev, boardQuad: nextQuad }));
    void api?.setPreferences({ boardQuad: nextQuad });
  };

  const assetsBase = api?.assetsBase || '../../../assets';
  const hasR14Damage = hasBossRoundDamage(state, 14);
  const showR14RecapInPrep =
    phase === 'boss_prep' &&
    state?.round === 15 &&
    hasR14Damage &&
    r14RecapMode !== 'dismissed' &&
    !prefs.disabledWidgets?.boss_damage;
  const showPostMatchRecap =
    phase === 'idle' &&
    Boolean(postMatchRecap && !postMatchRecap.dismissed) &&
    !prefs.disabledWidgets?.boss_damage;
  const bossDamageVisible =
    !status.widgetsHidden &&
    !status.calibrating &&
    (showR14RecapInPrep || showPostMatchRecap || layout.boss_damage.visible);

  useEffect(() => {
    if (!bossDamageVisible) {
      setHoveredDmgSegId(null);
      if (hoveredDmgCardRef.current) {
        hoveredDmgCardRef.current = false;
        syncDirectHoverRef.current(false);
      }
    }
  }, [bossDamageVisible]);

  // R14 结束切入 R15 休整时自动滞留 15s（悬停面板或解锁态时暂停倒计时，防止截图被打断）
  const r14AutoCounting = showR14RecapInPrep && r14RecapMode === 'auto';
  useEffect(() => {
    if (!r14AutoCounting) return;
    setR14RecapRemainSec(BOSS_RECAP_LINGER_SEC);
    const timer = window.setInterval(() => {
      if (hoveredDmgSegRef.current || hoveredDmgCardRef.current || statusUnlockedRef.current) return;
      setR14RecapRemainSec((prev) => {
        if (prev <= 1) {
          setR14RecapMode('dismissed');
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => {
      window.clearInterval(timer);
    };
  }, [r14AutoCounting]);

  // 终波 Boss（R15 通关/结算或 R14 结束）后自动滞留 15s（悬停面板或解锁态时暂停，点击收起或进入新对局立即消失）
  useEffect(() => {
    if (!showPostMatchRecap) return;
    setPostMatchRemainSec(BOSS_RECAP_LINGER_SEC);
    const timer = window.setInterval(() => {
      if (hoveredDmgSegRef.current || hoveredDmgCardRef.current || statusUnlockedRef.current) return;
      setPostMatchRemainSec((prev) => {
        if (prev <= 1) {
          setPostMatchRecap((cur) => (cur ? { ...cur, dismissed: true } : null));
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => {
      window.clearInterval(timer);
    };
  }, [showPostMatchRecap, postMatchRecap?.state]);

  const usePostMatchSnapshot = phase === 'idle' && Boolean(postMatchRecap);
  const bossDamageState = usePostMatchSnapshot ? postMatchRecap!.state : state;
  const dismissBossRecap = showPostMatchRecap
    ? () => {
        setPostMatchRecap((cur) => (cur ? { ...cur, dismissed: true } : null));
        syncDirectHoverRef.current(false);
      }
    : showR14RecapInPrep
      ? () => {
          setR14RecapMode('dismissed');
          syncDirectHoverRef.current(false);
        }
      : null;

  const showAura = showSkillfulAura(phase, status, layout, showR14RecapInPrep);
  const aura = showAura ? checkSkillfulAura(state) : null;
  const auraActive = Boolean(aura?.active);
  useEffect(() => setHoveredAura(false), [showAura, phase, state?.round, state?.viewingSeat, auraActive]);
  // 推演首遍回传时按钮和灵巧行可能在静止光标下移动；重新命中，及时恢复穿透。
  useEffect(() => {
    const point = tacticalHover.current;
    if (!point) return;
    const hit = document.elementFromPoint(point.x, point.y);
    setHoveredAura(Boolean(auraActive && hit?.closest('[data-skillful-hover]')));
    syncDirectHoverRef.current(Boolean(hit?.closest('[data-direct-click="1"], [data-interactive-surface="1"]')));
  }, [sim, showAura, showR14RecapInPrep, phase, auraActive]);
  const auraHint = aura && (
    aura.active ? (
      <div class={`ov-card ov-aura ${aura.missed.length ? 'accent-rose' : 'accent-emerald'}`} data-skillful-hover="1">
        <span class="ov-muted">灵巧 {aura.stacks ?? '?'} 层 · {aura.stacks == null ? '仅确定项' : aura.wide ? '周围 8 格' : '周围 4 格'} · 悬停看范围</span>
        <div>{aura.missed.length ? `漏吃灵巧 · ${aura.missed.map(u => u.name).join('、')}` : aura.stacks == null ? '暂无确定漏吃' : '灵巧已全覆盖'}</div>
      </div>
    ) : (
      <div class="ov-card ov-aura accent-rose">
        <span class="ov-muted">
          灵巧 {aura.stacks} 层 · 未激活{aura.memberCount < aura.minTier ? `（${aura.memberCount}/${aura.minTier}）` : ''}
        </span>
        <div>高灵巧未开预警</div>
      </div>
    )
  );

  const wrapClass = (id: WidgetId, visibleOverride?: boolean, extraClass?: string) => {
    const spec = layout[id];
    const isVisible =
      !status.widgetsHidden &&
      !status.calibrating &&
      (visibleOverride !== undefined ? visibleOverride : spec.visible);
    return [
      'ov-widget',
      spec.theme === 'tactical' ? 'ov-tactical' : 'ov-hud',
      !isVisible ? 'ov-hidden' : '',
      draggingId === id ? 'ov-dragging' : '',
      resizingId === id ? 'ov-resizing' : '',
      extraClass || '',
    ]
      .filter(Boolean)
      .join(' ');
  };

  const enemyAnchor: WidgetAnchor =
    phase === 'prep' && enemyExpand.expanded
      ? prefs.positionOverrides?.prep?.enemy
        ? { ...layout.enemy.anchor, width: enemyExpand.twoCols ? 35 : 22 }
        : { bottom: 38, right: 11.5, width: enemyExpand.twoCols ? 35 : 22 }
      : layout.enemy.anchor;

  const renderScaledBox = (
    id: WidgetId,
    anchor: WidgetAnchor,
    userScale: number,
    children: ComponentChildren,
    fitContentWidth = false,
  ) => {
    const origin = resolveScaleOrigin(anchor);
    const corner = resolveResizeHandleCorner(origin);
    const totalScale = Number((autoScale * userScale).toFixed(4));
    const showEditChrome = status.unlocked && !status.calibrating;
    const isResizing = resizingId === id;
    const isSnapped = snappedId === id;
    const showBadge = showEditChrome && (isResizing || isSnapped || Math.abs(userScale - 1) >= 0.005);
    const boxStyle: Record<string, string | number> = {
      transformOrigin: origin,
      '--ov-widget-scale': String(totalScale),
    };
    if (!fitContentWidth) {
      boxStyle.width = `${designWidthPx(anchor.width)}px`;
    }
    if (Math.abs(totalScale - 1) >= 0.001) {
      boxStyle.transform = `scale(${totalScale})`;
    }

    return (
      <div class="ov-scale-box" style={boxStyle}>
        {children}
        {showBadge && (
          <div class={`ov-scale-badge mono badge-${corner} ${isSnapped ? 'is-snapped' : ''}`}>
            {Math.round(userScale * 100)}%
            {isSnapped ? ' · 吸附' : ''}
          </div>
        )}
        {showEditChrome && (
          <div
            class={`ov-resize-handle pos-${corner} ${isResizing ? 'is-active' : ''}`}
            data-resize-handle="1"
            onMouseDown={startResizeWidget(id, origin, userScale)}
            onDblClick={resetWidgetScale(id)}
            title="拖动等比缩放，双击复位 100%"
          >
            ⤢
          </div>
        )}
      </div>
    );
  };

  // 全屏或外侧窄侧栏未显示时，启用方案 B 顶隙隐藏拉片 → 下拉虚拟侧栏
  const showFullscreenTopBar = status.widgetsHidden || !status.railVisible;
  const atSettlement = moduleReminder?.stage === 'settlement';
  const attachToSim = layout.sim.visible && !atSettlement;
  const reminder = moduleReminder && !status.widgetsHidden && !status.unlocked && !status.calibrating && (
    <div
      key={moduleReminder.expiresAt}
      class={`ov-module-reminder ${atSettlement ? 'is-settlement' : attachToSim ? 'is-attached' : 'is-opening'}`}
      role="status"
    >
      <strong>{atSettlement ? '⚠ 别忘了装备模组' : '⚠ 未装备模组'}</strong>
      <div>{atSettlement && '本局未装备模组：'}{moduleReminder.names.join('、')}</div>
      {atSettlement && <small>建议在下一局开始前检查干员配置</small>}
    </div>
  );

  return (
    <div
      class={`ov-stage ${status.unlocked ? 'ov-unlocked' : ''}`}
      style={{
        ...(prefs.panelOpacity == null ? {} : { '--ov-panel-alpha': String(prefs.panelOpacity) }),
        // 底色很淡时靠文字阴影保证可读（HUD 卡片自带，其余继承这里）
        ...(prefs.panelOpacity != null && prefs.panelOpacity < 0.7 ? { textShadow: 'var(--hud-text-shadow)' } : {}),
        '--ov-auto-scale': String(autoScale),
        ...(isPreview
          ? {
              border: '1px dashed rgba(56, 189, 248, 0.45)',
              background: 'rgba(10, 14, 20, 0.08)',
            }
          : {}),
      }}
    >
      {/* 4×9 战场透视投影层：悬停敌人/悬赏路径 + 准备态/查看队友偏移自适应 + 4角校准 */}
      {!status.widgetsHidden && (
        <BoardProjectionLayer
          quad={activeBoardQuad}
          shifted={boardShifted}
          routes={solvedRoutes}
          aura={hoveredAura && auraActive ? aura : null}
          formation={formation}
          calibrating={status.calibrating}
          onQuadChange={handleQuadChange}
          onDraggingCornerChange={setDraggingCalibCorner}
        />
      )}

      {!attachToSim && reminder}

      {/* 整组隐藏可同时移除所有直点热区，保留 EnemyWidget 的战斗计时和展开状态。 */}
      {state && (
        <div class="ov-widgets" hidden={status.widgetsHidden}>
          <div
            class={wrapClass('sim')}
            style={anchorToPositionStyle(layout.sim.anchor)}
            onMouseDown={startDragWidget('sim')}
          >
            {renderScaledBox(
              'sim',
              layout.sim.anchor,
              layout.sim.scale,
              <>
                <SimPredictWidget
                  state={state}
                  sim={sim}
                  assetsBase={assetsBase}
                  unlocked={status.unlocked}
                  onRerun={() => {
                    void api?.simRun({ force: true });
                  }}
                  onOpenDetail={() => setActiveModal('sim')}
                  placement={placementLive || placement?.status === 'running' ? placement : null}
                  canSolvePlacement={Boolean(api?.placementSolve) && phase === 'prep'}
                  onSolvePlacement={solvePlacement}
                  onClearPlacement={clearPlacement}
                />
                {attachToSim && reminder}
              </>,
            )}
          </div>

          <div
            class={wrapClass('ban_pool')}
            style={anchorToPositionStyle(layout.ban_pool.anchor)}
            onMouseDown={startDragWidget('ban_pool')}
          >
            {renderScaledBox(
              'ban_pool',
              layout.ban_pool.anchor,
              layout.ban_pool.scale,
              <BanPoolWidget
                state={state}
                assetsBase={assetsBase}
                active={phase === 'prematch' && !status.widgetsHidden && layout.ban_pool.visible}
                unlocked={status.unlocked}
                defaultExpanded={isPreview}
                expandShortcut={prefs.expandShortcut}
                toggleSignal={banToggleSeq}
              />,
            )}
          </div>

          <div
            class={wrapClass('enemy', undefined, layout.enemy.variant === 'decision' ? 'ov-widget-decision' : undefined)}
            style={anchorToPositionStyle(enemyAnchor)}
            onMouseDown={startDragWidget('enemy')}
          >
            {renderScaledBox(
              'enemy',
              enemyAnchor,
              layout.enemy.scale,
              <EnemyWidget
                sim={sim}
                spec={layout.enemy}
                state={state}
                assetsBase={assetsBase}
                unlocked={status.unlocked}
                hovered={hoveredEnemy}
                expandShortcut={prefs.expandShortcut}
                toggleSignal={waveToggleSeq}
                onHoverEnemy={setHoveredEnemy}
                onExpandedChange={setEnemyExpand}
              />,
              layout.enemy.variant === 'decision',
            )}
          </div>

          <div
            class={wrapClass('boss_predict', showR14RecapInPrep ? false : undefined)}
            style={anchorToPositionStyle(layout.boss_predict.anchor)}
            onMouseDown={startDragWidget('boss_predict')}
          >
            {renderScaledBox(
              'boss_predict',
              layout.boss_predict.anchor,
              layout.boss_predict.scale,
              <>
                <BossPredictWidget
                  state={state}
                  sim={sim}
                  assetsBase={assetsBase}
                  unlocked={status.unlocked}
                  hasR14Recap={phase === 'boss_prep' && state.round === 15 && hasR14Damage && !prefs.disabledWidgets?.boss_damage}
                  onOpenR14Recap={() => {
                    setR14RecapMode('manual');
                    syncDirectHoverRef.current(false);
                  }}
                />
                {phase === 'boss_prep' && auraHint}
              </>,
            )}
          </div>

          <div
            class={wrapClass('boss_damage', showR14RecapInPrep || showPostMatchRecap ? true : undefined)}
            style={anchorToPositionStyle(layout.boss_damage.anchor)}
            onMouseDown={startDragWidget('boss_damage')}
          >
            {renderScaledBox(
              'boss_damage',
              layout.boss_damage.anchor,
              layout.boss_damage.scale,
              <BossDamageBarWidget
                state={bossDamageState!}
                assetsBase={assetsBase}
                unlocked={status.unlocked}
                defaultRound={
                  usePostMatchSnapshot ? postMatchRecap!.defaultRound : showR14RecapInPrep ? 14 : null
                }
                forceSettled={usePostMatchSnapshot}
                dismissCountdownSec={
                  showPostMatchRecap
                    ? postMatchRemainSec
                    : r14AutoCounting
                      ? r14RecapRemainSec
                      : null
                }
                dismissTitle={
                  usePostMatchSnapshot
                    ? '收起战报（悬停面板可暂停倒计时）'
                    : '收起战报，切回 R15 预测卡（随时可再切回；悬停面板可暂停倒计时）'
                }
                onDismissToPredict={dismissBossRecap}
                hoveredSegId={hoveredDmgSegId}
                onHoverSegId={setHoveredDmgSegId}
              />,
            )}
          </div>

          <QuickModalLayer
            tab={modalTab}
            state={state}
            sim={sim}
            assetsBase={assetsBase}
            onSelectTab={(t) => setActiveModal(t)}
            onClose={() => setActiveModal(null)}
            onRerunSim={() => {
              void api?.simRun({ force: true });
            }}
          />
        </div>
      )}

      {/* 全屏模式（或无外侧窄侧栏时）：方案 B 顶隙隐藏拉片 → 下拉虚拟侧栏（解锁/校准态自动切为贴顶单行条） */}
      {showFullscreenTopBar && (
        <FullscreenTopBar
          open={topDrawerOpen}
          collapseShortcut={prefs.collapseShortcut}
          onCollapseChange={(collapsed) => {
            // 直点恢复后，鼠标仍在拉片上时不自动弹出控制栏。
            suppressTopHoverRef.current = !collapsed;
            void api?.setPreferences({ collapsed });
          }}
          dimmed={draggingCalibCorner}
          listening={listening}
          livePhase={livePhase}
          state={state}
          sim={sim}
          status={status}
          drawerPercent={prefs.drawerPercent}
          onDrawerPercentChange={(drawerPercent) => {
            setPrefs((prev) => ({ ...prev, drawerPercent }));
            void api?.setPreferences({ drawerPercent });
          }}
          panelOpacity={prefs.panelOpacity}
          assetsBase={assetsBase}
          onPreviewPanelOpacity={(next) => {
            setPrefs((prev) => ({ ...prev, panelOpacity: next }));
          }}
          onCommitPanelOpacity={(next) => {
            setPrefs((prev) => ({ ...prev, panelOpacity: next }));
            void api?.setPreferences({ panelOpacity: next });
          }}
          onOpacityDragChange={(dragging) => {
            draggingOpacityRef.current = dragging;
          }}
          onToggleOpen={() => {
            clearTopTimers();
            suppressTopHoverRef.current = false;
            setTopDrawerOpen((prev) => {
              const next = !prev;
              topPinnedRef.current = next;
              if (!next) suppressTopHoverRef.current = true;
              return next;
            });
          }}
          onClose={() => {
            clearTopTimers();
            topPinnedRef.current = false;
            suppressTopHoverRef.current = true;
            setTopDrawerOpen(false);
            hoverInteractiveRef.current = false;
            void api?.setHoverInteractive?.(false);
            if (status.unlocked) {
              void api?.toggleUnlock();
            }
          }}
          onToggleUnlock={() => {
            void api?.toggleUnlock();
          }}
          onSetCalibrating={(on) => {
            void api?.setCalibrating(on);
          }}
          onResetLayout={() => {
            void api?.resetLayout();
          }}
          onRerunSim={() => {
            void api?.simRun({ force: true });
          }}
        />
      )}
    </div>
  );
}
