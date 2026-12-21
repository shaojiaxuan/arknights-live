//! server/sim/content/generic.js — the generic kit derived from a skill's blackboard + metadata (every operator without
//! a hand-authored kit, a hand-written kit's non-default skill it has no spec for, tokens with a skill but no token kit):
//! genericKind, genericSkillSpec (stat mods / target debuffs, targeting + attack override, statuses, element damage,
//! displacement, ally heals, start / end effects, counter damage), installGeneric (the counter), statTalentMods /
//! genericTalents (the exact stat talents of a 补位 stand-in / 自选 piece without a kit) and genericKit.
//! The JS regular expressions are matched by hand below (each helper names the pattern it implements).
use super::{InstallFn, Kit, ProfileOv};
use crate::sim::attack::{DmgOpts, HealOpts};
use crate::sim::defs::{Bb, OpDef, SkillDef};
use crate::sim::displacement::PushOpts;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::queries::TargetRule;
use crate::sim::skills::{SkillCtx, SkillFn, SkillSpec, Targeting};
use crate::sim::status::StatusOpts;
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;

// ---------------------------------------------------------------------------------------------------------------
// numbers

/// JS `+s` of a non-empty string (Number(s)): whitespace-trimmed decimal / 0x hex; NaN otherwise
fn js_str_num(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() { return 0.0; }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { return i64::from_str_radix(h, 16).map(|x| x as f64).unwrap_or(f64::NAN); }
    let lower = t.to_ascii_lowercase();
    if lower.contains("inf") || lower.contains("nan") { return if t == "Infinity" || t == "+Infinity" { f64::INFINITY } else if t == "-Infinity" { f64::NEG_INFINITY } else { f64::NAN }; }
    t.parse::<f64>().unwrap_or(f64::NAN)
}
/// generic.js num(v): a finite number, or a non-empty numeric string
fn num(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()),
        Some(Value::String(s)) if !s.is_empty() => Some(js_str_num(s)).filter(|x| x.is_finite()),
        _ => None,
    }
}
/// getter(bb)(k): the plain key first, then `attack@` / `skill@`
fn g(bb: &Bb, k: &str) -> Option<f64> {
    num(bb.get(k)).or_else(|| num(bb.get(&format!("attack@{}", k)))).or_else(|| num(bb.get(&format!("skill@{}", k))))
}
/// attackGetter(bb)(k): the `attack@` key first, then plain / `skill@`
fn ga(bb: &Bb, k: &str) -> Option<f64> {
    num(bb.get(&format!("attack@{}", k))).or_else(|| num(bb.get(k))).or_else(|| num(bb.get(&format!("skill@{}", k))))
}
/// `v > 0` of an optional number (undefined > 0 is false)
fn pos(v: Option<f64>) -> bool { v.map(|x| x > 0.0).unwrap_or(false) }

// ---------------------------------------------------------------------------------------------------------------
// text (the JS RegExps; JS \d is ASCII)

fn has(s: &str, p: &str) -> bool { s.contains(p) }
fn has_any(s: &str, ps: &[&str]) -> bool { ps.iter().any(|p| s.contains(p)) }
/// byte index of the first char of `stops` at or after `from` (else the end)
fn seg_end(s: &str, from: usize, stops: &[char]) -> usize { s[from..].find(|c: char| stops.contains(&c)).map(|i| from + i).unwrap_or(s.len()) }
/// every (start, len) where one of `alts` begins, in text order
fn occurrences(s: &str, alts: &[&str]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for (i, _) in s.char_indices() { if let Some(a) = alts.iter().find(|a| s[i..].starts_with(**a)) { out.push((i, a.len())); } }
    out
}
/// the earliest (start, len) of one of `alts` in `s`
fn earliest(s: &str, alts: &[&str]) -> Option<(usize, usize)> { occurrences(s, alts).into_iter().next() }
/// /(A1|A2)[^stops]*(B1|B2)[^stops]*(C…)/.test(s): the first group anywhere, the others in order inside the segment
/// that ends at the first stop char after it
fn chain(s: &str, parts: &[&[&str]], stops: &[char]) -> bool {
    for (i, len) in occurrences(s, parts[0]) {
        let end = seg_end(s, i + len, stops);
        let mut p = i + len;
        let mut ok = true;
        for alts in &parts[1..] {
            match earliest(&s[p..end], alts) { Some((j, l)) => p = p + j + l, None => { ok = false; break; } }
        }
        if ok { return true; }
    }
    false
}
/// \d+(\.\d+)? at byte `i` (greedy; every literal after it is neither a digit nor '.'): (end, text)
fn number_at(s: &str, i: usize) -> Option<(usize, &str)> {
    let b = s.as_bytes();
    let mut j = i;
    while j < b.len() && b[j].is_ascii_digit() { j += 1; }
    if j == i { return None; }
    if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() { j += 1; while j < b.len() && b[j].is_ascii_digit() { j += 1; } }
    Some((j, &s[i..j]))
}
/// /\d+(\.\d+)?秒内/
fn n_seconds_within(s: &str) -> bool { s.match_indices("秒内").any(|(p, _)| p > 0 && s.as_bytes()[p - 1].is_ascii_digit()) }
/// /获得\d+点部署费用/
fn gains_dp_text(s: &str) -> bool {
    s.match_indices("获得").any(|(i, m)| { let p = i + m.len(); let b = s.as_bytes(); let mut j = p; while j < b.len() && b[j].is_ascii_digit() { j += 1; } j > p && s[j..].starts_with("点部署费用") })
}
/// /立即流失\d+(\.\d+)?%(的)?当前生命/
fn loses_current_hp(s: &str) -> bool {
    s.match_indices("立即流失").any(|(i, m)| match number_at(s, i + m.len()) {
        Some((j, _)) if s[j..].starts_with('%') => { let p = j + 1; let p = if s[p..].starts_with("的") { p + "的".len() } else { p }; s[p..].starts_with("当前生命") }
        _ => false,
    })
}
/// /生命(上限|值)?\d+(\.\d+)?%的屏障/
fn hp_barrier_text(s: &str) -> bool {
    s.match_indices("生命").any(|(i, m)| {
        let mut p = i + m.len();
        if s[p..].starts_with("上限") { p += "上限".len(); } else if s[p..].starts_with("值") { p += "值".len(); }
        matches!(number_at(s, p), Some((j, _)) if s[j..].starts_with("%的屏障"))
    })
}
/// /伤害\d+(\.\d+)?%的[^。，；]{0,3}损伤/
fn of_damage_text(s: &str) -> bool {
    s.match_indices("伤害").any(|(i, m)| match number_at(s, i + m.len()) {
        Some((j, _)) if s[j..].starts_with("%的") => {
            let mut p = j + "%的".len();
            for k in 0..=3 {
                if s[p..].starts_with("损伤") { return true; }
                if k == 3 { break; }
                match s[p..].chars().next() { Some(c) if !['。', '，', '；'].contains(&c) => p += c.len_utf8(), _ => break }
            }
            false
        }
        _ => false,
    })
}
/// [...desc.matchAll(/额外(造成|附带)[^。；]*?攻击力(\d+(\.\d+)?)%/g)].map(m => +m[2])
fn extra_scales(s: &str) -> Vec<f64> {
    let mut out = vec![];
    let mut pos = 0;
    while pos < s.len() {
        let next = occurrences(&s[pos..], &["额外造成", "额外附带"]).into_iter().next();
        let (i, len) = match next { Some((i, l)) => (pos + i, l), None => break };
        let end = seg_end(s, i + len, &['。', '；']);
        let mut found = None;
        for (k, l) in occurrences(&s[i + len..end], &["攻击力"]) {
            let k = i + len + k + l;
            if let Some((j, t)) = number_at(s, k) { if s[j..].starts_with('%') { found = Some((j + 1, js_str_num(t))); break; } }
        }
        match found {
            Some((e, v)) => { out.push(v); pos = e; }
            None => { pos = i + s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1); }
        }
    }
    out
}
/// /(^|[，；。,;])停止(主动)?攻击(敌人)?([，；。,;]|$)/
fn stop_attack_text(s: &str) -> bool {
    const D: [char; 5] = ['，', '；', '。', ',', ';'];
    let delim_or_end = |p: usize| p >= s.len() || s[p..].chars().next().map(|c| D.contains(&c)).unwrap_or(true);
    s.match_indices("停止").any(|(i, m)| {
        if i > 0 && !s[..i].chars().next_back().map(|c| D.contains(&c)).unwrap_or(false) { return false; }
        let mut p = i + m.len();
        if s[p..].starts_with("主动") { p += "主动".len(); }
        if !s[p..].starts_with("攻击") { return false; }
        p += "攻击".len();
        if s[p..].starts_with("敌人") { delim_or_end(p + "敌人".len()) } else { delim_or_end(p) }
    })
}
/// /受到(敌人的)?攻击时[^。]*?(攻击力|防御力)(\d+(\.\d+)?)%的(物理|法术|真实)伤害/: (m[2], m[5])
fn counter_match(s: &str) -> Option<(&'static str, &'static str)> {
    for (i, m) in s.match_indices("受到") {
        let p = i + m.len();
        let p = if s[p..].starts_with("敌人的攻击时") { p + "敌人的攻击时".len() } else if s[p..].starts_with("攻击时") { p + "攻击时".len() } else { continue };
        let end = seg_end(s, p, &['。']);
        for (k, _) in s[p..end].char_indices() {
            let k = p + k;
            let stat = if s[k..].starts_with("攻击力") { "攻击力" } else if s[k..].starts_with("防御力") { "防御力" } else { continue };
            let (j, _) = match number_at(s, k + stat.len()) { Some(x) => x, None => continue };
            if !s[j..].starts_with("%的") { continue; }
            let q = j + "%的".len();
            let ty = ["物理", "法术", "真实"].into_iter().find(|t| s[q..].starts_with(*t));
            if let Some(t) = ty { if s[q + t.len()..].starts_with("伤害") { return Some((stat, t)); } }
        }
    }
    None
}
/// dmgTypeFromText(text, fallback)
fn dmg_type_from_text(text: &str, fallback: &str) -> String {
    if has(text, "法术伤害") { return "arts".into(); }
    if has(text, "物理伤害") { return "phys".into(); }
    if has(text, "真实伤害") { return "true".into(); }
    if fallback == "heal" || fallback == "none" || fallback.is_empty() { "phys".into() } else { fallback.into() }
}

// ---------------------------------------------------------------------------------------------------------------
// kind

/// genericKind(sk, bb)
pub fn generic_kind(sk: &SkillDef, bb: &Bb) -> String {
    if let Some(k) = sk.kind.as_ref().filter(|k| !k.is_empty()) { return k.clone(); }
    if sk.skill_type == "PASSIVE" { return "passive".into(); }
    // a skill that costs no SP and has no duration/ammo is effectively always on
    if !(sk.sp_cost > 0.0) && sk.duration_type != "AMMO" && !(sk.duration > 0.0) { return "passive".into(); }
    if sk.duration_type == "AMMO" { return "ammo".into(); }
    if sk.duration > 0.0 { return "duration".into(); }
    if sk.duration < 0.0 {
        if g(bb, "trigger_time").is_some() || g(bb, "ammo").is_some() { return "ammo".into(); }
        if has_any(&sk.description, &["持续时间无限", "无限持续"]) { return "toggle".into(); }
    }
    if sk.max_charges > 1.0 { "charges".into() } else { "instant".into() }
}

// ---------------------------------------------------------------------------------------------------------------
// spec

/// element damage attached to hits / counters
#[derive(Clone)]
pub struct Element { pub el: &'static str, pub ratio: f64, pub of_damage: bool }
/// applyElement(battle, unit, target, dealt)
fn apply_element(b: &mut Battle, el: &Element, unit: UId, target: UId, dealt: f64) {
    if !b.units[target].alive { return; }
    let amount = if el.of_damage { (if dealt.is_nan() { 0.0 } else { dealt }) * el.ratio } else { b.units[unit].s().atk * el.ratio };
    if amount > 0.0 {
        b.deal_damage(Some(unit), target, DmgOpts { amount, typ: "element".into(), element: Some(el.el.into()), tags: vec!["skill".into()], ..Default::default() });
    }
}

/// spec.counter: counter-damage while the skill is active (installGeneric)
pub struct Counter { pub scale: f64, pub stat_def: bool, pub typ: String, pub around: bool, pub ground_only: bool, pub cooldown: f64, pub element: Option<Element> }

/// a one-line description of a generic spec (tools: compared with the JS genericSkillSpec over the data, scratch gspec)
pub fn describe(s: &SkillSpec, c: Option<&Counter>) -> String {
    let n = |x: f64| -> String { let r: f64 = format!("{:.11e}", x).parse().unwrap_or(x); crate::jsmath::num_to_string(r) };
    let on = |x: Option<f64>| x.map(n).unwrap_or_default();
    let mut o: Vec<String> = vec![s.kind.clone().unwrap_or_default(), on(s.duration), n(s.ammo), on(s.sp_cost), s.sp_type.clone().unwrap_or_default(), s.trigger_rule.clone().unwrap_or_default(), s.activate_on_deploy.to_string()];
    o.push(s.mods.as_ref().map(|m| { let mut v: Vec<String> = m.iter().map(|(k, x)| format!("{}={}", k, n(*x))).collect(); v.sort(); v.join(",") }).unwrap_or_else(|| "-".into()));
    o.push(s.targeting.as_ref().map(|t| format!("mt={} re={} rg={}", on(t.max_targets), n(t.range_extend), t.range_grid.as_ref().map(|g| g.len().to_string()).unwrap_or_default())).unwrap_or_else(|| "-".into()));
    o.push(s.attack.as_ref().map(|a| format!("dmgType={} atkScale={} healScale={} hits={} splashRadius={} noAttack={} onHit={}", a.dmg_type.clone().unwrap_or_default(), on(a.atk_scale), on(a.heal_scale), on(a.hits), on(a.splash_radius),
        a.no_attack.map(|x| x.to_string()).unwrap_or_default(), a.on_hit.is_some())).unwrap_or_else(|| "-".into()));
    o.push(format!("{}{}{}", s.on_start.is_some(), s.on_end.is_some(), s.on_tick.is_some()));
    o.push(c.map(|c| format!("{} {} {} {} {} {} {}", n(c.scale), if c.stat_def { "def" } else { "atk" }, c.typ, c.around, c.ground_only, n(c.cooldown), c.element.is_some())).unwrap_or_else(|| "-".into()));
    o.join(" | ")
}

fn add_mod(m: &mut Mods, k: &str, v: f64) { if let Some(x) = m.iter_mut().find(|x| x.0 == k) { x.1 += v; } else { m.push((k.into(), v)); } }
fn set_mod(m: &mut Mods, k: &str, v: f64) { if let Some(x) = m.iter_mut().find(|x| x.0 == k) { x.1 = v; } else { m.push((k.into(), v)); } }
fn get_mod(m: &Mods, k: &str) -> Option<f64> { m.iter().find(|x| x.0 == k).map(|x| x.1) }
/// enemiesInRange(battle, unit, n): enemies in the unit's range (flyers too), best targets first, at most n
fn enemies_in_range(b: &mut Battle, unit: UId, n: usize) -> Vec<UId> {
    let keys = b.units[unit].range_keys.clone();
    let mut list = b.enemies_in_keys(&keys, Some(unit), Some(TargetRule { can_hit_fly: true, ..Default::default() }));
    let pr = b.units[unit].profile.as_ref().and_then(|p| p.priority.clone());
    b.sort_enemy_targets(unit, &mut list, pr.as_deref());
    if n > 0 && list.len() > n { list.truncate(n); }
    list
}

/// constants.js PUSH_EFFECT_SKILLS
const PUSH_EFFECT_SKILLS: [&str; 2] = ["skchr_forcer_1", "skchr_forcer_2"];
const STATUS_KEYS: [(&str, &str); 7] = [("stun", "stun"), ("cold", "cold"), ("sleep", "sleep"), ("fear", "fear"), ("sluggish", "sluggish"), ("root", "bind"), ("unmovable", "bind")];
const ELEMENTS: [(&str, &str); 3] = [("凋亡损伤", "apoptosis"), ("灼燃损伤", "burn"), ("神经损伤", "neural")];

type StartFn = Rc<dyn Fn(&mut Battle, &mut SkillCtx)>;

/// genericSkillSpec(sk, bb, def): the SkillSpec and its counter (spec.counter)
pub fn generic_skill_spec(sk: &SkillDef, bb: &Bb, def: Option<&OpDef>) -> (SkillSpec, Option<Rc<Counter>>) {
    let mut kind = generic_kind(sk, bb);
    let desc: Rc<str> = Rc::from(sk.description.as_str());
    let desc_s: &str = &desc;
    // "受到攻击时…造成…" numbers belong to a counter effect (the operator's own, or an ally's: 刺玫 "该角色受到攻击时")
    let counter_ctx = has_any(desc_s, &["受到攻击时", "受到敌人的攻击时"]);
    let counter_text = counter_ctx && !has_any(desc_s, &["该角色受到攻击时", "该干员受到攻击时", "该单位受到攻击时"]);

    // ---- stat mods (self) and target debuffs
    let mut mods: Mods = vec![];
    let mut debuff: Mods = vec![];
    let on_enemies = |stat: &str| { let t = format!("{}-", stat); chain(desc_s, &[&["敌人", "目标", "敌方"], &[t.as_str()]], &['。', '；']) };
    let pct_or_flat = |v: Option<f64>, pk: &str, fk: &str, target: &mut Mods| { if let Some(v) = v.filter(|v| *v != 0.0) { if v.abs() > 5.0 { add_mod(target, fk, v) } else { add_mod(target, pk, v) } } };
    let set = |m: &mut Mods, k: &str, v: Option<f64>| { if let Some(v) = v.filter(|v| v.is_finite() && *v != 0.0) { add_mod(m, k, v); } };
    let atk = g(bb, "atk");
    if atk.map(|v| v < 0.0).unwrap_or(false) && on_enemies("攻击力") { pct_or_flat(atk, "atkPct", "atkFlat", &mut debuff) } else { pct_or_flat(atk, "atkPct", "atkFlat", &mut mods) }
    let defv = g(bb, "def");
    if defv.map(|v| v < 0.0).unwrap_or(false) && on_enemies("防御力") { pct_or_flat(defv, "defPct", "defFlat", &mut debuff) } else { pct_or_flat(defv, "defPct", "defFlat", &mut mods) }
    pct_or_flat(g(bb, "max_hp"), "hpPct", "hpFlat", &mut mods);
    set(&mut mods, "aspd", g(bb, "attack_speed"));
    if let Some(bat) = g(bb, "base_attack_time").filter(|v| *v != 0.0) { set_mod(&mut mods, "batPct", crate::jsmath::max(-0.9, bat)); }
    if let Some(mr) = g(bb, "magic_resistance").filter(|v| *v != 0.0) {
        let tgt = if mr < 0.0 && on_enemies("法术抗性") { &mut debuff } else { &mut mods };
        if mr.abs() < 1.0 { let cur = get_mod(tgt, "resMul").unwrap_or(1.0); set_mod(tgt, "resMul", cur * crate::jsmath::max(0.0, 1.0 + mr)); }
        else { add_mod(tgt, "resFlat", mr); }
    }
    if let Some(ds) = g(bb, "damage_scale").filter(|v| *v > 0.0) { set_mod(&mut mods, "dmgDealtMul", ds); }
    set(&mut mods, "blockCnt", g(bb, "block_cnt"));
    set(&mut mods, "taunt", g(bb, "taunt_level"));
    if let Some(dr) = g(bb, "damage_resistance").filter(|v| *v > 0.0 && *v < 1.0) { set_mod(&mut mods, "dmgTakenMul", 1.0 - dr); }
    // negative regen keys describe enemies: never a self drain
    let (hrs, hrr) = (g(bb, "hp_recovery_per_sec"), g(bb, "hp_recovery_per_sec_by_max_hp_ratio"));
    if pos(hrs) { set(&mut mods, "hpRegen", hrs); }
    if pos(hrr) { set(&mut mods, "hpRegenRatio", hrr); }
    set(&mut mods, "spRecoveryFlat", g(bb, "sp_recovery_per_sec"));
    set(&mut mods, "resIgnoreFlat", g(bb, "magic_resist_penetrate_fixed"));
    set(&mut mods, "defIgnoreFlat", g(bb, "def_penetrate_fixed"));

    // effect inference keeps the original kind; a deployment window only changes the lifecycle
    let passive = kind == "passive";
    let timed = kind == "duration" || kind == "ammo" || kind == "toggle";
    let bb_dur = num(bb.get("duration"));
    let own_duration = if bb_dur.is_none() && sk.duration > 0.0 && desc_s.starts_with("部署后") { sk.duration } else { 0.0 };
    let passive_timed = if passive && !mods.is_empty() { if pos(bb_dur) && n_seconds_within(desc_s) { bb_dur.unwrap() } else { own_duration } } else { 0.0 };
    if passive_timed != 0.0 { kind = "duration".into(); }

    // ---- targeting / attack override (never for passives: their scales describe procs)
    let mut targeting = Targeting::default();
    let mut has_targeting = false;
    let mut attack = ProfileOv::default();
    let mut has_attack = false;
    if passive_timed != 0.0 && (chain(desc_s, &[&["攻击"], &["造成", "变为", "变成"], &["法术伤害"]], &['。', '；']) || has(desc_s, "伤害类型变为法术")) { attack.dmg_type = Some("arts".into()); has_attack = true; }
    let mt = ga(bb, "max_target");
    if !passive && pos(mt) { targeting.max_targets = Some(mt.unwrap().floor()); has_targeting = true; }
    let ext = g(bb, "ability_range_forward_extend");
    if !passive && pos(ext) { targeting.range_extend = crate::jsmath::round(ext.unwrap()); has_targeting = true; }
    if !passive { if let Some(rg) = sk.range_grid.as_ref().filter(|g| !g.is_empty()) { targeting.range_grid = Some(rg.clone()); has_targeting = true; } }

    let atk_at = num(bb.get("attack@atk_scale"));
    let atk_plain = num(bb.get("atk_scale")).or_else(|| num(bb.get("skill@atk_scale")));
    let start_burst = if timed && atk_plain.is_some() && chain(desc_s, &[&["立即"], &["造成"]], &['。']) { atk_plain } else { None };
    let end_burst = if timed && atk_plain.is_some() && chain(desc_s, &[&["技能结束时"], &["造成"], &["攻击力"]], &['。']) { atk_plain } else { None };
    let counter_scale = if counter_text && atk_plain.is_some() && atk_at.is_none() { atk_plain } else { None };
    // "额外造成攻击力N%的…伤害" is bonus damage on top of the attack, not the attack's own scale
    let extras = extra_scales(desc_s);
    let is_extra = |v: Option<f64>| v.map(|v| extras.iter().any(|m| (m - v * 100.0).abs() < 1e-6)).unwrap_or(false);
    // a non-healer whose skill "恢复…一名(其他)友方…生命": its hits heal the most injured ally nearby
    let healer_unit = def.map(|d| d.dmg_type.as_deref() == Some("heal") || d.profession == "MEDIC").unwrap_or(false);
    let ally_heal_scale = ga(bb, "heal_scale");
    let ally_heal = !passive && def.is_some() && !healer_unit && pos(ally_heal_scale) && chain(desc_s, &[&["恢复", "治疗"], &["友方", "友军"], &["生命"]], &['。']);
    let ally_heal_others_only = has_any(desc_s, &["其他友方", "其他友军"]);
    let ally_heal_all = has_any(desc_s, &["所有友方", "所有友军"]);
    if !passive {
        let mut a_s = if is_extra(atk_at) { None } else { atk_at };
        if a_s.is_none() && atk_at.is_none() && atk_plain.is_some() && !counter_ctx && !is_extra(atk_plain) && start_burst.is_none() && end_burst.is_none() { a_s = atk_plain; }
        if pos(a_s) { attack.atk_scale = a_s; has_attack = true; }
        let hs = ga(bb, "heal_scale");
        if pos(hs) && !ally_heal { attack.heal_scale = hs; has_attack = true; }
        if let Some(t) = ga(bb, "times").filter(|t| *t > 1.0) { attack.hits = Some(crate::jsmath::min(10.0, t.floor())); has_attack = true; }
        if let Some(rr) = num(bb.get("attack@range_radius")).filter(|r| *r > 0.0 && *r < 5.0) { attack.splash_radius = Some(rr); has_attack = true; }
        if kind == "duration" && stop_attack_text(desc_s) && !has(desc_s, "之后") { attack.no_attack = Some(true); has_attack = true; }
    }

    // ---- statuses
    let mut hit_statuses: Vec<(&'static str, f64)> = vec![];
    let mut start_statuses: Vec<(&'static str, f64)> = vec![];
    let mut self_stun_on_end = 0.0;
    if !passive {
        for (key, status) in STATUS_KEYS {
            let on_atk = num(bb.get(&format!("attack@{}", key)));
            let plain = num(bb.get(key)).or_else(|| num(bb.get(&format!("skill@{}", key))));
            if pos(on_atk) { hit_statuses.push((status, on_atk.unwrap())); }
            if pos(plain) && !(pos(on_atk) && plain == on_atk) {
                let p = plain.unwrap();
                if key == "stun" && chain(desc_s, &[&["结束后"], &["晕眩"]], &['，', '。', '；']) { self_stun_on_end = p; }
                else if timed { start_statuses.push((status, p)); }
                else if !pos(on_atk) { hit_statuses.push((status, p)); }
            }
        }
    }
    let prob = g(bb, "prob");
    let roll_prob = move |b: &mut Battle| -> bool { match prob { Some(p) if p > 0.0 && p < 1.0 => b.rng.chance(p), _ => true } };

    // ---- element damage attached to hits / counters
    let mut element: Option<Element> = None;
    let epr = g(bb, "ep_damage_ratio");
    if pos(epr) && has(desc_s, "附带") && !has(desc_s, "其他友方") {
        if let Some((_, el)) = ELEMENTS.iter().find(|(t, _)| has(desc_s, t)) { element = Some(Element { el, ratio: epr.unwrap(), of_damage: of_damage_text(desc_s) }); }
    }

    // ---- displacement
    let force_raw = g(bb, "force");
    let has_force = !passive && force_raw.is_some();
    let force = force_raw.unwrap_or(0.0);
    let sub = def.and_then(|d| d.sub_prof.clone());
    let pull = has(desc_s, "拖拽") || (!has_any(desc_s, &["推开", "击退"]) && sub.as_deref() == Some("hookmaster"));
    let directional = !pull && (has_any(desc_s, &["攻击方向", "朝部署方向", "向前", "身前方向"]) || sub.as_deref() == Some("pusher"));
    let effect_push = PUSH_EFFECT_SKILLS.contains(&sk.id.as_str());
    let hit_element = if counter_text { None } else { element.clone() };

    let heal_scale_v = ally_heal_scale.unwrap_or(0.0);
    let heal_ally = move |b: &mut Battle, unit: UId| {
        let keys = b.units[unit].range_keys.clone();
        let amount = |b: &mut Battle| b.units[unit].s().atk * heal_scale_v;
        if ally_heal_all {
            for a in b.injured_allies_in_keys(&keys, unit, false) { if !(ally_heal_others_only && a == unit) { let am = amount(b); b.heal(unit, a, am, HealOpts::default()); } }
            return;
        }
        let mut best = b.injured_allies_in_keys(&keys, unit, false).into_iter().find(|&a| !(ally_heal_others_only && a == unit));
        if best.is_none() {
            let (x, y) = (b.units[unit].x, b.units[unit].y);
            let mut lo: Option<(UId, f64)> = None;
            for a in b.allies_in_radius(x, y, 1.5, None, false) {
                let mh = b.units[a].s().max_hp;
                if !(b.units[a].hp < mh) || (ally_heal_others_only && a == unit) { continue; }
                if a != unit && (b.units[a].s().flags.has("noHeal") || b.units[a].profile.as_ref().map(|p| p.no_heal).unwrap_or(false)) { continue; }
                // .sort((a, b) => a.hpRatio - b.hpRatio)[0]: the first lowest (stable)
                let r = b.units[a].hp_ratio();
                if lo.map(|(_, lr)| r < lr).unwrap_or(true) { lo = Some((a, r)); }
            }
            best = lo.map(|x| x.0);
        }
        if let Some(t) = best { let am = amount(b); b.heal(unit, t, am, HealOpts::default()); }
    };
    let base_on_hit = !hit_statuses.is_empty() || has_force || hit_element.is_some() || ally_heal;

    // target debuffs: an aura over the range while a timed skill runs, else on hit for bb.duration (default 5 s)
    let has_debuff = !debuff.is_empty() && !passive;
    let debuff_key = format!("generic:debuff:{}", if sk.id.is_empty() { "skill" } else { sk.id.as_str() });
    let aura = has_debuff && timed && chain(desc_s, &[&["攻击范围内"], &["敌人"]], &['。', '；']);
    let debuff_dur = if timed { 5.0 } else if pos(bb_dur) { bb_dur.unwrap() } else { 5.0 };
    let hit_debuff = has_debuff && !aura;
    if base_on_hit || hit_debuff {
        let hs = hit_statuses.clone();
        let el = hit_element.clone();
        let (dm, dk) = (debuff.clone(), debuff_key.clone());
        let f: SkillFn = Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let unit = c.unit;
            if base_on_hit {
                if ally_heal { heal_ally(b, unit); }
                if let Some(t) = c.target.filter(|&t| b.units[t].alive) {
                    if let Some(e) = &el { apply_element(b, e, unit, t, c.dealt); }
                    if !hs.is_empty() && roll_prob(b) {
                        for (k, d) in &hs { b.apply_status(t, k, StatusOpts { duration: Some(*d), source: Some(unit), ..Default::default() }); }
                    }
                    if has_force && b.units[t].alive && b.units[t].side == Side::Enemy {
                        if pull { b.pull_to_front(t, unit, force); }
                        else {
                            let dir = if directional { let (r, cc) = b.units[unit].dir.vec(); Some((cc as f64, r as f64)) } else { None };
                            b.push(t, force, PushOpts { from: Some(unit), dir, effect: effect_push, ..Default::default() });
                        }
                    }
                }
            }
            if hit_debuff {
                if let Some(t) = c.target.filter(|&t| b.units[t].alive) {
                    let mut bs = BuffSpec::new(&dk); bs.duration = Some(debuff_dur); bs.mods = Some(dm.clone()); bs.refresh = Some(Refresh::Extend); bs.source = Some(unit);
                    b.add_buff(t, bs);
                }
            }
        });
        attack.on_hit = Some(f);
        has_attack = true;
    }

    let ammo = if kind == "ammo" { crate::jsmath::max(1.0, g(bb, "trigger_time").or_else(|| g(bb, "ammo")).or_else(|| g(bb, "cnt")).unwrap_or(8.0).floor()) } else { 0.0 };
    let mut spec = SkillSpec {
        id: Some(sk.id.clone()), name: Some(sk.name.clone()), kind: Some(kind.clone()),
        duration: if kind == "duration" { Some(if passive_timed != 0.0 { passive_timed } else { sk.duration }) } else if kind == "ammo" && sk.duration > 0.0 { Some(sk.duration) } else { None },
        ammo, ..Default::default()
    };
    if passive_timed != 0.0 {
        spec.activate_on_deploy = true; spec.sp_cost = Some(0.0); spec.sp_type = Some("none".into());
        spec.trigger_rule = Some("NEVER".into()); spec.trigger_grid = sk.trigger_grid.clone();
    }
    if !mods.is_empty() { spec.mods = Some(mods); }
    if has_targeting { spec.targeting = Some(targeting); }
    // instant/charges skills act on the next attack: mods/targeting without an explicit attack still need one
    if !has_attack && (kind == "instant" || kind == "charges") && (spec.mods.is_some() || spec.targeting.is_some()) { spec.attack = Some(ProfileOv::default()); }
    if has_attack { spec.attack = Some(attack); }

    // ---- deployment cost: "立即获得N点部署费用" — the player gains it at the start
    let dp_gain = if !passive && gains_dp_text(desc_s) { g(bb, "cost") } else { None };
    let gains_dp = pos(dp_gain);
    // an AUTO skill with nothing else to do fires as soon as its SP is full
    if gains_dp && sk.skill_type == "AUTO" && spec.mods.is_none() && spec.targeting.is_none() && spec.attack.is_none() { spec.trigger_rule = Some("SP_FULL".into()); spec.trigger_grid = sk.trigger_grid.clone(); }

    // ---- start / end effects
    let mut starts: Vec<StartFn> = vec![];
    let mut ends: Vec<StartFn> = vec![];
    if gains_dp {
        let n = dp_gain.unwrap();
        starts.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| { let oid = b.units[c.unit].owner_id.clone(); b.add_dp(oid.as_deref(), n); }));
    }
    let hr = g(bb, "hp_ratio");
    let hr_ok = hr.map(|h| h > 0.0 && h <= 1.0).unwrap_or(false);
    if hr_ok && loses_current_hp(desc_s) {
        let h = hr.unwrap();
        starts.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            let loss = b.units[u].hp * h;
            if loss > 0.0 && b.units[u].hp - loss >= 1.0 { b.deal_hp_lose(u, loss, Some(u), vec![], false); }
        }));
    } else if hr_ok && chain(desc_s, &[&["恢复", "回复"], &["生命"]], &['。', '，']) && !has(desc_s, "流失") {
        let h = hr.unwrap();
        starts.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| { let u = c.unit; let mh = b.units[u].s().max_hp; b.heal(u, u, mh * h, HealOpts { self_: true, ..Default::default() }); }));
    }
    let shield_ratio = if has(desc_s, "屏障") { g(bb, "shield_max_hp_ratio").or_else(|| if hp_barrier_text(desc_s) { hr } else { None }) } else { None };
    if pos(shield_ratio) {
        let ratio = shield_ratio.unwrap();
        let dur = g(bb, "shield_max_duration").or(bb_dur).unwrap_or(if sk.duration > 0.0 { sk.duration } else { 0.0 });
        let decays = has(desc_s, "衰减") && dur > 0.0;
        let key = format!("generic:shield:{}", if sk.id.is_empty() { "skill" } else { sk.id.as_str() });
        starts.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            let total = b.units[u].s().max_hp * ratio;
            let mut bs = BuffSpec::new(&key);
            bs.shield = Some(total); bs.duration = Some(if dur > 0.0 { dur } else { f64::INFINITY }); bs.visible = true; bs.interval = if decays { 0.5 } else { 0.0 };
            if decays {
                bs.on_tick = Some(Rc::new(move |bt: &mut Battle, un: UId, buf: &BuffRef, _dt: f64| {
                    { let mut x = buf.borrow_mut(); x.shield = crate::jsmath::max(0.0, x.shield - total * 0.5 / dur); }
                    bt.units[un].mark_dirty();
                }));
            }
            b.add_buff(u, bs);
        }));
    }
    let burst = |scale: f64, el: Option<Element>, desc: Rc<str>| -> StartFn {
        Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            let fb = b.units[u].profile.as_ref().map(|p| p.dmg_type.clone()).unwrap_or_else(|| "phys".into());
            let typ = dmg_type_from_text(&desc, &fb);
            for e in enemies_in_range(b, u, 0) {
                let amount = b.units[u].s().atk * scale;
                let dealt = b.deal_damage(Some(u), e, DmgOpts { amount, typ: typ.clone(), is_skill: true, tags: vec!["skill".into(), "burst".into()], ..Default::default() });
                if let Some(x) = &el { apply_element(b, x, u, e, dealt); }
            }
        })
    };
    if pos(start_burst) { starts.push(burst(start_burst.unwrap(), element.clone(), desc.clone())); }
    if !start_statuses.is_empty() {
        let n = if pos(mt) { mt.unwrap().floor() as usize } else { 0 };
        let ss = start_statuses.clone();
        starts.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            for e in enemies_in_range(b, u, n) { for (k, d) in &ss { b.apply_status(e, k, StatusOpts { duration: Some(*d), source: Some(u), ..Default::default() }); } }
        }));
    }
    if pos(end_burst) {
        let bf = burst(end_burst.unwrap(), element.clone(), desc.clone());
        ends.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| { if c.reason != "death" && b.units[c.unit].alive { bf(b, c); } }));
    }
    if self_stun_on_end > 0.0 {
        let d = self_stun_on_end;
        ends.push(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            if c.reason != "death" && b.units[u].alive { b.apply_status(u, "stun", StatusOpts { duration: Some(d), source: Some(u), ..Default::default() }); }
        }));
    }
    if !starts.is_empty() { spec.on_start = Some(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| { for f in &starts { f(b, c); } })); }
    if !ends.is_empty() { spec.on_end = Some(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| { for f in &ends { f(b, c); } })); }
    if aura {
        let (m, k) = (debuff.clone(), debuff_key.clone());
        spec.on_tick = Some(Rc::new(move |b: &mut Battle, c: &mut SkillCtx| {
            let u = c.unit;
            let keys = b.units[u].range_keys.clone();
            for e in b.enemies_in_keys(&keys, Some(u), Some(TargetRule { can_hit_fly: true, ..Default::default() })) {
                let mut bs = BuffSpec::new(&k); bs.duration = Some(0.5); bs.mods = Some(m.clone()); bs.refresh = Some(Refresh::Extend); bs.source = Some(u);
                b.add_buff(e, bs);
            }
        }));
    }

    // ---- counter-damage while the skill is active ("受到攻击时对目标造成…攻击力/防御力N%的X伤害")
    let mut counter = None;
    if counter_text && (counter_scale.is_some() || element.is_some()) {
        let m = counter_match(desc_s);
        counter = Some(Rc::new(Counter {
            scale: counter_scale.unwrap_or(0.0),
            stat_def: m.map(|x| x.0 == "防御力").unwrap_or(false),
            typ: m.map(|x| dmg_type_from_text(&format!("{}伤害", x.1), "phys")).unwrap_or_else(|| "phys".into()),
            around: has_any(desc_s, &["受到攻击时对周围", "受到敌人的攻击时对周围"]),
            ground_only: has(desc_s, "周围的地面敌人"),
            cooldown: num(bb.get("aoe_cd")).unwrap_or(0.0),
            element: element.clone(),
        }));
    }
    (spec, counter)
}

/// installGeneric(spec): the per-unit counter-damage hook
fn install_counter(c: Rc<Counter>) -> InstallFn {
    Rc::new(move |b: &mut Battle, unit: UId| {
        let ready = Rc::new(Cell::new(f64::NEG_INFINITY));
        let c = c.clone();
        b.on("damaged", Rc::new(move |bt: &mut Battle, ctx: &mut Ctx| {
            if ctx.target != Some(unit) || !bt.units[unit].alive || !bt.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) || bt.time < ready.get() { return; }
            let src = match ctx.source { Some(s) if bt.units[s].side == Side::Enemy => s, _ => return };
            if !ctx.info.as_ref().map(|d| d.borrow().is_attack).unwrap_or(false) { return; }
            ready.set(bt.time + c.cooldown);
            let amount = { let s = bt.units[unit].s(); if c.stat_def { s.def } else { s.atk } } * c.scale;
            let victims: Vec<UId> = if c.around {
                let (x, y) = (bt.units[unit].x, bt.units[unit].y);
                bt.foes_in_radius(x, y, 1.5, false).into_iter().filter(|&e| !(c.ground_only && bt.units[e].is_flying())).collect()
            } else if bt.units[src].alive { vec![src] } else { vec![] };
            for e in victims {
                let dealt = if amount > 0.0 { bt.deal_damage(Some(unit), e, DmgOpts { amount, typ: c.typ.clone(), can_dodge: Some(false), is_skill: true, tags: vec!["counter".into()], ..Default::default() }) } else { 0.0 };
                if let Some(el) = &c.element { apply_element(bt, el, unit, e, dealt); }
            }
        }), 0.0, Owner::Unit(unit), false);
    })
}

/// genericKit(bb, chess, def) for unit `u` (its def's selected skill)
pub fn generic_kit(b: &Battle, u: UId) -> Kit {
    let def = b.units[u].def.op();
    let sk = match def.skill.as_ref() {
        Some(s) => s.clone(),
        None => {
            // def.skill ?? normalizeSkill(chess): the def's own record normalised the same way (normalizeChess)
            let raw_skill = def.raw.get("skill").filter(|s| s.is_object());
            if let Some(s) = raw_skill { if !s.get("skillId").or(s.get("id")).and_then(|x| x.as_str()).unwrap_or("").starts_with("skcom_withdraw") { todo!("generic kit of {}: a raw skill without a normalised def.skill", def.id); } }
            return Kit { generic: true, ..Default::default() };
        }
    };
    let (spec, counter) = generic_skill_spec(&sk, &sk.bb, Some(def));
    Kit { skill: Some(Rc::new(spec)), install: counter.map(install_counter), generic: true, ..Default::default() }
}

// ---------------------------------------------------------------------------------------------------------------
// talents of a stand-in / 自选 piece without a kit

/// statTalentMods(t): the mods of an unconditional stat talent ("攻击力+8%", "攻击速度+9" clauses only, each number its
/// blackboard key's, every other key 0), else None
pub fn stat_talent_mods(text: &str, bb: &Bb) -> Option<Mods> {
    let text = text.trim();
    if text.is_empty() { return None; }
    let mut mods: Mods = vec![];
    let mut used: Vec<&str> = vec![];
    for part in text.split(|c: char| c == '，' || c == '、' || c == ',') {
        let part = part.trim();
        // /^(攻击力|防御力|生命上限|攻击速度)\+(\d+(?:\.\d+)?)(%?)$/
        let (name, key, pct_mod, flat_mod) = [("攻击力", "atk", Some("atkPct"), "atkFlat"), ("防御力", "def", Some("defPct"), "defFlat"), ("生命上限", "max_hp", Some("hpPct"), "hpFlat"), ("攻击速度", "attack_speed", None, "aspd")]
            .into_iter().find(|(n, ..)| part.starts_with(n))?;
        let rest = part[name.len()..].strip_prefix('+')?;
        let (j, digits) = number_at(rest, 0)?;
        let tail = &rest[j..];
        let pct = match tail { "%" => true, "" => false, _ => return None };
        let v = num(bb.get(key));
        let m = if pct { pct_mod } else { Some(flat_mod) };
        let (v, m) = match (v, m) { (Some(v), Some(m)) => (v, m), _ => return None };
        if used.contains(&key) || ((if pct { v * 100.0 } else { v }) - js_str_num(digits)).abs() > 1e-6 { return None; }
        set_mod(&mut mods, m, v);
        used.push(key);
    }
    if bb.iter().any(|(k, v)| !used.contains(&k.as_str()) && num(Some(v)) != Some(0.0)) { return None; }
    if mods.is_empty() { None } else { Some(mods) }
}

/// genericTalents(def): every unconditional stat talent as a persistent buff (`talent:generic:<i>`)
pub fn generic_talents(def: &OpDef) -> Vec<InstallFn> {
    let mut out: Vec<InstallFn> = vec![];
    for (i, t) in def.talents.iter().enumerate() {
        let mods = match stat_talent_mods(&t.description, &t.bb) { Some(m) => m, None => continue };
        let key = format!("talent:generic:{}", i);
        out.push(Rc::new(move |b: &mut Battle, unit: UId| {
            let mut bs = BuffSpec::new(&key); bs.mods = Some(mods.clone()); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()];
            b.add_buff(unit, bs);
        }));
    }
    out
}

/// isOtherBody(def): a 补位 stand-in (standInFor ≠ charId) or a 自选 piece (diyFor + charId)
pub fn is_other_body(def: &OpDef) -> bool {
    let cid = def.char_id.as_deref();
    let stand_in = def.v.get("standInFor").and_then(|x| x.as_str()).map(|s| cid.is_some() && cid != Some(s)).unwrap_or(false);
    let diy = def.v.get("diyFor").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) && cid.is_some();
    stand_in || diy
}
/// index.js skillIsDefault(def): never a stand-in's / 自选 piece's; else the loadout's skillIsDefault (no loadout ⇒ default)
pub fn skill_is_default(def: &OpDef) -> bool {
    !is_other_body(def) && def.loadout.get("skillIsDefault").and_then(|x| x.as_bool()) != Some(false)
}

/// index.js fallbackKit(bb, raw, def): the generic kit; a stand-in's / 自选 piece's also carries the exact stat talents
pub fn fallback_kit(b: &Battle, u: UId) -> Kit {
    let mut k = generic_kit(b, u);
    let def = b.units[u].def.op();
    if is_other_body(def) { k.talents.extend(generic_talents(def)); }
    k
}

/// selectSkillSpec's generic branch for a hand-written kit: the generic spec of the selected skill, its install chained
/// after the kit's own
pub fn with_generic_skill(b: &Battle, u: UId, mut kit: Kit) -> Kit {
    let g = generic_kit(b, u);
    kit.skill = g.skill;
    match (kit.install.take(), g.install) {
        (Some(own), Some(gen)) => kit.install = Some(Rc::new(move |bt: &mut Battle, unit: UId| { own(bt, unit); gen(bt, unit); })),
        (own, gen) => kit.install = own.or(gen),
    }
    kit
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_patterns() {
        assert!(stop_attack_text("停止攻击，防御力+100%"));
        assert!(stop_attack_text("持续时间内，停止攻击敌人"));
        assert!(!stop_attack_text("持续时间内停止攻击"));
        assert!(stop_attack_text("恢复生命；停止主动攻击"));
        assert!(n_seconds_within("部署后在14秒内攻击力+65%"));
        assert!(!n_seconds_within("在秒内"));
        assert!(gains_dp_text("立即获得12点部署费用"));
        assert!(loses_current_hp("立即流失20%当前生命"));
        assert!(loses_current_hp("立即流失2.5%的当前生命"));
        assert!(hp_barrier_text("获得生命上限50%的屏障"));
        assert!(hp_barrier_text("获得生命值30.5%的屏障"));
        assert!(of_damage_text("附带伤害25%的凋亡损伤"));
        assert!(!of_damage_text("附带伤害25%的元素凋亡损伤"));
        assert!(of_damage_text("伤害2.5%的神经损伤"));
        assert!(!of_damage_text("附带伤害25%的某某某某凋亡损伤"));
        assert_eq!(extra_scales("攻击时额外造成攻击力50%的法术伤害，额外附带攻击力120.5%的伤害"), vec![50.0, 120.5]);
        assert_eq!(counter_match("受到攻击时对攻击者造成防御力150%的法术伤害"), Some(("防御力", "法术")));
        assert_eq!(counter_match("受到敌人的攻击时对周围造成攻击力80%的物理伤害"), Some(("攻击力", "物理")));
        assert!(chain("攻击力+20%，攻击范围内的敌人防御力-30%", &[&["敌人", "目标", "敌方"], &["防御力-"]], &['。', '；']));
        assert!(!chain("敌人。防御力-30%", &[&["敌人", "目标", "敌方"], &["防御力-"]], &['。', '；']));
        assert!(chain("技能结束时对周围敌人造成相当于攻击力200%的伤害", &[&["技能结束时"], &["造成"], &["攻击力"]], &['。']));
    }
    #[test]
    fn stat_talents() {
        let mut bb = Bb::new(); bb.insert("atk".into(), serde_json::json!(0.08));
        assert_eq!(stat_talent_mods("攻击力+8%", &bb), Some(vec![("atkPct".to_string(), 0.08)]));
        let mut bb = Bb::new(); bb.insert("attack_speed".into(), serde_json::json!(9));
        assert_eq!(stat_talent_mods("攻击速度+9", &bb), Some(vec![("aspd".to_string(), 9.0)]));
        assert_eq!(stat_talent_mods("攻击速度+9%", &bb), None);
    }
}
