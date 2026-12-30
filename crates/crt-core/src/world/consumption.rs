//! One serving of food or medicine: where its numbers come from, what refuses
//! it and what it does. Each list is a table, and a package adds a row with its
//! own gate. The rules of released campaigns are the first rows, without a gate.

mod alcohol;
mod diet;
mod drugs;
pub(super) mod history;
pub(in crate::world) mod marloss;
mod meal;
mod remedies;
mod smoking;
mod stimulant;

pub use diet::{MealRefusal, MealWarning, Taste};
pub use drugs::{DoseDenial, DoseNote, DosePreview};
pub use marloss::MarlossNote;
pub use meal::MealPreview;
pub(in crate::world) use smoking::Smoke;
pub(in crate::world) use stimulant::{stamina_gain, BLACKOUT, FATIGUE, NAUSEA, SHAKES, SPASM};

use super::{gates, Item, Outcome, World};
use crate::{FoodStats, Freshness, Medicine, Needs};

/// The serving that the checks and effects see. The item is still in the world
/// for checks and for `Effect::attempt`, later it can be gone.
#[derive(Clone, Copy)]
pub(in crate::world) struct Serving {
    /// None for milk straight from the animal.
    #[allow(dead_code)] // For the rows of later packages.
    pub item: Option<u64>,
    pub kind: Item,
    pub stats: FoodStats,
    pub freshness: Freshness,
    #[allow(dead_code)] // For the rows of later packages.
    pub age_seconds: u64,
    pub poison: u8,
    pub marks: super::items::Marks,
}

impl Serving {
    pub(in crate::world) fn fresh(kind: Item, stats: FoodStats, poison: u8) -> Self {
        Self {
            item: None,
            kind,
            stats,
            freshness: Freshness::Fresh,
            age_seconds: 0,
            poison,
            marks: Default::default(),
        }
    }
}

/// Numbers for one serving of an item type. The flag is true for the survivor.
struct Source {
    gate: Option<u16>,
    stats: fn(&World, Item, bool) -> Option<FoodStats>,
}

/// A refusal before anything is spent. It draws no random number.
struct Check {
    gate: Option<u16>,
    ask: fn(&World, &Serving) -> Option<Outcome>,
}

type Attempt = fn(&mut World, &Serving) -> Result<(), Outcome>;

struct Effect {
    gate: Option<u16>,
    /// BN's use action, before the portion is taken. It can still refuse: then
    /// nothing is eaten, and what the row itself spent stays spent.
    attempt: Option<Attempt>,
    apply: fn(&mut World, &Serving),
    /// The certain part only, for the view before eating.
    preview: Option<fn(&World, &Serving, &mut Needs)>,
    /// Change the cost in BN moves, in table order. It starts at 250.
    moves: Option<fn(&World, Item, u32) -> u32>,
}

const SOURCES: &[Source] = &[
    Source {
        gate: None,
        stats: |world, kind, _| world.map.catalog().food_stats(kind).copied(),
    },
    // Oral medicine of the survivor.
    Source {
        gate: None,
        stats: |world, kind, survivor| {
            if !survivor || !world.disease_progression_enabled() {
                return None;
            }
            let medicine = world.item_definition(kind)?.medicine;
            medicine.map(|(_, stats)| stats)
        },
    },
    // INEDIBLE food that is for no animal, or for the one the survivor is.
    Source {
        gate: Some(gates::SM_DIET),
        stats: |world, kind, survivor| survivor.then(|| world.wild_food(kind)).flatten(),
    },
    // MED drugs and remedies, and NO_INGEST DRINK potions.
    Source {
        gate: Some(gates::SM_DRUGS),
        stats: |world, kind, survivor| survivor.then(|| world.drug_source_stats(kind)).flatten(),
    },
    Source {
        gate: Some(gates::SM_MARLOSS),
        stats: |world, kind, survivor| survivor.then(|| world.datura_source_stats(kind)).flatten(),
    },
];

/// BN `can_eat`.
const CAN_EAT: &[Check] = &[
    Check {
        gate: Some(gates::B_TAINTED_FOOD),
        ask: |_, serving| serving.marks.dirty.then_some(Outcome::Dirty),
    },
    Check {
        gate: None,
        ask: |world, serving| {
            let kind = serving.kind;
            let medicine = world.medicine(kind);
            (world.oxygen().is_some()
                && (world.antifungal(kind)
                    || world.fungicide(kind)
                    || medicine == Some(Medicine::Antiparasitic)
                    || (medicine.is_some() && !world.has_mutation("WATERSLEEP"))))
            .then_some(Outcome::Blocked)
        },
    },
    Check {
        gate: None,
        ask: |world, serving| {
            let mutagen = world.item_definition(serving.kind);
            (!world.accepts_mutagen() && mutagen.is_some_and(|d| d.mutagen.is_some()))
                .then_some(Outcome::Blocked)
        },
    },
    Check {
        gate: Some(gates::SM_DIET),
        ask: |world, serving| world.diet_refusal(serving).map(Outcome::MealRefused),
    },
    Check {
        gate: Some(gates::SM_DRUGS),
        ask: |world, serving| {
            world
                .drug_submerged_refusal(serving)
                .then_some(Outcome::Blocked)
        },
    },
    Check {
        gate: Some(gates::SM_DRUGS),
        ask: |world, serving| {
            world
                .dose_serving_refusal(serving)
                .map(|_| Outcome::DoseRefused)
        },
    },
];

/// BN `will_eat`, after every `CAN_EAT` row.
const WILL_EAT: &[Check] = &[
    Check {
        gate: None,
        // The diet rules eat rotten food after a warning.
        ask: |world, serving| {
            (serving.freshness == Freshness::Rotten && !world.diet_applies(serving.kind))
                .then_some(Outcome::Spoiled)
        },
    },
    Check {
        gate: None,
        ask: |world, serving| {
            let fills = serving.stats.kcal > 0 || serving.stats.quench > 0;
            (world.needs()?.bloated_seconds > 0
                && fills
                && !world.has_item_flag(serving.kind, "NO_BLOAT"))
            .then_some(Outcome::TooFull)
        },
    },
];

/// Before the nutrition, like BN's use action and `apply_med_effects`.
const BEFORE: &[Effect] = &[
    Effect {
        gate: None,
        attempt: None,
        apply: |world, serving| {
            let Some(medicine) = world.medicine(serving.kind) else {
                return;
            };
            world.note_treatment(medicine);
            let needs = world.needs.as_mut().expect("needs enabled");
            let treated = needs.take_medicine(medicine);
            if !world.has_mutation("NOPAIN") {
                for _ in 0..treated {
                    let pain = 8 + world.injury_rolls.below(17);
                    world.spell_pain(-(pain as i64));
                }
            }
        },
        preview: Some(|world, serving, needs| {
            if let Some(medicine) = world.medicine(serving.kind) {
                needs.take_medicine(medicine);
            }
        }),
        moves: None,
    },
    Effect {
        gate: Some(gates::SM_DIET),
        attempt: None,
        apply: |world, serving| world.apply_rot(serving),
        preview: Some(|world, serving, needs| world.preview_rot(serving, needs)),
        moves: Some(|world, kind, moves| world.diet_moves(kind, moves)),
    },
    Effect {
        gate: Some(gates::SM_DRUGS),
        attempt: None,
        apply: |world, serving| world.apply_dose_action(serving),
        preview: None,
        moves: Some(|world, kind, moves| world.drug_moves(kind, moves)),
    },
    Effect {
        gate: Some(gates::SM_FOOD_ACTIONS),
        attempt: None,
        apply: |world, serving| world.apply_food_action(serving),
        preview: None,
        moves: None,
    },
    Effect {
        gate: Some(gates::SM_MARLOSS),
        attempt: Some(|world, serving| world.marloss_refusal(serving)),
        apply: |world, serving| world.eat_marloss(serving),
        preview: None,
        moves: None,
    },
];

/// After the nutrition.
const AFTER: &[Effect] = &[
    Effect {
        gate: None,
        attempt: None,
        apply: |world, serving| {
            if serving.poison > 0 {
                world.consume_water_poison(serving.poison);
            }
        },
        preview: None,
        moves: None,
    },
    Effect {
        gate: Some(gates::B_TAINTED_FOOD),
        attempt: None,
        apply: |world, serving| {
            if serving.marks.hidden_hallu {
                world.savor_hallucinogen();
            }
        },
        preview: None,
        moves: None,
    },
    Effect {
        gate: None,
        attempt: None,
        apply: |world, serving| world.consume_mutagen(serving.kind),
        preview: None,
        moves: None,
    },
    Effect {
        gate: Some(gates::SM_MUTATION_SPAWN_POWERS),
        attempt: None,
        apply: |world, _| {
            if let Some(n) = world.needs.as_ref() {
                let (max_kcal, stored_kcal, thirst) = (n.healthy_kcal, n.stored_kcal, n.thirst);
                world.slime_on_overeat(max_kcal, stored_kcal, thirst);
            }
        },
        preview: None,
        moves: None,
    },
];

impl World<'_> {
    fn open(&self, gate: Option<u16>) -> bool {
        gate.map_or(true, |gate| self.in_wave(gate))
    }

    pub(in crate::world) fn has_item_flag(&self, kind: Item, flag: &str) -> bool {
        self.item_definition(kind)
            .is_some_and(|d| d.flags.contains(flag))
    }

    /// BN consumes medication even if it has a use action
    /// (`avatar_functions::use_item`), so the use menu leaves it out.
    pub(in crate::world) fn taken_by_mouth(&self, kind: Item) -> bool {
        self.in_wave(gates::SM_ITEM_USE)
            && self
                .map
                .catalog()
                .food_details(kind)
                .is_some_and(|d| d.category == "MED")
    }

    pub(in crate::world) fn serving_stats(&self, kind: Item, survivor: bool) -> Option<FoodStats> {
        SOURCES
            .iter()
            .filter(|row| self.open(row.gate))
            .find_map(|row| (row.stats)(self, kind, survivor))
    }

    pub(in crate::world) fn refusal(&self, serving: &Serving) -> Option<Outcome> {
        self.first_refusal(CAN_EAT, serving)
            .or_else(|| self.first_refusal(WILL_EAT, serving))
    }

    fn first_refusal(&self, rows: &[Check], serving: &Serving) -> Option<Outcome> {
        rows.iter()
            .filter(|row| self.open(row.gate))
            .find_map(|row| (row.ask)(self, serving))
    }

    pub(in crate::world) fn consume_moves(&self, kind: Item) -> u32 {
        self.moves_of(BEFORE.iter().chain(AFTER), kind)
    }

    fn moves_of<'r>(&self, rows: impl Iterator<Item = &'r Effect>, kind: Item) -> u32 {
        rows.filter(|row| self.open(row.gate))
            .filter_map(|row| row.moves)
            .fold(250, |moves, change| change(self, kind, moves))
    }

    pub(in crate::world) fn use_before_eating(&mut self, serving: &Serving) -> Result<(), Outcome> {
        self.attempt_rows(BEFORE, serving)
    }

    fn attempt_rows(&mut self, rows: &[Effect], serving: &Serving) -> Result<(), Outcome> {
        for row in rows {
            if let Some(attempt) = row.attempt.filter(|_| self.open(row.gate)) {
                attempt(self, serving)?;
            }
        }
        Ok(())
    }

    pub(in crate::world) fn effects_before(&mut self, serving: &Serving) {
        self.apply_rows(BEFORE, serving);
    }

    pub(in crate::world) fn effects_after(&mut self, serving: &Serving) {
        self.apply_rows(AFTER, serving);
    }

    fn apply_rows(&mut self, rows: &[Effect], serving: &Serving) {
        for row in rows {
            if self.open(row.gate) {
                (row.apply)(self, serving);
            }
        }
    }

    pub(in crate::world) fn preview_before(&self, serving: &Serving, needs: &mut Needs) {
        self.preview_rows(BEFORE, serving, needs);
    }

    pub(in crate::world) fn preview_after(&self, serving: &Serving, needs: &mut Needs) {
        self.preview_rows(AFTER, serving, needs);
    }

    fn preview_rows(&self, rows: &[Effect], serving: &Serving, needs: &mut Needs) {
        for row in rows {
            if let Some(preview) = row.preview.filter(|_| self.open(row.gate)) {
                preview(self, serving, needs);
            }
        }
    }

    /// A NO_INGEST drug does not reach the stomach: `apply_med_effects` gives
    /// only health, stimulant and fatigue. CRT's antifungal powder never
    /// comes here, but its preview always counted as swallowed.
    fn bypasses_stomach(&self, kind: Item) -> bool {
        !self.antifungal(kind) && self.has_item_flag(kind, "NO_INGEST")
    }

    fn med_effects(needs: &mut Needs, stats: FoodStats) {
        needs.fatigue = needs.fatigue.saturating_sub(stats.fatigue_mod).max(0);
        needs.medication(stats.healthy, stats.stimulant);
    }

    pub(in crate::world) fn preview_digestion(&self, serving: &Serving, needs: &mut Needs) {
        if self.bypasses_stomach(serving.kind) {
            if self.in_wave(gates::SM_DRUGS) && self.is_drug_comestible(serving.kind) {
                needs.fatigue = needs
                    .fatigue
                    .saturating_sub(serving.stats.fatigue_mod)
                    .max(0);
                Self::apply_med_health_target(needs, serving.stats.healthy);
                needs.medication(0, serving.stats.stimulant);
            } else {
                Self::med_effects(needs, serving.stats);
            }
        } else {
            let no_bloat =
                self.has_item_flag(serving.kind, "NO_BLOAT") || self.diet_no_bloat(serving, needs);
            needs.absorb(serving.stats, no_bloat);
            if self.in_wave(gates::SM_DRUGS) && self.is_drug_comestible(serving.kind) {
                // Undo direct health change and apply to health_target instead.
                if let Some(before) = self.needs() {
                    if needs.effect_symptoms.is_some() && serving.stats.healthy != 0 {
                        needs.health = before.health;
                        Self::apply_med_health_target(needs, serving.stats.healthy);
                    }
                }
            }
        }
    }

    pub(in crate::world) fn digest(
        &mut self,
        serving: &Serving,
        dish_vitamins: Option<std::collections::BTreeMap<String, i32>>,
    ) {
        let no_bloat = self.has_item_flag(serving.kind, "NO_BLOAT")
            || self
                .needs()
                .is_some_and(|needs| self.diet_no_bloat(serving, needs));
        let bypass = self.bypasses_stomach(serving.kind);
        if !bypass {
            self.ingest_vitamins(serving.kind, dish_vitamins);
        }
        let drug = self.in_wave(gates::SM_DRUGS) && self.is_drug_comestible(serving.kind);
        let rates = self.map.catalog().needs_rates();
        let stim_before = self.needs().map_or(0, |n| n.stimulant);
        let (addiction, addiction_potential) = self
            .map
            .catalog()
            .food_details(serving.kind)
            .map_or((None, 0), |d| (d.addiction.clone(), d.addiction_potential));
        let fun = self
            .map
            .catalog()
            .food_details(serving.kind)
            .map_or(0, |d| d.fun);
        let item_id = self.item_id(serving.kind).to_owned();
        if drug {
            let needs = self.needs.as_mut().expect("needs enabled");
            if bypass {
                needs.fatigue = needs
                    .fatigue
                    .saturating_sub(serving.stats.fatigue_mod)
                    .max(0);
                Self::apply_med_health_target(needs, serving.stats.healthy);
                needs.medication(0, serving.stats.stimulant);
            } else {
                let mut oral = serving.stats;
                let health = oral.healthy;
                oral.healthy = 0;
                needs.ingest(oral, no_bloat, rates);
                Self::apply_med_health_target(needs, health);
            }
            self.check_stimboost(stim_before, serving.stats.stimulant, addiction.as_deref());
            if let Some(kind) = addiction.as_deref().filter(|_| addiction_potential > 0) {
                self.add_addiction(kind, addiction_potential);
            }
            if bypass {
                self.apply_no_ingest_morale(&item_id, fun);
            }
            return;
        }
        let needs = self.needs.as_mut().expect("needs enabled");
        if bypass {
            Self::med_effects(needs, serving.stats);
        } else {
            needs.ingest(serving.stats, no_bloat, rates);
        }
        if let Some(kind) = addiction.as_deref().filter(|_| addiction_potential > 0) {
            self.add_addiction(kind, addiction_potential);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 0, y: 0 };

    fn data() -> Catalog {
        let rows = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
                "symbol": ".", "flags": "TRANSPARENT"},
            {"type": "COMESTIBLE", "id": "shot", "name": "shot", "comestible_type": "MED",
                "weight": "1 g", "volume": "1 ml", "healthy": -3, "calories": 50,
                "flags": ["NO_INGEST"]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn game(data: &Catalog, wave: Wave) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w
    }

    fn serving(data: &Catalog) -> Serving {
        let kind = data.item_kind("shot").unwrap();
        let stats = data.food_details(kind).unwrap().serving;
        Serving::fresh(kind, stats, 0)
    }

    fn effect(gate: Option<u16>, moves: fn(&World, Item, u32) -> u32) -> Effect {
        Effect {
            gate,
            attempt: Some(|w, _| {
                w.needs.as_mut().unwrap().health -= 1;
                Err(Outcome::Blocked)
            }),
            apply: |w, _| w.needs.as_mut().unwrap().health *= 10,
            preview: Some(|_, _, needs| needs.health += 7),
            moves: Some(moves),
        }
    }

    /// Rows of a later package must act only where their gate is open and in
    /// table order. The test passes its own rows to the loops: a check, two
    /// cost changes, a refusing use action, an effect and a preview.
    #[test]
    fn rows_act_in_order_behind_their_gate() {
        let data = data();
        let released = Wave::of_release("0.209.0").unwrap();
        let gate = Some(gates::SM_ITEM_USE);
        let checks = [
            Check {
                gate,
                ask: |_, _| Some(Outcome::Spoiled),
            },
            Check {
                gate: None,
                ask: |_, _| Some(Outcome::TooFull),
            },
        ];
        let rows = [
            effect(gate, |_, _, moves| moves + 100),
            effect(gate, |_, _, moves| moves / 2),
        ];
        let shot = serving(&data);
        for (wave, open) in [(released, false), (Wave::CURRENT, true)] {
            let mut w = game(&data, wave);
            let health = w.needs().unwrap().health;
            let refusal = if open {
                Outcome::Spoiled
            } else {
                Outcome::TooFull
            };
            assert_eq!(w.first_refusal(&checks, &shot), Some(refusal));
            let cost = if open { 175 } else { 250 };
            assert_eq!(w.moves_of(rows.iter(), shot.kind), cost);
            let mut needs = w.needs().unwrap().clone();
            w.preview_rows(&rows, &shot, &mut needs);
            assert_eq!(needs.health, health + if open { 14 } else { 0 });
            assert_eq!(w.attempt_rows(&rows, &shot).is_err(), open);
            let spent = health - if open { 1 } else { 0 };
            assert_eq!(w.needs().unwrap().health, spent);
            w.apply_rows(&rows, &shot);
            assert_eq!(
                w.needs().unwrap().health,
                spent * if open { 100 } else { 1 }
            );
        }
    }

    /// BN gives a NO_INGEST drug only its `apply_med_effects`: health changes
    /// and the stomach stays as it was, in the view and when it is taken.
    #[test]
    fn a_no_ingest_drug_does_not_reach_the_stomach() {
        let data = data();
        let mut w = game(&data, Wave::CURRENT);
        let shot = serving(&data);
        let before = w.needs().unwrap().clone();
        let mut shown = before.clone();
        w.preview_digestion(&shot, &mut shown);
        w.digest(&shot, None);
        for needs in [&shown, w.needs().unwrap()] {
            assert_eq!(needs.health, before.health - 3);
            assert_eq!(needs.stomach_kcal, before.stomach_kcal);
        }
    }
}
