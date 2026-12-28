//! Keep a parked vehicle's signed location and id together. Its mount
//! coordinates belong to a different floor and must never drive local work.
use super::*;
use crate::controls::vehicles::INSPECTION;
use crt_core::vehicles::Vehicle;

struct EdgeVehicle<'s> {
    vehicle: &'s Vehicle,
    mount: Point,
    dir: Direction,
    ground_visible: bool,
}

/// Tie a delayed click to the actual mount, even on a second vehicle
/// of the same type. Vehicle ids are at most 4096 and keys are ASCII.
pub(super) fn row(id: u32, mount: Point, key: char) -> u64 {
    (u64::from(id) << 40) | (u64::from(mount.x) << 24) | (u64::from(mount.y) << 8) | u64::from(key)
}

impl EdgeVehicle<'_> {
    fn sources(&self, world: &World) -> (bool, bool) {
        if self.vehicle.speed != 0 {
            return (false, false);
        }
        let Some((view, at)) = world.neighbor_pickup_view(self.dir) else {
            return (false, false);
        };
        if at != self.mount || view.vehicle_at(at).map(|v| v.id) != Some(self.vehicle.id) {
            return (false, false);
        }
        let (cargo, ground) = Session::vehicle_pickup_sources(&view, at);
        (cargo, ground && self.ground_visible)
    }
}

impl PanelMenu {
    /// As with a neighboring NPC, the page's row stores the actual id.
    pub(in crate::controls) fn edge_vehicle_page(&self) -> Option<(u32, [i16; 2])> {
        if self.id != EXAMINE.id && self.id != INSPECTION.id {
            return None;
        }
        let [page] = self.pages.as_slice() else {
            return None;
        };
        let Key::EdgeVehicle(at) = Key::read(page.key)? else {
            return None;
        };
        Some((u32::try_from(page.row).ok()?, at))
    }

    fn edge_vehicle<'s>(&self, game: &'s Session) -> Option<EdgeVehicle<'s>> {
        let (id, at) = self.edge_vehicle_page()?;
        let world = &game.mission.world;
        let dir = edge_direction(world.player(), at)?;
        if !game.mission.scenario_world()
            || world.mutation_powered("SHELL2")
            || world.is_riding() && !world.ridden_animal().is_some_and(|m| m.is_mech())
            || world.boarded_vehicle().is_some_and(|v| v.speed != 0)
            || world.peeked().is_some()
            || world.peeked_edge().is_some()
        {
            return None;
        }
        let vehicle = world
            .vehicle(id)
            .filter(|v| v.zone != world.active_zone())?;
        game.adjacent_view().into_iter().find_map(|square| {
            let EdgeSquare::Shown {
                at: seen, objects, ..
            } = square
            else {
                return None;
            };
            let (found, mount) = objects.vehicle?;
            (seen == at && found == id && objects.resident.is_none()).then_some(EdgeVehicle {
                vehicle,
                mount,
                dir,
                ground_visible: objects.item.is_some(),
            })
        })
    }

    pub(in crate::controls) fn edge_inspection_target<'s>(
        &self,
        game: &'s Session,
    ) -> Option<(&'s Vehicle, Point)> {
        let target = self.edge_vehicle(game)?;
        Some((target.vehicle, target.mount))
    }

    pub(in crate::controls) fn valid_edge_vehicle_menu(&self, game: &Session) -> bool {
        if self.cursor.is_some() || self.edit.as_ref().is_some_and(|edit| !edit.is_filter()) {
            return false;
        }
        let menu = self.edge_vehicle_menu(game, Language::En);
        !menu.rows.is_empty()
            && self
                .row
                .map_or(true, |id| menu.rows.iter().any(|row| row.id == id))
    }

    pub(in crate::controls) fn edge_vehicle_menu(
        &self,
        game: &Session,
        lang: Language,
    ) -> ListPanel {
        let tr = |ko, en| lang.text(ko, en);
        let mut list = ListPanel::new(EXAMINE.id, tr("행동을 선택하세요", "Select an action"));
        let Some(target) = self.edge_vehicle(game) else {
            return list;
        };
        let world = &game.mission.world;
        let title = lang.scenario_vehicle_name(world, target.vehicle);
        list.title = format!("{} · {title}", list.title);
        let mut option = |key: char, label: &str| {
            list.rows.push(PanelRow {
                shortcut: Some(key),
                ..PanelRow::new(row(target.vehicle.id, target.mount, key), [label])
            });
        };
        option('e', tr("차량 조사", "Examine vehicle"));
        let (cargo, ground) = target.sources(world);
        if cargo {
            option('g', tr("물품 가져오기", "Get items"));
        }
        if ground {
            option(
                'i',
                tr("바닥에 있는 물품 가져오기", "Get items on the ground"),
            );
        }
        let parts = game.examined_mount_parts(target.vehicle, target.mount, lang);
        let note = tr(
            "차량을 조작하거나 수리하려면 경계를 건너야 합니다.",
            "Cross the boundary to operate or repair this vehicle.",
        );
        list.rows[0].detail = format!("{parts} · {note}");
        list.action('.', tr("선택", "Select"));
        list
    }
}

impl Session<'_> {
    pub(in crate::controls) fn edge_vehicle_choice(
        &mut self,
        choice: u64,
        action: char,
    ) -> Result<()> {
        ensure!(action == '.', "select a vehicle action");
        let target = self
            .panel
            .edge_vehicle(self)
            .context("vehicle out of sight")?;
        let matches = |key| choice == row(target.vehicle.id, target.mount, key);
        if matches('e') {
            return self.inspect_vehicle();
        }
        let from_hold = matches('g');
        ensure!(
            target.vehicle.speed == 0 && (from_hold || matches('i') && target.ground_visible),
            "that pickup source is gone"
        );
        self.begin_vehicle_pickup(None, Some(target.dir), from_hold)
    }
}
