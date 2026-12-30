import type { SimSnapshot } from '../../engine/engine';
import type { SimHost, SimIdlePolicy, SimJob, BossPrediction, SimResult } from '../sim-service';
import { decodeHello, decodeResult, progress } from './compute-wire';
import { FormationOptimizer, parseProposals, type FormationProposer } from './formation';
import type { PluginManager } from './manager';
import { PluginRpc } from './rpc';
import { SimBackend, StrongholdBackend } from './sim-backend';
import type { ComputePluginKind } from './types';

type Selection = NonNullable<ReturnType<PluginManager['getCompute']>>;
const supports = (values: string[], id: string | null) => values.includes('*') || (id != null && values.includes(id));
const input = (snapshot: SimSnapshot): SimSnapshot => ({
  ...snapshot, actualBattle: null, teammates: snapshot.teammates?.map(input),
});

class Endpoint {
  readonly rpc: PluginRpc;
  constructor(readonly selection: Selection, readonly kind: ComputePluginKind,
    private manager: PluginManager, timeout?: number, onTrip?: () => void) {
    this.rpc = new PluginRpc(selection.resolveEntry, timeout, reason => {
      onTrip?.();
      this.notice(reason);
    });
  }

  async capabilities(signal?: AbortSignal) {
    return decodeHello(await this.rpc.hello(signal), this.kind);
  }

  async supports(s: SimSnapshot, signal?: AbortSignal) {
    const versions = this.selection.gameVersions;
    if (versions?.length && !supports(versions, s.gameVersion)) return false;
    const caps = await this.capabilities(signal);
    return supports(caps.gameVersions, s.gameVersion) && supports(caps.modes, s.modeId) &&
      (s.round <= 13 ? caps.regular : s.round <= 15 && caps.boss && caps.probe);
  }

  notice(reason: string | null) {
    if (this.manager.getCompute(this.kind)?.key === this.selection.key) this.manager.setComputeNotice(this.kind, reason);
  }

  fail() {
    this.rpc.trip('插件返回数据无效');
  }
}

class ExternalBackend extends SimBackend {
  readonly id: string;
  constructor(host: SimHost, readonly endpoint: Endpoint) {
    super(host);
    this.id = endpoint.selection.id;
  }

  capabilities(signal?: AbortSignal) { return this.endpoint.capabilities(signal); }

  async run(job: SimJob, signal?: AbortSignal) {
    const ep = this.endpoint;
    let result: SimResult | BossPrediction;
    try {
      if (!await ep.supports(job.snapshot, signal)) {
        if (!signal?.aborted) job.error('当前版本、模式或回合能力不匹配');
        return;
      }
      const value = await ep.rpc.call('simulate', {
        snapshot: input(job.snapshot), seeds: job.seeds, seedOffset: job.seedOffset, priority: job.priority,
      }, signal, event => progress(job, event));
      result = decodeResult(job, value, this.id);
    } catch {
      if (signal?.aborted) return;
      ep.fail();
      job.error(ep.rpc.failure!);
      return;
    }
    if (signal?.aborted) return;
    if (ep.rpc.failure) return job.error(ep.rpc.failure);
    ep.notice(null);
    if (job.snapshot.round >= 14) job.boss?.(result as BossPrediction, false);
    else job.result(result as SimResult);
  }
}

class ExternalProposer implements FormationProposer {
  readonly lifetime = new AbortController();
  dispose() {
    this.lifetime.abort();
    this.endpoint.rpc.dispose();
  }
  constructor(readonly endpoint: Endpoint) {}
  async propose(snapshot: SimSnapshot, signal?: AbortSignal) {
    const ep = this.endpoint;
    try {
      if (!await ep.supports(snapshot, signal)) {
        ep.notice('提案能力不匹配，保留原阵');
        return [];
      }
      const proposals = parseProposals(await ep.rpc.call('propose', { snapshot: input(snapshot) }, signal));
      ep.notice(null);
      return proposals;
    } catch {
      signal?.throwIfAborted();
      ep.fail();
      return [];
    }
  }
}

/** 两条 SimService 共用原宿主的请求序号和优先级队列。无插件时直达内置 run。 */
export class ComputeRegistry implements SimHost {
  private provider?: StrongholdBackend;
  private external?: ExternalBackend;
  private proposer?: ExternalProposer;
  private pending = new Map<number, AbortController>();
  private closed = false;
  private exact?: SimHost;
  private idlePolicy?: SimIdlePolicy;

  constructor(private host: SimHost, private options: {
    createExact?: () => SimHost;
    timeoutMs?: number;
    invalidate?: () => void;
  } = {}) {}

  get builtin() {
    if (!this.provider) {
      this.exact = this.options.createExact?.();
      if (this.idlePolicy) this.exact?.setIdlePolicy?.(this.idlePolicy);
      this.provider = new StrongholdBackend(this.exact ?? this.host, () => this.nextId());
    }
    return this.provider;
  }

  setIdlePolicy(policy: SimIdlePolicy): void {
    this.idlePolicy = policy;
    this.host.setIdlePolicy?.(policy);
    this.exact?.setIdlePolicy?.(policy);
  }

  private fallback(job: SimJob) {
    const builtin = this.builtin;
    // 配置了其他 SP_ROOT 时，发行包样本不能记到该引擎的校准账本。
    if (!this.exact) return builtin.run(job);
    builtin.run({ ...job, result: (result, raw) => job.result({ ...result, providerId: builtin.id }, raw) });
  }

  /** 只在后端身份变化时刷新两条链路，主题、音量、回退提示不触发重算。 */
  sync(manager: PluginManager): boolean {
    if (this.closed) return false;
    const backend = manager.getCompute('sim-backend');
    const proposer = manager.getCompute('formation-proposer');
    if (proposer?.key !== this.proposer?.endpoint.selection.key) {
      this.proposer?.dispose();
      this.proposer = proposer ? new ExternalProposer(new Endpoint(proposer, 'formation-proposer', manager, this.options.timeoutMs)) : undefined;
    }
    if (backend?.key === this.external?.endpoint.selection.key) return false;
    this.external?.endpoint.rpc.dispose();
    this.external = backend ? new ExternalBackend(this.host, new Endpoint(backend, 'sim-backend', manager, this.options.timeoutMs, this.options.invalidate)) : undefined;
    return true;
  }

  /** REQ-018 入口。即使偏好选择了其他 SP_ROOT，也只信任发行包内置引擎。 */
  async optimize(snapshot: SimSnapshot, seeds?: number, signal?: AbortSignal) {
    const proposer = this.proposer;
    if (!proposer || this.closed) return null;
    const lifetime = proposer.lifetime.signal;
    const result = await new FormationOptimizer(this.builtin, proposer).optimize(snapshot, seeds,
      signal ? AbortSignal.any([signal, lifetime]) : lifetime);
    return this.proposer === proposer && !this.closed ? result : null;
  }

  get ready() { return this.host.ready; }
  nextId() { return this.host.nextId(); }
  run(job: SimJob): void {
    if (this.closed) return job.error('模拟后台已关闭');
    const backend = this.external;
    if (!backend) return this.options.createExact ? this.host.run(job) : this.builtin.run(job);
    if (backend.endpoint.rpc.failure) return this.fallback(job);
    const controller = new AbortController();
    this.pending.set(job.id, controller);
    backend.run({
      ...job,
      error: reason => {
        if (controller.signal.aborted) return;
        backend.endpoint.notice(reason);
        job.resetProgress?.();
        if (!controller.signal.aborted) this.fallback(job);
      },
    }, controller.signal).finally(() => this.pending.delete(job.id));
  }

  cancel(id: number) {
    this.pending.get(id)?.abort();
    this.host.cancel(id);
    this.exact?.cancel(id);
  }

  dispose(immediate = false) {
    if (this.closed) return;
    this.closed = true;
    for (const controller of this.pending.values()) controller.abort();
    this.external?.endpoint.rpc.dispose();
    this.proposer?.dispose();
    this.exact?.dispose(immediate);
    this.host.dispose(immediate);
  }
}
