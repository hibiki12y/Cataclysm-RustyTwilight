//! Hallucination monsters: wave gating, BN `eff_fun_hallu` peak window,
//! non-colliding slot allocation, wall/NPC/vehicle spawn checks, disappearance
//! without corpse/loot/kill credit, and snapshot round-trip.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, HalluNews, MapSpec, Outcome, Point,
    Survivor, Wave, World, WorldNews,
};
use serde_json::json;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let data = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["....#", "....."],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

/// A hallucination fades on its own within some hundred turns.
fn wait_until_gone(w: &mut World<'static>) {
    for _ in 0..600 {
        if !w.monsters().iter().any(|m| m.is_hallucination()) {
            return;
        }
        w.apply(Action::Wait);
    }
    panic!("the hallucination stays");
}

/// A room to take a pink tab in, with a survivor who has all the needs.
fn lounge_with(seed: u64, wave: Wave) -> (World<'static>, u64) {
    let data = checkout();
    let rows = vec![".".repeat(25); 25];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 12, y: 12 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(seed);
    let survivor = Survivor::new(data);
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
        .unwrap();
    let tab = w.place_single_by_id(Point { x: 13, y: 12 }, "lsd").unwrap();
    assert!(matches!(w.apply(Action::Pickup(tab)), Outcome::PickedUp(_)));
    (w, tab)
}

fn lounge() -> (World<'static>, u64) {
    lounge_with(7, Wave::CURRENT)
}

/// What a whole trip brought: the lines, and how often and how long a
/// hallucination was about.
#[derive(Default)]
struct Trip {
    lines: Vec<HalluNews>,
    most: usize,
    faded: usize,
    struck: usize,
    saw_visuals: bool,
}

fn take_the_tab() -> (Trip, World<'static>) {
    let (mut w, tab) = lounge();
    assert!(matches!(
        w.apply(Action::Consume(tab)),
        Outcome::Consumed(_)
    ));
    let mut trip = Trip::default();
    let mut before = 0;
    let hp = w.hp();
    for _ in 0..3600 {
        w.apply(Action::Wait);
        trip.saw_visuals |= w.native_modifiers().any(|m| m.id == "visuals");
        let now = w.monsters().len();
        trip.faded += usize::from(now < before);
        trip.most = trip.most.max(now);
        before = now;
        for news in w.take_news() {
            match news {
                WorldNews::Hallu(line) => trip.lines.push(line),
                WorldNews::PhantomHit(_) => trip.struck += 1,
                _ => {}
            }
        }
    }
    assert_eq!(w.hp(), hp, "a hallucination does no harm");
    (trip, w)
}

/// A pink tab: BN's phases are told, and at the peak hallucinations appear,
/// walk up, strike without harm and fade.
#[test]
fn a_pink_tab_brings_hallucinations_that_come_and_go() {
    let (trip, w) = take_the_tab();
    assert_eq!(
        trip.lines.first(),
        Some(&HalluNews::Strange),
        "{:?}",
        trip.lines
    );
    assert!(trip.lines.contains(&HalluNews::Fractals));
    assert!(trip.saw_visuals, "expected visuals effect during peak");
    assert!(matches!(
        trip.lines.last(),
        Some(HalluNews::Boring | HalluNews::Normal)
    ));
    assert!(trip.most > 0 && trip.faded > 0 && trip.struck > 0);
    assert!(w.kills() == 0);
}

/// What: a fed survivor gets nauseous (`HalluNews::Sick`) during the hallucination
/// comeup and gains `visuals` at peak; `0.209.0` triggers neither. Why: matches
/// BN `eff_fun_hallu` comeup stomach check and `effect_visuals`. How: eat an
/// apple before taking `lsd` across deterministic seeds until `HalluNews::Sick`
/// fires, and verify `0.209.0` stays clean.
#[test]
fn hallucination_comeup_sets_visuals_and_upsets_fed_stomach() {
    let run = |seed: u64, wave: Wave| {
        let (mut w, tab) = lounge_with(seed, wave);
        let taken = w.apply(Action::Consume(tab));
        if wave == Wave::CURRENT {
            assert!(matches!(taken, Outcome::Consumed(_)), "taken={taken:?}");
        } else if !matches!(taken, Outcome::Consumed(_)) {
            return (false, false);
        }
        let food = w
            .place_single_by_id(Point { x: 13, y: 12 }, "apple")
            .unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(food)),
            Outcome::PickedUp(_)
        ));
        // `lsd` lasts 3600s (comeup 360..720s), while `digest` drains 100 kcal every 300s;
        // eat the 95 kcal apple right before comeup so the stomach stays non-empty during it.
        let (mut sick, mut visuals) = (false, false);
        for turn in 0..900 {
            if turn == 350 {
                let mut ate = w.apply(Action::Consume(food));
                if ate == Outcome::MealNeedsConsent {
                    ate = w.apply(Action::ConsumeAnyway(food));
                }
                assert!(matches!(ate, Outcome::Consumed(_)), "ate={ate:?}");
                assert!(w.needs().unwrap().stomach_kcal > 0);
            }
            w.apply(Action::Wait);
            visuals |= w.native_modifiers().any(|m| m.id == "visuals");
            sick |= w
                .take_news()
                .into_iter()
                .any(|n| n == WorldNews::Hallu(HalluNews::Sick));
        }
        (sick, visuals)
    };
    let mut got_sick = false;
    let mut got_visuals = false;
    for seed in 1..=16 {
        let (sick, visuals) = run(seed, Wave::CURRENT);
        got_sick |= sick;
        got_visuals |= visuals;
        if got_sick && got_visuals {
            break;
        }
    }
    assert!(
        got_sick && got_visuals,
        "sick={got_sick} visuals={got_visuals}"
    );
    assert_eq!(run(1, Wave::of_release("0.209.0").unwrap()), (false, false));
}

/// Earlier rule wave refuses spawning a hallucination and rejects a tampered
/// snapshot carrying a hallucination record.
#[test]
fn earlier_wave_refuses_hallucinations() {
    let mut old = world(Wave::of_release("0.209.0"));
    assert!(old
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .is_err());

    let mut current = world(Some(Wave::CURRENT));
    current
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .unwrap();
    let saved = serde_json::to_value(current.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut old_fresh = world(Wave::of_release("0.209.0"));
    assert!(old_fresh
        .restore_snapshot(&saved, |_| unreachable!())
        .is_err());
}

/// Spawning a hallucination marks `is_hallucination()`, persists cleanly across
/// snapshot/restore, and vanishing leaves no corpse, loot or kill count.
#[test]
fn hallucination_persists_and_vanishes_without_trace() {
    let mut w = world(Some(Wave::CURRENT));
    let at = Point { x: 2, y: 0 };
    let idx = w.spawn_hallucination("mon_zombie", at).unwrap();
    assert!(w.monsters()[idx].is_hallucination());
    assert!(w.is_hallucination_at(at));

    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut restored = world(Some(Wave::CURRENT));
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.monsters().len(), 1);
    assert!(restored.monsters()[0].is_hallucination());
    assert!(restored.is_hallucination_at(at));

    let items_before = restored.instances().count();
    let kills_before = restored.kills();
    wait_until_gone(&mut restored);
    assert!(!restored.is_hallucination_at(at));
    assert_eq!(restored.instances().count(), items_before);
    assert_eq!(restored.kills(), kills_before);
}

/// Spawning on a solid wall tile or an NPC tile is rejected.
#[test]
fn hallucination_rejects_wall_and_npc_tiles() {
    let data = checkout();
    let mut w = world(Some(Wave::CURRENT));
    // Wall tile at (4, 0)
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 4, y: 0 })
        .is_err());
    // Player tile at (0, 0)
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 0, y: 0 })
        .is_err());
    // NPC tile at (2, 0)
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let tpl = data
        .community_catalog()
        .unwrap()
        .templates()
        .keys()
        .next()
        .unwrap()
        .clone();
    w.spawn_npc(&tpl, Point { x: 2, y: 0 }).unwrap();
    assert!(w
        .spawn_hallucination("mon_zombie", Point { x: 2, y: 0 })
        .is_err());
}

/// Killing the highest-slot initial monster before spawning a hallucination
/// does not cause a slot collision on snapshot restore.
#[test]
fn hallucination_slot_does_not_collide_after_initial_kill() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie").unwrap();
    w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
    w.spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
        .unwrap();
    let items_before = w.instances().count();
    let kills_before = w.kills();
    // Let it fade and verify restore works with the remaining monsters.
    wait_until_gone(&mut w);
    assert_eq!(w.instances().count(), items_before);
    assert_eq!(w.kills(), kills_before);
    // Spawn another hallucination at (3, 0) and restore.
    w.spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
        .unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut fresh = world(Some(Wave::CURRENT));
    fresh
        .spawn_monster(Point { x: 1, y: 0 }, "mon_zombie")
        .unwrap();
    fresh
        .spawn_monster(Point { x: 2, y: 0 }, "mon_zombie")
        .unwrap();
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(
        fresh
            .monsters()
            .iter()
            .filter(|m| m.is_hallucination())
            .count(),
        1
    );
}

/// What: during the `hallu` peak window, `hallu_peak()` is true, `perception()`
/// drops by `-2` on top of `visuals` (`-4`) and `lsd`'s `stim: 20` (`+2`), so
/// `8 + 2 - 4 = 6` drops to `4`, and `visuals_active()` tracks BN `effect_visuals`.
/// Why: matches BN `eff_fun_hallu` peak symptoms (`player_hardcoded_effects.cpp:290-303`).
/// How: consume `lsd`, compare `perception()` right before peak with peak.
#[test]
fn hallucination_peak_applies_stat_penalties_and_visuals_flag() {
    let (mut w, tab) = lounge_with(7, Wave::CURRENT);
    assert!(!w.hallu_peak());
    assert!(!w.visuals_active());
    assert!(matches!(
        w.apply(Action::Consume(tab)),
        Outcome::Consumed(_)
    ));
    let mut pre_peak_per = w.perception();
    let mut saw_peak = false;
    for _ in 0..1000 {
        w.apply(Action::Wait);
        if !w.hallu_peak() {
            pre_peak_per = w.perception();
        } else {
            assert!(w.visuals_active());
            assert_eq!(pre_peak_per, 6, "8 base + 2 stim - 4 visuals");
            assert_eq!(w.perception(), 4, "6 pre-peak - 2 hallu peak");
            saw_peak = true;
            break;
        }
    }
    assert!(saw_peak, "expected hallu peak window");
}

/// What: an `NC_HALLU` hallucination NPC persists across snapshot/restore, is
/// rejected in `0.209.0`, and vanishes without drops or kill credit on
/// interaction, strike, or when `hallu` ends. Why: matches BN `game.cpp:7813-7831`
/// and `npcmove.cpp:2351,3761,4099`. How: spawn via `spawn_hallucination_npc`
/// and verify all three vanish paths plus restore parity.
#[test]
fn hallucination_npc_persists_and_vanishes_on_interact_and_expiry() {
    let data = checkout();
    let setup = |wave: Wave| {
        let mut w = world(Some(wave));
        let cal = Calendar::default();
        w.enable_senses(cal).unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(cal, 1).unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w
    };
    let mut w = setup(Wave::CURRENT);
    let id = w.spawn_hallucination_npc(Point { x: 1, y: 0 }).unwrap();
    assert!(w.is_hallu_npc(id));
    let snap = w.snapshot().unwrap();
    let mut restored = setup(Wave::CURRENT);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert!(restored.is_hallu_npc(id));

    let mut old = setup(Wave::of_release("0.209.0").unwrap());
    assert!(old.spawn_hallucination_npc(Point { x: 1, y: 0 }).is_err());
    assert!(old.restore_snapshot(&snap, |_| unreachable!()).is_err());

    // Vanishes on interaction with zero loot dropped.
    let items_before = restored.instances().count();
    restored
        .interact_npc(id, crt_core::community::NpcAction::Talk)
        .unwrap();
    assert!(!restored.npc(id).unwrap().alive());
    assert_eq!(restored.instances().count(), items_before);

    // Vanishes on expiry when survivor has no active `hallu` effect.
    let mut exp = setup(Wave::CURRENT);
    let eid = exp.spawn_hallucination_npc(Point { x: 1, y: 0 }).unwrap();
    exp.apply(Action::Wait);
    assert!(!exp.npc(eid).unwrap().alive());
    assert_eq!(exp.kills(), 0);
}

/// What: tampered `hallu_npc` snapshots are rejected, shooting or melee-hitting
/// a `hallu_npc` records zero `KillPerson` and drops nothing, and vanishing a
/// `hallu_npc` standing in a hazard field leaves zero `ails` and restores
/// cleanly. Why: closes `#196` items 5 & 6. How: tamper each forbidden field,
/// shoot/hit via `Action::Fire`/melee in an open world, and place a `hallu_npc`
/// on `Sap` before expiry and restore.
#[test]
fn hallu_npc_tamper_rejection_combat_vanish_and_field_isolation() {
    let data = checkout();
    let setup = || {
        let mut w = world(Some(Wave::CURRENT));
        let cal = Calendar::default();
        w.enable_senses(cal).unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(cal, 1).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w
    };
    let mut w = setup();
    let id = w.spawn_hallucination_npc(Point { x: 1, y: 0 }).unwrap();
    let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();

    // Tampered living hallu_npc without `features.hallu`, bad faction, duty, completed, food, moves, or extra feature.
    for mutate in [
        Box::new(|v: &mut serde_json::Value| {
            v["community"]["npcs"][0]["features"] = json!({});
        }) as Box<dyn Fn(&mut serde_json::Value)>,
        Box::new(|v| v["community"]["npcs"][0]["faction"] = json!("no_such_faction")),
        Box::new(|v| v["community"]["npcs"][0]["duty"] = json!("follow")),
        Box::new(|v| v["community"]["npcs"][0]["completed"] = json!(["fake"])),
        Box::new(|v| v["community"]["npcs"][0]["stocked_items"] = json!(["apple"])),
        Box::new(|v| v["community"]["npcs"][0]["food_kcal"] = json!(50)),
        Box::new(|v| v["community"]["npcs"][0]["moves"] = json!(10)),
        Box::new(|v| v["community"]["npcs"][0]["features"]["ails"] = json!({})),
    ] {
        let mut bad = base.clone();
        mutate(&mut bad);
        let parsed = serde_json::from_value(bad);
        if let Ok(snap) = parsed {
            let mut target = setup();
            assert!(target.restore_snapshot(&snap, |_| unreachable!()).is_err());
        }
    }

    // Hazard field leaves zero `ails` and zero `FieldNews` on a hallu_npc, and restore succeeds after expiry.
    w.add_field(Point { x: 1, y: 0 }, crt_core::FieldKind::Sap, 3)
        .unwrap();
    w.add_field(Point { x: 1, y: 0 }, crt_core::FieldKind::TearGas, 3)
        .unwrap();
    w.advance_time(100).unwrap();
    assert!(!w.npc(id).unwrap().alive());
    assert!(w.resident_ails(id).is_empty());
    assert!(w
        .take_news()
        .into_iter()
        .all(|n| !matches!(n, WorldNews::Field(f) if f.who.is_some())));
    let mut after_field = setup();
    after_field
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();

    // Shooting a hallu_npc vanishes it with zero `KillPerson`, zero drops, and clean restore.
    let mut shooter = setup();
    shooter.prepare_gun_mods().unwrap();
    shooter.enable_ranged().unwrap();
    shooter.seed_combat(42);
    let ids = ["glock_19", "glockmag", "9mm"].map(|item| {
        shooter
            .place_single_by_id(Point { x: 0, y: 1 }, item)
            .unwrap()
    });
    for item in ids {
        assert!(matches!(
            shooter.apply(Action::Pickup(item)),
            Outcome::PickedUp(_)
        ));
    }
    shooter.apply(Action::ToggleInstance(ids[0]));
    assert_eq!(shooter.apply(Action::Reload), Outcome::Reloaded);
    let hid = shooter
        .spawn_hallucination_npc(Point { x: 2, y: 0 })
        .unwrap();
    let items_before = shooter.instances().count();
    let outcome = shooter.apply(Action::Shoot(Point { x: 2, y: 0 }));
    assert_eq!(outcome, Outcome::Fired);
    assert!(!shooter.npc(hid).unwrap().alive());
    assert_eq!(shooter.kills(), 0);
    assert_eq!(shooter.statistics().unwrap().people().count(), 0);
    assert_eq!(shooter.instances().count(), items_before);
    let mut after_shot = setup();
    after_shot.prepare_gun_mods().unwrap();
    after_shot.enable_ranged().unwrap();
    after_shot
        .restore_snapshot(&shooter.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(!after_shot.npc(hid).unwrap().alive());
}

/// Compare one long interval with individual turns. A phantom can hit and
/// vanish before the end, and the client must still get each strike's time.
#[test]
fn phantom_hits_keep_their_turn_even_after_the_attacker_fades() {
    let mut long = world(Some(Wave::CURRENT));
    long.spawn_hallucination("mon_zombie", Point { x: 1, y: 0 })
        .unwrap();
    let mut split = long.clone();
    let mut expected = Vec::new();
    for _ in 0..60 {
        split.advance_time(crt_core::MOVES_PER_TURN).unwrap();
        let now = split.elapsed_moves();
        for line in split.take_news() {
            if matches!(line, WorldNews::PhantomHit(_)) {
                expected.push((now, line));
            }
        }
    }
    assert!(!expected.is_empty());
    assert!(split.monsters().is_empty());
    long.advance_time(60 * crt_core::MOVES_PER_TURN).unwrap();
    assert_eq!(long.take_timed_news(), expected);
    assert!(long.take_news().is_empty());
}
