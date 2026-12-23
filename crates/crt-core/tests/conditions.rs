//! Timed combat states of monsters and the survivor. The numbers follow from
//! BN's effects.json, `effect::decay` and `monster::process_one_effect`.
use crt_core::{
    Binding, Calendar, Catalog, CombatCondition, Dose, DoseOutcome, FieldKind, MapSpec,
    MonsterCondition, Point, SpecialAttack, Survivor, ThermalPart, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

use MonsterCondition::{Blind, Corroding, Deaf, Paralyzed, Slimed};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// A lit floor with a survivor on the west square, at noon.
fn yard(wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.seed_combat(42);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn with(id: &str, x: u16) -> World<'static> {
    let mut w = yard(Wave::CURRENT);
    w.spawn_monster(p(x), id).unwrap();
    w
}

fn hurt(w: &World<'_>) -> u32 {
    let body = w.injuries().unwrap();
    crt_core::BodyPart::ALL
        .into_iter()
        .map(|part| u32::from(body.part(part).max_hp - body.part(part).hp))
        .sum()
}

fn wait(w: &mut World<'_>, moves: u32) {
    w.advance_time(moves).unwrap();
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, state: &Value) -> anyhow::Result<World<'static>> {
    start.restore_snapshot(&serde_json::from_value(state.clone())?, |_| unreachable!())?;
    Ok(start)
}

/// Kind, level and moves left of every state of the first monster.
fn states(w: &World<'_>) -> Vec<(MonsterCondition, u16, u64)> {
    w.monster_conditions(&w.monsters()[0])
        .into_iter()
        .map(|c| (c.kind, c.level, c.remaining_moves))
        .collect()
}

fn give(w: &mut World<'_>, id: &str, seconds: u32, part: Option<&str>) -> DoseOutcome {
    w.take_dose(Dose {
        id,
        seconds,
        part,
        intensity: 0,
    })
    .unwrap()
}

/// Seconds left and level of a survivor effect.
fn left(w: &World<'_>, id: &str) -> Option<(u64, u16)> {
    w.native_modifiers()
        .find(|e| e.id == id)
        .map(|e| (e.remaining_moves / 100, e.intensity))
}

/// BN grows deafness with its time: one level for every 100 s, to 3. Give
/// three doses, let time run and reload on the way. The level follows the time
/// that is left and the state acts in its last second, as the store does.
#[test]
fn survivor_deafness_grows_expires_and_reloads() {
    let mut w = yard(Wave::CURRENT);
    assert_eq!(give(&mut w, "deaf", 90, None), DoseOutcome::Started);
    assert_eq!(left(&w, "deaf"), Some((90, 1)));
    assert_eq!(give(&mut w, "deaf", 60, None), DoseOutcome::Extended);
    assert_eq!(left(&w, "deaf"), Some((150, 2)));
    give(&mut w, "deaf", 60, None);
    assert_eq!(left(&w, "deaf"), Some((210, 3)));
    wait(&mut w, 1_100);
    assert_eq!(left(&w, "deaf"), Some((199, 2)));
    let mut copy = load(yard(Wave::CURRENT), &saved(&w)).unwrap();
    assert_eq!(left(&copy, "deaf"), Some((199, 2)));
    wait(&mut copy, 19_900);
    assert!(left(&copy, "deaf").is_some());
    wait(&mut copy, 100);
    assert_eq!(left(&copy, "deaf"), None);
    let mut w = yard(Wave::CURRENT);
    give(&mut w, "deaf", 100_000, None);
    assert_eq!(left(&w, "deaf"), Some((86_400, 3)));
}

/// The hearing functions that senses and ear protection use. BN scales the
/// loudness by (30 min - time left) / 30 min and hears nothing from level 3.
#[test]
fn hearing_is_read_and_written_through_public_functions() {
    let mut w = yard(Wave::CURRENT);
    assert_eq!((w.deafness(), w.hearing_factor()), (None, 1.));
    w.deafen(90).unwrap();
    let deaf = w.deafness().unwrap();
    assert_eq!((deaf.level, deaf.seconds, deaf.total()), (1, 90, false));
    assert_eq!(w.hearing_factor(), 0.95);
    w.deafen(810).unwrap();
    let deaf = w.deafness().unwrap();
    assert_eq!((deaf.level, deaf.seconds, deaf.total()), (3, 900, true));
    assert_eq!(w.hearing_factor(), 0.5);
    w.deafen(2_700).unwrap();
    assert_eq!(w.hearing_factor(), 0.);
}

/// A survivor of a BN save with these worn items, implants and traits.
fn imported(player: Value) -> World<'static> {
    let mut raw = json!({"turn":43300,"player":{"name":"Doses","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000}});
    for (key, value) in player.as_object().unwrap() {
        raw["player"][key] = value.clone();
    }
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(1)).unwrap();
    w.seed_combat(42);
    w.import_bn_save(&save).unwrap();
    w
}

/// BN keeps acid away from slimy or viscous skin. Dose a survivor with each
/// and without.
#[test]
fn the_body_and_its_gear_refuse_states() {
    let dose = |w: &mut World<'_>, id: &str| give(w, id, 30, None);
    let mut plain = imported(json!({}));
    assert_eq!(dose(&mut plain, "deaf"), DoseOutcome::Started);
    assert_eq!(dose(&mut plain, "corroding"), DoseOutcome::Started);
    for id in ["SLIMY", "VISCOUS"] {
        let mut w = imported(json!({"traits":[id]}));
        assert_eq!(dose(&mut w, "corroding"), DoseOutcome::Immune, "{id}");
    }
}

/// A blind survivor loses distant squares through the last turn of the
/// effect. Five seconds cover turns 1 to 6, and three more make it 9.
#[test]
fn survivor_blindness_lasts_one_turn_longer_than_its_time() {
    for (more, last) in [(0, 599), (3, 899)] {
        let mut w = yard(Wave::CURRENT);
        assert!(w.can_see(p(3)));
        give(&mut w, "blind", 5, None);
        if more > 0 {
            give(&mut w, "blind", more, None);
        }
        assert!(!w.can_see(p(3)));
        assert_eq!(w.blind_moves(), u64::from(last) + 1);
        wait(&mut w, last);
        assert!(!w.can_see(p(3)), "{more}");
        let mut copy = load(yard(Wave::CURRENT), &saved(&w)).unwrap();
        assert_eq!(copy.blind_moves(), 1);
        wait(&mut copy, 1);
        assert!(copy.can_see(p(3)), "{more}");
    }
}

/// Corrosion is kept per body part with a cap of 30 s and five levels, and
/// its damage comes from the dose itself. SLIMY skin refuses it.
#[test]
fn survivor_corrosion_is_a_dose_of_the_store() {
    let mut w = yard(Wave::CURRENT);
    give(&mut w, "corroding", 10, Some("hand_l"));
    assert_eq!(left(&w, "corroding"), Some((10, 3)));
    give(&mut w, "corroding", 30, Some("hand_l"));
    assert_eq!(left(&w, "corroding"), Some((30, 5)));
    assert_eq!(w.corrosion_seconds(ThermalPart::HandL), 30);
    assert_eq!(w.corrosion_seconds(ThermalPart::HandR), 0);
    let mut copy = load(yard(Wave::CURRENT), &saved(&w)).unwrap();
    assert_eq!(copy.corrosion_seconds(ThermalPart::HandL), 30);
    wait(&mut w, 3_100);
    wait(&mut copy, 3_100);
    assert_eq!(saved(&w), saved(&copy));
    assert_eq!(left(&w, "corroding"), None);
    assert!(hurt(&w) > 0);
}

/// Paralysis and slime were already in the store. Extend one with the other
/// and reload, to show that both keep their time.
#[test]
fn survivor_poison_and_slime_reload_with_their_time() {
    let mut w = yard(Wave::CURRENT);
    give(&mut w, "paralyzepoison", 300, None);
    give(&mut w, "paralyzepoison", 300, None);
    give(&mut w, "slimed", 40, None);
    wait(&mut w, 1_000);
    let copy = load(yard(Wave::CURRENT), &saved(&w)).unwrap();
    for id in ["paralyzepoison", "slimed"] {
        assert_eq!(left(&copy, id), left(&w, id), "{id}");
    }
    assert_eq!(left(&copy, "paralyzepoison"), Some((590, 2)));
    wait(&mut w, 3_100);
    assert_eq!(left(&w, "slimed"), None);
}

/// Monster states follow the effect rules of BN: the time adds up with a cap,
/// paralysis gains a level per dose and corrosion and deafness take their level
/// from the time. Save in the middle and compare both games for 40 s.
#[test]
fn monster_states_extend_save_and_expire() {
    let mut w = with("mon_zombie", 9);
    let slot = 0;
    for (kind, seconds) in [(Paralyzed, 300), (Paralyzed, 300), (Slimed, 40)] {
        w.afflict_monster(slot, kind, seconds, 0).unwrap();
    }
    w.afflict_monster(slot, Corroding, 600, 0).unwrap();
    w.afflict_monster(slot, Deaf, 60, 0).unwrap();
    w.afflict_monster(slot, Blind, 4_000, 0).unwrap();
    assert_eq!(
        states(&w),
        [
            (Blind, 1, 180_000),
            (Deaf, 1, 6_000),
            (Paralyzed, 2, 60_000),
            (Slimed, 1, 4_000),
            (Corroding, 5, 3_000),
        ]
    );
    w.bind_monster(slot, Binding::Net).unwrap();
    wait(&mut w, 150);
    let mut copy = load(with("mon_zombie", 9), &saved(&w)).unwrap();
    assert_eq!(states(&copy), states(&w));
    assert_eq!(copy.monsters()[0].bound(), w.monsters()[0].bound());
    for _ in 0..40 {
        wait(&mut w, 100);
        wait(&mut copy, 100);
        assert_eq!(saved(&copy), saved(&w));
        if w.monsters().is_empty() {
            break;
        }
    }
}

/// A bond never runs out and the save keeps what holds the monster. A new
/// bond takes the place of the old one, as BN's tangling shot swaps the item.
/// The zombie has no melee force here, so the draw of 0 alone would free it.
#[test]
fn a_bond_does_not_run_out_and_keeps_its_kind() {
    let mut w = with("mon_zombie", 9);
    assert_eq!(
        w.bind_monster(0, Binding::Loose).unwrap(),
        DoseOutcome::Started
    );
    assert_eq!(
        w.bind_monster(0, Binding::Net).unwrap(),
        DoseOutcome::Extended
    );
    let copy = load(with("mon_zombie", 9), &saved(&w)).unwrap();
    assert_eq!(copy.monsters()[0].bound(), Some(Binding::Net));
    let mut w = copy;
    wait(&mut w, 500);
    assert_eq!(w.monsters()[0].bound(), Some(Binding::Net));
    assert_eq!(w.monsters()[0].position, p(9));
    assert!(w.release_monster(0));
    assert_eq!(w.monsters()[0].bound(), None);
    assert!(saved(&w)["zones"][0]["monsters"][0]["timers"]["state"].is_null());
}

/// BN's immunities: no eyes, no ears, no warm flesh, acid proof.
#[test]
fn monsters_refuse_what_cannot_touch_them() {
    for (id, kind) in [
        ("mon_skitterbot", Paralyzed),
        ("mon_rattlesnake", Paralyzed),
        ("mon_blob", Corroding),
    ] {
        let mut w = with(id, 9);
        assert_eq!(
            w.afflict_monster(0, kind, 30, 0).unwrap(),
            DoseOutcome::Immune,
            "{id}"
        );
        assert_eq!(
            w.afflict_monster(0, Slimed, 30, 0).unwrap(),
            DoseOutcome::Started
        );
    }
}

/// BN's blind monster loses sight but keeps its goal. Let a zombie see the
/// survivor, blind it, and watch it walk on to the seen square. It must also
/// attack a neighbor. A speed of 70 gives a step within two seconds.
#[test]
fn a_blind_monster_walks_on_to_where_it_saw_the_survivor() {
    let mut w = with("mon_zombie", 3);
    wait(&mut w, 100);
    let seen = w.monsters()[0].position;
    w.afflict_monster(0, Blind, 3, 0).unwrap();
    let mut copy = load(with("mon_zombie", 3), &saved(&w)).unwrap();
    for w in [&mut w, &mut copy] {
        wait(w, 300);
        assert!(w.monsters()[0].position.x < seen.x);
    }
    let mut w = with("mon_zombie", 1);
    w.afflict_monster(0, Blind, 60, 0).unwrap();
    wait(&mut w, 2_000);
    assert!(hurt(&w) > 0);
}

/// A state of D seconds still acts in the turn that starts when its time is
/// out. Play that last turn: a zombie blinded before it saw anyone for 3 s
/// stays for four turns, and a zombie slimed for 1 s is slow for two turns
/// (45 + 45 moves make no step, 45 + 70 would).
#[test]
fn a_state_still_acts_in_its_last_turn() {
    let mut control = with("mon_zombie", 3);
    wait(&mut control, 100);
    wait(&mut control, 100);
    assert_ne!(control.monsters()[0].position, p(3));
    for (kind, seconds, turns) in [(Slimed, 1, 2), (Blind, 3, 4)] {
        let mut w = with("mon_zombie", 3);
        w.afflict_monster(0, kind, seconds, 0).unwrap();
        for turn in 1..=turns {
            wait(&mut w, 100);
            assert_eq!(w.monsters()[0].position, p(3), "{kind:?} {turn}");
            w = load(with("mon_zombie", 3), &saved(&w)).unwrap();
        }
        for _ in 0..3 {
            wait(&mut w, 100);
        }
        assert_ne!(w.monsters()[0].position, p(3), "{kind:?}");
    }
}

/// A tied monster neither attacks from the next square nor walks.
/// The control shows that the same zombie hurts within the same time.
#[test]
fn a_tied_monster_does_nothing() {
    let mut control = with("mon_zombie", 1);
    wait(&mut control, 1_000);
    assert!(hurt(&control) > 0);
    for x in [1, 3] {
        let mut w = with("mon_zombie", x);
        w.bind_monster(0, Binding::Bolas).unwrap();
        while w.monsters()[0].bound().is_some() && w.elapsed_moves() < 1_000 {
            wait(&mut w, 100);
            assert_eq!(w.monsters()[0].position, p(x));
            assert_eq!(hurt(&w), 0);
        }
    }
}

/// A yard whose monsters use their specials and guns.
fn armed(id: &str, x: u16) -> World<'static> {
    seeded(id, x, 42)
}

/// The attack rules take their dice from the seed when they are switched on.
fn seeded(id: &str, x: u16, seed: u64) -> World<'static> {
    let mut w = yard(Wave::CURRENT);
    w.seed_combat(seed);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    // A shot at the survivor asks for their height.
    w.enable_mobility(0).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.spawn_monster(p(x), id).unwrap();
    w
}

/// BN fires specials and guns before the monster pulls at its bonds, and only
/// the leap tests them. Tie a spitter and a gunner three squares away and a
/// leaper: the first two still hurt the survivor, and none of them moves.
#[test]
fn a_tied_monster_still_spits_and_shoots_but_does_not_leap() {
    for (id, x, hurts) in [
        ("mon_zombie_spitter", 1, true),
        ("mon_feral_labsecurity_9mm", 3, true),
        ("mon_zombie_hunter", 3, false),
    ] {
        // Twenty games, as a shot can miss.
        let hit = (0..20).any(|seed| {
            let mut w = armed(id, x);
            w.seed_combat(seed);
            w.bind_monster(0, Binding::Bolas).unwrap();
            for _ in 0..12 {
                wait(&mut w, 100);
                if w.monsters()[0].bound().is_none() || hurt(&w) > 0 {
                    break;
                }
                assert_eq!(w.monsters()[0].position, p(x), "{id}");
            }
            hurt(&w) > 0
        });
        assert_eq!(hit, hurts, "{id}");
    }
}

/// A tied monster pays a special attack even when it has too few moves, so it
/// owes the rest. Let a tied spitter attack, save and load while it still owes,
/// and compare the debt.
#[test]
fn a_move_debt_of_a_tied_special_reloads() {
    let mut w = armed("mon_zombie_spitter", 3);
    w.bind_monster(0, Binding::Bolas).unwrap();
    for _ in 0..12 {
        wait(&mut w, 100);
        if w.monsters()[0].move_debt_hundredths() > 0 {
            break;
        }
    }
    let debt = w.monsters()[0].move_debt_hundredths();
    assert!(debt > 0);
    let copy = load(armed("mon_zombie_spitter", 3), &saved(&w)).unwrap();
    assert_eq!(copy.monsters()[0].move_debt_hundredths(), debt);
    // Cut free, it still owes, and a save keeps that until it is paid.
    let mut free = copy;
    assert!(free.release_monster(0));
    let mut free = load(armed("mon_zombie_spitter", 3), &saved(&free)).unwrap();
    assert_eq!(free.monsters()[0].move_debt_hundredths(), debt);
    for _ in 0..12 {
        wait(&mut free, 100);
    }
    let timers = &saved(&free)["zones"][0]["monsters"][0]["timers"];
    assert!(timers["state"]["conditions"].is_null(), "{timers}");
}

/// Whether the monster has used `kind` once: the attack then has a cooldown.
fn used(w: &World<'_>, kind: SpecialAttack) -> bool {
    w.monsters()[0].special_ready_at(kind).is_some()
}

/// BN's lunge from afar starts in one turn of five and else stays ready. Tie
/// thirty lungers three squares away and count who used it in the first turn.
#[test]
fn a_tied_monster_seldom_lunges_from_afar() {
    let lunged = (0..30)
        .filter(|&seed| {
            let mut w = seeded("mon_irradiated_wanderer_1", 3, seed);
            w.bind_monster(0, Binding::Bolas).unwrap();
            wait(&mut w, 100);
            used(&w, SpecialAttack::Lunge)
        })
        .count();
    assert!((1..15).contains(&lunged), "{lunged}");
}

/// BN removes paralysis when its last turn ends, so a dose at that very move
/// starts a new effect at level one and does not add to the old level.
#[test]
fn a_dose_after_the_last_turn_starts_again() {
    let mut w = with("mon_zombie", 9);
    w.afflict_monster(0, Paralyzed, 1, 5).unwrap();
    wait(&mut w, 200);
    let again = w.afflict_monster(0, Paralyzed, 60, 0).unwrap();
    assert_eq!(again, DoseOutcome::Started);
    assert_eq!(states(&w), [(Paralyzed, 1, 6_000)]);
}

/// BN frees snakes, blobs and robots at once, but the turn is lost.
#[test]
fn some_bodies_slip_every_bond() {
    for id in ["mon_rattlesnake", "mon_blob", "mon_skitterbot"] {
        let mut w = with(id, 9);
        w.bind_monster(0, Binding::Bolas).unwrap();
        wait(&mut w, 100);
        assert_eq!(w.monsters()[0].bound(), None, "{id}");
        assert_eq!(w.monsters()[0].position, p(9), "{id}");
    }
}

/// Acid on a monster ticks before it acts and can kill it. The kill is not
/// the survivor's. Ten doses of 30 s give about ten damage each.
#[test]
fn corrosion_kills_without_credit_to_the_survivor() {
    let mut w = with("mon_dog", 9);
    for _ in 0..600 {
        if w.monsters().is_empty() {
            break;
        }
        w.afflict_monster(0, Corroding, 30, 0).unwrap();
        wait(&mut w, 100);
    }
    assert!(w.monsters().is_empty());
    assert_eq!(w.damage_dealt(), 0);
}

/// Edit a save in ways that play cannot produce. A campaign of an earlier
/// release must refuse even a possible state.
#[test]
fn impossible_states_are_refused() {
    let mut w = with("mon_zombie", 9);
    w.afflict_monster(0, Blind, 1_800, 0).unwrap();
    let good = saved(&w);
    assert!(load(with("mon_zombie", 9), &good).is_ok());
    let slot = "/zones/0/monsters/0/timers/state/conditions";
    for (path, value) in [
        ("/rows/blind/until", json!(180_100)),
        ("/rows/blind/until", json!(150)),
        ("/rows/blind/level", json!(2)),
        ("/rows/blind/level", json!(0)),
        ("/rows/blind/from", json!(1)),
        ("/rules", json!(1)),
        ("/rows", json!({})),
    ] {
        let mut broken = good.clone();
        *broken.pointer_mut(&format!("{slot}{path}")).unwrap() = value;
        assert!(load(with("mon_zombie", 9), &broken).is_err(), "{path}");
    }
}

/// A campaign of 0.209.0 gets none of the new effects or monster states, and
/// its saves hold no trace of them.
#[test]
fn an_older_campaign_gets_no_new_state() {
    let mut w = yard(older());
    w.spawn_monster(p(9), "mon_zombie").unwrap();
    for id in ["blind", "deaf", "corroding"] {
        let dose = Dose {
            id,
            seconds: 9,
            ..Default::default()
        };
        assert!(w.take_dose(dose).is_err(), "{id}");
    }
    assert!(w.afflict_monster(0, Slimed, 9, 0).is_err());
    assert!(w.bind_monster(0, Binding::Net).is_err());
    assert!(w.entangle_survivor().is_err());
    wait(&mut w, 500);
    assert!(saved(&w)["zones"][0]["monsters"][0]["timers"]["state"].is_null());
}

/// New acid contacts of the survivor go into the effect store; an earlier
/// campaign keeps the old timer. Stand in a thick acid field until it sticks.
#[test]
fn acid_contact_uses_the_store_only_under_the_new_rules() {
    for wave in [Wave::CURRENT, older()] {
        let mut w = yard(wave);
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.add_field(p(0), FieldKind::Acid, 3).unwrap();
        wait(&mut w, 300);
        let dosed = w.native_modifiers().any(|e| e.id == "corroding");
        assert_eq!(dosed, wave == Wave::CURRENT);
        let timers = ThermalPart::ALL.map(|part| w.corrosion_seconds(part));
        assert!(timers.iter().any(|&t| t > 0));
    }
}

/// A net cannot tie a person: a turn on the ground and 3 to 8 s of stun.
#[test]
fn a_net_fells_and_stuns_the_survivor() {
    for seed in 0..12 {
        let mut w = yard(Wave::CURRENT);
        w.seed_combat(seed);
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        assert!(w.entangle_survivor().unwrap());
        let left = w.combat_conditions();
        assert_eq!(left[&CombatCondition::Downed], 100);
        let stun = left[&CombatCondition::Dazed];
        assert!((300..=800).contains(&stun) && stun % 100 == 0, "{stun}");
    }
}

/// A blind monster finds the survivor by sound, and a deaf one does not. The
/// survivor shouts six squares away, out of the sight of a blinded zombie.
#[test]
fn hearing_leads_a_blind_monster_but_not_a_deaf_one() {
    for (deaf, moves) in [(false, true), (true, false)] {
        let mut w = yard(Wave::CURRENT);
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w.spawn_monster(p(9), "mon_zombie").unwrap();
        w.afflict_monster(0, Blind, 60, 0).unwrap();
        if deaf {
            w.afflict_monster(0, Deaf, 60, 0).unwrap();
        }
        w.apply(crt_core::Action::Shout);
        wait(&mut w, 200);
        assert_eq!(w.monsters()[0].position != p(9), moves, "deaf {deaf}");
    }
}

/// Without a sound a blind zombie still finds a survivor by smell. Three
/// squares away it cannot see him, so it can only follow the scent.
#[test]
fn scent_leads_a_blind_monster() {
    let mut w = yard(Wave::CURRENT);
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w.spawn_monster(p(3), "mon_zombie").unwrap();
    w.afflict_monster(0, Blind, 1_800, 0).unwrap();
    assert!(w.scent_at(p(3)) > 0);
    for _ in 0..60 {
        wait(&mut w, 100);
        if hurt(&w) > 0 {
            break;
        }
    }
    assert!(hurt(&w) > 0, "{:?}", w.monsters()[0].position);
}
