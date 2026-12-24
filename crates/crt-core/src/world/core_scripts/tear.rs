//! Port of BN `data/json/lua/nuclear_tear.lua`: blasts with damage at or above
//! `NUKE_DAMAGE_THRESHOLD` (3000) interact with `fd_fatigue` dimensional tears
//! within `radius / 2` of the blast center, either sealing them (3/4 chance) or
//! destabilizing them (1/4 chance) so they try to widen onto an adjacent tile.

use crate::random::Random;
use crate::world::gates;
use crate::{FieldKind, Point, World};

/// BN `NUKE_DAMAGE_THRESHOLD` (`data/json/lua/nuclear_tear.lua:3`).
pub(in crate::world) const NUKE_DAMAGE_THRESHOLD: u16 = 3000;

const TEAR_SALT: u64 = 0x6e75_636c_7465_6172;

/// Summary of how a nuclear-strength blast affected nearby `fd_fatigue` tears.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world) struct NuclearTearReport {
    pub sealed: usize,
    pub widened: usize,
    pub held: usize,
}

impl World<'_> {
    /// Applies BN `nuclear_tear.lua`'s `on_explosion` handler at `center`.
    /// No-op before `gates::LUA_CORE_EVENTS_TEAR`, below
    /// [`NUKE_DAMAGE_THRESHOLD`], or when environment fields are disabled.
    pub(in crate::world) fn apply_nuclear_tear(
        &mut self,
        center: Point,
        damage: u16,
        radius: u16,
    ) -> NuclearTearReport {
        if !self.in_wave(gates::LUA_CORE_EVENTS_TEAR)
            || damage < NUKE_DAMAGE_THRESHOLD
            || self.environment.is_none()
        {
            return NuclearTearReport::default();
        }
        let half = i32::from(radius / 2);
        let width = i32::from(self.map.width());
        let height = i32::from(self.map.height());
        let mut tears = Vec::new();
        for dy in -half..=half {
            let y = i32::from(center.y) + dy;
            if !(0..height).contains(&y) {
                continue;
            }
            for dx in -half..=half {
                let x = i32::from(center.x) + dx;
                if !(0..width).contains(&x) {
                    continue;
                }
                let p = Point {
                    x: x as u16,
                    y: y as u16,
                };
                if self.field_at(p, FieldKind::Fatigue) > 0 {
                    tears.push(p);
                }
            }
        }
        if tears.is_empty() {
            return NuclearTearReport::default();
        }
        let seed = self.elapsed_moves
            ^ (u64::from(center.x) << 16)
            ^ u64::from(center.y)
            ^ (u64::from(damage) << 32)
            ^ (u64::from(radius) << 48)
            ^ TEAR_SALT;
        let mut rolls = Random(seed);
        let mut report = NuclearTearReport::default();
        let mut expand = Vec::new();
        for pos in tears {
            if rolls.below(4) != 0 {
                self.remove_field(pos, FieldKind::Fatigue);
                report.sealed += 1;
            } else {
                expand.push(pos);
            }
        }
        for pos in expand {
            let mut spawned = false;
            for dy in -1..=1_i32 {
                let y = i32::from(pos.y) + dy;
                if !(0..height).contains(&y) {
                    continue;
                }
                for dx in -1..=1_i32 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let x = i32::from(pos.x) + dx;
                    if !(0..width).contains(&x) {
                        continue;
                    }
                    if rolls.below(3) != 0 {
                        continue;
                    }
                    let adj = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    let intensity = 1 + rolls.below(3) as u8;
                    if self.field_at(adj, FieldKind::Fatigue) == 0
                        && self.add_field(adj, FieldKind::Fatigue, intensity).is_ok()
                    {
                        report.widened += 1;
                        spawned = true;
                        break;
                    }
                }
                if spawned {
                    break;
                }
            }
            if !spawned {
                report.held += 1;
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ranged::BlastQueue;
    use crate::{Calendar, Catalog, ExplosionStats, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&root).unwrap().0
        })
    }

    fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn world(wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                ".............",
                "............."
            ],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(0, 0)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w
    }

    fn blast(damage: u16, radius: u16) -> ExplosionStats {
        ExplosionStats {
            damage,
            radius,
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: crate::DamageType::Bash,
            fragment_armor_percent: 0,
        }
    }

    /// Blasts below `NUKE_DAMAGE_THRESHOLD` (3000) and worlds on earlier waves
    /// leave `fd_fatigue` tears untouched.
    #[test]
    fn sub_threshold_and_old_wave_blasts_leave_tears_untouched() {
        let tear = p(8, 8);

        let mut w = world(Wave::CURRENT);
        w.add_field(tear, FieldKind::Fatigue, 2).unwrap();
        let mut q = BlastQueue::default();
        q.push_trap(tear, blast(NUKE_DAMAGE_THRESHOLD - 1, 4));
        q.resolve(&mut w);
        assert_eq!(w.field_at(tear, FieldKind::Fatigue), 2);

        let mut old = world(Wave::of_release("0.209.0").unwrap());
        old.add_field(tear, FieldKind::Fatigue, 2).unwrap();
        let mut q_old = BlastQueue::default();
        q_old.push_trap(tear, blast(NUKE_DAMAGE_THRESHOLD, 4));
        q_old.resolve(&mut old);
        assert_eq!(old.field_at(tear, FieldKind::Fatigue), 2);
    }

    /// Nuclear-strength blasts (>= 3000) affect `fd_fatigue` tears within
    /// `radius / 2` (sealing or widening them) and ignore tears outside
    /// `radius / 2`.
    #[test]
    fn nuclear_blast_affects_tears_within_half_radius_only() {
        let mut sealed = 0;
        let mut widened = 0;
        let inside = p(8, 8);
        let outside = p(11, 8);
        for tick in 0..40_u64 {
            let mut w = world(Wave::CURRENT);
            w.elapsed_moves = tick;
            w.add_field(inside, FieldKind::Fatigue, 2).unwrap();
            w.add_field(outside, FieldKind::Fatigue, 2).unwrap();
            let mut q = BlastQueue::default();
            q.push_trap(inside, blast(NUKE_DAMAGE_THRESHOLD, 4));
            q.resolve(&mut w);
            // Distance 3 is outside radius / 2 == 2 so it must stay intact.
            assert_eq!(w.field_at(outside, FieldKind::Fatigue), 2);
            if w.field_at(inside, FieldKind::Fatigue) == 0 {
                sealed += 1;
            } else {
                let adj_count = (7..=9)
                    .flat_map(|y| (7..=9).map(move |x| p(x, y)))
                    .filter(|&pos| pos != inside && w.field_at(pos, FieldKind::Fatigue) > 0)
                    .count();
                if adj_count > 0 {
                    widened += 1;
                }
            }
        }
        assert!(sealed > 0, "expected at least one sealed tear");
        assert!(
            widened > 0,
            "expected at least one widened tear (sealed={sealed})"
        );
    }
}
