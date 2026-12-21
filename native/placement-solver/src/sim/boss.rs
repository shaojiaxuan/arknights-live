//! The leader pool of a boss / hidden battle and the engine's pool paths:
//! server/match/finalAssault.js SharedBossPool behind a CreditPool (the match's server-run boss field), spec.js
//! LocalBossPool (a battle rebuilt from its spec alone), battle/spawns.js _syncBossHp / _bossSync, attack/health.js
//! leaderHitCancelled (限伤) and the pool branch of applyHpDecrease, attack/helpers.js hasHp.
use super::{Battle, UId};
use crate::jsmath;
use super::ledger::{BossLedger, LedgerError};

/// shared/constants.js BOSS_HIT_LIMIT (限伤: a single hit of ≥ this much on a leader is cancelled)
pub const BOSS_HIT_LIMIT: f64 = 300000.0;
/// sim/constants.js BOSS_POOL_MIN_HP (a hit that would leave less takes the rest)
pub const BOSS_POOL_MIN_HP: f64 = 1.0;

/// Only positive finite hits are eligible for the offline leader ledger.
/// The conversion to f32 precedes the ceiling, including at the hit limit.
pub(super) fn integer_hit(amount: f64) -> f64 {
    if !amount.is_finite() || amount <= 0.0 { return 0.0; }
    (amount as f32).ceil() as f64
}

#[derive(Clone, Debug)]
pub enum BossPool {
    Sequenced { ledger: Box<BossLedger>, offline: bool },
    /// CreditPool { acked, cum } over SharedBossPool { maxHp, hp } — one field, so the shared hp is this battle's own
    Credit { max_hp: f64, hp: f64, acked: f64, cum: f64 },
    /// LocalBossPool { maxHp, serverHp, cum, acked }
    Local { max_hp: f64, server_hp: f64, cum: f64, acked: f64 },
    /// a bare SharedBossPool { maxHp, hp } (the teacher's / the bot's boss rehearsals hand the pool itself to the battle)
    Shared { max_hp: f64, hp: f64 },
}

impl BossPool {
    /// `new CreditPool(new SharedBossPool(maxHp))` with the pool at `hp` (a pool another field already hit)
    pub fn credit(max_hp: f64, hp: f64) -> BossPool {
        let max_hp = jsmath::max(1.0, max_hp);
        if crate::realfix::on(crate::realfix::BOSSACK) && max_hp.is_finite() && (0.0..=max_hp).contains(&hp) {
            return BossPool::Sequenced { ledger: Box::new(BossLedger::new(max_hp, hp)), offline: true };
        }
        BossPool::Credit { max_hp, hp, acked: 0.0, cum: 0.0 }
    }
    /// External replay. Only the host may advance the sequence and acknowledge hits.
    pub fn sequenced(max_hp: f64, hp: f64) -> Self {
        Self::Sequenced { ledger: Box::new(BossLedger::new(max_hp, hp)), offline: false }
    }
    pub(super) fn close_frame(&mut self) {
        if let Self::Sequenced { ledger, offline: true } = self { ledger.close_offline_group(); }
    }
    /// `new LocalBossPool(maxHp, hp)`
    pub fn local(max_hp: f64, hp: Option<f64>) -> BossPool {
        let m = if max_hp.is_finite() && max_hp != 0.0 { jsmath::max(1.0, max_hp) } else { 1.0 };
        let server_hp = match hp { Some(h) if h.is_finite() => jsmath::max(0.0, jsmath::min(m, h)), _ => m };
        BossPool::Local { max_hp: m, server_hp, cum: 0.0, acked: 0.0 }
    }
    /// `new SharedBossPool(maxHp)`
    pub fn shared(max_hp: f64) -> BossPool { let m = jsmath::max(1.0, max_hp); BossPool::Shared { max_hp: m, hp: m } }
    pub fn max_hp(&self) -> f64 { match self { BossPool::Sequenced { ledger, .. } => ledger.max_hp(), BossPool::Credit { max_hp, .. } | BossPool::Local { max_hp, .. } | BossPool::Shared { max_hp, .. } => *max_hp } }
    pub fn hp(&self) -> f64 {
        match self {
            BossPool::Sequenced { ledger, offline } => {
                // Keep an externally driven leader alive until a confirmed kill.
                if !offline && ledger.confirmed_hp() > 0. { ledger.projected_hp().max(BOSS_POOL_MIN_HP) }
                else { ledger.projected_hp() }
            }
            BossPool::Credit { hp, .. } | BossPool::Shared { hp, .. } => *hp,
            BossPool::Local { server_hp, cum, acked, .. } => { let h = server_hp - jsmath::max(0.0, cum - acked); if h < BOSS_POOL_MIN_HP { 0.0 } else { h } }
        }
    }
    /// pool.damage(playerId, amount) → the hp the pool lost (the per-player tallies only feed the match's stats)
    pub fn damage(&mut self, amount: f64) -> f64 {
        if !amount.is_finite() || amount <= 0.0 { return 0.0; }
        match self {
            BossPool::Sequenced { ledger, offline } => {
                let before = ledger.projected_hp();
                if ledger.record(amount).is_err() { return 0.; }
                let floor = if !*offline && ledger.confirmed_hp() > 0. { BOSS_POOL_MIN_HP } else { 0. };
                before.max(floor) - ledger.projected_hp().max(floor)
            }
            BossPool::Credit { hp, acked, cum, .. } => {
                let before = *cum;
                *cum += amount;
                let credit = jsmath::max(0.0, *cum - jsmath::max(before, *acked));
                if credit <= 0.0 { return 0.0; }
                // SharedBossPool.damage
                if !(credit > 0.0) || *hp <= 0.0 { return 0.0; }
                let dealt = if *hp - credit < BOSS_POOL_MIN_HP { *hp } else { credit };
                *hp -= dealt;
                dealt
            }
            BossPool::Shared { hp, .. } => {
                if *hp <= 0.0 { return 0.0; }
                let dealt = if *hp - amount < BOSS_POOL_MIN_HP { *hp } else { amount };
                *hp -= dealt;
                dealt
            }
            BossPool::Local { .. } => {
                let left = self.hp();
                if left <= 0.0 { return 0.0; }
                let dealt = if left - amount < BOSS_POOL_MIN_HP { left } else { amount };
                if let BossPool::Local { cum, .. } = self { *cum += dealt; }
                dealt
            }
        }
    }
}

impl Battle {
    /// Pass an empty ID list and no snapshot to advance without a reply.
    pub fn update_boss_seq(&mut self, seq: u64, ids: &[u64], snapshot: Option<f64>) -> Result<f64, LedgerError> {
        let Some(BossPool::Sequenced { ledger, offline: false }) = &mut self.shared_boss else {
            return Err(LedgerError::WrongPool);
        };
        let hp = ledger.confirm(seq, ids, snapshot)?;
        self.boss_sync();
        Ok(hp)
    }
    fn pool_hp(&self) -> f64 { self.shared_boss.as_ref().map(|p| p.hp()).unwrap_or(0.0) }
    /// helpers.js hasHp(u)
    pub fn has_hp(&self, u: UId) -> bool { let x = &self.units[u]; x.alive && if x.boss_pool { self.pool_hp() > 0.0 } else { x.hp > 0.0 } }
    /// a unit's death test after a hit: `target.bossPool ? target.bossPool.hp <= 0 : target.hp <= 0`
    pub fn hp_gone(&self, u: UId) -> bool { if self.units[u].boss_pool { self.pool_hp() <= 0.0 } else { self.units[u].hp <= 0.0 } }
    /// spawns.js _syncBossHp(e)
    pub fn sync_boss_hp(&mut self, e: UId) {
        if !self.units[e].boss_pool { return; }
        let (max_hp, hp) = match &self.shared_boss { Some(p) => (p.max_hp(), p.hp()), None => return };
        if max_hp.is_finite() && max_hp > 0.0 && self.units[e].base.max_hp != max_hp { self.units[e].base.max_hp = max_hp; self.units[e].mark_dirty(); }
        let ratio = if max_hp > 0.0 { if hp.is_finite() { jsmath::max(0.0, hp) / max_hp } else { 1.0 } } else { 0.0 };
        let mh = self.units[e].s().max_hp;
        self.units[e].hp = mh * jsmath::min(1.0, ratio);
    }
    /// spawns.js _bossSync()
    #[inline(never)] pub fn boss_sync(&mut self) {
        if self.shared_boss.is_none() { return; }
        let mut __li = 0usize;
        while __li < self.enemies.len() { let e = self.enemies[__li]; __li += 1;
            if !(self.units[e].alive && self.units[e].boss_pool) { continue; }
            self.sync_boss_hp(e);
            if self.pool_hp() <= 0.0 { self.kill(e, None); }
        }
    }
    /// health.js leaderHitCancelled(battle, target, amount) (the 'hitCap' fx is display only)
    pub fn leader_hit_cancelled(&self, target: UId, amount: f64) -> bool {
        if !(BOSS_HIT_LIMIT > 0.0) || !self.units[target].is_boss || (self.kind != "boss" && self.kind != "hidden") { return false; }
        let hit = if crate::realfix::on(crate::realfix::HITROUND) { integer_hit(amount) } else { amount.ceil() };
        hit >= BOSS_HIT_LIMIT
    }
    /// the pool branch of applyHpDecrease: the pool's real drop (`dealt`), credited to the hitting player's bossDamage
    pub fn pool_hp_decrease(&mut self, credit: Option<UId>, target: UId, hp_amount: f64) -> f64 {
        let before = self.pool_hp();
        let pid = credit.filter(|&c| self.units[c].side == super::unit::Side::Ally).and_then(|c| self.units[c].owner_id.clone());
        if hp_amount > 0.0 { if let Some(p) = self.shared_boss.as_mut() { p.damage(hp_amount); } }
        let mut dealt = jsmath::max(0.0, before - self.pool_hp());
        if !dealt.is_finite() { dealt = 0.0; }
        if pid.is_some() { if let Some(pp) = self.pp(pid.as_deref()) { pp.boss_damage += dealt; } }
        if dealt > 0.0 { if let Some(c) = credit {
            let t = self.time;
            match self.leader_tally.iter_mut().find(|x| x.0 == c) {
                Some(x) => { x.1 += dealt; x.2 += 1; if x.3 == t { x.4 += 1; } else { x.3 = t; x.4 = 1; } if x.4 > x.5 { x.5 = x.4; } }
                None => self.leader_tally.push((c, dealt, 1, t, 1, 1)),
            }
        } }
        self.sync_boss_hp(target);
        dealt
    }
}
