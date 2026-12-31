//! The corpse list for bodies that lay on the ground of a BN save.
use super::*;
use serde_json::json;
use std::fs;

const NOW: i64 = 302_400;

/// The ground is open: in a room without light nothing can be butchered.
/// A zombie that is due to rise, a dog that BN had pulped and one that it had
/// field dressed, all next to a survivor with a butcher knife.
fn morgue(test: &str) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-morgue-{test}-{}", std::process::id()));
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let body = |kind: &str, hours: i64, damage: u32, rot: u32, tags: &[&str]| {
        json!([{"typeid":"corpse","corpse":kind,"bday":NOW - hours * 3600,"active":true,
            "damaged":damage,"rot":rot,"item_tags":tags}])
    };
    let ground = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_dirt",144]],"items":[
        6, 5, body("mon_zombie", 12, 0, 8640, &[]),
        5, 6, body("mon_dog", 13, 4000, 90_000, &["PULPED"]),
        5, 4, body("mon_dog", 13, 0, 43_200, &["FIELD_DRESS"])
    ]}]);
    let source = json!({"turn":NOW,"player":{"id":1,"name":"Mortician","abs_pos":[5,5,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],"inv":[{"typeid":"knife_butcher"}]}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]});
    fs::write(dir.join("maps/0.0.0/0.0.0.map"), ground.to_string()).unwrap();
    for (file, value) in [
        ("test.sav", source),
        ("o.0.0", region),
        ("master.gsav", json!({"active_missions":[]})),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let save = crt_core::BnSave::load_world(&dir.join("test.sav"), data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

fn reload(s: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, s).unwrap();
    let resumed = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(bytes, crate::checkpoint::encode(data, &resumed).unwrap());
    resumed
}

/// A directional smash must pulp the revivable body on that tile before it
/// hits the ground. Compare the result with the recorded corpse command.
#[test]
fn scenario_smash_pulps_the_selected_zombie_before_the_ground() {
    use crate::client::{
        tests::{shelter, Table},
        Input,
    };

    let mut game = shelter();
    game.mission.world = morgue("smash").mission.world;
    let mut recorded = Session::new(game.mission.clone());
    let mut table = Table::new(&game);
    table.press(Input::Char('X'), &mut game);
    table.press(Input::Right, &mut game);
    assert_eq!(game.commands(), "@c1x");
    assert!(game.mission.homestead_report().is_none());
    let world = &game.mission.world;
    let zombie = world.corpses().find(|c| c.monster == "mon_zombie").unwrap();
    assert!(zombie.pulped && zombie.revive_at.is_none());
    assert!(world.elapsed_moves() > 0);
    recorded.replay(game.commands()).unwrap();
    assert_eq!(state(world), state(&recorded.mission.world));
}

/// The list names each species with its rot and tells which body will rise.
/// Pulp the zombie and butcher a dog with the usual keys. The next screen
/// after a load shows what is left, and nobody has risen.
#[test]
fn imported_bodies_are_listed_pulped_and_butchered() {
    let mut s = morgue("list");
    s.replay("@c").unwrap();
    screens(&s, |lang, screen| {
        for (state, rot, kind) in [
            (
                ("부활 ", "Revive "),
                ("부패도 10%", "Rot 10%"),
                lang.text("좀비", "Zombie"),
            ),
            (
                ("파괴됨", "Pulped"),
                ("부패", "Rotten"),
                lang.text("개", "Labrador mutt"),
            ),
            (
                ("부활 불가", "Inert"),
                ("부패도 50%", "Rot 50%"),
                lang.text("개", "Labrador mutt"),
            ),
        ] {
            let row = screen.lines().find(|row| {
                let has = |(ko, en): (&str, &str)| row.contains(lang.text(ko, en));
                has(state) && has(rot) && row.contains(kind)
            });
            assert!(row.is_some(), "{state:?} {kind}: {screen}");
        }
        assert!(screen.contains("butchering 25"), "{screen}");
    });
    s.replay("x").unwrap();
    let mut s = reload(&s);
    s.replay("@c").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("부활 ", "Revive "))
                || screen.contains(lang.text("부활 불가", "Inert"))
        );
        let pulped = lang.text("파괴됨", "Pulped");
        assert_eq!(screen.matches(pulped).count(), 2, "{screen}");
    });
    // B opens the list at the third body; the first way is quick butchery.
    s.replay("3b.").unwrap();
    s.cancel();
    let mut s = reload(&s);
    s.replay("@c").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("부활 불가", "Inert")),
            "{screen}"
        );
        assert_eq!(
            screen.matches(lang.text("개", "Labrador mutt")).count(),
            1,
            "{screen}"
        );
    });
    let w = &s.mission.world;
    let meat = |it: &crt_core::ItemInstance| w.item_id(it.kind) == "meat";
    assert!(w.instances().any(|it| meat(&it)));
    assert_eq!((w.monsters().len(), w.corpses().count()), (0, 2));
}

/// Wait beside the zombie until it gets up, with a load just before and just
/// after. The body leaves the list when the creature is on the map.
#[test]
fn an_imported_body_leaves_the_list_when_it_rises() {
    let mut s = morgue("rise");
    let zombie = |s: &Session| {
        s.mission
            .world
            .corpses()
            .find(|c| c.revive_at.is_some())
            .cloned()
    };
    while zombie(&s).is_some() {
        let due = zombie(&s).unwrap().revive_at.unwrap();
        if due - s.mission.world.elapsed_moves() <= 100 {
            assert!(s.mission.world.monsters().is_empty());
            s = reload(&s);
        }
        s.key('.').unwrap();
        assert!(s.mission.world.elapsed_moves() < 180_000, "nobody rose");
    }
    let mut s = reload(&s);
    let [risen] = s.mission.world.monsters() else {
        panic!("one creature");
    };
    assert_eq!((risen.kind.id(), risen.hp), ("mon_zombie", 56));
    s.replay("@c").unwrap();
    screens(&s, |lang, screen| {
        assert!(!screen.contains(lang.text("좀비", "Zombie")), "{screen}");
        assert_eq!(
            screen.matches(lang.text("개", "Labrador mutt")).count(),
            2,
            "{screen}"
        );
    });
    s.replay("v").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains("mon_zombie") || screen.contains(lang.text("좀비", "zombie")),
            "{screen}"
        );
    });
}
