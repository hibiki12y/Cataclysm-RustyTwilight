//! Named melee attacks in the shipped catalog and in a deterministic arena.
use crt_core::{
    community::CommunityCatalog,
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog,
    DamageType::*,
    Direction::{East, West},
    MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 2 }
}
fn catalog(stab: u16) -> Catalog {
    let records = json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
        {"type":"MONSTER","id":"target","hp":300,"speed":0,"vision_day":20,"vision_night":20,"melee_skill":1,"melee_dice":1,"melee_dice_sides":1,"flags":["IMMOBILE"]},
        {"type":"MONSTER","id":"armored","copy-from":"target","armor_stab":15,"armor_cut":80,"armor_bash":80,"armor_electric":3},
        {"type":"MONSTER","id":"fragile","copy-from":"target","hp":1},
        {"type":"GENERIC","abstract":"stick","name":"shaft","weight":"1200 g","volume":"1 L","flags":["REACH_ATTACK"]},
        {"type":"GENERIC","abstract":"shaft","copy-from":"stick",
            "attacks":[
                {"id":"BASH_NEAR","max_range":1,"to_hit":3,"damage":{"damage_type":"bash","amount":30}},
                {"id":"PIERCE","min_range":2,"to_hit":2,"damage":{"values":[{"damage_type":"stab","amount":stab,"armor_penetration":15},{"damage_type":"electric","amount":12}]}}
            ]},
        {"type":"GENERIC","id":"pole","copy-from":"shaft"},
        {"type":"GENERIC","id":"short","copy-from":"shaft","flags":[]},
        {"type":"GENERIC","id":"legacy","copy-from":"shaft","bashing":8,"cutting":6,"to_hit":2,"flags":["STAB"],"attacks":[
            {"id":"DEFAULT","to_hit":99,"damage":{"damage_type":"heat","amount":45}}
        ]},
        {"type":"GENERIC","id":"blade","copy-from":"stick","attacks":[
            {"id":"A","to_hit":-10,"damage":{"damage_type":"cut","amount":70}},
            {"id":"B","to_hit":6,"damage":{"damage_type":"stab","amount":18}},
            {"id":"B","damage":{"damage_type":"stab","amount":20,"armor_penetration":15}}
        ]},
        {"type":"GENERIC","id":"plain","copy-from":"stick","attacks":[],"bashing":11}
    ]);
    Catalog::from_json(&records.to_string()).unwrap()
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| catalog(30))
}
fn arena<'a>(d: &'a Catalog, row: &str, enabled: bool) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":vec![row;5],"fill_ter":"floor","terrain":{"#":"wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(1)).unwrap();
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(d)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    if enabled {
        w.enable_weapon_attacks().unwrap();
    }
    w
}
const ROOM: &str = "........";
fn wield(w: &mut World<'_>, name: &str) -> u64 {
    let id = w
        .give_starting_item(w.map().catalog().item_kind(name).unwrap())
        .unwrap();
    w.wield_starting_item(id).unwrap();
    id
}
fn game(weapon: &str, target: &str, x: u16) -> World<'static> {
    let mut w = arena(data(), ROOM, true);
    wield(&mut w, weapon);
    w.spawn_monster(p(x), target).unwrap();
    w
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reject(mut w: World<'_>, corrupt: Value) {
    let before = state(&w);
    assert!(w
        .restore_snapshot(
            &serde_json::from_value(corrupt).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    assert_eq!(state(&w), before);
}

/// Every explicit BN profile, including inherited profiles and gun/tool
/// hybrids, must have a usable weapon projection and per-copy durability.
#[test]
fn shipped_weapons_retain_damage_reach_and_swing_time() {
    let d = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
    let mut count = 0;
    let mut profiles = 0;
    for id in d.item_ids() {
        let def = d.item_definition(id).unwrap();
        if def.melee_attacks.is_empty() {
            continue;
        }
        count += 1;
        profiles += def.melee_attacks.len();
        let k = d.item_kind(id).unwrap();
        let stats = d
            .profiled_weapon_stats(k)
            .unwrap_or_else(|| panic!("missing stats for {id}"));
        assert!(d.profiled_durability(k).is_some(), "{id}");
        assert!(
            def.melee_attacks.values().any(|a| a.available(stats.reach)),
            "{id}"
        );
        assert_eq!(
            i64::from(stats.attack_cost),
            65 + def.weight_mg / 60000 + def.volume_ml * 2 / 125,
            "{id}"
        );
    }
    eprintln!("{count} concrete weapons, {profiles} named attacks");
    assert!(count >= 34 && profiles >= 50);
    let attack = |id: &str, key: &str| &d.item_definition(id).unwrap().melee_attacks[key];
    let reach = |id: &str| {
        d.profiled_weapon_stats(d.item_kind(id).unwrap())
            .unwrap()
            .reach
    };
    assert_eq!(reach("stick_long"), 1);
    assert_eq!(attack("stick_long", "BASH_NEAR").amount(Bash, 0), 18);
    assert!(!attack("stick_long", "BASH_REACH").available(1));
    assert_eq!(reach("q_staff"), 2);
    assert_eq!(attack("q_staff", "BASH_NEAR").amount(Bash, 0), 20);
    assert_eq!(attack("q_staff", "BASH_REACH").amount(Bash, 0), 8);
    assert_eq!(
        attack("shock_staff_on", "BASH_REACH").amount(Electric, 0),
        8
    );
    assert_eq!(attack("zweihander", "THRUST_REACH").amount(Stab, 0), 31);
    for (id, kind, amount, penetration) in [
        ("knife_heat", Heat, 5, 0),
        ("radiant_blade", Light, 30, 0),
        ("bio_claws_weapon", Stab, 20, 15),
    ] {
        let a = d
            .item_definition(id)
            .unwrap()
            .default_melee_attack()
            .unwrap();
        assert_eq!(a.amount(kind, 0), amount, "{id}");
        assert_eq!(a.unit(kind).unwrap().penetration, penetration, "{id}");
    }
}

/// An omitted list inherits the parent's attacks. A weapon without a parent
/// that has some gets its own list, and DEFAULT is rebuilt with the final
/// STAB flag and old fields.
#[test]
fn inheritance_replacement_and_default_are_distinct() {
    let d = data();
    let def = |id: &str| d.item_definition(id).unwrap();
    assert_eq!(def("pole").melee_attacks.len(), 2);
    let blade = def("blade");
    assert_eq!(blade.melee_attacks.len(), 2);
    let b = &blade.melee_attacks["B"];
    assert_eq!((b.to_hit, b.amount(Stab, 0)), (6, 20));
    assert_eq!(b.unit(Stab).unwrap().penetration, 15);
    let default = &def("legacy").melee_attacks["DEFAULT"];
    assert_eq!(
        (
            default.to_hit,
            default.amount(Bash, 0),
            default.amount(Stab, 0)
        ),
        (2, 8, 6)
    );
    assert_eq!(default.unit(Heat), None);
    let plain = game("plain", "target", 2);
    assert_eq!(plain.weapon_attacks().count(), 0);
    assert_eq!(
        plain
            .weapon_condition(plain.weapon_instance().unwrap())
            .unwrap()
            .bashing,
        11
    );
    let mut short = game("short", "target", 3);
    assert_eq!(short.weapon_attacks().count(), 1);
    assert!(short.set_weapon_attack(Some("PIERCE")).is_err());
    assert_eq!(short.apply(Action::Reach(East)), Outcome::NoTarget);
}

/// BN's replica swords edit attacks by name. Reverse the two rows to check
/// that each keeps its own reach and penetration while damage rounds down.
#[test]
fn inherited_attacks_adjust_accuracy_and_typed_damage() {
    let records = json!([
        {"type":"GENERIC","id":"saber","name":"saber","weight":"910 g","volume":"1250 ml",
            "attacks":[
                {"id":"CUT","to_hit":1,"max_range":1,"damage":{"values":[
                    {"damage_type":"bash","amount":6},{"damage_type":"cut","amount":28}]}},
                {"id":"THRUST","min_range":2,"damage":{"values":[
                    {"damage_type":"bash","amount":6},{"damage_type":"stab","amount":28,"armor_penetration":3,"armor_multiplier":0.75}]}}
            ]},
        {"type":"GENERIC","id":"replica","copy-from":"saber","attacks":[
            {"id":"THRUST","relative":{"to_hit":-1},"proportional":{"damage":{"values":[
                {"damage_type":"stab","amount":0.1}]}}},
            {"id":"CUT","relative":{"to_hit":-1},"proportional":{"damage":{"values":[
                {"damage_type":"bash","amount":0.75},{"damage_type":"cut","amount":0.1}]}}}
        ]},
        {"type":"GENERIC","id":"repaired","copy-from":"replica","attacks":[
            {"id":"THRUST","relative":{"to_hit":1}}
        ]}
    ]);
    let d = Catalog::from_json(&records.to_string()).unwrap();
    let original = &d.item_definition("saber").unwrap().melee_attacks["CUT"];
    assert_eq!((original.to_hit, original.amount(Cut, 0)), (1, 28));
    let attacks = &d.item_definition("replica").unwrap().melee_attacks;
    let cut = &attacks["CUT"];
    assert_eq!(
        (cut.to_hit, cut.amount(Bash, 0), cut.amount(Cut, 0)),
        (0, 4, 2)
    );
    assert_eq!(cut.max_range, Some(1));
    let thrust = &attacks["THRUST"];
    assert_eq!(
        (
            thrust.to_hit,
            thrust.amount(Bash, 0),
            thrust.amount(Stab, 0)
        ),
        (-1, 6, 2)
    );
    assert_eq!(
        (thrust.min_range, thrust.unit(Stab).unwrap().penetration),
        (2, 3)
    );
    assert_eq!(thrust.armor_percent[&Stab], 75);
    let repaired = &d.item_definition("repaired").unwrap().melee_attacks;
    assert_eq!(&repaired["CUT"], cut);
    assert_eq!(repaired["THRUST"].to_hit, 0);
    assert_eq!(repaired["THRUST"].damage, thrust.damage);
}

/// BN keeps an attack of the parent that the list of the child does not
/// name, and adds `relative` damage to the type. Magical Nights' animist
/// broadsword names only SLASH and must keep CUT. Check a child with a whole
/// new attack, one with changed amounts and one with an empty list.
#[test]
fn a_local_list_keeps_the_other_attacks_of_the_parent() {
    let records = json!([
        {"type":"GENERIC","id":"broad","name":"broad","weight":"910 g","volume":"1250 ml",
            "attacks":[
                {"id":"CUT","to_hit":1,"damage":{"values":[
                    {"damage_type":"cut","amount":28,"armor_penetration":2,"armor_multiplier":0.5}]}},
                {"id":"SLASH","to_hit":2,"damage":{"damage_type":"cut","amount":30}}
            ]},
        {"type":"GENERIC","id":"animist","copy-from":"broad","attacks":[
            {"id":"SLASH","to_hit":3,"damage":{"damage_type":"cut","amount":35}}
        ]},
        {"type":"GENERIC","id":"heated","copy-from":"broad","attacks":[
            {"id":"CUT","relative":{"damage":{"values":[
                {"damage_type":"cut","amount":-8,"armor_penetration":3,"armor_multiplier":0.5},
                {"damage_type":"heat","amount":4}]}},
             "proportional":{"damage":{"values":[
                {"damage_type":"cut","amount":0.5},{"damage_type":"bash","amount":2}]}}}
        ]},
        {"type":"GENERIC","id":"same","copy-from":"broad","attacks":[]}
    ]);
    let d = Catalog::from_json(&records.to_string()).unwrap();
    let attacks = |id: &str| &d.item_definition(id).unwrap().melee_attacks;
    let (broad, animist) = (attacks("broad"), attacks("animist"));
    assert_eq!(animist.len(), 2);
    assert_eq!(animist["CUT"], broad["CUT"]);
    let slash = &animist["SLASH"];
    assert_eq!((slash.to_hit, slash.amount(Cut, 0)), (3, 35));
    let cut = &attacks("heated")["CUT"];
    assert_eq!((cut.amount(Cut, 0), cut.amount(Heat, 0)), (10, 4));
    assert_eq!(cut.unit(Cut).unwrap().penetration, 5);
    assert_eq!((cut.armor_percent[&Cut], cut.unit(Bash)), (25, None));
    assert_eq!(attacks("same"), broad);
}

/// A missing base or a bad scale must still stop the load. Try each
/// malformed edit on a weapon with one known attack and damage type.
#[test]
fn inherited_attacks_reject_missing_damage_and_invalid_edits() {
    for edit in [
        json!({"id":"UNKNOWN","relative":{"to_hit":1}}),
        json!({"id":"CUT","relative":{"to_hit":2147483647}}),
        json!({"id":"CUT","relative":false}),
        json!({"id":"CUT","relative":{"damage":{"damage_type":"cut","amount":-29}}}),
        json!({"id":"CUT","proportional":0.5}),
        json!({"id":"CUT","proportional":{"damage":{"values":[]}}}),
        json!({"id":"CUT","proportional":{"damage":{"values":[{"damage_type":"cut"}]}}}),
        json!({"id":"CUT","proportional":{"damage":{"values":[{"damage_type":"cut","amount":-0.5}]}}}),
        json!({"id":"CUT","proportional":{"damage":{"values":[{"damage_type":"cut","amount":1e9}]}}}),
    ] {
        let records = json!([
            {"type":"GENERIC","abstract":"saber","name":"saber",
                "attacks":[{"id":"CUT","to_hit":1,"damage":{"damage_type":"cut","amount":28}}]},
            {"type":"GENERIC","id":"replica","copy-from":"saber","attacks":[edit]}
        ]);
        let error = Catalog::from_json(&records.to_string()).unwrap_err();
        let attack = edit["id"].as_str().unwrap();
        assert!(
            format!("{error:#}").contains(&format!("melee attack {attack}")),
            "{edit} failed for the wrong reason: {error:#}"
        );
    }
}

/// Explicit out-of-range attacks cost no stamina, time or roll. Auto then
/// chooses a valid attack and a save resumes with the identical combat log.
#[test]
fn distance_is_checked_before_spending_or_rolling() {
    for (distance, attack, other, action) in [
        (1, "BASH_NEAR", "PIERCE", Action::Step(East)),
        (2, "PIERCE", "BASH_NEAR", Action::Reach(East)),
    ] {
        let start = game("pole", "armored", 1 + distance);
        let mut w = start.clone();
        w.set_weapon_attack(Some(other)).unwrap();
        let before = state(&w);
        assert_eq!(w.apply(action), Outcome::Blocked);
        assert_eq!(state(&w), before);
        w.set_weapon_attack(None).unwrap();
        let cost = w.elapsed_cost(w.attack_cost());
        assert_eq!(w.apply(action), Outcome::Hit);
        assert_eq!(w.elapsed_moves(), u64::from(cost));
        let report = &w.combat_report().unwrap().attacks[0];
        let used = report.weapon_attack.as_ref().unwrap();
        assert_eq!(
            (&*used.id, used.range, &*used.weapon),
            (attack, distance, "pole")
        );
        if distance == 2 {
            let stab = report.damage.iter().find(|r| r.kind == Stab).unwrap();
            assert!(stab.dealt > 0 && stab.blocked == 0);
            let shock = report.damage.iter().find(|r| r.kind == Electric).unwrap();
            assert!(shock.dealt > 0 && shock.blocked > 0);
        }
        w.set_weapon_attack(Some(attack)).unwrap();
        let saved = state(&w);
        let mut resumed = start.clone();
        resumed
            .restore_snapshot(
                &serde_json::from_value(saved.clone()).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(state(&resumed), saved);
        assert_eq!(resumed.apply(action), w.apply(action));
        assert_eq!(state(&resumed), state(&w));
        for pointer in [
            "/inventory/attack",
            "/combat/report/attacks/0/weapon_attack/id",
        ] {
            let mut corrupt = saved.clone();
            *corrupt.pointer_mut(pointer).unwrap() = json!("bogus");
            reject(start.clone(), corrupt);
        }
        let mut corrupt = saved;
        corrupt["combat"]["report"]["attacks"][0]["weapon_attack"]["range"] = json!(3);
        reject(start, corrupt);
    }
}

/// Damage against armor and the low-HP cap can favor the accurate stab
/// over a heavy cut. A manual override wins when both are within reach.
#[test]
fn automatic_selection_uses_the_actual_defender() {
    for (enemy, manual, expected) in [
        ("target", None, "A"),
        ("armored", None, "B"),
        ("fragile", None, "B"),
        ("armored", Some("A"), "A"),
    ] {
        let mut w = game("blade", enemy, 2);
        w.set_weapon_attack(manual).unwrap();
        let before = state(&w);
        let _ = w.weapon_attack_damage("B").unwrap();
        assert_eq!(state(&w), before);
        let _ = w.apply(Action::Step(East));
        let a = &w.combat_report().unwrap().attacks[0];
        assert_eq!(a.weapon_attack.as_ref().unwrap().id, expected, "{enemy}");
    }
}

/// The wielded copy alone gets a selection. Wear changes every damage
/// component, and destroying or dropping that copy returns to auto mode.
#[test]
fn wear_and_selection_are_bound_to_one_copy() {
    let mut w = game("pole", "target", 3);
    let id = w.weapon_instance().unwrap();
    let spare = w.give_starting_item(w.weapon().unwrap()).unwrap();
    w.set_weapon_attack(Some("PIERCE")).unwrap();
    assert_eq!(w.weapon_condition(id).unwrap().bashing, 0);
    assert_eq!(w.weapon_condition(spare).unwrap().bashing, 30);
    let mut dropped = w.clone();
    assert_ne!(
        dropped.apply(Action::Drop {
            id,
            count: 1,
            position: p(1)
        }),
        Outcome::Blocked
    );
    assert_eq!(dropped.selected_weapon_attack(), None);
    assert!(state(&dropped)["inventory"].get("attack").is_none());
    let damage = |w: &World<'_>| {
        w.weapon_attack_damage("PIERCE")
            .unwrap()
            .into_iter()
            .find(|d| d.kind == Electric)
            .unwrap()
            .raw
    };
    assert_eq!(damage(&w), 12);
    assert_eq!(w.damage_weapon(id), Some(false));
    assert_eq!(damage(&w), 10);
    while w.damage_weapon(id) == Some(false) {}
    assert_eq!(w.weapon(), None);
    assert_eq!(w.selected_weapon_attack(), None);
    assert!(state(&w)["inventory"].get("attack").is_none());
}

/// A changed damage rule invalidates a current snapshot. Prior campaigns
/// stay unprofiled and keep their original inventory and combat fingerprints.
#[test]
fn old_campaigns_keep_their_original_rules() {
    let fresh = game("pole", "target", 2);
    let changed = catalog(31);
    reject(arena(&changed, ROOM, true), state(&fresh));
    let mut legacy = arena(data(), ROOM, false);
    assert!(legacy
        .weapon_stats(data().item_kind("pole").unwrap())
        .is_none());
    assert!(legacy.set_weapon_attack(None).is_err());
    let save = state(&legacy);
    assert!(save["tactics"].get("weapon_rules").is_none());
    let mut resumed = arena(&changed, ROOM, false);
    resumed
        .restore_snapshot(
            &serde_json::from_value(save.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(state(&resumed), save);
    let mut corrupt = save;
    corrupt["inventory"]["attack"] = json!("BASH_NEAR");
    reject(legacy, corrupt);
}

/// Wall tiles, bystanders and vehicle parts intercept the reach ray. An
/// adjacent monster also prevents selecting a target behind it.
#[test]
fn reach_never_skips_an_obstacle() {
    let npcs = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"wheel","item":"wheel","durability":40},
            {"type":"vehicle","id":"cart","parts":[{"x":1,"y":0,"part":"wheel"}]}
        ])
        .to_string(),
    )
    .unwrap();
    for blocker in ["wall", "npc", "vehicle", "monster"] {
        let mut w = arena(
            data(),
            if blocker == "wall" { "..#....." } else { ROOM },
            true,
        );
        wield(&mut w, "pole");
        w.spawn_monster(p(3), "target").unwrap();
        w.set_weapon_attack(Some("PIERCE")).unwrap();
        match blocker {
            "npc" => {
                w.enable_community(&npcs).unwrap();
                w.spawn_npc("guard", p(2)).unwrap();
            }
            "vehicle" => {
                w.enable_vehicles(&cars, Calendar::default()).unwrap();
                w.spawn_vehicle("cart", p(3), West, 0).unwrap();
            }
            "monster" => w.spawn_monster(p(2), "target").unwrap(),
            _ => {}
        }
        let before = state(&w);
        assert!(matches!(
            w.apply(Action::Reach(East)),
            Outcome::NoTarget | Outcome::Blocked
        ));
        assert_eq!(state(&w), before);
    }
}

/// A survivor's specialist skill affects only the relevant physical unit.
/// The electric component of a charged spear is independent of stabbing.
#[test]
fn the_same_copy_accounts_for_trained_weapon_skills() {
    use crt_core::character::CharacterProfile;
    let mut w = game("pole", "target", 3);
    let preview = |w: &World<'_>| w.weapon_attack_damage("PIERCE").unwrap();
    let before = preview(&w);
    let mut profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    profile.skills.insert("stabbing".into(), 5);
    w.enable_training(&profile).unwrap();
    let after = preview(&w);
    let amount =
        |rows: &[crt_core::DamageReport], kind| rows.iter().find(|r| r.kind == kind).unwrap().raw;
    assert_eq!(amount(&before, Stab), 19);
    assert_eq!(amount(&after, Stab), 34);
    assert_eq!(amount(&after, Electric), amount(&before, Electric));
    assert_eq!(amount(&after, Bash), amount(&before, Bash));
}
