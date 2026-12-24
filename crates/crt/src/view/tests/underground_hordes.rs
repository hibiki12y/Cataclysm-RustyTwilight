//! Tunnel packs in a complete campaign, played with ordinary keys.
use super::*;
use crate::{
    checkpoint,
    client::{status::Status, tests::checkout},
    mission::{CampaignRules, Start},
    view::snapshot::Snapshot,
};
use crt_core::{character::CharacterOptions, Wave};
use serde_json::{json, Value};

/// Walk to the stairs of a warm lab, go down to its second floor and fire
/// one pistol shot at the wall. The floor is as deep as the subway.
const SHOT: &str = "877888899988[:*6.";

fn lab(rules: CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let profile = CharacterOptions {
        scenario: "lab_chal".into(),
        location: Some("sloc_lab_random".into()),
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        wandering_hordes: true,
        seed: Some(4),
        character: Some(&profile),
        ranged_kit: Some("glock_19"),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

fn encode(game: &Session) -> Vec<u8> {
    checkpoint::encode(&checkout().0, game).unwrap()
}

fn hordes(game: &Session) -> Value {
    let world = serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
    world["lifecycle"]["hordes"].clone()
}

fn arrived(game: &Session) -> Vec<Point> {
    let w = &game.mission.world;
    let horde = w.monsters().iter().filter(|m| w.from_horde(m));
    horde.map(|m| m.position).collect()
}

/// Zombies from the subway need more than an hour to reach the lab. Save
/// while they are on their way and compare the resumed game with the other
/// one. Then check both languages and sizes, and the data for a front end:
/// the zombie in sight is there, but the rest of its pack is not.
#[test]
fn a_shot_in_the_lab_brings_a_pack_out_of_the_subway() {
    let (data, maps) = checkout();
    // The later hearing rules make the shot louder, so the pack is another.
    let rules = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let mut game = lab(rules);
    game.replay(SHOT).unwrap();
    game.replay("~3").unwrap();
    assert!(arrived(&game).is_empty());
    let bytes = encode(&game);
    let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(encode(&resumed), bytes);
    for run in [&mut game, &mut resumed] {
        run.replay("~3~3").unwrap();
    }
    assert_eq!(encode(&resumed), encode(&game));

    let w = &game.mission.world;
    assert_eq!(w.elevation(), -2);
    let (seen, unseen): (Vec<_>, Vec<_>) = arrived(&game).into_iter().partition(|&p| w.can_see(p));
    assert_eq!(seen.len(), 1);
    assert!(!unseen.is_empty());
    for language in [Language::Ko, Language::En] {
        let shown =
            serde_json::to_value(Snapshot::new(&game, Status::default(), language)).unwrap();
        assert_eq!(shown["scene"]["floor"], -2);
        let monsters = shown["scene"]["monsters"].as_array().unwrap();
        assert_eq!(monsters.len(), 1, "{monsters:?}");
        assert_eq!(monsters[0]["at"], json!({"x": seen[0].x, "y": seen[0].y}));
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            for text in ["Z-2", "Z fat zombie", language.text("공격", "Attack")] {
                assert!(screen.contains(text), "{screen}");
            }
        }
    }
    // The map of the region marks hordes above ground only.
    assert_eq!(crate::report(&game.mission)["hordes"], json!([]));
    game.key('m').unwrap();
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&game, language, cols, rows);
            assert!(screen.contains("Z-2"), "{screen}");
            assert!(!screen.contains(language.text("무리", "horde")), "{screen}");
        }
    }
}

/// A campaign of 0.206 or 0.207 plays the same keys without a single zombie
/// from below, also after the update. Its save knows nothing of the new
/// packs, while its hordes above ground equal those of a new campaign.
#[test]
fn an_earlier_campaign_gets_no_packs_below_ground() {
    let (data, maps) = checkout();
    let mut new = lab(CampaignRules::default());
    new.replay(SHOT).unwrap();
    new.replay("~3").unwrap();
    let new = hordes(&new);
    assert!(new.get("underground").is_some());
    let first = Wave::of_release("0.207.0").unwrap();
    for (rules, version) in [
        (CampaignRules::DeathBlasts, "0.206.0"),
        (CampaignRules::Wave(first), "0.207.0"),
    ] {
        let mut old = lab(rules);
        old.replay(SHOT).unwrap();
        let mut file: Value = serde_json::from_slice(&encode(&old)).unwrap();
        file["game"]["version"] = json!(version);
        let bytes = checkpoint::signed(file).unwrap();
        let mut updated = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for run in [&mut old, &mut updated] {
            run.replay("~3").unwrap();
        }
        let saved = hordes(&updated);
        assert!(saved.get("underground").is_none(), "{version}");
        for field in ["packs", "rolls"] {
            assert_eq!(saved[field], new[field], "{version} {field}");
        }
        for run in [&mut old, &mut updated] {
            run.replay("~3~3").unwrap();
            assert!(arrived(run).is_empty(), "{version}");
        }
        assert_eq!(encode(&updated), encode(&old), "{version}");
    }
}
