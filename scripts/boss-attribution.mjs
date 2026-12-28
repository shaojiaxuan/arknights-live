/**
 * 同一击的去拐估算。只重算属性和伤害公式，不再执行 hit、技能、随机数和护盾。
 * 保留干员自身技能/天赋、练度、敌人形态。可移除的装备、盟约、阵容增益与挂在
 * 敌人身上的外部减防/增伤按来源合并。攻速、治疗、持续时间均不改变这次单击。
 */
const SOURCE = [
  'atkFlat', 'atkPct', 'atkFinal', 'atkMul', 'atkScaleMul',
  'defIgnoreFlat', 'defIgnorePct', 'resIgnoreFlat', 'resIgnorePct',
  'dmgDealtMul', 'physDealtMul', 'artsDealtMul',
];
const TARGET = [
  'defFlat', 'defPct', 'defMul', 'resFlat', 'resMul', 'artsAttackAddition',
  'dmgTakenMul', 'physTakenMul', 'artsTakenMul', 'trueTakenMul', 'elementalTakenMul',
];
const PENETRATION = ['defIgnoreFlat', 'defIgnorePct', 'resIgnoreFlat', 'resIgnorePct'];
const STATUS = {
  fragile: '脆弱', artsFragile: '法术脆弱', physFragile: '物理脆弱', elemFragile: '元素脆弱',
  burnBurst: '灼燃爆发减抗', erosionBurst: '侵蚀爆发减防', defDown: '减防', resDown: '减抗', freeze: '冻结减抗', inspire: '鼓舞',
};
// 以下光环的 buff 省略 source，只能按实现中的专属 key 识别。
const AURAS = {
  'saria:calcify': '塞雷娅 S3 法伤',
  'talent:pallas:peak': '帕拉斯', 'talent:closur:rhodes': '可露希尔',
  'pepe:lotus': '佩佩', 'angel2:covenant': '新约能天使', 'horn:fortress': '号角',
};
const pick = (obj, keys) => Object.fromEntries(keys.filter(k => Number.isFinite(obj?.[k])).map(k => [k, obj[k]]));
const identity = u => u ? {
  id: u.id, uid: u.uid, ownerId: u.ownerId, name: u.name, defId: u.defId,
  skill: u.skill?.id, active: !!u.skill?.active,
} : null;
const close = (a, b) => Math.abs(a - b) <= 1e-10 * Math.max(1, Math.abs(a), Math.abs(b));

function describe(key, src, raw) {
  const [kind, token = '', part] = key.split(':');
  const id = token.split(/[#@]/)[0];
  if (kind === 'bond') {
    if (id === 'kjerag' && part) return part === 'giant' ? '谢拉格碎冰' : '谢拉格挂冰';
    return raw.bonds?.[id]?.name ?? raw.bonds?.[id + 'Ship']?.name ?? id;
  }
  if (kind === 'item') {
    if (id === 'hammer') return '维式重锤';
    const item = raw.items?.[id];
    return (item?.name ?? id) + (item?.isGolden ? '★' : '') + (token.includes('@lend') ? '（借用）' : '');
  }
  if (kind === 'choice') return raw.effects?.[id]?.name ?? id;
  if (kind === 'band') return raw.bands?.[id]?.effectName ?? raw.bands?.[id]?.name ?? id;
  if (kind === 'gar' || kind === 'garrison') return '特质 ' + id;
  if (AURAS[key]) return AURAS[key];
  const name = src?.name;
  if (key === 'inspire' && name === '魔王') return '魔王 S2 鼓舞';
  if (key === 'fragile' && name === '铃兰' && src.skill?.active &&
      (src.skill.id === 'skchr_lisa_3' || src.skill.def?.index === 2)) return '铃兰 S3 脆弱';
  if (name && name === STATUS[key]) return name;
  return [name, STATUS[key]].filter(Boolean).join(' ') || key;
}

// Unit.s 是有副作用的惰性 getter（可能按最大 HP 的变化改写 hp）。只让原公式
// 在新建的影子对象上运算，不复制整张战场图，不调用原实例上的任何方法。
function recalc(Unit, unit, buffs) {
  const shadow = { base: unit.base, cultMul: unit.cultMul, mem: {}, buffs, alive: false };
  Unit.prototype._recalc.call(shadow);
  return shadow._s;
}

function candidate(buff, attacker, receiving, keys) {
  const { key, source, mods } = buff;
  if (!mods || key.startsWith('boss:') || source?.side === 'enemy') return false;
  const universal = /^(item|bond|band|choice|gar|garrison):/.test(key);
  if (!universal) {
    if (source === attacker && source) return false;
    if (!receiving && !source && key !== 'inspire' && !AURAS[key]) return false;
    if (!source && AURAS[key] === attacker?.name) return false;
  }
  return keys.some(k => {
    const v = mods[k];
    if (!Number.isFinite(v)) return false;
    const neutral = k.endsWith('Mul') ? 1 : 0;
    return receiving && /^(def|res)/.test(k) ? v < neutral : v > neutral;
  });
}

// dealDamage 的 amount 已在调用处计算。按 ai.resolveHit 和各自 kit 的实际公式
// 区分 ATK × atkScaleMul、仅 ATK 及非 ATK，不能仅凭 isSkill / dot / elemental 推断。
const SCALED_ATK = new Set([
  'funnel', 'droneAttack', 'wisdel:bomb', 'wisdel:shock', 'wisdel:shadow',
  'judge:thorns', 'judge:gavel', 'judge:atonement',
  'leizi2:thunder', 'leizi2:accuse', 'leizi2:s1', 'leizi2:current',
]);
const RAW_ATK = new Set([
  'logosLexicon', 'ifrit:meltdown', 'ifrit:burn', 'mantraHush', 'nymphLash',
  'morphs:crash', 'poca:extra', 'frostl:module', 'snow', 'embrace', 'blazeRally', 'titiStill',
  'item:bone', 'item:kine', 'item:pegasus', 'item:gunknight', 'item:trench', 'item:tears', 'item:crest',
]);
// 龙剑气先按当前生命与面板下限取大，再由形意洞照择优。攻击力降低并不会
// 等比缩小生命比例项。固定该帧 HP；对重定型前后的额外 hit 回调保守标估算。
function swordWave(source, target, ss, dmg, ts, effects) {
  const bb = source?.skill?.bb ?? source?.skill?.def?.bb;
  const floor = bb?.projectile_min_atk_scale;
  const hpPart = bb?.hp_ratio * target.hp;
  if (!ss || !(floor >= 0 && hpPart >= 0)) return null;
  const input = Math.max(hpPart, floor * ss.atk);
  const observed = dmg.amount - (dmg.type === 'arts' ? ts.artsAttackAddition : 0);
  const factor = effects.reduce((n, d) => n * d.amount, 1);
  if (!close(observed, input * factor)) return null;
  return { hpPart, floor, input };
}

function swordWaveDamage(mods, wave, hit, attack, defense, target, outputMul) {
  hit.amount *= Math.max(wave.hpPart, wave.floor * attack.atk) / wave.input;
  // 同 op-chen3.js 的 weaknessRetype，魔法附加在选型后结算。
  const ignore = Object.fromEntries(PENETRATION.map(k => [k, hit[k] + attack[k]]));
  const ph = mods.mitigate(hit.amount, 'phys', defense, ignore);
  const ar = mods.mitigate(hit.amount, 'arts', defense, ignore);
  const kind = ph > ar + 1e-9 ? 'phys' : 'arts';
  if (kind === 'arts') hit.amount += defense.artsAttackAddition;
  const base = mods.calculateBaseDamage(hit, kind, defense, attack, target);
  return mods.estimateTargetDamage(base * outputMul, kind, defense);
}

function attackBasis(dmg, source) {
  const tags = dmg.tags ?? [];
  // 锏的终结斩在技能结束时触发，保留本次天赋暴击与模组技能倍率。
  if (tags.includes('slash') && /^skchr_blkkgt_[23]$/.test(source.skill?.id)) return 'atk';
  if (tags.includes('chen3:wave')) return 'wave';
  if (tags.includes('periodic') || tags.includes('logosPerish')) return 'fixed';
  if (tags.some(t => SCALED_ATK.has(t))) return 'scaled';
  if (tags.some(t => RAW_ATK.has(t))) return 'atk';
  if (dmg.isAttack && dmg.calculation !== 'precomputed' && dmg.type !== 'elemental' &&
      !tags.includes('dot') && !tags.includes('reflect')) return 'scaled';
  return 'unknown';
}

export function explainBossHit({ battle, ctx, estimate, ss, ts, final, lossInput, dynamic = [], mods, raw = {} }) {
  const { source, target, credit, dmg } = ctx;
  const type = dmg.type;
  const loss = lossInput != null;
  const resolved = dmg.calculation === 'resolved';
  const regular = !loss && !resolved;
  const phys = type === 'phys', arts = type === 'arts';
  const basis = regular && source && ss ? attackBasis(dmg, source) : 'fixed';
  const waveHit = basis === 'wave';
  const scaled = basis === 'scaled';
  const atkBased = waveHit || scaled || basis === 'atk';
  const sourceKeys = !regular ? [] : [
    ...(atkBased ? SOURCE.slice(0, scaled ? 5 : 4) : []), 'dmgDealtMul',
    ...(phys || waveHit ? ['physDealtMul', 'defIgnoreFlat', 'defIgnorePct'] : []),
    ...(arts || waveHit ? ['artsDealtMul', 'resIgnoreFlat', 'resIgnorePct'] : []),
  ];
  const targetKeys = [
    ...(!resolved && (phys || waveHit) ? ['defFlat', 'defPct', 'defMul'] : []),
    ...(!resolved && (arts || waveHit) ? ['resFlat', 'resMul'] : []),
    ...(regular && (arts || waveHit) ? ['artsAttackAddition'] : []),
    ...(!loss && type !== 'elemental' ? ['dmgTakenMul'] : []),
    ...(waveHit ? ['physTakenMul', 'artsTakenMul'] : !loss ? [type + 'TakenMul'] : []),
  ];
  const removable = new Map();
  const collect = (unit, receiving, keys) => {
    const rows = [];
    for (const b of unit?.buffs ?? []) {
      const fields = pick(b.mods, receiving ? TARGET : SOURCE);
      if (!Object.keys(fields).length && b.key !== 'cold') continue;
      const label = describe(b.key, b.source, raw);
      if (candidate(b, source, receiving, keys)) removable.set(b, label);
      rows.push({ key: b.key, label, source: identity(b.source), stacks: b.stacks, mods: fields });
    }
    return rows;
  };
  const effects = dynamic.map(d => ({
    key: d.key, label: describe(d.key, null, raw), amount: d.amount ?? 1, mul: d.mul ?? 1,
    ...pick(d, PENETRATION),
  }));
  for (const d of effects) {
    if (d.key === 'bond:kjerag:cold') {
      const ice = target.buffs?.find(b => (b.key === 'cold' || b.key === 'freeze') && b.source?.name);
      if (ice) d.label += `（${ice.source.name}）`;
    }
    if (!loss && (d.mul > 1 || d.amount > 1 || PENETRATION.some(k => d[k] > 0))) removable.set(d, d.label);
  }
  const snapshot = {
    tick: battle.tickCount, time: battle.time, estimate, final, lossInput, type,
    source: identity(source), credit: identity(credit), target: identity(target),
    attack: pick(ss, ['atk', ...SOURCE]), defense: pick(ts, ['def', 'res', ...TARGET]),
    baseAtk: source?.base?.atk, cultivate: source?.cultMul?.atk,
    baseDef: target.base?.def, baseRes: target.base?.res, elementalRes: target.def?.epDamageResistance,
    damage: { basis, ...pick(dmg, ['amount', 'mul', 'atkScale', ...PENETRATION]),
      calculation: dmg.calculation, isSkill: dmg.isSkill, isAttack: dmg.isAttack, tags: [...(dmg.tags ?? [])] },
    buffs: collect(source, false, sourceKeys), debuffs: collect(target, true, targetKeys),
    dynamic: effects,
  };
  const unknown = () => ({ base: null, sources: [], sourceDetails: [], approximate: true, snapshot });
  if (!ts && (!loss || phys || arts)) return unknown();
  // 未核实的伤害可能含缓存面板、生命比例或固定值；有外部攻拐时不冒充本体伤害。
  if (basis === 'unknown' && source.buffs?.some(b => candidate(b, source, false, SOURCE.slice(0, 5)))) return unknown();
  if (regular && !source && dmg.origin) return unknown();
  // 上游有额外输出钩子时保留本次观测到的倍率。不得重放可能消耗资源的回调。
  const calculated = loss ? estimate : mods.calculateBaseDamage(dmg, type, ts, ss, target);
  if (!(calculated > 0)) return unknown();
  const outputMul = loss ? 1 : final / calculated;
  snapshot.outputMul = outputMul;
  const wave = waveHit ? swordWave(source, target, ss, dmg, ts, effects) : null;
  if (waveHit && !wave) return unknown();
  if (wave) snapshot.wave = wave;
  const approximate = waveHit || !close(outputMul, 1);
  if (!removable.size) return { base: estimate, sources: [], sourceDetails: [], approximate, snapshot };

  function replay(keep) {
    const remove = b => removable.has(b) && !keep.has(removable.get(b));
    const stats = (u, s) => u?.buffs.some(remove)
      ? recalc(mods.Unit, u, u.buffs.filter(b => !remove(b))) : s;
    const defense = stats(target, ts);
    if (loss) return mods.mitigate(lossInput, type, defense, dmg);
    const attack = stats(source, ss);
    const hit = { ...dmg };
    if (regular && arts) hit.amount -= ts.artsAttackAddition;
    for (const d of effects) {
      if (!remove(d)) continue;
      hit.mul /= d.mul;
      hit.amount /= d.amount;
      for (const k of PENETRATION) if (d[k]) hit[k] -= d[k];
    }
    if (wave) {
      if (keep.size === labels.size) return estimate;
      return swordWaveDamage(mods, wave, hit, attack, defense, target, outputMul);
    }
    if (atkBased && (attack.atk !== ss.atk || scaled && attack.atkScaleMul !== ss.atkScaleMul)) {
      if (!(ss.atk > 0) || scaled && !(ss.atkScaleMul > 0)) return NaN;
      hit.amount *= (attack.atk / ss.atk) * (scaled ? attack.atkScaleMul / ss.atkScaleMul : 1);
    }
    if (regular && arts) hit.amount += defense.artsAttackAddition;
    const base = mods.calculateBaseDamage(hit, type, defense, attack, target);
    return mods.estimateTargetDamage(base * outputMul, type, defense);
  }

  // 削防低于保底、穿透已经饱和时，不能把未改变伤害的面板效果也展示为拐。
  // 从无拐逐组加回；重复装备同名合并，同源的减抗与法术易伤一起恢复。
  const labels = new Set(removable.values());
  const active = new Set();
  const base = replay(active);
  if (!Number.isFinite(base) || base < 0 || base > estimate && !close(base, estimate)) return unknown();
  const sources = [];
  let previous = base;
  for (const label of labels) {
    active.add(label);
    const next = replay(active);
    if (next > previous && !close(next, previous)) sources.push(label);
    previous = next;
  }
  if (!close(previous, estimate)) return unknown();
  // 按「单独撤去该来源」计算边际倍率与撤拐后伤害，便于直观判断拆哪个拐可压回 30 万内。
  const sourceDetails = [];
  for (const label of sources) {
    const withoutSet = new Set(labels);
    withoutSet.delete(label);
    const without = replay(withoutSet);
    if (Number.isFinite(without) && without === 0 && estimate > 0) {
      sourceDetails.push({ label, mul: 99, without: 0 });
    } else if (Number.isFinite(without) && without > 0 && estimate > without && !close(without, estimate)) {
      sourceDetails.push({
        label,
        mul: Number((estimate / without).toFixed(3)),
        without: Math.round(without),
      });
    } else {
      sourceDetails.push({ label, mul: 1, without: Math.round(estimate) });
    }
  }
  sourceDetails.sort((a, b) => b.mul - a.mul);
  return { base, sources, sourceDetails, approximate, snapshot };
}
