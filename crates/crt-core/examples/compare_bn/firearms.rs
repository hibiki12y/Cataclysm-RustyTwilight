//! Compare physical guns and the results of real actions, independently
//! of which rows the BN exporter happens to include.
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use crt_core::{
    crafting::{GunMaintenance, ItemWork},
    Action, BnSave, Catalog, Item, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};

type Fields = BTreeMap<String, Value>;

fn item(data: &Catalog, name: &str) -> Result<Item> {
    data.item_kind(name)
        .with_context(|| format!("missing firearm item {name}"))
}

/// Every primary gun contributes its own modes, reliability inputs and all
/// compatibility decisions, including failed attempts to fit a part.
fn catalog(data: &Catalog, fields: &mut Fields) -> Result<()> {
    for id in data.item_ids() {
        let k = item(data, id)?;
        if data.gun_stats(k).is_none() {
            continue;
        }
        let gun = data
            .wear_configured_gun(k, &[])
            .map_err(|e| anyhow::anyhow!("invalid factory parts on {id}: {e:?}"))?;
        let r = gun.reliability;
        let key = format!("gun.{id}.");
        for (field, value) in [
            ("modes", json!(gun.modes)),
            ("durability", json!(r.durability)),
            ("tolerance", json!(r.blackpowder_tolerance)),
            ("cycle", json!(r.min_cycle_recoil)),
            ("chamber", json!(r.chamber_spent)),
            ("never_jams", json!(r.never_jams)),
            ("primitive", json!(r.primitive)),
            ("non_fouling", json!(r.non_fouling)),
            ("waterproof", json!(r.waterproof)),
        ] {
            fields.insert(format!("{key}{field}"), value);
        }
        for name in [
            "dias",
            "llink",
            "universal_autolink",
            "universal_auto_conversion_kit",
            "glockswitch",
            "autofire",
            "waterproof_gunmod",
            "bottle_suppressor",
            "filter_suppressor",
            "crafted_suppressor",
            "shot_crafted_suppressor",
        ] {
            let kind = item(data, name)?;
            let config = data.wear_configured_gun(k, &[kind]);
            fields.insert(format!("{key}{name}.fits"), json!(config.is_ok()));
            if let Ok(fitted) = config {
                let part = data
                    .gun_mod_stats(kind)
                    .context("missing gunmod definition")?;
                let (field, value) = if part.wear.is_some() {
                    ("dispersion", json!(fitted.gun_dispersion(None)))
                } else if part.waterproof {
                    ("sealed", json!(fitted.reliability.waterproof))
                } else {
                    ("modes", json!(fitted.modes))
                };
                fields.insert(format!("{key}{name}.{field}"), value);
            }
        }
    }
    for id in [
        "crafted_suppressor",
        "filter_suppressor",
        "bottle_suppressor",
        "shot_crafted_suppressor",
    ] {
        let part = data
            .gun_mod_stats(item(data, id)?)
            .and_then(|m| m.wear)
            .context("missing gunmod wear")?;
        for (key, value) in [
            ("chance", part.chance),
            ("divisor", part.divisor),
            ("max", part.max_damage),
        ] {
            fields.insert(format!("part.{id}.{key}"), json!(value));
        }
    }
    for id in ["223", "bp_223", "556", "9mm", "shot_00", "arrow_wood"] {
        let round = data
            .ammo_stats(item(data, id)?)
            .context("missing ammunition")?;
        fields.insert(format!("loudness.{id}"), json!(round.loudness));
    }
    Ok(())
}

fn prepare(w: &mut World<'_>) -> Result<()> {
    w.prepare_gun_mods()?;
    w.prepare_advanced_gun_mods()?;
    w.prepare_burst_fire()?;
    w.prepare_gun_reliability()?;
    w.enable_repair_outcomes(7)?;
    w.prepare_gun_maintenance()?;
    w.prepare_gun_wear()
}

/// Use the production item group path. The four counts distinguish omitted
/// ammunition, explicit empty magazines, partial fills and oversized loads.
fn loot(data: &Catalog, fields: &mut Fields) -> Result<()> {
    let mut inputs = Vec::new();
    let mut entries = Vec::new();
    for name in ["m4a1", "glock_19", "sw_619", "stanag30"] {
        for n in [-1, 0, 5, 38] {
            inputs.push((name, n));
            entries.push(json!({"item":name,"dirt":427,"damage":2,"charges":n}));
        }
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".........."],"fill_ter":"t_floor",
        "place_items":[{"item":{"subtype":"collection","ammo":100,"magazine":100,"entries":entries},
                        "x":1,"y":0,"chance":100}]
    }))?;
    let mut w = World::from_sector(spec.build_populated(data, 42)?, 42)?;
    prepare(&mut w)?;
    w.set_survivor(Survivor::new(data))?;
    w.enable_injuries()?;
    w.enable_combat()?;
    w.enable_ranged()?;
    for (index, (name, count)) in inputs.into_iter().enumerate() {
        let id = index as u64 + 1;
        ensure!(
            w.instance(id).context("missing placed firearm")?.kind == item(data, name)?,
            "incorrect item order at {id}"
        );
        let key = format!("loot.{name}.{count}.");
        let (ammo, rounds) = if let Some(gun) = w.ranged_weapon(id) {
            fields.insert(
                format!("{key}magazine"),
                json!(gun.magazine.map_or("-", |m| data.item_id(m))),
            );
            fields.insert(
                format!("{key}damage"),
                json!(
                    w.weapon_condition(id)
                        .context("missing weapon state")?
                        .damage
                ),
            );
            fields.insert(
                format!("{key}dirt"),
                json!(w.gun_condition(id).context("missing gun condition")?.dirt),
            );
            (gun.ammo, gun.rounds)
        } else {
            w.magazine_load(id)
                .map_or((None, 0), |(ammo, n)| (Some(ammo), n))
        };
        fields.insert(format!("{key}rounds"), json!(rounds));
        fields.insert(
            format!("{key}ammo"),
            json!(ammo.map_or("null", |a| data.item_id(a))),
        );
    }
    Ok(())
}

/// A native player record supplies an exact starting chamber and skill
/// level without mutating internal world state through a special test API.
fn imported(data: &Catalog, weapon: Value, skills: Value) -> Result<World<'_>> {
    let player = json!({"turn":90062,"player":{"name":"Range","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "worn":[{"typeid":"jacket_leather"}],"weapon":weapon,"skills":skills}});
    let save = BnSave::parse(&format!("# version 30\n{player}"), data)?;
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...................."],"fill_ter":"t_floor"}))?;
    let mut w = World::new(spec.build(data)?, Point { x: 1, y: 0 })?;
    // The workshop records the recipe rules when prepare enables repairs.
    if let Some(wave) = save.wave() {
        w.enable_wave(wave)?;
    }
    prepare(&mut w)?;
    w.import_bn_save(&save)?;
    if w.training().is_none() {
        w.enable_training(save.profile())?;
    }
    w.seed_combat(1);
    Ok(w)
}

struct Trigger<'a> {
    gun: &'a str,
    ammo: &'a str,
    part: &'a str,
    rounds: u16,
    skill: u8,
    dirt: u16,
    triggers: u8,
}

fn trigger(data: &Catalog, fields: &mut Fields, s: Trigger<'_>) -> Result<()> {
    let mut w = imported(
        data,
        json!({"typeid":s.gun,"item_vars":{"item::mode":"AUTO","dirt":s.dirt.to_string()},
        "contents":{"items":[{"typeid":s.part},{"typeid":"stanag30","contents":[{"typeid":s.ammo,"charges":s.rounds}]}]}}),
        json!({"rifle":s.skill}),
    )?;
    let id = w.weapon_instance().context("missing test gun")?;
    let target = Point { x: 6, y: 0 };
    for n in 0..s.triggers {
        let key = format!(
            "trigger.{}.{}.{}.{}.{}.{}.{n}.",
            s.gun, s.ammo, s.part, s.rounds, s.skill, s.dirt
        );
        for _ in 0..50 {
            if w.shot_preview(target)
                .ok()
                .context("missing shot preview")?
                .aim_cost
                == 0
            {
                break;
            }
            ensure!(
                w.apply(Action::Aim(target)) == Outcome::Aimed,
                "cannot aim {key}"
            );
        }
        let preview = w.shot_preview(target).ok().context("missing aimed shot")?;
        let recoil = w.recoil();
        let cost = w.elapsed_cost(preview.move_cost);
        let start = w.elapsed_moves();
        let requested = w
            .fitted_gun_stats(id)
            .and_then(|gun| gun.modes.get("AUTO").copied())
            .context("missing automatic mode")?;
        let before = w.wielded_ranged().context("unloaded test gun")?.rounds;
        ensure!(
            matches!(
                w.apply(Action::Shoot(target)),
                Outcome::Fired | Outcome::Misfire
            ),
            "blocked test shot {key}"
        );
        ensure!(
            w.elapsed_moves() - start == u64::from(cost),
            "shot cost changed {key}"
        );
        let after = w
            .wielded_ranged()
            .context("lost gun after shooting")?
            .rounds;
        let condition = w.gun_condition(id).context("lost chamber after shooting")?;
        for (field, value) in [
            ("requested", json!(requested)),
            ("penalty", json!(preview.burst_penalty)),
            ("fired", json!(before - after)),
            ("rounds", json!(after)),
            ("moves", json!(preview.move_cost)),
            ("recoil", json!(f64::from(w.recoil() - recoil))),
            ("dirt", json!(condition.dirt)),
            ("blackpowder", json!(condition.blackpowder)),
            ("spent", json!(condition.spent)),
            (
                "fitted",
                json!(w.gun_mods(id).any(|(_, m)| data.item_id(m) == s.part)),
            ),
        ] {
            fields.insert(format!("{key}{field}"), value);
        }
    }
    Ok(())
}

/// Compare resource use and the resulting faults after actual work, including
/// the case where a pneumatic gun does not require lubrication.
fn service(data: &Catalog, fields: &mut Fields) -> Result<()> {
    use GunMaintenance::*;
    let recipes = data.recipe_catalog()?;
    for (method, fault) in [
        (Clean, "fault_gun_dirt"),
        (CleanAndLube, "fault_gun_dirt"),
        (CleanBlackpowder, "fault_gun_blackpowder"),
        (CleanBlackpowderAndLube, "fault_gun_blackpowder"),
        (Lubricate, "fault_gun_unlubricated"),
        (Eject, "fault_gun_chamber_spent"),
    ] {
        let name = serde_json::to_value(&method)?;
        let name = name.as_str().context("missing gun service id")?;
        for kind in ["m4a1", "pneumatic_shotgun"] {
            let gun = data
                .gun_stats(item(data, kind)?)
                .context("missing service gun")?;
            if method == Eject && !gun.reliability.chamber_spent {
                continue;
            }
            let mut faults = vec![fault];
            if matches!(method, CleanAndLube | CleanBlackpowderAndLube) {
                faults.push("fault_gun_unlubricated");
            }
            let mut w = imported(
                data,
                json!({"typeid":kind,"item_vars":{"dirt":"185"},"faults":faults}),
                json!({"mechanics":1}),
            )?;
            let id = w.weapon_instance().context("missing gun for service")?;
            for name in ["screwdriver", "pipe_cleaner", "rag"] {
                w.give_starting_item(item(data, name)?)?;
            }
            let mut liquid = |name: &str, charges| -> Result<u64> {
                let bottle = w.place_single_by_id(Point { x: 2, y: 0 }, "bottle_plastic")?;
                w.place_liquid(bottle, item(data, name)?, charges)?;
                Ok(bottle)
            };
            let vinegar = liquid("vinegar", 5)?;
            let oil = liquid("cooking_oil", 2)?;
            let work = w.item_work(recipes, id, ItemWork::Maintain(method.clone()))?;
            ensure!(work.completed, "incomplete {name}");
            let state = w.gun_condition(id).context("lost gun after service")?;
            let key = format!("service.{name}.{kind}.");
            for (field, value) in [
                ("moves", json!(work.moves)),
                ("remaining", json!(method.applies(state))),
                ("dirt", json!(state.dirt)),
                ("unlubricated", json!(state.unlubricated)),
                (
                    "vinegar",
                    json!(w.contents(vinegar).context("lost vinegar")?.charges),
                ),
                ("oil", json!(w.contents(oil).context("lost oil")?.charges)),
                ("rag", json!(w.count(item(data, "rag")?))),
                ("driver", json!(w.count(item(data, "screwdriver")?))),
                ("brush", json!(w.count(item(data, "pipe_cleaner")?))),
            ] {
                fields.insert(format!("{key}{field}"), value);
            }
        }
    }
    Ok(())
}

pub(super) fn compare(data: &Catalog, expected: &Fields) -> Result<()> {
    let mut fields = Fields::new();
    catalog(data, &mut fields)?;
    loot(data, &mut fields)?;
    for skill in [0, 4, 10] {
        for rounds in [1, 3, 7] {
            trigger(
                data,
                &mut fields,
                Trigger {
                    gun: "ar15",
                    ammo: "223",
                    part: "dias",
                    rounds,
                    skill,
                    dirt: 0,
                    triggers: 1,
                },
            )?;
        }
    }
    for ammo in ["223", "bp_223"] {
        for dirt in [0, 10000] {
            trigger(
                data,
                &mut fields,
                Trigger {
                    gun: "m4a1",
                    ammo,
                    part: "bottle_suppressor",
                    rounds: 12,
                    skill: 0,
                    dirt,
                    triggers: 2,
                },
            )?;
        }
    }
    service(data, &mut fields)?;
    super::compare_fields("firearms", expected, fields)
}
