import type { SimSnapshot } from '../../engine/engine';
import type { SimResult } from '../sim-service';
import type { SimBackend } from './sim-backend';

/** 外置提案只能描述已部署干员换位，不能提供评分、改写养成或变更出怪。 */
export interface FormationProposal {
  moves: Array<{ uid: number; x: number; y: number }>;
}

export interface FormationProposer {
  propose(snapshot: SimSnapshot, signal?: AbortSignal): Promise<FormationProposal[]>;
}

export interface VerifiedFormation {
  proposal: FormationProposal;
  baseline: SimResult;
  result: SimResult;
}

export function parseProposals(value: unknown): FormationProposal[] {
  if (!Array.isArray(value) || value.length > 8) throw new Error('提案必须是至多 8 项的数组');
  return value.map(item => {
    if (!item || Object.keys(item).length !== 1 || !Array.isArray(item.moves)
      || item.moves.length < 2 || item.moves.length > 32) throw new Error('换位列表无效');
    const moves = item.moves.map((move: unknown) => {
      if (!move || typeof move !== 'object' || Object.keys(move).length !== 3) throw new Error('换位字段无效');
      const { uid, x, y } = move as Record<string, number>;
      if (![uid, x, y].every(Number.isSafeInteger)) throw new Error('换位数据必须是整数');
      return { uid, x, y };
    });
    return { moves };
  });
}

function applyMoves(snapshot: SimSnapshot, { moves }: FormationProposal): SimSnapshot | null {
  const targets = new Map(moves.map(m => [m.uid, m]));
  if (targets.size !== moves.length) return null;
  const available = new Set<string>();
  const board = snapshot.board.map(unit => {
    const target = targets.get(unit.uid);
    if (!target) return unit;
    available.add(`${unit.x},${unit.y}`);
    return { ...unit, x: target.x, y: target.y };
  });
  // 只置换本提案中干员原本占用的格子，拒绝未知 uid、重叠、越界和原地不动。
  if (available.size !== moves.length || !moves.every(m => available.delete(`${m.x},${m.y}`))) return null;
  if (board.every((u, i) => u.x === snapshot.board[i].x && u.y === snapshot.board[i].y)) return null;
  return { ...snapshot, board };
}

function valid(result: SimResult, snapshot: SimSnapshot, seeds: number): boolean {
  return result.round === snapshot.round && result.seat === snapshot.seat && result.seeds === seeds
    && result.errors === 0 && [result.meanLeaks, result.meanLpr, result.clearProb].every(n => Number.isFinite(n) && n >= 0)
    && result.clearProb <= 1 && Array.isArray(result.layerGains);
}

// 比较内置评估的未裁剪统计。其他盟约或干员的增益不能抵消任意一项下降。
function floors(result: SimResult): Map<string, number> {
  const layers = new Map<string, number>();
  for (const g of result.layerGains) layers.set('bond/' + g.id, g.avgLayers);
  for (const u of result.unitLayerStats ?? []) {
    layers.set('unit/' + u.uid, u.avgLayers);
    for (const g of u.bonds) layers.set(`source/${u.uid}/${g.id}`, g.avgLayers);
  }
  return layers;
}

function preservesLayers(baseline: Map<string, number>, result: SimResult): boolean {
  const candidate = floors(result);
  for (const [id, before] of baseline) {
    const after = candidate.get(id) ?? 0;
    if (!Number.isFinite(after) || !(after >= before)) return false;
  }
  return true;
}

function improves(candidate: SimResult, original: SimResult): boolean {
  return candidate.meanLeaks <= original.meanLeaks && candidate.meanLpr <= original.meanLpr
    && candidate.clearProb >= original.clearProb && (candidate.meanLeaks < original.meanLeaks
      || candidate.meanLpr < original.meanLpr || candidate.clearProb > original.clearProb);
}

/** 常规关提案调度。没有通过全部门禁的方案时，保留原阵。 */
export class FormationOptimizer {
  constructor(private readonly builtin: SimBackend, private readonly proposer: FormationProposer) {
    if (builtin.id !== 'builtin:stronghold-js') throw new Error('仅允许内置推演后端复核');
  }

  async optimize(input: SimSnapshot, seeds = 10, signal?: AbortSignal): Promise<VerifiedFormation | null> {
    signal?.throwIfAborted();
    if (input.boss || !Number.isInteger(input.round) || input.round < 1 || input.round > 13 || input.board.length < 2) return null;
    if (!Number.isInteger(seeds) || seeds < 1 || seeds > 30) throw new RangeError('复核样本数必须在 1 到 30 之间');
    const snapshot = structuredClone(input);
    snapshot.actualBattle = null;
    const proposals = parseProposals(await this.proposer.propose(structuredClone(snapshot), signal));
    signal?.throwIfAborted();
    if (!proposals.length) return null;

    // 固定原阵，使用同一内置后端、相同种子序列重算，绝不采信提案方的分数。
    const baseline = await this.builtin.evaluate(snapshot, seeds, signal);
    signal?.throwIfAborted();
    if (!valid(baseline, snapshot, seeds)) return null;
    const minimum = floors(baseline);
    let best: VerifiedFormation | null = null;
    for (const proposal of proposals) {
      const candidate = applyMoves(snapshot, proposal);
      if (!candidate) continue;
      const result = await this.builtin.evaluate(candidate, seeds, signal);
      signal?.throwIfAborted();
      if (!valid(result, snapshot, seeds) || result.scheduledCount !== baseline.scheduledCount) continue;
      if (!preservesLayers(minimum, result) || !improves(result, best?.result ?? baseline)) continue;
      best = { proposal, baseline, result };
    }
    return best;
  }
}
