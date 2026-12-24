//! Temple timed events: `TEMPLE_OPEN`, `TEMPLE_FLOOD`, `TEMPLE_SPAWN`, and
//! `SPAWN_WYRMS` (BN `src/timed_event.cpp`).

use anyhow::{ensure, Result};

use super::{TimedEvent, TimedEventKind, World};
use crate::{
    gates,
    random::Random,
    world::lifecycle::{BirthCause, Newborn, Side},
    Cell, Point,
};

const TEMPLE_MONSTERS: [&str; 4] = [
    "mon_sewer_snake",
    "mon_dermatik",
    "mon_spider_widow_giant",
    "mon_spider_cellar_giant",
];

const DARK_WYRM: &str = "mon_dark_wyrm";
const PETRIFIED_EYE: &str = "petrified_eye";

/// Birth cause for monsters spawned by temple switches and pedestals.
pub(in crate::world) static TEMPLE_SPAWN_CAUSE: BirthCause = BirthCause {
    name: "temple_spawn",
    wave: gates::W_TEMPLE,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && (birth.kind == DARK_WYRM || TEMPLE_MONSTERS.contains(&birth.kind.as_str()))
    },
    shape: |_, _| {},
};

impl World<'_> {
    /// Start a recurring temple flood after `seconds` (public entry point for
    /// `combat-temple-traps` C16).
    pub fn start_temple_flood(&mut self, seconds: u32) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_TEMPLE),
            "temple flooding needs wave {}",
            gates::W_TEMPLE
        );
        self.schedule_event(TimedEventKind::TempleFlood, seconds)
    }

    /// BN `TIMED_EVENT_TEMPLE_OPEN`: convert every `t_grate` on the active map
    /// to `t_stairs_down`.
    pub(super) fn open_temple(&mut self) {
        let Some(stairs) = self.map.catalog().terrain("t_stairs_down") else {
            return;
        };
        let squares: Vec<Point> = self
            .squares()
            .filter(|&p| self.map.at(p).is_some_and(|c| c.terrain.id == "t_grate"))
            .collect();
        for p in squares {
            if let Some(cell) = self.map.at(p) {
                self.edit_site(
                    p,
                    Cell {
                        terrain: stairs,
                        ..cell
                    },
                );
            }
        }
    }

    /// BN `TIMED_EVENT_TEMPLE_FLOOD`: double-buffered single expansion step.
    /// `t_water_sh` adjacent to `t_water_dp` deepens to `t_water_dp`;
    /// `t_rock_floor` adjacent to `t_water_sh` or `t_water_dp` becomes
    /// `t_water_sh`. If anything changed, reschedules in 2..=3 seconds.
    pub(super) fn flood_temple(&mut self, event: &TimedEvent) {
        let data = self.map.catalog();
        let (Some(water_sh), Some(water_dp)) =
            (data.terrain("t_water_sh"), data.terrain("t_water_dp"))
        else {
            return;
        };
        let (width, height) = (self.map.width(), self.map.height());
        let mut updates = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let p = Point { x, y };
                let Some(cell) = self.map.at(p) else {
                    continue;
                };
                if cell.terrain.id == "t_water_sh" {
                    if self.has_neighbor_terrain(p, &["t_water_dp"]) {
                        updates.push((p, water_dp));
                    }
                } else if cell.terrain.id == "t_rock_floor"
                    && self.has_neighbor_terrain(p, &["t_water_sh", "t_water_dp"])
                {
                    updates.push((p, water_sh));
                }
            }
        }
        if updates.is_empty() {
            return;
        }
        for (p, terrain) in updates {
            if let Some(cell) = self.map.at(p) {
                self.edit_site(p, Cell { terrain, ..cell });
            }
        }
        let mut rng = event.stream(event.until);
        let delay = 2 + rng.below(2) as u32;
        let _ = self.schedule_event(TimedEventKind::TempleFlood, delay);
    }

    fn has_neighbor_terrain(&self, center: Point, wanted: &[&str]) -> bool {
        let (width, height) = (i32::from(self.map.width()), i32::from(self.map.height()));
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = i32::from(center.x) + dx;
                let ny = i32::from(center.y) + dy;
                if nx < 0 || ny < 0 || nx >= width || ny >= height {
                    continue;
                }
                let np = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                if self
                    .map
                    .at(np)
                    .is_some_and(|c| wanted.contains(&c.terrain.id.as_str()))
                {
                    return true;
                }
            }
        }
        false
    }

    /// BN `TIMED_EVENT_TEMPLE_SPAWN`: spawn one random temple monster within
    /// radius 2 of the survivor.
    pub(super) fn spawn_temple_monster(&mut self, event: &TimedEvent) {
        let mut rng = event.stream(event.until);
        let kind = TEMPLE_MONSTERS[rng.below(TEMPLE_MONSTERS.len() as u64) as usize];
        self.spawn_temple_creature_around(kind, self.player, 2, &mut rng);
    }

    /// BN `TIMED_EVENT_SPAWN_WYRMS`: below ground (`z < 0`), spawn a dark wyrm
    /// near every `t_orifice` on the active map. If the survivor carries a
    /// `petrified_eye`, emit a volume-100 scream.
    pub(super) fn spawn_dark_wyrms(&mut self, event: &TimedEvent) {
        if self.elevation() >= 0 {
            return;
        }
        let mut rng = event.stream(event.until);
        self.spawn_wyrms_at_orifices(&mut rng);
        if self.carrying_item_id(PETRIFIED_EYE).is_some() {
            self.noise(self.player, 100, self.elapsed_moves);
        }
    }

    /// Spawn a `mon_dark_wyrm` around every `t_orifice` on the active map.
    pub(in crate::world) fn spawn_wyrms_at_orifices(&mut self, rng: &mut Random) {
        let orifices: Vec<Point> = self
            .squares()
            .filter(|&p| self.map.at(p).is_some_and(|c| c.terrain.id == "t_orifice"))
            .collect();
        for p in orifices {
            self.spawn_temple_creature_around(DARK_WYRM, p, 1, rng);
        }
    }

    fn spawn_temple_creature_around(
        &mut self,
        kind: &str,
        center: Point,
        radius: u16,
        rng: &mut Random,
    ) {
        let (width, height) = (i32::from(self.map.width()), i32::from(self.map.height()));
        let r = i32::from(radius);
        let mut open = Vec::new();
        for dy in -r..=r {
            for dx in -r..=r {
                let nx = i32::from(center.x) + dx;
                let ny = i32::from(center.y) + dy;
                if nx < 0 || ny < 0 || nx >= width || ny >= height {
                    continue;
                }
                let p = Point {
                    x: nx as u16,
                    y: ny as u16,
                };
                if self.map.at(p).and_then(|c| c.move_cost()).is_some()
                    && self.player != p
                    && self.zombies.iter().all(|m| m.position != p)
                    && self.npc_at(p).is_none()
                    && self.vehicle_at(p).is_none()
                {
                    open.push(p);
                }
            }
        }
        if open.is_empty() {
            return;
        }
        let at = open[rng.below(open.len() as u64) as usize];
        let _ = self.give_birth(
            &TEMPLE_SPAWN_CAUSE,
            Newborn {
                kind,
                maker: None,
                side: Side::Wild,
                position: at,
            },
        );
    }

    pub(in crate::world) fn carrying_item_id(&self, wanted: &str) -> Option<u64> {
        self.instances()
            .find(|it| it.position.is_none() && self.item_id(it.kind) == wanted)
            .map(|it| it.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor};
    use serde_json::json;

    /// `use_wyrm_pedestal` below ground (`z = -1`) transfers the
    /// `petrified_eye` to the survivor, spawns dark wyrms near `t_orifice`,
    /// emits a volume-100 sound, and schedules `SpawnWyrms` in 30..=60s.
    #[test]
    fn pedestal_wyrm_underground_spawns_wyrms_and_screams() {
        let ter = |id: &str, cost: i32| {
            json!({
                "type": "terrain",
                "id": id,
                "name": id,
                "move_cost": cost,
                "symbol": ".",
                "flags": ["TRANSPARENT"]
            })
        };
        let data = Catalog::from_json(
            &json!([
                ter("t_floor", 2),
                ter("t_rock_floor", 2),
                ter("t_orifice", 2),
                ter("t_pedestal_wyrm", 2),
                {
                    "type": "MONSTER",
                    "id": "mon_dark_wyrm",
                    "hp": 20,
                    "speed": 0,
                    "flags": ["IMMOBILE"]
                },
                {
                    "type": "GENERIC",
                    "id": "petrified_eye",
                    "name": "petrified eye",
                    "symbol": "*",
                    "weight": "100 g",
                    "volume": "250 ml"
                }
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".W..o."],
            "terrain": { ".": "t_floor", "W": "t_pedestal_wyrm", "o": "t_orifice" },
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.map.set_elevation(-1);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(11).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let eye_kind = data.item_kind("petrified_eye").unwrap();
        w.insert_items(eye_kind, 1, Some(Point { x: 1, y: 0 }))
            .unwrap();
        let before = w.clone();
        // Exercise mid-game use (elapsed_moves > 0) so `give_starting_item` would fail.
        w.advance_time(100).unwrap();

        assert!(w.use_wyrm_pedestal(Point { x: 1, y: 0 }).unwrap());
        assert_eq!(
            w.map.at(Point { x: 1, y: 0 }).unwrap().terrain.id,
            "t_rock_floor"
        );
        assert!(w.carrying_item_id("petrified_eye").is_some());
        assert_eq!(w.monsters().len(), 1);
        assert!(w.event_queued(TimedEventKind::SpawnWyrms));

        let saved = w.snapshot().unwrap();
        let mut restored = before;
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert!(restored.carrying_item_id("petrified_eye").is_some());
        assert!(restored.event_queued(TimedEventKind::SpawnWyrms));

        let mut heard = 0;
        for _ in 0..60 {
            restored.advance_time(100).unwrap();
            heard = heard.max(restored.sound_at(Point { x: 0, y: 0 }));
            if !restored.event_queued(TimedEventKind::SpawnWyrms) {
                break;
            }
        }
        assert_eq!(restored.monsters().len(), 2);
        assert!(heard >= 90, "heard={heard}");
    }
}
