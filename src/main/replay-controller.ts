import * as path from 'node:path';
import type { ChessData } from '../engine/chess';
import { LiveEngine, computeRoundMarks, detectSeat, type Step, type Frame, type RoundMark, type ViewState } from '../engine/engine';
import { resolveChessData } from '../engine/version';
import type { MatchRecord } from '../engine/record';
import type { SimService } from './sim-service';

const TURBO = 25;
const SETTLE_MS = 1200;

/** 实时与回放各持有一个实例。挂起步骤等下一步或超时后再用最新状态修正。 */
export class FrameStream {
  private held: { steps: Step[]; at: number } | null = null;
  private pendingSteps: Step[] = [];
  private history: Step[] = [];
  private recent: Array<{ t: number; dir: string; msg: number; len: number }> = [];
  private lastStateSent = '';
  private needReset = true;

  constructor(readonly engine: LiveEngine, readonly sim: SimService) {}

  flushHeld(): void {
    if (!this.held) return;
    const list = this.held.steps;
    const last = list[list.length - 1];
    // 这段时间里到达的补正（327 重排、效果给的干员、金额回填）都归到最后一步
    if (last) last.state = this.engine.snapshot();
    this.pendingSteps.push(...list);
    this.held = null;
  }

  pushFrame(f: Frame, fromSeek = false): boolean {
    // 1/2 是心跳（每秒好几条 12 字节），仍喂给状态机，但不占「最近收包」的位置
    if (f.msg !== 1 && f.msg !== 2) {
      this.recent.push({ t: f.t, dir: f.dir, msg: f.msg, len: f.data.length });
      if (this.recent.length > 12) this.recent.shift();
    }
    const prevPhase = this.engine.current.phase;
    const prevRound = this.engine.current.round;
    const steps = this.engine.push(f);
    if (!fromSeek) {
      const cur = this.engine.current;
      if (cur.round >= 1 && cur.battle) {
        this.sim.recordBattleResult(cur.round, cur.battle);
      }
      if (cur.phase === 'battle' && (prevPhase !== 'battle' || prevRound !== cur.round)) {
        this.sim.noteBattleStart(this.engine);
      }
    }
    if (steps.length) {
      this.flushHeld();                 // 新的一步来了 → 上一步的状态已经稳定，先落地
      this.held = { steps, at: Date.now() };
      this.history.push(...steps);      // this.history 里放同一批对象，flush 时刷新的 state 也会同步过去
    }
    return steps.length > 0;
  }

  settle(): void {
    if (this.held && Date.now() - this.held.at >= SETTLE_MS) this.flushHeld();
  }

  addStep(step: Step): void {
    this.flushHeld();
    this.history.push(step);
    this.pendingSteps.push(step);
  }

  takeFrame(state: ViewState, force = false, full = false) {
    const reset = full || this.needReset;
    const sig = JSON.stringify({ ...state, syncedAt: 0 });
    if (!force && !reset && !this.pendingSteps.length && sig === this.lastStateSent) return null;
    // 全量日志已包含末步，不能在下次增量中重复发送。
    if (reset) this.flushHeld();
    this.needReset = false;
    this.lastStateSent = sig;
    const steps = this.pendingSteps;
    this.pendingSteps = [];
    return { state, steps, history: reset ? this.history : null, reset, recent: this.recent };
  }
}

export class ReplayController {
  private stream: FrameStream;
  private record: MatchRecord | null = null;
  private recordSeat = 4;
  private cursor = 0;
  private playing = false;
  private speed = 1;
  private skipBattle = true;
  private timer: NodeJS.Timeout | null = null;
  private baseWall = 0;
  private baseRecord = 0;
  private t0 = 0;
  private lastTickAt = 0;
  private skipping = false;
  private marks: RoundMark[] = [];
  private deferAuto = false;

  constructor(
    private readonly chess: ChessData,
    readonly sim: SimService,
    private readonly onUpdate: (force: boolean, preserveView: boolean) => void,
  ) {
    this.stream = new FrameStream(new LiveEngine(chess, 4, false), sim);
  }

  get engine() { return this.stream.engine; }
  get loaded() { return this.record; }
  hasRecord(): boolean { return this.record !== null; }

  get info() {
    const rec = this.record;
    if (!rec) return null;
    return {
      name: path.basename(rec.file), createdAt: rec.header.createdAt, seat: this.recordSeat,
      frames: rec.frames.length, duration: rec.duration, source: rec.header.source,
    };
  }

  open(record: MatchRecord): void {
    const seat = detectSeat(record.frames) ?? record.header.seat;
    const marks = computeRoundMarks(record.frames, this.chess, record.header.seat);
    this.stopTimer();
    this.playing = false;
    this.record = record;
    this.recordSeat = seat;
    this.marks = marks;
    this.t0 = record.frames[0]?.t ?? 0;
    this.reset(false);
    if (marks[0]?.kind === 'prematch') {
      this.baseRecord = marks[0].t;
      this.advanceTo(this.baseRecord, true);
    }
    this.updateSim(true);
  }

  clear(): void {
    this.stopTimer();
    this.playing = false;
    this.record = null;
    this.marks = [];
    this.t0 = 0;
    this.reset(false);
  }

  private reset(preserveView: boolean): void {
    const engine = this.record
      ? new LiveEngine(resolveChessData(this.chess, this.record), this.recordSeat, true)
      : new LiveEngine(this.chess, 4, false);
    this.stream = new FrameStream(engine, this.sim);
    this.cursor = 0;
    this.baseRecord = this.t0;
    this.baseWall = Date.now();
    this.lastTickAt = 0;
    this.skipping = false;
    this.sim.reset({ preserveView, preserveCache: preserveView });
  }

  private recordNow(): number {
    return this.baseRecord + (Date.now() - this.baseWall) * this.speed;
  }

  get progress() {
    const duration = this.record?.duration ?? 0;
    const now = this.playing ? this.recordNow() : this.baseRecord;
    return {
      t: Math.max(0, Math.min(duration, now - this.t0)), duration,
      cursor: this.cursor, total: this.record?.frames.length ?? 0, packets: this.cursor,
    };
  }

  get markTime() { return { t0: this.t0, at: this.t0 + this.progress.t }; }

  addMark(step: Step): void {
    this.stream.addStep(step);
    this.onUpdate(true, false);
  }

  takeFrame(force: boolean, full: boolean, preserveView: boolean) {
    const delta = this.stream.takeFrame(this.engine.snapshot(), force, full);
    if (!delta) return null;
    return {
      ...delta, preserveView, progress: this.progress, t0: this.t0, playing: this.playing,
      speed: this.speed, skipBattle: this.skipBattle, marks: this.marks, info: this.info,
    };
  }

  setDeferAuto(defer: boolean): void {
    if (this.deferAuto === defer) return;
    this.deferAuto = defer;
    if (this.record) this.updateSim(false);
  }

  private updateSim(immediate: boolean): void {
    this.sim.onEngineUpdate(this.engine, this.engine.current, {
      listening: false, playing: this.playing, immediate, deferAuto: this.deferAuto,
    });
  }

  private publish(force: boolean, seek = false): void {
    this.updateSim(seek);
    this.onUpdate(force, seek);
  }

  play(): void {
    if (!this.record || this.playing) return;
    if (this.cursor >= this.record.frames.length) this.restart();
    this.playing = true;
    this.lastTickAt = this.baseWall = Date.now();
    this.timer = setInterval(() => this.tick(), 60);
    this.publish(true);
  }

  pause(): void {
    if (!this.record || !this.playing) return;
    this.baseRecord = this.recordNow();
    this.playing = this.skipping = false;
    this.stopTimer();
    this.stream.flushHeld();
    this.publish(true);
  }

  setSpeed(value: number): void {
    if (!this.record || !Number.isFinite(value) || value <= 0) return;
    if (this.playing) {
      this.baseRecord = this.recordNow();
      this.lastTickAt = this.baseWall = Date.now();
    }
    this.speed = value;
    this.onUpdate(true, false);
  }

  setSkipBattle(on: boolean): void {
    if (!this.record) return;
    this.skipBattle = on;
    this.onUpdate(true, false);
  }

  step(): void {
    if (!this.record) return;
    this.playing = this.skipping = false;
    this.stopTimer();
    const frames = this.record.frames;
    while (this.cursor < frames.length) {
      const f = frames[this.cursor++];
      if (this.stream.pushFrame(f)) {
        // c2s:327 调整站位后紧跟的 s2c:328 携带盟约激活增量，单步停在 327 时顺带吸收回执避免盟约滞后一步
        if (f.dir === 'c2s' && f.msg === 327) {
          while (this.cursor < frames.length) {
            const next = frames[this.cursor];
            if (next.t - f.t > 500) break;
            if (next.dir === 's2c' && next.msg === 328) {
              this.stream.pushFrame(frames[this.cursor++]);
              break;
            }
            if (next.msg === 1 || next.msg === 2) {
              this.stream.pushFrame(frames[this.cursor++]);
              continue;
            }
            break;
          }
        }
        break;
      }
    }
    this.stream.flushHeld();
    this.baseRecord = frames[this.cursor - 1]?.t ?? this.t0;
    this.publish(true);
  }

  restart(): void {
    if (!this.record) return;
    this.playing = false;
    this.stopTimer();
    this.seek(0);
  }

  seek(ms: number): void {
    if (!this.record || !Number.isFinite(ms)) return;
    this.reset(true);
    this.baseRecord = this.t0 + Math.max(0, Math.min(ms, this.record.duration));
    this.advanceTo(this.baseRecord, true);
    this.baseWall = Date.now();
    this.publish(true, true);
  }

  seekAt(abs: number): void { this.seek(abs - this.t0); }

  private advanceTo(target: number, fromSeek = false): void {
    const frames = this.record?.frames;
    if (!frames) return;
    while (this.cursor < frames.length && frames[this.cursor].t <= target) {
      this.stream.pushFrame(frames[this.cursor++], fromSeek);
    }
  }

  stopTimer(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }

  private tick(): void {
    if (!this.record || !this.playing) return;
    const previousCursor = this.cursor;
    const now = Date.now();
    // 后台/卡顿时的长间隔不要一次性兑现，否则会「瞬间跳过一大段」
    const dt = this.lastTickAt ? Math.min(now - this.lastTickAt, 500) : 0;
    this.lastTickAt = now;

    const round = this.engine.current.round;
    const phase = this.engine.current.phase;
    // 跳过作战仅针对 R1–R13 常规战斗等待期，R14/R15 Boss 战保留正常播放流速
    const inBattle =
      round >= 1 &&
      round <= 13 &&
      (phase === 'battle' || phase === 'waiting' || phase === 'assist' || phase === 'result');
    let target = this.recordNow();

    if (this.skipBattle && inBattle) {
      // 快进而不是瞬移：按 25 倍速扫过作战与等待队友（60 秒的战斗约 2.5 秒放完），
      // 进度条能看见在走，结算/击杀这些步骤也是一条条出来的。
      const startAt = target; // 记录时间戳用「开战那一刻」，不要用加成后的位置
      target += dt * this.speed * TURBO;
      if (!this.skipping) {
        this.skipping = true;
        const step: Step = {
          at: startAt,
          kind: 'skip',
          label: '快进作战',
          detail: `作战与等待队友快进中（${TURBO + 1}×）`,
        } as Step;
        this.stream.addStep(step);
      }
      // 把「正常时钟」也推到这里，否则下一 tick 会从旧位置重新算
      this.baseRecord = target;
      this.baseWall = now;
    } else if (this.skipping) {
      this.skipping = false;
    }

    this.advanceTo(target);
    this.stream.settle();
    if (this.cursor >= this.record.frames.length) {
      this.playing = false;
      this.baseRecord = target;
      this.skipping = false;
      this.stopTimer();
      this.stream.flushHeld();   // 播完了，最后一步也要落下来
    }
    if (previousCursor !== this.cursor || !this.playing) this.updateSim(false);
    this.onUpdate(!this.playing, false);
  }
}
