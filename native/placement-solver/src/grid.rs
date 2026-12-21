//! server/sim/grid.js: field grid, tile semantics, obstacles and the official flow-field pathfinding — used by the
//! battle sim (crate::sim) and by the bot's boss field model (bot.js bossGroundPath).
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

pub const ROWS: i32 = 19;
pub const COLS: i32 = 21;
const OB_BLOCK: u8 = 1;
const OB_CRATE: u8 = 2;
const OBSTACLE_COST: i32 = 1000;
const FOUR_WAYS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

#[derive(Clone, Debug)]
pub struct Tile { pub glyph: String, pub key: String, pub height_low: bool, pub build: String, pub pass: &'static str, pub terrain: Option<String>, pub special: Option<String>, deepsea: bool }

/// a flow field toward one destination (grid.js FlowField: dist, next, lazily memoised smoothed lengths)
pub struct FlowField { pub dest: i32, pub dist: Vec<i32>, pub next: Vec<i32>, len: RefCell<Option<Vec<f64>>> }
const FIELD_CACHE_MAX: usize = 64;

pub struct Grid {
    pub tiles: Vec<Tile>, pub rect: (i32, i32, i32, i32), pub obstacle: Vec<u8>, unb: Vec<i32>, deep: Vec<i32>, pub version: u32,
    fields: RefCell<Vec<((i32, i32, bool, bool), Rc<FlowField>)>>,
}

fn default_legend(g: &str) -> (&'static str, &'static str, &'static str, &'static str, Option<&'static str>) {
    // (height, build, pass, key, terrain)
    match g {
        "#" => ("HIGH", "NONE", "FLY", "tile_forbidden", None), "X" => ("HIGH", "NONE", "NONE", "tile_forbidden", None),
        "r" => ("LOW", "ALL", "ALL", "tile_road", None), "R" => ("LOW", "NONE", "ALL", "tile_road", None),
        "f" | "p" => ("LOW", "NONE", "ALL", "tile_floor", None), "h" => ("HIGH", "RANGED", "FLY", "tile_wall", None),
        "b" => ("LOW", "ALL", "FLY", "tile_fence_bound", None), "a" | "A" => ("HIGH", "NONE", "FLY", "tile_achand", None),
        "S" => ("LOW", "NONE", "ALL", "tile_start", None), "E" => ("LOW", "NONE", "ALL", "tile_end", None),
        "I" => ("LOW", "NONE", "ALL", "tile_telin", None), "O" => ("LOW", "NONE", "ALL", "tile_telout", None),
        "m" => ("LOW", "ALL", "ALL", "tile_mire", Some("mire")), "g" => ("LOW", "ALL", "ALL", "tile_smog", Some("smog")),
        "d" => ("LOW", "NONE", "ALL", "tile_deepsea", Some("deepsea")), "i" => ("LOW", "ALL", "ALL", "tile_infection", Some("infection")),
        "z" => ("LOW", "ALL", "ALL", "tile_speedup", Some("speedup")), "w" => ("LOW", "ALL", "ALL", "tile_duel_grassland", Some("duelGrass")),
        _ => ("LOW", "NONE", "ALL", "tile_floor", None),
    }
}
fn norm_pass(v: &Value) -> &'static str {
    match v { Value::Bool(true) => return "ALL", Value::Bool(false) => return "NONE", _ => {} }
    let s = match v { Value::String(s) => s.to_uppercase(), Value::Null => String::new(), o => o.to_string().to_uppercase() };
    if s == "ALL" || s == "GROUND" || s == "WALK" { return "ALL"; }
    if s.contains("FLY") { return "FLY"; }
    if s == "NONE" || s.is_empty() { return "NONE"; }
    "ALL"
}
fn terrain_by_key(k: &str) -> Option<&'static str> { match k { "tile_mire" => Some("mire"), "tile_smog" => Some("smog"), "tile_deepsea" | "tile_deepwater" => Some("deepsea"), "tile_infection" => Some("infection"), "tile_speedup" => Some("speedup"), "tile_duel_grassland" => Some("duelGrass"), _ => None } }
/// normalizeLegendEntry(glyph, e)
fn norm_entry(glyph: &str, e: Option<&Value>) -> Tile {
    let (bh, bb, bp, bk, bt) = default_legend(glyph);
    let base_special = match glyph { "S" => Some("start"), "E" => Some("end"), "I" => Some("telin"), "O" => Some("telout"), _ => None };
    let e = match e.filter(|x| x.is_object()) { Some(e) => e, None => return Tile { glyph: glyph.into(), key: bk.into(), height_low: bh == "LOW", build: bb.into(), pass: bp, terrain: bt.map(|x| x.into()), special: base_special.map(|x| x.into()), deepsea: bt == Some("deepsea") } };
    let nn = |k: &str| e.get(k).filter(|x| !x.is_null());
    let key = nn("tileKey").or(nn("key")).or(nn("tile")).and_then(|x| x.as_str()).unwrap_or(bk).to_string();
    let hr = nn("height").or(nn("heightType"));
    let height_low = match hr { None => bh == "LOW", Some(h) => !h.as_str().map(|s| s.to_uppercase().contains("HIGH")).unwrap_or_else(|| h.to_string().to_uppercase().contains("HIGH")) };
    let br = nn("build").or(nn("buildable")).or(nn("buildableType"));
    let build = if key == "tile_deepsea" { "NONE".to_string() } else { match br { None => bb.to_string(), Some(Value::Bool(true)) => "ALL".into(), Some(Value::Bool(false)) => "NONE".into(), Some(Value::String(s)) => s.to_uppercase(), Some(o) => o.to_string().to_uppercase() } };
    let pass = if let Some(p) = e.get("pass").filter(|x| !x.is_null()) { norm_pass(p) }
        else if e.get("passable").map(|x| !x.is_null()).unwrap_or(false) || e.get("passableMask").map(|x| !x.is_null()).unwrap_or(false) { norm_pass(nn("passable").or(nn("passableMask")).unwrap()) }
        else if let Some(gp) = e.get("groundPassable").filter(|x| !x.is_null()) { if crate::jsv::truthy(Some(gp)) { "ALL" } else if e.get("flyPassable").and_then(|x| x.as_bool()) == Some(false) { "NONE" } else { "FLY" } }
        else { bp };
    let terrain = e.get("terrain").filter(|x| !x.is_null()).and_then(|x| x.as_str()).map(|s| s.to_string()).or(terrain_by_key(&key).map(|s| s.to_string())).or(bt.map(|s| s.to_string()));
    let special = e.get("special").filter(|x| !x.is_null()).and_then(|x| x.as_str()).map(|s| s.to_string())
        .or(match key.as_str() { "tile_start" => Some("start".to_string()), "tile_end" => Some("end".into()), "tile_telin" => Some("telin".into()), "tile_telout" => Some("telout".into()), _ => None })
        .or(base_special.map(|x| x.to_string()));
    Tile { glyph: glyph.into(), key, height_low, build, pass, deepsea: terrain.as_deref() == Some("deepsea"), terrain, special }
}

impl Grid {
    /// new Grid({ ...stage, legend: stage.tiles ?? stage.legend }, rect)
    pub fn new(stage: &Value, rect: (i32, i32, i32, i32)) -> Grid {
        let rows: Vec<String> = stage.get("rows").and_then(|x| x.as_array()).map(|a| a.iter().map(|r| match r { Value::String(s) => s.clone(), Value::Array(x) => x.iter().map(|y| y.as_str().unwrap_or("").to_string()).collect::<String>(), _ => String::new() }).collect()).unwrap_or_default();
        let legend = stage.get("tiles").filter(|x| !x.is_null()).or(stage.get("legend")).cloned().unwrap_or(Value::Object(Default::default()));
        let mut tiles = Vec::with_capacity((ROWS * COLS) as usize);
        let empty = Tile { glyph: "X".into(), key: "tile_forbidden".into(), height_low: false, build: "NONE".into(), pass: "NONE", terrain: None, special: None, deepsea: false };
        for r in 0..ROWS {
            let line: Vec<u16> = rows.get(r as usize).map(|s| s.encode_utf16().collect()).unwrap_or_default();
            for c in 0..COLS {
                match line.get(c as usize) { Some(&u) => { let g = String::from_utf16_lossy(&[u]); tiles.push(norm_entry(&g, legend.get(&g))); } None => tiles.push(empty.clone()) }
            }
        }
        let blockable = |t: &Tile| t.height_low && (t.build == "ALL" || t.build == "MELEE");
        let unb = tiles.iter().map(|t| if t.pass == "ALL" && !blockable(t) { 1 } else { 0 }).collect();
        let deep = tiles.iter().map(|t| if t.pass == "ALL" && t.deepsea { 1 } else { 0 }).collect();
        Grid { tiles, rect, obstacle: vec![0; (ROWS * COLS) as usize], unb, deep, version: 0, fields: RefCell::new(vec![]) }
    }
    pub fn in_bounds(r: i32, c: i32) -> bool { r >= 0 && r < ROWS && c >= 0 && c < COLS }
    pub fn in_rect(&self, r: i32, c: i32) -> bool { r >= self.rect.0 && r <= self.rect.1 && c >= self.rect.2 && c <= self.rect.3 }
    pub fn tile(&self, r: i32, c: i32) -> &Tile { static EMPTY: std::sync::OnceLock<Tile> = std::sync::OnceLock::new(); if Self::in_bounds(r, c) { &self.tiles[(r * COLS + c) as usize] } else { EMPTY.get_or_init(|| Tile { glyph: "X".into(), key: "tile_forbidden".into(), height_low: false, build: "NONE".into(), pass: "NONE", terrain: None, special: None, deepsea: false }) } }
    /// setObstacle(r, c, true, crate ? 'crate' : 'block')
    pub fn set_obstacle(&mut self, r: i32, c: i32, crate_: bool) { self.set_obstacle_on(r, c, true, crate_); }
    /// setObstacle(r, c, on, kind): each kind its own bit; a change bumps `version` and drops the cached fields
    pub fn set_obstacle_on(&mut self, r: i32, c: i32, on: bool, crate_: bool) {
        if !Self::in_bounds(r, c) { return; }
        let k = (r * COLS + c) as usize;
        let bit = if crate_ { OB_CRATE } else { OB_BLOCK };
        let v = if on { self.obstacle[k] | bit } else { self.obstacle[k] & !bit };
        if self.obstacle[k] == v { return; }
        self.obstacle[k] = v; self.version += 1; self.fields.borrow_mut().clear();
    }
    pub fn is_obstacle(&self, r: i32, c: i32) -> bool { Self::in_bounds(r, c) && self.obstacle[(r * COLS + c) as usize] != 0 }
    pub fn is_crate(&self, r: i32, c: i32) -> bool { Self::in_bounds(r, c) && self.obstacle[(r * COLS + c) as usize] & OB_CRATE != 0 }
    pub fn is_blocked(&self, r: i32, c: i32) -> bool { Self::in_bounds(r, c) && self.obstacle[(r * COLS + c) as usize] & OB_BLOCK != 0 }
    pub fn ground_passable(&self, r: i32, c: i32, ignore: bool) -> bool { if !self.in_rect(r, c) { return false; } let k = (r * COLS + c) as usize; if self.tiles[k].pass != "ALL" { return false; } ignore || self.obstacle[k] == 0 }
    pub fn fly_passable(&self, r: i32, c: i32) -> bool { self.in_rect(r, c) && self.tile(r, c).pass != "NONE" }
    pub fn is_low(&self, r: i32, c: i32) -> bool { self.tile(r, c).height_low }
    pub fn blockable(&self, r: i32, c: i32) -> bool { let t = self.tile(r, c); t.height_low && (t.build == "ALL" || t.build == "MELEE") }
    pub fn can_stand(&self, r: i32, c: i32, ranged: bool) -> bool {
        let t = self.tile(r, c);
        if t.build == "NONE" { return false; }
        if ranged { return t.build == "ALL" || t.build == "RANGED" || (t.height_low && t.build == "MELEE"); }
        if Self::in_bounds(r, c) && self.obstacle[(r * COLS + c) as usize] & OB_BLOCK != 0 { return false; }
        t.height_low && (t.build == "ALL" || t.build == "MELEE")
    }
    pub fn special_tiles(&self, kind: &str) -> Vec<(i32, i32)> {
        let mut out = vec![];
        for r in self.rect.0..=self.rect.1 { for c in self.rect.2..=self.rect.3 { if self.tile(r, c).special.as_deref() == Some(kind) { out.push((r, c)); } } }
        out
    }
    fn walkable(&self, r: i32, c: i32) -> bool { self.walkable_ign(r, c, false) }
    pub fn walkable_ign(&self, r: i32, c: i32, ignore: bool) -> bool { if !self.in_rect(r, c) { return false; } let k = (r * COLS + c) as usize; self.tiles[k].pass == "ALL" && (ignore || self.obstacle[k] & OB_BLOCK == 0) }
    fn spfa(&self, dest: i32, penalty: Option<&[i32]>) -> (Vec<i32>, Vec<i32>, Vec<i32>) { self.spfa_ign(dest, false, penalty) }
    fn spfa_ign(&self, dest: i32, ignore: bool, penalty: Option<&[i32]>) -> (Vec<i32>, Vec<i32>, Vec<i32>) {
        let n = (ROWS * COLS) as usize;
        let mut dist = vec![-1i32; n]; let mut parent = vec![-1i32; n]; let mut pen = vec![0i32; n]; let mut in_q = vec![false; n];
        let mut q: std::collections::VecDeque<i32> = std::collections::VecDeque::new();
        dist[dest as usize] = 0; q.push_back(dest); in_q[dest as usize] = true;
        while let Some(cur) = q.pop_front() {
            in_q[cur as usize] = false;
            let (r, c) = (cur / COLS, cur % COLS);
            for (dr, dc) in FOUR_WAYS {
                let (nr, nc) = (r + dr, c + dc);
                if !self.walkable_ign(nr, nc, ignore) { continue; }
                let nb = (nr * COLS + nc) as usize;
                let nd = dist[cur as usize] + if !ignore && self.obstacle[nb] & OB_CRATE != 0 { OBSTACLE_COST } else { 1 };
                let np = match penalty { Some(p) => pen[cur as usize] + p[nb], None => 0 };
                if dist[nb] < 0 || nd < dist[nb] || (nd == dist[nb] && np < pen[nb]) {
                    dist[nb] = nd; pen[nb] = np; parent[nb] = cur;
                    if !in_q[nb] { q.push_back(nb as i32); in_q[nb] = true; }
                }
            }
        }
        (dist, parent, pen)
    }
    /// the flow field's `next` toward (er, ec) (allowDiagonal, obstacles respected)
    fn field_next(&self, er: i32, ec: i32) -> (Vec<i32>, Vec<i32>) { self.field_next_ign(er, ec, false, true) }
    fn field_next_ign(&self, er: i32, ec: i32, ignore: bool, allow_diag: bool) -> (Vec<i32>, Vec<i32>) {
        let n = (ROWS * COLS) as usize;
        let dest = er * COLS + ec;
        let (_, oparent, _) = self.spfa_ign(dest, ignore, None);
        let (dist, pparent, _) = self.spfa_ign(dest, ignore, Some(&self.unb));
        let walk = |g: &Grid, r: i32, c: i32| g.walkable_ign(r, c, ignore) && (ignore || g.obstacle[(r * COLS + c) as usize] & OB_CRATE == 0);
        let ray = |a: i32, b: i32, clear: &dyn Fn(i32, i32) -> bool| if allow_diag { bresenham_clear(a, b, clear) } else { segment_clear(a, b, clear) };
        // nextO
        let mut next_o = oparent.clone();
        for i in 0..n {
            if dist[i] < 0 || next_o[i] < 0 { continue; }
            let mut b = next_o[i];
            while next_o[b as usize] >= 0 && ray(i as i32, next_o[b as usize], &|r, c| walk(self, r, c)) { b = next_o[b as usize]; }
            next_o[i] = b;
        }
        // nextP (onChain-aware line of sight)
        let mut on_chain = vec![-1i32; n];
        let mut next_p = pparent.clone();
        for i in 0..n {
            if dist[i] < 0 || next_p[i] < 0 { continue; }
            { let mut x = i as i32; let mut g = n as i64; while x >= 0 && g > 0 { g -= 1; on_chain[x as usize] = i as i32; x = pparent[x as usize]; } }
            let mut b = next_p[i];
            loop {
                let nb = next_p[b as usize];
                if nb < 0 { break; }
                let (from, to) = (i as i32, nb);
                let ok = ray(from, to, &|r, c| { if !walk(self, r, c) { return false; } let k = (r * COLS + c) as usize; self.unb[k] == 0 || (on_chain[k] == from && dist[k] >= dist[to as usize]) });
                if !ok { break; }
                b = nb;
            }
            next_p[i] = b;
        }
        let mut order: Vec<usize> = (0..n).filter(|&k| dist[k] >= 0).collect();
        order.sort_by(|&a, &b| dist[a].cmp(&dist[b]).then(a.cmp(&b)));
        let through = |a: i32, b: i32| { let mut s = -self.unb[a as usize]; cross_tiles(a, b, &mut |r, c| { s += self.unb[(r * COLS + c) as usize]; }); s };
        let wet = |a: i32, b: i32| { let mut s = -self.deep[a as usize]; cross_tiles(a, b, &mut |r, c| { s += self.deep[(r * COLS + c) as usize]; }); s };
        let mut next = vec![-1i32; n]; let mut cost = vec![0i32; n]; let mut deep = vec![0i32; n];
        for &k in &order {
            let (o, p) = (next_o[k], next_p[k]);
            if o < 0 { continue; }
            let mut use_ = o; let mut best = through(k as i32, o) + cost[o as usize]; let mut best_wet = wet(k as i32, o) + deep[o as usize];
            if p >= 0 && p != o {
                let cp = through(k as i32, p) + cost[p as usize]; let wp = wet(k as i32, p) + deep[p as usize];
                if wp <= best_wet && (cp < best || (cp == best && next[o as usize] == p && on_segment(k as i32, o, p))) { use_ = p; best = cp; best_wet = wp; }
            }
            next[k] = use_; cost[k] = best; deep[k] = best_wet;
        }
        (dist, next)
    }
    /// flowField(er, ec, { allowDiagonal: true, ignoreObstacles }) (cached per grid version)
    pub fn flow_field(&self, er: i32, ec: i32, ignore: bool) -> Rc<FlowField> {
        let key = (er, ec, true, ignore);
        if let Some(f) = self.fields.borrow().iter().find(|x| x.0 == key).map(|x| x.1.clone()) { return f; }
        let f = Rc::new(if !Self::in_bounds(er, ec) {
            FlowField { dest: -1, dist: vec![-1; (ROWS * COLS) as usize], next: vec![-1; (ROWS * COLS) as usize], len: RefCell::new(None) }
        } else {
            let (dist, next) = self.field_next_ign(er, ec, ignore, true);
            FlowField { dest: er * COLS + ec, dist, next, len: RefCell::new(None) }
        });
        let mut fs = self.fields.borrow_mut();
        if fs.len() >= FIELD_CACHE_MAX { fs.remove(0); }
        fs.push((key, f.clone()));
        f
    }
    /// fieldLength(f, k): geometric length of the smoothed route from k to the destination (memoised)
    pub fn field_length(&self, f: &FlowField, k: i32) -> f64 {
        if k < 0 || f.dist[k as usize] < 0 { return f64::INFINITY; }
        let mut lenb = f.len.borrow_mut();
        let len = lenb.get_or_insert_with(|| vec![-1.0; (ROWS * COLS) as usize]);
        let mut stack = vec![];
        let mut x = k;
        while x >= 0 && len[x as usize] < 0.0 {
            if x == f.dest || f.next[x as usize] < 0 { len[x as usize] = 0.0; break; }
            stack.push(x);
            x = f.next[x as usize];
            if stack.len() > (ROWS * COLS) as usize { return f64::INFINITY; }
        }
        for &a in stack.iter().rev() {
            let b = f.next[a as usize];
            let (ar, ac, br, bc) = (a / COLS, a % COLS, b / COLS, b % COLS);
            len[a as usize] = len[b as usize] + crate::sim::fixed::length((br - ar) as f64, (bc - ac) as f64);
        }
        len[k as usize]
    }
    /// waypoints(sr, sc, er, ec, { ignoreObstacles })
    pub fn waypoints(&self, sr: i32, sc: i32, er: i32, ec: i32, ignore: bool) -> Option<Vec<(i32, i32)>> {
        if !Self::in_bounds(sr, sc) || !Self::in_bounds(er, ec) { return None; }
        let (start, goal) = (sr * COLS + sc, er * COLS + ec);
        if start == goal { return Some(vec![(sr, sc)]); }
        let f = self.flow_field(er, ec, ignore);
        if f.dist[start as usize] < 0 { return None; }
        let mut out = vec![(sr, sc)];
        let mut k = start; let mut guard = ROWS * COLS;
        while k != goal && guard > 0 { guard -= 1; k = f.next[k as usize]; if k < 0 { return None; } out.push((k / COLS, k % COLS)); }
        Some(out)
    }
    /// findPath(sr, sc, er, ec)
    pub fn find_path(&self, sr: i32, sc: i32, er: i32, ec: i32) -> Option<Vec<(i32, i32)>> { self.find_path_ign(sr, sc, er, ec, false) }
    pub fn find_path_ign(&self, sr: i32, sc: i32, er: i32, ec: i32, ignore: bool) -> Option<Vec<(i32, i32)>> {
        let wp = self.waypoints(sr, sc, er, ec, ignore)?;
        let mut out = vec![wp[0]];
        for i in 1..wp.len() { let seg = bresenham_tiles(wp[i - 1], wp[i]); out.extend_from_slice(&seg[1..]); }
        Some(out)
    }
}
/// straightClear(g, x, y, p): a straight move from (x, y) to the centre of tile (px, py) crosses only walkable, crate-free tiles
pub fn straight_clear(g: &Grid, x: f64, y: f64, px: f64, py: f64) -> bool {
    let mut c = crate::jsmath::round(x); let mut r = crate::jsmath::round(y);
    let (dx, dy) = (px - x, py - y);
    let sc = if dx > 0.0 { 1.0 } else { -1.0 }; let sr = if dy > 0.0 { 1.0 } else { -1.0 };
    let ddx = if dx != 0.0 { (1.0 / dx).abs() } else { f64::INFINITY }; let ddy = if dy != 0.0 { (1.0 / dy).abs() } else { f64::INFINITY };
    let mut tx = if dx != 0.0 { (c + 0.5 * sc - x) / dx } else { f64::INFINITY };
    let mut ty = if dy != 0.0 { (r + 0.5 * sr - y) / dy } else { f64::INFINITY };
    let clear = |rr: f64, cc: f64| (rr == py && cc == px) || (g.walkable(rr as i32, cc as i32) && g.obstacle.get((rr as i32 * COLS + cc as i32) as usize).map(|o| o & OB_CRATE == 0).unwrap_or(true));
    let mut guard = 4 * COLS;
    while guard > 0 && (r != py || c != px) {
        guard -= 1;
        if tx >= 1.0 && ty >= 1.0 { break; }
        if (tx - ty).abs() < 1e-9 {
            if !clear(r, c + sc) || !clear(r + sr, c) { return false; }
            c += sc; r += sr; tx += ddx; ty += ddy;
        } else if tx < ty { c += sc; tx += ddx; } else { r += sr; ty += ddy; }
        if !clear(r, c) { return false; }
    }
    true
}
fn segment_clear(a: i32, b: i32, clear: &dyn Fn(i32, i32) -> bool) -> bool {
    let (mut r, mut c) = (a / COLS, a % COLS);
    let (r1, c1) = (b / COLS, b % COLS);
    if r != r1 && c != c1 { return false; }
    let (sr, sc) = ((r1 - r).signum(), (c1 - c).signum());
    if !clear(r, c) { return false; }
    while r != r1 || c != c1 { r += sr; c += sc; if !clear(r, c) { return false; } }
    true
}
fn on_segment(a: i32, b: i32, c: i32) -> bool {
    let (ar, ac, br, bc, cr, cc) = (a / COLS, a % COLS, b / COLS, b % COLS, c / COLS, c % COLS);
    (br - ar) * (cc - ac) == (bc - ac) * (cr - ar) && (br - ar) * (cr - br) + (bc - ac) * (cc - bc) > 0
}
fn bresenham_clear(a: i32, b: i32, clear: &dyn Fn(i32, i32) -> bool) -> bool {
    let (mut r, mut c) = (a / COLS, a % COLS);
    let (r1, c1) = (b / COLS, b % COLS);
    let (dr, dc) = ((r1 - r).abs(), (c1 - c).abs());
    let (sr, sc) = (if r1 > r { 1 } else { -1 }, if c1 > c { 1 } else { -1 });
    let mut err = dc - dr;
    if !clear(r, c) { return false; }
    while r != r1 || c != c1 {
        let e2 = 2 * err;
        let (mut nr, mut nc) = (r, c);
        if e2 > -dr { err -= dr; nc += sc; }
        if e2 < dc { err += dc; nr += sr; }
        if nr != r && nc != c && !(clear(nr, c) && clear(r, nc)) { return false; }
        r = nr; c = nc;
        if !clear(r, c) { return false; }
    }
    true
}
fn bresenham_tiles(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let (mut r, mut c) = a; let (r1, c1) = b;
    let (dr, dc) = ((r1 - r).abs(), (c1 - c).abs());
    let (sr, sc) = (if r1 > r { 1 } else { -1 }, if c1 > c { 1 } else { -1 });
    let mut err = dc - dr;
    let mut out = vec![(r, c)];
    let mut guard = 256;
    while (r != r1 || c != c1) && guard > 0 {
        guard -= 1;
        let e2 = 2 * err;
        if e2 > -dr { err -= dr; c += sc; }
        if e2 < dc { err += dc; r += sr; }
        out.push((r, c));
    }
    out
}
fn cross_tiles(a: i32, b: i32, f: &mut dyn FnMut(i32, i32)) {
    let (mut r, mut c) = (a / COLS, a % COLS);
    let (r1, c1) = (b / COLS, b % COLS);
    let (dy, dx) = ((r1 - r).abs() as i64, (c1 - c).abs() as i64);
    let (sr, sc) = (if r1 > r { 1 } else { -1 }, if c1 > c { 1 } else { -1 });
    f(r, c);
    let (mut kx, mut ky) = (1i64, 1i64);
    while r != r1 || c != c1 {
        let tx = if kx <= dx { (2 * kx - 1) * dy } else { i64::MAX };
        let ty = if ky <= dy { (2 * ky - 1) * dx } else { i64::MAX };
        if tx == ty { c += sc; r += sr; kx += 1; ky += 1; } else if tx < ty { c += sc; kx += 1; } else { r += sr; ky += 1; }
        f(r, c);
    }
}
