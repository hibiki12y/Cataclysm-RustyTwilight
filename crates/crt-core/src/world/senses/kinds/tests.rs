use super::*;
use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};
use serde_json::json;

fn shelter(wave: Wave) -> Result<World<'static>> {
    let (data, maps) = checkout();
    let (mut world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()?
                .start_location("sloc_shelter")
                .unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave,
        },
    )?;
    world.clear_starting_monsters(world.player())?;
    world.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
    Ok(world)
}

/// What: every remembered square of a shelter names the ground and furniture
/// that the survivor saw, and still does after a reload. Why: only a letter
/// came back, and a page that connected later drew the wrong walls. How: look
/// around, save, restore, and compare with the map. Broken numbers are refused.
#[test]
fn a_reload_keeps_the_kinds_of_remembered_squares() -> Result<()> {
    let world = shelter(Wave::CURRENT)?;
    let saved = world.snapshot()?;
    let mut restored = shelter(Wave::CURRENT)?;
    restored.restore_snapshot(&saved, |_| unreachable!())?;
    for game in [&world, &restored] {
        let kinds = game.remembered_kinds();
        let mut known = 0;
        for p in super::super::points(game.map()) {
            let place = usize::from(game.remembered_kind(p));
            assert_eq!(place > 0, game.remembered(p).is_some(), "{p:?}");
            if place > 0 {
                let cell = game.map().at(p).unwrap();
                let (terrain, furniture) = kinds[place - 1];
                assert_eq!(terrain.id, cell.terrain.id);
                assert_eq!(furniture.map(|f| &f.id), cell.furniture.map(|f| &f.id));
                known += 1;
            }
        }
        assert!(known > 20 && kinds.iter().any(|(_, f)| f.is_some()));
    }
    assert_eq!(json!(restored.snapshot()?), json!(saved));
    let mut bad = json!(saved);
    bad["senses"]["kinds"] = json!([["t_floor", null]]);
    let bad = serde_json::from_value(bad)?;
    assert!(shelter(Wave::CURRENT)?
        .restore_snapshot(&bad, |_| unreachable!())
        .is_err());
    Ok(())
}

/// What: a game of an earlier wave keeps only letters. Why: its saves must
/// stay as they were. How: the same shelter under the rules of each public
/// release that remembers letters.
#[test]
fn earlier_games_keep_only_letters() -> Result<()> {
    for release in ["0.212.0", "0.213.0", "0.214.0", "0.215.0", "0.216.0"] {
        let world = shelter(Wave::of_release(release).unwrap())?;
        assert!(world.remembered(world.player()).is_some());
        assert_eq!(world.remembered_kind(world.player()), 0);
        assert!(json!(world.snapshot()?)["senses"].get("kinds").is_none());
    }
    Ok(())
}

/// What: runs count the squares from the first one and end with the last
/// known kind. Why: the list goes into every save. How: write, read back, and
/// refuse an empty run and one longer than any map.
#[test]
fn runs_hold_the_kinds_of_the_squares() {
    let mut kinds = Kinds::default();
    for square in [2, 3, 5] {
        kinds.set(square, 4);
    }
    kinds.set(5, 0);
    let saved = json!(kinds);
    assert_eq!(saved, json!([[2, 0], [2, 4]]));
    let read: Kinds = serde_json::from_value(saved).unwrap();
    assert!(read.known().eq([(2, 4), (3, 4)]));
    for bad in [json!([[0, 1]]), json!([[u32::MAX, 1]])] {
        assert!(serde_json::from_value::<Kinds>(bad).is_err());
    }
}
