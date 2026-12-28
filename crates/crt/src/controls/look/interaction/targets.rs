//! A direction prompt and automatic selection use the same set of squares.
//! A player may also deliberately examine an unmarked square.
use super::*;
use crate::view::scene::MapWindow;
use crt_core::EdgeSquare;

fn edge_direction(here: Point, at: [i16; 2]) -> Option<Direction> {
    let offset = [at[0] - here.x as i16, at[1] - here.y as i16];
    Direction::ALL.into_iter().find(|&dir| {
        let step = Point { x: 1, y: 1 }.neighbor(dir).unwrap();
        offset == [step.x as i16 - 1, step.y as i16 - 1]
    })
}

impl<'a> Session<'a> {
    fn edge_target(&self, edge: EdgeSquare<'a>, pickup: bool) -> Option<[i16; 2]> {
        let EdgeSquare::Shown { at, cell, objects } = edge else {
            return None;
        };
        let world = &self.mission.world;
        let here = world.player();
        if at[0].abs_diff(here.x as i16) > 1 || at[1].abs_diff(here.y as i16) > 1 {
            return None;
        }
        let allowed = if pickup {
            self.has_neighbor_pickup(edge_direction(here, at)?)
        } else {
            objects.vehicle.is_some()
                || objects.monster.is_some()
                || objects.resident.is_some()
                || objects.body.is_some()
                || objects.item.is_some()
                || objects.trap.is_some()
                || world.can_examine_surface(cell)
        };
        allowed.then_some(at)
    }

    pub(super) fn begin_adjacent(&mut self, id: &str, automatic: bool) -> Result<()> {
        let world = &self.mission.world;
        if id == EXAMINE.id {
            if world.mutation_powered("SHELL2") {
                self.decline_interaction(
                    "등껍질 안에서는 주변을 조사할 수 없습니다.",
                    "You can't examine your surroundings while you're in your shell.",
                );
                return Ok(());
            }
            if world.boarded_vehicle().is_some() && !world.passenger_only() {
                let here = world.player();
                self.open_panel(id)?;
                return self.interact_at(here);
            }
        }
        self.open_panel(id)?;
        if !automatic {
            return Ok(());
        }
        let local = self.adjacent_targets();
        if local.len() > 1 {
            return Ok(());
        }
        let edges = self.adjacent_view();
        let neighboring = self.edge_targets(&edges);
        match (local.as_slice(), neighboring.as_slice()) {
            ([], []) => {
                let (ko, en) = match id {
                    "pickup" => (
                        "주변에 주울 물품이 없습니다.",
                        "There is nothing to pick up nearby.",
                    ),
                    "jump" => (
                        "주변에 뛰어넘을 곳이 없습니다.",
                        "There is no adjacent tile you can jump across.",
                    ),
                    _ => (
                        "주변에 조사할 만한 것이 없습니다.",
                        "There is nothing that can be examined nearby.",
                    ),
                };
                self.examine_message(ko, en);
            }
            (&[at], []) => return self.interact_at(at),
            ([], &[at]) => return self.interact_edge(at),
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn adjacent_targets(&self) -> Vec<Point> {
        if !self.choosing_adjacent() {
            return Vec::new();
        }
        let world = &self.mission.world;
        let here = world.player();
        let neighbors = Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir));
        match self.panel.id.as_str() {
            "pickup" => self.pickup_targets(),
            "examine" => std::iter::once(here)
                .chain(neighbors)
                .filter(|&at| world.can_examine_at(at))
                .collect(),
            "jump" => neighbors
                .filter(|&at| world.map().at(at).is_some() && !world.vehicle_wall(here, at))
                .filter(|&at| leap(self, at).is_some_and(|offer| offer.plan.is_ok()))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// BN's action menu checks the eight neighbors, excluding the player's
    /// own square even though the direction prompt also accepts that square.
    pub(crate) fn has_adjacent_examine_target(&self, edges: &[EdgeSquare<'a>]) -> bool {
        let world = &self.mission.world;
        let here = world.player();
        Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir))
            .any(|at| world.can_examine_at(at))
            || self.at_map_edge()
                && edges
                    .iter()
                    .any(|&edge| self.edge_target(edge, false).is_some())
    }

    /// Looking at a boundary cannot reveal stale items or actors from memory.
    /// The web snapshot passes its already-computed observations here.
    pub(crate) fn edge_targets(&self, edges: &[EdgeSquare<'a>]) -> Vec<[i16; 2]> {
        use crate::controls::Mode;
        if matches!(self.mode, Mode::Open | Mode::Close) && self.at_map_edge() {
            let here = self.mission.world.player();
            let directions = self.door_directions(self.mode == Mode::Open);
            return edges
                .iter()
                .filter_map(|edge| {
                    let EdgeSquare::Shown { at, .. } = *edge else {
                        return None;
                    };
                    directions
                        .contains(&edge_direction(here, at)?)
                        .then_some(at)
                })
                .collect();
        }
        if !self.choosing_adjacent() || !matches!(self.panel.id.as_str(), "examine" | "pickup") {
            return Vec::new();
        }
        edges
            .iter()
            .filter_map(|&edge| self.edge_target(edge, self.panel.id == PICKUP.id))
            .collect()
    }

    fn at_map_edge(&self) -> bool {
        let world = &self.mission.world;
        let here = world.player();
        here.x == 0
            || here.y == 0
            || here.x + 1 >= world.map().width()
            || here.y + 1 >= world.map().height()
    }

    fn adjacent_view(&self) -> Vec<EdgeSquare<'a>> {
        if !self.at_map_edge() {
            return Vec::new();
        }
        self.mission.scenario_maps().map_or_else(Vec::new, |maps| {
            self.mission.world.gaze().scenario_edges(maps)
        })
    }

    pub(super) fn adjacent_edge(&mut self, dir: Direction) -> Result<()> {
        let window = MapWindow::for_mission(&self.mission).context("outside the map")?;
        let here = self.mission.world.player();
        let at = Point {
            x: here.x + window.padding,
            y: here.y + window.padding,
        }
        .neighbor(dir)
        .and_then(|at| window.relative(at))
        .context("outside the map")?;
        self.interact_edge(at)
    }

    fn interact_edge(&mut self, at: [i16; 2]) -> Result<()> {
        use crate::controls::mobility::actions::description;
        use crt_core::{EdgeSubject, TransferPlace};

        let window = MapWindow::for_mission(&self.mission).context("outside the map")?;
        window
            .margin(at, &self.mission)
            .context("outside the map")?;
        let here = self.mission.world.player();
        ensure!(
            self.choosing_adjacent()
                && at[0].abs_diff(here.x as i16) <= 1
                && at[1].abs_diff(here.y as i16) <= 1,
            "choose an adjacent square"
        );
        let dir = edge_direction(here, at).context("unknown adjacent direction")?;
        if self.panel.id == PICKUP.id {
            return self.begin_neighbor_pickup(dir);
        }
        if self.panel.id != EXAMINE.id {
            self.decline_interaction("그곳에는 손이 닿지 않습니다.", "You cannot reach there.");
            return Ok(());
        }
        // Only an observed square may drive an examination. A remembered
        // floor can still have real items in its parked map.
        let shown = self
            .adjacent_view()
            .into_iter()
            .find(|s| matches!(s, EdgeSquare::Shown { at: pos, .. } if *pos == at));
        let Some(square @ EdgeSquare::Shown { cell, objects, .. }) = shown else {
            self.examine_message("그 칸은 보이지 않습니다.", "This square is out of sight.");
            return Ok(());
        };
        // As on the local floor, announce a monster before examining what
        // stands underneath. Never use its parked position on the active map.
        if objects.monster.is_some() || objects.resident.is_some() {
            let mut creature = None;
            let mut resident = None;
            for sighting in self.mission.world.creatures_on_edges(&[square]) {
                match sighting.subject {
                    EdgeSubject::Monster { monster, .. } => {
                        creature = Some(description(&self.mission.world, monster));
                    }
                    EdgeSubject::Resident(npc) => {
                        let data = self.mission.world.map().catalog();
                        let ko = Language::Ko.scenario_resident_name(data, npc);
                        let en = Language::En.scenario_resident_name(data, npc);
                        resident = Some((
                            format!("여기서는 {ko}와(과) 대화할 수 없습니다."),
                            format!("You can't talk to {en} from here."),
                        ));
                    }
                }
            }
            if let Some(message) = creature {
                self.observe_message(message);
            }
            if let Some((ko, en)) = resident {
                self.examine_message(&ko, &en);
                return Ok(());
            }
        }
        let world = &self.mission.world;
        if let Some((id, mount)) = objects.vehicle {
            if world.is_riding() && !world.ridden_animal().is_some_and(|m| m.is_mech()) {
                self.decline_interaction(
                    "동물에 탄 채로는 차량을 조작할 수 없습니다.",
                    "You cannot interact with a vehicle while mounted.",
                );
                return Ok(());
            }
            let vehicle = world.vehicle(id).context("vehicle is gone")?;
            let name = |lang: Language| lang.scenario_vehicle_name(world, vehicle);
            // Check only the visible mount. Cargo in a different part, or
            // an item beneath an opaque roof, must not be advertised here.
            let cargo = vehicle.speed == 0
                && world.neighbor_pickup_view(dir).is_some_and(|(view, pos)| {
                    pos == mount
                        && view.cargo_holds(id).into_iter().any(|hold| {
                            let part = hold.part;
                            view.transfer_hold_square(id, part) == Some(pos)
                                && view
                                    .place_items(TransferPlace::Hold { vehicle: id, part })
                                    .into_iter()
                                    .any(|item| view.item_units(item) > 0)
                        })
                });
            let (ko, en) = if cargo {
                (
                    "줍기로 짐칸의 물품을 꺼낼 수 있습니다.",
                    "Use Pick up to retrieve cargo.",
                )
            } else if vehicle.speed == 0 && objects.item.is_some() && self.has_neighbor_pickup(dir)
            {
                (
                    "줍기로 바닥의 물품을 가져올 수 있습니다.",
                    "Use Pick up to take items on the ground.",
                )
            } else {
                (
                    "여기서는 차량을 조작할 수 없습니다.",
                    "You can't operate the vehicle from here.",
                )
            };
            self.examine_message(
                &format!("{}입니다. {ko}", name(Language::Ko)),
                &format!("There is a {}. {en}", name(Language::En)),
            );
            return Ok(());
        }
        let special = world.can_examine_surface(cell);
        if world.is_riding() && (cell.furniture.is_some() || special || objects.trap.is_some()) {
            self.decline_interaction(
                "탄 채로는 할 수 없습니다.",
                "You cannot do that while mounted.",
            );
            return Ok(());
        }
        let sealed = cell.terrain.flags.contains("SEALED")
            || cell.furniture.is_some_and(|f| f.flags.contains("SEALED"));
        if let Some(trap) = objects.trap {
            let ko = Language::Ko.trap_name(trap);
            let en = Language::En.trap_name(trap);
            self.examine_message(
                &format!("{ko}이(가) 있습니다. 여기서는 해체할 수 없습니다."),
                &format!("There is a {en} there. You can't disarm it from here."),
            );
        } else if sealed {
            self.describe_inert_surface(cell, false);
        } else if special {
            // A work order requires a local square. Give the actual object's
            // name and keep explicit pickup available without starting a job.
            let def = cell.furniture.unwrap_or(cell.terrain);
            let ko = Language::scenario_korean_tile_name(def);
            let en = Language::En.terrain_or_furniture_name(def);
            let (ko_hint, en_hint) = if objects.item.is_some() && self.has_neighbor_pickup(dir) {
                (
                    " 물품은 줍기로 가져올 수 있습니다.",
                    " Use Pick up to take the items.",
                )
            } else {
                ("", "")
            };
            self.examine_message(
                &format!("{ko}입니다. 여기서는 사용할 수 없습니다.{ko_hint}"),
                &format!("You can't use the {en} from here.{en_hint}"),
            );
        } else if objects.item.is_some() && self.has_neighbor_pickup(dir) {
            let notice = self.notice.take();
            self.begin_neighbor_pickup(dir)?;
            if self.notice.is_none() {
                self.notice = notice;
            }
        } else {
            self.describe_inert_surface(cell, objects.body.is_none() && objects.item.is_none());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/edges.rs"]
mod tests;
