//! A stair key records one crossing even when a mount spends no time.
//! Clear a surface route only after the destination accepts the player.

use super::{Notice, Refused, Session};
use anyhow::Result;
use crt_core::{overmap::Vertical, Point};

impl Session<'_> {
    /// Only expose a stair the player has seen on this floor. Direction
    /// flags describe the tile. A crossing still checks the destination.
    pub(crate) fn known_stair(&self, p: Point) -> bool {
        let w = &self.mission.world;
        self.mission.stair_guide_enabled()
            && w.map().at(p).is_some_and(|cell| {
                (Vertical::Up.available(cell) || Vertical::Down.available(cell))
                    && (!w.senses_enabled()
                        || w.player() == p
                        || w.remembered(p).is_some()
                        || w.can_see(p))
            })
    }

    /// Stable reading order keeps selection independent of the player's
    /// position and of newly discovered stairs earlier on the same row.
    pub(crate) fn known_stairs(&self) -> impl Iterator<Item = Point> + '_ {
        let map = self.mission.world.map();
        (0..map.height())
            .flat_map(move |y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| self.known_stair(p))
    }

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
}
