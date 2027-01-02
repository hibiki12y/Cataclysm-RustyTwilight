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
            game_option: self.craft_game_option(),
        }
    }

    /// World option `CRAFTING_SPEED_MULT`: `9999.0` for `0` (instant),
    /// otherwise `100.0 / setting`. Gated on `ITEMS_CRAFTING_SPEED_MULT` so
    /// saves from earlier waves replay with their original duration.
    fn craft_game_option(&self) -> f32 {
        if !self.in_wave(crate::world::gates::ITEMS_CRAFTING_SPEED_MULT) {
            return 1.;
        }
        match self.world_options().crafting {
            0 => 9999.,
            percent => 100. / f32::from(percent),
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

    fn speed_catalog(tag: &str, extra: &[serde_json::Value]) -> crate::Catalog {
        let mut rows = vec![
            serde_json::json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]}),
            serde_json::json!({"type":"terrain","id":"t_cellar","name":"cellar","symbol":".","move_cost":2,"roof":"t_floor","flags":["TRANSPARENT","FLAT"]}),
            serde_json::json!({"type":"furniture","id":"f_table","name":"table","symbol":"T","move_cost_mod":2,"flags":["TRANSPARENT"],
                "workbench":{"multiplier":1.25,"mass":"200 kg","volume":"75L"}}),
            serde_json::json!({"type":"GENERIC","id":"plank","weight":"1 g","volume":"1 ml"}),
            serde_json::json!({"type":"GENERIC","id":"box","weight":"1 g","volume":"1 ml"}),
            serde_json::json!({"type":"recipe","result":"box","id_suffix":"easy","time":"1 m","skill_used":"fabrication",
                "components":[[["plank",1]]]}),
            serde_json::json!({"type":"recipe","result":"box","id_suffix":"long","time":"90 m","skill_used":"fabrication",
                "components":[[["plank",1]]]}),
            serde_json::json!({"type":"recipe","result":"box","id_suffix":"fine","time":"1 m","skill_used":"fabrication","difficulty":3,
                "flags":["BLIND_IMPOSSIBLE"],"components":[[["plank",1]]]}),
        ];
        rows.extend(extra.iter().cloned());
        let dir = std::env::temp_dir().join(format!("crt-craftspd-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("speed.json");
        std::fs::write(&file, serde_json::Value::Array(rows).to_string()).unwrap();
        let data = crate::Catalog::load_for_mission(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        data
    }

    fn speed_world<'a>(
        data: &'a crate::Catalog,
        wave: crate::Wave,
        floor: &str,
        hour: u8,
        table: bool,
    ) -> World<'a> {
        let mut spec = serde_json::json!({"rows":[".T.."],"fill_ter":floor});
        if table {
            spec["furniture"] = serde_json::json!({"T": "f_table"});
        } else {
            spec["terrain"] = serde_json::json!({"T": floor});
        }
        let spec: crate::MapSpec = serde_json::from_value(spec).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        let mut profile = crate::character::CharacterProfile::valley(crate::Survivor::new(data), 0);
        profile.skills.insert("fabrication".into(), 3);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_senses(crate::Calendar::new(0, hour, 30).unwrap())
            .unwrap();
        w.enable_wave(wave).unwrap();
        w.place_item_by_id(Point { x: 1, y: 0 }, "plank", 10)
            .unwrap();
        w
    }

    /// What: `CRAFTING_SPEED_MULT` scales Wave 2+ `craft_speed`, `craft_availability`,
    /// `craft_preview`, and actual `craft` duration across `0`, `50`, `100`, `200`, and `1000`.
    /// Why: Wave 2+ crafting previously ignored `World::world_options().crafting` (#662).
    /// How: configure each setting on a Wave::CURRENT world and compare rate, preview,
    /// availability, and completed elapsed moves, including a 90m craft at `0` with and without a bench.
    #[test]
    fn crafting_speed_mult_scales_wave2_speed_preview_availability_and_work() {
        let data = speed_catalog("scale", &[]);
        let recipes = data.recipe_catalog().unwrap();
        for (setting, expected_opt, expected_rate, expected_moves) in [
            (0_u16, 9999.0_f32, 99_990_000_u32, 1_u32),
            (50, 2.0, 20_000, 3_000),
            (100, 1.0, 10_000, 6_000),
            (200, 0.5, 5_000, 12_000),
            (1000, 0.1, 1_000, 60_000),
        ] {
            let mut w = speed_world(&data, crate::Wave::CURRENT, "t_floor", 12, false);
            w.set_world_setting(crate::WorldSetting::Crafting, setting)
                .unwrap();
            let speed = w.craft_speed(recipes, "box_easy", 1).unwrap();
            assert!(
                (speed.game_option - expected_opt).abs() < 1e-5,
                "setting={setting}"
            );
            assert_eq!(speed.rate(), expected_rate, "setting={setting}");
            assert_eq!(speed.time(6_000), expected_moves, "setting={setting}");
            let avail = w.craft_availability(recipes, "box_easy", 1).unwrap();
            assert_eq!(avail.moves, expected_moves, "setting={setting}");
            let preview = w.craft_preview(recipes, "box_easy", 1).unwrap();
            assert_eq!(preview.moves, expected_moves, "setting={setting}");
            let report = w.craft(recipes, "box_easy", 1).unwrap();
            assert!(report.completed, "setting={setting}");
            assert_eq!(report.moves, expected_moves, "setting={setting}");
            assert_eq!(
                w.elapsed_moves(),
                u64::from(expected_moves),
                "setting={setting}"
            );
        }

        // At CRAFTING_SPEED_MULT=0 (9999x), a 90m (540_000 move) recipe matches Wave 1
        // craft_time(540_000) == 55 moves in hands, and scales further on a 1.25x workbench.
        let mut bare = speed_world(&data, crate::Wave::CURRENT, "t_floor", 12, false);
        bare.set_world_setting(crate::WorldSetting::Crafting, 0)
            .unwrap();
        assert_eq!(bare.craft_time(540_000), 55);
        let report = bare.craft(recipes, "box_long", 1).unwrap();
        assert_eq!((report.moves, report.completed), (55, true));

        let mut bench = speed_world(&data, crate::Wave::CURRENT, "t_floor", 12, true);
        bench
            .set_world_setting(crate::WorldSetting::Crafting, 0)
            .unwrap();
        let speed = bench.craft_speed(recipes, "box_long", 1).unwrap();
        assert_eq!(speed.rate(), 124_987_500);
        let report = bench.craft(recipes, "box_long", 1).unwrap();
        assert_eq!((report.moves, report.completed), (44, true));
    }

    /// What: startup `CRAFTING_SPEED_MULT` applies in Wave::CURRENT, mid-craft changes
    /// round-trip across snapshots (including `worked > total` at slow speeds), and
    /// pre-gate `0.284.0` worlds keep their original Wave 2 duration for replay stability.
    /// Why: new campaigns read `CRAFTING_SPEED_MULT` via `NativeOptions::of_new_world`,
    /// players may change `WorldSetting::Crafting` mid-craft, and older saves must replay identically.
    /// How: test an `EXTERNAL_OPTION` catalog on `Wave::CURRENT` vs `0.284.0`, and pause/save/resume
    /// a craft while switching `CRAFTING_SPEED_MULT` from `1000` to `50`.
    #[test]
    fn crafting_speed_mult_from_world_options_mid_craft_change_and_pre_gate() {
        let startup = speed_catalog(
            "startup",
            &[serde_json::json!({
                "type":"EXTERNAL_OPTION",
                "name":"CRAFTING_SPEED_MULT",
                "stype":"int",
                "value":50
            })],
        );
        let recipes = startup.recipe_catalog().unwrap();

        let mut cur = speed_world(&startup, crate::Wave::CURRENT, "t_floor", 12, false);
        assert_eq!(
            cur.craft_speed(recipes, "box_easy", 1).unwrap().rate(),
            20_000
        );
        let report = cur.craft(recipes, "box_easy", 1).unwrap();
        assert_eq!((report.moves, report.completed), (3_000, true));

        let pre_wave = crate::Wave::of_release("0.284.0").unwrap();
        let mut old = speed_world(&startup, pre_wave, "t_floor", 12, false);
        assert_eq!(
            old.craft_speed(recipes, "box_easy", 1).unwrap().rate(),
            10_000
        );
        let report = old.craft(recipes, "box_easy", 1).unwrap();
        assert_eq!((report.moves, report.completed), (6_000, true));

        // Pause at CRAFTING_SPEED_MULT=1000 after 10_000 moves (> 6_000 base), reload,
        // switch to 50 (2x speed), and complete the remaining 5_000 nominal moves in 2_500 moves.
        let mut w = speed_world(&startup, crate::Wave::CURRENT, "t_floor", 12, false);
        w.set_world_setting(crate::WorldSetting::Crafting, 1000)
            .unwrap();
        let first = w.craft_for(recipes, "box_easy", 1, 10_000).unwrap();
        assert_eq!((first.moves, first.completed), (10_000, false));
        let job = w.current_craft().unwrap().clone();
        assert_eq!(job.worked, 10_000);
        assert_eq!(w.craft_remaining(&job), 50_000);

        let snap = w.snapshot().unwrap();
        let mut resumed = speed_world(&startup, crate::Wave::CURRENT, "t_floor", 12, false);
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(
            resumed.craft_remaining(resumed.current_craft().unwrap()),
            50_000
        );
        resumed
            .set_world_setting(crate::WorldSetting::Crafting, 50)
            .unwrap();
        assert_eq!(
            resumed.craft_remaining(resumed.current_craft().unwrap()),
            2_500
        );
        let rest = resumed.craft(recipes, "box_easy", 1).unwrap();
        assert_eq!((rest.moves, rest.completed), (2_500, true));
        assert_eq!(resumed.elapsed_moves(), 12_500);
    }

    /// What: `CRAFTING_SPEED_MULT` respects BN's stop conditions (`Dark`, `Morale`):
    /// instant (`0`) never bypasses darkness, slow (`1000`) alone does not stop normal morale,
    /// and slow (`1000`) combined with `morale <= 0.33` triggers `CraftStop::Morale`.
    /// Why: matches BN `crafting_speed_multiplier` (`src/crafting.cpp`).
    /// How: test dark cellar at `0`, `-55` morale at `100` vs `1000`, and `-100` morale at `0`.
    #[test]
    fn crafting_speed_mult_preserves_bn_stop_thresholds() {
        let data = speed_catalog("stops", &[]);
        let recipes = data.recipe_catalog().unwrap();

        let mut dark = speed_world(&data, crate::Wave::CURRENT, "t_cellar", 0, false);
        dark.set_world_setting(crate::WorldSetting::Crafting, 0)
            .unwrap();
        assert_eq!(
            dark.craft_speed(recipes, "box_fine", 1).unwrap().stop(),
            Some(crate::crafting::CraftStop::Dark)
        );
        assert_eq!(
            dark.craft(recipes, "box_fine", 1).unwrap_err().to_string(),
            "too dark to craft"
        );

        let mut sad = speed_world(&data, crate::Wave::CURRENT, "t_floor", 12, false);
        sad.adjust_morale(-55);
        // At default 100%, morale_speed = 1/3.2 = 0.3125 (<= 0.33) and ability = 0.3125 (> 0.2).
        assert_eq!(
            sad.craft_speed(recipes, "box_fine", 1).unwrap().stop(),
            None
        );
        // At CRAFTING_SPEED_MULT=1000 (0.1x), ability = 0.03125 <= 0.2 with morale <= 0.33 -> Morale stop.
        sad.set_world_setting(crate::WorldSetting::Crafting, 1000)
            .unwrap();
        assert_eq!(
            sad.craft_speed(recipes, "box_fine", 1).unwrap().stop(),
            Some(crate::crafting::CraftStop::Morale)
        );
        assert_eq!(
            sad.craft(recipes, "box_fine", 1).unwrap_err().to_string(),
            "morale is too low to craft"
        );

        // Hard morale floor (<= 0.2) still stops even at instant CRAFTING_SPEED_MULT=0.
        let mut despair = speed_world(&data, crate::Wave::CURRENT, "t_floor", 12, false);
        despair.adjust_morale(-100);
        despair
            .set_world_setting(crate::WorldSetting::Crafting, 0)
            .unwrap();
        assert_eq!(
            despair.craft_speed(recipes, "box_fine", 1).unwrap().stop(),
            Some(crate::crafting::CraftStop::Morale)
        );
    }
}
