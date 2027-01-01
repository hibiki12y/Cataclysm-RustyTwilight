//! The `description` texts of the data, read on first use. The main load
//! drops them, so no rule and no fingerprint depends on them.
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

use anyhow::Result;
use serde_json::Value;

use super::optional::{self, Layers, Selection};
use super::Catalog;
use crate::{fingerprint::Fingerprint, random::Random};

/// The record groups that share one id space for descriptions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Described {
    Terrain,
    Furniture,
    Monster,
    Item,
}

/// The record groups whose display names are read lazily for translation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Named {
    Quality,
    Material,
    Skill,
    StartLocation,
    Profession,
    Scenario,
    OvermapTerrain,
    Construction,
    NpcClass,
    Faction,
    Ammunition,
    WeaponCategory,
    /// A kind of monsters, as a mission or an achievement counts them.
    Species,
}

/// One translatable string from JSON data, with its optional gettext context.
#[derive(Clone, Debug, Eq, PartialEq)]
struct EntryText {
    text: String,
    context: Option<String>,
}

const RECORDS: Selection = Selection {
    kinds: &[
        "terrain",
        "furniture",
        "MONSTER",
        "field_type",
        "trap",
        "tool_quality",
        "material",
        "skill",
        "start_location",
        "profession",
        "scenario",
        "overmap_terrain",
        "rotatable_symbol",
        "overlay_order",
        "construction_group",
        "construction",
        "npc_class",
        "faction",
        "ammunition_type",
        "weapon_category",
        "SPECIES",
        "MAGAZINE",
        "COMESTIBLE",
        "GENERIC",
        "ARMOR",
        "AMMO",
        "GUN",
        "PET_ARMOR",
        "TOOL",
        "TOOLMOD",
        "TOOL_ARMOR",
        "BOOK",
        "CONTAINER",
        "ENGINE",
        "WHEEL",
        "FUEL",
        "GUNMOD",
        "BATTERY",
        "BIONIC_ITEM",
        "snippet",
        "map_extra",
        "overmap_land_use_code",
    ],
    project: |row| row.pick(|key| wanted(row.kind(), key)).map(Some),
    whole: |mut row| {
        if let Some(members) = row.as_object_mut() {
            let kind = members
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            members.retain(|key, _| wanted(&kind, key));
        }
        row
    },
};

fn wanted(kind: &str, key: &str) -> bool {
    matches!(
        key,
        "type"
            | "id"
            | "ident"
            | "abstract"
            | "copy-from"
            | "name"
            | "description"
            | "intensity_levels"
            | "group"
    ) || matches!(key, "looks_like" | "symbol" | "color" | "snippet_category") && drawn(kind)
        || matches!(
            (kind, key),
            (
                "overmap_terrain",
                "sym" | "color" | "flags" | "land_use_code"
            ) | ("overmap_land_use_code", "sym" | "color")
                | ("map_extra", "sym" | "color" | "looks_like" | "autonote")
                | ("rotatable_symbol", "tuple")
                | ("overlay_order", "overlay_ordering")
                | ("mutation", "flags")
                | ("snippet", "category" | "text")
        )
}

/// The records that have a tile of their own on the map.
fn drawn(kind: &str) -> bool {
    !matches!(
        kind,
        "field_type"
            | "tool_quality"
            | "material"
            | "skill"
            | "start_location"
            | "profession"
            | "scenario"
            | "overmap_terrain"
            | "rotatable_symbol"
            | "construction_group"
            | "construction"
            | "npc_class"
            | "faction"
            | "snippet"
            | "map_extra"
            | "overmap_land_use_code"
    )
}

/// What a tileset without the tile of a record draws.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TileLook {
    /// The tiles that BN tries, the best one first.
    pub tiles: Vec<String>,
    /// The letter if none of them exists.
    pub symbol: Option<char>,
    /// Its BN color name.
    pub color: String,
}

/// Where BN's search for a missing tile stops.
const LOOK_JUMPS: usize = 10;

/// `looks_like` of one record. A copy without its own takes that of its
/// parent, or else the parent. A copied item looks like a real parent first.
fn look(row: &Value, base: Option<&TileLook>, item: bool, real: bool) -> TileLook {
    let mut look = base.cloned().unwrap_or_default();
    if let Some(parent) = row["copy-from"].as_str() {
        if look.tiles.is_empty() || item && real {
            look.tiles = vec![parent.to_owned()];
        }
    }
    if let Some(own) = row["looks_like"].as_str() {
        look.tiles = vec![own.to_owned()];
    }
    look.symbol = symbol(&row["symbol"]).or(look.symbol);
    // Terrain may have one color for each season.
    if let Some(color) = row["color"].as_str().or_else(|| row["color"][0].as_str()) {
        look.color = color.to_owned();
    }
    look
}

/// Follow `looks_like` from record to record.
fn follow_looks(table: &mut BTreeMap<String, TileLook>) {
    let next: BTreeMap<_, _> = table
        .iter()
        .map(|(id, look)| (id.clone(), look.tiles.first().cloned()))
        .collect();
    for (id, look) in table {
        look.tiles.clear();
        let mut name = next[id].as_ref();
        while let Some(tile) = name.filter(|tile| {
            look.tiles.len() < LOOK_JUMPS
                && !tile.is_empty()
                && *tile != id
                && !look.tiles.contains(tile)
        }) {
            look.tiles.push(tile.clone());
            name = next.get(tile).and_then(Option::as_ref);
        }
    }
}

/// What BN writes on the overmap where a map extra stands.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtraLabel {
    pub name: String,
    pub description: String,
    pub symbol: Option<char>,
    /// Its BN color name.
    pub color: String,
    pub sprite: Option<String>,
    /// Whether BN makes the note unless the player turned it off.
    pub autonote: bool,
}

#[derive(Clone, Debug, Default)]
struct OvermapStyle {
    symbol: Option<char>,
    color: String,
    linear: bool,
    no_rotate: bool,
    /// KNOWN_UP and KNOWN_DOWN.
    stairs: [bool; 2],
    /// The use of the land, as the signs of the other map have it.
    land_use: String,
    looks_like: Vec<String>,
}

/// How BN picks the overmap sprite of one terrain type and direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OvermapSprite<'c> {
    /// Tile ids in the order BN tries them. The type itself is the first.
    pub looks: Vec<&'c str>,
    pub turn: OvermapTurn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OvermapTurn {
    /// Counterclockwise quarter turns from the north.
    Quarters(u8),
    /// Roads, rivers and tunnels: neighbours to the north 1, east 2,
    /// south 4 and west 8.
    Links(u8),
}

fn symbol(value: &Value) -> Option<char> {
    value
        .as_str()
        .and_then(|s| s.chars().next())
        .or_else(|| char::from_u32(value.as_u64()?.try_into().ok()?))
}

/// BN's line-drawing IDs encode the connected neighbours. An end is
/// named for the direction the line stops, not the side it connects to.
fn line_symbol(suffix: &str) -> Option<char> {
    Some(match suffix {
        "_ns" | "_end_north" | "_end_south" => '│',
        "_ew" | "_end_east" | "_end_west" => '─',
        "_ne" => '└',
        "_es" => '┌',
        "_sw" => '┐',
        "_wn" => '┘',
        "_nes" => '├',
        "_esw" => '┬',
        "_nsw" => '┤',
        "_new" => '┴',
        "_isolated" | "_nesw" => '┼',
        _ => return None,
    })
}

/// BN `om_lines::all`. An end is named for the side where the line stops.
fn line_links(suffix: &str) -> Option<u8> {
    Some(match suffix {
        "_isolated" => 0,
        "_end_south" => 1,
        "_end_west" => 2,
        "_ne" => 3,
        "_end_north" => 4,
        "_ns" => 5,
        "_es" => 6,
        "_nes" => 7,
        "_end_east" => 8,
        "_wn" => 9,
        "_ew" => 10,
        "_new" => 11,
        "_sw" => 12,
        "_nsw" => 13,
        "_esw" => 14,
        "_nesw" => 15,
        _ => return None,
    })
}

#[derive(Debug, Default)]
pub(crate) struct Descriptions {
    tables: [BTreeMap<String, EntryText>; 4],
    fields: BTreeMap<String, Vec<EntryText>>,
    names: [BTreeMap<String, EntryText>; 13],
    overmap: BTreeMap<String, OvermapStyle>,
    rotations: BTreeMap<char, [char; 4]>,
    looks: BTreeMap<String, TileLook>,
    overlays: BTreeMap<String, i32>,
    mutation_flags: BTreeMap<String, Vec<String>>,
    writings: Writings,
    extras: BTreeMap<String, ExtraLabel>,
    /// The sign and the colour of a use of the land.
    land_uses: BTreeMap<String, (char, String)>,
}

/// The texts that take the place of the description of a single item, such as
/// a note, a newspaper or a printed mug (BN `itype::snippet_category`).
#[derive(Debug, Default)]
struct Writings {
    /// The category of an item type. A list of its own is named after it.
    items: BTreeMap<String, String>,
    /// The ids of a category in their order. BN gives an item no other text.
    categories: BTreeMap<String, Vec<String>>,
    texts: BTreeMap<String, EntryText>,
}

impl Writings {
    /// BN keeps the first text of an id.
    fn add(&mut self, category: &str, entry: &Value) {
        let (Some(id), Some(text)) = (entry["id"].as_str(), entry.get("text").and_then(text_entry))
        else {
            return;
        };
        if let Entry::Vacant(place) = self.texts.entry(id.to_owned()) {
            place.insert(text);
            let ids = self.categories.entry(category.to_owned()).or_default();
            ids.push(id.to_owned());
        }
    }

    fn read(rows: &[Value], items: Vec<Record<'_>>) -> Self {
        let mut all = Self::default();
        for row in rows.iter().filter(|row| row["type"] == "snippet") {
            let category = row["category"].as_str().unwrap_or_default();
            match row["text"].as_array() {
                Some(entries) => entries.iter().for_each(|entry| all.add(category, entry)),
                None => all.add(category, row),
            }
        }
        for (id, _, _, row) in &items {
            for entry in row["snippet_category"].as_array().into_iter().flatten() {
                all.add(&format!("auto:{id}"), entry);
            }
        }
        // As in BN, a child does not take the category of its parent.
        all.items = resolve(items, |row, _| match &row["snippet_category"] {
            Value::String(category) => Some(category.clone()),
            Value::Array(_) => Some(format!("auto:{}", optional::id(row).ok()?)),
            _ => None,
        });
        let used: BTreeSet<_> = all.items.values().collect();
        all.categories.retain(|category, _| used.contains(category));
        let kept: BTreeSet<_> = all.categories.values().flatten().collect();
        all.texts.retain(|id, _| kept.contains(id));
        all
    }
}

/// A plain string, or an object with `str`, `str_sp`, or `male` (professions).
fn text_entry(value: &Value) -> Option<EntryText> {
    let text = value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .or_else(|| {
            let male = value.get("male")?;
            male.as_str()
                .or_else(|| male["str"].as_str())
                .or_else(|| male["str_sp"].as_str())
        })?;
    let context = value["ctxt"]
        .as_str()
        .or_else(|| value.get("male").and_then(|m| m["ctxt"].as_str()))
        .map(str::to_owned);
    Some(EntryText {
        text: text.to_owned(),
        context,
    })
}

/// Apply records as BN does: in load order, a child takes the parent as it is
/// at that moment, and a record that waits for a parent is tried again. What
/// never finds its parent is dropped.
fn resolve<T: Clone>(
    mut waiting: Vec<(String, bool, Option<String>, &Value)>,
    read: impl Fn(&Value, Option<&T>) -> Option<T>,
) -> BTreeMap<String, T> {
    let mut concrete = BTreeMap::<String, Option<T>>::new();
    let mut templates = BTreeMap::<String, Option<T>>::new();
    loop {
        let count = waiting.len();
        let mut later = Vec::new();
        for (id, template, parent, row) in waiting {
            let base = match &parent {
                Some(parent) => match concrete.get(parent).or_else(|| templates.get(parent)) {
                    Some(base) => base.clone(),
                    None => {
                        later.push((id, template, Some(parent.clone()), row));
                        continue;
                    }
                },
                None => None,
            };
            let value = read(row, base.as_ref());
            if template {
                templates.insert(id, value);
            } else {
                concrete.insert(id, value);
            }
        }
        if later.is_empty() || later.len() == count {
            break;
        }
        waiting = later;
    }
    concrete
        .into_iter()
        .filter_map(|(id, value)| Some((id, value?)))
        .collect()
}

/// An id, whether it is abstract, its parent and the record.
type Record<'v> = (String, bool, Option<String>, &'v Value);

impl Descriptions {
    pub(crate) fn load(layers: Layers) -> Result<Self> {
        let (rows, _) = layers.rows_and_base_len(&RECORDS)?;
        Ok(Self::read(&rows))
    }

    fn read(rows: &[Value]) -> Self {
        let mut groups: [Vec<Record>; 6] = Default::default();
        let mut names: [BTreeMap<String, EntryText>; 13] = Default::default();
        let mut construction_groups: BTreeMap<String, EntryText> = BTreeMap::new();
        let mut constructions: Vec<(String, String)> = Vec::new();
        let mut overmap = Vec::new();
        let mut rotations = BTreeMap::new();
        let mut overlays = BTreeMap::new();
        let mut extras = BTreeMap::new();
        let mut land_uses = BTreeMap::new();
        let mut mutation_flags = BTreeMap::new();
        for row in rows {
            match row["type"].as_str() {
                Some("tool_quality") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Quality as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("material") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Material as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("skill") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Skill as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("start_location") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::StartLocation as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("profession") => {
                    let id = row["id"].as_str().or_else(|| row["ident"].as_str());
                    if let (Some(id), Some(entry)) = (id, row.get("name").and_then(text_entry)) {
                        names[Named::Profession as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("scenario") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Scenario as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("rotatable_symbol") => {
                    if let Some(tuple) = row["tuple"]
                        .as_array()
                        .filter(|tuple| matches!(tuple.len(), 2 | 4))
                    {
                        if let Some(chars) = tuple.iter().map(symbol).collect::<Option<Vec<_>>>() {
                            for (n, &ch) in chars.iter().enumerate() {
                                rotations.insert(
                                    ch,
                                    std::array::from_fn(|turns| chars[(n + turns) % chars.len()]),
                                );
                            }
                        }
                    }
                    continue;
                }
                Some("overlay_order") => {
                    for group in row["overlay_ordering"].as_array().into_iter().flatten() {
                        let order = group["order"].as_i64().and_then(|n| i32::try_from(n).ok());
                        let ids = group["id"].as_array().into_iter().flatten();
                        for id in ids.filter_map(Value::as_str) {
                            overlays.extend(order.map(|order| (id.to_owned(), order)));
                        }
                    }
                    continue;
                }
                Some("overmap_terrain") => {
                    let template = row.get("id").is_none();
                    let parent = row["copy-from"].as_str().map(str::to_owned);
                    let ids = row.get("id").unwrap_or(&row["abstract"]);
                    if let Some(id) = ids.as_str() {
                        overmap.push((id.to_owned(), template, parent, row));
                    } else if let Some(ids) = ids.as_array() {
                        for id in ids.iter().filter_map(Value::as_str) {
                            overmap.push((id.to_owned(), template, parent.clone(), row));
                        }
                    }
                    continue;
                }
                Some("construction_group") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        construction_groups.insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("construction") => {
                    if let (Some(id), Some(group)) = (row["id"].as_str(), row["group"].as_str()) {
                        constructions.push((id.to_owned(), group.to_owned()));
                    }
                    continue;
                }
                Some("npc_class") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::NpcClass as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some(kind @ ("ammunition_type" | "weapon_category" | "SPECIES")) => {
                    let table = match kind {
                        "weapon_category" => Named::WeaponCategory,
                        "SPECIES" => Named::Species,
                        _ => Named::Ammunition,
                    };
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[table as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("snippet") => continue,
                Some("map_extra") => {
                    if let Ok(id) = optional::id(row) {
                        let words = |key: &str| {
                            let entry = row.get(key).and_then(text_entry);
                            entry.map_or_else(String::new, |entry| entry.text)
                        };
                        let label = ExtraLabel {
                            name: words("name"),
                            description: words("description"),
                            symbol: symbol(&row["sym"]),
                            color: row["color"].as_str().unwrap_or("white").to_owned(),
                            sprite: row["looks_like"].as_str().map(str::to_owned),
                            autonote: row["autonote"] == true,
                        };
                        extras.insert(id.to_owned(), label);
                    }
                    continue;
                }
                Some("overmap_land_use_code") => {
                    if let (Some(id), Some(sign)) = (row["id"].as_str(), symbol(&row["sym"])) {
                        let color = row["color"].as_str().unwrap_or("white").to_owned();
                        land_uses.insert(id.to_owned(), (sign, color));
                    }
                    continue;
                }
                Some("faction") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Faction as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                _ => {}
            }
            let group = match row["type"].as_str() {
                Some("terrain") => 0,
                Some("furniture") => 1,
                Some("MONSTER") => 2,
                Some("field_type") => 4,
                Some("trap") => 5,
                Some(_) => 3,
                None => continue,
            };
            if let ("mutation", Some(id), Some(flags)) = (
                row["type"].as_str().unwrap_or_default(),
                row["id"].as_str(),
                row["flags"].as_array(),
            ) {
                let flags = flags.iter().filter_map(Value::as_str).map(str::to_owned);
                mutation_flags.insert(id.to_owned(), flags.collect());
            }
            let template = row.get("id").is_none();
            // A record that cannot be read is skipped.
            let Ok(id) = optional::id(row) else { continue };
            let parent = row["copy-from"].as_str().map(str::to_owned);
            groups[group].push((id.to_owned(), template, parent, row));
        }
        let sections = resolve(overmap, |row, base| {
            let (mut name, mut style): (Option<EntryText>, OvermapStyle) =
                base.cloned().unwrap_or_default();
            name = row.get("name").and_then(text_entry).or(name);
            style.symbol = symbol(&row["sym"]).or(style.symbol);
            if let Some(color) = row["color"].as_str() {
                style.color = color.to_owned();
            }
            if let Some(land_use) = row["land_use_code"].as_str() {
                style.land_use = land_use.to_owned();
            }
            if let Some(flags) = row["flags"].as_array() {
                style.linear = flags.iter().any(|flag| flag == "LINEAR");
                style.no_rotate = flags.iter().any(|flag| flag == "NO_ROTATE");
                style.stairs = ["KNOWN_UP", "KNOWN_DOWN"]
                    .map(|stairs| flags.iter().any(|flag| flag == stairs));
            }
            // BN `oter_type_t::load`: a child without its own list looks
            // like its parent first, then like the parent's list.
            match &row["looks_like"] {
                Value::String(one) => style.looks_like = vec![one.clone()],
                Value::Array(all) => {
                    style.looks_like = all
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                }
                _ => {
                    if let Some(parent) = row["copy-from"].as_str() {
                        style.looks_like.insert(0, parent.to_owned());
                    }
                }
            }
            Some((name, style))
        });
        let mut overmap = BTreeMap::new();
        for (id, (name, style)) in sections {
            if let Some(name) = name {
                names[Named::OvermapTerrain as usize].insert(id.clone(), name);
                overmap.insert(id, style);
            }
        }
        for (id, group_id) in constructions {
            if let Some(entry) = construction_groups.get(&group_id) {
                names[Named::Construction as usize].insert(id, entry.clone());
            }
        }
        for (id, entry) in construction_groups {
            names[Named::Construction as usize]
                .entry(id)
                .or_insert(entry);
        }
        let mut looks = BTreeMap::new();
        // Items first: the ids of the map are the more specific ones.
        for group in [3, 2, 5, 1, 0] {
            let templates: BTreeSet<_> = groups[group]
                .iter()
                .filter(|(_, template, ..)| *template)
                .map(|(id, ..)| id.clone())
                .collect();
            let mut table = resolve(groups[group].clone(), |row, base| {
                let parent = row["copy-from"].as_str();
                let real = parent.is_some_and(|parent| !templates.contains(parent));
                Some(look(row, base, group == 3, real))
            });
            follow_looks(&mut table);
            looks.append(&mut table);
        }
        let [terrain, furniture, monsters, items, fields, _] = groups;
        let writings = Writings::read(rows, items.clone());
        let own = |row: &Value, base: Option<&EntryText>| {
            row.get("description")
                .and_then(text_entry)
                .or_else(|| base.cloned())
        };
        let levels = |row: &Value, base: Option<&Vec<EntryText>>| {
            let Some(levels) = row["intensity_levels"].as_array() else {
                return base.cloned();
            };
            let mut names = Vec::<EntryText>::new();
            for (n, level) in levels.iter().enumerate() {
                let name = level
                    .get("name")
                    .and_then(text_entry)
                    .or_else(|| names.last().cloned())
                    .or_else(|| base.and_then(|b| b.get(n).cloned()))?;
                names.push(name);
            }
            Some(names)
        };
        Self {
            tables: [
                resolve(terrain, own),
                resolve(furniture, own),
                resolve(monsters, own),
                resolve(items, own),
            ],
            fields: resolve(fields, levels),
            names,
            overmap,
            rotations,
            looks,
            overlays,
            mutation_flags,
            writings,
            extras,
            land_uses,
        }
    }

    fn overmap_display(&self, id: &str) -> Option<(&str, char, &str)> {
        let mut base = id;
        loop {
            if let Some((key, style)) = self.overmap.get_key_value(base) {
                let suffix = &id[base.len()..];
                let ch = if style.linear {
                    line_symbol(suffix).or(style.symbol).unwrap_or('│')
                } else {
                    let ch = style.symbol.unwrap_or('?');
                    let turns = match suffix {
                        "_east" => 1,
                        "_south" => 2,
                        "_west" => 3,
                        _ => 0,
                    };
                    self.rotations.get(&ch).map_or(ch, |symbols| symbols[turns])
                };
                return Some((key, ch, &style.color));
            }
            base = base.rsplit_once('_')?.0;
        }
    }

    fn overmap_sprite(&self, id: &str) -> Option<OvermapSprite<'_>> {
        let (key, ..) = self.overmap_display(id)?;
        let style = &self.overmap[key];
        let suffix = &id[key.len()..];
        let turn = if style.linear {
            OvermapTurn::Links(line_links(suffix).unwrap_or(5))
        } else {
            OvermapTurn::Quarters(match suffix {
                _ if style.no_rotate => 0,
                "_west" => 1,
                "_south" => 2,
                "_east" => 3,
                _ => 0,
            })
        };
        let mut looks = Vec::new();
        self.overmap_looks(key, 10, &mut looks);
        Some(OvermapSprite { looks, turn })
    }

    /// BN `cata_tiles::find_tile_looks_like` for overmap terrain. Every
    /// jump and every alternative uses up the same limit.
    fn overmap_looks<'c>(&'c self, id: &'c str, limit: usize, looks: &mut Vec<&'c str>) {
        if limit == 0 {
            return;
        }
        if !looks.contains(&id) {
            looks.push(id);
        }
        let Some(style) = self.overmap.get(id) else {
            return;
        };
        for (used, next) in style.looks_like.iter().enumerate().take(limit) {
            if !looks.contains(&next.as_str()) {
                self.overmap_looks(next, limit - used - 1, looks);
            }
        }
    }
}

impl Catalog {
    /// Read once. A failed read leaves empty tables, so a picture does not
    /// read the disk again.
    fn descriptions(&self) -> &Descriptions {
        self.descriptions.get_or_init(|| {
            self.source()
                .and_then(|root| Descriptions::load(Layers::Disk(root, &self.mod_files)).ok())
                .unwrap_or_default()
        })
    }

    /// The English description of a record. None without a text.
    pub fn description(&self, of: Described, id: &str) -> Option<&str> {
        self.description_entry(of, id).map(|(text, _)| text)
    }

    /// The English description and optional gettext context of a record.
    pub fn description_entry(&self, of: Described, id: &str) -> Option<(&str, Option<&str>)> {
        let entry = self.descriptions().tables[of as usize].get(id)?;
        (!entry.text.is_empty()).then_some((entry.text.as_str(), entry.context.as_deref()))
    }

    /// The text on one item of this type, in place of the description. `known`
    /// is the id that the item brings along. Without one, `key` picks a text:
    /// the same key always gets the same one, and it changes for few keys when
    /// the data gains or loses a text.
    pub fn writing(&self, item: &str, known: Option<&str>, key: u64) -> Option<&str> {
        self.snippet(self.snippet_of(item, known, key)?)
    }

    /// The text of this id, if items can carry it.
    pub fn snippet(&self, id: &str) -> Option<&str> {
        Some(self.descriptions().writings.texts.get(id)?.text.as_str())
    }

    /// Two copies of this item can carry different texts. Trading must
    /// keep them distinct even when the current survivor cannot read.
    pub(crate) fn has_variable_writing(&self, item: &str) -> bool {
        let all = &self.descriptions().writings;
        all.items
            .get(item)
            .and_then(|key| all.categories.get(key))
            .is_some_and(|ids| ids.len() > 1)
    }

    /// The id of the text that [`Self::writing`] gives.
    pub fn snippet_of<'c>(
        &'c self,
        item: &str,
        known: Option<&'c str>,
        key: u64,
    ) -> Option<&'c str> {
        let all = &self.descriptions().writings;
        match known {
            Some(id) => all.texts.contains_key(id).then_some(id),
            None => {
                let ids = all.categories.get(all.items.get(item)?)?;
                let roll = |id: &&String| {
                    let mut hash = Fingerprint::new();
                    hash.record(&(key, id)).ok()?;
                    Some(Random(hash.finish()).next())
                };
                ids.iter().max_by_key(roll).map(String::as_str)
            }
        }
    }

    /// Every text that [`Self::writing`] can give.
    pub fn writings(&self) -> impl Iterator<Item = &str> {
        let texts = self.descriptions().writings.texts.values();
        texts.map(|entry| entry.text.as_str())
    }

    /// The English name of a field at this intensity, from 1.
    pub fn field_level_name(&self, id: &str, intensity: u8) -> Option<&str> {
        self.field_level_entry(id, intensity).map(|(text, _)| text)
    }

    /// The English name and optional gettext context of a field at this intensity.
    pub fn field_level_entry(&self, id: &str, intensity: u8) -> Option<(&str, Option<&str>)> {
        let levels = self.descriptions().fields.get(id)?;
        let level = usize::from(intensity.checked_sub(1)?).min(levels.len().checked_sub(1)?);
        let entry = &levels[level];
        Some((entry.text.as_str(), entry.context.as_deref()))
    }

    /// Lazy BN display name and optional gettext context for a record id.
    pub fn display_name_entry(&self, kind: Named, id: &str) -> Option<(&str, Option<&str>)> {
        let entry = self.descriptions().names[kind as usize].get(id)?;
        (!entry.text.is_empty()).then_some((entry.text.as_str(), entry.context.as_deref()))
    }

    /// The ids of all records that have a display name of this kind.
    pub fn display_name_ids(&self, kind: Named) -> impl Iterator<Item = &str> {
        let names = self.descriptions().names[kind as usize].keys();
        names.map(String::as_str)
    }

    /// The ids of all records that have a description of this kind.
    pub fn description_ids(&self, of: Described) -> impl Iterator<Item = &str> {
        let texts = self.descriptions().tables[of as usize].keys();
        texts.map(String::as_str)
    }

    /// How to draw terrain, furniture, a trap, a monster or an item for a
    /// tileset that lacks it.
    pub fn tile_look(&self, id: &str) -> Option<&TileLook> {
        self.descriptions().looks.get(id)
    }

    /// What has no place of its own lies on top.
    pub const TOP_OVERLAY: i32 = 9999;

    /// The place of a mutation or implant in the picture of a person. The
    /// lowest is drawn first, as in BN `get_overlay_order_of_mutation`.
    pub fn overlay_order(&self, id: &str) -> i32 {
        self.descriptions()
            .overlays
            .get(id)
            .copied()
            .unwrap_or(Self::TOP_OVERLAY)
    }

    /// The types and then the flags of a mutation, by which BN picks the color
    /// of its overlay.
    pub fn overlay_kinds(&self, id: &str) -> Vec<String> {
        let types = self.mutation(id).into_iter().flat_map(|m| &m.types);
        let flags = self.descriptions().mutation_flags.get(id);
        types.chain(flags.into_iter().flatten()).cloned().collect()
    }

    /// The named terrain ID, oriented symbol and BN color for a generated
    /// overmap tile. Explicit section IDs take precedence over suffixes.
    pub fn overmap_display(&self, id: &str) -> Option<(&str, char, &str)> {
        self.descriptions().overmap_display(id)
    }

    /// The words and the sign of a map extra.
    pub fn extra_label(&self, id: &str) -> Option<&ExtraLabel> {
        self.descriptions().extras.get(id)
    }

    /// The words of every map extra.
    pub fn extra_labels(&self) -> impl Iterator<Item = &ExtraLabel> {
        self.descriptions().extras.values()
    }

    /// Whether BN knows stairs up and down on this overmap tile.
    pub fn overmap_stairs(&self, id: &str) -> [bool; 2] {
        let texts = self.descriptions();
        texts
            .overmap_display(id)
            .map_or([false; 2], |(key, ..)| texts.overmap[key].stairs)
    }

    /// The sign and the colour that BN draws for the use of the land.
    pub fn overmap_land_use(&self, id: &str) -> Option<(char, &str)> {
        let texts = self.descriptions();
        let (key, ..) = texts.overmap_display(id)?;
        let (sign, color) = texts.land_uses.get(&texts.overmap[key].land_use)?;
        Some((*sign, color))
    }

    /// The tile ids and the direction BN draws on its overmap.
    pub fn overmap_sprite(&self, id: &str) -> Option<OvermapSprite<'_>> {
        self.descriptions().overmap_sprite(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Starting missions point at individual sections. Resolve a shared
    /// name and its translation context through both IDs of a child record.
    #[test]
    fn starting_mission_sections_inherit_the_terrain_name() {
        let all = Descriptions::read(&[
            json!({"type": "overmap_terrain", "id": ["pad_ne", "pad_se"], "copy-from": "pad"}),
            json!({"type": "overmap_terrain", "abstract": "pad", "name": {"str": "helipad", "ctxt": "place"}}),
            json!({"type": "overmap_terrain", "id": "pad_nw", "copy-from": "pad", "name": "tower"}),
        ]);
        let sections = &all.names[Named::OvermapTerrain as usize];
        assert_eq!(sections["pad_ne"].text, "helipad");
        assert_eq!(sections["pad_se"].context.as_deref(), Some("place"));
        assert_eq!(sections["pad_nw"].text, "tower");
        assert!(!sections.contains_key("pad"));
    }

    /// The sign for the use of the land belongs to the terrain, a child record
    /// inherits it, and terrain without one has none. A wrong record would put
    /// a false letter on the map.
    #[test]
    fn land_use_signs_are_inherited() {
        let all = Descriptions::read(&[
            json!({"type":"overmap_land_use_code","id":"","sym":35,"color":"white"}),
            json!({"type":"overmap_land_use_code","id":"forest","sym":70,"color":"green_yellow"}),
            json!({"type":"overmap_terrain","id":"wood","name":"wood","land_use_code":"forest"}),
            json!({"type":"overmap_terrain","id":"thick","copy-from":"wood"}),
            json!({"type":"overmap_terrain","id":"road","name":"road"}),
        ]);
        let sign = |id: &str| all.land_uses.get(&all.overmap[id].land_use).unwrap();
        assert_eq!(sign("thick"), &('F', "green_yellow".to_owned()));
        assert_eq!(sign("road").0, '#');
    }

    /// The overmap sprite of a rotated building, a road and a child record.
    /// BN turns buildings counterclockwise and names a road end for the
    /// side where it stops, so check both against `om_lines::all`.
    #[test]
    fn overmap_sprites_turn_and_fall_back_as_in_bn() {
        let all = Descriptions::read(&[
            json!({"type":"overmap_terrain","id":"shop","name":"shop","sym":"S","color":"red"}),
            json!({"type":"overmap_terrain","id":"shop_2","copy-from":"shop"}),
            json!({"type":"overmap_terrain","id":"shop_3","copy-from":"shop_2","looks_like":["mall","shop"]}),
            json!({"type":"overmap_terrain","id":"field","name":"field","sym":".","color":"brown","flags":["NO_ROTATE"]}),
            json!({"type":"overmap_terrain","id":"road","name":"road","color":"dark_gray","flags":["LINEAR"]}),
        ]);
        let sprite = |id| all.overmap_sprite(id).unwrap();
        assert_eq!(sprite("shop_2_east").looks, ["shop_2", "shop"]);
        assert_eq!(sprite("shop_2_east").turn, OvermapTurn::Quarters(3));
        assert_eq!(sprite("shop_west").turn, OvermapTurn::Quarters(1));
        assert_eq!(sprite("shop_3_north").looks, ["shop_3", "mall", "shop"]);
        assert_eq!(sprite("field").turn, OvermapTurn::Quarters(0));
        assert_eq!(sprite("road_ew").turn, OvermapTurn::Links(10));
        assert_eq!(sprite("road_end_north").turn, OvermapTurn::Links(4));
        assert!(all.overmap_sprite("nowhere").is_none());
    }

    /// A tileset without a tile draws the one of `looks_like`. A record
    /// without that key takes its parent's, or else the parent; an item that
    /// copies a real item looks like it. Follow the names to their end, also
    /// in a circle, and keep the letter and the color of the parent.
    #[test]
    fn missing_tiles_follow_looks_like_as_in_bn() {
        let all = Descriptions::read(&[
            json!({"type":"terrain","id":"t_base","symbol":".","color":"brown"}),
            json!({"type":"terrain","id":"t_copy","copy-from":"t_base"}),
            json!({"type":"terrain","id":"t_far","looks_like":"t_copy","symbol":"#",
                "color":["red","blue","green","white"]}),
            json!({"type":"furniture","id":"f_a","looks_like":"f_b"}),
            json!({"type":"furniture","id":"f_b","looks_like":"f_a"}),
            json!({"type":"TOOL","abstract":"lamp","looks_like":"candle"}),
            json!({"type":"TOOL","id":"lamp_off","copy-from":"lamp"}),
            json!({"type":"TOOL","id":"lamp_on","copy-from":"lamp_off"}),
        ]);
        for (id, tiles) in [
            ("t_base", &[][..]),
            ("t_copy", &["t_base"]),
            ("t_far", &["t_copy", "t_base"]),
            ("f_a", &["f_b"]),
            ("lamp_off", &["candle"]),
            ("lamp_on", &["lamp_off", "candle"]),
        ] {
            assert_eq!(all.looks[id].tiles, tiles, "{id}");
        }
        let copy = &all.looks["t_copy"];
        assert_eq!((copy.symbol, copy.color.as_str()), (Some('.'), "brown"));
        assert_eq!(all.looks["t_far"].color, "red");
        assert!(!all.looks.contains_key("lamp"));
    }

    /// Rotate both two- and four-way symbols after resolving templates.
    /// Explicit section IDs such as road_ne must win over a line's suffix.
    #[test]
    fn overmap_symbols_follow_sections_rotations_and_connections() {
        let all = Descriptions::read(&[
            json!({"type":"overmap_terrain","id":["ramp","ramp_roof"],"copy-from":"bridge","sym":"^"}),
            json!({"type":"overmap_terrain","abstract":"bridge","sym":"│","color":"white","name":"bridge"}),
            json!({"type":"overmap_terrain","id":"under","copy-from":"bridge","color":"blue"}),
            json!({"type":"overmap_terrain","id":"road","name":"road","color":"dark_gray","flags":["LINEAR"]}),
            json!({"type":"overmap_terrain","id":"road_ne","name":"junction","color":"yellow","sym":"+"}),
            json!({"type":"rotatable_symbol","tuple":["│","─"]}),
            json!({"type":"rotatable_symbol","tuple":["<","^",">","v"]}),
        ]);
        for (id, key, glyph, color) in [
            ("ramp_south", "ramp", 'v', "white"),
            ("ramp_roof_west", "ramp_roof", '<', "white"),
            ("under_east", "under", '─', "blue"),
            ("under_south", "under", '│', "blue"),
            ("road_end_west", "road", '─', "dark_gray"),
            ("road_nsw", "road", '┤', "dark_gray"),
            ("road_ne", "road_ne", '+', "yellow"),
        ] {
            assert_eq!(all.overmap_display(id), Some((key, glyph, color)), "{id}");
        }
        assert_eq!(all.overmap_display("bridge"), None);
        assert_eq!(all.overmap_display("unregistered"), None);
    }

    /// Which text a single item gets: the one that it brings along, or one of
    /// its type that depends on nothing but the key. An item that was made
    /// before a new text came into the data must mostly keep its own, because
    /// no save says which one it was. A child has no texts of its parent, as
    /// in BN. How: read small records twice, the second time with one more text.
    #[test]
    fn an_item_keeps_its_own_text() {
        let list = |ids: std::ops::Range<u32>| -> Vec<Value> {
            ids.map(|n| json!({"id": format!("n{n}"), "text": format!("text {n}")}))
                .collect()
        };
        let read = |last| {
            let rows = [
                json!({"type": "snippet", "category": "note", "text": list(0..last)}),
                json!({"type": "snippet", "category": "other", "id": "x", "text": "unused"}),
                json!({"type": "GENERIC", "id": "paper", "snippet_category": "note"}),
                json!({"type": "GENERIC", "id": "copy", "copy-from": "paper"}),
                json!({"type": "GENERIC", "id": "mug", "copy-from": "paper",
                    "snippet_category": [{"id": "cat", "text": "A cat."}, "no id"]}),
            ];
            let data = Catalog::from_json(
                r#"{"type":"terrain","id":"t_a","name":"a","symbol":".","move_cost":2}"#,
            )
            .unwrap();
            data.descriptions.set(Descriptions::read(&rows)).unwrap();
            data
        };
        let (old, new) = (read(9), read(10));
        let text = |data: &Catalog, key| data.writing("paper", None, key).unwrap().to_owned();
        let picked: BTreeSet<_> = (0..400).map(|key| text(&old, key)).collect();
        assert_eq!(picked.len(), 9);
        let moved = (0..400).filter(|&key| text(&old, key) != text(&new, key));
        assert!((20..70).contains(&moved.clone().count()));
        assert!(moved.into_iter().all(|key| text(&new, key) == "text 9"));
        assert_eq!(old.writing("paper", Some("n3"), 7), Some("text 3"));
        assert_eq!(old.writing("mug", None, 7), Some("A cat."));
        for (item, known) in [("copy", None), ("paper", Some("gone")), ("rock", None)] {
            assert_eq!(old.writing(item, known, 7), None);
        }
        assert_eq!(old.writings().count(), 10);
    }

    /// A child takes the text of its parent as it is when the child is loaded,
    /// and a bad chain does not spoil a good record. Small records, no files.
    #[test]
    fn descriptions_follow_the_load_order() {
        let row = |id: &str, more: Value| {
            let mut row = json!({"type": "terrain", "id": id});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let rows = [
            row("t_a", json!({"description": "old"})),
            row("t_early", json!({"copy-from": "t_a"})),
            row("t_a", json!({"copy-from": "t_a", "description": "new"})),
            row("t_late", json!({"copy-from": "t_a"})),
            row("t_lost", json!({"copy-from": "t_nothing"})),
            row("t_c", json!({"copy-from": "t_d"})),
            row("t_d", json!({"copy-from": "t_c"})),
            row(
                "t_tuba",
                json!({"description": {"str": "object", "ctxt": "musical"}}),
            ),
            json!({"type": "field_type", "id": "fd_x", "intensity_levels":
                [{"name": "thin"}, {"name": {"str": "thick", "ctxt": "fog"}}, {}]}),
            json!({"type": "tool_quality", "id": "CUT", "name": {"str": "cutting", "ctxt": "tool quality name"}}),
            json!({"type": "construction_group", "id": "cg_a", "name": "Build Wall"}),
            json!({"type": "construction", "id": "constr_wall", "group": "cg_a"}),
        ];
        let all = Descriptions::read(&rows);
        let terrain = &all.tables[0];
        assert_eq!(terrain["t_early"].text, "old");
        assert_eq!(terrain["t_late"].text, "new");
        assert_eq!(terrain["t_tuba"].text, "object");
        assert_eq!(terrain["t_tuba"].context.as_deref(), Some("musical"));
        assert!(!terrain.contains_key("t_lost") && !terrain.contains_key("t_c"));
        assert_eq!(
            all.fields["fd_x"]
                .iter()
                .map(|e| (e.text.as_str(), e.context.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("thin", None),
                ("thick", Some("fog")),
                ("thick", Some("fog"))
            ]
        );
        assert_eq!(
            all.names[Named::Quality as usize]["CUT"],
            EntryText {
                text: "cutting".into(),
                context: Some("tool quality name".into()),
            }
        );
        assert_eq!(
            all.names[Named::Construction as usize]["constr_wall"].text,
            "Build Wall"
        );
        let empty = Catalog::from_json(
            r#"{"type":"terrain","id":"t_a","name":"a","symbol":".","move_cost":2,"description":"x"}"#,
        );
        if let Ok(empty) = empty {
            assert_eq!(empty.description(Described::Terrain, "t_a"), None);
        }
    }
}
