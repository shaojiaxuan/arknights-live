import { explainBossHit } from './boss-attribution.mjs';
import { GAME_SPEED } from './sim-boss.mjs';

const MAX_TIMELINE_BUCKETS = 48;

function skillTagOf(op) {
  const i = op?.skill?.def?.index;
  return Number.isInteger(i) ? `S${i + 1}` : (op?.skill?.name || '技能');
}

function tagDamageLabel(tags, raw) {
  if (!Array.isArray(tags) || !tags.length) return null;
  if (tags.includes('blazeMelt')) return '熔点引爆';
  if (tags.includes('blazeBurn')) return 'S3灼燃';
  if (tags.includes('blazeRally')) return '绝处重燃';
  if (tags.includes('bond:arcane')) return '奥术附伤';
  for (const t of tags) {
    if (t.startsWith('bond:')) {
      const id = t.slice(5).split(':')[0];
      const name = raw?.bonds?.[id]?.name ?? raw?.bonds?.[id + 'Ship']?.name;
      if (name) return `${name}附伤`;
    }
    if (t.startsWith('item:')) {
      const id = t.slice(5).split(/[#@:]/)[0];
      const name = raw?.items?.[id]?.name;
      if (name) return name;
    }
  }
  return null;
}

function isActiveSkill(sk) {
  return Boolean(sk?.active && sk.kind !== 'passive' && !sk.pending);
}

function skillLabel(op, ctx, lossInput, raw) {
  if (lossInput != null) return '流失';
  const dmg = ctx.dmg;
  const special = tagDamageLabel(dmg?.tags, raw);
  if (special) return special;
  if (ctx.credit?.kind === 'token' || ctx.source?.kind === 'token') return '召唤物';
  if (dmg?.isSkill || (dmg?.isAttack && isActiveSkill(op.skill))) {
    const name = skillTagOf(op);
    return dmg?.isSkill ? name : `${name}期间普攻`;
  }
  if (dmg?.isAttack) return '普攻';
  if (dmg?.tags?.includes('talent')) return '天赋';
  return dmg?.type === 'elemental' ? '元素伤害' : '其他伤害';
}

function resolveOwnerOp(ctx, pid) {
  let op = ctx.credit ?? ctx.source;
  for (let depth = 0; depth < 4 && op?.kind === 'token'; depth++) op = op.ownerUnit;
  return op?.kind === 'op' && op.ownerId === pid && Number.isSafeInteger(op.uid) ? op : null;
}

/**
 * 每次请求独立统计。
 * - 豁免赤刃明宵陈炎龙剑气（chen3:wave，按 Boss 血池比例伤害几乎必过 30 万且玩家不可调）。
 * - 仅在第 1 枚种子做 O(1) 轻量分桶采集 DPH 时间轴与技能持续窗口，不对低伤命中执行去拐计算，零显著性能开销。
 */
export function createBossProbe(mods, raw, pid, onChange) {
  const limit = mods.BOSS_HIT_LIMIT;
  const stats = new Map();
  const cappedSkills = new Set();
  const dynamic = new WeakMap();
  // seed 1 轻量时间轴缓存：uid -> { skillTag, windows, hits: Array<{t, dph, base, label, inSkill}> }
  const traces = new Map();
  const activeSkills = new Map();
  let traceDuration = 0;
  let lastUpdate = -Infinity;
  let severity = 0;
  let failures = 0;

  function ensureTrace(op) {
    let tr = traces.get(op.uid);
    if (!tr) {
      tr = { skillTag: skillTagOf(op), windows: [], slots: new Map() };
      traces.set(op.uid, tr);
    }
    return tr;
  }

  function recordTraceHit(op, tReal, dph, label, inSkill, base = null) {
    if (tReal > traceDuration) traceDuration = tReal;
    const tr = ensureTrace(op);
    const bi = tReal > 0 ? Math.floor(tReal * 2) : 0;
    const prev = tr.slots.get(bi);
    if (!prev || dph > prev.dph) {
      tr.slots.set(bi, { t: tReal, dph, base, label, inSkill });
    } else if (base != null && dph === prev.dph && prev.base == null) {
      prev.base = base;
    }
  }

  function buildTimeline(row, durationHint) {
    const tr = traces.get(row.uid);
    if (!tr || !tr.slots.size) return undefined;
    let lastT = 0;
    for (const h of tr.slots.values()) if (h.t > lastT) lastT = h.t;
    const rawDur = Math.max(durationHint || 0, traceDuration || 0, lastT, 1);
    const duration = Number(rawDur.toFixed(1));
    const windows = tr.windows.map(([a, b]) => [a, b]);
    const openStart = activeSkills.get(row.uid);
    if (openStart != null && duration - openStart >= 0.35) {
      windows.push([Number(openStart.toFixed(1)), duration]);
    }
    const ratio = row.base != null && row.peak > 0 ? Math.min(1, row.base / row.peak) : null;
    const bucketSec = duration / MAX_TIMELINE_BUCKETS;
    const buckets = new Map();
    for (const h of tr.slots.values()) {
      const bi = Math.min(MAX_TIMELINE_BUCKETS - 1, Math.max(0, Math.floor(h.t / bucketSec)));
      const prev = buckets.get(bi);
      if (!prev || h.dph > prev.dph || (h.dph === prev.dph && h.base != null && prev.base == null)) {
        const baseEst = h.base != null ? h.base : (ratio != null ? Math.min(h.dph, Math.round(h.dph * ratio)) : null);
        buckets.set(bi, { t: Number(h.t.toFixed(1)), dph: h.dph, base: baseEst, label: h.label, inSkill: h.inSkill });
      }
    }
    const points = [...buckets.entries()]
      .sort((a, b) => a[0] - b[0])
      .map(([, v]) => [v.t, v.dph, v.base, v.label, v.inSkill ? 1 : 0]);
    if (points.length && points[0][0] > Math.max(1, bucketSec)) {
      points.unshift([0, 0, ratio != null ? 0 : null, '', 0]);
    }
    return {
      duration,
      skillTag: tr.skillTag,
      skillWindows: windows,
      points,
    };
  }

  function rows(durationHint) {
    return [...stats.values()]
      .sort((a, b) => (b.count > 0 ? 1 : 0) - (a.count > 0 ? 1 : 0) || b.peak - a.peak || a.uid - b.uid)
      .map(row => {
        const timeline = buildTimeline(row, durationHint);
        return timeline ? { ...row, timeline } : { ...row };
      });
  }

  function attach(battle, player, seed) {
    if (pid !== player || !(limit > 0)) return;
    if (seed === 1 && typeof battle?.on === 'function') {
      // 每 6 tick (~0.2s) 采样己方干员持续/弹药型技能开关（被动与待触发强力击不拼假区间）
      battle.on('tick', () => {
        try {
          if (battle.tickCount % 6 !== 0) return;
          const tReal = battle.time / GAME_SPEED;
          if (tReal > traceDuration) traceDuration = tReal;
          for (const op of battle.allyUnits || []) {
            if (op.kind !== 'op' || op.ownerId !== pid || !Number.isSafeInteger(op.uid)) continue;
            const on = Boolean(op.alive && isActiveSkill(op.skill));
            const prev = activeSkills.get(op.uid);
            if (on && prev == null) {
              ensureTrace(op);
              activeSkills.set(op.uid, tReal);
            } else if (!on && prev != null) {
              if (tReal - prev >= 0.35) {
                ensureTrace(op).windows.push([Number(prev.toFixed(1)), Number(tReal.toFixed(1))]);
              }
              activeSkills.delete(op.uid);
            }
          }
        } catch {
          failures++;
        }
      }, { owner: 'boss-probe' });

      // 在线 0.5s 峰值分桶记录常规命中（仅 seed 1；非桶峰值直接跳过标签解析与对象分配）
      battle.on('damageApplied', (ev) => {
        try {
          if (!ev?.target?.isBoss || !(ev.amount > 0)) return;
          if (ev.dmg?.tags?.includes('chen3:wave')) return;
          const op = resolveOwnerOp(ev, pid);
          if (!op) return;
          const tReal = battle.time / GAME_SPEED;
          const dph = Math.ceil(ev.amount);
          const tr = ensureTrace(op);
          const bi = tReal > 0 ? Math.floor(tReal * 2) : 0;
          const prev = tr.slots.get(bi);
          if (!prev || dph > prev.dph) {
            if (tReal > traceDuration) traceDuration = tReal;
            tr.slots.set(bi, {
              t: tReal,
              dph,
              base: null,
              label: skillLabel(op, ev, null, raw),
              inSkill: Boolean(ev.dmg?.isSkill || isActiveSkill(op.skill)),
            });
          }
        } catch {
          failures++;
        }
      }, { owner: 'boss-probe' });
    }

    battle.bossHitProbe = {
      factor(dmg, key, mul, amount, penetration) {
        if (!dynamic.has(dmg)) dynamic.set(dmg, []);
        dynamic.get(dmg).push({ key, mul, amount, ...penetration });
      },
      hit(ctx, estimate, ss, ts, final, lossInput) {
        if (ctx.dmg?.tags?.includes('chen3:wave')) return;
        const value = Math.ceil(estimate);
        if (!(value >= limit * 0.9)) return;
        const op = resolveOwnerOp(ctx, pid);
        if (!op) return;
        const skill = skillLabel(op, ctx, lossInput, raw);
        const key = `${op.uid}:${skill}`;
        const capped = value >= limit;
        const tReal = seed === 1 ? battle.time / GAME_SPEED : 0;
        const inSkillHit = Boolean(ctx.dmg?.isSkill || isActiveSkill(op.skill));
        if (seed === 1) {
          recordTraceHit(op, tReal, value, skill, inSkillHit);
        }
        // 同一技能随血量或拐的覆盖变化可同时存在两种触限原因。逐击归因，分组计损。
        if (!capped && (stats.get(key)?.peak >= value || cappedSkills.has(key))) return;
        // 重锤的条件穿透挂在共用 scope 上。与持有的电流维式重锤属性合并为同一拐。
        const factors = (dynamic.get(ctx.dmg) ?? []).map(effect => {
          if (!effect.key?.startsWith('item:hammer#')) return effect;
          for (const buff of ctx.source?.buffs ?? []) {
            const [, id] = /^item:([^:@#]+)/.exec(buff.key) ?? [];
            if (id && raw?.items?.[id]?.name === '电流维式重锤') return { ...effect, key: 'item:' + id };
          }
          return effect;
        });
        let explanation;
        try {
          explanation = explainBossHit({
            battle, ctx, estimate, ss, ts, final, lossInput,
            dynamic: factors, mods, raw,
          });
        } catch {
          failures++;
          explanation = { base: null, sources: [], sourceDetails: [], approximate: true, snapshot: { estimate } };
        }
        if (seed === 1 && explanation.base != null) {
          recordTraceHit(op, tReal, value, skill, inSkillHit, Math.ceil(explanation.base));
        }
        const cause = !capped ? 'near' : explanation.base == null ? 'unknown'
          : Math.ceil(explanation.base) >= limit ? 'self' : explanation.sources.length ? 'assisted' : 'unknown';
        const group = capped ? key + ':' + cause : key;
        const row = stats.get(group) ?? { uid: op.uid, name: op.name, skill, cause, peak: 0, count: 0, loss: 0 };
        if (capped) {
          stats.delete(key);
          cappedSkills.add(key);
          row.count++;
          // 官方规则撤销整击，累计的是被撤销的理论伤害，不是超出上限的差额。
          row.loss += value;
        }
        if (value > row.peak) {
          Object.assign(row, explanation, {
            peak: value,
            snapshot: { ...explanation.snapshot, seed, time: battle.time, skillId: op.skill?.id },
          });
          stats.set(group, row);
        }
        if (!onChange) return;
        const level = row.count ? 2 : 1;
        const now = performance.now();
        if (level > severity || now - lastUpdate >= 150) {
          severity = Math.max(severity, level);
          lastUpdate = now;
          onChange(rows());
        }
      },
    };
  }
  return { attach, rows, get failures() { return failures; } };
}
