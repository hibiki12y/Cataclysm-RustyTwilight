//! Compare Rust behavior with the BN test executable. Run from the root via `just crt-compare`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use crt_core::{
    Catalog, Definition, Distance, Item, MapLibrary, MapSpec, Point, SpawnKind, ZombieKind,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Reference {
    terrain: BTreeMap<String, Value>,
    furniture: BTreeMap<String, Value>,
    zombies: BTreeMap<String, BTreeMap<String, u16>>,
    // BN stores the heal actor's bandages_power as a float. Do not round it to a CRT integer.
    items: BTreeMap<String, f64>,
    lines: Vec<Line>,
    steps: Vec<Step>,
    maps: BTreeMap<String, Vec<[String; 2]>>,
    spawns: BTreeMap<String, SpawnSample>,
}

#[derive(Deserialize)]
struct SpawnSample {
    layer: SpawnKind,
    update: Option<String>,
    placements: Vec<Placement>,
}

#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Placement {
    position: [u16; 2],
    id: String,
    count: u32,
}

#[derive(Deserialize)]
struct Line {
    from: Point,
    to: Point,
    path: Vec<Point>,
}

#[derive(Debug, Deserialize)]
struct Step {
    from: [String; 2],
    to: [String; 2],
    circular: bool,
    diagonal: bool,
    moves: u32,
}

fn compare_layer<'a>(
    expected: &BTreeMap<String, Value>,
    entries: impl ExactSizeIterator<Item = &'a Definition>,
    null: &str,
) -> Result<()> {
    ensure!(
        expected.len() == entries.len(),
        "{null} layer: BN {} entries, Rust {}",
        expected.len(),
        entries.len()
    );
    for def in entries {
        let bn = expected
            .get(&def.id)
            .with_context(|| format!("BN missing {}", def.id))?;
        let rust = json!({
            "cost": def.cost,
            "symbol": u32::from(def.symbol),
            "open": def.open.as_deref().unwrap_or(null),
            "close": def.close.as_deref().unwrap_or(null),
            "flags": def.flags,
        });
        ensure!(bn == &rust, "{}: BN {bn}, Rust {rust}", def.id);
    }
    Ok(())
}

/// Check the BN reference values independently of CRT's combat and treatment rules.
fn compare_fields<T: PartialEq + std::fmt::Display, const N: usize>(
    group: &str,
    expected: &BTreeMap<String, T>,
    fields: [(&str, T); N],
) -> Result<()> {
    for (name, rust) in fields {
        let bn = expected
            .get(name)
            .with_context(|| format!("BN missing {group} {name}"))?;
        ensure!(*bn == rust, "{group} {name}: BN {bn}, Rust {rust}");
    }
    ensure!(expected.len() == N, "unexpected {group} fields");
    Ok(())
}

fn compare_stats(data: &Catalog, reference: &Reference) -> Result<()> {
    for kind in ZombieKind::ALL {
        let id = kind.id();
        let zombie = data
            .zombie_stats(kind)
            .with_context(|| format!("Rust missing {id}"))?;
        let expected = reference
            .zombies
            .get(id)
            .with_context(|| format!("BN missing {id}"))?;
        compare_fields(
            id,
            expected,
            [
                ("hp", zombie.hp),
                ("speed", zombie.speed),
                ("vision_night", zombie.vision_night),
                ("melee_dice", u16::from(zombie.melee_dice)),
                ("melee_dice_sides", u16::from(zombie.melee_dice_sides)),
                ("attack_cost", zombie.attack_cost),
            ],
        )?;
    }
    ensure!(
        reference.zombies.len() == ZombieKind::ALL.len(),
        "unexpected BN zombie types"
    );
    let capacity = data
        .battery_capacity()
        .context("Rust missing medium_battery_cell")?;
    let pack = data.bandage().context("Rust missing bandages")?;
    let bat = data.weapon_stats(Item::Bat).context("Rust missing bat")?;
    let cudgel = data
        .weapon_stats(Item::Cudgel)
        .context("Rust missing cudgel")?;
    let kevlar = data
        .armor_protection(Item::Kevlar)
        .context("Rust missing kevlar")?;
    let jacket = data
        .armor_protection(Item::Jacket)
        .context("Rust missing jacket_leather")?;
    compare_fields(
        "items",
        &reference.items,
        [
            ("medium_battery_cell.capacity", f64::from(capacity)),
            ("bandages.charges", f64::from(pack.charges)),
            ("bandages.use_action.bandages_power", f64::from(pack.power)),
            ("bandages.use_action.move_cost", f64::from(pack.move_cost)),
            ("bat.bashing", f64::from(bat.bashing)),
            ("bat.attack_cost", f64::from(bat.attack_cost)),
            ("cudgel.bashing", f64::from(cudgel.bashing)),
            ("cudgel.attack_cost", f64::from(cudgel.attack_cost)),
            ("jacket_leather.material_thickness", f64::from(jacket)),
            ("kevlar.material_thickness", f64::from(kevlar)),
        ],
    )
}

fn compare_step(data: &Catalog, step: &Step) -> Result<()> {
    let mut terrain = BTreeMap::new();
    let mut furniture = BTreeMap::new();
    for (symbol, [base, extra]) in [('a', &step.from), ('b', &step.to)] {
        terrain.insert(symbol, base.clone());
        if extra != "f_null" {
            furniture.insert(symbol, extra.clone());
        }
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["ab", "ab"], "terrain": terrain, "furniture": furniture
    }))?;
    let map = spec.build(data)?;
    let distance = if step.circular {
        Distance::Circular
    } else {
        Distance::Square
    };
    let target = Point {
        x: 1,
        y: u16::from(step.diagonal),
    };
    let actual = map
        .step_cost(Point { x: 0, y: 0 }, target, distance)
        .unwrap_or(0);
    ensure!(actual == step.moves, "BN {step:?}, Rust {actual} moves");
    Ok(())
}

/// Compare both layers, including placements inherited from a palette and null furniture.
fn compare_maps(data: &Catalog, maps: &MapLibrary, reference: &Reference) -> Result<usize> {
    ensure!(
        reference.maps.len() == 8,
        "expected eight BN reference maps"
    );
    let mut squares = 0;
    for (id, cells) in &reference.maps {
        let map = maps.build(data, id, 0)?;
        ensure!(
            map.width() == 24 && map.height() == 24 && cells.len() == 24 * 24,
            "{id} size mismatch"
        );
        for (i, expected) in cells.iter().enumerate() {
            let pos = Point {
                x: (i % 24) as u16,
                y: (i / 24) as u16,
            };
            let cell = map.at(pos).context("invalid reference coordinate")?;
            let actual = [
                cell.terrain.id.as_str(),
                cell.furniture.map_or("f_null", |f| f.id.as_str()),
            ];
            ensure!(
                expected == &actual,
                "{id} {pos:?}: BN {expected:?}, Rust {actual:?}"
            );
            squares += 1;
        }
    }
    Ok(squares)
}

/// BN iterates submaps while CRT visits rows. Ignore order, but keep duplicate placements.
fn compare_spawns(
    data: &Catalog,
    maps: &MapLibrary,
    samples: BTreeMap<String, SpawnSample>,
) -> Result<usize> {
    ensure!(samples.len() == 8, "expected eight BN placement samples");
    let mut total = 0;
    for (id, mut sample) in samples {
        ensure!(
            !sample.placements.is_empty(),
            "{id}: empty BN placement sample"
        );
        let generated = if let Some(update) = sample.update {
            // BN applies the exported placement rules to an empty, dirt-filled OMT.
            let mut spec: Value = serde_json::from_str(&update)?;
            spec["rows"] = json!(vec![".".repeat(24); 24]);
            spec["fill_ter"] = json!("t_dirt");
            serde_json::from_value::<MapSpec>(spec)?.build_populated(data, 0)?
        } else {
            maps.build_populated(data, &id, 0)?
        };
        let mut actual: Vec<_> = generated
            .spawns
            .into_iter()
            .filter(|spawn| spawn.kind == sample.layer)
            .map(|spawn| Placement {
                position: [spawn.position.x, spawn.position.y],
                id: spawn.id,
                count: spawn.count,
            })
            .collect();
        actual.sort_unstable();
        sample.placements.sort_unstable();
        ensure!(
            actual == sample.placements,
            "{id} {:?} placements: BN {:?}, Rust {actual:?}",
            sample.layer,
            sample.placements
        );
        total += actual.len();
    }
    Ok(total)
}

fn main() -> Result<()> {
    let path = env::args_os()
        .nth(1)
        .context("run just crt-compare from the repository root")?;
    let reference: Reference = serde_json::from_slice(&fs::read(&path)?)
        .with_context(|| format!("invalid reference {path:?}"))?;
    let (data, maps) = Catalog::load_with_maps(Path::new("data/json"))?;
    compare_layer(&reference.terrain, data.terrains(), "t_null")?;
    compare_layer(&reference.furniture, data.furnishings(), "f_null")?;
    compare_stats(&data, &reference)?;
    ensure!(
        !reference.lines.is_empty() && !reference.steps.is_empty(),
        "missing BN samples"
    );
    for line in &reference.lines {
        ensure!(
            line.from.line_to(line.to).eq(line.path.iter().copied()),
            "line mismatch from {:?} to {:?}",
            line.from,
            line.to
        );
    }
    for step in &reference.steps {
        compare_step(&data, step)?;
    }
    let squares = compare_maps(&data, &maps, &reference)?;
    let spawns = compare_spawns(&data, &maps, reference.spawns)?;
    println!(
        "Matched BN on {} terrain, {} furniture, {} zombie stats, {} item stats, {} lines, {} steps, {squares} map squares and {spawns} item or monster placements.",
        reference.terrain.len(),
        reference.furniture.len(),
        reference.zombies.values().map(BTreeMap::len).sum::<usize>(),
        reference.items.len(),
        reference.lines.len(),
        reference.steps.len()
    );
    Ok(())
}
