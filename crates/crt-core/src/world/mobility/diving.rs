//! Diving gear (`DIVE_TANK`, `OXYGEN_BOTTLE`) and imported underwater breath
//! (`S14`, `src/iuse.cpp: iuse::dive_tank, iuse::oxygen_bottle`).

use super::World;
use crate::world::{gates, items::active::is_rebreather};
use crate::{ArmorLayer, ArmorStats, Item, Outcome, MOVES_PER_TURN};

/// Summary of what an `OXYGEN_BOTTLE` breath did (BN `iuse::oxygen_bottle`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OxygenEffect {
    ClearedSmoke,
    ClearedTeargas,
    ClearedAsthma,
    Stimulated,
    PainkillerOnly,
}

impl World<'_> {
    pub fn diving_enabled(&self) -> bool {
        self.in_wave(gates::SM_DIVING)
    }

    /// Maximum breath matching BN (`30 + 2 * str`).
    pub fn max_oxygen(&self) -> u8 {
        let strength = self.survivor.map_or(8, |s| s.strength);
        30_u8.saturating_add(strength.saturating_mul(2))
    }

    /// Restore an imported BN underwater state, clamped to `max_oxygen()`.
    pub(in crate::world) fn restore_underwater(&mut self, oxygen: u8) {
        if !self.diving_enabled() {
            return;
        }
        let max = self.max_oxygen();
        if let Some(mobility) = &mut self.mobility {
            mobility.oxygen = Some(oxygen.min(max));
        }
    }

    /// Armor stats for wearable `DIVE_TANK` gear (`TOOL_ARMOR` in real BN data
    /// and `*_on` variants that also cover `"mouth"`).
    pub(in crate::world) fn dive_tank_armor(&self, item: Item) -> Option<ArmorStats> {
        if !self.diving_enabled() {
            return None;
        }
        let def = self.item_definition(item)?;
        if !def.use_actions.contains("DIVE_TANK") {
            return None;
        }
        let name = self.item_id(item);
        if let Some(off_name) = name.strip_suffix("_on") {
            if let Some(off_kind) = self.map.catalog().item_kind(off_name) {
                if let Some(stats) = self
                    .map
                    .catalog()
                    .combat_armor_stats(off_kind)
                    .or_else(|| self.map.catalog().armor_stats(off_kind))
                    .or_else(|| self.map.catalog().plain_gear(off_kind).map(|(s, _)| s))
                {
                    return Some(stats);
                }
            }
        }
        self.map
            .catalog()
            .combat_armor_stats(item)
            .or_else(|| self.map.catalog().armor_stats(item))
            .or_else(|| self.map.catalog().plain_gear(item).map(|(s, _)| s))
            .or_else(|| Some(ArmorStats::badge()))
    }

    /// The raw moves to take off (250) or to put on a diving tank (BN
    /// `Character::takeoff` and `item_wear_cost`), so that changing to a full
    /// one takes its time under water.
    pub(in crate::world) fn dive_tank_change_moves(&self, id: u64) -> Option<u32> {
        let it = self.instance(id)?;
        self.dive_tank_armor(it.kind)?;
        if self.worn_armor_ids().any(|worn| worn == id) {
            return Some(250);
        }
        let layer = self.armor_profile(it.kind).map(|p| p.layer);
        let factor = match layer {
            Some(ArmorLayer::Underwear) => 1.5,
            Some(ArmorLayer::Waist | ArmorLayer::Outer) => 1. / 1.5,
            Some(ArmorLayer::Belted) => 0.5,
            _ => 1.,
        };
        let bulk = self
            .dive_tank_armor(it.kind)
            .map_or(1., |a| (f64::from(a.encumbrance) / 10.).max(1.));
        Some((f64::from(self.handling_moves(it)) * factor * bulk) as u32)
    }

    /// Whether a worn `DIVE_TANK` has its regulator on.
    pub fn active_dive_tank(&self) -> Option<u64> {
        if !self.diving_enabled() {
            return None;
        }
        self.worn_armor_ids().find(|&id| {
            self.tool_running(id)
                && self
                    .instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(|d| d.use_actions.contains("DIVE_TANK"))
        })
    }

    /// BN `iuse::dive_tank` toggle: a worn tank with air turns on (`*_on`) and
    /// then drains a charge a minute until it is switched off or runs out.
    pub fn use_dive_tank(&mut self, id: u64) -> Result<bool, Outcome> {
        if !self.diving_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        let Some(item) = self.instance(id).filter(|it| it.position.is_none()) else {
            return Err(Outcome::Blocked);
        };
        let is_dive_tank = self
            .item_definition(item.kind)
            .is_some_and(|d| d.use_actions.contains("DIVE_TANK"));
        if !is_dive_tank || !self.worn_armor_ids().any(|wid| wid == id) {
            return Err(Outcome::Blocked);
        }
        let name = self.item_id(item.kind).to_owned();
        let data = self.map.catalog();
        if let Some(off) = name.strip_suffix("_on") {
            let off = data.item_kind(off).ok_or(Outcome::Blocked)?;
            self.set_running(id, None);
            self.retype(id, off);
            return Ok(false);
        }
        if self.tool_charges(id).unwrap_or(0) == 0 {
            return Err(Outcome::Blocked);
        }
        let on = data
            .item_kind(&format!("{name}_on"))
            .ok_or(Outcome::Blocked)?;
        self.retype(id, on);
        self.set_running(id, Some(0));
        Ok(true)
    }

    /// Breathe `turns` underwater with the regulator on: each turn that the air
    /// lasts adds 20 oxygen when fewer than 10 are left (BN). Returns the turns
    /// still to take from the oxygen.
    pub(in crate::world) fn breathe_from_tank(&mut self, turns: u64) -> u64 {
        let max = self.max_oxygen();
        self.breathe_from(self.active_dive_tank(), turns, |oxygen| {
            let filled = if oxygen < 10 {
                oxygen.saturating_add(20).min(max)
            } else {
                oxygen
            };
            filled.saturating_sub(1)
        })
    }

    /// Breathe `turns` underwater through a worn rebreather that runs: each turn
    /// that the filter lasts adds 12 oxygen when fewer than 12 are left (BN
    /// `Character::suffer_while_underwater`). Returns the turns still to take.
    pub(in crate::world) fn breathe_from_mask(&mut self, turns: u64) -> u64 {
        let mask = self.worn_armor_ids().find(|&id| {
            self.tool_running(id)
                && self
                    .instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(is_rebreather)
        });
        self.breathe_from(mask, turns, |oxygen| {
            let left = oxygen.saturating_sub(1);
            if left < 12 {
                left + 12
            } else {
                left
            }
        })
    }

    /// Let `turn` change the oxygen for each turn that the tool `source` lasts.
    fn breathe_from(&mut self, source: Option<u64>, turns: u64, turn: impl Fn(u8) -> u8) -> u64 {
        let (Some(source), Some(oxygen)) = (source, self.oxygen()) else {
            return turns;
        };
        let supplied = self
            .tool_seconds(source)
            .map_or(turns, |air| turns.min(air));
        let left = (0..supplied).fold(oxygen, |oxygen, _| turn(oxygen));
        self.mobility.as_mut().expect("enabled").oxygen = Some(left);
        turns - supplied
    }

    /// BN `iuse::oxygen_bottle`: costs 10s and one use of charges, clears smoke, then
    /// teargas, then asthma (else grants +8 stim / +2 painkiller when stim <
    /// 16), and always grants +2 painkiller.
    pub fn use_oxygen_bottle(&mut self, id: u64) -> Result<OxygenEffect, Outcome> {
        if !self.diving_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        let Some(item) = self.instance(id).filter(|it| it.position.is_none()) else {
            return Err(Outcome::Blocked);
        };
        if !self
            .item_definition(item.kind)
            .is_some_and(|d| d.use_actions.contains("OXYGEN_BOTTLE"))
        {
            return Err(Outcome::Blocked);
        }
        let spend = self
            .item_definition(item.kind)
            .map_or(1, |d| d.charges_per_use.max(1));
        if self.tool_charges(id).unwrap_or(0) < spend {
            return Err(Outcome::Blocked);
        }
        let mut trial = self.clone();
        trial.spend_tool_charges(id, spend);
        trial
            .work(10 * MOVES_PER_TURN)
            .map_err(|_| Outcome::Blocked)?;
        let add_painkiller = |trial: &mut World<'_>, delta: u16| {
            if let Some(needs) = &mut trial.needs {
                let symptoms = needs
                    .effect_symptoms
                    .get_or_insert_with(|| super::super::EffectSymptoms::new(trial.combat.0, 0, 0));
                symptoms.painkiller = symptoms.painkiller.saturating_add(delta);
            }
        };
        let effect = if trial.end_effect("smoke", None).unwrap_or(false) {
            OxygenEffect::ClearedSmoke
        } else if trial.end_effect("teargas", None).unwrap_or(false) {
            OxygenEffect::ClearedTeargas
        } else if trial.end_effect("asthma", None).unwrap_or(false) {
            OxygenEffect::ClearedAsthma
        } else {
            let stim = trial.needs.as_ref().map_or(0, |n| n.stimulant);
            if stim < 16 {
                if let Some(needs) = &mut trial.needs {
                    needs.stimulant = needs.stimulant.saturating_add(8);
                }
                add_painkiller(&mut trial, 2);
                OxygenEffect::Stimulated
            } else {
                OxygenEffect::PainkillerOnly
            }
        };
        add_painkiller(&mut trial, 2);
        *self = trial;
        Ok(effect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::bn_save::underwater;
    use crate::{Action, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_water_dp","name":"deep water","symbol":"~","move_cost":8,"flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]},
            {"type":"TOOL","id":"oxygen_tank","name":"oxygen tank","symbol":";",
             "weight":"2000 g","volume":"2 L","initial_charges":5,"max_charges":5,"charges_per_use":1,
             "use_action":["OXYGEN_BOTTLE"]},
            {"type":"effect_type","id":"asthma","rating":"bad"},
            {"type":"effect_type","id":"smoke","rating":"bad"},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn setup_on<'a>(data: &'a Catalog, wave: Wave, rows: Vec<&'static str>) -> World<'a> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": { "~": "t_water_dp", ",": "t_dirt" },
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(2, 2)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_combat().unwrap();
        w.enable_mobility(0).unwrap();
        w
    }

    fn setup(data: &Catalog, wave: Wave) -> World<'_> {
        setup_on(data, wave, vec!["....."; 5])
    }

    fn real() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_for_mission(&root).unwrap()
        })
    }

    /// Checks the regulator of the real scuba tank: it supplies breath while it
    /// drains a charge a minute, keeps running through a save, turns off when
    /// the tank is taken off and reverts when the air ends.
    #[test]
    fn a_dive_tank_supplies_breath_while_its_air_lasts() {
        let water = vec![".....", ".....", "..~..", ".....", "....."];
        let mut w = setup_on(real(), Wave::CURRENT, water.clone());
        let tank = w.place_single_by_id(at(2, 3), "small_scuba_tank").unwrap();
        let picked = w.apply(Action::Pickup(tank));
        assert!(
            matches!(
                picked,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            ),
            "{picked:?}"
        );
        assert_eq!(w.use_dive_tank(tank), Err(Outcome::Blocked), "not worn");
        let worn = w.apply(Action::ToggleInstance(tank));
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
        assert!(w.use_dive_tank(tank).unwrap());
        assert_eq!(w.active_dive_tank(), Some(tank));
        assert_eq!(w.tool_charges(tank), Some(20));

        w.restore_underwater(5);
        w.use_oxygen(1);
        assert_eq!(w.oxygen(), Some(24));
        // Five minutes under water: far past one breath.
        let hp = w.hp();
        w.advance_time(300 * MOVES_PER_TURN).unwrap();
        assert_eq!(w.hp(), hp);
        assert_eq!(w.tool_charges(tank), Some(16));

        let snap = w.snapshot().unwrap();
        let mut restored = setup_on(real(), Wave::CURRENT, water);
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.active_dive_tank(), Some(tank));
        assert_eq!(restored.tool_charges(tank), Some(16));

        // The air ends after 16 more minutes.
        restored.advance_time(1_000 * MOVES_PER_TURN).unwrap();
        assert_eq!(restored.active_dive_tank(), None);
        let kind = restored.instance(tank).unwrap().kind;
        assert_eq!(restored.item_id(kind), "small_scuba_tank");
        assert_eq!(restored.tool_charges(tank), Some(0));

        // Taking the tank off switches the regulator off.
        let off = w.apply(Action::ToggleInstance(tank));
        assert!(!matches!(off, Outcome::Blocked), "{off:?}");
        assert_eq!(w.active_dive_tank(), None);
        assert!(!w.tool_running(tank), "{off:?}");

        // Old wave refuses diving API calls.
        let mut old = setup(real(), Wave::of_release("0.209.0").unwrap());
        let old_tank = old
            .place_single_by_id(at(2, 3), "small_scuba_tank")
            .unwrap();
        let _ = old.apply(Action::Pickup(old_tank));
        assert!(old.active_dive_tank().is_none());
        assert_eq!(old.use_dive_tank(old_tank), Err(Outcome::Blocked));
        assert_eq!(old.use_oxygen_bottle(old_tank), Err(Outcome::Blocked));
    }

    /// Carry the item and put it on.
    fn put_on(w: &mut World<'_>, id: &str) -> u64 {
        let id = w.place_single_by_id(at(2, 3), id).unwrap();
        w.apply(Action::Pickup(id));
        let mut worn = w.apply(Action::ToggleInstance(id));
        // The hands take a thing first that also counts as a weapon.
        if matches!(worn, Outcome::Wielded(_)) {
            worn = w.apply(Action::Wear(id));
        }
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
        id
    }

    /// Checks that a real rebreather turns on, keeps a diver alive while its
    /// filter lasts, survives a save and turns itself off when the filter is
    /// used up. A game of release 0.214.0 still refuses to turn it on.
    #[test]
    fn a_rebreather_recycles_the_breath_while_its_filter_lasts() {
        let water = vec![".....", ".....", "..~..", ".....", "....."];
        // A survivor wears masks with the rules of fungal infections.
        let start = || {
            let mut w = setup_on(real(), Wave::CURRENT, water.clone());
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_lifecycle(42).unwrap();
            w.enable_environment(crate::Calendar::new(45, 12, 30).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_fungal_monsters().unwrap();
            w.enable_fungal_infections().unwrap();
            w
        };
        let mut w = start();
        let mask = put_on(&mut w, "rebreather");
        assert_eq!(w.tool_charges(mask), Some(60));
        w.use_item(mask, 0).unwrap();
        assert!(w.tool_running(mask));
        assert_eq!(w.tool_charges(mask), Some(59), "the start takes one charge");

        w.restore_underwater(12);
        w.use_oxygen(1);
        assert_eq!(w.oxygen(), Some(23));
        // Far past one breath. A charge lasts 30 seconds and the tenth is not
        // yet used up.
        let hp = w.hp();
        w.advance_time(300 * MOVES_PER_TURN).unwrap();
        assert_eq!((w.hp(), w.tool_charges(mask)), (hp, Some(50)));

        let snap = w.snapshot().unwrap();
        let mut restored = start();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert!(restored.tool_running(mask));
        restored.advance_time(1_520 * MOVES_PER_TURN).unwrap();
        assert!(!restored.tool_running(mask));
        let kind = restored.instance(mask).unwrap().kind;
        assert_eq!(restored.item_id(kind), "rebreather");
        restored.snapshot().unwrap();

        let mut old = setup(real(), Wave::of_release("0.214.0").unwrap());
        let mask = old.place_single_by_id(at(2, 3), "rebreather").unwrap();
        old.apply(Action::Pickup(mask));
        assert!(old.use_item(mask, 0).is_err());
    }

    /// Checks what fins and webbed hands do to swimming and walking. Their
    /// volume alone would only slow a swimmer. The same steps in the wave
    /// before give the cost without the rule: with a strength of 8 the fins
    /// save 15 x 8, the free webbed hands 60 + 5 x 8, and a walk on fins
    /// costs half as much again.
    #[test]
    fn fins_and_webs_help_a_swimmer() {
        let costs = |wave, traits: &[&str], worn: &[&str]| {
            let mut w = setup(real(), wave);
            w.enable_mutations(traits).unwrap();
            for id in worn {
                put_on(&mut w, id);
            }
            let swim = i64::from(w.swim_cost().unwrap());
            (swim, w.movement_cost(100, false, false))
        };
        let before = Wave::of_release("0.214.0").unwrap();
        for (traits, worn, saved, slower) in [
            (&[][..], &["swim_fins"][..], 120, 50),
            (&["WEBBED"], &[], 100, 0),
            (&["WEBBED"], &["swim_fins"], 220, 50),
            (&["WEBBED"], &["gloves_leather"], 0, 0),
        ] {
            let (swim, walk) = costs(Wave::CURRENT, traits, worn);
            let (old_swim, old_walk) = costs(before, traits, worn);
            assert_eq!(old_swim - swim, saved, "{traits:?} {worn:?}");
            assert_eq!(walk - old_walk, slower, "{traits:?} {worn:?}");
        }
    }

    /// Checks how skates, roller shoes and the suit that saves moisture change
    /// a step. Wheels are fast only on a flat road, and the floor of a house
    /// is one. The same steps with the rules of 0.218.0 give the cost without
    /// the rule, encumbrance included. 141 is a flat diagonal step, and 200 a
    /// step that is not flat even on a road.
    #[test]
    fn wheels_are_fast_on_a_road_and_slow_elsewhere() {
        let before = Wave::of_release("0.218.0").unwrap();
        for (id, road, rough) in [
            ("roller_blades", -50, 50),
            ("rollerskates", -30, 30),
            ("roller_shoes_on", -15, 10),
            ("stillsuit", 10, 10),
            ("sneakers", 0, 0),
        ] {
            for (row, flat) in [(".....", road), (",,,,,", rough)] {
                let worn = |wave| {
                    let mut w = setup_on(real(), wave, vec![row; 5]);
                    put_on(&mut w, id);
                    w
                };
                let (new, old) = (worn(Wave::CURRENT), worn(before));
                let added = |base, diagonal| {
                    i64::from(new.movement_cost(base, diagonal, false))
                        - i64::from(old.movement_cost(base, diagonal, false))
                };
                assert_eq!(added(100, false), flat, "{id} on {row}");
                assert_eq!(added(200, false), 2 * rough, "{id} on {row}");
                let diagonal = flat as f64 * std::f64::consts::SQRT_2;
                assert!((added(141, true) as f64 - diagonal).abs() <= 1.);
            }
        }
    }

    /// Checks that a walk on skates is planned along the road beside it, and
    /// that the plan names the time which the steps then take. The square
    /// that a step leaves counts, so the plan must price each square itself.
    #[test]
    fn a_walk_on_skates_follows_the_road() {
        let rows = vec![
            ",,,,,,,,,",
            ",,,,,,,,,",
            ",,,,,,,,,",
            ".........",
            ",,,,,,,,,",
        ];
        let mut w = setup_on(real(), Wave::CURRENT, rows);
        let goal = at(8, 2);
        let on_road = |w: &World<'_>| {
            let route = w.walking_route(goal).unwrap();
            route.squares.iter().filter(|p| p.y == 3).count()
        };
        assert_eq!(on_road(&w), 0, "on foot the straight way is the shortest");
        put_on(&mut w, "roller_blades");
        assert_eq!(on_road(&w), 6, "straight onto the road, diagonally off it");
        let route = w.walking_route(goal).unwrap();
        let start = w.elapsed_moves();
        for step in route.steps {
            w.apply(Action::Step(step));
        }
        assert_eq!((w.player(), w.elapsed_moves() - start), (goal, route.moves));
    }

    /// Checks `OXYGEN_BOTTLE` priority order (smoke > asthma > stim+painkiller)
    /// and BN import bounds (`oxygen <= 30 + 2 * str`).
    #[test]
    fn oxygen_bottle_effects_and_import_bounds() {
        let data = catalog();
        let mut w = setup(&data, Wave::CURRENT);
        let bottle = w.place_single_by_id(at(2, 3), "oxygen_tank").unwrap();
        let picked = w.apply(Action::Pickup(bottle));
        assert!(
            matches!(picked, Outcome::PickedUp(_) | Outcome::Wielded(_)),
            "pickup bottle: {picked:?}"
        );

        // Smoke beats asthma.
        w.dose_at(
            crate::world::ailments::Dose {
                id: "asthma",
                seconds: 600,
                part: None,
                intensity: 1,
            },
            0,
        )
        .unwrap();
        w.dose_at(
            crate::world::ailments::Dose {
                id: "smoke",
                seconds: 600,
                part: Some("mouth"),
                intensity: 1,
            },
            0,
        )
        .unwrap();
        assert_eq!(
            w.use_oxygen_bottle(bottle).unwrap(),
            OxygenEffect::ClearedSmoke
        );
        assert_eq!(
            w.needs
                .as_ref()
                .and_then(|n| n.effect_symptoms)
                .map(|s| s.painkiller),
            Some(2)
        );
        assert_eq!(
            w.use_oxygen_bottle(bottle).unwrap(),
            OxygenEffect::ClearedAsthma
        );
        assert_eq!(
            w.needs
                .as_ref()
                .and_then(|n| n.effect_symptoms)
                .map(|s| s.painkiller),
            Some(4)
        );
        assert_eq!(
            w.use_oxygen_bottle(bottle).unwrap(),
            OxygenEffect::Stimulated
        );
        assert_eq!(w.needs.as_ref().unwrap().stimulant, 8);
        assert_eq!(
            w.needs
                .as_ref()
                .and_then(|n| n.effect_symptoms)
                .map(|s| s.painkiller),
            Some(8)
        );
        assert_eq!(
            w.use_oxygen_bottle(bottle).unwrap(),
            OxygenEffect::Stimulated
        );
        assert_eq!(w.needs.as_ref().unwrap().stimulant, 16);
        assert_eq!(
            w.needs
                .as_ref()
                .and_then(|n| n.effect_symptoms)
                .map(|s| s.painkiller),
            Some(12)
        );
        assert_eq!(
            w.use_oxygen_bottle(bottle).unwrap(),
            OxygenEffect::PainkillerOnly
        );
        assert_eq!(
            w.needs
                .as_ref()
                .and_then(|n| n.effect_symptoms)
                .map(|s| s.painkiller),
            Some(14)
        );
        assert_eq!(w.tool_charges(bottle), Some(0));

        // Import clamps to 0..=30 + 2 * str. BN counts below zero in a survivor
        // who drowns, and that save has to load.
        let breath = |oxygen: i32, underwater: bool| {
            let raw = json!({"underwater": underwater, "oxygen": oxygen});
            underwater::read(&raw, 8).map(|u| u.oxygen)
        };
        assert_eq!(breath(999, true), Some(46));
        assert_eq!(breath(-14, true), Some(0));
        assert_eq!(breath(10, false), None);
    }
}
