//! Implants that act once, chosen on the powers screen as a player does it.

use super::*;
use crate::controls::PowersPage;

/// A walled room in the newest rules with the implants and two monsters' room.
fn room(implants: &[&str], power: u64, monsters: &[u16]) -> Mission<'static> {
    let mut game = campaign(None).mission;
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_with_maps(&root).unwrap().0;
        data.enable_implant_rules();
        data
    });
    let mut rows = vec![".".repeat(24); 24];
    rows[10] = "..........@#............".replace('@', ".");
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows, "fill_ter": "t_dirt",
        "terrain": {".": "t_dirt", "#": "t_wall"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.seed_combat(42);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_needs().unwrap();
    // Spawned before the senses start, so that they are seen at once.
    for &x in monsters {
        world
            .spawn_monster(Point { x, y: 10 }, "mon_zombie")
            .unwrap();
    }
    world.enable_monster_tactics().unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_lifecycle(42).unwrap();
    world
        .enable_senses(crt_core::Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    world.enable_mutations(&[]).unwrap();
    let mut all = vec!["bio_power_storage_mkII"; 4];
    all.extend_from_slice(implants);
    world.enable_bionics(&all, power).unwrap();
    game.world = world;
    game
}

/// The keys that open the implant page on the row of `id`.
fn choose(s: &mut Session, id: &str) {
    let row = 1 + s
        .mission
        .world
        .installed_bionics()
        .position(|(b, _)| b.id == id)
        .unwrap();
    s.replay(&format!("0b{row}")).unwrap();
    assert_eq!(s.powers.page, PowersPage::Implants);
}

fn state(w: &World) -> serde_json::Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The recorded keys give the same world again.
fn replayed(initial: Mission<'static>, s: &Session) {
    let mut same = Session::new(initial);
    same.replay(s.commands()).unwrap();
    assert_eq!(state(&same.mission.world), state(&s.mission.world));
}

/// What: `.` on a teleport implant moves the survivor. Why: the rule had no
/// caller, so a player could not use it. How: choose the row, check both
/// languages and sizes, press `.` and replay the keys.
#[test]
fn a_teleport_runs_from_the_powers_screen() {
    let initial = room(&["bio_teleport"], 400_000, &[]);
    let mut s = Session::new(initial.clone());
    choose(&mut s, "bio_teleport");
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("발동", "Use")), "{screen}");
    });
    let before = s.mission.world.player();
    s.key('.').unwrap();
    assert_ne!(s.mission.world.player(), before);
    assert_eq!(s.mission.world.bionic_power_j(), 150_000);
    replayed(initial, &s);
}

/// What: a wall is crossed in the direction that h/l/u/n chose. Why: BN asks
/// for an adjacent square. How: without a direction `.` is refused and
/// changes nothing; with `l` the survivor lands beyond the wall.
#[test]
fn probability_travel_asks_for_a_direction() {
    let initial = room(&["bio_probability_travel"], 400_000, &[]);
    let mut s = Session::new(initial.clone());
    choose(&mut s, "bio_probability_travel");
    let before = state(&s.mission.world);
    assert!(s.key('.').is_err());
    assert_eq!(state(&s.mission.world), before);
    s.key('l').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("목표 11,10", "Target 11,10")),
            "{screen}"
        );
    });
    s.key('.').unwrap();
    assert_eq!(s.mission.world.player(), Point { x: 12, y: 10 });
    replayed(initial, &s);
}

/// What: the laser and the lightning shoot the listed or aimed monster. Why:
/// BN aims its built-in guns. How: cycle to a monster with `;`, fire, and see
/// it hurt and the power paid.
#[test]
fn bionic_guns_shoot_the_chosen_monster() {
    for (id, cost) in [("bio_laser", 10_000), ("bio_chain_lightning", 50_000)] {
        let initial = room(&[id], 100_000, &[6]);
        let mut s = Session::new(initial.clone());
        choose(&mut s, id);
        let hp = s.mission.world.monsters()[0].hp;
        assert!(s.key('.').is_err(), "the survivor is not a target");
        s.key(';').unwrap();
        s.key('.').unwrap();
        assert!(s
            .mission
            .world
            .monsters()
            .first()
            .map_or(true, |m| m.hp < hp));
        assert_eq!(s.mission.world.bionic_power_j(), 100_000 - cost);
        replayed(initial, &s);
    }
}

/// What: the one-shot devices around the survivor act from the screen. Why:
/// none of them had a caller. How: run each and check its cost; the time
/// freeze then pays for a step, also after a save and load in between.
#[test]
fn area_devices_and_time_freeze_run_from_the_screen() {
    let initial = room(
        &[
            "bio_flashbang",
            "bio_shockwave",
            "bio_magnet",
            "bio_time_freeze",
        ],
        900_000,
        &[9],
    );
    let mut s = Session::new(initial.clone());
    for (id, cost) in [
        ("bio_shockwave", 250_000),
        ("bio_flashbang", 10_000),
        ("bio_magnet", 10_000),
    ] {
        let power = s.mission.world.bionic_power_j();
        choose(&mut s, id);
        s.key('.').unwrap();
        assert_eq!(s.mission.world.bionic_power_j(), power - cost, "{id}");
    }
    let power = s.mission.world.bionic_power_j();
    choose(&mut s, "bio_time_freeze");
    s.key('.').unwrap();
    let frozen = s.mission.world.time_freeze_moves();
    assert_eq!(u64::from(frozen), (power - 50_000) / 1000);
    assert_eq!(s.mission.world.bionic_power_j(), 0);

    let saved = s.mission.world.snapshot().unwrap();
    let mut loaded = initial.world.clone();
    loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    s.mission.world = loaded;
    let clock = s.mission.world.elapsed_moves();
    s.key('.').unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), clock);
    assert!(s.mission.world.time_freeze_moves() < frozen);
    replayed(initial, &s);
}

/// What: each `bio_ads` shutdown warning reaches the message log in both
/// Korean and English. Why: BN prints separate messages for interrupted,
/// depleted, and shorted shutdowns. How: trigger each state on the survivor
/// and inspect `view::messages::news`.
#[test]
fn ads_power_down_messages_appear_in_both_languages() {
    let mut s = Session::new(room(&["bio_ads"], 200_000, &[]));
    let cases = [
        (
            0_u32,
            10_u16,
            "방어막이 방해받아 ADS가 꺼짐",
            "ADS is interrupted and powers down",
        ),
        (
            100_u32,
            24_u16,
            "방어막이 지직거리며 ADS가 꺼짐",
            "Forcefield crackles; the ADS powers down",
        ),
        (
            100_u32,
            40_u16,
            "방어막이 깨지며 역류로 ADS가 합선됨",
            "Forcefield shatters; feedback shorts the ADS",
        ),
    ];
    for (charge_moves, damage, ko, en) in cases {
        s.mission.world.clear_action_feedback();
        s.mission.world.set_bionic("bio_ads", true).unwrap();
        if charge_moves > 0 {
            s.mission.world.advance_time(charge_moves).unwrap();
        }
        s.mission
            .world
            .injure(crt_core::BodyPart::Torso, damage)
            .unwrap();
        let news = crate::view::messages::news(&s, true, false);
        assert!(
            news.iter().any(|m| m.text(Language::Ko) == ko),
            "missing Korean message: {ko}"
        );
        assert!(
            news.iter().any(|m| m.text(Language::En) == en),
            "missing English message: {en}"
        );
    }
}
