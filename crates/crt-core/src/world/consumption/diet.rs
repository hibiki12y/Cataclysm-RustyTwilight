//! What a meal does to the one who eats it: BN `Character::can_eat`,
//! `will_eat`, `fun_for`, `modify_morale` and the numbers of `eat`. Nothing
//! here reads the world or draws a random number.

use std::{collections::BTreeSet, ops::RangeInclusive};

use serde::{Deserialize, Serialize};

use crate::{
    character::{MoraleGain, MoraleSubject},
    FoodDetails, FoodStats,
};

/// BN `islot_comestible::kcal_per_nutr`, 2500 / 288.
const KCAL_PER_NUTR: f32 = 2500.0 / 288.0;

const HOUR: i32 = 3600;
const MINUTE: i32 = 60;

/// Everything the rules ask about the eater, collected once.
pub(super) struct Eater<'a> {
    pub has: &'a dyn Fn(&str) -> bool,
    /// The non-empty `can_only_eat` lists of the traits.
    pub limits: Vec<&'a BTreeSet<String>>,
    pub eat_rotten: bool,
    pub rotten_tastes_good: bool,
    pub only_eat_rotten: bool,
    pub poison_immune: bool,
    /// The trait flag CANNIBAL, not the trait of that name.
    pub cannibal: bool,
    /// Sum of the FOOD_FUN values of traits and bionics.
    pub food_fun: (f32, f32),
    pub bionic_digestion: bool,
    pub under_water: bool,
    pub lactaid: bool,
    /// The level of the URSINE mutation category.
    pub bear: u64,
    /// Whether any threshold was crossed.
    pub threshold: bool,
}

/// The serving, with what the place adds to it.
pub(super) struct Dish<'a> {
    pub item: &'a str,
    pub flags: &'a BTreeSet<String>,
    pub details: &'a FoodDetails,
    /// Cooking-skill enjoyment override saved on the item instance, if any.
    pub cooked_fun: Option<i32>,
    pub stats: FoodStats,
    /// Rot divided by the shelf life, 0 for food that keeps.
    pub rot: f64,
    pub rotten: bool,
    pub cold: Cold,
}

/// Where the food lies, as far as a cold meal is concerned.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Cold {
    #[default]
    No,
    Chilled,
    Frozen,
}

/// The fun of one serving and the limit of its mood entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Taste {
    pub fun: i32,
    pub max: i32,
}

/// Why a serving cannot be eaten at all.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MealRefusal {
    MarlossAvoided,
    MarlossUnneeded,
    NotFood,
    UnderWater,
    WrongForm,
    Mycus,
    Proboscis,
    Carnivore,
    Herbivore,
    OnlySome,
}

/// What the survivor must accept before eating.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum MealWarning {
    Rotten,
    HumanFlesh,
    Allergy,
    /// BN tells a saprophage about rotten food with this text.
    NotRotten,
    Full,
    /// The questions of BN's use actions `POISON`, `BLECH`,
    /// `BLECH_BECAUSE_UNCLEAN` and `SEED`.
    Poisonous,
    Unhealthy,
    Unclean,
    Plantable,
}

/// Room left in the body, for the last warning.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub kcal: i32,
    pub thirst: i32,
}

impl Dish<'_> {
    fn flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    fn contains(&self, vitamin: &str) -> bool {
        self.details.vitamins.get(vitamin).is_some_and(|&n| n > 0)
    }

    fn any_of(&self, vitamins: &[&str]) -> bool {
        vitamins.iter().any(|v| self.contains(v))
    }

    fn marked(&self, flag: &str) -> bool {
        self.details.allergens.contains(flag) || self.flag(flag)
    }

    /// A solid meal, also a thick soup.
    fn chewed(&self) -> bool {
        self.details.category == "FOOD" || self.flag("USE_EAT_VERB")
    }

    pub(super) fn drink(&self) -> bool {
        self.details.category == "DRINK" && !self.flag("USE_EAT_VERB")
    }

    fn human_flesh(&self) -> bool {
        self.contains("human_flesh_vitamin")
    }

    fn carnivore_ban(&self) -> bool {
        self.any_of(&[
            "veggy_allergen",
            "fruit_allergen",
            "wheat_allergen",
            "nut_allergen",
        ])
    }
}

/// BN `compute_default_effective_kcal`.
pub(super) fn calories(dish: &Dish<'_>, eater: &Eater<'_>) -> i32 {
    let has = eater.has;
    let mut kcal = dish.stats.kcal as f32;
    if dish.stats.raw {
        kcal *= 0.75;
    }
    if has("GIZZARD") {
        kcal *= 0.6;
    }
    if has("CARNIVORE") && dish.marked("CARNIVORE_OK") && dish.carnivore_ban() {
        kcal *= 0.5;
    }
    if dish.rotten && !has("SAPROPHAGE") {
        kcal *= 0.5;
    }
    if eater.bionic_digestion {
        kcal *= 1.5;
    }
    kcal as i32
}

/// BN `nutr`, the old unit of food energy.
pub(super) fn nutr(kcal: i32) -> i32 {
    (kcal as f32 / KCAL_PER_NUTR) as i32
}

/// BN `Character::fun_for` and `applied_fun_for`. `eaten` counts the meals of
/// the same type in the last two days.
pub(super) fn taste(dish: &Dish<'_>, eater: &Eater<'_>, eaten: usize) -> Taste {
    let has = eater.has;
    let mut fun = dish.cooked_fun.unwrap_or(dish.details.fun) as f32;
    let liked =
        dish.flag("LUPINE") && has("THRESH_LUPINE") || dish.flag("FELINE") && has("THRESH_FELINE");
    if liked && fun < 0.0 {
        fun = -fun / 2.0;
    }
    let max = if dish.rotten && !eater.rotten_tastes_good {
        fun = (fun - 5.0).min(-10.0);
        fun * 6.0
    } else {
        let negative = dish.flag("NEGATIVE_MONOTONY_OK");
        if fun > 0.0 || negative {
            for _ in 0..eaten {
                fun -= dish.details.monotony_penalty as f32;
                if fun <= 0.0 && !negative {
                    fun = 0.0;
                    break;
                }
            }
        }
        let mut max = if fun < 0.0 { fun * 6.0 } else { fun * 3.0 };
        if has("GOURMAND") {
            if fun < -1.0 {
                max = fun;
                fun /= 2.0;
            } else if fun > 0.0 {
                max *= 3.0;
                fun = fun * 3.0 / 2.0;
            }
        }
        max
    };
    let fun = fun as i32;
    let (add, mul) = eater.food_fun;
    // The mood ledger takes the size of the limit, which i32::MIN has not.
    let bounded = |value: f32| (value as i32).max(-i32::MAX);
    Taste {
        fun: bounded(fun as f32 + (add + fun as f32 * mul)),
        max: bounded(max),
    }
}

/// BN `Character::can_eat`, in its order. The first hit refuses.
pub(super) fn refusal(dish: &Dish<'_>, eater: &Eater<'_>) -> Option<MealRefusal> {
    let has = eater.has;
    let animal = [
        ("CATTLE", "THRESH_CATTLE"),
        ("FELINE", "THRESH_FELINE"),
        ("LUPINE", "THRESH_LUPINE"),
        ("BIRD", "THRESH_BIRD"),
    ];
    let meal = dish.chewed() || dish.drink();
    if dish.flag("INEDIBLE")
        && animal
            .iter()
            .any(|&(flag, threshold)| dish.flag(flag) && !has(threshold))
    {
        Some(MealRefusal::NotFood)
    } else if eater.under_water && !has("WATERSLEEP") {
        Some(MealRefusal::UnderWater)
    } else if meal && dish.details.inedible {
        Some(MealRefusal::WrongForm)
    } else if has("M_DEPENDENT") && !dish.flag("MYCUS_OK") && !dish.flag("NO_INGEST") {
        Some(MealRefusal::Mycus)
    } else if has("PROBOSCIS") && !(dish.drink() || dish.details.category == "MED") {
        Some(MealRefusal::Proboscis)
    } else if has("CARNIVORE")
        && calories(dish, eater) > 0
        && dish.carnivore_ban()
        && !dish.marked("CARNIVORE_OK")
    {
        Some(MealRefusal::Carnivore)
    } else if (has("HERBIVORE") || has("RUMINANT"))
        && dish.any_of(&["meat_allergen", "egg_allergen"])
    {
        Some(MealRefusal::Herbivore)
    } else if !dish.flag("NO_INGEST")
        && eater
            .limits
            .iter()
            .any(|limit| limit.is_disjoint(&dish.details.materials))
    {
        Some(MealRefusal::OnlySome)
    } else {
        None
    }
}

/// BN `Character::allergy_type`: the mood type of the first allergy.
pub(super) fn allergy(dish: &Dish<'_>, eater: &Eater<'_>) -> Option<&'static str> {
    [
        ("VEGETARIAN", "meat_allergen", "morale_vegetarian"),
        ("MEATARIAN", "veggy_allergen", "morale_meatarian"),
        ("LACTOSE", "milk_allergen", "morale_lactose"),
        ("ANTIFRUIT", "fruit_allergen", "morale_antifruit"),
        ("ANTIJUNK", "junk_allergen", "morale_antijunk"),
        ("ANTIWHEAT", "wheat_allergen", "morale_antiwheat"),
        ("ANTINUT", "nut_allergen", "morale_antinut"),
    ]
    .into_iter()
    .find(|&(id, vitamin, _)| {
        (eater.has)(id) && dish.contains(vitamin) && !(id == "LACTOSE" && eater.lactaid)
    })
    .map(|row| row.2)
}

/// BN `Character::will_eat` after `can_eat`. The nausea and bloated lines are
/// not here: CRT has no nausea, and it refuses a meal while bloated.
pub(super) fn warnings(dish: &Dish<'_>, eater: &Eater<'_>, room: Room) -> Vec<MealWarning> {
    let has = eater.has;
    let junk = has("CARNIVORE") && dish.marked("ALLERGEN_JUNK") && !dish.marked("CARNIVORE_OK");
    let kcal = calories(dish, eater);
    let quench = dish.stats.quench;
    [
        (dish.rotten && !eater.eat_rotten, MealWarning::Rotten),
        (
            dish.human_flesh() && !eater.cannibal,
            MealWarning::HumanFlesh,
        ),
        (allergy(dish, eater).is_some() || junk, MealWarning::Allergy),
        (
            eater.only_eat_rotten && dish.chewed() && dish.rotten,
            MealWarning::NotRotten,
        ),
        (
            kcal > 0 && kcal > room.kcal || quench > 0 && room.thirst < quench && !has("NO_THIRST"),
            MealWarning::Full,
        ),
    ]
    .into_iter()
    .filter_map(|(yes, warning)| yes.then_some(warning))
    .collect()
}

/// BN `Character::modify_morale` in its order. `warm` says that a heater
/// warmed the food. The taste blocker is the caller's: it pays for the bad
/// taste, and then that entry is left out.
pub(super) fn moods(
    dish: &Dish<'_>,
    eater: &Eater<'_>,
    taste: Taste,
    warm: bool,
) -> Vec<MoraleGain<'static>> {
    let has = eater.has;
    let gain = |kind, subject, bonus, max, lasts, fades| MoraleGain {
        kind,
        subject,
        bonus,
        max,
        lasts,
        fades,
        capped: false,
    };
    let mut list = Vec::new();
    let mut time = 12 * HOUR;
    let strength = (nutr(calories(dish, eater)) / 10).clamp(5, 20);
    let temperature = if dish.flag("EATEN_HOT") {
        warm.then_some(("morale_food_hot", 2 * HOUR))
    } else if dish.flag("EATEN_COLD") {
        match dish.cold {
            Cold::Frozen => Some(("morale_food_very_cold", 2 * HOUR)),
            Cold::Chilled => Some(("morale_food_cold", HOUR)),
            Cold::No => None,
        }
    } else {
        None
    };
    if let Some((kind, longer)) = temperature {
        time += longer;
        let subject = MoraleSubject::None;
        list.push(gain(kind, subject, strength, 20, time, time / 2));
    }
    if taste.fun != 0 {
        let kind = if taste.fun < 0 {
            "morale_food_bad"
        } else {
            "morale_food_good"
        };
        let subject = MoraleSubject::Item(dish.item.to_owned());
        list.push(gain(kind, subject, taste.fun, taste.max, time, time / 2));
    }
    let mut plain = |kind, bonus, max, lasts, fades| {
        list.push(gain(kind, MoraleSubject::None, bonus, max, lasts, fades));
    };
    if dish.human_flesh() {
        if has("CANNIBAL") {
            plain("morale_cannibal", 20, 200, HOUR, 30 * MINUTE);
        } else if !(has("PSYCHOPATH") || has("SAPIOVORE")) {
            plain("morale_cannibal", -60, -400, 60 * MINUTE, 30 * MINUTE);
        }
    }
    if !dish.flag("NO_INGEST") {
        if let Some(kind) = allergy(dish, eater) {
            plain(kind, -75, -400, 30 * MINUTE, 24 * MINUTE);
        }
        if dish.marked("ALLERGEN_JUNK") {
            if has("PROJUNK") {
                plain("morale_sweettooth", 5, 30, 30 * MINUTE, 24 * MINUTE);
            }
            if has("PROJUNK2") {
                plain("morale_sweettooth", 10, 50, HOUR, 50 * MINUTE);
            }
            if has("CARNIVORE") && !dish.marked("CARNIVORE_OK") {
                plain("morale_no_digest", -25, -125, 30 * MINUTE, 24 * MINUTE);
            }
        }
    }
    if !dish.rotten && dish.chewed() && eater.only_eat_rotten {
        plain("morale_no_digest", -75, -400, 30 * MINUTE, 24 * MINUTE);
    }
    let bear = has("THRESH_URSINE");
    if dish.marked("URSINE_HONEY") && (!eater.threshold || bear) && eater.bear > 40 {
        let level = i32::try_from(eater.bear).unwrap_or(i32::MAX);
        let honey = if bear {
            (level / 8).min(20)
        } else {
            level / 12
        };
        plain("morale_honey", honey, 100, HOUR, 30 * MINUTE);
    }
    list
}

/// How long the food poisoning of a rotten meal can last. `kcal` is what the
/// eater gets from it.
pub(super) fn poison_seconds(kcal: i32) -> RangeInclusive<u32> {
    let long = u32::try_from(nutr(kcal).max(0)).unwrap_or(0);
    360..=long.saturating_add(1).saturating_mul(360)
}

/// The change of health by rot, 0 or less. It goes by the energy of the type.
pub(super) fn health_loss(kcal: i32, rot: f64) -> i32 {
    let rot = rot as f32;
    let rottenness = (2.0 * rot - 2.0).clamp(0.1, 1.0);
    (-rottenness * nutr(kcal) as f32) as i32
}

/// The moves of one meal. Medicine keeps 250.
pub(super) fn meal_moves(has: &dyn Fn(&str) -> bool, drink: bool, mut moves: u32) -> u32 {
    if has("MOUTH_TENTACLES") || has("MANDIBLES") || has("FANGS_SPIDER") {
        moves /= 2;
    } else if has("SHARKTEETH") {
        moves /= 3;
    } else if has("GOURMAND") {
        moves = moves.saturating_sub(100);
    }
    if has("BEAK_HUM") && !drink {
        moves += 200;
    } else if has("SABER_TEETH") {
        moves += 250;
    }
    if has("AMORPHOUS") {
        moves = (f64::from(moves) * 1.1) as u32;
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN adds the FOOD_FUN of an implant after the taste and leaves the
    /// limit, so the two can differ in sign. The test builds the eater of
    /// `bio_grossfood`, which CRT cannot install.
    #[test]
    fn food_fun_changes_the_taste_and_not_its_limit() {
        let apple = FoodDetails {
            category: "FOOD".into(),
            serving: stats(),
            fun: 3,
            addiction: None,
            addiction_potential: 0,
            monotony_penalty: 2,
            tool: None,
            materials: BTreeSet::new(),
            edible: true,
            vitamins: Default::default(),
            allergens: BTreeSet::new(),
            inedible: false,
        };
        let none = BTreeSet::new();
        let dish = Dish {
            item: "apple",
            flags: &none,
            details: &apple,
            cooked_fun: None,
            stats: stats(),
            rot: 0.0,
            rotten: false,
            cold: Cold::No,
        };
        let eater = Eater {
            has: &|_| false,
            limits: Vec::new(),
            eat_rotten: false,
            rotten_tastes_good: false,
            only_eat_rotten: false,
            poison_immune: false,
            cannibal: false,
            food_fun: (-4.0, 0.0),
            bionic_digestion: false,
            under_water: false,
            lactaid: false,
            bear: 0,
            threshold: false,
        };
        let tasted = [0, 1, 2].map(|eaten| {
            let taste = taste(&dish, &eater, eaten);
            (taste.fun, taste.max)
        });
        assert_eq!(tasted, [(-1, 9), (-3, 3), (-4, 0)]);
    }

    /// Honey cheers one deep in the bear's mutations who has crossed no other
    /// threshold, by a twelfth of the level, and an ursine by an eighth, at
    /// most 20. The test builds the eater, as a new game cannot set levels.
    #[test]
    fn honey_cheers_a_bear() {
        let honey = FoodDetails {
            category: "FOOD".into(),
            serving: stats(),
            fun: 0,
            addiction: None,
            addiction_potential: 0,
            monotony_penalty: 2,
            tool: None,
            materials: BTreeSet::new(),
            edible: true,
            vitamins: Default::default(),
            allergens: ["URSINE_HONEY".to_owned()].into(),
            inedible: false,
        };
        let none = BTreeSet::new();
        let dish = Dish {
            item: "honeycomb",
            flags: &none,
            details: &honey,
            cooked_fun: None,
            stats: stats(),
            rot: 0.0,
            rotten: false,
            cold: Cold::No,
        };
        let cheer = |bear, threshold, ursine: bool| {
            let has = move |id: &str| ursine && id == "THRESH_URSINE";
            let eater = Eater {
                has: &has,
                limits: Vec::new(),
                eat_rotten: false,
                rotten_tastes_good: false,
                only_eat_rotten: false,
                poison_immune: false,
                cannibal: false,
                food_fun: (0.0, 0.0),
                bionic_digestion: false,
                under_water: false,
                lactaid: false,
                bear,
                threshold,
            };
            moods(&dish, &eater, Taste::default(), false)
                .first()
                .map(|gain| (gain.kind, gain.bonus))
        };
        assert_eq!(cheer(40, false, false), None);
        assert_eq!(cheer(48, false, false), Some(("morale_honey", 4)));
        assert_eq!(cheer(48, true, false), None);
        assert_eq!(cheer(48, true, true), Some(("morale_honey", 6)));
        assert_eq!(cheer(200, true, true), Some(("morale_honey", 20)));
    }

    fn stats() -> FoodStats {
        FoodStats {
            kcal: 95,
            quench: 3,
            portions: 1,
            spoils_seconds: 0,
            healthy: 1,
            stimulant: 0,
            fatigue_mod: 0,
            drink: false,
            raw: false,
            unsafe_to_eat: false,
            parasites: 0,
            contamination: 0,
        }
    }

    /// The health loss grows from a tenth of BN's nutrition just after food
    /// turns to all of it at one and a half shelf lives, cut toward zero.
    #[test]
    fn rot_takes_health_by_the_energy_of_the_type() {
        let rows = |kcal, rot: &[f64]| {
            rot.iter()
                .map(|&rot| health_loss(kcal, rot))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(95, &[1.001, 1.1, 1.25, 1.5, 3.0]),
            [-1, -2, -5, -10, -10]
        );
        assert_eq!(rows(402, &[1.001, 1.25, 1.5]), [-4, -23, -46]);
    }

    /// Food poisoning lasts from six minutes to six minutes for each unit of
    /// BN nutrition and one more.
    #[test]
    fn poisoning_grows_with_the_meal() {
        assert_eq!(poison_seconds(47), 360..=2160);
        assert_eq!(poison_seconds(201), 360..=8640);
        assert_eq!(poison_seconds(150), 360..=6480);
    }

    /// Mouth traits change the 250 moves of a meal as `Character::eat` does.
    #[test]
    fn mouths_change_the_time_of_a_meal() {
        let moves = |traits: &[&str], drink| meal_moves(&|id| traits.contains(&id), drink, 250);
        assert_eq!(moves(&[], false), 250);
        assert_eq!(moves(&["SHARKTEETH"], false), 83);
        assert_eq!(moves(&["GOURMAND"], false), 150);
        assert_eq!(moves(&["SABER_TEETH"], false), 500);
        assert_eq!(moves(&["AMORPHOUS"], false), 275);
        assert_eq!(moves(&["MANDIBLES", "BEAK_HUM"], false), 325);
        assert_eq!(moves(&["MANDIBLES", "BEAK_HUM"], true), 125);
    }
}
