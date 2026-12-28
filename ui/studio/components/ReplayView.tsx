import { formatCapBonds, predictedLayerTotals } from '@shared/predicted-layers';
import { BountyVerdict, CapBoostBadge, CapSplitBadge, LiveLayers, SimDetails } from '@shared/SimInsights';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { PlacementViewState, SimViewState, ViewState } from '@shared/types';
import { enemyIconUrl, handleEnemyIconError } from '@shared/enemy-icon';
import type { CovenantView, RoundMark, Step } from '../../../src/engine/engine';
import type { SimResult } from '../../../src/main/sim-service';
import type { LiveMeta, StudioFramePayload, StudioSource, ProgressPayload, RecentPacket, TerrainBundle } from '../types';
import { BossDamageBarWidget } from '../../overlay/widgets/BossDamageBarWidget';
import { BanPoolPanel, hasPagerShop3Access } from '@shared/BanPoolWidgets';
import { AttributionPanel } from './AttributionPanel';
import { AssistancePanel } from './AssistancePanel';
import { BoardView, type HoveredEnemyTarget } from './BoardView';

interface Props {
  assetsBase: string;
  activeRecordFile: string | null;
  state: ViewState | null;
  steps: Step[];
  progress: ProgressPayload | null;
  t0: number;
  playing: boolean;
  speed: number;
  skipBattle: boolean;
  recent: RecentPacket[];
  marks: RoundMark[];
  listening: boolean;
  viewSource: StudioSource;
  initialTarget: StudioFramePayload['simTarget'];
  liveMeta: LiveMeta | null;
  onSwitchLive: () => void;
  sim: SimViewState | null;
  terrainBundle: TerrainBundle | null;
  routeData: unknown;
  devMode: boolean;
  onOpenReview: () => void;
  previewing: boolean;
  placement?: PlacementViewState | null;
  onSolvePlacement?: () => void;
  onClearPlacement?: () => void;
  onOverlayPreview: () => void;
  onMark: () => void;
  onPlay: () => void;
  onPause: () => void;
  onStep: () => void;
  onRestart: () => void;
  onSpeed: (v: number) => void;
  onSkipBattle: (on: boolean) => void;
  onSeek: (ms: number) => Promise<void> | undefined;
  onSeekAt: (abs: number) => void;
  onSimRun: (req?: { seat?: number; targetRound?: number; force?: boolean }) => void;
  onSimSetView: (req: { seat?: number | null; futureRound?: number | null; run?: boolean }) => void;
}

type RightTab = 'enemy' | 'attr' | 'assist' | 'logs' | 'packets';

const PHASE_LABELS: Record<string, string> = {
  idle: '待机',
  prematch: '赛前',
  prep: '休整期',
  ready: '已就绪',
  battle: '作战中',
  combat: '作战中',
  waiting: '等待队友',
  assist: '协防中',
  result: '结算',
  settle: '结算',
  finish: '结束',
  end: '终局',
};

const ROMAN = ['', 'I', 'II', 'III', 'IV', 'V', 'VI'];
const roman = (n: number | null | undefined): string =>
  n != null && n > 0 && n < ROMAN.length ? ROMAN[n] : n != null ? String(n) : '—';

function fmtTime(ms: number): string {
  const sec = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

function fmtNum(v: number): string {
  const r = Math.round(v * 10) / 10;
  return Number.isInteger(r) ? String(r) : r.toFixed(1);
}

function fmtDmg(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return '—';
  if (v >= 1e6) return `${Math.round(v / 1e4)}W`;
  if (v >= 1e4) return `${(v / 1e4).toFixed(1)}W`;
  return String(Math.round(v));
}

function sortBonds(list: CovenantView[]): CovenantView[] {
  return [...list].sort((a, b) => {
    if (a.active !== b.active) return a.active ? -1 : 1;
    if (a.tier !== b.tier) return b.tier - a.tier;
    const sa = a.stack && a.stackCount != null ? a.stackCount : -1;
    const sb = b.stack && b.stackCount != null ? b.stackCount : -1;
    if (sa !== sb) return sb - sa;
    if (a.count !== b.count) return b.count - a.count;
    return a.name.localeCompare(b.name, 'zh');
  });
}

function CovenantGlyph({ id, name, assetsBase }: { id: string; name: string; assetsBase: string }) {
  const [status, setStatus] = useState<'loading' | 'ok' | 'err'>('loading');
  const iconUrl = `${assetsBase}/covenant-icons/${encodeURIComponent(id)}.png`;
  return (
    <>
      {status !== 'err' && (
        <img
          src={iconUrl}
          alt=""
          style={{ display: 'none' }}
          onLoad={() => setStatus('ok')}
          onError={() => setStatus('err')}
        />
      )}
      {status === 'ok' ? (
        <span class="st-bond-glyph-mask" style={{ '--icon': `url('${iconUrl}')` } as any} />
      ) : (
        <span style={{ fontSize: '10px', fontWeight: 800, lineHeight: 1 }}>{Array.from(name).slice(0, 2).join('')}</span>
      )}
    </>
  );
}

export function ReplayView(props: Props) {
  const {
    assetsBase,
    activeRecordFile,
    state,
    steps,
    progress,
    t0,
    playing,
    speed,
    skipBattle,
    recent,
    marks,
    listening,
    viewSource,
    liveMeta,
    initialTarget,
    onSwitchLive,
    sim,
    terrainBundle,
    routeData,
    devMode,
    placement,
    onSolvePlacement,
    onClearPlacement,
    onOpenReview,
    previewing,
    onOverlayPreview,
    onMark,
    onPlay,
    onPause,
    onStep,
    onRestart,
    onSpeed,
    onSkipBattle,
    onSeek,
    onSeekAt,
    onSimRun,
    onSimSetView,
  } = props;

  const isLiveView = listening && viewSource === 'live';
  const replayDisabled = isLiveView || !activeRecordFile;
  const liveBadge = liveMeta?.captureWarning ? 'st-pill is-warn' : 'st-pill is-live';
  const liveLabel = liveMeta?.captureWarning ? '监听异常' : liveMeta?.phase === 'playing'
    ? liveMeta.round ? '对局 R' + liveMeta.round : '对局中'
    : liveMeta?.phase === 'finishing' ? '保存中' : '等待开局';
  const [tab, setTab] = useState<RightTab>('enemy');
  const [selectedCovId, setSelectedCovId] = useState<string | null>(null);
  const [hoveredEnemy, setHoveredEnemy] = useState<HoveredEnemyTarget | null>(null);
  const [hoveredBossSegId, setHoveredBossSegId] = useState<string | null>(null);
  const [selectedSeat, setSelectedSeat] = useState<number | null>(initialTarget.seat);
  const [teamOverview, setTeamOverview] = useState(false);
  const [previewWaveRound, setPreviewWaveRound] = useState<number | null>(initialTarget.futureRound);
  const [cachedSimResult, setCachedSimResult] = useState<SimResult | null>(null);
  const [hoverBar, setHoverBar] = useState<{ pct: number; timeMs: number; label: string } | null>(null);
  const [banViewOpen, setBanViewOpen] = useState(false);
  const [banOptIdx, setBanOptIdx] = useState(0);
  const draggingRef = useRef(false);
  const seekBusy = useRef(false);
  const pendingSeek = useRef<number | null>(null);

  // 跳转需要从头重建引擎，拖动期间最多保留一个尚未处理的位置，避免堵塞实时收包。
  const seekDuringDrag = async (ms: number) => {
    if (seekBusy.current) {
      pendingSeek.current = ms;
      return;
    }
    seekBusy.current = true;
    try {
      await onSeek(ms);
    } finally {
      seekBusy.current = false;
      if (draggingRef.current && pendingSeek.current != null) {
        const next = pendingSeek.current;
        pendingSeek.current = null;
        void seekDuringDrag(next);
      }
    }
  };

  // 重算期间仅复用同座位、同波次的结果。
  useEffect(() => {
    if (sim?.result) {
      setCachedSimResult(sim.result);
    } else if (
      !sim ||
      sim.status === 'idle' ||
      sim.status === 'disabled' ||
      sim.status === 'unavailable' ||
      sim.status === 'unsupported'
    ) {
      setCachedSimResult(null);
    }
  }, [sim]);

  const banPool = state?.banPool && state.banPool.bonds.length > 0 ? state.banPool : null;
  const isPrematchPhase = state?.phase === 'prematch' && Boolean(banPool);
  const showBanStage = Boolean(banPool && (isPrematchPhase || banViewOpen));
  const firstBattleMark = useMemo(() => marks.find((m) => m.kind !== 'prematch') ?? null, [marks]);

  useEffect(() => {
    setBanOptIdx(0);
  }, [banPool?.options?.length]);

  const effectiveTab: RightTab = !devMode && tab === 'packets' ? 'enemy' : tab;
  const sameTarget = sim && cachedSimResult && sim.seat === cachedSimResult.seat
    && sim.round === cachedSimResult.round && sim.isFutureWave === cachedSimResult.isFutureWave;
  const displaySimResult = sim?.result ?? (sim?.status === 'running' && sameTarget ? cachedSimResult : null);
  const liveLayers = state?.phase === 'battle' && state.round >= 1 && state.round <= 13
    && (selectedSeat == null || selectedSeat === state.mySeat)
    && (previewWaveRound == null || previewWaveRound === state.round);
  // 本回合真实战绩；掉血要到协防结束才落定，这里不取
  const actualBattle = (selectedSeat == null || selectedSeat === state?.mySeat)
    && (previewWaveRound == null || previewWaveRound === state?.round)
    ? (displaySimResult?.isSelf && displaySimResult.round === state?.round ? displaySimResult.actualBattle : null) ?? state?.battle ?? null
    : null;
  const simUpdating = sim?.status === 'running' && !sim.result && Boolean(displaySimResult);
  const viewingRound = previewWaveRound ?? state?.round ?? 0;
  const showBossDamageCard = Boolean(state && state.round >= 14 && viewingRound >= 14);

  const activePlayer = useMemo(() => {
    if (!state || selectedSeat == null || selectedSeat === state.mySeat) return null;
    return state.players?.find((p) => p.seat === selectedSeat) ?? null;
  }, [state, selectedSeat]);

  const simMateSeat = sim && !sim.isSelf && sim.seat != null ? sim.seat : activePlayer?.seat;
  const benchUnits = activePlayer ? activePlayer.bench : state?.bench ?? [];
  const benchEquips = activePlayer ? activePlayer.beq : state?.beq ?? [];
  const covenants = useMemo(
    () => sortBonds(activePlayer ? activePlayer.covenants : state?.covenants ?? []),
    [activePlayer, state?.covenants],
  );
  const shopCells = state?.shop ?? [];
  const shopSlots = state?.shopSlots || 4;

  // 干员 uid / 名字 -> 头像反查表（供推演不稳定叠层芯片显示干员头像）
  const avatarLookup = useMemo(() => {
    const byUid = new Map<number, string>();
    const byName = new Map<string, string>();
    const addList = (arr?: Array<{ id: number; n: string; av?: string }>) => {
      for (const u of arr ?? []) {
        if (u.av) {
          byUid.set(u.id, u.av);
          byName.set(u.n, u.av);
        }
      }
    };
    addList(state?.board);
    addList(state?.bench);
    for (const p of state?.players ?? []) {
      addList(p.board);
      addList(p.bench);
      addList(p.lineup);
    }
    for (const u of displaySimResult?.unitStats ?? []) {
      if (u.charId) {
        byUid.set(u.uid, u.charId);
        byName.set(u.name, u.charId);
      }
    }
    return { byUid, byName };
  }, [state, displaySimResult?.unitStats]);

  // 备战席装备 10 列布局（左 5 列：溢出槽 5..9 靠右紧贴槽 4；右 5 列：正常槽 4..0 右对齐）
  const beqGrid = useMemo(() => {
    const eqMap = new Map(benchEquips.map((b) => [b.slot, b]));
    const overAll = benchEquips.filter((b) => b.slot >= 5).sort((a, b) => a.slot - b.slot);
    const overEq = [...overAll].reverse().slice(0, 5);
    const lead = 5 - overEq.length;
    const leftSlots = Array.from({ length: 5 }, (_, col) => (col >= lead ? overEq[col - lead] : null));
    const rightSlots = [4, 3, 2, 1, 0].map((slot) => ({ slot, item: eqMap.get(slot) ?? null }));
    return { overCount: overAll.length, leftSlots, rightSlots };
  }, [benchEquips]);

  // 备战席干员 10 列布局（槽 9..0 从左到右，槽 0 最靠右与游戏一致）
  const benchGrid = useMemo(() => {
    const bySlot = new Map(benchUnits.map((u) => [u.slot, u]));
    return [9, 8, 7, 6, 5, 4, 3, 2, 1, 0].map((slot) => ({ slot, unit: bySlot.get(slot) ?? null }));
  }, [benchUnits]);

  // 商店 1 行完整展开（左升级卡 + n 张货架[大索引到小索引] + 右资金卡，整行右对齐无滑动条）
  const shopRow = useMemo(() => {
    const byIdx = new Map(shopCells.map((c) => [c.i, c]));
    const opts = state?.options && state.options.length ? state.options : null;
    const optStart = opts ? shopSlots - opts.length : shopSlots;
    return Array.from({ length: shopSlots }, (_, idx) => {
      const i = shopSlots - 1 - idx;
      const cell = byIdx.get(i) ?? null;
      const isOpt = idx >= optStart;
      const isPick = isOpt && state?.picked === idx - optStart;
      return { idx, cell, isOpt, isPick };
    });
  }, [shopCells, shopSlots, state?.options, state?.picked]);

  const wavePlan = state?.wavePlan ?? [];
  const activeWave = useMemo(() => {
    if (previewWaveRound != null) {
      return wavePlan.find((w) => w.round === previewWaveRound) ?? state?.wave ?? null;
    }
    return state?.wave ?? wavePlan.find((w) => w.round === state?.round) ?? null;
  }, [previewWaveRound, wavePlan, state]);

  const mergedPredTotals = useMemo(() => {
    const showSelf = !activePlayer && (!displaySimResult || displaySimResult.isSelf);
    return predictedLayerTotals(showSelf ? state?.predictedLayers ?? null : null, displaySimResult?.layerGains);
  }, [activePlayer, state?.predictedLayers, displaySimResult?.isSelf, displaySimResult?.layerGains]);

  // 当前回合悬赏与额外出怪去重（避免同一悬赏怪同时以「悬赏」和「额外」出现两次）
  const activeBounty =
    previewWaveRound == null && state?.bounty && state.bounty.until >= state.round ? state.bounty : null;
  const dedupedExtras = useMemo(() => {
    if (previewWaveRound != null) return [];
    const list = state?.extraEnemies ?? [];
    if (!activeBounty) return list;
    return list.filter((ex) => ex.id !== activeBounty.enemyId);
  }, [previewWaveRound, state?.extraEnemies, activeBounty]);

  const resetWavePreviewToCurrent = () => {
    if (previewWaveRound != null) {
      setPreviewWaveRound(null);
      onSimSetView({ seat: selectedSeat, futureRound: null, run: false });
    }
  };

  const handleSeatChange = (seat: number | null) => {
    setSelectedSeat(seat);
    onSimSetView({ seat, futureRound: previewWaveRound, run: true });
  };

  const handleWavePreview = (round: number | null) => {
    setPreviewWaveRound(round);
    if (round != null && round >= 14) return;
    onSimSetView({
      seat: selectedSeat,
      futureRound: round != null && state && round > state.round ? round : null,
      run: true,
    });
  };

  // 时间轴分段计算：marks[i].t 为绝对 epoch ms，必须减去 t0 再除以 duration！
  const duration = progress?.duration ?? 0;
  const curT = progress?.t ?? 0;
  const curAbs = t0 + curT;
  const pct = duration > 0 ? Math.max(0, Math.min(100, (curT / duration) * 100)) : 0;

  const segments = useMemo(() => {
    if (!marks.length || !t0 || duration <= 0) return [];
    return marks.map((m, i) => {
      const startPct = Math.max(0, Math.min(100, ((m.t - t0) / duration) * 100));
      const endPct =
        i + 1 < marks.length
          ? Math.max(startPct, Math.min(100, ((marks[i + 1].t - t0) / duration) * 100))
          : 100;
      return {
        mark: m,
        left: startPct,
        width: Math.max(0, endPct - startPct),
        relMs: Math.max(0, m.t - t0),
      };
    });
  }, [marks, t0, duration]);

  const activeMarkId = useMemo(() => {
    if (!marks.length) return null;
    if (state?.phase === 'prematch') {
      const pm = marks.find((m) => m.kind === 'prematch');
      if (pm) return pm.id;
    }
    let matched: RoundMark | null = null;
    for (const m of marks) {
      const tol = m.kind === 'battle' ? 0 : 400;
      if (m.t <= curAbs + tol) {
        if (m.kind === 'battle' && state?.round === m.round && state?.phase === 'prep') break;
        matched = m;
      } else {
        break;
      }
    }
    return matched?.id ?? marks[0]?.id ?? null;
  }, [marks, curAbs, state?.phase, state?.round]);

  const stageLabelAtRel = (relMs: number): string => {
    if (!marks.length || !t0) return '';
    const abs = t0 + relMs;
    let found = marks[0];
    for (const m of marks) {
      if (m.t <= abs + 100) found = m;
      else break;
    }
    return found?.label ?? '';
  };

  const computeRatioFromEvent = (e: PointerEvent | MouseEvent): number => {
    const el = e.currentTarget as HTMLElement;
    const rect = el.getBoundingClientRect();
    return Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
  };

  const handleBarPointerDown = (e: PointerEvent) => {
    if (replayDisabled || duration <= 0) return;
    resetWavePreviewToCurrent();
    setBanViewOpen(false);
    draggingRef.current = true;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    const ratio = computeRatioFromEvent(e);
    const relMs = Math.round(ratio * duration);
    void seekDuringDrag(relMs);
    setHoverBar({ pct: ratio * 100, timeMs: relMs, label: stageLabelAtRel(relMs) });
  };

  const handleBarPointerMove = (e: PointerEvent) => {
    if (duration <= 0) return;
    const ratio = computeRatioFromEvent(e);
    const relMs = Math.round(ratio * duration);
    setHoverBar({ pct: ratio * 100, timeMs: relMs, label: stageLabelAtRel(relMs) });
    if (draggingRef.current && !replayDisabled) {
      void seekDuringDrag(relMs);
    }
  };

  const handleBarPointerUp = (e: PointerEvent) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    // 松手时马上排入最后一次跳转，后续切源或选记录不会被延迟请求覆盖。
    if (pendingSeek.current != null) {
      void onSeek(pendingSeek.current);
      pendingSeek.current = null;
    }
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  };

  const assistCount = useMemo(() => {
    const set = new Set<number>();
    for (const a of state?.assistances ?? []) set.add(a.round);
    if (state?.assistance) set.add(state.assistance.round);
    return set.size;
  }, [state?.assistances, state?.assistance]);

  const maxOpDmg = useMemo(() => {
    const list = displaySimResult?.unitStats ?? [];
    return Math.max(1, ...list.map((u) => u.avgDmg || 0));
  }, [displaySimResult?.unitStats]);

  return (
    <div class="st-replay">
      {/* 顶部栏 */}
      <header class="st-r-top">
        <div class="st-r-top-left">
          <div class="st-hud-pills">
            <span class="st-hud-chip">
              <label>回合</label>
              <b>{state?.phase === 'prematch' ? '赛前' : state?.round ? `R${state.round}` : '—'}</b>
            </span>
            <span class="st-hud-chip">
              <label>阶段</label>
              <b>{PHASE_LABELS[state?.phase ?? 'idle'] ?? state?.phase ?? '—'}</b>
            </span>
            <span class="st-hud-chip">
              <label>资金</label>
              <b style={{ color: 'var(--accent)' }}>{state?.gold ?? '—'}</b>
            </span>
            <span class="st-hud-chip">
              <label>规程</label>
              <b>{state?.term ?? '—'}</b>
            </span>
            <span class="st-hud-chip">
              <label>生命</label>
              <b style={{ color: 'var(--win)' }}>
                {state?.hp ?? '—'}
                {state?.maxHp ? `/${state.maxHp}` : ''}
              </b>
            </span>
            {state?.command && (() => {
              const selfBand = state.players?.find((p) => p.seat === state.mySeat)?.bandName;
              const cmdLabel =
                selfBand && state.command.band && selfBand !== state.command.band
                  ? `${selfBand} → ${state.command.band}·${state.command.name}`
                  : `${state.command.band ? `${state.command.band}·` : ''}${state.command.name}`;
              return (
                <span class="st-hud-chip" title={state.command.desc}>
                  <label>策略</label>
                  <b style={{ color: 'var(--cover)' }}>{cmdLabel}</b>
                </span>
              );
            })()}
            {banPool && (
              <button
                type="button"
                class={`st-hud-ban-btn ${showBanStage ? 'active' : ''}`}
                onClick={() => {
                  if (!isPrematchPhase) setBanViewOpen((v) => !v);
                }}
                title={
                  isPrematchPhase
                    ? '当前处于赛前 Ban 位阶段'
                    : banViewOpen
                      ? '点击返回棋盘视图'
                      : '查看本局被 Ban 盟约及剩余可用干员'
                }
              >
                ⊘ 本局 Ban 位 ({banPool.bonds.length})
              </button>
            )}
          </div>
        </div>

        <div class="st-r-top-right">
          {isLiveView ? (
            <span class={liveBadge} title={liveMeta?.captureWarning}>● 实时监听 · {liveLabel} · {liveMeta?.frames ?? 0} 帧</span>
          ) : listening && (
            <button class={liveBadge + ' st-switch-live'} onClick={onSwitchLive}
              title={liveMeta?.captureWarning || '实时已收 ' + (liveMeta?.frames ?? 0) + ' 帧，切回时将暂停回放'}>
              ● 监听中（{liveLabel}）· 切回实时
            </button>
          )}
          {devMode && (
            <button class={'st-btn sm' + (previewing ? ' danger' : '')} onClick={onOverlayPreview} title="1920×1080 预览游戏悬浮窗">
              {previewing ? '退出预览' : '预览 1080p'}
            </button>
          )}
          <button class="st-btn sm" onClick={onMark} title={listening && !isLiveView ? '为当前回放打点（F8 仍为实时对局打点）' : '打点保存（F8）'}>
            ⚑ 打点
          </button>
          {devMode && (
            <button class="st-btn cyan sm" onClick={onOpenReview}>
              攻略中心
            </button>
          )}
        </div>
      </header>

      {/* 主体两栏：左（盟约 + 棋盘 + 备战席/装备/商店），右（分析页签） */}
      <div class="st-r-main">
        {/* 左栏 */}
        <div class="st-r-left">
          {showBanStage && banPool ? (
            <div class="st-prematch-stage">
              <div class="st-prematch-head">
                <div class="st-prematch-head-l">
                  <span class="st-ban-badge">
                    {isPrematchPhase ? '赛前 · 本局 BAN 位' : '本局 BAN 位 · 剩余可用干员'}
                  </span>
                  <span class="st-ban-src">
                    {banPool.source === 'prematch' ? '赛前房间同步' : '开局牌库同步'}
                    {banPool.options && banPool.options.length > 1 ? ' · 单人双组预览' : ''}
                  </span>
                </div>
                <div class="st-prematch-head-r">
                  {!isPrematchPhase ? (
                    <button type="button" class="st-btn sm" onClick={() => setBanViewOpen(false)}>
                      ← 返回棋盘
                    </button>
                  ) : (
                    firstBattleMark &&
                    !replayDisabled && (
                      <button
                        type="button"
                        class="st-btn sm cyan"
                        onClick={() => {
                          resetWavePreviewToCurrent();
                          onSeekAt(firstBattleMark.t);
                        }}
                      >
                        进入 {firstBattleMark.label} 棋盘 →
                      </button>
                    )
                  )}
                </div>
              </div>
              <div class="st-prematch-body">
                <BanPoolPanel
                  pool={banPool}
                  assetsBase={assetsBase}
                  layout="studio"
                  selectedOptionIdx={banOptIdx}
                  onSelectOption={setBanOptIdx}
                  allowPagerShop3={hasPagerShop3Access(state)}
                />
              </div>
            </div>
          ) : (
            <>
          {/* 盟约竖排在棋盘左侧（与游戏内位置一致），把高度让给棋盘；首领全图很宽，改为横排在上方 */}
          <div class="st-stage">
            <div class="st-bond-bar">
              {covenants.length === 0 ? (
                <span style={{ fontSize: '11.5px', color: 'var(--muted)' }}>暂无盟约同步</span>
              ) : (
                covenants.map((c) => {
                  const nextTier = c.tiers.find((t) => c.count < t);
                  const cls =
                    'st-bond' +
                    (c.active ? ' on' : '') +
                    (c.active && c.tier >= 2 ? ' max' : '') +
                    (selectedCovId === c.id ? ' selected' : '');
                  return (
                    <button
                      key={c.id}
                      type="button"
                      class={cls}
                      onClick={() => {
                        const next = selectedCovId === c.id ? null : c.id;
                        setSelectedCovId(next);
                        if (next) setTab('attr');
                      }}
                      title={`${c.name} · 人数 ${c.count}${c.tiers.length ? `（门槛 ${c.tiers.join('/')}）` : ''}${c.stack && c.stackCount != null ? ` · 层数 ${c.stackCount}` : ''}\n成员：${c.members.join('、') || '—'}\n点击筛选盟约归因`}
                    >
                      <span class="st-bond-disc">
                        <span class="st-bond-glyph">
                          <CovenantGlyph id={c.id} name={c.name} assetsBase={assetsBase} />
                        </span>
                        <span class="st-bond-tier">{c.active ? roman(c.tier) : '—'}</span>
                      </span>
                      <span class="st-bond-name">{c.name}</span>
                      <span class="st-bond-cnt">{nextTier ? `${c.count}/${nextTier}` : c.count}{c.active ? ' 人' : ''}</span>
                      {c.stack && (
                        <span class={`st-bond-stack ${c.stackCount == null ? 'pending' : ''}`}>
                          {c.stackCount == null ? '待同步' : c.stackCount}
                        </span>
                      )}
                    </button>
                  );
                })
              )}
            </div>

            <BoardView
              assetsBase={assetsBase}
              state={state}
              terrainBundle={terrainBundle}
              routeData={routeData}
              hoveredEnemy={hoveredEnemy}
              selectedSeat={selectedSeat}
              onSelectSeat={handleSeatChange}
              teamOverview={teamOverview}
              onToggleTeamOverview={() => setTeamOverview((v) => !v)}
              placement={placement}
              onSolvePlacement={onSolvePlacement}
              onClearPlacement={onClearPlacement}
            />
          </div>

          {/* 下方两行：干员备战席 + 装备、商店 */}
          <div class="st-tray-box">
            <div class="st-tray-line">
              <div class="st-tray-group bench" title={`备战席干员 ${benchUnits.length}`}>
                <span class="st-tray-lbl">备战</span>
                <div class="st-bench-row">
                  {benchGrid.map(({ slot, unit }) => (
                    <div
                      key={`b-${slot}`}
                      class={`st-slot bench ${unit ? 'filled' : ''} ${unit?.star ? 'gold' : ''}`}
                      title={
                        unit
                          ? `${unit.n}${unit.star ? '★' : ''}${unit.standInFor ? `（替补·${unit.standInFor}）` : ''}${unit.eq.length ? ` · 装备：${unit.eq.join('、')}` : ''} · 备战槽 ${slot}`
                          : `空备战槽 ${slot}`
                      }
                    >
                      {unit && (
                        <>
                          <div class="st-bench-face">
                            {unit.av && (
                              <img
                                class="st-av"
                                src={`${assetsBase}/operator-avatars/${unit.av}.png`}
                                alt={unit.n}
                                draggable={false}
                                onError={(ev) => {
                                  (ev.currentTarget as HTMLImageElement).style.display = 'none';
                                }}
                              />
                            )}
                            {unit.star && <span class="st-unit-elite">★</span>}
                            {unit.eqn?.length > 0 && (
                              <div class="st-unit-eqs">
                                {unit.eqn.slice(0, 2).map((eqName, i) => (
                                  <img
                                    key={`${eqName}-${i}`}
                                    class="st-unit-eq"
                                    style={{ width: '11px', height: '11px' }}
                                    src={`${assetsBase}/equipment-icons/${encodeURIComponent(eqName)}.png`}
                                    alt={eqName}
                                    draggable={false}
                                  />
                                ))}
                              </div>
                            )}
                          </div>
                          <span class="st-bench-nm">{unit.n}</span>
                        </>
                      )}
                      <span class="st-slot-ix">{slot}</span>
                    </div>
                  ))}
                </div>
              </div>
              <div class="st-tray-group equip" title={`装备 ${benchEquips.length}${beqGrid.overCount > 0 ? ` · ${beqGrid.overCount} 件溢出，休整结束清空` : ''}`}>
                <span class="st-tray-lbl">装备</span>
                {/* 正常槽 4..0；有溢出时上面多一行溢出槽 */}
                <div class="st-beq-row">
                  {beqGrid.overCount > 0 &&
                    beqGrid.leftSlots.map((item, idx) =>
                      item ? (
                        <div
                          key={`over-${item.slot}-${idx}`}
                          class={`st-slot beq over ${item.gold ? 'gold' : ''}`}
                          title={`溢出装备：${item.full || item.n}${item.gold ? '（精锐）' : ''} · 槽 ${item.slot}`}
                        >
                          <img
                            class="st-beq-icon"
                            src={`${assetsBase}/equipment-icons/${encodeURIComponent(item.full || item.n)}.png`}
                            alt={item.n}
                            draggable={false}
                          />
                          <span class="st-slot-ix">{item.slot}</span>
                        </div>
                      ) : (
                        <div key={`ghost-${idx}`} class="st-slot beq ghost" />
                      ),
                    )}
                  {beqGrid.rightSlots.map(({ slot, item }) => (
                    <div
                      key={`eq-${slot}`}
                      class={`st-slot beq ${item ? 'filled' : ''} ${item?.gold ? 'gold' : ''}`}
                      title={item ? `${item.full || item.n}${item.gold ? '（精锐）' : ''} · 装备槽 ${slot}` : `空装备槽 ${slot}`}
                    >
                      {item && (
                        <img
                          class="st-beq-icon"
                          src={`${assetsBase}/equipment-icons/${encodeURIComponent(item.full || item.n)}.png`}
                          alt={item.n}
                          draggable={false}
                        />
                      )}
                      <span class="st-slot-ix">{slot}</span>
                    </div>
                  ))}
                </div>
              </div>
            </div>

            {/* 第 2 行：商店（升级卡 + 货架全部展开 + 资金卡） */}
            <div class="st-shop-row">
              <div
                class="st-shop-card up"
                title={`终端 ${roman(state?.term)} 级 · 升级需要 ${state?.price ?? '—'} 金`}
              >
                <span class="st-shop-pr">{state?.price ?? '—'}</span>
                <span class="st-shop-rm">{roman(state?.term)}</span>
                <span class="st-shop-cap">升级</span>
              </div>

              {shopRow.map(({ idx, cell, isOpt, isPick }) => {
                const cls =
                  'st-shop-card' +
                  (!cell ? ' empty' : '') +
                  (cell?.p === 0 || isOpt ? ' free' : '') +
                  (isPick ? ' pick' : '') +
                  (cell?.lock ? ' lock' : '');
                return (
                  <div
                    key={`shop-${idx}`}
                    class={cls}
                    title={cell ? `${cell.n}${cell.standInFor ? `（替补·${cell.standInFor}）` : ''} · ${cell.p} 资金${cell.lock ? '（已冻结）' : ''}` : '空货位'}
                  >
                    {cell && (
                      <>
                        <span class="st-shop-pr">{cell.p}</span>
                        {cell.kind === 'char' ? (
                          cell.av ? (
                            <img
                              class="st-shop-face"
                              src={`${assetsBase}/operator-avatars/${cell.av}.png`}
                              alt={cell.n}
                              draggable={false}
                              onError={(ev) => {
                                (ev.currentTarget as HTMLImageElement).style.display = 'none';
                              }}
                            />
                          ) : (
                            <span class="st-shop-face" style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: '10px', color: 'var(--text-2)' }}>
                              {cell.n.slice(0, 3)}
                            </span>
                          )
                        ) : (
                          <img
                            class="st-shop-face item"
                            src={`${assetsBase}/equipment-icons/${encodeURIComponent(cell.n)}.png`}
                            alt={cell.n}
                            draggable={false}
                          />
                        )}
                        <span class="st-shop-nm">{cell.n}</span>
                      </>
                    )}
                  </div>
                );
              })}

              <div class="st-shop-card wallet" title="当前资金">
                <span class="st-shop-cap">资金</span>
                <span class="st-shop-gold">{state?.gold ?? '—'}</span>
              </div>
            </div>
          </div>
            </>
          )}
        </div>

        {/* 右栏：4 个平级分析页签（敌情与推演 | 盟约归因 | 协防 | 日志） */}
        <aside class="st-r-right">
          <div class="st-tabs">
            <button
              class={`st-tab ${effectiveTab === 'enemy' ? 'active' : ''}`}
              onClick={() => setTab('enemy')}
            >
              敌情与推演
            </button>
            <button
              class={`st-tab ${effectiveTab === 'attr' ? 'active' : ''}`}
              onClick={() => setTab('attr')}
            >
              盟约归因
            </button>
            <button
              class={`st-tab ${effectiveTab === 'assist' ? 'active' : ''} ${state?.assistance ? 'is-live-assist' : ''}`}
              onClick={() => setTab('assist')}
            >
              协防{assistCount > 0 ? `(${assistCount})` : ''}
            </button>
            <button
              class={`st-tab ${effectiveTab === 'logs' ? 'active' : ''}`}
              onClick={() => setTab('logs')}
            >
              日志
            </button>
            {devMode && (
              <button
                class={`st-tab ${effectiveTab === 'packets' ? 'active' : ''}`}
                onClick={() => setTab('packets')}
              >
                收包
              </button>
            )}
          </div>

          <div class="st-pane">
            {/* Tab 1: 敌情与推演（Boss 回合顶栏由 Boss 战伤害面板取代战前推演） */}
            {effectiveTab === 'enemy' && (
              <>
                {showBossDamageCard && state ? (
                  <div class="st-boss-slot">
                    <BossDamageBarWidget
                      state={state}
                      assetsBase={assetsBase}
                      unlocked={true}
                      defaultRound={viewingRound === 14 || viewingRound === 15 ? viewingRound : null}
                      hoveredSegId={hoveredBossSegId}
                      onHoverSegId={setHoveredBossSegId}
                    />
                  </div>
                ) : (
                  /* 战前推演卡片（紧凑 2 列 DPS 网格 + 同视角重算时保留旧值防抖动） */
                  <div class={`st-card st-sim-card ${simUpdating ? 'is-updating' : ''}`}>
                    <div class="st-card-head">
                      <span class="st-card-title">
                        战前推演
                        {(sim?.round ?? displaySimResult?.round) ? ` · R${sim?.round ?? displaySimResult?.round}` : ''}
                        {simMateSeat != null ? ` · ${simMateSeat}P` : ''}
                        {(sim?.isFutureWave ?? displaySimResult?.isFutureWave) ? ' (预览)' : ''}
                      </span>
                      <div class="st-row-wrap" style={{ gap: '4px' }}>
                        {displaySimResult?.bountySummary && <BountyVerdict summary={displaySimResult.bountySummary} />}
                        {displaySimResult && (
                          <span
                            class={`st-pill ${displaySimResult.leakProb === 0 ? 'is-live' : displaySimResult.leakProb <= 0.3 ? 'is-warn' : 'is-err'}`}
                          >
                            {displaySimResult.leakProb === 0
                              ? '预计 0 漏'
                              : `预计漏 ${displaySimResult.meanLeaks} (${Math.round(displaySimResult.leakProb * 100)}%)`}
                          </span>
                        )}
                        <button
                          class="st-btn sm"
                          onClick={() =>
                            onSimRun({
                              seat: selectedSeat ?? undefined,
                              targetRound: previewWaveRound ?? undefined,
                              force: true,
                            })
                          }
                          disabled={sim?.status === 'running'}
                        >
                          {sim?.status === 'running' ? '计算中…' : '↻ 重算'}
                        </button>
                      </div>
                    </div>

                    {displaySimResult ? (
                      <div class="st-sim-sec">
                        <div class="st-sim-sec-hd">
                          <b>推演</b>
                          <span>模拟 {displaySimResult.seeds} 遍取平均</span>
                        </div>
                        <SimDetails result={displaySimResult} />
                        {sim?.status === 'error' && sim.error && (
                          <div class="st-sim-empty" style={{ color: 'var(--loss)', padding: '4px 0' }} title={sim.error}>
                            追加采样失败（仍显示上次结果）：{sim.error}
                          </div>
                        )}
                        <div class="st-sim-meta">
                          <span>
                            击杀 {displaySimResult.meanKills}/{displaySimResult.scheduledCount} · 均耗{' '}
                            {displaySimResult.meanTime.toFixed(1)}s
                          </span>
                        </div>

                        {displaySimResult.topLeaked.length > 0 && (
                          <div class="st-row-wrap" style={{ gap: '4px' }}>
                            {displaySimResult.topLeaked.slice(0, 3).map((e) => (
                              <span key={e.id} class="st-leak-chip">
                                <img
                                  src={enemyIconUrl(assetsBase, e.id)}
                                  alt={e.name}
                                  onError={(ev) => handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, e.id)}
                                />
                                <span>
                                  {e.name} ×{e.avgCount} ({Math.round(e.leakRate * 100)}%)
                                </span>
                              </span>
                            ))}
                          </div>
                        )}

                        {mergedPredTotals.length > 0 && (
                          <div class="st-row-wrap" style={{ gap: '4px' }}>
                            <span class="st-sim-lbl">预计叠层</span>
                            {mergedPredTotals.map((g) => (
                              <span key={g.name} class="st-ul-chip uncapped" title={g.parts.join(' / ')}>
                                {g.name} {g.random ? '均+' : '+'}{fmtNum(g.total)}
                              </span>
                            ))}
                          </div>
                        )}

                        {!liveLayers && (displaySimResult.unitLayerStats?.length ?? 0) > 0 && (
                          <div class="st-row-wrap" style={{ gap: '4px' }}>
                            {displaySimResult.unitLayerStats!.map((u) => {
                              const hasCap = u.cap != null && u.cap > 0;
                              const tone = u.warnText
                                ? 'warn'
                                : !hasCap
                                  ? 'uncapped'
                                  : u.avgLayers <= 0.05
                                    ? 'zero'
                                    : u.avgLayers >= u.cap! * 0.95
                                      ? 'full'
                                      : 'partial';
                              const av = avatarLookup.byUid.get(u.uid) ?? avatarLookup.byName.get(u.name);
                              const split = !u.warnText && hasCap ? formatCapBonds(u.capBonds) : null;
                              return (
                                <span
                                  key={u.uid}
                                  class={`st-ul-chip ${tone}`}
                                  title={u.warnText
                                    ? `${u.name}${u.elite ? '★' : ''} · ${u.trigger || u.warnText}`
                                    : `${u.name}${u.elite ? '★' : ''}（${u.trigger}）· ${u.bonds.map((b) => `${b.name}+${fmtNum(b.avgLayers)}`).join('、') || '未触发'}${hasCap ? ` / 上限 ${u.cap}` : ''}${split ? `\n${split.detail}` : ''}${u.capDetail ? `\n上限拆解：${u.capDetail}` : ''}`}
                                >
                                  {!u.warnText && av && <img src={`${assetsBase}/operator-avatars/${av}.png`} alt={u.name} />}
                                  <span>
                                    {u.name}
                                    {u.elite ? '★' : ''}{' '}
                                    {u.warnText || (hasCap ? `${fmtNum(u.avgLayers)}/${u.cap}` : `+${fmtNum(u.avgLayers)}`)}
                                  </span>
                                  {!u.warnText && hasCap && <CapSplitBadge capBonds={u.capBonds} />}
                                  {!u.warnText && hasCap && <CapBoostBadge boosts={u.capBoosts} assetsBase={assetsBase} />}
                                </span>
                              );
                            })}
                          </div>
                        )}

                        {displaySimResult.unitStats.length > 0 && (
                          <>
                            <span class="st-sim-lbl">预计输出</span>
                            <div class="st-sim-op-grid">
                              {displaySimResult.unitStats.slice(0, 8).map((u) => {
                                const av = u.charId || avatarLookup.byUid.get(u.uid) || avatarLookup.byName.get(u.name);
                                const barPct = Math.max(3, Math.min(100, (u.avgDmg / maxOpDmg) * 100));
                                return (
                                  <div
                                    key={u.uid}
                                    class="st-sim-op-cell"
                                    title={`${u.name}${u.elite ? '★' : ''} · 伤害 ${fmtDmg(u.avgDmg)} (${Math.round(u.dmgShare * 100)}%) · 击杀 ${u.avgKills}${u.endDeadRate > 0 ? ` · 阵亡率 ${Math.round(u.endDeadRate * 100)}%` : ''}`}
                                  >
                                    {av ? (
                                      <img
                                        class={`st-sim-av ${u.elite ? 'elite' : ''}`}
                                        src={`${assetsBase}/operator-avatars/${av}.png`}
                                        alt={u.name}
                                        onError={(ev) => {
                                          (ev.currentTarget as HTMLImageElement).style.display = 'none';
                                        }}
                                      />
                                    ) : (
                                      <span class="st-sim-av" />
                                    )}
                                    <div class="st-sim-op-body">
                                      <div class="st-sim-op-top">
                                        <span class="st-sim-op-nm">
                                          {u.name}
                                          {u.elite ? '★' : ''}
                                        </span>
                                        <span class="st-sim-op-val">
                                          {fmtDmg(u.avgDmg)} <em>{Math.round(u.dmgShare * 100)}%</em>
                                        </span>
                                      </div>
                                      <div class="st-sim-bar-wrap">
                                        <div class="st-sim-bar" style={{ width: `${barPct.toFixed(1)}%` }} />
                                      </div>
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          </>
                        )}
                      </div>
                    ) : (
                      <div class={sim?.status === 'idle' && sim.reason ? 'st-sim-paused' : 'st-sim-empty'}>
                        {isPrematchPhase
                          ? '赛前 Ban 位阶段 · 进入 R1 后开始战前推演'
                          : sim?.error || sim?.reason || '当前帧暂无模拟结果'}
                      </div>
                    )}

                    {/* 真实数据；没有内容时整块由样式隐藏 */}
                    {state && (liveLayers || actualBattle) && (
                      <div class="st-sim-sec real">
                        <div class="st-sim-sec-hd">
                          <b>实战</b>
                          <span title="叠层斜杠后的上限由推演给出">游戏内真实数据</span>
                        </div>
                        {actualBattle && (
                          <div class="st-sim-meta">
                            击杀 {actualBattle.kills} · 漏怪 {actualBattle.leaks}
                          </div>
                        )}
                        {liveLayers && <LiveLayers state={state} result={displaySimResult} studio assetsBase={assetsBase} />}
                      </div>
                    )}
                  </div>
                )}

                {/* Boss 预告 */}
                {state?.plannedBosses && (state.plannedBosses.normal || state.plannedBosses.hidden) && (
                  <div class="st-row-wrap">
                    {state.plannedBosses.normal && (
                      <span class="st-pill is-warn" style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                        <img
                          src={enemyIconUrl(assetsBase, state.plannedBosses.normal.enemyId)}
                          alt={state.plannedBosses.normal.name}
                          style={{ width: '16px', height: '16px', borderRadius: '3px', objectFit: 'cover' }}
                          onError={(ev) =>
                            handleEnemyIconError(
                              ev.currentTarget as HTMLImageElement,
                              assetsBase,
                              state.plannedBosses!.normal!.enemyId,
                            )
                          }
                        />
                        常规：{state.plannedBosses.normal.name}
                      </span>
                    )}
                    {state.plannedBosses.hidden && (
                      <span class="st-pill is-err" style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                        <img
                          src={enemyIconUrl(assetsBase, state.plannedBosses.hidden.enemyId)}
                          alt={state.plannedBosses.hidden.name}
                          style={{ width: '16px', height: '16px', borderRadius: '3px', objectFit: 'cover' }}
                          onError={(ev) =>
                            handleEnemyIconError(
                              ev.currentTarget as HTMLImageElement,
                              assetsBase,
                              state.plannedBosses!.hidden!.enemyId,
                            )
                          }
                        />
                        隐藏：{state.plannedBosses.hidden.name}
                      </span>
                    )}
                  </div>
                )}

                {/* 波次选择器（紧凑自动换行，无原生丑滑动条） */}
                {wavePlan.length > 0 && (
                  <div class="st-wave-chips">
                    <button
                      class={`st-r-chip ${previewWaveRound == null ? 'active' : ''}`}
                      onClick={() => handleWavePreview(null)}
                    >
                      当前(R{state?.round || '?'})
                    </button>
                    {wavePlan.map((w) => (
                      <button
                        key={w.round}
                        class={`st-r-chip ${previewWaveRound === w.round ? 'active' : ''} ${w.round >= 14 ? 'boss' : ''}`}
                        onClick={() => handleWavePreview(w.round)}
                      >
                        R{w.round}
                      </button>
                    ))}
                  </div>
                )}

                {/* 当前/选中波次敌人列表（悬停显示棋盘路线） */}
                <div class="st-card-head">
                  <span class="st-card-title">
                    {activeWave ? `R${activeWave.round} 出怪 · 共 ${activeWave.total} 只` : '出怪信息'}
                  </span>
                  <span style={{ fontSize: '11px', color: 'var(--text-2)' }}>悬停看棋盘路线</span>
                </div>

                {activeBounty && (
                  <div
                    class={`st-enemy-row is-bounty ${hoveredEnemy?.enemyId === activeBounty.enemyId && hoveredEnemy?.isBounty ? 'is-hover' : ''}`}
                    onMouseEnter={() =>
                      setHoveredEnemy({
                        enemyId: activeBounty.enemyId,
                        name: activeBounty.name,
                        isBounty: true,
                        round: state?.round,
                      })
                    }
                    onMouseLeave={() => setHoveredEnemy(null)}
                  >
                    <div class="st-row" style={{ gap: '7px' }}>
                      <img
                        src={enemyIconUrl(assetsBase, activeBounty.enemyId)}
                        alt={activeBounty.name}
                        onError={(ev) =>
                          handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, activeBounty.enemyId)
                        }
                      />
                      <span>悬赏 · {activeBounty.name}</span>
                    </div>
                    <strong style={{ color: 'var(--accent)' }}>+{activeBounty.count}</strong>
                  </div>
                )}

                {dedupedExtras.map((ex, i) => (
                  <div
                    key={`${ex.id}-${i}`}
                    class={`st-enemy-row is-bounty ${hoveredEnemy?.enemyId === ex.id && hoveredEnemy?.isBounty ? 'is-hover' : ''}`}
                    onMouseEnter={() =>
                      setHoveredEnemy({
                        enemyId: ex.id,
                        name: ex.name,
                        isBounty: true,
                        round: state?.round,
                      })
                    }
                    onMouseLeave={() => setHoveredEnemy(null)}
                  >
                    <div class="st-row" style={{ gap: '7px' }}>
                      <img
                        src={enemyIconUrl(assetsBase, ex.id)}
                        alt={ex.name}
                        onError={(ev) => handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, ex.id)}
                      />
                      <span>
                        {ex.kind === 'duck' ? '替换' : '额外'} · {ex.name}
                      </span>
                    </div>
                    <strong style={{ color: 'var(--accent)' }}>+{ex.count}</strong>
                  </div>
                ))}

                {(activeWave?.enemies ?? []).map((en) => (
                  <div
                    key={en.id}
                    class={`st-enemy-row ${hoveredEnemy?.enemyId === en.id && !hoveredEnemy?.isBounty ? 'is-hover' : ''}`}
                    onMouseEnter={() =>
                      setHoveredEnemy({
                        enemyId: en.id,
                        name: en.name,
                        isBounty: false,
                        round: activeWave?.round,
                      })
                    }
                    onMouseLeave={() => setHoveredEnemy(null)}
                  >
                    <div class="st-row" style={{ gap: '8px' }}>
                      <img
                        src={enemyIconUrl(assetsBase, en.id)}
                        alt={en.name}
                        onError={(ev) => handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, en.id)}
                      />
                      <span>{en.name}</span>
                    </div>
                    <strong>×{en.count}</strong>
                  </div>
                ))}

                {!activeWave && (
                  <div style={{ fontSize: '11.5px', color: 'var(--muted)' }}>
                    {isPrematchPhase ? '进入对局后将显示本局出怪波次' : '等待出怪波次数据…'}
                  </div>
                )}
              </>
            )}

            {/* Tab 2: 盟约归因（方案 A3：成长曲线 + 堆叠来源条 + 干员通道明细） */}
            {effectiveTab === 'attr' && (
              <AttributionPanel
                assetsBase={assetsBase}
                state={state}
                selectedCovId={selectedCovId}
                onSelectCovId={setSelectedCovId}
                avatarLookup={avatarLookup}
              />
            )}

            {/* Tab 3: 协防（方案 B1：4 人策略血量功过榜 + 三段式战线接力图） */}
            {effectiveTab === 'assist' && (
              <AssistancePanel
                assetsBase={assetsBase}
                state={state}
                onSeekAt={(abs) => {
                  if (replayDisabled) return;
                  resetWavePreviewToCurrent();
                  onSeekAt(abs);
                }}
              />
            )}

            {/* Tab 4: 操作日志 */}
            {effectiveTab === 'logs' && (
              <div>
                <div class="st-card-head" style={{ marginBottom: '4px' }}>
                  <span class="st-card-title">操作日志</span>
                  <span style={{ fontSize: '11px', color: 'var(--text-2)' }}>共 {steps.length} 步{!replayDisabled && ' · 点击跳转'}</span>
                </div>
                {steps.length === 0 ? (
                  <div style={{ fontSize: '11.5px', color: 'var(--muted)' }}>暂无操作记录</div>
                ) : (
                  steps
                    .slice(-200)
                    .reverse()
                    .map((st) => (
                      <div
                        key={st.id}
                        class="st-log-row"
                        onClick={() => {
                          if (replayDisabled) return;
                          resetWavePreviewToCurrent();
                          onSeekAt(st.at);
                        }}
                        title={replayDisabled ? undefined : '点击跳转到此步时刻'}
                      >
                        <span style={{ color: 'var(--muted)', flexShrink: 0, fontFamily: 'var(--num-font)' }}>
                          {fmtTime(st.at - t0)}
                        </span>
                        <strong style={{ color: 'var(--cover)', flexShrink: 0 }}>{st.label}</strong>
                        <span style={{ color: 'var(--text-2)', overflow: 'hidden', textOverflow: 'ellipsis' }}>
                          {st.detail}
                        </span>
                      </div>
                    ))
                )}
              </div>
            )}

            {/* Tab 4: 开发者最近收包 */}
            {effectiveTab === 'packets' && (
              <div>
                {recent.length === 0 ? (
                  <div style={{ fontSize: '11.5px', color: 'var(--muted)' }}>暂无收包</div>
                ) : (
                  recent
                    .slice(-120)
                    .reverse()
                    .map((pk, idx) => (
                      <div key={`${pk.t}-${idx}`} class="st-log-row" style={{ cursor: 'default' }}>
                        <span style={{ color: 'var(--muted)', fontFamily: 'var(--num-font)' }}>
                          {fmtTime(pk.t - t0)}
                        </span>
                        <span style={{ color: pk.dir === 'c2s' ? 'var(--accent)' : 'var(--cover)', fontWeight: 700 }}>
                          {pk.dir}
                        </span>
                        <span style={{ fontFamily: 'var(--num-font)' }}>msg={pk.msg}</span>
                        <span style={{ color: 'var(--text-2)' }}>{pk.len}B</span>
                      </div>
                    ))
                )}
              </div>
            )}
          </div>
        </aside>
      </div>

      {/* 底部播放与分段进度条控制栏 */}
      <footer class="st-transport">
        <div class="st-row">
          <div class="st-row-wrap">
            <button class="st-btn primary sm" onClick={playing ? onPause : onPlay} disabled={replayDisabled}>
              {playing ? '⏸ 暂停' : '▶ 播放'}
            </button>
            <button class="st-btn sm" onClick={onStep} disabled={replayDisabled}>
              ⏭ 单步
            </button>
            <button class="st-btn sm" onClick={onRestart} disabled={replayDisabled}>
              ⏮ 重头
            </button>
            {[1, 2, 4, 8].map((sp) => (
              <button
                key={sp}
                class={`st-btn sm ${speed === sp ? 'active' : ''}`}
                onClick={() => onSpeed(sp)}
                disabled={replayDisabled}
              >
                {sp}×
              </button>
            ))}
            <button
              class={`st-btn sm ${skipBattle ? 'active' : ''}`}
              onClick={() => onSkipBattle(!skipBattle)}
              disabled={replayDisabled}
              title="快进跳过 R1–R13 战斗等待期"
            >
              ⚡ 跳过作战
            </button>
          </div>
          <span style={{ fontSize: '11.5px', color: 'var(--text-2)', fontFamily: 'var(--num-font)' }}>
            {fmtTime(curT)} / {fmtTime(duration)}
            {progress ? ` · 帧 ${progress.cursor}/${progress.total}` : ''}
          </span>
        </div>

        {/* 分段进度条（含回合底纹分段、竖向分隔线、悬浮预览与点击/拖拽跳转） */}
        <div class="st-scrubber-wrap">
          {hoverBar && duration > 0 && (
            <div class="st-bar-tip" style={{ left: `${Math.max(4, Math.min(96, hoverBar.pct))}%` }}>
              {hoverBar.label && <span style={{ color: 'var(--accent)', marginRight: '5px' }}>{hoverBar.label}</span>}
              <span>{fmtTime(hoverBar.timeMs)}</span>
            </div>
          )}
          <div
            class={`st-scrubber ${replayDisabled || duration <= 0 ? 'disabled' : ''}`}
            onPointerDown={handleBarPointerDown}
            onPointerMove={handleBarPointerMove}
            onPointerUp={handleBarPointerUp}
            onPointerCancel={handleBarPointerUp}
            onPointerLeave={() => {
              if (!draggingRef.current) setHoverBar(null);
            }}
            title="点击或拖拽跳转到对应时间点"
          >
            <div class="st-segs">
              {segments.map((seg) => {
                const segKindCls =
                  seg.mark.kind === 'prematch'
                    ? 'prematch'
                    : seg.mark.kind === 'decision'
                      ? 'decision'
                      : seg.mark.kind === 'battle'
                        ? 'battle'
                        : '';
                const segLabel =
                  seg.mark.kind === 'battle'
                    ? seg.width >= 5.5
                      ? seg.mark.label
                      : seg.width >= 2.8
                        ? '开战'
                        : null
                    : seg.width >= 3.2
                      ? seg.mark.label
                      : null;
                return (
                  <div
                    key={seg.mark.id}
                    class={`st-seg ${segKindCls} ${activeMarkId === seg.mark.id ? 'cur' : ''}`}
                    style={{ left: `${seg.left}%`, width: `${seg.width}%` }}
                  >
                    {segLabel && <span class="st-seg-lbl">{segLabel}</span>}
                  </div>
                );
              })}
            </div>
            <div class="st-scrubber-fill" style={{ width: `${pct}%` }} />
            <div class="st-ticks">
              {segments.slice(1).map((seg) => (
                <div key={`tk-${seg.mark.id}`} class="st-tick" style={{ left: `${seg.left}%` }} />
              ))}
            </div>
          </div>
        </div>

        {/* 回合快跳按钮（绝对时间戳 seekAt，精准区分赛前/决策/Boss开战子段与正式休整） */}
        {marks.length > 0 && (
          <div class="st-rounds">
            {marks.map((m) => (
              <button
                key={m.id}
                class={`st-r-chip ${m.kind === 'prematch' ? 'prematch' : m.kind === 'decision' ? 'decision' : m.kind === 'battle' ? 'boss battle' : m.round >= 14 ? 'boss' : ''} ${activeMarkId === m.id ? 'active' : ''}`}
                disabled={replayDisabled}
                onClick={() => {
                  resetWavePreviewToCurrent();
                  setBanViewOpen(false);
                  onSeekAt(m.t);
                }}
                title={`跳到 ${m.title}${t0 ? ` · ${fmtTime(m.t - t0)}` : ''}`}
              >
                {m.label}
              </button>
            ))}
          </div>
        )}
      </footer>
    </div>
  );
}
