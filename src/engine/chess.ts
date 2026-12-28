/**
 * 静态数据：棋子号 → 名字 / 星级 / 装备效果。
 * 数据来自仓库里的 chess-id-map.zh_CN.json 与 item-effects.json（与 Python 版同一份）。
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

export interface ChessEntry {
  kind: 'char' | 'item';
  identifier: number;
  name: string;
  /** 干员的 charId（= 头像文件名）；装备没有 */
  charId?: string;
  /** 玩家未持有预设干员时的替补 charId（用于 300 包版本识别） */
  backupCharId?: string;
  upgradeChessId?: string;
  chessLevel?: number;
  desc?: string;
  /** 这个棋子属于哪些盟约（`siracusaShip` / `steadShip` …），同一棋子的 `_b` 版本一致 */
  bondIds?: string[];
}

/** 盟约（卫戍协议的羁绊）：激活门槛、是否记层数、激活方向，来自 data/covenants.zh_CN.json */
export interface BondDef {
  /** 当前赛季包内的盟约编号；不能跨赛季复用。 */
  identifier: number;
  activityId: string;
  version: string;
  name: string;
  /** 激活/强化人数门槛，升序（赛季盟约 [3,6]，常规 [2,3] 或 [2]） */
  tiers: number[];
  /** false = 游戏里没有层数（独行/绝技/协防/调和） */
  stack: boolean;
  /** above = 人数达标才生效；below = 人数「不超过」门槛（独行）；golden = 只数精锐干员（绝技） */
  mode: 'above' | 'below' | 'golden';
  /** 整备区（备战席）的干员也算激活人数 */
  bench: boolean;
  desc: string;
}

export interface ItemEffect {
  name: string;
  desc: string;
  consume: boolean;
}

export interface EnemyPoolTypeDef {
  code: string;
  name: string;
  countMulti: number | null;
  countSingle: number | null;
}

export interface EnemyPoolGroupDef {
  t: string;
  h: number;
  s: string;
  n: string[];
  e: string[];
}

export interface EnemyPoolData {
  typeOrder: string[];
  types: Record<string, EnemyPoolTypeDef>;
  groups: EnemyPoolGroupDef[];
  modes: Record<string, { single: boolean; normalMax: number }>;
}

/** 卫戍协议单条特质结构化叠层规则（由 sync-gamedata.js 从 garrisonDataDict 导出） */
export interface GarrisonRule {
  eventType: string;
  effectType: string;
  bb: Record<string, string | number>;
  desc: string;
}

export interface StackItemRule {
  name: string;
  effectId: string;
  timing: 'on_equip' | 'prep_fin' | 'in_battle_temp';
  count: number;
  maxPerBattle?: number;
  requiresActive: boolean;
}

export interface BandStackRule {
  name: string;
  timing: 'active_target' | 'active_sell' | 'extra_prep_fin' | 'trigger_gain' | 'battle_start_random' | 'in_battle_death';
  count: number;
  bondId?: string;
}

export interface AllyBuffRule {
  name: string;
  bonds: string[];
  count: number;
}

export interface AttributionRulesData {
  version: number;
  chessGarrisons: Record<string, string[]>;
  garrisons: Record<string, GarrisonRule>;
  giveBondItems: Record<string, string>;
  canGiveBondItems: number[];
  stackItems: Record<string, StackItemRule>;
  deputyBond: { bondId: string; tier1: number; tier2: number; tier2Count: number };
  investBond?: { bondId: string; tiers: Array<{ minStack: number; count: number }> };
  bands: Record<string, BandStackRule>;
  allyBuffs: Record<string, AllyBuffRule>;
  sellPrices: Record<string, { normal: number; golden: number }>;
  /** 自选编队干员 charId → 阵营归属盟约（补齐 DIY 槽位静态空盟约） */
  diyOperatorBonds?: Record<string, string[]>;
}

/** 卫戍协议干员官方特质（普通 / 精锐形态） */
export interface CharTraitInfo {
  name: string;
  av: string;
  tier: number;
  bonds: string[];
  normalDesc: string;
  eliteDesc: string;
}

/** 盟约下可搭配的干员目录条目 */
export interface BondMemberInfo {
  name: string;
  av: string;
  tier: number;
  bonds: string[];
}

/** 常规卡池（非精锐、非 DIY、非 0 阶）干员条目，用于精准计算被 Ban 盟约的剩余可用干员 */
export interface RegularPoolChar {
  chessKey: string;
  identifier: number;
  name: string;
  av: string;
  tier: number;
  bonds: string[];
}

export function cleanChessText(raw?: string | null): string {
  if (!raw) return '';
  return String(raw)
    .replace(/\\n/g, '\n')
    .replace(/<[@$][^<>]*>|<\/>/g, '')
    .replace(/[ \t]+\n/g, '\n')
    .trim();
}

export interface ChessVersionMeta {
  version: string;
  releasedAt: number;
}

/** 卫戍协议里的阿米娅固定是医疗形态，对局包与对照表仍写通用编号，这里只换头像 */
const avatarOf = (charId: string): string => (charId === 'char_002_amiya' ? 'char_1037_amiya3' : charId);

export interface ChessData {
  /** 当前数据所属游戏数据版本（如 'V3_1_1' / 'V3_1'） */
  version: string;
  /** 预设棋子键 → 允许出现的 charId 列表（[主 charId, 替补 backupCharId]，用于 300 包精确识别版本） */
  presetCharIds: Map<string, string[]>;
  /** 本仓库已加载的全部版本表（键为版本号如 'V3_1' / 'V3_1_1'，用于自动兼容旧版本录包） */
  versions: Map<string, ChessData>;
  /** 按上线时间升序排列的版本列表（供无 300 且包特征平局时按时间戳兜底） */
  versionOrder: ChessVersionMeta[];
  bosses: Map<string, {round:number; enemyId:string; name:string; level:string}>;
  /** 棋子号 → 标识键（chess_char_1_01_a） */
  charIds: Map<number, string>;
  itemIds: Map<number, string>;
  /** 标识键 → 名字 */
  names: Map<string, string>;
  /** 精锐（★b）形态的标识键 */
  upgraded: Set<string>;
  /** 精锐 → 基础 */
  upgradeOf: Map<string, string>;
  /** 标识键 → 棋子等级（干员用） */
  levels: Map<string, number>;
  /** 棋子号 → 道具效果 */
  effects: Map<number, ItemEffect>;
  /** 干员 charId → 中文名（character_table 导出的全量表） */
  charNames: Map<string, string>;
  /**
   * 自选编队槽位 → 干员 charId。**运行时**由 300 号包（棋子表）填进来：
   * 自选干员是玩家自己挑的，静态数据里没有名字，只有这一局的包才知道选了谁。
   */
  diySlotChar: Map<string, string>;
  /** 效果 id（enemyeffect_19_3 这种）→ 名字/说明，来自 effect-info.zh_CN.json */
  effectInfo: Map<string, { n: string; d: string; t?: string; en?: string; e?: string; coin?: number }>;
  /** 指令 id（aceffect_band_106）→ 指令名/策略角色名/策略id/策略总血量/类型/费用/次数/说明，来自 skill-info.zh_CN.json */
  skills: Map<string, { n: string; b?: string; bid?: string; hp?: number; t: string; c: number; k: number; d: string }>;
  /** 策略 id（band_survive / band_sarkazb）→ 策略角色名与初始总血量 */
  bands: Map<string, { id: string; name: string; totalHp: number | null }>;
  /** 敌人 id → 中文名，来自 enemy-names.zh_CN.json（波次预览用） */
  enemyNames: Map<string, string>;
  /** 棋子号 → 干员 charId（= 头像文件名，`assets/operator-avatars/<charId>.png`） */
  avatars: Map<number, string>;
  /** 棋子号 → 该棋子的盟约（`bondIds`） */
  chessBonds: Map<number, string[]>;
  /** 盟约 id（`siracusaShip`）→ 门槛/层数规则/说明 */
  bonds: Map<string, BondDef>;
  /** 干员名 → 卫戍协议普通/精锐特质与所属盟约 */
  charTraits: Map<string, CharTraitInfo>;
  /** 盟约 id → 归属该盟约的干员目录（按等阶降序） */
  bondMembers: Map<string, BondMemberInfo[]>;
  /** 常规卡池非精锐干员全量表（排除 DIY 与 0 阶占位，按等阶升序） */
  regularChars: RegularPoolChar[];
  /** 出怪池额度与波次归属表（data/enemy-pool.json） */
  enemyPool: EnemyPoolData | null;
  /** 盟约叠层归因结构化规则（data/attribution-rules.json） */
  attributionRules: AttributionRulesData | null;
}

interface SharedChessTables {
  bosses: ChessData['bosses'];
  charNames: Map<string, string>;
  effectInfo: ChessData['effectInfo'];
  enemyNames: Map<string, string>;
}

function loadVersionData(
  verDir: string,
  versionHint: string,
  shared: SharedChessTables,
  versions: Map<string, ChessData>,
  versionOrder: ChessVersionMeta[],
): ChessData {
  const mapPath = path.join(verDir, 'chess-id-map.zh_CN.json');
  const effPath = path.join(verDir, 'item-effects.json');
  const raw = JSON.parse(fs.readFileSync(mapPath, 'utf8')) as { version?: string; chess: Record<string, ChessEntry> };
  const version = raw.version || versionHint;
  const charIds = new Map<number, string>();
  const itemIds = new Map<number, string>();
  const names = new Map<string, string>();
  const upgraded = new Set<string>();
  const upgradeOf = new Map<string, string>();
  const levels = new Map<string, number>();
  const avatars = new Map<number, string>();
  const chessBonds = new Map<number, string[]>();
  const presetCharIds = new Map<string, string[]>();
  const charTraits = new Map<string, CharTraitInfo>();
  const bondMembersMap = new Map<string, Map<string, BondMemberInfo>>();
  const regularChars: RegularPoolChar[] = [];
  for (const [key, v] of Object.entries(raw.chess)) {
    names.set(key, v.name);
    if (v.charId && v.kind === 'char') {
      avatars.set(v.identifier, avatarOf(v.charId));
      presetCharIds.set(key, v.backupCharId ? [v.charId, v.backupCharId] : [v.charId]);
    }
    if (v.kind === 'char') charIds.set(v.identifier, key);
    else itemIds.set(v.identifier, key);
    if (v.bondIds?.length) chessBonds.set(v.identifier, v.bondIds);
    if (v.upgradeChessId) {
      upgraded.add(v.upgradeChessId);
      upgradeOf.set(v.upgradeChessId, key);
    }
    if (typeof v.chessLevel === 'number') levels.set(key, v.chessLevel);
  }
  for (const [key, v] of Object.entries(raw.chess)) {
    if (v.kind !== 'char' || !v.name || upgraded.has(key)) continue;
    const eliteEntry = v.upgradeChessId ? raw.chess[v.upgradeChessId] : undefined;
    const tier = typeof v.chessLevel === 'number'
      ? v.chessLevel
      : Number(/^chess_char_(\d+)_/.exec(key)?.[1] ?? 0);
    const bondsList = Array.isArray(v.bondIds) ? [...v.bondIds] : [];
    const info: CharTraitInfo = {
      name: v.name,
      av: avatarOf(v.charId || ''),
      tier,
      bonds: bondsList,
      normalDesc: cleanChessText(v.desc),
      eliteDesc: cleanChessText(eliteEntry?.desc),
    };
    if (!charTraits.has(v.name) || (info.normalDesc && !charTraits.get(v.name)!.normalDesc)) {
      charTraits.set(v.name, info);
    }
    if (key.endsWith('_a') && !key.includes('_diy') && !key.includes('_0_') && tier >= 1
      && info.av !== 'char_616_pithst' && info.av !== 'char_618_acrbot') {
      regularChars.push({
        chessKey: key,
        identifier: v.identifier,
        name: v.name,
        av: info.av,
        tier,
        bonds: bondsList,
      });
    }
    for (const bid of bondsList) {
      let grp = bondMembersMap.get(bid);
      if (!grp) {
        grp = new Map<string, BondMemberInfo>();
        bondMembersMap.set(bid, grp);
      }
      if (!grp.has(v.name)) {
        grp.set(v.name, { name: v.name, av: info.av, tier, bonds: bondsList });
      }
    }
  }
  regularChars.sort((a, b) => a.tier - b.tier || a.name.localeCompare(b.name, 'zh-CN'));
  const bondMembers = new Map<string, BondMemberInfo[]>();
  for (const [bid, grp] of bondMembersMap) {
    bondMembers.set(
      bid,
      [...grp.values()].sort((a, b) => b.tier - a.tier || a.name.localeCompare(b.name, 'zh-CN')),
    );
  }
  const bonds = new Map<string, BondDef>();
  const bondPath = path.join(verDir, 'covenants.zh_CN.json');
  if (fs.existsSync(bondPath)) {
    const tbl = JSON.parse(fs.readFileSync(bondPath, 'utf8')) as Record<string, BondDef>;
    for (const [k, v] of Object.entries(tbl)) bonds.set(k, v);
  }
  const effects = new Map<number, ItemEffect>();
  if (fs.existsSync(effPath)) {
    const eff = JSON.parse(fs.readFileSync(effPath, 'utf8')) as Record<string, ItemEffect>;
    for (const [k, v] of Object.entries(eff)) effects.set(Number(k), v);
  }
  const skills = new Map<string, { n: string; b?: string; bid?: string; hp?: number; t: string; c: number; k: number; d: string }>();
  const bands = new Map<string, { id: string; name: string; totalHp: number | null }>();
  const skillPath = path.join(verDir, 'skill-info.zh_CN.json');
  if (fs.existsSync(skillPath)) {
    const tbl = JSON.parse(fs.readFileSync(skillPath, 'utf8')) as Record<
      string,
      { n: string; b?: string; bid?: string; hp?: number; t: string; c: number; k: number; d: string }
    >;
    for (const [k, v] of Object.entries(tbl)) {
      skills.set(k, v);
      if (v.bid) {
        const prev = bands.get(v.bid);
        const totalHp = typeof v.hp === 'number' && v.hp > 0 ? v.hp : (prev?.totalHp ?? null);
        const name = v.b || prev?.name || v.n;
        bands.set(v.bid, { id: v.bid, name, totalHp });
      }
    }
  }
  const poolPath = path.join(verDir, 'enemy-pool.json');
  const enemyPool: EnemyPoolData | null = fs.existsSync(poolPath)
    ? (JSON.parse(fs.readFileSync(poolPath, 'utf8')) as EnemyPoolData)
    : null;
  const attrPath = path.join(verDir, 'attribution-rules.json');
  const attributionRules: AttributionRulesData | null = fs.existsSync(attrPath)
    ? (JSON.parse(fs.readFileSync(attrPath, 'utf8')) as AttributionRulesData)
    : null;
  return {
    version,
    presetCharIds,
    versions,
    versionOrder,
    bosses: shared.bosses,
    charIds,
    itemIds,
    names,
    upgraded,
    upgradeOf,
    levels,
    effects,
    charNames: shared.charNames,
    diySlotChar: new Map<string, string>(),
    effectInfo: shared.effectInfo,
    skills,
    bands,
    enemyNames: shared.enemyNames,
    avatars,
    chessBonds,
    bonds,
    charTraits,
    bondMembers,
    regularChars,
    enemyPool,
    attributionRules,
  };
}

export function loadChessData(root: string, preferredVersion?: string): ChessData {
  const dataDir = path.join(root, 'data');
  const bossPath = path.join(dataDir, 'bosses.zh_CN.json');
  const bosses: ChessData['bosses'] = new Map(fs.existsSync(bossPath)
    ? Object.entries(JSON.parse(fs.readFileSync(bossPath, 'utf8')).bosses) : []);
  const charNames = new Map<string, string>();
  const namePath = path.join(dataDir, 'char-names.zh_CN.json');
  if (fs.existsSync(namePath)) {
    const tbl = JSON.parse(fs.readFileSync(namePath, 'utf8')) as Record<string, string>;
    for (const [k, v] of Object.entries(tbl)) charNames.set(k, v);
  }
  const effectInfo = new Map<string, { n: string; d: string; t?: string; en?: string; e?: string; coin?: number }>();
  const effInfoPath = path.join(dataDir, 'effect-info.zh_CN.json');
  if (fs.existsSync(effInfoPath)) {
    const tbl = JSON.parse(fs.readFileSync(effInfoPath, 'utf8')) as Record<string, { n: string; d: string; t?: string; en?: string; e?: string; coin?: number }>;
    for (const [k, v] of Object.entries(tbl)) effectInfo.set(k, v);
  }
  const enemyNames = new Map<string, string>();
  const enemyPath = path.join(dataDir, 'enemy-names.zh_CN.json');
  if (fs.existsSync(enemyPath)) {
    const tbl = JSON.parse(fs.readFileSync(enemyPath, 'utf8')) as Record<string, string>;
    for (const [k, v] of Object.entries(tbl)) enemyNames.set(k, v);
  }
  const shared: SharedChessTables = { bosses, charNames, effectInfo, enemyNames };
  const versions = new Map<string, ChessData>();
  const versionOrder: ChessVersionMeta[] = [];

  const manifestPath = path.join(dataDir, 'versions.json');
  if (fs.existsSync(manifestPath)) {
    const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8')) as {
      latest?: string;
      versions?: Array<{ version: string; dir: string; releasedAt?: string }>;
    };
    for (const item of manifest.versions ?? []) {
      const verDir = path.resolve(dataDir, item.dir || '.');
      if (!fs.existsSync(path.join(verDir, 'chess-id-map.zh_CN.json'))) continue;
      const loaded = loadVersionData(verDir, item.version, shared, versions, versionOrder);
      versions.set(item.version, loaded);
      const ts = item.releasedAt ? Date.parse(item.releasedAt) : Number.NaN;
      versionOrder.push({ version: item.version, releasedAt: Number.isFinite(ts) ? ts : 0 });
    }
    versionOrder.sort((a, b) => a.releasedAt - b.releasedAt);
    const chosen = (preferredVersion && versions.get(preferredVersion))
      || (manifest.latest && versions.get(manifest.latest))
      || [...versions.values()].at(-1);
    if (chosen) return chosen;
  }

  const single = loadVersionData(dataDir, 'V3_1', shared, versions, versionOrder);
  versions.set(single.version, single);
  versionOrder.push({ version: single.version, releasedAt: 0 });
  return single;
}

/** 查询棋子基础盟约；自选编队（DIY）槽位静态无盟约时按真实干员 charId（av）补齐阵营盟约。 */
export function unitBaseBonds(data: ChessData, chess: number, av?: string): readonly string[] {
  const direct = data.chessBonds.get(chess);
  if (direct?.length) return direct;
  if (av && data.charIds.get(chess)?.includes('_diy')) {
    const diy = data.attributionRules?.diyOperatorBonds?.[av];
    if (diy?.length) return diy;
  }
  return [];
}

/**
 * 将单个常规回合（R1–R13）的敌人 ID 列表归类到对应的出怪池类型（FLY/TIMES/.../SPECIAL）。
 * 优先匹配特征怪 specialEnemyKey，其次按上下半场附属怪组完整覆盖匹配，并结合本局开局 3 种类型消歧。
 */
export function classifyWaveEnemyType(
  pool: EnemyPoolData | null,
  enemyIds: string[],
  chosenTypes: readonly string[],
  round: number,
): string | null {
  if (!pool || !enemyIds.length) return null;
  // R1 固定含 2 只源石虫，不参与类型归类
  const ids = enemyIds.filter((id) => id !== 'enemy_1007_slime');
  if (!ids.length) return null;
  const allowed = chosenTypes.length ? new Set([...chosenTypes, 'SPECIAL']) : null;

  const spHits = new Set<string>();
  for (const g of pool.groups) {
    if (allowed && !allowed.has(g.t)) continue;
    if (ids.includes(g.s)) spHits.add(g.t);
  }
  if (spHits.size === 1) return [...spHits][0];

  const matchByGroups = (checkHalf: boolean): string | null => {
    const firstHalf = round <= 7 ? 1 : 0;
    const hits = new Set<string>();
    for (const g of pool.groups) {
      if (allowed && !allowed.has(g.t)) continue;
      if (checkHalf && g.h !== firstHalf) continue;
      const set = new Set([g.s, ...g.n, ...g.e]);
      if (ids.every((id) => set.has(id))) hits.add(g.t);
    }
    if (hits.size === 1) return [...hits][0];
    if (hits.size > 1 && chosenTypes.length) {
      const nonSpecial = [...hits].filter((t) => t !== 'SPECIAL');
      if (nonSpecial.length === 1) return nonSpecial[0];
    }
    return hits.size ? [...hits][0] : null;
  };
  return matchByGroups(true) ?? matchByGroups(false);
}

export function chessName(data: ChessData, chess: number): string {
  const key = data.charIds.get(chess) ?? data.itemIds.get(chess);
  const name = key ? data.names.get(key) : undefined;
  if (name) return name;
  // 自选编队（diy1..diy6）：静态数据里没名字，靠这一局 300 号包给出的「槽位 → charId」翻成真名
  const diy = key ? /chess_char_(\d+)_diy(\d+)/.exec(key) : null;
  if (diy) {
    const charId = data.diySlotChar.get(`${diy[1]}:${diy[2]}`);
    const real = charId ? data.charNames.get(charId) : undefined;
    return real ? `${real}` : `自选${diy[2]}`;
  }
  return `#${chess}`;
}

export interface ChessLoadoutIdentity {
  charId: string;
  charType: number;
}

export interface ResolvedUnitIdentity {
  /** 实际展示名（替补为预备干员名，DIY 为实际干员名，普通为棋子名） */
  name: string;
  /** 实际头像 charId；装备为空串 */
  av: string;
  /** 基础棋子键（如 `chess_char_6_19_a`，用于盟约去重、合成继承、特质反查等） */
  baseKey: string;
  /** 若为替补（charType === 1），记录被替换的原干员名（如 `缪尔赛思`） */
  standInFor?: string;
}

export type SeatChessResolver = (seat: number | null, chess: number) => ResolvedUnitIdentity;

/** 棋子号 → 基础棋子键（精锐 `_b` 归一化到 `_a`）。 */
export function baseChessKey(data: ChessData, chess: number): string {
  const key = data.charIds.get(chess) ?? data.itemIds.get(chess) ?? '';
  return (key && data.upgradeOf.get(key)) || key;
}

/** 结合单座位 300 编队池配置解析棋子的实际展示名、头像与替补元信息。 */
export function resolveChessIdentity(
  data: ChessData,
  chess: number,
  loadout?: ChessLoadoutIdentity | null,
): ResolvedUnitIdentity {
  const key = data.charIds.get(chess);
  if (!key) {
    return {
      name: chessName(data, chess),
      av: '',
      baseKey: data.itemIds.get(chess) ?? '',
    };
  }
  const baseKey = data.upgradeOf.get(key) ?? key;
  if (loadout?.charType === 1 && loadout.charId) {
    const name = data.charNames.get(loadout.charId) ?? chessName(data, chess);
    const origName = data.names.get(baseKey) ?? data.names.get(key) ?? chessName(data, chess);
    return {
      name,
      av: loadout.charId,
      baseKey,
      ...(origName && origName !== name ? { standInFor: origName } : {}),
    };
  }
  if ((loadout?.charType === 3 || key.includes('_diy')) && loadout?.charId) {
    return {
      name: data.charNames.get(loadout.charId) ?? chessName(data, chess),
      av: loadout.charId,
      baseKey,
    };
  }
  const directAv = data.avatars.get(chess);
  let av = directAv ?? '';
  if (!av) {
    const diy = /chess_char_(\d+)_diy(\d+)/.exec(key);
    if (diy) av = data.diySlotChar.get(`${diy[1]}:${diy[2]}`) ?? '';
  }
  return {
    name: chessName(data, chess),
    av,
    baseKey,
  };
}

export function isGolden(data: ChessData, chess: number): boolean {
  const key = data.charIds.get(chess) ?? data.itemIds.get(chess);
  return !!key && data.upgraded.has(key);
}

/** 查询普通棋子号对应的精锐（★）棋子号；本身已为精锐或无对应精锐时原样返回。 */
export function goldenChessId(data: ChessData, chess: number): number {
  const key = data.charIds.get(chess);
  if (!key || data.upgraded.has(key)) return chess;
  for (const [goldKey, baseKey] of data.upgradeOf) {
    if (baseKey === key) {
      for (const [id, k] of data.charIds) {
        if (k === goldKey) return id;
      }
      break;
    }
  }
  return chess;
}

/**
 * 棋子阶数（1–6）：干员按 charId 表里的 chessLevel；精锐（`_b`）自己没有等级，
 * 继承原形的。装备也用这套（图标右下角的阶色条）。
 */
export function chessTier(data: ChessData, chess: number): number {
  const key = data.charIds.get(chess) ?? data.itemIds.get(chess);
  if (!key) return 0;
  const own = data.levels.get(key);
  if (typeof own === 'number') return own;
  const base = data.upgradeOf.get(key);
  const inherited = base ? data.levels.get(base) : undefined;
  if (typeof inherited === 'number') return inherited;
  // 装备（`chess_item_5_06_e_a`）和部分 `_b` 变体的表里没有 chessLevel，
  // 但键名里第一段数字就是阶数（= 费用档），拿它兜底
  const m = /^chess_(?:char|item)_(\d+)_/.exec(key);
  return m ? Number(m[1]) : 0;
}

export function chessLevel(data: ChessData, chess: number): number | undefined {
  const key = data.charIds.get(chess);
  return key ? data.levels.get(key) : undefined;
}

/** 备战席上装备的短名（棋盘/装备行格子窄）。 */
const SHORT: Record<string, string> = {
  维式重锤: '重锤',
  坚守盾牌: '盾牌',
  源石溶剂: '溶剂',
  虹彩活血饮料: '饮料',
  卫戍推荐信: '推荐信',
  迅捷作战粮: '作战粮',
  可靠怀表: '怀表',
  蜂鸣器: '蜂鸣',
  多功能补剂: '补剂',
  紧急调度券: '调度券',
  盟约之币: '盟约币',
  随身身份牌: '身份牌',
  简易通讯机: '通讯机',
  见钱眼开玩偶: '玩偶',
};

export function shortName(name: string): string {
  if (!name) return '';
  if (SHORT[name]) return SHORT[name];
  // 「电流维式重锤 / 战栗维式重锤」这种同前缀变体：取前缀 + 锤
  if (name.endsWith('维式重锤')) return `${name.slice(0, -4)}锤`;
  return name.slice(0, 3);
}
