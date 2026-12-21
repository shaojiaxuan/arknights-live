//! server/sim/battle/spawns.js: the spawn queue, routes, tile owners, spawnEnemy, hidden enemies, clamp, compaction.
use super::hooks::Ctx;
use super::unit::*;
use super::{fin, Battle, Pending, FIELD_EDGE_INSET, MAX_ALIVE_ENEMIES};
use serde_json::Value;

fn pos_of(v: Option<&Value>) -> Option<(f64, f64)> { let a = v?.as_array()?; Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)) }

impl Battle {
    /// _queueSpawn(s, precount)
    pub fn queue_spawn(&mut self, s: &Value, precount: bool) {
        if s.get("time").and_then(|x| x.as_f64()) == Some(f64::INFINITY) { return; }
        let count = { let c = fin(s.get("count"), 1.0).floor(); (MAX_ALIVE_ENEMIES as f64).min(crate::jsmath::max(1.0, if c == 0.0 || c.is_nan() { 1.0 } else { c })) as usize };
        let interval = crate::jsmath::max(0.0, fin(s.get("interval"), 0.0));
        let key = s.get("enemyKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let def = self.data.get_enemy(&key);
        let ostr = |k: &str| s.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
        for i in 0..count {
            self.spawn_seq += 1;
            let mut p = Pending {
                time: crate::jsmath::max(0.0, fin(s.get("time"), 0.0)) + i as f64 * interval, enemy_key: key.clone(),
                route_index: s.get("routeIndex").and_then(|x| x.as_i64()).unwrap_or(0), route: s.get("route").cloned().unwrap_or(Value::Null),
                mods: s.get("mods").cloned().unwrap_or(Value::Null), source_player_id: ostr("sourcePlayerId"), bounty: s.get("bounty").cloned().unwrap_or(Value::Null),
                tag: ostr("tag"), owner_player_id: ostr("ownerPlayerId"), pos: pos_of(s.get("pos")), seq: self.spawn_seq,
                count_in_total: s.get("countInTotal").and_then(|x| x.as_bool()), counted: false, in_total: false, precounted: false,
            };
            p.counted = p.count_in_total.unwrap_or(!def.as_ref().map(|d| d.not_count_in_total).unwrap_or(false) && p.tag.as_deref() != Some("boss") && p.tag.as_deref() != Some("part"));
            p.in_total = p.counted;
            if precount && p.in_total {
                self.total += 1.0;
                let start = p.pos.or_else(|| self.route_for(p.route_index, &p.route).and_then(|r| r.start));
                let owner = p.owner_player_id.clone().or_else(|| self.owner_for_tile(start));
                if let Some(pp) = self.pp(owner.as_deref()) { pp.total += 1.0; }
                p.precounted = true;
            }
            self.pending.push(p);
        }
    }
    /// _processSpawns()
    #[inline(never)] pub fn process_spawns(&mut self) {
        let now = self.time + 1e-9;
        while !self.pending.is_empty() && self.pending[0].time <= now {
            let p = self.pending.remove(0);
            self.safe("spawnEnemy", |b| b.spawn_enemy(&p.enemy_key.clone(), &p, true));
        }
    }
    /// _routeFor(idx, explicit)
    pub fn route_for(&mut self, idx: i64, explicit: &Value) -> Option<super::ai::RouteSpec> {
        if !explicit.is_null() { return Some(super::ai::normalize_route(explicit)); }
        if let Some(r) = self.routes.get(idx as usize).or(self.routes.first()) { return Some(r.clone()); }
        self.default_route()
    }
    fn default_route(&mut self) -> Option<super::ai::RouteSpec> {
        if let Some(d) = &self.def_route { return d.clone(); }
        let starts = self.grid.special_tiles("start"); let ends = self.grid.special_tiles("end");
        let d = if !starts.is_empty() && !ends.is_empty() { Some(super::ai::RouteSpec { motion: "WALK".into(), start: Some((starts[0].0 as f64, starts[0].1 as f64)), end: Some((ends[0].0 as f64, ends[0].1 as f64)), checkpoints: vec![] }) } else { None };
        self.def_route = Some(d.clone());
        d
    }
    /// _ownerForTile(tile)
    pub fn owner_for_tile(&self, tile: Option<(f64, f64)>) -> Option<String> {
        if self.players.is_empty() { return None; }
        let t = match tile { Some(t) if self.players.len() > 1 => t, _ => return Some(self.players[0].player_id.clone()) };
        let half = if t.1 >= 11.0 { 'R' } else { 'L' };
        Some(self.players.iter().find(|p| p.half == half).unwrap_or(&self.players[0]).player_id.clone())
    }
    /// spawnEnemy(key, opts) for a queued spawn (`_scheduled`)
    pub fn spawn_enemy(&mut self, key: &str, p: &Pending, scheduled: bool) -> Option<UId> { self.spawn_enemy_def(key, p, scheduled, None) }
    /// spawnEnemy(key, { def, … }): `inline` = opts.def, an inline record for a key absent from the data (normalizeEnemy)
    pub fn spawn_enemy_def(&mut self, key: &str, p: &Pending, scheduled: bool, inline: Option<&Value>) -> Option<UId> {
        if self.enemies.len() >= MAX_ALIVE_ENEMIES { todo!("MAX_ALIVE_ENEMIES"); }
        let def = match inline.filter(|d| d.is_object()).map(|d| std::rc::Rc::new(super::defs::normalize_enemy(key, d))).or_else(|| self.data.get_enemy(key)) { Some(d) => d, None => todo!("unknown enemy {}", key) };
        let ov = self.enemy_overrides.get(&def.key).or_else(|| self.enemy_overrides.get(key)).cloned();
        let def = if let Some(st) = ov.as_ref().and_then(|o| o.get("stats")).filter(|x| x.is_object()) {
            let mut d = (*def).clone();
            d.max_hp = crate::jsmath::max(1.0, fin(st.get("maxHp").or(st.get("hp")), d.max_hp)); d.atk = crate::jsmath::max(0.0, fin(st.get("atk"), d.atk));
            d.def = crate::jsmath::max(0.0, fin(st.get("def"), d.def)); d.res = crate::jsmath::max(0.0, fin(st.get("res"), d.res));
            d.move_speed = crate::jsmath::max(0.0, fin(st.get("moveSpeed"), d.move_speed)); d.bat = crate::jsmath::max(0.1, fin(st.get("bat"), d.bat));
            let preserve_zero = crate::realfix::on(crate::realfix::ZEROSTATS);
            d.aspd = { let a = fin(st.get("aspd"), d.aspd); if (!preserve_zero && a == 0.0) || a.is_nan() { d.aspd } else { a } };
            d.range_radius = crate::jsmath::max(0.0, fin(st.get("rangeRadius"), d.range_radius)); d.mass_level = fin(st.get("massLevel"), d.mass_level);
            d.lpr = fin(st.get("lpr"), d.lpr); d.block_cnt = crate::jsmath::max(if preserve_zero { 0.0 } else { 1.0 }, fin(st.get("blockCnt"), d.block_cnt));
            std::rc::Rc::new(d)
        } else { def };
        let route = self.route_for(p.route_index, &p.route);
        let r = self.rect;
        let mut start = p.pos.or(route.as_ref().and_then(|x| x.start)).unwrap_or((r.r0 as f64, r.c1 as f64));
        if !start.0.is_finite() || !start.1.is_finite() { start = route.as_ref().and_then(|x| x.start).unwrap_or((r.r0 as f64, r.c1 as f64)); }
        start = (crate::jsmath::max(r.r0 as f64 - 0.5, crate::jsmath::min(r.r1 as f64 + 0.5, start.0)), crate::jsmath::max(r.c0 as f64 - 0.5, crate::jsmath::min(r.c1 as f64 + 0.5, start.1)));
        let mm = |v: Option<&Value>, pos: bool| { let n = fin(v, 1.0); if n < 0.0 || (pos && n <= 0.0) { 1.0 } else { n } };
        let m0 = &p.mods;
        // a round effect's enemy_exclude list (mods.roundEnemyExcludeEffect): those enemies take none of the round's HP / ATK /
        // speed multipliers nor its additive attack speed (DEF / RES multipliers still apply)
        let excluded = m0.get("roundEnemyExcludeEffect").filter(|x| crate::jsv::truthy(Some(x))).and_then(|id| id.as_str())
            .and_then(|id| self.data.raw.get("game").and_then(|g| g.get("effects")).and_then(|x| x.get(id)))
            .and_then(|r| r.get("buffs")).and_then(|x| x.get(0)).and_then(|x| x.get("bbStr")).and_then(|x| x.get("enemy_exclude")).and_then(|x| x.as_str())
            .map(|s| s.split('|').any(|k| k == def.key)).unwrap_or(false);
        let none = Value::Null;
        let round = if excluded { &none } else { m0 };
        let (hp_mul, atk_mul, def_mul, res_mul, speed_mul) = (mm(round.get("hpMul"), true), mm(round.get("atkMul"), false), mm(m0.get("defMul"), false), mm(m0.get("resMul"), false), mm(round.get("speedMul"), false));
        let aspd_add = fin(round.get("aspdAdd"), 0.0);
        self.id_seq += 1;
        let mut stats = (def.max_hp * hp_mul, def.atk * atk_mul);
        if crate::realfix::on(crate::realfix::BUFFROUND) && !excluded && (hp_mul != 1.0 || atk_mul != 1.0) {
            if let (Some(ids), Some(effects)) = (crate::teach::real_effect_list(self.round), self.data.raw.get("game").and_then(|g| g.get("effects"))) {
                stats = super::enemy_stats::write_back(effects, ids, key, (def.max_hp, def.atk), (hp_mul, atk_mul));
            }
        }
        let base = Base { max_hp: stats.0, atk: stats.1, def: def.def * def_mul, res: def.res * res_mul, aspd: def.aspd + aspd_add, bat: def.bat, block_cnt: 0.0,
            move_speed: def.move_speed * speed_mul, sp_recovery: 0.0, taunt_level: def.taunt_level, mass_level: def.mass_level, hp_recovery_per_sec: def.hp_recovery_per_sec, cost: 0.0, respawn_time: 0.0, range_radius: def.range_radius };
        let mut e = Unit::new(self.id_seq, Side::Enemy, Kind::Enemy, Def::Enemy(def.clone()), def.key.clone(), def.name.clone(), start.1, start.0, base);
        e.motion = def.motion.clone();
        e.alive = true; e.deployed = true; e.block_weight = def.block_cnt; e.hit_area = super::body::norm_hit_area(&def.hit_area); e.lpr = def.lpr;
        e.mods = p.mods.clone(); e.tag = p.tag.clone(); e.bounty = p.bounty.clone(); e.source_player_id = p.source_player_id.clone();
        e.owner_id = p.owner_player_id.clone().or_else(|| self.owner_for_tile(Some(start)));
        e.spawn_x = e.x; e.spawn_y = e.y;
        self.spawn_seq += 1; e.spawn_seq = self.spawn_seq;
        self.deploy_seq += 1; e.deploy_seq = self.deploy_seq;
        e.deployed_at = self.time; e.atk_cd = 0.0;
        e.eprofile = EnemyProfile { no_attack: def.dmg_type == "none", max_targets: 1.0, atk_scale: 1.0, dmg_type: None, block_free: false };
        e.route = super::ai::RouteState { legs: route.as_ref().map(|rt| super::ai::compile_route(rt, Some(self.rect))).unwrap_or_default(), ..Default::default() };
        if e.route.legs.is_empty() { todo!("enemy without route legs"); }
        e.counted = p.count_in_total.unwrap_or(!def.not_count_in_total && e.tag.as_deref() != Some("boss") && e.tag.as_deref() != Some("part"));
        if self.kind == "unite" && !scheduled { e.unite_runtime = true; }
        // The original wave can contain the same enemy definition. Only a
        // runtime child from the player's own field uses the token action.
        e.unite_token = !scheduled && inline.is_none() && self.kind == "normal"
            && self.mode_id.as_deref() == Some("mode_multi_abyss") && crate::realfix::on(crate::realfix::CHILDSLOT);
        e.in_total = p.in_total && e.counted && scheduled;
        // (opts.inTotal === true only for content spawns; a queued spawn passes its `inTotal` through `{ ...p }`)
        if e.in_total && !p.precounted { todo!("inTotal without precount"); }
        let is_boss_tag = e.tag.as_deref() == Some("boss");
        if is_boss_tag { e.is_boss = true; if self.shared_boss.is_some() { e.boss_pool = true; } }
        let id = self.units.len();
        self.units.push(e);
        if self.units[id].boss_pool { self.sync_boss_hp(id); } else { let mh = self.units[id].s().max_hp; self.units[id].hp = mh; }
        self.enemies.push(id);
        self.ev_spawn(id);
        if self.has_hook("deploy") { let mut c = Ctx { unit: Some(id), initial: false, ..Default::default() }; self.emit("deploy", &mut c); }
        if self.has_hook("enemySpawn") { let mut c = Ctx { enemy: Some(id), ..Default::default() }; self.emit("enemySpawn", &mut c); }
        Some(id)
    }
    /// _setHidden(e, on)
    pub fn set_hidden(&mut self, e: UId, on: bool) {
        if self.units[e].hidden == on { return; }
        self.units[e].hidden = on;
        if on { self.unblock(e); }
    }
    /// _clampPos(e)
    pub fn clamp_pos(&mut self, e: UId) {
        let r = self.rect; let m = 0.5 - FIELD_EDGE_INSET;
        let u = &mut self.units[e];
        if u.x < r.c0 as f64 - m { u.x = r.c0 as f64 - m; }
        if u.x > r.c1 as f64 + m { u.x = r.c1 as f64 + m; }
        if u.y < r.r0 as f64 - m { u.y = r.r0 as f64 - m; }
        if u.y > r.r1 as f64 + m { u.y = r.r1 as f64 + m; }
    }
    /// _compactEnemies()
    #[inline(never)] pub fn compact_enemies(&mut self) {
        if !self.enemies_dirty { return; }
        let units = &self.units;
        self.enemies.retain(|&e| units[e].alive);
        self.enemies_dirty = false;
    }
}
