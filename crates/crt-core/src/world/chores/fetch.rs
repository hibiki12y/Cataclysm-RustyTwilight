//! ACT_FETCH_REQUIRED: which thing to bring next for a requirement, and the
//! act of bringing it. It has no job of its own. The multi activities call
//! it, walk with `approach`, pay [`World::haul_moves`] and ask again.
// The callers are the packages of the multi activities.
#![cfg_attr(not(test), allow(dead_code))]

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    crafting::{RecipeCatalog, Requirements},
    world::{
        items::{has_flag, Spot},
        work::{Words, Worker},
        World,
    },
    Direction, ItemInstance, Outcome, Point,
};

/// A task that needs things.
pub(in crate::world) struct Errand<'r> {
    pub worker: Worker,
    pub needs: &'r Requirements,
    /// Where the worker will stand when he does the work.
    pub stand: Point,
    pub bring: Bring,
}

/// Carry the thing, or lay it on this square.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Bring {
    Hand,
    Beside(Point),
}

#[derive(Debug)]
pub(in crate::world) enum Supply {
    /// Nothing to fetch.
    Ready,
    Fetch(Haul),
    /// What is missing, for one message.
    Missing(Words),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Haul {
    pub item: u64,
    pub count: u16,
    pub from: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Point>,
}

/// One alternative of one group.
struct Alternative {
    id: String,
    quality: Option<i16>,
    tool: bool,
    count: i64,
}

impl World<'_> {
    fn units(&self, item: ItemInstance) -> i64 {
        i64::from(self.pack_charges_for(item).unwrap_or(1))
    }

    fn charge_of(&self, id: u64) -> i64 {
        self.tool_charges(id)
            .or_else(|| self.battery(id).map(|b| b.charges))
            .map_or(0, i64::from)
    }

    fn ground_at(&self, at: Point) -> Vec<ItemInstance> {
        self.instances()
            .filter(|it| it.position == Some(at) && self.foreign_item(it.id).is_none())
            .collect()
    }

    fn held_by(&self, worker: Worker) -> Vec<u64> {
        match worker {
            Worker::Survivor => self
                .instances()
                .filter(|it| it.position.is_none())
                .map(|it| it.id)
                .collect(),
            Worker::Resident(id) => self
                .npc(id)
                .and_then(|npc| npc.gear.as_ref())
                .map_or_else(Vec::new, |gear| gear.ids().collect()),
        }
    }

    /// Squares of the near ring around the stand, row by row.
    fn near_squares(&self, stand: Point) -> Vec<Point> {
        let mut squares: Vec<Point> = Direction::ALL
            .into_iter()
            .filter_map(|d| stand.neighbor(d))
            .chain([stand])
            .filter(|&p| self.map().at(p).is_some() && self.map().faction_owner(p).is_none())
            .collect();
        squares.sort_by_key(|p| (p.y, p.x));
        squares
    }

    /// Squares whose top zone is a loot zone, nearest to the worker first.
    fn supply_squares(&self, worker: Worker) -> Vec<Point> {
        let (Some(at), Some(origin)) = (
            self.place_of(worker),
            self.zone_square(Point { x: 0, y: 0 }),
        ) else {
            return Vec::new();
        };
        let reach = i32::try_from(super::rules::RANGE).unwrap_or(i32::MAX);
        let max_x = i32::from(self.map().width()).saturating_sub(1);
        let max_y = i32::from(self.map().height()).saturating_sub(1);
        let min_gx = origin.at[0].saturating_add(i32::from(at.x).saturating_sub(reach));
        let max_gx = origin.at[0].saturating_add(i32::from(at.x).saturating_add(reach).min(max_x));
        let min_gy = origin.at[1].saturating_add(i32::from(at.y).saturating_sub(reach));
        let max_gy = origin.at[1].saturating_add(i32::from(at.y).saturating_add(reach).min(max_y));
        let mut seen = std::collections::BTreeSet::new();
        for zone in self.loot_zones() {
            if !zone.enabled()
                || zone.map() != origin.map.as_deref()
                || !zone.kinds().any(|k| k.starts_with("LOOT"))
            {
                continue;
            }
            let [low, high] = zone.corners();
            if origin.at[2] < low[2] || origin.at[2] > high[2] {
                continue;
            }
            let x0 = low[0].max(min_gx).max(origin.at[0]);
            let x1 = high[0].min(max_gx);
            let y0 = low[1].max(min_gy).max(origin.at[1]);
            let y1 = high[1].min(max_gy);
            for gy in y0..=y1 {
                for gx in x0..=x1 {
                    if !zone.covers([gx, gy, origin.at[2]], true) {
                        continue;
                    }
                    let (Ok(x), Ok(y)) = (
                        u16::try_from(gx - origin.at[0]),
                        u16::try_from(gy - origin.at[1]),
                    ) else {
                        continue;
                    };
                    seen.insert((y, x));
                }
            }
        }
        let mut squares: Vec<Point> = seen
            .into_iter()
            .map(|(y, x)| Point { x, y })
            .filter(|&p| self.map().at(p).is_some() && self.map().faction_owner(p).is_none())
            .filter(|&p| {
                self.zone_square(p).is_some_and(|square| {
                    self.loot_zone_at(&square)
                        .is_some_and(|zone| zone.kind().starts_with("LOOT"))
                        && !(worker != Worker::Survivor
                            && self
                                .loot_zone_of("NO_NPC_PICKUP", &square)
                                .is_some_and(|zone| zone.enabled()))
                })
            })
            .collect();
        squares.sort_by_key(|&p| (self.distance_to(at, p), p.y, p.x));
        squares
    }

    fn ignored(&self, p: Point) -> bool {
        self.zone_square(p)
            .is_some_and(|s| self.has_loot_zone("LOOT_IGNORE", &s, crate::world::YOUR_FOLLOWERS))
    }

    /// Whether an item on a square could be picked up by hand.
    fn may_take(&self, worker: Worker, at: Point, item: ItemInstance) -> bool {
        let Some(cell) = self.map().at(at) else {
            return false;
        };
        let (mg, ml) = self.spare(worker);
        let (weight, volume) = self.dimensions(item);
        !self.ignored(at)
            && !self.harmful_field(at)
            && !has_flag(cell, "NOITEM")
            && !has_flag(cell, "SEALED")
            && !self.item_definition(item.kind).is_some_and(|d| d.liquid)
            && weight <= mg
            && volume <= ml
    }

    fn possible(&self, errand: &Errand<'_>, recipes: &RecipeCatalog, have: &[u64]) -> bool {
        self.met_by(recipes, errand.needs, have).unwrap_or(false)
    }

    /// What the worker has, and for a delivery also what lies near.
    fn at_hand(&self, errand: &Errand<'_>) -> Vec<u64> {
        let mut ids = self.held_by(errand.worker);
        if matches!(errand.bring, Bring::Beside(_)) {
            for p in self.near_squares(errand.stand) {
                ids.extend(self.ground_at(p).into_iter().map(|it| it.id));
                ids.extend(self.hold_at(p).into_iter().flat_map(|h| h.items));
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn alternatives(needs: &Requirements) -> Vec<Vec<Alternative>> {
        let part = |tool: bool, group: &Vec<crate::crafting::Component>| {
            group
                .iter()
                .map(|c| Alternative {
                    id: c.id.clone(),
                    quality: None,
                    tool,
                    count: i64::from(c.count),
                })
                .collect()
        };
        needs
            .components
            .iter()
            .map(|g| part(false, g))
            .chain(needs.tools.iter().map(|g| part(true, g)))
            .chain(needs.qualities.iter().map(|g| {
                g.iter()
                    .map(|q| Alternative {
                        id: q.id.clone(),
                        quality: Some(q.level),
                        tool: false,
                        count: i64::from(q.amount),
                    })
                    .collect()
            }))
            .collect()
    }

    fn fits_alternative(&self, recipes: &RecipeCatalog, a: &Alternative, id: &str) -> bool {
        match a.quality {
            Some(level) => recipes.quality(id, &a.id).is_some_and(|v| v >= level),
            None => a.id == id,
        }
    }

    /// The squares that BN's `requirements_map` picks, with the item type.
    /// Only the last square that completes a sum is listed, as in BN.
    fn wanted(&self, errand: &Errand<'_>, recipes: &RecipeCatalog) -> Vec<(Point, String, i64)> {
        let mut groups = Self::alternatives(errand.needs);
        let delivery = matches!(errand.bring, Bring::Beside(_));
        let near = self.near_squares(errand.stand);
        let mut squares = self.supply_squares(errand.worker);
        if delivery {
            let extra: Vec<Point> = near
                .iter()
                .copied()
                .filter(|p| !squares.contains(p))
                .collect();
            squares.extend(extra);
            if let Some(at) = self.place_of(errand.worker) {
                squares.sort_by_key(|&p| (self.distance_to(at, p), p.y, p.x));
            }
        }
        let mut noted: Vec<(Point, String, i64)> = Vec::new();
        for square in squares {
            let is_near = delivery && near.contains(&square);
            let mut here: Vec<(String, i64)> = Vec::new();
            for item in self.ground_at(square) {
                let id = self.item_id(item.kind).to_owned();
                let units = self.units(item);
                let mut amount = None;
                for a in groups.iter_mut().flatten() {
                    if !self.fits_alternative(recipes, a, &id) {
                        continue;
                    }
                    if is_near {
                        a.count -= units;
                    }
                    let held = if a.tool && a.count > 0 {
                        let charge = self.charge_of(item.id);
                        (charge >= a.count).then_some(charge)
                    } else {
                        Some(units)
                    };
                    amount = amount.or(held);
                }
                if let Some(amount) = amount {
                    match here.iter_mut().find(|(other, _)| *other == id) {
                        Some((_, total)) => *total += amount,
                        None => here.push((id, amount)),
                    }
                }
            }
            if !is_near {
                noted.extend(here.into_iter().map(|(id, n)| (square, id, n)));
            }
        }
        let mut list = Vec::new();
        for group in &groups {
            for a in group {
                if a.quality.is_some() {
                    if a.count <= 0 {
                        break;
                    }
                    if let Some((p, id, _)) = noted
                        .iter()
                        .find(|(_, id, _)| self.fits_alternative(recipes, a, id))
                    {
                        list.push((*p, id.clone(), 1));
                        break;
                    }
                    continue;
                }
                if a.tool && a.count < -1 || !a.tool && a.count <= 0 {
                    break;
                }
                let need = if a.tool { a.count.max(1) } else { a.count };
                let mut sum = 0;
                let mut done = false;
                for (p, id, n) in &noted {
                    if *id != a.id {
                        continue;
                    }
                    sum += n;
                    if sum >= need {
                        list.push((*p, id.clone(), need.min(*n)));
                        done = *n >= need;
                        break;
                    }
                }
                if done {
                    break;
                }
            }
        }
        list
    }

    /// Names the first group that the stock cannot meet by itself.
    fn missing(&self, errand: &Errand<'_>, stock: &[u64]) -> Words {
        let needs = errand.needs;
        let alone = |components, tools, qualities| Requirements {
            components,
            tools,
            qualities,
        };
        let single = needs
            .components
            .iter()
            .map(|g| alone(vec![g.clone()], Vec::new(), Vec::new()))
            .chain(
                needs
                    .tools
                    .iter()
                    .map(|g| alone(Vec::new(), vec![g.clone()], Vec::new())),
            )
            .chain(
                needs
                    .qualities
                    .iter()
                    .map(|g| alone(Vec::new(), Vec::new(), vec![g.clone()])),
            );
        let recipes = self.map().catalog().recipe_catalog().ok();
        let unmet = recipes.and_then(|recipes| {
            single
                .zip(Self::alternatives(needs))
                .find(|(one, _)| !self.met_by(recipes, one, stock).unwrap_or(false))
                .map(|(_, group)| group)
        });
        // Each group alone can be met when they only compete for one thing.
        let first = unmet
            .or_else(|| Self::alternatives(needs).into_iter().next())
            .and_then(|g| g.into_iter().next());
        let (name, count) = first.map_or_else(
            || (String::new(), 1),
            |a| {
                let name = self
                    .map()
                    .catalog()
                    .item_definition(&a.id)
                    .map_or(a.id.clone(), |d| d.name.clone());
                (name, a.count.unsigned_abs().max(1))
            },
        );
        super::told(
            self,
            errand.worker,
            Words::new(
                format!("모자란 것: {name} {count}개"),
                format!("Missing: {count} x {name}"),
            ),
        )
    }

    /// What to fetch next for a task.
    pub(in crate::world) fn supply(&self, errand: &Errand<'_>) -> Supply {
        let Ok(recipes) = self.map().catalog().recipe_catalog() else {
            return Supply::Missing(self.missing(errand, &[]));
        };
        if self.possible(errand, recipes, &self.at_hand(errand)) {
            return Supply::Ready;
        }
        let mut stock = self.at_hand(errand);
        for p in self.supply_squares(errand.worker) {
            for item in self.ground_at(p) {
                if errand.bring != Bring::Hand || self.may_take(errand.worker, p, item) {
                    stock.push(item.id);
                }
            }
            if errand.bring != Bring::Hand {
                stock.extend(self.hold_at(p).into_iter().flat_map(|h| h.items));
            }
        }
        stock.sort_unstable();
        stock.dedup();
        if !self.possible(errand, recipes, &stock) {
            return Supply::Missing(self.missing(errand, &stock));
        }
        let Some(at) = self.place_of(errand.worker) else {
            return Supply::Missing(self.missing(errand, &stock));
        };
        let list = self.wanted(errand, recipes);
        let mut squares: Vec<Point> = list.iter().map(|(p, _, _)| *p).collect();
        squares.retain(|&p| !self.harmful_field(p));
        squares.sort_by_key(|&p| (self.distance_to(at, p), p.y, p.x));
        squares.dedup();
        for square in squares {
            if self.stand_for(errand.worker, square).is_none() {
                continue;
            }
            // BN serves the first entry of the list for this square and type.
            let listed = |id: &str| {
                list.iter()
                    .find(|(p, other, _)| *p == square && other == id)
                    .map(|&(_, _, amount)| amount)
            };
            let cargo = self
                .hold_at(square)
                .into_iter()
                .flat_map(|h| h.items)
                .filter(|_| errand.bring != Bring::Hand)
                .filter_map(|id| self.cargo_item(id));
            for item in cargo.chain(self.ground_at(square)) {
                let id = self.item_id(item.kind);
                let Some(amount) = listed(id) else {
                    continue;
                };
                if errand.bring == Bring::Hand && !self.may_take(errand.worker, square, item) {
                    continue;
                }
                let have = self.units(item);
                let count = match errand.bring {
                    Bring::Beside(_) if self.pack_charges_for(item).is_some() => amount.min(have),
                    _ => 1,
                };
                return Supply::Fetch(Haul {
                    item: item.id,
                    count: u16::try_from(count).unwrap_or(u16::MAX),
                    from: square,
                    to: match errand.bring {
                        Bring::Hand => None,
                        Bring::Beside(to) => Some(to),
                    },
                });
            }
        }
        Supply::Missing(self.missing(errand, &stock))
    }

    /// The moves of a haul. Nothing for one by hand. BN splits first, so the
    /// volume is that of the charges left behind, if any.
    pub(in crate::world) fn haul_moves(&self, haul: &Haul) -> u32 {
        let Some(to) = haul.to else {
            return 0;
        };
        let Some(item) = self
            .instance(haul.item)
            .or_else(|| self.cargo_item(haul.item))
        else {
            return 0;
        };
        let volume = if item.position.is_some() {
            self.dimensions(item).1
        } else {
            self.cargo_size(item.id).unwrap_or(0)
        };
        let have = self.units(item);
        let left = have - i64::from(haul.count);
        let volume = if left > 0 {
            volume * u64::try_from(left).unwrap_or(0) / u64::try_from(have.max(1)).unwrap_or(1)
        } else {
            volume
        };
        self.carry_cost(volume, haul.from, to)
    }

    /// Bring what a haul names, after checking it again. None if the item is
    /// gone or cannot be taken now.
    pub(in crate::world) fn bring(&mut self, worker: Worker, haul: &Haul) -> Result<Option<u64>> {
        ensure!(haul.count > 0, "nothing to bring");
        let ground = self
            .instance(haul.item)
            .filter(|it| it.position == Some(haul.from) && self.foreign_item(it.id).is_none());
        let held = self
            .hold_at(haul.from)
            .filter(|h| h.items.contains(&haul.item));
        let Some(item) = ground.or_else(|| held.as_ref().and(self.cargo_item(haul.item))) else {
            return Ok(None);
        };
        let have = self.units(item);
        let count = i64::from(haul.count).min(have);
        let mark = self.mark_of(worker);
        match haul.to {
            Some(to) => {
                // BN asks the drop square again before it moves anything.
                if !self
                    .map()
                    .at(to)
                    .is_some_and(|c| !has_flag(c, "NOITEM") && !has_flag(c, "SEALED"))
                {
                    return Ok(None);
                }
                let spot = match (&held, ground) {
                    (_, Some(_)) => Spot::Ground(haul.from),
                    (Some(h), None) => Spot::Cargo {
                        vehicle: h.vehicle,
                        part: h.part,
                    },
                    (None, None) => return Ok(None),
                };
                let id = match spot {
                    _ if count >= have => haul.item,
                    Spot::Ground(_) => self.divide_ground_pack(haul.item, u16::try_from(count)?)?,
                    Spot::Cargo { vehicle, part } => {
                        self.divide_cargo_pack(haul.item, u16::try_from(count)?, vehicle, part)?
                    }
                };
                // Before the move, so that packs with other marks do not join.
                self.set_mark(id, Some(mark));
                self.relocate(id, spot, to)
            }
            None => {
                if ground.is_none() || !self.may_take(worker, haul.from, item) {
                    return Ok(None);
                }
                // Asked of the whole stack, before a split or a mark.
                if worker == Worker::Survivor
                    && !matches!(self.pickup_preview(haul.item), Outcome::PickedUp(_))
                {
                    // Without this test a full bag would wield or wear it.
                    return Ok(None);
                }
                let id = if have > 1 && self.pack_charges_for(item).is_some() {
                    self.divide_ground_pack(haul.item, 1)?
                } else {
                    haul.item
                };
                self.set_mark(id, Some(mark));
                match worker {
                    Worker::Survivor => {
                        let taken = self.pickup(id);
                        ensure!(matches!(taken, Outcome::PickedUp(_)), "pickup refused");
                    }
                    Worker::Resident(npc) => {
                        self.npc(npc).context("no such resident")?;
                        self.shelve(id);
                        self.keep_fetched(npc, id);
                    }
                }
                Ok(Some(id))
            }
        }
    }

    /// The square where materials go: the first of the stand and its
    /// neighbours that takes items, that the worker sees and that is no work
    /// square.
    pub(in crate::world) fn drop_spot(
        &self,
        worker: Worker,
        stand: Point,
        busy: &[Point],
    ) -> Option<Point> {
        let visible = |p: Point| match worker {
            Worker::Survivor => self.can_see(p),
            Worker::Resident(_) => self.place_of(worker).is_some_and(|at| self.sees(at, p)),
        };
        std::iter::once(stand)
            .chain(Direction::ALL.into_iter().filter_map(|d| stand.neighbor(d)))
            .find(|&p| {
                !busy.contains(&p)
                    && self.map().faction_owner(p).is_none()
                    && visible(p)
                    && self
                        .map()
                        .at(p)
                        .is_some_and(|c| !has_flag(c, "NOITEM") && !has_flag(c, "SEALED"))
            })
    }
}
