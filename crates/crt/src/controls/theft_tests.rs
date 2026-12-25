use super::*;
use crate::{
    client::tests::assert_same,
    controls::gear_testing::{check_frames, game, reload},
    mission::CampaignRules,
};
use crt_core::{Item, Point, Wave};

/// The faction of the refugee who owns the things of these tests.
const THEIRS: &str = "free_merchants";

fn bytes(game: &Session) -> String {
    serde_json::to_string(&game.mission.world.snapshot().unwrap()).unwrap()
}

fn kind(game: &Session, id: &str) -> Item {
    game.mission.world.map().catalog().item_kind(id).unwrap()
}

fn lay(game: &mut Session, at: Point, id: &str, owner: Option<&str>) -> u64 {
    let world = &mut game.mission.world;
    world.place_item_by_id(at, id, 1).unwrap();
    let kind = world.map().catalog().item_kind(id).unwrap();
    let new = world
        .instances()
        .filter(|it| it.position == Some(at) && it.kind == kind)
        .map(|it| it.id)
        .max()
        .unwrap();
    world.set_item_owner(new, owner).unwrap();
    new
}

fn keys(game: &mut Session, keys: &str) {
    for key in keys.chars() {
        game.key(key).unwrap();
    }
}

fn carried(game: &Session, id: u64) -> bool {
    game.mission
        .world
        .instance(id)
        .is_some_and(|it| it.position.is_none())
}

/// Squares around the start that a step can reach, with the key of the step.
fn open_step(game: &Session) -> (char, Point) {
    let here = game.mission.world.player();
    [('d', 1, 0), ('a', -1, 0), ('s', 0, 1), ('w', 0, -1)]
        .into_iter()
        .find_map(|(key, dx, dy)| {
            let at = Point {
                x: here.x.checked_add_signed(dx)?,
                y: here.y.checked_add_signed(dy)?,
            };
            let mut probe = Session::new(game.mission.clone());
            let _ = probe.key(key);
            (probe.mission.world.player() == at).then_some((key, at))
        })
        .expect("an open square beside the start")
}

/// A resident of the owning faction who stands where the survivor is seen.
fn witness(game: &mut Session) -> u32 {
    let here = game.mission.world.player();
    let (_, step) = open_step(game);
    let id = (-1i16..=1)
        .flat_map(|dx| (-1i16..=1).map(move |dy| (dx, dy)))
        .filter_map(|(dx, dy)| {
            Some(Point {
                x: here.x.checked_add_signed(dx)?,
                y: here.y.checked_add_signed(dy)?,
            })
        })
        .filter(|&at| at != here && at != step)
        .find_map(|at| {
            let mut probe = game.mission.world.clone();
            let id = probe.spawn_npc("refugee_UyenTran", at).ok()?;
            (probe.npc(id)?.faction == THEIRS).then_some(())?;
            game.mission.world.spawn_npc("refugee_UyenTran", at).ok()
        })
        .expect("a square for a resident");
    assert_eq!(game.mission.world.npc(id).unwrap().faction, THEIRS);
    id
}

fn start(items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let (mut game, _) = game(CampaignRules::default(), &[]);
    let (_, at) = open_step(&game);
    let ids = items
        .iter()
        .map(|id| lay(&mut game, at, id, Some(THEIRS)))
        .collect();
    (game, ids)
}

/// Taking somebody's thing asks first. "No" changes nothing and records
/// nothing; "yes" takes it, and the recorded keys give the same game again.
#[test]
fn a_pickup_of_their_thing_asks_and_no_changes_nothing() {
    let (mut game, ids) = start(&["rag"]);
    let id = ids[0];
    let before = bytes(&game);
    keys(&mut game, &format!(",{id}."));
    check_frames(&game, |language| {
        vec![language
            .text("절도입니다. y예 n아니오", "Theft? y yes n no")
            .into()]
    });
    // Another key asks again.
    keys(&mut game, "z");
    assert!(game.theft.is_some());
    keys(&mut game, "n");
    assert!(game.theft.is_none());
    assert_eq!(bytes(&game), before);
    assert_eq!(game.commands(), "");

    keys(&mut game, ".y");
    assert!(carried(&game, id));
    assert_eq!(game.mission.world.item_owner(id), None);
    assert_eq!(game.commands(), format!(",{id}.y"));
    let mut copy = start(&["rag"]).0;
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "replayed");
    assert_same(&game, &reload(&game), "saved");
}

/// A step, which picks up what lies there, leaves other people's things and
/// takes the rest without a question.
#[test]
fn a_step_leaves_their_things() {
    let (mut game, _) = game(CampaignRules::default(), &[]);
    let (key, at) = open_step(&game);
    let theirs = lay(&mut game, at, "rag", Some(THEIRS));
    let free = lay(&mut game, at, "rag", None);
    keys(&mut game, &key.to_string());
    assert!(game.theft.is_none());
    assert!(!carried(&game, theirs) && carried(&game, free));
    assert_eq!(game.mission.world.item_owner(theirs), Some(THEIRS));
}

/// "Always" and "never" answer for later times, are saved and can be changed
/// in the list of pickup rules.
#[test]
fn the_thief_mode_is_kept_and_listed() {
    let (mut game, ids) = start(&["rag", "rock"]);
    let (rag, rock) = (ids[0], ids[1]);
    keys(&mut game, &format!(",{rag}.v"));
    assert_eq!(game.mission.world.thief_mode(), ThiefMode::Never);
    assert!(!carried(&game, rag));
    keys(&mut game, &format!(",{rag}."));
    assert!(game.theft.is_none());
    assert!(!carried(&game, rag));
    check_frames(&game, |language| {
        vec![language
            .text("남의 것은 건드리지", "You leave their things")
            .into()]
    });
    keys(&mut game, ",m");
    let mut copy = start(&["rag", "rock"]).0;
    copy.replay(game.commands()).unwrap();
    assert_eq!(copy.mission.world.thief_mode(), ThiefMode::Never);

    game.open_panel("pickup-rules").unwrap();
    check_frames(&game, |language| {
        vec![language.text("남의 것: 안 가짐", "Theirs: never").into()]
    });
    game.pick("pickup-rules", 0, 'h').unwrap();
    assert_eq!(game.mission.world.thief_mode(), ThiefMode::Always);
    keys(&mut game, "\u{1b}");
    keys(&mut game, &format!(",{rock}."));
    assert!(carried(&game, rock));
    assert_same(&game, &reload(&game), "saved");
}

/// Somebody of the owner who sees the theft cries out, marks the goods and
/// wants them back. The mark stays through a save.
#[test]
fn a_witness_of_their_faction_is_heard_and_remembered() {
    let (mut game, ids) = start(&["rag"]);
    let id = ids[0];
    let resident = witness(&mut game);
    keys(&mut game, &format!(",{id}.y"));
    assert!(carried(&game, id));
    assert_eq!(game.mission.world.goods_wanted_by(), Some(resident));
    let name = game.mission.world.npc(resident).unwrap().name.clone();
    check_frames(&game, |language| {
        vec![
            name.clone(),
            language.text("다 봤어!", "saw you take that!").into(),
        ]
    });
    let loaded = reload(&game);
    assert_eq!(loaded.mission.world.goods_wanted_by(), Some(resident));
    assert_same(&game, &loaded, "saved after a witnessed theft");
}

/// Eating their food in front of them warns, and the fourth time they attack.
#[test]
fn eating_their_food_before_them_warns_then_angers() {
    let (mut game, ids) = start(&["gum"; 4]);
    let resident = witness(&mut game);
    for (i, id) in ids.iter().enumerate() {
        keys(&mut game, &format!(",{id}!"));
        if game.menu.confirm_meal {
            keys(&mut game, ".");
        }
        assert!(game.theft.is_some(), "asked for serving {i}");
        keys(&mut game, "y");
        assert_eq!(
            game.mission.world.pack_charges(*id),
            Some(9),
            "serving {i} not consumed: last={:?}",
            game.mission.last
        );
        assert_eq!(game.mission.world.theft_warnings(THEIRS), i as u32 + 1);
        assert_eq!(game.mission.world.npc(resident).unwrap().hostile, i == 3);
    }
}

/// Taking apart asks too; "no" leaves the thing whole.
#[test]
fn taking_their_thing_apart_asks() {
    let (mut game, ids) = start(&["hairpin_picklock"]);
    let id = ids[0];
    let before = bytes(&game);
    keys(&mut game, &format!(",{id}z"));
    assert!(game.theft.is_some());
    keys(&mut game, "n");
    assert_eq!(bytes(&game), before);
    keys(&mut game, "zy");
    assert!(game.mission.world.instance(id).is_none(), "taken apart");
    let mut copy = start(&["hairpin_picklock"]).0;
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "replayed");
}

/// A campaign of a released version knows no owners and asks nothing.
#[test]
fn an_old_campaign_asks_nothing() {
    let old = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let (mut game, _) = game(old, &[]);
    let (_, at) = open_step(&game);
    let world = &mut game.mission.world;
    world.place_item_by_id(at, "rag", 1).unwrap();
    let rag = kind(&game, "rag");
    let id = game
        .mission
        .world
        .instances()
        .find(|it| it.kind == rag && it.position == Some(at))
        .unwrap()
        .id;
    assert!(game.mission.world.set_item_owner(id, Some(THEIRS)).is_err());
}

/// Checks: item info shows the owning faction in both languages and sizes, and
/// touching a claimed vehicle asks first without mutating state on "no".
/// Why: verifies ownership visibility in `view/items.rs` and `controls/vehicles.rs`.
/// How: place an owned item and a claimed vehicle beside the survivor, open
/// the nearby list to check the owner line, then inspect/refuse vehicle entry.
#[test]
fn item_and_vehicle_owners_show_and_vehicle_door_asks() {
    let (mut game, ids) = start(&["rag"]);
    let id = ids[0];
    keys(&mut game, &format!(",{id}"));
    let faction = game.mission.world.faction_name(THEIRS);
    check_frames(&game, |language| {
        vec![language.text("소유", "Owner").into(), faction.clone()]
    });
    keys(&mut game, ",");

    let here = game.mission.world.player();
    let (dir, veh_id) = crt_core::Direction::ALL
        .into_iter()
        .find_map(|d| {
            let p = here.neighbor(d)?;
            let id = game
                .mission
                .world
                .spawn_vehicle("shopping_cart", p, d, 0)
                .ok()?;
            Some((d, id))
        })
        .expect("a neighbor tile that fits a shopping cart");
    game.mission
        .world
        .set_vehicle_owner(veh_id, Some(THEIRS))
        .unwrap();
    assert_eq!(game.mission.world.vehicle_claimant(veh_id), Some(THEIRS));
    let before = bytes(&game);
    assert_eq!(
        game.mission.world.theft_question(Action::Open(dir)),
        Some(THEIRS)
    );
    assert_eq!(
        game.mission.world.apply(Action::Open(dir)),
        crt_core::Outcome::Blocked
    );
    assert_eq!(bytes(&game), before);
}
