//! Exercise the catalog, physical inventory and real ranged actions together.

use crt_core::{
    Action::*, BnSave, Catalog, GunModError, Item, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}
fn fresh() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...................."],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.prepare_gun_mods().unwrap();
    w
}
fn equipped(weapon: &str, items: &[&str]) -> World<'static> {
    let mut w = fresh();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let gun = w.give_starting_item(kind(weapon)).unwrap();
    w.wield_starting_item(gun).unwrap();
    for &name in items {
        w.give_starting_item(kind(name)).unwrap();
    }
    w
}
fn native(gun: &str, contents: Value) -> String {
    let source = json!({"turn":90062,"player":{"name":"Range","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "worn":[{"typeid":"jacket_leather"}],"weapon":{"typeid":gun,"contents":{"items":contents}}}});
    format!("# version 30\n{source}")
}
fn imported(gun: &str, contents: Value) -> World<'static> {
    let save = BnSave::parse(&native(gun, contents), data()).unwrap();
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    w
}

/// Count the real registry once, then compare BN's explicit exclusions,
/// inherited categories, signed dimensions and replacement sight properties.
#[test]
fn checkout_gun_mods_resolve_mounts_and_inherited_stats() {
    let data = data();
    let items: Vec<_> = data.item_ids().map(kind).collect();
    let mods: Vec<_> = items
        .iter()
        .copied()
        .filter(|&m| data.gun_mod_stats(m).is_some())
        .collect();
    let supported: Vec<_> = mods
        .iter()
        .copied()
        .filter(|&m| data.gun_mod_stats(m).unwrap().supported)
        .collect();
    let guns: Vec<_> = items
        .iter()
        .copied()
        .filter(|&m| data.gun_stats(m).is_some())
        .collect();
    let mut pairs = 0;
    let mut usable = 0;
    for &part in &supported {
        let count = guns
            .iter()
            .filter(|&&gun| data.configured_gun(gun, &[part]).is_ok())
            .count();
        pairs += count;
        usable += usize::from(count > 0);
    }
    // BN item::is_gunmod_compatible accepted the same 8,631 pairs in
    // 26,480 trials. The other eight entries have nested gunmod_data.
    let standalone = mods
        .iter()
        .filter(|&&k| data.definition_for_item(k).unwrap().kind == "GUNMOD")
        .count();
    assert_eq!(
        (
            standalone,
            mods.len(),
            supported.len(),
            usable,
            guns.len(),
            pairs
        ),
        (156, 164, 80, 79, 331, 8631)
    );
    for (name, fits_pistol) in [
        ("rifle_scope", false),
        ("grip", false),
        ("grip_mod", true),
        ("muzzle_brake", false),
        ("suppressor", true),
    ] {
        assert!(
            data.configured_gun(kind("ar15"), &[kind(name)]).is_ok(),
            "{name}"
        );
        assert_eq!(
            data.configured_gun(kind("glock_19"), &[kind(name)]).is_ok(),
            fits_pistol,
            "{name}"
        );
    }
    assert_eq!(
        data.gun_mod_stats(kind("retool_ump45_9mm"))
            .unwrap()
            .integral_weight_mg,
        Some(-200000)
    );
    assert_eq!(
        data.gun_mod_stats(kind("rifle_scope_mod"))
            .unwrap()
            .install_moves,
        180000
    );
    assert_eq!(
        data.gun_mod_stats(kind("offset_sight_rail_mod"))
            .unwrap()
            .add_mod["sights"],
        1
    );
}

/// Compare measured BN values with seven rounds in the actual magazine.
/// Installing or removing a part cannot create or remap a magazine or loose round.
#[test]
fn loaded_gun_keeps_magazine_and_ids_through_install_drop_save_and_remove() {
    let mut w = imported(
        "ar15",
        json!([{"typeid":"stanag30","contents":[{"typeid":"556","charges":7}]}]),
    );
    let original = w.wielded_ranged().unwrap();
    let gun = w.weapon_instance().unwrap();
    let plain = w.loaded_shot(gun).unwrap();
    assert_eq!(
        (
            plain.recoil,
            plain.dispersion,
            plain.range,
            plain.damage[0].amount
        ),
        (825, 9, 36, 37)
    );
    assert_eq!(w.dimensions(w.instance(gun).unwrap()), (3829000, 2350));
    let mut ids = vec![];
    for name in [
        "red_dot_sight",
        "suppressor",
        "match_trigger",
        "grip",
        "offset_sight_rail",
        "rifle_scope",
    ] {
        ids.push((w.give_starting_item(kind(name)).unwrap(), kind(name)));
    }
    let mut ready = w.clone();
    for &(id, k) in &ids {
        let start = w.elapsed_moves();
        let moves = w.gun_mod_cost(id, false).unwrap();
        let elapsed = w.elapsed_cost(moves);
        assert_eq!(w.apply(InstallGunMod(id)), Outcome::GunModInstalled(k));
        assert_eq!(w.elapsed_moves(), start + u64::from(elapsed));
        assert!(w.instance(id).is_none());
        assert_eq!(w.wielded_ranged().unwrap(), original);
    }
    assert_eq!(w.gun_mods(gun).collect::<Vec<_>>(), ids);
    assert_eq!(w.dimensions(w.instance(gun).unwrap()), (5406000, 3141));
    let shot = w.loaded_shot(gun).unwrap();
    assert_eq!(
        (shot.recoil, shot.dispersion, shot.sight_dispersion),
        (550, 4, 0)
    );
    let blocked = w.elapsed_moves();
    assert_eq!(
        w.apply(RemoveGunMod(ids[4].0)),
        Outcome::GunModBlocked(GunModError::MountInUse)
    );
    assert_eq!(w.elapsed_moves(), blocked);
    assert_eq!(
        w.apply(Drop {
            id: gun,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(kind("ar15"))
    );
    ready
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(ready.gun_mods(gun).collect::<Vec<_>>(), ids);
    assert_eq!(ready.ranged_weapon(gun), Some(original));
    assert_eq!(ready.apply(Pickup(gun)), Outcome::PickedUp(kind("ar15")));
    assert_eq!(
        ready.apply(ToggleInstance(gun)),
        Outcome::Wielded(kind("ar15"))
    );
    for &(id, k) in ids.iter().rev() {
        let now = ready.elapsed_moves();
        assert_eq!(ready.apply(RemoveGunMod(id)), Outcome::GunModRemoved(k));
        assert_eq!(ready.elapsed_moves(), now);
        assert_eq!(ready.instance(id).unwrap().kind, k);
        assert_eq!(ready.wielded_ranged().unwrap(), original);
    }
    assert_eq!(ready.loaded_shot(gun).unwrap(), plain);
    assert_eq!(
        ready.dimensions(ready.instance(gun).unwrap()),
        (3829000, 2350)
    );
}

/// Refuse duplicate, misplaced, unsupported, inaccessible and occupied
/// attachments before time passes. Aim and the existing load are preserved.
#[test]
fn refused_changes_preserve_aim_and_the_active_rounds() {
    use GunModError::*;
    let mut w = equipped(
        "glock_19",
        &[
            "glockmag",
            "9mm",
            "red_dot_sight",
            "red_dot_sight",
            "holo_sight",
            "grip",
            "m203",
            "suppressor",
        ],
    );
    let floor = w
        .place_single_by_id(Point { x: 2, y: 0 }, "suppressor")
        .unwrap();
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    let mut stock = w.clone();
    assert_eq!(
        w.apply(InstallGunMod(4)),
        Outcome::GunModInstalled(kind("red_dot_sight"))
    );
    let target = Point { x: 12, y: 0 };
    assert_eq!(stock.apply(Aim(target)), Outcome::Aimed);
    assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
    assert!(w.recoil() < stock.recoil());
    let before = (w.elapsed_moves(), w.recoil(), w.wielded_ranged(), w.load());
    for (id, error) in [
        (5, Duplicate),
        (6, MountFull),
        (7, Incompatible),
        (8, Unsupported),
        (floor, Missing),
        (2, Missing),
        (u64::MAX, Missing),
    ] {
        let reason = Outcome::GunModBlocked(error);
        assert_eq!(w.gun_mod_cost(id, false), Err(reason));
        assert_eq!(w.apply(InstallGunMod(id)), reason);
        assert_eq!(
            (w.elapsed_moves(), w.recoil(), w.wielded_ranged(), w.load()),
            before
        );
    }
    assert_eq!(
        w.apply(InstallGunMod(9)),
        Outcome::GunModInstalled(kind("suppressor"))
    );
    assert_eq!(w.aim_target(), None);
    assert_eq!(w.loaded_shot(1).unwrap().recoil, 250);
    assert_eq!(w.apply(Shoot(target)), Outcome::Fired);
    assert_eq!(
        w.wielded_ranged().unwrap().rounds,
        before.2.unwrap().rounds - 1
    );
}

/// BN can store the magazine before a conversion part. Validate the final
/// caliber, then reject a duplicate physical ID or fabricated mod on restore.
#[test]
fn native_conversions_and_snapshot_parts_are_validated_atomically() {
    let contents = json!([{"typeid":"ump9mag","contents":[{"typeid":"9mm","charges":7}]},
        {"typeid":"retool_ump45_9mm"},{"typeid":"red_dot_sight"}]);
    let mut w = imported("hk_ump45", contents.clone());
    let gun = w.weapon_instance().unwrap();
    let original = w.wielded_ranged().unwrap();
    assert_eq!((original.ammo, original.rounds), (Some(kind("9mm")), 7));
    let conversion = w.gun_mods(gun).next().unwrap().0;
    assert_eq!(
        w.apply(RemoveGunMod(conversion)),
        Outcome::GunModBlocked(GunModError::UnloadFirst)
    );
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (field, bad) in [
        ("id", json!(gun)),
        ("count", json!(2)),
        ("kind", json!("rock")),
        ("kind", json!("holo_sight")),
        ("position", json!({"x":1,"y":0})),
    ] {
        let mut broken = saved.clone();
        let rec = broken["inventory"]["carried"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["object"]["id"] == gun)
            .unwrap();
        rec["gun_mods"][0][field] = bad;
        let mut fresh = imported("hk_ump45", contents.clone());
        let before = serde_json::to_value(fresh.snapshot().unwrap()).unwrap();
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(
            serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
            before
        );
    }
    assert_eq!(w.apply(Unload), Outcome::Unloaded);
    assert_eq!(
        w.magazine_load(original.magazine_id.unwrap()),
        Some((kind("9mm"), 7))
    );
    assert!(matches!(
        w.apply(RemoveGunMod(conversion)),
        Outcome::GunModRemoved(_)
    ));
    assert!(!w.fitted_gun_stats(gun).unwrap().accepts_magazine("ump9mag"));
    assert_eq!(
        w.apply(InstallGunMod(conversion)),
        Outcome::GunModBlocked(GunModError::SkillRequired)
    );
    assert!(BnSave::parse(
        &native(
            "glock_19",
            json!([{"typeid":"red_dot_sight"},{"typeid":"holo_sight"}])
        ),
        data()
    )
    .is_err());
}

/// A factory scope is removable, while an integral stock always consumes
/// its mount. Starting gear, a floor stack and a save must agree on IDs.
#[test]
fn factory_parts_occupy_slots_and_removed_defaults_never_respawn() {
    let mut w = equipped("M24", &["holo_sight"]);
    let (scope, _) = w
        .gun_mods(1)
        .find(|&(_, k)| k == kind("rifle_scope"))
        .unwrap();
    let extra = w
        .instances()
        .find(|it| it.kind == kind("holo_sight"))
        .unwrap()
        .id;
    let floor = w
        .place_single_by_id(Point { x: 2, y: 0 }, "m110a1")
        .unwrap();
    assert_eq!(w.instance(floor).unwrap().kind, kind("m110a1"));
    assert_eq!(w.gun_mods(floor).count(), 4);
    assert_eq!(
        w.apply(InstallGunMod(extra)),
        Outcome::GunModBlocked(GunModError::MountFull)
    );
    assert_eq!(
        w.apply(RemoveGunMod(scope)),
        Outcome::GunModRemoved(kind("rifle_scope"))
    );
    assert_eq!(
        w.apply(InstallGunMod(extra)),
        Outcome::GunModInstalled(kind("holo_sight"))
    );
    let mut copy = equipped("M24", &["holo_sight"]);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        copy.gun_mods(1).collect::<Vec<_>>(),
        w.gun_mods(1).collect::<Vec<_>>()
    );
    assert_eq!(copy.instance(scope).unwrap().kind, kind("rifle_scope"));
    assert_eq!(copy.fitted_gun_stats(1).unwrap().sight_dispersion, 13);
    let mut smg = equipped("hk_ump45", &["adjustable_stock"]);
    assert_eq!(
        smg.apply(InstallGunMod(2)),
        Outcome::GunModBlocked(GunModError::MountFull)
    );
    let mut converted = equipped("hk_ump45_retool_9mm", &["ump9mag", "9mm"]);
    assert_eq!(converted.apply(Reload), Outcome::Reloaded);
    assert_eq!(converted.wielded_ranged().unwrap().ammo, Some(kind("9mm")));
}

/// Evaluate category conjunctions, explicit ID priority, pump restrictions,
/// prohibited locations and damage arithmetic without relying on item names.
#[test]
fn category_groups_and_damage_modifiers_follow_bn_order() {
    let data=Catalog::from_json(&json!([
        {"type":"GUN","id":"gun","ammo":"a","clip_size":4,"weapon_category":["P","Q"],"flags":["PUMP_ACTION"],
         "valid_mod_locations":[["underbarrel",1],["rail",1]],"ranged_damage":{"damage_type":"bullet","amount":-1}},
        {"type":"AMMO","id":"ammo","ammo_type":"a","range":12,"damage":{"damage_type":"bullet","amount":20,"armor_penetration":2}},
        {"type":"GUNMOD","id":"base","location":"underbarrel","mod_target_category":[["P","Q"],["R"]],"range_modifier":3,"reload_modifier":-20,"speed":-15,
         "damage_modifier":{"damage_type":"bullet","amount":-3,"armor_penetration":4}},
        {"type":"GUNMOD","id":"one","copy-from":"base","mod_target_category":[["P","R"]]},
        {"type":"GUNMOD","id":"excluded","copy-from":"base","mod_exclusion_category":[["Q"]]},
        {"type":"GUNMOD","id":"explicit","copy-from":"excluded","mod_targets":["gun"]},
        {"type":"GUNMOD","id":"blacklist","copy-from":"base","blacklist_mod":"rail"},
        {"type":"GUNMOD","id":"pump","location":"underbarrel"},
        {"type":"GUNMOD","id":"compact","copy-from":"pump","flags":["PUMP_RAIL_COMPATIBLE"]}
    ]).to_string()).unwrap();
    let item = |name| data.item_kind(name).unwrap();
    let try_fit = |name| data.configured_gun(item("gun"), &[item(name)]);
    for name in ["one", "excluded", "blacklist", "pump"] {
        assert_eq!(
            try_fit(name).unwrap_err(),
            GunModError::Incompatible,
            "{name}"
        );
    }
    assert!(try_fit("compact").is_ok());
    let configured = try_fit("explicit").unwrap();
    assert_eq!(configured.reload_time, 80);
    let shot = data.configured_shot(&configured, item("ammo"), 8).unwrap();
    assert_eq!(
        (
            shot.range,
            shot.speed,
            shot.damage[0].amount,
            shot.damage[0].penetration
        ),
        (15, 985, 16, 6)
    );
}

#[path = "gun_mods/advanced.rs"]
mod advanced;

#[path = "gun_mods/dust.rs"]
mod dust;

#[path = "gun_mods/burst.rs"]
mod burst;

#[path = "gun_mods/reliability.rs"]
mod reliability;

#[path = "gun_mods/maintenance.rs"]
mod maintenance;

#[path = "gun_mods/wear.rs"]
mod wear;

/// What: a BN rifle keeps its masterkey with the shells in it and the selected
/// shotgun mode. Why: BN saves them in the contents and `mode` of the gun.
/// How: import, then reload from a CRT save.
#[test]
fn a_bn_save_keeps_a_loaded_underbarrel_gun_and_its_mode() {
    let contents = json!([{"typeid":"masterkey","contents":{"items":
        [{"typeid":"shot_00","charges":3}]}}]);
    let source = native("m4a1", contents).replace(
        "\"contents\"",
        "\"mode\":\"MASTERKEY_DEFAULT\",\"contents\"",
    );
    let save = BnSave::parse(&source, data()).unwrap();
    // The client starts every import in a game of the newest rules.
    let current = || {
        let mut w = fresh();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let mut w = current();
    w.import_bn_save(&save).unwrap();
    let saved = w.snapshot().unwrap();
    let mut restored = current();
    restored.import_bn_save(&save).unwrap();
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    for w in [&w, &restored] {
        let gun = w.weapon_instance().unwrap();
        let barrel = w.selected_auxiliary(gun).expect("shotgun mode");
        assert_eq!(barrel.kind, kind("masterkey"));
        assert_eq!((barrel.rounds, barrel.ammo), (3, Some(kind("shot_00"))));
    }
}
