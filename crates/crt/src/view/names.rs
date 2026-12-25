//! The name of one physical item, which can differ from that of its type.

mod korean;

use crt_core::ToolStop;
use std::fmt;

use crt_core::{Item, ItemDefinition, ItemInstance, World};
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name,
    screen::{turns, unprintable},
    Language, View,
};
use crate::{mission::Mission, translate::Text};

/// A BN save can hold a megabyte of text. No line shows more letters.
const LETTERS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ItemName {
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

impl Language {
    /// The files of the language, then the built-in Korean names, then English.
    pub(super) fn item_name(self, def: &ItemDefinition) -> &str {
        if def.id == "generic_folded_vehicle" {
            return self.text("접은 차량", "folded vehicle");
        }
        let text = Text {
            context: def.name_context.as_deref(),
            one: &def.name,
        };
        // BN asks the plural getter for the quantity 1.
        let translated = self.find(&text, Some(1)).map(|name| {
            let end = name.char_indices().nth(LETTERS);
            &name[..end.map_or(name.len(), |(at, _)| at)]
        });
        if let Some(name) =
            translated.filter(|name| !name.trim().is_empty() && !name.chars().any(unprintable))
        {
            return name;
        }
        let built_in = self
            .korean()
            .then(|| korean::ITEMS.iter().find(|(id, _)| *id == def.id))
            .flatten();
        built_in.map_or(&def.name, |&(_, name)| name)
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
                if it.kind != kind || u32::from(it.count) > left || name == plain {
                    return true;
                }
                left -= u32::from(it.count);
                match all.iter_mut().find(|p| p.kind == kind && p.name == name) {
                    Some(same) => same.count += u32::from(it.count),
                    None => all.push(Pickup {
                        kind,
                        own: true,
                        symbol,
                        name,
                        count: u32::from(it.count),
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

    /// The name below a list and in the lists of a vehicle. They give the id
    /// of a type, but a lit explosive has its name there as in the pack.
    pub(super) fn line_name(&self, game: &Mission, it: ItemInstance) -> String {
        if game.world.fuse_burning(it.id) {
            return self.instance_name(game, it).to_string();
        }
        let id = game.world.item_id(it.kind);
        self.own_name(&game.world, it.id, id).to_string()
    }

    pub(super) fn instance_name(&self, game: &Mission, it: ItemInstance) -> ItemName {
        self.own_name(&game.world, it.id, self.item(game, it.kind).1)
    }

    /// As in BN, a label replaces `plain`, the time that a conjured item has
    /// left follows, and stars around both tell of a note.
    pub(super) fn own_name(&self, world: &World, id: u64, plain: &str) -> ItemName {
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
        if let Some(tint) = world.item_tint(id) {
            // An imported colour that is no name of ours is not told.
            let colors = crate::controls::gadget_uses::COLORS;
            if let Some(&(en, ko)) = colors.iter().find(|&&(en, _)| en == tint) {
                let paint = self.language.text("칠", "Paint");
                told += &format!("   {paint}: {}", self.language.text(ko, en));
            }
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
            .filter(|it| it.turn > turn);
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
