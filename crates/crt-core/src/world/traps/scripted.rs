//! Commit only the effects verified by the approved BN script adapter.
use super::{Point, Trap, TrapEffect, World};
use crate::{
    mods::{TrapCall, TrapResponse},
    world::senses::square,
    FieldKind,
};

impl World<'_> {
    pub(super) fn apply_trap_script(
        &mut self,
        p: Point,
        t: &Trap,
        name: Option<&str>,
    ) -> Option<TrapEffect> {
        let defender = if t.id == "tr_manhack_hatch" {
            square(&self.map, p, 3)
                .filter(|&at| at != p && self.clear_landing(at))
                .min_by_key(|&at| self.distance_to(p, at))
                .and_then(|at| self.hatch_defender(p, at))
        } else {
            None
        };
        let power = if t.id == "tr_tesla_wire" {
            self.grid_at(p).map_or(0, |g| g.available_kj())
        } else {
            0
        };
        let supply = if t.id == "tr_sprinkler" && self.weather().is_some() {
            self.fluid_at(p).map(|(id, n)| (id.to_owned(), n))
        } else {
            None
        };
        let call = TrapCall {
            id: &t.id,
            position: p,
            name: name.unwrap_or("you"),
            power,
            room: defender.is_some(),
            fluid: supply.as_ref().map(|(id, n)| (id.as_str(), *n)),
        };
        let session = self.lua_session.as_mut()?;
        match session.invoke_trap(call) {
            Err(e) => {
                session.report_error(e);
                None
            }
            Ok(TrapResponse::Inactive) => None,
            Ok(TrapResponse::Shock) => {
                self.draw_at(p, 100);
                Some(TrapEffect::Shock)
            }
            Ok(TrapResponse::Release) => {
                let actor = defender?;
                let slot = actor.spawn_index;
                self.zombies.insert(
                    self.zombies.partition_point(|m| m.spawn_index < slot),
                    actor,
                );
                Some(TrapEffect::Released)
            }
            Ok(TrapResponse::Spray(n)) => {
                let kind = if supply?.0 == "acid" {
                    FieldKind::Acid
                } else {
                    FieldKind::Water
                };
                self.drain_sprinkler(p, n);
                let cells = square(&self.map, p, 1).map(|at| (at, 2)).collect();
                self.place_field_area(kind, cells);
                Some(TrapEffect::Spray {
                    acid: kind == FieldKind::Acid,
                    charges: n,
                })
            }
            Ok(TrapResponse::Empty) => Some(if t.id == "tr_manhack_hatch" {
                TrapEffect::NoRoom
            } else {
                TrapEffect::NoPower
            }),
        }
    }
}
