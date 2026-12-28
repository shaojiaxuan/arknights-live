import type { Frame } from '../engine/engine';

export function tcpCounts() {
  return { c2s: 0, s2c: 0, c2sBytes: 0, s2cBytes: 0 };
}

export function countTcp(counts: ReturnType<typeof tcpCounts>, toServer: boolean, bytes: number) {
  if (toServer) {
    counts.c2s++;
    counts.c2sBytes += bytes;
  } else {
    counts.s2c++;
    counts.s2cBytes += bytes;
  }
}

/** Only frames delivered to the current match count, including classified proxy traffic. */
export class MatchHealth {
  readonly frames = { c2s: 0, s2c: 0, profile300: 0, round302: 0, sync306: 0 };
  private checked = false;
  private warnedAt: number | null = null;
  private lastDown: number;
  private upCount = 0;
  private firstUp: number | null = null;
  private lastUp = 0;
  private hasBusiness = false;

  constructor(private readonly started: number) {
    this.lastDown = started;
  }

  sample(batch: readonly Frame[], now: number) {
    let receivedDown = false;
    for (const f of batch) {
      this.frames[f.dir]++;
      if (f.dir === 'c2s') {
        this.upCount++;
        this.firstUp ??= now;
        this.lastUp = now;
        if (f.msg !== 1) this.hasBusiness = true;
        continue;
      }
      // 整局计数留给诊断。断流只看最近一次下行之后的上行活动。
      receivedDown = true;
      this.lastDown = now;
      this.upCount = 0;
      this.firstUp = null;
      this.hasBusiness = false;
      if (f.msg === 300) this.frames.profile300++;
      else if (f.msg === 302) this.frames.round302++;
      else if (f.msg === 306) this.frames.sync306++;
    }
    if (now - this.started < 15_000) return;
    const firstCheck = !this.checked;
    this.checked = true;
    if (this.warnedAt !== null) {
      if (receivedDown) {
        this.warnedAt = null;
        return 'recovered';
      }
      if (now - this.warnedAt >= 60_000) {
        this.warnedAt = now;
        return 'persistent';
      }
    } else if (now - this.lastDown >= 15_000 && this.hasBusiness && this.upCount >= 3 &&
               this.firstUp !== null && this.lastUp - this.firstUp >= 6_000 && now - this.lastUp <= 10_000) {
      this.warnedAt = now;
      return 'one-way';
    }
    if (firstCheck) return 'initial';
  }
}
