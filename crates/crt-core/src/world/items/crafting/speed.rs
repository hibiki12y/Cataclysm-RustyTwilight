//! Crafting speed from light, workplace, morale, mutations and the state of
//! the survivor. BN reads all of them again on every turn of the work.
//!
//! Two factors of BN are missing: fast tools (crafting_tools_speed_multiplier
//! with `crafting_speed_modifier` and `crafting_speed_bonus_per_level`) and
//! companions who assist.
use super::World;
use crate::{
    catalog::Mutation,
    crafting::{Component, CraftSpeed, Recipe, RecipeCatalog, WorkPlace},
    Direction, Point,
};

/// Total mass and volume of the unfinished object.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bulk {
    mass_mg: u64,
    volume_ml: u64,
}

/// LIGHT_AMBIENT_LIT and character_funcs::FINE_VISION_THRESHOLD.
const LIT: f32 = 10.;
/// LIGHT_AMBIENT_MINIMAL and LIGHT_AMBIENT_LOW, which are the darkest night
/// under the open sky and an unlit room.
const NIGHT: f32 = 3.7;
const UNLIT: f32 = 3.5;
const FINE_VISION: f32 = 4.;

/// How a flag of the recipe scales darkness: the lack of skill that blocks
/// the work in full darkness, the loss of speed there, and the lack of skill
/// that costs all speed.
fn blindness(recipe: &Recipe) -> [f32; 3] {
    for (flag, scale) in [
        ("BLIND_IMPOSSIBLE", [1000., 1., 5.]),
        ("BLIND_NEARLY_IMPOSSIBLE", [3., 0.75, 10.]),
        ("BLIND_HARD", [6., 0.6, 14.]),
        ("BLIND_EASY", [20., 0.25, 27.]),
    ] {
        if recipe.flags.contains(flag) {
            return scale;
        }
    }
    [12., 0.4, 20.]
}

/// lighting_crafting_speed_multiplier for a fine_detail_vision_mod.
fn light_speed(recipe: &Recipe, vision: f32, deficit: u8) -> f32 {
    if recipe.flags.contains("BLIND_NO_EFFECT") || vision <= FINE_VISION {
        return 1.;
    }
    let darkness = (vision - FINE_VISION) / 7.;
    let deficit = f32::from(deficit);
    let [block, base, scale] = blindness(recipe);
    if recipe.flags.contains("BLIND_IMPOSSIBLE") && darkness >= 0.5 || deficit >= darkness * block {
        return 0.;
    }
    let speed = 1. - darkness * (base + deficit / scale);
    if speed <= 0. {
        0.
    } else {
        speed.max(0.05)
    }
}

/// morale_crafting_speed_multiplier. A hard job is more frustrating, even
/// for a skilled hand. `skills` pairs each needed level with the own level.
fn morale_speed(morale: i16, skills: impl Iterator<Item = (u8, u8)>) -> f32 {
    if morale >= 0 {
        return 1.;
    }
    let strain: f32 = skills
        .map(|(needed, own)| (2. * f32::from(needed) / f32::from(own.max(1))).max(1.))
        .product();
    1. / (1. + strain * f32::from(morale) / -50.)
}

impl World<'_> {
    /// The speed of this recipe at the present place. `None` before wave 2.
    /// Without the ingredients the first alternatives give the weight.
    pub fn craft_speed(&self, recipes: &RecipeCatalog, id: &str, batch: u16) -> Option<CraftSpeed> {
        if !self.in_wave(2) {
            return None;
        }
        let recipe = recipes.get(id)?;
        let held = self
            .items
            .unfinished
            .as_ref()
            .filter(|_| self.current_craft().is_some_and(|job| job.recipe == id));
        let bulk = if let Some(work) = held {
            self.bulk(work.parts().map(|p| (p.kind.as_str(), p.count)))
        } else if let Ok(usage) = self.check_requirements(recipes, &recipe.requirements, batch) {
            self.bulk(usage.components.iter().map(|u| (u.kind.as_str(), u.count)))
        } else {
            let first = |group: &'_ Vec<Component>| {
                let choice = group.first()?;
                let count = choice.count.unsigned_abs() * u32::from(batch);
                Some((choice.id.clone(), count))
            };
            let parts: Vec<_> = recipe
                .requirements
                .components
                .iter()
                .filter_map(first)
                .collect();
            self.bulk(parts.iter().map(|(kind, n)| (kind.as_str(), *n)))
        };
        Some(self.speed_of_work(recipe, bulk))
    }

    pub(super) fn bulk<'p>(&self, parts: impl Iterator<Item = (&'p str, u32)>) -> Bulk {
        let data = self.map().catalog();
        let mut bulk = Bulk::default();
        for (kind, count) in parts {
            let Some(def) = data.item_definition(kind) else {
                continue;
            };
            let (charges, copies) = if def.count_by_charges {
                (u16::try_from(count).unwrap_or(u16::MAX), 1)
            } else {
                (def.default_charges.max(1), u64::from(count))
            };
            let add = |sum: u64, one: u64| sum.saturating_add(one.saturating_mul(copies));
            bulk.mass_mg = add(bulk.mass_mg, def.weight_for(charges));
            bulk.volume_ml = add(bulk.volume_ml, def.volume_for(charges));
        }
        bulk
    }

    pub(super) fn speed_of_work(&self, recipe: &Recipe, bulk: Bulk) -> CraftSpeed {
        let (place, bench) = self.workplace(bulk);
        CraftSpeed {
            light: light_speed(recipe, self.fine_vision(), self.skill_deficit(recipe)),
            place,
            bench,
            morale: morale_speed(
                self.training().map_or(0, |t| t.effective_morale()),
                self.craft_levels(recipe),
            ),
            traits: self.craft_traits(),
            body: self.speed() as f32 / 100.,
        }
    }

    /// The needed and the own level of each skill of the recipe.
    fn craft_levels<'r>(&'r self, recipe: &'r Recipe) -> impl Iterator<Item = (u8, u8)> + 'r {
        let own = |id: &str| self.skill(id);
        let primary = recipe.skill_used.as_deref();
        std::iter::once((recipe.difficulty, primary.map_or(0, own))).chain(
            recipe
                .required_skills
                .iter()
                .map(move |(id, &needed)| (needed, own(id))),
        )
    }

    /// The worst lack of skill, or zero for a survivor who can do it all.
    fn skill_deficit(&self, recipe: &Recipe) -> u8 {
        self.craft_levels(recipe)
            .map(|(needed, own)| needed.saturating_sub(own))
            .max()
            .unwrap_or(0)
    }

    fn craft_traits(&self) -> f32 {
        self.craft_mutations()
            .map(|m| m.traits.values.crafting_speed_modifier)
            .product::<f32>()
    }

    /// Ordinary mutations and those of an RPG class, each once.
    pub(super) fn craft_mutations(&self) -> impl Iterator<Item = &Mutation> {
        #[cfg(feature = "lua")]
        let (all, extra) = (!self.rpg_traits_enabled(), Some(self.rpg_mutations()));
        #[cfg(not(feature = "lua"))]
        let (all, extra) = (true, None::<std::iter::Empty<&Mutation>>);
        all.then(|| self.mutations())
            .into_iter()
            .flatten()
            .chain(extra.into_iter().flatten())
    }

    /// character_funcs::can_see_fine_details for the survivor's own square.
    pub fn can_see_fine_details(&self) -> bool {
        self.fine_vision() <= FINE_VISION
    }

    /// The step of `get_light_level` in the sidebar, from one for bright to
    /// five for very dark. It tells how well the survivor sees fine work, so
    /// night vision and an own lamp count.
    pub fn light_step(&self) -> u8 {
        self.fine_vision().ceil().clamp(1., 5.) as u8
    }

    /// character_funcs::fine_detail_vision_mod: one is perfect, eleven is
    /// blind, and work slows down above four.
    pub(in crate::world) fn fine_vision(&self) -> f32 {
        let sight = self.sight();
        // Slime people have enough eyes around the bile.
        let blind = if self.has_mutation("PER_SLIME_OK") {
            self.eyes_fail()
        } else {
            sight.blinded
        };
        if blind || self.bionic_active("bio_blindfold") {
            return 11.;
        }
        let own = LIT - f32::from(sight.own) - 2.;
        let least = if self.sheltered(self.player) {
            UNLIT
        } else {
            NIGHT
        };
        let light = f32::from(self.light_at(self.player)).max(least);
        let ambient = LIT - light - sight.night / 2. + 1.;
        own.max(1.).min(ambient.max(1.))
    }

    /// find_best_bench. The own square counts with its real load, every
    /// other bench in reach with its bare multiplier.
    fn workplace(&self, bulk: Bulk) -> (WorkPlace, f32) {
        let benches = self.map().catalog().benches();
        let loaded = |bench: &crate::catalog::Workbench| bench.speed(bulk.mass_mg, bulk.volume_ml);
        let mut best = (WorkPlace::Ground, loaded(&benches.ground));
        let hands = loaded(&benches.hands);
        if hands > best.1 && self.can_hold(bulk.mass_mg) {
            best = (WorkPlace::Hands, hands);
        }
        for bench in self.benches_at(self.player) {
            let speed = loaded(bench);
            if speed > best.1 {
                best = (WorkPlace::Bench, speed);
            }
        }
        let mut other = None;
        let mut limit = best.1;
        for p in Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
        {
            for bench in self.benches_at(p) {
                if bench.multiplier > limit {
                    limit = bench.multiplier;
                    other = Some(bench);
                }
            }
        }
        other.map_or(best, |bench| (WorkPlace::Bench, loaded(bench)))
    }

    /// BN's `find_best_bench` of a timed activity: the best of the ground, the
    /// hands and each bench in reach, all with the real load.
    pub(in crate::world) fn best_bench(&self, mass_mg: u64, volume_ml: u64) -> f32 {
        let benches = self.map().catalog().benches();
        std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .flat_map(|p| self.benches_at(p))
            .chain([&benches.ground, &benches.hands])
            .map(|bench| bench.speed(mass_mg, volume_ml))
            .fold(0., f32::max)
    }

    fn benches_at(&self, p: Point) -> impl Iterator<Item = &crate::catalog::Workbench> + '_ {
        let benches = self.map().catalog().benches();
        let furniture = self
            .map()
            .at(p)
            .and_then(|cell| benches.furniture(&cell.furniture?.id));
        let part = self
            .vehicle_at(p)
            .filter(|_| self.vehicle_mount_flag(p, "WORKBENCH"))
            .and_then(|v| {
                v.parts
                    .iter()
                    .filter(|part| part.hp > 0 && v.position(part.offset) == Some(p))
                    .find_map(|part| benches.part(&part.part))
            });
        furniture.into_iter().chain(part)
    }

    /// Whether the hands can carry the unfinished object while they work.
    fn can_hold(&self, mass_mg: u64) -> bool {
        let strength = self.survivor().map_or(8, |s| s.strength);
        let two_hands = mass_mg / 113_000 > u64::from(strength) * 4;
        self.load().capacity_mg >= mass_mg && !(two_hands && self.hands_restricted())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(flags: &[&str]) -> Recipe {
        let rows = serde_json::json!([
            {"type":"GENERIC","id":"thing","name":"thing"},
            {"type":"recipe","result":"thing","time":"1 m","flags":flags,"components":[]}
        ]);
        let catalog = RecipeCatalog::from_json(&rows.to_string()).unwrap();
        catalog.get("thing").unwrap().clone()
    }

    /// Compare all five kinds of recipe with values worked out by hand from
    /// lighting_crafting_speed_multiplier. Vision 4 is still perfect, 7.5 is
    /// half dark and 11 is blind.
    #[test]
    fn darkness_slows_or_blocks_each_kind_of_recipe() {
        for (flag, vision, deficit, expected) in [
            ("", 4., 9, 1.),
            ("", 7.5, 0, 0.8),
            ("", 11., 0, 0.6),
            ("", 11., 2, 0.5),
            ("", 11., 11, 0.05),
            ("", 11., 12, 0.),
            ("", 7.5, 6, 0.),
            ("BLIND_EASY", 11., 0, 0.75),
            ("BLIND_EASY", 11., 20, 0.),
            ("BLIND_HARD", 11., 0, 0.4),
            ("BLIND_HARD", 11., 6, 0.),
            ("BLIND_NEARLY_IMPOSSIBLE", 11., 0, 0.25),
            ("BLIND_NEARLY_IMPOSSIBLE", 11., 3, 0.),
            ("BLIND_IMPOSSIBLE", 7.4, 0, 1. - 3.4 / 7.),
            ("BLIND_IMPOSSIBLE", 7.5, 0, 0.),
            ("BLIND_NO_EFFECT", 11., 9, 1.),
        ] {
            let speed = light_speed(&recipe(&[flag]), vision, deficit);
            assert!(
                (speed - expected).abs() < 1e-5,
                "{flag} {vision} {deficit}: {speed}"
            );
        }
    }

    /// Bad morale halves the speed at -50 for work far below the own skill.
    /// Work at the own level doubles the effect, once for each skill.
    #[test]
    fn hard_work_makes_bad_morale_worse() {
        for (morale, skills, expected) in [
            (10, vec![(9, 0)], 1.),
            (0, vec![(9, 0)], 1.),
            (-50, vec![(1, 4)], 0.5),
            (-50, vec![(4, 4)], 1. / 3.),
            (-50, vec![(4, 4), (2, 2)], 0.2),
            (-25, vec![(3, 0)], 0.25),
        ] {
            let speed = morale_speed(morale, skills.iter().copied());
            assert!(
                (speed - expected).abs() < 1e-5,
                "{morale} {skills:?}: {speed}"
            );
        }
    }
}
