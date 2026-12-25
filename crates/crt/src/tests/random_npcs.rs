//! The start option of random residents through a real campaign and save.
use crate::{
    checkpoint,
    controls::Session,
    mission::{CampaignRules, Start},
};

/// `--random-npcs` is off unless chosen. The checkpoint keeps the choice, and
/// a resumed campaign, after keys were played, still has it.
#[test]
fn the_start_option_survives_a_checkpoint() {
    let (data, maps) = crate::client::tests::checkout();
    for chosen in [false, true] {
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            random_npcs: chosen,
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let mut session = Session::new(start.build(data, Some(maps)).unwrap());
        session.replay("..").unwrap();
        assert_eq!(session.mission.world.random_npcs_enabled(), chosen);
        let bytes = checkpoint::encode(data, &session).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&bytes).contains("random_npcs"),
            chosen
        );
        let restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(restored.mission.world.random_npcs_chosen(), chosen);
        assert_eq!(checkpoint::encode(data, &restored).unwrap(), bytes);
    }
}

/// Several people reach a real campaign within a day. Their names, factions
/// and missions pass the checkpoint, and a resumed game plays on as the
/// first one does.
#[test]
fn a_campaign_with_arrivals_resumes() {
    let (data, maps) = crate::client::tests::checkout();
    // With this seed the hours 10, 16 and 23 bring somebody.
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        random_npcs: true,
        seed: Some(183_784),
        survivor: Some(crt_core::Survivor::new(data)),
        ..Default::default()
    };
    let mut session = Session::new(start.build(data, Some(maps)).unwrap());
    let before = session.mission.world.npcs().count();
    for _ in 0..24 {
        session
            .mission
            .world
            .advance_time(3600 * crt_core::MOVES_PER_TURN)
            .unwrap();
    }
    assert_eq!(session.mission.world.npcs().count(), before + 3);
    let bytes = checkpoint::encode(data, &session).unwrap();
    let mut restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(checkpoint::encode(data, &restored).unwrap(), bytes);
    for game in [&mut session, &mut restored] {
        game.replay("....").unwrap();
    }
    assert_eq!(
        checkpoint::encode(data, &restored).unwrap(),
        checkpoint::encode(data, &session).unwrap()
    );
}
