//! Compare Rust behavior with the BN test executable. Run from the root via `just crt-compare`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use crt_core::{Catalog, Definition, Distance, MapSpec, Point};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Reference {
    terrain: BTreeMap<String, Value>,
    furniture: BTreeMap<String, Value>,
    lines: Vec<Line>,
    steps: Vec<Step>,
    maps: BTreeMap<String, Vec<[String; 2]>>,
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
fn compare_maps(data: &Catalog, reference: &Reference) -> Result<usize> {
    let samples = [
        ("mil_barracks_roof", "barracks.json"),
        ("craft_shop_upper_roof", "Glassblower.json"),
        ("water_tower_-1zl", "water_tower/water_tower_-1zl.json"),
        ("water_tower_4zl", "water_tower/water_tower_4zl.json"),
    ];
    ensure!(
        samples.len() == reference.maps.len(),
        "unexpected number of reference maps"
    );
    let mut squares = 0;
    for (id, name) in samples {
        let path = Path::new("data/json/mapgen").join(name);
        let records: Vec<Value> = serde_json::from_slice(&fs::read(&path)?)?;
        let mut record = records
            .into_iter()
            .find(|entry| entry["om_terrain"] == id)
            .with_context(|| format!("missing {id} in {}", path.display()))?;
        let spec: MapSpec = serde_json::from_value(record["object"].take())?;
        let map = spec.build(data)?;
        let cells = reference
            .maps
            .get(id)
            .with_context(|| format!("BN missing map {id}"))?;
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

fn main() -> Result<()> {
    let path = env::args_os()
        .nth(1)
        .context("run just crt-compare from the repository root")?;
    let reference: Reference = serde_json::from_slice(&fs::read(&path)?)
        .with_context(|| format!("invalid reference {path:?}"))?;
    let data = Catalog::load(Path::new("data/json"))?;
    compare_layer(&reference.terrain, data.terrains(), "t_null")?;
    compare_layer(&reference.furniture, data.furnishings(), "f_null")?;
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
    let squares = compare_maps(&data, &reference)?;
    println!(
        "Matched BN on {} terrain, {} furniture, {} lines, {} steps and {squares} map squares.",
        reference.terrain.len(),
        reference.furniture.len(),
        reference.lines.len(),
        reference.steps.len()
    );
    Ok(())
}
