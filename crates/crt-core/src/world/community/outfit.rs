//! Starting outfits for newly spawned residents (`N08:gear`) and item
//! classification for imported resident inventories (`N04:gear`).
//!
//! Reuses [`NpcGear`] (`weapon`, `worn`, `carried`) and `community/kit.rs`
//! directly — no second equipment slot table is introduced.
//!
//! All spawning rolls use a dedicated RNG stream derived from `(seed, id)` so
//! existing NPC strength, shop stock and restock streams never shift.
use anyhow::{ensure, Context, Result};

use super::{super::gates, random::TEAM, Npc, NpcGear, World};
use crate::{
    catalog::ItemDefinition, character::StartingItem, mapgen::FoundPiece, random::Random, Item,
};

/// Dedicated tag mixed into the outfit RNG stream.
const OUTFIT_TAG: u64 = 0x6f75_7466_6974_5f31;

/// BN `starting_clothes` default slot groups (in BN order).
const CLOTHING_SLOTS: &[&str] = &[
    "pants",
    "shirt",
    "underwear_top",
    "underwear_bottom",
    "underwear_feet",
    "shoes",
    "gloves",
    "coat",
    "vest",
    "masks",
    "glasses",
    "hat",
    "scarf",
    "storage",
    "holster",
    "belt",
    "wrist",
    "extra",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutfitSlot {
    Worn,
    Carried,
}

/// BN fallback weapon categories when a class has no `weapon_override`.
const WEAPON_FALLBACK_GROUPS: &[&str] = &[
    "npc_melee",
    "npc_pistol",
    "npc_rifle",
    "npc_shotgun",
    "npc_smg",
    "npc_gun",
];

/// True when an imported resident item is a weapon, ammo, or tool that must
/// stay in the resident's physical `NpcGear.carried` instead of being turned
/// into abstract trader `stock`.
pub(in crate::world) fn is_resident_gear(def: &ItemDefinition) -> bool {
    matches!(
        def.kind.as_str(),
        "GUN" | "AMMO" | "TOOL" | "TOOLMOD" | "MAGAZINE" | "COMESTIBLE_TOOL"
    ) || def.tool_capacity > 0
        || def.battery.is_some()
        || !def.weapon_categories.is_empty()
        || def.flags.contains("DURABLE_MELEE")
        || def
            .category
            .as_deref()
            .is_some_and(|c| c == "tools" || c.starts_with("tools_") || c == "weapons")
        || (!matches!(def.kind.as_str(), "COMESTIBLE" | "BOOK" | "GENERIC") && def.cutting > 0)
}

/// Insert one item directly into `items.cargo` at any simulation time without
/// using `give_starting_item` (which fails after `elapsed_moves > 0`).
/// Skips liquids and `NO_DROP` items that require a container.
fn spawn_stored_item(world: &mut World<'_>, kind: Item) -> Result<Option<u64>> {
    if world
        .item_definition(kind)
        .is_some_and(|def| def.liquid || def.flags.contains("NO_DROP"))
    {
        return Ok(None);
    }
    let id = world.insert_items(kind, 1, None)?;
    world.shelve(id);
    Ok(Some(id))
}

fn pick_group(world: &World<'_>, class_id: &str, slot: &str) -> Option<String> {
    let groups = &world.map.catalog().item_groups;
    let specific = format!("{class_id}_{slot}");
    if groups.contains(&specific) {
        return Some(specific);
    }
    let generic = if slot == "glasses" {
        "npc_eyes".to_owned()
    } else {
        format!("npc_{slot}")
    };
    groups.contains(&generic).then_some(generic)
}

impl World<'_> {
    /// Suppressing either part of a packaged outfit must not leave the
    /// contents loose in the survivor's inventory or in a worn slot.
    fn outfit_item_enabled(&self, id: &str) -> bool {
        let data = self.map.catalog();
        data.item_definition(id)
            .is_some_and(|def| !def.liquid && !def.flags.contains("NO_DROP"))
            && data.spawn_enabled(crate::SpawnKind::Item, id)
    }

    /// An item listed under worn_override may name the contents of a
    /// holster. The wearable part is the declared outer item.
    pub(super) fn outfit_holder(&self, group: &str, kind: Item) -> Option<Item> {
        let data = self.map.catalog();
        let name = data
            .item_groups
            .outfit_container(group, data.item_id(kind))?;
        data.item_kind(name)
            .filter(|&holder| self.resident_clothing(holder))
    }

    /// Keep a teammate's belt, sheath or tool and its contents together. The
    /// normal loot path already handles charged stacks and bottled liquids.
    /// Nest solids before shelving the outer item, so neither the survivor
    /// nor the companion owns a second loose copy of the contents.
    fn place_profession_supply(&mut self, mut piece: FoundPiece) -> Result<Vec<u64>> {
        let data = self.map.catalog();
        let Some(def) = data.item_definition(&piece.id) else {
            return Ok(Vec::new());
        };
        // A mod can exclude the holder without excluding its contents.
        // Skip the entire package before separating its children.
        if !self.outfit_item_enabled(&piece.id) {
            return Ok(Vec::new());
        }
        let solids = !def.count_by_charges
            && !def.preserves
            && piece
                .inside
                .iter()
                .all(|child| data.item_definition(&child.id).map_or(true, |d| !d.liquid));
        let children = if solids {
            std::mem::take(&mut piece.inside)
        } else {
            Vec::new()
        };
        let ids: Vec<_> = self
            .put_piece(self.player(), &piece)
            .into_iter()
            .flatten()
            .collect();
        if !children.is_empty() {
            ensure!(ids.len() == 1, "missing profession equipment holder");
            for child in children {
                for id in self.place_profession_supply(child)? {
                    self.nest(id, ids[0]);
                }
            }
        }
        Ok(ids)
    }

    /// Use the same draws and copy limits for every class. Only a newly
    /// created profession team reads the extra packaging and charge rolls.
    fn outfit_group(
        &mut self,
        group: &str,
        rolls: &mut Random,
        slot: OutfitSlot,
        team: bool,
    ) -> Result<Vec<u64>> {
        let data = self.map.catalog();
        let mut ids = Vec::new();
        if group == "EMPTY_GROUP" || !data.item_groups.contains(group) {
            return Ok(ids);
        }
        let limit = match slot {
            OutfitSlot::Worn => 4,
            OutfitSlot::Carried => 8,
        };
        let mut details = *rolls;
        let rows = data.roll_death_drops(Some(group), &[], rolls)?;
        if team {
            let mut pieces = data.cargo_group(group, &mut details)?.into_iter();
            for (_, count) in rows {
                for copy in 0..count {
                    let piece = pieces.next().context("missing profession equipment")?;
                    if copy < limit {
                        for id in self.place_profession_supply(piece)? {
                            self.shelve(id);
                            ids.push(id);
                        }
                    }
                }
            }
        } else {
            for (item, count) in rows {
                if let Some(kind) = data.item_kind(&item) {
                    // A mercenary wears the sheath, with its knife inside.
                    // The old campaign path keeps its original item numbers.
                    let holder = (slot == OutfitSlot::Worn
                        && self.scenario_outfits()
                        && !self.resident_clothing(kind))
                    .then(|| self.outfit_holder(group, kind))
                    .flatten();
                    // BN `starting_clothes` leaves out what nobody can wear.
                    if slot == OutfitSlot::Worn
                        && self.in_wave(gates::NPC_WORN_BLADES)
                        && !self.resident_clothing(kind)
                        && self.outfit_holder(group, kind).is_none()
                    {
                        continue;
                    }
                    if holder.is_some_and(|outer| {
                        !self.outfit_item_enabled(&item)
                            || !self.outfit_item_enabled(data.item_id(outer))
                    }) {
                        continue;
                    }
                    for _ in 0..count.min(limit) {
                        if let Some(outer) = holder {
                            // A quantity limit on the contents must not
                            // leave an empty holder in the player's pack.
                            let mut next = self.clone();
                            let id = next.insert_items(outer, 1, None)?;
                            let child = next.insert_items(kind, 1, None)?;
                            next.nest(child, id);
                            next.shelve(id);
                            *self = next;
                            ids.push(id);
                        } else {
                            ids.extend(spawn_stored_item(self, kind)?);
                        }
                    }
                }
            }
        }
        Ok(ids)
    }

    /// A profession's weapon group may put a loaded magazine inside its
    /// rifle. Resolve the same draw with its packaging and use the normal
    /// starting equipment checks for caliber, magazine fit and capacity.
    fn profession_weapon(
        &mut self,
        group: &str,
        kind: Item,
        mut rolls: Random,
    ) -> Result<Option<u64>> {
        let data = self.map.catalog();
        let magazine = data.magazine_stats(kind);
        if !self.ranged_enabled() || (magazine.is_none() && data.gun_stats(kind).is_none()) {
            return spawn_stored_item(self, kind);
        }
        let piece = data
            .cargo_group(group, &mut rolls)?
            .into_iter()
            .next()
            .context("missing profession weapon")?;
        let Some(gun) = data.item_kind(&piece.id).and_then(|k| data.gun_stats(k)) else {
            return spawn_stored_item(self, kind);
        };
        let holder = if magazine.is_some() {
            piece
                .inside
                .iter()
                .find(|p| p.id == data.item_id(kind))
                .context("missing profession magazine")?
        } else {
            &piece
        };
        let mut weapon = StartingItem {
            id: piece.id.clone(),
            count: 1,
            magazine: magazine.map(|_| holder.id.clone()),
            ..Default::default()
        };
        if let Some(rule) = holder.guns.iter().rev().find(|r| r.ammo_item.is_some()) {
            let capacity = magazine.map_or(gun.clip_size, |m| m.capacity);
            let [lo, hi] = rule.charges;
            let hi = if hi < 0 { i32::from(capacity) } else { hi };
            let lo = if lo < 0 { hi } else { lo.min(hi) };
            let rounds = lo as u32 + rolls.below(u64::from(hi.abs_diff(lo)) + 1) as u32;
            if rounds > 0 {
                weapon.ammo.clone_from(&rule.ammo_item);
                weapon.charges = Some(rounds);
            }
        }
        let ids = self.place_bn_stack(self.player(), &[weapon])?;
        ensure!(
            ids.len() == 1,
            "unexpected loose profession weapon contents"
        );
        self.shelve(ids[0]);
        Ok(Some(ids[0]))
    }

    /// Roll a newly spawned resident's starting weapon, worn clothes and
    /// carried items under `gates::NPC_STARTING_GEAR`.
    ///
    /// Returns `Ok(None)` for older waves or when the class groups produce no
    /// items. Never touches `npc.stock` or existing spawn/shop RNG streams.
    pub(super) fn roll_npc_outfit(
        &mut self,
        class_id: &str,
        npc: &Npc,
        seed: u64,
    ) -> Result<Option<NpcGear>> {
        if !self.in_wave(gates::NPC_STARTING_GEAR) {
            return Ok(None);
        }
        let mut rolls = Random(seed ^ OUTFIT_TAG ^ u64::from(npc.id));
        let overrides = self.map.catalog().npc_class_gear(class_id).cloned();
        let mut gear = NpcGear::default();
        let team = npc.template.starts_with(TEAM);

        // 1. Weapon (`weapon_override` or BN fallback category group).
        let weapon_group = overrides
            .as_ref()
            .and_then(|o| o.weapon_override.clone())
            .or_else(|| {
                let groups = &self.map.catalog().item_groups;
                WEAPON_FALLBACK_GROUPS
                    .iter()
                    .find(|g| groups.contains(g))
                    .map(|g| (*g).to_owned())
            });
        if let Some(group) = weapon_group.filter(|g| g != "EMPTY_GROUP") {
            if self.map.catalog().item_groups.contains(&group) {
                // Reading the weapon's modifiers must not advance the stream
                // used for the rest of the outfit.
                let weapon_rolls = rolls;
                let dropped = self
                    .map
                    .catalog()
                    .roll_death_drops(Some(&group), &[], &mut rolls)?;
                if let Some((item_id, _)) = dropped.into_iter().next() {
                    if let Some(kind) = self.map.catalog().item_kind(&item_id) {
                        gear.weapon = if team {
                            self.profession_weapon(&group, kind, weapon_rolls)?
                        } else {
                            spawn_stored_item(self, kind)?
                        };
                    }
                }
            }
        }

        // 2. Worn clothing (`worn_override` or standard BN clothing slots).
        if let Some(group) = overrides.as_ref().and_then(|o| o.worn_override.as_deref()) {
            gear.worn = self.outfit_group(group, &mut rolls, OutfitSlot::Worn, team)?;
        } else {
            for slot in CLOTHING_SLOTS {
                let Some(group) = pick_group(self, class_id, slot) else {
                    continue;
                };
                let rolled = self
                    .map
                    .catalog()
                    .roll_death_drops(Some(&group), &[], &mut rolls)?;
                if let Some(kind) = rolled
                    .first()
                    .and_then(|(id, _)| self.map.catalog().item_kind(id))
                {
                    gear.worn.extend(spawn_stored_item(self, kind)?);
                }
            }
        }

        // 3. Carried items (`carry_override` or default lighter).
        if let Some(group) = overrides.as_ref().and_then(|o| o.carry_override.as_deref()) {
            gear.carried = self.outfit_group(group, &mut rolls, OutfitSlot::Carried, team)?;
        } else if let Some(kind) = self.map.catalog().item_kind("lighter") {
            gear.carried.extend(spawn_stored_item(self, kind)?);
        }

        let has_any = gear.ids().next().is_some();
        Ok(has_any.then_some(gear))
    }

    #[cfg(test)]
    pub(in crate::world) fn clear_npc_gear(&mut self, id: u32) {
        if let Some(gear) = self.npc_mut(id).gear.take() {
            for item_id in gear.ids() {
                self.items.discard_cargo(item_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, Cell, Map, Point, Survivor, Wave};

    fn crew(classes: &[String]) -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 5, 5, vec![floor; 25]),
            Point { x: 2, y: 2 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w.start_profession_followers(classes, 42, None, false)
            .unwrap();
        w
    }

    fn find_gear(w: &World<'_>, ids: &[u64], kind: &str) -> u64 {
        ids.iter()
            .copied()
            .find(|&id| w.item_id(w.cargo_item(id).unwrap().kind) == kind)
            .unwrap_or_else(|| panic!("missing companion item {kind}"))
    }

    fn only_child(w: &World<'_>, parent: u64, kind: &str) -> u64 {
        let mut contents = w.nested(parent);
        let child = contents.next().unwrap();
        assert_eq!(child.parent, parent);
        assert_eq!(w.item_id(child.kind), kind);
        assert!(contents.next().is_none());
        assert!(w.cargo_item(child.id).is_none() && w.instance(child.id).is_none());
        child.id
    }

    /// The shooter must wield the outer rifle, with the actual 75-round drum
    /// still installed after reloading. The thief keeps the usual crowbar.
    #[test]
    fn heist_crew_keeps_the_loaded_rifle_and_its_magazine() {
        let jobs = data().character_catalog().unwrap().professions;
        let classes = &jobs["heist_crew"].npcs;
        let check = |w: &World<'_>| {
            let shooter = w.npc(1).unwrap().gear.as_ref().unwrap();
            let rifle = shooter.weapon.unwrap();
            assert_eq!(w.item_id(w.cargo_item(rifle).unwrap().kind), "aksemi");
            let load = w.mounted_load(rifle);
            let (holder, magazine) = load.magazine.unwrap();
            assert_ne!(holder, rifle);
            assert_eq!(w.item_id(magazine), "akdrum75");
            assert!(w.cargo_item(holder).is_none() && w.instance(holder).is_none());
            assert_eq!(
                load.rounds,
                Some((data().item_kind("762_m43").unwrap(), 75))
            );
            assert_eq!((shooter.worn.len(), shooter.carried.len()), (10, 5));
            // The source gives the shooter a separate pack of NATO rounds.
            // Its count and caliber are independent of the installed drum.
            let spare = find_gear(w, &shooter.carried, "762_51");
            assert_eq!(w.cargo_loose_rounds(spare), Some(150));
            let thief = w.npc(2).unwrap().gear.as_ref().unwrap();
            assert_eq!(
                w.item_id(w.cargo_item(thief.weapon.unwrap()).unwrap().kind),
                "crowbar"
            );
            (rifle, holder, spare)
        };
        let mut original = crew(classes);
        let ids = check(&original);
        original.advance_time(100).unwrap();
        let saved = original.snapshot().unwrap();
        let mut restored = crew(classes);
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(check(&restored), ids);
    }

    /// The hunter's spare rounds and knife belong inside worn equipment.
    /// Compare the physical ids before play and after a first-turn reload.
    #[test]
    fn hunter_keeps_ammunition_and_knife_inside_their_holders() {
        let classes = ["NC_PROF_NEIGHBORHOOD_HUNTER".into()];
        let check = |w: &World<'_>| {
            let gear = w.npc(1).unwrap().gear.as_ref().unwrap();
            let bandolier = find_gear(w, &gear.worn, "bandolier_rifle");
            let ammo = only_child(w, bandolier, "3006");
            assert_eq!(w.items.portion_of(ammo), Some(16));
            let sheath = find_gear(w, &gear.worn, "sheath");
            let knife = only_child(w, sheath, "knife_hunting");
            (bandolier, ammo, sheath, knife)
        };
        let mut original = crew(&classes);
        let ids = check(&original);
        original.advance_time(100).unwrap();
        let saved = original.snapshot().unwrap();
        let mut restored = crew(&classes);
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(check(&restored), ids);
    }

    /// Both professions issue an arc welder with a charged cell inside.
    /// Ask the tool's power lookup to find that exact cell after restoration.
    #[test]
    fn profession_welders_keep_a_usable_charged_cell() {
        let check = |w: &World<'_>| {
            let gear = w.npc(1).unwrap().gear.as_ref().unwrap();
            let welder = find_gear(w, &gear.carried, "welder");
            let cell = only_child(w, welder, "medium_battery_cell");
            assert_eq!(w.inner_cells(welder).collect::<Vec<_>>(), [(cell, 500)]);
            (welder, cell)
        };
        for class in ["NC_PROF_NEIGHBORHOOD_MECHANIC", "NC_PROF_GANG_SCRAPPER_2"] {
            let classes = [class.into()];
            let mut original = crew(&classes);
            let ids = check(&original);
            original.advance_time(100).unwrap();
            let saved = original.snapshot().unwrap();
            let mut restored = crew(&classes);
            restored
                .restore_snapshot(&saved, |_| unreachable!())
                .unwrap();
            assert_eq!(check(&restored), ids);
        }
    }

    /// Roll the same mixed class group both ways. Extra draws for the
    /// teammate's nested tools and drinks must not change ordinary residents
    /// or the random sequence used to dress the rest of the character.
    #[test]
    fn mixed_profession_supplies_keep_the_ordinary_outfit_stream() {
        let mut w = crew(&[]);
        let group = "NC_PROF_NEIGHBORHOOD_MECHANIC_carry";
        let mut ordinary = Random(42);
        let mut team = ordinary;
        let plain = w
            .outfit_group(group, &mut ordinary, OutfitSlot::Carried, false)
            .unwrap();
        let packed = w
            .outfit_group(group, &mut team, OutfitSlot::Carried, true)
            .unwrap();
        assert_eq!(ordinary, team);
        let loose = find_gear(&w, &plain, "medium_battery_cell");
        assert_eq!(w.cargo_charge(loose), Some(0));
        let belt = find_gear(&w, &plain, "tool_belt");
        assert!(w.nested(belt).next().is_none());
        assert!(plain.iter().all(|&id| w.cargo_contents(id).is_none()));
        let belt = find_gear(&w, &packed, "tool_belt");
        let tools: Vec<_> = w.nested(belt).map(|i| w.item_id(i.kind)).collect();
        assert_eq!(tools, ["wrench", "screwdriver"]);
        assert!(packed
            .iter()
            .filter_map(|&id| w.cargo_contents(id))
            .any(|liquid| w.item_id(liquid.kind) == "beer" && liquid.charges == 1));
    }

    /// A direct weapon entry puts its rounds into the rifle itself. Check
    /// that the hunter's shoulder strap never becomes a detachable magazine.
    #[test]
    fn neighborhood_hunter_loads_the_integral_rifle() {
        let w = crew(&["NC_PROF_NEIGHBORHOOD_HUNTER".into()]);
        let rifle = w.npc(1).unwrap().gear.as_ref().unwrap().weapon.unwrap();
        assert_eq!(
            w.item_id(w.cargo_item(rifle).unwrap().kind),
            "remington_700"
        );
        let load = w.mounted_load(rifle);
        assert!(load.magazine.is_none());
        assert_eq!(load.rounds, Some((data().item_kind("3006").unwrap(), 4)));
    }

    /// `spawn_stored_item` must skip liquids/uncontainerized items cleanly
    /// instead of failing mid-game `spawn_npc`.
    #[test]
    fn spawn_stored_item_skips_liquids_cleanly() {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 3, 3, vec![floor; 9]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
            .unwrap();
        let water = data.item_kind("water").unwrap();
        assert_eq!(spawn_stored_item(&mut w, water).unwrap(), None);
        assert!(w.items.cargo.is_empty());
    }
}
