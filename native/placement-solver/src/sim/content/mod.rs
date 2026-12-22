//! server/sim/content/index.js: kits (by the JS-exported kitKey), the generic kit and the domain modules' installs
//! (tokens, devices, enemies, bosses, bonds, garrisons, items, bands, choices — in that order, after the extensions).
pub mod devices;
pub mod salt_cannon;
pub mod enemies;
pub mod ekits;
mod encounters;
pub(crate) use encounters::DIGEST;
pub mod tokens;
pub mod bonds;
pub mod misc;
pub mod garrisons;
pub mod items;
pub mod lethania;
pub mod trait_mods;
pub mod ids;
pub mod bosses;
pub mod regbosses;
pub mod kits;
pub mod generic;

use super::professions::{Heal, Profile};
use super::skills::{SkillFn, SkillSpec};
use super::unit::UId;
use super::Battle;
use std::rc::Rc;

pub const PLUGIN_TIMES_MAX: f64 = 100.0;

/// a kit trait / skill attack override: the profile fields it sets (Object.assign / effectiveProfile's p[k] = ov[k])
#[derive(Clone, Default)]
pub struct ProfileOv {
    pub dmg_type: Option<String>, pub atk_scale: Option<f64>, pub heal_scale: Option<f64>, pub splash_radius: Option<f64>, pub splash_scale: Option<f64>,
    pub hits: Option<f64>, pub projectile: Option<String>, pub max_targets: Option<f64>, pub attack: Option<String>, pub can_hit_fly: Option<bool>,
    pub all_in_range: Option<bool>, pub hit_all_blocked: Option<bool>, pub priority: Option<String>, pub no_attack: Option<bool>, pub heal: Option<Option<Heal>>,
    pub ground_only: Option<bool>, pub block_fly: Option<bool>, pub no_heal: Option<bool>, pub range_aoe: Option<bool>, pub tags: Option<Vec<String>>,
    pub dmg_mul: Option<f64>, pub on_hit: Option<SkillFn>, pub on_each_hit: Option<SkillFn>, pub hit_sleep: Option<bool>,
    /// a function-valued dmgMul / hitsFn (kit trait or skill attack: p.dmgMul = fn, p.hitsFn = fn)
    pub dmg_mul_fn: Option<super::professions::DmgMulFn>, pub hits_fn: Option<super::professions::HitsFn>,
    pub on_hit_status: Option<super::professions::OnHitStatus>,
    /// kit trait only: storeEnergy / onEachHit(b, u, victim, hc) / install / shockTimes (Object.assign onto the profile)
    pub store_energy: Option<super::professions::CanAttackFn>, pub trait_on_each_hit: Option<super::professions::EachHitFn>,
    pub install: Option<super::professions::UnitFn>, pub shock_times: Option<f64>,
    pub attack_range_radius: Option<f64>, pub strict_attack_range: Option<bool>,
    pub funnel_mul_fn: Option<super::professions::DmgMulFn>, pub funnel_body_hits: Option<f64>,
    pub chain: Option<super::professions::Chain>,
    pub boomerang_onward: Option<super::professions::BoomFn>,
    /// kit trait canAttack(battle, unit)
    pub can_attack: Option<super::professions::CanAttackFn>,
    /// kit trait afterHit(battle, unit, target, dealt, x, y)
    pub after_hit: Option<super::professions::AfterHitFn>,
    /// a kit that mutates its live `attack.noAttack` mid-skill (阿米娅(医疗) S2): read at every effectiveProfile
    pub no_attack_cell: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    /// kit trait hitDmgMul (砾: each of the 2 hits at 50 % 伤害倍率)
    pub hit_dmg_mul: Option<f64>,
    /// kit trait skipEnemy(e) (矩 / 嵯峨: never a 重伤 enemy; targeting.js canTargetEnemy with the unit's profile)
    pub skip_enemy: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>,
    /// healThrough(healer, ally): heals (and selects) that ally through its 禁疗
    pub heal_through: Option<Rc<dyn Fn(&Battle, UId, UId) -> bool>>,
    /// selfHealFilter(dmg) (reaper)
    pub self_heal_filter: Option<Rc<dyn Fn(&super::attack::DamageInfo) -> bool>>,
    /// kit trait noAttackUnlessSkill (安洁莉娜: no normal attack while the skill is off)
    pub no_attack_unless_skill: Option<bool>,
    /// kit trait dollHitsFly (风丸: the <替身> state targets flyers — targeting.js canTargetEnemy with Unit.trait.doll)
    pub doll_hits_fly: Option<bool>,
    /// kit trait dollNoAttack (归溟幽灵鲨: her <替身> makes no normal attack — installDollkeeper reads profile.dollNoAttack)
    pub doll_no_attack: Option<bool>,
}
impl ProfileOv {
    /// Object.assign(p, kitTrait)
    pub fn apply(&self, p: &mut Profile) {
        macro_rules! set { ($($f:ident),*) => { $( if let Some(v) = &self.$f { p.$f = v.clone().into(); } )* } }
        set!(dmg_type, attack, projectile);
        if let Some(v) = self.atk_scale { p.atk_scale = Some(v); }
        if let Some(v) = self.heal_scale { p.heal_scale = Some(v); }
        if let Some(v) = self.splash_radius { p.splash_radius = v; }
        if let Some(v) = self.splash_scale { p.splash_scale = v; }
        if let Some(v) = self.hits { p.hits = v; }
        if let Some(v) = self.hit_dmg_mul { p.hit_dmg_mul = Some(v); }
        if let Some(v) = self.max_targets { p.max_targets = v; }
        if let Some(v) = self.can_hit_fly { p.can_hit_fly = v; }
        if let Some(v) = self.all_in_range { p.all_in_range = v; }
        if let Some(v) = self.hit_all_blocked { p.hit_all_blocked = v; }
        if let Some(v) = &self.priority { p.priority = Some(v.clone()); }
        if let Some(v) = self.no_attack { p.no_attack = v; }
        if let Some(v) = self.no_attack_unless_skill { p.no_attack_unless_skill = v; }
        if let Some(c) = &self.no_attack_cell { p.no_attack = c.get(); }
        if let Some(v) = &self.heal { p.heal = v.clone(); }
        if let Some(v) = self.ground_only { p.ground_only = v; }
        if let Some(v) = self.block_fly { p.block_fly = v; }
        if let Some(v) = self.no_heal { p.no_heal = v; }
        if let Some(v) = self.range_aoe { p.range_aoe = v; }
        if let Some(v) = &self.tags { p.tags = v.clone(); }
        if let Some(v) = self.hit_sleep { p.hit_sleep = v; }
        if let Some(v) = self.doll_hits_fly { p.doll_hits_fly = v; }
        if let Some(v) = self.doll_no_attack { p.extra.insert("dollNoAttack".into(), v.into()); }
        // p.dmgMul is one JS field: a number or a function, the last assignment wins
        if let Some(n) = self.dmg_mul { p.dmg_mul_num = Some(n); p.dmg_mul = None; }
        if let Some(f) = &self.dmg_mul_fn { p.dmg_mul = Some(f.clone()); p.dmg_mul_num = None; }
        if let Some(f) = &self.hits_fn { p.hits_fn = Some(f.clone()); }
        if let Some(o) = &self.on_hit_status { p.on_hit_status = Some(o.clone()); }
        if let Some(f) = &self.store_energy { p.store_energy = Some(f.clone()); }
        if let Some(f) = &self.trait_on_each_hit { p.on_each_hit = Some(f.clone()); }
        if let Some(f) = &self.install { p.install = Some(f.clone()); p.install_tactician = false; }
        if let Some(f) = &self.boomerang_onward { p.boomerang_onward = Some(f.clone()); }
        if let Some(f) = &self.can_attack { p.can_attack = Some(f.clone()); }
        if let Some(f) = &self.after_hit { p.after_hit = Some(f.clone()); }
        if let Some(n) = self.shock_times { p.shock_times = Some(n); }
        if let Some(r) = self.attack_range_radius { p.attack_range_radius = Some(r); }
        if let Some(v) = self.strict_attack_range { p.strict_attack_range = v; }
        if let Some(f) = &self.funnel_mul_fn { p.funnel_mul = Some(f.clone()); }
        if let Some(n) = self.funnel_body_hits { p.funnel_body_hits = Some(n); }
        if let Some(c) = &self.chain { p.chain = Some(c.clone()); }
        if let Some(f) = &self.skip_enemy { p.skip_enemy = Some(f.clone()); }
        if let Some(f) = &self.heal_through { p.heal_through = Some(f.clone()); }
        if let Some(f) = &self.self_heal_filter { p.self_heal_filter = Some(f.clone()); }
        if self.on_hit.is_some() || self.on_each_hit.is_some() { todo!("kit trait with onHit / onEachHit"); }
    }
    /// effectiveProfile: `for (k in ov) { onHit → skillOnHit; onEachHit → skillOnEachHit; dmgMul (number) → skillDmgMul; else p[k] = ov[k] }`
    pub fn apply_skill(&self, p: &mut Profile) {
        let mut base = self.clone();
        base.on_hit = None; base.on_each_hit = None; base.dmg_mul = None;
        base.apply(p);
        if let Some(f) = &self.on_hit { p.skill_on_hit = Some(f.clone()); }
        if let Some(f) = &self.on_each_hit { p.skill_on_each_hit = Some(f.clone()); }
        if let Some(m) = self.dmg_mul { p.skill_dmg_mul = Some(m); }
    }
}

pub type InstallFn = Rc<dyn Fn(&mut Battle, UId)>;
/// a unit's kit ({ skill, skills, talents, install, trait }) with the selected skill spec already chosen (selectSkillSpec)
#[derive(Default, Clone)]
pub struct Kit { pub skill: Option<Rc<SkillSpec>>, pub talents: Vec<InstallFn>, pub install: Option<InstallFn>, pub trait_: Option<ProfileOv>, pub generic: bool, pub from_tokens: bool }

/// installContent(battle): the per-battle loadout view is the defs' own (simdata), then every ally's kit, then the domains
pub fn install_content(b: &mut Battle) {
    for i in 0..b.ally_units.len() { let u = b.ally_units[i]; if b.units[u].kit.is_none() { b.setup_unit(u); } }
    // installClosurDeckBuff (12-20), then installExtensions: no plugin extensions in the official build
    kits::batch_b::closur::install_deck_buff(b);
    for name in ["tokens", "devices", "enemies", "bosses", "bonds", "garrisons", "items", "bands", "choices"] {
        match name {
            "tokens" => tokens::install(b),
            "devices" => devices::install(b),
            "enemies" => enemies::install(b),
            "bosses" => bosses::install(b),
            "bonds" => bonds::install(b),
            "garrisons" => garrisons::install(b),
            "items" => items::install(b),
            "bands" => misc::bands_install(b),
            "choices" => misc::choices_install(b),
            _ => unreachable!(),
        }
    }
}

/// setupUnitKit(battle, unit, 'full')
pub fn setup_unit_kit(b: &mut Battle, u: UId) -> Kit {
    let def = b.units[u].def.op_rc();
    match b.units[u].kind {
        super::unit::Kind::Token => {
            let has_kit = b.data.raw.get("game").and_then(|g| g.get("tokenKitIds")).and_then(|x| x.as_array()).map(|a| a.iter().any(|x| x.as_str() == Some(def.id.as_str()))).unwrap_or(true);
            if has_kit { let mut k = tokens::token_kit(b, u); k.from_tokens = true; return k; }
            // def.skill ? genericKit(bb, raw, def) : {}
            if def.skill.is_some() { return generic::generic_kit(b, u); }
            return Kit::default();
        }
        super::unit::Kind::Op => {}
        _ => return Kit::default(),
    }
    let key = def.v.get("kitKey").and_then(|x| x.as_str()).map(|s| s.to_string());
    match key {
        Some(k) => {
            let kit = kits::kit_for(b, u, &k);
            // selectSkillSpec: a selected skill that is neither a `skills` entry nor the default one runs the generic
            // spec, its generic install (counter damage) chained after the kit's own
            let src_generic = def.v.get("skillSource").and_then(|x| x.as_str()) == Some("generic");
            if src_generic && !generic::skill_is_default(&def) { generic::with_generic_skill(b, u, kit) } else { kit }
        }
        // no kit of its own: fallbackKit (the generic kit; a stand-in / 自选 piece also its exact stat talents)
        None => generic::fallback_kit(b, u),
    }
}
