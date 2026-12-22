//! Items that a BN save tells apart from others of their type.
use super::mobility::leash::{pen_with, reload};
use super::*;
use serde_json::json;

/// A pen without animals and with a survivor who carries a hammer of each
/// sort and a conjured knife.
fn hammers(name: &str) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        save["active_monsters"] = json!([]);
        save["player"]["inv"] = json!([
            {"typeid":"hammer","item_vars":{"item_label":"Ada"}},
            {"typeid":"hammer"},
            {"typeid":"hammer","item_vars":{"item_note":"Lent by Bo"}},
            {"typeid":"knife_combat","item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"30"}},
        ]);
    })
}

fn id_of(s: &Session, kind: &str, nth: usize) -> u64 {
    let w = &s.mission.world;
    let mut found = w.instances().filter(|it| w.item_id(it.kind) == kind);
    found.nth(nth).unwrap().id
}

/// BN writes a label in place of the name, stars around the name of an item
/// with a note, and the time left behind a conjured one. Open the carried
/// list and the inventory: each sort of hammer must look different, and the
/// note itself stands with the selected item.
#[test]
fn a_label_a_note_and_the_time_left_show_in_the_lists() {
    let mut s = hammers("names");
    let noted = id_of(&s, "hammer", 2);
    s.key(';').unwrap();
    shows(
        &s,
        &[("Ada", "Ada"), ("*hammer*", "*hammer*"), ("(30s)", "(30s)")],
    );
    s.key(';').unwrap();
    s.key('i').unwrap();
    // The smallest screen has no room for the knife here.
    shows(&s, &[("Ada", "Ada"), ("*hammer*", "*hammer*")]);
    s.key('i').unwrap();
    s.replay(&format!(";{noted}")).unwrap();
    shows(&s, &[("메모: Lent by Bo", "Note: Lent by Bo")]);
}

/// A neighbor buys the plain hammer only. The list must say which items of
/// the pack it leaves out for their own label or note, and the plain one is
/// not among them.
#[test]
fn the_sale_list_names_the_items_it_refuses() {
    let mut s = hammers("sale");
    let w = &mut s.mission.world;
    let east = w.player().neighbor(crt_core::Direction::East).unwrap();
    w.spawn_npc("NPC_homeless_broker", east).unwrap();
    let ids = [0, 1, 2].map(|nth| id_of(&s, "hammer", nth));
    s.replay("\"s").unwrap();
    screens(&s, |lang, screen| {
        let reason = lang.text("고유 정보가 있어 못 팖", "Not sold, own label or data");
        let row = screen.lines().find(|row| row.contains(reason));
        let row = row.unwrap_or_else(|| panic!("{screen}"));
        let named = ids.map(|id| row.contains(&format!("#{id}")));
        assert_eq!(named, [true, false, true], "{screen}");
        assert!(
            screen.contains(&format!("#{} ×1  hammer", ids[1])),
            "{screen}"
        );
    });
}

/// The knife ends within one long wait. The line below the map must name it
/// then, also after a reload, and not after the next step.
#[test]
fn a_conjured_item_does_not_vanish_silently() {
    let mut s = hammers("vanished");
    let gone = [("combat knife 사라짐", "combat knife vanished")];
    let silent = |s: &Session| {
        screens(s, |lang, screen| {
            assert!(
                !screen.contains(lang.text("사라짐", "vanished")),
                "{screen}"
            );
        });
    };
    silent(&s);
    s.replay("~1").unwrap();
    shows(&s, &gone);
    let mut s = reload(&s);
    shows(&s, &gone);
    s.key('.').unwrap();
    silent(&s);
}
