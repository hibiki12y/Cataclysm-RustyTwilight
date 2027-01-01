//! The web inventory shares the terminal's filter, page, physical ids and
//! action cursor. Only the selected item needs a full BN description.
use std::borrow::Cow;

use crt_core::{FigureKind, ItemInstance, Named, World};
use serde::Serialize;

use super::comparison::ComparedItem;
use crate::{
    client::Command,
    controls::{
        items::{
            stacks::{fold, ItemStack},
            PickupRow,
        },
        Mode, Session, Sort, PICKUP_PAGE,
    },
    mission::Mission,
    view::{
        actions::{ActionItem, PickupAnswer},
        snapshot::CarryHud,
        View,
    },
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct InventorySheet {
    title: &'static str,
    order: Sort,
    by_category: bool,
    filter: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    editor: Option<String>,
    total: usize,
    selected: Option<usize>,
    offset: usize,
    /// Headings of the figures that BN shows for this action.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    columns: Vec<&'static str>,
    rows: Vec<InventoryRow>,
    shortcuts: Vec<ActionItem>,
    details: Option<InventoryDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pickup: Option<PickupState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen: Option<ChosenItems>,
    /// The two windows of a comparison take the place of the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    compared: Option<[ComparedItem; 2]>,
}

/// The last column of BN's multiselectors.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct ChosenItems {
    hint: &'static str,
    title: &'static str,
    rows: Vec<ChosenRow>,
    quantity: Option<u16>,
    /// What the survivor carries once the choice is carried out.
    #[serde(skip_serializing_if = "Option::is_none")]
    load: Option<CarryHud>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ChosenRow {
    name: String,
    source: &'static str,
    /// BN puts a backslash before what only falls out of a dropped bag.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    automatic: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct PickupState {
    cargo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overflow: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    answers: Vec<PickupAnswer>,
    marked: u32,
    quantity: u32,
    prefix: Option<String>,
    load: CarryHud,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct InventoryRow {
    id: String,
    name: String,
    source: &'static str,
    category: String,
    quantity: String,
    weight_mg: u64,
    volume_ml: u64,
    favorite: bool,
    /// BN puts a red `!` before the things of others in its pickup list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    foreign: bool,
    letter: Option<char>,
    /// BN `damage_level`: 0 is intact.
    #[serde(skip_serializing_if = "Option::is_none")]
    wear: Option<u8>,
    /// Why the action would refuse this item now.
    #[serde(skip_serializing_if = "Option::is_none")]
    denial: Option<String>,
    /// One entry per column of the sheet. Empty text has no figure.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    figures: Vec<String>,
    pick: Option<Command>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<PickupSelection>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct PickupSelection {
    hotkey: String,
    marked: u32,
    units: u32,
    /// How much of its group is marked, for a thing that lies with a bag.
    #[serde(skip_serializing_if = "Option::is_none")]
    tie: Option<crate::controls::Tie>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct InventoryDetails {
    cursor: Option<usize>,
    /// BN's colour of each action of the open item.
    ratings: Vec<crate::controls::items::Rating>,
    count: Option<u16>,
    pub(super) description: String,
    #[serde(skip)]
    pub(super) lines: Vec<String>,
    /// BN `item::info` with its colour marks. A rule divides the sections.
    sections: Vec<Vec<String>>,
    /// What only this port tells: wear, freshness and the effect of a meal.
    notes: Vec<String>,
}

impl View {
    fn inventory_row(&self, session: &Session, game: &Mission, line: &ItemStack) -> InventoryRow {
        let world = &game.world;
        let it = line.item();
        let (weight_mg, volume_ml) = line.dimensions(world);
        let drop = session.menu.drop.as_ref();
        let (name, mut quantity) = self.line_label(game, line, drop.is_some());
        if world.loose_rounds(it.id).is_some() || self.pack_amount(world, it.id).is_some() {
            // BN writes the charges of a pack behind its name: nail (4).
            quantity = quantity.replace('×', "");
        }
        let compare = session.menu.compare.as_ref();
        let (source, category) = if let Some(at) = it.position {
            let direction = self
                .language
                .direction_commands()
                .into_iter()
                .find(|(dir, _)| world.player().neighbor(*dir) == Some(at))
                .map_or(self.language.text("여기", "Here"), |(_, label)| label);
            ("ground", direction.to_owned())
        } else if world.instance(it.id).is_none() {
            ("cargo", self.language.text("화물", "Cargo").to_owned())
        } else {
            let source = if world.weapon_instance() == Some(it.id) {
                "wielded"
            } else if it.equipped {
                "worn"
            } else {
                "bag"
            };
            let category = world
                .inventory_group(it.id)
                .map(|(id, name)| self.language.inventory_category_label(id, name))
                .unwrap_or(self.language.text("기타", "Other"));
            (source, category.to_owned())
        };
        InventoryRow {
            id: it.id.to_string(),
            name: name.to_string(),
            source,
            category,
            quantity,
            weight_mg,
            volume_ml,
            favorite: world.item_favorite(it.id),
            foreign: false,
            letter: line.letter(world),
            wear: world.wear_level(it.id),
            denial: None,
            figures: self.inventory_figures(session.shown_item_action(), game, it),
            selection: drop
                .map(|drop| drop.marked(line))
                .or_else(|| compare.map(|c| if c.marked(line) { line.count() } else { 0 }))
                .map(|marked| PickupSelection {
                    hotkey: String::new(),
                    marked,
                    units: if drop.is_some() {
                        line.drop_units(world)
                    } else {
                        line.count()
                    },
                    tie: None,
                }),
            pick: session.item_action().map(|action| Command::Action {
                id: format!(
                    "inventory/{action}/{}{}",
                    it.id,
                    if drop.is_some() || compare.is_some() {
                        "/mark"
                    } else {
                        ""
                    }
                ),
            }),
        }
    }

    /// BN `selection_column_preset`: the amount comes before the name, and
    /// the drops stand in the order in which they will happen.
    fn chosen_drops(&self, session: &Session) -> Option<ChosenItems> {
        let drop = session.menu.drop.as_ref()?;
        let game = &session.mission;
        let world = &game.world;
        let tr = |ko, en| self.language.text(ko, en);
        let plan = drop.plan(world);
        let carried = |it: &ItemInstance| it.position.is_none();
        let lines = fold(world, world.instances().filter(carried).collect());
        // Equal items leave one after the other, but stand on one line.
        let mut sums: Vec<(usize, bool, u32)> = Vec::new();
        for entry in &plan.drops {
            let Some(at) = lines.iter().position(|line| line.has(entry.id)) else {
                continue;
            };
            let n = u32::from(entry.count);
            match sums
                .iter_mut()
                .find(|(line, automatic, _)| (*line, *automatic) == (at, entry.automatic))
            {
                Some((.., sum)) => *sum += n,
                None => sums.push((at, entry.automatic, n)),
            }
        }
        let rows = sums
            .into_iter()
            .map(|(at, automatic, count)| {
                let line = &lines[at];
                let it = line.item();
                let name = self.listed_name(game, it).to_string();
                let all = line.drop_units(world);
                ChosenRow {
                    name: if count < all {
                        if self.language.korean() {
                            format!("{all}개 중 {count}개 {name}")
                        } else {
                            format!("{count} of {all} {name}")
                        }
                    } else if all > 1 {
                        format!("{all} {name}")
                    } else {
                        name
                    },
                    source: if world.weapon_instance() == Some(it.id) {
                        "wielded"
                    } else if it.equipped {
                        "worn"
                    } else {
                        "bag"
                    },
                    automatic,
                }
            })
            .collect();
        Some(ChosenItems {
            hint: tr(
                "같은 물건을 여러 개 버리려면, 숫자를 입력한 뒤에 선택하세요.",
                "To drop x items, type a number before selecting.",
            ),
            title: tr("내려놓을 물품", "ITEMS TO DROP"),
            rows,
            quantity: drop.quantity,
            load: Some(plan.load.into()),
        })
    }

    fn chosen_comparison(&self, session: &Session) -> Option<ChosenItems> {
        let compare = session.menu.compare.as_ref()?;
        let game = &session.mission;
        let row = |&id: &u64| {
            let it = game
                .world
                .instance(id)
                .or_else(|| game.world.cargo_item(id))?;
            let line = fold(&game.world, vec![it]).pop()?;
            let row = self.inventory_row(session, game, &line);
            Some(ChosenRow {
                name: row.name,
                source: row.source,
                automatic: false,
            })
        };
        Some(ChosenItems {
            hint: self.language.text(
                "비교할 물건 두 개를 선택하세요.",
                "Select two items to compare them.",
            ),
            title: self.language.text("비교할 물품", "ITEMS TO COMPARE"),
            rows: compare.marks().iter().filter_map(row).collect(),
            quantity: None,
            load: None,
        })
    }

    /// The cells of BN's `inventory_selector_preset` for each action.
    fn inventory_columns(&self, action: Option<&str>) -> Vec<&'static str> {
        let tr = |ko, en| self.language.text(ko, en);
        match action {
            Some("eat") => vec![
                tr("칼로리", "CALORIES"),
                tr("갈증 해소", "QUENCH"),
                tr("의욕증가", "JOY"),
                tr("유통 기한", "SHELF LIFE"),
                tr("부피", "VOLUME"),
            ],
            Some("wear" | "take_off") => vec![
                tr("평균 방해도", "AVG ENCUMBRANCE"),
                tr("저장공간", "STORAGE"),
                tr("평균 보호율", "AVG COVERAGE"),
                tr("보온력", "WARMTH"),
                tr("타격 피해", "BASH"),
                tr("절단 피해", "CUT"),
                tr("총탄", "BULLET"),
                tr("강산 피해", "ACID"),
                tr("화염 피해", "FIRE"),
                tr("환경 피해", "ENV"),
            ],
            Some("wield") => vec![
                tr("사격 피해", "SHOT"),
                tr("타격 피해", "BASH"),
                tr("절단 피해", "CUT"),
                tr("관통 피해", "STAB"),
                tr("근접 명중률", "MELEE"),
                tr("행동력 소모", "MOVES"),
            ],
            _ => self.cell_columns(action),
        }
    }

    fn inventory_figures(
        &self,
        action: Option<&str>,
        game: &Mission,
        it: ItemInstance,
    ) -> Vec<String> {
        use FigureKind::*;
        let world = &game.world;
        let kinds: &[FigureKind] = match action {
            Some("eat") => {
                let food = world.food(it.id);
                let kcal = world
                    .meal_preview(it.id)
                    .map(|meal| (meal.kcal, meal.taste.fun));
                let signed = |n: i32| {
                    if n == 0 {
                        String::new()
                    } else {
                        format!("{n:+}")
                    }
                };
                let shelf = match food.map_or(0, |food| food.stats.spoils_seconds) {
                    0 => self.language.text("무한", "indefinite").to_owned(),
                    seconds => self.shelf_life(seconds),
                };
                // BN measures one serving, and of contained food without its vessel.
                let of_inside = food.filter(|f| f.id != it.id).and_then(|f| {
                    let def = world.item_definition(f.kind)?;
                    Some((def.volume_for(f.portions), u32::from(f.portions)))
                });
                let (ml, servings) =
                    of_inside.unwrap_or_else(|| (world.dimensions(it).1, world.pickup_units(it)));
                let volume = ml as f64 / 1000. / f64::from(servings.max(1));
                return vec![
                    kcal.map_or_else(String::new, |(kcal, _)| signed(kcal)),
                    food.map_or_else(String::new, |food| signed(food.stats.quench)),
                    kcal.map_or_else(String::new, |(_, fun)| signed(fun)),
                    shelf,
                    format!("{:.2}L", (volume * 100.).ceil() / 100.),
                ];
            }
            Some("wear" | "take_off") => &[
                Encumbrance,
                Storage,
                Coverage,
                Warmth,
                GuardBash,
                GuardCut,
                GuardBullet,
                GuardAcid,
                GuardFire,
                GuardEnvironment,
            ],
            Some("wield") => &[ShotTotal, Bash, Cut, Pierce, ToHit, AttackMoves],
            _ => return Vec::new(),
        };
        let figures = world.figures(it.id);
        kinds
            .iter()
            .map(|kind| {
                let value = figures
                    .iter()
                    .find(|figure| figure.kind == *kind)
                    .map(|figure| figure.value);
                match (kind, value) {
                    (Coverage, value) => format!("{}%", value.unwrap_or(0.).trunc()),
                    (_, None) => String::new(),
                    (_, Some(value)) if value.trunc() == 0. && *kind != Storage => String::new(),
                    (Storage, Some(value)) => format!("{value:.2}"),
                    (ToHit, Some(value)) => format!("{value:+.0}"),
                    (_, Some(value)) => value.trunc().to_string(),
                }
            })
            .collect()
    }

    /// BN `to_string_clipped`: the largest unit alone.
    pub(super) fn shelf_life(&self, seconds: u64) -> String {
        let units = [
            (91 * 86_400, "계절", "season"),
            (7 * 86_400, "주", "week"),
            (86_400, "일", "day"),
            (3_600, "시간", "hour"),
            (60, "분", "minute"),
            (1, "초", "second"),
        ];
        let (size, ko, en) = units
            .into_iter()
            .find(|(size, ..)| seconds >= *size)
            .unwrap_or(units[5]);
        let n = seconds / size;
        match self.language.text(ko, en) {
            unit if unit == ko => format!("{n}{unit}"),
            unit => format!("{n} {unit}{}", if n == 1 { "" } else { "s" }),
        }
    }

    pub(super) fn inventory_details(
        &self,
        session: &Session,
        game: &Mission,
        it: ItemInstance,
    ) -> InventoryDetails {
        let world = &game.world;
        let data = world.map().catalog();
        let lang = self.language;
        let description: String = lang
            .item_description(game, world, it)
            .map(|text| text.chars().take(4096).collect())
            .unwrap_or_default();
        let sections = self.item_information(game, it, &description);
        let mut lines = lang.ammo_notes(data, it.kind);
        if let Some(def) = world.item_definition(it.kind) {
            let materials: Vec<_> = def
                .materials
                .iter()
                .take(12)
                .map(|id| lang.named(data, Named::Material, id))
                .collect();
            if !materials.is_empty() {
                lines.push(format!(
                    "{}  {}",
                    lang.text("재료", "Material"),
                    materials.join(", ")
                ));
            }
        }
        if let Some(owner) = world
            .item_owner(it.id)
            .or_else(|| it.position.and_then(|at| world.land_owner(at)))
        {
            lines.push(format!(
                "{}  {}",
                lang.text("소유", "Owner"),
                lang.faction_name(world, owner)
            ));
        }
        let mut basic = lines.len();
        let garment = self.weapon_status(game, it.id, 160).is_none();
        if let Some(status) = self
            .weapon_status(game, it.id, 160)
            .or_else(|| self.armor_status(game, it.id, 160))
        {
            let status = status.trim();
            lines.push(
                status
                    .strip_prefix(&format!("#{}", it.id))
                    .unwrap_or(status)
                    .trim()
                    .into(),
            );
        }
        if garment {
            // The sections have the figures of a garment.
            basic = lines.len();
        }
        lines.extend(self.liquid_label(game, it.id));
        if let Some(food) = world.food(it.id) {
            lines.extend(
                self.food_details(world, it.id, food, 160)
                    .into_iter()
                    .map(|text| text.trim().replacen("! ", "", 1)),
            );
        }
        let note = self.note(world, it.id);
        if !note.is_empty() {
            lines.push(note.trim().to_owned());
        }
        InventoryDetails {
            cursor: session.menu.detail_cursor(),
            ratings: session.item_ratings(),
            count: session.menu.count,
            description,
            notes: lines[basic..].to_vec(),
            lines,
            sections,
        }
    }

    /// Both clients show the servings in each vessel, count loose ammunition
    /// by round and show tool charges. Reuse a neighboring map for its rows.
    pub(super) fn pickup_quantities<'m, 'a: 'm>(
        &'m self,
        game: &'m Mission<'a>,
    ) -> impl FnMut(&'m PickupRow<'a>) -> String + 'm {
        let mut near: Option<(&World, Cow<Mission>)> = None;
        move |stack| {
            let source = stack.source(&game.world);
            if let Some(amount) = self.servings(source, stack.item) {
                return amount;
            }
            if !matches!(&near, Some((known, _)) if std::ptr::eq(*known, source)) {
                near = Some((source, stack.mission(game)));
            }
            near.as_ref()
                .filter(|_| source.loose_rounds(stack.item.id).is_none())
                .map(|(_, game)| self.item_quantity(game, stack.item))
                .filter(|text| *text != format!("×{}", stack.item.count))
                .unwrap_or_else(|| format!("×{}", stack.units))
        }
    }

    /// One row per stack, with the item letter and quantity from the
    /// complete filtered list. A click names the physical first item.
    fn pickup_sheet(&self, session: &Session) -> Option<Box<InventorySheet>> {
        let menu = &session.menu;
        let pickup = menu.pickup.as_ref()?;
        let world = &session.mission.world;
        let overflow = self.pickup_question(session);
        let (items, marked, load) = if overflow.is_some() {
            (Vec::new(), 0, world.load())
        } else {
            menu.pickup_sheet_rows(world)
        };
        let selected = items
            .iter()
            .position(|row| menu.id.map_or(true, |id| row.item.id == id));
        let offset = selected.unwrap_or_default() / PICKUP_PAGE * PICKUP_PAGE;
        let mut quantity = self.pickup_quantities(&session.mission);
        let rows = items
            .iter()
            .enumerate()
            .skip(offset)
            .take(PICKUP_PAGE)
            .map(|(i, stack)| {
                let item = stack.item;
                let source = stack.source(world);
                let plain = self.item(&session.mission, item.kind).1;
                let category = source
                    .inventory_group(item.id)
                    .map(|(id, name)| self.language.inventory_category_label(id, name))
                    .unwrap_or(self.language.text("기타", "Other"));
                let (weight_mg, volume_ml) = stack.dimensions(world, stack.units);
                InventoryRow {
                    id: item.id.to_string(),
                    name: self.name_with_drink(source, item.id, plain),
                    source: if item.position.is_some() {
                        "ground"
                    } else {
                        "cargo"
                    },
                    category: category.to_owned(),
                    quantity: quantity(stack),
                    weight_mg,
                    volume_ml,
                    favorite: source.item_favorite(item.id),
                    foreign: source.foreign_item(item.id).is_some(),
                    letter: None,
                    wear: source.wear_level(item.id),
                    denial: None,
                    figures: Vec::new(),
                    selection: Some(PickupSelection {
                        hotkey: stack.hotkey(i),
                        marked: stack.marked,
                        units: stack.units,
                        tie: stack.tie,
                    }),
                    pick: Some(Command::Action {
                        id: format!("pickup/toggle/{}", item.id),
                    }),
                }
            })
            .collect();
        Some(Box::new(InventorySheet {
            title: self.language.text("물품 줍기", "Pick up items"),
            order: menu.sort,
            by_category: true,
            filter: menu.filter.clone(),
            editor: session.item_filter_editor(),
            total: items.len(),
            selected,
            offset,
            columns: Vec::new(),
            rows,
            shortcuts: Vec::new(),
            details: selected.map(|index| {
                self.inventory_details(
                    session,
                    &items[index].mission(&session.mission),
                    items[index].item,
                )
            }),
            compared: None,
            pickup: Some(PickupState {
                cargo: pickup.choose_cargo(),
                overflow,
                answers: self.language.pickup_answers(session),
                marked,
                quantity: pickup.quantity,
                prefix: pickup.extended.clone(),
                load: load.into(),
            }),
            chosen: None,
        }))
    }

    pub(crate) fn inventory_sheet(&self, session: &Session) -> Option<Box<InventorySheet>> {
        let menu = &session.menu;
        if session.mode == Mode::Nearby
            && (menu.pickup.is_some() || session.mission.scenario_world())
        {
            return self.pickup_sheet(session);
        }
        if !session.show_inventory_sheet() {
            return None;
        }
        let title = menu.selector_title(self.language)?;
        let lines = menu.stacks(&session.mission.world, session.mode);
        let items: Vec<_> = lines.iter().map(ItemStack::item).collect();
        let selected = menu.index(&items);
        let page = Self::item_page_size(session, &items);
        let offset = selected.unwrap_or_default() / page * page;
        let mut rows: Vec<_> = lines
            .iter()
            .skip(offset)
            .take(page)
            .map(|line| self.inventory_row(session, &session.mission, line))
            .collect();
        if session.item_action() == Some("reload_item") {
            // The key that opened the list takes the weapon.
            let held = rows.iter_mut().find(|row| row.source == "wielded");
            if let Some(row) = held.filter(|row| row.letter.is_none()) {
                row.letter = Some('r');
            }
        }
        let shown = &items[offset..(offset + rows.len())];
        let cells = self.item_cells(session, session.item_action(), shown);
        for (row, cells) in rows.iter_mut().zip(cells.into_iter().flatten()) {
            row.denial = cells.denial;
            if !cells.figures.is_empty() {
                row.figures = cells.figures;
            }
        }
        let shortcuts = selected
            .into_iter()
            .flat_map(|index| {
                let it = items[index];
                session
                    .inventory_shortcuts(it)
                    .into_iter()
                    .map(move |(key, verb)| {
                        let label = match verb {
                            "wear" => self.language.text("착용", "Wear"),
                            "wield" => self.language.text("들기", "Wield"),
                            "favorite" => self.language.text("즐겨찾기 추가", "Add favorite"),
                            _ => self.language.text("즐겨찾기 해제", "Remove favorite"),
                        };
                        ActionItem {
                            key: Some(key),
                            label: label.to_owned(),
                            pick: Command::Action {
                                id: format!("inventory/inventory/{}/{verb}", it.id),
                            },
                        }
                    })
            })
            .collect();
        Some(Box::new(InventorySheet {
            title,
            pickup: None,
            chosen: self
                .chosen_drops(session)
                .or_else(|| self.chosen_comparison(session)),
            compared: self.compared_items(session),
            order: menu.sort,
            by_category: menu.by_category,
            filter: menu.filter.clone(),
            editor: session.item_filter_editor(),
            total: items.len(),
            selected,
            offset,
            columns: self.inventory_columns(session.shown_item_action()),
            rows,
            shortcuts,
            details: selected
                .map(|index| self.inventory_details(session, &session.mission, items[index])),
        }))
    }
}
