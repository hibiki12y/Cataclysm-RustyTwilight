//! The Amigara fault (BN `TIMED_EVENT_AMIGARA` and `failure_amigara`).

use anyhow::Result;

use super::HackReport;
use crate::{
    random::Random,
    world::{
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        World,
    },
    Direction, Dose, ExplosionStats, Point, SpawnKind, TimedEventKind,
};

const HORROR: &str = "mon_amigara_horror";
/// How long a failed hack leaves until the horrors come, in seconds.
const FAILURE_DELAY: u32 = 30;
/// BN `effect_amigara`, two minutes.
const PULL: u32 = 2 * 60;

/// A horror out of the fault.
pub(in crate::world) static AMIGARA_HORROR: BirthCause = BirthCause {
    name: "amigara_horror",
    wave: gates::W_CONSOLE_ACTIONS,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind.as_str() == HORROR
    },
    shape: |_, _| {},
};

impl World<'_> {
    /// Three to five horrors beside the first fault of the map, if it has one.
    pub(in crate::world) fn call_amigara_horrors(&mut self, mut rng: Random) {
        let data = self.map.catalog();
        let Some(def) = data
            .monster_definition(HORROR)
            .filter(|_| data.spawn_enabled(SpawnKind::Monster, HORROR))
        else {
            return;
        };
        let terrain =
            |w: &Self, x: u16, y: u16| w.map.at(Point { x, y }).map(|cell| cell.terrain.id.clone());
        let is_fault = |w: &Self, x: u16, y: u16| terrain(w, x, y).as_deref() == Some("t_fault");
        let (width, height) = (self.map.width(), self.map.height());
        let Some(fault) = (0..height)
            .flat_map(|y| (0..width).map(move |x| Point { x, y }))
            .find(|p| is_fault(self, p.x, p.y))
        else {
            return;
        };
        let horizontal = is_fault(self, fault.x.saturating_add(1), fault.y)
            || fault.x > 0 && is_fault(self, fault.x - 1, fault.y);
        for _ in 0..3 + rng.below(3) {
            for _ in 0..10 {
                let mut p = self.player;
                // BN's reach along the fault: two submaps less eight.
                let along = rng.below(17) as u16;
                if horizontal {
                    p.x = fault.x.saturating_add(along);
                    for y in fault.y.saturating_sub(1)..=fault.y.saturating_add(1) {
                        if terrain(self, p.x, y).as_deref() == Some("t_rock_floor") {
                            p.y = y;
                        }
                    }
                } else {
                    p.y = fault.y.saturating_add(along);
                    for x in fault.x.saturating_sub(1)..=fault.x.saturating_add(1) {
                        if terrain(self, x, p.y).as_deref() == Some("t_rock_floor") {
                            p.x = x;
                        }
                    }
                }
                if self.map.at(p).is_none() || p == self.player || !self.has_room_for(def, p) {
                    continue;
                }
                let young = Newborn {
                    kind: HORROR,
                    maker: None,
                    side: Side::Wild,
                    position: p,
                };
                if self.give_birth(&AMIGARA_HORROR, young).is_ok() {
                    break;
                }
            }
        }
    }

    /// BN `failure_amigara`: the horrors in half a minute, the pull of the
    /// fault, two blasts somewhere and no second start from this console.
    pub(super) fn fail_amigara(&mut self, rng: &mut Random) -> Result<HackReport> {
        self.schedule_event(TimedEventKind::Amigara, FAILURE_DELAY)?;
        if self.ailments_enabled() {
            self.take_dose(Dose {
                id: "amigara",
                seconds: PULL,
                part: None,
                intensity: 0,
            })?;
        }
        for _ in 0..2 {
            let p = Point {
                x: rng.below(u64::from(self.map.width())) as u16,
                y: rng.below(u64::from(self.map.height())) as u16,
            };
            if self.hp > 0 {
                // BN `explosion( p, 10 )`.
                let stats = ExplosionStats::pressure(1, 0);
                self.blast_at(p, stats, self.elapsed_moves);
            }
        }
        for direction in Direction::ALL {
            let Some(at) = self.player.neighbor(direction) else {
                continue;
            };
            let Ok(record) = self.console_record(at) else {
                continue;
            };
            let starts = record.options.iter().any(|o| o.action == "amigara_start");
            let record = record.fingerprint();
            if starts {
                self.spend_commands(at, record, Some(&["amigara_start"]))?;
            }
        }
        Ok(HackReport::Amigara)
    }
}
