//! Throw bolas with the ordinary throw menu. The hit zombie keeps them until
//! it breaks free, and a netted pet is let go from its own menu.
use super::mobility::leash::{pen_with, reload};
use super::*;
use crt_core::Binding;
use serde_json::{json, Value};

fn carried(s: &Session, id: &str) -> Option<u64> {
    let world = &s.mission.world;
    world
        .instances()
        .find(|i| i.position.is_none() && world.item_id(i.kind) == id)
        .map(|i| i.id)
}

fn pen(name: &str, target: Value) -> Session<'static> {
    pen_with(name, Start::default(), |raw| {
        raw["player"]["skills"] = json!({"throw":10});
        raw["player"]["dex_max"] = json!(14);
        raw["player"]["inv"] = json!((0..8)
            .map(|_| json!({"typeid":"bolas"}))
            .collect::<Vec<_>>());
        raw["active_monsters"] = json!([target]);
    })
}

/// Throw bolas, one after the other, until the only monster is held.
fn tangle(s: &mut Session, aim: &str) {
    for _ in 0..8 {
        let id = carried(s, "bolas").expect("bolas left");
        s.replay(&format!(";{id}@{aim}.")).unwrap();
        assert_eq!(s.mission.last.unwrap().0, Outcome::Thrown);
        if s.mission.world.monsters()[0].bound().is_some() {
            return;
        }
    }
    panic!("no throw tangled the target");
}

/// The thrown bolas stay on the zombie, not on the floor, and hold it through
/// a save. They return to the floor when it breaks free.
#[test]
fn thrown_bolas_hold_a_zombie_until_it_breaks_free() {
    let mut s = pen(
        "tangle",
        json!({"typeid":"mon_zombie","pos_abs":[4,2,0],"hp":80,"speed":1}),
    );
    tangle(&mut s, "");
    let world = &s.mission.world;
    let target = &world.monsters()[0];
    assert_eq!(target.bound(), Some(Binding::Bolas));
    let site = target.position;
    let held = |s: &Session| {
        let world = &s.mission.world;
        world
            .instances()
            .filter(|i| world.item_id(i.kind) == "bolas" && i.position == Some(site))
            .count()
    };
    assert_eq!(held(&s), 0);
    let mut s = reload(&s);
    for _ in 0..200 {
        if s.mission.world.monsters()[0].bound().is_none() {
            break;
        }
        s.key('.').unwrap();
    }
    assert!(s.mission.world.monsters()[0].bound().is_none());
    assert_eq!(held(&s), 1);
}

/// Bolas thrown at the pet hold it for good: a pet does not struggle. The
/// untie row of the pet menu lets it go and leaves the bolas on the floor.
#[test]
fn a_netted_pet_is_let_go_from_its_menu() {
    let dog = json!({"typeid":"mon_dog","pos_abs":[4,2,0],"hp":60,"friendly":-1,"speed":1,
        "effects":{"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1,"permanent":true}}}});
    let mut s = pen("netted-pet", dog);
    tangle(&mut s, "");
    let mut s = reload(&s);
    s.replay("..........").unwrap();
    s.key('d').unwrap();
    assert!(s.mission.world.monsters()[0].bound().is_some());
    let site = s.mission.world.monsters()[0].position;
    s.replay("_6").unwrap();
    shows(&s, &[("K 풀어주기", "K Untie")]);
    s.key('k').unwrap();
    shows(&s, &[("동물을 풀어줬습니다.", "Pet untied.")]);
    assert!(s.mission.world.monsters()[0].bound().is_none());
    let world = &s.mission.world;
    let loose = world
        .instances()
        .any(|i| world.item_id(i.kind) == "bolas" && i.position == Some(site));
    assert!(loose);
}
