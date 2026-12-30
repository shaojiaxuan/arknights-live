/**
 * 对局结构化复盘提取器：将一条 .jsonl 录包喂给 LiveEngine，
 * 输出供「复盘与攻略工作台」可视化浏览、勾选编排、生成小红书/B站套图，
 * 以及后续二期视频剪辑复用的结构化复盘数据（MatchReview）。
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { FinanceLedger, type Finance } from './finance';
import { localResult } from './match-result';
import type { AssistanceView } from './assistance';
import type { AttributionSummaryView } from './attribution';
import { baseChessKey, chessName, cleanChessText, type ChessData } from './chess';
import type { DamageRound } from './combat';
import {
  BanSurvivorView,
  BoardView,
  CovenantView,
  EnemyPoolView,
  LiveEngine,
  PlayerProfileView,
  Step,
  ShopProduct,
  ViewState,
  detectSeat,
} from './engine';
import { listRecords, readRecord, type MatchRecord } from './record';
import { resolveChessData } from './version';
import { checkPathUnder, findCompanionVideo } from './record-media';

export interface ReviewEvent {
  id: string;
  /** 相对对局起点 t0 的毫秒偏移（供二期视频按时间戳裁剪） */
  tMs: number;
  absT: number;
  kind: 'decision' | 'upgrade' | 'merge' | 'pick' | 'command' | 'mark' | 'result' | 'assist' | 'buy' | 'equip';
  label: string;
  detail: string;
  /** 默认是否勾选为该回合关键要点 */
  key: boolean;
}

export interface ReviewShop {
  /** fromChoice：从寻呼等免费候选里拿的，不是从商店货架买的。 */
  actions: Array<{ kind: 'buy' | 'sell' | 'pick'; product: ShopProduct; fromChoice?: boolean }>;
  refreshes: number;
  openingTerm: number | null;
  /** times：本回合新刷出的张数；0 表示全是上回合锁定留下的。 */
  seen: Array<ShopProduct & { times: number }>;
}

type ShelfCell = { i: number; chess?: number | null; p: number };

/** 逐次对比货架，找出新刷出的格子。重复同步、购买后剩余、锁定保留和三选一后复原都不算新刷出。 */
export class ShelfTracker {
  private shelf = new Map<number, number | null | undefined>();
  private refreshed = false;
  /** 当前显示的是寻呼、信标等给出的免费候选（不足 3 张时引擎按普通货架处理）。 */
  choosing = false;

  refresh(): void {
    this.refreshed = true;
  }

  sync<T extends ShelfCell>(cells: T[]): T[] {
    if (!cells.length) return [];
    const added = cells.filter((c) => this.refreshed || this.shelf.get(c.i) !== c.chess);
    this.choosing = !this.refreshed && added.length > 0 && cells.length <= 3 && cells.every((c) => c.p === 0);
    if (this.choosing) return [];
    this.shelf = new Map(cells.map((c) => [c.i, c.chess]));
    this.refreshed = false;
    return added;
  }
}

export interface ReviewRoundSummary {
  /** 结算步骤可能随下一回合首帧发出，不能用最后一次开战快照冒充。 */
  settledHp: number | null;
  term: number | null;
  goldStart: number | null;
  goldEnd: number | null;
  hpStart: number | null;
  hpEnd: number | null;
  hpLoss: number;
  kills: number | null;
  leaks: number | null;
  assistTotal: number | null;
  /** 本回合完整协防明细（含每名玩家漏怪与类别、前后场兜底者与分别兜住数、干员击杀归属、仍漏/超时） */
  assist: AssistanceView | null;
  /** 联机回合进入过协防，但明细缺失或未结算。全队无人漏怪或人人漏怪时没有协防阶段，不算缺失 */
  assistMissing?: boolean;
  enemyType: string | null;
  enemyTypeName: string | null;
  enemyTotal: number;
  bossName: string | null;
  bossId: string | null;
  bossEnemyId: string | null;
  bountyName: string | null;
  commandBand: string | null;
  commandName: string | null;
  activeBonds: Array<{ id: string; name: string; tier: number; count: number; stackCount: number | null }>;
  /** 本回合含作战期间达到的各激活盟约峰值层数（R15 实机峰值展示用） */
  peakBonds: Array<{ id: string; name: string; tier: number; count: number; stackCount: number | null }>;
}

export interface ReviewRoundChanges {
  addedBoard: string[];
  removedBoard: string[];
  newElites: string[];
  newEquips: string[];
  termUp: boolean;
  commandChanged: string | null;
  decisions: Array<{ kind: string; pick: string; detail: string; alternatives: string[] }>;
}

export interface ReviewRound {
  finance?: Finance;
  round: number;
  isBoss: boolean;
  /** 回合起始/开战/结束相对毫秒（供二期视频高光剪辑对齐） */
  startMs: number;
  battleStartMs: number | null;
  endMs: number;
  /** 最具代表性的战前/开战阵型完整状态（用于渲染实景棋盘与出怪路线） */
  preBattleState: ViewState;
  summary: ReviewRoundSummary;
  shop: ReviewShop;
  changes: ReviewRoundChanges;
  events: ReviewEvent[];
  tags: string[];
  recommended: boolean;
  recommendReason: string;
}

export interface ReviewOperator {
  name: string;
  av: string;
  tier: number;
  elite: boolean;
  isDiy: boolean;
  /** 若为预备/补位干员，记录被替换的原干员名 */
  standInFor?: string;
  equips: string[];
  firstRound: number;
  inFinalBoard: boolean;
  bossDamage: number;
  suggestedRole: string;
  bonds: string[];
  traitNormal: string;
  traitElite: string;
}

export interface ReviewStrategyInfo {
  id: string;
  band: string;
  name: string;
  desc: string;
  initialBandId?: string;
  initialBand?: string;
  switched: Array<{ round: number; id: string; band: string; name: string; desc: string }>;
  roundCommands?: Array<{ round: number; id: string; band: string; name: string; desc: string }>;
}

export interface ReviewCovenantCatalogItem {
  id: string;
  name: string;
  tiers: number[];
  stack: boolean;
  bench: boolean;
  isFaction: boolean;
  desc: string;
  shortDesc: string;
  activeInMatch: boolean;
  tierInMatch: number;
  stackInMatch: number | null;
  peakStackInMatch: number;
  members: Array<{ name: string; av: string; tier: number; played: boolean; inFinal: boolean }>;
}

export interface ReviewBondSeries {
  id: string;
  name: string;
  tier: number;
  isFaction: boolean;
  bench: boolean;
  peak: number;
  finalStack: number;
  points: Array<{ round: number; stack: number }>;
}

export interface ReviewUpgradeStep {
  round: number;
  term: number;
  gold: number | null;
  hp: number | null;
  defaultNote: string;
  board: Array<{ name: string; av: string; tier: number; elite: boolean; equips: string[] }>;
  bonds: Array<{ id: string; name: string; tier: number; count: number; stackCount: number | null }>;
}

export interface ReviewSuggestedTip {
  tag: '避坑' | '运营' | '站位' | '装备';
  text: string;
}

export interface LocalHistoryMatchItem {
  interrupted?: boolean;
  /** 最后回合之前完全没有录到的回合，例如中途才开始抓包 */
  missing?: number[];
  durationMs?: number;
  openingBand: string;
  soloLeaks: number | null;
  coopLeaks: number | null;
  cover: number | null;
  /** 本机玩家的昵称与编号，来自开局 300 包；中途抓包时没有 */
  player?: { nick: string; nickNum: string };
  spent: number | null;
  /** spent 中未能对应到操作的差额（G），0 表示完全对上 */
  spentGap?: number;
  refresh: number | null;
  modeId: string | null;
  difficulty: string;
  finalHp: number | null;
  boss14: number | null;
  boss15: number | null;
  lineup: Array<{ name: string; av: string }>;
  /** 本局商店刷出的干员张数与买入张数，供总览抓取率 */
  grabs?: Array<{ name: string; av: string; seen: number; grabbed: number }>;
  file: string;
  name: string;
  date: string;
  ts: number;
  strategy: string;
  bonds: string[];
  bondDetails: Array<{ id: string; name: string; stack: number | null }>;
  bondAbbr: string;
  cleared: boolean;
  bossDefeatedTeam?: boolean;
  /** 进入隐秘 Boss 关（如 R15）但队伍生命归零未击杀；整局仍算通关。 */
  secretFailed?: boolean;
  maxRound: number;
  topBondId: string;
  topBondName: string;
  topStack: number;
  bossDamage: number;
  sameBuild: boolean;
}

export interface LocalHistorySummary {
  totalMatches: number;
  sameBuildCount: number;
  wins: number;
  winRate: number | null;
  sameBuildWins: number;
  sameBuildWinRate: number | null;
  bestStackBond: string;
  bestStack: number;
  bestBossDamage: number;
  primaryBondId: string;
  primaryBondName: string;
  strategyBand: string;
  recent: LocalHistoryMatchItem[];
  allMatches: LocalHistoryMatchItem[];
}

export interface ReviewCurvePoint {
  round: number;
  term: number | null;
  hp: number | null;
  gold: number | null;
  boardCount: number;
  topBondStack: number | null;
}

export interface ReviewEquipmentCatalogItem {
  name: string;
  desc: string;
}

export interface ReviewOperatorCatalogItem {
  name: string;
  av: string;
  tier: number;
  bonds: string[];
  traitNormal: string;
  traitElite: string;
}

export interface ReviewAssistSeatSummary {
  seat: number;
  /** 本局累计漏进协防的怪数 */
  leakedIntoAssist: number;
  /** 协防累计帮其兜住的怪数 */
  savedByAssist: number;
  /** 协防后仍进蓝门的怪数 */
  finalLeaks: number;
  /** 协防倒计时结束超时未清的怪数 */
  timeoutLeaks: number;
  /** 作为兜底者出战的回合数 */
  defendRounds: number;
  frontRounds: number;
  backRounds: number;
  soloRounds: number;
  /** 作为兜底者帮全队兜住的总怪数 */
  caughtForTeam: number;
}

export interface ReviewAssistMatchSummary {
  rounds: number;
  totalEscaped: number;
  totalCaught: number;
  totalLeaked: number;
  totalTimeout: number;
  bySeat: ReviewAssistSeatSummary[];
}

export interface ReviewTeamProfile {
  seat: number;
  isMe: boolean;
  profile: PlayerProfileView | null;
}

export interface MatchReview {
  schema: 1;
  meta: {
    file: string;
    name: string;
    createdAt: string;
    durationMs: number;
    t0: number;
    gameVersion: string | null;
    modeId: string | null;
    modeName: string;
    mapId: string | null;
    mapCode: string;
    mySeat: number | null;
    maxRound: number;
    interrupted?: boolean;
    cleared: boolean;
    bossDefeatedTeam?: boolean;
    /** 进入隐秘 Boss 关（如 R15）但队伍生命归零未击杀；整局仍算通关。 */
    secretFailed?: boolean;
    finalHp: number | null;
    finalTerm: number | null;
    videoFile: string | null;
  };
  strategy: ReviewStrategyInfo | null;
  /** 本局全队玩家档案（座位 1–4、是否本机、300 包昵称/#编号/头像/名片/初始策略） */
  teamProfiles: ReviewTeamProfile[];
  enemyPool: EnemyPoolView | null;
  finalState: ViewState;
  finalBonds: CovenantView[];
  /** 本机全对局盟约层数归因汇总（精确协议 + 规则推演守恒校验 + Boss 战标注） */
  covenantAttribution: AttributionSummaryView | null;
  covenantCatalog: ReviewCovenantCatalogItem[];
  /** 被 Ban 盟约在常规卡池里的全部干员（1→6 阶），减去 `banPool` 的剩余干员即为本局被 Ban 的干员 */
  banMembers: Record<string, BanSurvivorView[]>;
  equipmentCatalog: ReviewEquipmentCatalogItem[];
  operatorCatalog: ReviewOperatorCatalogItem[];
  bondSeries: ReviewBondSeries[];
  upgradeSteps: ReviewUpgradeStep[];
  suggestedStages: { early: number | null; mid: number | null; late: number | null };
  bossFocusRound: number | null;
  suggestedTips: ReviewSuggestedTip[];
  operators: ReviewOperator[];
  damage: DamageRound[];
  /** 全对局协防回合明细（按回合升序） */
  assistances: AssistanceView[];
  /** 全对局协防统计汇总（全队与各座位漏怪/兜底贡献） */
  assistSummary: ReviewAssistMatchSummary;
  curve: ReviewCurvePoint[];
  rounds: ReviewRound[];
}

const MODE_NAMES: Record<string, string> = {
  mode_training_2: '入门协议',
  mode_multi_funny: '标准模拟',
  mode_multi_normal: '险境模拟',
  mode_multi_hard: '绝境模拟',
  mode_multi_abyss: '终极模拟',
  mode_single_funny: '极速模拟',
};

export function formatModeName(modeId: string | null): string {
  if (!modeId) return '卫戍协议';
  if (MODE_NAMES[modeId]) return MODE_NAMES[modeId];
  const single = /^mode_single_(\d+)$/.exec(modeId);
  if (single) return `规程等级 ${single[1]}`;
  return modeId;
}

function formatMapCode(mapId: string | null): string {
  if (!mapId) return '';
  const m = /act3autochess_(m\d{2})$/i.exec(mapId);
  return m ? m[1].toUpperCase() : mapId;
}

function extractStampPrefix(name: string): string | null {
  const m = /^(\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2})/.exec(name);
  return m ? m[1] : null;
}

function loadMarkers(recordFile: string): Array<{ at: number; note: string }> {
  const dir = path.dirname(recordFile);
  const base = path.basename(recordFile, path.extname(recordFile));
  const markerPath = path.join(dir, 'markers', `${base}.jsonl`);
  const out: Array<{ at: number; note: string }> = [];
  try {
    if (!checkPathUnder(dir, fs.realpathSync.native(dir))(markerPath)) return [];
    for (const line of fs.readFileSync(markerPath, 'utf8').split('\n')) {
      if (!line.trim()) continue;
      try {
        const obj = JSON.parse(line);
        const at = Number(obj.at ?? obj.t);
        if (Number.isFinite(at) && at > 0) out.push({ at, note: String(obj.note ?? '').trim() });
      } catch {
        /* ignore malformed line */
      }
    }
  } catch {
    /* ignore */
  }
  return out;
}

function multisetDiff(next: string[], prev: string[]): string[] {
  const counts = new Map<string, number>();
  for (const x of prev) counts.set(x, (counts.get(x) ?? 0) + 1);
  const added: string[] = [];
  for (const x of next) {
    const c = counts.get(x) ?? 0;
    if (c > 0) counts.set(x, c - 1);
    else added.push(x);
  }
  return added;
}

function cloneState(s: ViewState): ViewState {
  // 去掉逐次伤害明细流（recent）与全 15 回合出怪计划（wavePlan），大幅减小 IPC 与存储体积
  const copy = JSON.parse(JSON.stringify({
    ...s,
    damage: s.damage?.map(r => ({ ...r, recent: [] })),
    wavePlan: Array.isArray(s.wavePlan) ? [] : s.wavePlan,
  })) as ViewState;
  return copy;
}

interface RoundBucket {
  assistPhase: boolean;
  settledHp: number | null;
  shop: ReviewShop;
  round: number;
  startAbs: number;
  battleStartAbs: number | null;
  endAbs: number;
  goldStart: number | null;
  hpStart: number | null;
  lastPrepState: ViewState | null;
  firstBattleState: ViewState | null;
  lastState: ViewState;
  kills: number | null;
  leaks: number | null;
  hpLoss: number;
  assistTotal: number | null;
  bossName: string | null;
  bossId: string | null;
  bossEnemyId: string | null;
  peakBondStacks: Map<string, number>;
  events: ReviewEvent[];
  decisions: Array<{ kind: string; pick: string; detail: string; alternatives: string[] }>;
}

export function buildMatchReview(record: MatchRecord, rawChess: ChessData, assetsDir?: string): MatchReview {
  const chess = resolveChessData(rawChess, record);
  const frames = record.frames;
  const t0 = frames.length ? frames[0].t : 0;
  const detected = detectSeat(frames);
  const seat = detected ?? record.header.seat ?? 4;
  const engine = new LiveEngine(chess, seat, detected !== null);
  const ledger = new FinanceLedger(chess, seat);

  const buckets = new Map<number, RoundBucket>();
  let eventSeq = 0;

  const ensureBucket = (round: number, at: number, st: ViewState): RoundBucket => {
    let b = buckets.get(round);
    if (!b) {
      b = {
        round,
        startAbs: at,
        battleStartAbs: null,
        endAbs: at,
        goldStart: st.gold,
        settledHp: null,
        shop: { actions: [], refreshes: 0, openingTerm: st.term, seen: [] },
        hpStart: st.hp,
        lastPrepState: null,
        firstBattleState: null,
        lastState: cloneState(st),
        kills: null,
        leaks: null,
        hpLoss: 0,
        assistTotal: null,
        assistPhase: false,
        bossName: null,
        bossId: null,
        bossEnemyId: null,
        peakBondStacks: new Map<string, number>(),
        events: [],
        decisions: [],
      };
      buckets.set(round, b);
    }
    return b;
  };

  const pushEvent = (b: RoundBucket, step: Step, key: boolean, kind: ReviewEvent['kind']): void => {
    b.events.push({
      id: `ev-${++eventSeq}`,
      tMs: Math.max(0, Math.round(step.at - t0)),
      absT: step.at,
      kind,
      label: step.label,
      detail: step.detail,
      key,
    });
  };

  let lastRound = 0;
  const shelf = new ShelfTracker();
  for (const f of frames) {
    const fromChoice = shelf.choosing;
    const previousShelf = engine.current.shop;
    const previousBoard = engine.current.board;
    const steps = engine.push(f);
    ledger.feed(f, engine.current);
    const st = engine.current;
    const round = st.round;
    if (round >= 1) {
      const b = ensureBucket(round, f.t, st);
      b.endAbs = Math.max(b.endAbs, f.t);
      if (b.shop.openingTerm == null && st.term != null) b.shop.openingTerm = st.term;
      // 只统计本回合实际同步的货架，免费候选不算商店出现。
      if (st.phase === 'prep' && !st.options && previousShelf !== st.shop) {
        const added = new Set(shelf.sync(st.shop));
        for (const cell of shelf.choosing ? [] : st.shop) {
          const { n, chess, av, kind, standInFor } = cell;
          if (chess == null) continue;
          let item = b.shop.seen.find((p) => p.chess === chess);
          if (!item) b.shop.seen.push((item = { n, chess, av, kind, standInFor, times: 0 }));
          if (added.has(cell)) item.times++;
        }
      }
      if (b.goldStart == null && st.gold != null) b.goldStart = st.gold;
      if (b.hpStart == null && st.hp != null) b.hpStart = st.hp;
      if (st.phase === 'prep') {
        const heartbeat = f.msg === 1 || f.msg === 2;
        if (!b.lastPrepState || (st.board.length && (!heartbeat || previousBoard !== st.board))) {
          b.lastPrepState = cloneState(st);
        }
      } else if (st.phase === 'battle') {
        if (b.battleStartAbs == null) b.battleStartAbs = f.t;
        if (!b.firstBattleState) b.firstBattleState = cloneState(st);
        // Boss 信息可能晚于开战首帧。只补元数据，保留真正的开战层数与站位。
        else if (st.boss?.round === round && !b.firstBattleState.boss) b.firstBattleState.boss = { ...st.boss };
      }
      if (st.phase === 'assist') b.assistPhase = true;
      if (st.assistance?.round === round && st.assistance.total > 0) {
        b.assistTotal = Math.max(b.assistTotal ?? 0, st.assistance.total);
      }
      if (st.boss?.round === round) {
        b.bossName = st.boss.name;
        b.bossId = st.boss.id;
        b.bossEnemyId = st.boss.enemyId || null;
      }
      for (const c of st.covenants || []) {
        if (c.active && c.stack && c.stackCount != null) {
          const prevPeak = b.peakBondStacks.get(c.id) ?? -1;
          if (c.stackCount > prevPeak) b.peakBondStacks.set(c.id, c.stackCount);
        }
      }
      // 完整战前快照已经另存时，仅需保留末帧的血量、等级及敌情兜底字段。
      // 逐帧深拷贝战斗伤害和全队信息会显著拖慢历史索引。
      if (b.firstBattleState || b.lastPrepState) {
        b.lastState.hp = st.hp;
        b.lastState.term = st.term;
        b.lastState.boss = st.boss && { ...st.boss };
        b.lastState.wave = st.wave && { ...st.wave };
        b.lastState.enemyPool = st.enemyPool && { ...st.enemyPool };
      } else b.lastState = cloneState(st);
      lastRound = Math.max(lastRound, round);
    }

    for (const s of steps) {
      // 作战结果/协防结算步骤有时在下一回合开始时或中途抓包首帧结算，优先归属到 label 里的原回合号
      const resRoundMatch = (s.kind === 'result' || s.kind === 'assist') ? /^第\s*(\d+)\s*回合/.exec(s.label) : null;
      const evRound = resRoundMatch ? Number(resRoundMatch[1]) : (s.state?.round || round);
      if (!evRound) continue;
      const b = ensureBucket(evRound, s.at, s.state ?? st);

      // 单局页需要包含低费干员；攻略时间线仍沿用原来的关键事件筛选。
      if (s.product && (s.kind === 'buy' || s.kind === 'sell' || s.kind === 'pick')) {
        b.shop.actions.push({
          kind: s.kind,
          product: s.product,
          ...(s.kind === 'buy' && fromChoice ? { fromChoice } : {}),
        });
      }
      if (s.kind === 'refresh') {
        b.shop.refreshes++;
        shelf.refresh();
      }

      if (s.kind === 'upgrade') {
        pushEvent(b, s, true, 'upgrade');
      } else if (s.kind === 'merge') {
        pushEvent(b, s, true, 'merge');
      } else if (s.kind === 'pick') {
        pushEvent(b, s, true, 'pick');
      } else if (s.kind === 'decision') {
        if (s.label.startsWith('你选了 ')) {
          const pick = s.label.slice('你选了 '.length).trim();
          const kind = /悬赏|特训/.test(s.detail) ? '悬赏' : /装备/.test(s.detail) ? '装备' : '决策';
          const pool = s.state.decision;
          const alternatives = pool?.round === evRound
            ? pool.options.map(o => o.name.trim()).filter(n => n && n !== pick) : [];
          b.decisions.push({ kind: pool?.kind === 'bounty' ? '悬赏' : kind, pick, detail: s.detail, alternatives });
          pushEvent(b, s, true, 'decision');
        }
      } else if (s.kind === 'command') {
        if (s.label.startsWith('指令 →') || s.label.startsWith('你选了 ')) {
          pushEvent(b, s, true, 'command');
        }
      } else if (s.kind === 'result') {
        const result = s.state.battle;
        if (result) {
          b.kills = result.kills;
          b.leaks = result.leaks;
          b.hpLoss = result.loss;
          b.settledHp = s.state.hp;
        }
        if ((b.leaks ?? 0) > 0 || b.hpLoss > 0) {
          pushEvent(b, s, true, 'result');
        }
      } else if (s.kind === 'assist') {
        pushEvent(b, s, /仍漏|超时未清/.test(s.detail), 'assist');
      } else if (s.kind === 'buy') {
        // 只收编 5 阶以上干员购买作为可选操作，避免低费打工刷屏
        const isHighCost = /\(([56])\s*金\)/.test(s.detail) || /购买\s*.+/.test(s.label);
        if (isHighCost && s.detail.includes('金')) {
          const cost = Number(/(\d+)\s*金/.exec(s.detail)?.[1] ?? 0);
          if (cost >= 5) pushEvent(b, s, false, 'buy');
        }
      } else if (s.kind === 'equip') {
        pushEvent(b, s, false, 'equip');
      }
    }
  }

  // 并入玩家在监听时按 F8 打下的标记点
  const markers = loadMarkers(record.file);
  const sortedBuckets = [...buckets.values()].sort((a, b) => a.round - b.round);
  for (const mk of markers) {
    let target = sortedBuckets.find((b) => mk.at >= b.startAbs && mk.at <= b.endAbs + 2000);
    if (!target) {
      target = sortedBuckets.filter((b) => b.startAbs <= mk.at).at(-1) ?? sortedBuckets[0];
    }
    if (!target) continue;
    target.events.push({
      id: `ev-${++eventSeq}`,
      tMs: Math.max(0, Math.round(mk.at - t0)),
      absT: mk.at,
      kind: 'mark',
      label: mk.note ? `打点 · ${mk.note}` : '手动打点',
      detail: '玩家在实战中标记的关键时刻',
      key: true,
    });
  }

  const finalSnapshot = cloneState(engine.current);
  const finalDamage = finalSnapshot.damage.map((d) => ({ ...d, recent: [] }));
  const finalAssistances: AssistanceView[] = finalSnapshot.assistances ?? [];
  const assistByRound = new Map<number, AssistanceView>(finalAssistances.map((a) => [a.round, a]));
  const assistSummary = summarizeAssistances(finalAssistances);
  const normalMax = finalSnapshot.enemyPool?.normalMax ?? 13;

  // 逐回合计算相对上一回合的变化、标签与推荐评分
  const rounds: ReviewRound[] = [];
  const curve: ReviewCurvePoint[] = [];
  let prevBoardNames: string[] = [];
  let prevElites = new Set<string>();
  let prevEquips = new Set<string>();
  let prevTerm: number | null = null;
  let prevCommand: string | null = null;

  for (const b of sortedBuckets) {
    // 优先采用刚进战斗（已锁定布阵与本回合敌情）或休整末期（有干员摆位）的快照
    const pre = (b.firstBattleState && (b.firstBattleState.board.length > 0 || !b.lastPrepState?.board.length))
      ? b.firstBattleState
      : (b.lastPrepState ?? b.lastState);
    // 若该回合在休整末期有敌情但进战后同步了完整波次，尽量保证波次存在
    if (!pre.wave && b.lastState.wave?.round === b.round) pre.wave = b.lastState.wave;
    if (!pre.boss && b.lastState.boss?.round === b.round) pre.boss = b.lastState.boss;

    const isBoss = b.round > normalMax || Boolean(b.bossId || pre.boss?.round === b.round);
    const boardNames = pre.board.map((u) => u.n);
    const addedBoard = prevBoardNames.length ? multisetDiff(boardNames, prevBoardNames) : boardNames.slice();
    const removedBoard = prevBoardNames.length ? multisetDiff(prevBoardNames, boardNames) : [];

    const curEliteNames = new Set<string>();
    for (const u of [...pre.board, ...pre.bench]) {
      if (u.star) curEliteNames.add(u.n);
    }
    const newElites = [...curEliteNames].filter((n) => !prevElites.has(n));

    const curEquipPairs = new Set<string>();
    const newEquips: string[] = [];
    for (const u of pre.board) {
      for (const eq of u.eqn || []) {
        if (!eq || eq.startsWith('#')) continue;
        const key = `${u.n}:${eq}`;
        curEquipPairs.add(key);
        if (!prevEquips.has(key)) newEquips.push(`${u.n}←${eq}`);
      }
    }

    const term = pre.term ?? b.lastState.term;
    const termUp = prevTerm != null && term != null && term > prevTerm;
    const cmdBand = pre.command?.band ?? null;
    const cmdName = pre.command?.name ?? null;
    const commandChanged = prevCommand && cmdName && cmdName !== prevCommand ? (cmdBand || cmdName) : null;

    const hpEnd = b.settledHp ?? b.lastState.hp ?? pre.hp;
    const hpLoss = b.hpLoss || (b.hpStart != null && hpEnd != null && b.hpStart > hpEnd ? b.hpStart - hpEnd : 0);
    const activeBonds = (pre.covenants || [])
      .filter((c) => c.active && c.count > 0)
      .sort((a, b2) => (b2.stackCount ?? 0) - (a.stackCount ?? 0))
      .map((c) => ({ id: c.id, name: c.name, tier: c.tier, count: c.count, stackCount: c.stackCount }));
    const peakBonds = (pre.covenants || [])
      .filter((c) => c.active && c.count > 0)
      .map((c) => {
        const peak = b.peakBondStacks.get(c.id);
        const sc = c.stack
          ? (peak != null ? Math.max(peak, c.stackCount ?? 0) : c.stackCount)
          : null;
        return { id: c.id, name: c.name, tier: c.tier, count: c.count, stackCount: sc };
      })
      .sort((a, b2) => (b2.stackCount ?? -1) - (a.stackCount ?? -1) || b2.tier - a.tier);

    const enemyType = !isBoss ? (pre.enemyPool?.currentType ?? b.lastState.enemyPool?.currentType ?? null) : null;
    const enemyTypeName = !isBoss ? (pre.enemyPool?.currentTypeName ?? b.lastState.enemyPool?.currentTypeName ?? null) : null;
    const enemyTotal = isBoss
      ? (pre.boss?.enemyTotal ?? b.lastState.boss?.enemyTotal ?? pre.wave?.total ?? 0)
      : (pre.wave?.total ?? 0);

    const assist = assistByRound.get(b.round) ?? null;
    const assistTotal = assist ? assist.total : b.assistTotal;
    const assistMissing = Boolean(finalSnapshot.modeId?.startsWith('mode_multi')) && (assist
      ? (assist.status !== 'settled' && assist.status !== 'timeout') || assist.pending > 0
      : b.assistPhase);

    const tags: string[] = [];
    if (isBoss) tags.push('Boss 战');
    if (termUp && term != null) tags.push(`升 ${term} 本`);
    if (newElites.length) tags.push(`精锐 ${newElites[0]}${newElites.length > 1 ? `等${newElites.length}名` : ''}`);
    if (enemyType === 'FLY') tags.push('飞行波');
    if (pre.bounty) tags.push(`悬赏·${pre.bounty.name}`);
    if (hpLoss > 0) tags.push(`掉血 -${hpLoss}`);
    if ((assistTotal ?? 0) > 0) tags.push(`协防 ${assistTotal}只`);
    if (b.events.some((e) => e.kind === 'mark')) tags.push('手动打点');

    // 去重并按时间排序本回合事件
    b.events.sort((a, c) => a.tMs - c.tMs);

    rounds.push({
      round: b.round,
      isBoss,
      startMs: Math.max(0, Math.round(b.startAbs - t0)),
      battleStartMs: b.battleStartAbs != null ? Math.max(0, Math.round(b.battleStartAbs - t0)) : null,
      endMs: Math.max(0, Math.round(b.endAbs - t0)),
      preBattleState: pre,
      shop: b.shop,
      summary: {
        settledHp: b.settledHp,
        term,
        goldStart: b.goldStart,
        goldEnd: pre.gold,
        hpStart: b.hpStart,
        hpEnd,
        hpLoss,
        kills: b.kills,
        leaks: b.leaks,
        assistTotal,
        assist,
        ...(assistMissing ? { assistMissing } : {}),
        enemyType,
        enemyTypeName,
        enemyTotal,
        bossName: b.bossName ?? pre.boss?.name ?? null,
        bossId: b.bossId ?? pre.boss?.id ?? null,
        bossEnemyId: b.bossEnemyId ?? pre.boss?.enemyId ?? null,
        bountyName: pre.bounty?.name ?? null,
        commandBand: cmdBand,
        commandName: cmdName,
        activeBonds,
        peakBonds,
      },
      changes: {
        addedBoard,
        removedBoard,
        newElites,
        newEquips,
        termUp,
        commandChanged,
        decisions: b.decisions,
      },
      events: b.events,
      tags,
      recommended: false,
      recommendReason: '',
    });

    curve.push({
      round: b.round,
      term,
      hp: hpEnd,
      gold: pre.gold,
      boardCount: pre.board.length,
      topBondStack: peakBonds.length ? (peakBonds[0].stackCount ?? null) : null,
    });

    prevBoardNames = boardNames;
    prevElites = curEliteNames;
    prevEquips = curEquipPairs;
    if (term != null) prevTerm = term;
    if (cmdName) prevCommand = cmdName;
  }

  // 智能挑选默认推荐回合：Boss 回合必选 + 常规回合按信息量挑 3~4 个（兼顾前中后期）
  const regularScored: Array<{ r: ReviewRound; score: number; reason: string }> = [];
  for (const r of rounds) {
    if (r.isBoss) {
      r.recommended = true;
      r.recommendReason = r.summary.bossName ? `首领决战 · ${r.summary.bossName}` : '首领决战';
      continue;
    }
    let score = 0;
    const reasons: string[] = [];
    if (r.events.some((e) => e.kind === 'mark')) { score += 6; reasons.push('手动打点'); }
    if (r.changes.termUp && (r.summary.term ?? 0) >= 4) { score += 4; reasons.push(`升 ${r.summary.term} 本节点`); }
    else if (r.changes.termUp) { score += 2; reasons.push(`升 ${r.summary.term} 本`); }
    if (r.changes.newElites.length) {
      const hasHigh = r.preBattleState.board.some((u) => u.star && u.lv >= 5 && r.changes.newElites.includes(u.n));
      score += hasHigh ? 4 : 2;
      reasons.push(`精锐成型(${r.changes.newElites[0]})`);
    }
    if (r.summary.hpLoss > 0) { score += 3; reasons.push(`掉血 -${r.summary.hpLoss}`); }
    if (r.summary.enemyType === 'FLY') { score += 2; reasons.push('飞行波站位'); }
    if (r.changes.addedBoard.length >= 2 && r.round >= 3) { score += 2; reasons.push('阵型大幅换代'); }
    if (r.changes.decisions.length) { score += 1; reasons.push('关键决策'); }
    if (r.round === normalMax && rounds.some((x) => x.isBoss)) { score += 1; reasons.push('进 Boss 前成型'); }
    if (score > 0) regularScored.push({ r, score, reason: reasons.slice(0, 2).join(' · ') });
  }
  regularScored.sort((a, b) => b.score - a.score || b.r.round - a.r.round);
  const maxRegular = rounds.some((r) => r.isBoss) ? 3 : 4;
  for (const item of regularScored.slice(0, maxRegular)) {
    item.r.recommended = true;
    item.r.recommendReason = item.reason;
  }
  if (rounds.length > 0 && !rounds.some((r) => r.recommended)) {
    const fallback = rounds.at(-1)!;
    fallback.recommended = true;
    fallback.recommendReason = fallback.round === 1 ? '开局阵型' : '最终定型';
  }

  // 汇总整局出战干员 + Boss 伤害归因
  const mySeat = finalSnapshot.mySeat;
  const bossDamageByKey = new Map<string, number>();
  const bossDamageByName = new Map<string, number>();
  for (const dr of finalDamage) {
    for (const op of dr.operators) {
      if (mySeat != null && op.seat !== mySeat) continue;
      if (!op.name || !(op.damage > 0)) continue;
      const bk = op.chess != null ? baseChessKey(chess, op.chess) : '';
      if (bk) bossDamageByKey.set(bk, (bossDamageByKey.get(bk) ?? 0) + op.damage);
      bossDamageByName.set(op.name, (bossDamageByName.get(op.name) ?? 0) + op.damage);
    }
  }

  const finalRound = rounds.at(-1);
  const finalBoardState = finalRound?.preBattleState ?? finalSnapshot;
  const origNameOf = (u: BoardView): string => u.standInFor || (u.c ? chessName(chess, u.c) : u.n);
  const opKeyOf = (u: BoardView): string => (u.c ? baseChessKey(chess, u.c) : '') || u.n;
  const finalBoardKeys = new Set(finalBoardState.board.map(opKeyOf));
  const finalOrigNames = new Set(finalBoardState.board.map(origNameOf));
  const playedOrigNames = new Set<string>();
  const opMap = new Map<string, ReviewOperator>();
  const absorbBoard = (board: BoardView[], round: number, isFinal: boolean): void => {
    for (const u of board) {
      const equips = (u.eqn || []).filter((e) => e && !e.startsWith('#'));
      const origName = origNameOf(u);
      playedOrigNames.add(origName);
      const traitInfo = chess.charTraits.get(origName) ?? chess.charTraits.get(u.n);
      const rawKey = chess.charIds.get(u.c) || '';
      const isDiy = rawKey.includes('_diy');
      const opKey = opKeyOf(u);
      const cur = opMap.get(opKey);
      if (!cur) {
        opMap.set(opKey, {
          name: u.n,
          av: u.av || traitInfo?.av || '',
          tier: u.lv || traitInfo?.tier || 0,
          elite: Boolean(u.star),
          isDiy,
          ...(u.standInFor ? { standInFor: u.standInFor } : {}),
          equips,
          firstRound: round,
          inFinalBoard: isFinal || finalBoardKeys.has(opKey),
          bossDamage: bossDamageByKey.get(opKey) ?? bossDamageByName.get(u.n) ?? 0,
          suggestedRole: '',
          bonds: traitInfo?.bonds ? [...traitInfo.bonds] : [],
          traitNormal: traitInfo?.normalDesc || '',
          traitElite: traitInfo?.eliteDesc || '',
        });
      } else {
        if (!cur.av && (u.av || traitInfo?.av)) cur.av = u.av || traitInfo?.av || '';
        if (u.lv > cur.tier) cur.tier = u.lv;
        if (u.star) cur.elite = true;
        if (isDiy) cur.isDiy = true;
        if (!cur.standInFor && u.standInFor) cur.standInFor = u.standInFor;
        if (round < cur.firstRound) cur.firstRound = round;
        if (!cur.bonds.length && traitInfo?.bonds?.length) cur.bonds = [...traitInfo.bonds];
        if (!cur.traitNormal && traitInfo?.normalDesc) cur.traitNormal = traitInfo.normalDesc;
        if (!cur.traitElite && traitInfo?.eliteDesc) cur.traitElite = traitInfo.eliteDesc;
        if (isFinal) {
          cur.inFinalBoard = true;
          if (equips.length) cur.equips = equips;
        } else if (equips.length && !cur.equips.length) {
          cur.equips = equips;
        }
      }
    }
  };
  for (const r of rounds) absorbBoard(r.preBattleState.board, r.round, r === finalRound);
  const operators = [...opMap.values()].sort(
    (a, b) =>
      Number(b.inFinalBoard) - Number(a.inFinalBoard) ||
      b.bossDamage - a.bossDamage ||
      Number(b.elite) - Number(a.elite) ||
      b.tier - a.tier ||
      a.firstRound - b.firstRound,
  );
  const topDamageCut = new Set(operators.filter((o) => o.inFinalBoard && o.bossDamage > 0).slice(0, 2));
  for (const op of operators) {
    if (!op.inFinalBoard) op.suggestedRole = '前期过渡';
    else if (topDamageCut.has(op)) op.suggestedRole = '核心输出';
    else if (op.elite && op.tier >= 5) op.suggestedRole = '精锐核心';
    else if (op.tier >= 5) op.suggestedRole = '高费主力';
    else op.suggestedRole = '成型组件';
  }

  // 汇总每条盟约在整局达到的峰值层数与历史曲线（R1–Rmax）
  const overallBondPeak = new Map<string, number>();
  const overallBondTier = new Map<string, number>();
  const bondPointsMap = new Map<string, Map<number, number>>();
  for (const r of rounds) {
    for (const pb of r.summary.peakBonds) {
      if (pb.tier > (overallBondTier.get(pb.id) ?? 0)) overallBondTier.set(pb.id, pb.tier);
      if (pb.stackCount != null) {
        if (pb.stackCount > (overallBondPeak.get(pb.id) ?? -1)) overallBondPeak.set(pb.id, pb.stackCount);
        let pts = bondPointsMap.get(pb.id);
        if (!pts) {
          pts = new Map<number, number>();
          bondPointsMap.set(pb.id, pts);
        }
        pts.set(r.round, pb.stackCount);
      }
    }
  }

  const finalBonds = (finalBoardState.covenants || [])
    .filter((c) => c.count > 0)
    .map((c) => {
      const peak = overallBondPeak.get(c.id);
      if (c.active && c.stack && peak != null && peak > (c.stackCount ?? 0)) {
        return { ...c, stackCount: peak };
      }
      return c;
    })
    .sort((a, b) => Number(b.active) - Number(a.active) || (b.stackCount ?? 0) - (a.stackCount ?? 0));

  const finalBondById = new Map(finalBonds.map((b) => [b.id, b]));
  const bondSeries: ReviewBondSeries[] = [];
  for (const [id, pts] of bondPointsMap.entries()) {
    const def = chess.bonds.get(id);
    if (!def || !def.stack) continue;
    const points = [...pts.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([round, stack]) => ({ round, stack }));
    const peak = Math.max(0, ...points.map((p) => p.stack));
    if (peak <= 0) continue;
    const finalStack = points.at(-1)?.stack ?? peak;
    bondSeries.push({
      id,
      name: def.name,
      tier: overallBondTier.get(id) ?? finalBondById.get(id)?.tier ?? 1,
      isFaction: FACTION_BONDS.has(id),
      bench: Boolean(def.bench),
      peak,
      finalStack,
      points,
    });
  }
  bondSeries.sort(
    (a, b) =>
      Number(b.isFaction) - Number(a.isFaction) ||
      Number(a.bench) - Number(b.bench) ||
      b.peak - a.peak ||
      b.tier - a.tier,
  );

  // 策略汇总（含开局初始策略、“追随者们”每回合随机指令与投机骰子中途切换）
  const myInitialBandId = engine.initialBandIdOf(mySeat);
  const initBand = myInitialBandId ? chess.bands.get(myInitialBandId) : undefined;
  let initSkillId = '';
  let initSkill: { n: string; b?: string; bid?: string; hp?: number; t: string; c: number; k: number; d: string } | undefined;
  if (myInitialBandId) {
    for (const [id, sk] of chess.skills.entries()) {
      if (sk.bid === myInitialBandId) {
        initSkillId = id;
        initSkill = sk;
        break;
      }
    }
  }

  const roundCommands: Array<{ round: number; id: string; band: string; name: string; desc: string }> = [];
  const strategyHistory: Array<{ round: number; id: string; band: string; name: string; desc: string }> = [];
  for (const r of rounds) {
    const cmd = r.preBattleState.command;
    if (!cmd || (!cmd.band && !cmd.name)) continue;
    const sk = cmd.id ? chess.skills.get(cmd.id) : undefined;
    const band = cmd.band || sk?.b || '';
    const name = cmd.name || sk?.n || '';
    const desc = cleanChessText(cmd.desc || sk?.d || '');
    roundCommands.push({ round: r.round, id: cmd.id || '', band, name, desc });
    const last = strategyHistory.at(-1);
    if (!last || last.id !== cmd.id || last.name !== name) {
      strategyHistory.push({ round: r.round, id: cmd.id || '', band, name, desc });
    }
  }

  let strategy: ReviewStrategyInfo | null = null;
  if (myInitialBandId === 'band_random') {
    const randomSkill = chess.skills.get('aceffect_band_72') ?? initSkill;
    const bandName = initBand?.name || randomSkill?.b || '“追随者们”';
    strategy = {
      id: 'aceffect_band_72',
      band: bandName,
      name: randomSkill?.n || '好多委托！',
      desc: cleanChessText(randomSkill?.d || ''),
      initialBandId: 'band_random',
      initialBand: bandName,
      switched: [],
      roundCommands: roundCommands.filter((c) => c.id !== 'aceffect_band_72'),
    };
  } else {
    if (initBand && (strategyHistory.length === 0 || strategyHistory[0].band !== initBand.name)) {
      strategyHistory.unshift({
        round: 1,
        id: initSkillId,
        band: initBand.name,
        name: initSkill?.n || '',
        desc: cleanChessText(initSkill?.d || ''),
      });
    }
    const mainStrategy = strategyHistory.at(-1) || null;
    strategy = mainStrategy
      ? {
          id: mainStrategy.id,
          band: mainStrategy.band,
          name: mainStrategy.name,
          desc: mainStrategy.desc,
          initialBandId: myInitialBandId || undefined,
          initialBand: initBand?.name || strategyHistory[0]?.band || undefined,
          switched: strategyHistory.slice(0, -1),
        }
      : null;
  }

  const financeFallback = myInitialBandId === 'band_random'
    ? ''
    : strategyHistory.map((c) => [c.id, c.band, c.name].join(' ')).join(' ');
  ledger.finish(rounds, financeFallback);

  // 全量 26 盟约目录（供 P5 小盟约推荐自由增删与干员勾选）
  const shortenBondDesc = (raw: string): string => {
    const clean = cleanChessText(raw);
    if (!clean) return '';
    const lines = clean.split(/\n+/).map((s) => s.trim()).filter(Boolean);
    const joined = lines[0] || clean;
    return joined.length > 74 ? `${joined.slice(0, 72)}…` : joined;
  };
  const covenantCatalog: ReviewCovenantCatalogItem[] = [];
  for (const [id, def] of chess.bonds.entries()) {
    const fb = finalBondById.get(id);
    const activeInMatch = Boolean(fb?.active || (overallBondTier.get(id) ?? 0) > 0);
    const tierInMatch = Math.max(fb?.tier ?? 0, overallBondTier.get(id) ?? 0);
    const peakStack = overallBondPeak.get(id) ?? (fb?.stackCount ?? 0);
    const members = (chess.bondMembers.get(id) || [])
      .map((m) => ({
        name: m.name,
        av: m.av,
        tier: m.tier,
        played: playedOrigNames.has(m.name),
        inFinal: finalOrigNames.has(m.name),
      }))
      .sort(
        (a, b) =>
          Number(b.inFinal) - Number(a.inFinal) ||
          Number(b.played) - Number(a.played) ||
          b.tier - a.tier,
      );
    covenantCatalog.push({
      id,
      name: def.name,
      tiers: [...def.tiers],
      stack: def.stack,
      bench: def.bench,
      isFaction: FACTION_BONDS.has(id),
      desc: cleanChessText(def.desc),
      shortDesc: shortenBondDesc(def.desc),
      activeInMatch,
      tierInMatch,
      stackInMatch: fb?.stack ? (fb.stackCount ?? null) : null,
      peakStackInMatch: def.stack ? peakStack : 0,
      members,
    });
  }
  covenantCatalog.sort(
    (a, b) =>
      Number(b.activeInMatch) - Number(a.activeInMatch) ||
      b.tierInMatch - a.tierInMatch ||
      b.peakStackInMatch - a.peakStackInMatch ||
      Number(b.isFaction) - Number(a.isFaction),
  );

  const banMembers: MatchReview['banMembers'] = {};
  const finalPool = finalBoardState.banPool;
  for (const bond of [...(finalPool?.bonds ?? []), ...(finalPool?.options ?? []).flatMap((o) => o.bonds)]) {
    banMembers[bond.id] ??= chess.regularChars
      .filter((c) => c.bonds.includes(bond.id))
      .map((c) => ({
        name: c.name,
        av: c.av,
        tier: c.tier,
        keepBonds: [],
        allBonds: c.bonds.map((b) => chess.bonds.get(b)?.name ?? b),
      }));
  }

  // 全量可穿戴装备目录（仅保留拥有本地高清图标的 70 件实战装备，供 P4 替换凑合装 / 补充推荐装）
  const equipDirCandidates = [
    assetsDir ? path.join(assetsDir, 'equipment-icons') : '',
    path.resolve(__dirname, '..', '..', 'assets', 'equipment-icons'),
    path.resolve(__dirname, '..', '..', '..', 'assets', 'equipment-icons'),
  ].filter(Boolean);
  const equipIconDir = equipDirCandidates.find((d) => fs.existsSync(d)) ?? equipDirCandidates[0];
  let equipIconNames = new Set<string>();
  try {
    equipIconNames = new Set(
      fs.readdirSync(equipIconDir)
        .filter((f) => f.endsWith('.png'))
        .map((f) => f.slice(0, -4)),
    );
  } catch { /* ignore */ }
  const seenEquips = new Set<string>();
  const equipmentCatalog: ReviewEquipmentCatalogItem[] = [];
  for (const eff of chess.effects.values()) {
    if (!eff.name || eff.consume || seenEquips.has(eff.name)) continue;
    if (equipIconNames.size > 0 && !equipIconNames.has(eff.name)) continue;
    seenEquips.add(eff.name);
    equipmentCatalog.push({
      name: eff.name,
      desc: cleanChessText(eff.desc),
    });
  }
  equipmentCatalog.sort((a, b) => a.name.localeCompare(b.name, 'zh-CN'));

  // 全量卫戍协议干员目录（供 P4 补充本局未买到的上位/平替核心干员）
  const operatorCatalog: ReviewOperatorCatalogItem[] = [...chess.charTraits.values()]
    .filter((t) => Boolean(t.name))
    .map((t) => ({
      name: t.name,
      av: t.av || '',
      tier: t.tier || 0,
      bonds: [...(t.bonds || [])],
      traitNormal: t.normalDesc || '',
      traitElite: t.eliteDesc || '',
    }))
    .sort((a, b) => b.tier - a.tier || a.name.localeCompare(b.name, 'zh-CN'));

  // 升本节奏自动提取（P3 升本回合阵容概览默认数据，参考游戏内玩家面板）
  const upgradeSteps: ReviewUpgradeStep[] = [];
  for (const r of rounds) {
    if (r.changes.termUp && r.summary.term != null) {
      const boardSnap = (r.preBattleState.board || [])
        .slice()
        .sort((a, b) => (b.lv || 0) - (a.lv || 0) || Number(Boolean(b.star)) - Number(Boolean(a.star)))
        .map((u) => ({
          name: u.n,
          av: u.av || '',
          tier: u.lv || 0,
          elite: Boolean(u.star),
          equips: (u.eqn || []).filter((e) => e && !e.startsWith('#')).slice(0, 2),
        }));
      const bondSnap = (r.summary.peakBonds.length ? r.summary.peakBonds : r.summary.activeBonds)
        .filter((b) => !EXCLUDED_NAME_BONDS.has(b.id) || b.id === 'miraShip' || b.id === 'visiShip')
        .slice(0, 6);
      upgradeSteps.push({
        round: r.round,
        term: r.summary.term,
        gold: r.summary.goldStart,
        hp: r.summary.hpEnd,
        defaultNote: '',
        board: boardSnap,
        bonds: bondSnap,
      });
    }
  }

  // 道中前 / 中 / 后期代表回合推荐（P6 / P7 / P8）
  const scoreMap = new Map<number, number>(regularScored.map((x) => [x.r.round, x.score]));
  const pickStageRound = (lo: number, hi: number, preferEnd: boolean): number | null => {
    const cands = rounds.filter((r) => !r.isBoss && r.round >= lo && r.round <= hi);
    if (!cands.length) return null;
    cands.sort((a, b) => {
      const sa = (scoreMap.get(a.round) ?? 0) + (a.preBattleState.board.length > 0 ? 1 : 0) + (preferEnd && a.round >= hi - 1 ? 1.5 : 0);
      const sb = (scoreMap.get(b.round) ?? 0) + (b.preBattleState.board.length > 0 ? 1 : 0) + (preferEnd && b.round >= hi - 1 ? 1.5 : 0);
      return sb - sa || (preferEnd ? b.round - a.round : a.round - b.round);
    });
    return cands[0].round;
  };
  const suggestedStages = {
    early: pickStageRound(1, 5, true),
    mid: pickStageRound(6, 9, false),
    late: pickStageRound(10, normalMax, true),
  };

  // P9 Boss 聚焦回合：默认仅看 R15（未打到 R15 才回退到最后的 Boss 回合如 R14）
  const r15 = rounds.find((r) => r.round === 15);
  const bossFocusRound = r15
    ? r15.round
    : ([...rounds].reverse().find((r) => r.isBoss)?.round ?? null);

  // P10 注意要点初始建议（按敌池、升本、核心装备、掉血/Boss 自动预填）
  const suggestedTips: ReviewSuggestedTip[] = [];
  const poolTypes = finalSnapshot.enemyPool?.types || [];
  if (poolTypes.some((t) => t.code === 'FLY')) {
    const flyRounds = poolTypes.find((t) => t.code === 'FLY')?.rounds || [];
    suggestedTips.push({
      tag: '站位',
      text: `本局含飞行波${flyRounds.length ? `（${flyRounds.map((x) => `R${x}`).join('/')}）` : ''}，提前留出高台对空火力，避免漏飞机丢节奏。`,
    });
  } else if (poolTypes.some((t) => t.code === 'INVISIBLE')) {
    suggestedTips.push({
      tag: '站位',
      text: '敌池含隐匿怪，中后期注意预留反隐或接敌阻挡位，防止远程白嫖漏线。',
    });
  } else if (poolTypes.some((t) => t.code === 'REFLECTION')) {
    suggestedTips.push({
      tag: '避坑',
      text: '敌池含折射怪（高法抗），法伤占比高时注意准备破盾/弱点伤或物理副 C 兜底。',
    });
  } else if (poolTypes.some((t) => t.code === 'TIMES')) {
    suggestedTips.push({
      tag: '站位',
      text: '敌池含频次波，注意预留高攻速或多段输出干员快速拆次数盾。',
    });
  } else if (poolTypes.some((t) => t.code === 'ELEMENT')) {
    suggestedTips.push({
      tag: '站位',
      text: '敌池含元素损伤怪，前排站位适当错开并补足治疗，防元素爆条减员。',
    });
  }
  if (upgradeSteps.length) {
    suggestedTips.push({
      tag: '运营',
      text: `升本节奏参考：${upgradeSteps.map((u) => `R${u.round}升${u.term}本`).join(' → ')}，前期稳血优先，勿盲目空城抢本。`,
    });
  }
  const topEquipped = operators.filter((o) => o.inFinalBoard && o.equips.length).slice(0, 2);
  if (topEquipped.length) {
    suggestedTips.push({
      tag: '装备',
      text: `核心装备优先给 ${topEquipped.map((o) => `${o.name}（${o.equips.slice(0, 2).join('、')}）`).join('、')}，尽快凑齐精锐形态触发质变。`,
    });
  }
  const hurtRounds = rounds.filter((r) => !r.isBoss && r.summary.hpLoss > 0).sort((a, b) => b.summary.hpLoss - a.summary.hpLoss);
  if (hurtRounds.length) {
    const hr = hurtRounds[0];
    suggestedTips.push({
      tag: '避坑',
      text: `R${hr.round}${hr.summary.enemyTypeName ? `（${hr.summary.enemyTypeName}波）` : ''}实战掉血 -${hr.summary.hpLoss}，同类波次建议提前补强阻挡与群体清杂。`,
    });
  } else if (bossFocusRound != null) {
    const br = rounds.find((r) => r.round === bossFocusRound);
    suggestedTips.push({
      tag: '避坑',
      text: `进 R${bossFocusRound}${br?.summary.bossName ? `（${br.summary.bossName}）` : ''}前优先锁定核心盟约层数与精锐主 C，避免临时大换阵。`,
    });
  }
  if (suggestedTips.length < 3) {
    suggestedTips.push({
      tag: '运营',
      text: '小盟约按来牌顺滑拼接，不强追高费孤卡，保证每回合战力在线稳步叠层。',
    });
  }

  // 多人道中淘汰后仍可观战，末帧生命和 Boss 战果可能来自存活队友。
  // 只看常规回合，避免把本人进入隐秘关后归零误判为失败。
  const eliminated = finalSnapshot.modeId?.startsWith('mode_multi') &&
    rounds.some(r => !r.isBoss && r.summary.hpEnd === 0);
  const finalHp = eliminated ? 0 : finalSnapshot.hp ?? finalRound?.summary.hpEnd ?? null;
  // 只认结算回合，避免把上一关击杀或残留的个人生命当作通关。
  // 击杀常规 Boss（normalMax + 1，如 R14）即算通关；进入隐秘 Boss 关（协议 boss.hidden=true，如 R15）
  // 前提即常规 Boss 已击败，隐秘关未击杀（队血归零或结算包报 defeated=false）仍算通关，仅单独标出 secretFailed。
  const boss = !record.header.interrupted && finalSnapshot.phase === 'result' &&
    finalSnapshot.boss?.round === lastRound ? finalSnapshot.boss : null;
  const isHiddenBoss = Boolean(boss?.hidden);
  const bossTeamWiped = Boolean(boss?.teamHp === 0 && boss.hp != null && boss.hp > 0);
  const lastBossDefeated = finalDamage.find((d) => d.round === lastRound)?.defeated ?? null;
  const cleared = !eliminated && (isHiddenBoss || boss?.hp === 0);
  const bossDefeatedTeam = !isHiddenBoss && bossTeamWiped;
  const secretFailed = cleared && isHiddenBoss && boss?.hp !== 0 && (bossTeamWiped || lastBossDefeated === false);

  const profileBySeat = new Map<number, PlayerProfileView | null>();
  for (const st of [finalSnapshot, finalBoardState, ...rounds.map((r) => r.preBattleState)]) {
    for (const p of st.players ?? []) {
      if (!profileBySeat.has(p.seat) || (!profileBySeat.get(p.seat) && p.profile)) {
        profileBySeat.set(p.seat, p.profile ?? null);
      }
    }
  }
  const teamProfiles: ReviewTeamProfile[] = [...profileBySeat.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([seat, profile]) => ({
      seat,
      isMe: mySeat != null && seat === mySeat,
      profile,
    }));

  return {
    schema: 1,
    meta: {
      file: record.file,
      name: path.basename(record.file, path.extname(record.file)),
      createdAt: record.header.createdAt || '',
      durationMs: record.duration,
      t0,
      gameVersion: finalSnapshot.gameVersion ?? chess.version ?? null,
      modeId: finalSnapshot.modeId,
      modeName: formatModeName(finalSnapshot.modeId),
      mapId: finalSnapshot.mapId,
      mapCode: formatMapCode(finalSnapshot.mapId),
      mySeat,
      maxRound: lastRound,
      interrupted: record.header.interrupted,
      cleared,
      bossDefeatedTeam,
      ...(secretFailed ? { secretFailed: true } : {}),
      finalHp,
      finalTerm: finalSnapshot.term ?? finalRound?.summary.term ?? null,
      videoFile: findCompanionVideo(record.file),
    },
    strategy,
    teamProfiles,
    enemyPool: finalSnapshot.enemyPool,
    finalState: finalBoardState,
    finalBonds,
    covenantAttribution: finalSnapshot.covenantAttribution ?? null,
    covenantCatalog,
    banMembers,
    equipmentCatalog,
    operatorCatalog,
    bondSeries,
    upgradeSteps,
    suggestedStages,
    bossFocusRound,
    suggestedTips,
    operators,
    damage: finalDamage,
    assistances: finalAssistances,
    assistSummary,
    curve,
    rounds,
  };
}

function summarizeAssistances(list: AssistanceView[]): ReviewAssistMatchSummary {
  const bySeat: ReviewAssistSeatSummary[] = [1, 2, 3, 4].map((seat) => ({
    seat,
    leakedIntoAssist: 0,
    savedByAssist: 0,
    finalLeaks: 0,
    timeoutLeaks: 0,
    defendRounds: 0,
    frontRounds: 0,
    backRounds: 0,
    soloRounds: 0,
    caughtForTeam: 0,
  }));
  let totalEscaped = 0;
  let totalCaught = 0;
  let totalLeaked = 0;
  let totalTimeout = 0;
  for (const a of list) {
    totalEscaped += a.total;
    totalCaught += a.caught;
    totalLeaked += a.leaked;
    totalTimeout += a.timeout;
    for (const p of a.players) {
      const row = bySeat[p.seat - 1];
      if (!row) continue;
      row.leakedIntoAssist += p.leaks;
      row.savedByAssist += p.caught;
      row.finalLeaks += p.finalLeaks;
      row.timeoutLeaks += p.timeoutLeaks;
    }
    for (const d of a.defenders) {
      const row = bySeat[d.seat - 1];
      if (!row) continue;
      row.defendRounds++;
      if (d.role === 'front') row.frontRounds++;
      else if (d.role === 'back') row.backRounds++;
      else if (d.role === 'solo') row.soloRounds++;
      row.caughtForTeam += d.caught;
    }
  }
  return {
    rounds: list.length,
    totalEscaped,
    totalCaught,
    totalLeaked,
    totalTimeout,
    bySeat,
  };
}

const EXCLUDED_NAME_BONDS = new Set([
  'suntShip',   // 绝技
  'soloShip',   // 独行
  'maniShip',   // 调和（主阵营挂件）
  'emptyShip',  // 协防干员
  'visiShip',   // 远见（整备区经济盟约）
  'miraShip',   // 奇迹（整备区经济盟约）
  'investShip', // 投资人（整备区经济盟约）
]);

const FACTION_BONDS = new Set([
  'yanShip',
  'sargonShip',
  'victoriaShip',
  'kjeragShip',
  'egirShip',
  'siracusaShip',
  'kazimierzShip',
  'ursusShip',
  'iberiaShip',
  'lethaniaShip',
]);

const BOND_ABBR: Record<string, string> = {
  yanShip: '炎',
  sargonShip: '萨',
  victoriaShip: '维',
  kjeragShip: '谢',
  egirShip: '阿',
  siracusaShip: '叙',
  kazimierzShip: '卡',
  ursusShip: '乌',
  iberiaShip: '伊',
  lethaniaShip: '莱',
  preciShip: '精',
  swiftShip: '迅',
  skillfulShip: '灵',
  steadShip: '坚',
  deputShip: '助',
  raidShip: '突',
  indomShip: '屈',
  docShip: '聚',
  arcaneShip: '奥',
  visiShip: '远',
  miraShip: '奇',
  investShip: '投',
};

const BOND_STACK_THRESHOLD: Record<string, number> = {
  swiftShip: 40,
  skillfulShip: 40,
  raidShip: 50,
};

function sanitizeToken(raw: string): string {
  return String(raw || '')
    .replace(/[<>:"/\\|?*\x00-\x1f!！]+/g, '')
    .replace(/\s+/g, '')
    .trim();
}

function formatStampFromIso(iso: string): string {
  const d = iso ? new Date(iso) : new Date();
  if (Number.isNaN(d.getTime())) return '';
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}_${p(d.getHours())}-${p(d.getMinutes())}-${p(d.getSeconds())}`;
}

/**
 * 按「时间戳_当局策略_盟约简写_通过情况」为对局生成语义化文件名（不含扩展名）：
 * - Boss 战：写入最后一场 Boss 战开启的全部战斗盟约（不含绝技/独行/调和/协防及整备区经济盟约）
 * - 道中去世：仅写入开启且达到有效阈值的战斗盟约
 * - 排序：阵营盟约优先，其次按阶数/层数降序；单盟约写全称，多盟约拼单字简写（如「叙精奥」）
 */
export function suggestRecordName(
  review: MatchReview,
  stampOverride?: string,
): string {
  const baseName = path.basename(review.meta.file || review.meta.name || '', '.jsonl');
  const fullStamp = stampOverride || extractStampPrefix(baseName);
  const dateOnly = !fullStamp ? /^(\d{4}-\d{2}-\d{2})/.exec(baseName)?.[1] : null;
  const stamp = fullStamp || dateOnly || formatStampFromIso(review.meta.createdAt);

  // 当局策略（优先用策略角色名如「阿米娅」「苏苏洛」；“追随者们”固定写开局策略名，中途换过则用「开局-终局」）
  let strategy = '';
  if (review.strategy?.initialBandId === 'band_random') {
    strategy = sanitizeToken(review.strategy.initialBand || review.strategy.band || '');
  } else {
    const cmds: string[] = [];
    for (const r of review.rounds) {
      const c = sanitizeToken(r.summary.commandBand || r.summary.commandName || '');
      if (c && cmds.at(-1) !== c) cmds.push(c);
    }
    const initToken = sanitizeToken(review.strategy?.initialBand || '');
    if (initToken && cmds[0] !== initToken) cmds.unshift(initToken);
    strategy = cmds.length >= 2 ? `${cmds[0]}-${cmds.at(-1)}` : (cmds[0] || '');
  }

  // 盟约简写
  const bossRounds = review.rounds.filter((r) => r.isBoss);
  let picked: Array<{ id: string; name: string; tier: number; stack: number }> = [];
  const isCombatBond = (c: CovenantView): boolean =>
    Boolean(c.active && c.stack && !EXCLUDED_NAME_BONDS.has(c.id));

  if (bossRounds.length > 0) {
    const lastBoss = bossRounds.at(-1)!;
    picked = (lastBoss.preBattleState.covenants || [])
      .filter(isCombatBond)
      .map((c) => ({ id: c.id, name: c.name, tier: c.tier, stack: c.stackCount ?? 0 }));
  } else {
    const finalActiveIds = new Set(
      (review.finalBonds || []).filter(isCombatBond).map((c) => c.id),
    );
    const best = new Map<string, { id: string; name: string; tier: number; stack: number; inFinal: boolean }>();
    for (const r of review.rounds) {
      for (const c of r.preBattleState.covenants || []) {
        if (!isCombatBond(c)) continue;
        const sc = c.stackCount ?? 0;
        const prev = best.get(c.id);
        if (!prev || c.tier > prev.tier || sc > prev.stack) {
          best.set(c.id, {
            id: c.id,
            name: c.name,
            tier: Math.max(c.tier, prev?.tier ?? 0),
            stack: Math.max(sc, prev?.stack ?? 0),
            inFinal: finalActiveIds.has(c.id),
          });
        }
      }
    }
    picked = [...best.values()].filter((b) => {
      if (b.tier >= 2) return true;
      const spec = BOND_STACK_THRESHOLD[b.id];
      if (spec != null) return b.stack >= spec;
      return b.inFinal ? b.stack >= 30 : b.stack >= 40;
    });
  }

  picked.sort(
    (a, b) =>
      Number(FACTION_BONDS.has(b.id)) - Number(FACTION_BONDS.has(a.id)) ||
      b.tier - a.tier ||
      b.stack - a.stack,
  );

  const bondText = picked.length === 0
    ? ''
    : picked.length === 1
      ? sanitizeToken(picked[0].name)
      : picked.map((b) => BOND_ABBR[b.id] || b.name.slice(0, 1)).join('');

  const result = localResult(review.meta);
  const outcome = result === 'win'
    ? '通关'
    : review.meta.maxRound > 0
      ? `R${review.meta.maxRound}${result === 'loss' ? '止步' : '未判定'}`
      : '未开局';

  return [stamp, strategy, bondText, outcome].filter(Boolean).join('_');
}

export function suggestRecordNameFromFile(
  record: MatchRecord,
  chess: ChessData,
  stampOverride?: string,
): string {
  return suggestRecordName(buildMatchReview(record, chess), stampOverride);
}

interface CachedMatchBrief {
  sig: string;
  item: Omit<LocalHistoryMatchItem, 'sameBuild'> & { primaryBondId: string; bondIds: string[] };
}

const localHistoryCache = new Map<string, CachedMatchBrief>();

function grabsOf(rev: MatchReview): NonNullable<LocalHistoryMatchItem['grabs']> {
  const stats = new Map<string, { name: string; av: string; seen: number; grabbed: number }>();
  const entry = (p: ShopProduct) => {
    if (p.kind !== 'char' || !p.av) return null;
    const name = p.n.replace(/^精锐/, '');
    let e = stats.get(p.av);
    if (!e) stats.set(p.av, (e = { name, av: p.av, seen: 0, grabbed: 0 }));
    return e;
  };
  for (const r of rev.rounds) {
    for (const p of r.shop.seen) {
      const e = entry(p);
      if (e) e.seen += p.times;
    }
    for (const a of r.shop.actions) {
      if (a.kind !== 'buy' || a.fromChoice) continue;
      const e = entry(a.product);
      if (e) e.grabbed++;
    }
  }
  return [...stats.values()].filter((e) => e.seen > 0);
}

export function briefFromReview(rev: MatchReview): CachedMatchBrief['item'] {
  const activeCombat = rev.finalBonds.filter((b) => b.active && b.stack && !EXCLUDED_NAME_BONDS.has(b.id));
  const sorted = [...activeCombat].sort(
    (a, b) => Number(FACTION_BONDS.has(b.id)) - Number(FACTION_BONDS.has(a.id)) || b.tier - a.tier || (b.stackCount ?? 0) - (a.stackCount ?? 0),
  );
  const topSeries = rev.bondSeries[0] || null;
  const primaryBondId = sorted[0]?.id || topSeries?.id || '';
  const topBondName = topSeries?.name || sorted[0]?.name || '';
  const topStack = topSeries?.peak ?? (sorted[0]?.stackCount ?? 0);
  const normalRounds = rev.rounds.filter(r => !r.isBoss && r.round < 14);
  const soloLeaks = rev.meta.modeId?.startsWith('mode_single') && normalRounds.length === Math.min(13, rev.meta.maxRound)
    && normalRounds.length && normalRounds.every(r => r.summary.leaks != null)
    ? normalRounds.reduce((total, r) => total + r.summary.leaks!, 0) : null;
  const coop = rev.meta.modeId?.startsWith('mode_multi') && normalRounds.length === Math.min(13, rev.meta.maxRound)
    && normalRounds.length && normalRounds.every(r => r.summary.leaks != null && !r.summary.assistMissing);
  // 座位未知时找不到自己那一行，只有整局没有协防才能确定是 0。
  const mine = !coop ? undefined : rev.assistSummary.bySeat.find(p => p.seat === rev.meta.mySeat)
    ?? (rev.assistSummary.rounds ? undefined : { leakedIntoAssist: 0, caughtForTeam: 0 });
  // 人人漏怪时没人能协防，直接扣血，漏怪只在作战结算里。自己漏怪的回合不会去兜怪，兜怪数不受影响。
  const unassistedLeaks = normalRounds.reduce((total, r) => total + (r.summary.assist ? 0 : r.summary.leaks ?? 0), 0);
  const complete = rev.rounds.length > 0 && rev.rounds.length === rev.meta.maxRound
    && rev.rounds.every((r, i) => r.round === i+1 && r.finance?.complete);
  const recorded = new Set(rev.rounds.map(r => r.round));
  const missing = Array.from({ length: rev.meta.maxRound }, (_, i) => i + 1).filter(n => !recorded.has(n));
  const damageAt = (round: number) => {
    const player = rev.damage.find(d => d.round === round && !d.partial)?.players.find(p => p.seat === rev.meta.mySeat);
    return player && player.source !== 'milestone' ? player.damage : null;
  };
  const me = rev.teamProfiles.find((p) => p.isMe)?.profile;
  const finalDmg = rev.damage.at(-1);
  const myBossDmg = finalDmg?.players.find((p) => p.seat === rev.meta.mySeat)?.damage ?? 0;
  const bondAbbr = sorted.length === 1
    ? sorted[0].name
    : sorted.slice(0, 4).map((b) => BOND_ABBR[b.id] || b.name.slice(0, 1)).join('');
  const stamp = extractStampPrefix(rev.meta.name);
  const date = stamp
    ? `${stamp.slice(0, 10)} ${stamp.slice(11, 16).replace('-', ':')}`
    : (rev.meta.createdAt ? rev.meta.createdAt.slice(0, 10) : '');
  const ts = rev.meta.t0 || (rev.meta.createdAt ? Date.parse(rev.meta.createdAt) || 0 : 0);
  const peakMap = new Map(rev.bondSeries.map((s) => [s.id, s.peak]));
  const bondDetails = rev.finalBonds
    .filter((b) => b.active)
    .map((b) => ({
      id: b.id,
      name: b.name,
      stack: b.stack ? (peakMap.get(b.id) ?? b.stackCount ?? null) : null,
    }));
  return {
    file: rev.meta.file,
    durationMs: rev.meta.durationMs,
    interrupted: rev.meta.interrupted,
    missing,
    openingBand: rev.strategy?.initialBand || rev.strategy?.switched[0]?.band || rev.strategy?.band || '',
    soloLeaks,
    coopLeaks: mine ? mine.leakedIntoAssist + unassistedLeaks : null,
    cover: mine?.caughtForTeam ?? null,
    spent: complete ? rev.rounds.reduce((sum,r) => sum + r.finance!.expenses.reduce((a,b) => a+b, 0), 0) : null,
    spentGap: complete ? rev.rounds.reduce((sum,r) => sum + r.finance!.gap, 0) : undefined,
    refresh: complete ? rev.rounds.reduce((sum,r) => sum + r.finance!.paid + r.finance!.free, 0) : null,
    player: me?.nick ? { nick: me.nick, nickNum: me.nickNum } : undefined,
    modeId: rev.meta.modeId,
    difficulty: rev.meta.modeName,
    finalHp: rev.meta.finalHp,
    boss14: damageAt(14),
    boss15: damageAt(15),
    lineup: rev.finalState.board.map(u => ({ name: u.n, av: u.av })),
    grabs: grabsOf(rev),
    name: rev.meta.name,
    date,
    ts,
    strategy: rev.strategy?.band || rev.strategy?.name || '',
    bonds: sorted.map((b) => b.name),
    bondDetails,
    bondAbbr,
    cleared: rev.meta.cleared,
    bossDefeatedTeam: rev.meta.bossDefeatedTeam,
    ...(rev.meta.secretFailed ? { secretFailed: true } : {}),
    maxRound: rev.meta.maxRound,
    topBondId: primaryBondId,
    topBondName,
    topStack,
    bossDamage: myBossDmg,
    primaryBondId,
    bondIds: sorted.map((b) => b.id),
  };
}

/**
 * 扫描 records/ 下所有本地录包，按 mtime+size 缓存，
 * 聚合「总场次 / 同流派战绩 / 胜率 / 历史最高层数与 Boss 伤害」供 P2 实力背书展示。
 */
export function summarizeLocalHistory(
  recordsDir: string,
  currentReview: MatchReview,
  chess: ChessData,
  index?: {entries:Array<{file:string}>;briefs:Record<string,CachedMatchBrief>},
): LocalHistorySummary {
  const curBrief = briefFromReview(currentReview);
  const curResolved = path.resolve(currentReview.meta.file);
  const entries = index?.entries ?? listRecords(recordsDir);

  const items: Array<CachedMatchBrief['item']> = [];
  for (const e of entries) {
    const resolved = path.resolve(e.file);
    if (resolved === curResolved) {
      items.push(curBrief);
      continue;
    }
    let sig = '';
    try {
      const st = fs.statSync(e.file);
      sig = `${st.mtimeMs}:${st.size}`;
    } catch {
      continue;
    }
    const stored = index?.briefs[resolved];
    const cached = stored?.item?.file === resolved && Array.isArray(stored.item.bondIds)
      ? stored : localHistoryCache.get(resolved);
    if (cached && cached.sig === sig) {
      items.push(cached.item);
      continue;
    }
    try {
      const rec = readRecord(e.file);
      const rev = buildMatchReview(rec, chess);
      const brief = briefFromReview(rev);
      localHistoryCache.set(resolved, { sig, item: brief });
      items.push(brief);
    } catch {
      /* 损坏录包忽略 */
    }
  }

  const isSameBuild = (it: CachedMatchBrief['item']): boolean => {
    if (path.resolve(it.file) === curResolved) return true;
    if (curBrief.primaryBondId && it.bondIds.includes(curBrief.primaryBondId)) return true;
    if (!curBrief.primaryBondId && curBrief.strategy && it.strategy === curBrief.strategy) return true;
    return false;
  };

  let wins = 0;
  let decided = 0;
  let sameBuildCount = 0;
  let sameBuildWins = 0;
  let sameBuildDecided = 0;
  let bestStack = 0;
  let bestStackBond = curBrief.topBondName;
  let bestBossDamage = 0;

  const recentAll: LocalHistoryMatchItem[] = [];
  for (const it of items) {
    const same = isSameBuild(it);
    const result = localResult(it);
    if (result !== 'unknown') decided++;
    if (result === 'win') wins++;
    if (same) {
      sameBuildCount++;
      if (result !== 'unknown') sameBuildDecided++;
      if (result === 'win') sameBuildWins++;
      if (it.topStack > bestStack) {
        bestStack = it.topStack;
        bestStackBond = it.topBondName;
      }
      if (it.bossDamage > bestBossDamage) bestBossDamage = it.bossDamage;
    }
    recentAll.push({
      file: it.file,
      durationMs: it.durationMs, interrupted: it.interrupted,
      openingBand: it.openingBand,
      soloLeaks: it.soloLeaks,
      coopLeaks: it.coopLeaks, cover: it.cover, spent: it.spent, spentGap: it.spentGap, refresh: it.refresh,
      modeId: it.modeId,
      difficulty: it.difficulty,
      finalHp: it.finalHp,
      boss14: it.boss14,
      boss15: it.boss15,
      lineup: it.lineup,
      grabs: it.grabs,
      name: it.name,
      date: it.date,
      ts: it.ts,
      strategy: it.strategy,
      bonds: it.bonds,
      bondDetails: it.bondDetails,
      bondAbbr: it.bondAbbr,
      cleared: it.cleared,
      bossDefeatedTeam: it.bossDefeatedTeam,
      ...(it.secretFailed ? { secretFailed: true } : {}),
      maxRound: it.maxRound,
      topBondId: it.topBondId,
      topBondName: it.topBondName,
      topStack: it.topStack,
      bossDamage: it.bossDamage,
      sameBuild: same,
    });
  }
  if (bestStack === 0 && curBrief.topStack > 0) {
    bestStack = curBrief.topStack;
    bestStackBond = curBrief.topBondName;
  }
  if (bestBossDamage === 0 && curBrief.bossDamage > 0) {
    bestBossDamage = curBrief.bossDamage;
  }

  // 同流派对局优先排前，其次按最新顺序展示前 6 场；allMatches 按时间升序供 P2 多局对比图筛选
  const recent = [
    ...recentAll.filter((x) => x.sameBuild),
    ...recentAll.filter((x) => !x.sameBuild),
  ].slice(0, 6);
  const allMatches = [...recentAll].sort((a, b) => a.ts - b.ts);

  const totalMatches = items.length;
  return {
    totalMatches,
    sameBuildCount,
    wins,
    winRate: decided > 0 ? Math.round((wins / decided) * 100) : null,
    sameBuildWins,
    sameBuildWinRate: sameBuildDecided > 0 ? Math.round((sameBuildWins / sameBuildDecided) * 100) : null,
    bestStackBond,
    bestStack,
    bestBossDamage,
    primaryBondId: curBrief.primaryBondId,
    primaryBondName: curBrief.topBondName,
    strategyBand: curBrief.strategy,
    recent,
    allMatches,
  };
}
