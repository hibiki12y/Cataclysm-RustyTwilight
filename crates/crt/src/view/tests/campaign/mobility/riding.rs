//! Approach the same visible enemy with a saddle, with combat training
//! and with a bareback rider. Retain native riding links across saves.
use super::leash::{pen_with, reload};
use super::*;
use crate::{controls::riding, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn rider(name: &str, rules: CampaignRules, trained: bool, saddled: bool) -> Session<'static> {
    pen_with(
        name,
        Start {
            campaign_rules: rules,
            ..Start::default()
        },
        |save| {
            let effect =
                |id: &str| json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1}});
            let player = &mut save["player"];
            player["id"] = json!(1);
            player["mounted_creature"] = json!(0);
            player["effects"] = json!({"riding":effect("riding")});
            player["skills"] = json!({"survival":4});
            let mut horse = json!({
                "typeid":"mon_horse","friendly":-1,"pos_abs":[2,2,0],"hp":90,
                "unique_name":"Willow","mounted_player_id":1,"training_level":u8::from(trained),
                "effects":{"pet":effect("pet"),"ridden":effect("ridden")}
            });
            if !saddled {
                horse["speed"] = json!(100);
            }
            if saddled {
                horse["tack_item"] = json!({"typeid":"horse_tack"});
                horse["effects"]["monster_saddled"] = effect("monster_saddled");
            }
            save["active_monsters"] = json!([horse, {
                "typeid":"mon_zombie","hp":80,"speed":1,"pos_abs":[4,2,0],
                "anger":100,"morale":100,"aggro_character":true
            }]);
        },
    )
}

/// A fearful horse refuses the approaching step but can retreat. The
/// refusal costs time and keeps the rider, saddle and horse together.
#[test]
fn a_refused_step_survives_reload_and_allows_retreat() {
    let mut game = rider("fear-refused", CampaignRules::NativeMountFear, false, true);
    let start = game.mission.world.player();
    game.key('_').unwrap();
    shows(
        &game,
        &[
            ("길들임 · 안장", "Tame · Saddled"),
            ("Willow", "Willow"),
            ("적 접근 거부", "Will not approach"),
            ("6→", "6→"),
            ("1.40%", "1.40%"),
            ("D 내리기", "D dismount"),
        ],
    );
    let mut game = reload(&game);
    game.replay("_l").unwrap();
    shows(&game, &[("적에게 다가가기를 거부", "refuses to approach")]);
    let mut game = reload(&game);
    let world = &game.mission.world;
    assert!(world.last_mount_refusal());
    assert_eq!(world.elapsed_moves(), u64::from(world.elapsed_cost(20)));
    assert_eq!(world.player(), start);
    let horse = world.ridden_animal().unwrap();
    assert_eq!(horse.position, start);
    assert!(horse.saddled() && world.animal_care(horse).unwrap().removable);
    game.key('h').unwrap();
    let game = reload(&game);
    let world = &game.mission.world;
    assert_eq!(world.player(), start.neighbor(Direction::West).unwrap());
    assert!(!world.last_mount_refusal());
    assert_eq!(world.ridden_animal().unwrap().position, world.player());
}

/// The same horse can approach after combat training. A 191 campaign
/// preserves its previous behavior without adding the new fear display.
#[test]
fn a_trained_horse_and_a_legacy_rider_can_advance() {
    for (name, rules, trained) in [
        ("fear-trained", CampaignRules::NativeMountFear, true),
        ("fear-legacy", CampaignRules::NativePetTraining, false),
    ] {
        let mut game = rider(name, rules, trained, true);
        let start = game.mission.world.player();
        game.key('_').unwrap();
        let world = &game.mission.world;
        assert!(riding::refused_directions(world).is_empty());
        assert_eq!(riding::max_spook_chance(world), 0.0);
        screens(&game, |lang, screen| {
            assert_eq!(
                screen.contains(lang.text("전투 훈련", "Combat trained")),
                trained,
                "{screen}"
            );
            assert_eq!(screen.contains("0.00%"), trained, "{screen}");
            assert!(
                !screen.contains(lang.text("적 접근 거부", "Will not approach")),
                "{screen}"
            );
        });
        game.replay("_l").unwrap();
        let game = reload(&game);
        let world = &game.mission.world;
        let horse = world.ridden_animal().unwrap();
        assert!(horse.saddled());
        assert_eq!(horse.training_level(), u16::from(trained));
        assert_eq!(horse.position, start.neighbor(Direction::East).unwrap());
        assert_eq!(world.player(), horse.position);
        assert!(!world.last_mount_refusal());
    }
}

/// The sixth turn of this bareback ride triggers a fall. Reopening the
/// checkpoint must preserve the landing square, hit location and partner.
#[test]
fn a_spooked_horse_leaves_the_rider_on_a_separate_square() {
    let mut game = rider("fear-fall", CampaignRules::NativeMountFear, false, false);
    let start = game.mission.world.player();
    game.replay("_").unwrap();
    shows(
        &game,
        &[("길들임 · 맨등", "Tame · Bareback"), ("5.90%", "5.90%")],
    );
    game.replay("_.....").unwrap();
    let mut game = reload(&game);
    assert!(game.mission.world.is_riding());
    game.key('.').unwrap();
    shows(
        &game,
        &[("놀란 탈것에서 낙마", "Thrown by a spooked mount")],
    );
    let fall = game.mission.world.last_mount_fall().unwrap();
    assert_eq!(fall.moves, 250);
    let game = reload(&game);
    let world = &game.mission.world;
    assert_eq!(world.last_mount_fall(), Some(fall));
    assert!(!world.is_riding());
    assert_eq!(world.player(), fall.to);
    assert_eq!(fall.from, start);
    assert_ne!(fall.from, fall.to);
    let horse = world.animal_at(start).unwrap();
    assert_eq!(horse.hp, 90);
    assert!(!horse.saddled());
    assert_eq!(world.pet_display_name(horse), Some("Willow"));
}
