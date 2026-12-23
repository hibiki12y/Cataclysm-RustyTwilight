//! Reclaim parts in a real campaign and exercise both checkpoint boundaries.
use super::*;
use crt_core::character::CharacterOptions;

/// A mechanic salvages both ends of a bicycle and welds the two reclaimed
/// frames. Reload mid-entry, finish the bike, then reload folded and ride.
#[test]
fn mechanic_can_rebuild_a_foldable_bicycle_and_ride_after_loading() {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        profession: "mechanic".into(),
        skills: [("fabrication".into(), 2)].into(),
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::pinned(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(crate::mission::InjuryStart::default()),
        character: Some(&character),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    assert_eq!(game.mission.world.vehicle(1).unwrap().prototype, "bicycle");
    assert!(game.mission.world.initial_frames().is_empty());
    // Stop beside the parked bicycle: a further step west would get on it.
    game.replay("aeddvawssssssssssss1a3@cx1a").unwrap();
    game.replay("$x11.$x10.$x9.$x8.$x7.$x6.$x5.$x4.$x2.")
        .unwrap();
    game.replay("+/foldframe..+/foldframe..$n1s.$]h1d/folding_fr")
        .unwrap();
    let mut game = resume(&game);
    assert!(game.vehicle.editing);
    assert_eq!(game.vehicle.part, "folding_fr");
    assert_eq!(game.vehicle.direction, Some('d'));
    game.replay("ame..$]i1/saddle_pedal..$]i1/foot_pedals..")
        .unwrap();
    game.replay("$]i1/wheel_mount_light..$]i1/wheel_bicycle_rear..")
        .unwrap();
    game.replay("$]i2/wheel_mount_light_steerable..$]i2/wheel_bicycle..")
        .unwrap();
    let chassis = game.mission.world.vehicle(2).unwrap().clone();
    assert_eq!(chassis.parts.len(), 8);
    assert!(game.mission.world.initial_frames().is_empty());
    game.replay("$]z.$v").unwrap();
    let mut game = resume(&game);
    let w = &game.mission.world;
    let (v, item) = w.folded_vehicles().next().unwrap();
    assert_eq!(v.id, chassis.id);
    assert_eq!(w.dimensions(item), (14_416_000, 14_250));
    game.replay("s.$]b$ew5$e$b").unwrap();
    let game = resume(&game);
    let w = &game.mission.world;
    assert!(w.boarded_vehicle().is_none());
    assert!(w.instance(item.id).is_none());
    assert_eq!(w.vehicle(2).unwrap().parts, chassis.parts);
    assert_eq!(
        w.vehicle(2).unwrap().origin,
        chassis.origin.neighbor(Direction::East).unwrap()
    );
}
