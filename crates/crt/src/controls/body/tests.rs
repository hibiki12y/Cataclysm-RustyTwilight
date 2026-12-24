//! The body powers through the list that a client shows.
use crt_core::{BnSave, ShellForm};
use serde_json::{json, Value};

use super::*;
use crate::{
    client::tests::checkout,
    controls::panels::tests::{frames, replayed},
    mission::Start,
    view::body::{HIBERNATE, SHELL},
};

fn imported(traits: &[&str]) -> Session<'static> {
    let (data, maps) = checkout();
    let held: serde_json::Map<String, Value> = traits
        .iter()
        .map(|&id| (id.to_owned(), json!({"key": 32, "powered": false})))
        .collect();
    let raw = json!({"turn": 43200, "player": {"name": "Body", "str_max": 8,
        "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000, "fatigue": 300,
        "mutations": held}});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Open the list, switch hibernation on and change the armor. Every screen
/// names the choices in both languages at both sizes, and a replayed
/// game is the same.
#[test]
fn the_list_switches_powers_and_changes_the_armor() {
    let mut game = imported(&["HIBERNATE", "SUBDERMALARMOR", "GRAZER", "PROBOSCIS"]);
    game.open_panel(ID).unwrap();
    for frame in frames(&game) {
        let packed: String = frame.split_whitespace().collect();
        assert!(
            packed.contains("몸능력") || packed.contains("Bodypowers"),
            "{frame}"
        );
        assert!(
            packed.contains("갑각바꾸기") || packed.contains("Changearmor"),
            "{frame}"
        );
    }
    // The switch of hibernation is the first of `BodyPower::ALL`.
    game.choose(ID, 1, Deed::Act('.')).unwrap();
    assert!(game.mission.world.body_power_on(BodyPower::Hibernate));
    game.choose(ID, SHELL, Deed::Act('.')).unwrap();
    assert_eq!(game.mission.world.shell_form(), Some(ShellForm::Chimera));
    for frame in frames(&game) {
        let packed: String = frame.split_whitespace().collect();
        assert!(
            packed.contains("동면에들기") || packed.contains("Hibernate"),
            "{frame}"
        );
    }
    let again = replayed(&game);
    assert_eq!(again.mission.world.shell_form(), Some(ShellForm::Chimera));
    assert!(again.mission.world.body_power_on(BodyPower::Hibernate));
    // A body that is not full lies down for ten hours only.
    let before = game.mission.world.elapsed_moves();
    game.choose(ID, HIBERNATE, Deed::Act('.')).unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
}

/// A survivor without these traits has no list, so nothing new appears.
#[test]
fn others_have_no_list() {
    let mut game = imported(&[]);
    assert!(game.lists().all(|list| list.id != ID));
    assert!(game.open_panel(ID).is_err());
}
