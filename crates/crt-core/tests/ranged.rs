//! Drive the same aim, shot, throw, impact and fuse paths used by the terminal.

use crt_core::{
    Action::{Aim, Pickup, Reload, Shoot, Step, Throw, ToggleInstance, Wait},
    AttackSource, BodyPart, Catalog, Combatant, DamageType,
    Direction::East,
    HitResult, MapSpec, Outcome, Point, Survivor, WeaponWear, World,
};
use serde_json::{json, Value};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn fixture(extra: Vec<Value>) -> Catalog {
    let mut rows = vec![
        json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
        json!({"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"}),
        json!({"type":"terrain","id":"glass","copy-from":"wall","flags":["TRANSPARENT"]}),
        json!({"type":"MONSTER","id":"dummy","hp":120,"armor_bullet":9,"speed":100,
            "flags":["IMMOBILE"],"aggression":100,"melee_dice":1,"melee_dice_sides":1}),
        json!({"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
            "skill":"pistol","bashing":2,"dispersion":18,"recoil":30,"range":14,"reload":80}),
        json!({"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
            "damage":{"damage_type":"bullet","amount":25,"armor_penetration":2},"recoil":120}),
        json!({"type":"GENERIC","id":"stone","weight":"500 g","volume":"250 ml","bashing":7}),
        json!({"type":"TOOL","id":"bomb","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"transform","active":true,"target":"bomb_active","target_charges":3}}),
        json!({"type":"TOOL","id":"bomb_active","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"explosion","explosion":{"damage":20,"radius":2,
                "fragment":{"range":4,"impact":{"damage_type":"bullet","amount":10}}}}}),
    ];
    rows.extend(extra);
    Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
}

fn world<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"floor","rows":[row, ".".repeat(row.len())],
        "terrain":{"#":"wall","g":"glass"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    assert!(w.enable_ranged().is_err());
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    assert!(w.enable_ranged().is_err());
    w.seed_combat(42);
    w
}

fn take(w: &mut World<'_>, name: &str) -> u64 {
    let id = w.place_single_by_id(p(1), name).unwrap();
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    id
}

fn load(w: &mut World<'_>, ammo: &str) {
    let gun = take(w, "pistol");
    assert!(matches!(w.apply(ToggleInstance(gun)), Outcome::Wielded(_)));
    take(w, ammo);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 4);
}

fn steady(w: &mut World<'_>, target: Point) {
    for _ in 0..70 {
        let preview = w.shot_preview(target).unwrap();
        if preview.aim_cost == 0 {
            return;
        }
        let time = w.elapsed_moves();
        let before = w.recoil();
        let cost = w.elapsed_cost(preview.aim_cost);
        assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
        assert_eq!(w.elapsed_moves() - time, u64::from(cost));
        assert!(w.recoil() < before);
    }
    panic!("sights did not converge");
}

/// Reject self-targeting and out-of-range shots without altering loaded
/// rounds or time. A preview never uses a random draw or changes recoil.
#[test]
fn failed_and_previewed_shots_do_not_change_the_next_roll() {
    let data = fixture(vec![]);
    let mut w = world(&data, "....................");
    assert_eq!(w.apply(Shoot(p(2))), Outcome::NoGun);
    load(&mut w, "round");
    let before = w.elapsed_moves();
    let mut other = w.clone();
    for to in [p(0), p(15), p(20), p(u16::MAX)] {
        assert_eq!(w.apply(Shoot(to)), Outcome::OutOfRange);
        assert_eq!(w.apply(Aim(to)), Outcome::OutOfRange);
        assert_eq!(w.elapsed_moves(), before);
    }
    for _ in 0..4 {
        let preview = w.shot_preview(p(14)).unwrap();
        assert_eq!((preview.range, preview.aim_cost), (14, 10));
        assert_eq!(w.recoil(), 3000);
    }
    assert_eq!(w.aim_target(), None);
    assert!(w.ranged_report().is_none());
    assert_eq!(w.wielded_ranged().unwrap().rounds, 4);
    assert_eq!(w.apply(Shoot(p(10))), Outcome::Fired);
    other.apply(Shoot(p(10)));
    assert_eq!(w.ranged_report(), other.ranged_report());
    assert_eq!(w.wielded_ranged().unwrap().rounds, 3);
}

/// Aim at an immobile target to check the sight floor, then shoot twice.
/// Only a real hit changes HP. Shooting must never trigger melee wear or shock.
#[test]
fn aim_recoil_and_projectile_damage_share_the_previewed_clock() {
    let data = fixture(vec![
        json!({"type":"MONSTER","id":"electric","copy-from":"dummy","special_when_hit":["ZAPBACK",100]}),
    ]);
    let mut w = world(&data, "........");
    load(&mut w, "round");
    w.set_weapon_wear(WeaponWear::Always);
    w.spawn_monster(p(3), "electric").unwrap();
    w.injure(BodyPart::LegL, 20).unwrap();
    let initial = w.shot_preview(p(3)).unwrap();
    steady(&mut w, p(3));
    assert_eq!(w.aim_target(), Some(p(3)));
    assert_eq!(w.recoil(), 44);
    let aimed = w.shot_preview(p(3)).unwrap();
    assert_eq!(aimed.dispersion + 2 * (3000 - 44), initial.dispersion);
    assert_eq!(
        w.shot_preview(Point { x: 0, y: 1 }).unwrap().dispersion,
        initial.dispersion
    );
    for (rounds, recoil, hp) in [(3, 144, 102), (2, 244, 84)] {
        let before = w.elapsed_moves();
        let cost = w.elapsed_cost(aimed.move_cost);
        assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
        assert_eq!(w.elapsed_moves() - before, u64::from(cost));
        assert_eq!(w.wielded_ranged().unwrap().rounds, rounds);
        assert_eq!((w.recoil(), w.monsters()[0].hp), (recoil, hp));
        assert_eq!((w.damage_dealt(), w.damage_taken()), (18, 0));
        assert!(w.last_weapon_wear().is_none());
        let attack = &w.combat_report().unwrap().attacks[0];
        assert_eq!(attack.source, AttackSource::Projectile);
        assert_eq!(attack.result, HitResult::Hit);
        assert_eq!(attack.attacker, Combatant::Player);
        let bullet = attack.damage[0];
        assert_eq!(
            (bullet.kind, bullet.raw, bullet.blocked, bullet.dealt),
            (DamageType::Bullet, 25, 7, 18)
        );
    }
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert_eq!((w.aim_target(), w.recoil()), (None, 3000));
    assert!(w.ranged_report().is_none());
}

/// Transparent glass still blocks a projectile. A person standing nearer
/// than the selected square intercepts the first shot instead of the target.
#[test]
fn flight_stops_at_obstacles_and_intervening_monsters() {
    let data = fixture(vec![]);
    let mut w = world(&data, "..g...");
    load(&mut w, "round");
    w.spawn_monster(p(3), "dummy").unwrap();
    assert!(w.map().sees(p(0), p(3)));
    assert_eq!(w.projectile_path(p(3)), [p(1), p(2)]);
    assert_eq!(w.shot_preview(p(3)).unwrap().blocked_at, Some(p(2)));
    steady(&mut w, p(3));
    assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
    assert_eq!(w.ranged_report().unwrap().impact, p(2));
    assert_eq!((w.damage_dealt(), w.monsters()[0].hp), (0, 120));
    w.spawn_monster(p(1), "dummy").unwrap();
    assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
    let report = w.ranged_report().unwrap();
    assert_eq!(
        (report.impact, report.path.as_slice()),
        (p(1), [p(1)].as_slice())
    );
    assert_eq!((w.monsters()[0].hp, w.monsters()[1].hp), (120, 102));
}

/// A single shotshell spends one loaded round for five independent hits.
/// Shot damage and the last-action combat report must include every pellet.
#[test]
fn pellet_impacts_accumulate_without_spending_extra_rounds() {
    let data = fixture(vec![
        json!({"type":"AMMO","id":"buck","copy-from":"round","shot":{"count":5,"half_angle":3}}),
    ]);
    let mut w = world(&data, ".....");
    load(&mut w, "buck");
    w.spawn_monster(p(1), "dummy").unwrap();
    steady(&mut w, p(1));
    assert_eq!(w.apply(Shoot(p(1))), Outcome::Fired);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 3);
    assert_eq!(w.ranged_report().unwrap().pellets, 5);
    assert_eq!(w.combat_report().unwrap().attacks.len(), 5);
    assert_eq!((w.monsters()[0].hp, w.damage_dealt()), (30, 90));
}

/// A thrown weapon keeps its physical id and wear on the landing square.
/// This is throwing damage, not a second wielded melee strike.
#[test]
fn throw_moves_exactly_one_physical_copy_and_charges_stamina() {
    let data = fixture(vec![]);
    let mut w = world(&data, "......");
    let stone = take(&mut w, "stone");
    let spare = take(&mut w, "stone");
    w.apply(ToggleInstance(stone));
    assert_eq!(w.damage_weapon(stone), Some(false));
    w.spawn_monster(p(2), "dummy").unwrap();
    let preview = w.throw_preview(stone, p(2)).unwrap();
    assert_eq!(
        (preview.range, preview.dispersion, preview.move_cost),
        (16, 500, 68)
    );
    let stamina = w.survivor().unwrap().stamina;
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(Throw {
            id: stone,
            target: p(2)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.elapsed_moves() - before, 68);
    assert_eq!(stamina - w.survivor().unwrap().stamina, 81);
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.instance(stone).unwrap().position, Some(p(2)));
    assert_eq!(w.weapon_condition(stone).unwrap().damage, 1);
    assert_eq!(w.instance(spare).unwrap().position, None);
    assert_eq!(w.ranged_report().unwrap().thrown, Some(stone));
    assert_eq!(w.damage_dealt(), 9);
    assert_eq!(
        w.apply(Throw {
            id: stone,
            target: p(1)
        }),
        Outcome::CannotThrow
    );
    assert_eq!(w.elapsed_moves() - before, 68);
}

/// A grenade next to a wall detonates at a fixed elapsed instant. The
/// opposite side is shielded. Restoring a partial turn must reproduce the rolls.
#[test]
fn a_timed_grenade_blast_respects_cover_and_fractional_time() {
    let data = fixture(vec![]);
    let mut w = world(&data, "...#...");
    let bomb = take(&mut w, "bomb");
    w.spawn_monster(p(2), "dummy").unwrap();
    w.spawn_monster(p(4), "dummy").unwrap();
    let before = w.elapsed_moves();
    assert_eq!(
        w.apply(Throw {
            id: bomb,
            target: p(2)
        }),
        Outcome::Thrown
    );
    assert!(w.instance(bomb).is_none());
    let pending = &w.active_explosives()[0];
    assert_eq!(
        (pending.position, pending.detonate_at),
        (p(2), before + 300)
    );
    let remaining = (pending.detonate_at - w.elapsed_moves()) as u32;
    let mut whole = w.clone();
    whole.advance_time(remaining).unwrap();
    w.advance_time(remaining - 1).unwrap();
    assert_eq!(w.monsters()[0].hp, 120);
    assert_eq!(w.active_explosives().len(), 1);
    w.advance_time(1).unwrap();
    assert!(w.active_explosives().is_empty());
    assert_eq!(w.injuries(), whole.injuries());
    assert_eq!(w.monsters(), whole.monsters());
    assert_eq!(w.combat_report(), whole.combat_report());
    let targets = w.monsters();
    assert_eq!((targets[0].hp, targets[1].hp), (99, 120));
    assert!(w.damage_taken() > 0);
    assert!(w
        .injuries()
        .unwrap()
        .parts()
        .all(|(_, part)| part.hp < part.max_hp));
    assert!(w
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .all(|h| h.source == AttackSource::Blast));
    w.apply(Wait);
    assert_eq!(w.ranged_report(), None);
}

/// A distant detonation wakes a sleeping player at the fuse deadline
/// even when neither the pressure wave nor the fragments reach them.
#[test]
fn a_missed_blast_interrupts_sleep_without_damage() {
    let data = fixture(vec![]);
    let mut w = world(&data, "..............");
    w.enable_needs().unwrap();
    let bomb = take(&mut w, "bomb");
    w.apply(Throw {
        id: bomb,
        target: p(7),
    });
    let deadline = w.active_explosives()[0].detonate_at;
    assert!(w.active_explosives()[0].position.x > 4);
    w.sleep(60 * 100).unwrap();
    assert_eq!(w.elapsed_moves(), deadline);
    assert_eq!(w.hp(), 100);
    assert_eq!(w.damage_taken(), 0);
    assert!(w.active_explosives().is_empty());
    w.sleep(60 * 100).unwrap();
    assert_eq!(w.elapsed_moves(), deadline + 6000);
}

/// A grenade must still tick in an empty world. A thrown explosive cartridge
/// is just an item, unlike a cartridge launched from the gun.
#[test]
fn fuse_survives_an_empty_map_and_only_a_fired_round_detonates() {
    let data = fixture(vec![
        json!({"type":"AMMO","id":"he","copy-from":"round","effects":["CUSTOM_EXPLOSION"],"explosion":{"damage":8,"radius":1}}),
    ]);
    let mut w = world(&data, "......");
    let bomb = take(&mut w, "bomb");
    w.apply(Throw {
        id: bomb,
        target: p(2),
    });
    w.advance_time(300).unwrap();
    assert!(w.damage_taken() > 0);
    assert!(w.active_explosives().is_empty());
    assert_eq!(w.ranged_report().unwrap().explosion_radius, 2);
    let mut w = world(&data, "......");
    load(&mut w, "he");
    let ammo = w.wielded_ranged().unwrap().ammo.unwrap();
    assert_eq!(w.explosion_stats(ammo), None);
    w.spawn_monster(p(2), "dummy").unwrap();
    steady(&mut w, p(2));
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    assert_eq!(w.damage_dealt(), 26);
    assert_eq!(w.ranged_report().unwrap().explosion_radius, 1);
    assert_eq!(
        w.combat_report().unwrap().attacks[1].source,
        AttackSource::Blast
    );
}

/// At speed one a two-point dodge always reaches 10/10. A dodged projectile
/// can continue to a second target, while a bullet hits the first one.
#[test]
fn a_slow_projectile_can_be_dodged_before_reaching_the_target() {
    let data = fixture(vec![
        json!({"type":"MONSTER","id":"nimble","copy-from":"dummy","flags":[],"aggression":0,"dodge":2}),
        json!({"type":"AMMO","id":"slow","copy-from":"round","speed":1}),
    ]);
    for (ammo, result) in [("slow", HitResult::Dodge), ("round", HitResult::Hit)] {
        let mut w = world(&data, "......");
        load(&mut w, ammo);
        w.spawn_monster(p(3), "dummy").unwrap();
        w.spawn_monster(p(1), "nimble").unwrap();
        steady(&mut w, p(3));
        assert_eq!(w.apply(Shoot(p(3))), Outcome::Fired);
        let attacks = &w.combat_report().unwrap().attacks;
        assert_eq!(attacks[0].result, result);
        if result == HitResult::Dodge {
            assert_eq!(attacks[0].attack_roll, attacks[0].dodge_roll);
            assert!(attacks[0].damage.is_empty());
            assert_eq!(attacks[1].result, HitResult::Hit);
            assert_eq!(w.ranged_report().unwrap().impact, p(3));
            assert_eq!((w.monsters()[0].hp, w.monsters()[1].hp), (102, 120));
        } else {
            assert_eq!(attacks.len(), 1);
            assert_eq!(w.ranged_report().unwrap().impact, p(1));
            assert_eq!((w.monsters()[0].hp, w.monsters()[1].hp), (120, 102));
        }
    }
}

/// A self-inflicted blast changes the price of the next action. This shot
/// still pays the pre-blast speed, even if the pain slows the survivor.
#[test]
fn point_blank_blast_does_not_reprice_the_shot() {
    let data = fixture(vec![
        json!({"type":"AMMO","id":"he","copy-from":"round","effects":["CUSTOM_EXPLOSION"],
            "explosion":{"damage":24,"radius":2}}),
    ]);
    let mut w = world(&data, ".....");
    load(&mut w, "he");
    let before = w.elapsed_moves();
    let raw = w.shot_preview(p(1)).unwrap().move_cost;
    let cost = w.elapsed_cost(raw);
    assert_eq!(w.apply(Shoot(p(1))), Outcome::Fired);
    assert!(w.damage_taken() > 0);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert!(w.elapsed_cost(raw) > cost);
    assert_eq!(w.aim_target(), None);
}

/// An interrupted long wait must stop at the lethal fuse, including when
/// the grenade was thrown a fraction of a second after a turn boundary.
#[test]
fn a_lethal_fuse_interrupts_waiting_at_the_exact_deadline() {
    let data = fixture(vec![
        json!({"type":"TOOL","id":"mine","copy-from":"bomb","use_action":{
            "type":"transform","active":true,"target":"armed","target_charges":2}}),
        json!({"type":"TOOL","id":"armed","use_action":{"type":"explosion",
            "explosion":{"damage":500,"radius":4}}}),
    ]);
    let mut w = world(&data, ".....");
    let id = take(&mut w, "mine");
    w.advance_time(13).unwrap();
    let deadline = w.elapsed_moves() + 200;
    assert_eq!(w.apply(Throw { id, target: p(1) }), Outcome::Thrown);
    w.advance_time(10_000).unwrap();
    assert_eq!((w.elapsed_moves(), w.hp()), (deadline, 0));
    assert!(w.active_explosives().is_empty());
    assert_eq!(w.apply(Wait), Outcome::Blocked);
}

fn shortbow(stamina: u32) -> (World<'static>, u64) {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    let data = DATA.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&path).unwrap()
    });
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["......","......"], "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(map.build(data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor {
        stamina,
        ..Survivor::new(data)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    let bow = take(&mut w, "shortbow");
    assert!(matches!(w.apply(ToggleInstance(bow)), Outcome::Wielded(_)));
    assert_eq!(w.apply(Shoot(p(2))), Outcome::NoAmmo);
    let arrows = take(&mut w, "arrow_wood");
    (w, arrows)
}

/// A real BN short bow draws a single arrow as part of firing. A recovered
/// projectile and an arrow thrown by hand must each hold exactly one charge.
#[test]
fn firing_and_throwing_do_not_duplicate_a_pack_of_bn_arrows() {
    let (mut w, arrows) = shortbow(10_000);
    let kind = w.instance(arrows).unwrap().kind;
    assert_eq!(w.loose_rounds(arrows), Some(10));
    let draw = w.reload_cost().unwrap();
    let before = w.elapsed_moves();
    assert_eq!(w.shot_preview(p(2)).unwrap().move_cost, draw + 80);
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    assert_eq!(w.elapsed_moves() - before, u64::from(draw + 80));
    assert_eq!(w.loose_rounds(arrows), Some(9));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
    assert_eq!(w.recoil(), 3000);
    let recovered = w
        .instances()
        .find(|it| it.kind == kind && it.position.is_some())
        .unwrap();
    assert_eq!(recovered.position, Some(w.ranged_report().unwrap().impact));
    assert_eq!(w.loose_rounds(recovered.id), Some(1));
    assert_eq!(w.throw_preview(arrows, p(1)).unwrap().move_cost, 56);
    assert_eq!(
        w.apply(Throw {
            id: arrows,
            target: p(1)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.loose_rounds(arrows), Some(8));
    let ground: Vec<_> = w
        .instances()
        .filter(|it| it.kind == kind && it.position.is_some())
        .collect();
    assert_eq!(ground.len(), 2);
    assert!(ground.iter().all(|it| w.loose_rounds(it.id) == Some(1)));
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 1);
    assert_eq!(w.shot_preview(p(2)).unwrap().move_cost, 80);
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    assert_eq!(w.loose_rounds(arrows), Some(7));
}

/// Check both sides of the short bow's 160 stamina requirement. Below 25%
/// the draw costs two extra moves for each missing percentage point.
#[test]
fn a_tired_archer_can_only_draw_after_recovering() {
    let (mut w, arrows) = shortbow(0);
    let before = w.elapsed_moves();
    assert_eq!(w.survivor().unwrap().stamina, 60);
    assert_eq!(w.shot_preview(p(2)), Err(Outcome::TooTired));
    assert_eq!(w.apply(Aim(p(2))), Outcome::TooTired);
    assert_eq!(w.apply(Shoot(p(2))), Outcome::TooTired);
    assert_eq!(w.loose_rounds(arrows), Some(10));
    assert_eq!(w.elapsed_moves(), before);
    w.advance_time(500).unwrap();
    assert_eq!(w.survivor().unwrap().stamina, 160);
    let cost = w.reload_cost().unwrap() + 80 + 48;
    assert_eq!(w.shot_preview(p(2)).unwrap().move_cost, cost);
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    assert_eq!(w.survivor().unwrap().stamina, 20 * (cost / 100));
    assert_eq!(w.loose_rounds(arrows), Some(9));
}

/// A quiet wait preserves aim. Subsequent blood loss interrupts it just
/// like a direct hit, with no change to the number of loaded rounds.
#[test]
fn only_damage_breaks_aim_while_waiting() {
    let data = fixture(vec![]);
    let mut w = world(&data, "......");
    load(&mut w, "round");
    assert_eq!(w.apply(Aim(p(2))), Outcome::Aimed);
    let recoil = w.recoil();
    w.apply(Wait);
    assert_eq!((w.aim_target(), w.recoil()), (Some(p(2)), recoil));
    w.injure_with(BodyPart::LegL, 50, crt_core::InjuryKind::Stab)
        .unwrap();
    assert_eq!((w.aim_target(), w.recoil()), (None, 3000));
    assert_eq!(w.apply(Aim(p(2))), Outcome::Aimed);
    assert!(w.recoil() < 3000);
    w.advance_time(12_000).unwrap();
    assert!(w.damage_taken() > 0);
    assert_eq!((w.aim_target(), w.recoil()), (None, 3000));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 4);
}

/// Throw a loaded pistol and a flexible flask. The payload changes range
/// and kinetic damage, then stays with that exact copy on the ground.
#[test]
fn payload_mass_and_volume_change_the_throw() {
    let data = fixture(vec![
        json!({"type":"AMMO","id":"heavy","copy-from":"round","weight":"400 g"}),
        json!({"type":"GENERIC","id":"skin","weight":"400 g","volume":"50 ml","bashing":3,"rigid":false,
            "container_data":{"contains":"2500 ml","seals":true,"watertight":true}}),
        json!({"type":"COMESTIBLE","id":"liquid","phase":"liquid","weight":"650 g","volume":"2500 ml"}),
    ]);
    let mut w = world(&data, "........");
    load(&mut w, "heavy");
    let gun = w.weapon_instance().unwrap();
    assert_eq!(w.throw_preview(gun, p(1)).unwrap().range, 2);
    assert_eq!(w.throw_preview(gun, p(3)), Err(Outcome::OutOfRange));
    w.spawn_monster(p(1), "dummy").unwrap();
    assert_eq!(
        w.apply(Throw {
            id: gun,
            target: p(1)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.damage_dealt(), 14);
    assert_eq!(w.ranged_weapon(gun).unwrap().rounds, 4);
    assert_eq!(w.instance(gun).unwrap().position, Some(p(1)));

    let mut w = world(&data, "........");
    let skin = w.place_single_by_id(p(1), "skin").unwrap();
    let water = w
        .place_liquid(skin, data.item_kind("liquid").unwrap(), 1)
        .unwrap();
    assert!(matches!(w.apply(Pickup(skin)), Outcome::PickedUp(_)));
    assert_eq!(w.throw_preview(skin, p(1)).unwrap().range, 6);
    w.spawn_monster(p(1), "dummy").unwrap();
    assert_eq!(
        w.apply(Throw {
            id: skin,
            target: p(1)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.damage_dealt(), 7);
    assert_eq!(w.contents(skin).unwrap().id, water);
    assert_eq!(w.instance(skin).unwrap().position, Some(p(1)));
}

/// A thrown explosive makes two sounds at the impact site. Verify that the
/// delayed blast overtakes the impact and the sound ages on the world clock.
#[test]
fn ranged_noise_uses_the_real_source_and_detonation_time() {
    let data = fixture(vec![]);
    let mut w = world(&data, "............");
    w.enable_senses(crt_core::Calendar::default()).unwrap();
    let bomb = take(&mut w, "bomb");
    assert_eq!(
        w.apply(Throw {
            id: bomb,
            target: p(7)
        }),
        Outcome::Thrown
    );
    let impact = w.ranged_report().unwrap().impact;
    assert_ne!(impact, w.player());
    assert_eq!(w.sound_at(impact), 55);
    let remaining = w.active_explosives()[0].detonate_at - w.elapsed_moves();
    w.advance_time(remaining as u32).unwrap();
    assert_eq!(w.sound_at(impact), 150);
    w.advance_time(300).unwrap();
    assert_eq!(w.sound_at(impact), 0);
    load(&mut w, "round");
    assert_eq!(w.apply(Shoot(p(7))), Outcome::Fired);
    assert_eq!(w.sound_at(w.player()), 130);
}

fn burst_range<'a>(data: &'a Catalog, ammo: &str) -> World<'a> {
    let mut w = world(data, "......");
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    let gun = take(&mut w, "automatic");
    assert!(matches!(w.apply(ToggleInstance(gun)), Outcome::Wielded(_)));
    take(&mut w, ammo);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    w.cycle_fire_mode().unwrap();
    w
}

/// Fire through a low-health interceptor. The next round must trace the
/// map again, and the original square must stay selected after either kill.
#[test]
fn burst_fire_retraces_each_round_after_a_kill() {
    let data = fixture(vec![
        json!({"type":"GUN","id":"automatic","copy-from":"pistol","burst":4}),
        json!({"type":"MONSTER","id":"weak","copy-from":"dummy","hp":10}),
    ]);
    let mut w = burst_range(&data, "round");
    for at in [p(1), p(2)] {
        w.spawn_monster(at, "weak").unwrap();
    }
    steady(&mut w, p(2));
    assert_eq!(w.apply(Shoot(p(2))), Outcome::Fired);
    assert!(w.monsters().is_empty());
    let shot = w.ranged_report().unwrap();
    assert_eq!((shot.target, shot.impact), (p(2), p(1)));
    let burst = shot.burst.as_ref().unwrap();
    assert_eq!((burst.requested, burst.fired, burst.hits), (4, 4, 2));
    assert_eq!(w.combat_report().unwrap().attacks.len(), 2);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
}

/// A pair of two-pellet shells spends two rounds. Count each shell once
/// in the burst report while retaining all four individual combat hits.
#[test]
fn burst_fire_counts_shell_hits_separately_from_pellets() {
    let data = fixture(vec![
        json!({"type":"GUN","id":"automatic","copy-from":"pistol","modes":[["DOUBLE","both",2],["REACH","reach",3,["MELEE"]]]}),
        json!({"type":"AMMO","id":"buck","copy-from":"round","shot":{"count":2,"half_angle":1}}),
    ]);
    let mut w = burst_range(&data, "buck");
    w.spawn_monster(p(1), "dummy").unwrap();
    steady(&mut w, p(1));
    assert_eq!(w.apply(Shoot(p(1))), Outcome::Fired);
    let shot = w.ranged_report().unwrap();
    let burst = shot.burst.as_ref().unwrap();
    assert_eq!(
        (burst.mode.as_str(), burst.fired, burst.hits, shot.pellets),
        ("DOUBLE", 2, 2, 2)
    );
    assert_eq!(w.combat_report().unwrap().attacks.len(), 4);
    assert_eq!(w.wielded_ranged().unwrap().rounds, 2);
    w.cycle_fire_mode().unwrap();
    assert_eq!(w.fire_mode(w.weapon_instance().unwrap()), Some("DEFAULT"));
}

/// A lethal blast on the first shot ends the burst immediately. Neither
/// the remaining rounds nor the report should imply extra projectiles.
#[test]
fn burst_fire_stops_on_a_lethal_first_blast() {
    let data = fixture(vec![
        json!({"type":"GUN","id":"automatic","copy-from":"pistol","burst":4}),
        json!({"type":"AMMO","id":"he","copy-from":"round","effects":["CUSTOM_EXPLOSION"],"explosion":{"damage":500,"radius":4}}),
    ]);
    let mut w = burst_range(&data, "he");
    assert_eq!(w.apply(Shoot(p(1))), Outcome::Fired);
    assert_eq!(w.hp(), 0);
    let burst = w.ranged_report().unwrap().burst.as_ref().unwrap();
    assert_eq!((burst.requested, burst.fired), (4, 1));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 3);
    assert_eq!(w.aim_target(), None);
}

/// An ally's kill is possible even without a BN import or a mount.
/// Restore a freshly generated map and check that the survivor gets
/// no personal kill and that the original enemy does not come back.
#[test]
fn a_scrambled_robots_kill_survives_a_generated_world_reload() {
    let data = fixture(vec![
        json!({"type":"TOOL","id":"jammer","weight":"50 g","volume":"50 ml",
            "use_action":{"type":"explosion","scrambler_blast_radius":1}}),
        json!({"type":"MONSTER","id":"drone","hp":10,"speed":100,
            "melee_skill":50,"melee_dice":1,"melee_dice_sides":4,
            "flags":["SEES","ELECTRONIC"]}),
        json!({"type":"MONSTER","id":"target","copy-from":"dummy","hp":1}),
    ]);
    let prepare = || {
        let mut w = world(&data, ".....");
        w.enable_lifecycle(6).unwrap();
        w.enable_robot_pulses(317).unwrap();
        w.spawn_monster(p(2), "drone").unwrap();
        w.spawn_monster(p(3), "target").unwrap();
        let item = w.place_single_by_id(p(1), "jammer").unwrap();
        (w, item)
    };
    let (mut w, id) = prepare();
    assert!(!w.native_companions_enabled());
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    assert_eq!(w.apply(Throw { id, target: p(1) }), Outcome::Thrown);
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "drone");
    assert_eq!(w.kills(), 0);
    assert_eq!(w.corpses().count(), 1);
    let snap = w.snapshot().unwrap();
    let (mut other, _) = prepare();
    other.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        serde_json::to_value(snap).unwrap()
    );
}
