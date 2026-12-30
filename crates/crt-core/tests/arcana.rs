//! Compare the extended rules with the actual Magical Nights book, spell and
//! monster catalogs, including live items and actors after a checkpoint.
use crt_core::{
    Action, BodyPart, Calendar, Catalog, MapSpec, MonsterAttitude, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
fn p(x: u16) -> Point {
    Point { x, y: 1 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut d = Catalog::load_for_mission(&root.join("json")).unwrap();
        let magic = root.join("mods/MagicalNights");
        d.load_spells(&magic.join("Spells")).unwrap();
        d.enable_arcana(&magic).unwrap();
        for file in ["martial_manuals.json", "spellbooks.json"] {
            d.load_spellbooks(&magic.join("items").join(file)).unwrap();
        }
        d
    })
}
fn blank() -> World<'static> {
    let spec:MapSpec=serde_json::from_value(json!({"rows":[".................",".................","................."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), p(1)).unwrap()
}
fn game(spells: &[(&str, u8)]) -> World<'static> {
    ready(blank(), spells)
}
fn ready(mut w: World<'static>, spells: &[(&str, u8)]) -> World<'static> {
    let d = data();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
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

/// Reading a scroll follows the same lesson path as a book. Check that
/// modifying the list of available lessons cannot silently enable old saves.
#[test]
fn expanded_physical_lessons() {
    let d = data();
    for (book, spell) in [
        ("wizard_beginner", "phase_door"),
        ("wizard_beginner", "create_atomic_light"),
        ("spell_scroll_summon_cats", "summon_cats"),
        ("magus_spellbook_move", "phase_jump"),
        ("priest_beginner", "bless"),
    ] {
        assert!(d
            .item_definition(book)
            .unwrap()
            .teaches_spells
            .iter()
            .any(|s| s == spell));
        assert!(d.spell(spell).unwrap().supported());
    }
    let mut w = game(&[]);
    let scroll = w
        .give_starting_item(d.item_kind("spell_scroll_summon_cats").unwrap())
        .unwrap();
    assert!(w.study_spell(scroll, "summon_cats").unwrap());
    assert_eq!(w.known_spells().next().unwrap().0.id, "summon_cats");
    resumed(game(&[]), &w);
}

/// Previewing a random jump never draws from the magic stream. Choosing an
/// occupied square for the directed jump cannot pay energy or move anybody.
#[test]
fn phase_landing_resumes_deterministically() {
    let start = || game(&[("phase_door", 15), ("phase_jump", 10)]);
    let mut w = start();
    let mut copy = resumed(start(), &w);
    let before = save(&w);
    assert!(w.cast_spell("phase_jump", w.player()).is_err());
    let preview = w.preview_spell("phase_door", w.player()).unwrap();
    assert_eq!(save(&w), before);
    let origin = w.player();
    assert!(w.cast_spell("phase_door", origin).unwrap().success);
    let gap = w
        .player()
        .x
        .abs_diff(origin.x)
        .max(w.player().y.abs_diff(origin.y));
    assert!((preview.range..=preview.range + preview.radius).contains(&gap));
    copy.cast_spell("phase_door", origin).unwrap();
    assert_eq!(save(&w), save(&copy));
    let dest = p(w.player().x - 1);
    assert!(w.cast_spell("phase_jump", dest).unwrap().success);
    assert_eq!(w.player(), dest);
    resumed(start(), &w);
}

/// Cast one allied-only heal and a lasting blessing. Targets use real NPC
/// health pools, keep the status after loading, and lose it on time.
#[test]
fn companion_healing_and_blessing() {
    let community = data().community_catalog().unwrap();
    let start = || {
        let mut w = game(&[("druidic_healing", 15), ("bless", 15)]);
        w.enable_community(community).unwrap();
        w.spawn_npc("survivor_camper", p(3)).unwrap();
        w
    };
    let mut w = start();
    let mut s = save(&w);
    s["community"]["npcs"][0]["hp"] = json!(20);
    restore(&mut w, s).unwrap();
    let before = save(&w);
    assert!(w.cast_spell("druidic_healing", p(1)).is_err());
    assert!(w.cast_spell("druidic_healing", p(2)).is_err());
    assert_eq!(before, save(&w));
    let result = w.cast_spell("druidic_healing", p(3)).unwrap();
    assert!(result.healed > 0);
    assert_eq!(w.npc(1).unwrap().hp, 20 + result.healed);
    assert!(w.cast_spell("bless", p(3)).unwrap().success);
    assert!(w.spell_effects().is_empty());
    let remaining = w.companion_spells(1)[0].seconds;
    let mut copy = resumed(start(), &w);
    copy.advance_time(remaining * 100).unwrap();
    assert!(copy.companion_spells(1).is_empty());
    let mut bad = save(&w);
    bad["magic"]["allies"]["1"][0]["seconds"] = json!(u32::MAX);
    assert!(restore(&mut start(), bad).is_err());
}

/// Conjure a weapon, drop that exact instance, leave the zone and wait for
/// its lifetime. The original map must not regain the weapon on entry.
#[test]
fn temporary_weapon_expires_on_a_parked_map() {
    let start = || game(&[("bio_bonespear", 15)]);
    let mut w = start();
    assert!(w.cast_spell("bio_bonespear", w.player()).unwrap().success);
    let it = w
        .instances()
        .find(|it| w.item_id(it.kind) == "bonespear")
        .unwrap();
    let time = w.conjuration(it.id).unwrap().seconds;
    assert!(time > 1);
    assert!(matches!(
        w.apply(Action::Drop {
            id: it.id,
            count: 1,
            position: p(1)
        }),
        crt_core::Outcome::Dropped(_)
    ));
    let mut copy = resumed(start(), &w);
    copy.enter_zone("elsewhere", Some(blank())).unwrap();
    let mut copy = resumed(start(), &copy);
    copy.advance_time(time * 100).unwrap();
    assert!(copy.conjuration(it.id).is_none());
    copy.enter_zone("valley", None).unwrap();
    assert!(copy.instance(it.id).is_none());
    resumed(start(), &copy);
}

/// Real summons have occupied squares and allegiance, but never increase
/// the ordinary population or kill counter after their time expires.
#[test]
fn timed_summons_keep_slots_without_fake_kills() {
    let start = || game(&[("summon_cats", 20)]);
    let mut w = start();
    assert!(w.cast_spell("summon_cats", p(6)).unwrap().success);
    let count = w.monsters().len();
    assert!(count > 0);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.kind.id() == "mon_cat" && m.attitude(w.player()) == MonsterAttitude::Friend));
    let end = w.monsters()[0].summon_until().unwrap();
    let mut copy = resumed(start(), &w);
    let mut bad = save(&w);
    bad["zones"][0]["monsters"][0]["summon"]["until"] = json!(end + 1);
    assert!(restore(&mut start(), bad).is_err());
    copy.advance_time((end - copy.elapsed_moves() - 1) as u32)
        .unwrap();
    assert_eq!(copy.monsters().len(), count);
    copy.advance_time(1).unwrap();
    assert!(copy.monsters().is_empty());
    assert_eq!(copy.kills(), 0);
    resumed(start(), &copy);
}

/// Liquid creation needs enough room for the full dose. A real empty
/// flask becomes the container, and no loose liquid is added to inventory.
#[test]
fn real_condensed_water_requires_a_vessel() {
    let start = || game(&[("storm_condense_water", 0)]);
    let mut w = start();
    let before = save(&w);
    assert!(w.cast_spell("storm_condense_water", p(1)).is_err());
    assert_eq!(before, save(&w));
    let flask = w
        .give_starting_item(data().item_kind("flask_glass").unwrap())
        .unwrap();
    for _ in 0..12 {
        if w.cast_spell("storm_condense_water", p(1)).unwrap().success {
            break;
        }
    }
    let stack = w.contents(flask).unwrap();
    assert_eq!(w.item_id(stack.kind), "water");
    assert_eq!(stack.charges, 1);
    resumed(start(), &w);
}

/// What: the condensed water goes into a bucket on the next square.
/// Why: BN `consume_liquid( granted, 1 )` offers the vessels within one step.
/// CRT asked for a carried vessel with a lid, as a game of 0.210.0 still does.
/// How: cast it with a bucket on the ground, in a new and in an old game.
#[test]
fn condensed_water_runs_into_a_bucket_beside_the_caster() {
    let old = Wave::of_release("0.210.0").unwrap();
    for wave in [Wave::CURRENT, old] {
        let start = || {
            let mut w = blank();
            w.enable_wave(wave).unwrap();
            ready(w, &[("storm_condense_water", 0)])
        };
        let mut w = start();
        let bucket = w.place_single_by_id(p(2), "bucket").unwrap();
        let done = (0..12).any(|_| {
            w.cast_spell("storm_condense_water", p(1))
                .is_ok_and(|cast| cast.success)
        });
        assert_eq!(done, wave == Wave::CURRENT);
        assert_eq!(w.contents(bucket).map(|s| s.charges), done.then_some(1));
        resumed(start(), &w);
    }
}

/// A conjured lamp must improve actual night vision and remain usable
/// after the caster puts the manual away and reloads the checkpoint.
#[test]
fn reading_light_survives_reload() {
    let start = || {
        let mut w = game(&[("create_atomic_light", 0)]);
        w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
        w
    };
    let mut w = start();
    let old = w.light_at(p(1));
    for _ in 0..10 {
        if w.cast_spell("create_atomic_light", p(1)).unwrap().success {
            break;
        }
    }
    assert_eq!(w.count(data().item_kind("magic_light").unwrap()), 1);
    assert!(w.light_at(p(1)) > old);
    let copy = resumed(start(), &w);
    assert_eq!(copy.light_at(p(1)), w.light_at(p(1)));
}

/// Redistribution changes individual health pools without creating extra
/// health from a single injured limb or changing ordinary treatment rules.
#[test]
fn pain_split_redistributes_intact_parts() {
    let mut w = game(&[("pain_split", 1)]);
    w.injure(BodyPart::ArmL, 30).unwrap();
    let hp = |w: &World| {
        w.injuries()
            .unwrap()
            .parts()
            .map(|(_, p)| u32::from(p.hp))
            .sum::<u32>()
    };
    let before = hp(&w);
    let arm = w.injuries().unwrap().part(BodyPart::ArmL).hp;
    for _ in 0..10 {
        if w.cast_spell("pain_split", p(1)).unwrap().success {
            break;
        }
    }
    assert!(w.injuries().unwrap().part(BodyPart::ArmL).hp > arm);
    assert!(hp(&w) <= before);
}

/// Move Earth has a BN chance of one in one at the level cap. Rebuild
/// every changed floor on load, rejecting a substituted terrain id.
#[test]
fn terrain_is_replayed_from_the_teachings() {
    let start = || game(&[("move_earth", 20)]);
    let mut w = start();
    assert_eq!(w.map().at(p(3)).unwrap().terrain.id, "t_floor");
    assert!(w.cast_spell("move_earth", p(3)).unwrap().success);
    assert_eq!(w.map().at(p(3)).unwrap().terrain.id, "t_sand");
    let mut copy = resumed(start(), &w);
    for actor in [&mut w, &mut copy] {
        actor.cast_spell("move_earth", p(3)).unwrap();
        assert_eq!(actor.map().at(p(3)).unwrap().terrain.id, "t_pit_shallow");
    }
    assert_eq!(save(&w), save(&copy));
    let mut forged = save(&w);
    forged["magic"]["terrain"]["valley"][0]["result"] = json!("t_wall");
    assert!(restore(&mut start(), forged).is_err());
    resumed(start(), &w);
}

fn field_game(spell: &str, level: u8) -> World<'static> {
    let mut w = game(&[(spell, level)]);
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w
}

/// Lightning covers the aimed line. Its two-turn lifetime must not wait
/// for a weather minute or restart when a one-turn-old spark is reloaded.
#[test]
fn sparks_expire_on_the_second_clock() {
    use crt_core::FieldKind::Electricity;
    let start = || field_game("lightning_bolt", 20);
    let mut w = start();
    assert!(w.cast_spell("lightning_bolt", p(8)).unwrap().success);
    assert_eq!(w.field_at(p(1), Electricity), 0);
    assert_eq!(w.field_at(p(9), Electricity), 0);
    for x in 2..=8 {
        assert_eq!(w.field_at(p(x), Electricity), 1);
    }
    w.advance_time(100).unwrap();
    assert_eq!(w.field_age_at(p(3), Electricity), Some(1));
    let mut copy = resumed(start(), &w);
    copy.advance_time(100).unwrap();
    assert_eq!(copy.field_at(p(3), Electricity), 0);
    w.advance_time(100).unwrap();
    assert_eq!(save(&w), save(&copy));
}

/// Acid follows the projectile's impact radius. A cast without an
/// environment cannot pay mana or draw a success roll.
#[test]
fn acid_respects_impact_and_damages_survivors() {
    use crt_core::FieldKind::Acid;
    let mut dry = game(&[("acid_bomb", 15)]);
    let before = save(&dry);
    assert!(dry.cast_spell("acid_bomb", p(5)).is_err());
    assert_eq!(save(&dry), before);
    let start = || field_game("acid_bomb", 15);
    let mut w = start();
    let result = w.cast_spell("acid_bomb", p(6)).unwrap();
    assert!(result.success);
    let radius = result.cast.radius;
    assert!(w.field_at(p(6 + radius), Acid) > 0);
    assert_eq!(w.field_at(p(7 + radius), Acid), 0);
    let mut copy = resumed(start(), &w);
    copy.add_field(p(1), Acid, 2).unwrap();
    let hp = copy.injuries().unwrap().part(BodyPart::Torso).hp;
    copy.advance_time(100).unwrap();
    assert!(copy.injuries().unwrap().part(BodyPart::Torso).hp < hp);
}

/// The fog wall uses one roll per square without obscuring its own cast.
/// The cone of cold continues beyond the target but excludes its caster.
#[test]
fn fog_and_cold_use_their_cast_shapes() {
    use crt_core::FieldKind::{ColdAir, Fog};
    let start = || field_game("stormshaper_wall_of_fog", 15);
    let mut w = start();
    assert!(w.can_see(p(7)));
    let mut copy = resumed(start(), &w);
    for world in [&mut w, &mut copy] {
        assert!(
            world
                .cast_spell("stormshaper_wall_of_fog", p(6))
                .unwrap()
                .success
        );
        assert!((2..=6).any(|x| world.field_at(p(x), Fog) > 0));
        assert!(!world.can_see(p(7)));
    }
    assert_eq!(save(&w), save(&copy));
    resumed(start(), &w);
    let mut cold = field_game("cone_cold", 15);
    assert!(cold.cast_spell("cone_cold", p(3)).unwrap().success);
    assert_eq!(cold.field_at(p(1), ColdAir), 0);
    assert_eq!(cold.field_at(p(6), ColdAir), 3);
}
