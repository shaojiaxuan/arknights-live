import { DRAWER_SCALE } from '../../../src/engine/drawer-scale';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { BanBondView, LiveStatus, OverlayRuntimeStatus, SimViewState, ViewState } from '@shared/types';
import { resolveCompanionStatus, resolveFullscreenTopBarMode } from '@shared/phase-layout';
import { AssistBalanceWidget, RoundStacksWidget } from '@shared/LiveRailWidgets';
import { BanSinglePopover, InlineBanChipsWidget, hasPagerShop3Access } from '@shared/BanPoolWidgets';

interface Props {
  open: boolean;
  dimmed?: boolean;
  listening: boolean;
  livePhase?: LiveStatus['phase'] | null;
  state: ViewState | null;
  sim: SimViewState | null;
  status: OverlayRuntimeStatus;
  drawerPercent: number;
  onDrawerPercentChange: (percent: number) => void;
  panelOpacity: number | null;
  assetsBase: string;
  collapseShortcut: string;
  onCollapseChange: (collapsed: boolean) => void;
  onToggleOpen: () => void;
  onClose: () => void;
  onToggleUnlock: () => void;
  onSetCalibrating: (on: boolean) => void;
  onPreviewPanelOpacity: (next: number | null) => void;
  onCommitPanelOpacity: (next: number | null) => void;
  onOpacityDragChange?: (dragging: boolean) => void;
  onResetLayout: () => void;
  onRerunSim: () => void;
}

/**
 * 全屏模式方案 B：顶隙隐藏拉片 → 下拉虚拟侧栏。
 * - 常态贴屏幕顶边「盟约圆盘右侧 ↔ 倒计时电视左侧」的纯空黑崖区（x: 75.8%, y: 0%），
 *   绝不遮挡盟约圆、倒计时、技能头像与右下刷新/冻结键，且无多显示器左右边缘滑出问题。
 * - 鼠标移入或按 F10 向下展开同款精简虚拟侧栏（解锁 / 重算 + 本回合叠层 + 协防与血量可视化）；
 *   鼠标移回游戏区自动收回，且外围游戏画面全程保持点击穿透。
 * - 进入布局编辑（解锁）时切换为宽 256px 贴顶双行操作胶囊（与下拉侧栏同宽，高约 55px）；
 *   进入 4 角校准时收起底色行退为单行条（高约 31px），绝不遮挡盟约圆、棋盘右上角点与拖拽区。
 */
export function FullscreenTopBar({
  open,
  dimmed = false,
  listening,
  livePhase,
  state,
  sim,
  status,
  drawerPercent,
  onDrawerPercentChange,
  panelOpacity,
  assetsBase,
  collapseShortcut,
  onCollapseChange,
  onToggleOpen,
  onClose,
  onToggleUnlock,
  onSetCalibrating,
  onPreviewPanelOpacity,
  onCommitPanelOpacity,
  onOpacityDragChange,
  onResetLayout,
  onRerunSim,
}: Props) {
  const [hoveredBond, setHoveredBond] = useState<BanBondView | null>(null);
  const pendingOpacityRef = useRef<number | null | undefined>(undefined);
  const lastCommittedOpacityRef = useRef<number | null | undefined>(undefined);
  const draggingOpacityRef = useRef(false);
  const commitOpacityRef = useRef(onCommitPanelOpacity);
  const dragChangeRef = useRef(onOpacityDragChange);
  commitOpacityRef.current = onCommitPanelOpacity;
  dragChangeRef.current = onOpacityDragChange;

  const opacityPct = panelOpacity == null ? 85 : Math.round(Math.max(0, Math.min(1, panelOpacity)) * 100);
  const isPrematch = state?.phase === 'prematch' && (!state.round || state.round <= 0);
  const badge = resolveCompanionStatus(state, listening, livePhase);
  const dotCls = badge.dot === 'idle' ? '' : badge.dot;
  const simRunning = sim?.status === 'running';
  const showInGameBan = Boolean(!isPrematch && state?.banPool?.bonds?.length);
  const mode = resolveFullscreenTopBarMode({
    drawerOpen: open,
    unlocked: status.unlocked,
    calibrating: status.calibrating,
  });
  const showFullDrawer = !status.widgetsHidden && mode === 'drawer';

  useEffect(() => {
    if (!showFullDrawer || !showInGameBan) {
      setHoveredBond(null);
    }
  }, [showFullDrawer, showInGameBan]);

  // 编辑态中途退出或组件卸载时，确保尚未提交的底色滑块值落盘且释放拖拽锁
  useEffect(() => {
    if (mode !== 'edit_bar') {
      if (pendingOpacityRef.current !== undefined) {
        const val = pendingOpacityRef.current;
        pendingOpacityRef.current = undefined;
        lastCommittedOpacityRef.current = val;
        commitOpacityRef.current(val);
      }
      if (draggingOpacityRef.current) {
        draggingOpacityRef.current = false;
        dragChangeRef.current?.(false);
      }
    }
  }, [mode]);

  useEffect(() => {
    const flushDragEnd = () => {
      if (!draggingOpacityRef.current) return;
      draggingOpacityRef.current = false;
      dragChangeRef.current?.(false);
      if (pendingOpacityRef.current !== undefined) {
        const val = pendingOpacityRef.current;
        pendingOpacityRef.current = undefined;
        lastCommittedOpacityRef.current = val;
        commitOpacityRef.current(val);
      }
    };
    const onVisibilityChange = () => {
      if (document.hidden) flushDragEnd();
    };
    window.addEventListener('pointerup', flushDragEnd);
    window.addEventListener('pointercancel', flushDragEnd);
    window.addEventListener('mouseup', flushDragEnd);
    window.addEventListener('blur', flushDragEnd);
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      window.removeEventListener('pointerup', flushDragEnd);
      window.removeEventListener('pointercancel', flushDragEnd);
      window.removeEventListener('mouseup', flushDragEnd);
      window.removeEventListener('blur', flushDragEnd);
      document.removeEventListener('visibilitychange', onVisibilityChange);
      flushDragEnd();
    };
  }, []);

  const parseOpacityValue = (rawStr: string): number | null => {
    const raw = Number(rawStr);
    if (!Number.isFinite(raw)) return null;
    return Math.round(Math.max(0, Math.min(100, raw))) / 100;
  };

  // 同步当前帧中的最新对象（防止切局后残留旧引用）
  const activePopoverBond =
    showFullDrawer && showInGameBan && hoveredBond
      ? state?.banPool?.bonds.find((b) => b.id === hoveredBond.id && b.survivors.length > 0) ?? null
      : null;

  const shortcutHint = collapseShortcut ? `（${collapseShortcut}）` : '';
  // 收起时只保留直点按钮。不要挂 data-top-drawer-zone，经过这里不能触发自动展开。
  if (status.widgetsHidden) {
    return (
      <button
        type="button"
        class="ov-top-tab is-muted"
        data-direct-click="1"
        title={`恢复悬浮窗${shortcutHint}`}
        aria-label="恢复悬浮窗"
        onClick={() => onCollapseChange(false)}
      >
        恢复
      </button>
    );
  }
  const collapseButton = (
    <button
      type="button"
      class={showFullDrawer ? 'ov-top-btn' : mode === 'tab' ? 'ov-tab-collapse' : 'ov-top-edit-btn'}
      data-direct-click="1"
      title={`收起悬浮窗${shortcutHint}，保留顶部恢复按钮`}
      aria-label="收起悬浮窗"
      onClick={() => onCollapseChange(true)}
    >
      {showFullDrawer ? '收起悬浮窗' : '收起'}
    </button>
  );

  return (
    <div
      class="ov-top-bar-root"
      style={{ '--ov-drawer-factor': drawerPercent / 100 }}
      onMouseLeave={() => setHoveredBond(null)}
    >
      {activePopoverBond && (
        <BanSinglePopover
          bond={activePopoverBond}
          assetsBase={assetsBase}
          onMouseEnter={() => setHoveredBond(activePopoverBond)}
          onMouseLeave={() => setHoveredBond(null)}
        />
      )}

      {mode === 'calib_bar' || mode === 'edit_bar' ? (
        <div
          class={`ov-top-edit-bar ${mode === 'calib_bar' ? 'is-calibrating' : 'is-edit'} ${dimmed ? 'is-dimmed' : ''}`}
          data-interactive-surface="1"
          data-top-drawer-zone="1"
        >
          <div class="ov-top-edit-row">
            <span class="ov-top-edit-tag">
              <span class={`ov-top-dot ${mode === 'calib_bar' ? 'live' : 'waiting'}`} />
              <span>{mode === 'calib_bar' ? '4角校准' : '界面编辑'}</span>
            </span>
            <div class="ov-top-edit-btns">
              {collapseButton}
              <button
                type="button"
                class={`ov-top-edit-btn ${mode === 'calib_bar' ? 'is-calib-done' : ''}`}
                data-direct-click="1"
                onClick={() => onSetCalibrating(mode !== 'calib_bar')}
                title={mode === 'calib_bar' ? '退出 4 角校准（保留当前校准结果）' : '拖动棋盘 4 个角点校准敌情路线投影'}
              >
                {mode === 'calib_bar' ? '完成校准' : '4角校准'}
              </button>
              <button
                type="button"
                class="ov-top-edit-btn"
                data-direct-click="1"
                onClick={onResetLayout}
                title="恢复所有挂件与棋盘默认位置"
              >
                重置布局
              </button>
              <button
                type="button"
                class="ov-top-edit-btn is-lock"
                data-direct-click="1"
                onClick={onClose}
                title="完成编辑并恢复游戏穿透（F9 / Esc）"
              >
                ✓ 完成
              </button>
            </div>
          </div>
          {mode === 'edit_bar' && (
            <div
              class="ov-top-opacity"
              data-direct-click="1"
              onMouseDown={(e) => e.stopPropagation()}
              title="拖动实时调节悬浮窗底色不透明度（0–100%）"
            >
              <span class="ov-top-opacity-lbl">底色</span>
              <input
                type="range"
                min={0}
                max={100}
                step={5}
                value={opacityPct}
                aria-label="悬浮窗底色不透明度"
                data-direct-click="1"
                onPointerDown={() => {
                  draggingOpacityRef.current = true;
                  lastCommittedOpacityRef.current = undefined;
                  dragChangeRef.current?.(true);
                }}
                onMouseDown={() => {
                  draggingOpacityRef.current = true;
                  lastCommittedOpacityRef.current = undefined;
                  dragChangeRef.current?.(true);
                }}
                onInput={(e) => {
                  const next = parseOpacityValue((e.currentTarget as HTMLInputElement).value);
                  if (next == null) return;
                  pendingOpacityRef.current = next;
                  lastCommittedOpacityRef.current = undefined;
                  onPreviewPanelOpacity(next);
                }}
                onChange={(e) => {
                  const next = parseOpacityValue((e.currentTarget as HTMLInputElement).value);
                  if (next == null) return;
                  const hadPending = pendingOpacityRef.current !== undefined;
                  pendingOpacityRef.current = undefined;
                  if (draggingOpacityRef.current) {
                    draggingOpacityRef.current = false;
                    dragChangeRef.current?.(false);
                  }
                  if (!hadPending && lastCommittedOpacityRef.current === next) {
                    lastCommittedOpacityRef.current = undefined;
                    return;
                  }
                  lastCommittedOpacityRef.current = next;
                  onCommitPanelOpacity(next);
                }}
              />
              <button
                type="button"
                class="mono ov-top-opacity-reset"
                data-direct-click="1"
                disabled={panelOpacity == null}
                onClick={() => {
                  pendingOpacityRef.current = undefined;
                  lastCommittedOpacityRef.current = undefined;
                  if (draggingOpacityRef.current) {
                    draggingOpacityRef.current = false;
                    dragChangeRef.current?.(false);
                  }
                  onCommitPanelOpacity(null);
                }}
                title={panelOpacity == null ? '当前为默认不透明度' : '点击恢复默认底色不透明度'}
              >
                {panelOpacity == null ? '默认' : `${opacityPct}% ↺`}
              </button>
            </div>
          )}
        </div>
      ) : mode === 'tab' ? (
        <div class="ov-top-tab ov-tab-controls">
          <button
            type="button"
            data-direct-click="1"
            data-top-drawer-zone="1"
            onClick={onToggleOpen}
            title="移入或按 F10 展开全屏控制与战况栏"
          >
            <span class={`ov-top-dot ${dotCls}`} />
            <span class="mono">{badge.tabLabel}</span>
            <span class="ov-top-caret">▾</span>
          </button>
          {collapseButton}
        </div>
      ) : (
        <div
          class="ov-top-drawer"
          data-interactive-surface="1"
          data-top-drawer-zone="1"
        >
          <div class="ov-top-drawer-head">
            <span class="ov-top-drawer-brand">
              <span class={`ov-top-dot ${dotCls}`} />
              <strong class="mono">{badge.drawerTitle}</strong>
              <span>{badge.drawerSub}</span>
            </span>
            <div class="ov-drawer-zoom" role="group" aria-label="展开面板缩放">
              <button type="button" aria-label="缩小面板" disabled={drawerPercent <= DRAWER_SCALE.min}
                onClick={() => onDrawerPercentChange(drawerPercent - DRAWER_SCALE.step)}>−</button>
              <button type="button" title="恢复至 100%" aria-label="重置面板缩放"
                onClick={() => onDrawerPercentChange(DRAWER_SCALE.default)}>{drawerPercent}%</button>
              <button type="button" aria-label="放大面板" disabled={drawerPercent >= DRAWER_SCALE.max}
                onClick={() => onDrawerPercentChange(drawerPercent + DRAWER_SCALE.step)}>+</button>
            </div>
            <button
              type="button"
              class="ov-top-close"
              data-direct-click="1"
              onClick={onClose}
              title="收起控制栏（F10 / Esc）"
            >
              关闭栏 ▴
            </button>
          </div>

          <div class="ov-top-actions">
            <button
              type="button"
              class="ov-top-btn"
              onClick={onToggleUnlock}
              title="进入界面编辑与 4 角校准（F9）"
            >
              ✎ 界面编辑
            </button>
            <button
              type="button"
              class={`ov-top-btn ${simRunning ? 'busy' : ''}`}
              onClick={onRerunSim}
              title="重算当前波次推演"
            >
              {simRunning ? '↻ 推演中' : '↻ 重算'}
            </button>
            {collapseButton}
          </div>

          <div class="ov-top-drawer-body">
            {showInGameBan && (
              <InlineBanChipsWidget
                pool={state?.banPool ?? null}
                shopLevel={state?.term}
                ownedNames={new Set([...(state?.board ?? []), ...(state?.bench ?? [])].map(u => u.n))}
                allowPagerShop3={hasPagerShop3Access(state)}
                assetsBase={assetsBase}
                mode="hover-popover"
                activeBondId={activePopoverBond?.id ?? null}
                onSelectBond={setHoveredBond}
                disableTooltips={true}
              />
            )}
            <RoundStacksWidget state={state} assetsBase={assetsBase} />
            <AssistBalanceWidget state={state} />
          </div>

          <div class="ov-top-hotkey-hint">F10 展开/收起 · F9 编辑 · Esc 关闭</div>
        </div>
      )}
    </div>
  );
}
