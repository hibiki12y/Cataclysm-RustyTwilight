//! Approach the same visible enemy with a saddle, with combat training
//! and with a bareback rider. Retain native riding links across saves.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, controls::riding, mission::CampaignRules};
use crt_core::{Combatant, Direction, HitResult};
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

fn skirmish(name: &str, rules: CampaignRules, mounted: bool, strike: bool) -> Session<'static> {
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
            player["inv"] = json!([]);
            player["worn"] = json!([]);
            player["weapon"] = json!({"typeid":"bat"});
            player["stamina"] = json!(10000);
            player["skills"] = json!({"survival":4,"dodge":6,"melee":7,"bashing":7});
            let mut monsters = Vec::new();
            if mounted {
                player["mounted_creature"] = json!(0);
                player["effects"] = json!({"riding":effect("riding")});
                monsters.push(json!({
                    "typeid":"mon_horse","unique_name":"Willow","friendly":-1,"pos_abs":[2,2,0],
                    "speed":100,"hp":90,"mounted_player_id":1,"training_level":u8::from(!strike),
                    "tack_item":{"typeid":"horse_tack"},
                    "effects":{
                        "pet":effect("pet"),"ridden":effect("ridden"),
                        "monster_saddled":effect("monster_saddled")
                    }
                }));
            }
            monsters.push(json!({
                "typeid":if strike {"mon_zombie"} else {"mon_zombie_armored"},
                "hp":if strike {80} else {120},"speed":if strike {1} else {100},
                "pos_abs":[3,2,0],"anger":100,"morale":100,"aggro_character":true
            }));
            save["active_monsters"] = json!(monsters);
        },
    )
}

/// The same attack misses on foot and under the previous rules. Only a
/// new rider loses four dodge points, including after a save with the log open.
#[test]
fn mounted_dodge_affects_the_rider_and_the_visible_combat_roll() {
    for (name, rules, mounted, penalized) in [
        (
            "guard-rider",
            CampaignRules::NativeMountedCombat,
            true,
            true,
        ),
        (
            "guard-foot",
            CampaignRules::NativeMountedCombat,
            false,
            false,
        ),
        (
            "guard-legacy",
            CampaignRules::NativePetStashActivity,
            true,
            false,
        ),
    ] {
        let mut game = skirmish(name, rules, mounted, false);
        game.key('_').unwrap();
        screens(&game, |lang, screen| {
            assert_eq!(
                screen.contains(lang.text("기승 회피 −4", "Mounted dodge −4")),
                penalized,
                "{screen}"
            );
        });
        game.replay("_.?").unwrap();
        let game = reload(&game);
        assert_eq!(game.commands(), ".");
        let world = &game.mission.world;
        assert_eq!(world.elapsed_moves(), 100);
        assert_eq!(world.is_riding(), mounted);
        let report = crate::report(&game.mission);
        let movement = &report["movement"];
        assert!(movement.get("mount_dodge_change").is_none());
        assert_eq!(movement["mount"].get("dodge_penalty").is_some(), penalized);
        assert_eq!(world.mounted_dodge_penalty(), if penalized { 4 } else { 0 });
        let [attack] = world.combat_report().unwrap().attacks.as_slice() else {
            panic!("expected a single melee attack")
        };
        assert_eq!(attack.defender, Combatant::Player);
        assert_eq!(attack.attack_roll, 35);
        assert_eq!(attack.dodge_roll, if penalized { 20 } else { 40 });
        assert_eq!(
            attack.result,
            if penalized {
                HitResult::Hit
            } else {
                HitResult::Dodge
            }
        );
        assert_eq!(world.damage_taken(), if penalized { 11 } else { 0 });
        if mounted {
            let horse = world.ridden_animal().unwrap();
            assert_eq!(horse.hp, 90);
            assert!(horse.saddled());
            assert_eq!(horse.position, world.player());
        }
        shows(
            &game,
            &[
                ("명중 판정 35", "Attack roll 35"),
                if penalized {
                    ("회피 판정 20", "Dodge roll 20")
                } else {
                    ("회피 판정 40", "Dodge roll 40")
                },
            ],
        );
    }
}

/// An untrained mount may refuse movement toward an enemy, but striking an
/// occupied tile must leave the rider in place and spend only the attack cost.
#[test]
fn mounted_strikes_take_precedence_over_refusal_across_reload() {
    let mut game = skirmish(
        "rider-strike",
        CampaignRules::NativeMountedCombat,
        true,
        true,
    );
    let initial = game.mission.clone();
    let start = initial.world.player();
    game.key('_').unwrap();
    shows(
        &game,
        &[
            ("기승 회피 −4", "Mounted dodge −4"),
            ("길들임 · 안장", "Tame · Saddled"),
        ],
    );
    assert!(riding::refused_directions(&game.mission.world).is_empty());
    game.replay("_l?").unwrap();
    let mut game = reload(&game);
    assert_eq!(game.mission.world.damage_dealt(), 7);
    assert_eq!(game.mission.world.elapsed_moves(), 68);
    game.replay("?l").unwrap();
    let world = &game.mission.world;
    assert_eq!(world.player(), start);
    assert_eq!(world.ridden_animal().unwrap().position, start);
    assert!(!world.last_mount_refusal());
    assert_eq!(world.damage_dealt(), 12);
    assert_eq!(world.monsters()[1].hp, 61);
    assert_eq!(
        world.monsters()[1].position,
        start.neighbor(Direction::East).unwrap()
    );
    assert_eq!(world.elapsed_moves(), 136);
    assert_eq!(game.commands(), "ll");
    let mut direct = Session::new(initial);
    direct.replay(game.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &game).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// A fast mount and a fast survivor can both finish the change of posture
/// before the next turn. Restore each pending dodge update with the menu open.
#[test]
fn riding_dodge_changes_at_the_next_turn_boundary() {
    let mut game = pen_with("rider-timing", Start::default(), |save| {
        save["player"]["speed"] = json!(200);
        save["player"]["skills"] = json!({"survival":4});
        save["player"]["worn"] = json!([]);
        save["player"]["inv"] = json!([]);
        save["active_monsters"] = json!([{
            "typeid":"mon_horse", "friendly":-1, "pos_abs":[3,2,0], "hp":90, "speed":300,
            "effects":{"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1}}}
        }]);
    });
    game.replay("_6m_").unwrap();
    let mut game = reload(&game);
    shows(
        &game,
        &[("기승 회피 −4 (다음 턴)", "Mounted dodge −4 (next turn)")],
    );
    let report = crate::report(&game.mission);
    let movement = &report["movement"];
    assert_eq!(game.mission.world.elapsed_moves(), 34);
    assert_eq!(movement["mount"]["dodge_penalty"], 0);
    assert_eq!(
        movement["mount_dodge_change"],
        json!({"current":0,"next_turn":4})
    );
    game.replay("_.._").unwrap();
    shows(&game, &[("기승 회피 −4", "Mounted dodge −4")]);
    let report = crate::report(&game.mission);
    let movement = &report["movement"];
    assert_eq!(movement["mount"]["dodge_penalty"], 4);
    assert!(movement.get("mount_dodge_change").is_none());
    game.replay("4d_").unwrap();
    let mut game = reload(&game);
    shows(
        &game,
        &[("기승 회피 −4 (이번 턴)", "Mounted dodge −4 (this turn)")],
    );
    let report = crate::report(&game.mission);
    let movement = &report["movement"];
    assert!(movement.get("mount").is_none());
    assert_eq!(
        movement["mount_dodge_change"],
        json!({"current":4,"next_turn":0})
    );
    game.replay("_._").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            !screen.contains(lang.text("기승 회피", "Mounted dodge")),
            "{screen}"
        );
    });
    assert_eq!(game.mission.world.mounted_dodge_penalty(), 0);
    assert!(crate::report(&game.mission)["movement"]
        .get("mount_dodge_change")
        .is_none());
}
