//! Check mounted floor changes against the same entrances used on foot.
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use serde_json::json;

fn rider(kind: &str, ladder: bool, rules: CampaignRules) -> Session<'static> {
    rider_at(kind, ladder, rules, None)
}

fn rider_at(
    kind: &str,
    ladder: bool,
    rules: CampaignRules,
    blocked_x: Option<i32>,
) -> Session<'static> {
    let name = format!("rider-{kind}-{ladder}-{rules:?}-{blocked_x:?}");
    followers::native_floors(
        &name,
        Start {
            campaign_rules: rules,
            ..Start::default()
        },
        ladder,
        blocked_x == Some(3),
        |save| {
            let effect =
                |id: &str| json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1}});
            let player = &mut save["player"];
            player["id"] = json!(1);
            player["mounted_creature"] = json!(0);
            player["effects"] = json!({"riding":effect("riding")});
            player["skills"] = json!({"survival":4});
            player["mutations"] = json!({"SMALL2":{}});
            save["active_monsters"] = json!([{
                "typeid":kind,"friendly":-1,"pos_abs":[2,2,0],"hp":20,
                "unique_name":"Pip","mounted_player_id":1,
                "effects":{"pet":effect("pet"),"ridden":effect("ridden"),
                    "monster_saddled":effect("monster_saddled")},
                "tack_item":{"typeid":"horse_tack"}
            }]);
            if let Some(x) = blocked_x {
                save["active_monsters"][0]["speed"] = json!(150);
                save["active_monsters"].as_array_mut().unwrap().push(json!({
                    "typeid":"mon_zombie","pos_abs":[x,2,1],"speed":1,"hp":10
                }));
            }
        },
    )
}

/// The dog can use stairs and the flying bee can use a ladder. Save
/// upstairs to check that both free crossings keep one animal and saddle.
#[test]
fn a_mounted_round_trip_retains_the_animal_without_spending_a_turn() {
    let (data, maps) = populated_catalog();
    for (kind, ladder) in [("mon_dog", false), ("mon_bee", true)] {
        let mut game = rider(kind, ladder, CampaignRules::NativeMountStairs);
        let stairs = &crate::report(&game.mission)["stairs"];
        assert_eq!(stairs["mounted_moves"], 0);
        assert_eq!(stairs["up"], true);
        assert_eq!(stairs["animals_staying"], 0);
        assert!(stairs.get("mount_block").is_none());
        screens(&game, |lang, _| {
            assert!(lang
                .actions(&game)
                .1
                .contains(&(']', lang.text("기승 상승", "Ride up"))));
        });
        game.key('m').unwrap();
        shows(&game, &[("] 기승 상승", "] Ride up")]);
        game.replay("m]").unwrap();
        assert_eq!(game.commands(), "]");
        let bytes = checkpoint::encode(data, &game).unwrap();
        let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for s in [&mut game, &mut resumed] {
            s.key('_').unwrap();
            shows(s, &[("[ 기승 하강", "[ Ride down"), ("Pip", "Pip")]);
            let w = &s.mission.world;
            assert_eq!(w.map().absolute_position(w.player()), Some([2, 2, 1]));
            assert_eq!(w.elapsed_moves(), 0);
            s.replay("_[").unwrap();
            assert_eq!(s.commands(), "][");
            let w = &s.mission.world;
            assert_eq!(w.map().absolute_position(w.player()), Some([2, 2, 0]));
            assert_eq!(w.elapsed_moves(), 0);
            assert_eq!(w.monsters().len(), 1);
            let pet = w.ridden_animal().unwrap();
            assert_eq!(pet.kind.id(), kind);
            assert_eq!(pet.position, w.player());
            assert!(pet.saddled() && w.animal_care(pet).unwrap().removable);
        }
        assert_eq!(
            checkpoint::encode(data, &game).unwrap(),
            checkpoint::encode(data, &resumed).unwrap()
        );
    }
}

/// The reason to dismount depends on the departure tile. A blocked
/// stair key must not enter the replay or change the saved world.
#[test]
fn a_mount_block_names_the_passage_and_keeps_the_checkpoint() {
    let (data, _) = populated_catalog();
    for (kind, ladder, label, id) in [
        (
            "mon_horse",
            false,
            ("계단 앞에서 내리기", "Dismount for stairs"),
            "stairs",
        ),
        (
            "mon_dog",
            true,
            ("사다리 앞에서 내리기", "Dismount for ladder"),
            "ladder",
        ),
    ] {
        let mut game = rider(kind, ladder, CampaignRules::NativeMountStairs);
        let stairs = &crate::report(&game.mission)["stairs"];
        assert_eq!(stairs["up"], false);
        assert_eq!(stairs["mount_block"]["up"], id);
        assert!(stairs.get("mounted_moves").is_none());
        let initial = checkpoint::encode(data, &game).unwrap();
        game.key('m').unwrap();
        shows(&game, &[label]);
        game.replay("m_").unwrap();
        shows(&game, &[label, ("D 내리기", "D dismount")]);
        game.key('_').unwrap();
        assert!(game.key(']').unwrap_err().to_string().contains(id));
        assert_eq!(game.commands(), "");
        assert_eq!(initial, checkpoint::encode(data, &game).unwrap());
    }
}

/// A 192 checkpoint rejects even a capable mount and has no new hint.
#[test]
fn legacy_riders_keep_the_previous_stair_rule() {
    let mut game = rider("mon_dog", false, CampaignRules::NativeMountFear);
    assert!(game.key(']').is_err());
    let stairs = &crate::report(&game.mission)["stairs"];
    assert_eq!(stairs["up"], false);
    assert!(stairs.get("mounted_moves").is_none() && stairs.get("mount_block").is_none());
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("기승 상승", "Ride up")))
    });
}

/// An enemy on the aligned stair costs a single key and twenty raw
/// moves. Both clients must disclose the bypass before the player acts.
#[test]
fn crossing_an_aligned_stair_reports_the_cost_and_records_one_key() {
    let (data, maps) = populated_catalog();
    let mut s = rider_at("mon_dog", false, CampaignRules::NativeMountStairs, Some(2));
    let report = crate::report(&s.mission);
    let stairs = &report["stairs"];
    let bypass = &stairs["bypass"]["up"];
    assert_eq!(stairs["up"], true);
    assert_eq!(stairs["mounted_moves"], 20);
    assert!(stairs.get("push").is_none());
    assert_eq!(bypass["elapsed_moves"], 14);
    assert_eq!(bypass["landing"], json!([2, 2, 1]));
    screens(&s, |lang, _| {
        assert!(lang
            .actions(&s)
            .1
            .contains(&(']', lang.text("적 옆으로 상승", "Ride up past enemy"))));
    });
    s.key('m').unwrap();
    shows(&s, &[("] 적 옆으로 상승", "] Ride up past enemy")]);
    s.replay("m]").unwrap();
    assert!(s.stair_push.is_none());
    assert_eq!(s.commands(), "]");
    let bytes = checkpoint::encode(data, &s).unwrap();
    let resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(s.commands(), resumed.commands());
    let state = crate::report(&resumed.mission);
    assert_eq!(state["elapsed_moves"], 14);
    assert_eq!(state["bn_import"]["current_position"], bypass["to"]);
    assert_eq!(state, crate::report(&s.mission));
}

/// Consent is specific to this landing. Saving, declining or changing
/// the preview must never turn a later Y into permission to cross.
#[test]
fn pushing_past_a_hostile_requires_fresh_consent() {
    let (data, maps) = populated_catalog();
    let mut s = rider_at("mon_dog", false, CampaignRules::NativeMountStairs, Some(3));
    let initial = checkpoint::encode(data, &s).unwrap();
    let plan = s.mission.stair_push_plan(Vertical::Up).unwrap();
    assert_eq!(plan.blocker, "mon_zombie");
    assert_eq!(plan.elapsed_moves, 14);
    assert!(!s.mission.can_travel_vertical(Vertical::Up));
    assert_eq!(
        crate::report(&s.mission)["stairs"]["push"]["up"],
        json!(plan)
    );
    s.key('m').unwrap();
    shows(&s, &[("] 적 통과 확인", "] Check landing")]);
    s.replay("m]").unwrap();
    shows(
        &s,
        &[
            ("착지점에 적이 있습니다.", "Hostile on the landing."),
            ("mon_zombie", "mon_zombie"),
            ("14 행동력", "14 moves"),
            ("Y 밀고 지나가기", "Y push past"),
        ],
    );
    screens(&s, |lang, _| {
        let (context, actions) = lang.actions(&s);
        assert!(context);
        assert_eq!(actions.iter().map(|a| a.0).collect::<String>(), "yn");
    });
    assert!(s.key('.').is_err());
    let bytes = checkpoint::encode(data, &s).unwrap();
    assert_eq!(bytes, initial);
    let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(resumed.stair_push.is_none());
    s.replay("n]\u{1b}").unwrap();
    assert_eq!(s.commands(), "");
    assert_eq!(checkpoint::encode(data, &s).unwrap(), initial);
    s.key(']').unwrap();
    s.stair_push.as_mut().unwrap().1.to[0] += 1;
    assert!(s.key('y').is_err());
    assert!(s.stair_push.is_none());
    assert_eq!(checkpoint::encode(data, &s).unwrap(), initial);
    for game in [&mut s, &mut resumed] {
        game.replay("]Y").unwrap();
        assert_eq!(game.commands(), "]y");
        let w = &game.mission.world;
        assert_eq!(w.elapsed_moves(), 14);
        assert_eq!(w.map().absolute_position(w.player()), Some(plan.to));
        assert_eq!(w.ridden_animal().unwrap().position, w.player());
        let hostile = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie")
            .unwrap();
        assert_eq!(
            w.map().absolute_position(hostile.position),
            Some(plan.landing)
        );
    }
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &resumed).unwrap()
    );
}
