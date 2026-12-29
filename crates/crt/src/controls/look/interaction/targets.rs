//! A direction prompt and automatic selection use the same set of squares.
//! A player may also deliberately examine an unmarked square.
use super::*;
use crate::{controls::tool_uses, view::scene::MapWindow};
use crt_core::EdgeSquare;

mod vehicle;

pub(super) fn edge_direction(here: Point, at: [i16; 2]) -> Option<Direction> {
    let offset = [
        at[0].checked_sub(here.x as i16)?,
        at[1].checked_sub(here.y as i16)?,
    ];
    Direction::ALL.into_iter().find(|&dir| {
        let step = Point { x: 1, y: 1 }.neighbor(dir).unwrap();
        offset == [step.x as i16 - 1, step.y as i16 - 1]
    })
}

impl<'a> Session<'a> {
    fn edge_target(&self, edge: EdgeSquare<'a>, pickup: bool) -> Option<[i16; 2]> {
        let EdgeSquare::Shown {
            at, cell, objects, ..
        } = edge
        else {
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
                    "껍질 안에 있는 동안엔 주변을 확인할 수 없습니다.",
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
                        "근처에 집을 수 있는 것이 없습니다.",
                        "There is nothing to pick up nearby.",
                    ),
                    "jump" => (
                        "인접한 타일에 뛰어넘을 수 있는 곳이 없습니다.",
                        "There is no adjacent tile you can jump across.",
                    ),
                    _ => (
                        "근처에 확인할 수 있는 것이 없습니다.",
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
            _ if self.choosing_use_square() => tool_uses::squares(world, &self.panel),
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

    /// The danger of the first square of the next area.
    pub(in crate::controls) fn edge_step_warning(
        &self,
        dir: Direction,
    ) -> Option<crt_core::StepWarning<'a>> {
        let world = &self.mission.world;
        let here = world.player();
        if here
            .neighbor(dir)
            .is_some_and(|at| world.map().at(at).is_some())
        {
            return None;
        }
        let edges = self.adjacent_view();
        let square = edges.iter().find(|square| {
            matches!(square, EdgeSquare::Shown { at, .. } if edge_direction(here, *at) == Some(dir))
        })?;
        world.edge_step_warning(square)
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
        use crt_core::EdgeSubject;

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
                    EdgeSubject::Resident(npc) => resident = Some(npc.id),
                }
            }
            if let Some(message) = creature {
                self.observe_message(message);
            }
            if objects.resident.is_some() {
                let world = &self.mission.world;
                if world.is_riding() {
                    self.decline_interaction(
                        "탑승 중에는 할 수 없습니다.",
                        "You cannot do that while mounted.",
                    );
                } else if let Some(id) = resident.filter(|_| {
                    !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
                        && world.peeked().is_none()
                        && world.peeked_edge().is_none()
                }) {
                    self.examine_edge_npc(at, id);
                } else {
                    self.examine_message("그곳에는 손이 닿지 않습니다.", "You cannot reach there.");
                }
                return Ok(());
            }
        }
        let world = &self.mission.world;
        if let Some((id, mount)) = objects.vehicle {
            if world.is_riding() && !world.ridden_animal().is_some_and(|m| m.is_mech()) {
                self.decline_interaction(
                    "탑승 중에는 차량과 상호작용할 수 없습니다.",
                    "You cannot interact with a vehicle while mounted.",
                );
                return Ok(());
            }
            if world.boarded_vehicle().is_some_and(|v| v.speed != 0)
                || world.peeked().is_some()
                || world.peeked_edge().is_some()
            {
                self.examine_message("그곳에는 손이 닿지 않습니다.", "You cannot reach there.");
                return Ok(());
            }
            self.panel.cursor = None;
            self.panel.pages.push(Page {
                key: Key::EdgeVehicle(at).id(),
                row: u64::from(id),
            });
            self.panel.row = Some(vehicle::row(id, mount, 'e'));
            return Ok(());
        }
        let special = world.can_examine_surface(cell);
        if world.is_riding() && (cell.furniture.is_some() || special || objects.trap.is_some()) {
            self.decline_interaction(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            );
            return Ok(());
        }
        let action = world.surface_action(cell);
        if matches!(action, Some("curtains" | "door_peephole")) {
            if action == Some("door_peephole") {
                if world.neighbor_peephole(dir).is_some()
                    && world.can_operate_neighbor_door(dir, true)
                    && (work::PANEL.available)(self)
                {
                    return self.peek_neighbor_door(dir);
                }
                if !world.map().inside(here) && !examine::flag(cell, "OPENCLOSE_INSIDE") {
                    self.examine_message(
                        "바깥에서 외시경을 들여다볼 수는 없습니다.",
                        "You cannot look through the peephole from the outside.",
                    );
                    return Ok(());
                }
            }
            let menu = examine::neighbor_prompt(self, dir, Language::En);
            if let Some(row) = menu.rows.iter().find(|row| row.enabled) {
                self.panel.cursor = None;
                self.panel.pages.push(Page {
                    key: Key::EdgeSquare(at).id(),
                    row: 0,
                });
                self.panel.row = Some(row.id);
                return Ok(());
            }
            if action == Some("door_peephole") && world.map().inside(here) {
                self.examine_message("그곳에서는 엿볼 수 없습니다.", "You cannot peek there.");
                return Ok(());
            }
            let def = cell.furniture.unwrap_or(cell.terrain);
            let ko = Language::scenario_korean_tile_name(def);
            let en = Language::En.terrain_or_furniture_name(def);
            self.examine_message(
                &format!("{ko}은(는) 잠겨 있습니다. 비집어 열 도구가 필요합니다."),
                &format!("The {en} is locked.  If only you had something to pry it…"),
            );
            return Ok(());
        }
        let sealed = cell.terrain.flags.contains("SEALED")
            || cell.furniture.is_some_and(|f| f.flags.contains("SEALED"));
        if let Some(trap) = objects.trap {
            if let Some((key, _)) = trap::target_key(self, at, dir).filter(|(_, t)| t.id == trap.id)
            {
                self.panel.cursor = None;
                self.panel.pages.push(Page { key, row: 0 });
                self.panel.row = Some(key);
                return Ok(());
            }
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
            self.describe_cell(cell);
            let notice = self.notice.take();
            self.begin_neighbor_pickup(dir)?;
            if self.notice.is_none() {
                self.notice = notice;
            }
        } else {
            self.describe_inert_surface(cell, objects.body.is_none() && objects.item.is_none());
        }
        // Use only the field that actually survived the sight pass. In
        // particular, a remembered brazier cannot reveal a parked fire.
        if objects.fire_age.is_some() && objects.trap.is_none() && !sealed {
            let skill = self.mission.world.skill("survival");
            let fuel = |language| {
                look::contained_fire(language, cell, objects.field, objects.fire_age, skill)
            };
            if let (Some(ko), Some(en)) = (fuel(Language::Ko), fuel(Language::En)) {
                self.observe_message(Message::new(Tone::Plain, &ko, &en));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/edges.rs"]
mod tests;
