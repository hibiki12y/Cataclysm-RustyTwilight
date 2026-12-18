//! Check the item registry independently of shooting, reloading and inventory.

use std::sync::OnceLock;

use crt_core::{Catalog, DamageType, DamageUnit, Item};
use serde_json::{json, Value};

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&path).unwrap()
    })
}

fn fixture(records: Value) -> Catalog {
    Catalog::from_json(&records.to_string()).unwrap()
}

fn resolve(data: &Catalog) -> impl Fn(&str) -> Item + '_ {
    |name| {
        data.item_kind(name)
            .unwrap_or_else(|| panic!("missing {name}"))
    }
}

/// Two handguns can share the cartridge without accepting the same magazines.
/// A speedloader listed on a revolver must not make its cylinder detachable.
#[test]
fn a_matching_caliber_does_not_guarantee_a_matching_magazine() {
    let data = checkout();
    let item = resolve(data);
    let gun = |id| data.gun_stats(item(id)).unwrap();
    let ammo = data.ammo_stats(item("9mm")).unwrap();
    for id in ["glock_17", "glock_19"] {
        assert!(gun(id).accepts_ammo(ammo));
        assert!(gun(id).accepts_magazine("glock17_17"));
        assert!(!gun(id).accepts_magazine("m9mag"));
    }
    assert!(gun("glock_19").accepts_magazine("glockmag"));
    assert!(!gun("glock_17").accepts_magazine("glockmag"));
    assert!(gun("sw_619").integral());
    assert!(!gun("sw_619").accepts_magazine("38_speedloader"));
    assert!(gun("sw_619").reload_one);
    assert_eq!(gun("sw_619").clip_size, 7);
    let stanag = data.magazine_stats(item("stanag30")).unwrap();
    assert_eq!(stanag.capacity, 30);
    assert!(stanag.accepts_ammo(data.ammo_stats(item("556")).unwrap()));
    assert!(!stanag.accepts_ammo(ammo));
    assert!(data.shot_stats(item("ar15"), item("9mm"), 8).is_none());
    assert!(data.magazine_stats(Item::Battery).is_none());
    assert!(data.gun_stats(item("plasma_rifle")).is_none());
}

/// The gun's negative modifier and the cartridge's inherited amount must be
/// added before testing penetration. Shot count is separate from round cost.
#[test]
fn inherited_rounds_keep_signed_modifiers_and_pellet_counts() {
    let data = checkout();
    let item = resolve(data);
    let shot = |gun, ammo| data.shot_stats(item(gun), item(ammo), 8).unwrap();
    let jhp = shot("glock_19", "9mm");
    let fmj = shot("glock_19", "9mmfmj");
    assert_eq!(
        (jhp.range, jhp.dispersion, jhp.recoil, jhp.fire_time),
        (14, 30, 333, 80)
    );
    assert_eq!((jhp.damage[0].amount, fmj.damage[0].amount), (30, 24));
    assert_eq!(jhp.damage_after_armor(DamageType::Bullet, 14), 16);
    assert_eq!(fmj.damage_after_armor(DamageType::Bullet, 14), 21);
    let buck = shot("remington_870", "shot_00");
    assert_eq!(
        (buck.pellets, buck.half_angle, buck.damage[0].amount),
        (5, 3, 22)
    );
    assert_eq!(shot("remington_870", "bp_shot_00").damage[0].amount, 18);
    assert_eq!(shot("remington_870", "shot_slug").pellets, 1);
    assert_eq!(
        data.gun_stats(item("remington_870")).unwrap().ammo_to_fire,
        1
    );
}

/// Compare both sides of each draw threshold. A bodkin arrow changes both
/// the armor that gets through its penetration and the final damage ratio.
#[test]
fn bow_draw_and_arrow_multipliers_apply_at_different_stages() {
    let data = checkout();
    let item = resolve(data);
    let bow = item("shortbow");
    let gun = data.gun_stats(bow).unwrap();
    assert!(gun.str_draw && gun.reload_and_shoot);
    assert_eq!(gun.min_strength, 8);
    for (strength, range, amount) in [(5, 5, 14), (6, 7, 21), (7, 7, 21), (8, 10, 28)] {
        let shot = data.shot_stats(bow, item("arrow_wood"), strength).unwrap();
        assert_eq!((shot.range, shot.damage[0].amount), (range, amount));
    }
    let shot = data
        .shot_stats(bow, item("arrow_field_point_fletched"), 8)
        .unwrap();
    assert_eq!(shot.damage_after_armor(DamageType::Stab, 14), 20);
    assert_eq!(shot.damage_after_armor(DamageType::Stab, 100), 0);
    assert_eq!(shot.damage_after_armor(DamageType::Bullet, 0), 0);
    assert_eq!(
        data.ammo_stats(item("arrow_wood"))
            .unwrap()
            .dont_recover_one_in,
        25
    );
}

/// The same formula covers one-charge throws and stone slings. The latter
/// prefer a normal throw when it carries farther or hits harder than ammo.
#[test]
fn throwing_handles_light_and_heavy_items_and_explicit_blade_damage() {
    let data = checkout();
    let item = resolve(data);
    let range = |id| data.item_definition(id).unwrap().throw_range(8);
    assert_eq!((range("9mm"), range("rock"), range("anvil")), (8, 16, 0));
    let blade = data.throw_damage(item("throwing_knife"), 8);
    assert!(blade.contains(&DamageUnit {
        kind: DamageType::Stab,
        amount: 14,
        penetration: 0
    }));
    assert!(blade.contains(&DamageUnit {
        kind: DamageType::Bash,
        amount: 1,
        penetration: 0
    }));
    let sling = data.shot_stats(item("sling"), item("rock"), 8).unwrap();
    assert_eq!((sling.range, sling.damage[0].amount), (24, 15));
    let weak = data.shot_stats(item("sling"), item("rock"), 1).unwrap();
    assert_eq!((weak.range, weak.damage[0].amount), (18, 13));
}

/// The pin belongs to the inert tool while fragments are defined on its
/// active target. Explosive arrows instead reference a separate ammo effect.
#[test]
fn fuse_and_fragment_data_resolve_across_item_ids() {
    let data = checkout();
    let item = resolve(data);
    let grenade = data.explosion_stats(item("grenade")).unwrap();
    assert_eq!((grenade.damage, grenade.radius, grenade.fuse), (70, 2, 5));
    assert_eq!((grenade.fragment_damage, grenade.fragment_range), (60, 7));
    assert_eq!(grenade.fragment_after_armor(10), 42);
    assert_eq!(grenade.fragment_after_armor(u32::MAX), 0);
    let arrow = data
        .shot_stats(item("longbow"), item("arrow_exploding"), 10)
        .unwrap()
        .explosion
        .unwrap();
    assert_eq!((arrow.damage, arrow.radius, arrow.fuse), (40, 2, 0));
    let slug = data
        .shot_stats(item("remington_870"), item("shot_he"), 8)
        .unwrap();
    assert_eq!(slug.explosion.unwrap().radius, 1);
    assert!(data.explosion_stats(item("9mm")).is_none());
}

/// A deferred weapon observes the final skill and game options, but a
/// cartridge copy keeps the parent fields that existed at its load time.
#[test]
fn custom_guns_and_ammunition_resolve_without_changing_legacy_item_hashes() {
    let data = fixture(json!([
        {"type":"GUN","id":"gun","copy-from":"base","relative":{"dispersion":5}},
        {"type":"AMMO","id":"a","ammo_type":"test","damage":{"damage_type":"bullet","amount":20,"armor_penetration":2}},
        {"type":"AMMO","id":"b","copy-from":"a","damage":{"damage_type":"bullet","armor_penetration":4}},
        {"type":"AMMO","id":"a","ammo_type":"test","damage":{"damage_type":"bullet","amount":30}},
        {"type":"GUN","abstract":"base","skill":"custom","ammo":"test","dispersion":40,"magazines":[["test",["mag"]]],
            "ranged_damage":{"damage_type":"bullet","amount":-4}},
        {"type":"MAGAZINE","id":"alt","capacity":8,"ammo_type":"test","reloads_like":"mag"},
        {"type":"MAGAZINE","id":"mag","capacity":12,"ammo_type":"test"},
        {"type":"skill","id":"custom","time_to_attack":{"base_time":55}},
        {"type":"EXTERNAL_OPTION","name":"GUN_DISPERSION_DIVIDER","stype":"float","value":10}
    ]));
    let item = resolve(&data);
    let gun = item("gun");
    assert!(data.gun_stats(gun).unwrap().accepts_magazine("alt"));
    let shot = data.shot_stats(gun, item("b"), 8).unwrap();
    assert_eq!((shot.fire_time, shot.dispersion), (55, 5));
    assert_eq!((shot.damage[0].amount, shot.damage[0].penetration), (16, 4));
    assert_eq!(
        data.shot_stats(gun, item("a"), 8).unwrap().damage[0].amount,
        26
    );
    let original = json!(data.item_definition("gun").unwrap());
    assert!(original.get("ranged").is_none());
    assert!(original.get("ammo_types").is_none());
}

/// Item_factory recomputes default thrown damage on copy. Test the actual
/// 150 g transition and both sides of the untrained weight limit.
#[test]
fn throw_override_does_not_follow_a_copy_with_new_mass() {
    let data = fixture(json!([
        {"type":"GENERIC","id":"dart","weight":"150 g","thrown_damage":[{"damage_type":"stab","amount":9}]},
        {"type":"GENERIC","id":"heavy","copy-from":"dart","weight":"12099 g"},
        {"type":"GENERIC","id":"too_heavy","copy-from":"heavy","relative":{"weight":"1 g"}},
        {"type":"AMMO","id":"shot","ammo_type":"shot","count":100,"stack_size":100,"weight":"149 g","volume":"20 L"}
    ]));
    let item = resolve(&data);
    let range = |id| data.item_definition(id).unwrap().throw_range(8);
    assert_eq!(
        (
            range("dart"),
            range("shot"),
            range("heavy"),
            range("too_heavy")
        ),
        (24, 24, 1, 0)
    );
    assert!(data.thrown_damage(item("heavy")).is_none());
    assert_eq!(data.throw_damage(item("heavy"), 1)[0].amount, 12);
    assert_eq!(data.throw_damage(item("dart"), 1)[0].kind, DamageType::Stab);
}

/// Invalid edits that would produce unchecked shot counts or impossible
/// chamber capacities must identify the item as well as the bad field.
#[test]
fn invalid_ballistics_are_rejected_with_the_source_id() {
    for (field, record) in [
        (
            "clip_size",
            json!({"type":"GUN","id":"bad","ammo":"9mm","clip_size":-1}),
        ),
        (
            "ammo_to_fire",
            json!({"type":"GUN","id":"bad","ammo":"9mm","clip_size":5,"ammo_to_fire":0}),
        ),
        (
            "damage",
            json!({"type":"AMMO","id":"bad","ammo_type":"9mm","damage":{"damage_type":"slime","amount":5}}),
        ),
        (
            "shot count",
            json!({"type":"AMMO","id":"bad","ammo_type":"9mm","shot":{"count":0}}),
        ),
        (
            "capacity",
            json!({"type":"MAGAZINE","id":"bad","ammo_type":"9mm","capacity":0}),
        ),
        (
            "thrown_damage",
            json!({"type":"GENERIC","id":"bad","thrown_damage":[{"damage_type":"stab","amount":-1}]}),
        ),
    ] {
        let error = Catalog::from_json(&record.to_string()).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("bad") && message.contains(field),
            "{message}"
        );
    }
}

/// A tube-fed gun pays one reload cost, while a detachable magazine pays
/// once per cartridge. Drawing an arrow and cocking a crossbow scale differently.
#[test]
fn reloading_includes_handling_before_strength_and_rounding() {
    let data = checkout();
    let item = resolve(data);
    let gun = |id| data.gun_stats(item(id)).unwrap();
    let mag = data.magazine_stats(item("glockmag")).unwrap();
    assert_eq!(mag.reload_cost(15, 3), 1503);
    assert_eq!(gun("glock_19").reload_cost(8, 12), 112);
    assert_eq!(gun("longbow").reload_cost(8, 1), 126);
    assert_eq!(gun("shortbow").reload_cost(5, 1), 161);
    assert_eq!(gun("shortbow").reload_cost(40, 0), 25);
    assert_eq!(gun("crossbow").reload_cost(20, 1), 400);
    assert_eq!(gun("crossbow").reload_cost(5, 1), 801);
    assert_eq!(gun("sw_619").reload_cost(8, 0), 70);
}

/// Loaded stats use the final ammo effect set. This covers removing an
/// inherited explosion as well as embedding a custom blast on the cartridge.
#[test]
fn custom_explosion_and_named_effects_stay_distinct() {
    let data = fixture(json!([
        {"type":"GUN","id":"cannon","ammo":"shell","clip_size":1,"handling":20},
        {"type":"AMMO","id":"round","ammo_type":"shell","recoil":400000,"effects":["impact"]},
        {"type":"AMMO","id":"solid","copy-from":"round","delete":{"effects":["impact"]}},
        {"type":"AMMO","id":"splinter","copy-from":"solid","extend":{"effects":["CUSTOM_EXPLOSION"]},
            "explosion":{"radius":2,"damage":40,"fragment":{"range":6,"impact":{"damage_type":"heat","amount":31,"armor_multiplier":1.5}}}},
        {"type":"ammo_effect","id":"impact","explosion":{"radius":3,"damage":17}}
    ]));
    let item = resolve(&data);
    let fire = |id| data.shot_stats(item("cannon"), item(id), 8).unwrap();
    assert_eq!(fire("round").recoil, 200000);
    assert_eq!(fire("round").explosion.unwrap().damage, 17);
    assert!(fire("solid").explosion.is_none());
    let blast = fire("splinter").explosion.unwrap();
    assert_eq!((blast.damage, blast.fragment_range), (40, 6));
    assert_eq!(blast.fragment_type, DamageType::Heat);
    assert_eq!(blast.fragment_after_armor(3), 26);
}

/// Every compatible checkout pairing must have a way to feed the weapon.
/// Test detachable magazines by caliber as well as by id, including multi-caliber types.
#[test]
fn checkout_weapons_have_compatible_rounds_and_feed_paths() {
    let data = checkout();
    let item = resolve(data);
    let rounds: Vec<_> = data
        .item_ids()
        .filter_map(|id| {
            let kind = item(id);
            data.ammo_stats(kind).map(|ammo| (kind, ammo))
        })
        .collect();
    let mut guns = 0;
    let mut pairings = 0;
    let mut explosive = 0;
    for id in data.item_ids() {
        let weapon = item(id);
        let Some(gun) = data.gun_stats(weapon) else {
            continue;
        };
        guns += 1;
        let before = pairings;
        for &(round, ammo) in &rounds {
            if !gun.accepts_ammo(ammo) {
                continue;
            }
            let shot = data.shot_stats(weapon, round, 8).unwrap();
            let fits = gun.integral()
                || gun.magazines.get(&ammo.ammo_type).is_some_and(|ids| {
                    ids.iter().any(|mag_id| {
                        data.magazine_stats(item(mag_id))
                            .is_some_and(|mag| mag.accepts_ammo(ammo))
                    })
                });
            assert!(fits, "{id} and {}", data.item_id(round));
            assert!(shot.range > 0 && shot.range <= 60 && shot.dispersion > 0);
            pairings += 1;
            if shot.explosion.is_some() {
                explosive += 1;
            }
        }
        assert!(pairings > before, "no compatible ammo for {id}");
    }
    assert_eq!(
        (guns, rounds.len(), pairings, explosive),
        (331, 350, 2323, 170)
    );
}
