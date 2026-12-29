//! Runtime rules for Molotov cocktails, acid bombs, incendiary grenades and
//! firecrackers. Kept behind `gates::COMBAT_INCENDIARIES`.

use super::{ActiveExplosive, BombSound, RangedReport};
use crate::{
    catalog::ThrownTool, world::gates, ExplosionStats, FieldKind, Point, UseRule, World,
    MOVES_PER_TURN,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const FIRECRACKER_BANG_VOLUME: u8 = 80;
const INCENDIARY_BLAST_VOLUME: u8 = 71;
const INCENDIARY_FLAME_REACH: i32 = 5;
const FLAME_SHIFT: i32 = INCENDIARY_FLAME_REACH;

/// Intensity of one square of a Molotov burst: `1 + one_in(3) + one_in(5)`.
fn heat(third: u64, fifth: u64) -> u8 {
    1 + u8::from(third == 0) + u8::from(fifth == 0)
}

/// Number of firecrackers fired in one salvo (`rng(4, 6)`, capped at `left`).
fn salvo(left: u8, roll: u64) -> u8 {
    let want = 4 + (roll as u8).min(2);
    want.min(left)
}

/// Squares of one incendiary flame line that lie on a map of `size`.
/// Shift both endpoints by +5 so `Point::line_to` never clamps negative values.
fn flame(at: Point, by: (i32, i32), size: (u16, u16)) -> Vec<Point> {
    let start = Point {
        x: (i32::from(at.x) + FLAME_SHIFT) as u16,
        y: (i32::from(at.y) + FLAME_SHIFT) as u16,
    };
    let end = Point {
        x: (i32::from(at.x) + by.0 + FLAME_SHIFT) as u16,
        y: (i32::from(at.y) + by.1 + FLAME_SHIFT) as u16,
    };
    start
        .line_to(end)
        .filter_map(|p| {
            let x = p.x.checked_sub(FLAME_SHIFT as u16)?;
            let y = p.y.checked_sub(FLAME_SHIFT as u16)?;
            (x < size.0 && y < size.1).then_some(Point { x, y })
        })
        .collect()
}

/// Advance a pack's `turns_active` counter using `turns_per_charge` (strict
/// `>`), matching BN `item::process_tool`: in turn 8 (`ticks = 8 > 7`) one
/// charge is dropped before `firecracker_pack_act` fires.
fn drain_pack_tick(left: u8, ticks: u8, turns_per_charge: u32) -> (u8, u8) {
    if turns_per_charge == 0 || u32::from(ticks) <= turns_per_charge {
        return (left, ticks);
    }
    let step = turns_per_charge.min(u32::from(u8::MAX)) as u8;
    let mut remaining = left;
    let mut count = ticks;
    while count > step {
        remaining = remaining.saturating_sub(1);
        count -= step;
    }
    (remaining, count)
}

impl World<'_> {
    pub fn incendiaries_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_INCENDIARIES) && self.ranged_enabled()
    }

    pub(in crate::world) fn lay_fields(&mut self, kind: FieldKind, squares: Vec<(Point, u8)>) {
        if self.environment.is_none() {
            return;
        }
        let filtered: Vec<_> = squares
            .into_iter()
            .filter(|&(p, level)| level > 0 && self.map.at(p).is_some())
            .collect();
        if !filtered.is_empty() {
            self.put_field_area(kind, filtered);
        }
    }

    pub(in crate::world) fn set_off(&mut self, tool: ThrownTool, at: Point, now: u64) {
        match tool {
            ThrownTool::Molotov => {
                let squares: Vec<_> = self.nearby_squares(at, 1).collect();
                let mut rolls = self.ranged_state().rolls;
                let cells: Vec<_> = squares
                    .into_iter()
                    .map(|p| (p, heat(rolls.below(3), rolls.below(5))))
                    .collect();
                self.ranged_state().rolls = rolls;
                self.lay_fields(FieldKind::Fire, cells);
                self.fire_thrown();
            }
            ThrownTool::Acid => {
                let cells: Vec<_> = self.nearby_squares(at, 1).map(|p| (p, 3)).collect();
                self.lay_fields(FieldKind::Acid, cells);
            }
            ThrownTool::Incendiary => {
                let size = (self.map.width(), self.map.height());
                let mut rolls = self.ranged_state().rolls;
                let flames = 3 + rolls.below(3);
                let mut fire = Vec::new();
                for _ in 0..flames {
                    let dx = rolls.below(11) as i32 - INCENDIARY_FLAME_REACH;
                    let dy = rolls.below(11) as i32 - INCENDIARY_FLAME_REACH;
                    let raw = flame(at, (dx, dy), size);
                    // Draw one roll for every square on the raw line so map
                    // edges do not bend the RNG stream relative to BN.
                    let start = Point {
                        x: (i32::from(at.x) + FLAME_SHIFT) as u16,
                        y: (i32::from(at.y) + FLAME_SHIFT) as u16,
                    };
                    let end = Point {
                        x: (i32::from(at.x) + dx + FLAME_SHIFT) as u16,
                        y: (i32::from(at.y) + dy + FLAME_SHIFT) as u16,
                    };
                    let mut raw_iter = raw.into_iter().peekable();
                    for p in start.line_to(end) {
                        let intensity = rolls.below(3) as u8;
                        let mapped =
                            p.x.checked_sub(FLAME_SHIFT as u16)
                                .zip(p.y.checked_sub(FLAME_SHIFT as u16))
                                .map(|(x, y)| Point { x, y });
                        if mapped.is_some() && raw_iter.peek() == mapped.as_ref() {
                            if let Some(cell) = raw_iter.next() {
                                fire.push((cell, intensity));
                            }
                        }
                    }
                }
                self.ranged_state().rolls = rolls;
                self.lay_fields(FieldKind::Fire, fire);
                let cloud: Vec<_> = self.nearby_squares(at, 2).map(|p| (p, 3)).collect();
                self.lay_fields(FieldKind::Incendiary, cloud);
                let blast = ExplosionStats::from_power(8., 0.8, false);
                self.incendiary_blast(at, blast, now, INCENDIARY_BLAST_VOLUME);
                self.fire_thrown();
            }
            ThrownTool::Firecracker => {
                self.noise(at, FIRECRACKER_BANG_VOLUME, now);
            }
            ThrownTool::FirecrackerPack => {}
        }
    }

    /// One salvo of a burning pack of firecrackers. Returns the charge with
    /// its next deadline while bangs remain, or `None` when the pack is spent.
    pub(super) fn crackle(&mut self, bomb: ActiveExplosive, now: u64) -> Option<ActiveExplosive> {
        let position = self.explosive_place(&bomb)?;
        let turns_per_charge = self
            .map
            .catalog()
            .item_kind(&bomb.item_id)
            .and_then(|kind| self.item_definition(kind))
            .map_or(0, |def| def.turns_per_charge);
        let initial_left = bomb.rounds.unwrap_or(ThrownTool::BANGS);
        // On a fresh pack (fuse 3) or imported pack (age + fuse = 3), salvo 1
        // runs on turn 3 after lighting.
        let initial_ticks = bomb.ticks.unwrap_or(3);
        let (left, ticks) = drain_pack_tick(initial_left, initial_ticks, turns_per_charge);
        if left == 0 {
            return None;
        }
        let mut rolls = self.ranged_state().rolls;
        let count = salvo(left, rolls.below(3));
        self.ranged_state().rolls = rolls;
        if count > 0 {
            self.noise(position, FIRECRACKER_BANG_VOLUME, now);
            self.ranged_state().report = Some(RangedReport {
                projectile: bomb.item_id.clone(),
                target: position,
                impact: position,
                path: Vec::new(),
                explosion_radius: 0,
                pellets: u16::from(count),
                thrown: None,
                burst: None,
                cover: None,
                grazed: false,
                turrets: Vec::new(),
            });
        }
        let remaining = left - count;
        (remaining > 0).then_some(ActiveExplosive {
            position,
            detonate_at: now.saturating_add(SECOND),
            rounds: Some(remaining),
            ticks: Some(ticks.saturating_add(1)),
            ..bomb
        })
    }

    /// Return the spent canister of an incendiary grenade: into the pack if
    /// it was carried, else onto the ground if an item can lie there.
    pub(super) fn drop_incendiary_canister(&mut self, item_id: &str, at: Point, carried: bool) {
        if self.hp == 0 {
            return;
        }
        let data = self.map.catalog();
        let Some(kind) = data.item_kind(item_id) else {
            return;
        };
        let active = data.incendiary_pin(kind).map_or(kind, |(active, _)| active);
        let Some(revert_id) = self
            .item_definition(active)
            .and_then(|d| d.revert_to.as_deref())
        else {
            return;
        };
        let Some(canister) = data.item_kind(revert_id) else {
            return;
        };
        let position = if carried {
            None
        } else if self.can_land(at) {
            Some(at)
        } else {
            return;
        };
        let _ = self.insert_items(canister, 1, position);
    }

    /// Loudness of each second of a burning fuse. None is silent.
    fn tick_volume(&self, bomb: &ActiveExplosive) -> Option<u8> {
        let data = self.map.catalog();
        let kind = data.item_kind(&bomb.item_id)?;
        if let Some(tool) = data.thrown_tool(kind) {
            return tool.hiss();
        }
        if !self.in_wave(gates::COMBAT_ARMED_BOMBS) {
            return None;
        }
        self.uses_of(kind)?.values().find_map(|a| match &a.rule {
            UseRule::Bomb(actor) => actor.volume,
            _ => None,
        })
    }

    /// Whether a burning fuse should hiss at `now`.
    pub(super) fn hiss_due(&self, now: u64) -> bool {
        if !self.incendiaries_enabled() {
            return false;
        }
        self.active_explosives().iter().any(|bomb| {
            bomb.detonate_at > now
                && (bomb.detonate_at - now) % SECOND == 0
                && self.tick_volume(bomb).is_some()
        })
    }

    /// Emit the ticking or hissing noise of burning charges due at `now`.
    pub(super) fn hiss(&mut self, now: u64) {
        if !self.incendiaries_enabled() {
            return;
        }
        let due: Vec<_> = self
            .active_explosives()
            .iter()
            .filter_map(|bomb| {
                let volume = self.tick_volume(bomb)?;
                let kind = self.map.catalog().item_kind(&bomb.item_id)?;
                (bomb.detonate_at > now && (bomb.detonate_at - now) % SECOND == 0).then_some((
                    bomb.position,
                    volume,
                    kind,
                ))
            })
            .collect();
        for (at, volume, kind) in due {
            self.bomb_noise(at, volume, now, BombSound::Tick(kind));
        }
    }

    /// Next whole-second hiss instant strictly after `now`, if earlier than
    /// the current deadline.
    pub(super) fn next_hiss(&self, now: u64, limit: u64) -> u64 {
        if !self.incendiaries_enabled() {
            return limit;
        }
        let mut best = limit;
        for bomb in self.active_explosives() {
            if bomb.detonate_at <= now || self.tick_volume(bomb).is_none() {
                continue;
            }
            let diff = bomb.detonate_at - now;
            let step = if diff % SECOND == 0 {
                SECOND
            } else {
                diff % SECOND
            };
            let instant = now.saturating_add(step);
            if instant < bomb.detonate_at && instant < best {
                best = instant;
            }
        }
        best
    }

    /// Whether a charge goes off or hisses at `now`. Without
    /// `COMBAT_INCENDIARIES`, identical to `first().detonate_at <= now`.
    pub(in crate::world) fn explosive_due(&self, now: u64) -> bool {
        self.active_explosives()
            .first()
            .is_some_and(|bomb| bomb.detonate_at <= now)
            || self.hiss_due(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: check Molotov intensity distribution over all 15 `(third, fifth)`
    /// roll pairs. Why: P(1)=8/15, P(2)=6/15, P(3)=1/15 must match BN.
    /// How: count the outputs across `0..3` × `0..5`.
    #[test]
    fn heat_matches_bn_distribution() {
        let mut counts = [0; 4];
        for third in 0..3 {
            for fifth in 0..5 {
                counts[usize::from(heat(third, fifth))] += 1;
            }
        }
        assert_eq!(counts, [0, 8, 6, 1]);
    }

    /// What: check `salvo` bounds and BN's `turns_per_charge = 7` lost bang
    /// probability over all `3^6` roll sequences. Why: BN loses one bang in
    /// turn 8 whenever the first five salvos sum to <= 25 (147/243 = 0.605),
    /// and keeps 26 otherwise (96/243 = 0.395). How: simulate all sequences.
    #[test]
    fn salvo_and_pack_t7_quirk_match_bn() {
        assert_eq!(
            (0..=2).map(|r| salvo(26, r)).collect::<Vec<_>>(),
            vec![4, 5, 6]
        );
        assert_eq!(salvo(5, 2), 5);
        assert_eq!(salvo(3, 0), 3);
        assert_eq!(salvo(0, 1), 0);

        let mut total_26 = 0u32;
        let mut total_25 = 0u32;
        let mut last_turn = [0u32; 10];
        for seq in 0..3u32.pow(6) {
            let mut code = seq;
            let mut left = ThrownTool::BANGS;
            let mut ticks = 3u8;
            let mut turn = 3usize;
            let mut fired = 0u8;
            let mut last = 0usize;
            loop {
                let (next_left, next_ticks) = drain_pack_tick(left, ticks, 7);
                left = next_left;
                ticks = next_ticks;
                if left == 0 {
                    break;
                }
                let roll = u64::from(code % 3);
                code /= 3;
                let n = salvo(left, roll);
                fired += n;
                left -= n;
                last = turn;
                if left == 0 {
                    break;
                }
                ticks += 1;
                turn += 1;
            }
            match fired {
                26 => total_26 += 1,
                25 => total_25 += 1,
                other => panic!("unexpected total bangs: {other}"),
            }
            last_turn[last] += 1;
        }
        assert_eq!(total_26, 288); // 96/243 * 729
        assert_eq!(total_25, 441); // 147/243 * 729
        assert!(last_turn[7] > 0 && last_turn[8] > 0 && last_turn[9] > 0);
    }

    /// What: check flame lines for diagonal, zero-length and off-map rays.
    /// Why: clamping negative endpoints bends the line instead of clipping it.
    /// How: test three rays on a 15×15 map.
    #[test]
    fn flame_clips_without_bending() {
        let p = |x, y| Point { x, y };
        assert_eq!(
            flame(p(7, 7), (5, 2), (15, 15)),
            vec![p(8, 7), p(9, 8), p(10, 8), p(11, 9), p(12, 9)]
        );
        assert_eq!(flame(p(7, 7), (0, 0), (15, 15)), vec![p(7, 7)]);
        assert_eq!(flame(p(1, 1), (-5, 0), (15, 15)), vec![p(0, 1)]);
    }
}
