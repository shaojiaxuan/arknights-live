import { useEffect, useRef, useState } from 'preact/hooks';
import type { LiveStatus, OverlayPreferences, OverlayRuntimeStatus, RailBridgeApi, SimViewState, ViewState } from '@shared/types';
import { DEFAULT_OVERLAY_PREFERENCES, resolveCompanionStatus } from '@shared/phase-layout';
import { AssistBalanceWidget, RoundStacksWidget } from '@shared/LiveRailWidgets';
import { InlineBanChipsWidget, hasPagerShop3Access } from '@shared/BanPoolWidgets';
import { mountPluginThemeSync } from '@shared/theme-runtime';
import { formatShortcutCompact } from '@engine/collapse-shortcut';

declare global {
  interface Window {
    railApi?: RailBridgeApi;
  }
}

export function RailApp() {
  const api = window.railApi;
  useEffect(() => mountPluginThemeSync(api), [api]);
  const assetsBase = api?.assetsBase || '../../../assets';
  const [state, setState] = useState<ViewState | null>(null);
  const [listening, setListening] = useState(false);
  const [livePhase, setLivePhase] = useState<LiveStatus['phase'] | null>(null);
  const [sim, setSim] = useState<SimViewState | null>(null);
  const [status, setStatus] = useState<OverlayRuntimeStatus | null>(null);
  const [prefs, setPrefs] = useState<OverlayPreferences>(DEFAULT_OVERLAY_PREFERENCES);
  const draggingOpacityRef = useRef(false);
  const pendingOpacityRef = useRef<number | null | undefined>(undefined);
  const lastCommittedOpacityRef = useRef<number | null | undefined>(undefined);

  useEffect(() => {
    if (!api) return;
    let alive = true;
    let gotPrefsPush = false;
    const unsubs = [
      api.onFrame((p) => {
        setState(p.state);
        setListening(Boolean(p.listening));
        setLivePhase(p.live?.phase ?? null);
      }),
      api.onSimState((s) => setSim(s)),
      api.onStatus((st) => setStatus(st)),
      api.onPreferences((p) => {
        gotPrefsPush = true;
        if (!draggingOpacityRef.current) lastCommittedOpacityRef.current = undefined;
        setPrefs((prev) => (draggingOpacityRef.current ? { ...p, panelOpacity: prev.panelOpacity } : p));
      }),
    ];
    void api.getPreferences?.().then((p) => {
      if (alive && !gotPrefsPush && p) setPrefs(p);
    }).catch(() => {});
    void api.ready();
    return () => {
      alive = false;
      unsubs.forEach((u) => u());
    };
  }, [api]);

  const unlocked = Boolean(status?.unlocked);
  const railVisible = Boolean(status?.railVisible);
  const calibrating = Boolean(status?.calibrating);

  useEffect(() => {
    const flushDragEnd = () => {
      if (!draggingOpacityRef.current) return;
      draggingOpacityRef.current = false;
      if (pendingOpacityRef.current !== undefined) {
        const val = pendingOpacityRef.current;
        pendingOpacityRef.current = undefined;
        lastCommittedOpacityRef.current = val;
        void api?.setPreferences?.({ panelOpacity: val });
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
  }, [api]);

  useEffect(() => {
    if (!unlocked || !railVisible) {
      draggingOpacityRef.current = false;
      if (pendingOpacityRef.current !== undefined) {
        const val = pendingOpacityRef.current;
        pendingOpacityRef.current = undefined;
        lastCommittedOpacityRef.current = val;
        void api?.setPreferences?.({ panelOpacity: val });
      }
    }
  }, [api, unlocked, railVisible]);

  const panelOpacity = prefs.panelOpacity ?? null;
  const opacityPct = panelOpacity == null ? 85 : Math.round(Math.max(0, Math.min(1, panelOpacity)) * 100);
  const parseOpacityValue = (rawStr: string): number | null => {
    const raw = Number(rawStr);
    if (!Number.isFinite(raw)) return null;
    return Math.round(Math.max(0, Math.min(100, raw))) / 100;
  };
  const handlePanelOpacityInput = (next: number | null) => {
    pendingOpacityRef.current = next;
    lastCommittedOpacityRef.current = undefined;
    setPrefs((prev) => ({ ...prev, panelOpacity: next }));
    void api?.setPreferences?.({ panelOpacity: next }, { deferSave: true });
  };
  const handlePanelOpacityCommit = (next: number | null, fromChange = false) => {
    const hadPending = pendingOpacityRef.current !== undefined;
    pendingOpacityRef.current = undefined;
    draggingOpacityRef.current = false;
    if (fromChange && !hadPending && lastCommittedOpacityRef.current === next) {
      lastCommittedOpacityRef.current = undefined;
      return;
    }
    lastCommittedOpacityRef.current = fromChange ? next : undefined;
    setPrefs((prev) => ({ ...prev, panelOpacity: next }));
    void api?.setPreferences?.({ panelOpacity: next });
  };

  const simRunning = sim?.status === 'running';
  const isPrematch = state?.phase === 'prematch' && (!state.round || state.round <= 0);
  const showInGameBan = Boolean(!isPrematch && state?.banPool?.bonds?.length);
  const badge = resolveCompanionStatus(state, listening, livePhase);
  const dotCls = badge.dot === 'idle' ? '' : badge.dot;

  return (
    <div class="rail-shell">
      <div class="rail-head">
        <span class="rail-status">
          <span class={`rail-dot ${dotCls}`} />
          <strong>{badge.railLabel}</strong>
        </span>
        <span class="mono rail-round">{badge.railRound}</span>
      </div>

      {/* 窗口化对局仅保留最高频 2 个动作：界面编辑 + 重算 */}
      <div class="rail-actions">
        <button
          class={`rail-btn ${unlocked ? 'active' : ''}`}
          title={unlocked ? '完成编辑并恢复游戏穿透（F9 / Esc）' : '进入界面编辑与 4 角校准（F9）'}
          onClick={() => {
            void api?.toggleUnlock();
          }}
        >
          {unlocked ? '✓ 完成' : '✎ 界面编辑'}
        </button>
        <button
          class={`rail-btn ${simRunning ? 'busy' : ''}`}
          onClick={() => {
            void api?.simRun({ force: true });
          }}
        >
          {simRunning ? '↻ 推演中' : '↻ 重算'}
        </button>
      </div>

      {/* 仅在解锁布局态时，侧栏内联提供极简校准/重置/底色不透明度入口，不再在游戏下方弹出大排按钮 */}
      {unlocked && (
        <div class="rail-edit-panel">
          <div class="rail-edit-row">
            <button
              class={`rail-sub-btn ${calibrating ? 'active' : ''}`}
              onClick={() => {
                void api?.setCalibrating?.(!calibrating);
              }}
            >
              {calibrating ? '完成校准' : '4角校准'}
            </button>
            <button
              class="rail-sub-btn"
              onClick={() => {
                void api?.resetLayout?.();
              }}
            >
              重置布局
            </button>
          </div>
          <div
            class="rail-opacity-row"
            title="拖动实时调节游戏内悬浮窗底色不透明度（0–100%）"
          >
            <div class="rail-opacity-head">
              <span class="rail-opacity-label">底色</span>
              <button
                type="button"
                class="mono rail-opacity-reset"
                disabled={panelOpacity == null}
                onClick={() => handlePanelOpacityCommit(null)}
                title={panelOpacity == null ? '当前为默认不透明度' : '点击恢复默认底色不透明度'}
              >
                {panelOpacity == null ? '默认' : `${opacityPct}% ↺`}
              </button>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              step={5}
              value={opacityPct}
              aria-label="悬浮窗底色不透明度"
              onPointerDown={() => {
                draggingOpacityRef.current = true;
                lastCommittedOpacityRef.current = undefined;
              }}
              onMouseDown={() => {
                draggingOpacityRef.current = true;
                lastCommittedOpacityRef.current = undefined;
              }}
              onInput={(e) => {
                const next = parseOpacityValue((e.currentTarget as HTMLInputElement).value);
                if (next != null) handlePanelOpacityInput(next);
              }}
              onChange={(e) => {
                const next = parseOpacityValue((e.currentTarget as HTMLInputElement).value);
                if (next != null) handlePanelOpacityCommit(next, true);
              }}
            />
          </div>
        </div>
      )}

      <div class="rail-body">
        {/* 战中极简 Ban 位胶囊（点击单条展开剩余干员，不弹大窗，禁用原生悬浮提示） */}
        {showInGameBan && (
          <InlineBanChipsWidget
            pool={state?.banPool ?? null}
            shopLevel={state?.term}
            ownedNames={new Set([...(state?.board ?? []), ...(state?.bench ?? [])].map(u => u.n))}
            allowPagerShop3={hasPagerShop3Access(state)}
            assetsBase={assetsBase}
            mode="inline-expand"
            disableTooltips={true}
          />
        )}

        {/* 本回合新增叠层 */}
        <RoundStacksWidget state={state} assetsBase={assetsBase} disableTooltips={true} />

        {/* 整局协防与血量可视化（左漏 · 右救） */}
        <AssistBalanceWidget state={state} disableTooltips={true} />
      </div>

      <button
        type="button"
        class="rail-btn"
        title="收起悬浮窗和侧栏，保留顶部恢复按钮"
        onClick={() => void api?.setPreferences({ collapsed: true })}
      >
        收起悬浮窗{prefs.collapseShortcut && ` · ${prefs.collapseShortcut}`}
      </button>
      <div
        class="rail-foot"
        title={
          simRunning
            ? '推演计算中…'
            : prefs.expandShortcut
              ? `F9 编辑 · ${prefs.expandShortcut} 展开/收起`
              : 'F9 编辑'
        }
      >
        {simRunning
          ? '推演计算中…'
          : prefs.expandShortcut
            ? `F9 编辑 · ${formatShortcutCompact(prefs.expandShortcut)} 展开/收起`
            : 'F9 编辑'}
      </div>
    </div>
  );
}
