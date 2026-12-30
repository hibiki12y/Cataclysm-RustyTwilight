//! Pets, mechs and robots of a new game that starts without a BN import.
use crate::{
    client::tests::checkout,
    controls::{
        gear_testing::{give, reload},
        Session,
    },
    mission::{CampaignRules, InjuryStart, Start},
};
use crt_core::{character::CharacterOptions, Survivor, Wave};

/// The combat mech pilot in the barracks, with the mech to the north-east.
fn pilot(rules: CampaignRules) -> Session<'static> {
    let place = ["overrun", "sloc_military_base_barracks"];
    new_game(place, "combat_mech_pilot", rules)
}

fn new_game(
    [scenario, location]: [&str; 2],
    profession: &str,
    rules: CampaignRules,
) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        scenario: scenario.into(),
        profession: profession.into(),
        location: Some(location.into()),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        scenario_world: true,
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(InjuryStart::default()),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Checks that a mech pilot can use the mech of the profession: put the cell
/// from the pack into it and climb in, also after a save. BN gives a starting
/// pet the `pet` effect, so its menu offers both. A game of release 0.214.0
/// keeps the mech without a menu.
#[test]
fn a_mech_pilot_powers_and_boards_the_starting_mech() {
    let status = |game: &Session| {
        let world = &game.mission.world;
        let mech = world.monsters().iter().find(|m| m.bn_friendly()).unwrap();
        world.mech_status(mech)
    };
    let mut game = pilot(CampaignRules::default());
    assert_eq!(status(&game).unwrap().cell, None);
    game.replay("_9-.").unwrap();
    assert!(status(&game).unwrap().charges > Some(0));
    let mut game = reload(&game);
    game.replay("_9m").unwrap();
    assert!(game.mission.world.piloting_mech());
    assert!(reload(&game).mission.world.piloting_mech());

    let old = CampaignRules::Wave(Wave::of_release("0.214.0").unwrap());
    assert!(status(&pilot(old)).is_none());
}

/// Checks that a new game deploys an inactive robot, which BN does with the
/// `place_monster` use of the item. A manhack chooses its own square, uses the
/// item up and stays after a save.
#[test]
fn an_inactive_robot_can_be_deployed() {
    let mut game = pilot(CampaignRules::default());
    let item = give(&mut game, "bot_manhack");
    let world = &mut game.mission.world;
    assert!(world.robot_deployment(item).unwrap().random);
    let before = world.monsters().len();
    assert!(world.deploy_robot(item, None).unwrap().is_some());
    assert!(world.instance(item).is_none());
    let game = reload(&game);
    let monsters = game.mission.world.monsters();
    assert_eq!(monsters.len(), before + 1);
    assert!(monsters.iter().any(|m| m.deployed_robot()));
}

/// Checks that a new game can carry a cat of the starting profession in a
/// chicken cage: catch it, keep it over a save and set it down again. The
/// quest cats of a BN world have rules of their own, which this cat lacks.
#[test]
fn a_starting_cat_goes_into_a_cage_and_comes_out_again() {
    let place = ["evacuee", "sloc_shelter"];
    let mut game = new_game(place, "crazy_cat_lady", CampaignRules::default());
    let cats = |game: &Session| {
        let all = game.mission.world.monsters();
        all.iter().filter(|m| m.kind.id() == "mon_cat").count()
    };
    let before = cats(&game);
    let cage = give(&mut game, "chicken_cage");
    let world = &mut game.mission.world;
    let target = world.carrier_targets(cage).unwrap().remove(0);
    assert_eq!(target.one_in, None, "a pet does not flee");
    world.use_item_at(cage, 0, target.at).unwrap();
    assert_eq!(cats(&game), before - 1);

    let mut game = reload(&game);
    let world = &mut game.mission.world;
    let inside = world.carried_creature(cage).unwrap();
    assert!(inside.kind.id() == "mon_cat" && inside.bn_friendly());
    world.use_item_at(cage, 0, target.at).unwrap();
    assert!(world.carried_creature(cage).is_none());
    assert_eq!(cats(&reload(&game)), before);
}
