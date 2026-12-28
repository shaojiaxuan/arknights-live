// Fixed-point Q32 PrecisePeriodicTimer matching the 1/30 s FIXED_STEP tick,
// EPSILON readiness tolerance (< 42950 / 2^32), validity threshold (> 42950 / 2^32),
// residual preservation on Next(), and progress-preserving period updates.
import { FIXED_STEP } from './constants.js';

export const Q32_ONE = 0x100000000;
export const Q32_EPSILON = Math.round(Q32_ONE / 100000); // 42950
export const Q32_STEP = FIXED_STEP * Q32_ONE;            // 143165440

const ONE_BI = BigInt(Q32_ONE);

/** Exact signed Q32 division matching FP.op_Division (33-bit quotient rounded half-away-from-zero). */
export function fpDiv(aRaw, bRaw) {
  if (!bRaw) return 0;
  const neg = (aRaw < 0) !== (bRaw < 0);
  const a = BigInt(Math.abs(aRaw));
  const b = BigInt(Math.abs(bRaw));
  const q = (((a * ONE_BI * 2n) / b) + 1n) >> 1n;
  const n = Number(q);
  return neg && n ? -n : n;
}

/** Exact signed Q32 multiplication matching FP.FastMul (arithmetic right-shift (a * b) >> 32). */
export function fpMul(aRaw, bRaw) {
  const prod = BigInt(aRaw) * BigInt(bRaw);
  return Number(prod >> 32n);
}

/** Convert a positive single-precision seconds value to Q32 raw integer (FP.op_Implicit(float)). */
export function fpFromFloat(sec) {
  if (!(sec > 0) || !Number.isFinite(sec)) return 0;
  return Math.trunc(Math.fround(sec) * Q32_ONE);
}

/** Convert a per-second rate to Q32 period via FP(1) / FP(rate); returns 0 when rate <= EPSILON. */
export function fpPeriodFromRate(rate) {
  if (!(rate > 0) || !Number.isFinite(rate)) return 0;
  const raw = Math.round(rate * Q32_ONE);
  if (!Number.isFinite(raw) || raw <= Q32_EPSILON) return 0;
  const period = fpDiv(Q32_ONE, raw);
  return period > Q32_EPSILON ? period : 0;
}

export class PrecisePeriodicTimer {
  constructor(period = 0) {
    this.period = 0;
    this.remaining = 0;
    this.reset(period, true);
  }

  // PeriodicTimer.get_isValid checks MathUtil.GT(period, 0), i.e., strictly > EPSILON (42950).
  get valid() {
    return Number.isFinite(this.period) && this.period > Q32_EPSILON;
  }

  /** Load a full period (or invalidate when period <= EPSILON). */
  reset(period, full = true) {
    if (Number.isFinite(period) && period > Q32_EPSILON) {
      this.period = period;
      this.remaining = full ? period : 0;
    } else {
      this.period = 0;
      this.remaining = 0;
    }
  }

  /** Clear period and elapsed time so the next valid period starts fresh. */
  invalidate() {
    this.period = 0;
    this.remaining = 0;
  }

  /** PeriodicTimer.ResetButKeepPastTime: preserve elapsed Q32 time across period changes. */
  setPeriodKeepPast(newPeriod) {
    if (!Number.isFinite(newPeriod) || newPeriod <= Q32_EPSILON) {
      this.invalidate();
      return;
    }
    if (!this.valid) {
      this.reset(newPeriod, true);
      return;
    }
    if (newPeriod === this.period) return;
    const elapsed = this.period - this.remaining;
    this.period = newPeriod;
    this.remaining = Math.max(0, newPeriod - elapsed);
  }

  /** PeriodicTimer.ResetButKeepProgress: preserve fractional completion across period changes. */
  setPeriodKeepProgress(newPeriod) {
    if (!Number.isFinite(newPeriod) || newPeriod <= Q32_EPSILON) {
      this.invalidate();
      return;
    }
    if (!this.valid) {
      this.reset(newPeriod, true);
      return;
    }
    if (newPeriod === this.period) return;
    const rawProgress = Q32_ONE - fpDiv(this.remaining, this.period);
    const progress = rawProgress < 0 ? 0 : rawProgress > Q32_ONE ? Q32_ONE : rawProgress;
    this.period = newPeriod;
    this.remaining = newPeriod - fpMul(progress, newPeriod);
  }

  /** Collect every ready payout (remaining < EPSILON), adding period each time to preserve residual. */
  settle() {
    if (!this.valid || this.remaining >= Q32_EPSILON) return 0;
    const count = Math.floor((Q32_EPSILON - 1 - this.remaining) / this.period) + 1;
    this.remaining += count * this.period;
    return count;
  }

  /** Advance by one FIXED_STEP and return the integer number of ready payouts. */
  advance() {
    if (!this.valid) return 0;
    this.remaining -= Q32_STEP;
    return this.settle();
  }
}
