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
        if let Some(plan) = self.mission.stair_push_plan(direction) {
            self.stair_push = Some((direction, plan));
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
