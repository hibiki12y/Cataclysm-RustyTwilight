//! Real BN and Magical Nights spells using deterministic typed combat.
use crt_core::{
    BodyPart, Calendar, Catalog, DamageType, MapSpec, Point, SpellEnergy, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let mut d=Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
            {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"terrain","id":"window","copy-from":"wall","flags":"TRANSPARENT"},
            {"type":"MONSTER","id":"target","hp":110,"speed":100,"melee_dice":1,"melee_dice_sides":1,"aggression":100,"morale":100,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"fragile","copy-from":"target","hp":10},
            {"type":"GENERIC","id":"scrap","weight":"1 g","volume":"10 ml"},
            {"type":"MONSTER","id":"laden","copy-from":"fragile","death_drops":{"subtype":"collection","items":[{"item":"scrap"}]}},
            {"type":"MONSTER","id":"steel","copy-from":"target","armor_bash":12},
            {"type":"bionic","id":"storage","capacity":"100 kJ"},
            {"type":"SPELL","id":"dice","effect":"target_attack","valid_targets":["hostile"],"damage_type":"bash","min_damage":15,"max_damage":25,"flags":["RANDOM_DAMAGE"],"min_range":4,"max_range":4,"base_casting_time":75,"energy_source":"STAMINA","base_energy_cost":60,"min_pierce":4,"max_pierce":4},
            {"type":"SPELL","id":"noise","effect":"noise","min_damage":90,"max_damage":90,"valid_targets":["ground"],"min_range":6,"max_range":6,"base_casting_time":100},
            {"type":"SPELL","id":"costly","effect":"target_attack","min_damage":-5,"valid_targets":["self"],"base_casting_time":100,"energy_source":"MANA","base_energy_cost":1000}
        ]).to_string()).unwrap();
        d.load_spells(&root().join("mods/MagicalNights/Spells")).unwrap();
        d
    })
}
fn game(row: &str, known: &[(&str, u8)], intelligence: u8) -> World<'static> {
    let d = data();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[row],"fill_ter":"floor","terrain":{"#":"wall","w":"window"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(0)).unwrap();
    w.seed_combat(23);
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w.enable_bionics(&["storage"], 0).unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_magic(intelligence, known).unwrap();
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load the base spell catalog and the optional spell pack, keeping
/// unsupported behavior inspectable but unavailable for actual casting.
#[test]
fn bn_and_magical_nights() {
    let mut d = Catalog::load_for_mission(&root().join("json")).unwrap();
    d.load_spells(&root().join("mods/MagicalNights/Spells"))
        .unwrap();
    assert!(d.spell("AEA_HEAL").unwrap().supported());
    assert!(!d.spell("spawn_debug_monster").unwrap().supported());
    let s = d.spell("magic_missile").unwrap();
    assert!(s.supported());
    assert_eq!((s.power(20), s.range(20), s.level_cap), ((39, 39), 31, 20));
    assert_eq!(d.spell("light_healing").unwrap().power(20), (-28, -28));
    assert!(!d.spell("magus_haste").unwrap().supported());
}

/// Level growth and intelligence scaling apply to both the real preview
/// and actual action. A direct missile bypasses an intervening creature.
#[test]
fn scaled_magic_missile() {
    let mut w = game("........", &[("magic_missile", 2)], 10);
    w.spawn_monster(p(2), "target").unwrap();
    w.spawn_monster(p(5), "target").unwrap();
    let preview = w.preview_spell("magic_missile", p(5)).unwrap();
    assert_eq!(
        (preview.cost, preview.moves, preview.power, preview.impact),
        (72, 80, (16, 16), p(5))
    );
    let hit = w.cast_spell("magic_missile", p(5)).unwrap();
    assert_eq!(hit.cast, preview);
    assert_eq!(hit.hits[0].damage.kind, DamageType::True);
    assert_eq!(
        (w.mana(), w.max_mana(), w.elapsed_moves()),
        (1128, 1200, 80)
    );
    assert_eq!((w.monsters()[0].hp, w.monsters()[1].hp), (110, 94));
}

/// The first creature intercepts a blast. Two deaths shift the remaining
/// target into their old index, and a wall shields the creature beyond it.
#[test]
fn blast_interception_and_multi_kill() {
    let mut w = game(".......#..", &[("magus_mana_blast", 2)], 8);
    for (x, id) in [(4, "fragile"), (5, "fragile"), (6, "target"), (8, "target")] {
        w.spawn_monster(p(x), id).unwrap();
    }
    let report = w.cast_spell("magus_mana_blast", p(6)).unwrap();
    assert_eq!((report.cast.impact, report.cast.radius), (p(4), 4));
    assert_eq!(
        (report.hits.len(), w.corpses().count(), w.kills()),
        (3, 2, 2)
    );
    assert_eq!((w.monsters()[0].hp, w.monsters()[1].hp), (77, 110));
    assert_eq!(w.damage_dealt(), 53);
}

/// A transparent barrier permits targeting but still intercepts a shot.
/// A solid wall, wrong target, unknown spell or insufficient energy is free.
#[test]
fn blocked_sight_and_energy_rejections() {
    let mut w = game("..w..#..", &[("magus_mana_bolt", 0), ("costly", 0)], 8);
    w.spawn_monster(p(4), "target").unwrap();
    w.spawn_monster(p(6), "target").unwrap();
    let hit = w.cast_spell("magus_mana_bolt", p(4)).unwrap();
    assert_eq!(hit.cast.impact, p(2));
    assert!(hit.hits.is_empty());
    let before = save(&w);
    for (id, target) in [
        ("costly", p(0)),
        ("magus_mana_bolt", p(6)),
        ("magus_mana_bolt", p(1)),
        ("magus_mana_bolt", p(0)),
        ("unknown", p(1)),
    ] {
        assert!(w.cast_spell(id, target).is_err());
        assert_eq!(save(&w), before);
    }
}

/// The healing spell restores injured parts, caps at their maxima and
/// recharges mana at the configured rate across an interrupted save.
#[test]
fn healing_and_fractional_regeneration() {
    let start = || game("....", &[("light_healing", 0)], 8);
    let mut w = start();
    w.injure(BodyPart::Torso, 9).unwrap();
    w.injure(BodyPart::LegL, 4).unwrap();
    let hit = w.cast_spell("light_healing", p(0)).unwrap();
    assert_eq!((hit.power, hit.healed, w.mana()), (-8, 12, 0));
    let torso = w.injuries().unwrap().part(BodyPart::Torso);
    assert_eq!(torso.hp, torso.max_hp - 1);
    let mut copy = start();
    copy.restore_snapshot(
        &serde_json::from_value(save(&w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    w.advance_time(2_880_000).unwrap();
    copy.advance_time(123_456).unwrap();
    copy.advance_time(2_756_544).unwrap();
    assert_eq!(w.mana(), 1000);
    assert_eq!(save(&copy), save(&w));
}

/// Convert mana to the actual bionic reserve, capped in joules, then
/// power a real ranged technomancer spell with a cost expressed in kJ.
#[test]
fn mana_can_power_implanted_devices() {
    let mut w = game("....", &[("recover_bionic_power", 0), ("taze", 0)], 8);
    w.spawn_monster(p(2), "target").unwrap();
    assert!(w.cast_spell("taze", p(2)).is_err());
    w.cast_spell("recover_bionic_power", p(0)).unwrap();
    assert_eq!((w.bionic_power_j(), w.mana()), (100_000, 750));
    let zap = w.cast_spell("taze", p(2)).unwrap();
    assert_eq!(
        (zap.cast.energy, zap.cast.cost, zap.hits[0].damage.dealt),
        (SpellEnergy::Bionic, 50, 17)
    );
    assert_eq!(w.bionic_power_j(), 50_000);
}

/// Preview must never draw random damage. Resume an action with real armor
/// penetration, stamina use and a localized audible noise.
#[test]
fn random_damage_and_sound_resume() {
    let start = || {
        let mut w = game(".......", &[("dice", 0), ("noise", 0)], 8);
        w.spawn_monster(p(4), "steel").unwrap();
        w
    };
    let mut w = start();
    let before = save(&w);
    for _ in 0..8 {
        w.preview_spell("dice", p(4)).unwrap();
    }
    assert_eq!(before, save(&w));
    let hit = w.cast_spell("dice", p(4)).unwrap();
    assert_eq!(hit.hits[0].damage.blocked, 8);
    assert_eq!(w.survivor().unwrap().stamina, w.stamina_max() - 60);
    let mut other = start();
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        w.cast_spell("dice", p(4)).unwrap(),
        other.cast_spell("dice", p(4)).unwrap()
    );
    assert_eq!(save(&w), save(&other));
    w.cast_spell("noise", p(5)).unwrap();
    assert!(w.sound_at(p(5)) > w.sound_at(p(0)));
}

/// Reject forged spell levels, excess mana and overflow of the remaining
/// fractional recharge, leaving an untouched recipient after each failure.
#[test]
fn validate_spellbook_before_restoring() {
    let start = || game("....", &[("magic_missile", 1)], 8);
    let original = save(&start());
    for (field, value) in [
        ("known", json!({"magic_missile":5})),
        ("intelligence", json!(19)),
        ("mana", json!(1001)),
        ("remainder", json!(28800)),
    ] {
        let mut changed = original.clone();
        changed["magic"][field] = value;
        let mut w = start();
        assert!(w
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(save(&w), original);
    }
}

/// Refusing an overflowing second loot drop must undo the earlier death,
/// corpse, mana charge, elapsed time and random draws of the whole blast.
#[test]
fn failed_area_loot_rolls_back_all_targets() {
    let mut w = game("........", &[("magus_mana_blast", 0)], 8);
    w.spawn_monster(p(3), "fragile").unwrap();
    w.spawn_monster(p(4), "laden").unwrap();
    w.place_item(p(6), data().item_kind("scrap").unwrap(), u16::MAX)
        .unwrap();
    let before = save(&w);
    assert!(w.cast_spell("magus_mana_blast", p(3)).is_err());
    assert_eq!(save(&w), before);
    assert_eq!(
        (w.kills(), w.corpses().count(), w.monsters().len()),
        (0, 0, 2)
    );
}

/// Blast propagation uses the same opaque vehicle panels as line of
/// sight. A target behind the panel stays unharmed on an open road.
#[test]
fn vehicle_panels_block_area_damage() {
    use crt_core::{vehicles::VehicleCatalog, Direction};
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"panel","item":"frame","durability":40,"flags":["OPAQUE"]},
            {"type":"vehicle","id":"cart","parts":[{"x":0,"y":0,"part":"panel"}]}
        ])
        .to_string(),
    )
    .unwrap();
    let mut w = game(".........", &[("magus_mana_blast", 2)], 8);
    w.enable_vehicles(&cars, Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.spawn_vehicle("cart", p(5), Direction::East, 0).unwrap();
    w.spawn_monster(p(4), "fragile").unwrap();
    w.spawn_monster(p(6), "target").unwrap();
    assert!(!w.can_see(p(6)));
    let report = w.cast_spell("magus_mana_blast", p(4)).unwrap();
    assert_eq!(report.hits.len(), 1);
    assert_eq!(w.kills(), 1);
    assert_eq!(w.monsters()[0].hp, 110);
}
