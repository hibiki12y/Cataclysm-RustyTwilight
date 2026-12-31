//! Plumbing that the survivor works on: connections between overmap tiles
//! (BN `iuse::modify_fluid_grid_connections`), the liquid of a plumbed tank
//! (BN `iexamine::keg`), and the one store that pouring, sprinklers, fixtures
//! and machines share.

use anyhow::{anyhow, ensure, Context, Result};

use super::{point, FluidOmt, World};
use crate::{
    crafting::Requirements,
    gates,
    world::settlement::GridJoin,
    world::work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Tool, Words, Worker},
    Point,
};

const TOOLKIT: &str = "plumber_toolkit";
const HOSE: &str = "hose";
const LINK_REQUIREMENT: &str = "add_fluid_grid_connection";
/// BN `10_seconds` of pouring into a plumbed tank.
const POUR_MOVES: u32 = 1_000;
/// The liquids that a sprinkler head can spray, in the order it takes them.
const SPRAY: [&str; 3] = ["water_clean", "water", "acid"];

/// BN `six_cardinal_directions`, with their names.
const DIRECTIONS: [((i32, i32, i32), &str, &str); 6] = [
    ((0, -1, 0), "북쪽", "north"),
    ((1, 0, 0), "동쪽", "east"),
    ((0, 1, 0), "남쪽", "south"),
    ((-1, 0, 0), "서쪽", "west"),
    ((0, 0, 1), "위", "up"),
    ((0, 0, -1), "아래", "down"),
];

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

fn liquid_name(id: &str) -> Words {
    match id {
        "water" => words("물", "water"),
        "water_clean" => words("깨끗한 물", "clean water"),
        "acid" => words("강산", "acid"),
        _ => words(id, id),
    }
}

/// One side of a connection as the menu and the work see it.
struct Link {
    from: FluidOmt,
    to: FluidOmt,
    connected: bool,
    /// The tiles of the two networks that a new connection joins, and zero
    /// for one inside a network. BN multiplies the price with it.
    units: u16,
    sizes: [u16; 2],
    name: Words,
}

impl World<'_> {
    /// Whether the fluid network store is the one store of all plumbed tanks.
    pub fn pooled_fluids(&self) -> bool {
        self.in_wave(gates::W_FLUID_NETWORK) && self.settlement.is_some()
    }

    /// A save from before the one store holds liquid in the sprinkler tanks.
    pub(in crate::world) fn pool_sprinkler_tanks(&mut self) {
        if !self.pooled_fluids() {
            return;
        }
        let mut moved = Vec::new();
        let zones: Vec<String> = self.visited_zones().map(str::to_owned).collect();
        for zone in zones {
            let Some(map) = self.zone_map(&zone) else {
                continue;
            };
            let Some(site) = self.settlement.as_ref().and_then(|s| s.zones.get(&zone)) else {
                continue;
            };
            let held: Vec<_> = site
                .tanks
                .iter()
                .map(|(&key, tank)| {
                    let omt = super::network::omt_at(map, point(map, key));
                    (omt, tank.id.clone(), tank.amount)
                })
                .collect();
            if held.is_empty() {
                continue;
            }
            moved.extend(held);
            if let Some(site) = self
                .settlement
                .as_mut()
                .and_then(|s| s.zones.get_mut(&zone))
            {
                site.tanks.clear();
            }
        }
        for (omt, id, amount) in moved {
            self.fluid_take_over(omt, &id, u32::from(amount));
        }
    }

    pub(in crate::world) fn tank_in_reach(&self, p: Point) -> bool {
        self.work_square(p)
            .ok()
            .and_then(|cell| cell.furniture)
            .is_some_and(|f| f.site.tank_ml.is_some())
    }

    /// The tank in reach with its liquid and the charges that its network
    /// holds of it. A tank without an assignment shows the first liquid.
    pub(super) fn plumbed_tank(&self, p: Point) -> Option<(&str, u16)> {
        if !self.tank_in_reach(p) {
            return None;
        }
        let omt = self.fluid_omt_of(p);
        let liquid = self.fluid_assigned_tank_liquid(p).or_else(|| {
            self.fluid_storage_stats_at(omt)
                .stored_by_type
                .keys()
                .find_map(|id| Some(self.map.catalog().item_definition(id)?.id.as_str()))
        });
        let Some(liquid) = liquid else {
            return Some(("", 0));
        };
        let (held, _) = self.fluid_charges_and_room(omt, liquid);
        Some((liquid, u16::try_from(held).unwrap_or(u16::MAX)))
    }

    /// The charges of the carried vessel that the tank takes now.
    pub(super) fn plumbed_transfer(&self, p: Point, id: u64) -> u16 {
        if !self.tank_in_reach(p) {
            return 0;
        }
        let Some(liquid) = self.contents(id) else {
            return 0;
        };
        let kind = self.item_id(liquid.kind);
        if !self
            .instance(id)
            .is_some_and(|it| it.position.is_none() && self.conjured_seconds(id).is_none())
            || self
                .fluid_assigned_tank_liquid(p)
                .is_some_and(|held| held != kind)
        {
            return 0;
        }
        let (_, room) = self.fluid_charges_and_room(self.fluid_omt_of(p), kind);
        u16::try_from(room).unwrap_or(u16::MAX).min(liquid.charges)
    }

    /// BN pouring into a plumbed tank: the tank takes the liquid for its own
    /// and the network stores it.
    pub(super) fn pour_into_network(&mut self, p: Point, id: u64, n: u16) -> Result<()> {
        let kind = self.contents(id).context("no such vessel")?.kind;
        let kind = self.item_id(kind).to_owned();
        let mut next = self.clone();
        next.remove_liquid_portions(id, n);
        next.fluid_assign_tank_liquid(p, &kind)?;
        next.fluid_add_liquid_charges(next.fluid_omt_of(p), &kind, u32::from(n))?;
        next.work(self.elapsed_cost(POUR_MOVES))?;
        *self = next;
        Ok(())
    }

    /// Whether clean and regular water would mix in the tank's network, which
    /// spoils the clean water.
    pub fn pour_would_contaminate(&self, p: Point, id: u64) -> bool {
        self.pooled_fluids()
            && self.contents(id).is_some_and(|liquid| {
                self.fluid_would_contaminate(self.fluid_omt_of(p), self.item_id(liquid.kind))
            })
    }

    /// The liquid and charges that a sprinkler head at `p` can draw.
    pub(super) fn network_spray(&self, p: Point) -> Option<(&str, u16)> {
        let omt = self.fluid_omt_of(p);
        SPRAY.into_iter().find_map(|id| {
            let (held, _) = self.fluid_charges_and_room(omt, id);
            (held > 0).then(|| (id, u16::try_from(held).unwrap_or(u16::MAX)))
        })
    }

    #[cfg(feature = "lua")]
    pub(super) fn drain_network_spray(&mut self, p: Point, n: u16) {
        let Some(id) = self.network_spray(p).map(|(id, _)| id.to_owned()) else {
            return;
        };
        let drained = self.fluid_drain_liquid_charges(self.fluid_omt_of(p), &id, u32::from(n));
        debug_assert_eq!(drained.ok(), Some(u32::from(n)));
    }

    /// The neighbour of the survivor's tile in one of the six directions.
    fn plumbing_link(&self, direction: usize) -> Option<Link> {
        let &((dx, dy, dz), ko, en) = DIRECTIONS.get(direction)?;
        if !self.pooled_fluids() {
            return None;
        }
        let from = self.fluid_omt_of(self.player);
        let to = (from.0 + dx, from.1 + dy, from.2 + dz);
        if !(-10..=10).contains(&to.2) {
            return None;
        }
        let connected = self.fluid_connected(from, to);
        let lhs = self.fluid_grid_at(from);
        let sizes = [lhs.len(), self.fluid_grid_at(to).len()]
            .map(|tiles| u16::try_from(tiles).unwrap_or(u16::MAX));
        let units = if connected || lhs.contains(&to) {
            0
        } else {
            sizes[0].saturating_add(sizes[1])
        };
        Some(Link {
            from,
            to,
            connected,
            units,
            sizes,
            name: words(ko, en),
        })
    }

    /// What the toolkit shows about the neighbour in one direction.
    pub(in crate::world::settlement) fn pipe_plan(&self, way: usize) -> Option<GridJoin> {
        self.plumbing_link(way).map(|link| GridJoin {
            connected: link.connected,
            sizes: link.sizes,
            units: link.units,
        })
    }

    /// BN `iuse::modify_fluid_grid_connections`.
    pub(in crate::world::settlement) fn toggle_pipe(&mut self, way: usize) -> Result<()> {
        ensure!(self.carries(TOOLKIT), "carry a plumber's toolkit");
        let mut next = self.clone();
        next.change_plumbing(way)?;
        next.work(self.elapsed_cost(crate::MOVES_PER_TURN))?;
        *self = next;
        Ok(())
    }

    fn link_requirements(&self) -> Result<&Requirements> {
        self.map
            .catalog()
            .recipe_catalog()?
            .requirements(LINK_REQUIREMENT)
            .context("no plumbing requirement")
    }

    fn carries(&self, id: &str) -> bool {
        self.map
            .catalog()
            .item_kind(id)
            .is_some_and(|kind| self.count(kind) > 0)
    }

    /// Connect or disconnect one neighbouring tile and pay for it.
    fn change_plumbing(&mut self, direction: usize) -> Result<()> {
        let link = self
            .plumbing_link(direction)
            .context("no tile in that direction")?;
        if link.connected {
            return self.fluid_remove_connection(link.from, link.to);
        }
        if link.units > 0 {
            let needs = self.link_requirements()?.clone();
            let recipes = self.map.catalog().recipe_catalog()?;
            self.consume_requirements(recipes, &needs, link.units)?;
        }
        self.fluid_add_connection(link.from, link.to)
    }
}

fn direction(order: &Order) -> Result<usize, Words> {
    order
        .pick
        .parse()
        .map_err(|_| words("그쪽에는 연결할 수 없습니다.", "Nothing that way."))
}

fn link_choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if worker != Worker::Survivor || *target != Target::Here || !world.carries(TOOLKIT) {
        return Vec::new();
    }
    (0..DIRECTIONS.len())
        .filter_map(|i| {
            let link = world.plumbing_link(i)?;
            let (ko, en) = (&link.name.ko, &link.name.en);
            let label = if link.connected {
                words(&format!("{ko}: 해제"), &format!("{en}: remove"))
            } else if link.units == 0 {
                words(&format!("{ko}: 연결"), &format!("{en}: add"))
            } else {
                let (pipes, hoses) = (u32::from(link.units) * 2, link.units);
                words(
                    &format!("{ko}: 관{pipes} 호스{hoses}"),
                    &format!("{en}: {pipes} pipe {hoses} hose"),
                )
            };
            Some(Choice {
                pick: i.to_string(),
                label: Some(label),
                ..Choice::default()
            })
        })
        .collect()
}

fn link_plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let link = world
        .plumbing_link(direction(order)?)
        .ok_or_else(|| words("그쪽에는 연결할 수 없습니다.", "Nothing that way."))?;
    let paid = link.connected
        || link.units == 0
        || world.link_requirements().is_ok_and(|needs| {
            world
                .map
                .catalog()
                .recipe_catalog()
                .is_ok_and(|r| world.check_requirements(r, needs, link.units).is_ok())
        });
    if !paid {
        return Err(words(
            "파이프, 호스, 용접 도구, 보안경이 필요합니다.",
            "You need pipes, hoses, a welder and goggles.",
        ));
    }
    Ok(Plan {
        moves: 100,
        ..Plan::default()
    })
}

pub(in crate::world) const LINK: Job = Job {
    id: "fluid_link",
    wave: gates::W_FLUID_NETWORK,
    name: ("배관", "Plumbing"),
    tools: &[Tool::Item(TOOLKIT)],
    interruption: Interruption::Restart,
    choices: link_choices,
    plan: link_plan,
    finish: |world, work| {
        let direction = direction(&work.order).map_err(|e| anyhow!(e.en))?;
        world.change_plumbing(direction)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

/// The plumbed tank that the survivor can work on.
fn at_tank(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    match (worker, target) {
        (Worker::Survivor, &Target::Square(at))
            if world.pooled_fluids() && world.tank_in_reach(at) && world.carries(TOOLKIT) =>
        {
            Some(at)
        }
        _ => None,
    }
}

fn tank_square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(words("탱크가 닿지 않습니다.", "No tank within reach.")),
    }
}

pub(in crate::world) const ASSIGN: Job = Job {
    id: "tank_assign",
    wave: gates::W_FLUID_NETWORK,
    name: ("탱크 액체 지정", "Assign tank"),
    tools: &[Tool::Item(TOOLKIT)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_tank(world, worker, target) {
        Some(at) if world.fluid_assigned_tank_liquid(at).is_none() => world
            .fluid_storage_stats_at(world.fluid_omt_of(at))
            .stored_by_type
            .into_keys()
            .map(|id| Choice {
                label: Some(liquid_name(&id)),
                pick: id,
                ..Choice::default()
            })
            .collect(),
        _ => Vec::new(),
    },
    plan: |world, _| {
        if !world.carries(HOSE) {
            return Err(words("호스가 필요합니다.", "You need a hose."));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = tank_square(&work.order).map_err(|e| anyhow!(e.en))?;
        let hose = world.map.catalog().item_kind(HOSE).context("no hose")?;
        world.fluid_assign_tank_liquid(at, &work.order.pick)?;
        anyhow::ensure!(world.consume(hose), "no hose");
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const UNASSIGN: Job = Job {
    id: "tank_unassign",
    wave: gates::W_FLUID_NETWORK,
    name: ("탱크 설정 해제", "Unassign tank"),
    tools: &[Tool::Item(TOOLKIT)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_tank(world, worker, target) {
        Some(at) if world.fluid_assigned_tank_liquid(at).is_some() => vec![Choice::default()],
        _ => Vec::new(),
    },
    plan: |world, order| {
        if !world.fluid_tank_is_spare(tank_square(order)?) {
            return Err(words(
                "다른 탱크에 담을 수 없습니다.",
                "The other tanks cannot hold its liquid.",
            ));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = tank_square(&work.order).map_err(|e| anyhow!(e.en))?;
        let hose = world.map.catalog().item_kind(HOSE).context("no hose")?;
        world.fluid_unassign_tank_liquid(at)?;
        world.place_ground_stack(world.player, hose, 1)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};
