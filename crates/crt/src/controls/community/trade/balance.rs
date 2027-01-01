//! Autobalance edits an offer. Only the normal confirmation path may
//! accept it, including a refusal or the warning about lost credit.
use super::{CommunityInput, CommunityMenu, Draft, Npc, TradeRow, World};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// Prefer the smallest non-debt, then the least remaining debt. This
/// also orders an unpayable offer without negating i64::MIN.
fn rank(balance: i64) -> (bool, u64) {
    (balance < 0, balance.unsigned_abs())
}

/// A reachable total needs just one predecessor. Positive prices, descending
/// traversal and first insertion keep ties in inventory order. Binary packs
/// represent all counts up to the available stock in at most 16 passes.
fn change(rows: &[&TradeRow], target: u64, buying: bool) -> Vec<u16> {
    const MAX_TOTALS: usize = 16_384;
    const MAX_STEPS: usize = 250_000;
    let mut totals = BTreeMap::from([(0_u64, (0, 0_usize, 0_u16))]);
    let mut steps = 0;
    let mut over = u64::MAX;
    'search: for (i, row) in rows.iter().enumerate() {
        let price = u64::from(row.price.unwrap_or(0));
        let mut left = row.quantity;
        let mut pack = 1_u16;
        while left > 0 {
            let count = left.min(pack);
            left -= count;
            pack = pack.saturating_mul(2);
            let cost = price * u64::from(count);
            if cost == 0 || (buying && cost > target) {
                continue;
            }
            let previous: Vec<_> = totals.range(..target).rev().map(|(&sum, _)| sum).collect();
            for sum in previous {
                let next = sum.saturating_add(cost);
                if next <= target || (!buying && next < over) {
                    totals.entry(next).or_insert((sum, i, count));
                    if next >= target {
                        over = next;
                    }
                }
                steps += 1;
                if over == target || totals.len() >= MAX_TOTALS || steps >= MAX_STEPS {
                    break 'search;
                }
            }
        }
    }
    let mut sum = if over == u64::MAX {
        *totals.last_key_value().expect("zero total").0
    } else {
        over
    };
    let mut counts = vec![0_u16; rows.len()];
    while sum > 0 {
        let (previous, i, count) = totals[&sum];
        counts[i] += count;
        sum = previous;
    }
    counts
}

impl CommunityMenu {
    pub(super) fn balance(&self, world: &World, npc: &Npc, rows: &[&TradeRow]) -> Result<Draft> {
        let buying = self.input == CommunityInput::Buy;
        let fee = self.tuition(world, npc);
        let quote = |draft: &Draft| world.trade_quote(npc.id, &draft.deal(false), fee);
        let mut best = self.draft();
        let original = quote(&best)?;
        let rows: Vec<_> = rows
            .iter()
            .copied()
            .filter(|r| r.price.unwrap_or(0) > 0)
            .collect();
        if original.free || original.balance == 0 || rows.is_empty() {
            return Ok(best);
        }
        let mut trial = best.clone();
        let mut score = rank(original.balance);
        let mut consider = |draft: &Draft| -> Result<i64> {
            let balance = quote(draft)?.balance;
            if rank(balance) < score {
                best = draft.clone();
                score = rank(balance);
            }
            Ok(balance)
        };
        for row in &rows {
            trial.set(row, 0, buying);
        }
        let empty = consider(&trial)?;
        if (buying && empty <= 0) || (!buying && empty >= 0) {
            return Ok(best);
        }
        if rows.len() > 1 {
            // BN uses the displayed unit prices for category change. Verify
            // against actual quotes: the rules round a whole line together.
            let counts = change(&rows, empty.unsigned_abs(), buying);
            for (row, n) in rows.iter().zip(counts) {
                trial.set(row, n, buying);
            }
            if consider(&trial)? == 0 {
                return Ok(best);
            }
        }
        // Search the real quote for a single item. For a category the
        // prefix also supplies a bounded fallback if the change search
        // exhausted its budget or rounding left a shortfall.
        let mut lo = 0;
        let mut hi = rows.len();
        let mut prefix = |count: usize| -> Result<i64> {
            for (i, row) in rows.iter().enumerate() {
                trial.set(row, if i < count { row.quantity } else { 0 }, buying);
            }
            consider(&trial)
        };
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if (prefix(mid)? >= 0) == buying {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        prefix(lo)?;
        let row = rows.get(lo).context("no eligible items")?;
        let (mut low, mut high) = (0_u16, row.quantity);
        while low < high {
            let mid = low + (high - low) / 2;
            trial.set(row, mid, buying);
            if (consider(&trial)? >= 0) == buying {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        trial.set(row, low, buying);
        consider(&trial)?;
        Ok(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock(price: u32, quantity: u16) -> TradeRow {
        TradeRow {
            name: "stock".into(),
            physical: None,
            price: Some(price),
            quantity,
        }
    }

    /// Compare every reachable balance of a small non-greedy category
    /// against an exhaustive count, for both the buy and sell directions.
    #[test]
    fn bounded_change_keeps_the_best_non_debt() {
        let rows = [stock(7, 2), stock(5, 3), stock(3, 4)];
        let rows = [&rows[0], &rows[1], &rows[2]];
        for buying in [false, true] {
            for target in 1..=45 {
                let score = |amounts: &[u16]| {
                    let value: i64 = rows
                        .iter()
                        .zip(amounts)
                        .map(|(row, &n)| {
                            assert!(n <= row.quantity);
                            i64::from(row.price.unwrap()) * i64::from(n)
                        })
                        .sum();
                    rank(if buying {
                        target - value
                    } else {
                        value - target
                    })
                };
                let mut best = score(&[0; 3]);
                for a in 0..=2 {
                    for b in 0..=3 {
                        for c in 0..=4 {
                            best = best.min(score(&[a, b, c]));
                        }
                    }
                }
                assert_eq!(score(&change(&rows, target as u64, buying)), best);
            }
        }
    }

    /// Large prices and full stacks must stay bounded even when the target
    /// is beyond the available goods. Equal totals retain the earliest row.
    #[test]
    fn big_stacks_do_not_overflow_or_change_ties() {
        let pile = stock(u32::MAX, u16::MAX);
        let rows = vec![&pile; 4096];
        let counts = change(&rows, i64::MIN.unsigned_abs(), false);
        assert_eq!(counts.len(), rows.len());
        assert!(counts[0] > 0);
        assert!(counts[1..].iter().all(|&n| n == 0));
        assert_eq!(change(&rows, u64::from(u32::MAX), true)[0], 1);
    }
}
