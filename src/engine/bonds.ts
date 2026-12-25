/**
 * 当前赛季盟约快照的实测读取窗口。未知的零字段保持约束，不猜测其语义。
 * 从玩家段的拥有表/布局末尾定位；不在全包中任选一张表当成本机。
 */
export interface BondState {
  identifier: number;
  stackCount: number;
  charCount: number;
  active: boolean;
}

export interface BondTable {
  start: number;
  end: number;
  rows: BondState[];
}

export interface PlayerBondTable {
  seat: number;
  table: BondTable;
  /** 302 中经整段校验的货架起点，供同段拥有表/布局读取。 */
  shelf?: number;
}

export interface ExtraEnemyEntry {
  effectInstId: number;
  id: string;
  count: number;
  reward: number;
}

/** 00 1a + 26 × [active, stackBE(2), 00 00, identifier, charCount]。 */
export function parseBondTable(payload: Buffer, start: number, identifiers: ReadonlySet<number>): BondTable | null {
  const count = identifiers.size;
  const end = start + 2 + 7 * count;
  if (!count || start < 0 || end > payload.length || payload.readUInt16BE(start) !== count) return null;
  const seen = new Set<number>();
  const rows: BondState[] = [];
  for (let i = 0; i < count; i++) {
    const at = start + 2 + 7 * i;
    const identifier = payload[at + 5];
    if (payload[at] > 1 || payload[at + 3] !== 0 || payload[at + 4] !== 0 ||
        !identifiers.has(identifier) || seen.has(identifier)) return null;
    seen.add(identifier);
    rows.push({ identifier, stackCount: payload.readUInt16BE(at + 1), charCount: payload[at + 6], active: payload[at] === 1 });
  }
  return { start, end, rows };
}

export interface CountedRosterChar {
  entityId: number;
  chess: number;
  equips: number[];
}

export interface CountedRosterItem {
  entityId: number;
  chess: number;
}

export interface CountedRoster {
  chars: CountedRosterChar[];
  items: CountedRosterItem[];
  end: number;
}

export interface BattlePlayerSnapshot {
  seat: number;
  chars: CountedRosterChar[];
  items: CountedRosterItem[];
  table: BondTable;
}

export interface LayoutReceiptUnit {
  e: number;
  x: number;
  y: number;
  d: number;
  f: number;
}

export interface LayoutReceipt {
  seat: number;
  units: LayoutReceiptUnit[];
  rows: BondState[];
}

/**
 * s2c:328 布局回执与盟约增量：`[seat:u8][unitCount:u16][unitCount × 10B 布局][bondCount:u16][bondCount × 7B 盟约行]`。
 * 休整期拖动/部署/撤回棋子时，服务端通过 328 立即返回最新站位与发生变化的盟约激活/人数/层数增量。
 */
export function parseLayoutReceipt(payload: Buffer, identifiers: ReadonlySet<number>): LayoutReceipt | null {
  if (payload.length < 5) return null;
  const seat = payload[0];
  if (seat < 1 || seat > 4) return null;
  const unitCount = payload.readUInt16BE(1);
  if (unitCount > 40) return null;
  const bondOff = 3 + 10 * unitCount;
  if (bondOff + 2 > payload.length) return null;
  const bondCount = payload.readUInt16BE(bondOff);
  if (bondCount > identifiers.size) return null;
  const end = bondOff + 2 + 7 * bondCount;
  if (end !== payload.length) return null;

  const seen = new Set<number>();
  const rows: BondState[] = [];
  for (let i = 0; i < bondCount; i++) {
    const at = bondOff + 2 + 7 * i;
    const identifier = payload[at + 5];
    if (payload[at] > 1 || payload[at + 3] !== 0 || payload[at + 4] !== 0 ||
        !identifiers.has(identifier) || seen.has(identifier)) return null;
    seen.add(identifier);
    rows.push({
      identifier,
      stackCount: payload.readUInt16BE(at + 1),
      charCount: payload[at + 6],
      active: payload[at] === 1,
    });
  }

  const units: LayoutReceiptUnit[] = [];
  for (let k = 0; k < unitCount; k++) {
    const base = 3 + 10 * k;
    units.push({
      e: payload.readUInt32BE(base),
      x: payload.readInt16BE(base + 4),
      y: payload.readInt16BE(base + 6),
      d: payload[base + 8],
      f: payload[base + 9],
    });
  }
  return { seat, units, rows };
}

/** 拥有表自带人数，按计数解析全部干员（含装备实体号）与道具；不做旧扫描器的 4 件/状态 1 限制。 */
export function parseCountedRoster(payload: Buffer, start: number): CountedRoster | null {
  if (start + 2 > payload.length) return null;
  const count = payload.readUInt16BE(start);
  if (count > 40) return null;
  let off = start + 2;
  const chars: CountedRosterChar[] = [];
  for (let i = 0; i < count; i++) {
    if (off + 11 > payload.length) return null;
    const entityId = payload.readUInt32BE(off);
    if (entityId === 0) return null;
    const equipCount = payload.readUInt16BE(off + 4);
    if (equipCount > 64) return null;
    const end = off + 11 + 4 * equipCount;
    if (end > payload.length) return null;
    const equips: number[] = [];
    for (let k = 0; k < equipCount; k++) equips.push(payload.readUInt32BE(off + 6 + 4 * k));
    const chess = payload.readUInt16BE(off + 6 + 4 * equipCount);
    chars.push({ entityId, chess, equips });
    off = end;
  }
  if (off + 2 > payload.length) return null;
  const itemCount = payload.readUInt16BE(off);
  if (itemCount > 64 || off + 2 + 6 * itemCount > payload.length) return null;
  off += 2;
  const items: CountedRosterItem[] = [];
  for (let i = 0; i < itemCount; i++) {
    const entityId = payload.readUInt32BE(off);
    const chess = payload.readUInt16BE(off + 4);
    items.push({ entityId, chess });
    off += 6;
  }
  return { chars, items, end: off };
}

/** 拥有表自带人数，按计数跳过；装备数和末尾状态位不能套用旧扫描器的 4 件/状态 1 限制。 */
export function countedRosterEnd(payload: Buffer, start: number): number | null {
  return parseCountedRoster(payload, start)?.end ?? null;
}

/** 302/306/354：货架 → 单字节字段 → 拥有表 → 两个零字节 → 布局 → 盟约表。 */
export function parsePlayerBondTable(payload: Buffer, shelf: number, identifiers: ReadonlySet<number>): BondTable | null {
  if (shelf < 0 || shelf >= payload.length || payload[shelf] > 6) return null;
  const roster = shelf + 1 + 5 * payload[shelf] + 1;
  const end = countedRosterEnd(payload, roster);
  if (end === null || end + 4 > payload.length || payload.readUInt16BE(end) !== 0) return null;
  const units = payload.readUInt16BE(end + 2);
  if (units > 40) return null;
  return parseBondTable(payload, end + 4 + 10 * units, identifiers);
}

/** 302：段头座位 + 同段完整表；支持空拥有表，以及金币超过旧扫描器上限的玩家。 */
export function parseTeamBondTables(payload: Buffer, identifiers: ReadonlySet<number>): PlayerBondTable[] {
  if (payload.length < 3) return [];
  const found = new Map<number, PlayerBondTable>();
  const ambiguous = new Set<number>();
  for (let shelf = 16; shelf < payload.length; shelf++) {
    const at = shelf - 16;
    // 段头 +11..+15 会随状态变化（R13 本机为 01 01 00 00 00），不能沿用旧扫描器的固定零约束。
    // 座位/回合/生命/等级，加上同段完整拥有表、布局和全部盟约编号，一起确认归属。
    if (payload[at] !== 0 || payload[at + 1] !== 0 || payload[at + 2] !== 0 || payload[at + 5] !== 0) continue;
    const seat = payload[at + 4];
    if (seat < 1 || seat > 4 || payload[at + 6] > 50 || payload[at + 7] !== payload[2] ||
        payload[at + 8] < 1 || payload[at + 8] > 6) continue;
    const table = parsePlayerBondTable(payload, shelf, identifiers);
    if (!table) continue;
    if (found.has(seat)) ambiguous.add(seat);
    found.set(seat, { seat, shelf, table });
  }
  return [...found].filter(([seat]) => !ambiguous.has(seat)).map(([, player]) => player);
}

/** 379：u16 玩家数，每人 [seat, 计数拥有表, 盟约表]；玩家顺序会变。整包校验后才采用。 */
export function parseBattlePlayerSnapshots(payload: Buffer, identifiers: ReadonlySet<number>): BattlePlayerSnapshot[] {
  if (payload.length < 2 || payload.readUInt16BE(0) !== 4) return [];
  let off = 2;
  const seen = new Set<number>();
  const out: BattlePlayerSnapshot[] = [];
  for (let i = 0; i < 4; i++) {
    if (off >= payload.length) return [];
    const seat = payload[off++];
    if (seat < 1 || seat > 4 || seen.has(seat)) return [];
    const roster = parseCountedRoster(payload, off);
    if (!roster) return [];
    const table = parseBondTable(payload, roster.end, identifiers);
    if (!table) return [];
    seen.add(seat);
    out.push({ seat, chars: roster.chars, items: roster.items, table });
    off = table.end;
  }
  return off === payload.length ? out : [];
}

/** 379：u16 玩家数，每人 [seat, 计数拥有表, 盟约表]；兼容既有接口，只取盟约表。 */
export function parseBattleBondTables(payload: Buffer, identifiers: ReadonlySet<number>): PlayerBondTable[] {
  return parseBattlePlayerSnapshots(payload, identifiers).map(({ seat, table }) => ({ seat, table }));
}

/**
 * 盟约表末尾紧跟 `[00 00 maxDeploy][u16 count]` 及每条
 * `[effectInstId:u32][id:u16+ascii][count:u8][0:u8][reward:u32]`，
 * 是服务器针对该玩家下发的本回合特殊/追加敌人表（含鸭爵“神秘顾客”替换怪、悬赏怪、教鞭等）。
 */
export function parsePlayerExtraEnemies(payload: Buffer, bondEnd: number): ExtraEnemyEntry[] | null {
  if (bondEnd < 0 || bondEnd + 5 > payload.length) return null;
  if (payload[bondEnd] !== 0 || payload[bondEnd + 1] !== 0 || payload[bondEnd + 2] > 20) return null;
  const count = payload.readUInt16BE(bondEnd + 3);
  if (count > 20) return null;
  let off = bondEnd + 5;
  const out: ExtraEnemyEntry[] = [];
  for (let i = 0; i < count; i++) {
    if (off + 6 > payload.length) return null;
    const effectInstId = payload.readUInt32BE(off);
    const len = payload.readUInt16BE(off + 4);
    off += 6;
    if (len < 4 || len > 96 || off + len + 6 > payload.length) return null;
    const id = payload.toString('ascii', off, off + len);
    off += len;
    if (!/^enemy_[0-9a-z_]+$/.test(id)) return null;
    // 寻宝人的“模拟宝藏”也占一条记录，但它是棋盘部署物，尾部 6 字节不能按悬赏数量和奖励解读。
    if (id === 'enemy_9038_achest') {
      off += 6;
      continue;
    }
    const cnt = payload[off++];
    off += 1;
    const reward = payload.readUInt32BE(off);
    off += 4;
    if (!cnt || cnt > 30) return null;
    out.push({ effectInstId, id, count: cnt, reward });
  }
  return out;
}
