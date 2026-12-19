//! The action report is saved separately from the world's mission history.
use super::*;
use crate::{
    controls::{CommunityInput, CommunityReport},
    mission::CampaignRules,
};
use crt_core::character::CharacterOptions;

const HUNT: &str = "MISSION_KILL_100_Z";

fn hunt(seed: u64, skilled: bool, rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        traits: vec!["LIAR".into()],
        skills: [("speech".into(), 8)].into(),
        freeform: true,
        ..Default::default()
    };
    Session::new(
        Start {
            seed: Some(seed),
            campaign: true,
            campaign_rules: rules,
            survivor: Some(Survivor::new(data)),
            character: skilled.then_some(&character),
            quest_id: Some(HUNT),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn set_report(s: &mut Session, report: CommunityReport) {
    s.mission.campaign.as_mut().unwrap().community_report = Some(report);
}

fn reject_report(s: &Session) {
    let (data, maps) = checkout();
    // Encode the edited session normally so the outer checksum is valid.
    let bytes = checkpoint::encode(data, s).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// The action and message must come from the same roll as the stored
/// reward or penalty. Changing just the input to a normal hand-in must fail.
#[test]
fn claim_report_must_match_the_original_trial() {
    for (seed, success) in [(44, true), (42, false)] {
        let mut s = hunt(seed, success, CampaignRules::MissionClaims);
        s.replay("\"a.\"!.").unwrap();
        let mut s = resume(&s);
        let actual = s.mission.community_report().unwrap().clone();
        let trial = actual.claim.as_ref().unwrap();
        assert_eq!(trial.success, success);
        assert_eq!(trial.at, 100);
        assert_eq!(trial.mission, HUNT);
        assert_eq!(actual.completed.as_deref(), success.then_some(HUNT));

        let edits: &[fn(&mut CommunityReport)] = &[
            |r| r.claim.as_mut().unwrap().at += 1,
            |r| r.claim.as_mut().unwrap().mission = "MISSION_KILL_JABBERWOCK".into(),
            |r| r.claim.as_mut().unwrap().success ^= true,
            |r| r.claim.as_mut().unwrap().chance ^= 1,
            |r| r.claim.as_mut().unwrap().practice ^= 1,
            |r| r.moves += 1,
            |r| r.received += 1,
            |r| r.message.push('!'),
            |r| r.claim = None,
            |r| r.input = CommunityInput::Complete,
            |r| {
                r.claim = None;
                r.input = CommunityInput::Complete;
            },
            |r| {
                r.claim = None;
                r.input = CommunityInput::Sell;
                r.completed = None;
                r.message.clear();
            },
        ];
        for edit in edits {
            let mut altered = actual.clone();
            edit(&mut altered);
            set_report(&mut s, altered);
            reject_report(&s);
        }
        set_report(&mut s, actual);
        s.replay(".").unwrap();
        assert!(resume(&s).mission.community_report().is_none());
    }
}

/// Older campaigns can inspect an unfinished job but have no claim trial.
/// Copy a valid new report onto that same job and check the decoder.
#[test]
fn a_pre_claim_campaign_cannot_receive_a_new_trial() {
    let mut current = hunt(42, false, CampaignRules::MissionClaims);
    current.replay("\"a.\"!.").unwrap();
    let mut old = hunt(42, false, CampaignRules::TankLiquids);
    old.replay("\"a.\"m").unwrap();
    let mut old = resume(&old);
    assert!(old.community_info().get("claim_chance").is_none());
    assert!(old.key('!').is_err());
    old.replay("\".").unwrap();
    set_report(
        &mut old,
        current.mission.community_report().unwrap().clone(),
    );
    reject_report(&old);
}
