/**
 * 站位求解（手动触发）：把实时识别出的本回合局面交给 AlphaArk 的站位生成器 + 打分器（native/placement-solver，
 * 命令行程序 sh_place.exe），它只给出候选站位；全部候选交给 arknights-live 自己的战前推演（发行包内置的复刻版引擎
 * + 实际干员养成）各打一遍，按推演成绩排出名次。推演不可用、或首领回合时，才用求解器自己的模拟排序。
 *
 * 只做计算：结果在悬浮层上投影成「从哪格挪到哪格、朝哪」的提示，不会替玩家操作游戏。
 */
import { spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { LiveEngine, SimSnapshot, SimUnitSnapshot } from '../engine/engine';
import type { SimHost, SimResult } from './sim-service';

/** 推演后台里求解要用的部分：发请求、取序号、取消 */
export type PlacementSimHost = Pick<SimHost, 'nextId' | 'run' | 'cancel'>;

export const DIR_NAMES = ['UP', 'RIGHT', 'DOWN', 'LEFT'] as const;

export interface PlacementLayoutEntry {
  uid: number | null;
  name: string | null;
  chessId: string | null;
  /** 复刻版坐标：行 9–12（自下而上），列 2–10 */
  row: number;
  col: number;
  dir: string;
}

export interface PlacementCandidate {
  rank?: number;
  source: string;
  isBaseline: boolean;
  value: number | null;
  scorer: number | null;
  positionalLayers: number | null;
  sim: { lpLost?: number | null; leaks?: number | null; battleLayers?: number | null; kills?: number | null };
  layout: PlacementLayoutEntry[];
  /** 改用 arknights-live 推演打分后：求解器自己的模拟成绩，留作对照 */
  alphaSim?: PlacementCandidate['sim'];
  alphaValue?: number | null;
}

export interface PlacementSolverOutput {
  ok: boolean;
  error?: string;
  map?: string;
  mapName?: string;
  round?: number;
  kind?: 'normal' | 'boss' | 'hidden';
  enemies?: Record<string, number>;
  /** 这次模拟实际用的敌人（extra = 追加敌人：悬赏怪、鸭爵替换怪） */
  enemyList?: Array<{ id: string; name: string; count: number; extra: boolean }>;
  /** 最终排序用的是谁的模拟：arknights-live 的战前推演，或求解器自己（推演不可用时） */
  scoredBy?: 'arknights-live' | 'alphaark';
  notes?: string[];
  seeds?: number;
  candidateCount?: number;
  seconds?: number;
  baselineRank?: number | null;
  baseline?: PlacementCandidate | null;
  candidates?: PlacementCandidate[];
}

export interface PlacementMove {
  type: 'move' | 'rotate' | 'swap_bench';
  uid: number;
  name: string;
  /** arknights-live 棋盘坐标：x 行 2–5（自下而上），y 列 2–10 */
  from?: { x: number; y: number };
  to?: { x: number; y: number };
  dir?: number;
  label: string;
}

/** 推荐站位里的一名干员（arknights-live 棋盘坐标），change 标出和当前站位相比怎么变 */
export interface PlacementTile {
  uid: number;
  name: string;
  chessId: string | null;
  x: number;
  y: number;
  dir: number;
  change: 'stay' | 'move' | 'rotate' | 'enter';
  /** move：原来的格子 */
  from?: { x: number; y: number };
}

export interface PlacementState {
  status: 'idle' | 'unavailable' | 'running' | 'ready' | 'error';
  message: string;
  round: number | null;
  mapId: string | null;
  seat: number | null;
  requestedAt: number | null;
  result: PlacementSolverOutput | null;
  /** 推荐站位（第 1 名）相对当前站位要做的动作；当前站位已是第 1 名时为空 */
  moves: PlacementMove[];
  /** 推荐站位的完整棋盘（有要挪的才有），给棋盘视图画 */
  layout: PlacementTile[];
  /** 推荐站位里要从棋盘撤回备战席的干员 */
  benched: Array<{ uid: number; name: string }>;
  /** 前几名候选的完整站位（第 1 名在前），棋盘视图可以切换查看 */
  options?: PlacementOption[];
}

export interface PlacementOption {
  rank: number;
  isBaseline: boolean;
  value: number | null;
  lpLost: number | null;
  leaks: number | null;
  layout: PlacementTile[];
  benched: Array<{ uid: number; name: string }>;
}

export interface PlacementSolveRequest {
  seeds?: number;
  k?: number;
}

export interface PlacementServiceOptions {
  exePath: string;
  root: string;
  log?: (msg: string) => void;
  timeoutMs?: number;
  /** 状态变化时通知（推给主窗口和悬浮窗） */
  onChange?: (state: PlacementState) => void;
  /** arknights-live 自己的战斗推演后台：候选站位的最终排序用它打分（和战前推演一致） */
  simHost?: () => PlacementSimHost | null;
  /** 推演每个候选打几局（跟随战前推演设置） */
  simSeeds?: () => number;
}

/** 求解器的候选全部交给 arknights-live 推演打分（生成器一般给十几个，这里只是上限） */
export const RESCORE_TOP = 64;

/** 把候选站位换进实时局面快照：棋盘按候选摆，候选里没有的棋盘干员回备战席 */
export function snapshotWithLayout(snap: SimSnapshot, layout: PlacementLayoutEntry[]): SimSnapshot {
  const all = new Map<number, SimUnitSnapshot>();
  for (const u of snap.board) all.set(u.uid, u);
  for (const u of snap.bench) all.set(u.uid, u);
  const board: SimUnitSnapshot[] = [];
  const placed = new Set<number>();
  for (const e of layout) {
    if (e.uid == null) continue;
    const u = all.get(e.uid);
    if (!u) continue;
    const dir = Math.max(0, DIR_NAMES.indexOf(e.dir as (typeof DIR_NAMES)[number]));
    const { slot: _slot, ...rest } = u;
    board.push({ ...rest, x: e.row - 7, y: e.col, dir });
    placed.add(e.uid);
  }
  const usedSlots = new Set(snap.bench.filter((u) => !placed.has(u.uid)).map((u) => u.slot ?? -1));
  let nextSlot = 0;
  const bench: SimUnitSnapshot[] = snap.bench.filter((u) => !placed.has(u.uid));
  for (const u of snap.board) {
    if (placed.has(u.uid)) continue;
    while (usedSlots.has(nextSlot)) nextSlot++;
    usedSlots.add(nextSlot);
    bench.push({ ...u, x: 0, y: 0, slot: nextSlot });
  }
  // 交给推演时按候选实际上场的干员重算盟约（见 sim-spec-builder recomputeBondRows）
  // 场上干员按原来的顺序（先场上、后备战席）排列，和求解器交给模拟的顺序一致；顺序不同，同一摆法的战斗结果也会不同
  const rankOf = new Map<number, number>();
  [...snap.board, ...snap.bench].forEach((u, i) => rankOf.set(u.uid, i));
  board.sort((a, b) => (rankOf.get(a.uid) ?? 1e9) - (rankOf.get(b.uid) ?? 1e9));
  return { ...snap, board, bench, placementBase: { board: snap.board, bench: snap.bench } };
}

/** arknights-live 推演结果 → 和 AlphaArk 同一个目标：−掉血 + 0.5 ×（战斗加层 + 站位加层）+ 0.001 × 击杀 */
export function liveValue(r: SimResult, positionalLayers: number | null): number {
  const layers = (r.layerGains ?? []).reduce((a, g) => a + (Number.isFinite(g.avgLayers) ? g.avgLayers : 0), 0);
  return -r.meanLpr + 0.5 * (layers + (positionalLayers ?? 0)) + 0.001 * (r.meanKills || 0);
}

/** 实时局面 → sh_place solve-json 的输入 */
export function snapshotToSolverInput(snap: SimSnapshot, extra: { hp?: number | null } = {}): Record<string, unknown> {
  const operators: Array<Record<string, unknown>> = [];
  for (const u of snap.board) {
    operators.push({
      uid: u.uid,
      chessId: u.chessId,
      items: u.items,
      at: [u.x + 7, u.y],
      dir: DIR_NAMES[u.dir] ?? 'RIGHT',
    });
  }
  for (const u of snap.bench) {
    operators.push({ uid: u.uid, chessId: u.chessId, items: u.items, bench: true });
  }
  const layers: Record<string, number> = {};
  for (const b of snap.bonds) if (b.layers > 0) layers[b.id] = b.layers;
  const input: Record<string, unknown> = {
    mode: snap.modeId ?? undefined,
    map: snap.mapId,
    round: snap.round,
    band: snap.bandId ?? undefined,
    // 敌人：arknights-live 识别到的本回合刷怪（模板条目序号、敌人、数量），求解器直接按它模拟；
    // waveEnemies 只用来推断本回合抽到的特殊 / 普通 / 精英敌人
    waveEnemies: snap.waveActions.map((a) => a.id),
    wave: snap.waveActions.map((a) => ({ id: a.id, count: a.count, index: a.index })),
    operators,
    layers,
  };
  // 追加敌人：服务器下发的本回合追加敌人表（生效中的悬赏怪、鸭爵替换怪），没有时退回手上的悬赏卡
  if (snap.hasExtraEnemiesSync && !snap.isFutureWave) {
    input.extraEnemies = (snap.extraEnemies ?? []).map((e) => ({ id: e.id, count: e.count, reward: e.reward }));
  } else if (snap.bounties?.length) {
    input.bounties = [...snap.bounties];
  }
  // 本回合用过的策略指令（如苏苏洛【强制休整】的目标干员），求解器据此多算一次休整期结束时特质
  if (snap.isSelf && !snap.isFutureWave && snap.cmdUses?.length) {
    input.commandUses = snap.cmdUses.map((u) => ({ id: u.id, target: u.targetEntityId }));
  }
  if (extra.hp != null && extra.hp > 0) input.lp = extra.hp;
  return input;
}

/** 第 1 名相对当前站位的动作（坐标换回 arknights-live 的 x/y） */
export function movesFromResult(snap: SimSnapshot, res: PlacementSolverOutput): PlacementMove[] {
  const best = res.candidates?.[0];
  if (!best || best.isBaseline) return [];
  const moves: PlacementMove[] = [];
  for (const e of best.layout) {
    if (e.uid == null) continue;
    const to = { x: e.row - 7, y: e.col };
    const dir = Math.max(0, DIR_NAMES.indexOf(e.dir as (typeof DIR_NAMES)[number]));
    const onBoard = snap.board.find((u) => u.uid === e.uid);
    const onBench = snap.bench.find((u) => u.uid === e.uid);
    const name = e.name || onBoard?.name || onBench?.name || e.chessId || String(e.uid);
    const where = `下起第${to.x - 1}行、左起第${to.y - 1}列`;
    if (onBoard) {
      if (onBoard.x === to.x && onBoard.y === to.y) {
        if (onBoard.dir !== dir) moves.push({ type: 'rotate', uid: e.uid, name, to, dir, label: `${name} 原地转向朝${dirCn(dir)}` });
      } else {
        moves.push({ type: 'move', uid: e.uid, name, from: { x: onBoard.x, y: onBoard.y }, to, dir, label: `${name} → ${where}，朝${dirCn(dir)}` });
      }
    } else {
      moves.push({ type: 'swap_bench', uid: e.uid, name, to, dir, label: `${name} 从整备区上场 → ${where}，朝${dirCn(dir)}` });
    }
  }
  return moves;
}

/** 第 1 名的完整站位（坐标换回 arknights-live 的 x/y），和要撤下场的干员 */
export function layoutFromResult(snap: SimSnapshot, res: PlacementSolverOutput, index = 0): { layout: PlacementTile[]; benched: Array<{ uid: number; name: string }> } {
  const best = res.candidates?.[index];
  if (!best) return { layout: [], benched: [] };
  const layout: PlacementTile[] = [];
  for (const e of best.layout) {
    if (e.uid == null) continue;
    const x = e.row - 7;
    const y = e.col;
    const dir = Math.max(0, DIR_NAMES.indexOf(e.dir as (typeof DIR_NAMES)[number]));
    const onBoard = snap.board.find((u) => u.uid === e.uid);
    const onBench = snap.bench.find((u) => u.uid === e.uid);
    const name = e.name || onBoard?.name || onBench?.name || e.chessId || String(e.uid);
    let change: PlacementTile['change'] = 'enter';
    let from: PlacementTile['from'];
    if (onBoard) {
      if (onBoard.x === x && onBoard.y === y) change = onBoard.dir === dir ? 'stay' : 'rotate';
      else { change = 'move'; from = { x: onBoard.x, y: onBoard.y }; }
    }
    layout.push({ uid: e.uid, name, chessId: e.chessId ?? null, x, y, dir, change, ...(from ? { from } : {}) });
  }
  const placed = new Set(layout.map((t) => t.uid));
  const benched = snap.board.filter((u) => !placed.has(u.uid)).map((u) => ({ uid: u.uid, name: u.name }));
  return { layout, benched };
}

function dirCn(d: number): string {
  return ['上', '右', '下', '左'][d] ?? '右';
}

/** 推荐站位要比当前站位至少高出这么多综合分（约等于少掉 0.5 点血）才建议挪 */
export const MIN_GAIN = 0.5;

const IDLE: PlacementState = { status: 'idle', message: '', round: null, mapId: null, seat: null, requestedAt: null, result: null, moves: [], layout: [], benched: [] };

export class PlacementService {
  private state: PlacementState = { ...IDLE };
  private running = false;

  constructor(private readonly opts: PlacementServiceOptions) {}

  get current(): PlacementState {
    return this.state;
  }

  private set(next: PlacementState): PlacementState {
    this.state = next;
    try { this.opts.onChange?.(next); } catch { /* 通知失败不影响求解 */ }
    return next;
  }

  get available(): boolean {
    return fs.existsSync(this.opts.exePath) && fs.existsSync(path.join(this.opts.root, 'data')) && fs.existsSync(path.join(this.opts.root, 'models'));
  }

  clear(): PlacementState {
    return this.set({ ...IDLE });
  }

  async solve(engine: LiveEngine, req: PlacementSolveRequest = {}): Promise<PlacementState> {
    if (!this.available) {
      return this.set({ ...IDLE, status: 'unavailable', message: '没有找到站位求解器（bin/sh_place.exe 和 vendor/placement-solver）' });
    }
    if (this.running) return this.state;
    const view = engine.current;
    if (view.phase !== 'prep') {
      return this.set({ ...IDLE, status: 'error', message: '只能在休整期求解站位' });
    }
    const snap = engine.buildSimSnapshot({});
    if (!snap) {
      return this.set({ ...IDLE, status: 'error', message: '还没识别到完整的本回合局面（棋盘或敌人波次）' });
    }
    const input = snapshotToSolverInput(snap, { hp: view.hp });
    // 初筛的敌人强度和 arknights-live 推演一致：直接用推演对这一回合算出的数值（服务器下发的敌人强化，或复刻版的回合表）
    const ctx = await this.forecastContext(snap);
    if (ctx?.enemyScale) input.enemyScale = ctx.enemyScale;
    // 干员潜能、练度、技能、模组也和推演一致（推演用开局 300 包里你的实际养成；没抓到时按满潜满练）
    if (ctx?.unitFields) input.unitFields = ctx.unitFields;
    const requestedAt = Date.now();
    this.running = true;
    this.set({ status: 'running', message: '正在求解站位…', round: snap.round, mapId: snap.mapId, seat: snap.seat, requestedAt, result: null, moves: [], layout: [], benched: [] });
    try {
      // 有推演时求解器只出候选（不跑自己的模拟），全部交给推演打分；首领回合推演不复核，求解器照常模拟
      const forecast = Boolean(this.opts.simHost?.());
      let res = await this.run(input, req, forecast ? 0 : undefined);
      if (res.ok && forecast && res.kind !== 'normal') res = await this.run(input, req);
      if (res.ok) res = await this.rescore(snap, res, requestedAt);
      if (res.ok && res.scoredBy === 'alphaark' && res.seeds === 0) {
        // 推演没能打分：退回求解器自己的模拟
        const notes = res.notes ?? [];
        res = await this.run(input, req);
        res = { ...res, notes: [...new Set([...(res.notes ?? []), ...notes])], scoredBy: 'alphaark' };
      }
      if (!res.ok) {
        this.set({ ...this.state, status: 'error', message: res.error || '求解失败', result: res });
      } else {
        const best = res.candidates?.[0];
        const gain = best && res.baseline && best.value != null && res.baseline.value != null ? best.value - res.baseline.value : null;
        // 差距在模拟的随机误差以内时不建议挪（几局模拟的分数会上下浮动，挪一堆干员只换来噪声不值得）
        const worthMoving = Boolean(best && !best.isBaseline && (gain == null || gain >= MIN_GAIN));
        const moves = worthMoving ? movesFromResult(snap, res) : [];
        // 棋盘视图总是能看到第 1 名（即使不建议挪），以及前几名候选
        const { layout, benched } = best ? layoutFromResult(snap, res, 0) : { layout: [], benched: [] };
        const options: PlacementOption[] = (res.candidates ?? []).slice(0, 3).map((c, i) => ({
          rank: c.rank ?? i + 1,
          isBaseline: c.isBaseline,
          value: c.value,
          lpLost: c.sim.lpLost ?? null,
          leaks: c.sim.leaks ?? null,
          ...layoutFromResult(snap, res, i),
        }));
        const message = !best
          ? '没有可用的候选站位'
          : best.isBaseline
            ? '当前站位已经是模拟里最好的'
            : !worthMoving
              ? `当前站位和最好的候选差不多（差 ${fmt(gain)} 分），不用挪`
              : `推荐站位：平均掉血 ${fmt(best.sim.lpLost)}（当前 ${fmt(res.baseline?.sim.lpLost)}）`;
        const by = res.scoredBy === 'arknights-live' ? '（按 arknights-live 推演）' : '（按求解器模拟）';
        this.set({ ...this.state, status: 'ready', message: best ? message + by : message, result: res, moves, layout, benched, options });
      }
    } catch (err) {
      this.set({ ...this.state, status: 'error', message: err instanceof Error ? err.message : String(err) });
    } finally {
      this.running = false;
    }
    return this.state;
  }

  /**
   * 用 arknights-live 自己的推演给求解器的前几名候选（加当前站位）重新打分排序，
   * 这样「最佳站位」和战前推演的结论一致，也用上实际的干员养成。推演不可用时保留求解器的排序。
   */
  private async forecastContext(snap: SimSnapshot): Promise<{ enemyScale?: Record<string, unknown>; unitFields?: Record<string, unknown> } | null> {
    const host = this.opts.simHost?.() ?? null;
    if (!host) return null;
    try {
      const r = (await runSim(host, snap, 1, true)) as unknown as { enemyScale?: Record<string, unknown> | null; unitFields?: Record<string, unknown> | null };
      return {
        ...(r?.enemyScale && typeof r.enemyScale === 'object' ? { enemyScale: r.enemyScale } : {}),
        ...(r?.unitFields && typeof r.unitFields === 'object' ? { unitFields: r.unitFields } : {}),
      };
    } catch (err) {
      this.opts.log?.(`[placement] 取推演的敌人强度和干员养成失败：${err instanceof Error ? err.message : String(err)}`);
      return null;
    }
  }

  private async rescore(snap: SimSnapshot, res: PlacementSolverOutput, requestedAt: number): Promise<PlacementSolverOutput> {
    const host = this.opts.simHost?.() ?? null;
    const notes = [...(res.notes ?? [])];
    const cands = [...(res.candidates ?? [])];
    if (res.baseline && !cands.some((c) => c.isBaseline)) cands.push(res.baseline);
    if (!host || !cands.length || res.kind !== 'normal') {
      if (res.kind === 'normal') notes.push('arknights-live 推演不可用，按求解器自己的模拟排序');
      return { ...res, notes, scoredBy: 'alphaark' };
    }
    const seeds = Math.max(1, Math.min(50, Math.floor(this.opts.simSeeds?.() ?? 10)));
    const scored: Array<{ c: PlacementCandidate; r: SimResult; v: number }> = [];
    let failed = 0;
    for (let i = 0; i < cands.length; i++) {
      if (this.state.requestedAt !== requestedAt) break;
      this.set({ ...this.state, message: `正在用 arknights-live 推演给候选站位打分（${i + 1}/${cands.length}）…` });
      const c = cands[i];
      try {
        const r = await runSim(host, snapshotWithLayout(snap, c.layout), seeds);
        scored.push({ c, r, v: liveValue(r, c.positionalLayers) });
      } catch (err) {
        failed++;
        this.opts.log?.(`[placement] 推演候选失败：${err instanceof Error ? err.message : String(err)}`);
      }
    }
    if (!scored.length) {
      notes.push('arknights-live 推演没能给候选打分，按求解器自己的模拟排序');
      return { ...res, notes, scoredBy: 'alphaark' };
    }
    if (failed) notes.push(`有 ${failed} 个候选推演失败，没参加排序`);
    // 平均分高的在前；同分时当前站位优先（不为噪声挪动）
    scored.sort((a, b) => (b.v - a.v) || (Number(b.c.isBaseline) - Number(a.c.isBaseline)));
    const toCand = (x: (typeof scored)[number], rank?: number): PlacementCandidate => ({
      ...x.c,
      ...(rank != null ? { rank } : {}),
      value: Number(x.v.toFixed(3)),
      sim: {
        lpLost: x.r.meanLpr,
        leaks: x.r.meanLeaks,
        battleLayers: Number((x.r.layerGains ?? []).reduce((a, g) => a + (g.avgLayers || 0), 0).toFixed(2)),
        kills: x.r.meanKills,
      },
      alphaSim: x.c.sim,
      alphaValue: x.c.value,
    });
    const baseIdx = scored.findIndex((x) => x.c.isBaseline);
    return {
      ...res,
      notes,
      seeds,
      scoredBy: 'arknights-live',
      candidates: scored.map((x, i) => toCand(x, i + 1)),
      baseline: baseIdx >= 0 ? toCand(scored[baseIdx], baseIdx + 1) : res.baseline,
      baselineRank: baseIdx >= 0 ? baseIdx + 1 : null,
    };
  }

  /** seeds 0 = 只出候选，不跑求解器自己的模拟 */
  private run(input: Record<string, unknown>, req: PlacementSolveRequest, seeds?: number): Promise<PlacementSolverOutput> {
    const args = ['solve-json', '-', '--root', this.opts.root, '--top', String(RESCORE_TOP)];
    if (seeds === 0) args.push('--seeds', '0');
    else if (req.seeds && req.seeds > 0) args.push('--seeds', String(Math.min(64, Math.floor(req.seeds))));
    if (req.k && req.k > 0) args.push('--k', String(Math.min(64, Math.floor(req.k))));
    return new Promise((resolve, reject) => {
      const child = spawn(this.opts.exePath, args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
      let out = '';
      let err = '';
      const timer = setTimeout(() => {
        child.kill();
        reject(new Error('站位求解超时'));
      }, this.opts.timeoutMs ?? 60_000);
      child.stdout.setEncoding('utf8');
      child.stderr.setEncoding('utf8');
      child.stdout.on('data', (d: string) => { out += d; });
      child.stderr.on('data', (d: string) => { err += d; });
      child.on('error', (e) => { clearTimeout(timer); reject(e); });
      child.on('close', (code) => {
        clearTimeout(timer);
        const line = out.trim().split(/\r?\n/).pop() ?? '';
        try {
          resolve(JSON.parse(line) as PlacementSolverOutput);
        } catch {
          this.opts.log?.(`[placement] exit ${code}: ${err.slice(0, 500)}`);
          reject(new Error(`求解器没有返回结果（退出码 ${code}）${err ? `：${err.trim().split(/\r?\n/).pop()}` : ''}`));
        }
      });
      child.stdin.end(JSON.stringify(input));
    });
  }
}

function fmt(x: number | null | undefined): string {
  return x == null ? '-' : x.toFixed(2);
}

/** 在 arknights-live 的推演后台跑一个局面，等结果 */
function runSim(host: PlacementSimHost, snapshot: SimSnapshot, seeds: number, scaleOnly = false): Promise<SimResult> {
  return new Promise((resolve, reject) => {
    const id = host.nextId();
    const timer = setTimeout(() => { host.cancel(id); reject(new Error('推演超时')); }, 120_000);
    host.run({
      id, priority: 'high', snapshot, seeds, seedOffset: 0, scaleOnly,
      result: (r) => { clearTimeout(timer); resolve(r); },
      error: (e) => { clearTimeout(timer); reject(new Error(e)); },
    });
  });
}
