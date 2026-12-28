import type { SimSnapshot } from '../../engine/engine';
import type { SimHost, SimJob, SimResult } from '../sim-service';

export interface Capabilities {
  gameVersions: string[];
  modes: string[];
  regular: boolean;
  boss: boolean;
  probe: boolean;
}

/** run 与现有宿主共用回调协议。进度、探针、部分结果均不是终态。 */
export abstract class SimBackend {
  abstract readonly id: string;
  abstract capabilities(signal?: AbortSignal): Promise<Capabilities>;
  abstract run(job: SimJob, signal?: AbortSignal): void;
  constructor(protected readonly host: SimHost, private nextId = () => host.nextId()) {}

  /** 低优先级，同一 seedOffset 复核。层数不能套用面板的四舍五入或展示阈值。 */
  evaluate(snapshot: SimSnapshot, seeds: number, signal?: AbortSignal): Promise<SimResult> {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      if (snapshot.round < 1 || snapshot.round > 13) return reject(new Error('仅支持常规回合复核'));
      const abort = () => reject(signal?.reason);
      const done = () => signal?.removeEventListener('abort', abort);
      signal?.addEventListener('abort', abort, { once: true });
      this.run({
        id: this.nextId(), priority: 'low', snapshot, seeds, seedOffset: 0,
        error: message => { done(); reject(new Error(message)); },
        result: (result, raw) => {
          done();
          if (!raw) return reject(new Error('缺少原始复核统计'));
          if (raw.seeds !== seeds || raw.leaksList.length !== seeds || !raw.unitLayers)
            return reject(new Error('复核样本不完整'));
          resolve({
            ...result,
            meanLpr: raw.lprSum / seeds,
            meanLeaks: raw.leaksList.reduce((n, value) => n + value, 0) / seeds,
            clearProb: raw.leaksList.filter(n => n === 0).length / seeds,
            layerGains: raw.layerGains.map(g => ({ ...g, avgLayers: g.total / seeds })),
            unitLayerStats: raw.unitLayers.map(({ capBonds, ...u }) => ({
              ...u, avgLayers: u.total / seeds,
              ...(capBonds?.length ? { capBonds: capBonds.map(b => ({ ...b })) } : {}),
              bonds: u.bonds.map(b => ({ ...b, avgLayers: b.total / seeds })),
            })),
          });
        },
      }, signal);
    });
  }
}

export class StrongholdBackend extends SimBackend {
  readonly id = 'builtin:stronghold-js';
  async capabilities(): Promise<Capabilities> {
    return { gameVersions: ['*'], modes: ['*'], regular: true, boss: true, probe: true };
  }
  run(job: SimJob, signal?: AbortSignal) {
    if (!signal) return this.host.run(job);
    if (signal.aborted) return;
    const abort = () => this.host.cancel(job.id);
    const done = () => signal.removeEventListener('abort', abort);
    signal.addEventListener('abort', abort, { once: true });
    this.host.run({
      ...job,
      error: reason => { done(); job.error(reason); },
      result: (result, raw) => { done(); job.result(result, raw); },
      boss: (result, partial) => { if (!partial) done(); job.boss?.(result, partial); },
    });
  }
}
