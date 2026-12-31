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

    /// `mdeath::triffid_heart`: emit the warning noise, notice if seen, and
    /// schedule `TIMED_EVENT_ROOTS_DIE` for ten minutes later.
    fn death_triffid_heart(&mut self, heart_pos: Point) {
        self.noise(heart_pos, 40, self.elapsed_moves);
        if self.in_wave(gates::W_TRIFFID_HEART_COLLAPSE)
            && self.settlement_enabled()
            && self.hp > 0
            && self
                .schedule_event(crate::TimedEventKind::RootsDie, 600)
                .is_ok()
        {
            self.place_last_event(heart_pos);
            if self.in_wave(gates::W_TRIFFID_HEART_NOTICE) && self.can_see(heart_pos) {
                self.set_timed_event_notice(crate::TimedEventNotice::RootsCrumble);
            }
        }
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

    /// Regression (#485): killing `mon_triffid_heart` schedules
    /// `TimedEventKind::RootsDie` 600 s later when settlement is enabled,
    /// withers roughly a third of `t_root_wall` into `t_underbrush` at the
    /// deadline identically across continuous play and snapshot reload, and
    /// does not queue the event on pre-gate `0.258.0` worlds.
    #[test]
    fn triffid_heart_death_schedules_roots_die_ten_minutes_later() {
        let heart = Point { x: 5, y: 0 };
        let player = Point { x: 0, y: 0 };
        let grove_bare = || {
            let mut rows = vec!["############"; 12];
            rows[0] = "............";
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": rows,
                "fill_ter": "t_dirt",
                "terrain": { "#": "t_root_wall" },
            }))
            .unwrap();
            let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w
        };
        let grove = |wave: Wave| {
            let mut w = grove_bare();
            w.spawn_monster(heart, "mon_triffid_heart").unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(crate::Calendar::default()).unwrap();
            w.enable_lifecycle(42).unwrap();
            w
        };
        let count_ter = |w: &World<'_>, id: &str| {
            (0..12)
                .flat_map(|y| (0..12).map(move |x| Point { x, y }))
                .filter(|&p| w.map().at(p).is_some_and(|c| c.terrain.id == id))
                .count()
        };
        let walls = 11 * 12;

        // Pre-gate release 0.258.0 preserves old behavior (no event queued).
        let old_wave = Wave::of_release("0.258.0").unwrap();
        let mut old = grove(old_wave);
        assert!(old.kill_monster(0));
        assert!(old.timed_events().is_empty());
        old.advance_time(600 * 100).unwrap();
        assert_eq!(count_ter(&old, "t_root_wall"), walls);
        assert_eq!(count_ter(&old, "t_underbrush"), 0);

        // Current wave schedules RootsDie for +600s and triggers on time.
        let mut w = grove(Wave::CURRENT);
        assert!(w.kill_monster(0));
        let events = w.timed_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, crate::TimedEventKind::RootsDie);
        assert_eq!(events[0].until, events[0].since + 600);
        assert_eq!(events[0].square, heart);

        w.advance_time(600 * 100 - 1).unwrap();
        assert_eq!(count_ter(&w, "t_root_wall"), walls);
        assert_eq!(count_ter(&w, "t_underbrush"), 0);

        let saved: crate::WorldSnapshot = serde_json::from_value(save(&w)).unwrap();
        let mut reloaded = grove(Wave::CURRENT);
        reloaded
            .restore_snapshot(&saved, |_| Ok(grove_bare()))
            .unwrap();
        assert_eq!(reloaded.timed_events().len(), 1);

        w.advance_time(1).unwrap();
        reloaded.advance_time(1).unwrap();
        assert!(w.timed_events().is_empty());
        assert!(reloaded.timed_events().is_empty());

        let brush = count_ter(&w, "t_underbrush");
        let reloaded_brush = count_ter(&reloaded, "t_underbrush");
        assert!(brush > 0 && brush < walls, "unexpected brush count {brush}");
        assert_eq!(reloaded_brush, brush);
        assert_eq!(count_ter(&w, "t_root_wall"), walls - brush);
        assert_eq!(count_ter(&reloaded, "t_root_wall"), walls - brush);

        w.advance_time(60 * 100).unwrap();
        assert_eq!(count_ter(&w, "t_underbrush"), brush);
    }

    /// What: killing a visible triffid heart after `t >= 1s` emits
    /// `TimedEventNotice::RootsCrumble` and firing `RootsDie` 600 s later
    /// records `Happening::DestroysTriffidGrove`, while `0.264.0` pre-gate
    /// worlds omit both (`#485`).
    /// Why: completes BN `mdeath::triffid_heart` (`src/mondeath.cpp:422-428`)
    /// and `TIMED_EVENT_ROOTS_DIE` (`src/timed_event.cpp:149-150`).
    /// How: advance 1 second, kill a visible `mon_triffid_heart`, check the
    /// notice, advance 600 seconds, and verify `Happening::DestroysTriffidGrove`.
    #[test]
    fn triffid_heart_death_emits_notice_and_records_grove_destruction() {
        let heart = Point { x: 1, y: 0 };
        let player = Point { x: 0, y: 0 };
        let make = |wave: Wave| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": ["...", "###"],
                "fill_ter": "t_dirt",
                "terrain": { "#": "t_root_wall" },
            }))
            .unwrap();
            let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.spawn_monster(heart, "mon_triffid_heart").unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(crate::Calendar::default()).unwrap();
            w.enable_lifecycle(42).unwrap();
            w.advance_time(100).unwrap();
            w
        };
        let has_stat = |w: &World<'_>| {
            w.statistics().is_some_and(|s| {
                s.rows()
                    .any(|(e, n)| *e == crate::Happening::DestroysTriffidGrove && n == 1)
            })
        };

        let mut old = make(Wave::of_release("0.264.0").unwrap());
        assert!(old.kill_monster(0));
        assert!(old.timed_event_report().is_none());
        old.advance_time(600 * 100).unwrap();
        assert!(!has_stat(&old));

        let mut cur = make(Wave::CURRENT);
        assert!(cur.kill_monster(0));
        let report = cur.timed_event_report().expect("expected crumble notice");
        assert_eq!(report.notice, crate::TimedEventNotice::RootsCrumble);
        assert_eq!(report.second, 1);
        assert!(!has_stat(&cur));
        cur.advance_time(600 * 100).unwrap();
        assert!(has_stat(&cur));
    }
}
