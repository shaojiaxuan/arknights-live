import { useState } from 'preact/hooks';
import type { MatchReview } from '@engine/review';
import { bannedMembers, BanPoolPanel, hasPagerShop3Access } from '@shared/BanPoolWidgets';
import { type Match, type Round, roundDamage } from './model';
import { bondUrl, BondIcon, Icon, Piece } from './Visuals';

export function MatchConfig({ review }: { review: MatchReview }) {
  const [open, setOpen] = useState(false),
    [option, setOption] = useState(0);
  const pool = review.finalState.banPool;
  if (!pool || !pool.bonds.length) return null;
  const left = new Set(pool.bonds.flatMap((b) => b.survivors.map((u) => u.name))).size;
  const out = new Set(pool.bonds.flatMap((b) => bannedMembers(b, review.banMembers).map((u) => u.name))).size;
  const expandable = left > 0 || !!pool.phoneCombos?.length || !!pool.pagerCombos?.length;
  return (
    <section class="card config-card" id="matchConfig">
      <div class="config-main">
        <div class="card-head">
          <h2>{pool.source === 'battle' ? '被 Ban 盟约' : '赛前预选'}</h2>
        </div>
        <div class="icon-chip-row">
          {pool.bonds.map((b) => (
            <span
              class="icon-chip ban icon-only"
              title={b.survivors.length ? '仍可使用 · ' + b.survivors.map((u) => u.name).join('、') : b.name}
            >
              <Icon name={b.name} size={28} src={bondUrl(b.id)} cls="gi-bond" />
              <span class="icon-chip-cap">{b.name}</span>
            </span>
          ))}
          {expandable && (
            <button
              class="btn-ghost config-toggle"
              aria-expanded={open}
              aria-controls="banDetail"
              title="被 Ban 盟约里剩余与被 Ban 的干员，以及电话机、寻呼模块的必出组合"
              onClick={() => setOpen(!open)}
            >
              {open ? '收起' : '剩 ' + left + ' · Ban ' + out} <span aria-hidden="true">{open ? '▴' : '▾'}</span>
            </button>
          )}
        </div>
      </div>
      {open && expandable && (
        <div class="ban-detail" id="banDetail">
          <BanPoolPanel
            pool={pool}
            members={review.banMembers}
            assetsBase={window.api?.assetsBase ?? ''}
            layout="studio"
            selectedOptionIdx={option}
            onSelectOption={setOption}
            allowPagerShop3={review.rounds.some((r) => hasPagerShop3Access(r.preBattleState))}
          />
        </div>
      )}
    </section>
  );
}

export function Squad({ match, review, list }: { match: Match; review?: MatchReview; list: Round[] }) {
  const [selected, setSelected] = useState<number>();
  const bosses = list.filter((r) => r.source?.isBoss);
  const current = bosses.find((r) => r.number === selected) ?? list.at(-1);
  const report = review && current ? roundDamage(review, current) : null;
  const units = report?.units ?? match.units;
  if (!units.length && !bosses.length) return null;
  const top = Math.max(0, ...units.map((u) => u.damage ?? 0));
  const last = current === list.at(-1);
  const total = report ? report.total : match.demo ? (match.boss15 ?? match.boss14) : null;
  const team = report?.team || match.demoTeam || 0;
  const totalRound = current?.number ?? match.max;
  const share = report ? report.share : total != null && team > 0 ? total / team : null;
  return (
    <section class="card squad-card">
      <div class="card-head">
        <div class="card-title-group">
          <h2>{last || !current ? '最终阵容' : '第 ' + current.number + ' 回合阵容'}</h2>
        </div>
        <div class="squad-head-tags">
          {match.demo && <span class="tag">演示数据</span>}
          {report?.partial && <span class="tag tag-warn">伤害记录不完整</span>}
          {total != null && (
            <span class="tag ok" data-boss-total>
              第 {totalRound} 回合伤害 {Math.round(total).toLocaleString()}
            </span>
          )}
          {total != null && share != null && (
            <span
              class="tag tag-share"
              title={'本方 ' + Math.round(total).toLocaleString() + ' / 全队 ' + Math.round(team).toLocaleString()}
            >
              本方伤害占全队 <b>{(100 * share).toFixed(1)}%</b>
            </span>
          )}
        </div>
      </div>
      <div class="squad-operators">
        {units.map((u) => (
          <Piece unit={u} top={top} size={54} />
        ))}
      </div>
      {report && report.extra.length > 0 && (
        <div class="squad-dmg-extra">
          未对应到干员的伤害：
          {report.extra.map((o) => o.name + ' ' + Math.round(o.damage).toLocaleString()).join('　·　')}
          {report.overReported && '（按逐次上报累计，各项相加会高于游戏结算的总伤害）'}
        </div>
      )}
      {units.some((u) => u.combined) && (
        <div class="squad-dmg-extra">这几名同名干员只有一份合并的伤害记录，合计值只显示一次。</div>
      )}
      <div class="squad-sub-bar">
        {!!current?.bonds.length && (
          <div class="squad-cov-group">
            {current.bonds.map((b, i) => (
              <div class={'squad-cov-item' + (i === 0 && b.stack ? ' is-primary' : '')}>
                <BondIcon bond={b} size={34} />
                <span class="squad-cov-name">{b.name}</span>
              </div>
            ))}
          </div>
        )}
        {!!bosses.length && (
          <div class="squad-boss-row">
            {bosses.map((b, i) => {
              const summary = b.source!.summary;
              const title = summary.bossName || '首领战';
              const switchable = bosses.length > 1;
              return (
                <div
                  class={
                    'boss-pill has-icon' +
                    (i === 1 ? ' secret' : '') +
                    (switchable ? ' is-switch' + (b === current ? ' is-active' : '') : '')
                  }
                  data-boss={b.number}
                  role={switchable ? 'button' : undefined}
                  tabIndex={switchable ? 0 : undefined}
                  title={switchable ? '查看第 ' + b.number + ' 回合伤害' : undefined}
                  onClick={() => switchable && setSelected(b.number)}
                  onKeyDown={(e) => switchable && (e.key === 'Enter' || e.key === ' ') && setSelected(b.number)}
                >
                  <Icon
                    name={title}
                    size={40}
                    cls="gi-boss"
                    src={
                      summary.bossEnemyId
                        ? window.api?.assetsBase + '/enemy-icons/' + encodeURIComponent(summary.bossEnemyId) + '.png'
                        : undefined
                    }
                  />
                  <span class="boss-pill-tag">{i === 1 ? '隐藏首领' : '首领'}</span>
                  <span>{title}</span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
