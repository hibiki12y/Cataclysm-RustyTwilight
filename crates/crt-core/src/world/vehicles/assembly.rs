//! A new chassis starts with BN's vehicle construction, then ordinary
//! installation takes over. Packed vehicles retain every mount and their id.
use super::fittings::permit;
use super::{Vehicle, VehiclePart, VehicleReport, World, MAX_VEHICLES, NO_PACKAGE};
use crate::{
    catalog::duration,
    crafting::{Component, RecipeCatalog},
    fingerprint::Fingerprint,
    Direction, ItemInstance, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

impl World<'_> {
    /// Keep new rules out of the fingerprint for pre-assembly campaigns.
    pub fn enable_vehicle_assembly(&mut self) -> Result<()> {
        let fleet = self.fleet.as_mut().context("vehicles disabled")?;
        ensure!(
            fleet.state.assembly.is_none() && self.elapsed_moves == 0,
            "assembly requires a new world"
        );
        let mut hash = Fingerprint::new();
        hash.record(&fleet.data.0.start)?;
        for (id, part) in fleet.data.parts() {
            let weight = self
                .map
                .catalog()
                .item_definition(&part.item)
                .map(|i| i.weight_mg);
            hash.record(&(id, part.folded_ml, weight))?;
        }
        fleet.state.assembly = Some(hash.finish());
        Ok(())
    }

    pub fn vehicle_assembly_enabled(&self) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.assembly.is_some())
    }

    /// Show only frame types for which there is a real, reachable object.
    /// Construction rechecks the full allocation at confirmation.
    pub fn initial_frames(&self) -> Vec<(&str, &str)> {
        let Some(fleet) = &self.fleet else {
            return vec![];
        };
        if !self.vehicle_assembly_enabled() || self.boarded_vehicle().is_some() {
            return vec![];
        }
        let nearby: std::collections::BTreeSet<_> = self
            .instances()
            .filter(|it| !it.equipped && self.usable_here(it.id, it.position))
            .map(|it| self.item_id(it.kind))
            .collect();
        fleet
            .data
            .parts()
            .iter()
            .filter(|(_, d)| {
                d.flags.contains("INITIAL_PART")
                    && d.location == "structure"
                    && nearby.contains(d.item.as_str())
            })
            .map(|(id, d)| (id.as_str(), d.item.as_str()))
            .collect()
    }

    pub fn build_vehicle(
        &mut self,
        origin: Point,
        part: &str,
        recipes: &RecipeCatalog,
        skills: &BTreeMap<String, u8>,
    ) -> Result<(u32, VehicleReport)> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        ensure!(
            self.vehicle_assembly_enabled()
                && self.boarded_vehicle().is_none()
                && fleet.state.vehicles.len() < MAX_VEHICLES,
            "cannot start a vehicle"
        );
        let cell = self.work_square(origin)?;
        ensure!(
            self.vacant(origin)
                && cell.furniture.is_none()
                && cell.terrain.flags.contains("FLAT")
                && self.items_at(origin).is_empty()
                && self.crop_at(origin).is_none(),
            "choose an empty, flat square"
        );
        let rule = fleet
            .data
            .0
            .start
            .as_ref()
            .context("missing vehicle construction")?;
        let d = fleet
            .data
            .parts()
            .get(part)
            .filter(|d| d.location == "structure" && d.flags.contains("INITIAL_PART"))
            .context("invalid initial frame")?;
        for pair in rule["required_skills"].as_array().into_iter().flatten() {
            let skill = pair[0].as_str().context("invalid construction skill")?;
            let level = pair[1].as_u64().context("invalid construction level")?;
            ensure!(
                u64::from(*skills.get(skill).unwrap_or(&0)) >= level,
                "requires {skill} {level}"
            );
        }
        let moves = u32::try_from(duration(&rule["time"]).context("invalid construction time")?)?
            .checked_mul(MOVES_PER_TURN)
            .filter(|&n| n > 0)
            .context("invalid construction duration")?;
        let mut req = recipes.resolve(rule)?;
        req.components.push(vec![Component {
            id: d.item.clone(),
            count: 1,
            recoverable: false,
        }]);
        let mut next = self.clone();
        next.consume_requirements(recipes, &req, 1)?;
        let id = fleet.state.vehicles.len() as u32 + 1;
        let zone = self.active_zone();
        let mut vehicle = Vehicle::new(id, "none", zone, origin, Direction::East);
        vehicle.rotation = super::MountRotation::of(self.wave());
        let mut vp = VehiclePart::new(part, [0, 0], d.durability);
        vp.part_id = super::PartCache(fleet.data.part_id(part));
        vehicle.parts.push(vp);
        next.fleet
            .as_mut()
            .expect("enabled")
            .state
            .vehicles
            .push(vehicle);
        let report = self.finish_assembly(next, moves)?;
        Ok((id, report))
    }

    pub fn folded_vehicles(&self) -> impl Iterator<Item = (&Vehicle, ItemInstance)> {
        self.fleet
            .iter()
            .flat_map(|f| &f.state.vehicles)
            .filter_map(|v| {
                let item = self.instance(v.folded_item?)?;
                (!item.equipped && item.position.map_or(true, |p| self.can_access_items(p)))
                    .then_some((v, item))
            })
    }

    pub(in crate::world) fn folded_dimensions(&self, item: u64) -> Option<(u64, u64)> {
        let fleet = self.fleet.as_ref()?;
        let vehicle = fleet
            .state
            .vehicles
            .iter()
            .find(|v| v.folded_item == Some(item))?;
        if let Some(id) = &vehicle.converts_to {
            let def = self.map.catalog().item_definition(id)?;
            return Some((def.weight_for(1), def.volume_ml.max(0) as u64));
        }
        let mut mass = 0u64;
        let mut volume = 0u64;
        for part in &vehicle.parts {
            let d = fleet.data.parts().get(&part.part)?;
            let def = self.map.catalog().item_definition(&d.item)?;
            // A used turret weighs what its gun holds now.
            mass = mass.saturating_add(match &part.systems.turret {
                Some(turret) => self.cargo_dimensions(turret.gun)?.0,
                None => def.weight_for(1),
            });
            volume = volume.saturating_add(d.folded_ml);
            if let Some(id) = &part.fuel {
                let fuel = self.map.catalog().item_definition(id)?;
                let each = super::generators::charges_per_item(id);
                mass = mass.saturating_add(
                    fuel.weight_for(1).saturating_mul(u64::from(part.charges)) / each,
                );
            }
        }
        Some((mass, volume.max(1)))
    }

    pub fn fold_vehicle(&mut self, id: u32) -> Result<VehicleReport> {
        ensure!(
            !self.conjured_vehicle(id),
            "a conjured vehicle cannot be folded"
        );
        let v = self.vehicle(id).context("unknown vehicle")?;
        ensure!(
            self.vehicle_assembly_enabled()
                && self.hp > 0
                && self.boarded_vehicle().is_none()
                && self.nearby(v)
                && !self.vehicle_has_cables(id)
                && !v.locked()
                && !v.engine_on
                && v.speed == 0
                && !v.shines()
                && v.cooling_parts.is_empty(),
            "park and leave the vehicle before folding"
        );
        permit!(
            !v.has_decks(),
            "여러 층으로 된 차량은 접을 수 없습니다.",
            "A vehicle with several decks cannot be folded."
        );
        let data = &self.fleet.as_ref().expect("fleet").data;
        let foldable = v
            .parts
            .iter()
            .all(|p| data.parts()[&p.part].flags.contains("FOLDABLE"));
        // BN folds a vehicle of one item back into it, whatever its parts.
        let converts = v.converts_to.clone().filter(|_| !foldable);
        ensure!(foldable || converts.is_some(), "all parts must be foldable");
        // BN puts the cargo on the ground at the survivor's feet.
        let spills = self.in_wave(crate::world::gates::VEH_WORKSHOP);
        let systems = self.systems();
        ensure!(
            systems.load(v, data) == 0,
            "switch off the vehicle before folding"
        );
        ensure!(
            self.racked_vehicles(id).is_empty(),
            "unload racked vehicles before folding"
        );
        (0..v.parts.len()).try_for_each(|part| systems.detach(v, part))?;
        ensure!(spills || v.cargo.is_empty(), "unload cargo before folding");
        let at = v
            .parts
            .iter()
            .filter_map(|p| v.position(p.offset))
            .find(|&p| self.can_drop_at(p))
            .context("no room for package")?;
        let v_zone = v.zone.clone();
        let mut next = self.clone();
        let kind = converts.as_deref().unwrap_or("generic_folded_vehicle");
        let item = next.place_single_by_id(at, kind)?;
        let packed = next.vehicle_mut(id);
        // A packed vehicle cannot be driven. Leave a disabled switch and its
        // remembered speed alone, but cancel any active target before saving.
        if self.cruise_pedal_target(id).is_some() {
            packed.clear_cruise();
        }
        let cargo = std::mem::take(&mut packed.cargo);
        packed.cargo_parts.clear();
        // A vehicle that became foldable by its parts is a plain package.
        packed.converts_to = converts.clone();
        next.drop_stored_items(&v_zone, next.player, cargo.into_iter());
        next.vehicle_mut(id).folded_item = Some(item);
        ensure!(
            next.folded_dimensions(item).is_some(),
            "missing physical vehicle definition"
        );
        let mut report = self.finish_assembly(next, 5 * MOVES_PER_TURN)?;
        report.produced.push(item);
        Ok(report)
    }

    pub fn unfold_vehicle(&mut self, id: u32, origin: Point) -> Result<VehicleReport> {
        ensure!(
            self.vehicle_assembly_enabled()
                && self.hp > 0
                && self.boarded_vehicle().is_none()
                && self.can_access_items(origin),
            "cannot unfold here"
        );
        let mut v = self.vehicle(id).context("unknown vehicle")?.clone();
        let item = v.folded_item.take().context("vehicle is not folded")?;
        if v.converts_to.is_some() {
            return Ok(self.unfold_item(item, origin)?.1);
        }
        v.origin = origin;
        v.zone = self.active_zone().to_owned();
        v.facing = Direction::East;
        ensure!(
            v.parts.iter().all(|p| v
                .position(p.offset)
                .is_some_and(|at| self.unfolding_room(&v, at))),
            "unfolding area blocked"
        );
        let mut next = self.clone();
        next.consume_package(item)?;
        *next.vehicle_mut(id) = v;
        self.finish_assembly(next, 5 * MOVES_PER_TURN)
    }

    /// A package that is destroyed takes its vehicle with it, as in BN, where
    /// the vehicle is data of the item. Vehicle ids are positions, so the
    /// record stays and belongs to no item.
    pub(in crate::world) fn forget_package(&mut self, item: u64) {
        let fleet = self.fleet.iter_mut().flat_map(|f| &mut f.state.vehicles);
        for v in fleet.filter(|v| v.folded_item == Some(item)) {
            v.folded_item = Some(NO_PACKAGE);
        }
    }

    pub(super) fn finish_assembly(&mut self, mut next: Self, moves: u32) -> Result<VehicleReport> {
        next.refresh_vehicle_sight();
        next.work(moves)?;
        let elapsed = next.elapsed_moves - self.elapsed_moves;
        *self = next;
        Ok(VehicleReport {
            elapsed,
            ..Default::default()
        })
    }
}
