//! Diving gear (`DIVE_TANK`, `OXYGEN_BOTTLE`) and imported underwater breath
//! (`S14`, `src/iuse.cpp: iuse::dive_tank, iuse::oxygen_bottle`).

use super::World;
use crate::world::gates;
use crate::{ArmorStats, Item, Outcome, MOVES_PER_TURN};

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

    fn item_charges(&self, id: u64) -> u16 {
        self.raw_pack_charges(id)
            .or_else(|| self.pack_charges(id))
            .unwrap_or_else(|| {
                self.instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .map_or(0, |d| d.default_charges)
            })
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
                {
                    return Some(stats);
                }
            }
        }
        self.map
            .catalog()
            .combat_armor_stats(item)
            .or_else(|| self.map.catalog().armor_stats(item))
            .or_else(|| Some(ArmorStats::badge()))
    }

    /// Whether a worn active `DIVE_TANK` with remaining charges is currently
    /// supplying breath.
    pub fn active_dive_tank(&self) -> Option<u64> {
        if !self.diving_enabled() {
            return None;
        }
        self.worn_armor_ids().find(|&id| {
            let Some(item) = self.instance(id) else {
                return false;
            };
            let name = self.item_id(item.kind);
            name.ends_with("_on")
                && self
                    .item_definition(item.kind)
                    .is_some_and(|d| d.use_actions.contains("DIVE_TANK"))
                && self.item_charges(id) > 0
        })
    }

    /// BN `iuse::dive_tank` toggle: wearing a tank with charges turns it on
    /// (`*_on`), turning off or running out reverts to the base tank id.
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
        if !is_dive_tank {
            return Err(Outcome::Blocked);
        }
        if !item.equipped || !self.worn_armor_ids().any(|wid| wid == id) {
            return Err(Outcome::Blocked);
        }
        let name = self.item_id(item.kind).to_owned();
        let active = name.ends_with("_on");
        if active {
            let off_name = name.strip_suffix("_on").ok_or(Outcome::Blocked)?;
            let off_kind = self
                .map
                .catalog()
                .item_kind(off_name)
                .ok_or(Outcome::Blocked)?;
            self.retype(id, off_kind);
            return Ok(false);
        }
        let charges = self.item_charges(id);
        if charges == 0 {
            return Err(Outcome::Blocked);
        }
        let on_name = format!("{name}_on");
        let on_kind = self
            .map
            .catalog()
            .item_kind(&on_name)
            .ok_or(Outcome::Blocked)?;
        self.retype(id, on_kind);
        Ok(true)
    }

    /// Tick active worn `DIVE_TANK` while underwater: tops up `oxygen` by 20
    /// when `oxygen < 10`, consumes 1 charge, and turns off when empty.
    pub(in crate::world) fn tick_dive_tanks(&mut self) {
        if !self.diving_enabled() || self.hp == 0 {
            return;
        }
        let Some(oxygen) = self.oxygen() else {
            return;
        };
        let Some(tank_id) = self.active_dive_tank() else {
            return;
        };
        if oxygen < 10 {
            let next = oxygen.saturating_add(20).min(self.max_oxygen());
            if let Some(mobility) = &mut self.mobility {
                mobility.oxygen = Some(next);
            }
            let charges = self.item_charges(tank_id);
            if charges > 1 {
                self.set_pack_charges(tank_id, charges - 1);
            } else {
                // Last charge spent: revert tank to its off version.
                self.set_pack_charges(tank_id, 0);
                let name = self
                    .instance(tank_id)
                    .map(|it| self.item_id(it.kind).to_owned());
                if let Some(on_name) = name {
                    if let Some(off_name) = on_name.strip_suffix("_on") {
                        if let Some(off_kind) = self.map.catalog().item_kind(off_name) {
                            self.retype(tank_id, off_kind);
                        }
                    }
                }
            }
        }
    }

    /// BN `iuse::oxygen_bottle`: costs 10s and 1 charge, clears smoke, then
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
        let charges = self.item_charges(id);
        if charges == 0 {
            return Err(Outcome::Blocked);
        }
        let mut trial = self.clone();
        trial.set_pack_charges(id, charges - 1);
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
            {"type":"terrain","id":"t_water_dp","name":"deep water","symbol":"~","move_cost":8,"flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]},
            {"type":"ARMOR","id":"small_scuba_tank","name":"small scuba tank","symbol":";",
             "weight":"7000 g","volume":"4 L","covers":["torso"],"material":["aluminum"],
             "coverage":25,"material_thickness":4,
             "charges":3,"max_charges":3,"use_action":["DIVE_TANK"]},
            {"type":"ARMOR","id":"small_scuba_tank_on","name":"small scuba tank (on)","symbol":";",
             "weight":"7000 g","volume":"4 L","covers":["torso","mouth"],"material":["aluminum"],
             "coverage":25,"material_thickness":4,
             "max_charges":3,"revert_to":"small_scuba_tank","use_action":["DIVE_TANK"]},
            {"type":"TOOL","id":"oxygen_tank","name":"oxygen tank","symbol":";",
             "weight":"2000 g","volume":"2 L","charges":5,"max_charges":5,"charges_per_use":1,
             "count_by_charges":true,"use_action":["OXYGEN_BOTTLE"]},
            {"type":"effect_type","id":"asthma","rating":"bad"},
            {"type":"effect_type","id":"smoke","rating":"bad"},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn setup_on<'a>(data: &'a Catalog, wave: Wave, rows: Vec<&'static str>) -> World<'a> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": { "~": "t_water_dp" },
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

    /// Checks that a worn `DIVE_TANK` turns on, supplies breath while spending
    /// charges underwater, and reverts to off when empty.
    #[test]
    fn dive_tank_sustains_oxygen_and_reverts_when_empty() {
        let data = catalog();
        let water_rows = vec![".....", ".....", "..~..", ".....", "....."];
        let mut w = setup_on(&data, Wave::CURRENT, water_rows.clone());
        let tank = w.place_single_by_id(at(2, 3), "small_scuba_tank").unwrap();
        w.set_pack_charges(tank, 3);
        let picked = w.apply(Action::Pickup(tank));
        assert!(
            matches!(
                picked,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            ),
            "pickup tank: {picked:?}"
        );
        let worn = w.apply(Action::ToggleInstance(tank));
        assert!(matches!(worn, Outcome::Worn(_)), "wear tank: {worn:?}");
        assert!(w.use_dive_tank(tank).unwrap());
        assert_eq!(w.active_dive_tank(), Some(tank));
        w.restore_underwater(5);
        assert_eq!(w.oxygen(), Some(5));

        w.use_oxygen(1);
        assert_eq!(w.oxygen(), Some(24));
        assert_eq!(w.item_charges(tank), 2);

        // Snapshot/restore preserves active dive tank and underwater oxygen.
        let snap = w.snapshot().unwrap();
        let mut restored = setup_on(&data, Wave::CURRENT, water_rows);
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.active_dive_tank(), Some(tank));
        assert_eq!(restored.oxygen(), Some(24));
        assert_eq!(restored.item_charges(tank), 2);

        // Spend down to last charge -> turns off automatically.
        w.set_pack_charges(tank, 1);
        w.restore_underwater(5);
        w.tick_dive_tanks();
        assert_eq!(w.oxygen(), Some(25));
        assert!(w.active_dive_tank().is_none());
        assert_eq!(
            w.item_id(w.instance(tank).unwrap().kind),
            "small_scuba_tank"
        );

        // Old wave refuses diving API calls.
        let mut old = setup(&data, Wave::of_release("0.209.0").unwrap());
        let old_tank = old
            .place_single_by_id(at(2, 3), "small_scuba_tank")
            .unwrap();
        old.set_pack_charges(old_tank, 3);
        let _ = old.apply(Action::Pickup(old_tank));
        assert!(old.active_dive_tank().is_none());
        assert_eq!(old.use_dive_tank(old_tank), Err(Outcome::Blocked));
        assert_eq!(old.use_oxygen_bottle(old_tank), Err(Outcome::Blocked));
    }

    /// Checks `OXYGEN_BOTTLE` priority order (smoke > asthma > stim+painkiller)
    /// and BN import bounds (`oxygen <= 30 + 2 * str`).
    #[test]
    fn oxygen_bottle_effects_and_import_bounds() {
        let data = catalog();
        let mut w = setup(&data, Wave::CURRENT);
        let bottle = w.place_single_by_id(at(2, 3), "oxygen_tank").unwrap();
        w.set_pack_charges(bottle, 5);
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
        assert_eq!(w.item_charges(bottle), 0);

        // Import parsing clamps to 30 + 2 * str and rejects negative oxygen.
        let ok = underwater::read(&json!({"underwater": true, "oxygen": 999}), 8)
            .unwrap()
            .unwrap();
        assert_eq!(ok.oxygen, 46);
        assert!(underwater::read(&json!({"underwater": true, "oxygen": -1}), 8).is_err());
        assert!(
            underwater::read(&json!({"underwater": false, "oxygen": 10}), 8)
                .unwrap()
                .is_none()
        );
    }
}
