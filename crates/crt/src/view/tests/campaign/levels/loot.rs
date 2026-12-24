//! What a new map gives its items must reach the ordinary lists, and a real
//! starting site must keep it through a save.
use super::*;
use crate::{checkpoint, client::tests::checkout};
use crt_core::character::CharacterOptions;

/// Stand beside the loot of a new map and select the jug in the nearby list.
/// It must show the milk with the amount that the rule asks for, below the
/// jacket, in both languages and at both sizes.
#[test]
fn new_loot_shows_its_state_in_the_nearby_list() {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let floor = |rules: serde_json::Value| -> MapSpec {
        let mut object = serde_json::json!({"rows":vec![".".repeat(24);24],"fill_ter":"t_floor"});
        object
            .as_object_mut()
            .unwrap()
            .extend(rules.as_object().unwrap().clone());
        serde_json::from_value(object).unwrap()
    };
    let at = Point { x: 10, y: 10 };
    let mut world = World::new(floor(serde_json::json!({})).build(data).unwrap(), at).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    let site = floor(
        serde_json::json!({"place_items":[{"x":11,"y":10,"chance":100,"item":{
        "subtype":"collection","entries":[
            {"item":"milk","charges":[3,3]},
            {"item":"jacket_leather","damage":[2,2]}
        ]}}]}),
    );
    let site = World::from_frontier(site.build_populated(data, 42).unwrap(), 42, at).unwrap();
    world.enter_zone("site", Some(site)).unwrap();
    game.world = world;
    let mut s = Session::new(game);
    s.replay(",s").unwrap();
    let milk = s
        .mission
        .world
        .instances()
        .find(|it| s.mission.world.contents(it.id).is_some())
        .unwrap();
    assert_eq!(s.mission.world.contents(milk.id).unwrap().charges, 3);
    screens(&s, |lang, screen| {
        assert!(screen.contains("milk ×3   750/3750ml"), "{screen}");
        assert!(screen.contains(lang.text("재킷", "Jacket")), "{screen}");
    });
}

/// Begin in a real house, in this wave and in the one before it. Only the
/// new campaign finds filled vessels there. Its save must load again to the
/// same game before and after a turn.
#[test]
fn a_starting_house_keeps_its_loot_state_through_a_save() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        scenario: "missed".into(),
        location: Some("sloc_house".into()),
        ..Default::default()
    };
    let open = |rules| {
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    };
    let filled = |s: &Session| {
        let w = &s.mission.world;
        w.instances()
            .filter(|it| it.position.is_some() && w.contents(it.id).is_some())
            .count()
    };
    let old = open(CampaignRules::Wave(
        crt_core::Wave::of_release("0.208.0").unwrap(),
    ));
    let mut new = open(CampaignRules::default());
    assert!(filled(&new) > filled(&old));
    for key in ["", "."] {
        new.replay(key).unwrap();
        let bytes = checkpoint::encode(data, &new).unwrap();
        let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(
            serde_json::to_value(copy.mission.world.snapshot().unwrap()).unwrap(),
            serde_json::to_value(new.mission.world.snapshot().unwrap()).unwrap()
        );
        assert_eq!(filled(&copy), filled(&new));
    }
}

/// Drink one of the portions in a sealed can from a new map. The can is then
/// open with a rest inside, and a save must accept that in a campaign that
/// imported nothing.
#[test]
fn a_partly_used_can_survives_a_save() {
    let (data, _) = populated_catalog();
    let mut w = campaign(None).mission.world;
    let at = Point { x: 10, y: 10 };
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(24);24],"fill_ter":"t_floor",
        "place_items":[{"x":11,"y":10,"chance":100,"item":{"subtype":"collection","entries":[
            {"item":"water_clean","container-item":"can_medium"}]}}]
    }))
    .unwrap();
    let site = || World::from_frontier(spec.build_populated(data, 42).unwrap(), 42, at);
    let mut copy = w.clone();
    w.enter_zone("site", Some(site().unwrap())).unwrap();
    let can = w
        .instances()
        .find(|it| {
            it.position == Some(Point { x: 11, y: 10 }) && w.item_id(it.kind) == "can_medium"
        })
        .unwrap()
        .id;
    let full = w.contents(can).unwrap().charges;
    assert!(full > 1);
    assert!(matches!(
        w.apply(crt_core::Action::ConsumeAnyway(can)),
        Outcome::Consumed(_)
    ));
    assert_eq!(
        w.item_id(w.instance(can).unwrap().kind),
        "can_medium_unsealed"
    );
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| site())
        .unwrap();
    assert_eq!(copy.contents(can).unwrap().charges, full - 1);
}
