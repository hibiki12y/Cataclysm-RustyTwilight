//! The spell rules of wave 1, measured in BN by
//! `tests/rusty_twilight/sm_spell_rules_test.cpp`. Numbers in a comment
//! without another source come from that test.
use crt_core::{
    Calendar, Catalog, CombatCondition, DamageType, FieldKind, MapSpec, Monster, MonsterAttitude,
    Point, Rite, RiteMutation, SpellEffect, SpellReport, Survivor, Wave, World, ZombieStats,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

/// The spells of BN with a level cap of 0 that cost nothing and never fail.
/// The other fields change only where the list says so.
fn trials() -> Vec<Value> {
    let far = json!({"min_range": 20, "max_range": 20});
    let far_with = |more: Value| {
        let mut row = far.clone();
        row.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        row
    };
    let shock = "spell_trap_tripwire_shock";
    let acid = "spell_trap_tripwire_acid";
    let plain = |id| (id, id, json!({}));
    let mut rows = vec![
        ("far_shaman", "spell_shaman_base", far.clone()),
        ("far_shock", shock, far.clone()),
        ("near_shock", shock, json!({})),
        ("far_acid", acid, far.clone()),
        (
            "dry_acid",
            acid,
            far_with(json!({"field_id": null, "min_damage": 0, "max_damage": 0})),
        ),
        (
            "long_acid",
            acid,
            far_with(json!({"field_id": null, "min_duration": 9000, "max_duration": 9000})),
        ),
        ("graze", shock, far_with(json!({"min_accuracy": 10}))),
        ("wide", shock, far_with(json!({"min_accuracy": 0}))),
        (
            "call_dog",
            "summon_zombie",
            json!({"effect_str": "mon_dog", "min_range": 20, "max_range": 20, "min_aoe": 0, "max_aoe": 0}),
        ),
        ("bless", "bless", json!({"min_aoe": 3, "max_aoe": 3})),
        // A list of three draws whose bolt looks for its own target.
        (
            "squall",
            "AEA_STORM",
            json!({"min_damage": 3, "max_damage": 3}),
        ),
        // Broken effects. The game must still load.
        (
            "bad_gate",
            "translocate_self",
            json!({"valid_targets": ["hostile"]}),
        ),
        ("bad_event", "AEA_DIM", json!({"effect_str": "eclipse"})),
        (
            "bad_blast",
            "AEA_FIREBALL",
            json!({"min_damage": 0, "max_damage": 0}),
        ),
        (
            "bad_moves",
            "AEA_PARALYZE",
            json!({"min_damage": 0, "max_damage": 0}),
        ),
        ("bad_map", "AEA_MAP", json!({"min_aoe": 0, "max_aoe": 0})),
        ("bad_mood", "AEA_FUN", json!({"effect_str": ""})),
        (
            "bad_change",
            "AEA_MUTATE",
            json!({"effect_str": "MUTCAT_NOWHERE"}),
        ),
        (
            "bad_trait",
            "AEA_MUTATE",
            json!({"effect_str": "NOTHING", "flags": ["MUTATE_TRAIT"]}),
        ),
        (
            "bad_chance",
            "AEA_MUTATE",
            json!({"min_damage": 0, "max_damage": 0}),
        ),
        (
            "bad_charm",
            "AEA_ENTRANCE",
            json!({"min_duration": 0, "max_duration": 0}),
        ),
        (
            "bad_bash",
            "AEA_PULSE_bash_terrain",
            json!({"min_damage": -5, "max_damage": -5}),
        ),
        (
            "bad_disk",
            "summon_floating_disk",
            json!({"effect_str": "floating disk"}),
        ),
        ("bad_aim", shock, json!({"min_accuracy": 101})),
        (
            "bad_list",
            "spell_shaman_base",
            json!({"extra_effects": [{"id": "nowhere"}]}),
        ),
        // Good forms that no spell of the game uses.
        (
            "one_trait",
            "AEA_MUTATE",
            json!({"effect_str": "GOURMAND", "flags": ["MUTATE_TRAIT"]}),
        ),
        (
            "past_threshold",
            "AEA_MUTATE",
            json!({"effect_str": "FELINE", "flags": ["MUTATE_THRESH"]}),
        ),
    ];
    rows.extend(
        [
            "druid_veggrasp",
            "druid_rootstrike",
            "gravity_well",
            "jolt",
            "acid_bomb",
            "cone_cold",
            "lightning_bolt",
            "druidic_healing",
            "light_healing",
        ]
        .map(plain),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut source = std::collections::BTreeMap::new();
    for dir in ["json", "mods/MagicalNights/Spells"] {
        for file in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = file.unwrap().path();
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !text.contains("\"SPELL\"") {
                continue;
            }
            let list: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
            for row in list.into_iter().filter(|r| r["type"] == "SPELL") {
                source.insert(row["id"].as_str().unwrap().to_owned(), row);
            }
        }
    }
    rows.into_iter()
        .map(|(id, from, changes)| {
            let mut row = source.get(from).unwrap_or_else(|| panic!("{from}")).clone();
            let map = row.as_object_mut().unwrap();
            for key in [
                "energy_source",
                "base_energy_cost",
                "final_energy_cost",
                "energy_increment",
            ] {
                map.remove(key);
            }
            map.extend(changes.as_object().unwrap().clone());
            map.insert("id".into(), json!(id));
            map.insert("max_level".into(), json!(0));
            map.insert("base_casting_time".into(), json!(1));
            map.remove("final_casting_time");
            map.remove("casting_time_increment");
            let flags = map.entry("flags").or_insert(json!([]));
            flags.as_array_mut().unwrap().push(json!("NO_FAIL"));
            map.retain(|_, value| !value.is_null());
            row
        })
        .collect()
}

fn load(trial: Option<&[Value]>) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut d = Catalog::load_for_mission(&root.join("json")).unwrap();
    d.enable_implant_rules();
    let magic = root.join("mods/MagicalNights");
    d.load_spells(&magic.join("Spells")).unwrap();
    if let Some(rows) = trial {
        // Tests run in processes of their own, so each needs its own folder.
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("spell_rules_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("spells.json"), serde_json::to_vec(rows).unwrap()).unwrap();
        d.load_spells(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
    d.enable_spell_effects(&magic).unwrap();
    d
}
/// The unchanged spells of the game.
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| load(None))
}
fn bench() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| load(Some(&trials())))
}

/// The caster stands in the middle of a room. Other places are offsets.
const HOME: i32 = 12;
fn at(x: i32, y: i32) -> Point {
    Point {
        x: (HOME + x) as u16,
        y: (HOME + y) as u16,
    }
}
fn offsets(cells: impl IntoIterator<Item = Point>) -> BTreeSet<(i32, i32)> {
    cells
        .into_iter()
        .map(|p| (i32::from(p.x) - HOME, i32::from(p.y) - HOME))
        .collect()
}

struct Trial {
    data: &'static Catalog,
    wave: Option<&'static str>,
    seed: u64,
    /// BN's measurements use an intelligence of 8, which adds nothing.
    intelligence: u8,
    walls: Vec<(i32, i32)>,
}
impl Default for Trial {
    fn default() -> Self {
        Self {
            data: bench(),
            wave: Some("0.208.0"),
            seed: 42,
            intelligence: 8,
            walls: vec![],
        }
    }
}
impl Trial {
    fn game(&self, spells: &[&str]) -> World<'static> {
        self.learn(spells).unwrap()
    }
    /// Only the last step, the choice of the first spells, can fail.
    fn learn(&self, spells: &[&str]) -> anyhow::Result<World<'static>> {
        let size = 2 * HOME + 1;
        let rows: Vec<String> = (0..size)
            .map(|y| {
                (0..size)
                    .map(|x| {
                        if self.walls.contains(&(x - HOME, y - HOME)) {
                            '|'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_floor", "terrain": {"|": "t_wall_glass"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(self.data).unwrap(), at(0, 0)).unwrap();
        if let Some(version) = self.wave {
            w.enable_wave(Wave::of_release(version).unwrap()).unwrap();
        }
        w.seed_combat(self.seed);
        w.set_survivor(Survivor::new(self.data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        let known: Vec<_> = spells.iter().map(|&id| (id, 0)).collect();
        w.enable_magic(self.intelligence, &known)?;
        Ok(w)
    }
}
/// A spell outside the list of a campaign cannot be one of its first spells.
fn refused(trial: &Trial, id: &str) {
    let error = trial.learn(&[id]).err().unwrap_or_else(|| panic!("{id}"));
    assert!(error.to_string().starts_with("unsupported"), "{error}");
}
fn game(spells: &[&str]) -> World<'static> {
    Trial::default().game(spells)
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
/// Every trial has one map, so a save finds it again in a fresh game.
fn restore(w: &mut World<'static>, s: Value) -> anyhow::Result<()> {
    let first = w.clone();
    w.restore_snapshot(&serde_json::from_value(s)?, |_| Ok(first.clone()))
}
fn resumed(mut w: World<'static>, s: &World) -> World<'static> {
    let value = save(s);
    restore(&mut w, value.clone()).unwrap();
    assert_eq!(save(&w), value);
    w
}
fn dummy(w: &mut World, p: Point, hp: u16) {
    w.spawn_zombie(
        p,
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
fn cast(w: &mut World, id: &str, target: Point) -> SpellReport {
    let report = w
        .cast_spell(id, target)
        .unwrap_or_else(|e| panic!("{id} at {target:?}: {e:#}"));
    assert!(report.success, "{id}");
    report
}
fn monster<'a>(w: &'a World<'static>, p: Point) -> &'a Monster<'static> {
    w.monsters().iter().find(|m| m.position == p).unwrap()
}
fn fields(w: &World, kind: FieldKind) -> BTreeSet<(i32, i32, u8)> {
    let all = (-HOME..=HOME).flat_map(|x| (-HOME..=HOME).map(move |y| (x, y)));
    all.filter_map(|(x, y)| {
        let strength = w.field_at(at(x, y), kind);
        (strength > 0).then_some((x, y, strength))
    })
    .collect()
}

/// The twelve effects of later waves are read with their subject. The
/// definition of the older waves stays unplayable.
#[test]
fn twelve_effects_are_read_with_their_subject() {
    let flash = |spares_caster| Rite::Flashbang { spares_caster };
    for (id, rite) in [
        ("translocate_self", Rite::Translocate),
        ("translocation_caster_spell", Rite::Translocate),
        ("AEA_LIGHT", Rite::Event("artifact_light".into())),
        ("AEA_DIM", Rite::Event("dim".into())),
        ("AEA_FIREBALL", Rite::Explosion),
        ("AEA_MAP", Rite::Map),
        ("AEA_PULSE_bash_terrain", Rite::Bash),
        ("earthshaper_pillar_side_effect", Rite::Bash),
        (
            "summon_floating_disk",
            Rite::Vehicle("floating_disk".into()),
        ),
    ] {
        assert_eq!(data().spell_rite(id), Some(&rite), "{id}");
        assert_eq!(rite.since(), Some(crt_core::gates::SM_SPELL_WORLD), "{id}");
        assert_eq!(data().spell_fault(id), None);
        assert!(!data().spell(id).unwrap().supported(), "{id}");
    }
    for (id, rite) in [
        ("AEA_VOMIT", Rite::Vomit),
        ("AEA_FLASH", flash(false)),
        ("stormshaper_ionization_thunderclap", flash(false)),
        ("AEA_PARALYZE", Rite::Moves),
        ("feral_pa_boss_time_dilation", Rite::Moves),
        ("AEA_FUN", Rite::Morale("morale_feeling_good".into())),
        ("AEA_SCREAM_morale", Rite::Morale("morale_scream".into())),
        ("AEA_MUTATE", Rite::Mutate(RiteMutation::Random)),
        ("AEA_ENTRANCE", Rite::Charm),
    ] {
        assert_eq!(data().spell_rite(id), Some(&rite), "{id}");
        assert_eq!(rite.since(), Some(crt_core::gates::SM_SPELL_BODY), "{id}");
        assert_eq!(data().spell_fault(id), None);
    }
    assert_eq!(data().spell_rite("acid_bomb"), None);
    let category = |id: &str, threshold| RiteMutation::Category {
        id: id.into(),
        threshold,
    };
    for (id, change) in [
        ("one_trait", RiteMutation::Trait("GOURMAND".into())),
        ("past_threshold", category("FELINE", true)),
    ] {
        assert_eq!(bench().spell_rite(id), Some(&Rite::Mutate(change)));
    }
}

/// A broken effect must not stop the game from loading. The spell keeps a
/// reason instead, and it is never offered.
#[test]
fn broken_definitions_name_their_fault() {
    let w = game(&[]);
    for (id, reason) in [
        ("bad_gate", "only the caster"),
        ("bad_event", "unknown event"),
        ("bad_blast", "needs power"),
        ("bad_moves", "no moves"),
        ("bad_map", "needs a radius"),
        ("bad_mood", "name one id"),
        ("bad_change", "unknown mutation category"),
        ("bad_trait", "unknown mutation"),
        ("bad_chance", "1 to 10000"),
        ("bad_charm", "needs a duration"),
        ("bad_bash", "needs power"),
        ("bad_disk", "name one id"),
        ("bad_aim", "percentage"),
        ("bad_list", "nowhere"),
    ] {
        let fault = bench().spell_fault(id).unwrap_or_else(|| panic!("{id}"));
        assert!(fault.contains(reason), "{id}: {fault}");
        assert_eq!(bench().spell_rite(id), None, "{id}");
        assert!(w.playable_spells().all(|s| s.id != id), "{id}");
    }
}

/// An earlier campaign keeps its 180 spells. Wave 1 adds the four whose
/// rules are complete, and a spell with another unknown effect stays out.
#[test]
fn the_roster_grows_only_in_the_new_wave() {
    let roster = |wave| {
        let trial = Trial {
            data: data(),
            wave,
            ..Trial::default()
        };
        let w = trial.game(&[]);
        let ids: BTreeSet<_> = w.playable_spells().map(|s| s.id.clone()).collect();
        assert_eq!(ids.len(), w.playable_spells().count());
        (trial, ids)
    };
    assert_eq!(data().spells().filter(|s| s.supported()).count(), 180);
    let (old, before) = roster(None);
    assert_eq!(before.len(), 180);
    assert_eq!(roster(Some("0.207.0")).1, before);
    let (new, after) = roster(Some("0.208.0"));
    let added = [
        "AEA_STORM",
        "spell_shaman_base",
        "spell_trap_tripwire_acid",
        "spell_trap_tripwire_shock",
    ];
    for id in added {
        assert_eq!(data().spell_fault(id), None, "{id}");
        refused(&old, id);
        new.game(&[id]);
    }
    assert!(before.is_subset(&after));
    assert!(after.difference(&before).eq(added.iter()));
    assert_eq!(after.len(), 184);
    for id in [
        "AEA_STORM_bolt",
        "spell_summon_crocodile",
        "AEA_BUGS",
        "spell_trap_tripwire_incendiary",
        "spell_trap_snare_spear",
        "spell_trap_emp",
    ] {
        assert!(!after.contains(id), "{id}");
        refused(&new, id);
    }
}

/// BN reads a damage per turn and a penetration for spells, but no rule
/// applies them. A zombie loses 8 health to the vines and nothing later. An
/// earlier campaign keeps the damage it always had.
#[test]
fn vines_hold_without_hurting_every_turn() {
    let run = |wave| {
        let trial = Trial {
            wave,
            ..Trial::default()
        };
        let start = || {
            let mut w = trial.game(&["druid_veggrasp"]);
            dummy(&mut w, at(3, 0), 80);
            w
        };
        let mut w = start();
        let dealt = cast(&mut w, "druid_veggrasp", at(3, 0)).hits[0]
            .damage
            .dealt;
        w.advance_time(500).unwrap();
        let mut copy = resumed(start(), &w);
        for w in [&mut w, &mut copy] {
            w.advance_time(500).unwrap();
        }
        assert_eq!(save(&w), save(&copy));
        let m = &w.monsters()[0];
        assert_eq!(m.spell_effects()[0].spell, "druid_veggrasp");
        assert!((74..=76).contains(&m.spell_effects()[0].seconds));
        (dealt, 80 - m.hp)
    };
    let (dealt, lost) = run(Some("0.208.0"));
    assert!((7..=8).contains(&dealt), "{dealt}");
    assert_eq!(lost, dealt);
    for wave in [None, Some("0.207.0")] {
        let (dealt, lost) = run(wave);
        assert_eq!(dealt, 8);
        assert_eq!(lost, 8 + 10);
    }
}

/// Glass stops all three shapes. Each one reaches the glass and leaves its
/// field there, but nothing behind it and not on the caster.
#[test]
fn shapes_end_at_the_wall() {
    let trial = Trial {
        walls: (-2..=2).map(|y| (3, y)).collect(),
        ..Trial::default()
    };
    let block = |x: std::ops::RangeInclusive<i32>, y: std::ops::RangeInclusive<i32>| {
        x.flat_map(move |x| y.clone().map(move |y| (x, y)))
    };
    let blast = block(1..=3, -2..=2).chain([(0, -1), (0, 1)]).collect();
    let cone = block(2..=3, -1..=1).chain([(1, 0)]).collect();
    let line = block(1..=3, 0..=1).chain([(0, 1)]).collect();
    for (id, kind, strength, expected) in [
        ("acid_bomb", FieldKind::Acid, 1, blast),
        ("cone_cold", FieldKind::ColdAir, 2, cone),
        ("lightning_bolt", FieldKind::Electricity, 1, line),
    ] {
        let expected: BTreeSet<(i32, i32)> = expected;
        let start = || trial.game(&[id]);
        let mut w = start();
        // Nobody behind the glass is hit, even next to the target.
        dummy(&mut w, at(5, 0), 3000);
        assert!(w.spell_targets(id, at(5, 0)).unwrap().is_empty());
        assert!(cast(&mut w, id, at(5, 0)).hits.is_empty());
        let found = fields(&w, kind);
        assert!(found.iter().all(|&(_, _, n)| n == strength), "{id}");
        let found: BTreeSet<_> = found.into_iter().map(|(x, y, _)| (x, y)).collect();
        assert_eq!(found, expected, "{id}");
    }
}

/// `ally` decides about friends, `hostile` about everyone else and `self`
/// about the caster, whatever stands on the ground below them.
#[test]
fn a_spell_accepts_only_its_own_targets() {
    let ids = ["call_dog", "druid_veggrasp", "gravity_well", "jolt"];
    let start = || {
        let mut w = game(&ids);
        cast(&mut w, "call_dog", at(2, 0));
        dummy(&mut w, at(3, 0), 80);
        let friend = monster(&w, at(2, 0)).attitude(w.player());
        assert_eq!(friend, MonsterAttitude::Friend);
        w
    };
    let dog = at(2, 0);
    let zombie = at(3, 0);
    for (id, friends, caster) in [
        ("druid_veggrasp", vec![], false),
        ("gravity_well", vec![dog], true),
        ("jolt", vec![dog], false),
    ] {
        let mut w = start();
        let reach = w.spell_reach(id, zombie).unwrap();
        assert_eq!(reach.foes, [zombie], "{id}");
        assert_eq!(reach.friends, friends, "{id}");
        assert_eq!(reach.caster, caster, "{id}");
        assert_eq!(w.spell_targets(id, zombie).unwrap(), [zombie]);
        let r = cast(&mut w, id, zombie);
        let struck = offsets(r.hits.iter().map(|h| h.position));
        assert_eq!(struck, offsets(friends.into_iter().chain([zombie])), "{id}");
        assert_eq!(r.self_damage > 0, caster, "{id}");
    }
    let mut w = start();
    // The square of a friend is not ground, and vines need an enemy there.
    assert!(w.cast_spell("druid_veggrasp", dog).is_err());
    assert!(w.cast_spell("gravity_well", dog).unwrap().success);
    // An earlier campaign cannot aim there, but it hits friends as before.
    let old = Trial {
        wave: None,
        ..Trial::default()
    };
    let mut w = old.game(&ids);
    cast(&mut w, "call_dog", dog);
    dummy(&mut w, zombie, 80);
    assert!(w
        .spell_reach("gravity_well", zombie)
        .unwrap()
        .friends
        .is_empty());
    assert_eq!(cast(&mut w, "gravity_well", zombie).hits.len(), 2);
}

/// A friendly survivor counts as an ally. The well pulls the camper in, and
/// the vines grow around the same person.
#[test]
fn a_survivor_is_an_ally() {
    let community = data().community_catalog().unwrap();
    let start = || {
        let mut w = game(&["gravity_well", "druid_veggrasp", "light_healing"]);
        w.enable_community(community).unwrap();
        w.spawn_npc("survivor_camper", at(5, 0)).unwrap();
        dummy(&mut w, at(6, 0), 3000);
        w
    };
    let mut w = start();
    let full = w.npc(1).unwrap().hp;
    cast(&mut w, "druid_veggrasp", at(6, 0));
    assert_eq!(w.npc(1).unwrap().hp, full);
    let r = cast(&mut w, "gravity_well", at(6, 0));
    let hurt = full - w.npc(1).unwrap().hp;
    assert!((12..=15).contains(&hurt), "{hurt}");
    assert_eq!(r.hits.len(), 2);
    let mut copy = resumed(start(), &w);
    for w in [&mut w, &mut copy] {
        assert_eq!(cast(w, "light_healing", at(5, 0)).healed, 8);
    }
    assert_eq!(save(&w), save(&copy));
}

/// Healing and blessing reach pets. The mending of BN stops at the full
/// health of a creature, and only `self` lets the caster share it.
#[test]
fn pets_are_healed_and_blessed() {
    let ids = [
        "call_dog",
        "gravity_well",
        "light_healing",
        "druidic_healing",
        "bless",
    ];
    let start = || game(&ids);
    let mut w = start();
    let dog = at(2, 0);
    cast(&mut w, "call_dog", dog);
    let full = monster(&w, dog).hp;
    cast(&mut w, "gravity_well", dog);
    let hurt = full - monster(&w, dog).hp;
    assert!((12..=15).contains(&hurt), "{hurt}");
    assert_eq!(cast(&mut w, "druidic_healing", dog).healed, 4);
    assert!(w.cast_spell("druidic_healing", w.player()).is_err());
    assert_eq!(cast(&mut w, "light_healing", dog).healed, 8);
    assert_eq!(cast(&mut w, "light_healing", dog).healed, hurt - 12);
    assert_eq!(monster(&w, dog).hp, full);
    let r = cast(&mut w, "bless", dog);
    assert!(r.hits.is_empty());
    assert_eq!(monster(&w, dog).spell_effects()[0].spell, "bless");
    assert_eq!(w.spell_effects()[0].spell, "bless");
    resumed(start(), &w);
    // A foe is not an ally.
    dummy(&mut w, at(5, 0), 100);
    assert!(w.cast_spell("light_healing", at(5, 0)).is_err());
}

/// 100 casts of the shock trap at its accuracy of 100% all hit for 22 to 44
/// and stun. At 10% each hit is a graze, whose random share counts before
/// the armor, and at 0% the spell always misses but still stuns.
#[test]
fn accuracy_decides_the_hit() {
    let mut spread = BTreeSet::new();
    for seed in 0..100 {
        let trial = Trial {
            seed,
            ..Trial::default()
        };
        for id in ["far_shock", "graze", "wide"] {
            let mut w = trial.game(&[id]);
            dummy(&mut w, at(4, 0), 1000);
            let r = cast(&mut w, id, at(4, 0));
            if id == "wide" {
                assert!(r.hits.is_empty());
                assert_eq!(w.monsters()[0].hp, 1000);
            } else {
                let hit = &r.hits[0].damage;
                assert_eq!(hit.kind, DamageType::Electric);
                assert!((22..=44).contains(&hit.dealt), "{id}: {hit:?}");
                assert!((25..=40).contains(&hit.raw), "{id}: {hit:?}");
                assert!(hit.dealt as f64 <= f64::from(hit.raw) * 1.1);
                spread.insert(hit.dealt);
            }
            let effect = &w.monsters()[0].spell_effects()[0];
            assert!((2..=9).contains(&effect.seconds), "{effect:?}");
        }
    }
    assert!(spread.len() > 12, "{spread:?}");
    let spell = |id| game(&[id]).known_spells().next().unwrap().0.accuracy(0);
    assert_eq!(spell("far_shock"), Some(100));
    assert_eq!(spell("graze"), Some(10));
    assert_eq!(spell("jolt"), None);
}

/// The trap spell also works on its caster, who is dazed like in BN.
#[test]
fn the_shock_reaches_its_caster() {
    let start = || game(&["near_shock"]);
    let mut w = start();
    let r = cast(&mut w, "near_shock", at(0, 0));
    assert!((22..=44).contains(&r.self_damage), "{}", r.self_damage);
    let dazed = w.combat_conditions()[&CombatCondition::Dazed];
    assert!(dazed > 0);
    resumed(start(), &w);
}

/// A page that shows a status needs the time that a cast can roll and what is
/// left of it. The caster keeps a stun with the other conditions of combat,
/// and a monster with its spells, so cast at each and ask for both.
#[test]
fn a_status_tells_its_time() {
    let spell = |w: &World<'static>, id| w.playable_spells().find(|s| s.id == id).unwrap();
    let start = || {
        let mut w = game(&["near_shock", "far_shock", "druid_veggrasp", "far_acid"]);
        dummy(&mut w, at(3, 0), 1000);
        w
    };
    let mut w = start();
    let shock = spell(&w, "near_shock");
    let far = spell(&w, "far_shock");
    assert_eq!(shock.seconds(0), 3..=9);
    let vines = spell(&w, "druid_veggrasp");
    let fixed = vines.rules.as_ref().unwrap().duration(0);
    assert_eq!(vines.seconds(0), fixed..=fixed);
    assert_eq!(w.spell_time_left(shock, at(0, 0)), Some(0));
    assert_eq!(w.spell_time_left(far, at(3, 0)), Some(0));

    cast(&mut w, "near_shock", at(0, 0));
    let moves = w.combat_conditions()[&CombatCondition::Dazed];
    let left = w.spell_time_left(shock, at(0, 0));
    assert_eq!(left, Some(moves.div_ceil(100) as u32));
    // The stun of the caster is not the one of the monster.
    assert_eq!(w.spell_time_left(far, at(3, 0)), Some(0));
    assert_eq!(resumed(start(), &w).spell_time_left(shock, at(0, 0)), left);
    cast(&mut w, "far_shock", at(3, 0));
    let stored = w.monsters()[0].spell_effects()[0].seconds;
    assert!((1..=9).contains(&stored));
    assert_eq!(w.spell_time_left(far, at(3, 0)), Some(stored));
    // Acid never stays on its caster, and nobody stands on the free tile.
    assert_eq!(w.spell_time_left(spell(&w, "far_acid"), at(0, 0)), None);
    assert_eq!(w.spell_time_left(far, at(-3, 0)), None);
}

/// The acid trap wounds, leaves strong acid on the ground and corrodes for 5
/// to 10 turns. The last turn at zero still counts, as in BN.
#[test]
fn acid_keeps_burning() {
    let start = || {
        let mut w = game(&["far_acid"]);
        dummy(&mut w, at(4, 0), 1000);
        w
    };
    let mut w = start();
    let r = cast(&mut w, "far_acid", at(4, 0));
    assert_eq!(r.hits[0].damage.kind, DamageType::Acid);
    assert!((13..=27).contains(&r.hits[0].damage.dealt));
    let acid = fields(&w, FieldKind::Acid);
    assert!(acid
        .iter()
        .all(|&(x, y, n)| (x, y) == (4, 0) && (2..=3).contains(&n)));
    assert_eq!(acid.len(), 1);
    let effect = &w.monsters()[0].spell_effects()[0];
    assert!((5..=11).contains(&effect.seconds), "{effect:?}");
    let mut copy = resumed(start(), &w);
    for w in [&mut w, &mut copy] {
        w.advance_time(1100).unwrap();
        assert!(w.monsters()[0].spell_effects().is_empty());
    }
    assert_eq!(save(&w), save(&copy));
}

/// Each turn costs one health with a chance of 10% per started 5 turns that
/// remain. Compare the mean of many short burns with that sum, and refuse a
/// save whose acid lasts longer than the spell allows.
#[test]
fn acid_burns_as_often_as_in_bn() {
    let (mut lost, mut expected) = (0., 0.);
    for seed in 0..300 {
        let trial = Trial {
            seed,
            ..Trial::default()
        };
        let mut w = trial.game(&["dry_acid"]);
        dummy(&mut w, at(4, 0), 100);
        cast(&mut w, "dry_acid", at(4, 0));
        let hp = w.monsters()[0].hp;
        let left = w.monsters()[0].spell_effects()[0].seconds;
        expected += (0..left).map(|n| f64::from(n / 5 + 1) / 10.).sum::<f64>();
        w.advance_time(1200).unwrap();
        lost += f64::from(hp - w.monsters()[0].hp);
    }
    // Five standard deviations of a sum of about 2500 rare events.
    assert!(
        (lost - expected).abs() < 5. * expected.sqrt(),
        "{lost} for {expected}"
    );
    // The effect never lasts longer than 30 turns and the one at zero.
    let mut w = game(&["long_acid"]);
    let first = w.clone();
    dummy(&mut w, at(4, 0), 100);
    let start = w.clone();
    cast(&mut w, "long_acid", at(4, 0));
    assert!((30..=31).contains(&w.monsters()[0].spell_effects()[0].seconds));
    let mut bad = save(&w);
    drop(first);
    let text = bad.to_string();
    let seconds = w.monsters()[0].spell_effects()[0].seconds;
    let changed = text.replace(&format!("\"seconds\":{seconds}"), "\"seconds\":32");
    assert_ne!(text, changed);
    bad = serde_json::from_str(&changed).unwrap();
    assert!(restore(&mut start.clone(), bad).is_err());
}

/// 400 casts pick exactly one entry each. BN gave the vines 197 times, the
/// healing 159 times and a crocodile 44 times for the weights 4, 3 and 1.
#[test]
fn a_wonder_draws_one_entry_of_its_list() {
    let (mut vines, mut mended, mut beasts) = (0, 0, 0);
    for seed in 0..400 {
        let trial = Trial {
            seed,
            ..Trial::default()
        };
        let start = || {
            let mut w = trial.game(&["far_shaman", "gravity_well"]);
            dummy(&mut w, at(4, 0), 1000);
            w
        };
        let mut w = start();
        // Hurt the caster, so that the healing shows.
        cast(&mut w, "gravity_well", at(0, 0));
        let r = cast(&mut w, "far_shaman", at(4, 0));
        let entries = [!r.hits.is_empty(), r.healed > 0, w.monsters().len() == 2];
        assert_eq!(entries.iter().filter(|&&b| b).count(), 1, "{r:?}");
        if entries[0] {
            vines += 1;
            assert_eq!(
                monster(&w, at(4, 0)).spell_effects()[0].spell,
                "druid_veggrasp"
            );
        } else if entries[1] {
            mended += 1;
        } else {
            beasts += 1;
            let m = w
                .monsters()
                .iter()
                .find(|m| m.position != at(4, 0))
                .unwrap();
            assert_eq!(m.kind.id(), "mon_crocodile");
            assert_eq!(m.attitude(w.player()), MonsterAttitude::Attack);
            let (x, y) = *offsets([m.position]).first().unwrap();
            assert!((x - 4).abs() <= 2 && y.abs() <= 2);
        }
        // The first of each kind survives a save.
        if [vines, mended, beasts].contains(&1) {
            let mut copy = resumed(start(), &w);
            for w in [&mut w, &mut copy] {
                cast(w, "far_shaman", at(4, 0));
            }
            assert_eq!(save(&w), save(&copy));
        }
    }
    // Five standard deviations of a fair draw.
    assert!((150..=250).contains(&vines), "{vines}");
    assert!((100..=200).contains(&mended), "{mended}");
    assert!((16..=84).contains(&beasts), "{beasts}");
}

/// The save check of a summoned creature follows the lists of extra spells.
/// That is no wider than before: no spell of an earlier campaign summons
/// through another one, and in wave 1 only the caster of the list may own the
/// creature, up to the level that the list gives it.
#[test]
fn a_summon_needs_a_spell_that_calls_it() {
    for spell in data().spells().filter(|s| s.supported()) {
        for (id, _) in spell.rules.iter().flat_map(|r| r.followups()) {
            let child = data().spell(id).unwrap();
            assert_ne!(child.effect, Some(SpellEffect::Summon), "{}", spell.id);
        }
    }
    let start = |seed, known: &str| {
        let trial = Trial {
            seed,
            ..Trial::default()
        };
        trial.game(&[known])
    };
    let (seed, w) = (0..100)
        .find_map(|seed| {
            let mut w = start(seed, "far_shaman");
            cast(&mut w, "far_shaman", at(4, 0));
            (!w.monsters().is_empty()).then_some((seed, w))
        })
        .expect("no seed calls a crocodile");
    let good = save(&w);
    restore(&mut start(seed, "far_shaman"), good.clone()).unwrap();
    let summon = &good["zones"][0]["monsters"][0]["summon"];
    assert_eq!(summon["spell"], "spell_summon_crocodile");
    for (key, value) in [
        ("level", json!(summon["level"].as_u64().unwrap() + 1)),
        ("spell", json!("summon_zombie")),
        ("until", json!(summon["until"].as_u64().unwrap() - 1)),
    ] {
        let mut bad = good.clone();
        bad["zones"][0]["monsters"][0]["summon"][key] = value;
        let error = restore(&mut start(seed, "far_shaman"), bad).unwrap_err();
        assert!(format!("{error:#}").contains("invalid summon"), "{error:#}");
    }
    // The same creature next to a survivor who knows another spell.
    let mut other = save(&start(seed, "gravity_well"));
    let mut bad = good;
    bad["magic"]["known"] = other["magic"]["known"].take();
    bad["magic"]["progression"] = other["magic"]["progression"].take();
    let error = restore(&mut start(seed, "gravity_well"), bad).unwrap_err();
    assert!(format!("{error:#}").contains("invalid summon"), "{error:#}");
}

/// The storm of the artifact throws two to four bolts, and each looks for a
/// target of its own. The bolts leave electricity but wound nobody.
#[test]
fn a_storm_aims_by_itself() {
    let mut lines = BTreeSet::new();
    for seed in 0..12 {
        let trial = Trial {
            seed,
            ..Trial::default()
        };
        let mut w = trial.game(&["squall"]);
        assert!(w.preview_spell("squall", at(4, 0)).is_err());
        let mut copy = resumed(trial.game(&["squall"]), &w);
        let r = cast(&mut w, "squall", at(0, 0));
        assert_eq!(r.power, 3);
        assert_eq!(r.drawn, ["AEA_STORM_bolt"; 3]);
        assert!(r.hits.is_empty());
        assert_eq!(r.self_damage, 0);
        assert_eq!(r, cast(&mut copy, "squall", at(0, 0)));
        assert_eq!(save(&w), save(&copy));
        let bolts = fields(&w, FieldKind::Electricity);
        assert!(!bolts.is_empty());
        assert!(!bolts.iter().any(|&(x, y, _)| (x, y) == (0, 0)));
        lines.insert(bolts);
    }
    assert!(lines.len() > 10);
}

/// An empty-handed caster can opt out of wielding a conjured weapon.
/// Restore that preference before the spell, then wield the same copy by hand.
#[test]
fn keep_hands_free_skips_only_automatic_wielding() {
    let trial = Trial {
        data: data(),
        intelligence: 20,
        ..Trial::default()
    };
    let start = || {
        let mut w = trial.game(&["vicious_tentacle"]);
        w.enable_martial_arts(0, &[]).unwrap();
        w
    };
    for enabled in [false, true] {
        let mut w = start();
        assert!(!w.keep_hands_free());
        w.set_keep_hands_free(enabled).unwrap();
        let mut w = resumed(start(), &w);
        assert_eq!(w.keep_hands_free(), enabled);
        assert!((0..200).any(|_| {
            if w.mana() < 600 {
                w.advance_time(600_000).unwrap();
            }
            w.cast_spell("vicious_tentacle", w.player())
                .unwrap()
                .success
        }));
        let whip = w
            .instances()
            .find(|item| w.item_id(item.kind) == "tentacle_whip")
            .unwrap();
        assert!(whip.position.is_none());
        assert!(w.conjuration(whip.id).is_some());
        assert_eq!(w.weapon_instance(), (!enabled).then_some(whip.id));
        if enabled {
            assert_eq!(
                w.apply(crt_core::Action::ToggleInstance(whip.id)),
                crt_core::Outcome::Wielded(whip.kind)
            );
        }
        assert_eq!(w.weapon_instance(), Some(whip.id));
    }
}

/// The tentacle takes the free hands and lasts 7500 turns. A fist of stone
/// finds them full and goes to the pack for 4000 turns. Both end on time, and
/// the world records the turn of each, however long the waits are.
#[test]
fn conjured_weapons_leave_the_hands() {
    let trial = Trial {
        data: data(),
        intelligence: 20,
        ..Trial::default()
    };
    let ids = ["vicious_tentacle", "stonefist"];
    let start = || trial.game(&ids);
    let mut w = start();
    for id in ids {
        let done = (0..200).any(|_| {
            if w.mana() < 600 {
                w.advance_time(600_000).unwrap();
            }
            w.cast_spell(id, w.player()).unwrap().success
        });
        assert!(done, "{id}");
    }
    let held = |w: &World| w.weapon().map(|kind| w.item_id(kind).to_owned());
    let left = |w: &World, name: &str| {
        let item = w.instances().find(|it| w.item_id(it.kind) == name)?;
        Some(w.conjuration(item.id)?.seconds)
    };
    assert_eq!(held(&w).as_deref(), Some("tentacle_whip"));
    let fist = left(&w, "stonefist").unwrap();
    assert!((3990..=4000).contains(&fist), "{fist}");
    let now = w.elapsed_moves() / 100;
    let ends = ["stonefist", "tentacle_whip"].map(|name| {
        let end = now + u64::from(left(&w, name).unwrap());
        (end, w.map().catalog().item_kind(name).unwrap())
    });
    let mut long = w.clone();
    long.advance_time(8000 * 100).unwrap();
    assert_eq!(long.faded_items(), ends);
    w.advance_time((fist - 1) * 100).unwrap();
    assert_eq!(left(&w, "stonefist"), Some(1));
    let mut w = resumed(start(), &w);
    w.advance_time(100).unwrap();
    assert_eq!(left(&w, "stonefist"), None);
    assert_eq!(held(&w).as_deref(), Some("tentacle_whip"));
    let whip = left(&w, "tentacle_whip").unwrap();
    w.advance_time(whip * 100).unwrap();
    assert_eq!(held(&w), None);
    assert_eq!(resumed(start(), &w).faded_items(), ends);
}

/// A save belongs to one set of rules. Neither an earlier nor a later game
/// accepts the spell book of the other.
#[test]
fn a_save_keeps_its_rules() {
    let trial = |wave| Trial {
        wave,
        ..Trial::default()
    };
    let games = [None, Some("0.207.0"), Some("0.208.0")].map(|wave| {
        let mut w = trial(wave).game(&["druid_veggrasp"]);
        dummy(&mut w, at(3, 0), 80);
        let first = w.clone();
        cast(&mut w, "druid_veggrasp", at(3, 0));
        (first, save(&w))
    });
    let rules = |s: &Value| s["magic"]["rules"].clone();
    assert_eq!(rules(&games[0].1), rules(&games[1].1));
    assert_ne!(rules(&games[0].1), rules(&games[2].1));
    for (i, (first, _)) in games.iter().enumerate() {
        for (j, (_, saved)) in games.iter().enumerate() {
            let result = restore(&mut first.clone(), saved.clone());
            assert_eq!(result.is_ok(), i == j, "{j} into {i}: {result:?}");
        }
    }
    let mut mixed = games[0].1.clone();
    mixed["magic"]["rules"] = rules(&games[2].1);
    assert!(restore(&mut games[0].0.clone(), mixed).is_err());
}
