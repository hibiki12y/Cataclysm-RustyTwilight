//! Opt-in campaign spellcasting against the checked-out Magical Nights data.
use crt_core::{BodyPart, Catalog, MapSpec, Point, SpellShape, Survivor, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/MagicalNights")
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let mut d=Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
            {"type":"terrain","id":"window","name":"window","symbol":"w","move_cost":0,"flags":"TRANSPARENT"},
            {"type":"terrain","id":"wire","name":"wire","symbol":"t","move_cost":0,"flags":["TRANSPARENT","THIN_OBSTACLE"]},
            {"type":"MONSTER","id":"target","hp":3000,"speed":100,"melee_dice":1,"melee_dice_sides":1,"aggression":100,"morale":100,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"walker","hp":3000,"speed":100,"melee_dice":1,"melee_dice_sides":1,"aggression":100,"morale":100,"vision_night":20,"flags":["SEES"]},
            {"type":"AMMO","id":"material_sand","weight":"8 g","volume":"250 ml","count":50,"ammo_type":"components"},
            {"type":"SPELL","id":"guaranteed","effect":"target_attack","min_damage":1,"valid_targets":["hostile"],"min_range":9,"base_casting_time":100,"flags":["NO_FAIL"],"max_level":2},
            {"type":"SPELL","id":"impossible","effect":"target_attack","min_damage":1,"valid_targets":["hostile"],"min_range":9,"base_casting_time":100,"energy_source":"MANA","base_energy_cost":10,"max_level":2},
            {"type":"SPELL","id":"brief_slow","effect":"target_attack","effect_str":"magic_slowed","min_duration":300,"min_range":9,"valid_targets":["hostile"],"base_casting_time":100,"flags":["NO_FAIL"]},
            {"type":"SPELL","id":"blood","effect":"recover_energy","effect_str":"MANA","valid_targets":["self"],"base_energy_cost":9,"energy_source":"HP","min_damage":25,"flags":["NO_FAIL"],"base_casting_time":10}
        ]).to_string()).unwrap();
        d.load_spells(&root().join("Spells")).unwrap();
        d.enable_spell_progression(&root()).unwrap();
        d.load_spellbooks(&root().join("items/spellbooks.json")).unwrap();
        d.load_spellbooks(&root().join("items/martial_manuals.json")).unwrap();
        d
    })
}
fn world(row: &str, known: &[(&str, u8)], int: u8) -> World<'static> {
    let d = data();
    let spec:MapSpec=serde_json::from_value(json!({"rows":["............","............",row,"............","............"],"fill_ter":"floor","terrain":{"w":"window","t":"wire"}})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(0, 2)).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_magic(int, known).unwrap();
    w
}
fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(mut w: World<'static>, saved: Value) -> World<'static> {
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    w
}

/// Real manuals expose cone, beam and enhancement spells only when all
/// referenced effects are available. An unsupported field cannot disappear.
#[test]
fn physical_manuals_follow_resolved_rules() {
    let d = data();
    for (id, shape) in [
        ("jolt", SpellShape::Cone),
        ("magus_mana_beam", SpellShape::Line),
        ("fireball", SpellShape::Projectile),
        ("magus_haste", SpellShape::Blast),
    ] {
        assert_eq!(d.spell(id).unwrap().rules.as_ref().unwrap().shape, shape);
    }
    for id in [
        "lightning_bolt",
        "cone_cold",
        "fire_storm",
        "teleport_strike",
    ] {
        assert!(!d.spell(id).unwrap().supported(), "{id}")
    }
    assert!(d
        .item_definition("adventurer_natural_tech_book")
        .unwrap()
        .teaches_spells
        .iter()
        .any(|id| id == "pocket_sand"));
    assert!(d.item_definition("DEBUG_spellbook").is_none());
}

/// A failed cast spends only time. The first successful cast reaches level
/// one exactly, while subsequent casting earns the normal 75 XP.
#[test]
fn successful_and_failed_casts_use_bn_xp() {
    let mut w = world("............", &[("guaranteed", 0), ("impossible", 0)], 8);
    let target = p(5, 2);
    w.spawn_monster(target, "target").unwrap();
    let original = w.clone();
    let before = snapshot(&w);
    for _ in 0..3 {
        let p = w.preview_spell("impossible", target).unwrap();
        assert_eq!(p.progress.unwrap().failure_bps, 10000);
    }
    assert_eq!(snapshot(&w), before);
    let miss = w.cast_spell("impossible", target).unwrap();
    assert!(!miss.success);
    assert_eq!(
        (
            miss.experience,
            w.elapsed_moves(),
            w.mana(),
            w.monsters()[0].hp
        ),
        (15, 100, 1000, 3000)
    );
    let hit = w.cast_spell("guaranteed", target).unwrap();
    assert_eq!(hit.experience, 4881);
    let next = w.spell_progress("guaranteed").unwrap();
    assert_eq!((next.xp, next.next), (4881, Some(6632)));
    assert_eq!(w.cast_spell("guaranteed", target).unwrap().experience, 75);
    let actual = snapshot(&w);
    assert_eq!(snapshot(&restore(original.clone(), actual.clone())), actual);
    let mut forged = actual;
    forged["magic"]["progression"]["xp"]["guaranteed"] = json!(6632);
    let mut fresh = original;
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(snapshot(&fresh), before);
}

/// Practice requires a carried book and changes the saved random stream.
/// Resume before the second session and verify both XP and subsequent casts.
#[test]
fn learning_and_practice_use_the_same_book() {
    let mut w = world("............", &[], 8);
    let id = w
        .give_starting_item(data().item_kind("wizard_beginner").unwrap())
        .unwrap();
    let original = w.clone();
    assert_eq!(w.spell_study_time("magic_missile"), Some(360000));
    assert!(w.study_spell(id, "magic_missile").unwrap());
    assert_eq!(w.spell_study_time("magic_missile"), Some(60000));
    assert!(w.study_spell(id, "magic_missile").unwrap());
    let learned = w.spell_progress("magic_missile").unwrap();
    assert!(learned.xp > 0 && learned.xp < 600);
    let saved = snapshot(&w);
    let mut resumed = restore(original.clone(), saved.clone());
    for game in [&mut w, &mut resumed] {
        assert!(game.study_spell(id, "magic_missile").unwrap());
        assert!(game.spell_progress("magic_missile").unwrap().xp > learned.xp);
    }
    assert_eq!(snapshot(&w), snapshot(&resumed));
    let mut corrupt = saved;
    corrupt["magic"]["progression"]["study_moves"]["magic_missile"] = json!(9999999);
    let mut fresh = original;
    assert!(fresh
        .restore_snapshot(
            &serde_json::from_value(corrupt).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

/// BN projectiles pass intervening enemies and thin obstacles, then stop
/// one square before a solid transparent barrier. A blast cannot cross it.
#[test]
fn spell_projectile_respects_terrain_not_creatures() {
    let mut w = world(
        "..t...w.....",
        &[("magus_mana_bolt", 15), ("fireball", 15)],
        20,
    );
    for x in [1, 4, 8] {
        w.spawn_monster(p(x, 2), "target").unwrap()
    }
    assert_eq!(
        w.preview_spell("magus_mana_bolt", p(4, 2)).unwrap().impact,
        p(4, 2)
    );
    let hit = w.cast_spell("magus_mana_bolt", p(4, 2)).unwrap();
    assert_eq!(hit.hits.len(), 1);
    assert_eq!(hit.hits[0].position, p(4, 2));
    let blast = w.cast_spell("fireball", p(8, 2)).unwrap();
    assert_eq!(blast.cast.impact, p(5, 2));
    assert_eq!(blast.hits.len(), 2);
    assert_eq!(w.monsters()[2].hp, 3000);
    assert!(blast.self_damage > 0);
}

/// A cone continues past the cursor while a beam ends there. Adjacent
/// targets outside each shape stay unharmed even at the same range.
#[test]
fn cone_and_line_have_different_footprints() {
    let mut w = world("............", &[("jolt", 15), ("magus_mana_beam", 15)], 20);
    for point in [p(2, 2), p(4, 2), p(1, 0)] {
        w.spawn_monster(point, "target").unwrap()
    }
    let cursor = p(2, 2);
    let targets = w.spell_targets("jolt", cursor).unwrap();
    assert_eq!(targets, vec![p(2, 2), p(4, 2)]);
    assert_eq!(w.cast_spell("jolt", cursor).unwrap().hits.len(), 2);
    let beam = w.cast_spell("magus_mana_beam", cursor).unwrap();
    assert_eq!(beam.hits.len(), 1);
    assert_eq!(beam.hits[0].position, cursor);
    assert_eq!(w.monsters()[2].hp, 3000);
}

/// The spell binds to the monster, not its tile. Saved and uninterrupted
/// movement use reduced speed for the same three turns, then normal speed.
#[test]
fn monster_slow_expires_without_losing_credit() {
    let mut w = world("............", &[("brief_slow", 0)], 8);
    w.spawn_monster(p(8, 2), "walker").unwrap();
    let original = w.clone();
    let applied = w.cast_spell("brief_slow", p(8, 2)).unwrap();
    assert_eq!(applied.hits[0].damage.dealt, 0);
    assert_eq!(w.monsters()[0].position, p(8, 2));
    assert_eq!(w.monsters()[0].spell_effects()[0].seconds, 2);
    let saved = snapshot(&w);
    let mut copy = restore(original.clone(), saved.clone());
    for game in [&mut w, &mut copy] {
        game.advance_time(200).unwrap();
        assert!(game.monsters()[0].spell_effects().is_empty());
        assert_eq!(game.monsters()[0].position, p(7, 2));
        game.advance_time(100).unwrap();
        assert_eq!(game.monsters()[0].position, p(6, 2));
    }
    assert_eq!(snapshot(&w), snapshot(&copy));
    let mut forged = saved;
    forged["zones"][0]["monsters"][0]["spell_effects"][0]["seconds"] = json!(99);
    let mut fresh = original;
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
}

/// Repeated casts strengthen grasp only to the data cap. Its ongoing
/// damage crosses an actual turn boundary, independent of split waits.
#[test]
fn entanglement_ticks_after_saving() {
    let mut w = world("............", &[("druid_veggrasp", 15)], 20);
    w.spawn_monster(p(4, 2), "target").unwrap();
    let original = w.clone();
    for _ in 0..5 {
        assert!(w.cast_spell("druid_veggrasp", p(4, 2)).unwrap().success)
    }
    assert_eq!(w.monsters()[0].spell_effects()[0].intensity, 4);
    let before = w.monsters()[0].hp;
    let mut copy = restore(original, snapshot(&w));
    w.advance_time(100).unwrap();
    copy.advance_time(39).unwrap();
    copy.advance_time(61).unwrap();
    assert!(w.monsters()[0].hp < before);
    assert_eq!(snapshot(&w), snapshot(&copy));
}

/// The haste modifier affects action costs until its last second. Blood
/// magic charges real limb HP and pain without inventing a bleeding wound.
#[test]
fn haste_and_health_cost_are_physical() {
    let mut w = world("............", &[("magus_haste", 15), ("blood", 0)], 20);
    let original = w.clone();
    let cast = w.cast_spell("magus_haste", w.player()).unwrap();
    assert!(cast.success);
    assert_eq!(w.speed(), 250);
    assert_eq!(w.elapsed_cost(100), 40);
    let mut copy = restore(original, snapshot(&w));
    let seconds = w.spell_effects()[0].seconds;
    for game in [&mut w, &mut copy] {
        game.advance_time(seconds * 100).unwrap();
        assert!(game.spell_effects().is_empty());
        assert_eq!(game.speed(), 100);
        let part = game
            .preview_spell("blood", game.player())
            .unwrap()
            .blood_part
            .unwrap();
        let earlier = game.injuries().unwrap().part(part).hp;
        game.cast_spell("blood", game.player()).unwrap();
        assert_eq!(game.injuries().unwrap().part(part).hp, earlier - 9);
        assert_eq!(game.injuries().unwrap().pain(), 3);
        assert_eq!(game.injuries().unwrap().part(part).bleeding, 0);
        assert_ne!(part, BodyPart::Head);
    }
    assert_eq!(snapshot(&w), snapshot(&copy));
}

/// A copy on the next square is out of reach for BN radius-zero spell
/// crafting. Only a successful cast spends the real fifty-charge stack.
#[test]
fn charge_components_are_reserved_only_on_success() {
    let mut w = world("............", &[("pocket_sand", 0)], 8);
    let sand = data().item_kind("material_sand").unwrap();
    w.place_item(p(0, 1), sand, 1).unwrap();
    w.spawn_monster(p(3, 2), "target").unwrap();
    let before = snapshot(&w);
    assert!(w.cast_spell("pocket_sand", p(3, 2)).is_err());
    assert_eq!(snapshot(&w), before);
    let id = w.give_starting_item(sand).unwrap();
    assert_eq!(w.pack_charges(id), Some(50));
    for _ in 0..2 {
        let report = w.cast_spell("pocket_sand", p(3, 2)).unwrap();
        assert!(!report.success);
        assert_eq!(w.pack_charges(id), Some(50));
    }
    let report = w.cast_spell("pocket_sand", p(3, 2)).unwrap();
    assert!(report.success);
    assert!(w.instance(id).is_none());
    assert!(!w.monsters()[0].spell_effects().is_empty());
}
