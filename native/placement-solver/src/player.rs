//! PlayerState methods (server/match/player/*.js) for 规程 (config.version.rules.equipHand = true: the hand holds chess
//! and summons, temp[0..4] is the permanent equipment row, temp[5..] the hidden overflow queue).
use crate::data::{BId, CId, IId};
use crate::ev::{Ev, Hook};
use crate::game::*;
use crate::jsmath;
use serde_json::{json, Value};

const ERR_BAD_TARGET: &str = "BAD_TARGET";
const ERR_BAD_TILE: &str = "BAD_TILE";
const ERR_SOLD_OUT: &str = "SOLD_OUT";
const ERR_NO_FUNDS: &str = "NO_FUNDS";
const ERR_HAND_FULL: &str = "HAND_FULL";
const ERR_BOARD_FULL: &str = "BOARD_FULL";
const ERR_MAX_LEVEL: &str = "MAX_LEVEL";
const ERR_WRONG_PHASE: &str = "WRONG_PHASE";
const ERR_ELIMINATED: &str = "ELIMINATED";
const ERR_TEMP_NOT_EMPTY: &str = "TEMP_NOT_EMPTY";

/// board.js freeSlot: right → left
pub fn free_slot<T>(arr: &[Option<T>]) -> Option<usize> { (0..arr.len()).rev().find(|&i| arr[i].is_none()) }

impl<'d> Game<'d> {
    // ================================================================ basics.js
    pub fn deploy_cap(&self) -> i64 { 1.max(self.d.deploy_cap() + self.deploy_cap_bonus).max(self.deploy_cap_min) }
    pub fn deploy_count(&self) -> i64 { self.board.v.iter().filter(|x| x.1.kind == Kind::Chess).count() as i64 }
    pub fn temp_empty(&self) -> bool { self.temp.iter().enumerate().all(|(i, x)| i < TEMP_SIZE || x.is_none()) }
    fn temp_due_of(&self, uid: u32) -> Option<i64> { self.temp_due.iter().find(|x| x.0 == uid).map(|x| x.1) }
    fn temp_due_set(&mut self, uid: u32, v: i64) { if let Some(x) = self.temp_due.iter_mut().find(|x| x.0 == uid) { x.1 = v; } else { self.temp_due.push((uid, v)); } }
    pub fn temp_due_delete(&mut self, uid: u32) { self.temp_due.retain(|x| x.0 != uid); }
    /// tempDue(piece): Infinity for the equipment row, else the recorded prep
    pub fn temp_due(&self, uid: u32) -> f64 {
        if self.temp.iter().take(TEMP_SIZE).any(|p| p.as_ref().map(|q| q.uid) == Some(uid)) { return f64::INFINITY; }
        match self.temp_due_of(uid) { Some(d) => d as f64, None => self.preps_ended as f64 }
    }
    fn temp_due_now(&self) -> i64 { self.preps_ended + if self.phase == Phase::Prep && self.ready { 1 } else { 0 } }
    /// _putTemp
    pub fn put_temp(&mut self, i: usize, p: Piece) {
        let uid = p.uid;
        while self.temp.len() <= i { self.temp.push(None); }
        self.temp[i] = Some(p);
        if i < TEMP_SIZE { self.temp_due_delete(uid); return; }
        let now = self.temp_due_now();
        self.temp_due_set(uid, now);
    }

    // ================================================================ pieces.js
    /// handSlot(kind): free slot in the card's own row (equipment row for items)
    pub fn hand_slot(&self, kind: Kind) -> Option<usize> {
        if kind == Kind::Item { free_slot(&self.temp[..TEMP_SIZE.min(self.temp.len())]) } else { free_slot(&self.hand) }
    }
    /// itemCards(): unequipped item cards, hand then temp
    pub fn item_cards(&self) -> Vec<&Piece> { self.hand.iter().chain(self.temp.iter()).filter_map(|p| p.as_ref()).filter(|p| p.kind == Kind::Item).collect() }
    /// _stowSplit
    pub fn stow(&mut self, p: Piece, allow_temp: bool, prefer_idx: Option<usize>) -> Option<&'static str> {
        let item = p.kind == Kind::Item;
        let size = if item { TEMP_SIZE } else { HAND_SIZE };
        let row_free = |g: &Game, i: usize| if item { g.temp.get(i).map(|x| x.is_none()).unwrap_or(true) } else { g.hand[i].is_none() };
        let i = match prefer_idx { Some(pi) if pi < size && row_free(self, pi) => Some(pi), _ => self.hand_slot(p.kind) };
        if let Some(i) = i {
            if item { self.put_temp(i, p); } else { let uid = p.uid; self.hand[i] = Some(p); self.temp_due_delete(uid); }
            return Some(if item { "temp" } else { "hand" });
        }
        if !allow_temp { return None; }
        let at = TEMP_SIZE.max(self.temp.len());
        self.put_temp(at, p);
        Some("temp")
    }
    /// _fillSplitHand
    pub fn fill_split_hand(&mut self) -> i64 {
        let mut moved = 0;
        let mut j = TEMP_SIZE;
        while j < self.temp.len() {
            if let Some(p) = &self.temp[j] {
                let kind = p.kind;
                // SH_OVERFLOW_STAY=1 (winpc live 12-15 m08 R13 and 22:52 R13): the real game leaves an overflow item outside
                // when the equipment row frees a slot; it is gone at the end of the prep. Operators still refill.
                if kind == Kind::Item && crate::game::overflow_stay() { j += 1; continue; }
                if let Some(i) = self.hand_slot(kind) {
                    let p = self.temp[j].take().unwrap();
                    self.temp_due_delete(p.uid);
                    if kind == Kind::Item { self.put_temp(i, p); } else { self.hand[i] = Some(p); }
                    moved += 1;
                }
            }
            j += 1;
        }
        let rest: Vec<Option<Piece>> = self.temp.drain(TEMP_SIZE.min(self.temp.len())..).filter(|x| x.is_some()).collect();
        while self.temp.len() < TEMP_SIZE { self.temp.push(None); }
        self.temp.extend(rest);
        moved
    }
    /// tempPieces(): the hidden overflow queue
    pub fn temp_pieces(&self) -> Vec<u32> { self.temp.iter().skip(TEMP_SIZE).filter_map(|p| p.as_ref().map(|q| q.uid)).collect() }
    /// _resolveStash
    pub fn resolve_stash(&mut self) {
        let due: Vec<u32> = self.temp_pieces().into_iter().filter(|&u| self.temp_due(u) <= self.preps_ended as f64).collect();
        for uid in &due {
            let loc = match self.find(*uid) { Some(l) => l, None => continue };
            if !matches!(loc, Loc::Temp(_)) { continue; }
            let mut p = self.detach(loc);
            if p.kind == Kind::Chess {
                self.remove_tokens_of(p.uid);
                self.return_copies(&mut p);
                let items = std::mem::take(&mut p.items);
                for it in &items { self.release_item_stock(it); }
            } else if p.kind == Kind::Item { self.release_item_stock(&p); }
        }
        if !due.is_empty() { self.recompute(); }
    }
    pub fn next_uid(&mut self) -> u32 { self.uid_seq += 1; self.uid_seq }
    /// newPiece
    pub fn new_piece(&mut self, kind: Kind, id: u16) -> Piece {
        Piece { uid: self.next_uid(), kind, id, items: vec![], count: if kind == Kind::Token { Some(1) } else { None }, owner_uid: None, pool_copies: 0, bought_round: self.round, meta: Default::default(), dir: None, defer_merge: false, pending_fusion: false, merged_into: None }
    }
    /// sellPriceOf
    pub fn sell_price_of(&self, p: &Piece) -> f64 {
        if let Some(n) = p.meta.get("sellPrice").and_then(|x| x.as_f64()) { if n.is_finite() { return n.trunc().max(0.0); } }
        self.d.sell_price(p.id)
    }
    /// find(uid)
    pub fn find(&self, uid: u32) -> Option<Loc> {
        for i in 0..HAND_SIZE {
            if let Some(p) = &self.hand[i] {
                if p.uid == uid { return Some(Loc::Hand(i)); }
                for (k, it) in p.items.iter().enumerate() { if it.uid == uid { return Some(Loc::Equipped { holder: Holder::Hand(i), idx: k }); } }
            }
        }
        for i in 0..self.temp.len() {
            if let Some(p) = &self.temp[i] {
                if p.uid == uid { return Some(Loc::Temp(i)); }
                for (k, it) in p.items.iter().enumerate() { if it.uid == uid { return Some(Loc::Equipped { holder: Holder::Temp(i), idx: k }); } }
            }
        }
        for (key, p) in &self.board.v {
            if p.uid == uid { return Some(Loc::Board(*key)); }
            for (k, it) in p.items.iter().enumerate() { if it.uid == uid { return Some(Loc::Equipped { holder: Holder::Board(*key), idx: k }); } }
        }
        None
    }
    pub fn holder(&self, h: Holder) -> &Piece { match h { Holder::Hand(i) => self.hand[i].as_ref().unwrap(), Holder::Temp(i) => self.temp[i].as_ref().unwrap(), Holder::Board(k) => self.board.get(k).unwrap() } }
    pub fn holder_mut(&mut self, h: Holder) -> &mut Piece { match h { Holder::Hand(i) => self.hand[i].as_mut().unwrap(), Holder::Temp(i) => self.temp[i].as_mut().unwrap(), Holder::Board(k) => self.board.get_mut(k).unwrap() } }
    pub fn at(&self, l: Loc) -> &Piece {
        match l { Loc::Hand(i) => self.hand[i].as_ref().unwrap(), Loc::Temp(i) => self.temp[i].as_ref().unwrap(), Loc::Board(k) => self.board.get(k).unwrap(), Loc::Equipped { holder, idx } => &self.holder(holder).items[idx] }
    }
    pub fn at_mut(&mut self, l: Loc) -> &mut Piece {
        match l { Loc::Hand(i) => self.hand[i].as_mut().unwrap(), Loc::Temp(i) => self.temp[i].as_mut().unwrap(), Loc::Board(k) => self.board.get_mut(k).unwrap(), Loc::Equipped { holder, idx } => &mut self.holder_mut(holder).items[idx] }
    }
    pub fn piece(&self, uid: u32) -> Option<&Piece> { self.find(uid).map(|l| self.at(l)) }
    pub fn piece_mut(&mut self, uid: u32) -> Option<&mut Piece> { let l = self.find(uid)?; Some(self.at_mut(l)) }
    /// allChess(): board (reading order) then hand then temp — uids
    pub fn all_chess(&self) -> Vec<u32> {
        let mut out = vec![];
        for k in self.board.order() { let p = self.board.get(k).unwrap(); if p.kind == Kind::Chess { out.push(p.uid); } }
        for p in self.hand.iter().flatten() { if p.kind == Kind::Chess { out.push(p.uid); } }
        for p in self.temp.iter().flatten() { if p.kind == Kind::Chess { out.push(p.uid); } }
        out
    }
    /// _chessLocations(): temp, hand (left→right), board (reading order)
    pub fn chess_locations(&self) -> Vec<Loc> {
        let mut out = vec![];
        for i in 0..self.temp.len() { if let Some(p) = &self.temp[i] { if p.kind == Kind::Chess { out.push(Loc::Temp(i)); } } }
        for i in 0..HAND_SIZE { if let Some(p) = &self.hand[i] { if p.kind == Kind::Chess { out.push(Loc::Hand(i)); } } }
        for k in self.board.order() { if self.board.get(k).unwrap().kind == Kind::Chess { out.push(Loc::Board(k)); } }
        out
    }
    /// _detach(loc): returns the piece
    pub fn detach(&mut self, l: Loc) -> Piece {
        match l {
            Loc::Hand(i) => self.hand[i].take().unwrap(),
            Loc::Temp(i) => { let p = self.temp[i].take().unwrap(); self.temp_due_delete(p.uid); p }
            Loc::Board(k) => self.board.delete(k).unwrap(),
            Loc::Equipped { holder, idx } => self.holder_mut(holder).items.remove(idx),
        }
    }
    /// pieceRoundCount
    pub fn piece_round_count(&self, p: &Piece, key: &str) -> f64 {
        match p.meta.get("round") {
            Some(rc) if rc.get("r").and_then(|x| x.as_f64()) == Some(self.round as f64) => rc.get("n").and_then(|n| n.get(key)).and_then(|x| x.as_f64()).filter(|x| x.is_finite()).unwrap_or(0.0),
            _ => 0.0,
        }
    }
    /// bumpPieceRoundCount (on a located piece)
    pub fn bump_piece_round_count(&mut self, uid: u32, key: &str, n: f64) -> f64 {
        let round = self.round;
        let v = match self.piece(uid) { Some(p) => self.piece_round_count(p, key) + n, None => return 0.0 };
        let p = self.piece_mut(uid).unwrap();
        let fresh = !matches!(p.meta.get("round"), Some(rc) if rc.get("r").and_then(|x| x.as_f64()) == Some(round as f64));
        if fresh { p.meta.insert("round".into(), json!({"r": round, "n": {}})); }
        p.meta.get_mut("round").unwrap()["n"].as_object_mut().unwrap().insert(key.to_string(), json!(v));
        v
    }
    /// returnCopies
    pub fn return_copies(&mut self, p: &mut Piece) {
        if p.kind == Kind::Chess && p.pool_copies > 0 {
            let base = self.d.base_chess(p.id);
            self.pool_give(base, p.pool_copies as f64);
            p.pool_copies = 0;
        }
    }
    /// round.js eliminate(): every piece's pool copies return (board, hand, temp; a 自选 piece's to this player's stock —
    /// games.json diy.stock). The rest of eliminate (clearing the areas, item stock) is not observable in the env.
    pub fn eliminate_copies(&mut self) {
        let mut gives: Vec<(CId, i64)> = vec![];
        let d = self.d;
        let mut take = |p: &mut Piece| { if p.kind == Kind::Chess && p.pool_copies > 0 { gives.push((d.base_chess(p.id), p.pool_copies)); p.pool_copies = 0; } };
        for x in self.board.v.iter_mut() { take(&mut x.1); }
        for p in self.hand.iter_mut().flatten() { take(p); }
        for p in self.temp.iter_mut().flatten() { take(p); }
        for (base, n) in gives { self.pool_give(base, n as f64); }
    }
    /// removeTokensOf
    pub fn remove_tokens_of(&mut self, owner: u32) {
        self.board.v.retain(|x| !(x.1.kind == Kind::Token && x.1.owner_uid == Some(owner)));
        for s in self.hand.iter_mut() { if matches!(s, Some(p) if p.kind == Kind::Token && p.owner_uid == Some(owner)) { *s = None; } }
        for s in self.temp.iter_mut() { if matches!(s, Some(p) if p.kind == Kind::Token && p.owner_uid == Some(owner)) { *s = None; } }
    }
    /// _liftTokensOf(ownerUid, keep)
    pub fn lift_tokens_of(&mut self, owner: u32, keep: Option<u32>) {
        let keys: Vec<Key> = self.board.v.iter().filter(|x| x.1.kind == Kind::Token && x.1.owner_uid == Some(owner) && Some(x.1.uid) != keep).map(|x| x.0).collect();
        for k in keys {
            let p = self.board.delete(k).unwrap();
            if let Err(p) = self.return_token(p, None, true) { self.board.set(k, p); }
        }
    }
    /// 2026-12-18 (a layout that fields the summons itself, teach::realize_plan): every summon on the board whose summoner
    /// stands there too goes back to its stack in the 整备区 — a full one: the overflow queue, as _liftOutOfRange — so the
    /// operators can be laid out on free tiles first. A summon without a summoner on the board stays. → how many were lifted
    pub fn lift_summons(&mut self) -> usize {
        let owners: Vec<u32> = self.board.v.iter().filter(|x| x.1.kind == Kind::Chess).map(|x| x.1.uid).collect();
        let keys: Vec<Key> = self.board.v.iter().filter(|x| x.1.kind == Kind::Token && x.1.owner_uid.map(|o| owners.contains(&o)).unwrap_or(false)).map(|x| x.0).collect();
        let mut n = 0;
        for k in keys {
            let p = self.board.delete(k).unwrap();
            match self.return_token(p, None, true) { Ok(()) => n += 1, Err(p) => self.board.set(k, p) }
        }
        if n > 0 { self.recompute(); }
        n
    }
    /// the 整备区 / overflow stack of `owner`'s summon `tid` (hand first, as _returnToken looks for it)
    pub fn summon_stack(&self, owner: u32, tid: u16) -> Option<u32> {
        self.hand.iter().chain(self.temp.iter()).flatten().find(|p| p.kind == Kind::Token && p.owner_uid == Some(owner) && p.id == tid).map(|p| p.uid)
    }
    fn token_count_of(&self, owner: u32, tid: u16) -> i64 {
        let mine = |p: &Piece| p.kind == Kind::Token && p.owner_uid == Some(owner) && p.id == tid;
        let mut n = 0;
        for x in &self.board.v { if mine(&x.1) { n += x.1.count.unwrap_or(1).max(1); } }
        for p in self.hand.iter().chain(self.temp.iter()).flatten() { if mine(p) { n += p.count.unwrap_or(1).max(1); } }
        n
    }
    /// grantTokensFor(owner)
    pub fn grant_tokens_for(&mut self, owner_uid: u32) {
        let cid = match self.piece(owner_uid) { Some(p) if p.kind == Kind::Chess => p.id, _ => return };
        for (tid, count) in self.d.econ().placeable_tokens(cid) {
            let missing = count - self.token_count_of(owner_uid, tid);
            if missing <= 0 { continue; }
            if let Some(stack) = self.hand.iter_mut().chain(self.temp.iter_mut()).flatten().find(|p| p.kind == Kind::Token && p.owner_uid == Some(owner_uid) && p.id == tid) {
                stack.count = Some(stack.count.unwrap_or(1).max(1) + missing);
                continue;
            }
            let mut t = self.new_piece(Kind::Token, tid);
            t.count = Some(missing);
            t.owner_uid = Some(owner_uid);
            self.stow(t, true, None);
        }
    }

    // ================================================================ acquire.js
    pub fn count_copies(&self, base: CId) -> i64 {
        let mut n = 0;
        for l in self.chess_locations() { let p = self.at(l); if !self.d.ch(p.id).is_golden && self.d.base_chess(p.id) == base { n += 1; } }
        n
    }
    pub fn completes_chess_merge(&self, c: CId) -> bool {
        let rec = self.d.ch(c);
        if rec.is_golden { return false; }
        let need = self.d.merge_count(c);
        if !(need > 1) || self.d.golden_chess(c).is_none() { return false; }
        self.count_copies(self.d.base_chess(c)) + 1 >= need
    }
    pub fn chess_excluded(&self, c: CId) -> bool {
        if !self.d.regulation_bond_draw() { return false; }
        let mut off = vec![false; self.d.bonds.len()];
        for b in self.disabled_bonds.iter().chain(self.static_inactive_bonds.iter()) { off[*b as usize] = true; }
        self.d.bonds_exclude(c, &off)
    }
    /// acquireChess → uid of the owned piece (the elite after a merge)
    /// acquireChess (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn acquire_chess(&mut self, c: CId, source: &str, from_pool: bool, silent: bool) -> Option<u32> { self.jsf_in(1, false); let r = self.acquire_chess_js(c, source, from_pool, silent); self.jsf_out(1, false); r }
    fn acquire_chess_js(&mut self, c: CId, source: &str, from_pool: bool, silent: bool) -> Option<u32> {
        let rec = self.d.ch(c);
        // a 自选 slot is only ever this seat's own pick (a slot it has not filled has no body to gain)
        if self.diy_unfilled(c) || self.bond_choice.as_ref().map(|x| x.1.is_none()).unwrap_or(false) || self.chess_excluded(c) { return None; }
        let base = self.d.base_chess(c);
        let need = if rec.is_golden { self.d.golden_copies() } else { 1 };
        // the shared pool, or the seat's stock of a brought 自选 piece (poolOf)
        let taken = if from_pool { self.pool_take(base, need as f64, true) } else { 0 };
        let mut piece = self.new_piece(Kind::Chess, c);
        piece.pool_copies = taken;
        self.rc.gained_chess += 1;
        let snapshot = piece.clone();
        let owned = if !rec.is_golden && self.completes_chess_merge(c) {
            self.merge_chess(base, Some(piece))?
        } else {
            let uid = piece.uid;
            self.stow(piece, true, None);
            uid
        };
        self.recompute();
        let _ = snapshot; // onTraitGain: no operator traits in the official data
        if !silent {
            let p = self.piece(owned).cloned();
            let mut ev = Ev { piece: p, kind: Some("chess"), source: Some(source.to_string()), ..Default::default() };
            self.dispatch(Hook::Gain, &mut ev);
        }
        self.recompute();
        Some(owned)
    }
    /// _mergeChess(baseId, incoming) → elite uid
    /// _mergeChess (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn merge_chess(&mut self, base: CId, incoming: Option<Piece>) -> Option<u32> { self.jsf_in(1, false); let r = self.merge_chess_js(base, incoming); self.jsf_out(1, false); r }
    fn merge_chess_js(&mut self, base: CId, incoming: Option<Piece>) -> Option<u32> {
        let need = self.d.merge_count(base);
        let golden = self.d.golden_chess(base);
        if !(need > 1) || golden.is_none() { return None; }
        let golden = golden.unwrap();
        let locs: Vec<Loc> = self.chess_locations().into_iter().filter(|l| { let p = self.at(*l); !self.d.ch(p.id).is_golden && self.d.base_chess(p.id) == base }).collect();
        // consumed: the incoming first, then temp, hand, board
        let mut consumed: Vec<(Option<Loc>, u32)> = vec![];
        if let Some(p) = &incoming { consumed.push((None, p.uid)); }
        for l in &locs { if consumed.len() as i64 >= need { break; } consumed.push((Some(*l), self.at(*l).uid)); }
        if (consumed.len() as i64) < need { return None; }
        let mut copies = 0i64;
        let mut items: Vec<Piece> = vec![];
        let mut pieces: Vec<(Piece, Option<Key>)> = vec![];
        let mut incoming = incoming;
        // detach in order; board keys stay valid as we detach by key, hand/temp by index (unaffected by other detaches)
        for (loc, _uid) in &consumed {
            let mut p = match loc { None => incoming.take().unwrap(), Some(l) => self.detach(*l) };
            copies += p.pool_copies;
            self.remove_tokens_of(p.uid);
            items.extend(std::mem::take(&mut p.items));
            let key = if let Some(Loc::Board(k)) = loc { Some(*k) } else { None };
            pieces.push((p, key));
        }
        copies += self.pool_take(base, 0.max(self.d.golden_copies() - copies) as f64, true);
        let mut elite = self.new_piece(Kind::Chess, golden);
        elite.pool_copies = copies;
        carry_sell_price(&mut elite, pieces.iter().map(|x| &x.0), self.d.sell_price(golden));
        let elite_uid = elite.uid;
        for (i, (p, _)) in pieces.iter_mut().enumerate() { if consumed[i].0.is_some() { p.merged_into = Some(elite_uid); } }
        // deployed copies whose tile is now free
        let deployed: Vec<(Key, Dir)> = pieces.iter().filter_map(|(p, k)| k.filter(|k| !self.board.has(*k)).map(|k| (k, p.dir.unwrap_or(Dir::Right)))).collect();
        // mergeTile: left board column first, top to bottom within a column
        let mut sorted = deployed.clone();
        sorted.sort_by(|a, b| a.0 .1.cmp(&b.0 .1).then(b.0 .0.cmp(&a.0 .0)));
        let tile = sorted.into_iter().find(|(k, _)| in_field(k.0, k.1) && self.legal(&elite, k.0, k.1, None));
        let where_ = if let Some((k, d)) = tile { elite.dir = Some(d); self.board.set(k, elite); "board" } else { self.stow(elite, true, None).unwrap_or("temp") };
        for it in items { self.stow(it, true, None); }
        self.check_item_merges(false);
        if where_ == "board" { self.grant_tokens_for(elite_uid); }
        self.stats.merges += 1;
        self.push_reward_offer("merge", None, None, None, None);
        let ev_piece = self.piece(elite_uid).cloned();
        let mut ev = Ev { kind: Some("chess"), piece: ev_piece, base_id: Some(base), consumed: consumed.iter().map(|x| x.1).collect(), area: Some(where_), ..Default::default() };
        self.merged_pieces = pieces.into_iter().map(|x| x.0).collect();
        self.dispatch(Hook::Merge, &mut ev);
        Some(elite_uid)
    }
    /// promote(piece)
    pub fn promote(&mut self, uid: u32) -> bool {
        let (id, pc) = match self.piece(uid) { Some(p) if p.kind == Kind::Chess && !self.d.ch(p.id).is_golden => (p.id, p.pool_copies), _ => return false };
        let golden = match self.d.golden_chess(id) { Some(g) => g, None => return false };
        let base = self.d.base_chess(id);
        let extra = 0.max(self.d.golden_copies() - pc);
        let t = self.pool_take(base, extra as f64, true);
        { let p = self.piece_mut(uid).unwrap(); p.pool_copies = pc + t; p.id = golden; }
        self.recompute();
        if matches!(self.find(uid), Some(Loc::Board(_))) { self.grant_tokens_for(uid); }
        true
    }
    /// pushRewardOffer(source, { tier, ids, label, picks })
    /// pushRewardOffer (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn push_reward_offer(&mut self, source: &str, tier: Option<i64>, ids: Option<Vec<CId>>, label: Option<String>, picks: Option<i64>) -> bool { self.jsf_in(1, false); let r = self.push_reward_offer_js(source, tier, ids, label, picks); self.jsf_out(1, false); r }
    fn push_reward_offer_js(&mut self, source: &str, tier: Option<i64>, ids: Option<Vec<CId>>, label: Option<String>, picks: Option<i64>) -> bool {
        let (count, tier_offset, max_tier, price) = self.d.reward_offer();
        let t = tier.unwrap_or_else(|| (self.shop.level + tier_offset).min(max_tier));
        let list: Vec<CId> = match ids {
            Some(ids) => { let mut v: Vec<CId> = vec![]; for id in ids { if !v.contains(&id) && !self.chess_excluded(id) { v.push(id); } } v }
            None => {
                let mut list: Vec<CId> = vec![];
                for _ in 0..count {
                    let mut id = None;
                    let mut tt = t;
                    while tt >= 1 && id.is_none() {
                        let l2 = list.clone();
                        let f = move |c: CId| !l2.contains(&c);
                        // the seat's 自选 stock joins (diyStockEntries: copies left, the reward's own tier)
                        let extra = self.diy_stock_entries();
                        id = self.pool.roll_ex(&mut self.rng_shop, 6, Some(tt), Some(&f), &extra);
                        self.diy_drawn(id, "reward");
                        tt -= 1;
                    }
                    if let Some(id) = id { list.push(id); }
                }
                list
            }
        };
        if list.is_empty() { return false; }
        let slots: Vec<OfferSlot> = list.iter().take(6).map(|&id| OfferSlot { kind: Kind::Chess, id, price, sold: false }).collect();
        let picks = match picks { Some(p) if p > 1 => Some(p.min(slots.len() as i64)), _ => None };
        let due = self.temp_due_now();
        self.offers.push(Offer { tier: Some(t), source: source.to_string(), label: label.filter(|s| !s.is_empty()), slots, picks, taken: 0, due });
        true
    }
    /// pushItemOffer(ids, …)
    pub fn push_item_offer(&mut self, ids: &[IId], source: &str, tier: Option<i64>, label: Option<String>, picks: Option<i64>) -> bool {
        let mut list: Vec<IId> = vec![];
        for &id in ids { if !list.contains(&id) && self.item_can_gain(id) { list.push(id); } }
        list.truncate(6);
        if list.is_empty() { return false; }
        let slots: Vec<OfferSlot> = list.iter().map(|&id| OfferSlot { kind: Kind::Item, id, price: 0.0, sold: false }).collect();
        let picks = match picks { Some(p) if p > 1 => Some(p.min(slots.len() as i64)), _ => None };
        let due = self.temp_due_now();
        self.offers.push(Offer { tier, source: source.to_string(), label: label.filter(|s| !s.is_empty()), slots, picks, taken: 0, due });
        true
    }
    fn item_upgrade_num(&self, id: IId) -> i64 { crate::jsv::int_of(self.d.it(id).raw.get("upgradeNum")).unwrap_or(self.d.item_merge_count()) }
    fn item_golden_of(&self, id: IId) -> Option<IId> {
        let r = &self.d.it(id).raw;
        let g = r.get("upgradeChessId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).or_else(|| r.get("goldenId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()));
        g.and_then(|g| self.d.iid(g))
    }
    /// _itemMergeable
    pub fn item_mergeable(&self, id: IId) -> bool {
        let rec = self.d.it(id);
        if rec.is_golden || rec.item_type != "EQUIP" || !crate::jsv::truthy(rec.raw.get("mergeable")) { return false; }
        let n = self.item_upgrade_num(id);
        if !(n > 1 && n < 100) { return false; }
        self.item_golden_of(id).is_some()
    }
    /// _itemLocations(id): temp, hand, equipped (allChess order)
    pub fn item_locations(&self, id: IId) -> Vec<Loc> {
        let mut out = vec![];
        for i in 0..self.temp.len() { if let Some(p) = &self.temp[i] { if p.kind == Kind::Item && p.id == id { out.push(Loc::Temp(i)); } } }
        for i in 0..HAND_SIZE { if let Some(p) = &self.hand[i] { if p.kind == Kind::Item && p.id == id { out.push(Loc::Hand(i)); } } }
        for h in self.all_chess() {
            let hl = self.find(h).unwrap();
            let holder = match hl { Loc::Hand(i) => Holder::Hand(i), Loc::Temp(i) => Holder::Temp(i), Loc::Board(k) => Holder::Board(k), _ => continue };
            for (k, it) in self.at(hl).items.iter().enumerate() { if it.id == id { out.push(Loc::Equipped { holder, idx: k }); } }
        }
        out
    }
    pub fn completes_item_merge(&self, id: IId) -> bool {
        if !self.item_mergeable(id) { return false; }
        self.item_locations(id).len() as i64 + 1 >= self.item_upgrade_num(id)
    }
    // ---- SharedItemPool (held from this player's pieces)
    pub fn item_need(&self, id: IId) -> i64 { if self.d.it(id).is_golden { 2 } else { 1 } }
    pub fn item_held(&self, id: IId) -> i64 {
        let base = self.d.it(id).base;
        let mut n = 0;
        let mut see = |p: &Piece| {
            if p.kind == Kind::Item && self.d.it(p.id).base == base { n += self.item_need(p.id); }
            for it in &p.items { if self.d.it(it.id).base == base { n += self.item_need(it.id); } }
        };
        for p in self.hand.iter().flatten() { see(p); }
        for p in self.temp.iter().flatten() { see(p); }
        for x in &self.board.v { see(&x.1); }
        n
    }
    pub fn item_left(&self, id: IId) -> f64 { match self.d.item_pool_copies(id) { None => f64::INFINITY, Some(cap) => ((cap - self.item_held(id)) as f64).max(0.0) } }
    pub fn item_can_gain(&self, id: IId) -> bool { self.item_left(id) >= self.item_need(id) as f64 }
    /// releaseItemStock
    pub fn release_item_stock(&mut self, p: &Piece) -> i64 {
        if p.kind != Kind::Item { return 0; }
        let need = self.item_need(p.id) as f64;
        self.item_debt.repay(self.d, p.id, need)
    }
    /// acquireItem → uid
    pub fn acquire_item(&mut self, id: IId, source: &str, silent: bool, defer_merge: bool, require_pool: bool, displayed: bool) -> Option<u32> {
        let unlimited_gift = !require_pool && self.d.is_unlimited_gift_item(id);
        let left_before = self.item_left(id);
        let need = self.item_need(id);
        if !unlimited_gift && !displayed && !self.item_can_gain(id) { return None; }
        let mut piece = self.new_piece(Kind::Item, id);
        if defer_merge {
            piece.defer_merge = true;
            if self.d.it(id).raw.get("canFuse").and_then(|x| x.as_bool()) == Some(true) { piece.pending_fusion = true; }
        }
        let fusion = if defer_merge { None } else { self.item_fusion_partner(id) };
        let mut uid = piece.uid;
        let mut incoming_for_fusion = None;
        if fusion.is_none() && !defer_merge && self.completes_item_merge(id) {
            uid = self.merge_item(id, Some(piece))?;
        } else if fusion.is_none() {
            self.stow(piece, true, None);
        } else {
            incoming_for_fusion = Some(piece);
        }
        if displayed && !unlimited_gift {
            let shortfall = if left_before == f64::INFINITY { 0.0 } else { (need as f64 - left_before).max(0.0) };
            if shortfall > 0.0 { self.item_debt.owe(self.d, id, shortfall); }
        }
        if let Some(partner) = fusion { uid = self.fuse_item(incoming_for_fusion.unwrap(), partner); }
        self.recompute();
        if !silent {
            let p = self.piece(uid).cloned();
            let mut ev = Ev { piece: p, kind: Some("item"), source: Some(source.to_string()), ..Default::default() };
            self.dispatch(Hook::Gain, &mut ev);
        }
        Some(uid)
    }
    fn item_fusion_partner(&self, id: IId) -> Option<Loc> {
        let r = &self.d.it(id).raw;
        if r.get("canFuse").and_then(|x| x.as_bool()) != Some(true) { return None; }
        let fw = self.d.iid(r.get("fuseWith").and_then(|x| x.as_str())?)?;
        let res = self.d.iid(r.get("fuseResult").and_then(|x| x.as_str())?)?;
        if self.d.it(res).item_type != "EQUIP" || !self.item_can_gain(res) { return None; }
        self.item_locations(fw).into_iter().find(|l| !self.at(*l).defer_merge)
    }
    /// _fuseItem(incoming, partner) → result uid
    fn fuse_item(&mut self, incoming: Piece, partner: Loc) -> u32 {
        let res = self.d.iid(self.d.it(incoming.id).raw["fuseResult"].as_str().unwrap()).unwrap();
        let partner_holder = if let Loc::Equipped { holder, .. } = partner { Some(self.holder(holder).uid) } else { None };
        let p2 = self.detach(partner);
        let out = self.new_piece(Kind::Item, res);
        let out_uid = out.uid;
        self.stow(out, true, None);
        self.release_item_stock(&incoming);
        self.release_item_stock(&p2);
        for (it, holder) in [(incoming.clone(), None), (p2.clone(), partner_holder)] {
            let mut ev = Ev { item: Some(it.clone()), holder_uid: holder, reason: "fuse".into(), ..Default::default() };
            self.dispatch_item(&it, holder, Hook::Destroy, &mut ev);
        }
        self.stats.item_merges += 1;
        let p = self.piece(out_uid).cloned();
        let mut ev = Ev { kind: Some("item"), piece: p, item_id: Some(incoming.id), consumed: vec![incoming.uid, p2.uid], ..Default::default() };
        self.dispatch(Hook::Merge, &mut ev);
        out_uid
    }
    /// _mergeItem(itemId, incoming) → golden uid
    pub fn merge_item(&mut self, id: IId, incoming: Option<Piece>) -> Option<u32> {
        let need = self.item_upgrade_num(id);
        let locs = self.item_locations(id);
        let mut consumed: Vec<(Option<Loc>, u32)> = vec![];
        if let Some(p) = &incoming { consumed.push((None, p.uid)); }
        for l in &locs { if consumed.len() as i64 >= need { break; } consumed.push((Some(*l), self.at(*l).uid)); }
        if (consumed.len() as i64) < need { return None; }
        // detach located copies (re-find each by uid: equipped indices shift as items are removed)
        for (l, uid) in &consumed { if l.is_some() { if let Some(l2) = self.find(*uid) { self.detach(l2); } } }
        let g = self.item_golden_of(id)?;
        let golden = self.new_piece(Kind::Item, g);
        let guid = golden.uid;
        self.stow(golden, true, None);
        self.stats.item_merges += 1;
        let p = self.piece(guid).cloned();
        let mut ev = Ev { kind: Some("item"), piece: p, item_id: Some(id), consumed: consumed.iter().map(|x| x.1).collect(), ..Default::default() };
        self.dispatch(Hook::Merge, &mut ev);
        Some(guid)
    }
    fn clear_deferred_item_marks(&mut self) {
        for p in self.hand.iter_mut().chain(self.temp.iter_mut()).flatten() { if p.kind == Kind::Item { p.defer_merge = false; } }
        for (_, p) in self.board.v.iter_mut() { for it in p.items.iter_mut() { it.defer_merge = false; } }
        for p in self.hand.iter_mut().chain(self.temp.iter_mut()).flatten() { if p.kind == Kind::Chess { for it in p.items.iter_mut() { it.defer_merge = false; } } }
    }
    /// _fusePending
    fn fuse_pending(&mut self) -> bool {
        let mut pending: Vec<u32> = vec![];
        let take = |p: &Piece, out: &mut Vec<u32>| if p.kind == Kind::Item && p.pending_fusion && !p.defer_merge { out.push(p.uid); };
        for p in self.temp.iter().flatten() { take(p, &mut pending); }
        for p in self.hand.iter().flatten() { take(p, &mut pending); }
        for h in self.all_chess() { for it in &self.piece(h).unwrap().items.clone() { take(it, &mut pending); } }
        for uid in pending {
            let (pf, dm, id) = match self.piece(uid) { Some(p) => (p.pending_fusion, p.defer_merge, p.id), None => continue };
            if !pf || dm { continue; }
            let r = &self.d.it(id).raw;
            let fw = r.get("fuseWith").and_then(|x| x.as_str()).and_then(|s| self.d.iid(s));
            let fr = r.get("fuseResult").and_then(|x| x.as_str()).and_then(|s| self.d.iid(s));
            if r.get("canFuse").and_then(|x| x.as_bool()) != Some(true) || fw.is_none() || fr.is_none() { self.piece_mut(uid).unwrap().pending_fusion = false; continue; }
            let res = fr.unwrap();
            if self.d.it(res).item_type != "EQUIP" { self.piece_mut(uid).unwrap().pending_fusion = false; continue; }
            if !self.item_can_gain(res) { continue; }
            let self_loc = match self.find(uid) { Some(l) => l, None => continue };
            let partner = self.item_locations(fw.unwrap()).into_iter().find(|l| { let q = self.at(*l); q.uid != uid && !q.defer_merge });
            let partner = match partner { Some(p) => p, None => continue };
            let partner_uid = self.at(partner).uid;
            let h_self = if let Loc::Equipped { holder, .. } = self_loc { Some(self.holder(holder).uid) } else { None };
            let h_partner = if let Loc::Equipped { holder, .. } = partner { Some(self.holder(holder).uid) } else { None };
            let piece = self.detach(self_loc);
            let pnow = match self.find(partner_uid) { Some(l) => l, None => { self.stow(piece, true, None); continue; } };
            let partner_piece = self.detach(pnow);
            let out = self.new_piece(Kind::Item, res);
            let ouid = out.uid;
            self.stow(out, true, None);
            self.release_item_stock(&piece);
            self.release_item_stock(&partner_piece);
            for (it, h) in [(piece.clone(), h_self), (partner_piece.clone(), h_partner)] {
                let mut ev = Ev { item: Some(it.clone()), holder_uid: h, reason: "fuse".into(), ..Default::default() };
                self.dispatch_item(&it, h, Hook::Destroy, &mut ev);
            }
            self.stats.item_merges += 1;
            let p = self.piece(ouid).cloned();
            let mut ev = Ev { kind: Some("item"), piece: p, item_id: Some(piece.id), consumed: vec![piece.uid, partner_piece.uid], ..Default::default() };
            self.dispatch(Hook::Merge, &mut ev);
            return true;
        }
        false
    }
    /// checkItemMerges({ releaseDeferred })
    pub fn check_item_merges(&mut self, release_deferred: bool) {
        if release_deferred { self.clear_deferred_item_marks(); }
        let limit = HAND_SIZE + self.temp.len() + self.all_chess().iter().map(|u| self.piece(*u).unwrap().items.len()).sum::<usize>();
        for _ in 0..limit {
            if self.fuse_pending() { continue; }
            let mut counts: Vec<(IId, i64)> = vec![];
            let mut scan = |g: &Game, p: &Piece| if p.kind == Kind::Item && g.item_mergeable(p.id) { if let Some(x) = counts.iter_mut().find(|x| x.0 == p.id) { x.1 += 1; } else { counts.push((p.id, 1)); } };
            for p in self.hand.iter().flatten() { scan(self, p); }
            for p in self.temp.iter().flatten() { scan(self, p); }
            for h in self.all_chess() { for it in &self.piece(h).unwrap().items { scan(self, it); } }
            let mut did = false;
            for (id, n) in counts {
                if n >= self.item_upgrade_num(id) { if self.merge_item(id, None).is_some() { did = true; } break; }
            }
            if !did { return; }
        }
    }

    // ================================================================ economy.js
    /// economy.js addFunds (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn add_funds(&mut self, n: f64) -> f64 { self.jsf_in(1, true); let r = self.add_funds_js(n); self.jsf_out(1, true); r }
    fn add_funds_js(&mut self, n: f64) -> f64 {
        if !n.is_finite() || n == 0.0 { return 0.0; }
        let v = n.trunc();
        let before = self.funds;
        self.funds = (self.funds + v).max(0.0);
        if v > 0.0 { self.stats.funds_gained += v; }
        self.funds - before
    }
    /// economy.js spend (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn spend(&mut self, n: f64) -> bool { self.jsf_in(1, true); let r = self.spend_js(n); self.jsf_out(1, true); r }
    fn spend_js(&mut self, n: f64) -> bool {
        let v = if n.is_finite() { n.trunc().max(0.0) } else { 0.0 };
        if v > self.funds { return false; }
        self.funds -= v;
        self.stats.gold += v;
        self.rc.spent += v;
        true
    }
    /// _afterSpend
    /// economy.js _afterSpend (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn after_spend(&mut self, amount: f64, reason: &str) { self.jsf_in(1, true); let r = self.after_spend_js(amount, reason); self.jsf_out(1, true); r }
    fn after_spend_js(&mut self, amount: f64, reason: &str) {
        self.sync_command();
        if !(amount > 0.0) { return; }
        let mut ev = Ev { amount, reason: reason.into(), total: self.stats.gold, ..Default::default() };
        self.dispatch(Hook::Spend, &mut ev);
    }
    pub fn layers_of(&self, b: BId) -> f64 { self.layers.iter().find(|x| x.0 == b).map(|x| x.1).unwrap_or(0.0) }
    pub fn set_layers(&mut self, b: BId, v: f64) { if let Some(x) = self.layers.iter_mut().find(|x| x.0 == b) { x.1 = v; } else { self.layers.push((b, v)); } }
    pub fn bond_active(&self, b: BId) -> bool { self.bonds[b as usize].map(|s| s.active).unwrap_or(false) }
    /// addLayers(bondId, n, { requireActive, reason })
    /// economy.js addLayers (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn add_layers(&mut self, b: BId, n: f64, require_active: bool, reason: &str) -> f64 { self.jsf_in(1, true); let r = self.add_layers_js(b, n, require_active, reason); self.jsf_out(1, true); r }
    fn add_layers_js(&mut self, b: BId, n: f64, require_active: bool, reason: &str) -> f64 {
        if self.d.no_layers(b) || !n.is_finite() || n <= 0.0 { return 0.0; }
        if require_active && !self.bond_active(b) { return 0.0; }
        let before = self.layers_of(b);
        let add = layer_gain_room(before, n.floor());
        if add <= 0.0 { return 0.0; }
        self.set_layers(b, before + add);
        self.recompute();
        let mut ev = Ev { bond_id: Some(b), from: before, to: before + add, reason: reason.into(), ..Default::default() };
        self.dispatch(Hook::Layers, &mut ev);
        add
    }
    /// priceOf(slot)
    /// economy.js priceOf (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn price_of(&mut self, slot: &Slot) -> f64 { self.jsf_in(1, true); let r = self.price_of_js(slot); self.jsf_out(1, true); r }
    fn price_of_js(&mut self, slot: &Slot) -> f64 {
        let mut ev = Ev { slot: Some(slot.clone()), kind: Some(slot.kind.as_str()), price: slot.base_price, ..Default::default() };
        self.dispatch(Hook::Price, &mut ev);
        let p = ev.price;
        if p.is_finite() { jsmath::round(p).max(0.0) } else { slot.base_price }
    }
    fn roll_chess_slot(&mut self) -> Option<Slot> {
        // the brought 自选 pieces join once the 调度中心 reaches their slot's level (diyRollEntries)
        let extra = self.diy_roll_entries();
        let id = self.pool.roll_ex(&mut self.rng_shop, self.shop.level, None, None, &extra);
        self.diy_drawn(id, "shop");
        let id = id?;
        Some(Slot { kind: Kind::Chess, id, base_price: self.d.chess_price(id), frozen: false, sold: false })
    }
    fn roll_item_slot(&mut self) -> Option<Slot> {
        let id = self.roll_item(self.shop.level)?;
        Some(Slot { kind: Kind::Item, id, base_price: self.d.item_price(id), frozen: false, sold: false })
    }
    /// SharedPool.rollItem(rng, maxTier, itemPool, null)
    pub fn roll_item(&mut self, max_tier: i64) -> Option<IId> {
        let shares = self.pool.tier_shares(max_tier);
        let tier = if !shares.is_empty() {
            let mut r = self.rng_shop.next();
            let mut tier = None;
            for (t, s) in &shares { r -= s; if r < 0.0 { tier = Some(*t); break; } }
            tier.unwrap_or(shares.last().unwrap().0)
        } else { 1 + (self.rng_shop.next() * (max_tier.max(1) as f64)).floor() as i64 };
        let mut try_tier = |g: &mut Game, t: i64| -> Option<IId> {
            if !(0..7).contains(&t) { return None; }
            let list: Vec<IId> = g.d.shop_items_by_tier[t as usize].iter().copied().filter(|&id| g.item_can_gain(id)).collect();
            if list.is_empty() { return None; }
            g.item_pick(&list)
        };
        let mut t = tier;
        while t >= 1 { if let Some(id) = try_tier(self, t) { return Some(id); } t -= 1; }
        for t in tier + 1..=6 { if let Some(id) = try_tier(self, t) { return Some(id); } }
        None
    }
    /// SharedItemPool.pick(rng, ids) on the shop stream
    fn item_pick(&mut self, ids: &[IId]) -> Option<IId> {
        let mut list: Vec<IId> = vec![];
        for &id in ids { if !list.contains(&id) && self.item_can_gain(id) { list.push(id); } }
        let w: Vec<f64> = list.iter().map(|&id| crate::game::item_w(&self.d.it(id).id)).collect();
        let total: f64 = w.iter().sum();
        if !(total > 0.0) { return None; }
        let mut r = self.rng_shop.next() * total;
        for (k, &id) in list.iter().enumerate() { r -= w[k]; if r < 0.0 { return Some(id); } }
        list.last().copied()
    }
    /// rollShop({ keepFrozen })
    pub fn roll_shop(&mut self, keep_frozen: bool) {
        let (n_chess, n_item) = self.d.shop_slots(self.shop.level);
        let (n_chess, n_item) = (n_chess as usize, n_item as usize);
        let old = self.shop.slots.clone();
        let (lc, _) = self.shop.layout.unwrap_or((old.len(), 0));
        let old_chess: Vec<Option<Slot>> = old.iter().take(lc).cloned().collect();
        let old_items: Vec<Option<Slot>> = old.iter().skip(lc).cloned().collect();
        // SH_DEV_FIXES=frozen (upstream d8e567ad, §37.477): a frozen card keeps its position whatever its kind (an operator in an
        // equipment position, or the reverse, stays too); sold / empty / unfrozen positions are rolled as their position's kind.
        // Off = 0.4.1: a frozen card is kept only where its kind matches the position's, else that position is rolled again.
        let any_kind = crate::devfix::on(crate::devfix::FROZEN);
        let keep = |s: &Option<Slot>, kind: Kind| -> Option<Slot> { match s { Some(x) if keep_frozen && (any_kind || x.kind == kind) && !x.sold && x.frozen => Some(x.clone()), _ => None } };
        let mut slots: Vec<Option<Slot>> = vec![];
        let mut fresh: Vec<usize> = vec![];
        for i in 0..n_chess {
            match keep(old_chess.get(i).unwrap_or(&None), Kind::Chess) { Some(k) => slots.push(Some(k)), None => { let s = self.roll_chess_slot(); slots.push(s); fresh.push(i); } }
        }
        for i in 0..n_item {
            match keep(old_items.get(i).unwrap_or(&None), Kind::Item) { Some(k) => slots.push(Some(k)), None => { let s = self.roll_item_slot(); slots.push(s); } }
        }
        self.shop.slots = slots;
        self.shop.layout = Some((n_chess, n_item));
        self.apply_bond_refresh(&fresh, n_chess);
        let fz = self.shop.frozen;
        for s in self.shop.slots.iter_mut().flatten() { s.frozen = fz; }
    }
    fn apply_bond_refresh(&mut self, fresh: &[usize], n_chess: usize) {
        if self.shop.bond_refresh.is_empty() { return; }
        let (bond, count) = self.shop.bond_refresh.remove(0);
        if !(count > 0) { return; }
        let need = count;
        let has_bond = |g: &Game, s: &Option<Slot>| matches!(s, Some(x) if x.kind == Kind::Chess && g.d.ch(x.id).bonds.contains(&bond));
        let mut found = (0..n_chess).filter(|&i| has_bond(self, &self.shop.slots[i])).count() as i64;
        if found >= need { return; }
        let mut i = n_chess as i64 - 1;
        while i >= 0 && found < need {
            let iu = i as usize;
            i -= 1;
            if !fresh.contains(&iu) { continue; }
            if matches!(&self.shop.slots[iu], Some(x) if x.frozen) { continue; }
            if has_bond(self, &self.shop.slots[iu]) { continue; }
            let d = self.d;
            let f = move |c: CId| d.ch(c).bonds.contains(&bond);
            let extra = self.diy_roll_entries();
            let id = self.pool.roll_ex(&mut self.rng_shop, self.shop.level, None, Some(&f), &extra);
            self.diy_drawn(id, "shop");
            let id = match id { Some(x) => x, None => continue };
            self.shop.slots[iu] = Some(Slot { kind: Kind::Chess, id, base_price: self.d.chess_price(id), frozen: false, sold: false });
            found += 1;
        }
    }
    /// _openLevelSlots
    fn open_level_slots(&mut self) {
        let (n_chess, n_item) = self.d.shop_slots(self.shop.level);
        let (n_chess, n_item) = (n_chess as usize, n_item as usize);
        let old = self.shop.slots.clone();
        let (lc, li) = self.shop.layout.unwrap_or((old.len(), 0));
        if n_chess <= lc && n_item <= li { return; }
        let mut chess: Vec<Option<Slot>> = old.iter().take(lc).cloned().collect();
        let mut items: Vec<Option<Slot>> = old.iter().skip(lc).cloned().collect();
        while chess.len() < n_chess { chess.push(None); }
        while items.len() < n_item { items.push(None); }
        self.shop.layout = Some((chess.len(), items.len()));
        chess.extend(items);
        self.shop.slots = chess;
    }
    /// clearUnfrozenShop
    pub fn clear_unfrozen_shop(&mut self) { for s in self.shop.slots.iter_mut() { if !matches!(s, Some(x) if x.frozen && !x.sold) { *s = None; } } }
    /// _gate()
    pub fn gate(&self) -> R {
        if !self.alive { return Err(ERR_ELIMINATED); }
        if self.phase != Phase::Prep { return Err(ERR_WRONG_PHASE); }
        if self.ready { return Err(ERR_WRONG_PHASE); }
        Ok(())
    }
    /// g.buy
    /// economy.js buy (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn buy(&mut self, idx: usize) -> R { self.jsf_in(1, true); let r = self.buy_js(idx); self.jsf_out(1, true); r }
    fn buy_js(&mut self, idx: usize) -> R {
        self.gate()?;
        if idx >= self.shop.slots.len() { return Err(ERR_BAD_TARGET); }
        let slot = match &self.shop.slots[idx] { Some(s) => s.clone(), None => return Err(ERR_BAD_TARGET) };
        if slot.sold { return Err(ERR_SOLD_OUT); }
        let price = self.price_of(&slot);
        if self.funds < price { return Err(ERR_NO_FUNDS); }
        let hand_full = self.hand_slot(slot.kind).is_none();
        let piece = if slot.kind == Kind::Chess {
            if self.diy_unfilled(slot.id) || self.chess_excluded(slot.id) { return Err(ERR_BAD_TARGET); }
            if hand_full { return Err(ERR_HAND_FULL); }
            self.spend(price);
            self.shop.slots[idx].as_mut().unwrap().sold = true;
            self.acquire_chess(slot.id, "buy", true, false)
        } else {
            if hand_full { return Err(ERR_HAND_FULL); }
            self.spend(price);
            self.shop.slots[idx].as_mut().unwrap().sold = true;
            self.acquire_item(slot.id, "buy", false, false, true, true)
        };
        self.stats.buys += 1;
        self.rc.buys += 1;
        let p = piece.and_then(|u| self.piece(u).cloned());
        let mut sl = slot.clone(); sl.sold = true;
        let mut ev = Ev { piece: p, slot: Some(sl), price, kind: Some(slot.kind.as_str()), ..Default::default() };
        self.dispatch(Hook::Buy, &mut ev);
        self.after_spend(price, "buy");
        self.recompute();
        Ok(())
    }
    /// economy.js refresh (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn refresh(&mut self) -> R { self.jsf_in(1, true); let r = self.refresh_js(); self.jsf_out(1, true); r }
    fn refresh_js(&mut self) -> R {
        self.gate()?;
        let free = self.shop.free_refreshes > 0;
        let price = if free { 0.0 } else { self.d.refresh_price() };
        if !free && self.funds < price { return Err(ERR_NO_FUNDS); }
        if free { self.shop.free_refreshes -= 1; } else { self.spend(price); }
        self.shop.frozen = false;
        self.roll_shop(false);
        self.stats.refreshes += 1;
        self.rc.refreshes += 1;
        let mut ev = Ev { free, price, ..Default::default() };
        self.dispatch(Hook::Refresh, &mut ev);
        self.after_spend(price, "refresh");
        Ok(())
    }
    /// economy.js freeze (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn freeze(&mut self) -> R { self.jsf_in(1, true); let r = self.freeze_js(); self.jsf_out(1, true); r }
    fn freeze_js(&mut self) -> R {
        self.gate()?;
        self.shop.frozen = !self.shop.frozen;
        let fz = self.shop.frozen;
        for s in self.shop.slots.iter_mut().flatten() { if !s.sold { s.frozen = fz; } }
        Ok(())
    }
    /// economy.js levelUp (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn level_up(&mut self) -> R { self.jsf_in(1, true); let r = self.level_up_js(); self.jsf_out(1, true); r }
    fn level_up_js(&mut self) -> R {
        self.gate()?;
        if self.shop.level >= self.d.max_shop_level() { return Err(ERR_MAX_LEVEL); }
        let price = self.shop.upgrade_price.max(0.0);
        if self.funds < price { return Err(ERR_NO_FUNDS); }
        self.spend(price);
        self.shop.level += 1;
        self.shop.upgrade_price = self.d.upgrade_base(self.shop.level).unwrap_or(0.0);
        self.open_level_slots();
        let mut ev = Ev { level: self.shop.level, price, ..Default::default() };
        self.dispatch(Hook::LevelUp, &mut ev);
        self.after_spend(price, "levelUp");
        Ok(())
    }
    /// economy.js sell (the JS frame it is, for games.json diy.draws: crate::diy::Game::jsf)
    pub fn sell(&mut self, uid: u32) -> R { self.jsf_in(1, true); let r = self.sell_js(uid); self.jsf_out(1, true); r }
    fn sell_js(&mut self, uid: u32) -> R {
        self.gate()?;
        let loc = match self.find(uid) { Some(l) => l, None => return Err(ERR_BAD_TARGET) };
        if self.at(loc).kind != Kind::Chess { return Err(ERR_BAD_TARGET); }
        let mut piece = self.detach(loc);
        self.remove_tokens_of(piece.uid);
        for it in std::mem::take(&mut piece.items) { self.stow(it, true, None); }
        self.return_copies(&mut piece);
        let gain0 = self.sell_price_of(&piece);
        let mut ev = Ev { piece: Some(piece.clone()), gain: gain0, ..Default::default() };
        self.dispatch(Hook::Sold, &mut ev);
        let gain = if ev.gain.is_finite() { ev.gain.trunc().max(0.0) } else { 1.0 };
        self.add_funds(gain);
        self.stats.sells += 1;
        self.rc.sells += 1;
        self.check_item_merges(false);
        self.recompute();
        Ok(())
    }

    // ================================================================ placement.js
    /// _placementOf(piece) → 'melee' | 'ranged' | 'all' | 'high'
    fn placement_of(&self, p: &Piece) -> &'static str {
        if p.kind == Kind::Token { self.d.econ().token_place_class(p.id) } else { self.d.econ().chess_place_class(p.id) }
    }
    /// _legal(piece, r, c, owner)
    pub fn legal(&mut self, p: &Piece, r: i32, c: i32, owner: Option<(Key, u32, Dir)>) -> bool {
        let pos = self.placement_of(p);
        let map = self.deploy_map_now();
        if !can_place(&map, pos, r, c) { return false; }
        for m in &self.command_marks {
            if m.get("enemyId").and_then(|x| x.as_str()) == Some("enemy_9038_achest") && m.get("row").and_then(|x| x.as_i64()) == Some(r as i64) && m.get("col").and_then(|x| x.as_i64()) == Some(c as i64)
                && (crate::jsv::truthy(m.get("persistent")) || m.get("round").and_then(|x| x.as_i64()) == Some(self.round)) { return false; }
        }
        if let Some(range) = self.summon_range(p, owner) { if !range.contains(&(r, c)) { return false; } }
        if let Some(out) = self.summon_excluded(p, owner) { if out.contains(&(r, c)) { return false; } }
        true
    }
    fn summon_range(&self, p: &Piece, owner: Option<(Key, u32, Dir)>) -> Option<Vec<Key>> {
        if p.kind != Kind::Token { return None; }
        let adj = self.d.token_ids[p.id as usize] == "token_10032_jesca2_jckshd";
        if !adj && !self.d.econ().token_owner_range(p.id) { return None; }
        self.owner_range_of(p, owner, adj)
    }
    fn summon_excluded(&self, p: &Piece, owner: Option<(Key, u32, Dir)>) -> Option<Vec<Key>> {
        if p.kind != Kind::Token || !self.d.econ().token_owner_range_outside(p.id) { return None; }
        self.owner_range_of(p, owner, false)
    }
    fn owner_range_of(&self, p: &Piece, owner: Option<(Key, u32, Dir)>, adjacent: bool) -> Option<Vec<Key>> {
        let (key, cid, dir) = match owner {
            Some((k, uid, d)) => (k, self.piece(uid).map(|q| q.id)?, d),
            None => { let x = self.board.v.iter().find(|x| Some(x.1.uid) == p.owner_uid && x.1.kind == Kind::Chess)?; (x.0, x.1.id, x.1.dir.unwrap_or(Dir::Right)) }
        };
        let grid: Vec<(i32, i32)> = if adjacent { vec![(0, 1), (1, 0), (0, -1), (-1, 0)] } else { self.d.econ().owner_range_grid(cid) };
        Some(grid.iter().map(|&(dr, dc)| { let (a, b) = rotate_offset(dr, dc, dir); (key.0 + a, key.1 + b) }).collect())
    }
    /// _liftOutOfRange
    pub fn lift_out_of_range(&mut self) -> i64 {
        let mut n = 0;
        let keys: Vec<Key> = self.board.v.iter().map(|x| x.0).collect();
        for k in keys {
            let p = match self.board.get(k) { Some(p) if p.kind == Kind::Token => p.clone(), _ => continue };
            // 0.4.1 placement.js: a summon stays while it is legal where it stands (range and tile); otherwise it is lifted
            if self.legal(&p, k.0, k.1, None) { continue; }
            let p = self.board.delete(k).unwrap();
            let _ = self.return_token(p, None, true);
            n += 1;
        }
        n
    }
    fn room_for_out_of_range(&self, owner_uid: u32, owner_key: Key, dir: Dir) -> bool {
        let stacks: Vec<u16> = self.hand.iter().chain(self.temp.iter()).flatten().filter(|p| p.kind == Kind::Token && p.owner_uid == Some(owner_uid)).map(|p| p.id).collect();
        let mut need: Vec<u16> = vec![];
        for (k, p) in &self.board.v {
            if p.kind != Kind::Token || p.owner_uid != Some(owner_uid) || stacks.contains(&p.id) { continue; }
            let at = Some((owner_key, owner_uid, dir));
            let range = self.summon_range(p, at);
            let out = self.summon_excluded(p, at);
            if range.map(|r| !r.contains(k)).unwrap_or(false) || out.map(|o| o.contains(k)).unwrap_or(false) { if !need.contains(&p.id) { need.push(p.id); } }
        }
        need.len() <= self.hand.iter().filter(|p| p.is_none()).count()
    }
    /// g.move(uid, to, dir)
    pub fn move_to_board(&mut self, uid: u32, r: i32, c: i32, dir: Dir) -> R {
        self.gate()?;
        let loc = match self.find(uid) { Some(l) if !matches!(l, Loc::Equipped { .. }) => l, _ => return Err(ERR_BAD_TARGET) };
        let kind = self.at(loc).kind;
        if kind == Kind::Item { return Err(ERR_BAD_TARGET); }
        if kind == Kind::Token { self.move_token_to_board(loc, r, c, dir) } else { self.move_chess_to_board(loc, r, c, dir) }
    }
    pub fn move_to_hand(&mut self, uid: u32, idx: usize) -> R {
        self.gate()?;
        let loc = match self.find(uid) { Some(l) if !matches!(l, Loc::Equipped { .. }) => l, _ => return Err(ERR_BAD_TARGET) };
        if self.at(loc).kind == Kind::Item { return Err(ERR_BAD_TILE); }
        if idx >= HAND_SIZE { return Err(ERR_BAD_TARGET); }
        self.move_to_hand_inner(loc, idx)
    }
    fn move_chess_to_board(&mut self, loc: Loc, r: i32, c: i32, dir: Dir) -> R {
        let piece = self.at(loc).clone();
        if !in_field(r, c) || !self.legal(&piece, r, c, None) { return Err(ERR_BAD_TILE); }
        let key = (r, c);
        let occ = self.board.get(key).cloned();
        if occ.as_ref().map(|o| o.uid) == Some(piece.uid) { return self.reorient(piece.uid, dir); }
        if let Loc::Board(src) = loc {
            if let Some(o) = &occ {
                let own_summon = o.kind == Kind::Token && o.owner_uid == Some(piece.uid);
                if !own_summon && !self.legal(o, src.0, src.1, None) { return Err(ERR_BAD_TILE); }
                // swap (JS Map.set on existing keys: both tiles keep their positions): src ← occ, key ← mover
                let mut moving = std::mem::replace(self.board.get_mut(src).unwrap(), o.clone());
                moving.dir = Some(dir);
                *self.board.get_mut(key).unwrap() = moving;
            } else {
                let mut moving = self.board.delete(src).unwrap();
                moving.dir = Some(dir);
                self.board.set(key, moving);
            }
            // 0.4.1: no _liftTokensOf here — recompute's _liftOutOfRange returns only the summons now illegal
            self.recompute();
            return Ok(());
        }
        if occ.as_ref().map(|o| o.kind != Kind::Chess).unwrap_or(true) && self.deploy_count() >= self.deploy_cap() { return Err(ERR_BOARD_FULL); }
        let mut moving = self.detach(loc);
        if let Some(o) = occ {
            // the occupant leaves the tile; the mover is set on the same key below (JS: delete then set → appended)
            let o = self.board.delete(key).unwrap();
            if o.kind == Kind::Chess { self.remove_tokens_of(o.uid); self.put_back(loc, o); } else { let _ = self.return_token(o, Some(loc), true); }
        }
        moving.dir = Some(dir);
        let muid = moving.uid;
        self.board.set(key, moving);
        self.grant_tokens_for(muid);
        self.recompute();
        Ok(())
    }
    fn reorient(&mut self, uid: u32, dir: Dir) -> R {
        let p = self.piece(uid).unwrap();
        if p.dir.unwrap_or(Dir::Right) == dir { return Ok(()); }
        if p.kind == Kind::Chess { if let Some(Loc::Board(k)) = self.find(uid) { if !self.room_for_out_of_range(uid, k, dir) { return Err(ERR_HAND_FULL); } } }
        self.piece_mut(uid).unwrap().dir = Some(dir);
        self.recompute();
        Ok(())
    }
    fn put_back(&mut self, loc: Loc, p: Piece) -> bool {
        let prefer = if let Loc::Hand(i) = loc { Some(i) } else { None };
        self.stow(p, true, prefer).is_some()
    }
    /// _returnToken → Err(piece) when refused
    fn return_token(&mut self, mut tok: Piece, prefer: Option<Loc>, allow_temp: bool) -> Result<(), Piece> {
        if let Some(stack) = self.hand.iter_mut().chain(self.temp.iter_mut()).flatten().find(|p| p.kind == Kind::Token && p.owner_uid == tok.owner_uid && p.id == tok.id) {
            stack.count = Some(stack.count.unwrap_or(1).max(1) + tok.count.unwrap_or(1).max(1));
            return Ok(());
        }
        tok.count = Some(tok.count.unwrap_or(1).max(1));
        if let Some(Loc::Hand(i)) = prefer { if self.hand[i].is_none() { self.hand[i] = Some(tok); return Ok(()); } }
        let t2 = tok.clone();
        if self.stow(tok, allow_temp, None).is_some() { Ok(()) } else { Err(t2) }
    }
    fn move_token_to_board(&mut self, loc: Loc, r: i32, c: i32, dir: Dir) -> R {
        let piece = self.at(loc).clone();
        if !in_field(r, c) { return Err(ERR_BAD_TILE); }
        let key = (r, c);
        let occ = self.board.get(key).cloned();
        let owner_after = match (loc, &occ) { (Loc::Board(src), Some(o)) if o.uid != piece.uid && Some(o.uid) == piece.owner_uid => Some((src, o.uid, o.dir.unwrap_or(Dir::Right))), _ => None };
        if !self.legal(&piece, r, c, owner_after) { return Err(ERR_BAD_TILE); }
        if occ.as_ref().map(|o| o.uid) == Some(piece.uid) { return self.reorient(piece.uid, dir); }
        if let Loc::Board(src) = loc {
            if let Some(o) = &occ {
                if !self.legal(o, src.0, src.1, None) { return Err(ERR_BAD_TILE); }
                let mut moving = std::mem::replace(self.board.get_mut(src).unwrap(), o.clone());
                moving.dir = Some(dir);
                *self.board.get_mut(key).unwrap() = moving;
            } else {
                let mut moving = self.board.delete(src).unwrap();
                moving.dir = Some(dir);
                self.board.set(key, moving);
            }
            self.recompute();
            return Ok(());
        }
        if occ.is_some() { return Err(ERR_BAD_TILE); }
        if !self.board.v.iter().any(|x| Some(x.1.uid) == piece.owner_uid) { return Err(ERR_BAD_TARGET); }
        if piece.count.unwrap_or(1).max(1) > 1 {
            let n = self.at(loc).count.unwrap_or(1).max(1) - 1;
            self.at_mut(loc).count = Some(n);
            let mut one = self.new_piece(Kind::Token, piece.id);
            one.count = Some(1); one.owner_uid = piece.owner_uid; one.dir = Some(dir);
            self.board.set(key, one);
        } else {
            let mut p = self.detach(loc);
            p.count = Some(1); p.dir = Some(dir);
            self.board.set(key, p);
        }
        self.recompute();
        Ok(())
    }
    fn move_to_hand_inner(&mut self, loc: Loc, idx: usize) -> R {
        let piece = self.at(loc).clone();
        let occ = self.hand[idx].clone();
        if occ.as_ref().map(|o| o.uid) == Some(piece.uid) { return Ok(()); }
        if piece.kind == Kind::Token {
            let src = match loc { Loc::Board(k) => k, _ => return self.swap_containers(loc, idx) };
            let tok = self.board.delete(src).unwrap();
            let prefer = if occ.is_none() { Some(Loc::Hand(idx)) } else { None };
            if let Err(t) = self.return_token(tok, prefer, false) { self.board.set(src, t); return Err(ERR_HAND_FULL); }
            self.recompute();
            return Ok(());
        }
        if let Loc::Board(src) = loc {
            let own_stack = |p: &Option<Piece>| matches!(p, Some(q) if q.kind == Kind::Token && q.owner_uid == Some(piece.uid));
            if occ.is_none() || own_stack(&occ) {
                let p = self.board.delete(src).unwrap();
                self.remove_tokens_of(piece.uid);
                self.hand[idx] = Some(p);
            } else if occ.as_ref().unwrap().kind == Kind::Chess {
                let o = occ.unwrap();
                if !self.legal(&o, src.0, src.1, None) { return Err(ERR_BAD_TILE); }
                let mut o2 = self.hand[idx].take().unwrap();
                o2.dir = Some(piece.dir.unwrap_or(Dir::Right));
                let ouid = o2.uid;
                let p = std::mem::replace(self.board.get_mut(src).unwrap(), o2);
                self.hand[idx] = Some(p);
                self.remove_tokens_of(piece.uid);
                self.grant_tokens_for(ouid);
            } else {
                let mut j = free_slot(&self.hand);
                if j.is_none() { j = (0..HAND_SIZE).find(|&i| own_stack(&self.hand[i])); }
                let j = match j { Some(j) => j, None => return Err(ERR_HAND_FULL) };
                let p = self.board.delete(src).unwrap();
                self.remove_tokens_of(piece.uid);
                self.hand[j] = Some(p);
            }
            self.recompute();
            return Ok(());
        }
        self.swap_containers(loc, idx)
    }
    fn swap_containers(&mut self, loc: Loc, idx: usize) -> R {
        let p = self.detach(loc);
        let occ = self.hand[idx].replace(p);
        if let Some(o) = occ { match loc { Loc::Hand(i) => self.hand[i] = Some(o), Loc::Temp(i) => self.put_temp(i, o), _ => {} } }
        self.recompute();
        Ok(())
    }

    // ================================================================ items.js
    /// g.equip(itemUid, targetUid)
    pub fn equip(&mut self, item_uid: u32, target_uid: u32) -> R {
        self.gate()?;
        let iloc = match self.find(item_uid) { Some(l) if self.at(l).kind == Kind::Item && matches!(l, Loc::Hand(_) | Loc::Temp(_)) => l, _ => return Err(ERR_BAD_TARGET) };
        if crate::game::item_row_only() && matches!(iloc, Loc::Temp(i) if i >= TEMP_SIZE) { return Err(ERR_BAD_TARGET); }
        let iid = self.at(iloc).id;
        let rec = self.d.it(iid);
        if rec.item_type != "EQUIP" { return Err(ERR_BAD_TARGET); }
        let tloc = match self.find(target_uid) { Some(l) if self.at(l).kind == Kind::Chess && !matches!(l, Loc::Equipped { .. }) => l, _ => return Err(ERR_BAD_TARGET) };
        let _ = tloc;
        if self.d.item_forbids_diy(iid) && self.d.ch(self.piece(target_uid).unwrap().id).is_diy { return Err(ERR_BAD_TARGET); }
        let consume = rec.kind.as_deref().map(|k| k.starts_with("consume_on_equip")).unwrap_or(false);
        if consume {
            if !self.has_item_handler(iid) { return Err(ERR_BAD_TARGET); }
            let off = self.take_replaced(target_uid);
            let item = self.at(iloc).clone();
            let mut ev = Ev { item: Some(item.clone()), target_uid: Some(target_uid), golden: rec.is_golden, keep: false, error: None, consumed_flag: true, ..Default::default() };
            self.dispatch_item(&item, Some(target_uid), Hook::Equip, &mut ev);
            if let Some(e) = ev.error {
                if let Some((p, i)) = off { if let Some(h) = self.piece_mut(target_uid) { let at = i.min(h.items.len()); h.items.insert(at, p); } }
                return Err(e);
            }
            if let Some((p, _)) = off {
                let mut e2 = Ev { item: Some(p.clone()), holder_uid: Some(target_uid), reason: "replace".into(), ..Default::default() };
                self.dispatch_item(&p, Some(target_uid), Hook::Destroy, &mut e2);
                self.release_item_stock(&p);
            }
            let again = self.find(item_uid);
            let mut detached = None;
            if let Some(a) = again { if !matches!(a, Loc::Equipped { .. }) { detached = Some(self.detach(a)); } }
            if ev.keep {
                if let Some(Loc::Hand(_) | Loc::Temp(_) | Loc::Board(_)) = self.find(target_uid) {
                    if self.piece(target_uid).unwrap().kind == Kind::Chess { let it = detached.take().unwrap_or(item.clone()); self.attach(target_uid, it); }
                }
            }
            if self.find(item_uid).is_none() { self.release_item_stock(&item); }
            self.stats.items_equipped += 1;
            self.check_item_merges(false);
            self.recompute();
            return Ok(());
        }
        let item = self.detach(iloc);
        if self.completes_item_merge(item.id) {
            let iuid = item.uid;
            if self.merge_item(item.id, Some(item.clone())).is_some() { self.recompute(); return Ok(()); }
            if self.find(iuid).is_none() { self.stow(item.clone(), true, None); }
            // JS then attaches `item` (the object) to the target: the stowed copy is the same object — detach it again
            if let Some(l) = self.find(iuid) { let it = self.detach(l); self.attach(target_uid, it); } else { self.attach(target_uid, item.clone()); }
        } else {
            self.attach(target_uid, item.clone());
        }
        self.stats.items_equipped += 1;
        let mut ev = Ev { item: Some(item.clone()), target_uid: Some(target_uid), golden: self.d.it(item.id).is_golden, consumed_flag: false, ..Default::default() };
        self.dispatch_item(&item, Some(target_uid), Hook::Equip, &mut ev);
        self.check_item_merges(false);
        self.recompute();
        Ok(())
    }
    /// _attach(target, item): replaces the oldest when full
    pub fn attach(&mut self, target_uid: u32, item: Piece) {
        let cap = self.d.equip_slots(self.piece(target_uid).unwrap().id) as usize;
        while self.piece(target_uid).unwrap().items.len() >= cap {
            let old = self.piece_mut(target_uid).unwrap().items.remove(0);
            let mut ev = Ev { item: Some(old.clone()), holder_uid: Some(target_uid), reason: "replace".into(), ..Default::default() };
            self.dispatch_item(&old, Some(target_uid), Hook::Destroy, &mut ev);
            self.release_item_stock(&old);
        }
        self.piece_mut(target_uid).unwrap().items.push(item);
    }
    fn take_replaced(&mut self, target_uid: u32) -> Option<(Piece, usize)> {
        let t = self.piece(target_uid).unwrap();
        if (t.items.len() as i64) < self.d.equip_slots(t.id) { return None; }
        let p = self.piece_mut(target_uid).unwrap().items.remove(0);
        Some((p, 0))
    }

    // ================================================================ prep.js
    /// g.reward(idx)
    pub fn pick_reward(&mut self, idx: usize) -> R {
        self.gate()?;
        let offer = match self.offers.first() { Some(o) => o.clone(), None => return Err(ERR_BAD_TARGET) };
        if idx >= offer.slots.len() { return Err(ERR_BAD_TARGET); }
        let slot = offer.slots[idx].clone();
        if slot.sold { return Err(ERR_SOLD_OUT); }
        let hand_full = self.hand_slot(slot.kind).is_none();
        if slot.kind == Kind::Item { if hand_full { return Err(ERR_HAND_FULL); } }
        else if slot.kind == Kind::Chess { if self.diy_unfilled(slot.id) || self.chess_excluded(slot.id) { return Err(ERR_BAD_TARGET); } if hand_full { return Err(ERR_HAND_FULL); } }
        else { return Err(ERR_BAD_TARGET); }
        let price = if slot.price.is_finite() && slot.price > 0.0 { slot.price.trunc() } else { 0.0 };
        if price > self.funds { return Err(ERR_NO_FUNDS); }
        self.offers[0].slots[idx].sold = true;
        let multi = matches!(offer.picks, Some(p) if p > 1);
        if multi {
            self.offers[0].taken += 1;
            let o = &self.offers[0];
            if o.taken >= o.picks.unwrap() || o.slots.iter().all(|s| s.sold) { self.offers.remove(0); }
        } else { self.offers.remove(0); }
        if price > 0.0 { self.spend(price); }
        if slot.kind == Kind::Item {
            let gained = self.acquire_item(slot.id, "reward", false, false, true, true);
            if gained.is_some() && offer.source == "band:band_cathy" { /* band_cathy is not this env's band */ }
        } else { self.acquire_chess(slot.id, "reward", true, false); }
        self.after_spend(price, "reward");
        self.recompute();
        Ok(())
    }
    /// setReady(on)
    pub fn set_ready(&mut self, on: bool) -> R {
        if !self.alive { return Err(ERR_ELIMINATED); }
        if self.phase != Phase::Prep { return Err(ERR_WRONG_PHASE); }
        if on && !self.command_drafts.is_empty() { return Err(ERR_BAD_TARGET); }
        // 0.4.1 basics.js tempBlocksReady: 规程 (version family) may ready with a non-empty temp
        if on && !self.temp_empty() && !self.d.regulation_layers() { return Err(ERR_TEMP_NOT_EMPTY); }
        if self.ready == on { return Ok(()); }
        self.ready = on;
        if !on {
            for u in self.temp_pieces() { if self.temp_due(u) > self.preps_ended as f64 { let pe = self.preps_ended; self.temp_due_set(u, pe); } }
            let pe = self.preps_ended;
            for o in self.offers.iter_mut() { if o.due > pe { o.due = pe; } }
        }
        Ok(())
    }

    // ================================================================ round.js
    /// recompute()
    pub fn recompute(&mut self) {
        self.deploy_map_now();
        if self.legality_stale { self.evict_illegal(); }
        self.lift_out_of_range();
        self.fill_split_hand();
        let before = std::mem::take(&mut self.bonds);
        // 0.4.1 round.js: a 规程 noStack bond keeps no layer balance (layers / pendingLayerGains / tempLayers)
        if self.d.regulation_layers() {
            let d = self.d.clone();
            self.layers.retain(|x| !d.no_layers(x.0));
            if let Some(t) = self.temp_layers.as_mut() { t.retain(|x| !d.no_layers(x.0)); }
        }
        self.bonds = self.compute_bonds();
        self.sync_command();
        // _reportActiveBonds
        if self.alive {
            let mut act = vec![]; let mut deact = vec![];
            for &b in &self.d.bond_ids {
                let was = before.get(b as usize).copied().flatten().map(|s| s.active).unwrap_or(false);
                let is = self.bonds[b as usize].map(|s| s.active).unwrap_or(false);
                if is && !was { act.push(b); } else if was && !is { deact.push(b); }
            }
            if !act.is_empty() || !deact.is_empty() {
                let mut ev = Ev { activated: act, deactivated: deact, ..Default::default() };
                self.dispatch(Hook::ActiveBonds, &mut ev);
            }
        }
    }
    /// the deploy map on the field the player deploys on now (PlayerState.deployMap)
    pub fn deploy_map_now(&mut self) -> Vec<(Key, bool)> {
        let field = self.deploy_field_of();
        if self.deploy_map.is_some() && self.deploy_field.is_some() && self.deploy_field != Some(field) { self.deploy_map = None; self.legality_stale = true; }
        if self.deploy_map.is_none() { self.deploy_map = Some(crate::board::build_deploy_map(self.d, self.stage_id.as_deref(), field)); }
        self.deploy_field = Some(field);
        self.deploy_map.clone().unwrap()
    }
    /// Match.deployFieldOf: 'bossL' while the boss round's waves are planned (solo: the left half)
    pub fn deploy_field_of(&self) -> &'static str { if self.boss_wave.is_some() { "bossL" } else { "normal" } }
    /// _evictIllegal
    fn evict_illegal(&mut self) {
        self.legality_stale = false;
        for kind in [Kind::Chess, Kind::Token] {
            for k in self.board.order() {
                let p = match self.board.get(k) { Some(p) if p.kind == kind => p.clone(), _ => continue };
                if self.legal(&p, k.0, k.1, None) { continue; }
                let p = self.board.delete(k).unwrap();
                let uid = p.uid;
                let ok = if kind == Kind::Chess { self.stow(p.clone(), true, None).is_some() } else { self.return_token(p.clone(), None, true).is_ok() };
                if !ok { self.board.set(k, p); continue; }
                if kind == Kind::Chess { self.remove_tokens_of(uid); }
            }
        }
    }
    /// computeBonds
    pub fn compute_bonds(&self) -> Vec<Option<BondState>> {
        crate::bonds::compute_bonds(self.d, &self.board, &self.hand, &self.layers, &self.bond_count_bonus)
    }
}

/// shared/constants.js BOND_LAYER_CAP: the one bond layer cap (prep and battle; a balance change that moves it edits
/// shared/constants.js — re-check this mirror, NOTES.md 平衡调整核对清单)
pub const BOND_LAYER_CAP: f64 = 999.0;
/// shared/constants.js layerGainRoom(before, n): min(n, BOND_LAYER_CAP − before), never negative
pub fn layer_gain_room(before: f64, n: f64) -> f64 {
    if !(n > 0.0) { return 0.0; }
    let b = if before.is_finite() && before > 0.0 { before } else { 0.0 };
    (n.min(BOND_LAYER_CAP - b)).max(0.0)
}

/// board.js canPlace(map, pos, r, c)
pub fn can_place(map: &[(Key, bool)], pos: &str, r: i32, c: i32) -> bool {
    if !in_field(r, c) { return false; }
    let cls = match map.iter().find(|x| x.0 == (r, c)) { Some(x) => x.1, None => return false };
    match pos { "melee" => cls, "high" => !cls, _ => true }
}

/// acquire.js carrySellPrice
fn carry_sell_price<'a>(elite: &mut Piece, copies: impl Iterator<Item = &'a Piece>, table: f64) {
    let mut best: Option<&Piece> = None;
    for p in copies {
        if let Some(n) = p.meta.get("sellPrice").and_then(|x| x.as_f64()) {
            if n.is_finite() && best.map(|b| n > b.meta["sellPrice"].as_f64().unwrap()).unwrap_or(true) { best = Some(p); }
        }
    }
    let b = match best { Some(b) => b, None => return };
    let sp = b.meta["sellPrice"].as_f64().unwrap();
    if !(sp > table) { return; }
    elite.meta.insert("sellPrice".into(), json!(sp.trunc()));
    if let Some(sb) = b.meta.get("sellBonus").and_then(|x| x.as_f64()) { if sb.is_finite() { elite.meta.insert("sellBonus".into(), json!(sb)); } }
    if crate::jsv::truthy(b.meta.get("sellFixed")) { elite.meta.insert("sellFixed".into(), Value::Bool(true)); }
}
