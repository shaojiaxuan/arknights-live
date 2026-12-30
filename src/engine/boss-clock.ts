import type { CombatPacket } from './combat';

// 第三期 Boss 步进模式。固定更新的毫秒数取整后才用于每一步的整除，
// 战斗逻辑则按每帧 50 ms 推进。追帧会改变收包节奏，不会改变这笔帧数。
const FIRST_STEP = 40;
const FIXED_UPDATE_MS = 33;
const FRAMES_PER_SECOND = 20;

// 共享血量更新的前两项为 HP 和组号，后续各项确认该组的伤害步。
// 同一步可能确认多个组、多个上报，只保留计时所需的数字。
function readStep({ seq, duration, actions }: CombatPacket) {
  let confirmed = -1;
  const killed = actions.some(a => a.op === 8 && a.params[0] === 0);
  for (const { op, params } of actions) {
    if (op !== 8 || (killed && params[0] !== 0)) continue;
    for (let i = 2; i < params.length; i++) {
      const ref = params[i];
      if (ref >= FIRST_STEP && ref <= seq) confirmed = Math.max(confirmed, ref);
    }
  }
  return { frames: Math.floor((duration ?? 0) / FIXED_UPDATE_MS), confirmed, killed };
}

/** 每个 Boss 回合独立计时。只把估算秒数放进快照，步序列留在引擎里。 */
export class BossDamageClock {
  private readonly openingFrames: number;
  private readonly through: number[] = [];
  private readonly pending = new Map<number, ReturnType<typeof readStep>>();
  private lastSeen = FIRST_STEP - 1;
  private lag: number | null = null;
  private liveStep = -1;
  private killed = false;

  constructor(round: number) {
    // 进入步进模式后，预置对象、依次处理 10 个手牌槽、重建棋盘各等一帧。
    const prepareFrames = 1 + 10 + 1;
    const deployFrames = Math.round((2 + round * 0.1) * FRAMES_PER_SECOND);
    // 部署结束再等一帧，解锁费用后等 0.5 秒。自出怪调度开始计时，
    // 包含 Boss 及部件的登场延迟和我方起手时间。R14 共扣 91 帧，R15 扣 93 帧。
    this.openingFrames = prepareFrames + deployFrames + 1 + 0.5 * FRAMES_PER_SECOND;
  }

  /** 接收去重后的下行步，普通下发和断线补帧共用同一顺序。 */
  observe(packet: CombatPacket, finished: boolean): void {
    if (this.killed || packet.seq < FIRST_STEP + this.through.length) return;
    const incoming = readStep(packet);
    // 结算和归零可能在同一毫秒以任意顺序到达。允许迟到的归零确认
    // 回指结算前的伤害，也允许补齐之前的缺步，但不延长战斗。
    if (finished && packet.seq > this.lastSeen) {
      if (!incoming.killed || incoming.confirmed < 0 || incoming.confirmed > this.lastSeen) return;
    }
    this.lastSeen = Math.max(this.lastSeen, packet.seq);
    this.pending.set(packet.seq, incoming);
    while (!this.killed) {
      const seq = FIRST_STEP + this.through.length;
      const step = this.pending.get(seq);
      if (!step) return;
      this.pending.delete(seq);
      this.through.push((this.through.at(-1) ?? 0) + step.frames);
      // 首次确认后，无伤害的步仍按上次观测到的延迟推进。晚到的确认
      // 不让实时计时倒退，击杀时按归零通知实际确认的最后一步定格。
      if (step.confirmed >= 0) this.lag = seq - step.confirmed;
      this.killed = step.killed;
      if (this.killed) this.liveStep = step.confirmed;
      else if (this.lag != null) this.liveStep = Math.max(this.liveStep, seq - this.lag);
    }
    this.pending.clear();
  }

  seconds(finished: boolean): number | null {
    if (this.pending.size) return null;
    // 未击杀时计至战斗结束，不截在最后一次命中。
    const end = finished && !this.killed ? this.through.length - 1 : this.liveStep - FIRST_STEP;
    if (end < 0) return null;
    const frames = this.through[end] - this.openingFrames;
    return frames > 0 ? frames / FRAMES_PER_SECOND : null;
  }
}
