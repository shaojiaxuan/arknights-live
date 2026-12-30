/**
 * 实时状态机：只吃「已经收到的包」，严格按到达顺序推进，绝不回看未来。
 *
 * 与离线复盘（Python round_timeline.py）的区别：
 *  - 离线版可以「取下一步之前的最新证据」「从后续快照回退购买」，实时版一律不能；
 *  - 这里对玩家操作做**乐观更新**（买/刷新/升级/卖出/装装备先按请求改本地状态），
 *    等 306/354 到达再以服务器数据为准整段覆盖；
 *  - 每产生一个「操作步」就带一份完整状态快照，供侧栏逐步播放。
 */

import {
  ChessData,
  ResolvedUnitIdentity,
  baseChessKey,
  chessLevel,
  chessName,
  chessTier,
  classifyWaveEnemyType,
  isGolden,
  resolveChessIdentity,
  shortName,
  unitBaseBonds,
} from './chess';
import {
  Offer,
  Roster,
  RosterChar,
  RosterItem,
  TeamSeg,
  UnitPos,
  parseLayout,
  parsePlayerState,
  parseGamePhase,
  parseRoster,
  parsePlayerContents,
  readSegHead,
  findLocalHead,
  parseSegHead,
  parseShop,
  parseDecisionPool,
  parseHeaderTokens,
  parseCommandBlock,
  parseDiyMap,
  parseChessHeader,
  parseChessLoadouts,
  parseChessPlayers,
  parseChessEnemyTypes,
  parseChessSyncTail,
  parseChessMapId,
  parseChessBanPool,
  parseRoomBanPool,
  parseWave,
  parseSpawnPlan,
  parseTeamSync,
  u32,
} from './parsers';
import type { BanPoolSetData, ChessOperatorLoadout, ChessPlayerProfile, CommandBlock, CommandToken, GamePhase, WaveEntry } from './parsers';
import {
  BondState,
  BondTable,
  ExtraEnemyEntry,
  parseBattlePlayerSnapshots,
  parseLayoutReceipt,
  parsePlayerBondTable,
  parsePlayerExtraEnemies,
  parseTeamBondTables,
} from './bonds';
import {
  AttributionSummaryView,
  AttrRosterSnap,
  AttrUnitSnap,
  CovenantAttributor,
  PredictedLayerGain,
  PredictedLayersView,
} from './attribution';
export type { PredictedLayerGain, PredictedLayersView };
import { AssistanceView, AssistTracker, assistRoleLabel } from './assistance';
import {
  BossView,
  CombatPacket,
  DamageRound,
  DamageTracker,
  parseBossDetail,
  parseBossMilestone,
  parseCombatBatch,
  parseCombatPacket,
} from './combat';
import {
  detectVersionForTimestamp,
  detectVersionFrom300,
  detectVersionFromFrame,
  resolveChessData,
} from './version';

export type Dir = 'c2s' | 's2c';

export interface Frame {
  /** 毫秒时间戳（epoch ms） */
  t: number;
  dir: Dir;
  msg: number;
  data: Buffer;
}

export interface ShopCell {
  i: number;
  n: string;
  p: number;
  lv?: number;
  lock: boolean;
  /** 棋子号：用来判「买到的是干员还是装备」，也用来判精锐 */
  chess?: number;
  /** 干员 or 装备（装备没有头像，要用中文名查图标） */
  kind?: 'char' | 'item';
  /** 头像文件名（干员 charId，装备为空） */
  av?: string;
  /** 阶数 1–6（干员 1–6、装备 1–5），0 = 未知 */
  tier?: number;
  /** 若为预备/补位干员，记录被替换的原干员名 */
  standInFor?: string;
}

/** 干员/装备视图共用的图标字段 */
export interface IconFields {
  /** 棋子号 */
  c: number;
  /** 头像文件名（干员 charId）；装备为空 */
  av: string;
  /** 阶数 1–6，0 = 未知 */
  lv: number;
  /** 装备全名（和 eq 一一对应，用来查图标） */
  eqn: string[];
  /** 若为预备/补位干员，记录被替换的原干员名 */
  standInFor?: string;
}

/** 场上/备战席共用的字段（棋盘格多 x/y，备战席多 slot） */
export interface UnitCore extends IconFields {
  id: number;
  n: string;
  star: string;
  eq: string[];
  d: string;
  /** 朝向（0=上 1=右 2=下 3=左），-1 = 未知（备战席不显示） */
  dn: number;
}

export interface UnitView extends UnitCore {
  slot: number;
}

export interface BoardView extends UnitCore {
  /** 本机灵巧成员的基础棋子键（含变形同构体赋予），用于同名替补消歧与精锐去重。 */
  skillfulKey?: string;
  x: number;
  y: number;
}

export interface BeqView {
  slot: number;
  id: number;
  n: string;
  gold: boolean;
  /** 棋子号 */
  c: number;
  /** 装备全名（`n` 是缩写，查图标要用这个） */
  full: string;
  /** 阶数 1–5 */
  lv: number;
}

export interface PlayerProfileView {
  uid: string;
  nick: string;
  nickNum: string;
  avatarType: string;
  avatarId: string;
  assistantCharId: string;
  namecardId: string;
  initialBandId: string;
}

export interface PlayerBoardView {
  seat: number;
  /** 开局 300 包同步的玩家档案（昵称/#编号/头像/助理/名片/初始策略）；中途抓包为 null */
  profile: PlayerProfileView | null;
  hp: number | null;
  /** 该座位对应策略的初始总血量（如歌利亚 40、渡桥 30、百炼嘉维尔 27、阿米娅 25） */
  maxHp?: number | null;
  /** 该座位策略所属角色名（优先来自初始策略 bandDataListDict，缺省回退 command.band） */
  bandName?: string | null;
  term: number | null;
  gold: number | null;
  /** 310 实时玩家状态（0/1=加载, 2=休整, 3=就绪, 4=作战, 5=完成/等待） */
  playerState: number | null;
  /** 完美连胜（连续零漏怪波数，对应实机队伍看板「完美连胜 N」） */
  perfectWinStreak: number;
  /** 不掉血连胜（含被协防兜住波次） */
  winStreak: number;
  /** 连败（连续掉血波数） */
  loseStreak: number;
  /** 当前策略/指令（302 段尾 / 306 / 本机同步，支持中途换策略） */
  command: CommandView | null;
  /** 该座位全量盟约状态（302 / 379 / 306，与 state.covenants 结构一致） */
  covenants: CovenantView[];
  /** 实时上阵阵容（供队伍看板展示；302 / 306 / 379 / 本机实时更新，379 不含坐标故不污染 board） */
  lineup: UnitCore[];
  board: BoardView[];
  bench: UnitView[];
  beq: BeqView[];
  /** 最近一次阵容/盟约同步来源：'302' | '306' | '379' | 'self' | null */
  rosterSource: '302' | '306' | '379' | 'self' | null;
  /** 本回合服务器针对该座位下发的特殊/追加敌人（含鸭爵替换怪与生效悬赏怪） */
  extraEnemies?: ExtraEnemyView[];
  syncedAt: number;
}

export interface ViewState {
  /** 本局使用的游戏数据版本（如 'V3_1_1' / 'V3_1'） */
  gameVersion: string | null;
  modeId: string | null;
  mapId: string | null;
  boss: BossView | null;
  damage: DamageRound[];
  round: number;
  phase: 'idle' | GamePhase;
  gold: number | null;
  term: number | null;
  price: number | null;
  hp: number | null;
  maxHp: number | null;
  shop: ShopCell[];
  shopSlots: number;
  note: string;
  options: string[] | null;
  picked: number | null;
  /** 本回合决策环节（悬赏/装备/机变，单人 3 选 1 / 多人 6 选 1，s2c 302 code=2 置起，进入正式休整或开战后清空） */
  decision: {
    round: number;
    kind: 'bounty' | 'equip' | 'buff' | 'unknown';
    picked: boolean;
    options: Array<{ id: string; name: string; enemyId?: string; span?: number }>;
  } | null;
  board: BoardView[];
  bench: UnitView[];
  beq: BeqView[];
  /** 全队各座位阵容快照（1–4 号位；含 302 全队同步与查看队友时的 306 实时快照）。 */
  players: PlayerBoardView[];
  battle: { kills: number; leaks: number; loss: number } | null;
  /** 本回合进入协防时的实时协防明细（含漏怪清单、前后场兜底者、实时击杀与结局）；进入下回合休整时清空。 */
  assistance: AssistanceView | null;
  /** 本局全部协防回合的明细历史（按回合升序，供实时面板与复盘提取）。 */
  assistances: AssistanceView[];
  /** 最近一次「权威同步」的时刻（调试用） */
  syncedAt: number | null;
  /** 本机座位（优先由 302 接收座位识别） */
  mySeat: number | null;
  /** 正在查看队友的座位（非空时画面上的棋盘/货架是「别人的」，不要当成自己的） */
  viewingSeat: number | null;
  /** 休整期本机是否处于「已准备就绪」状态（c2s:307 01/00 实时切换 + s2c:310 state=3/2 服务端确认；用于适配商店收起后的棋盘位置偏移） */
  prepReady: boolean;
  /** 还没拿到过任何布局（中途开始采集时会出现）：画面先空着，别把干员全塞备战席 */
  layoutPending: boolean;
  /** 我的指令（aceffect_band_N，名字来自 skill-info 表）；被动/主动、费用、剩余次数都在里面 */
  command: CommandView | null;
  /** 投机骰子的三选一候选（开着弹窗时才非空） */
  commandChoices: CommandView[] | null;
  /** 本回合的敌人预览（回合开始那条 302 的头部） */
  wave: WaveView | null;
  /** 开局 c2s 303 上报的全 15 回合出怪计划（中途接入时为空数组） */
  wavePlan: WaveView[];
  /** 开局 s2c 300 头部携带的常规 / 隐藏 Boss 预告 */
  plannedBosses: { normal: PlannedBossInfo | null; hidden: PlannedBossInfo | null } | null;
  /** 本回合生效的悬赏（自己选的）：出怪面板里单独列一条 */
  bounty: BountyView | null;
  /** 本回合服务器针对本机下发的特殊/追加敌人（含鸭爵“神秘顾客”替换怪与所有生效悬赏怪） */
  extraEnemies: ExtraEnemyView[];
  /** 本局出怪池额度（开局 3 种随机类型各最多 3/4 次 + 特异填充） */
  enemyPool: EnemyPoolView | null;
  /** 我的盟约：服务器同步的层数/人数/激活状态，阵容提供成员与未同步时的人数估计。 */
  covenants: CovenantView[];
  /** 本机盟约层数归因汇总（按盟约拆解干员/装备/策略/Boss 战来源与守恒校验状态）。 */
  covenantAttribution: AttributionSummaryView | null;
  /** 基于当前阵容与激活盟约实时推算的预计叠层（区分休整期进入 / 休整期结束）。 */
  predictedLayers: PredictedLayersView | null;
  /** 本局 Ban 位与被 Ban 盟约中仍可抽到的剩余干员（赛前由 6001 s2c:802 实时识别，入局后由 s2c:300 权威校准）。 */
  banPool: BanPoolView | null;
}

/** 被 Ban 盟约中仍保留在常规卡池里的单名干员（按低本到高本 1→6 阶升序） */
export interface BanSurvivorView {
  name: string;
  av: string;
  tier: number;
  /** 保住该干员的其他未 Ban 盟约中文名（如 `['卡西米尔', '莱塔尼亚']`、`['协防干员']`） */
  keepBonds: string[];
  /** 该干员所属的全部盟约中文名 */
  allBonds: string[];
}

/** 单个被 Ban 盟约及其剩余可用干员 */
export interface BanBondView {
  id: string;
  name: string;
  isCore: boolean;
  tiers: number[];
  /** 该盟约常规卡池总干员数（不含 DIY / 精锐） */
  total: number;
  /** 本局仍留在卡池里的干员（1→6 阶升序） */
  survivors: BanSurvivorView[];
}

/** 一套候选 Ban 池（多人模式 1 套；单人模式 2 套，对应 1/3 确认界面左/右两组核心盟约） */
export interface BanPhoneComboView {
  carrier: string;
  carrierAv: string;
  carrierTier: number;
  firstBondId: string;
  firstBondName: string;
  isBannedFirstBond: boolean;
  target: string;
  targetAv: string;
  targetTier: number;
  shops: number[];
  minShop: number;
  maxShop: number;
  /** 是否为无其他可选干员时回退自印（或寻呼定向自印） */
  isSelf: boolean;
}

export interface BanPagerComboView extends BanPhoneComboView {}

export interface BanPoolOptionView {
  index: number;
  label: string;
  bonds: BanBondView[];
  phoneCombos: BanPhoneComboView[];
  pagerCombos: BanPagerComboView[];
}

export interface BanPoolView {
  /** 数据来源：赛前房间服 `s2c:802` 或战斗服 `s2c:300` */
  source: 'prematch' | 'battle';
  /** 房间服状态码（仅 prematch 时有效：5=确认Ban位, 6=选策略, 10=选DIY, 7=就绪, 8=进战斗服） */
  roomState?: number;
  /** 当前展示/生效的 Ban 盟约列表（已按核心→特质排好，干员按 1→6 阶升序） */
  bonds: BanBondView[];
  phoneCombos: BanPhoneComboView[];
  pagerCombos: BanPagerComboView[];
  /** 单人赛前二选一时携带的候选组（长度 > 1 时前端可切换预览左/右组） */
  options: BanPoolOptionView[];
}

export interface EnemyTypeQuota {
  code: string;
  name: string;
  used: number;
  max: number | null;
  rounds: number[];
  exhausted: boolean;
  current: boolean;
}

export interface EnemyPoolView {
  /** 本局 3 种随机类型是否来自开局 300 包（false = 中途抓包，按已见波次推算） */
  fromStart: boolean;
  /** 常规波次上限（通常 13，极速单人 8） */
  normalMax: number;
  /** 当前常规回合对应的出怪类型 code（Boss 回合或待同步时为 null） */
  currentType: string | null;
  /** 当前常规回合对应的出怪类型中文名 */
  currentTypeName: string | null;
  /** 3 种开局类型（或中途已见类型）+ 末尾的特异 */
  types: EnemyTypeQuota[];
}

export interface CovenantView {
  /** `siracusaShip` */
  id: string;
  name: string;
  /** 激活/强化门槛（升序） */
  tiers: number[];
  /** 已达档位：0 未激活、1 第一档、2 第二档 */
  tier: number;
  /** 不同干员数 */
  count: number;
  /** false = 这个盟约没有层数（独行/绝技/协防/调和） */
  stack: boolean;
  /** 最近一次服务器快照的层数；未收到或该盟约无层数时为 null。 */
  stackCount: number | null;
  /** 人数/激活状态是否已有服务器依据。 */
  source: 'server' | 'lineup';
  syncedAt: number | null;
  active: boolean;
  /** 组成（干员名） */
  members: string[];
}

export interface BountyView {
  /** 效果 id（`enemyeffect_*`） */
  id: string;
  /** 怪物名（`en`，没有就用效果名） */
  name: string;
  /** 这只怪的 enemyId（取图标用） */
  enemyId: string;
  /** 每场作战额外加几只 */
  count: number;
  /** 生效到第几回合（含） */
  until: number;
}

export interface ExtraEnemyView {
  id: string;
  name: string;
  count: number;
  reward: number;
  /** 'duck' = 鸭爵“神秘顾客”替换怪；'bounty' = 悬赏/教鞭等追加怪 */
  kind: 'duck' | 'bounty';
}

export interface PlannedBossInfo {
  id: string;
  name: string;
  enemyId: string;
  hidden: boolean;
}

export interface WaveView {
  scope?: 'team';
  /** 预览属于哪个回合 */
  round: number;
  /** 合计多少只（= 各条数量之和，与实战击杀+漏怪吻合；悬赏加的不算） */
  total: number;
  /** 多少组（原始条目数） */
  groups: number;
  /** 按敌人种类合并后的列表（顺序 = 首次出现顺序） */
  enemies: Array<{ id: string; name: string; count: number }>;
  /** 原始刷怪动作条目（含关卡 actionIndex 与 Boss 战场分组），用于匹配精确出怪路线。 */
  actions?: Array<{ id: string; count: number; index: number; group?: number }>;
  /** 计划波次附带的出怪类型 code（用于 303 预告展示） */
  enemyType?: string | null;
  /** 计划波次附带的出怪类型中文名 */
  enemyTypeName?: string | null;
  /** 计划波次附带的 Boss 预告（R14/R15 来自开局 300 包） */
  boss?: PlannedBossInfo | null;
}

export interface CommandView {
  id: string;
  name: string;
  /** 策略所属角色名（如「阿米娅」「苏苏洛」），来自 autoChessData.bandDataDict */
  band?: string;
  /** PASSIVE / ACTIVE / NONE（未解锁） */
  kind: string;
  /** 这一局的实际费用（包里带的，打包速递这类会随回合降） */
  cost: number;
  /** 本回合已用次数 */
  used: number;
  /** 次数上限（被动是 0） */
  limit: number;
  /** 还能用几次（= 上限 − 已用） */
  left: number;
  desc: string;
}

export interface SimUnitSnapshot {
  uid: number;
  chessId: string;
  baseChessId: string;
  charId: string;
  name: string;
  standInFor?: string;
  x: number;
  y: number;
  dir: number;
  slot?: number;
  /** 仅布局中可验证的干员手牌格，不能用展示槽或数组下标代替。 */
  handSlot?: number;
  items: string[];
  loadout: ChessOperatorLoadout | null;
}

export interface SimSummonSnapshot {
  ownerUid: number;
  x: number;
  y: number;
  dir: number;
}

export interface SimBondSnapshot {
  id: string;
  count: number;
  active: boolean;
  layers: number;
}

export interface SimCommandUse {
  /** 消解空间仅在本席同回合收到消费确认后置位。 */
  confirmed?: true;
  id: string;
  targetEntityId: number | null;
}

export interface SimSnapshot {
  /** 站位求解：候选摆法交给推演时附上原来的站位，推演据此按候选重算盟约 */
  placementBase?: { board: SimUnitSnapshot[]; bench: SimUnitSnapshot[] };
  /** 仅 Boss 主快照携带分组与同场其他座位。座位快照不递归。 */
  boss?: BossView;
  teammates?: SimSnapshot[];
  hp?: number;
  gameVersion: string | null;
  modeId: string | null;
  mapId: string | null;
  round: number;
  currentRound: number;
  isFutureWave: boolean;
  phase: ViewState['phase'];
  seat: number;
  isSelf: boolean;
  hasLoadouts: boolean;
  shopLevel: number;
  funds: number;
  looseItems: number;
  board: SimUnitSnapshot[];
  bench: SimUnitSnapshot[];
  summons: SimSummonSnapshot[];
  bonds: SimBondSnapshot[];
  bandId: string | null;
  commandEffectId: string | null;
  matchBands: string[];
  teammateBands: Array<{ seat: number; bandId: string | null }>;
  teammateDeckCarriers?: Array<{ seat: number; chessId: string; charId: string; loadout: SimUnitSnapshot['loadout'] }>;
  bounties: string[];
  extraEnemies: ExtraEnemyEntry[];
  hasExtraEnemiesSync: boolean;
  pickedBuffChoices: Array<{ id: string; seat: number }>;
  cmdUses: SimCommandUse[];
  roundStats: { refreshes: number; buys: number; sells: number; spent: number; gainedChess: number; arts: number };
  waveActions: Array<{ id: string; count: number; index: number }>;
  /** 当前回合服务器 s2c:302 下发的实机敌方词缀（供模拟器实时对齐难度倍率，兼容游戏热更与历史回放） */
  enemyEffects?: Array<{ id: string; count: number }>;
  /** 预告未来回合时附带当前已观测回合的实机敌方词缀（用于识别当前对局所属难度曲线） */
  currentEnemyEffects?: Array<{ id: string; count: number }>;
  actualBattle: { kills: number; leaks: number; loss: number } | null;
}

const ENEMY_EFFECT_PREFIX = Buffer.from('aceffect_enemy_', 'ascii');

/** 从 s2c:302 帧提取当前生效的 aceffect_enemy_* 敌方强化词缀（优先按前导长度字节精确截取）。 */
export function extractEnemyEffectTokens(buf: Buffer | null | undefined): Array<{ id: string; count: number }> {
  if (!buf || !buf.length) return [];
  const counts = new Map<string, number>();
  let off = 0;
  while (off < buf.length) {
    const idx = buf.indexOf(ENEMY_EFFECT_PREFIX, off);
    if (idx < 0) break;
    const lenByte = idx > 0 ? buf[idx - 1] : 0;
    let id = '';
    if (lenByte >= ENEMY_EFFECT_PREFIX.length && idx + lenByte <= buf.length) {
      const cand = buf.subarray(idx, idx + lenByte).toString('ascii');
      if (/^aceffect_enemy_[0-9A-Za-z_]+$/.test(cand)) id = cand;
    }
    if (!id) {
      let end = idx + ENEMY_EFFECT_PREFIX.length;
      while (end < buf.length) {
        const c = buf[end];
        if ((c >= 48 && c <= 57) || (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 95) end++;
        else break;
      }
      id = buf.subarray(idx, end).toString('ascii');
    }
    if (id.length > ENEMY_EFFECT_PREFIX.length) {
      counts.set(id, (counts.get(id) ?? 0) + 1);
      off = idx + id.length;
    } else {
      off = idx + ENEMY_EFFECT_PREFIX.length;
    }
  }
  return [...counts.entries()]
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([id, count]) => ({ id, count }));
}

/**
 * 从一段帧里判断「我是第几座」。
 *
 * 优先采用首个有效阶段包（含重连 300 内嵌的 302）。淘汰后包头可能变成队友，不能按整局票数认人。
 * 306 也可能是正在查看的队友，且整局可能没有任何 306，不能作为唯一依据。
 */
export function detectSeat(frames: Frame[]): number | null {
  const votes = new Map<number, number>();
  for (const f of frames) {
    if (f.dir !== 's2c' || (f.msg !== 302 && f.msg !== 300)) continue;
    const sync = f.msg === 300 ? parseChessSyncTail(f.data) : f.data;
    if (!sync || sync[0] < 1 || sync[0] > 4) continue;
    if (parseGamePhase(sync)) return sync[0];
    // 开局加载包没有可解析的阶段，仅在缺少有效阶段包时兜底。
    if (f.msg === 300) votes.set(sync[0], (votes.get(sync[0]) ?? 0) + 1);
  }
  if (!votes.size) {
    for (const f of frames) {
      if (f.dir !== 's2c' || f.msg !== 306 || f.data.length < 14) continue;
      const seat = f.data[0];
      if (seat < 1 || seat > 4) continue;
      votes.set(seat, (votes.get(seat) ?? 0) + 1);
    }
  }
  let best: number | null = null;
  let max = 0;
  for (const [seat, n] of votes) {
    if (n > max) {
      best = seat;
      max = n;
    }
  }
  return best;
}

export type ShopProduct = Pick<ShopCell, 'n' | 'chess' | 'av' | 'kind' | 'standInFor'>;

export interface Step {
  /** 客户端请求的目标，不代表服务端实际扣款。 */
  product?: ShopProduct;
  id: number;
  at: number;
  kind: string;
  label: string;
  detail: string;
  state: ViewState;
}

export interface RoundMark {
  id: string;
  round: number;
  t: number;
  kind: 'prematch' | 'round' | 'decision' | 'battle';
  label: string;
  title: string;
}

/**
 * 预扫整条记录生成时间轴分段标记：
 * - 若开头含赛前 Ban 位帧（房间服 `s2c:802`），在 `R1` 之前生成 `赛前` 分段；
 * - 普通回合生成 `R1`、`R2`…；
 * - 含决策弹窗（悬赏/装备/机变 3/6 选 1）的回合拆成两段：`R3-悬赏决策`（code=2 决策起点）与 `R3`（code=3 正式休整、含完整波次与路线）；
 * - R14/R15 Boss 关在进入作战阶段时额外生成 `R14-开战` / `R15-开战` 节点，便于直接跳过漫长休整期。
 */
export function computeRoundMarks(frames: Frame[], chess: ChessData, seat: number): RoundMark[] {
  const marks: RoundMark[] = [];
  const detected = detectSeat(frames);
  const activeChess = resolveChessData(chess, { frames });
  const probe = new LiveEngine(activeChess, detected ?? seat, detected !== null);
  const pendingDecision = new Set<number>();
  const hasRound = new Set<number>();
  const hasDecision = new Set<number>();
  const hasBossBattle = new Set<number>();
  let hasPrematch = false;

  for (const f of frames) {
    const steps = probe.push(f);
    const round = probe.current.round;
    if (!round) {
      if (!hasPrematch && probe.current.phase === 'prematch' && probe.current.banPool) {
        hasPrematch = true;
        marks.push({
          id: '0:prematch',
          round: 0,
          t: f.t,
          kind: 'prematch',
          label: '赛前',
          title: '赛前 · 本局Ban位',
        });
      }
      continue;
    }

    const syncBuf = f.dir === 's2c'
      ? (f.msg === 302 ? f.data : f.msg === 300 ? parseChessSyncTail(f.data) : null)
      : null;
    const decStep = steps.find((s) => s.kind === 'decision' && /\d+\s*选\s*1/.test(s.label));
    const isDecisionFrame = Boolean(decStep) || Boolean(syncBuf && syncBuf[1] === 2 && syncBuf[2] === round);
    if (isDecisionFrame && !hasDecision.has(round) && !hasRound.has(round)) {
      const decName = decStep ? decStep.label.split(' ')[0] : '决策';
      hasDecision.add(round);
      pendingDecision.add(round);
      marks.push({
        id: `${round}:decision`,
        round,
        t: decStep?.at ?? f.t,
        kind: 'decision',
        label: `R${round}-${decName}`,
        title: `第 ${round} 回合 · ${decName}`,
      });
      continue;
    }

    const isBossRound = round === 14 || round === 15;
    if (isBossRound && probe.current.phase === 'battle' && !hasBossBattle.has(round)) {
      const battleStep = steps.find(
        (s) => s.kind === 'phase' && s.state?.round === round && s.state?.phase === 'battle',
      );
      pendingDecision.delete(round);
      hasBossBattle.add(round);
      hasRound.add(round);
      marks.push({
        id: `${round}:battle`,
        round,
        t: battleStep?.at ?? f.t,
        kind: 'battle',
        label: `R${round}-开战`,
        title: `第 ${round} 回合 · Boss开战`,
      });
      continue;
    }

    if (pendingDecision.has(round)) {
      const waveStep = steps.find((s) => s.kind === 'wave' && s.state.round === round);
      const isFormalPrep = Boolean(waveStep) || Boolean(syncBuf && syncBuf[2] === round && syncBuf[1] === 3);
      if (isFormalPrep && !hasRound.has(round)) {
        pendingDecision.delete(round);
        hasRound.add(round);
        marks.push({
          id: String(round),
          round,
          t: waveStep?.at ?? f.t,
          kind: 'round',
          label: `R${round}`,
          title: `第 ${round} 回合 · 休整期`,
        });
      }
      continue;
    }

    const startStep = steps.find((s) => s.kind === 'start' && s.state?.round === round);
    if (startStep && !hasRound.has(round)) {
      hasRound.add(round);
      marks.push({
        id: String(round),
        round,
        t: startStep.at,
        kind: 'round',
        label: `R${round}`,
        title: isBossRound ? `第 ${round} 回合 · 休整期` : `第 ${round} 回合`,
      });
    }
  }
  return marks;
}

const INITIAL_PRICE: Record<number, number> = { 1: 5, 2: 8, 3: 11, 4: 12 };
const ARROWS: Record<number, string> = { 0: '↑', 1: '→', 2: '↓', 3: '←' };

/** 仅在缺少本回合 302 阶段头时，允许战斗上报兜底识别开战。 */
const BATTLE_MSGS = new Set([335, 337, 339, 371]);
/** 鸭爵“神秘顾客”策略第 5 回合起可能替换出的 4 种特殊敌人。 */
const DUCK_ENEMY_IDS = new Set([
  'enemy_2001_duckmi_2',
  'enemy_2002_bearmi_2',
  'enemy_2034_sythef_2',
  'enemy_2085_skzjxd_2',
]);

const emptyState = (): ViewState => ({
  gameVersion: null,
  modeId: null,
  mapId: null,
  boss: null,
  damage: [],
  round: 0,
  phase: 'idle',
  gold: null,
  term: null,
  price: null,
  hp: null,
  maxHp: null,
  shop: [],
  shopSlots: 4,
  note: '',
  options: null,
  picked: null,
  decision: null,
  board: [],
  bench: [],
  beq: [],
  players: [],
  battle: null,
  assistance: null,
  assistances: [],
  syncedAt: null,
  mySeat: null,
  viewingSeat: null,
  prepReady: false,
  layoutPending: false,
  command: null,
  commandChoices: null,
  wave: null,
  wavePlan: [],
  plannedBosses: null,
  bounty: null,
  extraEnemies: [],
  enemyPool: null,
  covenants: [],
  covenantAttribution: null,
  predictedLayers: null,
  banPool: null,
});

export class LiveEngine {
  private damageTracker: DamageTracker;
  private assistTracker: AssistTracker;
  private attributor: CovenantAttributor;
  /** 最近一次经服务端同步（含 327 布局更新）的本机标准化阵容，不受乐观增删污染 */
  private lastServerRoster: AttrRosterSnap | null = null;
  private lastDamageLog = 0;
  private combatSeen = new Set<number>();
  private combatRound: number | null = null;
  private roster: Roster | null = null;
  /** 每件装备最后一次挂在谁身上（退回备战席时的排队顺序） */
  private lastOwner = new Map<number, { unit: number; idx: number }>();
  /** 实体号 → 名字（含已经消失的实体，日志查名用） */
  private nameOf = new Map<number, string>();
  /** 实体号 → 基础棋子键（合成继承空位时按基础棋子匹配，避免同款替补串位） */
  private baseKeyOf = new Map<number, string>();
  private layout: UnitPos[] = [];
  private layoutSig = '';
  private state: ViewState = emptyState();
  private sticky = new Map<number, number>();
  /**
   * 自己的座位。优先认 302 的接收座位，以 306 / 布局比对兜底。
   * 默认构造参数不作为已确认身份，避免把队友的棋盘画给自己。
   */
  private mySeat: number | null = null;
  private seatConfirmedByPhase = false;
  /** 最近一次 c2s 355（查看某玩家）的目标座位 */
  private viewSeat: number | null = null;
  /** 最近一次 c2s 307 准备/取消准备请求的时刻与目标值（过滤途中尚未到达的旧 310 回包） */
  private lastReadyReqAt = 0;
  private lastReadyReqVal: boolean | null = null;
  /** 我这次悬赏选的序号（c2s 331 的 1 字节） */
  private myBounty: number | null = null;
  /** 自己选的悬赏生效的回合号（含）：决策那条的说明里写的是「下场」还是「两场」 */
  private bountyRounds: number[] = [];
  /** 是否已经拿到过布局（327 或 302 里自己那段的单位） */
  private layoutKnown = false;
  /** 乐观落位的过期时刻：回执迟迟不来时把假单位清掉，免得赖在备战席上 */
  private optimisticUntil = 0;
  /** 本回合「决策」候选池（302 开头 3/6 个同族 id，顺序 = 选项序号） */
  private decisionPool: string[] = [];
  /** 决策类型：悬赏（敌人轮选）/ 装备 / 机变（联合增益） */
  private decisionKind: 'bounty' | 'equip' | 'buff' | 'unknown' = 'unknown';
  /** 已经播报过的候选池签名，避免重复出步 */
  private decisionPoolSig = '';
  /** 播报过的指令/候选签名，避免重复出步 */
  private commandSig = '';
  /** 刚点选过的指令（避免「你选了 X」后面紧跟一条重复的「指令 → X」） */
  private justPicked: { id: string; at: number } | null = null;
  private pendingBuy = new Map<number, { slot: number; flag: number; at: number }>();
  private candidates: { offers: Offer[]; at: number; key?: string } | null = null;
  private candidatesKey = '';
  private awaitingRestore = false;
  private stepSeq = 0;
  private kills = 0;
  private leaks = 0;
  /** 本回合开打时的生命（掉血 = 这个值 − 协防结束后的生命） */
  private hpAtStart: number | null = null;
  /** 本回合已经收到明确阶段头后，迟到的客户端上报不能再改变阶段。 */
  private explicitPhase = false;
  /** 311 已到、但协防还没结束：等生命落定再出「作战结果」 */
  private pendingResult: { round: number; kills: number; leaks: number; hpBefore: number | null; at: number } | null = null;
  private lastStepAt = 0;
  private bondIdentifiers: ReadonlySet<number>;
  private bondSnapshot: { at: number; rows: Map<number, BondState> } | null = null;
  private teammates = new Map<number, PlayerBoardView>();
  private playerProfiles = new Map<number, PlayerProfileView>();
  private inferredBandBySeat = new Map<number, string>();
  private playerLoadouts = new Map<number, ChessOperatorLoadout[]>();
  private playerLoadoutByKey = new Map<number, Map<string, ChessOperatorLoadout>>();
  private teammateBonds = new Map<number, { at: number; rows: Map<number, BondState> }>();
  private teammateUnits = new Map<number, UnitPos[]>();
  private teammateRosters = new Map<number, { chars: RosterChar[]; items: RosterItem[] }>();
  private seatBounties = new Map<number, Array<{ id: string; startRound: number; untilRound: number }>>();
  private seatExtraEnemies = new Map<number, { round: number; items: ExtraEnemyEntry[] }>();
  private pickedBuffChoices: Array<{ id: string; seat: number }> = [];
  private seenDecisionPicks = new Set<string>();
  private roundCmdUses: SimCommandUse[] = [];
  private roundActionStats = { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0 };
  private playerLiveMeta = new Map<number, { state: number; perfectWinStreak: number; winStreak: number; loseStreak: number; level: number }>();
  private enemyPoolTypes: string[] = [];
  private matchSeed?: number;
  private enemyPoolFromStart = false;
  private roundEnemyTypes = new Map<number, string>();
  private roundEnemyEffects = new Map<number, Array<{ id: string; count: number }>>();
  private versionLocked = false;

  constructor(
    private data: ChessData,
    private seat = 4,
    /**
     * 传进来的座位是否可信。回放时用 detectSeat() 从帧里算出来 → 可信，可直接用；
     * 实时监听时只有默认值（4）→ 不可信，优先认 302 接收座位，再以 306 / 布局比对兜底。
     */
    seatConfirmed = false,
  ) {
    const seatResolver = (seat: number | null, chess: number): ResolvedUnitIdentity => this.resolveUnit(seat, chess);
    this.damageTracker = new DamageTracker(data, seatResolver);
    this.state.damage = this.damageTracker.rounds;
    this.assistTracker = new AssistTracker(data, seatResolver);
    this.state.assistances = this.assistTracker.rounds;
    this.attributor = new CovenantAttributor(data, (chess) => this.resolveUnit(this.seatUsed, chess));
    this.state.gameVersion = data.version ?? null;
    this.bondIdentifiers = new Set([...data.bonds.values()].map((bond) => bond.identifier));
    if (seatConfirmed) {
      this.mySeat = seat;
      this.state.mySeat = seat;
    }
  }

  private useVersion(version: string): void {
    const next = this.data.versions.get(version);
    if (!next || next === this.data) return;
    this.data = next;
    this.state.gameVersion = next.version;
    this.bondIdentifiers = new Set([...next.bonds.values()].map((bond) => bond.identifier));
    this.damageTracker.setData(next);
    this.assistTracker.setData(next);
    this.attributor.setData(next);
  }

  /**
   * 自动兼容新旧游戏版本（如 V3_1 与 V3_1_1）：
   *  - 收到 300 包时按预设干员映射精确锁定版本；
   *  - 无 300 时，在首批 302/306/354/379 上按棋子编号与盟约一致性锁定版本；
   *  - 若首包尚无法区分（例如仅含 1 个未改号干员），先按真实时间戳暂定版本，后续强证据仍可纠正。
   */
  private maybeSelectVersion(frame: Frame): void {
    if (this.versionLocked || this.data.versions.size <= 1 || frame.dir !== 's2c') return;
    if (frame.msg === 300) {
      const hit = detectVersionFrom300(frame.data, this.data);
      if (hit) {
        this.useVersion(hit);
        this.versionLocked = true;
      }
      return;
    }
    if (frame.msg === 802) {
      const byTime = detectVersionForTimestamp(frame.t, this.data);
      if (byTime && byTime !== this.data.version) {
        this.useVersion(byTime);
      }
      return;
    }
    if (![302, 306, 354, 379].includes(frame.msg)) return;
    const hit = detectVersionFromFrame(frame, this.data);
    if (hit) {
      this.useVersion(hit);
      this.versionLocked = true;
      return;
    }
    const byTime = detectVersionForTimestamp(frame.t, this.data);
    if (byTime && byTime !== this.data.version) {
      this.useVersion(byTime);
    }
  }

  /** 手动翻步用：拿当前状态快照 */
  snapshot(): ViewState {
    return cloneViewState(this.state);
  }

  /** 导出只含当前已经收到的事件；回放跳转重建引擎，因此不会带入未来日志。 */
  damageLog(): string {
    const header={type:'header',schema:1,scope:'boss-hp',rounds:this.state.damage,
      note:'341 是同战场上报伤害；348/344 op=20 是全队前三名累计值；366 是 Boss 20%/50%/80% 血线里程碑下限；玩家 settlement 为服务器结算值；伤害含其他来源及溢出，非全怪伤害。'};
    return [JSON.stringify(header),...this.damageTracker.events.map(e=>JSON.stringify({type:'damage',...e}))].join('\n')+'\n';
  }

  get current(): ViewState {
    return this.state;
  }

  /** 当前认定的本机座位（识别不到就退回构造参数）。 */
  get seatUsed(): number {
    return this.mySeat ?? this.seat;
  }

  /** 开局 300 包解析出的指定座位干员配置池（潜能、技能、模组、练度、自选盟约）；无 300 时返回空数组。 */
  getPlayerLoadouts(seat: number): readonly ChessOperatorLoadout[] {
    return this.playerLoadouts.get(seat) ?? [];
  }

  /** 开局 300 包解析出的全队 4 人干员配置池副本（按座位号 1–4 索引）。 */
  getAllPlayerLoadouts(): Record<number, ChessOperatorLoadout[]> {
    const out: Record<number, ChessOperatorLoadout[]> = {};
    for (const [seat, list] of this.playerLoadouts) {
      out[seat] = list.map((item) => ({ ...item, bondList: [...item.bondList] }));
    }
    return out;
  }

  /** 座位状态：供界面提示「正在看队友」 */
  get viewing(): number | null {
    return this.state.viewingSeat;
  }

  /**
   * 导出供外部无头战斗模拟器（Stronghold-Protocol）消费的完整战前状态快照。
   * 普通波次支持 303 预演，Boss 仅取当前回合已收到的 302 分组。
   */
  buildSimSnapshot(opts?: { seat?: number; targetRound?: number }): SimSnapshot | null {
    const round = opts?.targetRound ?? this.state.round;
    const seat = opts?.seat ?? this.seatUsed;
    if (round === 14 || round === 15) {
      const boss = this.state.boss;
      if (round !== this.state.round || !boss?.id || boss.round !== round) return null;
      const seats = new Set(boss.groups.flatMap(g => g.seats));
      if (seats.size && !seats.has(seat)) return null;
      const snap = this.buildSeatSnapshot(seat, round, true);
      if (!snap) return null;
      snap.boss = structuredClone(boss);
      snap.teammates = [];
      for (const other of seats) {
        if (other === seat) continue;
        const mate = this.buildSeatSnapshot(other, round, true);
        if (mate) snap.teammates.push(mate);
      }
      return snap;
    }
    if (!round || round < 1 || round > this.enemyPoolModeInfo().normalMax || !this.state.mapId) return null;
    return this.buildSeatSnapshot(seat, round, false);
  }

  private buildSeatSnapshot(seat: number, round: number, boss: boolean): SimSnapshot | null {
    const currentRound = this.state.round;
    const isSelf = seat === this.seatUsed;
    if (isSelf && !this.layoutKnown) return null;

    const rawRoster = isSelf ? this.roster : this.teammateRosters.get(seat) ?? null;
    const rawUnits = isSelf ? this.layout : this.teammateUnits.get(seat) ?? [];
    if (!rawRoster || !rawRoster.chars.length) return null;

    const isFutureWave = round !== currentRound;
    const waveActions = isFutureWave
      ? (this.state.wavePlan.find((w) => w.round === round)?.actions ?? [])
      : (this.state.wave?.round === round && this.state.wave.actions?.length
          ? this.state.wave.actions
          : (this.state.wavePlan.find((w) => w.round === round)?.actions ?? []));
    if (!boss && !waveActions.length) return null;

    const seatLoadouts = this.playerLoadouts.get(seat) ?? [];
    const hasLoadouts = seatLoadouts.length > 0;
    const itemByEnt = new Map(rawRoster.items.map((it) => [it.entityId, it]));
    const boundItems = new Set<number>();
    for (const c of rawRoster.chars) for (const eid of c.equips) boundItems.add(eid);
    const looseItems = rawRoster.items.filter((it) => !boundItems.has(it.entityId)).length;

    const posByEnt = new Map<number, UnitPos>();
    const summons: SimSummonSnapshot[] = [];
    for (const u of rawUnits) {
      if (u.f === 3) {
        if (u.x >= 2 && u.y >= 2) summons.push({ ownerUid: u.e, x: u.x, y: u.y, dir: u.d });
      } else {
        posByEnt.set(u.e, u);
      }
    }

    const board: SimUnitSnapshot[] = [];
    const bench: SimUnitSnapshot[] = [];
    const usedTiles = new Set<string>();
    for (const ch of rawRoster.chars) {
      const chessId = this.data.charIds.get(ch.chess);
      if (!chessId) continue;
      const baseChessId = this.data.upgradeOf.get(chessId) ?? chessId;
      const charId = this.data.avatars.get(ch.chess) ?? '';
      const loadout = this.playerLoadoutByKey.get(seat)?.get(baseChessId)
        ?? seatLoadouts.find((e) => e.chessId === baseChessId)
        ?? (charId ? seatLoadouts.find((e) => e.charId === charId) : undefined)
        ?? null;
      const resolved = resolveChessIdentity(this.data, ch.chess, loadout);
      const items = ch.equips
        .map((eid) => {
          const it = itemByEnt.get(eid);
          return it ? (this.data.itemIds.get(it.chess) ?? '') : '';
        })
        .filter(Boolean);
      const pos = posByEnt.get(ch.entityId);
      if (pos && pos.x >= 2 && pos.y >= 2) {
        const tk = `${pos.x},${pos.y}`;
        if (usedTiles.has(tk)) continue;
        usedTiles.add(tk);
        board.push({
          uid: ch.entityId,
          chessId,
          baseChessId,
          charId: loadout?.charId || resolved.av || charId,
          name: resolved.name,
          ...(resolved.standInFor ? { standInFor: resolved.standInFor } : {}),
          x: pos.x,
          y: pos.y,
          dir: pos.d,
          items,
          loadout: loadout ? { ...loadout, bondList: [...loadout.bondList] } : null,
        });
      } else {
        const slot = pos && pos.x < 1 ? Math.max(0, -pos.y) : bench.length;
        bench.push({
          uid: ch.entityId,
          chessId,
          baseChessId,
          charId: loadout?.charId || resolved.av || charId,
          name: resolved.name,
          ...(resolved.standInFor ? { standInFor: resolved.standInFor } : {}),
          x: pos?.x ?? 0,
          y: pos?.y ?? -slot,
          dir: 1,
          slot,
          ...(pos?.f === 0 && pos.x < 1 && pos.y <= 0 && slot < 10 ? { handSlot: slot } : {}),
          items,
          loadout: loadout ? { ...loadout, bondList: [...loadout.bondList] } : null,
        });
      }
    }
    if (!board.length) return null;

    const bondIdByNum = new Map<number, string>();
    for (const [id, def] of this.data.bonds.entries()) bondIdByNum.set(def.identifier, id);
    const bondRows = isSelf ? this.bondSnapshot?.rows : this.teammateBonds.get(seat)?.rows;
    const bonds: SimBondSnapshot[] = [];
    if (bondRows) {
      for (const row of bondRows.values()) {
        const id = bondIdByNum.get(row.identifier);
        if (!id) continue;
        bonds.push({ id, count: row.charCount, active: row.active, layers: row.stackCount });
      }
    } else {
      const viewBonds = isSelf
        ? this.state.covenants
        : (this.teammates.get(seat)?.covenants ?? []);
      for (const c of viewBonds) {
        bonds.push({ id: c.id, count: c.count, active: c.active, layers: c.stackCount ?? 0 });
      }
    }

    const mateView = this.teammates.get(seat);
    const bandId = this.initialBandIdOf(seat);
    const commandEffectId = isSelf
      ? (this.state.command?.id ?? null)
      : (mateView?.command?.id ?? null);

    const matchBands: string[] = [];
    const teammateBands: Array<{ seat: number; bandId: string | null }> = [];
    const teammateDeckCarriers: Array<{ seat: number; chessId: string; charId: string; loadout: SimUnitSnapshot['loadout'] }> = [];
    const hpBySeat = new Map<number, number>();
    for (const pl of this.state.players) if (pl.hp != null) hpBySeat.set(pl.seat, pl.hp);
    for (const [s, prof] of this.playerProfiles.entries()) {
      const pBandId = this.initialBandIdOf(s);
      if (pBandId && !matchBands.includes(pBandId)) matchBands.push(pBandId);
      if (s !== seat) {
        teammateBands.push({ seat: s, bandId: pBandId });
        if ((hpBySeat.get(s) ?? 1) <= 0) continue;
        const mRoster = s === this.seatUsed ? this.roster : this.teammateRosters.get(s);
        if (!mRoster) continue;
        const mLoadouts = this.playerLoadouts.get(s) ?? [];
        for (const ch of mRoster.chars) {
          const cid = this.data.charIds.get(ch.chess);
          if (!cid) continue;
          const baseCid = this.data.upgradeOf.get(cid) ?? cid;
          const rawCharId = this.data.avatars.get(ch.chess) ?? '';
          const ld = mLoadouts.find((e) => e.chessId === baseCid)
            ?? (rawCharId ? mLoadouts.find((e) => e.charId === rawCharId) : undefined)
            ?? null;
          const charId = ld?.charId || rawCharId;
          // 可露希尔 T2 极限调度（closur_t_2[atk]）为全队共享 DeckBuff，备战席与队友携带均对己方罗德岛干员生效
          if (charId !== 'char_4228_closur') continue;
          teammateDeckCarriers.push({
            seat: s,
            chessId: cid,
            charId,
            loadout: ld ? { ...ld, bondList: [...ld.bondList] } : null,
          });
        }
      }
    }
    for (const [s, inferredBandId] of this.inferredBandBySeat.entries()) {
      if (this.playerProfiles.has(s)) continue;
      if (inferredBandId && !matchBands.includes(inferredBandId)) matchBands.push(inferredBandId);
      if (s !== seat) teammateBands.push({ seat: s, bandId: inferredBandId });
    }

    const bounties = (this.seatBounties.get(seat) ?? [])
      .filter((b) => round >= b.startRound && round <= b.untilRound)
      .map((b) => b.id);
    const extraRec = !isFutureWave ? this.seatExtraEnemies.get(seat) : undefined;
    const hasExtraEnemiesSync = Boolean(extraRec && extraRec.round === round);
    const extraEnemies = hasExtraEnemiesSync ? extraRec!.items.map((e) => ({ ...e })) : [];
    const roundEnemyEffs = !isFutureWave ? this.roundEnemyEffects.get(round) : undefined;
    const currentEnemyEffs = isFutureWave ? this.roundEnemyEffects.get(currentRound) : undefined;

    return {
      ...(boss ? { hp: hpBySeat.get(seat) ?? 10 } : {}),
      gameVersion: this.state.gameVersion,
      modeId: this.state.modeId,
      mapId: this.state.mapId,
      round,
      currentRound,
      isFutureWave,
      phase: this.state.phase,
      seat,
      isSelf,
      hasLoadouts,
      shopLevel: isSelf ? (this.state.term ?? 1) : (mateView?.term ?? 1),
      funds: isSelf ? (this.state.gold ?? 0) : (mateView?.gold ?? 0),
      looseItems,
      board,
      bench,
      summons,
      bonds,
      bandId,
      commandEffectId,
      matchBands,
      teammateBands,
      teammateDeckCarriers,
      bounties,
      extraEnemies,
      hasExtraEnemiesSync,
      pickedBuffChoices: this.pickedBuffChoices.map((c) => ({ ...c })),
      cmdUses: isSelf && !isFutureWave ? this.roundCmdUses.map((u) => ({ ...u })) : [],
      roundStats: isSelf && !isFutureWave
        ? { ...this.roundActionStats }
        : { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0 },
      waveActions: waveActions.map((a) => ({ id: a.id, count: a.count, index: a.index })),
      ...(roundEnemyEffs?.length ? { enemyEffects: roundEnemyEffs.map((e) => ({ ...e })) } : {}),
      ...(currentEnemyEffs?.length ? { currentEnemyEffects: currentEnemyEffs.map((e) => ({ ...e })) } : {}),
      actualBattle: isSelf && !isFutureWave && this.state.battle ? { ...this.state.battle } : null,
    };
  }

  /** 喂一帧，返回这一帧产生的步骤（可能 0 个）。 */
  push(frame: Frame): Step[] {
    const out: Step[] = [];
    this.maybeSelectVersion(frame);
    if (this.optimisticUntil && frame.t > this.optimisticUntil) {
      this.optimisticUntil = 0;
      this.state.bench = this.state.bench.filter((u) => u.id >= 0);
      this.state.beq = this.state.beq.filter((u) => u.id >= 0);
      this.state.board = this.state.board.filter((u) => u.id >= 0);
    }
    const { msg, dir, data } = frame;
    if (dir === 's2c') {
      if (msg === 802) this.onRoomSync(frame, out);
      else if (msg === 300) this.onChessTable(frame, out);
      else if (msg === 302) this.onTeamSync(frame, out);
      else if (msg === 306) this.onSnapshot(frame, out);
      else if (msg === 354) this.onReceipt(frame, out);
      else if (msg === 328) this.onLayoutReceipt(frame);
      else if (msg === 379) this.onBattleSnapshot(frame, out);
      else if (msg === 310) this.onHp(frame, out);
      else if (msg === 332) this.onDecisionPick(frame, out);
      else if (msg === 348) this.onCombat(frame, out);
      else if (msg === 344) this.onCombatBatch(frame, out);
      else if (msg === 366) this.onBossMilestone(frame, out);
    } else {
      if (!this.explicitPhase && this.state.phase === 'prep' && BATTLE_MSGS.has(msg))
        this.setPhase('battle', frame.t, out, '未收到阶段同步，依据战斗上报识别');
      if (msg === 303) this.onSpawnPlan(frame, out);
      else if (msg === 307) this.onReadyToggle(frame);
      else if (msg === 317) this.onBuy(frame, out);
      else if (msg === 315) this.onRefresh(frame, out);
      else if (msg === 321) this.onUpgrade(frame, out);
      else if (msg === 325) this.onSell(frame, out);
      else if (msg === 323) this.onItemAction(frame, out);
      else if (msg === 319) this.onLock(frame, out);
      else if (msg === 376) this.onUseCommand(frame, out);
      else if (msg === 327) this.onLayout(frame, out);
      // 335/337 是客户端上报的逐次击杀 / 非击杀离场，属于 c2s（之前放在 s2c 分支，
      // 所以结算里的「击杀/漏怪」一直是 0）
      // 355 = 「切到某个座位看棋盘」：1 字节座位号。切回自己时也会发一条。
      else if (msg === 355) {
        this.viewSeat = data.length ? data[0] : null;
        // 本机棋盘已在本地，队友则等对应的实时快照到达后再切换。
        if (this.mySeat != null && this.viewSeat === this.mySeat) this.state.viewingSeat = null;
      }
      else if (msg === 331) this.onBountyPick(data.length ? data[0] : -1);
      else if (msg === 333) this.onCommandPick(frame, out);
      else if (msg === 335 && this.state.phase === 'battle') this.kills += 1;
      else if (msg === 337 && this.state.phase === 'battle') this.leaks += 1;
      else if (msg === 339) {
        if (this.attributor.onBattle339(frame.data, frame.t)) {
          this.state.covenantAttribution = this.attributor.snapshot();
        }
      }
      else if (msg === 311) this.onResult(frame, out);
      else if (msg === 367) this.onAssistKill(frame);
      else if (msg === 369) this.onAssistLeak(frame);
      else if (msg === 313) this.onAssistSettlement(frame, out);
      else if (msg === 341) this.onCombat(frame, out);
    }
    // 等待可超过 90 秒；录包中断时保留未结算，不能把超时或一次扣血当成协防结束。
    return out;
  }

  // ---------- 服务器下发 ----------

  private onCombat(frame: Frame, out: Step[]): void {
    const down=frame.dir==='s2c', packet=parseCombatPacket(frame.data,down);
    if(!packet) return;
    this.applyCombatPackets([packet], down, frame.t, out);
  }

  private onCombatBatch(frame: Frame, out: Step[]): void {
    const packets = parseCombatBatch(frame.data);
    if (!packets?.length) return;
    this.applyCombatPackets(packets, true, frame.t, out);
  }

  private applyCombatPackets(packets: CombatPacket[], down: boolean, at: number, out: Step[]): void {
    // 新回合休整/结算后的尾包仍属于上一场；只有明确的下一场开战才更新归属。
    const round=this.combatRound;
    if(round===null) return;
    let changed=false;
    let layersChanged = false;
    this.damageTracker.ensure(round,at,true);
    for(const packet of packets) {
      if(down) {
        if(this.combatSeen.has(packet.seq))continue;
        this.combatSeen.add(packet.seq);
        const boss=this.state.boss?.round===round?this.state.boss:null;
        if (boss) for (const a of packet.actions) {
          // Boss 战共享生命独立于各座位的个人生命。
          if (a.op === 9 && a.params.length === 2 && a.params[0] >= 0) boss.teamHp = a.params[0];
          if (a.op !== 8) continue;
          boss.hp=a.params[0];boss.maxHp=Math.max(boss.maxHp??0,boss.hp);
          this.damageTracker.setBossMaxHp(round, boss.maxHp);
        }
      } else if (this.mySeat != null && round === this.state.round && this.state.phase === 'battle') {
        for (const action of packet.actions) {
          if (action.op === 12 && this.attributor.onBossLayers(round, this.mySeat, action.params)) layersChanged = true;
        }
      }
      if(this.damageTracker.apply(round,packet,down,at)) changed=true;
    }
    if (layersChanged) {
      this.state.covenantAttribution = this.attributor.snapshot();
      this.state.covenants = this.computeCovenants(this.state.board, this.state.bench, this.bondSnapshot, true);
    }
    if(changed && round===this.state.round && this.state.phase==='battle' && at-this.lastDamageLog>=10000) {
      this.lastDamageLog=at;
      this.emitDamage(out,at,false);
    }
  }

  private onBossMilestone(frame: Frame, out: Step[]): void {
    const milestone = parseBossMilestone(frame.data);
    if (!milestone) return;
    const round = this.combatRound
      ?? (this.state.boss?.round === this.state.round ? this.state.round : null)
      ?? ([14, 15].includes(this.state.round) ? this.state.round : null);
    if (round === null) return;
    this.damageTracker.ensure(round, frame.t, true);
    if (this.state.boss?.round === round && this.state.boss.maxHp) {
      this.damageTracker.setBossMaxHp(round, this.state.boss.maxHp);
    }
    const changed = this.damageTracker.applyMilestone(round, milestone.seat, milestone.ratio);
    if (changed && round === this.state.round && this.state.phase === 'battle' && frame.t - this.lastDamageLog >= 10000) {
      this.lastDamageLog = frame.t;
      this.emitDamage(out, frame.t, false);
    }
  }

  private emitDamage(out:Step[],at:number,finished:boolean):void {
    const row=this.state.damage.find(r=>r.round===this.state.round);
    if(!row || (finished && row.endedAt!==null))return;
    if(finished)this.damageTracker.finish(row,at);
    this.emit(out,at,'damage',`R${row.round} Boss 伤害${finished?'结算':'统计'}`,
      row.players.map(p=>`座位 ${p.seat}：${p.damage===null?'待同步':p.damage}${
        p.source==='ranking'?'（榜单下限）'
          :p.source==='milestone'?`（≥${Math.round((p.milestoneRatio??0)*100)}%血线）`
          :p.source==='settlement'?'（服务器）':''
      }`).join(' · '));
  }

  /** 段头解不出来时认自己的段：与当前拥有表实体重合最多的那一段（至少 2 个实体）。 */
  private matchOwnSegment(segs: TeamSeg[]): TeamSeg | null {
    const known = new Set<number>([
      ...(this.roster?.chars ?? []).map((c) => c.entityId),
      ...(this.roster?.items ?? []).map((i) => i.entityId),
    ]);
    if (!known.size) return null;
    let best: TeamSeg | null = null;
    let bestHit = 0;
    for (const seg of segs) {
      const ids = [...seg.chars.map((c) => c.entityId), ...seg.items.map((i) => i.entityId)];
      const hit = ids.filter((e) => known.has(e)).length;
      if (hit > bestHit) {
        bestHit = hit;
        best = seg;
      }
    }
    return bestHit >= 2 ? best : null;
  }

  /**
   * 座位未知时（中途开始采集），用当前布局里的实体去撞各段拥有表：
   * 你自己的 327 只会列自己场上的单位，重合最多的那一段就是自己。
   */
  private matchSeatByLayout(segs: TeamSeg[]): number | null {
    if (!this.layout.length) return null;
    const mine = new Set(this.layout.filter((u) => u.f !== 1 && u.f !== 3).map((u) => u.e));
    if (mine.size < 2) return null;
    let best: { seat: number; hit: number } | null = null;
    let tie = false;
    for (const seg of segs) {
      const seat = seg.head?.seat;
      if (seat == null) continue;
      const hit = seg.chars.filter((c) => mine.has(c.entityId)).length;
      if (!best || hit > best.hit) {
        best = { seat, hit };
        tie = false;
      } else if (hit === best.hit) tie = true;
    }
    // 至少要撞上 2 个、且不能并列，否则宁可继续等 306
    return best && best.hit >= 2 && !tie ? best.seat : null;
  }

  /** 房间服 802 号包：赛前识别本局 Ban 位（含单人模式左/右两组预览）并切入 `prematch` 阶段。 */
  private onRoomSync(frame: Frame, out: Step[]): void {
    const parsed = parseRoomBanPool(frame.data);
    if (!parsed || !parsed.sets.length) return;
    const options: BanPoolOptionView[] = parsed.sets.map((s) => ({
      index: s.index,
      label: parsed.sets.length > 1 ? (s.index === 0 ? '左组' : s.index === 1 ? '右组' : `方案${s.index + 1}`) : '本局',
      ...buildBanOptionView(s, this.data),
    }));
    const prevSig = this.banPoolSignature(this.state.banPool);
    const nextPool: BanPoolView = {
      source: 'prematch',
      roomState: parsed.state,
      bonds: options[0].bonds,
      phoneCombos: options[0].phoneCombos,
      pagerCombos: options[0].pagerCombos,
      options,
    };
    this.state.banPool = nextPool;
    if (this.state.round === 0) {
      if (!this.state.modeId) this.state.modeId = parsed.modeId;
      this.state.phase = 'prematch';
    }
    const nextSig = this.banPoolSignature(nextPool);
    if (nextSig !== prevSig) {
      const names = nextPool.bonds.map((b) => b.name).join('、');
      this.emit(out, frame.t, 'prematch', '赛前 Ban 位', `禁用 ${nextPool.bonds.length} 个盟约：${names}`);
    }
  }

  private banPoolSignature(pool: BanPoolView | null): string {
    if (!pool) return '';
    return pool.options
      .map((o) => `${o.index}:${o.bonds.map((b) => `${b.id}=${b.survivors.length}`).join(',')}`)
      .join('|');
  }

  /** 300 号包：补「自选编队槽位 → 干员」的映射、4 人玩家档案、本局模式/地图、双 Boss 预告、3 种随机出怪类型与 Ban 位；重连时同步恢复内嵌的 302 当前回合状态。 */
  private onChessTable(frame: Frame, out: Step[]): void {
    const header = parseChessHeader(frame.data);
    // 重连会重发棋子表，但不一定重发开局出怪计划。仅同一局保留计划和已观测的回合数据。
    const sameMatch = Boolean(header?.seed) && header!.seed === this.matchSeed
      && header!.modeId === this.state.modeId && header!.mapId === this.state.mapId;
    this.matchSeed = header?.seed;
    if (!sameMatch) {
      this.state.wavePlan = [];
      this.state.wave = null;
      this.roundEnemyTypes.clear();
      this.roundEnemyEffects.clear();
    }
    this.state.modeId = header?.modeId ?? null;
    this.state.mapId = header?.mapId ?? null;
    const parsedBan = parseChessBanPool(frame.data);
    if (parsedBan && parsedBan.bannedBonds.length) {
      const option = buildBanOptionView(
        { index: 0, bannedBonds: parsedBan.bannedBonds, bannedMap: parsedBan.bannedMap },
        this.data,
      );
      this.state.banPool = {
        source: 'battle',
        ...option,
        options: [{ index: 0, label: '本局', ...option }],
      };
    }
    const makeBoss = (id: string | undefined, hidden: boolean): PlannedBossInfo | null => {
      if (!id) return null;
      const def = this.data.bosses.get(id);
      return { id, name: def?.name ?? id, enemyId: def?.enemyId ?? '', hidden };
    };
    const normalBoss = makeBoss(header?.bossId, false);
    const hiddenBoss = makeBoss(header?.hiddenBossId, true);
    this.state.plannedBosses = normalBoss || hiddenBoss ? { normal: normalBoss, hidden: hiddenBoss } : null;
    this.teammates.clear();
    this.playerProfiles.clear();
    if (!sameMatch) this.inferredBandBySeat.clear();
    this.playerLoadouts.clear();
    this.playerLoadoutByKey.clear();
    this.baseKeyOf.clear();
    this.teammateBonds.clear();
    this.teammateUnits.clear();
    this.teammateRosters.clear();
    this.seatBounties.clear();
    this.seatExtraEnemies.clear();
    this.state.extraEnemies = [];
    this.pickedBuffChoices = [];
    this.seenDecisionPicks.clear();
    this.roundCmdUses = [];
    this.roundActionStats = { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0 };
    if (this.state.round > 0) this.playerLiveMeta.clear();
    this.state.players = [];
    this.state.prepReady = false;
    this.lastReadyReqAt = 0;
    this.lastReadyReqVal = null;
    // 同一局重连不清空归因与服务器层数快照：重连前的来源仍然有效，下一张权威盟约表会接着上次的层数和阵容算差额。
    if (!sameMatch) {
      this.bondSnapshot = null;
      this.lastServerRoster = null;
      this.attributor.reset();
      this.state.covenantAttribution = null;
    } else {
      this.attributor.onReconnect();
    }
    this.state.predictedLayers = null;
    for (const p of parseChessPlayers(frame.data)) {
      this.playerProfiles.set(p.seat, {
        uid: p.uid,
        nick: p.nick,
        nickNum: p.nickNum,
        avatarType: p.avatarType,
        avatarId: p.avatarId,
        assistantCharId: p.assistantCharId,
        namecardId: p.namecardId,
        initialBandId: p.initialBandId,
      });
    }
    for (const group of parseChessLoadouts(frame.data)) {
      this.playerLoadouts.set(group.seat, group.entries);
      this.playerLoadoutByKey.set(group.seat, new Map(group.entries.map((e) => [e.chessId, e])));
    }
    this.refreshCovenants();
    const validTypes = new Set(Object.keys(this.data.enemyPool?.types ?? {}));
    const parsedTypes = parseChessEnemyTypes(frame.data, validTypes).filter((t) => t !== 'SPECIAL');
    this.enemyPoolTypes = parsedTypes;
    this.enemyPoolFromStart = parsedTypes.length > 0;
    this.refreshEnemyPool();
    const map = parseDiyMap(frame.data);
    // 300 是这一局的棋子表：先清空，避免上一局的自选映射残留（槽位编号是每局重新分配的）
    this.data.diySlotChar.clear();
    for (const [slot, charId] of map) this.data.diySlotChar.set(slot, charId);
    this.syncMyDiyFallback();
    // 断线重连场景下服务器不再单独发 s2c:302，而是把当前回合完整 302 快照直接嵌在 300 最后一个 bannedMap 之后；
    // 仅在状态码为真实对局阶段（parseGamePhase 非空，排除 code=1 开局加载屏）时立即接管，避免滞留在赛前 Ban 位面板。
    const embeddedSync = parseChessSyncTail(frame.data, validTypes);
    if (embeddedSync && parseGamePhase(embeddedSync)) {
      this.onTeamSync({ ...frame, msg: 302, data: embeddedSync }, out);
    }
  }

  /** 将本机 300 编队池中的 DIY 槽位补充写入 diySlotChar，避免多人同槽选不同干员时无 seat 兜底丢失。 */
  private syncMyDiyFallback(): void {
    const seat = this.mySeat;
    if (seat == null) return;
    const entries = this.playerLoadouts.get(seat);
    if (!entries?.length) return;
    for (const e of entries) {
      if (e.charType !== 3 || !e.charId) continue;
      const m = /chess_char_(\d+)_diy(\d+)/.exec(e.chessId);
      if (m) this.data.diySlotChar.set(`${m[1]}:${m[2]}`, e.charId);
    }
  }

  private enemyPoolModeInfo(): { single: boolean; normalMax: number } {
    const pool = this.data.enemyPool;
    if (pool && this.state.modeId && pool.modes[this.state.modeId]) return pool.modes[this.state.modeId];
    return { single: false, normalMax: 13 };
  }

  private refreshEnemyPool(): void {
    const pool = this.data.enemyPool;
    if (!pool) {
      this.state.enemyPool = null;
      return;
    }
    const modeInfo = this.enemyPoolModeInfo();
    const ordered: string[] = this.enemyPoolTypes.length
      ? [...this.enemyPoolTypes]
      : [];
    if (!ordered.length) {
      for (const [, code] of [...this.roundEnemyTypes.entries()].sort((a, b) => a[0] - b[0])) {
        if (code !== 'SPECIAL' && !ordered.includes(code)) ordered.push(code);
      }
    }
    if (!ordered.length && !this.roundEnemyTypes.size) {
      this.state.enemyPool = null;
      return;
    }
    const currentType = this.state.round >= 1 && this.state.round <= modeInfo.normalMax
      ? (this.roundEnemyTypes.get(this.state.round) ?? null)
      : null;
    const types: EnemyTypeQuota[] = [...ordered, 'SPECIAL'].map((code) => {
      const def = pool.types[code];
      const rounds = [...this.roundEnemyTypes.entries()]
        .filter(([, t]) => t === code)
        .map(([r]) => r)
        .sort((a, b) => a - b);
      const max = code === 'SPECIAL'
        ? null
        : (modeInfo.single ? (def?.countSingle ?? 4) : (def?.countMulti ?? 3));
      const used = rounds.length;
      return {
        code,
        name: def?.name ?? code,
        used,
        max,
        rounds,
        exhausted: max != null && used >= max,
        current: currentType === code,
      };
    });
    this.state.enemyPool = {
      fromStart: this.enemyPoolFromStart,
      normalMax: modeInfo.normalMax,
      currentType,
      currentTypeName: currentType ? (pool.types[currentType]?.name ?? currentType) : null,
      types,
    };
  }

  /** 单个 id 属于哪类决策选项；null = 不是候选项（敌人配置、场景标记等） */
  private kindOfOption(id: string): 'bounty' | 'equip' | 'buff' | null {
    if (/^enemyeffect_/.test(id)) return 'bounty';
    if (/^chess_item_/.test(id)) return 'equip';
    const t = this.data.effectInfo.get(id)?.t;
    if (t === 'BUFF_GAIN' || t === 'ENEMY_GAIN') return t === 'ENEMY_GAIN' ? 'bounty' : 'buff';
    return null;
  }

  /** 由决策事件 ID 兜底识别类别（防止新版本新增效果 ID 未入表时退化为 unknown） */
  private kindOfDecisionEvent(eventId?: string): 'bounty' | 'equip' | 'buff' | null {
    if (!eventId) return null;
    if (/^(enemy_initial|bossInitial|bounty_hunter|hunter_band)/i.test(eventId)) return 'bounty';
    if (/^(equip_free|artifact_paid)/i.test(eventId)) return 'equip';
    if (/^(buff_select|hardbuff_select)/i.test(eventId)) return 'buff';
    return null;
  }

  /** 将已按二进制头解出的决策候选池归类为悬赏 / 装备 / 机变 */
  private classifyDecisionPool(
    ids: string[],
    eventId?: string,
  ): { ids: string[]; kind: 'bounty' | 'equip' | 'buff' } | null {
    if (!ids.length) return null;
    const kinds = new Set<'bounty' | 'equip' | 'buff'>();
    for (const id of ids) {
      const k = this.kindOfOption(id);
      if (k) kinds.add(k);
    }
    if (kinds.size === 1) {
      const [kind] = kinds;
      return { ids, kind };
    }
    if (kinds.size === 0) {
      const fallback = this.kindOfDecisionEvent(eventId);
      if (fallback) return { ids, kind: fallback };
    }
    return null;
  }

  /** 在头部 token 里找「连续至少 minLen 个同类」的候选池（取最后一段，仅作二进制头解析失败时的兜底） */
  private findDecisionPool(
    tokens: string[],
    minLen = 6,
  ): { ids: string[]; kind: 'bounty' | 'equip' | 'buff' } | null {
    let best: { ids: string[]; kind: 'bounty' | 'equip' | 'buff' } | null = null;
    let i = 0;
    while (i < tokens.length) {
      const kind = this.kindOfOption(tokens[i]);
      if (!kind) {
        i++;
        continue;
      }
      let j = i + 1;
      while (j < tokens.length && this.kindOfOption(tokens[j]) === kind) j++;
      if (j - i >= minLen) {
        best = { ids: tokens.slice(i, j), kind };
      }
      i = j;
    }
    return best;
  }

  /** 候选 id → 显示名（悬赏用怪物名，装备用装备名，机变用增益名） */
  private decisionName(id: string): string {
    const info = this.data.effectInfo.get(id);
    if (this.decisionKind === 'bounty') return info?.en ?? info?.n ?? id;
    if (this.decisionKind === 'equip') {
      const hit = [...this.data.charIds.entries()].find(([, k]) => k === id) ??
        [...this.data.itemIds.entries()].find(([, k]) => k === id);
      return hit ? this.resolveUnit(this.seatUsed, hit[0]).name : (info?.n ?? id);
    }
    return info?.n ?? id;
  }

  /** 说明太长会把日志行撑开：取第一行并截断 */
  private shortText(text: string | undefined, max = 60): string {
    const one = (text ?? '').split('\n')[0].trim();
    return one.length > max ? `${one.slice(0, max)}…` : one;
  }

  private buildWaveView(
    entries: Array<WaveEntry & { group?: number }>,
    round: number,
    scope?: 'team',
  ): WaveView {
    const order: string[] = [];
    const byId = new Map<string, number>();
    for (const e of entries) {
      if (!byId.has(e.id)) order.push(e.id);
      byId.set(e.id, (byId.get(e.id) ?? 0) + e.count);
    }
    const enemies = order.map((id) => ({
      id,
      name: this.data.enemyNames.get(id) ?? id.replace(/^enemy_\d+_/, ''),
      count: byId.get(id) ?? 0,
    }));
    const total = enemies.reduce((n, e) => n + e.count, 0);
    const actions = entries.map((e) => ({
      id: e.id,
      count: e.count,
      index: e.index,
      ...(e.group != null ? { group: e.group } : {}),
    }));
    return { ...(scope ? { scope } : {}), round, total, groups: entries.length, enemies, actions };
  }

  /**
   * c2s 303：开局 R1 加载期客户端上报的全 15 回合出怪计划。
   * 不修改 enemyPool 已出现计数（仍按已抵达回合推进），独立存于 state.wavePlan 供提前预览。
   */
  private onSpawnPlan(frame: Frame, out: Step[]): void {
    const entries = parseSpawnPlan(frame.data);
    if (!entries?.length) return;
    const byRound = new Map<number, WaveEntry[]>();
    for (const e of entries) {
      let list = byRound.get(e.round);
      if (!list) {
        list = [];
        byRound.set(e.round, list);
      }
      list.push(e);
    }
    const { normalMax } = this.enemyPoolModeInfo();
    const pool = this.data.enemyPool;
    const plan: WaveView[] = [...byRound.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([round, list]) => {
        const view = this.buildWaveView(list, round);
        if (round >= 1 && round <= normalMax) {
          const code = classifyWaveEnemyType(pool, view.enemies.map((e) => e.id), this.enemyPoolTypes, round);
          if (code) {
            view.enemyType = code;
            view.enemyTypeName = pool?.types[code]?.name ?? code;
          }
        } else if (round === normalMax + 1 && this.state.plannedBosses?.normal) {
          view.boss = this.state.plannedBosses.normal;
        } else if (round === normalMax + 2 && this.state.plannedBosses?.hidden) {
          view.boss = this.state.plannedBosses.hidden;
        }
        return view;
      });
    if (!plan.length) return;
    const unchanged = this.state.wavePlan.length === plan.length
      && this.state.wavePlan.every((w, i) => w.round === plan[i].round && w.total === plan[i].total && w.groups === plan[i].groups);
    this.state.wavePlan = plan;
    if (unchanged) return;
    const bosses = [this.state.plannedBosses?.normal?.name, this.state.plannedBosses?.hidden?.name].filter(Boolean);
    const first = plan[0].round, last = plan[plan.length - 1].round;
    this.emit(
      out,
      frame.t,
      'start',
      `已捕获全 ${plan.length} 回合出怪计划（R${first}–R${last}）`,
      bosses.length ? `首领预告：${bosses.join(' / ')}` : `共 ${entries.length} 组刷怪条目`,
    );
  }

  /**
   * 本回合敌人预览。
   *
   * 数据在回合开始那条 302 的头部：每条 = 敌人 id + 序号 + 数量 + 回合号。
   * 数量与实战（击杀+漏怪）逐回合吻合，多出来的 1~2 只是悬赏效果加进来的怪。
   */
  private applyWave(
    entries: Array<WaveEntry & { group?: number }>,
    out: Step[],
    at: number,
    round: number,
    scope?: 'team',
  ): void {
    // 悬赏只在自己选的生效回合里显示（「两场」= 本回合 + 下一回合，「每场」= 一直有效）
    if (this.state.bounty && !this.bountyRounds.includes(round)) this.state.bounty = null;
    const prev = this.state.wave;
    if (prev && prev.round === round && prev.groups === entries.length && prev.scope === scope) return;
    const view = this.buildWaveView(entries, round, scope);
    this.state.wave = view;
    const { normalMax } = this.enemyPoolModeInfo();
    if (!scope && round >= 1 && round <= normalMax) {
      const classified = classifyWaveEnemyType(
        this.data.enemyPool,
        view.enemies.map((e) => e.id),
        this.enemyPoolTypes,
        round,
      );
      if (classified) this.roundEnemyTypes.set(round, classified);
      this.refreshEnemyPool();
    }
    this.emit(
      out,
      at,
      'wave',
      `本回合敌人 · ${view.total} 只（${entries.length} 组）`,
      view.enemies.map((e) => `${e.name}×${e.count}`).join(' / '),
    );
  }

  /**
   * 指令 id → 展示结构。
   *
   * 费用/已用/上限用包里带的实际值（打包速递这类费用会随回合降），没有就退回静态表。
   * `isCurrent=false`（三选一候选）时不能用包里的次数——候选那几条的尾巴是 `[序号][0]`。
   */
  private commandView(tok: CommandToken, isCurrent = true): CommandView {
    const info = this.data.skills.get(tok.id);
    const limit = isCurrent && tok.limit ? tok.limit : (info?.k ?? 0);
    const used = isCurrent ? tok.used : 0;
    return {
      id: tok.id,
      name: info?.n ?? tok.id,
      ...(info?.b ? { band: info.b } : {}),
      kind: info?.t ?? '',
      cost: tok.cost || info?.c || 0,
      used,
      limit,
      left: limit > 0 ? Math.max(0, limit - used) : 0,
      desc: info?.d ?? '',
    };
  }

  /** 读取指定座位的开局初始策略 id（优先 s2c:300 档案，缺失时回退本局从指令块推断的策略如 band_random）。 */
  public initialBandIdOf(seat: number | null): string | null {
    if (seat == null) return null;
    return this.playerProfiles.get(seat)?.initialBandId || this.inferredBandBySeat.get(seat) || null;
  }

  private noteCommandBlock(seat: number | null, block: CommandBlock): void {
    if (seat == null) return;
    if (block.choiceEvent === 'skill_change_2' || block.current?.id === 'aceffect_band_72') {
      this.inferredBandBySeat.set(seat, 'band_random');
    }
  }

  /**
   * 应用解析好的指令块（来自 302 / 306 / 354）。
   *
   * 候选列表（`skill_change_1` 三选一 / `skill_change_2` 二选一）与当前指令由 `parseCommandBlock` 分离。
   */
  private applyCommands(block: CommandBlock, out: Step[], at: number, ownPrep: boolean): void {
    if (!block.current && !block.choices.length) return;
    const prevId = this.state.command?.id ?? null;
    const current = block.current ? this.commandView(block.current) : this.state.command;
    const choices = block.choices.map((t) => this.commandView(t, false));
    this.state.commandChoices = choices.length >= 2 ? choices : null;
    if (ownPrep && this.mySeat != null && block.current?.id === 'aceffect_band_91' &&
        prevId === block.current.id && this.state.command?.used === 0 && block.current.used === 1) {
      // 回执未携带目标。若多次请求尚未消歧，不把最后一条猜作已消费。
      const requests = this.roundCmdUses.filter(use => use.id === block.current!.id);
      if (requests.length === 1 && requests[0].targetEntityId) requests[0].confirmed = true;
    }
    if (block.current) this.state.command = current;
    if (this.state.players.length) this.syncPlayers();
    const sig = `${current?.id ?? ''}|${current?.cost ?? 0}|${choices.map((c) => c.id).join(',')}`;
    if (sig === this.commandSig) return;
    this.commandSig = sig;
    if (block.current && current) {
      const dup = this.justPicked && this.justPicked.id === current.id && at - this.justPicked.at < 5000;
      if (dup) this.justPicked = null;
      // 第一次认出来也记一条：中途开始采集时，这条就是「你这局带的是什么指令」的答案
      if (prevId !== current.id && !dup) {
        const kind = current.kind === 'ACTIVE'
          ? ['主动', current.cost > 0 ? `${current.cost} 金` : '', current.limit > 0 ? `每回合 ${current.limit} 次` : '']
              .filter(Boolean)
              .join(' · ')
          : '被动';
        this.emit(out, at, 'command', `指令 → ${current.name}`, [kind, this.shortText(current.desc)].filter(Boolean).join(' · '));
      }
    }
    if (choices.length >= 2) {
      const label = choices.length === 2 ? '指令二选一 · 2 选 1' : `指令三选一 · ${choices.length} 选 1`;
      this.emit(out, at, 'command', label, choices.map((c) => c.name).join(' / '));
    }
  }

  /** 指令三选一的点选：c2s 333 = 1 字节序号（0 起） */
  private onCommandPick(frame: Frame, out: Step[]): void {
    const idx = frame.data.length ? frame.data[0] : -1;
    const choices = this.state.commandChoices;
    if (!choices || idx < 0 || idx >= choices.length) return;
    const picked = choices[idx];
    this.state.commandChoices = null;
    this.justPicked = { id: picked.id, at: frame.t };
    this.emit(out, frame.t, 'command', `你选了 ${picked.name}`,
      [picked.kind === 'ACTIVE' ? `主动 · ${picked.cost} 金` : '被动', this.shortText(picked.desc)]
        .filter(Boolean)
        .join(' · '));
  }

  /**
   * 376（c2s，3 字节 000000）= **使用主动指令**，不是「刷新装备槽」。
   * 看上去像刷装备槽，是因为第一局带的指令正好是【精巧设计】（费用 0、每回合 2 次、
   * 效果就是「让调度中心那件装备换一件」）。这一局换成了【专享情报】（3 金、特殊刷新），
   * 同一个消息号干的是完全不一样的事，所以标题只写「使用指令」，具体效果看指令名。
   */
  private onUseCommand(frame: Frame, out: Step[]): void {
    const cmd = this.state.command;
    // 拖拽指向某干员的主动策略（强制休整/条文修正/御守之力/东之极道）为 11 字节，末尾 u32 为目标干员 entityId
    const targetEntityId =
      frame.data.length >= 11 && frame.data[0] === 1
        ? u32(frame.data, frame.data.length - 4)
        : (frame.data.length >= 4 ? u32(frame.data, 0) : undefined);
    const soldUnit = targetEntityId
      ? ([...(this.lastServerRoster?.board ?? []), ...(this.lastServerRoster?.bench ?? [])].find((u) => u.id === targetEntityId))
      : undefined;
    if (cmd?.id) {
      this.roundCmdUses.push({ id: cmd.id, targetEntityId: targetEntityId ?? null });
    }
    this.attributor.onClientAction(376, frame.t, { targetEntityId, soldUnit });
    const parts: string[] = [];
    if (cmd?.kind === 'ACTIVE') parts.push(cmd.cost > 0 ? `主动 · -${cmd.cost} 金` : '主动');
    else if (cmd?.kind === 'PASSIVE') parts.push('被动');
    // 用之前还剩几次（用过之后的数字由紧随其后的 306/354 刷新）
    if (cmd && cmd.limit > 0) parts.push(`剩 ${cmd.left} 次`);
    this.emit(out, frame.t, 'command', `使用指令 · ${cmd?.name ?? '主动指令'}`, parts.join(' · '));
  }

  /** 决策：332 = [座位][选了第几项][0…]；候选池顺序见 parseDecisionPool 的注释 */
  private onDecisionPick(frame: Frame, out: Step[]): void {
    const p = frame.data;
    if (p.length < 2) return;
    const seat = p[0];
    const idx = p[1];
    const id = this.decisionPool[idx];
    if (!id) return;
    const name = this.decisionName(id);
    const info = this.data.effectInfo.get(id);
    const mine = seat === this.seatUsed;
    this.attributor.onDecisionPick(id);
    this.recordDecisionPick(seat, idx, id, this.decisionKind);
    if (mine) {
      if (this.state.decision) this.state.decision = { ...this.state.decision, picked: true };
      if (this.decisionKind === 'bounty') this.applyBounty(id);
    }
    const detail = [this.decisionKind === 'bounty' && info?.n && info.n !== name ? info.n : '', info?.d ?? '']
      .filter(Boolean)
      .join(' · ');
    this.emit(out, frame.t, 'decision', mine ? `你选了 ${name}` : `座位 ${seat} 选 ${name}`, detail);
  }

  /** c2s 331 = 我在悬赏面板里点了第 idx 项（0 起）；332 随后会再回一遍同一个选择 */
  private onBountyPick(idx: number): void {
    this.myBounty = idx >= 0 ? idx : null;
    if (this.state.decision) this.state.decision = { ...this.state.decision, picked: true };
    const id = this.decisionPool[idx];
    if (id && this.mySeat != null) this.recordDecisionPick(this.mySeat, idx, id, this.decisionKind);
    if (this.decisionKind !== 'bounty') return;
    if (id) this.applyBounty(id);
  }

  /** 持久化全队选过的悬赏（含生效回合）与机变 Buff，供模拟对局使用。 */
  private recordDecisionPick(
    seat: number,
    idx: number,
    id: string,
    kind: 'bounty' | 'equip' | 'buff' | 'unknown',
  ): void {
    const round = this.state.round || 1;
    const key = `${round}:${seat}:${idx}:${id}`;
    if (this.seenDecisionPicks.has(key)) return;
    this.seenDecisionPicks.add(key);
    if (kind === 'bounty') {
      const desc = this.data.effectInfo.get(id)?.d ?? '';
      const span = /每场作战|之后的每场/.test(desc) ? 20 : /两场|两回/.test(desc) ? 2 : 1;
      const list = this.seatBounties.get(seat) ?? [];
      list.push({ id, startRound: round, untilRound: round + span - 1 });
      this.seatBounties.set(seat, list);
    } else if (kind === 'buff') {
      this.pickedBuffChoices.push({ id, seat });
    }
  }

  /**
   * 自己选的悬赏：名字、额外只数、生效回合都从静态效果表推。
   * 说明里是「为自身下场作战添加1只X」→ 只管这一回合；「接下来两场」→ 这一回合 + 下一回合；
   * 「之后的每场作战」→ 一直有效。出怪面板据此多画一条「悬赏」。
   */
  private applyBounty(id: string): void {
    const info = this.data.effectInfo.get(id);
    if (!info) return;
    const desc = info.d ?? '';
    const rawCount = Number(desc.match(/添加\s*(\d+)\s*[只个]/)?.[1] ?? 1);
    const span = /每场作战|之后的每场/.test(desc) ? 20 : /两场|两回/.test(desc) ? 2 : 1;
    const base = this.state.round || 1;
    this.bountyRounds = Array.from({ length: span }, (_, i) => base + i);
    this.state.bounty = {
      id,
      name: info.en ?? info.n ?? id,
      enemyId: info.e ?? '',
      count: Number.isFinite(rawCount) && rawCount > 0 ? rawCount : 1,
      until: this.bountyRounds[this.bountyRounds.length - 1] ?? base,
    };
  }

  private onTeamSync(frame: Frame, out: Step[]): void {
    const structBefore = structSig(this.state);
    const signal = parseGamePhase(frame.data);
    const players = parseTeamBondTables(frame.data, this.bondIdentifiers)
      .sort((a, b) => (a.shelf ?? 0) - (b.shelf ?? 0));
    const cmdBySeat = new Map<number, CommandView>();
    const cmdBlockBySeat = new Map<number, CommandBlock>();
    const syncRound = signal?.round ?? (frame.data[2] >= 1 && frame.data[2] <= 30 ? frame.data[2] : this.state.round);
    if (syncRound >= 1) {
      const effs = extractEnemyEffectTokens(frame.data);
      if (effs.length) this.roundEnemyEffects.set(syncRound, effs);
    }
    for (let i = 0; i < players.length; i++) {
      const p = players[i];
      this.teammateBonds.set(p.seat, {
        at: frame.t,
        rows: new Map(p.table.rows.map((row) => [row.identifier, row])),
      });
      if (syncRound >= 1) {
        const extras = parsePlayerExtraEnemies(frame.data, p.table.end);
        if (extras !== null) this.seatExtraEnemies.set(p.seat, { round: syncRound, items: extras });
      }
      const nextShelf = i + 1 < players.length ? (players[i + 1].shelf ?? frame.data.length) : frame.data.length;
      const limit = Math.min(nextShelf, p.table.end + 1200);
      const block = parseCommandBlock(frame.data, p.table.end, limit, 'first');
      cmdBlockBySeat.set(p.seat, block);
      this.noteCommandBlock(p.seat, block);
      if (block.current) cmdBySeat.set(p.seat, this.commandView(block.current));
    }
    let segs: TeamSeg[] = players.flatMap((player) => {
      if (player.shelf == null) return [];
      const contents = parsePlayerContents(frame.data, player.shelf, this.data.charIds, this.data.itemIds);
      const head = readSegHead(frame.data, player.shelf, true);
      return contents && head ? [{ ...contents.roster, offset: contents.roster.start, units: contents.units, end: contents.end, head }] : [];
    }).sort((a, b) => a.offset - b.offset);
    if (!segs.length) segs = parseTeamSync(frame.data, this.data.charIds, this.data.itemIds);
    // 记录本包里全部已知座位的阵容快照（1–4 号位），不触碰本机状态。
    for (const seg of segs) {
      if (!seg.head?.seat) continue;
      this.teammateUnits.set(seg.head.seat, seg.units);
      this.recordPlayerBoard(
        seg.head.seat,
        seg.chars,
        seg.items,
        seg.units,
        {
          hp: seg.head.hp,
          term: seg.head.level,
          gold: seg.head.gold,
          command: cmdBySeat.get(seg.head.seat),
          source: '302',
        },
        frame.t,
      );
    }
    // 首个非零阶段座位可纠正快照推测。淘汰后的包头可能改指队友，仍按原席位读取本人数据。
    // 必须在提取拥有表/盟约之前认出自己，首轮可能完全没有 306 快照。
    if (signal && frame.data[0] >= 1 && !this.seatConfirmedByPhase) {
      this.seatConfirmedByPhase = true;
      this.mySeat = frame.data[0];
      this.state.mySeat = this.mySeat;
      this.syncMyDiyFallback();
    }
    // 在生成本包的任何事件之前更新盟约，确保决策/回合事件快照也带着本次同步值。
    if (this.mySeat == null) {
      const byLayout = this.matchSeatByLayout(segs);
      if (byLayout != null) {
        this.mySeat = byLayout;
        this.state.mySeat = byLayout;
        this.syncMyDiyFallback();
      }
    }
    const seatKnown = this.mySeat != null;
    const bonds = seatKnown ? players
      .find((player) => player.seat === this.seatUsed)?.table ?? null : null;
    let mine = seatKnown ? segs.find((s) => s.head?.seat === this.seatUsed) ?? null : null;
    const mineExact = Boolean(mine);
    if (!mine && seatKnown) mine = this.matchOwnSegment(segs);
    const head = mine?.head ?? (seatKnown ? findLocalHead(frame.data, this.seatUsed, frame.data[2]) : null);
    // 全局阶段不依赖本机拥有表；最终 SETTLE 包可以完全不带玩家段。
    if (!signal && !mine && !head && !bonds) return;
    const round = signal?.round ?? head?.round ?? frame.data[2];
    if (!round || round > 30) return;
    const prevPhaseBeforeSync = this.state.phase;
    const isNewRound = round !== this.state.round;
    if (isNewRound) this.beginRound(round, frame.t, head?.hp ?? this.state.hp, out);
    const nextPhaseForAttr = signal?.phase ?? this.state.phase;
    if (seatKnown) {
      const ownCmdId = cmdBySeat.get(this.seatUsed)?.id ?? this.state.command?.id ?? null;
      this.attributor.onMetaUpdate(head?.level ?? this.state.term, head?.gold ?? this.state.gold, ownCmdId);
      const nextRosterSnap = mine
        ? this.buildAttrRoster(segToRoster(mine), mine.units.length ? mine.units : this.layout)
        : this.lastServerRoster;
      // 同回合休整转开战时，临战换位（c2s:327）可能没赶上，服务器仍按旧站位结算休整结束，这里以本包站位为准（不将已被消耗的单位降为备战席）。
      const enteringBattle = !isNewRound && prevPhaseBeforeSync === 'prep' && nextPhaseForAttr === 'battle';
      const prevRosterSnap = enteringBattle && this.lastServerRoster && mine?.units.length
        ? this.reapplyLayoutToAttrRoster(this.lastServerRoster, mine.units, true)
        : this.lastServerRoster;
      if (bonds) {
        this.attributor.onBondSync({
          source: '302',
          table: bonds,
          round,
          isNewRound,
          prevPhase: prevPhaseBeforeSync,
          nextPhase: nextPhaseForAttr,
          phaseCode: signal?.code,
          prevRoster: prevRosterSnap,
          nextRoster: nextRosterSnap,
        });
        this.state.covenantAttribution = this.attributor.snapshot();
      } else if (isNewRound) {
        this.attributor.onRoundStart(round);
        this.state.covenantAttribution = this.attributor.snapshot();
      }
      if (nextRosterSnap) this.lastServerRoster = nextRosterSnap;
    }
    this.damageTracker.rememberTeam(frame.data,players);
    const bossDetail=parseBossDetail(frame.data);
    if(bossDetail) {
      const def=this.data.bosses.get(bossDetail.id);
      const previous = this.state.boss?.round === round && this.state.boss.id === bossDetail.id ? this.state.boss : null;
      this.state.boss={...bossDetail,round,id:bossDetail.id,name:def?.name??bossDetail.id,enemyId:def?.enemyId??'',
        maxHp:bossDetail.hp===null?previous?.maxHp??null:Math.max(previous?.maxHp??0,bossDetail.hp)};
      this.damageTracker.ensure(round,frame.t,signal?.phase==='battle');
      this.damageTracker.setBossMaxHp(round, this.state.boss.maxHp);
    }
    if(signal?.phase==='battle' && [14,15].includes(round)) {
      if(this.combatRound!==round)this.combatSeen.clear();
      this.combatRound=round;
      this.damageTracker.ensure(round,frame.t,true);
    }
    this.damageTracker.settle(frame.data);
    if (signal) this.explicitPhase = true;
    this.applyBondTable(bonds, frame.t);
    // 先应用最终生命，再切换阶段，避免在开战前的回血计入战斗掉血。
    if (head) this.state.hp = head.hp;
    if (signal?.phase === 'assist' && !this.state.assistance) {
      const assistance = this.assistTracker.startFromPacket(frame.data, this.bondIdentifiers, frame.t);
      if (assistance) {
        this.state.assistance = assistance;
        // 第一条协防包缺失统计、后续才补齐时也留一条可查看的记录。
        if (this.state.phase === 'assist') this.emit(out, frame.t, 'phase',
          `第 ${round} 回合 · 协防统计 · 共 ${assistance.total} 只`, this.assistanceDetail());
      }
    }
    if (signal) this.setPhase(signal.phase, frame.t, out);
    // 只认「段头座位 = 本机」的那一段。段头解不出来时**不能**退回「任意有段头的段」——
    // 那会把队友的拥有表当成自己的（R2 12:47:58 只有 seat 1 那段能解出段头，
    // 于是 120:折桠 / 122:烈夏 被画到我们场上）。改按「与当前拥有表重合最多」认自己的段。
    // 302 开头会列出本回合「决策」的候选（单人 3 个 / 多人 6 个同族 id，顺序即选项序号）。
    // 优先按 code=2 二进制头精确解析（不依赖 segs）；仅解析失败时才用头部 token 扫描兜底。
    const frameCode = frame.data.length >= 2 ? frame.data[1] : 0;
    const poolLimit = segs.length ? segs[0].offset : 0;
    const parsedPool = frameCode === 2 ? parseDecisionPool(frame.data) : null;
    const found =
      (parsedPool ? this.classifyDecisionPool(parsedPool.options, parsedPool.eventId) : null) ??
      (segs.length
        ? this.findDecisionPool(parseHeaderTokens(frame.data, poolLimit), frameCode === 2 ? 3 : 6)
        : null);
    const pool = found?.ids ?? [];
    if (found) {
      this.decisionPool = pool;
      this.decisionKind = found.kind;
      const sig = pool.join('|');
      const decOptions = pool.map((id) => {
        const info = this.data.effectInfo.get(id);
        const desc = info?.d ?? '';
        const span =
          found.kind === 'bounty'
            ? (/每场作战|之后的每场/.test(desc) ? 20 : /两场|两回/.test(desc) ? 2 : 1)
            : undefined;
        return {
          id,
          name: this.decisionName(id),
          ...(found.kind === 'bounty' && info?.e ? { enemyId: info.e } : {}),
          ...(span !== undefined ? { span } : {}),
        };
      });
      if (frameCode === 2 || !this.state.wave || this.state.wave.round !== round) {
        this.state.decision = {
          round,
          kind: found.kind,
          picked: this.myBounty != null,
          options: decOptions,
        };
      }
      if (sig !== this.decisionPoolSig) {
        this.decisionPoolSig = sig;
        this.myBounty = null;
        if (this.state.decision) this.state.decision.picked = false;
        const label = { bounty: '悬赏决策', equip: '装备决策', buff: '机变决策', unknown: '决策' }[this.decisionKind];
        const names = pool.map((id) => this.decisionName(id));
        this.emit(out, frame.t, 'decision', `${label} · ${pool.length} 选 1`, names.join(' / '));
      }
    } else if (frameCode === 2 && (!this.state.decision || this.state.decision.round !== round)) {
      this.state.decision = { round, kind: this.decisionKind || 'unknown', picked: false, options: [] };
    }
    if (frameCode === 2 || frameCode === 3 || (signal && signal.phase !== 'prep')) {
      this.state.prepReady = false;
      this.lastReadyReqAt = 0;
      this.lastReadyReqVal = null;
    }
    if (frameCode === 3 || (signal && signal.phase !== 'prep')) {
      this.state.decision = null;
    }

    // 座位还没识别出来（接收座位为 0 且没有其它身份依据）时，302 里哪一段都不是「我」——
    // 早先这里会退回构造参数的座位号，结果把队友的棋盘画上去（中途开始采集时尤其明显）。
    // 靠「拥有表重合最多」兜底认出来的段不可靠（实测会认错人），只用来画棋盘，
    // 不当成「我的指令」的依据
    // 敌人预览只跟回合走，座位没认出来也能出
    const wave: Array<WaveEntry & { group?: number }> = bossDetail?.enemies.length
      ? bossDetail.enemies.map((e, index) => ({
          id: e.id,
          count: e.count,
          round,
          index: e.actionIndex ?? index,
          group: e.group,
        }))
      : parseWave(frame.data, segs.length ? segs[0].offset : 0, round);
    if (wave.length) {
      this.state.decision = null;
      this.applyWave(wave, out, frame.t, round, bossDetail?.enemies.length ? 'team' : undefined);
    }

    if (!seatKnown) {
      this.syncPlayers();
      // 座位还没认出来：回合数照记（时间轴要用），但资金/货架/棋盘一律不碰
      if (isNewRound) this.emitRoundStart(out, frame.t, '等待首次同步');
      return;
    }
    if (mine) this.applyRoster(segToRoster(mine), out, frame.t);
    // 每个玩家的段落尾部都带着他自己的指令：这里拿「我这段」的那条，
    // 好处是开局第一条 302 就能显示指令（306 可能很久以后才来）
    if (mine && mineExact) {
      // 指令尾巴紧跟在**我自己这段的布局之后**（段与段之间没有长度前缀，段尾还可能有
      // 几十~几百字节的其它字段）。用 parseCommandBlock(..., 'first') 跳过候选与干员标记，
      // 取本段内的当前指令与二/三选一候选，同时防止中间漏段时串读到下一名玩家的指令。
      let ownBlock = cmdBlockBySeat.get(this.seatUsed);
      if (!ownBlock) {
        let nextBoundary = frame.data.length;
        for (const s of segs) {
          if (s.offset > mine.end && s.offset < nextBoundary) nextBoundary = s.offset;
        }
        for (const pl of players) {
          if (pl.shelf != null && pl.shelf - 16 > mine.end && pl.shelf - 16 < nextBoundary) {
            nextBoundary = pl.shelf - 16;
          }
        }
        const limit = Math.min(nextBoundary, mine.end + 1200);
        ownBlock = parseCommandBlock(frame.data, mine.end, limit, 'first');
      }
      this.noteCommandBlock(this.seatUsed, ownBlock);
      this.applyCommands(ownBlock, out, frame.t, !isNewRound && prevPhaseBeforeSync === 'prep' &&
        (nextPhaseForAttr === 'prep' || nextPhaseForAttr === 'battle'));
    }
    if (mine && (mineExact || mine.units.length)) {
      this.layoutKnown = true;
      this.applyLayout(mine.units);
    }
    if (head) {
      const h = head;
      this.state.gold = h.gold;
      this.state.term = h.level;
      this.state.price = h.price;
      this.state.hp = h.hp;
      this.state.maxHp = this.resolveStrategyMeta(this.state.command?.id, this.initialBandIdOf(this.mySeat)).maxHp ?? 30;
      this.state.syncedAt = frame.t;
      const offers = parseShop(frame.data, h.shelf);
      if (offers) this.applyShop(offers, out, frame.t, '302');
    }
    this.syncPlayers();
    if (isNewRound) {
      this.emitRoundStart(out, frame.t,
        `资金 ${this.state.gold ?? '—'} · ${this.state.term ?? '—'} 级 · 生命 ${this.state.hp ?? '—'}`);
    } else if (!out.length && structSig(this.state) !== structBefore && frame.t - this.lastStepAt > 2000) {
      this.emit(out, frame.t, 'sync', '状态同步', '全队同步修正了画面');
    }
  }

  private onSnapshot(frame: Frame, out: Step[]): void {
    const p = frame.data;
    if (p.length < 14) return;
    const seat = p[0];
    // 第一条快照就是自己的（开局时不可能在看别人）；若恰好刚请求过「看别人」，则不算
    if (this.mySeat == null && (this.viewSeat == null || this.viewSeat === seat)) {
      this.mySeat = seat;
      this.state.mySeat = seat;
      this.syncMyDiyFallback();
    }
    if (seat !== this.seatUsed) {
      // 看队友时服务器下发的 306 是**队友的**状态：记下队友的实时棋盘、盟约与策略并只提示正在看谁，绝不覆盖自己的棋盘/货架
      // 连切时迟到的快照仍更新队友数据，但不能抢回视角。
      if (this.viewSeat == null || this.viewSeat === seat) this.state.viewingSeat = seat;
      const bondTable = parsePlayerBondTable(p, 12, this.bondIdentifiers);
      if (bondTable) {
        this.teammateBonds.set(seat, {
          at: frame.t,
          rows: new Map(bondTable.rows.map((row) => [row.identifier, row])),
        });
        if (this.state.round >= 1) {
          const extras = parsePlayerExtraEnemies(p, bondTable.end);
          if (extras !== null) this.seatExtraEnemies.set(seat, { round: this.state.round, items: extras });
        }
      }
      const cmdBlock = parseCommandBlock(p, 0, p.length, 'last');
      this.noteCommandBlock(seat, cmdBlock);
      const command = cmdBlock.current ? this.commandView(cmdBlock.current) : undefined;
      const contents = parsePlayerContents(p, 12, this.data.charIds, this.data.itemIds);
      if (contents) {
        this.teammateUnits.set(seat, contents.units);
        this.recordPlayerBoard(
          seat,
          contents.roster.chars,
          contents.roster.items,
          contents.units,
          {
            hp: p[2] <= 50 ? p[2] : undefined,
            term: p[4] || undefined,
            gold: p[5],
            command,
            source: '306',
          },
          frame.t,
        );
        this.syncPlayers();
      } else if (bondTable || command) {
        const prev = this.teammates.get(seat);
        if (prev && command) prev.command = command;
        this.syncPlayers();
      }
      return;
    }
    this.state.viewingSeat = null;
    const before = viewSig(this.state);
    const structBefore = structSig(this.state);
    const round = p[3];
    if (!round || round > 30) return;
    const prevPhaseBefore306 = this.state.phase;
    const isNewRound = round !== this.state.round;
    if (isNewRound) {
      // 同 302：协防结束的信号（正常情况下 302 已经结算过，这里是中途开始采集的兜底）
      const hpNow = p[2] <= 50 ? p[2] : this.state.hp;
      this.beginRound(round, frame.t, hpNow, out);
    }
    const bond306 = parsePlayerBondTable(p, 12, this.bondIdentifiers);
    const cmdBlock306 = parseCommandBlock(p, 0, p.length, 'last');
    this.noteCommandBlock(this.seatUsed, cmdBlock306);
    const contents = parsePlayerContents(p, 12, this.data.charIds, this.data.itemIds);
    const roster = contents?.roster ?? parseRoster(p, this.data.charIds, this.data.itemIds);
    const nextRoster306 = roster ? this.buildAttrRoster(roster, contents ? contents.units : this.layout) : this.lastServerRoster;
    const cmdId306 = cmdBlock306.current?.id ?? this.state.command?.id ?? null;
    this.attributor.onMetaUpdate(p[4], p[5], cmdId306);
    if (bond306) {
      if (round >= 1) {
        const extras = parsePlayerExtraEnemies(p, bond306.end);
        if (extras !== null) this.seatExtraEnemies.set(this.seatUsed, { round, items: extras });
      }
      this.attributor.onBondSync({
        source: '306',
        table: bond306,
        round,
        isNewRound,
        prevPhase: prevPhaseBefore306,
        nextPhase: this.state.phase,
        prevRoster: this.lastServerRoster,
        nextRoster: nextRoster306,
      });
      this.state.covenantAttribution = this.attributor.snapshot();
    } else if (isNewRound) {
      this.attributor.onRoundStart(round);
      this.state.covenantAttribution = this.attributor.snapshot();
    }
    if (nextRoster306) this.lastServerRoster = nextRoster306;
    this.applyBondTable(bond306, frame.t);
    this.applyCommands(cmdBlock306, out, frame.t, !isNewRound && prevPhaseBefore306 === 'prep');
    if (p[2] <= 50) this.state.hp = p[2];
    this.state.gold = p[5];
    this.state.term = p[4];
    this.state.price = p[6];
    this.state.syncedAt = frame.t;
    if (roster) this.applyRoster(roster, out, frame.t);
    if (contents) { this.layoutKnown = true; this.applyLayout(contents.units); }
    const offers = parseShop(p, 12);
    if (offers) this.applyShop(offers, out, frame.t, '306');
    this.syncPlayers();
    if (!isNewRound && !out.length && structSig(this.state) !== structBefore && frame.t - this.lastStepAt > 2000) {
      this.emit(out, frame.t, 'sync', '状态同步', '服务器快照修正了画面');
    }
    if (isNewRound) {
      this.hpAtStart = this.state.hp;
      this.emit(out, frame.t, 'start', `第 ${round} 回合 · 休整期`,
        `资金 ${this.state.gold ?? '—'} · ${this.state.term ?? '—'} 级 · 生命 ${this.state.hp ?? '—'}`);
    }
  }

  private onReceipt(frame: Frame, out: Step[]): void {
    const p = frame.data;
    if (p.length < 20) return;
    if (this.mySeat == null && p[7] >= 1 && p[7] <= 4 && p[8] === 0 && p[9] <= 50) {
      this.mySeat = p[7];
      this.state.mySeat = p[7];
      this.syncMyDiyFallback();
    }
    if (this.state.round === 0 && p[7] >= 1 && p[7] <= 4 && p[8] === 0 && p[9] <= 50 && p[10] >= 1 && p[10] <= 30) {
      this.beginRound(p[10], frame.t, p[9], out);
    }
    const before = viewSig(this.state);
    const structBefore = structSig(this.state);
    const contents = parsePlayerContents(p, 19, this.data.charIds, this.data.itemIds);
    const roster = contents?.roster ?? parseRoster(p, this.data.charIds, this.data.itemIds);
    const cmdBlock354 = parseCommandBlock(p, 0, p.length, 'last');
    this.noteCommandBlock(this.mySeat !== null && p[7] === this.seatUsed ? this.seatUsed : null, cmdBlock354);
    const bond354 = this.mySeat !== null && p[7] === this.seatUsed
      ? parsePlayerBondTable(p, 19, this.bondIdentifiers)
      : null;
    if (this.mySeat !== null && p[7] === this.seatUsed) {
      const nextRoster354 = roster ? this.buildAttrRoster(roster, contents ? contents.units : this.layout) : this.lastServerRoster;
      const cmdId354 = cmdBlock354.current?.id ?? this.state.command?.id ?? null;
      this.attributor.onMetaUpdate(p[11], p[12], cmdId354);
      if (bond354) {
        if (this.state.round >= 1) {
          const extras = parsePlayerExtraEnemies(p, bond354.end);
          if (extras !== null) {
            this.seatExtraEnemies.set(this.seatUsed, { round: this.state.round, items: extras });
            this.state.extraEnemies = this.buildExtraEnemiesView(this.seatUsed, this.state.round);
          }
        }
        this.attributor.onBondSync({
          source: '354',
          table: bond354,
          round: this.state.round,
          prevPhase: this.state.phase,
          nextPhase: this.state.phase,
          prevRoster: this.lastServerRoster,
          nextRoster: nextRoster354,
        });
        this.state.covenantAttribution = this.attributor.snapshot();
      }
      if (nextRoster354) this.lastServerRoster = nextRoster354;
    }
    this.applyBondTable(bond354, frame.t);
    const seq = u32(p, 0);
    this.state.gold = p[12];
    this.state.term = p[11];
    this.state.price = p[13];
    this.state.syncedAt = frame.t;
    this.applyCommands(cmdBlock354, out, frame.t,
      p[7] === this.seatUsed && p[10] === this.state.round && this.state.phase === 'prep');
    if (roster) this.applyRoster(roster, out, frame.t);
    if (contents) { this.layoutKnown = true; this.applyLayout(contents.units); }
    const offers = parseShop(p, 19);
    if (offers) this.applyShop(offers, out, frame.t, '354');
    this.syncPlayers();
    if (!out.length && structSig(this.state) !== structBefore && frame.t - this.lastStepAt > 2000) {
      this.emit(out, frame.t, 'sync', '状态同步', '回执修正了画面');
    }
    const pend = this.pendingBuy.get(seq);
    if (pend) this.pendingBuy.delete(seq);
  }

  /** 379 含四名玩家的上阵干员（含装备）与全量盟约表；更新全部 4 个座位的看板阵容/盟约，并仅在确认本机座位时更新本机盟约。 */
  private onBattleSnapshot(frame: Frame, out: Step[]): void {
    const snaps = parseBattlePlayerSnapshots(frame.data, this.bondIdentifiers);
    if (!snaps.length) return;
    let changed = false;
    for (const snap of snaps) {
      this.teammateBonds.set(snap.seat, {
        at: frame.t,
        rows: new Map(snap.table.rows.map((row) => [row.identifier, row])),
      });
      if (this.mySeat !== null && snap.seat === this.mySeat) {
        const before = covenantSig(this.state);
        this.attributor.onBondSync({
          source: '379',
          table: snap.table,
          round: this.state.round,
          prevPhase: this.state.phase,
          nextPhase: this.state.phase,
          prevRoster: this.lastServerRoster,
          nextRoster: this.lastServerRoster,
        });
        this.state.covenantAttribution = this.attributor.snapshot();
        this.applyBondTable(snap.table, frame.t);
        if (covenantSig(this.state) !== before) {
          this.emit(out, frame.t, 'sync', '盟约同步', '盟约层数与激活状态已更新');
        }
      } else {
        this.recordPlayerLineup(snap.seat, snap.chars, snap.items, frame.t);
        changed = true;
      }
    }
    if (changed || this.state.players.length) this.syncPlayers();
  }

  /** 328：布局回执（含最新站位与盟约增量）；本机与观战队友均可即时刷新激活态，避免拖棋后盟约滞后到下次商店/开战包。 */
  private onLayoutReceipt(frame: Frame): void {
    const receipt = parseLayoutReceipt(frame.data, this.bondIdentifiers);
    if (!receipt) return;
    const { seat, units, rows } = receipt;
    if (this.mySeat !== null && seat === this.mySeat) {
      let changed = false;
      if (!this.layoutKnown && units.length) {
        this.layoutKnown = true;
        this.applyLayout(units);
        changed = true;
      }
      if (rows.length && this.bondSnapshot) {
        const nextRows = new Map(this.bondSnapshot.rows);
        for (const row of rows) nextRows.set(row.identifier, row);
        this.bondSnapshot = { at: frame.t, rows: nextRows };
        this.refreshCovenants();
        changed = true;
      }
      if (changed && this.state.players.length) this.syncPlayers();
      return;
    }
    if (this.mySeat === null || seat !== this.mySeat) {
      let changed = false;
      if (rows.length) {
        const prev = this.teammateBonds.get(seat);
        if (prev) {
          const nextRows = new Map(prev.rows);
          for (const row of rows) nextRows.set(row.identifier, row);
          this.teammateBonds.set(seat, { at: frame.t, rows: nextRows });
          changed = true;
        }
      }
      const mateRoster = this.teammateRosters.get(seat);
      if (mateRoster && units.length) {
        const matePrev = this.teammates.get(seat);
        this.recordPlayerBoard(
          seat,
          mateRoster.chars,
          mateRoster.items,
          units,
          {
            hp: matePrev?.hp,
            term: matePrev?.term,
            gold: matePrev?.gold,
            command: matePrev?.command,
            source: matePrev?.rosterSource ?? '306',
          },
          frame.t,
        );
        changed = true;
      }
      if (changed && this.state.players.length) this.syncPlayers();
    }
  }

  private applyBondTable(table: BondTable | null, at: number): void {
    if (!table) return;
    this.bondSnapshot = { at, rows: new Map(table.rows.map((row) => [row.identifier, row])) };
    this.refreshCovenants();
    if (this.state.players.length) this.syncPlayers();
  }

  private onHp(frame: Frame, out: Step[]): void {
    let teammateChanged = false;
    for (const rec of parsePlayerState(frame.data)) {
      // 开局加载阶段（R0/R1 且 state <= 1）服务器会短暂下发 hp=0，不视为阵亡或覆盖已有血量。
      if (rec.hp === 0 && rec.state <= 1 && this.state.round <= 1) continue;
      const prevMeta = this.playerLiveMeta.get(rec.seat);
      const metaChanged =
        !prevMeta ||
        prevMeta.state !== rec.state ||
        prevMeta.perfectWinStreak !== rec.perfectWinStreak ||
        prevMeta.winStreak !== rec.winStreak ||
        prevMeta.loseStreak !== rec.loseStreak ||
        prevMeta.level !== rec.level;
      if (metaChanged) {
        this.playerLiveMeta.set(rec.seat, {
          state: rec.state,
          perfectWinStreak: rec.perfectWinStreak,
          winStreak: rec.winStreak,
          loseStreak: rec.loseStreak,
          level: rec.level,
        });
        if (this.state.players.length) teammateChanged = true;
      }
      const mate = this.teammates.get(rec.seat);
      if (mate) {
        if (mate.hp !== rec.hp) {
          mate.hp = rec.hp;
          teammateChanged = true;
        }
        if (rec.level >= 1 && rec.level <= 6 && mate.term !== rec.level) {
          mate.term = rec.level;
          teammateChanged = true;
        }
      }
      if (this.mySeat == null || rec.seat !== this.mySeat) continue;
      if (this.state.hp !== rec.hp && this.state.players.length) teammateChanged = true;
      this.state.hp = rec.hp; // 0 也是有效生命值。
      if (this.state.phase === 'prep' && (rec.state === 2 || rec.state === 3)) {
        const serverReady = rec.state === 3;
        const staleInFlight =
          this.lastReadyReqVal !== null &&
          this.lastReadyReqVal !== serverReady &&
          frame.t - this.lastReadyReqAt < 500;
        if (!staleInFlight) {
          this.state.prepReady = serverReady;
          if (this.lastReadyReqVal === serverReady) this.lastReadyReqVal = null;
        }
      }
      if (rec.state === 5 && this.state.phase === 'battle')
        this.setPhase('waiting', frame.t, out, '本场作战已完成，等待队友完成作战');
    }
    if (teammateChanged) this.syncPlayers();
  }

  /**
   * 311 = **我自己这一场**的结算。联合模式下后面还有**协防阶段**：队友/协防的漏怪要到
   * 协防结束（下一回合那条 302 之前）才扣生命。所以这里只挂起，等生命落定再出「作战结果」——
   * 否则掉血会晚一回合记账（这局 R4 掉 8 点被算到了 R5 头上）。
   */
  private onResult(frame: Frame, out: Step[]): void {
    const round = frame.data[0];
    if (frame.data.length < 8 || round !== this.state.round || this.state.phase !== 'battle') return;
    this.setPhase('waiting', frame.t, out, '本场作战已完成，等待队友完成作战');
  }

  private captureOwnResult(at: number): void {
    if (this.pendingResult) return;
    this.pendingResult = {
      round: this.state.round,
      kills: this.kills,
      leaks: this.leaks,
      hpBefore: this.hpAtStart ?? this.state.hp,
      at,
    };
    this.state.battle = { kills: this.kills, leaks: this.leaks, loss: 0 };
  }

  private setPhase(phase: GamePhase, at: number, out: Step[], detail = ''): void {
    if (phase === this.state.phase) return;
    if (this.state.phase === 'battle' && (this.state.covenantAttribution?.liveBattleUnits || this.state.round >= 14)) {
      this.attributor.finishLiveUnits();
      this.state.covenantAttribution = this.attributor.snapshot();
    }
    if (phase === 'result' || phase === 'prep') this.emitDamage(out,at,true);
    if (this.state.phase === 'battle' && (phase === 'waiting' || phase === 'assist')) this.captureOwnResult(at);
    if (phase === 'prep' || phase === 'result') {
      const fin = this.assistTracker.finalize(at);
      if (fin?.newlySettled) this.emitAssistSettlement(out, at, fin.view);
      this.settleResult(out, at, this.state.hp);
    }
    const previous = this.state.phase;
    this.state.phase = phase;
    this.state.prepReady = false;
    this.lastReadyReqAt = 0;
    this.lastReadyReqVal = null;
    if (phase === 'battle' && previous !== 'waiting' && previous !== 'assist') {
      this.viewSeat = null;
      this.state.viewingSeat = null;
      this.hpAtStart = this.state.hp;
      this.state.battle = null;
    }
    if (phase !== 'prep') {
      this.state.decision = null;
    }
    if (phase === 'prep') {
      this.kills = 0;
      this.leaks = 0;
      this.state.battle = null;
      this.state.assistance = null;
    }
    // settleResult 已经生成最终结果，不再重复播报一条同样的结算。
    if (phase === 'result' && out.some(s => s.kind === 'result')) return;
    const assistance = phase === 'assist' ? this.state.assistance : null;
    this.emit(out, at, 'phase', `第 ${this.state.round} 回合 · ${phaseName(phase)}` +
      (assistance ? ` · 共 ${assistance.total} 只` : ''),
      detail || (phase === 'assist' ? this.assistanceDetail() : '服务器阶段同步'));
  }

  private assistanceDetail(): string {
    const assistance = this.state.assistance;
    if (!assistance) return '进入协防阶段；出怪数待同步；最终掉血在协防结束后结算';
    const players = assistance.players.map(p => `座位 ${p.seat}${p.seat === this.mySeat ? '（我）' : ''}：${p.leaks}`).join(' · ');
    const defs = assistance.defenders.length
      ? `；兜底：${assistance.defenders.map(d => `${assistRoleLabel(d.role)}座位 ${d.seat}${d.seat === this.mySeat ? '（我）' : ''}`).join(' → ')}`
      : '';
    return `协防初始出怪 ${assistance.total} 只 = 全队漏怪总数；${players}${defs}；最终掉血在协防结束后结算`;
  }

  private onAssistKill(frame: Frame): void {
    this.assistTracker.onKill(frame.data, frame.t);
  }

  private onAssistLeak(frame: Frame): void {
    this.assistTracker.onLeak(frame.data, frame.t);
  }

  private onAssistSettlement(frame: Frame, out: Step[]): void {
    const res = this.assistTracker.onSettlement(frame.data, frame.t);
    if (!res?.newlySettled) return;
    if (this.state.phase === 'assist' && (!this.state.assistance || this.state.assistance.round === res.view.round)) {
      this.state.assistance = res.view;
    }
    this.emitAssistSettlement(out, frame.t, res.view);
  }

  private emitAssistSettlement(out: Step[], at: number, a: AssistanceView): void {
    const defText = a.defenders
      .map((d) => `${assistRoleLabel(d.role)}座位 ${d.seat}${d.seat === this.mySeat ? '（我）' : ''}兜住 ${d.caught} 只`)
      .join(' · ');
    const parts = [
      defText,
      a.leaked > 0 ? `仍漏 ${a.leaked} 只` : '',
      a.timeout > 0 ? `超时未清 ${a.timeout} 只` : '',
    ].filter(Boolean);
    const tail = a.status === 'timeout' ? '（超时）' : '';
    this.emit(
      out,
      at,
      'assist',
      `第 ${a.round} 回合 · 协防结算${tail} · 兜住 ${a.caught}/${a.total} 只`,
      parts.join(' · ') || '全队零漏怪',
    );
  }

  private beginRound(round: number, at: number, hp: number | null, out: Step[]): void {
    this.emitDamage(out,at,true);
    // 协防若因倒计时结束被服务端强截（未发 313），在跨回合前落账（此时 state.round 仍为上一回合）。
    const fin = this.assistTracker.finalize(at);
    if (fin?.newlySettled) this.emitAssistSettlement(out, at, fin.view);
    // 结果快照仍属于上一回合，并保留上一回合的阵容和盟约。
    this.settleResult(out, at, hp);
    this.round = round;
    this.state.round = round;
    this.viewSeat = null;
    this.state.viewingSeat = null;
    this.attributor.finishLiveUnits();
    this.kills = 0;
    this.leaks = 0;
    this.hpAtStart = null;
    this.explicitPhase = false;
    this.decisionPool = [];
    this.decisionKind = 'unknown';
    this.decisionPoolSig = '';
    this.myBounty = null;
    this.sticky.clear();
    this.state.battle = null;
    this.state.phase = 'prep';
    this.state.prepReady = false;
    this.lastReadyReqAt = 0;
    this.lastReadyReqVal = null;
    this.state.decision = null;
    this.state.assistance = null;
    this.state.boss = null;
    this.state.extraEnemies = [];
    this.lastDamageLog=0;
    this.layoutSig = '';
    this.roundCmdUses = [];
    this.roundActionStats = { refreshes: 0, buys: 0, sells: 0, spent: 0, gainedChess: 0, arts: 0 };
    this.refreshEnemyPool();
  }

  private emitRoundStart(out: Step[], at: number, detail: string): void {
    this.emit(out, at, 'start', `第 ${this.state.round} 回合 · ${phaseName(this.state.phase)}`, detail);
  }

  /** 协防结束、生命落定后补出「作战结果」（掉血这时才算数） */
  private settleResult(out: Step[], at: number, hpFinal: number | null): void {
    const pr = this.pendingResult;
    if (!pr) return;
    this.pendingResult = null;
    const before = pr.hpBefore ?? hpFinal;
    const loss = before != null && hpFinal != null ? Math.max(0, before - hpFinal) : 0;
    this.state.phase = 'result';
    this.state.hp = hpFinal;
    this.state.battle = { kills: pr.kills, leaks: pr.leaks, loss };
    this.emit(out, at, 'result', `第 ${pr.round} 回合 · 作战结果`,
      `击杀 ${pr.kills} · 漏怪 ${pr.leaks} · 掉血 ${loss}（协防后）`);
  }

  // ---------- 我方请求（乐观更新） ----------

  /** c2s 307：1 字节准备开关（01 = 准备就绪、商店收起棋盘下移放大；00 = 取消准备、恢复常规棋盘）。 */
  private onReadyToggle(frame: Frame): void {
    if (frame.data.length !== 1) return;
    const val = frame.data[0];
    if (val !== 0 && val !== 1) return;
    if (this.state.phase !== 'prep') return;
    const ready = val === 1;
    this.state.prepReady = ready;
    this.lastReadyReqAt = frame.t;
    this.lastReadyReqVal = ready;
  }

  private onBuy(frame: Frame, out: Step[]): void {
    const p = frame.data;
    if (p.length < 6) return;
    const seq = u32(p, 0);
    const slot = p[4];
    const flag = p[5];
    this.pendingBuy.set(seq, { slot, flag, at: frame.t });

    // 三选一的点选：候选列表正摆着，且这一笔是 0 金
    if (this.candidates && flag === 1 && slot < this.candidates.offers.length) {
      const ordered = [...this.candidates.offers].sort((a, b) => b.index - a.index);
      const pickPos = ordered.findIndex((o) => o.index === slot);
      const pickedChess = ordered[pickPos]?.chess;
      this.attributor.onClientAction(317, frame.t, { buyChess: pickedChess });
      const name = this.resolveUnit(this.seatUsed, pickedChess ?? 0).name;
      this.state.picked = pickPos >= 0 ? pickPos : null;
      this.emit(out, frame.t, 'pick', `三选一 → ${name}`,
        `候选 ` + this.state.options?.join(' / '), undefined, this.state.shop.find(c => c.i === slot));
      this.candidates = null;
      this.awaitingRestore = true;
      // 候选先留着（选中那张高亮），真实商店随下一份快照回来再复原
      return;
    }

    // 普通购买：先按本地货架扣钱、挖掉那一格
    const cell = this.state.shop.find((c) => c.i === slot);
    this.attributor.onClientAction(317, frame.t, { buyChess: cell?.chess });
    const price = flag === 1 ? 0 : cell?.p ?? 0;
    this.roundActionStats.buys += 1;
    this.roundActionStats.spent += price;
    if (cell?.kind !== 'item') this.roundActionStats.gainedChess += 1;
    const name = cell?.n ?? `货架 ${slot}`;
    this.state.shop = this.state.shop.filter((c) => c.i !== slot);
    if (this.state.gold != null) this.state.gold = Math.max(0, this.state.gold - price);
    // 买完这一步就要能看到人（真实拥有表要等 354 回执）：先乐观摆上，1.5 秒内没有回执就作废。
    // 只改快照不够——步进显示的是引擎的实时状态。
    this.placeOptimistic(this.state, cell);
    this.optimisticUntil = frame.t + 1500;
    this.emit(out, frame.t, 'buy', `买 ${name}`, `-${price} 金`, undefined, cell ?? { n: name });
  }

  /** 在**展示快照**上把刚买到的东西摆到备战席 / 装备行空位（id 用负数，避免和真实实体号撞） */
  private placeOptimistic(view: ViewState, cell: ShopCell | undefined): void {
    const chess = cell?.chess;
    if (!chess) return;
    if (this.data.itemIds.has(chess)) {
      const free = firstFree(new Set(view.beq.map((b) => b.slot)));
      if (free == null) return;
      view.beq = [
        ...view.beq,
        { slot: free, id: -(free + 1), n: cell.n, gold: isGolden(this.data, chess), full: cell.n, ...this.iconOf(chess) },
      ].sort((a, b) => a.slot - b.slot);
      return;
    }
    const free = firstFree(new Set(view.bench.map((b) => b.slot)));
    if (free == null) return;
    view.bench = [
      ...view.bench,
      {
        slot: free,
        id: -(free + 1),
        n: cell.n,
        star: isGolden(this.data, chess) ? 'b' : '',
        eq: [],
        eqn: [],
        d: '',
        dn: -1,
        ...this.iconOf(chess),
      },
    ].sort((a, b) => a.slot - b.slot);
  }

  private onRefresh(frame: Frame, out: Step[]): void {
    this.attributor.onClientAction(315, frame.t);
    this.roundActionStats.refreshes += 1;
    this.roundActionStats.spent += 1;
    if (this.state.gold != null) this.state.gold = Math.max(0, this.state.gold - 1);
    this.emit(out, frame.t, 'refresh', '刷新商店', '-1 金');
  }

  private onUpgrade(frame: Frame, out: Step[]): void {
    const cost = this.state.price ?? INITIAL_PRICE[this.state.term ?? 1] ?? 0;
    if (this.state.gold != null) this.state.gold = Math.max(0, this.state.gold - cost);
    const next = (this.state.term ?? 1) + 1;
    this.state.term = next;
    this.state.price = INITIAL_PRICE[next] ?? null;
    this.emit(out, frame.t, 'upgrade', `升级终端 → ${next} 级`, `-${cost} 金`);
  }

  private onSell(frame: Frame, out: Step[]): void {
    const e = u32(frame.data, 0);
    const soldUnit = [...(this.lastServerRoster?.board ?? []), ...(this.lastServerRoster?.bench ?? [])].find((u) => u.id === e);
    this.attributor.onClientAction(325, frame.t, { targetEntityId: e, soldUnit });
    this.roundActionStats.sells += 1;
    const name = this.entityName(e);
    // 乐观：从拥有表与布局里拿掉，钱先按 1 金加（真实值随 306/354 修正）
    if (this.roster) {
      this.roster.chars = this.roster.chars.filter((c) => c.entityId !== e);
      this.roster.items = this.roster.items.filter((i) => i.entityId !== e);
      this.recompute();
    }
    this.layout = this.layout.filter((u) => !(u.e === e && u.f !== 3));
    if (this.state.gold != null) this.state.gold += 1;
    this.emit(out, frame.t, 'sell', `卖出 ${name}`, '+1 金', undefined, {
      n: name, av: soldUnit?.av, chess: soldUnit?.chess, kind: soldUnit ? 'char' : undefined,
    });
  }

  private onItemAction(frame: Frame, out: Step[]): void {
    const p = frame.data;
    if (p.length < 8) return;
    const unit = u32(p, 0);
    const item = u32(p, 4);
    const itemChess = this.lastServerRoster?.itemChesses.get(item) ?? this.roster?.items.find((i) => i.entityId === item)?.chess;
    this.attributor.onClientAction(323, frame.t, { targetEntityId: unit, itemEntityId: item, itemChess });
    const effect = itemChess != null ? this.data.effects.get(itemChess) : undefined;
    const name = this.entityName(item);
    const unitName = this.entityName(unit);
    const consume = !!effect?.consume;
    if (this.roster) {
      const holder = this.roster.chars.find((c) => c.equips.includes(item));
      if (consume) {
        this.roster.items = this.roster.items.filter((i) => i.entityId !== item);
        if (holder) holder.equips = holder.equips.filter((x) => x !== item);
      } else {
        const target = this.roster.chars.find((c) => c.entityId === unit);
        if (target && !target.equips.includes(item)) target.equips.push(item);
        if (holder && holder.entityId !== unit) holder.equips = holder.equips.filter((x) => x !== item);
      }
      this.recompute();
    }
    this.emit(out, frame.t, consume ? 'use' : 'equip',
      `${consume ? '使用' : '装上'} ${name}`, consume ? `效果：${effect?.desc ?? ''}` : `→ ${unitName}`);
  }

  private onLock(frame: Frame, out: Step[]): void {
    const on = frame.data[0] === 1;
    for (const c of this.state.shop) c.lock = on;
    this.emit(out, frame.t, on ? 'lock' : 'unlock', on ? '锁定商店' : '取消锁定', '');
  }

  private onLayout(frame: Frame, out: Step[]): void {
    const units = parseLayout(frame.data);
    if (!units) return;
    const sig = units
      .filter((u) => u.f !== 3)
      .map((u) => `${u.e}:${u.x}:${u.y}:${u.d}`)
      .sort()
      .join('|');
    const first = this.layoutSig === '';
    this.layoutSig = sig;
    const before = viewSig(this.state);
    this.applyLayout(units);
    if (this.lastServerRoster) {
      this.lastServerRoster = this.reapplyLayoutToAttrRoster(this.lastServerRoster, units);
    }
    if (first) return; // 每回合第一份布局只用来初始化，不算一次「操作」
    if (viewSig(this.state) === before) return; // 渲染出来一模一样（朝向残留值之类）
    this.emit(out, frame.t, 'layout', '调整布阵', summarizeLayout(this.layout));
  }

  // ---------- 状态合成 ----------

  private round = 0;

  private applyRoster(roster: Roster, out: Step[], at: number): void {
    const prev = this.roster;
    // 记录绑定（装备退回时的排队顺序）
    for (const c of roster.chars) {
      c.equips.forEach((e, idx) => this.lastOwner.set(e, { unit: c.entityId, idx }));
    }
    // 全局实体名表：合成/卖出之后实体已经不在当前拥有表里了，但布局（327）里还留着它的旧位置，
    // 要靠 baseKeyOf 才知道「这个空格原来是哪张棋子的」——★b 就继承那一格。只查当前拥有表会拿到 #116。
    for (const c of roster.chars) {
      const info = this.resolveUnit(this.seatUsed, c.chess);
      this.nameOf.set(c.entityId, info.name);
      if (info.baseKey) this.baseKeyOf.set(c.entityId, info.baseKey);
    }
    for (const i of roster.items) this.nameOf.set(i.entityId, chessName(this.data, i.chess));
    this.roster = roster;
    if (prev) {
      const prevChars = new Map(prev.chars.map((c) => [c.entityId, c]));
      const merges = roster.chars.filter((c) => this.data.upgraded.has(this.data.charIds.get(c.chess) ?? ''));
      for (const c of merges) {
        if (prevChars.has(c.entityId)) continue;
        const baseKey = this.data.upgradeOf.get(this.data.charIds.get(c.chess) ?? '');
        if (!baseKey) continue;
        const baseChess = Number([...this.data.charIds.entries()].find(([, k]) => k === baseKey)?.[0]);
        const eaten = prev.chars.filter((p) => p.chess === baseChess && !roster.chars.some((x) => x.entityId === p.entityId));
        if (!eaten.length) continue;
        this.emit(out, at, 'merge', `三连合成 ${this.resolveUnit(this.seatUsed, c.chess).name}★2`,
          `吃掉 ${eaten.length} 只同名副本`);
      }
    }
    this.recompute();
  }

  private applyShop(offers: Offer[], out: Step[], at: number, src: string): void {
    const allFree = offers.length === 3 && offers.every((o) => o.price === 0);
    if (allFree) {
      const key = offers.map((o) => o.chess).sort((a, b) => a - b).join(',');
      if (this.candidates && this.candidates.key === key && at - this.candidates.at < 6000) {
        return; // 同一批候选的重复播报（306 与 354 各来一次）
      }
      this.candidatesKey = key;
      const ordered = [...offers].sort((a, b) => b.index - a.index);
      const resolved = ordered.map((o) => this.resolveUnit(this.seatUsed, o.chess));
      const names = resolved.map((r) => r.name);
      const kind = names.every((n, i) => chessLevel(this.data, ordered[i].chess) != null) ? 'char' : 'item';
      this.candidates = { offers, at, key };
      this.state.options = names;
      this.state.picked = null;
      this.state.note = kind === 'char' ? '三选一 · 3 名干员（0 金）' : '三选一 · 3 件装备（0 金）';
      this.state.shop = ordered.map((o, idx) => ({
        i: o.index,
        n: resolved[idx].name,
        p: 0,
        lv: chessLevel(this.data, o.chess),
        lock: false,
        chess: o.chess,
        kind: this.data.charIds.has(o.chess) ? ('char' as const) : ('item' as const),
        av: resolved[idx].av,
        tier: chessTier(this.data, o.chess),
        ...(resolved[idx].standInFor ? { standInFor: resolved[idx].standInFor } : {}),
      }));
      this.state.shopSlots = slotsFor(this.state.term);
      this.emit(out, at, 'choices', '三选一（候选）', names.join(' / '));
      return;
    }
    if (this.awaitingRestore) {
      this.awaitingRestore = false;
      this.applyShopCells(offers);
      this.emit(out, at, 'restore', '三选一结束 · 商店复原', findShopDiff(this.state.shop, offers, (c) => this.resolveUnit(this.seatUsed, c).name));
      return;
    }
    this.applyShopCells(offers);
  }

  private applyShopCells(offers: Offer[]): void {
    this.state.note = '';
    this.state.options = null;
    this.state.picked = null;
    this.state.shop = offers
      .map((o) => {
        const info = this.resolveUnit(this.seatUsed, o.chess);
        return {
          i: o.index,
          n: info.name,
          p: o.price,
          lv: chessLevel(this.data, o.chess),
          lock: o.flag !== 0,
          chess: o.chess,
          kind: this.data.charIds.has(o.chess) ? ('char' as const) : ('item' as const),
          av: info.av,
          tier: chessTier(this.data, o.chess),
          ...(info.standInFor ? { standInFor: info.standInFor } : {}),
        };
      })
      .sort((a, b) => a.i - b.i);
    this.state.shopSlots = slotsFor(this.state.term);
  }

  private applyLayout(units: UnitPos[]): void {
    this.layout = units;
    if (units.length) this.layoutKnown = true;
    this.recompute();
  }

  /** 把「拥有表 + 布局」画成场上 / 备战席 / 装备行。 */
  private recompute(): void {
    this.state.board = [];
    this.state.bench = [];
    this.state.beq = [];
    this.state.covenants = [];
    this.state.layoutPending = false;
    if (!this.roster) {
      this.refreshCovenants();
      return;
    }
    // 有过拥有表但一份布局都没见过（中途开始采集）：不要把干员全塞到备战席，
    // 那看起来像真的，其实是「位置未知」。等 327/302 来了再画。
    if (!this.layoutKnown) {
      this.state.layoutPending = true;
      this.refreshCovenants();
      return;
    }
    const { chars, items } = this.roster;
    const charMap = new Map(chars.map((c) => [c.entityId, c]));
    const itemMap = new Map(items.map((i) => [i.entityId, i]));
    const owned = new Set<number>([...charMap.keys(), ...itemMap.keys()]);
    const bound = new Set<number>();
    for (const c of chars) for (const e of c.equips) bound.add(e);

    const placed = new Map<number, UnitPos>();
    for (const u of this.layout) {
      if (u.f === 3) continue;
      if (!owned.has(u.e)) continue; // 幽灵
      placed.set(u.e, u);
    }
    const usedChar = new Set<number>();
    for (const u of this.layout) {
      if (u.f === 3 && u.x < 1) usedChar.add(-u.y); // 装置占着的备战席格
    }
    const usedEq = new Set<number>();

    // 已落位的
    for (const [e, u] of placed) {
      if (u.f === 1) {
        if (bound.has(e)) continue;
        const slot = -u.y;
        usedEq.add(slot);
        const chess = itemMap.get(e)?.chess ?? 0;
        this.state.beq.push({
          slot,
          id: e,
          n: shortName(chessName(this.data, chess)),
          gold: isGolden(this.data, chess),
          full: chessName(this.data, chess),
          ...this.iconOf(chess),
        });
        continue;
      }
      const c = charMap.get(e);
      if (!c) continue;
      const info = this.resolveUnit(this.seatUsed, c.chess);
      const row = {
        id: e,
        n: info.name,
        star: isGolden(this.data, c.chess) ? 'b' : '',
        eq: equipsOf(c, itemMap, this.data),
        eqn: equipNamesOf(c, itemMap, this.data),
        d: ARROWS[u.d] ?? '',
        dn: u.d,
        ...this.iconOf(c.chess),
      };
      if (u.x >= 1 && u.y >= 1) this.state.board.push({ x: u.x, y: u.y, ...row });
      else {
        const slot = -u.y;
        usedChar.add(slot);
        this.state.bench.push({ slot, ...row });
      }
    }

    // 空出来的位置（合成/卖出后 327 还没重发）：优先按基础棋子键匹配，防止同款替补串位
    const vacated = new Map<string, UnitPos>();
    for (const u of this.layout) {
      if (u.f !== 0) continue;
      if (owned.has(u.e)) continue;
      const matchKey = this.entityBaseKey(u.e) || this.entityName(u.e);
      if (!matchKey) continue;
      const cur = vacated.get(matchKey);
      const onField = u.x >= 1 && u.y >= 1;
      const curField = cur ? cur.x >= 1 && cur.y >= 1 : false;
      if (!cur || (onField && !curField) || (onField === curField && u.e < cur.e)) vacated.set(matchKey, u);
    }

    // 拥有表有、布局还没有的干员
    const unplacedChars = chars.filter((c) => !placed.has(c.entityId));
    unplacedChars.sort((a, b) => a.entityId - b.entityId);
    for (const c of unplacedChars) {
      const info = this.resolveUnit(this.seatUsed, c.chess);
      const isB = isGolden(this.data, c.chess);
      const cand = isB ? takeVacated(vacated, info.baseKey || info.name) : null;
      const row = {
        id: c.entityId,
        n: info.name,
        star: isB ? 'b' : '',
        eq: equipsOf(c, itemMap, this.data),
        eqn: equipNamesOf(c, itemMap, this.data),
        d: '',
        dn: -1,
        ...this.iconOf(c.chess),
      };
      if (cand) {
        row.d = ARROWS[cand.d] ?? '';
        row.dn = cand.d;
        if (cand.x >= 1 && cand.y >= 1) {
          this.state.board.push({ x: cand.x, y: cand.y, ...row });
        } else {
          let slot: number | null = -cand.y;
          if (usedChar.has(slot)) slot = firstFree(usedChar);
          if (slot == null) break;
          usedChar.add(slot);
          this.state.bench.push({ slot, ...row });
        }
        continue;
      }
      const keep = this.sticky.get(c.entityId);
      const useKeep = keep != null && !usedChar.has(keep) && keep >= 0 && keep < 10;
      const slot = useKeep ? (keep as number) : firstFree(usedChar);
      if (slot == null) break;
      usedChar.add(slot);
      this.state.bench.push({ slot, ...row });
    }

    // 拥有表有、布局还没有的装备：按「原主人 → 主人装备表次序 → 自身」排队
    const unplacedItems = items.filter((i) => !placed.has(i.entityId) && !bound.has(i.entityId));
    unplacedItems.sort((a, b) => {
      const oa = this.lastOwner.get(a.entityId);
      const ob = this.lastOwner.get(b.entityId);
      const ka = oa ? [oa.unit, oa.idx, a.entityId] : [a.entityId, 0, a.entityId];
      const kb = ob ? [ob.unit, ob.idx, b.entityId] : [b.entityId, 0, b.entityId];
      for (let i = 0; i < 3; i++) if (ka[i] !== kb[i]) return ka[i] - kb[i];
      return 0;
    });
    for (const it of unplacedItems) {
      const slot = firstFree(usedEq);
      if (slot == null) break;
      usedEq.add(slot);
      this.state.beq.push({
        slot,
        id: it.entityId,
        n: shortName(chessName(this.data, it.chess)),
        gold: isGolden(this.data, it.chess),
        full: chessName(this.data, it.chess),
        ...this.iconOf(it.chess),
      });
    }

    // 灵巧不是核心盟约，调和不额外赋予。以棋子和装备编号判定，避免按展示名误认。
    for (const unit of this.state.board) {
      const equipChesses = (charMap.get(unit.id)?.equips ?? []).map((id) => itemMap.get(id)?.chess ?? -1);
      if (this.attributor.getUnitBonds({ chess: unit.c, equipChesses }).includes('skillfulShip')) {
        unit.skillfulKey = baseChessKey(this.data, unit.c) || String(unit.c);
      }
    }
    this.state.board.sort((a, b) => (a.y - b.y) || (a.x - b.x));
    this.state.bench.sort((a, b) => a.slot - b.slot);
    this.state.beq.sort((a, b) => a.slot - b.slot);
    for (const b of this.state.bench) this.sticky.set(b.id, b.slot);
    this.state.shopSlots = slotsFor(this.state.term);
    this.refreshCovenants();
    this.syncPlayers();
  }

  /** 将任意座位的拥有表与布局转换成展示结构（不碰本机 sticky / roster / state）。 */
  private buildPlayerLayout(
    seat: number,
    chars: RosterChar[],
    items: RosterItem[],
    units: UnitPos[],
  ): { board: BoardView[]; bench: UnitView[]; beq: BeqView[] } {
    const board: BoardView[] = [];
    const bench: UnitView[] = [];
    const beq: BeqView[] = [];
    const charMap = new Map(chars.map((c) => [c.entityId, c]));
    const itemMap = new Map(items.map((i) => [i.entityId, i]));
    const owned = new Set<number>([...charMap.keys(), ...itemMap.keys()]);
    const bound = new Set<number>();
    for (const c of chars) for (const e of c.equips) bound.add(e);

    const placed = new Map<number, UnitPos>();
    const usedChar = new Set<number>();
    const usedEq = new Set<number>();
    for (const u of units) {
      if (u.f === 3) {
        if (u.x < 1) usedChar.add(-u.y);
        continue;
      }
      if (!owned.has(u.e)) continue;
      placed.set(u.e, u);
    }
    for (const [e, u] of placed) {
      if (u.f === 1) {
        if (bound.has(e)) continue;
        const slot = -u.y;
        usedEq.add(slot);
        const chess = itemMap.get(e)?.chess ?? 0;
        beq.push({
          slot,
          id: e,
          n: shortName(chessName(this.data, chess)),
          gold: isGolden(this.data, chess),
          full: chessName(this.data, chess),
          ...this.iconOf(chess, seat),
        });
        continue;
      }
      const c = charMap.get(e);
      if (!c) continue;
      const info = this.resolveUnit(seat, c.chess);
      const row = {
        id: e,
        n: info.name,
        star: isGolden(this.data, c.chess) ? 'b' : '',
        eq: equipsOf(c, itemMap, this.data),
        eqn: equipNamesOf(c, itemMap, this.data),
        d: ARROWS[u.d] ?? '',
        dn: u.d,
        ...this.iconOf(c.chess, seat),
      };
      if (u.x >= 1 && u.y >= 1) board.push({ x: u.x, y: u.y, ...row });
      else {
        const slot = -u.y;
        usedChar.add(slot);
        bench.push({ slot, ...row });
      }
    }
    for (const c of chars) {
      if (placed.has(c.entityId)) continue;
      const slot = firstFree(usedChar);
      if (slot == null) break;
      usedChar.add(slot);
      const info = this.resolveUnit(seat, c.chess);
      bench.push({
        slot,
        id: c.entityId,
        n: info.name,
        star: isGolden(this.data, c.chess) ? 'b' : '',
        eq: equipsOf(c, itemMap, this.data),
        eqn: equipNamesOf(c, itemMap, this.data),
        d: '',
        dn: -1,
        ...this.iconOf(c.chess, seat),
      });
    }
    for (const it of items) {
      if (placed.has(it.entityId) || bound.has(it.entityId)) continue;
      const slot = firstFree(usedEq);
      if (slot == null) break;
      usedEq.add(slot);
      beq.push({
        slot,
        id: it.entityId,
        n: shortName(chessName(this.data, it.chess)),
        gold: isGolden(this.data, it.chess),
        full: chessName(this.data, it.chess),
        ...this.iconOf(it.chess, seat),
      });
    }
    board.sort((a, b) => (a.y - b.y) || (a.x - b.x));
    bench.sort((a, b) => a.slot - b.slot);
    beq.sort((a, b) => a.slot - b.slot);
    return { board, bench, beq };
  }

  /** 379 仅携带上阵干员与装备列表（无棋盘坐标），转换为看板用 UnitCore[]，保留已知朝向。 */
  private buildLineupFromChars(
    seat: number,
    chars: RosterChar[],
    items: RosterItem[],
    units: UnitPos[],
  ): UnitCore[] {
    const itemMap = new Map(items.map((i) => [i.entityId, i]));
    const unitMap = new Map(units.filter((u) => u.f === 0).map((u) => [u.e, u]));
    return chars.map((c) => {
      const u = unitMap.get(c.entityId);
      const info = this.resolveUnit(seat, c.chess);
      return {
        id: c.entityId,
        n: info.name,
        star: isGolden(this.data, c.chess) ? 'b' : '',
        eq: equipsOf(c, itemMap, this.data),
        eqn: equipNamesOf(c, itemMap, this.data),
        d: u ? (ARROWS[u.d] ?? '') : '',
        dn: u ? u.d : -1,
        ...this.iconOf(c.chess, seat),
      };
    });
  }

  private recordPlayerLineup(
    seat: number,
    chars: RosterChar[],
    items: RosterItem[],
    at: number,
  ): void {
    if (seat < 1 || seat > 4) return;
    const prev = this.teammates.get(seat);
    const live = this.playerLiveMeta.get(seat);
    const lineup = this.buildLineupFromChars(seat, chars, items, this.teammateUnits.get(seat) ?? []);
    this.teammates.set(seat, {
      seat,
      profile: this.playerProfiles.get(seat) ?? prev?.profile ?? null,
      hp: prev?.hp ?? null,
      term: prev?.term ?? (live && live.level >= 1 && live.level <= 6 ? live.level : null),
      gold: prev?.gold ?? null,
      playerState: live?.state ?? prev?.playerState ?? null,
      perfectWinStreak: live?.perfectWinStreak ?? prev?.perfectWinStreak ?? 0,
      winStreak: live?.winStreak ?? prev?.winStreak ?? 0,
      loseStreak: live?.loseStreak ?? prev?.loseStreak ?? 0,
      command: prev?.command ?? null,
      covenants: prev?.covenants ?? [],
      lineup,
      board: prev?.board ?? [],
      bench: prev?.bench ?? [],
      beq: prev?.beq ?? [],
      rosterSource: '379',
      syncedAt: at,
    });
  }

  private recordPlayerBoard(
    seat: number,
    chars: RosterChar[],
    items: RosterItem[],
    units: UnitPos[],
    meta: {
      hp?: number | null;
      term?: number | null;
      gold?: number | null;
      command?: CommandView | null;
      source?: '302' | '306' | '379' | 'self' | null;
    },
    at: number,
  ): void {
    if (seat < 1 || seat > 4) return;
    this.teammateRosters.set(seat, {
      chars: chars.map((c) => ({ ...c, equips: [...c.equips] })),
      items: items.map((i) => ({ ...i })),
    });
    this.teammateUnits.set(seat, units.map((u) => ({ ...u })));
    const prev = this.teammates.get(seat);
    const live = this.playerLiveMeta.get(seat);
    const layout = this.buildPlayerLayout(seat, chars, items, units);
    const boardById = new Map(layout.board.map((u) => [u.id, u]));
    const lineup: UnitCore[] = [];
    for (const c of chars) {
      const b = boardById.get(c.entityId);
      if (!b) continue;
      const { x: _x, y: _y, ...core } = b;
      lineup.push(core);
    }
    this.teammates.set(seat, {
      seat,
      profile: this.playerProfiles.get(seat) ?? prev?.profile ?? null,
      hp: meta.hp !== undefined ? meta.hp : (prev?.hp ?? null),
      term: meta.term !== undefined ? meta.term : (prev?.term ?? (live && live.level >= 1 && live.level <= 6 ? live.level : null)),
      gold: meta.gold !== undefined ? meta.gold : (prev?.gold ?? null),
      playerState: live?.state ?? prev?.playerState ?? null,
      perfectWinStreak: live?.perfectWinStreak ?? prev?.perfectWinStreak ?? 0,
      winStreak: live?.winStreak ?? prev?.winStreak ?? 0,
      loseStreak: live?.loseStreak ?? prev?.loseStreak ?? 0,
      command: meta.command !== undefined ? meta.command : (prev?.command ?? null),
      covenants: prev?.covenants ?? [],
      lineup,
      ...layout,
      rosterSource: meta.source !== undefined ? meta.source : (prev?.rosterSource ?? null),
      syncedAt: at,
    });
  }

  private buildExtraEnemiesView(seat: number, round: number): ExtraEnemyView[] {
    if (round < 1) return [];
    const rec = this.seatExtraEnemies.get(seat);
    if (!rec || rec.round !== round || !rec.items.length) return [];
    const order: string[] = [];
    const merged = new Map<string, ExtraEnemyView>();
    for (const item of rec.items) {
      const existing = merged.get(item.id);
      if (existing) {
        existing.count += item.count;
        if (item.reward > existing.reward) existing.reward = item.reward;
      } else {
        order.push(item.id);
        merged.set(item.id, {
          id: item.id,
          name: this.data.enemyNames.get(item.id) ?? item.id.replace(/^enemy_\d+_/, ''),
          count: item.count,
          reward: item.reward,
          kind: DUCK_ENEMY_IDS.has(item.id) ? 'duck' : 'bounty',
        });
      }
    }
    return order.map((id) => merged.get(id)!);
  }

  private resolveStrategyMeta(
    commandId?: string | null,
    initialBandId?: string | null,
  ): { maxHp: number | null; bandName: string | null } {
    const initBand = initialBandId ? this.data.bands.get(initialBandId) : undefined;
    const sk = commandId ? this.data.skills.get(commandId) : undefined;
    const cmdBand = sk?.bid ? this.data.bands.get(sk.bid) : undefined;
    const maxHp =
      initBand?.totalHp ??
      (typeof sk?.hp === 'number' && sk.hp > 0 ? sk.hp : null) ??
      cmdBand?.totalHp ??
      null;
    const bandName = initBand?.name ?? sk?.b ?? cmdBand?.name ?? null;
    return { maxHp, bandName };
  }

  private syncPlayers(): void {
    this.state.extraEnemies = this.mySeat != null
      ? this.buildExtraEnemiesView(this.mySeat, this.state.round)
      : [];
    if (this.mySeat != null) {
      const myMeta = this.resolveStrategyMeta(this.state.command?.id, this.initialBandIdOf(this.mySeat));
      if (myMeta.maxHp != null) this.state.maxHp = myMeta.maxHp;
    }
    const seats = new Set<number>(this.teammates.keys());
    if (this.mySeat != null && (this.layoutKnown || this.state.board.length || this.state.bench.length || seats.size)) {
      seats.add(this.mySeat);
    }
    const list: PlayerBoardView[] = [];
    for (const seat of [...seats].sort((a, b) => a - b)) {
      const profile = this.playerProfiles.get(seat) ?? this.teammates.get(seat)?.profile ?? null;
      const live = this.playerLiveMeta.get(seat) ?? null;
      if (seat === this.mySeat && this.layoutKnown) {
        const mate = this.teammates.get(seat);
        const cmd = this.state.command ?? mate?.command ?? null;
        const meta = this.resolveStrategyMeta(cmd?.id, this.initialBandIdOf(seat));
        const boardById = new Map(this.state.board.map((u) => [u.id, u]));
        const lineup: UnitCore[] = [];
        if (this.roster) {
          for (const c of this.roster.chars) {
            const b = boardById.get(c.entityId);
            if (!b) continue;
            const { x: _x, y: _y, ...core } = b;
            lineup.push(core);
            boardById.delete(c.entityId);
          }
        }
        for (const b of boardById.values()) {
          const { x: _x, y: _y, ...core } = b;
          lineup.push(core);
        }
        list.push({
          seat,
          profile,
          hp: this.state.hp,
          maxHp: meta.maxHp,
          bandName: meta.bandName,
          term: this.state.term,
          gold: this.state.gold,
          playerState: live?.state ?? mate?.playerState ?? null,
          perfectWinStreak: live?.perfectWinStreak ?? mate?.perfectWinStreak ?? 0,
          winStreak: live?.winStreak ?? mate?.winStreak ?? 0,
          loseStreak: live?.loseStreak ?? mate?.loseStreak ?? 0,
          command: cmd,
          covenants: this.state.covenants,
          lineup,
          board: this.state.board,
          bench: this.state.bench,
          beq: this.state.beq,
          rosterSource: 'self',
          extraEnemies: this.state.extraEnemies,
          syncedAt: this.state.syncedAt ?? mate?.syncedAt ?? 0,
        });
      } else {
        const mate = this.teammates.get(seat);
        if (!mate) continue;
        const meta = this.resolveStrategyMeta(mate.command?.id, this.initialBandIdOf(seat));
        const bondSnap = this.teammateBonds.get(seat) ?? null;
        const covenants = this.computeCovenants(
          mate.lineup.length || mate.rosterSource === '379' ? mate.lineup : mate.board,
          mate.bench,
          bondSnap,
        );
        list.push({
          ...mate,
          profile,
          maxHp: meta.maxHp,
          bandName: meta.bandName,
          term: mate.term ?? (live && live.level >= 1 && live.level <= 6 ? live.level : null),
          playerState: live?.state ?? mate.playerState ?? null,
          perfectWinStreak: live?.perfectWinStreak ?? mate.perfectWinStreak ?? 0,
          winStreak: live?.winStreak ?? mate.winStreak ?? 0,
          loseStreak: live?.loseStreak ?? mate.loseStreak ?? 0,
          covenants,
          extraEnemies: this.buildExtraEnemiesView(seat, this.state.round),
        });
      }
    }
    this.state.players = list;
  }

  /**
   * 盟约（羁绊）计算：供本机 `state.covenants` 与 4 人队伍看板 `players[i].covenants` 共享同一套逻辑。
   *
   * - 人数 = **不同干员**数（同名只算一个；场上为主，少数盟约连整备区一起算，见 `bond.bench`）
   * - 档位 = 过了几个门槛（赛季盟约 3/6 人 → I / II），`独行` 是「人数不超过门槛才生效」，
   *   `绝技` 只数**精锐**干员（所有干员的精锐形态都能激活，不限于它自己的棋子里有谁）
   * - 有快照时，层数、人数、激活状态按固定 identifier 取服务器值；成员仍按阵容列出。
   * - 未收到快照时，人数/档位按阵容估计，层数保持未知，避免把未知显示成 0。
   * - 没有成员但仍有累计层数的盟约也保留；重算布局不会丢掉层数。
   */
  private computeCovenants(
    board: ReadonlyArray<{ c: number; n: string; star: string; av?: string }>,
    bench: ReadonlyArray<{ c: number; n: string; av?: string }>,
    snapshot: { at: number; rows: Map<number, BondState> } | null,
    own = false,
  ): CovenantView[] {
    // 按基础棋子键去重（而非显示名），避免两张不同棋子替补成同一预备干员时被误合并成 1 人
    const counts = new Map<string, Map<string, string>>();
    const golden = new Map<string, string>();
    const push = (id: string, key: string, name: string) => {
      const map = counts.get(id) ?? counts.set(id, new Map()).get(id)!;
      if (!map.has(key)) map.set(key, name);
    };
    for (const u of board) {
      const k = baseChessKey(this.data, u.c) || u.n;
      for (const id of unitBaseBonds(this.data, u.c, u.av)) push(id, k, u.n);
      if (u.star && !golden.has(k)) golden.set(k, u.n);
    }
    for (const u of bench) {
      const k = baseChessKey(this.data, u.c) || u.n;
      for (const id of unitBaseBonds(this.data, u.c, u.av)) {
        if (this.data.bonds.get(id)?.bench) push(id, k, u.n);
      }
    }
    // 绝技（suntShip）：所有干员的精锐形态都算，棋子表里没有它的成员
    const out: CovenantView[] = [];
    for (const [id, bond] of this.data.bonds) {
      const names = bond.mode === 'golden' ? [...golden.values()] : [...(counts.get(id)?.values() ?? [])];
      const wire = snapshot?.rows.get(bond.identifier);
      const count = wire?.charCount ?? lineupBondCount(bond, names.length, counts.has('maniShip'));
      const t1 = bond.tiers[0] ?? 1;
      const active = wire?.active ?? (bond.mode === 'below' ? count > 0 && count <= t1 : count >= t1);
      let tier = 0;
      if (active) {
        tier = 1;
        if (bond.mode !== 'below') for (const t of bond.tiers.slice(1)) if (count >= t) tier++;
      }
      const bossTotal = own ? this.attributor.bossStackCount(bond.identifier) : undefined;
      const stackCount = bond.stack ? bossTotal ?? wire?.stackCount ?? null : null;
      if (!count && !active && !stackCount) continue;
      out.push({ id, name: bond.name, tiers: bond.tiers, tier, count, stack: bond.stack,
        stackCount, source: wire ? 'server' : 'lineup', syncedAt: wire ? snapshot!.at : null,
        active, members: names });
    }
    out.sort(
      (a, b) =>
        +b.active - +a.active ||
        b.tier - a.tier ||
        b.count - a.count ||
        (b.tiers[0] ?? 0) - (a.tiers[0] ?? 0) ||
        a.name.localeCompare(b.name, 'zh'),
    );
    return out;
  }

  private buildAttrRoster(roster: Roster, units: UnitPos[]): AttrRosterSnap {
    const itemChesses = new Map<number, number>();
    for (const it of roster.items) itemChesses.set(it.entityId, it.chess);
    const posById = new Map<number, UnitPos>();
    for (const u of units) {
      if (u.f === 0 && u.x >= 1 && u.y >= 1) posById.set(u.e, u);
    }
    const board: AttrUnitSnap[] = [];
    const bench: AttrUnitSnap[] = [];
    for (const c of roster.chars) {
      const equipChesses: number[] = [];
      for (const eid of c.equips) {
        const ch = itemChesses.get(eid);
        if (ch != null) equipChesses.push(ch);
      }
      const pos = posById.get(c.entityId);
      const info = this.resolveUnit(this.seatUsed, c.chess);
      const unit: AttrUnitSnap = {
        id: c.entityId,
        chess: c.chess,
        name: info.name,
        av: info.av,
        lv: chessTier(this.data, c.chess),
        golden: isGolden(this.data, c.chess),
        equipChesses,
        ...(info.baseKey ? { baseKey: info.baseKey } : {}),
        ...(info.standInFor ? { standInFor: info.standInFor } : {}),
        ...(pos ? { x: pos.x, y: pos.y, dn: pos.d } : {}),
      };
      if (pos) board.push(unit);
      else bench.push(unit);
    }
    return { board, bench, itemChesses };
  }

  private reapplyLayoutToAttrRoster(
    prev: AttrRosterSnap,
    units: UnitPos[],
    preserveMissing = false,
  ): AttrRosterSnap {
    const posById = new Map<number, UnitPos>();
    const seenIds = new Set<number>();
    for (const u of units) {
      if (u.f !== 0) continue;
      seenIds.add(u.e);
      if (u.x >= 1 && u.y >= 1) posById.set(u.e, u);
    }
    const board: AttrUnitSnap[] = [];
    const bench: AttrUnitSnap[] = [];
    for (const u of prev.board) {
      const pos = posById.get(u.id);
      if (pos) {
        board.push({ ...u, x: pos.x, y: pos.y, dn: pos.d });
      } else if (preserveMissing && !seenIds.has(u.id)) {
        board.push(u);
      } else {
        const { x: _x, y: _y, dn: _dn, ...rest } = u;
        bench.push(rest);
      }
    }
    for (const u of prev.bench) {
      const pos = posById.get(u.id);
      if (pos) board.push({ ...u, x: pos.x, y: pos.y, dn: pos.d });
      else bench.push(u);
    }
    return { board, bench, itemChesses: prev.itemChesses };
  }

  private computeLiveBondStates(): Map<number, BondState> {
    const rows = new Map<number, BondState>();
    const counts = new Map<string, Set<string>>();
    const golden = new Set<string>();
    const push = (id: string, key: string) => {
      const set = counts.get(id) ?? counts.set(id, new Set()).get(id)!;
      set.add(key);
    };
    for (const u of this.state.board) {
      const k = baseChessKey(this.data, u.c) || u.n;
      for (const id of unitBaseBonds(this.data, u.c, u.av)) push(id, k);
      if (u.star) golden.add(k);
    }
    for (const u of this.state.bench) {
      const k = baseChessKey(this.data, u.c) || u.n;
      for (const id of unitBaseBonds(this.data, u.c, u.av)) {
        if (this.data.bonds.get(id)?.bench) push(id, k);
      }
    }
    const useLineup = !this.state.layoutPending && (this.state.board.length > 0 || this.state.bench.length > 0);
    for (const [id, bond] of this.data.bonds) {
      const wire = this.bondSnapshot?.rows.get(bond.identifier);
      const names = bond.mode === 'golden' ? [...golden] : [...(counts.get(id) ?? [])];
      const estimated = lineupBondCount(bond, names.length, counts.has('maniShip'));
      const charCount = useLineup ? estimated : (wire?.charCount ?? estimated);
      const t1 = bond.tiers[0] ?? 1;
      const active = useLineup
        ? (bond.mode === 'below' ? charCount > 0 && charCount <= t1 : charCount >= t1)
        : Boolean(wire?.active);
      const stackCount = wire?.stackCount ?? 0;
      if (active || charCount > 0 || stackCount > 0) {
        rows.set(bond.identifier, {
          identifier: bond.identifier,
          stackCount,
          charCount,
          active,
        });
      }
    }
    return rows;
  }

  private refreshCovenants(): void {
    this.state.covenants = this.computeCovenants(this.state.board, this.state.bench, this.bondSnapshot, true);
    const liveRoster =
      this.roster && this.layoutKnown
        ? this.buildAttrRoster(this.roster, this.layout)
        : this.lastServerRoster;
    const pred = this.attributor.previewPredictedLayers(liveRoster, this.computeLiveBondStates());
    this.state.predictedLayers = pred.prepStart.length || pred.prepEnd.length ? pred : null;
  }

  /**
   * 按座位解析棋子的实际展示名、头像与替补元信息：
   *  - charType=1（预备/补位干员）替换为对应原型/预备干员名与头像，并保留 standInFor（原干员名）；
   *  - charType=3（自选 DIY）按该座位 300 编队池精确解析，不受其他玩家同槽位选不同干员影响；
   *  - 缺 300 包时退回静态表与 diySlotChar 兜底。
   */
  private resolveUnit(seat: number | null, chess: number): ResolvedUnitIdentity {
    const key = this.data.charIds.get(chess);
    const baseKey = key ? (this.data.upgradeOf.get(key) ?? key) : '';
    const loadout = seat != null && baseKey
      ? this.playerLoadoutByKey.get(seat)?.get(baseKey) ?? null
      : null;
    return resolveChessIdentity(this.data, chess, loadout);
  }

  /** 棋子 → 头像文件名（支持按座位读取预备干员与自选 DIY）。 */
  private avatarOf(chess: number, seat: number | null = this.seatUsed): string {
    return this.resolveUnit(seat, chess).av;
  }

  /** 棋子 → 图标/阶数字段（干员有 av，替补带 standInFor，装备无 av）。 */
  private iconOf(chess: number, seat: number | null = this.seatUsed): { c: number; av: string; lv: number; standInFor?: string } {
    const info = this.resolveUnit(seat, chess);
    return {
      c: chess,
      av: info.av,
      lv: chessTier(this.data, chess),
      ...(info.standInFor ? { standInFor: info.standInFor } : {}),
    };
  }

  private entityName(e: number): string {
    const c = this.roster?.chars.find((x) => x.entityId === e);
    if (c) return this.resolveUnit(this.seatUsed, c.chess).name;
    const i = this.roster?.items.find((x) => x.entityId === e);
    if (i) return chessName(this.data, i.chess);
    // 已经消失的实体（被合成吃掉/卖掉）也要能查到名字
    return this.nameOf.get(e) ?? `#${e}`;
  }

  private entityBaseKey(e: number): string {
    const c = this.roster?.chars.find((x) => x.entityId === e);
    if (c) return baseChessKey(this.data, c.chess);
    return this.baseKeyOf.get(e) ?? '';
  }

  private emit(
    out: Step[],
    at: number,
    kind: string,
    label: string,
    detail: string,
    /** 展示用快照：只影响这一步的画面，不写回引擎状态（买完还没收到回执时用得上） */
    view?: ViewState,
    product?: ShopProduct,
  ): void {
    if (this.state.round === 0 && kind !== 'start' && kind !== 'prematch') return; // 还没进入对局
    this.lastStepAt = at;
    const step: Step = {
      id: ++this.stepSeq,
      ...(product ? { product: { ...product } } : {}),
      at,
      kind,
      label,
      detail,
      state: view ? cloneViewState(view) : cloneViewState(this.state),
    };
    out.push(step);
  }
}

function cloneViewState(s: ViewState): ViewState {
  // wavePlan（303 生成后不可变）、banPool、covenantAttribution 与 predictedLayers 浅共享，避免高频步骤重复序列化。
  const { wavePlan, banPool, covenantAttribution, predictedLayers, ...rest } = s;
  const copy = clone(rest) as ViewState;
  copy.wavePlan = wavePlan;
  copy.banPool = banPool;
  copy.covenantAttribution = covenantAttribution;
  copy.predictedLayers = predictedLayers;
  return copy;
}

function clone<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

function phaseName(phase: ViewState['phase']): string {
  return { idle: '未开始', prematch: '赛前', prep: '休整期', battle: '作战中', waiting: '等待队友', assist: '协防中', result: '结算' }[phase];
}

function isCoreBondDef(def: { tiers?: number[]; identifier?: number } | undefined): boolean {
  if (!def) return false;
  if (Array.isArray(def.tiers) && def.tiers.length >= 2 && def.tiers[0] === 3 && def.tiers[1] === 6) return true;
  return typeof def.identifier === 'number' && def.identifier >= 1 && def.identifier <= 10;
}

// 调和只给已有成员的核心盟约补一个激活人数。服务器下发的人数已含加成。
function lineupBondCount(def: { tiers: number[]; identifier: number }, members: number, harmony: boolean): number {
  return members > 0 && harmony && isCoreBondDef(def) ? members + 1 : members;
}

/** 电话机与寻呼模块共用的核心检索目标白名单（6 阶全含、5 阶排除低优先、2–4 阶按核心点名） */
export const RECRUIT_TARGET_WHITELIST = {
  excludeTier5: new Set(['可露希尔', '焰尾']),
  tier4: new Set(['霍尔海雅', '华法琳', '艾雅法拉', '异客', '仇白', '涤火杰西卡']),
  tier3: new Set(['空弦', '风絮', '忍冬', '旅骨', '伺夜']),
  tier2: new Set(['砾', '承曦格雷伊']),
} as const;

export function isRecruitTargetWhitelisted(name: string, tier: number): boolean {
  if (tier === 6) return true;
  if (tier === 5) return !RECRUIT_TARGET_WHITELIST.excludeTier5.has(name);
  if (tier === 4) return RECRUIT_TARGET_WHITELIST.tier4.has(name);
  if (tier === 3) return RECRUIT_TARGET_WHITELIST.tier3.has(name);
  if (tier === 2) return RECRUIT_TARGET_WHITELIST.tier2.has(name);
  return false;
}

/**
 * 基于服务端下发的 `bondId -> bannedChessIdentifiers[]`（来自 `s2c:802` 或 `s2c:300`）与静态常规卡池，
 * 精确计算每个被 Ban 盟约中仍留在卡池里的干员（按低本到高本 1→6 阶升序排列）。
 */
export function buildBanOptionView(set: BanPoolSetData, data: ChessData) {
  const bannedSet = new Set(set.bannedBonds);
  const coreSet = new Set<string>();
  for (const [bid, def] of data.bonds) {
    if (isCoreBondDef(def)) coreSet.add(bid);
  }
  const orderedIds = [...set.bannedBonds].sort((a, b) => {
    const ca = coreSet.has(a) ? 0 : 1;
    const cb = coreSet.has(b) ? 0 : 1;
    if (ca !== cb) return ca - cb;
    const ia = data.bonds.get(a)?.identifier ?? 999;
    const ib = data.bonds.get(b)?.identifier ?? 999;
    return ia - ib || a.localeCompare(b);
  });

  const regular = data.regularChars ?? [];
  const excluded = new Set([...set.bannedMap.values()].flat());
  const aliveChars = regular.filter(c => {
    if (excluded.has(c.identifier)) return false;
    if (c.bonds.some(b => set.bannedMap.has(b))) return true;
    const cores = c.bonds.filter(b => coreSet.has(b));
    return (cores.length ? cores : c.bonds).some(b => !bannedSet.has(b));
  });

  const fullByBond = new Map<string, typeof regular>();
  const aliveByBond = new Map<string, typeof aliveChars>();
  const getFullBondOps = (bid: string) => {
    let list = fullByBond.get(bid);
    if (!list) {
      list = regular.filter(op => op.bonds.includes(bid));
      fullByBond.set(bid, list);
    }
    return list;
  };
  const getAliveBondOps = (bid: string) => {
    let list = aliveByBond.get(bid);
    if (!list) {
      list = aliveChars.filter(op => op.bonds.includes(bid));
      aliveByBond.set(bid, list);
    }
    return list;
  };

  const phoneCombos: BanPhoneComboView[] = [];
  const pagerCombos: BanPagerComboView[] = [];
  for (const carrier of aliveChars) {
    const firstBondId = carrier.bonds[0];
    if (!firstBondId) continue;
    const firstBondName = data.bonds.get(firstBondId)?.name ?? firstBondId;
    const isBannedFirstBond = bannedSet.has(firstBondId);
    const aliveBondOps = getAliveBondOps(firstBondId);
    const fullBondOps = getFullBondOps(firstBondId);
    const pool = aliveBondOps.filter(op => op.identifier !== carrier.identifier && op.name !== carrier.name);
    const startLevel = Math.max(2, carrier.tier - 1);
    // 电话机优先抽同盟约其他干员；当前本数无其他可选干员时回退抽携带者自身（仅展示因 Ban 位动态缩成 1 人池的自印，排除调和魔王等恒定独苗）。
    // 随本数增加其他干员只会增多，因此同一载体可能先在低本自印、扩池到 1 名他人后转为必出他人。
    const phoneShopsByTarget = new Map<string, { target: (typeof aliveChars)[number]; isSelf: boolean; shops: number[] }>();
    for (let level = startLevel; level <= 6; level++) {
      const otherCands = pool.filter(op => op.tier <= level);
      if (otherCands.length > 1) break;
      let target: (typeof aliveChars)[number] | null = null;
      let isSelf = false;
      if (otherCands.length === 1) {
        target = otherCands[0];
      } else if (carrier.tier <= level && fullBondOps.filter(op => op.tier <= level).length > 1) {
        target = carrier;
        isSelf = true;
      }
      if (!target) continue;
      if (target.tier <= 1 || carrier.tier > target.tier || !isRecruitTargetWhitelisted(target.name, target.tier)) {
        if (!isSelf) break;
        continue;
      }
      let entry = phoneShopsByTarget.get(target.name);
      if (!entry) {
        entry = { target, isSelf, shops: [] };
        phoneShopsByTarget.set(target.name, entry);
      }
      entry.shops.push(level);
    }
    for (const { target, isSelf, shops } of phoneShopsByTarget.values()) {
      phoneCombos.push({
        carrier: carrier.name, carrierAv: carrier.av, carrierTier: carrier.tier,
        firstBondId, firstBondName, isBannedFirstBond,
        target: target.name, targetAv: target.av, targetTier: target.tier,
        shops, minShop: shops[0], maxShop: shops[shops.length - 1],
        isSelf,
      });
    }

    // 寻呼模块（三选一、不重复且含自身）：仅展示因 Ban 位缩池才出现的动态必出（无 Ban 满池 > 3 且当前存活 ≤ 3）。
    // 1 人池自印与 2 人池找别人均已由电话机必出覆盖，因此寻呼新增为：自印 2–3 人池、找别人 3 人池。
    const pagerShopsByTarget = new Map<string, { target: (typeof aliveChars)[number]; isSelf: boolean; shops: number[] }>();
    for (let level = Math.max(3, carrier.tier); level <= 6; level++) {
      const aliveLv = aliveBondOps.filter(op => op.tier <= level);
      if (!aliveLv.length) continue;
      if (aliveLv.length > 3) break;
      const fullCount = fullBondOps.filter(op => op.tier <= level).length;
      if (fullCount <= 3) continue;
      for (const target of aliveLv) {
        if (target.tier < 3 || carrier.tier > target.tier) continue;
        if (!isRecruitTargetWhitelisted(target.name, target.tier)) continue;
        const isSelf = target.identifier === carrier.identifier || target.name === carrier.name;
        if (isSelf ? aliveLv.length < 2 : aliveLv.length !== 3) continue;
        let entry = pagerShopsByTarget.get(target.name);
        if (!entry) {
          entry = { target, isSelf, shops: [] };
          pagerShopsByTarget.set(target.name, entry);
        }
        entry.shops.push(level);
      }
    }
    for (const { target, isSelf, shops } of pagerShopsByTarget.values()) {
      pagerCombos.push({
        carrier: carrier.name, carrierAv: carrier.av, carrierTier: carrier.tier,
        firstBondId, firstBondName, isBannedFirstBond,
        target: target.name, targetAv: target.av, targetTier: target.tier,
        shops, minShop: shops[0], maxShop: shops[shops.length - 1],
        isSelf,
      });
    }
  }
  phoneCombos.sort((a, b) => {
    const aUp = a.carrierTier < a.targetTier ? 0 : 1;
    const bUp = b.carrierTier < b.targetTier ? 0 : 1;
    return a.minShop - b.minShop
      || a.maxShop - b.maxShop
      || aUp - bUp
      || b.targetTier - a.targetTier
      || Number(a.isSelf) - Number(b.isSelf)
      || a.carrierTier - b.carrierTier
      || Number(b.isBannedFirstBond) - Number(a.isBannedFirstBond)
      || a.carrier.localeCompare(b.carrier, 'zh-CN')
      || a.target.localeCompare(b.target, 'zh-CN');
  });
  pagerCombos.sort((a, b) => {
    const aKind = a.isSelf ? 2 : a.carrierTier < a.targetTier ? 0 : 1;
    const bKind = b.isSelf ? 2 : b.carrierTier < b.targetTier ? 0 : 1;
    return a.minShop - b.minShop
      || a.maxShop - b.maxShop
      || b.targetTier - a.targetTier
      || aKind - bKind
      || a.carrierTier - b.carrierTier
      || Number(b.isBannedFirstBond) - Number(a.isBannedFirstBond)
      || a.carrier.localeCompare(b.carrier, 'zh-CN')
      || a.target.localeCompare(b.target, 'zh-CN');
  });

  const bonds = orderedIds.map((bid) => {
    const def = data.bonds.get(bid);
    const isCore = coreSet.has(bid);
    const members = regular.filter((c) => c.bonds.includes(bid));
    const survivors: BanSurvivorView[] = [];
    for (const c of aliveChars) {
      if (!c.bonds.includes(bid)) continue;
      const keepBonds = c.bonds
        .filter((b) => b !== bid && !bannedSet.has(b))
        .map((b) => data.bonds.get(b)?.name ?? b);
      const allBonds = c.bonds.map((b) => data.bonds.get(b)?.name ?? b);
      survivors.push({
        name: c.name,
        av: c.av,
        tier: c.tier,
        keepBonds,
        allBonds,
      });
    }
    survivors.sort((a, b) => a.tier - b.tier || a.name.localeCompare(b.name, 'zh-CN'));
    return {
      id: bid,
      name: def?.name ?? bid,
      isCore,
      tiers: def?.tiers ? [...def.tiers] : [],
      total: members.length,
      survivors,
    };
  });
  return { bonds, phoneCombos, pagerCombos };
}

function segToRoster(seg: TeamSeg): Roster {
  return { chars: seg.chars, items: seg.items, start: seg.offset, end: seg.end };
}

function slotsFor(term: number | null): number {
  const t = term ?? 1;
  return t >= 4 ? 6 : t >= 2 ? 5 : 4;
}

function firstFree(used: Set<number>): number | null {
  for (let s = 0; s < 10; s++) if (!used.has(s)) return s;
  return null;
}

function takeVacated(map: Map<string, UnitPos>, name: string): UnitPos | null {
  const u = map.get(name);
  if (u) map.delete(name);
  return u ?? null;
}

/** 与 equipsOf 一一对应的**全名**（图标文件名就是全名） */
function equipNamesOf(c: RosterChar, items: Map<number, RosterItem>, data: ChessData): string[] {
  return c.equips.map((e) => {
    const it = items.get(e);
    return it ? chessName(data, it.chess) : `#${e}`;
  });
}

function equipsOf(c: RosterChar, items: Map<number, RosterItem>, data: ChessData): string[] {
  return c.equips.map((e) => {
    const it = items.get(e);
    if (!it) return `#${e}`;
    return shortName(chessName(data, it.chess)) + (isGolden(data, it.chess) ? '★' : '');
  });
}

function viewSig(s: ViewState): string {
  return [
    s.board.map((u) => `${u.id}:${u.x}:${u.y}:${u.d}`).sort().join(','),
    s.bench.map((u) => `${u.slot}:${u.id}`).sort().join(','),
    s.beq.map((u) => `${u.slot}:${u.id}`).sort().join(','),
  ].join('|');
}

function structSig(s: ViewState): string {
  return [
    s.board.map((u) => `${u.id}:${u.x}:${u.y}`).sort().join(','),
    s.bench.map((u) => `${u.slot}:${u.id}`).sort().join(','),
    s.beq.map((u) => `${u.slot}:${u.id}`).sort().join(','),
    covenantSig(s),
  ].join('|');
}

function covenantSig(s: ViewState): string {
  return s.covenants.map((c) => `${c.id}:${c.count}:${+c.active}:${c.stackCount ?? '?'}:${c.source}`).join('|');
}

function summarizeLayout(units: UnitPos[]): string {
  const onBoard = units.filter((u) => u.f === 0 && u.x >= 1 && u.y >= 1).length;
  const bench = units.filter((u) => u.f === 0 && u.x < 1).length;
  const eq = units.filter((u) => u.f === 1).length;
  return `场上 ${onBoard} · 备战席 ${bench} · 装备行 ${eq}`;
}

function findShopDiff(prevCells: ShopCell[], offers: Offer[], resolveName: (chess: number) => string): string {
  const prev = new Map(prevCells.map((c) => [c.i, c]));
  const parts: string[] = [];
  for (const o of offers) {
    const p = prev.get(o.index);
    const name = resolveName(o.chess);
    if (!p) parts.push(`货架@${o.index} +${name}(${o.price}金)`);
    else if (p.n !== name || p.p !== o.price) parts.push(`货架@${o.index} ${p.n}→${name}`);
  }
  return parts.slice(0, 3).join('；');
}
