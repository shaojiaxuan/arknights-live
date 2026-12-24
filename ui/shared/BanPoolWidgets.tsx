import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { BanBondView, BanPagerComboView, BanPhoneComboView, BanPoolView, BanSurvivorView, ViewState } from './types';
import './ban-pool-widgets.css';

const ROMAN: Record<number, string> = { 1: 'I', 2: 'II', 3: 'III', 4: 'IV', 5: 'V', 6: 'VI' };

const TIER_COLORS: Record<number, { border: string; bg: string; fg: string }> = {
  6: { border: '#f59e0b', bg: 'rgba(245,158,11,0.28)', fg: '#fde68a' },
  5: { border: '#fbbf24', bg: 'rgba(251,191,36,0.20)', fg: '#fef08a' },
  4: { border: '#a78bfa', bg: 'rgba(167,139,250,0.22)', fg: '#ddd6fe' },
  3: { border: '#38bdf8', bg: 'rgba(56,189,248,0.20)', fg: '#bae6fd' },
  2: { border: '#34d399', bg: 'rgba(52,211,153,0.18)', fg: '#a7f3d0' },
  1: { border: '#94a3b8', bg: 'rgba(148,163,184,0.18)', fg: '#e2e8f0' },
};

function shortOpName(name: string, size: 'xs' | 'sm' | 'lg'): string {
  if (name === 'Miss.Christine') return size === 'lg' ? 'Miss.Christine' : 'Miss.C';
  const clean = name.replace(/·/g, '');
  if (size === 'xs') return Array.from(clean).slice(0, 3).join('');
  if (size === 'sm') return Array.from(clean).slice(0, 4).join('');
  return Array.from(name).slice(0, 6).join('');
}

export function BanCovIcon({
  id,
  name,
  assetsBase,
  size = 16,
  color = '#fecdd3',
}: {
  id: string;
  name: string;
  assetsBase: string;
  size?: number;
  color?: string;
}) {
  const [failed, setFailed] = useState(false);
  const url = `${assetsBase}/covenant-icons/${encodeURIComponent(id)}.png`;
  if (failed) {
    return (
      <span class="bp-cov-fb" style={{ width: `${size}px`, height: `${size}px`, color }}>
        {Array.from(name).slice(0, 1).join('')}
      </span>
    );
  }
  return (
    <>
      <img
        src={url}
        alt=""
        style={{ position: 'absolute', width: '1px', height: '1px', opacity: 0, pointerEvents: 'none' }}
        onError={() => setFailed(true)}
      />
      <span
        class="bp-cov-ico"
        style={{
          width: `${size}px`,
          height: `${size}px`,
          color,
          WebkitMaskImage: `url('${url}')`,
          maskImage: `url('${url}')`,
        } as Record<string, string>}
      />
    </>
  );
}

export function BanOpCard({
  op,
  assetsBase,
  size = 'sm',
  disableTooltips = false,
  banned = false,
}: {
  op: BanSurvivorView;
  assetsBase: string;
  size?: 'xs' | 'sm' | 'lg';
  disableTooltips?: boolean;
  banned?: boolean;
}) {
  const t = TIER_COLORS[op.tier] ?? TIER_COLORS[1];
  const avUrl = op.av ? `${assetsBase}/operator-avatars/${encodeURIComponent(op.av)}.png` : '';
  const tip = disableTooltips
    ? undefined
    : `${op.tier}阶 · ${op.name}（${op.allBonds.join(' / ')}）${op.keepBonds.length ? `\n未Ban关联：${op.keepBonds.join('、')}` : ''}${banned ? '\n本局已 Ban' : ''}`;

  return (
    <div class={`bp-op sz-${size}${banned ? ' is-banned' : ''}`} style={{ '--tier-border': t.border } as Record<string, string>} title={tip}>
      <div class="bp-op-av">
        {avUrl ? (
          <img
            src={avUrl}
            alt={op.name}
            draggable={false}
            onError={(e) => {
              (e.currentTarget as HTMLImageElement).style.display = 'none';
            }}
          />
        ) : null}
        <span class="bp-op-tier mono" style={{ background: t.bg, color: t.fg, borderColor: t.border }}>
          {ROMAN[op.tier] ?? String(op.tier)}
        </span>
      </div>
      <div class="bp-op-nm">{shortOpName(op.name, size)}</div>
    </div>
  );
}

/** 该盟约本局被 Ban 的干员：全部成员减去剩余干员。 */
export function bannedMembers(bond: BanBondView, members?: Record<string, BanSurvivorView[]>): BanSurvivorView[] {
  const alive = new Set(bond.survivors.map((op) => op.name));
  return (members?.[bond.id] ?? []).filter((op) => !alive.has(op.name));
}

function BanBondRow({
  bond,
  banned = [],
  assetsBase,
  size,
  isStudio,
  spanFull = false,
  disableTooltips = false,
}: {
  bond: BanBondView;
  banned?: BanSurvivorView[];
  assetsBase: string;
  size: 'sm' | 'lg';
  isStudio: boolean;
  spanFull?: boolean;
  disableTooltips?: boolean;
}) {
  const cnt = bond.survivors.length;
  const icoColor = bond.isCore ? '#fbbf24' : '#7dd3fc';
  const isDense = !isStudio && !spanFull && cnt >= 11;

  return (
    <div class={`bp-row ${bond.isCore ? 'is-core' : ''} ${isStudio ? 'is-studio' : ''} ${spanFull ? 'span-full' : ''} ${isDense ? 'is-dense' : ''}`.trim()}>
      <div class="bp-row-left">
        <div class="bp-row-title">
          <BanCovIcon id={bond.id} name={bond.name} assetsBase={assetsBase} size={isStudio ? 20 : 17} color={icoColor} />
          <span class="bp-bond-nm">{bond.name}</span>
        </div>
        <div class="bp-row-meta">
          <span class="mono bp-cnt">
            剩 <b>{cnt}</b>/{bond.total}
          </span>
        </div>
      </div>
      <div class="bp-ops-strip">
        {bond.survivors.map((op) => (
          <BanOpCard
            key={`${bond.id}-${op.name}`}
            op={op}
            assetsBase={assetsBase}
            size={size}
            disableTooltips={disableTooltips}
          />
        ))}
        {banned.map((op) => (
          <BanOpCard
            key={`${bond.id}-ban-${op.name}`}
            op={op}
            assetsBase={assetsBase}
            size={size}
            disableTooltips={disableTooltips}
            banned
          />
        ))}
      </div>
    </div>
  );
}

/** 杰西卡策略（集结指示）或备战席已持有寻呼模块时，额外放开 3 本寻呼必出提示。 */
export function hasPagerShop3Access(state: Pick<ViewState, 'command' | 'beq'> | null | undefined): boolean {
  if (!state) return false;
  const cmd = state.command;
  if (cmd && (cmd.id === 'aceffect_band_18' || cmd.band === '杰西卡' || cmd.name === '集结指示')) return true;
  return Boolean(state.beq?.some((it) => it.full === '寻呼模块' || it.n === '寻呼模块'));
}

/** 传入 `assetsBase` 时用游戏内道具图标，否则沿用字符图标。 */
function RecruitIcon({ item, fallback, assetsBase }: { item: string; fallback: string; assetsBase?: string }) {
  const [failed, setFailed] = useState(false);
  if (!assetsBase || failed) return <>{fallback} </>;
  return (
    <img
      class="bp-recruit-ico"
      src={`${assetsBase}/equipment-icons/${encodeURIComponent(item)}.png`}
      alt=""
      title={item}
      draggable={false}
      onError={() => setFailed(true)}
    />
  );
}

function PhoneCombos({ combos, level, owned, action, inline = false, assetsBase }: {
  assetsBase?: string;
  combos?: BanPhoneComboView[];
  level?: number;
  owned?: ReadonlySet<string>;
  action?: ComponentChildren;
  inline?: boolean;
}) {
  const visible = level == null ? combos : combos?.filter(c => c.shops.includes(level));
  if (!visible?.length) return null;
  const content = (
    <>
      <strong class="bp-recruit-lbl">
        <span>
          <RecruitIcon item="简易通讯机" fallback="📞" assetsBase={assetsBase} />
          {level == null ? '电话机必出' : `${level}本电话`}
        </span>
        {action}
      </strong>
      {visible.map(c => (
        <span
          key={`phone-${c.carrier}-${c.target}`}
          class={`bp-phone ${c.isSelf ? 'is-self' : ''} ${owned?.has(c.carrier) ? 'is-owned' : ''}`.trim()}
        >
          {level == null && <b>{c.minShop === c.maxShop ? c.minShop : `${c.minShop}-${c.maxShop}`}本</b>}
          {c.carrier} → <span style={{ color: TIER_COLORS[c.targetTier]?.fg }}>{c.target}</span>
        </span>
      ))}
    </>
  );
  return inline ? content : <div class="bp-phones">{content}</div>;
}

function PagerCombos({ combos, level, owned, allowShop3 = false, action, inline = false, assetsBase }: {
  assetsBase?: string;
  combos?: BanPagerComboView[];
  level?: number;
  owned?: ReadonlySet<string>;
  allowShop3?: boolean;
  action?: ComponentChildren;
  inline?: boolean;
}) {
  const minAllowed = allowShop3 ? 3 : 4;
  if (level != null && level < minAllowed) return null;
  const visible = (combos ?? [])
    .map(c => {
      const shops = level == null ? c.shops.filter(s => s >= minAllowed) : (c.shops.includes(level) ? [level] : []);
      return shops.length ? { combo: c, minShop: shops[0], maxShop: shops[shops.length - 1] } : null;
    })
    .filter((x): x is { combo: BanPagerComboView; minShop: number; maxShop: number } => x !== null);
  if (!visible.length) return null;
  const content = (
    <>
      <strong class="bp-recruit-lbl is-pager">
        <span>
          <RecruitIcon item="寻呼模块" fallback="📟" assetsBase={assetsBase} />
          {level == null ? '寻呼必出' : `${level}本寻呼`}
        </span>
        {action}
      </strong>
      {visible.map(({ combo: c, minShop, maxShop }) => (
        <span
          key={`pager-${c.carrier}-${c.target}`}
          class={`bp-phone ${c.isSelf ? 'is-self' : ''} ${owned?.has(c.carrier) ? 'is-owned' : ''}`.trim()}
        >
          {level == null && <b>{minShop === maxShop ? minShop : `${minShop}-${maxShop}`}本</b>}
          {c.carrier} → <span style={{ color: TIER_COLORS[c.targetTier]?.fg }}>{c.target}</span>
        </span>
      ))}
    </>
  );
  return inline ? content : <div class="bp-phones is-pager">{content}</div>;
}

/**
 * 完整版「本局 Ban 位 · 剩余可用干员」面板（按低本到高本 1→6 阶升序）：
 * - `layout="overlay"`：赛前左下紧凑双列版（覆盖被动附加盟约区，无滚动条）
 * - `layout="studio"`：主控窗复盘宽幅版；传入 `members` 时在剩余干员后追加变灰的被 Ban 干员
 */
export function BanPoolPanel({
  pool,
  members,
  assetsBase,
  layout,
  selectedOptionIdx = 0,
  onSelectOption,
  headerRight,
  allowPagerShop3 = false,
  disableTooltips = false,
}: {
  pool: BanPoolView;
  members?: Record<string, BanSurvivorView[]>;
  assetsBase: string;
  layout: 'overlay' | 'studio';
  selectedOptionIdx?: number;
  onSelectOption?: (idx: number) => void;
  headerRight?: ComponentChildren;
  allowPagerShop3?: boolean;
  disableTooltips?: boolean;
}) {
  const options = pool.options?.length
    ? pool.options
    : [{ index: 0, label: '本局', bonds: pool.bonds, phoneCombos: pool.phoneCombos, pagerCombos: pool.pagerCombos }];
  const safeIdx = selectedOptionIdx >= 0 && selectedOptionIdx < options.length ? selectedOptionIdx : 0;
  const activeBonds = options[safeIdx]?.bonds ?? pool.bonds;

  const fullBanned = activeBonds.filter((b) => b.survivors.length === 0);
  const coreRem = activeBonds.filter((b) => b.isCore && b.survivors.length > 0);
  const subRem = activeBonds.filter((b) => !b.isCore && b.survivors.length > 0);

  if (layout === 'overlay') {
    const orderedRows = [...coreRem, ...subRem];
    return (
      <div>
        <div class="ov-ban-head">
          <div class="ov-ban-head-l">
            <span class="ov-title" style={{ color: '#fff' }}>
              被 Ban 盟约 · 剩余可用干员
            </span>
            {fullBanned.length > 0 && (
              <>
                <span class="bp-full-lbl" style={{ marginLeft: '3px' }}>
                  全禁(0人):
                </span>
                <div class="bp-full-chips">
                  {fullBanned.map((b) => (
                    <span key={b.id} class="bp-full-chip">
                      <BanCovIcon id={b.id} name={b.name} assetsBase={assetsBase} size={13} color="#fda4af" />
                      <span>{b.name}</span>
                    </span>
                  ))}
                </div>
              </>
            )}
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexShrink: 0 }}>
            {options.length > 1 && onSelectOption && (
              <div
                class="bp-seg-toggle"
                data-direct-click="1"
                title={disableTooltips ? undefined : '单人模式可预览左/右两组核心盟约对应的剩余干员'}
              >
                {options.map((opt, idx) => (
                  <button
                    key={opt.index}
                    type="button"
                    class={`bp-seg-btn ${safeIdx === idx ? 'on' : ''}`}
                    data-direct-click="1"
                    onClick={() => onSelectOption(idx)}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            )}
            {headerRight}
          </div>
        </div>

        <div class="bp-overlay-grid">
          {orderedRows.map((bond, idx) => {
            const isLastOdd = orderedRows.length % 2 === 1 && idx === orderedRows.length - 1;
            return (
              <BanBondRow
                key={bond.id}
                bond={bond}
                assetsBase={assetsBase}
                size="sm"
                isStudio={false}
                spanFull={isLastOdd}
                disableTooltips={disableTooltips}
              />
            );
          })}
        </div>
        {(() => {
          const optPhones = options[safeIdx]?.phoneCombos ?? pool.phoneCombos;
          const optPagers = options[safeIdx]?.pagerCombos ?? pool.pagerCombos;
          const minPagerShop = allowPagerShop3 ? 3 : 4;
          const hasAny = Boolean(optPhones?.length || optPagers?.some(c => c.shops.some(s => s >= minPagerShop)));
          if (!hasAny) return null;
          return (
            <div class="bp-phones bp-recruit-bar">
              <PhoneCombos combos={optPhones} inline />
              <PagerCombos combos={optPagers} allowShop3={allowPagerShop3} inline />
            </div>
          );
        })()}
      </div>
    );
  }

  return (
    <div>
      {options.length > 1 && onSelectOption && (
        <div style={{ display: 'flex', justifyContent: 'flex-end', marginBottom: '8px' }}>
          <div class="bp-seg-toggle">
            {options.map((opt, idx) => (
              <button
                key={opt.index}
                type="button"
                class={`bp-seg-btn ${safeIdx === idx ? 'on' : ''}`}
                onClick={() => onSelectOption(idx)}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>
      )}

      {fullBanned.length > 0 && (
        <div class="bp-full-bar">
          <span class="bp-full-lbl">全禁核心 (0人)</span>
          <div class="bp-full-chips">
            {fullBanned.map((b) => (
              <span
                key={b.id}
                class="bp-full-chip"
                title={members ? `已 Ban：${bannedMembers(b, members).map((op) => op.name).join('、')}` : undefined}
              >
                <BanCovIcon id={b.id} name={b.name} assetsBase={assetsBase} size={14} color="#fda4af" />
                <span>{b.name}</span>
              </span>
            ))}
          </div>
        </div>
      )}

      {coreRem.length > 0 && (
        <>
          <div class="bp-sec-lbl">被 Ban 核心 · 双阵营残余</div>
          <div class={coreRem.length >= 2 && !members ? 'bp-studio-core-grid' : 'bp-studio-list'}>
            {coreRem.map((b) => (
              <BanBondRow key={b.id} bond={b} banned={bannedMembers(b, members)} assetsBase={assetsBase} size="lg" isStudio={true} />
            ))}
          </div>
        </>
      )}

      {subRem.length > 0 && (
        <>
          <div class="bp-sec-lbl">被 Ban 特质</div>
          <div class="bp-studio-list">
            {subRem.map((b) => (
              <BanBondRow key={b.id} bond={b} banned={bannedMembers(b, members)} assetsBase={assetsBase} size="lg" isStudio={true} />
            ))}
          </div>
        </>
      )}
      <PhoneCombos combos={options[safeIdx]?.phoneCombos ?? pool.phoneCombos} assetsBase={assetsBase} />
      <PagerCombos
        combos={options[safeIdx]?.pagerCombos ?? pool.pagerCombos}
        allowShop3={allowPagerShop3}
        assetsBase={assetsBase}
      />
    </div>
  );
}

/** 全屏顶栏悬停单个 Ban 胶囊时，在左侧轻飘出的单盟约剩余干员浮卡（无遮挡大窗）。 */
export function BanSinglePopover({
  bond,
  assetsBase,
  onMouseEnter,
  onMouseLeave,
}: {
  bond: BanBondView;
  assetsBase: string;
  onMouseEnter?: () => void;
  onMouseLeave?: () => void;
}) {
  const cnt = bond.survivors.length;
  const icoColor = bond.isCore ? '#fbbf24' : '#7dd3fc';

  return (
    <div
      class="bp-popover"
      data-interactive-surface="1"
      data-top-drawer-zone="1"
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
    >
      <div class="bp-popover-head">
        <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
          <BanCovIcon id={bond.id} name={bond.name} assetsBase={assetsBase} size={17} color={icoColor} />
          <strong style={{ fontSize: '13px' }}>
            {bond.name} · 剩余 {cnt}/{bond.total} 人
          </strong>
        </div>
      </div>
      <div class="bp-ops-strip">
        {bond.survivors.map((op) => (
          <BanOpCard
            key={`${bond.id}-${op.name}`}
            op={op}
            assetsBase={assetsBase}
            size="sm"
            disableTooltips={true}
          />
        ))}
      </div>
    </div>
  );
}

/**
 * 战中极简版 Ban 位胶囊块（内嵌于 FullscreenTopBar 与窗口化 Rail）：
 * - 默认显示核心 5 + 特质 5 共 10 个紧凑胶囊（带剩余人数）；
 * - `mode="hover-popover"`（顶栏）：悬停/点击胶囊通知父组件在左侧轻飘出单盟约卡片；
 * - `mode="inline-expand"`（窄侧栏）：点击胶囊在块内极简展开该盟约的 1→6 阶小头像。
 */
export function InlineBanChipsWidget({
  pool,
  assetsBase,
  mode,
  activeBondId,
  onSelectBond,
  shopLevel,
  ownedNames,
  allowPagerShop3 = false,
  disableTooltips = false,
}: {
  pool: BanPoolView | null;
  assetsBase: string;
  mode: 'hover-popover' | 'inline-expand';
  shopLevel?: number | null;
  ownedNames?: ReadonlySet<string>;
  allowPagerShop3?: boolean;
  activeBondId?: string | null;
  onSelectBond?: (bond: BanBondView | null) => void;
  disableTooltips?: boolean;
}) {
  const [inlineBondId, setInlineBondId] = useState<string | null>(null);
  const [showAllRecruit, setShowAllRecruit] = useState(false);
  // IPC 每帧反序列化都会生成新的 pool 对象引用，必须按内容签名去重，避免刚展开就被下一帧复位
  const poolSig = pool
    ? `${pool.source}:${pool.bonds.map((b) => `${b.id}=${b.survivors.length}`).join(',')}`
    : '';
  useEffect(() => {
    setShowAllRecruit(false);
  }, [poolSig]);
  if (!pool || !pool.bonds.length) return null;

  const core = pool.bonds.filter((b) => b.isCore);
  const sub = pool.bonds.filter((b) => !b.isCore);
  const curId = mode === 'inline-expand' ? inlineBondId : (activeBondId ?? null);
  const inlineBond = mode === 'inline-expand' && inlineBondId
    ? pool.bonds.find((b) => b.id === inlineBondId) ?? null
    : null;

  const minPagerShop = allowPagerShop3 ? 3 : 4;
  const allPhones = pool.phoneCombos ?? [];
  const allPagers = (pool.pagerCombos ?? []).filter((c) => c.shops.some((s) => s >= minPagerShop));
  const curPhones = shopLevel != null ? allPhones.filter((c) => c.shops.includes(shopLevel)) : [];
  const curPagers = shopLevel != null && shopLevel >= minPagerShop
    ? allPagers.filter((c) => c.shops.includes(shopLevel))
    : [];
  const totalAllRecruit = allPhones.length + allPagers.length;
  const totalCurRecruit = curPhones.length + curPagers.length;
  const hasMoreRecruit = totalAllRecruit > totalCurRecruit;
  const recruitToggleBtn = hasMoreRecruit || showAllRecruit ? (
    <button
      type="button"
      class={`bp-recruit-toggle ${showAllRecruit ? 'is-open' : ''}`}
      data-direct-click="1"
      title={disableTooltips ? undefined : showAllRecruit ? '收起为当前本数' : '展开全部本数'}
      onClick={() => setShowAllRecruit((prev) => !prev)}
    >
      {showAllRecruit ? '−' : '+'}
    </button>
  ) : null;

  const renderPill = (b: BanBondView) => {
    const cnt = b.survivors.length;
    const zero = cnt === 0;
    const isAct = curId === b.id;
    const icoColor = zero ? '#fda4af' : b.isCore ? '#fde68a' : '#7dd3fc';
    const cls = [
      'bp-mini-pill',
      zero ? 'is-zero' : b.isCore ? 'is-core-rem' : '',
      isAct ? 'is-active' : '',
    ]
      .filter(Boolean)
      .join(' ');

    return (
      <button
        key={b.id}
        type="button"
        class={cls}
        data-direct-click="1"
        title={
          disableTooltips
            ? undefined
            : zero
              ? `${b.name}：本局全禁（剩 0 人）`
              : `${b.name}：剩 ${cnt}/${b.total} 人（${b.survivors.map((s) => `${s.tier}阶${s.name}`).join('、')}）`
        }
        onMouseEnter={() => {
          if (mode === 'hover-popover') {
            onSelectBond?.(zero ? null : b);
          }
        }}
        onClick={() => {
          if (zero) return;
          if (mode === 'inline-expand') {
            setInlineBondId((prev) => (prev === b.id ? null : b.id));
          } else {
            onSelectBond?.(isAct ? null : b);
          }
        }}
      >
        <BanCovIcon id={b.id} name={b.name} assetsBase={assetsBase} size={12} color={icoColor} />
        <span class="bp-pill-nm">{b.name}</span>
        <b class="mono">{cnt}</b>
      </button>
    );
  };

  return (
    <div class="bp-mini-sec" data-interactive-surface="1">
      <div class="bp-mini-head">
        <span>⊘ 本局 Ban 位</span>
      </div>
      {core.length > 0 && (
        <>
          <div class="bp-mini-group-lbl">核心 ({core.length})</div>
          <div class="bp-mini-grid">{core.map(renderPill)}</div>
        </>
      )}
      {sub.length > 0 && (
        <>
          <div class="bp-mini-group-lbl">特质 ({sub.length})</div>
          <div class="bp-mini-grid">{sub.map(renderPill)}</div>
        </>
      )}
      {shopLevel != null && totalAllRecruit > 0 && (
        showAllRecruit ? (
          <>
            <PhoneCombos
              combos={pool.phoneCombos}
              owned={ownedNames}
              action={recruitToggleBtn}
            />
            <PagerCombos
              combos={pool.pagerCombos}
              owned={ownedNames}
              allowShop3={allowPagerShop3}
              action={allPhones.length === 0 ? recruitToggleBtn : undefined}
            />
          </>
        ) : totalCurRecruit > 0 ? (
          <>
            <PhoneCombos
              combos={pool.phoneCombos}
              level={shopLevel}
              owned={ownedNames}
              action={recruitToggleBtn}
            />
            <PagerCombos
              combos={pool.pagerCombos}
              level={shopLevel}
              owned={ownedNames}
              allowShop3={allowPagerShop3}
              action={curPhones.length === 0 ? recruitToggleBtn : undefined}
            />
          </>
        ) : (
          <div class="bp-phones is-collapsed-recruit">
            <strong>
              <span>📞 电话 / 寻呼 ({totalAllRecruit})</span>
              {recruitToggleBtn}
            </strong>
          </div>
        )
      )}
      {inlineBond && (
        <div class="bp-inline-detail">
          <div class="bp-inline-detail-head">
            <strong>
              {inlineBond.name} 剩 {inlineBond.survivors.length}/{inlineBond.total}
            </strong>
            <button
              type="button"
              class="bp-inline-close"
              onClick={() => setInlineBondId(null)}
              title={disableTooltips ? undefined : '收起'}
            >
              ×
            </button>
          </div>
          <div class="bp-ops-strip" style={{ gap: '4px' }}>
            {inlineBond.survivors.map((op) => (
              <BanOpCard
                key={`${inlineBond.id}-${op.name}`}
                op={op}
                assetsBase={assetsBase}
                size="xs"
                disableTooltips={disableTooltips}
              />
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
