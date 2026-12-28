/**
 * 协议解析：拥有表 / 货架 / 布局 / 302 全队段 / 310 生命。
 * 逐条对应 Python 版 prep_state.py 里的同名函数（判据、容错完全一致）。
 */

import { countedRosterEnd } from './bonds';

export interface RosterChar {
  entityId: number;
  chess: number;
  equips: number[];
}
export interface RosterItem {
  entityId: number;
  chess: number;
}
export interface Roster {
  chars: RosterChar[];
  items: RosterItem[];
  start: number;
  end: number;
}
export interface Offer {
  index: number;
  price: number;
  chess: number;
  flag: number;
}
export interface UnitPos {
  e: number;
  x: number;
  y: number;
  d: number;
  f: number;
}
export interface SegHead {
  shelf: number;
  seat: number;
  hp: number;
  round: number;
  level: number;
  gold: number;
  price: number;
}
export interface TeamSeg {
  offset: number;
  chars: RosterChar[];
  items: RosterItem[];
  units: UnitPos[];
  end: number;
  head?: SegHead;
}

export const u16 = (b: Buffer, o: number) => b.readUInt16BE(o);
export const u32 = (b: Buffer, o: number) => b.readUInt32BE(o);
export const i16 = (b: Buffer, o: number) => b.readInt16BE(o);

/** 在指定起点尝试解一段拥有表；解不出来返回 null。 */
export function parseAt(
  payload: Buffer,
  start: number,
  charIds: Map<number, string>,
  itemIds: Map<number, string>,
): { chars: RosterChar[]; items: RosterItem[]; charEnd: number; rosterEnd: number } | null {
  let off = start;
  const chars: RosterChar[] = [];
  while (off + 11 <= payload.length) {
    const entityId = u32(payload, off);
    const equipCount = u16(payload, off + 4);
    if (entityId === 0 || equipCount > 4) break;
    const need = 6 + 4 * equipCount + 5;
    if (off + need > payload.length) break;
    const equips: number[] = [];
    for (let k = 0; k < equipCount; k++) equips.push(u32(payload, off + 6 + 4 * k));
    const chess = u16(payload, off + 6 + 4 * equipCount);
    if (!charIds.has(chess)) break;
    if (u16(payload, off + 8 + 4 * equipCount) !== 0 || payload[off + 10 + 4 * equipCount] !== 1) break;
    chars.push({ entityId, chess, equips });
    off += need;
    if (chars.length > 40) break;
  }
  const charEnd = off;
  if (charEnd + 2 > payload.length) return null;
  const count = u16(payload, charEnd);
  if (count > 64) return null;
  off = charEnd + 2;
  const items: RosterItem[] = [];
  for (let k = 0; k < count; k++) {
    if (off + 6 > payload.length) return null;
    const entityId = u32(payload, off);
    const chess = u16(payload, off + 4);
    if (!itemIds.has(chess)) return null;
    items.push({ entityId, chess });
    off += 6;
  }
  return { chars, items, charEnd, rosterEnd: off };
}

/** 全负载搜一遍，取「条数最多」的起点（干员表起点不固定）。 */
export function parseRoster(
  payload: Buffer,
  charIds: Map<number, string>,
  itemIds: Map<number, string>,
  startHint = 0,
): Roster | null {
  let best: { score: number; chars: RosterChar[]; items: RosterItem[]; start: number; end: number } | null = null;
  const limit = Math.min(payload.length - 12, Math.max(160, startHint));
  for (let start = startHint; start < limit; start++) {
    const parsed = parseAt(payload, start, charIds, itemIds);
    if (!parsed) continue;
    if (parsed.chars.some((c) => c.entityId >= 100000)) continue;
    const score = parsed.chars.length + parsed.items.length;
    if (!best || score > best.score) {
      best = { score, chars: parsed.chars, items: parsed.items, start, end: parsed.rosterEnd };
    }
  }
  if (!best) return null;
  return { chars: best.chars, items: best.items, start: best.start, end: best.end };
}

/** 从已知货架位置按计数读取完整玩家数据，不把干员末尾的状态 0 当作缺失。
 * 302 的 shelf 由同段完整盟约表确认；306/354 使用协议固定偏移。
 */
export function parsePlayerContents(
  payload: Buffer, shelf: number, charIds: Map<number, string>, itemIds: Map<number, string>,
): { roster: Roster; units: UnitPos[]; end: number } | null {
  if (shelf < 0 || shelf >= payload.length || payload[shelf] > 6) return null;
  const start = shelf + 2 + 5 * payload[shelf];
  const rosterEnd = countedRosterEnd(payload, start);
  if (rosterEnd == null || rosterEnd + 4 > payload.length || u16(payload, rosterEnd) !== 0) return null;
  const chars: RosterChar[] = [], items: RosterItem[] = [];
  const seen = new Set<number>();
  let off = start + 2;
  for (let i = 0; i < u16(payload, start); i++) {
    const entityId = u32(payload, off), count = u16(payload, off + 4);
    const equips = Array.from({ length: count }, (_, k) => u32(payload, off + 6 + 4 * k));
    const chess = u16(payload, off + 6 + 4 * count);
    if (!charIds.has(chess) || seen.has(entityId)) return null;
    seen.add(entityId);
    chars.push({ entityId, chess, equips });
    off += 11 + 4 * count;
  }
  const itemCount = u16(payload, off);
  off += 2;
  for (let i = 0; i < itemCount; i++, off += 6) {
    const entityId = u32(payload, off), chess = u16(payload, off + 4);
    if (!entityId || !itemIds.has(chess) || seen.has(entityId)) return null;
    seen.add(entityId);
    items.push({ entityId, chess });
  }
  const count = u16(payload, rosterEnd + 2), end = rosterEnd + 4 + 10 * count;
  if (count > 40 || end > payload.length) return null;
  const units: UnitPos[] = [];
  const seenUnits = new Set<number>();
  for (let i = 0; i < count; i++) {
    const at = rosterEnd + 4 + 10 * i, e = u32(payload, at), f = payload[at + 9];
    if (!e) return null;
    // 召唤物 / 装置（f=3）会与所属干员共用实体号，且同一干员可有多个召唤物，只校验本体实体唯一。
    if (f !== 3) {
      if (seenUnits.has(e)) return null;
      seenUnits.add(e);
    }
    units.push({ e, x: i16(payload, at + 4), y: i16(payload, at + 6), d: payload[at + 8], f });
  }
  return { roster: { chars, items, start, end: rosterEnd }, units, end };
}

/** 327：3 字节头 + 每条 10 字节。 */
export function parseLayout(payload: Buffer): UnitPos[] | null {
  if (payload.length < 3) return null;
  const count = payload[2];
  if (payload.length !== 3 + 10 * count) return null;
  const units: UnitPos[] = [];
  for (let k = 0; k < count; k++) {
    const base = 3 + 10 * k;
    units.push({
      e: u32(payload, base),
      x: i16(payload, base + 4),
      y: i16(payload, base + 6),
      d: payload[base + 8],
      f: payload[base + 9],
    });
  }
  return units;
}

/** 货架：354 在偏移 19、306 在偏移 12；302 段里用 parseSegHead 定位到的 shelf。 */
export function parseShop(payload: Buffer, offset = 19): Offer[] | null {
  if (payload.length < offset + 7) return null;
  const count = payload[offset];
  if (count < 1 || count > 6) return null;
  const offers: Offer[] = [];
  for (let i = 0; i < count; i++) {
    const base = offset + 1 + 5 * i;
    if (base + 5 > payload.length) return null;
    offers.push({
      index: payload[base],
      price: payload[base + 1],
      chess: payload.readUInt16BE(base + 2),
      flag: payload[base + 4],
    });
  }
  return offers;
}

/**
 * 300 号包（棋子表，约 37KB）：里面的条目是「长度前缀 + 字符串」，
 * 每个棋子的记录形如 `chess_char_5_diy1_a \0\x0F char_1050_chen3 ...`。
 * 这里只抽「自选编队槽位 → 干员 charId」——静态数据里没有，只在这局的包里。
 */
export function parseDiyMap(payload: Buffer): Map<string, string> {
  const out = new Map<string, string>();
  const text = payload.toString('latin1');
  const re = /chess_char_(\d+)_diy(\d+)_a/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    const after = m.index + m[0].length;
    if (after + 2 > text.length) continue;
    const len = text.charCodeAt(after) * 256 + text.charCodeAt(after + 1);
    if (len < 6 || len > 64) continue;
    const charId = text.substr(after + 2, len);
    // char_ + 数字 + _ + 后缀；同一槽位的 _a/_b（6 费/5 费）写的是同一个 charId
    // 6 费与 5 费的自选是两套编号（chess_char_6_diyN_a / chess_char_5_diyN_a），key 带上费用。
    // 同一个 key 出现两次且角色不同 → 说明我们对结构理解错了，宁可丢弃也别猜
    if (!/^char_\d+_[0-9a-z_]+$/.test(charId)) continue;
    const k = `${m[1]}:${m[2]}`;
    const prev = out.get(k);
    if (prev && prev !== charId) out.delete(k);
    else out.set(k, charId);
  }
  return out;
}

export interface ChessHeader {
  modeId: string;
  mapId: string;
  bossId?: string;
  hiddenBossId?: string;
  seed?: number;
}

export interface BanPoolSetData {
  /** 候选组索引（多人模式恒为 0；单人模式 0=左组，1=右组） */
  index: number;
  /** 本组被 Ban 的盟约列表（保持服务端顺序） */
  bannedBonds: string[];
  /** 每个被 Ban 盟约对应的服务端权威被 Ban 棋子 identifier 列表 */
  bannedMap: Map<string, number[]>;
}

export interface RoomBanPoolData {
  /** 房间服 s2c:802 偏移 +8 状态码（4=集结, 5=确认Ban位, 6=选策略, 10=选DIY, 7=就绪, 8=进战斗服） */
  state: number;
  modeId: string;
  /** state=8 时附带的战斗服地址（如 `203.0.113.10:6101`） */
  battleAddr: string | null;
  /** 本局 Ban 位候选组（多人 1 组；单人 2 组） */
  sets: BanPoolSetData[];
}

export interface ChessBanPoolData {
  /** s2c:300 顶部声明的本局被 Ban 盟约列表 */
  bannedBonds: string[];
  /** 玩家段中的服务端权威 `bondId -> bannedChessIdentifiers[]` 映射（可能为空，此时可按核心/特质规则兜底） */
  bannedMap: Map<string, number[]>;
}

export function parseChessHeader(payload: Buffer): ChessHeader | null {
  let offset = 0;
  const tokens: string[] = [];
  for (let index = 0; index < 2; index++) {
    if (offset + 2 > payload.length) return null;
    const length = u16(payload, offset);
    offset += 2;
    if (length < 1 || length > 64 || offset + length > payload.length) return null;
    tokens.push(payload.toString('ascii', offset, offset + length));
    offset += length;
  }
  if (!/^mode_[a-z0-9_]+$/.test(tokens[0]) || !/^act3autochess_m\d{2}$/.test(tokens[1])) return null;
  const header: ChessHeader = { modeId: tokens[0], mapId: tokens[1] };
  // 紧随 modeId / mapId 之后依次为常规 Boss 与隐藏 Boss 的 id（可能为空串，如单人/无隐藏模式）。
  const bosses: string[] = [];
  for (let i = 0; i < 2; i++) {
    if (offset + 2 > payload.length) break;
    const length = u16(payload, offset);
    offset += 2;
    if (length > 64 || offset + length > payload.length) break;
    bosses.push(payload.toString('ascii', offset, offset + length));
    offset += length;
  }
  if (bosses[0] && /^boss_\d+$/.test(bosses[0])) header.bossId = bosses[0];
  if (bosses[1] && /^boss_\d+$/.test(bosses[1])) header.hiddenBossId = bosses[1];
  if (bosses.length === 2 && offset + 4 <= payload.length) header.seed = u32(payload, offset);
  return header;
}

export function parseChessMapId(payload: Buffer): string | null {
  return parseChessHeader(payload)?.mapId ?? null;
}

export interface ChessPlayerProfile {
  seat: number;
  uid: string;
  nick: string;
  nickNum: string;
  avatarType: string;
  avatarId: string;
  assistantCharId: string;
  namecardId: string;
  initialBandId: string;
}

/** 300 号包内每位玩家编队池中的单名干员配置（含潜能、技能、模组、练度乘区与自选盟约）。 */
export interface ChessOperatorLoadout {
  /** 棋子键（如 `chess_char_6_08_a` / `chess_char_5_diy1_a`） */
  chessId: string;
  /** 干员 ID（如 `char_4133_logos`） */
  charId: string;
  /** 升变形态 ID（如阿米娅医疗 `char_1037_amiya3`，常规为空串） */
  tmplId: string;
  /** 卫戍练度乘区效果 ID（`aceffect_char_1..4`，无练度时为空串） */
  cultivateEffectId: string;
  /** 装备模组 ID（如 `uniequip_003_logos`，未装备或无模组为空串） */
  currentEquip: string;
  /** 时装 ID */
  skinId: string;
  /** 棋子来源类型（0=普通, 1=替补, 2=预设, 3=自选 DIY, 4=常规预设） */
  charType: number;
  /** 原始潜能索引（0..5，对应游戏内 1..6 潜） */
  potentialRank: number;
  /** 原始技能索引（0..2，对应 1..3 技能） */
  skillIndex: number;
  /** 额外盟约列表（自选干员携带实际所属盟约，如 `['yanShip']`） */
  bondList: string[];
}

export interface ChessPlayerLoadouts {
  seat: number;
  uid: string;
  entries: ChessOperatorLoadout[];
}

function readUtf8Str(buf: Buffer, off: number, maxLen = 256): { str: string; next: number } | null {
  if (off < 0 || off + 2 > buf.length) return null;
  const len = u16(buf, off);
  if (len > maxLen || off + 2 + len > buf.length) return null;
  return { str: buf.toString('utf8', off + 2, off + 2 + len), next: off + 2 + len };
}

function readBondBanMapAt(buf: Buffer, off: number): { bonds: string[]; map: Map<string, number[]>; next: number } | null {
  if (off < 0 || off + 2 > buf.length) return null;
  const bondCount = u16(buf, off);
  if (bondCount < 1 || bondCount > 24) return null;
  let p = off + 2;
  const bonds: string[] = [];
  const map = new Map<string, number[]>();
  for (let i = 0; i < bondCount; i++) {
    const bStr = readUtf8Str(buf, p, 32);
    if (!bStr || !/^[a-zA-Z]+Ship$/.test(bStr.str) || map.has(bStr.str)) return null;
    p = bStr.next;
    if (p + 2 > buf.length) return null;
    const n = u16(buf, p);
    p += 2;
    if (n > 40 || p + 2 * n > buf.length) return null;
    const ids: number[] = [];
    for (let k = 0; k < n; k++) {
      ids.push(u16(buf, p));
      p += 2;
    }
    bonds.push(bStr.str);
    map.set(bStr.str, ids);
  }
  return { bonds, map, next: p };
}

/**
 * 解析房间服 `s2c:802`（端口 6000-6009）：
 * - `state >= 5` 起，每位玩家段内均携带 `[u16 setCount][u8 idx][u16 bondCount][str bondId][u16 n][u16 chessIdent * n]...`；
 * - 多人模式 `setCount = 1`；单人模式 `setCount = 2`（对应 1/3 确认界面可二选一的左/右两组核心盟约）。
 */
export function parseRoomBanPool(payload: Buffer): RoomBanPoolData | null {
  if (payload.length < 18) return null;
  const state = payload[8];
  const modeTok = readUtf8Str(payload, 11, 64);
  if (!modeTok || !/^mode_[a-z0-9_]+$/.test(modeTok.str)) return null;
  const latin = payload.toString('latin1');
  const addrMatch = /\b\d{1,3}(?:\.\d{1,3}){3}:61\d\d\b/.exec(latin);
  const battleAddr = addrMatch ? addrMatch[0] : null;
  if (state < 5) {
    return { state, modeId: modeTok.str, battleAddr, sets: [] };
  }

  for (let off = modeTok.next; off + 8 < payload.length; off++) {
    const setCount = u16(payload, off);
    if (setCount < 1 || setCount > 4) continue;
    let p = off + 2;
    const sets: BanPoolSetData[] = [];
    let ok = true;
    for (let s = 0; s < setCount; s++) {
      if (p + 3 > payload.length || payload[p] !== s) {
        ok = false;
        break;
      }
      p += 1;
      const parsed = readBondBanMapAt(payload, p);
      if (!parsed) {
        ok = false;
        break;
      }
      sets.push({ index: s, bannedBonds: parsed.bonds, bannedMap: parsed.map });
      p = parsed.next;
    }
    if (ok && sets.length === setCount) {
      return { state, modeId: modeTok.str, battleAddr, sets };
    }
  }
  return { state, modeId: modeTok.str, battleAddr, sets: [] };
}

/**
 * 解析战斗服 `s2c:300`（端口 6100-6109）中的本局 Ban 位：
 * - 头部紧跟 `modeId / mapId / boss1 / boss2 / seed(u32) / flag(u8)` 后为 `[u16 count][str *Ship] * count`；
 * - 随后玩家段内携带权威 `bondId -> bannedChessIdentifiers[]` 映射表（与赛前 `s2c:802` 100% 一致）。
 */
export function parseChessBanPool(payload: Buffer): ChessBanPoolData | null {
  let off = 0;
  for (let i = 0; i < 4; i++) {
    const tok = readUtf8Str(payload, off, 64);
    if (!tok) return null;
    if (i === 0 && !/^mode_[a-z0-9_]+$/.test(tok.str)) return null;
    if (i === 1 && !/^act3autochess_m\d{2}$/.test(tok.str)) return null;
    off = tok.next;
  }
  if (off + 7 > payload.length) return null;
  off += 5; // seed(u32) + flag(u8)
  const count = u16(payload, off);
  off += 2;
  if (count < 1 || count > 24) return null;
  const bannedBonds: string[] = [];
  for (let i = 0; i < count; i++) {
    const bStr = readUtf8Str(payload, off, 32);
    if (!bStr || !/^[a-zA-Z]+Ship$/.test(bStr.str)) return null;
    bannedBonds.push(bStr.str);
    off = bStr.next;
  }
  const expectedSet = new Set(bannedBonds);
  let bannedMap = new Map<string, number[]>();
  for (let p = off; p + 8 < payload.length; p++) {
    if (u16(payload, p) !== bannedBonds.length) continue;
    const parsed = readBondBanMapAt(payload, p);
    if (!parsed) continue;
    if (parsed.bonds.every((b) => expectedSet.has(b))) {
      bannedMap = parsed.map;
      break;
    }
  }
  return { bannedBonds, bannedMap };
}

/**
 * 解析 300 号包内全队 4 名玩家的干员配置池：
 * 每名干员条目严格按 `[chessId][charId][tmplId][cultivateEffectId][currentEquip][skinId]`
 * `+ [charType:u8][potentialRank:u8][skillIndex:u8][bondCount:u16 + bondList][tail:u8]` 编码，
 * 读完 `poolCount` 条后紧跟该玩家的 `band_*` 初始策略字符串（以此作为完整边界校验）。
 */
export function parseChessLoadouts(payload: Buffer): ChessPlayerLoadouts[] {
  if (payload.length < 32) return [];
  const latin = payload.toString('latin1');
  const out: ChessPlayerLoadouts[] = [];
  const seenSeat = new Set<number>();
  for (const m of latin.matchAll(/\d{4,16}/g)) {
    const pos = m.index;
    if (pos < 2 || u16(payload, pos - 2) !== m[0].length) continue;
    const afterUid = pos + m[0].length;
    if (afterUid + 18 > payload.length) continue;
    const seat = payload[afterUid];
    const poolCount = u16(payload, afterUid + 1);
    if (seat < 1 || seat > 4 || seenSeat.has(seat) || poolCount < 10 || poolCount > 250) continue;
    const firstKey = readUtf8Str(payload, afterUid + 3, 64);
    if (!firstKey || !firstKey.str.startsWith('chess_char_')) continue;

    let off = afterUid + 3;
    const entries: ChessOperatorLoadout[] = [];
    let valid = true;
    for (let i = 0; i < poolCount; i++) {
      const chessId = readUtf8Str(payload, off, 64);
      const charId = chessId ? readUtf8Str(payload, chessId.next, 64) : null;
      const tmplId = charId ? readUtf8Str(payload, charId.next, 64) : null;
      const cultivateEffectId = tmplId ? readUtf8Str(payload, tmplId.next, 64) : null;
      const currentEquip = cultivateEffectId ? readUtf8Str(payload, cultivateEffectId.next, 64) : null;
      const skinId = currentEquip ? readUtf8Str(payload, currentEquip.next, 128) : null;
      if (!chessId || !charId || !tmplId || !cultivateEffectId || !currentEquip || !skinId) {
        valid = false;
        break;
      }
      if (!chessId.str.startsWith('chess_char_') || !charId.str.startsWith('char_')) {
        valid = false;
        break;
      }
      off = skinId.next;
      if (off + 5 > payload.length) {
        valid = false;
        break;
      }
      const charType = payload[off++];
      const potentialRank = payload[off++];
      const skillIndex = payload[off++];
      const bondCount = u16(payload, off);
      off += 2;
      if (potentialRank > 5 || (skillIndex > 2 && skillIndex !== 255) || bondCount > 16) {
        valid = false;
        break;
      }
      const bondList: string[] = [];
      for (let j = 0; j < bondCount; j++) {
        const b = readUtf8Str(payload, off, 64);
        if (!b || !b.str) {
          valid = false;
          break;
        }
        bondList.push(b.str);
        off = b.next;
      }
      if (!valid || off + 1 > payload.length) {
        valid = false;
        break;
      }
      off += 1; // 尾部保留字节（实测恒为 0）
      entries.push({
        chessId: chessId.str,
        charId: charId.str,
        tmplId: tmplId.str,
        cultivateEffectId: cultivateEffectId.str,
        currentEquip: currentEquip.str,
        skinId: skinId.str,
        charType,
        potentialRank,
        skillIndex,
        bondList,
      });
    }
    if (!valid) continue;
    // 读完整个编队池后必须紧跟该玩家的初始策略 id（band_*），防止截断/误定位。
    const bandToken = readUtf8Str(payload, off, 64);
    if (!bandToken || !/^band_[a-z0-9_]+$/.test(bandToken.str)) continue;
    seenSeat.add(seat);
    out.push({ seat, uid: m[0], entries });
  }
  return out.sort((a, b) => a.seat - b.seat);
}

/**
 * 解析 300 号包内的全队玩家档案：
 * 每位玩家段以 `[u16 uidLen][ASCII uid][seat:u8(1..4)][u16 poolCount][chess_char_...]` 开头，
 * 随后携带 `band_*`（初始策略）、`nickName`、`#编号`、头像与名片 ID。
 * 注意：包内玩家顺序未必按 1–4 排列，必须以 uid 后的显式 seat 字节定位座位。
 */
export function parseChessPlayers(payload: Buffer): ChessPlayerProfile[] {
  if (payload.length < 32) return [];
  const latin = payload.toString('latin1');
  const anchors: Array<{ uid: string; seat: number; start: number }> = [];
  for (const m of latin.matchAll(/\d{4,16}/g)) {
    const pos = m.index;
    if (pos < 2 || u16(payload, pos - 2) !== m[0].length) continue;
    const afterUid = pos + m[0].length;
    if (afterUid + 18 > payload.length) continue;
    const seat = payload[afterUid];
    const poolCount = u16(payload, afterUid + 1);
    if (seat < 1 || seat > 4 || poolCount < 10 || poolCount > 250) continue;
    const firstKey = readUtf8Str(payload, afterUid + 3, 64);
    if (!firstKey || !firstKey.str.startsWith('chess_char_')) continue;
    anchors.push({ uid: m[0], seat, start: afterUid + 3 });
  }
  const out: ChessPlayerProfile[] = [];
  const seenSeat = new Set<number>();
  for (let i = 0; i < anchors.length; i++) {
    const a = anchors[i];
    if (seenSeat.has(a.seat)) continue;
    const limit = i + 1 < anchors.length ? anchors[i + 1].start : payload.length;
    const slice = payload.subarray(a.start, limit).toString('latin1');
    const bm = /band_[a-z0-9_]+/.exec(slice);
    if (!bm) continue;
    const bPos = a.start + bm.index;
    if (bPos < 2 || u16(payload, bPos - 2) !== bm[0].length) continue;
    const nick = readUtf8Str(payload, bPos + bm[0].length, 96);
    const nickNum = nick ? readUtf8Str(payload, nick.next, 16) : null;
    if (!nick || !nickNum || !/^\d{1,6}$/.test(nickNum.str)) continue;
    const avType = readUtf8Str(payload, nickNum.next, 32);
    const avId = avType ? readUtf8Str(payload, avType.next, 128) : null;
    const assistChar = avId ? readUtf8Str(payload, avId.next, 128) : null;
    const assistSkin = assistChar ? readUtf8Str(payload, assistChar.next, 128) : null;
    let namecardId = '';
    if (assistSkin) {
      const nc = readUtf8Str(payload, assistSkin.next + 5, 128);
      if (nc && /^nc_[a-zA-Z0-9_]+$/.test(nc.str)) namecardId = nc.str;
    }
    seenSeat.add(a.seat);
    out.push({
      seat: a.seat,
      uid: a.uid,
      nick: nick.str,
      nickNum: nickNum.str,
      avatarType: avType?.str ?? '',
      avatarId: avId?.str ?? '',
      assistantCharId: assistChar?.str ?? '',
      namecardId,
      initialBandId: bm[0],
    });
  }
  return out.sort((a, b) => a.seat - b.seat);
}

/**
 * 提取 `s2c:300` 最后一个玩家 `bannedMap` 之后内嵌的 `s2c:302` 状态快照（重连时服务器不再单独发 302，
 * 直接把当前回合阶段、棋盘/备战席/商店、盟约表、波次敌人与附加敌人都嵌在 300 尾部）。
 * 若传入 `validTypes`，还会同步剥离紧贴包尾的随机出怪类型数组，使返回切片与标准 `s2c:302` 字节布局一致。
 */
export function parseChessSyncTail(payload: Buffer, validTypes?: ReadonlySet<string>): Buffer | null {
  let off = 0;
  for (let i = 0; i < 4; i++) {
    const tok = readUtf8Str(payload, off, 64);
    if (!tok) return null;
    if (i === 0 && !/^mode_[a-z0-9_]+$/.test(tok.str)) return null;
    if (i === 1 && !/^act3autochess_m\d{2}$/.test(tok.str)) return null;
    off = tok.next;
  }
  if (off + 7 > payload.length) return null;
  off += 5; // seed(u32) + flag(u8)
  const count = u16(payload, off);
  off += 2;
  if (count < 1 || count > 24) return null;
  const expectedSet = new Set<string>();
  for (let i = 0; i < count; i++) {
    const bStr = readUtf8Str(payload, off, 32);
    if (!bStr || !/^[a-zA-Z]+Ship$/.test(bStr.str)) return null;
    expectedSet.add(bStr.str);
    off = bStr.next;
  }
  let lastEnd = -1;
  for (let p = off; p + 8 < payload.length; p++) {
    if (u16(payload, p) !== count) continue;
    const parsed = readBondBanMapAt(payload, p);
    if (!parsed) continue;
    if (parsed.bonds.every((b) => expectedSet.has(b))) {
      lastEnd = parsed.next;
      p = parsed.next - 1;
    }
  }
  if (lastEnd < 0 || lastEnd + 11 > payload.length) return null;
  let tailEnd = payload.length;
  if (validTypes?.size) {
    const footer = findChessEnemyTypes(payload, validTypes);
    if (footer && footer.offset > lastEnd) tailEnd = footer.offset;
  }
  if (tailEnd - lastEnd < 11) return null;
  return payload.subarray(lastEnd, tailEnd);
}

/**
 * 定位 300 号包尾部固定携带的随机出怪类型数组：`[u16 count][u16 len + ASCII type] * count`。
 */
function findChessEnemyTypes(
  payload: Buffer,
  validTypes: ReadonlySet<string>,
): { offset: number; types: string[] } | null {
  if (!validTypes.size || payload.length < 6) return null;
  const start = Math.max(0, payload.length - 96);
  for (let off = start; off <= payload.length - 4; off++) {
    const count = u16(payload, off);
    if (count < 1 || count > 6) continue;
    let p = off + 2;
    const list: string[] = [];
    let ok = true;
    for (let i = 0; i < count; i++) {
      if (p + 2 > payload.length) { ok = false; break; }
      const len = u16(payload, p);
      p += 2;
      if (len < 2 || len > 24 || p + len > payload.length) { ok = false; break; }
      const token = payload.toString('ascii', p, p + len);
      p += len;
      if (!validTypes.has(token) || list.includes(token)) { ok = false; break; }
      list.push(token);
    }
    if (ok && p === payload.length) return { offset: off, types: list };
  }
  return null;
}

/**
 * 300 号包尾部固定携带本局随机的 3 种出怪类型：
 * `[u16 count][u16 len + ASCII type] * count`（紧贴包尾，如 `REFLECTION / CRITIC / TIMES`）。
 */
export function parseChessEnemyTypes(payload: Buffer, validTypes: ReadonlySet<string>): string[] {
  return findChessEnemyTypes(payload, validTypes)?.types ?? [];
}

export interface DecisionHeader {
  options: string[];
  eventId?: string;
}

/**
 * 解析 `s2c:302` 决策阶段（`code = 2`）头部的候选池：
 * `[u8 seat][u8 code=2][u8 round][8B deadline][u16 playerCount][14B × playerCount]`
 * 之后为 `[u32 flag][u16 optionCount]([u16 len][ASCII id][u8 idx][u8 pickedBy]) × optionCount`。
 * 多人模式为 6 选 1，单人模式为 3 选 1（兼容 1..12 个候选项）。
 */
export function parseDecisionPool(payload: Buffer): DecisionHeader | null {
  if (payload.length < 19 || payload[1] !== 2) return null;
  const playerCount = u16(payload, 11);
  if (playerCount < 1 || playerCount > 8) return null;
  let off = 13 + playerCount * 14;
  if (off + 6 > payload.length) return null;
  const flag = u32(payload, off);
  if (flag === 0 || flag > 16) return null;
  off += 4;
  const optCount = u16(payload, off);
  off += 2;
  if (optCount < 1 || optCount > 12) return null;
  const options: string[] = [];
  for (let i = 0; i < optCount; i++) {
    if (off + 2 > payload.length) return null;
    const len = u16(payload, off);
    off += 2;
    if (len < 3 || len > 64 || off + len + 2 > payload.length) return null;
    const id = payload.toString('ascii', off, off + len);
    if (!/^[a-zA-Z0-9_]+$/.test(id)) return null;
    off += len;
    const idx = payload[off++];
    const picked = payload[off++];
    if (idx !== i || (picked > 4 && picked !== 0xff)) return null;
    options.push(id);
  }
  let eventId: string | undefined;
  if (off + 2 <= payload.length) {
    const orderCount = u16(payload, off);
    const afterOrder = off + 2 + orderCount * 2;
    if (orderCount >= 1 && orderCount <= 8 && afterOrder + 2 <= payload.length) {
      const evLen = u16(payload, afterOrder);
      if (evLen >= 3 && evLen <= 64 && afterOrder + 2 + evLen <= payload.length) {
        const ev = payload.toString('ascii', afterOrder + 2, afterOrder + 2 + evLen);
        if (/^[a-zA-Z0-9_]+$/.test(ev)) eventId = ev;
      }
    }
  }
  return { options, ...(eventId ? { eventId } : {}) };
}

/**
 * 把 302 头部（第一个玩家段之前）里的「长度前缀字符串」按顺序取出来。
 * 头部内容形如：3/6 个候选 id + `enemy_initial_10` / `bossInitial_3` / `artifact_paid_5` 之类的标记。
 * 具体哪些是候选、属于哪一类（悬赏/装备/机变）由引擎判断——那里才有名字表。
 */
export function parseHeaderTokens(payload: Buffer, limitOffset: number): string[] {
  const end = Math.max(0, Math.min(limitOffset, payload.length));
  // 直接按文本扫：头部里字符串之间夹着长度前缀和二进制，逐字节走一旦错位会整个跳过若干项
  // （实测会漏掉前两个候选）。正则扫一遍最稳，顺序天然保留。
  const text = payload.subarray(0, end).toString('latin1');
  return [...text.matchAll(/[a-z][a-z0-9_]{3,}/g)].map((m) => m[0]);
}

/** 波次预览里的一条：哪种敌人、这一波来几只 */
export interface WaveEntry {
  id: string;
  /** 这一条里有几只（实测与实战击杀数逐回合吻合） */
  count: number;
  /** 序号（0 起，同一波内连续；跨回合不连续，别当索引） */
  index: number;
  /** 条目自带的回合号（= 302 的回合，用来校验没取错包） */
  round: number;
}

/**
 * 「每波敌人预览」：回合开始那条 302 的头部（第一个玩家段之前）会列本回合要来的敌人。
 *
 * 每条是 `u16 长度前缀(大端) + 敌人 id + [序号][数量][回合][?]`，
 * 数量与实战的击杀+漏怪逐回合吻合（R1 3=3、R2 6=6、R5 12=12、R8 23=23、R10 30=30…），
 * 差 1~2 的是悬赏加进来的那只怪（不在预览里）。
 *
 * 列表前面还有个 u8 组数，`enemy_initial_N` / `bossInitial_N` 这类标记要排除。
 */
export function parseWave(payload: Buffer, limitOffset: number, round: number): WaveEntry[] {
  const end = Math.max(0, Math.min(limitOffset, payload.length));
  const text = payload.subarray(0, end).toString('latin1');
  const out: WaveEntry[] = [];
  for (const m of text.matchAll(/enemy_[0-9][0-9a-z_]*/g)) {
    const at = m.index + m[0].length;
    if (at + 2 > end) continue;
    const count = payload[at + 1];
    if (!count || count > 60) continue;
    // 条目自带的回合号和 302 的对不上，说明这段不是「本回合的敌人表」
    if (payload[at + 2] !== round) continue;
    out.push({ id: m[0], index: payload[at], count, round });
  }
  return out;
}

export interface SpawnPlanEntry extends WaveEntry {
  /** 协议里的敌人类型枚举编号 */
  enemyType: number;
}

/**
 * 解析 c2s 303（开局 R1 加载阶段客户端上报的全 15 回合出怪计划）。
 *
 * 布局：`u16 数量` + 每条 `[enemyType:u8][len:u16 + enemyId][actionIndex:i8][count:u8][round:u8]`。
 * 历史录包实测：全部 15 回合的 `(actionIndex, enemyId, count)` 与后续各回合 302 头部 100% 一致。
 */
export function parseSpawnPlan(payload: Buffer): SpawnPlanEntry[] | null {
  if (payload.length < 2) return null;
  const total = u16(payload, 0);
  if (!total || total > 2000) return null;
  let off = 2;
  const out: SpawnPlanEntry[] = [];
  for (let i = 0; i < total; i++) {
    if (off + 3 > payload.length) return null;
    const enemyType = payload[off++];
    const len = u16(payload, off);
    off += 2;
    if (len < 1 || len > 128 || off + len + 3 > payload.length) return null;
    const id = payload.toString('ascii', off, off + len);
    off += len;
    if (!/^enemy_[0-9a-z_]+$/.test(id)) return null;
    const index = payload.readInt8(off++);
    const count = payload[off++];
    const round = payload[off++];
    if (!count || count > 250 || round < 1 || round > 30) return null;
    out.push({ id, index, count, round, enemyType });
  }
  return off === payload.length ? out : null;
}

/** 一条指令记录：id + 紧随其后的 13 字节状态 */
export interface CommandToken {
  id: string;
  /** 记录在包里的起点（调试用） */
  at: number;
  /** 第 2 字节：这一局实际要花的资金（打包速递/流动乐章这类会随回合变） */
  cost: number;
  /** 第 3 字节：**本回合已使用次数**（每回合重置：精巧设计 2 次 → 用一次变 1、两次变 2，新回合回 0） */
  used: number;
  /** 第 4 字节：次数上限（= skillInfoDataDict 的 skillAvailCount，被动是 0） */
  limit: number;
}

export interface CommandBlock {
  current: CommandToken | null;
  choices: CommandToken[];
  choiceEvent: 'skill_change_1' | 'skill_change_2' | null;
}

function isCommandTail(payload: Buffer, end: number): boolean {
  // 13 字节指令状态尾：[flag: 0|1][cost][used][limit][readyRound/cd][0 0 0][type][0 0 0][tail]
  // 注意 end+4（冷却/就绪回合）可能非 0（如私募基金 aceffect_band_80 实测为 0x0f），不能卡死为 0。
  return (
    end + 13 <= payload.length &&
    payload[end] <= 1 &&
    payload[end + 5] === 0 &&
    payload[end + 6] === 0 &&
    payload[end + 7] === 0 &&
    payload[end + 9] === 0 &&
    payload[end + 10] === 0 &&
    payload[end + 11] === 0
  );
}

/**
 * 抽出包里的指令记录（`aceffect_band_N`）。
 *
 * 两类位置都用这一个函数：
 *   - **306 / 354**（本机状态）：正常只有 1 条（当前指令）；投机骰子的三选一开着时，
 *     前面会多出 3 条候选，最后一条仍是当前指令。
 *   - **302**（全队同步）：每个玩家的段落尾部各 1 条，就是那个人当前的指令。
 *
 * 字符串前面有 u16（**大端**）长度前缀，但用正则从文本里扫更稳（前缀错位也不会漏项）。
 * 记录尾部固定 13 字节：`[1][费用][已用次数][上限][0 0 0 0][1][0 0 0 1]`。
 * ⚠️ 三选一候选那几条用的是另一套尾巴（`[序号][0]`），所以候选的次数要从静态表取。
 */
export function parseCommandTokens(payload: Buffer): CommandToken[] {
  const text = payload.toString('latin1');
  const out: CommandToken[] = [];
  for (const m of text.matchAll(/aceffect_band_[0-9a-z]+/g)) {
    const end = m.index + m[0].length;
    out.push({
      id: m[0],
      at: m.index,
      cost: payload[end + 1] ?? 0,
      used: payload[end + 2] ?? 0,
      limit: payload[end + 3] ?? 0,
    });
  }
  return out;
}

/**
 * 按字节结构拆解 `[start, end)` 区间内的指令区，区分三类 token：
 *   1. **候选指令（`choice`）**：2–3 条连续 `[u16 len] aceffect_band_* [idx:0..k-1][0x00]`，紧接 `skill_change_1` / `skill_change_2`；
 *   2. **干员标记引用（`mark`）**：如 `aceffect_band_90` / `aceffect_band_87` 后紧跟 `u32 entityId` 与下一条 `aceffect_band_*`，无 13 字节状态尾；
 *   3. **当前指令（`current`）**：后接 13 字节指令状态尾。
 *
 * `mode`:
 *   - `'first'`：用于 `s2c:302` 玩家段尾，防止中间漏段时串读到下一名玩家的指令；
 *   - `'last'`：用于单人 `s2c:306` / `s2c:354`，跳过前方干员标记引用取真正的当前指令。
 */
export function parseCommandBlock(
  payload: Buffer,
  start = 0,
  end = payload.length,
  mode: 'first' | 'last' = 'first',
): CommandBlock {
  const lo = Math.max(0, Math.min(start, payload.length));
  const hi = Math.max(lo, Math.min(end, payload.length));
  if (hi <= lo) return { current: null, choices: [], choiceEvent: null };

  const slice = payload.subarray(lo, hi).toString('latin1');
  const tokens: Array<CommandToken & { end: number; tailValid: boolean }> = [];
  for (const m of slice.matchAll(/aceffect_band_[0-9a-z]+/g)) {
    const absAt = lo + m.index;
    const absEnd = absAt + m[0].length;
    tokens.push({
      id: m[0],
      at: absAt,
      end: absEnd,
      cost: payload[absEnd + 1] ?? 0,
      used: payload[absEnd + 2] ?? 0,
      limit: payload[absEnd + 3] ?? 0,
      tailValid: isCommandTail(payload, absEnd),
    });
  }

  let choices: CommandToken[] = [];
  let choiceEvent: 'skill_change_1' | 'skill_change_2' | null = null;
  let choiceEventAt = -1;
  let choiceEventEnd = -1;
  const choiceSet = new Set<number>();

  const hasLenPrefix = (absAt: number, len: number): boolean =>
    absAt >= 2 && u16(payload, absAt - 2) === len;

  for (const m of slice.matchAll(/skill_change_([12])/g)) {
    const scAt = lo + m.index;
    const scLen = m[0].length;
    const scEnd = scAt + scLen;
    if (!hasLenPrefix(scAt, scLen)) continue;

    // 从紧贴 skill_change_* 前方 4 字节（[idx][0x00][u16 scLen]）倒推 2–3 条连续候选
    const lastIdx = tokens.findIndex(
      (t) => t.end + 4 === scAt && payload[t.end + 1] === 0 && hasLenPrefix(t.at, t.id.length),
    );
    if (lastIdx < 0) continue;
    const chain = [tokens[lastIdx]];
    let cur = tokens[lastIdx];
    for (let step = 0; step < 3; step++) {
      const wantIdx = payload[cur.end] - 1;
      if (wantIdx < 0) break;
      const prevTok = tokens.find(
        (t) =>
          t.end + 4 === cur.at &&
          payload[t.end] === wantIdx &&
          payload[t.end + 1] === 0 &&
          hasLenPrefix(t.at, t.id.length),
      );
      if (!prevTok) break;
      chain.unshift(prevTok);
      cur = prevTok;
    }
    if (chain.length >= 2 && chain.length <= 3 && payload[chain[0].end] === 0) {
      choices = chain.map(({ id, at, cost, used, limit }) => ({ id, at, cost, used, limit }));
      choiceEvent = m[1] === '1' ? 'skill_change_1' : 'skill_change_2';
      choiceEventAt = scAt;
      choiceEventEnd = scEnd;
      for (const c of chain) choiceSet.add(c.at);
      if (mode === 'first') break;
    }
  }

  const rest = tokens.filter((t) => !choiceSet.has(t.at));
  const validCurrents = rest.filter((t) => t.tailValid);
  let picked: (typeof tokens)[number] | null = null;
  if (mode === 'first') {
    const pool = validCurrents.length ? validCurrents : rest;
    if (choiceEventAt >= 0) {
      // 若本玩家已存在合法 13 字节状态尾且位于后面的 choice 块之前，说明后面的 choice 属于漏解析段头的下一名玩家
      const firstValid = validCurrents[0];
      if (firstValid && choices.length && firstValid.at < choices[0].at) {
        picked = firstValid;
      } else {
        // 前方无合法状态尾时，只在 choiceEvent 之后找 current，避免前方干员标记反噬清空合法 choices
        picked = pool.find((t) => t.at > choiceEventEnd) ?? null;
      }
    } else {
      picked = pool[0] ?? null;
    }
  } else if (validCurrents.length) {
    picked = validCurrents[validCurrents.length - 1];
  } else if (choiceEventEnd >= 0) {
    const after = rest.filter((t) => t.at > choiceEventEnd);
    picked = after.length ? after[after.length - 1] : null;
  } else {
    picked = rest[rest.length - 1] ?? null;
  }

  // 若选中的 current 位于 choice block 之前，则丢弃错位的 choice block
  if (picked && choiceEventAt >= 0 && picked.at < choiceEventAt) {
    choices = [];
    choiceEvent = null;
  }

  return {
    current: picked ? { id: picked.id, at: picked.at, cost: picked.cost, used: picked.used, limit: picked.limit } : null,
    choices,
    choiceEvent,
  };
}

/** 段头：货架前 16 字节 = 00 00 00 X | seat | 00 | hp | round | level | gold | price | 01 | 0 0 0 0 */
export function readSegHead(payload: Buffer, shelf: number, verified = false): SegHead | null {
  if (shelf < 16 || shelf > payload.length) return null;
  const head = payload.subarray(shelf - 16, shelf);
  if (head[0] !== 0 || head[1] !== 0 || head[2] !== 0) return null;
  if (head[4] < 1 || head[4] > 4 || head[5] !== 0) return null;
  // 只有同段盟约表已完整校验时，才允许战斗期变化的状态字段。
  if (!verified) {
    if (head[11] !== 1) return null;
    for (let i = 12; i < 16; i++) if (head[i] !== 0) return null;
  }
  const hp = head[6];
  const round = head[7];
  const level = head[8];
  const gold = head[9];
  const price = head[10];
  if (!(hp <= 50 && (verified || hp > 0) && round >= 1 && round <= 30 && level >= 1 && level <= 6 &&
      (verified || (gold <= 99 && price >= 1 && price <= 30)))) {
    return null;
  }
  return { shelf, seat: head[4], hp, round, level, gold, price };
}

/** 拥有表起点往前退，定位本段货架再读段头。 */
export function parseSegHead(payload: Buffer, rosterOff: number): SegHead | null {
  for (let gap = 0; gap < 5; gap++) {
    for (let k = 3; k < 7; k++) {
      const shelf = rosterOff - gap - 5 * k - 1;
      if (shelf < 16) continue;
      const offers = parseShop(payload, shelf);
      if (!offers || offers.length !== k) continue;
      const idx = offers.map((o) => o.index).sort((a, b) => a - b);
      if (!idx.every((v, i) => v === i)) continue;
      const head = readSegHead(payload, shelf);
      if (head && head.round === payload[2]) return head;
    }
  }
  return null;
}

/** 拥有表为空时（第 1 回合刚开局）解不出段，只能靠段头本身认：扫所有偏移找 seat 对得上的头。 */
export function findLocalHead(payload: Buffer, seat: number, round: number): SegHead | null {
  for (let shelf = 16; shelf < payload.length; shelf++) {
    const head = readSegHead(payload, shelf);
    if (head && head.seat === seat && head.round === round) return head;
  }
  return null;
}

/** 302：每个玩家一段 = 货架 → 拥有表 → 布局；段间没有长度前缀，按「能整段解出来」定位。 */
export function parseTeamSync(
  payload: Buffer,
  charIds: Map<number, string>,
  itemIds: Map<number, string>,
): TeamSeg[] {
  const found = new Map<number, TeamSeg>();
  for (let off = 0; off < Math.max(0, payload.length - 16); off++) {
    const parsed = parseAt(payload, off, charIds, itemIds);
    if (!parsed) continue;
    const { chars, items, rosterEnd } = parsed;
    // 只要求有干员：早期回合大家都没装备，若要求 items 非空会把整段丢掉
    // （2026-11-21_21-55-46 这局 R1–R3 就是，4 段只剩带装备的 seat 1）
    if (!chars.length) continue;
    if (chars.some((c) => c.entityId >= 100000) || items.some((i) => i.entityId >= 100000)) continue;
    const owned = new Set<number>([...chars.map((c) => c.entityId), ...items.map((i) => i.entityId)]);
    for (const pad of [0, 1, 2, 3]) {
      const base = rosterEnd + pad;
      if (base + 2 > payload.length) break;
      const count = u16(payload, base);
      if (count < 1 || count > 40 || base + 2 + 10 * count > payload.length) continue;
      const units: UnitPos[] = [];
      let bad = false;
      for (let k = 0; k < count; k++) {
        const pos = base + 2 + 10 * k;
        const entityId = u32(payload, pos);
        if (entityId === 0 || entityId >= 100000) {
          bad = true;
          break;
        }
        units.push({ e: entityId, x: i16(payload, pos + 4), y: i16(payload, pos + 6), d: payload[pos + 8], f: payload[pos + 9] });
      }
      if (bad || units.length !== count) continue;
      if (units.filter((u) => owned.has(u.e)).length < 0.7 * count) continue;
      const segEnd = base + 2 + 10 * count;
      const keep = found.get(segEnd);
      if (!keep || chars.length + items.length > keep.chars.length + keep.items.length) {
        found.set(segEnd, { offset: off, chars, items, units, end: segEnd });
      }
      break;
    }
  }
  // 去假段：从别人段落中间切出来的「段」会落在某个真段的 [offset, end) 区间里。
  // 不处理的话一局 4 个玩家能切出 5~6 段，还可能顶掉真段。
  const byOffset = [...found.values()].sort((a, b) => a.offset - b.offset);
  const segs: TeamSeg[] = [];
  for (const seg of byOffset) {
    const inside = segs.find((k) => seg.offset >= k.offset && seg.end <= k.end);
    if (!inside) segs.push(seg);
  }
  // 最多 4 名玩家：超了说明还有误切，按有效干员数留最完整的 4 段
  if (segs.length > 4) {
    segs.sort((a, b) => b.chars.length + b.items.length - (a.chars.length + a.items.length));
    segs.length = 4;
    segs.sort((a, b) => a.offset - b.offset);
  }
  for (const seg of segs) {
    const head = parseSegHead(payload, seg.offset);
    if (head) seg.head = head;
  }
  return segs;
}

export type GamePhase = 'prematch' | 'prep' | 'battle' | 'waiting' | 'assist' | 'result';

/** 302 头：[座位（最终结算为 0）, AutoChessGameStateType, 回合, 截止时间(8)]。
 * 3/4/5/6/7 已由五局 act3 录包验证；数值含义与本地原生枚举一致。
 * 379、击杀和层数上报均不是阶段切换信号。
 */
export function parseGamePhase(payload: Buffer): { round: number; code: number; phase: GamePhase } | null {
  if (payload.length < 11 || payload[0] > 4 || payload[2] < 1 || payload[2] > 30) return null;
  const phases: Record<number, GamePhase> = {
    2: 'prep', 3: 'prep', 4: 'battle', 5: 'assist', 6: 'battle', 7: 'result', 8: 'result',
    100: 'waiting', 101: 'prep', 102: 'prep', 103: 'prep', 104: 'battle',
  };
  const code = payload[1], phase = phases[code];
  return phase ? { round: payload[2], code, phase } : null;
}

export interface PlayerStateRecord {
  seat: number;
  /** 终端等级（本数 1–6，实时随队友升本更新；部分测试构造包可为 0） */
  level: number;
  hp: number;
  /** AutoChessPlayerGameStateType: 0/1=加载, 2=休整, 3=就绪, 4=作战, 5=完成/等待 */
  state: number;
  /** 完美连胜（连续零漏怪波数，对应实机看板「完美连胜 N」） */
  perfectWinStreak: number;
  /** 不掉血连胜（含被协防兜住波次） */
  winStreak: number;
  /** 连败（连续掉血波数） */
  loseStreak: number;
}

/**
 * 310：u16 人数 + 每人 14 字节：
 * +0 seat(1..4), +3 level(终端本数), +4..5 hp(u16BE), +6 state(0..5),
 * +7 完美连胜(零漏怪), +8 不掉血连胜, +9 连败。
 */
export function parsePlayerState(payload: Buffer): PlayerStateRecord[] {
  if (payload.length < 2) return [];
  const count = payload.readUInt16BE(0);
  if (count < 1 || count > 4 || payload.length !== 2 + 14 * count) return [];
  const out: PlayerStateRecord[] = [];
  for (let k = 0; k < count; k++) {
    const at = 2 + 14 * k;
    const seat = payload[at];
    const level = payload[at + 3];
    const hp = payload.readUInt16BE(at + 4);
    const state = payload[at + 6];
    const perfectWinStreak = payload[at + 7];
    const winStreak = payload[at + 8];
    const loseStreak = payload[at + 9];
    if (seat < 1 || seat > 4 || level > 6 || state > 5 || out.some(p => p.seat === seat)) return [];
    out.push({ seat, level, hp, state, perfectWinStreak, winStreak, loseStreak });
  }
  return out;
}

/** 311 结算：回合号、离场列表、击杀数、存活数。 */
export function parseRoundResult(payload: Buffer): { round: number; kills: number; survivors: number } | null {
  if (payload.length < 8) return null;
  const round = payload[0];
  // 头部长度依回合而变（第 8 回合多 8 字节），这里只取「回合号 + 末尾 u16 存活数」的稳妥部分
  const survivors = payload.length >= 2 ? payload.readUInt16BE(payload.length - 2) : 0;
  return { round, kills: 0, survivors };
}

/** 335：逐击杀（9 字节：被杀 / 击杀者 / 计数）。 */
export function parseKill(payload: Buffer): { victim: number; killer: number; count: number } | null {
  if (payload.length < 9) return null;
  return { victim: u32(payload, 0), killer: u32(payload, 4), count: payload[8] };
}
