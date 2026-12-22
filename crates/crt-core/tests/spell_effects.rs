//! Compare the extended rules with the actual Magical Nights book, spell and
//! monster catalogs, including live items and actors after a checkpoint.
use crt_core::{
    BodyPart, Calendar, Catalog, DamageType, FieldKind, InjuryKind, MapSpec, MonsterAttitude,
    Point, Survivor, Wave, World, ZombieStats,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
fn p(x: u16) -> Point {
    Point { x, y: 1 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| spellbook(Catalog::load_for_mission))
}
fn spellbook(load: fn(&Path) -> anyhow::Result<Catalog>) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut d = load(&root.join("json")).unwrap();
    d.enable_implant_rules();
    let magic = root.join("mods/MagicalNights");
    d.load_spells(&magic.join("Spells")).unwrap();
    d.enable_spell_effects(&magic).unwrap();
    for file in ["martial_manuals.json", "spellbooks.json"] {
        d.load_spellbooks(&magic.join("items").join(file)).unwrap();
    }
    d
}
fn blank() -> World<'static> {
    board(".................")
}
fn board(row: &str) -> World<'static> {
    board_of(data(), row)
}
fn board_of(data: &'static Catalog, row: &str) -> World<'static> {
    let spec:MapSpec=serde_json::from_value(json!({"rows":[".................",row,"................."],"fill_ter":"t_floor","terrain":{"#":"t_wall","w":"t_window","~":"t_water_dp"}})).unwrap();
    World::new(spec.build(data).unwrap(), p(1)).unwrap()
}
fn game(spells: &[(&str, u8)]) -> World<'static> {
    setup(blank(), spells)
}
fn setup(mut w: World<'static>, spells: &[(&str, u8)]) -> World<'static> {
    let d = w.map().catalog();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_magic(20, spells).unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World, s: Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(s)?, |_| Ok(blank()))
}
fn resumed(mut w: World<'static>, s: &World) -> World<'static> {
    let value = save(s);
    restore(&mut w, value.clone()).unwrap();
    assert_eq!(save(&w), value);
    w
}

fn dummy(w: &mut World, x: u16, hp: u16) {
    w.spawn_zombie(
        p(x),
        ZombieStats {
            hp,
            speed: 1,
            vision_night: 20,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
}
fn cast(w: &mut World, id: &str, target: Point) -> crt_core::SpellReport {
    for _ in 0..10 {
        let report = w
            .cast_spell(id, target)
            .unwrap_or_else(|e| panic!("{id} at {target:?}: {e}"));
        if report.success {
            return report;
        }
    }
    panic!("{id} never succeeded");
}

/// A real scroll opens the normal study and practice paths. Missing or
/// recursive child spells must keep an otherwise usable lesson unavailable.
#[test]
fn real_scroll_and_broken_chains() {
    let mut w = game(&[]);
    let scroll = w
        .give_starting_item(data().item_kind("spell_scroll_force_push").unwrap())
        .unwrap();
    assert!(w.study_spell(scroll, "force_push").unwrap());
    assert!(w.study_spell(scroll, "force_push").unwrap());
    assert!(w.spell_progress("force_push").unwrap().xp > 0);
    resumed(game(&[]), &w);
    let mut d=Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"SPELL","id":"lost","effect":"target_attack","valid_targets":["hostile"],"min_damage":5,"extra_effects":[{"id":"nonexistent"}]},
        {"type":"SPELL","id":"loop1","effect":"target_attack","valid_targets":["hostile"],"min_damage":5,"extra_effects":[{"id":"loop2"}]},
        {"type":"SPELL","id":"loop2","effect":"target_attack","valid_targets":["hostile"],"min_damage":5,"extra_effects":[{"id":"loop1"}]}
    ]).to_string()).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/MagicalNights");
    d.enable_spell_effects(&root).unwrap();
    for id in ["lost", "loop1", "loop2"] {
        assert!(!d.spell(id).unwrap().supported());
    }
}

/// The storm pays once and hits four times. Its child blasts have a wider
/// radius, clamp to their own level and never score another kill on a corpse.
#[test]
fn blast_and_child_impacts_pay_once() {
    let start = || {
        let mut w = game(&[("fire_storm", 20)]);
        dummy(&mut w, 13, 3000);
        dummy(&mut w, 8, 100);
        w
    };
    let mut w = start();
    let mut copy = resumed(start(), &w);
    let before = w.mana();
    let affected = w.spell_targets("fire_storm", p(13)).unwrap();
    assert_eq!(affected.len(), 2);
    assert!(affected.contains(&p(8)));
    let r = cast(&mut w, "fire_storm", p(13));
    assert_eq!(r, cast(&mut copy, "fire_storm", p(13)));
    assert_eq!(save(&copy), save(&w));
    let hits: Vec<_> = r.hits.iter().filter(|h| h.position == p(13)).collect();
    assert_eq!(hits.len(), 4);
    assert!(hits[0].damage.dealt > hits[1].damage.dealt);
    assert!(hits[1..].iter().all(|h| h.damage.raw == hits[1].damage.raw));
    assert_eq!(r.hits.iter().filter(|h| h.killed).count(), 1);
    assert_eq!(w.kills(), 1);
    assert!(w.mana().abs_diff(before - r.cast.cost) <= 1);
    assert_eq!(w.known_spells().count(), 1);
    resumed(start(), &w);
}

/// Missing environmental rules reject the entire parent action. With an
/// environment, each child can leave acid and an unchanged save can resume.
#[test]
fn storm_fields_require_environment() {
    let mut w = game(&[("acid_storm", 52)]);
    let original = save(&w);
    assert!(w.cast_spell("acid_storm", p(10)).is_err());
    assert_eq!(original, save(&w));
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    let first = w.clone();
    cast(&mut w, "acid_storm", p(10));
    assert!(w.field_at(p(10), FieldKind::Acid) > 0);
    resumed(first, &w);
}

/// Life drain redirects the healing child to the caster, even though the
/// main target is hostile. Both changes survive one checkpoint.
#[test]
fn drain_returns_health_to_the_caster() {
    let mut w = game(&[("blood_suck", 5)]);
    dummy(&mut w, 3, 200);
    let first = w.clone();
    w.injure(BodyPart::ArmL, 20).unwrap();
    let r = cast(&mut w, "blood_suck", p(3));
    assert_eq!(r.hits.len(), 1);
    assert!(r.healed > 0);
    assert!(r.hits[0].damage.dealt > 0);
    resumed(first, &w);
}

/// Channel mana for a long time. The real crystal is permanent, while the
/// follow-up starts at completion and adds exactly sixty seconds of fatigue.
#[test]
fn crystals_have_a_delayed_fatigue_cost() {
    let start = || game(&[("crystallize_mana", 0)]);
    let mut w = start();
    cast(&mut w, "crystallize_mana", p(1));
    assert!(w.elapsed_moves() > 6000);
    let crystal = w
        .instances()
        .find(|it| w.item_id(it.kind) == "crystallized_mana")
        .unwrap();
    assert_eq!(w.pack_charges(crystal.id), Some(1));
    assert!(w.conjuration(crystal.id).is_none());
    assert_eq!(w.spell_effects()[0].seconds, 60);
    assert_eq!(w.spell_effects()[0].spell, "mana_fatigue");
    let mut bad = save(&w);
    bad["magic"]["progression"]["effects"][0]["seconds"] = json!(61);
    assert!(restore(&mut start(), bad).is_err());
    let mut copy = resumed(start(), &w);
    // Isolate the spell cost from the normal five-minute metabolism tick.
    let mut baseline = save(&w);
    baseline["magic"]["progression"]["effects"] = json!([]);
    let mut control = start();
    restore(&mut control, baseline).unwrap();
    control.advance_time(6000).unwrap();
    let original = control.needs().unwrap().fatigue;
    w.advance_time(6000).unwrap();
    copy.advance_time(5900).unwrap();
    assert_eq!(copy.spell_effects()[0].seconds, 1);
    copy.advance_time(100).unwrap();
    assert_eq!(w.needs().unwrap().fatigue, original + 60);
    assert!(w.spell_effects().is_empty());
    assert_eq!(save(&w), save(&copy));
    assert!(w.instance(crystal.id).is_some());
}

/// Enhancement intensity is capped by the source effect. Coagulant weave
/// prevents new wounds for five minutes without erasing prior bites.
#[test]
fn biological_effects_stack_and_expire() {
    let start = || game(&[("bio_grotesque", 15), ("biomancer_coagulant_weave", 15)]);
    let mut w = start();
    let speed = w.speed();
    let per = w.perception();
    for _ in 0..5 {
        cast(&mut w, "bio_grotesque", p(1));
    }
    assert_eq!(w.spell_effects()[0].intensity, 4);
    assert_eq!(w.perception(), per + 4);
    assert_eq!(w.speed(), speed + 20);
    w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    cast(&mut w, "biomancer_coagulant_weave", p(1));
    assert_eq!(w.spell_effects()[1].seconds, 300);
    w.injure_with(BodyPart::ArmL, 16, InjuryKind::Cut).unwrap();
    w.injure_with(BodyPart::ArmL, 1, InjuryKind::Bite).unwrap();
    let h = w.injuries().unwrap();
    assert!(h.part(BodyPart::ArmR).bitten);
    assert!(!h.part(BodyPart::ArmL).bitten);
    assert_eq!(h.part(BodyPart::ArmL).bleeding, 0);
    let mut copy = resumed(start(), &w);
    copy.advance_time(30000).unwrap();
    assert!(!copy.has_spell_effect("bio_weave"));
    assert!(copy.needs().unwrap().thirst > 1);
    copy.injure_with(BodyPart::ArmL, 1, InjuryKind::Bite)
        .unwrap();
    assert!(copy.injuries().unwrap().part(BodyPart::ArmL).bitten);
    resumed(start(), &copy);
}

/// Force push converts the unused distance into collision damage once,
/// while pulling stops before the occupied caster tile.
#[test]
fn force_respects_range_walls_and_occupied_tiles() {
    let start = || {
        let mut w = setup(board("......#.........."), &[("force_push", 15)]);
        dummy(&mut w, 3, 60);
        w
    };
    let mut w = start();
    let r = cast(&mut w, "force_push", p(3));
    assert_eq!(r.hits[0].damage.raw, 80);
    assert_eq!(r.hits[0].position, p(5));
    assert_eq!(w.kills(), 1);
    resumed(start(), &w);
    let mut w = game(&[("force_pull", 10), ("force_push", 0)]);
    dummy(&mut w, 7, 200);
    let before = save(&w);
    assert!(w.cast_spell("force_push", p(7)).is_err());
    assert_eq!(save(&w), before);
    cast(&mut w, "force_pull", p(7));
    assert_eq!(w.monsters()[0].position, p(2));
    assert!(w.preview_spell("force_pull", p(2)).is_err());
}

/// A dash stops before the first occupied tile. A targeted strike exchanges
/// the two actor positions and uses the wielded blade's real attack costs.
#[test]
fn martial_movement_and_weapon_costs() {
    let mut w = game(&[
        ("sprint", 10),
        ("traveling_strike", 10),
        ("iaido", 10),
        ("hornets_stinger", 10),
    ]);
    let weapon = w
        .give_starting_item(data().item_kind("machete").unwrap())
        .unwrap();
    w.wield_starting_item(weapon).unwrap();
    dummy(&mut w, 6, 1000);
    let first = w.clone();
    cast(&mut w, "sprint", p(10));
    assert_eq!(w.player(), p(5));
    let quick = w.preview_spell("iaido", p(6)).unwrap();
    assert_eq!(quick.moves, w.attack_cost() / 2);
    assert_eq!(quick.cost, (f64::from(w.stamina_cost()) * 1.2) as u32);
    let sting = cast(&mut w, "hornets_stinger", p(6));
    assert_eq!(sting.hits[0].damage.kind, DamageType::Stab);
    assert!(sting.hits[0]
        .additional_damage
        .iter()
        .any(|d| d.kind == DamageType::Cut && d.dealt > 0));
    cast(&mut w, "traveling_strike", p(6));
    assert_eq!(w.player(), p(6));
    assert_eq!(w.monsters()[0].position, p(5));
    resumed(first, &w);
}

/// An extended blade has no physical inventory record. Hornet's Stinger
/// adds its 36 cutting damage once, and stops doing so after retraction.
#[test]
fn a_spell_uses_the_projected_implant_attack() {
    let mut w = game(&[("hornets_stinger", 10)]);
    w.enable_surgery(&["bio_power_storage", "bio_blade"], 5000, 20)
        .unwrap();
    w.set_bionic("bio_blade", true).unwrap();
    dummy(&mut w, 2, 1000);
    let hit = cast(&mut w, "hornets_stinger", p(2));
    let extra = &hit.hits[0].additional_damage;
    assert_eq!(extra.len(), 1);
    assert_eq!((extra[0].kind, extra[0].raw), (DamageType::Cut, 36));
    assert!(w.weapon_instance().is_none());
    w.set_bionic("bio_blade", false).unwrap();
    let hit = cast(&mut w, "hornets_stinger", p(2));
    assert!(hit.hits[0].additional_damage.is_empty());
}

/// Only real holograms satisfy transposition's target filter. A permanent
/// hostile summon retains both hostility and its lifetime across loading.
#[test]
fn summons_preserve_allegiance_and_target_identity() {
    let start = || game(&[("mirror_image", 15), ("holographic_transposition", 15)]);
    let mut w = start();
    cast(&mut w, "mirror_image", p(9));
    let target = w.monsters()[0].position;
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
    cast(&mut w, "holographic_transposition", target);
    assert_eq!(w.player(), target);
    resumed(start(), &w);
    let mut w = game(&[
        ("mon_summon_demon_spiderlings", 0),
        ("holographic_transposition", 15),
    ]);
    let first = w.clone();
    cast(&mut w, "mon_summon_demon_spiderlings", p(6));
    assert_eq!(w.monsters().len(), 4);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.attitude(w.player()) == MonsterAttitude::Attack
            && m.summon_until() == Some(u64::MAX)));
    assert!(w
        .preview_spell("holographic_transposition", w.monsters()[0].position)
        .is_err());
    resumed(first, &w);
}

/// Opening a random target preview does not consume any rolls. All four
/// missiles follow the same target and restore with the original RNG state.
#[test]
fn seeker_has_no_free_random_draws() {
    let id = "manatouched_seeker_bolts";
    let mut w = game(&[(id, 18)]);
    assert!(w.preview_spell(id, p(1)).is_err());
    dummy(&mut w, 5, 3000);
    dummy(&mut w, 9, 3000);
    let first = w.clone();
    let mut other = resumed(first.clone(), &w);
    assert_eq!(w.spell_targets(id, p(1)).unwrap(), [p(5), p(9)]);
    for _ in 0..3 {
        w.preview_spell(id, p(1)).unwrap();
    }
    let r = cast(&mut w, id, p(1));
    assert_eq!(r.hits.len(), 5);
    assert!(r.hits.iter().all(|h| h.position == r.cast.target));
    assert_eq!(r, cast(&mut other, id, p(1)));
    assert_eq!(save(&w), save(&other));
    resumed(first, &w);
}

/// Each of the remaining standalone summon scrolls creates the named BN
/// creature, preserves its timer and charges blood when the source says HP.
#[test]
fn five_friendly_summon_scrolls_materialize() {
    for id in [
        "summon_decayed_pouncer",
        "summon_skeleton",
        "summon_zombie",
        "summon_wisps",
        "animated_blade",
    ] {
        let spell = data().spell(id).unwrap();
        let mut w = game(&[(id, spell.level_cap)]);
        let initial = w.clone();
        let report = cast(&mut w, id, p(4));
        let expected = spell.rules.as_ref().unwrap().product.as_deref().unwrap();
        assert_eq!(w.monsters().len(), report.power as usize, "{id}");
        assert!(w
            .monsters()
            .iter()
            .all(|m| m.kind.id() == expected && m.attitude(w.player()) == MonsterAttitude::Friend));
        if let Some(part) = report.cast.blood_part {
            let part = w.injuries().unwrap().part(part);
            assert_eq!(part.max_hp - part.hp, report.cast.cost as u16);
        }
        resumed(initial, &w);
    }
}

/// Cast the remaining manuscript techniques with a real weapon, requiring
/// tangible impact and checkpointable movement for each exchange.
#[test]
fn martial_manuals_use_real_melee_stats() {
    for id in [
        "execution_flurry",
        "sparrows_strike",
        "swift_strike",
        "teleport_strike",
        "treechopping_cut",
        "iaido",
    ] {
        let spell = data().spell(id).unwrap();
        let mut w = game(&[(id, spell.level_cap)]);
        let blade = w
            .give_starting_item(data().item_kind("machete").unwrap())
            .unwrap();
        w.wield_starting_item(blade).unwrap();
        dummy(&mut w, 2, 3000);
        let initial = w.clone();
        let r = cast(&mut w, id, p(2));
        assert_eq!(r.hits.len(), 1, "{id}");
        assert!(r.hits[0].damage.dealt > 0 && r.cast.cost > 0 && r.cast.moves > 0);
        assert_eq!(w.player() == p(2), spell.flags.contains("SWAP_POS"));
        resumed(initial, &w);
    }
}

/// A swimmer kills a boomer on the shore with a strike that trades places. A
/// larva that staggers onto the free square would drown in the trade, so the
/// swimmer stays where they are. Without such a larva they come ashore. Each
/// seed staggers the neighbors in its own way, and every result reloads.
#[test]
fn a_strike_trades_places_only_with_who_can_stand_there() {
    // Only the whole catalog knows what a dead boomer drops.
    static ALL: OnceLock<Catalog> = OnceLock::new();
    let data = ALL.get_or_init(|| spellbook(Catalog::load));
    let shore = |seed| {
        let mut w = board_of(data, ".~...............");
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_lifecycle(seed).unwrap();
        w.enable_death_effects().unwrap();
        setup(w, &[("traveling_strike", 10)])
    };
    let mut landings = [0; 2];
    for seed in 0..16 {
        let mut w = shore(seed);
        let blade = data.item_kind("machete").unwrap();
        let blade = w.give_starting_item(blade).unwrap();
        w.wield_starting_item(blade).unwrap();
        w.spawn_monster(p(3), "mon_boomer").unwrap();
        for x in 2..5 {
            for y in 0..3 {
                if (x, y) != (3, 1) {
                    w.spawn_monster(Point { x, y }, "mon_ant_larva").unwrap();
                }
            }
        }
        let initial = w.clone();
        let mut state = save(&w);
        state["zones"][0]["monsters"][0]["hp"] = json!(1);
        restore(&mut w, state).unwrap();
        let r = cast(&mut w, "traveling_strike", p(3));
        assert!(r.hits[0].killed);
        let taken = w.monsters().iter().any(|m| m.position == p(3));
        assert_eq!(w.player(), if taken { p(1) } else { p(3) }, "{seed}");
        landings[usize::from(taken)] += 1;
        resumed(initial, &w);
    }
    assert!(landings.iter().all(|&n| n > 0), "{landings:?}");
}

/// A combat laser's linked burn temporarily obstructs vision. Its final
/// sub-second level expires immediately and cannot fail after paying power.
#[test]
fn linked_blindness_has_a_finite_lifetime() {
    for level in [0, 15] {
        let mut w = game(&[("overcharge_eyes", level)]);
        w.enable_bionics(&["bio_power_storage_mkII"; 2], 500000)
            .unwrap();
        dummy(&mut w, 5, 2000);
        let initial = w.clone();
        let r = cast(&mut w, "overcharge_eyes", p(5));
        assert_eq!(r.hits.len(), 1);
        assert_eq!(w.bionic_power_j(), 500000 - u64::from(r.cast.cost) * 1000);
        assert_eq!(w.can_see(p(5)), level == 15);
        let mut copy = resumed(initial, &w);
        copy.advance_time(500).unwrap();
        assert!(copy.can_see(p(5)));
        assert!(!copy
            .instances()
            .any(|it| copy.item_id(it.kind) == "overcharge_burn_scar"));
    }
}

/// Spell materials are checked before the first roll. A real poultice
/// consumes the selected ingredients and clears existing food poisoning.
#[test]
fn herbal_cure_consumes_both_ingredients() {
    let mut w = game(&[("adventurers_cure", 15)]);
    assert!(w.preview_spell("adventurers_cure", p(1)).is_err());
    let supply = ["potato", "birchbark"]
        .map(|id| w.give_starting_item(data().item_kind(id).unwrap()).unwrap());
    let initial = w.clone();
    let mut value = save(&w);
    value["needs"]["sickness_seconds"] = json!(18000);
    restore(&mut w, value).unwrap();
    cast(&mut w, "adventurers_cure", p(1));
    assert!(w.has_spell_effect("adventure_cure"));
    assert_eq!(w.needs().unwrap().sickness_seconds, 0);
    assert!(supply.into_iter().all(|id| w.instance(id).is_none()));
    resumed(initial, &w);
}

/// A single mana recovery follows the painful primary effect. Four
/// mana charges share one stack, and both status spells expire normally.
#[test]
fn linked_mana_and_physical_recovery() {
    let known = [
        ("manatouched_crystal", 5),
        ("mana_doping", 10),
        ("biomancer_visceral_backlash", 0),
        ("blademasters_repose", 10),
        ("mana_fatigue", 1),
    ];
    let mut w = game(&known);
    cast(&mut w, "manatouched_crystal", p(1));
    let crystal = w
        .instances()
        .find(|it| w.item_id(it.kind) == "crystallized_mana")
        .unwrap();
    assert_eq!(w.pack_charges(crystal.id), Some(4));
    let old = w.mana();
    let pain = w.injuries().unwrap().pain();
    cast(&mut w, "mana_doping", p(1));
    assert_eq!(w.mana(), (old + 750).min(w.max_mana()));
    assert_eq!(w.injuries().unwrap().pain(), pain + 225);
    cast(&mut w, "biomancer_visceral_backlash", p(1));
    assert!(w.has_spell_effect("biomancer_visceral_side_effects"));
    let mut w = resumed(game(&known), &w);
    w.advance_time(600).unwrap();
    assert!(!w.has_spell_effect("biomancer_visceral_side_effects"));
    cast(&mut w, "mana_fatigue", p(1));
    cast(&mut w, "blademasters_repose", p(1));
    assert!(w.has_spell_effect("blademaster_repose"));
    assert!(!w.has_spell_effect("mana_fatigue"));
    resumed(game(&known), &w);
}

/// An intact window blocks each projectile before the selected tile.
/// Ice and lightning damage cannot go through it on the follow-up hits.
#[test]
fn storm_projectiles_obey_window_geometry() {
    for id in ["lightning_storm", "ice_storm"] {
        let mut w = setup(board("...........w....."), &[(id, 20)]);
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        dummy(&mut w, 10, 3000);
        dummy(&mut w, 12, 3000);
        let initial = w.clone();
        let r = cast(&mut w, id, p(12));
        assert_eq!(r.cast.impact, p(10));
        assert_eq!(r.hits.len(), 4);
        assert!(r.hits.iter().all(|h| h.position == p(10)));
        resumed(initial, &w);
    }
}

/// Real adventurer's cure clears both native poisons and protects a
/// survivor from a new gas dose. Only fresh exposures after it wears
/// off can poison the survivor again, including after a snapshot.
#[test]
fn fungal_adventurer_cure_removes_native_poison_without_reapplying_it() {
    use crt_core::{BnSave, CombatCondition};
    let raw = json!({"turn":43200,"player":{
        "name":"Lin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "magic":{"mana":500,"spellbook":[{"id":"adventurers_cure","xp":80156}]},
        "stamina":8000,"inv":[{"typeid":"potato"},{"typeid":"birchbark"}],
        "effects":{
            "poison":{"12":{"bp":12,"eff_type":"poison","duration":1800,"intensity":1}},
            "badpoison":{"12":{"bp":12,"eff_type":"badpoison","duration":1800,"intensity":1}}
        }
    }});
    let bn = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut w = blank();
    w.seed_combat(42);
    w.import_bn_save(&bn).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    bn.apply_combat_conditions(&mut w).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_environment(bn.calendar(), 29).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    assert_eq!(w.spell_progress("adventurers_cure").unwrap().xp, 80_156);
    let initial = w.clone();
    for id in ["poison", "badpoison"] {
        assert!(w.native_modifier_active(id));
    }
    cast(&mut w, "adventurers_cure", p(1));
    assert!(w.has_spell_effect("adventure_cure"));
    let mut w = resumed(initial.clone(), &w);
    for id in ["poison", "badpoison"] {
        assert!(!w.native_modifier_active(id));
    }
    w.add_field(p(1), FieldKind::FungicidalGas, 1).unwrap();
    w.advance_time(100).unwrap();
    assert!(!w
        .combat_conditions()
        .contains_key(&CombatCondition::Poisoned));
    let mut bad = save(&w);
    bad["environment"]["hazards"]["fungus"]["cleared_poison"] = json!(w.elapsed_moves() / 100 + 1);
    assert!(restore(&mut initial.clone(), bad).is_err());
    assert_eq!(
        w.apply(crt_core::Action::Step(crt_core::Direction::East)),
        crt_core::Outcome::Moved
    );
    while w.has_spell_effect("adventure_cure") {
        w.advance_time(1000).unwrap();
        assert!(w.elapsed_moves() < 200_000);
    }
    let mut w = resumed(initial.clone(), &w);
    for id in ["poison", "badpoison"] {
        assert!(!w.native_modifier_active(id));
    }
    w.add_field(w.player(), FieldKind::FungicidalGas, 1)
        .unwrap();
    // Casting and walking need not end on whole-second boundaries.
    let until_tick = 100 - (w.elapsed_moves() % 100) as u32;
    w.advance_time(until_tick - 1).unwrap();
    assert!(!w
        .combat_conditions()
        .contains_key(&CombatCondition::Poisoned));
    w.advance_time(1).unwrap();
    assert_eq!(w.combat_conditions()[&CombatCondition::Poisoned], 1000);
    resumed(initial, &w);
}
