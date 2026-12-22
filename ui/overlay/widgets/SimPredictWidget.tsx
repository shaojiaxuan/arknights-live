import { BountyVerdict, CapBoostBadge } from '@shared/SimInsights';
import { placementEnemyText, type PlacementViewState, type SimViewState, type ViewState } from '@shared/types';

interface Props {
  state: ViewState;
  sim: SimViewState | null;
  assetsBase: string;
  unlocked: boolean;
  onRerun: () => void;
  onOpenDetail: () => void;
  placement?: PlacementViewState | null;
  canSolvePlacement?: boolean;
  onSolvePlacement?: () => void;
  onClearPlacement?: () => void;
}

function fmtNum(v: number): string {
  const r = Math.round(v * 10) / 10;
  return Number.isInteger(r) ? String(r) : r.toFixed(1);
}

export function SimPredictWidget({ state, sim, assetsBase, unlocked, onRerun, onOpenDetail, placement, canSolvePlacement, onSolvePlacement, onClearPlacement }: Props) {
  const res = sim?.result ?? null;
  const viewing = state.viewingSeat != null && state.viewingSeat !== state.mySeat;
  const targetSeat = sim?.seat ?? (viewing ? state.viewingSeat : state.mySeat);
  const isTeammate = sim ? !sim.isSelf : viewing && state.mySeat != null;
  const nick = isTeammate ? state.players?.find(p => p.seat === targetSeat)?.profile?.nick : null;
  const leakPct = res ? Math.round(res.leakProb * 100) : 0;
  const isRunning = sim?.status === 'running';
  const isError = sim?.status === 'error';
  const isClear = res?.leakProb === 0;
  const collect = res?.bountySummary?.allCollectProb;

  const accent = !res
    ? (isError ? 'accent-rose' : 'accent-cyan')
    : (collect == null ? isClear : collect === 1)
      ? 'accent-emerald'
      : (collect == null ? leakPct <= 30 : collect >= 0.5)
        ? ''
        : 'accent-rose';

  const verdictColor = !res
    ? (isError ? 'var(--ak-rose)' : 'var(--ak-cyan)')
    : isClear
      ? 'var(--ak-emerald)'
      : leakPct <= 30
        ? 'var(--ak-amber-soft)'
        : 'var(--ak-rose)';

  // 合并所有时期预计叠层为单一盟约总表（不再区分休整入/休整结/战斗中）
  const mergedTotals = new Map<string, { name: string; total: number; parts: string[] }>();
  const addTotal = (name: string, val: number, partLabel: string) => {
    if (!(val > 0)) return;
    const cur = mergedTotals.get(name) ?? { name, total: 0, parts: [] };
    cur.total += val;
    cur.parts.push(`${partLabel}+${fmtNum(val)}`);
    mergedTotals.set(name, cur);
  };
  if (!isTeammate) {
    for (const g of state.predictedLayers?.prepStart ?? []) addTotal(g.name, g.layers, '休整入');
    for (const g of state.predictedLayers?.prepEnd ?? []) addTotal(g.name, g.layers, '休整结');
  }
  for (const g of res?.layerGains ?? []) {
    if (g.avgLayers >= 0.5) addTotal(g.name, g.avgLayers, '战中');
  }
  const totalList = [...mergedTotals.values()].sort((a, b) => b.total - a.total);
  const unitLayerStats = res?.unitLayerStats ?? [];

  return (
    <div class={`ov-card ${accent} ov-card-pad ov-pred-card${isTeammate ? ' is-teammate' : ''}`}>
      {isTeammate && targetSeat != null && (
        <div class="ov-pred-teammate">
          <strong>队友 {targetSeat}P</strong>
          {nick && <span>{nick}</span>}
          <small>观战推演</small>
        </div>
      )}
      {res ? (
        <>
          <div class="ov-row ov-pred-head">
            {res.bountySummary && <BountyVerdict summary={res.bountySummary} />}
            <span class={res.bountySummary ? 'ov-badge mono' : 'ov-verdict mono'} style={{ color: verdictColor }}>
              {isClear ? '0 漏' : `漏 ${res.meanLeaks}`}
            </span>
            <div style={{ display: 'flex', alignItems: 'center', gap: '4px' }}>
              {!res.bountySummary && !isClear && (
                <span class={`ov-badge mono ${leakPct <= 30 ? 'ov-badge-amber' : 'ov-badge-rose'}`}>
                  {leakPct}%
                </span>
              )}
              <span
                class="ov-muted mono"
                style={{ fontSize: '11px', color: isError ? 'var(--ak-rose)' : undefined }}
                title={isError ? sim?.error || '追加采样失败' : undefined}
              >
                {isRunning ? '重算…' : isError ? '追加失败' : `${res.seeds}遍`}
              </span>
              <button
                type="button"
                class="ov-btn ov-btn-direct"
                data-direct-click="1"
                onClick={onRerun}
                title={isTeammate ? `追加采样重算队友 ${targetSeat}P` : '追加采样重算当前波次'}
                style={{ padding: '1px 5px', fontSize: '10.5px' }}
              >
                ↻
              </button>
            </div>
          </div>

          {res.diagnosis && <div class="ov-sim-diagnosis">{res.diagnosis.summary}</div>}
          {!res.diagnosis && !isClear && res.topLeaked[0] && (
            <div style={{ marginTop: '4px', fontSize: '12px', fontWeight: 600, color: '#fecdd3', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>
              主漏：{res.topLeaked[0].name} ×{res.topLeaked[0].avgCount}
            </div>
          )}
        </>
      ) : (
        <>
          <div class="ov-row">
            <span class="ov-title" style={{ color: verdictColor }}>
              {sim?.status === 'unsupported' ? sim.reason || '暂无棋盘' : isRunning ? '推演中…' : isError ? '推演失败' : '待推演'}
            </span>
            <div style={{ display: 'flex', alignItems: 'center', gap: '4px' }}>
              <span class="ov-muted" style={{ fontSize: '11px' }} title={isError ? sim?.error || undefined : undefined}>
                {sim?.status === 'unsupported' || isRunning ? null : isError ? '重试' : sim?.reason ? '暂停' : '摆阵后自动算'}
              </span>
              {isError && (
                <button
                  type="button"
                  class="ov-btn ov-btn-direct"
                  data-direct-click="1"
                  onClick={onRerun}
                  title={sim?.error ? `重试推演（上次错误：${sim.error}）` : '重试推演'}
                  style={{ padding: '1px 5px', fontSize: '10.5px' }}
                >
                  ↻
                </button>
              )}
            </div>
          </div>
          {isError && sim?.error && (
            <div
              class="ov-muted"
              title={sim.error}
              style={{ marginTop: '3px', fontSize: '11px', color: '#fecdd3', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}
            >
              {sim.error}
            </div>
          )}
        </>
      )}

      {/* 预计叠层：1) 本回合总计；2) 不稳定干员实际 vs 上限（未叠满优先靠前） */}
      <div class="ov-pred-layers">
        {totalList.length > 0 ? (
          <div class="ov-pred-total-row">
            <span class="ov-pred-lbl">叠层</span>
            <div class="ov-pred-chips">
              {totalList.map((g) => (
                <span key={g.name} class="ov-pred-chip is-total" title={`${g.name} 预计 +${fmtNum(g.total)}（${g.parts.join(' / ')}）`}>
                  <span class="ov-pred-chip-name">{g.name}</span>
                  <span class="ov-pred-chip-val mono">+{fmtNum(g.total)}</span>
                </span>
              ))}
            </div>
          </div>
        ) : (
          <div class="ov-pred-empty">预计叠层 · 暂无</div>
        )}

        {unitLayerStats.length > 0 && (
          <div class="ov-pred-units">
            {unitLayerStats.map((u) => {
              const hasCap = u.cap != null && u.cap > 0;
              const tone = u.warnText
                ? 'is-warn'
                : !hasCap
                  ? 'is-uncapped'
                  : u.avgLayers <= 0.05
                    ? 'is-zero'
                    : u.avgLayers >= u.cap! * 0.95
                      ? 'is-full'
                      : 'is-partial';
              const bondDetail = u.bonds.length
                ? u.bonds.map((b) => `${b.name}+${fmtNum(b.avgLayers)}`).join('、')
                : '本场未触发';
              return (
                <div
                  key={u.uid}
                  class={`ov-unit-layer-chip ${tone}`}
                  title={u.warnText
                    ? `${u.name}${u.elite ? '★' : ''} · ${u.trigger}`
                    : `${u.name}${u.elite ? '★' : ''}（${u.trigger}叠层）· ${bondDetail}${hasCap ? ` / 上限 ${u.cap}` : ''}${u.capDetail ? `\n上限拆解：${u.capDetail}` : ''}`}
                >
                  <span class="ov-ul-name">{u.name}{u.elite ? '★' : ''}</span>
                  <span class="ov-ul-val mono">
                    {u.warnText || (hasCap ? `${fmtNum(u.avgLayers)}/${u.cap}` : `+${fmtNum(u.avgLayers)}`)}
                  </span>
                  {!u.warnText && hasCap && <CapBoostBadge boosts={u.capBoosts} assetsBase={assetsBase} />}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {!isTeammate && onSolvePlacement && (
        <PlacementPanel placement={placement ?? null} canSolve={Boolean(canSolvePlacement)} onSolve={onSolvePlacement} onClear={onClearPlacement} />
      )}
    </div>
  );
}

function fmtLp(v: number | null | undefined): string {
  return v == null ? '-' : fmtNum(v);
}

/** 站位求解（AlphaArk 站位生成器 + 打分器，手动触发）：推荐站位在棋盘上投影，这里列出要挪的干员 */
function PlacementPanel({ placement, canSolve, onSolve, onClear }: {
  placement: PlacementViewState | null;
  canSolve: boolean;
  onSolve: () => void;
  onClear?: () => void;
}) {
  const running = placement?.status === 'running';
  const best = placement?.result?.candidates?.[0];
  const base = placement?.result?.baseline;
  const notes = placement?.result?.notes ?? [];
  return (
    <div class="ov-placement">
      <div class="ov-row ov-placement-head">
        <span class="ov-pred-lbl">站位</span>
        <span class="ov-muted ov-placement-msg" title={placement?.message || ''}>
          {placement ? (placement.message || (placement.status === 'running' ? '正在求解站位…' : '没有求解结果')) : canSolve ? '休整期可求解推荐站位' : '休整期才能求解'}
        </span>
        <button
          type="button"
          class="ov-btn ov-btn-direct"
          data-direct-click="1"
          disabled={running || !canSolve}
          onClick={onSolve}
          title="用 AlphaArk 站位生成器给出候选站位，并用复刻版战斗模拟比较（只做计算，不操作游戏）"
          style={{ padding: '1px 6px', fontSize: '10.5px' }}
        >
          {running ? '求解中…' : '求解'}
        </button>
        {placement && placement.status !== 'running' && onClear && (
          <button type="button" class="ov-btn ov-btn-direct" data-direct-click="1" onClick={onClear} title="清除推荐站位" style={{ padding: '1px 5px', fontSize: '10.5px' }}>
            ✕
          </button>
        )}
      </div>
      {placement?.status === 'ready' && best && base && !best.isBaseline && (
        <div class="ov-placement-cmp mono">
          掉血 {fmtLp(base.sim.lpLost)} → {fmtLp(best.sim.lpLost)} · 漏怪 {fmtLp(base.sim.leaks)} → {fmtLp(best.sim.leaks)}
          <span class="ov-muted">（模拟 {placement.result?.seeds ?? '-'} 局）</span>
        </div>
      )}
      {placement?.status === 'ready' && placement.moves.length > 0 && (
        <ol class="ov-placement-moves">
          {placement.moves.map((m) => (
            <li key={`${m.uid}-${m.type}`}>{m.label}</li>
          ))}
        </ol>
      )}
      {placement?.status === 'ready' && (placement.result?.enemyList?.length ?? 0) > 0 && (
        <div class="ov-placement-notes ov-muted" title="这次模拟用的敌人，来自 arknights-live 的识别">
          敌人：{placementEnemyText(placement.result?.enemyList)}
        </div>
      )}
      {placement?.status === 'ready' && notes.length > 0 && (
        <div class="ov-placement-notes ov-muted">{notes.join('；')}</div>
      )}
    </div>
  );
}
