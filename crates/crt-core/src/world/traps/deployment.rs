//! BN place_trap_actor. Listing a tool never probes hidden traps. Only a
//! confirmed attempt makes contact, before the item or setup time is spent.
mod save;
pub(super) use save::Installation;

use super::{index, Area, Map, Point, Trap, World};
use crate::{
    crafting::RecipeCatalog, fingerprint::Fingerprint, world::senses::square, Direction, Outcome,
    TrapSetup, TrapTool, UseDenial,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrapBlock {
    Unsupported,
    LuaRequired,
    Underwater,
    Underfoot,
    Surface,
    Supports,
    Terrain,
    Occupied,
    NoRoom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TrapChoice<'a> {
    pub instance: u64,
    pub item: &'a str,
    pub trap: &'a str,
    pub buried: bool,
    pub center: Option<Point>,
    pub moves: u32,
    pub elapsed: u32,
    pub practice: u32,
    pub blocked: Option<TrapBlock>,
}

/// The inner trap's radius sets the installed footprint. Only the selected
/// tile and BN's smaller outer-check radius have surface requirements.
#[derive(Clone, Copy)]
struct Layout<'a> {
    center: Point,
    inner: &'a Trap,
    outer: Option<&'a Trap>,
}

impl<'a> Layout<'a> {
    fn at(
        map: &Map<'a>,
        origin: Point,
        target: Point,
        tool: &TrapTool,
        setup: &TrapSetup,
    ) -> Option<Self> {
        let inner = map.catalog().trap(&setup.trap)?;
        let outer = tool
            .outer_layer_trap
            .as_deref()
            .and_then(|id| map.catalog().trap(id));
        let mut center = target;
        if inner.trap_radius > 0 {
            let direction = Direction::ALL
                .into_iter()
                .find(|&d| origin.neighbor(d) == Some(target))?;
            let distance = u16::from(inner.trap_radius) + u16::from(outer?.trap_radius);
            for _ in 0..distance {
                center = center.neighbor(direction)?;
            }
        }
        let r = u16::from(inner.trap_radius);
        (center.x >= r
            && center.y >= r
            && center.x.checked_add(r)? < map.width()
            && center.y.checked_add(r)? < map.height())
        .then_some(Self {
            center,
            inner,
            outer,
        })
    }

    fn cells(self, map: &Map<'a>) -> impl Iterator<Item = (Point, &'a Trap)> {
        square(map, self.center, u16::from(self.inner.trap_radius)).map(move |p| {
            (
                p,
                if p == self.center {
                    self.inner
                } else {
                    self.outer.expect("validated outer trap")
                },
            )
        })
    }
}

impl<'a> World<'a> {
    /// Keep deployment rules out of old checkpoint hashes and their commands.
    pub fn enable_trap_deployment(&mut self, recipes: &RecipeCatalog) -> Result<()> {
        ensure!(
            self.traps_enabled()
                && !self.trap_deployment_enabled()
                && self.elapsed_moves == 0
                && self.hp > 0,
            "deployment requires a new trap campaign"
        );
        let mut hash = Fingerprint::new();
        hash.record(&("place_trap", self.trap_rules_hash()))?;
        let data = self.map.catalog();
        let mut shovels = BTreeSet::new();
        for (item, def) in data.item_entries() {
            let id = def.id.as_str();
            if recipes.quality(id, "DIG").is_some_and(|level| level >= 3) {
                shovels.insert(item);
                hash.record(&("DIG", id))?;
            }
            if let Some(tool) = &def.trap_tool {
                hash.record(&(id, tool))?;
            }
        }
        for terrain in data.terrains().filter(|d| d.diggable) {
            hash.record(&terrain.id)?;
        }
        let state = self.traps.as_mut().expect("enabled");
        state.rules = hash.finish();
        state.shovels = Some(shovels.into());
        Ok(())
    }

    pub fn trap_deployment_enabled(&self) -> bool {
        self.traps.as_ref().is_some_and(|s| s.shovels.is_some())
    }

    fn setup_surface(&self, p: Point) -> bool {
        let Some(cost) = self.map.at(p).and_then(|cell| cell.move_cost()) else {
            return false;
        };
        // A trap would stay in the air when an upper deck leaves.
        self.vehicle_at(p).map_or(cost == 2, |v| {
            !v.is_upper_deck() && self.vehicle_aisle(v, p)
        })
    }

    fn supports_wire(&self, p: Point) -> bool {
        let solid = |d| {
            p.neighbor(d)
                .is_some_and(|at| self.map.at(at).is_some() && !self.setup_surface(at))
        };
        (0..4).any(|i| solid(Direction::ALL[i]) && solid(Direction::ALL[i + 4]))
    }

    fn setup_block(&self, target: Point, tool: &TrapTool, layout: Layout<'_>) -> Option<TrapBlock> {
        use TrapBlock::*;
        if self.trap_effects_enabled()
            && layout.inner.action == "lua"
            && self.scripted_trap(layout.inner)
            && !self.trap_scripts_enabled()
        {
            return Some(LuaRequired);
        }
        if !self.trap_removable(layout.inner) {
            return Some(Unsupported);
        }
        if !tool.allow_underwater && self.oxygen().is_some() {
            return Some(Underwater);
        }
        let radius = layout.outer.map_or(0, |outer| u16::from(outer.trap_radius));
        for p in std::iter::once(target).chain(square(&self.map, layout.center, radius)) {
            if p == self.player && !tool.allow_under_player {
                return Some(Underfoot);
            }
            if !self.setup_surface(p) {
                return Some(Surface);
            }
            if tool.needs_solid_neighbor && !self.supports_wire(p) {
                return Some(Supports);
            }
            if let Some(id) = &tool.needs_neighbor_terrain {
                if !square(&self.map, p, 1)
                    .any(|at| self.map.at(at).is_some_and(|c| c.terrain.id == *id))
                {
                    return Some(Terrain);
                }
            }
        }
        layout
            .cells(&self.map)
            .any(|(at, _)| self.known_trap(at).is_some())
            .then_some(Occupied)
    }

    /// What the use menu says of a carried trap before it asks for a square.
    /// None: CRT cannot set this item as a trap.
    pub(in crate::world) fn trap_listing(&self, id: u64) -> Option<Option<UseDenial>> {
        let it = self
            .instance(id)
            .filter(|_| self.trap_deployment_enabled())?;
        if it.equipped && self.weapon_instance() != Some(id) {
            return None;
        }
        let def = self.item_definition(it.kind)?;
        let tool = def.trap_tool.as_ref()?;
        let trap = self.map.catalog().trap(&tool.surface.trap)?;
        if def.count_by_charges
            || tool.surface.moves == 0
            || self.conjured_seconds(id).is_some()
            || !self.trap_removable(trap)
        {
            return None;
        }
        Some(if !tool.allow_underwater && self.oxygen().is_some() {
            Some(UseDenial::Underwater)
        } else {
            self.is_riding().then_some(UseDenial::Mounted)
        })
    }

    /// One row per physical tool, immediately followed by its buried variant
    /// when the survivor has a DIG 3 tool and the target has a digging result.
    pub fn trap_choices(&self, target: Point) -> Vec<TrapChoice<'a>> {
        let Some(shovels) = self.traps.as_ref().and_then(|s| s.shovels.as_ref()) else {
            return vec![];
        };
        let Some(cell) = self.map.at(target) else {
            return vec![];
        };
        if self.hp == 0
            || self
                .player
                .x
                .abs_diff(target.x)
                .max(self.player.y.abs_diff(target.y))
                > 1
        {
            return vec![];
        }
        let data = self.map.catalog();
        let bury =
            cell.terrain.diggable && self.inventory().any(|(kind, _)| shovels.contains(&kind));
        let mut rows = vec![];
        for item in self.instances().filter(|i| {
            i.position.is_none() && (!i.equipped || self.weapon_instance() == Some(i.id))
        }) {
            let Some(def) = data.definition_for_item(item.kind) else {
                continue;
            };
            let Some(tool) = &def.trap_tool else { continue };
            for (buried, setup) in std::iter::once((false, &tool.surface))
                .chain(tool.bury.iter().filter(|_| bury).map(|data| (true, data)))
            {
                let layout = Layout::at(&self.map, self.player, target, tool, setup);
                let blocked = if def.count_by_charges
                    || self.conjured_seconds(item.id).is_some()
                    || setup.moves == 0
                    || data.trap(&setup.trap).is_none()
                {
                    Some(TrapBlock::Unsupported)
                } else {
                    layout.map_or(Some(TrapBlock::NoRoom), |l| {
                        self.setup_block(target, tool, l)
                    })
                };
                rows.push(TrapChoice {
                    instance: item.id,
                    item: &def.id,
                    trap: &setup.trap,
                    buried,
                    center: layout.map(|l| l.center),
                    moves: setup.moves,
                    elapsed: self.elapsed_cost(setup.moves),
                    practice: setup.practice,
                    blocked,
                });
            }
        }
        rows
    }

    /// Return the actual center on success. A hidden trigger interrupts the
    /// attempt and keeps the selected physical item, even in a batch.
    pub fn deploy_trap(&mut self, target: Point, id: u64, buried: bool) -> Result<Option<Point>> {
        let row = self
            .trap_choices(target)
            .into_iter()
            .find(|r| r.instance == id && r.buried == buried)
            .context("no available trap tool")?;
        ensure!(row.blocked.is_none(), "cannot place trap here");
        let entry = Installation {
            instance: id,
            item: row.item.to_owned(),
            buried,
            origin: self.player,
            center: row.center.context("missing trap center")?,
            started: self.elapsed_moves,
            elapsed: row.elapsed,
        };
        let layout = entry.layout(&self.map).context("invalid trap footprint")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        next.running = false;
        let area = self.trap_area().context("missing trap floor")?;
        let touched = std::iter::once(target)
            .chain(std::iter::once(layout.center))
            .chain(layout.cells(&self.map).map(|(p, _)| p));
        for at in touched {
            if let Some(other) = area.active(&self.map, at) {
                ensure!(
                    self.trap_active(other)
                        && (!other.always_invisible || super::temple::from_temple(other)),
                    "cannot place trap here"
                );
                next.trigger_trap(at, other, None, false, self.elapsed_moves);
                ensure!(next.trap_event().is_some(), "cannot place trap here");
                let delay = next.trap_delay();
                if delay > 0 {
                    next.advance_clock(Outcome::Waited, 0, self.elapsed_cost(delay), self.load());
                } else {
                    next.settle_residents();
                }
                next.prune_lost_conjurations();
                *self = next;
                return Ok(None);
            }
        }
        next.consume_trap_tool(id);
        let area = next.trap_area_mut();
        area.retire_spent(&self.map);
        for (at, trap) in layout.cells(&self.map) {
            let key = index(&self.map, at);
            if let Ok(i) = area.removed.binary_search(&key) {
                area.removed.remove(i);
            }
            if let Ok(i) = area.replaced.binary_search_by_key(&key, |r| r.0) {
                area.replaced.remove(i);
            }
            area.placed.insert(key, trap.id.clone());
            area.remember(key, trap);
        }
        area.installed.push(entry);
        next.practice("traps", row.practice, 10);
        next.advance_clock(Outcome::Waited, 0, row.elapsed, self.load());
        *self = next;
        Ok(Some(layout.center))
    }
}
