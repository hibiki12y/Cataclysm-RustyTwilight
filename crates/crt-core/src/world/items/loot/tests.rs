//! The loading and the room of vehicle cargo, with the checkout data.
use super::{LootRule, Room};
use crate::{mapgen::FoundPiece, random::Random, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A campaign with all rules that change a new item.
fn world(wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.prepare_gun_wear().unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w
}

fn now() -> World<'static> {
    world(Some(Wave::CURRENT))
}

/// One object in the cargo.
#[derive(Debug, Eq, PartialEq)]
struct Stored {
    item: String,
    charges: Option<u32>,
    load: Option<(String, u16)>,
    magazine: Option<String>,
    contents: Option<(String, u16)>,
    damage: u32,
    fitted: bool,
    volume: u64,
}

fn describe(w: &World<'_>, id: u64) -> Stored {
    let batch = w.items.cargo[&id];
    let name = |kind| w.item_id(kind).to_owned();
    let installed = w.items.ammo.installed.get(&id);
    let holder = installed.map_or(id, |mag| mag.id);
    Stored {
        item: name(batch.kind),
        charges: batch
            .stored_charges
            .or_else(|| w.items.portions.get(&id).map(|&n| n.into())),
        load: w
            .items
            .ammo
            .loads
            .get(&holder)
            .map(|l| (name(l.ammo), l.rounds)),
        magazine: installed.map(|mag| name(mag.batch.kind)),
        contents: batch.contents.map(|s| (name(s.kind), s.charges)),
        damage: batch.damage,
        fitted: w.items.alterations.get(&id).is_some_and(|a| a.fitted),
        volume: w.cargo_size(id).unwrap(),
    }
}

fn room(free_ml: u64) -> Room {
    Room {
        free_ml,
        slots: Room::SLOTS,
    }
}

const BIG: u64 = 1_000_000;

fn stow(
    w: &mut World<'_>,
    piece: FoundPiece,
    chances: (u8, u8),
    room: &mut Room,
    rng: &mut Random,
) -> Vec<u64> {
    let rule = LootRule {
        ammo: chances.0,
        magazine: chances.1,
        found: false,
    };
    w.stow_loot(piece, rule, room, rng).unwrap()
}

/// The one object that an explicit item of a vehicle row becomes.
fn one(id: &str, ammo: u8, magazine: u8, seed: u64) -> Stored {
    let mut w = now();
    let mut rng = Random(seed);
    let piece = data().cargo_item(id, &mut rng).unwrap();
    let ids = stow(&mut w, piece, (ammo, magazine), &mut room(BIG), &mut rng);
    assert_eq!(ids.len(), 1, "{id}");
    describe(&w, ids[0])
}

fn load(ammo: &str, rounds: u16) -> Option<(String, u16)> {
    Some((ammo.into(), rounds))
}

/// Draw every vehicle item and group before and after the cargo ship arrived.
/// Keep both seeded draws so a new group cannot hide a loose liquid in an old one.
#[test]
fn every_row_can_be_made() {
    let cars = data().vehicle_catalog().unwrap();
    let before = Wave::try_from(crate::gates::W_FLOATING_CARGO_SHIP - 1).unwrap();
    check_rows(cars.of_wave(Some(before)), (232, 118));
    check_rows(cars, (233, 136));
}

fn check_rows(cars: &crate::vehicles::VehicleCatalog, expected: (usize, usize)) {
    let data = data();
    let (mut ids, mut groups) = (
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
    );
    for prototype in cars.prototypes().values() {
        for entry in prototype.loot().unwrap() {
            ids.extend(entry.items);
            groups.extend(entry.groups);
        }
    }
    assert_eq!((ids.len(), groups.len()), expected);
    let mut rng = Random(3);
    let mut pieces = Vec::new();
    for id in &ids {
        pieces.push(data.cargo_item(id, &mut rng).unwrap());
    }
    for group in &groups {
        assert!(data.has_cargo_group(group), "{group}");
        for _ in 0..20 {
            pieces.extend(data.cargo_group(group, &mut rng).unwrap());
        }
    }
    for piece in pieces {
        let mut puts = Vec::new();
        super::separate(data, &piece, None, &mut puts);
        for put in puts {
            assert!(data.item_kind(&put.gear.id).is_some(), "{}", put.gear.id);
            // A chemical tank is a magazine. Vehicle loading extracts its
            // ammunition before separating the remaining package contents.
            if put.loose {
                let mut w = now();
                let ids = stow(&mut w, piece.clone(), (0, 0), &mut room(BIG), &mut rng);
                assert_eq!(ids.len(), 1, "{piece:?}");
                let tank = describe(&w, ids[0]);
                assert_eq!(tank.item, "pressurized_tank_chem");
                assert_eq!(tank.load, load(&put.gear.id, 800));
            }
        }
    }
}

/// A drink or sauce comes in its default container, filled as BN's
/// in_container fills it: floor(capacity * stack_size / volume).
#[test]
fn liquids_fill_their_default_container() {
    for (id, vessel, charges) in [
        ("cola", "can_drink", 1),
        ("lemonade", "bottle_plastic", 2),
        ("irish_coffee", "bottle_glass", 3),
        ("vodka", "bottle_glass", 21),
        ("ketchup", "condiment_bottle_unsealed", 32),
        ("mustard", "condiment_bottle_unsealed", 96),
        ("disinfectant", "bottle_plastic_small", 10),
        ("dayquil", "bottle_plastic_small", 5),
    ] {
        let stored = one(id, 0, 0, 1);
        assert_eq!(
            (stored.item.as_str(), stored.contents),
            (vessel, load(id, charges))
        );
    }
}

/// The chemicals name a magazine as their container. BN puts them in as they
/// are, so the tank holds the default 800 rounds.
#[test]
fn chemicals_load_their_tank() {
    for id in ["gas_insecticidal", "gas_fungicidal", "foamcrete_slurry"] {
        let stored = one(id, 0, 0, 1);
        assert_eq!(stored.item, "pressurized_tank_chem");
        assert_eq!(stored.load, load(id, 800));
    }
}

/// item::item loads a magazine with `count`, so belts come loaded without an
/// `ammo` chance, and the chance does not refill a loaded one.
#[test]
fn belts_start_with_their_count() {
    for ammo in [0, 100] {
        assert_eq!(one("belt308", ammo, 0, 1).load, load("762_51", 100));
        assert_eq!(one("belt50", ammo, 0, 1).load, load("50bmg", 100));
    }
}

/// item::volume of a disintegrating belt is that of its rounds: 100 rounds of
/// 762_51, 20 to 250 ml, are 1,250 ml. In an m60 with a 25 ml well it adds
/// 1,225 ml. An earlier campaign keeps the 1 ml of CRT.
#[test]
fn a_loaded_belt_is_as_big_as_its_rounds() {
    assert_eq!(one("belt308", 0, 0, 1).volume, 1250);
    for (free, stored) in [(1249, 0), (1250, 1)] {
        let mut w = now();
        let mut rng = Random(1);
        let piece = data().cargo_item("belt308", &mut rng).unwrap();
        let ids = stow(&mut w, piece, (0, 0), &mut room(free), &mut rng);
        assert_eq!(ids.len(), stored, "{free}");
    }
    let empty = one("m60", 0, 0, 1);
    let belted = one("m60", 0, 100, 1);
    assert_eq!(belted.magazine.as_deref(), Some("belt308"));
    assert_eq!(belted.load, load("762_51", 100));
    assert_eq!(belted.volume - empty.volume, 1225);

    let mut old = world(Wave::of_release("0.209.0"));
    let belt = data().item_kind("belt308").unwrap();
    let id = old.insert_items(belt, 1, Some(old.player)).unwrap();
    let ammo = data().item_kind("762_51").unwrap();
    old.items
        .ammo
        .loads
        .insert(id, super::Load { ammo, rounds: 100 });
    assert_eq!(old.dimensions(old.instance(id).unwrap()).1, 1);
}

/// BN draws `ammo` and `magazine` apart. A gun with a detachable magazine is
/// loaded with the chance of `ammo`, has an empty one with (1 - a) * m and
/// none otherwise: 70, 27 and 3 percent for m4a1 at 90 / 70, here in 1,000
/// draws within four standard deviations.
#[test]
fn magazine_and_ammo_chances_of_a_gun() {
    let start = now();
    let mut rng = Random(5);
    let mut seen = [0u32; 3];
    for _ in 0..1000 {
        let mut w = start.clone();
        let piece = data().cargo_item("m4a1", &mut rng).unwrap();
        let ids = stow(&mut w, piece, (70, 90), &mut room(BIG), &mut rng);
        let gun = describe(&w, ids[0]);
        seen[match (gun.magazine, gun.load) {
            (Some(_), Some(_)) => 0,
            (Some(_), None) => 1,
            _ => 2,
        }] += 1;
    }
    assert!((642..=758).contains(&seen[0]), "{seen:?}");
    assert!((215..=326).contains(&seen[1]), "{seen:?}");
    assert!((9..=52).contains(&seen[2]), "{seen:?}");
}

/// item::ammo_set with the default ammunition: `ammo` alone brings the default
/// magazine, `magazine` alone a new one with its own `count`, and a clip gun
/// or a bare magazine is filled. No dirt and no damage as from a group.
#[test]
fn ammo_and_magazine_of_a_row() {
    let full = one("m4a1", 100, 100, 1);
    assert_eq!(full.magazine.as_deref(), Some("stanag30"));
    assert_eq!((full.load, full.damage), (load("556", 30), 0));
    let filled = one("m9", 100, 0, 1);
    assert_eq!(filled.magazine.as_deref(), Some("m9mag"));
    assert_eq!(filled.load, load("9mm", 15));
    let empty = one("m9", 0, 100, 1);
    assert_eq!(
        (empty.magazine.as_deref(), empty.load),
        (Some("m9mag"), None)
    );
    assert_eq!(one("stanag30", 100, 0, 1).load, load("556", 30));
    assert_eq!(one("stanag30", 0, 100, 1).load, None);
    let clip = one("m1014", 100, 100, 1);
    assert_eq!(clip.magazine, None);
    assert_eq!(clip.load.map(|l| l.1), Some(8));
    // A charged tool is not empty, so the chance leaves it alone.
    assert_eq!(one("mp3", 100, 0, 1).charges, one("mp3", 0, 0, 1).charges);
    let mut w = now();
    let mut rng = Random(1);
    let piece = data().cargo_item("m4a1", &mut rng).unwrap();
    let ids = stow(&mut w, piece, (100, 100), &mut room(BIG), &mut rng);
    assert!(!w.items.ammo.condition.contains_key(&ids[0]));
}

/// A factory conversion replaces the caliber and magazine together. Both
/// the cargo row and the earlier group draw must make a restorable gun.
#[test]
fn factory_conversions_load_the_fitted_caliber() {
    for (gun, mag, ammo, count) in [
        ("hk_ump45", "ump45mag", "45_acp", 25),
        ("hk_ump45_retool_40", "ump40mag", "40sw", 30),
        ("hk_ump45_retool_9mm", "ump9mag", "9mm", 30),
    ] {
        let full = one(gun, 100, 0, 7);
        assert_eq!(full.magazine.as_deref(), Some(mag), "{gun}");
        assert_eq!(full.load, load(ammo, count), "{gun}");
        let empty = one(gun, 0, 100, 7);
        assert_eq!((empty.magazine.as_deref(), empty.load), (Some(mag), None));
        let mut w = now();
        let kind = data().item_kind(gun).unwrap();
        let id = w.insert_items(kind, 1, Some(w.player)).unwrap();
        let rule = crate::mapgen::GunModifier {
            ammo: 100,
            ..Default::default()
        };
        w.apply_gun_modifier(id, kind, &rule, &mut Random(3))
            .unwrap();
        let installed = w.items.ammo.installed[&id];
        let rounds = w.items.ammo.loads[&installed.id];
        assert_eq!(w.item_id(installed.batch.kind), mag);
        assert_eq!((w.item_id(rounds.ammo), rounds.rounds), (ammo, count));
        let fitted = w.fitted_gun_stats(id).unwrap();
        assert!(w.accepts_round(&fitted, Some(installed.batch.kind), rounds.ammo));
    }
}

/// A valid spawn must pass the regular save checks. Changing just the
/// installed magazine to the old caliber must fail before replacing the world.
#[test]
fn a_conversion_still_rejects_the_original_magazine_on_restore() {
    let mut w = now();
    let kind = data().item_kind("hk_ump45_retool_40").unwrap();
    let id = w.insert_items(kind, 1, Some(w.player)).unwrap();
    let rule = crate::mapgen::GunModifier {
        magazine: 100,
        ..Default::default()
    };
    w.apply_gun_modifier(id, kind, &rule, &mut Random(3))
        .unwrap();
    let mut restored = now();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    w.items.ammo.installed.get_mut(&id).unwrap().batch.kind = data().item_kind("ump45mag").unwrap();
    let error = restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid installed magazine"),
        "{error:#}"
    );
    let kept = restored.items.ammo.installed[&id];
    assert_eq!(restored.item_id(kept.batch.kind), "ump40mag");
}

/// A map group may specify ammo explicitly. Incompatible rounds must not
/// cause the old .45 magazine to appear on a converted item in a fresh zone.
#[test]
fn a_conversion_refuses_the_base_round_before_zone_entry() {
    let mut w = now();
    w.ranged = None;
    assert!(!w.gun_mods_enabled());
    let kind = data().item_kind("hk_ump45_retool_40").unwrap();
    let id = w.insert_items(kind, 1, Some(w.player)).unwrap();
    let rule = crate::mapgen::GunModifier {
        ammo: 100,
        ammo_item: Some("45_acp".into()),
        ..Default::default()
    };
    w.apply_gun_modifier(id, kind, &rule, &mut Random(3))
        .unwrap();
    assert!(!w.items.ammo.installed.contains_key(&id));
    assert!(!w.items.ammo.loads.contains_key(&id));
}

/// A group loads its gun first and the row only fills an empty one. nested_m9
/// gives 0 to 15 rounds, so with `ammo` 100 the m9 is never empty, 15 rounds
/// has 2 of 16 shares and every other count 1.
#[test]
fn the_row_keeps_the_load_of_a_group() {
    let start = now();
    let mut rng = Random(2);
    let mut seen = [0u32; 16];
    for _ in 0..1600 {
        let mut w = start.clone();
        for piece in data().cargo_group("nested_m9", &mut rng).unwrap() {
            let rule = LootRule {
                ammo: 100,
                magazine: 100,
                found: true,
            };
            for id in w.stow_loot(piece, rule, &mut room(BIG), &mut rng).unwrap() {
                let stored = describe(&w, id);
                if stored.item == "m9" {
                    seen[usize::from(stored.load.expect("never empty").1)] += 1;
                }
            }
        }
    }
    assert_eq!(seen[0], 0);
    assert!((143..=257).contains(&seen[15]), "{seen:?}");
    assert!(
        seen[1..15].iter().all(|n| (61..=139).contains(n)),
        "{seen:?}"
    );
}

/// The two-stage draw of the lighter's `rand_charges` reaches the stored
/// object, always from 1 to 25.
#[test]
fn a_lighter_has_random_charges() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..60 {
        let n = one("lighter", 100, 0, seed).charges.unwrap();
        assert!((1..=25).contains(&n), "{n}");
        seen.insert(n);
    }
    assert!(seen.len() > 8, "{seen:?}");
}

/// The charges of a group entry reach a tool too: SUS_scuba_gear gives 5 to
/// 20, 10 to 60 and 10 to 60, below the initial 20, 60 and 60.
#[test]
fn group_charges_apply_to_tools() {
    let start = now();
    let mut rng = Random(4);
    let mut low = std::collections::BTreeMap::new();
    for _ in 0..300 {
        let mut w = start.clone();
        for piece in data().cargo_group("SUS_scuba_gear", &mut rng).unwrap() {
            for id in stow(&mut w, piece, (0, 0), &mut room(BIG), &mut rng) {
                let stored = describe(&w, id);
                let range = match stored.item.as_str() {
                    "small_scuba_tank" => 5..=20,
                    "scuba_tank" | "rebreather" => 10..=60,
                    _ => continue,
                };
                // Another group of the gear gives a tank without charges.
                let Some(n) = stored.charges else {
                    continue;
                };
                assert!(range.contains(&n), "{} {n}", stored.item);
                let min = low.entry(stored.item).or_insert(n);
                *min = n.min(*min);
            }
        }
    }
    assert_eq!(low.len(), 3);
    assert!(low["small_scuba_tank"] < 20 && low["scuba_tank"] < 60 && low["rebreather"] < 60);
}

/// BN gives one in three group items of a variable size the fit, and never an
/// explicit item.
#[test]
fn one_in_three_group_garments_fit() {
    let start = now();
    let mut rng = Random(6);
    for (found, range) in [(true, 273..=394), (false, 0..=0)] {
        let mut fitted = 0;
        for _ in 0..1000 {
            let mut w = start.clone();
            let piece = data().cargo_item("wetsuit_gloves", &mut rng).unwrap();
            let rule = LootRule {
                ammo: 0,
                magazine: 0,
                found,
            };
            let ids = w.stow_loot(piece, rule, &mut room(BIG), &mut rng).unwrap();
            fitted += u32::from(describe(&w, ids[0]).fitted);
        }
        assert!(range.contains(&fitted), "{found} {fitted}");
    }
}

fn pieces(ids: &[&str]) -> Vec<FoundPiece> {
    let mut rng = Random(1);
    ids.iter()
        .map(|id| data().cargo_item(id, &mut rng).unwrap())
        .collect()
}

/// Stow the explicit items into one compartment, as one row does.
fn fill(ids: &[&str], mut space: Room) -> (World<'static>, Vec<Stored>) {
    let mut w = now();
    let mut rng = Random(1);
    let mut stored = Vec::new();
    for piece in pieces(ids) {
        stored.extend(stow(&mut w, piece, (0, 0), &mut space, &mut rng));
    }
    let stored = stored.iter().map(|&id| describe(&w, id)).collect();
    (w, stored)
}

/// What does not fit is destroyed and does not stop the next item: a 10 L
/// wheel does not enter 2,500 ml, then five 500 ml bottles fill it exactly.
/// Nothing falls on the ground.
#[test]
fn volume_of_whole_items() {
    let mut ids = vec!["wheel"];
    ids.extend(["sports_drink"; 6]);
    let (w, stored) = fill(&ids, room(2500));
    assert_eq!(stored.len(), 5);
    assert!(stored.iter().all(|s| s.item == "bottle_plastic"));
    assert_eq!(stored.iter().map(|s| s.volume).sum::<u64>(), 2500);
    assert!(w.instances().next().is_none());
}

/// A stack goes in with floor(free * stack_size / volume) charges: 100 ml take
/// 20 rounds of 9mm, 50 to 250 ml.
#[test]
fn volume_of_charges() {
    let (_, stored) = fill(&["9mm"], room(100));
    assert_eq!((stored[0].charges, stored[0].volume), (Some(20), 100));
}

/// A refused pack leaves nothing behind, also a pack of three bandages, and
/// the number of items is limited but never the weight.
#[test]
fn count_and_weight_limits() {
    let full = Room {
        free_ml: BIG,
        slots: 0,
    };
    let (w, stored) = fill(&["bandages"], full);
    assert!(stored.is_empty() && w.instances().next().is_none() && w.items.cargo.is_empty());
    let kind = data().item_kind("bandages").unwrap();
    assert_eq!(w.items.quantities.get(&kind).map_or(0, |q| q.total), 0);
    let one_slot = Room {
        free_ml: BIG,
        slots: 1,
    };
    assert_eq!(fill(&["rag", "rag"], one_slot).1.len(), 1);
    assert_eq!(fill(&["wheel"; 20], room(BIG)).1.len(), 20);
}

/// A game without ranged combat refuses to load a pile of rounds above one
/// box, so its cargo gets at most a box. Stow 200 rounds there.
#[test]
fn rounds_without_ranged_combat_stay_within_one_box() {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let mut rng = Random(1);
    let mut piece = data().cargo_item("9mm", &mut rng).unwrap();
    piece.charges = Some(200);
    let ids = stow(&mut w, piece, (0, 0), &mut room(BIG), &mut rng);
    assert_eq!(describe(&w, ids[0]).charges.unwrap_or(50), 50);
}

/// A sheath with a knife is two objects in CRT. Both enter 1,000 ml, only the
/// knife enters 999 ml, and a package whose own volume does not fit is not
/// made at all, as BN refuses it whole.
#[test]
fn a_package_and_its_contents() {
    for (free, expected) in [
        (1000, &["knife_combat", "sheath"][..]),
        (999, &["knife_combat"]),
        (500, &["knife_combat"]),
        (499, &[]),
    ] {
        let mut w = now();
        let mut sheath = FoundPiece::new("sheath");
        sheath.inside.push(FoundPiece::new("knife_combat"));
        let ids = stow(&mut w, sheath, (0, 0), &mut room(free), &mut Random(1));
        let names: Vec<_> = ids.iter().map(|&id| describe(&w, id).item).collect();
        assert_eq!(names, expected, "{free}");
    }
}

/// BN counts a package that is not rigid together with its contents. Where
/// only the sack would fit, neither the sack nor the knife is made.
#[test]
fn a_flexible_package_enters_whole_or_not_at_all() {
    let volume = |id: &str| data().item_definition(id).unwrap().volume_ml as u64;
    let both = volume("bag_canvas") + volume("knife_combat");
    for (free, count) in [(both, 2), (both - 1, 0)] {
        let mut w = now();
        let mut sack = FoundPiece::new("bag_canvas");
        sack.inside.push(FoundPiece::new("knife_combat"));
        let ids = stow(&mut w, sack, (0, 0), &mut room(free), &mut Random(1));
        assert_eq!(ids.len(), count, "{free}");
    }
}

/// The damage of a group entry stays within what a save accepts.
#[test]
fn damage_of_a_group_entry() {
    let mut w = now();
    let mut wrench = FoundPiece::new("wrench");
    wrench.damage = 2;
    let ids = stow(&mut w, wrench, (0, 0), &mut room(BIG), &mut Random(1));
    assert_eq!(describe(&w, ids[0]).damage, 2);
}

/// An imported campaign does not fit default mods by itself, so the loot
/// does it, once.
#[test]
fn default_mods_are_fitted_once() {
    for native in [false, true] {
        let mut w = now();
        w.items.native_inventory = native;
        let mut rng = Random(1);
        let piece = data().cargo_item("m7", &mut rng).unwrap();
        let ids = stow(&mut w, piece, (0, 0), &mut room(BIG), &mut rng);
        assert_eq!(w.mod_kinds(ids[0]).len(), 4, "{native}");
    }
}
