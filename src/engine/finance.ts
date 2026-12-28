// Reference: stronghold_stats/net/ledger.py and ui/web/js/network-trends.js.
// Only server snapshots can move money. A client request alone never does.
import type { Frame, ViewState } from './engine';
import type { ChessData } from './chess';
import type { ReviewRound } from './review';
import { parsePlayerBondTable, parseTeamBondTables } from './bonds';
import { parseShop, parsePlayerContents } from './parsers';

export interface Finance {
  opening: number | null;
  closing: number | null;
  expenses: number[]; // unit, gear, refresh, upgrade, other
  income: number[]; // base, vision, gear, sale, bounty, other
  free: number;
  paid: number;
  /** 找不到对应操作的差额之和（G），已计入收入或花费的「其他」 */
  gap: number;
  complete: boolean;
  incomeKnown: boolean;
  difference: number | null;
}
/** 每回合允许归入「其他」的差额上限（约一次购买），超过仍算待核对。 */
export const financeGapLimit = 5;
type Snap = {
  gold: number;
  tier: number;
  price: number;
  seq: number;
  type: number;
  vision?: number;
  active?: boolean;
  goods: ReturnType<typeof parseShop>;
  pieces?: Set<number>;
  gear?: Set<number>;
};
/** 一次快照的资金变化拆分结果 */
type Split = { expenses: number[]; income: number[]; free: number; paid: number };
type Row = { value: Finance; first?: Snap; last?: Snap; pending: Frame[] };
const total = (a: number[]) => a.reduce((v, n) => v + n, 0);
const key = (x: Buffer) => (x.length >= 4 ? x.readUInt32BE(0) : -1);
const split = (): Split => ({ expenses: [0, 0, 0, 0, 0], income: [0, 0, 0, 0, 0, 0], free: 0, paid: 0 });

export class FinanceLedger {
  private rows = new Map<number, Row>();
  private confirmed = new Set<number>();
  private identifiers: Set<number>;
  constructor(
    private chess: ChessData,
    private seat: number,
  ) {
    this.identifiers = new Set([...chess.bonds.values()].map((b) => b.identifier));
  }
  feed(f: Frame, st: ViewState) {
    const n = st.round;
    if (n < 1 || (st.phase !== 'prep' && st.phase !== 'battle')) return;
    let row = this.rows.get(n);
    if (!row) {
      row = {
        pending: [],
        value: {
          opening: null,
          closing: null,
          ...split(),
          gap: 0,
          complete: false,
          incomeKnown: false,
          difference: null,
        },
      };
      this.rows.set(n, row);
    }
    const v = row.value;
    if (v.closing != null) return;
    const p = f.data;
    if (f.dir === 'c2s') {
      if ([315, 317, 321, 323, 325, 331].includes(f.msg)) row.pending.push(f);
      return;
    }
    if (![302, 306, 354].includes(f.msg)) return;
    const receipt = f.msg === 354;
    if (receipt) {
      if (p.length < 7 || p.readUIntBE(4, 3) !== 1) {
        row.pending = row.pending.filter((a) => a.msg !== 317 || key(a.data) !== key(p));
        return;
      }
      if (this.confirmed.has(key(p))) return;
    }
    const scene = f.msg === 302;
    const team = scene ? parseTeamBondTables(p, this.identifiers).find((t) => t.seat === this.seat) : undefined;
    const pos = scene ? team?.shelf : receipt ? 19 : 12;
    if (
      pos == null ||
      pos < 12 ||
      p[pos - 12] !== this.seat ||
      p[pos - 9] !== n ||
      pos + 1 + 5 * p[pos] >= p.length
    )
      return;
    if (receipt) this.confirmed.add(key(p));
    const table = team?.table ?? parsePlayerBondTable(p, pos, this.identifiers);
    const vision = table?.rows.find((t) => t.identifier === this.chess.bonds.get('visiShip')?.identifier);
    const roster = parsePlayerContents(p, pos, this.chess.charIds, this.chess.itemIds)?.roster;
    const snap: Snap = {
      gold: p[pos - 7],
      tier: p[pos - 8],
      price: p[pos - 6],
      seq: p[pos + 1 + 5 * p[pos]],
      type: p[pos - 4],
      vision: vision?.stackCount,
      active: vision?.active,
      goods: parseShop(p, pos),
      pieces: roster && new Set(roster.chars.map((c) => c.entityId)),
      gear: roster && new Set(roster.items.map((i) => i.entityId)),
    };
    const old = row.last;
    row.last = snap;
    if (!old) {
      const asked = row.pending.splice(0).some((x) => x.msg !== 331);
      if (scene && st.phase === 'prep' && !asked) {
        v.opening = snap.gold;
        row.first = snap;
      }
    } else this.settle(row, old, snap, receipt ? key(p) : undefined);
    // 策略抉择的奖励最迟体现在下一次整场同步里。
    if (scene) row.pending = row.pending.filter((x) => x.msg !== 331);
    if (scene && st.phase === 'battle') v.closing = snap.gold;
  }
  /** 把一次快照的资金变化对应到排队中的请求；服务器还没处理的请求留给后面的快照。 */
  private settle(row: Row, old: Snap, snap: Snap, receipt?: number) {
    const own = receipt == null ? -1 : row.pending.findIndex((x) => x.msg === 317 && key(x.data) === receipt);
    // 购买回执只能反映这次购买和更早的请求。
    const queue = own < 0 ? row.pending : row.pending.slice(0, own + 1);
    const must = queue.filter(
      (x, i) =>
        i === own || (x.msg === 321 && snap.tier === old.tier + 1) || ((x.msg === 325 || x.msg === 323) && this.gone(x, old, snap)),
    );
    const maybe = queue.filter((x) => !must.includes(x)).slice(-8);
    const picks = Array.from({ length: 1 << maybe.length }, (_, mask) => maybe.filter((_, i) => mask & (1 << i)));
    // 先用最少的请求解释；道具没有消失的使用请求证据最弱，排在同样数量的刷新之后。
    const weak = (x: Frame[]) => x.filter((o) => o.msg === 323).length;
    picks.sort((x, y) => x.length - y.length || weak(x) - weak(y));
    for (const extra of picks) {
      const used = queue.filter((x) => must.includes(x) || extra.includes(x));
      const found = this.explain(used, old, snap, queue.length === 1);
      if (!found) continue;
      this.book(row.value, found);
      // 穿戴等操作不改变货架和资金，这份快照就是它的回应。
      const idle = !used.length && receipt == null && queue[0]?.msg === 323 ? queue[0] : undefined;
      row.pending = row.pending.filter((x) => x !== idle && !used.includes(x));
      return;
    }
    const known = split();
    let rest = snap.gold - old.gold;
    const cost = own < 0 ? null : this.cost(row.pending[own], old);
    if (cost && Math.abs(rest + cost.price) < Math.abs(rest)) {
      known.expenses[cost.kind] = cost.price;
      rest += cost.price;
    }
    if (rest > 0) known.income[5] = rest;
    else known.expenses[4] = -rest;
    this.book(row.value, known);
    row.value.gap += Math.abs(rest);
    row.pending = row.pending.filter((x, i) => i !== own && (x.msg === 317 || !rest));
  }
  private book(v: Finance, s: Split) {
    s.expenses.forEach((n, i) => (v.expenses[i] += n));
    s.income.forEach((n, i) => (v.income[i] += n));
    v.free += s.free;
    v.paid += s.paid;
  }
  /** 出售或使用的单位、装备是否已从名单里消失 */
  private gone(op: Frame, old: Snap, snap: Snap) {
    const sell = op.msg === 325;
    const id = key(sell ? op.data : op.data.subarray(4));
    const list = sell && op.data[4] === 0 ? 'pieces' : 'gear';
    return !!old[list]?.has(id) && !!snap[list] && !snap[list].has(id);
  }
  private cost(op: Frame, old: Snap) {
    if (op.data.length < 6) return null;
    const item = old.goods?.find((i) => i.index === op.data[4]);
    if (!item || (op.data[5] !== 0 && op.data[5] !== 1)) return null;
    const kind = this.chess.itemIds.has(item.chess) ? 1 : this.chess.charIds.has(item.chess) ? 0 : -1;
    return kind < 0 ? null : { kind, price: op.data[5] === 1 ? 0 : item.price };
  }
  /** 这些请求能否刚好解释货架序号、等级和资金的变化；解释不了返回 null。 */
  private explain(ops: Frame[], old: Snap, snap: Snap, alone: boolean): Split | null {
    const of = (msg: number) => ops.filter((x) => x.msg === msg);
    const refresh = of(315).length,
      upgrade = of(321).length,
      sales = of(325);
    const out = split();
    if (upgrade !== snap.tier - old.tier || upgrade > 1 || sales.some((x) => !this.gone(x, old, snap))) return null;
    let picks = 0;
    for (const [i, op] of ops.entries()) {
      if (op.msg !== 317) continue;
      const free = op.data[5] === 1;
      // 刷新之后的货架没有单独的快照，那时的价格无从得知。
      if (!free && ops.slice(0, i).some((x) => x.msg === 315)) return null;
      const opened = ops.slice(0, i).some((x) => x.msg !== 331);
      if (!opened && (free ? old.type === 0 : old.type !== 0)) return null;
      const cost = this.cost(op, old);
      if (cost) out.expenses[cost.kind] += cost.price;
      else if (!free || !opened) return null;
      if (free) picks++;
    }
    // 序号按 0–127 循环：刷新或选完候选 +1，同时打开三选一再 +1。
    const step = (snap.seq - old.seq + 128) % 128;
    // 购买和出售只有触发三选一时才动序号；使用道具可能直接换一批货架。
    const others = picks + of(323).length + (snap.type ? of(317).length - picks + sales.length : 0);
    if (step < refresh + picks || step > refresh + (refresh && snap.type ? 1 : 0) + 2 * others) return null;

    const vision =
      snap.active && snap.vision != null && old.vision != null
        ? 2 * Math.max(0, Math.floor(snap.vision / 10) - Math.floor(old.vision / 10))
        : 0;
    let rest = snap.gold - old.gold + total(out.expenses);
    if (alone && (upgrade || refresh)) {
      // 只有一次升本或刷新在排队时，花多少以快照为准。
      if (rest > 0) return null;
      out.expenses[upgrade ? 3 : 2] = -rest;
      if (refresh) out[rest ? 'paid' : 'free'] = 1;
      return out;
    }
    if (upgrade) {
      out.expenses[3] = old.price;
      rest += old.price;
    }
    if (sales.length) {
      const sale = refresh ? sales.length : Math.max(0, rest);
      out.income[3] = sale;
      rest -= sale;
    }
    if (rest > 0 && rest === vision) {
      out.income[1] = rest;
      rest = 0;
    }
    if (rest > 0 && !refresh) {
      const used = of(323).some((x) => this.gone(x, old, snap));
      if (!used && !of(331).length) return null;
      out.income[used ? 2 : 5] += rest;
      rest = 0;
    }
    if (rest > 0 || -rest > refresh) return null;
    out.expenses[2] = out.paid = -rest;
    out.free = refresh - out.paid;
    return out;
  }
  finish(rounds: ReviewRound[], strategy: string) {
    const cmdText = (rd?: ReviewRound) => {
      const cmd = rd?.preBattleState?.command;
      return cmd ? [cmd.id, cmd.band, cmd.name].filter(Boolean).join(' ') : null;
    };
    for (const r of rounds) {
      const row = this.rows.get(r.round);
      if (!row) continue;
      const n = r.round,
        prev = this.rows.get(n - 1),
        prior = rounds.find((p) => p.round === n - 1),
        v = row.value;
      r.finance = v;
      if (v.opening == null) continue;
      const carrySrc = cmdText(prior) ?? strategy;
      const carry = /坎诺特|利滚利|band_cannot|aceffect_band_15\b/.test(carrySrc) && n > 1 ? prev?.value.closing : 0;
      v.incomeKnown = carry != null && v.opening >= carry;
      if (v.closing != null) v.difference = v.opening + total(v.income) - total(v.expenses) - v.closing;
      v.complete = v.difference === 0 && v.gap <= financeGapLimit;
      if (!v.incomeKnown) continue;
      let opening = v.opening - carry!;
      // R1–R3 基础资金在进入休整（二选一弹窗前）即已发放，老鲤规则仅按开局策略判断，避免追随者们单回合抽到老鲤误吞开场金。
      const base = /得闲饮茶|band_lmlee|aceffect_band_8\b|老鲤/.test(strategy) && n <= 3 ? (n === 3 ? 15 : 0) : Math.min(n + 3, 11);
      v.income[0] = Math.min(opening, base);
      opening -= v.income[0];
      if (
        prior?.summary &&
        prior.summary.leaks === 0 &&
        prior.summary.kills != null &&
        prior.summary.kills > prior.summary.enemyTotal
      ) {
        const bounty = (prior.preBattleState.extraEnemies ?? []).filter(
          (x) => x.kind === 'bounty' && x.id === prior.preBattleState.bounty?.enemyId,
        );
        if (bounty.length === 1 && bounty[0].count === 1 && bounty[0].reward <= opening) {
          v.income[4] = bounty[0].reward;
          opening -= v.income[4];
        }
      }
      // R14 battle gains cannot be separated from R15 rest gains in every replay.
      if (
        n !== 15 &&
        prev?.value.closing != null &&
        prev.last?.active &&
        prev.last.vision != null &&
        row.first?.vision != null
      ) {
        const expected = 2 * Math.max(0, Math.floor(row.first.vision / 10) - Math.floor(prev.last.vision / 10));
        if (expected <= opening) {
          v.income[1] += expected;
          opening -= expected;
        }
      }
      v.income[5] += opening;
    }
  }
}
