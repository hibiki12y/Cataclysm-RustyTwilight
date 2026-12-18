//! Optional side trip from the survival shelter. Only the first crossing
//! installs a generated world. Further visits resume the parked local map.

use super::*;

impl<'a> Mission<'a> {
    pub(super) fn link_sector(
        &mut self,
        maps: &MapLibrary,
        id: &str,
        options: Start<'_>,
    ) -> Result<()> {
        ensure!(
            id != "valley" && !id.is_empty() && !id.chars().any(char::is_control),
            "invalid sector id"
        );
        let seed = self.seed().context("missing valley seed")?;
        let data = self.world.map().catalog();
        let world = World::from_sector(maps.build_populated(data, id, seed)?, seed)?;
        let source = Self::from_local_world(
            world,
            id,
            seed,
            options.survivor.context("missing survivor")?,
            options.pickup,
            options.weapon_wear,
        )?
        .with_rules(Start {
            ranged: self.world.ranged_enabled(),
            combat: self.world.combat_enabled(),
            injury_start: self.injury_start.map(|_| InjuryStart::default()),
            ..Start::default()
        })?;
        self.sector = Some(std::sync::Arc::new(source));
        Ok(())
    }

    pub fn sector_id(&self) -> Option<&str> {
        Some(&self.sector.as_ref()?.encounter.as_ref()?.id)
    }

    pub fn in_sector(&self) -> bool {
        self.sector.is_some() && self.world.active_zone() != "valley"
    }

    pub fn sector_gate(&self) -> Option<Point> {
        let sector = self.sector.as_ref()?;
        if self.in_sector() {
            Some(sector.world.player())
        } else {
            self.valley.as_ref()?.region.landmark(Site::Shelter)
        }
    }

    /// The survivor arrives before enemies take their turns. The cost is
    /// converted once using the survivor's speed on the departure tile.
    pub fn travel(&mut self, enter: bool) -> Result<()> {
        ensure!(
            !self.phase.finished() && self.in_sector() != enter,
            "wrong direction for a sector crossing"
        );
        ensure!(
            self.sector_gate() == Some(self.world.player()),
            "stand on the sector gate to cross"
        );
        let sector = self.sector.as_ref().context("missing sector")?;
        let destination = if enter {
            sector
                .encounter
                .as_ref()
                .context("missing sector id")?
                .id
                .as_str()
        } else {
            "valley"
        };
        let source = (!self.world.visited_zones().any(|name| name == destination))
            .then(|| sector.world.clone());
        let before = self.world.elapsed_moves();
        let cost = self.world.elapsed_cost(MOVES_PER_TURN);
        self.world.enter_zone(destination, source)?;
        self.world.advance_time(cost)?;
        self.last = Some((Outcome::Moved, self.world.elapsed_moves() - before));
        self.update_valley();
        Ok(())
    }
}
