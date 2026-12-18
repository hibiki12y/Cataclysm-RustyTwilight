//! Audit the actual content applied by each BN package, including obsolete
//! development packages. Lua execution is never authorized by this report.
//! Run with --release. Positional mod ids restrict the audit to those plans.
use anyhow::{ensure, Context, Result};
use crt_core::{
    character::{CharacterCatalog, CharacterOptions},
    mods::ModIndex,
    Catalog, MapSpec, Point, SpawnKind, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

/// Cover every reachable profession and scenario at least once without
/// paying for the full scenario x profession product for every mod.
fn starts(chars: &CharacterCatalog) -> BTreeSet<(&str, &str)> {
    let mut result = BTreeSet::new();
    for job in chars.professions.keys() {
        if let Some(scene) = std::iter::once("evacuee")
            .chain(chars.scenarios.keys().map(String::as_str))
            .find(|s| chars.permits(s, job))
        {
            result.insert((scene, job.as_str()));
        }
    }
    for scene in chars.scenarios.keys() {
        if result.iter().any(|(name, _)| *name == scene) {
            continue;
        }
        if let Some(job) = chars
            .professions
            .keys()
            .find(|job| chars.permits(scene, job))
        {
            result.insert((scene.as_str(), job.as_str()));
        }
    }
    result
}

fn check_starts(
    data: &Catalog,
    chars: &CharacterCatalog,
    base: &Catalog,
    base_chars: &CharacterCatalog,
) -> Result<Value> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"}))?;
    let mut tested = 0;
    let mut changed = 0;
    let mut first_change = None;
    let mut restored = 0;
    let mut issued = 0;
    let selected = starts(chars);
    let jobs = selected
        .iter()
        .map(|(_, j)| j)
        .collect::<BTreeSet<_>>()
        .len();
    let scenes = selected
        .iter()
        .map(|(s, _)| s)
        .collect::<BTreeSet<_>>()
        .len();
    for (scene, job) in selected {
        for female in [false, true] {
            let options = CharacterOptions {
                scenario: scene.into(),
                profession: job.into(),
                female,
                freeform: true,
                ..Default::default()
            };
            let profile = chars
                .create(data, &options, 42)
                .with_context(|| format!("profile {scene}/{job} female={female}"))?;
            let different = !base_chars.permits(scene, job)
                || profile != base_chars.create(base, &options, 42)?;
            if different {
                changed += 1;
                first_change.get_or_insert_with(|| format!("{scene}/{job}"));
            }
            let mut world = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
            world.set_manual_pickup(true);
            let equip = world
                .equip_profile(&profile)
                .with_context(|| format!("equipment {scene}/{job} female={female}"))?;
            let count = equip.worn.len()
                + equip.carried.len()
                + equip.ground.len()
                + usize::from(equip.wielded.is_some());
            ensure!(
                count == world.instances().count()
                    && world.load().volume_ml <= world.load().storage_ml,
                "invalid issued inventory in {scene}/{job}"
            );
            issued += count;
            if restored == 0 || (different && changed == 1) {
                let original = serde_json::to_vec(&world.snapshot()?)?;
                let mut fresh = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
                fresh.set_manual_pickup(true);
                // Restore into an empty inventory with matching simulation rules.
                let mut empty = profile;
                empty.items.clear();
                fresh.equip_profile(&empty)?;
                ensure!(fresh.instances().next().is_none(), "inventory not empty");
                fresh.restore_snapshot(&serde_json::from_slice(&original)?, |_| {
                    anyhow::bail!("unexpected secondary zone")
                })?;
                ensure!(
                    original == serde_json::to_vec(&fresh.snapshot()?)?,
                    "different inventory after restore"
                );
                restored += 1;
            }
            tested += 1;
        }
    }
    ensure!(tested > 0, "no playable profiles");
    Ok(
        json!({"tested":tested,"changed":changed,"example":first_change,"jobs":jobs,"scenarios":scenes,"restored":restored,"issued":issued}),
    )
}

fn check(index: &ModIndex, id: &str, base: &Catalog, chars: &CharacterCatalog) -> Result<Value> {
    let plan = index.resolve_existing(&[id])?;
    let (data, maps) = plan.load_with_maps()?;
    let orig = base.recipe_catalog()?;
    let recipes = data.recipe_catalog()?;
    let people = data.community_catalog()?;
    let vehicles = data.vehicle_catalog()?;
    let current = data.character_catalog()?;
    let starts = check_starts(&data, &current, base, chars)?;
    let item_edits = data
        .item_ids()
        .filter(|key| data.item_definition(key) != base.item_definition(key))
        .collect::<Vec<_>>();
    let item_added = item_edits.iter().filter(|key| !base.has_item(key)).count();
    let recipe_edits = recipes
        .recipes
        .keys()
        .filter(|key| recipes.get(key) != orig.get(key))
        .collect::<Vec<_>>();
    let recipe_added = recipe_edits
        .iter()
        .filter(|key| orig.get(key).is_none())
        .count();
    let removed = orig
        .recipes
        .keys()
        .filter(|key| recipes.get(key).is_none())
        .count();
    let missing = recipes
        .recipes
        .values()
        .filter(|r| !data.has_item(&r.result))
        .count();
    Ok(json!({
        "id":id,"order":plan.ids().collect::<Vec<_>>(),"maps":maps.record_count(),
        "items":{"total":data.item_count(),"added":item_added,"changed":item_edits.len()-item_added,"example":item_edits.first(),
                 "excluded":data.item_ids().filter(|id|!data.spawn_enabled(SpawnKind::Item,id)).count()},
        "monsters":{"total":data.monster_definitions().len(),"excluded":data.monster_definitions().filter(|m|!data.spawn_enabled(SpawnKind::Monster,&m.id)).count()},
        "recipes":{"total":recipes.recipes.len(),"added":recipe_added,"changed":recipe_edits.len()-recipe_added,"removed":removed,
                   "missing_results":missing,"example":recipe_edits.first()},
        "vehicles":{"parts":vehicles.parts().len(),"models":vehicles.prototypes().len()},
        "community":{"npcs":people.templates().len(),"quests":people.missions().len()},
        "profiles":starts,
    }))
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let index = ModIndex::discover(&root)?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let ids: Vec<_> = if args.is_empty() {
        index.entries().keys().map(String::as_str).collect()
    } else {
        args.iter().map(String::as_str).collect()
    };
    let (base, _) = index.resolve(&["bn"])?.load_with_maps()?;
    let chars = base.character_catalog()?;
    let mut failed = 0;
    for id in ids {
        match check(&index, id, &base, &chars) {
            Ok(row) => println!("{row}"),
            Err(e) => {
                failed += 1;
                eprintln!("failed {id}: {e:#}");
            }
        }
    }
    ensure!(failed == 0, "{failed} BN plans failed");
    Ok(())
}
