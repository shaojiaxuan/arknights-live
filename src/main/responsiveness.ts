import type { LogSink } from './logger';

export const HEARTBEAT_MS = 1000;

/** 用单调时钟测量定时器超期。恢复后才能记录，不能据此归因到某个渲染进程。 */
export class Responsiveness {
  private lastTick: number | null;
  private lastWarning = -Infinity;
  private hotkeysMs = 0;
  private slowest: { operation: string; durationMs: number } | undefined;

  constructor(
    private readonly log: LogSink,
    private readonly context: () => Record<string, unknown>,
    private readonly now = () => performance.now(),
  ) {
    this.lastTick = now();
  }

  setSuspended(suspended: boolean): void {
    this.lastTick = suspended ? null : this.now();
    this.slowest = undefined;
    this.hotkeysMs = 0;
  }

  /** 只测同步调用，聚合同一周期内最慢的一次，不保存窗口内容。 */
  measure(operation: 'window-sample' | 'hotkeys' | 'live-broadcast', run: () => void): void {
    const start = this.now();
    try {
      run();
    } finally {
      const durationMs = Math.round(this.now() - start);
      if (operation === 'hotkeys') this.hotkeysMs = Math.max(this.hotkeysMs, durationMs);
      if (durationMs >= 500 && durationMs > (this.slowest?.durationMs ?? 0)) {
        this.slowest = { operation, durationMs };
      }
    }
  }

  tick(): void {
    if (this.lastTick === null) return;
    const now = this.now();
    const delayMs = Math.round(now - this.lastTick - HEARTBEAT_MS);
    this.lastTick = now;
    const slowest = this.slowest;
    const maxHotkeysMs = this.hotkeysMs;
    this.hotkeysMs = 0;
    this.slowest = undefined;
    if (delayMs < 1000 && !slowest) return;
    if (now - this.lastWarning < 5000 && delayMs < 5000) return;
    this.lastWarning = now;
    this.log('warn', delayMs >= 1000 ? 'main loop delayed' : 'slow main callback', {
      delayMs: Math.max(0, delayMs), slowest, maxHotkeysMs, ...this.context(),
    });
    // 同步日志写入本身不应引发连续告警。
    this.lastTick = this.now();
  }
}
