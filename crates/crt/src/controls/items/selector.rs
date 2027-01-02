//! BN's inventory first examines an item. A named command instead narrows the
//! list and runs that command on the selected physical copy. Both routes finish
//! through the same item controls as a replay.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Item, ItemInstance, LootItem, Outcome, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::{
    asks_before_undressing, comparison::CompareMenu, multidrop::DropMenu, ItemMenu, Mode, Session,
};
use crate::controls::{bn::ammo::service, letters::LetterPrompt, theft::Held, uses};
use crate::messages::Message;
use crate::translate::Tongue;
use crate::view::{marks::Tone, Language, View};
pub(crate) use ratings::Rating;
use ratings::{details, usable};

fn names(world: &World, kind: Item) -> String {
    format!(
        "{}\n{}\n{}",
        world.item_id(kind),
        Language::En.item_name_of(world, kind),
        crate::view::names::korean_item_alias(world, kind)
    )
}

/// Search the same BN terms as trade and loot zones. Include the two
/// display names and any contents so saves keep matching in either language.
pub(in crate::controls) fn matches_filter(world: &World, it: ItemInstance, filter: &str) -> bool {
    let mut aliases = names(world, it.kind);
    if let Some(label) = super::label(world, it.id) {
        aliases.push('\n');
        aliases.push_str(&label);
    }
    if let Some(stack) = world.contents(it.id) {
        aliases.push('\n');
        aliases.push_str(&names(world, stack.kind));
    }
    for inside in world.nested(it.id).filter(|n| n.depth == 1) {
        aliases.push('\n');
        aliases.push_str(&names(world, inside.kind));
    }
    let Some(item) = world.loot_item(it.id) else {
        return false;
    };
    matches_named(
        world,
        filter,
        it.kind,
        item,
        &aliases,
        world.inventory_group(it.id),
    )
}

/// A V observation reveals the vessel and its displayed name only. The
/// ordinary inventory matcher would also search the drink and its category.
pub(in crate::controls) fn matches_visible_type(
    world: &World,
    kind: Item,
    visible_name: &str,
    filter: &str,
) -> bool {
    let mut aliases = names(world, kind);
    if !visible_name.is_empty() {
        aliases.push('\n');
        aliases.push_str(visible_name);
    }
    matches_named(
        world,
        filter,
        kind,
        world.loot_item_type(kind),
        &aliases,
        world.inventory_group_for_kind(kind),
    )
}

fn matches_named(
    world: &World,
    filter: &str,
    kind: Item,
    item: LootItem,
    aliases: &str,
    group: Option<(&str, &str)>,
) -> bool {
    let category =
        group.and_then(|(id, name)| crate::view::zones::korean_inventory_category(id, name));
    let mut materials = Vec::new();
    if !filter.is_ascii() && filter.contains(':') {
        let lang = crate::translate::Tongue::bundled_korean();
        for id in world
            .item_definition(kind)
            .into_iter()
            .flat_map(|d| &d.materials)
        {
            let label = lang.named(world.map().catalog(), crt_core::Named::Material, id);
            materials.push((id.as_str(), label));
        }
    }
    world.filter_with_inventory_names(
        filter,
        item,
        aliases,
        category.as_ref().map_or(&[], |names| names.as_slice()),
        &materials,
    )
}

/// BN gives each ground square, the held weapon and worn gear their own
/// categories. Only the bag uses the category of the item or its contents.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Category<'a> {
    Bag(i64, &'a str),
    Ground(crt_core::Point),
    Cargo,
    Wielded,
    Worn,
}

pub(super) fn group<'a>(world: &'a World, it: ItemInstance) -> Category<'a> {
    if let Some(at) = it.position {
        Category::Ground(at)
    } else if world.instance(it.id).is_none() {
        Category::Cargo
    } else if world.weapon_instance() == Some(it.id) {
        Category::Wielded
    } else if it.equipped {
        Category::Worn
    } else {
        Category::Bag(
            world.inventory_category_rank(it.id),
            world.inventory_category(it.id).unwrap_or("other"),
        )
    }
}

/// Whether an item lies on the ground or in the cargo of a vehicle.
fn lies(world: &World, it: ItemInstance) -> bool {
    it.position.is_some() || world.instance(it.id).is_none()
}

/// CRT draws BN's bag, nearby and equipment columns as one list. Skip
/// empty columns without leaving the current sort or filter.
fn change_column(world: &World, rows: &[ItemInstance], at: usize, forward: bool) -> usize {
    let column = |&it: &ItemInstance| {
        if lies(world, it) {
            1
        } else if it.equipped {
            2
        } else {
            0
        }
    };
    let current = column(&rows[at]);
    let offsets = if forward { [1, 2] } else { [2, 1] };
    offsets
        .into_iter()
        .find_map(|offset| {
            let next = (current + offset) % 3;
            rows.iter().position(|it| column(it) == next)
        })
        .unwrap_or(at)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Selector {
    Inventory,
    InventoryItem { cursor: usize },
    Wear,
    TakeOff,
    Eat,
    Read,
    Wield,
    Drop,
    DropAdj,
    Throw,
    Disassemble,
    Organize,
    Compare,
    Apply,
    ReloadItem,
    Unload,
}

impl Selector {
    fn id(self) -> &'static str {
        match self {
            Self::Inventory => "inventory",
            Self::InventoryItem { .. } => "inventory_item",
            Self::Wear => "wear",
            Self::TakeOff => "take_off",
            Self::Eat => "eat",
            Self::Read => "read",
            Self::Wield => "wield",
            Self::Drop => "drop",
            Self::DropAdj => "drop_adj",
            Self::Throw => "throw",
            Self::Disassemble => "disassemble",
            Self::Organize => "organize",
            Self::Compare => "compare",
            Self::Apply => "apply",
            Self::ReloadItem => "reload_item",
            Self::Unload => "unload",
        }
    }

    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Inventory => lang.text("소지품", "Inventory"),
            Self::InventoryItem { .. } => lang.text("물품 행동", "Item actions"),
            Self::Wear => lang.text("착용하기", "Wear item"),
            Self::TakeOff => lang.text("장비 벗기", "Take off item"),
            Self::Eat => lang.text("물품 소비", "Consume item"),
            Self::Read => lang.text("읽기", "Read"),
            Self::Wield => lang.text("물품 손에 들기", "Wield item"),
            Self::Drop => lang.text("물건 버리기", "Drop item"),
            Self::DropAdj => lang.text("옆 칸에 놓기", "Drop nearby"),
            Self::Throw => lang.text("물품 투척", "Throw item"),
            Self::Disassemble => lang.text("물품 분해", "Disassemble item"),
            Self::Organize => lang.text("소지품 글자 변경", "Swap inventory letters"),
            Self::Compare => lang.text("비교", "Compare"),
            Self::Apply => lang.text("물품 사용", "Use item"),
            Self::ReloadItem => lang.text("내용물 넣기", "Reload item"),
            Self::Unload => lang.text("내용물 회수", "Unload item"),
        }
    }

    pub(super) fn drops(self) -> bool {
        matches!(self, Self::Drop | Self::DropAdj)
    }

    pub(super) fn valid(self, menu: &ItemMenu, mode: Mode) -> bool {
        if let Some(letter) = menu.letter {
            if menu.confirm_meal || menu.deploying {
                return false;
            }
            match letter {
                LetterPrompt::Assign { code } => {
                    if code >= 128
                        || menu.id.is_none()
                        || menu.typing_id
                        || !matches!(self, Self::Organize | Self::InventoryItem { .. })
                    {
                        return false;
                    }
                }
                LetterPrompt::Jump if matches!(self, Self::InventoryItem { .. }) => return false,
                LetterPrompt::Jump => {}
            }
        }
        #[cfg(feature = "lua")]
        if let Some(key) = menu.callback_key {
            if menu.letter.is_some()
                || menu.id.is_none()
                || menu.typing_id
                || !matches!(
                    (self, key),
                    (Self::Inventory | Self::Wear | Self::TakeOff | Self::Wield | Self::InventoryItem { .. }, 'e' | 'x' | '&')
                        | (Self::Drop | Self::InventoryItem { .. }, '.')
                        | (Self::DropAdj, '1'..='4' | '6'..='9')
                )
                || (self == Self::DropAdj && !menu.aiming)
            {
                return false;
            }
        }
        mode == Mode::Carried
            && menu.drop.as_ref().map_or(true, |drop| {
                self.drops() && drop.valid(menu, self == Self::DropAdj)
            })
            && menu.compare.is_some() == (self == Self::Compare)
            && menu.compare.as_ref().map_or(true, |it| it.valid(menu))
            && !menu.gun_mods
            && menu.pour_from.is_none()
            && menu.maintenance.is_none()
            && menu.power.is_none()
            && (menu.count.is_none() || self.drops())
            && (!menu.aiming || self == Self::DropAdj && menu.id.is_some() && !menu.typing_id)
            && (!menu.confirm_meal
                || matches!(self, Self::Eat | Self::TakeOff | Self::InventoryItem { .. }))
            && (!menu.deploying || matches!(self, Self::InventoryItem { .. }))
            && (!matches!(self, Self::InventoryItem { .. })
                || menu.id.is_some() && !menu.typing_id && !menu.editing)
    }

    pub(super) fn valid_source(self, menu: &ItemMenu, world: &World) -> bool {
        if menu.letter.is_some() && !world.item_letters_enabled() {
            return false;
        }
        if menu
            .drop
            .as_ref()
            .is_some_and(|drop| !drop.valid_source(world))
        {
            return false;
        }
        if let Self::InventoryItem { cursor } = self {
            let rows = menu.rows(world, Mode::Carried);
            return menu
                .index(&rows)
                .is_some_and(|index| cursor < details(world, rows[index]).len());
        }
        if menu.aiming || matches!(menu.letter, Some(LetterPrompt::Assign { .. })) {
            let rows = menu.rows(world, Mode::Carried);
            return menu.index(&rows).is_some_and(|index| {
                menu.count
                    .map_or(true, |n| (1..=rows[index].count).contains(&n))
            });
        }
        true
    }

    /// The items of a command whose rules name all of its targets at once.
    /// Ask one time for a whole list.
    pub(super) fn targets(self, world: &World) -> Option<BTreeSet<u64>> {
        match self {
            Self::Apply => Some(uses::usable_items(world)),
            Self::ReloadItem => Some(service::hosts(world, true)),
            Self::Unload => Some(service::hosts(world, false)),
            // The wielded weapon is in the list too. It is put away.
            Self::Wield => {
                let near = world.with_cargo_at_hand();
                let fits = |it: &ItemInstance| near.wield_check(it.id).is_some();
                Some(near.instances().filter(fits).map(|it| it.id).collect())
            }
            _ => None,
        }
    }

    pub(super) fn accepts(self, world: &World, it: ItemInstance) -> bool {
        if self == Self::Compare {
            return true;
        }
        if let Some(targets) = self.targets(world) {
            return targets.contains(&it.id);
        }
        if let Some(at) = it.position {
            if !matches!(
                self,
                Self::Eat | Self::Read | Self::Disassemble | Self::Wear
            ) || !world.can_pick_up_at(at)
            {
                return false;
            }
        }
        match self {
            Self::Inventory | Self::InventoryItem { .. } | Self::Compare => true,
            Self::Apply | Self::ReloadItem | Self::Unload | Self::Wield => false,
            // BN also shows what cannot go on, with the reason.
            Self::Wear => match it.position {
                Some(_) => {
                    world.in_wave(crt_core::gates::ITEMS_HAND_REACH)
                        && (matches!(
                            world.pickup_equip_preview(it.id, crt_core::PickupGear::Wear),
                            Outcome::Worn(_)
                        ) || !ratings::worn(world, it.id) && world.wear_denial(it.id).is_some())
                }
                None => {
                    matches!(world.dress_change(it.id), Outcome::Worn(_))
                        || !ratings::worn(world, it.id) && world.wear_denial(it.id).is_some()
                }
            },
            Self::TakeOff => {
                matches!(world.dress_change(it.id), Outcome::Removed(_))
                    || ratings::worn(world, it.id) && world.wear_denial(it.id).is_some()
                    || asks_before_undressing(world, it.id)
            }
            Self::Eat => {
                world.food(it.id).is_some()
                    || it.position.is_none() && world.carried_remedy_use(it.id).is_some()
            }
            Self::Read | Self::Disassemble => {
                let Ok(recipes) = world.map().catalog().recipe_catalog() else {
                    return false;
                };
                let name = world.item_id(it.kind);
                if self == Self::Read {
                    recipes.chapter(name).is_some()
                } else {
                    !world.holds_animal(it.id)
                        && (recipes.disassembly(name).is_some()
                            || world
                                .item_definition(it.kind)
                                .is_some_and(|def| recipes.paper_pages(def).is_some()))
                }
            }
            Self::Drop | Self::DropAdj => world.drop_cost(it.id, it.count).is_ok(),
            Self::Throw => world.ranged_enabled() && world.can_throw(it.id),
            Self::Organize => world.item_letters_enabled(),
        }
    }
}

/// The recorded key that takes a carried or worn thing in hand or puts it
/// away. `e` wears a garment instead.
fn wield_key(world: &World, id: u64) -> char {
    match world.wield_change(id) == world.gear_change(id) {
        true => 'e',
        false => 'x',
    }
}

/// The recorded key that puts a garment on or takes it off.
fn wear_key(world: &World, id: u64) -> char {
    match world.dressing(id) {
        Action::Wear(_) => '&',
        _ => 'e',
    }
}

pub(in crate::controls) fn direct_use(world: &World, id: u64) -> bool {
    world.robot_deployment(id).is_some()
        || world.can_prepare_gas_mask(id)
        || world.can_blow_dog_whistle(id)
}

impl ItemMenu {
    fn selector_prompt(&self) -> bool {
        #[cfg(feature = "lua")]
        if self.callback_key.is_some() {
            return true;
        }
        self.editing || self.aiming || self.deploying || self.confirm_meal || self.letter.is_some()
    }

    pub(crate) fn selector_back(&self) -> Option<char> {
        if self.pickup.is_some() || self.editing {
            return Some('\u{1b}');
        }
        self.selector?;
        Some(if self.letter.is_some() {
            '\n'
        } else {
            '\u{1b}'
        })
    }

    pub(crate) fn selector_title(&self, lang: Language) -> Option<&'static str> {
        if self.drop.is_some() {
            return Some(lang.text("여러가지 버리기", "Multidrop"));
        }
        Some(self.selector?.label(lang))
    }

    pub(crate) fn selector_confirm(&self, lang: Language) -> Option<&'static str> {
        let selector = self.selector?;
        Some(if self.letter.is_some() {
            lang.text("취소", "Cancel")
        } else if self.selector_prompt() {
            lang.text("확인", "Confirm")
        } else {
            match selector {
                Selector::Inventory => lang.text("조사", "Examine"),
                Selector::InventoryItem { .. } => lang.text("선택", "Select"),
                Selector::DropAdj if self.drop.is_some() => Selector::Drop.label(lang),
                Selector::DropAdj => lang.text("방향 선택", "Choose direction"),
                Selector::Throw => lang.text("조준", "Aim"),
                Selector::Organize => lang.text("글자 변경", "Reassign letter"),
                _ => selector.label(lang),
            }
        })
    }

    pub(crate) fn detail_cursor(&self) -> Option<usize> {
        match self.selector? {
            Selector::InventoryItem { cursor } if !self.selector_prompt() => Some(cursor),
            _ => None,
        }
    }

    pub(crate) fn drop_selector(&self) -> bool {
        self.selector.is_some_and(Selector::drops)
    }
}

impl Session<'_> {
    /// Numbered inventory areas are relative to the survivor. The same
    /// number after a step or a change of floor refers to a different tile.
    pub(in crate::controls) fn inventory_origin(&self) -> String {
        let world = &self.mission.world;
        let at = world.player();
        match world.map().absolute_position(at) {
            Some([x, y, z]) => format!("{x},{y},{z}"),
            None => format!("{}:{},{}", world.active_zone(), at.x, at.y),
        }
    }

    /// A filter can be submitted only to the same selector or pickup
    /// source. The ordinary action shortcuts stay hidden during editing.
    pub(crate) fn item_filter_editor(&self) -> Option<String> {
        if !self.menu.editing {
            return None;
        }
        match self.mode {
            Mode::Carried => Some(format!(
                "carried:{}:{}",
                self.menu.selector?.id(),
                self.inventory_origin()
            )),
            Mode::Nearby => {
                let source = self
                    .menu
                    .pickup
                    .as_ref()?
                    .filter_source(self.menu.pickup_at)?;
                Some(format!("nearby:{}:{source}", self.inventory_origin()))
            }
            _ => None,
        }
    }

    /// A robot or whistle uses the inventory's own controls. Show the item
    /// before deployment or noise, even when A targeted the wielded copy.
    pub(crate) fn inspect_special_use(&mut self, id: u64) -> Result<()> {
        ensure!(direct_use(&self.mission.world, id), "nothing to activate");
        self.begin_item_action("inventory")?;
        self.menu.id = Some(id);
        self.menu.selector = Some(Selector::InventoryItem { cursor: 1 });
        Ok(())
    }

    pub(crate) fn begin_item_action(&mut self, id: &str) -> Result<()> {
        let selector = match id {
            "inventory" => Selector::Inventory,
            "wear" => Selector::Wear,
            "take_off" => Selector::TakeOff,
            "eat" => Selector::Eat,
            "read" => Selector::Read,
            "wield" => Selector::Wield,
            "drop" => Selector::Drop,
            "drop_adj" => Selector::DropAdj,
            "throw" => Selector::Throw,
            "disassemble" => Selector::Disassemble,
            "organize" => Selector::Organize,
            "compare" => Selector::Compare,
            "apply" => Selector::Apply,
            "reload_item" => Selector::ReloadItem,
            "unload" => Selector::Unload,
            _ => bail!("unknown item action"),
        };
        self.cancel();
        self.mode = Mode::Carried;
        self.menu.selector = Some(selector);
        if selector == Selector::Drop && self.mission.scenario_world() {
            self.menu.drop = Some(DropMenu::towards(None));
        }
        if selector == Selector::Compare {
            self.menu.compare = Some(CompareMenu::default());
        }
        Ok(())
    }

    pub(crate) fn item_action(&self) -> Option<&'static str> {
        let selector = self.menu.selector?;
        (self.mode == Mode::Carried && self.theft.is_none() && !self.menu.selector_prompt())
            .then_some(selector.id())
    }

    /// The list to draw. A question about its selected item leaves it open.
    pub(crate) fn shown_item_action(&self) -> Option<&'static str> {
        let selector = self.menu.selector.filter(|_| {
            self.menu.confirm_meal && self.mode == Mode::Carried && self.theft.is_none()
        });
        self.item_action().or(selector.map(Selector::id))
    }

    /// The filter editor still belongs to its selector while it hides the
    /// action shortcuts. Keep the plain carried list on its original screen.
    pub(crate) fn show_inventory_sheet(&self) -> bool {
        self.mode == Mode::Carried
            && self
                .menu
                .selector
                .is_some_and(|selector| self.supports_bn_action(selector.id()))
            && (self.shown_item_action().is_some() || self.menu.editing)
    }

    pub(crate) fn category_navigation(&self) -> bool {
        self.menu.by_category && self.item_action().is_some_and(|id| id != "inventory_item")
    }

    /// Only the web BN inventory advertises these shortcuts. The old
    /// carried list still uses w to scroll and the drop list uses * for count.
    pub(crate) fn inventory_shortcuts(&self, it: ItemInstance) -> Vec<(char, &'static str)> {
        if self.item_action() != Some("inventory") || self.mission.phase.finished() {
            return Vec::new();
        }
        let world = &self.mission.world;
        let mut choices = Vec::new();
        if matches!(world.dress_change(it.id), Outcome::Worn(_)) {
            choices.push(('W', "wear"));
        }
        if matches!(world.wield_change(it.id), Outcome::Wielded(_)) {
            choices.push(('w', "wield"));
        }
        if world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
            choices.push((
                '*',
                if world.item_favorite(it.id) {
                    "unfavorite"
                } else {
                    "favorite"
                },
            ));
        }
        choices
    }

    /// Recheck both the current cursor and the offered verb. Delayed clicks
    /// cannot reverse a favorite, take off clothing or put a weapon away.
    fn inventory_shortcut(&mut self, it: ItemInstance, verb: &str) -> Result<()> {
        let key = self
            .inventory_shortcuts(it)
            .into_iter()
            .find_map(|(key, name)| (name == verb).then_some(key))
            .context("item action is no longer available")?;
        self.notice = None;
        self.menu.id = Some(it.id);
        self.menu.typing_id = false;
        if key == '*' {
            self.favor_line(it.id)?;
        } else {
            let world = &self.mission.world;
            let key = match key {
                'W' => wear_key(world, it.id),
                _ => wield_key(world, it.id),
            };
            self.item_list_key(key)?;
        }
        self.settle()?;
        Ok(())
    }

    /// A row click only highlights the named physical copy. A shortcut
    /// includes a verb and must still refer to the selected physical copy.
    pub(in crate::controls) fn inventory_pick(&mut self, pick: &str) -> Result<()> {
        let (action, item) = pick
            .split_once('/')
            .context("missing inventory selection")?;
        ensure!(
            self.supports_bn_action(action)
                && !self.mission.phase.finished()
                && self.item_action() == Some(action),
            "inventory menu changed"
        );
        let (item, verb) = item
            .split_once('/')
            .map_or((item, None), |(id, verb)| (id, Some(verb)));
        let id = item.parse::<u64>().context("invalid item id")?;
        if self.menu.compare.is_some() && verb == Some("mark") {
            return self.toggle_comparison(id);
        }
        if let (Some(_), Some(verb)) = (&self.menu.drop, verb) {
            return self.drop_choice(id, verb);
        }
        let rows = self.menu.rows(&self.mission.world, self.mode);
        if let Some(verb) = verb {
            let index = self.menu.index(&rows).context("no selected item")?;
            ensure!(rows[index].id == id, "inventory selection changed");
            return self.inventory_shortcut(rows[index], verb);
        }
        self.line_of(id)?;
        if self.menu.id != Some(id) {
            self.menu.count = None;
            if self.menu.detail_cursor().is_some() {
                self.menu.selector = Some(Selector::InventoryItem { cursor: 0 });
            }
        }
        self.menu.id = Some(id);
        self.menu.typing_id = false;
        self.notice = None;
        Ok(())
    }

    /// As in inventory_column::move_selection_page, go to the current page
    /// edge first. From that edge, step across to the adjacent page.
    pub(super) fn navigate_items(&mut self, key: char) {
        let world = &self.mission.world;
        let rows = self.menu.rows(world, self.mode);
        let at = self.menu.index(&rows);
        if key == '\t' {
            // Grouping can move the implicit first row. Pin its physical id.
            if let Some(i) = at {
                self.menu.id = Some(rows[i].id);
                self.menu.typing_id = false;
            }
            self.menu.by_category = !self.menu.by_category;
            return;
        }
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let page = View::item_page_size(self, &rows);
        let forward = matches!(key, ']' | 'j');
        let step = |i: usize| {
            if forward {
                (i + 1) % rows.len()
            } else {
                i.checked_sub(1).unwrap_or(last)
            }
        };
        let next = match (key, at) {
            ('}', _) => last,
            ('{', _) | (_, None) => 0,
            ('h' | 'l', Some(i)) => change_column(world, &rows, i, key == 'l'),
            ('[' | ']', Some(i)) if step(i) / page != i / page => step(i),
            ('[', Some(i)) => i - i % page,
            (']', Some(i)) => (i - i % page + page - 1).min(last),
            (_, Some(i)) => {
                let current = group(world, rows[i]);
                let mut next = step(i);
                while next != i && next / page == i / page && group(world, rows[next]) == current {
                    next = step(next);
                }
                next
            }
        };
        self.menu.id = Some(rows[next].id);
        self.menu.typing_id = false;
        self.menu.count = None;
    }

    pub(crate) fn selector_commands(&self, lang: Language) -> Vec<(char, &'static str)> {
        if self.menu.detail_cursor().is_some() {
            let world = &self.mission.world;
            let Some(it) = self.menu.id.and_then(|id| world.instance(id)) else {
                return Vec::new();
            };
            return details(world, it)
                .into_iter()
                .map(|(key, ko, en)| (key, lang.text(ko, en)))
                .collect();
        }
        if self.compared_pair().is_some() {
            return Vec::new();
        }
        let mut choices = vec![
            (
                '.',
                self.menu
                    .selector_confirm(lang)
                    .expect("open item selector"),
            ),
            ('t', lang.text("정렬", "Sort")),
            ('/', lang.text("필터", "Filter")),
        ];
        if self.mission.world.item_letters_enabled() {
            choices.push(('\'', lang.text("글자로 이동", "Go to letter")));
        }
        if self.menu.drop.is_some() {
            choices.extend([
                ('l', lang.text("고르기·해제", "Mark/unmark")),
                (',', lang.text("즐겨찾기 외 모두", "Mark non-favorites")),
                ('+', lang.text("수량 증가", "More")),
                ('-', lang.text("수량 감소", "Less")),
            ]);
        } else if self.menu.selector == Some(Selector::Apply) {
            if uses::implanted_tools(&self.mission.world) {
                choices.push(('+', lang.text("내장 공구", "Integrated toolset")));
            }
        } else if self.menu.compare.is_some() {
            choices.push(('l', lang.text("고르기·해제", "Mark/unmark")));
        } else if self.menu.drop_selector() {
            choices.extend([
                ('*', lang.text("수량 지정", "Set count")),
                ('+', lang.text("수량 증가", "More")),
                ('-', lang.text("수량 감소", "Less")),
            ]);
        }
        choices
    }

    fn back_from_selector(&mut self, selector: Selector) {
        #[cfg(feature = "lua")]
        if self.menu.callback_key.take().is_some() {
            return;
        }
        if self.menu.editing {
            self.menu.editing = false;
            self.menu.filter = self.menu.previous_filter.take().unwrap_or_default();
            self.menu.id = self.menu.previous_id.take();
        } else if self.menu.selector_prompt() {
            self.menu.aiming = false;
            self.menu.confirm_meal = false;
            self.menu.deploying = false;
        } else if self
            .menu
            .drop
            .as_mut()
            .is_some_and(|drop| drop.quantity.take().is_some())
            || self.menu.compare.as_mut().is_some_and(CompareMenu::back)
        {
            // Escape dismisses a typed amount or a comparison before the list.
        } else if matches!(selector, Selector::InventoryItem { .. }) {
            self.menu.selector = Some(Selector::Inventory);
        } else {
            self.cancel();
        }
    }

    /// Nearby meals, books and disassembly use the ground-list key in
    /// history. The combined selector remains open while a warning is pending.
    fn run_selection(&mut self, key: char, it: ItemInstance) -> Result<()> {
        if it.position.is_some() {
            self.mode = Mode::Nearby;
        }
        let result = self.item_list_key(key);
        if self.mode == Mode::Nearby && self.menu.selector.is_some() {
            // A consent prompt outlives this temporary switch to the ground
            // list. Re-enter the selector so the accepted meal records ','.
            if let Some((held, _)) = &mut self.theft {
                if matches!(
                    held,
                    Held::Act {
                        action: Action::Consume(_) | Action::ConsumeAnyway(_),
                        ..
                    }
                ) {
                    *held = Held::Item { key: '.' };
                }
            }
            self.mode = Mode::Carried;
        }
        result
    }

    /// Why a row that BN draws gray cannot be chosen.
    fn refusal(&self, selector: Selector, it: ItemInstance) -> Option<Message> {
        let why = |language| {
            let view = View {
                language,
                color: false,
            };
            view.item_denial(self, selector.id(), it)
        };
        let (ko, en) = why(Tongue::bundled_korean()).zip(why(Language::En))?;
        Some(Message::new(Tone::Warn, &ko, &en))
    }

    /// Say why a gray row cannot be chosen and keep the list.
    fn tell_refusal(&mut self, selector: Selector, it: ItemInstance) -> bool {
        let refusal = self.refusal(selector, it);
        let refused = refusal.is_some();
        refusal.into_iter().for_each(|message| self.tell(message));
        refused
    }

    pub(super) fn selector_key(&mut self, selector: Selector, key: char) -> Result<()> {
        if key == '\u{1b}' {
            self.back_from_selector(selector);
            return Ok(());
        }
        if self.menu.editing {
            return self.item_list_key(key);
        }
        if self.menu.selector_prompt() && !self.menu.confirm_meal {
            return self.item_list_key(key.to_ascii_lowercase());
        }
        if self.menu.drop.is_some() {
            return self.drop_key(key);
        }
        if self.menu.compare.is_some() {
            return self.compare_key(key);
        }
        if !matches!(selector, Selector::InventoryItem { .. }) && !self.menu.confirm_meal {
            match key {
                '\t' | '[' | ']' | '{' | '}' | 'h' | 'l' => {
                    self.navigate_items(key);
                    return Ok(());
                }
                'j' | 'k' if self.menu.by_category => {
                    self.navigate_items(key);
                    return Ok(());
                }
                'w' | 's' | 'k' | 'j' | 't' | '/' | '\'' | '0'..='9' | '\u{8}' | ';' => {
                    return self.item_list_key(key);
                }
                '*' | '+' | '-' if selector.drops() => return self.item_list_key(key),
                '.' => {}
                // BN: the key that opens the list takes the wielded item. The
                // client sends r as a colon.
                'r' | ':' if selector == Selector::ReloadItem => {
                    let world = &self.mission.world;
                    let rows = self.menu.rows(world, self.mode);
                    self.menu.id = world
                        .weapon_instance()
                        .filter(|&id| rows.iter().any(|it| it.id == id));
                    ensure!(self.menu.id.is_some(), "nothing in the hands to reload");
                }
                // The implanted tools are no item. They have their own list.
                '+' if selector == Selector::Apply
                    && uses::implanted_tools(&self.mission.world) =>
                {
                    return self.open_panel(uses::PANEL.id);
                }
                'e' if selector == Selector::Inventory => {}
                'z' if selector == Selector::Disassemble && self.theft_answer.is_some() => {}
                _ => bail!("select an item and confirm"),
            }
        }
        let world = &self.mission.world;
        let rows = self.menu.rows(world, self.mode);
        let it = rows[self
            .menu
            .index(&rows)
            .context("no matching item in this list")?];
        self.menu.id = Some(it.id);
        self.menu.typing_id = false;
        if self.menu.confirm_meal {
            return self.run_selection(key, it);
        }
        if self.tell_refusal(selector, it) {
            return Ok(());
        }
        let world = &self.mission.world;
        let key = match selector {
            Selector::Inventory => {
                self.menu.selector = Some(Selector::InventoryItem { cursor: 0 });
                return Ok(());
            }
            Selector::InventoryItem { cursor } => {
                let choices = details(world, it);
                let count = choices.len();
                if matches!(key, 'k' | 'j') {
                    let cursor = (cursor + if key == 'k' { count - 1 } else { 1 }) % count;
                    self.menu.selector = Some(Selector::InventoryItem { cursor });
                    return Ok(());
                }
                // Physical R/r pass through the client's restart guard as b/:.
                let key = match key {
                    '.' => choices.get(cursor).context("select an item action")?.0,
                    'b' => 'R',
                    ':' => 'r',
                    _ => key,
                };
                if key == '<' {
                    self.back_from_selector(selector);
                    return Ok(());
                }
                ensure!(
                    choices.iter().any(|entry| entry.0 == key),
                    "not available for this item"
                );
                // BN's Activate also eats and reads.
                let key = match key {
                    'a' if usable(world, it.id) => 'a',
                    'a' if Selector::Eat.accepts(world, it) => 'E',
                    'a' if Selector::Read.accepts(world, it) => 'R',
                    _ => key,
                };
                if self.tell_no_effect(key, it) {
                    return Ok(());
                }
                let world = &self.mission.world;
                match key {
                    'a' if direct_use(world, it.id) => 'a',
                    'a' => return self.activate_item(it.id),
                    'R' => 'b',
                    'E' => '!',
                    'w' => wield_key(world, it.id),
                    'W' | 'T' => wear_key(world, it.id),
                    't' => '@',
                    'd' if super::drop_needs_review(world, it) => {
                        return self.preview_bag_drop(it.id);
                    }
                    'd' => '.',
                    'D' => 'z',
                    'f' => 'o',
                    '=' => '=',
                    'c' => self.other_side(it.id),
                    '+' | '-' => return self.switch_pickup_rule(it),
                    'u' if self.fires_unloadable(it) => {
                        self.act('-', Action::Unload);
                        return Ok(());
                    }
                    'r' if world.firing_weapon_id() == Some(it.id)
                        && world.reload_cost().is_some() =>
                    {
                        self.act(':', Action::Reload);
                        return Ok(());
                    }
                    'u' | 'r' => return self.reload_target(it.id, key == 'r'),
                    _ => bail!("unknown item action"),
                }
            }
            Selector::Wield if lies(world, it) => return self.wield_from_ground(it.id),
            Selector::Wield => wield_key(world, it.id),
            Selector::Wear if lies(world, it) => {
                self.reach_for(it.id, crt_core::PickupGear::Wear)?;
                return Ok(());
            }
            Selector::Wear | Selector::TakeOff => wear_key(world, it.id),
            Selector::Read => 'b',
            Selector::Eat => '!',
            Selector::Drop => '.',
            Selector::DropAdj => 'd',
            Selector::Throw => '@',
            Selector::Disassemble => 'z',
            Selector::Organize => {
                // A new letter replaces the one that the line has.
                let line = self.line_of(it.id)?;
                let lettered = |it: &&ItemInstance| world.item_letter(it.id).is_some();
                self.menu.id = line.items().iter().find(lettered).map(|it| it.id);
                self.menu.id.get_or_insert(it.id);
                '='
            }
            Selector::Compare => bail!("select two items"),
            Selector::Apply if lies(world, it) => return self.use_from_ground(it.id),
            Selector::Apply
                if !usable(world, it.id) && uses::consumed_use(world, it.id).is_some() =>
            {
                '!'
            }
            Selector::Apply => return self.activate_item(it.id),
            Selector::ReloadItem => return self.reload_target(it.id, true),
            Selector::Unload => return self.reload_target(it.id, false),
        };
        self.run_selection(key, it)
    }
}

mod ratings;
#[cfg(test)]
mod target_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wield_tests;

#[cfg(test)]
mod issue_tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, shelter, Table},
            Command, Input,
        },
        controls::gear_testing::{give, reload},
    };

    /// What: cancelling a filter edit in Multidrop restores the previous
    /// confirmed filter and selected item (including after reload), while
    /// confirming an empty string clears the filter.
    /// Why: issue #312 showed Esc wiping the active filter and switching the
    /// selection from the lighter to the pocket knife.
    /// How: open Multidrop with a pocket knife and lighter, filter `lighter`,
    /// start editing `foo`, cancel with Esc (and once across reload), confirm
    /// the dropped item is the lighter, then confirm an empty filter clears it.
    #[test]
    fn multidrop_cancel_filter_restores_previous_filter_and_selection() {
        let mut run = shelter();
        let knife = give(&mut run, "knife_folding");
        let lighter = give(&mut run, "lighter");
        let mut desk = Table::new(&run);
        desk.done(Command::Action { id: "drop".into() }, &mut run);
        desk.press(Input::Char('/'), &mut run);
        desk.done(
            Command::Text {
                text: "lighter".into(),
            },
            &mut run,
        );
        desk.press(Input::Enter, &mut run);
        assert_eq!(run.menu.filter, "lighter");
        let rows = run.menu.rows(&run.mission.world, run.mode);
        assert!(!rows.is_empty());
        assert!(rows
            .iter()
            .all(|it| run.mission.world.item_id(it.kind) == "lighter"));
        let chosen_lighter = rows[0].id;
        assert!(!rows.iter().any(|it| it.id == knife));

        // Replace with a bogus term, save mid-edit, reload, then cancel with Esc.
        desk.press(Input::Char('/'), &mut run);
        desk.done(Command::Text { text: "foo".into() }, &mut run);
        let mut restored = reload(&run);
        assert_same(&run, &restored, "mid-edit multidrop filter");
        desk.press(Input::Esc, &mut restored);
        assert!(!restored.menu.editing);
        assert_eq!(restored.menu.filter, "lighter");
        let rows = restored.menu.rows(&restored.mission.world, restored.mode);
        assert_eq!(rows[restored.menu.index(&rows).unwrap()].id, chosen_lighter);
        assert_ne!(rows[restored.menu.index(&rows).unwrap()].id, knife);

        // Confirming an empty filter explicitly still clears it.
        desk.press(Input::Char('/'), &mut restored);
        desk.press(Input::Enter, &mut restored);
        assert!(!restored.menu.editing);
        assert!(restored.menu.filter.is_empty());
        let all = restored.menu.rows(&restored.mission.world, restored.mode);
        assert!(all.iter().any(|it| it.id == knife));
        assert!(all.iter().any(|it| it.id == chosen_lighter));

        // Re-filter `lighter`, cancel `foo`, mark with Right and drop with Enter.
        desk.press(Input::Char('/'), &mut run);
        desk.press(Input::Esc, &mut run);
        assert_eq!(run.menu.filter, "lighter");
        desk.press(Input::Right, &mut run);
        desk.press(Input::Enter, &mut run);
        assert_eq!(
            run.mission
                .world
                .instance(chosen_lighter)
                .and_then(|i| i.position),
            Some(run.mission.world.player())
        );
        assert_eq!(
            run.mission.world.instance(knife).and_then(|i| i.position),
            None
        );
        let _ = lighter;
    }

    /// What: the direct `Wear` selector includes reachable ground wearables
    /// (equipping them via the same `EquipPickup(Wear)` path as `g -> W`) and
    /// excludes out-of-reach ground wearables.
    /// Why: issue #314 showed `Wear` reporting nothing to wear while pickup
    /// could equip a sheet underfoot.
    /// How: drop a sheet underfoot, place another sheet outside reach radius 1,
    /// open `Wear`, confirm only the underfoot sheet appears, and wear it.
    #[test]
    fn wear_selector_includes_reachable_ground_sheet_and_excludes_far_one() {
        let mut run = shelter();
        let near = give(&mut run, "sheet");
        let here = run.mission.world.player();
        assert!(matches!(
            run.mission.world.apply(Action::Drop {
                id: near,
                count: 1,
                position: here,
            }),
            Outcome::Dropped(_)
        ));
        let far_pos = crt_core::Point {
            x: here.x + 2,
            y: here.y,
        };
        let far = run
            .mission
            .world
            .place_single_by_id(far_pos, "sheet")
            .unwrap();
        assert_eq!(
            run.mission.world.instance(near).and_then(|i| i.position),
            Some(here)
        );
        assert_eq!(
            run.mission.world.instance(far).and_then(|i| i.position),
            Some(far_pos)
        );

        let mut desk = Table::new(&run);
        desk.done(Command::Action { id: "wear".into() }, &mut run);
        let rows = run.menu.rows(&run.mission.world, run.mode);
        assert!(rows.iter().any(|it| it.id == near), "near sheet listed");
        assert!(!rows.iter().any(|it| it.id == far), "far sheet excluded");
        run.menu.id = Some(near);
        desk.press(Input::Enter, &mut run);
        assert!(
            run.mission.world.worn_armor_ids().any(|id| id == near),
            "near sheet worn directly"
        );
        let mut copy = shelter();
        let copy_near = give(&mut copy, "sheet");
        let copy_here = copy.mission.world.player();
        assert!(matches!(
            copy.mission.world.apply(Action::Drop {
                id: copy_near,
                count: 1,
                position: copy_here,
            }),
            Outcome::Dropped(_)
        ));
        copy.mission
            .world
            .place_single_by_id(far_pos, "sheet")
            .unwrap();
        copy.replay(run.commands()).unwrap();
        assert_same(&run, &copy, "wear ground sheet replay");
    }
}
