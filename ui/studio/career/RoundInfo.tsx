import type { ComponentChildren } from 'preact';
import type { ShopProduct } from '@engine/engine';
import { type Round, type Unit, shopGroups } from './model';
import { BondIcon, Icon } from './Visuals';

// Markup follows stronghold_stats/ui/web/js/lineup.js so match.css applies unchanged.
const base = () => window.api?.assetsBase;
const equip = (name: string) => base() + '/equipment-icons/' + encodeURIComponent(name.replace(/^精锐/, '')) + '.png';
const avatar = (av: string) => base() + '/operator-avatars/' + encodeURIComponent(av) + '.png';

export function Group({ title, children }: { title: string; children?: ComponentChildren }) {
  if (children == null || children === false) return null;
  return (
    <div class="rr-group">
      <div class="rd-group-title">
        <span>{title}</span>
      </div>
      {children}
    </div>
  );
}

function EquipIcon({ name, size = 18 }: { name: string; size?: number }) {
  return <Icon name={name} size={size} src={equip(name)} cls={'gi-item' + (/^精锐/.test(name) ? ' is-elite' : '')} />;
}

export function LineupUnit({ u, compact }: { u: Unit; compact?: boolean }) {
  return (
    <div
      class={'squad-unit lineup-unit' + (u.elite ? ' is-upgraded' : '') + (compact ? ' is-compact' : '')}
      title={u.name + (u.elite ? ' · 精锐' : '') + (u.gear?.length ? '\n装备：' + u.gear.join(' / ') : '')}
    >
      <Icon name={u.name} size={compact ? 34 : 46} src={u.av ? avatar(u.av) : undefined} />
      <div class="squad-unit-name">{u.name}</div>
      {!!u.gear?.length && (
        <div class="squad-equips">
          {u.gear.map((g) => (
            <EquipIcon name={g} />
          ))}
        </div>
      )}
    </div>
  );
}

/** Battle-start board as a plain grid, top row first, like the original review panel. */
export function LineupBoard({ board }: { board: Unit[] }) {
  const placed = board.filter((u) => u.x != null && u.y != null);
  if (!placed.length) return <div class="rr-empty">开战时场上没有干员</div>;
  const rows = placed.map((u) => u.x!),
    cols = placed.map((u) => u.y!);
  const r0 = Math.min(...rows),
    r1 = Math.max(...rows),
    c0 = Math.min(...cols),
    c1 = Math.max(...cols);
  const at = new Map(placed.map((u) => [u.x + ':' + u.y, u]));
  const cells = [];
  for (let r = r1; r >= r0; r--)
    for (let c = c0; c <= c1; c++) {
      const u = at.get(r + ':' + c);
      cells.push(u ? <LineupUnit u={u} /> : <div class="lineup-empty" />);
    }
  return (
    <div class="lineup-board" style={{ gridTemplateColumns: 'repeat(' + (c1 - c0 + 1) + ',72px)' }}>
      {cells}
    </div>
  );
}

export function SpareItems({ r }: { r: Round }) {
  if (!r.state?.beq.length) return null;
  return (
    <Group title="未装备的道具">
      <div class="lineup-spare">
        {r.state.beq.map((item) => (
          <span class={'lineup-item' + (item.gold ? ' is-elite' : '')}>
            <EquipIcon name={item.full} />
            {item.full.replace(/^精锐/, '')}
          </span>
        ))}
      </div>
    </Group>
  );
}

function Product({ item }: { item: ShopProduct }) {
  const name = item.n + (item.standInFor ? ' · 替补 ' + item.standInFor : '');
  const src = item.kind === 'item' ? equip(item.n) : item.av ? avatar(item.av) : undefined;
  return <Icon name={name} size={30} src={src} />;
}

export function Shop({ r }: { r: Round }) {
  const shop = r.source?.shop;
  if (!shop) return null;
  const groups = shopGroups(shop);
  const finance = r.source?.finance;
  const chips: preact.JSX.Element[] = [];
  if (finance?.complete) {
    if (finance.paid) chips.push(<span class="rr-chip">付费刷新 ×{finance.paid}</span>);
    if (finance.free) chips.push(<span class="rr-chip">免费刷新 ×{finance.free}</span>);
    const upgrade = r.expenses?.[3] ?? 0;
    if (upgrade)
      chips.push(
        <span class="rr-chip is-tier">
          升本<small>{upgrade}G</small>
        </span>,
      );
  } else if (shop.refreshes) chips.push(<span class="rr-chip">刷新 ×{shop.refreshes}</span>);
  const taken = new Set(groups.filter((a) => a.kind !== 'sell').map((a) => a.product.chess));
  const seen = [...shop.seen].sort(
    (a, b) =>
      Number(taken.has(b.chess)) - Number(taken.has(a.chess)) ||
      Number(a.kind === 'item') - Number(b.kind === 'item') ||
      (a.chess ?? 0) - (b.chess ?? 0),
  );
  if (!groups.length && !chips.length && !seen.length) return <div class="rr-empty">没有记录到商店操作</div>;
  return (
    <>
      {groups.length > 0 && (
        <div class="rr-ops">
          {groups.map(({ kind, product, count }) => (
            <span class={'rr-op is-' + kind} title={product.n}>
              <Product item={product} />
              <i>{{ buy: '买', pick: '选', sell: '卖' }[kind]}</i>
              {count > 1 && <small>×{count}</small>}
            </span>
          ))}
        </div>
      )}
      {chips.length > 0 && <div class="rr-chips">{chips}</div>}
      {seen.length > 0 && (
        <details class="rr-seen" key={r.number}>
          <summary>本回合刷到的商品</summary>
          <div class="rr-ops">
            {seen.map((item) => (
              <span class={'rr-op ' + (taken.has(item.chess) ? 'is-taken' : 'is-passed')} title={item.n}>
                <Product item={item} />
              </span>
            ))}
          </div>
        </details>
      )}
    </>
  );
}

export function RoundEvents({ r }: { r: Round }) {
  const decisions = r.source?.changes.decisions ?? [];
  const bounty = r.state?.bounty;
  const picks = r.source?.shop.actions.filter((a) => a.kind === 'pick').length ?? 0;
  if (!decisions.length && !bounty && !picks) return null;
  return (
    <>
      {decisions.map((d) => (
        <div class="lineup-line">
          <span class="rr-key">{d.kind}</span>
          <b>{d.pick}</b>
          {!!d.alternatives.length && <small>未选：{d.alternatives.join('、')}</small>}
        </div>
      ))}
      {picks > 0 && (
        <div class="lineup-line">
          <span class="rr-key">碰牌奖励</span>
          <b>{picks} 次</b>
        </div>
      )}
      {bounty && !decisions.some((d) => d.pick === bounty.name.trim()) && (
        <div class="lineup-line">
          <span class="rr-key">生效悬赏</span>
          <b>{bounty.name.trim()}</b>
          {bounty.count > 1 && <small>×{bounty.count}</small>}
        </div>
      )}
    </>
  );
}

export function RoundBonds({ r }: { r: Round }) {
  if (!r.bonds.length) return null;
  return (
    <div class="rr-bonds">
      {r.bonds.map((b) => (
        <span class="rr-bond" title={b.name}>
          <BondIcon bond={b} size={24} stack={false} />
          <b>{b.stack || ''}</b>
          <small>{b.name}</small>
        </span>
      ))}
    </div>
  );
}

function Tile({ label, value, cls = '', title }: { label: string; value: ComponentChildren; cls?: string; title?: string }) {
  const dim = value == null || value === '';
  return (
    <div class={'rr-tile' + (dim ? ' dim' : '') + (cls ? ' ' + cls : '')} title={title}>
      <span>{label}</span>
      <b>{dim ? '—' : value}</b>
    </div>
  );
}

export function RoundNumbers({ r, coop }: { r: Round; coop: boolean }) {
  const opening = r.source?.shop.openingTerm;
  const tier =
    opening != null && r.tier != null && opening !== r.tier ? (
      <>
        {opening}
        <i>→</i>
        {r.tier}
        <em>本</em>
      </>
    ) : r.tier != null ? (
      <>
        {r.tier}
        <em>本</em>
      </>
    ) : null;
  const assistTitle =
    r.cover != null
      ? ['本人漏怪 ' + (r.leaks ?? '—'), '替队友兜住 ' + r.cover, '被兜住 ' + (r.saved ?? '—'), '最终漏怪 ' + (r.through ?? '—')].join(
          ' · ',
        )
      : undefined;
  const hp = r.hp ?? (r.source ? null : r.state?.hp);
  return (
    <div class="rr-tiles">
      <Tile
        label="开场资金"
        value={
          r.gold != null ? (
            <>
              {r.gold}
              <em>G</em>
            </>
          ) : null
        }
      />
      <Tile label="商店等级" value={tier} cls="is-tier" />
      {!r.source?.isBoss && (
        <>
          {coop && !((r.leaks ?? 0) > 0) && (r.cover ?? 0) > 0 ? (
            <Tile label="兜怪" value={r.cover} cls="is-cover" title={assistTitle} />
          ) : (
            <Tile label="漏怪" value={r.leaks} cls={(r.leaks ?? 0) > 0 ? 'is-leak' : ''} title={assistTitle} />
          )}
          <Tile label="扣血" value={r.hpLoss} cls={(r.hpLoss ?? 0) > 0 ? 'is-leak' : ''} />
        </>
      )}
      <Tile
        label="剩余生命"
        value={hp}
        title={r.hp == null && r.state?.hp != null ? '缺少作战结算，开战时生命 ' + r.state.hp : undefined}
      />
    </div>
  );
}
