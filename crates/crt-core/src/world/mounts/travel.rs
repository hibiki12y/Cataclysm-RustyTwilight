//! A crossing moves the existing creature through the population
//! ledger. Its arrival slot is local, while its loot, history and original
//! assignment or spawn identity remain bound to its home map.
use super::{has_flag, Fingerprint, Point, World};
use crate::overmap::{RegionCoord, Vertical};
use anyhow::{ensure, Context, Result};

/// Missing movement ability for a native vertical departure.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MountStairBlock {
    Stairs,
    Ladder,
}

impl<'a> World<'a> {
    pub fn enable_native_mount_stairs(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_mount_fear_enabled()
                && !self.native_mount_stairs_enabled(),
            "mounted stairs require a new native campaign with mounted travel"
        );
        let mut hash = Fingerprint::new();
        for def in self
            .map
            .catalog()
            .monster_definitions()
            .filter(|d| d.animal_mount())
        {
            hash.record(&(
                &def.id,
                def.flags.contains("MOUNTABLE_STAIRS"),
                def.flags.contains("MOUNTABLE_LADDER"),
                def.flags.contains("FLIES"),
            ))?;
        }
        self.mounts.as_mut().expect("mounted travel").stairs = Some(hash.finish());
        Ok(())
    }

    pub fn native_mount_stairs_enabled(&self) -> bool {
        self.mounts.is_some_and(|m| m.stairs.is_some())
    }

    /// BN checks DIFFICULT_Z on the departure square in both directions.
    /// The opposite landing can be a different type of passage.
    pub fn mount_stair_block(&self, dir: Vertical) -> Option<MountStairBlock> {
        let m = self.ridden_animal()?;
        let cell = self.map.at(self.player)?;
        if !self.native_mount_stairs_enabled()
            || !dir.available(cell)
            || m.has_monster_flag("FLIES")
        {
            return None;
        }
        if has_flag(cell, "DIFFICULT_Z") {
            (!m.has_monster_flag("MOUNTABLE_LADDER")).then_some(MountStairBlock::Ladder)
        } else {
            (!m.has_monster_flag("MOUNTABLE_STAIRS")).then_some(MountStairBlock::Stairs)
        }
    }

    pub fn enable_mounted_travel(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.animal_care_enabled()
                && !self.mounted_travel_enabled()
                && self.lifecycle_enabled()
                && self.advanced_tactics_enabled(),
            "mounted travel requires a new campaign with creature migration"
        );
        self.mounts.as_mut().expect("animal care").travel = true;
        Ok(())
    }

    pub fn mounted_travel_enabled(&self) -> bool {
        self.mounts.is_some_and(|m| m.travel)
    }

    /// Called for a single step through a campaign's surface gate. The
    /// caller registers residents before paying the returned travel time.
    /// Any refused landing leaves both maps and their populations unchanged.
    pub fn ride_across_boundary(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
    ) -> Result<u32> {
        let source =
            RegionCoord::from_zone_id(self.active_zone()).context("not a surface region")?;
        let target = RegionCoord::from_zone_id(id).context("not a surface region")?;
        let map = destination
            .as_ref()
            .map(Self::map)
            .or_else(|| self.zone_map(id))
            .context("missing destination")?;
        ensure!(
            self.map.native.is_none()
                && map.native.is_none()
                && self.map.elevation() == 0
                && map.elevation() == 0
                && Self::surface_crossing((source, &self.map, self.player), (target, map, arrival)),
            "not a neighboring surface gate"
        );
        self.transfer_mount(id, destination, arrival)
    }

    /// The caller has matched a surface gate, saved BN border or native stair pair.
    pub(in crate::world) fn transfer_mount(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
    ) -> Result<u32> {
        self.transfer_mount_at(id, destination, arrival, None)
    }

    /// As [`World::transfer_mount`], optionally recording explicit passage
    /// endpoints for a ramp crossing.
    pub(in crate::world) fn transfer_mount_at(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
        gates: Option<(Point, Point)>,
    ) -> Result<u32> {
        let i = self.ridden_index().context("no ridden animal")?;
        let animal = &self.zombies[i];
        ensure!(
            self.mounted_travel_enabled()
                && animal.webbed() == 0
                && !self
                    .map
                    .assignment
                    .as_ref()
                    .is_some_and(|a| a.targets.contains(&animal.spawn_index)),
            "cannot leave with this animal"
        );
        self.validate_mount()?;
        let old = self.active_zone().to_owned();
        let map = destination
            .as_ref()
            .map(Self::map)
            .or_else(|| self.zone_map(id))
            .context("missing destination")?;
        let base = self.distance.cost(
            self.map
                .standing_cost(self.player)
                .context("blocked departure")?,
            map.standing_cost(arrival).context("blocked arrival")?,
            false,
        );
        let cost = self.elapsed_cost(self.movement_cost(base, false, false));
        let mut next = self.clone();
        let mut mount = next.zombies.remove(i);
        next.release_mount();
        let (from, gait) = (self.elevation(), next.move_gait());
        match gates {
            Some((from, to)) => next.place_crossing(id, destination, arrival, from, to)?,
            None => next.place_in_zone(id, destination, arrival)?,
        }
        let old_slot = mount.spawn_index;
        next.lifecycle
            .as_mut()
            .context("missing migration state")?
            .migrate(&old, id, &mut mount);
        let slot = mount.spawn_index;
        next.move_drop_state(&old, old_slot, id, slot);
        let place = next.zombies.partition_point(|m| m.spawn_index < slot);
        ensure!(
            !next
                .zombies
                .get(place)
                .is_some_and(|m| m.spawn_index == slot)
                && !next.zombies.iter().any(|m| m.position == arrival),
            "occupied arrival or animal slot"
        );
        mount.position = arrival;
        next.zombies.insert(place, mount);
        next.mounts.as_mut().expect("mounted travel").slot = Some(slot);
        ensure!(next.can_ride_to(arrival), "unsafe landing for the animal");
        next.validate_mount()?;
        let vertical = u32::from(self.map.elevation() != next.map.elevation());
        next.spend_mech_power(next.mech_step_cost() + vertical);
        next.enter_monster_web(place);
        // Only now is the animal attached again.
        next.moved_to(from, gait);
        *self = next;
        Ok(cost)
    }
}

#[cfg(test)]
mod tests;
