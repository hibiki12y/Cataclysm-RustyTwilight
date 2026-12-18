//! Health and medicine use independent data without changing single-bar checkpoints.

use crt_core::{BodyPart, Catalog};
use serde_json::{json, Value};

fn catalog(records: &[Value]) -> anyhow::Result<Catalog> {
    Catalog::from_json(&serde_json::to_string(records)?)
}

/// Load the checkout's real bandages. The single-bar action retains the old
/// byte representation, while a dressing loses one level after the first second.
#[test]
fn bn_bandages_and_health_pools() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let pack = data.bandage().unwrap();
    assert_eq!(pack.healing(), 20);
    assert_eq!(
        serde_json::to_string(&pack).unwrap(),
        r#"{"charges":3,"power":4,"move_cost":300}"#
    );
    let rules = data.injury_rules();
    assert_eq!((rules.bleed_max_intensity, rules.bleed_increment), (3, 1));
    assert_eq!(
        (rules.bleed_decay_seconds, rules.bleed_max_seconds),
        (120, 0)
    );
    let dressing = rules.treatment().unwrap();
    assert_eq!(
        (
            dressing.level,
            dressing.move_cost,
            dressing.duration_seconds
        ),
        (4, 300, 86_400)
    );
    assert_eq!(
        (
            dressing.bleed_percent,
            dressing.bite_percent,
            dressing.infect_percent
        ),
        (90, 0, 0)
    );
    for part in BodyPart::ALL {
        assert_eq!([1, 8, 20].map(|s| rules.max_hp(part, s)), [63, 84, 120]);
        assert_eq!(dressing.immediate(part), 0);
        let percent = match part {
            BodyPart::Head | BodyPart::Eyes | BodyPart::Torso => 75,
            _ => 100,
        };
        for (remaining, intensity) in [
            (86400, 5),
            (86399, 4),
            (21600, 2),
            (21599, 1),
            (1, 1),
            (0, 0),
        ] {
            assert_eq!(dressing.intensity(remaining), intensity);
            assert_eq!(
                dressing.healing_per_day_x100(part, remaining),
                u32::from(intensity) * percent
            );
        }
    }
}

fn anatomy() -> Vec<Value> {
    let mut records = vec![json!({"type": "GENERIC", "id": "stone"})];
    for (index, part) in BodyPart::ALL.into_iter().enumerate() {
        records.push(json!({
            "type":"body_part", "id":part.id(), "hit_size_relative":[1,1,1],
            "main_part":part.main().id(), "base_hp":30 + index
        }));
    }
    records
}

/// Give each target its own value, including eyes. Hits and a serialized
/// treatment choice must agree on the six independent pools in either order.
#[test]
fn eye_hits_use_head_health_without_overwriting_it() {
    let mut records = anatomy();
    let data = catalog(&records).unwrap();
    let rules = data.injury_rules();
    assert_eq!(rules.treatment(), None);
    assert_eq!(
        BodyPart::MAIN.map(|p| rules.base_hp(p)),
        [30, 31, 33, 34, 35, 36]
    );
    assert_eq!(BodyPart::Eyes.main(), BodyPart::Head);
    assert_eq!(rules.max_hp(BodyPart::Eyes, 8), 55);
    for part in BodyPart::ALL {
        assert_eq!(BodyPart::MAIN[part.main_index()], part.main());
        assert_eq!(BodyPart::from_id(part.id()), Some(part));
        assert_eq!(
            serde_json::from_value::<BodyPart>(json!(part.id())).unwrap(),
            part
        );
    }
    records.reverse();
    assert_eq!(catalog(&records).unwrap().injury_rules(), rules);
}

fn treatment() -> Vec<Value> {
    vec![
        json!({"type":"COMESTIBLE", "id":"bandages", "copy-from":"gauze"}),
        json!({"type":"COMESTIBLE", "abstract":"gauze", "charges":2, "use_action":{
            "type":"heal", "bandages_power":6, "move_cost":120, "limb_power":5.5,
            "bleed":0.7, "bite":0.25, "infect":0.04
        }}),
        json!({"type":"effect_type", "id":"bandaged", "int_dur_factor":"30 m",
            "max_duration":"2 h", "max_intensity":4, "max_effective_intensity":2,
            "base_mods":{"healing_rate":[2,1],"healing_head":[50],"healing_torso":[50]},
            "scaling_mods":{"healing_rate":[3],"healing_head":[10]}
        }),
        json!({"type":"effect_type", "id":"bleed", "max_intensity":5,
            "int_add_val":2, "int_decay_tick":10, "max_duration":"1 hour"
        }),
    ]
}

/// Resolve a deferred heal action against effects from another record.
/// Test the duration, intensity and effective healing caps independently.
#[test]
fn inherited_heal_action_and_custom_effects() {
    let mut records = treatment();
    let data = catalog(&records).unwrap();
    let rules = data.injury_rules();
    assert_eq!((rules.bleed_max_intensity, rules.bleed_increment), (5, 2));
    assert_eq!(
        (rules.bleed_decay_seconds, rules.bleed_max_seconds),
        (10, 3600)
    );
    let dressing = rules.treatment().unwrap();
    assert_eq!(
        (
            dressing.level,
            dressing.move_cost,
            dressing.duration_seconds
        ),
        (6, 120, 7200)
    );
    assert_eq!(
        (
            dressing.bleed_percent,
            dressing.bite_percent,
            dressing.infect_percent
        ),
        (70, 25, 4)
    );
    assert_eq!(dressing.intensity(7200), 4);
    for (part, immediate, rate) in [
        (BodyPart::Head, 4, 300),
        (BodyPart::Torso, 8, 250),
        (BodyPart::LegR, 5, 500),
    ] {
        assert_eq!(dressing.immediate(part), immediate);
        assert_eq!(dressing.healing_per_day_x100(part, 7200), rate);
    }
    assert_eq!(dressing.healing_per_day_x100(BodyPart::Head, 1799), 100);
    records.reverse();
    assert_eq!(catalog(&records).unwrap().injury_rules(), rules);
}

/// Change only the extended medicine data. Legacy stats remain the same,
/// but the serialized rules used by injury checkpoints must change.
#[test]
fn treatment_changes_only_the_injury_rules() {
    let original = catalog(&treatment()).unwrap();
    for (index, key, value) in [
        (1, "bleed", json!(0.65)),
        (2, "int_dur_factor", json!("5 minutes")),
        (3, "int_decay_tick", json!(0)),
    ] {
        let mut records = treatment();
        if index == 1 {
            records[index]["use_action"][key] = value;
        } else {
            records[index][key] = value;
        }
        let changed = catalog(&records).unwrap();
        assert_eq!(original.bandage(), changed.bandage());
        assert_ne!(
            serde_json::to_value(original.injury_rules()).unwrap(),
            serde_json::to_value(changed.injury_rules()).unwrap(),
            "{key}"
        );
    }
}

/// Reject impossible pools, invalid probabilities and unusable effects
/// while the loader can still name the offending property.
#[test]
fn invalid_anatomy_and_medicine_report_the_bad_field() {
    for (key, value) in [
        ("main_part", json!("head")),
        ("essential", json!(false)),
        ("base_hp", json!(0)),
        ("base_hp", json!(65535)),
    ] {
        let mut records = anatomy();
        records[1][key] = value;
        let message = format!("{:#}", catalog(&records).unwrap_err());
        assert!(message.contains(key), "{message}");
    }
    for (index, key, value) in [
        (1, "bleed", json!(1.01)),
        (1, "infect", json!("0.5")),
        (1, "bite", json!(-0.1)),
        (1, "head_power", json!(-1)),
        (2, "int_dur_factor", json!("0 s")),
        (2, "int_dur_factor", json!("999999999 days")),
        (2, "max_effective_intensity", json!(-1)),
        (3, "max_intensity", json!(256)),
        (3, "int_decay_tick", json!(-5)),
    ] {
        let mut records = treatment();
        if index == 1 {
            records[index]["use_action"][key] = value;
        } else {
            records[index][key] = value;
        }
        let message = format!("{:#}", catalog(&records).unwrap_err());
        assert!(message.contains(key), "{message}");
    }
    for index in [2, 3] {
        let mut records = treatment();
        records.push(records[index].clone());
        let message = format!("{:#}", catalog(&records).unwrap_err());
        assert!(message.contains("duplicate"), "{message}");
    }
}
