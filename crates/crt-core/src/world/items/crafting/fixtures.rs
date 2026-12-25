//! The tools of the furniture in reach: what they count for in a craft, what
//! they draw from the grid or from their fuel, and the fuel itself. BN keeps
//! one square per recipe of `crafting_pseudo_item` in `form_from_map`.
use super::super::World;
use crate::{
    catalog::{FurnitureTools, ItemDefinition},
    crafting::{Consumption, CraftStop, Fixture, Requirements},
    gates, Direction, Item, Outcome, Point,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

const GRID_POWER: &str = "USES_GRID_POWER";
const USE_EXAMINE: &str = "use_furn_fake_item";
const BATTERY: &str = "battery";
/// Fuels that a refuel also takes from the ground.
const GROUND_FUELS: &[&str] = &["charcoal", "coal_lump"];
/// BN's furniture without `max_volume` holds 1000 L.
const DEFAULT_MAX_ML: u64 = 1_000_000;

/// Where a planner looks for tools of furniture.
pub(in crate::world) enum Reach<'a> {
    /// The own square and the neighbours.
    Near,
    /// An ordinary repair: as `Near`, but only the furniture that BN lets the
    /// survivor repair with.
    Repair,
    /// Spells: the own square, and no furniture.
    Underfoot,
    /// Only this tool of this square, for its examination.
    Furniture { at: Point, tool: &'a str },
}

/// The network that a grid tool draws from. `None` is the one store of a floor
/// without native wiring.
pub(in crate::world) type GridId = Option<[i32; 3]>;

/// One tool of a piece of furniture and the store it takes charges from.
pub(super) struct Fixed<'a> {
    pub at: Point,
    pub tool: &'a str,
    pub store: Store,
}

pub(super) enum Store {
    /// Only presence and qualities.
    Nothing,
    Grid {
        store: GridId,
        kj: u32,
    },
    /// The stacks of fuel on the square, by id.
    Fuel(Vec<u64>),
}

/// A tool of furniture as another rule sees it.
pub(in crate::world) struct FurnitureTool {
    pub item: Item,
    pub charges: u32,
}

impl<'a> World<'a> {
    fn table(&self) -> &'a FurnitureTools {
        self.map.catalog().furniture_tools()
    }

    /// The tools of the furniture on this square, with their definitions.
    /// Empty before the wave of this rule. A tool without definition is left
    /// out, as a small data pack may lack it.
    fn tools_on(&self, at: Point) -> Vec<(&'a str, Item, &'a ItemDefinition)> {
        if !self.in_wave(gates::ITEMS_FURNITURE_TOOLS) {
            return Vec::new();
        }
        let data = self.map.catalog();
        let Some(furniture) = self.map.at(at).and_then(|cell| cell.furniture) else {
            return Vec::new();
        };
        self.table()
            .of(&furniture.id)
            .filter_map(|id| {
                let kind = data.item_kind(id)?;
                Some((id, kind, data.definition_for_item(kind)?))
            })
            .collect()
    }

    /// The stacks of fuel on this square that this tool burns, with their
    /// charges.
    fn fuel_on(&self, at: Point, def: &ItemDefinition) -> Vec<(u64, u32)> {
        let data = self.map.catalog();
        let burns = |kind: Item| {
            data.ammo_stats(kind).is_some_and(|ammo| {
                ammo.ammo_type != BATTERY && def.tool_ammo.contains(&ammo.ammo_type)
            })
        };
        let mut stacks: Vec<_> = self
            .instances()
            .filter(|it| it.position == Some(at) && burns(it.kind))
            .filter(|it| self.foreign_item(it.id).is_none())
            .map(|it| (it.id, self.pack_charges(it.id).map_or(1, u32::from)))
            .collect();
        stacks.sort_unstable();
        stacks
    }

    /// The tools in reach for a plan. The grid is only read for a tool that
    /// the requirements ask charges of, as it walks the whole network.
    pub(super) fn fixtures(
        &self,
        reach: &Reach<'_>,
        requirements: &Requirements,
    ) -> Vec<Fixed<'a>> {
        let (squares, only): (Vec<Point>, _) = match *reach {
            Reach::Underfoot => return Vec::new(),
            Reach::Near | Reach::Repair => (
                std::iter::once(self.player)
                    .chain(
                        Direction::ALL
                            .into_iter()
                            .filter_map(|d| self.player.neighbor(d)),
                    )
                    .collect(),
                None,
            ),
            Reach::Furniture { at, tool } => (vec![at], Some(tool)),
        };
        let charged = |id: &str| {
            requirements
                .tools
                .iter()
                .flatten()
                .any(|t| t.id == id && t.count > 0)
        };
        let mut found = Vec::new();
        for at in squares {
            if matches!(reach, Reach::Repair) && !self.uses_fake_tools(at) {
                continue;
            }
            let mut grid = None;
            for (tool, _, def) in self.tools_on(at) {
                if only.is_some_and(|only| only != tool) {
                    continue;
                }
                let store = if def.flags.contains(GRID_POWER) {
                    match charged(tool).then(|| *grid.get_or_insert_with(|| self.grid_store(at))) {
                        Some(Some((store, kj))) => Store::Grid {
                            store,
                            kj: u32::try_from(kj).unwrap_or(u32::MAX),
                        },
                        _ => Store::Nothing,
                    }
                } else if def.tool_ammo.is_empty() {
                    Store::Nothing
                } else {
                    Store::Fuel(
                        self.fuel_on(at, def)
                            .into_iter()
                            .map(|(id, _)| id)
                            .collect(),
                    )
                };
                found.push(Fixed { at, tool, store });
            }
        }
        found
    }

    /// `use_furn_fake_item`: BN uses the tools of this furniture only if
    /// that is its examine action.
    pub(in crate::world) fn uses_fake_tools(&self, at: Point) -> bool {
        self.map
            .at(at)
            .and_then(|cell| cell.furniture)
            .is_some_and(|f| f.site.examine.as_deref() == Some(USE_EXAMINE))
    }

    /// The definition of a tool that some furniture has.
    pub(in crate::world) fn pseudo_tool(&self, id: &str) -> Option<&'a ItemDefinition> {
        let data = self.map.catalog();
        self.table().tools().find(|tool| *tool == id)?;
        data.definition_for_item(data.item_kind(id)?)
    }

    /// The definitions of all tools that furniture has.
    pub(in crate::world) fn pseudo_tools(&self) -> impl Iterator<Item = &'a ItemDefinition> + '_ {
        let data = self.map.catalog();
        self.table()
            .tools()
            .filter_map(move |id| data.definition_for_item(data.item_kind(id)?))
    }

    /// The tools of the furniture there that have this use action. Empty if
    /// an examination of the furniture does not use them.
    pub(in crate::world) fn furniture_tools_for(
        &self,
        at: Point,
        action: &str,
    ) -> Vec<FurnitureTool> {
        self.tools_on(at)
            .into_iter()
            .filter(|_| self.uses_fake_tools(at))
            .filter(|(_, _, def)| {
                def.use_actions.contains(action)
                    || def.uses.values().any(|used| used.action == action)
            })
            .map(|(id, item, _)| FurnitureTool {
                item,
                charges: self.furniture_charges(at, id).unwrap_or(0),
            })
            .collect()
    }

    /// What this tool of the furniture there can spend now: the energy of the
    /// grid, its fuel or nothing. `None` if the furniture or its tool is gone.
    pub(in crate::world) fn furniture_charges(&self, at: Point, tool: &str) -> Option<u32> {
        let (_, _, def) = self.tools_on(at).into_iter().find(|(id, ..)| *id == tool)?;
        Some(if def.flags.contains(GRID_POWER) {
            self.grid_store(at)
                .map_or(0, |(_, kj)| u32::try_from(kj).unwrap_or(u32::MAX))
        } else {
            self.fuel_on(at, def)
                .into_iter()
                .fold(0, |sum, (_, n)| sum.saturating_add(n))
        })
    }

    /// Take charges that a use of this tool spent.
    pub(in crate::world) fn pay_furniture(
        &mut self,
        at: Point,
        tool: &str,
        charges: u32,
    ) -> Result<()> {
        if charges == 0 {
            return Ok(());
        }
        ensure!(
            self.furniture_charges(at, tool)
                .is_some_and(|have| have >= charges),
            "not enough charges in the furniture"
        );
        let (_, _, def) = self
            .tools_on(at)
            .into_iter()
            .find(|(id, ..)| *id == tool)
            .context("the tool is gone")?;
        if def.flags.contains(GRID_POWER) {
            self.draw_at(at, charges);
            return Ok(());
        }
        let mut left = charges;
        for (id, n) in self.fuel_on(at, def) {
            let take = n.min(left);
            if take > 0 {
                self.consume_material(id, take as u16);
                left -= take;
            }
        }
        Ok(())
    }

    /// Pay what a plan took from furniture.
    pub(super) fn apply_fixtures(&mut self, usage: &Consumption) {
        for fixture in &usage.fixtures {
            if fixture.kj > 0 {
                self.draw_at(fixture.at, fixture.kj);
            }
            for used in &fixture.fuel {
                self.consume_material(used.id, used.count as u16);
            }
        }
    }

    /// Whether a stored report can have these tools of furniture and this
    /// stop. The furniture itself may be gone since.
    pub fn furniture_report_fits(&self, usage: &Consumption, stop: Option<CraftStop>) -> bool {
        let open = self.in_wave(gates::ITEMS_FURNITURE_TOOLS);
        let new_stop = matches!(stop, Some(CraftStop::Charges | CraftStop::Tool));
        let mut seen = BTreeSet::new();
        (open || usage.fixtures.is_empty() && !new_stop)
            && usage
                .fixtures
                .iter()
                .all(|f| seen.insert((f.at.x, f.at.y, f.tool.as_str())) && self.fixture_fits(f))
    }

    /// Whether a plan can have written this payment: energy from a grid tool,
    /// fuel of its own kind from any other, never both and never nothing.
    fn fixture_fits(&self, fixture: &Fixture) -> bool {
        let Some(def) = self.pseudo_tool(&fixture.tool) else {
            return false;
        };
        if self.map.at(fixture.at).is_none() {
            return false;
        }
        if def.flags.contains(GRID_POWER) {
            return fixture.kj > 0 && fixture.fuel.is_empty();
        }
        let data = self.map.catalog();
        fixture.kj == 0
            && !fixture.fuel.is_empty()
            && fixture.fuel.iter().all(|used| {
                used.count > 0
                    && used.holder.is_none()
                    && !used.recoverable
                    && (1..=self.items.last_id).contains(&used.id)
                    && data
                        .item_kind(&used.kind)
                        .and_then(|kind| data.ammo_stats(kind))
                        .is_some_and(|ammo| {
                            ammo.ammo_type != BATTERY && def.tool_ammo.contains(&ammo.ammo_type)
                        })
            })
    }

    /// The ammo items that the tools there can be filled with: the default
    /// ammo of each of their ammo types, without batteries.
    pub(in crate::world) fn furniture_fuels(&self, at: Point) -> Vec<&'a str> {
        self.fuels_of(self.tools_on(at).into_iter().map(|(_, _, def)| def))
    }

    /// The fuels of these tools, ordered by id.
    pub(in crate::world) fn fuels_of(
        &self,
        tools: impl Iterator<Item = &'a ItemDefinition>,
    ) -> Vec<&'a str> {
        let data = self.map.catalog();
        let mut fuels = BTreeSet::new();
        for def in tools {
            for caliber in def.tool_ammo.iter().filter(|c| *c != BATTERY) {
                fuels.extend(data.caliber_ammo(caliber).into_iter().find(|id| {
                    data.item_kind(id)
                        .and_then(|kind| data.ammo_stats(kind))
                        .is_some_and(|ammo| ammo.default_for_type)
                }));
            }
        }
        fuels.into_iter().collect()
    }

    /// Loose stacks of this item that a refuel takes, the carried ones first.
    /// The furniture itself is not a source, and only coal and charcoal come
    /// from the ground.
    fn fuel_sources(&self, at: Point, fuel: &str) -> Vec<(u64, u32)> {
        let ground = GROUND_FUELS.contains(&fuel);
        let mut sources: Vec<_> = self
            .instances()
            .filter(|it| self.item_id(it.kind) == fuel && self.foreign_item(it.id).is_none())
            .filter(|it| match it.position {
                None => true,
                Some(p) => ground && p != at && self.can_access_items(p),
            })
            .map(|it| {
                let place = it.position.map(|p| (p.y, p.x));
                (place, it.id, self.pack_charges(it.id).map_or(1, u32::from))
            })
            .collect();
        sources.sort_unstable();
        sources.into_iter().map(|(_, id, n)| (id, n)).collect()
    }

    pub(in crate::world) fn fuel_available(&self, at: Point, fuel: &str) -> u32 {
        self.fuel_sources(at, fuel)
            .into_iter()
            .fold(0, |sum, (_, n)| sum.saturating_add(n))
    }

    /// charges_per_volume of the free volume of the square.
    pub(in crate::world) fn fuel_room(&self, at: Point, fuel: &str) -> u32 {
        let data = self.map.catalog();
        let Some(cell) = self.map.at(at) else {
            return 0;
        };
        let Some(def) = data
            .item_kind(fuel)
            .and_then(|k| data.definition_for_item(k))
        else {
            return 0;
        };
        let max = cell
            .furniture
            .and_then(|f| f.max_volume_ml)
            .unwrap_or(DEFAULT_MAX_ML);
        let used = self
            .instances()
            .filter(|it| it.position == Some(at))
            .fold(0_u64, |sum, it| sum.saturating_add(self.dimensions(it).1));
        let room = u128::from(max.saturating_sub(used)) * u128::from(def.stack_size.max(1))
            / u128::from(def.volume_ml.max(1) as u64);
        u32::try_from(room).unwrap_or(u32::MAX)
    }

    /// Move at most `amount` charges of fuel onto the square. Returns how many
    /// moved.
    pub(in crate::world) fn load_fuel(
        &mut self,
        at: Point,
        fuel: &str,
        amount: u32,
    ) -> Result<u32> {
        let kind = self.map.catalog().item_kind(fuel).context("unknown fuel")?;
        let amount = amount.min(self.fuel_room(at, fuel));
        let mut left = amount;
        for (id, n) in self.fuel_sources(at, fuel) {
            let take = n.min(left);
            if take > 0 {
                self.consume_material(id, take as u16);
                left -= take;
            }
        }
        let moved = amount - left;
        self.stack_fuel(at, kind, moved)?;
        Ok(moved)
    }

    /// Join the charges to the first equal stack of the square, and start a
    /// new one above the limit of a stack.
    fn stack_fuel(&mut self, at: Point, kind: Item, mut charges: u32) -> Result<()> {
        let existing: Vec<u64> = self
            .items
            .batches()
            .filter(|(id, b)| {
                b.position == Some(at)
                    && b.kind == kind
                    && b.units() == 1
                    && b.damage == 0
                    && self.item_owner(*id).is_none()
                    && !self.items.provenance.contains_key(id)
                    && !self.items.native_tags.contains_key(id)
            })
            .map(|(id, _)| id)
            .collect();
        for id in existing {
            let have = self.pack_charges(id).unwrap_or(0);
            let add = charges.min(u32::from(u16::MAX - have));
            if add > 0 {
                self.items.isolate(id);
                self.items.portions.insert(id, have + add as u16);
                charges -= add;
            }
        }
        while charges > 0 {
            let n = charges.min(u32::from(u16::MAX)) as u16;
            let id = self.insert_items(kind, 1, Some(at))?;
            self.items.portions.insert(id, n);
            charges -= u32::from(n);
        }
        Ok(())
    }

    /// The stacks of fuel that lie on the furniture, with their charges.
    pub(in crate::world) fn fuel_stacks(&self, at: Point) -> Vec<(u64, &'a str, u32)> {
        let fuels = self.furniture_fuels(at);
        let mut stacks: Vec<_> = self
            .instances()
            .filter(|it| it.position == Some(at) && self.foreign_item(it.id).is_none())
            .filter_map(|it| {
                let fuel = fuels.iter().find(|f| **f == self.item_id(it.kind))?;
                Some((it.id, *fuel, self.pack_charges(it.id).map_or(1, u32::from)))
            })
            .collect();
        stacks.sort_unstable();
        stacks
    }

    /// Why the survivor cannot carry this stack of fuel.
    pub(in crate::world) fn fuel_carry(&self, id: u64) -> Outcome {
        let Some(item) = self.instance(id) else {
            return Outcome::Blocked;
        };
        if self.limited_inventory() {
            let load = self.load();
            let (weight, volume) = self.dimensions(item);
            if !load.can_lift(weight, self.dangerous_pickups) {
                return Outcome::TooHeavy;
            }
            if !load.can_store(weight, volume, self.dangerous_pickups) {
                return Outcome::NoStorage;
            }
        }
        Outcome::PickedUp(item.kind)
    }

    /// Pick up a stack that lies on furniture, which the ordinary pickup
    /// refuses on a sealed square.
    pub(in crate::world) fn unload_fuel(&mut self, id: u64) -> Result<()> {
        ensure!(
            matches!(self.fuel_carry(id), Outcome::PickedUp(_)),
            "cannot carry the fuel"
        );
        let item = self.instance(id).context("the fuel is gone")?;
        ensure!(item.position.is_some(), "the fuel is carried");
        self.collect(item);
        self.note_own_pickups([id]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        work::{Order, Target, WorkEnd, Worker},
        Calendar, Catalog, MapSpec, Wave,
    };
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn game() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_for_mission(&root).unwrap()
        })
    }

    /// A row of floor with this furniture on the second square.
    fn beside(furniture: &str, survivor: u16, wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".A..."],"fill_ter":"t_floor","furniture":{"A":furniture}
        }))
        .unwrap();
        let at = Point { x: survivor, y: 0 };
        let mut w = World::new(spec.build(game()).unwrap(), at).unwrap();
        w.enable_wave(wave).unwrap();
        w
    }

    const AT: Point = Point { x: 1, y: 0 };

    fn present(w: &World, tool: &str) -> bool {
        let needs = Requirements {
            components: Vec::new(),
            tools: vec![vec![crate::crafting::Component {
                id: tool.into(),
                count: -1,
                recoverable: false,
            }]],
            qualities: Vec::new(),
        };
        let recipes = game().recipe_catalog().unwrap();
        w.check_requirements(recipes, &needs, 1).is_ok()
    }

    /// The real data: 85 furniture lend 58 tools, copies included, and each of
    /// them counts beside the furniture without power or fuel, not two
    /// squares away and not in an earlier campaign.
    #[test]
    fn every_furniture_of_the_game_lends_its_tools() {
        let table = game().furniture_tools();
        let furniture: Vec<_> = table.furniture().collect();
        assert_eq!(furniture.len(), 85);
        let tools: BTreeSet<_> = furniture.iter().flat_map(|f| table.of(f)).collect();
        assert_eq!(tools.len(), 58);
        assert!(tools.iter().all(|id| game().item_kind(id).is_some()));
        assert_eq!(
            table.of("f_welderrig").collect::<Vec<_>>(),
            ["fake_gridsolderingiron", "fake_gridwelder"]
        );
        let examined = furniture.iter().filter(|id| {
            let row = game().furniture(id);
            row.is_some_and(|f| f.site.examine.as_deref() == Some("use_furn_fake_item"))
        });
        assert_eq!(examined.count(), 33);
        let earlier = Wave::of_release("0.209.0").unwrap();
        for id in furniture {
            let near = beside(id, 0, Wave::CURRENT);
            let far = beside(id, 3, Wave::CURRENT);
            let old = beside(id, 0, earlier);
            for tool in table.of(id) {
                // A carried or lying item of the same id cannot confuse this:
                // the map holds no items.
                assert!(present(&near, tool), "{id} {tool}");
                assert!(!present(&far, tool), "{id} {tool}");
                assert!(!present(&old, tool), "{id} {tool}");
            }
        }
    }

    /// The fuels of the real forge are BN's default ammo of charcoal and coal,
    /// and the mounted fish makes its noise in 100 moves.
    #[test]
    fn the_real_forge_and_fish() {
        let forge = beside("f_forge", 0, Wave::CURRENT);
        assert_eq!(forge.furniture_fuels(AT), ["charcoal", "coal_lump"]);
        let mut fish = beside("f_billybass", 0, Wave::CURRENT);
        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(AT),
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        };
        let report = fish.start_work("furniture_noise", order, 10_000).unwrap();
        assert_eq!((report.moves, report.end), (100, WorkEnd::Finished));
    }

    /// What the package of another action builds on: the tools of an action,
    /// their charges from the grid and the payment. Without the furniture
    /// there is nothing.
    #[test]
    fn another_action_finds_charges_and_pays() {
        let data = Box::leak(Box::new(
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                    {"type":"furniture","id":"f_store","name":"battery","symbol":"B",
                        "move_cost_mod":0,"required_str":5,"active":["battery",{"max_stored":100}]},
                    {"type":"furniture","id":"f_game","name":"arcade","symbol":"G",
                        "move_cost_mod":0,"required_str":5,"crafting_pseudo_item":"fake_game",
                        "examine_action":"use_furn_fake_item"},
                    {"type":"TOOL","id":"fake_game","name":"game","flags":["USES_GRID_POWER"],
                        "charges_per_use":1,"use_action":["ARTIFACT_ANALYZER"]}
                ])
                .to_string(),
            )
            .unwrap(),
        ));
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".GB"],"fill_ter":"t_floor","furniture":{"G":"f_game","B":"f_store"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let calendar = Calendar::new(0, 12, 14).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_settlement(calendar).unwrap();
        let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        state["settlement"]["zones"]["valley"]["stored_kj"] = json!(10);
        let mut fresh = w.clone();
        fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .unwrap();
        let mut w = fresh;
        let found = w.furniture_tools_for(AT, "ARTIFACT_ANALYZER");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].charges, 10);
        // Until a rule opens the action, the menu says why it cannot.
        let offers = w.work_offers(Worker::Survivor, &Target::Square(AT));
        let refused: Vec<_> = offers
            .iter()
            .filter(|o| o.job.id == "furniture_closed")
            .collect();
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].order.pick, "ARTIFACT_ANALYZER");
        let reason = refused[0].plan.as_ref().unwrap_err();
        assert_eq!(reason.en, "This cannot be done yet.");
        w.pay_furniture(AT, "fake_game", 3).unwrap();
        assert_eq!(w.furniture_charges(AT, "fake_game"), Some(7));
        assert!(w.pay_furniture(AT, "fake_game", 8).is_err());
        let mut cell = w.map().at(AT).unwrap();
        cell.furniture = None;
        w.edit_site(AT, cell);
        assert_eq!(w.furniture_charges(AT, "fake_game"), None);
        assert!(w.furniture_tools_for(AT, "ARTIFACT_ANALYZER").is_empty());
    }

    /// A job that paid in full and one that still owes both need the tool
    /// when they go on: without the furniture the next request is refused
    /// and no time passes.
    #[test]
    fn a_job_without_its_furniture_does_not_go_on() {
        let rows = json!([
                    {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                    {"type":"furniture","id":"f_store","name":"battery","symbol":"B",
                        "move_cost_mod":0,"required_str":5,"active":["battery",{"max_stored":100}]},
                    {"type":"furniture","id":"f_weld","name":"welder","symbol":"W",
                        "move_cost_mod":0,"required_str":5,"crafting_pseudo_item":"fake_weld"},
                    {"type":"TOOL","id":"fake_weld","name":"welder","flags":["USES_GRID_POWER"]},
                    {"type":"GENERIC","id":"plank","name":"plank","weight":"1 g","volume":"1 ml"},
                    {"type":"GENERIC","id":"box","name":"box","weight":"1 g","volume":"1 ml"},
                    {"type":"recipe","result":"box","time":"1 m","tools":[[["fake_weld",40]]],
                        "components":[[["plank",1]]]}
        ]);
        let dir = std::env::temp_dir().join(format!("crt-fixtures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("fixtures.json");
        std::fs::write(&file, rows.to_string()).unwrap();
        let data = Box::leak(Box::new(Catalog::load_for_mission(&dir).unwrap()));
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        let recipes = data.recipe_catalog().unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".WB"],"fill_ter":"t_floor","furniture":{"W":"f_weld","B":"f_store"}
        }))
        .unwrap();
        for stored in [30, 100] {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            let calendar = Calendar::new(0, 12, 14).unwrap();
            w.enable_senses(calendar).unwrap();
            w.enable_settlement(calendar).unwrap();
            w.place_item_by_id(AT, "plank", 1).unwrap();
            let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
            state["settlement"]["zones"]["valley"]["stored_kj"] = json!(stored);
            w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
                .unwrap();
            w.craft_for(recipes, "box", 1, 600).unwrap();
            let mut cell = w.map().at(AT).unwrap();
            cell.furniture = None;
            w.edit_site(AT, cell);
            let moves = w.elapsed_moves();
            assert!(w.craft(recipes, "box", 1).is_err(), "{stored}");
            assert_eq!(w.elapsed_moves(), moves);
        }
    }

    /// BN refuses to examine any furniture from a mount, so the fuel of a
    /// forge stays where it is while the survivor rides.
    #[test]
    fn nothing_is_examined_from_a_mount() {
        use crate::{character::CharacterProfile, Direction, GeneratedMap, Outcome, Spawn};
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":["...","..F","..."],"fill_ter":"t_floor","furniture":{"F":"f_forge"}
        }))
        .unwrap();
        let home = Point { x: 0, y: 1 };
        let horse = Spawn::new(crate::SpawnKind::Monster, "mon_horse", home, 1);
        let map = GeneratedMap {
            map: spec.build(game()).unwrap(),
            spawns: vec![horse],
        };
        let mut w = World::from_frontier(map, 42, Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let survivor = crate::Survivor::new(game());
        w.set_survivor(survivor).unwrap();
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("survival".into(), 1);
        w.enable_training(&profile).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(42).unwrap();
        let calendar = Calendar::new(0, 12, 30).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(calendar, 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
        for name in ["cattlefodder", "horse_tack"] {
            let id = w.place_single_by_id(home, name).unwrap();
            assert!(matches!(w.pickup(id), Outcome::PickedUp(_)));
        }
        let forge = Point { x: 2, y: 1 };
        w.place_single_by_id(forge, "charcoal").unwrap();
        let unload = |w: &World| {
            w.work_offers(Worker::Survivor, &Target::Square(forge))
                .into_iter()
                .find(|o| o.job.id == "furniture_unload")
                .unwrap()
                .plan
        };
        assert!(unload(&w).is_ok());
        w.feed_animal(Direction::West).unwrap();
        w.toggle_animal_tack(Direction::West).unwrap();
        w.mount_animal(Direction::West).unwrap();
        assert!(w.is_riding());
        // The rider now stands where the horse was.
        w.player = Point { x: 1, y: 1 };
        assert_eq!(unload(&w).unwrap_err().en, "Not while riding.");
    }
}
