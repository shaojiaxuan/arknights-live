//! battle/summons.js spawnToken, battle/deploy.js redeploy, battle/tiles.js findTacticalPoint / groundPathTiles and
//! battle/economy.js addDp.
use super::content::Kit;
use super::deploy::DeployOpts;
use super::hooks::Owner;
use super::unit::*;
use super::{Battle, COLS};
use crate::game::Dir;
use std::collections::HashSet;

#[derive(Default)]
pub struct SpawnOpts { pub kit: Option<Kit>, pub def: Option<std::rc::Rc<super::defs::OpDef>>, pub any_source: bool, pub stats: Vec<(String, f64)>, pub duration: Option<f64>, pub untargetable: bool,
    /// opts.dir: the summon's facing (else its owner's)
    pub dir: Option<Dir> }

/// simdata.js normalizeToken(id, inline) for an inline def without variants (stats via normStats)
pub fn normalize_inline_token(id: &str, t: &serde_json::Value) -> super::defs::OpDef {
    use serde_json::json;
    let st = t.get("stats").cloned().unwrap_or(json!({}));
    let n = |v: Option<&serde_json::Value>, d: f64| super::content::kits::num(v, d);
    let g = |a: &str, b: &str| st.get(a).filter(|x| !x.is_null()).or(st.get(b));
    let aspd = n(g("attackSpeed", "aspd"), 100.0);
    let stats = json!({
        "maxHp": crate::jsmath::max(1.0, n(g("maxHp", "hp"), 1000.0)), "atk": crate::jsmath::max(0.0, n(st.get("atk"), 0.0)), "def": crate::jsmath::max(0.0, n(st.get("def"), 0.0)),
        "res": crate::jsmath::max(0.0, n(st.get("magicResistance").filter(|x| !x.is_null()).or(st.get("res")).filter(|x| !x.is_null()).or(st.get("resistance")), 0.0)),
        "aspd": if aspd == 0.0 || aspd.is_nan() { 100.0 } else { aspd }, "bat": crate::jsmath::max(0.05, n(g("baseAttackTime", "bat"), 1.0)),
        "blockCnt": crate::jsmath::max(0.0, n(g("blockCnt", "block"), 1.0)), "cost": crate::jsmath::max(0.0, n(st.get("cost"), 10.0)),
        "respawnTime": crate::jsmath::max(0.0, n(g("respawnTime", "redeploy"), 70.0)), "spRecovery": n(g("spRecoveryPerSec", "spRecovery"), 1.0),
        "tauntLevel": n(g("tauntLevel", "taunt"), 0.0), "massLevel": n(g("massLevel", "mass"), 0.0), "hpRecoveryPerSec": n(st.get("hpRecoveryPerSec"), 0.0), "moveSpeed": n(st.get("moveSpeed"), 1.0),
    });
    if t.get("skill").map(|x| !x.is_null()).unwrap_or(false) || t.get("trait").map(|x| !x.is_null()).unwrap_or(false) { todo!("normalizeToken of an inline def with skill / trait"); }
    // chess/token records carry a talent array; enemy-shaped records (谢拉格's 雪山巨人 enemy_9024_acsgnt) one `{ bb, bbStr }` object
    let talents: Vec<serde_json::Value> = match t.get("talents") { Some(serde_json::Value::Array(a)) => a.clone(), Some(o @ serde_json::Value::Object(_)) => vec![o.clone()], _ => vec![] }
        .into_iter().filter(|x| x.is_object()).map(|x| {
            if x.get("bb").is_none() && x.get("blackboard").is_some() { todo!("normalizeToken talent with a blackboard list (flattenBlackboard)"); }
            json!({ "name": x.get("name").cloned().unwrap_or(json!("")), "description": x.get("desc").or(x.get("description")).cloned().unwrap_or(json!("")),
                "bb": x.get("bb").cloned().unwrap_or(json!({})), "bbStr": x.get("bbStr").cloned().unwrap_or(json!({})), "rangeGrid": x.get("rangeGrid").cloned().unwrap_or(serde_json::Value::Null),
                "tokenKey": x.get("tokenKey").cloned().unwrap_or(serde_json::Value::Null) })
        }).collect();
    let desc = t.get("description").or(t.get("desc")).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let dmg = match t.get("dmgType").and_then(|x| x.as_str()) { Some(d) => match d { "phys" | "arts" | "true" | "heal" => d.to_string(), o => todo!("normDmgType {}", o) }, None => if desc.contains("法术") { "arts" } else if desc.contains("真实") { "true" } else if desc.contains("恢复") || desc.contains("治疗") { "heal" } else { "phys" }.into() };
    let v = json!({
        "type": "token", "id": id, "baseId": id, "golden": false, "name": t.get("name").cloned().unwrap_or(json!(id)), "charId": id, "tier": n(t.get("tier"), 1.0), "rarity": 1,
        "profession": t.get("profession").and_then(|x| x.as_str()).unwrap_or("TOKEN").to_uppercase(), "subProf": t.get("subProfessionId").or(t.get("subProf")).cloned().unwrap_or(serde_json::Value::Null),
        "position": t.get("position").and_then(|x| x.as_str()).unwrap_or("MELEE").to_uppercase(), "bonds": [], "stats": stats,
        "rangeGrid": t.get("rangeGrid").cloned().unwrap_or(json!([[0, 0], [0, 1]])), "dmgType": dmg,
        "attackKind": t.get("attackKind").and_then(|x| x.as_str()).map(|s| s.to_lowercase()), "projectile": t.get("projectile").cloned().unwrap_or(serde_json::Value::Null),
        "canHitFly": t.get("canHitFly").cloned().unwrap_or(serde_json::Value::Null), "targetPriority": t.get("targetPriority").cloned().unwrap_or(serde_json::Value::Null),
        "untargetable": t.get("untargetable").and_then(|x| x.as_bool()).unwrap_or(desc.contains("不会受到攻击") || desc.contains("不会成为")),
        "abnormal": [], "immune": [], "trait": desc, "traitBb": {}, "skill": null, "talents": talents, "tokens": [], "count": n(t.get("count"), 1.0), "sources": null,
        "spine": id, "avatar": id, "raw": t,
    });
    super::defs::OpDef::from(&v)
}

/// dir.js toLocal(dRow, dCol, d) = localOrder: an absolute delta in the facing-RIGHT frame of `d`
pub fn local_order(ar: i32, ac: i32, d: Dir) -> (i32, i32) {
    match d { Dir::Up => (-ac, ar), Dir::Left => (-ar, -ac), Dir::Down => (ac, -ar), Dir::Right => (ar, ac) }
}
/// dir.js localBefore(a, b): lexicographic a < b (b none ⇒ true)
pub fn local_before(a: (i32, i32), b: Option<(i32, i32)>) -> bool {
    match b { None => true, Some(b) => a.0 < b.0 || (a.0 == b.0 && a.1 < b.1) }
}

impl Battle {
    /// economy.js addDp(playerId, n, source): clamped to [0, dpMax] (the resource number is display only)
    pub fn add_dp(&mut self, pid: Option<&str>, n: f64) -> f64 {
        let pi = match self.player_index(pid) { Some(p) => p, None => return 0.0 };
        if !n.is_finite() { return 0.0; }
        let dp = crate::jsmath::max(0.0, crate::jsmath::min(self.flags.dp_max, self.players[pi].dp + n));
        self.players[pi].dp = dp;
        dp
    }

    /// redeploy(unit, { free, tile, keepSp }): a dead (or retreated) ally back on its rest tile at once
    pub fn redeploy(&mut self, unit: UId, free: bool, tile: Option<(i32, i32)>, keep_sp: bool) -> bool {
        { let x = &self.units[unit]; if x.side != Side::Ally || x.alive || x.removed { return false; } }
        let mut at = None;
        if let Some(t) = tile {
            if !self.grid.in_rect(t.0, t.1) { return false; }
            at = Some(t);
        } else {
            let rest = self.rest_tile(unit);
            if rest != (self.units[unit].home_r, self.units[unit].home_c) { at = Some(rest); }
        }
        let (kr, kc) = at.unwrap_or((self.units[unit].home_r, self.units[unit].home_c));
        if let Some(o) = self.occ[(kr * COLS + kc) as usize] { if self.units[o].alive && o != unit { return false; } }
        if let Some((r, c)) = at { if self.down_on(r, c, Some(unit)) { return false; } }
        let oid = self.units[unit].owner_id.clone();
        let pi = self.player_index(oid.as_deref());
        // (reads u.s.costMul even when free: the lazy recalc)
        let cm = self.units[unit].s().cost_mul;
        let cost = self.units[unit].base.cost * cm;
        let mut paid = 0.0;
        if !free {
            let pi = match pi { Some(p) if self.players[p].dp + 1e-9 >= cost => p, _ => return false };
            paid = crate::jsmath::min(self.players[pi].dp, cost);
            self.players[pi].dp = crate::jsmath::max(0.0, self.players[pi].dp - cost);
        }
        let keep = if keep_sp { match self.units[unit].skill.as_ref() { Some(sk) if !sk.no_skill && sk.kind != "passive" => Some((sk.sp, sk.charges)), _ => None } } else { None };
        if self.deploy(unit, DeployOpts { initial: false, tile: at, keep_sp: keep, ..Default::default() }) { return true; }
        if paid > 0.0 { if let Some(pi) = pi { self.players[pi].dp = crate::jsmath::min(self.flags.dp_max, self.players[pi].dp + paid); } }
        false
    }

    /// spawnToken(owner, tokenId, row, col, { kit }) for an ally owner unit (the owner's loadout variant of the token)
    pub fn spawn_token(&mut self, owner: UId, token_id: &str, row: i32, col: i32, kit: Option<Kit>) -> Option<UId> {
        self.spawn_token_with(owner, token_id, row, col, SpawnOpts { kit, ..Default::default() })
    }
    /// spawnToken(owner, tokenId, row, col, opts): opts.def (an inline def, normalizeToken), opts.anySource, opts.stats, opts.kit
    pub fn spawn_token_with(&mut self, owner: UId, token_id: &str, row: i32, col: i32, o: SpawnOpts) -> Option<UId> {
        let pid = self.units[owner].owner_id.clone();
        let pi = self.player_index(pid.as_deref()).or(self.units[owner].player);
        let inline = o.def.is_some();
        let def = match o.def { Some(d) => d, None => { let odef = self.units[owner].def.op_rc(); match self.data.get_token_of(token_id, &odef) { Some(d) => d, None => return None } } };
        let skill_default = self.units[owner].def.op().v.get("loadout").and_then(|l| l.get("skillIsDefault")).and_then(|x| x.as_bool());
        if !inline && !o.any_source && skill_default == Some(false) {
            let src = def.v.get("sources").and_then(|x| x.as_array()).cloned();
            let ok = match src { None => true, Some(a) => a.iter().any(|x| x == "skill" || x == "talent") };
            if !ok { todo!("producesToken: owner variants of {} (data.rawToken)", token_id); }
        }
        if !self.grid.in_rect(row, col) { return None; }
        if let Some(oc) = self.occ[(row * COLS + col) as usize] { if self.units[oc].alive { return None; } }
        let dir = o.dir.unwrap_or(self.units[owner].dir);
        let skin = self.units[owner].skin.clone();
        let u = self.make_ally(pi, def, Kind::Token, row, col, None, dir, skin);
        self.units[u].owner_unit = Some(owner);
        for (k, v) in &o.stats {
            if !v.is_finite() { continue; }
            let b = &mut self.units[u].base;
            match k.as_str() { "maxHp" => b.max_hp = *v, "atk" => b.atk = *v, "def" => b.def = *v, "blockCnt" => b.block_cnt = *v, "res" => b.res = *v, o => todo!("spawnToken stats key {}", o) }
        }
        self.setup_unit_with(u, o.kit);
        if o.untargetable { let mut bs = BuffSpec::new("trait:untargetable"); bs.flags = Some(Flags::of(&["untargetable"])); bs.persist = true; bs.allow_dead = true; self.add_buff(u, bs); }
        if !self.deploy(u, DeployOpts::default()) {
            self.units[u].removed = true;
            self.off_owner(&Owner::Unit(u));
            return None;
        }
        if let Some(d) = o.duration.filter(|d| *d > 0.0 && d.is_finite()) {
            self.after(d, std::rc::Rc::new(move |bt: &mut Battle, _s: &super::hooks::SchedRef| { if bt.units[u].alive { bt.retreat(u, "expired", true, false); } }), Owner::Unit(u), false);
        }
        Some(u)
    }
    /// queries.js unitsInGrid(unit, grid, { side }): units of `side` whose body is on the grid around the unit
    pub fn units_in_grid(&mut self, unit: UId, grid: &[(f64, f64)], side: Side) -> Vec<UId> {
        let keys = { let x = &self.units[unit]; super::queries::absolute_range_keys(grid, crate::jsmath::round(x.y) as i32, crate::jsmath::round(x.x) as i32, x.dir, 0.0) };
        if self.units[unit].profile.as_ref().map(|p| p.range_tiles).unwrap_or(false) { todo!("unitsInGrid with rangeTiles (bodyInKeys)"); }
        let list: Vec<UId> = if side == Side::Enemy { self.enemies.clone() } else { self.ally_units.clone() };
        list.into_iter().filter(|&x| { let y = &self.units[x]; y.alive && y.deployed && !y.hidden } ).filter(|&x| super::content::kits::body_in_range(self, x, &keys)).collect()
    }

    /// queries.js setExtraRange(unit, keys): extra targetable tiles merged into the range until set again
    pub fn set_extra_range(&mut self, u: UId, keys: Option<Vec<i32>>) -> bool {
        if self.units[u].side != Side::Ally { return false; }
        let mut out: Vec<i32> = vec![];
        for k in keys.unwrap_or_default() { if k >= 0 && k < super::ROWS * COLS && !out.contains(&k) { out.push(k); } }
        if out.is_empty() { self.units[u].mem.remove("_extraRangeKeys"); } else { self.units[u].mem.insert("_extraRangeKeys".into(), serde_json::json!(out)); }
        if self.units[u].alive && self.units[u].deployed { self.refresh_range(u); }
        true
    }

    /// tiles.js findTacticalPoint(unit): a free walkable ground tile of the initial range, an enemy ground path first,
    /// then the nearest (Chebyshev + 0.01 × sideways), then the lowest local offset
    pub fn find_tactical_point(&mut self, unit: UId) -> Option<(i32, i32)> {
        let on_path = self.ground_path_tiles();
        let keys = { let x = &self.units[unit]; x.base_range_keys.clone().unwrap_or_else(|| x.range_keys.clone()) };
        let (tr, tc, dir) = { let x = &self.units[unit]; (x.tile_r, x.tile_c, x.dir) };
        let mut best = None; let mut bp = 2; let mut bd = f64::INFINITY; let mut bo: Option<(i32, i32)> = None;
        for k in keys {
            let (r, c) = (k / COLS, k % COLS);
            if !self.grid.ground_passable(r, c, false) || !self.grid.can_stand(r, c, false) { continue; }
            if self.is_reserved_tile(r, c) { continue; }
            let o = local_order(r - tr, c - tc, dir);
            let d = ((r - tr).abs().max((c - tc).abs())) as f64 + 0.01 * (o.0.abs() as f64);
            if !(d > 0.0) { continue; }
            let p = if on_path.contains(&k) { 0 } else { 1 };
            if p < bp || (p == bp && (d < bd - 1e-9 || ((d - bd).abs() <= 1e-9 && local_before(o, bo)))) { bp = p; bd = d; bo = Some(o); best = Some((r, c)); }
        }
        best
    }

    /// tiles.js groundPathTiles(): the ground tiles of the non-FLY routes the wave uses, cached per grid version
    pub fn ground_path_tiles(&mut self) -> HashSet<i32> {
        let ver = self.grid.version;
        let before = self.path_routes_used.len();
        for p in &self.pending { if p.route.is_null() { self.path_routes_used.insert(p.route_index); } }
        if let Some((v, set)) = &self.path_tiles { if *v == ver && self.path_routes_used.len() == before { return set.clone(); } }
        let mut set = HashSet::new();
        let r = self.rect;
        let clamp_pt = |p: (f64, f64)| ((r.r0 as f64).max((r.r1 as f64).min(crate::jsmath::round(p.0))) as i32, (r.c0 as f64).max((r.c1 as f64).min(crate::jsmath::round(p.1))) as i32);
        let ok = |p: (f64, f64)| p.0.is_finite() && p.1.is_finite();
        let walk = |rt: &super::ai::RouteSpec| rt.motion != "FLY" && rt.start.map(ok).unwrap_or(false);
        let any = self.path_routes_used.iter().any(|&i| i >= 0 && self.routes.get(i as usize).map(walk).unwrap_or(false));
        for (i, route) in self.routes.iter().enumerate() {
            if !walk(route) || (any && !self.path_routes_used.contains(&(i as i64))) { continue; }
            let mut pts = vec![clamp_pt(route.start.unwrap())];
            for cp in &route.checkpoints { if (cp.typ == "MOVE" || cp.typ == "APPEAR") && ok(cp.pos) { pts.push(clamp_pt(cp.pos)); } }
            if let Some(e) = route.end { if ok(e) { pts.push(clamp_pt(e)); } }
            for j in 1..pts.len() {
                let (a, b) = (pts[j - 1], pts[j]);
                let p = self.grid.find_path(a.0, a.1, b.0, b.1).or_else(|| self.grid.find_path_ign(a.0, a.1, b.0, b.1, true));
                for (rr, cc) in p.unwrap_or_default() { set.insert(rr * COLS + cc); }
            }
        }
        self.path_tiles = Some((ver, set.clone()));
        set
    }
}
