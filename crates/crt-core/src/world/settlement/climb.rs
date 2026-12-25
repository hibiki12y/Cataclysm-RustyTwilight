//! Gate controls, chain-link fences and ledge descent use existing terrain,
//! survivor stats, damage and saved random streams.
use super::World;
use crate::world::mobility::climbing_cost;
use crate::{BodyPart, Cell, DamageType, DamageUnit, Direction, InjuryKind, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};

const CARDINAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

impl World<'_> {
    /// Toggle a straight gate following gates::toggle_gate. Refuse to crush an
    /// occupant or an item when closing. Returns true when the passage opens.
    pub fn toggle_gate(&mut self, control: Point) -> Result<bool> {
        ensure!(
            !self.is_riding() && self.boarded_vehicle().is_none(),
            "dismount before operating the gate"
        );
        let kind = &self.work_square(control)?.terrain.id;
        let data = self.map.catalog();
        let gate = data
            .gates
            .get(kind)
            .context("not a supported gate control")?;
        let mut tiles = Vec::new();
        for d in CARDINAL {
            let Some(wall) = control.neighbor(d) else {
                continue;
            };
            if !self
                .map
                .at(wall)
                .is_some_and(|c| gate.walls.contains(&c.terrain.id))
            {
                continue;
            }
            for ray in CARDINAL {
                let mut p = wall;
                while let Some(next) = p.neighbor(ray) {
                    p = next;
                    if p == control {
                        break;
                    }
                    let Some(c) = self.map.at(p) else { break };
                    if c.terrain.id != gate.door && c.terrain.id != gate.floor {
                        break;
                    }
                    tiles.push(p);
                }
            }
        }
        ensure!(!tiles.is_empty(), "no connected gate");
        let open = tiles
            .iter()
            .any(|&p| self.map.at(p).is_some_and(|c| c.terrain.id == gate.door));
        let target = data
            .terrain(if open { &gate.floor } else { &gate.door })
            .context("missing gate terrain")?;
        let mut trial = self.clone();
        let forced = !open
            && self.in_wave(crate::world::gates::COMBAT_BLAST_FLING)
            && gate.bashing_damage > 0;
        if forced {
            let damage = u16::try_from(gate.bashing_damage).context("invalid gate force")?;
            let mut blocked = false;
            for &p in &tiles {
                let c = trial.map.at(p).context("gate outside the map")?;
                if c.terrain.id == target.id {
                    continue;
                }
                if c.furniture.is_some() {
                    blocked = true;
                } else {
                    blocked |= !trial.forced_close_gate_tile(p, control, &tiles, damage);
                }
            }
            trial.settle_residents();
            if !blocked {
                for &p in &tiles {
                    let mut c = trial.map.at(p).context("gate outside the map")?;
                    if c.terrain.id == target.id {
                        continue;
                    }
                    c.terrain = target;
                    trial.edit_site(p, c);
                }
            }
            trial.work(trial.elapsed_cost(gate.moves))?;
            *self = trial;
            return Ok(blocked);
        }
        for p in tiles {
            let mut c = trial.map.at(p).context("gate outside the map")?;
            if c.terrain.id == target.id {
                continue;
            }
            ensure!(
                c.furniture.is_none()
                    && (open
                        || (trial.player != p
                            && trial.items_at(p).is_empty()
                            && trial.work_site_clear(p))),
                "gate is obstructed"
            );
            c.terrain = target;
            trial.edit_site(p, c);
        }
        trial.work(trial.elapsed_cost(gate.moves))?;
        *self = trial;
        Ok(open)
    }

    /// Resolve the climb and the step off the fence together, so a checkpoint
    /// never places a standing survivor on an impassable chain-link tile.
    pub fn climb_fence(&mut self, fence: Point) -> Result<bool> {
        ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
        ensure!(!self.is_riding(), "dismount first");
        ensure!(self.webbed() == 0, "escape the web first");
        ensure!(!self.grabbed(), "break the grab first");
        // The tower's escape route includes a fall. An injured survivor can
        // still climb a chain-link fence slowly even when unable to run.
        ensure!(
            self.boarded_vehicle().is_none()
                && self.posture() != crate::Posture::Prone
                && !self.swimming(),
            "cannot climb in this state"
        );
        let cell = self.work_square(fence)?;
        ensure!(
            cell.terrain.id == "t_chainfence"
                && cell.terrain.flags.contains("CLIMBABLE")
                && cell.furniture.is_none(),
            "not a climbable chain-link fence"
        );
        let landing = CARDINAL
            .into_iter()
            .find(|&d| self.player.neighbor(d) == Some(fence))
            .and_then(|d| fence.neighbor(d))
            .context("climb straight across the fence")?;
        let cost = self
            .map
            .standing_cost(landing)
            .context("no landing past the fence")?;
        ensure!(
            self.npc_at(landing).is_none()
                && self.vehicle_at(landing).is_none()
                && !self.monsters().iter().any(|m| m.position == landing),
            "blocked landing"
        );
        let dex = self.survivor.map_or(8, |s| s.dexterity);
        let mut trial = self.clone();
        let slip = trial
            .settlement
            .as_mut()
            .context("missing settlement")?
            .rolls
            .below(u64::from(dex))
            == 0;
        let moves = if slip {
            400
        } else {
            climbing_cost(dex, (2 + u32::from(cost)) * 25)
        };
        if !slip && self.mobility_enabled() {
            trial.move_with_effort(landing, moves);
        } else {
            if !slip {
                trial.player = landing;
                trial.enter_player_web();
                trial.refresh_senses();
            }
            trial.work(trial.elapsed_cost(moves))?;
        }
        *self = trial;
        Ok(!slip)
    }

    /// Change a tile of a visited floor that need not be the active one.
    pub(in crate::world) fn set_floor_tile(
        &mut self,
        zone: &str,
        p: Point,
        cell: Cell<'_>,
    ) -> Result<()> {
        let data = self.map.catalog();
        let cell = Cell {
            terrain: data.terrain(&cell.terrain.id).context("missing terrain")?,
            furniture: cell
                .furniture
                .map(|f| data.furniture(&f.id).context("missing furniture"))
                .transpose()?,
        };
        self.edit_floor(zone, p, cell)
    }

    /// Character::fall_damage_mod: the share of a hard landing that the
    /// survivor feels.
    pub(in crate::world) fn fall_modifier(&self) -> f64 {
        let dex = self.survivor.map_or(8, |s| s.dexterity);
        let enc = |part| self.clothing_encumbrance(part) as f64;
        let burden = (enc(BodyPart::LegL) + enc(BodyPart::LegR)) * 0.5 + enc(BodyPart::Torso);
        let skill = f64::from(dex) * 0.5 + f64::from(self.skill("dodge")) - burden / 10.;
        let mut modifier = (1. - 0.04 * skill).clamp(0., 1.);
        #[cfg(feature = "lua")]
        for factor in self
            .selected_rpg_mutations()
            .filter_map(|m| m.selection.falling_damage_multiplier)
        {
            modifier *= f64::from(factor);
        }
        modifier *= self.wing_fall_factor();
        modifier
    }

    /// iexamine::ledge can control one level of the fall. trapfunc::ledge
    /// applies force 30 per remaining level with Character::impact scaling.
    pub(crate) fn land_from_ledge(&mut self, height: u8) -> Result<()> {
        let modifier = self.fall_modifier();
        let rolls = &mut self
            .settlement
            .as_mut()
            .context("settlement is disabled")?
            .rolls;
        let controlled = 0.8 + rolls.below(2001) as f64 / 10000. > modifier;
        self.drop_from_ledge(height - u8::from(controlled), modifier)
    }

    /// `iexamine::ledge`: a face that can be climbed takes one level off the
    /// fall without a roll.
    pub(crate) fn climb_off_ledge(&mut self, height: u8, climbable: bool) -> Result<()> {
        if !climbable {
            return self.land_from_ledge(height);
        }
        self.drop_from_ledge(height.saturating_sub(1), self.fall_modifier())
    }

    fn drop_from_ledge(&mut self, fall: u8, mut modifier: f64) -> Result<()> {
        let force = f64::from(fall) * 30.;
        let moves = ((1. + modifier) * f64::from(MOVES_PER_TURN)).round() as u32;
        self.reset_aim();
        self.running = false;
        self.advance_travel(self.elapsed_cost(moves))?;
        if self.hp == 0 || force == 0. || self.wings_break_fall() {
            return Ok(());
        }
        let ground = self.map.at(self.player).context("no ground")?;
        let effective = force
            + if ground.terrain.flags.contains("DIGGABLE") {
                0.
            } else {
                3.
            };
        let mut armor = 25.;
        if effective > 30. {
            let ratio = 30. / effective;
            armor *= ratio;
            modifier = ratio * modifier + (1. - ratio) * modifier.powf(ratio);
        }
        if modifier * effective < 5. {
            return Ok(());
        }
        for part in BodyPart::MAIN {
            let roll = self
                .settlement
                .as_mut()
                .context("settlement is disabled")?
                .rolls
                .below(41)
                + 60;
            let mut damage = DamageUnit {
                kind: DamageType::Bash,
                amount: (effective * roll as f64 / 100.) as u16,
                penetration: 0,
            };
            let mut fraction = None;
            if self.combat_enabled() {
                let percent = armor.round() as u16;
                let worn = self.protect(part, &mut damage, None, percent);
                if self.natural_body() {
                    let left = self.passive_protect(part.into(), part, &damage, worn.left, percent);
                    fraction = Some(left);
                }
            }
            // BN truncates once, after the multiplier.
            let lost = match fraction {
                Some(left) => (f64::from(left) * modifier) as u16,
                None => (f64::from(damage.amount) * modifier).round() as u16,
            };
            self.receive_damage(part, lost, InjuryKind::Bash);
            if self.hp == 0 || self.injuries().is_none() {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        vehicles::VehicleAction::Board, Calendar, Catalog, Direction, MapSpec, Survivor, Wave,
    };
    use serde_json::json;
    use std::sync::OnceLock;

    fn gate_data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    /// What: a survivor boarded on a vehicle cannot trigger `toggle_gate` and
    /// is never displaced by `forced_close_gate_tile`. Why: Pass 2 `#319` P0-3
    /// (`toggle_gate` / `forced_close_gate_tile` desynced `fleet.state.boarded`).
    /// How: board a bicycle parked on a gate tile, assert `toggle_gate` returns
    /// `Err`, call `forced_close_gate_tile`, assert `false` and unchanged player
    /// position, and round-trip the snapshot.
    #[test]
    fn toggle_gate_refuses_boarded_and_forced_close_spares_driver() {
        let data = gate_data();
        let make = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": ["....", "c#_.", "...."],
                "fill_ter": "t_floor",
                "terrain": {
                    "#": "t_wall",
                    "c": "t_gate_metal_c",
                    "_": "t_floor",
                }
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
                .unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            w.spawn_vehicle("bicycle", Point { x: 2, y: 1 }, Direction::South, 0)
                .unwrap();
            w
        };
        let mut w = make();
        w.vehicle_action(1, Board).unwrap();
        assert_eq!(w.player(), Point { x: 2, y: 1 });
        assert!(w.boarded_vehicle().is_some());
        assert!(w.toggle_gate(Point { x: 0, y: 1 }).is_err());
        let closed = w.forced_close_gate_tile(
            Point { x: 2, y: 1 },
            Point { x: 0, y: 1 },
            &[Point { x: 2, y: 1 }],
            10,
        );
        assert!(!closed);
        assert_eq!(w.player(), Point { x: 2, y: 1 });
        assert!(w.boarded_vehicle().is_some());
        let snap = w.snapshot().unwrap();
        make().restore_snapshot(&snap, |_| unreachable!()).unwrap();
    }
}
