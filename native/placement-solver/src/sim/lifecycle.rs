//! server/sim/battle/lifecycle.js: start (battle-start deployment), step (the tick order), end checks, BattleResult.
use super::deploy::DeployOpts;
use super::hooks::Ctx;
use super::unit::*;
use super::{Battle, MAX_BATTLE_TIME};
use serde_json::{json, Map, Value};

impl Battle {
    pub fn start(&mut self) {
        if self.started { return; }
        self.started = true;
        self.safe("stageDevices", |b| b.spawn_stage_devices());
        let seq0 = self.deploy_seq;
        let row_bottom_up = super::content::ids::deploy_row_bottom_up(self); // data config.version.rules.deployOrder
        let lists: Vec<Vec<UId>> = (0..self.players.len()).map(|pi| {
            let mirror = self.players[pi].mirror;
            let mut l: Vec<UId> = self.players[pi].units.iter().copied().filter(|&u| matches!(self.units[u].kind, Kind::Op | Kind::Token)).collect();
            let units = &self.units;
            l.sort_by(|&a, &b| {
                let (ua, ub) = (&units[a], &units[b]);
                let col = if mirror { ub.home_c - ua.home_c } else { ua.home_c - ub.home_c };
                let k = if row_bottom_up { (ua.home_r - ub.home_r, col) } else { (col, ub.home_r - ua.home_r) };
                let v = if k.0 != 0 { k.0 } else { k.1 };
                if v != 0 { v.cmp(&0) } else { ua.id.cmp(&ub.id) }
            });
            l
        }).collect();
        self.start_deploying = true;
        for kind in [Kind::Op, Kind::Token] {
            let per: Vec<Vec<UId>> = lists.iter().map(|l| l.iter().copied().filter(|&u| self.units[u].kind == kind && !self.units[u].defer_deploy).collect()).collect();
            let n = per.iter().map(|l| l.len()).max().unwrap_or(0);
            for i in 0..n { for l in &per { if let Some(&u) = l.get(i) { self.safe("initialDeploy", |b| b.deploy(u, DeployOpts { initial: true, ..Default::default() })); } } }
        }
        self.start_deploying = false;
        let mut summons: Vec<UId> = self.ally_units.iter().copied().filter(|&u| { let x = &self.units[u]; x.kind == Kind::Token && x.alive && x.deployed && x.deploy_seq > seq0 }).collect();
        summons.sort_by_key(|&u| self.units[u].deploy_seq);
        for t in summons { self.deploy_seq += 1; self.units[t].aggro_seq = self.deploy_seq as i64; }
        for i in 0..self.ally_units.len() {
            let u = self.ally_units[i];
            if self.units[u].kind == Kind::Op && self.units[u].alive && self.units[u].carry.get("down").and_then(|x| x.as_bool()) == Some(true) { self.safe("forcedExit", |b| { b.units[u].hp = 0.0; b.retreat(u, super::FORCED_EXIT, false, false); }); }
        }
        let mut c = Ctx::default();
        self.emit("battleStart", &mut c);
        // 联防 restores the previous phase's state after the opening effects set the new stats (HP ratio for an operator, SP for
        // every unit; a fractional survivor is not healed)
        if self.kind == "unite" {
            for i in 0..self.ally_units.len() {
                let u = self.ally_units[i];
                let cs = self.units[u].carry.clone();
                if cs.is_null() || cs.get("down").and_then(|x| x.as_bool()) == Some(true) { continue; }
                { let x = &self.units[u]; if !x.alive || !x.deployed || x.deploy_seq <= seq0 { continue; } }
                if self.units[u].kind == Kind::Op { if let Some(h) = cs.get("hpPct").and_then(|x| x.as_f64()).filter(|h| h.is_finite() && *h > 0.0) { let mh = self.units[u].s().max_hp; self.units[u].hp = mh * crate::jsmath::min(1.0, h); } }
                if let Some(sp) = cs.get("sp").and_then(|x| x.as_f64()).filter(|x| x.is_finite()) { if self.units[u].skill.is_some() { self.skill_set_sp_total(u, sp); } }
            }
        }
        for i in 0..self.ally_units.len() {
            let u = self.ally_units[i];
            let un = &self.units[u];
            if un.kind != Kind::Op || un.alive || un.removed || un.remove_reason.as_deref() != Some(super::FORCED_EXIT) { continue; }
            // a battleStart redeploy-time effect covers the operators forced out above: their timer is re-read
            let t = { let x = &mut self.units[u]; x.death_at + crate::jsmath::max(0.0, x.base.respawn_time * x.persist_redeploy_mul * x.s().redeploy_mul) };
            self.units[u].respawn_at = t;
        }
    }

    pub fn step(&mut self) {
        if self.finished || self.stepping { return; }
        self.stepping = true;
        if !self.started && self.phase_ok() { self.start(); }
        let dt = self.dt;
        if self.phase_ok() { self.run_scheduled(); }
        if self.phase_ok() { self.process_spawns(); }
        if self.phase_ok() { for p in self.players.iter_mut() { p.dp = crate::jsmath::min(self.flags.dp_max, p.dp + self.flags.dp_per_sec * dt); } }
        if self.phase_ok() { self.tick_buffs(dt); }
        if self.phase_ok() { super::ai::note_attack_commit(self, dt); }
        if self.phase_ok() {
            let list = self.enemies.clone();
            for e in list { if self.end_req.is_some() { break; } if !self.units[e].alive || self.units[e].kind == Kind::Device { continue; } super::ai::update_enemy(self, e, dt); self.clamp_pos(e); }
        }
        self.compact_enemies();
        if self.phase_ok() { self.build_enemy_index(); }
        if self.phase_ok() {
            let mut i = 0;
            while i < self.ally_units.len() && self.end_req.is_none() {
                let u = self.ally_units[i];
                i += 1;
                if !self.units[u].alive || !self.units[u].deployed { continue; }
                if self.units[u].skill.is_some() { self.skill_tick(u, dt); }
                if self.units[u].alive && self.units[u].kind != Kind::Device { super::ai::update_ally(self, u, dt); }
            }
        }
        if self.phase_ok() { self.emit_rate_changes(); }
        if self.phase_ok() { self.projectiles_update(dt); }
        if self.phase_ok() { self.check_redeploys(); }
        if self.phase_ok() { self.boss_sync(); }
        if self.has_hook("tick") && self.phase_ok() { let mut c = Ctx { dt, ..Default::default() }; self.emit("tick", &mut c); }
        if let Some(pool) = self.shared_boss.as_mut() { pool.close_frame(); }
        self.compact_enemies();
        if !self.to_release.is_empty() { self.release_removed(); }
        if self.end_req.is_none() && !self.finished {
            self.tick_count += 1;
            self.time = self.tick_count as f64 * dt;
            if self.phase_ok() { self.check_end(); }
        }
        self.stepping = false;
        if let Some(r) = self.end_req.clone() { if !self.finished { self.force_end(&r); } }
    }
    fn phase_ok(&self) -> bool { !self.finished && self.end_req.is_none() }

    /// _emitRateChanges(): display only, but it reads `u.s` of every unit whose interval moved
    #[inline(never)] fn emit_rate_changes(&mut self) {
        for u in 0..self.units.len() {
            if !self.units[u].rate_dirty { continue; }
            self.units[u].rate_dirty = false;
            if !self.units[u].alive || !self.units[u].deployed { continue; }
            let iv = self.units[u].s().interval;
            if !(iv > 0.0) { continue; }
            let r = crate::jsmath::round(iv * 1000.0) / 1000.0;
            if self.units[u].rate_sent == Some(r) { continue; }
            self.units[u].rate_sent = Some(r);
        }
    }

    fn check_end(&mut self) {
        if self.finished { return; }
        if self.shared_boss.as_ref().map(|p| p.hp() <= 0.0).unwrap_or(false) { self.finish("cleared"); return; }
        // a boss / hidden field with a shared pool ends only when the pool is empty or the match forces an end
        let pool_holds = self.shared_boss.is_some() && (self.kind == "boss" || self.kind == "hidden");
        if pool_holds || !self.pending.is_empty() || !self.started || self.any_enemy_alive() {} else if !self.has_pending_enemy_schedules() { self.finish("cleared"); return; }
        if self.time >= self.time_limit - 1e-9 { self.timeout(); return; }
        if self.time >= MAX_BATTLE_TIME { self.timeout(); }
    }
    fn any_enemy_alive(&self) -> bool { self.enemies.iter().any(|&e| self.units[e].alive && self.units[e].kind != Kind::Device) }
    fn timeout(&mut self) {
        let mut __li = 0usize;
        while __li < self.enemies.len() { let e = self.enemies[__li]; __li += 1;
            let u = &self.units[e];
            if !u.alive || u.is_boss || crate::jsv::truthy(u.mem.get("noLeak")) { continue; }
            self.record_leak(e, true);
        }
        self.unspawned = vec![];
        let pend = std::mem::take(&mut self.pending);
        for p in pend {
            if p.precounted {
                self.total -= 1.0;
                let start = p.pos.or_else(|| self.route_for(p.route_index, &p.route).and_then(|r| r.start));
                let owner = p.owner_player_id.clone().or_else(|| self.owner_for_tile(start));
                if let Some(pp) = self.pp(owner.as_deref()) { pp.total -= 1.0; }
            }
            self.unspawned.push(json!({ "enemyKey": p.enemy_key, "time": p.time, "tag": p.tag, "sourcePlayerId": p.source_player_id }));
        }
        self.finish("timeout");
    }
    pub fn force_end(&mut self, reason: &str) {
        if self.finished { return; }
        if self.stepping { if self.end_req.is_none() { self.end_req = Some(reason.into()); } return; }
        self.end_req = None;
        if !self.started { self.start(); }
        if self.finished { return; }
        if reason == "timeout" { self.timeout(); } else { self.finish("forced"); }
    }
    fn finish(&mut self, reason: &str) {
        if self.finished { return; }
        self.finished = true;
        self.reason = Some(reason.into());
        self.end_req = None;
        let res = self.build_result();
        self.result = Some(res.clone());
        let mut c = Ctx { result: Some(res), ..Default::default() };
        self.emit("battleEnd", &mut c);
        if let Some(r) = c.result.take() { self.result = Some(r); }
        for pp in self.per_player.iter_mut() { pp.perfect = !pp.leaked.iter().any(|l| l.get("counted").and_then(|x| x.as_bool()) != Some(false)); }
        self.projectiles_clear();
    }
    /// _buildResult(): reads `u.s.maxHp` of every operator (a lazy recalc)
    pub fn build_result(&mut self) -> Value {
        let mut per = Map::new();
        for pi in 0..self.players.len() {
            let pid = self.players[pi].player_id.clone();
            let units = self.players[pi].units.clone();
            {
                let pp = &mut self.per_player[pi];
                pp.perfect = !pp.leaked.iter().any(|l| l.get("counted").and_then(|x| x.as_bool()) != Some(false));
                pp.resolved = pp.total.min(pp.killed_in_total + pp.leaked_in_total);
            }
            let credited = units.iter().fold(0.0, |n, &u| n + self.units[u].ustats.kills);
            let mut ends = vec![];
            for &u in &units {
                let k = self.units[u].kind;
                if !(k == Kind::Op || (k == Kind::Token && self.units[u].uid.is_some())) { continue; }
                let alive = self.units[u].alive;
                let mh = self.units[u].s().max_hp;
                let hp_pct = if alive { crate::jsmath::max(0.0, crate::jsmath::min(1.0, self.units[u].hp / mh)) } else { 0.0 };
                let sp = self.skill_sp_total_report(u);
                ends.push(json!({ "uid": self.units[u].uid, "id": self.units[u].id, "defId": self.units[u].def_id, "hpPct": hp_pct, "sp": sp,
                    "skillActive": self.units[u].skill.as_ref().map(|s| s.active && s.kind != "passive").unwrap_or(false), "alive": alive }));
            }
            let stats: Vec<Value> = units.iter().map(|&u| { let x = &self.units[u]; json!({ "id": x.id, "uid": x.uid, "defId": x.def_id, "name": x.name,
                "kind": match x.kind { Kind::Op => "op", Kind::Token => "token", Kind::Enemy => "enemy", Kind::Device => "device" },
                "dmg": crate::jsmath::round(x.ustats.dmg), "kills": x.ustats.kills, "heal": crate::jsmath::round(x.ustats.heal), "taken": crate::jsmath::round(x.ustats.taken), "attacks": x.ustats.attacks }) }).collect();
            let pp = &mut self.per_player[pi];
            pp.credited_kills = credited; pp.units_end = ends; pp.unit_stats = stats;
            per.insert(pid.clone(), json!({ "killed": pp.killed, "total": pp.total, "leaked": pp.leaked, "perfect": pp.perfect, "killedInTotal": pp.killed_in_total,
                "leakedInTotal": pp.leaked_in_total, "layerGains": pp.layer_gains, "coins": pp.coins, "damageDealt": pp.damage_dealt, "bossDamage": pp.boss_damage,
                "healingDone": pp.healing_done, "deaths": pp.deaths, "unitsEnd": pp.units_end, "unitStats": pp.unit_stats }));
            // pp.tempLayerGains is created by the first addTempLayers (before resolved / creditedKills are written)
            let o = per.get_mut(&pid).unwrap().as_object_mut().unwrap();
            if !pp.temp_layer_gains.is_empty() { o.insert("tempLayerGains".into(), Value::Object(pp.temp_layer_gains.clone())); }
            o.insert("resolved".into(), json!(pp.resolved)); o.insert("creditedKills".into(), json!(pp.credited_kills));
        }
        json!({ "time": crate::jsmath::round(self.time * 1000.0) / 1000.0, "reason": self.reason, "perPlayer": per, "killed": self.killed, "total": self.total,
            "resolved": self.total.min(self.killed_in_total + self.leaked_in_total), "errors": self.error_count })
    }
    /// summons.js _spawnStageDevices(): platforms / mounds become obstacles, crates spawn as devices
    fn spawn_stage_devices(&mut self) {
        let devs = self.stage.devices.clone();
        for d in devs {
            let act = d.raw.get("active").and_then(|x| x.as_bool()).unwrap_or(!d.hidden && d.active);
            if !act { continue; }
            let (r, c) = (d.row as i32, d.col as i32);
            if matches!(d.role.as_deref(), Some("platform") | Some("mound")) {
                // 射击台 / mounds: hard-block ground movement; an operator on one is elevated (battle._elevated)
                if !self.grid.in_rect(r, c) { continue; }
                self.grid.set_obstacle_on(r, c, true, false);
                let k = (r * super::COLS + c) as u64;
                let e = self.mem.entry("_elevated".to_string()).or_insert_with(|| serde_json::Value::Array(vec![]));
                if let Some(a) = e.as_array_mut() { if !a.iter().any(|x| x.as_u64() == Some(k)) { a.push(k.into()); } }
                continue;
            }
            let spec = if d.key == "trap_1105_accrate" { Some((100.0, "阻隔工事".to_string())) } else if d.role.as_deref() == Some("crate") { Some((d.stats.get("maxHp").and_then(|x| x.as_f64()).unwrap_or(100.0), d.name.clone())) } else { None };
            let (hp, name) = match spec { Some(s) => s, None => continue };
            if !self.grid.in_rect(r, c) { continue; }
            if self.occ[(r * super::COLS + c) as usize].is_some() { continue; }
            self.spawn_device(&d.key, r, c, hp, true, &name);
        }
    }
    /// summons.js spawnDevice(key, row, col, { hp, obstacle, name })
    pub fn spawn_device(&mut self, key: &str, row: i32, col: i32, hp: f64, obstacle: bool, name: &str) -> Option<UId> { self.spawn_device_ex(key, row, col, hp, obstacle, name, 99.0) }
    /// spawnDevice(key, row, col, { hp, obstacle, name, blockCnt }) (atk 0)
    pub fn spawn_device_ex(&mut self, key: &str, row: i32, col: i32, hp: f64, obstacle: bool, name: &str, block_cnt: f64) -> Option<UId> {
        if !self.grid.in_rect(row, col) { return None; }
        if let Some(o) = self.occ[(row * super::COLS + col) as usize] { if self.units[o].alive { return None; } }
        if self.down_on(row, col, None) { return None; }
        let def = serde_json::json!({ "type": "device", "id": key, "baseId": key, "name": name, "tier": 0, "golden": false, "profession": "DEVICE", "subProf": null,
            "stats": { "maxHp": if hp > 0.0 { hp } else { 100.0 }, "atk": 0, "def": 0, "res": 0, "aspd": 100, "bat": 1, "blockCnt": crate::jsmath::max(0.0, if block_cnt.is_finite() { block_cnt } else { 99.0 }), "cost": 0, "respawnTime": 0, "spRecovery": 0, "tauntLevel": -1, "massLevel": 0, "hpRecoveryPerSec": 0 },
            "rangeGrid": [[0, 0]], "skill": null, "talents": [], "spine": key, "avatar": key });
        let u = self.make_ally(None, std::rc::Rc::new(super::defs::OpDef::from(&def)), Kind::Device, row, col, None, crate::game::Dir::Right, serde_json::Value::Null);
        self.units[u].owner_id = None;
        self.units[u].kit = Some(std::rc::Rc::new(super::content::Kit::default()));
        self.units[u].profile = Some(std::rc::Rc::new(super::professions::Profile { pid: super::professions::new_pid(), no_attack: true, max_targets: 0.0, ..Default::default() }));
        let sk = super::skills::SkillRuntime::new(self, u, None, None);
        self.units[u].skill = Some(Box::new(sk));
        if obstacle { self.units[u].mem.insert("obstacle".into(), true.into()); }
        self.deploy_seq += 1;
        let (ds, t) = (self.deploy_seq, self.time);
        { let un = &mut self.units[u]; un.alive = true; un.deployed = true; un.ground = true; un.mark_dirty(); un.hp = un.s().max_hp; un.deploy_seq = ds; un.aggro_seq = ds as i64; un.deployed_at = t; un.range_keys = vec![]; }
        self.occ[(row * super::COLS + col) as usize] = Some(u);
        if obstacle { self.grid.set_obstacle_on(row, col, true, true); }
        self.ev_spawn(u);
        if self.has_hook("deploy") { let mut c = Ctx { unit: Some(u), initial: !self.started, ..Default::default() }; self.emit("deploy", &mut c); }
        Some(u)
    }
    /// FNV-1a digest of the state (tools/jsref.mjs digest — the differential test's per-tick hash)
    pub fn digest(&self) -> u32 {
        let mut h: u32 = 2166136261;
        let mut mix = |x: f64| { for b in x.to_le_bytes() { h ^= b as u32; h = h.wrapping_mul(16777619); } };
        mix(self.tick_count as f64);
        for u in &self.units {
            mix(u.id as f64); mix(if u.alive { 1.0 } else { 0.0 }); mix(if u.deployed { 1.0 } else { 0.0 });
            mix(u.x); mix(u.y); mix(u.hp); mix(u.skill.as_ref().map(|s| s.sp).unwrap_or(-1.0)); mix(u.buffs.len() as f64);
        }
        for p in &self.players { mix(p.dp); }
        h
    }
}
