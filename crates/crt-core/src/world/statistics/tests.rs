//! What a game records, against BN's events.
use super::*;
use crate::catalog::checkout::data as checkout;
use crate::{
    world::{death::KillCredit, ranged::BlastQueue},
    Action, BodyPart, Catalog, Direction, InjuryKind, Item, MapSpec, Outcome, Point, Survivor,
    Wave, WorldSnapshot,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 0, y: 0 };

/// Land and deep water with a chosen level.
fn yard<'a>(data: &'a Catalog, row: &str, z: i8, wave: Wave) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"~":"t_water_dp"}}),
    )
    .unwrap();
    let mut map = spec.build(data).unwrap();
    map.set_elevation(z);
    let mut w = World::new(map, HOME).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

fn value(w: &World<'_>, id: &str) -> u64 {
    let data = checkout();
    match data
        .statistics_catalog()
        .unwrap()
        .value(id, w.statistics().unwrap(), data)
    {
        Some(StatisticValue::Number(n)) => u64::try_from(n.max(0)).unwrap(),
        other => panic!("{id}: {other:?}"),
    }
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load<'a>(mut start: World<'a>, state: &Value) -> anyhow::Result<World<'a>> {
    let snapshot: WorldSnapshot = serde_json::from_value(state.clone())?;
    start.restore_snapshot(&snapshot, |_| unreachable!())?;
    Ok(start)
}

/// What: which moves count. Why: BN sends `avatar_moves` for a swim, a change
/// of level and an elevator, and not for an ordinary step. How: walk on land,
/// into deep water and out, then go down a level and back.
#[test]
fn only_swims_and_level_changes_are_moves() {
    let data = checkout();
    let start = || {
        let mut w = yard(data, "..~~.", 0, Wave::CURRENT);
        w.enable_mobility(0).unwrap();
        w
    };
    let mut w = start();
    w.apply(Action::Step(Direction::East));
    assert_eq!(value(&w, "num_moves"), 0);
    w.apply(Action::Step(Direction::East));
    w.apply(Action::Step(Direction::East));
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.player(), Point { x: 4, y: 0 });
    assert_eq!(
        (value(&w, "num_moves"), value(&w, "num_moves_swam")),
        (2, 2)
    );
    let state = saved(&w);
    assert_eq!(saved(&load(start(), &state).unwrap()), state);

    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.enter_zone("beside", Some(yard(data, ".....", 0, Wave::CURRENT)))
        .unwrap();
    assert_eq!(value(&w, "num_moves"), 0);
    w.enter_zone("below", Some(yard(data, ".....", -1, Wave::CURRENT)))
        .unwrap();
    w.enter_zone("beside", None).unwrap();
    assert_eq!(value(&w, "num_moves"), 2);
    assert_eq!(value(&w, "num_moves_swam"), 0);
}

/// What: damage and healing. Why: BN counts what the health bar lost and
/// gained, not the force of the blow or the strength of the bandage. How: hurt
/// for 7, bandage, then deal a blow far beyond the rest of the health.
#[test]
fn damage_and_healing_count_the_change_of_health() {
    let data = checkout();
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.receive_damage(BodyPart::Torso, 7, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7);
    // Walking onto the bandage picks it up.
    w.place_item(Point { x: 1, y: 0 }, Item::Bandage, 1)
        .unwrap();
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    // The bandage heals far more than the 7 that are missing.
    assert_eq!(value(&w, "avatar_damage_healed"), 7);
    let left = w.hp();
    w.receive_damage(BodyPart::Torso, u16::MAX, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7 + u64::from(left));
    // BN counts nothing for a dead survivor.
    w.receive_damage(BodyPart::Torso, 5, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7 + u64::from(left));
}

/// What: kills of the survivor and of others. Why: BN counts
/// `character_kills_monster` for the avatar only; a companion, a tamed animal
/// or a summoned creature is another killer. How: kill one monster with each
/// credit, then save.
#[test]
fn only_the_survivor_own_kills_count() {
    let data = checkout();
    let start = || yard(data, ".....", 0, Wave::CURRENT);
    let mut w = start();
    for x in 1..=2 {
        w.spawn_monster(Point { x, y: 0 }, "mon_zombie").unwrap();
    }
    assert_eq!(w.finish_strike(0, 10_000), Outcome::Killed);
    let index = w.zombies.iter().position(|m| m.hp > 0).unwrap();
    let mut blasts = BlastQueue::default();
    let outcome = w.strike_as(index, 10_000, KillCredit::Shared, &mut blasts);
    assert_eq!(outcome, Outcome::Killed);
    // The quests and the old total still have both.
    assert_eq!(w.kills(), 2);
    assert_eq!(value(&w, "num_avatar_kills"), 1);
    let kills: Vec<_> = w.statistics().unwrap().kills().collect();
    assert_eq!(kills, [("mon_zombie", 1)]);
}

/// What: skill levels and waking. Why: BN records both as events. How: give a
/// profile its skills, practise one up and sleep for an hour.
#[test]
fn skills_and_sleep_are_recorded() {
    let data = checkout();
    let profile = crate::character::CharacterProfile::valley(Survivor::new(data), 15);
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&profile).unwrap();
    let (skill, before) = w
        .training
        .as_ref()
        .unwrap()
        .skills
        .keys()
        .map(|id| (id.clone(), w.skill(id)))
        .find(|(_, level)| *level < 5)
        .unwrap();
    let count = |w: &World<'_>| {
        w.statistics()
            .unwrap()
            .rows()
            .filter(
                |(event, _)| matches!(event, Happening::SkillLevel { skill: s, .. } if *s == skill),
            )
            .count()
    };
    let recorded = count(&w);
    assert!(w.practice(&skill, 1_000_000, 10) > 0);
    let after = w.skill(&skill);
    assert!(after > before, "{skill}");
    assert_eq!(count(&w) - recorded, usize::from(after - before));
    w.sleep(360_000).unwrap();
    assert!(w
        .statistics()
        .unwrap()
        .rows()
        .any(|(event, n)| *event == Happening::WokeUp && n == 1));
}

/// What: a campaign of 0.209.0. Why: it must play and save as before. How:
/// swim, be hurt and kill, and look for the member in the save.
#[test]
fn an_earlier_campaign_records_nothing() {
    let data = checkout();
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = yard(data, ".~...", 0, older);
    w.enable_mobility(0).unwrap();
    w.apply(Action::Step(Direction::East));
    w.receive_damage(BodyPart::Torso, 7, InjuryKind::Bash);
    w.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie").unwrap();
    assert_eq!(w.finish_strike(0, 10_000), Outcome::Killed);
    assert!(w.statistics().is_none());
    assert!(w.features.statistics.is_none());
    assert!(!saved(&w).to_string().contains("\"statistics\""));
}

/// What: a changed save. Why: play only adds. How: remove the counters of a
/// game that has some and load into its start, which has a count already.
#[test]
fn a_save_cannot_lose_what_the_start_had() {
    let data = checkout();
    let start = || {
        let mut w = yard(data, ".....", 0, Wave::CURRENT);
        w.happened(Happening::WokeUp);
        w
    };
    let mut w = start();
    w.happened(Happening::Headshot);
    let state = saved(&w);
    assert_eq!(saved(&load(start(), &state).unwrap()), state);
    let text = state.to_string();
    assert!(text.contains("woke_up"), "{text}");
    let changed: Value = serde_json::from_str(&text.replace("woke_up", "headshot")).unwrap();
    assert!(load(start(), &changed).is_err());
}

fn zombie_at(w: &mut World<'_>, x: u16, id: &str) -> usize {
    w.spawn_monster(Point { x, y: 0 }, id).unwrap();
    let index = w.zombies.len() - 1;
    w.zombies[index].hp = 1;
    index
}

fn own_kills(w: &World<'_>) -> (u32, u64) {
    (w.kills(), value(w, "num_avatar_kills"))
}

/// A yard with combat and a resident who stands next to the survivor.
fn with_resident(data: &Catalog) -> (World<'_>, u32) {
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let id = w
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 1, y: 0 })
        .unwrap();
    (w, id)
}

/// What: a companion, a tamed dog and a summoned creature that kill. Why: BN
/// records a kill for the character who is the killer, and none of these is
/// the avatar. How: put each one next to a monster with one hit point and let
/// its own attack code run.
#[test]
fn the_attacks_of_allies_are_not_the_survivor_kills() {
    let data = checkout();

    let (mut w, id) = with_resident(data);
    w.npc_mut(id).duty = crate::community::Duty::Follow;
    zombie_at(&mut w, 2, "mon_zombie");
    for _ in 0..30 {
        w.apply(Action::Wait);
    }
    assert_eq!(own_kills(&w), (1, 0), "companion");
    assert_eq!(w.survivor_kills(), 0);

    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.animal_followers = true;
    w.spawn_monster(Point { x: 1, y: 0 }, "mon_dog").unwrap();
    w.zombies[0].set_allegiance(crate::world::mounts::Allegiance {
        friendly: true,
        pet: Some(1),
        paid_until: None,
    });
    zombie_at(&mut w, 2, "mon_zombie");
    for _ in 0..30 {
        if w.kills() > 0 {
            break;
        }
        w.apply(Action::Wait);
    }
    assert_eq!(own_kills(&w), (1, 0), "tamed dog");

    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.spawn_monster(Point { x: 1, y: 0 }, "mon_dog").unwrap();
    w.zombies[0].summon = Some(crate::world::magic::Summon::ally_for_test());
    zombie_at(&mut w, 2, "mon_zombie");
    for _ in 0..30 {
        w.advance_summons(0);
    }
    assert_eq!(own_kills(&w), (1, 0), "summon");
}

/// What: deaths by a trap or vehicle blast, an EMP and corroding. Why: BN
/// gives them no source, so no kill event follows. The survivor's own charge
/// still counts. How: let each kill a monster or a resident with little
/// health.
#[test]
fn deaths_without_a_source_are_not_the_survivor_kills() {
    let data = checkout();
    let pressure = crate::ExplosionStats::pressure(200, 3);
    let far = Point { x: 4, y: 0 };

    let mut w = yard(data, ".........", 0, Wave::CURRENT);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    zombie_at(&mut w, 4, "mon_zombie");
    w.trap_blast(far, pressure, 0, None);
    assert_eq!(own_kills(&w), (1, 0), "trap");
    zombie_at(&mut w, 4, "mon_zombie");
    w.blast_at(far, pressure, 0);
    assert_eq!(own_kills(&w), (2, 1), "charge");

    for (by_charge, people) in [(false, 0), (true, 1)] {
        let mut w = yard(data, ".........", 0, Wave::CURRENT);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_settlement(crate::Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        let at = Point { x: 4, y: 0 };
        let id = w.spawn_npc("NPC_evac_shelter_survivor", at).unwrap();
        for _ in 0..20 {
            if w.npc(id).unwrap().alive() {
                if by_charge {
                    w.blast_at(at, pressure, 0);
                } else {
                    w.trap_blast(at, pressure, 0, None);
                }
            }
        }
        assert!(!w.npc(id).unwrap().alive());
        assert_eq!(w.statistics().unwrap().people().count(), people);
    }

    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_robot_pulses(42).unwrap();
    zombie_at(&mut w, 3, "mon_eyebot");
    let radii = crate::PulseRadii {
        emp: Some(3),
        scrambler: None,
    };
    for _ in 0..50 {
        w.apply_pulses(Point { x: 3, y: 0 }, radii, 0, false);
    }
    assert_eq!(own_kills(&w), (1, 0), "emp");

    static EXTENDED: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    let magic = EXTENDED.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let pack = root.join("mods/MagicalNights");
        let mut catalog = Catalog::load(&root.join("json")).unwrap();
        catalog.load_spells(&pack.join("Spells")).unwrap();
        catalog.enable_spell_effects(&pack).unwrap();
        catalog
    });
    let mut w = yard(magic, ".....", 0, Wave::CURRENT);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_magic(12, &[]).unwrap();
    let index = zombie_at(&mut w, 3, "mon_zombie");
    w.zombies[index]
        .spell_effects
        .push(crate::world::magic::SpellStatus {
            spell: "spell_trap_tripwire_acid".into(),
            level: 0,
            seconds: 4000,
            intensity: 1,
        });
    for _ in 0..4000 {
        w.tick_monster_spells();
    }
    assert_eq!(own_kills(&w), (1, 0), "corroding");
}

/// What: a resident who dies of a thrown stone, and the stone to the head.
/// Why: BN records `character_kills_character` for every person whom the
/// survivor kills, and a headshot for a throw that strikes within a tenth.
/// How: throw stones at a resident next to the survivor until one dies.
#[test]
fn a_thrown_stone_kills_a_person_and_can_hit_the_head() {
    let data = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....","....."],"fill_ter":"t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let mut survivor = Survivor::new(data);
    survivor.strength = 20;
    survivor.dexterity = 20;
    w.set_survivor(survivor).unwrap();
    let profile = crate::character::CharacterProfile::valley(survivor, 15);
    w.enable_training(&profile).unwrap();
    assert!(w.practice("throw", 1_000_000, 10) > 0);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let id = w
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 1, y: 0 })
        .unwrap();
    w.npc_mut(id).hp = 12;
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    let rock = data.item_kind("rock").unwrap();
    let pile = Point { x: 0, y: 1 };
    for _ in 0..200 {
        if !w.npc(id).unwrap().alive() {
            break;
        }
        w.place_item(pile, rock, 1).unwrap();
        let stone = w
            .instances()
            .find(|i| i.kind == rock && i.position == Some(pile))
            .unwrap()
            .id;
        let picked = w.apply(Action::Pickup(stone));
        assert!(matches!(picked, Outcome::PickedUp(_)), "{picked:?}");
        let at = w.npc(id).unwrap().position;
        let thrown = w.apply(Action::Throw {
            id: stone,
            target: at,
        });
        assert_eq!(
            thrown,
            Outcome::Thrown,
            "hp={} player={:?} at={at:?} npc_hp={}",
            w.hp(),
            w.player(),
            w.npc(id).unwrap().hp
        );
    }
    assert!(!w.npc(id).unwrap().alive());
    let name = w.npc(id).unwrap().name.clone();
    let people: Vec<_> = w.statistics().unwrap().people().collect();
    assert_eq!(people, [(name.as_str(), 1)]);
    // Keep throwing at a slow sturdy zombie until a throw scores a headshot.
    let target = Point { x: 2, y: 0 };
    w.spawn_monster(target, "mon_zombie").unwrap();
    let z = w.zombies.len() - 1;
    w.zombies[z].hp = 500;
    w.zombies[z].stats.speed = 1;
    for _ in 0..50 {
        if value(&w, "avatar_num_headshots") > 0 {
            break;
        }
        w.place_item(pile, rock, 1).unwrap();
        let stone = w
            .instances()
            .find(|i| i.kind == rock && i.position == Some(pile))
            .unwrap()
            .id;
        assert!(matches!(
            w.apply(Action::Pickup(stone)),
            Outcome::PickedUp(_)
        ));
        let at = w.zombies[0].position;
        assert_eq!(
            w.apply(Action::Throw {
                id: stone,
                target: at,
            }),
            Outcome::Thrown
        );
    }
    assert!(value(&w, "avatar_num_headshots") > 0);
}

/// What: a resident who dies of a gunshot. Why: BN records
/// `character_kills_character` for every person whom the survivor kills by
/// shooting. How: load a Glock 19 with 9mm rounds and shoot a resident until
/// they die, asserting their name is recorded once.
#[test]
fn a_shot_kills_a_person_and_records_it() {
    let data = checkout();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....","....."],"fill_ter":"t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let id = w
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 3, y: 0 })
        .unwrap();
    w.clear_npc_gear(id);
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    let ammo_spot = Point { x: 0, y: 1 };
    let ids =
        ["glock_19", "glockmag", "9mm"].map(|item| w.place_single_by_id(ammo_spot, item).unwrap());
    for item in ids {
        w.apply(Action::Pickup(item));
    }
    w.apply(Action::ToggleInstance(ids[0]));
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    let at = w.npc(id).unwrap().position;
    for _ in 0..15 {
        if !w.npc(id).unwrap().alive() {
            break;
        }
        let outcome = w.apply(Action::Shoot(at));
        if outcome == Outcome::NoAmmo {
            break;
        }
        assert_eq!(outcome, Outcome::Fired);
    }
    assert!(!w.npc(id).unwrap().alive());
    let name = w.npc(id).unwrap().name.clone();
    let people: Vec<_> = w.statistics().unwrap().people().collect();
    assert_eq!(people, [(name.as_str(), 1)]);
}

/// What: healing and bleeding under the `sm-treatment` care clock. Why:
/// `tick_care` and `apply_heal` replaced the older bandage and tick paths, so
/// they must also emit `Healed` and `Hurt`. How: advance a bleeding wound
/// until HP drops, then advance a bandaged wound across a regeneration step.
#[test]
fn care_rules_record_healing_and_damage() {
    let data = checkout();
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_combat().unwrap();
    assert!(w.treats_wounds());
    w.receive_damage(BodyPart::ArmL, 20, InjuryKind::Cut);
    let hurt_before = value(&w, "avatar_damage_taken");
    assert!(hurt_before > 0);
    let arm = w.injuries.as_mut().unwrap().import_part(BodyPart::ArmL);
    arm.bleeding = 5;
    arm.bleed_seconds = 600;
    w.advance_time(60_000).unwrap();
    let after_bleed = value(&w, "avatar_damage_taken");
    assert!(after_bleed > hurt_before);
    let arm = w.injuries.as_mut().unwrap().import_part(BodyPart::ArmL);
    arm.bleeding = 0;
    arm.bleed_seconds = 0;
    w.place_item(Point { x: 1, y: 0 }, Item::Bandage, 1)
        .unwrap();
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.apply(Action::Treat(BodyPart::ArmL)), Outcome::Bandaged);
    let after_bandage = value(&w, "avatar_damage_healed");
    // Advance across a full day so both medicine and midnight healing fire.
    w.advance_time(8_640_000).unwrap();
    assert!(value(&w, "avatar_damage_healed") > after_bandage);
}
