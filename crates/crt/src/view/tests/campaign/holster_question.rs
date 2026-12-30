//! BN `avatar_action::wield` asks "Draw %1$s from %2$s?" before the hands take
//! a holster that holds something.
use serde_json::{json, Value};

use super::{
    open_vessel::{one, press, reloaded, replays, shows, survivor},
    *,
};

const QUESTION: (&str, &str) = ("꺼냅니까?", "Draw Glock 19 from");

fn holster(name: &str, inside: &[&str]) -> Value {
    let inside: Vec<_> = inside.iter().map(|id| json!({"typeid":id})).collect();
    json!({"typeid":name,"contents":{"items":inside}})
}

fn wearing(name: &str, inside: &[&str]) -> Session<'static> {
    let gear = json!({"worn":[{"typeid":"backpack"},holster(name, inside)]});
    survivor(gear, json!([]))
}

/// Find the holster by its name in the bag and take it in hand.
fn choose_holster(game: &mut Session<'static>) {
    press(game, ";/deep.x");
}

/// What: `w` on a worn holster with a pistol asks. Yes draws the pistol, and
/// no takes the holster in hand with the pistol in it. So does Esc.
/// Why: BN `query_yn` takes Esc for no and then goes on with the holster.
/// How: open the question from the bag, read it in both languages, load it
/// from a save, give each answer and replay the records.
#[test]
fn w_on_a_worn_holster_offers_what_is_inside() {
    for (answer, draws) in [("y", true), ("n", false), ("\u{1b}", false)] {
        let start = || wearing("bholster", &["glock_19"]);
        let mut game = start();
        let holster = one(&game, "bholster");
        let gun = game.mission.world.offered_draw(holster).unwrap().id;
        choose_holster(&mut game);
        shows(&game, &[QUESTION]);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        let mut game = reloaded(&game);
        press(&mut game, answer);
        let w = &game.mission.world;
        assert_eq!(w.weapon_instance(), Some(if draws { gun } else { holster }));
        assert_eq!(w.nested(holster).next().is_none(), draws);
        assert!(game.panel().is_none());
        assert!(w.elapsed_moves() > 0);
        replays(&game, start());
    }
}

/// What: an empty holster goes into the hands without a question.
/// Why: BN asks only if the holster has contents.
/// How: choose the holster in the bag.
#[test]
fn w_on_an_empty_holster_asks_nothing() {
    let mut game = wearing("bholster", &[]);
    let holster = one(&game, "bholster");
    choose_holster(&mut game);
    assert!(game.panel().is_none());
    assert_eq!(game.mission.world.weapon_instance(), Some(holster));
}

/// What: with wine in the hands BN's question about the glass comes first and
/// that about the holster second.
/// Why: BN `avatar_action::wield` empties the hands before it looks at the holster.
/// How: hold a full glass, choose the holster, drop the glass and draw.
#[test]
fn the_glass_comes_before_the_holster() {
    let glass = json!({"typeid":"glass","contents":{"items":[
        {"typeid":"wine_noir","charges":10}]}});
    let start = || {
        let worn = json!([{"typeid":"backpack"},holster("bholster", &["glock_19"])]);
        survivor(json!({"weapon":glass,"worn":worn}), json!([]))
    };
    let mut game = start();
    let holster = one(&game, "bholster");
    let gun = game.mission.world.offered_draw(holster).unwrap().id;
    choose_holster(&mut game);
    shows(&game, &[("내려놓습니까?", "Stop wielding")]);
    press(&mut game, "2");
    shows(&game, &[QUESTION]);
    press(&mut game, "y");
    assert_eq!(game.mission.world.weapon_instance(), Some(gun));
    replays(&game, start());
}

/// What: yes about a belt that has room for more opens its page, where the
/// player draws or puts something in. Nothing is drawn yet.
/// Why: BN `holster_actor::use` draws at once only from a full holster.
/// How: wear a tool belt with one knife, answer yes and draw from the page.
#[test]
fn a_belt_with_room_shows_its_page() {
    let start = || wearing("tool_belt", &["knife_combat"]);
    let mut game = start();
    let belt = one(&game, "tool_belt");
    let knife = game.mission.world.offered_draw(belt).unwrap().id;
    press(&mut game, ";/tool belt.xy");
    assert_eq!(game.mission.world.weapon_instance(), None);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    shows(&game, &[("넣고 꺼내기", "1/6")]);
    press(&mut game, "\n");
    shows(&game, &[("컴뱃 나이프", "combat knife")]);
    let mut game = reloaded(&game);
    press(&mut game, "\n");
    assert_eq!(game.mission.world.weapon_instance(), Some(knife));
    replays(&game, start());
}
