import { LiveLayers } from '@shared/SimInsights';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { SimViewState, ViewState, WidgetLayoutSpec } from '@shared/types';
import { enemyIconUrl, handleEnemyIconError, shortEnemyFallbackLabel } from '@shared/enemy-icon';
import { formatShortcutCompact } from '@engine/collapse-shortcut';
import {
  computeWavePlanSig,
  INITIAL_ENEMY_EXPAND_STATE,
  isEnemyPlanExpanded,
  syncEnemyExpandState,
  toggleEnemyExpandState,
} from '@shared/enemy-expand';

export interface HoveredEnemyTarget {
  enemyId: string;
  name: string;
  isBounty?: boolean;
  round?: number;
}

interface Props {
  spec: WidgetLayoutSpec;
  state: ViewState;
  sim: SimViewState | null;
  assetsBase: string;
  unlocked: boolean;
  hovered: HoveredEnemyTarget | null;
  expandShortcut?: string;
  toggleSignal?: number;
  onHoverEnemy: (target: HoveredEnemyTarget | null) => void;
  onExpandedChange?: (info: { expanded: boolean; twoCols: boolean }) => void;
}

function fmtElapsed(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function EnemyWidget({
  spec,
  sim,
  state,
  assetsBase,
  unlocked,
  hovered,
  expandShortcut = '`',
  toggleSignal = 0,
  onHoverEnemy,
  onExpandedChange,
}: Props) {
  const [expandState, setExpandState] = useState(INITIAL_ENEMY_EXPAND_STATE);
  const [combatStartAt, setCombatStartAt] = useState<number | null>(null);
  const [elapsedSec, setElapsedSec] = useState(0);
  const [failedIcons, setFailedIcons] = useState<Record<string, true>>({});

  const lastToggleSignalRef = useRef<number>(toggleSignal);

  useEffect(() => {
    setFailedIcons({});
  }, [assetsBase]);

  const normalMax = state.enemyPool?.normalMax ?? 13;
  const plan = (state.wavePlan ?? []).filter((w) => w.round >= 1 && w.round <= normalMax);
  const remainingPlan = plan.filter((w) => w.round >= state.round);
  const hasRemainingPlan = remainingPlan.length > 0;
  const planSig = computeWavePlanSig(state);

  // R1 休整自动展开全波敌情一次；进入战斗、推进至 R2+ 或局间复位时一律自动收起，保证 R2+ 默认仅展当前+下回合
  useEffect(() => {
    setExpandState((prev) =>
      syncEnemyExpandState(prev, {
        round: state.round,
        phase: state.phase,
        variant: spec.variant,
        planSig,
        hasRemainingPlan,
      }),
    );
  }, [planSig, state.round, state.phase, spec.variant, hasRemainingPlan]);

  // 响应自定义展开快捷键（默认 `）一键展开/收起全波敌情（仅在常规休整期生效，且仅响应单调递增信号，防止切阶段跳变误收起 R1 自动展开）
  useEffect(() => {
    if (toggleSignal > lastToggleSignalRef.current) {
      lastToggleSignalRef.current = toggleSignal;
      setExpandState((prev) =>
        toggleEnemyExpandState(prev, {
          round: state.round,
          phase: state.phase,
          variant: spec.variant,
          hasRemainingPlan,
        }),
      );
    }
  }, [toggleSignal, state.round, state.phase, spec.variant, hasRemainingPlan]);

  const expanded = isEnemyPlanExpanded(expandState, {
    round: state.round,
    phase: state.phase,
    variant: spec.variant,
    hasRemainingPlan,
  });

  const useTwoCols = remainingPlan.length >= 6;
  const colRows = useTwoCols ? Math.ceil(remainingPlan.length / 2) : remainingPlan.length;

  useLayoutEffect(() => {
    onExpandedChange?.({ expanded, twoCols: expanded && useTwoCols });
  }, [expanded, useTwoCols, onExpandedChange]);

  // 作战阶段真实计时（避免使用不随过程更新的假击杀进度条）
  const inCombat = spec.variant === 'combat';
  useEffect(() => {
    if (!inCombat) {
      setCombatStartAt(null);
      setElapsedSec(0);
      return;
    }
    const started = Date.now();
    setCombatStartAt(started);
    setElapsedSec(0);
    const id = window.setInterval(() => {
      setElapsedSec(Math.max(0, Math.floor((Date.now() - started) / 1000)));
    }, 500);
    return () => window.clearInterval(id);
  }, [inCombat, state.round]);

  const wave =
    state.wave?.round === state.round
      ? state.wave
      : (plan.find((w) => w.round === state.round) ?? null);
  const nextWave = plan.find((w) => w.round === state.round + 1) ?? null;
  const enemies = wave?.enemies ?? [];
  const bounty = state.bounty && state.bounty.until >= state.round ? state.bounty : null;
  const extras = state.extraEnemies ?? [];
  const plannedBosses = state.plannedBosses;
  const bossList = [plannedBosses?.normal, plannedBosses?.hidden].filter(
    (b): b is NonNullable<typeof b> => Boolean(b && b.name),
  );

  const markIconFailed = (id: string) => {
    setFailedIcons((prev) => (prev[id] ? prev : { ...prev, [id]: true }));
  };

  const renderIcon = (
    id: string,
    name: string,
    isBounty = false,
    sizeClass = 'ov-enemy-icon',
    withFallbackBox = false,
  ) => {
    const bountyStyle = isBounty ? { outline: '1.5px solid #f59e0b' } : undefined;
    if (withFallbackBox && failedIcons[id]) {
      return (
        <span
          class={`${sizeClass} ov-icon-fallback`}
          style={bountyStyle}
          aria-label={name}
        >
          {shortEnemyFallbackLabel(name, id)}
        </span>
      );
    }
    return (
      <img
        src={enemyIconUrl(assetsBase, id)}
        alt={name}
        class={sizeClass}
        style={bountyStyle}
        onError={(e) => {
          handleEnemyIconError(
            e.currentTarget as HTMLImageElement,
            assetsBase,
            id,
            withFallbackBox ? () => markIconFailed(id) : undefined,
          );
        }}
      />
    );
  };

  const renderBossHeader = () => {
    if (!bossList.length) return null;
    return (
      <div class="ov-boss-strip">
        {bossList.map((b) => (
          <div key={`${b.hidden ? 'h' : 'n'}-${b.id}`} class={`ov-boss-chip ${b.hidden ? 'is-hidden' : ''}`} title={`${b.hidden ? 'R15 隐秘首领' : 'R14 常规首领'} · ${b.name}`}>
            {b.enemyId && renderIcon(b.enemyId, b.name, false, 'ov-boss-icon')}
            <span class="ov-boss-name">{b.name}</span>
          </div>
        ))}
      </div>
    );
  };

  // 作战态紧凑胶囊：展示实时阶段 + 作战计时 + 协防实时进度 / 结算战果
  if (spec.variant === 'combat') {
    const assist = state.assistance;
    const battle = state.battle;
    const phaseLabel =
      assist
        ? '协防中'
        : state.phase === 'waiting'
          ? '等队友'
          : state.phase === 'result'
            ? '结算'
            : '作战中';

    const assistPct =
      assist && assist.total > 0 ? Math.min(100, Math.round(((assist.caught + assist.leaked) / assist.total) * 100)) : 0;

    return (
      <div class="ov-card accent-cyan ov-card-pad">
        <div class="ov-row">
          <span class="ov-title">R{state.round} · {phaseLabel}</span>
          {battle ? (
            <span
              class="mono"
              style={{ color: battle.leaks > 0 ? 'var(--ak-rose)' : 'var(--ak-emerald)', fontSize: '13px', fontWeight: 700 }}
            >
              {battle.leaks > 0 ? `漏 ${battle.leaks}` : `全清 ${battle.kills}`}
            </span>
          ) : (
            <span class="mono" style={{ color: 'var(--ak-cyan)', fontSize: '13px', fontWeight: 700 }}>
              {combatStartAt ? fmtElapsed(elapsedSec) : '00:00'}
            </span>
          )}
        </div>

        <LiveLayers state={state} result={sim?.result} assetsBase={assetsBase} />
        {assist ? (
          <div style={{ marginTop: '5px' }}>
            <div class="ov-row" style={{ fontSize: '11px', marginBottom: '3px' }}>
              <span class="ov-muted">协防实时</span>
              <span class="mono" style={{ color: assist.leaked > 0 ? 'var(--ak-rose)' : 'var(--ak-emerald)', fontWeight: 700 }}>
                兜住 {assist.caught}/{assist.total}{assist.leaked > 0 ? ` · 漏${assist.leaked}` : ''}
              </span>
            </div>
            <div class="ov-progress-track">
              <div style={{ width: `${assistPct}%`, background: assist.leaked > 0 ? 'var(--ak-rose)' : 'var(--ak-emerald)' }} />
            </div>
          </div>
        ) : (
          bounty && (
            <div class="ov-muted" style={{ marginTop: '4px', fontSize: '12px', fontWeight: 600 }}>
              悬赏：{bounty.name}
            </div>
          )
        )}
      </div>
    );
  }

  if (spec.variant === 'boss_hint') {
    return (
      <div class="ov-card accent-cyan ov-card-pad">
        {renderBossHeader()}
        <div class="ov-row">
          <span class="ov-title">R{state.round} 首领</span>
          <span class="ov-badge ov-badge-cyan">{state.boss?.name || '待同步'}</span>
        </div>
        <div class="ov-muted" style={{ marginTop: '4px', fontSize: '12px' }}>
          {wave?.total ? `伴随波次：${wave.total} 只` : '等待开战同步血池与伴随波次'}
        </div>
      </div>
    );
  }

  const rowProps = (enemyId: string, name: string, isBounty: boolean, targetRound = state.round) => ({
    'data-enemy-id': enemyId,
    'data-enemy-name': name,
    'data-enemy-bounty': isBounty ? '1' : '0',
    'data-enemy-round': String(targetRound),
    onMouseEnter: () => onHoverEnemy({ enemyId, name, isBounty, round: targetRound }),
    onMouseLeave: () => onHoverEnemy(null),
  });

  // 悬赏/装备/机变 3/6 选 1 决策期（底部居中，参考 arknights-wave-hud bounty_bottom 布局）：
  // 不显示最终 Boss、不触发悬浮路线；两波悬赏时左右双列 + 虚线分隔，单波时紧凑居中横排卡片。
  if (spec.variant === 'decision') {
    const dec = state.decision;
    const decTitle =
      dec?.kind === 'bounty'
        ? '悬赏决策'
        : dec?.kind === 'equip'
          ? '装备决策'
          : dec?.kind === 'buff'
            ? '机变决策'
            : '决策参考';
    const decWave = plan.find((w) => w.round === state.round) ?? wave;
    const list = (decWave?.enemies ?? []).slice(0, 8);
    const optionMaxSpan =
      dec?.kind === 'bounty'
        ? dec.options.reduce((m, o) => Math.max(m, o.span ?? 1), 1)
        : 1;
    const showTwoWaves =
      dec?.kind === 'bounty' &&
      (optionMaxSpan >= 2 ||
        Boolean(bounty && bounty.until > state.round) ||
        (state.round === 3 && dec.options.length === 0));
    const secondWave = showTwoWaves ? (plan.find((w) => w.round === state.round + 1) ?? null) : null;
    const isDual = Boolean(secondWave && secondWave.enemies.length > 0);

    const renderWaveCol = (
      title: string,
      total: number | undefined,
      items: Array<{ id: string; name: string; count: number }>,
      includeBounty: boolean,
    ) => (
      <div class="ov-bh-col">
        <div class="ov-bh-subhead">
          <b>{title}</b>
          {total != null && <span class="mono">{total}只</span>}
        </div>
        <div class="ov-bh-wrap">
          {includeBounty && bounty && (
            <div class="ov-bh-row is-bounty">
              {renderIcon(bounty.enemyId, bounty.name, true, 'ov-bh-ico')}
              <span class="ov-bh-name" style={{ color: '#fde68a' }}>{bounty.name}</span>
              <b class="ov-bh-cnt many mono">+{bounty.count}</b>
            </div>
          )}
          {items.map((e) => (
            <div key={e.id} class="ov-bh-row">
              {renderIcon(e.id, e.name, false, 'ov-bh-ico')}
              <span class="ov-bh-name">{e.name}</span>
              <b class={`ov-bh-cnt mono ${e.count >= 10 ? 'many' : ''}`}>×{e.count}</b>
            </div>
          ))}
          {!items.length && <span class="ov-muted">等待本波敌情同步</span>}
        </div>
      </div>
    );

    const barTitle = isDual && secondWave
      ? `${decTitle}参考 · 生效两回合（R${state.round} + R${secondWave.round}）`
      : `${decTitle}本波 R${state.round}${decWave ? ` · ${decWave.total}只` : ''}`;

    return (
      <div class={`ov-bh-card ${isDual ? 'is-dual' : 'is-single'}`}>
        <div class="ov-bh-bar">
          <span class="ov-bh-dot" />
          <span class="ov-bh-title">{barTitle}</span>
        </div>
        <div class="ov-bh-body">
          {isDual && secondWave ? (
            <div class="ov-bh-dual">
              {renderWaveCol(`本波 R${state.round}`, decWave?.total, list, true)}
              <div class="ov-bh-col-div">
                {renderWaveCol(`下波 R${secondWave.round}`, secondWave.total, secondWave.enemies.slice(0, 8), false)}
              </div>
            </div>
          ) : (
            renderWaveCol(`本波 R${state.round}`, decWave?.total, list, true)
          )}
        </div>
      </div>
    );
  }

  // Default: prep（右侧技能头像下方红门区 · 风格 B；展开态自动放大并加深底色保障可读性）
  // 顶排：始终显示开局 2 个 Boss 图+名；
  // 展开态（R1 开局自动展开，进入战斗或推进至 R2+ 自动收起为当前+下回合；可直点 / 按自定义展开快捷键手动切换）：全部剩余波次一页全显无滚动条，当前波次始终在最顶上，向上生长；
  // 仅当波支持悬停路线，未来波次不触发路线悬停。
  return (
    <div class={`ov-card accent-cyan ${expanded ? 'ov-enemy-expanded' : 'ov-card-pad'}`}>
      {renderBossHeader()}

      <div class="ov-row">
        <span class="ov-title">
          {expanded ? `剩余敌情 · ${remainingPlan.length}波` : `R${state.round} 敌情${wave ? ` · ${wave.total}只` : ''}`}
        </span>
        <div style={{ display: 'flex', alignItems: 'center', gap: '5px' }}>
          {!expanded && <span style={{ color: '#7dd3fc', fontSize: '11px', fontWeight: 600 }}>悬停看路线</span>}
          {remainingPlan.length > 0 && (
            <button
              class="ov-btn ov-btn-direct"
              data-direct-click="1"
              onClick={() =>
                setExpandState((prev) =>
                  toggleEnemyExpandState(prev, {
                    round: state.round,
                    phase: state.phase,
                    variant: spec.variant,
                    hasRemainingPlan,
                  }),
                )
              }
              title={expandShortcut ? `点击或按 ${expandShortcut} 键展开/收起全部剩余波次` : '点击展开/收起全部剩余波次'}
            >
              {expandShortcut
                ? `${expanded ? '收起' : '全部'} (${formatShortcutCompact(expandShortcut)})`
                : (expanded ? '收起' : '全部')}
            </button>
          )}
        </div>
      </div>

      {expanded && remainingPlan.length > 0 ? (
        <div
          class={`ov-plan-list ${useTwoCols ? 'is-two-col' : ''}`}
          style={useTwoCols ? { gridTemplateRows: `repeat(${colRows}, auto)` } : undefined}
        >
          {remainingPlan.map((w) => {
            const isCur = w.round === state.round;
            return (
              <div
                key={w.round}
                class={`ov-plan-row ${isCur ? 'is-cur' : ''}`}
              >
                <span class="ov-plan-r mono">R{w.round}</span>
                <div class="ov-plan-strip">
                  {isCur && bounty && (
                    <div
                      class={`ov-plan-pill is-bounty-pill ${hovered?.enemyId === bounty.enemyId ? 'is-hover' : ''}`}
                      title={`R${w.round} 悬赏 · ${bounty.name} +${bounty.count}`}
                      {...rowProps(bounty.enemyId, bounty.name, true, w.round)}
                    >
                      {renderIcon(bounty.enemyId, bounty.name, true, 'ov-plan-icon', true)}
                      <span class="ov-plan-cnt mono">+{bounty.count}</span>
                    </div>
                  )}
                  {w.enemies.map((e) => (
                    <div
                      key={`${w.round}-${e.id}`}
                      class={`ov-plan-pill ${isCur && hovered?.enemyId === e.id && (hovered?.round ?? state.round) === w.round ? 'is-hover' : ''}`}
                      title={`R${w.round} ${e.name} ×${e.count}`}
                      {...(isCur ? rowProps(e.id, e.name, false, w.round) : {})}
                    >
                      {renderIcon(e.id, e.name, false, 'ov-plan-icon', true)}
                      <span class="ov-plan-cnt mono">{e.count}</span>
                    </div>
                  ))}
                </div>
                <span class="ov-plan-total mono">{w.total}</span>
              </div>
            );
          })}
        </div>
      ) : (
        <>
          <div class="ov-enemy-list">
            {bounty && (
              <div
                class={`ov-enemy-item is-bounty ${hovered?.enemyId === bounty.enemyId ? 'is-hover' : ''}`}
                {...rowProps(bounty.enemyId, bounty.name, true, state.round)}
              >
                <span class="ov-enemy-left">
                  {renderIcon(bounty.enemyId, bounty.name, true)}
                  <span class="ov-enemy-name" style={{ color: '#fde68a' }}>悬赏 · {bounty.name}</span>
                </span>
                <span class="mono ov-enemy-count" style={{ color: '#fde68a' }}>+{bounty.count}</span>
              </div>
            )}
            {extras
              .filter((ex) => !bounty || ex.id !== bounty.enemyId)
              .map((ex) => (
                <div
                  key={`ex-${ex.id}`}
                  class={`ov-enemy-item is-bounty ${hovered?.enemyId === ex.id ? 'is-hover' : ''}`}
                  {...rowProps(ex.id, ex.name, true, state.round)}
                >
                  <span class="ov-enemy-left">
                    {renderIcon(ex.id, ex.name, true)}
                    <span class="ov-enemy-name" style={{ color: '#c7d2fe' }}>{ex.kind === 'duck' ? '替换' : '额外'} · {ex.name}</span>
                  </span>
                  <span class="mono ov-enemy-count">+{ex.count}</span>
                </div>
              ))}
            {enemies.slice(0, 6).map((e) => (
              <div
                key={e.id}
                class={`ov-enemy-item ${hovered?.enemyId === e.id && (hovered?.round ?? state.round) === state.round ? 'is-hover' : ''}`}
                {...rowProps(e.id, e.name, false, state.round)}
              >
                <span class="ov-enemy-left">
                  {renderIcon(e.id, e.name)}
                  <span class="ov-enemy-name">{e.name}</span>
                </span>
                <span class="mono ov-enemy-count">×{e.count}</span>
              </div>
            ))}
            {!enemies.length && !bounty && <div class="ov-muted" style={{ fontSize: '12px' }}>等待本波敌人同步…</div>}
          </div>

          {/* 底部常驻追加：下一波敌情（只显示图片，不触发路线悬停） */}
          {nextWave && nextWave.enemies.length > 0 && (
            <div class="ov-next-strip">
              <span class="ov-next-lbl mono">下波 R{nextWave.round}</span>
              <div class="ov-icon-strip">
                {nextWave.enemies.map((e) => (
                  <div
                    key={`next-${e.id}`}
                    class="ov-icon-pill"
                    title={`R${nextWave.round} ${e.name} ×${e.count}`}
                  >
                    {renderIcon(e.id, e.name, false, 'ov-mini-icon', true)}
                  </div>
                ))}
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}
