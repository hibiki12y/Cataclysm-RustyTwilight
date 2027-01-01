//! Detailed combat must preserve action timing, replayable rolls, gear and death drops.

use crt_core::{
    Action::{self, Pickup, Step, ToggleInstance, Wait},
    BodyPart::{self, *},
    Catalog, Combatant,
    DamageType::{self, *},
    Direction::East,
    HitResult, MapSpec, Outcome, Point, Survivor, WeaponWear, World,
};
use serde_json::{json, Value};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog(extra: Vec<Value>) -> Catalog {
    let mut rows = vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"}),
        json!({"type":"MONSTER","abstract":"actor","hp":100,"speed":100,"melee_skill":100,
            "melee_dice":5,"melee_dice_sides":1,"aggression":100,"vision_night":3,"flags":["SEES"]}),
        json!({"type":"MONSTER","id":"dummy","copy-from":"actor","flags":["IMMOBILE"]}),
        json!({"type":"MONSTER","id":"foe","copy-from":"actor"}),
        json!({"type":"GENERIC","id":"knife","weight":"186 g","volume":"125 ml","cutting":30,"to_hit":1}),
        json!({"type":"GENERIC","id":"pole","weight":"1 kg","volume":"1 L","cutting":24,"bashing":1,
             "flags":["STAB","REACH_ATTACK"]}),
    ];
    for part in BodyPart::ALL {
        rows.push(json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,u8::from(part==Torso),0]}));
    }
    rows.extend(extra);
    Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
}

fn initial(data: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w
}

fn world(data: &Catalog, seed: u64) -> World<'_> {
    let mut w = initial(data);
    w.seed_combat(seed);
    w.enable_combat().unwrap();
    w
}

fn equip(w: &mut World<'_>, kind: &str) -> u64 {
    let id = w.place_single_by_id(p(1), kind).unwrap();
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    assert!(
        matches!(
            w.apply(ToggleInstance(id)),
            Outcome::Wielded(_) | Outcome::Worn(_)
        ),
        "{kind}"
    );
    id
}

/// Opting into injuries alone keeps the guaranteed flat strike. Enabling
/// combat later must never change the rules of an existing replay.
#[test]
fn combat_requires_initial_injury_mode() {
    let data = catalog(vec![]);
    let mut legacy = initial(&data);
    legacy.spawn_monster(p(1), "dummy").unwrap();
    assert_eq!(legacy.apply(Step(East)), Outcome::Hit);
    assert_eq!((legacy.damage_dealt(), legacy.combat_report()), (40, None));
    assert!(legacy.enable_combat().is_err());
    let mut typed = world(&data, 42);
    assert!(typed.enable_combat().is_err());
    assert!(typed.combat_report().is_none());
    assert_eq!(typed.attack_damage(), 3);
    typed.spawn_monster(p(1), "dummy").unwrap();
    assert_eq!(typed.apply(Step(East)), Outcome::Hit);
    assert!((1..=6).contains(&typed.damage_dealt()));
    assert_eq!(typed.combat_report().unwrap().attacks[0].attack_roll, 40);
    typed.apply(Wait);
    assert!(typed.combat_report().is_none());
}

/// An evasive target always wins this seeded contest. A missed swing spends
/// stamina and the knife's 3 extra stumble moves, but never damages the knife.
#[test]
fn a_dodge_costs_time_but_preserves_the_weapon() {
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"agile","copy-from":"dummy","dodge":100}),
    ]);
    let mut w = world(&data, 0);
    let id = equip(&mut w, "knife");
    w.set_weapon_wear(WeaponWear::Always);
    w.spawn_monster(p(1), "agile").unwrap();
    let before = w.elapsed_moves();
    let cost = w.attack_cost();
    let stamina = w.survivor().unwrap().stamina;
    assert_eq!(w.apply(Step(East)), Outcome::Missed);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost + 3));
    assert!(w.survivor().unwrap().stamina < stamina);
    assert_eq!(w.weapon_condition(id).unwrap().damage, 0);
    assert_eq!(w.damage_dealt(), 0);
    assert_eq!(w.monsters()[0].hp, 100);
    let strike = &w.combat_report().unwrap().attacks[0];
    assert_eq!(strike.result, HitResult::Dodge);
    assert_eq!((strike.attack_roll, strike.dodge_roll), (65, 500));
    assert!(strike.damage.is_empty());
    assert_eq!(w.apply(Step(crt_core::Direction::West)), Outcome::Blocked);
    assert!(w.combat_report().is_none());
}

/// Compare critical and ordinary hits against exactly ten points of natural
/// cut armor. Damage is reduced by armor before the specialist skill multiplier.
#[test]
fn critical_slashes_penetrate_armor_and_wear_uses_physical_id() {
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"shell","copy-from":"dummy","armor_cut":10,"armor_bash":100}),
    ]);
    for (seed, expected, raw, dealt) in [
        (0, HitResult::Hit, 24, 16),
        (11, HitResult::Critical, 30, 26),
    ] {
        let mut w = world(&data, seed);
        let id = equip(&mut w, "knife");
        w.set_weapon_wear(WeaponWear::Always);
        w.spawn_monster(p(1), "shell").unwrap();
        let mut other = w.clone();
        for _ in 0..3 {
            assert_eq!(w.attack_damage(), 26);
        }
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        other.apply(Step(East));
        assert_eq!(w.combat_report(), other.combat_report());
        let strike = &w.combat_report().unwrap().attacks[0];
        assert_eq!(
            (strike.result, strike.attacker.clone()),
            (expected, Combatant::Player)
        );
        assert_eq!(strike.damage[0].dealt, 0);
        let slash = strike.damage[1];
        assert_eq!(
            (slash.kind, slash.raw, slash.blocked, slash.dealt),
            (Cut, raw, raw - dealt, dealt)
        );
        assert_eq!((w.monsters()[0].hp, w.damage_dealt()), (100 - dealt, dealt));
        assert_eq!(w.weapon_condition(id).unwrap().damage, 1);
        assert!(w.attack_damage() < 26);
    }
}

/// Reach attacks must use a spear's stabbing damage and respect remaining HP.
/// When it breaks on the killing blow, the next attack preview is unarmed.
#[test]
fn a_breaking_reach_weapon_uses_its_pre_hit_stats() {
    let data = catalog(vec![
        json!({"type":"GENERIC","id":"brittle","copy-from":"pole","damage_states":[0,0]}),
        json!({"type":"MONSTER","id":"fragile","copy-from":"dummy","hp":4,"armor_bash":100}),
    ]);
    let mut w = world(&data, 0);
    let id = equip(&mut w, "brittle");
    w.set_weapon_wear(WeaponWear::Always);
    w.spawn_monster(p(2), "fragile").unwrap();
    let before = w.elapsed_moves();
    let cost = w.attack_cost();
    assert_eq!(w.apply(Action::Reach(East)), Outcome::Killed);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    let hit = &w.combat_report().unwrap().attacks[0];
    assert_eq!(
        (hit.damage[1].kind, hit.damage[1].raw, hit.damage[1].dealt),
        (Stab, 15, 4)
    );
    assert_eq!((w.damage_dealt(), w.kills(), w.attack_damage()), (4, 1, 3));
    assert!(w.last_weapon_wear().unwrap().destroyed);
    assert!(w.instance(id).is_none());
}

/// Like damage units coalesce before a single coverage check per layer.
/// Four penetration points cancel three outer and one inner resistance.
#[test]
fn typed_damage_crosses_layers_then_wounds_the_survivor_once() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"outer","material_thickness":3,"coverage":100,
              "covers":["torso"],"flags":["OUTER","UNBREAKABLE"]}),
        json!({"type":"ARMOR","id":"inner","material_thickness":4,"coverage":100,
              "covers":["torso"],"flags":["SKINTIGHT","UNBREAKABLE"]}),
        json!({"type":"MONSTER","id":"claws","copy-from":"actor","melee_damage":[
            {"damage_type":"cut","amount":12,"armor_penetration":2},
            {"damage_type":"cut","amount":10,"armor_penetration":2},
            {"damage_type":"electric","amount":3}]}),
    ]);
    let mut w = world(&data, 42);
    equip(&mut w, "outer");
    equip(&mut w, "inner");
    assert_eq!(w.worn_armor_ids().count(), 2);
    w.spawn_monster(p(1), "claws").unwrap();
    assert_eq!(w.apply(Wait), Outcome::Waited);
    let report = w.combat_report().unwrap();
    assert!(report.armor_damage.is_empty());
    assert_eq!(report.attacks.len(), 1);
    let hit = &report.attacks[0];
    assert_eq!(hit.part, Some(Torso));
    let rows: Vec<_> = hit
        .damage
        .iter()
        .map(|row| (row.kind, row.raw, row.blocked, row.dealt))
        .collect();
    assert_eq!(
        rows,
        [(Cut, 22, 3, 19), (Electric, 3, 0, 3), (Bash, 5, 5, 0)]
    );
    assert_eq!(
        (w.blocked_damage(), w.last_hit_blocked(), w.damage_taken()),
        (8, 8, 22)
    );
    let torso = w.injuries().unwrap().part(Torso);
    assert_eq!((torso.hp, torso.bleeding), (62, 1));
}

/// A three-die attack with zero sides may still have a typed bonus. Verify
/// all thirteen channels once, including exact pain input and report ordering.
#[test]
fn nonphysical_and_zero_sided_attacks_use_the_catalog() {
    let damage: Vec<_> = DamageType::ALL
        .iter()
        .map(|kind| json!({"damage_type":kind.id(),"amount":1}))
        .collect();
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"prism","copy-from":"actor","melee_dice":3,"melee_dice_sides":0,"melee_damage":damage}),
        json!({"type":"MONSTER","id":"harmless","copy-from":"prism","melee_dice":0}),
        json!({"type":"MONSTER","id":"no_damage","copy-from":"actor","melee_dice_sides":0}),
    ]);
    let mut w = world(&data, 42);
    w.spawn_monster(p(1), "prism").unwrap();
    w.apply(Wait);
    let attack = &w.combat_report().unwrap().attacks[0];
    assert_eq!(attack.damage.len(), DamageType::ALL.len());
    assert_eq!(w.damage_taken(), 13);
    for (row, kind) in attack.damage.iter().zip(DamageType::ALL) {
        assert_eq!((row.kind, row.raw, row.dealt), (kind, 1, 1));
    }
    for id in ["harmless", "no_damage"] {
        let mut w = world(&data, 42);
        w.spawn_monster(p(1), id).unwrap();
        w.apply(Wait);
        assert!(w.combat_report().is_none());
    }
}

/// A seeded hit breaks a weak outer garment. The very next cut in the same
/// blow must bypass it, and the report must identify the destroyed physical copy.
#[test]
fn broken_gear_stops_protecting_later_units() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"shell","coverage":100,"covers":["torso"],
            "material_thickness":30,"damage_states":[0,0],"flags":["FRAGILE"]}),
        json!({"type":"MONSTER","id":"shredder","copy-from":"actor","melee_dice_sides":0,
            "melee_damage":[{"damage_type":"bash","amount":30},{"damage_type":"cut","amount":18}]}),
    ]);
    let mut w = world(&data, 0);
    let id = equip(&mut w, "shell");
    let spare = w.place_single_by_id(p(1), "shell").unwrap();
    w.spawn_monster(p(1), "shredder").unwrap();
    w.apply(Wait);
    let report = w.combat_report().unwrap();
    assert_eq!(report.armor_damage.len(), 1);
    let event = &report.armor_damage[0];
    assert!(event.destroyed && event.damage >= 2);
    let json = serde_json::to_value(event).unwrap();
    assert_eq!(json["item_id"], "shell");
    assert!(json.get("item").is_none());
    assert_eq!(event.id, id);
    assert_eq!(w.instance(id), None);
    assert_eq!(w.armor_damage(spare), Some(0));
    assert_eq!(w.worn_armor_ids().count(), 0);
    assert_eq!((w.blocked_damage(), w.damage_taken()), (30, 18));
    assert_eq!(w.injuries().unwrap().part(Torso).bleeding, 1);
}

/// A defense can trigger even on a lethal hit. Electrical contact shares one
/// roll between both arms. Insulated gloves or a wooden club stop it.
#[test]
fn contact_retaliation_checks_the_weapon_and_gloves() {
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"electric","copy-from":"dummy","hp":1,"special_when_hit":["ZAPBACK",100]}),
        json!({"type":"MONSTER","id":"acid","copy-from":"dummy","special_when_hit":["ACIDSPLASH",100]}),
        json!({"type":"ARMOR","id":"gloves_leather","flags":["NONCONDUCTIVE"],"material_thickness":1,
            "coverage":95,"covers":["hands"]}),
        json!({"type":"GENERIC","id":"club","flags":["NONCONDUCTIVE"],"weight":"1 kg","volume":"1 L","bashing":7}),
    ]);
    for gear in [None, Some("gloves_leather"), Some("club")] {
        let mut w = world(&data, 0);
        if let Some(id) = gear {
            equip(&mut w, id);
        }
        w.spawn_monster(p(1), "electric").unwrap();
        assert_eq!(w.apply(Step(East)), Outcome::Killed);
        let log = &w.combat_report().unwrap().attacks;
        if gear.is_none() {
            assert_eq!(log.len(), 3);
            assert!(log[1].retaliation && log[2].retaliation);
            assert_eq!((log[1].part, log[2].part), (Some(ArmL), Some(ArmR)));
            assert_eq!(log[1].damage, log[2].damage);
            assert_eq!(log[1].damage[0].kind, Electric);
            assert_eq!(w.damage_taken(), 2 * log[1].damage[0].dealt);
        } else {
            assert_eq!((log.len(), w.damage_taken()), (1, 0));
        }
    }
    let mut w = world(&data, 0);
    w.spawn_monster(p(1), "acid").unwrap();
    w.apply(Step(East));
    let log = &w.combat_report().unwrap().attacks;
    assert_eq!(log.len(), 2);
    assert!(log[1].retaliation);
    assert_eq!(log[1].damage[0].kind, Acid);
    assert!((1..=5).contains(&w.damage_taken()));
}

/// Killing a bleeding monster must preserve its death draw and give no extra
/// weapon wear. Cold, non-flesh and dry targets are immune to this effect.
#[test]
fn monster_bleeding_uses_the_world_clock_and_preserves_loot() {
    let data = catalog(vec![
        json!({"type":"GENERIC","id":"scrap"}),
        json!({"type":"MONSTER","id":"warm","copy-from":"dummy","hp":27,"flags":["IMMOBILE","WARM"],
            "material":["flesh"],"armor_bash":100,"death_drops":{"subtype":"collection","items":[{"item":"scrap"}]}}),
        json!({"type":"MONSTER","id":"cold","copy-from":"warm","flags":["IMMOBILE"]}),
        json!({"type":"MONSTER","id":"stone","copy-from":"warm","material":["stone"]}),
    ]);
    for id in ["cold", "stone", "warm"] {
        let mut w = world(&data, 0);
        equip(&mut w, "knife");
        w.spawn_monster(p(1), id).unwrap();
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        assert_eq!(w.damage_dealt(), 24);
        assert_eq!(w.monsters()[0].bleeding, u16::from(id == "warm"));
        w.advance_time(10_000).unwrap();
        if id == "warm" {
            assert_eq!(w.kills(), 1);
            assert!(w.monsters().is_empty());
            assert_eq!(w.instance(2).unwrap().position, Some(p(1)));
            assert_eq!(w.last_weapon_wear(), None);
        } else {
            assert_eq!(w.monsters()[0].hp, 3);
        }
    }
}

/// A fast enemy can strike twice on one turn. Cross a partial second, compare
/// each blow with separate waits, then make sure the next action starts fresh.
#[test]
fn combat_times_follow_turns_and_preserve_simultaneous_hits() {
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"fast","copy-from":"actor","speed":200,"attack_cost":100}),
    ]);
    let mut whole = world(&data, 42);
    whole.spawn_monster(p(1), "fast").unwrap();
    whole.advance_time(40).unwrap();
    let mut split = whole.clone();
    let mut expected = Vec::new();
    for moves in [60, 100, 100, 100, 40] {
        split.advance_time(moves).unwrap();
        if let Some(report) = split.combat_report() {
            for attack in &report.attacks {
                expected.push((split.elapsed_moves(), attack.clone()));
            }
        }
    }
    assert!(expected.windows(2).any(|pair| pair[0].0 == pair[1].0));
    assert!(expected.first().unwrap().0 < expected.last().unwrap().0);
    whole.advance_time(400).unwrap();
    let actual = whole
        .timed_attacks()
        .map(|(at, attack)| (at, attack.clone()))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    let before = whole.elapsed_moves();
    whole.advance_time(100).unwrap();
    let next = whole.timed_attacks().map(|(at, _)| at).collect::<Vec<_>>();
    assert!(!next.is_empty() && next.iter().all(|&at| at > before));
}
