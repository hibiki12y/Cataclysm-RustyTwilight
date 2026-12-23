//! Drive real BN abilities through ordinary movement, combat and persistence.
use super::*;
use crt_core::{
    Action::{ToggleLight, Wait},
    BodyPart,
    FieldKind::{FungalHaze, Web},
    ZombieStats,
};

const ZOMBIE: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    attack_cost: 100,
    vision_night: 3,
    melee_dice: 1,
    melee_dice_sides: 1,
};

fn powers(ids: &[&str]) -> World<'static> {
    let mut w = bare(real(), false);
    w.enable_mutations(ids).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w
}

fn fields(ids: &[&str]) -> World<'static> {
    let mut w = powers(ids);
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    w
}
fn restore(w: &mut World, value: Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(value)?, |_| unreachable!())
}

/// Check that both light levels and the active wing enchantment affect
/// the live map, footsteps and clock, including a save before the first turn.
#[test]
fn light_and_wings() {
    for (id, brightness) in [("BIOLUM1", 8), ("BIOLUM2", 20)] {
        let mut w = powers(&[id, "WINGS_INSECT"]);
        let mut fresh = w.clone();
        let before = w.light_at(p(0));
        let stamina = w.survivor().unwrap().stamina;
        w.use_mutation(id).unwrap();
        w.use_mutation("WINGS_INSECT").unwrap();
        assert_eq!(w.light_at(p(0)), brightness);
        assert_eq!(w.needs().unwrap().hunger, 106);
        assert_eq!(w.survivor().unwrap().stamina, stamina - 100);
        assert_eq!(w.elapsed_moves(), 0);
        restore(&mut fresh, save(&w)).unwrap();
        for actor in [&mut w, &mut fresh] {
            assert_eq!(actor.movement_cost(100, false, false), 75);
            assert_eq!(actor.apply(Step(East)), Outcome::Moved);
            assert_eq!(actor.elapsed_moves(), 75);
            actor.advance_time(25).unwrap();
            assert_eq!(actor.sound_at(p(1)), 60);
            actor.use_mutation("WINGS_INSECT").unwrap();
            actor.use_mutation(id).unwrap();
            assert_eq!(actor.movement_cost(100, false, false), 100);
            assert_eq!(actor.light_at(p(1)), before);
            assert_eq!(actor.elapsed_moves(), 100);
        }
        assert_eq!(save(&w), save(&fresh));
    }
}

/// Stop a hundredth of a second before upkeep. Resuming that save must
/// charge exactly once and preserve the same web as a single long wait.
#[test]
fn web_upkeep_boundary() {
    let id = "WEB_WEAVER";
    let mut w = fields(&[id]);
    let mut fresh = w.clone();
    w.use_mutation(id).unwrap();
    assert_eq!(w.field_at(p(0), Web), 1);
    let n = w.needs().unwrap();
    assert_eq!((n.hunger, n.thirst), (148, 8));
    let mut whole = w.clone();
    whole.advance_time(10_000).unwrap();
    w.advance_time(9_999).unwrap();
    assert_eq!(w.mutation_upkeep_in(id), Some(1));
    restore(&mut fresh, save(&w)).unwrap();
    fresh.advance_time(1).unwrap();
    let n = fresh.needs().unwrap();
    assert_eq!((n.hunger, n.thirst), (217, 16));
    assert_eq!(fresh.mutation_upkeep_in(id), Some(10_000));
    assert_eq!(fresh.field_at(p(0), Web), 3);
    assert_eq!(save(&fresh), save(&whole));
}

/// Exhaust the hydration reserve on a real maintenance tick. The effect
/// should stop automatically, and refused reactivation must be free.
#[test]
fn thirst_switches_web_off() {
    let id = "WEB_WEAVER";
    let mut w = fields(&[id]);
    let mut thirsty = save(&w);
    thirsty["needs"]["thirst"] = json!(471);
    restore(&mut w, thirsty).unwrap();
    w.use_mutation(id).unwrap();
    assert_eq!(w.needs().unwrap().thirst, 479);
    w.advance_time(10_000).unwrap();
    assert_eq!(w.needs().unwrap().thirst, 487);
    assert!(!w.mutation_powered(id));
    let before = save(&w);
    assert!(w.use_mutation(id).is_err());
    assert_eq!(before, save(&w));
}

/// Let a pursuing zombie cross the same corridor with and without silk.
/// The trap should delay its first step without spending the player's turn.
#[test]
fn web_delays_pursuit() {
    let mut w = fields(&["WEB_WEAVER"]);
    w.spawn_zombie(p(2), ZOMBIE).unwrap();
    let mut clear = w.clone();
    w.add_field(p(2), Web, 3).unwrap();
    for actor in [&mut w, &mut clear] {
        actor.apply(Wait);
    }
    assert_eq!(clear.zombies()[0].position, p(1));
    assert_eq!(w.zombies()[0].position, p(2));
    w.advance_time(300).unwrap();
    assert_eq!(w.zombies()[0].position, p(1));
}

/// A bloom charges all three resources and fills a two-tile radius. Its
/// strength and the next random roll must survive a save at zero moves.
#[test]
fn bloom_is_instant_and_local() {
    let id = "M_BLOOM";
    let mut w = fields(&[id]);
    let mut fresh = w.clone();
    w.use_mutation(id).unwrap();
    assert!(!w.mutation_powered(id));
    let n = w.needs().unwrap();
    assert_eq!((n.hunger, n.thirst, n.fatigue), (160, 10, 10));
    for x in 0..=2 {
        assert!((1..=2).contains(&w.field_at(p(x), FungalHaze)));
    }
    assert_eq!(w.field_at(p(3), FungalHaze), 0);
    assert_eq!(w.sound_at(p(0)), 50);
    assert_eq!(w.elapsed_moves(), 0);
    restore(&mut fresh, save(&w)).unwrap();
    for actor in [&mut w, &mut fresh] {
        actor.use_mutation(id).unwrap();
    }
    assert_eq!(save(&w), save(&fresh));
}

/// The two spawn_item actors must create real, persistent material and
/// charge the data-defined cost on each use, without a lingering toggle.
#[test]
fn detachable_rope_and_vine() {
    for (id, item, cost) in [("WEB_ROPE", "rope_30", 30), ("VINES3", "vine_30", 10)] {
        let mut w = powers(&[id]);
        let mut fresh = w.clone();
        w.use_mutation(id).unwrap();
        assert!(!w.mutation_powered(id));
        let n = w.needs().unwrap();
        assert_eq!((n.hunger, n.thirst), (100 + 6 * cost, cost));
        restore(&mut fresh, save(&w)).unwrap();
        assert_eq!(save(&w), save(&fresh));
        assert_eq!(
            fresh
                .inventory()
                .chain(fresh.items_at(p(0)).iter().copied())
                .filter(|(kind, _)| fresh.item_id(*kind) == item)
                .map(|(_, n)| n)
                .sum::<u32>(),
            1
        );
    }
}

/// Eat a real apple before using either vomiting trait. The single action
/// takes one turn and an empty stomach cannot be charged a second time.
#[test]
fn vomit_requires_food() {
    for id in ["NAUSEA", "VOMITOUS"] {
        let mut w = powers(&[id]);
        let apple = w.place_single_by_id(p(1), "apple").unwrap();
        assert!(matches!(w.apply(Consume(apple)), Outcome::Consumed(_)));
        assert!(w.needs().unwrap().stomach_kcal > 0);
        let start = w.elapsed_moves();
        w.use_mutation(id).unwrap();
        assert_eq!(w.elapsed_moves() - start, 100);
        assert_eq!(w.needs().unwrap().stomach_kcal, 0);
        let after = save(&w);
        assert!(w.use_mutation(id).is_err());
        assert_eq!(save(&w), after);
    }
}

/// With a lamp on, retract to trade storage, movement and vision for
/// whole-body protection. A real strike outside the torso must be absorbed.
#[test]
fn shell_protects_limbs_and_blocks_movement() {
    let id = "SHELL2";
    let mut w = powers(&[id]);
    w.enable_combat().unwrap();
    w.apply(ToggleLight);
    assert!(w.can_see(p(3)));
    let storage = w.load().storage_ml;
    w.use_mutation(id).unwrap();
    assert_eq!(w.load().storage_ml + 6000, storage);
    assert!(!w.can_run() && !w.can_see(p(3)) && w.can_see(p(2)));
    assert!(w.walking_route(p(1)).is_none());
    assert_eq!(w.apply(Step(East)), Outcome::Blocked);
    assert!(w.enter_zone("other", Some(bare(real(), false))).is_err());
    w.use_mutation(id).unwrap();
    assert!(w.can_see(p(3)) && w.walking_route(p(1)).is_some());
    w.use_mutation(id).unwrap();
    w.spawn_zombie(p(1), ZOMBIE).unwrap();
    let mut defended = false;
    for _ in 0..30 {
        w.apply(Wait);
        assert_eq!(w.damage_taken(), 0);
        if w.last_hit_part()
            .is_some_and(|part| part != BodyPart::Torso)
            && w.blocked_damage() > 0
        {
            defended = true;
            break;
        }
    }
    assert!(defended);
}

/// Protect both rule sets against forged powered IDs, future activation
/// times, missing field support and injected webs in a passive campaign.
#[test]
fn forged_powers_are_rejected_atomically() {
    let mut w = powers(&["WEB_ROPE", "BIOLUM2", "WEB_WEAVER"]);
    let before = save(&w);
    for changed in [
        json!({"BIOLUM2":1}),
        json!({"WINGS_INSECT":0}),
        json!({"WEB_ROPE":0}),
        json!({"WEB_WEAVER":0}),
        Value::Null,
    ] {
        let mut invalid = before.clone();
        invalid["mutations"]["powered"] = changed;
        assert!(restore(&mut w, invalid).is_err());
        assert_eq!(save(&w), before);
    }
    let mut passive = bare(real(), false);
    passive
        .enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    let before = save(&passive);
    for (kind, key) in [(Web, "fd_web"), (FungalHaze, "fd_fungal_haze")] {
        assert!(passive.add_field(p(0), kind, 1).is_err());
        let mut invalid = before.clone();
        invalid["environment"]["here"]["0"] = json!({key:{"age":0,"intensity":1}});
        assert!(restore(&mut passive, invalid).is_err());
        assert_eq!(save(&passive), before);
    }
}

/// Gain light from an oral dose, turn it on, save, then drink purifier.
/// The lost trait must stop emitting and its old activation must not return.
#[test]
fn purification_removes_a_live_ability() {
    let catalog = Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"mutation","id":"glow","category":["LIGHT"],"active":true,"lumination":[["torso",20]],"hunger":true,"cost":1,"time":100},
        {"type":"COMESTIBLE","id":"dose","comestible_type":"DRINK","phase":"liquid","weight":"250 g","volume":"250 ml","use_action":{"type":"mutagen","mutation_category":"LIGHT"}},
        {"type":"COMESTIBLE","id":"cleanse","copy-from":"dose","use_action":"PURIFIER"},
        {"type":"GENERIC","id":"flask","weight":"5 g","volume":"500 ml","container_data":{"contains":"500 ml","seals":true,"watertight":true}}
    ]).to_string()).unwrap();
    let mut w = bare(&catalog, false);
    w.enable_mutations(&[]).unwrap();
    w.enable_mutation_progression().unwrap();
    let mut legacy = w.clone();
    w.enable_mutation_powers().unwrap();
    let mut fresh = w.clone();
    let dim = w.light_at(p(0));
    for actor in [&mut w, &mut legacy] {
        let dose = bottle(actor, "flask", "dose", 1);
        assert!(matches!(actor.apply(Consume(dose)), Outcome::Consumed(_)));
    }
    assert!(!legacy.has_mutation("glow"));
    w.use_mutation("glow").unwrap();
    assert_eq!(w.light_at(p(0)), 20);
    restore(&mut fresh, save(&w)).unwrap();
    for actor in [&mut w, &mut fresh] {
        let purifier = bottle(actor, "flask", "cleanse", 1);
        assert!(matches!(
            actor.apply(Consume(purifier)),
            Outcome::Consumed(_)
        ));
        assert!(!actor.has_mutation("glow"));
        assert!(!actor.mutation_powered("glow"));
        assert_eq!(actor.light_at(p(0)), dim);
    }
    assert_eq!(save(&w), save(&fresh));
}

/// A full shell cannot close over stored items. With no storage, an
/// instant item-producing mutation leaves the real rope on the ground.
#[test]
fn storage_limits_are_respected() {
    let mut w = powers(&["SHELL2", "WEB_ROPE"]);
    w.set_manual_pickup(true);
    let item = w.map().catalog().item_kind("apple").unwrap();
    let apple = w.give_starting_item(item).unwrap();
    let before = save(&w);
    assert!(w.use_mutation("SHELL2").is_err());
    assert_eq!(save(&w), before);
    assert!(matches!(
        w.apply(crt_core::Action::Drop {
            id: apple,
            count: 1,
            position: p(0)
        }),
        Outcome::Dropped(_)
    ));
    w.use_mutation("SHELL2").unwrap();
    assert_eq!(w.load().storage_ml, 0);
    w.use_mutation("WEB_ROPE").unwrap();
    assert!(w
        .items_at(w.player())
        .iter()
        .any(|&(it, n)| w.item_id(it) == "rope_30" && n == 1));
}
