//! Auxiliary barrel support (`I16:aux`, `src/item.cpp`, `src/ranged.cpp`):
//! select, load, unload, persist, and fire an installed `GUNMOD` that carries
//! `gun_data` independently of its parent weapon.

use super::super::ammunition::Load;
use super::World;
use crate::catalog::AuxiliaryGun;
use crate::world::gates;
use crate::{Item, Outcome, ShotStats};
use anyhow::{ensure, Result};

/// Prefix stored in `items.ammo.modes` when an auxiliary barrel is selected.
pub(in crate::world) const AUX_MODE_PREFIX: &str = "AUX:";

/// Runtime view of one installed auxiliary barrel on a weapon.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuxiliaryState {
    pub mod_id: u64,
    pub kind: Item,
    pub ammo: Option<Item>,
    pub rounds: u16,
    pub capacity: u16,
    pub skill: String,
}

pub(in crate::world) fn parse_aux_mode(mode: &str) -> Option<u64> {
    mode.strip_prefix(AUX_MODE_PREFIX)?.parse::<u64>().ok()
}

pub(in crate::world) fn format_aux_mode(mod_id: u64) -> String {
    format!("{AUX_MODE_PREFIX}{mod_id}")
}

impl World<'_> {
    pub fn auxiliary_guns_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_GUN_AUXILIARY_AUX)
    }

    /// The rounds that an imported underbarrel gun holds: `Some(None)` for an
    /// empty part and None for a load that the part cannot hold.
    pub(in crate::world) fn starting_barrel(
        &self,
        kind: Item,
        part: &crate::character::StartingItem,
    ) -> Option<Option<Load>> {
        let charges = part.charges.unwrap_or_default();
        let Some(ammo) = &part.ammo else {
            return (charges == 0).then_some(None);
        };
        let data = self.map.catalog();
        let aux = data.gun_mod_stats(kind)?.auxiliary.as_ref()?;
        let ammo = data.item_kind(ammo)?;
        let fits = self.auxiliary_guns_enabled()
            && data.ammo_stats(ammo).map(|a| a.ammo_type.as_str()) == aux.ammo.as_deref()
            && (1..=u32::from(aux.clip_size)).contains(&charges);
        fits.then_some(Some(Load {
            ammo,
            rounds: charges as u16,
        }))
    }

    /// Return the `AuxiliaryGun` definition for an installed mod on `weapon`.
    pub(in crate::world) fn auxiliary_spec(
        &self,
        weapon: u64,
        mod_id: u64,
    ) -> Option<(Item, &AuxiliaryGun)> {
        if !self.auxiliary_guns_enabled() {
            return None;
        }
        let kind = self.gun_mods(weapon).find(|&(id, _)| id == mod_id)?.1;
        let aux = self.map.catalog().gun_mod_stats(kind)?.auxiliary.as_ref()?;
        Some((kind, aux))
    }

    /// Installed auxiliary barrels on `weapon`, in installation order.
    pub fn auxiliary_guns(&self, weapon: u64) -> Vec<AuxiliaryState> {
        if !self.auxiliary_guns_enabled() {
            return Vec::new();
        }
        self.gun_mods(weapon)
            .filter_map(|(mod_id, kind)| {
                let aux = self.map.catalog().gun_mod_stats(kind)?.auxiliary.as_ref()?;
                let load = self.items.ammo.loads.get(&mod_id);
                Some(AuxiliaryState {
                    mod_id,
                    kind,
                    ammo: load.map(|l| l.ammo),
                    rounds: load.map_or(0, |l| l.rounds),
                    capacity: aux.clip_size,
                    skill: aux.skill.clone(),
                })
            })
            .collect()
    }

    /// Return the currently selected auxiliary barrel for `weapon`, if any.
    pub fn selected_auxiliary(&self, weapon: u64) -> Option<AuxiliaryState> {
        if !self.auxiliary_guns_enabled() {
            return None;
        }
        let mod_id = parse_aux_mode(self.items.ammo.modes.get(&weapon)?)?;
        self.auxiliary_guns(weapon)
            .into_iter()
            .find(|a| a.mod_id == mod_id)
    }

    /// Select an installed auxiliary barrel on `weapon` (`None` returns to
    /// the parent weapon's `DEFAULT` mode).
    pub(in crate::world) fn select_auxiliary(
        &mut self,
        weapon: u64,
        mod_id: Option<u64>,
    ) -> Result<()> {
        ensure!(
            self.auxiliary_guns_enabled() && self.hp > 0,
            "auxiliary barrels disabled"
        );
        match mod_id {
            None => {
                if self
                    .items
                    .ammo
                    .modes
                    .get(&weapon)
                    .is_some_and(|m| parse_aux_mode(m).is_some())
                {
                    self.items.ammo.modes.remove(&weapon);
                }
            }
            Some(mid) => {
                ensure!(
                    self.auxiliary_spec(weapon, mid).is_some(),
                    "unknown auxiliary barrel"
                );
                self.items.isolate(weapon);
                self.items.ammo.modes.insert(weapon, format_aux_mode(mid));
            }
        }
        Ok(())
    }

    /// Load loose matching ammo from the survivor's inventory into the
    /// auxiliary barrel `mod_id` on `weapon` without touching the parent gun.
    /// Returns the rounds and the move cost, which the caller spends.
    pub(in crate::world) fn load_auxiliary(
        &mut self,
        weapon: u64,
        mod_id: u64,
    ) -> Result<(u16, u32), Outcome> {
        if !self.auxiliary_guns_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        let (_, aux) = self.auxiliary_spec(weapon, mod_id).ok_or(Outcome::NoGun)?;
        let Some(ammo_type) = aux.ammo.as_deref() else {
            return Err(Outcome::NoAmmo);
        };
        if aux.clip_size == 0 {
            return Err(Outcome::NoMagazine);
        }
        let existing = self.items.ammo.loads.get(&mod_id).copied();
        let current_rounds = existing.map_or(0, |l| l.rounds);
        if current_rounds >= aux.clip_size {
            return Err(Outcome::MagazineFull);
        }
        let need = aux.clip_size - current_rounds;
        let gun = aux.as_gun_stats();
        let data = self.map.catalog();
        let compatible = |kind: Item| {
            data.ammo_stats(kind)
                .is_some_and(|a| a.ammo_type == ammo_type)
                && existing.map_or(true, |l| l.ammo == kind)
        };
        let source = self
            .instances()
            .filter(|it| it.position.is_none() && !it.equipped && compatible(it.kind))
            .map(|it| (it.id, it.kind, self.loose_rounds(it.id).unwrap_or(1)))
            .next()
            .ok_or(Outcome::NoAmmo)?;
        let take = need.min(source.2);
        let ammo_item = source.1;
        let source_id = source.0;
        let strength = self.survivor.map_or(8, |s| s.strength);
        let handling = self.round_handling(ammo_item, take);
        let moves = (100 + handling).saturating_add(gun.reload_cost(strength, handling));
        self.spend_loose(source_id, take);
        self.items.ammo.loads.insert(
            mod_id,
            Load {
                ammo: ammo_item,
                rounds: current_rounds + take,
            },
        );
        Ok((take, moves))
    }

    /// Unload all rounds from auxiliary barrel `mod_id` onto the survivor's
    /// square and remove its load record.
    pub(in crate::world) fn unload_auxiliary(
        &mut self,
        weapon: u64,
        mod_id: u64,
    ) -> Result<u16, Outcome> {
        if !self.auxiliary_guns_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        if self.auxiliary_spec(weapon, mod_id).is_none() {
            return Err(Outcome::NoGun);
        }
        let Some(load) = self.items.ammo.loads.remove(&mod_id) else {
            return Err(Outcome::NoAmmo);
        };
        let ammo_id = self.item_id(load.ammo).to_owned();
        if self
            .make_product(
                &ammo_id,
                u32::from(load.rounds),
                self.player,
                None,
                &mut Vec::new(),
            )
            .is_err()
        {
            self.items.ammo.loads.insert(mod_id, load);
            return Err(Outcome::Blocked);
        }
        Ok(load.rounds)
    }

    /// Reload for the wielded gun: the selected barrel, or else the first
    /// barrel that takes rounds when the gun itself takes none.
    pub(in crate::world) fn reload_auxiliary_first(&mut self) -> Option<Result<u32, Outcome>> {
        let weapon = self.weapon_instance()?;
        let selected = self.selected_auxiliary(weapon)?.mod_id;
        Some(
            self.load_auxiliary(weapon, selected)
                .map(|(_, moves)| moves),
        )
    }

    /// Load the first barrel that can take rounds.
    pub(in crate::world) fn reload_any_auxiliary(&mut self) -> Option<u32> {
        let weapon = self.weapon_instance()?;
        self.auxiliary_guns(weapon)
            .into_iter()
            .find_map(|aux| self.load_auxiliary(weapon, aux.mod_id).ok())
            .map(|(_, moves)| moves)
    }

    /// Unload the selected barrel, else any loaded one.
    pub(in crate::world) fn unload_barrel(&mut self, selected_only: bool) -> Option<u32> {
        let weapon = self.weapon_instance()?;
        let barrel = match self.selected_auxiliary(weapon) {
            Some(aux) => aux,
            None if selected_only => return None,
            None => self
                .auxiliary_guns(weapon)
                .into_iter()
                .find(|a| a.rounds > 0)?,
        };
        self.unload_auxiliary(weapon, barrel.mod_id).ok()?;
        Some(100)
    }

    /// Shot statistics when firing the auxiliary barrel `mod_id`: uses the
    /// auxiliary gun's own range, damage, dispersion, loudness, and ammo —
    /// never the parent weapon's.
    pub fn auxiliary_shot_stats(&self, weapon: u64, mod_id: u64) -> Option<ShotStats> {
        let (_, aux) = self.auxiliary_spec(weapon, mod_id)?;
        let load = self.items.ammo.loads.get(&mod_id)?;
        let strength = self.survivor.map_or(8, |s| s.strength);
        self.map
            .catalog()
            .configured_shot(&aux.as_gun_stats(), load.ammo, strength)
    }

    /// Consume one round from auxiliary barrel `mod_id`, removing the load
    /// entry when empty.
    pub(in crate::world) fn consume_auxiliary_round(&mut self, mod_id: u64) -> Option<Item> {
        let load = self.items.ammo.loads.get_mut(&mod_id)?;
        let ammo = load.ammo;
        load.rounds = load.rounds.saturating_sub(1);
        if load.rounds == 0 {
            self.items.ammo.loads.remove(&mod_id);
        }
        Some(ammo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"target","by_mood":"target"},
            {"type":"MONSTER","id":"mon_dummy","name":"dummy","default_faction":"target",
             "hp":100,"speed":100,"aggression":-100,"morale":100,"vision_day":10,"vision_night":10,
             "melee_dice":0,"volume":"62500 ml","flags":["SEES","IMMOBILE"]},
            {"type":"AMMO","id":"ammo_rifle","name":"rifle round","symbol":"=","ammo_type":"rifle_t",
             "weight":"10 g","volume":"10 ml","range":30,"damage":{"damage_type":"bullet","amount":40},
             "dispersion":10,"recoil":50,"loudness":100,"count":10,"stack_size":10},
            {"type":"AMMO","id":"ammo_aux","name":"aux shell","symbol":"=","ammo_type":"aux_t",
             "weight":"50 g","volume":"50 ml","range":6,"damage":{"damage_type":"bullet","amount":12},
             "dispersion":200,"recoil":150,"loudness":80,"count":4,"stack_size":4},
            {"type":"MAGAZINE","id":"mag_rifle","name":"rifle mag","symbol":"#","ammo_type":["rifle_t"],
             "capacity":10,"weight":"100 g","volume":"250 ml","reload_time":100,"count":0},
            {"type":"GUN","id":"parent_rifle","name":"parent rifle","symbol":"(","skill":"rifle",
             "ammo":["rifle_t"],"range":0,"ranged_damage":{"damage_type":"bullet","amount":0},
             "dispersion":100,"durability":8,"weight":"2000 g","volume":"2 L",
             "valid_mod_locations":[["underbarrel",1]],
             "magazines":[["rifle_t",["mag_rifle"]]]},
            {"type":"GUNMOD","id":"aux_shotgun","name":"aux shotgun","symbol":":",
             "location":"underbarrel","weight":"800 g","volume":"500 ml","install_time":"1 m",
             "gun_data":{"ammo":"aux_t","skill":"shotgun","range":2,
                         "ranged_damage":{"damage_type":"bullet","amount":5},
                         "dispersion":300,"durability":8,"clip_size":2,"reload":100}},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn setup(data: &Catalog, wave: Option<Wave>) -> World<'_> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 10],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(7);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        w
    }

    /// Checks that an auxiliary barrel is loaded separately from the parent
    /// gun, overrides shot stats (damage, range, ammo) when selected, and
    /// persists both its loaded state and selection across snapshots.
    #[test]
    fn auxiliary_barrel_loads_fires_with_own_stats_and_roundtrips() {
        let data = catalog();
        let mut w = setup(&data, Some(Wave::CURRENT));
        let rifle = w.place_single_by_id(at(1, 0), "parent_rifle").unwrap();
        w.apply(Action::Pickup(rifle));
        w.apply(Action::ToggleInstance(rifle));
        let aux_item = data.item_kind("aux_shotgun").unwrap();
        let mod_id = w.insert_raw_items(aux_item, 1, None).unwrap();
        w.install_mod(rifle, mod_id);

        // Pick up loose aux shells and load the auxiliary barrel independently.
        let shells = w.place_single_by_id(at(1, 0), "ammo_aux").unwrap();
        w.apply(Action::Pickup(shells));
        let aux_list = w.auxiliary_guns(rifle);
        assert_eq!(aux_list.len(), 1);
        assert_eq!(aux_list[0].rounds, 0);
        assert_eq!(aux_list[0].capacity, 2);

        let loaded = w.load_auxiliary(rifle, mod_id).unwrap();
        assert_eq!(loaded.0, 2);
        assert_eq!(w.auxiliary_guns(rifle)[0].rounds, 2);
        // Parent weapon has no magazine loaded.
        assert!(w.wielded_ranged().unwrap().ammo.is_none());

        // Select via cycle_fire_mode and verify auxiliary shot stats.
        assert!(w.can_cycle_fire_mode());
        w.cycle_fire_mode().unwrap();
        let selected = w.selected_auxiliary(rifle).unwrap();
        assert_eq!(selected.mod_id, mod_id);
        let shot = w.auxiliary_shot_stats(rifle, mod_id).unwrap();
        assert_eq!(shot.range, 8); // ammo_aux(6) + aux_shotgun(2)
        assert_eq!(shot.damage[0].amount, 17); // ammo_aux(12) + aux_shotgun(5)
        assert_eq!(w.item_id(selected.ammo.unwrap()), "ammo_aux");

        // Snapshot round-trip keeps both selection and loaded rounds.
        let saved = w.snapshot().unwrap();
        let mut restored = setup(&data, Some(Wave::CURRENT));
        restored
            .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
            .unwrap();
        let r_selected = restored.selected_auxiliary(rifle).unwrap();
        assert_eq!(r_selected.mod_id, mod_id);
        assert_eq!(r_selected.rounds, 2);
        assert_eq!(restored.item_id(r_selected.ammo.unwrap()), "ammo_aux");

        // Consuming one round decrements only the auxiliary barrel.
        assert_eq!(
            restored
                .consume_auxiliary_round(mod_id)
                .map(|a| restored.item_id(a)),
            Some("ammo_aux")
        );
        assert_eq!(restored.auxiliary_guns(rifle)[0].rounds, 1);

        // Unloading removes the load entry cleanly.
        assert_eq!(restored.unload_auxiliary(rifle, mod_id).unwrap(), 1);
        assert_eq!(restored.auxiliary_guns(rifle)[0].rounds, 0);
        assert!(restored.auxiliary_guns(rifle)[0].ammo.is_none());
    }

    /// Checks that firing a selected auxiliary barrel through `Action::Shoot`
    /// works even when the parent rifle is unloaded, consumes only the
    /// auxiliary round, uses the auxiliary barrel's range/damage/ammo, and
    /// does not panic or overwrite stats with the parent gun's.
    #[test]
    fn auxiliary_barrel_fires_with_unloaded_parent_rifle() {
        let data = catalog();
        let mut w = setup(&data, Some(Wave::CURRENT));
        let rifle = w.place_single_by_id(at(1, 0), "parent_rifle").unwrap();
        w.apply(Action::Pickup(rifle));
        w.apply(Action::ToggleInstance(rifle));
        let aux_item = data.item_kind("aux_shotgun").unwrap();
        let mod_id = w.insert_raw_items(aux_item, 1, None).unwrap();
        w.install_mod(rifle, mod_id);
        let shells = w.place_single_by_id(at(1, 0), "ammo_aux").unwrap();
        w.apply(Action::Pickup(shells));
        assert_eq!(w.load_auxiliary(rifle, mod_id).unwrap().0, 2);
        w.cycle_fire_mode().unwrap();
        assert!(w.wielded_ranged().unwrap().ammo.is_none());

        let target = at(3, 0);
        w.spawn_monster(target, "mon_dummy").unwrap();
        let preview = w.shot_preview(target).unwrap();
        assert_eq!(preview.range, 8);
        assert_eq!(preview.shots, 1);

        let before_aux = w.auxiliary_guns(rifle)[0].rounds;
        let _ = w.apply(Action::Shoot(target));
        assert_eq!(w.auxiliary_guns(rifle)[0].rounds, before_aux - 1);
        assert!(w.wielded_ranged().unwrap().ammo.is_none());
    }

    /// Checks that auxiliary barrels are disabled on waves before
    /// `gates::ITEMS_GUN_AUXILIARY_AUX`.
    #[test]
    fn auxiliary_barrels_are_gated_on_wave() {
        let data = catalog();
        let earlier = Wave::of_release("0.209.0").unwrap();
        let mut w = setup(&data, Some(earlier));
        let rifle = w.place_single_by_id(at(1, 0), "parent_rifle").unwrap();
        w.apply(Action::Pickup(rifle));
        w.apply(Action::ToggleInstance(rifle));
        let aux_item = data.item_kind("aux_shotgun").unwrap();
        let mod_id = w.insert_raw_items(aux_item, 1, None).unwrap();
        w.install_mod(rifle, mod_id);
        assert!(w.auxiliary_guns(rifle).is_empty());
        assert!(!w.can_cycle_fire_mode());
        assert!(w.select_auxiliary(rifle, Some(mod_id)).is_err());
    }
}
