//! BN `action_srcf_elevator`: one access code powers the elevator controls of
//! the surface and of the second floor below it.

use anyhow::Result;

use crate::{
    overmap::levels::LevelCoord,
    world::{gates, World},
    Point,
};

const OFF: &str = "t_elevator_control_off";
const ON: &str = "t_elevator_control";
const CODE: &str = "sarcophagus_access_code";
/// Orthogonal spacing between adjacent generated `120x120` areas (`nearby::SIDE`).
const NEIGHBOR_SIDE: i32 = 120;
/// Maximum Manhattan-box reach from an SRCF terminal to its adjacent cab control.
const MAX_NEIGHBOR_REACH: u32 = 48;

type Lines = Vec<(String, String)>;

/// The control of one floor, and whether it has power.
struct Control {
    zone: String,
    at: Point,
    on: bool,
}

impl World<'_> {
    /// Whether two visited maps lie over the same ground.
    fn same_ground(&self, zone: &str) -> bool {
        let Some(other) = self.zone_map(zone) else {
            return false;
        };
        match (&self.map.native, &other.native) {
            (Some(here), Some(there)) => here.origin[..2] == there.origin[..2],
            (None, None) => LevelCoord::same_column(self.active_zone(), zone),
            _ => false,
        }
    }

    fn control_matches_origin(&self, zone: &str, origin: Option<[i32; 2]>) -> bool {
        match origin {
            None => self.same_ground(zone),
            Some(want) => self
                .zone_map(zone)
                .and_then(|m| m.native.as_ref())
                .is_some_and(|n| n.origin[..2] == want),
        }
    }

    fn control_near_player(&self, zone: &str, at: Point) -> bool {
        let Some(here) = self.map.absolute_position(self.player) else {
            return false;
        };
        let Some(there) = self.zone_map(zone).and_then(|m| m.absolute_position(at)) else {
            return false;
        };
        here[0].abs_diff(there[0]) <= MAX_NEIGHBOR_REACH
            && here[1].abs_diff(there[1]) <= MAX_NEIGHBOR_REACH
    }

    /// The last control of the floor at elevation `z`, as BN keeps the last.
    fn elevator_control_in(&self, origin: Option<[i32; 2]>, z: i8) -> Option<Control> {
        let zones: Vec<_> = self.visited_zones().map(str::to_owned).collect();
        zones
            .into_iter()
            .filter(|zone| self.control_matches_origin(zone, origin))
            .filter_map(|zone| {
                let map = self.zone_map(&zone).filter(|map| map.elevation() == z)?;
                let squares = (0..map.height())
                    .rev()
                    .flat_map(|y| (0..map.width()).rev().map(move |x| Point { x, y }));
                let (at, on) = squares.into_iter().find_map(|p| {
                    let id = &map.at(p)?.terrain.id;
                    (id == OFF || id == ON).then(|| (p, id == ON))
                })?;
                Some(Control { zone, at, on })
            })
            .last()
    }

    fn elevator_control(&self, z: i8) -> Option<Control> {
        self.elevator_control_in(None, z)
    }

    fn neighbor_origins(&self) -> [[i32; 2]; 4] {
        let [ox, oy, _] = self.map.native.as_ref().map_or([0, 0, 0], |n| n.origin);
        [
            [ox, oy - NEIGHBOR_SIDE],
            [ox + NEIGHBOR_SIDE, oy],
            [ox, oy + NEIGHBOR_SIDE],
            [ox - NEIGHBOR_SIDE, oy],
        ]
    }

    /// Origin of the visited area holding the surface SRCF control, checking
    /// orthogonally adjacent `120x120` areas within `MAX_NEIGHBOR_REACH` when
    /// `W_SRCF_NEIGHBOR_CONTROL` is active (`#507`).
    pub(in crate::world) fn srcf_surface_origin(&self) -> Option<[i32; 2]> {
        if self.elevator_control(0).is_some() {
            return self.map.native.as_ref().map(|n| [n.origin[0], n.origin[1]]);
        }
        if !self.in_wave(gates::W_SRCF_NEIGHBOR_CONTROL) || self.map.native.is_none() {
            return None;
        }
        self.neighbor_origins().into_iter().find(|&nb| {
            self.elevator_control_in(Some(nb), 0)
                .is_some_and(|c| self.control_near_player(&c.zone, c.at))
        })
    }

    pub(in crate::world) fn has_elevator_control_at(
        &self,
        origin: [i32; 2],
        z: i8,
        near_player: bool,
    ) -> bool {
        self.elevator_control_in(Some(origin), z)
            .is_some_and(|c| !near_player || self.control_near_player(&c.zone, c.at))
    }

    fn srcf_controls(&self) -> Option<(Control, Control)> {
        if let (Some(surface), Some(below)) = (self.elevator_control(0), self.elevator_control(-2))
        {
            return Some((surface, below));
        }
        if !self.in_wave(gates::W_SRCF_NEIGHBOR_CONTROL) || self.map.native.is_none() {
            return None;
        }
        for nb in self.neighbor_origins() {
            if let (Some(surface), Some(below)) = (
                self.elevator_control_in(Some(nb), 0),
                self.elevator_control_in(Some(nb), -2),
            ) {
                if self.control_near_player(&surface.zone, surface.at) {
                    return Some((surface, below));
                }
            }
        }
        None
    }

    fn power_control(&mut self, control: &Control) -> Result<()> {
        let data = self.map.catalog();
        let terrain = data
            .terrain(ON)
            .ok_or_else(|| anyhow::anyhow!("missing elevator control"))?;
        let map = self.zone_map(&control.zone);
        let mut cell = map
            .and_then(|map| map.at(control.at))
            .ok_or_else(|| anyhow::anyhow!("missing elevator square"))?;
        cell.terrain = terrain;
        self.edit_floor(&control.zone, control.at, cell)?;
        self.refresh_senses();
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::world) fn has_elevator_control(&self, z: i8) -> bool {
        self.elevator_control(z).is_some()
    }

    pub(in crate::world) fn power_elevator(&mut self, lines: &mut Lines) -> Result<()> {
        let mut say = |ko: &str, en: &str| lines.push((ko.to_owned(), en.to_owned()));
        let Some((surface, below)) = self.srcf_controls() else {
            say(
                "승강기 제어망에 연결할 수 없습니다!",
                "Elevator control network unreachable!",
            );
            return Ok(());
        };
        if !surface.on && !below.on {
            let code = self.map.catalog().item_kind(CODE);
            if !code.is_some_and(|code| self.count(code) > 0 && self.consume(code)) {
                say("접근 코드가 필요합니다!", "Access code required!");
                return Ok(());
            }
        }
        for control in [&surface, &below] {
            if !control.on {
                self.power_control(control)?;
            }
        }
        say("전원:  예비 전력만", "Power:         Backup Only");
        say("방사선:  매우 위험", "Radiation Level:  Very Dangerous");
        say("작동:  강제 조작", "Operational:   Overridden");
        Ok(())
    }
}

#[cfg(test)]
mod tests;
