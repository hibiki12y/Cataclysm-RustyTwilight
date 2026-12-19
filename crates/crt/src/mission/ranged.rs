//! Select a usable starter load from the active catalog. Resolve the complete
//! combination before assigning ids, including for small custom data sets.

use anyhow::{ensure, Context, Result};
use crt_core::{AmmoStats, Catalog, GunStats, Item, World};

struct Kit {
    weapon: Item,
    magazine: Option<Item>,
    ammo: Item,
}

fn magazine_for(data: &Catalog, gun: &GunStats, ammo: &AmmoStats) -> Option<Item> {
    // A gun may accept several calibers but only a subset of magazines for
    // each. A caliber match alone does not guarantee that a magazine fits.
    gun.magazines
        .get(&ammo.ammo_type)?
        .iter()
        .filter_map(|id| {
            let item = data.item_kind(id)?;
            let mag = data.magazine_stats(item)?;
            // Use standard Glock and STANAG magazines when they fit. For
            // other guns prefer the smallest usable magazine over a drum.
            let standard = matches!(id.as_str(), "glockmag" | "stanag30");
            (mag.capacity >= gun.ammo_to_fire && mag.accepts_ammo(ammo))
                .then_some(((!standard, mag.capacity, id), item))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, item)| item)
}

fn choose_kit(data: &Catalog, id: &str, gun_mods: bool) -> Result<Kit> {
    let weapon = data
        .item_kind(id)
        .with_context(|| format!("unknown ranged weapon {id:?}"))?;
    let configured;
    let gun = if gun_mods {
        configured = data.configured_gun(weapon, &[]).ok();
        configured.as_deref()
    } else {
        data.gun_stats(weapon)
    }
    .with_context(|| format!("unsupported ranged weapon {id:?}"))?;
    ensure!(
        !gun.integral() || gun.clip_size >= gun.ammo_to_fire,
        "{id} cannot hold enough ammunition for one shot"
    );
    // Scenario choices override the caliber default. For example the BN
    // default for .223 is 5.56 NATO, but the AR-15 starter box is .223.
    let preferred_round = match id {
        "glock_19" => Some("9mm"),
        "ar15" => Some("223"),
        "shortbow" | "longbow" => Some("arrow_wood"),
        "remington_870" => Some("shot_00"),
        "sw_619" => Some("38_special"),
        _ => None,
    };
    let mut has_ammo = false;
    let kit = data
        .item_ids()
        .filter_map(|round_id| {
            let item = data.item_kind(round_id)?;
            let round = data.ammo_stats(item)?;
            if !gun.accepts_ammo(round)
                || data.definition_for_item(item)?.default_charges < gun.ammo_to_fire
            {
                return None;
            }
            has_ammo = true;
            // A cylinder with optional speedloaders is still integral. A bow
            // draws from the carried arrow stack on each shot.
            let magazine = if gun.integral() || gun.reload_and_shoot {
                None
            } else {
                Some(magazine_for(data, gun, round)?)
            };
            let key = (
                Some(round_id) != preferred_round,
                !round.default_for_type,
                round_id != round.ammo_type,
                data.explosion_stats(item).is_some(),
                round_id,
            );
            Some((
                key,
                Kit {
                    weapon,
                    magazine,
                    ammo: item,
                },
            ))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, kit)| kit);
    ensure!(has_ammo, "no compatible ammunition for {id}");
    kit.with_context(|| format!("no compatible magazine for {id}"))
}

pub(super) fn equip_kit(world: &mut World, data: &Catalog, id: &str) -> Result<()> {
    ensure!(
        world.ranged_enabled(),
        "a ranged kit requires ranged combat"
    );
    let kit = choose_kit(data, id, world.gun_mods_enabled())?;
    // A vehicle-mounted gun or an implanted weapon can have a valid
    // ammunition path yet be impossible to carry or wield. Leave the
    // initial inventory and its next physical id untouched on failure.
    let mut issued = world.clone();
    let weapon = issued
        .give_starting_item(kit.weapon)
        .with_context(|| format!("cannot issue ranged weapon {id}"))?;
    if let Some(magazine) = kit.magazine {
        issued.give_starting_item(magazine)?;
    }
    issued.give_starting_item(kit.ammo)?;
    if let Some(grenade) = data
        .item_kind("grenade")
        .filter(|&kind| data.explosion_stats(kind).is_some())
    {
        issued.give_starting_item(grenade)?;
    }
    issued.replace_starting_weapon(weapon)?;
    *world = issued;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crt_core::{Action, MapSpec, Outcome, Point, Survivor};
    use serde_json::json;

    fn world<'a>(data: &'a Catalog, floor: &str) -> World<'a> {
        let map: MapSpec = serde_json::from_value(json!({
            "fill_ter":floor, "rows":["...", "..."]
        }))
        .unwrap();
        let mut world = World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
    }

    /// Check the real starter packs in physical id order. Reload the pistol
    /// from the supplied box to verify that its magazine accepts the round.
    #[test]
    fn checkout_kits_start_unloaded_without_disturbing_existing_ids() {
        let data = crate::tests::catalog();
        for (id, magazine, ammo) in [
            ("glock_19", Some("glockmag"), "9mm"),
            ("glock_17", Some("glock17_17"), "9mm"),
            ("ar15", Some("stanag30"), "223"),
            ("m4a1", Some("stanag30"), "556"),
            ("shortbow", None, "arrow_wood"),
            ("longbow", None, "arrow_wood"),
            ("remington_870", None, "shot_00"),
            ("sw_619", None, "38_special"),
            ("sling", None, "pebble"),
        ] {
            let mut world = world(data, "t_floor");
            let ground = Point { x: 2, y: 0 };
            let existing = world.place_single_by_id(ground, "rock").unwrap();
            equip_kit(&mut world, data, id).unwrap();
            assert_eq!(world.elapsed_moves(), 0);
            assert_eq!(world.instance(existing).unwrap().position, Some(ground));
            assert_eq!(world.weapon_instance(), Some(existing + 1));
            let carried: Vec<_> = world
                .instances()
                .filter(|it| it.position.is_none())
                .map(|it| data.item_id(it.kind))
                .collect();
            let expected: Vec<_> = [Some(id), magazine, Some(ammo), Some("grenade")]
                .into_iter()
                .flatten()
                .collect();
            assert_eq!(carried, expected);
            let gun = world.wielded_ranged().unwrap();
            assert_eq!(gun.magazine_id, None);
            if id == "glock_19" {
                assert_eq!(gun.rounds, 0);
                assert_eq!(world.reload_cost(), Some(1830));
                assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
                let gun = world.wielded_ranged().unwrap();
                assert_eq!(gun.magazine_id, Some(existing + 2));
                assert_eq!(gun.rounds, 15);
                assert_eq!(gun.ammo, data.item_kind("9mm"));
            }
        }
    }

    /// Some weapons have real ammunition but only exist for a bionic,
    /// monster or vehicle. A failed start must not consume physical ids.
    #[test]
    fn nonportable_weapons_cannot_be_issued_to_a_survivor() {
        let data = crate::tests::catalog();
        let mut world = world(data, "t_floor");
        for id in ["bio_shotgun_gun", "howitzer_gun", "anomaly_thrown_rock"] {
            let err = equip_kit(&mut world, data, id).unwrap_err();
            assert!(format!("{err:#}").contains(id));
            assert_eq!(world.instances().count(), 0);
        }
        equip_kit(&mut world, data, "glock_19").unwrap();
        assert_eq!(world.weapon_instance(), Some(1));
    }

    /// A partial catalog may have no grenade, or declare its preferred round
    /// after the gun. Skip the unavailable caliber and undersized magazines.
    #[test]
    fn custom_kit_finds_a_complete_compatible_load_before_issuing_gear() {
        let data = Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GUN","id":"custom","ammo":["a","b"],"ammo_to_fire":2,
             "weight":"500 g","volume":"250 ml","magazines":[["a",["a_missing"]],["b",["wrong","short","box"]]]},
            {"type":"AMMO","id":"a","ammo_type":"a","count":10},
            {"type":"AMMO","id":"b","ammo_type":"b","count":10},
            {"type":"AMMO","id":"preferred","copy-from":"b"},
            {"type":"MAGAZINE","id":"wrong","capacity":2,"ammo_type":"a"},
            {"type":"MAGAZINE","id":"short","capacity":1,"ammo_type":"b"},
            {"type":"MAGAZINE","id":"box","capacity":8,"ammo_type":"b"},
            {"type":"ammunition_type","id":"b","default":"preferred"}
        ]).to_string()).unwrap();
        let mut world = world(&data, "floor");
        equip_kit(&mut world, &data, "custom").unwrap();
        let carried: Vec<_> = world.instances().map(|it| data.item_id(it.kind)).collect();
        assert_eq!(carried, ["custom", "box", "preferred"]);
    }

    /// Invalid starter combinations are reported before anything is handed
    /// out. A fitting magazine from an unrelated gun must not be substituted.
    #[test]
    fn unsupported_or_incomplete_kit_leaves_no_partial_inventory() {
        let data = Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"AMMO","id":"round","ammo_type":"custom","count":10},
            {"type":"MAGAZINE","id":"other","capacity":10,"ammo_type":"custom"},
            {"type":"GUN","id":"missing_ammo","clip_size":6,"ammo":"absent"},
            {"type":"GUN","id":"missing_mag","ammo":"custom","magazines":[["custom",["absent"]]]},
            {"type":"GUN","id":"small_clip","ammo":"custom","clip_size":1,"ammo_to_fire":2}
        ]).to_string()).unwrap();
        let mut world = world(&data, "floor");
        for id in [
            "unknown",
            "round",
            "missing_ammo",
            "missing_mag",
            "small_clip",
        ] {
            let err = equip_kit(&mut world, &data, id).unwrap_err();
            assert!(err.to_string().contains(id), "{err:#}");
            assert_eq!(world.instances().count(), 0);
            assert_eq!(world.weapon_instance(), None);
        }
    }
}
