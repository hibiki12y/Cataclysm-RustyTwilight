//! Compare Rust behavior with the BN test executable. Run from the root via `just crt-compare`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use crt_core::{
    Action, BodyPart, Catalog, Definition, Direction, Distance, Item, MapLibrary, MapSpec, Outcome,
    Point, SpawnKind, Survivor, World, ZombieKind,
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
    item_definitions: BTreeMap<String, Value>,
    survivor: BTreeMap<String, u32>,
    movement: BTreeMap<String, u32>,
    hit_weights: BTreeMap<String, u16>,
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
fn compare_fields<T: PartialEq + std::fmt::Display, K: AsRef<str>>(
    group: &str,
    expected: &BTreeMap<String, T>,
    fields: impl IntoIterator<Item = (K, T)>,
) -> Result<()> {
    let mut count = 0;
    for (name, rust) in fields {
        let name = name.as_ref();
        count += 1;
        let bn = expected
            .get(name)
            .with_context(|| format!("BN missing {group} {name}"))?;
        ensure!(*bn == rust, "{group} {name}: BN {bn}, Rust {rust}");
    }
    ensure!(expected.len() == count, "unexpected {group} fields");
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
    compare_fields(
        "hit_weights",
        &reference.hit_weights,
        BodyPart::ALL
            .into_iter()
            .map(BodyPart::id)
            .zip(data.hit_weights()),
    )?;
    let mut fields = vec![
        (
            "medium_battery_cell.capacity".to_owned(),
            f64::from(capacity),
        ),
        ("bandages.charges".to_owned(), f64::from(pack.charges)),
        (
            "bandages.use_action.bandages_power".to_owned(),
            f64::from(pack.power),
        ),
        (
            "bandages.use_action.move_cost".to_owned(),
            f64::from(pack.move_cost),
        ),
    ];
    for item in Item::WEAPONS {
        let id = data.item_id(item);
        let stats = data
            .weapon_stats(item)
            .with_context(|| format!("Rust missing {id}"))?;
        fields.extend([
            (format!("{id}.bashing"), f64::from(stats.bashing)),
            (format!("{id}.attack_cost"), f64::from(stats.attack_cost)),
            (format!("{id}.reach"), f64::from(stats.reach)),
            (format!("{id}.weight_mg"), f64::from(stats.weight_mg)),
            (
                format!("{id}.always_two_handed"),
                f64::from(u8::from(stats.always_two_handed)),
            ),
        ]);
    }
    for item in Item::ARMORS {
        let id = data.item_id(item);
        let stats = data
            .armor_stats(item)
            .with_context(|| format!("Rust missing {id}"))?;
        fields.push((
            format!("{id}.material_thickness"),
            f64::from(stats.protection),
        ));
        for part in BodyPart::ALL {
            let coverage = if stats.covers(part) {
                stats.coverage
            } else {
                0
            };
            fields.push((format!("{id}.coverage.{}", part.id()), f64::from(coverage)));
        }
    }
    compare_fields("items", &reference.items, fields)
}

/// Check inheritance independently of the seven built-in items. Keep the sample list
/// on both sides so a missing item or field in the C++ export also fails the check.
fn compare_item_definitions(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    for id in [
        "bat_metal_bolted",
        "battleaxe_fake",
        "bullwhip_razor",
        "DEBUG_hammer",
        "bat_nerf",
        "disinrag",
        "cable_instrument",
        "digital_urbex_map",
    ] {
        let def = data
            .item_definition(id)
            .with_context(|| format!("Rust missing {id}"))?;
        for (key, value) in [
            ("symbol", json!(def.symbol)),
            ("weight_mg", json!(def.weight_mg)),
            ("volume_ml", json!(def.volume_ml)),
            ("bashing", json!(def.bashing)),
            ("cutting", json!(def.cutting)),
            ("to_hit", json!(def.to_hit)),
            ("flags", json!(def.flags)),
            ("techniques", json!(def.techniques)),
        ] {
            fields.push((format!("{id}.{key}"), value));
        }
        if def.bashing > 0 {
            let stats = data
                .item_kind(id)
                .and_then(|item| data.weapon_stats(item))
                .with_context(|| format!("Rust missing weapon stats for {id}"))?;
            fields.push((format!("{id}.attack_cost"), json!(stats.attack_cost)));
            fields.push((format!("{id}.reach"), json!(stats.reach)));
        }
    }
    compare_fields("item_definitions", expected, fields)
}

/// Generate all equipment and stat combinations independently so a missing BN case fails too.
fn compare_survivor(data: &Catalog, expected: &BTreeMap<String, u32>) -> Result<()> {
    let rules = data.stamina_rules();
    let maximum = rules.maximum;
    let fresh = Survivor::new(data);
    let tired = Survivor {
        stamina: maximum / 8,
        ..fresh
    };
    let mut fields = vec![
        ("maximum".to_owned(), maximum),
        ("regen".to_owned(), rules.regen),
        ("walk_burn".to_owned(), fresh.walk_cost(100, rules)),
        ("walk_tired".to_owned(), tired.walk_cost(141, rules)),
    ];
    let mut armors = vec![("none", None)];
    for item in Item::ARMORS {
        let id = data.item_id(item);
        let armor = data
            .armor_stats(item)
            .with_context(|| format!("Rust missing {id}"))?;
        armors.push((id, Some(armor)));
        for part in [BodyPart::Torso, BodyPart::ArmL, BodyPart::ArmR] {
            fields.push((
                format!("{id}.encumbrance.{}", part.id()),
                armor.encumbrance_on(part),
            ));
        }
    }
    let mut weapons = vec![("unarmed", None)];
    for item in Item::WEAPONS {
        let id = data.item_id(item);
        let stats = data
            .weapon_stats(item)
            .with_context(|| format!("Rust missing {id}"))?;
        weapons.push((id, Some(stats)));
    }
    for (strength, dexterity, melee, stamina) in [
        (8, 8, 0, maximum),
        (8, 8, 0, maximum / 4),
        (8, 8, 0, maximum / 8),
        (8, 8, 0, 0),
        (2, 8, 0, maximum),
        (8, 14, 0, maximum),
        (8, 8, 10, maximum),
        (8, 20, 10, maximum),
    ] {
        let survivor = Survivor {
            strength,
            dexterity,
            melee,
            stamina,
        };
        for &(armor_id, armor) in &armors {
            for &(weapon_id, weapon) in &weapons {
                let key =
                    format!("{strength}/{dexterity}/{melee}/{stamina}.{armor_id}.{weapon_id}");
                fields.push((
                    format!("{key}.moves"),
                    survivor.attack_cost(weapon, armor, maximum),
                ));
                fields.push((
                    format!("{key}.stamina"),
                    survivor.stamina_cost(weapon, armor),
                ));
            }
        }
    }
    compare_fields("survivor", expected, fields)
}

/// Compare movement previews and the automatic switch to walking at the end of a run.
fn compare_movement(data: &Catalog, expected: &BTreeMap<String, u32>) -> Result<()> {
    let rules = data.stamina_rules();
    let maximum = rules.maximum;
    let threshold = maximum / 10;
    let profile = |stamina| Survivor {
        stamina,
        ..Survivor::new(data)
    };
    let mut fields = vec![("minimum".to_owned(), rules.min_move_cost)];
    for stamina in [
        0,
        threshold.saturating_sub(1),
        threshold,
        threshold + 1,
        maximum,
    ] {
        fields.push((
            format!("can_run.{stamina}"),
            u32::from(profile(stamina).can_run(maximum)),
        ));
    }
    for (pace, running) in [("walk", false), ("run", true)] {
        for (axis, diagonal, costs) in [
            ("axis", false, [25, 100, 125, 200]),
            ("diag", true, [35, 142, 177, 284]),
        ] {
            for base in costs {
                let key = format!("{pace}.{axis}.{base}");
                let moves = rules.move_cost(base, diagonal, running);
                fields.push((format!("{key}.moves"), moves));
                for stamina in [maximum, maximum / 8] {
                    fields.push((
                        format!("{key}.{stamina}"),
                        profile(stamina).move_burn(moves, rules, running),
                    ));
                }
            }
        }
    }

    // Both runs recover past 10% on the last step. Only one should still be running.
    let floor: MapSpec = serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"}))?;
    for start in [threshold + 116, threshold + 117] {
        let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
        world.set_survivor(profile(start))?;
        ensure!(
            world.apply(Action::ToggleRun) == Outcome::Running,
            "could not start running"
        );
        for direction in [Direction::East, Direction::West] {
            ensure!(
                world.apply(Action::Step(direction)) == Outcome::Moved,
                "blocked run"
            );
        }
        let key = format!("round_trip.{start}");
        fields.extend([
            (
                format!("{key}.moves"),
                u32::try_from(world.elapsed_moves())?,
            ),
            (
                format!("{key}.stamina"),
                world.survivor().context("missing survivor")?.stamina,
            ),
            (format!("{key}.running"), u32::from(world.is_running())),
        ]);
    }
    compare_fields("movement", expected, fields)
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
    compare_item_definitions(&data, &reference.item_definitions)?;
    compare_survivor(&data, &reference.survivor)?;
    compare_movement(&data, &reference.movement)?;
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
        "Matched BN on {} terrain, {} furniture, {} zombie stats, {} item stats, {} inherited item fields, {} survivor stats, {} movement stats, {} hit weights, {} lines, {} steps, {squares} map squares and {spawns} item or monster placements.",
        reference.terrain.len(),
        reference.furniture.len(),
        reference.zombies.values().map(BTreeMap::len).sum::<usize>(),
        reference.items.len(),
        reference.item_definitions.len(),
        reference.survivor.len(),
        reference.movement.len(),
        reference.hit_weights.len(),
        reference.lines.len(),
        reference.steps.len()
    );
    Ok(())
}
