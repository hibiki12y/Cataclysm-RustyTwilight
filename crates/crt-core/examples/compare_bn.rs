//! Compare Rust behavior with a recorded BN run. Run from the root via `just crt-compare`.

#[path = "compare_bn/firearms.rs"]
mod firearms;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use crt_core::{
    crafting::RecipeCatalog, vehicles::VehicleCatalog, Action, ArmorStats, BnSave, BodyPart,
    Calendar, Catalog, DamageType, DamageUnit, Definition, Direction, Distance, FactionRelation,
    InjuryKind, Item, Load, MapLibrary, MapSpec, MonsterAttitude, Outcome, Point, Side, SpawnKind,
    Survivor, Wave, World, ZombieKind,
};
use serde::Deserialize;
use serde_json::{json, Value};

// The producer at 6643f8feb1 also exported test-mod records. Use that release's
// base-game catalog sizes to catch rows missing from the Rust side of the comparison.
const BN_RELEASE: &str = "0.210.0";

#[derive(Deserialize)]
struct Reference {
    construction: BTreeMap<String, Value>,
    seeds: BTreeMap<String, Value>,
    devices: BTreeMap<String, Value>,
    conditions: BTreeMap<String, Value>,
    warmth: BTreeMap<String, i16>,
    fields: BTreeMap<String, [(bool, u8); 3]>,
    starting_maps: BTreeMap<String, std::collections::BTreeSet<String>>,
    vertical: BTreeMap<String, [bool; 2]>,
    missions: BTreeMap<String, Value>,
    npc_classes: BTreeMap<String, String>,
    npc_templates: BTreeMap<String, Value>,
    vehicle_parts: BTreeMap<String, Value>,
    vehicle_mounts: BTreeMap<String, Vec<Value>>,
    tactics: BTreeMap<String, Value>,
    harvest: BTreeMap<String, Value>,
    styles: BTreeMap<String, Value>,
    techniques: BTreeMap<String, Value>,
    mutations: BTreeMap<String, Value>,
    bionics: BTreeMap<String, Value>,
    bionic_slots: BTreeMap<String, u16>,
    spells: BTreeMap<String, Value>,
    terrain: BTreeMap<String, Value>,
    furniture: BTreeMap<String, Value>,
    zombies: BTreeMap<String, BTreeMap<String, u16>>,
    monster_flag_names: Vec<String>,
    monster_definitions: BTreeMap<String, BTreeMap<String, Value>>,
    monster_drops: BTreeMap<String, Value>,
    survivor_modifiers: BTreeMap<String, Vec<[i32; 5]>>,
    survivor_symptoms: BTreeMap<String, Vec<BTreeMap<String, [i64; 6]>>>,
    // BN stores the heal actor's bandages_power as a float. Do not round it to a CRT integer.
    items: BTreeMap<String, f64>,
    item_definitions: BTreeMap<String, Value>,
    survivor: BTreeMap<String, u32>,
    movement: BTreeMap<String, u32>,
    injuries: BTreeMap<String, Value>,
    combat: BTreeMap<String, Value>,
    ranged: BTreeMap<String, Value>,
    firearms: BTreeMap<String, Value>,
    calendar: Vec<Value>,
    training: Vec<Value>,
    recipes: BTreeMap<String, Value>,
    disassembly: BTreeMap<String, Value>,
    professions: BTreeMap<String, Value>,
    scenarios: BTreeMap<String, std::collections::BTreeSet<String>>,
    traits: BTreeMap<String, bool>,
    food: BTreeMap<String, Value>,
    item_access: BTreeMap<String, bool>,
    carry: BTreeMap<String, Value>,
    containers: BTreeMap<String, Value>,
    batteries: BTreeMap<String, Value>,
    weapon_damage: BTreeMap<String, Value>,
    hand_armor: BTreeMap<String, Value>,
    burden: BTreeMap<String, Value>,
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

/// Compare each resolved type with the finalized BN template and a fresh monster.
/// The faction's attitude toward the player and the creature's reaction can differ.
fn compare_monsters(data: &Catalog, reference: &Reference) -> Result<()> {
    // A set comparison misses swapped ordinals and unused compatibility slots.
    let flags = &reference.monster_flag_names;
    for (ordinal, name) in flags.iter().enumerate() {
        let actual = BnSave::monster_flag_name(ordinal);
        ensure!(
            actual == Some(name.as_str()),
            "monster flag {ordinal}: BN {name}, Rust {actual:?}"
        );
    }
    ensure!(
        BnSave::monster_flag_name(flags.len()).is_none(),
        "Rust has more individual monster flags than BN"
    );
    println!(
        "Matched BN on {} individual monster flag numbers.",
        flags.len()
    );
    let definitions = data.monster_definitions();
    let expected = &reference.monster_definitions;
    ensure!(
        definitions.len() == expected.len(),
        "monster types: BN {}, Rust {}",
        expected.len(),
        definitions.len()
    );
    for def in definitions {
        let id = &def.id;
        let fields = expected
            .get(id)
            .with_context(|| format!("BN missing {id}"))?;
        let relation = match def.player_relation {
            FactionRelation::ByMood => "ByMood",
            FactionRelation::Neutral => "Neutral",
            FactionRelation::Friendly => "Friendly",
            FactionRelation::Hate => "Hate",
        };
        let attitude = match def.attitude() {
            MonsterAttitude::Attack => "MATT_ATTACK",
            MonsterAttitude::Follow => "MATT_FOLLOW",
            MonsterAttitude::Flee => "MATT_FLEE",
            MonsterAttitude::Ignore => "MATT_IGNORE",
            MonsterAttitude::Friend => "MATT_FRIEND",
        };
        compare_fields(
            id,
            fields,
            [
                ("symbol", json!(def.symbol)),
                ("hp", json!(def.hp)),
                ("speed", json!(def.speed)),
                ("vision_night", json!(def.vision_night)),
                ("melee_dice", json!(def.melee_dice)),
                ("melee_dice_sides", json!(def.melee_dice_sides)),
                ("attack_cost", json!(def.attack_cost)),
                ("aggression", json!(def.aggression)),
                ("morale", json!(def.morale)),
                ("aggro_character", json!(def.aggro_character)),
                ("tracking_distance", json!(def.tracking_distance)),
                ("default_faction", json!(def.default_faction)),
                ("species", json!(def.species)),
                (
                    "corpse_shelf_seconds",
                    json!(data.corpse_shelf_seconds(def)),
                ),
                ("flags", json!(def.flags)),
                ("player_relation", json!(relation)),
                ("attitude", json!(attitude)),
            ],
        )?;
    }
    let mut drops = Vec::new();
    for id in [
        "mon_zombie",
        "mon_zombie_prisoner",
        "mon_dog",
        "mon_dog_pup",
        "mon_rabbit",
    ] {
        let def = data
            .monster_definition(id)
            .with_context(|| format!("Rust missing {id}"))?;
        drops.push((id, json!(def.death_drops)));
    }
    // Other items and damage rolls are random in the prisoner's collection.
    let loot = data.monster_loot("mon_zombie_prisoner", 42)?;
    for id in ["striped_shirt", "striped_pants"] {
        let count: u32 = loot
            .iter()
            .filter(|(kind, _)| data.item_id(*kind) == id)
            .map(|(_, count)| u32::from(*count))
            .sum();
        drops.push((id, json!(count)));
    }
    compare_fields("monster_drops", &reference.monster_drops, drops)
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

/// Hit the same targets as BN, checking every pool after each impact. A
/// second, lethal hit distinguishes a broken limb from a fatal injury.
fn compare_injuries(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let floor: MapSpec = serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"}))?;
    let start = |strength| -> Result<World<'_>> {
        let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
        world.set_survivor(Survivor {
            strength,
            ..Survivor::new(data)
        })?;
        world.enable_injuries()?;
        Ok(world)
    };
    let mut fields = Vec::new();
    for strength in [1, 8, 20] {
        let world = start(strength)?;
        let body = world.injuries().context("missing injury state")?;
        for part in BodyPart::MAIN {
            fields.push((
                format!("max.{strength}.{}", part.id()),
                json!(body.part(part).max_hp),
            ));
        }
    }
    let initial = start(8)?;
    for target in BodyPart::ALL {
        let mut world = initial.clone();
        let prefix = format!("hit.{}", target.id());
        fields.push((format!("{prefix}.main"), json!(target.main().id())));
        fields.push((format!("{prefix}.vital"), json!(target.is_vital())));
        world.injure(target, 9)?;
        let body = world.injuries().context("missing injury state")?;
        for part in BodyPart::MAIN {
            fields.push((format!("{prefix}.{}", part.id()), json!(body.part(part).hp)));
        }
        world.injure(target, 84)?;
        fields.push((format!("{prefix}.dead"), json!(world.hp() == 0)));
    }
    for (left, right) in [
        (0, 0),
        (1, 0),
        (18, 0),
        (23, 11),
        (42, 42),
        (84, 0),
        (0, 84),
        (84, 84),
    ] {
        let mut world = initial.clone();
        for (part, damage) in [(BodyPart::LegL, left), (BodyPart::LegR, right)] {
            if damage > 0 {
                world.injure(part, damage)?;
            }
        }
        let prefix = format!("legs.{left}.{right}");
        fields.push((format!("{prefix}.can_run"), json!(world.can_run())));
        for (pace, running) in [("walk", false), ("run", true)] {
            if running && !world.can_run() {
                continue;
            }
            for (axis, base, diagonal) in [("axis", 100, false), ("diag", 142, true)] {
                fields.push((
                    format!("{prefix}.{pace}.{axis}"),
                    json!(world.movement_cost(base, diagonal, running)),
                ));
            }
        }
    }
    let rules = data.injury_rules();
    for (name, kind) in [
        ("DT_BASH", InjuryKind::Bash),
        ("DT_CUT", InjuryKind::Cut),
        ("DT_STAB", InjuryKind::Stab),
        ("DT_BULLET", InjuryKind::Bullet),
    ] {
        for damage in [15, 16, 49, 50, 74, 75] {
            let mut world = initial.clone();
            world.injure_with(BodyPart::ArmL, damage, kind)?;
            let arm = world
                .injuries()
                .context("missing injury state")?
                .part(BodyPart::ArmL);
            fields.push((format!("bleed.{name}.{damage}"), json!(arm.bleeding)));
        }
    }
    // Cross the 120-second decay boundary with a freshly inflicted wound.
    let mut tick = initial;
    for _ in 0..119 {
        tick.apply(Action::Wait);
    }
    tick.injure_with(BodyPart::ArmL, 75, InjuryKind::Cut)?;
    tick.apply(Action::Wait);
    let arm = tick
        .injuries()
        .context("missing injury state")?
        .part(BodyPart::ArmL);
    let bandage = rules.treatment().context("missing bandage treatment")?;
    fields.extend([
        ("bleed.maximum".into(), json!(rules.bleed_max_intensity)),
        ("bleed.increment".into(), json!(rules.bleed_increment)),
        ("bleed.max_seconds".into(), json!(rules.bleed_max_seconds)),
        ("bleed.after_tick".into(), json!(arm.bleeding)),
        ("bandage.level".into(), json!(bandage.level)),
        ("bandage.moves".into(), json!(bandage.move_cost)),
        ("bandage.bleed".into(), json!(bandage.bleed_percent)),
        ("bandage.bite".into(), json!(bandage.bite_percent)),
        ("bandage.infect".into(), json!(bandage.infect_percent)),
    ]);
    for part in BodyPart::MAIN {
        let prefix = format!("bandage.{}", part.id());
        fields.push((
            format!("{prefix}.immediate"),
            json!(bandage.immediate(part)),
        ));
        fields.push((format!("{prefix}.seconds"), json!(bandage.duration_seconds)));
        for remaining in [86400, 86399, 21600, 21599, 1] {
            let at = format!("{prefix}.{remaining}");
            fields.push((
                format!("{at}.intensity"),
                json!(bandage.intensity(remaining)),
            ));
            fields.push((
                format!("{at}.rate_x100"),
                json!(bandage.healing_per_day_x100(part, remaining)),
            ));
        }
    }
    compare_fields("injuries", expected, fields)
}

/// Check all 13 channels even when an attack or protection is absent. This
/// catches stale inherited damage as well as a missing resistance or immunity.
fn compare_combat(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    for def in data.monster_definitions() {
        let stats = &def.combat;
        let id = &def.id;
        fields.extend([
            (format!("{id}.melee_skill"), json!(stats.melee_skill)),
            (format!("{id}.dodge"), json!(stats.dodge)),
            (format!("{id}.size_penalty"), json!(stats.size_penalty)),
            (format!("{id}.can_bleed"), json!(stats.can_bleed)),
            (format!("{id}.zapback"), json!(stats.zapback)),
            (format!("{id}.acid_splash"), json!(stats.acid_splash)),
        ]);
        for kind in DamageType::ALL {
            let key = format!("{id}.{}", kind.id());
            let unit = stats.melee_damage.iter().find(|unit| unit.kind == kind);
            fields.extend([
                (format!("{key}.resist"), json!(stats.resistance(kind))),
                (format!("{key}.immune"), json!(stats.immune(kind))),
                (format!("{key}.amount"), json!(unit.map_or(0, |u| u.amount))),
                (
                    format!("{key}.penetration"),
                    json!(unit.map_or(0, |u| u.penetration)),
                ),
            ]);
        }
    }
    let blockers = data.item_ids().filter(|id| {
        data.item_definition(id)
            .is_some_and(|d| d.flags.contains("BLOCK_WHILE_WORN"))
    });
    for id in [
        "jacket_leather",
        "kevlar",
        "gloves_leather",
        "gauntlet_fencing",
        "gauntlet_fencing_l",
        "striped_shirt",
        "striped_pants",
        "hoodie",
        "hat_hard",
        "helmet_army",
        "ballistic_vest_light",
        "pants_leather",
    ]
    .into_iter()
    .chain(blockers)
    {
        let item = data
            .item_kind(id)
            .with_context(|| format!("missing {id}"))?;
        let (armor, profile) = if let Some((armor, profile)) = data.blocking_armor(item) {
            let gear = data.definition_for_item(item).context("missing blocker")?;
            fields.extend([
                (format!("{id}.block_bonus"), json!(gear.block_bonus(true))),
                (
                    format!("{id}.block_chip"),
                    json!(profile.guard_chip_resistance),
                ),
                (format!("{id}.block_coverage"), json!(armor.coverage)),
                (format!("{id}.sided"), json!(armor.is_shield())),
                (
                    format!("{id}.restricts_hands"),
                    json!(armor.restricts_hands()),
                ),
            ]);
            (armor, profile)
        } else {
            let armor = data
                .combat_armor_stats(item)
                .with_context(|| format!("missing {id} coverage"))?;
            let profile = data
                .armor_profile(item)
                .with_context(|| format!("missing {id} profile"))?;
            (armor, profile)
        };
        fields.extend([
            (format!("{id}.layer"), json!(profile.layer as u8)),
            (
                format!("{id}.conductive"),
                json!(
                    data.item_definition(id)
                        .context("missing armor definition")?
                        .conductive
                ),
            ),
            (format!("{id}.parts"), json!(profile.covered_parts)),
            (format!("{id}.chip"), json!(profile.chip_resistance)),
            (format!("{id}.sturdy"), json!(profile.sturdy)),
            (format!("{id}.fragile"), json!(profile.fragile)),
            (format!("{id}.unbreakable"), json!(profile.unbreakable)),
            (format!("{id}.max_damage"), json!(profile.max_damage)),
        ]);
        for part in BodyPart::ALL {
            let coverage = if armor.covers_on(part, Some(Side::Left)) {
                armor.coverage
            } else {
                0
            };
            fields.push((format!("{id}.coverage.{}", part.id()), json!(coverage)));
        }
        for kind in DamageType::ALL {
            let key = format!("{id}.{}", kind.id());
            fields.push((format!("{key}.self"), json!(profile.own_resistance(kind))));
            for damage in 0..=4 {
                fields.push((
                    format!("{key}.{damage}"),
                    json!(profile.resistance(kind, damage)),
                ));
            }
        }
    }
    let outer = data.armor_profile(Item::Jacket).context("missing jacket")?;
    let inner = data.armor_profile(Item::Kevlar).context("missing vest")?;
    for kind in [
        DamageType::Bash,
        DamageType::Cut,
        DamageType::Stab,
        DamageType::Bullet,
    ] {
        for penetration in [0, 3, 8, 20, 50] {
            let mut unit = DamageUnit {
                kind,
                amount: 40,
                penetration,
            };
            let key = format!("layers.DT_{}.{penetration}", kind.id().to_ascii_uppercase());
            unit.mitigate(u32::from(outer.resistance(kind, 0)));
            fields.push((format!("{key}.outer"), json!(unit.amount)));
            fields.push((format!("{key}.remaining"), json!(unit.penetration)));
            unit.mitigate(u32::from(inner.resistance(kind, 0)));
            fields.push((format!("{key}.inner"), json!(unit.amount)));
            fields.push((format!("{key}.spent"), json!(unit.penetration)));
        }
    }
    for id in [
        "knife_combat",
        "katana",
        "spear_wood",
        "spear_steel",
        "katar",
        "glass_shiv",
    ] {
        let item = data
            .item_kind(id)
            .with_context(|| format!("missing {id}"))?;
        let def = data
            .item_definition(id)
            .with_context(|| format!("missing {id} definition"))?;
        let stats = data
            .combat_weapon_stats(item)
            .with_context(|| format!("missing {id} stats"))?;
        let durability = data
            .combat_durability(item)
            .with_context(|| format!("missing {id} durability"))?;
        fields.push((format!("{id}.moves"), json!(stats.attack_cost)));
        fields.push((format!("{id}.conductive"), json!(def.conductive)));
        fields.push((format!("{id}.chip"), json!(durability.chip_resistance)));
        for damage in 0..=4 {
            for kind in [DamageType::Cut, DamageType::Stab] {
                let amount = if def.edge_type() == kind {
                    def.cutting_at_level(damage)
                } else {
                    0
                };
                fields.push((format!("{id}.{damage}.{}", kind.id()), json!(amount)));
            }
        }
    }
    let floor: MapSpec = serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"}))?;
    for strength in [1, 8, 20] {
        let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
        world.set_survivor(Survivor {
            strength,
            ..Survivor::new(data)
        })?;
        world.enable_injuries()?;
        world.enable_combat()?;
        fields.push((
            format!("preview.{strength}.unarmed"),
            json!(world.combat_damage_for(None)),
        ));
        for id in [
            "bat",
            "knife_combat",
            "katana",
            "spear_wood",
            "spear_steel",
            "katar",
            "glass_shiv",
        ] {
            let item = data
                .item_kind(id)
                .with_context(|| format!("missing {id}"))?;
            fields.push((
                format!("preview.{strength}.{id}"),
                json!(world.combat_damage_for(Some(item))),
            ));
        }
    }
    compare_fields("combat", expected, fields)
}

/// Unencumbered inventory handling. The optional cost of taking the rounds
/// from inventory must not be included when the magazine is ejected again.
fn reload_fields(data: &Catalog, fields: &mut Vec<(String, Value)>) -> Result<()> {
    let item = |id: &str| data.item_kind(id).with_context(|| format!("missing {id}"));
    let def = |id: &str| {
        data.item_definition(id)
            .with_context(|| format!("missing {id}"))
    };
    let handling = |volume: u64| (volume / 20).min(200) as u32;
    for (gun_id, mag_id, ammo_id) in [
        ("glock_19", "glockmag", "9mm"),
        ("glock_19", "glockbigmag", "9mm"),
        ("ar15", "stanag30", "223"),
    ] {
        let gun = data
            .gun_stats(item(gun_id)?)
            .with_context(|| format!("missing gun {gun_id}"))?;
        let mag = data
            .magazine_stats(item(mag_id)?)
            .with_context(|| format!("missing magazine {mag_id}"))?;
        let weapon = def(gun_id)?;
        let magazine = def(mag_id)?;
        let ammo = def(ammo_id)?;
        for count in [0, 1, mag.capacity] {
            let key = format!("reload.{mag_id}.{count}");
            let mag_mass = magazine.weight_for(1) + ammo.weight_for(count);
            let mag_volume = magazine.volume_for(1);
            let loaded_volume =
                weapon.volume_for(1) + mag_volume.saturating_sub(gun.magazine_well_ml);
            let mag_handling = handling(mag_volume);
            let insert = gun.reload_cost(8, mag_handling);
            let rounds = if count == 0 { mag.capacity } else { count };
            let round_handling = handling(ammo.volume_for(rounds));
            let fill = mag.reload_cost(rounds, round_handling);
            let fill_total = 100 + round_handling + fill;
            fields.extend([
                (format!("{key}.bare.mg"), json!(weapon.weight_for(1))),
                (format!("{key}.bare.ml"), json!(weapon.volume_for(1))),
                (format!("{key}.mag.mg"), json!(mag_mass)),
                (format!("{key}.mag.ml"), json!(mag_volume)),
                (
                    format!("{key}.loaded.mg"),
                    json!(weapon.weight_for(1) + mag_mass),
                ),
                (format!("{key}.loaded.ml"), json!(loaded_volume)),
                (format!("{key}.obtain_mag"), json!(100 + mag_handling)),
                (format!("{key}.insert"), json!(insert)),
                (
                    format!("{key}.insert_total"),
                    json!(100 + mag_handling + insert),
                ),
                (format!("{key}.eject"), json!(insert / 2)),
            ]);
            if count == 0 {
                fields.push((
                    format!("{key}.top_off"),
                    json!(fill_total + gun.reload_time),
                ));
            } else {
                fields.extend([
                    (format!("{key}.obtain_rounds"), json!(100 + round_handling)),
                    (format!("{key}.fill"), json!(fill)),
                    (format!("{key}.fill_total"), json!(fill_total)),
                    (format!("{key}.empty"), json!((fill / 2).min(200))),
                ]);
            }
        }
    }
    for (gun_id, ammo_id) in [
        ("shortbow", "arrow_wood"),
        ("longbow", "arrow_wood"),
        ("crossbow", "bolt_wood"),
        ("remington_870", "shot_00"),
        ("sw_619", "38_special"),
    ] {
        let gun = data
            .gun_stats(item(gun_id)?)
            .with_context(|| format!("missing gun {gun_id}"))?;
        let cost = handling(def(ammo_id)?.volume_for(1));
        for strength in [5, 8, 12, 20] {
            let key = format!("reload.{gun_id}.{strength}");
            let insert = gun.reload_cost(strength, cost);
            fields.extend([
                (format!("{key}.obtain"), json!(100 + cost)),
                (format!("{key}.insert"), json!(insert)),
                (format!("{key}.total"), json!(100 + cost + insert)),
            ]);
        }
    }
    Ok(())
}

/// Sample identical weapon, cartridge, armor and strength combinations in
/// both engines. Check magazine compatibility independently of a loaded gun.
fn compare_ranged(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    let item = |id: &str| data.item_kind(id).with_context(|| format!("missing {id}"));
    for id in [
        "glockmag",
        "glock17_17",
        "glockbigmag",
        "stanag30",
        "stanag5",
        "m9mag",
    ] {
        let mag = data
            .magazine_stats(item(id)?)
            .with_context(|| format!("missing magazine {id}"))?;
        fields.extend([
            (format!("{id}.capacity"), json!(mag.capacity)),
            (format!("{id}.reload"), json!(mag.reload_time)),
        ]);
        for gun_id in ["glock_19", "glock_17", "ar15", "remington_870", "shortbow"] {
            let gun = data
                .gun_stats(item(gun_id)?)
                .with_context(|| format!("missing gun {gun_id}"))?;
            fields.push((format!("{id}.{gun_id}"), json!(gun.accepts_magazine(id))));
        }
    }
    for (gun_id, ammo_id) in [
        ("glock_19", "9mm"),
        ("glock_19", "9mmfmj"),
        ("glock_19", "9mmP"),
        ("glock_17", "9mm"),
        ("ar15", "223"),
        ("ar15", "556"),
        ("sw_619", "38_special"),
        ("remington_870", "shot_00"),
        ("remington_870", "bp_shot_00"),
        ("remington_870", "shot_slug"),
        ("shortbow", "arrow_wood"),
        ("longbow", "arrow_wood"),
        ("shortbow", "arrow_field_point_fletched"),
        ("longbow", "arrow_fire_hardened_fletched"),
        ("crossbow", "bolt_wood"),
    ] {
        let key = format!("{gun_id}.{ammo_id}");
        let weapon = item(gun_id)?;
        let round = item(ammo_id)?;
        let gun = data
            .gun_stats(weapon)
            .with_context(|| format!("missing gun {gun_id}"))?;
        let ammo = data
            .ammo_stats(round)
            .with_context(|| format!("missing ammo {ammo_id}"))?;
        let loaded = |strength| {
            data.shot_stats(weapon, round, strength)
                .with_context(|| format!("incompatible {key}"))
        };
        let shot = loaded(8)?;
        fields.extend([
            (format!("{key}.skill"), json!(gun.skill)),
            (format!("{key}.ammo_type"), json!(ammo.ammo_type)),
            (format!("{key}.integral"), json!(gun.integral())),
            (format!("{key}.clip"), json!(gun.clip_size)),
            (format!("{key}.well"), json!(gun.magazine_well_ml)),
            (format!("{key}.reload"), json!(gun.reload_time)),
            (format!("{key}.one"), json!(gun.reload_one)),
            (format!("{key}.draw"), json!(gun.str_draw)),
            (format!("{key}.ras"), json!(gun.reload_and_shoot)),
            (format!("{key}.min_strength"), json!(gun.min_strength)),
            (format!("{key}.cost"), json!(shot.fire_time)),
            (format!("{key}.consumed"), json!(gun.ammo_to_fire)),
            (format!("{key}.dispersion"), json!(shot.dispersion)),
            (format!("{key}.sights"), json!(shot.sight_dispersion)),
            (format!("{key}.speed"), json!(shot.speed)),
            (format!("{key}.recoil"), json!(shot.recoil)),
            (format!("{key}.pellets"), json!(shot.pellets)),
            (format!("{key}.angle"), json!(shot.half_angle)),
            (format!("{key}.recovery"), json!(ammo.dont_recover_one_in)),
        ]);
        for strength in [5, 6, 8, 10] {
            let shot = loaded(strength)?;
            fields.push((format!("{key}.{strength}.range"), json!(shot.range)));
            for kind in [DamageType::Bullet, DamageType::Stab] {
                let prefix = format!("{key}.{strength}.{}", kind.id());
                let hit = shot.damage.iter().find(|v| v.kind == kind);
                fields.extend([
                    (
                        format!("{prefix}.damage"),
                        json!(hit.map_or(0, |v| v.amount)),
                    ),
                    (
                        format!("{prefix}.pen"),
                        json!(hit.map_or(0, |v| v.penetration)),
                    ),
                    (
                        format!("{prefix}.armor14"),
                        json!(shot.damage_after_armor(kind, 14)),
                    ),
                ]);
            }
        }
    }
    for id in [
        "grenade",
        "rock",
        "anvil",
        "bat",
        "knife_combat",
        "spear_wood",
        "spear_steel",
        "throwing_knife",
        "throwing_axe",
        "9mm",
        "arrow_wood",
    ] {
        let def = data
            .item_definition(id)
            .with_context(|| format!("missing thrown item {id}"))?;
        for strength in [1, 5, 8, 12, 20] {
            let key = format!("throw.{id}.{strength}");
            fields.push((format!("{key}.range"), json!(def.throw_range(strength))));
            let damage = data.throw_damage(item(id)?, strength);
            for kind in [DamageType::Bash, DamageType::Cut, DamageType::Stab] {
                let hit = damage.iter().find(|v| v.kind == kind);
                fields.push((
                    format!("{key}.{}", kind.id()),
                    json!(hit.map_or(0, |v| v.amount)),
                ));
            }
        }
    }
    for id in [
        "grenade",
        "improvised_grenade",
        "improvised_pipebomb",
        "dynamite_bomb",
    ] {
        let blast = data
            .explosion_stats(item(id)?)
            .with_context(|| format!("missing explosive {id}"))?;
        fields.extend([
            (format!("{id}.fuse"), json!(blast.fuse)),
            (format!("{id}.damage"), json!(blast.damage)),
            (format!("{id}.radius"), json!(blast.radius)),
            (format!("{id}.fragment"), json!(blast.fragment_damage)),
            (format!("{id}.range"), json!(blast.fragment_range)),
            (format!("{id}.armor"), json!(blast.fragment_armor_percent)),
        ]);
    }
    for id in ["pebble", "rock"] {
        for strength in [1, 5, 8, 12, 20] {
            let shot = data
                .shot_stats(item("sling")?, item(id)?, strength)
                .context("missing sling load")?;
            fields.push((format!("sling.{id}.{strength}.range"), json!(shot.range)));
        }
    }
    for id in [
        "arrow_exploding",
        "bolt_explosive",
        "shot_he",
        "40x46mm_m433",
    ] {
        let blast = data
            .explosion_stats(item(id)?)
            .with_context(|| format!("missing ammo effect for {id}"))?;
        fields.extend([
            (format!("{id}.damage"), json!(blast.damage)),
            (format!("{id}.radius"), json!(blast.radius)),
        ]);
    }
    reload_fields(data, &mut fields)?;
    compare_fields("ranged", expected, fields)
}

/// Check the three independent permissions BN exposes on the same adjacent square.
fn compare_item_access(data: &Catalog, expected: &BTreeMap<String, bool>) -> Result<()> {
    let mut fields = Vec::new();
    for (terrain, furniture) in [
        ("t_floor", "f_null"),
        ("t_floor", "f_rack"),
        ("t_floor", "f_locker"),
        ("t_floor", "f_safe_l"),
        ("t_floor", "f_crate_c"),
        ("t_console_broken", "f_null"),
    ] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".x"], "fill_ter": "t_floor",
            "terrain": {"x": terrain}, "furniture": {"x": furniture}
        }))?;
        let world = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
        let east = Point { x: 1, y: 0 };
        let tile = world.map().at(east).context("missing access sample")?;
        let prefix = format!("{terrain}.{furniture}");
        fields.extend([
            (format!("{prefix}.walk"), tile.move_cost().is_some()),
            (format!("{prefix}.pickup"), world.can_access_items(east)),
            (format!("{prefix}.drop"), world.can_drop_at(east)),
        ]);
    }
    compare_fields("item_access", expected, fields)
}

fn transfer_moves(world: &mut World<'_>, action: Action, expected: Outcome) -> Result<u64> {
    let start = world.elapsed_moves();
    let outcome = world.apply(action);
    ensure!(
        outcome == expected,
        "{action:?}: expected {expected:?}, got {outcome:?}"
    );
    Ok(world.elapsed_moves() - start)
}

/// Reproduce BN's loadout from empty hands. Drop one charge, then the remainder
/// of the original pack, so the timed actions also check the split and its identity.
fn compare_carry(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    for id in ["bandages", "bandages_makeshift"] {
        let def = data
            .item_definition(id)
            .with_context(|| format!("Rust missing {id}"))?;
        fields.push((format!("{id}.stack_size"), json!(def.stack_size)));
        for count in [1, 2, 3, 6, 9] {
            fields.extend([
                (
                    format!("{id}.{count}.weight_mg"),
                    json!(def.weight_for(count)),
                ),
                (
                    format!("{id}.{count}.volume_ml"),
                    json!(def.volume_for(count)),
                ),
            ]);
        }
    }
    let floor: MapSpec = serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"}))?;
    let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
    world.set_survivor(Survivor::new(data))?;
    world.set_manual_pickup(true);
    fields.push((
        "empty.storage_ml".to_owned(),
        json!(world.load().storage_ml),
    ));
    let bat = data
        .item_kind("bat_metal_bolted")
        .context("missing bolted bat")?;
    let east = Point { x: 1, y: 0 };
    for (id, kind) in [(1, Item::Jacket), (2, bat), (3, Item::Battery)] {
        world.place_item(east, kind, 1)?;
        let moves = transfer_moves(&mut world, Action::Pickup(id), Outcome::PickedUp(kind))?;
        if kind == Item::Battery {
            fields.push(("pickup.moves".to_owned(), json!(moves)));
        }
    }
    let load = world.load();
    fields.extend([
        ("equipped.weight_mg".to_owned(), json!(load.weight_mg)),
        ("equipped.volume_ml".to_owned(), json!(load.volume_ml)),
        ("equipped.storage_ml".to_owned(), json!(load.storage_ml)),
        (
            "spare_bat".to_owned(),
            json!(world.can_store(bat, 1, false)),
        ),
        (
            "spare_battery".to_owned(),
            json!(world.can_store(Item::Battery, 1, false)),
        ),
    ]);
    world.place_item(
        east,
        Item::Bandage,
        data.bandage().context("missing bandages")?.charges,
    )?;
    transfer_moves(
        &mut world,
        Action::Pickup(4),
        Outcome::PickedUp(Item::Bandage),
    )?;
    for (label, id, count, kind) in [
        ("battery", 3, 1, Item::Battery),
        ("bandage", 4, 1, Item::Bandage),
        ("remaining", 4, 2, Item::Bandage),
        ("wielded", 2, 1, bat),
        ("worn", 1, 1, Item::Jacket),
    ] {
        let action = Action::Drop {
            id,
            count,
            position: east,
        };
        let moves = transfer_moves(&mut world, action, Outcome::Dropped(kind))?;
        fields.push((format!("drop.{label}.moves"), json!(moves)));
        if label == "bandage" {
            fields.push(("bandages.left".to_owned(), json!(world.count(kind))));
        }
    }
    compare_fields("carry", expected, fields)
}

/// Pour from a nearby glass bottle so a third charge is still available when
/// each sample is full. Then carry both test vessels and compare how the
/// jacket's remaining space limits expansion of the flexible bag.
fn compare_containers(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    let kind = |id: &str| {
        data.item_kind(id)
            .with_context(|| format!("Rust missing {id}"))
    };
    let clean = kind("water_clean")?;
    let untreated = kind("water")?;
    for id in ["water_clean", "water"] {
        let liquid = data
            .item_definition(id)
            .with_context(|| format!("Rust missing {id}"))?;
        fields.push((format!("{id}.liquid"), json!(liquid.liquid)));
    }
    let floor: MapSpec = serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"}))?;
    let east = Point { x: 1, y: 0 };
    for id in ["bottle_plastic", "bag_iv"] {
        let stats = data
            .item_definition(id)
            .and_then(|def| def.container.as_ref())
            .with_context(|| format!("Rust missing container {id}"))?;
        fields.extend([
            (format!("{id}.capacity_ml"), json!(stats.capacity_ml)),
            (format!("{id}.rigid"), json!(stats.rigid)),
            (format!("{id}.seals"), json!(stats.seals)),
            (format!("{id}.watertight"), json!(stats.watertight)),
        ]);
        let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
        world.place_item(east, kind("bottle_glass")?, 1)?;
        world.place_item(east, kind(id)?, 1)?;
        world.place_liquid(1, clean, 3)?;
        let pour = Action::Pour { from: 1, to: 2 };
        for charges in 0..=2 {
            if charges > 0 {
                transfer_moves(&mut world, pour, Outcome::Poured(clean))?;
            }
            let vessel = world.instance(2).context("missing receiving container")?;
            let (weight, volume) = world.dimensions(vessel);
            let prefix = format!("{id}.{charges}");
            fields.extend([
                (format!("{prefix}.weight_mg"), json!(weight)),
                (format!("{prefix}.volume_ml"), json!(volume)),
                (
                    format!("{prefix}.clean"),
                    json!(world.remaining_charges(2, clean)),
                ),
                (
                    format!("{prefix}.untreated"),
                    json!(world.remaining_charges(2, untreated)),
                ),
            ]);
        }
        ensure!(
            world.pour_preview(1, 2) == Outcome::ContainerFull,
            "{id} did not report full after two charges"
        );
    }
    let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
    world.set_survivor(Survivor::new(data))?;
    world.set_manual_pickup(true);
    let bottle = kind("bottle_plastic")?;
    let bag = kind("bag_iv")?;
    for item in [Item::Jacket, bottle, bag] {
        world.place_item(east, item, 1)?;
    }
    world.place_liquid(2, clean, 2)?;
    for (id, item) in [(1, Item::Jacket), (2, bottle), (3, bag)] {
        transfer_moves(&mut world, Action::Pickup(id), Outcome::PickedUp(item))?;
    }
    for charges in 0..=1 {
        if charges == 1 {
            transfer_moves(
                &mut world,
                Action::Pour { from: 2, to: 3 },
                Outcome::Poured(clean),
            )?;
        }
        let load = world.load();
        let prefix = format!("jacket.{charges}");
        fields.extend([
            (format!("{prefix}.weight_mg"), json!(load.weight_mg)),
            (format!("{prefix}.volume_ml"), json!(load.volume_ml)),
            (
                format!("{prefix}.into_bag"),
                json!(world.pour_preview(2, 3) == Outcome::Poured(clean)),
            ),
            (
                format!("{prefix}.into_bottle"),
                // The rigid bottle needs no extra storage. The bag starts empty,
                // so a transfer preview would skip the bottle's capacity check.
                json!(world.remaining_charges(2, clean) > 0),
            ),
        ]);
    }
    compare_fields("containers", expected, fields)
}

/// Check the complete battery catalog against spawned BN magazines. In play,
/// charge only the second light cell and compare both partial transfer limits.
fn compare_batteries(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    for id in data.item_ids() {
        if let Some(stats) = data.item_definition(id).and_then(|def| def.battery) {
            fields.extend([
                (format!("{id}.capacity"), json!(stats.capacity)),
                (format!("{id}.initial"), json!(stats.initial)),
                (format!("{id}.rechargeable"), json!(stats.rechargeable)),
            ]);
        }
    }

    let floor: MapSpec = serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"}))?;
    let start = Point { x: 0, y: 0 };
    let east = Point { x: 1, y: 0 };
    let mut world = World::new(floor.build(data)?, start)?;
    world.set_survivor(Survivor::new(data))?;
    world.set_manual_pickup(true);
    world.set_charger(start)?;
    world.place_item(east, Item::Jacket, 1)?;
    world.place_item_by_id(east, "light_battery_cell", 2)?;
    world.place_item_by_id(east, "light_disposable_cell", 1)?;
    world.place_item(east, Item::Battery, 1)?;
    for id in 1..=5 {
        let kind = world.instance(id).context("missing placed gear")?.kind;
        transfer_moves(&mut world, Action::Pickup(id), Outcome::PickedUp(kind))?;
    }

    for (id, name, delta) in [
        (3, "light.fresh", 0_i32),
        (4, "disposable.fresh", 0),
        (5, "medium.fresh", 0),
        (3, "light.full", 100),
        (3, "light.partial", -40),
        (4, "disposable.empty", -300),
        (5, "medium.partial", 75),
        (5, "medium.overfill", 500),
        (5, "medium.overdraw", -600),
    ] {
        if delta != 0 {
            let amount = delta.unsigned_abs();
            let action = if delta > 0 {
                Action::Charge { id, amount }
            } else {
                Action::Discharge { id, amount }
            };
            let (key, actual) = match world.apply(action) {
                Outcome::Charged(n) if delta > 0 => ("added", n),
                Outcome::Discharged(n) if delta < 0 => ("used", n),
                result => anyhow::bail!("{name}: unexpected {result:?} for {action:?}"),
            };
            fields.push((format!("{name}.{key}"), json!(actual)));
        }
        let cell = world
            .instance(id)
            .with_context(|| format!("missing {name}"))?;
        let (weight, volume) = world.dimensions(cell);
        fields.extend([
            (format!("{name}.weight_mg"), json!(weight)),
            (format!("{name}.volume_ml"), json!(volume)),
        ]);
        if delta != 0 {
            let state = world
                .battery(id)
                .with_context(|| format!("missing {name} state"))?;
            fields.extend([
                (format!("{name}.remaining"), json!(state.charges)),
                (format!("{name}.carried"), json!(cell.position.is_none())),
            ]);
        }
    }
    let spare = world.battery(2).context("missing spare light cell")?;
    fields.push(("light.spare".to_owned(), json!(spare.charges)));
    compare_fields("batteries", expected, fields)
}

/// Apply each increment to the second copy and compare the actual strike bonus.
/// The isolated test catalog also exercises caps below and above four levels.
fn compare_weapon_damage(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let fixtures = Catalog::load(Path::new("data/mods/TEST_DATA/rusty_twilight"))?;
    let base = [
        "bat",
        "bat_metal_bolted",
        "cudgel",
        "2h_flail_wood",
        "2h_flail_steel",
        "battleaxe_fake",
    ]
    .into_iter()
    .map(|id| (data, "t_floor", id));
    let custom = fixtures
        .item_ids()
        .map(|id| (&fixtures, "t_test_crt_floor", id));
    let mut fields = Vec::new();
    for (data, terrain, id) in base.chain(custom) {
        let floor: MapSpec = serde_json::from_value(json!({"rows":[".."], "fill_ter":terrain}))?;
        let mut world = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
        world.set_survivor(Survivor::new(data))?;
        let kind = data
            .item_kind(id)
            .with_context(|| format!("Rust missing {id}"))?;
        let stats = data
            .item_definition(id)
            .and_then(|def| def.durability)
            .with_context(|| format!("Rust missing {id} durability"))?;
        let unarmed = world.attack_damage();
        world.place_item(Point { x: 1, y: 0 }, kind, 2)?;
        transfer_moves(&mut world, Action::Step(Direction::East), Outcome::Moved)?;
        transfer_moves(
            &mut world,
            Action::ToggleInstance(2),
            Outcome::Wielded(kind),
        )?;
        fields.extend([
            (format!("{id}.max_damage"), json!(stats.max_damage)),
            (
                format!("{id}.chip_resistance"),
                json!(stats.chip_resistance),
            ),
        ]);
        for hits in 0..=stats.max_damage {
            let state = world
                .weapon_condition(2)
                .with_context(|| format!("missing {id} after {hits} increments"))?;
            ensure!(state.max_damage == stats.max_damage, "{id} limit changed");
            ensure!(
                world.attack_damage().checked_sub(unarmed) == Some(state.bashing),
                "{id} strike differs from weapon condition after {hits} increments"
            );
            let destroyed = world
                .damage_weapon(2)
                .with_context(|| format!("could not damage {id} after {hits} increments"))?;
            let prefix = format!("{id}.{hits}");
            fields.extend([
                (format!("{prefix}.damage"), json!(state.damage)),
                (format!("{prefix}.level"), json!(state.level)),
                (format!("{prefix}.bashing"), json!(state.bashing)),
                (format!("{prefix}.destroyed"), json!(destroyed)),
            ]);
            if destroyed {
                break;
            }
        }
        ensure!(
            world.instance(2).is_none() && world.count(kind) == 1,
            "{id} destruction failed"
        );
        let spare = world
            .weapon_condition(1)
            .with_context(|| format!("missing spare {id}"))?;
        fields.extend([
            (
                format!("{id}.armed"),
                json!(world.weapon_instance().is_some()),
            ),
            (
                format!("{id}.spare.carried"),
                json!(world.instance(1).is_some_and(|i| i.position.is_none())),
            ),
            (format!("{id}.spare.damage"), json!(spare.damage)),
        ]);
    }
    compare_fields("weapon_damage", expected, fields)
}

/// Hands have no same-size target weight. Probe them directly alongside the
/// two arms so the mask and the percentage are both checked on each side.
fn hand_coverage(
    fields: &mut Vec<(String, Value)>,
    key: &str,
    armor: ArmorStats,
    side: Option<Side>,
) {
    for (part, covered) in [
        ("arm_l", armor.covers_on(BodyPart::ArmL, side)),
        ("arm_r", armor.covers_on(BodyPart::ArmR, side)),
        ("hand_l", armor.covers_hand(Side::Left, side)),
        ("hand_r", armor.covers_hand(Side::Right, side)),
    ] {
        fields.push((
            format!("{key}.coverage.{part}"),
            json!(if covered { armor.coverage } else { 0 }),
        ));
    }
}

/// Wear each loadout through the same actions as a player. Probe wielding
/// after a shield and wearing a shield after a weapon independently.
fn compare_hand_armor(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let floor: MapSpec = serde_json::from_value(json!({"rows":[".."], "fill_ter":"t_floor"}))?;
    let mut base = World::new(floor.build(data)?, Point { x: 0, y: 0 })?;
    base.set_survivor(Survivor::new(data))?;
    let mut ids = BTreeMap::new();
    for name in [
        "medium_battery_cell",
        "steel_plate",
        "bat",
        "jacket_leather",
        "gloves_leather",
        "gauntlet_fencing",
        "gauntlet_fencing_l",
        "shield_wooden",
        "shield_targe_wooden",
    ] {
        ids.insert(name, base.place_single_by_id(Point { x: 1, y: 0 }, name)?);
    }
    transfer_moves(&mut base, Action::Step(Direction::East), Outcome::Moved)?;
    ensure!(
        !base.is_two_handed(ids["medium_battery_cell"]) && base.is_two_handed(ids["steel_plate"]),
        "handling samples must exercise both grips"
    );
    let kind = |name: &str| {
        data.item_kind(name)
            .with_context(|| format!("Rust missing {name}"))
    };
    let armor = |name: &str| {
        data.armor_stats(kind(name)?)
            .with_context(|| format!("missing {name} armor"))
    };
    let wear = |world: &mut World<'_>, name: &str| {
        transfer_moves(
            world,
            Action::ToggleInstance(ids[name]),
            Outcome::Worn(kind(name)?),
        )
    };
    let available = |world: &World<'_>, name: &str, success: Outcome| -> Result<bool> {
        let actual = world.gear_change(ids[name]);
        ensure!(
            actual == success || actual == Outcome::HandsBusy,
            "{name}: unexpected {actual:?}"
        );
        Ok(actual == success)
    };
    let measure = |world: &World<'_>, key: &str, fields: &mut Vec<(String, Value)>| -> Result<()> {
        for (label, side) in [("l", Side::Left), ("r", Side::Right)] {
            fields.extend([
                (
                    format!("{key}.encumbrance.arm_{label}"),
                    json!(world.arm_encumbrance(side)),
                ),
                (
                    format!("{key}.encumbrance.hand_{label}"),
                    json!(world.hand_encumbrance(side)),
                ),
            ]);
        }
        for (label, name) in [("battery", "medium_battery_cell"), ("plate", "steel_plate")] {
            let moves = world
                .handling_cost(ids[name])
                .with_context(|| format!("cannot handle {name}"))?;
            fields.push((format!("{key}.{label}.handling"), json!(moves)));
        }
        for (label, name) in [("bat", "bat"), ("plate", "steel_plate")] {
            let allowed = available(world, name, Outcome::Wielded(kind(name)?))?;
            fields.push((format!("{key}.{label}.wield"), json!(allowed)));
        }
        let mut armed = world.clone();
        transfer_moves(
            &mut armed,
            Action::ToggleInstance(ids["bat"]),
            Outcome::Wielded(Item::Bat),
        )?;
        for (label, state) in [("unarmed", world), ("bat", &armed)] {
            fields.extend([
                (format!("{key}.{label}.moves"), json!(state.attack_cost())),
                (
                    format!("{key}.{label}.stamina"),
                    json!(state.stamina_cost()),
                ),
            ]);
        }
        Ok(())
    };

    let mut fields = Vec::new();
    for key in [
        "none",
        "gloves_leather",
        "gauntlet_fencing",
        "gauntlet_fencing_l",
        "jacket_gloves",
        "targe",
    ] {
        let mut world = base.clone();
        let shield = if key == "targe" {
            "shield_targe_wooden"
        } else {
            "shield_wooden"
        };
        if key == "jacket_gloves" {
            wear(&mut world, "jacket_leather")?;
            wear(&mut world, "gloves_leather")?;
        } else if !matches!(key, "none" | "targe") {
            wear(&mut world, key)?;
            let stats = armor(key)?;
            ensure!(
                stats.is_gloves() && world.gloves_instance() == Some(ids[key]),
                "{key} not worn on hands"
            );
            fields.push((format!("{key}.thickness"), json!(stats.protection)));
            hand_coverage(&mut fields, key, stats, None);
        }
        if key != "targe" {
            measure(&world, &format!("{key}.none"), &mut fields)?;
        }
        wear(&mut world, shield)?;
        ensure!(
            world.shield_instance() == Some(ids[shield]),
            "{key}: missing shield"
        );
        for label in ["auto", "swapped"] {
            if label == "swapped" {
                let opposite = world
                    .shield_side()
                    .context("missing automatic side")?
                    .opposite();
                let moves = transfer_moves(
                    &mut world,
                    Action::SetShieldSide(ids[shield], opposite),
                    Outcome::ShieldSide(opposite),
                )?;
                fields.push((format!("{key}.swap.moves"), json!(moves)));
            }
            let side = world.shield_side().context("missing shield side")?;
            let prefix = format!("{key}.{label}");
            fields.push((format!("{prefix}.left"), json!(side == Side::Left)));
            hand_coverage(&mut fields, &prefix, armor(shield)?, Some(side));
            measure(&world, &prefix, &mut fields)?;
        }
    }
    for shield in ["shield_wooden", "shield_targe_wooden"] {
        let stats = armor(shield)?;
        ensure!(stats.is_shield(), "missing shield slot for {shield}");
        fields.push((format!("{shield}.thickness"), json!(stats.protection)));
        for weapon in ["bat", "steel_plate"] {
            let mut world = base.clone();
            transfer_moves(
                &mut world,
                Action::ToggleInstance(ids[weapon]),
                Outcome::Wielded(kind(weapon)?),
            )?;
            let allowed = available(&world, shield, Outcome::Worn(kind(shield)?))?;
            fields.push((format!("{shield}.wear_with.{weapon}"), json!(allowed)));
        }
    }
    compare_fields("hand_armor", expected, fields)
}

/// Compare independently generated weight probes with the actual BN avatar. Use
/// one floor step per pace, so running consumes half the moves of walking.
fn compare_burden(data: &Catalog, expected: &BTreeMap<String, Value>) -> Result<()> {
    let mut fields = Vec::new();
    let fresh = Survivor::new(data);
    for strength in [1, 8, 20] {
        let capacity = Survivor { strength, ..fresh }.weight_capacity_mg();
        fields.push((format!("capacity_mg.{strength}"), json!(capacity)));
    }
    let empty = Load {
        capacity_mg: fresh.weight_capacity_mg(),
        ..Load::default()
    };
    for grams in [44_999, 45_000, 45_001, 180_000, 180_001] {
        let mg = grams * 1000;
        fields.extend([
            (format!("{grams}.safe"), json!(empty.can_lift(mg, false))),
            (
                format!("{grams}.dangerous"),
                json!(empty.can_lift(mg, true)),
            ),
        ]);
    }
    let rules = data.stamina_rules();
    for grams in [
        44_999, 45_000, 45_001, 45_449, 45_450, 46_799, 46_800, 67_500, 180_000,
    ] {
        let load = Load {
            weight_mg: grams * 1000,
            ..empty
        };
        for (pace, running) in [("walk", false), ("run", true)] {
            let moves = rules.move_cost(100, false, running);
            let burn = fresh.loaded_move_burn(moves, rules, running, load);
            fields.push((format!("{grams}.{pace}"), json!(burn)));
        }
        fields.push((format!("{grams}.speed"), json!(load.speed())));
    }
    compare_fields("burden", expected, fields)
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
    let extra = [
        "pwr_sub_s_roof",
        "office_tower_open_air_corner",
        "s_jewelry_roof",
    ];
    ensure!(
        reference.maps.len() == 8 + extra.len(),
        "unexpected BN reference map count"
    );
    for id in extra {
        ensure!(
            reference.maps.contains_key(id) && maps.additional_ids(data).any(|key| key == id),
            "missing extended BN map {id}"
        );
    }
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
    ensure!(samples.len() == 9, "expected nine BN placement samples");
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

/// Recreate the sampling schedule independently so a missing day or a
/// duplicate boundary cannot silently reduce coverage. Compare both BN
/// light floats by their bits, avoiding JSON decimal rounding.
/// A child can change its item type and retain the parent's food slot.
fn compare_food(data: &Catalog, reference: &BTreeMap<String, Value>) -> Result<()> {
    ensure!(!reference.is_empty(), "missing BN food definitions");
    let mut count = 0;
    for id in data.item_ids() {
        let Some(stats) = data.item_kind(id).and_then(|kind| data.food_stats(kind)) else {
            continue;
        };
        let bn = reference
            .get(id)
            .with_context(|| format!("food {id} missing from BN"))?;
        let rust = json!(stats);
        ensure!(bn == &rust, "food {id}: BN {bn}, Rust {rust}");
        count += 1;
    }
    ensure!(
        count == reference.len(),
        "expected {} food definitions, got {count}",
        reference.len()
    );
    Ok(())
}

fn compare_creation(root: &Path, reference: &Reference) -> Result<usize> {
    use std::collections::BTreeSet;
    let characters = crt_core::character::CharacterCatalog::load(root)?;
    for (id, job) in &characters.professions {
        let expected = reference
            .professions
            .get(id)
            .with_context(|| format!("BN profession {id}"))?;
        let traits: BTreeSet<String> = serde_json::from_value(expected["traits"].clone())?;
        ensure!(
            job.traits == traits
                && expected["points"] == job.points
                && expected["skills"] == json!(job.skills),
            "profession mismatch {id}: {expected}"
        );
    }
    for id in characters.scenarios.keys() {
        let jobs = characters
            .professions
            .keys()
            .filter(|job| characters.permits(id, job))
            .cloned()
            .collect::<BTreeSet<_>>();
        ensure!(
            reference.scenarios.get(id) == Some(&jobs),
            "profession selection mismatch {id}"
        );
    }
    for (id, t) in &characters.traits {
        ensure!(
            reference.traits.get(id) == Some(&t.starting_trait),
            "starting trait mismatch {id}"
        );
    }
    Ok(characters.professions.len() * 3 + characters.scenarios.len() + characters.traits.len())
}

fn compare_disassembly(
    data: &Catalog,
    catalog: &RecipeCatalog,
    expected: &BTreeMap<String, Value>,
) -> Result<usize> {
    let mut count = 0;
    let mut books = 0;
    for id in data.item_ids() {
        let def = data
            .item_definition(id)
            .context("missing disassembly result")?;
        let Some(recipe) = catalog.disassembly(id) else {
            if let Some(pages) = catalog.paper_pages(def) {
                ensure!(
                    expected.get(id) == Some(&json!([pages * 10, 1, "none", 0])),
                    "book disassembly mismatch {id} {pages} {:?}",
                    expected.get(id)
                );
                books += 1;
            } else {
                ensure!(!expected.contains_key(id), "missing disassembly for {id}");
            }
            continue;
        };
        let batch = recipe.disassembly_batch_size(def);
        let actual = json!([
            recipe.time_moves,
            batch,
            recipe.skill_used.as_deref().unwrap_or("none"),
            recipe.difficulty
        ]);
        ensure!(
            expected.get(id) == Some(&actual),
            "disassembly mismatch {id}: CRT {actual}, BN {:?}",
            expected.get(id)
        );
        count += 1;
    }
    ensure!(
        count == catalog.disassembly_count(),
        "unresolved disassembly ids"
    );
    ensure!(
        count == 1875 && books == 332,
        "expected 1875 disassembly recipes and 332 books in {BN_RELEASE}, got {count} and {books}"
    );
    Ok((count + books) * 4)
}

fn compare_recipes(
    data: &Catalog,
    recipes: &RecipeCatalog,
    expected: &BTreeMap<String, Value>,
) -> Result<usize> {
    use crt_core::crafting::Component;
    let groups = |parts: &[Vec<Component>]| {
        parts
            .iter()
            .map(|g| {
                g.iter()
                    .map(|c| json!([c.id, c.count, c.recoverable]))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let mut checks = 0;
    for (id, r) in &recipes.recipes {
        let row = expected
            .get(id)
            .with_context(|| format!("missing BN recipe {id}"))?;
        let qualities = r
            .requirements
            .qualities
            .iter()
            .map(|g| {
                g.iter()
                    .map(|q| json!([q.id, q.amount, q.level]))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let actual = json!({
            "result":r.result,"skill":r.skill_used.as_deref().unwrap_or("none"),
            "difficulty":r.difficulty,"time":r.time_moves,"batch":r.batch_time(6)?,
            "makes":r.makes_amount(data)?,"required":r.required_skills,
            "auto":r.autolearn.clone().unwrap_or_default(),"books":r.book_learn,
            "byproducts":r.byproducts,"tools":groups(&r.requirements.tools),
            "components":groups(&r.requirements.components),"qualities":qualities
        });
        for (field, value) in actual.as_object().expect("recipe fields") {
            let mut found = value.clone();
            let mut wanted = row[field].clone();
            if matches!(field.as_str(), "tools" | "components" | "qualities") {
                // Catch's test mod adds a forge to real base-game groups.
                // Compare all base alternatives including their multiplicity.
                for side in [&mut found, &mut wanted] {
                    for group in side.as_array_mut().context("missing requirement group")? {
                        let group = group.as_array_mut().context("missing alternative")?;
                        group.retain(|v| v[0] != "test_enchanted_forge");
                        group.sort_by_cached_key(Value::to_string);
                    }
                }
            }
            ensure!(
                found == wanted,
                "recipe {id} {field}: CRT {found}, BN {wanted}"
            );
            checks += 1;
        }
    }
    ensure!(
        recipes.recipes.len() == 3235,
        "expected 3235 recipes in {BN_RELEASE}, got {}",
        recipes.recipes.len()
    );
    Ok(checks)
}

fn compare_training(data: &Catalog, rows: &[Value]) -> Result<()> {
    use crt_core::character::{equilibrium, fatigue_cap, CharacterProfile, Training};
    ensure!(rows.len() == 165, "incomplete BN training samples");
    for row in rows {
        if let Some(morale) = row["morale"].as_i64() {
            let fatigue = row["fatigue"].as_i64().context("missing fatigue")? as i32;
            ensure!(
                row["cap"] == fatigue_cap(fatigue)
                    && row["focus"] == equilibrium(morale as i32, fatigue),
                "focus mismatch: {row}"
            );
        } else {
            let mut profile = CharacterProfile::valley(Survivor::new(data), 15);
            profile.skills.insert(
                "melee".to_owned(),
                serde_json::from_value(row["level"].clone())?,
            );
            let mut progress = Training::new(&profile, 0);
            progress.gain("melee", serde_json::from_value(row["amount"].clone())?, 10);
            ensure!(
                row["next"] == progress.level("melee")
                    && row["exercise"] == progress.practice["melee"],
                "skill mismatch: {row}"
            );
        }
    }
    Ok(())
}

fn compare_calendar(samples: &[Value]) -> Result<()> {
    let calendar = Calendar::default();
    let turn = u64::from(crt_core::MOVES_PER_TURN);
    let mut times = vec![0, 1, 59, 60, 3600];
    for day in 0..120 {
        let midnight = 16 * 3600 + day * 86_400;
        let date = calendar.at(midnight * turn);
        let twilight = |minutes| {
            let event = midnight + u64::from(minutes) * 60;
            [
                event - 1,
                event,
                event + 1,
                event + 1800,
                event + 3599,
                event + 3600,
                event + 3601,
            ]
        };
        times.push(midnight);
        times.extend(twilight(date.sunrise_minutes));
        times.extend([43_199, 43_200, 43_201].map(|offset| midnight + offset));
        times.extend(twilight(date.sunset_minutes));
        times.push(midnight + 86_399);
    }
    ensure!(
        samples.len() == times.len(),
        "unexpected BN calendar sample count"
    );
    let mut previous = 0;
    for (bn, seconds) in samples.iter().zip(times) {
        let moves = seconds * turn;
        let clock = calendar.at(moves);
        let ticks =
            [60, 420, 3600, 86_400].map(|period| calendar.ticks_between(previous, moves, period));
        let rust = json!({
            "seconds": seconds,
            "days": clock.days, "year": clock.year, "season": clock.season as u8,
            "day": clock.day, "hour": clock.hour, "minute": clock.minute, "second": clock.second,
            "sunrise_minutes": clock.sunrise_minutes, "sunset_minutes": clock.sunset_minutes,
            "moon_phase": clock.moon_phase,
            "is_day": clock.is_day, "is_night": clock.is_night,
            "is_dawn": clock.is_dawn, "is_dusk": clock.is_dusk,
            "light_bits": clock.light.to_bits(), "solar_light_bits": clock.solar_light.to_bits(),
            "ticks": ticks,
        });
        ensure!(bn == &rust, "calendar at {seconds}s: BN {bn}, Rust {rust}");
        previous = moves;
    }
    Ok(())
}

/// Give a record-specific diagnostic even for inherited numeric fields.
fn compare_record(group: &str, id: &str, rust: Value, bn: Option<&Value>) -> Result<()> {
    let bn = bn.with_context(|| format!("BN missing {group} {id}"))?;
    if let Some(fields) = rust.as_object() {
        for (key, actual) in fields {
            let expected = &bn[key];
            ensure!(
                expected == actual,
                "{group} {id} {key}: BN {expected}, Rust {actual}"
            );
        }
    }
    ensure!(bn == &rust, "{group} {id}: BN {bn}, Rust {rust}");
    Ok(())
}

/// Check every construction representable without the native special
/// handlers and every comestible with a seed slot.
fn compare_homestead(data: &Catalog, r: &Reference) -> Result<()> {
    use crt_core::Device;
    let mut plans = 0;
    for p in data.constructions() {
        let fields = json!({
            "moves":p.duration_moves, "skills":p.skills, "flags":p.flags,
            "before_terrain":p.pre_terrain.as_deref().unwrap_or_default(),
            "before_furniture":p.pre_furniture.as_deref().unwrap_or_default(),
            "after_terrain":p.post_terrain.as_deref().unwrap_or_default(),
            "after_furniture":p.post_furniture.as_deref().unwrap_or_default()
        });
        compare_record("construction", &p.id, fields, r.construction.get(&p.id))?;
        plans += 1;
    }
    let mut seeds = 0;
    for id in data.item_ids() {
        if let Some(seed) = data.item_definition(id).and_then(|i| i.seed.as_ref()) {
            compare_record("seed", id, json!(seed), r.seeds.get(id))?;
            seeds += 1;
        }
    }
    ensure!(
        seeds > 0
            && seeds
                == r.seeds
                    .keys()
                    .filter(|id| data
                        .item_definition(id)
                        .is_some_and(|d| d.kind == "COMESTIBLE"))
                    .count(),
        "unexpected seed count {seeds}"
    );
    let mut devices = 0;
    for tile in data.furnishings() {
        let Some(device) = &tile.site.device else {
            continue;
        };
        let rule = match device {
            Device::Battery { capacity } => json!(["battery", capacity]),
            Device::Solar { watts } => json!(["solar", watts]),
            Device::Charger { watts } => json!(["charger", watts]),
            Device::Wind { watts } => json!(["wind", watts]),
            Device::Steady {
                kj,
                period,
                on_empty,
            } => json!([
                "steady_consumer",
                kj,
                period,
                on_empty.as_deref().unwrap_or("f_null")
            ]),
            Device::Watcher { min_kj, powered } => json!(["charge_watcher", min_kj, powered]),
        };
        compare_record("grid device", &tile.id, rule, r.devices.get(&tile.id))?;
        devices += 1;
    }
    // The reference marks other active tiles (portals and cable connectors)
    // by name alone. None has a generator, consumer or storage rule.
    ensure!(
        devices > 0 && devices == r.devices.values().filter(|d| d.get(1).is_some()).count(),
        "unexpected grid device count {devices}"
    );
    ensure!(plans > 0, "no constructions checked");
    println!("Matched BN on {plans} construction plans, {seeds} seed definitions and {devices} grid devices.");
    Ok(())
}

/// Compare the effect of each condition emitted by a deterministic local
/// year. BN's spatial weather generator has a different input domain.
fn compare_climate(data: &Catalog, r: &Reference) -> Result<()> {
    let clock = Calendar::new(0, 0, 30)?;
    let mut seen = std::collections::BTreeSet::new();
    for seed in [0, 42, 12345, 789] {
        for hour in 0..120 * 24 {
            let w = data.weather_at(
                clock,
                seed,
                hour * 3600 * u64::from(crt_core::MOVES_PER_TURN),
            );
            if seen.insert(w.id.clone()) {
                let values = json!([
                    w.precipitation,
                    w.rain,
                    w.acidic,
                    w.light_modifier,
                    (w.sight_penalty * 1000.).round() as i64,
                    w.sound_attenuation,
                    w.ranged_penalty
                ]);
                compare_record("weather", &w.id, values, r.conditions.get(&w.id))?;
            }
        }
    }
    // Acidic precipitation requires the spatial weather-pattern simulation.
    for (id, rule) in &r.conditions {
        if id != "null" && !id.starts_with("test_") && rule[2] == false {
            ensure!(seen.contains(id), "missing forecast condition {id}");
        }
    }
    let warmth = data.item_ids().filter_map(|id| {
        let n = data.item_definition(id)?.warmth;
        (n != 0).then_some((id, n))
    });
    compare_fields("clothing warmth", &r.warmth, warmth)?;

    // Drive visibility through the normal observation code. The field lies
    // between player and target. Keep the room dark to isolate its own light.
    let map: MapSpec = serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"}))?;
    let mut base = World::new(map.build(data)?, Point { x: 0, y: 0 })?;
    base.enable_environment(clock, 42)?;
    base.enable_senses(clock)?;
    let middle = Point { x: 1, y: 0 };
    let target = Point { x: 2, y: 0 };
    ensure!(
        base.can_see(target) && base.light_at(middle) < 20,
        "invalid dark room"
    );
    ensure!(r.fields.len() == 4, "missing BN field families");
    for (id, levels) in &r.fields {
        let kind: crt_core::FieldKind = serde_json::from_value(json!(id))?;
        for (i, &(transparent, light)) in levels.iter().enumerate() {
            let mut world = base.clone();
            let intensity = u8::try_from(i + 1)?;
            world.add_field(middle, kind, intensity)?;
            ensure!(
                world.can_see(target) == transparent,
                "{id} level {intensity} transparency"
            );
            ensure!(
                world.light_at(middle) == light.max(base.light_at(middle)),
                "{id} level {intensity} light"
            );
        }
    }
    println!(
        "Matched BN on {} forecast effects, {} garment warmth values and {} field intensities.",
        seen.len(),
        r.warmth.len(),
        r.fields.len() * 3
    );
    Ok(())
}

/// A BN overmap id may rotate onto a common mapgen key. Compare the
/// intersection with CRT's indexed maps, including locations with no match.
fn compare_access(data: &Catalog, maps: &MapLibrary, r: &Reference) -> Result<()> {
    use crt_core::overmap::Vertical;
    use std::collections::BTreeSet;
    let characters = crt_core::character::CharacterCatalog::load(Path::new("data/json"))?;
    let locations: BTreeSet<_> = characters.start_locations().collect();
    let indexed: BTreeSet<_> = maps.ids().chain(maps.additional_ids(data)).collect();
    let mut matches = 0;
    for (id, eligible) in &r.starting_maps {
        ensure!(
            locations.contains(id.as_str()),
            "unknown starting location {id}"
        );
        let expected: BTreeSet<_> = eligible
            .iter()
            .filter(|s| indexed.contains(s.as_str()))
            .cloned()
            .collect();
        let actual: BTreeSet<_> = characters.start_maps(id, data, maps).into_iter().collect();
        ensure!(
            actual == expected,
            "start {id}: BN {expected:?}, Rust {actual:?}"
        );
        matches += actual.len();
    }
    ensure!(
        matches > 0 && r.starting_maps.len() == 64,
        "incomplete BN starting locations"
    );
    let mut passages = 0;
    for tile in data.terrains() {
        let cell = crt_core::Cell {
            terrain: tile,
            furniture: None,
        };
        let directions = [Vertical::Up.available(cell), Vertical::Down.available(cell)];
        ensure!(
            r.vertical.get(&tile.id) == Some(&directions),
            "vertical access {}: BN {:?}, Rust {directions:?}",
            tile.id,
            r.vertical.get(&tile.id)
        );
        passages += usize::from(directions.contains(&true));
    }
    ensure!(
        passages > 0 && data.terrains().len() == r.vertical.len(),
        "incomplete BN vertical terrain"
    );
    println!("Matched BN on {} single-target starts ({matches} maps) and {} terrain transitions ({passages} climbable).",
        r.starting_maps.len(), r.vertical.len());
    Ok(())
}

/// Compare authored mission values and static targets. A conditional goal
/// holds a predicate in BN, so it cannot be read through the item_id slot.
fn compare_community(r: &Reference) -> Result<()> {
    use crt_core::community::{CommunityCatalog, Goal};
    let data = CommunityCatalog::load(Path::new("data/json"))?;
    ensure!(
        !r.missions.is_empty() && data.missions().len() == r.missions.len(),
        "unexpected mission count"
    );
    let mut goals = 0;
    for (id, rule) in data.missions() {
        let m = r
            .missions
            .get(id)
            .with_context(|| format!("missing BN mission {id}"))?;
        let [low, high] = rule
            .deadline_days
            .unwrap_or_default()
            .map(|days| u64::from(days) * 86400);
        ensure!(m["value"] == rule.value, "mission {id} value");
        ensure!(
            m["low"] == low && m["high"] == high,
            "mission {id} deadline"
        );
        ensure!(
            m["follow"] == rule.followup.as_deref().unwrap_or("MISSION_NULL"),
            "mission {id} follow-up"
        );
        ensure!(
            m["kills"].as_i64().context("mission kill count")?.max(0) == i64::from(rule.kills),
            "mission {id} kill count"
        );
        match &rule.goal {
            Goal::Item { item, count } if m["goal"] == "MGOAL_FIND_ITEM" => {
                ensure!(
                    m["item"] == item.as_str() && m["count"] == *count,
                    "mission {id} item goal"
                );
            }
            Goal::KillType(monster) => {
                ensure!(
                    m["goal"] == "MGOAL_KILL_MONSTER_TYPE" && m["monster"] == monster.as_str(),
                    "mission {id} monster goal"
                );
            }
            Goal::KillSpecies(species) => {
                ensure!(
                    m["goal"] == "MGOAL_KILL_MONSTER_SPEC" && m["species"] == species.as_str(),
                    "mission {id} species goal"
                );
            }
            Goal::ItemGroup { count, .. } => ensure!(
                m["goal"] == "MGOAL_FIND_ITEM_GROUP" && m["count"] == *count,
                "mission {id} item group"
            ),
            Goal::Visit(_) => ensure!(
                matches!(m["goal"].as_str(), Some("MGOAL_GO_TO" | "MGOAL_GO_TO_TYPE")),
                "mission {id} destination"
            ),
            Goal::Person { action, .. } => {
                use crt_core::community::PersonGoal;
                let expected = match action {
                    PersonGoal::Talk => "MGOAL_TALK_TO_NPC",
                    PersonGoal::Recruit => "MGOAL_RECRUIT_NPC",
                    PersonGoal::Eliminate => "MGOAL_ASSASSINATE",
                };
                ensure!(m["goal"] == expected, "mission {id} NPC objective");
            }
            Goal::Assignment(task) => {
                use crt_core::community::Objective;
                let expected = match &task.action {
                    Objective::Hunt { all: true, .. } => "MGOAL_KILL_MONSTERS",
                    Objective::Hunt { monster, .. } if monster == "mon_zombie_nemesis" => {
                        "MGOAL_KILL_NEMESIS"
                    }
                    Objective::Hunt { .. } => "MGOAL_KILL_MONSTER",
                    Objective::Rescue { .. } => "MGOAL_FIND_MONSTER",
                    Objective::Terminal { action, .. } if action == "download_software" => {
                        "MGOAL_FIND_ANY_ITEM"
                    }
                    Objective::Terminal { .. } => "MGOAL_COMPUTER_TOGGLE",
                    Objective::Dialogue { .. } => "MGOAL_CONDITION",
                    Objective::Eliminate { .. } => "MGOAL_ASSASSINATE",
                    Objective::Safety => "MGOAL_GO_TO",
                };
                ensure!(
                    m["goal"] == expected,
                    "mission {id} expected {expected}, got {}",
                    m["goal"]
                );
                if expected == "MGOAL_CONDITION" {
                    continue;
                }
            }
            Goal::NativeReport => anyhow::bail!("native report leaked into the source catalog"),
            Goal::Unsupported => {
                ensure!(m["goal"] == "MGOAL_NULL", "unhandled BN mission {id}");
                continue;
            }
            Goal::Item { .. }
            | Goal::Days(_)
            | Goal::Skill { .. }
            | Goal::All(_)
            | Goal::Any(_) => {
                ensure!(
                    m["goal"] == "MGOAL_CONDITION",
                    "mission {id} conditional goal"
                );
                continue;
            }
        }
        goals += 1;
    }
    compare_fields(
        "NPC shop",
        &r.npc_classes,
        data.classes().iter().map(|(id, class)| {
            (
                id,
                class.shop.clone().unwrap_or_else(|| "EMPTY_GROUP".into()),
            )
        }),
    )?;
    ensure!(r.npc_templates.len() == 3, "missing BN NPC samples");
    for (id, expected) in &r.npc_templates {
        let npc = data
            .templates()
            .get(id)
            .with_context(|| format!("unknown NPC {id}"))?;
        let fields = json!([
            npc.class,
            npc.chat,
            npc.faction,
            npc.hostile,
            npc.mission.iter().collect::<Vec<_>>()
        ]);
        compare_record("NPC template", id, fields, Some(expected))?;
    }
    println!(
        "Matched BN on {} missions ({goals} static targets), {} NPC classes and {} NPC templates.",
        r.missions.len(),
        r.npc_classes.len(),
        r.npc_templates.len()
    );
    Ok(())
}

/// Keep directional variants distinct. Ordered mounts are compared one by
/// one so a matching total cannot mask misplaced seats or a changed fuel id.
fn compare_vehicle_rules(data: &VehicleCatalog, r: &Reference) -> Result<()> {
    for (id, p) in data.parts() {
        let rule = json!({"item":p.item, "location":p.location, "durability":p.durability,
            "size_ml":p.size_ml, "power":p.power, "epower":p.epower, "consumption":p.consumption,
            "flags":p.flags});
        compare_record("vehicle part", id, rule, r.vehicle_parts.get(id))?;
    }
    ensure!(
        data.parts().len() == 823,
        "expected 823 vehicle parts in {BN_RELEASE}, got {}",
        data.parts().len()
    );
    let mut models = 0;
    let mut mounts = 0;
    for (id, model) in data.prototypes() {
        let expected = r
            .vehicle_mounts
            .get(id)
            .with_context(|| format!("missing BN vehicle {id}"))?;
        // The BN test runner always loads TEST_DATA/vehicles.jsonc, which
        // replaces these two ids from data/json/vehicles/test.json.
        if matches!(id.as_str(), "scooter_test" | "scooter_electric_test") {
            continue;
        }
        ensure!(
            model.parts.len() == expected.len(),
            "vehicle {id} mount count: BN {}, Rust {}",
            expected.len(),
            model.parts.len()
        );
        for (index, (m, bn)) in model.parts.iter().zip(expected).enumerate() {
            let actual = json!([
                m.part,
                m.offset[0],
                m.offset[1],
                m.fuel.as_deref().unwrap_or("null")
            ]);
            ensure!(
                bn == &actual,
                "vehicle {id} mount {index}: BN {bn}, Rust {actual}"
            );
        }
        mounts += expected.len();
        models += 1;
    }
    ensure!(
        models == 264 && mounts == 27567,
        "expected 264 comparable models and 27567 mounts in {BN_RELEASE}, got {models} and {mounts}"
    );
    println!(
        "Matched BN on {} vehicle parts and {mounts} ordered mounts across {models} models.",
        data.parts().len()
    );
    Ok(())
}

/// Compare inherited skills and individual cooldowns. BN hard-codes costs
/// for grab and shriek, so only the melee actor exports a move cost.
fn compare_tactics(data: &Catalog, r: &Reference) -> Result<()> {
    use crt_core::SpecialAttack;
    let mut attacks = 0;
    let mut growth = 0;
    let mut harvests = std::collections::BTreeSet::new();
    for d in data.monster_definitions() {
        let mut timing = json!({});
        for (kind, action) in &d.tactics.attacks {
            let key = match kind {
                SpecialAttack::Grab => "grab",
                SpecialAttack::Shriek => "shriek",
                SpecialAttack::Bite => "bite",
                SpecialAttack::Scratch => "scratch",
                _ => continue, // The v32 comparison intentionally covers only the original four.
            };
            timing[key] = match kind {
                SpecialAttack::Grab | SpecialAttack::Shriek => json!({"cooldown":action.cooldown}),
                _ => json!(action),
            };
            attacks += 1;
        }
        // BN's mtype constructor supplies "human" even for a robot that
        // breaks apart. CRT requires an explicit table to butcher a corpse.
        let harvest = d.life.harvest.as_deref().unwrap_or("human");
        let fields = json!({"bash":d.bashing_strength(),"grab":d.grab_strength(),"attacks":timing,
            "life":{"weight_mg":d.life.weight_mg,"harvest":harvest,"upgrade":d.life.upgrade}});
        compare_record("tactics", &d.id, fields, r.tactics.get(&d.id))?;
        growth += usize::from(d.life.upgrade.is_some());
        if let Some(id) = &d.life.harvest {
            harvests.insert(id);
        }
    }
    let mut entries = 0;
    for id in &harvests {
        let rows = data
            .harvest(id)
            .with_context(|| format!("missing harvest table {id}"))?;
        compare_record("harvest", id, json!(rows), r.harvest.get(*id))?;
        entries += rows.len();
    }
    ensure!(
        data.monster_definitions().len() == r.tactics.len()
            && attacks > 0
            && growth > 0
            && entries > 0,
        "incomplete monster tactics or harvest tables"
    );
    println!("Matched BN on {attacks} special attacks, {growth} growth rules and {entries} harvest entries across {} tables.",harvests.len());
    Ok(())
}

/// BN stores style techniques as a set. Compare static requirements for
/// all techniques and runtime multipliers for CRT's supported effects.
fn compare_martial(data: &Catalog, r: &Reference) -> Result<()> {
    for style in data.martial_styles() {
        let techniques = style
            .techniques
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        let fields = json!({"techniques":techniques,"arm_block":style.arm_block.unwrap_or(99),
            "leg_block":style.leg_block.unwrap_or(99),"allow_melee":style.allow_melee,
            "weapons":style.weapons,"strictly_melee":style.strictly_melee,
            "weapon_category":style.weapon_category,"autolearn_melee":style.autolearn_melee});
        compare_record("martial art", &style.id, fields, r.styles.get(&style.id))?;
    }
    let mut supported = 0;
    for t in data.techniques() {
        let mut fields = json!(t);
        let mut bn = r
            .techniques
            .get(&t.id)
            .with_context(|| format!("missing BN technique {}", t.id))?
            .clone();
        let object = fields.as_object_mut().context("invalid technique")?;
        object.remove("id");
        object.remove("supported");
        if t.supported {
            supported += 1;
        } else {
            // In particular, a bonus scaled by the attacker's attributes
            // is not a fixed damage percentage in the Rust catalog.
            for key in ["cost_percent", "damage_percent"] {
                object.remove(key);
                bn.as_object_mut()
                    .context("invalid BN technique")?
                    .remove(key);
            }
        }
        compare_record("technique", &t.id, fields, Some(&bn))?;
    }
    ensure!(
        data.martial_styles().len() > 0 && supported > 0,
        "missing martial arts"
    );
    println!(
        "Matched BN on {} martial arts and {} techniques ({supported} sets of multipliers).",
        data.martial_styles().len(),
        data.techniques().len()
    );
    Ok(())
}

/// Convert the thirteen fractional modifiers to the same millionths as
/// BN. Its loader turns nonempty legacy threshold lists into tier one.
fn compare_mutations(data: &Catalog, r: &Reference) -> Result<()> {
    let mut modifiers = 0;
    for m in data.mutations() {
        let mut fields = json!(m);
        let object = fields.as_object_mut().context("invalid mutation")?;
        object.remove("id");
        object.remove("threshreq");
        object.insert(
            "threshold_tier".into(),
            json!(u8::from(!m.threshreq.is_empty())),
        );
        for value in object.values_mut().filter(|v| v.is_f64()) {
            *value =
                json!((value.as_f64().context("invalid modifier")? * 1_000_000.).round() as i64);
            modifiers += 1;
        }
        compare_record("mutation", &m.id, fields, r.mutations.get(&m.id))?;
    }
    ensure!(
        modifiers > 0 && modifiers == 13 * data.mutations().len(),
        "incomplete mutation modifiers"
    );
    println!(
        "Matched BN on {} mutations with {modifiers} modifiers.",
        data.mutations().len()
    );
    Ok(())
}

/// Compare both resistance columns at each supported intensity. Symptom
/// entries with six zero fields are omitted in both tables.
fn compare_effects(data: &Catalog, r: &Reference) -> Result<(usize, usize)> {
    ensure!(
        r.survivor_modifiers.len() == data.modifier_rules().len()
            && r.survivor_symptoms.len() == r.survivor_modifiers.len()
            && !r.survivor_modifiers.is_empty(),
        "different survivor effect table"
    );
    let mut count = 0;
    let mut symptoms = 0;
    for (id, rule) in data.modifier_rules() {
        let rows = r
            .survivor_modifiers
            .get(id)
            .with_context(|| format!("missing BN effect {id}"))?;
        let profiles = r
            .survivor_symptoms
            .get(id)
            .with_context(|| format!("missing BN symptom profiles for {id}"))?;
        ensure!(
            profiles.len() == rows.len() && rows.len() == 2 * usize::from(rule.max_intensity),
            "{id} maximum intensity changed"
        );
        for (i, &native) in rows.iter().enumerate() {
            let intensity = (i / 2 + 1) as u16;
            let reduced = i % 2 == 1;
            let actual = rule.values(intensity, reduced);
            ensure!(
                native == actual,
                "{id} intensity {intensity} reduced={reduced}: BN {native:?}, CRT {actual:?}"
            );
            count += actual.len();
            let profile = rule.symptom_profiles(intensity, reduced);
            ensure!(
                profiles[i] == profile,
                "{id} symptoms, intensity {intensity} reduced={reduced}: BN {:?}, CRT {profile:?}",
                profiles[i]
            );
            symptoms += profile.len() * 6;
        }
    }
    Ok((count, symptoms))
}

/// Body part maps in BN have no ordering constraint. Compare power and
/// storage in their native integer units and fractional effects in millionths.
fn compare_bionics(data: &Catalog, r: &Reference) -> Result<()> {
    for (id, slots) in &r.bionic_slots {
        ensure!(data.bionic_slots(id) == *slots, "bionic slots {id}");
    }
    let by_part = |rows: &[(String, u16)]| rows.iter().cloned().collect::<BTreeMap<_, _>>();
    for b in data.bionics() {
        let fields = json!({"flags":b.flags,"required_bionics":b.required_bionics,
            "occupied_bodyparts":by_part(&b.occupied_bodyparts),"bash_protec":by_part(&b.bash_protec),
            "cut_protec":by_part(&b.cut_protec),"bullet_protec":by_part(&b.bullet_protec),
            "capacity_j":b.capacity_j,"activation_j":b.activation_j,"upkeep_j":b.upkeep_j,"trigger_j":b.trigger_j,
            "lift_mg":b.lift_mg,"time":b.time,"light":b.light,"night_vision":b.night_vision,
            "speed_bonus":(b.speed_bonus*1_000_000.).round() as i64,
            "swim_bonus":(b.swim_bonus*1_000_000.).round() as i64,"storage_ml":b.storage_ml});
        compare_record("bionic", &b.id, fields, r.bionics.get(&b.id))?;
    }
    ensure!(
        data.bionics().len() > 0 && r.bionic_slots.len() == 12,
        "incomplete bionics"
    );
    println!(
        "Matched BN on {} bionics and {} body-part slot limits.",
        data.bionics().len(),
        r.bionic_slots.len()
    );
    Ok(())
}

/// Sample every attainable level with a fresh unencumbered caster. Random
/// damage uses a pair of bounds instead of consuming either engine's RNG.
fn compare_spells(data: &Catalog, r: &Reference) -> Result<()> {
    let mut samples = 0;
    for s in data.spells() {
        let bn = r
            .spells
            .get(&s.id)
            .with_context(|| format!("missing BN spell {}", s.id))?;
        let source = match bn["source"].as_str() {
            Some("HP" | "Fatigue") => {
                ensure!(
                    !s.supported() && s.source == crt_core::SpellEnergy::None,
                    "unsupported energy source {}",
                    s.id
                );
                bn["source"].clone()
            }
            _ => json!(s.source),
        };
        let mut levels = Vec::new();
        for level in 0..=s.level_cap {
            let mut sample = json!({"range":s.range(level),"cost":s.energy_cost(level),
                "moves":s.casting_time(level),"power":s.power(level)});
            if !s.flags.contains("RANDOM_AOE") {
                sample["radius"] = json!(s.radius(level));
            }
            compare_record(
                "spell level",
                &format!("{}@{level}", s.id),
                sample.clone(),
                bn["levels"].get(usize::from(level)),
            )?;
            levels.push(sample);
            samples += 1;
        }
        let raw = json!(s);
        let pierce = &raw["pierce"];
        let inc = (pierce["inc"].as_f64().context("invalid pierce increment")? * 1_000_000.).round()
            as i64;
        let fields = json!({"level_cap":s.level_cap,"source":source,"targets":s.targets,"flags":s.flags,
            "projectile":s.projectile,"scale_int":s.scale_int,"scale_str":s.scale_str,"scale_dex":s.scale_dex,
            "leg_threshold":s.leg_threshold,"arm_threshold":s.arm_threshold,
            "pierce":[pierce["base"],pierce["limit"],inc],"levels":levels});
        compare_record("spell", &s.id, fields, Some(bn))?;
    }
    ensure!(samples > 0, "missing spell definitions");
    println!(
        "Matched BN on {} spells across {samples} spell levels.",
        data.spells().len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let path = env::args_os()
        .nth(1)
        .context("run just crt-compare from the repository root")?;
    let reference: Reference = serde_json::from_slice(&fs::read(&path)?)
        .with_context(|| format!("invalid reference {path:?}"))?;
    compare_calendar(&reference.calendar)?;
    let (data, maps) = Catalog::load_with_maps(Path::new("data/json"))?;
    compare_layer(&reference.terrain, data.terrains(), "t_null")?;
    compare_layer(&reference.furniture, data.furnishings(), "f_null")?;
    compare_homestead(&data, &reference)?;
    compare_climate(&data, &reference)?;
    compare_access(&data, &maps, &reference)?;
    compare_community(&reference)?;
    // The capture predates vehicle decks and their reversible recipes.
    let wave = Some(Wave::of_release(BN_RELEASE).context("unknown BN reference release")?);
    compare_vehicle_rules(data.vehicle_catalog()?.of_wave(wave), &reference)?;
    compare_tactics(&data, &reference)?;
    compare_martial(&data, &reference)?;
    compare_mutations(&data, &reference)?;
    let (modifiers, symptoms) = compare_effects(&data, &reference)?;
    compare_bionics(&data, &reference)?;
    compare_spells(&data, &reference)?;
    compare_stats(&data, &reference)?;
    compare_food(&data, &reference.food)?;
    compare_training(&data, &reference.training)?;
    let creation = compare_creation(Path::new("data/json"), &reference)?;
    let workshop = data.recipe_catalog()?.of_wave(wave);
    let recipes = compare_recipes(&data, workshop, &reference.recipes)?;
    let dismantling = compare_disassembly(&data, workshop, &reference.disassembly)?;
    compare_monsters(&data, &reference)?;
    compare_item_definitions(&data, &reference.item_definitions)?;
    compare_survivor(&data, &reference.survivor)?;
    compare_movement(&data, &reference.movement)?;
    compare_injuries(&data, &reference.injuries)?;
    compare_combat(&data, &reference.combat)?;
    compare_ranged(&data, &reference.ranged)?;
    firearms::compare(&data, &reference.firearms)?;
    compare_item_access(&data, &reference.item_access)?;
    compare_carry(&data, &reference.carry)?;
    compare_containers(&data, &reference.containers)?;
    compare_batteries(&data, &reference.batteries)?;
    compare_weapon_damage(&data, &reference.weapon_damage)?;
    compare_hand_armor(&data, &reference.hand_armor)?;
    compare_burden(&data, &reference.burden)?;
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
        "Matched BN on {} terrain, {} furniture, {} zombie stats, {} monster fields and reactions, {} monster drop checks, {modifiers} timed effect modifiers, {symptoms} symptom fields, {} item stats, {} inherited item fields, {} survivor stats, {} movement stats, {} injury checks, {} typed combat checks, {} ranged checks, {} firearm checks, {} calendar readings, {} food and drink definitions, {} skill and focus checks, {creation} character checks, {recipes} recipe fields, {dismantling} disassembly fields, {} item access checks, {} carrying stats, {} container stats, {} battery stats, {} weapon damage checks, {} glove and shield checks, {} burden stats, {} hit weights, {} lines, {} steps, {squares} map squares and {spawns} item or monster placements.",
        reference.terrain.len(),
        reference.furniture.len(),
        reference.zombies.values().map(BTreeMap::len).sum::<usize>(),
        reference.monster_definitions.values().map(BTreeMap::len).sum::<usize>(),
        reference.monster_drops.len(),
        reference.items.len(),
        reference.item_definitions.len(),
        reference.survivor.len(),
        reference.movement.len(),
        reference.injuries.len(),
        reference.combat.len(),
        reference.ranged.len(),
        reference.firearms.len(),
        reference.calendar.len(),
        reference.food.len(),
        reference.training.len(),
        reference.item_access.len(),
        reference.carry.len(),
        reference.containers.len(),
        reference.batteries.len(),
        reference.weapon_damage.len(),
        reference.hand_armor.len(),
        reference.burden.len(),
        reference.hit_weights.len(),
        reference.lines.len(),
        reference.steps.len()
    );
    Ok(())
}
