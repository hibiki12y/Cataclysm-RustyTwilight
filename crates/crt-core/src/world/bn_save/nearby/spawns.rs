//! Before visiting a map, BN keeps concrete monster placements in each
//! submap. Once actors exist, only the ordinary native actor list is saved.
use super::super::monsters::{NativeMonster, RawMonster};
use super::limits::MAX_MONSTERS;
use super::{offset, valid_id, Abs, Budget, ImportLimit, Inventory, Nearby, Point, SIDE, SUB};
use crate::{random::Random, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::collections::HashSet;

/// savegame_json.cpp writes an eight-element sequence in this order.
/// The legacy faction number is read but ignored by spawn_monsters_submap.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Marker {
    kind: String,
    count: u16,
    x: u16,
    y: u16,
    _faction: i32,
    mission: i32,
    friendly: bool,
    name: String,
}

/// A creature of BN's `stair_monsters`. It stands where the survivor
/// arrived and takes the nearest free square when the map is known.
#[derive(Debug, Clone)]
pub(super) struct Arrival {
    pub(super) kind: String,
    pub(super) hp: i32,
    pub(super) state: NativeMonster,
}

/// BN's `place_critter_around` for a creature of the stair queue.
const STAIR_REACH: u16 = 10;

/// The nearest square to `center` that is open, ring after ring and in
/// reading order, so that a save always loads the same way.
fn nearest(center: Point, open: impl Fn(Point) -> bool) -> Option<Point> {
    (0..=STAIR_REACH).find_map(|r| {
        let (x0, y0) = (center.x.saturating_sub(r), center.y.saturating_sub(r));
        (y0..=(center.y + r).min(SIDE - 1))
            .flat_map(|y| (x0..=(center.x + r).min(SIDE - 1)).map(move |x| Point { x, y }))
            .filter(|p| p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)) == r)
            .find(|p| open(*p))
    })
}

impl Nearby {
    /// Squares that a new creature may not take: residents, creatures,
    /// the player and every vehicle part.
    pub(super) fn occupied_squares(&self, player: Abs) -> Result<HashSet<Point>> {
        let mut occupied: HashSet<Point> = self
            .actors
            .residents
            .iter()
            .map(|n| n.position)
            .chain(self.actors.monsters.iter().map(|m| m.0))
            .chain(self.local(player))
            .collect();
        for car in &self.fleet {
            let chassis = car.chassis(0);
            for part in &chassis.parts {
                occupied.insert(
                    chassis
                        .position(part.offset)
                        .context("invalid BN spawn vehicle")?,
                );
            }
        }
        Ok(occupied)
    }
}

impl Nearby {
    pub(super) fn queue_spawns(&mut self, at: Point, rows: Vec<Marker>) -> Result<()> {
        if self.actors.pending.len() + rows.len() > MAX_MONSTERS {
            return Err(Budget::new(ImportLimit::Monsters).exceeded().into());
        }
        for mut row in rows {
            let p = offset(at, row.x, row.y)?;
            ensure!(
                valid_id(&row.kind)
                    && (1..=4096).contains(&row.count)
                    && (row.mission == -1 || row.mission > 0)
                    && (row.name.is_empty() || valid_id(&row.name)),
                "invalid BN spawn point"
            );
            row.x = p.x;
            row.y = p.y;
            self.actors.pending.push(row);
        }
        Ok(())
    }

    /// Resolve saved actors, passengers and vehicle parts before trying a
    /// spawn point. A duplicate rolls a free square in the three-tile box.
    pub(super) fn place_queued_spawns(
        &mut self,
        player: Abs,
        inventory: &mut Inventory<'_>,
        monsters: &mut Budget,
    ) -> Result<()> {
        let mut rows = std::mem::take(&mut self.actors.pending);
        monsters.take(self.actors.monsters.len())?;
        if rows.is_empty() && self.actors.stairs.is_empty() {
            return Ok(());
        }
        // BN traverses submaps west to east, then north to south. Within
        // each 12×12 square keep the original order, including ties.
        rows.sort_by_key(|r| (r.y / SUB, r.x / SUB));
        let data = inventory.data;
        let map = self.map(data, true)?;
        let mut occupied = self.occupied_squares(player)?;
        let [ox, oy, z] = self.origin;
        let mut rng = Random(
            (u64::from(ox as u32) << 32 | u64::from(oy as u32))
                ^ u64::from(z as u32).rotate_left(17)
                ^ u64::from(inventory.turn),
        );
        for row in rows {
            let def = data
                .monster_definition(&row.kind)
                .with_context(|| format!("unknown BN spawn monster {}", row.kind))?;
            ensure!(
                def.hp > 0
                    && def.attack_cost > 0
                    && data.spawn_enabled(SpawnKind::Monster, &row.kind),
                "invalid BN spawn monster {}",
                row.kind
            );
            let center = Point { x: row.x, y: row.y };
            for _ in 0..row.count {
                let open = |p| {
                    !occupied.contains(&p)
                        && map.standing_cost(p).is_some()
                        && map.at(p).is_some_and(|c| def.allows_water_depth(c))
                };
                let Some(at) = choose(center, open, &mut rng) else {
                    inventory.warnings.insert(
                        "Some BN spawn points had no free tile within three squares.".into(),
                    );
                    break;
                };
                // Only a monster that gets a square counts.
                monsters.take(1)?;
                let mut state = RawMonster::default().read(
                    &row.kind,
                    at,
                    if row.friendly { -1 } else { 0 },
                    false,
                    inventory,
                )?;
                if row.name != "NONE" && !row.name.is_empty() {
                    state.name = Some(row.name.clone());
                }
                if row.mission > 0 {
                    state.mission =
                        Some((row.mission, [ox + i32::from(at.x), oy + i32::from(at.y), z]));
                }
                state.spawn_center = Some(center);
                occupied.insert(at);
                self.actors.monsters.push((at, row.kind.clone(), def.hp));
                self.actors.states.push(state);
            }
        }
        for arrival in std::mem::take(&mut self.actors.stairs) {
            let def = data
                .monster_definition(&arrival.kind)
                .context("unknown BN stair monster")?;
            let center = arrival.state.position;
            let open = |p: Point| {
                !occupied.contains(&p)
                    && map.standing_cost(p).is_some()
                    && map.at(p).is_some_and(|c| def.allows_water_depth(c))
                    && self
                        .saved_actor_position([ox + i32::from(p.x), oy + i32::from(p.y), z])
                        .is_some()
            };
            let Some(at) = nearest(center, open) else {
                inventory
                    .warnings
                    .insert("A monster on the stairs had no free tile within ten squares.".into());
                continue;
            };
            monsters.take(1)?;
            let mut state = arrival.state;
            state.position = at;
            if let Some((_, place)) = &mut state.mission {
                *place = [ox + i32::from(at.x), oy + i32::from(at.y), z];
            }
            occupied.insert(at);
            self.actors
                .monsters
                .push((at, arrival.kind, arrival.hp.try_into()?));
            self.actors.states.push(state);
        }
        Ok(())
    }
}

pub(in crate::world) fn choose(
    center: Point,
    open: impl Fn(Point) -> bool,
    rng: &mut Random,
) -> Option<Point> {
    if open(center) {
        return Some(center);
    }
    let mut chosen = None;
    let mut available = 0;
    for y in center.y.saturating_sub(3)..=(center.y + 3).min(SIDE - 1) {
        for x in center.x.saturating_sub(3)..=(center.x + 3).min(SIDE - 1) {
            let p = Point { x, y };
            if open(p) {
                available += 1;
                if rng.below(available) == 0 {
                    chosen = Some(p);
                }
            }
        }
    }
    chosen
}

impl super::BnSave {
    /// Physical BN actors have already rolled their own deadlines. Only
    /// an unmaterialized submap entry starts from the world clock here.
    pub(super) fn age_queued_spawns(&mut self, data: &crate::Catalog) -> Result<()> {
        let Some(clock) = self.native_evolution() else {
            return Ok(());
        };
        let named = self.in_wave(crate::world::gates::COMBAT_ATTACK_REGISTRY);
        for area in self
            .nearby
            .iter_mut()
            .chain(self.floors.iter_mut().flatten())
        {
            let [x, y, z] = area.origin;
            for ((at, kind, hp), actor) in
                area.actors.monsters.iter_mut().zip(&mut area.actors.states)
            {
                if actor.spawn_center.is_none() {
                    continue;
                }
                let def = data.monster_definition(kind).context("unknown BN spawn")?;
                let origin = [x + i32::from(at.x), y + i32::from(at.y), z];
                let state = actor.evolution.as_mut().context("missing BN spawn clock")?;
                let forms = clock.grow(data, def, state, 0, origin, false);
                if let Some(new) = forms.last() {
                    *hp = new.hp;
                    kind.clone_from(&new.id);
                    actor.apply_spawn_form(new, data, named);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::BnSave;
    use crate::{catalog::checkout::data, World};
    use serde_json::{json, Value};
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct TempBnWorld(PathBuf);

    impl Drop for TempBnWorld {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl TempBnWorld {
        fn new(active_monsters: Value, stair_monsters: Value) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "crt-bn-stair-mission-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
            let sav = json!({
                "turn": 1000,
                "calendar_start": 0,
                "player": {
                    "id": 1,
                    "name": "Tester",
                    "abs_pos": [2400, 2400, 0],
                    "str_max": 8,
                    "dex_max": 8,
                    "int_max": 8,
                    "per_max": 8,
                    "stamina": 8000,
                    "stored_calories": 17500,
                    "body": {
                        "head": {"hp_cur": 84, "hp_max": 84},
                        "torso": {"hp_cur": 84, "hp_max": 84},
                        "arm_l": {"hp_cur": 84, "hp_max": 84},
                        "arm_r": {"hp_cur": 84, "hp_max": 84},
                        "leg_l": {"hp_cur": 84, "hp_max": 84},
                        "leg_r": {"hp_cur": 84, "hp_max": 84}
                    }
                },
                "active_monsters": active_monsters,
                "stair_monsters": stair_monsters
            });
            fs::write(dir.join("test.sav"), format!("# version 30\n{sav}\n")).unwrap();
            let chunks = json!([{
                "version": 30,
                "coordinates": [200, 200, 0],
                "terrain": [["t_floor", 144]]
            }]);
            fs::write(dir.join("maps/3.3.0/100.100.0.map"), chunks.to_string()).unwrap();
            let om = json!({ "layers": vec![json!([["field", 180 * 180]]); 21] });
            fs::write(dir.join("o.0.0"), format!("# version 30\n{om}\n")).unwrap();
            Self(dir)
        }

        fn load(&self) -> anyhow::Result<BnSave> {
            BnSave::load_world(&self.0.join("test.sav"), data())
        }
    }

    fn start_world(save: &BnSave) -> World<'static> {
        let cat = data();
        let mut w = save.build_nearby(cat).unwrap();
        w.import_bn_save(save).unwrap();
        w.enable_vehicles(cat.vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        save.populate_nearby(&mut w).unwrap();
        w
    }

    /// Mission-target monsters in `stair_monsters` must update their recorded
    /// mission coordinates to the actual placed square on the survivor's floor
    /// (covering different `z`, occupied same-floor squares, and both combined)
    /// so world import, JSON round-trip, and snapshot reload succeed (`#625`).
    #[test]
    fn stair_monster_mission_target_relocates_to_placed_floor_square() {
        let cases = [
            (
                "different_z",
                json!([]),
                json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, -1], "hp": 80, "mission_id": 1}]),
                1usize,
                false,
            ),
            (
                "occupied_player_same_z",
                json!([]),
                json!([{"typeid": "mon_zombie", "pos_abs": [2400, 2400, 0], "hp": 80, "mission_id": 2}]),
                1usize,
                true,
            ),
            (
                "different_z_and_occupied_monster",
                json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, 0], "hp": 50}]),
                json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, -1], "hp": 80, "mission_id": 3}]),
                2usize,
                true,
            ),
            (
                "free_same_z_control",
                json!([]),
                json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, 0], "hp": 80, "mission_id": 4}]),
                1usize,
                false,
            ),
        ];
        for (label, active, stairs, expected_count, must_relocate) in cases {
            let files = TempBnWorld::new(active, stairs);
            let save = files
                .load()
                .unwrap_or_else(|e| panic!("{label}: load_world failed: {e:#}"));
            let area = save.nearby.as_ref().unwrap();
            assert_eq!(area.actors.states.len(), expected_count, "{label}");
            let arrived = area.actors.states.last().unwrap();
            let (uid, mission_abs) = arrived.mission.expect("arrived stair monster mission");
            assert!(uid > 0, "{label}");
            assert_eq!(mission_abs[2], area.origin[2], "{label}: wrong z");
            assert_eq!(
                area.local(mission_abs),
                Some(arrived.position),
                "{label}: mission position must match placed local position"
            );
            if must_relocate {
                assert_ne!(
                    arrived.position,
                    area.local([2400, 2400, 0]).unwrap(),
                    "{label}: must not sit on player"
                );
                if expected_count == 2 {
                    assert_ne!(
                        arrived.position, area.actors.states[0].position,
                        "{label}: must not overlap standing monster"
                    );
                }
            }

            // JSON round-trip and live World snapshot round-trip stay valid.
            let copy: BnSave =
                serde_json::from_value(serde_json::to_value(&save).unwrap()).unwrap();
            copy.validate().unwrap();
            let world = start_world(&copy);
            assert_eq!(world.monsters().len(), expected_count, "{label}");
            let live = world
                .monsters()
                .iter()
                .find(|m| m.native.as_ref().and_then(|n| n.mission) == Some((uid, mission_abs)))
                .unwrap_or_else(|| panic!("{label}: missing live mission monster"));
            assert_eq!(live.position, arrived.position, "{label}");
            let mut restored = start_world(&copy);
            restored
                .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!("single zone"))
                .unwrap();
        }
    }

    /// Invalid `mission_id` values in `stair_monsters` and tampered saved
    /// mission coordinates must still be rejected by validation (`#625`).
    #[test]
    fn stair_monster_mission_validation_still_rejects_bad_ids_and_tampered_position() {
        for bad_uid in [0, -2] {
            let files = TempBnWorld::new(
                json!([]),
                json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, -1], "hp": 80, "mission_id": bad_uid}]),
            );
            let err = files.load().unwrap_err();
            assert!(
                err.to_string().contains("invalid BN monster mission"),
                "uid={bad_uid}: unexpected error: {err:#}"
            );
        }

        let files = TempBnWorld::new(
            json!([]),
            json!([{"typeid": "mon_zombie", "pos_abs": [2401, 2401, 0], "hp": 80, "mission_id": 1}]),
        );
        let save = files.load().unwrap();
        let mut tampered = serde_json::to_value(&save).unwrap();
        tampered["nearby"]["actors"]["states"][0]["mission"] = json!([1, [2401, 2401, -1]]);
        let bad: BnSave = serde_json::from_value(tampered).unwrap();
        let err = bad.validate().unwrap_err();
        assert!(
            err.to_string()
                .contains("invalid BN monster mission position"),
            "unexpected tampered error: {err:#}"
        );
    }
}
