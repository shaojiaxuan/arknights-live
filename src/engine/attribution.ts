/**
 * 盟约层数归因引擎（本机视角）：
 *  - 通道 1（协议精确）：R1–R13 战斗内 c2s:339（直接带精确干员 entityId + isTemp + bondId + delta）；
 *  - 通道 2（协议精确）：休整期原子操作回执（317 买/合 → 354、315 刷新 → 306、323 身份牌 → 354、376 主动指令 → 354、332 盟誓）；
 *  - 通道 3（规则推演 + diff 守恒校验）：休整期开始 / 休整期结束 / 战后服务端结算（数据驱动自 attribution-rules.json）；
 *  - 通道 4（R14–R15 Boss 战）：按战中累计值展示，后续盟约表校准；仅标「Boss 战叠层」并附候选干员。
 *
 * 严格守恒不变量：对每个盟约始终满足 baseline + sum(sources.stacks) === total，
 * 任何规则未覆盖的差额都会如实记入 residual，绝不虚构归因。
 */

import type { BondState, BondTable } from './bonds';
import { AttributionRulesData, ChessData, GarrisonRule, ResolvedUnitIdentity, chessName, chessTier, goldenChessId, isGolden, unitBaseBonds } from './chess';

export type AttributionSourceKind =
  | 'char'
  | 'item'
  | 'bond'
  | 'band'
  | 'allybuff'
  | 'boss'
  | 'residual';

export type AttributionConfidence = 'exact' | 'verified' | 'boss' | 'residual';

export type AttributionChannel =
  | 'battle'
  | 'gain'
  | 'refresh'
  | 'prep_start'
  | 'prep_fin'
  | 'battle_fin'
  | 'equip'
  | 'command'
  | 'allybuff'
  | 'boss'
  | 'residual';

export interface AttributionEntry {
  key: string;
  kind: AttributionSourceKind;
  name: string;
  av?: string;
  stacks: number;
  confidence: AttributionConfidence;
  channels: Partial<Record<AttributionChannel, number>>;
  note?: string;
}

export interface BondAttributionView {
  bondId: string;
  identifier: number;
  name: string;
  total: number;
  baseline: number;
  tracked: number;
  roundDelta: number;
  /** 上一回合最终累计叠层增量（切入新回合时保留，方便与本回合对照）。 */
  prevRoundDelta?: number;
  /** R1–R13 战斗进行中（尚未收到战后 302 结账前）由 c2s:339 实时累计的本场新增永久叠层，结账后归零。 */
  liveBattleDelta?: number;
  /** R1–R13 战斗进行中由 c2s:339 实时累计的临时叠层（若有）。 */
  liveBattleTempDelta?: number;
  verifiedStacks: number;
  bossStacks: number;
  residualStacks: number;
  sources: AttributionEntry[];
  roundSources: AttributionEntry[];
}

export interface AttributionRoundPoint {
  round: number;
  totals: Record<string, number>;
}

export interface LiveBattleUnitStack {
  uid: number;
  chess: number;
  name: string;
  av?: string;
  golden: boolean;
  stacks: number;
  tempStacks: number;
  bonds: Array<{ bondId: string; name: string; stacks: number }>;
}

export interface AttributionSummaryView {
  liveBattleUnits?: LiveBattleUnitStack[];
  hasBaseline: boolean;
  totalTracked: number;
  totalVerified: number;
  totalBoss: number;
  totalResidual: number;
  /** 上一回合编号（R2 起存在，用于与本回合叠层并排对照）。 */
  prevRound?: number | null;
  bonds: BondAttributionView[];
  /** 按回合递增记录各盟约累计层数（供 A3 成长曲线图绘制） */
  roundHistory?: AttributionRoundPoint[];
}

export interface PredictedLayerGain {
  bondId: string;
  identifier: number;
  name: string;
  layers: number;
  sources: Array<{ name: string; layers: number }>;
  randomSources?: string[];
}

export interface PredictedLayersView {
  /** 下回合休整期进入时预计叠层（SERVER_PREP_START：寒檀/青枳/空弦/铃兰等） */
  prepStart: PredictedLayerGain[];
  /** 本回合休整期结束时预计叠层（SERVER_PREP_FIN：助力/卫戍推荐信/夏栎/星源/塞雷娅/刷店/消费等） */
  prepEnd: PredictedLayerGain[];
}

/** 供归因推演使用的标准化干员快照（含棋盘坐标/朝向与装备棋子号）。 */
export interface AttrUnitSnap {
  id: number;
  chess: number;
  name: string;
  av: string;
  lv: number;
  golden: boolean;
  equipChesses: number[];
  /** 基础棋子键（精锐归一化到 `_a`），供替补干员隔离来源与递增计数器 */
  baseKey?: string;
  /** 若为预备/补位干员，记录被替换的原干员名 */
  standInFor?: string;
  x?: number;
  y?: number;
  dn?: number;
}

export interface AttrRosterSnap {
  board: AttrUnitSnap[];
  bench: AttrUnitSnap[];
  /** 备战席/未穿戴道具：entityId -> chess */
  itemChesses: Map<number, number>;
}

export interface Battle339Entry {
  isTemp: number;
  bondId: number;
  delta: number;
  total: number;
}

export interface Battle339Packet {
  entityId: number;
  seq: number;
  entries: Battle339Entry[];
}

/** 解析 c2s:339（战斗内盟约层数上报）：[u32 entityId][u16 seq][u16 count] + count × [u8 isTemp][u8 bondId][u16 delta][u16 total]。 */
export function parseBattle339(payload: Buffer): Battle339Packet | null {
  if (payload.length < 8) return null;
  const entityId = payload.readUInt32BE(0);
  const seq = payload.readUInt16BE(4);
  const count = payload.readUInt16BE(6);
  if (count === 0 || payload.length !== 8 + count * 6) return null;
  const entries: Battle339Entry[] = [];
  for (let i = 0; i < count; i++) {
    const off = 8 + i * 6;
    entries.push({
      isTemp: payload[off],
      bondId: payload[off + 1],
      delta: payload.readUInt16BE(off + 2),
      total: payload.readUInt16BE(off + 4),
    });
  }
  return { entityId, seq, entries };
}

interface PendingAction {
  msg: number;
  at: number;
  targetEntityId?: number;
  itemEntityId?: number;
  itemChess?: number;
  buyChess?: number;
  soldUnit?: AttrUnitSnap;
}

interface PredictedHit {
  key: string;
  kind: AttributionSourceKind;
  name: string;
  av?: string;
  channel: AttributionChannel;
  amount: number;
  randomTarget?: boolean;
  /** 可选上限（用于依赖战后存活人数等不固定量：minAmount..maxAmount） */
  minAmount?: number;
  step?: number;
  /** 若该预测带多个可选盟约（例如同层数并列最高），可作为候选 */
  note?: string;
}

interface InternalSourceAcc {
  key: string;
  kind: AttributionSourceKind;
  name: string;
  av?: string;
  stacks: number;
  confidence: AttributionConfidence;
  channels: Partial<Record<AttributionChannel, number>>;
  notes: Set<string>;
}

interface InternalBondAcc {
  bondId: string;
  identifier: number;
  name: string;
  baseline: number;
  total: number;
  sources: Map<string, InternalSourceAcc>;
  roundSources: Map<string, InternalSourceAcc>;
  roundDelta: number;
  prevRoundDelta: number;
}

interface BattleGrantSlot {
  owner: AttrUnitSnap;
  isGrant: boolean;
  key: string;
  step: number;
  capPerBond: number;
  bonds: Set<number>;
  anySingleBond: boolean;
  used: Map<number, number>;
  lastAt: number;
  lastSeq: number;
}

/** 方向向量：x=6 在上、x=2 在下；y=2 在左、y=10 在右；dn: 0=上 1=右 2=下 3=左。 */
const DIR_VEC: Record<number, [number, number]> = {
  0: [1, 0],
  1: [0, 1],
  2: [-1, 0],
  3: [0, -1],
};

function splitBonds(raw: string | number | undefined): string[] {
  if (typeof raw !== 'string' || !raw) return [];
  return raw.split(',').map((s) => s.trim()).filter(Boolean);
}

function confRank(c: AttributionConfidence): number {
  switch (c) {
    case 'exact': return 3;
    case 'verified': return 2;
    case 'boss': return 1;
    case 'residual': return 0;
  }
}

export class CovenantAttributor {
  private data: ChessData;
  private bondByIdentifier = new Map<number, { bondId: string; name: string; stack: boolean }>();
  private initialized = false;
  private hasBaseline = false;
  private currentRound = 0;
  private prevRound: number | null = null;

  /** bondIdentifier -> 上一次服务端权威快照行 */
  private prevRows = new Map<number, BondState>();
  /** bondIdentifier -> 归因总账 */
  private acc = new Map<number, InternalBondAcc>();
  /** round -> { bondId: cumulativeTotal }（供成长折线图绘制） */
  private roundTotals = new Map<number, Record<string, number>>();

  /** 已知本机干员实体的历史档案（含已合并/离场干员，保证 c2s:339 与卖出事件能查到名字与头像） */
  private ownEntityDir = new Map<number, AttrUnitSnap>();
  /** 上一次同步时的本机阵容快照（用于 354/306/302 diff 找新获得/升级/消耗实体） */
  private prevRoster: AttrRosterSnap | null = null;
  /** 最近一次已知的本机金币，用于累计本回合消费资金 */
  private prevGold: number | null = null;
  /** 最近一次本机商店等级（调度中心等级） */
  private currentTerm = 1;
  /** 本机当前策略指令 ID（如 aceffect_band_90） */
  private currentCommandId: string | null = null;

  /** 本回合休整期过程统计（供 SERVER_PREP_FIN 规则引擎使用） */
  private roundRefreshCount = 0;
  private roundGainCharCount = 0;
  private roundCoinSpent = 0;
  /** 本回合已见过的干员 entityId 集合（用于准确计入本回合获得干员次数） */
  private knownCharIds = new Set<number>();
  /** 递增型获得时特质计数器（如角峰 SERVER_ADD_BOND_UPGRADE_LAYER）：chessBaseKey -> 已触发次数 */
  private upgradeLayerTriggers = new Map<string, number>();

  /** 最近一次 c2s 休整期主动操作（等待紧随的 354 / 306） */
  private pendingAction: PendingAction | null = null;
  /** 本回合使用「强制休整」等额外触发休整期结束特质的目标记录 */
  private roundExtraPrepFin: Array<{ entityId: number; bandName: string }> = [];
  /** 本回合使用「正直教官」(aceffect_band_87) 增加战中叠层上限的目标实体列表 */
  private roundCmdCapTargets: number[] = [];
  /** 本回合使用「全场聚焦」(aceffect_band_102) 战中临时精锐的目标实体集合 */
  private roundTmpGoldenTargets = new Set<number>();
  /** 待结算的团队盟誓（由 s2c:332 决策记录入队） */
  private pendingAllyBuffs: Array<{ id: string; name: string; bonds: string[]; count: number }> = [];

  /** 战斗窗口状态 */
  private inBattle = false;
  private battleRound = 0;
  private battleBoardSnap: AttrUnitSnap[] = [];
  private battleBenchSnap: AttrUnitSnap[] = [];
  private battleActiveBonds = new Set<string>();
  private battleCommandId: string | null = null;
  /** 本场战斗是否已经在 waiting -> assist 的 302 里结过账（避免 assist -> next prep 重复归因战斗层数） */
  private battleSettledInAssist = false;
  /** 本回合是否已经进入正式休整并结算过 SERVER_PREP_START（避免同回合 code=3 重连重复触发） */
  private prepStartSettledRound = 0;
  // 只在展示时覆盖已确认的账本，下一张表仍从原表做差，避免双计。
  private bossPreview = new Map<number, InternalBondAcc>();
  /** 本场战斗收到的本机 c2s:339 固定叠层：bondIdentifier -> sourceKey -> { name, av, note, delta } */
  private battle339Fixed = new Map<number, Map<string, { name: string; av?: string; note?: string; delta: number }>>();
  /** 本场战斗收到的本机临时叠层总额：bondIdentifier -> totalTempDelta */
  private battleTemp = new Map<number, number>();
  /** 本场战斗内 c2s:339 是否收到过任何包（额外核验用） */
  private battle339Count = 0;
  private liveUnitsActive = false;
  private battle339ByUnit = new Map<number, Omit<LiveBattleUnitStack, 'bonds'> & { bonds: Map<number, number> }>();
  /** 战中授予特质拆分路由：受授干员 entityId -> 该干员身上的有序特质槽（自身槽在前，华法琳/荒芜拉普兰德★授予槽在后） */
  private battleGrantRouting = new Map<number, { carrier: AttrUnitSnap; slots: BattleGrantSlot[] }>();

  private unitResolver?: (chess: number) => ResolvedUnitIdentity;

  constructor(data: ChessData, unitResolver?: (chess: number) => ResolvedUnitIdentity) {
    this.data = data;
    this.unitResolver = unitResolver;
    this.rebuildBondIndex();
  }

  setData(data: ChessData): void {
    this.data = data;
    this.rebuildBondIndex();
  }

  setUnitResolver(unitResolver?: (chess: number) => ResolvedUnitIdentity): void {
    this.unitResolver = unitResolver;
  }

  private charSourceKey(unit: Pick<AttrUnitSnap, 'chess' | 'name' | 'baseKey' | 'standInFor'>): string {
    return unit.standInFor ? `char:${unit.baseKey || unit.chess}` : `char:${unit.name}`;
  }

  private charSourceNote(unit: Pick<AttrUnitSnap, 'standInFor'>): string | undefined {
    return unit.standInFor ? `替补·${unit.standInFor}` : undefined;
  }

  reset(): void {
    this.initialized = false;
    this.hasBaseline = false;
    this.currentRound = 0;
    this.prevRound = null;
    this.prevRows.clear();
    this.bossPreview.clear();
    this.acc.clear();
    this.roundTotals.clear();
    this.ownEntityDir.clear();
    this.prevRoster = null;
    this.prevGold = null;
    this.currentTerm = 1;
    this.currentCommandId = null;
    this.roundRefreshCount = 0;
    this.roundGainCharCount = 0;
    this.roundCoinSpent = 0;
    this.knownCharIds.clear();
    this.upgradeLayerTriggers.clear();
    this.pendingAction = null;
    this.roundExtraPrepFin = [];
    this.roundCmdCapTargets = [];
    this.roundTmpGoldenTargets.clear();
    this.pendingAllyBuffs = [];
    this.inBattle = false;
    this.battleRound = 0;
    this.battleBoardSnap = [];
    this.battleBenchSnap = [];
    this.battleActiveBonds.clear();
    this.battleCommandId = null;
    this.battleSettledInAssist = false;
    this.prepStartSettledRound = 0;
    this.finishLiveUnits();
    this.battleGrantRouting.clear();
    this.battle339Fixed.clear();
    this.battleTemp.clear();
    this.battle339Count = 0;
  }

  private rebuildBondIndex(): void {
    this.bondByIdentifier.clear();
    for (const [bondId, def] of this.data.bonds) {
      this.bondByIdentifier.set(def.identifier, { bondId, name: def.name, stack: def.stack });
    }
  }

  private get rules(): AttributionRulesData | null {
    return this.data.attributionRules;
  }

  /** 新回合休整开始时保留上回合叠层结果，并清空本回合计数器与回合来源明细。 */
  onRoundStart(round: number): void {
    if (round === this.currentRound) return;
    this.bossPreview.clear();
    const rollingForward = this.currentRound >= 1 && round > this.currentRound;
    if (rollingForward) {
      this.prevRound = this.currentRound;
    }
    this.currentRound = round;
    this.roundRefreshCount = 0;
    this.roundGainCharCount = 0;
    this.roundCoinSpent = 0;
    this.pendingAction = null;
    this.roundExtraPrepFin = [];
    this.roundCmdCapTargets = [];
    this.roundTmpGoldenTargets.clear();
    for (const b of this.acc.values()) {
      if (rollingForward) b.prevRoundDelta = b.roundDelta;
      b.roundDelta = 0;
      b.roundSources.clear();
    }
  }

  /** 记录本机当前商店等级与策略指令 ID。 */
  onMetaUpdate(term: number | null, gold: number | null, commandId: string | null): void {
    if (typeof term === 'number' && term > 0) this.currentTerm = term;
    if (commandId) this.currentCommandId = commandId;
    if (typeof gold === 'number' && gold >= 0) {
      if (this.prevGold !== null && gold < this.prevGold && !this.inBattle) {
        this.roundCoinSpent += this.prevGold - gold;
      }
      this.prevGold = gold;
    }
  }

  /** 同局断线重连时清空可能未收到回执的旧操作，避免误命中重连后的 306。 */
  onReconnect(): void {
    this.pendingAction = null;
  }

  /** 记录本机发起的 c2s 休整期操作。 */
  onClientAction(msg: number, at: number, detail?: Partial<PendingAction>): void {
    if (msg === 315) {
      this.roundRefreshCount++;
    } else if (msg === 376 && detail?.targetEntityId && this.currentCommandId) {
      if (this.currentCommandId === 'aceffect_band_87') {
        this.roundCmdCapTargets.push(detail.targetEntityId);
      } else if (this.currentCommandId === 'aceffect_band_102') {
        this.roundTmpGoldenTargets.add(detail.targetEntityId);
      }
      const bandRule = this.rules?.bands[this.currentCommandId];
      if (bandRule?.timing === 'extra_prep_fin') {
        this.roundExtraPrepFin.push({ entityId: detail.targetEntityId, bandName: bandRule.name });
      }
    }
    this.pendingAction = { msg, at, ...detail };
  }

  /** 记录 s2c:332 决策选中的团队盟誓（全队加层）。 */
  onDecisionPick(effectId: string): void {
    const buff = this.rules?.allyBuffs[effectId];
    if (!buff) return;
    this.pendingAllyBuffs.push({ id: effectId, ...buff });
  }

  /** 更新本机已知干员档案并累计本回合新获得干员数。 */
  onOwnRoster(snap: AttrRosterSnap, isInitialOrSync = false): void {
    const allUnits = [...snap.board, ...snap.bench];
    let newlySeen = 0;
    for (const u of allUnits) {
      const prev = this.ownEntityDir.get(u.id);
      if (!prev) {
        if (!this.knownCharIds.has(u.id)) {
          this.knownCharIds.add(u.id);
          newlySeen++;
        }
      }
      this.ownEntityDir.set(u.id, u);
    }
    // 仅在休整期、非初始首帧时，将新出现的实体计入本回合获得干员数（注：3 合 1 精锐也会产生 1 个新 entityId，实测会在 Step 4 校准）
    if (!isInitialOrSync && !this.inBattle && this.prevRoster !== null && newlySeen > 0) {
      this.roundGainCharCount += newlySeen;
    }
    this.prevRoster = snap;
  }

  /** Boss 上报只有席位、盟约、临时标志、增量和叠后累计，没有干员实体。 */
  onBossLayers(round: number, seat: number, params: number[]): boolean {
    if (!this.inBattle || round < 14 || round !== this.battleRound || round !== this.currentRound) return false;
    const [owner, id, temp, delta, total] = params;
    if (params.length !== 5 || owner !== seat || delta <= 0 || total < delta ||
        !this.bondByIdentifier.get(id)?.stack) return false;
    if (temp === 1) {
      if (total <= (this.battleTemp.get(id) ?? 0)) return false;
      this.battleTemp.set(id, total);
      return true;
    }
    if (temp !== 0) return false;
    const pending = this.bossPreview.get(id);
    const current = pending ?? this.ensureBondAcc(id);
    if (total <= current.total) return false;
    // 首次写入复制该盟约，保留已确认的来源和开战底数。累计值可跨过丢包并忽略重复上报。
    const preview = pending ?? structuredClone(current);
    this.recordBoss(preview, total - preview.total);
    preview.total = total;
    this.bossPreview.set(id, preview);
    return true;
  }

  bossStackCount(id: number): number | undefined {
    return this.bossPreview.get(id)?.total;
  }

  private recordBoss(bond: InternalBondAcc, stacks: number): void {
    const candidates = this.findBossCandidates(bond.bondId, this.battleBoardSnap);
    const note = candidates.length
      ? `R${this.battleRound} 候选：${candidates.join('、')}`
      : `R${this.battleRound} Boss 战`;
    const entry = {
      key: 'boss:Boss战叠层', kind: 'boss', name: 'Boss 战叠层',
      channel: 'boss', confidence: 'boss', stacks, note,
    } as const;
    this.record(bond, entry);
  }

  /** 接收 c2s:339（R1–R13 战斗内实时层数上报）。返回本次是否有本机有效新增层数。 */
  onBattle339(payload: Buffer, at = 0): boolean {
    const pkt = parseBattle339(payload);
    if (!pkt) return false;
    // 仅记录本机干员实体（ownEntityDir 只收录本机干员）
    const unit = this.ownEntityDir.get(pkt.entityId);
    if (!unit) return false;
    this.battle339Count++;

    const permEntries: Battle339Entry[] = [];
    const tempEntries: Battle339Entry[] = [];
    for (const e of pkt.entries) {
      if (e.delta <= 0) continue;
      if (e.isTemp) {
        tempEntries.push(e);
      } else {
        const bondInfo = this.bondByIdentifier.get(e.bondId);
        if (bondInfo && !bondInfo.stack) continue;
        permEntries.push(e);
      }
    }
    if (!permEntries.length && !tempEntries.length) return false;

    const addLive = (owner: AttrUnitSnap, e: Battle339Entry) => {
      if (!this.inBattle || this.battleSettledInAssist || !this.liveUnitsActive) return;
      let live = this.battle339ByUnit.get(owner.id);
      if (!live) {
        live = {
          uid: owner.id,
          chess: owner.chess,
          name: owner.name,
          av: owner.av,
          golden: owner.golden,
          stacks: 0,
          tempStacks: 0,
          bonds: new Map(),
        };
        this.battle339ByUnit.set(owner.id, live);
      }
      if (e.isTemp) live.tempStacks += e.delta;
      else {
        live.stacks += e.delta;
        live.bonds.set(e.bondId, (live.bonds.get(e.bondId) ?? 0) + e.delta);
      }
    };

    if (permEntries.length) {
      const permOwner = this.resolveBattle339Owner(unit, permEntries, pkt.seq, at);
      const srcKey = this.charSourceKey(permOwner);
      const srcNote = this.charSourceNote(permOwner);
      for (const e of permEntries) {
        addLive(permOwner, e);
        let bySrc = this.battle339Fixed.get(e.bondId);
        if (!bySrc) {
          bySrc = new Map();
          this.battle339Fixed.set(e.bondId, bySrc);
        }
        const cur = bySrc.get(srcKey);
        if (cur) cur.delta += e.delta;
        else bySrc.set(srcKey, { name: permOwner.name, av: permOwner.av || undefined, note: srcNote, delta: e.delta });
      }
    }

    for (const e of tempEntries) {
      addLive(unit, e);
      this.battleTemp.set(e.bondId, (this.battleTemp.get(e.bondId) ?? 0) + e.delta);
    }

    return true;
  }

  /**
   * 消费一次本机权威盟约表同步（354 / 306 / 302 / 379），计算 diff 并归因。
   * 重要调用时序：应在更新当前回合与同步最新阵容之前/配合传入前后阵容快照。
   */
  onBondSync(opts: {
    source: '354' | '306' | '302' | '379';
    table: BondTable;
    round: number;
    isNewRound?: boolean;
    prevPhase: string;
    nextPhase: string;
    phaseCode?: number;
    prevRoster: AttrRosterSnap | null;
    nextRoster: AttrRosterSnap | null;
  }): void {
    const { source, table, round, isNewRound, prevPhase, nextPhase, phaseCode, prevRoster, nextRoster } = opts;

    // 首次见到权威盟约表：记录 baseline（完整从 R1 开局则全部为 0；中途抓包则记下已有底数）
    if (!this.initialized) {
      this.initialized = true;
      if (round > 0) this.currentRound = round;
      if (source === '302' && nextPhase === 'prep' && phaseCode === 3 && round > 0) {
        this.prepStartSettledRound = round;
      }
      for (const row of table.rows) {
        this.prevRows.set(row.identifier, row);
        if (row.stackCount > 0) {
          this.hasBaseline = true;
          const acc = this.ensureBondAcc(row.identifier);
          acc.baseline = row.stackCount;
          acc.total = row.stackCount;
        }
      }
      if (nextRoster) this.onOwnRoster(nextRoster, true);
      if (nextPhase === 'battle') {
        this.enterBattle(round, nextRoster ?? prevRoster, table);
      }
      this.recordRoundTotals(round || this.currentRound);
      return;
    }

    // 计算相对上一次权威表的层数增量
    const diffs = new Map<number, number>();
    const prevRowsCopy = new Map(this.prevRows);
    const nextRowsMap = new Map<number, BondState>();
    for (const row of table.rows) {
      nextRowsMap.set(row.identifier, row);
      const prev = this.prevRows.get(row.identifier);
      const prevVal = prev?.stackCount ?? 0;
      const d = row.stackCount - prevVal;
      if (d > 0) {
        diffs.set(row.identifier, d);
      } else if (d < 0) {
        // 极罕见的回退（不应在正常对局发生），同步 total 防账目漂移
        const acc = this.acc.get(row.identifier);
        if (acc) acc.total = row.stackCount;
      }
      this.prevRows.set(row.identifier, row);
    }

    const alreadyInThisBattle = this.inBattle && this.battleRound === round;
    const leavingOldBattle = source === '302' && this.inBattle && round > this.battleRound;
    const isConsecutiveNextRound = leavingOldBattle && round === this.battleRound + 1;
    // 掉线期间可能错过整个休整，重连后从上一场战斗直接同步到下一场：先结清上一场，再按新回合开战。
    const enteringNextBattleFromBattle = isConsecutiveNextRound && nextPhase === 'battle';
    const enteringNextPrepFromBattle = isConsecutiveNextRound && nextPhase === 'prep';
    const enteringBattle =
      source === '302' && nextPhase === 'battle' && !alreadyInThisBattle
      && (prevPhase !== 'battle' || leavingOldBattle);
    // 正常同回合开战用休整期最后的阵容；跨回合错过休整时手里的阵容已过期，改用本包的。
    const battleRoster = isNewRound ? nextRoster ?? prevRoster : prevRoster ?? nextRoster;
    const enteringAssistFromBattle =
      source === '302' && this.inBattle && round === this.battleRound && !this.battleSettledInAssist && nextPhase === 'assist';
    const enteringNextPrepAfterAssist =
      source === '302' && !this.inBattle && prevPhase === 'assist' && nextPhase === 'prep';
    // 决策弹窗（code=2, prep）结束后进入正式休整（code=3, prep）时触发本回合 SERVER_PREP_START；
    // 同回合正式休整（code=3）中途重连不再二次触发，跨回合跳战也不误入。
    const decisionToFormalPrep =
      source === '302' && !this.inBattle && !isNewRound && prevPhase === 'prep' && nextPhase === 'prep'
      && this.prepStartSettledRound !== round
      && (phaseCode == null || phaseCode === 3);
    const skippingRoundsWithoutOldBattle =
      source === '302' && !leavingOldBattle && Boolean(isNewRound) && !enteringNextPrepAfterAssist;

    if (diffs.size > 0) {
      if (this.inBattle && this.battleRound >= 14 && round === this.battleRound &&
          (nextPhase === 'battle' || nextPhase === 'result')) {
        // 同轮重连或结算补表，按开战以来已确认的底数重新结账。
        this.attributeBattleSettlement(diffs, prevRowsCopy, nextRowsMap, false, null, prevRoster, nextRoster);
      } else if (source === '354') {
        this.attribute354(diffs, prevRowsCopy, nextRowsMap, prevRoster, nextRoster);
      } else if (source === '306') {
        if (isNewRound) this.onRoundStart(round);
        this.attribute306(diffs, prevRowsCopy, nextRowsMap, prevRoster, nextRoster);
      } else if (skippingRoundsWithoutOldBattle) {
        // 休整期断线跳过整场战斗直达后续回合（prep/battle 等）：不走 prep_start / 弹性 prep_fin / 跨回合 gain，诚实落残差
        this.onRoundStart(round);
        const remaining = new Map(diffs);
        this.flushResidual(remaining, '跨回合断线校验差额');
      } else if (enteringBattle && !leavingOldBattle) {
        this.attributePrepFin(diffs, prevRowsCopy, nextRowsMap, battleRoster);
      } else if (enteringAssistFromBattle) {
        // 协防前落账：仅含本回合战斗 + SERVER_BATTLE_FIN（不含下回合 SERVER_PREP_START）
        this.attributeBattleSettlement(diffs, prevRowsCopy, nextRowsMap, false, null, prevRoster, nextRoster);
        this.battleSettledInAssist = true;
      } else if (enteringNextPrepFromBattle) {
        // 跨回合进入休整：若未在 assist 结过账则先结上回合战斗，再切新回合，再结下回合休整开始
        if (!this.battleSettledInAssist) {
          this.attributeBattleSettlement(diffs, prevRowsCopy, nextRowsMap, true, round, prevRoster, nextRoster);
        } else {
          if (isNewRound) this.onRoundStart(round);
          this.attributePrepStartOnly(diffs, prevRowsCopy, nextRowsMap, prevRoster, nextRoster);
        }
        this.exitBattle();
      } else if (enteringNextBattleFromBattle) {
        // 连续跨休整从上一场战斗/协防直入下一场战斗：先结上一场（同时预留新回合 prep_start + prep_fin），再结新回合两段休整
        if (!this.battleSettledInAssist) {
          this.attributeBattleSettlement(diffs, prevRowsCopy, nextRowsMap, true, round, prevRoster, nextRoster, battleRoster);
        } else {
          if (isNewRound) this.onRoundStart(round);
          const remaining = new Map(diffs);
          const activeBonds = this.battleActiveBonds.size ? this.battleActiveBonds : this.getActiveBondIds(nextRowsMap);
          const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);
          const gainMult = this.getInvestGainMultiplier(prevRowsCopy, invAllyBonus);
          this.applyPrepStartAndGifts(remaining, activeBonds, prevRoster, nextRoster, gainMult);
          if (this.hasRemaining(remaining)) {
            const beforePf = this.buildRowsBeforeRemaining(nextRowsMap, remaining);
            this.applyPrepFin(remaining, beforePf, nextRowsMap, battleRoster, false, null);
          }
          this.flushResidual(remaining, '跨休整重连校验差额');
        }
        this.exitBattle();
      } else if (leavingOldBattle) {
        // 跳过 >= 1 场完整战斗或跨回合落入 waiting/assist/result：仅落已确知的 339，再退出旧战斗并诚实落残差
        this.settleAbandonedBattle(diffs, round);
        this.exitBattle();
      } else if (enteringNextPrepAfterAssist || decisionToFormalPrep) {
        if (isNewRound) this.onRoundStart(round);
        this.attributePrepStartOnly(diffs, prevRowsCopy, nextRowsMap, prevRoster, nextRoster);
      } else {
        if (isNewRound) this.onRoundStart(round);
        this.attributeGenericSync(diffs, prevRowsCopy, nextRowsMap, prevRoster, nextRoster);
      }
    } else {
      if (isNewRound) this.onRoundStart(round);
      if (enteringAssistFromBattle) this.battleSettledInAssist = true;
      if (leavingOldBattle) this.exitBattle();
    }

    if (source === '302' && nextPhase === 'prep' && round > 0 && phaseCode === 3) {
      this.prepStartSettledRound = round;
    }

    this.bossPreview.clear();
    // 更新最新 total（确保与服务端表完全一致）
    for (const row of table.rows) {
      const acc = this.acc.get(row.identifier);
      if (acc) acc.total = row.stackCount;
    }
    this.recordRoundTotals(round || this.currentRound);

    if (nextRoster) this.onOwnRoster(nextRoster, enteringBattle);

    if (enteringBattle) {
      this.enterBattle(round, battleRoster, table);
    }

    // 消耗单次 pendingAction
    if (source === '354' || (source === '306' && (this.pendingAction?.msg === 315 || this.pendingAction?.msg === 323 || this.pendingAction?.msg === 376))) {
      this.pendingAction = null;
    }
  }

  private recordRoundTotals(round: number): void {
    if (!(round >= 1)) return;
    const snap: Record<string, number> = {};
    for (const acc of this.acc.values()) {
      if (acc.total > 0) snap[acc.bondId] = acc.total;
    }
    this.roundTotals.set(round, snap);
  }

  private enterBattle(round: number, roster: AttrRosterSnap | null, table: BondTable): void {
    this.inBattle = true;
    this.battleRound = round;
    this.battleSettledInAssist = false;
    this.battle339ByUnit.clear();
    this.liveUnitsActive = round >= 1 && round <= 13;
    this.battle339Fixed.clear();
    this.battleTemp.clear();
    this.battle339Count = 0;
    this.battleBoardSnap = roster ? roster.board.map((u) => ({ ...u, equipChesses: [...u.equipChesses] })) : [];
    this.battleBenchSnap = roster ? roster.bench.map((u) => ({ ...u, equipChesses: [...u.equipChesses] })) : [];
    this.battleActiveBonds = new Set<string>();
    for (const row of table.rows) {
      if (row.active) {
        const info = this.bondByIdentifier.get(row.identifier);
        if (info) this.battleActiveBonds.add(info.bondId);
      }
    }
    this.battleCommandId = this.currentCommandId;
    this.buildBattleGrantRouting();
  }

  /** 本机先打完，协防同步可能没有本机盟约表。仅结束实时展示，保留结账计数。 */
  finishLiveUnits(): void {
    if (this.battleRound >= 14) this.battleTemp.clear();
    this.liveUnitsActive = false;
    this.battle339ByUnit.clear();
  }

  private exitBattle(): void {
    this.inBattle = false;
    this.battleSettledInAssist = false;
    this.finishLiveUnits();
    this.battleGrantRouting.clear();
    this.battle339Fixed.clear();
    this.battleTemp.clear();
    this.battle339Count = 0;
  }

  /**
   * 为本场战斗中携带「授予型战中叠层特质」（华法琳/华法琳★授予身前一格、荒芜拉普兰德★授予全体叙拉古）的受授干员
   * 构建实时 c2s:339 拆分路由表：客户端始终把授予特质上报在受授干员 entityId 下，本表结合站位、盟约集合、步长、
   * 上限余量与同帧触发序把授予层数准确还原回授予干员。
   */
  private buildBattleGrantRouting(): void {
    this.battleGrantRouting.clear();
    const rules = this.rules;
    const board = this.battleBoardSnap;
    if (!rules || !board.length || this.battleRound < 1 || this.battleRound > 13) return;

    const effChess = (u: AttrUnitSnap): number =>
      this.roundTmpGoldenTargets.has(u.id) ? goldenChessId(this.data, u.chess) : u.chess;

    // 1) 阿米娅 / 魔王 每次触发额外层数（不计入基准上限）
    const extraByUid = new Map<number, number>();
    for (const u of board) {
      for (const g of this.getGarrisons(effChess(u))) {
        if (g.eventType !== 'IN_BATTLE') continue;
        const giveId = g.bb.give_garrison_id ?? g.bb.give_garrion_id;
        if (giveId) {
          const g2 = rules.garrisons[String(giveId)];
          if (g2?.bb.key === 'act3autochess_gar_effect_ex_bond_cnt') {
            const front = this.findNeighbor(board, u, 'front', 1);
            if (front) extraByUid.set(front.id, (extraByUid.get(front.id) ?? 0) + Number(g2.bb.extra_cnt ?? 0));
          }
        }
        if (g.bb.key === 'act1autochess_gar_event_addition_cnt') {
          const front = this.findNeighbor(board, u, 'front', 1);
          if (front) extraByUid.set(front.id, (extraByUid.get(front.id) ?? 0) + Number(g.bb.extra_cnt ?? 0));
        }
      }
    }

    // 2) 计算受授/自身特质单盟约有效上限（正直教官 + 薇薇安娜 + Mon3tr + 凛御银灰 + 阿米娅额外层）
    const calcCap = (target: AttrUnitSnap, baseCap: number, baseStep: number): number => {
      if (!(baseCap > 0)) return Infinity;
      let factorSum = 0;
      let addSum = 0;
      for (const tid of this.roundCmdCapTargets) {
        if (tid === target.id) addSum += this.battleRound;
      }
      const tBonds = new Set(this.getUnitBonds(target));
      for (const src of board) {
        for (const g of this.getGarrisons(effChess(src))) {
          if (g.eventType !== 'IN_BATTLE' || g.bb.key !== 'act3autochess_gar_effect_bondstackmax') continue;
          const bb = g.bb;
          const inRange = Number(bb.use_global_range) === 1
            ? true
            : bb.range_id === 'x-4'
              ? (src.id !== target.id && src.x != null && src.y != null && target.x != null && target.y != null
                  && Math.abs(src.x - target.x) <= 1 && Math.abs(src.y - target.y) <= 1)
              : bb.range_id === '1-1'
                ? (src.id === target.id || this.findNeighbor(board, src, 'front', 1)?.id === target.id)
                : false;
          if (!inRange) continue;
          if (Number(bb.filter_bond_by_self) === 1) {
            if (src.id === target.id) continue;
            if (!this.getUnitBonds(src).some((b) => tBonds.has(b))) continue;
          }
          if (bb.filter_bond_ids) {
            const need = splitBonds(bb.filter_bond_ids);
            if (!need.some((b) => tBonds.has(b)) && !tBonds.has('maniShip')) continue;
          }
          if (bb.max_factor != null) factorSum += Number(bb.max_factor);
          if (bb.max_add != null) addSum += Number(bb.max_add);
        }
      }
      const cap = (factorSum ? Math.ceil(baseCap * (1 + factorSum) - 1e-9) : baseCap) + addSum;
      const extra = extraByUid.get(target.id) ?? 0;
      return extra > 0 && baseStep > 0 ? cap + Math.ceil(cap / baseStep) * extra : cap;
    };

    const resolveStep = (carrier: AttrUnitSnap, g: GarrisonRule): number => {
      const bb = g.bb;
      if (bb.bond_add_type === 'by_charcount_samerow') {
        const sameRow = carrier.x != null ? board.filter((o) => o.x === carrier.x).length : 1;
        return sameRow * Number(bb.bond_add_count_multi ?? bb.bond_add_count ?? 1);
      }
      if (bb.bond_add_type === 'by_charlevel') {
        return carrier.lv * Number(bb.bond_add_count ?? 1);
      }
      return Number(bb.bond_add_count ?? 0);
    };

    const resolveSlotBonds = (carrier: AttrUnitSnap, g: GarrisonRule): Set<number> => {
      const bt = String(g.bb.bond_type ?? '');
      let bondIds: string[] = [];
      if (bt === 'bond_self' || bt === 'bond_self_chess') {
        bondIds = this.getUnitBonds(carrier).filter((b) => this.battleActiveBonds.has(b));
      } else if (bt === 'bond_by_id') {
        bondIds = splitBonds(g.bb.bond_id).filter((b) => this.battleActiveBonds.has(b));
      } else if (bt === 'bond_allinrange') {
        const behind = this.findNeighbor(board, carrier, 'behind', 1);
        bondIds = behind ? this.getUnitBonds(behind).filter((b) => this.battleActiveBonds.has(b)) : [];
      }
      const out = new Set<number>();
      for (const b of bondIds) {
        const ident = this.getBondIdentifier(b);
        if (ident != null && this.bondByIdentifier.get(ident)?.stack) out.add(ident);
      }
      return out;
    };

    // 3) 收集全部战中授予特质（身前一格：华法琳；所有【X】：荒芜拉普兰德★）
    const grantsByCarrier = new Map<
      number,
      Array<{ granter: AttrUnitSnap; g2: GarrisonRule; giveId: string; isFrontGrant: boolean }>
    >();
    const addGrant = (target: AttrUnitSnap, granter: AttrUnitSnap, g2: GarrisonRule, giveId: string, isFrontGrant: boolean) => {
      let arr = grantsByCarrier.get(target.id);
      if (!arr) {
        arr = [];
        grantsByCarrier.set(target.id, arr);
      }
      arr.push({ granter, g2, giveId, isFrontGrant });
    };
    for (const u of board) {
      for (const g of this.getGarrisons(effChess(u))) {
        if (g.eventType !== 'IN_BATTLE') continue;
        const giveId = g.bb.give_garrison_id ?? g.bb.give_garrion_id;
        if (!giveId) continue;
        const giveIdStr = String(giveId);
        const g2 = rules.garrisons[giveIdStr];
        if (!g2 || g2.eventType !== 'IN_BATTLE' || g2.bb.garrison_type !== 'garrison_add_bond') continue;
        if (Number(g2.bb.bond_add_as_tmp) === 1) continue;
        const desc = String(g.desc || '');
        if (desc.includes('身前一格')) {
          const front = this.findNeighbor(board, u, 'front', 1);
          if (front) addGrant(front, u, g2, giveIdStr, true);
        } else if (desc.includes('所有')) {
          const needBond = String(g.bb.check_bond_id || '');
          for (const t of board) {
            if (t.id === u.id) continue;
            if (!needBond || this.getUnitBonds(t).includes(needBond)) addGrant(t, u, g2, giveIdStr, false);
          }
        }
      }
    }

    // 4) 为每个受授干员按实机注册顺序构建槽位（自身特质在前，授予特质在后）
    for (const [carrierId, grants] of grantsByCarrier) {
      const carrier = board.find((u) => u.id === carrierId);
      if (!carrier) continue;
      const extra = extraByUid.get(carrierId) ?? 0;
      const slots: BattleGrantSlot[] = [];

      for (const g of this.getGarrisons(effChess(carrier))) {
        if (g.eventType !== 'IN_BATTLE' || g.bb.garrison_type !== 'garrison_add_bond') continue;
        if (Number(g.bb.bond_add_as_tmp) === 1) continue;
        const baseStep = resolveStep(carrier, g);
        const step = baseStep > 0 ? baseStep + extra : 0;
        const baseCap = Number(g.bb.max_add_count_per_battle ?? 0);
        slots.push({
          owner: carrier,
          isGrant: false,
          key: String(g.bb.key ?? ''),
          step,
          capPerBond: calcCap(carrier, baseCap, baseStep),
          bonds: resolveSlotBonds(carrier, g),
          anySingleBond: g.bb.bond_type === 'bond_actived_maxstack',
          used: new Map(),
          lastAt: -1e9,
          lastSeq: -999,
        });
      }

      // 同星身前一格授予（如双白/双金华法琳对准同一干员）：合并为单个共享上限槽，单次步长乘以数量，
      // 统一归属给最小 entityId 干员（与 Stronghold-Protocol battle.js 保持一致）；异星（白+金）giveId 不同仍独立叠加。
      const frontGrouped = new Map<string, Array<{ granter: AttrUnitSnap; g2: GarrisonRule }>>();
      const otherGrants: Array<{ granter: AttrUnitSnap; g2: GarrisonRule }> = [];
      for (const item of grants) {
        if (item.isFrontGrant) {
          let list = frontGrouped.get(item.giveId);
          if (!list) {
            list = [];
            frontGrouped.set(item.giveId, list);
          }
          list.push({ granter: item.granter, g2: item.g2 });
        } else {
          otherGrants.push({ granter: item.granter, g2: item.g2 });
        }
      }

      const pushGrantSlot = (owner: AttrUnitSnap, g2: GarrisonRule, grantStack: number) => {
        const baseStep = resolveStep(carrier, g2) * grantStack;
        const step = baseStep > 0 ? baseStep + extra : 0;
        const baseCap = Number(g2.bb.max_add_count_per_battle ?? 0);
        slots.push({
          owner,
          isGrant: true,
          key: String(g2.bb.key ?? ''),
          step,
          capPerBond: calcCap(carrier, baseCap, baseStep),
          bonds: resolveSlotBonds(carrier, g2),
          anySingleBond: g2.bb.bond_type === 'bond_actived_maxstack',
          used: new Map(),
          lastAt: -1e9,
          lastSeq: -999,
        });
      };

      for (const list of frontGrouped.values()) {
        list.sort((a, b) => a.granter.id - b.granter.id);
        pushGrantSlot(list[0].granter, list[0].g2, list.length);
      }
      for (const { granter, g2 } of otherGrants) {
        pushGrantSlot(granter, g2, 1);
      }

      this.battleGrantRouting.set(carrierId, { carrier, slots });
    }
  }

  /** 将受授干员名下的永久 c2s:339 包匹配到对应特质槽，返回真正归属干员（自身或授予者）。 */
  private resolveBattle339Owner(
    carrier: AttrUnitSnap,
    entries: Battle339Entry[],
    seq: number,
    at: number,
  ): AttrUnitSnap {
    const route = this.battleGrantRouting.get(carrier.id);
    if (!route) return carrier;
    const { slots } = route;
    const pktBonds = entries.map((e) => e.bondId);
    const maxDelta = Math.max(...entries.map((e) => e.delta));
    const minDelta = Math.min(...entries.map((e) => e.delta));
    const sameDelta = maxDelta === minDelta;

    const bondSubsetOk = (slot: BattleGrantSlot): boolean => {
      if (slot.anySingleBond) return pktBonds.length === 1;
      return slot.bonds.size > 0 && pktBonds.every((b) => slot.bonds.has(b));
    };
    const exactBondSet = (slot: BattleGrantSlot): boolean => {
      if (slot.anySingleBond) return pktBonds.length === 1;
      return slot.bonds.size === pktBonds.length && pktBonds.every((b) => slot.bonds.has(b));
    };
    const fitsCap = (slot: BattleGrantSlot): boolean => {
      if (!Number.isFinite(slot.capPerBond)) return true;
      return entries.every((e) => (slot.used.get(e.bondId) ?? 0) + e.delta <= slot.capPerBond);
    };
    const firedRecently = (slot: BattleGrantSlot): boolean =>
      at > 0 && slot.lastAt > 0 ? Math.abs(at - slot.lastAt) <= 30 : Math.abs(seq - slot.lastSeq) <= 2;

    let best: BattleGrantSlot | null = null;
    let bestScore = -1e9;
    for (const slot of slots) {
      if (!bondSubsetOk(slot)) continue;
      if (slot.step > 0 && maxDelta > slot.step) continue;

      const isExactStep = slot.step > 0 && sameDelta && maxDelta === slot.step;
      const isClampedStep =
        slot.step > 0 &&
        maxDelta < slot.step &&
        fitsCap(slot) &&
        entries.some((e) => (slot.used.get(e.bondId) ?? 0) + e.delta === slot.capPerBond);

      let score = 0;
      if (exactBondSet(slot)) score += 100;
      if (isExactStep) score += 200;
      else if (isClampedStep) score += 150;
      else if (slot.step > 0 && maxDelta < slot.step) score += 40;

      if (fitsCap(slot)) score += 80;
      else score -= 300;

      // 同一次开技同时触发自身与授予两个 useskill 特质时，避免同一槽在 30ms 内被连选两次
      if (firedRecently(slot) && slot.key === 'act1autochess_gar_event_useskill') score -= 250;
      // 实机注册顺序：自身特质先于授予特质触发
      if (!slot.isGrant) score += 10;
      // 佩佩同帧成对触发（garrison_237 + garrison_49）：非 useskill 自身成对特质优先配对
      if (
        !slot.isGrant &&
        slot.key !== 'act1autochess_gar_event_useskill' &&
        slots.some((s) => !s.isGrant && s !== slot && s.key === slot.key && firedRecently(s))
      ) {
        score += 180;
      }

      if (score > bestScore) {
        bestScore = score;
        best = slot;
      }
    }

    if (!best) return carrier;
    for (const e of entries) best.used.set(e.bondId, (best.used.get(e.bondId) ?? 0) + e.delta);
    best.lastAt = at;
    best.lastSeq = seq;
    return best.owner;
  }

  // =========================================================================
  // 辅助：查询干员实际所属盟约（含自选编队阵营盟约 + 变形同构体 + 另一装备 giveBondId）
  // =========================================================================
  getUnitBonds(unit: Pick<AttrUnitSnap, 'chess' | 'equipChesses'> & { av?: string }): readonly string[] {
    const base = unitBaseBonds(this.data, unit.chess, unit.av);
    const rules = this.rules;
    if (!rules || !unit.equipChesses.length) return base;
    const canGive = new Set(rules.canGiveBondItems);
    const hasMorph = unit.equipChesses.some((c) => canGive.has(c));
    if (!hasMorph) return base;
    const out = new Set(base);
    for (const eqChess of unit.equipChesses) {
      if (canGive.has(eqChess)) continue;
      const extra = rules.giveBondItems[String(eqChess)];
      if (extra) out.add(extra);
    }
    return [...out];
  }

  private getBondIdentifier(bondId: string): number | null {
    return this.data.bonds.get(bondId)?.identifier ?? null;
  }

  private getInvestBondRule(): { bondId: string; tiers: Array<{ minStack: number; count: number }> } {
    return this.rules?.investBond ?? {
      bondId: 'investShip',
      tiers: [
        { minStack: 0, count: 2 },
        { minStack: 100, count: 3 },
      ],
    };
  }

  /** 计算投资人盟约（investShip）对 SERVER_GAIN（获得时）类特质的触发次数倍率（未激活=1，激活=2，达 100 层=3）。 */
  private getInvestGainMultiplier(rows: Map<number, BondState> | null, extraStack = 0): number {
    if (!rows || !this.rules) return 1;
    const inv = this.getInvestBondRule();
    const bid = this.getBondIdentifier(inv.bondId);
    if (bid == null) return 1;
    const row = rows.get(bid);
    if (!row?.active) return 1;
    const stacks = (row.stackCount ?? 0) + extraStack;
    let mult = 1;
    for (const tier of inv.tiers) {
      if (stacks >= tier.minStack && tier.count > mult) mult = tier.count;
    }
    return mult;
  }

  /** 计算单名新获得干员的 SERVER_GAIN 触发倍率；兼容投资人干员 3 合 1 升精锐时短暂跌破激活门槛回落 1× 的实机时序。 */
  private getUnitGainMultiplier(
    unit: AttrUnitSnap,
    rowsBefore: Map<number, BondState> | null,
    prevRoster: AttrRosterSnap | null,
    extraStack = 0,
  ): number {
    const mult = this.getInvestGainMultiplier(rowsBefore, extraStack);
    if (mult <= 1 || !rowsBefore || !unit.golden) return mult;
    const inv = this.getInvestBondRule();
    if (!this.getUnitBonds(unit).includes(inv.bondId)) return mult;
    const bid = this.getBondIdentifier(inv.bondId);
    const row = bid != null ? rowsBefore.get(bid) : undefined;
    const threshold = this.data.bonds.get(inv.bondId)?.tiers[0] ?? 3;
    if (!row || row.charCount > threshold) return mult;
    if (prevRoster) {
      const targetKey = unit.baseKey || unit.name;
      const normalCopies = [...prevRoster.board, ...prevRoster.bench].filter(
        (u) => !u.golden && (u.baseKey || u.name) === targetKey,
      ).length;
      if (normalCopies < 2) return mult;
    }
    return 1;
  }

  private consumeAllyBuffsAndInvestDelta(remaining: Map<number, number>): number {
    const invBid = this.getBondIdentifier(this.getInvestBondRule().bondId);
    const before = invBid != null ? (remaining.get(invBid) ?? 0) : 0;
    this.consumePendingAllyBuffs(remaining);
    const after = invBid != null ? (remaining.get(invBid) ?? 0) : 0;
    return Math.max(0, before - after);
  }

  private getActiveBondIds(rows: Map<number, BondState>): Set<string> {
    const out = new Set<string>();
    for (const [id, r] of rows) {
      if (!r.active) continue;
      const info = this.bondByIdentifier.get(id);
      if (info && info.stack) out.add(info.bondId);
    }
    return out;
  }

  private getSellPrice(unit: AttrUnitSnap): number {
    const sp = this.rules?.sellPrices[String(unit.lv)];
    if (!sp) return 1;
    return unit.golden ? sp.golden : sp.normal;
  }

  private findNeighbor(board: AttrUnitSnap[], u: AttrUnitSnap, dir: 'front' | 'behind', dist = 1): AttrUnitSnap | null {
    if (u.x == null || u.y == null || u.dn == null) return null;
    const vec = DIR_VEC[u.dn];
    if (!vec) return null;
    const sign = dir === 'front' ? 1 : -1;
    const tx = u.x + vec[0] * sign * dist;
    const ty = u.y + vec[1] * sign * dist;
    return board.find((o) => o.id !== u.id && o.x === tx && o.y === ty) ?? null;
  }

  private getGarrisons(chess: number): GarrisonRule[] {
    const rules = this.rules;
    if (!rules) return [];
    const gids = rules.chessGarrisons[String(chess)] ?? [];
    const out: GarrisonRule[] = [];
    for (const gid of gids) {
      const g = rules.garrisons[gid];
      if (g) out.push(g);
    }
    return out;
  }

  private pushPred(map: Map<number, PredictedHit[]>, bondId: string, hit: PredictedHit): void {
    if (hit.amount <= 0 && !(hit.minAmount && hit.minAmount > 0)) return;
    const bid = this.getBondIdentifier(bondId);
    if (bid == null) return;
    const info = this.bondByIdentifier.get(bid);
    if (!info || !info.stack) return;
    let arr = map.get(bid);
    if (!arr) {
      arr = [];
      map.set(bid, arr);
    }
    arr.push(hit);
  }

  // =========================================================================
  // 规则推演 1：单名干员的 SERVER_GAIN（获得时）
  // =========================================================================
  private predictUnitGain(
    unit: AttrUnitSnap,
    activeBonds: Set<string>,
    out: Map<number, PredictedHit[]>,
    sourceOverride?: { key: string; name: string; av?: string; note?: string; channel: AttributionChannel },
    gainMult = 1,
  ): void {
    const mult = Math.max(1, gainMult);
    const srcKey = sourceOverride?.key ?? this.charSourceKey(unit);
    const srcName = sourceOverride?.name ?? unit.name;
    const srcAv = sourceOverride ? sourceOverride.av : (unit.av || undefined);
    const srcNote = sourceOverride ? sourceOverride.note : this.charSourceNote(unit);
    const channel = sourceOverride?.channel ?? 'gain';

    for (const g of this.getGarrisons(unit.chess)) {
      if (g.eventType !== 'SERVER_GAIN') continue;
      const bb = g.bb;
      if (g.effectType === 'SERVER_ADD_BOND') {
        const count = Number(bb.count ?? 0) * mult;
        for (const bid of splitBonds(bb.bond)) {
          // 获得时 SERVER_ADD_BOND 多数不要求激活（如霜叶/灰喉/拉普兰德/摆渡人），直接输出并由 diff 校验
          this.pushPred(out, bid, { key: srcKey, kind: 'char', name: srcName, av: srcAv, note: srcNote, channel, amount: count });
        }
      } else if (g.effectType === 'SERVER_ADD_BOND_CHESS_ALL') {
        const count = Number(bb.count ?? 0) * mult;
        for (const bid of this.getUnitBonds(unit)) {
          this.pushPred(out, bid, { key: srcKey, kind: 'char', name: srcName, av: srcAv, note: srcNote, channel, amount: count });
        }
      } else if (g.effectType === 'SERVER_ADD_BOND_METHOD') {
        const multi = Number(bb.multi ?? 1);
        const val = (bb.add_method === 'shoplv' ? this.currentTerm * multi : multi) * mult;
        for (const bid of splitBonds(bb.bond)) {
          this.pushPred(out, bid, { key: srcKey, kind: 'char', name: srcName, av: srcAv, note: srcNote, channel, amount: val });
        }
      } else if (g.effectType === 'SERVER_ADD_BOND_UPGRADE_LAYER') {
        const base = Number(bb.count ?? 1);
        const delta = Number(bb.delta_count ?? 1);
        const maxExtra = Number(bb.max_count ?? 7);
        const trigKey = unit.baseKey || unit.name;
        const n = this.upgradeLayerTriggers.get(trigKey) ?? 0;
        let val = 0;
        for (let k = 0; k < mult; k++) {
          val += Math.min(base + maxExtra, base + (n + k) * delta);
        }
        for (const bid of splitBonds(bb.bond)) {
          this.pushPred(out, bid, {
            key: srcKey,
            kind: 'char',
            name: srcName,
            av: srcAv,
            note: srcNote,
            channel,
            amount: val,
            minAmount: base,
            step: 1,
          });
        }
      }
    }
    void activeBonds;
  }

  // =========================================================================
  // 规则推演 2：SERVER_PREP_FIN（休整期结束 + 助力 + 卫戍推荐信 + 强制休整额外触发）
  // =========================================================================
  private predictPrepFin(
    roster: AttrRosterSnap | null,
    rowsActive: Map<number, BondState>,
    previewHighest?: (fixed: Map<number, PredictedHit[]>, hit: PredictedHit) => void,
  ): {
    fixed: Map<number, PredictedHit[]>;
    mostLayerCandidates: Array<{ unit: AttrUnitSnap; count: number; srcOverride?: { key: string; kind: AttributionSourceKind; name: string; av?: string; channel: AttributionChannel } }>;
  } {
    const out = new Map<number, PredictedHit[]>();
    const mostLayerCandidates: Array<{ unit: AttrUnitSnap; count: number; srcOverride?: { key: string; kind: AttributionSourceKind; name: string; av?: string; channel: AttributionChannel } }> = [];
    if (!roster || !this.rules) return { fixed: out, mostLayerCandidates };

    const activeBonds = this.getActiveBondIds(rowsActive);
    const board = roster.board;
    const bench = roster.bench;

    const evalGarrison = (
      owner: AttrUnitSnap,
      g: GarrisonRule,
      isOnBoard: boolean,
      visited: Set<number>,
      srcOverride?: { key: string; kind: AttributionSourceKind; name: string; av?: string; channel: AttributionChannel },
    ): void => {
      if (g.eventType !== 'SERVER_PREP_FIN') return;
      const bb = g.bb;
      if (bb.conditionkey === 'character_target_inboard' && !isOnBoard) return;

      const src = srcOverride ?? {
        key: this.charSourceKey(owner),
        kind: 'char' as const,
        name: owner.name,
        av: owner.av || undefined,
        note: this.charSourceNote(owner),
        channel: 'prep_fin' as const,
      };

      switch (g.effectType) {
        case 'SERVER_ADD_BOND': {
          const count = Number(bb.count ?? 0);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
          }
          break;
        }
        case 'SERVER_ADD_BOND_CHESS_ALL': {
          const count = Number(bb.count ?? 0);
          for (const bid of this.getUnitBonds(owner)) {
            if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
          }
          break;
        }
        case 'SERVER_ADD_BOND_ACTIVATED_MOST_LAYER': {
          const count = Number(bb.count ?? 0);
          if (count <= 0) break;
          if (previewHighest) previewHighest(out, { ...src, amount: count });
          else mostLayerCandidates.push({ unit: owner, count, ...(srcOverride ? { srcOverride } : {}) });
          break;
        }
        case 'SERVER_ADD_BOND_BOARD_EQUIP_CHAR': {
          const count = Number(bb.count ?? 0);
          const equipped = board.filter((u) => u.equipChesses.length > 0).length;
          const val = equipped * count;
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: val });
          }
          break;
        }
        case 'SERVER_ADD_BOND_BOARD_SELL_PRICE': {
          const multi = Number(bb.multi ?? 1);
          const max = Number(bb.max ?? 999);
          const sellSum = board.reduce((s, u) => s + this.getSellPrice(u), 0);
          const val = Math.min(max, sellSum * multi);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: val, minAmount: multi, step: multi });
            }
          }
          break;
        }
        case 'SERVER_ADD_BOND_IN_HAND': {
          const count = Number(bb.count ?? 0);
          for (const bu of bench) {
            for (const bid of this.getUnitBonds(bu)) {
              if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
            }
          }
          break;
        }
        case 'SERVER_ADD_BOND_METHOD': {
          const multi = Number(bb.multi ?? 1);
          const max = bb.max != null ? Number(bb.max) : 999;
          let baseVal = 0;
          if (bb.add_method === 'hand_count') {
            baseVal = bench.length;
          } else if (bb.add_method === 'same_row') {
            baseVal = owner.x != null ? board.filter((u) => u.x === owner.x).length : 0;
          } else if (bb.add_method === 'round_gain_char') {
            baseVal = this.roundGainCharCount;
          } else if (bb.add_method === 'same_bond_diff_lv') {
            const firstBond = splitBonds(bb.bond)[0];
            const lvs = new Set<number>();
            for (const u of board) {
              if (this.getUnitBonds(u).includes(firstBond)) lvs.add(u.lv);
            }
            baseVal = lvs.size;
          }
          const val = Math.min(max, baseVal * multi);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, {
                ...src,
                amount: val,
                ...(bb.add_method === 'round_gain_char' ? { minAmount: 0, step: multi } : {}),
              });
            }
          }
          break;
        }
        case 'SERVER_ADD_BOND_POSITION': {
          const count = Number(bb.count ?? 0);
          const dir = bb.dir === 'behind' ? 'behind' : 'front';
          const targets = [owner];
          const nb = this.findNeighbor(board, owner, dir, 1);
          if (nb) targets.push(nb);
          for (const t of targets) {
            for (const bid of this.getUnitBonds(t)) {
              if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
            }
          }
          break;
        }
        case 'SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE': {
          const multi = Number(bb.multi ?? 1);
          const dir = bb.dir === 'behind' ? 'behind' : 'front';
          const targets = [owner];
          const nb = this.findNeighbor(board, owner, dir, 1);
          if (nb) targets.push(nb);
          for (const t of targets) {
            const val = this.getSellPrice(t) * multi;
            for (const bid of this.getUnitBonds(t)) {
              if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: val, minAmount: multi, step: multi });
            }
          }
          break;
        }
        case 'SERVER_ADD_BOND_ROUND_COIN_COST': {
          const layer = Number(bb.layer ?? 2);
          const stepCost = Math.max(1, Number(bb.count ?? 3));
          const max = Number(bb.max ?? 999);
          const val = Math.min(max, Math.floor(this.roundCoinSpent / stepCost) * layer);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: val, minAmount: 0, step: layer });
            }
          }
          break;
        }
        case 'SERVER_ADD_REFRESH_CNT_MULTIPLIER_BOND_LAYER': {
          const mult = Number(bb.multiplier ?? 1);
          const maxLayer = Number(bb.max_layer ?? 999);
          const val = Math.min(maxLayer, this.roundRefreshCount * mult);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: val, minAmount: 0, step: mult });
            }
          }
          break;
        }
        case 'SERVER_FRONT_SAME_EFFECT_PREP_FIN': {
          // 塞雷娅：复制身前一格干员的「休整期结束时」特质（以塞雷娅自身或强制休整为来源）
          if (visited.has(owner.id)) break;
          visited.add(owner.id);
          const front = this.findNeighbor(board, owner, 'front', 1);
          if (!front) break;
          for (const fg of this.getGarrisons(front.chess)) {
            if (fg.eventType !== 'SERVER_PREP_FIN') continue;
            if (fg.effectType === 'SERVER_FRONT_SAME_EFFECT_PREP_FIN') continue;
            evalGarrison(owner, fg, isOnBoard, visited, srcOverride);
          }
          break;
        }
      }
    };

    // 推荐信可能先推高携带者盟约，再触发整备区夏栎。保留实账的原有核对顺序。
    const applyLetters = () => {
      for (const u of board) {
        for (const eqChess of u.equipChesses) {
          const rule = this.rules?.stackItems[String(eqChess)];
          if (!rule || rule.timing !== 'prep_fin') continue;
          for (const bid of this.getUnitBonds(u)) {
            if (!rule.requiresActive || activeBonds.has(bid)) {
              this.pushPred(out, bid, {
                key: `item:${rule.name}`,
                kind: 'item',
                name: rule.name,
                channel: 'prep_fin',
                amount: rule.count,
              });
            }
          }
        }
      }
    };

    const evaluate = (units: AttrUnitSnap[], onBoard: boolean) => {
      for (const u of units) {
        for (const g of this.getGarrisons(u.chess)) evalGarrison(u, g, onBoard, new Set());
      }
    };
    if (previewHighest) {
      // 预估休整触发顺序：整备区在先，场上按列从左到右、列内从上到下。
      applyLetters();
      evaluate(bench, false);
      evaluate([...board].sort((a, b) => (a.y ?? 0) - (b.y ?? 0) || (b.x ?? 0) - (a.x ?? 0)), true);
    } else {
      // 结算仍以服务端差额核对，不让预测顺序影响实账。
      evaluate(board, true);
      evaluate(bench, false);
    }

    // 策略「强制休整」：本回合被指定的干员额外触发一次 SERVER_PREP_FIN（归因到策略）
    for (const extra of this.roundExtraPrepFin) {
      const onBoard = board.find((u) => u.id === extra.entityId);
      const onBench = onBoard ? null : bench.find((u) => u.id === extra.entityId);
      const target = onBoard ?? onBench;
      if (!target) continue;
      const extraSrc = {
        key: `band:${extra.bandName}`,
        kind: 'band' as const,
        name: extra.bandName,
        channel: 'command' as const,
      };
      for (const g of this.getGarrisons(target.chess)) {
        evalGarrison(target, g, Boolean(onBoard), new Set(), extraSrc);
      }
    }

    if (!previewHighest) applyLetters();

    // 盟约自身：助力（休整期结束时，所有已激活盟约 +2 / 3名助力 +4）
    const dep = this.rules.deputyBond;
    const depId = this.getBondIdentifier(dep.bondId);
    const depRow = depId != null ? rowsActive.get(depId) : undefined;
    if (depRow?.active) {
      const bonus = depRow.charCount >= dep.tier2Count ? dep.tier2 : dep.tier1;
      for (const bid of activeBonds) {
        this.pushPred(out, bid, {
          key: 'bond:助力',
          kind: 'bond',
          name: '助力盟约',
          channel: 'prep_fin',
          amount: bonus,
        });
      }
    }

    return { fixed: out, mostLayerCandidates };
  }

  // =========================================================================
  // 规则推演 3：SERVER_PREP_START（休整期开始：寒檀 / 青枳 / 空弦 / 铃兰）
  // =========================================================================
  private predictPrepStart(
    board: AttrUnitSnap[],
    activeBonds: Set<string>,
    out: Map<number, PredictedHit[]>,
    gainMult = 1,
  ): void {
    if (!this.rules) return;
    for (const u of board) {
      for (const g of this.getGarrisons(u.chess)) {
        if (g.eventType !== 'SERVER_PREP_START') continue;
        const bb = g.bb;
        const src = {
          key: this.charSourceKey(u),
          kind: 'char' as const,
          name: u.name,
          av: u.av || undefined,
          note: this.charSourceNote(u),
          channel: 'prep_start' as const,
        };
        if (g.effectType === 'SERVER_ADD_BOND') {
          const count = Number(bb.count ?? 0);
          for (const bid of splitBonds(bb.bond)) {
            if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
          }
        } else if (g.effectType === 'SERVER_ADD_BOND_POSITION') {
          const count = Number(bb.count ?? 0);
          const dir = bb.dir === 'behind' ? 'behind' : 'front';
          const targets = [u];
          const nb = this.findNeighbor(board, u, dir, 1);
          if (nb) targets.push(nb);
          for (const t of targets) {
            for (const bid of this.getUnitBonds(t)) {
              if (activeBonds.has(bid)) this.pushPred(out, bid, { ...src, amount: count });
            }
          }
        } else if (g.effectType === 'SERVER_TRIGGER_ANOTHER' || g.effectType === 'SERVER_TRIGGER_FRONT_COUNT') {
          // 铃兰 / 铃兰★：触发身前 1 格 / 2 格干员的 SERVER_GAIN 效果（受投资人盟约倍率影响）
          const distCount = g.effectType === 'SERVER_TRIGGER_FRONT_COUNT' ? Number(bb.count ?? 2) : 1;
          for (let d = 1; d <= distCount; d++) {
            const nb = this.findNeighbor(board, u, 'front', d);
            if (!nb) continue;
            this.predictUnitGain(nb, activeBonds, out, {
              key: this.charSourceKey(u),
              name: u.name,
              av: u.av || undefined,
              note: this.charSourceNote(u),
              channel: 'prep_start',
            }, gainMult);
          }
        }
      }
    }
  }

  // =========================================================================
  // 规则推演 4：SERVER_BATTLE_FIN（夜莺 / 流明 / 折桠 / 乌啾）
  // =========================================================================
  private predictBattleFin(
    board: AttrUnitSnap[],
    activeBonds: Set<string>,
    out: Map<number, PredictedHit[]>,
  ): void {
    if (!this.rules) return;
    for (const u of board) {
      for (const g of this.getGarrisons(u.chess)) {
        if (g.eventType !== 'SERVER_BATTLE_FIN') continue;
        const bb = g.bb;
        const src = {
          key: this.charSourceKey(u),
          kind: 'char' as const,
          name: u.name,
          av: u.av || undefined,
          note: this.charSourceNote(u),
          channel: 'battle_fin' as const,
        };
        if (g.effectType === 'SERVER_ADD_ACTIVATED_BOND_BY_ALIVE_CHAR') {
          const step = Number(bb.count ?? 1);
          const maxCap = bb.max_count != null ? Number(bb.max_count) : board.length * step;
          const maxVal = Math.min(maxCap, board.length * step);
          const bonds = bb.bond === 'SELF' ? this.getUnitBonds(u) : splitBonds(bb.bond);
          for (const bid of bonds) {
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: maxVal, minAmount: 0, step });
            }
          }
        } else if (g.effectType === 'SERVER_CONVERT_TEMP_BOND') {
          const cap = Number(bb.count ?? 2);
          for (const bid of splitBonds(bb.bond)) {
            const ident = this.getBondIdentifier(bid);
            const tempAvail = ident != null ? (this.battleTemp.get(ident) ?? 0) : 0;
            const val = tempAvail > 0 ? Math.min(cap, tempAvail) : cap;
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: val, minAmount: 0, step: 1 });
            }
          }
        } else if (g.effectType === 'SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR') {
          const mult = Number(bb.count ?? 1);
          const countBond = String(bb.bond2 ?? bb.bond ?? '');
          const nChars = board.filter((x) => this.getUnitBonds(x).includes(countBond)).length;
          const cap = nChars * mult;
          for (const bid of splitBonds(bb.bond)) {
            const ident = this.getBondIdentifier(bid);
            const tempAvail = ident != null ? (this.battleTemp.get(ident) ?? 0) : 0;
            const val = tempAvail > 0 ? Math.min(cap, tempAvail) : cap;
            if (activeBonds.has(bid)) {
              this.pushPred(out, bid, { ...src, amount: val, minAmount: 0, step: 1 });
            }
          }
        }
      }
    }
  }

  private consumeActionCommandOrEquip(
    remaining: Map<number, number>,
    activeBonds: Set<string>,
    rowsBefore: Map<number, BondState>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
    investExtraStack = 0,
  ): void {
    // 主动策略（c2s:376：条文修正 / 东之极道 / 御守之力）
    if (this.pendingAction?.msg === 376 && this.currentCommandId && this.rules) {
      const bandRule = this.rules.bands[this.currentCommandId];
      if (bandRule && (bandRule.timing === 'active_target' || bandRule.timing === 'active_sell')) {
        const expectedPerBond = bandRule.timing === 'active_target'
          ? bandRule.count
          : (this.pendingAction.soldUnit?.lv ?? 0);
        for (const [bid, d] of [...remaining]) {
          if (d <= 0) continue;
          const use = expectedPerBond > 0 ? Math.min(d, expectedPerBond) : d;
          this.record(bid, {
            key: `band:${bandRule.name}`,
            kind: 'band',
            name: bandRule.name,
            channel: 'command',
            confidence: 'exact',
            stacks: use,
          });
          remaining.set(bid, d - use);
        }
      } else if (bandRule?.timing === 'trigger_gain' && this.pendingAction.soldUnit) {
        const pred = new Map<number, PredictedHit[]>();
        const gainMult = this.getInvestGainMultiplier(rowsBefore, investExtraStack);
        this.predictUnitGain(this.pendingAction.soldUnit, activeBonds, pred, {
          key: `band:${bandRule.name}`,
          name: bandRule.name,
          channel: 'command',
        }, gainMult);
        // 将 kind 修正为 band
        for (const arr of pred.values()) for (const h of arr) h.kind = 'band';
        this.reconcilePredictions(remaining, pred, 'exact', false);
      }
    }

    // 消耗品装备（c2s:323：随身身份牌，回执可能走 354 或 306）
    if (this.pendingAction?.msg === 323 && this.rules && this.hasRemaining(remaining)) {
      let consumedChess = this.pendingAction.itemChess;
      if (consumedChess == null && prevRoster && nextRoster) {
        for (const [eid, ch] of prevRoster.itemChesses) {
          if (!nextRoster.itemChesses.has(eid) && this.rules.stackItems[String(ch)]?.timing === 'on_equip') {
            consumedChess = ch;
            break;
          }
        }
      }
      const itemRule = consumedChess != null ? this.rules.stackItems[String(consumedChess)] : undefined;
      if (itemRule && itemRule.timing === 'on_equip') {
        for (const [bid, d] of [...remaining]) {
          if (d <= 0) continue;
          const use = Math.min(d, itemRule.count);
          this.record(bid, {
            key: `item:${itemRule.name}`,
            kind: 'item',
            name: itemRule.name,
            channel: 'equip',
            confidence: 'exact',
            stacks: use,
          });
          remaining.set(bid, d - use);
        }
      }
    }
  }

  // =========================================================================
  // 通道 A：s2c:354 原子操作回执归因
  // =========================================================================
  private attribute354(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsNow: Map<number, BondState>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
  ): void {
    const remaining = new Map(diffs);
    const activeBonds = this.getActiveBondIds(rowsNow);

    // 1. 优先尝试消耗待结算团队盟誓
    const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);

    // 2. 主动策略（376）与消耗品装备（323 随身身份牌）
    this.consumeActionCommandOrEquip(remaining, activeBonds, rowsBefore, prevRoster, nextRoster, invAllyBonus);

    // 4. 新获得/晋升干员的 SERVER_GAIN（买/合、通讯机/调度券/伊桑卖出等）
    const addedUnits = this.findAddedUnits(prevRoster, nextRoster);
    if (addedUnits.length && this.hasRemaining(remaining)) {
      const pred = new Map<number, PredictedHit[]>();
      const unitMults = new Map<number, number>();
      for (const u of addedUnits) {
        const mult = this.getUnitGainMultiplier(u, rowsBefore, prevRoster, invAllyBonus);
        unitMults.set(u.id, mult);
        this.predictUnitGain(u, activeBonds, pred, undefined, mult);
      }
      // 角峰升级计数器同步递增
      const applied = this.reconcilePredictions(remaining, pred, 'exact', false);
      for (const u of addedUnits) {
        if (this.getGarrisons(u.chess).some((g) => g.effectType === 'SERVER_ADD_BOND_UPGRADE_LAYER') && applied > 0) {
          const trigKey = u.baseKey || u.name;
          const inc = unitMults.get(u.id) ?? 1;
          this.upgradeLayerTriggers.set(trigKey, (this.upgradeLayerTriggers.get(trigKey) ?? 0) + inc);
        }
      }
      // 兜底：若买第 3 张合精锐（或单张直接获得但 chess 恰好无匹配规则，如老版本/特例），且仅新增 1 个同名干员
      if (this.hasRemaining(remaining)) {
        const gainUnits = addedUnits.filter((u) => this.getGarrisons(u.chess).some((g) => g.eventType === 'SERVER_GAIN'));
        const uniqKeys = new Set(gainUnits.map((u) => u.baseKey || u.name));
        if (uniqKeys.size === 1) {
          const u = gainUnits[0];
          for (const [bid, d] of [...remaining]) {
            if (d <= 0) continue;
            this.record(bid, {
              key: this.charSourceKey(u),
              kind: 'char',
              name: u.name,
              av: u.av || undefined,
              note: this.charSourceNote(u),
              channel: 'gain',
              confidence: 'exact',
              stacks: d,
            });
            remaining.set(bid, 0);
          }
        }
      }
    }

    // 5. 若仍有未认领（例如三合一时买的那张普通卡已被吞并，只看得到 pendingAction.buyChess）
    if (this.hasRemaining(remaining) && this.pendingAction?.buyChess != null) {
      const ch = this.pendingAction.buyChess;
      const info = this.unitResolver?.(ch);
      const name = info?.name ?? chessName(this.data, ch);
      const av = info ? (info.av || undefined) : (this.data.avatars.get(ch) || undefined);
      const pred = new Map<number, PredictedHit[]>();
      this.predictUnitGain(
        {
          id: -1,
          chess: ch,
          name,
          av: av ?? '',
          lv: chessTier(this.data, ch),
          golden: isGolden(this.data, ch),
          equipChesses: [],
          ...(info?.baseKey ? { baseKey: info.baseKey } : {}),
          ...(info?.standInFor ? { standInFor: info.standInFor } : {}),
        },
        activeBonds,
        pred,
        undefined,
        this.getInvestGainMultiplier(rowsBefore, invAllyBonus),
      );
      this.reconcilePredictions(remaining, pred, 'exact', false);
    }

    this.flushResidual(remaining, '354 操作校验差额');
  }

  // =========================================================================
  // 通道 B：s2c:306（刷新商店复奏 / 随身身份牌 / 中途同步）
  // =========================================================================
  private attribute306(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsNow: Map<number, BondState>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
  ): void {
    const remaining = new Map(diffs);
    const activeBonds = this.getActiveBondIds(rowsNow);
    const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);

    // 1. 主动策略（376）与消耗品装备（323 随身身份牌，实测常以 306 下发）
    this.consumeActionCommandOrEquip(remaining, activeBonds, rowsBefore, prevRoster, nextRoster, invAllyBonus);

    // 2. 刷新商店（c2s:315 -> s2c:306）：SERVER_REFRESH_SHOP（如复奏，整备区也生效）
    const roster = nextRoster ?? prevRoster;
    if (roster && this.rules && this.hasRemaining(remaining)) {
      const pred = new Map<number, PredictedHit[]>();
      for (const u of [...roster.board, ...roster.bench]) {
        for (const g of this.getGarrisons(u.chess)) {
          if (g.eventType !== 'SERVER_REFRESH_SHOP') continue;
          const layer = Number(g.bb.layer ?? g.bb.count ?? 0);
          for (const bid of splitBonds(g.bb.bond)) {
            if (activeBonds.has(bid)) {
              this.pushPred(pred, bid, {
                key: this.charSourceKey(u),
                kind: 'char',
                name: u.name,
                av: u.av || undefined,
                note: this.charSourceNote(u),
                channel: 'refresh',
                amount: layer,
              });
            }
          }
        }
      }
      this.reconcilePredictions(remaining, pred, 'exact', true);
    }

    // 2. 若有新获得干员（例如队友信标 / 休整期自动送卡 / 售出伊桑赠卡）
    const added = this.findAddedUnits(prevRoster, nextRoster);
    if (added.length && this.hasRemaining(remaining)) {
      const pred = new Map<number, PredictedHit[]>();
      for (const u of added) {
        const mult = this.getUnitGainMultiplier(u, rowsBefore, prevRoster, invAllyBonus);
        this.predictUnitGain(u, activeBonds, pred, undefined, mult);
      }
      this.reconcilePredictions(remaining, pred, 'exact', false);
    }

    this.flushResidual(remaining, '306 同步校验差额');
  }

  // =========================================================================
  // 通道 C：s2c:302 休整期结束（prep -> battle）
  // =========================================================================
  private attributePrepFin(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsAfter: Map<number, BondState>,
    roster: AttrRosterSnap | null,
  ): void {
    const remaining = new Map(diffs);
    this.applyPrepFin(remaining, rowsBefore, rowsAfter, roster, true, '休整结束校验差额');
  }

  private buildRowsBeforeRemaining(
    rowsAfter: Map<number, BondState>,
    remaining: Map<number, number>,
  ): Map<number, BondState> {
    const before = new Map<number, BondState>();
    for (const [id, row] of rowsAfter) {
      const rem = remaining.get(id) ?? 0;
      before.set(id, rem > 0 ? { ...row, stackCount: Math.max(0, row.stackCount - rem) } : row);
    }
    return before;
  }

  private computeDeterministicPrepFinReserve(
    roster: AttrRosterSnap | null,
    rowsBefore: Map<number, BondState>,
    rowsAfter: Map<number, BondState>,
    remaining: Map<number, number>,
    psReserve: Map<number, number>,
    battleGainFn?: (bid: number) => number,
  ): Map<number, number> {
    const reserve = new Map<number, number>();
    if (!roster) return reserve;
    const { fixed, mostLayerCandidates } = this.predictPrepFin(roster, rowsAfter);
    for (const [bid, hits] of fixed) {
      let sum = 0;
      for (const h of hits) {
        if (h.minAmount == null && h.amount > 0) sum += h.amount;
      }
      if (sum > 0) reserve.set(bid, sum);
    }
    if (mostLayerCandidates.length > 0) {
      const totalMost = mostLayerCandidates.reduce((s, c) => s + c.count, 0);
      // 以扣除确定性 prep_fin 后的层数 estBefore 为基准（避免跨过整场战斗的过时 rowsBefore 在反超场景选错目标）
      const cands: Array<{ bid: number; estBefore: number; after: number; avail: number }> = [];
      for (const [bid, afterRow] of rowsAfter) {
        const info = this.bondByIdentifier.get(bid);
        if (!afterRow.active || !info?.stack) continue;
        const fixedPf = reserve.get(bid) ?? 0;
        const estBefore = Math.max(0, afterRow.stackCount - fixedPf);
        const rem = remaining.get(bid) ?? 0;
        const used = (psReserve.get(bid) ?? 0) + fixedPf + (battleGainFn ? battleGainFn(bid) : 0);
        cands.push({ bid, estBefore, after: afterRow.stackCount, avail: rem - used });
      }
      const feasible = cands
        .filter((c) => {
          if (c.avail < totalMost) return false;
          let maxOtherEstBefore = -1;
          for (const other of cands) {
            if (other.bid !== c.bid && other.estBefore > maxOtherEstBefore) {
              maxOtherEstBefore = other.estBefore;
            }
          }
          // 确保进入 applyPrepFin(prepFinHeld, beforePf, ...) 时该盟约满足 after - totalMost >= maxBefore 合法闭环
          return c.after - totalMost >= maxOtherEstBefore;
        })
        .sort((a, b) => b.estBefore - a.estBefore || b.avail - a.avail);
      if (feasible.length > 0) {
        const target = feasible[0];
        reserve.set(target.bid, (reserve.get(target.bid) ?? 0) + totalMost);
      }
    }
    return reserve;
  }

  private applyPrepFin(
    remaining: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsAfter: Map<number, BondState>,
    roster: AttrRosterSnap | null,
    allowUnboundedFlex = true,
    residualNote: string | null = '休整结束校验差额',
  ): void {
    this.consumePendingAllyBuffs(remaining);

    // 重要：玩家在休整期拖干员上场（c2s:327）不会触发服务端重发盟约表，
    // 因此最终哪些盟约激活必须看本包 rowsAfter。
    // 同时 SERVER_PREP_FIN 期间各休整结束特质在服务端按序依次结算：
    // 夏栎/星源（SERVER_ADD_BOND_ACTIVATED_MOST_LAYER）在触发瞬间动态比较「当前已激活且层数最多」的盟约，
    // 若先前结算的特质（如迷迭香 +10 助力）已将某盟约推高至最高，便会叠到该盟约而非结算前最高层盟约。
    const { fixed, mostLayerCandidates } = this.predictPrepFin(roster, rowsAfter);

    // 1. 先处理「当前已激活且层数最多」类（夏栎/星源，含塞雷娅复制与强制休整额外触发）：
    //    任一已激活可叠层盟约只要满足「扣除本类增量后的结算层数 >= 结算前最高层数」，均可能成为触发瞬间的最高层目标。
    if (mostLayerCandidates.length && this.hasRemaining(remaining)) {
      const stats: Array<{
        bid: number;
        bondId: string;
        before: number;
        after: number;
        rem: number;
        surplus: number;
        room: number;
      }> = [];
      let maxBefore = -1;
      for (const [bid, afterRow] of rowsAfter) {
        const info = this.bondByIdentifier.get(bid);
        if (!afterRow.active || !info?.stack) continue;
        const before = rowsBefore.get(bid)?.stackCount ?? 0;
        if (before > maxBefore) maxBefore = before;
        const rem = remaining.get(bid) ?? 0;
        const hits = fixed.get(bid) ?? [];
        const predSum = hits.reduce((s, h) => s + h.amount, 0);
        const minSum = hits.reduce((s, h) => s + (h.minAmount ?? h.amount), 0);
        stats.push({
          bid,
          bondId: info.bondId,
          before,
          after: afterRow.stackCount,
          rem,
          surplus: rem - predSum,
          room: rem - minSum,
        });
      }

      const toMostHit = (c: (typeof mostLayerCandidates)[number]): PredictedHit =>
        c.srcOverride
          ? { ...c.srcOverride, amount: c.count }
          : {
              key: this.charSourceKey(c.unit),
              kind: 'char',
              name: c.unit.name,
              av: c.unit.av || undefined,
              note: this.charSourceNote(c.unit),
              channel: 'prep_fin',
              amount: c.count,
            };

      const totalMost = mostLayerCandidates.reduce((s, c) => s + c.count, 0);
      const feasibleAll = stats.filter((s) => s.rem >= totalMost && s.after - totalMost >= maxBefore);
      const byPref = (a: (typeof stats)[number], b: (typeof stats)[number]): number =>
        Number(b.before === maxBefore) - Number(a.before === maxBefore)
        || b.before - a.before
        || (a.surplus - totalMost) - (b.surplus - totalMost);

      // 优先单盟约精确闭合（surplus === totalMost），其次 surplus >= totalMost（兼顾重点监护或弹性项欠估）
      const coverSingle =
        feasibleAll.filter((s) => s.surplus === totalMost).sort(byPref)[0]
        ?? feasibleAll.filter((s) => s.surplus >= totalMost).sort(byPref)[0]
        ?? null;

      if (coverSingle) {
        for (const c of mostLayerCandidates) this.pushPred(fixed, coverSingle.bondId, toMostHit(c));
      } else {
        // 多名夏栎/星源在结算中途跨越最高层阈值时，可能分别落到不同合法盟约
        let splitAssigned = false;
        if (mostLayerCandidates.length > 1 && mostLayerCandidates.length <= 8) {
          const splitPool = stats.filter((s) => s.surplus > 0 && s.rem > 0);
          const assignedSum = new Array<number>(splitPool.length).fill(0);
          const choice = new Array<number>(mostLayerCandidates.length).fill(-1);
          const solve = (idx: number, requireExact: boolean): boolean => {
            if (idx === mostLayerCandidates.length) {
              return splitPool.every((s, j) => {
                const used = assignedSum[j];
                if (used === 0) return true;
                if (requireExact && used !== s.surplus) return false;
                return s.rem >= used && s.after - used >= maxBefore;
              });
            }
            const cnt = mostLayerCandidates[idx].count;
            for (let j = 0; j < splitPool.length; j++) {
              const s = splitPool[j];
              if (assignedSum[j] + cnt > s.surplus) continue;
              if (s.after - (assignedSum[j] + cnt) < maxBefore) continue;
              assignedSum[j] += cnt;
              choice[idx] = j;
              if (solve(idx + 1, requireExact)) return true;
              assignedSum[j] -= cnt;
              choice[idx] = -1;
            }
            return false;
          };
          if (splitPool.length >= 2 && (solve(0, true) || solve(0, false))) {
            for (let i = 0; i < mostLayerCandidates.length; i++) {
              this.pushPred(fixed, splitPool[choice[i]].bondId, toMostHit(mostLayerCandidates[i]));
            }
            splitAssigned = true;
          }
        }
        if (!splitAssigned) {
          // 兜底：存在弹性项高估（room >= totalMost）或部分命中（rem > 0）时，按结算前最高层优先落账
          const fallback =
            feasibleAll.filter((s) => s.room >= totalMost).sort((a, b) =>
              Number(b.before === maxBefore) - Number(a.before === maxBefore) || b.surplus - a.surplus || b.before - a.before
            )[0]
            ?? stats.filter((s) => s.before === maxBefore && s.rem > 0)[0]
            ?? null;
          if (fallback) {
            for (const c of mostLayerCandidates) this.pushPred(fixed, fallback.bondId, toMostHit(c));
          }
        }
      }
    }

    // 2. 用所有确定性预测与服务端 diff 做守恒校验
    this.reconcilePredictions(remaining, fixed, 'verified', false, allowUnboundedFlex);

    // 3. 仅在正常同回合 prep->battle 时检查「重点监护」，跨休整不确定场景不让 1 阶重点监护宽泛吞并未知残差
    if (allowUnboundedFlex) {
      this.consumeFocusCareIfApplicable(remaining, roster?.board ?? [], this.getActiveBondIds(rowsAfter));
    }

    if (residualNote) this.flushResidual(remaining, residualNote);
  }

  private applyBattle339Fixed(remaining: Map<number, number>): void {
    for (const [bid, bySrc] of this.battle339Fixed) {
      let rem = remaining.get(bid) ?? 0;
      if (rem <= 0) continue;
      let total339 = 0;
      for (const s of bySrc.values()) total339 += s.delta;
      if (total339 <= rem) {
        for (const [key, s] of bySrc) {
          this.record(bid, {
            key,
            kind: 'char',
            name: s.name,
            av: s.av,
            note: s.note,
            channel: 'battle',
            confidence: 'exact',
            stacks: s.delta,
          });
        }
        remaining.set(bid, rem - total339);
      } else {
        for (const [key, s] of bySrc) {
          if (rem <= 0) break;
          const use = Math.min(rem, s.delta);
          this.record(bid, {
            key,
            kind: 'char',
            name: s.name,
            av: s.av,
            note: s.note,
            channel: 'battle',
            confidence: 'exact',
            stacks: use,
          });
          rem -= use;
        }
        remaining.set(bid, rem);
      }
    }
  }

  private settleAbandonedBattle(diffs: Map<number, number>, nextRound: number): void {
    const prevBattleRound = this.battleRound;
    const remaining = new Map(diffs);
    if (!this.battleSettledInAssist && prevBattleRound < 14) {
      this.applyBattle339Fixed(remaining);
    }
    this.onRoundStart(nextRound);
    this.flushResidual(remaining, `R${prevBattleRound}→R${nextRound} 跨回合断线校验差额`);
  }

  // =========================================================================
  // 通道 D：战斗结算（R1–R13 339 + battle_fin [+ prep_start [+ prep_fin]]；R14–R15 Boss）
  // =========================================================================
  private attributeBattleSettlement(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsAfter: Map<number, BondState>,
    includeNextPrepStart: boolean,
    nextRound: number | null,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
    nextPrepFinRoster: AttrRosterSnap | null = null,
  ): void {
    const remaining = new Map(diffs);
    const activeBonds = this.battleActiveBonds.size ? this.battleActiveBonds : this.getActiveBondIds(rowsAfter);
    const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);
    const prepStartGainMult = this.getInvestGainMultiplier(rowsBefore, invAllyBonus);

    // R14–R15 Boss 战：无 c2s:339
    if (this.battleRound >= 14) {
      // 先在切回合前记录 Boss 战，再切回合记录 R15 休整期（含跨休整直入 R15 战斗时的确定性 prep_fin）
      const prepStartHeld = new Map<number, number>();
      const prepFinHeld = new Map<number, number>();
      const battleGainOf = (bid: number): number => {
        const reported = this.bossPreview.get(bid);
        return reported ? Math.max(0, reported.total - (rowsBefore.get(bid)?.stackCount ?? 0)) : 0;
      };
      if (includeNextPrepStart) {
        const board = prevRoster?.board.length ? prevRoster.board : (this.battleBoardSnap.length ? this.battleBoardSnap : (nextRoster?.board ?? []));
        const psPred = new Map<number, PredictedHit[]>();
        this.predictPrepStart(board, activeBonds, psPred, prepStartGainMult);
        for (const [bid, hits] of psPred) {
          const sum = hits.reduce((s, h) => s + h.amount, 0);
          const rem = remaining.get(bid) ?? 0;
          // 已上报的战中层数不能再分给下轮休整。
          if (sum > 0 && rem - battleGainOf(bid) >= sum) {
            prepStartHeld.set(bid, sum);
            remaining.set(bid, rem - sum);
          }
        }
      }
      if (nextPrepFinRoster) {
        const pfRes = this.computeDeterministicPrepFinReserve(
          nextPrepFinRoster, rowsBefore, rowsAfter, remaining, new Map(), battleGainOf,
        );
        for (const [bid, sum] of pfRes) {
          const rem = remaining.get(bid) ?? 0;
          if (sum > 0 && rem - battleGainOf(bid) >= sum) {
            prepFinHeld.set(bid, sum);
            remaining.set(bid, rem - sum);
          }
        }
      }
      // 剩余部分全部明标为「Boss 战叠层」，并列出当回合场上对应盟约的候选局内/战后叠层干员
      for (const [bid, d] of [...remaining]) {
        if (d <= 0) continue;
        this.recordBoss(this.ensureBondAcc(bid), d);
        remaining.set(bid, 0);
      }
      if (nextRound != null) {
        // 表中还可能包含下轮休整开始/结束的增量，曲线只回填本轮已结算的部分。
        const totals = this.roundTotals.get(this.battleRound);
        if (totals) {
          for (const [id, delta] of diffs) {
            const bond = this.acc.get(id);
            const held = (prepStartHeld.get(id) ?? 0) + (prepFinHeld.get(id) ?? 0);
            if (bond) totals[bond.bondId] = bond.total + delta - held;
          }
        }
        this.onRoundStart(nextRound);
      }
      if (prepStartHeld.size) {
        this.applyPrepStartAndGifts(prepStartHeld, activeBonds, prevRoster, nextRoster, prepStartGainMult);
        this.flushResidual(prepStartHeld, 'R15 休整开始校验差额');
      }
      if (prepFinHeld.size && nextPrepFinRoster) {
        const beforePf = this.buildRowsBeforeRemaining(rowsAfter, prepFinHeld);
        this.applyPrepFin(prepFinHeld, beforePf, rowsAfter, nextPrepFinRoster, false, 'R15 休整结束校验差额');
      }
      return;
    }

    // R1–R13：第一步，直接落账 c2s:339 精确上报（受服务端实际 diff 守恒约束）
    this.applyBattle339Fixed(remaining);

    // 第二步：先结算上回合 SERVER_BATTLE_FIN（夜莺/流明/折桠/乌啾）与「重点监护」
    if (this.hasRemaining(remaining)) {
      const bfPred = new Map<number, PredictedHit[]>();
      this.predictBattleFin(this.battleBoardSnap, activeBonds, bfPred);
      // 若同时含下回合 SERVER_PREP_START（及跨休整时的确定性 SERVER_PREP_FIN），先预留额度，避免弹性 battle_fin 吃掉下回合增量
      const nextReserve = new Map<number, number>();
      if (includeNextPrepStart) {
        const psPred = new Map<number, PredictedHit[]>();
        this.predictPrepStart(this.battleBoardSnap, activeBonds, psPred, prepStartGainMult);
        for (const [bid, hits] of psPred) {
          const sum = hits.reduce((s, h) => s + h.amount, 0);
          if (sum > 0) nextReserve.set(bid, sum);
        }
      }
      if (nextPrepFinRoster) {
        const pfRes = this.computeDeterministicPrepFinReserve(
          nextPrepFinRoster, rowsBefore, rowsAfter, remaining, nextReserve,
        );
        for (const [bid, sum] of pfRes) {
          if (sum > 0) nextReserve.set(bid, (nextReserve.get(bid) ?? 0) + sum);
        }
      }
      const forBattleFin = new Map<number, number>();
      for (const [bid, rem] of remaining) {
        const res = nextReserve.get(bid) ?? 0;
        const avail = Math.max(0, rem - res);
        if (avail > 0) forBattleFin.set(bid, avail);
      }
      this.reconcilePredictions(forBattleFin, bfPred, 'verified', false);
      // 回写 battle_fin 消耗掉的量
      for (const [bid, rem] of remaining) {
        const res = nextReserve.get(bid) ?? 0;
        const availBefore = Math.max(0, rem - res);
        const availAfter = forBattleFin.get(bid) ?? 0;
        const used = availBefore - availAfter;
        if (used > 0) remaining.set(bid, rem - used);
      }
    }

    // 第三步：若切换到了新回合，清空回合计数，再结算新回合的 SERVER_PREP_START 与回合初送卡
    if (nextRound != null) this.onRoundStart(nextRound);

    if (includeNextPrepStart && this.hasRemaining(remaining)) {
      this.applyPrepStartAndGifts(remaining, activeBonds, prevRoster, nextRoster, prepStartGainMult);
    }

    // 第四步：若是跨休整直入下一场战斗，用关闭无界弹性的 prep_fin 结算新回合休整结束
    if (nextPrepFinRoster && this.hasRemaining(remaining)) {
      const beforePf = this.buildRowsBeforeRemaining(rowsAfter, remaining);
      this.applyPrepFin(remaining, beforePf, rowsAfter, nextPrepFinRoster, false, null);
    }

    // 第五步：检查策略「重点监护」（战斗开始时随机选各等阶干员 +1/+2/+3）；跨休整路径不复用旧回合阵容二次吸收
    if (!nextPrepFinRoster && this.hasRemaining(remaining)) {
      this.consumeFocusCareIfApplicable(remaining, this.battleBoardSnap, activeBonds, this.battleCommandId);
    }

    this.flushResidual(remaining, nextPrepFinRoster ? '跨休整重连校验差额' : `R${this.battleRound} 战后结算校验差额`);
  }

  /** 协防结束进入下一回合休整时，仅结算 SERVER_PREP_START + 回合开始送卡。 */
  private attributePrepStartOnly(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsNow: Map<number, BondState>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
  ): void {
    const remaining = new Map(diffs);
    const activeBonds = this.getActiveBondIds(rowsNow);
    const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);
    const gainMult = this.getInvestGainMultiplier(rowsBefore, invAllyBonus);
    this.applyPrepStartAndGifts(remaining, activeBonds, prevRoster, nextRoster, gainMult);
    this.flushResidual(remaining, '休整开始校验差额');
  }

  private applyPrepStartAndGifts(
    remaining: Map<number, number>,
    activeBonds: Set<string>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
    gainMult = 1,
  ): void {
    const board = prevRoster?.board.length ? prevRoster.board : (this.battleBoardSnap.length ? this.battleBoardSnap : (nextRoster?.board ?? []));
    const pred = new Map<number, PredictedHit[]>();
    this.predictPrepStart(board, activeBonds, pred, gainMult);
    this.reconcilePredictions(remaining, pred, 'verified', false);

    if (this.hasRemaining(remaining)) {
      const added = this.findAddedUnits(prevRoster, nextRoster);
      if (added.length) {
        const gpred = new Map<number, PredictedHit[]>();
        for (const u of added) this.predictUnitGain(u, activeBonds, gpred, undefined, gainMult);
        this.reconcilePredictions(remaining, gpred, 'verified', false);
      }
    }
  }

  private attributeGenericSync(
    diffs: Map<number, number>,
    rowsBefore: Map<number, BondState>,
    rowsNow: Map<number, BondState>,
    prevRoster: AttrRosterSnap | null,
    nextRoster: AttrRosterSnap | null,
  ): void {
    const remaining = new Map(diffs);
    const invAllyBonus = this.consumeAllyBuffsAndInvestDelta(remaining);
    const added = this.findAddedUnits(prevRoster, nextRoster);
    if (added.length && this.hasRemaining(remaining)) {
      const pred = new Map<number, PredictedHit[]>();
      const activeBonds = this.getActiveBondIds(rowsNow);
      for (const u of added) {
        const mult = this.getUnitGainMultiplier(u, rowsBefore, prevRoster, invAllyBonus);
        this.predictUnitGain(u, activeBonds, pred, undefined, mult);
      }
      this.reconcilePredictions(remaining, pred, 'verified', false);
    }
    this.flushResidual(remaining, '同步校验差额');
  }

  // =========================================================================
  // 守恒核对器：将预测命中列表与服务端实际增量逐盟约校验落账
  // =========================================================================
  private reconcilePredictions(
    remaining: Map<number, number>,
    preds: Map<number, PredictedHit[]>,
    confidence: AttributionConfidence,
    allowSubsetMatch: boolean,
    allowUnboundedFlex = true,
  ): number {
    let totalApplied = 0;
    for (const [bid, hits] of preds) {
      let rem = remaining.get(bid) ?? 0;
      if (rem <= 0 || !hits.length) continue;

      const fixedHits = hits.filter((h) => h.minAmount == null);
      const flexHits = hits.filter((h) => h.minAmount != null);
      const fixedSum = fixedHits.reduce((s, h) => s + h.amount, 0);

      // 情况 1：纯确定预测且总和恰好等于（或小于等于）实际 diff
      if (flexHits.length === 0) {
        if (fixedSum <= rem) {
          for (const h of fixedHits) {
            if (h.amount <= 0) continue;
            this.record(bid, {
              key: h.key,
              kind: h.kind,
              name: h.name,
              av: h.av,
              channel: h.channel,
              confidence,
              stacks: h.amount,
              note: h.note,
            });
            rem -= h.amount;
            totalApplied += h.amount;
          }
          remaining.set(bid, rem);
          continue;
        }
        // 子集精确匹配（例如同回合刷新时场上有 2 个复奏但只有 1 个未用过首刷额度）
        if (allowSubsetMatch || fixedHits.length <= 8) {
          const subset = findExactSubset(fixedHits, rem);
          if (subset) {
            for (const h of subset) {
              this.record(bid, {
                key: h.key,
                kind: h.kind,
                name: h.name,
                av: h.av,
                channel: h.channel,
                confidence,
                stacks: h.amount,
                note: h.note,
              });
              rem -= h.amount;
              totalApplied += h.amount;
            }
            remaining.set(bid, rem);
            continue;
          }
        }
        // 若所有候选是同一来源（如合精锐同时看到新普通+新精锐），且单条命中 <= rem，只取匹配那条
        const sameKey = new Set(fixedHits.map((h) => h.key)).size === 1;
        if (sameKey) {
          const exactOne = fixedHits.find((h) => h.amount === rem);
          const pick = exactOne ?? fixedHits[0];
          const use = Math.min(rem, pick.amount);
          this.record(bid, {
            key: pick.key,
            kind: pick.kind,
            name: pick.name,
            av: pick.av,
            channel: pick.channel,
            confidence,
            stacks: use,
            note: pick.note,
          });
          remaining.set(bid, rem - use);
          totalApplied += use;
        }
        continue;
      }

      // 情况 2：含可变量预测（如夜莺存活人数、折桠转化上限、风絮本回合获得人数、溯光星源消费资金）
      // 先扣除确定预测部分
      if (fixedSum <= rem) {
        for (const h of fixedHits) {
          if (h.amount <= 0) continue;
          this.record(bid, {
            key: h.key,
            kind: h.kind,
            name: h.name,
            av: h.av,
            channel: h.channel,
            confidence,
            stacks: h.amount,
            note: h.note,
          });
          rem -= h.amount;
          totalApplied += h.amount;
        }
      }
      if (rem > 0 && flexHits.length === 1) {
        // 唯一弹性候选：只要 rem 合法（是 step 整数倍且不超过上限/合理范围），直接精确反推并校验通过！
        const fh = flexHits[0];
        const step = fh.step ?? 1;
        const maxAllowed = Math.max(fh.amount, fh.minAmount ?? 0);
        // 对 round_gain_char / round_coin_cost 等可能因合并/中途计数偏小的情况，按 step 校验
        const effectiveCap =
          allowUnboundedFlex && fh.channel === 'prep_fin' && (fh.amount === 0 || rem > maxAllowed)
            ? rem
            : maxAllowed;
        if (rem % step === 0 && rem <= effectiveCap) {
          this.record(bid, {
            key: fh.key,
            kind: fh.kind,
            name: fh.name,
            av: fh.av,
            channel: fh.channel,
            confidence,
            stacks: rem,
            note: fh.note,
          });
          totalApplied += rem;
          rem = 0;
        } else if (fh.amount > 0 && fh.amount <= rem) {
          this.record(bid, {
            key: fh.key,
            kind: fh.kind,
            name: fh.name,
            av: fh.av,
            channel: fh.channel,
            confidence,
            stacks: fh.amount,
            note: fh.note,
          });
          totalApplied += fh.amount;
          rem -= fh.amount;
        }
      } else if (rem > 0 && flexHits.length > 1) {
        // 多个弹性候选：若按预测值之和刚好 <= rem，直接采用预测值；
        // 若共享上限/资源池（例如乌啾 + 折桠共享本场临时层数 tempAvail）导致 flexSum > rem >= flexMinSum，
        // 在严格遵守各候选 [minAmount..amount] 与 step 步长约束下按序分配，凑不齐则保留残差。
        const flexSum = flexHits.reduce((s, h) => s + h.amount, 0);
        const flexMinSum = flexHits.reduce((s, h) => s + (h.minAmount ?? 0), 0);
        if (flexSum > 0 && flexSum <= rem) {
          for (const fh of flexHits) {
            if (fh.amount <= 0) continue;
            this.record(bid, {
              key: fh.key,
              kind: fh.kind,
              name: fh.name,
              av: fh.av,
              channel: fh.channel,
              confidence,
              stacks: fh.amount,
              note: fh.note,
            });
            totalApplied += fh.amount;
            rem -= fh.amount;
          }
        } else if (flexSum > rem && rem >= flexMinSum) {
          const alloc = flexHits.map((h) => h.minAmount ?? 0);
          let left = rem - flexMinSum;
          for (let i = 0; i < flexHits.length && left > 0; i++) {
            const fh = flexHits[i];
            const step = fh.step ?? 1;
            const capAdd = Math.max(0, fh.amount - alloc[i]);
            const add = Math.min(capAdd, Math.floor(left / step) * step);
            alloc[i] += add;
            left -= add;
          }
          if (left === 0) {
            for (let i = 0; i < flexHits.length; i++) {
              const fh = flexHits[i];
              const amt = alloc[i];
              if (amt <= 0) continue;
              this.record(bid, {
                key: fh.key,
                kind: fh.kind,
                name: fh.name,
                av: fh.av,
                channel: fh.channel,
                confidence,
                stacks: amt,
                note: fh.note,
              });
              totalApplied += amt;
              rem -= amt;
            }
          }
        }
      }
      remaining.set(bid, rem);
    }
    return totalApplied;
  }

  private consumePendingAllyBuffs(remaining: Map<number, number>): void {
    if (!this.pendingAllyBuffs.length) return;
    const kept: typeof this.pendingAllyBuffs = [];
    for (const buff of this.pendingAllyBuffs) {
      const matchedBids = buff.bonds
        .map((b) => this.getBondIdentifier(b))
        .filter((id): id is number => id != null && (remaining.get(id) ?? 0) >= buff.count);
      if (matchedBids.length > 0) {
        for (const bid of matchedBids) {
          this.record(bid, {
            key: `allybuff:${buff.name}`,
            kind: 'allybuff',
            name: buff.name,
            channel: 'allybuff',
            confidence: 'exact',
            stacks: buff.count,
          });
          remaining.set(bid, (remaining.get(bid) ?? 0) - buff.count);
        }
      } else {
        kept.push(buff);
      }
    }
    this.pendingAllyBuffs = kept;
  }

  private consumeFocusCareIfApplicable(
    remaining: Map<number, number>,
    board: AttrUnitSnap[],
    activeBonds: Set<string>,
    cmdId: string | null = this.currentCommandId,
  ): void {
    if (!cmdId || !this.rules) return;
    const band = this.rules.bands[cmdId];
    if (!band || band.timing !== 'battle_start_random') return;
    const step = band.count;
    // 场上最多出现多少种不同等阶
    const tiers = new Set(board.map((u) => u.lv));
    const maxPicks = tiers.size;
    if (maxPicks <= 0) return;
    // 重点监护的每个被抽干员给自身所有已激活盟约 +step，因此剩余增量必然是 step 的整数倍且由场上某干员携带
    const boardActiveBondIds = new Set<number>();
    for (const u of board) {
      for (const b of this.getUnitBonds(u)) {
        if (!activeBonds.has(b)) continue;
        const id = this.getBondIdentifier(b);
        if (id != null) boardActiveBondIds.add(id);
      }
    }
    for (const [bid, d] of [...remaining]) {
      if (d <= 0 || !boardActiveBondIds.has(bid)) continue;
      if (d % step === 0 && d <= maxPicks * step) {
        this.record(bid, {
          key: `band:${band.name}`,
          kind: 'band',
          name: band.name,
          channel: 'command',
          confidence: 'verified',
          stacks: d,
        });
        remaining.set(bid, 0);
      }
    }
  }

  private findBossCandidates(bondId: string, board: AttrUnitSnap[]): string[] {
    const out = new Set<string>();
    for (const u of board) {
      const ownBonds = this.getUnitBonds(u);
      for (const g of this.getGarrisons(u.chess)) {
        if (g.eventType === 'IN_BATTLE' && g.effectType === 'ADD_BOND') {
          const bb = g.bb;
          const targets =
            bb.bond_type === 'bond_self_chess' || bb.bond_id === 'SELF' || !bb.bond_id
              ? ownBonds
              : splitBonds(bb.bond_id);
          if (targets.includes(bondId)) out.add(u.golden ? `${u.name}★` : u.name);
        } else if (g.eventType === 'SERVER_BATTLE_FIN') {
          const targets = g.bb.bond === 'SELF' ? ownBonds : splitBonds(g.bb.bond);
          if (targets.includes(bondId)) out.add(u.golden ? `${u.name}★` : u.name);
        }
      }
      // 阿戈尔盟约自身吞噬 / 崇高牺牲
      if (bondId === 'egirShip' && ownBonds.includes('egirShip')) {
        out.add(u.golden ? `${u.name}★` : u.name);
      }
    }
    return [...out];
  }

  private findAddedUnits(prev: AttrRosterSnap | null, next: AttrRosterSnap | null): AttrUnitSnap[] {
    if (!next) return [];
    const prevIds = new Set<number>();
    if (prev) {
      for (const u of [...prev.board, ...prev.bench]) prevIds.add(u.id);
    }
    return [...next.board, ...next.bench].filter((u) => !prevIds.has(u.id));
  }

  private hasRemaining(m: Map<number, number>): boolean {
    for (const v of m.values()) if (v > 0) return true;
    return false;
  }

  private flushResidual(remaining: Map<number, number>, note: string): void {
    for (const [bid, d] of remaining) {
      if (d <= 0) continue;
      this.record(bid, {
        key: 'residual:未归因',
        kind: 'residual',
        name: '未归因差额',
        channel: 'residual',
        confidence: 'residual',
        stacks: d,
        note,
      });
    }
  }

  private ensureBondAcc(identifier: number): InternalBondAcc {
    let acc = this.acc.get(identifier);
    if (!acc) {
      const info = this.bondByIdentifier.get(identifier);
      acc = {
        bondId: info?.bondId ?? `bond_${identifier}`,
        identifier,
        name: info?.name ?? `#${identifier}`,
        baseline: 0,
        total: 0,
        sources: new Map(),
        roundSources: new Map(),
        roundDelta: 0,
        prevRoundDelta: 0,
      };
      this.acc.set(identifier, acc);
    }
    return acc;
  }

  private record(
    target: number | InternalBondAcc,
    entry: {
      key: string;
      kind: AttributionSourceKind;
      name: string;
      av?: string;
      channel: AttributionChannel;
      confidence: AttributionConfidence;
      stacks: number;
      note?: string;
    },
  ): void {
    if (entry.stacks <= 0) return;
    const bond = typeof target === 'number' ? this.ensureBondAcc(target) : target;
    bond.roundDelta += entry.stacks;
    this.mergeInto(bond.sources, entry);
    this.mergeInto(bond.roundSources, entry);
  }

  private mergeInto(
    map: Map<string, InternalSourceAcc>,
    entry: {
      key: string;
      kind: AttributionSourceKind;
      name: string;
      av?: string;
      channel: AttributionChannel;
      confidence: AttributionConfidence;
      stacks: number;
      note?: string;
    },
  ): void {
    let cur = map.get(entry.key);
    if (!cur) {
      cur = {
        key: entry.key,
        kind: entry.kind,
        name: entry.name,
        av: entry.av,
        stacks: 0,
        confidence: entry.confidence,
        channels: {},
        notes: new Set(),
      };
      map.set(entry.key, cur);
    }
    cur.stacks += entry.stacks;
    if (!cur.av && entry.av) cur.av = entry.av;
    // 合并置信度时取更保守的一级（避免把 residual 标成 exact）
    if (confRank(entry.confidence) < confRank(cur.confidence)) {
      cur.confidence = entry.confidence;
    }
    cur.channels[entry.channel] = (cur.channels[entry.channel] ?? 0) + entry.stacks;
    if (entry.note) cur.notes.add(entry.note);
  }

  /**
   * 实时纯只读预测：基于当前阵容与激活盟约，分别计算
   * - prepStart：休整期进入（下回合开局 SERVER_PREP_START）预计叠层
   * - prepEnd：休整期结束（本回合开战前 SERVER_PREP_FIN）预计叠层
   */
  previewPredictedLayers(
    roster: AttrRosterSnap | null,
    rowsActive: Map<number, BondState>,
  ): PredictedLayersView {
    if (!roster || !this.rules) return { prepStart: [], prepEnd: [] };

    const activeBonds = this.getActiveBondIds(rowsActive);

    // 1. 休整期进入（SERVER_PREP_START）
    const psMap = new Map<number, PredictedHit[]>();
    this.predictPrepStart(roster.board, activeBonds, psMap, this.getInvestGainMultiplier(rowsActive));

    // 2. 休整期结束（SERVER_PREP_FIN + 助力 + 卫戍推荐信 + 强制休整）
    // 并列时随机选一个盟约加满本次层数。逐分支更新整数层数，避免把期望值
    // 当成下一次触发的真实层数。只有汇总展示时才按概率加权。
    let branches = [{ probability: 1, gains: new Map<number, number>() }];
    const highestHits = new Map<number, PredictedHit[]>();
    const { fixed: pfMap } = this.predictPrepFin(roster, rowsActive, (fixed, hit) => {
      const totals = new Map<number, number>();
      for (const [id, row] of rowsActive) {
        if (!row.active || !this.bondByIdentifier.get(id)?.stack) continue;
        const gain = (fixed.get(id) ?? []).reduce((sum, h) => sum + h.amount, 0);
        totals.set(id, row.stackCount + gain);
      }
      if (!totals.size) return;
      const weights = new Map<number, number>();
      branches = branches.flatMap(({ probability, gains }) => {
        const scores = [...totals].map(([id, base]) => ({ id, value: base + (gains.get(id) ?? 0) }));
        const max = Math.max(...scores.map(s => s.value));
        const leaders = scores.filter(s => s.value === max);
        const share = probability / leaders.length;
        return leaders.map(({ id }) => {
          weights.set(id, (weights.get(id) ?? 0) + share);
          return { probability: share, gains: new Map(gains).set(id, (gains.get(id) ?? 0) + hit.amount) };
        });
      });
      for (const [id, weight] of weights) {
        const hits = highestHits.get(id) ?? [];
        hits.push({ ...hit, amount: hit.amount * weight, randomTarget: weights.size > 1 });
        highestHits.set(id, hits);
      }
    });
    for (const [id, hits] of highestHits) pfMap.set(id, [...(pfMap.get(id) ?? []), ...hits]);

    const summarize = (map: Map<number, PredictedHit[]>): PredictedLayerGain[] => {
      const list: PredictedLayerGain[] = [];
      for (const [bid, hits] of map) {
        const info = this.bondByIdentifier.get(bid);
        if (!info) continue;
        let total = 0;
        const bySrc = new Map<string, number>();
        for (const h of hits) {
          if (h.amount <= 0) continue;
          total += h.amount;
          bySrc.set(h.name, (bySrc.get(h.name) ?? 0) + h.amount);
        }
        if (total <= 0) continue;
        const sources = [...bySrc.entries()]
          .map(([name, layers]) => ({ name, layers }))
          .sort((a, b) => b.layers - a.layers || a.name.localeCompare(b.name, 'zh-CN'));
        const randomSources = [...new Set(hits.filter(h => h.randomTarget).map(h => h.name))];
        list.push({
          ...(randomSources.length ? { randomSources } : {}),
          bondId: info.bondId,
          identifier: bid,
          name: info.name,
          layers: total,
          sources,
        });
      }
      list.sort((a, b) => b.layers - a.layers || a.identifier - b.identifier);
      return list;
    };

    return {
      prepStart: summarize(psMap),
      prepEnd: summarize(pfMap),
    };
  }

  /** 生成不可变、适合 ViewState 与 MatchReview 的结构化视图。 */
  snapshot(): AttributionSummaryView {
    let totalTracked = 0;
    let totalVerified = 0;
    let totalBoss = 0;
    let totalResidual = 0;
    const bonds: BondAttributionView[] = [];

    const toEntries = (m: Map<string, InternalSourceAcc>): AttributionEntry[] =>
      [...m.values()]
        .map((s) => ({
          key: s.key,
          kind: s.kind,
          name: s.name,
          ...(s.av ? { av: s.av } : {}),
          stacks: s.stacks,
          confidence: s.confidence,
          channels: { ...s.channels },
          ...(s.notes.size ? { note: [...s.notes].join('；') } : {}),
        }))
        .sort((a, b) => b.stacks - a.stacks || a.name.localeCompare(b.name, 'zh-CN'));

    // 战斗进行中尚未落账前，叠加展示由 c2s:339 实时上报的未结算叠层（不修改 total/sources，严守总账守恒）
    const liveFixedById = new Map<number, number>();
    const liveTempById = new Map<number, number>();
    if (this.inBattle && !this.battleSettledInAssist) {
      for (const [bid, bySrc] of this.battle339Fixed) {
        let sum = 0;
        for (const s of bySrc.values()) sum += s.delta;
        if (sum > 0) liveFixedById.set(bid, sum);
      }
      for (const [bid, delta] of this.battleTemp) {
        if (delta > 0) liveTempById.set(bid, delta);
      }
    }

    for (const confirmed of this.acc.values()) {
      const acc = this.bossPreview.get(confirmed.identifier) ?? confirmed;
      const sources = toEntries(acc.sources);
      const roundSources = toEntries(acc.roundSources);
      const tracked = sources.reduce((s, e) => s + e.stacks, 0);
      const liveDelta = liveFixedById.get(acc.identifier) ?? 0;
      const liveTemp = liveTempById.get(acc.identifier) ?? 0;
      liveFixedById.delete(acc.identifier);
      liveTempById.delete(acc.identifier);
      if (acc.total <= 0 && tracked <= 0 && liveDelta <= 0 && liveTemp <= 0) continue;

      let verified = 0;
      let boss = 0;
      let residual = 0;
      for (const e of sources) {
        if (e.confidence === 'exact' || e.confidence === 'verified') verified += e.stacks;
        else if (e.confidence === 'boss') boss += e.stacks;
        else residual += e.stacks;
      }

      totalTracked += tracked;
      totalVerified += verified;
      totalBoss += boss;
      totalResidual += residual;

      bonds.push({
        bondId: acc.bondId,
        identifier: acc.identifier,
        name: acc.name,
        total: acc.total,
        baseline: acc.baseline,
        tracked,
        roundDelta: acc.roundDelta,
        ...(acc.prevRoundDelta > 0 ? { prevRoundDelta: acc.prevRoundDelta } : {}),
        ...(liveDelta > 0 ? { liveBattleDelta: liveDelta } : {}),
        ...(liveTemp > 0 ? { liveBattleTempDelta: liveTemp } : {}),
        verifiedStacks: verified,
        bossStacks: boss,
        residualStacks: residual,
        sources,
        roundSources,
      });
    }

    // 首次在本场战斗中叠层的盟约（尚未进入 this.acc）也即时呈现在实时叠层视图中
    const extraLiveIds = new Set<number>([...liveFixedById.keys(), ...liveTempById.keys()]);
    for (const bid of extraLiveIds) {
      const info = this.bondByIdentifier.get(bid);
      if (!info) continue;
      const liveDelta = liveFixedById.get(bid) ?? 0;
      const liveTemp = liveTempById.get(bid) ?? 0;
      if (liveDelta <= 0 && liveTemp <= 0) continue;
      bonds.push({
        bondId: info.bondId,
        identifier: bid,
        name: info.name,
        total: 0,
        baseline: 0,
        tracked: 0,
        roundDelta: 0,
        ...(liveDelta > 0 ? { liveBattleDelta: liveDelta } : {}),
        ...(liveTemp > 0 ? { liveBattleTempDelta: liveTemp } : {}),
        verifiedStacks: 0,
        bossStacks: 0,
        residualStacks: 0,
        sources: [],
        roundSources: [],
      });
    }

    bonds.sort((a, b) => b.total - a.total || b.tracked - a.tracked || (b.liveBattleDelta ?? 0) - (a.liveBattleDelta ?? 0) || a.identifier - b.identifier);

    const roundHistory: AttributionRoundPoint[] = [...this.roundTotals.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([round, totals]) => ({ round, totals: { ...totals } }));

    const bossPoint = roundHistory.find(p => p.round === this.battleRound);
    if (bossPoint) {
      for (const bond of this.bossPreview.values()) bossPoint.totals[bond.bondId] = bond.total;
    }

    return {
      ...(this.inBattle && !this.battleSettledInAssist && this.liveUnitsActive ? {
        liveBattleUnits: [...this.battle339ByUnit.values()].map(({ bonds, ...unit }) => ({
          ...unit,
          bonds: [...bonds].map(([id, stacks]) => {
            const info = this.bondByIdentifier.get(id);
            return { bondId: info?.bondId ?? String(id), name: info?.name ?? String(id), stacks };
          }),
        })),
      } : {}),
      hasBaseline: this.hasBaseline,
      totalTracked,
      totalVerified,
      totalBoss,
      totalResidual,
      prevRound: this.prevRound,
      bonds,
      roundHistory,
    };
  }
}

/** 小规模子集和求解（最多 8 个候选），用于刷新双复奏等部分触发场景。 */
function findExactSubset(hits: PredictedHit[], target: number): PredictedHit[] | null {
  const n = hits.length;
  if (n === 0 || n > 12) return null;
  const limit = 1 << n;
  for (let mask = 1; mask < limit; mask++) {
    let sum = 0;
    for (let i = 0; i < n; i++) {
      if (mask & (1 << i)) sum += hits[i].amount;
    }
    if (sum === target) {
      const out: PredictedHit[] = [];
      for (let i = 0; i < n; i++) if (mask & (1 << i)) out.push(hits[i]);
      return out;
    }
  }
  return null;
}
