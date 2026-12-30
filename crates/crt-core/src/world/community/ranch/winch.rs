//! The report restores two handles on opposite sides of one brick pier.
//! Both operate the same run of shutters in the garage.
use super::{completed, garage, garage_section, Encounter, World, JOB};
use crate::{
    world::disturbed::{Disturbed, WorkSpan},
    BodyPart, DamageType, DamageUnit, Direction, InjuryKind, Point,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

const CONTROL: &str = "t_gates_mech_control_lab";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WinchResult {
    Opened,
    Closed,
    Blocked,
    Interrupted,
}

impl WinchResult {
    pub fn completed(self) -> bool {
        matches!(self, Self::Opened | Self::Closed)
    }
}

impl World<'_> {
    /// The actual report and its rotated update select the two valid handles.
    pub fn ranch_winch(&self, at: Point) -> bool {
        garage(&self.map)
            && self.map.at(at).is_some_and(|c| c.terrain.id == CONTROL)
            && self.community.as_ref().is_some_and(|c| completed(&c.state))
            && self
                .mission_definition(JOB)
                .filter(|m| m.encounter() == Some(Encounter::Ranch))
                .and_then(|m| m.ranch_gates(self.map.catalog()).ok())
                .is_some_and(|points| {
                    points
                        .into_iter()
                        .any(|p| garage_section(&self.map).and_then(|s| s.translate(p)) == Some(at))
                })
    }

    /// In evac_center_8 the garage lies between two brick walls, x=6 and
    /// x=17. Validate the entire original span before changing any panel.
    fn shutters(&self) -> Option<(Vec<Point>, bool)> {
        let section = garage_section(&self.map)?;
        let gate = self.map.catalog().gates.get(CONTROL)?;
        let local = |x| section.translate(Point { x, y: 2 });
        for x in [6, 17] {
            if !gate.walls.contains(&self.map.at(local(x)?)?.terrain.id) {
                return None;
            }
        }
        let mut span = Vec::new();
        let mut open = true;
        for x in (7..17).rev() {
            let p = local(x)?;
            let c = self.map.at(p)?;
            if c.terrain.id == gate.door {
                open = false;
            } else if c.terrain.id != gate.floor {
                return None;
            }
            span.push(p);
        }
        Some((span, open))
    }

    pub fn ranch_gate_open(&self) -> Option<bool> {
        garage(&self.map)
            .then(|| self.shutters())
            .flatten()
            .map(|(_, open)| open)
    }

    /// BN starts a timed activity first and checks occupants when it
    /// finishes. An attack interrupts the work without moving a panel.
    pub fn operate_ranch_winch(&mut self, control: Point) -> Result<WinchResult> {
        self.work_square(control)?;
        ensure!(self.ranch_winch(control), "garage winch is not repaired");
        ensure!(
            !self.is_riding() && self.boarded_vehicle().is_none(),
            "dismount before operating the winch"
        );
        let gate = self.map.catalog().gates.get(CONTROL);
        let gate = gate.context("unknown garage control")?;
        let span = WorkSpan::new(self.elapsed_moves, self.elapsed_cost(gate.moves));
        self.turn_winch(control, span)
    }

    /// Whether the survivor stands on foot beside the working winch.
    pub(in crate::world) fn at_winch(&self, control: Point) -> bool {
        self.work_square(control).is_ok()
            && self.ranch_winch(control)
            && !self.is_riding()
            && self.boarded_vehicle().is_none()
    }

    /// Go on at the winch at the moment when something disturbed the work.
    pub fn winch_on(&mut self, work: &Disturbed) -> Result<WinchResult> {
        self.ensure_can_go_on(work)?;
        match *work {
            Disturbed::Winch { control, span } => self.turn_winch(control, span),
            _ => bail!("not a winch"),
        }
    }

    fn turn_winch(&mut self, control: Point, mut span: WorkSpan) -> Result<WinchResult> {
        let data = self.map.catalog();
        let gate = data.gates.get(CONTROL).context("unknown garage control")?;
        let damage = u16::try_from(gate.bashing_damage).context("invalid gate force")?;
        let done = self.pass_span(&mut span, Self::advance_activity)?;
        if !done || self.work_square(control).is_err() || !self.ranch_winch(control) {
            self.pause_work(Disturbed::Winch { control, span });
            return Ok(WinchResult::Interrupted);
        }
        let Some((row, closing)) = self.shutters() else {
            return Ok(WinchResult::Blocked);
        };
        let target = data
            .terrain(if closing { &gate.door } else { &gate.floor })
            .context("missing shutter terrain")?;
        let mut blocked = false;
        for &p in &row {
            if self.map.at(p).is_some_and(|c| c.furniture.is_some())
                || self.camp().is_some_and(|c| c.position == p)
            {
                blocked = true;
            } else if closing {
                blocked |= !self.clear_shutter(p, control, &row, damage);
            }
        }
        // The shutters kill after the time of the work, so no clock follows.
        self.settle_residents();
        // The burst of a crushed boomer can push a neighbor under a panel that
        // was already clear.
        blocked |=
            closing && self.in_wave(1) && self.zombies.iter().any(|m| row.contains(&m.position));
        // A jam reopens the shutter. Collision damage and elapsed time
        // remain real even though no panel becomes impassable.
        if blocked || row.contains(&self.player) {
            return Ok(WinchResult::Blocked);
        }
        for p in row {
            let mut cell = self.map.at(p).context("missing garage tile")?;
            cell.terrain = target;
            self.edit_site(p, cell);
        }
        Ok(if closing {
            WinchResult::Closed
        } else {
            WinchResult::Opened
        })
    }

    fn clear_shutter(&mut self, p: Point, control: Point, row: &[Point], damage: u16) -> bool {
        let landing = Direction::ALL
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .filter(|q| !row.contains(q) && *q != control && self.npc_square_free(*q))
            .filter(|q| {
                self.map
                    .at(*q)
                    .is_some_and(|c| !c.terrain.flags.contains("NOITEM") && c.furniture.is_none())
            })
            .min_by_key(|q| q.x.abs_diff(control.x).max(q.y.abs_diff(control.y)));
        let vehicle = self.gate_impact(p, damage);
        if self.player == p {
            if self.injuries.is_some() {
                for part in BodyPart::MAIN {
                    let mut hit = DamageUnit {
                        kind: DamageType::Bash,
                        amount: damage,
                        penetration: 0,
                    };
                    if self.combat_enabled() {
                        let worn = self.protect(part, &mut hit, None, 100);
                        if self.natural_body() {
                            let left =
                                self.passive_protect(part.into(), part, &hit, worn.left, 100);
                            hit.amount = left as u16;
                        }
                    }
                    self.receive_damage(part, hit.amount, InjuryKind::Bash);
                    if self.hp == 0 {
                        return false;
                    }
                }
            } else {
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Bash);
            }
            let Some(dest) =
                landing.filter(|q| q.x.abs_diff(control.x).max(q.y.abs_diff(control.y)) == 1)
            else {
                return false;
            };
            if self.hp == 0 {
                return false;
            }
            self.player = dest;
            self.enter_player_web();
            self.on_player_trap();
            self.refresh_senses();
        }
        if let Some(id) = self.npc_at(p).map(|npc| npc.id) {
            self.hurt_npc(id, damage);
            if self.npc_at(p).is_some() {
                let Some(dest) = landing else { return false };
                if self.is_vehicle_passenger(id) {
                    return false;
                }
                self.npc_mut(id).position = dest;
                self.enter_resident_web(id);
            }
        }
        if let Some(i) = self.zombies.iter().position(|m| m.position == p) {
            // BN's five volume bands also provide the existing hit-size modifier.
            let size = self.zombies[i]
                .definition
                .map_or(0, |d| d.combat.size_penalty);
            let force = if size > 0 { self.zombies[i].hp } else { damage };
            self.damage_monster_rows(i, u32::from(force), &[]);
            if let Some(index) = self.zombies.iter().position(|m| m.position == p) {
                if size == -20 || !landing.is_some_and(|dest| self.shift_opponent(index, dest)) {
                    return false;
                }
            }
        }
        if vehicle || self.player == p || self.npc_at(p).is_some() {
            return false;
        }
        if !self.items_at(p).is_empty() {
            let Some(dest) = landing else { return false };
            self.clear_gate_items(p, dest);
        }
        true
    }
}
