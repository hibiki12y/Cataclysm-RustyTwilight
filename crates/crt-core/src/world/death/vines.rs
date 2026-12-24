//! Linked vine and triffid heart deaths (`C03:links`): `KILL_VINES`,
//! `VINE_CUT`, and `TRIFFID_HEART`.

use std::collections::BTreeSet;

use super::{BlastQueue, KillCredit, Monster, World};
use crate::{world::gates, Point};

fn dist(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// Dispatch `KILL_VINES`, `VINE_CUT`, and `TRIFFID_HEART` deaths after a
    /// monster has been removed from `self.zombies`.
    pub(super) fn run_vine_deaths(&mut self, slain: &Monster<'_>, blasts: &mut BlastQueue) {
        if !self.in_wave(gates::COMBAT_PLANT_ATTACKS) {
            return;
        }
        let Some(def) = slain.definition else {
            return;
        };
        let deaths = &def.life.death_functions;
        if deaths.contains("KILL_VINES") {
            self.death_kill_vines(slain.position, blasts);
        }
        if deaths.contains("VINE_CUT") {
            self.death_vine_cut(slain.position, blasts);
        }
        if deaths.contains("TRIFFID_HEART") {
            self.death_triffid_heart(slain.position);
        }
    }

    /// `mdeath::kill_vines`: kill every `mon_creeper_vine` that has no other
    /// living `mon_creeper_hub` strictly closer than the dying hub.
    fn death_kill_vines(&mut self, hub_pos: Point, blasts: &mut BlastQueue) {
        let other_hubs: Vec<Point> = self
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_hub")
            .map(|m| m.position)
            .collect();
        let doomed: Vec<usize> = self
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_vine")
            .filter(|vine| {
                let d = dist(vine.position, hub_pos);
                !other_hubs.iter().any(|&h| dist(vine.position, h) < d)
            })
            .map(|m| m.spawn_index)
            .collect();
        for slot in doomed {
            if let Some(index) = self.monster_index(slot) {
                self.remove_slain_monster_unlinked(index, KillCredit::Other, 0, blasts, false);
            }
        }
    }

    /// `mdeath::vine_cut`: kill adjacent `mon_creeper_vine` creatures that no
    /// longer touch any other `mon_creeper_hub` or `mon_creeper_vine`.
    fn death_vine_cut(&mut self, cut_pos: Point, blasts: &mut BlastQueue) {
        let mut queue: Vec<Point> = vec![cut_pos];
        let mut seen: BTreeSet<(u16, u16)> = BTreeSet::new();
        while let Some(pos) = queue.pop() {
            if !seen.insert((pos.x, pos.y)) {
                continue;
            }
            let neighbors: Vec<(usize, Point)> = self
                .zombies
                .iter()
                .filter(|m| m.kind.id() == "mon_creeper_vine" && dist(m.position, pos) <= 1)
                .map(|m| (m.spawn_index, m.position))
                .collect();
            for (slot, vine_pos) in neighbors {
                let supported = self.zombies.iter().any(|m| {
                    m.spawn_index != slot
                        && dist(m.position, vine_pos) <= 1
                        && matches!(m.kind.id(), "mon_creeper_hub" | "mon_creeper_vine")
                });
                if !supported {
                    if let Some(index) = self.monster_index(slot) {
                        if self.remove_slain_monster_unlinked(
                            index,
                            KillCredit::Other,
                            0,
                            blasts,
                            false,
                        ) {
                            queue.push(vine_pos);
                        }
                    }
                }
            }
        }
    }

    /// `mdeath::triffid_heart`: request root collapse once (the scheduled
    /// `TIMED_EVENT_ROOTS_DIE` event itself belongs to W21).
    fn death_triffid_heart(&mut self, heart_pos: Point) {
        // W21 owns the actual timed event; emit the warning noise once so
        // callers observe the heart collapse without crashing or duplicating.
        self.noise(heart_pos, 40, self.elapsed_moves);
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use serde_json::{json, Value};

    use crate::{Catalog, MapSpec, Point, Survivor, Wave, World};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn bare(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        for &(id, p) in spawns {
            w.spawn_monster(p, id).unwrap();
        }
        w
    }

    fn start(wave: Wave, at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let mut w = bare(at, spawns);
        w.enable_wave(wave).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    }

    fn save(w: &World) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn reload(w: &World, wave: Wave, at: Point, spawns: &[(&str, Point)]) -> World<'static> {
        let mut into = start(wave, at, spawns);
        let saved = serde_json::from_value(save(w)).unwrap();
        into.restore_snapshot(&saved, |_| Ok(bare(at, spawns)))
            .unwrap();
        into
    }

    /// Acceptance 2: `KILL_VINES` kills only vines closest to the dying hub,
    /// sparing vines closer to another living `mon_creeper_hub`.
    #[test]
    fn kill_vines_removes_only_closest_hub_vines() {
        let spawns = [
            ("mon_creeper_hub", Point { x: 2, y: 2 }),
            ("mon_creeper_hub", Point { x: 9, y: 9 }),
            ("mon_creeper_vine", Point { x: 3, y: 2 }),
            ("mon_creeper_vine", Point { x: 8, y: 9 }),
        ];
        let mut w = start(Wave::CURRENT, Point { x: 0, y: 0 }, &spawns);
        let idx = w
            .zombies
            .iter()
            .position(|m| m.position == Point { x: 2, y: 2 })
            .unwrap();
        assert!(w.kill_monster(idx));
        let remaining: Vec<_> = w
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_vine")
            .map(|m| m.position)
            .collect();
        assert_eq!(remaining, vec![Point { x: 8, y: 9 }]);
        reload(&w, Wave::CURRENT, Point { x: 0, y: 0 }, &spawns);
    }

    /// Acceptance 2: `VINE_CUT` removes unsupported adjacent vines while
    /// sparing vines still attached to a hub or another supported vine.
    #[test]
    fn vine_cut_removes_only_unsupported_adjacent_vines() {
        let spawns = [
            ("mon_creeper_hub", Point { x: 2, y: 2 }),
            ("mon_creeper_vine", Point { x: 3, y: 2 }),
            ("mon_creeper_vine", Point { x: 4, y: 2 }),
            ("mon_creeper_vine", Point { x: 5, y: 2 }),
        ];
        let mut w = start(Wave::CURRENT, Point { x: 0, y: 0 }, &spawns);
        let idx = w
            .zombies
            .iter()
            .position(|m| m.position == Point { x: 4, y: 2 })
            .unwrap();
        assert!(w.kill_monster(idx));
        let remaining: Vec<_> = w
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_vine")
            .map(|m| m.position)
            .collect();
        assert_eq!(remaining, vec![Point { x: 3, y: 2 }]);
        reload(&w, Wave::CURRENT, Point { x: 0, y: 0 }, &spawns);
    }

    /// Earlier campaigns (`0.209.0`) do not run `KILL_VINES`.
    #[test]
    fn earlier_wave_skips_kill_vines() {
        let old = Wave::of_release("0.209.0").unwrap();
        let spawns = [
            ("mon_creeper_hub", Point { x: 2, y: 2 }),
            ("mon_creeper_vine", Point { x: 3, y: 2 }),
        ];
        let mut w = start(old, Point { x: 0, y: 0 }, &spawns);
        let idx = w
            .zombies
            .iter()
            .position(|m| m.position == Point { x: 2, y: 2 })
            .unwrap();
        assert!(w.kill_monster(idx));
        let vines = w
            .zombies
            .iter()
            .filter(|m| m.kind.id() == "mon_creeper_vine")
            .count();
        assert_eq!(vines, 1);
    }

    /// Regression (#547): `TRIFFID_HEART` death emits the root-collapse
    /// warning noise once.
    #[test]
    fn triffid_heart_death_emits_warning_noise_once() {
        let spawns = [("mon_triffid_heart", Point { x: 5, y: 5 })];
        let mut w = start(Wave::CURRENT, Point { x: 0, y: 0 }, &spawns);
        w.enable_senses(crate::Calendar::default()).unwrap();
        assert!(w.kill_monster(0));
        assert!(w.zombies.is_empty());
        let heard = w.sound_at(Point { x: 5, y: 5 });
        assert!(heard >= 40, "expected warning noise >= 40, got {heard}");
    }
}
