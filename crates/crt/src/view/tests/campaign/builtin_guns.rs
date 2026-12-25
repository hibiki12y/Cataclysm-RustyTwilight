//! The guns that are built into implants, fired from the powers screen with
//! the whole projectile rules.

use super::*;
use crate::controls::PowersPage;
use crt_core::FieldKind;

/// A field with the ranged and field rules, the named implant and monsters
/// east of the survivor.
fn range(implant: &str, monsters: &[u16]) -> Mission<'static> {
    let mut game = campaign(None).mission;
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_with_maps(&root).unwrap().0;
        data.enable_implant_rules();
        data
    });
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec![".".repeat(24); 24], "fill_ter": "t_dirt",
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 4, y: 10 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.seed_combat(42);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_needs().unwrap();
    for &x in monsters {
        world
            .spawn_monster(Point { x, y: 10 }, "mon_zombie_tough")
            .unwrap();
    }
    world.enable_ranged().unwrap();
    let calendar = crt_core::Calendar::new(0, 12, 30).unwrap();
    world.enable_environment(calendar, 7).unwrap();
    world.enable_senses(calendar).unwrap();
    let mut all = vec!["bio_power_storage_mkII"; 4];
    all.push(implant);
    world.enable_mutations(&[]).unwrap();
    world.enable_bionics(&all, 400_000).unwrap();
    game.world = world;
    game
}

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

/// The recorded keys give the same world again, as a resumed game does.
fn replayed(initial: Mission<'static>, s: &Session) {
    let mut same = Session::new(initial);
    same.replay(s.commands()).unwrap();
    assert_eq!(state(&same.mission.world), state(&s.mission.world));
}

fn hp(s: &Session, x: u16) -> Option<u16> {
    let at = Point { x, y: 10 };
    let found = s.mission.world.monsters().iter().find(|m| m.position == at);
    found.map(|m| m.hp)
}

/// What: `+` aims the laser and `.` shoots it like a gun: it takes the gun's
/// time and power, leaves a laser trail and hurts what it hits. Why: the shot
/// had no hit roll, no effect of its own and no aim. How: aim, save and
/// resume, fire until a hit and check each result.
#[test]
fn the_laser_is_aimed_and_fired_as_a_gun() {
    let initial = range("bio_laser", &[12]);
    let mut s = Session::new(initial.clone());
    choose(&mut s, "bio_laser");
    s.key(';').unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("+ 조준", "+ aim")), "{screen}");
    });
    let target = Point { x: 12, y: 10 };
    let recoil = s.mission.world.target_recoil(target);
    s.key('+').unwrap();
    assert!(s.mission.world.target_recoil(target) < recoil);
    assert_eq!(s.mission.world.bionic_power_j(), 400_000, "aiming is free");
    replayed(initial.clone(), &s);

    let mut resumed = Session::new(initial.clone());
    resumed.replay(s.commands()).unwrap();
    let full = hp(&resumed, 12).unwrap();
    for _ in 0..6 {
        choose(&mut resumed, "bio_laser");
        resumed.key(';').unwrap();
        resumed.key('.').unwrap();
        if hp(&resumed, 12).map_or(true, |now| now < full) {
            break;
        }
    }
    let w = &resumed.mission.world;
    assert!(hp(&resumed, 12).map_or(true, |now| now < full));
    assert!(w.bionic_power_j() < 400_000);
    assert_eq!((400_000 - w.bionic_power_j()) % 10_000, 0);
    let trail = (5..12).any(|x| w.field_at(Point { x, y: 10 }, FieldKind::Laser) > 0);
    assert!(trail, "LASER lays fd_laser along the way");
    replayed(initial, &resumed);
}

/// What: the lightning jumps on from what it reaches to the next creature
/// within four squares. Why: BN's `BOUNCE` effect of `bio_lightning`. How:
/// stand two monsters three squares apart and fire at the near one.
#[test]
fn chain_lightning_bounces_to_the_next_monster() {
    let initial = range("bio_chain_lightning", &[6, 9]);
    let mut s = Session::new(initial.clone());
    let before = [hp(&s, 6).unwrap(), hp(&s, 9).unwrap()];
    for _ in 0..4 {
        choose(&mut s, "bio_chain_lightning");
        s.key(';').unwrap();
        s.key('.').unwrap();
        if hp(&s, 9).map_or(true, |now| now < before[1]) {
            break;
        }
    }
    assert!(hp(&s, 6).map_or(true, |now| now < before[0]));
    assert!(hp(&s, 9).map_or(true, |now| now < before[1]), "no bounce");
    replayed(initial, &s);
}

/// What: firing a built-in gun emits the `loudness` of its BN pseudo-gun.
/// Why: the old implant shot path made no noise. How: fire each gun on an
/// empty field so no monster noise masks the shot, and check `sound_at`.
#[test]
fn builtin_guns_emit_their_bn_loudness() {
    for (implant, loudness) in [("bio_laser", 7), ("bio_chain_lightning", 10)] {
        let mut game = range(implant, &[]);
        game.world
            .use_bionic(implant, Some(Point { x: 10, y: 10 }))
            .unwrap();
        assert_eq!(
            game.world.sound_at(game.world.player()),
            loudness,
            "{implant}"
        );
    }
}
