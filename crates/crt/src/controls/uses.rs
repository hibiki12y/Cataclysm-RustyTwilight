//! The use menu: what the survivor can do with the carried items. The rules
//! and their list are in `world::items::uses` of the core.
use std::collections::BTreeSet;

use crate::messages::Message;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    combat_tool_needs_square, Direction, ItemUse, Point, UseActions, UseRule, World,
    CAMERA_WIPE_SLOT,
};

use super::{
    care, gadget_uses,
    panels::{Deed, Page, PanelDef, Said, Step, NO_ROW},
    tool_uses, treatment_choices, Session,
};
use crate::view::{
    marks::Tone,
    uses::{carried, combat_tool_done, done, heating_toggled, list, refusal, ups_toggled},
    Language,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "use-item",
    key: None,
    label: ("물품 사용", "Use item"),
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(2)
            && !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

pub(crate) mod actions;
mod bombs;
pub(crate) mod questions;
mod recreation;
pub(crate) mod traps;

/// Whether BN opens a menu of its own for the use: the body parts of a remedy,
/// the ammunition of a belt, or what to do with the device. The page of the
/// item takes the place of that menu.
fn has_menu(it: &ItemUse) -> bool {
    matches!(
        it.action.rule,
        UseRule::Heal(_) | UseRule::Cauterize(_) | UseRule::AmmoBelt(_)
    ) || matches!(
        it.action.action.as_str(),
        "CAMERA" | "RADIOCAR" | "RADIOCARON" | "RADIOCONTROL" | "inscribe"
    )
}

/// A holster, sewing tool or bandolier has a page in the same list as the
/// ordinary use actions. It also makes an otherwise single action ambiguous.
pub(crate) fn gear_row(world: &World, id: u64) -> Option<u64> {
    if world.sewing_spec(id).is_some()
        || world.in_wave(crt_core::gates::ITEMS_HOLSTERS)
            && (world.holster_spec(id).is_some() || world.bandolier_spec(id).is_some())
    {
        super::gear::entry_row(id)
    } else {
        None
    }
}

/// BN asks for light whenever a book is opened, also to go on with it.
pub(super) fn ensure_reading_light(world: &World) -> Result<()> {
    if world.too_dark_to_read() {
        let (ko, en) = ("너무 어두워서 읽을 수 없습니다!", "It's too dark to read!");
        return Err(Said(Message::new(Tone::Warn, ko, en)).into());
    }
    Ok(())
}

impl Session<'_> {
    /// Read one chapter of a martial arts manual, which teaches its style.
    pub(super) fn read_manual(&mut self, id: u64) -> Result<()> {
        ensure_reading_light(&self.mission.world)?;
        let world = &self.mission.world;
        let style = world.martial_manual(id).context("not a manual")?;
        if world.knows_style(&style.id) {
            let known = Message::new(
                Tone::Warn,
                "이미 익힌 무술입니다.",
                "You already know this style.",
            );
            return Err(Said(known).into());
        }
        let look = super::rest::Look::new(world);
        let mut next = world.clone();
        let learned = next.study_martial_manual(id)?;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.mission.world = next;
        if self.mission.world.hp() == 0 {
            self.mission.phase = crate::mission::Phase::Dead;
        }
        if learned || !self.follow_work(look, Default::default()) {
            self.tell_manual(id, learned);
        }
        Ok(())
    }

    /// Both inventory Activate and Apply wielded must keep the chosen copy.
    /// A single use runs at once through the normal panel history.
    pub(crate) fn activate_item(&mut self, id: u64) -> Result<()> {
        ensure!((PANEL.available)(self), "item use is unavailable");
        let world = &self.mission.world;
        ensure!(
            world.instance(id).is_some_and(|it| it.position.is_none())
                || world.tool_uses().iter().any(|it| it.item == id),
            "select a carried item"
        );
        let uses = world.item_uses();
        let mut options = uses.iter().filter(|it| it.item == id);
        let first = options.next();
        let single = options.next().is_none();
        let gear = gear_row(world, id);
        let tools: Vec<_> = world
            .tool_uses()
            .into_iter()
            .filter(|it| it.item == id)
            .filter_map(|it| tool_uses::row_for(id, it.action))
            .collect();
        // BN shows no menu for a tool with a single use.
        if let ([tool], None, None) = (tools.as_slice(), first, gear) {
            return self.apply_once(*tool);
        }
        let tool = tools.first().copied();
        let Some(selected) = first.and_then(row).or(tool).or(gear) else {
            return self.inspect_special_use(id);
        };
        if let Some(denied) =
            first.filter(|it| single && gear.is_none() && tool.is_none() && it.denial.is_some())
        {
            let why = |language| refusal(language, world, denied).unwrap_or_default();
            let message = Message::new(Tone::Warn, &why(Language::Ko), &why(Language::En));
            return self.back_to_map(Err(Said(message).into()));
        }
        // BN `avatar::invoke_item`: a single use starts at once. It asks its
        // own questions.
        if gear.is_none() && tool.is_none() && single && first.is_some_and(|it| !has_menu(it)) {
            return self.apply_once(selected);
        }
        // BN `invoke_item` asks only about the uses of this item.
        let page = page_for(id).context("no such item")?;
        self.open_panel(PANEL.id)?;
        self.panel.pages.push(Page {
            key: page,
            row: NO_ROW,
        });
        self.pick(PANEL.id, selected, super::panels::SELECT)
    }

    /// Whether a direction now answers the question of a used item. BN acts at
    /// once on the square; the campaigns of CRT move a cursor first.
    pub(crate) fn choosing_use_square(&self) -> bool {
        self.mission.scenario_world()
            && self.panel().is_some_and(|menu| {
                menu.cursor.is_some_and(|cursor| !cursor.area)
                    && [PANEL.id, actions::PANEL.id].contains(&menu.id.as_str())
                    && menu.row.map_or(true, |row| {
                        // Ranged uses need the map cursor, not one direction.
                        !matches!(
                            used_action(&self.mission.world, row),
                            Some("ARTIFACT" | "cast_spell")
                        )
                    })
            })
    }

    /// The chosen square ends the question, also when it does not fit.
    pub(super) fn use_on_square(&mut self, at: Point) -> Result<()> {
        let (id, row) = (self.panel.id.clone(), self.panel.row.unwrap_or(0));
        let result = self.choose(&id, row, Deed::Square(at));
        self.back_to_map(result)
    }

    /// The light key of a survivor without the lamp of the valley. The
    /// brightest carried light goes out, else the brightest that works goes on.
    pub(super) fn switch_light(&mut self) -> Result<()> {
        let uses = self.mission.world.item_uses();
        let lights = uses.iter().filter_map(|it| {
            let [now, then] = self.mission.world.switched_light(it)?;
            Some((now > then, it.denial.is_none(), now.max(then), row(it)?))
        });
        let Some((.., light)) = lights.max() else {
            let message = Message::new(
                Tone::Warn,
                "켤 수 있는 조명이 없습니다.",
                "You have no light to switch on.",
            );
            return self.back_to_map(Err(Said(message).into()));
        };
        self.apply_once(light)
    }

    /// Use an item with one action from another screen. The list of all uses
    /// does not stay behind it.
    pub(in crate::controls) fn apply_once(&mut self, row: u64) -> Result<()> {
        if self.spills_to_draw(row) {
            self.ask_to_dispose(super::look::Next::Draw(PANEL.id.into(), row));
            return Ok(());
        }
        let result = self.begin(PANEL.id, row, Deed::Act('.'));
        let asks = |menu: &super::PanelMenu| {
            menu.cursor.is_some() || menu.edit.is_some() || !menu.pages.is_empty()
        };
        if result.is_ok()
            && self
                .panel()
                .is_some_and(|menu| menu.id == PANEL.id && !asks(menu))
        {
            self.cancel();
        }
        self.back_to_map(result)
    }

    /// A refusal of BN closes the menu and leaves its line in the log.
    pub(super) fn back_to_map(&mut self, result: Result<()>) -> Result<()> {
        match result.map_err(|error| error.downcast::<Said>()) {
            Ok(()) => Ok(()),
            Err(Ok(Said(message))) => {
                self.cancel();
                self.observe_message(message);
                Ok(())
            }
            Err(Err(error)) => Err(error),
        }
    }
}

/// The use of food or medicine, which BN's "Use item" lists too. It is consumed
/// as from the list of food. A bottle only shows the medicine in it.
pub(crate) fn consumed_use<'a>(world: &'a World, id: u64) -> Option<&'a UseActions> {
    let it = world.instance(id).filter(|it| it.position.is_none())?;
    let food = world.food(id)?;
    let data = world.map().catalog();
    let medicine = |kind| data.food_details(kind).is_some_and(|d| d.category == "MED");
    let kind = if food.kind != it.kind && medicine(food.kind) {
        food.kind
    } else {
        it.kind
    };
    let uses = &world.item_definition(kind)?.uses;
    (!uses.is_empty()).then_some(uses)
}

/// The items that BN's "Use item" lists: everything with a use of its own.
pub(super) fn usable_items(world: &World) -> BTreeSet<u64> {
    let uses = world.item_uses();
    let mut items: BTreeSet<_> = uses
        .iter()
        .map(|it| it.item)
        .filter(|&id| id != 0)
        .chain(world.tool_uses().iter().map(|it| it.item))
        .collect();
    for it in world.instances().filter(|it| it.position.is_none()) {
        if gear_row(world, it.id).is_some()
            || super::items::selector::direct_use(world, it.id)
            || consumed_use(world, it.id).is_some()
        {
            items.insert(it.id);
        }
    }
    items.extend(world.ground_uses().iter().map(|it| it.item));
    items
}

pub(super) fn implanted_tools(world: &World) -> bool {
    world.item_uses().iter().any(|it| it.item == 0)
}

/// Room for the actions of one item type. No item of BN has more than nine.
const SLOTS: u64 = 64;

/// The row of one use: the item id and the place of the action in its type.
pub(crate) fn row_for(item: u64, slot: usize) -> Option<u64> {
    let slot = u64::try_from(slot).ok().filter(|&slot| slot < SLOTS)?;
    // Item 0 stands for the implanted tools. No list has a row 0.
    let slot = slot + u64::from(item == 0);
    item.checked_mul(SLOTS)?.checked_add(slot)
}

/// The page with the uses of one item. No action has this place.
const ITEM_SLOT: u64 = SLOTS - 2;

fn page_for(item: u64) -> Option<u64> {
    item.checked_mul(SLOTS)?.checked_add(ITEM_SLOT)
}

/// The item of a page that [`page_for`] made.
pub(crate) fn page_item(key: u64) -> Option<u64> {
    (key % SLOTS == ITEM_SLOT && key >= SLOTS && !super::gear::owns(key)).then_some(key / SLOTS)
}

/// The row of one use: the item id and the place of the action in its type.
pub(crate) fn row(it: &ItemUse) -> Option<u64> {
    row_for(it.item, it.slot)
}

/// The BN action of a plain row.
pub(crate) fn used_action<'a>(world: &'a World, row: u64) -> Option<&'a str> {
    let (item, slot) = unpacked(row).ok()?;
    Some(world.use_action(item, slot)?.1.action.as_str())
}

fn unpacked(row: u64) -> Result<(u64, usize)> {
    let (item, slot) = (row / SLOTS, row % SLOTS);
    let slot = if item == 0 {
        slot.checked_sub(1).context("no such item")?
    } else {
        slot
    };
    Ok((item, usize::try_from(slot)?))
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if super::gear::owns(row) {
        return super::gear::choose(game, row, deed);
    }
    if tool_uses::owns(row) {
        return tool_uses::choose(game, row, deed);
    }
    let (item, slot) = unpacked(row)?;
    if gadget_uses::owns(&game.mission.world, row, item, slot) {
        return gadget_uses::choose(game, row, item, slot, deed);
    }
    if slot >= CAMERA_WIPE_SLOT {
        return care::wipe(game, item, deed);
    }
    if *deed == Deed::Act('.') {
        if let Some(question) = questions::before(&game.mission.world, item, slot) {
            return gadget_uses::ask_page(question, item, slot as u64).context("too many items");
        }
    }
    run(game, item, slot, deed)
}

/// Do the use. BN's question about it is answered.
fn run(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let (_, action) = world.use_action(item, slot).context("no such item")?;
    // The capture action of BN is the one that asks for a square.
    if action.action == "CAPTURE_MONSTER_ACT" {
        return carrier(game, item, slot, deed);
    }
    if combat_tool_needs_square(&action.action) {
        return combat_tool(game, item, slot, deed);
    }
    if world.use_asks_timer(item, slot) {
        return bombs::set_timer(game, item, slot, deed);
    }
    if action.action == "ARTIFACT" {
        return super::artifacts::activate(game, item, slot, deed);
    }
    if action.action == "pocket_dimension" {
        ensure!(*deed == Deed::Act('.'), "no such action");
        match game.mission.world.use_pocket_dimension(item)? {
            crt_core::PocketOutcome::Entered { name, .. } => {
                game.tell(Message::new(
                    Tone::Good,
                    &format!("{name} 차원으로 들어갑니다."),
                    &format!("You enter the pocket dimension ({name})."),
                ));
                return Ok(Step::Changed);
            }
            crt_core::PocketOutcome::Exited { .. } => {
                game.tell(Message::new(
                    Tone::Good,
                    "주머니 차원에서 나옵니다.",
                    "You exit the pocket dimension.",
                ));
                return Ok(Step::Changed);
            }
            crt_core::PocketOutcome::WrongOrigin => {
                game.tell(Message::new(
                    Tone::Plain,
                    "이 열쇠는 원래 들어갔던 곳에서만 다시 쓸 수 있습니다.",
                    "You can only use this to return from or re-enter this pocket.",
                ));
                return Ok(Step::Free);
            }
        }
    }
    if action.action == "cast_spell" {
        if world.item_uses_translocator(item, slot) {
            ensure!(
                *deed == Deed::Act('.') && world.cast_spell_item_denial(item, slot).is_none(),
                "no gateway here"
            );
            return Ok(Step::Switch(super::translocator::ID));
        }
        let aimed = world.cast_spell_needs_target(item, slot);
        if aimed && !world.in_wave(crt_core::gates::ITEMS_SPELL_TARGETS) {
            ensure!(*deed == Deed::Act('.'), "no such action");
            game.tell(Message::new(
                Tone::Plain,
                "이 아이템의 주문은 대상을 지정해야 합니다.",
                "This item's spell requires selecting a target.",
            ));
            return Ok(Step::Free);
        }
        let target = match *deed {
            Deed::Act('.') if aimed => {
                return Ok(Step::Square {
                    from: world.player(),
                })
            }
            Deed::Act('.') => world.player(),
            Deed::Square(at) if aimed => at,
            _ => bail!("no such action"),
        };
        let report = world.cast_spell_from_item(item, slot, target)?;
        if report.success {
            game.tell(Message::new(
                Tone::Good,
                "아이템의 주문을 시전합니다.",
                "You invoke the spell stored in the item.",
            ));
        } else {
            game.tell(Message::new(
                Tone::Plain,
                "주문 시전에 실패했습니다.",
                "The item's spell fizzles.",
            ));
        }
        return Ok(Step::Changed);
    }
    if care::handles(&action.action) {
        return care::choose(game, item, &action.action, deed);
    }
    if action.action == "unfold_vehicle" {
        return unfold(game, item, deed);
    }
    if action.action == "deploy_furn" {
        return deploy(game, item, deed);
    }
    if action.action == traps::ACTION {
        return traps::choose(game, item, deed);
    }
    if action.action == "deploy_tent" {
        return put_up(game, item, deed);
    }
    if action.action == "place_npc" {
        return place_npc(game, item, deed);
    }
    if action.action == "FISH_ROD" {
        return fish(game, item, deed);
    }
    if recreation::takes(&action.action) {
        return recreation::choose(game, item, &action.action, deed);
    }
    if action.action == "DIRECTIONAL_HOLOGRAM" {
        return hologram(game, item, slot, deed);
    }
    if action.action == "install_bionic" {
        ensure!(*deed == Deed::Act('.'), "no such action");
        return Ok(Step::Implant { item });
    }
    if action.action == "MA_MANUAL" {
        ensure!(*deed == Deed::Act('.'), "no such action");
        game.read_manual(item)?;
        return Ok(Step::Changed);
    }
    if action.action == "DISASSEMBLE" {
        if *deed != Deed::Act('.') {
            bail!("no such action");
        }
        let look = super::rest::Look::new(&game.mission.world);
        game.mission
            .item_work(item, crt_core::crafting::ItemWork::Dismantle)?;
        game.ask_about(&look, super::interrupt::Task::Item);
        return Ok(Step::Changed);
    }
    // Enter takes the preselected part; 1 to 6 name one, as in the wounds.
    let part = match deed {
        Deed::Act('.') => None,
        Deed::Act(key) => Some(
            treatment_choices()
                .find(|(choice, _)| choice == key)
                .context("no such action")?
                .1,
        ),
        _ => bail!("no such action"),
    };
    let arms = world.use_arms(item, slot);
    let report = world.use_item_on(item, slot, part)?;
    let message = if action.action == "TOGGLE_UPS_CHARGING" {
        ups_toggled(world, report.after, world.ups_charging_enabled(item))
    } else if matches!(action.action.as_str(), "HOTPLATE" | "HEATPACK") {
        heating_toggled(world, report.after, world.heats_food(item))
    } else {
        done(world, report, action)
    };
    game.tell(message);
    // Nobody reads on in a menu beside a burning fuse.
    if arms {
        return Ok(Step::Then(super::panels::After::Map));
    }
    Ok(Step::Changed)
}

/// Catch a creature or set it down. As with BN's default option, the only
/// adjacent creature is taken without a question. A release always asks.
fn carrier(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            let Ok(targets) = world.carrier_targets(item) else {
                bail!("the carrier cannot be used now");
            };
            let player = world.player();
            let beside = world.monsters().iter().filter(|m| {
                let at = m.position;
                world.can_see_monster(m)
                    && at.x.abs_diff(player.x).max(at.y.abs_diff(player.y)) == 1
            });
            if world.carried_creature(item).is_none() && beside.count() == 1 {
                targets[0].at
            } else {
                return Ok(Step::Square { from: player });
            }
        }
        _ => bail!("no such action"),
    };
    let report = world.use_item_at(item, slot, at)?;
    let message = carried(world, &report);
    game.tell(message);
    Ok(Step::Changed)
}

/// Unfold a vehicle item. BN puts it under the survivor; the commands of
/// older saves name a square.
fn unfold(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => world.player(),
        _ => bail!("no such action"),
    };
    if world.clone().unfold_item(item, at).is_err() && *deed == Deed::Act('.') {
        let denial = crt_core::DeviceDenial::NoRoom;
        let (ko, en) = crate::view::devices::refused(world, item, denial);
        return Err(Said(Message::new(Tone::Plain, &ko, &en)).into());
    }
    world.unfold_item(item, at)?;
    game.tell(Message::new(
        Tone::Good,
        "탈것을 펼쳤습니다.",
        "You unfold the vehicle.",
    ));
    Ok(Step::Changed)
}

/// Send the image of a hologram cloak away over an adjacent square.
fn hologram(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        _ => bail!("no such action"),
    };
    if !world.cast_hologram(item, slot, at)? {
        let blocked = Message::new(
            Tone::Plain,
            "해당 지점에 홀로그램을 생성할 수 없습니다.",
            "Can't create a hologram there.",
        );
        return Err(Said(blocked).into());
    }
    game.tell(Message::new(
        Tone::Good,
        "홀로그램이 걸어 나갑니다.",
        "A hologram of you walks away.",
    ));
    Ok(Step::Changed)
}

/// Summon an NPC template from a `place_npc` item (e.g. `inactive_frankenstein`).
fn place_npc(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let target = match *deed {
        Deed::Square(at) => Some(at),
        Deed::Act('.') => {
            if world.place_npc_needs_square(item) {
                return Ok(Step::Square {
                    from: world.player(),
                });
            }
            None
        }
        _ => bail!("no such action"),
    };
    let msg = world.place_npc_item(item, target).map_err(|refused| {
        Said(Message::new(
            Tone::Warn,
            "그곳에는 배치할 수 없습니다.",
            &refused.to_string(),
        ))
    })?;
    let en = msg.as_deref().unwrap_or("A figure steps into view.");
    game.tell(Message::new(Tone::Good, en, en));
    Ok(Step::Changed)
}

/// Set up portable furniture on an adjacent square.
fn deploy(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        _ => bail!("no such action"),
    };
    world
        .deploy_furniture(item, at)
        .map_err(|refused| Said(deploy_refusal(&refused.to_string())))?;
    game.tell(Message::new(
        Tone::Good,
        "가구를 설치했습니다.",
        "You set up the furniture.",
    ));
    Ok(Step::Changed)
}

/// Put up a tent. The chosen adjacent square gets its door.
fn put_up(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    use Direction::*;
    let world = &mut game.mission.world;
    let here = world.player();
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => return Ok(Step::Square { from: here }),
        _ => bail!("no such action"),
    };
    let toward = [
        North, NorthEast, East, SouthEast, South, SouthWest, West, NorthWest,
    ]
    .into_iter()
    .find(|&dir| here.neighbor(dir) == Some(at))
    .context("choose an adjacent square")
    .and_then(|dir| world.deploy_tent(item, dir));
    toward.map_err(|refused| Said(tent_refusal(&refused.to_string())))?;
    game.tell(Message::new(
        Tone::Good,
        "텐트를 쳤습니다. 가운데에서 다시 접습니다.",
        "The tent is up. Pack it at its center.",
    ));
    Ok(Step::Changed)
}

fn tent_refusal(reason: &str) -> Message {
    let (ko, en) = match reason {
        "empty the item first" => ("먼저 안을 비우세요.", "Empty it first."),
        "terrain is not suitable for a tent" => (
            "그쪽 바닥에는 텐트를 칠 수 없습니다.",
            "The ground there does not suit a tent.",
        ),
        "there is already furniture there" => (
            "텐트 칠 자리에 가구가 있습니다.",
            "Furniture is in the way of the tent.",
        ),
        "vehicle is in the way" => (
            "텐트 칠 자리에 차량이 있습니다.",
            "A vehicle is in the way of the tent.",
        ),
        "creature is in the way" => (
            "텐트 칠 자리에 누가 있습니다.",
            "Someone is in the way of the tent.",
        ),
        _ => (
            "그쪽에는 텐트를 칠 수 없습니다.",
            "You cannot put up the tent there.",
        ),
    };
    Message::new(Tone::Plain, ko, en)
}

fn deploy_refusal(reason: &str) -> Message {
    let (ko, en) = match reason {
        "empty the item first" => ("먼저 안을 비우세요.", "Empty it first."),
        "cannot deploy furniture on that terrain" => (
            "그런 바닥에는 설치할 수 없습니다.",
            "You cannot set it up on that ground.",
        ),
        _ => (
            "그곳에는 설치할 수 없습니다.",
            "You cannot set it up there.",
        ),
    };
    Message::new(Tone::Plain, ko, en)
}

/// Cast a carried fishing rod into the best adjacent fishable water square.
fn fish(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    use crt_core::work::{Answer, Order, Target, Worker};
    anyhow::ensure!(matches!(deed, Deed::Act('.')), "no such action");
    let (at, _, _) = game
        .mission
        .world
        .fishing_rod_spot()
        .map_err(|_| anyhow::anyhow!("cannot fish here"))?;
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(at),
        pick: String::new(),
        tool: Some(item),
        answer: Answer::None,
    };
    super::homestead::work::begin(game, "fish", order, u32::MAX)
}

/// Use a directional combat tool (`TAZER`, `TAZER2`, `EXTINGUISHER`) on an
/// adjacent square. Always prompts for a square on `Deed::Act('.')`.
fn combat_tool(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        _ => bail!("no such action"),
    };
    let report = world.use_combat_tool_at(item, slot, at)?;
    let message = combat_tool_done(world, &report);
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            status::Status,
            tests::{assert_same, checkout, encode, Table},
            Command, Refused,
        },
        controls::panels::SELECT,
        mission::{CampaignRules, Start},
        view::{panels::current, snapshot::Snapshot, Language, View},
    };
    use crt_core::{BodyPart, Direction, Survivor, UseRule, Wave};
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A new campaign with these items in the bag.
    fn game(rules: CampaignRules, items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let ids = items.iter().map(|id| give(&mut game, id)).collect();
        (game, ids)
    }

    /// The save rebuilds the start of a campaign and compares it, so an item
    /// can come into the bag only after that.
    fn give(game: &mut Session, id: &str) -> u64 {
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap()
    }

    /// The row of an action of a carried item.
    fn row_of(game: &Session, item: u64, key: &str) -> u64 {
        let uses = game.mission.world.item_uses();
        let found = uses.iter().find(|it| {
            let def = game.mission.world.item_definition(it.kind).unwrap();
            it.item == item && def.uses.keys().nth(it.slot).unwrap() == key
        });
        row(found.unwrap()).unwrap()
    }

    /// Commands arrive as JSON, as from a client in another process.
    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    fn name(game: &Session, item: u64) -> String {
        let world = &game.mission.world;
        world.item_id(world.instance(item).unwrap().kind).to_owned()
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// Every frame in both languages at both sizes. Nothing may be cut off at
    /// the edge, and the whole text of `shown` must be there.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<String>) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                // A long text goes on in the next line.
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for text in shown(language) {
                    assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
                }
            }
        }
    }

    /// A scenario direction must move the fireball cursor several squares.
    /// Cancel once and replay the confirmed shot with the selected wand.
    #[test]
    fn aimed_item_spell_uses_the_map_cursor_before_spending_a_charge() {
        use crt_core::{Catalog, MapSpec};
        use std::{path::Path, sync::OnceLock};
        static DATA: OnceLock<Catalog> = OnceLock::new();
        let data = DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
            let index = crt_core::mods::ModIndex::discover(&root).unwrap();
            let plan = index.resolve_existing(&["MagicalNights"]).unwrap();
            let mut data = plan.load_for_mission().unwrap();
            crate::mission::PowerOptions::prepare_mod_magic(&mut data, Some(&plan)).unwrap();
            data
        });
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(25);25],"fill_ter":"t_floor"}))
                .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 12, y: 12 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.seed_combat(42);
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_magic(8, &[]).unwrap();
        let kind = data.item_kind("wand_disp_fireball_minor").unwrap();
        let wand = world.give_starting_item(kind).unwrap();
        world.wield_starting_item(wand).unwrap();
        let mut start = game(CampaignRules::default(), &[]).0.mission;
        start.campaign.as_mut().unwrap().scenario_world = true;
        start.world = world;
        let mut played = Session::new(start.clone());
        let mut table = Table::new(&played);
        played.activate_item(wand).unwrap();
        assert!(!played.choosing_use_square());
        for lang in [Language::En, Language::Ko] {
            let shown = crate::view::uses::list(&played, &played.panel, lang);
            assert_eq!(
                shown.title,
                lang.text("주문을 어디에 시전합니까?", "Cast spell where?")
            );
        }
        send(&mut table, json!({"cmd":"key","key":"6"}), &mut played);
        played.key('\u{1b}').unwrap();
        assert_eq!(played.mission.world.tool_charges(wand), Some(20));
        assert_eq!(played.mission.world.elapsed_moves(), 0);
        played.activate_item(wand).unwrap();
        for _ in 0..8 {
            send(&mut table, json!({"cmd":"key","key":"6"}), &mut played);
        }
        assert_eq!(
            played.panel().unwrap().cursor.unwrap().at,
            Point { x: 20, y: 12 }
        );
        assert_eq!(played.mission.world.tool_charges(wand), Some(20));
        send(&mut table, json!({"cmd":"key","key":"."}), &mut played);
        assert_eq!(played.mission.world.tool_charges(wand), Some(19));
        assert_eq!(played.mission.world.hp(), start.world.hp());
        let mut copy = Session::new(start);
        copy.replay(played.commands()).unwrap();
        let snapshot =
            |s: &Session| serde_json::to_value(s.mission.world.snapshot().unwrap()).unwrap();
        assert_eq!(snapshot(&copy), snapshot(&played));
    }

    /// A mod can give the same sentence different meanings when a tool opens
    /// and closes. Use the menu twice and read both logs with the original names.
    #[test]
    fn transform_messages_use_the_mod_context_and_name_before_the_change() {
        use crate::translate::Tongue;
        use crt_core::{Catalog, MapSpec};
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        let data = DATA.get_or_init(|| {
            Catalog::from_json(
                r#"[
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"GENERIC","id":"closed","name":"folded fan","volume":"15 ml","weight":"5 g",
                 "use_action":{"type":"transform","target":"open","menu_text":"Unfold",
                    "msg":{"str":"You flip your %s.","ctxt":"open fan"}}},
                {"type":"GENERIC","id":"open","copy-from":"closed","name":"open fan",
                 "use_action":{"type":"transform","target":"closed","menu_text":"Fold",
                    "msg":{"str":"You flip your %s.","ctxt":"close fan"}}}
            ]"#,
            )
            .unwrap()
        });
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        let fan = world
            .give_starting_item(data.item_kind("closed").unwrap())
            .unwrap();
        let mut start = game(CampaignRules::default(), &[]).0.mission;
        start.world = world;
        let mut game = Session::new(start.clone());
        let mut table = Table::new(&game);
        let ko = Tongue::from_po(
            "ko_KR",
            r#"msgid ""
msgstr "Content-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit\n"

msgid "folded fan"
msgstr "접힌 부채"

msgid "open fan"
msgstr "펼친 부채"

msgctxt "open fan"
msgid "You flip your %s."
msgstr "%1$s를 펼칩니다."

msgctxt "close fan"
msgid "You flip your %s."
msgstr "%s를 접습니다."
"#,
        );
        let ja = Tongue::from_po(
            "ja_JP",
            r#"msgid ""
msgstr "Content-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit\n"

msgid "folded fan"
msgstr "扇子"

msgctxt "open fan"
msgid "You flip your %s."
msgstr "%sを開いた。"
"#,
        );
        send(
            &mut table,
            json!({"cmd":"panel","id":"use-item"}),
            &mut game,
        );
        for (korean, english, japanese) in [
            (
                "접힌 부채를 펼칩니다.",
                "You flip your folded fan.",
                "扇子を開いた。",
            ),
            (
                "펼친 부채를 접습니다.",
                "You flip your open fan.",
                "You flip your open fan.",
            ),
        ] {
            let row = row_of(&game, fan, "transform");
            Tongue::with_message_korean(ko, || {
                send(
                    &mut table,
                    json!({"cmd":"choose","panel":"use-item","row":row,"action":"."}),
                    &mut game,
                );
            });
            for (language, expected) in [
                (ko, korean),
                (ja, japanese),
                (Language::Ko, english),
                (Language::En, english),
            ] {
                let snapshot = Snapshot::new(&game, Status::default(), language);
                assert_eq!(snapshot.messages.last().unwrap().text, expected);
                for (cols, rows) in [(56, 21), (80, 24)] {
                    let frame = View {
                        language,
                        color: false,
                    }
                    .frame(&game, cols, rows);
                    assert!(frame.contains(expected), "{frame}");
                }
            }
        }
        send(&mut table, json!({"cmd":"back"}), &mut game);
        let mut copy = Session::new(start);
        copy.replay(game.commands()).unwrap();
        assert_same(&game, &copy, "replay without a Korean catalog");
    }

    /// Open the menu and expand a baton by JSON commands alone. The menu says
    /// what will happen, the notice says what did, and the save in between and
    /// the replay of the history end in the same game.
    #[test]
    fn a_use_is_shown_done_saved_and_replayed() {
        let start = || game(CampaignRules::default(), &["baton", "roller_shoes_off"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let baton = row_of(&game, ids[0], "transform");
        let choose = |row: u64, action: char| {
            json!({"cmd": "choose", "panel": "use-item", "row": row,
                "action": action.to_string()})
        };
        send(&mut table, choose(baton, SELECT), &mut game);
        check_frames(&game, |language| {
            let text = |ko: &str, en: &str| language.text(ko, en).to_owned();
            vec![
                text("물품 사용", "Use item"),
                text("펼치기", "Expand"),
                language
                    .text(
                        "삼단봉 → 삼단봉 (펴짐)",
                        "expandable baton → expandable baton (extended)",
                    )
                    .into(),
                text("시간 없음", "no time"),
                text("Enter 사용", "Enter Use"),
            ]
        });
        let before = game.mission.world.elapsed_moves();
        send(&mut table, choose(baton, '.'), &mut game);
        assert_eq!(name(&game, ids[0]), "baton-extended");
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert!(game.panel().is_some(), "the menu stays open");
        check_frames(&game, |language| {
            let text = language.text("삼단봉을 휘둘러서 폅니다.", "You snap open your baton.");
            vec![text.to_owned()]
        });
        let list = Snapshot::new(&game, Status::default(), Language::En)
            .list
            .unwrap();
        assert_eq!(list.id, PANEL.id);

        let mut game = {
            let copy = reload(&game);
            assert_same(&game, &copy, "saved in the middle");
            copy
        };
        let shoes = row_of(&game, ids[1], "transform");
        send(&mut table, choose(shoes, '.'), &mut game);
        assert_eq!(name(&game, ids[1]), "roller_shoes_on");
        assert_eq!(game.mission.world.elapsed_moves(), before + 500);
        assert_eq!(
            game.commands(),
            format!("{{use-item:{baton}:.}}{{use-item:{shoes}:.}}")
        );
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
    }

    /// Without a row there is nothing to use, so the menu offers no Enter: not
    /// with an empty bag, and not when the filter finds nothing. Read the
    /// frames and the actions that a client gets in both cases.
    #[test]
    fn an_empty_use_menu_offers_no_enter() {
        let (mut empty, _) = game(CampaignRules::default(), &[]);
        empty.open_panel(PANEL.id).unwrap();
        let (mut filtered, _) = game(CampaignRules::default(), &["baton"]);
        filtered.open_panel(PANEL.id).unwrap();
        let mut table = Table::new(&filtered);
        for command in [
            json!({"cmd": "key", "key": "/"}),
            json!({"cmd": "text", "text": "zzz"}),
            json!({"cmd": "key", "key": "\n"}),
        ] {
            send(&mut table, command, &mut filtered);
        }
        for game in [&empty, &filtered] {
            for language in [Language::Ko, Language::En] {
                let list = current(game, language).unwrap();
                assert!(list.rows.is_empty() && list.actions.is_empty());
                for (cols, rows) in [(56, 21), (80, 24)] {
                    let view = View {
                        language,
                        color: false,
                    };
                    let frame = view.frame(game, cols, rows);
                    let enter = language.text("Enter 사용", "Enter Use");
                    assert!(!frame.contains(enter), "{frame}");
                }
            }
        }
    }

    /// An impossible use stays in the list with its reason. It cannot be
    /// chosen, and neither can a row that is not there.
    #[test]
    fn a_refused_use_says_why_and_changes_nothing() {
        let start = || game(CampaignRules::default(), &["compbow", "baton"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let bow = row_of(&game, ids[0], "loosen_limbs");
        game.pick(PANEL.id, bow, SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text(
                "가까이에 도구가 필요합니다: 정밀 나사 돌리기 1",
                "You need a tool with fine screw driving 1.",
            );
            vec![text.to_owned()]
        });
        let before = encode(&game);
        let act = |row| Command::Choose {
            panel: PANEL.id.into(),
            row,
            action: '.',
        };
        table.refused(act(bow), &mut game, Refused::NotNow);
        table.refused(act(ids[1] * SLOTS + 9), &mut game, Refused::Gone);
        assert!(encode(&game) == before);
        let (mut copy, _) = start();
        assert!(copy.replay(&format!("{{use-item:{bow}:.}}")).is_err());
        assert_eq!(name(&copy, ids[0]), "compbow");
    }

    /// The result of a use is whole in the open list, also when it is longer
    /// than the notice line. Enter on a refused row then takes the old news
    /// off the screen, says no, and no longer offers Enter. A use without a
    /// way back says so before the player chooses it.
    #[test]
    fn a_long_result_is_whole_and_a_refused_key_answers() {
        let items = [
            "LAW_Packed",
            "wrapped_rad_badge",
            "compbow",
            // Before active relic tools, this cooling mask could only turn off.
            "thermal_cooling_mask_on",
            "atomic_lamp",
        ];
        let (mut game, ids) = game(CampaignRules::of_release("0.258.0").unwrap(), &items);
        game.open_panel(PANEL.id).unwrap();
        let text = |ko: &str, en: &str, language: Language| language.text(ko, en).to_owned();
        let badge = row_of(&game, ids[1], "transform");
        game.pick(PANEL.id, badge, '.').unwrap();
        check_frames(&game, |language| {
            vec![text(
                "포장지에서 배지를 꺼내, 주변 방사능에 노출시킵니다.",
                "You remove the badge from its wrapper, exposing it to ambient radiation.",
                language,
            )]
        });
        let law = row_of(&game, ids[0], "transform");
        game.pick(PANEL.id, law, '.').unwrap();
        check_frames(&game, |language| {
            vec![text(
                "작동 레버를 당겨서, LAW를 발사 준비 상태로 만들었습니다.",
                "You pull the activating lever, readying the LAW to fire.",
                language,
            )]
        });
        let bow = row_of(&game, ids[2], "loosen_limbs");
        game.pick(PANEL.id, bow, SELECT).unwrap();
        let before = encode(&game);
        assert!(game.key('.').is_err());
        assert!(encode(&game) == before);
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(&game, 56, 21);
            let answer = language.text("지금은 할 수 없습니다.", "You cannot do that now.");
            assert!(frame.contains(answer), "{frame}");
            let enter = language.text("Enter 사용", "Enter Use");
            assert!(!frame.contains(enter), "{frame}");
        }
        let mask = row_of(&game, ids[3], "transform");
        game.pick(PANEL.id, mask, SELECT).unwrap();
        check_frames(&game, |language| {
            vec![text(
                "이 메뉴로는 되돌릴 수 없습니다.",
                "This menu cannot undo it.",
                language,
            )]
        });
        let uses = game.mission.world.item_uses();
        let one_way = |item| uses.iter().find(|it| it.item == item).unwrap().one_way;
        assert!(one_way(ids[3]));
        assert!(!one_way(ids[2]), "a bow can be strung again");
        assert!(!one_way(ids[4]), "a lamp can be uncovered again");
    }

    /// What: a covered lamp cannot be opened again in a campaign of 0.209.0,
    /// so its menu still says that. Why: only a later wave switches things on.
    /// How: the same lamp under the rules of that release.
    #[test]
    fn an_earlier_campaign_cannot_uncover_a_lamp() {
        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let (game, ids) = game(older, &["atomic_lamp"]);
        let uses = game.mission.world.item_uses();
        assert!(uses.iter().any(|it| it.item == ids[0] && it.one_way));
    }

    /// Every transformation of BN that a campaign can offer, one item at a
    /// time. Its whole text must fit in both languages and sizes. A second
    /// survivor gets the results of all possible ones, and that game must load
    /// again under the rules of a real campaign.
    #[test]
    fn every_use_fits_on_the_screen() {
        let (data, _) = checkout();
        let (fresh, _) = game(CampaignRules::default(), &[]);
        let (mut hoard, _) = game(CampaignRules::default(), &[]);
        let mut hoarded = Vec::new();
        for id in data.item_ids() {
            let def = data.item_definition(id).unwrap();
            let mut actions = def.uses.values();
            if !actions.any(|action| matches!(action.rule, UseRule::Transform(_))) {
                continue;
            }
            let mut game = Session::new(fresh.initial.clone());
            let item = give(&mut game, id);
            game.open_panel(PANEL.id).unwrap();
            let uses = game.mission.world.item_uses();
            for it in uses.iter().filter(|it| it.item == item) {
                let row = row(it).unwrap();
                game.pick(PANEL.id, row, SELECT).unwrap();
                check_frames(&game, |language| {
                    let list = current(&game, language).unwrap();
                    let row = list.rows.into_iter().find(|r| r.id == row).unwrap();
                    vec![row.detail]
                });
                hoarded.push((give(&mut hoard, id), it.slot));
            }
        }
        let tried = hoarded.len();
        let world = &mut hoard.mission.world;
        hoarded.retain(|&(item, slot)| {
            // Smashing a lit Molotov on yourself burns the hoard survivor to 0 HP
            // while subsequent items advance time; its screen fit was checked above.
            let id = world.item_id(world.instance(item).unwrap().kind);
            // Igniting a Molotov or pulling an incendiary grenade pin burns the
            // hoard survivor to 0 HP while later items advance time; their
            // screen fit was checked above. The same holds for every bomb.
            if matches!(id, "molotov" | "molotov_lit") || world.use_arms(item, slot) {
                return false;
            }
            world.use_item(item, slot).is_ok()
        });
        let done = hoarded.len();
        assert!(tried > 100 && done > 80, "{tried} {done}");
        assert_same(&hoard, &reload(&hoard), "all results");
    }

    /// A campaign of 0.208.0 has no such menu, not even for a replay, and the
    /// item keeps its type.
    #[test]
    fn an_earlier_campaign_has_no_use_menu() {
        let older = CampaignRules::Wave(Wave::of_release("0.208.0").unwrap());
        let (mut game, ids) = game(older, &["baton"]);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
        let row = ids[0] * SLOTS;
        assert!(game.replay(&format!("{{use-item:{row}:.}}")).is_err());
        assert_eq!(name(&game, ids[0]), "baton");
        assert_same(&game, &reload(&game), "older");
    }

    /// A lamp is switched on from the menu and saved while it burns. Its cell
    /// goes into it, the news of its end is on the status line, and a tool
    /// whose effect CRT lacks says why. All of it fits both sizes.
    #[test]
    fn a_lamp_is_switched_on_and_runs_out() {
        let items = ["light_battery_cell", "flashlight", "smart_phone"];
        let (mut game, ids) = game(CampaignRules::default(), &items);
        game.mission.world.set_initial_charge(ids[0], 2).unwrap();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let music = row_of(&game, ids[2], "music_player");
        game.pick(PANEL.id, music, SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text(
                "아직 지원하지 않습니다: MP3 음악",
                "Not supported yet: MP3 music.",
            );
            vec![text.to_owned()]
        });
        let lamp = row_of(&game, ids[1], "transform");
        game.pick(PANEL.id, lamp, SELECT).unwrap();
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "use-item", "row": lamp, "action": "."}),
            &mut game,
        );
        assert_eq!(name(&game, ids[1]), "flashlight_on");
        assert!(game.mission.world.instance(ids[0]).is_none());
        assert_same(&game, &reload(&game), "while it burns");
        send(&mut table, json!({"cmd": "back"}), &mut game);
        // One charge is left, which lasts 100 s at 10 W.
        game.mission.world.advance_time(100 * 100).unwrap();
        assert_eq!(name(&game, ids[1]), "flashlight");
        check_frames(&game, |language| {
            vec![language.text("방전", "ran out").to_owned()]
        });
    }

    /// What: the use of a ration box takes it apart, and the list says so.
    /// Why: BN `iuse::disassemble` starts the work at once, but the list only
    /// offered it for a box whose work was already begun.
    /// How: use a box from the list, then load and replay the game.
    #[test]
    fn a_ration_box_is_opened_from_the_menu() {
        let start = || game(CampaignRules::default(), &["mre_beefstew_box"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let line = row_of(&game, ids[0], "DISASSEMBLE");
        let uses = game.mission.world.item_uses();
        let denial = |it: &ItemUse| it.denial.clone();
        assert_eq!(
            uses.iter().find(|it| it.item == ids[0]).map(denial),
            Some(None)
        );
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "use-item", "row": line, "action": "."}),
            &mut game,
        );
        assert!(game.mission.world.instance(ids[0]).is_none());
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &reload(&game), "after the box");
        let (mut replayed, _) = start();
        replayed.replay(game.commands()).unwrap();
        assert_same(&game, &replayed, "box replayed");
    }

    /// Crafting leaves no outcome of an action behind. A tool that goes out
    /// during it must still be on the status line after a save and a load, so
    /// the save has to keep when the action began.
    #[test]
    fn news_of_an_action_without_an_outcome_survives_a_load() {
        let items = ["light_battery_cell", "flashlight"];
        let (mut game, ids) = game(CampaignRules::default(), &items);
        game.mission.world.set_initial_charge(ids[0], 2).unwrap();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let lamp = row_of(&game, ids[1], "transform");
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "use-item", "row": lamp, "action": "."}),
            &mut game,
        );
        send(&mut table, json!({"cmd": "back"}), &mut game);
        game.mission.last = None;
        game.mission.world.advance_time(100 * 100).unwrap();
        let told = |language: Language| vec![language.text("방전", "ran out").to_owned()];
        check_frames(&game, told);
        check_frames(&reload(&game), told);
    }

    /// What: a folding item unfolds under the survivor, an old command with a
    /// square still works, and an inflatable boat says that it needs a hand
    /// pump, in both languages at both sizes. Why: BN `unfold_vehicle_iuse`.
    /// How: pick the rows, then reload and replay.
    #[test]
    fn a_folding_vehicle_is_unfolded_from_the_menu() {
        let start = || {
            game(
                CampaignRules::default(),
                &["inflatable_boat", "folding_skateboard"],
            )
        };
        let (mut game, ids) = start();
        game.open_panel(PANEL.id).unwrap();
        let boat = row_of(&game, ids[0], "unfold_vehicle");
        game.pick(PANEL.id, boat, SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text("가지고 있어야 합니다", "You need to carry");
            vec![text.to_owned()]
        });
        let board = row_of(&game, ids[1], "unfold_vehicle");
        let here = game.mission.world.player();
        let near = crt_core::Direction::ALL;
        let beside = near
            .into_iter()
            .filter_map(|way| here.neighbor(way))
            .find(|&at| game.mission.world.clone().unfold_item(ids[1], at).is_ok())
            .expect("a free square");
        for (at, command) in [
            (here, format!("{{use-item:{board}:.}}")),
            (
                beside,
                format!("{{use-item:{board}:@{}.{}}}", beside.x, beside.y),
            ),
        ] {
            let (mut game, _) = start();
            game.replay(&command).unwrap();
            let world = &game.mission.world;
            assert!(world.instance(ids[1]).is_none());
            assert_eq!(world.vehicle_at(at).unwrap().prototype, "skateboard");
            assert_same(&game, &reload(&game), "unfolded");
            let (mut copy, _) = start();
            copy.replay(game.commands()).unwrap();
            assert_same(&game, &copy, "replayed");
        }
    }

    /// What: an ecig taken through the use panel and vodka drunk via `!`
    /// render previews, messages and active drug timers cleanly in KO and EN
    /// at both 56x21 and 80x24, and survive save/reload and replay.
    #[test]
    fn drugs_are_shown_used_saved_and_replayed() {
        let start = || game(CampaignRules::default(), &["ecig", "vodka"]);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let ecig = row_of(&game, ids[0], "consume_drug");
        let choose = |row: u64, action: char| {
            json!({"cmd": "choose", "panel": "use-item", "row": row,
                "action": action.to_string()})
        };
        send(&mut table, choose(ecig, SELECT), &mut game);
        check_frames(&game, |language| {
            let text = |ko: &str, en: &str| language.text(ko, en).to_owned();
            vec![text("니코틴", "Nicotine"), text("각성", "Stim")]
        });
        send(&mut table, choose(ecig, '.'), &mut game);
        assert_eq!(game.mission.world.needs().unwrap().stimulant, 1);
        check_frames(&game, |language| {
            vec![language.text("복용했습니다", "disposable vape").to_owned()]
        });
        send(&mut table, json!({"cmd": "back"}), &mut game);
        let mut copy = reload(&game);
        assert_same(&game, &copy, "after ecig");

        // Drink vodka through the world action and inspect the needs screen.
        let vodka = ids[1];
        let vodka_kind = copy.mission.world.instance(vodka).unwrap().kind;
        assert!(matches!(
            copy.mission
                .world
                .apply(crt_core::Action::ConsumeAnyway(vodka)),
            crt_core::Outcome::Consumed(_)
        ));
        assert!(copy
            .mission
            .world
            .native_modifiers()
            .any(|m| m.id == "drunk"));
        copy.mission.last = Some((crt_core::Outcome::Consumed(vodka_kind), 250));
        check_frames(&copy, |language| {
            vec![language.text("취함", "Drunk").to_owned()]
        });
        let (mut replayed, _) = start();
        replayed.replay(game.commands()).unwrap();
        assert_same(&game, &replayed, "ecig replayed");
    }

    /// What: a cigarette that finishes while waiting and a refused cigarette
    /// render their specific note/denial wording in KO and EN at 56x21 and
    /// 80x24. Why: players must see `FinishedSmoke` on normal wait frames and
    /// why `DoseRefused` failed. How: try consuming an unlit `cig` without a
    /// lighter, then light it with a charged lighter, wait until it finishes,
    /// and check both `Outcome::Waited` and `last = None` frames.
    #[test]
    fn drug_wait_notes_and_dose_refusal_are_shown() {
        let (mut session, ids) = game(CampaignRules::default(), &["cig"]);
        let cig = ids[0];
        let refused = session.mission.world.apply(crt_core::Action::Consume(cig));
        assert_eq!(refused, crt_core::Outcome::DoseRefused);
        session.mission.last = Some((refused, 0));
        check_frames(&session, |language| {
            vec![language
                .text("불씨가 필요합니다!", "You need a source of fire!")
                .to_owned()]
        });

        let (mut game, ids) = game(CampaignRules::default(), &["lighter", "cig"]);
        let lighter = ids[0];
        let cig = ids[1];
        game.mission.world.set_initial_charge(lighter, 10).unwrap();
        assert!(matches!(
            game.mission.world.apply(crt_core::Action::Consume(cig)),
            crt_core::Outcome::Consumed(_)
        ));
        let (_, remaining) = game.mission.world.smoking().expect("smoking started");
        let wait_moves = remaining * 100;
        game.mission
            .world
            .advance_time(wait_moves.saturating_sub(100).try_into().unwrap())
            .unwrap();
        let waited = game.mission.world.apply(crt_core::Action::Wait);
        assert_eq!(waited, crt_core::Outcome::Waited);
        assert!(game.mission.world.smoking().is_none());
        let finished = |language: Language| {
            vec![language
                .text("다 피웠습니다.", "You finish your")
                .to_owned()]
        };
        game.mission.last = Some((crt_core::Outcome::Waited, 100));
        check_frames(&game, finished);
        game.mission.last = None;
        check_frames(&game, finished);
    }

    /// What: a part key on a remedy row treats that part, and the list, the
    /// news and the wound screen fit both sizes in both languages. Why: BN
    /// lets the player choose the body part. How: disinfect a hurt left arm
    /// with key 3, then open the wound screen; reload and replay agree.
    #[test]
    fn a_part_key_treats_that_part() {
        let start = || {
            let (mut game, ids) = game(CampaignRules::default(), &["disinfectant", "bandages"]);
            let world = &mut game.mission.world;
            world.injure(BodyPart::ArmL, 30).unwrap();
            world.injure(BodyPart::Head, 20).unwrap();
            (game, ids)
        };
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let flask = row_of(&game, ids[0], "heal");
        game.pick(PANEL.id, flask, SELECT).unwrap();
        check_frames(&game, |language| {
            vec![language.text("치료", "Heal").to_owned()]
        });
        let keys: String = current(&game, Language::En)
            .unwrap()
            .actions
            .iter()
            .filter_map(|a| a.key)
            .collect();
        assert_eq!(keys, ".23", "only the hurt head and left arm");
        send(
            &mut table,
            json!({"cmd": "choose", "panel": "use-item", "row": flask, "action": "3"}),
            &mut game,
        );
        let arm = game.mission.world.injuries().unwrap().part(BodyPart::ArmL);
        assert!(arm.disinfected_seconds > 0);
        check_frames(&game, |language| {
            vec![language
                .text("상처를 소독했습니다.", "You disinfect your")
                .to_owned()]
        });
        assert_same(&game, &reload(&game), "disinfected");
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
        game.key('F').unwrap();
        check_frames(&game, |language| {
            vec![
                language.text("소독", "Disinf.").to_owned(),
                language
                    .text(
                        "다른 치료품: 물품 사용 목록",
                        "Other remedies: use item list",
                    )
                    .to_owned(),
            ]
        });
    }

    /// Catch a dog from the list and set it down on a chosen square, through
    /// JSON commands. The only adjacent creature is taken at once, a release
    /// asks for the square, and a replay of the record ends in the same game.
    /// Uses a mutt rather than a feral cat, which fears proximity and flees
    /// once monster mood rules are active.
    #[test]
    fn a_creature_is_caught_and_set_down_and_replayed() {
        let start = || {
            let (mut game, ids) = game(CampaignRules::default(), &["pet_carrier"]);
            let world = &mut game.mission.world;
            let player = world.player();
            let way = [
                Direction::East,
                Direction::West,
                Direction::North,
                Direction::South,
            ]
            .into_iter()
            .find(|&way| {
                player
                    .neighbor(way)
                    .is_some_and(|p| world.spawn_monster(p, "mon_dog").is_ok())
            })
            .expect("a free square");
            (game, ids[0], way)
        };
        let (mut game, carrier, way) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let row = row_of(&game, carrier, "CAPTURE_MONSTER_ACT");
        let choose = |action: char| {
            json!({"cmd": "choose", "panel": "use-item", "row": row,
                "action": action.to_string()})
        };
        send(&mut table, choose(SELECT), &mut game);
        check_frames(&game, |language| {
            let text = |ko: &str, en: &str| language.text(ko, en).to_owned();
            vec![
                text("포획/배치하기", "Capture/place"),
                "Labrador mutt 1/10".into(),
            ]
        });
        for _ in 0..40 {
            if game.mission.world.holds_animal(carrier) {
                break;
            }
            send(&mut table, choose('.'), &mut game);
            assert!(game.panel().unwrap().cursor.is_none(), "taken at once");
        }
        assert!(game.mission.world.holds_animal(carrier));
        let dogs = |game: &Session| {
            let all = game.mission.world.monsters();
            all.iter().filter(|m| m.kind.id() == "mon_dog").count()
        };
        assert_eq!(dogs(&game), 0);
        check_frames(&game, |language| {
            vec![
                language
                    .text("애완동물 이동장 (개)", "pet carrier (Labrador mutt)")
                    .into(),
                language
                    .text("놓을 방향 선택", "Choose where to place the Labrador mutt")
                    .into(),
            ]
        });
        let before = game.mission.world.elapsed_moves();
        send(&mut table, choose('.'), &mut game);
        assert!(game.panel().unwrap().cursor.is_some(), "a release asks");
        let key = match way {
            Direction::East => "6",
            Direction::West => "4",
            Direction::North => "8",
            _ => "2",
        };
        send(&mut table, json!({"cmd": "key", "key": key}), &mut game);
        send(&mut table, json!({"cmd": "key", "key": "."}), &mut game);
        assert!(!game.mission.world.holds_animal(carrier));
        assert_eq!(dogs(&game), 1);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        check_frames(&game, |language| {
            vec![language
                .text(
                    "래브라도 개을(를) 놓아주었습니다.",
                    "You release the Labrador mutt.",
                )
                .into()]
        });
        let (mut copy, ..) = start();
        copy.replay(game.commands()).unwrap();
        assert_eq!(
            serde_json::to_value(copy.mission.world.snapshot().unwrap()).unwrap(),
            serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
        );
    }

    #[test]
    fn a_combat_tool_prompts_for_a_square_and_replays() {
        let start = || {
            let (mut game, ids) = game(CampaignRules::default(), &["tazer", "light_battery_cell"]);
            let world = &mut game.mission.world;
            world.set_initial_charge(ids[1], 100).unwrap();
            let player = world.player();
            let way = [
                Direction::East,
                Direction::West,
                Direction::North,
                Direction::South,
            ]
            .into_iter()
            .find(|&way| {
                player
                    .neighbor(way)
                    .is_some_and(|p| world.spawn_monster(p, "mon_zombie").is_ok())
            })
            .expect("a free square");
            (game, ids[0], way)
        };
        let (mut game, tazer, way) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let row = row_of(&game, tazer, "TAZER");
        let choose = |action: char| {
            json!({"cmd": "choose", "panel": "use-item", "row": row,
                "action": action.to_string()})
        };
        send(&mut table, choose(SELECT), &mut game);
        check_frames(&game, |language| {
            vec![language.text("전기충격기", "Tazer").into()]
        });
        send(&mut table, choose('.'), &mut game);
        assert!(
            game.panel().unwrap().cursor.is_some(),
            "tazer asks for a square"
        );
        let key = match way {
            Direction::East => "6",
            Direction::West => "4",
            Direction::North => "8",
            _ => "2",
        };
        send(&mut table, json!({"cmd": "key", "key": key}), &mut game);
        send(&mut table, json!({"cmd": "key", "key": "."}), &mut game);
        assert!(game.mission.world.elapsed_moves() > 0);
        let (mut copy, ..) = start();
        copy.replay(game.commands()).unwrap();
        assert_eq!(
            serde_json::to_value(copy.mission.world.snapshot().unwrap()).unwrap(),
            serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
        );
    }

    /// Blindfolded carrier preview and auto-capture ignore unseen adjacent
    /// creatures so names and directions never leak through fog of war.
    #[test]
    fn carrier_preview_and_auto_capture_ignore_unseen_creatures() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (mut data, maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
        data.enable_implant_rules();
        let data: &'static crt_core::Catalog = Box::leak(Box::new(data));
        let maps: &'static crt_core::MapLibrary = Box::leak(Box::new(maps));
        let temp = std::env::temp_dir().join(format!("crt-blind-carrier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
        let raw = serde_json::json!({
            "turn": 43200,
            "player": {
                "name": "Explorer",
                "abs_pos": [4, 4, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "worn": [{"typeid": "backpack"}],
                "inv": [{"typeid": "pet_carrier"}],
                "my_bionics": [
                    {"id": "bio_power_storage", "powered": false},
                    {"id": "bio_blindfold", "powered": false}
                ],
                "power_level": "90 kJ",
                "max_power_level": "100 kJ"
            },
            "active_monsters": [
                {"typeid": "mon_cat", "pos_abs": [5, 4, 0], "hp": 10}
            ]
        });
        std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
        let map =
            serde_json::json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
        std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&temp.join("test.sav"), data);
        let _ = std::fs::remove_dir_all(&temp);
        let save = save.unwrap();
        let mut mission = crate::mission::Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .prepare(data, Some(maps))
        .unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let at = mission.world.monsters()[0].position;
        assert!(mission
            .world
            .item_uses()
            .iter()
            .any(|u| mission.world.item_id(u.kind) == "pet_carrier"));
        mission.world.set_bionic("bio_blindfold", true).unwrap();
        assert!(!mission.world.can_see(at));
        let mut game = Session::new(mission);
        let found = game
            .mission
            .world
            .item_uses()
            .into_iter()
            .find(|u| game.mission.world.item_id(u.kind) == "pet_carrier")
            .unwrap();
        let (item, slot) = (found.item, found.slot);
        assert!(carrier(&mut game, item, slot, &Deed::Act('.')).is_err());
    }

    /// What: `fishing_rod_basic` appears in `Use item`, renders localized
    /// `"Fish"` / `"낚시하기"` label + refusal reason away from water cleanly
    /// within `56×21` and `80×24`, and casts beside a lake with grade words
    /// and catch/miss feedback.
    /// Why: P1-8 survival UX requires exposing `fishing_rod_basic` in `Use item`
    /// with water-grade and catch/miss feedback.
    /// How: test dry-land campaign denial + UI frame widths, then test a lake
    /// session (`t_water_dp` 10×10) through `use-item` panel `choose`.
    #[test]
    fn fishing_rod_appears_in_use_item_and_renders_cleanly() {
        // 1) Dry campaign start: fishing_rod_basic appears with localized NoWater refusal.
        let (mut game, ids) = game(CampaignRules::default(), &["fishing_rod_basic"]);
        let rod = ids[0];
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let row = row_of(&game, rod, "FISH_ROD");
        let choose = |action: char| {
            json!({"cmd": "choose", "panel": "use-item", "row": row,
                "action": action.to_string()})
        };
        send(&mut table, choose(SELECT), &mut game);
        check_frames(&game, |language| {
            vec![language.text("낚시하기", "Fish").into()]
        });
        let en_list = current(&game, Language::En).unwrap();
        let en_row = en_list.rows.iter().find(|r| r.id == row).unwrap();
        assert!(!en_row.enabled);
        assert!(
            en_row.detail.contains("You can't fish there!"),
            "{en_row:?}"
        );
        let ko_list = current(&game, Language::Ko).unwrap();
        let ko_row = ko_list.rows.iter().find(|r| r.id == row).unwrap();
        assert!(
            ko_row.detail.contains("여기서는 낚시할 수 없습니다."),
            "{ko_row:?}"
        );

        // 2) Beside a 10×10 lake: enabled with grade words preview and finishes with feedback.
        let (data, _) = checkout();
        let rows: Vec<String> = (0..10).map(|_| format!(".{}", "~".repeat(10))).collect();
        let spec: crt_core::MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_dirt",
            "terrain": { "~": "t_water_dp" }
        }))
        .unwrap();
        let mut world =
            crt_core::World::new(spec.build(data).unwrap(), crt_core::Point { x: 0, y: 0 })
                .unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_lifecycle(11).unwrap();
        world.enable_corpse_decay().unwrap();
        world.enable_death_effects().unwrap();
        world.enable_death_spawns().unwrap();
        world.enable_death_blasts().unwrap();
        let kind = data.item_kind("fishing_rod_basic").unwrap();
        let lake_rod = world.give_starting_item(kind).unwrap();
        let (mut lake_game, _) = self::game(CampaignRules::default(), &[]);
        lake_game.mission.world = world;
        lake_game.open_panel(PANEL.id).unwrap();
        let lake_row = row_of(&lake_game, lake_rod, "FISH_ROD");
        lake_game.pick(PANEL.id, lake_row, SELECT).unwrap();
        let en_lake = current(&lake_game, Language::En).unwrap();
        let r = en_lake.rows.iter().find(|r| r.id == lake_row).unwrap();
        assert!(r.enabled, "{r:?}");
        assert!(r.detail.contains("up to 5h"), "{r:?}");
        assert!(
            r.detail.contains(&crt_core::fishing_grade_words(1).en),
            "{r:?}"
        );
        check_frames(&lake_game, |language| {
            vec![language.text("낚시하기", "Fish").into()]
        });
        lake_game.pick(PANEL.id, lake_row, '.').unwrap();
        assert!(lake_game.mission.world.elapsed_moves() > 0);
        let log: Vec<&str> = lake_game
            .history
            .rows()
            .map(|(_, e)| e.message.text(Language::En))
            .collect();
        assert!(
            log.iter().any(|l| l.contains("You finish fishing.")),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|l| l.contains("You caught: ") || l.contains("You didn't catch anything.")),
            "{log:?}"
        );
    }

    /// What: a hotplate says whether it heats food, and its name has the tag
    /// of BN. Why: both directions read "mess kit → mess kit" (#188). How:
    /// use it twice from the menu and read the notice and the name.
    #[test]
    fn a_food_heater_says_what_it_will_do() {
        let (mut game, ids) = game(CampaignRules::default(), &["mess_kit"]);
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "use-item"}),
            &mut game,
        );
        let row = row_of(&game, ids[0], "HOTPLATE");
        let title = |game: &Session, language| {
            let view = View {
                language,
                color: false,
            };
            view.own_name(&game.mission.world, ids[0], "").to_string()
        };
        for (on, ko, en) in [
            (
                true,
                "사용해 데웁니다.",
                "You will try to use mess kit to heat",
            ),
            (
                false,
                "데우는데 쓰지 않습니다.",
                "You will no longer use mess kit",
            ),
        ] {
            let choose = json!({"cmd": "choose", "panel": "use-item", "row": row, "action": "."});
            send(&mut table, choose, &mut game);
            assert_eq!(game.mission.world.heats_food(ids[0]), on);
            let told = game.visible_messages().next().unwrap().1.message.clone();
            assert!(told.text(Language::Ko).contains(ko));
            assert!(told.text(Language::En).contains(en));
            assert_eq!(title(&game, Language::En).contains(" (heats)"), on);
            assert_eq!(title(&game, Language::Ko).contains(" (가열 사용)"), on);
        }
    }
}
