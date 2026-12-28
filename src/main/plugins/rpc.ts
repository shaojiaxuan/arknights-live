import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import path from 'node:path';

const MAX_LINE = 4 * 1024 * 1024;
const aborted = () => new DOMException('插件请求已取消', 'AbortError');

interface Pending {
  resolve: (result: unknown) => void;
  reject: (err: Error) => void;
  progress?: (value: unknown) => void;
  cleanup: () => void;
}

/**
 * 一个已授权的 Tier 2 插件对应一个惰性会话。仅运行管理器重新校验的入口。
 * 进程隔离便于终止故障插件，不提供操作系统沙箱。
 */
export class PluginRpc {
  private child?: ChildProcessWithoutNullStreams;
  private handshake?: Promise<unknown>;
  private waiters = 0;
  private ready = false;
  private sequence = 0;
  private pending = new Map<number, Pending>();
  private cancelled = new Set<number>();
  private idleTimer?: NodeJS.Timeout;
  private reason: string | null = null;

  constructor(private readonly resolveEntry: () => string, private readonly timeoutMs = 5000,
    private readonly onTrip?: (reason: string) => void) {}

  get failure(): string | null { return this.reason; }

  /** 并发消费者共享握手，取消其中一个不影响其他消费者。 */
  async hello(signal?: AbortSignal): Promise<unknown> {
    if (signal?.aborted) throw aborted();
    if (this.reason) throw new Error(this.reason);
    if (!this.handshake) {
      try {
        this.start();
      } catch {
        this.trip('插件入口无效或进程启动失败');
        throw new Error(this.reason!);
      }
      const child = this.child;
      this.handshake = this.request('hello', { protocol: 1 }).then(value => {
        if (child !== this.child) throw new Error('插件会话已关闭');
        this.ready = true;
        return value;
      });
    }
    if (this.ready) return this.handshake;
    const handshake = this.handshake;
    this.waiters++;
    let cancel: () => void;
    const interruption = new Promise<never>((_, reject) => {
      cancel = () => reject(aborted());
      signal?.addEventListener('abort', cancel, { once: true });
    });
    try {
      return await Promise.race([handshake, interruption]);
    } finally {
      signal?.removeEventListener('abort', cancel!);
      this.waiters--;
      if (!this.waiters && !this.ready && handshake === this.handshake) this.stop(aborted());
    }
  }

  async call(method: 'simulate' | 'propose', params: unknown, signal?: AbortSignal,
    onProgress?: (value: unknown) => void): Promise<unknown> {
    if (signal?.aborted) throw aborted();
    if (!this.ready) throw new Error(this.reason || '插件尚未完成握手');
    return this.request(method, params, signal, onProgress);
  }

  private request(method: string, params: unknown, signal?: AbortSignal, progress?: Pending['progress']) {
    const id = ++this.sequence;
    return new Promise<unknown>((resolve, reject) => {
      const timer = setTimeout(() => this.trip('插件请求超时'), this.timeoutMs);
      const cancel = () => {
        this.cancelled.add(id);
        this.take(id)?.reject(aborted());
        this.write({ id, method: 'cancel' });
      };
      this.pending.set(id, {
        resolve, reject, progress,
        cleanup: () => {
          clearTimeout(timer);
          signal?.removeEventListener('abort', cancel);
        },
      });
      signal?.addEventListener('abort', cancel, { once: true });
      this.write({ id, method, params });
    });
  }

  private take(id: number): Pending | undefined {
    const req = this.pending.get(id);
    if (!req) return;
    this.pending.delete(id);
    req.cleanup();
    // 若插件不回复取消，待其他请求完成后清退。下次调用会重新握手。
    if (this.cancelled.size && !this.pending.size) {
      clearTimeout(this.idleTimer);
      this.idleTimer = setTimeout(() => {
        if (!this.pending.size && this.cancelled.size) this.stop(aborted());
      }, 250);
    }
    return req;
  }

  private write(message: object): void {
    try {
      const line = JSON.stringify(message);
      const stream = this.child?.stdin;
      if (!stream?.writable || stream.writableLength + Buffer.byteLength(line) > MAX_LINE)
        throw new Error('插件输入超过限制');
      stream.write(line + '\n');
    } catch {
      this.trip('插件输入管道不可用或请求过大');
    }
  }

  private receive(line: string): void {
    const msg = JSON.parse(line);
    if (!Number.isSafeInteger(msg?.id) || msg.id <= 0 || msg.id > this.sequence ||
      ['result', 'progress', 'error'].filter(k => Object.hasOwn(msg, k)).length !== 1) {
      this.trip('插件响应格式无效');
      return;
    }
    const req = this.pending.get(msg.id);
    if (!req) {
      if (!('progress' in msg)) this.cancelled.delete(msg.id);
      return;
    }
    if ('error' in msg) return this.trip('插件返回错误');
    if ('progress' in msg) {
      if (!req.progress) return this.trip('插件发送非预期进度');
      req.progress(msg.progress);
      return;
    }
    this.take(msg.id)?.resolve(msg.result);
  }

  private start(): void {
    const entry = this.resolveEntry();
    if (!path.isAbsolute(entry) || !/\.[cm]js$/i.test(entry)) throw new Error('插件入口路径无效');
    const env: NodeJS.ProcessEnv = { ELECTRON_RUN_AS_NODE: '1' };
    if (process.platform === 'win32') env.SystemRoot = process.env.SystemRoot;
    const child = spawn(process.execPath, [entry], {
      cwd: path.dirname(process.execPath), env, windowsHide: true, stdio: 'pipe',
    });
    this.child = child;
    const kill = () => {
      if (child.exitCode == null && child.signalCode == null) child.kill('SIGKILL');
    };
    process.once('exit', kill);
    const fail = () => {
      if (this.child !== child) return;
      if (!this.pending.size && this.cancelled.size) this.stop(aborted());
      else this.trip('插件进程退出或通信失败');
    };
    child.once('close', () => process.off('exit', kill));
    child.once('exit', fail);
    for (const stream of [child.stdin, child.stdout, child.stderr]) stream.on('error', fail);
    child.on('error', fail);
    child.stderr.resume();
    child.stdout.once('end', fail);
    // 按字节设限，避免 readline 无限缓存无换行输出。跨块 UTF-8 由流式解码器处理。
    const decoder = new TextDecoder('utf-8', { fatal: true });
    let size = 0, line = '';
    child.stdout.on('data', (chunk: Buffer) => {
      try {
        let start = 0;
        while (start < chunk.length && this.child === child) {
          const newline = chunk.indexOf(10, start);
          const end = newline < 0 ? chunk.length : newline;
          size += end - start;
          if (size > MAX_LINE) return this.trip('插件响应过大');
          line += decoder.decode(chunk.subarray(start, end), { stream: newline < 0 });
          if (newline < 0) return;
          this.receive(line);
          size = 0;
          line = '';
          start = newline + 1;
        }
      } catch {
        if (this.child === child) this.trip('插件响应解析或进度校验失败');
      }
    });
  }

  private stop(error: Error): void {
    const child = this.child;
    this.child = undefined;
    this.ready = false;
    this.handshake = undefined;
    this.cancelled.clear();
    clearTimeout(this.idleTimer);
    for (const id of this.pending.keys()) this.take(id)?.reject(error);
    if (child) {
      child.stdin.destroy();
      child.stdout.destroy();
      child.stderr.destroy();
      if (child.exitCode == null && child.signalCode == null) child.kill('SIGKILL');
    }
  }

  trip(reason: string): void {
    if (this.reason) return;
    this.reason = reason || '插件会话异常';
    this.stop(new Error(this.reason));
    this.onTrip?.(this.reason);
  }

  dispose(): void {
    this.reason ??= '插件会话已关闭';
    this.stop(new Error(this.reason));
  }
}
