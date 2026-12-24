//! Walk into a fire with ordinary keys, carry the flames out and beat them
//! out by waiting.
use super::mobility::leash::{pen_with, reload};
use super::*;
use crt_core::{FieldKind, Point};
use serde_json::json;

fn arena(name: &str) -> Session<'static> {
    let mut s = pen_with(name, Start::default(), |raw| {
        raw["player"]["str_max"] = json!(14);
        raw["player"]["worn"] = json!([{"typeid":"tshirt"},{"typeid":"jeans"}]);
        raw["player"]["inv"] = json!([]);
        raw["active_monsters"] = json!([]);
    });
    let at = s.mission.world.player();
    let east = Point { x: at.x + 1, ..at };
    s.mission.world.add_field(east, FieldKind::Fire, 3).unwrap();
    s
}

fn scorched(s: &Session) -> u32 {
    let world = &s.mission.world;
    world.instances().map(|i| world.burnt(i.id)).sum()
}

/// Stand in a fire until the survivor burns, then step out. The clothes are
/// scorched, the screen says so in both languages, and waiting puts the
/// flames out, also after a reload in between.
#[test]
fn a_survivor_on_fire_burns_until_waiting_puts_it_out() {
    let mut s = arena("ablaze");
    s.key('d').unwrap();
    for _ in 0..6 {
        if s.mission.world.on_fire() {
            break;
        }
        s.key('.').unwrap();
    }
    s.key('a').unwrap();
    assert!(s.mission.world.on_fire());
    assert!(scorched(&s) > 0);
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("불이 붙었습니다!", "You're on fire!")),
            "{screen}"
        );
    });
    s.key('i').unwrap();
    shows(&s, &[("불붙음", "On fire")]);
    s.key('i').unwrap();
    let mut s = reload(&s);
    for _ in 0..40 {
        if !s.mission.world.on_fire() {
            break;
        }
        s.key('.').unwrap();
    }
    assert!(!s.mission.world.on_fire());
    screens(&s, |lang, screen| {
        assert!(
            !screen.contains(lang.text("불이 붙었습니다!", "You're on fire!")),
            "{screen}"
        );
    });
}
