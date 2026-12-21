//! One seat's leader damage. Sequence numbers belong to the transport, not the
//! simulation clock. Offline fields close a local group at the end of each step.
use super::boss::BOSS_POOL_MIN_HP;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct BossLedger {
    max: f64,
    confirmed: f64,
    seq: u64,
    closed: bool,
    pending: VecDeque<(u64, f64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LedgerError {
    Stale,
    Future,
    Duplicate,
    Unknown,
    InvalidHp,
    Closed,
    InvalidHit,
    WrongPool,
}

fn remaining(hp: f64) -> f64 {
    if hp < BOSS_POOL_MIN_HP {
        0.0
    } else {
        hp
    }
}

impl BossLedger {
    pub fn new(max: f64, hp: f64) -> Self {
        assert!(max.is_finite() && max >= 1. && (0.0..=max).contains(&hp));
        Self {
            max,
            confirmed: hp,
            seq: 0,
            closed: false,
            pending: VecDeque::new(),
        }
    }
    pub fn max_hp(&self) -> f64 {
        self.max
    }
    pub fn confirmed_hp(&self) -> f64 {
        self.confirmed
    }
    pub fn pending_groups(&self) -> usize {
        self.pending.len()
    }
    pub fn projected_hp(&self) -> f64 {
        remaining(self.confirmed - self.pending.iter().map(|v| v.1).sum::<f64>())
    }
    /// Expiry rolls back the provisional debit only. A gap of exactly 90 is valid.
    pub fn advance(&mut self, seq: u64) -> Result<usize, LedgerError> {
        if seq < self.seq {
            return Err(LedgerError::Stale);
        }
        if seq != self.seq {
            self.closed = false;
        }
        self.seq = seq;
        let before = self.pending.len();
        while self.pending.front().is_some_and(|g| seq - g.0 > 90) {
            self.pending.pop_front();
        }
        Ok(before - self.pending.len())
    }
    /// Input has already passed damage rounding and the per-hit limit. Keep
    /// full groups even when a different, still provisional hit would kill.
    pub fn record(&mut self, amount: f64) -> Result<(), LedgerError> {
        if self.closed {
            return Err(LedgerError::Closed);
        }
        if !amount.is_finite() || amount <= 0.0 {
            return Err(LedgerError::InvalidHit);
        }
        if let Some((n, total)) = self.pending.back_mut() {
            if *n == self.seq {
                if !(*total + amount).is_finite() {
                    return Err(LedgerError::InvalidHit);
                }
                *total += amount;
                return Ok(());
            }
        }
        self.pending.push_back((self.seq, amount));
        Ok(())
    }
    /// With no snapshot, predict the next confirmed HP using only accepted IDs.
    /// Reject malformed batches atomically. An authoritative snapshot can also
    /// cover already expired groups and damage dealt by other seats.
    pub fn confirm(
        &mut self,
        seq: u64,
        ids: &[u64],
        snapshot: Option<f64>,
    ) -> Result<f64, LedgerError> {
        if seq < self.seq {
            return Err(LedgerError::Stale);
        }
        if let Some(hp) = snapshot {
            if !(0.0..=self.confirmed).contains(&hp) {
                return Err(LedgerError::InvalidHp);
            }
        }
        let mut accepted = 0.;
        for (i, &n) in ids.iter().enumerate() {
            if n > seq {
                return Err(LedgerError::Future);
            }
            if ids[..i].contains(&n) {
                return Err(LedgerError::Duplicate);
            }
            if let Some(g) = self.pending.iter().find(|g| g.0 == n && seq - n <= 90) {
                accepted += g.1;
            } else if snapshot.is_none() {
                return Err(LedgerError::Unknown);
            }
        }
        self.advance(seq)?;
        if ids.contains(&seq) {
            self.closed = true;
        }
        self.pending.retain(|g| !ids.contains(&g.0));
        self.confirmed = snapshot.unwrap_or_else(|| remaining(self.confirmed - accepted));
        Ok(self.confirmed)
    }

    pub(super) fn close_offline_group(&mut self) {
        let n = self.seq;
        if !self.pending.is_empty() {
            self.confirm(n, &[n], None).expect("one open local group");
        }
        self.advance(n + 1).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::{BossLedger, LedgerError::*};
    #[test]
    fn batches_are_atomic_and_idempotent() {
        let mut l = BossLedger::new(100., 100.);
        l.record(20.).unwrap();
        l.record(7.).unwrap();
        l.advance(1).unwrap();
        l.record(40.).unwrap();
        assert_eq!((l.projected_hp(), l.confirmed_hp()), (33., 100.));
        assert_eq!(l.confirm(1, &[0, 0], None), Err(Duplicate));
        assert_eq!(l.confirm(1, &[0, 2], None), Err(Future));
        assert_eq!(l.confirm(1, &[1], None), Ok(60.));
        assert_eq!(l.record(1.), Err(Closed));
        assert_eq!(l.confirm(1, &[0, 1], None), Err(Unknown));
        assert_eq!(l.confirm(0, &[0], None), Err(Stale));
        assert_eq!(l.confirm(2, &[0], None), Ok(33.));
        assert_eq!(l.confirm(2, &[0], Some(33.)), Ok(33.));
        assert_eq!(l.confirm(2, &[], Some(60.)), Err(InvalidHp));
        assert_eq!(l.pending_groups(), 0);
    }
    #[test]
    fn recover_only_after_ninety_sequences() {
        let mut l = BossLedger::new(100., 100.);
        l.record(130.).unwrap();
        l.advance(1).unwrap();
        l.record(5.).unwrap();
        assert_eq!(l.advance(90), Ok(0));
        assert_eq!(l.projected_hp(), 0.);
        assert_eq!(l.advance(91), Ok(1));
        assert_eq!(l.projected_hp(), 95.);
        assert_eq!(l.confirm(91, &[0], None), Err(Unknown));
        assert_eq!(l.confirm(91, &[0], Some(10.)), Ok(10.));
        assert_eq!(l.projected_hp(), 5.);
        assert_eq!(l.confirm(91, &[1], None), Ok(5.));
    }
}
