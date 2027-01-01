//! Paused physical item selection. Use the same rows as the controller so the
//! highlighted id stays authoritative when the view is filtered or resized.

use crt_core::{
    crafting::{GunRepairDenial, GunRepairStep, ItemWork},
    Item, ItemInstance, Outcome, PickupProblem, World, MOVES_PER_TURN,
};
use unicode_width::UnicodeWidthStr;

use super::{
    battery_level, fit_name, grams, names::ItemName, seconds, View, AMBER, DANGER, DIM, MINT, PALE,
    RUST, WATER,
};
use crate::controls::{
    items::stacks::ItemStack, letters::LetterPrompt, Mode, PowerMode, Session, Sort,
};
use crate::mission::Mission;

pub(crate) mod browser;
mod cells;
pub(super) mod comparison;
mod information;
mod pickup;

/// Preserve exact measurements when a long name and the item state
/// compete for space. Only use whole kilograms and litres.
fn compact_measurements(weight_mg: u64, volume_ml: u64) -> String {
    let weight = if weight_mg >= 1_000_000 && weight_mg % 1_000_000 == 0 {
        format!("{}kg", weight_mg / 1_000_000)
    } else {
        format!("{}g", grams(weight_mg))
    };
    let volume = if volume_ml >= 1000 && volume_ml % 1000 == 0 {
        format!("{}L", volume_ml / 1000)
    } else {
        format!("{volume_ml}ml")
    };
    format!("{weight} {volume}")
}

/// The name of one attack of a weapon. BN has only an id for it, such as
/// `CUT` or `BASH_REACH`.
fn attack_name(language: super::Language, id: &str) -> String {
    if !language.korean() {
        return id.to_owned();
    }
    let (kind, range) = match id.rsplit_once('_') {
        Some((kind, "REACH")) => (kind, " (긴 거리)"),
        Some((kind, "NEAR")) => (kind, " (가까이)"),
        _ => (id, ""),
    };
    let name = match kind {
        "BASH" | "STRIKE" => "타격",
        "CUT" => "절단",
        "SLASH" => "베기",
        "STAB" => "관통",
        "THRUST" => "찌르기",
        _ => return id.to_owned(),
    };
    format!("{name}{range}")
}

/// The drink and its servings in a vessel, also in one of a cargo hold.
pub(super) fn vessel_drink(world: &crt_core::World, id: u64) -> Option<(Item, u16)> {
    let drink = world.contents(id).or_else(|| world.cargo_contents(id))?;
    Some((drink.kind, drink.charges))
}

/// BN `item::tname` tells nothing of what is inside a gun, a tool or a
/// magazine: their mods and rounds stand elsewhere.
fn holds_openly(world: &World, kind: Item) -> bool {
    world.item_definition(kind).is_some_and(|def| {
        let closed = ["GUN", "TOOL", "TOOL_ARMOR", "TOOLMOD", "MAGAZINE"];
        !closed.contains(&def.kind.as_str()) && !def.flags.contains("MC_ENCRYPTED")
    })
}

fn sealed_item_nearby(world: &crt_core::World<'_>, here: crt_core::Point) -> bool {
    world.instances().any(|it| {
        let Some(pos) = it.position else {
            return false;
        };
        if here.x.abs_diff(pos.x) > 1 || here.y.abs_diff(pos.y) > 1 || !world.can_see(pos) {
            return false;
        }
        world.map().at(pos).is_some_and(|cell| {
            if let Some(furn) = cell.furniture.filter(|f| f.flags.contains("SEALED")) {
                furn.flags.contains("TRANSPARENT")
            } else {
                cell.terrain.flags.contains("SEALED") && cell.terrain.flags.contains("TRANSPARENT")
            }
        })
    })
}

/// Header and detail lines stay fixed as the cursor moves. The same layout
/// gives the client the actual ends of the page shown in a snapshot.
struct ItemLayout {
    page: usize,
    show_details: bool,
    show_food: bool,
}

impl ItemLayout {
    fn new(session: &Session, items: &[ItemInstance], rows: u16) -> Self {
        let menu = &session.menu;
        let world = &session.mission.world;
        let nearby = session.mode == Mode::Nearby;
        let power_controls = session.battery_controls_enabled();
        // Keep the page stable across containers, masks, shields and batteries.
        let show_details = menu.pour_from.is_some()
            || world.equipment_blocks_enabled()
                && items
                    .iter()
                    .any(|it| world.shield_instance() == Some(it.id))
            || items.iter().any(|it| {
                world
                    .item_definition(it.kind)
                    .is_some_and(|def| def.container.is_some())
                    || world.nested(it.id).next().is_some()
                    || (power_controls && world.battery(it.id).is_some())
                    || world.gas_mask(it.id).is_some()
                    || world.holds_animal(it.id)
                    || world.robot_deployment(it.id).is_some()
                    || (!nearby && world.can_blow_dog_whistle(it.id))
            });
        // Keep the page stable when moving between a meal, a drink and
        // equipment. A serving can expose two effect lines or a safety warning.
        let show_food = world.needs().is_some()
            && menu.pour_from.is_none()
            && items.iter().any(|it| world.food(it.id).is_some());
        let relics = items
            .iter()
            .any(|it| !world.unsupported_relic_values(it.id).is_empty());
        let detail_rows = u16::from(show_details)
            + u16::from(world.combat_enabled())
            + 3 * u16::from(show_food)
            + super::relics::RELIC_ROWS * u16::from(relics);
        let page = usize::from(rows.saturating_sub(13 + detail_rows)).max(1);
        Self {
            page,
            show_details,
            show_food,
        }
    }
}

impl View {
    pub(crate) fn item_page_size(session: &Session, items: &[ItemInstance]) -> usize {
        ItemLayout::new(session, items, super::snapshot::SCREEN_ROWS).page
    }

    /// Compact freshness tier and remaining hours for perishable food rows in
    /// `;` Gear / `,` Nearby (kept short so every row fits `56×21` and `80×24`).
    fn compact_freshness(&self, world: &crt_core::World<'_>, id: u64) -> Option<String> {
        use crt_core::Freshness;
        let food = world.food(id)?;
        if food.freshness == Freshness::Stable {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        if food.freshness == Freshness::Rotten {
            return Some(format!("[{}]", tr("부패", "Rotten")));
        }
        let tier = match food.freshness {
            Freshness::Fresh => tr("신선", "Fresh"),
            Freshness::Ordinary => tr("보통", "Good"),
            Freshness::GoingBad => tr("곧상함", "Soon"),
            Freshness::Stable | Freshness::Rotten => unreachable!(),
        };
        let Some(left) = food.remaining_seconds() else {
            let tag = if food.preserved {
                tr("밀봉", "Sealed")
            } else {
                tr("정지", "Paused")
            };
            return Some(format!("[{tag}]"));
        };
        let time = if left >= 3_600 {
            format!("{}h", left / 3_600)
        } else if left >= 60 {
            format!("{}m", left / 60)
        } else {
            format!("{left}s")
        };
        Some(format!("[{tier} {time}]"))
    }

    /// A loose pack and a detached magazine are each one physical object.
    /// Show their actual remaining rounds in both inventory lists.
    /// Label a caged cat only on the carrier that currently holds it.
    pub(super) fn item_quantity(&self, game: &Mission, it: ItemInstance) -> String {
        let world = &game.world;
        if let Some(damage) = world.wreck_damage(it.id) {
            return format!("{} {damage}", self.language.text("손상", "wear"));
        }
        // A burning charge has no uses left to count, only its time.
        if world.fuse_burning(it.id) {
            if let Some(blast) = world.charge_stats(it.id) {
                return format!("{}s", blast.fuse);
            }
        }
        if world.caged_cat(it.id).is_some() {
            return self.language.text("고양이 1마리", "1 cat").into();
        }
        if let Some(inside) = world.carried_creature(it.id) {
            return fit_name(self.language.creature_name(world, inside), 12).to_string();
        }
        if world.ranged_enabled() {
            if let Some((ammo, rounds)) = world.magazine_load(it.id) {
                return format!(
                    "{} ×{rounds}",
                    fit_name(self.language.item_name_of(world, ammo), 10)
                );
            }
            if let Some(rounds) = world.loose_rounds(it.id) {
                // BN lists nails and thread with the materials. They are only
                // ammunition by the type of their data.
                let shots = world.inventory_category(it.id);
                return if shots.map_or(true, |group| group == "ammo") {
                    format!("{rounds}{}", self.language.text("발", " rd"))
                } else {
                    format!("×{rounds}")
                };
            }
        }
        if game.character().is_some() {
            if let Some(charges) = world.tool_charges(it.id) {
                return format!("{charges}/{}", world.tool_capacity(it.id));
            }
            if let Some((charges, capacity)) = world.installed_charge(it.id) {
                return format!("{charges}/{capacity}");
            }
        }
        if let Some(charges) = self.pack_amount(world, it.id) {
            return format!("×{charges}");
        }
        battery_level(game, it.id).unwrap_or_else(|| format!("×{}", it.count))
    }

    /// BN `item::display_name` tells the charges of a pack: cigarettes (20).
    pub(super) fn pack_amount(&self, world: &World, id: u64) -> Option<u16> {
        world.pack_charges(id).filter(|&charges| charges > 1)
    }

    /// BN `item::tname` puts the drink or the only thing inside in front of
    /// its vessel, and counts several things behind it. Only lists of items
    /// within reach say so: a look from afar must not tell what is inside.
    pub(super) fn listed_name(&self, game: &Mission, it: ItemInstance) -> ItemName {
        let world = &game.world;
        let mut name = self.instance_name(game, it);
        if let Some((drink, servings)) = vessel_drink(world, it.id) {
            name.fill(&self.language.counted_item(world, drink, servings.into()));
        } else if holds_openly(world, it.kind) {
            let inside: Vec<_> = world.nested(it.id).filter(|n| n.depth == 1).collect();
            match *inside.as_slice() {
                [] => {}
                [only] => {
                    let count = world
                        .food(it.id)
                        .filter(|food| food.id == only.id)
                        .map_or(only.count, |food| food.portions);
                    let kind = self.language.counted_item(world, only.kind, count.into());
                    name.fill(&self.own_name(world, only.id, &kind).to_string());
                }
                _ => name.hold(self.language, inside.len()),
            }
        }
        name
    }

    /// BN `item::tname` for so many equal items. `kind` names an item that is
    /// gone, and the caller has checked that the item is within reach.
    pub(super) fn counted_name(&self, world: &World, id: u64, kind: Item, units: u32) -> String {
        let plain = self.language.counted_item(world, kind, units.into());
        if !world.instance(id).is_some_and(|it| it.kind == kind) {
            return plain;
        }
        self.name_with_drink(world, id, &plain)
    }

    /// Name a nearby vessel from its own map, including cargo. The drink
    /// goes before the label, while the pickup count still describes vessels.
    fn name_with_drink(&self, world: &World, id: u64, plain: &str) -> String {
        let mut name = self.own_name(world, id, plain);
        if let Some((drink, servings)) = vessel_drink(world, id) {
            name.fill(&self.language.counted_item(world, drink, servings.into()));
        }
        name.to_string()
    }

    /// BN `item::display_name`: the servings in a vessel and how many fit.
    fn servings(&self, world: &crt_core::World, it: ItemInstance) -> Option<String> {
        let (drink, servings) = vessel_drink(world, it.id)?;
        let vessel = world.item_definition(it.kind)?.container.as_ref()?;
        let drink = world.item_definition(drink)?;
        let fits = drink.charges_per_volume(vessel.capacity_ml);
        Some(format!("{servings}/{fits}"))
    }

    /// Name and amount of a line. Plain items add up. BN writes the number of
    /// others, such as loaded magazines, before the name.
    fn line_label(&self, game: &Mission, line: &ItemStack, dropping: bool) -> (ItemName, String) {
        let it = line.item();
        let mut name = self.listed_name(game, it);
        let servings = self.servings(&game.world, it);
        let quantity = servings.unwrap_or_else(|| self.item_quantity(game, it));
        if quantity == format!("×{}", it.count) {
            let count = if dropping {
                line.drop_units(&game.world)
            } else {
                line.count()
            };
            return (name, format!("×{count}"));
        }
        name.count(line.copies());
        (name, quantity)
    }

    fn battery_hint(&self, session: &Session, rechargeable: bool) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        if rechargeable
            && session.mode != Mode::Nearby
            && session.mission.scenario_region().is_some()
        {
            return if session.mission.world.near_charger() {
                tr(
                    "C 충전   U 방전   충전기 사용 가능",
                    "C charge   U discharge   Charger in reach",
                )
            } else {
                tr(
                    "C 충전   U 방전   전원이 연결된 충전기 필요",
                    "C charge   U discharge   Need a powered charger",
                )
            };
        }
        if super::no_charger_on_map(&session.mission) && rechargeable {
            return if session.mode == Mode::Nearby {
                tr(
                    "충전기 없음   주운 뒤 ;에서 U 방전",
                    "No charger   Take, then ; U discharge",
                )
            } else {
                tr("충전기 없음   U 방전", "No charger   U discharge")
            };
        }
        match (session.mode, rechargeable) {
            (Mode::Nearby, true) => tr(
                "충전식   주운 뒤 ;에서 C 충전 / U 방전",
                "Rechargeable   Take, then ; C charge / U discharge",
            ),
            (Mode::Nearby, false) => tr(
                "충전 불가   주운 뒤 ;에서 U 방전",
                "Not rechargeable   Take, then ; U discharge",
            ),
            (_, false) => tr("충전 불가   U 방전", "Not rechargeable   U discharge"),
            (_, true) if session.mission.world.near_charger() => tr(
                "C 충전   U 방전   대피소 충전기 사용 가능",
                "C charge   U discharge   Shelter charger in reach",
            ),
            (_, true) => tr(
                "C 충전   U 방전   대피소 출발 지점에서 충전",
                "C charge   U discharge   Charger at shelter start",
            ),
        }
    }

    /// The controller sends the requested amount, but the cell may accept
    /// less. Show the effective change and new level before spending a turn.
    fn power_preview(&self, session: &Session, id: u64, mode: PowerMode) -> String {
        let world = &session.mission.world;
        let amount = session.menu.amount.unwrap_or(u32::MAX);
        if amount == 0 {
            return self
                .language
                .text("1 이상 입력하세요.", "Enter at least 1.")
                .into();
        }
        let Some(cell) = world.battery(id) else {
            return self
                .battery_error(&session.mission, Outcome::NotBattery)
                .into();
        };
        let (new, sign, delta) = match world.battery_preview(id, amount, mode == PowerMode::Charge)
        {
            Outcome::Charged(n) => (cell.charges + n, '+', n),
            Outcome::Discharged(n) => (cell.charges - n, '-', n),
            reason => return self.battery_error(&session.mission, reason).into(),
        };
        let time = seconds(u64::from(world.elapsed_cost(MOVES_PER_TURN)));
        format!(
            "#{id}   {} → {new}/{}   {sign}{delta}   {time}s",
            cell.charges, cell.capacity
        )
    }

    /// Show the liquid separately from the container's external dimensions.
    fn liquid_label(&self, game: &Mission, id: u64) -> Option<String> {
        let world = &game.world;
        let kind = world.instance(id)?.kind;
        if world.item_definition(kind)?.container.is_none() {
            return super::held::label(self.language, world, id);
        }
        let capacity = world.item_definition(kind)?.container.as_ref()?.capacity_ml;
        if let Some(label) = super::containers::solids_label(self.language, world, id) {
            return Some(label);
        }
        let Some(stack) = world.contents(id) else {
            return Some(format!(
                "{}   0/{capacity}ml",
                self.language.text("비어 있음", "Empty")
            ));
        };
        let volume = world.item_definition(stack.kind)?.volume_for(stack.charges);
        let (_, name) = self.item(game, stack.kind);
        Some(format!(
            "#{} {} ×{}   {volume}/{capacity}ml",
            stack.id,
            fit_name(name, 14),
            stack.charges
        ))
    }

    /// The same physical copy and key order drive the detail page, its
    /// clickable rows and the sidebar. A narrow screen pages the actions.
    fn item_actions(
        &self,
        session: &Session,
        it: ItemInstance,
        cursor: usize,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.min(85).saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let game = &session.mission;
        let world = &game.world;
        let actions = session.selector_commands(self.language);
        let (weight, volume) = world.dimensions(it);
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   #{:<3}   {}/{}",
                    tr("물품 행동", "Item actions"),
                    it.id,
                    cursor + 1,
                    actions.len()
                )),
            ),
            self.paint(MINT, line(&self.listed_name(game, it).to_string())),
            line(&format!(
                "{}   {}{}",
                self.item_quantity(game, it),
                compact_measurements(weight, volume),
                self.note(world, it.id)
            )),
        ];
        lines.extend(
            self.weapon_status(game, it.id, cols)
                .or_else(|| self.armor_status(game, it.id, cols)),
        );
        if let Some(label) = self.liquid_label(game, it.id) {
            lines.push(line(&label));
        }
        if let Some(food) = world.food(it.id) {
            lines.extend(
                self.food_details(world, it.id, food, width)
                    .into_iter()
                    .map(|s| s.replacen("! ", "E ", 1)),
            );
        }
        lines.push(self.paint(DIM, line(&"─".repeat(width))));
        let page = usize::from(rows).saturating_sub(lines.len() + 5).max(1);
        let start = cursor / page * page;
        for (index, (key, label)) in actions.iter().enumerate().skip(start).take(page) {
            let active = index == cursor;
            let marker = if active { '>' } else { ' ' };
            let row = line(&format!("{marker} #{}   [{key}]  {label}", index + 1));
            lines.push(self.paint(if active { AMBER } else { PALE }, row));
        }
        lines.push(line(tr(
            "↑↓ 행동 선택   Enter 실행   Esc 소지품",
            "↑↓ choose action   Enter select   Esc inventory",
        )));
        lines
    }

    /// The same question and physical choices feed both the terminal and
    /// the browser. No selection key depends on a translated item name.
    pub(super) fn pickup_question(&self, session: &Session) -> Option<String> {
        let list = session.menu.pickup.as_ref()?;
        let choice = list.overflow?;
        let world = &session.mission.world;
        let id = if choice.disposing {
            choice.held?
        } else {
            session.menu.id?
        };
        let name = self.listed_name(&session.mission, world.instance(id)?);
        let name = name.to_string();
        let name = if choice.disposing {
            name
        } else {
            choice.target_name(name)
        };
        let problem = choice.problem(world, session.menu.id?, list);
        Some(match (choice.disposing, self.language.korean()) {
            (false, false) => match problem {
                Some(PickupProblem::TooHeavy) => format!("The {name} is too heavy!"),
                Some(PickupProblem::Filled) => format!("Can't stash {name} while it's not empty"),
                _ => format!("Not enough capacity to stash {name}."),
            },
            (false, true) => match problem {
                Some(PickupProblem::TooHeavy) => format!("{name}(은)는 너무 무겁다!"),
                Some(PickupProblem::Filled) => {
                    format!("{name}(이)가 비어 있지 않으면 보관할 수 없습니다.")
                }
                _ => format!("{name} 보관 공간이 부족합니다."),
            },
            (true, false) => format!("Stop wielding {name}?"),
            (true, true) => format!("{name}(을)를 내려놓습니까?"),
        })
    }

    pub(super) fn items(
        &self,
        session: &Session,
        items: &[ItemInstance],
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &session.mission.world;
        let menu = &session.menu;
        let nearby = session.mode == Mode::Nearby;
        let power_controls = session.battery_controls_enabled();
        let width = usize::from(cols.min(85) - 4);
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width)));
        let index = menu.index(items);
        let selected = index.map(|i| items[i]);
        let stacks = menu.stacks(world, session.mode);
        if let (Some(cursor), Some(it)) = (menu.detail_cursor(), selected) {
            return self.item_actions(session, it, cursor, cols, rows);
        }
        if let Some(pair) = self.compared_items(session) {
            return self.comparison_lines(&pair, width, rows);
        }
        if let Some(menu) = &menu.maintenance {
            return self.maintenance_panel(session, &menu.method, menu.offset, width, rows);
        }
        let deploy = selected
            .filter(|_| !session.mission.phase.finished())
            .and_then(|it| world.robot_deployment(it.id));
        let deploy_line = |plan: crt_core::RobotDeployment<'_>| {
            let label = if plan.random {
                tr("A 자동 배치", "A auto-deploy")
            } else {
                tr("A 로봇 배치", "A deploy robot")
            };
            let mood = match plan.guaranteed_friendly {
                Some(true) if plan.is_pet => tr("반려", "pet"),
                Some(true) => tr("우호", "friendly"),
                Some(false) => tr("적대", "hostile"),
                None => tr("적대 가능", "may turn hostile"),
            };
            format!(
                "{label}  HP {}  {}{}  {mood}",
                plan.hp,
                plan.moves,
                tr("행동점", " moves")
            )
        };
        let title = if let Some(title) = menu.selector_title(self.language) {
            title
        } else if menu.gun_mods {
            tr("총기 부착물", "GUN MODS")
        } else if let Some(mode) = menu.power {
            match mode {
                PowerMode::Charge => tr("배터리 충전", "CHARGE"),
                PowerMode::Discharge => tr("배터리 방전", "DISCHARGE"),
            }
        } else if menu.pour_from.is_some() {
            tr("받을 용기", "POUR INTO")
        } else if nearby {
            tr("주변 물건", "NEARBY")
        } else {
            tr("소지품", "CARRIED")
        };
        let here = world.player();
        let order = match menu.sort {
            Sort::Id => tr("번호", "ID"),
            Sort::Name => tr("이름", "Name"),
            Sort::Weight => tr("무게", "Weight"),
            Sort::Volume => tr("부피", "Volume"),
        };
        let load = world.load();
        let summary = if session.mission.survival {
            format!(
                "{} / {} g    {} / {} ml    {} {}",
                grams(load.weight_mg),
                load.capacity_mg / 1000,
                load.volume_ml,
                load.storage_ml,
                tr("속도", "Speed"),
                world.speed()
            )
        } else {
            format!("{} g    {} ml", grams(load.weight_mg), load.volume_ml)
        };
        let overloaded = load.weight_mg > load.capacity_mg;
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{title}   {}/{}    @ {},{}    {}",
                    index.map_or(0, |i| i + 1),
                    items.len(),
                    here.x,
                    here.y,
                    tr("일시 정지", "PAUSED")
                )),
            ),
            self.paint(if overloaded { DANGER } else { MINT }, line(&summary)),
            if menu.power.is_some() {
                let amount = menu
                    .amount
                    .map_or_else(|| tr("최대", "max").to_owned(), |n| format!("{n}_"));
                line(&format!("{}  {amount}", tr("입력량", "Amount")))
            } else if session.category_navigation() {
                line(&format!(
                    "{}   T {order}   / {}",
                    tr("분류별 이동  Tab 물품별", "Category mode  Tab items"),
                    menu.filter
                ))
            } else {
                line(&format!(
                    "T {}  {order}    / {}  {}{}",
                    tr("정렬", "Sort"),
                    tr("필터", "Filter"),
                    menu.filter,
                    if menu.editing { "_" } else { "" }
                ))
            },
            // The ground can belong to somebody even when every item is loose.
            match selected.and_then(|it| {
                // The faction of the item itself, else that of its ground.
                let own = world
                    .item_owner(it.id)
                    .map(|id| self.language.faction_name(world, id));
                own.or_else(|| {
                    let owner = world.land_owner(it.position?)?;
                    Some(
                        self.language
                            .lookup_inline(owner, None, None)
                            .unwrap_or(owner)
                            .to_owned(),
                    )
                })
            }) {
                Some(owner) => self.paint(AMBER, line(&format!("{} {owner}", tr("소유", "Owner")))),
                None => rule.clone(),
            },
        ];
        #[cfg(feature = "lua")]
        if let Some((_, q, yes)) = menu.pending_callback(world, session.mode) {
            let help = if yes {
                tr("Y 진행  N 취소", "Y proceed  N cancel")
            } else {
                tr("Y 중단  N 놓기", "Y veto  N drop")
            };
            lines[1] = self.paint(AMBER, line(&q));
            lines[2] = self.paint(WATER, line(help));
        }
        let ItemLayout {
            page,
            show_details,
            show_food,
        } = ItemLayout::new(session, items, rows);
        let start = index.unwrap_or(0) / page * page;
        // BN marks the items that leave with a bag even when the player
        // only selected the bag. Keep their marks separate from manual ones.
        let automatic: std::collections::BTreeSet<_> = menu
            .drop
            .iter()
            .flat_map(|drop| drop.plan(world).drops)
            .filter(|entry| entry.automatic)
            .map(|entry| entry.id)
            .collect();
        for i in start..start + page {
            let Some((it, stack)) = items.get(i).zip(stacks.get(i)) else {
                lines.push(
                    if i == 0 && menu.pour_from.is_some() && menu.filter.is_empty() {
                        line(tr(
                            "가까이에 받을 용기가 없습니다.",
                            "No suitable container in reach.",
                        ))
                    } else if i == 0
                        && nearby
                        && menu.filter.is_empty()
                        && sealed_item_nearby(world, here)
                    {
                        line(tr(
                            "봉인된 보관함 안입니다. | X 강타로 깨서 꺼내세요.",
                            "Sealed container here. Smash open with | X bash.",
                        ))
                    } else if i == 0 {
                        line(tr("표시할 물건이 없습니다.", "No matching items."))
                    } else {
                        String::new()
                    },
                );
                continue;
            };
            let active = Some(i) == index;
            let marker = if active { '>' } else { ' ' };
            let location = if let Some(p) = it.position {
                format!("({},{})", p.x, p.y)
            } else if it.equipped {
                tr("장착", "Equipped").into()
            } else if world.load().storage_ml == 0 {
                tr("소지", "Carried").into()
            } else {
                tr("가방", "Bag").into()
            };
            let (weight, volume) = stack.dimensions(world);
            let (name, quantity) = self.line_label(&session.mission, stack, menu.drop.is_some());
            let letter = stack.letter(world).unwrap_or(' ');
            // BN puts a star before a favourite.
            let star = if world.item_favorite(it.id) { '*' } else { ' ' };
            // BN marks items to drop with a plus, or # for a part of a stack.
            let compared =
                menu.compare
                    .as_ref()
                    .map_or('#', |compare| if compare.marked(stack) { '+' } else { '-' });
            let sign = menu
                .drop
                .as_ref()
                .map_or(compared, |drop| match drop.marked(stack) {
                    0 if stack.items().iter().any(|it| automatic.contains(&it.id)) => '\\',
                    0 => '-',
                    n if n < stack.drop_units(world) => '#',
                    _ => '+',
                });
            let prefix = format!("{marker}{letter}{sign}{:<3}{star}", it.id);
            let fresh = (world.needs().is_some() && menu.pour_from.is_none())
                .then(|| self.compact_freshness(world, it.id))
                .flatten();
            let fresh_seg = fresh.as_deref().map_or(String::new(), |t| format!(" {t}"));
            let detail = format!(
                "{fresh_seg} {quantity}   {location}  {}g  {volume}ml",
                grams(weight)
            );
            let detail = if prefix.width() + name.width() + detail.width() > width {
                let sizes = compact_measurements(weight, volume);
                let compact = format!("{fresh_seg} {quantity} {location} {sizes}");
                if fresh.is_some() && prefix.width() + 4 + compact.width() > width {
                    format!("{fresh_seg} {quantity} {sizes}")
                } else {
                    compact
                }
            } else {
                detail
            };
            let room = width.saturating_sub(prefix.width() + detail.width());
            let label = name.fit(room);
            let gap = " ".repeat(room.saturating_sub(label.width()));
            let color = if active {
                AMBER
            } else if it.equipped {
                MINT
            } else {
                PALE
            };
            lines.push(self.paint(color, line(&format!("{prefix}{label}{gap}{detail}"))));
        }
        lines.push(rule);
        let shortcuts = tr(
            "Esc 취소   P 저장   R 재시작   Q 종료",
            "Esc cancel   P save   R restart   Q quit",
        );
        // The answer of Enter is in brackets.
        let answers = if menu.chose_yes {
            tr("Y [예]  N 아니오", "Y [Yes]  N No")
        } else {
            tr("Y 예  N [아니오]", "Y Yes  N [No]")
        };
        if let Some(it) = selected
            .filter(|it| menu.confirm_meal && crate::controls::asks_before_undressing(world, it.id))
        {
            if crate::controls::items::drop_needs_review(world, it) {
                let review = tr(
                    "공간 부족. 함께 내려놓을 물품을 볼까요?",
                    "No room. Review other items to drop?",
                );
                lines.push(self.paint(AMBER, line(review)));
                lines.push(line(answers));
                lines.push(line(shortcuts));
                return lines;
            }
            let name = self.name_of(&session.mission, Some(it.id), it.kind);
            lines.push(self.paint(
                AMBER,
                line(&if self.language.korean() {
                    format!("{name}: 소지품에 넣을 공간이 없습니다. 바닥에 놓을까요?  {answers}")
                } else {
                    format!("No room in inventory for your {name}.  Drop it?  {answers}")
                }),
            ));
            lines.push(line(shortcuts));
            return lines;
        }
        if let Some(meal) = selected
            .filter(|_| menu.confirm_meal)
            .and_then(|it| world.meal_preview(it.id))
        {
            let drink = selected
                .and_then(|it| world.food(it.id))
                .is_some_and(|food| food.stats.drink);
            for warning in meal.warnings {
                let (ko, en) = super::needs::warning_words(warning);
                lines.push(self.paint(DANGER, line(tr(ko, en))));
            }
            lines.push(self.paint(
                AMBER,
                line(&format!(
                    "{}  {answers}",
                    if drink {
                        tr("그래도 마실까요?", "Drink it anyway?")
                    } else {
                        tr("그래도 먹을까요?", "Eat it anyway?")
                    }
                )),
            ));
            lines.push(line(shortcuts));
            return lines;
        }
        if let Some(plan) = deploy.filter(|_| menu.deploying) {
            lines.push(self.paint(WATER, line(&deploy_line(plan))));
            lines.push(self.paint(
                AMBER,
                line(tr(
                    "로봇을 놓을 방향을 고르세요.  1~9 또는 방향키",
                    "Deploy where?  Numpad direction or arrows",
                )),
            ));
            if plan.loads_ammo {
                lines.push(line(tr(
                    "적대로 깨어나도 소지한 호환 탄약을 가져갑니다.",
                    "Takes compatible ammo even if it turns hostile.",
                )));
            }
            lines.push(line(shortcuts));
            return lines;
        }
        if menu.gun_mods {
            let preview = selected.map_or_else(
                || tr("부착물을 선택하세요.", "Select an attachment.").to_owned(),
                |it| {
                    let part = world
                        .map()
                        .catalog()
                        .gun_mod_stats(it.kind)
                        .expect("fitted gunmod");
                    let hint = match world.gun_mod_cost(it.id, true) {
                        Ok(_) => tr("G / Enter 분리", "G / Enter remove"),
                        Err(reason) => self.ranged_error(reason),
                    };
                    let location = information::place(self.language, &part.location);
                    let mut hint = format!("{hint}   #{} {location}", it.id);
                    hint.push_str(self.dust_word(world.dusty(it.id)));
                    if let Some((damage, limit)) = world.gun_mod_damage(it.id) {
                        hint.push_str(&format!("  {} {damage}/{limit}", tr("손상", "wear")));
                    }
                    hint
                },
            );
            lines.push(self.paint(WATER, line(&preview)));
            lines.push(line(tr(
                "W/S 선택   숫자 번호 입력",
                "W/S select   Type item ID",
            )));
            lines.push(line(shortcuts));
            return lines;
        }
        if let (Some(mode), Some(it)) = (menu.power, selected) {
            lines.push(self.paint(WATER, line(&self.power_preview(session, it.id, mode))));
            lines.push(self.paint(
                AMBER,
                line(tr(
                    "숫자로 양 입력   비워 두면 최대량",
                    "Type an amount or leave blank for maximum.",
                )),
            ));
            lines.push(line(tr(
                "Enter / . 확인   Backspace 지우기",
                "Enter / . confirm   Backspace erase",
            )));
            lines.push(line(shortcuts));
            return lines;
        }
        if let Some(confirm) = menu.selector_confirm(self.language) {
            if let Some(prompt) = menu.letter {
                lines.push(self.paint(WATER, line(&self.letter_prompt(prompt))));
            } else if let (Some(it), Some(i)) = (selected, index) {
                let name = self.listed_name(&session.mission, it);
                let count = menu.count.unwrap_or(it.count);
                let detail = if let Some(drop) = &menu.drop {
                    let typed = drop.quantity.map_or(String::new(), |n| format!("   {n}_"));
                    format!(
                        "#{}   {}/{}   {name}{typed}",
                        it.id,
                        drop.marked(&stacks[i]),
                        stacks[i].drop_units(world)
                    )
                } else if menu.drop_selector() {
                    format!("#{}   ×{count}   {name}", it.id)
                } else {
                    format!("#{}   {name}{}", it.id, self.note(world, it.id))
                };
                lines.push(self.paint(WATER, line(&detail)));
                if !menu.editing && !menu.aiming {
                    if let Some(food) = world.food(it.id) {
                        lines.extend(
                            self.food_details(world, it.id, food, width)
                                .into_iter()
                                .map(|s| s.replacen("! ", "", 1)),
                        );
                    }
                    lines.extend(
                        self.weapon_status(&session.mission, it.id, cols)
                            .or_else(|| self.armor_status(&session.mission, it.id, cols)),
                    );
                    if let Some(label) = self.liquid_label(&session.mission, it.id) {
                        lines.push(line(&label));
                    }
                }
            } else if let Some(id) = menu.id {
                lines.push(line(&format!(
                    "#{id}   {}",
                    tr("목록에 없는 번호", "ID outside this list")
                )));
            }
            let help = if menu.editing {
                tr(
                    "Enter 검색   Backspace 지우기   Esc 취소",
                    "Enter filter   Backspace erase   Esc cancel",
                )
                .to_owned()
            } else if menu.aiming {
                tr(
                    "놓을 방향을 선택하세요.  방향키 또는 1~9   Esc 취소",
                    "Drop where?   Arrows or numpad   Esc cancel",
                )
                .to_owned()
            } else if menu.letter.is_some() {
                tr("Esc 취소", "Esc cancel").to_owned()
            } else {
                format!(
                    "↑↓ {}   Enter {confirm}   Esc {}   Tab {}",
                    tr("선택", "select"),
                    tr("뒤로", "back"),
                    if menu.by_category {
                        tr("물품", "items")
                    } else {
                        tr("종류", "category")
                    }
                )
            };
            lines.push(self.paint(AMBER, line(&help)));
            if menu.drop_selector() && !menu.editing && !menu.aiming {
                if !automatic.is_empty() {
                    lines.push(self.paint(
                        AMBER,
                        line(tr("\\ 함께 내려놓을 물품", "\\ Also dropped with the bag")),
                    ));
                }
                lines.push(line(if menu.drop.is_some() {
                    tr(
                        "→ 고르기   , 모두   숫자 수량   +/− 조절",
                        "→ mark   , all   digits: count   +/− adjust",
                    )
                } else {
                    tr("* 수량 입력   +/− 조절", "* set count   +/− adjust")
                }));
            }
            return lines;
        }
        let tailoring = selected
            .filter(|it| {
                world.tailoring_enabled()
                    && (world.armor_damage(it.id) == Some(0)
                        || world.weapon_condition(it.id).is_some_and(|c| c.damage == 0))
                    && !menu.editing
                    && !menu.aiming
                    && menu.pour_from.is_none()
                    && !session.mission.phase.finished()
            })
            .and_then(|it| session.mission.repair_preview(it.id))
            .and_then(|c| Some((c.tailoring?, c)));
        let detail = if let Some(it) = selected {
            let count = menu.count.unwrap_or(it.count);
            let (action, cost) = if let Some(from) = menu.pour_from {
                let cost = match world.pour_preview(from, it.id) {
                    Outcome::Poured(_) => Ok(MOVES_PER_TURN),
                    reason => Err(reason),
                };
                (tr("따르기", "Pour"), cost)
            } else if nearby {
                let take = tr("줍기", "Take");
                match world.pickup_preview(it.id) {
                    Outcome::Worn(_) | Outcome::Wielded(_) if session.mission.asks_at_pickup() => (
                        tr("처리 방법 선택", "Choose action"),
                        Err(Outcome::NoStorage),
                    ),
                    _ if session.mission.asks_at_pickup()
                        && world.pickup_problem(it.id) == Some(PickupProblem::Filled) =>
                    {
                        (tr("처리 방법 선택", "Choose action"), Ok(MOVES_PER_TURN))
                    }
                    Outcome::Wielded(_) => (tr("집어 들기", "Wield"), Ok(MOVES_PER_TURN)),
                    Outcome::Worn(_) => (tr("집어 입기", "Wear"), Ok(MOVES_PER_TURN)),
                    Outcome::PickedUp(_) => (take, Ok(MOVES_PER_TURN)),
                    reason => (take, Err(reason)),
                }
            } else {
                (tr("버리기", "Drop"), world.drop_cost(it.id, count))
            };
            let time = match cost {
                Ok(moves) => format!("{}s", seconds(u64::from(world.elapsed_cost(moves)))),
                Err(Outcome::NeedsContainer) => tr("용기 필요", "Needs container").into(),
                Err(Outcome::CannotDrop) => tr("내려놓기 불가", "Cannot drop").into(),
                Err(Outcome::NoStorage) => tr("수납 불가", "No room").into(),
                Err(Outcome::HandsBusy) if menu.pour_from.is_some() => {
                    tr("방패를 먼저 벗으세요.", "Remove your shield first.").into()
                }
                Err(Outcome::HandsBusy) => tr("양손 무기·방패 충돌", "Hands busy").into(),
                Err(Outcome::TooHeavy) => tr("무게 초과", "Too heavy").into(),
                Err(Outcome::ContainerFull) => tr("용량 초과", "Container full").into(),
                Err(_) => tr("수량 오류", "Invalid count").into(),
            };
            let name = &self.listed_name(&session.mission, it).to_string();
            if let Some((t, c)) = &tailoring {
                let prefix = format!("{action} ×{count} {time} #{} ", it.id);
                let tool = self
                    .language
                    .item_name_by_id(world.map().catalog(), &c.tool);
                let cost = format!(
                    "  | M {} {tool} −{} {}s",
                    tr("보수", "Mend"),
                    t.charges,
                    seconds(u64::from(t.moves))
                );
                let name = fit_name(name, width.saturating_sub(prefix.width() + cost.width()));
                format!("{prefix}{name}{cost}")
            } else {
                let note = self.note(world, it.id);
                let dust = self.dust_word(world.dusty(it.id));
                format!("{action} ×{count}  {time}   #{}  {name}{dust}{note}", it.id)
            }
        } else if let Some(id) = menu.id {
            format!("#{id}   {}", tr("목록에 없는 번호", "ID outside this list"))
        } else {
            String::new()
        };
        let detail = menu
            .letter
            .map_or(detail, |prompt| self.letter_prompt(prompt));
        lines.push(self.paint(WATER, line(&detail)));
        if let Some(it) = selected {
            let values = world.unsupported_relic_values(it.id);
            let rows = self.relic_note(&values, width);
            lines.extend(rows.iter().map(|row| self.paint(AMBER, line(row))));
        }
        if show_food && !menu.aiming && !menu.editing {
            if let Some((id, food)) = selected.and_then(|it| Some((it.id, world.food(it.id)?))) {
                lines.extend(self.food_details(world, id, food, width));
            }
        }
        // The last spare row keeps the weapon state visible alongside the
        // contents of a wieldable container without moving the selection.
        if let Some(status) = selected.and_then(|it| {
            self.weapon_status(&session.mission, it.id, cols)
                .or_else(|| self.armor_status(&session.mission, it.id, cols))
        }) {
            lines.push(status);
        }
        if world.combat_enabled() {
            let stats = selected.and_then(|it| {
                if world.gun_mods_enabled()
                    && !nearby
                    && menu.pour_from.is_none()
                    && !menu.editing
                    && !menu.aiming
                {
                    if let Some(part) = world.map().catalog().gun_mod_stats(it.kind) {
                        let mut hint = match world.gun_mod_cost(it.id, false) {
                            Ok(moves)
                                if world.advanced_gun_mods_enabled()
                                    && part.needs_installation_roll(world.burst_fire_enabled()) =>
                            {
                                let odds = world.gun_mod_odds(it.id, None).expect("checked part");
                                let label = if part.permanent {
                                    tr("영구", "Permanent")
                                } else {
                                    tr("장착", "Install")
                                };
                                let mut hint = format!(
                                    "G {label} {}%  {} {}%  {}s",
                                    odds.success,
                                    tr("실패 시 손상", "risk"),
                                    odds.damage,
                                    seconds(u64::from(world.elapsed_cost(moves)))
                                );
                                for (key, kit) in [
                                    ('H', crt_core::GunModKit::Firearm),
                                    ('N', crt_core::GunModKit::Gunsmith),
                                ] {
                                    if let Ok(o) = world.gun_mod_odds(it.id, Some(kit)) {
                                        hint.push_str(&format!(
                                            "  {key} {}%/-{}",
                                            o.success, o.charges
                                        ));
                                    }
                                }
                                hint
                            }
                            Ok(moves) => {
                                let label = if part.permanent {
                                    tr("영구 장착", "install permanently")
                                } else {
                                    tr("장착", "install")
                                };
                                let location = information::place(self.language, &part.location);
                                format!(
                                    "G {label}   {}s   {location}",
                                    seconds(u64::from(world.elapsed_cost(moves)))
                                )
                            }
                            Err(reason) => self.ranged_error(reason).to_owned(),
                        };
                        if let Some((damage, limit)) = world.gun_mod_damage(it.id) {
                            hint.push_str(&format!("  {} {damage}/{limit}", tr("손상", "wear")));
                        }
                        return Some(self.paint(WATER, line(&hint)));
                    }
                    if world.weapon_instance() == Some(it.id) {
                        if let Some((_, kind)) = world.gun_mods(it.id).next() {
                            let hint = format!(
                                "G {} ×{}   {}",
                                tr("부착물 분리", "remove mod"),
                                world.gun_mods(it.id).count(),
                                self.item(&session.mission, kind).1
                            );
                            return Some(self.paint(WATER, line(&hint)));
                        }
                    }
                }
                if let Some((ammo, rounds)) = world.magazine_load(it.id) {
                    let prompt = format!(
                        "{} {rounds}   {}",
                        tr("잔탄", "Rounds left"),
                        self.item(&session.mission, ammo).1
                    );
                    return Some(self.paint(WATER, line(&prompt)));
                }
                if let Some(hint) = self.thrown_hint(world, it.kind) {
                    return Some(self.paint(AMBER, line(hint)));
                }
                if let Some(blast) = world.charge_stats(it.id).filter(|_| world.ranged_enabled()) {
                    if matches!(
                        self.thrown_label(world, it.kind),
                        Some(
                            crt_core::ThrownTool::Firecracker
                                | crt_core::ThrownTool::FirecrackerPack
                        )
                    ) {
                        let prompt = format!("{} {}s", tr("폭죽", "Firecracker"), blast.fuse);
                        return Some(self.paint(AMBER, line(&prompt)));
                    }
                    if let Some(name) = self.bomb_label(world, it.kind) {
                        let prompt = format!(
                            "{name}  {} {}s   {} {}",
                            tr("신관", "Fuse"),
                            blast.fuse,
                            tr("반경", "Radius"),
                            blast.radius
                        );
                        return Some(self.paint(AMBER, line(&prompt)));
                    }
                    let prompt = format!(
                        "{} {}s   {} {}   {} {}",
                        tr("신관", "Fuse"),
                        blast.fuse,
                        tr("폭발 반경", "Blast radius"),
                        blast.radius,
                        tr("파편 사거리", "Fragments"),
                        blast.fragment_range
                    );
                    return Some(self.paint(AMBER, line(&prompt)));
                }
                if world.ranged_enabled() && world.ranged_weapon(it.id).is_some() {
                    let prompt = if it.equipped {
                        tr(
                            "이동 화면에서 : 장전   - 탄약 빼기   * 조준",
                            "On map   : reload   - unload   * aim",
                        )
                    } else {
                        tr(
                            "손에 든 뒤 : 장전   * 조준",
                            "Wield first, then : reload   * aim",
                        )
                    };
                    return Some(self.paint(WATER, line(prompt)));
                }
                self.layer_status(&session.mission, it.id, cols)
                    .or_else(|| {
                        let def = world.item_definition(it.kind)?;
                        let condition = world.weapon_condition(it.id)?;
                        if let Some(a) = world.instance_weapon_attack(it.id) {
                            let attack = attack_name(self.language, &a.id);
                            let mut stats =
                                format!("{attack}   {} {:+}", tr("명중", "Hit"), a.to_hit);
                            for unit in &a.damage {
                                let kind = self.language.damage_type(unit.kind);
                                let value = if unit.kind == crt_core::DamageType::Bash {
                                    condition.bashing
                                } else {
                                    a.amount(unit.kind, condition.level)
                                };
                                stats.push_str(&format!("   {kind} {value}"));
                            }
                            return Some(self.paint(WATER, line(&stats)));
                        }
                        let hit = self.to_hit(&session.mission, Some(it.kind));
                        let edge = self.language.damage_type(def.edge_type());
                        let cutting = def.cutting_at_level(condition.level);
                        Some(self.paint(WATER, line(&format!("{hit}   {edge} {cutting}"))))
                    })
            });
            lines.push(stats.unwrap_or_default());
        }
        if show_details {
            let mut contents = selected
                .and_then(|it| self.liquid_label(&session.mission, it.id))
                .unwrap_or_default();
            if menu.pour_from.is_none() && !menu.editing && !menu.aiming {
                if let Some(plan) = deploy {
                    contents = deploy_line(plan);
                } else if let Some((uid, hp)) = selected.and_then(|it| world.caged_cat(it.id)) {
                    contents = format!(
                        "{} · HP {hp} · {} #{uid}",
                        tr("닭장에 고양이 있음", "Cat in cage"),
                        tr("의뢰", "Mission")
                    );
                } else if let Some(inside) = selected.and_then(|it| world.carried_creature(it.id)) {
                    let nickname = inside
                        .pet_nickname()
                        .map_or_else(String::new, |n| format!(" \"{n}\""));
                    contents = format!(
                        "{}: {}{nickname} · HP {}/{}",
                        tr("안에 있음", "Contains"),
                        self.language.creature_name(world, inside),
                        inside.hp,
                        inside.max_hp()
                    );
                } else if let Some((it, mask)) =
                    selected.and_then(|it| Some((it, world.gas_mask(it.id)?)))
                {
                    let preview;
                    let status = if mask.active && it.equipped {
                        tr("필터 사용 중", "Filter in use")
                    } else if mask.active {
                        tr("필터 준비됨  착용 시 작동", "Filter ready  Wear to use")
                    } else if world.tool_charges(it.id) == Some(0) {
                        tr("필터 소진", "Filter empty")
                    } else if !nearby
                        && !session.mission.phase.finished()
                        && world.can_prepare_gas_mask(it.id)
                    {
                        let action = tr("A 필터 준비", "A prepare filter");
                        match world
                            .item_definition(it.kind)
                            .map(|def| def.charges_per_use)
                        {
                            Some(cost) if cost > 0 => {
                                preview = format!("{action}   {} −{cost}", tr("잔량", "Charges"));
                                &preview
                            }
                            _ => action,
                        }
                    } else {
                        tr("필터 미준비", "Filter off")
                    };
                    contents = format!(
                        "{status}   {} {}/100",
                        tr("흡수", "Absorbed"),
                        mask.absorbed
                    );
                } else if !nearby
                    && !session.mission.phase.finished()
                    && selected.is_some_and(|it| world.can_blow_dog_whistle(it.id))
                {
                    contents = tr(
                        "A 개 호루라기 불기 · 온순 상태 전환",
                        "A blow dog whistle · Toggle docility",
                    )
                    .into();
                } else if let Some(shield) = selected
                    .filter(|it| {
                        world.equipment_blocks_enabled()
                            && it.equipped
                            && world
                                .item_definition(it.kind)
                                .is_some_and(|d| d.flags.contains("BLOCK_WHILE_WORN"))
                            && world.armor_stats(it.kind).is_some()
                    })
                    .map(|it| it.id)
                {
                    contents = if world.blocking_instance() == Some(shield) {
                        format!(
                            "{} {} {}%  {} {}%",
                            tr("투사체 방어", "Intercept"),
                            tr("상체", "torso"),
                            world.projectile_block_chance(crt_core::BodyPart::Torso),
                            tr("다리", "leg"),
                            world.projectile_block_chance(crt_core::BodyPart::LegL)
                        )
                    } else if let Some(id) = world.blocking_instance() {
                        if world.weapon_instance() == Some(id) {
                            tr("주무기로 방어", "Parrying with weapon").to_owned()
                        } else {
                            format!("{} #{id}", tr("방어 장비", "Blocking item"))
                        }
                    } else {
                        tr("팔 부상으로 방어 불가", "Arm disabled").to_owned()
                    };
                } else if let Some(cell) = selected
                    .and_then(|it| world.battery(it.id))
                    .filter(|_| power_controls)
                {
                    contents = self.battery_hint(session, cell.rechargeable).into();
                } else if let Some(stack) = selected.and_then(|it| world.contents(it.id)) {
                    let ml = world
                        .item_definition(stack.kind)
                        .expect("liquid definition")
                        .volume_for(1);
                    contents.push_str(&format!("   F {} {ml}ml", tr("따르기", "pour")));
                } else if contents.is_empty()
                    && items.iter().any(|it| world.contents(it.id).is_some())
                {
                    contents = tr(
                        "액체가 든 용기를 선택하고 F로 따르기",
                        "Select a filled container and press F to pour.",
                    )
                    .into();
                }
            }
            lines.push(self.paint(MINT, line(&contents)));
        }
        let gear = selected
            .filter(|_| !nearby)
            .map(|it| world.gear_change(it.id));
        let action = if menu.editing {
            tr(
                "BN ID·영문 이름 입력   Enter / . 검색",
                "Type BN id or name   Enter / . to filter",
            )
        } else if menu.pour_from.is_some() {
            tr(
                "Enter / . 따르기   W/S 선택   숫자 번호 입력",
                "Enter / . pour   W/S select   Type item ID",
            )
        } else if menu.aiming {
            tr(
                "놓을 방향을 선택하세요.  1~9 또는 방향키",
                "Drop where?  Numpad direction or arrows",
            )
        } else if nearby {
            tr(
                "Enter / . 줍기   W/S 선택   숫자 번호 입력",
                "Enter / . take   W/S select   Type item ID",
            )
        } else {
            match gear {
                Some(Outcome::Worn(_)) if world.combat_enabled() => tr(
                    "Enter / . 버리기   D 방향 지정   E 착용",
                    "Enter / . drop   D direction   E wear",
                ),
                Some(Outcome::Removed(_)) if world.combat_enabled() => tr(
                    "Enter / . 버리기   D 방향 지정   E 벗기",
                    "Enter / . drop   D direction   E take off",
                ),
                Some(Outcome::Blocked)
                    if selected.is_some_and(|it| world.mutation_blocks_gear(it.kind)) =>
                {
                    tr(
                        "Enter / . 버리기   D 방향 지정   변이로 착용 불가",
                        "Enter / . drop   D direction   Mutation prevents wearing",
                    )
                }
                Some(Outcome::HandsBusy) => tr(
                    "Enter / . 버리기   D 방향   E 양손 무기·방패 충돌",
                    "Enter / . drop   D direction   E hands busy",
                ),
                Some(Outcome::NoStorage) => tr(
                    "Enter / . 버리기   D 방향 지정   E 수납 불가",
                    "Enter / . drop   D direction   E no room",
                ),
                Some(Outcome::Stowed(kind)) if world.goes_on_body(kind) => tr(
                    "Enter / . 버리기   D 방향 지정   E 넣기",
                    "Enter / . drop   D direction   E stow",
                ),
                Some(
                    Outcome::Worn(_)
                    | Outcome::Removed(_)
                    | Outcome::Wielded(_)
                    | Outcome::Stowed(_),
                ) => tr(
                    "Enter / . 버리기   D 방향 지정   E 장착·해제",
                    "Enter / . drop   D direction   E equip / stow",
                ),
                _ => tr(
                    "Enter / . 버리기   D 방향 지정",
                    "Enter / . drop   D direction",
                ),
            }
        };
        // A garment has two places: the body and the hands.
        let place = selected
            .filter(|_| !nearby && !menu.aiming && !menu.editing && menu.pour_from.is_none())
            .filter(|it| world.goes_on_body(it.kind) || world.has_sling(it.id))
            .and_then(|it| {
                match world.wear_change(it.id) {
                    Outcome::Worn(_) => return Some(tr("  & 입기", "  & wear")),
                    Outcome::Removed(_) => return Some(tr("  & 벗기", "  & take off")),
                    _ if world.has_sling(it.id) => return None,
                    _ => {}
                }
                let hold = world.weapon_instance() != Some(it.id)
                    && matches!(world.wield_change(it.id), Outcome::Wielded(_));
                hold.then(|| tr("  X 들기", "  X hold"))
            })
            .filter(|place| action.width() + place.width() <= width);
        let action = format!("{action}{}", place.unwrap_or_default());
        lines.push(self.paint(AMBER, line(&action)));
        let show_gear_hint =
            !nearby && !menu.aiming && !menu.editing && !session.mission.phase.finished();
        let source;
        let work = selected.filter(|_| {
            !menu.editing
                && !menu.aiming
                && !session.mission.phase.finished()
                && world.repair_outcomes()
        });
        let pending = work.and_then(|it| {
            [
                ("B", ItemWork::Study),
                ("M", ItemWork::Repair),
                ("Z", ItemWork::Dismantle),
            ]
            .into_iter()
            .find_map(|(key, task)| world.work_remaining(it.id, task).map(|n| (key, n)))
        });
        let hint = if let Some(from) = menu.pour_from {
            let contents = self
                .liquid_label(&session.mission, from)
                .unwrap_or_default();
            source = format!("{} #{from}   {contents}", tr("출발 용기", "From"));
            &source
        } else if !menu.editing
            && !menu.aiming
            && selected.is_some_and(|it| world.caged_cat(it.id).is_some())
        {
            tr(
                "닭장을 분해하거나 수리하려면 먼저 방생하세요.",
                "Release the cat before dismantling or repair.",
            )
        } else if let Some((key, moves)) = pending {
            source = format!(
                "{key} {} {:.2}s",
                tr("작업 계속 · 남은 시간", "resume · remaining"),
                f64::from(moves) / 100.
            );
            &source
        } else if let Some(text) = work
            .filter(|_| world.gun_upkeep())
            .and_then(|it| self.gun_hint(session, it.id))
        {
            source = text;
            &source
        } else if let Some(options) = work
            .map(|it| world.gun_maintenance_options(it.id))
            .filter(|o| !o.is_empty())
        {
            let id = work.expect("selected gun").id;
            source = if let Some(left) = options.iter().find_map(|(method, _)| {
                world.work_remaining(id, crt_core::crafting::ItemWork::Maintain(method.clone()))
            }) {
                format!(
                    "L {}  {}s",
                    tr("총기 정비 계속", "resume gun maintenance"),
                    seconds(u64::from(left))
                )
            } else {
                format!(
                    "L {}   ×{}",
                    tr("총기 정비", "Gun maintenance"),
                    options.len()
                )
            };
            &source
        } else if !menu.editing
            && !menu.aiming
            && !session.mission.phase.finished()
            && session.mission.recipes().is_some_and(|r| {
                selected.is_some_and(|it| r.chapter(world.item_id(it.kind)).is_some())
            })
        {
            tr(
                "B 한 장 읽기   Z 종이로 분해",
                "B read a chapter   Z dismantle into paper",
            )
        } else if let Some((t, c)) = tailoring.as_ref().filter(|_| {
            // A refused equip key matters more than reinforcing a weapon.
            !(show_gear_hint
                && gear == Some(Outcome::HandsBusy)
                && selected.is_some_and(|it| world.armor_damage(it.id).is_none()))
        }) {
            use crt_core::crafting::Adjustment;
            let action = match t.action {
                Adjustment::Refit => tr("맞춤", "fit"),
                Adjustment::Downsize => tr("줄이기", "downsize"),
                Adjustment::Upsize => tr("늘리기", "upsize"),
                Adjustment::Reinforce => tr("보강", "reinforce"),
            };
            let material = self
                .language
                .item_name_by_id(world.map().catalog(), &c.material);
            let mut line = format!(
                "M {action} {:.1}% {} {:.1}% {material}×{}",
                f32::from(c.success) / 100.,
                tr("손상", "damage"),
                f32::from(c.damage) / 100.,
                c.needed
            );
            if let Some(it) = selected.filter(|it| {
                !it.equipped
                    && session
                        .mission
                        .recipes()
                        .is_some_and(|r| r.disassembly(world.item_id(it.kind)).is_some())
            }) {
                line.push_str(if world.crafted_from(it.id).is_some() {
                    tr(" Z 제작할 때 쓴 재료", " Z original inputs")
                } else {
                    tr("  Z 분해", "  Z dismantle")
                });
            } else if t.encumbrance != t.after {
                line.push_str(&format!(
                    "  {} {}→{}",
                    tr("부담", "Enc"),
                    t.encumbrance,
                    t.after
                ));
            }
            source = line;
            &source
        } else if !menu.editing
            && !menu.aiming
            && !session.mission.phase.finished()
            && session.mission.recipes().is_some()
            && selected.is_some_and(|it| {
                (world.weapon_condition(it.id).is_some_and(|c| c.damage > 0)
                    || world.armor_damage(it.id).is_some_and(|n| n > 0))
                    && !(world.gun_upkeep() && world.firearm(it.id))
            })
        {
            if let Some(c) = work.and_then(|it| session.mission.repair_preview(it.id)) {
                let material = self
                    .language
                    .item_name_by_id(world.map().catalog(), &c.material);
                source = format!(
                    "M {} {:.1}%  {} {:.1}%  {material} ×{}",
                    tr("수리", "repair"),
                    f32::from(c.success) / 100.,
                    tr("손상", "damage"),
                    f32::from(c.damage) / 100.,
                    c.needed
                );
                &source
            } else {
                tr(
                    "M 수리   맞는 도구와 재료 필요",
                    "M mend with matching tools and materials",
                )
            }
        } else if !menu.editing
            && !menu.aiming
            && !session.mission.phase.finished()
            && session.mission.recipes().is_some_and(|r| {
                selected.is_some_and(|it| {
                    !it.equipped && r.disassembly(world.item_id(it.kind)).is_some()
                })
            })
        {
            if work.is_some_and(|it| world.crafted_from(it.id).is_some()) {
                tr(
                    "Z 분해   제작할 때 쓴 재료를 회수합니다.",
                    "Z dismantle   Recover the original inputs.",
                )
            } else {
                tr(
                    "Z 분해   회수한 재료는 발밑에 둡니다.",
                    "Z dismantle   Recovered parts land here.",
                )
            }
        } else if let Some((id, slot, kind, action)) =
            selected.filter(|_| show_gear_hint).and_then(|it| {
                let (slot, kind, action) = world.carried_remedy_use(it.id)?;
                Some((it.id, slot, kind, action))
            })
        {
            source = match world.carried_remedy_denial(id, slot) {
                None => {
                    let verb = if world.remedy_disinfects(&action.rule) {
                        tr("소독", "Disinfect")
                    } else {
                        tr("치료", "Apply")
                    };
                    let time = world
                        .remedy_elapsed_cost(kind, action)
                        .map_or_else(String::new, |m| format!("  {}s", seconds(u64::from(m))));
                    match world.remedy_choice(&action.rule) {
                        Some(part) => {
                            format!("! {verb} {}{time}", self.language.body_part(part))
                        }
                        None => format!("! {verb}{time}"),
                    }
                }
                Some(denial) => {
                    let msg = super::uses::remedy_denial_message(world, kind, &denial);
                    format!("! {}", msg.text(self.language))
                }
            };
            &source
        } else if show_gear_hint && gear == Some(Outcome::HandsBusy) {
            if selected.is_some_and(|it| world.weapon_stats(it.kind).is_some()) {
                tr(
                    "W/S 선택   방패를 먼저 벗으세요.",
                    "W/S select   Remove your shield first.",
                )
            } else {
                tr(
                    "W/S 선택   양손 무기를 먼저 넣으세요.",
                    "W/S select   Stow your two-handed weapon first.",
                )
            }
        } else if show_gear_hint
            && selected.is_some_and(|it| world.shield_instance() == Some(it.id))
        {
            tr(
                "W/S 선택   방패 옮기기   [ 왼쪽   ] 오른쪽",
                "W/S select   Move shield   [ left   ] right",
            )
        } else if show_gear_hint
            && matches!(gear, Some(Outcome::Worn(kind)) if world.armor_stats(kind).is_some_and(|armor| armor.is_shield()))
        {
            tr(
                "W/S 선택   E 착용 후 [ 왼쪽   ] 오른쪽",
                "W/S select   E to wear, then [ left   ] right",
            )
        } else if show_gear_hint
            && world.combat_enabled()
            && matches!(gear, Some(Outcome::Worn(kind)) if super::hands::hand_armor(&session.mission, kind).is_none())
        {
            tr(
                "W/S 선택   같은 겹에서 부위가 겹치면 교체",
                "W/S select   Overlap on the same layer swaps gear",
            )
        } else if show_gear_hint
            && world.ranged_enabled()
            && selected.is_some_and(|it| world.can_throw(it.id))
        {
            if world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
                tr(
                    "W/S 선택   숫자 입력   * 수량   @ 투척   O 즐겨찾기",
                    "W/S select   ID   * count   @ throw   O Favorite",
                )
            } else {
                tr(
                    "W/S 선택   숫자 번호 입력   * 수량   @ 투척",
                    "W/S select   Type item ID   * count   @ throw",
                )
            }
        } else if !nearby {
            if world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
                tr(
                    "W/S 선택   숫자 입력   * 수량   +/-   O 즐겨찾기",
                    "W/S select   ID   * count   +/-   O Favorite",
                )
            } else {
                tr(
                    "W/S 선택   숫자 번호 입력   * 수량   +/- 조절",
                    "W/S select   Type item ID   * count   +/- adjust",
                )
            }
        } else if world.dangerous_pickups() {
            tr(
                "위험한 운반 허용  ·  무게 한도의 4배까지",
                "Dangerous pickups allowed up to 4× safe weight",
            )
        } else if world.manual_pickup() && session.mission.asks_at_pickup() {
            tr(
                "수납 공간이 부족하면 장비할지 묻습니다.",
                "Choose before equipping when storage is full.",
            )
        } else if world.manual_pickup() && world.combat_enabled() {
            tr(
                "수납 공간 부족 시 착용 가능한 겹에 바로 장착",
                "If needed, wear on an available layer",
            )
        } else if world.manual_pickup() && session.mission.survival {
            tr(
                "수납 공간 부족 시 빈 장비 칸에 바로 장착",
                "If needed, equip directly into an empty slot",
            )
        } else {
            tr(
                "현재 칸과 인접한 8칸에서 줍습니다.",
                "Take items here or one square away.",
            )
        };
        lines.push(line(hint));
        lines.push(line(if menu.editing {
            tr(
                "Backspace 지우기    Esc 취소",
                "Backspace erase    Esc cancel",
            )
        } else {
            shortcuts
        }));
        lines
    }
}

impl View {
    /// The line for a firearm or a gun cleaning tool, from the wave of the
    /// kit repair. None keeps the usual hint.
    fn gun_hint(&self, session: &Session, id: u64) -> Option<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &session.mission.world;
        if let Some(gun) = world.gun_to_clean(id).filter(|_| !world.firearm(id)) {
            return Some(format!("L {} #{gun}", tr("총기 정비", "Gun maintenance")));
        }
        if !world.firearm(id) {
            return None;
        }
        let options = world.gun_maintenance_options(id);
        let left = options
            .iter()
            .find_map(|(method, _)| world.work_remaining(id, ItemWork::Maintain(method.clone())));
        let maintenance = match left {
            Some(left) => Some(format!(
                "L {}  {}s",
                tr("총기 정비 계속", "resume gun maintenance"),
                seconds(u64::from(left))
            )),
            None => (!options.is_empty()).then(|| {
                format!(
                    "L {}   ×{}",
                    tr("총기 정비", "Gun maintenance"),
                    options.len()
                )
            }),
        };
        let damaged = world.gun_damage(id).is_some_and(|n| n > 0);
        let repair = match world.gun_repair_preview(id) {
            Ok(plan) => {
                let accurize = plan.step == GunRepairStep::Accurize;
                let label = if accurize {
                    tr("정밀도 높이기", "accurize")
                } else {
                    tr("총 수리", "fix gun")
                };
                // Both keys share one line, which leaves no room for numbers.
                if maintenance.is_some() {
                    Some(format!("M {label}"))
                } else {
                    let change = if accurize {
                        world.accurize_dispersion(id).map_or_else(String::new, |d| {
                            format!("  {} {}→{}", tr("분산", "dispersion"), d[0], d[1])
                        })
                    } else {
                        format!(
                            "  {} {}→{}",
                            tr("손상", "wear"),
                            plan.before / 1000,
                            plan.after / 1000
                        )
                    };
                    Some(format!(
                        "M {label}  {}s  {} {}{change}",
                        seconds(u64::from(world.elapsed_cost(plan.moves))),
                        tr("충전량", "charges"),
                        plan.charges
                    ))
                }
            }
            // A pristine gun has nothing to say about a refusal.
            Err(reason) => damaged.then(|| self.gun_repair_denial(&reason).to_owned()),
        };
        match (maintenance, repair) {
            (Some(l), Some(m)) if m.starts_with("M ") => Some(format!("{l}   {m}")),
            (Some(l), _) => Some(l),
            (None, m) => m,
        }
    }

    fn gun_repair_denial(&self, reason: &GunRepairDenial) -> &'static str {
        use GunRepairDenial::*;
        let tr = |ko, en| self.language.text(ko, en);
        match reason {
            Skill(8..) => tr(
                "더 정밀하게 하려면 기계공학 8이 필요합니다.",
                "Accurizing this gun takes mechanics 8.",
            ),
            Skill(_) => tr(
                "기계공학 2가 필요합니다.",
                "Repairing a gun takes mechanics 2.",
            ),
            NotCarried => tr("총을 들거나 소지해야 합니다.", "Pick the gun up first."),
            NotFirearm => tr("총기가 아닙니다.", "That is not a firearm."),
            NoRepair => tr(
                "이 총은 수리할 수 없습니다.",
                "This gun cannot be repaired.",
            ),
            Best => tr(
                "이 총은 더 개선할 수 없습니다.",
                "This gun cannot be improved any further.",
            ),
            NoKit | NoPower { .. } => tr(
                "충전된 총기 수리 도구가 필요합니다.",
                "Needs a carried gun repair kit with enough charge.",
            ),
            Underwater => tr(
                "물속에서는 총을 수리할 수 없습니다.",
                "Guns cannot be repaired underwater.",
            ),
            Mounted => tr(
                "탈것에서 내려야 총을 수리할 수 있습니다.",
                "Dismount before repairing the gun.",
            ),
        }
    }
}

impl View {
    /// What the next key does while an item letter is asked for.
    fn letter_prompt(&self, prompt: LetterPrompt) -> String {
        match prompt {
            LetterPrompt::Assign { .. } => self.language.text(
                "글자를 누르세요 (Space 지우기, Enter 취소)",
                "Press a letter (Space clears, Enter cancels)",
            ),
            LetterPrompt::Jump => self.language.text(
                "이동할 글자를 누르세요 (Enter 취소)",
                "Press the letter to go to (Enter cancels)",
            ),
        }
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::{attack_name, compact_measurements};
    use crate::view::Language;

    /// BN has only an id for each attack of a weapon. A Korean screen must not
    /// show it, also with the word for the range, and an attack of a mod
    /// that nobody knows keeps its id.
    #[test]
    fn an_attack_of_a_weapon_has_a_korean_name() {
        for (id, ko) in [
            ("CUT", "절단"),
            ("BASH_REACH", "타격 (긴 거리)"),
            ("BASH_NEAR", "타격 (가까이)"),
            ("MOD_REACH", "MOD_REACH"),
        ] {
            assert_eq!(attack_name(Language::Ko, id), ko);
            assert_eq!(attack_name(Language::En, id), id);
        }
    }

    /// Exact large units save room. A partial unit must retain every
    /// milligram and millilitre, including the contents of a container.
    #[test]
    fn short_measurements_do_not_round_loaded_items() {
        assert_eq!(compact_measurements(100_000_000, 65_000), "100kg 65L");
        assert_eq!(compact_measurements(1_000_001, 1_001), "1000.001g 1001ml");
        assert_eq!(compact_measurements(100, 0), "0.1g 0ml");
    }

    /// What: perishable items in `;` Gear display a compact freshness tier and
    /// remaining hours (`[Fresh Xh]` / `[신선 Xh]`, `[Rotten]` / `[부패]`),
    /// non-perishable items stay untagged, and every line fits `56×21` and `80×24`.
    /// Why: P1-8 survival UX requires perishable freshness visibility in `;` Gear
    /// in both KO and EN without breaking narrow terminal layouts.
    /// How: give a campaign survivor an `apple` and durable `pemmican`, open `;`
    /// Gear, check tags & frame widths, then advance past spoilage and re-check.
    #[test]
    fn perishable_freshness_tags_render_ko_and_en_within_56x21_and_80x24() {
        use crate::{
            client::tests::checkout,
            controls::Session,
            mission::{CampaignRules, Start},
            view::{Language, View},
        };
        use crt_core::Survivor;
        use unicode_width::UnicodeWidthStr;

        let (data, maps) = checkout();
        let mut game = Session::new(
            Start {
                campaign: true,
                campaign_rules: CampaignRules::default(),
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        let apple_kind = data.item_kind("apple").unwrap();
        let pemmican_kind = data.item_kind("pemmican").unwrap();
        let apple = game.mission.world.give_starting_item(apple_kind).unwrap();
        let pemmican = game
            .mission
            .world
            .give_starting_item(pemmican_kind)
            .unwrap();
        let en = View {
            language: Language::En,
            color: false,
        };
        let ko = View {
            language: Language::Ko,
            color: false,
        };
        assert_eq!(en.compact_freshness(&game.mission.world, pemmican), None);
        let en_tag = en
            .compact_freshness(&game.mission.world, apple)
            .expect("fresh apple tag");
        let ko_tag = ko
            .compact_freshness(&game.mission.world, apple)
            .expect("fresh apple ko tag");
        assert!(
            en_tag.starts_with("[Fresh ") && en_tag.ends_with("h]"),
            "{en_tag}"
        );
        assert!(
            ko_tag.starts_with("[신선 ") && ko_tag.ends_with("h]"),
            "{ko_tag}"
        );

        game.key(';').unwrap();
        for (view, expected) in [(&en, &en_tag), (&ko, &ko_tag)] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = view.frame(&game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                assert!(frame.contains(expected.as_str()), "{expected}\n{frame}");
            }
        }
    }
}
