//! The name of one physical item, which can differ from that of its type.

#[cfg(test)]
mod gaps;
mod korean;

use crt_core::{vehicles::Vehicle, StoppedTool, ToolStop};
use std::{borrow::Cow, fmt};

use crt_core::{
    annotations::Writing,
    community::{Piece, Speech},
    BodySite, Catalog, Described, Item, ItemDefinition, ItemInstance, MonsterDefinition, Named,
    World,
};
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name,
    marks::Tone,
    screen::{turns, unprintable},
    Language, View,
};
use crate::{
    messages::Message,
    mission::Mission,
    translate::{Text, Tongue},
};

/// A BN save can hold a megabyte of text. No line shows more letters.
const LETTERS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ItemName {
    name: String,
    /// The time left and the sign of a note. They stay when the name is cut.
    tail: String,
}

impl fmt::Display for ItemName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", self.name, self.tail)
    }
}

impl ItemName {
    fn plain(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            tail: String::new(),
        }
    }

    /// The name of a vessel stands in brackets behind that of its drink.
    pub fn fill(&mut self, drink: &str) {
        self.name = format!("{drink} ({})", self.name);
    }

    /// The number of things inside a container.
    pub fn hold(&mut self, language: Language, items: usize) {
        self.name = language
            .text(
                &format!("{} {items} 개", self.name),
                &format!("{} with {items} items", self.name),
            )
            .to_owned();
    }

    /// BN writes the number of equal items before their name.
    pub fn count(&mut self, copies: usize) {
        if copies > 1 {
            self.name.insert_str(0, &format!("{copies} "));
        }
    }

    pub fn width(&self) -> usize {
        self.name.width() + self.tail.width()
    }

    pub fn fit(&self, room: usize) -> String {
        match room.checked_sub(self.tail.width()) {
            Some(space) if space > 0 => format!("{}{}", fit_name(&self.name, space), self.tail),
            _ => fit_name(&self.to_string(), room),
        }
    }
}

/// Text that a player wrote in BN, on one line. None if it is blank.
fn written(text: &str) -> Option<String> {
    let line: String = text
        .chars()
        .take(LETTERS)
        .filter(|&ch| !turns(ch))
        .map(|ch| if unprintable(ch) { ' ' } else { ch })
        .collect();
    Some(line.trim().to_owned()).filter(|line| !line.is_empty())
}

/// BN's `+1` for the mods inside a tool, and `(UPS)` if one of them asks for
/// that power.
fn mods_tail(world: &World, id: u64) -> String {
    let parts = world.toolmods(id);
    if parts.is_empty() {
        return String::new();
    }
    let data = world.map().catalog();
    let ups = parts.iter().any(|part| {
        let def = data.item_definition(&part.id);
        def.is_some_and(|def| def.flags.contains("USE_UPS"))
    });
    format!("+{}{}", parts.len(), if ups { " (UPS)" } else { "" })
}

/// The label of an item or of a switched-off robot. As in BN item::tname it
/// takes the place of the type name in every list, so a search and the order
/// by name have to use it as well.
pub(crate) fn label(world: &World, id: u64) -> Option<String> {
    let state = world.item_state(id);
    // BN names an unfinished item before it looks for a label.
    if state.is_some_and(|s| s.craft.is_some()) {
        return None;
    }
    let item = state.and_then(|s| s.label());
    let robot = world.robot_item(id).and_then(|s| s.label.as_deref());
    [item, robot].into_iter().flatten().find_map(written)
}

/// BN's own Korean of a sentence from its data.
pub(crate) fn bn_message(text: &str) -> Option<&'static str> {
    korean::message(text)
}

/// The name of an item inside a message. The log keeps both languages, so its
/// Korean must not wait for the translation files of a player.
pub(crate) fn said_name<'a>(language: Language, world: &'a World, kind: Item) -> &'a str {
    if matches!(language, Language::Ko) {
        korean_item_alias(world, kind)
    } else {
        language.item_name_of(world, kind)
    }
}

/// The languages of a message, with the Korean names that are built in.
pub(crate) fn said_languages() -> [Language; 2] {
    [Tongue::bundled_korean(), Language::En]
}

/// What the reader of a text calls a resident.
pub(crate) type Called<'a> = &'a dyn Fn(&str) -> String;

/// The name of a resident for the Korean and the English line of a message.
pub(crate) fn resident_names(world: &World, name: &str) -> [String; 2] {
    [Language::Ko, Language::En].map(|language| language.resident_name(world, name).to_owned())
}

/// BN has a sentence for this end of a tool. The message log says it.
fn worded(game: &Mission, stop: &StoppedTool) -> bool {
    let data = game.world.map().catalog();
    let def = data.item_definition(&stop.item);
    let said = matches!(
        stop.cause,
        ToolStop::Water | ToolStop::Rain | ToolStop::Wind
    );
    game.scenario_world() && (said || def.is_some_and(|def| def.revert_message.is_some()))
}

/// What `item::process_extinguish` and `item::revert` print of the carried
/// tools that went out after `turn`.
pub(super) fn went_out(game: &Mission, turn: u64) -> Vec<Message> {
    let world = &game.world;
    let data = world.map().catalog();
    let mut lines = Vec::new();
    let stops = world.stopped_tools().iter();
    for stop in stops.filter(|it| it.turn > turn && worded(game, it)) {
        let Some(kind) = data.item_kind(&stop.item) else {
            continue;
        };
        let quenched = match stop.cause {
            ToolStop::Water => Some((
                "%s(이)가 물에 젖어 꺼졌습니다.",
                "Your %s is quenched by water.",
            )),
            ToolStop::Rain => Some((
                "%s(이)가 비에 젖어 꺼졌습니다.",
                "Your %s is quenched by precipitation.",
            )),
            ToolStop::Wind => Some((
                "%s(이)가 바람에 꺼졌습니다.",
                "Your %s is blown out by the wind.",
            )),
            ToolStop::Empty | ToolStop::Auto => None,
        };
        let own = data.item_definition(&stop.item);
        let own = own.and_then(|def| def.revert_message.as_deref());
        let own = own.map(|text| (korean::message(text).unwrap_or(text), text));
        for (ko, en) in quenched.into_iter().chain(own) {
            let said = |language, text| {
                crate::translate::format_printf(text, &[said_name(language, world, kind)])
            };
            lines.push(Message::new(
                Tone::Plain,
                &said(Language::Ko, ko),
                &said(Language::En, en),
            ));
        }
    }
    lines
}

/// Keep the Korean name of starter gear searchable even when reloading
/// a filtered inventory without the original player's language files.
pub(crate) fn korean_item_alias<'a>(world: &'a World, kind: Item) -> &'a str {
    let active = crate::translate::Tongue::message_korean();
    let translated = active.item_name_of(world, kind);
    let english = Language::En.item_name_of(world, kind);
    if translated != english {
        return translated;
    }
    let name = Language::Ko.item_name_of(world, kind);
    let context = world
        .item_definition(kind)
        .and_then(|def| def.name_context.as_deref());
    korean::name_group("item", context)
        .and_then(|group| korean::creation(group, name, false))
        .unwrap_or(name)
}

impl Language {
    fn catalog_name_fallback<'a>(self, kind: &str, raw: &'a str, context: Option<&str>) -> &'a str {
        korean::name_group(kind, context)
            .map_or(raw, |group| self.creation_fallback(group, raw, false))
    }

    /// A text of the data on a sign, a wall or the screen of a terminal.
    pub(crate) fn written(self, raw: &str) -> String {
        let text = self.creation_description("snippet", raw, None, false);
        if text != raw {
            return text;
        }
        self.radio_archive(raw).to_owned()
    }

    /// The same with its tags filled in. Every language has the same names.
    pub(crate) fn writing(self, writing: &Writing) -> String {
        writing.fill(&self.written(&writing.source), None)
    }

    /// The description of a single item: what is written on it, or else the
    /// words for its type. `world` is a copy of the game beyond the edge.
    pub(crate) fn item_description(
        self,
        game: &Mission,
        world: &World,
        it: ItemInstance,
    ) -> Option<String> {
        if let Some(text) = world.item_writing(it.id, game.seed().unwrap_or(0)) {
            return Some(self.written(text));
        }
        let id = world.item_id(it.kind);
        self.catalog_description(world.map().catalog(), Described::Item, id)
    }

    /// A text of the snippets `radio_archive`, as the message log keeps it.
    pub(super) fn radio_archive(self, text: &str) -> &str {
        if !self.korean() {
            return text;
        }
        korean::creation("radio", text, false).unwrap_or(text)
    }

    pub(super) fn creation_fallback<'a>(self, group: &str, raw: &'a str, female: bool) -> &'a str {
        if matches!(self, Self::Loaded(tongue) if tongue.survivor_names) {
            return korean::creation(group, raw, female).unwrap_or(raw);
        }
        raw
    }

    /// The words of a tile for the sound of a blow. BN's Korean is built in,
    /// and only a sound that BN does not have stays as its mod wrote it.
    pub(super) fn sound(self, raw: &str) -> String {
        self.translate_inline_owned(raw, None, None, korean::creation("sound", raw, false))
    }

    /// Prefer gender-specific gettext entries, then uncategorized ones. The
    /// resolved title includes inherited names and may differ by gender.
    pub(super) fn profession_title(self, raw: &str, female: bool) -> &str {
        let context = if female {
            "profession_female"
        } else {
            "profession_male"
        };
        self.lookup_inline(raw, Some(context), None)
            .or_else(|| self.lookup_inline(raw, None, None))
            .unwrap_or_else(|| self.creation_fallback("profession", raw, female))
    }

    /// The files of the language, then the built-in Korean names, then English.
    pub(super) fn item_name(self, def: &ItemDefinition) -> &str {
        self.item_name_count(def, 1)
    }

    /// Quantity-aware item name lookup (uses gettext plural forms when loaded).
    pub(super) fn item_name_count(self, def: &ItemDefinition, count: u64) -> &str {
        if def.id == "generic_folded_vehicle" {
            return self.text("접은 차량", "folded vehicle");
        }
        let text = Text {
            context: def.name_context.as_deref(),
            one: &def.name,
        };
        // BN asks the plural getter with the displayed quantity.
        let translated = self.find(&text, Some(count)).map(|name| {
            let end = name.char_indices().nth(LETTERS);
            &name[..end.map_or(name.len(), |(at, _)| at)]
        });
        if let Some(name) =
            translated.filter(|name| !name.trim().is_empty() && !name.chars().any(unprintable))
        {
            return name;
        }
        let built_in = (self.korean() && text.context.is_none())
            .then(|| korean::ITEMS.iter().find(|(id, _)| *id == def.id))
            .flatten();
        if let Some(&(_, name)) = built_in {
            return name;
        }
        let name = self.catalog_name_fallback("item", &def.name, text.context);
        if count != 1 && name == def.name {
            if let Some(plural) = def.name_plural.as_deref() {
                return plural;
            }
        }
        name
    }

    /// Resolve a BN item id into its localized display name.
    pub(crate) fn item_name_by_id<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        data.item_definition(id)
            .map_or(id, |def| self.item_name(def))
    }

    /// Resolve a concrete [`Item`] variant into its localized display name.
    pub(crate) fn item_name_of<'a>(self, world: &'a World, kind: Item) -> &'a str {
        match kind {
            Item::Battery => self.text("배터리", "Battery"),
            Item::Bandage => self.text("붕대", "Bandages"),
            Item::Bat => self.text("야구 방망이", "Bat"),
            Item::Cudgel => self.text("곤봉", "Cudgel"),
            Item::Flail => self.text("도리깨", "Flail"),
            Item::Jacket => self.text("재킷", "Jacket"),
            Item::Kevlar => self.text("케블라 조끼", "Kevlar vest"),
            Item::Dynamic(_) => world
                .item_definition(kind)
                .map_or(world.item_id(kind), |def| self.item_name(def)),
        }
    }

    /// The name of so many items in the plural form of BN.
    pub(super) fn counted_item(self, world: &World, kind: Item, count: u64) -> String {
        let def = world.item_definition(kind);
        let Some(def) = def.filter(|_| matches!(kind, Item::Dynamic(_))) else {
            return self.item_name_of(world, kind).to_owned();
        };
        let name = self.item_name_count(def, count);
        // `translation::deserialize` adds an "s" to a name without a plural.
        let plain = !self.korean() && count != 1 && def.name_plural.is_none();
        let ending = if plain && name == def.name { "s" } else { "" };
        format!("{name}{ending}")
    }

    /// Localized monster name: PO/MO catalog -> built-in Korean fallback -> EN.
    pub(crate) fn monster_name(self, def: &MonsterDefinition) -> &str {
        if let Some(found) = self.lookup_inline(&def.name, def.name_context.as_deref(), Some(1)) {
            return found;
        }
        if self.korean() && def.name_context.is_none() {
            let ko = match def.id.as_str() {
                "mon_zombie_prisoner" => Some("죄수 좀비"),
                "mon_broken_cyborg" => Some("고장 난 사이보그"),
                "mon_dog_pup" => Some("강아지"),
                "mon_rabbit" => Some("토끼"),
                "mon_zombie" => Some("좀비"),
                "mon_zombie_child" => Some("어린이 좀비"),
                "mon_zombie_rot" => Some("부패한 좀비"),
                "mon_zombie_tough" => Some("강인한 좀비"),
                "mon_dog" => Some("개"),
                "mon_cat" => Some("고양이"),
                "mon_cow" => Some("소"),
                "mon_sheep" => Some("양"),
                "mon_horse" => Some("말"),
                _ => None,
            };
            if let Some(ko) = ko {
                return ko;
            }
        }
        self.catalog_name_fallback("monster", &def.name, def.name_context.as_deref())
    }

    /// The name of a species that a report holds in English.
    pub(super) fn species_name(self, raw: &str) -> &str {
        self.lookup_inline(raw, None, Some(1))
            .unwrap_or_else(|| self.catalog_name_fallback("monster", raw, None))
    }

    /// Localized monster name from a BN monster id (for corpses, safe mode, etc.).
    pub(crate) fn monster_name_by_id<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        data.monster_definition(id)
            .map_or(id, |def| self.monster_name(def))
    }

    /// Localized species name of a live monster or carried creature.
    pub(crate) fn creature_name<'a>(
        self,
        world: &'a World,
        m: &'a crt_core::Monster<'_>,
    ) -> &'a str {
        world
            .monster_definition(m.kind)
            .map_or(m.kind.id(), |def| self.monster_name(def))
    }

    /// Scenario messages store both languages even before a player opens a
    /// locale. Match the source text so a mod can rename a stock tile.
    /// The Korean text of a rule with the BN names in it translated. A rule
    /// knows the English name of an item or a material only.
    pub(crate) fn korean_names(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
            let (before, tail) = rest.split_at(start);
            out.push_str(before);
            let run = tail
                .find(|c: char| !c.is_ascii() || c.is_ascii_control())
                .unwrap_or(tail.len());
            // The longest name that ends at the end of a word.
            let ends = (1..=run).rev().filter(|&end| {
                tail.as_bytes()[end - 1].is_ascii_alphanumeric()
                    && !tail
                        .as_bytes()
                        .get(end)
                        .is_some_and(u8::is_ascii_alphanumeric)
            });
            let found = ends.into_iter().find_map(|end| {
                let name = &tail[..end];
                ["item", "material", "material:material"]
                    .into_iter()
                    .find_map(|group| korean::creation(group, name, false))
                    .map(|ko| (ko, end))
            });
            let word = tail
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(tail.len());
            let (shown, end) = found.unwrap_or((&tail[..word], word));
            out.push_str(shown);
            rest = &tail[end..];
        }
        out.push_str(rest);
        out
    }

    pub(crate) fn scenario_korean_tile_name(obj: &crt_core::Definition) -> &str {
        korean::creation("tile", &obj.name, false).unwrap_or(&obj.name)
    }

    /// Menu titles and their recorded messages use the same role. Never
    /// translate a survivor's personal name or a role renamed by a mod.
    pub(crate) fn scenario_resident_name<'a>(
        self,
        world: &'a World,
        npc: &'a crt_core::community::Npc,
    ) -> &'a str {
        let data = world.map().catalog();
        if self.korean()
            && data
                .community_catalog()
                .ok()
                .and_then(|c| c.templates().get(&npc.template))
                .is_some_and(|template| template.name == npc.name)
        {
            return self
                .lookup_inline(&npc.name, None, None)
                .or_else(|| korean::creation("npc", &npc.name, false))
                .unwrap_or(&npc.name);
        }
        match world.korean_resident_name(&npc.name) {
            korean if self.korean() => korean,
            _ => &npc.name,
        }
    }

    /// What a vehicle is called on every screen and in every message: the
    /// name from the survivor, the name in a save of BN, or that of its model.
    /// BN saves the name of the model too, in the language of that game.
    pub(crate) fn vehicle_name<'a>(self, world: &'a World, v: &'a Vehicle) -> Cow<'a, str> {
        let plain = |name: &str| {
            let name: String = name.chars().filter(|&c| !unprintable(c)).collect();
            (!name.trim().is_empty()).then_some(name)
        };
        // All decks have the name of the lowest one.
        let base = v.is_upper_deck().then(|| world.lowest_deck(v.id));
        let v = base.flatten().unwrap_or(v);
        // It can be the name of a model on purpose, so it stays as typed.
        if let Some(name) = v.custom_name().and_then(plain) {
            return name.into();
        }
        if let Some(name) = v.saved_name().as_deref().and_then(plain) {
            return match self.known_vehicle_name(world, v, &name) {
                Some(known) => known.into(),
                None => name.into(),
            };
        }
        self.vehicle_model(world, v).into()
    }

    /// BN "Deck %+d": how far a deck is above the lowest one.
    pub(crate) fn deck_name(self, level: u8) -> String {
        format!("{} +{level}", self.text("갑판", "Deck"))
    }

    /// The name without what the survivor or a save of BN calls it.
    pub(crate) fn vehicle_model<'a>(self, world: &'a World, v: &'a Vehicle) -> &'a str {
        if v.is_wreck() {
            self.text("잔해", "Wreckage")
        } else if v.prototype == "none" {
            self.text("조립 차량", "Custom vehicle")
        } else {
            self.vehicle_prototype_name(world, &v.prototype)
        }
    }

    /// The translation of a name that BN gave. A player's own words can also
    /// stand in the files of the language, and they are not translated.
    fn known_vehicle_name(self, world: &World, v: &Vehicle, name: &str) -> Option<&'static str> {
        match name {
            "Wreckage" => return Some(self.text("잔해", "Wreckage")),
            "pile-up" => return Some(self.text("다중 충돌", "pile-up")),
            _ => {}
        }
        let built_in = korean::creation("vehicle", name, false);
        if built_in.is_none() && world.vehicle_prototype_name(&v.prototype) != Some(name) {
            return None;
        }
        self.lookup_inline(name, None, None)
            .or(built_in.filter(|_| self.korean()))
    }

    /// LOOK, inventory and crafting use the same source text. The stock
    /// descriptions have no context, so a mod with its own context can
    /// only match a corresponding entry in an installed catalog.
    pub(crate) fn catalog_description(
        self,
        data: &Catalog,
        kind: Described,
        id: &str,
    ) -> Option<String> {
        let (text, context) = data.description_entry(kind, id)?;
        if context.is_some() {
            return Some(self.translate_block(text, context));
        }
        let group = match kind {
            Described::Terrain | Described::Furniture => "tile_description",
            Described::Item => "item_description",
            Described::Monster => "monster_description",
        };
        Some(self.creation_description(group, text, None, false))
    }

    /// Installed catalogs take priority over the scenario vocabulary and
    /// the older built-in names of the terminal client.
    pub(crate) fn terrain_or_furniture_name(self, obj: &crt_core::Definition) -> &str {
        if let Some(found) = self.lookup_inline(&obj.name, None, None) {
            return found;
        }
        if matches!(self, Self::Loaded(tongue) if tongue.survivor_names) && !obj.name.is_empty() {
            return Self::scenario_korean_tile_name(obj);
        }
        if let Some((ko, en)) = match obj.id.as_str() {
            "t_stairs_up" | "t_stairs_down" | "t_stairs_down_no_roof" => Some(("계단", "Stairs")),
            "t_stairs_up_underwater" | "t_stairs_down_underwater" => Some(("물속 계단", "Stairs")),
            "t_wood_stairs_up" | "t_wood_stairs_down" => Some(("나무 계단", "Wooden stairs")),
            "t_ladder_up" | "t_ladder_down" | "t_ladder_up_down" => Some(("사다리", "Ladder")),
            _ => None,
        } {
            return self.text(ko, en);
        }
        if self.korean() {
            let ko = match obj.id.as_str() {
                "t_floor" => Some("바닥"),
                "t_rock_floor" => Some("암반 바닥"),
                "t_grass" => Some("풀밭"),
                "t_dirt" => Some("흙길"),
                "t_wall" => Some("벽"),
                "t_wall_log" => Some("통나무 벽"),
                "t_door_c" => Some("닫힌 문"),
                "t_door_o" => Some("열린 문"),
                "t_window" => Some("창문"),
                "t_window_domestic" => Some("커튼 창문"),
                "t_pavement" => Some("포장도로"),
                "t_pavement_y" => Some("황색선 도로"),
                "t_sidewalk" => Some("보도"),
                "t_open_air" => Some("허공"),
                "t_underbrush" => Some("덤불"),
                "t_tree_maple" => Some("단풍나무"),
                "t_tree_dead" => Some("고사목"),
                "f_table" => Some("탁자"),
                "f_bed" => Some("침대"),
                "f_chair" => Some("의자"),
                "f_counter" => Some("조리대"),
                "f_bookcase" => Some("책장"),
                _ => None,
            };
            if let Some(ko) = ko {
                return ko;
            }
        }
        if !obj.name.is_empty() {
            &obj.name
        } else {
            &obj.id
        }
    }

    /// Localized mutation / trait display name.
    pub(crate) fn mutation_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some(m) = data.mutation(id) else {
            return id;
        };
        let raw = if m.name.is_empty() {
            m.id.as_str()
        } else {
            m.name.as_str()
        };
        self.lookup_inline(raw, m.name_context.as_deref(), None)
            .unwrap_or_else(|| self.creation_fallback("trait", raw, false))
    }

    /// Localized mutation / trait description (for detail panes).
    pub(super) fn mutation_desc(self, data: &Catalog, id: &str) -> Option<String> {
        let m = data.mutation(id)?;
        (!m.description.is_empty()).then(|| {
            self.creation_description(
                "trait",
                &m.description,
                m.description_context.as_deref(),
                false,
            )
        })
    }

    /// Localized mutation category name.
    pub(super) fn mutation_category_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some(cat) = data.mutation_category(id) else {
            return id;
        };
        let raw = if cat.name.is_empty() {
            cat.id.as_str()
        } else {
            cat.name.as_str()
        };
        self.lookup_inline(raw, cat.name_context.as_deref(), None)
            .unwrap_or_else(|| self.creation_fallback("mutation_category", raw, false))
    }

    /// Localized bionic display name (falls back to matching CBM item name).
    pub(crate) fn bionic_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        if let Some(b) = data.bionic(id) {
            if !b.name.is_empty() {
                return self
                    .lookup_inline(&b.name, b.name_context.as_deref(), None)
                    .unwrap_or_else(|| self.creation_fallback("bionic", &b.name, false));
            }
        }
        self.item_name_by_id(data, id)
    }

    /// Localized bionic description (for detail panes).
    pub(super) fn bionic_desc(self, data: &Catalog, id: &str) -> Option<String> {
        let b = data.bionic(id)?;
        let context = b.description_context.as_deref();
        (!b.description.is_empty())
            .then(|| self.creation_description("bionic", &b.description, context, false))
    }

    /// Localized spell display name.
    pub(super) fn spell_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some(spell) = data.spell(id) else {
            return id;
        };
        let (name, context) = spell.display_name();
        self.lookup_inline(name, context, None)
            .unwrap_or_else(|| self.creation_fallback("spell", name, false))
    }

    /// Localized spell description.
    pub(super) fn spell_desc(self, data: &Catalog, id: &str) -> Option<String> {
        let (text, context) = data.spell(id)?.description()?;
        Some(self.creation_description("spell", text, context, false))
    }

    /// Localized lazy BN display name for qualities, materials, skills, sites,
    /// professions, scenarios, constructions, overmap terrains, and factions.
    pub(crate) fn named<'a>(self, data: &'a Catalog, kind: Named, id: &'a str) -> &'a str {
        if kind == Named::Faction {
            if id == "no_faction" {
                return self
                    .lookup_inline("No Faction", None, None)
                    .unwrap_or_else(|| self.text("무소속", "No Faction"));
            }
            if id == "your_followers" {
                return self
                    .lookup_inline("Your Followers", None, None)
                    .unwrap_or_else(|| self.text("내 동료", "Your Followers"));
            }
        }
        if self.korean() {
            let ko = match (kind, id) {
                (Named::Profession, "unemployed") => Some("생존자"),
                (Named::Profession, "soldier") => Some("군인"),
                (Named::StartLocation, "shelter" | "sloc_shelter") => Some("대피소"),
                _ => None,
            };
            if let Some(ko) = ko {
                let (raw, ctx) = data
                    .display_name_entry(kind, id)
                    .map_or((id, None), |(r, c)| (r, c));
                return self.lookup_inline(raw, ctx, None).unwrap_or(ko);
            }
        }
        if let Some((raw, context)) = data.display_name_entry(kind, id) {
            if let Some(found) = self.lookup_inline(raw, context, None) {
                return found;
            }
            return match kind {
                Named::Profession => self.profession_title(raw, false),
                Named::Scenario => self.scenario_title(raw, false),
                Named::StartLocation => self.creation_fallback("location", raw, false),
                Named::OvermapTerrain => self.creation_fallback("overmap", raw, false),
                Named::NpcClass => match self.creation_fallback("npc_class", raw, false) {
                    name if name == raw => self.creation_fallback("npc", raw, false),
                    name => name,
                },
                Named::Material => self.catalog_name_fallback("material", raw, context),
                Named::Quality => self.catalog_name_fallback("quality", raw, context),
                Named::Construction => self.catalog_name_fallback("construction", raw, context),
                Named::Ammunition => self.creation_fallback("ammunition_type", raw, false),
                Named::WeaponCategory => self.creation_fallback("weapon_category", raw, false),
                Named::Species => self.creation_fallback("species", raw, false),
                // The other screens have the same words for a skill.
                Named::Skill if matches!(self, Self::Loaded(t) if t.survivor_names) => {
                    match self.skill(id) {
                        name if name == id => self.creation_fallback("skill", raw, false),
                        name => name,
                    }
                }
                Named::Skill => raw,
                Named::Faction => self.creation_fallback("faction", raw, false),
            };
        }
        if kind == Named::StartLocation && id == "shelter" {
            if let Some((raw, context)) = data.display_name_entry(kind, "sloc_shelter") {
                return self.lookup_inline(raw, context, None).unwrap_or(raw);
            }
            return self.text("대피소", "Shelter");
        }
        id
    }

    /// Localized martial art style display name.
    pub(crate) fn style_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some(style) = data.martial_style(id) else {
            return id;
        };
        let raw = if style.name.is_empty() {
            style.id.as_str()
        } else {
            style.name.as_str()
        };
        self.lookup_inline(raw, style.name_context.as_deref(), None)
            .unwrap_or_else(|| self.creation_fallback("style", raw, false))
    }

    /// Localized martial art technique display name.
    pub(crate) fn technique_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some(tech) = data.technique(id) else {
            return id;
        };
        let raw = if tech.name.is_empty() {
            tech.id.as_str()
        } else {
            tech.name.as_str()
        };
        self.lookup_inline(raw, tech.name_context.as_deref(), None)
            .unwrap_or_else(|| self.creation_fallback("technique", raw, false))
    }

    /// The effect text belongs to the technique, including mod context.
    pub(super) fn technique_description(self, data: &Catalog, id: &str) -> Option<String> {
        let technique = data.technique(id)?;
        let text = &technique.description;
        if text.is_empty() {
            return None;
        }
        Some(match technique.description_context.as_deref() {
            Some(context) => self.translate_block(text, Some(context)),
            None => self.creation_description("technique_description", text, None, false),
        })
    }

    /// Localized martial art buff display name.
    pub(super) fn buff_name<'a>(self, data: &'a Catalog, id: &'a str) -> &'a str {
        let Some((raw, context)) = data.martial_buff_name(id) else {
            return id;
        };
        self.lookup_inline(raw, context, None)
            .unwrap_or_else(|| self.creation_fallback("buff", raw, false))
    }

    /// A Korean screen shows the Korean name that a resident of this world
    /// has beside the English one, see [`World::korean_resident_name`].
    pub(crate) fn resident_name<'a>(self, world: &'a World, raw: &'a str) -> &'a str {
        match world.korean_resident_name(raw) {
            korean if self.korean() && korean != raw => korean,
            _ => self.occupation(raw),
        }
    }

    /// A starting resident can have a generic occupation as its name.
    /// Leave personal names alone, even if an installed catalog contains them.
    pub(super) fn occupation(self, raw: &str) -> &str {
        let fallback = self.creation_fallback("npc", raw, false);
        if fallback == raw {
            raw
        } else {
            self.lookup_inline(raw, None, None).unwrap_or(fallback)
        }
    }

    /// The built-in Korean, which a terminal without language files needs.
    fn built_in<'a>(self, group: &str, raw: &'a str) -> &'a str {
        let korean = self.korean().then(|| korean::creation(group, raw, false));
        korean.flatten().unwrap_or(raw)
    }

    /// Localized vehicle prototype display name.
    pub(super) fn vehicle_prototype_name<'a>(
        self,
        world: &'a World,
        prototype: &'a str,
    ) -> &'a str {
        let Some(raw) = world
            .vehicle_prototype_name(prototype)
            .filter(|name| !name.trim().is_empty())
        else {
            return self.text("이름 없는 차량", "Unnamed vehicle");
        };
        self.lookup_inline(raw, None, None)
            .unwrap_or_else(|| self.built_in("vehicle", raw))
    }

    /// Localized vehicle part display name.
    pub(crate) fn vehicle_part_name<'a>(self, world: &'a World, part_id: &'a str) -> &'a str {
        let Some((raw, context)) = world.vehicle_part_name(part_id) else {
            return part_id;
        };
        self.lookup_inline(raw, context, None)
            .unwrap_or_else(|| self.part_fallback(raw, context))
    }

    /// Prefer the installed translation, then the built-in description for
    /// this exact part or its underlying item. Mods may change either text.
    pub(crate) fn vehicle_part_description(self, world: &World, id: &str) -> Option<String> {
        let text = world.vehicle_part_description(id)?;
        if self
            .find(
                &crate::translate::Text {
                    one: text,
                    context: None,
                },
                None,
            )
            .is_some_and(|s| !s.trim().is_empty())
        {
            return Some(self.translate_block(text, None));
        }
        let part = self.built_in("vehicle_part_description", text);
        let shown = if part == text {
            self.built_in("item_description", text)
        } else {
            part
        };
        Some(Self::En.translate_block(shown, None))
    }

    /// A part without a name of its own has that of its item.
    fn part_fallback<'a>(self, raw: &'a str, context: Option<&str>) -> &'a str {
        match self.built_in("vehicle_part", raw) {
            name if name == raw => {
                korean::name_group("item", context).map_or(raw, |group| self.built_in(group, raw))
            }
            name => name,
        }
    }

    /// Localized faction display name (from world factions or lazy catalog).
    pub(crate) fn faction_name(self, world: &World, faction_id: &str) -> String {
        let from_catalog = self.named(world.map().catalog(), Named::Faction, faction_id);
        if from_catalog != faction_id {
            return from_catalog.to_owned();
        }
        let raw = world.faction_name(faction_id);
        // A resident without a group has one of their own with their name.
        match self.resident_name(world, &raw) {
            name if name != raw => name.to_owned(),
            _ => self.translate_inline_owned(&raw, None, None, None),
        }
    }

    /// What a survivor dreams of.
    pub(crate) fn dream(self, raw: &str) -> String {
        self.creation_description("dream", raw, None, false)
    }

    /// The name or the description of a map extra. BN gives some names a
    /// context, and a note on the map keeps only the text.
    pub(crate) fn map_extra(self, raw: &str) -> String {
        self.creation_description("map_extra", raw, Some("map extra"), false)
    }

    /// A short text of the data from the loaded files, else from the table.
    pub(super) fn data_text(self, group: &str, raw: &str) -> String {
        let table = self.creation_fallback(group, raw, false);
        self.translate_inline_owned(raw, None, None, (table != raw).then_some(table))
    }

    /// Localized NPC dialogue / mission text (handles multi-line blocks and
    /// strips color markup or unsafe control characters).
    pub(super) fn dialogue_text(self, raw: &str) -> String {
        self.spoken(raw, false)
    }

    /// The same for a line whose Korean depends on the speaker.
    pub(super) fn spoken(self, raw: &str, woman: bool) -> String {
        let context = if woman { "npc:f" } else { "npc:m" };
        let said = self.creation_description("dialogue", raw, Some(context), woman);
        if said != raw {
            return said;
        }
        match raw {
            // Words of CRT for tags that stay empty in its rules.
            "ammo" if self.has_words() => "탄약".to_owned(),
            "a long while" if self.has_words() => "오랜 시간".to_owned(),
            _ => self.creation_description("mission", raw, None, false),
        }
    }

    /// Whether a sentence of the data can be Korean on this screen.
    fn has_words(self) -> bool {
        self.korean() && matches!(self, Self::Loaded(_))
    }

    /// What a resident says or the player answers. The rules keep it in
    /// English, and each text of the data and each word in it has its own
    /// translation.
    pub(crate) fn speech(self, world: &World, speech: &Speech) -> String {
        let name = |name: &str| self.resident_name(world, name).to_owned();
        self.speech_with(world.map().catalog(), &name, speech)
    }

    pub(crate) fn speech_with(self, data: &Catalog, called: Called, speech: &Speech) -> String {
        speech.put(&|piece| match piece {
            Piece::Text(text) => self.spoken(text, speech.woman),
            Piece::Item(id) => self.item_name_by_id(data, id).to_owned(),
            Piece::Name(name) => called(name),
        })
    }
}

/// One entry in the report of a pickup.
pub(super) struct Pickup {
    pub kind: Item,
    /// Unlike others of its type, for example with a label.
    pub own: bool,
    pub symbol: char,
    pub name: ItemName,
    pub count: u32,
}

impl View {
    /// What the last action picked up. Items that a list tells apart have an
    /// entry each, and the others of the type follow as one.
    pub(super) fn pickups(&self, game: &Mission) -> Vec<Pickup> {
        let world = &game.world;
        let ids = world.own_pickups().iter();
        let mut named: Vec<_> = ids.filter_map(|&id| world.instance(id)).collect();
        let mut all: Vec<Pickup> = Vec::new();
        for &(kind, count) in world.last_pickups() {
            let (symbol, name) = self.item(game, kind);
            let plain = ItemName::plain(name);
            let mut left = count;
            named.retain(|it| {
                let name = self.instance_name(game, *it);
                let units = world.pickup_units(*it);
                if it.kind != kind || units > left || name == plain {
                    return true;
                }
                left -= units;
                match all.iter_mut().find(|p| p.kind == kind && p.name == name) {
                    Some(same) => same.count += units,
                    None => all.push(Pickup {
                        kind,
                        own: true,
                        symbol,
                        name,
                        count: units,
                    }),
                }
                false
            });
            if left > 0 {
                all.push(Pickup {
                    kind,
                    own: false,
                    symbol,
                    name: plain,
                    count: left,
                });
            }
        }
        all
    }

    /// The name of the item `id` of the type `kind`. A broken item is gone,
    /// and an implant has no item, so the name of the type has to do there.
    pub(super) fn name_of(&self, game: &Mission, id: Option<u64>, kind: Item) -> ItemName {
        let item = id.and_then(|id| game.world.instance(id));
        match item.filter(|it| it.kind == kind) {
            Some(it) => self.instance_name(game, it),
            None => ItemName::plain(self.item(game, kind).1),
        }
    }

    /// The name below a list and in the lists of a vehicle. Uses the localized
    /// item name rather than the raw internal id.
    pub(crate) fn line_name(&self, game: &Mission, it: ItemInstance) -> String {
        self.instance_name(game, it).to_string()
    }

    pub(super) fn instance_name(&self, game: &Mission, it: ItemInstance) -> ItemName {
        self.own_name(&game.world, it.id, self.item(game, it.kind).1)
    }

    /// As in BN, a label replaces `plain`, the time that a conjured item has
    /// left follows, and stars around both tell of a note.
    pub(crate) fn own_name(&self, world: &World, id: u64, plain: &str) -> ItemName {
        let state = world.item_state(id);
        let unfinished = || {
            let craft = state?.craft.as_deref()?;
            Some(self.language.unfinished_name(world, craft))
        };
        let sawn = |part: &str| {
            let data = world.map().catalog();
            let kind = data.item_kind(part);
            world.gun_mods(id).any(|(_, k)| Some(k) == kind)
        };
        // A label replaces the name alone, so these stay before it.
        let mut name = label(world, id)
            .or_else(unfinished)
            .unwrap_or_else(|| plain.to_owned());
        // BN puts both before the name, the barrel first.
        if sawn("stock_small") {
            name.insert_str(0, self.language.text("개머리 자른 ", "pistol "));
        }
        if sawn("barrel_small") {
            name.insert_str(0, self.language.text("총열 자른 ", "sawn-off "));
        }
        let mut item = ItemName {
            name,
            tail: mods_tail(world, id),
        };
        if world.heats_food(id) {
            item.tail
                .push_str(self.language.text(" (가열 사용)", " (heats)"));
        }
        if let Some(moves) = world.fish_trap_left(id) {
            // Hours and minutes until a set trap has caught, rounded up.
            let minutes = moves.div_ceil(100).div_ceil(60);
            let (hours, minutes) = (minutes / 60, minutes % 60);
            item.tail.push_str(&format!(" ({hours}:{minutes:02})"));
        }
        if let Some(n) = world.conjured_seconds(id) {
            item.tail.push_str(&format!(" ({n}s)"));
        }
        item.tail.push_str(&self.taint_tags(world, id));
        if let Some(adjective) = self.burnt(world, id) {
            item.name.insert_str(0, adjective);
        }
        if world.gun_accurized(id) {
            item.tail
                .push_str(self.language.text(" 정밀 조정됨", " accurized"));
        }
        if world.gun_faulty(id) {
            item.name
                .insert_str(0, self.language.text("고장난 ", "faulty "));
        }
        if let Some(side) = worn_side(world, id, self.language) {
            item.tail.push_str(side);
        }
        if state.is_some_and(|s| s.note().is_some()) {
            item.name.insert(0, '*');
            item.tail.push('*');
        }
        item
    }

    /// BN `item::tname`: dirt, and what a skilled survivor sees in food.
    fn taint_tags(&self, world: &World, id: u64) -> String {
        let tags = world.taint_tags(id);
        [
            (tags.poisonous, " (유독)", " (poisonous)"),
            (tags.hallucinogenic, " (환각성)", " (hallucinogenic)"),
            (tags.dirty, " (흙투성이)", " (dirty)"),
        ]
        .into_iter()
        .filter(|row| row.0)
        .map(|(_, ko, en)| self.language.text(ko, en))
        .collect()
    }

    /// BN `item::tname`: what fire has done to an item, before its name.
    fn burnt(&self, world: &World, id: u64) -> Option<&'static str> {
        let burnt = world.burnt(id);
        if burnt == 0 {
            return None;
        }
        let volume = world.instance(id).map_or(0, |it| world.dimensions(it).1);
        Some(if volume >= 1000 && u64::from(burnt) * 125 >= volume {
            self.language.text("심하게 탄 ", "badly burnt ")
        } else {
            self.language.text("탄 ", "burnt ")
        })
    }

    /// The note on an item, to stand behind its name.
    pub(super) fn note(&self, world: &World, id: u64) -> String {
        let note = world.item_state(id).and_then(|s| s.note());
        let mut told = note.and_then(written).map_or_else(String::new, |text| {
            format!("   {}: {text}", self.language.text("메모", "Note"))
        });
        if let Some(paint) = self
            .language
            .paint_description(world, world.item_paint_layers(id))
        {
            told += &format!("   {paint}");
        }
        told
    }

    /// The conjured items that vanished and the tools that went out after
    /// `turn`. Empty without such news.
    pub(super) fn ended(&self, game: &Mission, turn: u64) -> String {
        let news = [self.faded(game, turn), self.stopped(game, turn)];
        news.into_iter().flatten().collect()
    }

    /// The carried tools that went out after `turn`, the last one first.
    fn stopped(&self, game: &Mission, turn: u64) -> Option<String> {
        let news = game
            .world
            .stopped_tools()
            .iter()
            .filter(|it| it.turn > turn && !worded(game, it));
        let mut news: Vec<_> = news.collect();
        let last = news.pop()?;
        let data = game.world.map().catalog();
        let name = data
            .item_kind(&last.item)
            .map_or(last.item.as_str(), |kind| self.item(game, kind).1);
        let more = match news.len() {
            0 => String::new(),
            n => format!(" +{n}"),
        };
        let (ko, en) = match last.cause {
            ToolStop::Empty => ("방전", "ran out"),
            ToolStop::Water => ("물에 꺼짐", "doused"),
            ToolStop::Rain => ("비에 꺼짐", "rained out"),
            ToolStop::Wind => ("바람에 꺼짐", "blown out"),
            ToolStop::Auto => ("꺼짐", "went out"),
        };
        let cause = self.language.text(ko, en);
        Some(format!("  {}{more} {cause}", fit_name(name, 16)))
    }

    /// BN's obsolete fault "Dusty", to stand behind a name or a status.
    pub(super) fn dust_word(&self, dusty: bool) -> &'static str {
        if dusty {
            self.language.text("  먼지", "  Dusty")
        } else {
            ""
        }
    }

    /// Name the conjured items that vanished from the pack after `turn`.
    fn faded(&self, game: &Mission, turn: u64) -> Option<String> {
        let gone = game.world.faded_items().iter().filter(|it| it.0 > turn);
        let mut kinds: Vec<_> = gone.map(|it| self.item(game, it.1).1).collect();
        let name = fit_name(kinds.pop()?, 16);
        let more = match kinds.len() {
            0 => String::new(),
            n => format!(" +{n}"),
        };
        let gone = self.language.text("사라짐", "vanished");
        Some(format!("  {name}{more} {gone}"))
    }
}

/// Which single side of a paired limb this worn item covers, if any.
pub(super) fn worn_side(world: &World, id: u64, lang: Language) -> Option<&'static str> {
    if !world.worn_armor_ids().any(|worn| worn == id) {
        return None;
    }
    side_from_cover(lang, |site| world.site_cover(id, site))
}

/// Companion-aware variant of `worn_side` for the armor-sorting window.
pub(super) fn worn_side_of(
    world: &World,
    id: u64,
    owner: Option<u32>,
    lang: Language,
) -> Option<&'static str> {
    match owner {
        Some(npc) => side_from_cover(lang, |site| world.companion_armor_cover(npc, id, site)),
        None => worn_side(world, id, lang),
    }
}

fn side_from_cover(
    lang: Language,
    cover: impl Fn(BodySite) -> Option<u32>,
) -> Option<&'static str> {
    use BodySite::*;
    let mut left = false;
    let mut right = false;
    for (l, r) in [(ArmL, ArmR), (HandL, HandR), (LegL, LegR), (FootL, FootR)] {
        left |= cover(l).is_some();
        right |= cover(r).is_some();
    }
    match (left, right) {
        (true, false) => Some(lang.text(" (왼쪽)", " (left)")),
        (false, true) => Some(lang.text(" (오른쪽)", " (right)")),
        _ => None,
    }
}

impl Language {
    /// Match the original swatches and the names supplied by BN and active mods.
    pub(crate) fn paint_name(self, world: &World, color: &str) -> Option<String> {
        if let Some(&(_, ko)) = crate::controls::gadget_uses::COLORS
            .iter()
            .find(|&&(en, _)| en == color)
        {
            return Some(self.text(ko, color).to_owned());
        }
        let name = world.map().catalog().paint_color_name(color)?;
        Some(self.swatch(name))
    }

    pub(crate) fn swatch(self, name: &str) -> String {
        self.lookup_inline(name, None, None)
            .map(str::to_owned)
            .or_else(|| written(name))
            .unwrap_or_default()
    }

    /// Describe two different coats separately, without showing raw item variables.
    pub(super) fn paint_description(
        self,
        world: &World,
        (fg, bg): (Option<&str>, Option<&str>),
    ) -> Option<String> {
        let name = |color| self.paint_name(world, color);
        let foreground = fg.and_then(name);
        let background = bg.and_then(name);
        if fg == bg {
            return foreground.map(|color| format!("{}: {color}", self.text("칠", "Paint")));
        }
        let front = foreground.map(|color| format!("{}: {color}", self.text("전경", "Foreground")));
        let back = background.map(|color| format!("{}: {color}", self.text("배경", "Background")));
        let parts = front.into_iter().chain(back).collect::<Vec<_>>();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A label from BN can be long, blank or hold line breaks. The time left
    /// and the star must stay when a narrow list cuts the name, and no result
    /// may be wider than its room.
    #[test]
    fn a_cut_name_keeps_the_time_left() {
        let item = ItemName {
            name: "*볼트볼트볼트".into(),
            tail: " (30s)*".into(),
        };
        assert_eq!(item.fit(40), "*볼트볼트볼트 (30s)*");
        assert_eq!(item.fit(14), "*볼트… (30s)*");
        assert!((0..40).all(|room| item.fit(room).width() <= room));
        assert_eq!(written(" Ada\n\u{1b}B "), Some("Ada  B".into()));
        assert_eq!(written(" \n"), None);
        assert_eq!(written("\u{202e}\u{2069}"), None);
        assert_eq!(
            written("RTL \u{202e}abc\u{2028}d"),
            Some("RTL abc d".into())
        );
        assert_eq!(written(&"x".repeat(1 << 20)).unwrap().len(), LETTERS);
    }
}
