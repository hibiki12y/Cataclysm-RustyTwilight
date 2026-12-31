//! Opening events are part of the world regenerated for a new character.
//! They must already be present in the initial state used to check a save.
use super::{sector_points, translated, World};
use crate::{
    catalog::status::FERAL_LUCIDITY,
    character::{MoraleGain, MoraleSubject, Profession, Scenario},
    overmap::{Overmap, Vertical, REGION_SIZE, SECTOR_SIZE},
    random::Random,
    world::{
        gates,
        items::{flammable_site, has_flag},
    },
    BodyPart, Direction, Dose, FieldKind, InjuryKind, Point,
};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    /// BN removes static spawns within five tiles, even behind a wall,
    /// and up to forty tiles along a clear movement line. This is map
    /// setup, so there is no death, loot or kill history. Preserve the
    /// spawn indices of the remaining population for checkpoint replay.
    pub fn clear_starting_monsters(&mut self, center: Point) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.map.at(center).is_some(),
            "invalid starting square"
        );
        let exposed = |from: Point| {
            let distance = match self.distance {
                crate::Distance::Circular => crate::world::survey::distance(from, center),
                crate::Distance::Square => from.x.abs_diff(center.x).max(from.y.abs_diff(center.y)),
            };
            if distance <= 5 {
                return true;
            }
            let mut last = from;
            distance <= 40
                && from.line_to(center).take_while(|&p| p != center).all(|p| {
                    let previous = std::mem::replace(&mut last, p);
                    self.map
                        .at(p)
                        .and_then(|cell| cell.move_cost())
                        .is_some_and(|cost| (1..=100).contains(&cost))
                        && !self.vehicle_obstacle(p)
                        && !self.vehicle_wall(previous, p)
                })
        };
        let removed = self
            .zombies
            .iter()
            .filter(|m| !m.starting_pet && !m.on_survivors_side() && exposed(m.position))
            .map(|m| m.spawn_index)
            .collect::<std::collections::BTreeSet<_>>();
        if !removed.is_empty() {
            self.zombies.retain(|m| !removed.contains(&m.spawn_index));
            let zone = self.active_zone().to_owned();
            for slot in removed {
                self.remove_drop_state(&zone, slot);
            }
            self.invalidate_visibility();
        }
        Ok(())
    }

    /// Apply the selected scenario once, after equipment, residents and
    /// disease rules are ready, before the player can spend any moves.
    pub fn apply_scenario_start(
        &mut self,
        scene: &Scenario,
        job: &Profession,
        seed: u64,
        landing: Option<Point>,
    ) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "scenario already in progress");
        let mut rng = Random(seed ^ 0x7363_656e_6172_696f);
        if self.in_wave(gates::SM_TRAIT_SYMPTOMS) && self.has_mutation("PROF_FERAL") {
            self.take_dose(Dose {
                id: FERAL_LUCIDITY,
                seconds: 3 * 86_400,
                ..Default::default()
            })?;
        }
        if scene.starting_resident(self.map.catalog()) && !self.on_practice_ground() {
            if self.scenario_origin().is_some() {
                self.start_scenario_resident(seed, landing)?;
            } else {
                self.starting_resident()?;
            }
        }
        if let Some(id) = scene.vehicle.as_ref().or(job.vehicle.as_ref()) {
            if self.scenario_origin().is_some() {
                self.plan_scenario_vehicle(id, job.flags.contains("VEH_GROUNDED"), seed)?;
            } else {
                self.starting_vehicle(id, seed)?;
            }
        }
        if scene.surround_groups.is_empty() && scene.surrounded(self.map.catalog()) {
            self.surround_start("GROUP_BLACK_ROAD", 70.0, &mut rng)?;
        }
        for (group, points) in &scene.surround_groups {
            self.surround_start(group, *points, &mut rng)?;
        }
        if scene.flags.contains("FIRE_START") {
            self.burn_start(&mut rng)?;
        }
        if scene.flags.contains("INFECTED") {
            ensure!(self.injuries.is_some(), "infection requires injuries");
            self.infect_wound(BodyPart::MAIN[rng.below(BodyPart::MAIN.len() as u64) as usize]);
        }
        if scene.flags.contains("BAD_DAY") {
            self.take_dose(Dose {
                id: "drunk",
                seconds: 270 * 60,
                ..Default::default()
            })?;
            // The opening mood belongs to the initial ledger. The public
            // action for adding morale requires a turn to have passed.
            let mood = MoraleGain {
                kind: "morale_feeling_bad",
                subject: MoraleSubject::None,
                bonus: -100,
                max: -100,
                lasts: 50 * 60,
                fades: 50 * 60,
                capped: false,
            };
            mood.check(self.map.catalog())?;
            self.training
                .as_mut()
                .context("missing starting skills")?
                .add_morale(&mood);
        }
        if scene.flags.contains("HELI_CRASH") {
            self.crash_injuries(&mut rng)?;
        }
        self.starting_pets(job, seed, landing)?;
        self.finish_start_observation()
    }

    /// Keep the landing clear on both floors, including one-way exits
    /// that have no stair flag on the surface.
    pub(in crate::world) fn companion_squares(
        &self,
        seed: u64,
        landing: Option<Point>,
        radius: u16,
    ) -> Vec<Point> {
        let mut rng = Random(seed ^ 0x7374_6172_7065_7473);
        let center = self.player;
        let mut squares = (center.y.saturating_sub(radius)
            ..=center.y.saturating_add(radius).min(self.map.height() - 1))
            .flat_map(|y| {
                (center.x.saturating_sub(radius)
                    ..=center.x.saturating_add(radius).min(self.map.width() - 1))
                    .map(move |x| Point { x, y })
            })
            .filter(|&p| {
                p != center
                    && Some(p) != landing
                    && !self.hostile_trap(p)
                    && self.fields_at(p).next().is_none()
                    && self.map.at(p).is_some_and(|cell| {
                        !Vertical::Up.available(cell)
                            && !Vertical::Down.available(cell)
                            && !has_flag(cell, "NO_FLOOR")
                            && !has_flag(cell, "LAVA")
                            && !has_flag(cell, "SHARP")
                    })
            })
            .map(|p| {
                (
                    p.x.abs_diff(center.x).max(p.y.abs_diff(center.y)),
                    rng.next(),
                    p,
                )
            })
            .collect::<Vec<_>>();
        squares.sort_unstable();
        squares.into_iter().map(|(_, _, p)| p).collect()
    }

    /// Keep the same source slots on a new game and when restoring the
    /// pristine surface. A multi-floor start moves these actors on arrival.
    fn starting_pets(&mut self, job: &Profession, seed: u64, landing: Option<Point>) -> Result<()> {
        if job.pets.is_empty() {
            return Ok(());
        }
        let data = self.map.catalog();
        let squares = self.companion_squares(seed, landing, 60);
        for pet in &job.pets {
            let Some(def) = data.monster_definition(&pet.name) else {
                continue;
            };
            if !data.spawn_enabled(crate::SpawnKind::Monster, &pet.name) {
                continue;
            }
            let positions = squares
                .iter()
                .copied()
                .filter(|&p| self.has_room_for(def, p))
                .take(usize::from(pet.amount))
                .collect::<Vec<_>>();
            for position in positions {
                let index = self.spawn_native_monster(position, &pet.name, false)?;
                self.zombies[index].starting_pet = true;
            }
        }
        Ok(())
    }

    /// Bring the team to the actual starting floor. Use the saved migration
    /// table for animals so species, drops and friendship are checked on load.
    pub fn bring_starting_companions(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.lifecycle_enabled(),
            "invalid starting floor"
        );
        self.bring_starting_followers(seed);
        let Some(surface) = self.zones.parked.get("valley") else {
            return Ok(());
        };
        let pets = surface
            .monsters
            .iter()
            .filter(|m| m.starting_pet)
            .filter_map(|m| Some((m.spawn_index, m.definition?)))
            .collect::<Vec<_>>();
        if pets.is_empty() {
            return Ok(());
        }
        let choices = self.companion_squares(seed, None, 60);
        for (slot, def) in pets {
            if let Some(&p) = choices.iter().find(|&&p| self.has_room_for(def, p)) {
                self.bring_monster_here("valley", slot, p);
            }
        }
        Ok(())
    }

    /// Look for clear ground near the start without displacing the
    /// character, a parked car or a building to make a prototype fit.
    fn starting_vehicle(&mut self, prototype: &str, seed: u64) -> Result<()> {
        if self.vehicle_prototype_name(prototype).is_none() {
            return Ok(());
        }
        let center = self.player;
        let mut candidates = Vec::new();
        for y in center.y.saturating_sub(24)..=center.y.saturating_add(24) {
            for x in center.x.saturating_sub(24)..=center.x.saturating_add(24) {
                let p = Point { x, y };
                let distance = x.abs_diff(center.x).max(y.abs_diff(center.y));
                if distance >= 4 && self.map.outdoors(p) && self.map.standing_cost(p).is_some() {
                    candidates.push((distance, p));
                }
            }
        }
        candidates.sort_unstable();
        for (_, p) in candidates {
            for facing in [Direction::East, Direction::South] {
                if let Ok(id) = self.spawn_vehicle(prototype, p, facing, 100) {
                    self.stock_vehicles(&[id], seed)?;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// BN rolls the population separately for the eight neighboring
    /// overmap tiles. Never spend that budget on the starting tile itself.
    fn surround_start(&mut self, group: &str, points: f32, rng: &mut Random) -> Result<()> {
        ensure!(
            points.is_finite() && (0.0..=4096.0).contains(&points),
            "invalid starting population"
        );
        let data = self.map.catalog();
        let center = Overmap::sector_of(self.player);
        let expected = f64::from(points) / 8.0;
        for sector in Direction::ALL
            .into_iter()
            .filter_map(|d| center.neighbor(d))
        {
            if sector.x >= REGION_SIZE || sector.y >= REGION_SIZE {
                continue;
            }
            let origin = Point {
                x: sector.x * SECTOR_SIZE,
                y: sector.y * SECTOR_SIZE,
            };
            let budget = (expected + rng.uniform()).floor() as u64;
            for spawn in data.groups.population(group, budget, rng)? {
                let Some(def) = data.monster_definition(&spawn.id) else {
                    continue;
                };
                if !data.spawn_enabled(crate::SpawnKind::Monster, &spawn.id) {
                    continue;
                }
                let mut open = sector_points()
                    .map(|p| translated(origin, p))
                    .filter(|&p| self.has_room_for(def, p))
                    .collect::<Vec<_>>();
                for _ in 0..open.len().min(spawn.count as usize) {
                    let p = open.swap_remove(rng.below(open.len() as u64) as usize);
                    self.spawn_monster(p, &spawn.id)?;
                }
            }
        }
        Ok(())
    }

    /// Older checkpoints regenerate the same scavenger before reading NPC state.
    fn starting_resident(&mut self) -> Result<()> {
        let template = "NPC_evac_shelter_survivor";
        if !self
            .map
            .catalog()
            .community_catalog()?
            .templates()
            .contains_key(template)
            || self.npcs().any(|npc| npc.template == template)
        {
            return Ok(());
        }
        let square = Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .find(|&p| {
                self.npc_square_free(p)
                    && !self.dangerous_trap(p)
                    && self.fields_at(p).next().is_none()
                    && self.map.at(p).is_some_and(|cell| {
                        !Vertical::Down.available(cell)
                            && !Vertical::Up.available(cell)
                            && !["NO_FLOOR", "SHARP", "LAVA"]
                                .iter()
                                .any(|f| has_flag(cell, f))
                    })
            });
        if let Some(p) = square {
            self.spawn_npc(template, p)?;
        }
        Ok(())
    }

    /// Three separate flammable interior tiles, outside a seven by seven
    /// safe square. Keep doors, the way out, and the survivor clear.
    fn burn_start(&mut self, rng: &mut Random) -> Result<()> {
        let center = self.player;
        let mut fuel = Vec::new();
        for y in center.y.saturating_sub(12)..=center.y.saturating_add(12) {
            for x in center.x.saturating_sub(12)..=center.x.saturating_add(12) {
                let p = Point { x, y };
                if x.abs_diff(center.x).max(y.abs_diff(center.y)) > 3
                    && self.map.at(p).is_some_and(|cell| {
                        !cell.terrain.flags.contains("DOOR")
                            && !cell.terrain.flags.contains("OPENCLOSE_INSIDE")
                            && flammable_site(cell)
                    })
                    && self.map.inside(p)
                {
                    fuel.push(p);
                }
            }
        }
        for _ in 0..fuel.len().min(3) {
            let p = fuel.swap_remove(rng.below(fuel.len() as u64) as usize);
            self.add_field(p, FieldKind::Fire, 3)?;
        }
        Ok(())
    }

    fn crash_injuries(&mut self, rng: &mut Random) -> Result<()> {
        let mut hurt = false;
        while !hurt {
            for part in BodyPart::MAIN.into_iter().filter(|p| !p.is_vital()) {
                let roll = rng.below(8);
                if roll < 5 {
                    let hp = self
                        .injuries()
                        .context("crash requires injuries")?
                        .part(part)
                        .max_hp;
                    let low = hp / 3;
                    let high = (u32::from(hp) * 2 / 3) as u16;
                    let damage = low + rng.below(u64::from(high - low) + 1) as u16;
                    if roll < 2 {
                        self.contact_bleed(part, 360);
                    }
                    self.receive_unshielded(part, damage, InjuryKind::Bash);
                    hurt = true;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec, Survivor, Wave, MOVES_PER_TURN};

    /// With a transparent but impassable pane, the close spawn still
    /// disappears while a creature six squares behind the pane stays.
    /// The open approach includes tile forty and excludes tile forty-one.
    #[test]
    fn starting_monsters_need_a_clear_movement_line_beyond_five_tiles() -> Result<()> {
        let data = data();
        let center = Point { x: 8, y: 0 };
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [format!(".....W{}", ".".repeat(46))],
            "fill_ter": "t_floor",
            "terrain": {"W":"t_window"}
        }))?;
        let mut world = World::new(spec.build(data)?, center)?;
        for x in [3, 2, 48, 49] {
            world.spawn_monster(Point { x, y: 0 }, "mon_zombie")?;
        }
        world.clear_starting_monsters(center)?;
        assert_eq!(
            world
                .monsters()
                .iter()
                .map(|m| (m.spawn_index(), m.position.x))
                .collect::<Vec<_>>(),
            [(1, 2), (3, 49)]
        );
        assert_eq!(world.elapsed_moves(), 0);
        assert!(world.instances().next().is_none());
        Ok(())
    }

    /// A feral survivor gets three days without trait symptoms. Keep the
    /// scenario fixed and vary the trait and rules, then check the last
    /// active second and the first second after the timer runs out.
    #[test]
    fn feral_lucidity_belongs_to_the_starting_trait() {
        let data = data();
        let characters = data.character_catalog().unwrap();
        let scene = &characters.scenarios["player_feral"];
        let job = &characters.professions["prof_feral_unemployed"];
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["..."], "fill_ter": "t_floor"
        }))
        .unwrap();
        let start = |wave, traits: &[&str]| {
            let mut world = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            world.enable_wave(wave).unwrap();
            world.set_survivor(Survivor::new(data)).unwrap();
            world.enable_mutations(traits).unwrap();
            world.enable_injuries().unwrap();
            world.enable_needs().unwrap();
            world.enable_disease_progression().unwrap();
            world.enable_parasites().unwrap();
            world.apply_scenario_start(scene, job, 42, None).unwrap();
            world
        };
        let traits = &["PROF_FERAL", "SCHIZOPHRENIC"];
        let feral = start(Wave::CURRENT, traits);
        let effect = feral
            .native_modifiers()
            .find(|m| m.id == FERAL_LUCIDITY)
            .unwrap();
        let duration = 259_200;
        assert_eq!((effect.part, effect.intensity), ("num_bp", 4));
        assert_eq!(effect.remaining_moves, duration * u64::from(MOVES_PER_TURN));
        assert!(feral.native_modifier_active_at(FERAL_LUCIDITY, duration));
        assert!(!feral.native_modifier_active_at(FERAL_LUCIDITY, duration + 1));
        assert!(!start(Wave::CURRENT, &["SCHIZOPHRENIC"]).native_modifier_active(FERAL_LUCIDITY));
        let old = start(Wave::of_release("0.209.0").unwrap(), traits);
        assert!(!old.native_modifier_active(FERAL_LUCIDITY));
    }
}
