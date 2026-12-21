//! server/sim/content/kits: operator kits by kit key (the JS officialKitKey, exported per def in simdata.json), with the
//! shared helpers (kits/shared/tier1.js, version.js). selectSkillSpec picks `skills[selected skill id]`.
pub mod varkis;
pub mod cammou;
pub mod swllow;
pub mod frncat;
pub mod jaksel;
pub mod frostl;
pub mod bison;
pub mod chess1;
pub mod chess2;
pub mod op1;
pub mod chess3;
pub mod op2;
pub mod vigil;
pub mod whitw2;
pub mod pepe;
pub mod brigid;
pub mod veen;
pub mod sntlla;
pub mod mitm;
pub mod ver2;
pub mod sbell2;
pub mod snhunt;
pub mod blkkgt;
pub mod demkni;
pub mod phatm2;
pub mod mon3tr;
pub mod oxi;
pub mod t1x;
pub mod t5x;
pub mod ver3;
pub mod ver4;
pub mod op3;
pub mod t4x;
pub mod chen3;
pub mod morphs;
pub mod batch_a;
pub mod batch_b;
pub mod batch_c;
pub mod batch_d;

use super::Kit;
use crate::sim::defs::Grid;
use crate::sim::skills::SkillSpec;
use crate::sim::hooks::{Ctx, Owner};
use crate::sim::unit::*;
use crate::sim::Battle;
use serde_json::Value;
use std::rc::Rc;

/// tier1.js num(v, d)
pub fn num(v: Option<&Value>, d: f64) -> f64 {
    match v { Some(Value::Number(n)) => n.as_f64().filter(|x| x.is_finite()).unwrap_or(d), Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or(d), _ => d }
}
/// tier1.js talentBb(chess, i): the i-th talent with index ≠ −1
pub fn talent_bb(chess: &Value, i: usize) -> Value {
    chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().filter(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) != Some(-1)).nth(i).cloned())
        .and_then(|t| t.get("bb").cloned()).unwrap_or(Value::Object(Default::default()))
}
/// tier1.js traitBb(chess)
pub fn trait_bb(chess: &Value) -> Value { chess.get("trait").and_then(|t| t.get("bb")).cloned().unwrap_or(Value::Object(Default::default())) }
/// tier1.js skillRec(chess, id)
pub fn skill_rec(chess: &Value, id: &str) -> Option<Value> {
    if let Some(s) = chess.get("skill") { if s.get("skillId").or(s.get("id")).and_then(|x| x.as_str()) == Some(id) { return Some(s.clone()); } }
    chess.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| s.get("skillId").and_then(|x| x.as_str()) == Some(id)).cloned())
}
/// version.js chargeKind(rec)
pub fn charge_kind(rec: Option<&Value>) -> String { if rec.and_then(|r| r.get("maxChargeTime")).and_then(|x| x.as_f64()).unwrap_or(1.0) > 1.0 { "charges".into() } else { "instant".into() } }
/// version.js posDur(rec)
pub fn pos_dur(rec: Option<&Value>) -> Option<f64> { rec.and_then(|r| r.get("duration")).and_then(|x| x.as_f64()).filter(|x| *x > 0.0) }
/// the selected skill id of a def (index.js selectedSkillId)
pub fn selected_skill_id(b: &Battle, u: UId) -> Option<String> {
    let d = b.units[u].def.op();
    d.skill.as_ref().map(|s| s.id.clone()).or_else(|| d.raw.get("skill").and_then(|s| s.get("skillId")).and_then(|x| x.as_str()).map(|s| s.to_string()))
}
pub fn up(b: &Battle, u: UId) -> bool { b.units[u].alive && b.units[u].deployed }
/// tier1.js toggleBuff(battle, unit, key, cond, mods)
pub fn toggle_buff(b: &mut Battle, unit: UId, key: &'static str, cond: Rc<dyn Fn(&mut Battle, UId) -> bool>, mods: Mods) {
    let check: Rc<dyn Fn(&mut Battle)> = Rc::new(move |bt: &mut Battle| {
        let want = up(bt, unit) && cond(bt, unit);
        let has = bt.units[unit].find_buff(key).is_some();
        if want && !has { let mut bs = BuffSpec::new(key); bs.mods = Some(mods.clone()); bs.tags = vec!["talent".into()]; bt.add_buff(unit, bs); }
        else if !want && has { bt.remove_buff_key(unit, key); }
    });
    let c1 = check.clone(); b.on("tick", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c1(bt)), 0.0, Owner::Unit(unit), false);
    let c2 = check.clone(); b.on("battleStart", Rc::new(move |bt: &mut Battle, _c: &mut Ctx| c2(bt)), 0.0, Owner::Unit(unit), false);
    let c3 = check; b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.unit == Some(unit) && bt.started { c3(bt); } }), 0.0, Owner::Unit(unit), false);
}

/// tier1.js moduleBb(chess): the merged blackboard of the hidden module talents (index −1)
pub fn module_bb(chess: &Value) -> Value {
    let mut o = serde_json::Map::new();
    if let Some(a) = chess.get("talents").and_then(|x| x.as_array()) {
        for t in a { if t.get("index").and_then(|x| x.as_i64()) == Some(-1) { if let Some(bb) = t.get("bb").and_then(|x| x.as_object()) { for (k, v) in bb { o.insert(k.clone(), v.clone()); } } } }
    }
    Value::Object(o)
}
fn grid_from(v: Option<&Value>) -> Option<Grid> {
    v.and_then(|x| x.as_array()).filter(|a| !a.is_empty()).map(|a| a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect())
}
/// tier1.js talentGrid(chess, i)
pub fn talent_grid(chess: &Value, i: usize) -> Option<Grid> {
    let t = chess.get("talents").and_then(|x| x.as_array()).and_then(|a| a.iter().filter(|t| t.is_object() && t.get("index").and_then(|x| x.as_i64()) != Some(-1)).nth(i).cloned())?;
    match t.get("rangeGrid") { Some(Value::Array(a)) => Some(a.iter().map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))).collect()), _ => None }
}
/// version.js gridOf(rec): the skill range, else its trigger grid
pub fn grid_of(rec: Option<&Value>) -> Option<Grid> {
    let r = rec?;
    grid_from(r.get("rangeGrid")).or_else(|| grid_from(r.get("trigger").and_then(|t| t.get("customRangeGrid"))))
}
/// a skill record's blackboard ({} when absent)
pub fn rec_bb(rec: Option<&Value>) -> Value { rec.and_then(|r| r.get("bb")).cloned().unwrap_or(Value::Object(Default::default())) }
/// version.js descOf(rec)
pub fn desc_of(rec: Option<&Value>) -> String {
    let r = match rec { Some(r) => r, None => return String::new() };
    for k in ["desc", "descRaw", "description"] { match r.get(k) { Some(Value::Null) | None => continue, Some(Value::String(s)) => return s.clone(), Some(v) => return v.to_string() } }
    String::new()
}
/// textCount(text, /pre(\d+)suf/, fallback) for a fixed prefix/suffix (counts stay below the ≥ 64 cap)
pub fn text_count(text: &str, pre: &str, suf: &str, fallback: f64) -> f64 {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if text[i..].starts_with(pre) {
            let s0 = i + pre.len();
            let mut j = s0;
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            if j > s0 && text[j..].starts_with(suf) {
                let n: f64 = text[s0..j].parse().unwrap_or(f64::INFINITY);
                return if !n.is_finite() { 64.0 } else { n.min(64.0) };
            }
            // with an empty prefix a later start inside the same digit run cannot match either (the run end is fixed)
            if pre.is_empty() && j > s0 { i = j; continue; }
        }
        i += 1;
        while i < b.len() && !text.is_char_boundary(i) { i += 1; }
    }
    fallback.max(0.0).min(64.0)
}
/// textFinite(text, /pre(\d+)suf/, fallback): the capture uncapped
pub fn text_finite(text: &str, pre: &str, suf: &str, fallback: f64) -> f64 {
    let mut idx = 0;
    while let Some(i) = text[idx..].find(pre) {
        let s0 = idx + i + pre.len();
        let rest = &text[s0..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with(suf) { return digits.parse::<f64>().unwrap_or(fallback); }
        if pre.is_empty() { idx = s0 + digits.len().max(rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1)); if idx >= text.len() { break; } continue; }
        idx = s0;
    }
    fallback
}
/// tier1.js statBuff(battle, unit, key, mods): a persistent talent buff with the non-neutral mods
pub fn stat_buff(b: &mut Battle, unit: UId, key: &str, mods: Mods) {
    let m: Mods = mods.into_iter().filter(|(k, v)| v.is_finite() && *v != 0.0 && !(k.ends_with("Mul") && *v == 1.0)).collect();
    if m.is_empty() { return; }
    let mut bs = BuffSpec::new(key); bs.mods = Some(m); bs.persist = true; bs.allow_dead = true; bs.tags = vec!["talent".into()];
    b.add_buff(unit, bs);
}
/// tier1.js cheb(a, b): Chebyshev tile distance (Math.round positions; a huge enemy by its body tiles)
pub fn cheb(b: &Battle, x: UId, y: UId) -> f64 {
    let (ux, uy) = (&b.units[x], &b.units[y]);
    let rnd = |v: f64| crate::jsmath::round(v) as i32;
    if uy.hit_area.is_some() { return crate::sim::body::body_tile_reach(uy, rnd(ux.y), rnd(ux.x)) as f64; }
    if ux.hit_area.is_some() { return crate::sim::body::body_tile_reach(ux, rnd(uy.y), rnd(uy.x)) as f64; }
    crate::jsmath::max((crate::jsmath::round(ux.y) - crate::jsmath::round(uy.y)).abs(), (crate::jsmath::round(ux.x) - crate::jsmath::round(uy.x)).abs())
}
/// tier1.js isMainHit(dmg)
pub fn is_main_hit(d: &crate::sim::attack::DamageInfo) -> bool { d.is_attack && !d.is_splash && !d.tags.iter().any(|t| t == "chain") }
/// tier1.js batMod(v, chess, desc)
pub fn bat_mod(v: Option<&Value>, chess: &Value, desc: &str) -> f64 {
    let x = num(v, 0.0);
    if x == 0.0 { return 0.0; }
    if x > 0.0 && x < 1.0 && {
        // /间隔[^，。；]*缩短/
        desc.match_indices("间隔").any(|(i, m)| { let rest = &desc[i + m.len()..]; let end = rest.find(|c| c == '，' || c == '。' || c == '；').unwrap_or(rest.len()); rest[..end].contains("缩短") })
    } { return x - 1.0; }
    let bat = { let b = num(chess.get("stats").and_then(|s| s.get("bat")), 1.0); if b == 0.0 || b.is_nan() { 1.0 } else { b } };
    crate::jsmath::max(-0.9, x / bat)
}
/// tier1.js enemiesInGrid(battle, unit, grid, { n, priority, canHitFly, groundOnly })
pub fn enemies_in_grid(b: &mut Battle, unit: UId, grid: Option<&Grid>, n: usize, priority: Option<&str>, can_hit_fly: bool, ground_only: bool) -> Vec<UId> {
    let keys = match grid { Some(g) => crate::sim::queries::absolute_range_keys(g, b.units[unit].tile_r, b.units[unit].tile_c, b.units[unit].dir, 0.0), None => b.units[unit].range_keys.clone() };
    let mut list = b.enemies_in_keys(&keys, Some(unit), Some(crate::sim::queries::TargetRule { can_hit_fly, ground_only, hit_sleep: false, doll_hits_fly: false }));
    let pr = match priority { Some(p) => Some(p.to_string()), None => b.units[unit].profile.as_ref().and_then(|p| p.priority.clone()) };
    b.sort_enemy_targets(unit, &mut list, pr.as_deref());
    if n > 0 && list.len() > n { list.truncate(n); }
    list
}
/// Battle.alliesFor(by): deployed allies (no devices), not 孤立 unless `by` itself
pub fn allies_for(b: &mut Battle, by: UId) -> Vec<UId> {
    let list: Vec<UId> = b.ally_units.iter().copied().filter(|&a| { let u = &b.units[a]; u.alive && u.deployed && u.kind != Kind::Device }).collect();
    list.into_iter().filter(|&a| a == by || !b.units[a].s().flags.has("isolated")).collect()
}
/// tier1.js installAura(battle, unit, { key, select, mods, value, interval })
pub fn install_aura(b: &mut Battle, unit: UId, key: &'static str, value: f64, interval: f64, select: Rc<dyn Fn(&mut Battle, UId) -> bool>, mods: Mods) {
    b.every(interval, Rc::new(move |bt: &mut Battle, _s| {
        if !up(bt, unit) { return; }
        for a in allies_for(bt, unit) {
            if !select(bt, a) { continue; }
            if let Some(cur) = bt.units[a].find_buff(key) {
                let c = cur.borrow();
                if c.source != Some(unit) && c.data.get("v").and_then(|x| x.as_f64()).unwrap_or(0.0) > value && c.time_left > 0.05 { continue; }
            }
            let mut bs = BuffSpec::new(key); bs.duration = Some(interval + 0.1); bs.mods = Some(mods.clone()); bs.source = Some(unit);
            bs.data.insert("v".into(), value.into()); bs.tags = vec!["aura".into()];
            bt.add_buff(a, bs);
        }
    }), Owner::Unit(unit), true);
}

/// index.js selectSkillSpec for a hand-written kit { skill, skills }: the def's exported skillSource says which spec
/// the selected skill uses ('skills': skills[id], 'kit': the kit's own `skill`, 'generic': the generic spec)
pub fn select_spec(b: &Battle, u: UId, skill: Option<SkillSpec>, skills: Vec<(&str, SkillSpec)>) -> Option<Rc<SkillSpec>> {
    let d = b.units[u].def.op();
    let src = d.v.get("skillSource").and_then(|x| x.as_str()).unwrap_or("kit");
    let id = selected_skill_id(b, u);
    if let Some(id) = &id { if let Some((_, s)) = skills.into_iter().find(|(k, _)| k == id) { return Some(Rc::new(s)); } }
    // 'generic': the generic spec of the selected skill unless it is the default one (selectSkillSpec's skillIsDefault);
    // content/mod.rs setup_unit_kit also chains its generic install (counter damage)
    match src { "generic" if !super::generic::skill_is_default(d) => super::generic::generic_kit(b, u).skill, _ => skill.map(Rc::new) }
}
/// body.js bodyInRange(u, keys)
pub fn body_in_range(b: &Battle, u: UId, keys: &[i32]) -> bool { b.collider_keys(u).iter().any(|k| keys.contains(k)) }
/// tier1.js giveSp(u, n, reason): no SP while a timed skill runs
pub fn give_sp(b: &mut Battle, u: UId, n: f64, reason: &str) -> f64 {
    match b.units[u].skill.as_ref() { None => return 0.0, Some(s) => if s.no_skill || (s.active && s.is_timed()) || !(n > 0.0) { return 0.0; } }
    b.skill_gain_sp(u, n, reason, false, false)
}
/// tier1.js onHitBy(battle, unit, fn, priority): 'hit' for damage dealt BY `unit` on an enemy
pub fn on_hit_by(b: &mut Battle, unit: UId, f: Rc<dyn Fn(&mut Battle, &mut Ctx)>, priority: f64) {
    b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.source == Some(unit) { if let Some(t) = c.target { if bt.units[t].side == Side::Enemy { f(bt, c); } } } }), priority, Owner::Unit(unit), false);
}
pub fn is_elite_enemy(b: &Battle, e: UId) -> bool { let x = &b.units[e]; x.side == Side::Enemy && (x.is_boss || matches!(&x.def, Def::Enemy(d) if d.rank == "ELITE" || d.rank == "BOSS")) }
pub fn tagged(d: &crate::sim::attack::DamageInfo, tag: &str) -> bool { d.tags.iter().any(|t| t == tag) }
/// tier1.js onHitOn(battle, unit, fn): 'hit' handler for damage dealt TO `unit`
pub fn on_hit_on(b: &mut Battle, unit: UId, f: Rc<dyn Fn(&mut Battle, &mut Ctx)>) {
    b.on("hit", Rc::new(move |bt: &mut Battle, c: &mut Ctx| { if c.target == Some(unit) { f(bt, c); } }), 0.0, Owner::Unit(unit), false);
}
/// lord.js installLordArtsAddition(battle, unit, scale): an arts ADDITION rider of atk × scale on every damage it deals
pub fn install_lord_arts_addition(b: &mut Battle, unit: UId, scale: f64) { install_lord_arts_addition_tags(b, unit, scale, &["module", "addition"]); }
pub fn install_lord_arts_addition_tags(b: &mut Battle, unit: UId, scale: f64, tags: &[&str]) {
    if !(scale > 0.0) { return; }
    let mut rider: Vec<String> = tags.iter().map(|t| t.to_string()).collect(); rider.push("lord:rider".into());
    b.on("damageCalculate", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.source != Some(unit) { return; }
        let t = match c.target { Some(t) => t, None => return };
        if !bt.units[t].alive || bt.units[t].side != Side::Enemy || !bt.has_hp(t) { return; }
        if c.info.as_ref().map(|d| d.borrow().tags.iter().any(|x| x == "lord:rider")).unwrap_or(false) { return; }
        let atk = bt.units[unit].s().atk;
        bt.deal_damage(Some(unit), t, crate::sim::attack::DmgOpts { amount: atk * scale, typ: "arts".into(), attack_type: Some("ADDITION".into()), apply_way: Some("NONE".into()),
            calculation: Some("precomputed".into()), tags: rider.clone(), ..Default::default() });
    }), 0.0, Owner::Unit(unit), false);
}

/// the kit of an operator by key, with the selected skill's spec (selectSkillSpec)
pub fn kit_for(b: &mut Battle, u: UId, key: &str) -> Kit {
    match key {
        "char_4179_monstr" => mon3tr::monstr(b, u),
        "char_003_kalts" => mon3tr::kalts(b, u),
        "char_4166_varkis" => varkis::kit(b, u),
        "char_328_cammou" => cammou::kit(b, u),
        "char_367_swllow" => swllow::kit(b, u),
        "char_185_frncat" => frncat::kit(b, u),
        "char_347_jaksel" => jaksel::kit(b, u),
        "char_193_frostl" => frostl::kit(b, u),
        "char_325_bison" => bison::kit(b, u),
        "chess_char_1_11_a" => chess1::skgoat(b, u),
        "chess_char_1_12_a" => chess1::estell(b, u),
        "chess_char_2_16_a" => chess1::whitew(b, u),
        "chess_char_2_17_a" => chess1::branch(b, u),
        "chess_char_3_21_a" => chess2::archet(b, u),
        "char_4027_heyak" => op1::heyak(b, u),
        "chess_char_6_20_a" => chess3::agoat2(b, u),
        "chess_char_3_13_a" => chess3::malist(b, u),
        "chess_char_6_16_a" => chess3::halo2(b, u),
        "chess_char_6_05_a" => chess3::pasngr(b, u),
        "char_4055_bgsnow" => op2::bgsnow(b, u),
        "char_4133_logos" => op2::logos(b, u),
        "chess_char_6_12_a" => op2::rosmon(b, u),
        "chess_char_4_24_a" => op2::billro(b, u),
        "chess_char_4_26_a" => chess3::bldsk(b, u),
        "char_4098_vvana" => op1::vvana(b, u),
        "char_180_amgoat" => op1::amgoat(b, u),
        "char_4046_ebnhlz" => op1::ebnhlz(b, u),
        "char_1027_greyy2" => op1::greyy2(b, u),
        "chess_char_3_19_a" => vigil::vigil(b, u),
        "chess_char_6_18_a" => whitw2::whitw2(b, u),
        "chess_char_6_06_a" => pepe::pepe(b, u),
        "char_4177_brigid" => brigid::brigid(b, u),
        "char_4226_veen" => veen::veen(b, u),
        "chess_char_5_21_a" => sntlla::sntlla(b, u),
        "char_4147_mitm" => mitm::mitm(b, u),
        "char_499_kaitou" => ver2::kaitou(b, u),
        "char_485_pallas" => ver2::pallas(b, u),
        "char_4047_pianst" => ver2::pianst(b, u),
        "char_355_ethan" => ver2::ethan(b, u),
        "char_492_quercu" => ver2::quercu(b, u),
        "char_4031_liesel" => ver2::liesel(b, u),
        "char_195_glassb" => ver2::glassb(b, u),
        "char_219_meteo" => ver2::meteo(b, u),
        "char_4041_chnut" => ver2::chnut(b, u),
        "char_4198_christ" => ver2::christ(b, u),
        "chess_char_4_20_a" => ver2::fartth(b, u),
        "char_293_thorns" => ver2::thorns(b, u),
        "char_135_halo" => ver2::halo(b, u),
        "char_194_leto" => ver2::leto(b, u),
        "chess_char_1_17_a" => ver2::indigo(b, u),
        "chess_char_6_07_a" => ver2::siege2(b, u),
        "chess_char_2_06_a" => ver2::papyrs(b, u),
        "chess_char_6_02_a" => sbell2::sbell2(b, u),
        "chess_char_3_11_a" => snhunt::snhunt(b, u),
        "chess_char_6_19_a" => blkkgt::blkkgt(b, u),
        "chess_char_5_11_a" => demkni::demkni(b, u),
        "char_1042_phatm2" => phatm2::phatm2(b, u),
        "char_4247_oxi" => oxi::oxi(b, u),
        "chess_char_1_13_a" => t1x::podego(b, u),
        "chess_char_1_19_a" => t1x::wildmn(b, u),
        "chess_char_2_07_a" => t1x::ghost(b, u),
        "chess_char_2_08_a" => t1x::bubble(b, u),
        "chess_char_4_11_a" => t1x::cathy(b, u),
        "chess_char_5_12_a" => t5x::dusk(b, u),
        "chess_char_5_06_a" => t5x::etlchi(b, u),
        "chess_char_5_05_a" => t5x::ulpia(b, u),
        "chess_char_5_07_a" => t5x::surtr(b, u),
        "char_1037_amiya3" => ver3::amiya3(b, u),
        "char_4165_ctrail" => ver3::ctrail(b, u),
        "char_346_aosta" => ver3::aosta(b, u),
        "char_4232_hbound" => ver3::hbound(b, u),
        "char_4203_kichi" => ver3::kichi(b, u),
        "char_1036_fang2" => ver3::fang2(b, u),
        "char_4169_caledo" => ver4::caledo(b, u),
        "char_4078_bdhkgt" => ver4::bdhkgt(b, u),
        "char_4204_mantra" => op3::mantra(b, u),
        "char_2025_shu" => op3::shu(b, u),
        "chess_char_2_12_a" => t4x::gravel(b, u),
        "chess_char_5_17_a" => t4x::f12yin(b, u),
        "chess_char_4_19_a" => t4x::flamtl(b, u),
        "chess_char_4_12_a" => t4x::glady(b, u),
        "char_1050_chen3" => chen3::chen3(b, u),
        "char_4152_morphs" => morphs::morphs(b, u),
        k => {
            if let Some(x) = batch_a::kit_for(b, u, k) { return x; }
            if let Some(x) = batch_b::kit_for(b, u, k) { return x; }
            if let Some(x) = batch_c::kit_for(b, u, k) { return x; }
            if let Some(x) = batch_d::kit_for(b, u, k) { return x; }
            todo!("operator kit {} (content/kits)", k)
        }
    }
}
