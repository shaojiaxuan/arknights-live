import { BountyVerdict, SimDetails } from '@shared/SimInsights';
import { useState } from 'preact/hooks';
import type { SimViewState, ViewState } from '@shared/types';

export type QuickModalTab = 'sim' | 'team' | 'attr';

interface Props {
  tab: QuickModalTab | null;
  state: ViewState;
  sim: SimViewState | null;
  assetsBase: string;
  onSelectTab: (tab: QuickModalTab) => void;
  onClose: () => void;
  onRerunSim: () => void;
}

function fmtNum(n: number): string {
  if (n >= 1e6) return `${Math.round(n / 1e4)}W`;
  if (n >= 1e4) return `${(n / 1e4).toFixed(1)}W`;
  return String(Math.round(n));
}

function avatarUrl(assetsBase: string, av: string): string {
  return `${assetsBase}/operator-avatars/${encodeURIComponent(av)}.png`;
}

export function QuickModalLayer({ tab, state, sim, assetsBase, onSelectTab, onClose, onRerunSim }: Props) {
  const [attrScope, setAttrScope] = useState<'total' | 'round'>('total');

  if (!tab) return null;

  return (
    <div class="ov-modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div class="ov-modal-card ov-tactical" data-interactive-surface="1">
        <div class="ov-modal-head">
          <div style={{ display: 'flex', gap: '6px' }}>
            <button
              class={`ov-tab-btn ${tab === 'sim' ? 'on' : ''}`}
              onClick={() => onSelectTab('sim')}
            >
              模拟战报
            </button>
            <button
              class={`ov-tab-btn ${tab === 'team' ? 'on' : ''}`}
              onClick={() => onSelectTab('team')}
            >
              4人队伍
            </button>
            <button
              class={`ov-tab-btn ${tab === 'attr' ? 'on' : ''}`}
              onClick={() => onSelectTab('attr')}
            >
              盟约归因
            </button>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
            {tab === 'sim' && (
              <button class="ov-btn" onClick={onRerunSim}>
                ↻ {sim?.result?.providerId && !sim.result.providerId.startsWith('builtin:') ? '外置重算' : '追加采样重算'}
              </button>
            )}
            {tab === 'attr' && (
              <button
                class="ov-btn"
                onClick={() => setAttrScope((s) => (s === 'total' ? 'round' : 'total'))}
              >
                {attrScope === 'total' ? '全对局累计' : '本回合新增'}
              </button>
            )}
            <button class="ov-btn" onClick={onClose}>
              关闭 ×
            </button>
          </div>
        </div>

        <div class="ov-modal-body">
          {tab === 'sim' && <SimTab sim={sim} />}
          {tab === 'team' && <TeamTab state={state} assetsBase={assetsBase} />}
          {tab === 'attr' && <AttrTab state={state} scope={attrScope} />}
        </div>
      </div>
    </div>
  );
}

function SimTab({ sim }: { sim: SimViewState | null }) {
  const res = sim?.result ?? null;
  if (!res) {
    return (
      <div class="ov-muted" style={{ padding: '16px 4px', textAlign: 'center' }}>
        {sim?.status === 'running' ? '正在运行多核战斗推演…' : sim?.error || sim?.reason || '暂无当前波次推演结果'}
      </div>
    );
  }

  const leakPct = Math.round(res.leakProb * 100);
  const maxDmg = Math.max(1, ...res.unitStats.map((u) => u.avgDmg));

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
      {!res.isSelf && (
        <div class="ov-muted">队友 {res.seat}P 战前推演 · 未计入本回合主动指令标记</div>
      )}
      {res.bountySummary && <div><BountyVerdict summary={res.bountySummary} /></div>}
      <SimDetails result={res} />
      <div class="ov-stat-grid">
        <div class="ov-stat-box">
          <div class="ov-stat-lbl">0 漏概率</div>
          <div class="ov-stat-val mono" style={{ color: leakPct === 0 ? 'var(--ak-emerald)' : 'var(--ak-amber-soft)' }}>
            {Math.round(res.clearProb * 100)}%
          </div>
        </div>
        <div class="ov-stat-box">
          <div class="ov-stat-lbl">均漏 / 中位 / 区间</div>
          <div class="ov-stat-val mono" style={{ color: res.meanLeaks > 0 ? 'var(--ak-rose)' : 'var(--ak-emerald)' }}>
            {res.meanLeaks} <span style={{ fontSize: '12px', color: '#94a3b8' }}>({res.minLeaks}–{res.maxLeaks})</span>
          </div>
        </div>
        <div class="ov-stat-box">
          <div class="ov-stat-lbl">样本 / 耗时</div>
          <div class="ov-stat-val mono">
            {res.seeds}遍 · {res.meanTime}s
          </div>
        </div>
        <div class="ov-stat-box">
          <div class="ov-stat-lbl">预计掉血</div>
          <div class="ov-stat-val mono" style={{ color: res.meanLpr > 0 ? 'var(--ak-rose)' : '#cbd5e1' }}>
            -{res.meanLpr}
          </div>
        </div>
      </div>

      {res.topLeaked.length > 0 && (
        <div>
          <div class="ov-subhead">高频漏怪</div>
          <div class="ov-chip-wrap">
            {res.topLeaked.map((e) => (
              <span key={e.id} class="ov-pill-rose mono">
                {e.name} ×{e.avgCount} ({Math.round(e.leakRate * 100)}%)
              </span>
            ))}
          </div>
        </div>
      )}

      {res.layerGains.length > 0 && (
        <div>
          <div class="ov-subhead">预计本波叠层</div>
          <div class="ov-chip-wrap">
            {res.layerGains.map((g) => (
              <span key={g.id} class="ov-pill-cyan mono">
                {g.name} +{g.avgLayers}
              </span>
            ))}
          </div>
        </div>
      )}

      {res.unitStats.length > 0 && (
        <div>
          <div class="ov-subhead">干员输出 / 阵亡率</div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '5px' }}>
            {res.unitStats.slice(0, 8).map((u) => (
              <div key={u.uid} class="ov-unit-row">
                <span style={{ width: '108px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontWeight: 600 }}>
                  {u.name}{u.elite ? ' ★' : ''}
                </span>
                <div class="ov-progress-track" style={{ flex: 1 }}>
                  <div style={{ width: `${Math.round((u.avgDmg / maxDmg) * 100)}%`, background: 'var(--ak-amber)' }} />
                </div>
                <span class="mono" style={{ width: '104px', textAlign: 'right' }}>{fmtNum(u.avgDmg)} · {Math.round(u.dmgShare * 100)}%</span>
                <span class="mono" style={{ width: '56px', textAlign: 'right', color: u.endDeadRate >= 0.3 ? 'var(--ak-rose)' : '#94a3b8' }}>
                  {u.endDeadRate > 0 ? `亡${Math.round(u.endDeadRate * 100)}%` : `${u.avgKills}杀`}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

function TeamTab({ state, assetsBase }: { state: ViewState; assetsBase: string }) {
  const players = state.players ?? [];
  if (!players.length) {
    return <div class="ov-muted" style={{ padding: '16px 4px', textAlign: 'center' }}>等待全队阵容同步…</div>;
  }

  return (
    <div class="ov-team-grid">
      {players.map((p) => {
        const isSelf = state.mySeat != null && p.seat === state.mySeat;
        const units = p.board.length ? p.board : p.lineup;
        const activeBonds = (p.covenants ?? []).filter((c) => c.active).slice(0, 4);
        const nick = p.profile?.nick || `${p.seat}P`;
        return (
          <div key={p.seat} class={`ov-team-card ${isSelf ? 'is-self' : ''}`}>
            <div class="ov-row" style={{ marginBottom: '5px' }}>
              <span style={{ fontWeight: 700, color: isSelf ? 'var(--ak-amber-soft)' : '#f8fafc' }}>
                {p.seat}P · {nick}{isSelf ? ' (我)' : ''}
              </span>
              <span class="mono" style={{ fontSize: '12px', color: '#cbd5e1' }}>
                HP {p.hp ?? '—'} · 终{p.term ?? '—'}
              </span>
            </div>

            {activeBonds.length > 0 && (
              <div class="ov-chip-wrap" style={{ marginBottom: '6px' }}>
                {activeBonds.map((b) => (
                  <span key={b.id} class="ov-pill-cyan mono" style={{ fontSize: '11px' }}>
                    {b.name}{b.stack && b.stackCount != null ? ` ${b.stackCount}` : ''}
                  </span>
                ))}
              </div>
            )}

            <div class="ov-avatar-grid">
              {units.slice(0, 10).map((u) => (
                <div key={u.id} class={`ov-avatar-cell ${u.star ? 'is-elite' : ''}`} title={`${u.n}${u.standInFor ? `（替补·${u.standInFor}）` : ''}${u.eq.length ? ' · ' + u.eq.join('/') : ''}`}>
                  {u.av ? (
                    <img
                      src={avatarUrl(assetsBase, u.av)}
                      alt={u.n}
                      onError={(e) => {
                        (e.currentTarget as HTMLImageElement).style.display = 'none';
                      }}
                    />
                  ) : null}
                  <span class="ov-avatar-lbl">{u.n.slice(0, 3)}</span>
                </div>
              ))}
              {!units.length && <span class="ov-muted" style={{ fontSize: '11px' }}>暂无上阵快照</span>}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function AttrTab({ state, scope }: { state: ViewState; scope: 'total' | 'round' }) {
  const summary = state.covenantAttribution;
  if (!summary || !summary.bonds.length) {
    return <div class="ov-muted" style={{ padding: '16px 4px', textAlign: 'center' }}>暂无盟约叠层归因记录</div>;
  }

  const bonds = summary.bonds.filter((b) => (scope === 'round' ? b.roundDelta > 0 : b.total > 0));
  if (!bonds.length) {
    return (
      <div class="ov-muted" style={{ padding: '16px 4px', textAlign: 'center' }}>
        {scope === 'round' ? '本回合暂无新增叠层' : '暂无叠层'}
      </div>
    );
  }

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
      {bonds.map((b) => {
        const list = scope === 'round' ? b.roundSources : b.sources;
        const headVal = scope === 'round' ? `+${b.roundDelta}` : `${b.total}层`;
        const maxS = Math.max(1, ...list.map((s) => s.stacks));
        return (
          <div key={b.bondId} class="ov-attr-card">
            <div class="ov-row" style={{ marginBottom: '4px' }}>
              <span style={{ fontWeight: 700, color: 'var(--ak-amber-soft)' }}>{b.name}</span>
              <span class="mono" style={{ fontWeight: 700 }}>{headVal}</span>
            </div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
              {list.slice(0, 6).map((s) => (
                <div key={s.key} class="ov-unit-row" style={{ fontSize: '12px' }}>
                  <span style={{ width: '116px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {s.name}
                  </span>
                  <div class="ov-progress-track" style={{ flex: 1 }}>
                    <div
                      style={{
                        width: `${Math.round((s.stacks / maxS) * 100)}%`,
                        background: s.kind === 'residual' ? '#64748b' : s.kind === 'boss' ? '#fb7185' : '#38bdf8',
                      }}
                    />
                  </div>
                  <span class="mono" style={{ width: '48px', textAlign: 'right' }}>+{s.stacks}</span>
                </div>
              ))}
            </div>
          </div>
        );
      })}
    </div>
  );
}
