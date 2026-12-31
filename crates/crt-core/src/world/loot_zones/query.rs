//! What a square is for and where an item belongs, as in zone_manager. BN
//! keeps a cache of squares for the zones that are switched on. Some
//! questions use it and others look at every zone, and both are kept here.
use super::{LootZone, World, ZoneOptions, ZoneSquare, YOUR_FOLLOWERS};
use crate::{Catalog, Corpse, FoodStorage, FoodTemperature, Freshness, Item};
use std::collections::BTreeSet;

/// zone_manager::MAX_DISTANCE.
const RANGE: u32 = 10;

/// Display aliases affect inventory searches only. Material aliases stay
/// paired with their ids so M: still has to match every physical material.
#[derive(Clone, Copy, Default)]
struct FilterNames<'a> {
    categories: &'a [&'a str],
    materials: &'a [(&'a str, &'a str)],
}

/// What the zones and their filters look at in one item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LootItem {
    item: Item,
    /// The first thing in a container, which gives the category.
    front: Item,
    name: String,
    note: Option<String>,
    corpse: bool,
    drink: bool,
    /// It rots where it lies. A sealed can stops that.
    perishable: bool,
}

/// Whether the one who searches can get to a square.
pub type Reach<'s> = &'s dyn Fn(&ZoneSquare) -> bool;

#[derive(Clone, Copy)]
pub struct ZoneSearch<'s> {
    pub from: &'s ZoneSquare,
    pub range: u32,
    /// Look at other floors of the same area too.
    pub any_floor: bool,
    pub faction: &'s str,
    /// Squares that this refuses do not exist for the search.
    pub reach: Option<Reach<'s>>,
}

impl std::fmt::Debug for ZoneSearch<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("ZoneSearch")
            .field("from", &self.from)
            .field("range", &self.range)
            .field("any_floor", &self.any_floor)
            .field("faction", &self.faction)
            .field("reach", &self.reach.is_some())
            .finish()
    }
}

impl<'s> ZoneSearch<'s> {
    /// The zones of the player on this floor within ten squares.
    pub fn new(from: &'s ZoneSquare) -> Self {
        Self {
            from,
            range: RANGE,
            any_floor: false,
            faction: YOUR_FOLLOWERS,
            reach: None,
        }
    }
}

/// The distance over squares and floors. None in different areas.
fn distance(a: &ZoneSquare, b: &ZoneSquare) -> Option<u32> {
    let apart = (0..3).map(|i| a.at[i].abs_diff(b.at[i])).max()?;
    (a.map == b.map).then_some(apart)
}

fn contains(text: &str, wanted: &str) -> bool {
    text.to_lowercase().contains(&wanted.to_lowercase())
}

impl LootZone {
    /// zone_data::has_inside.
    pub fn contains(&self, square: &ZoneSquare) -> bool {
        self.map == square.map && self.covers(square.at, false)
    }

    /// Whether BN's cache lists the square for this kind and faction.
    fn marks(&self, kind: &str, square: &ZoneSquare, faction: &str) -> bool {
        self.enabled
            && self.faction == faction
            && self.kinds().any(|own| own == kind)
            && self.map == square.map
            && self.covers(square.at, true)
    }
}

impl World<'_> {
    /// The last zone on a square, whoever owns it. It counts even when it
    /// is switched off.
    pub fn loot_zone_at(&self, square: &ZoneSquare) -> Option<&LootZone> {
        self.loot_zones()
            .filter(|zone| zone.contains(square))
            .last()
    }

    /// The first zone of this kind on a square, whoever owns it. It counts
    /// even when it is switched off.
    pub fn loot_zone_of(&self, kind: &str, square: &ZoneSquare) -> Option<&LootZone> {
        self.loot_zones()
            .find(|zone| zone.contains(square) && zone.kinds().any(|own| own == kind))
    }

    /// Whether a zone of this kind that is switched on covers the square.
    pub fn has_loot_zone(&self, kind: &str, square: &ZoneSquare, faction: &str) -> bool {
        self.loot_zones()
            .any(|zone| zone.marks(kind, square, faction))
    }

    /// Whether the search reaches a square of this kind. With an item, the
    /// square must also take it if it belongs to a zone with a filter.
    pub fn loot_zone_near(&self, kind: &str, search: ZoneSearch, item: Option<&LootItem>) -> bool {
        self.near(kind, search, item).next().is_some()
    }

    /// All squares that the search reaches, in the order of area, column,
    /// row and floor.
    pub fn loot_squares_near(
        &self,
        kind: &str,
        search: ZoneSearch,
        item: Option<&LootItem>,
    ) -> BTreeSet<ZoneSquare> {
        self.near(kind, search, item).collect()
    }

    /// The nearest square of this kind on any floor. Among equal distances
    /// BN takes any; here it is the first in the order of the squares.
    pub fn nearest_loot_zone(
        &self,
        kind: &str,
        from: &ZoneSquare,
        range: u32,
    ) -> Option<ZoneSquare> {
        let search = ZoneSearch {
            range,
            any_floor: true,
            ..ZoneSearch::new(from)
        };
        self.near(kind, search, None)
            .min_by_key(|square| (distance(square, from), square.clone()))
    }

    fn near<'w>(
        &'w self,
        kind: &'w str,
        search: ZoneSearch<'w>,
        item: Option<&'w LootItem>,
    ) -> impl Iterator<Item = ZoneSquare> + 'w {
        let from = search.from;
        let reach = i32::try_from(search.range).unwrap_or(i32::MAX);
        // Evaluate each LOOT_CUSTOM filter once per `(zone, item)` instead of
        // re-parsing strings on every covered tile.
        let custom_takes: std::collections::BTreeMap<u64, bool> = item
            .map(|item| {
                self.loot_zones()
                    .filter(|zone| {
                        zone.map == from.map && zone.kinds().any(|own| own == "LOOT_CUSTOM")
                    })
                    .map(|zone| {
                        let takes = match zone.options() {
                            ZoneOptions::Filter(filter) => self.filter_matches(filter, item),
                            _ => true,
                        };
                        (zone.id, takes)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let zones = self.loot_zones().filter(move |zone| {
            zone.enabled && zone.map == from.map && zone.kinds().any(|own| own == kind)
        });
        zones
            .flat_map(move |zone| {
                let [low, high] = zone.corners();
                let side = |i: usize, reach: i32| {
                    let first = low[i].max(from.at[i].saturating_sub(reach));
                    first..=high[i].min(from.at[i].saturating_add(reach))
                };
                let floors = side(2, if search.any_floor { reach } else { 0 });
                let (rows, columns) = (side(1, reach), side(0, reach));
                floors
                    .flat_map(move |z| {
                        let columns = columns.clone();
                        rows.clone()
                            .flat_map(move |y| columns.clone().map(move |x| [x, y, z]))
                    })
                    .filter(move |&at| zone.faction == search.faction && zone.covers(at, true))
            })
            .map(move |at| ZoneSquare {
                map: from.map.clone(),
                at,
            })
            .filter(move |square| search.reach.map_or(true, |reach| reach(square)))
            .filter(move |square| {
                item.is_none()
                    || !self.has_loot_zone("LOOT_CUSTOM", square, YOUR_FOLLOWERS)
                    || match self.loot_zone_of("LOOT_CUSTOM", square) {
                        Some(zone) => custom_takes.get(&zone.id).copied().unwrap_or(true),
                        None => false,
                    }
            })
    }

    /// The kind of zone in reach that an item belongs to: a filter that
    /// takes it, firewood, a corpse, its category, food and at last the
    /// dump. None if there is no such zone. BN searches ten squares around
    /// on every floor.
    pub fn loot_zone_for(&self, item: &LootItem, from: &ZoneSquare) -> Option<String> {
        self.loot_zone_within(
            item,
            ZoneSearch {
                any_floor: true,
                ..ZoneSearch::new(from)
            },
        )
    }

    pub fn loot_zone_within(&self, item: &LootItem, search: ZoneSearch) -> Option<String> {
        if self.loot_zones.is_empty() {
            return None;
        }
        let near = |kind: &str| self.loot_zone_near(kind, search, None);
        if self.loot_zone_near("LOOT_CUSTOM", search, Some(item)) {
            return Some("LOOT_CUSTOM".into());
        }
        let flagged = |flag: &str| {
            let def = self.item_definition(item.item);
            def.is_some_and(|def| def.flags.contains(flag))
        };
        let data = self.map().catalog().loot_catalog().ok()?;
        let (id, category) = self.loot_category(data, item.front);
        let preferred = category.and_then(|category| {
            let mut zones = category.priority.iter();
            let zone = zones.find(|(_, flags)| flags.iter().any(|flag| flagged(flag)));
            zone.map(|(zone, _)| zone.as_str())
        });
        let food = id == "food";
        [
            (flagged("FIREWOOD"), Some("LOOT_WOOD")),
            (item.corpse, Some("LOOT_CORPSE")),
            (true, preferred),
            (true, category.and_then(|category| category.zone.as_deref())),
            (food && item.drink && item.perishable, Some("LOOT_PDRINK")),
            (food && item.drink, Some("LOOT_DRINK")),
            (food && item.perishable, Some("LOOT_PFOOD")),
            (food, Some("LOOT_FOOD")),
            (true, Some("LOOT_DUMP")),
        ]
        .into_iter()
        .filter_map(|(fits, kind)| kind.filter(|_| fits))
        .find(|kind| near(kind))
        .map(str::to_owned)
    }

    fn loot_category<'c>(
        &self,
        data: &'c super::LootCatalog,
        front: Item,
    ) -> (&'c str, Option<&'c super::data::Category>) {
        let def = self.item_definition(front);
        // MELEE_STAT is 5.
        let weapon = def.is_some_and(|def| def.bashing > 5 || def.cutting > 5);
        data.category(self.item_id(front), weapon)
    }

    /// The inventory and loot filters share BN's category rules. A filled
    /// container is listed with its contents, even when it has its own category.
    pub fn inventory_category(&self, id: u64) -> Option<&str> {
        self.inventory_group(id).map(|(key, _)| key)
    }

    /// Where BN lists the category of [`World::inventory_category`].
    pub fn inventory_category_rank(&self, id: u64) -> i64 {
        let rank = || {
            let kind = self.inventory_front(id)?;
            let data = self.map().catalog().loot_catalog().ok()?;
            Some(self.loot_category(data, kind).1?.rank)
        };
        rank().unwrap_or(0)
    }

    /// Translation source of the same BN category shown in the inventory.
    pub fn inventory_category_name(&self, id: u64) -> Option<&str> {
        self.inventory_group(id).map(|(_, name)| name)
    }

    /// Resolve the category id and untranslated name together, including
    /// the category of a filled container's first item.
    pub fn inventory_group(&self, id: u64) -> Option<(&str, &str)> {
        self.inventory_group_for_kind(self.inventory_front(id)?)
    }

    /// The first item of a filled container, or the item itself.
    fn inventory_front(&self, id: u64) -> Option<Item> {
        let kind = self.stored_item(id)?.kind;
        let inside = self
            .contents(id)
            .or_else(|| self.items.cargo.get(&id)?.contents)
            .map(|stack| stack.kind)
            .or_else(|| {
                self.in_wave(crate::gates::ITEMS_EAT_CONTAINED)
                    .then(|| {
                        self.item_definition(kind)
                            .filter(|def| def.container.is_some())?;
                        self.first_nested_kind(id)
                    })
                    .flatten()
            });
        Some(inside.unwrap_or(kind))
    }

    /// The inventory category of an observed item type. A distant bottle
    /// identifies the vessel without revealing the drink inside it.
    pub fn inventory_group_for_kind(&self, kind: Item) -> Option<(&str, &str)> {
        let data = self.map().catalog().loot_catalog().ok()?;
        let (key, category) = self.loot_category(data, kind);
        Some((key, category.map_or(key, |cat| cat.name.as_str())))
    }

    /// Describe one physical item on the map, in the bag or in a vehicle.
    pub fn loot_item(&self, id: u64) -> Option<LootItem> {
        let found = self.instance(id).or_else(|| self.cargo_item(id))?;
        let cargo = || self.items.cargo.get(&id)?.contents;
        let inside = self.contents(id).or_else(cargo);
        let front = inside.map_or(found.kind, |stack| stack.kind);
        let state = self.item_state(id);
        let var = |name: &str| state.and_then(|state| state.vars.get(name)).cloned();
        let plain = |item: Item| {
            let name = self.item_definition(item).map(|def| def.name.clone());
            name.unwrap_or_else(|| self.item_id(item).to_owned())
        };
        let food = self.map().catalog().food_stats(front);
        // The warmth changes how fast food rots, not how old it is now.
        let kept = FoodTemperature {
            storage: FoodStorage::Ambient,
            temperature_c: 18,
            rot_per_hour: 3600,
        };
        let meal = self.food_for_npc(id).or_else(|| self.cargo_food(id, kept));
        let age = match meal.map(|meal| meal.freshness) {
            Some(Freshness::Fresh) => " (fresh)",
            Some(Freshness::GoingBad) => " (old)",
            Some(Freshness::Rotten) => " (rotten)",
            Some(Freshness::Stable | Freshness::Ordinary) | None => "",
        };
        // A dead body that is carried or kept is still a corpse.
        let body = state.and_then(|state| state.corpse.as_ref());
        let own = var("item_label").or_else(|| var("name"));
        let own = own.unwrap_or_else(|| {
            body.map_or_else(|| plain(found.kind), |body| self.corpse_name(&body.monster))
        });
        let name = match inside {
            Some(stack) => format!("{own} ({}{age})", plain(stack.kind)),
            None => own + age,
        };
        let sealed = inside.is_some()
            && self
                .item_definition(found.kind)
                .is_some_and(|def| def.preserves);
        Some(LootItem {
            item: found.kind,
            front,
            name,
            note: var("item_note"),
            corpse: body.is_some(),
            drink: food.is_some_and(|food| food.drink),
            perishable: !sealed && food.is_some_and(|food| food.spoils_seconds > 0),
        })
    }

    /// A corpse is one item in BN and has its own record here.
    pub fn loot_corpse(&self, corpse: &Corpse) -> Option<LootItem> {
        let data = self.map().catalog();
        let item = data.item_kind("corpse")?;
        Some(LootItem {
            item,
            front: item,
            name: self.corpse_name(&corpse.monster),
            note: None,
            corpse: true,
            drink: false,
            perishable: false,
        })
    }

    fn corpse_name(&self, monster: &str) -> String {
        let def = self.map().catalog().monster_definition(monster);
        format!("{} corpse", def.map_or(monster, |def| &def.name))
    }

    /// Search a visible item type or a stock entry without looking up any
    /// physical copy. Its contents, freshness and private notes are unknown.
    pub fn loot_item_type(&self, kind: Item) -> LootItem {
        let data = self.map().catalog();
        let id = self.item_id(kind);
        LootItem {
            item: kind,
            front: kind,
            name: data.item_definition(id).map_or(id, |def| &def.name).into(),
            note: None,
            corpse: false,
            drink: false,
            perishable: false,
        }
    }

    /// Reuse the item search for both lists of an NPC trade. An individual
    /// item may have a note, contents or a custom label. A counted stock
    /// entry identifies only a type, so it has none of those instance fields.
    pub fn trade_filter_matches(
        &self,
        filter: &str,
        id: &str,
        physical: Option<u64>,
        translated: &str,
    ) -> bool {
        let item = if let Some(instance) = physical {
            let Some(item) = self.loot_item(instance) else {
                return false;
            };
            item
        } else {
            let data = self.map().catalog();
            let Some(kind) = data.item_kind(id) else {
                return false;
            };
            self.loot_item_type(kind)
        };
        self.filter_with_aliases(filter, item, translated, &[])
    }

    /// Keep translated names and categories in the same expression as
    /// their originals so that exclusions and combinations work in either
    /// language. Only c: terms search the category.
    pub fn filter_with_aliases(
        &self,
        filter: &str,
        item: LootItem,
        translated: &str,
        categories: &[&str],
    ) -> bool {
        self.filter_with_inventory_names(filter, item, translated, categories, &[])
    }

    /// Include the translated label for each material in m: and M: terms.
    pub fn filter_with_inventory_names(
        &self,
        filter: &str,
        mut item: LootItem,
        translated: &str,
        categories: &[&str],
        materials: &[(&str, &str)],
    ) -> bool {
        if translated != item.name {
            item.name.push('\n');
            item.name.push_str(translated);
        }
        self.filter_with_names(
            filter,
            &item,
            FilterNames {
                categories,
                materials,
            },
        )
    }

    /// item_filter_from_string: terms between commas of which one must
    /// match, and terms after '-' that must not. A letter before ':' asks
    /// for something else than the name: c category, m and M a material or
    /// all of them, q quality, b two terms, d parts, n note, k skill. The
    /// lists of CRT show BN ids, so a name also matches by its id.
    pub fn filter_matches(&self, filter: &str, item: &LootItem) -> bool {
        self.filter_with_names(filter, item, FilterNames::default())
    }

    fn filter_with_names(&self, filter: &str, item: &LootItem, names: FilterNames) -> bool {
        let filter: String = filter.chars().filter(|ch| !"{}".contains(*ch)).collect();
        if filter.is_empty() {
            return true;
        }
        if !filter.contains(',') {
            return match filter.strip_prefix('-') {
                Some(rest) => !self.filter_with_names(rest, item, names),
                None => self.term_matches(&filter, item, names),
            };
        }
        let terms = filter
            .split(',')
            .map(str::trim)
            .filter(|term| !term.is_empty());
        let (without, with): (Vec<_>, Vec<_>) = terms.partition(|term| term.starts_with('-'));
        let takes = |term: &&str| self.filter_with_names(term, item, names);
        // Without any term BN finds nothing, as neither list is used then.
        if with.is_empty() {
            return !without.is_empty() && without.iter().all(takes);
        }
        with.iter().any(takes) && without.iter().all(takes)
    }

    /// Evaluate `filters × items` in row-major order, parallelizing when the
    /// matrix reaches `256` pairs and `opts.threads > 1`.
    pub fn filter_matches_matrix(&self, filters: &[&str], items: &[LootItem]) -> Vec<bool> {
        self.filter_matches_matrix_with_options(
            filters,
            items,
            crate::parallel::Options::new(crate::parallel::PoolKind::Turn),
        )
    }

    #[doc(hidden)]
    pub fn filter_matches_matrix_with_options(
        &self,
        filters: &[&str],
        items: &[LootItem],
        opts: crate::parallel::Options,
    ) -> Vec<bool> {
        let total = filters.len().saturating_mul(items.len());
        if total < 256 || items.is_empty() || opts.threads <= 1 {
            let mut out = Vec::with_capacity(total);
            for &filter in filters {
                for item in items {
                    out.push(self.filter_matches(filter, item));
                }
            }
            return out;
        }
        let cols = items.len();
        crate::parallel::par_map_range(total, opts, |idx| {
            let filter = filters[idx / cols];
            let item = &items[idx % cols];
            self.filter_matches(filter, item)
        })
    }

    fn term_matches(&self, term: &str, item: &LootItem, names: FilterNames) -> bool {
        let catalog: &Catalog = self.map().catalog();
        let id = self.item_id(item.item);
        let def = self.item_definition(item.item);
        let named = |wanted: &str| contains(&item.name, wanted) || contains(id, wanted);
        let Some((before, wanted)) = term.split_once(':') else {
            return named(term);
        };
        let Some(letter) = before.chars().next_back() else {
            return named(term);
        };
        // The names need the data files, which a small test world lacks.
        let data = catalog.loot_catalog().ok();
        let materials = || {
            let ids = def.into_iter().flat_map(|def| &def.materials);
            ids.map(|id| {
                let name = data.and_then(|data| data.materials.get(id));
                contains(name.unwrap_or(id), wanted)
                    || names
                        .materials
                        .iter()
                        .any(|&(key, alias)| key == id && contains(alias, wanted))
            })
        };
        match letter {
            'c' => {
                names.categories.iter().any(|alias| contains(alias, wanted))
                    || data.is_some_and(|data| {
                        let (id, category) = self.loot_category(data, item.front);
                        contains(category.map_or(id, |category| &category.name), wanted)
                    })
            }
            'm' => materials().any(|fits| fits),
            'M' => def.is_some_and(|def| !def.materials.is_empty()) && materials().all(|fits| fits),
            'q' => data
                .zip(catalog.recipe_catalog().ok())
                .is_some_and(|(data, recipes)| {
                    let mut known = data.qualities.iter();
                    known.any(|(quality, name)| {
                        contains(name, wanted) && recipes.quality(id, quality).is_some()
                    })
                }),
            'b' => {
                let Some((first, second)) = wanted.split_once(';') else {
                    return self.filter_with_names(wanted, item, names);
                };
                self.filter_with_names(first, item, names)
                    && self.filter_with_names(second, item, names)
            }
            'd' => {
                let recipes = catalog.recipe_catalog().ok();
                let recipe = recipes.and_then(|recipes| recipes.disassembly(id));
                let mut parts = recipe
                    .into_iter()
                    .flat_map(|recipe| &recipe.requirements.components)
                    .filter_map(|group| group.first());
                parts.any(|part| {
                    let kind = catalog.item_kind(&part.id);
                    let name = kind.and_then(|kind| self.item_definition(kind));
                    contains(name.map_or(&part.id, |def| &def.name), wanted)
                })
            }
            'n' => item
                .note
                .as_ref()
                .is_some_and(|note| contains(note, wanted)),
            'k' => data
                .and_then(|data| data.taught(id))
                .is_some_and(|skill| contains(skill, wanted)),
            _ => named(wanted),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{
        character::{CorpseState, NativeItemState, StartingItem},
        Catalog, MapSpec, Point, Survivor, Wave, World,
    };

    /// An imported corpse that was carried is an item and has no body record.
    /// The loot rules must still take it for a corpse, under the same name.
    #[test]
    fn a_corpse_that_is_an_item_is_a_corpse() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let at = Point { x: 2, y: 0 };
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let state = NativeItemState {
            corpse: Some(CorpseState {
                monster: "mon_zombie".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let item = StartingItem {
            id: "corpse".into(),
            count: 1,
            native: Some(state),
            ..Default::default()
        };
        w.place_bn_stack(at, &[item]).unwrap();
        let id = w.instances().next().unwrap().id;
        let found = w.loot_item(id).unwrap();
        assert!(found.corpse);
        assert_eq!(found.name, "zombie corpse");
    }

    /// What: parallel `filter_matches_matrix_with_options` matches sequential
    /// `filter_matches` bit-for-bit across `T in [1, 2, 7, 32]` and
    /// `DispatchOrder::Reverse` above the 256-pair grain threshold.
    /// Why: `[SAFE-PARALLEL-9]` batches loot-filter matrices deterministically.
    #[test]
    fn filter_matches_matrix_matches_single_thread_across_thread_counts() {
        use crate::parallel::{DispatchOrder, Options, PoolKind};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let mut items = Vec::new();
        for name in ["rock", "rag", "2x4", "bottle_plastic"] {
            let id = w.give_starting_item(data.item_kind(name).unwrap()).unwrap();
            let base = w.loot_item(id).unwrap();
            for _ in 0..8 {
                items.push(base.clone());
            }
        }
        let filters = [
            "rock",
            "-rock",
            "rag, 2x4",
            "m:wood",
            "M:plastic",
            "c:other",
            "rock, bottle",
            "-rag, -2x4",
            "b:bottle;plastic",
        ];
        assert!(filters.len() * items.len() >= 256);
        let baseline = w.filter_matches_matrix_with_options(
            &filters,
            &items,
            Options::new(PoolKind::Turn).with_threads(1),
        );
        for threads in [1, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let got = w.filter_matches_matrix_with_options(
                    &filters,
                    &items,
                    Options::new(PoolKind::Turn)
                        .with_threads(threads)
                        .with_order(order)
                        .with_grain(17),
                );
                assert_eq!(got, baseline, "threads={threads} order={order:?}");
            }
        }
    }
}
