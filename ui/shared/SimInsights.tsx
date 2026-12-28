import { formatCapBonds } from './predicted-layers';
import type { SimBountySummary, SimCapBondEntry, SimCapBoostSource, SimViewState, ViewState } from './types';
import './sim-insights.css';

type Result = NonNullable<SimViewState['result']>;

export function BountyVerdict({ summary }: { summary: SimBountySummary }) {
  const p = summary.allCollectProb;
  const who = summary.mode === 'duck' ? '鸭爵' : '悬赏';
  const pct = Math.round(p * 100);
  return (
    <strong class={`sim-verdict ${p === 1 ? 'safe' : p >= 0.5 ? 'maybe' : 'risk'}`}>
      {who}{p === 1 ? '稳收' : p === 0 ? '漏掉' : ` ${pct}%${p >= 0.5 ? ' 可收' : ' 难收'}`}
    </strong>
  );
}

export function SimDetails({ result }: { result: Result }) {
  const { bountySummary, diagnosis } = result;
  return (
    <>
      {bountySummary && (
        <div class="sim-targets">
          {bountySummary.items.map(b => (
            <span key={b.id}>{b.name} <b>{Math.round(b.collectProb * 100)}%</b></span>
          ))}
        </div>
      )}
      {diagnosis && (
        <div class="sim-diagnosis">
          <strong>{diagnosis.summary}</strong>
          {diagnosis.details.slice(0, 3).map((d, i) => <div key={i}>{d}</div>)}
        </div>
      )}
    </>
  );
}

export function CapSplitBadge({ capBonds }: { capBonds?: SimCapBondEntry[] }) {
  const split = formatCapBonds(capBonds);
  if (!split) return null;
  return <span class="ul-cap-split mono">{split.short}</span>;
}

export function CapBoostBadge({ boosts, assetsBase }: {
  boosts?: SimCapBoostSource[];
  assetsBase?: string;
}) {
  if (!boosts?.length) return null;
  const totalDelta = boosts.reduce((s, b) => s + b.delta, 0);
  if (!(totalDelta > 0)) return null;
  const shown = boosts.slice(0, 4);
  const overflow = boosts.length - shown.length;
  return (
    <span class="ul-boost">
      {assetsBase && (
        <span class="ul-av-stack">
          {shown.map((b, i) =>
            b.charId ? (
              <img
                key={`${b.kind}-${b.charId}-${i}`}
                class={`ul-mini-av${b.kind === 'command' ? ' is-cmd' : b.elite ? ' is-elite' : ''}`}
                src={`${assetsBase}/operator-avatars/${b.charId}.png`}
                alt={b.name}
                onError={(ev) => { (ev.currentTarget as HTMLImageElement).style.display = 'none'; }}
              />
            ) : null,
          )}
          {overflow > 0 && <span class="ul-av-more mono">+{overflow}</span>}
        </span>
      )}
      <span class="mono">+{totalDelta}</span>
    </span>
  );
}

export function LiveLayers({ state, result, studio = false, assetsBase }: {
  state: ViewState;
  result?: Result | null;
  studio?: boolean;
  assetsBase?: string;
}) {
  if (state.phase !== 'battle' || state.round < 1 || state.round > 13) return null;
  const predicted = result?.isSelf && result.round === state.round ? result.unitLayerStats ?? [] : [];
  const live = new Map(state.covenantAttribution?.liveBattleUnits?.map(u => [u.uid, u]));
  const rows = predicted.map(({ uid, name, elite, cap, capBonds, capBoosts, capDetail, trigger, warnText }) => {
    const stacks = live.get(uid)?.stacks ?? 0;
    live.delete(uid);
    return { uid, name, elite, cap, capBonds, capBoosts, capDetail, trigger, warnText, stacks };
  });
  for (const u of live.values()) {
    rows.push({
      uid: u.uid,
      name: u.name,
      elite: u.golden,
      cap: null,
      capBonds: undefined,
      capBoosts: undefined,
      capDetail: undefined,
      trigger: '',
      warnText: undefined,
      stacks: u.stacks,
    });
  }
  const active = rows.filter(u => Boolean(u.warnText) || u.stacks > 0 || (u.cap ?? 0) > 0);
  if (!active.length) return null;
  const hasCap = (u: typeof active[number]) => u.cap != null && u.cap > 0;
  const full = (u: typeof active[number]) => hasCap(u) && u.stacks >= u.cap!;
  active.sort((a, b) => Number(!!b.warnText) - Number(!!a.warnText) || Number(full(a)) - Number(full(b)) || b.stacks - a.stacks);
  return (
    <div class={studio ? 'st-row-wrap sim-live' : 'ov-pred-units sim-live'}>
      {studio && <strong class="sim-live-label">叠层</strong>}
      {active.map(u => {
        const capped = hasCap(u);
        const tone = u.warnText ? 'warn' : full(u) ? 'full' : !u.stacks ? 'zero' : capped ? 'partial' : 'uncapped';
        const split = !u.warnText && capped ? formatCapBonds(u.capBonds) : null;
        const title = u.warnText
          ? `${u.name}${u.elite ? '★' : ''} · ${u.trigger || u.warnText}`
          : `${u.name}${u.elite ? '★' : ''} · 实机 ${capped ? `${u.stacks}/${u.cap}` : `+${u.stacks}`}${split ? `\n${split.detail}` : ''}${u.capDetail ? `\n上限拆解：${u.capDetail}` : ''}`;
        return (
          <span key={u.uid}
            class={studio ? `st-ul-chip ${tone}` : `ov-unit-layer-chip is-${tone}`}
            title={title}>
            <span class="ov-ul-name">{u.name}{u.elite ? '★' : ''}</span>
            <span class="ov-ul-val mono">{u.warnText || (capped ? `${u.stacks}/${u.cap}` : `+${u.stacks}`)}</span>
            {!u.warnText && capped ? <CapSplitBadge capBonds={u.capBonds} /> : null}
            {!u.warnText && capped ? <CapBoostBadge boosts={u.capBoosts} assetsBase={assetsBase} /> : null}
          </span>
        );
      })}
    </div>
  );
}
