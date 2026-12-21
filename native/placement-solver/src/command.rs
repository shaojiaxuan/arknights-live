//! bandCommands.js / bandCommandEffects.js (upstream dev 8772b8fc): the 规程 command (指令) helpers beyond syncCommand
//! (env.rs) — the live row, keepsFunds, commandView's block reason, useCommand for a NO_TARGET row, and the band's prep
//! keys read from the live row (bands/meta.js through commandMetaHandler). Only the use plans of the ported bands run:
//! skill_gain_gold_cd_by_gold (小贾斯汀); any other plan key refuses (COMMAND_NOT_PORTED), it never applies half a plan.
use crate::game::*;
use serde_json::{Map, Value};

const ERR_BAD_TARGET: &str = "BAD_TARGET";
const ERR_NO_FUNDS: &str = "NO_FUNDS";
pub const ERR_NOT_PORTED: &str = "COMMAND_NOT_PORTED";
/// the commandPlan keys of the remake (each returns a plan); only PLAN_PORTED run here
const PLAN_KEYS: &[&str] = &["skill_mark_char_inst_tag", "skill_mark_pos_grow_use_cnt", "skill_add_pos_effect_enemy", "skill_next_equip_buy_discount",
    "skill_transform_char_same_tier", "skill_copy_char_with_equip", "skill_act_bond_grow_garr_cnt", "skill_upgrade_char", "skill_gain_gold_cd_by_gold",
    "skill_trigger_garr_event", "skill_garr_event_extra_exec", "skill_transform_char_up_tier", "skill_drop_hp_to_low_gain_coin", "skill_take_shop_char",
    "skill_gain_all_shop_char", "skill_sell_char_bond_layer", "skill_refresh_shop_high_tier", "skill_refresh_shop_bond_char", "skill_refresh_shop_board_char",
    "skill_change_shop_equip", "skill_mark_shop_equip_tag", "skill_layer_limit_grow_round", "skill_remove_gain_bond_char", "skill_gain_bond_char"];
const PLAN_PORTED: &[&str] = &["skill_gain_gold_cd_by_gold"];

/// paramsOf(b) = { ...b.bb, ...b.bbStr }
pub fn params_of(b: &Value) -> Map<String, Value> {
    let mut p = b.get("bb").and_then(|x| x.as_object()).cloned().unwrap_or_default();
    for (k, v) in b.get("bbStr").and_then(|x| x.as_object()).cloned().unwrap_or_default() { p.insert(k, v); }
    p
}
fn buffs(s: &Value) -> &[Value] { s.get("buffs").and_then(|x| x.as_array()).map(|v| v.as_slice()).unwrap_or(&[]) }
fn st<'a>(s: &'a Value, k: &str) -> Option<&'a str> { s.get(k).and_then(|x| x.as_str()) }

impl<'d> Game<'d> {
    /// skillRows(ps).find(effectId): the opening band's rows first (effect ids are unique across bands), then every band's
    pub fn skill_row(&self, eff: &str) -> Option<&'d Value> {
        let d = self.d;
        let hit = |b: &'d Value| b.get("skills").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|s| st(s, "effectId") == Some(eff)));
        if let Some(r) = self.band_id.as_ref().and_then(|b| d.rec("bands", b)).and_then(hit) { return Some(r); }
        d.file("bands").and_then(|x| x.as_object()).and_then(|o| crate::jsv::js_entries(o).into_iter().find_map(|(_, b)| hit(b)))
    }
    /// commandSkill(ps): the live row
    pub fn command_skill(&self) -> Option<&'d Value> {
        let eff = self.command.as_ref()?.current_effect_id.as_deref()?;
        self.skill_row(eff)
    }
    /// keepsFunds(ps): the live row has coin_carry_over (no command: gd.leftoverKeptBands — none of the ported bands)
    pub fn keeps_funds(&self) -> bool {
        match self.command_skill() { Some(s) => buffs(s).iter().any(|b| st(b, "key") == Some("coin_carry_over")), None => false }
    }
    /// the prep keys of the band handler (commandMetaHandler → bandMetaHandler(owner, live row)): the params of every buff
    /// of `key` on the live row, or on the band record when there is no command
    pub fn band_meta_params(&self, key: &str) -> Vec<Map<String, Value>> {
        let rec = match self.command_skill() { Some(s) => Some(s), None => self.band_id.as_ref().and_then(|b| self.d.rec("bands", b)) };
        rec.map(|r| buffs(r).iter().filter(|b| st(b, "key") == Some(key)).map(params_of).collect()).unwrap_or_default()
    }
    /// bands/meta.js K.prep_finish_char_bond_add_layer (华法琳 重点监护, onPrepEnd; `layer` of the live row: 1 / 2 / 3): the
    /// board operators (ctx.board(): boardOrder) grouped by tier, the tiers ascending; per tier ctx.rng.pick (m.rngMeta) of
    /// that tier's operators; each of the picked one's bonds (metaBonds → ctx.pieceBonds) +layer, reason 'band',
    /// requireActive only under 规程 (data.config.version.family). The text's 「已激活」 is not checked outside 规程 (remake).
    pub(crate) fn band_prep_end(&mut self) {
        let ps = self.band_meta_params("prep_finish_char_bond_add_layer");
        let p = match ps.first() { Some(p) => p, None => return };
        // int(v, 0) = trunc(num(v, 0))
        let n = crate::effects::bnum(p.get("layer"), 0.0).trunc();
        if !(n > 0.0) { return; }
        let d = self.d;
        let mut by_tier: Vec<(i64, Vec<Piece>)> = vec![];
        for v in self.board_views() {
            if v.kind != Kind::Chess { continue; }
            // p.tier (pieceView: the record's integer tier) ?? gd.tierOf(p.id)
            let t = d.chess_tier(v.id);
            let piece = self.piece(v.uid).unwrap().clone();
            match by_tier.iter_mut().find(|x| x.0 == t) { Some(x) => x.1.push(piece), None => by_tier.push((t, vec![piece])) }
        }
        by_tier.sort_by_key(|x| x.0);
        let ra = d.regulation_layers();
        for (_, list) in by_tier {
            let i = self.rng_meta.pick_idx(list.len()).unwrap();
            let pc = &list[i];
            for b in self.meta_bonds_uid(pc.uid, Some(pc)) { self.add_layers(b, n, ra, "band"); }
        }
    }
    fn command_record(&self, eff: &str) -> Option<&CommandRecord> { self.command.as_ref()?.records.iter().find(|r| r.effect_id == eff) }
    /// commandView(ps).reason: locked / passive / cooldown / exhausted / specialRecruit / funds, None = usable (gate aside)
    pub fn command_reason(&self, s: &Value) -> Option<&'static str> {
        let state = self.command_record(st(s, "effectId")?)?;
        let used = if state.round == self.round { state.used } else { 0 };
        let count = crate::jsv::to_number(s.get("availCount"));
        let uses_left = match st(s, "availType") {
            Some("ALL_LIMIT") => Some((count - state.total_used as f64).max(0.0)),
            Some("ROUND_RESET") => Some((count - used as f64).max(0.0)),
            _ => None,
        };
        let cooldown = (state.ready_round - self.round).max(0);
        let special = crate::jsv::truthy(s.get("unusableAtSpecialRecruit")) && !self.offers.is_empty();
        let ty = st(s, "type");
        if ty == Some("NONE") { Some("locked") } else if ty != Some("ACTIVE") { Some("passive") }
        else if cooldown > 0 { Some("cooldown") } else if uses_left == Some(0.0) { Some("exhausted") } else if special { Some("specialRecruit") }
        else if self.funds < state.current_cost { Some("funds") } else { None }
    }
    /// the econ candidate's test (ECON_CMD_CAND): the live row is a usable (commandView.usable) NO_TARGET command whose use
    /// plan is ported here → its effect id
    pub fn command_usable_no_target(&self) -> Option<&'d str> {
        if self.gate().is_err() { return None; }
        let s = self.command_skill()?;
        if st(s, "targetType") != Some("NO_TARGET") || self.command_reason(s).is_some() { return None; }
        // the plan commandPlan would pick (the first buff with a plan key) must be a ported one
        let k = buffs(s).iter().filter_map(|b| st(b, "key")).find(|k| PLAN_KEYS.contains(k))?;
        if !PLAN_PORTED.contains(&k) { return None; }
        st(s, "effectId")
    }
    /// bandCommands.js useCommand(ps, effectId, {}, ctx) for a NO_TARGET row (PlayerCommands.useCommand: ctx = makeCtx(…,
    /// 'onCommand'), its rng = m.rngMeta): validate, draw the plan, pay, count the use, set the cooldown, apply, onSpend, recompute
    pub fn use_command(&mut self, effect_id: &str) -> R {
        self.gate()?;
        self.sync_command();
        let s = match self.command_skill() { Some(s) => s, None => return Err(ERR_BAD_TARGET) };
        if st(s, "effectId") != Some(effect_id) { return Err(ERR_BAD_TARGET); }
        if let Some(r) = self.command_reason(s) { return Err(if r == "funds" { ERR_NO_FUNDS } else { ERR_BAD_TARGET }); }
        // commandTargets: NO_TARGET → [{}]; the target {} matches only that (the other target types are not ported)
        if st(s, "targetType") != Some("NO_TARGET") { return Err(ERR_BAD_TARGET); }
        // commandPlan: the first buff with a plan key; seeded rolls only
        let mut plan: Option<(Option<i64>, f64)> = None;
        for b in buffs(s) {
            let k = st(b, "key").unwrap_or("");
            if !PLAN_KEYS.contains(&k) { continue; }
            if k != "skill_gain_gold_cd_by_gold" { return Err(ERR_NOT_PORTED); }
            let p = params_of(b);
            let (lo, hi) = (crate::jsv::to_number(p.get("mingold")), crate::jsv::to_number(p.get("maxgold")));
            let gold = lo + self.rng_meta.int(hi - lo + 1.0);
            plan = Some((Some(gold as i64), gold));
            break;
        }
        let (cd, gold) = match plan { Some(x) => x, None => return Err(ERR_BAD_TARGET) };
        let eff = effect_id.to_string();
        let cost = self.command_record(&eff).map(|r| r.current_cost).unwrap_or(0.0);
        self.spend(cost);
        let round = self.round;
        let avail_cooldown = st(s, "availType") == Some("COOLDOWN");
        let avail_count = crate::jsv::to_number(s.get("availCount")) as i64;
        let base_cost = crate::jsv::to_number(s.get("cost"));
        let grow: f64 = buffs(s).iter().filter(|b| st(b, "key") == Some("skill_cost_grow_per_use")).map(|b| crate::jsv::to_number(params_of(b).get("count"))).sum();
        let reset = buffs(s).iter().any(|b| matches!(st(b, "key"), Some("skill_cost_round_grow_reset_on_use") | Some("skill_cost_reduce_on_buy_bond")));
        if let Some(state) = self.command.as_mut().and_then(|c| c.records.iter_mut().find(|r| r.effect_id == eff)) {
            state.used += 1;
            state.total_used += 1;
            if avail_cooldown { state.ready_round = round + cd.unwrap_or(avail_count); }
            // (buff order: a reset and a grow on one row do not occur together in the data)
            if reset { state.current_cost = base_cost; }
            state.current_cost += grow;
        }
        // plan.apply: ps.addFunds(gold, { reason: 'command' })
        self.add_funds(gold);
        self.after_spend(cost, "command");
        self.recompute();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::data::{BId, CId, Data};
    use crate::game::*;

    fn data() -> Option<&'static Data> {
        if std::env::var("ECON_VERSION").is_err() { std::env::set_var("ECON_VERSION", "act3autochess@V3_1_1"); }
        let dir = crate::data::version_dir();
        if !std::path::Path::new(&dir).exists() { eprintln!("skip: no data at {}", dir); return None; }
        Some(Box::leak(Box::new(Data::load(&dir, "mode_single_20"))))
    }
    fn prep(d: &'static Data, band: &str, seed: u32) -> Game<'static> {
        let mut g = Game::new(d, seed);
        g.round = 3; g.phase = Phase::Prep; g.ready = false; g.alive = true; g.bond_choice = None;
        g.band_id = Some(band.to_string());
        g.sync_command();
        g
    }

    #[test]
    fn fund_command_gives_1_to_6_and_cools_down() {
        let Some(d) = data() else { return };
        let mut seen = [false; 7];
        for seed in 1..60u32 {
            let mut g = prep(d, "band_fund", seed);
            let eff = g.command_usable_no_target().expect("小贾斯汀's command is usable at the start").to_string();
            assert_eq!(eff, "aceffect_band_80");
            let f0 = g.funds;
            let mut rm = g.rng_meta.clone();
            g.use_command(&eff).expect("use");
            let gain = g.funds - f0;
            // the remake's draw: mingold + rngMeta.int(maxgold − mingold + 1)
            assert_eq!(gain, 1.0 + rm.int(6.0));
            assert!((1.0..=6.0).contains(&gain), "gain {}", gain);
            seen[gain as usize] = true;
            let rec = g.command.as_ref().unwrap().records[0].clone();
            assert_eq!(rec.ready_round, 3 + gain as i64);
            assert_eq!((rec.used, rec.total_used), (1, 1));
            // cooling down: no second use, this round or before the ready round
            assert!(g.command_usable_no_target().is_none());
            assert!(g.use_command(&eff).is_err());
            for r in 4..3 + gain as i64 {
                g.round = r; g.begin_command_prep();
                assert!(g.command_usable_no_target().is_none(), "round {} (ready {})", r, rec.ready_round);
            }
            g.round = 3 + gain as i64; g.begin_command_prep();
            assert_eq!(g.command_usable_no_target(), Some("aceffect_band_80"));
            // not in another phase
            g.phase = Phase::Combat;
            assert!(g.command_usable_no_target().is_none());
        }
        assert!(seen[1..].iter().all(|&x| x), "every amount 1–6 drawn: {:?}", seen);
    }

    #[test]
    fn passive_bands_have_no_usable_command() {
        let Some(d) = data() else { return };
        for band in ["band_bonus", "band_amiya", "band_takecare"] {
            let mut g = prep(d, band, 7);
            assert!(g.command.is_some(), "{}", band);
            assert!(g.command_usable_no_target().is_none(), "{}", band);
            let eff = g.command.as_ref().unwrap().current_effect_id.clone().unwrap();
            assert!(g.use_command(&eff).is_err(), "{}", band);
            assert!(!g.keeps_funds());
        }
    }

    #[test]
    fn takecare_upgrades_at_shop_level_3_and_5() {
        let Some(d) = data() else { return };
        let mut g = prep(d, "band_takecare", 11);
        let cur = |g: &Game| g.command.as_ref().unwrap().current_effect_id.clone().unwrap();
        let layer = |g: &Game| g.band_meta_params("prep_finish_char_bond_add_layer")[0].get("layer").and_then(|x| x.as_f64()).unwrap();
        assert_eq!((cur(&g).as_str(), layer(&g)), ("aceffect_band_31", 1.0));
        g.shop.level = 2; g.recompute();
        assert_eq!(cur(&g), "aceffect_band_31");
        g.shop.level = 3; g.recompute();
        assert_eq!((cur(&g).as_str(), layer(&g)), ("aceffect_band_32", 2.0));
        g.shop.level = 4; g.recompute();
        assert_eq!(cur(&g), "aceffect_band_32");
        g.shop.level = 5; g.recompute();
        assert_eq!((cur(&g).as_str(), layer(&g)), ("aceffect_band_33", 3.0));
        // monotonic, and a jump 1 → 6 walks the whole chain at once
        let mut h = prep(d, "band_takecare", 12);
        h.shop.level = 6; h.recompute();
        assert_eq!(cur(&h), "aceffect_band_33");
        assert_eq!(h.command.as_ref().unwrap().records.len(), 3);
    }

    /// 华法琳 onPrepEnd: per distinct board tier (ascending), one rngMeta.pick of that tier's board operators (board order);
    /// each of its bonds +layer (requireActive under 规程, the family of this data)
    #[test]
    fn takecare_prep_end_layers() {
        let Some(d) = data() else { return };
        let skip_bond = |bb: BId| matches!(d.bond(bb).id.as_str(), "victoriaShip" | "kjeragShip" | "visiShip" | "miraShip");
        let mut checked = 0;
        for (lvl, n) in [(1i64, 1.0f64), (3, 2.0), (5, 3.0)] {
            // a bond X with two tier-1 and one tier-2 normal operators of the pool: all three fielded, X active
            let mut done = false;
            for x in 0..d.bonds.len() as BId {
                if skip_bond(x) { continue; }
                let mut g = prep(d, "band_takecare", 21 + lvl as u32);
                let ok = |c: CId, t: i64| { let r = d.ch(c); !r.is_golden && r.tier == Some(t) && r.bonds.contains(&x) && !r.bonds.iter().any(|&bb| skip_bond(bb)) && g.pool.has(d.base_chess(c)) && g.pool.left(d.base_chess(c)) > 0 };
                let t1: Vec<CId> = (0..d.chess.len() as CId).filter(|&c| ok(c, 1)).take(2).collect();
                let t2: Vec<CId> = (0..d.chess.len() as CId).filter(|&c| ok(c, 2)).take(1).collect();
                if t1.len() < 2 || t2.is_empty() { continue; }
                g.shop.level = lvl;
                let mut uids = vec![];
                for id in [t1[0], t1[1], t2[0]] {
                    let u = g.acquire_chess(id, "test", true, false).expect("chess");
                    assert!(g.apply_cand(&crate::econ::cands::Act::Field(u)), "field");
                    uids.push(u);
                }
                g.recompute();
                if !g.bond_active(x) { continue; }
                let layers0: Vec<f64> = (0..d.bonds.len() as BId).map(|b| g.layers_of(b)).collect();
                // the expected draws on a copy of the meta stream: tier 1 (board order), then tier 2 (one operator)
                let mut rm = g.rng_meta.clone();
                let order: Vec<u32> = g.board_views().iter().filter(|v| v.kind == Kind::Chess).map(|v| v.uid).collect();
                let tier1: Vec<u32> = order.iter().copied().filter(|u| uids[..2].contains(u)).collect();
                let p1 = tier1[rm.pick_idx(tier1.len()).unwrap()];
                let _ = rm.pick_idx(1);
                let ra = d.regulation_layers();
                let mut want = layers0.clone();
                for p in [p1, uids[2]] { for bb in crate::bonds::piece_bonds(d, g.piece(p).unwrap()) { if !d.no_layers(bb) && (!ra || g.bond_active(bb)) { want[bb as usize] += n; } } }
                assert!(want[x as usize] == layers0[x as usize] + 2.0 * n, "both picks carry the active bond");
                let mut ev = crate::ev::Ev { round: Some(g.round), ..Default::default() };
                g.dispatch(crate::ev::Hook::PrepEnd, &mut ev);
                let got: Vec<f64> = (0..d.bonds.len() as BId).map(|b| g.layers_of(b)).collect();
                assert_eq!(got, want, "shop level {} bond {}", lvl, d.bond(x).id);
                assert_eq!(g.rng_meta.state(), rm.state(), "two meta draws");
                done = true; checked += 1;
                break;
            }
            assert!(done, "no bond with two tier-1 and one tier-2 operators that activates");
        }
        assert_eq!(checked, 3);
    }

    /// 阿米娅 众志合一 (sim/content/misc.rs bands_install, act1autochess_band2_buff of the live command's effect record
    /// aceffect_band_22 in the sim data): with 3 / 4 / ≥ 5 active bonds in the battle input, every operator of the player
    /// gets the band buff ATK / max HP +20 / 30 / 40 % (directMods); fewer: none. The battle is the real normal field of the
    /// prep (teach::normal_opts), its `bonds` replaced by n active ones.
    #[test]
    fn amiya_battle_bonus_by_active_bonds() {
        let Some(d) = data() else { return };
        let path = std::env::var("SH_SIMDATA").unwrap_or_else(|_| "../data/simdata_v3_1_1_diy_p1.json".into());
        if !std::path::Path::new(&path).exists() { eprintln!("skip: no sim data at {}", path); return; }
        // the bundled sim data (data/simdata_v3_1_1_diy_p1.json) is exported at 潜能 1 (SimCtx::load checks ECON_POTENTIAL)
        if std::env::var("ECON_POTENTIAL").is_err() && path.contains("_p1") { std::env::set_var("ECON_POTENTIAL", "1"); }
        let sim = crate::teach::SimCtx::load(&path);
        let mut g = prep(d, "band_amiya", 31);
        assert_eq!(g.command.as_ref().unwrap().current_effect_id.as_deref(), Some("aceffect_band_22"));
        let ops: Vec<CId> = (0..d.chess.len() as CId).filter(|&c| { let r = d.ch(c); !r.is_golden && r.tier == Some(1) && g.pool.has(d.base_chess(c)) && g.pool.left(d.base_chess(c)) > 0 }).take(3).collect();
        for id in ops { let u = g.acquire_chess(id, "test", true, false).expect("chess"); assert!(g.apply_cand(&crate::econ::cands::Act::Field(u)), "field"); }
        let plan: crate::teach::Plan = g.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| (x.1.uid, x.0, x.1.dir.unwrap_or(Dir::Right))).collect();
        assert_eq!(plan.len(), 3);
        let wave = crate::teach::normal_wave(d, &g.setup, g.round);
        let spec = crate::teach::normal_opts(&mut g, &sim.seat, &wave, &plan, 1);
        assert_eq!(spec["players"][0]["commandEffectId"], "aceffect_band_22");
        for (n, want) in [(0usize, 0.0f64), (2, 0.0), (3, 0.2), (4, 0.3), (5, 0.4), (7, 0.4)] {
            let mut s = spec.clone();
            let mut bonds = serde_json::Map::new();
            for (i, &b) in d.bond_ids.iter().enumerate() {
                bonds.insert(d.bond(b).id.clone(), serde_json::json!({ "count": 2, "active": i < n, "tier": if i < n { 1 } else { 0 }, "layers": 0 }));
            }
            s["players"][0]["bonds"] = serde_json::Value::Object(bonds);
            let b = crate::sim::Battle::new(sim.data.clone(), &s, 1, "r:ai_0");
            let units: Vec<usize> = b.ally_units.iter().copied().filter(|&u| b.units[u].kind == crate::sim::unit::Kind::Op && b.units[u].owner_id.as_deref() == Some("ai_0")).collect();
            assert_eq!(units.len(), 3, "the three operators");
            for u in units {
                let buf = b.units[u].find_buff("band:band_amiya");
                if want == 0.0 { assert!(buf.is_none(), "{} active bonds: no bonus", n); continue; }
                let mods = buf.expect("the band buff").borrow().mods.clone().unwrap();
                let get = |k: &str| mods.iter().find(|m| m.0 == k).map(|m| m.1).unwrap_or(0.0);
                assert_eq!((get("atkPct"), get("hpPct")), (want, want), "{} active bonds", n);
            }
        }
    }
}
