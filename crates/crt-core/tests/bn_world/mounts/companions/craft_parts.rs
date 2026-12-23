//! Ingredients with state that only the rules of a full campaign give them:
//! a shut down robot, a filter in use and a cell with a clock of its own.
use super::*;
use crate::mounts::companions::robots::robot_drops::crowd_save;
use crt_core::Wave;

const TOOLS: [&str; 5] = [
    "toolset",
    "voltmeter",
    "welding_mask",
    "control_laptop",
    "recipe_lab_elec",
];

fn workshop() -> BnSave {
    let mut raw = pen("mon_haulerbot", json!([]));
    raw["active_monsters"] = json!([]);
    raw["player"]["skills"] = [
        "fabrication",
        "mechanics",
        "electronics",
        "computer",
        "tailor",
        "traps",
    ]
    .into_iter()
    .map(|skill| (skill.to_owned(), json!({"level":10})))
    .collect::<serde_json::Map<_, _>>()
    .into();
    crowd_save(raw, json!([["t_floor", 144]]), json!([]), json!([]))
}

fn crafter(s: &BnSave) -> World<'static> {
    let mut w = reloading(s);
    if !w.parasites_enabled() {
        w.enable_parasites().unwrap();
    }
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w
}

/// Give one ingredient of each kind its state through the save, start the
/// real BN recipe that takes it, reload and abandon the job. The object that
/// comes back must have the same state, and the held part must refuse the
/// values that a loose object refuses.
#[test]
fn abandoned_work_returns_masks_robots_and_cells_unchanged() {
    let s = workshop();
    for (recipe, kind, special, bad) in [
        (
            "manhack_hatch_from_manhack",
            "bot_manhack",
            json!({"robot":{"damage":2001,"label":"Bolt","friendly":true}}),
            json!({"robot":{"damage":9999}}),
        ),
        (
            "rebreather_xl_mod_existing",
            "mask_gas",
            json!({"charges":40,"gas_mask":{"active":true,"absorbed":3}}),
            json!({"relic_turn":0}),
        ),
        (
            "hover_repulsor",
            "huge_atomic_battery_cell",
            json!({"charges":500,"relic_turn":0}),
            json!({"relic_turn":u64::MAX}),
        ),
    ] {
        let mut w = crafter(&s);
        let shelf = w.player().neighbor(East).unwrap();
        w.place_item_by_id(shelf, kind, 1).unwrap();
        let recipes = data().recipe_catalog().unwrap();
        let needs = &recipes.get(recipe).unwrap().requirements;
        for option in needs.components.iter().map(|group| {
            let own = group.iter().find(|c| c.id == kind);
            own.unwrap_or(&group[0])
        }) {
            if option.id != kind {
                let count = option.count.unsigned_abs();
                w.place_item_by_id(shelf, &option.id, count).unwrap();
            }
        }
        for tool in TOOLS {
            w.place_item_by_id(shelf, tool, 1).unwrap();
        }
        let id = ids(&w, kind)[0];
        w.update_item_state(id, |s| {
            s.vars.insert("item_label".into(), "Ada".into());
        })
        .unwrap();
        // The item itself, or the part that holds it.
        let edit = |w: &World, wanted: &str, change: &Value, inner: bool| {
            let mut raw = state(w);
            let mut found = 0;
            visit(&mut raw, "kind", &mut |m| {
                if m["kind"] == wanted && m.contains_key("count") {
                    let own = change.as_object().unwrap().clone();
                    if inner {
                        m["own"].as_object_mut().unwrap().extend(own);
                    } else {
                        m.extend(own);
                    }
                    found += 1;
                }
            });
            assert_eq!(found, 1, "{wanted}");
            let mut new = crafter(&s);
            new.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())?;
            anyhow::Ok(new)
        };
        let w = edit(&w, "toolset", &json!({"charges":10_000}), false).unwrap();
        let start = edit(&w, kind, &special, false).unwrap();
        // Everything but its number and its square.
        let shape = |w: &World| {
            let mut raw = state(w);
            let mut found = Vec::new();
            visit(&mut raw, "kind", &mut |m| {
                if m["kind"] == kind && m.contains_key("count") {
                    let mut m = m.clone();
                    m.remove("id");
                    m.remove("position");
                    found.push(Value::from(m));
                }
            });
            assert_eq!(found.len(), 1, "{kind}");
            found.remove(0)
        };
        let before = shape(&start);
        for (key, value) in special.as_object().unwrap() {
            assert_eq!(&before[key], value, "{kind}");
        }
        assert_eq!(before["native"]["vars"]["item_label"], "Ada");

        let mut w = start;
        w.craft_for(recipes, recipe, 1, 100).unwrap();
        assert!(w.current_craft().is_some() && ids(&w, kind).is_empty());
        assert!(edit(&w, kind, &bad, true).is_err(), "{kind}");
        let mut w = resume_from(crafter(&s), &w);
        w.cancel_craft().unwrap().unwrap();
        assert_eq!(shape(&w), before);
        resume_from(crafter(&s), &w);
    }
}
