//! game::find_stairs returns aligned stairs before its occupancy prompt.
//! Only an offset stair needs the rider's consent to pass a hostile.
use super::{gates, Vertical, World, MOVES_PER_TURN};
use crate::{world::items::has_flag, MonsterAttitude, Point};
use anyhow::{ensure, Context, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Occupant {
    Monster {
        zone: String,
        slot: usize,
        health: u16,
        name: Option<String>,
    },
    Npc {
        id: u32,
        health: u16,
    },
}

/// Coordinates use BN absolute map squares. A UI may display this record
/// but cannot deserialize it as standing consent in a saved campaign.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct NativeStairPush {
    pub blocker: String,
    pub from: [i32; 3],
    pub landing: [i32; 3],
    pub to: [i32; 3],
    pub moves: u32,
    pub elapsed_moves: u32,
    #[serde(skip)]
    occupant: Occupant,
    #[serde(skip)]
    mount: Option<(String, usize, String)>,
    #[serde(skip)]
    clock: u64,
}

impl NativeStairPush {
    fn aligned(&self) -> bool {
        self.from[..2] == self.landing[..2]
    }
}

impl World<'_> {
    fn safe_stair_push(&self, id: &str, p: Point) -> bool {
        let map = &self.zones.parked[id].map;
        map.at(p).is_some_and(|cell| {
            (self.ridden_animal().is_none() || self.can_ride_on(cell))
                && ![
                    "NO_FLOOR",
                    "DEEP_WATER",
                    "WATER_CUBE",
                    "UNSTABLE",
                    "SHARP",
                    "ROUGH",
                ]
                .iter()
                .any(|f| has_flag(cell, f))
                && !self.unsafe_stair_trap(id, map, p)
                && !self.unsafe_stair_field(id, map, p)
        })
    }

    fn stair_push_plan(&self, dir: Vertical) -> Option<(NativeStairPush, String, Point)> {
        let mount = self.ridden_animal();
        if mount.is_none() && !self.in_wave(gates::W_HOSTILE_STAIRS_ON_FOOT) {
            return None;
        }
        let (id, at) = self.native_passage(dir)?;
        let zone = self.zones.parked.get(&id)?;
        let (blocker, occupant) = if let Some(n) = self.npc_in_zone(&id, at) {
            if !n.hostile {
                return None;
            }
            (
                n.name.clone(),
                Occupant::Npc {
                    id: n.id,
                    health: n.hp,
                },
            )
        } else {
            let foe = zone.monsters.iter().find(|m| m.position == at)?;
            if self.native_animal_following(foe).is_some()
                || (!self.in_wave(gates::W_NEUTRAL_STAIR_PUSH)
                    && foe.attitude(at) != MonsterAttitude::Attack)
            {
                return None;
            }
            let (origin, slot) = self.monster_origin_in(&id, foe);
            (
                foe.kind.id().to_owned(),
                Occupant::Monster {
                    zone: origin.to_owned(),
                    slot,
                    health: foe.hp,
                    name: self.pet_display_name(foe).map(str::to_owned),
                },
            )
        };
        let to = self
            .stair_neighbors(&id, at)
            .find(|&p| self.safe_stair_push(&id, p))?;
        let mount = mount.map(|m| {
            let (home, slot) = self.monster_origin(m);
            (home.to_owned(), slot, m.kind.id().to_owned())
        });
        let moves = if mount.is_some() {
            20
        } else {
            MOVES_PER_TURN + 20
        };
        let preview = NativeStairPush {
            blocker,
            from: self.map.absolute_position(self.player)?,
            landing: zone.map.absolute_position(at)?,
            to: zone.map.absolute_position(to)?,
            moves,
            elapsed_moves: self.elapsed_cost(moves),
            occupant,
            mount,
            clock: self.elapsed_moves,
        };
        Some((preview, id, to))
    }

    /// An offset landing requires a fresh confirmation.
    pub fn native_stair_push(&self, dir: Vertical) -> Option<NativeStairPush> {
        let (preview, _, _) = self.stair_push_plan(dir)?;
        (!preview.aligned()).then_some(preview)
    }

    /// Whether an unvisited destination floor may be drawn before checking
    /// for a hostile blocking an offset landing (`#468`).
    pub fn can_prepare_stair_push(&self, dir: Vertical) -> bool {
        self.in_wave(gates::W_UNVISITED_STAIR_PUSH) && self.can_draw_native_floor(dir)
    }

    /// At matching map coordinates the ordinary stair key moves the rider
    /// to the free square beside the blocker, at the same cost as a push.
    pub fn native_stair_bypass(&self, dir: Vertical) -> Option<NativeStairPush> {
        let (preview, _, _) = self.stair_push_plan(dir)?;
        preview.aligned().then_some(preview)
    }

    /// Recheck the actors, both ends of the passage and the exact exit.
    /// A stale prompt or a failed transfer leaves the full world unchanged.
    pub fn confirm_native_stair_push(
        &mut self,
        dir: Vertical,
        preview: &NativeStairPush,
    ) -> Result<()> {
        self.pass_stair_blocker(dir, Some(preview))
    }

    pub(super) fn pass_stair_blocker(
        &mut self,
        dir: Vertical,
        consent: Option<&NativeStairPush>,
    ) -> Result<()> {
        let (current, id, to) = self.stair_push_plan(dir).context("no safe stair exit")?;
        if current.aligned() {
            ensure!(consent.is_none(), "stair crossing changed");
        } else {
            ensure!(
                consent == Some(&current),
                "stair crossing needs confirmation"
            );
        }
        let mut next = self.clone();
        if current.mount.is_some() {
            next.transfer_mount(&id, None, to)?;
            next.advance_travel(current.elapsed_moves)?;
        } else {
            next.enter_zone_at(&id, None, to)?;
            next.advance_time(current.elapsed_moves)?;
            next.follow_trail();
        }
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{overmap::PracticeGround, overmap::ScenarioStart, Survivor, Wave};
    use serde_json::json;

    /// What: `can_prepare_stair_push` is false on pre-gate `0.258.0` saves and
    /// true on `Wave::CURRENT` for the unvisited offset stair in #468.
    /// Why: guarantees older saves/replays keep their original refusal path.
    #[test]
    fn pre_gate_0258_disables_unvisited_stair_push_prepare() {
        let (data, maps) = crate::catalog::checkout::checkout();
        let characters = data.character_catalog().unwrap();
        let make = |wave: Wave| {
            let start = ScenarioStart {
                seed: 123,
                location: characters.start_location("sloc_field").unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave,
            };
            let (mut w, _) = World::new_scenario(data, maps, start).unwrap();
            w.unlock_debug_menu();
            w.debug_teleport_omt(maps, [44, -57, 0], None).unwrap();
            let stair = {
                let m = w.map();
                (0..m.height())
                    .flat_map(|y| (0..m.width()).map(move |x| Point { x, y }))
                    .find(|&p| m.absolute_position(p) == Some([1057, -1359, 0]))
                    .expect("offset stair (1057, -1359, 0)")
            };
            w.debug_teleport_local(stair).unwrap();
            w
        };
        assert!(!make(Wave::of_release("0.258.0").unwrap()).can_prepare_stair_push(Vertical::Down));
        assert!(make(Wave::CURRENT).can_prepare_stair_push(Vertical::Down));
    }

    /// What: a neutral non-following monster (e.g. `mon_rabbit`) standing on an
    /// already visited staircase lets the survivor bypass an aligned landing or
    /// confirm Push past on an offset landing for 120 moves, while pre-gate
    /// `0.258.0` keeps refusing it and following pets still step aside free.
    /// Why: reproduces #481 vs BN `6643f8feb1:src/game.cpp:15007-15014`.
    #[test]
    fn neutral_monster_allows_stair_bypass_and_offset_push() {
        let (data, maps) = crate::catalog::checkout::checkout();
        let text =
            |r: Vec<Vec<char>>| -> Vec<String> { r.into_iter().map(String::from_iter).collect() };
        let make = |wave: Wave, dx: usize, monster: &str| {
            let mut floor0 = vec![vec!['.'; 24]; 24];
            floor0[12][12] = '<';
            let mut floor1 = vec![vec!['.'; 24]; 24];
            floor1[12][12 + dx] = '>';
            let ground = PracticeGround::read(
                &json!({
                    "start": { "x": 12, "y": 12 },
                    "tiles": [
                        {
                            "at": [0, 0, 0],
                            "terrain": "house",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(floor0),
                                "terrain": { "<": "t_stairs_up" }
                            }
                        },
                        {
                            "at": [0, 0, 1],
                            "terrain": "house_second",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(floor1),
                                "terrain": { ">": "t_stairs_down" }
                            }
                        }
                    ]
                })
                .to_string(),
            )
            .unwrap();
            let (mut w, _) =
                World::new_practice(data, maps, ground, (42, Survivor::new(data), wave)).unwrap();
            w.enable_settlement(crate::Calendar::default()).unwrap();
            w.enable_lifecycle(42).unwrap();
            w.draw_native_floor(maps, Vertical::Up).unwrap();
            let start = w
                .zone_map(w.initial_zone_id())
                .unwrap()
                .native
                .as_ref()
                .unwrap()
                .origin;
            let above = w.native_zone_name([start[0], start[1], 1], start);
            let landing = Point {
                x: w.player.x + dx as u16,
                y: w.player.y,
            };
            w.with_parked_area(&above, |w| w.spawn_monster(landing, monster))
                .unwrap()
                .unwrap();
            (w, above, landing)
        };

        // Pre-gate 0.258.0 refuses a neutral rabbit on both aligned and offset stairs.
        for dx in [0, 1] {
            let (old, _, _) = make(Wave::of_release("0.258.0").unwrap(), dx, "mon_rabbit");
            assert!(old.native_stair_bypass(Vertical::Up).is_none());
            assert!(old.native_stair_push(Vertical::Up).is_none());
            assert!(!old.can_travel_native(Vertical::Up));
        }

        // Aligned stair (dx = 0): neutral rabbit bypasses directly onto a free neighbor for 120 moves.
        let (mut aligned, _, landing0) = make(Wave::CURRENT, 0, "mon_rabbit");
        let landing0_abs = aligned.zones.parked[&aligned.native_zone_name(
            {
                let s = aligned
                    .zone_map(aligned.initial_zone_id())
                    .unwrap()
                    .native
                    .as_ref()
                    .unwrap()
                    .origin;
                [s[0], s[1], 1]
            },
            aligned
                .zone_map(aligned.initial_zone_id())
                .unwrap()
                .native
                .as_ref()
                .unwrap()
                .origin,
        )]
            .map
            .absolute_position(landing0)
            .unwrap();
        let bypass = aligned
            .native_stair_bypass(Vertical::Up)
            .expect("aligned bypass");
        assert_eq!(bypass.blocker, "mon_rabbit");
        assert_eq!(bypass.moves, 120);
        assert!(aligned.can_travel_native(Vertical::Up));
        aligned.travel_native(Vertical::Up).unwrap();
        assert_eq!(aligned.elevation(), 1);
        assert_eq!(
            aligned.map().absolute_position(aligned.player),
            Some(bypass.to)
        );
        assert_ne!(bypass.to, landing0_abs);
        assert_eq!(aligned.elapsed_moves(), u64::from(bypass.elapsed_moves));

        // Offset stair (dx = 1): neutral rabbit opens Push past and crosses on confirm for 120 moves.
        let (mut offset, _, _) = make(Wave::CURRENT, 1, "mon_rabbit");
        assert!(!offset.can_travel_native(Vertical::Up));
        let push = offset
            .native_stair_push(Vertical::Up)
            .expect("offset push plan");
        assert_eq!(push.blocker, "mon_rabbit");
        assert_eq!(push.moves, 120);
        offset
            .confirm_native_stair_push(Vertical::Up, &push)
            .unwrap();
        assert_eq!(offset.elevation(), 1);
        assert_eq!(offset.map().absolute_position(offset.player), Some(push.to));
        assert_eq!(offset.elapsed_moves(), u64::from(push.elapsed_moves));
    }
}
