//! Relay missions have a time budget. Mapgen encounters allow free exploration.

use anyhow::{ensure, Context, Result};
use crt_core::overmap::{Landscape, Overmap, Site, REGION_SIZE, SECTOR_SIZE};
use crt_core::{
    Action, Catalog, Cell, Direction, Item, ItemSource, MapLibrary, MapSpec, Outcome, Point,
    Survivor, WeaponWear, World, ZombieKind, MOVES_PER_TURN,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    map: MapSpec,
    start: Point,
    battery: Point,
    relay: Point,
    turn_limit: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Exploring,
    FindBattery,
    ReachRelay,
    Transmitted,
    TimedOut,
    Dead,
}

impl Phase {
    pub fn finished(self) -> bool {
        matches!(self, Self::Transmitted | Self::TimedOut | Self::Dead)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickupMode {
    #[default]
    Automatic,
    Manual,
    Dangerous,
}

impl PickupMode {
    pub fn configure(self, world: &mut World) {
        world.set_manual_pickup(self != Self::Automatic);
        world.set_dangerous_pickups(self == Self::Dangerous);
    }

    pub fn of(world: &World) -> Self {
        if world.dangerous_pickups() {
            Self::Dangerous
        } else if world.manual_pickup() {
            Self::Manual
        } else {
            Self::Automatic
        }
    }
}

/// Optional supplies on the square north of the starting position.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ShelterKit {
    #[default]
    Standard,
    Water,
    Armor,
}

#[derive(Clone)]
pub struct Valley {
    pub region: Overmap,
    pub solution: Vec<Action>,
    /// A pile that made the automatic walking route lethal through overburden.
    pub avoid_pickup: Option<Point>,
    /// Location of the survival cabin's extra equipment, even after it has been collected.
    pub cache: Option<Point>,
    /// Two copies from the BN catalog on the floor north of the starting square.
    pub shelter_item: Option<Item>,
    pub kit: ShelterKit,
}

#[derive(Clone)]
pub struct Encounter {
    pub id: String,
    pub seed: u64,
}

#[derive(Clone)]
pub struct Mission<'a> {
    pub world: World<'a>,
    pub valley: Option<Valley>,
    pub encounter: Option<Encounter>,
    pub survival: bool,
    pub battery: Point,
    pub relay: Point,
    pub limit: u64,
    pub phase: Phase,
    pub last: Option<(Outcome, u64)>,
}

impl<'a> Mission<'a> {
    pub fn new(catalog: &'a Catalog) -> Result<Self> {
        let scenario: Scenario = serde_json::from_str(include_str!("../data/relay.json"))
            .context("reading the relay scenario")?;
        let map = scenario
            .map
            .build(catalog)
            .context("building the relay map")?;
        let Scenario {
            start,
            battery,
            relay,
            turn_limit,
            ..
        } = scenario;
        ensure!(turn_limit > 0, "empty time budget");
        ensure!(
            battery != relay && start != battery && start != relay,
            "overlapping objectives"
        );
        for (name, pos) in [("battery", battery), ("relay", relay)] {
            ensure!(
                map.at(pos).and_then(Cell::move_cost).is_some(),
                "{name} is on an invalid tile"
            );
        }
        let mut world = World::new(map, start)?;
        world.place_item(battery, Item::Battery, 1)?;
        Ok(Self {
            world,
            valley: None,
            encounter: None,
            survival: false,
            battery,
            relay,
            limit: u64::from(turn_limit) * u64::from(MOVES_PER_TURN),
            phase: Phase::FindBattery,
            last: None,
        })
    }

    #[cfg(test)]
    pub fn valley(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Option<Survivor>,
        requested_item: Option<&str>,
        pickup: PickupMode,
    ) -> Result<Self> {
        Self::build_valley(
            catalog,
            seed,
            survivor,
            requested_item,
            pickup,
            ShelterKit::Standard,
            WeaponWear::Normal,
        )
    }

    /// Replace the optional northern pair. Standard starts and their ids stay unchanged.
    #[cfg(test)]
    pub fn water_kit(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Survivor,
        pickup: PickupMode,
    ) -> Result<Self> {
        Self::build_valley(
            catalog,
            seed,
            Some(survivor),
            None,
            pickup,
            ShelterKit::Water,
            WeaponWear::Normal,
        )
    }

    pub fn has_water_kit(&self) -> bool {
        self.valley
            .as_ref()
            .is_some_and(|valley| valley.kit == ShelterKit::Water)
    }

    pub fn has_armor_kit(&self) -> bool {
        self.valley
            .as_ref()
            .is_some_and(|valley| valley.kit == ShelterKit::Armor)
    }

    /// Test both legs on one copy. Door, monster and RNG state carry over to the second leg.
    pub(crate) fn build_valley(
        catalog: &'a Catalog,
        seed: u64,
        survivor: Option<Survivor>,
        requested_item: Option<&str>,
        pickup: PickupMode,
        kit: ShelterKit,
        weapon_wear: WeaponWear,
    ) -> Result<Self> {
        ensure!(
            kit == ShelterKit::Standard || (survivor.is_some() && requested_item.is_none()),
            "a shelter kit requires survival without a separate shelter item"
        );
        let region = Overmap::new(seed);
        let start = region.landmark(Site::Shelter).context("no shelter")?;
        let battery = region.landmark(Site::Depot).context("no depot")?;
        let relay = region.landmark(Site::Tower).context("no tower")?;
        let mut world = World::new(region.generate(catalog)?, start)?;
        world.place_item(battery, Item::Battery, 1)?;
        let survival = survivor.is_some();
        ensure!(
            survival || requested_item.is_none(),
            "shelter supplies require survival"
        );
        let (cache, shelter_item) = if let Some(player) = survivor {
            world.set_survivor(player)?;
            world.set_charger(start)?;
            world.set_weapon_wear(weapon_wear);
            let cache = populate(&region, &mut world, catalog)?;
            let extra = stock_shelter(&mut world, catalog, requested_item, kit)?;
            (Some(cache), extra)
        } else {
            (None, None)
        };
        pickup.configure(&mut world);
        let mut trial = world.clone();
        let mut solution = Vec::new();
        if survival {
            if world.manual_pickup() {
                // Both squares are reachable from the start. With no bag the first
                // usable weapon and jacket go directly into their equipment slots.
                for item in [Item::Bat, Item::Jacket] {
                    collect(&mut trial, &mut solution, item)?;
                }
            } else {
                use Direction::{East, West};
                for action in [
                    Action::Step(West),
                    Action::ToggleGear(Item::Bat),
                    Action::Step(East),
                    Action::Step(East),
                    Action::ToggleGear(Item::Jacket),
                    Action::Step(West),
                ] {
                    trial.apply(action);
                    solution.push(action);
                }
            }
            ensure!(
                trial.player() == start && trial.bat_equipped() && trial.jacket_equipped(),
                "could not collect shelter gear on seed {seed}"
            );
        }
        // Keep a winning route and its checkpoint time budget unchanged. If
        // auto-pickup of the optional northern pair killed the survivor, retry
        // from the same initial state with that square excluded from A*.
        let setup = solution.len();
        let mut avoid_pickup = None;
        if !walk_to_relay(&mut trial, &mut solution, battery, relay, seed, None)? {
            ensure!(
                !world.manual_pickup()
                    && (shelter_item.is_some_and(|kind| trial.count(kind) > 0)
                        || (kit == ShelterKit::Armor
                            && trial
                                .inventory()
                                .any(|(i, _)| matches!(i, Item::Dynamic(_)))))
                    && trial.load().speed() < MOVES_PER_TURN,
                "lethal route on seed {seed}"
            );
            avoid_pickup = start.neighbor(Direction::North);
            trial = world.clone();
            solution.truncate(setup);
            for &action in &solution {
                trial.apply(action);
            }
            ensure!(
                walk_to_relay(
                    &mut trial,
                    &mut solution,
                    battery,
                    relay,
                    seed,
                    avoid_pickup
                )?,
                "lethal route on seed {seed}"
            );
        }
        ensure!(
            trial.count(Item::Battery) == 1,
            "route missed the battery on seed {seed}"
        );
        // Allow 40% for navigation and round up to a whole game second.
        let rate = u64::from(MOVES_PER_TURN);
        let limit = (trial.elapsed_moves() * 7).div_ceil(5 * rate) * rate;
        Ok(Self {
            world,
            battery,
            relay,
            limit,
            encounter: None,
            valley: Some(Valley {
                region,
                solution,
                avoid_pickup,
                cache,
                shelter_item,
                kit,
            }),
            survival,
            phase: Phase::FindBattery,
            last: None,
        })
    }

    /// Explore a single populated sector. The initial position and every
    /// drop are generated again from the same map and seed on reload.
    pub fn build_encounter(
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        seed: u64,
        survivor: Survivor,
        pickup: PickupMode,
        weapon_wear: WeaponWear,
    ) -> Result<Self> {
        let generated = maps.build_populated(data, id, seed)?;
        let mut world = World::from_encounter(generated, seed)
            .with_context(|| format!("starting encounter {id} on seed {seed}"))?;
        world.set_survivor(survivor)?;
        world.set_weapon_wear(weapon_wear);
        pickup.configure(&mut world);
        Ok(Self {
            encounter: Some(Encounter {
                id: id.to_owned(),
                seed,
            }),
            valley: None,
            survival: true,
            battery: world.player(),
            relay: world.player(),
            limit: 0,
            phase: Phase::Exploring,
            last: None,
            world,
        })
    }

    pub fn seed(&self) -> Option<u64> {
        self.encounter
            .as_ref()
            .map(|e| e.seed)
            .or_else(|| self.valley.as_ref().map(|v| v.region.seed()))
    }

    /// Built-in gear already has its own inventory rows and key bindings.
    pub fn extra_item(&self) -> Option<Item> {
        self.valley
            .as_ref()?
            .shelter_item
            .filter(|i| matches!(i, Item::Dynamic(_)))
    }

    pub fn target(&self) -> Option<Point> {
        match self.phase {
            Phase::FindBattery => Some(self.battery),
            Phase::ReachRelay => Some(self.relay),
            Phase::Exploring | Phase::Transmitted | Phase::TimedOut | Phase::Dead => None,
        }
    }

    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.world.elapsed_moves())
    }

    pub fn apply(&mut self, action: Action) {
        if self.phase.finished() {
            return;
        }
        let before = self.world.elapsed_moves();
        let outcome = self.world.apply(action);
        let now = self.world.elapsed_moves();
        self.last = Some((outcome, now - before));
        if self.encounter.is_some() {
            if self.world.hp() == 0 {
                self.phase = Phase::Dead;
            }
            return;
        }
        if let (Action::Drop { position, .. }, Outcome::Dropped(Item::Battery)) = (action, outcome)
        {
            self.battery = position;
            self.phase = Phase::FindBattery;
        }
        let player = self.world.player();
        // A transmission that finishes on the last move still counts.
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        } else if now <= self.limit && player == self.relay && self.world.consume(Item::Battery) {
            self.phase = Phase::Transmitted;
        } else if now >= self.limit {
            self.phase = Phase::TimedOut;
        } else if self.world.count(Item::Battery) > 0 {
            self.phase = Phase::ReachRelay;
        }
    }
}

/// A lethal encounter can merit a detour. Structural routing errors must
/// still fail immediately, including a disagreement with the time estimate.
fn walk_to_relay(
    trial: &mut World,
    solution: &mut Vec<Action>,
    battery: Point,
    relay: Point,
    seed: u64,
    avoid: Option<Point>,
) -> Result<bool> {
    for target in [battery, relay] {
        let route = trial
            .walking_route_avoiding(target, avoid)
            .with_context(|| format!("seed {seed} has no route to {target:?}"))?;
        let mut expected = trial.elapsed_moves() + route.moves;
        for (index, &step) in route.steps.iter().enumerate() {
            // A strike replaces this step. Retry the original direction once the way clears.
            loop {
                // A hit can change stamina and therefore the cost of the next swing.
                let swing = trial.load().elapsed(trial.attack_cost());
                let outcome = trial.apply(Action::Step(step));
                if trial.hp() == 0 {
                    return Ok(false);
                }
                ensure!(outcome != Outcome::Blocked, "blocked route on seed {seed}");
                solution.push(Action::Step(step));
                if !matches!(outcome, Outcome::Hit | Outcome::Killed) {
                    break;
                }
                expected += u64::from(swing);
                // Losing a weapon can end an overburden penalty. Price the
                // unwalked steps from the new load, including this blocked step.
                if trial
                    .last_weapon_wear()
                    .is_some_and(|event| event.destroyed)
                {
                    let mut rest = trial.navigation_copy();
                    for &step in &route.steps[index..] {
                        rest.apply(Action::Step(step));
                    }
                    expected = rest.elapsed_moves();
                }
            }
        }
        ensure!(
            trial.player() == target && trial.elapsed_moves() == expected,
            "route mismatch on seed {seed}"
        );
        if target == battery && trial.manual_pickup() {
            collect(trial, solution, Item::Battery)?;
        }
    }
    Ok(true)
}

/// Use the same transfer and equipment checks as live input, including time and retaliation.
fn collect(world: &mut World, solution: &mut Vec<Action>, kind: Item) -> Result<()> {
    let id = world
        .instances()
        .find(|it| it.kind == kind && it.position.is_some_and(|p| world.can_access_items(p)))
        .with_context(|| format!("no accessible {}", world.item_id(kind)))?
        .id;
    let action = Action::Pickup(id);
    let outcome = world.apply(action);
    ensure!(
        outcome == Outcome::PickedUp(kind),
        "cannot pick up {} ({outcome:?})",
        world.item_id(kind)
    );
    solution.push(action);
    if kind != Item::Battery && !world.instance(id).is_some_and(|it| it.equipped) {
        let equip = Action::ToggleInstance(id);
        world.apply(equip);
        solution.push(equip);
    }
    Ok(())
}

/// A partial mission catalog can omit the default pair. An explicit choice
/// must resolve, and the mission battery must remain unique to the depot.
fn stock_shelter(
    world: &mut World,
    catalog: &Catalog,
    requested: Option<&str>,
    kit: ShelterKit,
) -> Result<Option<Item>> {
    let square = world
        .player()
        .neighbor(Direction::North)
        .context("missing shelter floor")?;
    if kit == ShelterKit::Armor {
        for id in [
            "gloves_leather",
            "shield_wooden",
            "gauntlet_fencing",
            "steel_plate",
            "greatclub_wood",
        ] {
            let kind = catalog
                .item_kind(id)
                .with_context(|| format!("missing armor kit item {id}"))?;
            let usable = match id {
                "gloves_leather" | "gauntlet_fencing" => {
                    catalog.armor_stats(kind).is_some_and(|a| a.is_gloves())
                }
                "shield_wooden" => catalog.armor_stats(kind).is_some_and(|a| a.is_shield()),
                _ => catalog.weapon_stats(kind).is_some(),
            };
            ensure!(usable, "unusable armor kit item {id}");
            world.place_item(square, kind, 1)?;
        }
        return Ok(None);
    }
    if kit == ShelterKit::Water {
        let water = catalog
            .item_kind("water_clean")
            .context("missing water_clean")?;
        let bottle = world.place_single_by_id(square, "bottle_plastic")?;
        let bag = world.place_single_by_id(square, "bag_iv")?;
        ensure!(
            world.remaining_charges(bag, water) >= 2,
            "bag_iv must hold two charges of water_clean"
        );
        world
            .place_liquid(bottle, water, 2)
            .context("filling bottle_plastic with water_clean")?;
        return Ok(None);
    }
    let item = if let Some(id) = requested {
        catalog
            .item_kind(id)
            .with_context(|| format!("unknown shelter item {id:?}"))?
    } else if let Some(default) = catalog.item_kind("bat_metal_bolted") {
        default
    } else {
        return Ok(None);
    };
    ensure!(
        item != Item::Battery,
        "the mission battery must stay at the depot"
    );
    let units = if item == Item::Bandage {
        catalog.bandage().context("missing bandages")?.charges
    } else {
        1
    };
    for _ in 0..2 {
        world.place_item(square, item, units)?;
    }
    Ok(Some(item))
}

/// Each building has a guard just outside its main door. A zombie occupies one lane of
/// each bridge. Row-major spawn order also fixes the order of simultaneous enemy actions.
fn populate(region: &Overmap, world: &mut World, catalog: &Catalog) -> Result<Point> {
    let bandage = catalog
        .bandage()
        .context("survival requires the BN bandages definition")?;
    world.seed_combat(region.seed());
    // Both sides of the shelter's center row are clear in all four orientations.
    for (direction, gear) in [
        (Direction::West, Item::WEAPONS.as_slice()),
        (Direction::East, Item::ARMORS.as_slice()),
    ] {
        let mut pos = world.player();
        for &item in gear {
            pos = pos.neighbor(direction).context("missing shelter floor")?;
            world.place_item(pos, item, 1)?;
        }
    }
    let mut cabins = Vec::new();
    for y in 0..REGION_SIZE {
        for x in 0..REGION_SIZE {
            let sector = Point { x, y };
            let landscape = region
                .sector(sector)
                .context("missing valley sector")?
                .landscape;
            if let Some(square) = region.supply_square(sector) {
                world.place_item(square, Item::Bandage, bandage.charges)?;
                if landscape == Landscape::Building(Site::Cabin) {
                    cabins.push(square);
                }
            }
            let (position, kind) = match landscape {
                Landscape::Building(site) => {
                    let kind = if site == Site::Tower {
                        ZombieKind::Tough
                    } else {
                        ZombieKind::Basic
                    };
                    (region.doorstep(sector).context("missing doorstep")?, kind)
                }
                Landscape::Bridge => (
                    Point {
                        x: x * SECTOR_SIZE + SECTOR_SIZE / 2,
                        y: y * SECTOR_SIZE + SECTOR_SIZE / 2,
                    },
                    ZombieKind::Decayed,
                ),
                _ => continue,
            };
            world.spawn_enemy(position, kind)?;
        }
    }
    // Use Manhattan distance from the start and break ties in sector order.
    let start = world.player();
    let cache = cabins
        .into_iter()
        .min_by_key(|p| start.x.abs_diff(p.x) + start.y.abs_diff(p.y))
        .context("no cabin supplies")?;
    let gear: ItemSource = serde_json::from_str(include_str!("../data/cabin_loot.json"))
        .context("reading the cabin equipment distribution")?;
    // A fresh stream keeps the draw independent of both terrain and combat.
    let loot = gear.generate(catalog, region.seed() ^ 0x6361_6269_6e73_0001)?;
    let [(id, count @ 1)] = loot.as_slice() else {
        anyhow::bail!("expected one spare piece of cabin equipment");
    };
    world.place_item_by_id(cache, id, *count)?;
    Ok(cache)
}
