//! server/sim/professions.js: PROFESSION_DEFAULTS → SUB[subProfessionId] → TUNE (trait blackboard) → data fields →
//! kit trait overrides = the attack profile of a unit. Function-valued fields are Rc closures; tunables without a
//! typed field live in `extra`.
use super::defs::Bb;
use super::unit::{UId, BuffSpec};
use super::Battle;
use serde_json::{Map, Value};
use std::rc::Rc;

#[derive(Clone, Debug, Default)]
pub struct Chain { pub count: f64, pub falloff: f64, pub radius: f64, pub sluggish: f64 }
#[derive(Clone, Debug, Default)]
pub struct Heal { pub mode: String, pub count: f64, pub falloff: Option<f64>, pub far_mul: Option<f64>, pub near_dist: Option<f64>, pub element_heal_ratio: Option<f64>, pub hp_at_most: f64 }
#[derive(Clone, Debug)]
pub struct OnHitStatus { pub key: String, pub duration: f64, pub value: Option<f64> }

pub type DmgMulFn = Rc<dyn Fn(&mut Battle, UId, UId) -> f64>;
pub type UnitFn = Rc<dyn Fn(&mut Battle, UId)>;
pub type CanAttackFn = Rc<dyn Fn(&mut Battle, UId) -> bool>;
pub type AfterHitFn = Rc<dyn Fn(&mut Battle, UId, Option<UId>, f64, f64, f64)>;
/// profile onEachHit(b, u, victim, hc)
pub type EachHitFn = Rc<dyn Fn(&mut Battle, UId, UId, &EachHit)>;
#[derive(Clone, Debug)]
pub struct EachHit { pub dealt: f64, pub kind: &'static str, pub main: Option<UId>, pub attack_id: u64, pub is_skill: bool }
/// ai.js throwBoomerang ctx for boomerangOnward
pub struct BoomCtx { pub unit: UId, pub target: Option<UId>, pub x: f64, pub y: f64, pub attack_id: u64, pub is_skill: bool,
    pub home: Rc<dyn Fn(&Battle) -> bool>, pub come_back: Rc<dyn Fn(&mut Battle, f64, f64)>, pub hit: Rc<dyn Fn(&mut Battle, Option<UId>, f64, f64)>, pub profile: Rc<Profile> }
pub type BoomFn = Rc<dyn Fn(&mut Battle, &BoomCtx)>;
/// hitsFn(battle, unit, info) → n
pub type HitsFn = Rc<dyn Fn(&mut Battle, UId, &super::ai::HitInfo) -> f64>;

#[derive(Clone, Default)]
pub struct Profile {
    /// identity of the JS profile object: an in-place edit (unit.profile.x = …) keeps it, a reassignment
    /// (unit.profile = { ...unit.profile, … }) takes a new one (new_pid) — an in-flight projectile reads the unit's
    /// current profile while the ids match
    pub pid: u64,
    pub sub: Option<String>, pub attack: String, pub dmg_type: String, pub projectile: String, pub boomerang: bool, pub can_hit_fly: bool,
    pub max_targets: f64, pub hit_all_blocked: bool, pub all_in_range: bool, pub splash_radius: f64, pub splash_scale: f64,
    pub splash_others_only: bool, pub ground_only: bool, pub hits: f64, pub chain: Option<Chain>, pub heal: Option<Heal>,
    pub priority: Option<String>, pub no_attack: bool, pub no_attack_unless_skill: bool, pub no_heal: bool, pub block_fly: bool,
    pub on_hit_status: Option<OnHitStatus>, pub range_aoe: bool, pub fortress: bool, pub fortress_melee_splash: bool,
    pub strict_attack_range: bool, pub attack_range_radius: Option<f64>, pub range_tiles: bool, pub hit_sleep: bool,
    pub doll_hits_fly: bool, pub splash_hits_fly: bool, pub tags: Vec<String>, pub atk_scale: Option<f64>, pub heal_scale: Option<f64>,
    pub hit_dmg_mul: Option<f64>, pub funnel_body_hits: Option<f64>,
    pub dmg_mul: Option<DmgMulFn>, pub dmg_mul_num: Option<f64>, pub funnel_mul: Option<DmgMulFn>, pub can_attack: Option<CanAttackFn>,
    pub after_attack: Option<UnitFn>, pub after_hit: Option<AfterHitFn>, pub install: Option<UnitFn>, pub heal_through: Option<Rc<dyn Fn(&Battle, UId, UId) -> bool>>,
    /// selfHealFilter(dmg): the reaper output heals only on the instances it accepts (隐德来希: no BUFF damage)
    pub self_heal_filter: Option<Rc<dyn Fn(&super::attack::DamageInfo) -> bool>>,
    pub store_energy: Option<CanAttackFn>, pub release_energy: Option<Rc<dyn Fn(&mut Battle, UId) -> f64>>,
    pub skip_enemy: Option<Rc<dyn Fn(&mut Battle, UId) -> bool>>,
    pub hits_fn: Option<HitsFn>, pub fly_scale: Option<f64>, pub funnel: Option<(f64, f64, f64)>, pub ranged_scale: Option<f64>,
    pub on_each_hit: Option<EachHitFn>, pub store_max: Option<f64>, pub shock_times: Option<f64>, pub shock_scale: Option<f64>,
    pub guard_def: Option<f64>, pub guard_res: Option<f64>,
    /// tactician: TUNE reinforceScale; whether `install` is still the engine's installTactician
    pub reinforce_scale: Option<f64>, pub install_tactician: bool,
    /// a skill attack's boomerangOnward(ctx): takes the boomerang flight over after its first hit
    pub boomerang_onward: Option<BoomFn>,
    /// instructor TUNE unblockedScale; stalker TUNE dodge
    pub unblocked_scale: Option<f64>, pub dodge: Option<f64>,
    /// hunter TUNE ammoMax / ammoScale
    pub ammo_max: Option<f64>, pub ammo_scale: Option<f64>,
    // effectiveProfile (skill overrides)
    pub is_skill: bool, pub skill_dmg_mul: Option<f64>, pub skill_on_hit: Option<super::skills::SkillHitFn>, pub skill_on_each_hit: Option<super::skills::SkillHitFn>,
    pub fortress_melee: bool,
    pub tb: Bb, pub extra: Map<String, Value>,
}
impl Profile {
    pub fn rule(&self) -> super::queries::TargetRule {
        super::queries::TargetRule { hit_sleep: self.hit_sleep, can_hit_fly: self.can_hit_fly, doll_hits_fly: self.doll_hits_fly, ground_only: self.ground_only }
    }
}

fn num(v: Option<&Value>, d: f64) -> f64 { v.and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(d) }

/// SUB.funnel.funnelMul: the drone ramp on the same target, reset on a new one
fn funnel_mul(b: &mut Battle, u: UId, t: UId) -> f64 {
    let (init, delta, max) = b.units[u].profile.as_ref().and_then(|p| p.funnel).unwrap_or((0.2, 0.15, 1.1));
    let tid = b.units[t].id;
    let un = &mut b.units[u];
    if un.funnel_target == Some(tid) { un.funnel_scale = Some(crate::jsmath::min(max, un.funnel_scale.unwrap_or(init) + delta)); }
    else { un.funnel_target = Some(tid); un.funnel_scale = Some(init); }
    un.funnel_scale.unwrap()
}
/// installFunnel: a redeploy (not a free move) resets the ramp
fn install_funnel(b: &mut Battle, u: UId) {
    fn reset(b: &mut Battle, u: UId) { let init = b.units[u].profile.as_ref().and_then(|p| p.funnel).map(|f| f.0).unwrap_or(0.2); b.units[u].funnel_target = None; b.units[u].funnel_scale = Some(init); if let Some(m) = b.units[u].funnel_map.as_mut() { m.clear(); } }
    reset(b, u);
    // (ctx.move — battle/tiles.js moveRedeploy — is not ported: every deploy resets)
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { reset(bt, u); } }), 0.0, super::hooks::Owner::Unit(u), false);
}



/// installTactician: the engine's generic 援军 (token_tactician_reinforce, an inline def) on a tactical point
fn install_tactician(b: &mut Battle, u: UId) {
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
        if c.unit != Some(u) { return; }
        if !bt.units[u].alive || !bt.units[u].deployed { return; }
        if let Some(r) = bt.units[u].reinforcement { if bt.units[r].alive { return; } }
        let tile = match bt.find_tactical_point(u) { Some(t) => t, None => return };
        let base = bt.units[u].base.clone();
        let inline = serde_json::json!({ "name": "援军", "stats": { "maxHp": base.max_hp * 0.7, "atk": base.atk * 0.5, "def": base.def, "magicResistance": 0,
            "blockCnt": 1, "baseAttackTime": 1.2, "attackSpeed": 100, "respawnTime": 999, "cost": 0 }, "rangeGrid": [[0, 0]], "dmgType": "phys", "attackKind": "melee", "profession": "TOKEN" });
        let def = Rc::new(super::summons::normalize_inline_token("token_tactician_reinforce", &inline));
        let r = bt.spawn_token_with(u, "token_tactician_reinforce", tile.0, tile.1, super::summons::SpawnOpts { def: Some(def), ..Default::default() });
        bt.units[u].reinforcement = r;
    }), 0.0, super::hooks::Owner::Unit(u), false);
}

/// resolveProfile(def, kitTrait)
static PROFILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// a fresh profile identity (Profile.pid)
pub fn new_pid() -> u64 { PROFILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
pub fn resolve_profile(b: &mut Battle, u: UId, kit_trait: Option<&super::content::ProfileOv>) -> Profile {
    let def = b.units[u].def.op_rc();
    let tb = def.trait_bb.clone();
    // PROFESSION_DEFAULTS
    let mut p = Profile { sub: def.sub_prof.clone(), attack: "melee".into(), dmg_type: "phys".into(), projectile: "none".into(), max_targets: 1.0,
        splash_scale: 1.0, hits: 1.0, tb: tb.clone(), ..Default::default() };
    match def.profession.as_str() {
        "SNIPER" => { p.attack = "ranged".into(); p.dmg_type = "phys".into(); p.projectile = "arrow".into(); p.can_hit_fly = true; }
        "CASTER" | "SUPPORT" => { p.attack = "ranged".into(); p.dmg_type = "arts".into(); p.projectile = "bolt".into(); p.can_hit_fly = true; }
        "MEDIC" => { p.attack = "ranged".into(); p.dmg_type = "heal".into(); p.projectile = "orb".into(); p.can_hit_fly = true; p.heal = Some(Heal { mode: "single".into(), ..Default::default() }); }
        _ => {}
    }
    // SUB
    match def.sub_prof.as_deref().unwrap_or("") {
        "centurion" | "crusher" | "pusher" => p.hit_all_blocked = true,
        "closerange" | "primcaster" | "corecaster" | "ritualist" | "summoner" | "protector" | "guardian" | "primprotector"
            | "duelist" | "fearless" | "fighter" | "pioneer" | "counsellor" | "executor" | "" => {}
        "longrange" => p.priority = Some("lowDef".into()),
        "splashcaster" => {
            p.splash_radius = 1.1;
            // TUNE: PRTS 溅射半径一览 特殊: 格雷伊 1.0
            let cid = def.char_id.clone().or(def.raw.get("charId").and_then(|x| x.as_str()).map(|s| s.to_string()));
            if let Some(r) = super::content::ids::SPLASH_RADIUS_BY_CHAR.iter().find(|x| Some(x.0) == cid.as_deref()) { p.splash_radius = r.1; }
        }
        "underminer" => {
            // TUNE: tb.atk + tb.duration → onHitStatus weaken
            if tb.get("atk").map(|x| !x.is_null()).unwrap_or(false) && tb.get("duration").map(|x| !x.is_null()).unwrap_or(false) {
                p.on_hit_status = Some(OnHitStatus { key: "weaken".into(), duration: num(tb.get("duration"), 2.0), value: Some(num(tb.get("atk"), 0.1).abs()) });
            }
        }
        "blastcaster" => p.range_aoe = true,
        "physician" => p.heal = Some(Heal { mode: "single".into(), ..Default::default() }),
        // SUB librator { noAttackUnlessSkill, install: installLibrator } + TUNE rampMax / rampTime / rampInit
        "librator" => {
            p.no_attack_unless_skill = true;
            p.install = Some(Rc::new(install_librator));
            p.extra.insert("rampMax".into(), num(tb.get("atk"), 2.0).into());
            p.extra.insert("rampTime".into(), num(tb.get("max_stack_cnt"), 40.0).into());
            p.extra.insert("rampInit".into(), num(tb.get("init_atk"), 0.0).into());
        }
        // SUB healer { heal: { mode: 'single', farMul: 0.8, nearDist: 2 } } + TUNE farMul = tb.heal_scale ?? 0.8
        "healer" => p.heal = Some(Heal { mode: "single".into(), far_mul: Some(num(tb.get("heal_scale"), 0.8)), near_dist: Some(2.0), ..Default::default() }),
        "sword" | "swordmaster" => p.hits = 2.0,
        "artsfghter" => p.dmg_type = "arts".into(),
        "agent" | "hookmaster" => p.can_hit_fly = true,
        "unyield" => p.no_heal = true,
        // P({ heal: { mode: 'multi', count: 3 } }) + TUNE.ringhealer (count 3 either way)
        "ringhealer" => p.heal = Some(Heal { mode: "multi".into(), count: 3.0, ..Default::default() }),
        // P({ install: installDollkeeper }) + TUNE.dollkeeper dollDuration = tb.duration ?? 20
        "dollkeeper" => { p.install = Some(Rc::new(install_dollkeeper)); p.extra.insert("dollDuration".into(), num(tb.get("duration"), 20.0).into()); }
        // P({ noAttack, dmgType: 'heal', heal: null, install: installBard }) + TUNE.bard auraRatio = tb['attack@atk_to_hp_recovery_ratio'] ?? 0.1
        "bard" => {
            p.no_attack = true; p.dmg_type = "heal".into(); p.heal = None; p.install = Some(Rc::new(install_bard));
            p.extra.insert("auraRatio".into(), num(tb.get("attack@atk_to_hp_recovery_ratio"), 0.1).into());
        }
        // P({ noHeal, install: installMushaHeal }) + TUNE.musha selfHeal = tb.value ?? 50
        "musha" => { p.no_heal = true; p.install = Some(Rc::new(install_musha_heal)); p.extra.insert("selfHeal".into(), num(tb.get("value"), 50.0).into()); }
        "shotprotector" => { p.attack = "ranged".into(); p.can_hit_fly = true; p.projectile = "arrow".into(); }
        "craftsman" => { p.attack = "melee".into(); p.dmg_type = "phys".into(); p.projectile = "none".into(); p.can_hit_fly = false; }
        "alchemist" => { p.attack = "ranged".into(); p.can_hit_fly = true; p.projectile = "lob".into(); }
        "traper" => { p.attack = "ranged".into(); p.can_hit_fly = false; p.projectile = "none".into(); }
        "bombarder" => {
            p.splash_radius = 0.9; p.projectile = "bomb".into(); p.ground_only = true; p.can_hit_fly = false;
            p.after_hit = Some(Rc::new(|b: &mut Battle, u: UId, _t: Option<UId>, _dealt: f64, x: f64, y: f64| {
                let st = b.units[u].profile.as_ref().and_then(|p| p.shock_times).unwrap_or(2.0);
                let n = crate::jsmath::max(1.0, st - 1.0) as usize;
                for i in 1..=n {
                    b.after(0.3 * i as f64, Rc::new(move |bt: &mut Battle, _s| {
                        let r = bt.units[u].profile.as_ref().map(|p| p.splash_radius).filter(|r| *r != 0.0).unwrap_or(1.0);
                        for e in bt.foes_in_radius(x, y, r, true) {
                            if bt.units[e].is_flying() { continue; }
                            let sc = bt.units[u].profile.as_ref().and_then(|p| p.shock_scale).unwrap_or(0.5);
                            let atk = bt.units[u].s().atk;
                            bt.deal_damage(Some(u), e, crate::sim::attack::DmgOpts { amount: atk * sc, typ: "phys".into(), is_splash: true, tags: vec!["aftershock".into()], ..Default::default() });
                        }
                    }), super::hooks::Owner::None, false);
                }
            }));
            p.shock_scale = Some(num(tb.get("attack@append_atk_scale"), 0.5)); p.shock_times = Some(num(tb.get("attack@times"), 2.0));
        }
        "mystic" => {
            p.install = Some(Rc::new(|b: &mut Battle, u: UId| {
                b.units[u].trait_stored = 0.0;
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { bt.units[u].trait_stored = 0.0; } }), 0.0, super::hooks::Owner::Unit(u), false);
            }));
            p.store_energy = Some(Rc::new(|b: &mut Battle, u: UId| {
                let n = b.units[u].trait_stored;
                if n >= b.units[u].profile.as_ref().and_then(|p| p.store_max).unwrap_or(3.0) { return false; }
                b.units[u].trait_stored = n + 1.0; true
            }));
            p.release_energy = Some(Rc::new(|b: &mut Battle, u: UId| { let n = b.units[u].trait_stored; b.units[u].trait_stored = 0.0; n }));
            p.hits_fn = Some(Rc::new(|_b: &mut Battle, _u: UId, info: &super::ai::HitInfo| 1.0 + info.energy));
            p.store_max = Some(num(tb.get("times"), 3.0));
        }
        "wandermedic" => p.heal = Some(Heal { mode: "single".into(), element_heal_ratio: Some(num(tb.get("ep_heal_ratio"), 0.5)), ..Default::default() }),
        "chain" => {
            let mut o = Chain { count: 3.0, falloff: 0.15, radius: 1.7, sluggish: 0.5 };
            let txt = def.trait_text.clone();
            let jumped = crate::sim::content::kits::text_count(&txt, "在", "个敌人间跳跃", 0.0);
            if jumped.is_finite() && jumped > 0.0 { o.count = jumped; }
            let pct = crate::sim::content::kits::text_finite(&txt, "伤害降低", "%", f64::NAN);
            if pct.is_finite() { o.falloff = pct / 100.0; }
            if tb.get("attack@max_target").map(|x| !x.is_null()).unwrap_or(false) { o.count = num(tb.get("attack@max_target"), o.count); }
            if tb.get("attack@sluggish").map(|x| !x.is_null()).unwrap_or(false) { o.sluggish = num(tb.get("attack@sluggish"), o.sluggish); }
            if tb.get("attack@chain.atk_scale").map(|x| !x.is_null()).unwrap_or(false) { o.falloff = 1.0 - num(tb.get("attack@chain.atk_scale"), 1.0 - o.falloff); }
            p.chain = Some(o);
        }
        "phalanx" => {
            p.no_attack_unless_skill = true; p.range_aoe = true;
            p.install = Some(Rc::new(|b: &mut Battle, u: UId| {
                let apply = Rc::new(move |bt: &mut Battle| {
                    if bt.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false) { bt.remove_buff_key(u, "trait:phalanxGuard"); }
                    else { let (gd, gr) = bt.units[u].profile.as_ref().map(|p| (p.guard_def.unwrap_or(2.0), p.guard_res.unwrap_or(20.0))).unwrap_or((2.0, 20.0));
                        let mut bs = super::unit::BuffSpec::new("trait:phalanxGuard"); bs.mods = Some(vec![("defPct".into(), gd), ("resFlat".into(), gr)]); bt.add_buff(u, bs); }
                });
                for ev in ["deploy", "skillStart", "skillEnd"] { let a = apply.clone(); b.on(ev, Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { a(bt); } }), 0.0, super::hooks::Owner::Unit(u), false); }
            }));
            p.guard_def = Some(num(tb.get("def"), 2.0)); p.guard_res = Some(num(tb.get("magic_resistance"), 20.0));
        }
        "slower" => p.on_hit_status = Some(OnHitStatus { key: "sluggish".into(), duration: num(tb.get("sluggish"), 0.8), value: None }),
        "lord" => {
            p.can_hit_fly = true;
            p.dmg_mul = Some(Rc::new(|b: &mut Battle, u: UId, t: UId| {
                if b.units[t].blocked_by == Some(u) { return 1.0; }
                let (r, c, d) = (b.units[u].tile_r, b.units[u].tile_c, b.units[u].dir);
                let (fr, fc) = crate::game::front_of(r, c, d);
                if b.body_in_range_tile(t, r, c) || b.body_in_range_tile(t, fr, fc) { 1.0 } else { b.units[u].profile.as_ref().and_then(|p| p.ranged_scale).unwrap_or(0.8) }
            }));
            p.ranged_scale = Some(num(tb.get("atk_scale"), 0.8));
        }
        "fastshot" => {
            p.priority = Some("fly".into());
            p.dmg_mul = Some(Rc::new(|b: &mut Battle, u: UId, t: UId| if b.units[t].is_flying() { b.units[u].profile.as_ref().and_then(|p| p.fly_scale).unwrap_or(1.0) } else { 1.0 }));
            p.fly_scale = Some(num(tb.get("atk_scale"), 1.0));
        }
        "funnel" => {
            p.projectile = "drone".into();
            p.install = Some(Rc::new(install_funnel));
            p.funnel_mul = Some(Rc::new(funnel_mul));
            p.funnel = Some((num(tb.get("init_atk_scale"), 0.2), num(tb.get("delta_atk_scale"), 0.15), num(tb.get("max_atk_scale"), 1.1)));
        }
        "loopshooter" => {
            p.projectile = "boomerang".into(); p.boomerang = true;
            // installLoopshooter: a (re)deployed thrower holds a fresh boomerang
            p.install = Some(Rc::new(|b: &mut Battle, u: UId| {
                b.units[u].boomerangs_out = 0.0;
                b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { bt.units[u].boomerangs_out = 0.0; } }), 0.0, super::hooks::Owner::Unit(u), false);
            }));
            p.can_attack = Some(Rc::new(|b: &mut Battle, u: UId| !(b.units[u].boomerangs_out > 0.0)));
        }
        "instructor" => {
            p.dmg_mul = Some(Rc::new(|b: &mut Battle, u: UId, t: UId| if b.units[t].blocked_by == Some(u) { 1.0 } else { b.units[u].profile.as_ref().and_then(|p| p.unblocked_scale).unwrap_or(1.2) }));
            p.unblocked_scale = Some(num(tb.get("atk_scale"), 1.2));
        }
        "hunter" => {
            p.ammo_max = Some(num(tb.get("value"), 8.0)); p.ammo_scale = Some(num(tb.get("atk_scale"), 1.2));
            p.install = Some(Rc::new(install_hunter));
            p.can_attack = Some(Rc::new(|b: &mut Battle, u: UId| b.units[u].trait_ammo.unwrap_or(8.0) > 0.0));
            p.dmg_mul = Some(Rc::new(|b: &mut Battle, u: UId, _t: UId| b.units[u].profile.as_ref().and_then(|p| p.ammo_scale).unwrap_or(1.2)));
            p.after_attack = Some(Rc::new(|b: &mut Battle, u: UId| { b.units[u].trait_ammo = Some(crate::jsmath::max(0.0, b.units[u].trait_ammo.unwrap_or(8.0) - 1.0)); }));
        }
        "stalker" => {
            p.all_in_range = true;
            p.install = Some(Rc::new(|b: &mut Battle, u: UId| {
                let d = b.units[u].profile.as_ref().and_then(|p| p.dodge).unwrap_or(0.5);
                // The V3_1_1 stalker keyframes already carry tauntLevel -1.
                // Keep the fallback for older definitions without that base stat.
                let mut mods = vec![("dodgePhys".into(), d), ("dodgeArts".into(), d)];
                if !crate::realfix::on(crate::realfix::STALKERTAUNT) || b.units[u].base.taunt_level != -1.0 {
                    mods.push(("taunt".into(), -1.0));
                }
                let mut bs = BuffSpec::new("trait:stalker"); bs.mods = Some(mods); bs.persist = true; bs.allow_dead = true;
                b.add_buff(u, bs);
            }));
            p.dodge = Some(num(tb.get("prob"), 0.5));
        }
        "aoesniper" => { p.splash_radius = 1.1; p.projectile = "bomb".into(); }
        "chainhealer" => {
            let mut o = Heal { mode: "chain".into(), count: 3.0, falloff: Some(0.25), ..Default::default() };
            // TUNE.chainhealer
            let tr = def.trait_text.clone();
            let jumped = super::content::kits::text_finite(&tr, "在", "个友方单位间跳跃", f64::NAN);
            if jumped.is_finite() && jumped > 0.0 { o.count = jumped.min(64.0); }
            let pct = super::content::kits::text_finite(&tr, "治疗量降低", "%", f64::NAN);
            if pct.is_finite() { o.falloff = Some(pct / 100.0); }
            if tb.get("attack@chain.max_target").map(|x| !x.is_null()).unwrap_or(false) { o.count = num(tb.get("attack@chain.max_target"), o.count); }
            if tb.get("attack@chain.atk_scale").map(|x| !x.is_null()).unwrap_or(false) { o.falloff = Some(1.0 - num(tb.get("attack@chain.atk_scale"), 1.0 - o.falloff.unwrap_or(0.25))); }
            p.heal = Some(o);
        }
        "hammer" => {
            p.splash_radius = 1.0; p.splash_scale = 0.5; p.splash_others_only = true;
            // TUNE.hammer
            p.splash_scale = num(tb.get("attack@atk_scale_2"), 0.5); p.splash_radius = num(tb.get("attack@ability_range_radius"), 1.0);
        }
        "incantationmedic" => {
            // P({ dmgType: 'arts', projectile: 'bolt', heal: null, install: installIncantation }) + TUNE healRatio = tb.scale ?? 0.5:
            // every damage it deals to an enemy heals the lowest-HP injured ally in range by healRatio × the damage
            // (DamageInfo.traitAlly: no ported content names one)
            p.dmg_type = "arts".into(); p.projectile = "bolt".into(); p.heal = None;
            let ratio = num(tb.get("scale"), 0.5);
            p.install = Some(Rc::new(move |b: &mut Battle, u: UId| {
                b.on("damageApplied", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
                    if c.source != Some(u) || !bt.units[u].alive { return; }
                    let t = match c.target { Some(t) if bt.units[t].side == crate::sim::Side::Enemy => t, _ => return };
                    let _ = t;
                    let keys = bt.units[u].range_keys.clone();
                    let ally = bt.injured_allies_in_keys(&keys, u, false).first().copied();
                    if let Some(a) = ally { bt.heal(u, a, c.amount * ratio, super::attack::HealOpts::default()); }
                }), 0.0, super::hooks::Owner::Unit(u), false);
            }));
        }
        "reaperrange" => {
            // P({ allInRange, dmgMul }) + TUNE frontScale = tb.atk_scale ?? 1.5, frontGrid = def.raw.trait.rangeGrid: ×frontScale
            // on a target in the trait grid (its body), else on the unit's own line at or ahead of it (onFrontLine)
            p.all_in_range = true;
            let fs = num(tb.get("atk_scale"), 1.5);
            let fg: Option<Vec<(f64, f64)>> = def.raw.get("trait").and_then(|t| t.get("rangeGrid")).and_then(|g| g.as_array()).map(|a| a.iter().map(|x| (x[0].as_f64().unwrap_or(0.0), x[1].as_f64().unwrap_or(0.0))).collect());
            p.dmg_mul = Some(Rc::new(move |b: &mut Battle, u: UId, t: UId| {
                let (tr, tc, dir) = (b.units[u].tile_r, b.units[u].tile_c, b.units[u].dir);
                let front = match &fg {
                    Some(g) => { let keys = super::queries::absolute_range_keys(g, tr, tc, dir, 0.0); super::content::kits::body_in_range(b, t, &keys) }
                    None => {
                        let (fr, fc) = dir.vec();
                        let lateral = |r: i32, c: i32| super::summons::local_order(r - tr, c - tc, dir).0;
                        if b.units[t].hit_area.is_none() {
                            lateral(crate::jsmath::round(b.units[t].y) as i32, crate::jsmath::round(b.units[t].x) as i32) == 0
                                && (b.units[t].x - b.units[u].x) * fc as f64 + (b.units[t].y - b.units[u].y) * fr as f64 >= 0.0
                        } else {
                            super::body::body_keys(&b.units[t]).into_iter().any(|k| { let (r, c) = (k / super::COLS, k % super::COLS); lateral(r, c) == 0 && ((c - tc) * fc + (r - tr) * fr) >= 0 })
                        }
                    }
                };
                if front { fs } else { 1.0 }
            }));
        }
        "skywalker" => {
            // P({ canHitFly, blockFly, install: installSkywalker }): a persistent 'trait:skywalker' blockFly flag
            p.can_hit_fly = true; p.block_fly = true;
            p.install = Some(Rc::new(|b: &mut Battle, u: UId| {
                let mut bs = BuffSpec::new("trait:skywalker"); bs.flags = Some(crate::sim::unit::Flags::of(&["blockFly"])); bs.persist = true; bs.allow_dead = true;
                b.add_buff(u, bs);
            }));
        }
        "charger" => {
            // installCharger + TUNE.charger: dpOnKill = tb.cost ?? 1, +DP to the owner on each enemy it kills
            let v = num(tb.get("cost"), 1.0);
            p.install = Some(Rc::new(move |b: &mut Battle, u: UId| {
                b.on("kill", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
                    if c.killer == Some(u) && c.victim.map(|w| bt.units[w].side == crate::sim::Side::Enemy).unwrap_or(false) { let o = bt.units[u].owner_id.clone(); bt.add_dp(o.as_deref(), v); }
                }), 0.0, super::hooks::Owner::Unit(u), false);
            }));
        }
        "tactician" => {
            p.install = Some(Rc::new(install_tactician)); p.install_tactician = true;
            p.dmg_mul = Some(Rc::new(|b: &mut Battle, u: UId, t: UId| {
                let r = b.units[u].reinforcement;
                if r.is_some() && b.units[t].blocked_by == r { b.units[u].profile.as_ref().and_then(|p| p.reinforce_scale).unwrap_or(1.5) } else { 1.0 }
            }));
            // TUNE.tactician: reinforceScale = tb.atk_scale ?? 1.5
            p.reinforce_scale = Some(num(tb.get("atk_scale"), 1.5));
        }
        "reaper" => {
            // P({ noHeal, allInRange, install: installReaperHeal }) + TUNE selfHeal = tb.value ?? 50
            p.no_heal = true; p.all_in_range = true;
            p.extra.insert("selfHeal".into(), num(tb.get("value"), 50.0).into());
            p.install = Some(Rc::new(install_reaper_heal));
        }
        "merchant" => {
            // P({ install: installMerchant }) + TUNE merchantInterval = tb.interval ?? 3, merchantCost = |tb.cost ?? −3|
            p.extra.insert("merchantInterval".into(), num(tb.get("interval"), 3.0).into());
            p.extra.insert("merchantCost".into(), num(tb.get("cost"), -3.0).abs().into());
            p.install = Some(Rc::new(install_merchant));
        }
        // a sub the JS SUB table does not list (token subs like notchar1): `SUB[sub]` is undefined → nothing
        s if !super::content::ids::is_js_sub(b, s) => {}
        s => todo!("SUB profile {} (professions.js)", s),
    }
    // (TUNE of the subs handled above: splashcaster, underminer; every other TUNE sub is a todo in the match)
    // data-provided fields
    let ak = def.attack_kind.as_ref().map(|s| s.to_lowercase());
    if let Some(dt) = &def.dmg_type { p.dmg_type = dt.clone(); }
    match ak.as_deref() {
        Some("ranged") | Some("melee") => {
            p.attack = ak.clone().unwrap();
            if let Some(pr) = &def.projectile { p.projectile = pr.clone(); }
            if !def.can_hit_fly.is_null() { p.can_hit_fly = crate::jsv::truthy(Some(&def.can_hit_fly)); } else { p.can_hit_fly = p.attack == "ranged" || p.can_hit_fly; }
        }
        Some("heal") => { p.attack = "ranged".into(); p.dmg_type = "heal".into(); }
        Some("none") => { if !p.no_attack && !p.no_attack_unless_skill { p.no_attack_unless_skill = true; } }
        _ => {}
    }
    if let Some(tp) = def.target_priority.as_str() {
        p.priority = Some(match tp { "FLY_FIRST" | "fly" => "fly", "LOW_DEF" | "lowDef" | "lowestDef" => "lowDef", "RANGED" | "ranged" => "ranged", o => o }.to_string());
    }
    if let Some(sr) = def.splash_radius.as_f64() { if sr > 0.0 { p.splash_radius = sr; } }
    if p.boomerang && p.attack == "ranged" { p.projectile = "boomerang".into(); }
    if def.typ == "token" {
        if p.dmg_type == "heal" && p.heal.is_none() { p.heal = Some(Heal { mode: "single".into(), ..Default::default() }); }
        if def.stats.atk <= 0.0 { p.no_attack = true; }
    }
    if p.dmg_type == "heal" && p.heal.is_none() && !p.no_attack { p.heal = Some(Heal { mode: "single".into(), ..Default::default() }); }
    if p.dmg_type != "heal" && p.heal.is_some() { p.heal = None; }
    if p.dmg_type == "none" { p.no_attack = true; }
    if p.fortress || p.ground_only { p.can_hit_fly = false; p.ground_only = true; }
    if let Some(kt) = kit_trait { kt.apply(&mut p); }
    if p.range_aoe { p.all_in_range = true; if p.attack == "ranged" { p.projectile = "beam".into(); } }
    let _ = (num, &tb);
    p
}

/// unit.trait.ramp (解放者 ATK ramp; kept in unit.mem)
pub fn trait_ramp(b: &Battle, u: UId) -> f64 { b.units[u].mem.get("trait.ramp").and_then(|x| x.as_f64()).unwrap_or(f64::NAN) }
pub fn set_trait_ramp(b: &mut Battle, u: UId, v: f64) { b.units[u].mem.insert("trait.ramp".into(), serde_json::json!(v)); }
/// installLibrator: ATK ramps to +rampMax over rampTime s while the skill is off; blocks nothing then; reset at skill end
fn install_librator(b: &mut Battle, u: UId) {
    let ex = |b: &Battle, k: &str| b.units[u].profile.as_ref().and_then(|p| p.extra.get(k)).and_then(|x| x.as_f64());
    let ramp_max = ex(b, "rampMax").unwrap_or(2.0);
    let ramp_time = ex(b, "rampTime").unwrap_or(40.0);
    let ramp_init = crate::jsmath::min(ramp_max, ex(b, "rampInit").unwrap_or(0.0));
    let active = move |b: &Battle| b.units[u].skill.as_ref().map(|s| s.active).unwrap_or(false);
    let apply_block = Rc::new(move |bt: &mut Battle| {
        if active(bt) { bt.remove_buff_key(u, "trait:libratorBlock"); }
        else { let mut bs = BuffSpec::new("trait:libratorBlock"); bs.mods = Some(vec![("blockCnt".into(), -99.0)]); bt.add_buff(u, bs); bt.release_blocked(u); }
    });
    set_trait_ramp(b, u, 0.0);
    b.every(1.0, Rc::new(move |bt: &mut Battle, _s: &super::hooks::SchedRef| {
        if !bt.units[u].alive || !bt.units[u].deployed || active(bt) { return; }
        let r = crate::jsmath::min(ramp_max, trait_ramp(bt, u) + ramp_max / ramp_time);
        set_trait_ramp(bt, u, r);
        let mut bs = BuffSpec::new("trait:libratorRamp"); bs.mods = Some(vec![("atkPct".into(), r)]); bt.add_buff(u, bs);
    }), super::hooks::Owner::Unit(u), false);
    let apply_ramp = Rc::new(move |bt: &mut Battle| {
        let r = trait_ramp(bt, u);
        if r > 0.0 { let mut bs = BuffSpec::new("trait:libratorRamp"); bs.mods = Some(vec![("atkPct".into(), r)]); bt.add_buff(u, bs); }
        else { bt.remove_buff_key(u, "trait:libratorRamp"); }
    });
    let (b1, r1) = (apply_block.clone(), apply_ramp.clone());
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { set_trait_ramp(bt, u, ramp_init); r1(bt); b1(bt); } }), 0.0, super::hooks::Owner::Unit(u), false);
    let b2 = apply_block.clone();
    b.on("skillStart", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { b2(bt); } }), 0.0, super::hooks::Owner::Unit(u), false);
    let (b3, r3) = (apply_block, apply_ramp);
    b.on("skillEnd", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { set_trait_ramp(bt, u, 0.0); r3(bt); b3(bt); } }), 0.0, super::hooks::Owner::Unit(u), false);
}

/// installHunter: a full magazine on (re)deploy; one round per second after 1 s without attacking
/// BARD_REGEN_IV / BARD_REGEN_DUR: refresh period / lifetime of a bard trait's 生命回复速度 buff
pub const BARD_REGEN_IV: f64 = 0.25;
pub const BARD_REGEN_DUR: f64 = 0.5;
/// bardRegen(battle, bard, ally, value, duration): an hpRegen buff of `value` on `ally` (one per bard), scaled by the
/// `bardRegen` hook { unit (the bard), target, value }
pub fn bard_regen(b: &mut Battle, bard: UId, ally: UId, value: f64, duration: f64) {
    if !b.units[ally].alive || !(value > 0.0) { return; }
    let mut v = value;
    if b.has_hook("bardRegen") {
        let mut c = super::hooks::Ctx { unit: Some(bard), target: Some(ally), value: v.into(), ..Default::default() };
        b.emit("bardRegen", &mut c);
        v = c.value.as_f64().filter(|x| x.is_finite()).unwrap_or(0.0);
    }
    if v > 0.0 {
        let mut bs = BuffSpec::new(&format!("trait:bard:{}", b.units[bard].id)); bs.duration = Some(duration); bs.source = Some(bard); bs.mods = Some(vec![("hpRegen".into(), v)]);
        b.add_buff(ally, bs);
    }
}
/// installBard: every BARD_REGEN_IV s (stun does not stop it), ATK × auraRatio regen on the allies in range
fn install_bard(b: &mut Battle, u: UId) {
    b.every(BARD_REGEN_IV, Rc::new(move |bt: &mut Battle, _s| {
        if !bt.units[u].alive || !bt.units[u].deployed || bt.units[u].hidden { return; }
        let ratio = bt.units[u].profile.as_ref().and_then(|p| p.extra.get("auraRatio").and_then(|x| x.as_f64())).unwrap_or(0.1);
        let v = bt.units[u].s().atk * ratio;
        for a in super::content::kits::chess3::allies_in_grid(bt, u) { bard_regen(bt, u, a, v, BARD_REGEN_DUR); }
    }), super::hooks::Owner::Unit(u), false);
}

/// professions.js DOLL_SWITCH: a 傀儡师 switch animation (s)
pub const DOLL_SWITCH: f64 = 1.0;
/// unit.trait.doll / unit.trait.dollSwitching (mem keys; queries.rs canTargetEnemy reads `_trait_doll` for dollHitsFly)
pub const TRAIT_DOLL: &str = "_trait_doll";
const TRAIT_DOLL_SWITCHING: &str = "_trait_dollSwitching";
fn mem_flag(b: &Battle, u: UId, k: &str) -> bool { crate::jsv::truthy(b.units[u].mem.get(k)) }
fn set_mem_flag(b: &mut Battle, u: UId, k: &str, v: bool) { b.units[u].mem.insert(k.into(), v.into()); }
/// installDollkeeper's dollHpMul(): the 替身's max HP over the operator's (its own 替身 token's, else 1)
fn doll_hp_mul(b: &Battle, u: UId) -> f64 {
    let d = b.units[u].def.op();
    let tok_id = d.v.get("tokens").and_then(|x| x.as_array()).and_then(|a| a.iter().filter_map(|t| t.as_str().map(|s| s.to_string()).or_else(|| t.get("tokenId").and_then(|x| x.as_str()).map(|s| s.to_string())))
        .find(|t| t.contains("shadow") || t.contains("doll")));
    let tok = tok_id.and_then(|id| b.data.get_token_of(&id, d));
    match tok { Some(t) if t.stats.max_hp > 0.0 => crate::jsmath::max(0.05, t.stats.max_hp / crate::jsmath::max(1.0, b.units[u].base.max_hp)), _ => 1.0 }
}
/// installDollkeeper startSwitch(): end the running skill, drop the statuses, then DOLL_SWITCH s of the switch window
fn doll_start_switch(b: &mut Battle, u: UId) {
    let end = b.units[u].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false);
    if end { b.skill_end(u, "substitute"); }
    let st: Vec<super::unit::BuffRef> = b.units[u].buffs.iter().filter(|x| x.borrow().status.is_some()).cloned().collect();
    for bf in st { b.remove_buff(u, &bf); }
    set_mem_flag(b, u, TRAIT_DOLL_SWITCHING, true);
    let mut bs = BuffSpec::new("trait:dollSwitching"); bs.duration = Some(DOLL_SWITCH);
    bs.on_expire = Some(Rc::new(|bt: &mut Battle, x: UId, _b: &super::unit::BuffRef, _dt: f64| {
        set_mem_flag(bt, x, TRAIT_DOLL_SWITCHING, false);
        if !bt.units[x].alive || !bt.units[x].deployed { return; }
        bt.units[x].mark_dirty();
        let mh = bt.units[x].s().max_hp; bt.units[x].hp = mh;
    }));
    bs.on_remove = Some(Rc::new(|bt: &mut Battle, x: UId, _b: &super::unit::BuffRef, _dt: f64| set_mem_flag(bt, x, TRAIT_DOLL_SWITCHING, false)));
    bs.flags = Some(super::unit::Flags::of(&["invulnerable", "noSp", "noHeal", "healFree", "isolated", "disarm"]));
    b.add_buff(u, bs);
}
/// installDollkeeper leave(): the 替身 time is over (or its buff removed) — back to the 本体
fn doll_leave(b: &mut Battle, u: UId) {
    if !mem_flag(b, u, TRAIT_DOLL) { return; }
    set_mem_flag(b, u, TRAIT_DOLL, false);
    b.units[u].form = None;
    if !b.units[u].alive || !b.units[u].deployed { return; }
    doll_start_switch(b, u);
    b.units[u].mark_dirty();
    let mh = b.units[u].s().max_hp; b.units[u].hp = mh;
    if b.has_hook("dollSwap") { let mut c = super::hooks::Ctx { unit: Some(u), ..Default::default() }; c.extra.insert("form".into(), Value::Null); b.emit("dollSwap", &mut c); }
}
/// installDollkeeper enter(): switch to the 替身 (true when it did)
fn doll_enter(b: &mut Battle, u: UId) -> bool {
    if mem_flag(b, u, TRAIT_DOLL) || !b.units[u].alive || !b.units[u].deployed { return false; }
    set_mem_flag(b, u, TRAIT_DOLL, true);
    doll_start_switch(b, u);
    let dd = b.units[u].profile.as_ref().and_then(|p| p.extra.get("dollDuration").and_then(|x| x.as_f64())).unwrap_or(20.0);
    let dur = DOLL_SWITCH + dd;
    let mul = doll_hp_mul(b, u);
    let no_attack = b.units[u].profile.as_ref().map(|p| crate::jsv::truthy(p.extra.get("dollNoAttack"))).unwrap_or(false);
    let mut bs = BuffSpec::new("trait:substitute"); bs.duration = Some(dur); bs.visible = true;
    bs.on_expire = Some(Rc::new(|bt: &mut Battle, x: UId, _b: &super::unit::BuffRef, _dt: f64| doll_leave(bt, x)));
    bs.on_remove = Some(Rc::new(|bt: &mut Battle, x: UId, _b: &super::unit::BuffRef, _dt: f64| doll_leave(bt, x)));
    let mut mods: super::unit::Mods = vec![("blockCnt".into(), -99.0)];
    if mul != 1.0 { mods.push(("hpMul".into(), mul)); }
    bs.mods = Some(mods);
    bs.flags = Some(if no_attack { super::unit::Flags::of(&["noSp", "disarm", "silence"]) } else { super::unit::Flags::of(&["noSp"]) });
    b.add_buff(u, bs);
    b.release_blocked(u);
    b.units[u].form = Some("doll".into());
    b.units[u].mark_dirty();
    let mh = b.units[u].s().max_hp; b.units[u].hp = mh;
    if b.has_hook("dollSwap") { let mut c = super::hooks::Ctx { unit: Some(u), ..Default::default() }; c.extra.insert("form".into(), "doll".into()); b.emit("dollSwap", &mut c); }
    true
}
/// installDollkeeper: a lethal hit on the 本体 switches to the 替身 (不死 while switching); `dollSwitch` switches at once
fn install_dollkeeper(b: &mut Battle, u: UId) {
    use super::hooks::{Ctx, Owner};
    b.on("fatal", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        let prevented = c.extra.get("prevented").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false);
        if c.unit != Some(u) || prevented { return; }
        if mem_flag(bt, u, TRAIT_DOLL_SWITCHING) { c.extra.insert("prevented".into(), true.into()); return; }
        if mem_flag(bt, u, TRAIT_DOLL) { return; }
        let r = doll_enter(bt, u);
        c.extra.insert("prevented".into(), r.into());
    }), -100.0, Owner::Unit(u), false);
    b.on("dollSwitch", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit == Some(u) && !c.extra.get("done").map(|x| crate::jsv::truthy(Some(x))).unwrap_or(false) { let r = doll_enter(bt, u); c.extra.insert("done".into(), r.into()); }
    }), 0.0, Owner::Unit(u), false);
    b.on("beforeStatus", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.target == Some(u) && mem_flag(bt, u, TRAIT_DOLL_SWITCHING) && matches!(c.status.as_deref(), Some("stun") | Some("freeze") | Some("sleep")) { c.cancel = true; }
    }), 0.0, Owner::Unit(u), false);
    b.on("death", Rc::new(move |bt: &mut Battle, c: &mut Ctx| {
        if c.unit != Some(u) { return; }
        set_mem_flag(bt, u, TRAIT_DOLL, false);
        set_mem_flag(bt, u, TRAIT_DOLL_SWITCHING, false);
        if bt.units[u].form.is_some() { bt.units[u].form = None; }
    }), 0.0, Owner::Unit(u), false);
}

/// installMushaHeal: 武者 heals itself `selfHeal` on every HP-damage output to an enemy (before dodge / barriers; no
/// 流失, no element gauge), ignoring 禁疗 (priority −10)
fn install_musha_heal(b: &mut Battle, u: UId) {
    b.on("damageOutput", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
        if c.source != Some(u) || !bt.units[u].alive { return; }
        let t = match c.target { Some(t) => t, None => return };
        if bt.units[t].side != super::Side::Enemy || !(c.amount > 0.0) { return; }
        let d = match &c.info { Some(d) => d.clone(), None => return };
        { let d = d.borrow(); if d.tags.iter().any(|x| x == "hpLoss") || d.typ == "element" { return; } }
        let v = bt.units[u].profile.as_ref().and_then(|p| p.extra.get("selfHeal").and_then(|x| x.as_f64())).unwrap_or(50.0);
        bt.heal(u, u, v, super::attack::HealOpts { self_: true, ignore_heal_free: true, ..Default::default() });
    }), -10.0, super::hooks::Owner::Unit(u), false);
}

fn install_hunter(b: &mut Battle, u: UId) {
    let max = b.units[u].profile.as_ref().and_then(|p| p.ammo_max).unwrap_or(8.0);
    b.units[u].trait_ammo = Some(max);
    b.units[u].trait_reload_acc = 0.0;
    b.on("tick", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
        if !bt.units[u].alive || !bt.units[u].deployed { return; }
        let ammo = bt.units[u].trait_ammo.unwrap_or(f64::NAN);
        if bt.time - bt.units[u].last_attack_at >= 1.0 && ammo < max {
            bt.units[u].trait_reload_acc += c.dt;
            if bt.units[u].trait_reload_acc >= 1.0 { bt.units[u].trait_reload_acc -= 1.0; bt.units[u].trait_ammo = Some(ammo + 1.0); }
        } else { bt.units[u].trait_reload_acc = 0.0; }
    }), 0.0, super::hooks::Owner::Unit(u), false);
    b.on("deploy", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { bt.units[u].trait_ammo = Some(max); } }), 0.0, super::hooks::Owner::Unit(u), false);
}

fn prof_extra(b: &Battle, u: UId, k: &str, d: f64) -> f64 { b.units[u].profile.as_ref().and_then(|p| p.extra.get(k)).and_then(|x| x.as_f64()).unwrap_or(d) }
fn hp_loss_tag(d: &super::attack::DamageInfo) -> bool { d.tags.iter().any(|t| t == "hpLoss") }
/// installReaperHeal: at most the block count of outputs accepted per 0.05 s window, each healed selfHeal 0.12 s apart
fn install_reaper_heal(b: &mut Battle, u: UId) {
    use std::cell::RefCell;
    #[derive(Default)]
    struct St { window_end: f64, accepted: f64, limit: f64, next_heal_at: f64, delivery: Option<super::hooks::SchedRef>, queue: std::collections::VecDeque<f64> }
    fn reset(st: &RefCell<St>) {
        let mut s = st.borrow_mut();
        if let Some(d) = s.delivery.take() { d.borrow_mut().cancelled = true; }
        s.queue.clear();
        s.window_end = f64::NEG_INFINITY; s.next_heal_at = f64::NEG_INFINITY;
        s.accepted = 0.0; s.limit = 0.0;
    }
    fn schedule(b: &mut Battle, u: UId, st: &Rc<RefCell<St>>) {
        if st.borrow().delivery.is_some() || st.borrow().queue.is_empty() { return; }
        let st2 = st.clone();
        let wait = crate::jsmath::max(0.0, st.borrow().next_heal_at - b.time);
        let h = b.after(wait, Rc::new(move |bt: &mut Battle, _s: &super::hooks::SchedRef| {
            st2.borrow_mut().delivery = None;
            if !bt.units[u].alive || !bt.units[u].deployed { reset(&st2); return; }
            let amount = st2.borrow_mut().queue.pop_front().unwrap_or(0.0);
            st2.borrow_mut().next_heal_at = bt.time + 0.1;   // REAPER_HEAL_GAP (§37.520)
            bt.heal(u, u, amount, super::attack::HealOpts { self_: true, ignore_heal_free: true, ..Default::default() });
            schedule(bt, u, &st2);
        }), super::hooks::Owner::Unit(u), false);
        st.borrow_mut().delivery = Some(h);
    }
    let st = Rc::new(RefCell::new(St { window_end: f64::NEG_INFINITY, next_heal_at: f64::NEG_INFINITY, ..Default::default() }));
    for ev in ["deploy", "death"] {
        let st = st.clone();
        b.on(ev, Rc::new(move |_bt: &mut Battle, c: &mut super::hooks::Ctx| { if c.unit == Some(u) { reset(&st); } }), 0.0, super::hooks::Owner::Unit(u), false);
    }
    b.on("damageOutput", Rc::new(move |bt: &mut Battle, c: &mut super::hooks::Ctx| {
        let t = match c.target { Some(t) => t, None => return };
        if c.source != Some(u) || !bt.units[u].alive || !bt.units[u].deployed || bt.units[t].side != crate::sim::Side::Enemy || !(c.amount > 0.0) { return; }
        match &c.info { Some(d) => { let d = d.borrow(); if hp_loss_tag(&d) || d.typ == "element" { return; } } None => return }
        if let (Some(f), Some(d)) = (bt.units[u].profile.as_ref().and_then(|p| p.self_heal_filter.clone()), c.info.as_ref()) { if !f(&d.borrow()) { return; } }
        if bt.time + 1e-9 >= st.borrow().window_end {
            let lim = crate::jsmath::max(0.0, bt.units[u].s().block_cnt.floor());
            st.borrow_mut().limit = lim;
            if lim == 0.0 { return; }
            let mut s = st.borrow_mut(); s.window_end = bt.time + 0.05; s.accepted = 0.0;
        }
        { let mut s = st.borrow_mut(); if s.accepted >= s.limit { return; } s.accepted += 1.0; }
        let v = prof_extra(bt, u, "selfHeal", 50.0);
        st.borrow_mut().queue.push_back(v);
        schedule(bt, u, &st);
    }), -10.0, super::hooks::Owner::Unit(u), false);
}
/// installMerchant: every merchantInterval s the owner pays merchantCost DP (`merchantPay` { unit, cost, cancel } — the
/// cost in ctx.extra.cost — may change or waive it); short of DP the unit retreats ('merchant')
fn install_merchant(b: &mut Battle, u: UId) {
    let iv = prof_extra(b, u, "merchantInterval", 3.0);
    let cost = prof_extra(b, u, "merchantCost", 3.0);
    b.every(iv, Rc::new(move |bt: &mut Battle, _s: &super::hooks::SchedRef| {
        if !bt.units[u].alive || !bt.units[u].deployed { return; }
        let oid = bt.units[u].owner_id.clone();
        let pi = match bt.player_index(oid.as_deref()) { Some(p) => p, None => return };
        let mut c = None;
        if bt.has_hook("merchantPay") {
            let mut ctx = super::hooks::Ctx { unit: Some(u), ..Default::default() };
            ctx.extra.insert("cost".into(), cost.into());
            bt.emit("merchantPay", &mut ctx);
            c = Some(ctx);
        }
        if !bt.units[u].alive || !bt.units[u].deployed || c.as_ref().map(|x| x.cancel).unwrap_or(false) { return; }
        let pay = match c.as_ref().and_then(|x| x.extra.get("cost")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { Some(v) => crate::jsmath::max(0.0, v), None => cost };
        if bt.players[pi].dp >= pay { bt.add_dp(oid.as_deref(), -pay); } else { bt.retreat(u, "merchant", false, false); }
    }), super::hooks::Owner::Unit(u), false);
}
