//! Fires meet the dead and the pyromaniac: a body in a fire burns, and a
//! thrown Molotov cocktail pleases a survivor who likes fire.
use super::mobility::leash::{pen_with, reload};
use super::*;
use crt_core::FieldKind;
use serde_json::{json, Value};

/// Kill a zombie, set its square alight and wait. The body takes the fire,
/// also after a reload, until it has burnt into another body or to nothing.
#[test]
fn a_body_in_a_fire_burns() {
    let mut s = pen_with("pyre", Start::default(), |raw| {
        raw["player"]["skills"] = json!({"melee":8,"unarmed":8});
        raw["player"]["str_max"] = json!(14);
        raw["active_monsters"] =
            json!([{"typeid":"mon_zombie","pos_abs":[3,2,0],"hp":1,"speed":1}]);
    });
    for _ in 0..30 {
        if s.mission.world.monsters().is_empty() {
            break;
        }
        s.key('d').unwrap();
    }
    let body = |s: &Session| {
        let corpse = s.mission.world.corpses().next();
        corpse.map(|c| (c.monster.clone(), c.burnt, c.position))
    };
    let (kind, burnt, at) = body(&s).expect("a body");
    assert_eq!((kind.as_str(), burnt), ("mon_zombie", 0));
    let burn = |s: &mut Session| {
        s.mission.world.add_field(at, FieldKind::Fire, 3).unwrap();
        s.key('.').unwrap();
    };
    for _ in 0..10 {
        burn(&mut s);
    }
    let scorched = body(&s).expect("still a body").1;
    assert!(scorched > 0);
    let mut s = reload(&s);
    assert_eq!(body(&s).unwrap().1, scorched);
    for _ in 0..600 {
        match body(&s) {
            Some((kind, ..)) if kind == "mon_zombie" => burn(&mut s),
            _ => return,
        }
    }
    panic!("the body never burnt up: {:?}", body(&s));
}

fn pleasure(s: &Session) -> Option<i32> {
    let training = s.mission.world.training()?;
    let found = training.morale_sources().into_iter();
    found
        .filter(|m| m.kind == "morale_pyromania_startfire")
        .map(|m| m.points)
        .next()
}

/// The morale of BN for a fire that the survivor throws, and none for
/// anybody without the trait. It stays through a reload.
#[test]
fn a_thrown_molotov_pleases_a_pyromaniac() {
    for (traits, liked) in [(json!(["PYROMANIA"]), true), (Value::Array(vec![]), false)] {
        let mut s = pen_with("arson", Start::default(), |raw| {
            raw["player"]["traits"] = traits;
            raw["player"]["inv"] = json!([{"typeid":"molotov_lit","charges":1,"active":true}]);
            raw["active_monsters"] = json!([]);
        });
        let world = &s.mission.world;
        let id = world
            .instances()
            .find(|i| world.item_id(i.kind) == "molotov_lit")
            .unwrap()
            .id;
        assert_eq!(pleasure(&s), None);
        s.replay(&format!(";{id}@ddddd.")).unwrap();
        assert_eq!(pleasure(&s).is_some(), liked);
        assert_eq!(pleasure(&reload(&s)).is_some(), liked);
    }
}

/// Light the floors around with a lighter from the homestead menu. As in
/// BN, a fire of a tool pleases a pyromaniac, or else they are told that it
/// is not enough; nobody else gets either.
#[test]
fn a_lit_floor_pleases_a_pyromaniac() {
    for (traits, pyro) in [(json!(["PYROMANIA"]), true), (Value::Array(vec![]), false)] {
        let mut s = pen_with("tinder", Start::default(), |raw| {
            raw["player"]["traits"] = traits;
            raw["player"]["inv"] = json!([{"typeid":"lighter","charges":20}]);
            raw["active_monsters"] = json!([]);
        });
        let (mut unsated, mut pleased) = (false, false);
        for keys in ["|6l.", "|2l.", "|4l.", "|8l."] {
            s.replay(keys).unwrap();
            let report = *s.mission.homestead_report().expect("a fire was lit");
            assert!(report.completed);
            if report.unsated && !unsated {
                shows(&s, &[("더 질러야 합니다", "You need to light more")]);
                shows(
                    &reload(&s),
                    &[("더 질러야 합니다", "You need to light more")],
                );
            }
            unsated |= report.unsated;
            pleased |= pleasure(&s).is_some();
        }
        assert_eq!((unsated, pleased), (pyro, pyro));
    }
}
