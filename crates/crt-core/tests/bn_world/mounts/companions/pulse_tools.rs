//! Geometry, inherited timers and campaign fingerprints for EMP devices.
use super::*;

/// The bomb's pressure ends at seven squares even though an electronic
/// target at the tenth square still takes damage. Resume one move early.
#[test]
fn pressure_and_pulse_reach_independent_limits() {
    let mut raw = scene(0, &["EMPbomb"]);
    raw["player"]["abs_pos"] = json!([-11, -11, 0]);
    raw["active_monsters"] = json!([]);
    for (kind, hp, x, y) in [
        ("mon_zombie_hulk", 480, -4, -12),
        ("mon_zombie_hulk", 480, -3, -12),
        ("mon_haulerbot", 120, -1, -12),
        ("mon_haulerbot", 120, -1, -1),
    ] {
        raw["active_monsters"].as_array_mut().unwrap().push(json!({
            "typeid":kind,"hp":hp,"pos_abs":[x,y,0],
            "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}
        }));
    }
    let s = outdoors(raw);
    let mut w = start(&s);
    let target = w.player().neighbor(North).unwrap();
    let id = pull_pin(&mut w, "EMPbomb");
    assert_eq!(w.apply(Action::Throw { id, target }), Outcome::Thrown);
    let live = &w.active_explosives()[0];
    assert_eq!(live.position, target);
    assert_eq!((live.detonate_at, live.stats.radius), (1100, 10));
    w.advance_time(1099 - w.elapsed_moves() as u32).unwrap();
    let mut w = resume_from(start(&s), &w);
    let hp = |world: &World| world.monsters().iter().map(|m| m.hp).collect::<Vec<_>>();
    assert_eq!(hp(&w), [480, 480, 120, 120]);
    w.advance_time(1).unwrap();
    let health = hp(&w);
    assert!(health[0] < 480);
    assert_eq!(health[1], 480);
    assert!((20..=110).contains(&health[2]));
    assert_eq!(health[3], 120);
    assert!(w.active_explosives().is_empty());
    resume_from(start(&s), &w);
}

const TOOL: &str = "test_point_emp";
const LIVE: &str = "test_point_emp_on";

fn catalog(name: &str, radius: i32) -> &'static Catalog {
    robot_drops::extended_catalog(
        name,
        json!([
            {"type":"TOOL","id":TOOL,"copy-from":"grenade_emp","use_action":{
                "type":"transform","target":LIVE,"target_charges":2,"active":true}},
            {"type":"TOOL","id":LIVE,"copy-from":"grenade_emp_act","use_action":{
                "type":"explosion","emp_blast_radius":radius,"scrambler_blast_radius":-1}}
        ]),
    )
}

/// A zero radius reaches only the impact square. A negative sentinel
/// disables the other pulse. Changing either would change future turns.
#[test]
fn point_emp_resolves_inherited_tools_and_binds_the_radius_to_new_saves() {
    let sample = |catalog, previous: Option<Value>| {
        robot_drops::with_catalog(catalog, || -> anyhow::Result<Value> {
            let mut raw = scene(0, &[TOOL]);
            raw["active_monsters"] = json!([]);
            let s = outdoors(raw);
            let mut w = start(&s);
            let at = w.player().neighbor(North).unwrap();
            w.place_item_by_id(at, "smart_phone", 1)?;
            w.place_item_by_id(at.neighbor(East).unwrap(), "smart_phone", 1)?;
            if let Some(snapshot) = previous {
                w.restore_snapshot(&serde_json::from_value(snapshot)?, |_| unreachable!())?;
                return Ok(state(&w));
            }
            let kind = data().item_kind(TOOL).unwrap();
            let radii = w.pulse_radii(kind).unwrap();
            assert_eq!((radii.emp, radii.scrambler), (Some(0), None));
            let id = pull_pin(&mut w, TOOL);
            assert_eq!(w.apply(Action::Throw { id, target: at }), Outcome::Thrown);
            assert_eq!(w.active_explosives()[0].detonate_at, 300);
            w.advance_time(300 - w.elapsed_moves() as u32)?;
            let phones = ids(&w, "smart_phone");
            assert_eq!(w.tool_charges(phones[0]), Some(0));
            assert_eq!(w.tool_charges(phones[1]), Some(160));
            Ok(state(&w))
        })
    };
    let point = catalog("emp-point", 0);
    let saved = sample(point, None).unwrap();
    assert_eq!(sample(point, Some(saved.clone())).unwrap(), saved);
    let changed = sample(catalog("emp-wider", 1), Some(saved)).unwrap_err();
    assert!(
        format!("{changed:#}").contains("robot pulse rules changed"),
        "{changed:#}"
    );
}

/// The bad radius belongs to an optional rule. The same catalog must
/// remain readable for a campaign with only the earlier gun rules.
#[test]
fn invalid_radius_is_reported_only_when_activating_pulses() {
    robot_drops::with_catalog(catalog("emp-invalid", -2), || {
        let s = outdoors(scene(0, &[]));
        let mut w = gunfire::start(&s);
        let before = state(&w);
        let error = w.enable_robot_pulses(317).unwrap_err();
        assert!(
            error.to_string().contains("invalid pulse radius"),
            "{error}"
        );
        assert_eq!(state(&w), before);
        resume_from(gunfire::start(&s), &w);
    });
}

/// An active native device with no blast damage is just as dangerous
/// as an ordinary live grenade. One charge and the final turn are left, so
/// it must go off after two turns and never with a fresh timer.
#[test]
fn native_live_pulse_tools_cannot_be_reset_by_importing_them() {
    for (name, radius) in [
        ("grenade_emp_act", 4),
        ("scrambler_act", 4),
        ("EMPbomb_act", 10),
    ] {
        let s = outdoors(idle(
            LIGHT,
            json!([{"typeid":name,"active":true,"charges":1}]),
        ));
        let mut w = start(&s);
        let id = ids(&w, name)[0];
        let [live] = w.active_explosives() else {
            panic!("{name} is not live");
        };
        assert_eq!(live.item, Some(id));
        assert_eq!((live.detonate_at, live.stats.radius), (200, radius));
        w.advance_time(199).unwrap();
        let mut w = resume_from(start(&s), &w);
        assert_eq!(ids(&w, name), [id]);
        w.advance_time(1).unwrap();
        assert!(w.active_explosives().is_empty() && ids(&w, name).is_empty());
        resume_from(start(&s), &w);
    }
}
