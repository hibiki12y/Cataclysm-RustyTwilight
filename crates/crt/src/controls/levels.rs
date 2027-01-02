//! A stair key records one crossing even when a mount spends no time.
//! Clear a surface route only after the destination accepts the player.

use super::{Notice, Refused, Session};
use anyhow::Result;
use crt_core::{overmap::Vertical, Point, World};

impl<'a> Session<'a> {
    fn known_stair_with_probe(&self, p: Point, probe: &mut Option<World<'a>>) -> bool {
        let w = &self.mission.world;
        self.mission.stair_guide_enabled()
            && w.map().at(p).is_some_and(|cell| {
                (Vertical::Up.available(cell) || Vertical::Down.available(cell))
                    && (!w.senses_enabled()
                        || w.player() == p
                        || w.remembered(p).is_some()
                        || w.can_see(p))
            })
            && self.mission.has_accessible_stair_with_probe(p, probe)
    }

    /// Only expose a stair the player has seen on this floor that leads to an
    /// accessible destination floor.
    pub(crate) fn known_stair(&self, p: Point) -> bool {
        let mut probe = None;
        self.known_stair_with_probe(p, &mut probe)
    }

    /// Stable reading order keeps selection independent of the player's
    /// position and of newly discovered stairs earlier on the same row.
    pub(crate) fn known_stairs(&self) -> impl Iterator<Item = Point> + '_ {
        let mut stairs = Vec::new();
        if !self.mission.stair_guide_enabled() {
            return stairs.into_iter();
        }
        let map = self.mission.world.map();
        let mut probe = None;
        for y in 0..map.height() {
            for x in 0..map.width() {
                let p = Point { x, y };
                if self.known_stair_with_probe(p, &mut probe) {
                    stairs.push(p);
                }
            }
        }
        stairs.into_iter()
    }
}

impl Session<'_> {
    pub(super) fn vertical_step(&mut self, key: char) -> Result<()> {
        if self.mission.phase.finished() {
            return Ok(());
        }
        let direction = if key == '[' {
            Vertical::Down
        } else {
            Vertical::Up
        };
        if let Some(plan) = self.mission.prepare_stair_push(direction) {
            self.stair_push = Some((direction, plan));
            return Ok(());
        }
        if let Some(to) = self.mission.prepare_one_way_stair(direction) {
            self.stair_one_way = Some((direction, to));
            return Ok(());
        }
        let world = &self.mission.world;
        let swimming_up = direction == Vertical::Up && world.in_water_cube_ascend();
        let aside = world
            .ally_at_landing(direction)
            .and_then(|id| Some(world.npc(id)?.name.clone()));
        if let Err(error) = self.mission.travel_vertical(direction) {
            if self.mission.fuse_holds_stairs(direction) {
                self.notice = Some(Notice::FuseHolds);
            }
            if let Some(blocked) = error.downcast_ref::<crt_core::LiftBlocked>() {
                self.announce(Notice::Kept(blocked_lift(blocked)));
            } else if let Some(Err(why)) = self.mission.world.vehicle_stairs(direction) {
                self.announce(Notice::Kept(blocked_deck(why)));
            } else if swimming_up {
                let msg = if self.mission.world.swim_up_boat_above() {
                    crate::messages::Message::new(
                        crate::view::marks::Tone::Plain,
                        "배 아래에서는 배에 탈 수 없습니다.",
                        "You can't board a boat from underneath it!",
                    )
                } else {
                    crate::messages::Message::new(
                        crate::view::marks::Tone::Plain,
                        "이미 물속이며 위로 헤엄쳐 올라갈 물이 없습니다!",
                        "You are already underwater and there is no water above you to swim up!",
                    )
                };
                self.announce(Notice::Kept(msg));
            } else if self.mission.scenario_world() {
                let world = &self.mission.world;
                // Distinguish a missing stair from a blocked landing or a lit fuse.
                if world
                    .map()
                    .at(world.player())
                    .is_some_and(|cell| !direction.available(cell))
                {
                    return Err(error.context(match direction {
                        Vertical::Down => Refused::NoWayDown,
                        Vertical::Up => Refused::NoWayUp,
                    }));
                }
            }
            return Err(error);
        }
        self.record_crossing(key, false);
        if swimming_up {
            self.tell(crate::messages::Message::new(
                crate::view::marks::Tone::Plain,
                "수영해서 올라갑니다.",
                "You swim up.",
            ));
        }
        if let Some(name) = aside {
            self.tell(crate::messages::Message::new(
                crate::view::marks::Tone::Plain,
                &format!("{name}이(가) 비켜섭니다."),
                &format!("{name} moves out of the way for you."),
            ));
        }
        Ok(())
    }

    pub(super) fn stair_push_key(&mut self, key: char) -> Result<()> {
        match key {
            'n' | '\u{1b}' => self.stair_push = None,
            'y' => {
                let (dir, plan) = self.stair_push.take().expect("stair prompt");
                self.mission.confirm_stair_push(dir, &plan)?;
                self.record_crossing(if dir == Vertical::Down { '[' } else { ']' }, true);
            }
            _ => anyhow::bail!("confirm the stair crossing with Y or cancel with N"),
        }
        Ok(())
    }

    pub(super) fn stair_one_way_key(&mut self, key: char) -> Result<()> {
        match key {
            'n' | '\u{1b}' => self.stair_one_way = None,
            'y' => {
                let (dir, to) = self.stair_one_way.take().expect("one-way stair prompt");
                self.mission.confirm_one_way_stair(dir, to)?;
                self.record_crossing(if dir == Vertical::Down { '[' } else { ']' }, true);
            }
            _ => anyhow::bail!("confirm the one-way crossing with Y or cancel with N"),
        }
        Ok(())
    }

    fn record_crossing(&mut self, key: char, pushed: bool) {
        self.guide_exit = None;
        self.guide_stair = None;
        self.guide = false;
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push(key);
        if pushed {
            self.commands.push('y');
        }
        self.commit_commands();
        self.count_elapsed();
    }
}

/// BN does nothing here. The survivor learns what is wrong with the stairs.
fn blocked_deck(why: crt_core::StairBlock) -> crate::messages::Message {
    use crt_core::StairBlock::*;
    let (ko, en) = match why {
        Unpaired => (
            "차량의 계단이 다른 층으로 이어져 있지 않다.",
            "The vehicle's stairs do not connect to another deck.",
        ),
        Broken => (
            "차량의 계단이 부서져 쓸 수 없다.",
            "The vehicle's stairs are broken.",
        ),
        Blocked => (
            "차량의 계단이 막혀 있다.",
            "The vehicle's stairs are blocked.",
        ),
        Occupied => (
            "누군가 계단 반대쪽을 막고 있다.",
            "Someone is in the way at the other end of the stairs.",
        ),
        Dragging => (
            "계단에서는 물건을 끌고 다닐 수 없다.",
            "You can't drag things up and down stairs.",
        ),
    };
    crate::messages::Message::new(crate::view::marks::Tone::Warn, ko, en)
}

/// BN `warn_blocking`.
pub(super) fn blocked_lift(blocked: &crt_core::LiftBlocked) -> crate::messages::Message {
    let name = &blocked.vehicle;
    let (ko, en) = if blocked.at_destination {
        ("도착 층에서", "at the destination floor")
    } else {
        ("여기서", "here")
    };
    crate::messages::Message::new(
        crate::view::marks::Tone::Warn,
        &format!("{ko} {name}이(가) 승강기를 막고 있다."),
        &format!("{name} {en} is blocking the elevator."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoint;

    /// What: pressing `[` on an offset staircase to an unvisited floor with a
    /// hostile on the landing must prepare the floor and open Push past on the
    /// first attempt, support declining/re-offering, and replay `[y` cleanly.
    /// Why: reproduces #468 (`wilderness` seed 123, `office_tower_collapse_b2_west`
    /// at OMT `(44, -57, 0)`, stair `(1057, -1359, 0)`).
    #[test]
    fn unvisited_offset_stair_offers_push_past_and_replays() {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: "wilderness".into(),
            profession: "unemployed".into(),
            location: Some("sloc_field".into()),
            map_start: true,
            ..Default::default()
        };
        let start = crate::mission::Start {
            campaign: true,
            scenario_world: true,
            seed: Some(123),
            character: Some(&character),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            unpacked: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        game.mission.world.unlock_debug_menu();
        game.mission
            .world
            .debug_teleport_omt(maps, [44, -57, 0], None)
            .unwrap();
        let stair = {
            let m = game.mission.world.map();
            (0..m.height())
                .flat_map(|y| (0..m.width()).map(move |x| Point { x, y }))
                .find(|&p| m.absolute_position(p) == Some([1057, -1359, 0]))
                .expect("offset stair (1057, -1359, 0)")
        };
        game.mission.world.debug_teleport_local(stair).unwrap();
        assert_eq!(
            game.mission
                .world
                .map()
                .absolute_position(game.mission.world.player()),
            Some([1057, -1359, 0])
        );
        assert!(
            !game.mission.world.visited_zones().any(|id| game
                .mission
                .world
                .zone_map(id)
                .is_some_and(|m| m.elevation() == -1)),
            "B1 should start unvisited"
        );
        assert!(game.mission.world.can_prepare_stair_push(Vertical::Down));
        let before_moves = game.mission.world.elapsed_moves();
        let saved_bytes = checkpoint::encode(data, &game).unwrap();
        let mut replay_copy = checkpoint::decode_with_maps(&saved_bytes, data, maps).unwrap();

        // First press draws B1 and opens the Push past prompt instead of failing.
        game.key('[').unwrap();
        let (dir, plan) = game.stair_push.clone().expect("stair push prompt");
        assert_eq!(dir, Vertical::Down);
        assert_eq!(plan.to, [1060, -1358, -1]);
        assert_eq!(plan.moves, 120);
        assert_eq!(game.mission.world.elapsed_moves(), before_moves);

        // Declining keeps the survivor upstairs; pressing `[` again re-offers it.
        game.key('n').unwrap();
        assert!(game.stair_push.is_none());
        assert_eq!(game.mission.world.elevation(), 0);
        assert_eq!(game.mission.world.elapsed_moves(), before_moves);
        game.key('[').unwrap();
        assert_eq!(game.stair_push.as_ref().unwrap().1, plan);
        game.key('y').unwrap();
        assert_eq!(
            game.mission
                .world
                .map()
                .absolute_position(game.mission.world.player()),
            Some(plan.to)
        );
        assert_eq!(
            game.mission.world.elapsed_moves(),
            before_moves + u64::from(plan.elapsed_moves)
        );

        // Replaying `[y` from the unvisited state matches the live crossing.
        replay_copy.replay("[y").unwrap();
        assert_eq!(
            checkpoint::encode(data, &game).unwrap(),
            checkpoint::encode(data, &replay_copy).unwrap()
        );
    }

    /// What: descending an unpaired shelter ladder onto a walkable dumpster
    /// opens the one-way prompt (`stair_one_way`), declining keeps the survivor
    /// on the roof, confirming crosses in 100 moves, and replaying `[y` from a
    /// checkpoint produces identical bytes.
    /// Why: reproduces #477 (`wilderness` seed 77, shelter `143,27,1`,
    /// ladder `(3447, 652, 1)`).
    #[test]
    fn unpaired_ladder_prompts_and_replays_one_way() {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: "wilderness".into(),
            profession: "unemployed".into(),
            location: Some("sloc_field".into()),
            map_start: true,
            ..Default::default()
        };
        let start = crate::mission::Start {
            campaign: true,
            scenario_world: true,
            seed: Some(77),
            character: Some(&character),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            unpacked: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        game.mission.world.unlock_debug_menu();
        game.mission
            .world
            .debug_teleport_omt(maps, [143, 27, 1], None)
            .unwrap();
        let ladder = {
            let m = game.mission.world.map();
            (0..m.height())
                .flat_map(|y| (0..m.width()).map(move |x| Point { x, y }))
                .find(|&p| m.absolute_position(p) == Some([3447, 652, 1]))
                .expect("shelter ladder (3447, 652, 1)")
        };
        game.mission.world.debug_teleport_local(ladder).unwrap();
        assert_eq!(game.mission.world.elevation(), 1);
        let before_moves = game.mission.world.elapsed_moves();
        let saved = checkpoint::encode(data, &game).unwrap();
        let mut replayed = checkpoint::decode_with_maps(&saved, data, maps).unwrap();

        game.key('[').unwrap();
        let (dir, to) = game.stair_one_way.expect("one-way stair prompt");
        assert_eq!(dir, Vertical::Down);
        assert_eq!(to, [3447, 652, 0]);
        assert_eq!(game.mission.world.elapsed_moves(), before_moves);

        game.key('n').unwrap();
        assert!(game.stair_one_way.is_none());
        assert_eq!(game.mission.world.elevation(), 1);
        assert_eq!(game.mission.world.elapsed_moves(), before_moves);

        game.key('[').unwrap();
        game.key('y').unwrap();
        assert_eq!(
            game.mission
                .world
                .map()
                .absolute_position(game.mission.world.player()),
            Some([3447, 652, 0])
        );

        replayed.replay("[y").unwrap();
        assert_eq!(
            checkpoint::encode(data, &game).unwrap(),
            checkpoint::encode(data, &replayed).unwrap()
        );
    }

    fn building_campaign(
        scenario: &str,
        profession: &str,
        location: &str,
        seed: u64,
    ) -> Session<'static> {
        let (data, maps) = crate::client::tests::checkout();
        let character = crt_core::character::CharacterOptions {
            scenario: scenario.into(),
            profession: profession.into(),
            location: Some(location.into()),
            freeform: true,
            map_start: true,
            ..Default::default()
        };
        let start = crate::mission::Start {
            campaign: true,
            seed: Some(seed),
            character: Some(&character),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// What: `Known stairs` and the `g`/`>` stair guide on `sloc_oil_platform`
    /// (`Z+2`, no `Z+3` floor) must exclude dead-end upward stairs such as
    /// `(69, 25)` while keeping working downward stairs and guiding cleanly to
    /// a usable descent.
    /// Why: reproduces #676 (`lakesurface` / `prof_pirate` / `sloc_oil_platform`,
    /// seed 42), where `g` picked the dead-end `↑` stair `(69, 25)` and `]`
    /// failed with `no accessible stairs in that direction`.
    #[test]
    fn oil_platform_stair_guide_filters_dead_end_stairs() {
        let (data, maps) = crate::client::tests::checkout();
        let mut game = building_campaign("lakesurface", "prof_pirate", "sloc_oil_platform", 42);
        assert_eq!(game.mission.world.active_zone(), "level/1/0/2");
        assert_eq!(game.mission.world.elevation(), 2);

        let dead_end = Point { x: 69, y: 25 };
        let dead_cell = game
            .mission
            .world
            .map()
            .at(dead_end)
            .expect("oil platform dead-end stair tile");
        assert!(Vertical::Up.available(dead_cell));
        assert!(!Vertical::Down.available(dead_cell));
        assert!(
            !game.known_stair(dead_end),
            "dead-end upward stair (69,25) without a Z+3 floor must not be known"
        );

        let known: Vec<Point> = game.known_stairs().collect();
        assert!(
            !known.is_empty(),
            "working downward stairs must stay listed"
        );
        assert!(!known.contains(&dead_end));
        for &p in &known {
            let cell = game.mission.world.map().at(p).expect("known stair cell");
            assert!(
                Vertical::Down.available(cell),
                "only downward stairs on Z+2 have a linked floor, got {p:?}"
            );
        }

        // Crafted checkpoint pointing at a dead-end stair must be rejected;
        // a checkpoint pointing at a working stair must reload cleanly.
        game.guide = true;
        game.guide_stair = Some(dead_end);
        let bad_bytes = checkpoint::encode(data, &game).unwrap();
        assert!(checkpoint::decode_with_maps(&bad_bytes, data, maps).is_err());
        game.guide = false;
        game.guide_stair = None;

        // Guide with `g` and auto-walk `>` to the chosen working stair, then descend.
        game.key('g').unwrap();
        let chosen = game
            .guide_stair
            .expect("stair guide selects a working stair");
        assert!(known.contains(&chosen));
        assert_ne!(chosen, dead_end);
        for _ in 0..40 {
            if game.mission.world.player() == chosen {
                break;
            }
            game.key('>').unwrap();
        }
        assert_eq!(game.mission.world.player(), chosen);
        assert!(game.mission.can_travel_vertical(Vertical::Down));
        game.key('[').unwrap();
        assert_eq!(game.mission.world.elevation(), 1);
    }

    /// What: `Known stairs` and the `g`/`>` stair guide on `sloc_apartments_house`
    /// (`Z+3`, no `Z+4` floor) must exclude dead-end upward stairs such as
    /// `(34, 25)` while guiding cleanly to a usable descent onto `Z+2`, and must
    /// keep a working stair listed even when occupied by a monster.
    /// Why: reproduces #676 (`surrounded` / `unemployed` / `sloc_apartments_house`,
    /// seed 42), where `gg>` walked onto `[34, 25]` with `stairs={down:false,up:false}`.
    #[test]
    fn apartments_house_stair_guide_filters_dead_end_stairs_and_keeps_occupied_working_stairs() {
        let mut game = building_campaign("surrounded", "unemployed", "sloc_apartments_house", 42);
        assert_eq!(game.mission.world.active_zone(), "level/1/0/3");
        assert_eq!(game.mission.world.elevation(), 3);

        let dead_end = Point { x: 34, y: 25 };
        let dead_cell = game
            .mission
            .world
            .map()
            .at(dead_end)
            .expect("apartments dead-end stair tile");
        assert!(Vertical::Up.available(dead_cell));
        assert!(!Vertical::Down.available(dead_cell));
        assert!(
            !game.known_stair(dead_end),
            "dead-end upward stair (34,25) without a Z+4 floor must not be known"
        );

        let known: Vec<Point> = game.known_stairs().collect();
        assert!(
            !known.is_empty(),
            "working downward stairs must stay listed"
        );
        assert!(!known.contains(&dead_end));

        // A monster standing on a working stair must not hide it from Known stairs.
        let mut occupied = Session::new(game.mission.clone());
        let working = known[0];
        if occupied.mission.world.player() != working
            && occupied
                .mission
                .world
                .monsters()
                .iter()
                .all(|m| m.position != working)
        {
            occupied
                .mission
                .world
                .spawn_enemy(working, crt_core::ZombieKind::Basic)
                .unwrap();
        }
        assert!(
            occupied.known_stair(working),
            "monster-occupied working stair must remain in known stairs"
        );

        // Guide with `g` and auto-walk `>` to the selected stair, then descend to Z+2.
        game.key('g').unwrap();
        let chosen = game
            .guide_stair
            .expect("stair guide selects a working stair");
        assert!(known.contains(&chosen));
        assert_ne!(chosen, dead_end);
        for _ in 0..40 {
            if game.mission.world.player() == chosen {
                break;
            }
            game.key('>').unwrap();
        }
        assert_eq!(game.mission.world.player(), chosen);
        assert!(game.mission.can_travel_vertical(Vertical::Down));
        game.key('[').unwrap();
        assert_eq!(game.mission.world.elevation(), 2);
    }

    /// What: a dead-end downward stair placed on shelter basement `Z-1` (where
    /// `Z-2` has no map) must be excluded from `known_stair`, while the real
    /// upward stair to the surface remains known; and an unpaired downward stair
    /// in a building sector whose lower floor exists but has no matching return
    /// stair must also be excluded.
    /// Why: verifies both non-building frontier floors (`floor_name` check) and
    /// building floors where the adjacent elevation exists (`Building::can_travel`
    /// sector pairing check).
    #[test]
    fn dead_end_frontier_and_unpaired_building_stairs_are_excluded() {
        let (data, maps) = crate::client::tests::checkout();
        let start = crate::mission::Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        };
        let mut shelter = Session::new(start.build(data, Some(maps)).unwrap());
        shelter.replay("y[").unwrap();
        assert_eq!(shelter.mission.world.elevation(), -1);
        let real_up = shelter.mission.world.player();
        assert!(shelter.known_stair(real_up));

        // Place a dead-end `t_stairs_down` beside the landing on shelter Z-1.
        let fake_down = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|d| real_up.neighbor(d))
            .find(|&p| {
                shelter
                    .mission
                    .world
                    .map()
                    .at(p)
                    .is_some_and(|c| c.move_cost().is_some() && !Vertical::Up.available(c))
            })
            .expect("adjacent floor square in shelter basement");
        let shelter_zone = shelter.mission.world.active_zone().to_owned();
        shelter
            .mission
            .world
            .place_test_terrain(&shelter_zone, fake_down, "t_stairs_down")
            .unwrap();
        assert!(
            !shelter.known_stair(fake_down),
            "dead-end downward stair on Z-1 without a Z-2 floor must not be known"
        );
        assert!(shelter.known_stair(real_up));

        // On sloc_apartments_house Z+3, Z+2 exists in building.floors; place a
        // downward stair in a 24x24 sector whose Z+2 sector has no upward stair.
        let mut apt = building_campaign("surrounded", "unemployed", "sloc_apartments_house", 42);
        let lower_map = apt
            .mission
            .world
            .zone_map("level/1/0/2")
            .expect("visited Z+2 floor")
            .clone();
        let map = apt.mission.world.map();
        let unpaired_sector = (0..map.height() / 24)
            .flat_map(|sy| (0..map.width() / 24).map(move |sx| (sx, sy)))
            .find(|&(sx, sy)| {
                !(sy * 24..(sy + 1) * 24).any(|y| {
                    (sx * 24..(sx + 1) * 24).any(|x| {
                        lower_map
                            .at(Point { x, y })
                            .is_some_and(|c| Vertical::Up.available(c))
                    })
                })
            });
        if let Some((sx, sy)) = unpaired_sector {
            let candidate = (sy * 24..(sy + 1) * 24)
                .flat_map(|y| (sx * 24..(sx + 1) * 24).map(move |x| Point { x, y }))
                .find(|&p| {
                    map.at(p).is_some_and(|c| {
                        c.move_cost().is_some()
                            && !Vertical::Up.available(c)
                            && !Vertical::Down.available(c)
                            && !c.terrain.flags.contains("NO_FLOOR")
                    }) && apt.mission.world.can_see(p)
                });
            if let Some(p) = candidate {
                let apt_zone = apt.mission.world.active_zone().to_owned();
                apt.mission
                    .world
                    .place_test_terrain(&apt_zone, p, "t_stairs_down")
                    .unwrap();
                assert!(
                    !apt.known_stair(p),
                    "unpaired downward stair at {p:?} with no matching Z+2 stair in its sector must be excluded"
                );
            }
        }
    }
}
