//! Building on an adjacent tile from a data-defined blueprint. The work spends
//! the same physical components and tool charges as crafting.

// Aircraft and vehicles with several decks call it.
#[allow(dead_code)]
pub(in crate::world) mod aloft;
mod bare;
mod deconstruct;
pub use deconstruct::{Piece, TakedownBlock, TakedownChange, TakedownFailure, Takedowned};
mod levels;
mod plans;
pub use levels::{StairKind, StairReport};
mod ramps;
pub(in crate::world) use ramps::has_ramp;
pub use ramps::{RampKind, RampReport};
mod special;
pub use special::{GraveReport, TrunkPlankReport};
mod support;

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};

use super::{Tile, World};
use crate::{
    crafting::{Consumption, RecipeCatalog},
    world::{gates, items::has_flag, items::ItemDrop},
    Cell, Construction, Point,
};

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub moves: u32,
    pub consumed: Consumption,
    pub completed: bool,
    /// Pieces and charges of by-products that were placed.
    pub leftovers: u32,
    /// What a completed take-apart job did. `None` for a building.
    pub takedown: Option<Takedowned>,
}

/// When in a job the conditions of BN are asked.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    Start,
    Resume,
    Finish,
}

impl<'a> World<'a> {
    pub(super) fn blueprint(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        stage: Stage,
    ) -> Result<(&'a Construction, Cell<'a>)> {
        self.blueprint_from(self.player, p, id, skills, stage)
    }

    pub(super) fn blueprint_from(
        &self,
        stand: Point,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        stage: Stage,
    ) -> Result<(&'a Construction, Cell<'a>)> {
        let mut cell = self.work_square_from(stand, p)?;
        ensure!(self.build_site(p).is_none(), "unfinished construction here");
        let plan = self
            .build_order_plan(id)
            .context("unsupported construction")?;
        ensure!(
            plan.skills
                .iter()
                .all(|(skill, &level)| skills.get(skill).copied().unwrap_or(0) >= level),
            "insufficient construction skills"
        );
        let gated = self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS);
        if gated {
            self.site_conditions(p, plan, cell, stage)?;
        } else {
            ensure!(
                plan.flags.iter().all(|flag| has_flag(cell, flag)),
                "terrain flags do not match"
            );
            ensure!(
                plan.pre_terrain
                    .as_ref()
                    .map_or(true, |t| t == &cell.terrain.id)
                    && plan.pre_furniture.as_deref() == cell.furniture.map(|f| f.id.as_str()),
                "wrong construction starting tile"
            );
            ensure!(
                !plan.check_empty || (has_flag(cell, "FLAT") && cell.move_cost().is_some()),
                "construction requires a flat surface"
            );
            ensure!(
                self.items_at(p).is_empty() && self.crop_at(p).is_none(),
                "site occupied"
            );
        }
        cell = self.built_cell(plan, cell)?;
        ensure!(
            gated || Tile::from(cell) != Tile::from(self.map.at(p).expect("site")),
            "already built"
        );
        Ok((plan, cell))
    }

    /// The tile that a finished `plan` leaves of `cell`.
    pub(super) fn built_cell(&self, plan: &Construction, mut cell: Cell<'a>) -> Result<Cell<'a>> {
        let data = self.map.catalog();
        if let Some(id) = &plan.post_terrain {
            cell.terrain = data.terrain(id).context("unknown construction terrain")?;
        }
        if let Some(id) = &plan.post_furniture {
            cell.furniture = if id == "f_null" {
                None
            } else {
                Some(
                    data.furniture(id)
                        .context("unknown construction furniture")?,
                )
            };
        }
        Ok(cell)
    }

    /// BN `can_construct` and `check_empty`. A resume asks only for the tile
    /// that the work needs, and so does the end, for BN asks nothing there.
    fn site_conditions(
        &self,
        p: Point,
        plan: &Construction,
        cell: Cell<'_>,
        stage: Stage,
    ) -> Result<()> {
        let start = stage == Stage::Start;
        ensure!(
            plan.pre_terrain
                .as_ref()
                .map_or(true, |t| t == &cell.terrain.id)
                && plan
                    .pre_furniture
                    .as_deref()
                    .map_or(true, |f| f == cell.furniture.map_or("f_null", |c| &c.id)),
            "wrong construction starting tile"
        );
        if start && plan.check_empty {
            self.check_empty_site(p, cell)?;
        }
        ensure!(self.crop_at(p).is_none(), "site occupied");
        if let Some(special) = plan.rules.special.filter(|_| start) {
            self.build_special_ready(p, special, cell)?;
        }
        if start {
            // BN reads the furniture alone where there is some.
            let flags = &cell.furniture.unwrap_or(cell.terrain).flags;
            if let Some(flag) = plan.rules.deny_flags.iter().find(|f| flags.contains(*f)) {
                ensure!(
                    !flag.starts_with("FLAMMABLE"),
                    "flammable construction site"
                );
                bail!("denied construction flag");
            }
            ensure!(
                plan.flags.iter().all(|f| flags.contains(f)),
                "terrain flags do not match"
            );
            ensure!(
                !plan.rules.needs_diggable || cell.terrain.diggable,
                "construction requires diggable ground"
            );
            ensure!(!plan.rules.malformed, "unsupported construction");
            self.map.catalog().byproducts(plan)?;
        }
        // Each layer on its own, as BN compares them.
        let furniture = cell.furniture.map_or("f_null", |f| f.id.as_str());
        ensure!(
            plan.post_terrain.as_deref() != Some(cell.terrain.id.as_str())
                && plan.post_furniture.as_deref() != Some(furniture),
            "already built"
        );
        Ok(())
    }

    pub(super) fn check_empty_site(&self, p: Point, cell: Cell<'_>) -> Result<()> {
        let open = cell.move_cost().is_some() || has_flag(cell, "LIQUID");
        ensure!(
            has_flag(cell, "FLAT") && cell.furniture.is_none() && open,
            "construction requires a flat surface"
        );
        ensure!(
            self.items_at(p).is_empty() && !self.corpses().any(|c| c.position == p),
            "site occupied"
        );
        ensure!(
            self.traps_on(p).next().is_none(),
            "trap on the construction site"
        );
        Ok(())
    }

    /// The stage of a build order for this square: the job that goes on there,
    /// or a new one.
    pub(super) fn build_stage(&self, p: Point, id: &str) -> Stage {
        let total = self
            .build_order_plan(id)
            .map(|plan| self.build_total(plan.duration_moves));
        match total {
            Some(total)
                if self.current_build().is_some() && self.building_time(p, id, total).is_ok() =>
            {
                Stage::Resume
            }
            _ => Stage::Start,
        }
    }

    /// BN `player_can_see_to_build` and the light test of a resumed job.
    pub(super) fn check_build_light(&self, plan: &Construction, stage: Stage) -> Result<()> {
        if !self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            return Ok(());
        }
        let dark = match stage {
            Stage::Start => plan.rules.dark_group,
            Stage::Resume => plan.rules.dark_craftable,
            Stage::Finish => true,
        };
        ensure!(
            dark || self.can_see_fine_details(),
            "too dark for construction"
        );
        Ok(())
    }

    /// BN `complete_construction`: the items leave the site, the tile changes
    /// and the by-products fall on the survivor's square. Returns how many
    /// pieces and charges were placed. BN spends other dice.
    pub(super) fn finish_with_leftovers(
        &mut self,
        p: Point,
        plan: &Construction,
        cell: Cell<'a>,
    ) -> Result<u32> {
        let mut rolls = self.settlement.as_ref().context("no settlement")?.rolls;
        let mut ends = Vec::new();
        if !plan.rules.keep_items {
            let spots = self.dump_spots(p);
            // BN draws the spot also for a site without items.
            if !spots.is_empty() {
                let spot = spots[rolls.below(spots.len() as u64) as usize];
                ends = self.shift_pile(p, spot);
                if self.shift_bodies(p, spot) {
                    ends.push(spot);
                }
            }
        }
        self.place_tile(p, plan, cell);
        let data = self.map.catalog();
        let mut leftovers = 0_u32;
        if let Some(source) = data.byproducts(plan)? {
            let pieces = source.starting_items(data, &mut rolls)?;
            let drops = self.place_overflowing(self.player, &pieces, true)?;
            for (piece, drop) in pieces.iter().zip(drops) {
                if let ItemDrop::Placed { at, .. } | ItemDrop::Merged { at, .. } = drop {
                    ends.push(at);
                    let stack = data
                        .item_definition(&piece.id)
                        .filter(|d| d.count_by_charges);
                    leftovers = leftovers.saturating_add(stack.map_or(1, |d| {
                        piece.charges.unwrap_or(u32::from(d.default_charges.max(1)))
                    }));
                }
            }
        }
        self.settlement.as_mut().context("no settlement")?.rolls = rolls;
        ends.sort_unstable_by_key(|at| (at.y, at.x));
        ends.dedup();
        for at in ends {
            if self.map.at(at).is_some_and(|c| !self.map.supported(c)) {
                self.drop_through(at);
            }
        }
        // Light and sight follow the new tile and what now lies around it.
        self.refresh_senses();
        self.award_construction_xp(plan);
        Ok(leftovers)
    }

    /// The neighbours that BN can put the items of a finished site on, in its
    /// order. A hole is one of them, and so is the survivor's square.
    fn dump_spots(&self, p: Point) -> Vec<Point> {
        let around = |n: u16| n.saturating_sub(1)..=n.saturating_add(1);
        around(p.y)
            .flat_map(|y| around(p.x).map(move |x| Point { x, y }))
            .filter(|&at| at != p)
            .filter(|&at| {
                self.map
                    .resident(at)
                    .is_some_and(|c| !has_flag(c, "NOITEM") && !has_flag(c, "SEALED"))
            })
            .collect()
    }

    pub fn construction_preview(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        if let Some(plan) = self.takedown_plan(id) {
            return self.takedown_preview(p, plan, skills, recipes);
        }
        let stage = self.build_stage(p, id);
        let (plan, _) = self.blueprint(p, id, skills, stage)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let moves = self.building_time(p, id, self.build_total(plan.duration_moves))?;
        let consumed = self.check_requirements(recipes, &needs, 1)?;
        self.check_build_light(plan, stage)?;
        Ok(BuildReport {
            moves,
            consumed,
            completed: false,
            leftovers: 0,
            takedown: None,
        })
    }

    pub fn construct(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        if self.mobility_enabled() {
            return self.construct_for(p, id, skills, recipes, u32::MAX);
        }
        if let Some(plan) = self.takedown_plan(id) {
            return self.take_apart_at_once(p, plan, skills, recipes);
        }
        if self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            // The same order as with mobility: nothing is spent before the
            // work ends, and an error changes nothing.
            let mut next = self.clone();
            let report = next.construct_whole(p, id, skills, recipes)?;
            *self = next;
            return Ok(report);
        }
        let (plan, cell) = self.blueprint(p, id, skills, Stage::Start)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        self.work(self.construction_time(plan.duration_moves))?;
        let completed = self.hp > 0 && self.work_site_clear(p);
        let mut leftovers = 0_u32;
        if completed {
            leftovers = self.finish_build(p, plan, cell)?;
        }
        Ok(BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed,
            completed,
            leftovers,
            takedown: None,
        })
    }

    fn construct_whole(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let (plan, _) = self.blueprint(p, id, skills, Stage::Start)?;
        let needs = recipes.resolve(&plan.requirements)?;
        self.check_requirements(recipes, &needs, 1)?;
        self.check_build_light(plan, Stage::Start)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        let needed = self.construction_time(plan.duration_moves);
        self.work(needed)?;
        let mut report = BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed: Consumption::default(),
            completed: false,
            leftovers: 0,
            takedown: None,
        };
        // BN ends a job only at full progress. Time stops short when the
        // survivor passes out, for one.
        let whole = self.elapsed_moves - start >= u64::from(needed);
        if whole && self.hp > 0 && self.work_site_clear(p) {
            let (_, cell) = self.blueprint(p, id, skills, Stage::Finish)?;
            report.consumed = self.consume_requirements(recipes, &needs, 1)?;
            report.leftovers = self.finish_build(p, plan, cell)?;
            report.completed = true;
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, path::Path};

    use crate::{world::Wave, Calendar, Catalog, MapSpec, Point, World};

    fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// All 93 constructions with by-products of the real data give only the
    /// ids of their list, in the amounts of BN, on or around the survivor's
    /// square. `finish_build` is called directly, so no materials are needed. Many seeds cover the random ranges.
    #[test]
    fn every_byproduct_list_of_the_data_drops_within_its_ranges() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, _) = Catalog::load_with_maps(&path).unwrap();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".....", ".....", "....."], "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut base = World::new(spec.build(&data).unwrap(), p(1, 1)).unwrap();
        base.enable_wave(Wave::CURRENT).unwrap();
        base.enable_settlement(Calendar::default()).unwrap();
        let site = p(2, 1);
        let plans: Vec<_> = data
            .constructions()
            .filter(|plan| !data.byproduct_ranges(plan).is_empty())
            .collect();
        assert_eq!(plans.len(), 93);
        let mut zero_glass = BTreeMap::new();
        for plan in plans {
            let ranges = data.byproduct_ranges(plan);
            for seed in 0..20_u64 {
                let mut w = base.clone();
                w.settlement.as_mut().unwrap().rolls =
                    crate::random::Random(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
                // The tile that the construction starts from.
                let mut cell = w.map.at(site).unwrap();
                if let Some(id) = &plan.pre_terrain {
                    cell.terrain = data.terrain(id).unwrap();
                }
                if let Some(id) = &plan.pre_furniture {
                    cell.furniture = data.furniture(id);
                }
                w.set_site_tile(site, cell);
                if let Some(id) = &plan.post_terrain {
                    cell.terrain = data.terrain(id).unwrap();
                }
                if let Some(id) = &plan.post_furniture {
                    cell.furniture = data.furniture(id);
                }
                let leftovers = w.finish_build(site, plan, cell).unwrap();
                let mut found = BTreeMap::<String, u32>::new();
                for item in w.instances().filter(|it| it.position.is_some()) {
                    let at = item.position.unwrap();
                    assert_eq!(at, p(1, 1), "{}: on the survivor's square", plan.id);
                    *found.entry(w.item_id(item.kind).into()).or_default() +=
                        u32::from(w.pack_charges(item.id).unwrap_or(1));
                }
                for (id, n) in &found {
                    let row = ranges.iter().find(|r| &r.0 == id);
                    let row = row.unwrap_or_else(|| panic!("{}: {id}", plan.id));
                    assert!((row.1..=row.2).contains(n), "{}: {id} {n}", plan.id);
                }
                for row in &ranges {
                    assert!(row.1 == 0 || found.contains_key(&row.0), "{}", plan.id);
                }
                assert_eq!(leftovers, found.values().sum::<u32>(), "{}", plan.id);
                if plan.id == "constr_clean_broken_window" {
                    zero_glass.insert(leftovers, ());
                }
            }
        }
        assert_eq!(zero_glass.keys().copied().collect::<Vec<_>>(), [0, 1, 2]);
    }

    /// A hole is a dump spot in BN, and what lands over it falls. With only
    /// open air around the upper site, the pile ends on the floor below.
    /// A generated upper floor has its elevation set, so the test sets it.
    #[test]
    fn a_pile_moved_over_a_hole_falls_to_the_floor_below() {
        let tile = |id: &str, flags: &[&str]| {
            serde_json::json!({"type":"terrain","id":id,"name":id,"symbol":".",
                "move_cost":2,"flags":flags})
        };
        let data = Catalog::from_json(
            &serde_json::json!([
                tile("t_dirt", &["FLAT", "TRANSPARENT"]),
                tile("t_stone", &["FLAT", "TRANSPARENT"]),
                tile("t_noitem", &["FLAT", "NOITEM"]),
                tile("t_open_air", &["NO_FLOOR", "TRANSPARENT"]),
                {"type":"GENERIC","id":"anvil","name":"anvil","weight":"1 g","volume":"1 ml"},
                {"type":"construction","id":"plain","time":"1 m","post_terrain":"t_stone"}
            ])
            .to_string(),
        )
        .unwrap();
        let floor = |rows: [&str; 3], z: i8| {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": rows, "fill_ter": "t_dirt",
                "terrain": {"n":"t_noitem","a":"t_open_air"},
            }))
            .unwrap();
            let mut map = spec.build(&data).unwrap();
            map.set_elevation(z);
            World::new(map, p(1, 1)).unwrap()
        };
        let flat = [".....", ".....", "....."];
        let mut w = floor(flat, 0);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enter_zone("frontier/1/0", Some(floor(flat, 0))).unwrap();
        let upper = floor([".aaa.", ".n.a.", ".aaa."], 1);
        w.enter_zone("level/1/0/1", Some(upper)).unwrap();
        w.place_item_by_id(p(2, 1), "anvil", 1).unwrap();
        let recipes = crate::crafting::RecipeCatalog::default();
        let report = w.construct(p(2, 1), "plain", &BTreeMap::new(), &recipes);
        assert!(report.unwrap().completed);
        assert_eq!(w.instances().count(), 0);
        w.enter_zone("frontier/1/0", None).unwrap();
        let fell: Vec<_> = w.instances().filter_map(|it| it.position).collect();
        assert_eq!(fell.len(), 1);
        assert_ne!(fell[0], p(2, 1));
    }

    fn yard(extra: serde_json::Value) -> &'static Catalog {
        let mut rows = serde_json::json!([
            {"type":"terrain","id":"t_dirt","name":"d","symbol":".","move_cost":2,
                "flags":["FLAT","TRANSPARENT"]},
            {"type":"terrain","id":"t_stone","name":"s","symbol":".","move_cost":2,
                "flags":["FLAT","TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"w","symbol":"#","move_cost":0,
                "flags":["NOITEM"]},
            {"type":"construction","id":"slow","time":"1 h","post_terrain":"t_stone",
                "dark_craftable":true}
        ]);
        let rows_list = rows.as_array_mut().unwrap();
        rows_list.extend(extra.as_array().unwrap().iter().cloned());
        Box::leak(Box::new(Catalog::from_json(&rows.to_string()).unwrap()))
    }

    fn real() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&path).unwrap().0
        })
    }

    fn small_world(data: &'static Catalog) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".......", ".......", ".......", ".......", "......."],
            "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), p(2, 2)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    }

    /// Without mobility a job whose time is cut short, here by passing out,
    /// is not complete. BN completes only at full progress.
    #[test]
    fn a_job_cut_short_by_passing_out_is_not_complete() {
        let mut w = small_world(yard(serde_json::json!([])));
        w.enable_needs().unwrap();
        let state = crate::world::EffectSymptoms::new(1, 0, 0);
        let mut state = serde_json::to_value(state).unwrap();
        state["pending_sleep_seconds"] = 5.into();
        let recipes = crate::crafting::RecipeCatalog::default();
        let mut whole = w.clone();
        let report = whole.construct(p(3, 2), "slow", &BTreeMap::new(), &recipes);
        assert!(report.unwrap().completed);
        w.needs.as_mut().unwrap().effect_symptoms = Some(serde_json::from_value(state).unwrap());
        let report = w.construct(p(3, 2), "slow", &BTreeMap::new(), &recipes);
        let report = report.unwrap();
        assert!(!report.completed && report.moves < w.construction_time(360_000));
        assert_eq!(w.map.at(p(3, 2)).unwrap().terrain.id, "t_dirt");
    }

    /// A pack of bandages is one object with several charges. Where no square
    /// takes it, BN loses all of it, not one charge.
    #[test]
    fn a_pack_of_bandages_that_fits_nowhere_is_lost_whole() {
        let data = real();
        let mut w = small_world(data);
        w.place_item_by_id(p(3, 2), "bandages", 3).unwrap();
        // Then no square takes an item.
        let wall = crate::Cell {
            terrain: data.terrain("t_wall").unwrap(),
            furniture: None,
        };
        for y in 0..5 {
            for x in 0..7 {
                w.set_site_tile(p(x, y), wall);
            }
        }
        let pack = w.instances().next().unwrap().id;
        assert_eq!(w.instances().count(), 1);
        assert_eq!(w.instance(pack).unwrap().count, 3);
        assert!(w.shift_pile(p(3, 2), p(2, 2)).is_empty());
        assert_eq!(w.instances().count(), 0);
    }

    /// A folded vehicle lives in its package. CRT cannot remove a vehicle
    /// from its list, so a package that fits nowhere stays with the survivor
    /// and the save still loads.
    #[test]
    fn a_folded_vehicle_that_fits_nowhere_stays_with_the_survivor() {
        let data = real();
        let fresh = || {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement",
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), p(9, 9)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_manual_pickup(true);
            w.set_survivor(crate::Survivor::new(data)).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_vehicle_assembly().unwrap();
            w
        };
        let mut w = fresh();
        let id = w
            .spawn_vehicle("bicycle_plastic", p(10, 10), crate::Direction::East, 0)
            .unwrap();
        let item = w.fold_vehicle(id).unwrap().produced[0];
        let from = w.instance(item).unwrap().position.unwrap();
        let spot = Point {
            x: from.x + 4,
            y: from.y,
        };
        let wall = crate::Cell {
            terrain: data.terrain("t_wall").unwrap(),
            furniture: None,
        };
        for y in spot.y - 2..=spot.y + 2 {
            for x in spot.x - 2..=spot.x + 2 {
                w.set_site_tile(Point { x, y }, wall);
            }
        }
        assert_eq!(w.shift_pile(from, spot), [p(9, 9)]);
        assert_eq!(w.instance(item).unwrap().position, Some(p(9, 9)));
        let state = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut next = fresh();
        next.restore_snapshot(&serde_json::from_slice(&state).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&next.snapshot().unwrap()).unwrap(),
            state
        );
    }

    /// What: an occupied animal carrier (`w.carriers`) that fits nowhere
    /// around a finished construction site stays with the survivor instead of
    /// being discarded.
    /// Why: discarding it breaks save validation on dangling carrier ids.
    /// How: place a pet inside a carrier on `from`, wall off `spot`, call
    /// `shift_pile`, and verify the carrier lands at the player and reloads.
    #[test]
    fn an_occupied_carrier_that_fits_nowhere_stays_with_the_survivor() {
        let data = real();
        let fresh = || {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement",
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), p(9, 9)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.set_manual_pickup(true);
            w.set_survivor(crate::Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_lifecycle(7).unwrap();
            w.spawn_monster(p(11, 9), "mon_cat").unwrap();
            w
        };
        let mut w = fresh();
        let from = p(10, 9);
        let cage = w.place_single_by_id(from, "pet_carrier").unwrap();
        let actor = w.zombies.pop().unwrap();
        w.carriers = std::sync::Arc::new(std::collections::BTreeMap::from([(
            cage,
            crate::world::carriers::Occupant {
                zone: w.active_zone().to_owned(),
                actor,
                caught_at: 0,
            },
        )]));
        let spot = p(14, 9);
        let wall = crate::Cell {
            terrain: data.terrain("t_wall").unwrap(),
            furniture: None,
        };
        for y in spot.y - 2..=spot.y + 2 {
            for x in spot.x - 2..=spot.x + 2 {
                w.set_site_tile(Point { x, y }, wall);
            }
        }
        assert_eq!(w.shift_pile(from, spot), [p(9, 9)]);
        assert_eq!(w.instance(cage).unwrap().position, Some(p(9, 9)));
        assert!(w.carried_creature(cage).is_some());
        let state = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut next = fresh();
        next.restore_snapshot(&serde_json::from_slice(&state).unwrap(), |_| unreachable!())
            .unwrap();
        assert!(next.carried_creature(cage).is_some());
        assert_eq!(
            serde_json::to_vec(&next.snapshot().unwrap()).unwrap(),
            state
        );
    }
}
