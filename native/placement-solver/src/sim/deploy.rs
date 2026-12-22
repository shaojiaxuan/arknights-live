//! server/sim/battle/deploy.js: deployment, death / retreat and the removal bookkeeping, redeploys, leaks.
use super::hooks::{Ctx, Owner};
use super::unit::*;
use super::{Battle, COLS};
use serde_json::{json, Map, Value};

#[derive(Default, Clone)]
pub struct DeployOpts { pub initial: bool, pub carry: Option<Value>, pub tile: Option<(i32, i32)>, pub keep_sp: Option<(f64, f64)>, pub pre_battle_aggro_seq: Option<i64>, pub mobile_position: Option<(f64, f64)> }

impl Battle {
    pub fn deploy(&mut self, u: UId, o: DeployOpts) -> bool {
        if (self.units[u].alive && self.units[u].deployed) || self.units[u].removing { return false; }
        let (r0, c0) = o.tile.unwrap_or((self.units[u].home_r, self.units[u].home_c));
        let mobile = self.units[u].kind == Kind::Token && self.units[u].leth_pursuit;
        if mobile && o.mobile_position.map(|p| !p.0.is_finite() || !p.1.is_finite()).unwrap_or(true) { return false; }
        if !self.grid.in_rect(r0, c0) { if o.tile.is_none() { self.units[u].removed = true; } return false; }
        let k = (r0 * COLS + c0) as usize;
        if !mobile { if let Some(oc) = self.occ[k] { if oc != u && self.units[oc].alive && self.units[oc].deployed { return false; } } }
        if !mobile && self.down_on(r0, c0, Some(u)) { return false; }
        let first = self.units[u].deploy_seq == 0;
        self.deploy_seq += 1;
        let ds = self.deploy_seq;
        let time = self.time;
        let ground = self.grid.is_low(r0, c0) && !self.mem.get("_elevated").map(|e| e.as_array().map(|a| a.iter().any(|x| x.as_u64() == Some(k as u64))).unwrap_or(false)).unwrap_or(false);
        {
            let un = &mut self.units[u];
            un.alive = true; un.deployed = true; un.removed = false; un.hidden = false; un.body = None; un.countdown = None; un.down_at_home = false;
            un.x = if mobile { o.mobile_position.unwrap().0 } else { c0 as f64 }; un.y = if mobile { o.mobile_position.unwrap().1 } else { r0 as f64 }; un.tile_r = r0; un.tile_c = c0; un.blocking = vec![];
            un.deploy_seq = ds; un.aggro_seq = o.pre_battle_aggro_seq.unwrap_or(ds as i64); un.deployed_at = time; un.atk_cd = 0.0; un.aswing = None;
            un.last_attack_at = f64::NEG_INFINITY; un.elem = [0.0; 6]; un.ground = ground;
            un.mark_dirty();
            un.hp = un.s().max_hp;
        }
        let cs = if o.initial || (first && self.start_deploying) { o.carry.clone().or_else(|| Some(self.units[u].carry.clone())).filter(|x| !x.is_null()) } else { None };
        let restore_later = self.kind == "unite" && self.start_deploying;
        // 联防 carry (PRTS 卫戍协议/帮助 §联防阶段): an operator restores its HP ratio here unless the 联防 opening restores it at the
        // end of Battle.start (restoreLater); a summon only its SP (below)
        if !restore_later { if let Some(c) = cs.as_ref() { if self.units[u].kind == Kind::Op { if let Some(h) = c.get("hpPct").and_then(|x| x.as_f64()).filter(|h| h.is_finite() && *h > 0.0) { let mh = self.units[u].s().max_hp; self.units[u].hp = mh * crate::jsmath::min(1.0, h); } } } }
        if !mobile { self.occ[k] = Some(u); }
        self.refresh_range(u);
        if self.units[u].skill.is_none() { self.setup_unit(u); }
        self.skill_reset(u, if restore_later { None } else { cs.clone() });
        if o.initial { let t = self.time + self.flags.start_op_cooldown; self.units[u].skill.as_mut().unwrap().op_ready_at = t; }
        // keepSp (突袭 "保留技力"): the SP / charges before the jump — not for a skill that costs no SP (spCost 0, the
        // deploy-timed skills reset() just re-armed), nor one already running (activateOnDeploy)
        if let Some((ksp, kch)) = o.keep_sp {
            let ok = { let sk = self.units[u].skill.as_ref().unwrap(); !sk.no_skill && sk.kind != "passive" && !sk.active };
            if ok && self.skill_sp_cost(u) > 0.0 {
                let cost = self.skill_sp_cost(u);
                let sk = self.units[u].skill.as_mut().unwrap();
                sk.charges = crate::jsmath::max(0.0, crate::jsmath::min(sk.max_charges, (if kch.is_finite() { kch } else { 0.0 }).floor()));
                sk.sp = crate::jsmath::max(0.0, crate::jsmath::min(cost, if ksp.is_finite() { ksp } else { 0.0 }));
                if sk.charges >= sk.max_charges { sk.sp = cost; }
            }
        }
        if first { self.ev_spawn(u); }
        if self.has_hook("deploy") { let mut c = Ctx { unit: Some(u), initial: o.initial, ..Default::default() }; self.emit("deploy", &mut c); }
        // explicit carry outside the 联防 opening follows this one deployment (the opening restores at Battle.start's end)
        if !restore_later { if let Some(sp) = cs.as_ref().and_then(|c| c.get("sp")).and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { if self.units[u].alive && self.units[u].skill.is_some() { self.skill_set_sp_total(u, sp); } } }
        true
    }
    /// players.js onOwnBoard(ps, r, c): (r, c) is one of the player's board tiles (GEO.FIELD through _boardTile)
    pub fn on_own_board(&self, pi: Option<usize>, r: i32, c: i32) -> bool {
        let pi = match pi { Some(p) => p, None => return false };
        for br in crate::game::FIELD_R0..=crate::game::FIELD_R1 { for bc in crate::game::FIELD_C0..=crate::game::FIELD_C1 { if self.board_tile(pi, br, bc) == (r, c) { return true; } } }
        false
    }
    /// tiles.js relocate(unit, r, c): move a living, deployed ally to another free tile (keeps state)
    pub fn relocate(&mut self, unit: UId, r: i32, c: i32) -> bool {
        if self.units[unit].leth_pursuit { return false; }
        { let x = &self.units[unit]; if x.side != Side::Ally || !x.alive || !x.deployed { return false; } }
        if !self.grid.in_rect(r, c) { return false; }
        let k = (r * COLS + c) as usize;
        if let Some(o) = self.occ[k] { if o != unit && self.units[o].alive { return false; } }
        if self.down_on(r, c, None) { return false; }
        if self.units[unit].kind == Kind::Device { todo!("relocate of a device (unit.obstacle tiles)"); }
        let ok = (self.units[unit].tile_r * COLS + self.units[unit].tile_c) as usize;
        if self.occ[ok] == Some(unit) { self.occ[ok] = None; }
        self.release_blocked(unit);
        let ground = self.grid.is_low(r, c) && !self.mem.get("_elevated").map(|e| e.as_array().map(|a| a.iter().any(|x| x.as_u64() == Some(k as u64))).unwrap_or(false)).unwrap_or(false);
        { let un = &mut self.units[unit]; un.tile_r = r; un.tile_c = c; un.x = c as f64; un.y = r as f64; un.ground = ground; }
        self.occ[k] = Some(unit);
        self.refresh_range(unit);
        true
    }
    /// tiles.js moveRedeploy(unit, r, c, { clearSp }): 【移动】 — relocate plus a new deployment (deploy handlers again)
    pub fn move_redeploy(&mut self, unit: UId, r: i32, c: i32, clear_sp: bool) -> bool {
        if !self.relocate(unit, r, c) { return false; }
        let locks: Vec<crate::sim::unit::BuffRef> = self.units[unit].buffs.iter().filter(|b| b.borrow().flags.map(|f| f.has("burstLock")).unwrap_or(false)).cloned().collect();
        for b in locks { self.remove_buff(unit, &b); }
        // 活性源石 (terrain:infection) clears on leaving via 【移动】 (12-20 dev tiles.js)
        if let Some(b) = self.units[unit].find_buff("terrain:infection") { self.remove_buff(unit, &b); }
        self.units[unit].elem = [0.0; 6];
        self.units[unit].mark_dirty();
        self.deploy_seq += 1;
        let (ds, t) = (self.deploy_seq, self.time);
        { let un = &mut self.units[unit]; un.deploy_seq = ds; un.aggro_seq = ds as i64; un.deployed_at = t; }
        let reset = match self.units[unit].skill.as_ref() { Some(sk) => clear_sp && !sk.no_skill && sk.kind != "passive" && !(sk.active && sk.is_timed()), None => false };
        if reset {
            let cost = self.skill_sp_cost(unit);
            let sk = self.units[unit].skill.as_mut().unwrap();
            sk.sp = 0.0;
            sk.charges = if cost <= 0.0 { sk.max_charges } else { 0.0 };
        }
        if self.has_hook("deploy") { let mut c = Ctx { unit: Some(unit), initial: false, ..Default::default() }; c.extra.insert("move".into(), serde_json::json!(true)); self.emit("deploy", &mut c); }
        true
    }
    /// the `spawn` client event: unitInfo(u) reads `u.s` (a lazy recalc that may rescale hp) and seeds `_rateSent`
    pub fn ev_spawn(&mut self, u: UId) {
        let iv = self.units[u].s().interval;
        let ai = if iv.is_finite() && iv > 0.0 { Some(crate::jsmath::round(iv * 1000.0) / 1000.0) } else { None };
        if self.units[u].rate_sent.is_none() { self.units[u].rate_sent = Some(ai.unwrap_or(f64::NAN)); }
        let _ = self.units[u].s().max_hp;
    }
    /// kill(unit, killer)
    pub fn kill(&mut self, unit: UId, killer: Option<UId>) {
        if !self.units[unit].alive { return; }
        self.units[unit].hp = 0.0;
        if self.has_hook("kill") { let mut c = Ctx { killer, victim: Some(unit), ..Default::default() }; self.emit("kill", &mut c); }
        if !self.units[unit].alive { if !self.units[unit].boss_pool { self.units[unit].hp = 0.0; } return; }
        if self.units[unit].hp > 0.0 && !self.units[unit].boss_pool { let mh = self.units[unit].s().max_hp; self.units[unit].hp = self.units[unit].hp.min(mh); return; }
        self.units[unit].hp = 0.0;
        self.remove_unit(unit, "killed", killer, false, false);
    }
    /// retreat(unit, { reason, permanent, dying })
    pub fn retreat(&mut self, unit: UId, reason: &str, permanent: bool, dying: bool) {
        if !self.units[unit].alive || self.units[unit].side != Side::Ally { return; }
        self.remove_unit(unit, reason, None, permanent, dying);
    }
    /// _remove(unit, reason, killer, permanent, dying)
    pub fn remove_unit(&mut self, unit: UId, reason: &str, killer: Option<UId>, permanent: bool, dying: bool) {
        self.cut_attack_stand(unit);
        if self.units[unit].side == Side::Ally { self.units[unit].aswing = None; }
        let time = self.time;
        { let un = &mut self.units[unit]; un.alive = false; un.remove_reason = Some(reason.into()); un.deployed = false; un.death_at = time; un.removing = true; }
        if self.units[unit].skill.as_ref().map(|s| s.active).unwrap_or(false) {
            self.skill_end(unit, "death");
            self.units[unit].skill.as_mut().unwrap().active = false;
        }
        self.units[unit].removing = false;
        if self.units[unit].side == Side::Ally {
            self.release_blocked(unit);
            let k = (self.units[unit].tile_r * COLS + self.units[unit].tile_c) as usize;
            if self.occ[k] == Some(unit) { self.occ[k] = None; }
            let kept: Vec<BuffRef> = self.units[unit].buffs.iter().filter(|b| b.borrow().persist).cloned().collect();
            self.units[unit].buffs = kept;
            self.units[unit].mark_dirty();
            if self.units[unit].kind == Kind::Op && !permanent {
                if reason == "killed" { let oid = self.units[unit].owner_id.clone(); if let Some(pp) = self.pp(oid.as_deref()) { pp.deaths += 1.0; } }
                let rm = self.units[unit].s().redeploy_mul;
                let mul = self.units[unit].persist_redeploy_mul * rm;
                let rt = self.units[unit].base.respawn_time;
                self.units[unit].respawn_at = self.time + crate::jsmath::max(0.0, rt * mul);
                if self.is_down(unit) { self.lay_body(unit); }
            } else { self.units[unit].removed = true; }
            if self.units[unit].kind == Kind::Device && crate::jsv::truthy(self.units[unit].mem.get("obstacle")) { let (r, c) = (self.units[unit].tile_r, self.units[unit].tile_c); self.grid.set_obstacle_on(r, c, false, true); }
        } else {
            self.units[unit].removed = true;
            self.unblock(unit);
            self.enemies_dirty = true;
            if reason == "killed" {
                let oid = self.units[unit].owner_id.clone();
                let counted = self.units[unit].counted; let in_total = self.units[unit].in_total;
                if counted { self.killed += 1.0; if let Some(pp) = self.pp(oid.as_deref()) { pp.killed += 1.0; } }
                if in_total { self.killed_in_total += 1.0; if let Some(pp) = self.pp(oid.as_deref()) { pp.killed_in_total += 1.0; } }
                if let Some(k) = killer { self.units[k].ustats.kills += 1.0; }
                let coins = self.units[unit].bounty.get("coins").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if coins > 0.0 { let payee = self.bounty_payee(unit, killer); self.add_coins(payee.as_deref(), coins); }
            }
        }
        if self.has_hook("death") { let mut c = Ctx { unit: Some(unit), reason: Some(reason.into()), killer, dying, ..Default::default() }; self.emit("death", &mut c); }
        if self.units[unit].removed { self.to_release.push(unit); }
    }
    /// _releaseRemoved()
    #[inline(never)] pub fn release_removed(&mut self) {
        let set: Vec<UId> = self.to_release.drain(..).filter(|&u| self.units[u].removed && !self.units[u].alive).collect();
        if set.is_empty() { return; }
        let names: Vec<String> = self.hooks.map.keys().cloned().collect();
        for n in names {
            let rc = self.hooks.map.get_mut(&n).unwrap();
            if !rc.iter().any(|h| matches!(h.owner, Owner::Unit(o) if set.contains(&o))) { continue; }
            let list = std::rc::Rc::make_mut(rc);
            list.retain(|h| { if let Owner::Unit(o) = h.owner { if set.contains(&o) { h.removed.set(true); return false; } } true });
            if list.is_empty() { self.hooks.map.remove(&n); }
        }
        for s in &self.sched { if s.interval > 0.0 { if let Owner::Unit(o) = s.owner { if set.contains(&o) { s.st.borrow_mut().cancelled = true; } } } }
    }
    /// _checkRedeploys()
    #[inline(never)] pub fn check_redeploys(&mut self) {
        for i in 0..self.ally_units.len() {
            let u = self.ally_units[i];
            if self.units[u].alive || self.units[u].removed || self.units[u].kind != Kind::Op { continue; }
            if self.time + 1e-9 < self.units[u].respawn_at { continue; }
            let oid = self.units[u].owner_id.clone();
            let pi = match self.player_index(oid.as_deref()) { Some(p) => p, None => continue };
            let cm = self.units[u].s().cost_mul;
            // SH_DEV_FIXES=undying (upstream e0910eb6): a banked 不屈 deploy (indomFreeDeploy) costs nothing. Off = 0.4.1: the
            // full cost (不屈 itself redeployed for free inside `death` then).
            let cost = if crate::devfix::on(crate::devfix::UNDYING) && crate::jsv::truthy(self.units[u].mem.get("indomFreeDeploy")) { 0.0 } else { self.units[u].base.cost * cm };
            if self.players[pi].dp + 1e-9 < cost { continue; }
            let (r, c) = self.rest_tile(u);
            if let Some(oc) = self.occ[(r * COLS + c) as usize] { if self.units[oc].alive && oc != u { continue; } }
            if self.down_on(r, c, Some(u)) { continue; }
            self.players[pi].dp = crate::jsmath::max(0.0, self.players[pi].dp - cost);
            let home = r == self.units[u].home_r && c == self.units[u].home_c;
            self.deploy(u, DeployOpts { tile: if home { None } else { Some((r, c)) }, ..Default::default() });
        }
    }
    /// leak(e)
    pub fn leak(&mut self, e: UId) {
        if !self.units[e].alive || self.units[e].side != Side::Enemy { return; }
        self.record_leak(e, false);
        self.remove_unit(e, "leak", None, false, false);
        if self.has_hook("enemyLeak") { let mut c = Ctx { enemy: Some(e), ..Default::default() }; self.emit("enemyLeak", &mut c); }
    }
    pub fn record_leak(&mut self, e: UId, timeout: bool) {
        let owner = if timeout { self.units[e].owner_id.clone() } else { self.owner_for_tile(Some((crate::jsmath::round(self.units[e].y), crate::jsmath::round(self.units[e].x)))).or(self.units[e].owner_id.clone()) };
        let pi = self.player_index(owner.as_deref()).or_else(|| self.player_index(self.units[e].owner_id.as_deref()));
        let (counted, is_boss, in_total) = (self.units[e].counted, self.units[e].is_boss, self.units[e].in_total);
        if let Some(pi) = pi {
            let un = &self.units[e];
            let mut entry = Map::new();
            entry.insert("enemyKey".into(), json!(un.def_id)); entry.insert("mods".into(), un.mods.clone()); entry.insert("lpr".into(), json!(un.lpr));
            entry.insert("sourcePlayerId".into(), un.source_player_id.clone().or(un.owner_id.clone()).map(Value::String).unwrap_or(Value::Null));
            entry.insert("tag".into(), un.tag.clone().map(Value::String).unwrap_or(Value::Null)); entry.insert("counted".into(), json!(counted || is_boss));
            if is_boss { entry.insert("boss".into(), json!(true)); }
            entry.insert("spawned".into(), json!(true));
            if un.unite_runtime { entry.insert("uniteRuntime".into(), json!(true)); }
            if un.unite_token { entry.insert("isToken".into(), json!(true)); }
            self.per_player[pi].leaked.push(entry);
            if counted || is_boss { self.per_player[pi].perfect = false; }
        }
        if counted { self.leaked_count += 1.0; }
        if in_total { self.leaked_in_total += 1.0; if let Some(pi) = pi { self.per_player[pi].leaked_in_total += 1.0; } }
    }
    /// isDown(u) / _layBody / restTile / downOn (battle/tiles.js) — operators knocked out lie on a tile
    pub fn is_down(&self, u: UId) -> bool {
        let x = &self.units[u];
        x.side == Side::Ally && x.kind == Kind::Op && !x.alive && !x.removed && x.remove_reason.as_deref() != Some("raid") && x.deploy_seq > 0 && x.respawn_at.is_finite()
    }
    /// _layBody(u): where it fell, unless that is another board piece's home — then its own home when free
    pub fn lay_body(&mut self, u: UId) {
        let (r, c, hr, hc) = { let x = &self.units[u]; (x.tile_r, x.tile_c, x.home_r, x.home_c) };
        self.units[u].body = Some((r, c));
        if r == hr && c == hc { return; }
        let other_home = self.ally_units.iter().any(|&a| a != u && { let x = &self.units[a]; x.uid.is_some() && (x.kind == Kind::Op || x.kind == Kind::Token) && x.home_r == r && x.home_c == c });
        if !self.units[u].down_at_home && !other_home { return; }
        if !self.grid.in_rect(hr, hc) || self.is_reserved_tile(hr, hc) { return; }
        self.units[u].body = Some((hr, hc));
    }
    /// isReservedTile(r, c): a living unit, or the rest tile of a waiting operator / token
    pub fn is_reserved_tile(&self, r: i32, c: i32) -> bool {
        if r < 0 || r >= super::ROWS || c < 0 || c >= COLS { return true; }
        if let Some(o) = self.occ[(r * COLS + c) as usize] { if self.units[o].alive { return true; } }
        self.ally_units.iter().any(|&a| { let x = &self.units[a]; !(x.alive || x.removed || (x.kind != Kind::Op && x.kind != Kind::Token)) && self.rest_tile(a) == (r, c) })
    }
    /// restTile(u): a down operator's body tile (else where it is), else its home
    pub fn rest_tile(&self, u: UId) -> (i32, i32) {
        let x = &self.units[u];
        if self.is_down(u) { x.body.unwrap_or((x.tile_r, x.tile_c)) } else { (x.home_r, x.home_c) }
    }
    /// downOn(r, c, except): a down operator lying on (r, c)
    pub fn down_on(&self, r: i32, c: i32, except: Option<UId>) -> bool {
        self.ally_units.iter().any(|&a| Some(a) != except && self.is_down(a) && { let x = &self.units[a]; x.body.unwrap_or((x.tile_r, x.tile_c)) == (r, c) })
    }
    /// economy.js _bountyPayee(unit, killer): the killing ally's owner, else the bounty's / unit's owner, else the tile's half
    pub fn bounty_payee(&mut self, unit: UId, killer: Option<UId>) -> Option<String> {
        if let Some(k) = killer { if self.units[k].side == Side::Ally { if let Some(o) = self.units[k].owner_id.clone() { if self.pp(Some(&o)).is_some() { return Some(o); } } } }
        let owner = self.units[unit].bounty.get("ownerPlayerId").and_then(|x| x.as_str()).map(|s| s.to_string()).or(self.units[unit].owner_id.clone());
        if let Some(o) = owner { if self.pp(Some(&o)).is_some() { return Some(o); } }
        let (r, c) = (crate::jsmath::round(self.units[unit].y), crate::jsmath::round(self.units[unit].x));
        self.owner_for_tile(Some((r, c)))
    }
    /// economy.js addCoins(playerId, n)
    pub fn add_coins(&mut self, pid: Option<&str>, n: f64) -> f64 {
        if !(n > 0.0) || !n.is_finite() { return 0.0; }
        match self.pp(pid) { Some(pp) => { pp.coins += n; n } None => 0.0 }
    }
}
