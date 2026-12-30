import type { SklandRecordItem } from '../../../src/main/skland';
import type { LocalHistoryMatchItem, MatchReview } from '@engine/review';
import { localResult } from '../../../src/engine/match-result.ts';
import type { ViewState } from '@shared/types';
import type { RecordSummary } from '../types';
import bands from './bands.json' with { type: 'json' };

const bandNameById: Record<string, string> = Object.fromEntries(
  Object.entries(bands as Record<string, string>).map(([name, id]) => [id, name]),
);

export function resolveSklandStrategy(o: Pick<SklandRecordItem, 'initiator' | 'strategyId' | 'strategyName'>): string {
  return (o.strategyId ? bandNameById[o.strategyId] : '') || o.initiator || o.strategyName;
}

export type Bond = LocalHistoryMatchItem['bondDetails'][number];
export interface Unit {
  name: string;
  av: string;
  elite?: boolean;
  gear?: string[];
  damage?: number;
  /** Fraction of this player's own damage in the round. */
  share?: number;
  dps?: number;
  combined?: number;
  included?: boolean;
  x?: number;
  y?: number;
}
export interface Round {
  number: number;
  source?: MatchReview['rounds'][number];
  hpLoss?: number | null;
  saved?: number;
  through?: number;
  bonds: Bond[];
  hp?: number | null;
  tier?: number | null;
  gold?: number | null;
  leaks?: number | null;
  cover?: number | null;
  ms?: number;
  state?: ViewState;
  board: Unit[];
  bench: Unit[];
  notes: string[];
  income?: number[];
  expenses?: number[];
}
export interface Match {
  id: string;
  file?: string;
  official?: SklandRecordItem;
  interrupted?: boolean;
  /** 没有录到的回合 */
  missing?: number[];
  ts?: number;
  durationMs?: number;
  fileSize?: number;
  date: string;
  strategy: string;
  mode: string;
  difficulty: string;
  result: 'win' | 'loss' | 'unknown';
  max: number;
  bonds: Bond[];
  units: Unit[];
  boss14?: number | null;
  boss15?: number | null;
  spent?: number;
  /** 整局消费里未能对应到操作的差额（G） */
  spentGap?: number;
  refresh?: number;
  cover?: number;
  leaks?: number;
  demo?: Round[];
  demoTeam?: number;
  unavailable?: boolean;
  /** 商店出现回合数与买入次数（本地记录） */
  grabs?: Array<{ name: string; av: string; seen: number; grabbed: number }>;
  bossKilled?: boolean;
  secretKilled?: boolean;
  /** 进入隐秘 Boss 关但未击杀（仍算通关）。 */
  secretFailed?: boolean;
  /** 本机玩家档案，来自录像 */
  player?: LocalHistoryMatchItem['player'];
}

export const resultText = { win: '通关', loss: '失败', unknown: '未判定' };
export const damageText = (n?: number | null) =>
  n == null ? '—' : n >= 10000 ? (n / 10000).toFixed(n >= 1000000 ? 0 : 1) + '万' : n.toLocaleString();
export const sum = (ns: number[]) => ns.reduce((a, b) => a + b, 0);
export const rate = (rows: Match[]) => {
  const wins = rows.filter((m) => m.result === 'win').length;
  const losses = rows.filter((m) => m.result === 'loss').length;
  const value = wins + losses ? wins / (wins + losses) : null;
  return {
    wins,
    losses,
    value,
    text: value == null ? '—' : (value * 100).toFixed(1) + '%',
    color:
      wins + losses < 3
        ? 'var(--muted)'
        : (value ?? 0) >= 0.65
          ? 'var(--accent)'
          : (value ?? 0) >= 0.55
            ? 'var(--win)'
            : (value ?? 0) < 0.35
              ? 'var(--loss)'
              : 'var(--text)',
  };
};

export function matchesQuery(m: Match, query: string) {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [
    m.strategy,
    m.official?.strategyName,
    m.file,
    m.mode,
    m.difficulty,
    m.date,
    ...m.bonds.map((b) => b.name),
    ...m.units.map((u) => u.name),
  ].some((value) => value?.toLowerCase().includes(q));
}

export function localMatch(rec: RecordSummary, item?: LocalHistoryMatchItem): Match {
  const mode = item?.modeId || '';
  return {
    id: rec.file,
    file: rec.file,
    fileSize: rec.size,
    date: item?.date || rec.createdAt?.slice(0, 10) || '日期未知',
    strategy: item?.openingBand || item?.strategy || rec.name,
    mode: mode.startsWith('mode_single') ? '单人' : mode.startsWith('mode_multi') ? '联机' : '',
    difficulty: item?.difficulty || '',
    max: item?.maxRound ?? 0,
    interrupted: item?.interrupted,
    missing: item?.missing?.length ? item.missing : undefined,
    ts: item?.ts,
    durationMs: item?.durationMs,
    result: localResult(item),
    secretFailed: item?.secretFailed || undefined,
    bonds: [...(item?.bondDetails ?? [])].sort((a, b) => (b.stack ?? -1) - (a.stack ?? -1)),
    leaks: item?.soloLeaks ?? item?.coopLeaks ?? undefined,
    cover: item?.cover ?? undefined,
    spent: item?.spent ?? undefined,
    spentGap: item?.spentGap || undefined,
    refresh: item?.refresh ?? undefined,
    units: item?.lineup || [],
    boss14: item?.boss14,
    boss15: item?.boss15,
    grabs: item?.grabs,
    player: item?.player,
    unavailable: !item,
  };
}

/** 没有森空岛生涯时，总览顶部改用本地对局算出的概况。rows 按时间从新到旧。 */
export function localHighlights(rows: Match[]) {
  const played = new Map<string, number>();
  for (const m of rows) if (m.strategy && !m.unavailable) played.set(m.strategy, (played.get(m.strategy) ?? 0) + 1);
  const favorite = [...played].sort((a, b) => b[1] - a[1])[0]?.[0];
  const stack = rows.flatMap((m) => m.bonds).reduce<Bond | null>((top, b) => ((b.stack ?? 0) > (top?.stack ?? 0) ? b : top), null);
  // 未判定的对局不算胜负，也不打断连胜。
  let streak = 0,
    run = 0;
  for (const m of rows) {
    if (m.result === 'unknown') continue;
    run = m.result === 'win' ? run + 1 : 0;
    streak = Math.max(streak, run);
  }
  return { favorite, stack, streak };
}

// Never use peakBonds or finalBonds as a substitute for a battle-start snapshot.
export function roundsOf(
  review: MatchReview,
  isRandomBand = review.strategy?.initialBandId === 'band_random',
): Round[] {
  return review.rounds.map((r) => {
    const state = r.preBattleState;
    const unit = (u: ViewState['board'][number] | ViewState['bench'][number]) => ({
      name: u.n,
      av: u.av,
      gear: u.eqn,
      elite: !!u.star,
    });
    return {
      number: r.round,
      source: r,
      expenses: r.finance?.complete ? r.finance.expenses : undefined,
      income: r.finance?.complete && r.finance.incomeKnown ? r.finance.income : undefined,
      state,
      board: state.board.map((u) => ({ ...unit(u), x: u.x, y: u.y })),
      bench: state.bench.map(unit),
      // 从休整期开始播，能看到开战前的购买和布阵。
      ms: r.startMs ?? r.battleStartMs,
      gold: r.summary.goldStart,
      hp: r.summary.settledHp,
      hpLoss: r.summary.settledHp != null && r.summary.hpStart != null ? r.summary.hpLoss : null,
      tier: r.summary.term,
      ...defense(r, review.meta),
      bonds: r.summary.activeBonds.map((b) => ({ id: b.id, name: b.name, stack: b.stackCount })),
      notes: [
        ...(isRandomBand
          ? (() => {
              const cmdLabel = r.summary.commandBand || r.summary.commandName;
              return cmdLabel && cmdLabel !== '“追随者们”' && cmdLabel !== '好多委托！' ? ['指令 · ' + cmdLabel] : [];
            })()
          : r.changes.commandChanged
            ? ['策略切换 · ' + r.changes.commandChanged]
            : []),
        ...r.changes.newElites.map((n) => '精锐 · ' + n),
        ...r.changes.newEquips,
      ],
    };
  });
}

export function layerValue(r: Round, name: string, peak: boolean) {
  if (peak) return r.source?.summary.peakBonds.find((b) => b.name === name)?.stackCount ?? null;
  if (r.state && r.state.phase !== 'battle') return null;
  return r.bonds.find((b) => b.name === name)?.stack ?? null;
}

// Do not turn an unobserved assist phase into a zero for a teammate.
function defense(r: MatchReview['rounds'][number], meta: MatchReview['meta']) {
  if (r.isBoss) return {};
  if (meta.modeId?.startsWith('mode_single')) return { leaks: r.summary.leaks };
  const assist = r.summary.assist;
  const seat = meta.mySeat;
  if (seat == null || r.summary.assistMissing) return {};
  // The game skips the assist phase when nobody leaked or when everybody did, so nobody covered.
  const leaks = r.summary.leaks;
  if (!assist) return leaks == null ? {} : { leaks, cover: 0, saved: 0, through: leaks };
  if ((assist.status !== 'settled' && assist.status !== 'timeout') || assist.pending !== 0) return {};
  const own = assist.players.find((p) => p.seat === seat);
  if (!own) return {};
  const defender = assist.defenders.find((d) => d.seat === seat);
  return { leaks: own.leaks, cover: defender?.caught ?? 0, saved: own.caught, through: own.finalLeaks + own.timeoutLeaks };
}

/** [1,2,3,5] → "R1–R3、R5" */
export function roundSpans(rounds: number[]) {
  const spans: number[][] = [];
  for (const n of rounds) {
    const open = spans.at(-1);
    if (open && n === open[1] + 1) open[1] = n;
    else spans.push([n, n]);
  }
  return spans.map(([a, b]) => (a === b ? 'R' + a : 'R' + a + '–R' + b)).join('、');
}

/** 整局总数为什么是空的。 */
export function blankReason(m: Match, list: Round[], key: 'leaks' | 'cover' | 'expenses') {
  if (!m.file && !m.demo) return undefined;
  const open = list.filter((r) => r[key] == null && (key === 'expenses' || !r.source?.isBoss)).map((r) => r.number);
  const why = m.missing
    ? '没有录到 ' + roundSpans(m.missing)
    : open.length
      ? roundSpans(open) + (key === 'expenses' ? ' 资金待核对' : ' 没有完整的结算记录')
      : list.length && !m.mode
        ? '没有录到开局信息'
        : '';
  return why ? why + '，无法统计整局' : undefined;
}

export function shopGroups(shop: MatchReview['rounds'][number]['shop']) {
  const grouped = new Map<string, (typeof shop.actions)[number] & { count: number }>();
  for (const action of shop.actions) {
    const key = action.kind + ':' + (action.product.chess ?? action.product.n);
    const prev = grouped.get(key);
    if (prev) prev.count++;
    else grouped.set(key, { ...action, count: 1 });
  }
  const order = { buy: 0, pick: 1, sell: 2 };
  return [...grouped.values()].sort((a, b) => order[a.kind] - order[b.kind]);
}

/** Whole-team boss damage, or 0 when it cannot be measured. */
function teamDamage(d: MatchReview['damage'][number], modeId: string | null) {
  if (!modeId?.startsWith('mode_multi')) return 0;
  const all = (...sources: string[]) =>
    d.players.length === 4 && d.players.every((p) => sources.includes(p.source) && p.damage != null);
  const total = sum(d.players.map((p) => p.damage ?? 0));
  if (all('settlement')) return total;
  // All four players share one HP bar, so a defeated boss took exactly its max HP. Only the last
  // boss gets a server settlement; teammates on the other battlefield are never reported to us.
  if (d.defeated && d.bossMaxHp) return d.bossMaxHp;
  // Ranking and milestone values are lower bounds, so a share needs a measured total for every seat.
  return all('settlement', 'reported') ? total : 0;
}

export function roundDamage(review: MatchReview, row: Round) {
  const d = review.damage.find((x) => x.round === row.number);
  const seat = review.meta.mySeat;
  if (!d || seat == null || d.partial) return { units: row.board, extra: [], partial: !!d?.partial };
  const owner = d.players.find((p) => p.seat === seat);
  const total = owner && owner.source !== 'milestone' && owner.source !== 'pending' ? owner.damage : null;
  const duration = d.endedAt != null && d.dpsSeconds != null && Number.isFinite(d.dpsSeconds) && d.dpsSeconds > 0
    ? d.dpsSeconds : null;
  const ops = d.operators.filter((o) => o.seat === seat);
  const own = sum(ops.map((o) => o.damage));
  const used = new Set<(typeof ops)[number]>();
  const placed = row.state?.board ?? [];
  const codes = placed.map((u) => u.c);
  // Per-instance records carry the unit id; match those before falling back to the piece code.
  const exact = placed.map((u) => ops.find((o) => o.unitId != null && o.unitId === u.id && o.chess === u.c));
  exact.forEach((o) => o && used.add(o));
  const units = row.board.map<Unit>((unit, i) => {
    const code = codes[i];
    if (code == null) return unit;
    const same = ops.filter((o) => o.chess === code);
    const copies = codes.filter((c) => c === code).length;
    // A lone record without a unit id is the server's ranking total for every copy of the piece.
    const shared = copies > 1 && same.length === 1 && same[0].unitId == null;
    if (shared && used.has(same[0])) return { ...unit, included: true };
    const hit = exact[i] ?? same.find((o) => !used.has(o));
    if (!hit) return unit;
    used.add(hit);
    return {
      ...unit,
      damage: hit.damage,
      share: own > 0 ? hit.damage / own : undefined,
      combined: shared ? copies : undefined,
      dps: duration ? Math.round(hit.damage / duration) : undefined,
    };
  });
  units.sort((a, b) => (b.damage ?? -1) - (a.damage ?? -1));
  const team = teamDamage(d, review.meta.modeId);
  return {
    units,
    extra: ops.filter((o) => !used.has(o)),
    partial: false,
    duration,
    total,
    team,
    share: team > 0 && total != null ? Math.min(1, total / team) : null,
    /** Per-hit reports can add up to more than the total the game settles. */
    overReported: owner?.source === 'settlement' && total != null && own > total,
    source: owner?.source,
  };
}

// Join only unique reciprocal matches. Never replace observed layers with settlement layers.
export function withOfficial(local: Match[], recent: SklandRecordItem[]): Match[] {
  const mode = (o: SklandRecordItem) =>
    o.modeCode === 'SINGLE' ? '单人' : o.modeCode === 'MULTI' ? '联机' : o.modeLabel;
  const matches = (m: Match, o: SklandRecordItem) => {
    const roundMatch =
      m.max === o.passRound ||
      (Boolean(m.secretFailed) && !o.unknownResult && o.success && !o.secretKilled && m.max === o.passRound + 1);
    if (
      m.unavailable ||
      m.interrupted ||
      !m.ts ||
      !m.durationMs ||
      !m.max ||
      !roundMatch ||
      m.mode !== mode(o)
    )
      return false;
    if (m.spent != null && o.coinCost != null && Math.abs(m.spent - o.coinCost) > (m.spentGap ?? 0)) return false;
    const start = o.startTs && Math.abs(m.ts - o.startTs) < 90000;
    const end = o.endTs && Math.abs(m.ts + m.durationMs - o.endTs) < 90000;
    if ((o.startTs && !start) || (o.endTs && !end)) return false;
    const shared = o.bonds.filter((b) => m.bonds.some((x) => x.id === b.id && x.stack != null)).length;
    return !!((start && end) || ((start || end) && shared >= 2 && m.spent != null && m.spent === o.coinCost));
  };
  const candidates = recent.map((o) => local.filter((m) => matches(m, o)));
  const merged = new Map<string, SklandRecordItem>();
  const extra = recent.flatMap((o, i): Match[] => {
    const list = candidates[i],
      m = list[0];
    if (list.length === 1 && candidates.filter((l) => l.includes(m)).length === 1) {
      merged.set(m.id, o);
      return [];
    }
    return [
      {
        id: 'skland-' + (o.id || o.ts) + '-' + i,
        official: o,
        date: o.date || '日期未知',
        strategy: resolveSklandStrategy(o),
        mode: mode(o),
        difficulty: o.difficultyLabel,
        result: o.unknownResult ? 'unknown' : o.success ? 'win' : 'loss',
        max: o.passRound,
        units: o.lineup ?? [],
        spent: o.coinCost,
        bonds: o.bonds.map((b) => ({ name: b.name, id: b.id, stack: b.layer })),
        bossKilled: o.bossKilled,
        secretKilled: o.secretKilled,
      },
    ];
  });
  const joined = local.map((m): Match => {
    const official = merged.get(m.id);
    if (!official) return m;
    const authoritativeOfficialStrategy =
      (official.strategyId ? bandNameById[official.strategyId] : '') || official.initiator || '';
    const fallbackOfficialStrategy = official.strategyId ? resolveSklandStrategy(official) : '';
    return {
      ...m,
      official,
      strategy: authoritativeOfficialStrategy || m.strategy || fallbackOfficialStrategy,
      result: official.unknownResult ? m.result : official.success ? 'win' : 'loss',
      // 本地有未归类差额时，以森空岛的整局消费为准。
      spent: m.spentGap ? (official.coinCost ?? m.spent) : (m.spent ?? official.coinCost),
      spentGap: official.coinCost == null ? m.spentGap : undefined,
      bossKilled: official.bossKilled,
      secretKilled: official.secretKilled,
      secretFailed: official.secretKilled || (!official.unknownResult && !official.success) ? undefined : m.secretFailed,
    };
  });
  return [...joined, ...extra].sort((a, b) => b.date.localeCompare(a.date));
}
