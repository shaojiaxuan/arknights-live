import type { BossLimitRow, BossPrediction, SimJob, SimResult } from '../sim-service';
import type { Capabilities } from './sim-backend';

type Check = (value: unknown) => boolean;
const text = (v: unknown) => typeof v === 'string';
const bool = (v: unknown) => typeof v === 'boolean';
const num = (v: unknown) => typeof v === 'number' && Number.isFinite(v) && v >= 0;
const prob = (v: unknown) => num(v) && Number(v) <= 1;
const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
const list = (check: Check): Check => v => Array.isArray(v) && v.length <= 2048 && v.every(check);
const optional = (check: Check): Check => v => v == null || check(v);
const fields = (shape: Record<string, Check>): Check => v =>
  record(v) && Object.entries(shape).every(([key, check]) => check(v[key]));
const named = { id: text, name: text };
const unit = { uid: Number.isSafeInteger, name: text };
const gain = fields({ ...named, avgLayers: num });
const sourceDetail = fields({ label: text, mul: num, without: num });
const skillWindow: Check = v => Array.isArray(v) && v.length === 2 && num(v[0]) && num(v[1]);
const timelinePoint: Check = v =>
  Array.isArray(v) && v.length === 5 && num(v[0]) && num(v[1]) && optional(num)(v[2]) && text(v[3]) && (v[4] === 0 || v[4] === 1);
const timeline = fields({
  duration: num,
  skillTag: text,
  skillWindows: list(skillWindow),
  points: list(timelinePoint),
});
const limits = list(fields({
  ...unit, cause: v => ['self','assisted','unknown','near'].includes(String(v)) && text(v),
  skill: text, peak: num, count: num, loss: num, base: optional(num),
  sources: list(text), sourceDetails: optional(list(sourceDetail)),
  timeline: optional(timeline), approximate: bool, snapshot: record,
}));
const boss = fields({
  poolHp: num, meanDamage: num, minDamage: num, maxDamage: num, killSec: v => v === null || num(v),
  durationSec: optional(num),
  kills: num, seeds: num, elapsedMs: num, errors: num, participants: num, expected: num,
  units: list(fields({ ...unit, damage: num, deaths: num, avgDeaths: optional(num), deathRate: optional(num) })),
  limits, probeErrors: optional(num),
});
const regular = fields({
  scheduledCount: num, meanLeaks: num, medianLeaks: num, minLeaks: num, maxLeaks: num,
  clearProb: prob, leakProb: prob, meanLpr: num, meanKills: num, meanTime: num,
  errors: num, elapsedMs: num, assumptions: list(text),
  topLeaked: list(fields({ ...named, avgCount: num, leakRate: prob })),
  layerGains: list(gain),
  unitStats: list(fields({ ...unit, elite: bool, chessId: text, charId: text, avgDmg: num,
    dmgShare: num, avgKills: num, avgHeal: num, avgTaken: num, endDeadRate: prob })),
  unitLayerStats: optional(list(fields({ ...unit, elite: bool, avgLayers: num, cap: optional(num),
    baseCap: optional(num), trigger: text, warnText: optional(text), capDetail: optional(text), bonds: list(gain),
    capBonds: optional(list(fields({ ...named, cap: (v: unknown) => num(v) && Number.isInteger(v) && (v as number) > 0 }))),
    capBoosts: optional(list(fields({ kind: text, name: text, charId: text, elite: bool, delta: Number.isFinite, detail: text }))),
  }))),
  diagnosis: optional(fields({ summary: text, details: list(text), kind: text, lane: optional(text) })),
  bountySummary: optional(fields({ mode: text, allCollectProb: prob, items: list(fields({
    ...named, kind: text, enemyId: text, count: num, coin: num, collectProb: prob,
  })) })),
});

export function decodeHello(value: unknown, kind: string): Capabilities {
  if (!record(value) || value.protocol !== 1 || value.kind !== kind || !fields({
    gameVersions: list(text), modes: list(text), regular: bool, boss: bool, probe: bool,
  })(value.capabilities)) throw new Error('握手能力声明无效');
  return value.capabilities as Capabilities;
}

function checkBoss(value: unknown, seeds: number): asserts value is BossPrediction {
  if (!record(value) || !boss(value) || value.seeds !== seeds || value.probeUnavailable ||
      value.errors !== 0 || value.probeErrors) throw new Error('Boss 结果或探针数据无效');
}

export function progress(job: SimJob, value: unknown) {
  if (!record(value) || job.snapshot.round < 14) throw new Error('非预期推演进度');
  if (value.type === 'limits' && limits(value.limits)) return job.limits?.(value.limits as BossLimitRow[]);
  if (value.type === 'boss') {
    checkBoss(value.boss, 1);
    return job.boss?.(value.boss, true);
  }
  if (value.type === 'bossProgress' && fields({ seconds: num, damage: num, remaining: num })(value.progress))
    return job.progress?.(value.progress as Parameters<NonNullable<SimJob['progress']>>[0]);
  throw new Error('推演进度格式无效');
}

/** 只接收预测，不接受插件的实绩、内部累加器或校准元数据。 */
export function decodeResult(job: SimJob, value: unknown, providerId: string): SimResult | BossPrediction {
  const snap = job.snapshot;
  if (snap.round >= 14) {
    checkBoss(value, job.seeds);
    return value;
  }
  if (!record(value) || !regular(value) || value.round !== snap.round || value.seat !== snap.seat ||
      value.seeds !== job.seeds || value.errors !== 0) throw new Error('推演结果与请求不匹配');
  return {
    ...(value as unknown as SimResult), providerId, actualBattle: null, currentRound: snap.currentRound,
    isSelf: snap.isSelf, isFutureWave: snap.isFutureWave,
  };
}
