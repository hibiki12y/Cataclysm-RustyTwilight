//! The Shotgun Arm holds real shells even while retracted. It never creates
//! a gun in the inventory, so it cannot be dropped, traded or handed off.

use super::{gates, Bionic, Bionics, Catalog, ModuleRules, Wave, World};
use crate::{GunStats, Item};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) const ID: &str = "bio_shotgun";

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GunState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) load: Option<Shells>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mode: Option<String>,
}

impl GunState {
    fn empty(&self) -> bool {
        self.load.is_none() && self.mode.is_none()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shotgun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) load: Option<Shells>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mode: Option<String>,
    /// Integral gun implants beyond `bio_shotgun` (`#727`), keyed by bionic id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) extras: BTreeMap<String, GunState>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shells {
    ammo: String,
    rounds: u16,
}

pub(super) fn is_gun_implant(
    data: &Catalog,
    b: &Bionic,
    rules: ModuleRules,
    wave: Option<Wave>,
) -> bool {
    if b.id == ID {
        rules.scenario_switch(b) && definition(data, b).is_some()
    } else {
        rules.surgical && data.generic_gun_implant(b, wave)
    }
}

impl Shotgun {
    pub(super) fn empty(&self) -> bool {
        self.load.is_none() && self.mode.is_none() && self.extras.is_empty()
    }

    pub(super) fn has_mode(&self) -> bool {
        self.mode.is_some() || self.extras.values().any(|g| g.mode.is_some())
    }

    pub(super) fn same_loads(&self, other: &Self) -> bool {
        self.load == other.load
            && self.extras.len() == other.extras.len()
            && self
                .extras
                .iter()
                .all(|(k, v)| other.extras.get(k).map(|o| &o.load) == Some(&v.load))
    }

    pub(super) fn load_for(&self, id: &str) -> Option<&Shells> {
        if id == ID {
            self.load.as_ref()
        } else {
            self.extras.get(id).and_then(|g| g.load.as_ref())
        }
    }

    pub(super) fn mode_for(&self, id: &str) -> Option<&str> {
        if id == ID {
            self.mode.as_deref()
        } else {
            self.extras.get(id).and_then(|g| g.mode.as_deref())
        }
    }

    pub(super) fn set_load(&mut self, id: &str, load: Option<Shells>) {
        if id == ID {
            self.load = load;
        } else {
            let entry = self.extras.entry(id.to_owned()).or_default();
            entry.load = load;
            if entry.empty() {
                self.extras.remove(id);
            }
        }
    }

    pub(super) fn set_mode(&mut self, id: &str, mode: Option<String>) {
        if id == ID {
            self.mode = mode;
        } else if let Some(entry) = self.extras.get_mut(id) {
            entry.mode = mode;
            if entry.empty() {
                self.extras.remove(id);
            }
        } else if let Some(mode) = mode {
            self.extras.insert(
                id.to_owned(),
                GunState {
                    load: None,
                    mode: Some(mode),
                },
            );
        }
    }

    fn validate_one(
        data: &Catalog,
        state: &Bionics,
        id: &str,
        load: Option<&Shells>,
        mode: Option<&str>,
    ) -> Result<()> {
        let gun = definition(data, data.bionic(id).context("unknown shotgun arm")?)
            .context("invalid shotgun arm")?;
        if let Some(load) = load {
            ensure!(
                (1..=gun.clip_size).contains(&load.rounds)
                    && data
                        .item_kind(&load.ammo)
                        .and_then(|a| data.ammo_stats(a))
                        .is_some_and(|a| gun.accepts_ammo(a)),
                "invalid shotgun arm load"
            );
        }
        if let Some(mode) = mode {
            ensure!(
                state.active.contains(id) && mode != "DEFAULT" && gun.modes.contains_key(mode),
                "invalid shotgun arm mode"
            );
        }
        Ok(())
    }

    pub(super) fn validate(&self, data: &Catalog, state: &Bionics) -> Result<()> {
        if self.load.is_some() || self.mode.is_some() {
            ensure!(
                state.module_rules().scenario_start && state.installed.contains_key(ID),
                "missing shotgun arm"
            );
            Self::validate_one(data, state, ID, self.load.as_ref(), self.mode.as_deref())?;
        }
        for (id, g) in &self.extras {
            ensure!(!g.empty(), "empty gun implant state");
            ensure!(
                id != ID
                    && state
                        .wave
                        .is_some_and(|w| w.reaches(gates::BIONIC_GUN_IMPLANTS)),
                "unsupported gun implant state"
            );
            let b = data.bionic(id).context("unknown gun implant")?;
            ensure!(
                state.installed.contains_key(id)
                    && is_gun_implant(data, b, state.module_rules(), state.wave),
                "missing gun implant"
            );
            Self::validate_one(data, state, id, g.load.as_ref(), g.mode.as_deref())?;
        }
        Ok(())
    }
}

/// The arm uses an integral magazine and requires no external power per shot.
pub(super) fn definition<'a>(data: &'a Catalog, b: &Bionic) -> Option<&'a GunStats> {
    let gun = data.gun_stats(data.item_kind(b.fake_item.as_deref()?)?)?;
    (gun.integral() && !gun.reload_and_shoot && gun.clip_size >= gun.ammo_to_fire).then_some(gun)
}

impl World<'_> {
    /// Whether `b` is an integral gun-implant bionic (such as `bio_shotgun` or
    /// Aftershock's `afs_bio_skullgun`) enabled under this world's rules.
    pub fn is_gun_implant(&self, b: &Bionic) -> bool {
        self.bionics
            .as_ref()
            .is_some_and(|s| is_gun_implant(self.map.catalog(), b, s.module_rules(), self.wave()))
    }

    pub(in crate::world) fn active_gun_implant(&self) -> Option<&str> {
        let state = self.bionics.as_ref()?;
        let data = self.map.catalog();
        state
            .active
            .iter()
            .find(|id| {
                data.bionic(id)
                    .is_some_and(|b| is_gun_implant(data, b, state.module_rules(), state.wave))
            })
            .map(String::as_str)
    }

    pub(in crate::world) fn shotgun_arm(&self) -> Option<Item> {
        let id = self.active_gun_implant()?;
        let data = self.map.catalog();
        data.item_kind(data.bionic(id)?.fake_item.as_deref()?)
    }

    pub(in crate::world) fn shotgun_mode(&self) -> Option<&str> {
        let id = self.active_gun_implant()?;
        Some(
            self.bionics
                .as_ref()?
                .shotgun
                .mode_for(id)
                .unwrap_or("DEFAULT"),
        )
    }

    pub(in crate::world) fn set_shotgun_mode(&mut self, mode: Option<String>) {
        let id = self.active_gun_implant().unwrap_or(ID).to_owned();
        self.bionics
            .as_mut()
            .expect("installed gun implant")
            .shotgun
            .set_mode(&id, mode);
    }

    pub(in crate::world) fn gun_implant_shells(&self, id: &str) -> Option<(Item, u16)> {
        let load = self.bionics.as_ref()?.shotgun.load_for(id)?;
        Some((self.map.catalog().item_kind(&load.ammo)?, load.rounds))
    }

    pub(in crate::world) fn shotgun_shells(&self) -> Option<(Item, u16)> {
        let id = self.active_gun_implant().unwrap_or(ID);
        self.gun_implant_shells(id)
    }

    pub(in crate::world) fn set_shotgun_shells(&mut self, ammo: Item, rounds: u16) {
        let id = self.active_gun_implant().unwrap_or(ID).to_owned();
        let load = (rounds > 0).then(|| Shells {
            ammo: self.item_id(ammo).into(),
            rounds,
        });
        self.bionics
            .as_mut()
            .expect("installed gun implant")
            .shotgun
            .set_load(&id, load);
    }

    /// A retracted gun keeps its load but no longer has a target or a fire
    /// mode. A burst report refers to the equipped weapon until it changes.
    pub(super) fn retract_shotgun(&mut self, id: &str) {
        self.bionics
            .as_mut()
            .expect("installed gun implant")
            .shotgun
            .set_mode(id, None);
        self.reset_aim();
        if let Some(ranged) = &mut self.ranged {
            if ranged
                .report
                .as_ref()
                .and_then(|r| r.burst.as_ref())
                .is_some_and(|b| b.weapon == 0)
            {
                ranged.report = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::implants, Action, MapSpec, Outcome, Point, Survivor, Wave};
    use serde_json::{json, Value};

    const TARGET: Point = Point { x: 5, y: 1 };

    fn equipped() -> Result<World<'static>> {
        let data = implants();
        let map: MapSpec = serde_json::from_value(json!({
            "rows": ["........", "........", "........"], "fill_ter": "t_floor",
        }))?;
        let mut w = World::new(map.build(data)?, Point { x: 1, y: 1 })?;
        w.enable_wave(Wave::CURRENT)?;
        w.set_survivor(Survivor::new(data))?;
        w.enable_injuries()?;
        w.enable_combat()?;
        w.seed_combat(4);
        w.enable_ranged()?;
        w.prepare_gun_mods()?;
        w.prepare_advanced_gun_mods()?;
        w.prepare_burst_fire()?;
        w.prepare_gun_reliability()?;
        w.enable_starting_surgery(&["bio_power_storage", ID, "bio_blade"], 20)?;
        w.give_starting_item(data.item_kind("shot_00").unwrap())?;
        for item in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(Point { x: 0, y: 1 }, item)?;
        }
        Ok(w)
    }

    fn restore(value: Value) -> Result<World<'static>> {
        let mut w = equipped()?;
        w.restore_snapshot(&serde_json::from_value(value)?, |_| unreachable!())?;
        Ok(w)
    }

    fn saved(w: &World<'_>) -> Result<Value> {
        Ok(serde_json::to_value(w.snapshot()?)?)
    }

    /// The arm takes eight real 12-gauge shells. Fire four as a burst,
    /// retract, resume and unload the rest without creating a loose gun.
    #[test]
    fn shotgun_arm_uses_real_shells_and_preserves_its_magazine() -> Result<()> {
        let mut w = equipped()?;
        let ammo = implants().item_kind("shot_00").unwrap();
        let initial = w.loose_rounds(1).unwrap();
        w.set_bionic(ID, true)?;
        assert!(w.set_bionic("bio_blade", true).is_err());
        assert_eq!(w.bionic_power_j(), 99_950);
        assert_eq!(w.weapon_instance(), None);
        assert_eq!(w.firing_weapon_id(), Some(0));
        assert_eq!(w.shot_preview(TARGET), Err(Outcome::NoAmmo));
        assert!(w.reload_cost().is_some());
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.apply(Action::Reload), Outcome::MagazineFull);
        assert_eq!(w.loose_rounds(1), Some(initial - 8));
        assert_eq!(w.shotgun_shells(), Some((ammo, 8)));
        assert!(w.uninstall_bionic(ID).is_err());
        w.cycle_fire_mode()?;
        assert_eq!(w.fire_mode(0), Some("AUTO"));
        assert_eq!(w.shot_preview(TARGET).unwrap().shots, 4);
        assert_eq!(w.apply(Action::Aim(TARGET)), Outcome::Aimed);
        let mut resumed = restore(saved(&w)?)?;
        for game in [&mut w, &mut resumed] {
            assert_eq!(game.apply(Action::Shoot(TARGET)), Outcome::Fired);
            let report = game.ranged_report().unwrap();
            assert_eq!(report.projectile, "shot_00");
            assert_eq!(report.pellets, 5);
            assert_eq!(report.burst.as_ref().unwrap().fired, 4);
            assert_eq!(game.bionic_power_j(), 99_950);
            assert_eq!(game.shotgun_shells(), Some((ammo, 4)));
        }
        assert_eq!(saved(&w)?, saved(&resumed)?);
        let mut w = restore(saved(&w)?)?;
        w.set_bionic(ID, false)?;
        assert!(w.wielded_ranged().is_none());
        assert!(w.aim_target().is_none());
        let mut w = restore(saved(&w)?)?;
        assert!(w.uninstall_bionic(ID).is_err());
        w.set_bionic(ID, true)?;
        assert_eq!(w.fire_mode(0), Some("DEFAULT"));
        assert_eq!(w.wielded_ranged().unwrap().rounds, 4);
        assert_eq!(w.apply(Action::Unload), Outcome::Unloaded);
        assert_eq!(w.loose_rounds(1), Some(initial - 4));
        assert_eq!(w.shotgun_shells(), None);
        assert!(w.uninstall_bionic(ID)?.unwrap().success);
        assert!(!w.has_bionic(ID));
        assert!(w.weapon().is_none());
        assert!(!w
            .instances()
            .any(|it| w.item_id(it.kind) == "bio_shotgun_gun"));
        assert_eq!(saved(&w)?, saved(&restore(saved(&w)?)?)?);
        Ok(())
    }

    /// A forged load must not create ammunition at turn zero, exceed the
    /// integral magazine, mix calibers or arm two extended weapons.
    #[test]
    fn shotgun_arm_rejects_invalid_loads_and_modes() -> Result<()> {
        let mut w = equipped()?;
        w.set_bionic(ID, true)?;
        let initial = saved(&w)?;
        let mut altered = initial.clone();
        altered["bionics"]["shotgun"] = json!({"load":{"ammo":"shot_00","rounds":1}});
        assert!(restore(altered).is_err());
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        let loaded = saved(&w)?;
        for (key, bad) in [
            ("ammo", json!("9mm")),
            ("rounds", json!(0)),
            ("rounds", json!(9)),
        ] {
            let mut record = loaded.clone();
            record["bionics"]["shotgun"]["load"][key] = bad;
            assert!(restore(record).is_err());
        }
        let mut record = loaded.clone();
        record["bionics"]["shotgun"]["mode"] = json!("invalid");
        assert!(restore(record).is_err());
        let mut record = loaded;
        record["bionics"]["active"] = json!(["bio_blade", ID]);
        assert!(restore(record).is_err());
        Ok(())
    }

    /// An occupied hand blocks deployment without spending the activation
    /// cost. An extended implant likewise blocks equipping a second weapon.
    #[test]
    fn shotgun_arm_requires_a_free_hand() -> Result<()> {
        let mut w = equipped()?;
        let knife = w.give_starting_item(implants().item_kind("knife_combat").unwrap())?;
        let mut armed = w.clone();
        armed.wield_starting_item(knife)?;
        let power = armed.bionic_power_j();
        assert!(armed.set_bionic(ID, true).is_err());
        assert_eq!(armed.bionic_power_j(), power);
        assert_eq!(armed.weapon_instance(), Some(knife));
        w.set_bionic(ID, true)?;
        assert!(w.wield_starting_item(knife).is_err());
        w.set_bionic(ID, false)?;
        w.wield_starting_item(knife)?;
        Ok(())
    }

    /// Reload one fired shell, switch between the three modes and empty a
    /// short final burst. The weight lost should equal the shells fired.
    #[test]
    fn shotgun_arm_tops_up_and_stops_at_the_last_shell() -> Result<()> {
        let mut w = equipped()?;
        let ammo = implants().item_kind("shot_00").unwrap();
        let initial = w.loose_rounds(1).unwrap();
        let weight = w.item_definition(ammo).unwrap().weight_for(1);
        assert!(weight > 0);
        w.set_bionic(ID, true)?;
        let before = w.load();
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.load().weight_mg, before.weight_mg);
        assert!(w.load().volume_ml < before.volume_ml);
        assert_eq!(w.shot_preview(TARGET).unwrap().shots, 1);
        assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::Fired);
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.shotgun_shells(), Some((ammo, 8)));
        assert_eq!(w.loose_rounds(1), Some(initial - 9));
        w.cycle_fire_mode()?;
        w.cycle_fire_mode()?;
        assert_eq!(w.fire_mode(0), Some("burst"));
        assert_eq!(w.shot_preview(TARGET).unwrap().shots, 2);
        assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::Fired);
        w.cycle_fire_mode()?;
        w.cycle_fire_mode()?;
        assert_eq!(w.fire_mode(0), Some("AUTO"));
        for n in [4, 2] {
            assert_eq!(w.shot_preview(TARGET).unwrap().shots, n);
            assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::Fired);
            let burst = w.ranged_report().unwrap().burst.as_ref().unwrap();
            assert_eq!((burst.requested, burst.fired), (4, n));
        }
        assert_eq!(w.load().weight_mg, before.weight_mg - weight * 9);
        let mut w = restore(saved(&w)?)?;
        assert_eq!(w.shotgun_shells(), None);
        assert_eq!(w.apply(Action::Shoot(TARGET)), Outcome::NoAmmo);
        assert_eq!(w.apply(Action::Unload), Outcome::NoAmmo);
        assert_eq!(w.loose_rounds(1), Some(initial - 9));
        Ok(())
    }

    /// Generic integral gun-implant bionics (`BIONIC_WEAPON` + `BIONIC_TOGGLED` +
    /// integral gun `fake_item`, such as Aftershock's `afs_bio_skullgun`) activate,
    /// reload, fire, retract, persist across snapshot round-trips, and unload cleanly (#727).
    #[test]
    fn generic_gun_implant_activates_reloads_fires_and_roundtrips() -> Result<()> {
        let records = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"ammunition_type","id":"40","name":".40"},
            {"type":"AMMO","id":"40fmj","name":".40 FMJ","ammo_type":"40","count":10,"damage":{"damage_type":"bullet","amount":28},"range":14,"dispersion":60,"loudness":120,"weight":"10 g","volume":"10 ml"},
            {"type":"GUN","id":"bio_skullgun_gun","name":"skullgun","skill":"pistol","ammo":["40"],"clip_size":1,"range":12,"ranged_damage":{"damage_type":"bullet","amount":28},"dispersion":120,"reload":100,"weight":"0 g","volume":"0 ml","flags":["NO_UNWIELD","RELOAD_EJECT"]},
            {"type":"bionic","id":"bio_power_storage","name":"Power Storage","capacity":"100 kJ"},
            {"type":"bionic","id":"afs_bio_skullgun","name":"Skullgun CBM","occupied_bodyparts":[["head",5]],"act_cost":"35 J","fake_item":"bio_skullgun_gun","flags":["BIONIC_TOGGLED","BIONIC_WEAPON","NO_UNWIELD"],"stat_bonus":[["INT",-4],["PER",-2]]},
            {"type":"BIONIC_ITEM","id":"afs_bio_skullgun","name":"Skullgun CBM","weight":"100 g","volume":"100 ml","difficulty":6}
        ]);
        let data = Catalog::from_json(&records.to_string())?;
        let map: MapSpec = serde_json::from_value(json!({
            "rows": ["........", "........", "........"], "fill_ter": "t_floor",
        }))?;
        let make = || -> Result<World<'_>> {
            let mut w = World::new(map.build(&data)?, Point { x: 1, y: 1 })?;
            w.enable_wave(Wave::CURRENT)?;
            w.set_survivor(Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_combat()?;
            w.seed_combat(4);
            w.enable_ranged()?;
            w.prepare_gun_mods()?;
            w.prepare_advanced_gun_mods()?;
            w.prepare_burst_fire()?;
            w.prepare_gun_reliability()?;
            w.enable_surgery(&["bio_power_storage", "afs_bio_skullgun"], 100_000, 14)?;
            w.give_starting_item(data.item_kind("40fmj").unwrap())?;
            Ok(w)
        };
        let mut w = make()?;
        let ammo = data.item_kind("40fmj").unwrap();
        assert!(w.is_gun_implant(data.bionic("afs_bio_skullgun").unwrap()));
        w.set_bionic("afs_bio_skullgun", true)?;
        assert_eq!(w.bionic_power_j(), 99_965);
        assert_eq!(w.firing_weapon_id(), Some(0));
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        assert_eq!(w.gun_implant_shells("afs_bio_skullgun"), Some((ammo, 1)));

        // Snapshot round-trip preserves extras load without touching legacy bio_shotgun fields.
        let snap = w.snapshot()?;
        let mut restored = make()?;
        restored.restore_snapshot(&snap, |_| unreachable!())?;
        assert!(restored.bionic_active("afs_bio_skullgun"));
        assert_eq!(
            restored.gun_implant_shells("afs_bio_skullgun"),
            Some((ammo, 1))
        );
        assert_eq!(restored.apply(Action::Shoot(TARGET)), Outcome::Fired);
        assert_eq!(restored.gun_implant_shells("afs_bio_skullgun"), None);
        restored.set_bionic("afs_bio_skullgun", false)?;
        assert!(!restored.bionic_active("afs_bio_skullgun"));
        assert_eq!(restored.firing_weapon_id(), None);
        Ok(())
    }
}
