import { useEffect, useMemo, useState } from 'preact/hooks';
import type { ViewState } from '@shared/types';
import { enemyIconUrl, handleEnemyIconError } from '@shared/enemy-icon';
import { dualBarPct, summarizeMatchAssist } from '@shared/assist-stats';

interface Props {
  assetsBase: string;
  state: ViewState | null;
  onSeekAt: (abs: number) => void;
}

export function AssistancePanel({ assetsBase, state, onSeekAt }: Props) {
  const summary = useMemo(() => summarizeMatchAssist(state, '策略未同步'), [state]);
  const {
    assistList,
    seats: seatStats,
    maxBarVal,
    totalLeaks: totalLeaksAll,
    totalCaught: totalCaughtAll,
    totalCappedLeakHp,
    totalSavedHp,
    totalActualLossHp,
    hasCapDiff,
    mvpRescuer,
    byRound,
  } = summary;

  const [selectedRound, setSelectedRound] = useState<number | null>(null);

  // 若正在协防中，自动聚焦当前协防回合；若已选回合不在列表内则聚焦最近一场
  useEffect(() => {
    if (state?.assistance) {
      setSelectedRound(state.assistance.round);
      return;
    }
    if (!assistList.length) {
      setSelectedRound(null);
      return;
    }
    if (selectedRound == null || !assistList.some((a) => a.round === selectedRound)) {
      setSelectedRound(assistList[assistList.length - 1].round);
    }
  }, [state?.assistance, assistList, selectedRound]);

  const activeAssist = useMemo(() => {
    if (!assistList.length) return null;
    return assistList.find((a) => a.round === selectedRound) ?? assistList[assistList.length - 1];
  }, [assistList, selectedRound]);

  const activeRoundHp = activeAssist ? byRound.get(activeAssist.round) ?? null : null;

  return (
    <div class="st-b1-wrap">
      {/* 1. 整局协防功过双向榜 + 每人策略与策略总血量 */}
      <div class="st-card st-b1-board">
        <div class="st-card-head st-b1-head">
          <span class="st-card-title">整局协防与血量</span>
          <div class="st-b1-head-pills">
            {mvpRescuer && (
              <span
                class="st-pill is-live"
                title={`兜底王：救 ${mvpRescuer.caught} 只，按每回合 ≤10 血封顶保住 ${mvpRescuer.savedHp} 血`}
              >
                兜底王 {mvpRescuer.seat}P{mvpRescuer.isSelf ? '(我)' : ''}
              </span>
            )}
            {totalLeaksAll > 0 && !hasCapDiff && (
              <span
                class="st-pill mono"
                title={`协防兜住 ${totalCaughtAll}/${totalLeaksAll} 只，蓝门实扣 ${totalActualLossHp} 血`}
              >
                兜{totalCaughtAll}/{totalLeaksAll}只
              </span>
            )}
          </div>
        </div>

        {hasCapDiff && seatStats.length > 0 && (
          <div
            class="st-b1-legend mono"
            title={`亮色内条按每回合单人 ≤10 血封顶计：共折漏 ${totalCappedLeakHp} 血、实保 ${totalSavedHp} 血；浅色外条为原怪只数：共漏 ${totalLeaksAll} 只、共救 ${totalCaughtAll} 只`}
          >
            <span class="st-b1-legend-grp">
              <span class="st-b1-swatch is-leak-cap" />
              <span class="is-emph-l">折{totalCappedLeakHp}血</span>
              <span class="is-rule">(≤10/波)</span>
              <span class="st-b1-swatch is-leak-raw" />
              <span>原漏{totalLeaksAll}只</span>
            </span>
            <span class="st-b1-legend-grp">
              <span class="st-b1-swatch is-save-cap" />
              <span class="is-emph-r">保{totalSavedHp}血</span>
              <span class="st-b1-swatch is-save-raw" />
              <span>原救{totalCaughtAll}只</span>
            </span>
          </div>
        )}

        {seatStats.length === 0 ? (
          <div style={{ fontSize: '11.5px', color: 'var(--muted)' }}>暂无全队玩家状态</div>
        ) : (
          <div class="st-b1-seats">
            {seatStats.map((s) => {
              const lBar = dualBarPct(s.leaked, s.cappedLeakHp, maxBarVal, 6);
              const rBar = dualBarPct(s.caught, s.savedHp, maxBarVal, 6);
              const dead = s.hp === 0;
              const damaged = s.hp != null && s.maxHp != null && s.hp < s.maxHp;
              const hpText =
                s.hp != null && s.maxHp != null
                  ? `${s.hp}/${s.maxHp}`
                  : s.maxHp != null
                    ? `满血 ${s.maxHp}`
                    : s.hp != null
                      ? `HP ${s.hp}`
                      : '—';
              const seatTip = [
                `${s.seat}P${s.isSelf ? '(我)' : ''}${s.nick ? ` ${s.nick}` : ''}`,
                s.strategyLabel,
                `原漏 ${s.leaked} 只（封顶折 ${s.cappedLeakHp} 血，协防蓝门实扣 ${s.actualLossHp} 血）`,
                `救场 ${s.caught} 只（实际保血 ${s.savedHp}）`,
              ].join(' · ');

              return (
                <div
                  key={s.seat}
                  class={`st-b1-seat-block ${s.isSelf ? 'is-self' : ''} ${dead ? 'is-dead' : ''}`}
                  title={seatTip}
                >
                  {/* 顶行：座位 + 策略名 + 封顶折血/实保副标 + 当前/策略总血量 */}
                  <div class="st-b1-seat-meta">
                    <div class="st-b1-seat-l">
                      <strong class={`st-b1-seat-tag ${s.isSelf ? 'is-self' : ''}`}>
                        {s.seat}P{s.isSelf ? ' 我' : ''}
                      </strong>
                      <span class="st-b1-strat" title={s.nick ? `${s.nick} · ${s.strategyLabel}` : s.strategyLabel}>
                        {s.strategyLabel}
                      </span>
                    </div>
                    <div class="st-b1-seat-r">
                      {(s.leaked > 0 || s.caught > 0) && (
                        <span class="st-b1-hp-tags mono">
                          {s.leaked > 0 && (
                            <span
                              class={`st-b1-tag-l ${s.cappedLeakHp < s.leaked ? 'is-capped' : ''}`}
                              title={`按每回合 ≤10 血封顶：原漏 ${s.leaked} 只折合 ${s.cappedLeakHp} 血（蓝门实扣 ${s.actualLossHp} 血）`}
                            >
                              折{s.cappedLeakHp}血
                            </span>
                          )}
                          {s.caught > 0 && (
                            <span
                              class={`st-b1-tag-r ${s.savedHp < s.caught ? 'is-capped' : ''}`}
                              title={`按每回合 ≤10 血封顶：兜住 ${s.caught} 只实际保住 ${s.savedHp} 血`}
                            >
                              保{s.savedHp}血
                            </span>
                          )}
                        </span>
                      )}
                      <span
                        class={`st-b1-hp mono ${dead ? 'dead' : damaged ? 'hurt' : 'full'}`}
                        title={`当前生命 / 策略初始总血量（${s.strategyLabel}）`}
                      >
                        ♥ {hpText}
                      </span>
                    </div>
                  </div>

                  {/* 底行：左漏怪双层红条 | 中轴 | 右救场双层绿条 */}
                  <div class="st-b1-bal-row">
                    <span class="st-b1-num-l mono" style={{ color: s.leaked ? 'var(--loss)' : 'var(--muted)' }}>
                      {s.leaked ? `漏${s.leaked}` : '0'}
                    </span>
                    <div class="st-b1-track-l">
                      {lBar.outer > 0 && (
                        <div class="st-b1-fill-l-raw" style={{ width: `${lBar.outer.toFixed(1)}%` }} />
                      )}
                      {lBar.inner > 0 && (
                        <div
                          class={`st-b1-fill-l ${lBar.hasOverflow ? 'has-over' : ''}`}
                          style={{ width: `${lBar.inner.toFixed(1)}%` }}
                        />
                      )}
                    </div>
                    <div class="st-b1-axis" />
                    <div class="st-b1-track-r">
                      {rBar.outer > 0 && (
                        <div class="st-b1-fill-r-raw" style={{ width: `${rBar.outer.toFixed(1)}%` }} />
                      )}
                      {rBar.inner > 0 && (
                        <div
                          class={`st-b1-fill-r ${rBar.hasOverflow ? 'has-over' : ''}`}
                          style={{ width: `${rBar.inner.toFixed(1)}%` }}
                        />
                      )}
                    </div>
                    <span class="st-b1-num-r mono" style={{ color: s.caught ? 'var(--win)' : 'var(--muted)' }}>
                      {s.caught ? `救${s.caught}` : '0'}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* 2. 单回合三段式战线接力图 */}
      <div class="st-card st-b1-relay-card">
        <div class="st-card-head st-b1-head">
          <span class="st-card-title">单回合接力图</span>
          {activeAssist && (
            <div class="st-b1-head-pills">
              <span
                class={`st-pill ${
                  activeAssist.status === 'live'
                    ? 'is-cyan'
                    : activeAssist.leaked > 0 || activeAssist.timeout > 0
                      ? 'is-err'
                      : 'is-live'
                }`}
              >
                R{activeAssist.round}·兜{activeAssist.caught}/{activeAssist.total}只
              </span>
              {activeRoundHp?.hasCapDiff && (
                activeAssist.status === 'live' && activeAssist.pending > 0 ? (
                  <span
                    class="st-pill mono is-cyan"
                    title={`进行中：按每名漏怪者 ≤10 血封顶，当前已保住 ${activeRoundHp.savedHp} 血`}
                  >
                    已保{activeRoundHp.savedHp}血
                  </span>
                ) : activeRoundHp.actualLossHp === 0 ? (
                  <span
                    class="st-pill mono is-cyan"
                    title={`本回合按每名漏怪者 ≤10 血封顶：折漏 ${activeRoundHp.cappedLeakHp} 血，全部保住`}
                  >
                    全保{activeRoundHp.savedHp}血
                  </span>
                ) : (
                  <span
                    class="st-pill mono st-b1-outcome-pill"
                    title={`本回合按每名漏怪者 ≤10 血封顶：折漏 ${activeRoundHp.cappedLeakHp} 血 = 保住 ${activeRoundHp.savedHp} 血 + 蓝门实扣 ${activeRoundHp.actualLossHp} 血`}
                  >
                    <span class="is-save">保{activeRoundHp.savedHp}血</span>
                    <span class="is-sep">·</span>
                    <span class="is-loss">扣{activeRoundHp.actualLossHp}血</span>
                  </span>
                )
              )}
              {activeAssist.startedAt != null && (
                <button
                  class="st-link"
                  onClick={() => onSeekAt(activeAssist.startedAt!)}
                  title="跳转到该回合协防开始时刻"
                >
                  跳转 ↗
                </button>
              )}
            </div>
          )}
        </div>

        {assistList.length === 0 || !activeAssist ? (
          <div style={{ fontSize: '11.5px', color: 'var(--muted)', padding: '10px 0', textAlign: 'center' }}>
            当前进度尚未触发协防（队友漏怪时自动生成接力图）
          </div>
        ) : (
          <>
            {/* 协防回合快速切换 */}
            <div class="st-row-wrap" style={{ gap: '4px' }}>
              {assistList.map((a) => {
                const isLive = a.status === 'live';
                const hasLeak = a.leaked > 0 || a.timeout > 0;
                const rhp = byRound.get(a.round);
                const chipTip = rhp
                  ? `R${a.round} 协防：共 ${a.total} 只（折 ${rhp.cappedLeakHp} 血），兜住 ${a.caught}（保 ${rhp.savedHp} 血），蓝门实扣 ${rhp.actualLossHp} 血`
                  : `R${a.round} 协防：共 ${a.total} 只，兜住 ${a.caught}，蓝门漏 ${a.leaked}`;
                return (
                  <button
                    key={a.round}
                    class={`st-r-chip ${activeAssist.round === a.round ? 'active' : ''}`}
                    onClick={() => setSelectedRound(a.round)}
                    title={chipTip}
                  >
                    R{a.round}
                    {isLive ? ' ●' : hasLeak ? ' ⚠' : ''}
                  </button>
                );
              })}
            </div>

            {/* 三段接力流：左(漏怪源) -> 中(前场/后场兜底干员) -> 右(蓝门结局) */}
            {(() => {
              const leakers = activeAssist.players.filter((p) => p.leaks > 0);
              const leakedBlueEnemies = leakers.flatMap((p) =>
                p.enemies.filter((e) => e.leaked > 0 || e.timeout > 0),
              );
              const rawGateCount = activeAssist.leaked + activeAssist.timeout;
              const gateLossHp = activeRoundHp?.actualLossHp ?? Math.min(10, rawGateCount);
              const gateSubText =
                activeAssist.leaked > 0 && activeAssist.timeout > 0
                  ? `漏${activeAssist.leaked}·超${activeAssist.timeout}`
                  : activeAssist.timeout > 0
                    ? `超时 ${activeAssist.timeout}只`
                    : `蓝门 ${activeAssist.leaked}只`;

              return (
                <div class="st-b1-relay-grid">
                  {/* 左列：漏怪方 + 怪物图标 */}
                  <div class="st-b1-col">
                    {leakers.length === 0 ? (
                      <div class="st-b1-node idle">
                        <span style={{ fontSize: '10.5px', color: 'var(--muted)' }}>漏怪源待同步</span>
                      </div>
                    ) : (
                      leakers.map((l) => {
                        const isSelf = state?.mySeat === l.seat;
                        const lp = activeRoundHp?.byLeaker.get(l.seat);
                        const isCapped = Boolean(lp && lp.cappedLeakHp < lp.rawLeaks);
                        return (
                          <div key={l.seat} class="st-b1-node leaker">
                            <div class="st-row">
                              <strong style={{ fontSize: '11px', color: isSelf ? 'var(--accent)' : 'var(--loss)' }}>
                                {l.seat}P{isSelf ? '(我)' : ''}
                              </strong>
                              <span class="st-b1-node-stat mono">
                                <span style={{ color: 'var(--loss)', fontWeight: 800 }}>漏 {l.leaks}</span>
                                {isCapped && (
                                  <span
                                    class="st-b1-cap-mini is-leak"
                                    title={`单回合最多扣 10 血：原漏 ${l.leaks} 只折合 ${lp!.cappedLeakHp} 血`}
                                  >
                                    折{lp!.cappedLeakHp}血
                                  </span>
                                )}
                              </span>
                            </div>
                            <div class="st-row-wrap" style={{ gap: '3px' }}>
                              {l.enemies.map((e, idx) => (
                                <span
                                  key={`${e.enemyId}-${idx}`}
                                  class="st-ico-chip"
                                  title={`${e.enemyName} ×${e.total}（兜住 ${e.caught}${e.leaked ? ` / 蓝门 ${e.leaked}` : ''}${e.timeout ? ` / 超时 ${e.timeout}` : ''}）`}
                                >
                                  {e.enemyId ? (
                                    <img
                                      src={enemyIconUrl(assetsBase, e.enemyId)}
                                      alt={e.enemyName}
                                      onError={(ev) =>
                                        handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, e.enemyId)
                                      }
                                    />
                                  ) : null}
                                  <span>×{e.total}</span>
                                </span>
                              ))}
                            </div>
                          </div>
                        );
                      })
                    )}
                  </div>

                  <div class="st-b1-arrow">→</div>

                  {/* 中列：前场 -> 后场兜底防线 + 救场干员头像 */}
                  <div class="st-b1-col">
                    {activeAssist.defenders.length === 0 ? (
                      <div class="st-b1-node idle">
                        <span style={{ fontSize: '10.5px', color: 'var(--muted)' }}>等待防线同步</span>
                      </div>
                    ) : (
                      activeAssist.defenders.map((d) => {
                        const isSelf = state?.mySeat === d.seat;
                        const roleLbl =
                          d.role === 'front' ? '前场' : d.role === 'back' ? '后场' : d.role === 'solo' ? '单防' : '兜底';
                        const defSaved = activeRoundHp?.savedHpByDefender.get(d.seat) ?? d.caught;
                        const showDefCap = d.caught > 0 && defSaved < d.caught;
                        return (
                          <div
                            key={`${d.seat}-${d.role}`}
                            class={`st-b1-node ${d.role === 'back' ? 'back' : 'front'} ${d.caught === 0 ? 'idle' : ''}`}
                          >
                            <div class="st-row">
                              <strong
                                style={{
                                  fontSize: '11px',
                                  color: d.role === 'back' ? 'var(--refresh)' : 'var(--cover)',
                                }}
                              >
                                {roleLbl} {d.seat}P{isSelf ? '(我)' : ''}
                              </strong>
                              <span class="st-b1-node-stat mono">
                                <span
                                  style={{
                                    color: d.caught ? 'var(--win)' : 'var(--muted)',
                                    fontWeight: 800,
                                  }}
                                >
                                  {d.caught ? `兜 ${d.caught}` : '未接敌'}
                                </span>
                                {showDefCap && (
                                  <span
                                    class={`st-b1-cap-mini is-save ${defSaved === 0 ? 'is-zero' : ''}`}
                                    title={`兜住 ${d.caught} 只，按单回合 ≤10 血封顶实际保住 ${defSaved} 血`}
                                  >
                                    保{defSaved}血
                                  </span>
                                )}
                              </span>
                            </div>
                            {d.killsByOperator.length > 0 && (
                              <div class="st-row-wrap" style={{ gap: '3px' }}>
                                {d.killsByOperator.map((op, i) => (
                                  <span
                                    key={`${op.entityId ?? op.name}-${i}`}
                                    class={`st-ico-chip ${op.elite ? 'elite' : ''}`}
                                    title={`${op.name}${op.elite ? '★' : ''}${op.standInFor ? `（替补·${op.standInFor}）` : ''} 击杀 ${op.count} 只`}
                                  >
                                    {op.av ? (
                                      <img src={`${assetsBase}/operator-avatars/${op.av}.png`} alt={op.name} />
                                    ) : (
                                      <span style={{ paddingLeft: '3px' }}>{op.name.slice(0, 2)}</span>
                                    )}
                                    <span>×{op.count}</span>
                                  </span>
                                ))}
                              </div>
                            )}
                          </div>
                        );
                      })
                    )}
                  </div>

                  <div class="st-b1-arrow">→</div>

                  {/* 右列：蓝门结局（单人封顶 -10 实扣血 + 原蓝门/超时只数） */}
                  {activeAssist.status === 'live' && activeAssist.pending > 0 ? (
                    <div class="st-b1-node gate-live">
                      <strong class="mono" style={{ fontSize: '12px', color: 'var(--cover)' }}>
                        余 {activeAssist.pending}
                      </strong>
                      <span style={{ fontSize: '9.5px', color: 'var(--cover)' }}>接敌中</span>
                    </div>
                  ) : activeAssist.leaked === 0 && activeAssist.timeout === 0 ? (
                    <div class="st-b1-node gate-ok">
                      <strong class="mono" style={{ fontSize: '13px', color: 'var(--win)' }}>
                        0 漏
                      </strong>
                      <span style={{ fontSize: '9.5px', color: 'var(--win)' }}>全兜住</span>
                    </div>
                  ) : (
                    <div
                      class="st-b1-node gate-leak"
                      title={`本回合蓝门/超时共 ${rawGateCount} 只，按单人每回合 ≤10 封顶实际扣血 -${gateLossHp}`}
                    >
                      <strong class="mono" style={{ fontSize: '12px', color: 'var(--loss)' }}>
                        -{gateLossHp} 血
                      </strong>
                      <span class="mono st-b1-gate-sub">{gateSubText}</span>
                      {leakedBlueEnemies.length > 0 && (
                        <div class="st-row-wrap" style={{ justifyContent: 'center', gap: '2px' }}>
                          {leakedBlueEnemies.slice(0, 4).map((e, i) => (
                            <img
                              key={`${e.enemyId}-${i}`}
                              src={enemyIconUrl(assetsBase, e.enemyId)}
                              alt={e.enemyName}
                              title={`${e.enemyName} 漏 ${e.leaked || e.timeout}`}
                              style={{ width: '18px', height: '18px', borderRadius: '3px', objectFit: 'cover' }}
                              onError={(ev) =>
                                handleEnemyIconError(ev.currentTarget as HTMLImageElement, assetsBase, e.enemyId)
                              }
                            />
                          ))}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              );
            })()}
          </>
        )}
      </div>
    </div>
  );
}
